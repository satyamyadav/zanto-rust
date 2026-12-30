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

/// 20,000 payments of 24 checked statements and 200 typed ones: typing and importing stay quick.
#[test]
fn typing_and_importing_are_fast_with_typed_payments_to_check() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    f.1.with_conn(|c| {
        c.execute_batch(&format!(
            "BEGIN;
             CREATE TEMP TABLE m AS WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < 23)
               SELECT i, date('2024-01-01', i || ' months') AS first FROM n;
             INSERT INTO fin_statements (id, workspace, account_id, file_name, file_sha256, period_start, period_end,
                                         opening_minor, closing_minor, status, created_at)
               SELECT i + 1, '/ws', {bank}, 'f' || i, 'h' || i, first, date(first, '+1 month', '-1 day'), i, i + 1,
                      'verified', 0 FROM m;
             CREATE TEMP TABLE p AS WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < 19999)
               SELECT i + 1 AS id, i % 24 + 1 AS statement, date('2024-01-01', (i % 24) || ' months', (i % 28) || ' days') AS day,
                      1000 + i * 7919 % 900000 AS amount FROM n;
             INSERT INTO fin_transactions (id, workspace, account_id, amount_minor, direction, merchant, transaction_date, source, created_at)
               SELECT id, '/ws', {bank}, amount, 'out', 'Shop ' || id % 90, day, 'import', 0 FROM p;
             INSERT INTO fin_statement_rows (statement_id, position, page, line, raw_json, row_date, description, amount_minor, direction, transaction_id)
               SELECT statement, id, 1, id, '[]', day, 'Shop ' || id % 90, amount, 'out', id FROM p;
             INSERT INTO fin_transactions (workspace, account_id, amount_minor, direction, merchant, transaction_date, created_at)
               SELECT '/ws', {bank}, amount + 1, 'out', 'Typed', day, 0 FROM p WHERE id % 100 = 0;
             COMMIT;"
        ))
    })
    .unwrap();
    let timed = |what: &str, work: &dyn Fn()| {
        let start = CpuTime::start();
        work();
        let ms = start.elapsed().as_millis();
        println!("{ms:>5} ms  {what}");
        ms
    };
    let typing = timed("type a payment", &|| {
        typed(&f, bank, "2025-06-10", "New", -12.34);
    });
    assert!(!reviews(&f).is_empty());
    let mut file = "Date,Description,Amount\n".to_string();
    for i in 0..800 {
        file += &format!("2026-01-{:02},New shop {i},-{}.00\n", i % 28 + 1, 100 + i);
    }
    let importing = timed("import 800 rows", &|| {
        import(&f.1, bank, &file, json!({}));
    });
    assert!(typing < 1000, "typing: {typing} ms");
    assert!(importing < 5000, "importing: {importing} ms");
}
