use super::*;

const HEIGHT: f32 = 40.;
/// Space for the range handles at both ends of the track.
const INSET: f32 = 12.;
const POINTER_AREA: f32 = 16.;
const TRACK_Y: f32 = 27.;
const HANDLE_WIDTH: f32 = 9.;

/// Maps horizontal positions of an element to source times.
#[derive(Clone, Copy)]
pub(super) struct Scale {
    pub start: f64,
    pub end: f64,
    pub left: f32,
    pub width: f32,
}

impl Scale {
    pub fn new(bounds: Bounds<Pixels>, inset: f32, start: f64, end: f64) -> Self {
        Self {
            start,
            end,
            left: f32::from(bounds.origin.x) + inset,
            width: (f32::from(bounds.size.width) - inset * 2.).max(1.),
        }
    }

    pub fn x(&self, time: f64) -> f32 {
        self.left + ((time - self.start) / (self.end - self.start)) as f32 * self.width
    }

    pub fn time(&self, x: f32) -> f64 {
        let position = ((x - self.left) / self.width).clamp(0., 1.) as f64;
        self.start + position * (self.end - self.start)
    }

    /// Source time covered by a number of pixels.
    pub fn span(&self, pixels: f32) -> f64 {
        (pixels / self.width) as f64 * (self.end - self.start)
    }
}

pub(super) fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

/// Chooses what a press moves. The handles are drawn outside the range and the
/// pointer is grabbed above it, so all three stay reachable at the same time.
fn target(scale: Scale, start: f64, end: f64, x: f32, y: f32) -> Timestamp {
    let (left, right) = (scale.x(start), scale.x(end));
    if y < POINTER_AREA {
        Timestamp::Cursor
    } else if (left - HANDLE_WIDTH - 3. ..=left + 1.).contains(&x) {
        Timestamp::Start
    } else if (right - 1. ..=right + HANDLE_WIDTH + 3.).contains(&x) {
        Timestamp::End
    } else {
        Timestamp::Cursor
    }
}

impl EncoderApp {
    fn begin_timeline_drag(&mut self, timestamp: Timestamp, time: f64, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_player(window, cx);
        let Some(editor) = self.video_editor.as_mut() else {
            return;
        };
        editor.input_error = None;
        if editor.thumbnails.clear_hover() {
            cx.notify();
        }
        editor.drag = Some(Drag::Timestamp(timestamp));
        // Pressing a range handle must not move it before the mouse does.
        if timestamp == Timestamp::Cursor {
            self.drag_timestamp(timestamp, time, window, cx);
        }
    }

    fn drag_button(&self) -> Option<MouseButton> {
        Some(self.video_editor.as_ref()?.drag?.button())
    }

    pub(super) fn drag_timestamp(
        &mut self,
        timestamp: Timestamp,
        time: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.video_editor.as_mut() else {
            return;
        };
        let time = milliseconds(time).min(editor.duration);
        match timestamp {
            Timestamp::Start => editor.start = time.min(editor.end),
            Timestamp::End => editor.end = time.max(editor.start),
            Timestamp::Cursor => {
                if editor.playback.take().is_some() {
                    editor.resume_after_seek = true;
                    editor.generation += 1;
                }
                let (min, max) = editor.limits();
                editor.cursor = time.clamp(min, max);
            }
        }
        editor.sync_timestamp(timestamp, window, cx);
        cx.notify();
    }

    pub(super) fn timeline_view(&self, cx: &mut Context<Self>) -> Div {
        let editor = self.video_editor.as_ref().unwrap();
        let (start, end, cursor) = (editor.start, editor.end, editor.cursor);
        let duration = editor.duration;
        let locked = editor.locked;
        let editable = !editor.read_only();
        let dragging = matches!(editor.drag, Some(Drag::Timestamp(_)));
        let view = cx.entity();

        div()
            .relative()
            .w_full()
            .h(px(HEIGHT))
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hitbox, window, _| {
                        let scale = Scale::new(bounds, INSET, 0., duration);
                        let top = f32::from(bounds.origin.y);
                        let (left, right, pointer) = (scale.x(start), scale.x(end), scale.x(cursor));

                        window.paint_quad(
                            fill(rect(scale.left, top + TRACK_Y - 3., scale.width, 6.), rgb(BORDER))
                                .corner_radii(px(3.)),
                        );
                        window.paint_quad(fill(
                            rect(left, top + TRACK_Y - 3., right - left, 6.),
                            rgb(ACCENT_ACTIVE),
                        ));
                        let handles = [left - HANDLE_WIDTH, right];
                        for x in handles.into_iter().filter(|_| editable) {
                            window.paint_quad(
                                fill(rect(x, top + TRACK_Y - 10., HANDLE_WIDTH, 20.), rgb(ACCENT)).corner_radii(px(3.)),
                            );
                            window.paint_quad(fill(
                                rect(x + HANDLE_WIDTH / 2. - 0.5, top + TRACK_Y - 5., 1., 10.),
                                rgb(ACCENT_DARK),
                            ));
                        }
                        let color = rgb(if locked { YELLOW } else { TEXT });
                        window.paint_quad(fill(rect(pointer - 1., top + 8., 2., HEIGHT - 10.), color));
                        window.paint_quad(fill(rect(pointer - 6., top + 1., 12., 12.), color).corner_radii(px(6.)));

                        let mouse = window.mouse_position();
                        let target = move |x: f32, y: f32| {
                            if editable {
                                target(scale, start, end, x, y - top)
                            } else {
                                Timestamp::Cursor
                            }
                        };
                        let hovered = target(mouse.x.into(), mouse.y.into());
                        window.set_cursor_style(
                            if dragging || hovered != Timestamp::Cursor {
                                CursorStyle::ResizeLeftRight
                            } else {
                                CursorStyle::PointingHand
                            },
                            &hitbox,
                        );

                        let pressed = view.clone();
                        let press_hitbox = hitbox.clone();
                        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble
                                || event.button != MouseButton::Left
                                || !press_hitbox.is_hovered(window)
                            {
                                return;
                            }
                            let x = f32::from(event.position.x);
                            let timestamp = target(x, event.position.y.into());
                            pressed.update(cx, |this, cx| {
                                this.begin_timeline_drag(timestamp, scale.time(x), window, cx)
                            });
                            cx.stop_propagation();
                        });
                        let released = view.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                            // Runs first, so other elements cannot keep a drag active.
                            if phase == DispatchPhase::Capture {
                                released.update(cx, |this, cx| {
                                    if this.drag_button() == Some(event.button) {
                                        this.finish_drag(window, cx);
                                    }
                                });
                            }
                        });
                        let exited = view.clone();
                        window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble {
                                exited.update(cx, |this, cx| this.hover_timeline(None, cx));
                            }
                        });
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble {
                                return;
                            }
                            let x = f32::from(event.position.x);
                            view.update(cx, |this, cx| {
                                let hover = if event.pressed_button.is_none()
                                    && this.drag_button().is_none()
                                    && hitbox.is_hovered(window)
                                {
                                    Some((scale.time(x), x - f32::from(bounds.origin.x), bounds.size.width.into()))
                                } else {
                                    None
                                };
                                this.hover_timeline(hover, cx);
                                if event.pressed_button != this.drag_button() {
                                    // The button was released outside the window.
                                    return this.finish_drag(window, cx);
                                }
                                let Some(Drag::Timestamp(timestamp)) =
                                    this.video_editor.as_ref().and_then(|editor| editor.drag)
                                else {
                                    return;
                                };
                                this.drag_timestamp(timestamp, scale.time(x), window, cx);
                            });
                        });
                    },
                )
                .size_full(),
            )
            .when_some(editor.thumbnails.popup(HEIGHT + 4.), |el, popup| el.child(popup))
    }
}

#[cfg(test)]
mod tests {
    use super::{Scale, Timestamp, target};

    #[test]
    fn overlapping_timestamps_can_all_be_grabbed() {
        let scale = Scale {
            start: 0.,
            end: 100.,
            left: 12.,
            width: 500.,
        };
        let x = scale.x(40.);
        assert_eq!(x, 212.);
        assert!((scale.time(x) - 40.).abs() < 0.001);
        assert!(target(scale, 40., 40., x, 5.) == Timestamp::Cursor);
        assert!(target(scale, 40., 40., x - 5., 27.) == Timestamp::Start);
        assert!(target(scale, 40., 40., x + 5., 27.) == Timestamp::End);
        assert!(target(scale, 40., 60., x + 20., 27.) == Timestamp::Cursor);
    }
}
