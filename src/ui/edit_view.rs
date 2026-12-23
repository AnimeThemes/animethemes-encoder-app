use super::*;

impl EncoderApp {
    pub(super) fn begin_edit(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        match self.queue.begin_edit(id) {
            Ok((original, previous)) => {
                self.edit = Some(EditForm::new(id, previous, original, window, cx));
                self.show(Page::Edit, cx);
            }
            Err(error) => self.notify(format!("{error:#}"), true, cx),
        }
    }

    pub(super) fn apply_edit(&mut self, export: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.edit.as_ref() else {
            return;
        };

        let encodes = match edit.encodes(cx) {
            Ok(encodes) => encodes,
            Err(error) => {
                self.notify(format!("{error:#}"), true, cx);
                return;
            }
        };

        let command_file = edit.original.command_file.clone();
        let exported = encodes.clone();
        let result = self.queue.finish_edit(edit.id, encodes, edit.previous);

        match result {
            Ok(count) => {
                self.edit = None;
                self.page = Page::Queue;
                self.filter = Filter::All;
                self.queue.tick();
                self.notify(format!("Updated {count} encode(s)."), false, cx);

                if export {
                    let jobs = if let Some(file) = &command_file {
                        self.queue
                            .jobs
                            .iter()
                            .filter(|job| job.encode.command_file.as_ref() == Some(file))
                            .map(|job| job.encode.clone())
                            .collect()
                    } else {
                        exported
                    };
                    self.export_jobs(jobs, command_file, window, cx);
                }
            }
            Err(error) => self.notify(format!("{error:#}"), true, cx),
        }
    }

    pub(super) fn export_jobs(
        &mut self,
        jobs: Vec<model::Encode>,
        _original: Option<PathBuf>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.exporting || jobs.is_empty() {
            return;
        }

        self.exporting = true;
        cx.notify();
        let tools = self.tools.clone();
        let task = cx
            .background_executor()
            .spawn(async move { encoder::export_outputs(&tools, &jobs) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.exporting = false;
                match result {
                    Ok(()) => this.notify("Saved individual command files.", false, cx),
                    Err(error) => this.notify(format!("{error:#}"), true, cx),
                }
            });
        })
        .detach();
    }

    pub(super) fn edit_view(&self, cx: &mut Context<Self>) -> Div {
        let edit = self.edit.as_ref().expect("Edit page requires a job");
        let source = &edit.original.source;
        let encodes = edit.encodes(cx).unwrap_or_default();
        let existing = encodes.iter().any(|encode| encode.output.exists());
        let outputs = match &encodes[..] {
            [] => None,
            [encode] => Some(format!("Output  {}", filename(&encode.output))),
            [first, ..] => Some(format!(
                "Output  {} and {} more",
                filename(&first.output),
                encodes.len() - 1
            )),
        };
        let effects = model::clip_audio_regions(&edit.audio_regions, edit.start, edit.end);

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_4()
            .child(page_title(
                "Edit encode",
                "Update the settings of the selected queue job.",
            ))
            .child(
                panel()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(heading(filename(&source.path)))
                            .when(video_editor::available(source), |el| {
                                el.child(
                                    button("edit-video-editor", "Video editor")
                                        .small()
                                        .on_click(cx.listener(|this, _, window, cx| this.open_job_editor(window, cx))),
                                )
                            }),
                    )
                    .child(label(format!(
                        "Sequence {} – {}",
                        model::time_label(edit.start),
                        model::time_label(edit.end),
                    )))
                    .when(!effects.is_empty(), |el| el.child(effects_label(&effects)))
                    .when_some(edit.original.command_file.as_ref(), |el, path| {
                        el.child(label(format!("Imported from {}", path.display())))
                    })
                    .child(control("Output name", &edit.name))
                    .when_some(outputs, |el, outputs| el.child(label(outputs)))
                    .when(existing, |el| {
                        el.child(
                            div()
                                .text_color(rgb(YELLOW))
                                .text_xs()
                                .child("This output already exists. Use a different name or settings to encode again."),
                        )
                    }),
            )
            .child(self.preset_picker(SettingsTarget::Edit, cx))
            .child(panel().child(self.settings_tabs(SettingsTarget::Edit, cx)))
    }

    pub(super) fn edit_footer(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .px_6()
            .py_3()
            .border_t_1()
            .border_color(rgb(BORDER))
            .bg(rgb(SIDEBAR))
            .child(button("cancel-edit", "Cancel").on_click(cx.listener(|this, _, _, cx| this.show(Page::Queue, cx))))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        button("save-export-edit", "Save & export TXT")
                            .disabled(self.exporting)
                            .on_click(cx.listener(|this, _, window, cx| this.apply_edit(true, window, cx))),
                    )
                    .child(
                        button("save-edit", "Save changes")
                            .primary()
                            .on_click(cx.listener(|this, _, window, cx| this.apply_edit(false, window, cx))),
                    ),
            )
    }
}
