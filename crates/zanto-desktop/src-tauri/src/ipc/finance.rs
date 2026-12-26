//! Statement files. They are read here, after the permission check: the finance app
//! never opens a file, and rows never come from the client.

use super::DesktopState;
use crate::apps::finance::{account_named, import_statement, preview_statement, StatementFile};
use serde_json::{json, Value};
use std::future::Future;
use tauri::State;
use zanto_core::data::DataStore;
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

/// Import a statement for the AI, after the user's yes. The AI gets counts and codes, never
/// text or rows from the file.
pub(crate) async fn import_from_chat<F, A>(
    permissions: &PermissionGuard,
    data: &DataStore,
    args: &Value,
    ask: F,
) -> Result<Value, String>
where
    F: FnOnce(String) -> A + Send,
    A: Future<Output = bool> + Send,
{
    let path = args["path"].as_str().ok_or("`path` is required")?;
    let account = args["account"].as_str().ok_or("`account` is required")?;
    let args = json!({ "account_id": account_named(data, account)? });
    let file = read_file(permissions, path, None).await?;
    let next = "Open the import view; the user can finish it there.";
    let refused = |r: &Value| {
        r.get("problem")
            .map(|p| json!({ "status": "not_imported", "reason": p["code"], "next": next }))
    };

    let preview = preview_statement(data, &file, &args)?;
    if let Some(r) = refused(&preview) {
        return Ok(r);
    }
    if preview["status"].is_null() {
        return Ok(json!({ "status": "needs_answers", "asks": preview["asks"], "next": next }));
    }
    let text = |k: &str| preview[k].as_str().unwrap_or_default().to_string();
    let check = match preview["status"].as_str() {
        Some("verified") => "The balance adds up.",
        Some("held") => "The balance doesn't add up, so it will wait for your review.",
        _ => "There is no balance to check.",
    };
    let question = format!(
        "Import {} into {}? {} transactions, {} to {}. {check}",
        text("file"),
        text("account"),
        preview["row_count"],
        text("start"),
        text("end")
    );
    if !ask(question).await {
        return Err("the user said no; nothing was imported".to_string());
    }
    let done = import_statement(data, &file, &args, "ai")?;
    if let Some(r) = refused(&done) {
        return Ok(r);
    }
    let keys = [
        "status",
        "currency",
        "row_count",
        "start",
        "end",
        "money_in",
        "money_out",
        "already_there",
        "to_review",
        "asks_opening",
    ];
    Ok(keys
        .iter()
        .map(|k| (k.to_string(), done[*k].clone()))
        .collect::<serde_json::Map<_, _>>()
        .into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::finance::FinanceApp;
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
    async fn an_import_by_the_ai_equals_one_in_the_app_and_tells_it_no_text() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            path.to_string_lossy().into_owned()
        };
        let good = write("good.csv", "Opening balance,100.00\nDate,Description,Debit,Credit,Balance\n2026-11-13,Secret shop,10.00,,90.00\n2026-11-30,Pay,,50.00,140.00\n");
        let unclear = write(
            "unclear.csv",
            "Date,Description,Amount\n01/02/2026,Secret shop,-5.00\n",
        );
        let bad = write(
            "bad.csv",
            "Date,Description,Amount\n2026-02-01,Secret shop,abc\n",
        );

        let settings = Settings {
            allow_read_outside: true,
            ..Settings::default()
        };
        let allowed = PermissionGuard::new(&settings, Deny);
        let denied = PermissionGuard::new(
            &Settings {
                allow_read_outside: false,
                allowed_paths: vec![],
                ..Settings::default()
            },
            Deny,
        );
        let app = FinanceApp::new();
        let mut ledgers = Vec::new();
        for by_ai in [true, false] {
            let data = DataStore::open_at(&dir.path().join(format!("{by_ai}.db")), "/ws").unwrap();
            app_account(&app, &data);
            if by_ai {
                let args = |path: &str| json!({ "path": path, "account": "bank" });
                assert!(import_from_chat(&denied, &data, &args(&good), |_| async {
                    panic!("asked")
                })
                .await
                .is_err());
                assert!(
                    import_from_chat(&allowed, &data, &args(&good), |_| async { false })
                        .await
                        .is_err()
                );
                for (path, status) in [(&unclear, "needs_answers"), (&bad, "not_imported")] {
                    let r = import_from_chat(&allowed, &data, &args(path), |_| async {
                        panic!("asked")
                    })
                    .await
                    .unwrap();
                    assert_eq!(r["status"], json!(status));
                    assert!(!r.to_string().contains("Secret"), "{r}");
                }
                assert_eq!(
                    app.query(&data, "statements", json!({})).unwrap()["statements"],
                    json!([])
                );

                let good_args = args(&good);
                let r = import_from_chat(&allowed, &data, &good_args, |q| async move {
                    assert_eq!(q, "Import good.csv into Bank? 2 transactions, 2026-11-13 to 2026-11-30. The balance adds up.");
                    true
                });
                let r = r.await.unwrap();
                assert_eq!(
                    (&r["status"], &r["row_count"]),
                    (&json!("verified"), &json!(2))
                );
                assert!(!r.to_string().contains("Secret"), "{r}");
                let unknown = json!({ "path": good, "account": "x" });
                assert!(
                    import_from_chat(&allowed, &data, &unknown, |_| async { true })
                        .await
                        .unwrap_err()
                        .contains("Bank")
                );
            } else {
                let file = read_file(&allowed, &good, None).await.unwrap();
                import_statement(&data, &file, &json!({ "account_id": 1 }), "user").unwrap();
            }
            ledgers.push(app.query(&data, "list_transactions", json!({})).unwrap());
        }
        assert_eq!(ledgers[0], ledgers[1]);
    }

    fn app_account(app: &std::sync::Arc<dyn crate::app::App>, data: &DataStore) {
        // One app instance serves both databases here, so make sure each has its tables.
        app.action(data, "save_account", json!({ "name": "Bank" }))
            .unwrap();
    }
}
