//! Finance: accounts, transactions, budgets, goals and imported statements.
//! Every total is computed here, never in the window.
//!
//! Storage (W5): typed SQLite `fin_*` tables (see `schema.rs`), not the schemaless
//! JSON `DataStore`. Money is exact: whole minor units everywhere, turned into
//! ordinary numbers only in the JSON sent to the window (see `money.rs`).
//! Every total is for one currency.

use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use zanto_core::data::{DataStore, Query};
use zanto_core::rusqlite::{self, params, Connection, OptionalExtension};
use zanto_core::session::{format_ts_display, unix_now_pub};

mod accounts;
mod aggregate;
mod categories;
mod import;
mod ledger;
mod matching;
mod money;
mod overview;
mod plans;
mod schema;
mod settings;
mod statement;
mod undo;

use accounts::*;
use aggregate::*;
use categories::*;
pub use import::{compare, describe};
pub(crate) use import::{import_statement, preview_statement, StatementFile};
use ledger::*;
use money::{amount_from_json, currency_code, decimals, to_major, valid_date};
use plans::*;

#[derive(Default)]
pub struct FinanceApp {
    /// Set once the typed schema has been ensured this process (see `ensure_store`).
    migrated: AtomicBool,
}

impl FinanceApp {
    /// Ensure the typed `fin_*` schema exists + default categories are seeded for
    /// this workspace. The per-process `migrated` flag short-circuits the (idempotent)
    /// DDL after the first finance access; the seed itself is idempotent too.
    fn ensure_store(&self, data: &DataStore) -> Result<(), String> {
        if self.migrated.load(Ordering::Acquire) {
            return Ok(());
        }
        ensure(data)?;
        self.migrated.store(true, Ordering::Release);
        Ok(())
    }

    /// How an operation is called in the list of changes.
    fn label(&self, data: &DataStore, name: &str, args: &Value) -> String {
        let given = |key: &str| text(args, key).unwrap_or("").to_string();
        let one = || {
            id_arg(args)
                .and_then(|id| self.stored(data, id))
                .map_or_else(|_| "a transaction".to_string(), |t| short(&t))
        };
        let many = || args["ids"].as_array().map_or(0, |a| a.len());
        match name {
            "add_transaction" => format!("Added {} {}", given("merchant"), args["amount"]),
            "update_transaction" => format!("Changed {}", one()),
            "delete_transaction" => format!("Deleted {}", one()),
            "categorize_transactions" => format!(
                "Set the category {} on {} transactions",
                given("category"),
                many()
            ),
            "save_account" => format!("Saved the account {}", given("name")),
            "delete_account" => "Deleted an account".to_string(),
            "add_transfer" => format!("Added a transfer to {}", given("to_account")),
            "save_budgets" => "Changed budgets".to_string(),
            "save_goals" => "Changed goals".to_string(),
            "save_category_rule" => {
                format!("Added a rule for {}", given("merchant_contains"))
            }
            "delete_category_rule" => "Deleted a category rule".to_string(),
            "save_profile" => "Changed the profile".to_string(),
            "save_rate" => format!("Changed the rate of {}", given("from")),
            "fix_statement_row" | "add_statement_row" => "Corrected a held statement".to_string(),
            "finish_statement" => "Added a held statement".to_string(),
            "discard_statement" => "Discarded a held statement".to_string(),
            "use_statement_opening" => "Changed an opening balance".to_string(),
            "confirm_matches" => "Confirmed a match".to_string(),
            "reject_matches" => "Rejected a match".to_string(),
            other => other.replace('_', " "),
        }
    }

    fn run_action(&self, data: &DataStore, name: &str, args: Value) -> Result<Value, String> {
        match name {
            "add_transaction" => self.do_add_transaction(data, args),
            "update_transaction" => self.do_update_transaction(data, args),
            "delete_transaction" => self.do_delete_transaction(data, args),
            "save_profile" => self.do_save_profile(data, args),
            "save_widgets" => self.do_save_widgets(data, args),
            "save_category_rule" => self.do_save_category_rule(data, args),
            "delete_category_rule" => self.do_delete_category_rule(data, args),
            "save_budgets" => self.do_save_budgets(data, args),
            "fix_statement_row" => import::fix_row(data, &args),
            "add_statement_row" => import::add_row(data, &args),
            "finish_statement" => import::finish(data, &args),
            "discard_statement" => import::discard(data, &args),
            "use_statement_opening" => import::use_opening(data, &args),
            "confirm_matches" => matching::confirm(data, &args),
            "reject_matches" => matching::reject(data, &args),
            "save_rate" => self.do_save_rate(data, args),
            "save_account" => self.do_save_account(data, args),
            "delete_account" => self.do_delete_account(data, args),
            "add_transfer" => self.do_add_transfer(data, args),
            "save_goals" => self.do_save_goals(data, args),
            "categorize_transactions" => self.do_categorize(data, args),
            "migrate_transactions" => {
                // No-op since W5: storage is typed from the first write, so there is
                // nothing to backfill. Kept for action-name compatibility.
                self.ensure_store(data)?;
                Ok(json!({ "migrated": 0 }))
            }
            other => Err(format!("unknown action: {other}")),
        }
    }

    pub fn query(&self, data: &DataStore, name: &str, args: Value) -> Result<Value, String> {
        match name {
            "list_transactions" => self.compute_transactions(data, args),
            "monthly_summary" => self.compute_monthly_summary(data, args),
            "overview" => self.compute_overview(data, &args),
            "profile" => self.get_profile(data),
            "widgets" => self.get_widgets(data),
            "budgets" => self.get_budgets(data),
            "recurring" => self.compute_recurring(data, &args),
            "trends" => self.compute_trends(data, &args),
            "forecast" => self.compute_forecast(data, &args),
            "accounts" => self.get_accounts(data),
            "goals" => self.get_goals(data),
            "statements" => import::list_statements(data),
            "statement" => import::get_statement(data, &args),
            "reviews" => matching::list_reviews(data),
            "changes" => undo::list_changes(data),
            "category_rules" => self
                .get_category_rules(data)
                .map(|rules| json!({ "rules": rules })),
            // The category list (for the UI's category pickers). Returns a bare
            // JSON array of names — what FinanceV1's `categories` query expects.
            "categories" => Ok(Value::Array(
                self.profile_categories(data)
                    .into_iter()
                    .map(Value::String)
                    .collect(),
            )),
            other => Err(format!("unknown query: {other}")),
        }
    }

    pub fn action(&self, data: &DataStore, name: &str, args: Value) -> Result<Value, String> {
        if name == "undo" {
            return undo::undo(data, &args);
        }
        let label = self.label(data, name, &args);
        undo::recorded(data, "user", &label, || self.run_action(data, name, args))?
    }
}

/// Create the tables and default categories if missing.
fn ensure(data: &DataStore) -> Result<(), String> {
    let ws = data.workspace().to_string();
    sql(data, |c| {
        schema::ensure_schema(c)?;
        undo::ensure_triggers(c)?;
        schema::seed_default_categories(c, &ws)
    })
}

/// Run SQL on the shared connection, with the error as text.
fn sql<T>(
    data: &DataStore,
    f: impl FnOnce(&Connection) -> rusqlite::Result<T>,
) -> Result<T, String> {
    data.with_conn(f).map_err(|e| e.to_string())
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

/// An amount whose sign doesn't matter (the type carries it), but which can't be 0.
fn positive_amount(args: &Value, key: &str, currency: &str) -> Result<i64, String> {
    match amount_from_json(&args[key], decimals(currency))?.abs() {
        0 => Err("the amount must be more than 0".to_string()),
        minor => Ok(minor),
    }
}

fn date_or_today(args: &Value) -> Result<String, String> {
    text(args, "date").map_or_else(|| Ok(today()), valid_date)
}

/// Today's date as `YYYY-MM-DD` (from the core's display formatter).
fn today() -> String {
    format_ts_display(unix_now_pub())[..10].to_string()
}

#[cfg(test)]
mod tests;
