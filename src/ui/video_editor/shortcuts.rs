use gpui_kit::component::WindowExt;

use super::*;

#[derive(Clone, Copy)]
enum PlayerAction {
    Toggle,
    Seek(f64),
    Volume(f32),
    Frame(bool),
    Fullscreen,
    ExitFullscreen,
}

const SHORTCUTS: &[(&[&str], &str, &str, PlayerAction)] = &[
    (&["space", " ", "k"], "Space / K", "Play / pause", PlayerAction::Toggle),
    (&["left"], "←", "Back 5 seconds", PlayerAction::Seek(-5.)),
    (&["right"], "→", "Forward 5 seconds", PlayerAction::Seek(5.)),
    (&["up"], "↑", "Volume up 5%", PlayerAction::Volume(5.)),
    (&["down"], "↓", "Volume down 5%", PlayerAction::Volume(-5.)),
    (&[",", "comma"], ",", "Previous frame", PlayerAction::Frame(false)),
    (&[".", "period"], ".", "Next frame", PlayerAction::Frame(true)),
    (&["f"], "F", "Toggle full screen", PlayerAction::Fullscreen),
    (&["escape"], "Esc", "Exit full screen", PlayerAction::ExitFullscreen),
];

impl EncoderApp {
    pub(super) fn focus_player(&self, window: &mut Window, cx: &mut App) {
        if let Some(editor) = &self.video_editor {
            editor.focus.focus(window, cx);
        }
    }

    pub(super) fn set_preview_volume(&mut self, percent: f32, cx: &mut Context<Self>) {
        self.preview_volume = percent.clamp(0., 100.) / 100.;
        if let Some(playback) = self.video_editor.as_ref().and_then(|editor| editor.playback.as_ref()) {
            playback.set_volume(self.preview_volume);
        }
        cx.notify();
    }

    pub(super) fn video_shortcut(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() || window.has_active_dialog(cx) {
            return;
        }
        let Some((_, _, _, action)) = SHORTCUTS
            .iter()
            .find(|(keys, ..)| keys.contains(&event.keystroke.key.as_str()))
        else {
            return;
        };
        let Some(editor) = self.video_editor.as_ref() else {
            return;
        };
        if matches!(action, PlayerAction::ExitFullscreen) {
            if editor.player.fullscreen && !event.is_held {
                cx.stop_propagation();
                self.toggle_player_fullscreen(window, cx);
            }
            return;
        }
        let focused = |field: &Field| field.focus_handle(cx).is_focused(window);
        let editing_name = match editor.target {
            Target::Sequence { source, .. } => self.form.sources[source]
                .sequences
                .iter()
                .any(|sequence| focused(&sequence.name)),
            _ => false,
        };
        if editor.drag.is_some()
            || editing_name
            || editor
                .timestamps
                .iter()
                .chain(&editor.selection_fields)
                .chain(&editor.video_selection_fields)
                .any(focused)
        {
            return;
        }
        cx.stop_propagation();
        if event.is_held {
            return;
        }

        match *action {
            PlayerAction::Toggle => self.toggle_playback(window, cx),
            PlayerAction::Seek(offset) => self.seek_to(editor.cursor + offset, window, cx),
            PlayerAction::Volume(change) => {
                let percent = ((self.preview_volume * 100.).round() + change).clamp(0., 100.);
                editor
                    .volume
                    .update(cx, |volume, cx| volume.set_value(percent, window, cx));
                self.set_preview_volume(percent, cx);
            }
            PlayerAction::Frame(forward) => {
                let (start, end) = editor.limits();
                let current = frame_at(&editor.times, editor.cursor).unwrap_or(editor.cursor);
                if let Some(next) =
                    adjacent_frame(&editor.times, current, forward).filter(|time| (start..=end).contains(time))
                {
                    self.preview_at(next, window, cx);
                }
            }
            PlayerAction::Fullscreen => self.toggle_player_fullscreen(window, cx),
            PlayerAction::ExitFullscreen => {}
        }
    }

    pub(super) fn shortcuts_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("video-shortcuts")
            .icon(gpui_kit::assets::IconName::Keyboard)
            .small()
            .tooltip("Keyboard shortcuts")
            .accessibility_label("Keyboard shortcuts")
            .on_click(cx.listener(|this, _, window, cx| {
                this.focus_player(window, cx);
                window.open_dialog(cx, |dialog, _, _| {
                    dialog
                        .title("Keyboard shortcuts")
                        .width(px(380.))
                        .child(div().flex().flex_col().gap_2().children(SHORTCUTS.iter().map(
                            |(_, keys, description, _)| {
                                div()
                                    .flex()
                                    .justify_between()
                                    .gap_3()
                                    .child(*description)
                                    .child(div().rounded_md().bg(rgb(BORDER)).px_2().py_1().text_sm().child(*keys))
                            },
                        )))
                });
            }))
    }
}
