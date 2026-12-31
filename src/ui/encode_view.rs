use super::*;

impl EncoderApp {
    fn source_controls(&self, cx: &mut Context<Self>) -> Div {
        panel()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(heading("Source videos"))
                    .child(
                        button(
                            "browse-source",
                            if self.analyzing {
                                "Analyzing…"
                            } else {
                                "+ Select files"
                            },
                        )
                        .primary()
                        .disabled(self.analyzing)
                        .on_click(cx.listener(|this, _, window, cx| this.browse_sources(window, cx))),
                    ),
            )
            .when(self.form.sources.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(icon("file-video-camera", ACCENT))
                        .child(label("Select videos to add their sequences.")),
                )
            })
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap_2()
                    .child(control("Output directory", &self.form.directory))
                    .child(
                        button("browse-dir", "Browse…")
                            .on_click(cx.listener(|this, _, window, cx| this.browse_directory(window, cx))),
                    ),
            )
    }

    fn source_card(&self, index: usize, draft: &SourceDraft, cx: &mut Context<Self>) -> Div {
        let source = &draft.source;
        let container_end = source
            .media
            .duration()
            .map(model::sequence_time)
            .unwrap_or_else(|| "Unknown".into());
        let video_end = source
            .video_end()
            .map(model::sequence_time)
            .unwrap_or_else(|| "Unknown".into());

        panel()
            .gap_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .size(px(36.0))
                            .rounded_md()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("film", ACCENT)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(heading(filename(&source.path)))
                            .child(label(format!("Video ends at {video_end} · Container {container_end}"))),
                    )
                    .child(
                        button(("video-editor", index), "Video editor").small().on_click(
                            cx.listener(move |this, _, window, cx| this.open_video_editor(index, window, cx)),
                        ),
                    )
                    .child(
                        destructive_icon(
                            ("source-remove", index),
                            gpui_kit::assets::IconName::X,
                            "Remove source video",
                            cx,
                        )
                        .small()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.form.remove_source(index);
                            cx.notify();
                        })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(stream_select::stream_control("Video stream", &draft.video_selector))
                    .child(stream_select::stream_control("Audio stream", &draft.audio_selector)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .pt_3()
                    .child(heading("Sequences")),
            )
            .children(
                draft
                    .sequences
                    .iter()
                    .enumerate()
                    .map(|(sequence_index, sequence)| self.sequence_card(index, sequence_index, sequence, cx)),
            )
            .child(
                div().flex().justify_center().child(
                    Button::new(("sequence-add", index))
                        .icon(gpui_kit::component::IconName::Plus)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.form
                                .add_sequence(index, &this.presets.default_preset(), window, cx);
                            cx.notify();
                        })),
                ),
            )
    }

    fn sequence_card(
        &self,
        source_index: usize,
        sequence_index: usize,
        sequence: &SequenceDraft,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = sequence.name.entity_id();
        let target = SettingsTarget::Sequence(id);
        let name = read(&sequence.name, cx);
        let title = if name.trim().is_empty() {
            format!("Sequence {}", sequence_index + 1)
        } else {
            name.trim().to_owned()
        };
        let effects = model::clip_audio_regions(
            &sequence.audio_regions,
            sequence.start_time(cx).unwrap_or(0.0),
            sequence.end_time(cx).ok().flatten().unwrap_or(f64::INFINITY),
        );

        div()
            .id(("sequence", id))
            .flex()
            .flex_col()
            .gap_3()
            .rounded_lg()
            .border_1()
            .border_color(rgb(BORDER))
            .p_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(icon("file-video-camera", ACCENT))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(ACCENT))
                            .child(title),
                    )
                    .child(
                        destructive_icon("remove-sequence", gpui_kit::assets::IconName::X, "Remove sequence", cx)
                            .small()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.form.remove_sequence(source_index, sequence_index);
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(control("Output name", &sequence.name))
                    .child(control("Start", &sequence.start))
                    .child(control("End", &sequence.end)),
            )
            .when(!effects.is_empty(), |el| el.child(effects_label(&effects)))
            .child(self.preset_picker(target, cx))
            .child(self.settings_tabs(target, cx))
    }

    pub(super) fn new_view(&self, cx: &mut Context<Self>) -> Div {
        let mut view = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_4()
            .child(page_title(
                "New",
                "Add sequences and configure their encoding settings.",
            ))
            .child(self.source_controls(cx));

        view = view.children(
            self.form
                .sources
                .iter()
                .enumerate()
                .map(|(index, draft)| self.source_card(index, draft, cx)),
        );

        view
    }
}
