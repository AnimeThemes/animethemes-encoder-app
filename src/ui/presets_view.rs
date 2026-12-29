use gpui_kit::component::IndexPath;
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState};

use super::*;
use crate::model::BuiltinPreset;

#[derive(Clone, PartialEq, Eq)]
pub(super) enum PresetOption {
    Builtin(BuiltinPreset),
    Saved(String),
}

impl SelectItem for PresetOption {
    type Value = Self;

    fn title(&self) -> SharedString {
        match self {
            Self::Builtin(preset) => preset.name().into(),
            Self::Saved(name) => saved_label(name).into(),
        }
    }

    fn value(&self) -> &Self {
        self
    }
}

fn saved_label(name: &str) -> String {
    if BuiltinPreset::ALL.iter().any(|preset| preset.name() == name) {
        format!("{name} (Custom)")
    } else {
        name.to_owned()
    }
}

pub(super) type PresetSelector = Entity<SelectState<SearchableVec<PresetOption>>>;

fn preset_options(library: &model::PresetLibrary) -> Vec<PresetOption> {
    BuiltinPreset::ALL
        .into_iter()
        .map(PresetOption::Builtin)
        .chain(
            library
                .presets
                .iter()
                .map(|preset| PresetOption::Saved(preset.name.clone())),
        )
        .collect()
}

fn selected_preset(library: &model::PresetLibrary) -> PresetOption {
    match library.selected_saved() {
        Some(preset) => PresetOption::Saved(preset.name.clone()),
        None => PresetOption::Builtin(library.default_builtin.unwrap_or_default()),
    }
}

impl EncoderApp {
    pub(super) fn default_preset_selector(
        library: &model::PresetLibrary,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (PresetSelector, Subscription) {
        let options = preset_options(library);
        let selected = selected_preset(library);
        let index = options
            .iter()
            .position(|option| *option == selected)
            .map(IndexPath::new);
        let selector = cx.new(|cx| SelectState::new(SearchableVec::new(options), index, window, cx));
        let subscription = cx.subscribe_in(
            &selector,
            window,
            |this, _, event: &SelectEvent<SearchableVec<PresetOption>>, window, cx| {
                if let SelectEvent::Confirm(Some(option)) = event {
                    let mut library = this.presets.clone();
                    match option {
                        PresetOption::Builtin(preset) => {
                            library.default_builtin = Some(*preset);
                            library.default_name = None;
                        }
                        PresetOption::Saved(name) => {
                            library.default_builtin = None;
                            library.default_name = Some(name.clone());
                        }
                    }
                    let result = if selected_preset(&library) == *option {
                        library.save()
                    } else {
                        Err(anyhow::anyhow!("Select a valid saved preset."))
                    };
                    match result {
                        Ok(()) => {
                            this.presets = library;
                            cx.notify();
                        }
                        Err(error) => {
                            this.refresh_default_preset_selector(window, cx);
                            this.notify(format!("Could not save default preset: {error:#}"), true, cx);
                        }
                    }
                }
            },
        );
        (selector, subscription)
    }

    pub(super) fn refresh_default_preset_selector(&self, window: &mut Window, cx: &mut Context<Self>) {
        let options = preset_options(&self.presets);
        let selected = selected_preset(&self.presets);
        self.default_preset_selector.update(cx, |selector, cx| {
            selector.set_items(SearchableVec::new(options), window, cx);
            selector.set_selected_value(&selected, window, cx);
        });
    }

    pub(super) fn preset_picker(&self, target: SettingsTarget, cx: &mut Context<Self>) -> Div {
        let presets = BuiltinPreset::ALL
            .into_iter()
            .map(|preset| (preset.settings(), preset.name().to_owned()))
            .chain(self.presets.presets.iter().cloned().map(|preset| {
                let label = saved_label(&preset.name);
                (preset, label)
            }));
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
                    .children(presets.enumerate().map(|(i, (preset, title))| {
                        button(("load-preset", i), title.clone()).small().on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.settings_mut(target).apply(&preset, window, cx);
                                this.notify(format!("Loaded preset {title}."), false, cx);
                            },
                        ))
                    })),
            )
    }

    pub(super) fn save_panel(&self, target: SettingsTarget, cx: &mut Context<Self>) -> Div {
        let readonly = self.settings_readonly(target);
        panel()
            .child(heading("Save preset"))
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap_2()
                    .child(control_with_disabled(
                        "Name",
                        &self.settings(target).preset_name,
                        readonly,
                    ))
                    .child(
                        button("save-preset", "Save")
                            .primary()
                            .disabled(readonly)
                            .on_click(cx.listener(move |this, _, window, cx| this.save_preset(target, window, cx))),
                    ),
            )
            .child(label(if readonly {
                "Built-in presets are read-only."
            } else {
                "Use an existing name to update a custom preset."
            }))
    }

    pub(super) fn presets_view(&self, cx: &mut Context<Self>) -> Div {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_4()
            .child(page_title("Presets", "Reusable settings for your next batches."))
            .child(
                panel()
                    .child(heading("Default preset"))
                    .child(Select::new(&self.default_preset_selector).w_full()),
            )
            .child(
                panel()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(heading("Available presets"))
                            .child(button("new-preset", "New preset").small().on_click(cx.listener(
                                |this, _, window, cx| {
                                    let preset = Preset {
                                        name: String::new(),
                                        ..Preset::default()
                                    };
                                    this.preset_editor.apply(&preset, window, cx);
                                    this.preset_readonly = false;
                                    cx.notify();
                                },
                            ))),
                    )
                    .children(
                        BuiltinPreset::ALL
                            .into_iter()
                            .map(|preset| (preset.settings(), false))
                            .chain(self.presets.presets.iter().cloned().map(|p| (p, true)))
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
                                let title = if editable { saved_label(&name) } else { name.clone() };
                                let preview = preset.clone();
                                div()
                                    .id(("available-preset", i))
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .border_t_1()
                                    .border_color(rgb(BORDER))
                                    .pt_3()
                                    .when(!editable, |row| {
                                        row.cursor_pointer().on_click(cx.listener(move |this, _, window, cx| {
                                            this.preset_editor.apply(&preview, window, cx);
                                            this.preset_readonly = true;
                                            cx.notify();
                                        }))
                                    })
                                    .child(icon("sliders-horizontal", ACCENT))
                                    .child(
                                        div()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .child(div().font_weight(FontWeight::MEDIUM).child(title))
                                            .child(label(description)),
                                    )
                                    .child(edit_button(("edit-preset", i), "Edit").disabled(!editable).on_click(
                                        cx.listener(move |this, _, window, cx| {
                                            this.preset_editor.apply(&preset, window, cx);
                                            this.preset_readonly = false;
                                            cx.notify();
                                        }),
                                    ))
                                    .when(editable, |el| {
                                        el.child(
                                            destructive_icon(
                                                ("delete-preset", i),
                                                gpui_kit::assets::IconName::Trash,
                                                "Delete preset",
                                                cx,
                                            )
                                            .small()
                                            .on_click(cx.listener(
                                                move |this, _, window, cx| this.delete_preset(&name, window, cx),
                                            )),
                                        )
                                    })
                            }),
                    ),
            )
            .child(panel().child(self.settings_tabs(SettingsTarget::Preset, cx)))
            .child(self.save_panel(SettingsTarget::Preset, cx))
    }
}
