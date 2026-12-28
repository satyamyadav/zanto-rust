//! The start: opening the data, what to do if that fails, and the look of the app.

use super::backup::{self, Copy};
use super::{changed, update, Area};
use crate::apps::finance;
use serde::Serialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::{AppHandle, Runtime, State};
use zanto_core::data::{DataError, DataStore, Query};
use zanto_core::keys;
use zanto_core::models::Provider;
use zanto_core::settings::{Density, FileState, Settings, SettingsFile, Theme};
use zanto_core::store::{take_turn, OpenError, Store, StoreError};

/// The data has belonged to this workspace since the first version.
const WORKSPACE: &str = "default";

/// The data folder: the database, once it could be opened, and the settings.
pub struct Base {
    pub(super) folder: PathBuf,
    /// The database. The copies are next to it.
    pub(super) path: PathBuf,
    data: OnceLock<DataStore>,
    /// Held while opening. Holds what the last try had to say.
    message: Mutex<Option<String>>,
    /// The saved chats, in the same database.
    chats: OnceLock<Store>,
    pub settings: Arc<SettingsFile>,
    /// The id of the backup the user chose. Held while copies are made: one at a time.
    pub(super) chosen: Mutex<Option<String>>,
}

impl Base {
    /// Opens nothing yet.
    pub fn new(folder: &Path, database: PathBuf) -> Self {
        Base {
            folder: folder.into(),
            path: database,
            data: OnceLock::new(),
            message: Mutex::default(),
            chats: OnceLock::new(),
            settings: Arc::new(SettingsFile::open(folder.join("settings.json"))),
            chosen: Mutex::default(),
        }
    }

    pub fn data(&self) -> Result<&DataStore, String> {
        self.data
            .get()
            .ok_or_else(|| "Your data isn't open yet.".to_string())
    }

    #[allow(dead_code)] // for `ipc/chats.rs`: 2c
    pub fn chats(&self) -> Result<&Store, String> {
        self.chats
            .get()
            .ok_or_else(|| "Your data isn't open yet.".to_string())
    }

    /// Open the data unless it is open. A prepared delete or restore is finished first.
    pub fn start(&self) -> StartState {
        self.open(&mut self.message.lock().unwrap())
    }

    fn open(&self, message: &mut Option<String>) -> StartState {
        let mut state = "ok";
        if self.data.get().is_none() {
            if let Err(text) = backup::finish_delete(self) {
                (state, *message) = ("locked", Some(text));
            } else {
                *message = backup::finish_restore(self);
                match self.open_data() {
                    Ok((data, chats)) => {
                        let _ = self.data.set(data);
                        let _ = self.chats.set(chats);
                    }
                    Err(e) => {
                        eprintln!("{e}");
                        let text;
                        (state, text) = plain(&e);
                        message.get_or_insert(text.into());
                    }
                }
            }
        }
        StartState {
            state,
            path: self.path.clone(),
            // Only the trouble screen offers them, and each is read as a whole.
            backups: match state {
                "ok" => Vec::new(),
                _ => backup::for_restore(&self.path),
            },
            settings: self.settings.state(),
            old_data_copy: self.old_data_copy(),
            message: message.clone(),
        }
    }

    fn open_data(&self) -> Result<(DataStore, Store), OpenError> {
        let data = DataStore::open_at(&self.path, WORKSPACE).map_err(reason)?;
        let chats = Store::open_at(&self.path).map_err(|e| match e {
            StoreError::Open(e) => e,
            e => OpenError::Damaged(e.to_string()),
        })?;
        // Also sets the data of beta.3 aside, before the window asks for `old_data_copy`.
        // One start at a time: it may update the tables.
        let _turn = take_turn(&self.path)?;
        finance::open(&data)?;
        Ok((data, chats))
    }

    /// Data or settings of a beta that this version can't use, until the user has seen the notice.
    fn old_data_copy(&self) -> Option<PathBuf> {
        let data = self.data.get()?;
        if self.settings.get().old_data_notice_done {
            return None;
        }
        // beta.0 to 2 kept finance as JSON. All copies have it, the first one is the closest.
        let one = Query {
            limit: Some(1),
            ..Default::default()
        };
        let mut old = OLD_STORES.iter();
        let has_records = old.any(|s| data.query(s, &one).is_ok_and(|rows| !rows.is_empty()));
        let copies = backup::copies(&self.path);
        copies
            .iter()
            .find(|c| c.name.starts_with(backup::OLD_FINANCE))
            .or_else(|| {
                let mut updates = copies.iter().rev().filter(|_| has_records);
                updates.find(|c| c.name.starts_with("before-update-"))
            })
            .map(|copy| self.path.with_file_name(&copy.name))
            .or_else(|| self.settings.of_a_beta())
    }

    /// Start with no data. Damaged files are kept under another name.
    fn start_empty(&self) -> Result<(), String> {
        // Held to the end: a second call must not set the new data aside.
        let mut message = self.message.lock().unwrap();
        if self.open(&mut message).state != "damaged" {
            return Err("Your data isn't damaged.".into());
        }
        backup::set_aside(&self.path)
            .map_err(|e| format!("The damaged file could not be renamed: {e}"))?;
        let now = self.open(&mut message);
        match now.state {
            "ok" => Ok(()),
            _ => Err(now.message.unwrap_or_default()),
        }
    }
}

const OLD_STORES: [&str; 4] = [
    "transactions",
    "finance_accounts",
    "finance_budgets",
    "finance_goals",
];

/// The state, and what to tell the user.
pub fn plain(e: &OpenError) -> (&'static str, &'static str) {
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
    pub state: &'static str,
    path: PathBuf,
    backups: Vec<Copy>,
    settings: FileState,
    /// Data of a beta that was set aside.
    pub old_data_copy: Option<PathBuf>,
    pub message: Option<String>,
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

/// `Settings` in `ipc.ts`. Never a key.
pub fn for_window(s: &Settings) -> Value {
    let providers = Provider::ALL.map(|p| {
        let o = s.options(p);
        let host = o.address.as_deref().and_then(zanto_core::address::host);
        let all = json!({"address": o.address, "window": o.window, "keySaved": o.key_saved,
                         "online": s.is_online(p), "host": host});
        (p.id().to_string(), all)
    });
    let from_environment = |p: &Provider| keys::from_environment(*p).is_some();
    json!({
        "assistant": s.assistant,
        "providers": Value::Object(providers.into_iter().collect()),
        "envKeys": Provider::ALL.into_iter().filter(from_environment).collect::<Vec<_>>(),
        "financeConsent": s.finance_consent,
        "tuning": s.tuning,
        "commandsEnabled": s.commands_enabled,
        "folders": s.folders,
        "sites": s.sites,
        "projectFolder": s.project_folder,
        "contextFolders": s.context_folders,
        "notifications": s.notifications,
        "showContext": s.show_context,
        "lastSkill": s.last_skill,
        "theme": s.theme,
        "density": s.density,
        "hideAmounts": s.hide_amounts,
        "lastBackup": s.backup.last,
        "remindBackup": s.backup.remind,
    })
}

#[tauri::command]
pub fn get_settings(base: State<'_, Base>) -> Value {
    for_window(&base.settings.get())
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
    Ok(for_window(&now))
}

#[tauri::command]
pub fn about<R: Runtime>(app: AppHandle<R>) -> Value {
    json!({ "version": app.package_info().version.to_string() })
}

/// Only when the user asks for it.
#[tauri::command]
pub async fn check_update<R: Runtime>(app: AppHandle<R>) -> Result<Value, String> {
    let home = app.config().bundle.homepage.as_deref();
    let newer = update::newer(home.unwrap_or_default(), &app.package_info().version).await?;
    Ok(json!({ "newer": newer }))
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

    /// Start on what a beta left, close the notice, and start again.
    fn notice(dir: &tempfile::TempDir) -> Option<String> {
        let first = base(dir);
        let shown = first.start().old_data_copy;
        assert!(shown.as_ref().is_none_or(|copy| copy.exists()));
        let again = first.start().old_data_copy;
        assert_eq!(again, shown);
        let close = |s: &mut Settings| s.old_data_notice_done = true;
        first.settings.update(close).unwrap();
        assert_eq!(first.start().old_data_copy, None);
        drop(first);
        assert_eq!(base(dir).start().old_data_copy, None);
        Some(shown?.file_name()?.to_str()?.to_string())
    }

    #[test]
    fn data_of_a_beta_is_named_once_at_the_first_start() {
        let nothing = tempfile::tempdir().unwrap();
        assert_eq!(notice(&nothing), None);

        // beta.3: tables that finance sets aside.
        let dir = tempfile::tempdir().unwrap();
        let conn = zanto_core::rusqlite::Connection::open(dir.path().join("zanto.db")).unwrap();
        conn.execute_batch(include_str!("../apps/finance/testdata/beta3.sql"))
            .unwrap();
        conn.execute_batch(
            "CREATE TABLE sessions (id TEXT PRIMARY KEY, title TEXT NOT NULL DEFAULT '',
               workspace TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
             INSERT INTO fin_accounts (workspace, name, type) VALUES ('default', 'Old', 'cash');",
        )
        .unwrap();
        drop(conn);
        assert!(notice(&dir).unwrap().starts_with(backup::OLD_FINANCE));

        // beta.0 to 2: records in JSON, and version 5.
        let dir = tempfile::tempdir().unwrap();
        let store = DataStore::open_at(&dir.path().join("zanto.db"), WORKSPACE).unwrap();
        store.create_store("transactions").unwrap();
        store
            .with_conn(|c| {
                for new in [
                    "provider",
                    "model",
                    "skill",
                    "saw_finance",
                    "saw_outside",
                    "summary_upto",
                    "deleted_at",
                    "made_by",
                ] {
                    c.execute_batch(&format!("ALTER TABLE sessions DROP COLUMN {new}"))?;
                }
                c.execute_batch("PRAGMA user_version = 5; PRAGMA application_id = 0")
            })
            .unwrap();
        drop(store);
        // An empty table is nothing old. This start also makes a copy.
        assert_eq!(notice(&dir), None);
        std::fs::remove_file(dir.path().join("settings.json")).unwrap();
        let store = DataStore::open_at(&dir.path().join("zanto.db"), WORKSPACE).unwrap();
        store.insert("transactions", &json!({"amount": 5})).unwrap();
        drop(store);
        assert!(notice(&dir).unwrap().starts_with("before-update-"));

        // Only settings.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("settings.json"), r#"{"model": "old"}"#).unwrap();
        assert_eq!(notice(&dir).unwrap(), "settings.json");
        assert!(dir.path().join("settings-beta.json").exists());
    }
}
