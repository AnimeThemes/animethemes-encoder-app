use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};

use super::timeline::rect;
use super::*;

const MIN_HEIGHT: f32 = 220.;
const MAX_HEIGHT: f32 = 780.;

pub(super) struct Player {
    pub height: f32,
    pub fullscreen: bool,
    pub compare: bool,
    pub(super) preview_size: encoder::PreviewSize,
    resolution_task: Option<Task<()>>,
    divider: f32,
    pub(super) variant: Option<usize>,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            height: 380.,
            fullscreen: false,
            compare: false,
            preview_size: Default::default(),
            resolution_task: None,
            divider: 0.5,
            variant: None,
        }
    }
}

fn picture_bounds(bounds: Bounds<Pixels>, picture: &encoder::PreviewFrame) -> Bounds<Pixels> {
    let size = picture.image.size(0);
    let columns = if picture.paired { 2. } else { 1. };
    let width = (i32::from(size.width) as f32 / columns).max(1.);
    let height = (i32::from(size.height) as f32).max(1.);
    let scale = (f32::from(bounds.size.width) / width).min(f32::from(bounds.size.height) / height);
    let (width, height) = (width * scale, height * scale);
    let x = f32::from(bounds.center().x) - width / 2.;
    let y = f32::from(bounds.center().y) - height / 2.;
    rect(x, y, width, height)
}

fn paint_picture(window: &mut Window, bounds: Bounds<Pixels>, picture: &encoder::PreviewFrame, divider: Option<f32>) {
    let (left, top) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let split = width * divider.unwrap_or(0.);
    let mut paint = |clip, image_bounds| {
        let _ = window.paint_image(clip, image_bounds, Default::default(), picture.image.clone(), 0, false);
    };
    if picture.paired {
        paint(rect(left, top, split, height), rect(left, top, width * 2., height));
        paint(
            rect(left + split, top, width - split, height),
            rect(left - width, top, width * 2., height),
        );
    } else {
        paint(bounds, bounds);
    }
    if divider.is_some() {
        let x = left + split;
        window.paint_quad(fill(rect(x - 1., top, 2., height), rgb(TEXT)));
        window.paint_quad(fill(rect(x - 14., top + height / 2. - 10., 28., 20.), rgb(TEXT)).corner_radii(px(8.)));
        window.paint_quad(fill(rect(x - 1., top + height / 2. - 5., 2., 10.), rgb(BG)));
    }
}

impl EncoderApp {
    pub(super) fn player_resolution(&self, window: &Window, playing: bool) -> encoder::PreviewSize {
        let editor = self.video_editor.as_ref().unwrap();
        let viewport = window.viewport_size();
        let scale = window.scale_factor();
        let (width, height) = if editor.player.fullscreen {
            (f32::from(viewport.width), f32::from(viewport.height) - 112.)
        } else {
            (
                f32::from(viewport.width) - self.sidebar_width() - 48.,
                editor.player.height,
            )
        };
        encoder::PreviewSize::for_view(width * scale, height * scale, playing)
    }

    pub(in crate::ui) fn schedule_player_resolution(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.video_editor.is_none() {
            return;
        }
        let timer = cx.background_executor().timer(Duration::from_millis(120));
        let task = cx.spawn_in(window, async move |view, cx| {
            timer.await;
            let _ = view.update_in(cx, |this, window, cx| this.refresh_player_resolution(window, cx));
        });
        self.video_editor.as_mut().unwrap().player.resolution_task = Some(task);
    }

    pub(super) fn refresh_player_resolution(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.video_editor.as_ref().filter(|editor| editor.drag.is_none()) else {
            return;
        };
        let playing = editor.playback.is_some();
        if editor.player.preview_size == self.player_resolution(window, playing) {
            return;
        }
        if playing {
            self.start_playback(editor.cursor, window, cx);
        } else {
            self.video_editor.as_mut().unwrap().generation += 1;
            self.request_preview(window, cx);
        }
    }

    pub(super) fn preview_variant(&self, cx: &App) -> String {
        let Some(editor) = self
            .video_editor
            .as_ref()
            .filter(|editor| editor.filtered || editor.player.compare)
        else {
            return String::new();
        };
        let Some(settings) = self.editor_settings() else {
            return String::new();
        };
        editor
            .player
            .variant
            .and_then(|index| settings.video_filters(cx).get(index).map(|filter| filter.graph.clone()))
            .unwrap_or_default()
    }

    pub(in crate::ui) fn player_fullscreen(&self) -> bool {
        self.video_editor
            .as_ref()
            .is_some_and(|editor| editor.player.fullscreen)
    }

    pub(super) fn toggle_player_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.video_editor.as_mut() else {
            return;
        };
        editor.player.fullscreen = !editor.player.fullscreen;
        editor.drag = None;
        if window.is_fullscreen() != editor.player.fullscreen {
            window.toggle_fullscreen();
        }
        self.schedule_player_resolution(window, cx);
        self.focus_player(window, cx);
        cx.notify();
    }

    fn toggle_comparison(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.video_editor else { return };
        editor.player.compare = !editor.player.compare;
        let position = editor.cursor;
        self.focus_player(window, cx);
        self.seek_to(position, window, cx);
    }

    pub(super) fn player_buttons(&self, cx: &mut Context<Self>) -> Div {
        let editor = self.video_editor.as_ref().unwrap();
        let fullscreen = editor.player.fullscreen;
        let full_label = if fullscreen { "Exit full screen" } else { "Full screen" };
        let filters = self
            .editor_settings()
            .map(|settings| settings.video_filters(cx))
            .unwrap_or_default();
        let mut options = vec![(None, "Original".to_owned())];
        options.extend(
            filters
                .into_iter()
                .enumerate()
                .filter_map(|(index, filter)| (!filter.graph.is_empty()).then_some((Some(index), filter.name))),
        );
        let active = editor
            .player
            .variant
            .filter(|index| options.iter().any(|(value, _)| *value == Some(*index)));
        let active_label = options.iter().find(|(value, _)| *value == active).unwrap().1.clone();
        let view = cx.entity().downgrade();
        div()
            .flex()
            .items_center()
            .gap_1()
            .when(!editor.read_only(), |el| {
                el.child(
                    Button::new("player-compare")
                        .icon(IconName::Columns2)
                        .tooltip("Compare video filters before VP9 encoding")
                        .accessibility_label("Compare video filters")
                        .toggled(editor.player.compare)
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_comparison(window, cx))),
                )
            })
            .when(editor.player.compare, |el| {
                el.child(
                    button("player-variant", active_label)
                        .icon(IconName::ChevronDown)
                        .tooltip("Preview output filter")
                        .dropdown_menu(move |mut menu, _, _| {
                            for (variant, label) in &options {
                                let variant = *variant;
                                let view = view.clone();
                                menu =
                                    menu.item(PopupMenuItem::new(label.clone()).checked(variant == active).on_click(
                                        move |_, window, cx| {
                                            let _ = view.update(cx, |this, cx| {
                                                if let Some(editor) = &mut this.video_editor {
                                                    editor.player.variant = variant;
                                                    let position = editor.cursor;
                                                    this.focus_player(window, cx);
                                                    this.seek_to(position, window, cx);
                                                }
                                            });
                                        },
                                    ));
                            }
                            menu
                        }),
                )
            })
            .child(
                Button::new("player-fullscreen")
                    .icon(if fullscreen {
                        IconName::Minimize
                    } else {
                        IconName::Maximize
                    })
                    .tooltip(full_label)
                    .accessibility_label(full_label)
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_player_fullscreen(window, cx))),
            )
    }

    pub(super) fn player_resize_handle(&self, cx: &mut Context<Self>) -> Div {
        let view = cx.entity();
        div().w_full().h(px(12.)).child(
            canvas(
                |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |bounds, hitbox, window, _| {
                    let center = bounds.center();
                    let color = if hitbox.is_hovered(window) { ACCENT } else { BORDER };
                    window.paint_quad(
                        fill(
                            rect(f32::from(center.x) - 26., f32::from(center.y) - 1.5, 52., 3.),
                            rgb(color),
                        )
                        .corner_radii(px(1.5)),
                    );
                    window.set_cursor_style(CursorStyle::ResizeUpDown, &hitbox);

                    let pressed = view.clone();
                    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble
                            && event.button == MouseButton::Left
                            && hitbox.is_hovered(window)
                        {
                            pressed.update(cx, |this, cx| {
                                this.focus_player(window, cx);
                                if let Some(editor) = &mut this.video_editor {
                                    editor.drag = Some(Drag::PlayerResize {
                                        anchor: event.position.y,
                                        height: editor.player.height,
                                    });
                                }
                            });
                            cx.stop_propagation();
                        }
                    });
                    let moved = view.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble && event.pressed_button == Some(MouseButton::Left) {
                            moved.update(cx, |this, cx| {
                                if let Some(editor) = &mut this.video_editor
                                    && let Some(Drag::PlayerResize { anchor, height }) = editor.drag
                                {
                                    editor.player.height =
                                        (height + f32::from(event.position.y - anchor)).clamp(MIN_HEIGHT, MAX_HEIGHT);
                                    cx.notify();
                                }
                            });
                        }
                    });
                    let released = view.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                            released.update(cx, |this, cx| {
                                if this
                                    .video_editor
                                    .as_ref()
                                    .is_some_and(|editor| matches!(editor.drag, Some(Drag::PlayerResize { .. })))
                                {
                                    this.finish_drag(window, cx);
                                }
                            });
                        }
                    });
                },
            )
            .size_full(),
        )
    }

    pub(super) fn player_picture(&self, cx: &mut Context<Self>) -> Div {
        let editor = self.video_editor.as_ref().unwrap();
        let loading = editor.loading;
        let compare = editor.player.compare;
        let divider = compare.then_some(editor.player.divider);
        let dragging = matches!(editor.drag, Some(Drag::Comparison));
        let unavailable = editor.picture.is_none();
        let view = cx.entity();
        div()
            .w_full()
            .relative()
            .bg(rgb(0x111111))
            .map(|el| {
                if editor.player.fullscreen {
                    el.flex_1().min_h_0()
                } else {
                    el.h(px(editor.player.height))
                }
            })
            .when_some(editor.picture.clone(), |el, picture| {
                el.child(
                    canvas(
                        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                        move |bounds, hitbox, window, _| {
                            let image = picture_bounds(bounds, &picture);
                            paint_picture(window, image, &picture, divider);
                            if !compare {
                                return;
                            }

                            window.set_cursor_style(CursorStyle::ResizeLeftRight, &hitbox);
                            let update_divider = move |position: Pixels, editor: &mut VideoEditor| {
                                let position = (position - image.origin.x) / image.size.width.max(px(1.));
                                editor.player.divider = position.clamp(0.02, 0.98);
                            };
                            let pressed = view.clone();
                            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                                if phase == DispatchPhase::Bubble
                                    && event.button == MouseButton::Left
                                    && hitbox.is_hovered(window)
                                {
                                    pressed.update(cx, |this, cx| {
                                        this.focus_player(window, cx);
                                        if let Some(editor) = &mut this.video_editor {
                                            editor.drag = Some(Drag::Comparison);
                                            update_divider(event.position.x, editor);
                                            cx.notify();
                                        }
                                    });
                                    cx.stop_propagation();
                                }
                            });
                            let moved = view.clone();
                            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                                if phase == DispatchPhase::Bubble && event.pressed_button == Some(MouseButton::Left) {
                                    moved.update(cx, |this, cx| {
                                        if let Some(editor) = &mut this.video_editor
                                            && matches!(editor.drag, Some(Drag::Comparison))
                                        {
                                            update_divider(event.position.x, editor);
                                            cx.notify();
                                        }
                                    });
                                }
                            });
                            if dragging {
                                let released = view.clone();
                                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                                    if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                                        released.update(cx, |this, cx| {
                                            if this
                                                .video_editor
                                                .as_ref()
                                                .is_some_and(|editor| matches!(editor.drag, Some(Drag::Comparison)))
                                            {
                                                this.finish_drag(window, cx);
                                            }
                                        });
                                    }
                                });
                            }
                        },
                    )
                    .size_full(),
                )
            })
            .when(unavailable, |el| {
                el.flex().items_center().justify_center().child(label(if loading {
                    "Loading preview…"
                } else {
                    "Preview unavailable"
                }))
            })
            .when(compare && !unavailable, |el| {
                let tag = |text| {
                    div()
                        .rounded_md()
                        .bg(rgba(0x111111cc))
                        .px_2()
                        .py_1()
                        .text_xs()
                        .child(text)
                };
                el.child(tag("Source").absolute().top_2().left_2())
                    .child(tag("Filtered preview").absolute().top_2().right_2())
            })
    }
}
