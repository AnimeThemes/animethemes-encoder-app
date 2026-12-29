use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonCustomVariant;

use super::*;

pub(super) fn filename(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().to_string()
}

pub(super) fn label(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(MUTED))
        .child(text.into())
}

pub(super) fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(17.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(TEXT))
        .child(text.into())
}

pub(super) fn panel() -> Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .border_1()
        .border_color(rgb(BORDER))
        .rounded_lg()
        .p_4()
}

/// Leaves the field when something else is clicked.
fn blur_outside(el: Div, field: &Field) -> Div {
    let field = field.clone();
    el.on_mouse_down_out(move |_, window, cx| {
        if field.focus_handle(cx).is_focused(window) {
            window.blur(cx);
        }
    })
}

pub(super) fn control(title: &str, field: &Field) -> Div {
    control_with_disabled(title, field, false)
}

pub(super) fn control_with_disabled(title: &str, field: &Field, disabled: bool) -> Div {
    blur_outside(div(), field)
        .flex()
        .flex_col()
        .gap_1()
        .flex_1()
        .min_w_0()
        .child(label(title.to_owned()))
        .child(Input::new(field).disabled(disabled))
}

pub(super) fn icon(name: &'static str, color: u32) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(17.0))
        .text_color(rgb(color))
}

pub(super) fn button(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Button {
    Button::new(id).label(title)
}

pub(super) fn icon_button(id: impl Into<ElementId>, glyph: IconName, title: &'static str) -> Button {
    Button::new(id).icon(glyph).tooltip(title).accessibility_label(title)
}

pub(super) fn destructive_icon(id: impl Into<ElementId>, glyph: IconName, title: &'static str, cx: &App) -> Button {
    icon_button(id, glyph, title).custom(
        ButtonCustomVariant::new(cx)
            .foreground(rgb(RED).into())
            .hover(rgb(RED_BG).into())
            .active(rgb(RED_BG).into()),
    )
}

/// Pencil button; the title is its tooltip.
pub(super) fn edit_button(id: impl Into<ElementId>, title: &'static str) -> Button {
    icon_button(id, IconName::Pencil, title).small()
}

pub(super) fn page_title(title: &str, _description: &str) -> Div {
    div().flex().flex_col().gap_1().child(
        div()
            .text_size(px(28.0))
            .font_weight(FontWeight::SEMIBOLD)
            .child(title.to_owned()),
    )
}

pub(super) fn status_color(status: Status) -> u32 {
    match status {
        Status::Running => ACCENT,
        Status::Done => GREEN,
        Status::Failed => RED,
        Status::Pausing | Status::Paused | Status::Resuming | Status::Stopping | Status::Stopped => YELLOW,
        _ => MUTED,
    }
}

pub(super) fn size_label(bytes: u64) -> String {
    if bytes == 0 {
        "—".into()
    } else if bytes < 1_048_576 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MiB", bytes as f64 / 1_048_576.0)
    }
}
