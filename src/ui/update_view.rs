use super::*;
use crate::updater::{self, Update};

impl EncoderApp {
    pub(super) fn check_updates(&mut self, cx: &mut Context<Self>) {
        if self.updating {
            return;
        }
        self.updating = true;
        cx.notify();
        let task = cx.background_executor().spawn(async move { updater::check() });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.updating = false;
                match result {
                    Ok(Some(update)) => {
                        this.notify(format!("Version {} available.", update.version), false, cx);
                        this.update = Some(update);
                    }
                    Ok(None) => this.notify("The app is up to date.", false, cx),
                    Err(error) => this.notify(format!("{error:#}"), true, cx),
                }
            });
        })
        .detach();
    }
    pub(super) fn install_update(&mut self, update: Update, cx: &mut Context<Self>) {
        if self.ffmpeg_downloading {
            return;
        }
        if self.queue.active() > 0 || self.queue.jobs.iter().any(|j| j.status == Status::Queued) {
            self.notify("Finish or stop queued encodes before restarting.", true, cx);
            return;
        }
        self.updating = true;
        cx.notify();
        let task = cx.background_executor().spawn(async move { updater::prepare(update) });
        cx.spawn(async move |view, cx| {
            let result = task.await;
            let _ = view.update(cx, |this, cx| {
                this.updating = false;
                if this.queue.active() > 0 || this.queue.jobs.iter().any(|j| j.status == Status::Queued) {
                    this.notify("Update downloaded. Stop active jobs before restarting.", true, cx);
                    return;
                }
                match result.and_then(updater::install) {
                    Ok(()) => cx.quit(),
                    Err(error) => this.notify(format!("{error:#}"), true, cx),
                }
            });
        })
        .detach();
    }
}
