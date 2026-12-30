//! Finance: accounts, transactions, budgets, goals and imported statements.
//! Every total is computed here, never in the window.
//!
//! Money is exact: whole minor units everywhere, turned into ordinary numbers only in the
//! JSON sent to the window (see `money.rs`). Names and shapes are those of `src/lib/ipc.ts`.
//! Every total is for one currency.

use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use zanto_core::data::DataStore;
use zanto_core::rusqlite::{self, params, Connection, OptionalExtension};
use zanto_core::store::OpenError;
use zanto_core::time::{format_ts_display, unix_now};

mod accounts;
pub mod assistant;
mod categories;
#[cfg(test)]
mod cpu_time;
mod import;
mod ledger;
mod matching;
mod money;
mod overview;
mod plans;
mod quality;
mod scan_marks;
mod schema;
mod statement;
mod statements;
mod subscriptions;
mod undo;

use accounts::*;
use categories::*;
pub use import::{compare, describe};
pub(crate) use import::{import_statement, known, preview_statement, Known, StatementFile};
use ledger::*;
use money::*;
use overview::overview;
use plans::*;
use quality::*;
use statements::*;
use subscriptions::*;

#[derive(Default)]
pub struct FinanceApp {}

impl FinanceApp {
    pub fn query(&self, data: &DataStore, name: &str, args: Value) -> Result<Value, String> {
        ensure(data)?;
        check_types(&args)?;
        let args = &args;
        in_one_go(data, |c, ws| match name {
            "transactions" => transactions(c, ws, args),
            "overview" => overview(c, ws, args),
            "accounts" => accounts(c, ws, args),
            "budgets" => budgets(c, ws, args),
            "goals" => goals(c, ws),
            "categories" => categories(c, ws),
            "rules" => rules(c, ws),
            "subscriptions" => subscriptions(c, ws),
            "statements" => import::list_statements(c, ws),
            "statement" => import::get_statement(c, ws, args),
            "scan_page" => import::scan_page(c, ws, args),
            "reviews" => matching::list_reviews(c, ws),
            "changes" => undo::changes(c, ws),
            "money_settings" => money_settings(c, ws),
            other => Err(format!("unknown query: {other}").into()),
        })
    }

    /// Each one happens completely or not at all, and can be undone: `change` is its id for
    /// `undo`, or null if nothing changed.
    pub fn action(&self, data: &DataStore, name: &str, args: Value) -> Result<Value, String> {
        ensure(data)?;
        check_types(&args)?;
        if name == "undo" {
            return undo::undo(data, &args);
        }
        let label = in_one_go(data, |c, ws| Ok(label(c, ws, name, &args)?))?;
        let (change, out) = undo::recorded(data, "user", &label, || run(data, name, &args))?;
        let mut out = out?;
        out["change"] = json!(change);
        Ok(out)
    }
}

fn run(data: &DataStore, name: &str, args: &Value) -> Result<Value, String> {
    in_one_go(data, |c, ws| match name {
        "add_transaction" => ledger::add(c, ws, args),
        "update_transaction" => ledger::update(c, ws, args),
        "delete_transactions" => ledger::delete(c, ws, args),
        "set_category" => set_category(c, ws, args),
        "set_excluded" => set_excluded(c, ws, args),
        "link_transfer" => link_transfer(c, ws, args),
        "unlink_transfer" => unlink_transfer(c, ws, args),
        "save_account" => save_account(c, ws, args),
        "close_account" => close_account(c, ws, args, true),
        "reopen_account" => close_account(c, ws, args, false),
        "delete_account" => delete_account(c, ws, args),
        "use_statement_balance" => use_statement_balance(c, ws, args),
        "save_rate" => save_rate(c, ws, args),
        "save_money_settings" => save_money_settings(c, ws, args),
        "save_budget" => save_budget(c, ws, args),
        "delete_budget" => delete_row(c, ws, "fin_budgets", "budget", args),
        "save_goal" => save_goal(c, ws, args),
        "delete_goal" => delete_row(c, ws, "fin_goals", "goal", args),
        "save_category" => save_category(c, ws, args),
        "merge_category" => merge_category(c, ws, args),
        "delete_category" => delete_category(c, ws, args),
        "save_rule" => save_rule(c, ws, args),
        "delete_rule" => delete_row(c, ws, "fin_category_rules", "rule", args),
        "fix_statement_row" => import::fix_row(c, ws, args),
        "add_statement_row" => import::add_row(c, ws, args),
        "confirm_statement_row" => import::confirm_row(c, ws, args),
        "confirm_statement_balance" => import::confirm_balance(c, ws, args),
        "finish_statement" => import::finish(c, ws, args),
        "discard_statement" => import::discard(c, ws, args),
        "confirm_matches" => matching::confirm(c, ws, args),
        "reject_matches" => matching::reject(c, ws, args),
        "remove_typed" => matching::remove_typed(c, ws, args),
        "remove_statement" => remove_statement(c, ws, args),
        "mark_checked" => mark_checked(c, ws, args),
        "forget_layout" => forget_layout(c, ws, args),
        "dismiss" => quality::dismiss(c, ws, args),
        other => Err(format!("unknown action: {other}").into()),
    })
}

/// How an action is called in the list of changes. It runs before the action, so that what is
/// deleted still has a name.
fn label(c: &Connection, ws: &str, name: &str, args: &Value) -> rusqlite::Result<String> {
    let given = |key: &str| text(args, key).unwrap_or("").to_string();
    let named = |select: &str, key: &str| {
        c.query_row(select, [args[key].as_i64()], |r| r.get::<_, String>(0))
            .optional()
            .map(Option::unwrap_or_default)
    };
    let account = |key: &str| named("SELECT name FROM fin_accounts WHERE id = ?1", key);
    let category = |key: &str| named("SELECT name FROM fin_categories WHERE id = ?1", key);
    let file = || named("SELECT file_name FROM fin_statements WHERE id = ?1", "id");
    let ids = ids_arg(args)
        .or_else(|_| id_arg(args).map(|id| vec![id]))
        .unwrap_or_default();
    let payments = || -> rusqlite::Result<String> {
        Ok(match by_ids(c, ws, &ids)?.as_slice() {
            [p] => format!(
                "{} {}",
                p.name,
                plain_amount(p.amount, decimals(&p.currency))
            )
            .trim()
            .to_string(),
            all => format!("{} payments", all.len()),
        })
    };
    Ok(match name {
        "add_transaction" => format!("Added {} {}", given("name"), args["amount"]),
        "update_transaction" => format!("Changed {}", payments()?),
        "delete_transactions" => format!("Deleted {}", payments()?),
        "set_category" if args["category"].is_null() => {
            format!("Took the category off {}", payments()?)
        }
        "set_category" => format!("Set the category {} on {}", given("category"), payments()?),
        "set_excluded" if args["value"].is_null() => format!("Counted {} again", payments()?),
        "set_excluded" => format!("Stopped counting {}", payments()?),
        "link_transfer" => format!("Made a transfer of {}", payments()?),
        "unlink_transfer" => format!("Unlinked the transfer {}", payments()?),
        "save_account" => format!("Saved the account {}", given("name")),
        "close_account" => format!("Closed the account {}", account("id")?),
        "reopen_account" => format!("Reopened the account {}", account("id")?),
        "delete_account" => format!("Deleted the account {}", account("id")?),
        "use_statement_balance" => {
            format!(
                "Took the balance of {} from its statement",
                account("accountId")?
            )
        }
        "save_rate" => format!("Changed the rate of {}", given("from")),
        "save_money_settings" => "Changed the money settings".to_string(),
        "save_budget" => format!("Saved the budget for {}", given("category")),
        "delete_budget" => "Deleted a budget".to_string(),
        "save_goal" => format!("Saved the goal {}", given("name")),
        "delete_goal" => "Deleted a goal".to_string(),
        "save_category" => format!("Saved the category {}", given("name")),
        "merge_category" => format!("Merged {} into {}", category("id")?, category("intoId")?),
        "delete_category" => format!("Deleted the category {}", category("id")?),
        "save_rule" => format!("Saved the rule for {}", given("contains")),
        "delete_rule" => "Deleted a rule".to_string(),
        "remove_statement" => {
            let removed = removal(c, args["id"].as_i64().unwrap_or(0))?["removed"].clone();
            format!("Removed {} with {removed} payments", file()?)
        }
        "mark_checked" => format!("Checked the rows of {}", file()?),
        "forget_layout" => "Forgot how a file is read".to_string(),
        "dismiss" => match given("kind").as_str() {
            "balance" => "Kept the typed balance",
            "gap" => "Closed a warning about a missing statement",
            "bill" => "Added a monthly bill",
            _ => "Took away a subscription",
        }
        .to_string(),
        "fix_statement_row" | "add_statement_row" => "Corrected a held statement".to_string(),
        "confirm_statement_row" => "Confirmed a scanned payment".to_string(),
        "confirm_statement_balance" => "Confirmed a scanned balance".to_string(),
        "finish_statement" => format!("Added the payments of {}", file()?),
        "discard_statement" => format!("Discarded {}", file()?),
        "confirm_matches" => "Confirmed a match".to_string(),
        "reject_matches" => "Rejected a match".to_string(),
        "remove_typed" => "Removed a typed payment".to_string(),
        other => other.replace('_', " "),
    })
}

/// The payments of `filter` as a CSV file, and how to name it.
pub(crate) fn export(data: &DataStore, filter: &Value) -> Result<(String, String), String> {
    ensure(data)?;
    let csv = in_one_go(data, |c, ws| {
        to_csv(c, ws, &filter_arg(&json!({ "filter": filter }))?)
    })?;
    Ok((format!("zanto-payments-{}.csv", today()), csv))
}

/// Whether only a newer zanto can read the finance tables of this file.
pub(crate) fn is_newer(c: &Connection) -> rusqlite::Result<bool> {
    schema::is_newer(c)
}

/// Get the finance tables ready. Nothing was changed if it fails.
pub(crate) fn open(data: &DataStore) -> Result<(), OpenError> {
    data.with_conn(|c| Ok(schema::prepare(c, data.workspace())))
        .map_err(|e| OpenError::Damaged(e.to_string()))?
}

fn ensure(data: &DataStore) -> Result<(), String> {
    open(data).map_err(|e| match e {
        OpenError::Newer => "Your data was saved by a newer zanto. Please update.".to_string(),
        e => e.to_string(),
    })
}

/// Run SQL on the shared connection, with the error as text.
fn sql<T>(
    data: &DataStore,
    f: impl FnOnce(&Connection) -> rusqlite::Result<T>,
) -> Result<T, String> {
    data.with_conn(f).map_err(|e| e.to_string())
}

/// Why something can't be done, for the user.
struct Fail(String);

type Res<T> = Result<T, Fail>;

impl From<String> for Fail {
    fn from(text: String) -> Self {
        Self(text)
    }
}

impl From<&str> for Fail {
    fn from(text: &str) -> Self {
        Self(text.to_string())
    }
}

impl From<rusqlite::Error> for Fail {
    fn from(e: rusqlite::Error) -> Self {
        Self(e.to_string())
    }
}

/// Run `f` in one transaction: all of it, or nothing if it fails.
fn in_one_go<T>(
    data: &DataStore,
    f: impl FnOnce(&Connection, &str) -> Res<T>,
) -> Result<T, String> {
    let ws = data.workspace().to_string();
    sql(data, |c| {
        let tx = c.unchecked_transaction()?;
        let out = f(&tx, &ws);
        if out.is_ok() {
            tx.commit()?;
        }
        Ok(out)
    })?
    .map_err(|e| e.0)
}

fn missing(what: &str, id: i64) -> Fail {
    Fail(format!("There is no {what} with the id {id}."))
}

fn delete_row(c: &Connection, ws: &str, table: &str, what: &str, args: &Value) -> Res<Value> {
    let id = id_arg(args)?;
    match c.execute(
        &format!("DELETE FROM {table} WHERE id = ?1 AND workspace = ?2"),
        params![id, ws],
    )? {
        0 => Err(missing(what, id)),
        _ => Ok(json!({})),
    }
}

/// Refuse arguments of the wrong type, for all queries and actions: otherwise `category: 5`
/// would be read as no category. Null is like left out. `ids` and `filter` have their own check.
fn check_types(args: &Value) -> Result<(), String> {
    for (key, value) in args.as_object().into_iter().flatten() {
        let fits = match key.as_str() {
            _ if value.is_null() => true,
            "id" | "accountId" | "otherId" | "intoId" | "after" => value.is_i64(),
            "amount" | "otherAmount" | "rate" | "limit" | "target" | "monthlyIncome" => {
                value.is_number()
            }
            "outside" | "alsoOlder" | "ignored" | "accept" => value.is_boolean(),
            "set" | "balance" => {
                check_types(value)?;
                value.is_object()
            }
            "name" | "note" | "description" | "date" | "targetDate" | "month" | "on"
            | "direction" | "category" | "currency" | "from" | "type" | "kind" | "value"
            | "contains" | "key" => value.is_string(),
            _ => true,
        };
        if !fits {
            return Err(format!("`{key}` has the wrong type."));
        }
    }
    Ok(())
}

/// A non-empty text argument, trimmed.
fn text<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn list<'a>(args: &'a Value, key: &str) -> Result<&'a Vec<Value>, String> {
    args.get(key)
        .and_then(|v| v.as_array())
        .ok_or_else(|| format!("`{key}` must be a list"))
}

fn id_arg(args: &Value) -> Result<i64, String> {
    args.get("id")
        .and_then(|v| v.as_i64())
        .ok_or_else(|| "an integer `id` is required".to_string())
}

fn ids_arg(args: &Value) -> Result<Vec<i64>, String> {
    let ids = list(args, "ids")?.iter().map(Value::as_i64);
    ids.collect::<Option<_>>()
        .ok_or_else(|| "`ids` must be a list of integers".to_string())
}

/// An amount whose sign doesn't matter (the type carries it), but which can't be 0.
fn positive_amount(args: &Value, key: &str, currency: &str) -> Result<i64, String> {
    match amount_from_json(&args[key], decimals(currency))?.abs() {
        0 => Err("The amount must be more than 0.".to_string()),
        minor => Ok(minor),
    }
}

/// Today's date as `YYYY-MM-DD` (from the core's display formatter).
pub(crate) fn today() -> String {
    format_ts_display(unix_now())[..10].to_string()
}

#[cfg(test)]
pub(crate) mod tests;
