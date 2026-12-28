//! Files the user picked in the system dialog or dropped on the window. zanto opens
//! no other file, whatever path the window sends.

use super::base::Base;
use super::not_ready;
use crate::apps::finance::assistant::is_statement;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{Runtime, State, Url, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use zanto_core::tools::changed::{self, ChangedFile};

const MOST_FILES: usize = 20;

/// Remembered until zanto closes.
#[derive(Default)]
pub struct Picked {
    files: Mutex<HashSet<PathBuf>>,
    /// Those of them that were chosen for the assistant. It may read one only after
    /// `send_message` has allowed it for its chat.
    attached: Mutex<HashSet<PathBuf>>,
    /// Reported by the window's own drop event, not yet asked for.
    dropped: Mutex<HashSet<PathBuf>>,
}

impl Picked {
    pub fn drop_event(&self, paths: &[PathBuf]) {
        self.dropped.lock().unwrap().extend(paths.iter().cloned());
    }

    fn accept(&self, paths: Vec<PathBuf>, purpose: Purpose) -> Result<Vec<PickedFile>, String> {
        let is_dropped = {
            let dropped = self.dropped.lock().unwrap();
            paths.iter().all(|p| dropped.contains(p))
        };
        if !is_dropped {
            return Err(NOT_PICKED.into());
        }
        self.add(paths, purpose)
    }

    /// All of them or none.
    pub fn add(&self, paths: Vec<PathBuf>, purpose: Purpose) -> Result<Vec<PickedFile>, String> {
        if paths.len() > MOST_FILES {
            return Err(format!("Choose at most {MOST_FILES} files at once."));
        }
        let files = paths
            .iter()
            .map(|p| describe(p, purpose))
            .collect::<Result<_, _>>()?;
        if purpose == Purpose::Attach {
            self.attached.lock().unwrap().extend(paths.iter().cloned());
        }
        self.files.lock().unwrap().extend(paths);
        Ok(files)
    }

    /// For `send_message`: only such a file may be allowed for a chat.
    pub fn check_attached(&self, path: &Path) -> Result<(), String> {
        if self.attached.lock().unwrap().contains(path) {
            return Ok(());
        }
        Err(NOT_PICKED.into())
    }

    pub fn check(&self, path: &Path) -> Result<(), String> {
        if self.files.lock().unwrap().contains(path) {
            return Ok(());
        }
        Err(NOT_PICKED.into())
    }
}

const NOT_PICKED: &str = "choose this file again: zanto only opens files you picked";

/// What the files are for.
#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Purpose {
    Statement,
    /// For the assistant.
    Attach,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PickedFile {
    path: PathBuf,
    name: String,
    size: u64,
    is_image: bool,
    /// Looks like a bank statement. Only found out for `Purpose::Attach`.
    statement: bool,
}

fn describe(path: &Path, purpose: Purpose) -> Result<PickedFile, String> {
    let about =
        std::fs::metadata(path).map_err(|e| format!("the file could not be opened: {e}"))?;
    if !about.is_file() {
        return Err("Drop files, not folders".into());
    }
    let kind = path.extension().unwrap_or_default().to_ascii_lowercase();
    let is_image = ["png", "jpg", "jpeg", "webp", "gif", "heic"]
        .iter()
        .any(|k| kind == *k);
    Ok(PickedFile {
        path: path.into(),
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into(),
        size: about.len(),
        is_image,
        statement: purpose == Purpose::Attach && !is_image && is_statement(path),
    })
}

/// Let the user choose files. Empty if they cancel.
#[tauri::command]
pub async fn pick_files<R: Runtime>(
    window: WebviewWindow<R>,
    picked: State<'_, Picked>,
    purpose: Purpose,
) -> Result<Vec<PickedFile>, String> {
    let paths = window
        .dialog()
        .file()
        .set_parent(&window)
        .blocking_pick_files()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| p.into_path().ok())
        .collect();
    picked.add(paths, purpose)
}

#[tauri::command(async)]
pub fn accept_dropped(
    picked: State<'_, Picked>,
    paths: Vec<PathBuf>,
    purpose: Purpose,
) -> Result<Vec<PickedFile>, String> {
    picked.accept(paths, purpose)
}

fn web_address(url: &str) -> Result<Url, String> {
    Url::parse(url)
        .ok()
        .filter(|u| ["http", "https", "mailto"].contains(&u.scheme()))
        .ok_or_else(|| "zanto only opens web and mail addresses.".into())
}

/// Open an address in the user's browser or mail program.
#[tauri::command(async)]
pub fn open_url(url: String) -> Result<(), String> {
    tauri_plugin_opener::open_url(web_address(&url)?, None::<&str>)
        .map_err(|e| format!("The address could not be opened: {e}"))
}

/// Show a file in its folder. It isn't opened.
#[tauri::command(async)]
pub fn show_in_finder(path: PathBuf) -> Result<(), String> {
    tauri_plugin_opener::reveal_item_in_dir(path)
        .map_err(|e| format!("The file could not be shown: {e}"))
}

// ── For the chat: 3a and 3c (spec 01, section 6.3) ───────────────────────────

/// Open a document in its program; other kinds of files are shown in Finder.
/// For "@" in the ask box.
#[tauri::command]
pub async fn list_files(base: State<'_, Base>, typed: String) -> Result<Vec<String>, String> {
    let found = super::chats::guard(&base).find_files(&typed);
    Ok(found
        .into_iter()
        .filter_map(|p| p.into_os_string().into_string().ok())
        .collect())
}

#[tauri::command]
pub async fn open_path(path: PathBuf) -> Result<(), String> {
    not_ready(path)
}

/// Those of `paths` that are full paths of existing files or folders.
#[tauri::command]
pub async fn which_exist(mut paths: Vec<String>) -> Result<Vec<String>, String> {
    paths.retain(|p| Path::new(p).is_absolute() && Path::new(p).exists());
    Ok(paths)
}

/// `Picture`. Refused for a chat or an item with finance data.
#[tauri::command]
pub async fn load_remote_image(
    url: String,
    chat_id: Option<String>,
    library_id: Option<i64>,
) -> Result<serde_json::Value, String> {
    not_ready((url, chat_id, library_id))
}

/// `FileCopy[]`, newest first: old versions of files that the assistant changed.
#[tauri::command(async)]
pub fn list_changed_files(base: State<'_, Base>) -> Vec<ChangedFile> {
    changed::list(base.settings.folder())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_dropped_files_are_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let [mine, other] = ["mine.csv", "other.csv"].map(|n| dir.path().join(n));
        std::fs::write(&mine, "1234").unwrap();
        std::fs::write(
            &other,
            "Date,Description,Amount\n2026-11-13,Tea,-5.00\n2026-11-14,Rent,-900.00\n",
        )
        .unwrap();
        let picked = Picked::default();
        assert!(picked
            .accept(vec![mine.clone()], Purpose::Statement)
            .is_err());
        picked.drop_event(&[mine.clone(), dir.path().into()]);
        assert!(picked.check(&mine).is_err(), "a drop alone opens nothing");
        assert!(picked
            .accept(vec![mine.clone(), other.clone()], Purpose::Statement)
            .is_err());
        let folder = picked.accept(vec![mine.clone(), dir.path().into()], Purpose::Statement);
        assert_eq!(folder, Err("Drop files, not folders".into()));
        assert!(picked.check(&mine).is_err(), "all or none");

        let files = picked
            .accept(vec![mine.clone()], Purpose::Statement)
            .unwrap();
        assert_eq!((files[0].name.as_str(), files[0].size), ("mine.csv", 4));
        assert!(picked.check(&mine).is_ok());
        assert!(picked.check(&other).is_err());
        assert!(
            picked.check_attached(&mine).is_err(),
            "not for the assistant"
        );

        let picture = dir.path().join("a.PNG");
        std::fs::write(&picture, "1").unwrap();
        let files = picked.add(vec![other.clone(), picture], Purpose::Attach);
        let found = files
            .unwrap()
            .into_iter()
            .map(|f| (f.is_image, f.statement));
        assert_eq!(found.collect::<Vec<_>>(), [(false, true), (true, false)]);
        assert!(picked.check_attached(&other).is_ok() && picked.check_attached(&mine).is_err());
        assert!(picked
            .add(vec![mine; MOST_FILES + 1], Purpose::Attach)
            .is_err());
    }

    #[test]
    fn only_web_and_mail_addresses_open() {
        for good in [
            "https://example.com/a?b=1",
            "http://example.com",
            "mailto:a@example.com",
        ] {
            assert!(web_address(good).is_ok(), "{good}");
        }
        for bad in [
            "file:///etc/hosts",
            "javascript:alert(1)",
            "ssh://x",
            "/etc/hosts",
            "",
            " ",
        ] {
            assert!(web_address(bad).is_err(), "{bad}");
        }
    }
}
