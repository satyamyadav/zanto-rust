//! Finance app tests. Two layers:
//! - Pure aggregate-function + resolver tests (no storage).
//! - Typed-storage integration tests over the real `App` trait (query/action) with
//!   a temp `DataStore`, plus schema integrity (FK/CHECK) checks.

use super::*;
use crate::app::App;
use std::sync::Arc;
use tempfile::TempDir;
use zanto_core::data::DataStore;
use zanto_core::rusqlite::params;

// ---- pure aggregate / resolver tests (storage-free); amounts are minor units ----

fn txn(kind: TxnKind, amount: i64, date: &str) -> Txn {
    Txn {
        id: 0,
        kind,
        amount,
        currency: "USD".into(),
        category: "dining".into(),
        date: date.into(),
        merchant: String::new(),
        note: String::new(),
        account: "Checking".into(),
        to: None,
        source: "manual".into(),
    }
}

fn account(name: &str, opening: i64) -> Account {
    Account {
        id: 0,
        name: name.into(),
        kind: "checking".into(),
        currency: "USD".into(),
        opening,
        opening_date: None,
    }
}

#[test]
fn resolve_category_prefers_profile_then_rules_then_uncategorized() {
    let cats = vec!["dining".to_string(), "transport".to_string()];
    let rules = vec![json!({ "merchant_contains": "starbucks", "category": "dining" })];
    // requested category in the profile (case-insensitive) → profile casing
    assert_eq!(
        resolve_category_pure("x", Some("Dining"), &cats, &rules),
        "dining"
    );
    // merchant matches a rule
    assert_eq!(
        resolve_category_pure("STARBUCKS #5", None, &cats, &rules),
        "dining"
    );
    // requested not in profile + no rule → uncategorized
    assert_eq!(
        resolve_category_pure("Acme", Some("foobar"), &cats, &rules),
        "uncategorized"
    );
}

#[test]
fn every_default_widget_kind_is_saveable() {
    let defaults = default_widgets();
    for w in defaults.as_array().unwrap() {
        let kind = w.get("kind").and_then(|v| v.as_str()).unwrap();
        assert!(
            WIDGET_KINDS.contains(&kind),
            "default widget kind '{kind}' is not saveable"
        );
    }
}

#[test]
fn trends_builds_per_category_expense_series() {
    let months = vec!["2026-05".to_string(), "2026-06".to_string()];
    let txns = [
        txn(TxnKind::Expense, 1000, "2026-05-10"),
        txn(TxnKind::Expense, 2000, "2026-06-10"),
        txn(TxnKind::Income, 100000, "2026-06-01"),
    ];
    let t = compute_trends_data(&txns, &months, 2);
    assert_eq!(
        t["categories"],
        json!([{ "category": "dining", "data": [10.0, 20.0] }])
    ); // income excluded
}

#[test]
fn detect_recurring_finds_monthly_charge() {
    let charge = |merchant: &str, date: &str| Txn {
        merchant: merchant.into(),
        ..txn(TxnKind::Expense, 999, date)
    };
    let charges = [
        charge("Netflix", "2026-04-03"),
        charge("Netflix", "2026-05-03"),
        charge("netflix", "2026-06-03"),
        charge("Coffee", "2026-06-01"),
    ];
    // Still listed when one charge is missing, gone after two.
    assert_eq!(detect_recurring(&charges, "2026-08-12", 2).len(), 1);
    assert!(detect_recurring(&charges, "2026-08-13", 2).is_empty());
    let items = detect_recurring(&charges, "2026-06-10", 2);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["merchant"], "Netflix");
    assert_eq!(items[0]["amount"], 9.99);
    assert_eq!(items[0]["count"], 3);
    assert_eq!(items[0]["last_date"], "2026-06-03");
}

#[test]
fn forecast_projects_from_run_rate() {
    let txns = [
        txn(TxnKind::Expense, 100000, "2026-03-15"),
        txn(TxnKind::Expense, 100000, "2026-04-15"),
        txn(TxnKind::Expense, 100000, "2026-05-15"),
        txn(TxnKind::Expense, 30000, "2026-06-10"),
    ];
    let prev = vec![
        "2026-03".to_string(),
        "2026-04".to_string(),
        "2026-05".to_string(),
    ];
    let f = compute_forecast_data(&txns, 500000, "2026-06", &prev, 2);
    assert_eq!(f["avg_monthly_expense"], 1000.0);
    assert_eq!(f["expected_expense"], 1000.0); // max(300, 1000)
    assert_eq!(f["projected_net_worth"], 4300.0); // 5000 + 0 − (1000−300)
}

#[test]
fn goal_status_savings_and_debt() {
    let goal = |name: &str, kind: &str, account: &str, target| Goal {
        name: name.into(),
        kind: kind.into(),
        account: account.into(),
        currency: "USD".into(),
        target,
        target_date: None,
    };
    let goals = [
        goal("Emergency", "savings", "Savings", 1000000),
        goal("Pay off card", "debt", "Card", 100000),
        goal("No account", "debt", "", 100000),
    ];
    let s = compute_goal_status(
        &goals,
        &HashMap::from([("Savings", 250000), ("Card", -80000)]),
        2,
    );
    assert_eq!(
        (&s[0]["current"], &s[0]["complete"]),
        (&json!(2500.0), &json!(false))
    );
    assert_eq!(s[0]["progress"], 0.25);
    assert_eq!(s[1]["owed"], 800.0);
    assert!((s[1]["progress"].as_f64().unwrap() - 0.2).abs() < 1e-9); // 1 - 800/1000
    assert_eq!(s[2]["complete"], false); // nothing linked, so never "done"
}

#[test]
fn account_balances_with_transfer() {
    let accounts = [account("Checking", 100000), account("Card", 0)];
    let txns = [
        Txn {
            account: "Card".into(),
            ..txn(TxnKind::Expense, 5000, "2026-06-01")
        },
        Txn {
            to: Some(Arrival {
                account: "Card".into(),
                amount: 20000,
                currency: "USD".into(),
                date: "2026-06-01".into(),
            }),
            ..txn(TxnKind::Transfer, 20000, "2026-06-01")
        },
        txn(TxnKind::Income, 50000, "2026-06-01"),
    ];
    let b = compute_balances(&accounts, &txns);
    assert_eq!(b["Checking"], 130000); // 1000 + 500 income − 200 transfer out
    assert_eq!(b["Card"], 15000); // 0 − 50 expense + 200 transfer in
}

#[test]
fn budget_status_flags_overspend_and_pace() {
    let budgets = [Budget {
        category: "dining".into(),
        currency: "USD".into(),
        limit: 20000,
    }];
    let (status, over, _) =
        compute_budget_status(&budgets, &HashMap::from([("dining", 24000)]), 1.0, 2);
    assert_eq!(status[0]["over"], true);
    assert_eq!(over[0]["by"], 40.0);

    let (status, over, _) = compute_budget_status(&budgets, &HashMap::new(), 1.0, 2);
    assert_eq!(status[0]["spent"], 0.0);
    assert!(over.is_empty());

    let (status, over, pace) =
        compute_budget_status(&budgets, &HashMap::from([("dining", 16000)]), 0.6, 2);
    assert!(over.is_empty());
    assert_eq!(pace.len(), 1);
    assert_eq!(status[0]["on_track_to_exceed"], true);
}

// ---- typed-storage integration tests ----

pub(super) fn app_and_store() -> (Arc<dyn App>, DataStore, TempDir) {
    let dir = TempDir::new().unwrap();
    let ds = DataStore::open_at(&dir.path().join("test.db"), "/ws").unwrap();
    (FinanceApp::new(), ds, dir)
}

pub(super) fn save_account(app: &Arc<dyn App>, ds: &DataStore, args: Value) -> i64 {
    let name = args["name"].clone();
    let out = app.action(ds, "save_account", args).unwrap();
    find(&out["accounts"], "name", name)["id"].as_i64().unwrap()
}

pub(super) fn find(list: &Value, key: &str, value: impl Into<Value>) -> Value {
    let value = value.into();
    list.as_array()
        .unwrap()
        .iter()
        .find(|v| v[key] == value)
        .unwrap_or_else(|| panic!("no {key} {value}"))
        .clone()
}

#[test]
fn schema_created_and_seeds_default_categories() {
    let (app, ds, _dir) = app_and_store();
    // First access ensures schema + seeds.
    app.query(&ds, "profile", json!({})).unwrap();
    let cats = ds.with_conn(|c| category_names(c, "/ws")).unwrap();
    for d in schema::DEFAULT_EXPENSE_CATEGORIES {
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

#[test]
fn add_transaction_returns_legacy_shape_and_categorizes() {
    let (app, ds, _dir) = app_and_store();
    let out = app
        .action(&ds, "add_transaction", json!({ "amount": 42.5, "merchant": "DMart", "category": "groceries", "date": "2026-06-10" }))
        .unwrap();
    assert_eq!(out["status"], "added");
    let rec = &out["record"];
    assert_eq!(rec["type"], "expense");
    assert_eq!(rec["amount"], 42.5);
    assert_eq!(rec["category"], "groceries");
    assert_eq!(rec["merchant"], "DMart");
    assert_eq!(rec["account"], "Cash");

    // An unknown category falls back to uncategorized.
    let out2 = app
        .action(
            &ds,
            "add_transaction",
            json!({ "amount": 5, "category": "zzz-unknown" }),
        )
        .unwrap();
    assert_eq!(out2["record"]["category"], "uncategorized");
}

#[test]
fn query_transactions_filters_by_category_and_month() {
    let (app, ds, _dir) = app_and_store();
    app.action(
        &ds,
        "add_transaction",
        json!({ "amount": 10, "category": "groceries", "date": "2026-06-01" }),
    )
    .unwrap();
    app.action(
        &ds,
        "add_transaction",
        json!({ "amount": 20, "category": "dining", "date": "2026-06-02" }),
    )
    .unwrap();
    app.action(
        &ds,
        "add_transaction",
        json!({ "amount": 30, "category": "groceries", "date": "2026-05-15" }),
    )
    .unwrap();

    let by_cat = app
        .query(&ds, "list_transactions", json!({ "category": "groceries" }))
        .unwrap();
    assert_eq!(by_cat["rows"].as_array().unwrap().len(), 2);

    let by_month = app
        .query(&ds, "list_transactions", json!({ "month": "2026-06" }))
        .unwrap();
    assert_eq!(by_month["rows"].as_array().unwrap().len(), 2);
    // Rows carry an id for edit/delete.
    assert!(by_month["rows"][0]["id"].is_i64());
}

#[test]
fn update_and_delete_transaction_round_trip() {
    let (app, ds, _dir) = app_and_store();
    let added = app
        .action(
            &ds,
            "add_transaction",
            json!({ "amount": 10, "category": "dining" }),
        )
        .unwrap();
    let id = added["id"].as_i64().unwrap();

    let upd = app
        .action(
            &ds,
            "update_transaction",
            json!({ "id": id, "amount": 99, "type": "income" }),
        )
        .unwrap();
    assert_eq!(upd["status"], "updated");
    assert_eq!(upd["record"]["amount"], 99.0);
    assert_eq!(upd["record"]["type"], "income");

    let del = app
        .action(&ds, "delete_transaction", json!({ "id": id }))
        .unwrap();
    assert_eq!(del["status"], "deleted");
    let rows = app.query(&ds, "list_transactions", json!({})).unwrap();
    assert!(rows["rows"].as_array().unwrap().is_empty());
}

#[test]
fn full_round_trip_overview_categorized() {
    let (app, ds, _dir) = app_and_store();
    // save_profile → save_account → add_transaction → overview.
    app.action(
        &ds,
        "save_profile",
        json!({ "currency": "GBP", "monthly_income": 3000, "categories": ["groceries", "rent"] }),
    )
    .unwrap();
    save_account(
        &app,
        &ds,
        json!({ "name": "Checking", "type": "checking", "opening_balance": 1000 }),
    );

    let m = today_month();
    app.action(&ds, "add_transaction", json!({ "type": "income", "amount": 3000, "account": "Checking", "date": format!("{m}-01") })).unwrap();
    app.action(&ds, "add_transaction", json!({ "amount": 200, "category": "groceries", "account": "Checking", "date": format!("{m}-05") })).unwrap();
    app.action(&ds, "add_transaction", json!({ "amount": 800, "category": "rent", "account": "Checking", "date": format!("{m}-03") })).unwrap();

    let ov = app.query(&ds, "overview", json!({})).unwrap();
    assert_eq!(ov["empty"], false);
    assert_eq!(ov["income"], 3000.0);
    assert_eq!(ov["month_total"], 1000.0); // 200 + 800
    assert_eq!(ov["net_cash_flow"], 2000.0);
    assert_eq!(ov["balance"], 2000.0); // 3000 income − 1000 expense
    assert_eq!(ov["net_worth"], 3000.0); // opening 1000 + 3000 − 1000

    // Top categories reflect the typed→legacy reconstruction.
    let top = ov["top_categories"].as_array().unwrap();
    let rent = top.iter().find(|c| c["category"] == "rent").unwrap();
    assert_eq!(rent["total"], 800.0);
    let groc = top.iter().find(|c| c["category"] == "groceries").unwrap();
    assert_eq!(groc["total"], 200.0);

    // monthly_summary agrees.
    let ms = app
        .query(&ds, "monthly_summary", json!({ "month": m }))
        .unwrap();
    assert_eq!(ms["total"], 1000.0);
    assert_eq!(ms["income"], 3000.0);
}

#[test]
fn category_rules_resolve_on_add() {
    let (app, ds, _dir) = app_and_store();
    app.action(
        &ds,
        "save_category_rule",
        json!({ "merchant_contains": "starbucks", "category": "dining" }),
    )
    .unwrap();
    let rules = app.query(&ds, "category_rules", json!({})).unwrap();
    assert_eq!(rules["rules"][0]["merchant_contains"], "starbucks");
    assert_eq!(rules["rules"][0]["category"], "dining");

    // A txn at STARBUCKS with no category → rule applies.
    let out = app
        .action(
            &ds,
            "add_transaction",
            json!({ "amount": 6, "merchant": "STARBUCKS #5" }),
        )
        .unwrap();
    assert_eq!(out["record"]["category"], "dining");
}

#[test]
fn budgets_and_goals_round_trip_shapes() {
    let (app, ds, _dir) = app_and_store();
    app.action(
        &ds,
        "save_budgets",
        json!({ "budgets": [{ "category": "dining", "limit": 200 }] }),
    )
    .unwrap();
    let b = app.query(&ds, "budgets", json!({})).unwrap();
    assert_eq!(b["budgets"][0]["category"], "dining");
    assert_eq!(b["budgets"][0]["limit"], 200.0);

    save_account(
        &app,
        &ds,
        json!({ "name": "Savings", "type": "savings", "opening_balance": 0 }),
    );
    app.action(&ds, "save_goals", json!({ "goals": [{ "name": "Emergency", "kind": "savings", "account": "Savings", "target": 1000 }] })).unwrap();
    let g = app.query(&ds, "goals", json!({})).unwrap();
    assert_eq!(g["goals"][0]["name"], "Emergency");
    assert_eq!(g["goals"][0]["kind"], "savings");
    assert_eq!(g["goals"][0]["account"], "Savings");
    assert_eq!(g["goals"][0]["target"], 1000.0);
}

/// Import made-up CSV text into the account `account_id`.
pub(super) fn import(ds: &DataStore, account_id: i64, text: &str, choices: Value) -> Value {
    let file = StatementFile::read("made-up.csv", text.as_bytes(), None);
    let args = json!({ "account_id": account_id, "choices": choices });
    // The preview must promise exactly what the import does.
    let preview = preview_statement(ds, &file, &args).unwrap();
    let mut done = import_statement(ds, &file, &args, "user").unwrap();
    let full = done.clone();
    if let Some(o) = done.as_object_mut() {
        o.remove("statement_id");
        o.remove("asks_opening");
        o.remove("already_there");
        o.remove("to_review");
    }
    assert_eq!(preview, done);
    full
}

pub(super) const NOVEMBER: &str = "Opening balance,100.00\nDate,Description,Debit,Credit,Balance\n13/11/2026,Netflix,10.00,,90.00\n30/11/2026,Pay,,50.00,140.00\n";
pub(super) const DECEMBER: &str = "Date,Description,Debit,Credit,Balance\n01/12/2026,Coffee,4.50,,135.50\n01/12/2026,Coffee,4.50,,131.00\n31/12/2026,Rent,31.00,,100.00\n";
/// The coffee on line 3 was misread as 4.00.
pub(super) const BROKEN: &str = "Opening balance,140.00\nDate,Description,Debit,Credit,Balance\n13/12/2026,Coffee,4.50,,135.50\n14/12/2026,Coffee,4.00,,131.00\n";

pub(super) fn balance(app: &Arc<dyn App>, ds: &DataStore, name: &str) -> f64 {
    let accounts = app.query(ds, "accounts", json!({})).unwrap();
    find(&accounts["accounts"], "name", name)["balance"]
        .as_f64()
        .unwrap()
}

fn row_count(app: &Arc<dyn App>, ds: &DataStore) -> usize {
    app.query(ds, "list_transactions", json!({})).unwrap()["rows"]
        .as_array()
        .unwrap()
        .len()
}

#[test]
fn a_verified_statement_fills_the_ledger_once() {
    let (app, ds, _dir) = app_and_store();
    let bank = save_account(&app, &ds, json!({ "name": "Bank", "type": "checking" }));
    app.action(
        &ds,
        "save_category_rule",
        json!({ "merchant_contains": "netflix", "category": "entertainment" }),
    )
    .unwrap();

    let r = import(&ds, bank, NOVEMBER, json!({}));
    assert_eq!(
        (&r["status"], &r["row_count"], &r["asks_opening"]),
        (&json!("verified"), &json!(2), &json!(false))
    );
    assert_eq!(
        (&r["money_in"], &r["money_out"], &r["closing"]),
        (&json!(50.0), &json!(10.0), &json!(140.0))
    );
    assert_eq!(balance(&app, &ds, "Bank"), 140.0);
    let rows = app
        .query(
            &ds,
            "list_transactions",
            json!({ "category": "entertainment" }),
        )
        .unwrap();
    assert_eq!(
        find(&rows["rows"], "merchant", "Netflix")["source"],
        json!("import")
    );

    let again = import(&ds, bank, NOVEMBER, json!({}));
    assert_eq!(again["problem"]["code"], json!("already_imported"));
    assert_eq!(row_count(&app, &ds), 2);

    // Two equal purchases stay two. The first row is checked against November's closing
    // balance, as December has no opening balance.
    let r = import(&ds, bank, DECEMBER, json!({}));
    assert_eq!(
        (&r["status"], &r["opening"], &r["opening_confirmed"]),
        (&json!("verified"), &json!(140.0), &json!(true))
    );
    assert_eq!(
        (row_count(&app, &ds), balance(&app, &ds, "Bank")),
        (5, 100.0)
    );

    assert!(app
        .action(&ds, "delete_account", json!({ "id": bank }))
        .is_err());
}

#[test]
fn a_first_row_that_does_not_follow_the_last_statement_is_held() {
    let (app, ds, _dir) = app_and_store();
    let bank = save_account(&app, &ds, json!({ "name": "Bank" }));
    import(&ds, bank, NOVEMBER, json!({}));
    let r = import(
        &ds,
        bank,
        &DECEMBER.replacen("4.50,,135.50", "5.50,,135.50", 1),
        json!({}),
    );
    assert_eq!(
        (&r["status"], &r["break"]["line"]),
        (&json!("held"), &json!(2))
    );
    assert_eq!(balance(&app, &ds, "Bank"), 140.0);
}

#[test]
fn a_held_statement_waits_until_it_is_corrected() {
    let (app, ds, dir) = app_and_store();
    let bank = save_account(&app, &ds, json!({ "name": "Bank" }));
    let r = import(&ds, bank, BROKEN, json!({}));
    assert_eq!(r["status"], json!("held"));
    assert_eq!(
        r["break"],
        json!({ "row": 1, "line": 4, "expected": 131.5, "printed": 131.0 })
    );
    assert_eq!((row_count(&app, &ds), balance(&app, &ds, "Bank")), (0, 0.0));

    // It survives a restart.
    drop((app, ds));
    let ds = DataStore::open_at(&dir.path().join("test.db"), "/ws").unwrap();
    let app = FinanceApp::new();
    let list = app.query(&ds, "statements", json!({})).unwrap();
    assert_eq!(
        (
            &list["statements"][0]["status"],
            &list["statements"][0]["account"]
        ),
        (&json!("held"), &json!("Bank"))
    );
    let id = r["statement_id"].clone();

    let s = app.query(&ds, "statement", json!({ "id": id })).unwrap();
    let bad = s["break"]["row_id"].clone();
    assert_eq!(bad, s["rows"][1]["id"]);
    assert!(app
        .action(&ds, "finish_statement", json!({ "id": id }))
        .is_err());
    for wrong in [
        json!({ "amount": 0 }),
        json!({ "amount": "x" }),
        json!({ "date": "2026-02-30" }),
        json!({ "direction": "up" }),
    ] {
        let mut args = wrong.clone();
        args["id"] = bad.clone();
        assert!(
            app.action(&ds, "fix_statement_row", args).is_err(),
            "{wrong}"
        );
    }

    let s = app
        .action(
            &ds,
            "fix_statement_row",
            json!({ "id": bad, "amount": 4.5 }),
        )
        .unwrap();
    assert_eq!(
        (&s["check"], &s["break"]),
        (&json!("verified"), &Value::Null)
    );
    // What was printed is kept next to the correction.
    assert_eq!(
        (&s["rows"][1]["amount"], &s["rows"][1]["printed"]["amount"]),
        (&json!(4.5), &json!(4.0))
    );
    assert_eq!(
        (&s["rows"][1]["changed"], &s["rows"][0]["changed"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(row_count(&app, &ds), 0);

    let s = app
        .action(&ds, "finish_statement", json!({ "id": id }))
        .unwrap();
    assert_eq!(s["status"], json!("verified"));
    assert_eq!(
        (row_count(&app, &ds), balance(&app, &ds, "Bank")),
        (2, 131.0)
    );
    // Now it is in the ledger, so it can't be changed or put in twice.
    for (action, args) in [
        ("finish_statement", json!({ "id": id })),
        ("discard_statement", json!({ "id": id })),
        ("fix_statement_row", json!({ "id": bad, "amount": 9 })),
    ] {
        assert!(app.action(&ds, action, args).is_err(), "{action}");
    }
    assert_eq!(row_count(&app, &ds), 2);
}

#[test]
fn held_rows_can_be_added_ignored_accepted_or_discarded() {
    let (app, ds, _dir) = app_and_store();
    let bank = save_account(&app, &ds, json!({ "name": "Bank" }));
    let r = import(&ds, bank, BROKEN, json!({}));
    let id = r["statement_id"].clone();
    let s = app.query(&ds, "statement", json!({ "id": id })).unwrap();
    let (first, second) = (s["rows"][0]["id"].clone(), s["rows"][1]["id"].clone());

    // The missing 0.50, between the two rows.
    let s = app.action(&ds, "add_statement_row", json!({ "id": id, "after": first, "date": "2026-12-14", "description": "Fee", "amount": 0.5, "direction": "out" })).unwrap();
    assert_eq!(
        (
            &s["check"],
            &s["rows"][1]["added"],
            &s["rows"][1]["description"]
        ),
        (&json!("verified"), &json!(true), &json!("Fee"))
    );
    let s = app
        .action(
            &ds,
            "fix_statement_row",
            json!({ "id": s["rows"][1]["id"], "ignored": true }),
        )
        .unwrap();
    assert_eq!(s["break"]["row_id"], second);

    let s = app
        .action(&ds, "finish_statement", json!({ "id": id, "accept": true }))
        .unwrap();
    // It doesn't add up, so its opening balance isn't taken without asking.
    assert_eq!(
        (&s["status"], &s["asks_opening"]),
        (&json!("accepted"), &json!(true))
    );
    assert_eq!(
        (row_count(&app, &ds), balance(&app, &ds, "Bank")),
        (2, -8.5)
    );
    app.action(&ds, "use_statement_opening", json!({ "id": id }))
        .unwrap();
    assert_eq!(balance(&app, &ds, "Bank"), 131.5);

    let other = import(&ds, bank, &BROKEN.replace("Coffee", "Tea"), json!({}));
    let list = app
        .action(
            &ds,
            "discard_statement",
            json!({ "id": other["statement_id"] }),
        )
        .unwrap();
    assert_eq!(list["statements"].as_array().unwrap().len(), 1);
    assert_eq!(
        import(&ds, bank, &BROKEN.replace("Coffee", "Tea"), json!({}))["status"],
        json!("held")
    );
}

#[test]
fn an_unknown_direction_must_be_answered_even_when_accepting() {
    let (app, ds, _dir) = app_and_store();
    let bank = save_account(&app, &ds, json!({ "name": "Bank" }));
    let r = import(
        &ds,
        bank,
        "Date,Description,Amount,Balance\n13/12/2026,Pay,100,110.00\n14/12/2026,Tea,5.25,104.75\n",
        json!({}),
    );
    assert_eq!(
        (&r["status"], &r["rows"][0]["direction"]),
        (&json!("held"), &Value::Null)
    );
    let id = r["statement_id"].clone();
    assert!(app
        .action(&ds, "finish_statement", json!({ "id": id, "accept": true }))
        .is_err());
    let s = app.query(&ds, "statement", json!({ "id": id })).unwrap();
    app.action(
        &ds,
        "fix_statement_row",
        json!({ "id": s["rows"][0]["id"], "direction": "in" }),
    )
    .unwrap();
    app.action(&ds, "finish_statement", json!({ "id": id }))
        .unwrap();
    assert_eq!(balance(&app, &ds, "Bank"), 104.75);
}

#[test]
fn answers_are_remembered_per_account() {
    let (app, ds, _dir) = app_and_store();
    let bank = save_account(&app, &ds, json!({ "name": "Bank" }));
    let other = save_account(&app, &ds, json!({ "name": "Other" }));
    let text = |month: &str| {
        format!("Date,Description,Amount\n01/{month}/2026,Tea,-5.25\n02/{month}/2026,Tea,-5.25\n")
    };
    assert_eq!(
        import(&ds, bank, &text("10"), json!({}))["asks"],
        json!(["day_first"])
    );
    assert_eq!(row_count(&app, &ds), 0);

    let r = import(&ds, bank, &text("10"), json!({ "day_first": true }));
    assert_eq!(
        (&r["status"], &r["start"]),
        (&json!("unverified"), &json!("2026-10-01"))
    );
    assert_eq!(
        import(&ds, bank, &text("11"), json!({}))["start"],
        json!("2026-11-01")
    );
    // Another bank with the same column names may write dates the other way.
    assert_eq!(
        import(&ds, other, &text("12"), json!({}))["asks"],
        json!(["day_first"])
    );
}

#[test]
fn the_opening_balance_comes_from_the_earliest_statement() {
    let (app, ds, _dir) = app_and_store();
    let bank = save_account(&app, &ds, json!({ "name": "Bank" }));
    import(&ds, bank, &DECEMBER.replace("01/12", "13/12"), json!({}));
    assert_eq!(balance(&app, &ds, "Bank"), 100.0);
    // An earlier file moves the start back; the balance now stays the same.
    import(&ds, bank, NOVEMBER, json!({}));
    let accounts = app.query(&ds, "accounts", json!({})).unwrap();
    assert_eq!(
        (
            &accounts["accounts"][0]["opening_balance"],
            &accounts["accounts"][0]["balance"]
        ),
        (&json!(100.0), &json!(100.0))
    );
    // Something typed for a day before the first statement is already in its balance.
    app.action(
        &ds,
        "add_transaction",
        json!({ "amount": 7, "account": "Bank", "date": "2026-10-01" }),
    )
    .unwrap();
    assert_eq!(balance(&app, &ds, "Bank"), 100.0);

    // A typed opening balance is only replaced if the user agrees.
    let typed = save_account(&app, &ds, json!({ "name": "Typed", "opening_balance": 5 }));
    let r = import(&ds, typed, &NOVEMBER.replace("Netflix", "Water"), json!({}));
    assert_eq!(
        (&r["asks_opening"], balance(&app, &ds, "Typed")),
        (&json!(true), 45.0)
    );
    app.action(
        &ds,
        "use_statement_opening",
        json!({ "id": r["statement_id"] }),
    )
    .unwrap();
    assert_eq!(balance(&app, &ds, "Typed"), 140.0);
}

#[test]
fn refused_files_change_nothing() {
    let (app, ds, _dir) = app_and_store();
    let bank = save_account(&app, &ds, json!({ "name": "Bank" }));
    for (name, bytes, code) in [
        ("a.docx", "x", "unsupported"),
        ("a.pdf", "x", "damaged"),
        ("a.csv", "", "damaged"),
        (
            "a.csv",
            "Date,Description,Amount\n13/12/2026,Tea,abc\n",
            "unreadable_rows",
        ),
    ] {
        let file = StatementFile::read(name, bytes.as_bytes(), None);
        let r = import_statement(&ds, &file, &json!({ "account_id": bank }), "user").unwrap();
        assert_eq!(r["problem"]["code"], json!(code), "{name}");
    }
    let file = StatementFile::read("a.csv", NOVEMBER.as_bytes(), None);
    assert!(import_statement(&ds, &file, &json!({ "account_id": 99 }), "user").is_err());
    assert_eq!(
        app.query(&ds, "statements", json!({})).unwrap(),
        json!({ "statements": [] })
    );
}

#[test]
fn the_private_checker_prints_no_text_or_amounts() {
    for text in [
        NOVEMBER,
        BROKEN,
        "Date,Description,Amount\n13/12/2026,Tea,abc\n",
        "secret,words\n",
    ] {
        let out = describe(
            "Netflix.csv",
            text.as_bytes(),
            None,
            false,
            "USD",
            &Value::Null,
        );
        for private in [
            "Netflix", "Coffee", "Tea", "abc", "secret", "4.50", "140", "2026",
        ] {
            assert!(!out.contains(private), "{private:?} in {out}");
        }
    }
    assert!(
        describe("a.csv", BROKEN.as_bytes(), None, false, "USD", &Value::Null)
            .starts_with("result: held\nbreaks at: row 2\n")
    );
}

#[test]
fn the_private_checker_compares_with_expected_rows() {
    let text = "Date,Description,Amount,Balance\n2026-11-03,Tea,-4.50,95.50\n2026-11-04,Pay,10.00,105.50\n";
    let row = |date: &str, text: &str, cents: i64| json!({ "date": date, "description": text, "cents": cents, "currency": "USD" });
    let good = json!({
        "account_type": "checking", "account_currency": "USD", "outcome": "checked",
        "opening_cents": null, "closing_cents": null,
        "rows": [row("2026-11-03", "Tea", -450), row("2026-11-04", "Pay", 1000)],
    });
    let run = |text: &str, expected: &Value, choices: &Value| {
        compare("a.csv", text.as_bytes(), expected, choices)
    };
    assert_eq!(run(text, &good, &Value::Null), "same");

    let mut other = good.clone();
    other["outcome"] = json!("held");
    other["closing_cents"] = json!(10550);
    other["rows"] = json!([row("2026-11-02", "Tea", 450)]);
    assert_eq!(
        run(text, &other, &Value::Null),
        "outcome: found checked\nclosing balance\nrow 1: date, cents\nrow 2: not expected"
    );

    // A question first, then the rows after the answer.
    let foreign = text.replace("Date,Description,Amount,Balance", "Tag,Zweck,Betrag,Saldo");
    let mut asked = good.clone();
    asked["outcome"] = json!("ask:columns");
    asked["then"] = json!("checked");
    let answer = json!({ "columns": { "date": 0, "description": 1, "amount": 2, "balance": 3 } });
    assert_eq!(
        run(&foreign, &asked, &Value::Null),
        "rows: not compared, a question is still open"
    );
    assert_eq!(run(&foreign, &asked, &answer), "same");
}

#[test]
fn add_transfer_neutral_to_balance_moves_between_accounts() {
    let (app, ds, _dir) = app_and_store();
    save_account(
        &app,
        &ds,
        json!({ "name": "Checking", "type": "checking", "opening_balance": 1000 }),
    );
    save_account(
        &app,
        &ds,
        json!({ "name": "Card", "type": "card", "opening_balance": 0 }),
    );
    let out = app
        .action(
            &ds,
            "add_transfer",
            json!({ "amount": 200, "from_account": "Checking", "to_account": "Card" }),
        )
        .unwrap();
    assert_eq!(out["status"], "added");
    assert_eq!(out["record"]["type"], "transfer");

    let ov = app.query(&ds, "overview", json!({})).unwrap();
    let accts = ov["accounts"].as_array().unwrap();
    let bal = |n: &str| {
        accts.iter().find(|a| a["name"] == n).unwrap()["balance"]
            .as_f64()
            .unwrap()
    };
    assert_eq!(bal("Checking"), 800.0);
    assert_eq!(bal("Card"), 200.0);
    assert_eq!(ov["net_worth"], 1000.0); // transfer nets to zero
}

// ---- W2: agent tools run the app (via dispatch_tool, the tool-call path) ----

#[test]
fn agent_tools_set_budget_account_goal_and_categorize() {
    let (app, ds, _dir) = app_and_store();
    let m = today_month();

    // add_account via the agent tool → persists + shows up in accounts.
    app.dispatch_tool(
        &ds,
        "add_account",
        json!({ "name": "Savings", "type": "savings", "opening_balance": 500 }),
    )
    .unwrap()
    .unwrap();
    let accts = app.query(&ds, "accounts", json!({})).unwrap();
    let names: Vec<&str> = accts["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"Savings"),
        "add_account tool should persist the account"
    );

    // set_budget via the agent tool → upserts one category's limit.
    app.dispatch_tool(
        &ds,
        "set_budget",
        json!({ "category": "groceries", "limit": 400 }),
    )
    .unwrap()
    .unwrap();
    app.dispatch_tool(
        &ds,
        "set_budget",
        json!({ "category": "groceries", "limit": "450" }),
    )
    .unwrap()
    .unwrap(); // re-set replaces, not duplicates
    let budgets = app.query(&ds, "budgets", json!({})).unwrap();
    let groc: Vec<&Value> = budgets["budgets"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|b| b["category"] == "groceries")
        .collect();
    assert_eq!(groc.len(), 1, "set_budget should upsert, not duplicate");
    assert_eq!(groc[0]["limit"], 450.0);

    // set_goal via the agent tool.
    app.dispatch_tool(
        &ds,
        "set_goal",
        json!({ "name": "Rainy day", "kind": "savings", "account": "Savings", "target": 5000 }),
    )
    .unwrap()
    .unwrap();
    let goals = app.query(&ds, "goals", json!({})).unwrap();
    assert!(goals["goals"]
        .as_array()
        .unwrap()
        .iter()
        .any(|g| g["name"] == "Rainy day"));

    // categorize_transactions: add an uncategorized txn (on a NEW account via the
    // agent tool — don't replace-set accounts, which would FK-block deleting the
    // goal-referenced "Savings"), then bulk-categorize it by id.
    app.dispatch_tool(
        &ds,
        "add_account",
        json!({ "name": "Checking", "type": "checking", "opening_balance": 0 }),
    )
    .unwrap()
    .unwrap();
    let added = app.dispatch_tool(&ds, "add_transaction", json!({ "amount": 43, "merchant": "MYSTERY LLC", "account": "Checking", "date": format!("{m}-10") }))
        .unwrap().unwrap();
    let id = match added {
        AppResult::Data(v) => v["id"].as_i64(),
        _ => None,
    }
    .unwrap();
    app.dispatch_tool(
        &ds,
        "categorize_transactions",
        json!({ "ids": [id], "category": "groceries" }),
    )
    .unwrap()
    .unwrap();
    let list = app.query(&ds, "list_transactions", json!({})).unwrap();
    let row = list["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap();
    assert_eq!(
        row["category"], "groceries",
        "categorize_transactions should set the category"
    );
}

#[test]
fn overview_emits_financev1_fields() {
    let (app, ds, _dir) = app_and_store();
    let m = today_month();
    app.action(
        &ds,
        "save_profile",
        json!({ "currency": "AED", "monthly_income": 3000 }),
    )
    .unwrap();
    save_account(
        &app,
        &ds,
        json!({ "name": "Checking", "type": "checking", "opening_balance": 0 }),
    );
    app.action(&ds, "add_transaction", json!({ "type": "income", "amount": 3000, "account": "Checking", "date": format!("{m}-01") })).unwrap();
    app.action(&ds, "add_transaction", json!({ "amount": 200, "category": "groceries", "account": "Checking", "date": format!("{m}-05") })).unwrap();

    let ov = app.query(&ds, "overview", json!({})).unwrap();
    // The additive FinanceV1 fields exist with the right shapes.
    assert_eq!(ov["currency"], "AED");
    assert_eq!(ov["spent"], 200.0);
    assert_eq!(ov["net"], 2800.0); // 3000 − 200
    assert!(ov["safe_to_spend"].as_f64().unwrap() >= 0.0);
    assert!(
        ov["monthly"].as_array().unwrap().len() == 6,
        "6-month cashflow series"
    );
    // each monthly entry has income/spend/savings
    let last = ov["monthly"].as_array().unwrap().last().unwrap();
    assert!(
        last.get("income").is_some()
            && last.get("spend").is_some()
            && last.get("savings").is_some()
    );
    assert!(ov["trend_months"].as_array().unwrap().len() == 6);
    assert!(ov["category_breakdown"].is_array());
    assert!(ov["subscriptions"].is_array());
}

#[test]
fn an_earlier_month_changes_only_what_belongs_to_that_month() {
    let (app, ds, _dir) = app_and_store();
    save_account(&app, &ds, json!({ "name": "Bank", "opening_balance": 100 }));
    let months = last_n_months(&today_month(), 8);
    let (old, now) = (&months[0], &months[7]);
    let add = |kind: &str, amount: i64, category: &str, month: &str| {
        app.action(&ds, "add_transaction", json!({ "type": kind, "amount": amount, "category": category, "merchant": "x", "account": "Bank", "date": format!("{month}-01") })).unwrap();
    };
    add("income", 1000, "income", now);
    add("expense", 200, "dining", now);
    add("income", 500, "income", old);
    add("expense", 90, "rent", old);
    app.action(&ds, "save_budgets", json!({ "budgets": [{ "category": "rent", "limit": 80 }, { "category": "dining", "limit": 300 }] })).unwrap();

    let today = app.query(&ds, "overview", json!({})).unwrap();
    let past = app.query(&ds, "overview", json!({ "month": old })).unwrap();
    assert_eq!(
        (&today["spent"], &today["income"], &today["is_this_month"]),
        (&json!(200.0), &json!(1000.0), &json!(true))
    );
    assert_eq!(
        (&past["spent"], &past["income"], &past["is_this_month"]),
        (&json!(90.0), &json!(500.0), &json!(false))
    );
    assert_eq!(today["safe_to_spend"], json!(620.0)); // 1000 - 200 - 80 - 100
    for same in [
        "safe_to_spend",
        "net_worth",
        "projected_net_worth",
        "month_choices",
        "goal_status",
    ] {
        assert_eq!(past[same], today[same], "{same}");
    }
    assert_eq!(past["month_choices"], json!([now, old]));
    assert_eq!(past["monthly"][5]["spend"], json!(90.0));
    assert_eq!(past["over_budget"].as_array().unwrap().len(), 1);
    assert_eq!(past["pace_warnings"], json!([]));
    for bad in ["2026-13", "june", "2026-1"] {
        assert!(
            app.query(&ds, "overview", json!({ "month": bad })).is_err(),
            "{bad}"
        );
    }
}

// ---- review fixes: subscriptions key, categorize honesty, transfer id safety ----

#[test]
fn overview_subscriptions_populated_from_recurring() {
    // Regression: compute_overview read `.get("recurring")` but compute_recurring
    // returns `{items:[...]}`, so subscriptions were ALWAYS empty on the real backend.
    let (app, ds, _dir) = app_and_store();
    save_account(
        &app,
        &ds,
        json!({ "name": "Checking", "type": "checking", "opening_balance": 0 }),
    );
    // ≥3 charges across ≥3 consecutive months with a ~monthly (25–35d) gap → recurring.
    for month in last_n_months(&today_month(), 3) {
        let date = format!("{month}-01");
        app.action(
            &ds,
            "add_transaction",
            json!({ "amount": 9.99, "merchant": "Netflix", "account": "Checking", "date": date }),
        )
        .unwrap();
    }
    let ov = app.query(&ds, "overview", json!({})).unwrap();
    let subs = ov["subscriptions"].as_array().unwrap();
    assert!(
        subs.iter().any(|s| s["merchant"] == "Netflix"),
        "subscriptions must surface the detected recurring charge (was always [] before the key fix)"
    );
}

#[test]
fn categorize_reports_resolved_not_requested_category() {
    // Regression: agent_categorize returned the REQUESTED category and counted every
    // row as updated, even when an unknown category silently fell back to uncategorized.
    let (app, ds, _dir) = app_and_store();
    let m = today_month();
    app.dispatch_tool(
        &ds,
        "add_account",
        json!({ "name": "Checking", "type": "checking", "opening_balance": 0 }),
    )
    .unwrap()
    .unwrap();
    let added = app.dispatch_tool(&ds, "add_transaction", json!({ "amount": 5, "merchant": "X", "account": "Checking", "date": format!("{m}-10") })).unwrap().unwrap();
    let id = match added {
        AppResult::Data(v) => v["id"].as_i64(),
        _ => None,
    }
    .unwrap();

    // A bogus category with no matching rule resolves to "uncategorized".
    let res = match app
        .dispatch_tool(
            &ds,
            "categorize_transactions",
            json!({ "ids": [id], "category": "not_a_real_category" }),
        )
        .unwrap()
        .unwrap()
    {
        AppResult::Data(v) => v,
        _ => panic!("expected data"),
    };
    assert_eq!(
        res["updated"], 0,
        "no row actually landed in the bogus category"
    );
    let list = app.query(&ds, "list_transactions", json!({})).unwrap();
    let row = list["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap();
    assert_eq!(
        row["category"], "uncategorized",
        "row stays uncategorized, not falsely reported"
    );
}

#[test]
fn transfer_rows_carry_namespaced_id() {
    // Regression: transfers (separate AUTOINCREMENT table) surfaced in the txn list
    // with a bare numeric id that could collide with a fin_transactions id; the UI
    // could then update/delete the wrong row. Transfer ids are now strings ("tr:N").
    let (app, ds, _dir) = app_and_store();
    save_account(
        &app,
        &ds,
        json!({ "name": "Checking", "type": "checking", "opening_balance": 1000 }),
    );
    save_account(
        &app,
        &ds,
        json!({ "name": "Card", "type": "credit", "opening_balance": 0 }),
    );
    app.action(
        &ds,
        "add_transfer",
        json!({ "amount": 200, "from_account": "Checking", "to_account": "Card" }),
    )
    .unwrap();
    let list = app.query(&ds, "list_transactions", json!({})).unwrap();
    let transfer = list["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["type"] == "transfer")
        .unwrap();
    assert!(
        transfer["id"].is_string(),
        "transfer id must be a namespaced string, not a bare integer"
    );
    assert!(transfer["id"].as_str().unwrap().starts_with("tr:"));
    // And a transaction keeps its integer id (editable).
    assert!(list["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["type"] != "transfer")
        .all(|r| r["id"].is_i64()));
}

/// Current month as `YYYY-MM` (matches the app's `today()`), for month-scoped tests.
fn today_month() -> String {
    today()[..7].to_string()
}

// ---- phase 1: exact money, currencies, accounts by id, old data ----

#[test]
fn bad_amounts_and_dates_are_refused_on_every_path() {
    let (app, ds, _dir) = app_and_store();
    let id = app
        .action(&ds, "add_transaction", json!({ "amount": 5 }))
        .unwrap()["id"]
        .clone();
    for (action, args) in [
        ("add_transaction", json!({ "amount": "abc" })),
        ("add_transaction", json!({ "amount": 0 })),
        ("add_transaction", json!({})),
        ("add_transaction", json!({ "amount": 1.005 })),
        (
            "add_transaction",
            json!({ "amount": 5, "date": "01/12/2026" }),
        ),
        ("update_transaction", json!({ "id": id, "amount": "abc" })),
        (
            "update_transaction",
            json!({ "id": id, "date": "2026-02-30" }),
        ),
        (
            "add_transfer",
            json!({ "amount": "x", "from_account": "Cash", "to_account": "B" }),
        ),
        (
            "save_account",
            json!({ "name": "B", "opening_balance": "abc" }),
        ),
        (
            "save_account",
            json!({ "name": "B", "currency": "dollars" }),
        ),
        (
            "save_goals",
            json!({ "goals": [{ "name": "G", "target": "abc" }] }),
        ),
        (
            "save_budgets",
            json!({ "budgets": [{ "category": "dining", "limit": "abc" }] }),
        ),
        ("save_budgets", json!({})),
        (
            "save_profile",
            json!({ "currency": "USD", "monthly_income": "abc" }),
        ),
    ] {
        assert!(
            app.action(&ds, action, args.clone()).is_err(),
            "{action} accepted {args}"
        );
    }
    let rows = app.query(&ds, "list_transactions", json!({})).unwrap();
    assert_eq!(rows["rows"].as_array().unwrap().len(), 1);
    assert_eq!(rows["rows"][0]["amount"], 5.0);
    let accounts = app.query(&ds, "accounts", json!({})).unwrap();
    assert_eq!(
        accounts["accounts"].as_array().unwrap().len(),
        1,
        "a refused entry must not leave an account behind"
    );
}

#[test]
fn sums_are_exact() {
    let (app, ds, _dir) = app_and_store();
    for _ in 0..10 {
        app.action(&ds, "add_transaction", json!({ "amount": 0.1 }))
            .unwrap();
    }
    let ov = app.query(&ds, "overview", json!({})).unwrap();
    assert_eq!(ov["spent"], 1.0); // 0.9999999999999999 with floats
    assert_eq!(ov["net_worth"], -1.0);
}

#[test]
fn currencies_are_never_added_together() {
    let (app, ds, _dir) = app_and_store();
    save_account(
        &app,
        &ds,
        json!({ "name": "Dubai", "currency": "aed", "opening_balance": 1000 }),
    );
    save_account(
        &app,
        &ds,
        json!({ "name": "Kuwait", "currency": "KWD", "opening_balance": 1.5 }),
    );
    let m = today_month();
    app.action(&ds, "add_transaction", json!({ "amount": 100, "account": "Dubai", "category": "dining", "date": format!("{m}-01") })).unwrap();
    app.action(&ds, "add_transaction", json!({ "amount": 0.125, "account": "Kuwait", "category": "dining", "date": format!("{m}-01") })).unwrap();
    app.action(
        &ds,
        "save_budgets",
        json!({ "budgets": [{ "category": "dining", "limit": 500 }] }),
    )
    .unwrap();
    app.action(
        &ds,
        "save_budgets",
        json!({ "currency": "KWD", "budgets": [{ "category": "dining", "limit": 2 }] }),
    )
    .unwrap();
    app.action(
        &ds,
        "save_goals",
        json!({ "goals": [{ "name": "Trip", "account": "Kuwait", "target": 10 }] }),
    )
    .unwrap();

    let aed = app.query(&ds, "overview", json!({})).unwrap(); // the first account's currency
    assert_eq!(aed["currency"], "AED");
    assert_eq!(aed["currencies"], json!(["AED", "KWD"]));
    assert_eq!(
        (&aed["spent"], &aed["net_worth"]),
        (&json!(100.0), &json!(900.0))
    );
    assert_eq!(aed["budget_status"][0]["limit"], 500.0);
    assert_eq!(aed["goal_status"], json!([]));

    let kwd = app
        .query(&ds, "overview", json!({ "currency": "KWD" }))
        .unwrap();
    assert_eq!(
        (&kwd["spent"], &kwd["net_worth"]),
        (&json!(0.125), &json!(1.375))
    );
    assert_eq!(kwd["budget_status"][0]["limit"], 2.0);
    assert_eq!(kwd["goal_status"][0]["current"], 1.375);

    let month = app
        .query(&ds, "monthly_summary", json!({ "currency": "KWD" }))
        .unwrap();
    assert_eq!(
        (&month["total"], &month["currency"]),
        (&json!(0.125), &json!("KWD"))
    );

    assert!(app
        .action(
            &ds,
            "add_transfer",
            json!({ "amount": 5, "from_account": "Dubai", "to_account": "Kuwait" })
        )
        .is_err());
}

#[test]
fn accounts_are_saved_one_at_a_time_by_id() {
    let (app, ds, _dir) = app_and_store();
    let bank = save_account(
        &app,
        &ds,
        json!({ "name": "Bank", "type": "checking", "opening_balance": 1000 }),
    );
    let card = save_account(
        &app,
        &ds,
        json!({ "name": "Card", "type": "credit", "opening_balance": -650 }),
    );
    app.action(
        &ds,
        "add_transaction",
        json!({ "amount": 100, "account": "Bank" }),
    )
    .unwrap();

    // Renaming keeps the transactions, the opening balance, and leaves no copy behind.
    save_account(&app, &ds, json!({ "id": bank, "name": "Main bank" }));
    let list = app.query(&ds, "accounts", json!({})).unwrap()["accounts"].clone();
    assert_eq!(list.as_array().unwrap().len(), 2);
    let main = find(&list, "id", bank);
    assert_eq!(
        (&main["name"], &main["type"]),
        (&json!("Main bank"), &json!("checking"))
    );
    assert_eq!(
        (&main["opening_balance"], &main["balance"]),
        (&json!(1000.0), &json!(900.0))
    );
    assert_eq!(find(&list, "id", card)["opening_balance"], -650.0);

    // The AI changes an account by name; a balance it leaves out is kept, 0 is not.
    app.dispatch_tool(
        &ds,
        "add_account",
        json!({ "name": "Main bank", "type": "savings" }),
    )
    .unwrap()
    .unwrap();
    let list = app.query(&ds, "accounts", json!({})).unwrap()["accounts"].clone();
    assert_eq!(find(&list, "id", bank)["opening_balance"], 1000.0);
    app.dispatch_tool(
        &ds,
        "add_account",
        json!({ "name": "Main bank", "opening_balance": 0 }),
    )
    .unwrap()
    .unwrap();
    let list = app.query(&ds, "accounts", json!({})).unwrap()["accounts"].clone();
    assert_eq!(find(&list, "id", bank)["opening_balance"], 0.0);
    assert_eq!(find(&list, "id", bank)["type"], "savings");

    let refused = |action: &str, args: Value| {
        assert!(
            app.action(&ds, action, args.clone()).is_err(),
            "{action} {args}"
        )
    };
    refused("save_account", json!({ "id": card, "name": "Main bank" })); // name taken
    refused("save_account", json!({ "id": 999, "name": "X" }));
    refused("save_account", json!({ "id": bank, "currency": "AED" })); // has transactions
    refused("save_account", json!({ "id": card, "currency": "AED" })); // -650 of what?
    refused("delete_account", json!({ "id": bank })); // has transactions
    save_account(
        &app,
        &ds,
        json!({ "id": card, "name": "Card", "currency": "AED", "opening_balance": -2400 }),
    );
    app.action(&ds, "delete_account", json!({ "id": card }))
        .unwrap();
    assert_eq!(
        app.query(&ds, "accounts", json!({})).unwrap()["accounts"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn failed_saves_keep_the_old_budgets_and_goals() {
    let (app, ds, _dir) = app_and_store();
    app.action(
        &ds,
        "save_budgets",
        json!({ "budgets": [{ "category": "dining", "limit": 200 }] }),
    )
    .unwrap();
    app.action(
        &ds,
        "save_goals",
        json!({ "goals": [{ "name": "A", "target": 5 }] }),
    )
    .unwrap();
    // Make the database itself fail part-way through each save.
    ds.with_conn(|c| {
        c.execute_batch(
            "CREATE TRIGGER b BEFORE INSERT ON fin_budgets WHEN NEW.amount_minor = 666 BEGIN SELECT RAISE(ABORT, 'x'); END;
             CREATE TRIGGER g BEFORE INSERT ON fin_goals WHEN NEW.target_minor = 666 BEGIN SELECT RAISE(ABORT, 'x'); END;",
        )
    })
    .unwrap();
    assert!(app.action(&ds, "save_budgets", json!({ "budgets": [{ "category": "rent", "limit": 1 }, { "category": "other", "limit": 6.66 }] })).is_err());
    assert!(app
        .action(
            &ds,
            "save_goals",
            json!({ "goals": [{ "name": "B", "target": 1 }, { "name": "C", "target": 6.66 }] })
        )
        .is_err());
    let budgets = app.query(&ds, "budgets", json!({})).unwrap();
    assert_eq!(
        budgets["budgets"],
        json!([{ "category": "dining", "currency": "USD", "limit": 200.0 }])
    );
    let goals = app.query(&ds, "goals", json!({})).unwrap();
    assert_eq!(goals["goals"].as_array().unwrap().len(), 1);
    assert_eq!(goals["goals"][0]["name"], "A");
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

fn old_database(data: &str) -> (Arc<dyn App>, DataStore, TempDir) {
    let (app, ds, dir) = app_and_store();
    ds.with_conn(|c| c.execute_batch(&format!("{}{data}", include_str!("testdata/schema_v1.sql"))))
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
    let rows = FinanceApp::new()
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

// ---- response shapes shared with the UI mock ----

/// Replace every value by its type, and every list by its different item shapes.
fn shape(v: &Value) -> Value {
    match v {
        Value::Object(o) => o
            .iter()
            .map(|(k, v)| (k.clone(), shape(v)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
        Value::Array(a) => {
            assert!(
                !a.is_empty(),
                "fill every list, or its shape goes unchecked"
            );
            let mut shapes: Vec<Value> = Vec::new();
            for s in a.iter().map(shape) {
                if !shapes.contains(&s) {
                    shapes.push(s);
                }
            }
            shapes.into()
        }
        Value::Null => json!("null"),
        Value::Bool(_) => json!("bool"),
        Value::Number(_) => json!("number"),
        Value::String(_) => json!("string"),
    }
}

#[test]
fn a_statement_shows_exactly_its_own_transactions() {
    let (app, ds, _dir) = app_and_store();
    let bank = save_account(&app, &ds, json!({ "name": "Bank" }));
    let own = |id: &Value| {
        let rows = app
            .query(&ds, "list_transactions", json!({ "statement": id }))
            .unwrap()["rows"]
            .clone();
        let mut names: Vec<String> = rows
            .as_array()
            .unwrap()
            .iter()
            .map(|r| format!("{} {}", r["type"], r["merchant"]))
            .collect();
        names.sort();
        names
    };
    app.action(
        &ds,
        "add_transaction",
        json!({ "amount": 3, "merchant": "Typed", "account": "Bank" }),
    )
    .unwrap();
    let november = import(&ds, bank, NOVEMBER, json!({}))["statement_id"].clone();
    let held = import(&ds, bank, BROKEN, json!({}))["statement_id"].clone();
    assert_eq!(own(&november).len(), 2);
    assert_eq!(own(&held).len(), 0);
    assert_eq!(own(&json!(999)).len(), 0);

    // A row that became part of a transfer is still shown.
    let card = save_account(&app, &ds, json!({ "name": "Card", "type": "credit" }));
    import(
        &ds,
        card,
        "Date,Description,Amount\n2026-11-13,Card payment,-10.00\n",
        json!({ "unsigned_is": "out" }),
    );
    let open = app.query(&ds, "reviews", json!({})).unwrap()["matches"].clone();
    let transfer = open
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["kind"] == json!("transfer"))
        .unwrap()["id"]
        .clone();
    app.action(&ds, "confirm_matches", json!({ "ids": [transfer] }))
        .unwrap();
    assert_eq!(own(&november).len(), 2);
    assert!(own(&november).iter().any(|n| n.contains("transfer")));
}

/// `contract/fixtures/finance_queries.json` holds the real shapes; the UI test
/// `finance-shape.spec.ts` checks the mock against the same file.
#[test]
fn responses_match_the_fixture_the_mock_is_checked_against() {
    let (app, ds, _dir) = app_and_store();
    let m = today_month();
    save_account(
        &app,
        &ds,
        json!({ "name": "Bank", "type": "checking", "opening_balance": 100 }),
    );
    for month in last_n_months(&m, 4) {
        app.action(&ds, "add_transaction", json!({ "amount": 90, "merchant": "Netflix", "category": "dining", "account": "Bank", "date": format!("{month}-01") })).unwrap();
    }
    // Rent is over budget; dining's limit sits just above its spend, so it is on pace
    // to exceed on every day but the last of a month.
    app.action(
        &ds,
        "add_transaction",
        json!({ "amount": 50, "category": "rent", "account": "Bank", "date": format!("{m}-01") }),
    )
    .unwrap();
    app.action(&ds, "save_budgets", json!({ "budgets": [{ "category": "dining", "limit": 90.01 }, { "category": "rent", "limit": 10 }] })).unwrap();
    app.action(&ds, "save_goals", json!({ "goals": [{ "name": "Trip", "kind": "savings", "account": "Bank", "target": 10, "target_date": "2027-01-01" },
        { "name": "Card", "kind": "debt", "account": "Bank", "target": 10, "target_date": "2027-01-01" }] })).unwrap();
    app.action(
        &ds,
        "add_transfer",
        json!({ "amount": 1, "from_account": "Bank", "to_account": "Cash" }),
    )
    .unwrap();

    let bank = app.query(&ds, "accounts", json!({})).unwrap()["accounts"][0]["id"]
        .as_i64()
        .unwrap();
    let mut held = import(&ds, bank, BROKEN, json!({}));
    let asks = import(
        &ds,
        bank,
        "Date,Description,Amount,Balance\n01/10/2026,Tea,-5.25,9.00\n02/10/2026,Tea,-5.25,3.75\n",
        json!({}),
    );

    held["asks"] = asks["asks"].clone(); // empty when held, so its shape would go unchecked

    // Two unconnected statements, a typed copy of a row, a rate and a refund.
    app.action(
        &ds,
        "add_transaction",
        json!({ "amount": 10, "merchant": "Netflix", "account": "Bank", "date": "2026-11-13" }),
    )
    .unwrap();
    import(&ds, bank, NOVEMBER, json!({}));
    import(
        &ds,
        bank,
        &NOVEMBER
            .replace("100.00", "200.00")
            .replace(",90.00", ",190.00")
            .replace("140.00", "240.00")
            .replace("/11/", "/09/"),
        json!({}),
    );
    save_account(
        &app,
        &ds,
        json!({ "name": "Mumbai", "type": "credit", "currency": "INR" }),
    );
    app.action(
        &ds,
        "add_transaction",
        json!({ "type": "income", "amount": 5, "account": "Mumbai" }),
    )
    .unwrap();
    app.action(&ds, "save_rate", json!({ "from": "INR", "rate": 0.012 }))
        .unwrap();

    let mut overview = app.query(&ds, "overview", json!({})).unwrap();
    if overview["pace_warnings"] == json!([]) {
        overview["pace_warnings"] =
            json!([{ "category": "", "limit": 0, "spent": 0, "projected": 0 }]);
    }
    let got = json!({
        "accounts": app.query(&ds, "accounts", json!({})).unwrap(),
        "list_transactions": app.query(&ds, "list_transactions", json!({})).unwrap(),
        "monthly_summary": app.query(&ds, "monthly_summary", json!({})).unwrap(),
        "overview": overview,
        "reviews": app.query(&ds, "reviews", json!({})).unwrap(),
        "statements": app.query(&ds, "statements", json!({})).unwrap(),
        "statement": app.query(&ds, "statement", json!({ "id": held["statement_id"] })).unwrap(),
        "import_held": held,
        "import_asks": asks,
        "import_refused": import(&ds, bank, "", json!({})),
        "changes": app.query(&ds, "changes", json!({})).unwrap(),
        "undone": app.action(&ds, "undo", json!({ "id": app.query(&ds, "changes", json!({})).unwrap()["changes"][0]["id"] })).unwrap(),
    });
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../contract/fixtures/finance_queries.json");
    let fixture: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(shape(&got), shape(&fixture["response"]), "{:#}", got);
}
