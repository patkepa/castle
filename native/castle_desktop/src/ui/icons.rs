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
