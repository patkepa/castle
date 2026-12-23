pub(super) mod motion;

use std::borrow::Cow;

use gpui::{AssetSource, SharedString, Styled, Svg, px, rgb, svg};

const ICONS: &[(&str, &[u8])] = include!("../../assets/blueprint_icons.rs");

fn asset(path: &str) -> Option<(&'static str, &'static [u8])> {
    ICONS
        .binary_search_by_key(&path, |(key, _)| *key)
        .ok()
        .map(|index| ICONS[index])
}

pub(crate) struct IconAssets;

impl AssetSource for IconAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, svg)) = asset(path) {
            return Ok(Some(Cow::Borrowed(svg)));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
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

    const DEFAULT: Self = Self::new("book", "Book (default)");
    pub const ALL: [Self; 18] = [
        Self::DEFAULT,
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

    pub fn render(self, color: u32) -> Svg {
        icon(self.key, 16, color)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_icons_have_artwork_and_legacy_marks_fall_back_to_book() {
        for key in ["", "tc", "unknown"] {
            assert_eq!(ProjectIcon::from_key(key).key, "book");
        }
        for item in ProjectIcon::ALL {
            assert!(asset(&format!("16/{}", item.key)).is_some(), "{}", item.key);
        }
    }
}
