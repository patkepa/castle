//! Device-local zoom for the whole Castle window, independent of document zoom.

use std::{cell::Cell, fs, path::Path, rc::Rc};

use gpui::{
    App, Bounds, Context, Div, Global, KeyBinding, Pixels, Point, Window, div, point, prelude::*,
    px,
};
use gpui_kit::component::Disableable;

use super::{
    CastleApp,
    brick::GAP,
    controls::{glyph_button, stone_button, words},
    form_factor::FormFactor,
};
use crate::theme::Type;

#[cfg(not(target_os = "ios"))]
mod platform;
#[cfg(not(target_os = "ios"))]
pub(crate) use platform::desktop_platform;

const FILE: &str = "ui-scale.json";
const MIN: u8 = 80;
const MAX: u8 = 150;
const STEP: u8 = 10;

/// Shared with GPUI's platform adapter, which samples it on resize and input.
#[derive(Clone)]
pub(crate) struct UiScale(Rc<Cell<u8>>);

impl Global for UiScale {}

impl UiScale {
    #[cfg(not(target_os = "ios"))]
    pub(super) fn load(root: &Path) -> Self {
        let percent = fs::read(root.join(FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<u8>(&bytes).ok())
            .filter(|value| (MIN..=MAX).contains(value) && value.is_multiple_of(STEP))
            .unwrap_or(100);
        Self(Rc::new(Cell::new(percent)))
    }

    fn save(&self, root: &Path) -> anyhow::Result<()> {
        fs::create_dir_all(root)?;
        let file = tempfile::NamedTempFile::new_in(root)?;
        serde_json::to_writer(&file, &self.0.get())?;
        file.persist(root.join(FILE))?;
        Ok(())
    }

    fn factor(&self) -> f32 {
        f32::from(self.0.get()) / 100.
    }
}

pub(super) fn factor(cx: &App) -> f32 {
    cx.try_global::<UiScale>().map_or(1., UiScale::factor)
}

/// Embedded views and system text services work in native window points.
pub(super) fn native_bounds(mut bounds: Bounds<Pixels>, cx: &App) -> Bounds<Pixels> {
    bounds *= factor(cx);
    bounds
}

pub(crate) fn traffic_lights(cx: &App) -> Point<Pixels> {
    // macOS keeps the 14 pt buttons at their native size. Center them in the bar.
    let bar = FormFactor::Desktop.metrics().course + px(2. * GAP);
    point(px(14.), (bar * factor(cx) - px(14.)) / 2.)
}

#[derive(Clone, Copy, PartialEq, gpui::Action)]
#[action(namespace = castle, no_json)]
pub(super) enum ZoomUi {
    In,
    Out,
    Reset,
}

const BROWSE: &str = "Castle && !CastleTextInput && !Input && !CastleNoteEditor && !CastleTerminal && !CastleSheetGrid && !CastleWidget && !CastlePeopleGraph";

pub(super) fn bind_keys(cx: &mut App) {
    if !cx.has_global::<UiScale>() {
        return;
    }
    let [plus, equal, shifted, minus, zero] = if cfg!(target_os = "macos") {
        ["cmd-+", "cmd-=", "cmd-shift-=", "cmd--", "cmd-0"]
    } else {
        ["ctrl-+", "ctrl-=", "ctrl-shift-=", "ctrl--", "ctrl-0"]
    };
    cx.bind_keys([
        KeyBinding::new(plus, ZoomUi::In, None),
        KeyBinding::new(equal, ZoomUi::In, None),
        KeyBinding::new(shifted, ZoomUi::In, None),
        KeyBinding::new(minus, ZoomUi::Out, None),
        KeyBinding::new(zero, ZoomUi::Reset, None),
        KeyBinding::new("+", ZoomUi::In, Some(BROWSE)),
        KeyBinding::new("shift-=", ZoomUi::In, Some(BROWSE)),
        KeyBinding::new("-", ZoomUi::Out, Some(BROWSE)),
    ]);
}

impl CastleApp {
    pub(super) fn zoom_ui(&mut self, action: &ZoomUi, window: &mut Window, cx: &mut Context<Self>) {
        let Some(scale) = cx.try_global::<UiScale>() else {
            return;
        };
        let current = scale.0.get();
        let next = match action {
            ZoomUi::In => (current + STEP).min(MAX),
            ZoomUi::Out => (current - STEP).max(MIN),
            ZoomUi::Reset => 100,
        };
        if current == next {
            return;
        }
        scale.0.set(next);
        if let Err(error) = scale.save(self.launcher.cache_root()) {
            self.show_context_feedback(format!("Could not save interface size. {error}"), cx);
        }
        #[cfg(target_os = "macos")]
        window.set_traffic_light_position(traffic_lights(cx));
        window.bounds_changed(cx);
    }

    pub(super) fn zoom_controls(&self, cx: &mut Context<Self>) -> Option<Div> {
        let percent = cx.try_global::<UiScale>()?.0.get();
        let height = self.metrics().menu_row;
        let step = |id, icon, label, action, disabled| {
            glyph_button(id, icon, label, false, cx)
                .size(height)
                .disabled(disabled)
                .on_click(cx.listener(move |app, _, window, cx| app.zoom_ui(&action, window, cx)))
        };
        let reset = stone_button("ui-zoom-reset", cx)
            .debug_selector(|| "ui-zoom-reset".into())
            .p_0()
            .w(px(56.))
            .accessibility_label(format!("Interface size {percent}%, reset to 100%"))
            .tooltip("Reset to 100%")
            .child(words(format!("{percent}%")).figures())
            .on_click(cx.listener(|app, _, window, cx| app.zoom_ui(&ZoomUi::Reset, window, cx)));
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .h(height)
                .pl(px(10.))
                .child(words("Interface size").flex_1())
                .child(step(
                    "ui-zoom-out",
                    "minus",
                    "Zoom out",
                    ZoomUi::Out,
                    percent == MIN,
                ))
                .child(reset)
                .child(step(
                    "ui-zoom-in",
                    "plus",
                    "Zoom in",
                    ZoomUi::In,
                    percent == MAX,
                )),
        )
    }
}

#[cfg(all(test, not(target_os = "ios")))]
mod tests {
    use super::*;
    use gpui::{KeyBindingContextPredicate, KeyContext};

    #[test]
    fn invalid_or_outdated_preferences_open_at_actual_size() {
        let root = tempfile::tempdir().unwrap();
        for value in ["null", "-1", "0", "85", "200", "broken"] {
            fs::write(root.path().join(FILE), value).unwrap();
            assert_eq!(UiScale::load(root.path()).factor(), 1.);
        }
    }

    #[test]
    fn bare_keys_leave_editors_and_graph_controls_alone() {
        let binding = KeyBindingContextPredicate::parse(BROWSE).unwrap();
        let shell = KeyContext::parse("Castle").unwrap();
        assert!(binding.depth_of(std::slice::from_ref(&shell)).is_some());
        for context in [
            "CastleTextInput",
            "Input",
            "CastleNoteEditor",
            "CastleTerminal",
            "CastleSheetGrid",
            "CastleWidget",
            "CastlePeopleGraph",
        ] {
            assert!(
                binding
                    .depth_of(&[shell.clone(), KeyContext::parse(context).unwrap()])
                    .is_none(),
                "{context}"
            );
        }
    }
}
