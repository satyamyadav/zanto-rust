//! The commands the window can call. `lib.rs` lists them.

pub mod backup;
pub mod base;
pub mod chats;
pub mod files;
pub mod finance;
pub mod library;
pub mod models;
pub mod settings;
pub mod skills;
mod update;

use serde::Serialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, Runtime};

/// What the window must load again.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
#[allow(dead_code)] // the first two come with their packages: 2c, 3c
pub enum Area {
    Chats,
    Library,
    Finance,
    Settings,
}

/// Tell the window that something was changed.
pub fn changed<R: Runtime>(app: &AppHandle<R>, area: Area) {
    if let Err(e) = app.emit("data_changed", json!({ "areas": [area] })) {
        eprintln!("the window was not told about a change: {e}");
    }
}
