//! Saved items and pictures: 3c fills this (spec 05).

use super::not_ready;
use serde_json::Value;
use zanto_core::chat::BlockOrigin;

/// `{items: LibraryItem[], total}`
#[tauri::command]
pub async fn list_library(
    search: Option<String>,
    kind: Option<String>,
    offset: usize,
    limit: usize,
) -> Result<Value, String> {
    not_ready((search, kind, offset, limit))
}

/// `LibraryItem & {content}`
#[tauri::command]
pub async fn read_library(id: i64) -> Result<Value, String> {
    not_ready(id)
}

/// `LibraryItem`. "app" as `origin` counts only for a card that is in that chat.
#[tauri::command]
pub async fn save_library(
    title: String,
    kind: String,
    content: Value,
    chat_id: Option<String>,
    origin: BlockOrigin,
    as_of: Option<String>,
) -> Result<Value, String> {
    not_ready((title, kind, content, chat_id, origin, as_of))
}

#[tauri::command]
pub async fn rename_library(id: i64, title: String) -> Result<(), String> {
    not_ready((id, title))
}

#[tauri::command]
pub async fn delete_library(id: i64) -> Result<(), String> {
    not_ready(id)
}

#[tauri::command]
pub async fn restore_library(id: i64) -> Result<(), String> {
    not_ready(id)
}

/// `{path}`, or null if the user closed the dialog.
#[tauri::command]
pub async fn export_library(id: i64) -> Result<Value, String> {
    not_ready(id)
}

/// `Picture`: a stored one, or a picked file.
#[tauri::command]
pub async fn read_picture(file_id: Option<i64>, path: Option<String>) -> Result<Value, String> {
    not_ready((file_id, path))
}

/// `{fileId}`. `data`: base64.
#[tauri::command]
pub async fn save_picture(mime: String, data: String) -> Result<Value, String> {
    not_ready((mime, data))
}
