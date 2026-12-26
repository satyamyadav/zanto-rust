//! Statement files. They are read here, after the permission check: the finance app
//! never opens a file, and rows never come from the client.

use super::DesktopState;
use crate::apps::finance::{import_statement, preview_statement, StatementFile};
use serde_json::{json, Value};
use tauri::State;
use zanto_core::permissions::Op;
use zanto_core::tools::docs::parse_table::MAX_BYTES;

/// The password is used once and never stored or logged.
async fn read_file(state: &DesktopState, path: &str, password: Option<String>) -> Result<StatementFile, String> {
    let resolved = state.permissions.check(path, Op::Read).await.map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        let failed = |e: std::io::Error| format!("the file could not be opened: {e}");
        if std::fs::metadata(&resolved).map_err(failed)?.len() > MAX_BYTES {
            return Err("the file is larger than 50 MB".to_string());
        }
        let bytes = std::fs::read(&resolved).map_err(failed)?;
        let name = resolved.file_name().unwrap_or_default().to_string_lossy();
        Ok(StatementFile::read(&name, &bytes, password.as_deref()))
    })
    .await
    .map_err(|e| format!("reading the file failed: {e}"))?
}

/// Read a statement and check it, without storing anything.
#[tauri::command]
pub async fn finance_read_statement(
    state: State<'_, DesktopState>,
    path: String,
    account_id: i64,
    choices: Value,
    password: Option<String>,
) -> Result<Value, String> {
    let file = read_file(&state, &path, password).await?;
    preview_statement(&state.data, &file, &json!({ "account_id": account_id, "choices": choices }))
}

/// Read a statement again and store it, with its rows, in one transaction.
#[tauri::command]
pub async fn finance_import_statement(
    state: State<'_, DesktopState>,
    path: String,
    account_id: i64,
    choices: Value,
    password: Option<String>,
) -> Result<Value, String> {
    let file = read_file(&state, &path, password).await?;
    import_statement(&state.data, &file, &json!({ "account_id": account_id, "choices": choices }))
}
