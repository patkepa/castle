use std::borrow::Cow;

use gpui::{App, FontFeatures, Styled};

/// The ground everything stands on. It shows in the gaps between the stones.
pub(crate) const CANVAS: u32 = 0x000000;
/// Sidebars and other stones that lie back.
pub(crate) const NAV: u32 = 0x0b0b0b;
pub(crate) const PANEL: u32 = 0x0e0e0e;
/// Whatever comes in front of the page, such as menus and cards.
pub(crate) const RAISED: u32 = 0x191919;
pub(crate) const HOVER: u32 = 0x1c1c1c;
pub(crate) const ACTIVE: u32 = 0x242424;
pub(crate) const LINE_SOFT: u32 = 0x1c1c1c;
pub(crate) const LINE: u32 = 0x2c2c2c;
pub(crate) const TEXT: u32 = 0xececec;
pub(crate) const TEXT_SECONDARY: u32 = 0xb8b8b8;
pub(crate) const MUTED: u32 = 0x828282;
/// Words on a stone that is one choice of several.
pub(crate) const QUIET: u32 = 0xa8a8a8;
/// Too faint to read at a glance, for what is over or not there yet.
pub(crate) const FAINT: u32 = 0x4a4a4a;
/// Words and marks of something that is finished.
pub(crate) const STILL: u32 = 0x6a6a6a;
/// A stone that has come loose, and the edge that catches the light.
pub(crate) const LOOSE: u32 = 0x242424;
pub(crate) const LOOSE_EDGE: u32 = 0x4c4c4c;
/// Marks and outlines that have to stand out. White itself is only for the
/// block that shows where you are.
pub(crate) const ACCENT: u32 = 0x9c9c9c;
/// Words and icons that have to stand out.
pub(crate) const ACCENT_HOVER: u32 = 0xececec;
/// A sidebar or panel row under the pointer.
pub(crate) const ROW_POINTED: u32 = 0x151515;
/// Behind a name in a sentence that is pointed at.
pub(crate) const LINK_POINTED: u32 = 0x2a2a2a;
/// The ground of a text field.
pub(crate) const FIELD: u32 = 0x171717;
/// A button that asks to be pressed, and the same under the pointer.
pub(crate) const BUTTON: u32 = 0x2e2e2e;
pub(crate) const BUTTON_HOVER: u32 = 0x3a3a3a;
/// Status marks and short labels on dark surfaces.
pub(crate) const PROGRESS: u32 = 0x77b7ff;
pub(crate) const SUCCESS: u32 = 0x6dd6a1;
pub(crate) const WAITING: u32 = 0xf5bd67;
pub(crate) const DANGER: u32 = 0xf9858d;

/// Keep the meaning of a mark as the white moves between rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum StatusTone {
    #[default]
    Neutral,
    Inactive,
    Progress,
    Review,
    Waiting,
    Success,
    Danger,
}

impl StatusTone {
    pub(crate) fn ink(self, on_white: bool) -> u32 {
        let (stone, white) = match self {
            Self::Neutral => (QUIET, 0x565656),
            Self::Inactive => (0x9faec2, 0x506075),
            Self::Progress => (PROGRESS, 0x175fa9),
            Self::Review => (0xc1a1ff, 0x7040b6),
            Self::Waiting => (WAITING, 0x8a5100),
            Self::Success => (SUCCESS, 0x0c6944),
            Self::Danger => (DANGER, 0xaf293e),
        };
        if on_white { white } else { stone }
    }
}

/// Over a page while something on top of it needs an answer.
pub(crate) const DIMMED_PAGE: u32 = 0x000000a6;

/// The size and line height of words that aren't meant for reading at length.
pub(crate) const UI_SIZE: f32 = 13.5;
pub(crate) const UI_LINE: f32 = 20.;

// These are family names, not PostScript names. `assets/fonts/cut.py` makes them.
pub(crate) const UI_FONT: &str = "Castle Sans";
/// A little wider, for headings.
pub(crate) const HEAD_FONT: &str = "Castle Head";
/// Wider and heavier still, for the title of a page.
pub(crate) const TITLE_FONT: &str = "Castle Title";
pub(crate) const CODE_FONT: &str = "Castle Mono";

const FONTS: [&[u8]; 10] = [
    include_bytes!("../assets/fonts/castle-sans-400.ttf"),
    include_bytes!("../assets/fonts/castle-sans-400-italic.ttf"),
    include_bytes!("../assets/fonts/castle-sans-500.ttf"),
    include_bytes!("../assets/fonts/castle-sans-500-italic.ttf"),
    include_bytes!("../assets/fonts/castle-sans-600.ttf"),
    include_bytes!("../assets/fonts/castle-sans-600-italic.ttf"),
    include_bytes!("../assets/fonts/castle-head-600.ttf"),
    include_bytes!("../assets/fonts/castle-title-700.ttf"),
    include_bytes!("../assets/fonts/castle-mono-400.ttf"),
    include_bytes!("../assets/fonts/castle-mono-600.ttf"),
];

pub(crate) fn fonts() -> Vec<Cow<'static, [u8]>> {
    FONTS.into_iter().map(Cow::Borrowed).collect()
}

/// Styles that every screen shares.
pub(crate) trait Type: Styled + Sized {
    /// Digits of equal width, so changing numbers don't shift.
    fn figures(self) -> Self {
        self.font_features(FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])))
    }
}

impl<T: Styled> Type for T {}

pub(crate) fn init_kit(cx: &mut App) {
    use gpui::{px, rgb, rgba};
    use gpui_kit::component::{Theme, ThemeMode};

    gpui_kit::init(cx);
    if let Err(error) = cx.text_system().add_fonts(fonts()) {
        eprintln!("Could not load Castle's fonts: {error:#}");
    }
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        theme.font_family = UI_FONT.into();
        theme.mono_font_family = CODE_FONT.into();
        theme.radius = px(5.);
        theme.radius_lg = px(8.);
        theme.background = rgb(CANVAS).into();
        theme.foreground = rgb(TEXT).into();
        theme.input = rgb(ACTIVE).into();
        theme.border = rgb(LINE).into();
        theme.ring = rgb(ACCENT).into();
        theme.muted_foreground = rgb(MUTED).into();
        theme.popover = rgb(RAISED).into();
        theme.popover_foreground = rgb(TEXT).into();
        theme.selection = rgba(0xffffff33).into();
        theme.caret = rgb(0xffffff).into();
        theme.colors.list = rgb(RAISED).into();
        theme.list_hover = rgb(HOVER).into();
        theme.list_active = rgb(ACTIVE).into();
        theme.list_active_border = rgb(ACCENT).into();
        theme.shadow = false;
        let colors = &mut theme.colors;
        for (color, value) in [
            // Under the pointer, in menus and behind quiet buttons.
            (&mut colors.accent, 0x303030),
            (&mut colors.accent_foreground, TEXT),
            // White marks where you are, so even the main button is gray.
            (&mut colors.primary, BUTTON),
            (&mut colors.primary_hover, BUTTON_HOVER),
            (&mut colors.primary_active, BUTTON_HOVER),
            (&mut colors.primary_foreground, TEXT),
            (&mut colors.button_primary, BUTTON),
            (&mut colors.button_primary_hover, BUTTON_HOVER),
            (&mut colors.button_primary_active, BUTTON_HOVER),
            (&mut colors.button_primary_foreground, TEXT),
            (&mut colors.button, ACTIVE),
            (&mut colors.button_hover, BUTTON),
            (&mut colors.button_active, BUTTON_HOVER),
            (&mut colors.button_foreground, TEXT_SECONDARY),
            (&mut colors.secondary, ACTIVE),
            (&mut colors.secondary_hover, BUTTON),
            (&mut colors.secondary_active, BUTTON),
            (&mut colors.secondary_foreground, TEXT_SECONDARY),
            (&mut colors.button_secondary, ACTIVE),
            (&mut colors.button_secondary_hover, BUTTON),
            (&mut colors.button_secondary_active, BUTTON),
            (&mut colors.button_secondary_foreground, TEXT_SECONDARY),
            (&mut colors.danger, DANGER),
            // The new lines of a diff.
            (&mut colors.success, SUCCESS),
            (&mut colors.button_danger, 0x35191c),
            (&mut colors.button_danger_hover, 0x452125),
            (&mut colors.button_danger_active, 0x452125),
            (&mut colors.button_danger_foreground, DANGER),
            (&mut colors.link, TEXT),
            (&mut colors.link_hover, 0xffffff),
            (&mut colors.link_active, 0xffffff),
            (&mut colors.muted, HOVER),
            (&mut colors.skeleton, HOVER),
            (&mut colors.switch, BUTTON_HOVER),
            (&mut colors.switch_thumb, TEXT),
            (&mut colors.progress_bar, PROGRESS),
            (&mut colors.scrollbar_thumb, BUTTON_HOVER),
            (&mut colors.scrollbar_thumb_hover, STILL),
        ] {
            *color = rgb(value).into();
        }
        colors.overlay = rgba(DIMMED_PAGE).into();
    });
}

#[test]
fn status_labels_keep_contrast_on_both_sides_of_selection() {
    // Relative luminance in linear sRGB. Include a hovered button on each
    // surface since picking a status can put the pointer over its label.
    fn luminance(color: u32) -> f32 {
        let channel = |value: f32| {
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        let color = gpui::rgb(color);
        0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
    }

    for tone in [
        StatusTone::Neutral,
        StatusTone::Inactive,
        StatusTone::Progress,
        StatusTone::Review,
        StatusTone::Waiting,
        StatusTone::Success,
        StatusTone::Danger,
    ] {
        let on_stone = (luminance(tone.ink(false)) + 0.05) / (luminance(BUTTON_HOVER) + 0.05);
        let on_white = (luminance(0xdbdbdb) + 0.05) / (luminance(tone.ink(true)) + 0.05);
        assert!(on_stone >= 4.5, "{tone:?} on stone {on_stone}");
        assert!(on_white >= 4.5, "{tone:?} on white {on_white}");
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use gpui::{Font, FontStyle, FontWeight, PlatformTextSystem, font, px};

    use super::*;

    fn text_system() -> gpui_apple::AppleTextSystem {
        let system = gpui_apple::AppleTextSystem::new();
        system.add_fonts(fonts()).unwrap();
        system
    }

    fn width(system: &gpui_apple::AppleTextSystem, font: &Font, letter: char) -> gpui::Pixels {
        let id = system.font_id(font).unwrap();
        let glyph = system.glyph_for_char(id, letter).unwrap();
        px(system.advance(id, glyph).unwrap().width)
    }

    #[test]
    fn code_uses_a_fixed_width_font() {
        let system = text_system();
        let code = font(CODE_FONT);
        assert_eq!(width(&system, &code, 'i'), width(&system, &code, 'm'));
    }

    #[test]
    fn every_font_comes_with_the_app() {
        let system = text_system();
        for family in [UI_FONT, HEAD_FONT, TITLE_FONT, CODE_FONT] {
            assert!(system.font_id(&font(family)).is_ok(), "{family}");
        }
    }

    #[test]
    fn each_weight_and_slant_has_its_own_cut() {
        let system = text_system();
        let mut ids = Vec::new();
        for weight in [FontWeight::NORMAL, FontWeight::MEDIUM, FontWeight::SEMIBOLD] {
            for style in [FontStyle::Normal, FontStyle::Italic] {
                let font = Font {
                    weight,
                    style,
                    ..font(UI_FONT)
                };
                ids.push(system.font_id(&font).unwrap());
            }
        }
        ids.dedup();
        assert_eq!(ids.len(), 6);
    }

    #[test]
    fn figures_can_have_equal_widths() {
        let system = text_system();
        let figures = Font {
            features: FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])),
            ..font(UI_FONT)
        };
        let id = system.font_id(&figures).unwrap();
        let line = |text: &str| {
            let run = gpui::FontRun {
                len: text.len(),
                font_id: id,
            };
            system.layout_line(text, px(100.), &[run]).width
        };
        assert_eq!(line("111"), line("888"));
    }
}
