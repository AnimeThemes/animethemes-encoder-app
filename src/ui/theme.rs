use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::{App, rgb};

// AnimeThemes Web dark palette:
// https://github.com/AnimeThemes/animethemes-web/tree/main/src/theme/colors
pub(super) const BG: u32 = 0x1c1823;
pub(super) const SIDEBAR: u32 = 0x2e293a;
pub(super) const BORDER: u32 = 0x453d53;
pub(super) const BORDER_HOVER: u32 = 0x574e6a;
pub(super) const TEXT: u32 = 0xf5f2fa;
pub(super) const MUTED: u32 = 0xd1cae0;
pub(super) const ACCENT: u32 = 0x75ead4;
pub(super) const ACCENT_HOVER: u32 = 0x52d4bf;
pub(super) const ACCENT_ACTIVE: u32 = 0x40b8a6;
pub(super) const ACCENT_DARK: u32 = 0x1e4e4a;
pub(super) const GREEN: u32 = 0x75ead4;
pub(super) const RED: u32 = 0xf87171;
pub(super) const RED_BG: u32 = 0x7f1d1d;
pub(super) const RED_LIGHT: u32 = 0xfca5a5;
pub(super) const YELLOW: u32 = 0xffd700;

pub fn apply(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        let c = &mut theme.colors;
        c.background = rgb(BG).into();
        c.foreground = rgb(TEXT).into();
        c.border = rgb(BORDER).into();
        c.input = rgb(BORDER_HOVER).into();
        c.muted = rgb(BORDER).into();
        c.muted_foreground = rgb(MUTED).into();
        c.accent = rgb(BORDER).into();
        c.accent_foreground = rgb(ACCENT).into();
        c.primary = rgb(ACCENT).into();
        c.primary_hover = rgb(ACCENT_HOVER).into();
        c.primary_active = rgb(ACCENT_ACTIVE).into();
        c.primary_foreground = rgb(ACCENT_DARK).into();
        c.ring = rgb(ACCENT_ACTIVE).into();
        c.caret = rgb(ACCENT).into();
        c.selection = rgb(ACCENT_DARK).into();
        c.secondary = rgb(BORDER).into();
        c.secondary_hover = rgb(BORDER_HOVER).into();
        c.secondary_active = rgb(BORDER_HOVER).into();
        c.secondary_foreground = rgb(TEXT).into();
        c.button = rgb(BORDER).into();
        c.button_hover = rgb(BORDER_HOVER).into();
        c.button_active = rgb(BORDER_HOVER).into();
        c.button_foreground = rgb(TEXT).into();
        c.button_primary = rgb(ACCENT).into();
        c.button_primary_hover = rgb(ACCENT_HOVER).into();
        c.button_primary_active = rgb(ACCENT_ACTIVE).into();
        c.button_primary_foreground = rgb(ACCENT_DARK).into();
        c.button_secondary = rgb(BORDER).into();
        c.button_secondary_hover = rgb(BORDER_HOVER).into();
        c.button_secondary_active = rgb(BORDER_HOVER).into();
        c.button_secondary_foreground = rgb(TEXT).into();
        c.danger = rgb(RED_LIGHT).into();
        c.danger_foreground = rgb(RED_BG).into();
        c.danger_hover = rgb(RED).into();
        c.danger_active = rgb(RED).into();
        c.button_danger = rgb(RED_LIGHT).into();
        c.button_danger_foreground = rgb(RED_BG).into();
        c.button_danger_hover = rgb(RED).into();
        c.button_danger_active = rgb(RED).into();
        c.list_active = rgb(ACCENT_DARK).into();
        c.list_active_border = rgb(ACCENT).into();
        c.list_hover = rgb(BORDER).into();
    });
}
