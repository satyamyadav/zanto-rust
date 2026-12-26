//! Typed SQLite schema for the finance app (W5). Replaces the schemaless JSON
//! `DataStore` blobs with real `fin_*` tables — foreign keys + CHECK constraints
//! the JSON store can't enforce. Created idempotently over the same connection
//! `DataStore` already holds (via `DataStore::with_conn`), so it shares the WAL
//! file with sessions/JSON-stores and never touches their migration version.
//!
//! Scoping: the app is single-user/local-first, but the engine isolates by
//! `workspace`, so top-level tables carry a `workspace` column and all queries
//! filter by it — matching how the JSON stores stay workspace-isolated.

use zanto_core::rusqlite::{self, Connection, Transaction, TransactionBehavior};

/// Idempotent DDL. Money is whole numbers in the account currency's smallest unit.
const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS fin_categories (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace  TEXT NOT NULL,
    parent_id  INTEGER REFERENCES fin_categories(id),
    name       TEXT NOT NULL,
    type       TEXT NOT NULL CHECK(type IN ('income','expense')),
    UNIQUE(workspace, name)
);

CREATE TABLE IF NOT EXISTS fin_accounts (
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
CREATE TABLE IF NOT EXISTS fin_transfers (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace     TEXT NOT NULL,
    transfer_date TEXT NOT NULL CHECK(transfer_date IS date(transfer_date))
);

CREATE TABLE IF NOT EXISTS fin_transactions (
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
CREATE INDEX IF NOT EXISTS idx_fin_txn_ws_date  ON fin_transactions(workspace, transaction_date);
CREATE INDEX IF NOT EXISTS idx_fin_txn_account  ON fin_transactions(account_id);
CREATE INDEX IF NOT EXISTS idx_fin_txn_category ON fin_transactions(category_id);
CREATE UNIQUE INDEX IF NOT EXISTS idx_fin_txn_transfer
    ON fin_transactions(transfer_id, direction) WHERE transfer_id IS NOT NULL;

-- An imported file. A held one's rows are not in fin_transactions.
CREATE TABLE IF NOT EXISTS fin_statements (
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
CREATE INDEX IF NOT EXISTS idx_fin_stmt_account ON fin_statements(account_id);

-- What the file says never changes; the user's corrections are in the fixed_* columns.
CREATE TABLE IF NOT EXISTS fin_statement_rows (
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
CREATE INDEX IF NOT EXISTS idx_fin_row_statement   ON fin_statement_rows(statement_id, position);
CREATE INDEX IF NOT EXISTS idx_fin_row_transaction ON fin_statement_rows(transaction_id);

-- How one account's files of one layout are read.
CREATE TABLE IF NOT EXISTS fin_layouts (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id   INTEGER NOT NULL REFERENCES fin_accounts(id) ON DELETE CASCADE,
    fingerprint  TEXT NOT NULL,
    choices_json TEXT NOT NULL,
    UNIQUE(account_id, fingerprint)
);

-- Two entries that may be one ('same', older first), or a transfer (out, in). A confirmed
-- one is not kept: the entries are merged, or share a transfer_id.
CREATE TABLE IF NOT EXISTS fin_matches (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace TEXT NOT NULL,
    kind      TEXT NOT NULL CHECK(kind IN ('same','transfer')),
    status    TEXT NOT NULL CHECK(status IN ('suggested','rejected')),
    first_id  INTEGER NOT NULL REFERENCES fin_transactions(id) ON DELETE CASCADE,
    second_id INTEGER NOT NULL REFERENCES fin_transactions(id) ON DELETE CASCADE,
    reason    TEXT NOT NULL,
    UNIQUE(kind, first_id, second_id)
);
CREATE INDEX IF NOT EXISTS idx_fin_match_first  ON fin_matches(first_id);
CREATE INDEX IF NOT EXISTS idx_fin_match_second ON fin_matches(second_id);

-- Typed by the user: 1 unit of from_currency is rate_e8 / 100,000,000 of to_currency.
CREATE TABLE IF NOT EXISTS fin_rates (
    workspace     TEXT NOT NULL,
    from_currency TEXT NOT NULL,
    to_currency   TEXT NOT NULL,
    rate_e8       INTEGER NOT NULL CHECK(rate_e8 > 0),
    rate_date     TEXT NOT NULL,
    PRIMARY KEY(workspace, from_currency, to_currency)
);

-- What the user or the AI did, and each row it changed, for undo (`undo.rs`).
CREATE TABLE IF NOT EXISTS fin_operations (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace  TEXT NOT NULL,
    label      TEXT NOT NULL,
    made_by    TEXT NOT NULL CHECK(made_by IN ('user','ai')),
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS fin_changes (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    operation_id INTEGER NOT NULL REFERENCES fin_operations(id) ON DELETE CASCADE,
    table_name   TEXT NOT NULL,
    row_id       INTEGER NOT NULL,
    before_json  TEXT, -- NULL: the row was added
    after_json   TEXT  -- NULL: the row was deleted
);
CREATE INDEX IF NOT EXISTS idx_fin_change_operation ON fin_changes(operation_id);

CREATE TABLE IF NOT EXISTS fin_budgets (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace    TEXT NOT NULL,
    category_id  INTEGER NOT NULL REFERENCES fin_categories(id),
    currency     TEXT NOT NULL,
    amount_minor INTEGER NOT NULL CHECK(amount_minor > 0),
    UNIQUE(workspace, category_id, currency)
);

CREATE TABLE IF NOT EXISTS fin_goals (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace    TEXT NOT NULL,
    name         TEXT NOT NULL,
    kind         TEXT NOT NULL CHECK(kind IN ('savings','debt')),
    account_id   INTEGER REFERENCES fin_accounts(id),
    currency     TEXT NOT NULL,
    target_minor INTEGER NOT NULL,
    target_date  TEXT
);

CREATE TABLE IF NOT EXISTS fin_category_rules (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace         TEXT NOT NULL,
    merchant_contains TEXT NOT NULL,
    category_id       INTEGER NOT NULL REFERENCES fin_categories(id)
);

-- One row per workspace.
CREATE TABLE IF NOT EXISTS fin_profile (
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

/// Create the `fin_*` tables. Old tables are dropped, but a full copy of the
/// database is saved first if they hold anything the user entered. If the copy
/// fails, nothing changes.
pub fn ensure_schema(conn: &Connection) -> rusqlite::Result<()> {
    if has_old_tables(conn)? {
        let has_data: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM fin_accounts) OR EXISTS(SELECT 1 FROM fin_transactions)
                 OR EXISTS(SELECT 1 FROM fin_budgets) OR EXISTS(SELECT 1 FROM fin_goals)
                 OR EXISTS(SELECT 1 FROM fin_category_rules) OR EXISTS(SELECT 1 FROM fin_profile)",
            [],
            |r| r.get(0),
        )?;
        if has_data {
            let copy = free_copy_path(conn)?;
            conn.execute("VACUUM INTO ?1", [&copy])?;
            eprintln!("finance: saved the previous data to {copy}");
        }
        let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        for table in OLD_TABLES {
            tx.execute_batch(&format!("DROP TABLE IF EXISTS {table};"))?;
        }
        tx.execute_batch(SCHEMA)?;
        return tx.commit();
    }
    conn.execute_batch(SCHEMA)
}

/// `zanto-before-finance-v2.db` next to the database, or `…-2.db`, `…-3.db` if
/// taken: an existing copy is never overwritten.
fn free_copy_path(conn: &Connection) -> rusqlite::Result<String> {
    let dir = conn
        .path()
        .filter(|p| !p.is_empty())
        .and_then(|p| std::path::Path::new(p).parent())
        .ok_or_else(|| rusqlite::Error::InvalidPath("the database is not a file".into()))?;
    let mut path = dir.join("zanto-before-finance-v2.db");
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("zanto-before-finance-v2-{n}.db"));
        n += 1;
    }
    Ok(path.to_string_lossy().into_owned())
}

/// Default expense categories seeded for a fresh workspace (matches the prior
/// JSON defaults). `income` is added as the lone income-type category so imported
/// salary rows can map somewhere.
pub const DEFAULT_EXPENSE_CATEGORIES: &[&str] = &[
    "groceries",
    "dining",
    "transport",
    "utilities",
    "rent",
    "entertainment",
    "other",
];

/// Seed default categories for a workspace if it has none yet. Idempotent via the
/// UNIQUE(workspace, name) constraint + INSERT OR IGNORE.
pub fn seed_default_categories(conn: &Connection, workspace: &str) -> rusqlite::Result<()> {
    let existing: i64 = conn.query_row(
        "SELECT COUNT(*) FROM fin_categories WHERE workspace = ?1",
        [workspace],
        |r| r.get(0),
    )?;
    if existing > 0 {
        return Ok(());
    }
    for name in DEFAULT_EXPENSE_CATEGORIES {
        conn.execute(
            "INSERT OR IGNORE INTO fin_categories (workspace, name, type) VALUES (?1, ?2, 'expense')",
            rusqlite::params![workspace, name],
        )?;
    }
    conn.execute(
        "INSERT OR IGNORE INTO fin_categories (workspace, name, type) VALUES (?1, 'income', 'income')",
        [workspace],
    )?;
    Ok(())
}
