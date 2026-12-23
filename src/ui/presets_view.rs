use super::*;

impl EncoderApp {
    pub(super) fn preset_picker(&self, target: SettingsTarget, cx: &mut Context<Self>) -> Div {
        let presets = std::iter::once(Preset::default()).chain(self.presets.iter().cloned());
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(label("Load preset"))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(presets.enumerate().map(|(i, preset)| {
                        button(("load-preset", i), preset.name.clone())
                            .small()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.settings_mut(target).apply(&preset, window, cx);
                                this.notify(format!("Loaded preset {}.", preset.name), false, cx);
                            }))
                    })),
            )
    }

    pub(super) fn save_panel(&self, target: SettingsTarget, cx: &mut Context<Self>) -> Div {
        panel()
            .child(heading("Save preset"))
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap_2()
                    .child(control("Name", &self.settings(target).preset_name))
                    .child(
                        button("save-preset", "Save")
                            .primary()
                            .on_click(cx.listener(move |this, _, _, cx| this.save_preset(target, cx))),
                    ),
            )
            .child(label("Use an existing name to update a custom preset."))
    }

    pub(super) fn presets_view(&self, cx: &mut Context<Self>) -> Div {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_4()
            .child(page_title("Presets", "Reusable settings for your next batches."))
            .child(
                panel().child(heading("Available presets")).children(
                    std::iter::once((Preset::default(), false))
                        .chain(self.presets.iter().cloned().map(|p| (p, true)))
                        .enumerate()
                        .map(|(i, (preset, editable))| {
                            let modes = preset.modes.iter().map(|m| m.label()).collect::<Vec<_>>().join(" / ");
                            let description = format!(
                                "{modes} · CRF {} · {} filter(s) · {} threads",
                                lists(&preset.crfs),
                                preset.filters.len(),
                                preset.threads
                            );
                            let name = preset.name.clone();
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .border_t_1()
                                .border_color(rgb(BORDER))
                                .pt_3()
                                .child(icon("sliders-horizontal", ACCENT))
                                .child(
                                    div()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(div().font_weight(FontWeight::MEDIUM).child(preset.name.clone()))
                                        .child(label(description)),
                                )
                                .child(
                                    if editable {
                                        edit_button(("edit-preset", i), "Edit")
                                    } else {
                                        button(("edit-preset", i), "Load").small()
                                    }
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.settings_mut(SettingsTarget::Preset).apply(&preset, window, cx);
                                            cx.notify();
                                        },
                                    )),
                                )
                                .when(editable, |el| {
                                    el.child(
                                        button(("delete-preset", i), "Delete")
                                            .small()
                                            .danger()
                                            .outline()
                                            .on_click(cx.listener(move |this, _, _, cx| this.delete_preset(&name, cx))),
                                    )
                                })
                        }),
                ),
            )
            .child(panel().child(self.settings_tabs(SettingsTarget::Preset, cx)))
            .child(self.save_panel(SettingsTarget::Preset, cx))
            .child(
                button("use-preset", "Use as default settings")
                    .primary()
                    .on_click(cx.listener(|this, _, window, cx| match this.preset_editor.preset(cx) {
                        Ok(preset) => {
                            this.form.defaults.apply(&preset, window, cx);
                            this.show(Page::New, cx);
                        }
                        Err(error) => this.notify(format!("{error:#}"), true, cx),
                    })),
            )
    }
}
