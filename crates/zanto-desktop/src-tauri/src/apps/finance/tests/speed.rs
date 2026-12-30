use super::*;
use crate::apps::finance::cpu_time::CpuTime;

/// With 20,000 payments every query takes less than a second of processor time, also in a debug
/// build.
/// `cargo test --release -- --nocapture speed` prints the times.
#[test]
fn every_query_is_fast_with_20000_payments() {
    let f = app_and_store();
    let folder = tempfile::tempdir().unwrap();
    let script = format!(
        "{}/../../../scripts/make-testdata.py",
        env!("CARGO_MANIFEST_DIR")
    );
    let made = std::process::Command::new("python3")
        .arg(script)
        .arg("--large")
        .arg(folder.path())
        .output()
        .unwrap();
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let ledger: Value =
        serde_json::from_slice(&std::fs::read(folder.path().join("ledger.json")).unwrap()).unwrap();
    let accounts: HashMap<&str, i64> = ledger["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| {
            let new = json!({ "name": a["name"], "type": a["type"], "currency": a["currency"] });
            (a["id"].as_str().unwrap(), save_account(&f.0, &f.1, new))
        })
        .collect();
    let payments = ledger["payments"].as_array().unwrap();
    assert_eq!(payments.len(), 20_000);
    f.1.with_conn(|c| {
        c.execute_batch("BEGIN")?;
        for p in payments {
            let cents = p["cents"].as_i64().unwrap();
            let transfer = p["transfer"].as_str().map(|t| {
                t.bytes().fold(0i64, |n, b| n * 31 % 1_000_000_007 + b as i64)
            });
            if let Some(id) = transfer {
                c.execute("INSERT OR IGNORE INTO fin_transfers (id, workspace, transfer_date) VALUES (?1, '/ws', ?2)", params![id, p["date"].as_str()])?;
            }
            // A quarter has no category, so that `rules` has many shops to list.
            c.execute(
                "INSERT INTO fin_transactions (workspace, account_id, category_id, category_by, amount_minor, direction, merchant, transaction_date, created_at, transfer_id)
                 VALUES ('/ws', ?1, CASE WHEN ?2 % 4 THEN 1 + ?2 % 12 END, CASE WHEN ?2 % 4 THEN 'file' END, ?2, ?3, ?4, ?5, 0, ?6)",
                params![accounts[p["account"].as_str().unwrap()], cents.abs(), if cents < 0 { "out" } else { "in" }, p["description"].as_str(), p["date"].as_str(), transfer],
            )?;
        }
        c.execute_batch("COMMIT")
    }).unwrap();
    act(
        &f,
        "save_money_settings",
        json!({ "currency": "USD", "monthlyIncome": 5000 }),
    );
    act(
        &f,
        "save_budget",
        json!({ "category": "Fun", "currency": "USD", "limit": 100 }),
    );
    for contains in ["pos", "diner"] {
        act(
            &f,
            "save_rule",
            json!({ "contains": contains, "category": "Fun", "alsoOlder": false }),
        );
    }
    let mut slow = Vec::new();
    for (query, args) in [
        ("accounts", json!({})),
        ("accounts", json!({ "on": "2024-01-31" })),
        ("budgets", json!({ "month": "2026-11" })),
        ("categories", json!({})),
        ("changes", json!({})),
        ("goals", json!({})),
        ("money_settings", json!({})),
        ("overview", json!({ "month": "2026-11" })),
        ("reviews", json!({})),
        ("rules", json!({})),
        ("statements", json!({})),
        ("subscriptions", json!({})),
        (
            "transactions",
            json!({ "filter": {}, "offset": 0, "limit": 200 }),
        ),
        (
            "transactions",
            json!({ "filter": { "text": "diner" }, "offset": 5000, "limit": 200 }),
        ),
        (
            "transactions",
            json!({ "filter": { "counts": "spending", "categories": [null] }, "offset": 0, "limit": 200 }),
        ),
    ] {
        let start = CpuTime::start();
        ask(&f, query, args.clone());
        let ms = start.elapsed().as_millis();
        println!("{ms:>5} ms  {query} {args}");
        if ms >= 1000 {
            slow.push(format!("{query} {args}: {ms} ms"));
        }
    }
    let start = CpuTime::start();
    export(&f.1, &json!({})).unwrap();
    println!("{:>5} ms  export", start.elapsed().as_millis());
    assert_eq!(slow, Vec::<String>::new());
}
