pub(super) mod motion;

use std::{
    borrow::Cow,
    sync::{Arc, LazyLock},
};

use gpui::{
    AnyElement, AssetSource, Image, ImageFormat, Img, InteractiveElement, IntoElement,
    SharedString, Styled, Svg, img, px, rgb, svg,
};

const ICONS: &[(&str, &[u8])] = include!("../../assets/blueprint_icons.rs");

// xtask runs in the workspace root. Two checkouts can share a Cargo target
// directory, so read the launching checkout's artwork once in development.
pub(crate) static APP_ICON: LazyLock<Arc<Image>> = LazyLock::new(|| {
    let embedded = include_bytes!("../../../../resources/app-icons/castle.png");
    #[cfg(feature = "dev-assets")]
    let bytes =
        std::fs::read("resources/app-icons/castle.png").unwrap_or_else(|_| embedded.to_vec());
    #[cfg(not(feature = "dev-assets"))]
    let bytes = embedded.to_vec();
    Arc::new(Image::from_bytes(ImageFormat::Png, bytes))
});

pub(super) fn app_icon(size: u32) -> Img {
    img(APP_ICON.clone())
        .debug_selector(|| "castle-icon".into())
        .size(px(size as f32))
        .flex_none()
}

// GPUI's SVG element only uses the alpha channel. Keep the two-tone Castle
// artwork intact in rows which otherwise use tinted Blueprint glyphs.
pub(super) fn row_icon(name: &str, color: u32) -> AnyElement {
    if name == ProjectIcon::DEFAULT.key {
        app_icon(20).into_any_element()
    } else {
        icon(name, 16, color).into_any_element()
    }
}

/// Shapes cut from the same stone as everything else, on a grid of 14 units.
const SHAPES: &[(&str, &str)] = &[
    (
        "shape/ink-pencil",
        r##"<path d="m1 13 .8-3.8 7.3-7.3 3 3-7.3 7.3L1 13zm1.5-2.9L2.2 11.8l1.7-.4zm1-1L5 10.6l5.5-5.5L9 3.6zM10 1l.5-.5a1 1 0 0 1 1.4 0l1.6 1.6a1 1 0 0 1 0 1.4L13 4z" fill-rule="evenodd"/>"##,
    ),
    (
        "shape/ink-fountain",
        r##"<path d="M1 12.1 3.2 5l4.7-1.6 2.7 2.7L9 10.8 1.9 13l4-4a1.6 1.6 0 1 0-.9-.9zM8.6 2.3 10.9 0 14 3.1l-2.3 2.3z"/>"##,
    ),
    (
        "shape/ink-marker",
        r##"<path fill-rule="evenodd" d="M.6 12.7V11l2.7-3.1L6 10.6l-2.1 2.1zM3.3 6.3 9.2.4l4.5 4.5-5.9 5.9zM5.5 6.3l2.3 2.3 3.7-3.7-2.3-2.3z"/>"##,
    ),
    (
        "shape/ink-laser",
        r##"<circle cx="9.5" cy="4.5" r="1.7"/><path fill="none" stroke="#fff" stroke-width="1.45" stroke-linecap="round" d="m1.6 12.4 5-5M9.5.7v.5m3.3 3.3h.5M9.5 7.8v.8M5.4 4.5h.8M6.6 1.6l.45.45m4.9 4.9.45.45m-.45-5.35.45-.45"/>"##,
    ),
    (
        "shape/ink-picker",
        r##"<path d="M12.8 1.2a2 2 0 0 0-2.8 0L7.5 3.7 6.2 2.5 5 3.7l1.2 1.2-5 5V12l-.7.7.8.8.7-.7h2.1l5-5 1.2 1.2 1.2-1.2-1.2-1.3 2.5-2.5a2 2 0 0 0 0-2.8zM7.3 6 8 6.7l-4.6 4.6h-.7v-.7z" fill-rule="evenodd"/>"##,
    ),
    (
        "shape/ink-fill",
        r##"<path d="M4.6 2.7 3 .9 4 .1l1.7 1.7.8-.8 5.4 5.5-5.5 5.6a1 1 0 0 1-1.5 0L.8 8a1 1 0 0 1 0-1.4zm1.1 1.1L2.5 7h6.9l.5-.5L6.5 3l-.2.2 1.6 1.6-1 1zM12 8.6c-.5.9-1.7 2.3-1.7 3.4a1.7 1.7 0 1 0 3.4 0c0-1.1-1.1-2.5-1.7-3.4z" fill-rule="evenodd"/>"##,
    ),
    (
        "shape/ink-stamp",
        r##"<path d="M4.2 3a2.8 2.8 0 1 1 5.6 0C9.8 4.5 8.4 5.2 8.4 7H11a2 2 0 0 1 2 2v1.5H1V9a2 2 0 0 1 2-2h2.6C5.6 5.2 4.2 4.5 4.2 3zM2 12h10v1.5H2z"/>"##,
    ),
    (
        "shape/ink-smart",
        r##"<path d="M1 1h12v3.5h-1.6V2.6H8v6H6v-6H2.6v1.9H1zM.5 10h13v3.2H.5z"/>"##,
    ),
    (
        "shape/ink-star",
        r##"<path d="M7 .3 9.1 4.6l4.7.7-3.4 3.3.8 4.8L7 11.1l-4.2 2.3.8-4.8L.2 5.3l4.7-.7z"/>"##,
    ),
    (
        "shape/ink-question",
        r##"<path fill="none" stroke="#fff" stroke-width="2" d="M3.6 4.4a3.4 3 0 1 1 5.3 2.45C7.2 7.8 7 8.2 7 9.8"/><circle cx="7" cy="12.2" r="1.2"/>"##,
    ),
    (
        "shape/ink-line",
        r##"<path d="M1.5 12.5 12.5 1.5" fill="none" stroke="#fff" stroke-linecap="round" stroke-width="1.8"/>"##,
    ),
    (
        "shape/ink-unlink",
        r##"<path d="M4.3 5.7 1.8 8.2a2.8 2.8 0 0 0 4 4l2.5-2.5m-2.6-5.4 2.5-2.5a2.8 2.8 0 0 1 4 4L9.7 8.3M1 1l12 12" fill="none" stroke="#fff" stroke-width="1.6"/>"##,
    ),
    (
        "shape/ink-partial",
        r##"<path d="M.8 8 5 3.8 10.2 9l-3.3 3.3H4.4zm8.3-7 4 4M12 1l-2.9 3" fill="none" stroke="#fff" stroke-width="1.3" stroke-linejoin="round"/>"##,
    ),
    (
        "shape/ink-rectangle",
        r##"<rect x="1.2" y="2.3" width="11.6" height="9.4" rx=".8" fill="none" stroke="#fff" stroke-width="1.5" stroke-linejoin="round"/>"##,
    ),
    (
        "shape/ink-rectangle-solid",
        r##"<rect x="1.2" y="2.3" width="11.6" height="9.4" rx=".8" stroke="#fff" stroke-width="1.5" stroke-linejoin="round"/>"##,
    ),
    (
        "shape/ink-ellipse",
        r##"<ellipse cx="7" cy="7" rx="6" ry="4.9" fill="none" stroke="#fff" stroke-width="1.5" stroke-linejoin="round"/>"##,
    ),
    (
        "shape/ink-ellipse-solid",
        r##"<ellipse cx="7" cy="7" rx="6" ry="4.9" stroke="#fff" stroke-width="1.5" stroke-linejoin="round"/>"##,
    ),
    (
        "shape/ink-triangle",
        r##"<path d="M7 1 13 12H1z" fill="none" stroke="#fff" stroke-width="1.5" stroke-linejoin="round"/>"##,
    ),
    (
        "shape/ink-triangle-solid",
        r##"<path d="M7 1 13 12H1z" stroke="#fff" stroke-width="1.5" stroke-linejoin="round"/>"##,
    ),
    (
        "shape/ink-diamond",
        r##"<path d="M7 .9 13.1 7 7 13.1 .9 7z" fill="none" stroke="#fff" stroke-width="1.5" stroke-linejoin="round"/>"##,
    ),
    (
        "shape/ink-diamond-solid",
        r##"<path d="M7 .9 13.1 7 7 13.1 .9 7z" stroke="#fff" stroke-width="1.5" stroke-linejoin="round"/>"##,
    ),
    (
        "shape/ink-box",
        r##"<rect x="1.7" y="1.7" width="10.6" height="10.6" rx="1.7" fill="none" stroke="#fff" stroke-width="1.5" stroke-linejoin="round"/>"##,
    ),
    (
        "shape/ink-box-solid",
        r##"<rect x="1.7" y="1.7" width="10.6" height="10.6" rx="1.7" stroke="#fff" stroke-width="1.5" stroke-linejoin="round"/>"##,
    ),
    (
        "shape/shapes",
        r##"<path fill="none" stroke="#fff" stroke-width="1.5" d="M1 1h8v8H1z"/><circle cx="9.5" cy="9.5" r="3.8"/>"##,
    ),
    (
        "shape/lasso",
        r##"<path fill="none" stroke="#fff" stroke-width="1.5" d="M3 9C-2 5 4 0 9 1.5S15 8 9 10Q6 11 4 9Q1 7 3 6C5 5 6 8 5 10L3 13"/>"##,
    ),
    (
        "shape/ink-more",
        r##"<path d="M.8 5.7h2.6v2.6H.8zM5.7 5.7h2.6v2.6H5.7zM10.6 5.7h2.6v2.6h-2.6z"/>"##,
    ),
    (
        "shape/grip",
        r##"<path d="M4 1.5h2v2H4zM8 1.5h2v2H8zM4 6h2v2H4zM8 6h2v2H8zM4 10.5h2v2H4zM8 10.5h2v2H8z"/>"##,
    ),
    (
        "shape/move",
        r##"<path d="M7 0l3 3H7.8v3.2H11V4l3 3-3 3V7.8H7.8V11H10l-3 3-3-3h2.2V7.8H3V10L0 7l3-3v2.2h3.2V3H4z"/>"##,
    ),
    (
        "shape/send",
        r##"<path d="M7 1.200 12.200 6.400 11 7.600 7.900 4.500V12.800H6.100V4.500L3 7.600 1.800 6.400z"/>"##,
    ),
    (
        "shape/stop",
        r##"<rect x="2.500" y="2.500" width="9" height="9" rx="2"/>"##,
    ),
    (
        "shape/archive",
        r##"<mask id="m"><path fill="#fff" d="M0 0h14v14H0z"/><path d="M5.200 8.200h3.600" stroke="#000" stroke-width="1.500"/></mask><path mask="url(#m)" d="M1.500 1.500h11a.5.5 0 0 1 .5.5v2.500a.5.5 0 0 1-.5.5h-11a.5.5 0 0 1-.5-.5V2a.5.5 0 0 1 .5-.5zM2 6h10v5.500A1.500 1.500 0 0 1 10.500 13h-7A1.500 1.500 0 0 1 2 11.500z"/>"##,
    ),
    (
        "shape/terminal",
        r##"<mask id="m"><path fill="#fff" d="M0 0h14v14H0z"/><path d="m3.700 4.700 2.300 2.300-2.300 2.300M7.500 9.500h3" fill="none" stroke="#000" stroke-width="1.500"/></mask><rect x="1" y="1.500" width="12" height="11" rx="2" mask="url(#m)"/>"##,
    ),
    (
        "shape/failed",
        r##"<mask id="m"><path fill="#fff" d="M0 0h14v14H0z"/><path d="m4.700 4.700 4.600 4.600m0-4.600-4.600 4.600" stroke="#000" stroke-width="1.700"/></mask><rect width="14" height="14" rx="4" mask="url(#m)"/>"##,
    ),
    (
        "shape/cancelled",
        r##"<rect x=".8" y=".8" width="12.400" height="12.400" rx="3.300" fill="none" stroke="#fff" stroke-width="1.600"/><path d="M4 7h6" stroke="#fff" stroke-width="1.600"/>"##,
    ),
    (
        "shape/cracked",
        r##"<path d="M4 0h4.600L5.200 14H4a4 4 0 0 1-4-4V4a4 4 0 0 1 4-4zM10.700 0A4 4 0 0 1 14 4v6a4 4 0 0 1-4 4H7.300z"/>"##,
    ),
    (
        "shape/pointer",
        r##"<path d="M2.700.8v11.700l2.900-2.700 1.700 3.700 2-.9-1.700-3.600h4z"/>"##,
    ),
    (
        "shape/text",
        r##"<path d="M1.500 1.500h11v3.700h-1.800v-1.700H8v7.200h1.500v1.800h-5v-1.800H6V3.500H3.300v1.700H1.500z"/>"##,
    ),
    (
        "shape/note",
        r##"<path d="M2.500 1h9A1.500 1.500 0 0 1 13 2.500V7.800H9.300A1.500 1.500 0 0 0 7.800 9.300V13H2.500A1.500 1.500 0 0 1 1 11.500v-9A1.500 1.500 0 0 1 2.500 1zM9 9.500A.5.5 0 0 1 9.500 9h3.300L9 12.800z"/>"##,
    ),
    (
        "shape/task",
        r##"<mask id="m"><path fill="#fff" d="M0 0h14v14H0z"/><path d="m4 7.200 2.200 2.200 4-4.600" fill="none" stroke="#000" stroke-width="1.700"/></mask><rect x="1" y="1" width="12" height="12" rx="2.500" mask="url(#m)"/>"##,
    ),
    (
        "shape/media",
        r##"<mask id="m"><path fill="#fff" d="M0 0h14v14H0z"/><circle cx="4.700" cy="4.900" r="1.300" fill="#000"/><path fill="#000" d="M2.500 11.500 5.700 8l1.600 1.600L9.700 6.500l2.300 3.200v1.800z"/></mask><rect x="1" y="1.500" width="12" height="11" rx="1.500" mask="url(#m)"/>"##,
    ),
    (
        "shape/eye",
        r##"<path d="M.9 7Q3.5 2.8 7 2.8T13.1 7Q10.5 11.2 7 11.2T.9 7Z" fill="none" stroke="#fff" stroke-width="1.4"/><circle cx="7" cy="7" r="2.1"/>"##,
    ),
    (
        "shape/eye-off",
        r##"<path d="M2 2l10 10M4.6 3.4Q2.5 4.4.9 7Q3.5 11.2 7 11.2q1.4 0 2.4-.6M6.7 2.8H7q3.5 0 6.1 4.2l-1.6 2" fill="none" stroke="#fff" stroke-linecap="round" stroke-width="1.4"/>"##,
    ),
    (
        "shape/link",
        r##"<path d="M6.200 3.900 7.600 2.500a2.750 2.750 0 0 1 3.900 3.900l-1.400 1.400M7.800 10.100 6.400 11.500a2.750 2.750 0 0 1-3.900-3.900l1.400-1.400M5.200 8.800l3.600-3.600" fill="none" stroke="#fff" stroke-width="1.700"/>"##,
    ),
    (
        "shape/pen",
        r##"<path d="M8.300 3.100 10.900 5.700 4.400 12.200 1.200 12.800 1.800 9.600zM9.100 2.300l1-1a1 1 0 0 1 1.400 0l1.200 1.200a1 1 0 0 1 0 1.400l-1 1z"/>"##,
    ),
    (
        "shape/highlighter",
        r##"<path d="M8.700.9 13.100 5.300 8.600 9.300 4.700 5.400zM4 6.200 7.800 10 6.900 11H4.800L3.900 11.900H1L3 9.800V7.300z"/>"##,
    ),
    (
        "shape/arrow",
        r##"<path d="M4 1.500h8.500V10h-1.900V4.700L2.800 12.500 1.500 11.200 9.300 3.400H4z"/>"##,
    ),
    (
        "shape/eraser",
        r##"<path d="M8.400 1.300a1 1 0 0 1 1.400 0l2.900 2.900a1 1 0 0 1 0 1.400L9.500 8.800 5.200 4.500zM4.500 5.200 8.800 9.500 7 11.300h5.500v1.500H4.100L1.300 9.900a1 1 0 0 1 0-1.400z"/>"##,
    ),
    (
        "shape/draw",
        r##"<path d="M7.700 2.400 10 4.700 4.300 10.400 1.400 11 2 8.100zM8.400 1.700l.7-.7a1 1 0 0 1 1.400 0l.9.9a1 1 0 0 1 0 1.400l-.7.7zM6.500 11h6.300v1.700H4.800z"/>"##,
    ),
];

/// One of the shapes above, or an icon where there is none by this name.
pub(super) fn glyph(name: &str, size: f32, color: u32) -> Svg {
    if SHAPES
        .iter()
        .any(|(shape, _)| shape.ends_with(name) && shape.len() == name.len() + 6)
    {
        shape(name, size, color)
    } else {
        icon(name, 16, color).size(px(size))
    }
}

pub(super) fn shape(name: &str, size: f32, color: u32) -> Svg {
    svg()
        .path(format!("shape/{name}"))
        .size(px(size))
        .flex_none()
        .text_color(rgb(color))
}

fn asset(path: &str) -> Option<(&'static str, &'static [u8])> {
    ICONS
        .binary_search_by_key(&path, |(key, _)| *key)
        .ok()
        .map(|index| ICONS[index])
}

gpui_kit::assets::icon_assets!(
    DrawingIcons,
    [Mic, Archive, GitBranch, Diff, SquareTerminal]
);

pub(crate) struct IconAssets;

impl AssetSource for IconAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, svg)) = asset(path) {
            return Ok(Some(Cow::Borrowed(svg)));
        }
        if let Some((_, shape)) = SHAPES.iter().find(|(name, _)| *name == path) {
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14">{shape}</svg>"#
            );
            return Ok(Some(Cow::Owned(svg.into_bytes())));
        }
        if let Some(svg) = DrawingIcons.load(path)? {
            return Ok(Some(svg));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(DrawingIcons.list(path)?);
        let path = path.trim_end_matches('/');
        paths.extend(
            ICONS
                .iter()
                .filter(|(key, _)| {
                    path.is_empty()
                        || key
                            .split_once('/')
                            .is_some_and(|(directory, _)| directory == path)
                })
                .map(|(key, _)| SharedString::from(*key)),
        );
        Ok(paths)
    }
}

pub(super) fn icon(name: &str, size: u32, color: u32) -> Svg {
    if name == "chevron-up" {
        return icon("chevron-down", size, color).with_transformation(
            gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI)),
        );
    }
    let artwork_size = if size < 20 { 16 } else { 20 };
    let path = asset(&format!("{artwork_size}/{name}"))
        .map(|(key, _)| key)
        .unwrap_or(if artwork_size == 16 {
            "16/folder-open"
        } else {
            "20/folder-open"
        });
    svg()
        .path(path)
        .size(px(size as f32))
        .flex_none()
        .text_color(rgb(color))
}

#[derive(Clone, Copy)]
pub(super) struct ProjectIcon {
    pub key: &'static str,
    pub label: &'static str,
}

impl ProjectIcon {
    const fn new(key: &'static str, label: &'static str) -> Self {
        Self { key, label }
    }

    pub const DEFAULT: Self = Self::new("castle", "Castle (default)");
    pub const ALL: [Self; 19] = [
        Self::DEFAULT,
        // "book" was also saved when resetting to the old default.
        Self::new("open-book", "Book"),
        Self::new("clipboard", "Clipboard"),
        Self::new("edit", "Pencil"),
        Self::new("folder-close", "Folder"),
        Self::new("inbox", "Inbox"),
        Self::new("database", "Database"),
        Self::new("heart", "Heart"),
        Self::new("person", "Person"),
        Self::new("people", "Team"),
        Self::new("chat", "Chat"),
        Self::new("calendar", "Calendar"),
        Self::new("target", "Target"),
        Self::new("globe-network", "Globe"),
        Self::new("map-marker", "Location"),
        Self::new("graph", "Network"),
        Self::new("grid-view", "Grid"),
        Self::new("media", "Picture"),
        Self::new("video", "Video"),
    ];

    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|item| item.key == key)
            .unwrap_or(Self::DEFAULT)
    }

    pub fn glyph(self) -> &'static str {
        match self.key {
            "open-book" => "book",
            key => key,
        }
    }

    pub fn render(self, color: u32) -> AnyElement {
        row_icon(self.glyph(), color)
    }
}

impl super::CastleApp {
    pub(super) fn project_icon(&self) -> ProjectIcon {
        ProjectIcon::from_key(&self.library_state.preferences().project_icon)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_and_legacy_project_icons_use_castle() {
        for key in ["", "tc", "book", "castle", "unknown"] {
            assert_eq!(ProjectIcon::from_key(key).key, "castle");
        }
        assert_eq!(ProjectIcon::from_key("open-book").glyph(), "book");
        assert_eq!(ProjectIcon::from_key("heart").key, "heart");
    }

    #[test]
    fn project_icons_have_artwork() {
        let image = image::load_from_memory(&APP_ICON.bytes).unwrap();
        assert_eq!((image.width(), image.height()), (1024, 1024));
        for item in ProjectIcon::ALL.into_iter().skip(1) {
            assert!(
                asset(&format!("16/{}", item.glyph())).is_some(),
                "{}",
                item.key
            );
        }
    }

    #[test]
    fn mac_and_ios_icons_match_the_in_app_artwork() {
        let png = &APP_ICON.bytes;
        let icns = include_bytes!("../../../../resources/app-icons/castle.icns");
        assert!(icns.windows(png.len()).any(|entry| entry == png));

        // iOS applies its own corner mask and requires an opaque image.
        let ios = image::load_from_memory(include_bytes!(
            "../../../../resources/app-icons/Assets.xcassets/AppIcon.appiconset/AppIcon.png"
        ))
        .unwrap();
        assert!(!ios.color().has_alpha());
        assert!(ios.into_rgb8() == image::load_from_memory(png).unwrap().into_rgb8());
    }
}
