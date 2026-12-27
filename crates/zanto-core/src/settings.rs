//! `settings.json` in the data folder, read once and kept in memory. The file is
//! replaced as a whole or not at all, and one that can't be read is never overwritten.

use crate::store::{file_time, free_path};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    version: u32,
    pub theme: Theme,
    pub density: Density,
    pub hide_amounts: bool,
    pub backup: Backup,
    pub old_data_notice_done: bool,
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
            other: Map::new(),
        }
    }
}

impl Settings {
    /// Only what this version knows. The rest may belong to one Mac (folders, permissions)
    /// or hold something secret, so it neither goes into a backup nor comes out of one.
    pub fn for_backup(self) -> Settings {
        Settings {
            version: VERSION,
            other: Map::new(),
            backup: Backup {
                other: Map::new(),
                ..self.backup
            },
            ..self
        }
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
                   "backup": {"last": "2026-12-01", "remind": true}, "old_data_notice_done": false})
        );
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
