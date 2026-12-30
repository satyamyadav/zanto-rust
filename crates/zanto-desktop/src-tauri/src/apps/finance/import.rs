//! Statements in the database: previewing and importing a file, correcting a held
//! statement, and writing its rows to the ledger.
//!
//! The file is read by the caller (`ipc/finance.rs`), after the permission check.

use super::statement::{self, check, net, read, Check, Choices, Problem, Row, Statement};
use super::*;
use crate::scan::Scan;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::sync::Arc;
use zanto_core::tools::docs::parse_table::{read_table, Table};

/// What the account, its remembered layouts and the user say about a file. Taken from the
/// database first, so that nothing waits for a slow file.
#[derive(Default)]
pub(crate) struct Known {
    target: Target,
    user: Choices,
    /// By fingerprint, with the id.
    layouts: HashMap<String, (i64, Choices)>,
}

/// `args` as for `preview_statement`.
pub(crate) fn known(data: &DataStore, args: &Value) -> Result<Known, String> {
    ensure(data)?;
    let target = target(data, args)?;
    let layouts = match &target.account {
        Some(a) => sql(data, |c| load_layouts(c, a.id))?,
        None => HashMap::new(),
    };
    Ok(Known {
        target,
        user: user_choices(args)?,
        layouts,
    })
}

fn user_choices(args: &Value) -> Result<Choices, String> {
    match &args["choices"] {
        Value::Null => Ok(Choices::default()),
        v => serde_json::from_value(v.clone()).map_err(|e| format!("bad choices: {e}")),
    }
}

/// A statement file, read for one account and one set of answers.
pub(crate) struct StatementFile {
    name: String,
    sha256: String,
    /// With the remembered layout that was used.
    found: Result<(Statement, Option<(i64, Choices)>), Problem>,
    scanned: Option<Scanned>,
}

/// What a scan has beyond its payments.
struct Scanned {
    scan: Arc<Scan>,
    /// Per row: why it needs a second look, and its place on the page.
    marks: Vec<(String, Option<f64>)>,
}

impl StatementFile {
    /// Slow for a large PDF: run it off the async threads.
    pub(crate) fn read(name: &str, bytes: &[u8], password: Option<&str>, known: &Known) -> Self {
        let sha256 = format!("{:x}", Sha256::digest(bytes));
        let found = read_table(name, bytes, password)
            .map_err(|e| Problem {
                code: e.code(),
                text: e.to_string(),
            })
            .and_then(|table| understand(&table, known, &sha256));
        Self {
            name: name.to_string(),
            sha256,
            found,
            scanned: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn unread(name: &str) -> Self {
        Self {
            name: name.to_string(),
            sha256: name.to_string(),
            found: Err(Problem {
                code: "no_text",
                text: String::new(),
            }),
            scanned: None,
        }
    }

    /// The PDF holds only pictures: `crate::scan` has to read it.
    pub(crate) fn needs_scan(&self) -> bool {
        matches!(&self.found, Err(p) if p.code == "no_text")
    }

    /// The same file, read as a scan: of the ways to read it, the one that adds up best.
    pub(crate) fn scanned(self, scan: Result<Arc<Scan>, String>, known: &Known) -> Self {
        let failed = |code: &'static str, text: String| Err(Problem { code, text });
        let scan = match scan {
            Ok(scan) => scan,
            Err(text) => {
                return Self {
                    found: failed("scan_failed", text),
                    ..self
                };
            }
        };
        let rank = |found: &Result<(Statement, _), Problem>| match found {
            Ok((s, _)) if !s.asks.is_empty() => 3,
            Ok((s, _)) => match s.check().status {
                "verified" => 0,
                "unverified" => 1,
                _ => 2,
            },
            Err(_) => 4,
        };
        let best = scan
            .variants
            .iter()
            .map(|v| (v, understand(&v.table, known, &self.sha256)))
            .min_by_key(|(v, found)| (rank(found), v.doubts.len()));
        let Some((variant, found)) = best else {
            return Self {
                found: failed("scan_failed", "This file could not be read.".into()),
                ..self
            };
        };
        if let Some(text) = variant.too_faint() {
            return Self {
                found: failed("too_faint", text.into()),
                ..self
            };
        }
        let marks = match &found {
            Ok((s, _)) => scan_marks::marks(s, variant, &scan.pictures),
            Err(_) => Vec::new(),
        };
        Self {
            found,
            scanned: Some(Scanned {
                scan: scan.clone(),
                marks,
            }),
            ..self
        }
    }
}

/// Read a table with what is known about the account.
fn understand(
    table: &Table,
    known: &Known,
    sha256: &str,
) -> Result<(Statement, Option<(i64, Choices)>), Problem> {
    let (target, user) = (&known.target, &known.user);
    let first = read_for(target, table, user)?;
    // A remembered layout answers what the user didn't.
    match known.layouts.get(&first.fingerprint) {
        Some((id, layout)) => {
            let choices = user.clone().or(layout.clone(), sha256);
            Ok((
                read_for(target, table, &choices)?,
                Some((*id, layout.clone())),
            ))
        }
        None => Ok((first, None)),
    }
}

fn problem(code: &str, text: impl Into<String>) -> Value {
    json!({ "problem": { "code": code, "text": text.into() } })
}

/// `Preview` of `ipc.ts`: what reading `file` gives, without changing anything. `file` was
/// read with the same `args`, which hold `accountId` (null: not chosen yet), `choices` (the user's answers) and `balances` (typed
/// from the paper statement, or null).
pub(crate) fn preview_statement(
    data: &DataStore,
    file: &StatementFile,
    args: &Value,
) -> Result<Value, String> {
    run(data, file, args, false)
}

/// `ImportAnswer` of `ipc.ts`: import `file`, if it leaves no question open. A held statement
/// is stored, but its rows stay out of the ledger. `by` is "user" or "ai".
pub(crate) fn import_statement(
    data: &DataStore,
    file: &StatementFile,
    args: &Value,
    by: &str,
) -> Result<Value, String> {
    let (change, out) = undo::recorded(data, by, &format!("Imported {}", file.name), || {
        run(data, file, args, true)
    })?;
    let mut out = out?;
    if out["imported"].is_object() {
        out["imported"]["change"] = json!(change);
    }
    Ok(out)
}

/// The account that is chosen, or a guess that is good enough to show the columns.
#[derive(Default)]
struct Target {
    account: Option<Account>,
    currency: String,
    is_card: bool,
}

fn target(data: &DataStore, args: &Value) -> Result<Target, String> {
    let account = match args["accountId"].as_i64() {
        Some(id) => Some(in_one_go(data, |c, ws| account(c, ws, id))?),
        None => None,
    };
    if let Some(a) = &account {
        takes_payments(a)?;
    }
    if account.as_ref().is_some_and(|a| a.closed) {
        return Err("This account is closed. Open it again to import into it.".to_string());
    }
    Ok(Target {
        currency: account
            .as_ref()
            .map_or(String::new(), |a| a.currency.clone()),
        is_card: account.as_ref().is_some_and(|a| a.kind == "credit"),
        account,
    })
}

fn read_for(target: &Target, table: &Table, choices: &Choices) -> Result<Statement, Problem> {
    let found = read(table, choices, target.is_card, &target.currency);
    match (&target.account, found) {
        // Maybe amounts like 1.234 that need a currency with three decimals.
        (None, Err(p)) => read(table, choices, false, "KWD").or(Err(p)),
        (_, found) => found,
    }
}

fn run(data: &DataStore, file: &StatementFile, args: &Value, store: bool) -> Result<Value, String> {
    ensure(data)?;
    let ws = data.workspace().to_string();
    let target = target(data, args)?;
    let dec = decimals(&target.currency);
    let account_id = target.account.as_ref().map(|a| a.id);
    let user = user_choices(args)?;

    if let Some(text) = sql(data, |c| already_imported(c, &ws, &file.sha256))? {
        return Ok(problem("already_imported", text));
    }
    let (mut s, layout) = match &file.found {
        Ok(found) => found.clone(),
        Err(p) => return Ok(problem(p.code, &p.text)),
    };

    if account_id.is_none() {
        // The other questions depend on the account.
        s.asks
            .retain(|ask| ["columns", "dayFirst", "year"].contains(ask));
        s.asks.insert(0, "account");
    }
    let has_balances = |s: &Statement| {
        s.opening.is_some() || s.closing.is_some() || s.rows.iter().any(|r| r.balance.is_some())
    };
    for (key, balance) in [("opening", &mut s.opening), ("closing", &mut s.closing)] {
        let typed = &args["balances"][key];
        if balance.is_none() && !typed.is_null() && account_id.is_some() {
            *balance = Some(amount_from_json(typed, dec)?);
        }
    }
    // Which payments of that day are in the balance the user typed? Only the user knows, if
    // the file has no balances.
    let account = target.account.as_ref();
    let mut same_day = Value::Null;
    let mut after: Vec<usize> = Vec::new();
    if let Some((date, typed)) = account.and_then(Account::typed_balance) {
        let of_day: Vec<&Row> = s.rows.iter().filter(|r| r.date == date).collect();
        if !of_day.is_empty() && !has_balances(&s) {
            let rows = of_day.iter().map(|r| {
                let mut row = printed_row(&r.date, &r.description, r.amount, r.direction, dec);
                row["position"] = json!(r.position);
                row
            });
            same_day = json!({ "date": date, "balance": to_major(typed, dec), "rows": rows.collect::<Vec<_>>() });
            match &user.after_balance {
                Some(positions) => {
                    let of_day = of_day.iter().map(|r| r.position);
                    after = of_day.filter(|p| positions.contains(p)).collect();
                }
                None => s.asks.push("afterBalance"),
            }
        }
    }
    let same_in = match account_id {
        Some(id) if s.asks.is_empty() && user.also_here.is_none() => {
            sql(data, |c| account_with_these(c, &ws, id, &s.rows))?
        }
        _ => None,
    };
    if same_in.is_some() {
        s.asks.push("sameElsewhere");
    }
    let suggested = match account_id {
        Some(_) => None,
        None => sql(data, |c| suggested_account(c, &ws, &s.fingerprint))?,
    };
    let printed = |r: &Row| printed_row(&r.date, &r.description, r.amount, r.direction, dec);
    let mut out = json!({
        "problem": null, "file": file.name, "account": account.map(|a| &a.name),
        "currency": account.map(|a| &a.currency), "suggestedAccountId": suggested,
        "columns": s.columns, "unusedColumns": s.unused_columns, "sample": s.sample,
        "choices": s.used, "layoutId": layout.as_ref().map(|l| l.0), "asks": s.asks,
        "amountColumns": s.amount_columns, "otherCurrencies": s.other_currencies,
        "totalRows": s.total_rows.iter().map(printed).collect::<Vec<_>>(), "sameDay": same_day, "result": null,
        "takenBackRows": s.taken_back.iter().map(printed).collect::<Vec<_>>(),
        "kinds": s.kinds.iter().map(|(kind, r)| json!({ "kind": kind, "row": printed(r) })).collect::<Vec<_>>(),
        "feeRow": s.fee_row.as_ref().map(|(r, fee)| json!({ "row": printed(r), "fee": to_major(*fee, dec) })),
        "dateOrders": s.date_orders, "looksLike": s.looks_like, "sameIn": same_in,
        "unsignedRow": s.unsigned_row.as_ref().map(printed), "unclearAmount": s.unclear_amount,
    });
    if file.scanned.is_some() {
        out["scan"] = json!(true);
    }
    if store {
        out["imported"] = Value::Null;
    }
    let Some(account_id) = account_id.filter(|_| s.asks.is_empty()) else {
        return Ok(out);
    };

    let dates = || s.rows.iter().map(|r| r.date.clone());
    let start = dates()
        .chain(s.period.iter().map(|p| p.0.clone()))
        .min()
        .unwrap_or_default();
    let end = dates()
        .chain(s.period.iter().map(|p| p.1.clone()))
        .max()
        .unwrap_or_default();
    if s.opening.is_none() {
        s.opening = sql(data, |c| closing_the_day_before(c, account_id, &start))?;
    }
    let result = s.check();
    let sum = |d: &str| {
        let rows = s.rows.iter().filter(|r| r.direction == Some(d));
        to_major(rows.map(|r| r.amount).sum(), dec)
    };
    let major = |m: Option<i64>| m.map(|m| to_major(m, dec));
    let until = account.and_then(|a| a.anchor_date.as_deref()).unwrap_or("");
    let before = |r: &&Row| r.date.as_str() <= until && !after.contains(&r.position);
    let lines: Vec<_> = s.rows.iter().map(|r| (None, r.line)).collect();
    out["result"] = json!({
        "status": result.status, "start": start, "end": end, "moneyIn": sum("in"), "moneyOut": sum("out"),
        "opening": major(result.opening), "openingConfirmed": result.opening_confirmed,
        "closing": major(result.end.or(s.closing)), "break": break_json(&result, dec, &lines),
        "rows": s.rows.iter().map(printed).collect::<Vec<_>>(), "pending": s.pending, "notes": s.notes,
        "beforeBalance": s.rows.iter().filter(before).count(),
    });
    if !store {
        return Ok(out);
    }

    out["imported"] = in_one_go(data, |c, ws| {
        if !s.left_out.is_empty() {
            // The window has no other place that stays: the list of changes says it.
            c.execute(
                "UPDATE fin_operations SET label = label || ', left out: ' || ?1 WHERE id = (SELECT operation_id FROM fin_undo_now)",
                [s.left_out.join(", ")],
            )?;
        }
        // A scan counts only after the user has said yes to every payment.
        let status = match file.scanned {
            Some(_) => "held",
            None => result.status,
        };
        c.execute(
            "INSERT INTO fin_statements (workspace, account_id, file_name, file_sha256, period_start, period_end,
                                         opening_minor, closing_minor, status, created_at, notes_json, is_doubtful, is_scan)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![ws, account_id, file.name, file.sha256, start, end, s.opening, s.closing, status, unix_now() as i64,
                    json!(s.notes).to_string(), s.is_doubtful, file.scanned.is_some()],
        )?;
        let id = c.last_insert_rowid();
        for (position, r) in s.rows.iter().enumerate() {
            insert_row(c, id, position as i64, r)?;
        }
        if let Some(scanned) = &file.scanned {
            store_scan(c, ws, id, &file.sha256, scanned)?;
        }
        // A remembered layout learns what this file shows, like a day after the 12th.
        let is_known = layout.is_some() && status != "held";
        let learned = s.learned(layout.map(|l| l.1), &user, &file.sha256);
        if status == "verified" || user != Choices::default() || is_known {
            c.execute(
                "INSERT INTO fin_layouts (account_id, fingerprint, choices_json) VALUES (?1, ?2, ?3)
                 ON CONFLICT(account_id, fingerprint) DO UPDATE SET choices_json = excluded.choices_json",
                params![account_id, s.fingerprint, json!(learned).to_string()],
            )?;
        }
        let after = s.rows.iter().map(|r| after.contains(&r.position)).collect();
        match status {
            // shortcut: `after` is lost here. A file without balances is only held if a row doesn't
            // say in or out; give fin_statement_rows a column for it if that turns up.
            "held" => Ok(filed(id, "held", Filed::default())),
            status => Ok(filed(id, status, to_ledger(c, ws, id, &result, after)?)),
        }
    })?;
    Ok(out)
}

/// `Imported` of `ipc.ts`, without its change.
fn filed(id: i64, status: &str, f: Filed) -> Value {
    json!({
        "statementId": id, "status": status, "added": f.added, "alreadyThere": f.linked.matched,
        "categorized": f.categorized, "toReview": f.linked.waiting, "sameEndAs": f.same_end_as,
    })
}

/// `PrintedRow` of `ipc.ts`.
fn printed_row(
    date: &str,
    description: &str,
    amount: i64,
    direction: Option<&str>,
    dec: u32,
) -> Value {
    json!({ "date": date, "description": description, "amount": to_major(amount, dec), "direction": direction })
}

fn already_imported(c: &Connection, ws: &str, sha256: &str) -> rusqlite::Result<Option<String>> {
    c.query_row(
        "SELECT s.created_at, s.status, a.name FROM fin_statements s JOIN fin_accounts a ON a.id = s.account_id
         WHERE s.workspace = ?1 AND s.file_sha256 = ?2",
        params![ws, sha256],
        |r| {
            let day = format_ts_display(r.get::<_, i64>(0)? as u64)[..10].to_string();
            let held = if r.get::<_, String>(1)? == "held" { " It waits for you to check it." } else { "" };
            Ok(format!("This file was already imported into {} on {day}.{held}", r.get::<_, String>(2)?))
        },
    )
    .optional()
}

fn load_layouts(
    c: &Connection,
    account_id: i64,
) -> rusqlite::Result<HashMap<String, (i64, Choices)>> {
    let found: Vec<(i64, String, String)> = c
        .prepare("SELECT id, fingerprint, choices_json FROM fin_layouts WHERE account_id = ?1")?
        .query_map([account_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    // An unreadable layout is only a lost shortcut: the user is asked again.
    let read = |(id, fingerprint, text): (i64, String, String)| {
        Some((fingerprint, (id, serde_json::from_str(&text).ok()?)))
    };
    Ok(found.into_iter().filter_map(read).collect())
}

/// The account that files of this layout went to, if it is only one.
fn suggested_account(c: &Connection, ws: &str, fingerprint: &str) -> rusqlite::Result<Option<i64>> {
    let mut found: Vec<i64> = c
        .prepare(
            "SELECT a.id FROM fin_layouts l JOIN fin_accounts a ON a.id = l.account_id
             WHERE a.workspace = ?1 AND l.fingerprint = ?2 AND NOT a.archived",
        )?
        .query_map(params![ws, fingerprint], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(found.pop().filter(|_| found.is_empty()))
}

/// Another account that has nearly all of these payments already: the same amounts on the same
/// days. A PDF and a CSV of one bank can name them differently.
fn account_with_these(
    c: &Connection,
    ws: &str,
    account_id: i64,
    rows: &[Row],
) -> rusqlite::Result<Option<String>> {
    let days = || rows.iter().map(|r| r.date.as_str());
    let (Some(first), Some(last)) = (days().min(), days().max()) else {
        return Ok(None);
    };
    type Payment = (String, i64, String);
    // In order: with two such accounts it names the same one each time.
    let mut there: BTreeMap<String, HashMap<Payment, usize>> = BTreeMap::new();
    let mut found = c.prepare(
        "SELECT a.name, t.transaction_date, t.amount_minor, t.direction
         FROM fin_transactions t JOIN fin_accounts a ON a.id = t.account_id
         WHERE t.workspace = ?1 AND t.transaction_date BETWEEN ?2 AND ?3 AND t.account_id != ?4
           AND a.type != ?5",
    )?;
    let mut found = found.query(params![ws, first, last, account_id, BALANCE_ONLY])?;
    while let Some(r) = found.next()? {
        let key: Payment = (r.get(1)?, r.get(2)?, r.get(3)?);
        *there.entry(r.get(0)?).or_default().entry(key).or_default() += 1;
    }
    for (name, mut payments) in there {
        let same = rows.iter().filter(|r| {
            let direction = r.direction.unwrap_or_default().to_string();
            let key = (r.date.clone(), r.amount, direction);
            let left = payments.get_mut(&key).filter(|n| **n > 0);
            left.map(|n| *n -= 1).is_some()
        });
        if same.count() * 10 >= rows.len().max(3) * 9 {
            return Ok(Some(name));
        }
    }
    Ok(None)
}

/// The closing balance of this account's statement that ended the day before `start`.
fn closing_the_day_before(
    c: &Connection,
    account_id: i64,
    start: &str,
) -> rusqlite::Result<Option<i64>> {
    c.query_row(
        "SELECT closing_minor FROM fin_statements
         WHERE account_id = ?1 AND status = 'verified' AND closing_minor IS NOT NULL
           AND date(period_end, '+1 day') = ?2
         ORDER BY id DESC LIMIT 1",
        params![account_id, start],
        |r| r.get(0),
    )
    .optional()
}

fn insert_row(c: &Connection, statement_id: i64, position: i64, r: &Row) -> rusqlite::Result<()> {
    c.prepare_cached("INSERT INTO fin_statement_rows (statement_id, position, page, line, raw_json, row_date, description,
                                         reference, category, amount_minor, direction, balance_minor)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)")?.execute(params![
            statement_id, position, r.page, r.line, json!(r.cells).to_string(), r.date, r.description, r.reference,
            r.category, r.amount, r.direction, r.balance
        ],
    )?;
    Ok(())
}

/// The marks of a scan's rows, and the pictures of its pages.
fn store_scan(
    c: &Connection,
    ws: &str,
    id: i64,
    sha256: &str,
    scanned: &Scanned,
) -> rusqlite::Result<()> {
    for (position, (doubt, place)) in scanned.marks.iter().enumerate() {
        c.prepare_cached("UPDATE fin_statement_rows SET doubt = ?3, place = ?4 WHERE statement_id = ?1 AND position = ?2")?
            .execute(params![id, position as i64, doubt, place])?;
    }
    // Pictures of statements that are gone. Not at once, so that "Undo" finds them again.
    c.execute(
        "DELETE FROM fin_scan_pages WHERE file_sha256 NOT IN (SELECT file_sha256 FROM fin_statements)",
        [],
    )?;
    for (page, p) in (1..).zip(&scanned.scan.pictures) {
        c.execute(
            "INSERT OR REPLACE INTO fin_scan_pages (workspace, file_sha256, page, width, height, jpeg)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![ws, sha256, page, p.width, p.height, p.jpeg],
        )?;
    }
    Ok(())
}

/// The picture of one page of a scanned statement, for the window.
pub(super) fn scan_page(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let id = id_arg(args)?;
    let page = args["page"].as_i64().unwrap_or(1);
    let found: Option<(f64, f64, String)> = c
        .query_row(
            "SELECT p.width, p.height, p.jpeg FROM fin_scan_pages p
             JOIN fin_statements s ON s.file_sha256 = p.file_sha256 AND s.workspace = p.workspace
             WHERE s.id = ?1 AND s.workspace = ?2 AND p.page = ?3",
            params![id, ws, page],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let (width, height, jpeg) = found.ok_or_else(|| missing("page", page))?;
    Ok(
        json!({ "width": width, "height": height, "image": format!("data:image/jpeg;base64,{jpeg}") }),
    )
}

/// `Break` of `ipc.ts`: where the balance stops adding up. `rows` holds each row's id and
/// line in the file.
fn break_json(check: &Check, dec: u32, rows: &[(Option<i64>, u32)]) -> Value {
    if check.status != "held" {
        return Value::Null;
    }
    let major = |m: Option<i64>| m.map(|m| to_major(m, dec));
    json!({
        "row": check.row, "rowId": check.row.and_then(|i| rows[i].0), "line": check.row.map(|i| rows[i].1),
        "expected": major(check.expected), "printed": major(check.printed),
    })
}

// ---- stored statements ----

/// A stored row with the user's corrections applied.
struct Stored {
    id: i64,
    page: u32,
    line: u32,
    /// `None` for a row the user added.
    raw: Option<String>,
    printed: (String, String, i64, Option<String>),
    date: String,
    description: String,
    amount: i64,
    direction: Option<String>,
    category: String,
    balance: Option<i64>,
    ignored: bool,
    /// Scans only.
    doubt: String,
    confirmed: bool,
    place: Option<f64>,
}

fn load_rows(c: &Connection, statement_id: i64) -> rusqlite::Result<Vec<Stored>> {
    c.prepare(
        "SELECT id, page, line, raw_json, row_date, description, amount_minor, direction,
                COALESCE(fixed_date, row_date), COALESCE(fixed_description, description),
                COALESCE(fixed_amount_minor, amount_minor), COALESCE(fixed_direction, direction),
                category, balance_minor, ignored, doubt, confirmed, place
         FROM fin_statement_rows WHERE statement_id = ?1 ORDER BY position",
    )?
    .query_map([statement_id], |r| {
        Ok(Stored {
            id: r.get(0)?,
            page: r.get(1)?,
            line: r.get(2)?,
            raw: r.get(3)?,
            printed: (r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?),
            date: r.get(8)?,
            description: r.get(9)?,
            amount: r.get(10)?,
            direction: r.get(11)?,
            category: r.get(12)?,
            balance: r.get(13)?,
            ignored: r.get(14)?,
            doubt: r.get(15)?,
            confirmed: r.get(16)?,
            place: r.get(17)?,
        })
    })?
    .collect()
}

struct Head {
    account_id: i64,
    account: String,
    currency: String,
    file: String,
    status: String,
    start: String,
    end: String,
    opening: Option<i64>,
    closing: Option<i64>,
    checked: bool,
    row_count: i64,
    /// What the reading said, for the user.
    notes: String,
    /// It didn't understand all of the file.
    is_doubtful: bool,
    is_scan: bool,
    /// The user confirmed the balance at the start and at the end. Scans only.
    opening_ok: bool,
    closing_ok: bool,
}

fn load_heads(c: &Connection, ws: &str, id: Option<i64>) -> rusqlite::Result<Vec<(i64, Head)>> {
    c.prepare(
        "SELECT s.id, s.account_id, a.name, a.currency, s.file_name, s.status, s.period_start, s.period_end,
                s.opening_minor, s.closing_minor, s.checked_at IS NOT NULL,
                (SELECT COUNT(*) FROM fin_statement_rows r WHERE r.statement_id = s.id AND NOT r.ignored),
                s.notes_json, s.is_doubtful, s.is_scan, s.opening_ok, s.closing_ok
         FROM fin_statements s JOIN fin_accounts a ON a.id = s.account_id
         WHERE s.workspace = ?1 AND (?2 IS NULL OR s.id = ?2)
         ORDER BY s.status = 'held' DESC, s.period_end DESC, s.id DESC",
    )?
    .query_map(params![ws, id], |r| {
        Ok((
            r.get(0)?,
            Head {
                account_id: r.get(1)?,
                account: r.get(2)?,
                currency: r.get(3)?,
                file: r.get(4)?,
                status: r.get(5)?,
                start: r.get(6)?,
                end: r.get(7)?,
                opening: r.get(8)?,
                closing: r.get(9)?,
                checked: r.get(10)?,
                row_count: r.get(11)?,
                notes: r.get(12)?,
                is_doubtful: r.get(13)?,
                is_scan: r.get(14)?,
                opening_ok: r.get(15)?,
                closing_ok: r.get(16)?,
            },
        ))
    })?
    .collect()
}

fn head(c: &Connection, ws: &str, id: i64) -> Res<Head> {
    let found = load_heads(c, ws, Some(id))?.pop();
    found
        .map(|(_, h)| h)
        .ok_or_else(|| missing("statement", id))
}

/// `StatementInfo` of `ipc.ts`.
fn info(id: i64, h: &Head) -> Value {
    let mut out = json!({
        "id": id, "file": h.file, "accountId": h.account_id, "account": h.account, "currency": h.currency,
        "start": h.start, "end": h.end, "status": h.status, "checked": h.checked, "rowCount": h.row_count,
    });
    if h.is_scan {
        out["scan"] = json!(true);
    }
    out
}

fn check_stored(h: &Head, rows: &[Stored]) -> Check {
    // An ignored row's printed balance is ignored with it.
    let nets: Vec<_> = rows
        .iter()
        .filter(|r| !r.ignored)
        // A scan's balances beside the payments are read, not confirmed: only its ends count.
        .map(|r| {
            (
                net(r.amount, r.direction.as_deref()),
                r.balance.filter(|_| !h.is_scan),
            )
        })
        .collect();
    let mut found = check(h.opening, h.closing, &nets);
    // Every payment of a scan is confirmed by the user, so the reading's own doubt is answered.
    found.doubt(h.is_doubtful && !h.is_scan);
    found
}

/// All statements, held ones first.
pub(super) fn list_statements(c: &Connection, ws: &str) -> Res<Value> {
    let list = load_heads(c, ws, None)?;
    let list: Vec<Value> = list.iter().map(|(id, h)| info(*id, h)).collect();
    Ok(json!({ "statements": list }))
}

/// One statement with its rows and where its balance stops adding up.
pub(super) fn get_statement(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let id = id_arg(args)?;
    let h = head(c, ws, id)?;
    let rows = load_rows(c, id)?;
    let dec = decimals(&h.currency);
    let result = check_stored(&h, &rows);
    let active: Vec<_> = rows
        .iter()
        .filter(|r| !r.ignored)
        .map(|r| (Some(r.id), r.line))
        .collect();
    let list: Vec<Value> = rows
        .iter()
        .map(|r| {
            let (date, description, amount, direction) = &r.printed;
            let mut row = printed_row(
                &r.date,
                &r.description,
                r.amount,
                r.direction.as_deref(),
                dec,
            );
            row["id"] = json!(r.id);
            row["page"] = json!(r.page);
            row["line"] = json!(r.line);
            row["added"] = json!(r.raw.is_none());
            row["ignored"] = json!(r.ignored);
            row["balance"] = json!(r.balance.map(|b| to_major(b, dec)));
            row["changed"] = json!(
                (date, description, amount, direction)
                    != (&r.date, &r.description, &r.amount, &r.direction)
            );
            row["printed"] = printed_row(date, description, *amount, direction.as_deref(), dec);
            if h.is_scan {
                row["doubt"] = json!(r.doubt);
                row["confirmed"] = json!(r.confirmed);
                row["place"] = json!(r.place);
            }
            row
        })
        .collect();
    let mut out = info(id, &h);
    out["check"] = json!(result.status);
    if h.is_scan {
        out["openingOk"] = json!(h.opening_ok);
        out["closingOk"] = json!(h.closing_ok);
    }
    out["opening"] = json!(h.opening.map(|v| to_major(v, dec)));
    out["closing"] = json!(h.closing.map(|v| to_major(v, dec)));
    out["break"] = break_json(&result, dec, &active);
    out["notes"] = serde_json::from_str(&h.notes).unwrap_or(json!([]));
    out["rows"] = json!(list);
    out["removal"] = match h.status.as_str() {
        "held" => Value::Null,
        _ => removal(c, id)?,
    };
    Ok(out)
}

fn held(c: &Connection, ws: &str, id: i64) -> Res<Head> {
    let h = head(c, ws, id)?;
    match h.status.as_str() {
        "held" => Ok(h),
        _ => Err("This statement is already in your payments.".into()),
    }
}

/// Direction from `args`, if given.
fn direction_arg(args: &Value) -> Result<Option<&str>, String> {
    match text(args, "direction") {
        None => Ok(None),
        Some(d @ ("in" | "out")) => Ok(Some(d)),
        Some(d) => Err(format!("\"{d}\" is not \"in\" or \"out\"")),
    }
}

/// Correct or ignore one row of a held statement. What was printed is kept.
pub(super) fn fix_row(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let id = id_arg(args)?;
    let statement: Option<i64> = c
        .query_row(
            "SELECT statement_id FROM fin_statement_rows WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    let statement = statement.ok_or_else(|| missing("statement row", id))?;
    let h = held(c, ws, statement)?;
    let date = text(args, "date").map(valid_date).transpose()?;
    let amount = match args.get("amount") {
        None | Some(Value::Null) => None,
        Some(_) => Some(positive_amount(args, "amount", &h.currency)?),
    };
    c.execute(
        "UPDATE fin_statement_rows SET
           fixed_date = COALESCE(?2, fixed_date), fixed_description = COALESCE(?3, fixed_description),
           fixed_amount_minor = COALESCE(?4, fixed_amount_minor), fixed_direction = COALESCE(?5, fixed_direction),
           ignored = COALESCE(?6, ignored)
         WHERE id = ?1",
        params![id, date, args["description"].as_str(), amount, direction_arg(args)?, args["ignored"].as_bool()],
    )?;
    // A correction of a scanned payment is the user's yes to it.
    let corrected = ["date", "description", "amount", "direction"]
        .iter()
        .any(|k| !args[*k].is_null());
    if h.is_scan && corrected {
        c.execute(
            "UPDATE fin_statement_rows SET confirmed = 1 WHERE id = ?1",
            [id],
        )?;
    }
    Ok(json!({ "statement": get_statement(c, ws, &json!({ "id": statement }))? }))
}

/// Add a row the file is missing, after the row `args.after` (or as the first one).
pub(super) fn add_row(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let id = id_arg(args)?;
    let h = held(c, ws, id)?;
    let date = valid_date(text(args, "date").unwrap_or(""))?;
    let amount = positive_amount(args, "amount", &h.currency)?;
    let direction = direction_arg(args)?.ok_or("Say if this is money in or out.")?;
    let position: i64 = match args["after"].as_i64() {
        None => 0,
        Some(after) => c
            .query_row(
                "SELECT position + 1 FROM fin_statement_rows WHERE id = ?1 AND statement_id = ?2",
                [after, id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| missing("statement row", after))?,
    };
    c.execute(
        "UPDATE fin_statement_rows SET position = position + 1 WHERE statement_id = ?1 AND position >= ?2",
        params![id, position],
    )?;
    c.execute(
        "INSERT INTO fin_statement_rows (statement_id, position, page, line, row_date, description, amount_minor, direction)
         VALUES (?1, ?2, 0, 0, ?3, ?4, ?5, ?6)",
        params![id, position, date, text(args, "description").unwrap_or(""), amount, direction],
    )?;
    // Typed by the user, so there is nothing left to confirm.
    c.execute(
        "UPDATE fin_statement_rows SET confirmed = 1 WHERE id = ?1",
        [c.last_insert_rowid()],
    )?;
    Ok(json!({ "statement": get_statement(c, ws, args)? }))
}

/// "Yes, this payment is as the picture shows it."
pub(super) fn confirm_row(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let id = id_arg(args)?;
    let found: Option<(i64, bool)> = c
        .query_row(
            "SELECT statement_id, COALESCE(fixed_direction, direction) IS NOT NULL FROM fin_statement_rows WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (statement, has_direction) = found.ok_or_else(|| missing("statement row", id))?;
    if !held(c, ws, statement)?.is_scan {
        return Err("Only scanned payments are confirmed one by one.".into());
    }
    if !has_direction {
        return Err(
            "Correct this payment first: it doesn't say if money came in or went out.".into(),
        );
    }
    c.execute(
        "UPDATE fin_statement_rows SET confirmed = 1 WHERE id = ?1",
        [id],
    )?;
    Ok(json!({ "statement": get_statement(c, ws, &json!({ "id": statement }))? }))
}

/// The balance at the "opening" or "closing" of a scan, as the user confirms it.
pub(super) fn confirm_balance(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let id = id_arg(args)?;
    let h = held(c, ws, id)?;
    if !h.is_scan {
        return Err("Only the balances of a scan are confirmed.".into());
    }
    let amount = amount_from_json(&args["amount"], decimals(&h.currency))?;
    let sql = match text(args, "which") {
        Some("opening") => {
            "UPDATE fin_statements SET opening_minor = ?2, opening_ok = 1 WHERE id = ?1"
        }
        Some("closing") => {
            "UPDATE fin_statements SET closing_minor = ?2, closing_ok = 1 WHERE id = ?1"
        }
        _ => return Err("Say which balance.".into()),
    };
    c.execute(sql, params![id, amount])?;
    Ok(json!({ "statement": get_statement(c, ws, args)? }))
}

/// Put a held statement into the ledger. If its balance still doesn't add up, only
/// with `args.accept`.
pub(super) fn finish(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let id = id_arg(args)?;
    let h = held(c, ws, id)?;
    takes_payments(&account(c, ws, h.account_id)?)?;
    let rows = load_rows(c, id)?;
    if rows.iter().any(|r| !r.ignored && r.direction.is_none()) {
        return Err("Some rows don't say if money came in or went out.".into());
    }
    let result = check_stored(&h, &rows);
    if h.is_scan {
        // No way around these: "accept" is not looked at.
        if rows.iter().any(|r| !r.ignored && !r.confirmed) {
            return Err("Say yes to every payment first.".into());
        }
        if !(h.opening_ok && h.closing_ok && h.opening.is_some() && h.closing.is_some()) {
            return Err("Confirm the balance at the start and at the end first.".into());
        }
        if result.status != "verified" {
            return Err("The balance doesn't add up yet.".into());
        }
    }
    let status = match result.status {
        "held" if args["accept"] == json!(true) => "accepted",
        "held" => return Err("The balance doesn't add up yet.".into()),
        status => status,
    };
    c.execute(
        "UPDATE fin_statements SET status = ?2,
           period_start = MIN(period_start, (SELECT MIN(COALESCE(fixed_date, row_date)) FROM fin_statement_rows WHERE statement_id = ?1)),
           period_end   = MAX(period_end,   (SELECT MAX(COALESCE(fixed_date, row_date)) FROM fin_statement_rows WHERE statement_id = ?1))
         WHERE id = ?1",
        params![id, status],
    )?;
    Ok(filed(
        id,
        status,
        to_ledger(c, ws, id, &result, Vec::new())?,
    ))
}

/// Forget a held statement, so its file can be imported again.
pub(super) fn discard(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let id = id_arg(args)?;
    held(c, ws, id)?;
    c.execute("DELETE FROM fin_statements WHERE id = ?1", [id])?;
    Ok(json!({}))
}

/// What happened when a statement entered the ledger.
#[derive(Default)]
struct Filed {
    linked: matching::Linked,
    added: i64,
    categorized: i64,
    same_end_as: Option<String>,
}

/// Write a statement's rows to the ledger, and match them with what is there.
/// `after`: which of its rows came after the balance the user typed for that day.
fn to_ledger(
    c: &Connection,
    ws: &str,
    id: i64,
    result: &Check,
    after: Vec<bool>,
) -> rusqlite::Result<Filed> {
    let (_, h) = load_heads(c, ws, Some(id))?
        .pop()
        .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
    let (categories, rules) = (load_categories(c, ws)?, load_rules(c, ws)?);
    let last: i64 = c.query_row(
        "SELECT COALESCE(MAX(id), 0) FROM fin_transactions",
        [],
        |r| r.get(0),
    )?;
    for (i, r) in load_rows(c, id)?
        .into_iter()
        .enumerate()
        .filter(|(_, r)| !r.ignored)
    {
        let t = NewTxn {
            account_id: h.account_id,
            direction: r.direction.as_deref().unwrap_or("out"),
            name: &r.description,
            note: "",
            amount: r.amount,
            date: &r.date,
            category: find_category(&categories, &r.category)
                .map(|id| (id, "file"))
                .or_else(|| by_rule(&rules, &r.description)),
            source: "import",
        };
        let transaction_id = insert_txn(c, ws, &t)?;
        c.prepare_cached("UPDATE fin_statement_rows SET transaction_id = ?2 WHERE id = ?1")?
            .execute(params![r.id, transaction_id])?;
        if after.get(i) == Some(&true) {
            c.prepare_cached("UPDATE fin_transactions SET after_anchor = 1 WHERE id = ?1")?
                .execute([transaction_id])?;
        }
    }
    // Later statements are compared with this balance.
    c.prepare_cached("UPDATE fin_statements SET opening_minor = COALESCE(opening_minor, ?2), closing_minor = COALESCE(closing_minor, ?3)
         WHERE id = ?1")?.execute(params![id, result.opening, result.end],
    )?;

    // A statement that didn't add up may be wrong here too: the user is asked (`balance_question`).
    if h.status != "accepted" {
        if let Some(opening) = result.opening {
            set_anchor(c, h.account_id, id, opening, &h.start)?;
        }
    }
    let linked = matching::link_statement(c, ws, id)?;
    // Those that were there already are gone again: the older entry stays.
    let (added, categorized) = c.query_row(
        "SELECT COUNT(*), COUNT(category_id) FROM fin_transactions WHERE id > ?1",
        [last],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(Filed {
        linked,
        added,
        categorized,
        same_end_as: same_end_as(c, ws, id, h.account_id)?,
    })
}

/// Another file of the same days ends with the same balance, and the account doesn't: both files
/// very probably hold the same payments, under names that zanto can't match.
fn same_end_as(
    c: &Connection,
    ws: &str,
    id: i64,
    account_id: i64,
) -> rusqlite::Result<Option<String>> {
    let twin: Option<(String, i64, String)> = c
        .query_row(
            "SELECT o.file_name, o.closing_minor, MAX(o.period_end, s.period_end)
             FROM fin_statements s JOIN fin_statements o ON o.account_id = s.account_id AND o.id != s.id
             WHERE s.id = ?1 AND o.status != 'held' AND o.closing_minor = s.closing_minor
               AND o.period_start <= s.period_end AND s.period_start <= o.period_end
             ORDER BY o.id DESC LIMIT 1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((file, closing, day)) = twin else {
        return Ok(None);
    };
    let balance = balances(c, ws, &day)?.get(&account_id).copied();
    Ok((balance != Some(closing)).then_some(file))
}

/// The account's balance was `opening` before this statement began. A known balance is never
/// replaced by itself.
fn set_anchor(
    c: &Connection,
    account_id: i64,
    statement_id: i64,
    opening: i64,
    start: &str,
) -> rusqlite::Result<usize> {
    c.execute(
        "UPDATE fin_accounts SET anchor_minor = ?3, anchor_date = date(?4, '-1 day'), anchor_statement_id = ?2
         WHERE id = ?1 AND anchor_date IS NULL",
        params![account_id, statement_id, opening, start],
    )
}

/// After a statement is gone: if the account's balance came from it, the earliest checked
/// statement that is left gives a new one.
pub(super) fn restore_anchor(c: &Connection, account_id: i64) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE fin_accounts SET anchor_minor = NULL, anchor_date = NULL, anchor_at = NULL, anchor_statement_id = NULL
         WHERE id = ?1 AND anchor_statement_id IS NOT NULL
           AND anchor_statement_id NOT IN (SELECT id FROM fin_statements)",
        [account_id],
    )?;
    let first: Option<(i64, i64, String)> = c
        .query_row(
            "SELECT id, opening_minor, period_start FROM fin_statements
             WHERE account_id = ?1 AND status = 'verified' AND opening_minor IS NOT NULL
             ORDER BY period_start, id LIMIT 1",
            [account_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    if let Some((id, opening, start)) = first {
        set_anchor(c, account_id, id, opening, &start)?;
    }
    Ok(())
}

/// For the private checker: how well a file is read, without any of its text, amounts
/// or names. `choices` holds answers in the form of `Choices`, or is null.
pub fn describe(
    name: &str,
    bytes: &[u8],
    password: Option<&str>,
    is_card: bool,
    currency: &str,
    choices: &Value,
) -> String {
    examine(name, bytes, password, is_card, currency, choices).0
}

/// For the private checker: "same", or what differs from `expected`, which has the form
/// of the files in `testdata/expected`. Never any text or amounts.
/// With `choices` the outcome after the answer is expected.
pub fn compare(name: &str, bytes: &[u8], expected: &Value, choices: &Value) -> String {
    let currency = expected["account_currency"].as_str().unwrap_or("USD");
    let is_card = expected["account_type"] == "credit";
    let password = choices["password"].as_str();
    let found = examine(name, bytes, password, is_card, currency, choices).1;

    let mut out = Vec::new();
    let after = expected.get("then").filter(|_| !choices.is_null());
    let outcome = found["outcome"].as_str().unwrap_or_default();
    // "ask" stands for every question.
    let is_one = |wanted: &Value| {
        let wanted = wanted.as_str();
        wanted == Some(outcome) || wanted == outcome.split(':').next()
    };
    let others = expected["or"].as_array().filter(|_| after.is_none());
    if !is_one(after.unwrap_or(&expected["outcome"]))
        && !others.is_some_and(|o| o.iter().any(is_one))
    {
        out.push(format!("outcome: found {outcome}"));
    }
    let says = |key: &str| expected[key] == true;
    let note = found["notes"].as_array().is_some_and(|n| !n.is_empty());
    let incomplete = found["notes"]
        .as_array()
        .is_some_and(|n| n.iter().any(|n| n == statement::INCOMPLETE_NAMES));
    // Rows that are only right if the user is told what is missing.
    let with_note = expected
        .get("if_checked")
        .filter(|_| outcome == "checked" && after.is_none());
    if (with_note.is_some_and(|w| w["note"] == true) || says("note")) && !note {
        out.push("note: missing".to_string());
    }
    let wanted_rows = with_note
        .and_then(|w| w.get("rows"))
        .unwrap_or(&expected["rows"]);
    let same = |i: usize, field: &str, a: &Value, b: &Value| match (field, a.as_str(), b.as_str()) {
        ("description", Some(a), Some(b)) => {
            // The words of a name, however its lines are joined.
            let letters = |t: &str| match expected["spaces_count"] == false {
                true => t
                    .chars()
                    .filter(|c| c.is_alphanumeric())
                    .collect::<String>(),
                false => t.to_string(),
            };
            let (a, b) = (letters(a), letters(b));
            // The same in another script, or a part of the name if the user is told.
            a == b
                || says("more_name_is_fine") && a.starts_with(&b)
                || says("short_name_needs_note")
                    && incomplete
                    && !a.is_empty()
                    && format!(" {b} ").contains(&format!(" {a} "))
        }
        ("date", ..) => a == b || !a.is_null() && *a == expected["or_dates"][i],
        _ => a == b,
    };
    // Rows in another currency don't belong in the account.
    let wanted: Vec<&Value> = wanted_rows
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["currency"] == currency)
        .collect();
    if let Some(rows) = found["rows"].as_array() {
        for key in ["opening_cents", "closing_cents"] {
            // Without a line for it, the last balance beside a payment is the end.
            let is_end = key == "closing_cents"
                && found[key].is_null()
                && found["end_cents"] == expected[key];
            if found[key] != expected[key] && !is_end && !says("any_balance") {
                out.push(key.replace("_cents", " balance"));
            }
        }
        for i in 0..rows.len().max(wanted.len()) {
            let fields = match (rows.get(i), wanted.get(i)) {
                (Some(row), Some(wanted)) => ["date", "description", "cents", "currency"]
                    .into_iter()
                    .filter(|f| !same(i, f, &row[f], &wanted[f]))
                    .collect::<Vec<_>>()
                    .join(", "),
                (None, _) => "missing".to_string(),
                (_, None) => "not expected".to_string(),
            };
            if !fields.is_empty() {
                out.push(format!("row {}: {fields}", i + 1));
            }
        }
    } else if out.is_empty() && !wanted.is_empty() && outcome.starts_with("ask") {
        // "same" would hide that the rows weren't looked at.
        out.push("rows: not compared, a question is still open".to_string());
    }
    if out.is_empty() {
        "same".to_string()
    } else {
        out.join("\n")
    }
}

/// How a file is read: a report without any of its text, and all of it in the form of
/// the files in `testdata/expected`.
fn examine(
    name: &str,
    bytes: &[u8],
    password: Option<&str>,
    is_card: bool,
    currency: &str,
    choices: &Value,
) -> (String, Value) {
    let refused = |code: &str, more: &str| {
        let outcome = match code {
            "password_needed" => "ask:password".to_string(),
            "no_text" => "refused:scan".to_string(),
            _ => format!("refused:{code}"),
        };
        (
            format!("result: refused\nreason: {code}{more}"),
            json!({ "outcome": outcome }),
        )
    };
    let choices = match choices {
        Value::Null => Choices::default(),
        v => match serde_json::from_value(v.clone()) {
            Ok(choices) => choices,
            Err(_) => return refused("bad_choice", ""),
        },
    };
    let table = match read_table(name, bytes, password) {
        Ok(table) => table,
        Err(e) => return refused(e.code(), ""),
    };
    let pages = table.lines.iter().map(|l| l.page).max().unwrap_or(0);
    let head = format!("pages: {pages}\nlines: {}", table.lines.len());
    let s = match read(&table, &choices, is_card, currency) {
        Ok(s) => s,
        Err(p) => return refused(p.code, &format!("\n{head}")),
    };
    let fields: Vec<String> = s
        .used
        .columns
        .keys()
        .map(|f| format!("{f:?}").to_lowercase())
        .collect();
    let head = format!(
        "{head}\ncolumns: {} ({})",
        s.columns.len(),
        fields.join(", ")
    );
    if !s.asks.is_empty() {
        let names: Vec<&str> = s
            .asks
            .iter()
            .map(|ask| match *ask {
                "dayFirst" => "date_order",
                "unsignedIs" | "kinds" => "direction",
                "amountColumn" => "amount_column",
                "otherCurrency" => "currency",
                "totalRows" => "total_row",
                other => other,
            })
            .collect();
        return (
            format!(
                "result: needs answers\nreason: {}\n{head}",
                s.asks.join(", ")
            ),
            json!({ "outcome": format!("ask:{}", names.join(",")) }),
        );
    }
    let c = s.check();
    let at = match (c.status, c.row) {
        ("held", Some(i)) => format!("\nbreaks at: row {}", i + 1),
        ("held", None) => "\nbreaks at: closing balance".to_string(),
        _ => String::new(),
    };
    let printed = s.rows.iter().filter(|r| r.balance.is_some()).count();
    let text = format!(
        "result: {}{at}\nrows: {} ({printed} with a balance)\nopening balance: {}\nclosing balance: {}\n{head}",
        c.status,
        s.rows.len(),
        if s.opening.is_some() { "found" } else { "not found" },
        if s.closing.is_some() { "found" } else { "not found" },
    );
    let outcome = match c.status {
        "verified" => "checked",
        "unverified" => "not_checked",
        other => other,
    };
    let rows: Vec<Value> = s
        .rows
        .iter()
        .map(|r| {
            json!({ "date": r.date, "description": r.description,
                    "cents": net(r.amount, r.direction), "currency": currency })
        })
        .collect();
    let found = json!({ "outcome": outcome, "rows": rows,
                        "opening_cents": s.opening, "closing_cents": s.closing, "end_cents": s.check().end,
                        "notes": s.notes });
    (text, found)
}
