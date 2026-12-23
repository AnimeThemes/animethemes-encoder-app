use super::*;

impl EncoderApp {
    pub(super) fn validation_view(&self, cx: &mut Context<Self>) -> Div {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(page_title(
                        "Validation",
                        "Check files against AnimeThemes encoding standards.",
                    ))
                    .child(
                        button(
                            "validate",
                            if self.validation_running {
                                "Validating…"
                            } else {
                                "+ Select files"
                            },
                        )
                        .primary()
                        .disabled(self.validation_running)
                        .on_click(cx.listener(|this, _, window, cx| this.validate_files(window, cx))),
                    ),
            )
            .when(self.validation.is_empty(), |el| {
                el.child(
                    panel()
                        .items_center()
                        .min_h(px(200.0))
                        .justify_center()
                        .child(icon("shield-check", ACCENT))
                        .child(heading("No files validated"))
                        .child(label("Select WebMs to check video, audio, loudness, and size.")),
                )
            })
            .children(self.validation.iter().map(|entry| {
                let mut card = panel().child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(icon("file-video-camera", ACCENT))
                        .child(heading(filename(&entry.path))),
                );
                match &entry.issues {
                    Ok(issues) if issues.is_empty() => {
                        card = card.child(div().text_color(rgb(GREEN)).child("✓  Validation passed"))
                    }
                    Ok(issues) => {
                        card = card
                            .child(
                                div()
                                    .text_color(rgb(YELLOW))
                                    .child(format!("{} issue(s)", issues.len())),
                            )
                            .children(
                                issues
                                    .iter()
                                    .map(|issue| div().text_sm().text_color(rgb(MUTED)).child(format!("• {issue}"))),
                            )
                    }
                    Err(error) => card = card.child(div().text_color(rgb(RED)).text_sm().child(error.clone())),
                }
                card.child(label(entry.path.to_string_lossy().to_string()))
            }))
    }
}
