//! Skills: 3b fills this (spec 04, section 7). An id is `own:<name>` or `folder:<name>`.

use super::not_ready;
use serde_json::Value;

/// `Skill[]`
#[tauri::command]
pub async fn list_skills() -> Result<Value, String> {
    not_ready(())
}

/// `SkillText`
#[tauri::command]
pub async fn read_skill(id: String) -> Result<Value, String> {
    not_ready(id)
}

/// `id`: null for a new one. `version`: of the text that was edited; if the file has another
/// one by now, nothing is written and `changedOutside` is true.
#[tauri::command]
pub async fn write_skill(
    id: Option<String>,
    name: String,
    text: String,
    version: Option<String>,
) -> Result<Value, String> {
    not_ready((id, name, text, version))
}

#[tauri::command]
pub async fn delete_skill(id: String) -> Result<(), String> {
    not_ready(id)
}

#[tauri::command]
pub async fn restore_skill(id: String) -> Result<(), String> {
    not_ready(id)
}
