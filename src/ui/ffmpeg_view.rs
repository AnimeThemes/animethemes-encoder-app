use super::*;

impl EncoderApp {
    fn ffmpeg_in_use(&self) -> bool {
        self.queue.active() > 0
            || self.analyzing
            || self.importing
            || self.exporting
            || self.validation_running
            || self.video_editor.is_some()
    }

    fn download_or_install_ffmpeg(&mut self, cx: &mut Context<Self>) {
        if self.ffmpeg_downloading || self.updating || !encoder::download_supported() {
            return;
        }
        if self.ffmpeg_download.is_some() {
            self.install_ffmpeg(cx);
            return;
        }

        self.ffmpeg_downloading = true;
        cx.notify();
        let download = cx.background_executor().spawn(async { encoder::download_ffmpeg() });
        cx.spawn(async move |view, cx| {
            let result = download.await;
            let _ = view.update(cx, |this, cx| {
                this.ffmpeg_downloading = false;
                match result {
                    Ok(download) => {
                        this.ffmpeg_download = Some(download);
                        this.install_ffmpeg(cx);
                    }
                    Err(error) => this.notify(format!("{error:#}"), true, cx),
                }
            });
        })
        .detach();
    }

    fn install_ffmpeg(&mut self, cx: &mut Context<Self>) {
        if self.ffmpeg_in_use() {
            self.notify(
                "FFmpeg is ready to install. Finish active tasks and close the video editor first.",
                false,
                cx,
            );
            return;
        }
        let Some(download) = self.ffmpeg_download.as_ref() else {
            return;
        };
        match download.install() {
            Ok(tools) => {
                self.ffmpeg_download = None;
                self.queue.set_tools(tools.clone());
                self.tools = tools;
                let version = encoder::recommended_version();
                self.ffmpeg_version = Some(Ok(encoder::ToolVersion {
                    version: version.clone(),
                    matches_pin: true,
                    app_local: true,
                }));
                self.notify(format!("FFmpeg {version} installed in the app folder."), false, cx);
            }
            Err(error) => self.notify(format!("{error:#}"), true, cx),
        }
    }

    pub(super) fn ffmpeg_sidebar(&self, cx: &mut Context<Self>) -> Div {
        let current = self.ffmpeg_version.as_ref().and_then(|status| status.as_ref().ok());
        let installed = current.is_some_and(|status| status.app_local && status.matches_pin);
        let description = match &self.ffmpeg_version {
            None => "Detecting FFmpeg…".into(),
            Some(Ok(status)) => {
                let location = if status.app_local { "app folder" } else { "system" };
                format!("FFmpeg {} · {location}", status.version)
            }
            Some(Err(error)) => error.clone(),
        };
        let title = if self.ffmpeg_downloading {
            "Downloading FFmpeg…"
        } else if self.ffmpeg_download.is_some() {
            "Install FFmpeg"
        } else if current.is_some_and(|status| !status.matches_pin) {
            "Update FFmpeg"
        } else {
            "Download FFmpeg"
        };
        let can_download = encoder::download_supported() && !installed;
        let download = Button::new("download-ffmpeg")
            .small()
            .disabled(
                self.ffmpeg_downloading
                    || self.ffmpeg_version.is_none()
                    || self.updating
                    || (self.ffmpeg_download.is_some() && self.ffmpeg_in_use()),
            )
            .on_click(cx.listener(|this, _, _, cx| this.download_or_install_ffmpeg(cx)));
        if self.sidebar_collapsed {
            return div().when(can_download, |el| {
                el.child(
                    download
                        .icon(gpui_kit::assets::IconName::Film)
                        .tooltip(format!("{title} · {description}"))
                        .accessibility_label(title),
                )
            });
        }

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
                        if current.is_some_and(|v| v.matches_pin) {
                            GREEN
                        } else {
                            YELLOW
                        },
                    )))
                    .child(div().flex_1().min_w_0().child(description)),
            )
            .when(can_download, |el| el.child(download.label(title)))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
            )
    }
}
