//! How far the totals can be trusted, and what the user has answered about it.

use super::*;

/// Why totals may still change, for one currency or all.
pub(super) fn quality(c: &Connection, ws: &str, currency: Option<&str>) -> rusqlite::Result<Value> {
    let waiting: i64 = c.query_row(
        "SELECT COUNT(*) FROM fin_matches m WHERE m.workspace = ?1 AND m.status = 'suggested'
           AND (?2 IS NULL OR EXISTS(SELECT 1 FROM fin_transactions t JOIN fin_accounts a ON a.id = t.account_id
                                     WHERE t.id IN (m.first_id, m.second_id) AND a.currency = ?2))",
        params![ws, currency],
        |r| r.get(0),
    )?;
    let (held, unchecked): (i64, i64) = c.query_row(
        "SELECT COUNT(*) FILTER (WHERE s.status = 'held'),
                COUNT(*) FILTER (WHERE s.status IN ('unverified','accepted') AND s.checked_at IS NULL)
         FROM fin_statements s JOIN fin_accounts a ON a.id = s.account_id
         WHERE s.workspace = ?1 AND (?2 IS NULL OR a.currency = ?2)",
        params![ws, currency],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(json!({
        "matchesWaiting": waiting, "heldStatements": held, "uncheckedStatements": unchecked,
        "gaps": gaps(c, ws, currency)?,
    }))
}

/// Where a statement seems to be missing, unless the user knows.
fn gaps(c: &Connection, ws: &str, currency: Option<&str>) -> rusqlite::Result<Vec<Value>> {
    let known = marks(c, ws, "gap")?;
    let mut read = c.prepare(
        "SELECT a.id, a.name, s.period_start, s.period_end, s.opening_minor, s.closing_minor
         FROM fin_statements s JOIN fin_accounts a ON a.id = s.account_id
         WHERE s.workspace = ?1 AND s.status != 'held' AND (?2 IS NULL OR a.currency = ?2)
         ORDER BY a.id, s.period_start, s.period_end",
    )?;
    let mut rows = read.query(params![ws, currency])?;
    let mut out = Vec::new();
    // The statement that reaches furthest so far: account, end, closing balance.
    let mut last: Option<(i64, String, Option<i64>)> = None;
    while let Some(r) = rows.next()? {
        let (id, start, end): (i64, String, String) = (r.get(0)?, r.get(2)?, r.get(3)?);
        let opening: Option<i64> = r.get(4)?;
        if let Some((_, until, closing)) = last.as_ref().filter(|l| l.0 == id) {
            let key = format!("{id}:{until}:{start}");
            if start > *until
                && closing.is_some()
                && opening.is_some()
                && *closing != opening
                && !known.contains(&key)
            {
                out.push(json!({
                    "key": key, "accountId": id, "account": r.get::<_, String>(1)?, "from": until, "to": start,
                }));
            }
            if end <= *until {
                continue;
            }
        }
        last = Some((id, end, r.get(5)?));
    }
    Ok(out)
}

/// What the user has answered to questions of this kind (`fin_marks`).
pub(super) fn marks(c: &Connection, ws: &str, kind: &str) -> rusqlite::Result<HashSet<String>> {
    c.prepare_cached("SELECT key FROM fin_marks WHERE workspace = ?1 AND kind = ?2")?
        .query_map([ws, kind], |r| r.get(0))?
        .collect()
}

pub(super) fn add_mark(c: &Connection, ws: &str, kind: &str, key: &str) -> rusqlite::Result<usize> {
    c.execute(
        "INSERT OR IGNORE INTO fin_marks (workspace, kind, key) VALUES (?1, ?2, ?3)",
        [ws, kind, key],
    )
}

/// The user has answered: "Keep mine", "I know", "Not a subscription", "This is a monthly bill".
pub(super) fn dismiss(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let (kind, key) = (
        text(args, "kind").unwrap_or(""),
        text(args, "key").unwrap_or(""),
    );
    let mut open = false;
    match kind {
        "bill" => {
            subscriptions::add_bill(c, ws, key.parse().map_err(|_| "`key` must be a payment")?)?;
            return Ok(json!({}));
        }
        "balance" => {
            for a in load_accounts(c, ws)? {
                open |= balance_question(c, ws, &a)?.is_some_and(|q| q.key == key);
            }
        }
        "gap" => open = gaps(c, ws, None)?.iter().any(|g| g["key"] == key),
        "recurring" => open = find_subscriptions(c, ws)?.iter().any(|s| s.key() == key),
        _ => {}
    }
    if !open {
        return Err("This is no longer open.".into());
    }
    add_mark(c, ws, kind, key)?;
    Ok(json!({}))
}
