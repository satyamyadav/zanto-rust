use super::*;
use zanto_core::rusqlite::types::ValueRef;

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
    ds.with_conn(|c| c.execute_batch(&format!("{}{data}", include_str!("../testdata/beta3.sql"))))
        .unwrap();
    (app, ds, dir)
}

fn copies(dir: &TempDir) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.starts_with("zanto-before-finance-v2") || n.starts_with("before-update"))
        .collect();
    names.sort();
    names
}

#[test]
fn old_tables_are_copied_once_then_replaced() {
    let (app, ds, dir) = old_database(OLD_DATA);
    let accounts = app.query(&ds, "accounts", json!({})).unwrap();
    assert_eq!(accounts["accounts"], json!([]));
    app.action(&ds, "add_transaction", json!({ "amount": 5 }))
        .unwrap();
    let other_tables: i64 = ds
        .with_conn(|c| c.query_row("SELECT COUNT(*) FROM data_stores", [], |r| r.get(0)))
        .unwrap();
    assert_eq!(other_tables, 1, "only finance tables may be dropped");

    // The copy holds the old rows.
    let names = copies(&dir);
    assert_eq!(names.len(), 1);
    let copy = Connection::open(dir.path().join(&names[0])).unwrap();
    let old: f64 = copy
        .query_row("SELECT amount FROM fin_transactions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(old, 3.5);

    // The next start changes nothing.
    let rows = FinanceApp::default()
        .query(&ds, "list_transactions", json!({}))
        .unwrap();
    assert_eq!(rows["rows"].as_array().unwrap().len(), 1);
    assert_eq!(copies(&dir).len(), 1);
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
    use std::os::unix::fs::PermissionsExt;
    for (app, ds, dir) in [old_database(OLD_DATA), version_1()] {
        let tables = "SELECT name, sql FROM sqlite_schema ORDER BY name";
        let before = rows(&ds, tables);
        let writable = |mode| {
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(mode)).unwrap()
        };
        writable(0o555);
        let refused = app.query(&ds, "accounts", json!({}));
        writable(0o755);
        assert!(refused.is_err());
        assert_eq!(rows(&ds, tables), before);
    }
}

/// A database of version 1 with a year's end of invented data (`testdata/version1.sql`).
fn version_1() -> (FinanceApp, DataStore, TempDir) {
    let (app, ds, dir) = app_and_store();
    ds.with_conn(|c| {
        c.execute_batch("PRAGMA foreign_keys = OFF")?;
        c.execute_batch(include_str!("../testdata/version1.sql"))?;
        c.execute_batch("PRAGMA foreign_keys = ON")
    })
    .unwrap();
    (app, ds, dir)
}

fn all_rows(c: &Connection, query: &str) -> String {
    let mut read = c.prepare(query).unwrap();
    let columns = read.column_count();
    let rows: Vec<String> = read
        .query_map([], |r| {
            let values: Vec<String> = (0..columns)
                .map(|i| match r.get_ref(i).unwrap() {
                    ValueRef::Null => "-".to_string(),
                    ValueRef::Integer(n) => n.to_string(),
                    v => v.as_str().unwrap().to_string(),
                })
                .collect();
            Ok(values.join("|"))
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    rows.join("\n")
}

fn rows(ds: &DataStore, query: &str) -> String {
    ds.with_conn(|c| Ok(all_rows(c, query))).unwrap()
}

#[test]
fn version_1_becomes_version_2_with_the_same_balances() {
    let (_, ds, dir) = version_1();
    open(&ds).unwrap();
    assert_eq!(rows(&ds, "SELECT version FROM fin_schema"), "2");

    // What today's code of version 1 showed for this data.
    let balances = ds.with_conn(|c| balances(c, "/ws", "2026-12-27")).unwrap();
    let balances: Vec<i64> = (1..=5).map(|id| balances[&id]).collect();
    assert_eq!(balances, [903177, -29348, 151200, 5350, 25000]);

    // From a statement; typed without a date; without payments (yesterday); 0 is no balance.
    let yesterday = rows(&ds, "SELECT date('now', 'localtime', '-1 day')");
    assert_eq!(
        rows(&ds, "SELECT anchor_minor, anchor_date, anchor_at, anchor_statement_id FROM fin_accounts ORDER BY id"),
        format!("880867|2026-09-30|-|1\n-41235|2026-10-01|-|-\n150000|2026-11-29|-|-\n-|-|-|-\n25000|{yesterday}|-|-")
    );
    // The oldest of equal rules stays, and there can't be a second one again.
    assert_eq!(
        rows(&ds, "SELECT id, merchant_contains, category_id FROM fin_category_rules WHERE merchant_contains = 'zorblat'"),
        "1|zorblat|1"
    );
    let twice = "INSERT INTO fin_category_rules (workspace, merchant_contains, category_id) VALUES ('/ws', 'zorblat', 2)";
    assert!(ds.with_conn(|c| c.execute_batch(twice)).is_err());
    // No rule changes an old category. A card payment with one stays a payment.
    assert_eq!(
        rows(&ds, "SELECT DISTINCT category_id IS NULL, category_by, merchant LIKE '%payment%' FROM fin_transactions
                   WHERE account_id != 1 ORDER BY 1, 2"),
        "0|file|1\n0|user|0\n1|-|0"
    );
    assert_eq!(
        rows(&ds, "SELECT COUNT(*) FROM fin_goals WHERE account_id = 3"),
        "2"
    );
    assert_eq!(rows(&ds, "SELECT COUNT(*) FROM fin_goals"), "3");
    assert_eq!(
        rows(
            &ds,
            "SELECT COUNT(*) FROM fin_matches WHERE status = 'suggested'"
        ),
        "2"
    );
    assert_eq!(
        rows(
            &ds,
            "SELECT COUNT(*), COUNT(transaction_id) FROM fin_statement_rows"
        ),
        "66|64"
    );
    assert_eq!(rows(&ds, "SELECT COUNT(*) FROM fin_operations"), "0");
    assert_eq!(rows(&ds, "SELECT COUNT(*) FROM fin_changes"), "0");
    assert_eq!(
        rows(
            &ds,
            "SELECT name FROM data_stores WHERE name = 'finance_widgets'"
        ),
        ""
    );
    assert_eq!(
        rows(
            &ds,
            "SELECT name FROM sqlite_schema WHERE name LIKE '%widgets%'"
        ),
        ""
    );
    assert_eq!(rows(&ds, "PRAGMA foreign_key_check"), "");

    // The copy is the database before.
    let names = copies(&dir);
    assert_eq!(names.len(), 1);
    assert!(names[0].starts_with("before-update-"), "{names:?}");
    let copy = Connection::open(dir.path().join(&names[0])).unwrap();
    assert_eq!(
        all_rows(&copy, "SELECT COUNT(*) FROM fin_transactions"),
        "70"
    );
    assert_eq!(
        all_rows(
            &copy,
            "SELECT name FROM sqlite_schema WHERE name = 'fin_schema'"
        ),
        ""
    );

    // The next start changes nothing and makes no copy.
    drop(ds);
    let ds = DataStore::open_at(&dir.path().join("test.db"), "/ws").unwrap();
    open(&ds).unwrap();
    assert_eq!(copies(&dir).len(), 1);
}

#[test]
fn the_updated_tables_are_those_of_a_new_database() {
    let tables = "SELECT m.type, m.name, p.name, p.type, p.\"notnull\", p.dflt_value
                  FROM sqlite_schema m LEFT JOIN pragma_table_info(m.name) p
                  WHERE m.name LIKE '%fin_%' ORDER BY m.name, p.cid";
    let (_, new, _dir) = app_and_store();
    open(&new).unwrap();
    for old in [version_1(), old_database(OLD_DATA), old_database("")] {
        open(&old.1).unwrap();
        assert_eq!(rows(&old.1, tables), rows(&new, tables));
    }
}

#[test]
fn a_failed_update_changes_nothing() {
    let (_, ds, dir) = version_1();
    // The last steps of the update can't work.
    ds.with_conn(|c| c.execute_batch("CREATE VIEW fin_ledger AS SELECT 1"))
        .unwrap();
    let everything = "SELECT type, name, sql FROM sqlite_schema ORDER BY name";
    let data = "SELECT id, opening_minor FROM fin_accounts UNION ALL SELECT id, category_id FROM fin_category_rules";
    let before = (rows(&ds, everything), rows(&ds, data));
    assert!(open(&ds).is_err());
    assert_eq!((rows(&ds, everything), rows(&ds, data)), before);
    assert!(copies(&dir).is_empty(), "each new try would leave one more");
    // It works as soon as the reason is gone.
    ds.with_conn(|c| c.execute_batch("DROP VIEW fin_ledger"))
        .unwrap();
    open(&ds).unwrap();
}

#[test]
fn data_of_a_newer_zanto_is_refused_unchanged() {
    let (app, ds, dir) = version_1();
    open(&ds).unwrap();
    ds.with_conn(|c| {
        c.execute_batch("UPDATE fin_schema SET version = 3; PRAGMA wal_checkpoint(TRUNCATE)")
    })
    .unwrap();
    drop(ds);
    let file = dir.path().join("test.db");
    let before = std::fs::read(&file).unwrap();
    let ds = DataStore::open_at(&file, "/ws").unwrap();
    assert!(matches!(open(&ds), Err(OpenError::Newer)));
    let error = app.query(&ds, "accounts", json!({})).unwrap_err();
    assert!(error.contains("newer zanto"), "{error}");
    drop(ds);
    assert!(std::fs::read(&file).unwrap() == before);
    assert_eq!(copies(&dir).len(), 1, "only the one of the update before");
}
