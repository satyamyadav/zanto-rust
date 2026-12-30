//! Finding the same transaction in two statements, and transfers between the user's own
//! accounts. The top half decides (pure functions), the bottom half reads and writes.
//! Only strong evidence links by itself; everything else counts twice until the user
//! decides.

use super::*;
use std::collections::HashSet;

/// Days between two dates of what may be one transaction.
const WINDOW: i64 = 3;

/// Days between a typed payment and the row that may be it, though they weren't paired by `WINDOW`.
const TWIN_DAYS: i64 = 10;

/// A payment can be booked days after it was typed. Without a twin it is asked about only if the
/// statements go on this long after its day.
const LATE_DAYS: i64 = 4;

/// A statement and the days it covers.
#[derive(Debug, Clone, PartialEq)]
struct Period {
    id: i64,
    start: i64,
    end: i64,
}

/// What one statement row says, or a payment that no statement of this account holds
/// (`statement: None`).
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
    /// The user deleted it. It still answers for its row, but nobody is asked about it.
    deleted: bool,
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

/// The file has the whole day, not only the part before or after it was made.
fn inside(f: &Fact) -> bool {
    f.statement
        .as_ref()
        .is_some_and(|p| p.start < f.day && f.day < p.end)
}

/// Both have a reference or a balance, so these tell if they are the same.
fn comparable(a: &Fact, b: &Fact) -> bool {
    (a.reference.is_some() && b.reference.is_some()) || (a.balance.is_some() && b.balance.is_some())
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
    let alike = |a: &Fact, b: &Fact| {
        (a.amount, a.is_in, &a.description) == (b.amount, b.is_in, &b.description)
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

/// Pairs `(old, new)` of what is left where the user deleted `old`: it doesn't come back. A
/// payment that is still there goes first, so an equal one that was never deleted is not lost.
fn deleted(new: &[Fact], old: &[Fact], pairs: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    if !old.iter().any(|f| f.deleted) {
        return out;
    }
    let mut used: HashSet<i64> = pairs.iter().flat_map(|(a, b)| [*a, *b]).collect();
    let old_by_day = by_day(old);
    // First those with the same text. Another text only where the other file has the whole day.
    for same_text in [true, false] {
        for n in new {
            let equal = |f: &Fact| {
                !used.contains(&f.txn) && (f.day, f.amount, f.is_in) == (n.day, n.amount, n.is_in)
            };
            let on_day = || {
                old_by_day
                    .get(&n.day)
                    .into_iter()
                    .flatten()
                    .filter(|o| equal(o))
            };
            let kept = on_day().filter(|o| !o.deleted).count();
            if used.contains(&n.txn) || new.iter().filter(|n| equal(n)).count() <= kept {
                continue;
            }
            let gone = on_day().find(|o| {
                o.deleted
                    && !comparable(o, n)
                    && if same_text {
                        o.description == n.description
                    } else {
                        inside(o)
                    }
            });
            if let Some(o) = gone {
                out.push((o.txn, n.txn));
                used.extend([o.txn, n.txn]);
            }
        }
    }
    out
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
/// listed; one is sure only by a reference that nothing else has.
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
    let mut uses: HashMap<&str, usize> = HashMap::new();
    for r in sides.iter().filter_map(|s| s.reference.as_deref()) {
        *uses.entry(r).or_default() += 1;
    }
    // Long enough to be no accident, and only on these two.
    let identifies = |s: &Side| {
        let is_long = |r: &&str| r.chars().filter(|c| c.is_alphanumeric()).count() >= 6;
        s.reference
            .as_deref()
            .filter(is_long)
            .is_some_and(|r| uses[r] == 2)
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
                    from.currency == to.currency
                        && equal(&from.reference, &to.reference)
                        && identifies(from),
                ));
            }
        }
    }
    found
        .into_iter()
        .map(|(from, to, sure)| (from.txn, to.txn, sure))
        .collect()
}

fn ordered(a: i64, b: i64) -> (i64, i64) {
    (a.min(b), a.max(b))
}

// ---- typed payments that a checked statement doesn't have ----

/// A statement whose balance adds up: it lists everything in its days.
#[derive(Debug, Clone)]
struct Checked {
    start: i64,
    end: i64,
    opening: Option<i64>,
    closing: Option<i64>,
}

/// A typed payment that no statement holds and that may be asked about.
struct Typed {
    txn: i64,
    day: i64,
    amount: i64,
    is_in: bool,
    words: HashSet<String>,
}

/// A statement row that a typed payment may be.
struct Row {
    txn: i64,
    day: i64,
    amount: i64,
    is_in: bool,
    words: HashSet<String>,
    /// Open in another question, deleted or moved away: nothing is asked about what it may be.
    busy: bool,
}

/// The words of a name that can say what was paid: no short ones, no numbers, and none that
/// stand in every kind of bank line.
fn words(name: &str) -> HashSet<String> {
    const ANY: [&str; 9] = [
        "the", "and", "for", "pos", "card", "debit", "direct", "payment", "transfer",
    ];
    shop(name)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 2 && w.chars().any(char::is_alphabetic) && !ANY.contains(w))
        .map(str::to_string)
        .collect()
}

/// The days that are listed completely, as `(first, last)`. `statements` are in the order of
/// their start. `typed_balance` is `(day, amount)` of a balance the user typed. Equal balances
/// say that nothing happened between them only if they aren't 0: a card that is paid off is at 0
/// after a whole month of payments too.
fn covered(statements: &[Checked], typed_balance: Option<(i64, i64)>) -> Vec<(i64, i64)> {
    let mut out: Vec<(i64, i64)> = Vec::new();
    // What the statement that reaches furthest ends with.
    let mut closing = None;
    let unchanged = |a: Option<i64>, b: Option<i64>| a == b && a.is_some_and(|a| a != 0);
    for s in statements {
        match out.last_mut() {
            // No day between them, or the balance stayed the same over the days between.
            Some(run) if s.start <= run.1 + 1 || unchanged(closing, s.opening) => {
                if s.end > run.1 {
                    (run.1, closing) = (s.end, s.closing);
                }
            }
            _ => {
                // The first day of a file may be cut, unless a balance says where it began.
                let from = match typed_balance {
                    Some((day, amount)) if day < s.start && unchanged(Some(amount), s.opening) => {
                        day + 1
                    }
                    _ => s.start + 1,
                };
                out.push((from, s.end));
                closing = s.closing;
            }
        }
    }
    out
}

/// What to ask: `(typed, row)` if they may be one, `(typed, typed)` if no row can be it.
/// One row is the twin of one typed payment: one whose name shares a word, then the closest
/// amount, then day. The closest amount alone is often a look-alike by chance.
fn unlisted(typed: &[Typed], rows: &[Row], days: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let mut by_day: HashMap<i64, Vec<&Row>> = HashMap::new();
    for r in rows {
        by_day.entry(r.day).or_default().push(r);
    }
    let mut twins = Vec::new();
    // In the covered days, with the last of them.
    let mut inside = Vec::new();
    let mut unsure = HashSet::new();
    for t in typed {
        let ends = days.iter().filter(|d| (d.0..=d.1).contains(&t.day));
        let Some(end) = ends.map(|d| d.1).max() else {
            continue;
        };
        inside.push((t, end));
        for r in (t.day - TWIN_DAYS..=t.day + TWIN_DAYS)
            .flat_map(|d| by_day.get(&d).into_iter().flatten())
        {
            let apart = (t.amount - r.amount).abs();
            // At most 5% of what the statement says.
            if r.is_in != t.is_in || i128::from(apart) * 20 > i128::from(r.amount) {
                continue;
            }
            if r.busy {
                unsure.insert(t.txn);
            } else {
                let other = t.words.is_disjoint(&r.words);
                twins.push((other, apart, (t.day - r.day).abs(), t.txn, r.txn));
            }
        }
    }
    twins.sort_unstable();
    let (mut asked, mut used) = (HashSet::new(), HashSet::new());
    let mut out = Vec::new();
    for (.., t, r) in twins {
        if !asked.contains(&t) && !used.contains(&r) {
            asked.insert(t);
            used.insert(r);
            out.push((t, r));
        }
    }
    for (t, end) in inside {
        if !asked.contains(&t.txn) && !unsure.contains(&t.txn) && t.day <= end - LATE_DAYS {
            out.push((t.txn, t.txn));
        }
    }
    out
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
    let mut pairs = same(&new, &old);
    pairs.extend(deleted(&new, &old, &pairs));
    for (keep, extra) in &pairs {
        merge(c, *keep, *extra, false)?;
    }
    let done: HashSet<i64> = pairs.iter().flat_map(|(a, b)| [*a, *b]).collect();
    new.retain(|f| !done.contains(&f.txn));
    old.retain(|f| !done.contains(&f.txn) && !f.deleted);

    let mut waiting = suggest(c, ws, &likely(&new, &old, &known(c, ws, "same")?))?;
    waiting += link_transfers(
        c,
        ws,
        Some(new.iter().map(|f| f.txn).collect()),
        &start,
        &end,
    )?;
    // Last: a payment with an open pair isn't asked about.
    waiting += ask_typed_all(c, ws)?;
    Ok(Linked {
        matched: pairs.len(),
        waiting,
    })
}

/// Look for matches of one typed or changed transaction. Its open suggestions are redone, and
/// the questions about typed payments.
pub(super) fn recheck(c: &Connection, ws: &str, txn: i64) -> rusqlite::Result<()> {
    look_again(c, ws, txn)?;
    ask_typed_all(c, ws).map(drop)
}

/// `recheck` without the questions about typed payments, for a caller that asks them once after
/// many of these.
pub(super) fn look_again(c: &Connection, ws: &str, txn: i64) -> rusqlite::Result<()> {
    c.execute(
        "DELETE FROM fin_matches WHERE status = 'suggested' AND ?1 IN (first_id, second_id)",
        [txn],
    )?;
    // Its statement rows keep the day and account of the file, whatever the user changed.
    let (mut accounts, start, end): (Vec<i64>, String, String) = c.query_row(
        "SELECT t.account_id, s.account_id, MIN(t.transaction_date, COALESCE(MIN(r.row_date), '9')),
                MAX(t.transaction_date, COALESCE(MAX(r.row_date), ''))
         FROM fin_transactions t LEFT JOIN fin_statement_rows r ON r.transaction_id = t.id
         LEFT JOIN fin_statements s ON s.id = r.statement_id WHERE t.id = ?1",
        [txn],
        |r| {
            let accounts = [r.get(0)?, r.get::<_, Option<i64>>(1)?];
            Ok((accounts.into_iter().flatten().collect(), r.get(2)?, r.get(3)?))
        },
    )?;
    accounts.dedup();
    for account in accounts {
        let (new, old): (Vec<Fact>, Vec<Fact>) = facts(c, account, &start, &end)?
            .into_iter()
            .filter(|f| !f.deleted)
            .partition(|f| f.txn == txn);
        suggest(c, ws, &likely(&new, &old, &known(c, ws, "same")?))?;
    }
    tidy(c, txn)?;
    link_transfers(c, ws, Some(HashSet::from([txn])), &start, &end)?;
    Ok(())
}

/// Look for transfers among everything that isn't one yet: a new exchange rate can make
/// more amounts agree.
pub(super) fn recheck_transfers(c: &Connection, ws: &str) -> rusqlite::Result<()> {
    link_transfers(c, ws, None, "0000-01-04", "9999-12-28")?;
    ask_typed_all(c, ws).map(drop)
}

/// Redo the questions about the typed payments of `account` that a checked statement should list
/// and doesn't (`covered`, `unlisted`). They are rows of `fin_matches` of the kind "same": reason
/// "statement" with the row that may be it, reason "missing" with the typed payment twice. One
/// that still holds keeps its id. Quiet about a payment that has an open pair, or that the user
/// answered "different" or "keep". Returns how many are new.
///
/// Every change of payments, statements, pairs or a typed balance ends with `ask_typed_all`.
fn ask_typed(c: &Connection, ws: &str, account: i64) -> rusqlite::Result<usize> {
    let day = |text: String| date_ordinal(&text).unwrap_or_default();
    let (mut answered, mut open) = (HashSet::new(), HashSet::new());
    let mut asked: HashMap<(i64, i64), (i64, String)> = HashMap::new();
    let mut read = c.prepare_cached(
        "SELECT m.id, m.kind, m.status, m.reason, m.first_id, m.second_id, t.account_id
         FROM fin_matches m JOIN fin_transactions t ON t.id = m.first_id WHERE m.workspace = ?1",
    )?;
    let mut matches = read.query([ws])?;
    while let Some(r) = matches.next()? {
        let (kind, status, reason): (String, String, String) = (r.get(1)?, r.get(2)?, r.get(3)?);
        let pair: (i64, i64) = (r.get(4)?, r.get(5)?);
        if status == "rejected" {
            if kind == "same" {
                answered.extend([pair.0, pair.1]);
            }
        } else if kind == "same" && matches!(reason.as_str(), "statement" | "missing") {
            if r.get::<_, i64>(6)? == account {
                asked.insert(pair, (r.get(0)?, reason));
            }
        } else {
            open.extend([pair.0, pair.1]);
        }
    }

    let statements: Vec<Checked> = c
        .prepare_cached(
            "SELECT period_start, period_end, opening_minor, closing_minor FROM fin_statements
             WHERE account_id = ?1 AND status = 'verified' ORDER BY period_start, period_end, id",
        )?
        .query_map([account], |r| {
            Ok(Checked {
                start: day(r.get(0)?),
                end: day(r.get(1)?),
                opening: r.get(2)?,
                closing: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let typed_balance = c
        .prepare_cached(
            "SELECT anchor_date, anchor_minor FROM fin_accounts
             WHERE id = ?1 AND anchor_statement_id IS NULL AND anchor_date IS NOT NULL",
        )?
        .query_row([account], |r| Ok((day(r.get(0)?), r.get(1)?)))
        .optional()?;
    let days = covered(&statements, typed_balance);

    let mut typed = Vec::new();
    let (mut first, mut last) = (String::new(), String::new());
    if !days.is_empty() {
        let mut read = c.prepare_cached(
            "SELECT t.id, t.transaction_date, t.amount_minor, t.direction = 'in', t.merchant
             FROM fin_transactions t
             WHERE t.account_id = ?1 AND t.source = 'manual' AND t.deleted_at IS NULL
               AND NOT EXISTS(SELECT 1 FROM fin_statement_rows r WHERE r.transaction_id = t.id)",
        )?;
        let mut rows = read.query([account])?;
        while let Some(r) = rows.next()? {
            let (txn, date): (i64, String) = (r.get(0)?, r.get(1)?);
            if answered.contains(&txn) || open.contains(&txn) {
                continue;
            }
            if first.is_empty() || date < first {
                first.clone_from(&date);
            }
            if date > last {
                last.clone_from(&date);
            }
            typed.push(Typed {
                txn,
                day: day(date),
                amount: r.get(2)?,
                is_in: r.get(3)?,
                words: words(&r.get::<_, String>(4)?),
            });
        }
    }

    let mut wanted = Vec::new();
    if !typed.is_empty() {
        // A row that already stands for a typed payment (`source`) is not free for another. Its
        // day and amount are those of its payment now, with the user's corrections.
        let mut read = c.prepare_cached(
            "SELECT r.transaction_id, t.transaction_date AS day, t.amount_minor, t.direction = 'in',
                    t.deleted_at IS NOT NULL OR t.account_id != s.account_id, t.merchant
             FROM fin_statements s JOIN fin_statement_rows r ON r.statement_id = s.id
             JOIN fin_transactions t ON t.id = r.transaction_id
             WHERE s.account_id = ?1 AND (t.source = 'import' OR t.deleted_at IS NOT NULL)
               AND day BETWEEN date(?2, ?4) AND date(?3, ?5)",
        )?;
        let rows: Vec<Row> = read
            .query_map(
                params![
                    account,
                    first,
                    last,
                    format!("-{TWIN_DAYS} days"),
                    format!("+{TWIN_DAYS} days")
                ],
                |r| {
                    let txn = r.get(0)?;
                    Ok(Row {
                        txn,
                        day: day(r.get(1)?),
                        amount: r.get(2)?,
                        is_in: r.get(3)?,
                        words: words(&r.get::<_, String>(5)?),
                        busy: r.get::<_, bool>(4)? || open.contains(&txn),
                    })
                },
            )?
            .collect::<rusqlite::Result<_>>()?;
        wanted = unlisted(&typed, &rows, &days);
    }

    let mut new = Vec::new();
    for (typed, row) in wanted {
        let reason = if typed == row { "missing" } else { "statement" };
        let pair = ordered(typed, row);
        match asked.get(&pair) {
            Some((_, old)) if old == reason => {
                asked.remove(&pair);
            }
            _ => new.push((pair.0, pair.1, reason)),
        }
    }
    for (id, _) in asked.values() {
        c.prepare_cached("DELETE FROM fin_matches WHERE id = ?1")?
            .execute([id])?;
    }
    new.sort_unstable();
    suggest(c, ws, &new)
}

/// `ask_typed` for every account that has a checked statement or such a question. A pair of one
/// account can silence a question of another, so all of them.
pub(super) fn ask_typed_all(c: &Connection, ws: &str) -> rusqlite::Result<usize> {
    let accounts: Vec<i64> = c
        .prepare_cached(
            "SELECT account_id FROM fin_statements WHERE workspace = ?1 AND status = 'verified'
             UNION SELECT t.account_id FROM fin_matches m JOIN fin_transactions t ON t.id = m.first_id
                   WHERE m.workspace = ?1 AND m.status = 'suggested' AND m.reason IN ('statement', 'missing')",
        )?
        .query_map([ws], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut new = 0;
    for account in accounts {
        new += ask_typed(c, ws, account)?;
    }
    Ok(new)
}

/// Every row, and every payment that was typed or moved into an account, from `WINDOW` days
/// before `start` to as many after `end`.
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
                    r.balance_minor, t.deleted_at IS NOT NULL
             FROM fin_statements s JOIN fin_statement_rows r ON r.statement_id = s.id
             JOIN fin_transactions t ON t.id = r.transaction_id
             WHERE s.account_id = ?1 AND day BETWEEN date(?2, ?4) AND date(?3, ?5)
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
                deleted: r.get(10)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let typed = c
        .prepare(
            "SELECT t.id, t.transaction_date, t.merchant, t.amount_minor, t.direction = 'in' FROM fin_ledger t
             WHERE t.account_id = ?1 AND t.transaction_date BETWEEN date(?2, ?4) AND date(?3, ?5)
               AND NOT EXISTS(SELECT 1 FROM fin_statement_rows r JOIN fin_statements s ON s.id = r.statement_id
                              WHERE r.transaction_id = t.id AND s.account_id = ?1)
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
                deleted: false,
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

pub(super) fn insert_match(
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
             FROM fin_ledger t JOIN fin_accounts a ON a.id = t.account_id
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

/// Whatever the user typed or corrected in `extra` goes to `keep`, unless it was corrected
/// there too. Before the rows of `extra` move: they show what was printed.
fn keep_corrections(c: &Connection, keep: i64, extra: i64) -> rusqlite::Result<()> {
    let is_transfer =
        "EXISTS(SELECT 1 FROM fin_transactions WHERE id IN (?1, ?2) AND transfer_id IS NOT NULL)";
    for (field, printed) in [
        ("merchant", "r.description"),
        ("transaction_date", "r.row_date"),
        ("amount_minor", "r.amount_minor"),
        ("direction", "r.direction"),
        (
            "account_id",
            "(SELECT account_id FROM fin_statements WHERE id = r.statement_id)",
        ),
    ] {
        let by_user = |t: &str| {
            format!(
                "({t}.{field} != '' AND ({t}.source = 'manual' OR NOT EXISTS(SELECT 1 FROM fin_statement_rows r
                 WHERE r.transaction_id = {t}.id AND {printed} = {t}.{field})))"
            )
        };
        // Both sides of a transfer agree on these: the side that is in one decides.
        let takes = match field {
            "merchant" | "transaction_date" => format!(
                "k.{field} = '' OR ({} AND NOT {})",
                by_user("x"),
                by_user("k")
            ),
            _ => format!(
                "CASE WHEN {is_transfer} THEN k.transfer_id IS NULL ELSE {} AND NOT {} END",
                by_user("x"),
                by_user("k")
            ),
        };
        c.prepare_cached(&format!(
            "UPDATE fin_transactions AS k SET {field} = x.{field} FROM fin_transactions x WHERE k.id = ?1 AND x.id = ?2 AND ({takes})"
        ))?
        .execute([keep, extra])?;
    }
    c.prepare_cached(
        "UPDATE fin_transactions AS k SET
           source = CASE x.source WHEN 'manual' THEN x.source ELSE k.source END,
           notes = CASE WHEN x.notes IN ('', k.notes) THEN k.notes WHEN k.notes = '' THEN x.notes
                        ELSE k.notes || char(10) || x.notes END,
           excluded = COALESCE(k.excluded, x.excluded), edited_at = COALESCE(k.edited_at, x.edited_at),
           after_anchor = MAX(k.after_anchor, x.after_anchor), category_id = g.category_id, category_by = g.category_by
         FROM fin_transactions x, fin_transactions g
         WHERE k.id = ?1 AND x.id = ?2
           AND g.id = (SELECT id FROM fin_transactions WHERE id IN (?1, ?2)
                       ORDER BY category_by IS 'user' DESC, category_id IS NOT NULL DESC, source = 'manual' DESC, id = ?1 DESC LIMIT 1)",
    )?
    .execute([keep, extra])?;
    Ok(())
}

/// `keep_corrections` for two entries that the user said are one. On top of a typed balance, as
/// `balances` counts, the one that stays is what either of them was, or what its day says: if
/// either was and its day is not after the balance's, it takes that day, marked. If neither was,
/// its mark and the time it was typed say nothing any more (as in `restate`).
fn keep_counted(c: &Connection, keep: i64, extra: i64) -> rusqlite::Result<()> {
    // Read first: the corrections change the day, and who typed it.
    let on_top: Vec<i64> = c
        .prepare_cached(
            "SELECT t.account_id FROM fin_transactions t JOIN fin_accounts a ON a.id = t.account_id
             WHERE t.id IN (?1, ?2) AND (t.transaction_date > a.anchor_date
               OR (t.transaction_date = a.anchor_date
                   AND (t.after_anchor OR COALESCE(t.source = 'manual' AND t.created_at > a.anchor_at, 0))))",
        )?
        .query_map([keep, extra], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    keep_corrections(c, keep, extra)?;
    // Not for the balance of a statement: the user didn't type that one.
    c.prepare_cached(
        "UPDATE fin_transactions AS t SET
           transaction_date = CASE WHEN t.account_id IS ?2 OR t.account_id IS ?3 THEN a.anchor_date
                              ELSE t.transaction_date END,
           after_anchor = t.account_id IS ?2 OR t.account_id IS ?3,
           created_at = CASE WHEN t.account_id IS ?2 OR t.account_id IS ?3 THEN t.created_at ELSE 0 END
         FROM fin_accounts a
         WHERE t.id = ?1 AND a.id = t.account_id AND a.anchor_statement_id IS NULL
           AND t.transaction_date <= a.anchor_date",
    )?
    .execute(params![keep, on_top.first(), on_top.get(1)])?;
    Ok(())
}

/// Two entries are one transaction: keep the first, and let it stand for the rows of both.
/// `asked`: the user said so (`keep_counted`). Without that no day that the user typed or
/// corrected is moved.
fn merge(c: &Connection, keep: i64, extra: i64, asked: bool) -> rusqlite::Result<()> {
    match asked {
        true => keep_counted(c, keep, extra)?,
        false => keep_corrections(c, keep, extra)?,
    }
    c.prepare_cached(
        "UPDATE fin_statement_rows SET transaction_id = ?1 WHERE transaction_id = ?2",
    )?
    .execute([keep, extra])?;

    let transfer_of = |id: i64| {
        c.prepare_cached("SELECT transfer_id FROM fin_transactions WHERE id = ?1")?
            .query_row([id], |r| r.get::<_, Option<i64>>(0))
    };
    if let Some(transfer) = transfer_of(extra)? {
        if transfer_of(keep)?.is_none() {
            c.prepare_cached("UPDATE fin_transactions SET transfer_id = NULL WHERE id = ?1")?
                .execute([extra])?;
            c.prepare_cached("UPDATE fin_transactions SET transfer_id = ?2 WHERE id = ?1")?
                .execute([keep, transfer])?;
        } else {
            // Both were transfers, with the same account (`check_transfers`): one stays. A
            // deposit's row goes with the other one; any other side is the same payment too.
            let sides = (other_side(c, keep)?, other_side(c, extra)?);
            unlink(c, transfer)?;
            if let (Some(stays), Some(goes)) = sides {
                if !goes.deposit {
                    merge(c, stays.txn, goes.txn, asked)?;
                }
            }
        }
    }

    // What goes to another account of the user is never "not counted".
    c.prepare_cached(
        "UPDATE fin_transactions SET excluded = NULL WHERE id = ?1 AND transfer_id IS NOT NULL",
    )?
    .execute([keep])?;

    // "This is a monthly bill" goes to the one that stays.
    c.prepare_cached("UPDATE OR IGNORE fin_marks SET key = ?1 WHERE kind = 'bill' AND key = ?2")?
        .execute([keep.to_string(), extra.to_string()])?;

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
        // "Keep it" about the removed entry alone is about the kept one now.
        if first != second || (a == b && status == "rejected") {
            insert_match(c, &ws, &kind, &status, first, second, &reason)?;
        }
    }
    c.prepare_cached("DELETE FROM fin_transactions WHERE id = ?1")?
        .execute([extra])?;
    tidy(c, keep)
}

/// The other side of a payment's transfer.
struct Other {
    txn: i64,
    account: i64,
    name: String,
    deposit: bool,
    /// A line of a statement says it.
    in_file: bool,
}

fn other_side(c: &Connection, txn: i64) -> rusqlite::Result<Option<Other>> {
    c.prepare_cached(
        "SELECT o.id, a.id, a.name, a.type = ?2,
                EXISTS(SELECT 1 FROM fin_statement_rows WHERE transaction_id = o.id)
         FROM fin_transactions t JOIN fin_transactions o ON o.transfer_id = t.transfer_id AND o.id != t.id
         JOIN fin_accounts a ON a.id = o.account_id WHERE t.id = ?1",
    )?
    .query_row(params![txn, BALANCE_ONLY], |r| {
        Ok(Other {
            txn: r.get(0)?,
            account: r.get(1)?,
            name: r.get(2)?,
            deposit: r.get(3)?,
            in_file: r.get(4)?,
        })
    })
    .optional()
}

/// Two payments that are both sides of transfers can be one only if the other sides can be one.
/// Taking a transfer apart would count its side as income or spending again, so that is refused.
pub(super) fn check_transfers(c: &Connection, first: i64, second: i64) -> Res<()> {
    let (Some(a), Some(b)) = (other_side(c, first)?, other_side(c, second)?) else {
        return Ok(());
    };
    let why = if a.account != b.account {
        format!(
            "One of these payments is a transfer with {}, the other with {}.",
            a.name, b.name
        )
    } else if !a.deposit && a.in_file && b.in_file {
        format!(
            "Each of these payments is a transfer with its own statement line in {}.",
            a.name
        )
    } else {
        return Ok(());
    };
    Err(format!(
        "{why} Open one of them in Transactions and choose \"Not a transfer\", then answer again."
    )
    .into())
}

pub(super) fn make_transfer(c: &Connection, ws: &str, from: i64, to: i64) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO fin_transfers (workspace, transfer_date) SELECT ?1, transaction_date FROM fin_transactions WHERE id = ?2",
        params![ws, from],
    )?;
    let id = c.last_insert_rowid();
    c.execute(
        "UPDATE fin_transactions SET transfer_id = ?1, excluded = NULL WHERE id IN (?2, ?3)",
        [id, from, to],
    )?;
    tidy(c, from)?;
    tidy(c, to)
}

/// Drop suggestions about `txn` that can no longer be true: it is in a transfer already,
/// or both entries are rows of one statement.
pub(super) fn tidy(c: &Connection, txn: i64) -> rusqlite::Result<()> {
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
///
/// A match is `{ id, kind, reason, first, second }` (`Match` in `ipc.ts`). Kind "same" has two
/// more reasons, about a payment the user typed (`ask_typed`):
/// - "statement": `first` is the typed payment, `second` the one of a statement that may be it.
///   `confirm_matches` is "Same payment", `remove_typed` "Remove the typed one",
///   `reject_matches` "Both are right".
/// - "missing": the checked statement doesn't have it; `first` and `second` are that same
///   payment. `remove_typed` is "Remove the typed one", `reject_matches` "Keep it".
///   `confirm_matches` is refused.
///
/// `confirm_matches` of a "same" pair is also refused if both are sides of transfers whose other
/// sides can't be one payment (`check_transfers`).
///
/// Such a question also has `otherTyped` if `first` is in a transfer: true if no statement holds
/// the other side, which then goes with it on `remove_typed`.
///
/// Both count in `matchesWaiting` of `quality` and in `toReview` of an import.
pub(super) fn list_reviews(c: &Connection, ws: &str) -> Res<Value> {
    let open: Vec<(i64, String, String, i64, i64)> = c
        .prepare(
            "SELECT id, kind, reason, first_id, second_id FROM fin_matches
             WHERE workspace = ?1 AND status = 'suggested' ORDER BY kind, id LIMIT 200",
        )?
        .query_map([ws], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let ids: Vec<i64> = open.iter().flat_map(|m| [m.3, m.4]).collect();
    let payments = Found::by_ids(ws, &ids).to_json(c, 0, -1)?;
    let by_id: HashMap<i64, &Value> = payments
        .iter()
        .filter_map(|t| Some((t["id"].as_i64()?, t)))
        .collect();
    let mut matches = Vec::new();
    for (id, kind, reason, first, second) in &open {
        let (Some(mut first), Some(mut second)) = (by_id.get(first), by_id.get(second)) else {
            continue;
        };
        // The typed one first: it has no file.
        if reason == "statement" && !first["statement"].is_null() {
            std::mem::swap(&mut first, &mut second);
        }
        let mut out =
            json!({ "id": id, "kind": kind, "reason": reason, "first": first, "second": second });
        if matches!(reason.as_str(), "statement" | "missing") {
            let typed = first["id"].as_i64().unwrap_or_default();
            if let Some(other) = other_side(c, typed)? {
                out["otherTyped"] = json!(!other.in_file);
            }
        }
        matches.push(out);
    }
    Ok(json!({ "matches": matches, "quality": quality(c, ws, None)? }))
}

/// Confirm the matches `args.ids`. One that an earlier one in the list settled is skipped.
pub(super) fn confirm(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    decide(c, ws, args, |_, kind, reason, first, second| {
        match (kind, reason) {
            ("same", "statement") => {
                check_transfers(c, first, second)?;
                same_payment(c, ws, first, second)?
            }
            ("same", "missing") => {
                return Err(
                    "Your statement doesn't have this payment. Keep it or remove it.".into(),
                )
            }
            ("same", _) => {
                check_transfers(c, first, second)?;
                merge(c, first, second, true)?
            }
            _ => make_transfer(c, ws, first, second)?,
        }
        Ok(())
    })
}

/// These are not the same, or not a transfer, or a typed payment stays. Never suggested again.
pub(super) fn reject(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    decide(c, ws, args, |id, kind, _, first, second| {
        c.execute(
            "UPDATE fin_matches SET status = 'rejected' WHERE id = ?1",
            [id],
        )?;
        // The other one can go, with its file, and the answer with it. That a typed payment was
        // looked at stays.
        if kind == "same" && first != second {
            for txn in [first, second] {
                if !has_rows(c, txn)? {
                    insert_match(c, ws, "same", "rejected", txn, txn, "missing")?;
                }
            }
        }
        Ok(())
    })
}

/// "Remove the typed one": deletes the typed payment of a question. The other side of its
/// transfer goes too if no statement holds it: it was typed with it, so the money never moved.
/// One that a statement holds stays. A deposit's row goes in either case (`unlink`).
pub(super) fn remove_typed(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    decide(c, ws, args, |_, _, reason, first, second| {
        if !matches!(reason, "statement" | "missing") {
            return Err("Neither of these was only typed.".into());
        }
        let typed = if has_rows(c, first)? { second } else { first };
        let other = other_side(c, typed)?;
        let transfer: Option<i64> = c.query_row(
            "SELECT transfer_id FROM fin_transactions WHERE id = ?1",
            [typed],
            |r| r.get(0),
        )?;
        if let Some(transfer) = transfer {
            unlink(c, transfer)?;
        }
        delete_payment(c, typed)?;
        // A deposit's row is gone already.
        if let Some(other) = other.filter(|o| !o.in_file && !o.deposit) {
            delete_payment(c, other.txn)?;
        }
        Ok(())
    })
}

fn has_rows(c: &Connection, txn: i64) -> rusqlite::Result<bool> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM fin_statement_rows WHERE transaction_id = ?1)",
        [txn],
        |r| r.get(0),
    )
}

/// "Same payment" of a typed one and a statement's: one payment. It keeps the name, category,
/// note and transfer mark of the typed one, with the amount and date that the statement's one has
/// now, so with the user's corrections. The other side of a transfer keeps its amount, unless it
/// is the row of a deposit in the same currency, which is only a copy. Its date stays its own. If
/// both are transfers, their other sides are one too, and that one has the amount and date of the
/// side that a statement says, else of the statement's payment. What moves to another day counts
/// for the balance as the one whose day it takes did (`restate`).
fn same_payment(c: &Connection, ws: &str, first: i64, second: i64) -> rusqlite::Result<()> {
    let (typed, row) = match has_rows(c, first)? {
        true => (second, first),
        false => (first, second),
    };
    let shown = stated(c, row)?;
    let was = stated(c, typed)?;
    let others = match (other_side(c, typed)?, other_side(c, row)?) {
        (Some(stays), Some(goes)) if !goes.deposit => {
            let source = if stays.in_file { stays.txn } else { goes.txn };
            Some((stays.txn, stated(c, stays.txn)?, stated(c, source)?))
        }
        _ => None,
    };
    // `restate` says what counts for the balance.
    merge(c, typed, row, false)?;
    restate(c, typed, &was, &shown)?;
    if let Some((other, was, to)) = others {
        restate(c, other, &was, &to)?;
    }
    c.execute(
        "UPDATE fin_transactions AS o SET amount_minor = ?2
         FROM fin_transactions t, fin_accounts a, fin_accounts b
         WHERE t.id = ?1 AND o.transfer_id = t.transfer_id AND o.id != t.id
           AND a.id = o.account_id AND b.id = t.account_id AND a.type = ?3 AND a.currency = b.currency",
        params![typed, shown.amount, BALANCE_ONLY],
    )?;
    // The new amount can agree with the other side of a transfer.
    look_again(c, ws, typed)
}

/// What a payment says now about the money and its day.
struct Stated {
    date: String,
    amount: i64,
    /// Of the day of the typed balance, but not in it (`balances`).
    later: bool,
    /// Typed by hand, so the time it was typed can make it `later`.
    typed: bool,
}

fn stated(c: &Connection, txn: i64) -> rusqlite::Result<Stated> {
    c.query_row(
        "SELECT t.transaction_date, t.amount_minor,
                t.after_anchor OR COALESCE(t.source = 'manual' AND t.transaction_date = a.anchor_date
                                           AND t.created_at > a.anchor_at, 0),
                t.source = 'manual'
         FROM fin_transactions t JOIN fin_accounts a ON a.id = t.account_id WHERE t.id = ?1",
        [txn],
        |r| {
            Ok(Stated {
                date: r.get(0)?,
                amount: r.get(1)?,
                later: r.get(2)?,
                typed: r.get(3)?,
            })
        },
    )
}

/// Give `txn` the amount and day of `to`. `was`: what it said before the merge. A typed payment
/// that keeps its day counts for the balance as before. Otherwise it counts as `to` did:
/// `created_at` goes to 0, so that when it was typed (for another day, or never) says nothing.
/// Only `balances` reads it.
fn restate(c: &Connection, txn: i64, was: &Stated, to: &Stated) -> rusqlite::Result<()> {
    if was.typed && was.date == to.date {
        c.execute(
            "UPDATE fin_transactions SET amount_minor = ?2, transaction_date = ?3 WHERE id = ?1",
            params![txn, to.amount, to.date],
        )?;
    } else {
        c.execute(
            "UPDATE fin_transactions SET amount_minor = ?2, transaction_date = ?3,
               after_anchor = ?4, created_at = 0
             WHERE id = ?1",
            params![txn, to.amount, to.date, to.later],
        )?;
    }
    Ok(())
}

fn decide(
    c: &Connection,
    ws: &str,
    args: &Value,
    act: impl Fn(i64, &str, &str, i64, i64) -> Res<()>,
) -> Res<Value> {
    let mut done = 0;
    let ids = ids_arg(args)?;
    let several = ids.len() > 1;
    for id in ids {
        let found: Option<(String, String, i64, i64)> = c
            .query_row(
                "SELECT kind, reason, first_id, second_id FROM fin_matches WHERE id = ?1 AND workspace = ?2 AND status = 'suggested'",
                params![id, ws],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        if let Some((kind, reason, first, second)) = found {
            // Nothing is decided then, so with several the message says which one it was.
            if let Err(why) = act(id, &kind, &reason, first, second) {
                return Err(match several {
                    true => format!("{}: {}", called(c, ws, first)?, why.0).into(),
                    false => why,
                });
            }
            done += 1;
        }
    }
    if done == 0 {
        return Err("This was already decided.".into());
    }
    // A row can be free now, and a payment no longer in an open pair.
    ask_typed_all(c, ws)?;
    Ok(json!({}))
}

/// A payment in a message: its name, day and amount.
fn called(c: &Connection, ws: &str, txn: i64) -> Res<String> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let p = payment(c, ws, txn)?;
    let day = date_ordinal(&p.date)
        .and_then(|_| {
            let month = MONTHS.get(p.date.get(5..7)?.parse::<usize>().ok()?.checked_sub(1)?)?;
            Some(format!(
                "{} {month}",
                p.date.get(8..)?.trim_start_matches('0')
            ))
        })
        .unwrap_or_else(|| p.date.clone());
    let amount = plain_amount(p.amount, decimals(&p.currency));
    let name = match p.name.is_empty() {
        true => String::new(),
        false => format!("{}, ", p.name),
    };
    Ok(format!("{name}{day}, {amount}"))
}

#[cfg(test)]
#[path = "matching_tests.rs"]
pub(super) mod tests;
