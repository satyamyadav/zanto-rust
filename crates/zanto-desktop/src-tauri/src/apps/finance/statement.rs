//! Reading a bank or card statement: find the table, decide how its dates and
//! amounts are written, and check the balances. No storage and no AI.
//!
//! Amounts are minor units. Balances are always "what the user owns", so a card's
//! printed balance (money owed) is negated while reading.

use super::money::{
    date_ordinal, decimal_separator, decimals, month_named, parse_amount, parse_date, plain_amount,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use zanto_core::tools::docs::parse_table::{Cell, Line, Table};

mod accounts;
mod amounts;
mod around;
mod balances;
mod belongs;
mod cells;
mod check;
mod columns;
mod complete;
mod dates;
mod grid;
mod header;
mod lines;
mod names;
mod reader;
mod rows;
mod sections;
mod signs;
mod words;
use balances::Role;
pub(super) use check::{check, check_rows, Check};
use {
    accounts::*, amounts::*, around::*, belongs::*, cells::*, check::*, dates::*, grid::*,
    header::*, lines::*, reader::*, rows::*, sections::*, signs::*, words::*,
};

/// So many of the largest amounts still fit into a sum.
const MAX_ROWS: usize = 5000;
/// Ten for each payment: more is no statement, and would take minutes.
const MAX_LINES: usize = 50_000;
const MAX_COLUMNS: usize = 1000;
/// Lines shown when the user has to say what the columns are.
const SAMPLE_ROWS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Field {
    Date,
    Description,
    Reference,
    Category,
    Debit,
    Credit,
    Amount,
    /// A column that only says CR or DR.
    Mark,
    Balance,
    /// The rest is found by its header only, never chosen by the user.
    Fee,
    Currency,
    Status,
    /// CR or DR of the balance, in a column of its own.
    BalanceMark,
}
use Field::*;

/// What the window can choose for a column: `ColumnUse` in `ipc.ts`.
fn is_choice(field: &Field) -> bool {
    !matches!(field, Fee | Currency | Status | BalanceMark)
}

const MONEY: [Field; 4] = [Debit, Credit, Amount, Balance];

/// What the file may not settle by itself. Filled by the user or a remembered layout;
/// what the file does settle wins, except for `columns` and `unsigned_is`. In a layout,
/// `unsigned_is` and `kinds` are always empty: such an answer is about one file, see `files`.
/// Layouts stored by the first version have names with a "_".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Choices {
    /// Column number of each field. With a date column it replaces the header, else it
    /// changes only the fields it names.
    pub(super) columns: BTreeMap<Field, usize>,
    #[serde(alias = "day_first", skip_serializing_if = "Option::is_none")]
    pub(super) day_first: Option<bool>,
    /// "26-03-02" is 2 March 2026.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) year_first: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) decimal: Option<char>,
    /// Direction of an amount without a minus sign: `in` or `out`.
    #[serde(alias = "unsigned_is", skip_serializing_if = "Option::is_none")]
    pub(super) unsigned_is: Option<String>,
    /// Year of the last row, for dates like "03 DEC".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) year: Option<i64>,
    /// Rows that name another currency: `same` (their amounts are in the account's
    /// currency) or `skip`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) other_currency: Option<String>,
    /// Rows that look like totals: `import` or `skip`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) total_rows: Option<String>,
    /// Rows that the file calls reversed or refunded: `import` or `skip`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) taken_back: Option<String>,
    /// The amount contains the fee beside it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) fee_inside: Option<bool>,
    /// Direction of each kind of payment, like "refund", where amounts have no sign.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) kinds: BTreeMap<String, String>,
    /// Only in a layout: the answers about directions, by the SHA-256 of the file they were given for.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    files: BTreeMap<String, Directions>,
    /// `card` or `bank`: what the statement is, if it isn't what the account is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) statement_is: Option<String>,
    /// The same payments are in another account, and belong to this one as well.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) also_here: Option<bool>,
    /// `Row::position` of the rows that came after the account's typed balance.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) after_balance: Option<Vec<usize>>,
    /// Columns that nothing explains, and that the user has seen and not used.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) ignored: Vec<usize>,
    /// `columns` are what the user said about an earlier file.
    #[serde(skip)]
    is_remembered: bool,
    /// Only to see if the balances fit: nothing else is tried.
    #[serde(skip)]
    trying: bool,
    /// When the first reading began, also for those that only try something.
    #[serde(skip)]
    started: Option<Instant>,
}

/// What the user said about the directions in one file. In the next one, a payment of the same
/// kind can go the other way.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Directions {
    #[serde(skip_serializing_if = "Option::is_none")]
    unsigned_is: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    kinds: BTreeMap<String, String>,
}

/// Many times what the largest real file needs. The caller can't stop a thread, so it stops itself.
const TIME_LIMIT: Duration = Duration::from_secs(30);

fn in_time(started: Option<Instant>) -> Result<(), Problem> {
    match started.is_some_and(|s| s.elapsed() > TIME_LIMIT) {
        true => problem("too_slow", "Reading this file takes too long. Ask your bank's website for another format, such as CSV, or for a shorter period."),
        false => Ok(()),
    }
}

impl Choices {
    /// What the user said, else what is remembered; `file` is the SHA-256. The year, the sums,
    /// another currency and the payments after the balance are not remembered.
    pub(super) fn or(self, mut known: Choices, file: &str) -> Choices {
        let own = known.files.remove(file).unwrap_or_default();
        let is_new = self.columns.contains_key(&Date);
        Choices {
            is_remembered: !is_new && !known.columns.is_empty(),
            ignored: if is_new { vec![] } else { known.ignored },
            columns: if is_new {
                self.columns
            } else {
                known.columns.into_iter().chain(self.columns).collect()
            },
            year_first: self
                .year_first
                .or(known.year_first.filter(|_| self.day_first.is_none())),
            day_first: self.day_first.or(known.day_first),
            decimal: self.decimal.or(known.decimal),
            unsigned_is: self.unsigned_is.or(own.unsigned_is),
            kinds: own.kinds.into_iter().chain(self.kinds).collect(),
            fee_inside: self.fee_inside.or(known.fee_inside),
            statement_is: self.statement_is.or(known.statement_is),
            ..self
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Row {
    /// Place among all rows of the file, from 0, also those that are left out.
    pub(super) position: usize,
    pub(super) page: u32,
    pub(super) line: u32,
    /// The printed cells, never changed.
    pub(super) cells: Vec<String>,
    pub(super) date: String,
    pub(super) description: String,
    pub(super) reference: String,
    pub(super) category: String,
    /// More than 0.
    pub(super) amount: i64,
    /// `in`, `out`, or unknown.
    pub(super) direction: Option<&'static str>,
    pub(super) balance: Option<i64>,
}

pub(super) fn net(amount: i64, direction: Option<&str>) -> Option<i64> {
    direction.map(|d| if d == "in" { amount } else { -amount })
}

/// Why a file is refused. `code` is safe to print; `text` is for the user.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Problem {
    pub(super) code: &'static str,
    pub(super) text: String,
}

fn problem<T>(code: &'static str, text: impl Into<String>) -> Result<T, Problem> {
    Err(Problem {
        code,
        text: text.into(),
    })
}

fn no_table<T>() -> Result<T, Problem> {
    problem(
        "no_table",
        "zanto found no table with dates and amounts in this file.",
    )
}

#[derive(Debug, Clone)]
pub(super) struct Statement {
    pub(super) columns: Vec<String>,
    pub(super) sample: Vec<Vec<String>>,
    /// Identifies files of the same layout.
    pub(super) fingerprint: String,
    /// Questions for the user: `Ask` in `ipc.ts`. If any, there are no rows.
    pub(super) asks: Vec<&'static str>,
    /// Columns that hold something, but nothing zanto uses.
    pub(super) unused_columns: Vec<usize>,
    /// More than one column could be the amount.
    pub(super) amount_columns: Vec<usize>,
    /// With the number of payments: "GBP (3 payments)".
    pub(super) other_currencies: Vec<String>,
    /// What the user left out, for the list of changes: "GBP (3 payments)", "2 lines".
    pub(super) left_out: Vec<String>,
    /// Rows that may be sums and not payments.
    pub(super) total_rows: Vec<Row>,
    /// Rows that the file calls reversed or refunded.
    pub(super) taken_back: Vec<Row>,
    /// Kinds of payments that don't say if they are in or out, each with one of them.
    pub(super) kinds: Vec<(String, Row)>,
    /// A payment with a fee beside it, and that fee, for the question.
    pub(super) fee_row: Option<(Row, i64)>,
    /// What can stand first in the dates, for the question: "day", "month", "year".
    pub(super) date_orders: Vec<&'static str>,
    /// What the words around the payments say it is, `card` or `bank`, if the account isn't.
    pub(super) looks_like: Option<&'static str>,
    /// A row whose amount doesn't say if it is in or out, for the question.
    pub(super) unsigned_row: Option<Row>,
    /// An amount that can be read in two ways, for the question.
    pub(super) unclear_amount: Option<String>,
    /// What the user should know about the reading, as sentences.
    pub(super) notes: Vec<String>,
    /// Something in the file isn't understood, or missing: it can't be "checked".
    pub(super) is_doubtful: bool,
    /// Pending rows, left out.
    pub(super) pending: usize,
    /// The choices this reading used.
    pub(super) used: Choices,
    /// Those of its columns that the header didn't say.
    pub(super) answered: BTreeMap<Field, usize>,
    /// Oldest first.
    pub(super) rows: Vec<Row>,
    pub(super) period: Option<(String, String)>,
    pub(super) opening: Option<i64>,
    pub(super) closing: Option<i64>,
}

impl Statement {
    /// What to remember for the next file with this layout. `known` is what was remembered so far,
    /// `user` what the user said about this file.
    pub(super) fn learned(&self, known: Option<Choices>, user: &Choices, file: &str) -> Choices {
        let mut files = known.unwrap_or_default().files;
        if user.unsigned_is.is_some() || !user.kinds.is_empty() {
            let own = files.entry(file.to_string()).or_default();
            own.unsigned_is = user.unsigned_is.clone().or(own.unsigned_is.take());
            own.kinds.extend(user.kinds.clone());
        }
        Choices {
            columns: self.answered.clone(),
            unsigned_is: None,
            kinds: BTreeMap::new(),
            files,
            ..self.used.clone()
        }
    }

    /// Whether the balances prove the rows.
    pub(super) fn check(&self) -> Check {
        let mut found = check_rows(self.opening, self.closing, &self.rows);
        found.doubt(self.is_doubtful);
        found
    }
}

fn cant_read(table: &Table) -> String {
    let others = match (table.is_pdf, table.typed_numbers) {
        (true, _) => "CSV or Excel",
        (_, true) => "PDF or CSV",
        _ => "PDF or Excel",
    };
    format!("zanto can't read this bank's file yet. Try the {others} file.")
}

pub(super) const INCOMPLETE_NAMES: &str = "Some names in this file may be incomplete.";

const PAGES_MISSING: &str = "Pages of this statement may be missing. Compare it with the one from your bank, or get it there again.";

const PAGE_TWICE: &str =
    "Two pages of this file have the same payments. If it is one page twice, remove one of them.";

const ONLY_PENDING: &str =
    "This file has only pending or cancelled payments. They come with your next file.";

/// The first three, as printed.
fn some_of(lines: impl ExactSizeIterator<Item = String>) -> String {
    let more = if lines.len() > 3 { ", …" } else { "" };
    let first: Vec<String> = lines.take(3).map(|text| format!("\"{text}\"")).collect();
    first.join(", ") + more
}

fn too_many_rows<T>() -> Result<T, Problem> {
    problem(
        "too_many_rows",
        format!(
            "This file is too long: zanto reads up to {MAX_ROWS} payments. Ask your bank for a shorter period."
        ),
    )
}

/// Read a statement. `is_card`: balances are money owed, plain amounts are purchases.
/// `currency` is the account's.
pub(super) fn read(
    table: &Table,
    choices: &Choices,
    is_card: bool,
    currency: &str,
) -> Result<Statement, Problem> {
    let started = choices.started.or_else(|| Some(Instant::now()));
    in_time(started)?;
    let mut choices = Choices {
        started,
        ..choices.clone()
    };
    let is_card = choices
        .statement_is
        .as_deref()
        .map_or(is_card, |is| is == "card");
    if table.lines.len() > MAX_LINES {
        return too_many_rows();
    }
    if table.lines.iter().any(|l| l.cells.len() > MAX_COLUMNS) {
        return no_table();
    }

    let decimals = decimals(currency);
    let columns = |given: &BTreeMap<Field, usize>| -> Result<_, Problem> {
        let grid = grid(table, given, started)?;
        let mut fields = grid.fields.clone();
        if !given.contains_key(&Date) {
            columns::settle(&mut fields, &grid.columns, &grid.lines);
            fields.extend(given);
        }
        columns::find_status(&mut fields, &grid.lines);
        Ok((grid, fields))
    };
    let (mut grid, mut fields) = columns(&choices.columns)?;
    // What the header says as well is no answer: it is read anew for each file.
    if choices.is_remembered {
        let own = columns(&BTreeMap::new())?;
        let is_own = |(f, i): (&Field, &usize)| own.1.get(f) == Some(i);
        if choices.columns.iter().all(is_own) {
            (grid, fields) = own;
            (choices.columns, choices.is_remembered) = (BTreeMap::new(), false);
        }
    }
    let choices = &choices;
    // "DR" in each line, behind the balance: money out, or the balance is overdrawn.
    let open_mark = columns::open_mark(&fields, &grid.lines);
    let is_other = |own| choices.unsigned_is.as_deref().is_some_and(|is| is != own);
    if open_mark.is_some_and(is_other) {
        let mark = fields.remove(&Mark);
        fields.extend(mark.map(|i| (BalanceMark, i)));
    }
    if table.is_pdf {
        join_dates(&mut grid.lines, &fields);
    }
    let grid = grid;
    let has = |fields: &BTreeMap<Field, usize>, f| fields.contains_key(&f);
    let mut out = Statement {
        sample: grid
            .lines
            .iter()
            .map(|(_, cells)| cells)
            .filter(|cells| cells.iter().filter(|c| !c.is_empty()).count() >= 2)
            .take(SAMPLE_ROWS)
            .map(|cells| cells.iter().map(|c| cut(c, 100)).collect())
            .collect(),
        columns: grid.columns.clone(),
        fingerprint: grid.fingerprint.clone(),
        asks: Vec::new(),
        unused_columns: Vec::new(),
        amount_columns: Vec::new(),
        other_currencies: Vec::new(),
        left_out: Vec::new(),
        total_rows: Vec::new(),
        taken_back: Vec::new(),
        kinds: Vec::new(),
        fee_row: None,
        date_orders: Vec::new(),
        looks_like: None,
        unsigned_row: None,
        unclear_amount: None,
        notes: Vec::new(),
        is_doubtful: false,
        pending: 0,
        used: Choices {
            columns: fields
                .clone()
                .into_iter()
                .filter(|(f, _)| is_choice(f))
                .collect(),
            ..choices.clone()
        },
        answered: choices.columns.clone(),
        rows: Vec::new(),
        period: None,
        opening: None,
        closing: None,
    };
    if table.is_pdf && grid.header.is_none() && !choices.columns.contains_key(&Date) {
        return problem("unknown_layout", cant_read(table));
    }
    // Payments without their names help nobody, and the user can see where they are.
    let unnamed = !has(&fields, Description) && !choices.columns.contains_key(&Date);
    if !has(&fields, Date)
        || !(has(&fields, Amount) || has(&fields, Debit) || has(&fields, Credit))
        || unnamed
    {
        out.asks.push("columns");
        return Ok(out);
    }

    let mut r = Reader {
        table,
        choices,
        is_card,
        currency,
        decimals,
        separator: '.',
        grid,
        fields,
    };
    if let Some(found) = by_own_column(&r, &mut out) {
        return found;
    }
    r.separator = decimal_sign(&r, &mut out)?;
    let headings = headings(&r);
    let mut sorted = sort(&r, &headings)?;
    out.unused_columns = unused_columns(&r, &sorted.raws, &out.amount_columns);
    refuse_cut_off(&r, &sorted)?;
    if sorted.raws.is_empty() {
        let mut unreadable = Vec::new();
        for (kind, (line, _)) in sorted.kinds.iter().zip(&r.grid.lines) {
            if let Kind::Unreadable(why) = kind {
                unreadable.push(format!("{}: {why}", r.where_is(line)));
            }
        }
        return match (unreadable.is_empty(), sorted.pending_lines.is_empty()) {
            (false, _) => r.refuse(&unreadable),
            (_, false) => problem("no_rows", ONLY_PENDING),
            _ => problem("no_rows", "There are no payments in this file."),
        };
    }
    r.in_time()?;
    let (owners, is_cut) = names::join(&r, &sorted.kinds, &mut sorted.raws);
    let is_name_unsure = is_cut || sorted.is_name_unsure || headings.is_name_unsure;
    let around = surroundings(&r, &sorted.raws, &owners, sorted.first_balance)?;
    let first_of = settle_dates(&r, &mut sorted.raws, &around, &mut out)?;
    let (start, end) = settle_balances(&around, &sorted.raws, first_of);
    doubt_outside(&mut sorted.raws, &r.grid, &around.claims, (start, end));
    let claims = &around.claims;
    let value = |i: Option<usize>| i.and_then(|i| claims[i].value);
    let printed = (value(start), value(end));
    // Some card exports print money owed as a negative balance.
    out.opening = printed.0.map(|p| owned(p, is_card));
    out.closing = printed.1.map(|p| owned(p, is_card));
    let is_owed = settle_signs(&r, &mut sorted, printed, &mut out)?;

    let raws = &mut sorted.raws;
    if let Some(code) = &around.currency {
        for raw in raws.iter_mut().filter(|r| r.foreign.is_none()) {
            let own = r.get(&raw.row.cells, Currency).to_uppercase();
            raw.foreign = (!own.contains(currency)).then(|| code.clone());
        }
    }
    let unsure_direction = directions_by_heading(&r, raws)?;

    let raws = &sorted.raws;
    let mut proof = Proof {
        r: &r,
        is_owed,
        opening: out.opening,
        closing: out.closing,
    };
    // "Current balance" can be that of the end. It is, if it fits.
    if proof.opening.is_some() && proof.closing.is_none() {
        let booked: Vec<&Raw> = raws.iter().filter(|r| !r.not_booked).collect();
        let now = claims
            .iter()
            .filter(|c| [Role::Now, Role::Bare].contains(&c.role));
        for value in now.filter_map(|c| c.value) {
            proof.closing = Some(owned(value, is_card));
            if proof
                .result(&booked)
                .is_some_and(|(_, rows)| proof.verified(&rows))
            {
                break;
            }
            proof.closing = None;
        }
        out.closing = proof.closing;
    }
    r.in_time()?;
    let left_out = |cancelled: bool| {
        let rows = raws.iter().filter(|r| r.not_booked);
        rows.filter(|r| r.is_cancelled == cancelled).count()
    };
    out.pending = sorted.pending_lines.len() + left_out(false);
    if left_out(true) > 0 {
        let cancelled = count(left_out(true), "cancelled payment");
        out.notes.push(format!("{cancelled} left out."));
    }
    // A line that may be a payment comes before any question.
    let harmless = harmless(&r, &sorted, (out.opening, out.closing));
    if out.opening.is_none() || out.closing.is_none() {
        let is_value = |i: usize| claims.iter().any(|c| c.value_line == r.grid.at[i]);
        let mut unreadable = Vec::new();
        for (i, kind) in sorted.kinds.iter().enumerate() {
            if let Kind::Unreadable(why) = kind {
                if !harmless.contains(&i) && !is_value(i) {
                    unreadable.push(format!("{}: {why}", r.where_is(r.grid.lines[i].0)));
                }
            }
        }
        if !unreadable.is_empty() {
            return r.refuse(&unreadable);
        }
    }
    let kept = belonging(&proof, raws, &mut out)?;

    r.in_time()?;
    let Some((side, rows)) = proof.result(&kept) else {
        ask_direction(&r, &kept, &mut out);
        return Ok(out);
    };
    out.used.unsigned_is = side.or(out.used.unsigned_is);
    let found = check_rows(out.opening, out.closing, &rows);
    if open_mark.is_some() && choices.unsigned_is.is_none() && found.status == "verified" {
        out.unsigned_row = rows.first().cloned();
        out.used.unsigned_is = open_mark.map(String::from);
        out.asks.push("unsignedIs");
        return Ok(out);
    }
    if let Some(line) = unsure_direction.filter(|_| found.status != "verified") {
        return unclear_direction(&line);
    }
    // The first payment is above all balances, unless there is one at the start.
    let is_first = |r: &Raw| rows.first().is_some_and(|f| f.position == r.row.position);
    let is_shown =
        |r: &&&Raw| found.status == "verified" && (out.opening.is_some() || !is_first(r));
    let with_fee = || kept.iter().filter(|r| r.fee.is_some());
    let fee = with_fee().find_map(|r| Some((r.row.clone(), r.fee?)));
    if found.status != "held"
        && choices.fee_inside.is_none()
        && fee.is_some()
        && !with_fee().any(|r| is_shown(&r))
    {
        out.fee_row = fee;
        out.asks.push("feeInside");
    }

    // Every line has an outcome, and "checked" means that none is unread.
    let ends_proven = out.opening.is_some() && out.closing.is_some() && found.status == "verified";
    let told = Told {
        headings: &headings,
        sorted: &sorted,
        at: &r.grid.at,
        owners: &owners,
        claims,
        rows: &rows,
        found: &found,
        closing: out.closing,
        ends_proven,
        harmless: if found.status == "verified" {
            &harmless
        } else {
            &[]
        },
    };
    let Found {
        lines,
        unclear,
        unproven,
    } = outcomes(&r, &told)?;
    if !unproven.is_empty() {
        out.is_doubtful = true;
        out.notes.push(format!(
            "The payments don't lead to these sums of the file: {}.",
            some_of(unproven.iter().map(|i| text_of(&table.lines[*i])))
        ));
    }
    if let Some(text) = unclear {
        out.is_doubtful = true;
        out.notes.push(format!(
            "zanto doesn't understand this balance in the file: \"{text}\"."
        ));
    }
    let mut unread: Vec<(&Line, &String, bool)> = Vec::new();
    for (line, outcome) in table.lines.iter().zip(&lines) {
        if let Outcome::Unread { why, dated } = outcome {
            unread.push((line, why, *dated));
        }
    }
    let later = (0..lines.len()).filter(|i| lines[*i] == Outcome::Later);
    out.pending += later
        .filter(|i| r.grid.at.binary_search(i).is_err())
        .count();
    out.is_doubtful |= !unread.is_empty();
    let again = lines.iter().filter(|l| **l == Outcome::Repeats).count();
    if again > 0 {
        let (repeat, are) = if again == 1 {
            ("repeats", "was")
        } else {
            ("repeat", "were")
        };
        out.notes.push(format!(
            "{} {repeat} a payment on another page and {are} left out.",
            count(again, "line")
        ));
    }
    // The user can see what was taken for no payment, unless the balances prove it. "Instalment
    // plans" can have some that belong to them.
    let is_left_out = |i: &usize| {
        let is_open = !ends_proven || headings.section[*i] == Some(Section::Other);
        let mut values = table.lines[*i].cells.iter();
        lines[*i] == Outcome::Other
            && is_open
            && values.any(|c| numbers(&r, &c.text).iter().any(|v| *v != Some(0)))
    };
    let left_out: Vec<usize> = (0..lines.len()).filter(is_left_out).collect();
    if !left_out.is_empty() {
        out.notes.push(format!(
            "{} left out because {} look like a payment: {}.",
            count(left_out.len(), "line"),
            if left_out.len() == 1 {
                "it doesn't"
            } else {
                "they don't"
            },
            some_of(left_out.iter().map(|i| text_of(&table.lines[*i])))
        ));
    }
    // It may be a payment, and nothing shows that none is missing.
    if !choices.trying && !ends_proven && unread.iter().any(|u| u.2) {
        let lines = unread.iter().filter(|u| u.2);
        let lines: Vec<String> = lines
            .map(|(line, why, _)| format!("{}: {why}", r.where_is(line)))
            .collect();
        return r.refuse(&lines);
    }
    if !unread.is_empty() {
        out.notes.push(format!(
            "zanto didn't read {}: {}.",
            count(unread.len(), "line"),
            some_of(unread.iter().map(|(line, ..)| text_of(line)))
        ));
    }
    // On the first day of the period it is that of the whole statement.
    let day = start.and_then(|i| first_of.parse(claims[i].date.as_deref()?));
    let from = around.period.as_ref().and_then(|p| first_of.parse(&p.0));
    let is_first_day = day.is_some() && day == from;
    let is = |i: Option<usize>, role| i.is_some_and(|i| claims[i].role == role);
    let is_brought = is(start, Role::Brought) || is(start, Role::Carried);
    let is_carried = is(end, Role::Carried);
    // Such lines are those of the whole statement if they are of the first and the last day of the
    // period. Without a day they are too, unless the bank has other words for one of them, or
    // prints them on each page.
    // shortcut: then a page without a number can be missing, until a real file shows how to tell.
    let is_of = |i: Option<usize>, fits: &dyn Fn(&str, &(String, String)) -> bool| {
        let read = |d: &String| first_of.parse(d);
        let period = around.period.as_ref();
        let period = period.and_then(|(from, to)| Some((read(from)?, read(to)?)));
        let (Some(period), Some(date)) = (period, i.map(|i| &claims[i].date)) else {
            return false;
        };
        date.as_ref()
            .is_none_or(|d| read(d).is_some_and(|day| fits(&day, &period)))
    };
    let carried = claims.iter().filter(|c| c.role == Role::Carried).count();
    let is_whole = ends_proven
        && (!is_brought || is_of(start, &|day, (from, _)| day <= from.as_str()))
        && (!is_carried
            || is_brought && carried == 1 && is_of(end, &|day, (_, to)| day >= to.as_str()));
    if around.pages_missing || {
        table.is_pdf
            && !around.pages_complete
            && !is_whole
            && (is_brought && !is_first_day || is_carried)
    } {
        out.is_doubtful = true;
        out.notes.push(PAGES_MISSING.to_string());
    }
    if table.is_pdf && has_page_twice(&kept) {
        out.is_doubtful = true;
        out.notes.push(PAGE_TWICE.to_string());
    }
    // Amounts without a sign, and one answer for all of them is wrong.
    let is_plain = |r: &&Raw| r.row.direction.is_none() && r.value > 0;
    let is_one_wrong = found.status == "held" && choices.unsigned_is.is_some();
    // Without a start nothing shows the first one, which the others could be turned round with.
    if (is_one_wrong || !is_owed && out.opening.is_none())
        && !choices.trying
        && kept.iter().all(is_plain)
        && kept.iter().any(|r| r.row.balance.is_some())
    {
        return problem(
            "unclear_direction",
            "This file doesn't say which payments are money in and which are money out. Use the PDF of this statement, if you can.",
        );
    }
    // It says the start, without a word for it.
    if out.opening.is_none() && found.status == "verified" {
        let start = claims.iter().filter(|c| c.role != Role::Now);
        let mut start = start.filter_map(|c| Some(owned(c.value?, is_card)));
        // A card can print what is left.
        let is_it = |v: &i64| {
            let is_turned = is_card && found.opening == Some(-*v);
            found.opening == Some(*v) || is_turned
        };
        out.opening = start.find(is_it).and(found.opening);
    }
    let is_answered = choices.columns.contains_key(&Date) && !choices.is_remembered;
    if !choices.trying && (is_answered || found.status != "verified") {
        let money = |text: &str| r.money(text);
        let unclear = columns::unclear(&r.grid.columns, &out.unused_columns, &kept, &money);
        if is_answered {
            out.used.ignored = unclear;
        } else if out.asks.is_empty() && !unclear.iter().all(|i| choices.ignored.contains(i)) {
            out.asks.push("columns");
        }
    }
    if is_name_unsure {
        out.notes.push(INCOMPLETE_NAMES.to_string());
    }
    let without: Vec<String> = sorted
        .empty
        .iter()
        .chain(told.harmless)
        .map(|i| &r.grid.lines[*i])
        .filter(|(line, cells)| is_date(r.get(cells, Date)) && !is_printed_at(line))
        .map(|(_, cells)| match r.get(cells, Description) {
            "" => cut(r.get(cells, Date), 60),
            name => cut(name, 60),
        })
        .collect();
    if !without.is_empty() {
        let more = if without.len() > 3 { ", …" } else { "" };
        out.notes.push(format!(
            "{} without an amount left out: {}{more}.",
            count(without.len(), "line"),
            without[..without.len().min(3)].join(", ")
        ));
    }
    for (from, lines) in [
        ("date of the line above", &sorted.day_from_above),
        ("last day of the statement", &sorted.day_from_end),
    ] {
        let is_kept = |at: &&usize| kept.iter().any(|r| r.at == **at);
        let lines: Vec<&usize> = lines.iter().filter(is_kept).collect();
        if !lines.is_empty() {
            out.notes.push(format!(
                "{} without a date got the {from}: {}.",
                count(lines.len(), "payment"),
                some_of(lines.iter().map(|i| text_of(r.grid.lines[**i].0)))
            ));
        }
    }
    if around.cards > 1 {
        out.notes.push(
            "This file has payments of more than one card. They all go into this account."
                .to_string(),
        );
    }
    if out.asks.is_empty() {
        out.rows = rows;
    }
    Ok(out)
}

/// One page saved twice. A single payment can be there again.
fn has_page_twice(raws: &[&Raw]) -> bool {
    let mut pages: BTreeMap<u32, Vec<_>> = BTreeMap::new();
    for r in raws {
        let own = (&r.date, &r.row.description, r.value, r.row.balance);
        pages.entry(r.row.page).or_default().push(own);
    }
    let pages: Vec<_> = pages.into_values().filter(|p| p.len() > 1).collect();
    (1..pages.len()).any(|i| pages[..i].contains(&pages[i]))
}

/// Columns that hold something zanto doesn't use are named.
fn unused_columns(r: &Reader, raws: &[Raw], amounts: &[usize]) -> Vec<usize> {
    let status_is_clear = r.grid.lines.iter().all(|(_, cells)| {
        let status = r.get(cells, Status);
        status.is_empty()
            || [NOT_BOOKED, CANCELLED, TAKEN_BACK, BOOKED]
                .iter()
                .any(|l| l.starts(status))
    });
    let is_used = |i: &usize| {
        let mut fields = r.fields.iter();
        amounts.contains(i) || fields.any(|(f, c)| c == i && (*f != Status || status_is_clear))
    };
    (0..r.grid.columns.len())
        .filter(|i| !is_used(i))
        .filter(|i| raws.iter().any(|r| !cell(&r.row.cells, Some(i)).is_empty()))
        .collect()
}

fn refuse_cut_off(r: &Reader, sorted: &Sorted) -> Result<(), Problem> {
    let (table, grid) = (r.table, &r.grid);
    if table.is_pdf {
        return Ok(());
    }
    let cut = complete::cut_line(
        &grid.lines,
        &sorted.kinds,
        &sorted.raws,
        &r.fields,
        grid.header.as_ref().map_or(0, |h| h.cells.len()),
        table.typed_numbers,
    );
    let Some(i) = cut else { return Ok(()) };
    let line = r.where_is(grid.lines[i].0);
    problem(
        "cut_off",
        format!("This file is not complete: {line} stops in the middle. Download the file again."),
    )
}

/// Lines that can't be read, and hold nothing like an amount. They do no harm if the balances
/// before and after show that nothing is missing, and each is the only one between them.
fn harmless(r: &Reader, sorted: &Sorted, ends: (Option<i64>, Option<i64>)) -> Vec<usize> {
    let raws = &sorted.raws;
    let (first, last) = rows::days(raws);
    let is_turned = first > last;
    let (above, below) = match is_turned {
        true => (ends.1, ends.0),
        false => ends,
    };
    let has_balance = |r: &&Raw| r.row.balance.is_some() && !r.not_booked;
    let mut around: Vec<(Option<usize>, Option<usize>)> = Vec::new();
    let mut out = Vec::new();
    for (i, kind) in sorted.kinds.iter().enumerate() {
        let is_empty = || {
            let mut cells = r.grid.lines[i].1.iter().enumerate();
            cells.all(|(c, text)| r.fields.get(&Balance) == Some(&c) || numbers(r, text).is_empty())
        };
        if !matches!(kind, Kind::Unreadable(_)) || !is_empty() {
            continue;
        }
        let before = raws.iter().rfind(|r| r.at < i && has_balance(r));
        let before = before.map(|r| r.at);
        let after = raws
            .iter()
            .find(|r| r.at > i && has_balance(r))
            .map(|r| r.at);
        let is_known =
            (before.is_some() || above.is_some()) && (after.is_some() || below.is_some());
        if is_known && !around.contains(&(before, after)) {
            around.push((before, after));
            out.push(i);
        }
    }
    out
}

fn unclear_direction<T>(line: &str) -> Result<T, Problem> {
    problem(
        "unclear_direction",
        format!("This file doesn't say if the payment on {line} is money in or money out."),
    )
}

/// "Deposits" and "Withdrawals" above amounts that say nothing themselves. If that heading may
/// not be the last one, only balances can show that its direction is right: gives the first line.
fn directions_by_heading(r: &Reader, raws: &mut [Raw]) -> Result<Option<String>, Problem> {
    let is_money = |r: &Raw| matches!(r.section, Some(Section::Money(_)));
    let says_nothing = |r: &Raw| r.row.direction.is_none() && r.value > 0;
    let mut unsure = None;
    if !raws.iter().any(is_money) || !raws.iter().all(|r| r.not_booked || says_nothing(r)) {
        return Ok(None);
    }
    // Only interest has a heading: on a card the others are read as if it had none.
    let is_other = |r: &Raw| !is_money(r) && !r.not_booked && !r.is_total;
    let is_out = |r: &Raw| !matches!(r.section, Some(Section::Money("in")));
    if r.is_card && raws.iter().any(is_other) && raws.iter().all(is_out) {
        return Ok(None);
    }
    for raw in raws {
        let line = || r.where_is(r.grid.lines[raw.at].0);
        match raw.section {
            Some(Section::Money(direction)) => {
                if raw.is_section_unsure {
                    unsure = unsure.or_else(|| Some(line()));
                }
                raw.row.direction = Some(direction);
            }
            _ if raw.not_booked || raw.is_total => {}
            _ => return unclear_direction(&line()),
        }
    }
    Ok(unsure)
}

/// Asks if amounts without a sign are money in or out.
fn ask_direction(r: &Reader, kept: &[&Raw], out: &mut Statement) {
    let plain = kept
        .iter()
        .filter(|r| r.column == Amount && r.value > 0 && r.row.direction.is_none());
    // Without a start balance the oldest one is the only one that no balance can show.
    let oldest = match kept.first().zip(kept.last()) {
        Some((a, b)) if a.row.date > b.row.date => Some(b),
        ends => ends.map(|e| e.0),
    };
    let has_balance = kept.iter().any(|r| r.row.balance.is_some());
    let is_plain = |r: &&Raw| r.row.direction.is_none() && r.value > 0;
    let is_hidden = out.opening.is_none() && has_balance && kept.iter().all(is_plain);
    let asked = oldest.filter(|_| is_hidden);
    let asked = asked.or(plain.max_by_key(|r| (!r.is_total, r.value)));
    out.unsigned_row = asked.map(|r| r.row.clone());
    // Only a suggestion.
    let name = asked.map_or(String::new(), |r| r.row.description.to_lowercase());
    let says = |list: List| list.is_in(&name);
    out.used.unsigned_is = match (
        says(List("payment received|thank you")),
        says(List("purchase")),
    ) {
        (true, false) => Some("in".to_string()),
        (false, true) => Some("out".to_string()),
        _ => None,
    };
    for raw in kept
        .iter()
        .filter(|r| r.row.direction.is_none() && r.unclear_type)
    {
        let kind = r.get(&raw.row.cells, Mark).to_string();
        if out.kinds.iter().all(|k| !k.0.eq_ignore_ascii_case(&kind)) {
            out.kinds.push((kind, raw.row.clone()));
        }
    }
    // Once the directions are known, the balances can show which rows are sums.
    out.asks.retain(|a| *a != "totalRows");
    let has_kinds = !out.kinds.is_empty() && kept.iter().all(|r| r.value > 0);
    out.asks
        .push(if has_kinds { "kinds" } else { "unsignedIs" });
}

#[cfg(test)]
#[path = "statement_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "statement_random_tests.rs"]
mod random_tests;

#[cfg(test)]
#[path = "statement_line_tests.rs"]
mod line_tests;
