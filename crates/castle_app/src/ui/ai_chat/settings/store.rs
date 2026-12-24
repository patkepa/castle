//! Background-only credential access. UI state and the audit log never keep
//! provider tokens. The lock file is empty, including during token rotation.
use anyhow::{Context, Result, ensure};
use castle_runtime::{
    ChatProviderKind, RigProvider,
    chatgpt::{self, Login, Profile},
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

const CONNECTIONS: &str = "Connections";
const CHANGED: &str = "This connection changed. Reopen AI settings and choose a connection.";
const UNAVAILABLE: &str = "Couldn’t read Keychain. Unlock it and try again.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::ui::ai_chat) enum Key {
    #[default]
    OpenAi,
    Anthropic,
}

impl Key {
    fn account(self) -> &'static str {
        match self {
            Self::OpenAi => "OpenAI",
            Self::Anthropic => "Anthropic",
        }
    }
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::OpenAi => "OpenAI API key",
            Self::Anthropic => "Anthropic API key",
        }
    }
    fn provider(self, key: &str) -> Result<RigProvider> {
        match self {
            Self::OpenAi => RigProvider::new(key),
            Self::Anthropic => RigProvider::anthropic(key),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(in crate::ui::ai_chat) enum Connection {
    Api(Key),
    ChatGpt(String),
}

impl Connection {
    pub(in crate::ui::ai_chat) fn kind(&self) -> ChatProviderKind {
        match self {
            Self::Api(Key::OpenAi) => ChatProviderKind::Rig,
            Self::Api(Key::Anthropic) => ChatProviderKind::Anthropic,
            Self::ChatGpt(_) => ChatProviderKind::ChatGpt,
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
struct Settings {
    host: Option<String>,
    selected: Option<Connection>,
    profiles: Vec<Profile>,
    welcomed: bool,
}

impl Settings {
    fn profile(&mut self, id: &str) -> Result<&mut Profile> {
        self.profiles
            .iter_mut()
            .find(|p| p.id() == id)
            .context(CHANGED)
    }
}

pub(super) struct AccountRow {
    pub id: String,
    pub label: String,
    pub model: Option<String>,
}

#[derive(Default)]
pub(super) struct Summary {
    pub active: Option<Connection>,
    pub openai: bool,
    pub anthropic: bool,
    pub accounts: Vec<AccountRow>,
    pub welcome: bool,
    pub warning: Option<&'static str>,
}

impl Summary {
    pub fn saved(&self, key: Key) -> bool {
        match key {
            Key::OpenAi => self.openai,
            Key::Anthropic => self.anthropic,
        }
    }
    pub fn plan_label(&self, id: &str) -> &str {
        self.accounts
            .iter()
            .find(|row| row.id == id)
            .map_or("ChatGPT", |row| &row.label)
    }
}

pub(super) enum Operation {
    Load,
    Save(Key, String),
    Forget(Key),
    Select(Option<Connection>),
    Connected(Box<Profile>),
    Disconnect { id: String, forget: bool },
    DismissWelcome,
}

#[derive(Default, Clone)]
pub(in crate::ui::ai_chat) struct Store {
    root: PathBuf,
    #[cfg(test)]
    memory: std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<String, Vec<u8>>>>,
}

impl Store {
    pub(super) fn at(&self, root: &Path) -> Self {
        let mut store = self.clone();
        store.root = root.into();
        store
    }

    fn lock(&self) -> Result<File> {
        fs::create_dir_all(&self.root).context("Couldn’t open Castle’s settings folder.")?;
        let guard = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.root.join("chat-connections.lock"))
            .context("Couldn’t open the AI settings lock.")?;
        guard
            .try_lock()
            .context("Another Castle window is updating AI settings. Please retry.")?;
        Ok(guard)
    }

    fn settings(&self) -> Result<Settings> {
        if let Some(data) = self.get(CONNECTIONS)? {
            return serde_json::from_slice(&data).map_err(|_| anyhow::anyhow!(UNAVAILABLE));
        }
        // Preserve the original Keychain entry on upgrade. Once a choice
        // exists, an absent credential never selects another billing route.
        Ok(Settings {
            selected: self
                .get(Key::OpenAi.account())?
                .map(|_| Connection::Api(Key::OpenAi)),
            ..Default::default()
        })
    }

    fn persist(&self, settings: &Settings) -> Result<()> {
        self.put(CONNECTIONS, Some(&serde_json::to_vec(settings)?))
    }

    pub(super) fn login(&self, id: Option<&str>) -> Result<Login> {
        let _guard = self.lock()?;
        let mut settings = self.settings()?;
        let host = settings
            .host
            .get_or_insert_with(chatgpt::new_host_id)
            .clone();
        self.persist(&settings)?;
        Login::start(
            &host,
            id.map(|id| settings.profile(id)).transpose()?.as_deref(),
        )
    }

    fn refresh(&self, settings: &mut Settings, id: &str) -> Result<()> {
        if settings.profile(id)?.refresh_if_needed()? {
            self.persist(settings)?;
        }
        Ok(())
    }

    pub(in crate::ui::ai_chat) fn provider(&self, approved: &Connection) -> Result<RigProvider> {
        let _guard = self.lock()?;
        let mut settings = self.settings()?;
        ensure!(settings.selected.as_ref() == Some(approved), CHANGED);
        match approved {
            Connection::Api(key) => {
                let saved = self.get(key.account())?.context(CHANGED)?;
                key.provider(std::str::from_utf8(&saved).context(UNAVAILABLE)?)
            }
            Connection::ChatGpt(id) => {
                self.refresh(&mut settings, id)?;
                settings.profile(id)?.provider()
            }
        }
    }

    pub(super) fn apply(&self, operation: Operation) -> Result<Summary> {
        let _guard = self.lock()?;
        let mut settings = self.settings()?;
        let mut warning = None;
        let editing = !matches!(operation, Operation::Load);
        match operation {
            Operation::Load => {}
            Operation::Save(key, value) => {
                key.provider(&value)?;
                self.put(key.account(), Some(value.trim().as_bytes()))?;
                settings.selected = Some(Connection::Api(key));
            }
            Operation::Forget(key) => {
                self.put(key.account(), None)?;
                if settings.selected == Some(Connection::Api(key)) {
                    settings.selected = None;
                }
            }
            Operation::Select(connection) => {
                match &connection {
                    Some(Connection::ChatGpt(id)) => {
                        self.refresh(&mut settings, id)?;
                        settings.profile(id)?.select_model()?;
                    }
                    Some(Connection::Api(key)) => {
                        ensure!(self.get(key.account())?.is_some(), CHANGED)
                    }
                    None => {}
                }
                settings.selected = connection;
            }
            Operation::Connected(profile) => {
                settings.selected = Some(Connection::ChatGpt(profile.id().to_owned()));
                if let Some(saved) = settings
                    .profiles
                    .iter_mut()
                    .find(|p| p.id() == profile.id())
                {
                    ensure!(saved.same_registration(&profile), CHANGED);
                    *saved = *profile;
                } else {
                    settings.profiles.push(*profile);
                }
            }
            Operation::Disconnect { id, forget } => {
                if !settings.profile(&id)?.sign_out() {
                    warning = Some(
                        "Signed out locally. Remote revocation was unconfirmed. Disconnect Castle in ChatGPT settings.",
                    );
                }
                if settings.selected == Some(Connection::ChatGpt(id.clone())) {
                    settings.selected = None;
                }
                if forget {
                    settings.profiles.retain(|p| p.id() != id);
                }
            }
            Operation::DismissWelcome => settings.welcomed = true,
        }
        if editing {
            self.persist(&settings)?;
        }
        let openai = self.get(Key::OpenAi.account())?.is_some();
        let anthropic = self.get(Key::Anthropic.account())?.is_some();
        let accounts = settings
            .profiles
            .iter()
            .map(|p| {
                let suffix = &p.id()[p.id().floor_char_boundary(p.id().len().saturating_sub(6))..];
                AccountRow {
                    id: p.id().into(),
                    label: format!("{} · {suffix}", p.email().unwrap_or("Account")),
                    model: p.model().map(String::from),
                }
            })
            .collect();
        let welcome =
            matches!(settings.selected, Some(Connection::ChatGpt(_))) && !settings.welcomed;
        Ok(Summary {
            active: settings.selected,
            accounts,
            openai,
            anthropic,
            welcome,
            warning,
        })
    }
}

#[cfg(all(target_vendor = "apple", not(test)))]
impl Store {
    const SERVICE: &'static str = "Castle AI";
    const NOT_FOUND: i32 = -25300;
    fn get(&self, account: &str) -> Result<Option<Vec<u8>>> {
        match security_framework::passwords::get_generic_password(Self::SERVICE, account) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.code() == Self::NOT_FOUND => Ok(None),
            Err(_) => anyhow::bail!(UNAVAILABLE),
        }
    }
    fn put(&self, account: &str, value: Option<&[u8]>) -> Result<()> {
        use security_framework::passwords::{delete_generic_password, set_generic_password};
        if let Some(value) = value {
            set_generic_password(Self::SERVICE, account, value)
                .context("Couldn’t save this connection to Keychain.")?;
        } else if let Err(e) = delete_generic_password(Self::SERVICE, account)
            && e.code() != Self::NOT_FOUND
        {
            anyhow::bail!("Couldn’t remove the saved key from Keychain.");
        }
        Ok(())
    }
}

#[cfg(all(not(target_vendor = "apple"), not(test)))]
impl Store {
    fn get(&self, _: &str) -> Result<Option<Vec<u8>>> {
        Ok(None)
    }
    fn put(&self, _: &str, _: Option<&[u8]>) -> Result<()> {
        anyhow::bail!("Apple Keychain is unavailable on this device.")
    }
}

// Never read the developer’s credentials in a test.
#[cfg(test)]
impl Store {
    fn get(&self, account: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.memory.lock().unwrap().get(account).cloned())
    }
    fn put(&self, account: &str, value: Option<&[u8]>) -> Result<()> {
        let mut memory = self.memory.lock().unwrap();
        if let Some(value) = value {
            memory.insert(account.into(), value.to_vec());
        } else {
            memory.remove(account);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chatgpt_registration_and_host_survive_sign_out_without_enabling_a_saved_key() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::default().at(folder.path());
        store
            .apply(Operation::Save(Key::OpenAi, "sk-test".into()))
            .unwrap();
        drop(store.login(None).unwrap());
        let host = store.settings().unwrap().host.unwrap();
        for id in ["first-id", "second-id"] {
            // No session means sign-out and removal cannot call the network.
            let profile:Profile=serde_json::from_value(serde_json::json!({"subject":"one","email":"a@example.org","client_id":id,"session":null,"model":null})).unwrap();
            let summary = store
                .apply(Operation::Connected(Box::new(profile)))
                .unwrap();
            assert!(summary.welcome);
        }
        let summary = store.apply(Operation::DismissWelcome).unwrap();
        assert_ne!(summary.accounts[0].label, summary.accounts[1].label);
        assert!(store.provider(summary.active.as_ref().unwrap()).is_err());
        let summary = store
            .apply(Operation::Disconnect {
                id: "second-id".into(),
                forget: false,
            })
            .unwrap();
        assert!(summary.active.is_none() && summary.openai);
        assert_eq!(summary.accounts.len(), 2);
        let login = store.login(Some("second-id")).unwrap();
        assert!(login.browser_url().contains("client_id=second-id"));
        assert!(!login.browser_url().contains("id_token_hint"));
        let summary = store
            .apply(Operation::Disconnect {
                id: "second-id".into(),
                forget: true,
            })
            .unwrap();
        assert_eq!(summary.accounts.len(), 1);
        assert!(store.login(Some("second-id")).is_err());
        assert_eq!(store.settings().unwrap().host.unwrap(), host);
    }

    #[test]
    fn credentials_are_isolated_and_never_used_as_fallback() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::default().at(folder.path());
        let open = Connection::Api(Key::OpenAi);
        let claude = Connection::Api(Key::Anthropic);
        store
            .apply(Operation::Save(Key::OpenAi, "sk-test".into()))
            .unwrap();
        assert!(
            store
                .apply(Operation::Save(Key::Anthropic, "sk-test".into()))
                .is_err()
        );
        assert!(store.provider(&open).is_ok());
        store
            .apply(Operation::Save(
                Key::Anthropic,
                "sk-ant-api03-example".into(),
            ))
            .unwrap();
        assert!(store.provider(&open).is_err());
        assert!(store.provider(&claude).is_ok());
        let summary = store.apply(Operation::Forget(Key::Anthropic)).unwrap();
        assert!(summary.openai && summary.active.is_none());
        assert!(store.provider(&open).is_err());
        store.apply(Operation::Select(Some(open.clone()))).unwrap();
        assert_eq!(store.apply(Operation::Load).unwrap().active, Some(open));
        assert_eq!(
            fs::metadata(folder.path().join("chat-connections.lock"))
                .unwrap()
                .len(),
            0
        );
    }
}
