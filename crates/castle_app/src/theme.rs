pub(crate) const CANVAS: u32 = 0x080808;
pub(crate) const NAV: u32 = 0x060606;
pub(crate) const PANEL: u32 = 0x0d0d0d;
pub(crate) const RAISED: u32 = 0x111111;
pub(crate) const HOVER: u32 = 0x151515;
pub(crate) const ACTIVE: u32 = 0x191919;
pub(crate) const LINE_SOFT: u32 = 0x1a1a1a;
pub(crate) const LINE: u32 = 0x2a2a2a;
pub(crate) const TEXT: u32 = 0xffffff;
pub(crate) const TEXT_SECONDARY: u32 = 0xd7d7d7;
pub(crate) const MUTED: u32 = 0xa8a8a8;
pub(crate) const ACCENT: u32 = 0x4f91df;
pub(crate) const ACCENT_HOVER: u32 = 0x68a4ef;
/// A task waiting on unfinished blockers, and the arrows from its blockers.
pub(crate) const WAITING: u32 = 0xd2a855;
pub(crate) const DANGER: u32 = 0xe06c75;

#[cfg(target_os = "ios")]
pub(crate) const CODE_FONT: &str = ".SystemUIFont";
#[cfg(not(target_os = "ios"))]
/// A family name, not a PostScript name. macOS always includes Menlo.
pub(crate) const CODE_FONT: &str = "Menlo";

pub(crate) const UI_FONT: &str = ".SystemUIFont";

pub(crate) fn init_kit(cx: &mut gpui::App) {
    use gpui::rgb;
    use gpui_kit::component::{Theme, ThemeMode};

    gpui_kit::init(cx);
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        theme.background = rgb(CANVAS).into();
        theme.foreground = rgb(TEXT).into();
        theme.input = rgb(LINE).into();
        theme.border = rgb(LINE).into();
        theme.ring = rgb(ACCENT).into();
        theme.muted_foreground = rgb(MUTED).into();
        theme.popover = rgb(RAISED).into();
        theme.popover_foreground = rgb(TEXT).into();
        theme.colors.list = rgb(RAISED).into();
        theme.list_hover = rgb(HOVER).into();
        theme.list_active = rgb(ACTIVE).into();
        theme.list_active_border = rgb(ACCENT).into();
    });
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use gpui::{PlatformTextSystem, font, px};

    use super::CODE_FONT;

    #[test]
    fn code_uses_a_fixed_width_font() {
        let fonts = gpui_apple::AppleTextSystem::new();
        let id = fonts.font_id(&font(CODE_FONT)).unwrap();
        let width = |letter| {
            let glyph = fonts.glyph_for_char(id, letter).unwrap();
            px(fonts.advance(id, glyph).unwrap().width)
        };
        assert_eq!(width('i'), width('m'));
    }
}
