//! Finance commands. Statement files are read here, and only if the user picked them:
//! the finance code never opens a file, and rows never come from the window.

use super::base::Base;
use super::files::Picked;
use super::{changed, Area};
use crate::apps::finance::{self, FinanceApp, Known, StatementFile};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;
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

/// Longer than reading and checking any real statement takes. The window must not wait for a hostile file.
const READING_LIMIT: Duration = Duration::from_secs(60);

/// `work` on its own thread, for at most `limit`. A thread can't be stopped from outside: it
/// ends at the limits of the reader itself.
fn within<T: Send + 'static>(
    limit: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let (done, answer) = mpsc::channel();
    std::thread::spawn(move || done.send(work()));
    answer.recv_timeout(limit).map_err(|e| match e {
        mpsc::RecvTimeoutError::Timeout => "Reading this file takes too long. Ask your bank's website for another format, such as CSV.",
        mpsc::RecvTimeoutError::Disconnected => "This file could not be read.",
    }.to_string())
}

/// The password is used once and never stored or logged.
pub(crate) async fn read_file(
    picked: &Picked,
    path: PathBuf,
    password: Option<String>,
    known: Known,
) -> Result<StatementFile, String> {
    picked.check(&path)?;
    tauri::async_runtime::spawn_blocking(move || {
        let failed = |_| "The file could not be opened.".to_string();
        if std::fs::metadata(&path).map_err(failed)?.len() > MAX_BYTES {
            return Err("This file is larger than 50 MB.".to_string());
        }
        let bytes = std::fs::read(&path).map_err(failed)?;
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let bytes = std::sync::Arc::new(bytes);
        let (the_bytes, secret) = (bytes.clone(), password.clone());
        let (file, known) = within(READING_LIMIT, move || {
            let file = StatementFile::read(&name, &the_bytes, secret.as_deref(), &known);
            (file, known)
        })?;
        // Outside of the limit: a scan takes seconds a page, and the user can cancel it.
        Ok(match file.needs_scan() {
            true => file.scanned(crate::scan::scan(&bytes, password.as_deref()), &known),
            false => file,
        })
    })
    .await
    .map_err(|_| "This file could not be read.".to_string())?
}

/// Stop reading scanned files, at the next page.
#[tauri::command]
pub fn cancel_scan() {
    crate::scan::cancel();
}

/// Read a statement and check it, without storing anything.
#[tauri::command]
pub async fn preview_statement(
    base: State<'_, Base>,
    picked: State<'_, Picked>,
    path: PathBuf,
    account_id: Option<i64>,
    choices: Value,
    password: Option<String>,
    balances: Option<Value>,
) -> Result<Value, String> {
    let args = json!({ "accountId": account_id, "choices": choices, "balances": balances });
    let known = finance::known(base.data()?, &args)?;
    let file = read_file(&picked, path, password, known).await?;
    finance::preview_statement(base.data()?, &file, &args)
}

/// Read a statement again and store it, with its rows, in one transaction.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // one for each argument of `ipc.ts`
pub async fn import_statement<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    picked: State<'_, Picked>,
    path: PathBuf,
    account_id: Option<i64>,
    choices: Value,
    password: Option<String>,
    balances: Option<Value>,
) -> Result<Value, String> {
    let args = json!({ "accountId": account_id, "choices": choices, "balances": balances });
    let known = finance::known(base.data()?, &args)?;
    let file = read_file(&picked, path, password, known).await?;
    let answer = finance::import_statement(base.data()?, &file, &args, "user")?;
    // Nothing is stored while a question is open.
    if answer["imported"].is_object() {
        changed(&app, Area::Finance);
    }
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
    use super::super::files::Purpose;
    use super::*;

    #[tokio::test]
    async fn a_file_over_50_mb_is_not_even_opened() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.csv");
        let file = std::fs::File::create(&path).unwrap();
        let picked = Picked::default();
        picked.add(vec![path.clone()], Purpose::Statement).unwrap();
        file.set_len(MAX_BYTES).unwrap();
        assert!(read_file(&picked, path.clone(), None, Known::default())
            .await
            .is_ok());
        file.set_len(MAX_BYTES + 1).unwrap();
        let refused = read_file(&picked, path, None, Known::default()).await.err();
        assert_eq!(refused.unwrap(), "This file is larger than 50 MB.");
    }

    #[test]
    fn the_window_never_waits_longer_than_the_limit() {
        let slow = || std::thread::sleep(Duration::from_secs(5));
        let refused = within(Duration::from_millis(20), slow).unwrap_err();
        assert!(refused.starts_with("Reading this file takes too long."));
        assert_eq!(within(READING_LIMIT, || 7), Ok(7));
    }

    #[tokio::test]
    async fn only_a_picked_file_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let [mine, other] = ["mine.csv", "other.csv"].map(|name| {
            let path = dir.path().join(name);
            std::fs::write(&path, "Date,Description,Amount\n2026-11-13,Tea,-5.00\n").unwrap();
            path
        });
        let picked = Picked::default();
        assert!(read_file(&picked, mine.clone(), None, Known::default())
            .await
            .is_err());
        picked.add(vec![mine.clone()], Purpose::Statement).unwrap();
        assert!(read_file(&picked, mine.clone(), None, Known::default())
            .await
            .is_ok());
        // Not its neighbour, and not by a detour.
        assert!(read_file(&picked, other, None, Known::default())
            .await
            .is_err());
        let detour = dir.path().join("../").join(dir.path().file_name().unwrap());
        assert!(
            read_file(&picked, detour.join("other.csv"), None, Known::default())
                .await
                .is_err()
        );
    }
}
