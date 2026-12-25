use std::{fs, path::Path};

use gpui::{Context, Keystroke, Modifiers};
use serde::{Deserialize, Serialize};

use super::CastleApp;

#[derive(Default, Deserialize, Serialize, Clone, Copy)]
#[serde(default)]
pub(in crate::ui) struct Preferences {
    language: Language,
    alternate_key: bool,
    pub(in crate::ui) agent_terms: bool,
    pub(in crate::ui) clean_fillers: bool,
}

#[derive(Default, Deserialize, Serialize, Clone, Copy)]
enum Language {
    #[default]
    System,
    English,
    Polish,
}

impl Preferences {
    pub(in crate::ui) fn load(root: &Path) -> Self {
        fs::read(root.join("dictation.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub(super) fn language(self) -> &'static str {
        match self.language {
            Language::System => "",
            Language::English => "en-US",
            Language::Polish => "pl-PL",
        }
    }

    pub(in crate::ui) fn language_label(self) -> &'static str {
        match self.language {
            Language::System => "System",
            Language::English => "English (US)",
            Language::Polish => "Polski",
        }
    }

    pub(in crate::ui) fn shortcut(self) -> &'static str {
        if self.alternate_key {
            "⌃⇧R"
        } else {
            "⌃⇧D"
        }
    }

    pub(super) fn key(self) -> &'static str {
        if self.alternate_key { "r" } else { "d" }
    }

    pub(super) fn matches(self, key: &Keystroke) -> bool {
        key.key.eq_ignore_ascii_case(self.key())
            && key.modifiers
                == Modifiers {
                    control: true,
                    shift: true,
                    ..Default::default()
                }
    }

    pub(super) fn transcript(self, text: &str, agent: bool) -> String {
        if !agent || !self.clean_fillers {
            return text.trim().to_owned();
        }
        static FILLERS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"(?i)(^|\s)(?:um+|uh+)[, ]+(?:\s*)").unwrap()
        });
        FILLERS.replace_all(text.trim(), "$1").trim().to_owned()
    }
}

impl CastleApp {
    pub(in crate::ui) fn cycle_language(&mut self, cx: &mut Context<Self>) {
        self.change_dictation(
            |p| {
                p.language = match p.language {
                    Language::System => Language::English,
                    Language::English => Language::Polish,
                    Language::Polish => Language::System,
                }
            },
            cx,
        );
    }

    pub(in crate::ui) fn cycle_shortcut(&mut self, cx: &mut Context<Self>) {
        self.change_dictation(|p| p.alternate_key = !p.alternate_key, cx);
    }

    pub(in crate::ui) fn change_dictation(
        &mut self,
        update: impl FnOnce(&mut Preferences),
        cx: &mut Context<Self>,
    ) {
        let root = self.launcher.cache_root();
        let mut prefs = self.dictation.preferences;
        update(&mut prefs);
        let save = || -> anyhow::Result<()> {
            fs::create_dir_all(root)?;
            let temp = tempfile::NamedTempFile::new_in(root)?;
            serde_json::to_writer(&temp, &prefs)?;
            temp.persist(root.join("dictation.json"))?;
            Ok(())
        };
        match save() {
            Ok(()) => self.dictation.preferences = prefs,
            Err(error) => self
                .show_context_feedback(format!("Could not save dictation settings. {error}"), cx),
        }
        cx.notify();
    }
}

#[test]
fn dictation_cleanup_is_opt_in_and_limited_to_agent_prompts() {
    let mut prefs = Preferences::default();
    let text = "Refactor um GPUI, uh, please.";
    assert_eq!(prefs.transcript(text, true), text);
    prefs.clean_fillers = true;
    assert_eq!(prefs.transcript(text, false), text);
    assert_eq!(prefs.transcript(text, true), "Refactor GPUI, please.");
}
