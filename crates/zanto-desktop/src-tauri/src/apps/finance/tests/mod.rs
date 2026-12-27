//! Tests of the finance app, by the file they test. Shared helpers are here;
//! their amounts are minor units.

use super::*;
use crate::app::App;
use std::sync::Arc;
use tempfile::TempDir;
use zanto_core::data::DataStore;
use zanto_core::rusqlite::params;

mod accounts;
mod assistant;
mod categories;
mod import;
mod ledger;
mod overview;
mod plans;
mod schema;
mod settings;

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

/// Current month as `YYYY-MM` (matches the app's `today()`), for month-scoped tests.
fn today_month() -> String {
    today()[..7].to_string()
}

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
