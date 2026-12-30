use super::super::undo::recorded;
use super::*;
use zanto_core::rusqlite::types::ValueRef;

#[test]
fn a_new_installation_starts_with_categories_and_no_account() {
    let f = app_and_store();
    let list = ask(&f, "categories", json!({}))["categories"].clone();
    assert_eq!(list.as_array().unwrap().len(), 16);
    assert_eq!(find(&list, "name", "Salary")["type"], "income");
    assert_eq!(find(&list, "name", "Cash")["type"], "expense");
    assert_eq!(ask(&f, "accounts", json!({}))["accounts"], json!([]));
}

#[test]
fn fk_rejects_orphan_transaction() {
    let (_app, ds, _dir) = app_and_store();
    open(&ds).unwrap(); // ensure schema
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
    save_account(&app, &ds, json!({ "name": "New" }));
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
    let list = FinanceApp::default()
        .query(&ds, "accounts", json!({}))
        .unwrap();
    assert_eq!(list["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(copies(&dir).len(), 1);
}

#[test]
fn empty_old_tables_are_replaced_without_a_copy() {
    let (app, ds, dir) = old_database("");
    save_account(&app, &ds, json!({ "name": "New" }));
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
fn version_1_becomes_the_newest_one_with_the_same_balances() {
    let (_, ds, dir) = version_1();
    open(&ds).unwrap();
    assert_eq!(rows(&ds, "SELECT version FROM fin_schema"), "5");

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
    for old in [
        version_2(),
        version_1(),
        old_database(OLD_DATA),
        old_database(""),
    ] {
        open(&old.1).unwrap();
        assert_eq!(rows(&old.1, tables), rows(&new, tables));
    }
}

/// A database of version 2: the newest one without what versions 3 and 4 added.
fn version_2() -> (FinanceApp, DataStore, TempDir) {
    let (_, ds, dir) = version_1();
    open(&ds).unwrap();
    drop(ds);
    let file = dir.path().join("test.db");
    // Without the triggers of the app, which know the new columns.
    Connection::open(&file)
        .unwrap()
        .execute_batch(
            "ALTER TABLE fin_statements DROP COLUMN notes_json;
             ALTER TABLE fin_statements DROP COLUMN is_doubtful;
             ALTER TABLE fin_statements DROP COLUMN is_scan;
             ALTER TABLE fin_statements DROP COLUMN opening_ok;
             ALTER TABLE fin_statements DROP COLUMN closing_ok;
             ALTER TABLE fin_statement_rows DROP COLUMN doubt;
             ALTER TABLE fin_statement_rows DROP COLUMN confirmed;
             ALTER TABLE fin_statement_rows DROP COLUMN place;
             DROP TABLE fin_scan_pages;
             DROP TABLE fin_balances;
             UPDATE fin_schema SET version = 2;
             INSERT INTO fin_operations (id, workspace, label, made_by, created_at) VALUES (1, '/ws', 'Imported savings-november.csv', 'user', 0);
             INSERT INTO fin_changes (operation_id, table_name, row_id, after_json)
                SELECT 1, 'fin_statements', id, json_object('id', id, 'workspace', workspace, 'account_id', account_id,
                    'file_name', file_name, 'file_sha256', file_sha256, 'period_start', period_start, 'period_end', period_end,
                    'opening_minor', opening_minor, 'closing_minor', closing_minor, 'status', status, 'created_at', created_at, 'checked_at', checked_at)
                FROM fin_statements WHERE id = 4;",
        )
        .unwrap();
    for name in copies(&dir) {
        std::fs::remove_file(dir.path().join(name)).unwrap();
    }
    let ds = DataStore::open_at(&file, "/ws").unwrap();
    (FinanceApp::default(), ds, dir)
}

#[test]
fn a_held_statement_of_version_2_is_in_doubt_and_its_import_can_be_undone() {
    let f = version_2();
    let payments = "SELECT * FROM fin_transactions ORDER BY id";
    let before = rows(&f.1, payments);
    let statement = ask(&f, "statement", json!({ "id": 4 }));
    assert!(statement["notes"][0]
        .as_str()
        .unwrap()
        .contains("older zanto"));
    assert_eq!(rows(&f.1, "SELECT version FROM fin_schema"), "5");
    assert_eq!(rows(&f.1, payments), before);
    assert_eq!(copies(&f.2).len(), 1);
    let doubtful = "SELECT id, is_doubtful, status FROM fin_statements ORDER BY id";
    assert_eq!(
        rows(&f.1, doubtful),
        "1|0|verified\n2|0|verified\n3|0|unverified\n4|1|held"
    );
    act(&f, "undo", json!({ "ids": [1] }));
    assert_eq!(rows(&f.1, "SELECT COUNT(*) FROM fin_statements"), "3");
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
        c.execute_batch("UPDATE fin_schema SET version = 6; PRAGMA wal_checkpoint(TRUNCATE)")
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

/// Income and spending per account and month: `(account, month, income, spent)`.
type Totals = Vec<(i64, String, i64, i64)>;

#[test]
fn an_update_keeps_the_totals_of_each_month() {
    let (_, ds, _dir) = version_1();
    // Cashback on a card. "Friend paid back" with the category dining is there already.
    let cashback = "INSERT INTO fin_transactions (workspace, account_id, category_id, amount_minor, direction, merchant, transaction_date, created_at)
                    VALUES ('/ws', 2, 8, 500, 'in', 'Cashback', '2026-12-10', 0)";
    ds.with_conn(|c| c.execute_batch(cashback)).unwrap();
    let read = |c: &Connection, query: &str| -> rusqlite::Result<Totals> {
        c.prepare(query)?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect()
    };
    // The rules of version 1: all money in is income, on a card a refund or a payment.
    let before = "SELECT t.account_id, substr(t.transaction_date, 1, 7),
                         SUM(CASE WHEN t.direction = 'in' AND a.type != 'credit' THEN t.amount_minor ELSE 0 END),
                         SUM(CASE WHEN t.direction = 'out' THEN t.amount_minor WHEN a.type = 'credit' THEN -t.amount_minor ELSE 0 END)
                  FROM fin_transactions t JOIN fin_accounts a ON a.id = t.account_id
                  WHERE t.transfer_id IS NULL AND NOT (a.type = 'credit' AND t.direction = 'in' AND t.merchant LIKE '%payment%')
                  GROUP BY 1, 2 ORDER BY 1, 2";
    let mut want = ds.with_conn(|c| read(c, before)).unwrap();
    open(&ds).unwrap();
    let counted = Filter {
        counts: Some("both".into()),
        ..Default::default()
    };
    let after = ds.with_conn(|c| {
        let found = Found::new(c, "/ws", &counted).map_err(|e| e.0).unwrap();
        let columns = "account_id, substr(date, 1, 7), SUM(CASE kind WHEN 'income' THEN amount ELSE 0 END),
                       SUM(CASE WHEN kind = 'income' THEN 0 WHEN direction = 'out' THEN amount ELSE -amount END)";
        found.read(c, columns, "GROUP BY 1, 2 ORDER BY 1, 2", |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
    });
    // The two exceptions: the friend's money is a refund now, and the cashback is income.
    for (account, income, spent) in [(4, -2000, -2000), (2, 500, 500)] {
        let row = want
            .iter_mut()
            .find(|t| t.0 == account && t.1 == "2026-12")
            .unwrap();
        row.2 += income;
        row.3 += spent;
    }
    assert_eq!(after.unwrap(), want);
    assert!(want.len() >= 6, "{want:?}");
}

#[test]
fn an_update_keeps_the_main_currency_that_was_shown() {
    let profile = "SELECT currency, monthly_income_minor FROM fin_profile";
    for (change, want) in [
        ("SELECT 1", "USD|335000"),
        ("UPDATE fin_profile SET currency = 'GBP'", "USD|-"),
        ("UPDATE fin_profile SET currency = 'EUR'", "EUR|335000"),
        ("UPDATE fin_profile SET monthly_income_minor = 0", "USD|-"),
    ] {
        let (_, ds, _dir) = version_1();
        ds.with_conn(|c| c.execute_batch(change)).unwrap();
        open(&ds).unwrap();
        assert_eq!(rows(&ds, profile), want, "{change}");
    }
}

#[test]
fn a_held_statement_gives_no_balance_in_the_update() {
    let (_, ds, _dir) = version_1();
    ds.with_conn(|c| c.execute_batch("UPDATE fin_statements SET status = 'held' WHERE id = 1"))
        .unwrap();
    open(&ds).unwrap();
    let anchor = "SELECT anchor_minor, anchor_statement_id FROM fin_accounts WHERE id = 1";
    assert_eq!(rows(&ds, anchor), "880867|-");
}

/// A database of version 4: the newest one without the typed balances. `data` is added.
fn version_4(data: &str) -> (FinanceApp, DataStore, TempDir) {
    let (app, ds, dir) = app_and_store();
    save_account(
        &app,
        &ds,
        json!({ "name": "Everyday", "balance": { "amount": 100, "date": "2026-06-01" } }),
    );
    drop(ds);
    let file = dir.path().join("test.db");
    // Without the triggers of the app, which know the new table.
    Connection::open(&file)
        .unwrap()
        .execute_batch(&format!(
            "DROP TABLE fin_balances; UPDATE fin_schema SET version = 4; {data}"
        ))
        .unwrap();
    let ds = DataStore::open_at(&file, "/ws").unwrap();
    (app, ds, dir)
}

/// Old builds could make these: 2 has no payments, 3 has one, 4 has a statement, 5 has nothing.
const OLD_INVESTMENTS: &str = "
    INSERT INTO fin_accounts (id, workspace, name, type, currency, anchor_minor, anchor_date, anchor_at)
        VALUES (2, '/ws', 'Plain', 'investment', 'INR', 20000000, '2026-05-01', 7),
               (3, '/ws', 'Paid', 'investment', 'USD', 5000, '2026-05-01', NULL),
               (4, '/ws', 'Filed', 'investment', 'USD', NULL, NULL, NULL),
               (5, '/ws', 'Empty', 'investment', 'USD', NULL, NULL, NULL);
    INSERT INTO fin_transactions (workspace, account_id, amount_minor, direction, transaction_date, created_at)
        VALUES ('/ws', 3, 700, 'in', '2026-06-01', 0);
    INSERT INTO fin_statements (workspace, account_id, file_name, file_sha256, period_start, period_end, status, created_at)
        VALUES ('/ws', 4, 'made-up.csv', 'x', '2026-05-01', '2026-05-31', 'unverified', 0);
    INSERT INTO fin_goals (workspace, name, kind, account_id, currency, target_minor)
        VALUES ('/ws', 'House', 'savings', 2, 'INR', 90000000);";

fn shown(f: &(FinanceApp, DataStore, TempDir)) -> (Vec<Value>, Value) {
    let all = ask(f, "accounts", json!({}));
    let accounts = all["accounts"].as_array().unwrap().iter();
    let list = accounts
        .map(|a| json!([a["name"], a["type"], a["balance"], a["balanceDate"]]))
        .collect();
    (list, all["totals"].clone())
}

#[test]
fn version_4_becomes_5_with_the_same_balances() {
    let f = version_4("");
    let (accounts, totals) = shown(&f);
    assert_eq!(rows(&f.1, "SELECT version FROM fin_schema"), "5");
    assert_eq!(
        accounts,
        [json!(["Everyday", "checking", 100.0, "2026-06-01"])]
    );
    assert_eq!(totals, json!([{ "currency": "USD", "amount": 100.0 }]));
    // The history is kept, and still works.
    assert_eq!(rows(&f.1, "SELECT COUNT(*) FROM fin_operations"), "1");
    act(&f, "undo", json!({ "ids": [1] }));

    let names = copies(&f.2);
    assert_eq!(names.len(), 1);
    assert!(names[0].starts_with("before-update-"), "{names:?}");
    let copy = Connection::open(f.2.path().join(&names[0])).unwrap();
    assert_eq!(all_rows(&copy, "SELECT version FROM fin_schema"), "4");
}

#[test]
fn old_investment_accounts_get_typed_balances_or_become_savings() {
    let f = version_4(OLD_INVESTMENTS);
    let (accounts, totals) = shown(&f);
    assert_eq!(
        accounts,
        [
            json!(["Everyday", "checking", 100.0, "2026-06-01"]),
            json!(["Plain", "investment", 200000.0, "2026-05-01"]),
            json!(["Paid", "savings", 57.0, "2026-05-01"]),
            json!(["Filed", "savings", 0.0, null]),
            json!(["Empty", "investment", 0.0, null]),
        ]
    );
    assert_eq!(
        totals,
        json!([
            { "currency": "USD", "amount": 157.0 },
            { "currency": "INR", "amount": 200000.0 },
        ])
    );
    assert_eq!(
        rows(
            &f.1,
            "SELECT account_id, balance_date, amount_minor FROM fin_balances"
        ),
        "2|2026-05-01|20000000"
    );
    assert_eq!(
        rows(&f.1, "SELECT COUNT(*) FROM fin_accounts WHERE type = 'investment' AND anchor_date IS NOT NULL"),
        "0"
    );
    assert_eq!(
        rows(&f.1, "SELECT COUNT(*) FROM fin_goals WHERE account_id = 2"),
        "1"
    );
    assert_eq!(rows(&f.1, "SELECT COUNT(*) FROM fin_operations"), "0");
    assert_eq!(rows(&f.1, "SELECT COUNT(*) FROM fin_changes"), "0");
    assert_eq!(rows(&f.1, "PRAGMA foreign_key_check"), "");
    assert_eq!(copies(&f.2).len(), 1);
}

#[test]
fn a_failed_update_of_version_4_changes_nothing() {
    let (app, ds, dir) = version_4(OLD_INVESTMENTS);
    ds.with_conn(|c| c.execute_batch("CREATE TABLE fin_balances (in_the_way)"))
        .unwrap();
    let everything = "SELECT type, name, sql FROM sqlite_schema ORDER BY name";
    let data = "SELECT type, anchor_minor FROM fin_accounts UNION ALL SELECT label, id FROM fin_operations";
    let before = (rows(&ds, everything), rows(&ds, data));
    assert!(open(&ds).is_err());
    assert_eq!((rows(&ds, everything), rows(&ds, data)), before);
    assert_eq!(rows(&ds, "SELECT version FROM fin_schema"), "4");
    assert!(copies(&dir).is_empty());
    ds.with_conn(|c| c.execute_batch("DROP TABLE fin_balances"))
        .unwrap();
    app.query(&ds, "accounts", json!({})).unwrap();
}

/// A database of version 4 with an undo history: each step is one change, written as an
/// older build made it.
fn version_4_after(steps: &[&str]) -> (FinanceApp, DataStore, TempDir) {
    let (app, ds, dir) = app_and_store();
    for step in steps {
        recorded(&ds, "user", "step", || {
            ds.with_conn(|c| c.execute_batch(step)).unwrap()
        })
        .unwrap();
    }
    drop(ds);
    let file = dir.path().join("test.db");
    Connection::open(&file)
        .unwrap()
        .execute_batch("DROP TABLE fin_balances; UPDATE fin_schema SET version = 4")
        .unwrap();
    let ds = DataStore::open_at(&file, "/ws").unwrap();
    (app, ds, dir)
}

const EVERYDAY: &str =
    "INSERT INTO fin_accounts (id, workspace, name, type, currency, anchor_minor, anchor_date)
    VALUES (1, '/ws', 'Everyday', 'checking', 'USD', 100000, '2026-05-01')";
const KIND: &str =
    "INSERT INTO fin_accounts (id, workspace, name, type, currency, anchor_minor, anchor_date)
    VALUES (2, '/ws', 'Kind', 'investment', 'USD', 50000, '2026-05-01')";
const TO_SAVINGS: &str = "UPDATE fin_accounts SET type = 'savings' WHERE id = 2";
const PAY_5: &str = "INSERT INTO fin_transactions (workspace, account_id, amount_minor, direction, transaction_date, created_at)
    VALUES ('/ws', 2, 500, 'in', '2026-06-01', 0)";

/// The update left nothing to undo, and undo refuses without changing anything.
fn assert_history_gone(f: &(FinanceApp, DataStore, TempDir), ids: &[i64]) {
    let before = shown(f);
    assert_eq!(rows(&f.1, "SELECT version FROM fin_schema"), "5");
    assert_eq!(rows(&f.1, "SELECT COUNT(*) FROM fin_operations"), "0");
    assert_eq!(rows(&f.1, "SELECT COUNT(*) FROM fin_changes"), "0");
    assert!(f.0.action(&f.1, "undo", json!({ "ids": ids })).is_err());
    assert_eq!(shown(f), before);
}

#[test]
fn history_of_an_account_that_was_an_investment_is_cleared() {
    let f = version_4_after(&[EVERYDAY, KIND, TO_SAVINGS, PAY_5]);
    assert_history_gone(&f, &[3, 4]);
    let (accounts, totals) = shown(&f);
    assert_eq!(accounts[1], json!(["Kind", "savings", 505.0, "2026-05-01"]));
    assert_eq!(totals, json!([{ "currency": "USD", "amount": 1505.0 }]));
}

/// Only the newest 200 changes are kept, so the one that made the account can be gone, and
/// only the row as it was before a later change says what it was.
#[test]
fn history_is_cleared_if_only_an_old_row_was_an_investment() {
    let (app, ds, dir) = version_4_after(&[EVERYDAY, KIND, TO_SAVINGS]);
    ds.with_conn(|c| {
        c.execute_batch(
            "DELETE FROM fin_changes WHERE operation_id = 2; DELETE FROM fin_operations WHERE id = 2",
        )
    })
    .unwrap();
    let f = (app, ds, dir);
    assert_eq!(
        rows(
            &f.1,
            "SELECT COUNT(*) FROM fin_changes WHERE after_json LIKE '%\"type\":\"investment\"%'"
        ),
        "0"
    );
    assert_history_gone(&f, &[3]);
}

#[test]
fn history_of_a_deleted_investment_account_is_cleared() {
    let f = version_4_after(&[
        EVERYDAY,
        "INSERT INTO fin_accounts (id, workspace, name, type, currency, anchor_minor, anchor_date)
         VALUES (2, '/ws', 'Old', 'investment', 'USD', 80000, '2026-05-01')",
        "DELETE FROM fin_accounts WHERE id = 2",
    ]);
    assert_history_gone(&f, &[3]);
}

#[test]
fn history_of_an_account_changed_to_an_investment_and_back_is_cleared() {
    let f = version_4_after(&[
        EVERYDAY,
        "UPDATE fin_accounts SET type = 'investment' WHERE id = 1",
        "UPDATE fin_accounts SET type = 'checking' WHERE id = 1",
    ]);
    assert_history_gone(&f, &[2, 3]);
}

#[test]
fn a_name_investment_keeps_the_history() {
    let f = version_4_after(&[
        EVERYDAY,
        "INSERT INTO fin_accounts (id, workspace, name, type, currency) VALUES (2, '/ws', 'investment', 'savings', 'USD')",
        r#"INSERT INTO fin_transactions (workspace, account_id, amount_minor, direction, merchant, notes, transaction_date, created_at)
           VALUES ('/ws', 2, 500, 'in', 'investment', '"type":"investment"', '2026-06-01', 0)"#,
        r#"UPDATE fin_accounts SET name = '{"type":"investment"}' WHERE id = 2"#,
        "DELETE FROM fin_transactions",
    ]);
    shown(&f);
    assert_eq!(rows(&f.1, "SELECT COUNT(*) FROM fin_operations"), "5");
    act(&f, "undo", json!({ "ids": [1, 2, 3, 4, 5] }));
    assert_eq!(rows(&f.1, "SELECT COUNT(*) FROM fin_accounts"), "0");
    assert_eq!(rows(&f.1, "SELECT COUNT(*) FROM fin_transactions"), "0");
}

#[test]
fn an_unreadable_history_does_not_stop_the_update() {
    for (table, kept) in [("fin_accounts", "0"), ("fin_transactions", "3")] {
        let (app, ds, dir) = version_4_after(&[EVERYDAY, KIND, PAY_5]);
        ds.with_conn(|c| {
            c.execute_batch(&format!(
                "UPDATE fin_accounts SET type = 'savings';
                 UPDATE fin_changes SET after_json = REPLACE(after_json, 'investment', 'savings');
                 UPDATE fin_changes SET after_json = 'not json' WHERE table_name = '{table}'"
            ))
        })
        .unwrap();
        let f = (app, ds, dir);
        shown(&f);
        assert_eq!(rows(&f.1, "SELECT version FROM fin_schema"), "5");
        assert_eq!(
            rows(&f.1, "SELECT COUNT(*) FROM fin_operations"),
            kept,
            "{table}"
        );
    }
}
