//! The start: opening the data, what to do if that fails, and the look of the app.

use super::backup::{self, Copy};
use super::{changed, Area};
use serde::Serialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use tauri::{AppHandle, Runtime, State};
use zanto_core::data::{DataError, DataStore};
use zanto_core::settings::{Density, FileState, Settings, SettingsFile, Theme};
use zanto_core::store::{file_time, free_path, OpenError};

/// The data has belonged to this workspace since the first version.
const WORKSPACE: &str = "default";

/// The data folder: the database, once it could be opened, and the settings.
pub struct Base {
    path: PathBuf,
    data: OnceLock<DataStore>,
    /// Held while opening. Holds what the last try had to say.
    message: Mutex<Option<String>>,
    pub settings: SettingsFile,
}

impl Base {
    /// Opens nothing yet.
    pub fn new(folder: &Path, database: PathBuf) -> Self {
        Base {
            path: database,
            data: OnceLock::new(),
            message: Mutex::default(),
            settings: SettingsFile::open(folder.join("settings.json")),
        }
    }

    pub fn data(&self) -> Result<&DataStore, String> {
        self.data
            .get()
            .ok_or_else(|| "Your data isn't open yet.".to_string())
    }

    /// Open the data unless it is open. A prepared restore is finished first.
    pub fn start(&self) -> StartState {
        self.open(&mut self.message.lock().unwrap())
    }

    fn open(&self, message: &mut Option<String>) -> StartState {
        let mut state = "ok";
        if self.data.get().is_none() {
            *message = backup::finish_restore(&self.path);
            match DataStore::open_at(&self.path, WORKSPACE).map_err(reason) {
                Ok(data) => {
                    let _ = self.data.set(data);
                }
                Err(e) => {
                    eprintln!("{e}");
                    let text;
                    (state, text) = plain(&e);
                    message.get_or_insert(text.into());
                }
            }
        }
        StartState {
            state,
            path: self.path.clone(),
            backups: backup::for_restore(&self.path),
            settings: self.settings.state(),
            old_data_copy: None,
            message: message.clone(),
        }
    }

    /// Start with no data. Damaged files are kept under another name.
    fn start_empty(&self) -> Result<(), String> {
        // Held to the end: a second call must not set the new data aside.
        let mut message = self.message.lock().unwrap();
        if self.open(&mut message).state != "damaged" {
            return Err("Your data isn't damaged.".into());
        }
        let name = format!("zanto-damaged-{}.db", file_time());
        let kept = free_path(&self.path.with_file_name(name));
        // The database last: if a step fails, the next start still finds it.
        for ending in ["-wal", "-shm", ""] {
            let with = |path: &Path| PathBuf::from(format!("{}{ending}", path.display()));
            match std::fs::rename(with(&self.path), with(&kept)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(format!("The damaged file could not be renamed: {e}"));
                }
                _ => {}
            }
        }
        let now = self.open(&mut message);
        match now.state {
            "ok" => Ok(()),
            _ => Err(now.message.unwrap_or_default()),
        }
    }
}

/// The state, and what to tell the user.
fn plain(e: &OpenError) -> (&'static str, &'static str) {
    match e {
        OpenError::Damaged(_) => ("damaged", "zanto can't read your data. The file is damaged."),
        OpenError::Newer => ("newer", "Your data was saved by a newer zanto. Please update."),
        OpenError::Locked(_) => (
            "locked",
            "zanto can't open your data. Another program is using it, or zanto isn't allowed to change it.",
        ),
        OpenError::NoSpace => ("no_space", "The disk is full. Make some room, then try again."),
    }
}

fn reason(e: DataError) -> OpenError {
    match e {
        DataError::Open(e) => e,
        DataError::Db(e) => e.into(),
        e => OpenError::Damaged(e.to_string()),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartState {
    state: &'static str,
    path: PathBuf,
    backups: Vec<Copy>,
    settings: FileState,
    /// Data of a beta that was set aside.
    old_data_copy: Option<PathBuf>,
    message: Option<String>,
}

#[tauri::command(async)]
pub fn start_state(base: State<'_, Base>) -> StartState {
    base.start()
}

#[tauri::command(async)]
pub fn start_empty<R: Runtime>(app: AppHandle<R>, base: State<'_, Base>) -> Result<(), String> {
    base.start_empty()?;
    changed(&app, Area::Finance);
    Ok(())
}

#[tauri::command(async)]
pub fn reset_settings<R: Runtime>(app: AppHandle<R>, base: State<'_, Base>) -> Result<(), String> {
    base.settings.reset()?;
    changed(&app, Area::Settings);
    Ok(())
}

#[tauri::command(async)]
pub fn close_old_data_notice<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
) -> Result<(), String> {
    base.settings.update(|s| s.old_data_notice_done = true)?;
    changed(&app, Area::Settings);
    Ok(())
}

fn look(s: &Settings) -> Value {
    json!({
        "theme": s.theme,
        "density": s.density,
        "hideAmounts": s.hide_amounts,
        "lastBackup": s.backup.last,
        "remindBackup": s.backup.remind,
    })
}

#[tauri::command]
pub fn get_settings(base: State<'_, Base>) -> Value {
    look(&base.settings.get())
}

/// Change only what is given.
#[tauri::command(async)]
pub fn set_look<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    theme: Option<Theme>,
    density: Option<Density>,
    hide_amounts: Option<bool>,
    remind_backup: Option<bool>,
) -> Result<Value, String> {
    let now = base.settings.update(|s| {
        s.theme = theme.unwrap_or(s.theme);
        s.density = density.unwrap_or(s.density);
        s.hide_amounts = hide_amounts.unwrap_or(s.hide_amounts);
        s.backup.remind = remind_backup.unwrap_or(s.backup.remind);
    })?;
    changed(&app, Area::Settings);
    Ok(look(&now))
}

#[tauri::command]
pub fn about<R: Runtime>(app: AppHandle<R>) -> Value {
    json!({ "version": app.package_info().version.to_string() })
}

#[tauri::command]
pub fn check_update() -> Result<Value, String> {
    super::not_yet()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base(dir: &tempfile::TempDir) -> Base {
        Base::new(dir.path(), dir.path().join("zanto.db"))
    }

    fn names(dir: &tempfile::TempDir) -> Vec<String> {
        std::fs::read_dir(dir.path())
            .unwrap()
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    #[test]
    fn a_good_start_opens_the_data_once() {
        let dir = tempfile::tempdir().unwrap();
        let base = base(&dir);
        assert!(base.data().is_err());
        assert_eq!(base.start().state, "ok");
        assert!(base.data().is_ok());
        assert_eq!(base.start().state, "ok");
        assert!(base.start_empty().is_err(), "good data is never set aside");
        assert!(!names(&dir).iter().any(|n| n.contains("damaged")));
    }

    #[test]
    fn damaged_data_is_kept_when_starting_empty() {
        let dir = tempfile::tempdir().unwrap();
        for (ending, text) in [("", "no database, only some words"), ("-wal", "the rest")] {
            std::fs::write(dir.path().join(format!("zanto.db{ending}")), text).unwrap();
        }
        let base = base(&dir);
        let start = base.start();
        assert_eq!(start.state, "damaged");
        assert!(start.message.is_some());
        assert!(base.data().is_err());

        base.start_empty().unwrap();
        assert!(base.data().is_ok());
        assert_eq!(base.start().message, None);
        let kept = names(&dir)
            .into_iter()
            .find(|n| n.starts_with("zanto-damaged-") && n.ends_with(".db"))
            .unwrap();
        let read = |n: &str| std::fs::read_to_string(dir.path().join(n)).unwrap();
        assert_eq!(read(&kept), "no database, only some words");
        assert_eq!(read(&format!("{kept}-wal")), "the rest");
    }

    #[test]
    fn trying_again_works_and_newer_data_is_not_set_aside() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("zanto.db");
        std::fs::create_dir(&file).unwrap();
        let first = base(&dir);
        assert_eq!(first.start().state, "locked");
        assert!(first.start_empty().is_err());
        std::fs::remove_dir(&file).unwrap();
        assert_eq!(first.start().state, "ok");
        let newer =
            |c: &zanto_core::rusqlite::Connection| c.pragma_update(None, "user_version", 99);
        first.data().unwrap().with_conn(newer).unwrap();
        drop(first);

        let second = base(&dir);
        assert_eq!(second.start().state, "newer");
        assert!(second.start_empty().is_err());
        assert!(file.exists());
    }
}
