//! Copies of the data: the ones zanto makes itself, backup and restore.

use super::not_yet;
use serde::Serialize;
use serde_json::Value;
use std::path::Path;
use std::time::UNIX_EPOCH;
use zanto_core::session::format_ts_display;

/// Names of the copies zanto makes next to the database.
const COPIES: [&str; 4] = [
    "before-update-",
    "before-restore-",
    "zanto-before-finance-v2",
    "zanto-damaged-",
];

#[derive(Serialize)]
pub struct Copy {
    name: String,
    date: String,
    bytes: u64,
}

/// The copies zanto made itself, newest first.
pub fn copies(database: &Path) -> Vec<Copy> {
    let files = database.parent().and_then(|dir| dir.read_dir().ok());
    let mut found: Vec<_> = files
        .into_iter()
        .flatten()
        .filter_map(|file| {
            let file = file.ok()?;
            let name = file.file_name().into_string().ok()?;
            if !name.ends_with(".db") || !COPIES.iter().any(|c| name.starts_with(c)) {
                return None;
            }
            let about = file.metadata().ok().filter(|m| m.is_file())?;
            let time = about.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
            Some((time, name, about.len()))
        })
        .collect();
    found.sort();
    let copy = |(time, name, bytes): (std::time::Duration, String, u64)| Copy {
        name,
        date: format_ts_display(time.as_secs()),
        bytes,
    };
    found.into_iter().rev().map(copy).collect()
}

/// The copies to offer when the data can't be opened: not the damaged ones.
pub fn for_restore(database: &Path) -> Vec<Copy> {
    let mut found = copies(database);
    found.retain(|c| !c.name.starts_with("zanto-damaged-"));
    found
}

/// Called before the database is opened: put a prepared restore in its place.
/// Answers what the user must know if that failed.
pub fn finish_restore(_database: &Path) -> Option<String> {
    None
}

#[tauri::command]
pub fn make_backup() -> Result<Value, String> {
    not_yet()
}

#[tauri::command]
pub fn inspect_backup() -> Result<Value, String> {
    not_yet()
}

#[tauri::command]
pub fn restore_backup() -> Result<Value, String> {
    not_yet()
}

#[tauri::command]
pub fn list_copies() -> Result<Value, String> {
    not_yet()
}

#[tauri::command]
pub fn delete_copy() -> Result<Value, String> {
    not_yet()
}

#[tauri::command]
pub fn delete_everything() -> Result<Value, String> {
    not_yet()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_copies_zanto_made_are_listed() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str| std::fs::write(dir.path().join(name), "1234").unwrap();
        write("before-update-2026-12-27-140500.db");
        write("zanto-before-finance-v2-2.db");
        write("zanto-damaged-2026-12-27-140500.db-wal");
        write("zanto-damaged-2026-12-27-140500.db");
        write("before-update.part");
        write("zanto.db");
        write("before-lunch.db");
        let mut found: Vec<_> = copies(&dir.path().join("zanto.db"))
            .into_iter()
            .map(|c| (c.name, c.bytes))
            .collect();
        found.sort();
        assert_eq!(
            found,
            [
                ("before-update-2026-12-27-140500.db".to_string(), 4),
                ("zanto-before-finance-v2-2.db".to_string(), 4),
                ("zanto-damaged-2026-12-27-140500.db".to_string(), 4)
            ]
        );
        assert_eq!(for_restore(&dir.path().join("zanto.db")).len(), 2);
    }
}
