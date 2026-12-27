//! Statements in the database: previewing and importing a file, correcting a held
//! statement, and writing its rows to the ledger.
//!
//! The file is read by the caller (`ipc/finance.rs`), after the permission check.

use super::statement::{check, check_rows, net, read, Check, Choices, Row};
use super::*;
use sha2::{Digest, Sha256};
use zanto_core::tools::docs::parse_table::{read_table, ReadError, Table};

/// A statement file, read but not interpreted.
pub(crate) struct StatementFile {
    name: String,
    sha256: String,
    table: Result<Table, ReadError>,
}

impl StatementFile {
    /// Slow for a large PDF: run it off the async threads.
    pub(crate) fn read(name: &str, bytes: &[u8], password: Option<&str>) -> Self {
        Self {
            name: name.to_string(),
            sha256: format!("{:x}", Sha256::digest(bytes)),
            table: read_table(name, bytes, password),
        }
    }
}

fn problem(code: &str, text: impl Into<String>) -> Value {
    json!({ "problem": { "code": code, "text": text.into() } })
}

/// What reading `file` for `args.account_id` gives, without changing anything.
/// `args.choices` holds the user's answers. Either `problem` is set, or `asks` lists
/// what the user has to decide, or `status` has the result of the balance check.
pub(crate) fn preview_statement(
    data: &DataStore,
    file: &StatementFile,
    args: &Value,
) -> Result<Value, String> {
    run(data, file, args, false)
}

/// Import `file`. A held statement is stored, but its rows stay out of the ledger. `by`
/// is "user" or "ai".
pub(crate) fn import_statement(
    data: &DataStore,
    file: &StatementFile,
    args: &Value,
    by: &str,
) -> Result<Value, String> {
    undo::recorded(data, by, &format!("Imported {}", file.name), || {
        run(data, file, args, true)
    })?
}

/// The id of the account called `name`, or an error that lists the names.
pub(crate) fn account_named(data: &DataStore, name: &str) -> Result<i64, String> {
    ensure(data)?;
    let ws = data.workspace().to_string();
    let accounts = sql(data, |c| load_accounts(c, &ws))?;
    accounts
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(name.trim()))
        .map(|a| a.id)
        .ok_or_else(|| {
            let names: Vec<&str> = accounts.iter().map(|a| a.name.as_str()).collect();
            format!(
                "no account named \"{name}\". The accounts are: {}",
                names.join(", ")
            )
        })
}

fn run(data: &DataStore, file: &StatementFile, args: &Value, store: bool) -> Result<Value, String> {
    ensure(data)?;
    let ws = data.workspace().to_string();
    let account_id = args["account_id"]
        .as_i64()
        .ok_or("choose an account first")?;
    let account = sql(data, |c| load_accounts(c, &ws))?
        .into_iter()
        .find(|a| a.id == account_id)
        .ok_or("this account does not exist")?;
    let (dec, is_card) = (decimals(&account.currency), account.kind == "credit");

    if let Some(text) = sql(data, |c| already_imported(c, &ws, &file.sha256))? {
        return Ok(problem("already_imported", text));
    }
    let table = match &file.table {
        Ok(table) => table,
        Err(e) => return Ok(problem(e.code(), e.to_string())),
    };
    let user: Choices = match &args["choices"] {
        Value::Null => Choices::default(),
        v => serde_json::from_value(v.clone()).map_err(|e| format!("bad choices: {e}"))?,
    };
    let mut result = read(table, &user, is_card, dec);
    // A remembered layout answers what the user didn't.
    if let Ok(first) = &result {
        if let Some(known) = sql(data, |c| load_layout(c, account_id, &first.fingerprint))? {
            let choices = Choices {
                columns: if user.columns.is_empty() {
                    known.columns
                } else {
                    user.columns.clone()
                },
                day_first: user.day_first.or(known.day_first),
                decimal: user.decimal.or(known.decimal),
                unsigned_is: user.unsigned_is.clone().or(known.unsigned_is),
                year: user.year,
            };
            result = read(table, &choices, is_card, dec);
        }
    }
    let mut s = match result {
        Ok(s) => s,
        Err(p) => return Ok(problem(p.code, p.text)),
    };
    let mut out = json!({
        "file": file.name, "account": account.name, "currency": account.currency,
        "columns": s.columns, "sample": s.sample, "asks": s.asks, "choices": s.used, "status": null,
    });
    if !s.asks.is_empty() {
        return Ok(out);
    }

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
    let result = check_rows(s.opening, s.closing, &s.rows);
    let sum = |d: &str| {
        s.rows
            .iter()
            .filter(|r| r.direction == Some(d))
            .map(|r| r.amount)
            .sum::<i64>()
    };
    let major = |m: Option<i64>| m.map(|m| to_major(m, dec));
    out["status"] = json!(result.status);
    out["start"] = json!(start);
    out["end"] = json!(end);
    out["row_count"] = json!(s.rows.len());
    out["money_in"] = json!(to_major(sum("in"), dec));
    out["money_out"] = json!(to_major(sum("out"), dec));
    out["opening"] = json!(major(result.opening));
    out["opening_confirmed"] = json!(result.opening_confirmed);
    out["closing"] = json!(major(result.end.or(s.closing)));
    out["break"] = break_json(&result, dec, s.rows.iter().map(|r| r.line).collect());
    out["rows"] = s
        .rows
        .iter()
        .take(8)
        .map(|r| json!({ "date": r.date, "description": r.description, "amount": to_major(r.amount, dec), "direction": r.direction }))
        .collect();
    if !store {
        return Ok(out);
    }

    let (id, filed) = sql(data, |c| {
        let tx = c.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO fin_statements (workspace, account_id, file_name, file_sha256, period_start, period_end,
                                         opening_minor, closing_minor, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![ws, account_id, file.name, file.sha256, start, end, s.opening, s.closing, result.status, unix_now_pub() as i64],
        )?;
        let id = tx.last_insert_rowid();
        for (position, r) in s.rows.iter().enumerate() {
            insert_row(&tx, id, position as i64, r)?;
        }
        if result.status == "verified" || user != Choices::default() {
            tx.execute(
                "INSERT INTO fin_layouts (account_id, fingerprint, choices_json) VALUES (?1, ?2, ?3)
                 ON CONFLICT(account_id, fingerprint) DO UPDATE SET choices_json = excluded.choices_json",
                params![account_id, s.fingerprint, json!(s.used).to_string()],
            )?;
        }
        let filed = match result.status {
            "held" => Filed::default(),
            _ => to_ledger(&tx, &ws, id, &result)?,
        };
        tx.commit()?;
        Ok((id, filed))
    })?;
    out["statement_id"] = json!(id);
    filed.add_to(&mut out);
    Ok(out)
}

fn already_imported(c: &Connection, ws: &str, sha256: &str) -> rusqlite::Result<Option<String>> {
    c.query_row(
        "SELECT s.created_at, s.status, a.name FROM fin_statements s JOIN fin_accounts a ON a.id = s.account_id
         WHERE s.workspace = ?1 AND s.file_sha256 = ?2",
        params![ws, sha256],
        |r| {
            let day = format_ts_display(r.get::<_, i64>(0)? as u64)[..10].to_string();
            let held = if r.get::<_, String>(1)? == "held" { " and is waiting for your review" } else { "" };
            Ok(format!("this file was already imported into {} on {day}{held}", r.get::<_, String>(2)?))
        },
    )
    .optional()
}

fn load_layout(
    c: &Connection,
    account_id: i64,
    fingerprint: &str,
) -> rusqlite::Result<Option<Choices>> {
    let text: Option<String> = c
        .query_row(
            "SELECT choices_json FROM fin_layouts WHERE account_id = ?1 AND fingerprint = ?2",
            params![account_id, fingerprint],
            |r| r.get(0),
        )
        .optional()?;
    // An unreadable layout is only a lost shortcut: the user is asked again.
    Ok(text.and_then(|t| serde_json::from_str(&t).ok()))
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

/// Where the balance stops adding up, for the user. `lines` are the rows' lines in the file.
fn break_json(check: &Check, dec: u32, lines: Vec<u32>) -> Value {
    if check.status != "held" {
        return Value::Null;
    }
    let major = |m: Option<i64>| m.map(|m| to_major(m, dec));
    json!({
        // No row: the closing balance is what doesn't fit.
        "row": check.row, "line": check.row.map(|i| lines[i]),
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
}

fn load_rows(c: &Connection, statement_id: i64) -> rusqlite::Result<Vec<Stored>> {
    c.prepare(
        "SELECT id, page, line, raw_json, row_date, description, amount_minor, direction,
                COALESCE(fixed_date, row_date), COALESCE(fixed_description, description),
                COALESCE(fixed_amount_minor, amount_minor), COALESCE(fixed_direction, direction),
                category, balance_minor, ignored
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
}

fn load_heads(c: &Connection, ws: &str, id: Option<i64>) -> rusqlite::Result<Vec<(i64, Head)>> {
    c.prepare(
        "SELECT s.id, s.account_id, a.name, a.currency, s.file_name, s.status, s.period_start, s.period_end,
                s.opening_minor, s.closing_minor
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
            },
        ))
    })?
    .collect()
}

fn head(c: &Connection, ws: &str, id: i64) -> Result<Head, String> {
    load_heads(c, ws, Some(id))
        .map_err(|e| e.to_string())?
        .pop()
        .map(|(_, h)| h)
        .ok_or_else(|| format!("no statement with id {id}"))
}

fn check_stored(h: &Head, rows: &[Stored]) -> Check {
    // An ignored row's printed balance is ignored with it.
    let nets: Vec<_> = rows
        .iter()
        .filter(|r| !r.ignored)
        .map(|r| (net(r.amount, r.direction.as_deref()), r.balance))
        .collect();
    check(h.opening, h.closing, &nets)
}

/// All statements, held ones first.
pub(super) fn list_statements(data: &DataStore) -> Result<Value, String> {
    ensure(data)?;
    let ws = data.workspace().to_string();
    let list: Vec<Value> = sql(data, |c| load_heads(c, &ws, None))?
        .into_iter()
        .map(|(id, h)| json!({ "id": id, "file": h.file, "account": h.account, "status": h.status, "start": h.start, "end": h.end }))
        .collect();
    Ok(json!({ "statements": list }))
}

/// One statement with its rows and where its balance stops adding up.
pub(super) fn get_statement(data: &DataStore, args: &Value) -> Result<Value, String> {
    ensure(data)?;
    let id = id_arg(args)?;
    let ws = data.workspace().to_string();
    with(data, |c| {
        let h = head(c, &ws, id)?;
        let rows = load_rows(c, id).map_err(|e| e.to_string())?;
        let dec = decimals(&h.currency);
        let result = check_stored(&h, &rows);
        let active: Vec<&Stored> = rows.iter().filter(|r| !r.ignored).collect();
        let mut broken = break_json(&result, dec, active.iter().map(|r| r.line).collect());
        if let Some(i) = result.row {
            broken["row_id"] = json!(active[i].id);
        }
        let list: Vec<Value> = rows
            .iter()
            .map(|r| {
                let (date, description, amount, direction) = &r.printed;
                json!({
                    "id": r.id, "page": r.page, "line": r.line, "added": r.raw.is_none(), "ignored": r.ignored,
                    "date": r.date, "description": r.description, "amount": to_major(r.amount, dec),
                    "direction": r.direction, "balance": r.balance.map(|b| to_major(b, dec)),
                    "changed": (date, description, amount, direction) != (&r.date, &r.description, &r.amount, &r.direction),
                    "printed": { "date": date, "description": description, "amount": to_major(*amount, dec), "direction": direction },
                })
            })
            .collect();
        Ok(json!({
            "id": id, "file": h.file, "account": h.account, "currency": h.currency, "status": h.status,
            "start": h.start, "end": h.end, "check": result.status, "break": broken,
            "opening": h.opening.map(|v| to_major(v, dec)), "closing": h.closing.map(|v| to_major(v, dec)),
            "rows": list,
        }))
    })
}

/// Like `sql`, for steps that can fail with a message of their own. All or nothing.
fn with<T>(
    data: &DataStore,
    f: impl FnOnce(&Connection) -> Result<T, String>,
) -> Result<T, String> {
    sql(data, |c| {
        let tx = c.unchecked_transaction()?;
        let out = f(&tx);
        if out.is_ok() {
            tx.commit()?;
        }
        Ok(out)
    })?
}

fn held(c: &Connection, ws: &str, id: i64) -> Result<Head, String> {
    head(c, ws, id).and_then(|h| match h.status.as_str() {
        "held" => Ok(h),
        _ => Err("this statement is already in your ledger".to_string()),
    })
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
pub(super) fn fix_row(data: &DataStore, args: &Value) -> Result<Value, String> {
    ensure(data)?;
    let id = id_arg(args)?;
    let ws = data.workspace().to_string();
    let statement_id = with(data, |c| {
        let statement_id: i64 = c
            .query_row(
                "SELECT statement_id FROM fin_statement_rows WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .map_err(|_| format!("no statement row with id {id}"))?;
        let h = held(c, &ws, statement_id)?;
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
        )
        .map_err(|e| e.to_string())?;
        Ok(statement_id)
    })?;
    get_statement(data, &json!({ "id": statement_id }))
}

/// Add a row the file is missing, after the row `args.after` (or as the first one).
pub(super) fn add_row(data: &DataStore, args: &Value) -> Result<Value, String> {
    ensure(data)?;
    let id = id_arg(args)?;
    let ws = data.workspace().to_string();
    with(data, |c| {
        let h = held(c, &ws, id)?;
        let date = valid_date(text(args, "date").unwrap_or(""))?;
        let amount = positive_amount(args, "amount", &h.currency)?;
        let direction = direction_arg(args)?.ok_or("say if this is money in or out")?;
        let run = || -> rusqlite::Result<()> {
            let position: i64 = c
                .query_row(
                    "SELECT position + 1 FROM fin_statement_rows WHERE id = ?1 AND statement_id = ?2",
                    params![args["after"].as_i64(), id],
                    |r| r.get(0),
                )
                .optional()?
                .unwrap_or(0);
            c.execute(
                "UPDATE fin_statement_rows SET position = position + 1 WHERE statement_id = ?1 AND position >= ?2",
                params![id, position],
            )?;
            c.execute(
                "INSERT INTO fin_statement_rows (statement_id, position, page, line, row_date, description, amount_minor, direction)
                 VALUES (?1, ?2, 0, 0, ?3, ?4, ?5, ?6)",
                params![id, position, date, text(args, "description").unwrap_or(""), amount, direction],
            )?;
            Ok(())
        };
        run().map_err(|e| e.to_string())
    })?;
    get_statement(data, &json!({ "id": id }))
}

/// Put a held statement into the ledger. If its balance still doesn't add up, only
/// with `args.accept`.
pub(super) fn finish(data: &DataStore, args: &Value) -> Result<Value, String> {
    ensure(data)?;
    let id = id_arg(args)?;
    let ws = data.workspace().to_string();
    let filed = with(data, |c| {
        let h = held(c, &ws, id)?;
        let rows = load_rows(c, id).map_err(|e| e.to_string())?;
        if rows.iter().any(|r| !r.ignored && r.direction.is_none()) {
            return Err("some rows don't say if money came in or went out".to_string());
        }
        let result = check_stored(&h, &rows);
        let status = match result.status {
            "held" if args["accept"] == json!(true) => "accepted",
            "held" => return Err("the balance doesn't add up yet".to_string()),
            status => status,
        };
        let run = || {
            c.execute(
                "UPDATE fin_statements SET status = ?2,
                   period_start = MIN(period_start, (SELECT MIN(COALESCE(fixed_date, row_date)) FROM fin_statement_rows WHERE statement_id = ?1)),
                   period_end   = MAX(period_end,   (SELECT MAX(COALESCE(fixed_date, row_date)) FROM fin_statement_rows WHERE statement_id = ?1))
                 WHERE id = ?1",
                params![id, status],
            )?;
            to_ledger(c, &ws, id, &result)
        };
        run().map_err(|e| e.to_string())
    })?;
    let mut out = get_statement(data, &json!({ "id": id }))?;
    filed.add_to(&mut out);
    Ok(out)
}

/// Forget a held statement, so its file can be imported again.
pub(super) fn discard(data: &DataStore, args: &Value) -> Result<Value, String> {
    ensure(data)?;
    let id = id_arg(args)?;
    let ws = data.workspace().to_string();
    with(data, |c| {
        held(c, &ws, id)?;
        c.execute("DELETE FROM fin_statements WHERE id = ?1", [id])
            .map_err(|e| e.to_string())
    })?;
    list_statements(data)
}

/// What happened when a statement entered the ledger.
#[derive(Default)]
struct Filed {
    /// The user has to decide about the account's opening balance.
    asks_opening: bool,
    linked: matching::Linked,
}

impl Filed {
    fn add_to(&self, out: &mut Value) {
        out["asks_opening"] = json!(self.asks_opening);
        out["already_there"] = json!(self.linked.matched);
        out["to_review"] = json!(self.linked.waiting);
    }
}

/// Write a statement's rows to the ledger, and match them with what is there.
fn to_ledger(c: &Connection, ws: &str, id: i64, result: &Check) -> rusqlite::Result<Filed> {
    let (_, h) = load_heads(c, ws, Some(id))?
        .pop()
        .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
    let (categories, rules) = (category_names(c, ws)?, category_rules(c, ws)?);
    for r in load_rows(c, id)?.into_iter().filter(|r| !r.ignored) {
        let t = Txn {
            id: 0,
            kind: if r.direction.as_deref() == Some("in") {
                TxnKind::Income
            } else {
                TxnKind::Expense
            },
            amount: r.amount,
            currency: h.currency.clone(),
            category: resolve_category_pure(&r.description, Some(&r.category), &categories, &rules),
            date: r.date,
            merchant: r.description,
            note: String::new(),
            account: h.account.clone(),
            to: None,
            source: "import".to_string(),
        };
        let transaction_id = insert_txn(c, ws, h.account_id, &t, None)?;
        c.prepare_cached("UPDATE fin_statement_rows SET transaction_id = ?2 WHERE id = ?1")?
            .execute(params![r.id, transaction_id])?;
    }
    // Later statements are compared with this balance.
    c.prepare_cached("UPDATE fin_statements SET opening_minor = COALESCE(opening_minor, ?2), closing_minor = COALESCE(closing_minor, ?3)
         WHERE id = ?1")?.execute(params![id, result.opening, result.end],
    )?;

    let asks_opening = file_opening(c, id, &h, result.opening)?;
    Ok(Filed {
        asks_opening,
        linked: matching::link_statement(c, ws, id)?,
    })
}

/// The earliest statement sets the account's opening balance. Returns true if the user
/// has to agree first.
fn file_opening(c: &Connection, id: i64, h: &Head, opening: Option<i64>) -> rusqlite::Result<bool> {
    let Some(opening) = opening else {
        return Ok(false);
    };
    let (typed, since): (i64, Option<String>) = c.query_row(
        "SELECT opening_minor, opening_date FROM fin_accounts WHERE id = ?1",
        [h.account_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let earliest: bool = c.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM fin_statements
                           WHERE account_id = ?1 AND id != ?2 AND status != 'held' AND period_start <= ?3)",
        params![h.account_id, id, h.start],
        |r| r.get(0),
    )?;
    if !earliest {
        return Ok(false);
    }
    // Only a value the user typed, or a statement that didn't add up, needs a question.
    let safe = h.status != "accepted" && (since.is_some() || typed == 0 || typed == opening);
    if safe {
        set_opening(c, h.account_id, opening, &h.start)?;
    }
    Ok(!safe)
}

fn set_opening(
    c: &Connection,
    account_id: i64,
    opening: i64,
    date: &str,
) -> rusqlite::Result<usize> {
    c.execute(
        "UPDATE fin_accounts SET opening_minor = ?2, opening_date = ?3 WHERE id = ?1",
        params![account_id, opening, date],
    )
}

/// After an undone import: an account left without an opening balance takes the one of its
/// earliest remaining statement.
pub(super) fn restore_opening(c: &Connection, account_id: i64) -> rusqlite::Result<()> {
    let first: Option<(i64, String)> = c
        .query_row(
            "SELECT s.opening_minor, s.period_start FROM fin_statements s JOIN fin_accounts a ON a.id = s.account_id
             WHERE a.id = ?1 AND a.opening_date IS NULL AND a.opening_minor = 0
               AND s.status IN ('verified','unverified') AND s.opening_minor IS NOT NULL
             ORDER BY s.period_start, s.id LIMIT 1",
            [account_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((opening, start)) = first {
        set_opening(c, account_id, opening, &start)?;
    }
    Ok(())
}

/// The user agreed: the account starts with this statement's opening balance.
pub(super) fn use_opening(data: &DataStore, args: &Value) -> Result<Value, String> {
    ensure(data)?;
    let id = id_arg(args)?;
    let ws = data.workspace().to_string();
    with(data, |c| {
        let h = head(c, &ws, id)?;
        let opening = h
            .opening
            .filter(|_| h.status != "held")
            .ok_or("this statement has no opening balance to use")?;
        set_opening(c, h.account_id, opening, &h.start).map_err(|e| e.to_string())
    })?;
    Ok(json!({ "status": "saved" }))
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
    if found["outcome"] != *after.unwrap_or(&expected["outcome"]) {
        out.push(format!(
            "outcome: found {}",
            found["outcome"].as_str().unwrap_or_default()
        ));
    }
    let wanted = expected["rows"].as_array().map_or(&[][..], Vec::as_slice);
    if let Some(rows) = found["rows"].as_array() {
        for key in ["opening_cents", "closing_cents"] {
            if found[key] != expected[key] {
                out.push(key.replace("_cents", " balance"));
            }
        }
        for i in 0..rows.len().max(wanted.len()) {
            let fields = match (rows.get(i), wanted.get(i)) {
                (Some(row), Some(wanted)) => ["date", "description", "cents", "currency"]
                    .into_iter()
                    .filter(|f| row[f] != wanted[f])
                    .collect::<Vec<_>>()
                    .join(", "),
                (None, _) => "missing".to_string(),
                (_, None) => "not expected".to_string(),
            };
            if !fields.is_empty() {
                out.push(format!("row {}: {fields}", i + 1));
            }
        }
    } else if out.is_empty() && !wanted.is_empty() {
        // A question or a refusal: "same" would hide that the rows weren't looked at.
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
    let s = match read(&table, &choices, is_card, decimals(currency)) {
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
                "day_first" => "date_order",
                "unsigned_is" => "direction",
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
    let c = check_rows(s.opening, s.closing, &s.rows);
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
                        "opening_cents": s.opening, "closing_cents": s.closing });
    (text, found)
}
