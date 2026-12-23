use super::*;
use crate::notifications::Preferences;

impl EncoderApp {
    pub(super) fn notification_view(&self, cx: &mut Context<Self>) -> Div {
        let preferences = self.queue.notifications;
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(page_title("Notifications", ""))
            .child(
                panel().children(
                    [
                        ("Encode started", preferences.started, 0),
                        ("Encode completed", preferences.completed, 1),
                        ("Encode failed", preferences.failed, 2),
                    ]
                    .into_iter()
                    .map(|(title, enabled, index)| {
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(heading(title))
                            .child(
                                button(("notify", index as usize), if enabled { "On" } else { "Off" })
                                    .selected(enabled)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let mut preferences = this.queue.notifications;
                                        match index {
                                            0 => preferences.started = !preferences.started,
                                            1 => preferences.completed = !preferences.completed,
                                            _ => preferences.failed = !preferences.failed,
                                        }
                                        match Preferences::save(preferences) {
                                            Ok(()) => {
                                                this.queue.notifications = preferences;
                                                cx.notify();
                                            }
                                            Err(error) => this.notify(error.to_string(), true, cx),
                                        }
                                    })),
                            )
                    }),
                ),
            )
    }
}
