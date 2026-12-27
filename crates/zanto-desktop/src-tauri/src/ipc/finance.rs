//! Finance commands. Statement files are read here, and only if the user picked them:
//! the finance code never opens a file, and rows never come from the window.

use super::base::Base;
use super::files::Picked;
use super::{changed, Area};
use crate::apps::finance::{self, FinanceApp, StatementFile};
use serde_json::{json, Value};
use std::path::PathBuf;
use tauri::{AppHandle, Runtime, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use zanto_core::tools::docs::parse_table::MAX_BYTES;

#[tauri::command]
pub fn finance_query(
    base: State<'_, Base>,
    finance: State<'_, FinanceApp>,
    name: String,
    args: Value,
) -> Result<Value, String> {
    finance.query(base.data()?, &name, args)
}

#[tauri::command]
pub fn finance_action<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    finance: State<'_, FinanceApp>,
    name: String,
    args: Value,
) -> Result<Value, String> {
    let answer = finance.action(base.data()?, &name, args)?;
    changed(&app, Area::Finance);
    Ok(answer)
}

/// The password is used once and never stored or logged.
async fn read_file(
    picked: &Picked,
    path: PathBuf,
    password: Option<String>,
) -> Result<StatementFile, String> {
    picked.check(&path)?;
    tauri::async_runtime::spawn_blocking(move || {
        let failed = |e: std::io::Error| format!("the file could not be opened: {e}");
        if std::fs::metadata(&path).map_err(failed)?.len() > MAX_BYTES {
            return Err("the file is larger than 50 MB".to_string());
        }
        let bytes = std::fs::read(&path).map_err(failed)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        Ok(StatementFile::read(&name, &bytes, password.as_deref()))
    })
    .await
    .map_err(|e| format!("reading the file failed: {e}"))?
}

/// Read a statement and check it, without storing anything.
#[tauri::command]
pub async fn preview_statement(
    base: State<'_, Base>,
    picked: State<'_, Picked>,
    path: PathBuf,
    account_id: i64,
    choices: Value,
    password: Option<String>,
) -> Result<Value, String> {
    let file = read_file(&picked, path, password).await?;
    finance::preview_statement(
        base.data()?,
        &file,
        &json!({ "account_id": account_id, "choices": choices }),
    )
}

/// Read a statement again and store it, with its rows, in one transaction.
#[tauri::command]
pub async fn import_statement<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    picked: State<'_, Picked>,
    path: PathBuf,
    account_id: i64,
    choices: Value,
    password: Option<String>,
) -> Result<Value, String> {
    let file = read_file(&picked, path, password).await?;
    let answer = finance::import_statement(
        base.data()?,
        &file,
        &json!({ "account_id": account_id, "choices": choices }),
        "user",
    )?;
    changed(&app, Area::Finance);
    Ok(answer)
}

/// Save the payments of `filter` as a CSV file. Null if the user closed the dialog.
#[tauri::command]
pub async fn finance_export<R: Runtime>(
    window: WebviewWindow<R>,
    base: State<'_, Base>,
    filter: Value,
) -> Result<Option<Value>, String> {
    let (name, csv) = finance::export(base.data()?, &filter)?;
    let dialog = window.dialog().file().set_parent(&window);
    let Some(chosen) = dialog
        .set_file_name(name)
        .add_filter("CSV", &["csv"])
        .blocking_save_file()
    else {
        return Ok(None);
    };
    let path = chosen.into_path().map_err(|e| e.to_string())?;
    std::fs::write(&path, csv).map_err(|e| format!("The file could not be saved: {e}"))?;
    Ok(Some(json!({ "path": path })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_a_picked_file_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let [mine, other] = ["mine.csv", "other.csv"].map(|name| {
            let path = dir.path().join(name);
            std::fs::write(&path, "Date,Description,Amount\n2026-11-13,Tea,-5.00\n").unwrap();
            path
        });
        let picked = Picked::default();
        assert!(read_file(&picked, mine.clone(), None).await.is_err());
        picked.add(vec![mine.clone()]).unwrap();
        assert!(read_file(&picked, mine.clone(), None).await.is_ok());
        // Not its neighbour, and not by a detour.
        assert!(read_file(&picked, other, None).await.is_err());
        let detour = dir.path().join("../").join(dir.path().file_name().unwrap());
        assert!(read_file(&picked, detour.join("other.csv"), None)
            .await
            .is_err());
    }
}
