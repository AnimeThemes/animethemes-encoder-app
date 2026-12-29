#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod assets;
mod download;
mod encoder;
mod model;
mod notifications;
mod queue;
mod ui;
mod updater;

use gpui_kit::*;

fn main() {
    gpui_kit::application().with_assets(crate::assets::AppAssets).run(|cx| {
        gpui_kit::init(cx);
        ui::theme::apply(cx);
        let bounds = Bounds::centered(None, size(px(1240.0), px(840.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(930.0), px(620.0))),
            app_id: Some("moe.animethemes.encoder".into()),
            titlebar: Some(TitlebarOptions {
                title: Some("AnimeThemes Encoder".into()),
                appears_transparent: false,
                traffic_light_position: None,
            }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| ui::EncoderApp::new(window, cx)))
            .detach_and_log_err(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
