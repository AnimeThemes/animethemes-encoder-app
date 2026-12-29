use model::{AudioEffect, AudioRegion, MIN_AUDIO_REGION};

use super::timeline::{Scale, rect};
use super::*;

const HEIGHT: f32 = 112.;
const BAR: f32 = 3.;
const EDGE: f32 = 6.;
/// Shortest zoom range, in seconds.
const MIN_VIEW: f64 = 1.;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Selection {
    None,
    Range(f64, f64),
    Region(usize),
}

fn effect_color(effect: AudioEffect) -> u32 {
    match effect {
        AudioEffect::FadeIn => ACCENT,
        AudioEffect::FadeOut => YELLOW,
        AudioEffect::Mute => RED,
    }
}

impl VideoEditor {
    /// The visible part of the waveform. It follows the sequence by default.
    fn wave_range(&self) -> (f64, f64) {
        let (start, end) = self.wave_view.unwrap_or((self.start, self.end));
        if end - start >= MIN_VIEW {
            return (start, end);
        }
        let end = (start + MIN_VIEW).min(self.duration);
        ((end - MIN_VIEW).max(0.), end.max(0.001))
    }

    pub(super) fn selected_range(&self) -> Option<(f64, f64)> {
        match self.selection {
            Selection::None => None,
            Selection::Range(start, end) => {
                let (start, end) = (start.max(self.start), end.min(self.end));
                (end - start >= MIN_AUDIO_REGION).then_some((start, end))
            }
            Selection::Region(index) => self
                .regions
                .get(index)?
                .clip(self.start, self.end)
                .map(|region| (region.start, region.end)),
        }
    }

    /// Limits for a region between its neighbours, inside the sequence.
    fn region_limits(&self, index: usize) -> (f64, f64) {
        let previous = index
            .checked_sub(1)
            .map_or(self.start, |i| self.regions[i].end.max(self.start));
        let next = self
            .regions
            .get(index + 1)
            .map_or(self.end, |region| region.start.min(self.end));
        (previous, next)
    }

    pub(super) fn update_audio(&self) {
        if let Some(playback) = &self.playback {
            playback.set_regions(self.preview_regions());
        }
    }

    /// Regions heard in the preview, none when it plays the original audio.
    pub(super) fn preview_regions(&self) -> Vec<AudioRegion> {
        if self.filtered {
            self.audible_regions()
        } else {
            Vec::new()
        }
    }

    pub(super) fn audible_regions(&self) -> Vec<AudioRegion> {
        model::clip_audio_regions(&self.regions, self.start, self.end)
    }

    pub(super) fn sync_selection(&self, window: &mut Window, cx: &mut App) {
        let range = self.selected_range();
        let values = [range.map(|range| range.0), range.map(|range| range.1)];
        for (field, value) in self.selection_fields.iter().zip(values) {
            let value = value.map(model::sequence_time).unwrap_or_default();
            if read(field, cx) != value {
                set(field, value, window, cx);
            }
        }
    }

    /// Keeps the pointer visible while a zoomed waveform is playing.
    pub(super) fn follow_cursor(&mut self, previous: f64, seeking: bool) {
        let Some((start, end)) = self.wave_view else {
            return;
        };
        let view = start..=end;
        if self.drag.is_none() && !view.contains(&self.cursor) && (seeking || view.contains(&previous)) {
            let span = end - start;
            let start = self.cursor.min(self.duration - span).max(0.);
            self.wave_view = Some((start, start + span));
        }
    }

    fn zoom(&mut self, factor: f64, center: f64) {
        let (start, end) = self.wave_range();
        let span = ((end - start) * factor).clamp(MIN_VIEW.min(self.duration), self.duration);
        let position = ((center - start) / (end - start)).clamp(0., 1.);
        let start = (center - span * position).clamp(0., self.duration - span);
        self.wave_view = Some((start, start + span));
    }

    fn pan(&mut self, seconds: f64) {
        let (start, end) = self.wave_range();
        let span = end - start;
        let start = (start + seconds).clamp(0., (self.duration - span).max(0.));
        self.wave_view = Some((start, start + span));
    }
}

impl EncoderApp {
    /// Reads the selection fields. Returns false when they are invalid.
    pub(super) fn commit_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(editor) = self.video_editor.as_mut() else {
            return false;
        };
        let current = editor.selected_range();
        let texts = [0, 1].map(|i| read(&editor.selection_fields[i], cx).trim().to_owned());
        let shown = [current.map(|range| range.0), current.map(|range| range.1)]
            .map(|time| time.map(model::sequence_time).unwrap_or_default());
        // One of the two fields may still be waiting for its value.
        if texts == shown || texts.iter().any(String::is_empty) {
            return true;
        }
        let parsed = (|| -> Result<(f64, f64)> {
            let value = |index: usize| -> Result<f64> {
                match current {
                    // Keep times that are more precise than their text.
                    Some(range) if texts[index] == shown[index] => Ok(if index == 0 { range.0 } else { range.1 }),
                    _ => model::parse_time(&texts[index]),
                }
            };
            let (start, end) = (value(0)?, value(1)?);
            ensure!(
                start >= editor.start - 0.0005 && end <= editor.end + 0.0005,
                "Use times inside the selected area."
            );
            let (start, end) = (start.max(editor.start), end.min(editor.end));
            ensure!(end - start >= MIN_AUDIO_REGION, "End must be after start.");
            if let Selection::Region(index) = editor.selection {
                let (min, max) = editor.region_limits(index);
                ensure!(
                    start >= min - 0.0005 && end <= max + 0.0005,
                    "It overlaps another audio effect."
                );
            }
            Ok((start, end))
        })();
        match parsed {
            Ok((start, end)) => {
                if let Selection::Region(index) = editor.selection {
                    editor.regions[index].start = start;
                    editor.regions[index].end = end;
                    editor.update_audio();
                } else {
                    editor.selection = Selection::Range(start, end);
                }
                editor.input_error = None;
                editor.sync_selection(window, cx);
                cx.notify();
                true
            }
            Err(error) => {
                editor.input_error = Some(format!("Selection: {error}"));
                cx.notify();
                false
            }
        }
    }

    fn apply_effect(&mut self, effect: AudioEffect, window: &mut Window, cx: &mut Context<Self>) {
        if !self.commit_selection(window, cx) {
            return;
        }
        let Some(editor) = self.video_editor.as_mut() else {
            return;
        };
        if let Selection::Region(index) = editor.selection {
            editor.regions[index].effect = effect;
        } else {
            let half = (editor.end - editor.start) / 2.;
            let (start, end) = match (editor.selected_range(), effect) {
                (Some(range), _) => range,
                (None, AudioEffect::FadeIn) => (editor.start, editor.start + half.min(0.5)),
                (None, AudioEffect::FadeOut) => (editor.end - half.min(1.), editor.end),
                (None, AudioEffect::Mute) => return,
            };
            if end - start < MIN_AUDIO_REGION {
                return;
            }
            let region = AudioRegion { effect, start, end };
            let index = model::place_audio_region(&mut editor.regions, region);
            editor.selection = Selection::Region(index);
        }
        editor.input_error = None;
        editor.update_audio();
        editor.sync_selection(window, cx);
        cx.notify();
    }

    fn remove_region(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.video_editor.as_mut() else {
            return;
        };
        if let Selection::Region(index) = editor.selection {
            editor.regions.remove(index);
            editor.update_audio();
        }
        editor.selection = Selection::None;
        editor.input_error = None;
        editor.sync_selection(window, cx);
        cx.notify();
    }

    fn begin_wave_drag(&mut self, time: f64, tolerance: f64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.video_editor.as_mut() else {
            return;
        };
        editor.input_error = None;
        if editor.read_only() {
            editor.drag = Some(Drag::Wave {
                kind: WaveDrag::Scrub,
                anchor: time,
                moved: false,
            });
            self.drag_timestamp(Timestamp::Cursor, time, window, cx);
            return;
        }
        let clipped = |index: usize| editor.regions[index].clip(editor.start, editor.end);
        // The selected region has priority where two regions touch.
        let mut order: Vec<usize> = (0..editor.regions.len()).collect();
        if let Selection::Region(selected) = editor.selection {
            order.retain(|index| *index != selected);
            order.insert(0, selected);
        }
        let edge = order.iter().find_map(|&index| {
            let region = clipped(index)?;
            // Leave room to grab the middle of narrow regions.
            let tolerance = tolerance.min((region.end - region.start) / 3.);
            if (time - region.start).abs() <= tolerance {
                Some((index, true))
            } else if (time - region.end).abs() <= tolerance {
                Some((index, false))
            } else {
                None
            }
        });
        let inside = order
            .iter()
            .copied()
            .find(|&index| clipped(index).is_some_and(|region| (region.start..region.end).contains(&time)));
        let kind = if let Some((index, start)) = edge {
            editor.selection = Selection::Region(index);
            WaveDrag::Edge(index, start)
        } else if let Some(index) = inside {
            editor.selection = Selection::Region(index);
            WaveDrag::Move(index, time - clipped(index).unwrap().start)
        } else {
            WaveDrag::Select
        };
        editor.drag = Some(Drag::Wave {
            kind,
            anchor: time,
            moved: false,
        });
        editor.sync_selection(window, cx);
        cx.notify();
    }

    fn drag_wave(&mut self, time: f64, threshold: f64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.video_editor.as_mut() else {
            return;
        };
        let Some(Drag::Wave { kind, anchor, moved }) = &mut editor.drag else {
            return;
        };
        if !*moved && (time - *anchor).abs() < threshold {
            return;
        }
        *moved = true;
        let (kind, anchor) = (*kind, *anchor);
        if matches!(kind, WaveDrag::Scrub) {
            self.drag_timestamp(Timestamp::Cursor, time, window, cx);
            return;
        }
        let snap = |time: f64| {
            [editor.start, editor.end, editor.cursor]
                .into_iter()
                .find(|edge| (time - edge).abs() <= threshold * 1.5)
                .unwrap_or_else(|| milliseconds(time))
        };
        match kind {
            WaveDrag::Scrub => {}
            WaveDrag::Select => {
                let start = snap(anchor.min(time)).clamp(editor.start, editor.end);
                let end = snap(anchor.max(time)).clamp(editor.start, editor.end);
                editor.selection = if end - start >= MIN_AUDIO_REGION {
                    Selection::Range(start, end)
                } else {
                    Selection::None
                };
            }
            WaveDrag::Edge(index, at_start) => {
                let (min, max) = editor.region_limits(index);
                let Some(region) = editor.regions[index].clip(editor.start, editor.end) else {
                    return;
                };
                let time = snap(time);
                let (start, end) = if at_start {
                    let limit = (region.end - MIN_AUDIO_REGION).max(min);
                    (time.clamp(min, limit), region.end)
                } else {
                    let limit = (region.start + MIN_AUDIO_REGION).min(max);
                    (region.start, time.clamp(limit, max))
                };
                editor.regions[index].start = start;
                editor.regions[index].end = end;
            }
            WaveDrag::Move(index, offset) => {
                let (min, max) = editor.region_limits(index);
                let Some(region) = editor.regions[index].clip(editor.start, editor.end) else {
                    return;
                };
                let length = region.end - region.start;
                let start = milliseconds(time - offset).clamp(min, (max - length).max(min));
                editor.regions[index].start = start;
                editor.regions[index].end = start + length;
            }
        }
        editor.update_audio();
        editor.sync_selection(window, cx);
        cx.notify();
    }

    fn pan_wave(&mut self, x: f32, scale: Scale, cx: &mut Context<Self>) {
        if let Some(editor) = self.video_editor.as_mut()
            && let Some(Drag::Pan(previous)) = editor.drag
        {
            editor.pan(scale.span(previous - x));
            editor.drag = Some(Drag::Pan(x));
            cx.notify();
        }
    }

    fn scroll_wave(&mut self, seconds: f64, zoom: Option<f64>, cx: &mut Context<Self>) {
        if let Some(editor) = self.video_editor.as_mut() {
            match zoom {
                Some(center) => editor.zoom(if seconds > 0. { 1.25 } else { 0.8 }, center),
                None => editor.pan(seconds),
            }
            cx.notify();
        }
    }

    fn waveform_canvas(&self, cx: &mut Context<Self>) -> Div {
        let editor = self.video_editor.as_ref().unwrap();
        let (view_start, view_end) = editor.wave_range();
        let (start, end, cursor) = (editor.start, editor.end, editor.cursor);
        let locked = editor.locked;
        let panning = matches!(editor.drag, Some(Drag::Pan(_)));
        let waveform = editor.waveform.clone();
        let regions = editor.audible_regions();
        let selected = editor.selected_range();
        let view = cx.entity();
        let span = view_end - view_start;

        let labels = regions
            .iter()
            .filter_map(|region| region.clip(view_start, view_end).map(|part| (region, part)))
            .map(|(region, part)| {
                div()
                    .absolute()
                    .top_1()
                    .left(relative(((part.start - view_start) / span) as f32))
                    .w(relative(((part.end - part.start) / span) as f32))
                    .px_1()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_size(px(10.))
                    .text_color(rgb(effect_color(region.effect)))
                    .child(region.effect.label())
            })
            .collect::<Vec<_>>();
        let message = match &editor.waveform_error {
            Some(error) => Some(error.clone()),
            None if waveform.is_none() => Some("Loading waveform…".into()),
            None => None,
        };

        div()
            .relative()
            .w_full()
            .h(px(HEIGHT))
            .rounded_md()
            .overflow_hidden()
            .bg(rgb(0x111111))
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hitbox, window, _| {
                        let scale = Scale::new(bounds, 0., view_start, view_end);
                        let top = f32::from(bounds.origin.y);
                        let middle = top + HEIGHT / 2.;
                        let right_edge = scale.left + scale.width;
                        // Times outside the zoomed range end at the element edge.
                        let edge = |time: f64| scale.x(time).clamp(scale.left, right_edge);

                        window.paint_quad(fill(rect(edge(start), top, edge(end) - edge(start), HEIGHT), rgb(BG)));
                        if let Some(waveform) = &waveform {
                            let step = scale.span(BAR);
                            for bar in 0..(scale.width / BAR).ceil() as usize {
                                let time = view_start + bar as f64 * step;
                                let center = time + step / 2.;
                                let peak = waveform.peak(time, time + step);
                                let x = scale.left + bar as f32 * BAR;
                                let mut draw = |peak: f32, color: u32| {
                                    let height = (peak * (HEIGHT - 12.)).max(1.);
                                    window
                                        .paint_quad(fill(rect(x, middle - height / 2., BAR - 1., height), rgb(color)));
                                };
                                if (start..=end).contains(&center) {
                                    let gain = model::audio_gain(&regions, center) as f32;
                                    if gain < 1. {
                                        draw(peak, BORDER_HOVER);
                                    }
                                    draw(peak * gain, ACCENT_ACTIVE);
                                } else {
                                    draw(peak, BORDER);
                                }
                            }
                        }

                        for region in &regions {
                            if region.end <= view_start || region.start >= view_end {
                                continue;
                            }
                            let color = effect_color(region.effect);
                            let (left, right) = (edge(region.start), edge(region.end));
                            window.paint_quad(fill(rect(left, top, right - left, HEIGHT), rgba(color << 8 | 0x24)));
                            // Volume envelope, from silence at the bottom to full at the top.
                            let y = |gain: f64| top + HEIGHT - 3. - gain as f32 * (HEIGHT - 6.);
                            let mut path = PathBuilder::stroke(px(1.5));
                            let points = 32;
                            for index in 0..=points {
                                let position = index as f32 / points as f32;
                                let x = left + (right - left) * position;
                                // The end belongs to the audio after the region.
                                let time = scale.time(x).clamp(region.start, region.end)
                                    - if index == points { 0.000001 } else { 0. };
                                let point = point(px(x), px(y(region.gain(time))));
                                if index == 0 {
                                    path.move_to(point);
                                } else {
                                    path.line_to(point);
                                }
                            }
                            if let Ok(path) = path.build() {
                                window.paint_path(path, rgb(color));
                            }
                        }
                        if let Some((from, to)) = selected
                            && to > view_start
                            && from < view_end
                        {
                            window.paint_quad(quad(
                                rect(edge(from), top, (edge(to) - edge(from)).max(2.), HEIGHT),
                                px(0.),
                                rgba(TEXT << 8 | 0x18),
                                px(1.),
                                rgb(TEXT),
                                BorderStyle::Solid,
                            ));
                        }
                        if (view_start..=view_end).contains(&cursor) {
                            window.paint_quad(fill(
                                rect(edge(cursor) - 1., top, 2., HEIGHT),
                                rgb(if locked { YELLOW } else { TEXT }),
                            ));
                        }

                        let tolerance = scale.span(EDGE);
                        let time = scale.time(f32::from(window.mouse_position().x));
                        let on_edge = regions.iter().any(|region| {
                            (time - region.start).abs() <= tolerance || (time - region.end).abs() <= tolerance
                        });
                        window.set_cursor_style(
                            if panning {
                                CursorStyle::ClosedHand
                            } else if on_edge {
                                CursorStyle::ResizeLeftRight
                            } else {
                                CursorStyle::IBeam
                            },
                            &hitbox,
                        );

                        let wheel = hitbox.clone();
                        let pressed = view.clone();
                        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) {
                                return;
                            }
                            if event.button == MouseButton::Middle {
                                pressed.update(cx, |this, cx| {
                                    if let Some(editor) = this.video_editor.as_mut()
                                        && editor.drag.is_none()
                                    {
                                        editor.drag = Some(Drag::Pan(event.position.x.into()));
                                        cx.notify();
                                    }
                                });
                                cx.stop_propagation();
                            } else if event.button == MouseButton::Left {
                                let time = scale.time(f32::from(event.position.x));
                                pressed.update(cx, |this, cx| this.begin_wave_drag(time, tolerance, window, cx));
                                cx.stop_propagation();
                            }
                        });
                        let moved = view.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble {
                                return;
                            }
                            if event.pressed_button == Some(MouseButton::Middle) {
                                moved.update(cx, |this, cx| this.pan_wave(event.position.x.into(), scale, cx));
                            } else if event.dragging() {
                                let time = scale.time(f32::from(event.position.x));
                                moved.update(cx, |this, cx| this.drag_wave(time, scale.span(3.), window, cx));
                            }
                        });
                        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble || !wheel.should_handle_scroll(window) {
                                return;
                            }
                            let delta = event.delta.pixel_delta(px(20.));
                            let (x, y) = (f32::from(delta.x), f32::from(delta.y));
                            let (amount, zoom) = if event.modifiers.control {
                                (-y, Some(scale.time(f32::from(event.position.x))))
                            } else if x.abs() > y.abs() {
                                (-x, None)
                            } else {
                                return;
                            };
                            if amount != 0. {
                                view.update(cx, |this, cx| this.scroll_wave(scale.span(amount), zoom, cx));
                            }
                            cx.stop_propagation();
                        });
                    },
                )
                .size_full(),
            )
            .children(labels)
            .when_some(message, |el, message| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(label(message)),
                )
            })
    }

    pub(super) fn waveform_view(&self, cx: &mut Context<Self>) -> Div {
        let editor = self.video_editor.as_ref().unwrap();
        let (view_start, view_end) = editor.wave_range();
        let selected = match editor.selection {
            Selection::Region(index) => editor.regions.get(index).map(|region| region.effect),
            _ => None,
        };
        let has_selection = editor.selection != Selection::None;
        let filters = self.editor_filters(cx);
        let editable = !editor.read_only();
        let zoom = |id: &'static str, title: &'static str, factor: f64, cx: &mut Context<Self>| {
            button(id, title).small().on_click(cx.listener(move |this, _, _, cx| {
                if let Some(editor) = this.video_editor.as_mut() {
                    let (start, end) = editor.wave_range();
                    let center = if (start..=end).contains(&editor.cursor) {
                        editor.cursor
                    } else {
                        (start + end) / 2.
                    };
                    editor.zoom(factor, center);
                    cx.notify();
                }
            }))
        };
        let selection_field = |index: usize, title: &'static str, cx: &mut Context<Self>| {
            let field = &editor.selection_fields[index];
            let focus = field.focus_handle(cx);
            div()
                .w(px(98.))
                .flex_shrink_0()
                .on_mouse_down_out(cx.listener(move |this, _, window, cx| {
                    if focus.is_focused(window) {
                        this.commit_selection(window, cx);
                        this.focus_player(window, cx);
                    }
                }))
                .child(Input::new(field).small().aria_label(title))
        };

        panel()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(heading("Audio"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(zoom("wave-zoom-out", "−", 2., cx))
                            .child(zoom("wave-zoom-in", "+", 0.5, cx))
                            .when(editable, |el| {
                                el.child(
                                    button("wave-zoom-area", "Selected area")
                                        .small()
                                        .selected(editor.wave_view.is_none())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(editor) = this.video_editor.as_mut() {
                                                editor.wave_view = None;
                                                cx.notify();
                                            }
                                        })),
                                )
                            })
                            .child(button("wave-zoom-all", "Whole video").small().on_click(cx.listener(
                                |this, _, _, cx| {
                                    if let Some(editor) = this.video_editor.as_mut() {
                                        editor.wave_view = Some((0., editor.duration));
                                        cx.notify();
                                    }
                                },
                            ))),
                    ),
            )
            .child(self.waveform_canvas(cx))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(label(model::sequence_time(view_start)))
                    .child(label(model::sequence_time(view_end))),
            )
            .when(!editable, |el| {
                el.child(label("Ctrl + scroll to zoom. Middle-drag to pan."))
            })
            .when(editable, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(label("Selection"))
                        .child(selection_field(0, "Selection start", cx))
                        .child(label("–"))
                        .child(selection_field(1, "Selection end", cx))
                        .child(
                            button("selection-clear", "Clear")
                                .small()
                                .ghost()
                                .disabled(!has_selection || selected.is_some())
                                .on_click(cx.listener(|this, _, window, cx| this.remove_region(window, cx))),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(label("Audio"))
                        .children(AudioEffect::ALL.into_iter().map(|effect| {
                            button(("audio-effect", effect as usize), effect.label())
                                .small()
                                .selected(selected == Some(effect))
                                .disabled(effect == AudioEffect::Mute && !has_selection)
                                .on_click(cx.listener(move |this, _, window, cx| this.apply_effect(effect, window, cx)))
                        }))
                        .child(
                            button("audio-effect-remove", "Remove")
                                .small()
                                .ghost()
                                .disabled(selected.is_none())
                                .on_click(cx.listener(|this, _, window, cx| this.remove_region(window, cx))),
                        ),
                )
                .child(label(
                    "Drag to select a range. Ctrl + scroll to zoom. Middle-drag to pan.",
                ))
            })
            .when(!filters.is_empty(), |el| {
                el.child(label(format!("Audio filters also heard in the player: {filters}")))
            })
            .when(!editor.regions.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .children(editor.regions.iter().enumerate().filter_map(|(index, region)| {
                            let part = region.clip(editor.start, editor.end)?;
                            Some(
                                button(
                                    ("audio-region", index),
                                    format!(
                                        "{}  {} – {}",
                                        region.effect.label(),
                                        model::sequence_time(part.start),
                                        model::sequence_time(part.end),
                                    ),
                                )
                                .small()
                                .selected(editor.selection == Selection::Region(index))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if let Some(editor) = this.video_editor.as_mut() {
                                        editor.selection = Selection::Region(index);
                                        editor.input_error = None;
                                        editor.sync_selection(window, cx);
                                        cx.notify();
                                    }
                                })),
                            )
                        })),
                )
            })
    }
}
