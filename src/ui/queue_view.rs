use gpui_kit::assets::IconName;

use super::*;

const PROGRESS_WIDTH: f32 = 140.0;
const STATUS_WIDTH: f32 = 88.0;
/// Fits every action of a completed encode in one line.
const ACTIONS_WIDTH: f32 = 312.0;

impl EncoderApp {
    fn stat(&self, title: &str, count: usize, color: u32, symbol: &'static str) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .flex_1()
            .min_w_0()
            .rounded_lg()
            .border_1()
            .border_color(rgb(BORDER))
            .p_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(label(title.to_owned()))
                    .child(icon(symbol, color)),
            )
            .child(
                div()
                    .text_size(px(26.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(color))
                    .child(count.to_string()),
            )
    }

    pub(super) fn queue_view(&self, cx: &mut Context<Self>) -> Div {
        let pending = self.queue.count(Status::Queued);
        let active = self.queue.active();
        let ready = self.queue.count(Status::Available);
        let finished = self.queue.jobs.iter().filter(|j| j.status.finished()).count();
        let jobs = self
            .queue
            .jobs
            .iter()
            .filter(|job| match self.filter {
                Filter::All => true,
                Filter::Active => job.status.active(),
                Filter::Pending => matches!(job.status, Status::Available | Status::Queued | Status::Editing),
                Filter::Finished => job.status.finished(),
            })
            .collect::<Vec<_>>();
        let import = icon_button(
            "import-commands",
            IconName::Download,
            if self.importing {
                "Importing…"
            } else {
                "Import commands"
            },
        )
        .disabled(self.importing)
        .on_click(cx.listener(|this, _, window, cx| this.import_commands(window, cx)));

        let export = icon_button(
            "export-commands",
            IconName::Upload,
            if self.exporting { "Exporting…" } else { "Export TXT" },
        )
        .disabled(self.exporting || self.queue.jobs.is_empty())
        .on_click(cx.listener(|this, _, window, cx| {
            let jobs = this.queue.jobs.iter().map(|job| job.encode.clone()).collect();
            this.export_jobs(jobs, None, window, cx);
        }));

        let new = button("new-job", "+ New")
            .primary()
            .on_click(cx.listener(|this, _, _, cx| this.show(Page::New, cx)));

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(page_title("Queue", "Track progress and manage your encodes."))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(import)
                    .child(export)
                    .child(new),
            );

        let summary = div()
            .flex()
            .gap_3()
            .child(self.stat(
                "Encoding",
                active.saturating_sub(self.queue.count(Status::Paused)),
                ACCENT,
                "activity",
            ))
            .child(self.stat("Paused", self.queue.count(Status::Paused), YELLOW, "pause"))
            .child(self.stat("Queued", pending, YELLOW, "clock"))
            .child(self.stat("Available", ready, MUTED, "list-plus"))
            .child(self.stat("Completed", self.queue.count(Status::Done), GREEN, "circle-check"));

        let mut content = div()
            .flex()
            .flex_col()
            .gap_4()
            .w_full()
            .child(header)
            .child(summary)
            .child(self.queue_controls(active, ready, cx))
            .child(self.queue_filters(active, pending + ready, finished, cx));

        if jobs.is_empty() {
            content = content.child(
                panel()
                    .items_center()
                    .justify_center()
                    .min_h(px(245.0))
                    .gap_3()
                    .when(!self.queue.jobs.is_empty(), |el| el.child(label("No matching encodes")))
                    .when(self.queue.jobs.is_empty(), |el| {
                        el.child(
                            Button::new("empty-new")
                                .icon(gpui_kit::component::IconName::Plus)
                                .primary()
                                .on_click(cx.listener(|this, _, _, cx| this.show(Page::New, cx))),
                        )
                    }),
            );
        } else {
            content = content.child(
                div()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .px_4()
                            .py_2()
                            .border_b_1()
                            .border_color(rgb(BORDER))
                            .child(div().flex_1().child(label("Output file")))
                            .child(div().w(px(PROGRESS_WIDTH)).child(label("Progress")))
                            .child(div().w(px(STATUS_WIDTH)).child(label("Status")))
                            .child(div().w(px(ACTIONS_WIDTH)).child(label("Actions"))),
                    )
                    .children(jobs.into_iter().map(|job| self.job_row(job, cx))),
            );
        }
        content
    }

    fn queue_controls(&self, active: usize, ready: usize, cx: &mut Context<Self>) -> Div {
        let start_label = if self.queue.paused {
            "Start queue"
        } else {
            "Pause queue"
        };
        let start = icon_button(
            "toggle-queue",
            if self.queue.paused {
                IconName::Play
            } else {
                IconName::Pause
            },
            start_label,
        )
        .primary()
        .on_click(cx.listener(|this, _, _, cx| {
            this.queue.paused = !this.queue.paused;
            this.queue.tick();
            cx.notify();
        }));

        let enqueue = button("enqueue-all", "Queue available")
            .disabled(ready == 0)
            .on_click(cx.listener(|this, _, _, cx| {
                let errors = this.queue.enqueue_all();
                this.queue.tick();
                if errors.is_empty() {
                    cx.notify();
                } else {
                    this.notify(errors.join("\n"), true, cx);
                }
            }));

        let stop = destructive_icon(
            "stop-all",
            IconName::Square,
            "Stop all active encodes and pause the queue",
            cx,
        )
        .disabled(active == 0)
        .on_click(cx.listener(|this, _, _, cx| {
            this.queue.stop_all();
            cx.notify();
        }));

        let parallel = div()
            .flex()
            .items_center()
            .gap_2()
            .child(label("Parallel jobs"))
            .child(
                button("less-parallel", "−")
                    .small()
                    .disabled(self.queue.parallel <= 1)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.queue.parallel -= 1;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .w(px(26.0))
                    .text_center()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.queue.parallel.to_string()),
            )
            .child(
                button("more-parallel", "+")
                    .small()
                    .disabled(self.queue.parallel >= 32)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.queue.parallel += 1;
                        this.queue.tick();
                        cx.notify();
                    })),
            );

        let description = if self.queue.paused {
            "Queue paused"
        } else {
            "Queue active"
        };

        panel()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(start)
                            .child(enqueue)
                            .child(stop),
                    )
                    .child(parallel),
            )
            .child(div().text_xs().text_color(rgb(MUTED)).child(description))
    }

    fn queue_filters(&self, active: usize, pending: usize, finished: usize, cx: &mut Context<Self>) -> Div {
        let filters = [
            (Filter::All, format!("All ({})", self.queue.jobs.len())),
            (Filter::Active, format!("Active ({active})")),
            (Filter::Pending, format!("Pending ({pending})")),
            (Filter::Finished, format!("Finished ({finished})")),
        ];

        let tabs = filters.into_iter().enumerate().map(|(index, (filter, title))| {
            button(("filter", index), title)
                .small()
                .ghost()
                .selected(self.filter == filter)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.filter = filter;
                    cx.notify();
                }))
        });

        div()
            .flex()
            .items_center()
            .justify_between()
            .child(div().flex().gap_1().children(tabs))
            .child(
                button("clear-done", "Clear finished")
                    .small()
                    .ghost()
                    .disabled(finished == 0)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.queue.clear_finished();
                        this.selected_job = None;
                        cx.notify();
                    })),
            )
    }

    fn job_row(&self, job: &Job, cx: &mut Context<Self>) -> Div {
        let id = job.id;
        let status = job.status;
        let color = status_color(status);
        let progress = (job.progress.fraction * 100.0).clamp(0.0, 100.0);
        let selected = self.selected_job == Some(id);
        let details = format!(
            "{} · {} · {}",
            job.encode.mode.label(),
            if job.encode.mode == Mode::Cbr {
                format!("{}k", job.encode.bitrate)
            } else {
                format!("CRF {}", job.encode.crf)
            },
            job.encode.filter.name
        );
        let mut actions = div().w(px(ACTIONS_WIDTH)).flex().items_center().gap_1();
        if status.active() {
            let paused = matches!(status, Status::Paused | Status::Resuming);
            actions = actions.child(
                icon_button(
                    ("pause", id),
                    if paused { IconName::Play } else { IconName::Pause },
                    if paused { "Resume encode" } else { "Pause encode" },
                )
                .small()
                .disabled(!matches!(status, Status::Running | Status::Paused))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.queue.toggle_pause(id);
                    cx.notify();
                })),
            );
            actions = actions.child(
                destructive_icon(("stop", id), IconName::Square, "Stop encode", cx)
                    .small()
                    .disabled(status == Status::Stopping)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.queue.stop(id);
                        cx.notify();
                    })),
            );
        } else {
            if status.editable() {
                actions = actions.child(
                    edit_button(("edit", id), "Edit")
                        .on_click(cx.listener(move |this, _, window, cx| this.begin_edit(id, window, cx))),
                );
            }
            if matches!(status, Status::Available | Status::Stopped | Status::Failed) {
                actions = actions.child(
                    button(
                        ("enqueue", id),
                        if status == Status::Available { "Queue" } else { "Retry" },
                    )
                    .small()
                    .on_click(cx.listener(move |this, _, _, cx| match this.queue.enqueue(id) {
                        Ok(()) => {
                            this.queue.tick();
                            cx.notify();
                        }
                        Err(error) => this.notify(format!("{error:#}"), true, cx),
                    })),
                );
            }
            if status == Status::Queued {
                actions =
                    actions
                        .child(
                            button(("move-up", id), "↑")
                                .small()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.queue.move_up(id);
                                    cx.notify();
                                })),
                        )
                        .child(button(("unqueue", id), "Unqueue").small().on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.queue.stop(id);
                                cx.notify();
                            },
                        )));
            }
            if status == Status::Done {
                let path = job.output().to_owned();
                let output = path.clone();
                actions =
                    actions.child(button(("view", id), "View").small().on_click(
                        cx.listener(move |this, _, window, cx| this.open_result(output.clone(), window, cx)),
                    ));
                actions = actions.child(
                    button(("reveal", id), "Open")
                        .small()
                        .on_click(move |_, _, cx| cx.reveal_path(&path)),
                );
            }
            actions = actions.child(
                button(("clear-txt", id), "Clear TXT")
                    .small()
                    .disabled(self.exporting || status == Status::Editing)
                    .on_click(cx.listener(move |this, _, _, cx| match this.queue.clear_commands(id) {
                        Ok(path) => this.notify(format!("Command file saved as {}.", filename(&path)), false, cx),
                        Err(error) => this.notify(format!("{error:#}"), true, cx),
                    })),
            );
            if status == Status::Done {
                actions = actions.child(
                    button(("clear-webm", id), "Clear WebM")
                        .small()
                        .tooltip("Remove the settings from the WebM filename")
                        .disabled(!job.has_suffix())
                        .on_click(
                            cx.listener(move |this, _, _, cx| match this.queue.clear_output_name(id) {
                                Ok(path) => this.notify(format!("Renamed to {}.", filename(&path)), false, cx),
                                Err(error) => this.notify(format!("{error:#}"), true, cx),
                            }),
                        ),
                );
            }
            actions = actions.child(
                destructive_icon(("remove", id), IconName::X, "Remove encode from queue", cx)
                    .small()
                    .disabled(status == Status::Editing)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.queue.remove(id);
                        if this.selected_job == Some(id) {
                            this.selected_job = None;
                        }
                        cx.notify();
                    })),
            );
        }
        div()
            .flex()
            .flex_col()
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .child(
                        div()
                            .id(("inspect", id))
                            .flex_1()
                            .min_w_0()
                            .cursor_pointer()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(filename(job.output())),
                            )
                            .child(div().text_xs().text_color(rgb(MUTED)).truncate().child(details))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.selected_job = if this.selected_job == Some(id) { None } else { Some(id) };
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .w(px(PROGRESS_WIDTH))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .text_xs()
                                    .text_color(rgb(MUTED))
                                    .child(if job.progress.stage.is_empty() {
                                        "—".into()
                                    } else {
                                        job.progress.stage.clone()
                                    })
                                    .child(format!("{progress:.0}%")),
                            )
                            .child(
                                div().h(px(5.0)).w_full().bg(rgb(BORDER)).rounded_full().child(
                                    div()
                                        .h_full()
                                        .w(relative(progress as f32 / 100.0))
                                        .bg(rgb(color))
                                        .rounded_full(),
                                ),
                            )
                            .child(div().text_xs().text_color(rgb(MUTED)).child(if status.active() {
                                format!(
                                    "{} fps · {} · {}",
                                    job.progress.fps,
                                    job.progress.speed,
                                    size_label(job.progress.size)
                                )
                            } else {
                                size_label(job.progress.size)
                            })),
                    )
                    .child(
                        div()
                            .w(px(STATUS_WIDTH))
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().size(px(7.0)).rounded_full().bg(rgb(color)))
                            .child(div().text_xs().text_color(rgb(color)).child(status.label())),
                    )
                    .child(actions),
            )
            .when(selected, |el| {
                el.child(
                    div()
                        .px_4()
                        .pb_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child(format!("Source  {}", job.encode.source.path.display()))
                        .child(format!("Output  {}", job.output().display()))
                        .child(format!(
                            "Sequence  {} – {}   ·   {} threads",
                            model::time_label(job.encode.start),
                            model::time_label(job.encode.end),
                            job.encode.threads
                        ))
                        .child(format!(
                            "Time {} · FPS {} · Bitrate {} · Speed {} · {}",
                            model::time_label(job.progress.seconds),
                            job.progress.fps,
                            job.progress.bitrate,
                            job.progress.speed,
                            size_label(job.progress.size)
                        ))
                        .when_some(job.error.clone(), |el, error| {
                            el.child(
                                div()
                                    .bg(rgb(RED_BG))
                                    .rounded_md()
                                    .p_3()
                                    .text_color(rgb(RED))
                                    .child(error),
                            )
                        }),
                )
            })
    }
}
