//! What the user does with an imported statement as a whole. Reading and importing is in
//! `import.rs`.

use super::*;

/// The payments of a statement, and if they stay without it: typed, or in another file too.
const PAYMENTS: &str = "SELECT t.id, t.transfer_id, t.edited_at IS NOT NULL, t.deleted_at IS NOT NULL,
        EXISTS(SELECT 1 FROM fin_statement_rows o WHERE o.transaction_id = t.id AND o.statement_id != ?1)
          OR (t.source = 'manual' AND t.deleted_at IS NULL)
    FROM fin_transactions t WHERE t.id IN (SELECT transaction_id FROM fin_statement_rows WHERE statement_id = ?1)";

struct Entry {
    id: i64,
    transfer: Option<i64>,
    edited: bool,
    deleted: bool,
    stays: bool,
}

fn entries(c: &Connection, statement: i64) -> rusqlite::Result<Vec<Entry>> {
    c.prepare_cached(PAYMENTS)?
        .query_map([statement], |r| {
            Ok(Entry {
                id: r.get(0)?,
                transfer: r.get(1)?,
                edited: r.get(2)?,
                deleted: r.get(3)?,
                stays: r.get(4)?,
            })
        })?
        .collect()
}

/// `removal` of `Statement` in `ipc.ts`: what `remove_statement` would do.
pub(super) fn removal(c: &Connection, statement: i64) -> rusqlite::Result<Value> {
    let mut all = entries(c, statement)?;
    all.retain(|e| !e.deleted);
    let gone = || all.iter().filter(|e| !e.stays);
    Ok(json!({
        "removed": gone().count(), "edited": gone().filter(|e| e.edited).count(), "stay": all.len() - gone().count(),
    }))
}

/// Its status and account.
fn stored(c: &Connection, ws: &str, id: i64) -> Res<(String, i64)> {
    c.query_row(
        "SELECT status, account_id FROM fin_statements WHERE id = ?1 AND workspace = ?2",
        params![id, ws],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()?
    .ok_or_else(|| missing("statement", id))
}

pub(super) fn remove_statement(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let id = id_arg(args)?;
    let (status, account_id) = stored(c, ws, id)?;
    if status == "held" {
        return Err("This statement isn't in your payments yet.".into());
    }
    let gone: Vec<Entry> = entries(c, id)?.into_iter().filter(|e| !e.stays).collect();
    c.execute("DELETE FROM fin_statements WHERE id = ?1", [id])?;
    for e in gone {
        // The other side stays and counts again.
        if let Some(transfer) = e.transfer {
            unlink(c, transfer)?;
        }
        c.prepare_cached("DELETE FROM fin_transactions WHERE id = ?1")?
            .execute([e.id])?;
    }
    import::restore_anchor(c, account_id)?;
    matching::ask_typed_all(c, ws)?;
    Ok(json!({}))
}

/// "I checked these rows": ends the warning about a statement without a balance check.
pub(super) fn mark_checked(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let id = id_arg(args)?;
    stored(c, ws, id)?;
    c.execute(
        "UPDATE fin_statements SET checked_at = ?2 WHERE id = ?1 AND checked_at IS NULL",
        params![id, unix_now() as i64],
    )?;
    Ok(json!({}))
}

/// The next file of this layout is asked about again.
pub(super) fn forget_layout(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    c.execute(
        "DELETE FROM fin_layouts WHERE id = ?1 AND account_id IN (SELECT id FROM fin_accounts WHERE workspace = ?2)",
        params![id_arg(args)?, ws],
    )?;
    Ok(json!({}))
}
