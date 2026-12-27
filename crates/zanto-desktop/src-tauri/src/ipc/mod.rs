//! The commands the window can call. `lib.rs` lists them.

pub mod backup;
pub mod base;
pub mod files;
pub mod finance;
mod update;

use serde::Serialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, Runtime};

/// What the window must load again.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Area {
    Finance,
    Settings,
}

/// Tell the window that something was changed.
pub fn changed<R: Runtime>(app: &AppHandle<R>, area: Area) {
    if let Err(e) = app.emit("data_changed", json!({ "areas": [area] })) {
        eprintln!("the window was not told about a change: {e}");
    }
}

/// The answer of a command that a later package fills.
fn not_yet<T>() -> Result<T, String> {
    Err("This isn't ready yet.".into())
}
