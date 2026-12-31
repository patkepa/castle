//! Device-local intensity of Brick's motion and color effects.

use std::{fs, path::Path};

use gpui::{App, Context, Global};
use serde::{Deserialize, Serialize};

use crate::ui::CastleApp;

const FILE: &str = "glitch.json";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::ui) enum Glitch {
    Off,
    Low,
    #[default]
    Medium,
    High,
}

impl Global for Glitch {}

impl Glitch {
    pub(in crate::ui) const ALL: [Self; 4] = [Self::Off, Self::Low, Self::Medium, Self::High];

    pub(in crate::ui) fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
        }
    }

    pub(super) fn amount(self) -> f32 {
        match self {
            Self::Off => 0.,
            Self::Low => 0.5,
            Self::Medium => 1.,
            Self::High => 1.7,
        }
    }

    /// Off still moves the selection as one piece. Reduce Motion also skips
    /// the trip and preserves the user's choice for when it is turned off.
    pub(in crate::ui) fn current(cx: &App) -> Self {
        if cx.reduce_motion() {
            Self::Off
        } else {
            cx.try_global::<Self>().copied().unwrap_or_default()
        }
    }

    /// Energy limits change what runs, leaving the choice in Settings intact.
    pub(in crate::ui) fn effects(cx: &App) -> Self {
        if crate::ui::energy::constrained(cx) {
            Self::Off
        } else {
            Self::current(cx)
        }
    }

    pub(in crate::ui) fn init(root: &Path, cx: &mut App) {
        if !cx.has_global::<Self>() {
            cx.set_global(Self::load(root));
        }
    }

    fn load(root: &Path) -> Self {
        fs::read(root.join(FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn save(self, root: &Path) -> anyhow::Result<()> {
        fs::create_dir_all(root)?;
        let file = tempfile::NamedTempFile::new_in(root)?;
        serde_json::to_writer(&file, &self)?;
        file.persist(root.join(FILE))?;
        Ok(())
    }
}

impl CastleApp {
    pub(in crate::ui) fn set_glitch(&mut self, choice: Glitch, cx: &mut Context<Self>) {
        if cx.reduce_motion() || choice == Glitch::current(cx) {
            return;
        }
        match choice.save(self.launcher.cache_root()) {
            Ok(()) => {
                cx.set_global(choice);
                cx.refresh_windows();
            }
            Err(error) => {
                self.show_context_feedback(format!("Could not save motion settings. {error}"), cx)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn energy_savings_suppress_effects_until_the_system_recovers(cx: &mut gpui::TestAppContext) {
        use crate::ui::energy::Constrained;
        cx.update(|cx| {
            cx.set_reduce_motion(false);
            cx.set_global(Glitch::High);
            cx.set_global(Constrained(true));
            assert_eq!(Glitch::current(cx), Glitch::High);
            assert_eq!(Glitch::effects(cx), Glitch::Off);
            cx.set_global(Constrained(false));
            assert_eq!(Glitch::effects(cx), Glitch::High);
        });
    }

    #[test]
    fn choices_survive_reopening_and_unknown_values_use_medium() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(Glitch::load(root), Glitch::Medium);
        for choice in Glitch::ALL {
            choice.save(root).unwrap();
            assert_eq!(Glitch::load(root), choice);
        }
        fs::write(root.join(FILE), b"\"unknown\"").unwrap();
        assert_eq!(Glitch::load(root), Glitch::Medium);
    }
}
