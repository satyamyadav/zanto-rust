//! Old versions of files that the assistant changed: `changed-files` in the data folder.

use crate::store::{file_time, free_path};
use serde::{Deserialize, Serialize};
use std::io::{Error, Result};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FOLDER: &str = "changed-files";
const LIST: &str = "list.json";
const KEPT: usize = 50;

/// `FileCopy` in `ui/ipc.ts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangedFile {
    pub path: PathBuf,
    pub copy: PathBuf,
    /// `2026-12-27 14:05`, local time.
    pub time: String,
}

/// Newest first.
pub fn list(data_folder: &Path) -> Vec<ChangedFile> {
    let text = std::fs::read(data_folder.join(FOLDER).join(LIST)).unwrap_or_default();
    let mut all: Vec<ChangedFile> = serde_json::from_slice(&text).unwrap_or_default();
    all.retain(|c| c.copy.exists());
    all
}

/// Keep `path` as it is now. If this fails, it must not be changed.
// shortcut: two programs that change files at the same moment can lose a line of the list, not
// a copy; lock the folder if the command line is ever handed out.
pub(super) fn keep(data_folder: &Path, path: &Path) -> Result<()> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let folder = data_folder.join(FOLDER);
    std::fs::create_dir_all(&folder)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    // The end, with the kind of file: a name has at most 255 bytes.
    let from = (name.len().saturating_sub(200)..).find(|i| name.is_char_boundary(*i));
    let name = format!("{}-{}", file_time(), &name[from.unwrap_or(0)..]);
    let copy = free_path(&folder.join(name));
    std::fs::copy(path, &copy)?;
    let mut all = list(data_folder);
    all.insert(
        0,
        ChangedFile {
            path: path.into(),
            copy,
            time: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
        },
    );
    for old in all.split_off(KEPT.min(all.len())) {
        // Only what is really here, whatever the list says.
        if old.copy.parent() == Some(&folder) {
            let _ = std::fs::remove_file(old.copy);
        }
    }
    let new = folder.join("list.json.new");
    std::fs::write(&new, serde_json::to_vec_pretty(&all).map_err(Error::other)?)?;
    std::fs::rename(new, folder.join(LIST))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_50_versions_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(format!("{}.txt", "ä".repeat(120)));
        for n in 0..KEPT + 3 {
            std::fs::write(&file, n.to_string()).unwrap();
            keep(dir.path(), &file).unwrap();
        }
        let all = list(dir.path());
        assert_eq!(all.len(), KEPT);
        let text = |c: &ChangedFile| std::fs::read_to_string(&c.copy).unwrap();
        assert_eq!(text(&all[0]), "52");
        assert_eq!(text(&all[KEPT - 1]), "3");
        assert!(all.iter().all(|c| c.path == file));
        let files = std::fs::read_dir(dir.path().join(FOLDER)).unwrap().count();
        assert_eq!(files, KEPT + 1, "and the list");
        assert!(keep(dir.path(), &dir.path().join("gone")).is_err());
    }
}
