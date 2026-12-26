//! Finding the same transaction in two statements, and transfers between the user's own
//! accounts. The top half decides (pure functions), the bottom half reads and writes.
//! Only strong evidence links by itself; everything else counts twice until the user
//! decides.

use super::aggregate::date_ordinal;
use super::money::{decimals, to_major};
use super::*;
use std::collections::HashSet;

/// Days between two dates of what may be one transaction.
const WINDOW: i64 = 3;

/// A statement and the days it covers.
#[derive(Debug, Clone, PartialEq)]
struct Period {
    id: i64,
    start: i64,
    end: i64,
}

/// What one statement row, or a typed transaction (`statement: None`), says.
#[derive(Debug, Clone)]
struct Fact {
    txn: i64,
    statement: Option<Period>,
    day: i64,
    description: String,
    reference: Option<String>,
    amount: i64,
    is_in: bool,
    balance: Option<i64>,
}

/// One side of a possible transfer.
#[derive(Debug, Clone)]
struct Side {
    txn: i64,
    account: i64,
    currency: String,
    day: i64,
    amount: i64,
    is_in: bool,
    reference: Option<String>,
}

/// A reference that can identify a transaction: "FT-2611" but not "POS" or "0000".
fn reference(text: &str) -> Option<String> {
    let text = text.trim().to_uppercase();
    text.contains(|c| matches!(c, '1'..='9')).then_some(text)
}

fn equal<T: PartialEq>(a: &Option<T>, b: &Option<T>) -> bool {
    a.is_some() && a == b
}

fn by_day(facts: &[Fact]) -> HashMap<i64, Vec<&Fact>> {
    let mut out: HashMap<i64, Vec<&Fact>> = HashMap::new();
    for f in facts {
        out.entry(f.day).or_default().push(f);
    }
    out
}

/// Pairs `(old, new)` that are surely one transaction. `new` is one statement's rows,
/// `old` everything else in that account.
fn same(new: &[Fact], old: &[Fact]) -> Vec<(i64, i64)> {
    let old_by_day = by_day(old);
    let on = |day: i64| old_by_day.get(&day).into_iter().flatten().copied();
    let mut used: HashSet<i64> = HashSet::new();
    let mut pairs = Vec::new();
    let mut rest = Vec::new();
    for n in new {
        let found = on(n.day).find(|o| {
            o.statement.is_some()
                && (o.amount, o.is_in) == (n.amount, n.is_in)
                && (equal(&o.reference, &n.reference) || equal(&o.balance, &n.balance))
                && !used.contains(&o.txn)
        });
        match found {
            Some(o) => {
                used.insert(o.txn);
                pairs.push((o.txn, n.txn));
            }
            None => rest.push(n),
        }
    }

    // Without a reference or balance to compare, only a whole day that is equal in both files.
    let inside = |f: &Fact| {
        f.statement
            .as_ref()
            .is_some_and(|p| p.start < f.day && f.day < p.end)
    };
    let alike = |a: &Fact, b: &Fact| {
        (a.amount, a.is_in, &a.description) == (b.amount, b.is_in, &b.description)
    };
    let comparable = |a: &Fact, b: &Fact| {
        (a.reference.is_some() && b.reference.is_some())
            || (a.balance.is_some() && b.balance.is_some())
    };
    let new_by_day = by_day(new);
    for n in rest {
        let found = on(n.day).find(|o| {
            !used.contains(&o.txn)
                && alike(o, n)
                && !comparable(o, n)
                && inside(o)
                && inside(n)
                && {
                    let count_old = on(n.day)
                        .filter(|x| x.statement == o.statement && alike(x, n))
                        .count();
                    count_old == new_by_day[&n.day].iter().filter(|x| alike(x, n)).count()
                }
        });
        if let Some(o) = found {
            used.insert(o.txn);
            pairs.push((o.txn, n.txn));
        }
    }
    pairs
}

/// Could these two be one transaction at all? Statements that share no day can't show
/// the same row, and two typed entries are the user's own business.
fn may_overlap(a: &Fact, b: &Fact) -> bool {
    match (&a.statement, &b.statement) {
        (Some(a), Some(b)) => a.id != b.id && a.start <= b.end && b.start <= a.end,
        (a, b) => a.is_some() || b.is_some(),
    }
}

/// Pairs `(old, new, reason)` the user has to decide about: at most one per transaction,
/// closest first. `known` pairs were asked before.
fn likely(
    new: &[Fact],
    old: &[Fact],
    known: &HashSet<(i64, i64)>,
) -> Vec<(i64, i64, &'static str)> {
    let count = |facts: &[Fact]| {
        let mut out: HashMap<(Option<i64>, String), usize> = HashMap::new();
        for f in facts {
            if let Some(r) = &f.reference {
                *out.entry((f.statement.as_ref().map(|p| p.id), r.clone()))
                    .or_default() += 1;
            }
        }
        out
    };
    let (new_refs, old_refs) = (count(new), count(old));
    // A reference that a file repeats doesn't identify one transaction.
    let unique = |f: &Fact, refs: &HashMap<(Option<i64>, String), usize>| {
        f.reference
            .as_ref()
            .is_some_and(|r| refs[&(f.statement.as_ref().map(|p| p.id), r.clone())] == 1)
    };
    let old_by_day = by_day(old);
    let mut found = Vec::new();
    for n in new {
        for o in
            (n.day - WINDOW..=n.day + WINDOW).flat_map(|d| old_by_day.get(&d).into_iter().flatten())
        {
            if o.is_in != n.is_in || !may_overlap(o, n) || known.contains(&ordered(o.txn, n.txn)) {
                continue;
            }
            let reason = if o.amount == n.amount {
                "near"
            } else if equal(&o.reference, &n.reference)
                && unique(o, &old_refs)
                && unique(n, &new_refs)
            {
                "conflict"
            } else {
                continue;
            };
            let rank = (
                reason == "near",
                (o.day - n.day).abs(),
                o.description != n.description,
                o.txn,
                n.txn,
            );
            found.push((rank, (o.txn, n.txn, reason)));
        }
    }
    found.sort();
    let mut used = HashSet::new();
    found.retain(|(_, (o, n, _))| {
        let free = !used.contains(o) && !used.contains(n);
        if free {
            used.extend([*o, *n]);
        }
        free
    });
    found.into_iter().map(|(_, pair)| pair).collect()
}

/// Possible transfers `(out, in, sure)` between `new` and all `sides`. Every candidate is
/// listed; one is sure only if nothing else shares its reference.
fn transfers(
    new: &HashSet<i64>,
    sides: &[Side],
    rates: &Rates,
    known: &HashSet<(i64, i64)>,
) -> Vec<(i64, i64, bool)> {
    let mut by_day: HashMap<i64, Vec<&Side>> = HashMap::new();
    for s in sides {
        by_day.entry(s.day).or_default().push(s);
    }
    let agree = |a: &Side, b: &Side| {
        if a.currency == b.currency {
            return a.amount == b.amount;
        }
        let major = |s: &Side| to_major(s.amount, decimals(&s.currency));
        rates
            .get(&a.currency, &b.currency)
            .is_some_and(|rate| (major(a) * rate - major(b)).abs() <= 0.05 * major(b))
    };
    let mut seen = HashSet::new();
    let mut found: Vec<(&Side, &Side, bool)> = Vec::new();
    for n in sides.iter().filter(|s| new.contains(&s.txn)) {
        for o in
            (n.day - WINDOW..=n.day + WINDOW).flat_map(|d| by_day.get(&d).into_iter().flatten())
        {
            let (from, to) = if n.is_in { (*o, n) } else { (n, *o) };
            if from.is_in == to.is_in || from.account == to.account || !agree(from, to) {
                continue;
            }
            if !known.contains(&(from.txn, to.txn)) && seen.insert((from.txn, to.txn)) {
                found.push((
                    from,
                    to,
                    from.currency == to.currency && equal(&from.reference, &to.reference),
                ));
            }
        }
    }
    let mut proofs: HashMap<i64, usize> = HashMap::new();
    for (from, to, _) in found.iter().filter(|f| f.2) {
        *proofs.entry(from.txn).or_default() += 1;
        *proofs.entry(to.txn).or_default() += 1;
    }
    found
        .into_iter()
        .map(|(from, to, proof)| {
            (
                from.txn,
                to.txn,
                proof && proofs[&from.txn] == 1 && proofs[&to.txn] == 1,
            )
        })
        .collect()
}

fn ordered(a: i64, b: i64) -> (i64, i64) {
    (a.min(b), a.max(b))
}

// ---- in the database (inside the caller's transaction) ----

/// What matching did with new transactions.
#[derive(Default)]
pub(super) struct Linked {
    /// Rows that were already in the ledger.
    pub(super) matched: usize,
    /// Pairs waiting for the user.
    pub(super) waiting: usize,
}

/// Match a statement that was just written to the ledger.
pub(super) fn link_statement(
    c: &Connection,
    ws: &str,
    statement_id: i64,
) -> rusqlite::Result<Linked> {
    let (account, start, end): (i64, String, String) = c.query_row(
        "SELECT account_id, period_start, period_end FROM fin_statements WHERE id = ?1",
        [statement_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let (mut new, mut old): (Vec<Fact>, Vec<Fact>) = facts(c, account, &start, &end)?
        .into_iter()
        .partition(|f| f.statement.as_ref().is_some_and(|p| p.id == statement_id));
    let pairs = same(&new, &old);
    for (keep, extra) in &pairs {
        merge(c, *keep, *extra)?;
    }
    let done: HashSet<i64> = pairs.iter().flat_map(|(a, b)| [*a, *b]).collect();
    new.retain(|f| !done.contains(&f.txn));
    old.retain(|f| !done.contains(&f.txn));

    let mut waiting = suggest(c, ws, &likely(&new, &old, &known(c, ws, "same")?))?;
    waiting += link_transfers(
        c,
        ws,
        Some(new.iter().map(|f| f.txn).collect()),
        &start,
        &end,
    )?;
    Ok(Linked {
        matched: pairs.len(),
        waiting,
    })
}

/// Look for matches of one typed or changed transaction. Its open suggestions are redone.
pub(super) fn recheck(c: &Connection, ws: &str, txn: i64) -> rusqlite::Result<()> {
    c.execute(
        "DELETE FROM fin_matches WHERE status = 'suggested' AND ?1 IN (first_id, second_id)",
        [txn],
    )?;
    let (account, date): (i64, String) = c.query_row(
        "SELECT account_id, transaction_date FROM fin_transactions WHERE id = ?1",
        [txn],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let (new, old): (Vec<Fact>, Vec<Fact>) = facts(c, account, &date, &date)?
        .into_iter()
        .partition(|f| f.txn == txn);
    suggest(c, ws, &likely(&new, &old, &known(c, ws, "same")?))?;
    tidy(c, txn)?;
    link_transfers(c, ws, Some(HashSet::from([txn])), &date, &date)?;
    Ok(())
}

/// Look for transfers among everything that isn't one yet: a new exchange rate can make
/// more amounts agree.
pub(super) fn recheck_transfers(c: &Connection, ws: &str) -> rusqlite::Result<()> {
    link_transfers(c, ws, None, "0000-01-04", "9999-12-28").map(|_| ())
}

/// Every row and typed transaction of an account from `WINDOW` days before `start` to as
/// many after `end`.
fn facts(c: &Connection, account: i64, start: &str, end: &str) -> rusqlite::Result<Vec<Fact>> {
    let day = |text: String| date_ordinal(&text).unwrap_or_default();
    let words = |text: String| {
        text.to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut out: Vec<Fact> = c
        .prepare(
            "SELECT r.transaction_id, s.id, s.period_start, s.period_end, COALESCE(r.fixed_date, r.row_date) AS day,
                    COALESCE(r.fixed_description, r.description), r.reference,
                    COALESCE(r.fixed_amount_minor, r.amount_minor), COALESCE(r.fixed_direction, r.direction) = 'in',
                    r.balance_minor
             FROM fin_statements s JOIN fin_statement_rows r ON r.statement_id = s.id
             WHERE s.account_id = ?1 AND r.transaction_id IS NOT NULL
               AND day BETWEEN date(?2, ?4) AND date(?3, ?5)
             ORDER BY s.id, r.position",
        )?
        .query_map(params![account, start, end, format!("-{WINDOW} days"), format!("+{WINDOW} days")], |r| {
            Ok(Fact {
                txn: r.get(0)?,
                statement: Some(Period { id: r.get(1)?, start: day(r.get(2)?), end: day(r.get(3)?) }),
                day: day(r.get(4)?),
                description: words(r.get(5)?),
                reference: reference(&r.get::<_, String>(6)?),
                amount: r.get(7)?,
                is_in: r.get(8)?,
                balance: r.get(9)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let typed = c
        .prepare(
            "SELECT t.id, t.transaction_date, t.merchant, t.amount_minor, t.direction = 'in' FROM fin_transactions t
             WHERE t.account_id = ?1 AND t.transaction_date BETWEEN date(?2, ?4) AND date(?3, ?5)
               AND NOT EXISTS(SELECT 1 FROM fin_statement_rows r WHERE r.transaction_id = t.id)
             ORDER BY t.id",
        )?
        .query_map(params![account, start, end, format!("-{WINDOW} days"), format!("+{WINDOW} days")], |r| {
            Ok(Fact {
                txn: r.get(0)?,
                statement: None,
                day: day(r.get(1)?),
                description: words(r.get(2)?),
                reference: None,
                amount: r.get(3)?,
                is_in: r.get(4)?,
                balance: None,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    out.extend(typed);
    Ok(out)
}

/// Pairs already suggested or rejected.
fn known(c: &Connection, ws: &str, kind: &str) -> rusqlite::Result<HashSet<(i64, i64)>> {
    c.prepare("SELECT first_id, second_id FROM fin_matches WHERE workspace = ?1 AND kind = ?2")?
        .query_map(params![ws, kind], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
}

fn suggest(
    c: &Connection,
    ws: &str,
    pairs: &[(i64, i64, &'static str)],
) -> rusqlite::Result<usize> {
    for (a, b, reason) in pairs {
        let (first, second) = ordered(*a, *b);
        insert_match(c, ws, "same", "suggested", first, second, reason)?;
    }
    Ok(pairs.len())
}

fn insert_match(
    c: &Connection,
    ws: &str,
    kind: &str,
    status: &str,
    first: i64,
    second: i64,
    reason: &str,
) -> rusqlite::Result<usize> {
    c.prepare_cached("INSERT INTO fin_matches (workspace, kind, status, first_id, second_id, reason) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(kind, first_id, second_id) DO UPDATE SET status = 'rejected' WHERE excluded.status = 'rejected'")?.execute(params![ws, kind, status, first, second, reason],
    )
}

/// Find transfers of `new` transactions (`None`: all) between the two dates. Returns how
/// many wait for the user.
fn link_transfers(
    c: &Connection,
    ws: &str,
    new: Option<HashSet<i64>>,
    start: &str,
    end: &str,
) -> rusqlite::Result<usize> {
    let sides: Vec<Side> = c
        .prepare(
            "SELECT t.id, t.account_id, a.currency, t.transaction_date, t.amount_minor, t.direction = 'in',
                    COALESCE((SELECT r.reference FROM fin_statement_rows r
                              WHERE r.transaction_id = t.id AND r.reference != '' LIMIT 1), '')
             FROM fin_transactions t JOIN fin_accounts a ON a.id = t.account_id
             WHERE t.workspace = ?1 AND t.transfer_id IS NULL
               AND t.transaction_date BETWEEN date(?2, ?4) AND date(?3, ?5)
             ORDER BY t.id",
        )?
        .query_map(params![ws, start, end, format!("-{WINDOW} days"), format!("+{WINDOW} days")], |r| {
            Ok(Side {
                txn: r.get(0)?,
                account: r.get(1)?,
                currency: r.get(2)?,
                day: date_ordinal(&r.get::<_, String>(3)?).unwrap_or_default(),
                amount: r.get(4)?,
                is_in: r.get(5)?,
                reference: reference(&r.get::<_, String>(6)?),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let new = new.unwrap_or_else(|| sides.iter().map(|s| s.txn).collect());
    let found = transfers(
        &new,
        &sides,
        &load_rates(c, ws)?,
        &known(c, ws, "transfer")?,
    );
    let mut linked = HashSet::new();
    for (from, to, _) in found.iter().filter(|f| f.2) {
        make_transfer(c, ws, *from, *to)?;
        linked.extend([*from, *to]);
    }
    let mut waiting = 0;
    for (from, to, _) in found
        .iter()
        .filter(|(a, b, _)| !linked.contains(a) && !linked.contains(b))
    {
        waiting += insert_match(c, ws, "transfer", "suggested", *from, *to, "transfer")?;
    }
    Ok(waiting)
}

/// Two entries are one transaction: keep the first with its category, date and text, and
/// let it stand for the rows of both.
fn merge(c: &Connection, keep: i64, extra: i64) -> rusqlite::Result<()> {
    c.prepare_cached(
        "UPDATE fin_statement_rows SET transaction_id = ?1 WHERE transaction_id = ?2",
    )?
    .execute([keep, extra])?;
    c.prepare_cached("UPDATE fin_transactions SET category_id = COALESCE(category_id, (SELECT category_id FROM fin_transactions WHERE id = ?2))
         WHERE id = ?1")?.execute([keep, extra],
    )?;

    let transfer_of = |id: i64| {
        c.prepare_cached("SELECT transfer_id FROM fin_transactions WHERE id = ?1")?
            .query_row([id], |r| r.get::<_, Option<i64>>(0))
    };
    if let Some(transfer) = transfer_of(extra)? {
        c.prepare_cached("UPDATE fin_transactions SET transfer_id = NULL WHERE id = ?1")?
            .execute([extra])?;
        if transfer_of(keep)?.is_none() {
            c.prepare_cached("UPDATE fin_transactions SET transfer_id = ?2 WHERE id = ?1")?
                .execute([keep, transfer])?;
        } else {
            // Both were transfers: the other end is a duplicate too, and is asked about on its own.
            c.prepare_cached(
                "UPDATE fin_transactions SET transfer_id = NULL WHERE transfer_id = ?1",
            )?
            .execute([transfer])?;
            c.prepare_cached("DELETE FROM fin_transfers WHERE id = ?1")?
                .execute([transfer])?;
        }
    }

    // Open questions and earlier answers about the removed entry now concern the kept one.
    let moved: Vec<(String, String, String, i64, i64, String)> = c
        .prepare_cached("SELECT workspace, kind, status, first_id, second_id, reason FROM fin_matches WHERE ?1 IN (first_id, second_id)")?
        .query_map([extra], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (ws, kind, status, a, b, reason) in moved {
        let to_kept = |id: i64| if id == extra { keep } else { id };
        let (mut first, mut second) = (to_kept(a), to_kept(b));
        if kind == "same" {
            (first, second) = ordered(first, second);
        }
        if first != second {
            insert_match(c, &ws, &kind, &status, first, second, &reason)?;
        }
    }
    c.prepare_cached("DELETE FROM fin_transactions WHERE id = ?1")?
        .execute([extra])?;
    tidy(c, keep)
}

fn make_transfer(c: &Connection, ws: &str, from: i64, to: i64) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO fin_transfers (workspace, transfer_date) SELECT ?1, transaction_date FROM fin_transactions WHERE id = ?2",
        params![ws, from],
    )?;
    let id = c.last_insert_rowid();
    c.execute(
        "UPDATE fin_transactions SET transfer_id = ?1 WHERE id IN (?2, ?3)",
        [id, from, to],
    )?;
    tidy(c, from)?;
    tidy(c, to)
}

/// Drop suggestions about `txn` that can no longer be true: it is in a transfer already,
/// or both entries are rows of one statement.
fn tidy(c: &Connection, txn: i64) -> rusqlite::Result<()> {
    c.prepare_cached("DELETE FROM fin_matches WHERE status = 'suggested' AND ?1 IN (first_id, second_id) AND CASE kind
           WHEN 'transfer' THEN EXISTS(SELECT 1 FROM fin_transactions
                                       WHERE id IN (first_id, second_id) AND transfer_id IS NOT NULL)
           ELSE EXISTS(SELECT 1 FROM fin_statement_rows x JOIN fin_statement_rows y ON x.statement_id = y.statement_id
                       WHERE x.transaction_id = first_id AND y.transaction_id = second_id) END")?.execute([txn],
    )?;
    Ok(())
}

// ---- the user's decisions ----

/// What waits for a decision (the first 200), and where a statement seems to be missing.
pub(super) fn list_reviews(data: &DataStore) -> Result<Value, String> {
    ensure(data)?;
    let ws = data.workspace().to_string();
    sql(data, |c| {
        let mut side = c.prepare(
            "SELECT t.transaction_date, t.merchant, t.amount_minor, t.direction, a.name, a.currency, s.id, s.file_name
             FROM fin_transactions t JOIN fin_accounts a ON a.id = t.account_id
             LEFT JOIN fin_statement_rows r ON r.transaction_id = t.id
             LEFT JOIN fin_statements s ON s.id = r.statement_id
             WHERE t.id = ?1 ORDER BY s.id LIMIT 1",
        )?;
        let mut side = |id: i64| {
            side.query_row([id], |r| {
                let currency: String = r.get(5)?;
                Ok(json!({
                    "id": id, "date": r.get::<_, String>(0)?, "description": r.get::<_, String>(1)?,
                    "amount": to_major(r.get(2)?, decimals(&currency)), "direction": r.get::<_, String>(3)?,
                    "account": r.get::<_, String>(4)?, "currency": currency,
                    // Both null: typed by the user.
                    "statement_id": r.get::<_, Option<i64>>(6)?, "file": r.get::<_, Option<String>>(7)?,
                }))
            })
        };
        let matches: Vec<Value> = c
            .prepare(
                "SELECT id, kind, reason, first_id, second_id FROM fin_matches
                 WHERE workspace = ?1 AND status = 'suggested' ORDER BY kind, id LIMIT 200",
            )?
            .query_map([&ws], |r| {
                Ok(json!({
                    "id": r.get::<_, i64>(0)?, "kind": r.get::<_, String>(1)?, "reason": r.get::<_, String>(2)?,
                    "first": side(r.get(3)?)?, "second": side(r.get(4)?)?,
                }))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(json!({ "matches": matches, "quality": quality(c, &ws, None)? }))
    })
}

/// The question to ask before the AI confirms the match `id`.
pub(super) fn question(data: &DataStore, id: i64) -> Option<String> {
    let open = list_reviews(data).ok()?;
    let m = open["matches"]
        .as_array()?
        .iter()
        .find(|m| m["id"] == json!(id))?
        .clone();
    let side = |s: &Value| {
        let text = |k: &str| s[k].as_str().unwrap_or_default().to_string();
        format!(
            "{} {}, {} {} ({})",
            text("date"),
            text("description"),
            s["amount"],
            text("currency"),
            text("account")
        )
    };
    let ask = if m["kind"] == json!("same") {
        "Count these as one transaction?"
    } else {
        "Is this a transfer between your accounts?"
    };
    Some(format!(
        "{ask}\n{}\n{}",
        side(&m["first"]),
        side(&m["second"])
    ))
}

/// Confirm the matches `args.ids`. One that an earlier one in the list settled is skipped.
pub(super) fn confirm(data: &DataStore, args: &Value) -> Result<Value, String> {
    decide(data, args, |c, ws, _, kind, first, second| match kind {
        "same" => merge(c, first, second),
        _ => make_transfer(c, ws, first, second),
    })
}

/// These are not the same, or not a transfer. Never suggested again.
pub(super) fn reject(data: &DataStore, args: &Value) -> Result<Value, String> {
    decide(data, args, |c, _, id, _, _, _| {
        c.execute(
            "UPDATE fin_matches SET status = 'rejected' WHERE id = ?1",
            [id],
        )
        .map(|_| ())
    })
}

fn decide(
    data: &DataStore,
    args: &Value,
    act: impl Fn(&Connection, &str, i64, &str, i64, i64) -> rusqlite::Result<()>,
) -> Result<Value, String> {
    ensure(data)?;
    let ws = data.workspace().to_string();
    let ids: Vec<i64> = list(args, "ids")?
        .iter()
        .filter_map(|v| v.as_i64())
        .collect();
    let done = sql(data, |c| {
        let tx = c.unchecked_transaction()?;
        let mut done = 0;
        for id in ids {
            let found: Option<(String, i64, i64)> = tx
                .query_row(
                    "SELECT kind, first_id, second_id FROM fin_matches WHERE id = ?1 AND workspace = ?2 AND status = 'suggested'",
                    params![id, ws],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            if let Some((kind, first, second)) = found {
                act(&tx, &ws, id, &kind, first, second)?;
                done += 1;
            }
        }
        tx.commit()?;
        Ok(done)
    })?;
    if done == 0 {
        return Err("this was already decided".to_string());
    }
    list_reviews(data)
}

/// How far the totals can be trusted, for one currency or all.
pub(super) fn quality(c: &Connection, ws: &str, currency: Option<&str>) -> rusqlite::Result<Value> {
    let waiting: i64 = c.query_row(
        "SELECT COUNT(*) FROM fin_matches m WHERE m.workspace = ?1 AND m.status = 'suggested'
           AND (?2 IS NULL OR EXISTS(SELECT 1 FROM fin_transactions t JOIN fin_accounts a ON a.id = t.account_id
                                     WHERE t.id IN (m.first_id, m.second_id) AND a.currency = ?2))",
        params![ws, currency],
        |r| r.get(0),
    )?;
    // account, status, start, end, opening, closing
    type Known = (String, String, String, String, Option<i64>, Option<i64>);
    let statements: Vec<Known> = c
        .prepare(
            "SELECT a.name, s.status, s.period_start, s.period_end, s.opening_minor, s.closing_minor
             FROM fin_statements s JOIN fin_accounts a ON a.id = s.account_id
             WHERE s.workspace = ?1 AND (?2 IS NULL OR a.currency = ?2)
             ORDER BY a.id, s.period_start, s.period_end",
        )?
        .query_map(params![ws, currency], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let count = |wanted: &[&str]| {
        statements
            .iter()
            .filter(|s| wanted.contains(&s.1.as_str()))
            .count()
    };

    let mut gaps = Vec::new();
    // The statement that reaches furthest so far: account, end, closing balance.
    let mut last: Option<(&str, &str, Option<i64>)> = None;
    for (account, status, start, end, opening, closing) in &statements {
        if status == "held" {
            continue;
        }
        if let Some((_, until, before)) = last.filter(|l| l.0 == account) {
            if start.as_str() > until && before.is_some() && opening.is_some() && before != *opening
            {
                gaps.push(json!({ "account": account, "from": until, "to": start }));
            }
            if end.as_str() <= until {
                continue;
            }
        }
        last = Some((account, end, *closing));
    }
    Ok(json!({
        "matches_waiting": waiting, "held_statements": count(&["held"]),
        "unverified_statements": count(&["unverified", "accepted"]), "gaps": gaps,
    }))
}

#[cfg(test)]
#[path = "matching_tests.rs"]
pub(super) mod tests;
