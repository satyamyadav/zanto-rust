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
    "fin_balances",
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
            params![ws, label, by, unix_now() as i64],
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
const DAMAGED: &str = "This can't be undone: its history is damaged.";

/// Whether a history row of these operations holds something that is no row of a table.
fn damaged(c: &Connection, ids: &BTreeSet<i64>) -> rusqlite::Result<bool> {
    let bad = |column: &str| {
        format!("{column} IS NOT NULL AND CASE WHEN json_valid({column}) THEN json_type({column}) != 'object' OR {column} = '{{}}' ELSE 1 END")
    };
    c.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM fin_changes WHERE operation_id IN (SELECT value FROM json_each(?1))
               AND (({}) OR ({})))",
            bad("before_json"),
            bad("after_json")
        ),
        [json!(ids).to_string()],
        |r| r.get(0),
    )
}

type Rows = BTreeMap<i64, (Option<String>, Option<String>)>;

/// Undo the operations `args.ids`, newest first, all or none. If later ones are in the way,
/// nothing is undone, and the answer names them.
pub(super) fn undo(data: &DataStore, args: &Value) -> Result<Value, String> {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let ids: BTreeSet<i64> = ids_arg(args)?.into_iter().collect();
    let ws = data.workspace();
    sql(data, |c| {
        let known: i64 = c.query_row(
            "SELECT COUNT(*) FROM fin_operations WHERE workspace = ?1 AND id IN (SELECT value FROM json_each(?2))",
            params![ws, json!(ids).to_string()],
            |r| r.get(0),
        )?;
        if ids.is_empty() || known != ids.len() as i64 {
            return Ok(Err("This change can no longer be undone.".to_string()));
        }
        let traces = traces(c, *ids.iter().next().unwrap_or(&0))?;
        // Tried with what is in the way, until it works: so the answer names all that it takes.
        let mut wanted = ids.clone();
        loop {
            if damaged(c, &wanted)? {
                return Ok(Err(DAMAGED.to_string()));
            }
            // Rolled back when it is dropped.
            let tx = c.unchecked_transaction()?;
            let more = revert_all(&tx, ws, &wanted, &traces)?;
            match more {
                // The questions about typed payments follow what is there now.
                None if wanted == ids => {
                    match matching::ask_typed_all(&tx, ws).and_then(|_| tx.commit()) {
                        Err(e) if is_constraint(&e) => return Ok(Err(CHANGED_SINCE.to_string())),
                        done => break done?,
                    }
                }
                None => break,
                Some(more) if more.is_empty() => return Ok(Err(CHANGED_SINCE.to_string())),
                Some(more) => wanted.extend(more),
            }
        }
        let others: Vec<&i64> = wanted.difference(&ids).collect();
        let blocked: Vec<Value> = c
            .prepare(&format!(
                "{CHANGE} AND o.id IN (SELECT value FROM json_each(?2)) ORDER BY o.id DESC"
            ))?
            .query_map(params![ws, json!(others).to_string()], change_json)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Ok(json!({ "change": null, "blockedBy": blocked })))
    })?
}

fn is_constraint(e: &rusqlite::Error) -> bool {
    e.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation)
}

/// The balance that an account has from a statement is found again after each undo, so it can
/// be from another one by now.
fn without_found_balance(table: &str, row: &Option<String>) -> Option<Value> {
    let mut row: Value = serde_json::from_str(row.as_ref()?).unwrap_or_default();
    if table == "fin_accounts"
        && (row["anchor_date"].is_null() || !row["anchor_statement_id"].is_null())
    {
        for column in [
            "anchor_minor",
            "anchor_date",
            "anchor_at",
            "anchor_statement_id",
        ] {
            row[column] = Value::Null;
        }
    }
    Some(row)
}

/// Undo `ids`, newest first. Returns the later operations in the way, if there are any.
fn revert_all(
    c: &Connection,
    ws: &str,
    ids: &BTreeSet<i64>,
    traces: &(Traces, Traces),
) -> rusqlite::Result<Option<BTreeSet<i64>>> {
    // Rows point at each other, so they are only checked at the end.
    c.execute_batch("PRAGMA defer_foreign_keys = ON")?;
    for id in ids.iter().rev() {
        let later: BTreeSet<i64> = c
            .prepare_cached("SELECT id FROM fin_operations WHERE workspace = ?1 AND id > ?2")?
            .query_map(params![ws, id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        match revert(c, ws, *id, &later, traces) {
            Ok(None) => c.execute("DELETE FROM fin_operations WHERE id = ?1", [id])?,
            Err(e) if is_constraint(&e) => return Ok(Some(later)),
            other => return other,
        };
    }
    Ok(None)
}

/// Per operation: rows, as "table id" or "table name".
type Traces = BTreeMap<i64, HashSet<String>>;

/// The rows and names that each operation from `first` on touched, and the rows that those
/// point at.
fn traces(c: &Connection, first: i64) -> rusqlite::Result<(Traces, Traces)> {
    let mut read = c.prepare(
        "SELECT operation_id, table_name, row_id, before_json, after_json FROM fin_changes
         WHERE operation_id >= ?1 AND table_name != 'fin_matches' ORDER BY operation_id",
    )?;
    let mut rows = read.query([first])?;
    let (mut touched, mut used) = (Traces::new(), Traces::new());
    while let Some(r) = rows.next()? {
        let (id, table): (i64, String) = (r.get(0)?, r.get(1)?);
        for json in [r.get::<_, Option<String>>(3)?, r.get(4)?]
            .into_iter()
            .flatten()
        {
            let row: Value = serde_json::from_str(&json).unwrap_or_default();
            used.entry(id).or_default().extend(pointers(&row));
            for (_, columns) in NAMES.iter().filter(|(t, _)| *t == table) {
                let name: Vec<&Value> = columns.iter().map(|k| &row[*k]).collect();
                touched
                    .entry(id)
                    .or_default()
                    .insert(format!("{table} {}", json!(name)));
            }
        }
        touched
            .entry(id)
            .or_default()
            .insert(format!("{table} {}", r.get::<_, i64>(2)?));
    }
    Ok((touched, used))
}

/// Columns that point at a row of another table.
const POINTERS: &[(&str, &str)] = &[
    ("account_id", "fin_accounts"),
    ("category_id", "fin_categories"),
    ("transfer_id", "fin_transfers"),
    ("statement_id", "fin_statements"),
    ("anchor_statement_id", "fin_statements"),
    ("transaction_id", "fin_transactions"),
];

/// The rows that `row` points at, as "table id".
fn pointers(row: &Value) -> impl Iterator<Item = String> + '_ {
    let to = |(column, target): &(&str, &str)| Some(format!("{target} {}", row[*column].as_i64()?));
    POINTERS.iter().filter_map(to)
}

/// What only one row of a table can have: a row that comes back needs it to be free.
const NAMES: &[(&str, &[&str])] = &[
    ("fin_statements", &["workspace", "file_sha256"]),
    ("fin_accounts", &["workspace", "name"]),
    ("fin_balances", &["account_id", "balance_date"]),
    ("fin_categories", &["workspace", "name"]),
    ("fin_layouts", &["account_id", "fingerprint"]),
    ("fin_budgets", &["category_id", "currency"]),
    ("fin_category_rules", &["workspace", "merchant_contains"]),
    ("fin_marks", &["workspace", "kind", "key"]),
];

/// Returns the operations of `later` that are in the way, if there are any.
fn revert(
    c: &Connection,
    ws: &str,
    id: i64,
    later: &BTreeSet<i64>,
    (touched, used): &(Traces, Traces),
) -> rusqlite::Result<Option<BTreeSet<i64>>> {
    let which = |traces: &Traces, rows: &HashSet<String>| -> BTreeSet<i64> {
        let has = |id: &&i64| traces.get(id).is_some_and(|t| !t.is_disjoint(rows));
        later.iter().filter(has).copied().collect()
    };
    // Also if a row looks the same again by now: the later one could not be undone then.
    let blocks = touched.get(&id).map(|mine| which(touched, mine));
    if let Some(blocks) = blocks.filter(|b| !b.is_empty()) {
        return Ok(Some(blocks));
    }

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
            if without_found_balance(table, &now) != without_found_balance(table, after) {
                return Ok(Some(later.clone()));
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
    let (mut kept, mut gone) = (Vec::new(), HashSet::new());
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
            gone.insert(format!("{table} {row}"));
        }
    }
    // A held statement has no payments, and no balance to go by.
    for (row, (before, after)) in of("fin_statements") {
        let held = |json: &Option<String>| {
            json.as_ref()
                .is_some_and(|j| j.contains(r#""status":"held""#))
        };
        if held(before) && !held(after) {
            gone.insert(format!("fin_statements {row}"));
        }
    }
    // A later operation that gave them to a row, or took them away, could not be undone then.
    let blocks = which(used, &gone);
    if !blocks.is_empty() {
        return Ok(Some(blocks));
    }
    for table in TABLES.iter().filter(|t| **t != "fin_matches") {
        for (row, (before, _)) in of(table).filter(|(_, (_, after))| after.is_none()) {
            restore(c, table, *row, before.as_deref().unwrap_or_default(), "")?;
        }
    }
    // What these rows point at may be gone since. For accounts see `restore_anchor` below.
    let mut missing = HashSet::new();
    let rows = all.iter().filter(|(table, _)| *table != "fin_accounts");
    for before in rows
        .flat_map(|(_, r)| r.values())
        .filter_map(|r| r.0.as_ref())
    {
        for to in pointers(&serde_json::from_str(before).unwrap_or_default()) {
            let (table, row) = to.split_once(' ').unwrap_or_default();
            let there = format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE id = ?1)");
            if !c.prepare_cached(&there)?.query_row([row], |r| r.get(0))? {
                missing.insert(to);
            }
        }
    }
    let blocks = which(touched, &missing);
    if !blocks.is_empty() {
        return Ok(Some(blocks));
    }

    // Suggestions may be gone since, together with the payments they were about.
    // All new ones go first: an old one can be about the same two.
    for (row, _) in of("fin_matches") {
        c.execute("DELETE FROM fin_matches WHERE id = ?1", [row])?;
    }
    for (row, (before, _)) in of("fin_matches") {
        if let Some(before) = before {
            // One payment if both ids are the same.
            let both = "WHERE (SELECT COUNT(*) FROM fin_transactions
                               WHERE id IN (json_extract(?2, '$.first_id'), json_extract(?2, '$.second_id'))
                                 AND (deleted_at IS NULL OR json_extract(?2, '$.status') != 'suggested'))
                               = 1 + (json_extract(?2, '$.first_id') != json_extract(?2, '$.second_id'))";
            restore(c, "fin_matches", *row, before, both)?;
        }
    }

    // Transactions of an undone import stay if another statement has them too.
    let statements: Vec<&String> = of("fin_statements")
        .filter_map(|(_, (b, a))| a.as_ref().or(b.as_ref()))
        .collect();
    let (blocks, mut needed) = delete_orphans(c, id)?;
    if !blocks.is_empty() {
        return Ok(Some(blocks));
    }
    if statements.is_empty() {
        needed.extend(kept.iter().map(|txn| format!("fin_transactions {txn}")));
    }
    if !needed.is_empty() {
        let found = [which(touched, &needed), which(used, &needed)];
        let blocks = found.into_iter().find(|b| !b.is_empty());
        return Ok(Some(blocks.unwrap_or(later.clone())));
    }
    // A question from before can be about a payment that is in a transfer by now.
    let mut asked: Vec<i64> = of("fin_transactions").map(|(txn, _)| *txn).collect();
    for (_, (before, _)) in of("fin_matches") {
        let before: Value =
            serde_json::from_str(before.as_deref().unwrap_or("")).unwrap_or_default();
        asked.extend(before["first_id"].as_i64());
    }
    for txn in asked {
        matching::tidy(c, txn)?;
    }
    for txn in kept {
        c.execute(
            "UPDATE fin_transactions SET transfer_id = NULL
             WHERE id = ?1 AND transfer_id NOT IN (SELECT id FROM fin_transfers)",
            [txn],
        )?;
        matching::look_again(c, ws, txn)?;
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
    Ok(None)
}

/// Imported or deleted payments that are left without a statement row go too. Returns
/// the later operations in the way, and the payments that another operation needs.
fn delete_orphans(c: &Connection, id: i64) -> rusqlite::Result<(BTreeSet<i64>, HashSet<String>)> {
    // `edited`: the first later operation that changed the payment or took a row from it.
    // `held`: since when it has a row, 0 if it had one before.
    let payments: Vec<(i64, bool, Option<i64>, i64)> = c
        .prepare(
            "WITH mine AS (SELECT DISTINCT CASE table_name WHEN 'fin_transactions' THEN row_id
                                WHEN 'fin_statement_rows' THEN json_extract(after_json, '$.transaction_id') END AS id
                           FROM fin_changes WHERE operation_id = ?1),
                  edits AS (SELECT CASE table_name WHEN 'fin_transactions' THEN row_id
                                ELSE json_extract(before_json, '$.transaction_id') END AS txn, MIN(operation_id) AS at
                            FROM fin_changes WHERE operation_id > ?1 AND (table_name = 'fin_transactions' OR table_name = 'fin_statement_rows'
                              AND json_extract(after_json, '$.transaction_id') IS NOT json_extract(before_json, '$.transaction_id'))
                            GROUP BY txn),
                  given AS (SELECT row_id, MAX(operation_id) AS at FROM fin_changes
                            WHERE operation_id > ?1 AND table_name = 'fin_statement_rows'
                              AND json_extract(after_json, '$.transaction_id') IS NOT json_extract(before_json, '$.transaction_id')
                            GROUP BY row_id)
             SELECT t.id, r.id IS NULL, e.at, MIN(COALESCE(g.at, 0))
             FROM mine JOIN fin_transactions t ON t.id = mine.id
             LEFT JOIN fin_statement_rows r ON r.transaction_id = t.id
             LEFT JOIN edits e ON e.txn = t.id LEFT JOIN given g ON g.row_id = r.id
             WHERE t.source = 'import' OR t.deleted_at IS NOT NULL GROUP BY t.id",
        )?
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let (mut blocks, mut needed) = (BTreeSet::new(), HashSet::new());
    for (txn, orphan, edited, held) in payments {
        // It would lose its last row, and be gone, when what gave it that row is undone: the
        // older edit could not be undone any more.
        blocks.extend(edited.filter(|edited| !orphan && *edited <= held));
        if orphan {
            let keep: bool = c.query_row(
                "SELECT EXISTS(SELECT 1 FROM fin_changes WHERE operation_id != ?2 AND ?1 = CASE table_name
                     WHEN 'fin_transactions' THEN row_id
                     WHEN 'fin_statement_rows' THEN json_extract(before_json, '$.transaction_id') END)",
                [txn, id],
                |r| r.get(0),
            )?;
            if keep {
                needed.insert(format!("fin_transactions {txn}"));
            } else {
                c.execute("DELETE FROM fin_transactions WHERE id = ?1", [txn])?;
            }
        }
    }
    Ok((blocks, needed))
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
