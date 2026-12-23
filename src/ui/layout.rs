use super::*;

impl EncoderApp {
    fn nav(&self, page: Page, title: &str, symbol: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
        let selected = self.page == page || (page == Page::Queue && self.page == Page::Edit);
        div()
            .id(title.to_owned())
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .py_2()
            .rounded_md()
            .cursor_pointer()
            .text_size(px(13.0))
            .bg(rgb(if selected { ACCENT_DARK } else { SIDEBAR }))
            .text_color(rgb(if selected { ACCENT } else { MUTED }))
            .hover(|style| style.bg(rgb(BORDER)))
            .child(icon(symbol, if selected { ACCENT } else { MUTED }))
            .child(div().flex_1().child(title.to_owned()))
            .when(page == Page::Queue, |el| {
                el.child(div().text_xs().child(self.queue.active().to_string()))
            })
            .on_click(cx.listener(move |this, _, _, cx| this.show(page, cx)))
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        div()
            .w(px(210.0))
            .flex_shrink_0()
            .h_full()
            .bg(rgb(SIDEBAR))
            .border_r_1()
            .border_color(rgb(BORDER))
            .flex()
            .flex_col()
            .p_4()
            .gap_5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .w(px(47.0))
                            .h(px(38.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                svg()
                                    .path(crate::assets::LOGO)
                                    .w(px(43.0))
                                    .h(px(24.0))
                                    .text_color(rgb(ACCENT)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(div().font_weight(FontWeight::SEMIBOLD).text_sm().child("AnimeThemes"))
                            .child(div().text_xs().text_color(rgb(MUTED)).child("Encoder")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(self.nav(Page::Queue, "Queue", "list-video", cx))
                    .child(self.nav(Page::New, "New", "plus", cx))
                    .child(self.nav(Page::Presets, "Presets", "sliders-horizontal", cx))
                    .child(self.nav(Page::Validate, "Validation", "shield-check", cx))
                    .child(self.nav(Page::Notifications, "Notifications", "bell", cx)),
            )
            .child(div().flex_1())
            .child(
                button(
                    "check-update",
                    if self.updating {
                        "Updating…"
                    } else {
                        "Check for updates"
                    },
                )
                .small()
                .ghost()
                .disabled(self.updating)
                .on_click(cx.listener(|this, _, _, cx| this.check_updates(cx))),
            )
            .when_some(self.update.clone(), |el, update| {
                el.child(
                    button("install-update", format!("Update & restart ({})", update.version))
                        .primary()
                        .small()
                        .disabled(self.updating)
                        .on_click(cx.listener(move |this, _, _, cx| this.install_update(update.clone(), cx))),
                )
            })
            .child(
                div()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .pt_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(label("FFmpeg"))
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap_2()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(div().mt_1().size(px(7.0)).rounded_full().bg(rgb(
                                if self.version.starts_with("FFmpeg ")
                                    && !self.version.starts_with("FFmpeg unavailable")
                                {
                                    GREEN
                                } else {
                                    YELLOW
                                },
                            )))
                            .child(div().flex_1().min_w_0().child(self.version.clone())),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
                    ),
            )
    }

    fn footer(&self, cx: &mut Context<Self>) -> Div {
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
            .child(label(format!(
                "{} video(s) · {} sequence(s)",
                self.form.sources.len(),
                self.form.sequence_count()
            )))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        button("save-available", "Add as available")
                            .disabled(self.form.sequence_count() == 0)
                            .on_click(cx.listener(|this, _, _, cx| this.add_encodes(false, false, cx))),
                    )
                    .child(
                        button("add-queue", "Add to queue")
                            .disabled(self.form.sequence_count() == 0)
                            .on_click(cx.listener(|this, _, _, cx| this.add_encodes(true, false, cx))),
                    )
                    .child(
                        button("encode-now", "Encode now")
                            .primary()
                            .disabled(self.form.sequence_count() == 0)
                            .on_click(cx.listener(|this, _, _, cx| this.add_encodes(true, true, cx))),
                    ),
            )
    }
}

impl Render for EncoderApp {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = match self.page {
            Page::Queue => self.queue_view(cx),
            Page::New => self.new_view(cx),
            Page::VideoEditor => self.video_editor_view(cx),
            Page::Edit => self.edit_view(cx),
            Page::Presets => self.presets_view(cx),
            Page::Validate => self.validation_view(cx),
            Page::Notifications => self.notification_view(cx),
        };
        div()
            .flex()
            .size_full()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .text_size(px(14.0))
            .child(self.sidebar(cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .when_some(self.notice.clone(), |el, (notice, error)| {
                        el.child(
                            div()
                                .mx_6()
                                .mt_4()
                                .px_3()
                                .py_2()
                                .rounded_md()
                                .border_1()
                                .border_color(rgb(if error { RED } else { ACCENT_ACTIVE }))
                                .bg(rgb(if error { RED_BG } else { ACCENT_DARK }))
                                .text_color(rgb(if error { RED } else { GREEN }))
                                .flex()
                                .items_start()
                                .gap_2()
                                .child(div().flex_1().text_sm().child(notice))
                                .child(button("dismiss-notice", "×").small().ghost().on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.notice = None;
                                        cx.notify();
                                    },
                                ))),
                        )
                    })
                    .child(
                        div()
                            .id(match self.page {
                                Page::Queue => "queue-scroll",
                                Page::New => "new-scroll",
                                Page::VideoEditor => "video-editor-scroll",
                                Page::Edit => "edit-scroll",
                                Page::Presets => "presets-scroll",
                                Page::Validate => "validate-scroll",
                                Page::Notifications => "notifications-scroll",
                            })
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p_6()
                            .child(page),
                    )
                    .when(self.page == Page::New, |el| el.child(self.footer(cx)))
                    .when(self.page == Page::Edit, |el| el.child(self.edit_footer(cx))),
            )
    }
}
