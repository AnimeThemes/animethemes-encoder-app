use std::collections::VecDeque;
use std::time::Instant;

use super::*;

const STEP: f64 = 0.25;
const UPDATE_INTERVAL: Duration = Duration::from_millis(100);
const CACHE_LIMIT: usize = 64;
const POPUP_WIDTH: f32 = 186.;

#[derive(Clone, Copy)]
struct Hover {
    slot: u64,
    left: f32,
    displayed_slot: Option<u64>,
}

impl Hover {
    fn offer(&mut self, slot: u64) {
        if self
            .displayed_slot
            .is_none_or(|displayed| self.slot.abs_diff(slot) < self.slot.abs_diff(displayed))
        {
            self.displayed_slot = Some(slot);
        }
    }
}

struct Thumbnail {
    time: f64,
    image: Arc<RenderImage>,
}

#[derive(Default)]
pub(super) struct Thumbnails {
    hover: Option<Hover>,
    cached: VecDeque<(u64, Option<Thumbnail>)>,
    running: bool,
}

impl Thumbnails {
    fn cached(&self, slot: u64) -> bool {
        self.cached.iter().any(|(key, _)| *key == slot)
    }

    fn preview(&self, slot: u64) -> Option<&Thumbnail> {
        self.cached
            .iter()
            .find(|(key, _)| *key == slot)
            .and_then(|(_, preview)| preview.as_ref())
    }

    pub(super) fn clear_hover(&mut self) -> bool {
        self.hover.take().is_some()
    }

    pub(super) fn release(&mut self, cx: &mut App) {
        for (_, preview) in self.cached.drain(..) {
            if let Some(preview) = preview {
                cx.drop_image(preview.image, None);
            }
        }
    }

    pub(super) fn popup(&self, bottom: f32) -> Option<Div> {
        let hover = self.hover?;
        let preview = self.preview(hover.displayed_slot?)?;
        Some(
            div()
                .absolute()
                .left(px(hover.left))
                .bottom(px(bottom))
                .w(px(POPUP_WIDTH))
                .p_1()
                .gap_1()
                .rounded_md()
                .border_1()
                .border_color(rgb(BORDER))
                .bg(rgb(BG))
                .flex()
                .flex_col()
                .items_center()
                .child(
                    img(preview.image.clone())
                        .w(px(176.))
                        .h(px(99.))
                        .object_fit(ObjectFit::Contain),
                )
                .child(label(model::sequence_time(preview.time))),
        )
    }
}

enum NextThumbnail {
    Stop,
    Wait(Duration),
    Decode { slot: u64, source: Source, time: f64 },
}

impl EncoderApp {
    pub(super) fn hover_timeline(&mut self, hover: Option<(f64, f32, f32)>, cx: &mut Context<Self>) {
        let Some(editor) = self.video_editor.as_mut() else {
            return;
        };
        let Some((time, x, width)) = hover else {
            if editor.thumbnails.clear_hover() {
                cx.notify();
            }
            return;
        };

        let slot = (time / STEP).floor() as u64;
        let left = (x - POPUP_WIDTH / 2.).clamp(0., (width - POPUP_WIDTH).max(0.));
        let previews = &mut editor.thumbnails;
        let mut hover = Hover {
            slot,
            left,
            displayed_slot: previews.hover.and_then(|hover| hover.displayed_slot),
        };
        if previews.preview(slot).is_some() {
            hover.offer(slot);
        }
        previews.hover = Some(hover);
        if hover.displayed_slot.is_some() {
            cx.notify();
        }
        if previews.running || previews.cached(slot) {
            return;
        }
        previews.running = true;

        let id = editor.id();
        let tools = self.tools.clone();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let mut last_decode = None::<Instant>;
            loop {
                let next = view.update(cx, |this, _| {
                    let Some(editor) = this.video_editor.as_mut().filter(|editor| editor.id() == id) else {
                        return NextThumbnail::Stop;
                    };
                    let previews = &mut editor.thumbnails;
                    let Some(hover) = previews.hover.filter(|hover| !previews.cached(hover.slot)) else {
                        previews.running = false;
                        return NextThumbnail::Stop;
                    };
                    // Sample the latest position at a fixed rate even while the pointer moves.
                    let wait =
                        last_decode.map_or(Duration::ZERO, |last| UPDATE_INTERVAL.saturating_sub(last.elapsed()));
                    if !wait.is_zero() {
                        return NextThumbnail::Wait(wait);
                    }

                    let position = (hover.slot as f64 * STEP).min((editor.duration - 0.001).max(0.));
                    let time = frame_at(&editor.times, position).unwrap_or(position);
                    NextThumbnail::Decode {
                        slot: hover.slot,
                        source: editor.source.clone(),
                        time,
                    }
                });
                match next {
                    Ok(NextThumbnail::Wait(wait)) => executor.timer(wait).await,
                    Ok(NextThumbnail::Decode { slot, source, time }) => {
                        last_decode = Some(Instant::now());
                        let tools = tools.clone();
                        let preview = executor
                            .spawn(async move { encoder::thumbnail(&tools, &source, time) })
                            .await;
                        let _ = view.update(cx, |this, cx| {
                            if let Some(editor) = this.video_editor.as_mut().filter(|editor| editor.id() == id) {
                                let previews = &mut editor.thumbnails;
                                let evicted = if previews.cached.len() == CACHE_LIMIT {
                                    previews.cached.pop_front()
                                } else {
                                    None
                                };
                                let evicted_slot = evicted.as_ref().map(|(slot, _)| *slot);
                                if let Some((_, Some(removed))) = evicted {
                                    cx.drop_image(removed.image, None);
                                }
                                let decoded = preview.is_ok();
                                previews
                                    .cached
                                    .push_back((slot, preview.ok().map(|image| Thumbnail { time, image })));
                                if let Some(hover) = &mut previews.hover {
                                    let displayed = hover.displayed_slot;
                                    if displayed == evicted_slot {
                                        hover.displayed_slot = None;
                                    }
                                    if decoded {
                                        hover.offer(slot);
                                    }
                                    if hover.displayed_slot != displayed {
                                        cx.notify();
                                    }
                                }
                            }
                        });
                    }
                    _ => break,
                }
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::Hover;

    #[test]
    fn updates_the_preview_while_the_cursor_crosses_slots() {
        let mut hover = Hover {
            slot: 4,
            left: 0.,
            displayed_slot: None,
        };

        hover.offer(1);
        assert_eq!(hover.displayed_slot, Some(1));

        hover.slot = 8;
        hover.offer(4);
        assert_eq!(hover.displayed_slot, Some(4));

        hover.slot = 2;
        hover.offer(2);
        hover.offer(8);
        assert_eq!(hover.displayed_slot, Some(2));
    }
}
