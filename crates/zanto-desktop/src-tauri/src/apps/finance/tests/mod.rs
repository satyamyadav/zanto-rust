//! Tests of the finance app, by the file they test. Shared helpers are here;
//! their amounts are minor units.

use super::matching::tests::{act, found, reviews, Finance};
use super::*;
use tempfile::TempDir;
use zanto_core::data::DataStore;
use zanto_core::rusqlite::params;

mod accounts;
mod balance_check;
mod balances;
mod categories;
mod import;
mod ledger;
mod overview;
mod plans;
mod scans;
mod schema;
mod shapes;
mod speed;
mod statements;

pub(crate) fn app_and_store() -> (FinanceApp, DataStore, TempDir) {
    let dir = TempDir::new().unwrap();
    let ds = DataStore::open_at(&dir.path().join("test.db"), "/ws").unwrap();
    (FinanceApp::default(), ds, dir)
}

/// A checking account in USD, if `args` doesn't say something else.
pub(crate) fn save_account(app: &FinanceApp, ds: &DataStore, args: Value) -> i64 {
    let mut all = json!({ "type": "checking", "currency": "USD" });
    for (key, value) in args.as_object().unwrap() {
        all[key] = value.clone();
    }
    app.action(ds, "save_account", all).unwrap()["id"]
        .as_i64()
        .unwrap()
}

/// A typed payment: below 0 is money out.
pub(super) fn typed(f: &Finance, account: i64, date: &str, name: &str, amount: f64) -> Value {
    let direction = if amount < 0.0 { "out" } else { "in" };
    let args = json!({ "accountId": account, "direction": direction, "name": name, "amount": amount.abs(), "date": date });
    act(f, "add_transaction", args)["id"].clone()
}

/// All balances of a currency together.
pub(super) fn worth(f: &Finance, currency: &str) -> f64 {
    let accounts = ask(f, "accounts", json!({}));
    find(&accounts["totals"], "currency", currency)["amount"]
        .as_f64()
        .unwrap()
}

pub(super) fn ask(f: &Finance, query: &str, args: Value) -> Value {
    f.0.query(&f.1, query, args).unwrap()
}

/// Money in minor units, to compare and add without floats.
fn minor(v: &Value) -> i64 {
    amount_from_json(v, 2).unwrap()
}

fn refused(f: &Finance, action: &str, args: Value) -> String {
    f.0.action(&f.1, action, args).unwrap_err()
}

/// `n` days ago, or later if below 0.
fn days_ago(f: &Finance, n: i64) -> String {
    f.1.with_conn(|c| {
        c.query_row(
            "SELECT date(?1, ?2)",
            params![today(), format!("{} days", -n)],
            |r| r.get(0),
        )
    })
    .unwrap()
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

/// Import made-up CSV text into the account `account_id`. In the answer, the fields of `result`
/// and `imported` are next to the others.
pub(super) fn import(ds: &DataStore, account_id: i64, text: &str, choices: Value) -> Value {
    import_with(
        ds,
        text,
        json!({ "accountId": account_id, "choices": choices }),
    )
}

fn import_with(ds: &DataStore, text: &str, args: Value) -> Value {
    let known = known(ds, &args).unwrap();
    let file = StatementFile::read("made-up.csv", text.as_bytes(), None, &known);
    // The preview must promise exactly what the import does.
    let preview = preview_statement(ds, &file, &args).unwrap();
    let mut done = import_statement(ds, &file, &args, "user").unwrap();
    let mut flat = done.clone();
    if let Some(imported) = done.as_object_mut().unwrap().remove("imported") {
        // A file with an open question is not imported.
        assert_eq!(imported.is_object(), done["result"].is_object());
        for part in [&done["result"], &imported] {
            for (key, value) in part.as_object().into_iter().flatten() {
                flat[key] = value.clone();
            }
        }
    }
    assert_eq!(preview, done);
    flat
}

pub(super) const NOVEMBER: &str = "Opening balance,100.00\nDate,Description,Debit,Credit,Balance\n13/11/2026,Netflix,10.00,,90.00\n30/11/2026,Pay,,50.00,140.00\n";

pub(super) const DECEMBER: &str = "Date,Description,Debit,Credit,Balance\n01/12/2026,Coffee,4.50,,135.50\n01/12/2026,Coffee,4.50,,131.00\n14/12/2026,Rent,31.00,,100.00\n";

/// The coffee on line 3 was misread as 4.00.
pub(super) const BROKEN: &str = "Opening balance,140.00\nDate,Description,Debit,Credit,Balance\n13/12/2026,Coffee,4.50,,135.50\n14/12/2026,Coffee,4.00,,131.00\n";

pub(super) fn balance(app: &FinanceApp, ds: &DataStore, name: &str) -> f64 {
    let accounts = app.query(ds, "accounts", json!({})).unwrap();
    find(&accounts["accounts"], "name", name)["balance"]
        .as_f64()
        .unwrap()
}

fn row_count(app: &FinanceApp, ds: &DataStore) -> i64 {
    let args = json!({ "filter": {}, "offset": 0, "limit": 0 });
    app.query(ds, "transactions", args).unwrap()["total"]
        .as_i64()
        .unwrap()
}
