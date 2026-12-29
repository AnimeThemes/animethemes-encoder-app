use gpui_kit::assets::IconName;

use super::*;

impl EncoderApp {
    pub(super) fn save_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        for timestamp in [Timestamp::Start, Timestamp::End] {
            let dirty = self.video_editor.as_ref().is_some_and(|e| e.dirty[timestamp.index()]);
            if dirty && !self.commit_timestamp(timestamp, window, cx) {
                return false;
            }
        }
        if !self.commit_selection(window, cx) || !self.commit_video_selection(window, cx) {
            return false;
        }

        let Some(editor) = self.video_editor.as_mut() else {
            return false;
        };
        if editor.end <= editor.start {
            editor.input_error = Some("End must be after start.".into());
            cx.notify();
            return false;
        }

        match editor.target {
            Target::Sequence { id, .. } => {
                let sequence = self.form.sequence_mut(id);
                sequence.set_start(editor.start, window, cx);
                sequence.set_end(editor.end, window, cx);
                sequence.audio_regions = editor.regions.clone();
                sequence.video_regions.clone_from(&editor.video_regions);
            }
            Target::Job => {
                if let Some(edit) = &mut self.edit {
                    edit.start = editor.start;
                    edit.end = editor.end;
                    edit.audio_regions = editor.regions.clone();
                    edit.video_regions.clone_from(&editor.video_regions);
                }
            }
            Target::Result => {}
        }
        editor.input_error = None;
        cx.notify();
        true
    }

    fn load_editor_sequence(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.video_editor.as_mut() else {
            return;
        };
        let Target::Sequence { source, .. } = editor.target else {
            return;
        };
        let sequence = self.form.sequence(id);
        editor.target = Target::Sequence { source, id };
        editor.start = sequence.start_time(cx).unwrap_or(0.).clamp(0., editor.duration);
        editor.end = sequence
            .end_time(cx)
            .ok()
            .flatten()
            .unwrap_or(editor.duration)
            .clamp(editor.start, editor.duration);
        editor.regions = sequence.audio_regions.clone();
        editor.video_regions.clone_from(&sequence.video_regions);
        editor.player.variant = None;
        editor.selection = Selection::None;
        editor.video_selection = Selection::None;
        editor.wave_view = None;
        editor.drag = None;
        editor.sync_selection(window, cx);
        editor.sync_video_selection(window, cx);
        editor.sync_range(window, cx);
        let start = editor.start;
        self.focus_player(window, cx);
        self.seek_to(start, window, cx);
    }

    fn edit_editor_sequence(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        if self.save_editor(window, cx) {
            self.load_editor_sequence(id, window, cx);
        }
    }

    fn add_editor_sequence(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.save_editor(window, cx) {
            return;
        }
        let editor = self.video_editor.as_ref().unwrap();
        let Target::Sequence { source, .. } = editor.target else {
            return;
        };
        let start = if editor.end < editor.duration { editor.end } else { 0. };
        self.form
            .add_sequence(source, &self.presets.default_preset(), window, cx);
        let sequence = self.form.sources[source].sequences.last_mut().unwrap();
        sequence.set_start(start, window, cx);
        let id = sequence.name.entity_id();
        self.load_editor_sequence(id, window, cx);
    }

    fn delete_editor_sequence(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.video_editor.as_ref() else {
            return;
        };
        let Target::Sequence { source, id: current } = editor.target else {
            return;
        };
        let active = current == id;
        let Some(index) = self.form.sources[source]
            .sequences
            .iter()
            .position(|sequence| sequence.name.entity_id() == id)
        else {
            return;
        };
        self.form.remove_sequence(source, index);
        let sequences = &self.form.sources[source].sequences;
        if sequences.is_empty() {
            self.show(Page::New, cx);
        } else if active {
            let next = sequences[index.min(sequences.len() - 1)].name.entity_id();
            self.load_editor_sequence(next, window, cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn editor_heading(&self, cx: &App) -> Div {
        let editor = self.video_editor.as_ref().unwrap();
        let source_name = filename(&editor.source.path);
        let output = match editor.target {
            Target::Sequence { source, id } => {
                let draft = &self.form.sources[source];
                draft
                    .sequences
                    .iter()
                    .position(|sequence| sequence.name.entity_id() == id)
                    .map(|index| draft.output_name(index, cx))
            }
            Target::Job => self.edit.as_ref().map(|edit| {
                let name = read(&edit.name, cx);
                let name = name.trim();
                if name.is_empty() {
                    edit.original.base_name.clone()
                } else {
                    name.to_owned()
                }
            }),
            Target::Result => None,
        };
        if let Some(name) = output {
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(heading(format!("Editing {name}")).truncate())
                .child(label(source_name).truncate())
        } else {
            heading(source_name).truncate()
        }
    }

    pub(super) fn editor_sequences(&self, cx: &mut Context<Self>) -> Option<Div> {
        let editor = self.video_editor.as_ref()?;
        let Target::Sequence { source, id: current } = editor.target else {
            return None;
        };
        let draft = &self.form.sources[source];
        let sequences = &draft.sequences;

        let list = panel()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(heading("Sequences"))
                    .child(
                        button("video-editor-next", "+ Sequence")
                            .small()
                            .on_click(cx.listener(|this, _, window, cx| this.add_editor_sequence(window, cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .child(div().flex_1().child(label("Output name")))
                    .child(div().w(px(100.)).child(label("Start")))
                    .child(div().w(px(100.)).child(label("End")))
                    .child(div().w(px(56.))),
            )
            .children(sequences.iter().enumerate().map(|(index, sequence)| {
                let id = sequence.name.entity_id();
                let focus = sequence.name.focus_handle(cx);
                let active = id == current;
                let start = if active {
                    editor.start
                } else {
                    sequence.start_time(cx).unwrap_or(0.)
                };
                let end = if active {
                    editor.end
                } else {
                    sequence.end_time(cx).ok().flatten().unwrap_or(editor.duration)
                };
                div()
                    .id(("editor-sequence", id))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_2()
                    .map(|row| {
                        if active {
                            row.rounded_md().border_1().border_color(rgb(ACCENT))
                        } else {
                            row.border_t_1().border_color(rgb(BORDER))
                        }
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .on_mouse_down_out(cx.listener(move |this, _, window, cx| {
                                if focus.is_focused(window) {
                                    this.focus_player(window, cx);
                                }
                            }))
                            .child(Input::new(&sequence.name).small())
                            .when(read(&sequence.name, cx).trim().is_empty(), |el| {
                                el.child(label(draft.output_name(index, cx)))
                            }),
                    )
                    .child(
                        div()
                            .w(px(100.))
                            .flex_shrink_0()
                            .child(label(model::sequence_time(start)).when(active, |el| el.text_color(rgb(ACCENT)))),
                    )
                    .child(
                        div()
                            .w(px(100.))
                            .flex_shrink_0()
                            .child(label(model::sequence_time(end)).when(active, |el| el.text_color(rgb(ACCENT)))),
                    )
                    .child(
                        div()
                            .w(px(56.))
                            .flex_shrink_0()
                            .flex()
                            .justify_end()
                            .gap_1()
                            .when(active, |el| {
                                el.child(
                                    div()
                                        .size(px(24.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(icon("check", ACCENT)),
                                )
                            })
                            .when(!active, |el| {
                                el.child(edit_button("edit-editor-sequence", "Edit sequence").on_click(
                                    cx.listener(move |this, _, window, cx| this.edit_editor_sequence(id, window, cx)),
                                ))
                            })
                            .child(
                                destructive_icon("delete-editor-sequence", IconName::Trash, "Delete sequence", cx)
                                    .small()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.delete_editor_sequence(id, window, cx)
                                    })),
                            ),
                    )
            }));
        Some(list)
    }
}
