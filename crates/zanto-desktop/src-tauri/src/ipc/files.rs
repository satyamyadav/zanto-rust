//! Files the user picked in the system dialog or dropped on the window. zanto opens
//! no other file, whatever path the window sends.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

/// Remembered until zanto closes.
#[derive(Default)]
pub struct Picked(Mutex<HashSet<PathBuf>>);

impl Picked {
    pub fn add(&self, paths: &[PathBuf]) {
        self.0.lock().unwrap().extend(paths.iter().cloned());
    }

    pub fn check(&self, path: &Path) -> Result<(), String> {
        if self.0.lock().unwrap().contains(path) {
            return Ok(());
        }
        Err("choose this file again: zanto only opens files you picked".to_string())
    }
}

/// Let the user choose files. Empty if they cancel.
#[tauri::command]
pub async fn pick_files(
    window: WebviewWindow,
    picked: State<'_, Picked>,
) -> Result<Vec<PathBuf>, String> {
    let paths: Vec<PathBuf> = window
        .dialog()
        .file()
        .set_parent(&window)
        .blocking_pick_files()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| p.into_path().ok())
        .collect();
    picked.add(&paths);
    Ok(paths)
}
