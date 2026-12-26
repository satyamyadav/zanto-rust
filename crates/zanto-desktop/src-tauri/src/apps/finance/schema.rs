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
    import_hash      TEXT,
    created_at       INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_fin_txn_ws_date  ON fin_transactions(workspace, transaction_date);
CREATE INDEX IF NOT EXISTS idx_fin_txn_account  ON fin_transactions(account_id);
CREATE INDEX IF NOT EXISTS idx_fin_txn_category ON fin_transactions(category_id);
CREATE INDEX IF NOT EXISTS idx_fin_txn_hash     ON fin_transactions(workspace, import_hash);
CREATE UNIQUE INDEX IF NOT EXISTS idx_fin_txn_transfer
    ON fin_transactions(transfer_id, direction) WHERE transfer_id IS NOT NULL;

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
pub const DEFAULT_EXPENSE_CATEGORIES: &[&str] =
    &["groceries", "dining", "transport", "utilities", "rent", "entertainment", "other"];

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
