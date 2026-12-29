//! The finance tables (`fin_*`) and their versions. They are in the same file as the
//! chats, which have a version of their own (`zanto_core::store`).
//!
//! Version 0 is v1.0.0-beta.3, version 1 had no number, `fin_schema` holds it since.
//! Rows belong to a `workspace`; there is only one today.

use super::*;
use rusqlite::{Transaction, TransactionBehavior};
use std::path::Path;
use zanto_core::store::copy_database;

const VERSION: i64 = 5;

/// Money is whole numbers in the account currency's smallest unit. The other versions follow.
const VERSION_1: &str = "
CREATE TABLE fin_categories (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace  TEXT NOT NULL,
    parent_id  INTEGER REFERENCES fin_categories(id),
    name       TEXT NOT NULL,
    type       TEXT NOT NULL CHECK(type IN ('income','expense')),
    UNIQUE(workspace, name)
);

CREATE TABLE fin_accounts (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace     TEXT NOT NULL,
    name          TEXT NOT NULL,
    type          TEXT NOT NULL CHECK(type IN ('checking','savings','credit','cash','investment')),
    currency      TEXT NOT NULL,
    opening_minor INTEGER NOT NULL DEFAULT 0,
    opening_date  TEXT,
    UNIQUE(workspace, name)
);

-- A transfer is two fin_transactions rows, one out and one in, sharing transfer_id.
CREATE TABLE fin_transfers (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace     TEXT NOT NULL,
    transfer_date TEXT NOT NULL CHECK(transfer_date IS date(transfer_date))
);

CREATE TABLE fin_transactions (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace        TEXT NOT NULL,
    account_id       INTEGER NOT NULL REFERENCES fin_accounts(id),
    category_id      INTEGER REFERENCES fin_categories(id),
    transfer_id      INTEGER REFERENCES fin_transfers(id),
    amount_minor     INTEGER NOT NULL CHECK(typeof(amount_minor) = 'integer' AND amount_minor > 0),
    direction        TEXT NOT NULL CHECK(direction IN ('in','out')),
    merchant         TEXT NOT NULL DEFAULT '',
    notes            TEXT NOT NULL DEFAULT '',
    transaction_date TEXT NOT NULL CHECK(transaction_date IS date(transaction_date)),
    source           TEXT NOT NULL DEFAULT 'manual' CHECK(source IN ('manual','import')),
    created_at       INTEGER NOT NULL
);
CREATE INDEX idx_fin_txn_ws_date  ON fin_transactions(workspace, transaction_date);
CREATE INDEX idx_fin_txn_account  ON fin_transactions(account_id);
CREATE INDEX idx_fin_txn_category ON fin_transactions(category_id);
CREATE UNIQUE INDEX idx_fin_txn_transfer
    ON fin_transactions(transfer_id, direction) WHERE transfer_id IS NOT NULL;

-- An imported file. A held one's rows are not in fin_transactions.
CREATE TABLE fin_statements (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace     TEXT NOT NULL,
    account_id    INTEGER NOT NULL REFERENCES fin_accounts(id),
    file_name     TEXT NOT NULL,
    file_sha256   TEXT NOT NULL,
    period_start  TEXT NOT NULL CHECK(period_start IS date(period_start)),
    period_end    TEXT NOT NULL CHECK(period_end IS date(period_end)),
    opening_minor INTEGER,
    closing_minor INTEGER,
    status        TEXT NOT NULL CHECK(status IN ('verified','unverified','held','accepted')),
    created_at    INTEGER NOT NULL,
    UNIQUE(workspace, file_sha256)
);
CREATE INDEX idx_fin_stmt_account ON fin_statements(account_id);

-- What the file says never changes; the user's corrections are in the fixed_* columns.
CREATE TABLE fin_statement_rows (
    id                 INTEGER PRIMARY KEY AUTOINCREMENT,
    statement_id       INTEGER NOT NULL REFERENCES fin_statements(id) ON DELETE CASCADE,
    position           INTEGER NOT NULL,
    page               INTEGER NOT NULL,
    line               INTEGER NOT NULL,
    raw_json           TEXT, -- NULL: added by the user
    row_date           TEXT NOT NULL CHECK(row_date IS date(row_date)),
    description        TEXT NOT NULL,
    reference          TEXT NOT NULL DEFAULT '',
    category           TEXT NOT NULL DEFAULT '',
    amount_minor       INTEGER NOT NULL CHECK(typeof(amount_minor) = 'integer' AND amount_minor > 0),
    direction          TEXT CHECK(direction IN ('in','out')),
    balance_minor      INTEGER,
    fixed_date         TEXT CHECK(fixed_date IS date(fixed_date)),
    fixed_description  TEXT,
    fixed_amount_minor INTEGER CHECK(fixed_amount_minor > 0),
    fixed_direction    TEXT CHECK(fixed_direction IN ('in','out')),
    ignored            INTEGER NOT NULL DEFAULT 0,
    transaction_id     INTEGER REFERENCES fin_transactions(id) ON DELETE SET NULL
);
CREATE INDEX idx_fin_row_statement   ON fin_statement_rows(statement_id, position);
CREATE INDEX idx_fin_row_transaction ON fin_statement_rows(transaction_id);

-- How one account's files of one layout are read.
CREATE TABLE fin_layouts (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id   INTEGER NOT NULL REFERENCES fin_accounts(id) ON DELETE CASCADE,
    fingerprint  TEXT NOT NULL,
    choices_json TEXT NOT NULL,
    UNIQUE(account_id, fingerprint)
);

-- Two entries that may be one ('same', older first), or a transfer (out, in). A confirmed
-- one is not kept: the entries are merged, or share a transfer_id.
CREATE TABLE fin_matches (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace TEXT NOT NULL,
    kind      TEXT NOT NULL CHECK(kind IN ('same','transfer')),
    status    TEXT NOT NULL CHECK(status IN ('suggested','rejected')),
    first_id  INTEGER NOT NULL REFERENCES fin_transactions(id) ON DELETE CASCADE,
    second_id INTEGER NOT NULL REFERENCES fin_transactions(id) ON DELETE CASCADE,
    reason    TEXT NOT NULL,
    UNIQUE(kind, first_id, second_id)
);
CREATE INDEX idx_fin_match_first  ON fin_matches(first_id);
CREATE INDEX idx_fin_match_second ON fin_matches(second_id);

-- Typed by the user: 1 unit of from_currency is rate_e8 / 100,000,000 of to_currency.
CREATE TABLE fin_rates (
    workspace     TEXT NOT NULL,
    from_currency TEXT NOT NULL,
    to_currency   TEXT NOT NULL,
    rate_e8       INTEGER NOT NULL CHECK(rate_e8 > 0),
    rate_date     TEXT NOT NULL,
    PRIMARY KEY(workspace, from_currency, to_currency)
);

-- What the user or the AI did, and each row it changed, for undo (`undo.rs`).
CREATE TABLE fin_operations (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace  TEXT NOT NULL,
    label      TEXT NOT NULL,
    made_by    TEXT NOT NULL CHECK(made_by IN ('user','ai')),
    created_at INTEGER NOT NULL
);
CREATE TABLE fin_changes (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    operation_id INTEGER NOT NULL REFERENCES fin_operations(id) ON DELETE CASCADE,
    table_name   TEXT NOT NULL,
    row_id       INTEGER NOT NULL,
    before_json  TEXT, -- NULL: the row was added
    after_json   TEXT  -- NULL: the row was deleted
);
CREATE INDEX idx_fin_change_operation ON fin_changes(operation_id);

CREATE TABLE fin_budgets (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace    TEXT NOT NULL,
    category_id  INTEGER NOT NULL REFERENCES fin_categories(id),
    currency     TEXT NOT NULL,
    amount_minor INTEGER NOT NULL CHECK(amount_minor > 0),
    UNIQUE(workspace, category_id, currency)
);

CREATE TABLE fin_goals (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace    TEXT NOT NULL,
    name         TEXT NOT NULL,
    kind         TEXT NOT NULL CHECK(kind IN ('savings','debt')),
    account_id   INTEGER REFERENCES fin_accounts(id),
    currency     TEXT NOT NULL,
    target_minor INTEGER NOT NULL,
    target_date  TEXT
);

CREATE TABLE fin_category_rules (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace         TEXT NOT NULL,
    merchant_contains TEXT NOT NULL,
    category_id       INTEGER NOT NULL REFERENCES fin_categories(id)
);

-- One row per workspace.
CREATE TABLE fin_profile (
    workspace            TEXT PRIMARY KEY,
    currency             TEXT NOT NULL,
    monthly_income_minor INTEGER
);
";

/// The v1.0.0-beta.3 finance tables, children before parents.
const OLD_TABLES: &[&str] = &[
    "fin_goals",
    "fin_category_rules",
    "fin_budgets",
    "fin_transfers",
    "fin_transactions",
    "fin_import_profiles",
    "fin_accounts",
    "fin_categories",
    "fin_profile",
    "fin_meta",
];

/// v1.0.0-beta.3 kept money as REAL in a column named `amount`.
fn has_old_tables(conn: &Connection) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('fin_transactions') WHERE name = 'amount')",
        [],
        |r| r.get(0),
    )
}

/// "The balance was `anchor_minor` at the end of `anchor_date`." `anchor_at`: typed for that
/// very day, at this time. `after_anchor`: not in that balance yet, though of that day.
/// `opening_minor` and `opening_date` are no longer used.
const VERSION_2: &str = "
CREATE TABLE fin_schema (version INTEGER NOT NULL);
INSERT INTO fin_schema VALUES (2);

ALTER TABLE fin_accounts ADD COLUMN anchor_minor INTEGER;
ALTER TABLE fin_accounts ADD COLUMN anchor_date TEXT;
ALTER TABLE fin_accounts ADD COLUMN anchor_at INTEGER;
ALTER TABLE fin_accounts ADD COLUMN anchor_statement_id INTEGER;
ALTER TABLE fin_accounts ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;
ALTER TABLE fin_transactions ADD COLUMN excluded TEXT CHECK(excluded IN ('transfer','other'));
ALTER TABLE fin_transactions ADD COLUMN category_by TEXT CHECK(category_by IN ('user','rule','ai','file'));
ALTER TABLE fin_transactions ADD COLUMN edited_at INTEGER;
ALTER TABLE fin_transactions ADD COLUMN deleted_at INTEGER;
ALTER TABLE fin_transactions ADD COLUMN after_anchor INTEGER NOT NULL DEFAULT 0;
ALTER TABLE fin_statements ADD COLUMN checked_at INTEGER; -- 'I checked these rows'
ALTER TABLE fin_operations ADD COLUMN turn_id TEXT; -- which answer of the assistant did it

-- What the user has answered: `key` says to what.
CREATE TABLE fin_marks (
    id        INTEGER PRIMARY KEY,
    workspace TEXT NOT NULL,
    kind      TEXT NOT NULL CHECK(kind IN ('balance','gap','recurring','bill')),
    key       TEXT NOT NULL,
    UNIQUE(workspace, kind, key)
);

UPDATE fin_accounts AS a SET anchor_minor = opening_minor, anchor_date = date(opening_date, '-1 day'),
    anchor_statement_id = (SELECT s.id FROM fin_statements s
                           WHERE s.account_id = a.id AND s.period_start = a.opening_date AND s.status != 'held'
                           ORDER BY s.opening_minor IS NOT a.opening_minor, s.id LIMIT 1)
    WHERE opening_date IS NOT NULL;
UPDATE fin_accounts AS a SET anchor_minor = opening_minor,
    anchor_date = COALESCE((SELECT date(MIN(t.transaction_date), '-1 day') FROM fin_transactions t WHERE t.account_id = a.id),
                           date('now', 'localtime', '-1 day'))
    WHERE opening_date IS NULL AND opening_minor != 0;

-- The oldest of equal rules has always won.
DELETE FROM fin_category_rules WHERE id NOT IN
    (SELECT MIN(id) FROM fin_category_rules GROUP BY workspace, merchant_contains);
CREATE UNIQUE INDEX idx_fin_rule ON fin_category_rules(workspace, merchant_contains);
CREATE INDEX idx_fin_txn_newest ON fin_transactions(workspace, transaction_date DESC, id DESC);

-- Everything except matching and import reads this.
CREATE VIEW fin_ledger AS SELECT * FROM fin_transactions WHERE deleted_at IS NULL;

-- Version 1 showed the first account's currency if no account had the chosen one. An
-- income of 0 was none.
UPDATE fin_profile AS p SET monthly_income_minor = NULL,
    currency = (SELECT currency FROM fin_accounts WHERE workspace = p.workspace ORDER BY id LIMIT 1)
    WHERE EXISTS(SELECT 1 FROM fin_accounts WHERE workspace = p.workspace)
      AND currency NOT IN (SELECT currency FROM fin_accounts WHERE workspace = p.workspace);
UPDATE fin_profile SET monthly_income_minor = NULL WHERE monthly_income_minor <= 0;

-- The old entries don't know the new columns.
DELETE FROM fin_operations;
";

/// What the reading didn't understand stays with a held statement: correcting its rows is no
/// reason to call it checked.
fn version_3() -> String {
    // Older ones didn't keep it.
    let note = r#"["This file was read by an older zanto, which didn''t keep what it left out. To have it checked, discard it and import the file again."]"#;
    let mut out = format!(
        "UPDATE fin_schema SET version = 3;
         ALTER TABLE fin_statements ADD COLUMN notes_json TEXT NOT NULL DEFAULT '[]';
         ALTER TABLE fin_statements ADD COLUMN is_doubtful INTEGER NOT NULL DEFAULT 0;
         UPDATE fin_statements SET notes_json = '{note}', is_doubtful = 1 WHERE status = 'held';"
    );
    // Undo compares whole rows, so what it keeps needs the new columns too.
    for row in ["before_json", "after_json"] {
        let is_held = format!("json_extract({row}, '$.status') = 'held'");
        out += &format!(
            "UPDATE fin_changes SET {row} = json_set({row},
                 '$.notes_json', IIF({is_held}, '{note}', '[]'), '$.is_doubtful', {is_held})
             WHERE table_name = 'fin_statements' AND {row} IS NOT NULL;"
        );
    }
    out
}

/// Scanned statements: their rows are confirmed one by one, beside a picture of the page.
fn version_4() -> String {
    let mut out = "UPDATE fin_schema SET version = 4;
         ALTER TABLE fin_statements ADD COLUMN is_scan INTEGER NOT NULL DEFAULT 0;
         ALTER TABLE fin_statements ADD COLUMN opening_ok INTEGER NOT NULL DEFAULT 0;
         ALTER TABLE fin_statements ADD COLUMN closing_ok INTEGER NOT NULL DEFAULT 0;
         ALTER TABLE fin_statement_rows ADD COLUMN doubt TEXT NOT NULL DEFAULT '';
         ALTER TABLE fin_statement_rows ADD COLUMN confirmed INTEGER NOT NULL DEFAULT 0;
         ALTER TABLE fin_statement_rows ADD COLUMN place REAL; -- from the top, 0 to 1
         CREATE TABLE fin_scan_pages (
             workspace TEXT NOT NULL, file_sha256 TEXT NOT NULL, page INTEGER NOT NULL,
             width REAL NOT NULL, height REAL NOT NULL, jpeg TEXT NOT NULL, -- base64
             PRIMARY KEY (workspace, file_sha256, page));"
        .to_string();
    // Undo compares whole rows, so what it keeps needs the new columns too.
    for row in ["before_json", "after_json"] {
        for (table, set) in [
            (
                "fin_statements",
                "'$.is_scan', 0, '$.opening_ok', 0, '$.closing_ok', 0",
            ),
            (
                "fin_statement_rows",
                "'$.doubt', '', '$.confirmed', 0, '$.place', NULL",
            ),
        ] {
            out += &format!(
                "UPDATE fin_changes SET {row} = json_set({row}, {set})
                 WHERE table_name = '{table}' AND {row} IS NOT NULL;"
            );
        }
    }
    out
}

/// Accounts that only have a typed balance (`investment`): it is kept per day, in
/// `fin_balances`. Older builds could make such accounts with payments: those become savings.
const VERSION_5: &str = "
UPDATE fin_schema SET version = 5;
CREATE TABLE fin_balances (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace    TEXT NOT NULL,
    account_id   INTEGER NOT NULL REFERENCES fin_accounts(id) ON DELETE CASCADE,
    balance_date TEXT NOT NULL CHECK(balance_date IS date(balance_date)),
    amount_minor INTEGER NOT NULL CHECK(typeof(amount_minor) = 'integer'),
    UNIQUE(account_id, balance_date)
);

-- Undo can't go back over this change of kind and balance, and it must not bring such an
-- account back without its balance. A change of an account that can't be read may be one.
DELETE FROM fin_operations WHERE EXISTS(SELECT 1 FROM fin_accounts WHERE type = 'investment')
    OR EXISTS(SELECT 1 FROM fin_changes WHERE table_name = 'fin_accounts' AND (
        CASE WHEN json_valid(before_json) THEN json_extract(before_json, '$.type') = 'investment'
             ELSE before_json IS NOT NULL END
        OR CASE WHEN json_valid(after_json) THEN json_extract(after_json, '$.type') = 'investment'
             ELSE after_json IS NOT NULL END));
UPDATE fin_accounts AS a SET type = 'savings' WHERE type = 'investment'
    AND (EXISTS(SELECT 1 FROM fin_transactions WHERE account_id = a.id)
         OR EXISTS(SELECT 1 FROM fin_statements WHERE account_id = a.id));
INSERT INTO fin_balances (workspace, account_id, balance_date, amount_minor)
    SELECT workspace, id, anchor_date, anchor_minor FROM fin_accounts
    WHERE type = 'investment' AND anchor_date IS NOT NULL AND anchor_minor IS NOT NULL;
UPDATE fin_accounts SET anchor_minor = NULL, anchor_date = NULL, anchor_at = NULL,
    anchor_statement_id = NULL WHERE type = 'investment';
";

/// `None`: there are no finance tables.
fn version(c: &Connection) -> rusqlite::Result<Option<i64>> {
    let table = |name: &str| {
        c.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1)",
            [name],
            |r| r.get::<_, bool>(0),
        )
    };
    if table("fin_schema")? {
        return c.query_row("SELECT version FROM fin_schema", [], |r| r.get(0).map(Some));
    }
    Ok(if has_old_tables(c)? {
        Some(0)
    } else {
        table("fin_accounts")?.then_some(1)
    })
}

pub(super) fn is_newer(c: &Connection) -> rusqlite::Result<bool> {
    Ok(version(c)? > Some(VERSION))
}

/// Make or update the tables, once per connection. Before an update the whole database is
/// copied; the update itself happens completely or not at all.
pub(super) fn prepare(c: &Connection, ws: &str) -> Result<(), OpenError> {
    let ready: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_temp_schema WHERE name = 'fin_undo_now')",
        [],
        |r| r.get(0),
    )?;
    if ready {
        return Ok(());
    }
    if is_newer(c)? {
        return Err(OpenError::Newer);
    }
    let version = version(c)?;
    if version != Some(VERSION) {
        let copy = match version {
            Some(0) if has_old_data(c)? => Some("zanto-before-finance-v2"),
            Some(1..=4) => Some("before-update"),
            _ => None,
        };
        let copy = match copy {
            Some(name) => Some(copy_database(
                c,
                Path::new(c.path().unwrap_or_default()),
                name,
            )?),
            None => None,
        };
        if let Err(e) = update(c, ws, version) {
            // Nothing was changed, and each new try would leave one more copy.
            if let Some(copy) = copy {
                let _ = std::fs::remove_file(copy);
            }
            return Err(e.into());
        }
    }
    Ok(undo::create_triggers(c)?)
}

fn update(c: &Connection, ws: &str, from: Option<i64>) -> rusqlite::Result<()> {
    let tx = Transaction::new_unchecked(c, TransactionBehavior::Immediate)?;
    if from == Some(0) {
        for table in OLD_TABLES {
            tx.execute_batch(&format!("DROP TABLE IF EXISTS {table}"))?;
        }
    }
    if let Some(2..=4) = from {
        if from == Some(2) {
            tx.execute_batch(&version_3())?;
        }
        if from != Some(4) {
            tx.execute_batch(&version_4())?;
        }
        tx.execute_batch(VERSION_5)?;
        return tx.commit();
    }
    if from != Some(1) {
        tx.execute_batch(VERSION_1)?;
    }
    tx.execute_batch(VERSION_2)?;
    tx.execute_batch(&version_3())?;
    tx.execute_batch(&version_4())?;
    tx.execute_batch(VERSION_5)?;
    // As if the user had chosen them, so that no rule changes them. Except card payments:
    // they would count as refunds then.
    tx.execute_batch(&format!(
        "UPDATE fin_transactions AS t SET category_by = CASE WHEN t.direction = 'in' AND {CARD_PAYMENT}
             AND EXISTS(SELECT 1 FROM fin_accounts a WHERE a.id = t.account_id AND a.type = 'credit')
           THEN 'file' ELSE 'user' END
         WHERE category_id IS NOT NULL"
    ))?;
    let widgets: Vec<String> = tx
        .prepare("SELECT table_name FROM data_stores WHERE name = 'finance_widgets'")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for table in widgets {
        tx.execute_batch(&format!("DROP TABLE IF EXISTS \"{table}\""))?;
    }
    tx.execute("DELETE FROM data_stores WHERE name = 'finance_widgets'", [])?;
    if from != Some(1) {
        seed_categories(&tx, ws)?;
    }
    tx.commit()
}

fn has_old_data(c: &Connection) -> rusqlite::Result<bool> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM fin_accounts) OR EXISTS(SELECT 1 FROM fin_transactions)
             OR EXISTS(SELECT 1 FROM fin_budgets) OR EXISTS(SELECT 1 FROM fin_goals)
             OR EXISTS(SELECT 1 FROM fin_category_rules) OR EXISTS(SELECT 1 FROM fin_profile)",
        [],
        |r| r.get(0),
    )
}

/// What a new installation starts with. Existing categories are never touched.
const FIRST_CATEGORIES: [(&str, &[&str]); 2] = [
    (
        "expense",
        &[
            "Groceries",
            "Eating out",
            "Transport",
            "Home",
            "Utilities",
            "Health",
            "Shopping",
            "Fun",
            "Travel",
            "Insurance",
            "Fees",
            "Cash",
            "Gifts",
            "Other",
        ],
    ),
    ("income", &["Salary", "Other income"]),
];

fn seed_categories(c: &Connection, ws: &str) -> rusqlite::Result<()> {
    for (kind, names) in FIRST_CATEGORIES {
        for name in names {
            c.execute(
                "INSERT INTO fin_categories (workspace, name, type) VALUES (?1, ?2, ?3)",
                [ws, name, kind],
            )?;
        }
    }
    Ok(())
}
