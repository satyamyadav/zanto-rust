//! Undo for everything the finance tables hold.
//!
//! While an operation runs, temporary triggers write each row's old and new content to
//! `fin_changes`, so no handler has to remember to. Undoing puts the old content back,
//! but only if nothing changed those rows since.

use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

/// Operations kept; older ones can no longer be undone.
const KEPT: i64 = 200;

/// Parents before children.
const TABLES: &[&str] = &[
    "fin_statements",
    "fin_accounts",
    "fin_categories",
    "fin_transfers",
    "fin_transactions",
    "fin_statement_rows",
    "fin_layouts",
    "fin_budgets",
    "fin_goals",
    "fin_category_rules",
    "fin_rates",
    "fin_profile",
    "fin_matches",
    "fin_marks",
];

/// One operation at a time: the AI and the screen may both act, and each change belongs
/// to exactly one of them.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn columns(c: &Connection, table: &str) -> rusqlite::Result<Vec<String>> {
    c.prepare_cached("SELECT name FROM pragma_table_info(?1)")?
        .query_map([table], |r| r.get(0))?
        .collect()
}

/// A row as JSON text; `row` is a prefix like `NEW.`.
fn as_json(columns: &[String], row: &str) -> String {
    let pairs: Vec<String> = columns.iter().map(|c| format!("'{c}', {row}{c}")).collect();
    format!("json_object({})", pairs.join(", "))
}

/// Create this connection's triggers. Temporary, so they always fit the current tables.
pub(super) fn create_triggers(c: &Connection) -> rusqlite::Result<()> {
    // All or none: `schema::prepare` takes this table as the sign that they are there.
    let tx = c.unchecked_transaction()?;
    tx.execute_batch("CREATE TEMP TABLE fin_undo_now (operation_id INTEGER NOT NULL)")?;
    for table in TABLES {
        let columns = columns(c, table)?;
        let (old, new) = (as_json(&columns, "OLD."), as_json(&columns, "NEW."));
        for (event, id, before, after) in [
            ("INSERT", "NEW", "NULL", new.as_str()),
            ("UPDATE", "NEW", old.as_str(), new.as_str()),
            ("DELETE", "OLD", old.as_str(), "NULL"),
        ] {
            tx.execute_batch(&format!(
                "CREATE TEMP TRIGGER undo_{event}_{table} AFTER {event} ON main.{table}
                 WHEN EXISTS(SELECT 1 FROM fin_undo_now) AND {before} IS NOT {after}
                 BEGIN
                   INSERT INTO fin_changes (operation_id, table_name, row_id, before_json, after_json)
                   VALUES ((SELECT operation_id FROM fin_undo_now), '{table}', {id}.rowid, {before}, {after});
                 END"
            ))?;
        }
    }
    tx.commit()
}

/// Run `f` as one operation that can be undone. `by` is "user" or "ai". The operation's id
/// comes first; `None` if nothing changed.
pub(super) fn recorded<T>(
    data: &DataStore,
    by: &str,
    label: &str,
    f: impl FnOnce() -> T,
) -> Result<(Option<i64>, T), String> {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    ensure(data)?;
    let ws = data.workspace().to_string();
    let id = sql(data, |c| {
        c.execute(
            "INSERT INTO fin_operations (workspace, label, made_by, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![ws, label, by, unix_now_pub() as i64],
        )?;
        let id = c.last_insert_rowid();
        c.execute("DELETE FROM fin_undo_now", [])?;
        c.execute("INSERT INTO fin_undo_now VALUES (?1)", [id])?;
        Ok(id)
    })?;
    let out = f();
    let kept = sql(data, |c| {
        c.execute("DELETE FROM fin_undo_now", [])?;
        // A refused or empty operation leaves nothing to undo.
        let empty = c.execute(
            "DELETE FROM fin_operations WHERE id = ?1 AND NOT EXISTS(SELECT 1 FROM fin_changes WHERE operation_id = ?1)",
            [id],
        )?;
        c.execute(
            "DELETE FROM fin_operations WHERE workspace = ?1 AND id NOT IN
               (SELECT id FROM fin_operations WHERE workspace = ?1 ORDER BY id DESC LIMIT ?2)",
            params![ws, KEPT],
        )?;
        Ok((empty == 0).then_some(id))
    })?;
    Ok((kept, out))
}

/// `Change` in `ipc.ts`. `count`: payments that are different since. `import`: a file, or a
/// held statement that was added.
const CHANGE: &str = "SELECT o.id, o.label, o.made_by, o.created_at,
        (SELECT COUNT(*) FROM (SELECT MIN(id) AS a, MAX(id) AS b FROM fin_changes
                               WHERE operation_id = o.id AND table_name = 'fin_transactions' GROUP BY row_id) r
         JOIN fin_changes x ON x.id = r.a JOIN fin_changes y ON y.id = r.b WHERE x.before_json IS NOT y.after_json),
        EXISTS(SELECT 1 FROM fin_changes WHERE operation_id = o.id AND table_name = 'fin_statements' AND after_json IS NOT NULL
               AND (before_json IS NULL OR json_extract(before_json, '$.status') = 'held' != (json_extract(after_json, '$.status') = 'held')))
    FROM fin_operations o WHERE o.workspace = ?1";

fn change_json(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": r.get::<_, i64>(0)?, "label": r.get::<_, String>(1)?, "by": r.get::<_, String>(2)?,
        "time": format_ts_display(r.get::<_, i64>(3)? as u64), "count": r.get::<_, i64>(4)?, "import": r.get::<_, bool>(5)?,
    }))
}

/// The 50 latest operations, newest first.
pub(super) fn changes(c: &Connection, ws: &str) -> Res<Value> {
    let list: Vec<Value> = c
        .prepare_cached(&format!("{CHANGE} ORDER BY o.id DESC LIMIT 50"))?
        .query_map([ws], change_json)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(json!({ "changes": list }))
}

const CHANGED_SINCE: &str = "This can't be undone: something it changed was used again later.";

type Rows = BTreeMap<i64, (Option<String>, Option<String>)>;

/// Undo the operations `args.ids`, newest first, all or none. If later ones are in the way,
/// nothing is undone, and the answer names them.
pub(super) fn undo(data: &DataStore, args: &Value) -> Result<Value, String> {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut ids = ids_arg(args)?;
    ids.sort_unstable_by(|a, b| b.cmp(a));
    ids.dedup();
    let tried = sql(data, |c| {
        let ws = data.workspace();
        let tx = c.unchecked_transaction()?;
        let known: i64 = tx.query_row(
            "SELECT COUNT(*) FROM fin_operations WHERE workspace = ?1 AND id IN (SELECT value FROM json_each(?2))",
            params![ws, json!(ids).to_string()],
            |r| r.get(0),
        )?;
        if ids.is_empty() || known != ids.len() as i64 {
            return Ok(Err("This change can no longer be undone.".to_string()));
        }
        // Rows point at each other, so they are only checked at the end.
        tx.execute_batch("PRAGMA defer_foreign_keys = ON")?;
        let all = || -> rusqlite::Result<bool> {
            for id in &ids {
                if !revert(&tx, ws, *id)? {
                    return Ok(false);
                }
                tx.execute("DELETE FROM fin_operations WHERE id = ?1", [id])?;
            }
            Ok(true)
        };
        let constraint = |e: &rusqlite::Error| {
            e.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation)
        };
        Ok(Ok(match all() {
            Ok(false) => false,
            Ok(true) => match tx.commit() {
                Ok(()) => true,
                Err(e) if constraint(&e) => false,
                Err(e) => return Err(e),
            },
            Err(e) if constraint(&e) => false,
            Err(e) => return Err(e),
        }))
    })??;
    let blocked: Vec<Value> = match tried {
        true => Vec::new(),
        false => sql(data, |c| in_the_way(c, data.workspace(), &ids))?,
    };
    if !tried && blocked.is_empty() {
        return Err(CHANGED_SINCE.to_string());
    }
    Ok(json!({ "change": null, "blockedBy": blocked }))
}

/// The later operations that must be undone too: those that touched the same rows, those
/// that use what one of `ids` made, or took away what it needs, and those in the way of them.
fn in_the_way(c: &Connection, ws: &str, ids: &[i64]) -> rusqlite::Result<Vec<Value>> {
    let first = ids.iter().min().copied().unwrap_or(0);
    let mut read = c.prepare(
        "SELECT operation_id, table_name, row_id, before_json, after_json FROM fin_changes
         WHERE operation_id >= ?1 AND table_name != 'fin_matches' ORDER BY operation_id",
    )?;
    let mut rows = read.query([first])?;
    // Per operation: the rows it touched, and the rows that those point at.
    let mut touched: BTreeMap<i64, HashSet<(String, i64)>> = BTreeMap::new();
    let mut used: HashMap<i64, HashSet<(String, i64)>> = HashMap::new();
    while let Some(r) = rows.next()? {
        let (id, table): (i64, String) = (r.get(0)?, r.get(1)?);
        for json in [r.get::<_, Option<String>>(3)?, r.get(4)?]
            .into_iter()
            .flatten()
        {
            let row: Value = serde_json::from_str(&json).unwrap_or_default();
            for (column, target) in POINTERS {
                if let Some(to) = row[*column].as_i64() {
                    used.entry(id).or_default().insert((target.to_string(), to));
                }
            }
        }
        touched.entry(id).or_default().insert((table, r.get(2)?));
    }
    let nothing = HashSet::new();
    let mut wanted: BTreeSet<i64> = ids.iter().copied().collect();
    for (id, mine) in &touched {
        let uses = used.get(id).unwrap_or(&nothing);
        let blocks = wanted.range(..id).any(|earlier| {
            let theirs = touched.get(earlier).unwrap_or(&nothing);
            let needs = used.get(earlier).unwrap_or(&nothing);
            !mine.is_disjoint(theirs) || !uses.is_disjoint(theirs) || !mine.is_disjoint(needs)
        });
        if blocks {
            wanted.insert(*id);
        }
    }
    wanted.retain(|id| !ids.contains(id));
    // A name that is taken again leaves no such trace: then it is all the later ones.
    let some = json!(wanted).to_string();
    c.prepare(&format!(
        "{CHANGE} AND o.id > ?2 AND o.id NOT IN (SELECT value FROM json_each(?3))
         AND (json_array_length(?4) = 0 OR o.id IN (SELECT value FROM json_each(?4))) ORDER BY o.id DESC"
    ))?
    .query_map(params![ws, first, json!(ids).to_string(), some], change_json)?
    .collect()
}

/// Columns that point at a row of another table.
const POINTERS: &[(&str, &str)] = &[
    ("account_id", "fin_accounts"),
    ("category_id", "fin_categories"),
    ("transfer_id", "fin_transfers"),
    ("statement_id", "fin_statements"),
    ("transaction_id", "fin_transactions"),
];

/// Returns false if a row is no longer as the operation left it.
fn revert(c: &Connection, ws: &str, id: i64) -> rusqlite::Result<bool> {
    // What the operation did to each row in total: its first old and last new content.
    let mut all: HashMap<String, Rows> = HashMap::new();
    let mut read = c.prepare(
        "SELECT table_name, row_id, before_json, after_json FROM fin_changes WHERE operation_id = ?1 ORDER BY id",
    )?;
    let mut rows = read.query([id])?;
    while let Some(r) = rows.next()? {
        let (table, row, before, after): (String, i64, Option<String>, Option<String>) =
            (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
        all.entry(table)
            .or_default()
            .entry(row)
            .or_insert((before, None))
            .1 = after;
    }
    for rows in all.values_mut() {
        rows.retain(|_, (before, after)| before != after);
    }
    let of = |table: &str| all.get(table).into_iter().flatten();

    for table in TABLES.iter().filter(|t| **t != "fin_matches") {
        let current = format!(
            "SELECT {} FROM {table} WHERE rowid = ?1",
            as_json(&columns(c, table)?, "")
        );
        for (row, (_, after)) in of(table) {
            let now: Option<String> = c
                .prepare_cached(&current)?
                .query_row([row], |r| r.get(0))
                .optional()?;
            if now != *after {
                return Ok(false);
            }
        }
    }

    // Changed rows first, so that nothing points at a row when it is deleted.
    for table in TABLES.iter().filter(|t| **t != "fin_matches") {
        let columns = columns(c, table)?;
        let set: Vec<String> = columns
            .iter()
            .map(|k| format!("{k} = json_extract(?2, '$.{k}')"))
            .collect();
        let update = format!("UPDATE {table} SET {} WHERE rowid = ?1", set.join(", "));
        for (row, (before, after)) in of(table) {
            if let (Some(before), Some(_)) = (before, after) {
                c.prepare_cached(&update)?.execute(params![row, before])?;
            }
        }
    }
    let mut kept = Vec::new();
    for table in TABLES.iter().filter(|t| **t != "fin_matches") {
        for (row, _) in of(table).filter(|(_, (before, _))| before.is_none()) {
            if *table == "fin_transactions"
                && c.prepare_cached(
                    "SELECT EXISTS(SELECT 1 FROM fin_statement_rows WHERE transaction_id = ?1)",
                )?
                .query_row([row], |r| r.get(0))?
            {
                kept.push(*row);
                continue;
            }
            c.prepare_cached(&format!("DELETE FROM {table} WHERE rowid = ?1"))?
                .execute([row])?;
        }
    }
    for table in TABLES.iter().filter(|t| **t != "fin_matches") {
        for (row, (before, _)) in of(table).filter(|(_, (_, after))| after.is_none()) {
            restore(c, table, *row, before.as_deref().unwrap_or_default(), "")?;
        }
    }
    // Suggestions may be gone since, together with the payments they were about.
    // All new ones go first: an old one can be about the same two.
    for (row, _) in of("fin_matches") {
        c.execute("DELETE FROM fin_matches WHERE id = ?1", [row])?;
    }
    for (row, (before, _)) in of("fin_matches") {
        if let Some(before) = before {
            let both = "WHERE (SELECT COUNT(*) FROM fin_transactions
                               WHERE id IN (json_extract(?2, '$.first_id'), json_extract(?2, '$.second_id'))
                                 AND (deleted_at IS NULL OR json_extract(?2, '$.status') != 'suggested')) = 2";
            restore(c, "fin_matches", *row, before, both)?;
        }
    }

    // Transactions of an undone import stay if another statement has them too.
    let statements: Vec<&String> = of("fin_statements")
        .filter_map(|(_, (b, a))| a.as_ref().or(b.as_ref()))
        .collect();
    if !kept.is_empty() && statements.is_empty() {
        return Ok(false);
    }
    if !delete_orphans(c, id)? {
        return Ok(false);
    }
    for txn in kept {
        c.execute(
            "UPDATE fin_transactions SET transfer_id = NULL
             WHERE id = ?1 AND transfer_id NOT IN (SELECT id FROM fin_transfers)",
            [txn],
        )?;
        matching::recheck(c, ws, txn)?;
    }
    for statement in statements {
        let account: i64 = c.query_row(
            "SELECT json_extract(?1, '$.account_id')",
            [statement],
            |r| r.get(0),
        )?;
        import::restore_anchor(c, account)?;
    }
    // Its old balance can be from a statement that was removed since.
    for (account, _) in of("fin_accounts") {
        import::restore_anchor(c, *account)?;
    }
    Ok(true)
}

/// Imported or deleted payments that only this operation's rows still had go too. Returns
/// false if another operation touched one: that one has to be undone first.
fn delete_orphans(c: &Connection, id: i64) -> rusqlite::Result<bool> {
    let orphans: Vec<(i64, bool)> = c
        .prepare(
            "SELECT DISTINCT t.id, EXISTS(SELECT 1 FROM fin_changes o WHERE o.table_name = 'fin_transactions'
                                          AND o.row_id = t.id AND o.operation_id != ?1)
             FROM fin_changes x JOIN fin_transactions t ON t.id = json_extract(x.after_json, '$.transaction_id')
             WHERE x.operation_id = ?1 AND x.table_name = 'fin_statement_rows'
               AND (t.source = 'import' OR t.deleted_at IS NOT NULL)
               AND NOT EXISTS(SELECT 1 FROM fin_statement_rows WHERE transaction_id = t.id)",
        )?
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (txn, touched) in orphans {
        if touched {
            return Ok(false);
        }
        c.execute("DELETE FROM fin_transactions WHERE id = ?1", [txn])?;
    }
    Ok(true)
}

/// Put a deleted row back under its old id.
fn restore(
    c: &Connection,
    table: &str,
    row: i64,
    json: &str,
    filter: &str,
) -> rusqlite::Result<()> {
    let columns = columns(c, table)?;
    let (mut names, mut values): (Vec<String>, Vec<String>) = columns
        .iter()
        .map(|k| (k.clone(), format!("json_extract(?2, '$.{k}')")))
        .unzip();
    if columns.iter().any(|k| k == "id") {
        values[columns.iter().position(|k| k == "id").unwrap_or(0)] = "?1".to_string();
    } else {
        names.push("rowid".to_string());
        values.push("?1".to_string());
    }
    let ignore = if table == "fin_matches" {
        "OR IGNORE "
    } else {
        ""
    };
    c.prepare_cached(&format!(
        "INSERT {ignore}INTO {table} ({}) SELECT {} {filter}",
        names.join(", "),
        values.join(", ")
    ))?
    .execute(params![row, json])?;
    Ok(())
}

#[cfg(test)]
#[path = "undo_tests.rs"]
mod tests;
