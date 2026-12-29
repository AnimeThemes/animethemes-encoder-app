use gpui_kit::assets::IconName;

use super::*;

impl EncoderApp {
    pub(super) fn sidebar_width(&self) -> f32 {
        if self.sidebar_collapsed { 58. } else { 210. }
    }

    fn nav(
        &self,
        page: Page,
        title: &'static str,
        symbol: &'static str,
        glyph: IconName,
        cx: &mut Context<Self>,
    ) -> Div {
        let selected = self.page == page || (page == Page::Queue && self.page == Page::Edit);
        if self.sidebar_collapsed {
            return div().child(
                Button::new(title)
                    .icon(glyph)
                    .tooltip(title)
                    .accessibility_label(title)
                    .ghost()
                    .selected(selected)
                    .on_click(cx.listener(move |this, _, _, cx| this.show(page, cx))),
            );
        }
        div().child(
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
                .on_click(cx.listener(move |this, _, _, cx| this.show(page, cx))),
        )
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let collapsed = self.sidebar_collapsed;
        let toggle_label = if collapsed {
            "Expand sidebar"
        } else {
            "Collapse sidebar"
        };
        let toggle = Button::new("toggle-sidebar")
            .icon(if collapsed {
                IconName::PanelLeftOpen
            } else {
                IconName::PanelLeftClose
            })
            .ghost()
            .small()
            .tooltip(toggle_label)
            .accessibility_label(toggle_label)
            .on_click(cx.listener(|this, _, window, cx| {
                this.sidebar_collapsed = !this.sidebar_collapsed;
                this.schedule_player_resolution(window, cx);
                cx.notify();
            }));
        let update_label = if self.updating {
            "Updating…"
        } else {
            "Check for updates"
        };
        let update_check = Button::new("check-update")
            .small()
            .ghost()
            .disabled(self.updating)
            .on_click(cx.listener(|this, _, _, cx| this.check_updates(cx)));
        let update_check = if collapsed {
            update_check
                .icon(IconName::RefreshCw)
                .tooltip(update_label)
                .accessibility_label(update_label)
        } else {
            update_check.label(update_label)
        };
        div()
            .w(px(self.sidebar_width()))
            .flex_shrink_0()
            .h_full()
            .bg(rgb(SIDEBAR))
            .border_r_1()
            .border_color(rgb(BORDER))
            .flex()
            .flex_col()
            .py_4()
            .px(px(if collapsed { 8. } else { 16. }))
            .gap(if collapsed { px(12.) } else { px(20.) })
            .when(collapsed, |el| el.items_center())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(collapsed, |el| el.flex_col())
                    .child(
                        div()
                            .w(px(if collapsed { 34. } else { 42. }))
                            .h(px(38.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                svg()
                                    .path(crate::assets::LOGO)
                                    .w(px(if collapsed { 31. } else { 40. }))
                                    .h(px(24.0))
                                    .text_color(rgb(ACCENT)),
                            ),
                    )
                    .when(!collapsed, |el| {
                        el.child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(div().font_weight(FontWeight::SEMIBOLD).text_sm().child("AnimeThemes"))
                                .child(div().text_xs().text_color(rgb(MUTED)).child("Encoder")),
                        )
                    })
                    .child(toggle),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(self.nav(Page::Queue, "Queue", "list-video", IconName::ListVideo, cx))
                    .child(self.nav(Page::New, "New", "plus", IconName::Plus, cx))
                    .child(self.nav(
                        Page::Presets,
                        "Presets",
                        "sliders-horizontal",
                        IconName::SlidersHorizontal,
                        cx,
                    ))
                    .child(self.nav(Page::Validate, "Validation", "shield-check", IconName::ShieldCheck, cx))
                    .child(self.nav(Page::Notifications, "Notifications", "bell", IconName::Bell, cx)),
            )
            .child(div().flex_1())
            .child(update_check)
            .when_some(self.update.clone(), |el, update| {
                let title = format!("Update & restart ({})", update.version);
                let install = Button::new("install-update")
                    .primary()
                    .small()
                    .disabled(self.updating || self.ffmpeg_downloading)
                    .on_click(cx.listener(move |this, _, _, cx| this.install_update(update.clone(), cx)));
                el.child(if collapsed {
                    install
                        .icon(IconName::Download)
                        .tooltip(title.clone())
                        .accessibility_label(title)
                } else {
                    install.label(title)
                })
            })
            .child(self.ffmpeg_sidebar(cx))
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
        if self.page == Page::VideoEditor && self.player_fullscreen() {
            return self.fullscreen_video_view(cx);
        }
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
