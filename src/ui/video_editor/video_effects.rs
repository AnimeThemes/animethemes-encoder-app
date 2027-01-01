use model::{VideoEffect, VideoRegion};

use super::*;

impl VideoEditor {
    pub(super) fn video_history_start(&self, time: f64, effects: &str) -> Option<f64> {
        if !effects.contains("hqdn3d") {
            return None;
        }
        // Normal inputs decode from the sequence start. For M2TS the encode
        // already has source frames available before the output-side cut.
        let earliest = if (self.start..self.end).contains(&time) {
            self.source.filter_origin(self.start)
        } else {
            0.
        };
        let history_start = (time - 1.).max(earliest);
        (history_start < time).then_some(history_start)
    }

    pub(super) fn selected_video_range(&self) -> Option<(f64, f64)> {
        match self.video_selection {
            Selection::None => None,
            Selection::Range(start, end) => {
                let (start, end) = (start.max(self.start), end.min(self.end));
                (end - start >= 0.001).then_some((start, end))
            }
            Selection::Region(index) => self
                .video_regions
                .get(index)?
                .clip(self.start, self.end)
                .map(|region| (region.start, region.end)),
        }
    }

    pub(super) fn sync_video_selection(&self, window: &mut Window, cx: &mut App) {
        let range = self.selected_video_range();
        for (field, time) in self
            .video_selection_fields
            .iter()
            .zip([range.map(|r| r.0), range.map(|r| r.1)])
        {
            let value = time.map(model::sequence_time).unwrap_or_default();
            if read(field, cx) != value {
                set(field, value, window, cx);
            }
        }
    }

    pub(super) fn frame_effects(&self, time: f64) -> String {
        if !(self.filtered || self.player.compare) || !(self.start..self.end).contains(&time) {
            return String::new();
        }
        let regions: Vec<_> = self
            .video_regions
            .iter()
            .filter(|region| (region.start..region.end).contains(&time))
            .map(|region| VideoRegion {
                effect: region.effect,
                start: 0.,
                end: 1.,
            })
            .collect();
        model::video_region_filters(&regions, 0., 1., 0.)
    }

    pub(super) fn playback_effects(&self, position: f64) -> String {
        if !(self.filtered || self.player.compare) {
            return String::new();
        }
        model::video_region_filters(&self.video_regions, self.start.max(position), self.end, position)
    }
}

impl EncoderApp {
    pub(super) fn commit_video_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(editor) = self.video_editor.as_mut() else {
            return false;
        };
        let texts = editor
            .video_selection_fields
            .each_ref()
            .map(|field| read(field, cx).trim().to_owned());
        if texts.iter().any(String::is_empty) {
            return true;
        }
        let current = editor.selected_video_range();
        let parsed = (|| -> Result<(f64, f64)> {
            let bound = |index: usize, current: Option<f64>| -> Result<f64> {
                if let Some(time) = current.filter(|time| model::sequence_time(*time) == texts[index]) {
                    Ok(time)
                } else {
                    model::parse_time(&texts[index])
                }
            };
            let start = bound(0, current.map(|r| r.0))?;
            let end = bound(1, current.map(|r| r.1))?;
            ensure!(
                start >= editor.start - 0.0005 && end <= editor.end + 0.0005,
                "Use times inside the sequence."
            );
            let (start, end) = (start.max(editor.start), end.min(editor.end));
            ensure!(end - start >= 0.001, "End must be after start.");
            Ok((start, end))
        })();
        let (start, end) = match parsed {
            Ok(range) => range,
            Err(error) => {
                editor.input_error = Some(format!("Video selection: {error}"));
                cx.notify();
                return false;
            }
        };
        if current == Some((start, end)) {
            return true;
        }
        let edited_region = if let Selection::Region(index) = editor.video_selection {
            editor.video_regions[index].start = start;
            editor.video_regions[index].end = end;
            true
        } else {
            editor.video_selection = Selection::Range(start, end);
            false
        };
        editor.input_error = None;
        editor.sync_video_selection(window, cx);
        if edited_region {
            self.refresh_video_effects(window, cx);
        }
        cx.notify();
        true
    }

    pub(super) fn refresh_video_effects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = self
            .video_editor
            .as_ref()
            .filter(|editor| editor.filtered || editor.player.compare)
        {
            self.seek_to(editor.cursor, window, cx);
        }
    }

    fn apply_video_effect(&mut self, effect: VideoEffect, window: &mut Window, cx: &mut Context<Self>) {
        if !self.commit_video_selection(window, cx) {
            return;
        }
        let Some(editor) = self.video_editor.as_mut() else {
            return;
        };
        if let Selection::Region(index) = editor.video_selection {
            editor.video_regions[index].effect = effect;
        } else if let Some((start, end)) = editor.selected_video_range() {
            let index = editor.video_regions.len();
            editor.video_regions.push(VideoRegion { effect, start, end });
            editor.video_selection = Selection::Region(index);
        } else {
            return;
        }
        editor.input_error = None;
        editor.sync_video_selection(window, cx);
        self.refresh_video_effects(window, cx);
        cx.notify();
    }

    fn remove_video_effect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.video_editor.as_mut() else {
            return;
        };
        if let Selection::Region(index) = editor.video_selection {
            let range = editor.selected_video_range();
            editor.video_regions.remove(index);
            editor.video_selection = range.map_or(Selection::None, |(start, end)| Selection::Range(start, end));
            editor.input_error = None;
            editor.sync_video_selection(window, cx);
            self.refresh_video_effects(window, cx);
            cx.notify();
        }
    }

    fn restore_original_video(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.commit_video_selection(window, cx) {
            return;
        }
        let Some(editor) = self.video_editor.as_mut() else {
            return;
        };
        let Some((start, end)) = editor.selected_video_range() else {
            return;
        };
        editor.video_regions = editor
            .video_regions
            .iter()
            .flat_map(|region| {
                [region.clip(f64::NEG_INFINITY, start), region.clip(end, f64::INFINITY)]
                    .into_iter()
                    .flatten()
            })
            .collect();
        editor.video_selection = Selection::Range(start, end);
        editor.sync_video_selection(window, cx);
        self.refresh_video_effects(window, cx);
        cx.notify();
    }

    pub(super) fn video_effects_view(&self, cx: &mut Context<Self>) -> Div {
        let editor = self.video_editor.as_ref().unwrap();
        let selected = match editor.video_selection {
            Selection::Region(index) => Some(editor.video_regions[index].effect),
            _ => None,
        };
        let can_apply = editor.selected_video_range().is_some()
            || editor
                .video_selection_fields
                .iter()
                .all(|field| !read(field, cx).trim().is_empty());

        panel()
            .child(heading("Video"))
            .child(self.filmstrip_view(cx))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(label(model::sequence_time(editor.start)))
                    .child(label(model::sequence_time(editor.end))),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(label("Selection"))
                    .children(editor.video_selection_fields.iter().enumerate().map(|(index, field)| {
                        let focus = field.focus_handle(cx);
                        div()
                            .w(px(98.))
                            .flex_shrink_0()
                            .on_mouse_down_out(cx.listener(move |this, _, window, cx| {
                                if focus.is_focused(window) {
                                    this.commit_video_selection(window, cx);
                                    this.focus_player(window, cx);
                                }
                            }))
                            .child(Input::new(field).small().aria_label(if index == 0 {
                                "Video selection start"
                            } else {
                                "Video selection end"
                            }))
                    }))
                    .child(
                        button("video-original", "Original")
                            .small()
                            .tooltip("Clear regional video filters in the selected range")
                            .disabled(!can_apply)
                            .on_click(cx.listener(|this, _, window, cx| this.restore_original_video(window, cx))),
                    )
                    .children(VideoEffect::STANDARD.into_iter().map(|effect| {
                        button(("video-effect", effect as usize), effect.label())
                            .small()
                            .selected(selected == Some(effect))
                            .disabled(!can_apply)
                            .on_click(
                                cx.listener(move |this, _, window, cx| this.apply_video_effect(effect, window, cx)),
                            )
                    }))
                    .when(selected.is_some(), |el| {
                        el.child(
                            button("video-effect-remove", "Remove")
                                .small()
                                .ghost()
                                .on_click(cx.listener(|this, _, window, cx| this.remove_video_effect(window, cx))),
                        )
                    }),
            )
            .when(!editor.video_regions.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .children(editor.video_regions.iter().enumerate().filter_map(|(index, region)| {
                            let part = region.clip(editor.start, editor.end)?;
                            Some(
                                button(
                                    ("video-region", index),
                                    format!(
                                        "{}  {} – {}",
                                        region.effect.label(),
                                        model::sequence_time(part.start),
                                        model::sequence_time(part.end),
                                    ),
                                )
                                .small()
                                .selected(editor.video_selection == Selection::Region(index))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if let Some(editor) = this.video_editor.as_mut() {
                                        editor.video_selection = Selection::Region(index);
                                        editor.input_error = None;
                                        editor.sync_video_selection(window, cx);
                                        cx.notify();
                                    }
                                })),
                            )
                        })),
                )
            })
    }
}
