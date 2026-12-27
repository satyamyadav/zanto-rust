use super::*;

#[test]
fn schema_created_and_seeds_default_categories() {
    let (app, ds, _dir) = app_and_store();
    // First access ensures schema + seeds.
    app.query(&ds, "profile", json!({})).unwrap();
    let cats = ds.with_conn(|c| category_names(c, "/ws")).unwrap();
    for d in super::super::schema::DEFAULT_EXPENSE_CATEGORIES {
        assert!(cats.iter().any(|n| n == d), "missing seeded category {d}");
    }
    assert!(cats.iter().any(|n| n == "income"));
}

#[test]
fn fk_rejects_orphan_transaction() {
    let (app, ds, _dir) = app_and_store();
    app.query(&ds, "profile", json!({})).unwrap(); // ensure schema
                                                   // account_id 9999 doesn't exist → FK violation.
    let err = ds.with_conn(|c| {
        c.execute(
            "INSERT INTO fin_transactions
               (workspace, account_id, amount_minor, direction, transaction_date, created_at)
             VALUES ('/ws', 9999, 1000, 'out', '2026-06-01', 0)",
            params![],
        )
    });
    assert!(err.is_err(), "orphan account_id must be rejected by FK");
}

#[test]
fn check_rejects_bad_transaction_rows() {
    let (app, ds, _dir) = app_and_store();
    save_account(&app, &ds, json!({ "name": "A" }));
    let insert = |amount: &str, direction: &str, date: &str| {
        ds.with_conn(|c| {
            c.execute_batch(&format!(
                "INSERT INTO fin_transactions
                   (workspace, account_id, amount_minor, direction, transaction_date, created_at)
                 VALUES ('/ws', (SELECT id FROM fin_accounts), {amount}, '{direction}', '{date}', 0)"
            ))
        })
    };
    assert!(insert("1000", "out", "2026-06-01").is_ok());
    assert!(insert("1000", "bogus", "2026-06-01").is_err());
    assert!(insert("0", "out", "2026-06-01").is_err());
    assert!(
        insert("10.5", "out", "2026-06-01").is_err(),
        "fractions of a cent must be rejected"
    );
    assert!(insert("1000", "out", "2026-02-30").is_err());
    assert!(insert("1000", "out", "01/06/2026").is_err());
}

const OLD_DATA: &str = "
    INSERT INTO fin_accounts (workspace, name, type, opening_balance) VALUES ('/ws', 'Old', 'cash', 12.5);
    INSERT INTO fin_transactions (workspace, account_id, amount, transaction_type, transaction_date, created_at)
        VALUES ('/ws', 1, 3.5, 'expense', '2026-06-01', 0);
    INSERT INTO fin_transfers (workspace, from_account_id, to_account_id, amount, transfer_date)
        VALUES ('/ws', 1, 1, 1, '2026-06-01');
    INSERT INTO fin_categories (workspace, name, type) VALUES ('/ws', 'c', 'expense');
    INSERT INTO fin_budgets (workspace, category_id, amount) VALUES ('/ws', 1, 1);
    INSERT INTO fin_goals (workspace, name, kind, account_id, target_amount) VALUES ('/ws', 'g', 'debt', 1, 1);
    INSERT INTO fin_category_rules (workspace, merchant_contains, category_id) VALUES ('/ws', 'm', 1);
    INSERT INTO fin_import_profiles (workspace, account_id, mapping) VALUES ('/ws', 1, '{}');
    INSERT INTO data_stores VALUES ('/ws', 'chat', 't', 0);";

fn old_database(data: &str) -> (FinanceApp, DataStore, TempDir) {
    let (app, ds, dir) = app_and_store();
    ds.with_conn(|c| {
        c.execute_batch(&format!(
            "{}{data}",
            include_str!("../testdata/schema_v1.sql")
        ))
    })
    .unwrap();
    (app, ds, dir)
}

fn copies(dir: &TempDir) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.starts_with("zanto-before-finance-v2"))
        .collect();
    names.sort();
    names
}

#[test]
fn old_tables_are_copied_once_then_replaced() {
    let (app, ds, dir) = old_database(OLD_DATA);
    std::fs::write(dir.path().join("zanto-before-finance-v2.db"), "not ours").unwrap();
    let accounts = app.query(&ds, "accounts", json!({})).unwrap();
    assert_eq!(accounts["accounts"], json!([]));
    app.action(&ds, "add_transaction", json!({ "amount": 5 }))
        .unwrap();
    let other_tables: i64 = ds
        .with_conn(|c| c.query_row("SELECT COUNT(*) FROM data_stores", [], |r| r.get(0)))
        .unwrap();
    assert_eq!(other_tables, 1, "only finance tables may be dropped");

    // An existing file is never overwritten, and the copy holds the old rows.
    assert_eq!(
        copies(&dir),
        ["zanto-before-finance-v2-2.db", "zanto-before-finance-v2.db"]
    );
    assert_eq!(
        std::fs::read(dir.path().join("zanto-before-finance-v2.db")).unwrap(),
        b"not ours"
    );
    let copy = Connection::open(dir.path().join("zanto-before-finance-v2-2.db")).unwrap();
    let old: f64 = copy
        .query_row("SELECT amount FROM fin_transactions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(old, 3.5);

    // The next start changes nothing.
    let rows = FinanceApp::default()
        .query(&ds, "list_transactions", json!({}))
        .unwrap();
    assert_eq!(rows["rows"].as_array().unwrap().len(), 1);
    assert_eq!(copies(&dir).len(), 2);
}

#[test]
fn empty_old_tables_are_replaced_without_a_copy() {
    let (app, ds, dir) = old_database("");
    app.action(&ds, "add_transaction", json!({ "amount": 5 }))
        .unwrap();
    assert!(copies(&dir).is_empty());
}

#[cfg(unix)]
#[test]
fn a_failed_copy_changes_nothing() {
    use std::os::unix::fs::symlink;
    let (app, ds, dir) = old_database(OLD_DATA);
    // A link to a missing folder looks free but can't be written.
    symlink(
        dir.path().join("missing/x.db"),
        dir.path().join("zanto-before-finance-v2.db"),
    )
    .unwrap();
    assert!(app.query(&ds, "accounts", json!({})).is_err());
    let kept: i64 = ds
        .with_conn(|c| c.query_row("SELECT COUNT(*) FROM fin_transactions", [], |r| r.get(0)))
        .unwrap();
    assert_eq!(kept, 1);
}
