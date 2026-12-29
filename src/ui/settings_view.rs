use super::*;

#[derive(Clone, Copy)]
enum NumberList {
    Crf,
    Bitrate,
    MaxBitrate,
}

impl NumberList {
    fn key(self) -> &'static str {
        match self {
            Self::Crf => "crf",
            Self::Bitrate => "bitrate",
            Self::MaxBitrate => "max-bitrate",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Crf => "CRF (0–63)",
            Self::Bitrate => "Bitrate (kbps)",
            Self::MaxBitrate => "Maximum bitrate (kbps)",
        }
    }

    fn default(self) -> &'static str {
        match self {
            Self::Crf => "18",
            Self::Bitrate => "5600",
            Self::MaxBitrate => "6400",
        }
    }

    fn fields(self, settings: &SettingsForm) -> &[Field] {
        match self {
            Self::Crf => &settings.crfs,
            Self::Bitrate => &settings.bitrates,
            Self::MaxBitrate => &settings.max_bitrates,
        }
    }

    fn fields_mut(self, settings: &mut SettingsForm) -> &mut Vec<Field> {
        match self {
            Self::Crf => &mut settings.crfs,
            Self::Bitrate => &mut settings.bitrates,
            Self::MaxBitrate => &mut settings.max_bitrates,
        }
    }
}

impl EncoderApp {
    pub(super) fn settings_tabs(&self, target: SettingsTarget, cx: &mut Context<Self>) -> Div {
        let active = self.settings(target).tab;
        let tabs = [
            (SettingsTab::Vp9, "VP9"),
            (SettingsTab::Video, "Video filters"),
            (SettingsTab::Audio, "Audio filters"),
        ];

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .justify_center()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .children(tabs.into_iter().enumerate().map(|(index, (tab, title))| {
                        div()
                            .id(("settings-tab", index))
                            .px_4()
                            .py_2()
                            .cursor_pointer()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .border_b_2()
                            .border_color(rgb(if tab == active { ACCENT } else { BORDER }))
                            .text_color(rgb(if tab == active { ACCENT } else { MUTED }))
                            .hover(|style| style.text_color(rgb(TEXT)))
                            .child(title)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.settings_mut(target).tab = tab;
                                cx.notify();
                            }))
                    })),
            )
            .child(match active {
                SettingsTab::Vp9 => self.rate_panel(target, cx),
                SettingsTab::Video => self.filter_panel(target, true, cx),
                SettingsTab::Audio => self.filter_panel(target, false, cx),
            })
    }

    fn number_repeater(&self, list: NumberList, target: SettingsTarget, cx: &mut Context<Self>) -> Div {
        let fields = list.fields(self.settings(target));
        let readonly = self.settings_readonly(target);
        let values = fields.iter().enumerate().map(|(index, value)| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().w(px(70.)).child(Input::new(value).small().disabled(readonly)))
                .child(
                    destructive_icon(
                        format!("{}-remove-{index}", list.key()),
                        gpui_kit::assets::IconName::X,
                        "Remove value",
                        cx,
                    )
                    .small()
                    .disabled(readonly || fields.len() <= 1)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        list.fields_mut(this.settings_mut(target)).remove(index);
                        cx.notify();
                    })),
                )
        });
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(div().w(px(145.)).child(label(list.title())))
            .child(
                div().flex().flex_wrap().items_center().gap_1().children(values).child(
                    button(format!("{}-add", list.key()), "+")
                        .small()
                        .ghost()
                        .disabled(readonly)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let value = field(list.default(), "", window, cx);
                            list.fields_mut(this.settings_mut(target)).push(value);
                            cx.notify();
                        })),
                ),
            )
    }

    pub(super) fn rate_panel(&self, target: SettingsTarget, cx: &mut Context<Self>) -> Div {
        let settings = self.settings(target);
        let readonly = self.settings_readonly(target);
        let has_crf = settings.modes.iter().any(|m| *m != Mode::Cbr);
        let has_bitrate = settings.modes.iter().any(|m| *m != Mode::Vbr);
        let has_max = settings.modes.contains(&Mode::Cbr);

        let modes = [Mode::Vbr, Mode::Cbr, Mode::Cq]
            .into_iter()
            .enumerate()
            .map(|(index, mode)| {
                let selected = settings.modes.contains(&mode);
                let title = format!("{}  {}", if selected { "✓" } else { "+" }, mode.label());

                button(("mode", index), title)
                    .selected(selected)
                    .disabled(readonly)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let modes = &mut this.settings_mut(target).modes;
                        if modes.contains(&mode) {
                            modes.retain(|m| *m != mode);
                        } else {
                            modes.push(mode);
                        }
                        cx.notify();
                    }))
            })
            .collect::<Vec<_>>();

        let values = div()
            .flex()
            .flex_col()
            .gap_4()
            .when(has_crf, |el| {
                el.child(self.number_repeater(NumberList::Crf, target, cx))
            })
            .when(has_bitrate, |el| {
                el.child(self.number_repeater(NumberList::Bitrate, target, cx))
            })
            .when(has_max, |el| {
                el.child(self.number_repeater(NumberList::MaxBitrate, target, cx))
            });

        let limit_label = if settings.limit {
            "✓  Limit size to AnimeThemes standards"
        } else {
            "□  Limit size to AnimeThemes standards"
        };

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(label("Bitrate control modes"))
            .child(div().flex().gap_2().children(modes))
            .child(values)
            .child(
                div()
                    .w(px(180.0))
                    .child(control_with_disabled("Threads per encode", &settings.threads, readonly)),
            )
            .child(
                button("limit-size", limit_label)
                    .selected(settings.limit)
                    .disabled(readonly)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let settings = this.settings_mut(target);
                        settings.limit = !settings.limit;
                        cx.notify();
                    })),
            )
    }

    fn filter_panel(&self, target: SettingsTarget, video: bool, cx: &mut Context<Self>) -> Div {
        let settings = self.settings(target);
        let readonly = self.settings_readonly(target);
        let fields = if video {
            settings.filters.iter().map(|row| &row.value).collect::<Vec<_>>()
        } else {
            settings.audio.iter().collect::<Vec<_>>()
        };
        let presets = if video {
            model::video_filters()
        } else {
            [
                ("Fade in", "afade=d=0.5:curve=exp"),
                ("Fade out", "afade=t=out:st=89:d=1"),
                ("Mute", "volume=enable='between(t,0,1)':volume=0"),
            ]
            .into_iter()
            .map(|(name, graph)| VideoFilter {
                name: name.into(),
                graph: graph.into(),
            })
            .collect()
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .when(video, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().flex_1().child(label("Filtergraph")))
                        .child(div().w(px(180.)).child(label("Filename suffix")))
                        .child(div().w(px(28.))),
                )
            })
            .children(fields.into_iter().enumerate().map(|(index, filter)| {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(filter).disabled(readonly)))
                    .when(video, |el| {
                        el.child(
                            div()
                                .w(px(180.))
                                .child(Input::new(&settings.filters[index].suffix).disabled(readonly)),
                        )
                    })
                    .child(
                        destructive_icon(
                            ("filter-remove", index),
                            gpui_kit::assets::IconName::X,
                            "Remove filter",
                            cx,
                        )
                        .small()
                        .disabled(readonly)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let settings = this.settings_mut(target);
                            if video {
                                settings.filters.remove(index);
                            } else {
                                settings.audio.remove(index);
                            }
                            cx.notify();
                        })),
                    )
            }))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(presets.into_iter().enumerate().map(|(index, preset)| {
                        button(("filter-preset", index), format!("+ {}", preset.name))
                            .small()
                            .disabled(readonly)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if video {
                                    let row = VideoFilterField::new(Some(preset.clone()), window, cx);
                                    this.settings_mut(target).filters.push(row);
                                } else {
                                    let value = field(&preset.graph, "", window, cx);
                                    this.settings_mut(target).audio.push(value);
                                }
                                cx.notify();
                            }))
                    }))
                    .child(
                        button("filter-add", "+")
                            .small()
                            .disabled(readonly)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if video {
                                    let row = VideoFilterField::new(None, window, cx);
                                    this.settings_mut(target).filters.push(row);
                                } else {
                                    let value = field("", "", window, cx);
                                    this.settings_mut(target).audio.push(value);
                                }
                                cx.notify();
                            })),
                    ),
            )
    }
}
