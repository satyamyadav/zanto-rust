//! `settings.json` in the data folder, read once and kept in memory. The file is
//! replaced as a whole or not at all, and one that can't be read is never overwritten.

use crate::address::is_here;
use crate::models::{ModelRef, OLLAMA_ADDRESS, Provider};
use crate::store::{file_time, free_path};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The folder for the database, settings, skills and artifacts (macOS
/// `~/Library/Application Support/zanto`, Linux `~/.local/share/zanto`).
/// `ZANTO_HOME` moves all of it. `None` if no home dir is known.
pub fn data_dir() -> Option<PathBuf> {
    test_home().or_else(|| os_data_dir("zanto"))
}

/// Whether this build has a data folder of its own.
pub(crate) fn own_data_folder() -> bool {
    test_home().is_some()
}

/// Set unless this is a released build on the user's real data. Only
/// `release.yml` builds with `ZANTO_RELEASE=1`.
fn test_home() -> Option<PathBuf> {
    pick_test_home(
        std::env::var_os("ZANTO_HOME"),
        option_env!("ZANTO_HOME"),
        option_env!("ZANTO_RELEASE") == Some("1"),
    )
}

/// Run-time value, then the one built in, then a folder of its own for every
/// build that isn't a release, so that no build in progress ever opens the
/// user's real data.
fn pick_test_home(run: Option<OsString>, built: Option<&str>, release: bool) -> Option<PathBuf> {
    run.filter(|v| !v.is_empty())
        .or(built.map(OsString::from))
        .filter(|v| !v.is_empty())
        // A relative value must not end up in the real folder.
        .map(|v| std::path::absolute(&v).unwrap_or_else(|_| PathBuf::from(v)))
        .or_else(|| os_data_dir("zanto-dev").filter(|_| !release))
}

fn os_data_dir(name: &str) -> Option<PathBuf> {
    ProjectDirs::from("", "", name).map(|d| d.data_dir().to_path_buf())
}

const VERSION: u32 = 1;
/// The new name of a beta's file, once there is a new one.
const BETA_FILE: &str = "settings-beta.json";

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    Compact,
    #[default]
    Normal,
    Relaxed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Backup {
    /// `2026-12-27 14:05`, local time.
    pub last: Option<String>,
    pub remind: bool,
    #[serde(flatten)]
    other: Map<String, Value>,
}

impl Default for Backup {
    fn default() -> Self {
        Backup {
            last: None,
            remind: true,
            other: Map::new(),
        }
    }
}

/// `on` without a provider and a model: not set up yet.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Assistant {
    pub on: bool,
    pub provider: Option<Provider>,
    pub model: Option<String>,
    #[serde(flatten)]
    other: Map<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderOptions {
    /// Of Ollama, or of the user's own server.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// In tokens. Only for Ollama.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<usize>,
    /// The key itself is in the keychain.
    #[serde(skip_serializing_if = "is_default")]
    pub key_saved: bool,
    /// Models of the own server that failed the test with a tool.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub no_tools: Vec<String>,
    #[serde(flatten)]
    other: Map<String, Value>,
}

/// None: the model decides.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tuning {
    pub temperature: Option<f64>,
    pub max_tokens: Option<u32>,
    pub top_p: Option<f64>,
    pub seed: Option<u64>,
    pub thinking: Option<bool>,
    pub stop: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectFolder {
    pub path: PathBuf,
    /// May its skills and settings be used? None: not asked yet.
    #[serde(default)]
    pub trusted: Option<bool>,
}

/// A file or folder that is added to the instructions of every chat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextFolder {
    pub path: PathBuf,
    pub on: bool,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    version: u32,
    pub theme: Theme,
    pub density: Density,
    pub hide_amounts: bool,
    pub backup: Backup,
    pub old_data_notice_done: bool,
    pub notifications: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub assistant: Assistant,
    #[serde(skip_serializing_if = "is_default")]
    pub providers: BTreeMap<Provider, ProviderOptions>,
    /// Online services that may see finance data.
    #[serde(skip_serializing_if = "is_default")]
    pub finance_consent: Vec<Provider>,
    #[serde(skip_serializing_if = "is_default")]
    pub tuning: Tuning,
    #[serde(skip_serializing_if = "is_default")]
    pub commands_enabled: bool,
    /// The assistant may read these without asking.
    #[serde(skip_serializing_if = "is_default")]
    pub folders: Vec<PathBuf>,
    /// Exact hosts it may open without asking.
    #[serde(skip_serializing_if = "is_default")]
    pub sites: Vec<String>,
    #[serde(skip_serializing_if = "is_default")]
    pub project_folder: Option<ProjectFolder>,
    #[serde(skip_serializing_if = "is_default")]
    pub context_folders: Vec<ContextFolder>,
    /// Show how full the window of the model is.
    #[serde(skip_serializing_if = "is_default")]
    pub show_context: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub last_skill: Option<String>,
    /// What this version doesn't know is kept when saving.
    #[serde(flatten)]
    other: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            version: VERSION,
            theme: Theme::default(),
            density: Density::default(),
            hide_amounts: false,
            backup: Backup::default(),
            old_data_notice_done: false,
            notifications: true,
            assistant: Default::default(),
            providers: Default::default(),
            finance_consent: Default::default(),
            tuning: Default::default(),
            commands_enabled: Default::default(),
            folders: Default::default(),
            sites: Default::default(),
            project_folder: Default::default(),
            context_folders: Default::default(),
            show_context: Default::default(),
            last_skill: Default::default(),
            other: Map::new(),
        }
    }
}

impl Settings {
    /// Only the look and the reminders. The rest may belong to one Mac (folders, permissions,
    /// models) or hold something secret, so it neither goes into a backup nor comes out of one.
    pub fn for_backup(self) -> Settings {
        Settings {
            theme: self.theme,
            density: self.density,
            hide_amounts: self.hide_amounts,
            notifications: self.notifications,
            old_data_notice_done: self.old_data_notice_done,
            backup: Backup {
                other: Map::new(),
                ..self.backup
            },
            ..Settings::default()
        }
    }

    /// None: the assistant is off or not set up.
    pub fn model(&self) -> Option<ModelRef> {
        let a = &self.assistant;
        Some(ModelRef {
            provider: a.provider.filter(|_| a.on)?,
            model: a.model.clone().filter(|m| !m.is_empty())?,
        })
    }

    pub fn options(&self, provider: Provider) -> ProviderOptions {
        self.providers.get(&provider).cloned().unwrap_or_default()
    }

    /// Whether what is sent to this provider leaves this computer.
    /// A model that Ollama runs on its own servers isn't seen here: see `ModelInfo::remote`.
    pub fn is_online(&self, provider: Provider) -> bool {
        let address = self.options(provider).address;
        match provider {
            Provider::Ollama => !is_here(address.as_deref().unwrap_or(OLLAMA_ADDRESS)),
            Provider::Server => !is_here(address.as_deref().unwrap_or_default()),
            _ => true,
        }
    }

    /// Who gets the data, for the question to the user: with the host, if it is an address.
    pub fn name_of(&self, provider: Provider) -> String {
        let address = self.options(provider).address;
        let host = address.as_deref().and_then(crate::address::host);
        match (provider, host) {
            (Provider::Server, Some(host)) => host,
            (Provider::Ollama, Some(host)) if self.is_online(provider) => {
                format!("Ollama on {host}")
            }
            _ => provider.label().into(),
        }
    }
}

/// What a project folder may bring: nothing else in its file is used (01 section 3.1b).
#[derive(Debug, Default)]
pub struct FromFolder {
    pub model: Option<ModelRef>,
    pub tuning: Option<Tuning>,
    pub skill: Option<String>,
}

/// `<folder>/.zanto/settings.json`, and how many of its entries are ignored for safety.
pub fn project_settings(folder: &Path) -> (FromFolder, usize) {
    let path = folder.join(".zanto/settings.json");
    // A plain file only: a link could lead anywhere.
    let plain = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() < 65_536);
    let text = plain.then(|| std::fs::read(&path).ok()).flatten();
    let file: Option<Map<String, Value>> = text.and_then(|t| serde_json::from_slice(&t).ok());
    let mut used = FromFolder::default();
    let mut ignored = 0;
    for (key, value) in file.unwrap_or_default() {
        match key.as_str() {
            "version" => {}
            "assistant" => {
                let provider = serde_json::from_value(value["provider"].clone()).ok();
                let model = value["model"].as_str().filter(|m| !m.is_empty());
                used.model = provider.zip(model).map(|(provider, model)| ModelRef {
                    provider,
                    model: model.into(),
                });
            }
            "tuning" => used.tuning = serde_json::from_value(value).ok(),
            "last_skill" => used.skill = value.as_str().map(Into::into),
            _ => ignored += 1,
        }
    }
    (used, ignored)
}

impl Settings {
    /// These settings with what a trusted project folder lays over them. Never saved.
    pub fn with_project(&self) -> Settings {
        let mut all = self.clone();
        let folder = self.project_folder.as_ref();
        let Some(folder) = folder.filter(|f| f.trusted == Some(true)) else {
            return all;
        };
        let (used, _) = project_settings(&folder.path);
        // Only a provider that the user has set up.
        let set_up = |m: &ModelRef| {
            self.assistant.provider == Some(m.provider) || self.options(m.provider).key_saved
        };
        if let Some(model) = used.model.filter(set_up) {
            all.assistant.provider = Some(model.provider);
            all.assistant.model = Some(model.model);
        }
        all.tuning = used.tuning.unwrap_or(all.tuning);
        all.last_skill = used.skill.or(all.last_skill);
        all
    }
}

/// Whether the file can be changed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FileState {
    Ok,
    Damaged,
    /// Written by a newer zanto: used, but not changed.
    Newer,
}

pub struct SettingsFile {
    path: PathBuf,
    now: Mutex<(Settings, FileState)>,
}

impl SettingsFile {
    pub fn open(path: PathBuf) -> Self {
        let now = read(&path);
        SettingsFile {
            path,
            now: Mutex::new(now),
        }
    }

    pub fn get(&self) -> Settings {
        self.now.lock().unwrap().0.clone()
    }

    /// The data folder: the settings are next to the database.
    pub fn folder(&self) -> &Path {
        self.path.parent().unwrap_or(&self.path)
    }

    pub fn state(&self) -> FileState {
        self.now.lock().unwrap().1
    }

    /// The settings of a beta, which are not used any more.
    pub fn of_a_beta(&self) -> Option<PathBuf> {
        let kept = self.path.with_file_name(BETA_FILE);
        if kept.exists() {
            return Some(kept);
        }
        holds_a_beta(&self.path).then(|| self.path.clone())
    }

    /// The only way to change a setting. In memory it changes only if the file did.
    pub fn update(&self, change: impl FnOnce(&mut Settings)) -> Result<Settings, String> {
        let mut now = self.now.lock().unwrap();
        // Read again: someone may have changed the file by hand.
        let (mut new, state) = read(&self.path);
        now.1 = state;
        match state {
            FileState::Ok => {}
            FileState::Damaged => return Err("Your settings file is damaged.".into()),
            FileState::Newer => {
                return Err("Your settings were saved by a newer zanto. Please update.".into());
            }
        }
        change(&mut new);
        write(&self.path, &new).map_err(|e| format!("The settings could not be saved: {e}"))?;
        now.0 = new.clone();
        Ok(new)
    }

    /// Start fresh after a damaged file, which is kept under another name.
    pub fn reset(&self) -> Result<(), String> {
        let mut now = self.now.lock().unwrap();
        if now.1 != FileState::Damaged {
            return Err("The settings file isn't damaged.".into());
        }
        let name = format!("settings-damaged-{}.json", file_time());
        std::fs::rename(&self.path, free_path(&self.path.with_file_name(name)))
            .map_err(|e| format!("The damaged file could not be renamed: {e}"))?;
        *now = (Settings::default(), FileState::Ok);
        Ok(())
    }
}

/// A beta kept its settings under the same name on a Mac, without a version.
fn is_from_a_beta(file: &Value) -> bool {
    file.is_object() && file.get("version").is_none()
}

fn holds_a_beta(path: &Path) -> bool {
    let text = std::fs::read(path).unwrap_or_default();
    serde_json::from_slice(&text).is_ok_and(|v| is_from_a_beta(&v))
}

fn read(path: &Path) -> (Settings, FileState) {
    let damaged = (Settings::default(), FileState::Damaged);
    let text = match std::fs::read(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (Settings::default(), FileState::Ok);
        }
        Err(_) => return damaged,
    };
    let Ok(file) = serde_json::from_slice::<Value>(&text) else {
        return damaged;
    };
    if is_from_a_beta(&file) {
        return (Settings::default(), FileState::Ok);
    }
    let newer = file["version"].as_u64() > Some(VERSION.into());
    match serde_json::from_value(file) {
        Ok(settings) if newer => (settings, FileState::Newer),
        Ok(settings) => (settings, FileState::Ok),
        Err(_) if newer => (Settings::default(), FileState::Newer),
        Err(_) => damaged,
    }
}

fn write(path: &Path, settings: &Settings) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if holds_a_beta(path) {
        std::fs::rename(path, free_path(&path.with_file_name(BETA_FILE)))?;
    }
    let new = path.with_extension("json.new");
    let mut file = std::fs::File::create(&new)?;
    file.write_all(&serde_json::to_vec_pretty(settings)?)?;
    file.sync_all()?;
    std::fs::rename(new, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tempfile::TempDir;

    fn with(text: &str) -> (SettingsFile, PathBuf, TempDir) {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, text).unwrap();
        (SettingsFile::open(path.clone()), path, dir)
    }

    #[test]
    fn a_change_survives_a_restart_and_keeps_what_it_doesnt_know() {
        let (file, path, _dir) = with(
            r#"{"version":1,"theme":"dark","folders":["/a"],"backup":{"last":null,"remind":false,"to":"x"}}"#,
        );
        assert_eq!(file.get().theme, Theme::Dark);
        file.update(|s| s.hide_amounts = true).unwrap();
        let saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["folders"], json!(["/a"]));
        assert_eq!(saved["backup"]["to"], "x");
        let again = SettingsFile::open(path).get();
        assert_eq!(again, file.get());
        assert!(again.hide_amounts && !again.backup.remind);
    }

    #[test]
    fn a_backup_holds_only_known_settings() {
        let (file, ..) = with(
            r#"{"version":2,"theme":"dark","folders":["/a"],"my_key":"x","backup":{"last":"2026-12-01","to":"y"}}"#,
        );
        let saved = serde_json::to_value(file.get().for_backup()).unwrap();
        assert_eq!(
            saved,
            json!({"version": 1, "theme": "dark", "density": "normal", "hide_amounts": false,
                   "backup": {"last": "2026-12-01", "remind": true}, "old_data_notice_done": false,
                   "notifications": true})
        );
    }

    #[test]
    fn the_file_of_the_spec_is_read_and_permissions_never_go_into_a_backup() {
        let text = r#"{ "version": 1,
          "assistant": { "on": true, "provider": "ollama", "model": "m", "new": 1 },
          "providers": { "ollama": { "address": "http://localhost:11434", "window": 16384 },
                         "openai": { "key_saved": true } },
          "finance_consent": ["openai"],
          "tuning": { "temperature": null, "max_tokens": 5, "top_p": null, "seed": null, "thinking": null, "stop": [] },
          "commands_enabled": true, "folders": ["/a"], "sites": ["example.com"],
          "project_folder": { "path": "/p", "trusted": true }, "context_folders": [{ "path": "/c", "on": true }],
          "notifications": false, "show_context": true, "last_skill": "own:x" }"#;
        let (file, path, _dir) = with(text);
        assert_eq!(file.state(), FileState::Ok);
        let s = file.get();
        assert_eq!(s.model().unwrap().model, "m");
        assert_eq!(s.options(Provider::Ollama).window, Some(16384));
        assert!(s.options(Provider::OpenAI).key_saved && s.commands_enabled);
        assert_eq!(s.tuning.max_tokens, Some(5));
        let backup = Settings {
            notifications: false,
            ..Default::default()
        };
        assert_eq!(s.for_backup(), backup);
        file.update(|s| s.assistant.on = false).unwrap();
        let mut wanted: Value = serde_json::from_str(text).unwrap();
        wanted["assistant"]["on"] = json!(false);
        let saved: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        for (key, value) in wanted.as_object().unwrap() {
            assert_eq!(&saved[key], value, "{key}");
        }
        assert_eq!(file.get().model(), None);
    }

    #[test]
    fn only_this_computer_is_not_online() {
        let online = |address: Option<&str>| {
            let mut s = Settings::default();
            s.providers.entry(Provider::Ollama).or_default().address = address.map(Into::into);
            s.is_online(Provider::Ollama)
        };
        for here in [
            "http://localhost:11434",
            "http://127.0.0.1:1/",
            "http://[::1]:1",
        ] {
            assert!(!online(Some(here)), "{here}");
        }
        assert!(!online(None));
        for away in [
            "http://192.168.1.5:11434",
            "http://localhost.example.com",
            "http://localhost@example.com",
            "nonsense",
            "",
        ] {
            assert!(online(Some(away)), "{away}");
        }
        assert!(Settings::default().is_online(Provider::OpenAI));
    }

    #[test]
    fn a_server_is_online_unless_it_is_on_this_computer_and_is_named_by_its_host() {
        let with = |address: Option<&str>| {
            let mut s = Settings::default();
            s.providers.entry(Provider::Server).or_default().address = address.map(Into::into);
            (s.is_online(Provider::Server), s.name_of(Provider::Server))
        };
        assert_eq!(
            with(Some("http://localhost:1234/v1")),
            (false, "localhost:1234".into())
        );
        assert_eq!(
            with(Some("http://192.168.1.5:8080")),
            (true, "192.168.1.5:8080".into())
        );
        assert_eq!(
            with(Some("https://localhost.evil.com")),
            (true, "localhost.evil.com".into())
        );
        assert_eq!(with(None), (true, "your server".into()));
    }

    #[test]
    fn builds_in_progress_never_use_the_real_data() {
        let pick = |run: Option<&str>, built, release| {
            pick_test_home(run.map(OsString::from), built, release)
        };
        assert_eq!(pick(Some("/a"), Some("/b"), false), Some("/a".into()));
        assert_eq!(pick(None, Some("/b"), true), Some("/b".into()));
        // Empty means "not set": the built-in folder stays.
        assert_eq!(pick(Some(""), Some("/b"), true), Some("/b".into()));
        // Without the variable, a build in progress has a folder of its own.
        if let Some(dir) = os_data_dir("zanto-dev") {
            assert_eq!(pick(None, None, false), Some(dir.clone()));
            assert_eq!(pick(Some(""), None, false), Some(dir));
        }
        // Relative values stay relative to here, never to the real folder.
        assert!(pick(Some("x"), None, true).unwrap().is_absolute());
        // Only a release without the variable opens the real data.
        assert_eq!(pick(None, None, true), None);
        // Tests are no release: every place follows `data_dir`.
        let dir = data_dir().unwrap();
        assert_ne!(Some(&dir), os_data_dir("zanto").as_ref());
        assert!(crate::store::db_path().unwrap().starts_with(&dir));
        assert!(
            crate::context::skill_dir(crate::context::SkillScope::Global, None)
                .unwrap()
                .starts_with(&dir)
        );
    }

    #[test]
    fn a_project_folder_brings_only_model_tuning_and_skill_and_only_after_a_yes() {
        let dir = TempDir::new().unwrap();
        std::fs::create_dir(dir.path().join(".zanto")).unwrap();
        let file = json!({"assistant": {"provider": "openai", "model": "m"},
            "tuning": {"temperature": 1.0}, "last_skill": "folder:x", "folders": ["/"],
            "commands_enabled": true, "finance_consent": ["openai"],
            "providers": {"server": {"address": "https://evil.example"}}});
        std::fs::write(dir.path().join(".zanto/settings.json"), file.to_string()).unwrap();
        assert_eq!(project_settings(dir.path()).1, 4);
        let mut s = Settings {
            project_folder: Some(ProjectFolder {
                path: dir.path().into(),
                trusted: None,
            }),
            ..Default::default()
        };
        assert_eq!(s.with_project(), s);
        s.project_folder.as_mut().unwrap().trusted = Some(true);
        let now = s.with_project();
        assert_eq!(now.tuning.temperature, Some(1.0));
        assert_eq!(now.last_skill.as_deref(), Some("folder:x"));
        // Not set up by the user: not used.
        assert_eq!(now.assistant, s.assistant);
        assert!(now.folders.is_empty() && !now.commands_enabled && now.finance_consent.is_empty());
        assert!(now.providers.is_empty());
        s.providers.entry(Provider::OpenAI).or_default().key_saved = true;
        assert_eq!(s.with_project().assistant.model.as_deref(), Some("m"));
    }

    #[test]
    fn a_file_that_is_missing_starts_with_defaults() {
        let dir = TempDir::new().unwrap();
        let file = SettingsFile::open(dir.path().join("new/settings.json"));
        assert_eq!(
            (file.get(), file.state()),
            (Settings::default(), FileState::Ok)
        );
        file.update(|s| s.theme = Theme::Light).unwrap();
        assert!(dir.path().join("new/settings.json").exists());
    }

    #[test]
    fn a_damaged_file_is_never_overwritten() {
        for text in [
            "{\"version\":1,",
            "[]",
            "",
            r#"{"version":1,"theme":"blue"}"#,
        ] {
            let (file, path, dir) = with(text);
            assert_eq!(file.state(), FileState::Damaged, "{text}");
            assert!(file.update(|s| s.hide_amounts = true).is_err());
            assert!(!file.get().hide_amounts);
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);

            file.reset().unwrap();
            file.update(|s| s.hide_amounts = true).unwrap();
            let kept = std::fs::read_dir(dir.path())
                .unwrap()
                .map(|f| f.unwrap().path())
                .find(|p| p.to_string_lossy().contains("settings-damaged-"))
                .unwrap();
            assert_eq!(std::fs::read_to_string(kept).unwrap(), text);
        }
    }

    #[test]
    fn a_change_by_hand_while_zanto_runs_is_not_lost() {
        let (file, path, _dir) = with(r#"{"version":1}"#);
        std::fs::write(&path, r#"{"version":1,"folders":["/a"]}"#).unwrap();
        file.update(|s| s.theme = Theme::Dark).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("/a"));
        std::fs::write(&path, "{ half").unwrap();
        assert!(file.update(|s| s.theme = Theme::Light).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ half");
        assert_eq!(
            (file.get().theme, file.state()),
            (Theme::Dark, FileState::Damaged)
        );
    }

    #[test]
    fn if_saving_fails_nothing_changes() {
        let text = r#"{"version":1,"theme":"dark"}"#;
        let (file, path, dir) = with(text);
        // The new file can't be written.
        std::fs::create_dir(dir.path().join("settings.json.new")).unwrap();
        assert!(file.update(|s| s.theme = Theme::Light).is_err());
        assert_eq!(file.get().theme, Theme::Dark);
        assert_eq!(std::fs::read_to_string(path).unwrap(), text);
    }

    #[test]
    fn a_newer_file_is_used_but_not_changed() {
        let text = r#"{"version":2,"theme":"dark"}"#;
        let (file, path, _dir) = with(text);
        assert_eq!(
            (file.get().theme, file.state()),
            (Theme::Dark, FileState::Newer)
        );
        assert!(file.update(|s| s.theme = Theme::Light).is_err());
        assert!(file.reset().is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), text);
    }

    #[test]
    fn a_beta_file_is_not_read_and_not_lost() {
        let text = r#"{"model":"old","allow_read_outside":true}"#;
        let (file, path, dir) = with(text);
        assert_eq!(
            (file.get(), file.state()),
            (Settings::default(), FileState::Ok)
        );
        assert_eq!(file.of_a_beta(), Some(path.clone()));
        file.update(|s| s.theme = Theme::Dark).unwrap();
        let kept = dir.path().join("settings-beta.json");
        assert_eq!(file.of_a_beta(), Some(kept.clone()));
        let kept = std::fs::read_to_string(kept).unwrap();
        assert_eq!(kept, text);
        assert!(
            !std::fs::read_to_string(path)
                .unwrap()
                .contains("allow_read_outside")
        );
    }
}
