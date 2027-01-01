use super::*;

struct Request {
    generation: u64,
    time: f64,
    effects: String,
    compare: bool,
    size: encoder::PreviewSize,
    history_start: Option<f64>,
}

#[derive(Default)]
pub(super) struct StillPreview {
    pending: Option<Request>,
    running: bool,
    scrub_generation: Option<u64>,
    last_frame: Option<(u64, f64, encoder::PreviewSize)>,
}

impl EncoderApp {
    pub(super) fn preview_at(&mut self, position: f64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.video_editor else { return };
        editor.playback.take();
        editor.resume_after_seek = false;
        editor.generation += 1;
        editor.position(position, true, window, cx);
        self.request_preview(window, cx);
    }

    pub(super) fn scrub_preview(&mut self, position: f64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.video_editor else { return };
        if editor.still_preview.scrub_generation != Some(editor.generation) {
            editor.resume_after_seek |= editor.playback.take().is_some();
            editor.generation += 1;
            editor.still_preview.scrub_generation = Some(editor.generation);
        }
        let (start, end) = editor.limits();
        editor.position(position.clamp(start, end), true, window, cx);
        self.request_preview(window, cx);
    }

    pub(super) fn request_preview(&mut self, window: &Window, cx: &mut Context<Self>) {
        let variant = self.preview_variant(cx);
        let size = self.player_resolution(window, false);
        let Some(editor) = &mut self.video_editor else { return };
        let position = editor.cursor;
        let time = editor
            .frame_for_position(position)
            .unwrap_or(position.min(editor.duration - 0.001).max(0.));
        let generation = editor.generation;
        cx.notify();
        if editor.still_preview.last_frame == Some((generation, time, size)) {
            return;
        }
        editor.loading = true;
        editor.player.preview_size = size;
        editor.still_preview.last_frame = Some((generation, time, size));
        let effects = encoder::join_preview_filters(&editor.frame_effects(time), &variant);
        let history_start = if editor.still_preview.scrub_generation == Some(generation) {
            None
        } else {
            editor.video_history_start(time, &effects)
        };
        let effects = history_start.map_or(effects, |start| {
            encoder::join_preview_filters(&editor.playback_effects(start), &variant)
        });
        editor.still_preview.pending = Some(Request {
            generation,
            time,
            effects,
            compare: editor.player.compare,
            size,
            history_start,
        });
        if editor.still_preview.running {
            return;
        }
        editor.still_preview.running = true;

        let editor_id = editor.id();
        let tools = self.tools.clone();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            loop {
                let next = view.update(cx, |this, _| {
                    let editor = this.video_editor.as_mut().filter(|editor| editor.id() == editor_id)?;
                    let request = editor
                        .still_preview
                        .pending
                        .take()
                        .filter(|request| request.generation == editor.generation);
                    if request.is_none() {
                        editor.still_preview.running = false;
                    }
                    request.map(|request| (editor.source.clone(), request))
                });
                let Ok(Some((source, request))) = next else { break };
                let tools = tools.clone();
                let generation = request.generation;
                let result = executor
                    .spawn(async move {
                        encoder::frame(
                            &tools,
                            &source,
                            request.time,
                            &request.effects,
                            request.compare,
                            request.size,
                            request.history_start,
                        )
                    })
                    .await;
                let _ = view.update(cx, |this, cx| {
                    let Some(editor) = this
                        .video_editor
                        .as_mut()
                        .filter(|editor| editor.id() == editor_id && editor.generation == generation)
                    else {
                        return;
                    };
                    editor.loading = editor.still_preview.pending.is_some();
                    match result {
                        Ok(picture) => {
                            if let Some(previous) = editor.picture.replace(picture) {
                                cx.drop_image(previous.image, None);
                            }
                            editor.error = None;
                        }
                        Err(error) if !editor.loading => editor.error = Some(error.to_string()),
                        Err(_) => {}
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }
}
