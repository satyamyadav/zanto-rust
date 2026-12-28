//! Files the user picked in the system dialog or dropped on the window. zanto opens
//! no other file, whatever path the window sends.

use super::not_ready;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{Runtime, State, Url, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

const MOST_FILES: usize = 20;

/// Remembered until zanto closes.
#[derive(Default)]
pub struct Picked {
    files: Mutex<HashSet<PathBuf>>,
    /// Reported by the window's own drop event, not yet asked for.
    dropped: Mutex<HashSet<PathBuf>>,
}

impl Picked {
    pub fn drop_event(&self, paths: &[PathBuf]) {
        self.dropped.lock().unwrap().extend(paths.iter().cloned());
    }

    fn accept(&self, paths: Vec<PathBuf>) -> Result<Vec<PickedFile>, String> {
        let dropped = self.dropped.lock().unwrap();
        if !paths.iter().all(|p| dropped.contains(p)) {
            return Err(NOT_PICKED.into());
        }
        self.add(paths)
    }

    /// All of them or none.
    pub fn add(&self, paths: Vec<PathBuf>) -> Result<Vec<PickedFile>, String> {
        if paths.len() > MOST_FILES {
            return Err(format!("Choose at most {MOST_FILES} files at once."));
        }
        let files = paths
            .iter()
            .map(|p| describe(p))
            .collect::<Result<_, _>>()?;
        self.files.lock().unwrap().extend(paths);
        Ok(files)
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
#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Purpose {
    Statement,
    /// For the assistant: 2b (spec 01, section 3.3).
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

fn describe(path: &Path) -> Result<PickedFile, String> {
    let about =
        std::fs::metadata(path).map_err(|e| format!("the file could not be opened: {e}"))?;
    if !about.is_file() {
        return Err("Drop files, not folders".into());
    }
    Ok(PickedFile {
        path: path.into(),
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into(),
        size: about.len(),
        is_image: false,
        statement: false,
    })
}

/// Let the user choose files. Empty if they cancel.
#[tauri::command]
pub async fn pick_files<R: Runtime>(
    window: WebviewWindow<R>,
    picked: State<'_, Picked>,
    purpose: Purpose,
) -> Result<Vec<PickedFile>, String> {
    if purpose == Purpose::Attach {
        return not_ready(());
    }
    let paths = window
        .dialog()
        .file()
        .set_parent(&window)
        .blocking_pick_files()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| p.into_path().ok())
        .collect();
    picked.add(paths)
}

#[tauri::command(async)]
pub fn accept_dropped(
    picked: State<'_, Picked>,
    paths: Vec<PathBuf>,
    purpose: Purpose,
) -> Result<Vec<PickedFile>, String> {
    if purpose == Purpose::Attach {
        return not_ready(());
    }
    picked.accept(paths)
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

// ── For the chat: 2b (spec 01, sections 3.1, 6.3) ────────────────────────────

/// Open a document in its program; other kinds of files are shown in Finder.
#[tauri::command]
pub async fn open_path(path: PathBuf) -> Result<(), String> {
    not_ready(path)
}

/// Those of `paths` that are full paths of existing files or folders.
#[tauri::command]
pub async fn which_exist(paths: Vec<String>) -> Result<Vec<String>, String> {
    not_ready(paths)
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

/// `Copy[]`: old versions of files that the assistant changed.
#[tauri::command]
pub async fn list_changed_files() -> Result<serde_json::Value, String> {
    not_ready(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_dropped_files_are_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let [mine, other] = ["mine.csv", "other.csv"].map(|n| dir.path().join(n));
        std::fs::write(&mine, "1234").unwrap();
        std::fs::write(&other, "1234").unwrap();
        let picked = Picked::default();
        assert!(picked.accept(vec![mine.clone()]).is_err());
        picked.drop_event(&[mine.clone(), dir.path().into()]);
        assert!(picked.check(&mine).is_err(), "a drop alone opens nothing");
        assert!(picked.accept(vec![mine.clone(), other.clone()]).is_err());
        let folder = picked.accept(vec![mine.clone(), dir.path().into()]);
        assert_eq!(folder, Err("Drop files, not folders".into()));
        assert!(picked.check(&mine).is_err(), "all or none");

        let files = picked.accept(vec![mine.clone()]).unwrap();
        assert_eq!((files[0].name.as_str(), files[0].size), ("mine.csv", 4));
        assert!(picked.check(&mine).is_ok());
        assert!(picked.check(&other).is_err());
        assert!(picked.add(vec![mine; MOST_FILES + 1]).is_err());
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
