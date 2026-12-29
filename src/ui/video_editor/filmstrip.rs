use super::timeline::{Scale, rect};
use super::*;

const FRAMES: usize = 8;
const HEIGHT: f32 = 64.;

#[derive(Default)]
pub(super) struct Filmstrip {
    range: Option<(f64, f64)>,
    revision: u64,
    frames: [Option<Arc<RenderImage>>; FRAMES],
    running: bool,
}

impl Filmstrip {
    pub(super) fn release(&mut self, cx: &mut App) {
        for image in self.frames.iter_mut().filter_map(Option::take) {
            cx.drop_image(image, None);
        }
    }
}

impl EncoderApp {
    pub(super) fn load_filmstrip(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.video_editor.as_mut().filter(|editor| !editor.read_only()) else {
            return;
        };
        let range = (editor.end > editor.start).then_some((editor.start, editor.end));
        if editor.filmstrip.range == range {
            return;
        }
        editor.filmstrip.range = range;
        editor.filmstrip.revision += 1;
        editor.filmstrip.release(cx);
        cx.notify();
        if editor.filmstrip.running || range.is_none() {
            return;
        }
        editor.filmstrip.running = true;

        let id = editor.id();
        let tools = self.tools.clone();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let mut revision = None;
            let mut index = 0;
            loop {
                let request = view.update(cx, |this, _| {
                    let editor = this.video_editor.as_mut().filter(|editor| editor.id() == id)?;
                    let current = editor.filmstrip.revision;
                    if revision != Some(current) {
                        revision = Some(current);
                        index = 0;
                    }
                    let Some((start, end)) = editor.filmstrip.range.filter(|_| index < FRAMES) else {
                        editor.filmstrip.running = false;
                        return None;
                    };
                    let seconds = start + (end - start) * (index as f64 + 0.5) / FRAMES as f64;
                    let time = frame_at(&editor.times, seconds).unwrap_or(seconds);
                    Some((editor.source.clone(), time))
                });
                let Ok(Some((source, time))) = request else { break };
                let tools = tools.clone();
                let image = executor
                    .spawn(async move { encoder::thumbnail(&tools, &source, time) })
                    .await;
                let _ = view.update(cx, |this, cx| {
                    if let Some(editor) = this.video_editor.as_mut().filter(|editor| editor.id() == id)
                        && Some(editor.filmstrip.revision) == revision
                    {
                        editor.filmstrip.frames[index] = image.ok();
                        cx.notify();
                    }
                });
                index += 1;
            }
        })
        .detach();
    }

    pub(super) fn filmstrip_view(&self, cx: &mut Context<Self>) -> Div {
        let editor = self.video_editor.as_ref().unwrap();
        let (start, end) = (editor.start, editor.end);
        let cursor = editor.cursor;
        let selected = editor.selected_video_range();
        let regions: Vec<_> = editor
            .video_regions
            .iter()
            .filter_map(|region| region.clip(start, end))
            .collect();
        let view = cx.entity();
        div()
            .relative()
            .h(px(HEIGHT))
            .w_full()
            .rounded_md()
            .overflow_hidden()
            .bg(rgb(BG))
            .child(
                div()
                    .flex()
                    .size_full()
                    .children(editor.filmstrip.frames.iter().map(|image| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_hidden()
                            .when_some(image.clone(), |el, image| {
                                el.child(img(image).size_full().object_fit(ObjectFit::Cover))
                            })
                    })),
            )
            .when(end > start, |element| {
                element.child(
                    div().absolute().inset_0().child(
                        canvas(
                            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                            move |bounds, hitbox, window, _| {
                                let scale = Scale::new(bounds, 0., start, end);
                                let y = f32::from(bounds.origin.y);
                                for region in &regions {
                                    let left = scale.x(region.start);
                                    window.paint_quad(fill(
                                        rect(left, y + HEIGHT - 4., scale.x(region.end) - left, 4.),
                                        rgb(ACCENT),
                                    ));
                                }
                                if let Some((from, to)) = selected {
                                    let left = scale.x(from);
                                    let width = scale.x(to) - left;
                                    window.paint_quad(fill(rect(left, y, width, HEIGHT), rgba(0x7ee8d638)));
                                    for edge in [left, left + width - 1.] {
                                        window.paint_quad(fill(rect(edge, y, 1., HEIGHT), rgb(ACCENT)));
                                    }
                                }
                                if (start..=end).contains(&cursor) {
                                    let x = scale.x(cursor).min(scale.left + scale.width - 1.);
                                    window.paint_quad(fill(rect(x, y, 1., HEIGHT), rgb(TEXT)));
                                }
                                window.set_cursor_style(CursorStyle::Crosshair, &hitbox);
                                let pressed = view.clone();
                                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                                    if phase == DispatchPhase::Bubble
                                        && event.button == MouseButton::Left
                                        && hitbox.is_hovered(window)
                                    {
                                        let anchor =
                                            milliseconds(scale.time(event.position.x.into())).clamp(start, end);
                                        pressed.update(cx, |this, cx| {
                                            this.focus_player(window, cx);
                                            if let Some(editor) = this.video_editor.as_mut() {
                                                editor.drag = Some(Drag::Filmstrip { anchor, moved: false });
                                                editor.input_error = None;
                                            }
                                        });
                                        cx.stop_propagation();
                                    }
                                });
                                let released = view.clone();
                                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                                    if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                                        released.update(cx, |this, cx| {
                                            if this.video_editor.as_ref().is_some_and(|editor| {
                                                matches!(editor.drag, Some(Drag::Filmstrip { .. }))
                                            }) {
                                                this.finish_drag(window, cx);
                                            }
                                        });
                                    }
                                });
                                let moved = view.clone();
                                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                                    if phase == DispatchPhase::Bubble && event.pressed_button == Some(MouseButton::Left)
                                    {
                                        let time = milliseconds(scale.time(event.position.x.into())).clamp(start, end);
                                        moved.update(cx, |this, cx| {
                                            let Some(editor) = &mut this.video_editor else { return };
                                            let Some(Drag::Filmstrip { anchor, moved }) = &mut editor.drag else {
                                                return;
                                            };
                                            if (time - *anchor).abs() >= scale.span(3.).max(0.001) {
                                                *moved = true;
                                            }
                                            if *moved {
                                                editor.video_selection =
                                                    Selection::Range(anchor.min(time), anchor.max(time));
                                                editor.sync_video_selection(window, cx);
                                                cx.notify();
                                            }
                                        });
                                    }
                                });
                            },
                        )
                        .size_full(),
                    ),
                )
            })
    }
}
