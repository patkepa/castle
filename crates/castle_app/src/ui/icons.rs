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

fn asset(path: &str) -> Option<(&'static str, &'static [u8])> {
    ICONS
        .binary_search_by_key(&path, |(key, _)| *key)
        .ok()
        .map(|index| ICONS[index])
}

gpui_kit::assets::icon_assets!(
    DrawingIcons,
    [
        PencilLine,
        Pencil,
        Highlighter,
        MoveUpRight,
        Eraser,
        Mic,
        Archive,
        GitBranch,
        Diff,
        Shield,
        ShieldOff,
        SquareTerminal
    ]
);

pub(crate) struct IconAssets;

impl AssetSource for IconAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, svg)) = asset(path) {
            return Ok(Some(Cow::Borrowed(svg)));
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
