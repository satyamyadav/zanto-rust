//! Statement files. They are read here, after the permission check: the finance app
//! never opens a file, and rows never come from the client.

use super::DesktopState;
use crate::apps::finance::{import_statement, preview_statement, StatementFile};
use serde_json::{json, Value};
use tauri::State;
use zanto_core::permissions::{Op, PermissionGuard};
use zanto_core::tools::docs::parse_table::MAX_BYTES;

/// The password is used once and never stored or logged.
async fn read_file(
    permissions: &PermissionGuard,
    path: &str,
    password: Option<String>,
) -> Result<StatementFile, String> {
    let resolved = permissions
        .check(path, Op::Read)
        .await
        .map_err(|e| e.to_string())?;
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
    let file = read_file(&state.permissions, &path, password).await?;
    preview_statement(
        &state.data,
        &file,
        &json!({ "account_id": account_id, "choices": choices }),
    )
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
    let file = read_file(&state.permissions, &path, password).await?;
    import_statement(
        &state.data,
        &file,
        &json!({ "account_id": account_id, "choices": choices }),
        "user",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use zanto_core::config::Settings;
    use zanto_core::permissions::{ApprovalResponse, Approver};

    struct Deny;
    #[async_trait::async_trait]
    impl Approver for Deny {
        async fn confirm(&self, _: &str, _: &str, _: &str) -> ApprovalResponse {
            ApprovalResponse::Deny
        }
    }

    #[tokio::test]
    async fn a_statement_is_read_only_after_the_permission_check() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.csv");
        std::fs::write(&path, "Date,Description,Amount\n2026-11-13,Tea,-5.00\n").unwrap();
        for allow_read_outside in [true, false] {
            let settings = Settings {
                allow_read_outside,
                allowed_paths: vec![],
                ..Settings::default()
            };
            let guard = PermissionGuard::new(&settings, Deny);
            let file = read_file(&guard, path.to_str().unwrap(), None).await;
            assert_eq!(file.is_ok(), allow_read_outside);
        }
    }
}
