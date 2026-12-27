//! Reading a bank or card statement: find the table, decide how its dates and
//! amounts are written, and check the balances. No storage and no AI.
//!
//! Amounts are minor units. Balances are always "what the user owns", so a card's
//! printed balance (money owed) is negated while reading.

use super::money::{decimal_separator, decimals, parse_amount, parse_date};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use zanto_core::tools::docs::parse_table::{Cell, Line, Table};

mod balances;
mod columns;
mod complete;
mod names;
use balances::Role;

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
/// what the file does settle wins, except for `columns` and `unsigned_is`.
/// Layouts stored by the first version have names with a "_".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Choices {
    /// Column number of each field. With a date column it replaces the header, else it
    /// changes only the fields it names.
    pub(super) columns: BTreeMap<Field, usize>,
    #[serde(alias = "day_first", skip_serializing_if = "Option::is_none")]
    pub(super) day_first: Option<bool>,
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
    /// `card` or `bank`: what the statement is, if it isn't what the account is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) statement_is: Option<String>,
    /// The same payments are in another account, and belong to this one as well.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) also_here: Option<bool>,
    /// `Row::position` of the rows that came after the account's typed balance.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) after_balance: Option<Vec<usize>>,
    /// Only to see if the balances fit: nothing else is tried.
    #[serde(skip)]
    trying: bool,
    /// When the first reading began, also for those that only try something.
    #[serde(skip)]
    started: Option<Instant>,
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
    /// What the user said, else what is remembered. The year, the sums, another currency and the
    /// payments after the balance are about one file only.
    pub(super) fn or(self, known: Choices) -> Choices {
        Choices {
            columns: if self.columns.contains_key(&Date) {
                self.columns
            } else {
                known.columns.into_iter().chain(self.columns).collect()
            },
            day_first: self.day_first.or(known.day_first),
            decimal: self.decimal.or(known.decimal),
            unsigned_is: self.unsigned_is.or(known.unsigned_is),
            kinds: known.kinds.into_iter().chain(self.kinds).collect(),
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
    /// They were left out.
    pub(super) currencies_skipped: bool,
    /// Rows that may be sums and not payments.
    pub(super) total_rows: Vec<Row>,
    /// Rows that the file calls reversed or refunded.
    pub(super) taken_back: Vec<Row>,
    /// Kinds of payments that don't say if they are in or out, each with one of them.
    pub(super) kinds: Vec<(String, Row)>,
    /// A payment with a fee beside it, and that fee, for the question.
    pub(super) fee_row: Option<(Row, i64)>,
    /// What the words around the payments say it is, `card` or `bank`, if the account isn't.
    pub(super) looks_like: Option<&'static str>,
    /// A row whose amount doesn't say if it is in or out, for the question.
    pub(super) unsigned_row: Option<Row>,
    /// An amount that can be read in two ways, for the question.
    pub(super) unclear_amount: Option<String>,
    /// What the user should know about the reading, as sentences.
    pub(super) notes: Vec<String>,
    /// A start or end balance that isn't understood: the file can't be "checked".
    pub(super) unclear_balance: bool,
    /// Pending rows, left out.
    pub(super) pending: usize,
    /// The choices this reading used.
    pub(super) used: Choices,
    /// Oldest first.
    pub(super) rows: Vec<Row>,
    pub(super) period: Option<(String, String)>,
    pub(super) opening: Option<i64>,
    pub(super) closing: Option<i64>,
}

impl Statement {
    /// Whether the balances prove the rows.
    pub(super) fn check(&self) -> Check {
        let mut found = check_rows(self.opening, self.closing, &self.rows);
        if self.unclear_balance && found.status == "verified" {
            found.status = "unverified";
        }
        found
    }
}

// ---- balance check ----

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Check {
    /// `verified`, `unverified` or `held`.
    pub(super) status: &'static str,
    /// The first row that doesn't fit, or `None` for the closing balance.
    pub(super) row: Option<usize>,
    pub(super) expected: Option<i64>,
    pub(super) printed: Option<i64>,
    /// Given, or worked out from the first printed balance.
    pub(super) opening: Option<i64>,
    pub(super) opening_confirmed: bool,
    /// The balance after the last row.
    pub(super) end: Option<i64>,
}

/// `rows` holds each row's signed amount (`None`: direction unknown) and printed balance.
pub(super) fn check(
    opening: Option<i64>,
    closing: Option<i64>,
    rows: &[(Option<i64>, Option<i64>)],
) -> Check {
    let mut out = Check {
        status: "held",
        row: None,
        expected: None,
        printed: None,
        opening,
        opening_confirmed: opening.is_some(),
        end: None,
    };
    if let Some(i) = rows.iter().position(|(net, _)| net.is_none()) {
        out.row = Some(i);
        return out;
    }
    let net = |rows: &[(Option<i64>, Option<i64>)]| rows.iter().filter_map(|r| r.0).sum::<i64>();
    let first_printed = rows.iter().position(|(_, balance)| balance.is_some());
    // Only what stands between two balances is proven. Of a file that begins without one, the
    // first row can't be; the window says so. More than that is too much.
    let unproven = opening.is_none() && first_printed.is_some_and(|i| i > 0);
    // Without an opening balance, the first printed one can't be checked itself.
    let (start, first_checked) = match (opening, first_printed, closing) {
        (Some(o), _, _) => (o, 0),
        (None, Some(i), _) => (rows[i].1.unwrap_or(0) - net(&rows[..=i]), i + 1),
        (None, None, Some(c)) => (c - net(rows), rows.len() + 1),
        (None, None, None) => {
            out.status = "unverified";
            return out;
        }
    };
    out.opening = Some(start);

    let mut running = start;
    let mut checked = false;
    let mut last_checked = first_checked;
    for (i, (net, balance)) in rows.iter().enumerate() {
        running += net.unwrap_or(0);
        let Some(printed) = balance else { continue };
        if *printed != running {
            (out.row, out.expected, out.printed) = (Some(i), Some(running), Some(*printed));
            return out;
        }
        if i >= first_checked {
            checked = true;
            last_checked = i + 1;
        }
    }
    out.end = Some(running);
    if let Some(closing) = closing.filter(|_| last_checked <= rows.len()) {
        if closing != running {
            (out.expected, out.printed) = (Some(running), Some(closing));
            return out;
        }
        checked = true;
        last_checked = rows.len();
    }
    out.status = if checked && last_checked == rows.len() && !unproven {
        "verified"
    } else {
        "unverified"
    };
    out
}

// ---- header and columns ----

/// The field a header cell names, if every word in it belongs in a header.
fn header_field(cell: &str) -> Option<Field> {
    let lower = cell.to_lowercase();
    let compact: String = lower
        .chars()
        .map(|c| if c == '_' { '/' } else { c })
        .filter(|c| c.is_alphanumeric() || *c == '/')
        .collect();
    if [
        "dr/cr",
        "cr/dr",
        "d/c",
        "c/d",
        "debit/credit",
        "credit/debit",
        "type",
        "transactiontype",
        "transaction/type",
        "direction",
    ]
    .contains(&compact.trim_end_matches("indicator"))
    {
        return Some(Mark);
    }
    match compact.as_str() {
        "value" | "net" | "netamount" => return Some(Amount),
        "in" => return Some(Credit),
        "out" | "payments" => return Some(Debit),
        _ => {}
    }
    let phrases = lower
        .replace("paid out", "debit")
        .replace("money out", "debit")
        .replace("paid in", "credit")
        .replace("money in", "credit")
        .replace("counter party", "counterparty");
    let words: Vec<&str> = phrases
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let mut found: Option<Field> = None;
    let mut transaction = false;
    for word in words {
        let field = match word {
            "date" | "dt" => Date,
            "description" | "desc" | "details" | "detail" | "narration" | "narrative"
            | "particulars" | "merchant" | "payee" | "remarks" | "memo" | "name"
            | "counterparty" | "beneficiary" | "text" => Description,
            "reference" | "ref" | "cheque" | "chq" | "check" | "instrument" => Reference,
            "category" => Category,
            "debit" | "debits" | "withdrawal" | "withdrawals" | "dr" | "subtractions"
            | "withdrawn" | "debited" | "outgoing" => Debit,
            "credit" | "credits" | "deposit" | "deposits" | "cr" | "additions" | "receipts"
            | "credited" | "incoming" | "refund" | "refunds" => Credit,
            "balance" | "bal" => Balance,
            "amount" | "amt" => Amount,
            "fee" | "fees" | "charges" | "commission" => Fee,
            "currency" | "ccy" | "curr" => Currency,
            "status" | "state" => Status,
            "transaction" | "transactions" | "trans" | "tran" | "txn" => {
                transaction = true;
                continue;
            }
            "id" | "no" | "number" if transaction => Reference,
            "started" | "completed" => continue,
            "paid" if found == Some(Date) => continue,
            "time" if found == Some(Date) => continue,
            "value" | "posting" | "posted" | "post" | "booking" | "effective" | "closing"
            | "running" | "available" | "in" | "of" | "or" | "the" | "no" | "number" | "id"
            | "and" | "payment" | "type" | "rs" | "billing" | "billed" | "ending" | "daily" => {
                continue
            }
            "new" | "account" if lower.contains("bal") => continue,
            // The same again in Arabic or Hindi.
            w if w.chars().all(|c| !c.is_ascii()) => continue,
            // A currency code, like "Debit (AED)".
            w if w.len() == 3 && cell.contains(&w.to_uppercase()) => continue,
            _ => return None,
        };
        found = match (found, field) {
            (None, f) => Some(f),
            (Some(a), b) if a == b => found,
            // "Withdrawal (Dr) / Deposit (Cr)"
            (Some(Debit), Credit) | (Some(Credit), Debit) if lower.contains('/') => Some(Mark),
            (Some(Mark), Debit | Credit) => Some(Mark),
            // "Withdrawals/Subtractions" is one thing.
            (Some(a @ (Debit | Credit | Fee)), Amount) => Some(a),
            (Some(Amount), b @ (Debit | Credit | Fee)) => Some(b),
            // "Amount in local currency"
            (Some(Amount), Currency) | (Some(Currency), Amount) => Some(Amount),
            _ => return None,
        };
    }
    found.or(transaction.then_some(Description))
}

/// The fields of a header line: a date and at least two others.
fn header_fields(line: &Line) -> Option<BTreeMap<Field, usize>> {
    let mut fields = BTreeMap::new();
    for (i, cell) in line.cells.iter().enumerate() {
        if let Some(field) = header_field(&cell.text) {
            // "Transaction date" is better than "Value date", whichever comes first.
            let worse: &[&str] = match field {
                Date => &["value", "started"],
                Description => &["detail"],
                Balance => &["available"],
                Amount => &["value"],
                Mark => &["type"],
                _ => &[],
            };
            let is_worse = |text: &str| worse.iter().any(|w| text.to_lowercase().contains(w));
            let replaces = fields
                .get(&field)
                .is_some_and(|j: &usize| is_worse(&line.cells[*j].text) && !is_worse(&cell.text));
            if replaces {
                fields.insert(field, i);
            } else {
                fields.entry(field).or_insert(i);
            }
        }
    }
    // Beside another amount, "Value" is the day it counts from.
    let is_value = |i: &usize| line.cells[*i].text.trim().eq_ignore_ascii_case("value");
    if (fields.contains_key(&Debit) || fields.contains_key(&Credit))
        && fields.get(&Amount).is_some_and(is_value)
    {
        fields.remove(&Amount);
    }
    // Only beside "Receipts" are "Payments" money out.
    let is_payments = |i: &usize| line.cells[*i].text.trim().eq_ignore_ascii_case("payments");
    if !fields.contains_key(&Credit) && fields.get(&Debit).is_some_and(is_payments) {
        fields.remove(&Debit);
    }
    // "Withdrawal (Dr) / Deposit (Cr)" is the only column with amounts.
    if ![Debit, Credit, Amount]
        .iter()
        .any(|f| fields.contains_key(f))
    {
        let is_both = |i: &usize| {
            let text = line.cells[*i].text.to_lowercase();
            text.contains("withdrawal") && text.contains("deposit")
        };
        if let Some(i) = fields.get(&Mark).copied().filter(is_both) {
            fields.remove(&Mark);
            fields.insert(Amount, i);
        }
    }
    (fields.len() >= 3 && fields.contains_key(&Date)).then_some(fields)
}

fn is_date(s: &str) -> bool {
    date_with_year(s, true)
        .or_else(|| date_with_year(s, false))
        .is_some()
}

/// A date, or one without a year read as if in 2024 (a leap year, so 29 Feb exists).
fn date_with_year(s: &str, day_first: bool) -> Option<(String, bool)> {
    // "Mon 14 Dec 2026"
    let is_weekday = |word: &str| {
        let word = word.to_lowercase();
        ["mon", "tue", "wed", "thu", "fri", "sat", "sun"].contains(&word.get(..3).unwrap_or(""))
            && (word.len() <= 5 || word.ends_with("day"))
    };
    let s = s
        .split_once([' ', ','])
        .filter(|(word, _)| is_weekday(word))
        .map_or(s, |(_, rest)| rest.trim());
    if let Some(date) = parse_date(s, day_first) {
        return Some((date, true));
    }
    // 20261231
    if s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit()) {
        let date = format!("{}-{}-{}", &s[..4], &s[4..6], &s[6..]);
        return parse_date(&date, true).map(|date| (date, true));
    }
    let has_two_parts = s.chars().filter(|c| c.is_ascii_digit()).count() <= 4;
    parse_date(&format!("{s} 2024"), day_first)
        .filter(|_| has_two_parts)
        .map(|date| (date, false))
}

fn is_amount(s: &str) -> bool {
    parse_amount(s, 3, '.').is_ok() || parse_amount(s, 3, ',').is_ok()
}

/// "-" and blank mean nothing was printed.
fn printed(s: &str) -> &str {
    let s = s.trim();
    if s.chars().any(char::is_alphanumeric) {
        s
    } else {
        ""
    }
}

/// Where each column is on the page: left and right edge.
type Spans = Vec<(f64, f64)>;

fn spans(header: &Line) -> Spans {
    header.cells.iter().map(|c| (c.x0, c.x1)).collect()
}

/// Columns of a table without a header, from the gaps that all its rows share.
fn guess_spans(table: &Table) -> Spans {
    let rows = table
        .lines
        .iter()
        .filter(|l| l.cells.len() >= 3 && l.cells.iter().any(|c| is_date(&c.text)));
    let mut cells: Spans = rows
        .flat_map(|l| l.cells.iter().map(|c| (c.x0, c.x1)))
        .collect();
    cells.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Spans = Vec::new();
    for (x0, x1) in cells {
        match out.last_mut() {
            Some(last) if x0 <= last.1 => last.1 = last.1.max(x1),
            _ => out.push((x0, x1)),
        }
    }
    out
}

#[derive(Clone, Copy)]
enum Edge {
    Right,
    Left,
    Middle,
}

fn edge((x0, x1): (f64, f64), edge: Edge) -> f64 {
    match edge {
        Edge::Right => x1,
        Edge::Left => x0,
        Edge::Middle => (x0 + x1) / 2.0,
    }
}

fn money_distance(
    cell: &Cell,
    spans: &Spans,
    fields: &BTreeMap<Field, usize>,
    by: Edge,
) -> Option<(f64, usize)> {
    MONEY
        .iter()
        .filter_map(|f| fields.get(f))
        .filter_map(|&i| {
            Some((
                (edge((cell.x0, cell.x1), by) - edge(*spans.get(i)?, by)).abs(),
                i,
            ))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

/// How a table's cells line up with its header.
#[derive(Clone, Copy)]
struct Align {
    /// The side on which amounts do.
    by: Edge,
    /// Text starts where its header starts. If not, the header is centred.
    text_left: bool,
}

impl Align {
    fn of(lines: &[&Line], spans: &Spans, fields: &BTreeMap<Field, usize>) -> Self {
        let cells = || {
            lines
                .iter()
                .flat_map(|l| l.cells.iter().map(|c| (c, l.size)))
        };
        let cost = |by: Edge| -> f64 {
            let amounts = cells().filter(|(c, _)| is_amount(&c.text));
            let distances = amounts.filter_map(|(c, _)| money_distance(c, spans, fields, by));
            distances.map(|(d, _)| d.min(50.0)).sum()
        };
        let by = [Edge::Right, Edge::Left, Edge::Middle]
            .into_iter()
            .map(|by| (cost(by), by))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(Edge::Right, |(_, by)| by);
        let mut starts: Vec<f64> = cells()
            .filter(|(c, _)| !is_amount(&c.text))
            .map(|(c, size)| {
                let distances = spans.iter().map(|s| (s.0 - c.x0).abs());
                distances.fold(f64::MAX, f64::min) / size
            })
            .collect();
        starts.sort_by(f64::total_cmp);
        let middle = starts.get(starts.len() / 2);
        Align {
            by,
            text_left: middle.is_none_or(|middle| *middle < 1.0),
        }
    }
}

/// Put a PDF line's cells into columns. Amounts go to the money column whose header
/// they line up with; anything else to the column it is printed under.
fn place(
    line: &Line,
    spans: &Spans,
    fields: &BTreeMap<Field, usize>,
    has_header: bool,
    align: &Align,
) -> Vec<String> {
    let mut out = vec![String::new(); spans.len()];
    let mut put = |i: usize, text: &str| {
        let cell: &mut String = &mut out[i];
        if !cell.is_empty() {
            cell.push(' ');
        }
        cell.push_str(text);
    };
    let mut last_amount = None;
    for cell in &line.cells {
        if !has_header {
            let overlap = |s: &(f64, f64)| cell.x1.min(s.1) - cell.x0.max(s.0);
            if let Some(i) =
                (0..spans.len()).max_by(|a, b| overlap(&spans[*a]).total_cmp(&overlap(&spans[*b])))
            {
                put(i, &cell.text);
            }
            continue;
        }
        // "CR" printed apart from its amount. Without an amount on this line it makes the
        // line unreadable, so it is never lost.
        // Where text starts it is a kind of payment, "CR" next to "DD" and "SO".
        // Behind an amount that stands right of the column for marks, it is about that amount.
        let is_behind = fields.get(&Mark).is_none_or(|i| last_amount > Some(*i));
        if ["CR", "DR"].contains(&cell.text.to_uppercase().as_str()) && is_behind {
            let is_text = (0..spans.len()).any(|i| {
                (spans[i].0 - cell.x0).abs() < 0.5 * line.size
                    && !MONEY.iter().any(|f| fields.get(f) == Some(&i))
            });
            let nearest = || {
                let near = money_distance(cell, spans, fields, align.by).filter(|_| !is_text);
                near.map(|(_, i)| i)
            };
            if let Some(i) = last_amount.or_else(nearest) {
                put(i, &cell.text);
                continue;
            }
        }
        // Any other column reaches to the next one: up to its header, or half way to a
        // centred one.
        let under = (0..spans.len())
            .filter(|i| !MONEY.iter().any(|f| fields.get(f) == Some(i)))
            .map(|i| {
                let half = |i: usize| (spans[i].1 + spans[i + 1].0) / 2.0;
                let (left, right) = match (align.text_left, i + 1 < spans.len()) {
                    (true, true) => (spans[i].0, spans[i + 1].0.max(spans[i].1)),
                    (true, false) => (spans[i].0, f64::MAX),
                    (false, more) => (
                        if i > 0 { half(i - 1) } else { 0.0 },
                        if more { half(i) } else { f64::MAX },
                    ),
                };
                (
                    (left - cell.x1).max(cell.x0 - right).max(0.0) + 0.01 * (cell.x0 - left).abs(),
                    i,
                )
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        // The currency can stand below its amount.
        let is_currency = CURRENCIES.contains(&cell.text.trim());
        let money = money_distance(cell, spans, fields, align.by)
            .filter(|_| is_amount(&cell.text) || is_currency);
        let is_below = |i: usize| cell.x0 < spans[i].1 && spans[i].0 < cell.x1;
        let column = match (money, under) {
            (Some((m, i)), Some((u, text)))
                if m <= u + 0.5 * line.size || (is_below(i) && !is_below(text)) =>
            {
                last_amount = Some(i);
                i
            }
            (Some((_, i)), None) => i,
            (_, Some((_, i))) => i,
            (None, None) => continue,
        };
        // A narrow gap can glue the date to the description.
        if let (Some(&date), Some(&description)) = (fields.get(&Date), fields.get(&Description)) {
            if column == date && !is_date(&cell.text) {
                let words: Vec<&str> = cell.text.split(' ').collect();
                let split = (1..words.len().min(4))
                    .rev()
                    .find(|n| is_date(&words[..*n].join(" ")));
                if let Some(n) = split {
                    put(date, &words[..n].join(" "));
                    put(description, &words[n..].join(" "));
                    continue;
                }
            }
        }
        // "SAMPLE MART62.578": a long name that runs into its amount.
        let glued = cell.text.rfind(char::is_alphabetic).and_then(|at| {
            let at = at + cell.text[at..].chars().next()?.len_utf8();
            let (name, amount) = cell.text.split_at(at);
            let (d, i) = money_distance(cell, spans, fields, align.by)?;
            let is_next = fields.get(&Description) == Some(&column) && d < 0.8 * line.size;
            (is_next && amount.contains(['.', ',']) && is_amount(amount))
                .then_some((name, amount, i))
        });
        if let Some((name, amount, i)) = glued {
            put(column, name);
            put(i, amount);
            continue;
        }
        put(column, &cell.text);
    }
    out
}

// ---- lines to rows ----

/// The table's lines, each with its cells in the columns of the first header.
struct Grid<'a> {
    columns: Vec<String>,
    fields: BTreeMap<Field, usize>,
    fingerprint: String,
    lines: Vec<(&'a Line, Vec<String>)>,
    /// Index in `Table::lines` of each of `lines`.
    at: Vec<usize>,
    /// Which of `Table::lines` belong to a header.
    is_header: Vec<bool>,
    header: Option<Line>,
    /// Of each of `lines`: it stands above the header of its page.
    above_header: Vec<bool>,
    /// Of each of `lines`: it belongs to another table, whose columns zanto doesn't know.
    is_other: Vec<bool>,
}

/// Most lines a header is printed over ("Transaction" above "Date").
const HEADER_LINES: usize = 3;
/// A longer cell is no header. Trying to split a long one takes long.
const MAX_HEADER: usize = 100;

/// Header lines below each other as one, joining the cells that share a column.
fn stacked(lines: &[Line]) -> Option<Line> {
    let close = |w: &[Line]| w[0].page == w[1].page && w[1].y - w[0].y <= 1.5 * w[1].size;
    if !lines.windows(2).all(close) {
        return None;
    }
    let split =
        |l: &Line| -> Vec<Cell> { l.cells.iter().cloned().flat_map(split_header).collect() };
    let mut out = lines.first()?.clone();
    out.cells = split(&out);
    for cell in lines[1..].iter().flat_map(split) {
        match out
            .cells
            .iter_mut()
            .find(|c| c.x0 < cell.x1 && cell.x0 < c.x1)
        {
            Some(above) => {
                above.text = format!("{} {}", above.text, cell.text);
                (above.x0, above.x1) = (above.x0.min(cell.x0), above.x1.max(cell.x1));
            }
            None => out.cells.push(cell.clone()),
        }
    }
    out.cells.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    Some(out)
}

/// "Value Dt Withdrawal Amt." is two headers printed close to each other.
fn split_header(cell: Cell) -> Vec<Cell> {
    if header_field(&cell.text).is_some() || cell.text.len() > MAX_HEADER {
        return vec![cell];
    }
    let spaces = cell.text.match_indices(' ').map(|(i, _)| i);
    let parts = spaces
        .map(|i| (&cell.text[..i], &cell.text[i + 1..]))
        .find(|(a, b)| header_field(a).is_some() && header_field(b).is_some());
    let Some((a, b)) = parts else {
        return vec![cell];
    };
    let letter = (cell.x1 - cell.x0) / cell.text.chars().count().max(1) as f64;
    let part = |text: &str, x0: f64| Cell {
        text: text.to_string(),
        x0,
        x1: x0 + letter * text.chars().count() as f64,
    };
    vec![
        part(a, cell.x0),
        part(b, cell.x1 - letter * b.chars().count() as f64),
    ]
}

/// The `n` lines from `i` on as one header. The cells of a CSV or Excel file are never split.
fn header_line(table: &Table, i: usize, n: usize) -> Option<Line> {
    let lines = table.lines.get(i..i + n)?;
    match table.is_pdf {
        true => stacked(lines),
        false => lines.first().cloned(),
    }
}

/// The header starting at line `i`, and how many lines it takes.
fn header_at(table: &Table, i: usize) -> Option<(usize, Line, BTreeMap<Field, usize>)> {
    let most = if table.is_pdf { HEADER_LINES } else { 1 };
    (1..=most)
        .filter_map(|n| {
            let line = header_line(table, i, n)?;
            let fields = header_fields(&line)?;
            let known = line
                .cells
                .iter()
                .filter(|c| header_field(&c.text).is_some())
                .count() as i64;
            Some((2 * known - line.cells.len() as i64, n, line, fields))
        })
        .max_by_key(|(score, n, _, _)| (*score, *n))
        .map(|(_, n, line, fields)| (n, line, fields))
}

fn same_header(a: &Line, b: &Line) -> bool {
    a.cells.len() == b.cells.len()
        && a.cells
            .iter()
            .zip(&b.cells)
            .all(|(a, b)| a.text.eq_ignore_ascii_case(&b.text))
}

/// The columns below one header, and which column of the first header each of them is.
struct Part {
    from: usize,
    spans: Spans,
    fields: BTreeMap<Field, usize>,
    /// `None`: the same columns.
    to: Option<Vec<Option<usize>>>,
    /// Its columns aren't those of the first header.
    is_other: bool,
    /// The column for the number of a check, which is its only name.
    check: Option<usize>,
}

/// For each column of a second header, the column of the first one with the same use. `None`: it
/// is a table of another kind.
fn same_uses(line: &Line, first: &BTreeMap<Field, usize>) -> Option<Vec<Option<usize>>> {
    let fields = header_fields(line)?;
    let use_of = |i: usize| fields.iter().find(|(_, c)| **c == i).map(|(f, _)| *f);
    let columns: Vec<Option<usize>> = (0..line.cells.len())
        .map(|i| match use_of(i)? {
            // "Check #" is all that such a table says about a payment.
            Reference if !first.contains_key(&Reference) => first.get(&Description).copied(),
            field => first.get(&field).copied(),
        })
        .collect();
    columns.iter().all(Option::is_some).then_some(columns)
}

/// A line of words above the columns: the header of a table that zanto doesn't know.
fn is_unknown_header(line: &Line, money: &[(f64, f64)]) -> bool {
    let has_digit = |c: &Cell| c.text.contains(|c: char| c.is_ascii_digit());
    let is_word = |c: &&Cell| {
        c.text.contains(char::is_alphabetic)
            && only_mark(&c.text).is_none()
            && !CURRENCIES.contains(&c.text.trim())
    };
    let is_over = |c: &Cell| money.iter().any(|m| c.x0 <= m.1 && m.0 <= c.x1);
    !line.cells.iter().any(has_digit)
        && line.cells.iter().filter(is_word).count() > 1
        && line.cells.iter().filter(is_word).any(is_over)
}

/// Where the amounts really stand, if the header doesn't show it: "Debit" on the left of its
/// column and the amounts on the right. `Err`: nobody can tell which column an amount is in.
fn settle_spans(
    spans: &mut Spans,
    fields: &BTreeMap<Field, usize>,
    lines: &[&Line],
) -> Result<(), ()> {
    let mut money: Vec<usize> = MONEY
        .iter()
        .filter_map(|f| fields.get(f).copied())
        .collect();
    money.sort_unstable();
    money.dedup();
    let Some(first) = money.first().map(|i| spans[*i].0) else {
        return Ok(());
    };
    let amounts = lines
        .iter()
        .flat_map(|l| l.cells.iter().map(move |c| (c, l.size)));
    let mut amounts: Vec<(f64, f64, f64)> = amounts
        .filter(|(c, _)| c.x1 >= first && c.text.contains(['.', ',']) && is_amount(&c.text))
        .map(|(c, size)| (c.x1, c.x0, size))
        .collect();
    amounts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let is_below = |a: &(f64, f64, f64)| {
        money
            .iter()
            .any(|i| a.1 <= spans[*i].1 && spans[*i].0 <= a.0)
    };
    let outside = amounts.iter().filter(|a| !is_below(a)).count();
    if 2 * outside <= amounts.len() {
        return Ok(());
    }
    let mut groups: Spans = Vec::new();
    for (x1, x0, size) in amounts {
        match groups.last_mut() {
            Some(last) if x1 - last.1 <= size => *last = (last.0.min(x0), x1),
            _ => groups.push((x0, x1)),
        }
    }
    if groups.len() != money.len() {
        return Err(());
    }
    money
        .iter()
        .zip(groups)
        .for_each(|(i, group)| spans[*i] = group);
    Ok(())
}

fn grid<'a>(
    table: &'a Table,
    chosen: &BTreeMap<Field, usize>,
    started: Option<Instant>,
) -> Result<Grid<'a>, Problem> {
    let kind = if table.is_pdf { "pdf" } else { "table" };
    let header = (0..table.lines.len()).find_map(|i| {
        let (n, line, fields) = header_at(table, i)?;
        // Skip a summary box that only looks like a header.
        let followed = table.lines[i + n..].iter().take(20).any(|l| {
            l.cells
                .iter()
                .any(|c| is_date(&c.text) || c.text.split(' ').next().is_some_and(is_date))
        });
        // "Currency: INR" above the header is no part of it.
        let is_better =
            |next: &(usize, Line, BTreeMap<Field, usize>)| n > 1 && next.2.len() > fields.len();
        if header_at(table, i + 1).is_some_and(|next| is_better(&next)) {
            return None;
        }
        followed.then_some((i, n, line, fields))
    });

    let (start, columns, found, fingerprint, first_spans) = match &header {
        Some((i, n, line, fields)) => {
            let columns: Vec<String> = line.cells.iter().map(|c| c.text.clone()).collect();
            let fingerprint = format!("{kind}|{}", columns.join("|").to_lowercase());
            (i + n, columns, fields.clone(), fingerprint, spans(line))
        }
        None => {
            let spans = if table.is_pdf {
                guess_spans(table)
            } else {
                let width = table.lines.iter().map(|l| l.cells.len()).max().unwrap_or(0);
                (0..width).map(|i| (i as f64, i as f64)).collect()
            };
            if spans.len() < 2 {
                return no_table();
            }
            let columns = (1..=spans.len()).map(|n| format!("Column {n}")).collect();
            (
                0,
                columns,
                BTreeMap::new(),
                format!("{kind}|#{}", spans.len()),
                spans,
            )
        }
    };
    let mut fields = found.clone();
    if chosen.contains_key(&Date) {
        fields.retain(|field, _| !is_choice(field));
    }
    // A column has one use.
    fields.retain(|_, column| !chosen.values().any(|c| c == column));
    fields.extend(chosen);
    if fields.values().any(|i| *i >= columns.len()) {
        return problem(
            "bad_choice",
            "This file doesn't have one of the columns you chose.",
        );
    }

    // Every later header: the first one again, or that of another table.
    let mut is_header = vec![false; table.lines.len()];
    let mut parts = vec![Part {
        from: start,
        spans: first_spans.clone(),
        fields: fields.clone(),
        to: None,
        is_other: false,
        check: None,
    }];
    let mut above = vec![false; table.lines.len()];
    if let Some((at, n, first, _)) = &header {
        is_header[*at..at + n].fill(true);
        let mut page = table.lines[*at].page;
        let mut i = start;
        while i < table.lines.len() {
            in_time(started)?;
            let here = |spans: &Spans| -> Spans {
                MONEY
                    .iter()
                    .filter_map(|f| fields.get(f))
                    .filter_map(|c| spans.get(*c).copied())
                    .collect()
            };
            let again = header_line(table, i, *n).filter(|line| same_header(line, first));
            let other = || header_at(table, i).map(|(n, line, _)| (n, line));
            let found = match again {
                Some(line) => Some((*n, line)),
                None => other(),
            };
            let is_new_sheet = !table.is_pdf && table.lines[i].page != page;
            let Some((height, line)) = found else {
                let money = match table.is_pdf {
                    true => here(&parts[parts.len() - 1].spans),
                    false => here(&first_spans),
                };
                let is_unknown = is_unknown_header(&table.lines[i], &money);
                if is_new_sheet {
                    page = table.lines[i].page;
                }
                // It holds no number, so nothing gets lost with it.
                let mut cells = table.lines[i].cells.iter();
                is_header[i] = is_unknown && cells.any(|c| header_field(&c.text) == Some(Date));
                if is_unknown || is_new_sheet {
                    let last = &parts[parts.len() - 1];
                    parts.push(Part {
                        from: if is_new_sheet { i } else { i + 1 },
                        spans: last.spans.clone(),
                        fields: last.fields.clone(),
                        to: None,
                        is_other: true,
                        check: None,
                    });
                }
                i += 1;
                continue;
            };
            is_header[i..i + height].fill(true);
            let is_same = same_header(&line, first);
            let to = if is_same {
                None
            } else {
                same_uses(&line, &fields)
            };
            let moved = |(a, b): (&(f64, f64), &Cell)| (a.0 - b.x0).abs() > 0.5 * line.size;
            // Sections of one account can be shifted. With balances it can be another account.
            let is_moved = is_same && first_spans.iter().zip(&line.cells).any(moved);
            let is_moved = is_moved && fields.contains_key(&Balance);
            parts.push(Part {
                from: i + height,
                spans: spans(&line),
                fields: match &to {
                    Some(_) => header_fields(&line).unwrap_or_default(),
                    None => fields.clone(),
                },
                is_other: is_moved || !is_same && to.is_none(),
                check: line.cells.iter().position(|c| {
                    let text = c.text.to_lowercase();
                    !is_same && (text.starts_with("check") || text.starts_with("cheque"))
                }),
                to,
            });
            // Whatever a later page prints above its own header. Payments can go on there.
            if line.page != page {
                page = line.page;
                (0..i)
                    .rev()
                    .take_while(|j| table.lines[*j].page == page)
                    .for_each(|j| above[j] = true);
            }
            i += height;
        }
    }

    let body = |p: usize| {
        let until = parts.get(p + 1).map_or(table.lines.len(), |next| next.from);
        let is_header = &is_header;
        (parts[p].from..until).filter(move |i| !is_header[*i])
    };
    // The header of every page is at the same place: all its pages show what stands below it.
    let own: Vec<&Line> = (0..parts.len())
        .filter(|p| parts[*p].to.is_none() && !parts[*p].is_other)
        .flat_map(body)
        .filter(|i| !above[*i])
        .map(|i| &table.lines[i])
        .collect();
    let mut own_spans = first_spans.clone();
    if table.is_pdf && header.is_some() && settle_spans(&mut own_spans, &fields, &own).is_err() {
        return problem("unknown_layout", cant_read(table));
    }
    let own_align = Align::of(&own, &own_spans, &fields);

    let mut lines = Vec::new();
    let mut at = Vec::new();
    let mut is_other = Vec::new();
    for (p, part) in parts.iter().enumerate() {
        // A table that has other columns in fact is read by those of the first header, so that
        // its payments are seen. They are doubtful.
        let is_own = part.to.is_none() && (!part.is_other || part.spans.len() != columns.len());
        let mut spans = if is_own {
            own_spans.clone()
        } else {
            part.spans.clone()
        };
        let below: Vec<&Line> = body(p).map(|i| &table.lines[i]).collect();
        if table.is_pdf && !is_own {
            // If nobody can tell, these lines stay unread, and the user hears about them.
            let _ = settle_spans(&mut spans, &part.fields, &below);
        }
        let align = match is_own {
            true => own_align,
            false => Align::of(&below, &spans, &part.fields),
        };
        for i in body(p) {
            let line = &table.lines[i];
            let mut cells = match table.is_pdf {
                true => place(line, &spans, &part.fields, header.is_some(), &align),
                false => line.cells.iter().map(|c| c.text.clone()).collect(),
            };
            if let Some(number) = part.check.and_then(|c| cells.get_mut(c)) {
                if number.starts_with(|c: char| c.is_ascii_digit()) {
                    number.insert_str(0, "CHECK ");
                }
            }
            if let Some(to) = &part.to {
                let mut own = vec![String::new(); columns.len()];
                let names = to.iter().zip(cells.iter().zip(&parts[p].spans));
                for (column, (text, _)) in names {
                    let Some(cell) = column.and_then(|c| own.get_mut(c)) else {
                        continue;
                    };
                    if cell.is_empty() {
                        *cell = text.clone();
                    }
                }
                cells = own;
            }
            lines.push((line, cells));
            at.push(i);
            is_other.push(part.is_other);
        }
    }
    Ok(Grid {
        columns,
        fields,
        fingerprint,
        lines,
        above_header: at.iter().map(|i| above[*i]).collect(),
        at,
        is_header,
        header: header.map(|h| h.2),
        is_other,
    })
}

/// A date printed over two lines: "10" and "Feb", "01-08-" and "2025", "28 Jun" and "2026". Or
/// with the time below it, which isn't needed.
fn join_dates(lines: &mut [(&Line, Vec<String>)], fields: &BTreeMap<Field, usize>) {
    let Some(&date) = fields.get(&Date) else {
        return;
    };
    let is_time = |s: &str| {
        s.contains(':') && s.chars().all(|c| c.is_ascii_digit() || c == ':') && s.len() <= 8
    };
    let has_amount = |cells: &[String]| MONEY.iter().any(|f| is_amount(cell(cells, fields.get(f))));
    let is_full = |s: &str| {
        [true, false]
            .iter()
            .any(|d| date_with_year(s, *d).is_some_and(|d| d.1))
    };
    // The amount can stand between them.
    for (i, gap) in (1..lines.len()).flat_map(|i| [(i, 1), (i, 2)]) {
        if gap > i {
            continue;
        }
        let (above, below) = lines.split_at_mut(i);
        let (first, next) = (&mut above[i - gap], &mut below[0]);
        if first.0.page != next.0.page || has_amount(&next.1) {
            continue;
        }
        for c in 0..first.1.len().min(next.1.len()) {
            let (a, b) = (first.1[c].trim(), next.1[c].trim());
            // "28 Jun" in the column for the other date.
            if a.is_empty() || b.is_empty() || c != date && !(is_date(a) && b.len() == 4) {
                continue;
            }
            if is_full(a) {
                if is_time(b) {
                    next.1[c].clear();
                }
                continue;
            }
            let joined = [format!("{a} {b}"), format!("{a}{b}")];
            let better = |s: &&String| if is_date(a) { is_full(s) } else { is_date(s) };
            if let Some(joined) = joined.iter().find(better).filter(|_| !is_date(b)) {
                first.1[c] = joined.clone();
                next.1[c].clear();
            }
        }
    }
}

enum Kind {
    /// Date text (none: same as the row above).
    Transaction(Option<String>),
    /// More of a neighbouring row's description.
    Text,
    /// Looks like a transaction but can't be read.
    Unreadable(String),
    Other,
}

/// The text starts with one of `starts`, as whole words.
fn starts_with_any(s: &str, starts: &[&str]) -> bool {
    let s = s.trim().to_lowercase();
    starts.iter().any(|p| {
        s.strip_prefix(p)
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric()))
    })
}

const TOTALS: &[&str] = &[
    "total",
    "totals",
    "sub total",
    "subtotal",
    "grand total",
    "transaction total",
];
/// With other words behind "Total" it can be the name of a shop.
const SUMMED: &[&str] = &[
    "total",
    "totals",
    "sub",
    "subtotal",
    "grand",
    "transaction",
    "transactions",
    "amount",
    "deposits",
    "withdrawals",
    "debits",
    "credits",
    "debit",
    "credit",
    "payments",
    "purchases",
    "charges",
    "fees",
    "fee",
    "interest",
    "checks",
    "cheques",
    "additions",
    "subtractions",
    "paid",
    "in",
    "out",
    "received",
    "money",
    "spent",
    "electronic",
    "atm",
    "card",
    "service",
    "adjustments",
    "advances",
    "cash",
    "balance",
    "due",
    "period",
    "month",
    "page",
    "day",
    "daily",
    "year",
    "date",
    "statement",
    "account",
    "number",
    "no",
    "and",
    "other",
    "of",
    "for",
    "this",
    "the",
    "to",
    "new",
    "current",
    "charged",
    "net",
    "turnover",
    "refunds",
];

/// Only the words of a sum: "Total deposits and other additions", "Total 45.00 USD".
fn is_sum_only(text: &str) -> bool {
    let is_month = |w: &str| is_date(&format!("1 {w} 2024"));
    text.split(|c: char| !c.is_alphabetic()).all(|w| {
        w.is_empty()
            || SUMMED.contains(&w.to_lowercase().as_str())
            || CURRENCIES.contains(&w.to_uppercase().as_str())
            || is_month(w)
    })
}
/// Never a payment, even without a date where dates are printed only once a day.
const SUMS: &[&str] = &[
    "page total",
    "daily total",
    "weekly total",
    "monthly total",
    "account total",
    "running total",
    "balance as of",
    "balance as at",
    "balance as on",
    "balance at",
    "balance on",
    "ledger balance",
    "available balance",
    "current balance",
    "cleared balance",
    "book balance",
    "account balance",
    "statement balance",
    "outstanding balance",
    "minimum balance",
    "average balance",
];
/// Words for a line that has only a balance. Any other text may be a payment whose amount
/// can't be seen.
const BALANCE_WORDS: &[&str] = &[
    "balance",
    "bal",
    "b/f",
    "bf",
    "b/d",
    "c/f",
    "c/d",
    "opening",
    "closing",
    "forward",
    "carried",
    "saldo",
    "solde",
    "kontostand",
    "الرصيد",
    "رصيد",
];

fn says_balance(text: &str) -> bool {
    text.is_empty()
        || text
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric() && c != '/')
            .any(|w| BALANCE_WORDS.contains(&w))
}

/// A money cell's value, `None` if nothing is printed.
fn money(cell: &str, decimals: u32, separator: char) -> Result<Option<i64>, String> {
    match printed(cell) {
        "" => Ok(None),
        text => parse_amount(text, decimals, separator)
            .map(Some)
            .map_err(|e| match text.len() {
                0..=40 => e,
                _ => format!("\"{}\" is not a readable amount", cut(text, 40)),
            }),
    }
}

/// What the user owns, from a balance as printed. A card prints money owed; CR then
/// means the bank owes the user.
fn owned((value, mark): Printed, is_card: bool) -> i64 {
    match mark {
        Some("in") if is_card => value.abs(),
        Some("out") => -value.abs(),
        _ if is_card => -value,
        _ => value,
    }
}

/// `in` or `out` if the text says CR or DR, or OD for overdrawn. "C$" is a currency.
fn mark(text: &str) -> Option<&'static str> {
    text.replace("C$", "$")
        .split(|c: char| !c.is_alphabetic())
        .find_map(|w| match w.to_uppercase().as_str() {
            "CR" | "C" | "CREDIT" | "DEPOSIT" => Some("in"),
            "DR" | "D" | "OD" | "DEBIT" | "WITHDRAWAL" => Some("out"),
            _ => None,
        })
}

/// `in` or `out` if the text says nothing else.
fn only_mark(text: &str) -> Option<&'static str> {
    let words = || {
        text.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
    };
    mark(text).filter(|found| words().all(|w| mark(w) == Some(found)))
}

/// The same for a column of its own, which has more to say.
fn type_mark(text: &str) -> Option<&'static str> {
    match text.trim().to_lowercase().as_str() {
        "in" | "income" | "incoming" | "received" | "money in" | "paid in" | "transfer in"
        | "direct deposit" => Some("in"),
        "out" | "outgoing" | "purchase" | "sale" | "money out" | "paid out" | "transfer out"
        | "direct debit" | "card purchase" | "cash withdrawal" | "atm withdrawal" => Some("out"),
        _ => only_mark(text),
    }
}

/// Payments that didn't happen, or not yet.
const NOT_BOOKED: &[&str] = &[
    "pending",
    "scheduled",
    "upcoming",
    "on hold",
    "in progress",
    "not posted",
    "processing",
    "authorised",
    "authorized",
];

/// Never paid.
const CANCELLED: &[&str] = &[
    "refused",
    "expired",
    "cancelled",
    "canceled",
    "declined",
    "failed",
    "rejected",
    "reverted",
    "voided",
    "void",
    "not completed",
    "not processed",
    "unsuccessful",
];

/// Paid, and maybe paid back: only the balances or the user know what is left.
const TAKEN_BACK: &[&str] = &[
    "reversed",
    "refunded",
    "partially refunded",
    "returned",
    "charged back",
    "chargeback",
    "disputed",
];

const BOOKED: &[&str] = &[
    "booked",
    "posted",
    "completed",
    "complete",
    "settled",
    "cleared",
    "success",
    "successful",
    "processed",
    "executed",
    "paid",
    "done",
    "ok",
];

/// The currencies of the first countries, and those their banks charge most often.
const CURRENCIES: &[&str] = &[
    "USD", "EUR", "GBP", "INR", "AED", "SAR", "KWD", "BHD", "QAR", "OMR", "CAD", "AUD", "NZD",
    "CHF", "SEK", "NOK", "DKK", "PLN", "CZK", "HUF", "JPY", "CNY", "HKD", "SGD", "THB", "MYR",
    "IDR", "PHP", "PKR", "BDT", "LKR", "NPR", "EGP", "JOD", "TRY", "ZAR", "BRL", "MXN", "ILS",
    "KRW", "TWD", "VND",
];

/// A currency that the text names, other than `own`.
fn other_currency(text: &str, own: &str) -> Option<String> {
    let code = text
        .split(|c: char| !c.is_ascii_alphabetic())
        .find(|w| CURRENCIES.contains(w));
    let sign = || {
        let dollars = [
            ("US$", "USD"),
            ("C$", "CAD"),
            ("CA$", "CAD"),
            ("A$", "AUD"),
            ("AU$", "AUD"),
            ("HK$", "HKD"),
            ("S$", "SGD"),
            ("NZ$", "NZD"),
            ("R$", "BRL"),
        ];
        let word: String = {
            let before = text.split_once('$')?.0;
            let start = before
                .rfind(|c: char| !c.is_ascii_alphabetic())
                .map_or(0, |i| i + 1);
            before.get(start..).unwrap_or("").to_uppercase() + "$"
        };
        let named = dollars.iter().find(|(sign, _)| *sign == word).map(|d| d.1);
        // Many countries write only "$".
        let is_dollar = own.ends_with('D')
            && CURRENCIES.contains(&own)
            && !["AED", "KWD", "BHD", "JOD"].contains(&own);
        named.or((!is_dollar && own != "MXN").then_some("$"))
    };
    let others = [('€', "EUR"), ('£', "GBP"), ('₹', "INR")];
    code.or_else(|| {
        others
            .into_iter()
            .find(|(sign, _)| text.contains(*sign))
            .map(|o| o.1)
    })
    .or_else(sign)
    .filter(|code| *code != own)
    .map(String::from)
}

/// The currency that a line names for the whole file: "Account currency: USD", or "Currency"
/// with the code below it.
fn stated_currency(lines: &[Line], i: usize) -> Option<&str> {
    let code = |word: &'_ str| CURRENCIES.iter().find(|c| **c == word).copied();
    let words = |c: &Cell| -> Vec<String> {
        let words = c.text.split(|c: char| !c.is_alphanumeric());
        words.filter(|w| !w.is_empty()).map(String::from).collect()
    };
    let all: Vec<String> = lines[i].cells.iter().flat_map(words).collect();
    let after = all.iter().position(|w| w.eq_ignore_ascii_case("currency"));
    let amounts_in = all.windows(2).position(|w| w[0].eq_ignore_ascii_case("in"));
    let is_about_amounts = all.iter().any(|w| w.eq_ignore_ascii_case("amounts"));
    if let Some(found) = after
        .and_then(|at| {
            all[at + 1..]
                .iter()
                .find(|w| !["is", "code", "of", "account"].contains(&w.to_lowercase().as_str()))
        })
        .and_then(|w| code(w))
        .or_else(|| code(&all[amounts_in.filter(|_| is_about_amounts)? + 1]))
    {
        return Some(found);
    }
    let label = lines[i]
        .cells
        .iter()
        .find(|c| c.text.trim().to_lowercase().ends_with("currency"))?;
    let below = lines.get(i + 1).filter(|l| l.page == lines[i].page)?;
    let below = below
        .cells
        .iter()
        .find(|c| c.x0 <= label.x1 && c.x1 >= label.x0)?;
    code(below.text.trim())
}

/// What a line of its own says about the payments below it.
#[derive(Clone, Copy, PartialEq)]
enum Section {
    /// They have this direction.
    Money(&'static str),
    NotBooked,
    /// Rates or balances of the day, and no payments.
    Other,
}

/// `None`: no heading. `Some(None)`: one that ends the section above it.
fn heading(line: &Line, is_card: bool) -> Option<Option<Section>> {
    let mut cells = line.cells.iter().filter(|c| !printed(&c.text).is_empty());
    let text = cells
        .next()
        .filter(|_| cells.next().is_none())?
        .text
        .to_lowercase();
    let text = text
        .replace('&', "and")
        .replace("continued", "")
        .replace("installment", "instalment");
    let text = text
        .trim_end_matches(|c: char| !c.is_alphabetic())
        .trim_start();
    let section = match text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .as_str()
    {
        "deposits"
        | "deposits and additions"
        | "deposits and other additions"
        | "deposits and other credits"
        | "deposits and credits"
        | "deposits/credits"
        | "electronic deposits"
        | "other deposits"
        | "credits"
        | "other credits"
        | "payments and credits"
        | "payments and other credits"
        | "payments, credits and adjustments"
        | "payments received"
        | "money in"
        | "paid in" => Section::Money("in"),
        "payments" if is_card => Section::Money("in"),
        "withdrawals"
        | "withdrawals and debits"
        | "withdrawals and other debits"
        | "withdrawals and other subtractions"
        | "electronic withdrawals"
        | "atm and debit card withdrawals"
        | "other withdrawals"
        | "withdrawals/debits"
        | "debits"
        | "other debits"
        | "checks"
        | "checks paid"
        | "fees"
        | "service fees"
        | "other fees"
        | "fees charged"
        | "purchases"
        | "purchases and adjustments"
        | "purchases and other charges"
        | "cash advances"
        | "interest charged"
        | "money out"
        | "paid out" => Section::Money("out"),
        "pending transactions"
        | "pending payments"
        | "pending purchases"
        | "pending charges"
        | "pending authorisations"
        | "pending authorizations"
        | "upcoming payments"
        | "upcoming transactions"
        | "scheduled payments"
        | "scheduled transactions"
        | "future payments"
        | "future instalments"
        | "upcoming instalments"
        | "transactions not yet posted" => Section::NotBooked,
        "interest rates"
        | "interest rate"
        | "interest charge calculation"
        | "exchange rates"
        | "instalment plans"
        | "instalment plan summary"
        | "daily balance"
        | "daily balances"
        | "daily balance summary"
        | "daily ending balance"
        | "daily ending balances"
        | "daily ledger balances"
            // "Daily balance: 957.00" is one.
            if !line.cells.iter().any(|c| c.text.contains(|c: char| c.is_ascii_digit())) =>
        {
            Section::Other
        }
        "posted transactions"
        | "posted"
        | "completed transactions"
        | "completed"
        | "transactions"
        | "booked transactions"
        | "cleared transactions"
        | "recent transactions"
        | "account activity"
        | "transaction history"
        | "transaction details"
        | "your transactions" => return Some(None),
        _ => return None,
    };
    Some(Some(section))
}

/// No more of a cell than a message or a list can show.
fn cut(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

// ---- text around the table ----

/// Every full date in a line of text, as printed.
fn dates_in(text: &str) -> Vec<String> {
    let text = text.replace(['–', '—', ':', '(', ')', ';'], " ");
    let words: Vec<String> = text
        .split_whitespace()
        .flat_map(|w| {
            // "01/12/2026-31/12/2026"
            let halves: Vec<&str> = w.split('-').collect();
            match halves.as_slice() {
                [a, b] if a.contains(['/', '.']) && b.contains(['/', '.']) => {
                    vec![a.to_string(), b.to_string()]
                }
                _ => vec![w.to_string()],
            }
        })
        .collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let taken = (1..=3.min(words.len() - i)).rev().find(|n| {
            let s = words[i..i + n].join(" ");
            parse_date(&s, true)
                .or_else(|| parse_date(&s, false))
                .is_some()
        });
        if let Some(n) = taken {
            let date = words[i..i + n].join(" ");
            out.push(
                date.trim_matches(|c: char| !c.is_alphanumeric())
                    .to_string(),
            );
        }
        i += taken.unwrap_or(1);
    }
    out
}

/// Words of a line that is about the whole statement, and those that say nothing else.
const PERIOD_WORDS: &[&str] = &[
    "statement",
    "period",
    "transaction",
    "transactions",
    "activity",
    "opening",
    "closing",
    "billing",
    "cycle",
    "período",
    "periodo",
    "extrato",
    "extracto",
    "kontoauszug",
    "zeitraum",
    "période",
    "relevé",
];
const SMALL_WORDS: &[&str] = &[
    "from", "to", "for", "the", "of", "between", "and", "your", "date", "dates", "range",
    "account", "current", "checking", "savings", "card", "credit", "through", "until", "till",
    "thru", "de", "a", "al", "du", "au", "vom", "bis", "até", "hasta",
];

/// Two dates with nothing but "to" between them: the period of a statement. "Earn 5% from 1
/// December to 31 December" is none.
fn period_in(text: &str) -> Option<(String, String)> {
    let mut dates = dates_in(text);
    let mut with_year = None;
    if let [to] = dates.as_slice() {
        // "22 Aug - 21 Sep 2026": the year stands only once.
        let (printed, full) = day_before(text, to)?;
        with_year = Some(full);
        dates.insert(0, printed);
    }
    let [from, to] = dates.as_slice() else {
        return None;
    };
    let around = text.replacen(from.as_str(), " ", 1).to_lowercase();
    let around = around.replacen(&to.to_lowercase(), " ", 1);
    let mut words = around
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty());
    // "Earn 5% back on transactions from 1 April to 30 June"
    let names_period = words.clone().any(|w| PERIOD_WORDS.contains(&w)) && !text.contains('%');
    if !(names_period || words.all(|w| SMALL_WORDS.contains(&w))) {
        return None;
    }
    let plain = |s: &str| s.replace([',', ' '], "").to_lowercase();
    let (text, from_plain, to_plain) = (plain(text), plain(from), plain(to));
    let (_, rest) = text.split_once(&from_plain)?;
    let (between, _) = rest.split_once(&to_plain)?;
    [
        "to", "-", "–", "—", "through", "thru", "a", "al", "au", "bis", "até", "hasta", "until",
        "till", "and", "to:", "todate", "todate:",
    ]
    .contains(&between)
    .then(|| (with_year.unwrap_or(from.clone()), to.clone()))
}

/// The day without a year that stands before `to`: as printed, and with the year it must have.
fn day_before(text: &str, to: &str) -> Option<(String, String)> {
    let before = &text[..text.find(to)?];
    let words: Vec<&str> = before
        .split(|c: char| c.is_whitespace() || ['–', '—', ':', '('].contains(&c))
        .filter(|w| !w.is_empty())
        .collect();
    let links = ["-", "to", "through", "thru", "until", "till"];
    let linked = |w: &&str| links.contains(&w.to_lowercase().as_str());
    let words = &words[..words.len() - usize::from(words.last().is_some_and(linked))];
    let end = parse_date(to, true).or_else(|| parse_date(to, false))?;
    let year: i64 = end[..4].parse().ok()?;
    let dated = |day: &str, year: i64| {
        let date = format!("{day} {year}");
        parse_date(&date, true).map(|read| (date, read))
    };
    let day = words[words.len().saturating_sub(2)..].join(" ");
    // "1 - 28 Feb 2025"
    if let ([.., own], Some((_, month))) = (words, to.split_once(' ')) {
        if own.len() <= 2
            && own.bytes().all(|b| b.is_ascii_digit())
            && to.starts_with(|c: char| c.is_ascii_digit())
        {
            let month = month.rsplit_once(' ').map_or(month, |m| m.0);
            let (date, _) = dated(&format!("{own} {month}"), year)?;
            return Some((own.to_string(), date));
        }
    }
    let (this_year, read) = dated(&day, year)?;
    let full = if read <= end {
        this_year
    } else {
        dated(&day, year - 1)?.0
    };
    Some((day, full))
}

/// The date of the statement itself, after or below its label. Not one from a sentence.
fn closing_date(lines: &[Line], i: usize, text: &str) -> Option<String> {
    const LABELS: [&str; 10] = [
        "statement date",
        "date of statement",
        "statement closing date",
        "closing date",
        "statement period ending",
        "period ending",
        "statement ending",
        "statement as of",
        "statement as at",
        "statement",
    ];
    let lower = text.to_lowercase();
    let label = LABELS.iter().find(|l| lower.contains(*l))?;
    let after = |text: &str| {
        let text = text.trim_start_matches([' ', ':', '-', '–', '.']);
        let date = dates_in(text).into_iter().next()?;
        text.starts_with(date.split(' ').next()?).then_some(date)
    };
    let rest = lower.split_once(label)?.1;
    if let Some(date) = after(rest) {
        return Some(date);
    }
    let cell = lines[i]
        .cells
        .iter()
        .find(|c| c.text.trim().to_lowercase() == **label)?;
    let below = lines.get(i + 1).filter(|l| l.page == lines[i].page)?;
    let below = below
        .cells
        .iter()
        .find(|c| c.x0 <= cell.x1 && c.x1 >= cell.x0)?;
    after(&below.text)
}

/// An amount as printed, and if it says CR or DR.
type Printed = (i64, Option<&'static str>);

/// An amount at the end of a label, like "Opening balance on 1 Dec: AED 45,000.00 CR".
fn amount_after(text: &str, decimals: u32, separator: char) -> Option<Printed> {
    // "Closing balance - 5.00" is no minus, "Closing balance -5.00" is one.
    let text = text.trim().trim_start_matches([':', ' ']);
    let text = text.strip_prefix("- ").unwrap_or(text).trim();
    let words: Vec<&str> = text.split_whitespace().collect();
    // The 5 of "as of 05 Oct" is no amount.
    let is_day = words.windows(2).any(|w| is_date(&w.join(" ")));
    if let Some(v) = parse_amount(text, decimals, separator)
        .ok()
        .filter(|_| !is_day)
    {
        return Some((v, mark(text)));
    }
    let i = words
        .iter()
        .rposition(|w| w.contains(|c: char| c.is_ascii_digit()))?;
    // Only a number with decimals: "as of 1 Dec 2026" is not an amount.
    let fraction = words[i]
        .rsplit_once(separator)?
        .1
        .chars()
        .filter(char::is_ascii_digit)
        .count();
    let amount = words[i..].join(" ");
    let value = parse_amount(&amount, decimals, separator).ok()?;
    (decimals > 0 && fraction == decimals as usize).then(|| (value, mark(&amount)))
}

// ---- reading ----

#[derive(Clone)]
struct Raw {
    /// Index of its line in the grid.
    at: usize,
    /// The same of its first line: the date can stand above the amount.
    first: usize,
    row: Row,
    date: String,
    /// It has a date of its own.
    dated: bool,
    /// Signed as printed. For debit and credit columns the direction is already known.
    value: i64,
    column: Field,
    /// Printed in a column of its own, on top of the amount.
    fee: Option<i64>,
    balance_marked: bool,
    /// The currency the row names, if it isn't the account's.
    foreign: Option<String>,
    not_booked: bool,
    /// Maybe a sum, and not a payment.
    is_total: bool,
    is_cancelled: bool,
    /// It stands below the header of another table.
    elsewhere: bool,
    /// Paid, and maybe paid back.
    taken_back: bool,
    /// Its column for CR or DR says something else.
    unclear_type: bool,
    section: Option<Section>,
}

impl Raw {
    /// The payment, and its fee as a payment of its own. The balance is after both.
    fn rows(&self, direction: Option<&'static str>, with_fee: bool) -> Vec<Row> {
        let mut rows = vec![Row {
            direction,
            ..self.row.clone()
        }];
        if let Some(fee) = self.fee.filter(|_| with_fee) {
            rows[0].balance = None;
            rows.push(Row {
                position: self.row.position + 1,
                amount: fee,
                direction: Some("out"),
                ..self.row.clone()
            });
        }
        rows
    }
}

fn cell<'a>(cells: &'a [String], column: Option<&usize>) -> &'a str {
    column.and_then(|i| cells.get(*i)).map_or("", |s| s.trim())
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

const ONLY_PENDING: &str =
    "This file has only pending or cancelled payments. They come with your next file.";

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
    let choices = &Choices {
        started,
        ..choices.clone()
    };
    let is_card = choices
        .statement_is
        .as_deref()
        .map_or(is_card, |is| is == "card");
    let too_many = || {
        problem(
            "too_many_rows",
            format!(
                "This file is too long: zanto reads up to {MAX_ROWS} payments. Ask your bank for a shorter period."
            ),
        )
    };
    if table.lines.len() > MAX_LINES {
        return too_many();
    }
    if table.lines.iter().any(|l| l.cells.len() > MAX_COLUMNS) {
        return no_table();
    }

    let decimals = decimals(currency);
    let mut grid = grid(table, &choices.columns, started)?;
    let mut fields = grid.fields.clone();
    if !choices.columns.contains_key(&Date) {
        columns::settle(&mut fields, &grid.columns, &grid.lines);
        fields.extend(&choices.columns);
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
        currencies_skipped: false,
        total_rows: Vec::new(),
        taken_back: Vec::new(),
        kinds: Vec::new(),
        fee_row: None,
        looks_like: None,
        unsigned_row: None,
        unclear_amount: None,
        notes: Vec::new(),
        unclear_balance: false,
        pending: 0,
        used: Choices {
            columns: fields
                .clone()
                .into_iter()
                .filter(|(f, _)| is_choice(f))
                .collect(),
            ..choices.clone()
        },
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

    // "Amount" and "Amount (AED)": one of them is what happened in this account.
    if grid.header.is_some() && !has(&fields, Debit) && !has(&fields, Credit) {
        let is_day = |i: usize| {
            grid.lines
                .iter()
                .any(|(_, cells)| is_date(cell(cells, Some(&i))))
        };
        let is_one = |i: &usize| header_field(&grid.columns[*i]) == Some(Amount) && !is_day(*i);
        out.amount_columns = (0..grid.columns.len()).filter(is_one).collect();
        if out.amount_columns.len() < 2 {
            out.amount_columns.clear();
        }
    }
    if !out.amount_columns.is_empty() && !choices.columns.contains_key(&Amount) {
        let with = |i: usize| {
            let mut choices = choices.clone();
            choices.columns.insert(Amount, i);
            choices.trying = false;
            read(table, &choices, is_card, currency)
        };
        let only = |mut found: Vec<usize>| found.pop().filter(|_| found.is_empty());
        let columns = || out.amount_columns.iter().copied();
        let names_own = |i: &usize| {
            let words = grid.columns[*i].split(|c: char| !c.is_alphanumeric());
            !currency.is_empty() && words.clone().any(|w| w == currency)
        };
        let adds_up = |i: &usize| with(*i).is_ok_and(|s| s.check().status == "verified");
        let found = only(columns().filter(names_own).collect())
            // Each try reads the whole file.
            .or_else(|| only(columns().take(5).filter(adds_up).collect()));
        if let Some(i) = found {
            return with(i);
        }
        out.asks.push("amountColumn");
        out.used.columns.remove(&Amount);
    }

    // How amounts are written, decided by all of them together.
    let amounts: Vec<&str> = grid
        .lines
        .iter()
        .flat_map(|(_, cells)| MONEY.iter().map(|f| cell(cells, fields.get(f))))
        .collect();
    let fits_typed = || {
        let mut read = amounts.iter().filter(|a| is_amount(a));
        read.all(|a| parse_amount(a, decimals, '.').is_ok())
    };
    // "12.500" in dollars is twelve and a half of something else, or twelve thousand five hundred.
    let thousandths = |a: &&&str| {
        let text = a.trim_matches(|c: char| !c.is_ascii_digit());
        text.matches('.').count() == 1 && fraction_len(text, '.') == 3
            || text.contains(',') && text.rsplit_once('.').is_some_and(|(_, f)| f.len() == 3)
    };
    let written = || {
        amounts
            .iter()
            .filter(|a| is_amount(a) && a.contains(['.', ',']))
    };
    if decimals == 2 && written().next().is_some() && written().all(|a| thousandths(&a)) {
        let example = written().next().map_or("", |a| a.trim());
        return problem(
            "wrong_currency",
            format!("The amounts in this file have three decimals, like {example}, but this account is in {currency}. Choose or add an account in the currency of the statement."),
        );
    }
    let separator =
        if table.typed_numbers && fits_typed() {
            '.'
        } else {
            match decimal_separator(&amounts, decimals) {
                Ok(Some(s)) => s,
                Ok(None) => {
                    let is_open = |a: &&&str| {
                        parse_amount(a, decimals, '.').ok() != parse_amount(a, decimals, ',').ok()
                    };
                    let unclear: Vec<&&str> = amounts.iter().filter(is_open).collect();
                    let known = choices.decimal.filter(|c| [',', '.'].contains(c));
                    let fits = |decimal: char| {
                        let choices = Choices {
                            decimal: Some(decimal),
                            trying: true,
                            ..choices.clone()
                        };
                        read(table, &choices, is_card, currency)
                            .is_ok_and(|s| s.check().status == "verified")
                    };
                    // Where the money has three decimals, 640.000 is six hundred and forty.
                    if decimals == 3 && unclear.iter().all(|a| !a.contains(',')) {
                        '.'
                    } else if let Some(known) = known.filter(|_| choices.trying) {
                        known
                    } else {
                        // Printed balances say more than an answer.
                        match (fits('.'), fits(',')) {
                            (true, false) => '.',
                            (false, true) => ',',
                            _ => known.unwrap_or_else(|| {
                                let best = unclear.iter().find(|a| a.ends_with("000"));
                                out.unclear_amount =
                                    best.or(unclear.first()).map(|a| a.trim().to_string());
                                out.asks.push("decimal");
                                '.'
                            }),
                        }
                    }
                }
                Err(_) => return problem(
                    "mixed_numbers",
                    "The amounts in this file mix two number styles, like 1,234.50 and 1.234,50.",
                ),
            }
        };
    // Remember only what this file really shows.
    if amounts
        .iter()
        .any(|a| parse_amount(a, decimals, '.').ok() != parse_amount(a, decimals, ',').ok())
    {
        out.used.decimal = Some(separator);
    }
    let money = |text: &str| money(text, decimals, separator);
    // "Debit (AED)" in an account in dollars.
    let foreign_header = |field: Field| {
        let header = grid.columns.get(*fields.get(&field)?)?;
        (!currency.is_empty()).then(|| other_currency(header, currency))?
    };
    let foreign_headers = [Debit, Credit, Amount, Balance].map(foreign_header);
    // "Billing amount (SAR)": whatever the shop's currency was, this is the account's.
    let is_own_header = |field: Field| {
        let header = fields.get(&field).and_then(|i| grid.columns.get(*i));
        let mut words = header
            .map_or("", |h| h.as_str())
            .split(|c: char| !c.is_alphanumeric());
        !currency.is_empty() && words.any(|w| w == currency)
    };

    // The heading above each line.
    let mut section = None;
    let mut headings: Vec<usize> = Vec::new();
    // "TRANSFER" and below it "Scheduled payments", both in the column for names: that is a name.
    let is_wrapped = |i: usize| {
        let Ok(n) = grid.at.binary_search(&i) else {
            return false;
        };
        let name = fields.get(&Description);
        let is_only_name = |n: usize| {
            let filled = grid.lines[n].1.iter().enumerate();
            filled
                .filter(|(_, c)| !c.is_empty())
                .all(|(c, _)| Some(&c) == name)
        };
        let above = (0..n).rev().find(|n| !is_only_name(*n));
        let is_paid = |n: usize| {
            let get = |f| cell(&grid.lines[n].1, fields.get(&f));
            let has_amount = [Debit, Credit, Amount].iter().any(|f| is_amount(get(*f)));
            has_amount && !starts_with_any(get(Description), TOTALS)
        };
        // Below a name stands no payment without one.
        let is_nameless = grid.lines.get(n + 1).is_some_and(|(_, cells)| {
            let get = |f| cell(cells, fields.get(&f));
            is_date(get(Date)) && get(Description).is_empty()
        });
        name != Some(&0)
            && !is_nameless
            && is_only_name(n)
            && above.is_some_and(|a| is_paid(a) && grid.lines[a].0.page == grid.lines[n].0.page)
    };
    // The heading of a section can stand in that column as well.
    let mut unclear_heading = false;
    let sections: Vec<Option<Section>> = (0..table.lines.len())
        .map(|i| {
            let found = heading(&table.lines[i], is_card);
            if found.is_some() && is_wrapped(i) {
                unclear_heading |= matches!(found, Some(Some(Section::Money(_))));
            } else if let Some(found) = found {
                section = found;
                headings.push(i);
            } else if section == Some(Section::Other) && grid.is_header[i] {
                section = None;
            }
            section
        })
        .collect();
    // Amounts without decimals in a column where others have them.
    let fraction = |text: &str| {
        text.trim_end()
            .rsplit_once(separator)
            .is_some_and(|(_, f)| f.starts_with(|c: char| c.is_ascii_digit()))
    };
    let with_fraction = [Debit, Credit, Amount].map(|f| {
        grid.lines
            .iter()
            .any(|(_, cells)| fraction(cell(cells, fields.get(&f))))
    });

    // Sort the lines into transactions, more description, and the rest.
    let mut kinds: Vec<Kind> = Vec::new();
    let mut raws: Vec<Raw> = Vec::new();
    let mut previous_date: Option<String> = None;
    // A dated line whose amount is printed on the next line: its description and balance.
    let mut waiting: Option<(usize, String, Option<i64>)> = None;
    // Dated lines with only a balance, like "Balance of the day" in any language.
    let mut balances: Vec<(usize, i64)> = Vec::new();
    // Payments of 0.00, or without any amount.
    let mut empty: Vec<usize> = Vec::new();
    // Pending payments without a date of their own.
    let mut pending_lines: Vec<usize> = Vec::new();
    let mut no_amount =
        |kinds: &mut Vec<Kind>, (line, text, balance): (usize, String, Option<i64>)| match balance {
            Some(balance) if says_balance(&text) => balances.push((line, balance)),
            None if text.is_empty() => {}
            _ => kinds[line] = Kind::Unreadable("no amount".to_string()),
        };
    for (i, (line, cells)) in grid.lines.iter().enumerate() {
        in_time(started)?;
        // A currency below its amount is no amount.
        let get = |f| match cell(cells, fields.get(&f)) {
            text if MONEY.contains(&f) && CURRENCIES.contains(&text) => "",
            text => text,
        };
        let (date, description) = (get(Date), get(Description));
        let texts = [description, date];
        let labelled = |labels: &[&str]| texts.iter().any(|t| starts_with_any(t, labels));
        let dated = is_date(date);
        let in_amounts = [Debit, Credit, Amount, Fee].map(|f| printed(get(f)));
        let has_amount = in_amounts.iter().any(|a| !a.is_empty());
        // "New Balance Yoga 1042" is a name.
        let is_name = has_amount
            && description.contains(char::is_alphabetic)
            && !balances::is_plain(description);
        // Without a date, "Opening balance" can stand in any column.
        let undated = cells.iter().map(String::as_str).filter(|_| !dated);
        let is_balance = !is_name
            && texts.into_iter().chain(undated).any(|t| {
                let named = [Role::Start, Role::End, Role::Brought, Role::Carried];
                balances::role(t).is_some_and(|role| named.contains(&role))
            });
        let is_sum = labelled(SUMS);
        let is_total =
            is_balance || is_sum || labelled(TOTALS) && (!dated || is_sum_only(description));
        let section = sections[grid.at[i]];
        // Of another table: its payments count only if the balances or the user say so.
        let is_doubtful = grid.is_other[i] || section == Some(Section::Other);
        let has_cents = table.typed_numbers
            || [Debit, Credit, Amount]
                .iter()
                .any(|f| fraction(printed(get(*f))));
        let says = |words| {
            [get(Status), date]
                .iter()
                .any(|t| starts_with_any(t, words))
        };
        let is_cancelled = says(CANCELLED);
        let not_booked = section == Some(Section::NotBooked) || is_cancelled || says(NOT_BOOKED);
        // "-1,234.00" without quotes is two cells: "-1" and "234.00".
        let is_split = !table.is_pdf
            && [Debit, Credit, Amount]
                .iter()
                .zip(with_fraction)
                .any(|(f, others)| {
                    let next = fields
                        .get(f)
                        .map(|c| c + 1)
                        .filter(|c| !MONEY.iter().any(|f| fields.get(f) == Some(c)))
                        .and_then(|c| cells.get(c))
                        .map_or("", |c| c.trim());
                    let is_free = |c: usize| !fields.values().any(|f| *f == c);
                    // "Gate, 24" is two cells as well, so the amount stands one further.
                    let is_shifted = fields
                        .get(f)
                        .is_some_and(|c| is_free(c + 1) && fraction(next) && is_amount(next));
                    others
                        && separator == '.'
                        && !printed(get(*f)).is_empty()
                        && !fraction(get(*f))
                        && (is_shifted
                            || next.split_once('.').is_some_and(|(whole, rest)| {
                                whole.len() == 3
                                    && (whole.to_string() + rest)
                                        .bytes()
                                        .all(|b| b.is_ascii_digit())
                            }))
                });
        let too_wide =
            !table.is_pdf && cells.iter().skip(grid.columns.len()).any(|c| !c.is_empty());

        // "CR" in small letters below an amount or a balance belongs to that one.
        let alone: Vec<(Field, &'static str)> = MONEY
            .iter()
            .filter(|f| !printed(get(**f)).is_empty())
            .map_while(|f| Some((*f, only_mark(get(*f))?)))
            .collect();
        let money_cells = MONEY
            .iter()
            .filter(|f| !printed(get(**f)).is_empty())
            .count();
        if !alone.is_empty() && alone.len() == money_cells && !dated {
            if let Some(above) = raws.last_mut().filter(|r| r.row.page == line.page) {
                for (field, direction) in alone {
                    if field == Balance {
                        let printed = above
                            .row
                            .balance
                            .and_then(|b| net(b.abs(), Some(direction)));
                        above.row.balance = printed.map(|b| owned((b, Some(direction)), is_card));
                        above.balance_marked = true;
                    } else if above.column == Amount {
                        above.row.direction = above.row.direction.or(Some(direction));
                    }
                }
                kinds.push(if description.is_empty() {
                    Kind::Other
                } else {
                    Kind::Text
                });
                continue;
            }
        }

        // A sentence below the table, in the first column of a CSV.
        let mut filled = cells.iter().filter(|c| !c.is_empty());
        let is_note = !dated
            && filled.next().is_some_and(|c| {
                let is_word = |w: &&str| w.chars().filter(|c| c.is_alphabetic()).count() > 1;
                c.split_whitespace().filter(is_word).count() > 3
            })
            && filled.next().is_none();

        let kind = if (is_balance || is_sum) && !(dated && has_amount)
            || is_note && has_amount
            // An account number.
            || grid.above_header[i] && !dated && !has_cents && with_fraction.contains(&true)
            // Balances of the day, or rates.
            || section == Some(Section::Other) && (!dated || description.is_empty())
            // Points.
            || is_doubtful && has_amount && !has_cents && with_fraction.contains(&true)
            || headings.binary_search(&grid.at[i]).is_ok()
        {
            Kind::Other
        } else if not_booked && has_amount && !dated {
            pending_lines.push(i);
            Kind::Other
        } else if (too_wide || is_split) && (dated || has_amount) {
            Kind::Unreadable(
                "it has more or fewer values than the heading of the table".to_string(),
            )
        } else {
            let amount = [Debit, Credit, Amount].map(|f| money(get(f)));
            // Without a known header, the header is a line like the others.
            let is_header = grid.header.is_none()
                && !dated
                && !in_amounts
                    .iter()
                    .any(|a| a.contains(|c: char| c.is_ascii_digit()));
            // "Previous balance" in a language zanto doesn't know, in the place of the date.
            let is_label = grid.header.is_none()
                && !date.is_empty()
                && !date.contains(|c: char| c.is_ascii_digit());
            match amount {
                _ if !has_amount && dated && (is_doubtful || grid.above_header[i]) => Kind::Other,
                _ if !has_amount && dated => {
                    let balance = money(get(Balance)).ok().flatten();
                    let balance = balance.map(|b| owned((b, mark(get(Balance))), is_card));
                    if let Some(w) = waiting.replace((i, description.to_string(), balance)) {
                        no_amount(&mut kinds, w);
                    }
                    previous_date = Some(date.to_string());
                    Kind::Other
                }
                // A line that says less than a payment, but too much for a note.
                _ if !has_amount
                    && !is_total
                    && !printed(get(Balance)).is_empty()
                    && date.contains(|c: char| c.is_ascii_digit()) =>
                {
                    Kind::Unreadable(format!("\"{}\" is not a readable date", cut(date, 40)))
                }
                _ if !has_amount => {
                    let others = cells.iter().enumerate().any(|(c, text)| {
                        !text.is_empty()
                            && fields.get(&Description) != Some(&c)
                            && fields.get(&Reference) != Some(&c)
                            && !CURRENCIES.contains(&text.trim())
                    });
                    if others || description.is_empty() && !table.is_pdf {
                        Kind::Other
                    } else {
                        Kind::Text
                    }
                }
                _ if is_header => Kind::Other,
                _ if !dated && !date.is_empty() && !is_total && !is_label => {
                    Kind::Unreadable(format!("\"{}\" is not a readable date", cut(date, 40)))
                }
                _ if !dated && previous_date.is_none() && (is_total || grid.header.is_none()) => {
                    Kind::Other
                }
                _ if !dated && previous_date.is_none() => Kind::Unreadable("no date".to_string()),
                [Err(e), _, _] | [_, Err(e), _] | [_, _, Err(e)] => Kind::Unreadable(e),
                [Ok(debit), Ok(credit), Ok(amount)] => {
                    let mut nonzero = [(Debit, debit), (Credit, credit), (Amount, amount)]
                        .into_iter()
                        .filter_map(|(f, v)| Some((f, v.filter(|v| *v != 0)?)));
                    let fee = money(get(Fee)).map(|f| f.map(i64::abs).filter(|f| *f != 0));
                    let found = (nonzero.next(), nonzero.next());
                    match (found, fee, money(get(Balance))) {
                        (_, Err(e), _) | (_, _, Err(e)) => Kind::Unreadable(e),
                        // shortcut: a row of 0.00 changes no money and is only counted, until someone misses one.
                        ((None, _), Ok(None), _) => {
                            if dated && !is_total {
                                empty.push(i);
                            }
                            Kind::Other
                        }
                        ((_, Some(_)), _, _) if is_total && !dated => Kind::Other,
                        ((_, Some(_)), _, _) => {
                            Kind::Unreadable("more than one amount".to_string())
                        }
                        ((first, None), Ok(fee), Ok(balance)) => {
                            let balance_mark =
                                mark(get(Balance)).or_else(|| only_mark(get(BalanceMark)));
                            // Only a fee: it is the payment.
                            let (column, value) = first.unwrap_or((Debit, fee.unwrap_or(0)));
                            let direction = match column {
                                Debit => Some("out"),
                                Credit => Some("in"),
                                _ => type_mark(get(Mark))
                                    .or_else(|| {
                                        match choices.kinds.get(&get(Mark).to_lowercase()) {
                                            Some(side) if side == "in" => Some("in"),
                                            Some(_) => Some("out"),
                                            None => None,
                                        }
                                    })
                                    .or_else(|| mark(get(Amount))),
                            };
                            // A sign in a column of its own.
                            let value = if get(Mark) == "-" {
                                -value.abs()
                            } else {
                                value
                            };
                            let description_cell = description;
                            let description = match description {
                                "" if is_label => date.to_string(),
                                text => text.to_string(),
                            };
                            let mut balance = balance.map(|b| owned((b, balance_mark), is_card));
                            // Only the value date is printed on each line.
                            let mut has_date = dated
                                || cells.iter().enumerate().any(|(c, text)| {
                                    fields.get(&Description) != Some(&c) && is_date(text)
                                });
                            let mut first_line = i;
                            if !dated && !is_total {
                                if let Some((line, _, printed)) = waiting.take() {
                                    has_date = true;
                                    first_line = line;
                                    balance = balance.or(printed);
                                }
                            }
                            let named = get(Currency);
                            let foreign = if currency.is_empty() || is_own_header(column) {
                                None
                            } else if !named.is_empty() {
                                let own = named.split(|c: char| !c.is_alphanumeric());
                                let is_own = own.clone().any(|w| w.eq_ignore_ascii_case(currency));
                                (!is_own).then(|| named.to_uppercase())
                            } else {
                                let header = match column {
                                    Debit => &foreign_headers[0],
                                    Credit => &foreign_headers[1],
                                    _ => &foreign_headers[2],
                                };
                                other_currency(get(column), currency)
                                    .or_else(|| header.clone())
                                    .or_else(|| other_currency(get(Balance), currency))
                                    .or_else(|| foreign_headers[3].clone())
                            };
                            let date = if dated {
                                date.to_string()
                            } else {
                                previous_date.clone().unwrap_or_default()
                            };
                            raws.push(Raw {
                                at: i,
                                first: first_line,
                                row: Row {
                                    position: 0,
                                    page: line.page,
                                    line: line.number,
                                    cells: cells.clone(),
                                    date: String::new(),
                                    description,
                                    reference: get(Reference).to_string(),
                                    category: get(Category).to_string(),
                                    amount: value.abs(),
                                    direction,
                                    balance,
                                },
                                date: date.clone(),
                                dated: has_date,
                                value,
                                column,
                                fee: fee.filter(|_| first.is_some()),
                                balance_marked: balance_mark.is_some(),
                                foreign,
                                not_booked,
                                is_cancelled,
                                is_total: is_total
                                    || is_doubtful
                                    || starts_with_any(description_cell, &["pending"]),
                                elsewhere: is_doubtful,
                                taken_back: starts_with_any(get(Status), TAKEN_BACK),
                                unclear_type: column == Amount
                                    && direction.is_none()
                                    && !printed(get(Mark)).is_empty(),
                                section,
                            });
                            previous_date = Some(date.clone());
                            Kind::Transaction(dated.then_some(date))
                        }
                    }
                }
            }
        };
        let kind = match kind {
            Kind::Unreadable(_) if is_doubtful || grid.above_header[i] => Kind::Other,
            Kind::Text if grid.above_header[i] => Kind::Other,
            kind => kind,
        };
        if matches!(kind, Kind::Transaction(Some(_))) {
            if let Some(w) = waiting.take() {
                no_amount(&mut kinds, w);
            }
        }
        kinds.push(kind);
    }
    if let Some(w) = waiting.filter(|(_, text, _)| !text.is_empty()) {
        no_amount(&mut kinds, w);
    }
    if raws.len() + raws.iter().filter(|r| r.fee.is_some()).count() > MAX_ROWS {
        return too_many();
    }

    // Some statements print a date only once a day. If this one doesn't, an amount without a
    // date may be a sum below the table.
    let last_dated = raws.iter().rposition(|r| r.dated).unwrap_or(0);
    let grouped = raws[..last_dated.min(raws.len())]
        .iter()
        .any(|r| !r.dated && !r.is_total);
    if !grouped {
        raws.retain_mut(|raw| {
            if raw.dated {
                return true;
            }
            let name = match raw.row.description.as_str() {
                "" => cell(&raw.row.cells, fields.get(&Date)),
                name => name,
            };
            if !name.is_empty() && is_sum_only(name)
                || balances::is_plain(name)
                || starts_with_any(name, SUMS)
            {
                kinds[raw.at] = Kind::Other;
                return false;
            }
            // Beside a balance of its own it is a payment, and that balance has to fit.
            raw.is_total |= raw.row.balance.is_none();
            true
        });
    }
    // If it does, they go on after the last date, but not after a gap or a line of another kind.
    let mut largest_gap: f64 = 0.0;
    let mut is_apart = false;
    for i in 1..raws.len() {
        let (above, here) = (raws[i - 1].at, raws[i].at);
        let (a, b) = (grid.lines[above].0, grid.lines[here].0);
        let gap = (b.y - a.y) / (here - above) as f64;
        if a.page != b.page {
            continue;
        }
        if i > last_dated {
            is_apart |= gap > 1.5 * largest_gap.max(1.0)
                || kinds[above + 1..here]
                    .iter()
                    .any(|k| matches!(k, Kind::Other));
            raws[i].is_total |= is_apart && !raws[i].dated && raws[i].row.balance.is_none();
        }
        largest_gap = largest_gap.max(gap);
    }

    // A line with only a balance belongs to the row above it.
    let mut first_balance: Option<(usize, i64)> = None;
    for (line, balance) in balances {
        match raws.iter_mut().rfind(|r| r.at < line) {
            Some(above) if above.row.balance.is_none() => above.row.balance = Some(balance),
            Some(above) if above.row.balance == Some(balance) => {}
            Some(_) => kinds[line] = Kind::Unreadable("no amount".to_string()),
            None => first_balance = first_balance.or(Some((line, balance))),
        }
    }

    let mut position = 0;
    for raw in &mut raws {
        raw.row.position = position;
        position += 1 + usize::from(raw.fee.is_some());
    }

    // Columns that hold something zanto doesn't use are named.
    let status_is_clear = grid.lines.iter().all(|(_, cells)| {
        let status = cell(cells, fields.get(&Status));
        status.is_empty()
            || [NOT_BOOKED, CANCELLED, TAKEN_BACK, BOOKED]
                .iter()
                .any(|l| starts_with_any(status, l))
    });
    if !status_is_clear {
        fields.remove(&Status);
    }
    out.unused_columns = (0..grid.columns.len())
        .filter(|i| !fields.values().any(|f| f == i) && !out.amount_columns.contains(i))
        .filter(|i| raws.iter().any(|r| !cell(&r.row.cells, Some(i)).is_empty()))
        .collect();

    let where_is = |line: &Line| match table.is_pdf {
        true => format!("page {} line {}", line.page, line.number),
        false => format!("line {}", line.number),
    };
    let refuse_unreadable = |unreadable: &[String]| {
        let more = match unreadable.len() {
            0..=3 => String::new(),
            n => format!(" and {} more", n - 3),
        };
        problem(
            "unreadable_rows",
            format!(
                "{} Not readable: {}{more}.",
                cant_read(table),
                unreadable[..unreadable.len().min(3)].join("; ")
            ),
        )
    };
    if !table.is_pdf {
        let width = grid.header.as_ref().map_or(0, |h| h.cells.len());
        let cut = complete::cut_line(
            &grid.lines,
            &kinds,
            &raws,
            &fields,
            width,
            table.typed_numbers,
        );
        if let Some(i) = cut {
            let line = where_is(grid.lines[i].0);
            return problem(
                "cut_off",
                format!("This file is not complete: {line} stops in the middle. Download the file again."),
            );
        }
    }
    let (unreadable_at, unreadable): (Vec<usize>, Vec<String>) = kinds
        .iter()
        .zip(&grid.lines)
        .enumerate()
        .filter_map(|(i, (k, (line, _)))| match k {
            Kind::Unreadable(why) => Some((i, format!("{}: {why}", where_is(line)))),
            _ => None,
        })
        .unzip();
    if raws.is_empty() {
        return if unreadable.is_empty() && !pending_lines.is_empty() {
            problem("no_rows", ONLY_PENDING)
        } else if unreadable.is_empty() {
            problem("no_rows", "There are no payments in this file.")
        } else {
            refuse_unreadable(&unreadable)
        };
    }

    // Wrapped descriptions, in the order they are printed.
    in_time(started)?;
    let (mut owners, mut is_name_unsure) = names::owners(&grid.lines, &kinds, &raws, table.is_pdf);
    // Right above the header of the next table it can be the title of that one.
    for (owner, at) in owners.iter_mut().zip(&grid.at) {
        let is_above = table
            .lines
            .get(at + 1)
            .is_some_and(|next| grid.is_header[at + 1] && next.page == table.lines[*at].page);
        if owner.is_some() && is_above {
            *owner = None;
            is_name_unsure = true;
        }
    }
    let text_column = |i: usize| {
        // Some files leave the name empty and say only what kind of payment it is.
        let used = [
            Date,
            Debit,
            Credit,
            Amount,
            Balance,
            Fee,
            Currency,
            Status,
            BalanceMark,
            Reference,
        ];
        let is_text = |c: &&String| {
            c.contains(char::is_alphabetic) && c.contains(' ') && !is_date(c) && !is_amount(c)
        };
        let cells = grid.lines[i].1.iter().enumerate();
        let mut cells = cells.filter(|(c, _)| !used.iter().any(|f| fields.get(f) == Some(c)));
        cells
            .find(|(_, c)| is_text(c))
            .map_or("", |(_, c)| c.trim())
    };
    let mut lines_of: Vec<Vec<usize>> = raws.iter().map(|r| (r.first..=r.at).collect()).collect();
    for (i, owner) in owners.iter().enumerate() {
        if let Some(k) = *owner {
            lines_of[k].push(i);
        }
    }
    for (raw, mut own_lines) in raws.iter_mut().zip(lines_of) {
        own_lines.sort_unstable();
        own_lines.dedup();
        let own = std::mem::take(&mut raw.row.description);
        let parts = own_lines.into_iter().map(|i| match i == raw.at {
            true => own.as_str(),
            false => cell(&grid.lines[i].1, fields.get(&Description)),
        });
        let mut name = parts
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if name.is_empty() && !table.is_pdf {
            name = text_column(raw.at).to_string();
        }
        // Excel files mark a text with a leading "'".
        raw.row.description = cut(name.trim_start_matches('\''), 500);
    }
    // Without a name, or with an amount in its place, it may belong to another table.
    if table.is_pdf && raws.iter().any(|r| !r.row.description.is_empty()) {
        for raw in &mut raws {
            raw.is_total |= raw.row.description.is_empty() || is_amount(&raw.row.description);
        }
    }

    // What is printed around the rows: period and balances.
    let is_payment = choices.total_rows.as_deref() == Some("import");
    let payments = || raws.iter().filter(|r| !r.is_total || is_payment);
    let row_lines: Vec<usize> = payments().map(|r| grid.at[r.at]).collect();
    let first_row = row_lines.first().copied().unwrap_or(0);
    let last_row = row_lines.last().copied().unwrap_or(0);
    let mut period_text: Option<(String, String)> = None;
    let mut statement_date: Option<String> = None;
    let mut claims: Vec<balances::Claim> = Vec::new();
    // Years that the file prints itself.
    let mut years: Vec<i64> = Vec::new();
    let mut accounts = Accounts::default();
    let mut file_currency: Option<String> = None;
    for (i, line) in table.lines.iter().enumerate() {
        if row_lines.binary_search(&i).is_ok() {
            accounts.payment();
            continue;
        }
        if grid.is_header[i] {
            continue;
        }
        let text = line
            .cells
            .iter()
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let is_description = grid.at.binary_search(&i).is_ok_and(|n| owners[n].is_some());
        if !is_description {
            period_text = period_text
                .or_else(|| period_in(&text))
                .or_else(|| line.cells.iter().find_map(|c| period_in(&c.text)));
            years.extend(dates_in(&text).iter().filter_map(|d| {
                parse_date(d, true).or_else(|| parse_date(d, false))?[..4]
                    .parse::<i64>()
                    .ok()
            }));
            statement_date = statement_date.or_else(|| closing_date(&table.lines, i, &text));
        }
        if is_description {
            continue;
        }
        let place = grid.at.binary_search(&i).ok();
        let own = place.map_or("", |n| cell(&grid.lines[n].1, fields.get(&Balance)));
        let found = balances::claims(&table.lines, i, own, decimals, separator);
        let value = |is: &[Role]| {
            found
                .iter()
                .find(|c| is.contains(&c.role))
                .and_then(|c| c.value)
        };
        let (opens, closes) = (value(&[Role::Start]), value(&[Role::End]));
        if !currency.is_empty() {
            let balance = (opens.is_some() || closes.is_some())
                .then(|| other_currency(&text, currency))
                .flatten();
            let named = stated_currency(&table.lines, i).filter(|c| *c != currency);
            file_currency = file_currency.or(named.map(String::from)).or(balance);
        }
        match table.is_pdf {
            true => accounts.line(&text, opens, closes),
            // Balances of single payments aren't told apart from others there.
            false => accounts.line(&text, None, None),
        }
        claims.extend(found);
    }
    if accounts.several || (!table.is_pdf && names_several_accounts(&grid.columns, &raws)) {
        return problem(
            "several_accounts",
            "This file has more than one account. zanto can't split it yet.",
        );
    }
    // A line with only a balance above the first payment, whatever it says.
    if let Some((line, _)) =
        first_balance.filter(|b| !claims.iter().any(|c| c.line == grid.at[b.0]))
    {
        let text = grid.lines[line].1.join(" ");
        claims.push(balances::Claim {
            line: grid.at[line],
            value_line: grid.at[line],
            role: Role::Brought,
            date: None,
            value: money(cell(&grid.lines[line].1, fields.get(&Balance)))
                .ok()
                .flatten()
                .map(|v| (v, mark(cell(&grid.lines[line].1, fields.get(&Balance))))),
            text: cut(text.trim(), 80),
        });
    }
    // "Transactions from 1 October 2025 to 31 December 2025" on a statement of November 2026 is
    // about something else, and nobody knows which of them.
    let is_apart = |day_first: bool| {
        let read = |d: &String| parse_date(d, day_first);
        let end = period_text.as_ref().and_then(|(_, to)| read(to));
        end.zip(statement_date.as_ref().and_then(read))
            .is_some_and(|(a, b)| {
                month_before(&month_before(a.as_str().max(b.as_str()))).as_str()
                    > a.as_str().min(b.as_str())
            })
    };
    if [true, false].into_iter().all(is_apart) {
        (period_text, statement_date) = (None, None);
    }
    // Day or month first, and the year if none is printed.
    let read_dates = |day_first: bool, year: Option<i64>| -> Option<Reading> {
        read_dates(
            &raws,
            day_first,
            period_text.as_ref(),
            statement_date.as_deref(),
            year,
        )
    };
    // An answer counts only for a year that the file doesn't print itself.
    let year = choices.year.filter(|y| {
        years
            .iter()
            .max()
            .is_none_or(|newest| newest.abs_diff(*y) <= 1)
    });
    let reading_of = |day_first: bool| {
        read_dates(day_first, None)
            .filter(|r| !r.needs_year)
            .or_else(|| read_dates(day_first, year))
    };
    let readings: Vec<(bool, Reading)> = [true, false]
        .into_iter()
        .filter_map(|d| Some((d, reading_of(d)?)))
        .collect();
    let mut fitting: Vec<&(bool, Reading)> = readings.iter().filter(|(_, r)| r.in_period).collect();
    if fitting.is_empty() {
        fitting = readings.iter().collect();
    }
    let reading = match fitting.as_slice() {
        [] => {
            return problem(
                "mixed_dates",
                "The dates in this file mix two styles: day first and month first.",
            )
        }
        [(_, a), (_, b)] if a.dates != b.dates => choices
            .day_first
            .and_then(|d| {
                fitting
                    .iter()
                    .find(|(day_first, _)| *day_first == d)
                    .copied()
            })
            .unwrap_or_else(|| {
                out.asks.push("dayFirst");
                fitting[0]
            }),
        _ => fitting[0],
    };
    if reading.1.needs_year {
        let without =
            |r: &&Raw| !r.not_booked && date_with_year(&r.date, reading.0).is_some_and(|d| !d.1);
        if raws.iter().any(|r| !r.not_booked && !without(&r)) {
            let line = raws.iter().find(without).map_or(0, |r| r.at);
            let line = where_is(grid.lines[line].0);
            return refuse_unreadable(&[format!("{line}: the date has no year")]);
        }
        out.asks.push("year");
    }
    if !table.is_pdf {
        // Excel turns some dates of a text into real ones, with day and month the wrong way round.
        let is_real = |r: &&Raw| r.date.len() == 10 && r.date.as_bytes()[4] == b'-';
        let is_text = |r: &&Raw| r.date.contains('/') || r.date.contains('.');
        if let Some(text) = raws
            .iter()
            .find(is_text)
            .filter(|_| raws.iter().any(|r| is_real(&r)))
        {
            if raws
                .iter()
                .filter(is_real)
                .all(|r| r.date[8..].parse::<u32>().is_ok_and(|d| d <= 12))
            {
                return problem(
                    "mixed_dates",
                    format!(
                        "Some dates are real dates and others are text, like in {}, so day and month can be the wrong way round. Download the file again, as CSV or PDF.",
                        where_is(grid.lines[text.at].0)
                    ),
                );
            }
        }
    }
    if !matches!(readings.as_slice(), [(_, a), (_, b)] if a.dates == b.dates) {
        out.used.day_first = Some(reading.0);
    }
    out.period = reading.1.period.clone();
    for (raw, date) in raws.iter_mut().zip(&reading.1.dates) {
        raw.row.date = date.clone();
    }

    let around = balances::Around {
        lines: (first_row, last_row),
        days: raws
            .first()
            .zip(raws.last())
            .map_or(("", ""), |(a, b)| (&a.row.date, &b.row.date)),
    };
    let day = |text: &str| {
        // A day without a year is in one of the years of the payments.
        let (first, last) = around.days;
        let in_year = |of: &str| parse_date(&format!("{text} {}", of.get(..4)?), reading.0);
        let own =
            in_year(first).filter(|d| (first.min(last)..=first.max(last)).contains(&d.as_str()));
        parse_date(text, reading.0)
            .or(own)
            .or_else(|| in_year(last))
    };
    let (start, end) = balances::settle(&claims, &around, &day);
    let value = |i: Option<usize>| i.and_then(|i| claims[i].value);
    let (opening, closing) = (value(start), value(end));
    // Some card exports print money owed as a negative balance.
    out.opening = opening.map(|p| owned(p, is_card));
    out.closing = closing.map(|p| owned(p, is_card));
    // What a minus means where the file doesn't say it: all rows of a column together.
    let booked = |raws: &[Raw]| -> Vec<Raw> {
        let kept = raws.iter().filter(|r| !r.not_booked && !r.is_total);
        kept.cloned().collect()
    };
    let fits = |raws: &[Raw], opening: Option<i64>, closing: Option<i64>| {
        let kept = booked(raws);
        let verified = |rows: &[Row]| check_rows(opening, closing, rows).status == "verified";
        let kept: Vec<&Raw> = kept.iter().collect();
        in_order(&kept, choices, is_card, true, opening, &verified)
            .is_some_and(|(_, rows)| verified(&rows))
    };
    for (column, usual, back) in [(Debit, "out", "in"), (Credit, "in", "out")] {
        let count = |minus: bool| {
            let same = raws.iter().filter(|r| r.column == column && !r.is_total);
            same.filter(|r| (r.value < 0) == minus).count()
        };
        let (minus, plain) = (count(true), count(false));
        // A card prints a payment as a credit of -300.00.
        if minus == 0 || plain == 0 && (column == Debit || is_card) {
            continue;
        }
        let set = |raws: &mut Vec<Raw>, is_minus_back: bool| {
            for raw in raws.iter_mut().filter(|r| r.column == column) {
                let is_back = (raw.value < 0) == is_minus_back;
                raw.row.direction = Some(if is_back { back } else { usual });
            }
        };
        // A payment that came back, or a bank that prints money out with a minus.
        set(&mut raws, true);
        if !fits(&raws, out.opening, out.closing) {
            set(&mut raws, false);
            if !fits(&raws, out.opening, out.closing) {
                if minus >= plain {
                    let line = raws.iter().find(|r| r.column == column && r.value < 0);
                    let line = line.map_or(0, |r| r.at);
                    return problem(
                        "unclear_direction",
                        format!(
                            "This file doesn't say if the payment on {} is money in or money out.",
                            where_is(grid.lines[line].0)
                        ),
                    );
                }
                set(&mut raws, true);
            }
        }
    }
    // A card prints what is owed. Without words for it, it can also be what is left, and then
    // each reading of the amounts has a mirrored one that adds up as well.
    let words = words_around(table, &row_lines);
    let is_marked = |p: Option<Printed>| p.is_some_and(|p| p.1.is_some());
    let is_owed = !is_card
        || words.owed
        || raws.iter().any(|r| r.balance_marked)
        || is_marked(opening)
        || is_marked(closing);
    if choices.statement_is.is_none()
        && !choices.trying
        && words.card != words.bank
        && words.card != is_card
    {
        out.looks_like = Some(if words.card { "card" } else { "bank" });
        out.asks.push("accountType");
    }
    if is_card {
        let flip = |raws: &mut Vec<Raw>, out: &mut Statement| {
            for raw in raws.iter_mut().filter(|r| !r.balance_marked) {
                raw.row.balance = raw.row.balance.map(|b| -b);
            }
            if opening.is_some_and(|p| p.1.is_none()) {
                out.opening = out.opening.map(|b| -b);
            }
            if closing.is_some_and(|p| p.1.is_none()) {
                out.closing = out.closing.map(|b| -b);
            }
        };
        let is_said = choices.unsigned_is.is_some() && !is_owed
            || raws
                .iter()
                .all(|r| r.row.direction.is_some() || r.not_booked);
        if is_said && !fits(&raws, out.opening, out.closing) {
            flip(&mut raws, &mut out);
            if !fits(&raws, out.opening, out.closing) {
                flip(&mut raws, &mut out);
            }
        }
    }

    // The numbers below "Opening balance", "Debits", "Closing balance" are no payment.
    let is_value = |i: &usize| claims.iter().any(|c| c.value_line == grid.at[*i]);
    let (unreadable_at, unreadable): (Vec<usize>, Vec<String>) = unreadable_at
        .into_iter()
        .zip(unreadable)
        .filter(|(i, _)| !is_value(i))
        .unzip();
    // A row that can't be read only does no harm if the balances before and after it show that
    // nothing is missing, and it is the only one between them.
    let mut around: Vec<(Option<usize>, Option<usize>)> = Vec::new();
    let newest_first = raws.first().map(|r| &r.row.date) > raws.last().map(|r| &r.row.date);
    let known = [out.opening.is_some(), out.closing.is_some()];
    let [known_above, known_below] = if newest_first {
        [known[1], known[0]]
    } else {
        known
    };
    let has_balance = |r: &&Raw| r.row.balance.is_some() && !r.not_booked;
    for line in &unreadable_at {
        let above = raws
            .iter()
            .rfind(|r| r.at < *line && has_balance(r))
            .map(|r| r.at);
        let below = raws
            .iter()
            .find(|r| r.at > *line && has_balance(r))
            .map(|r| r.at);
        let is_known = (above.is_some() || known_above) && (below.is_some() || known_below);
        if !is_known || around.contains(&(above, below)) {
            return refuse_unreadable(&unreadable);
        }
        around.push((above, below));
    }

    if let Some(code) = file_currency {
        for raw in raws.iter_mut().filter(|r| r.foreign.is_none()) {
            let own = cell(&raw.row.cells, fields.get(&Currency)).to_uppercase();
            raw.foreign = (!own.contains(currency)).then(|| code.clone());
        }
    }

    // "Deposits" and "Withdrawals" above amounts that say nothing themselves.
    let says_nothing = |r: &&Raw| r.row.direction.is_none() && r.value > 0;
    if raws
        .iter()
        .any(|r| matches!(r.section, Some(Section::Money(_))))
        && raws
            .iter()
            .filter(|r| !r.not_booked)
            .all(|r| says_nothing(&r))
    {
        for raw in &mut raws {
            match raw.section {
                Some(Section::Money(direction)) => raw.row.direction = Some(direction),
                _ if raw.not_booked || raw.is_total => {}
                _ => {
                    let line = where_is(grid.lines[raw.at].0);
                    return problem("unclear_direction", format!("This file doesn't say if the payment on {line} is money in or money out."));
                }
            }
        }
    }

    // What belongs in the account. Where the balances add up, nobody has to be asked.
    let opening = out.opening;
    let mut kept: Vec<&Raw> = raws.iter().filter(|r| !r.not_booked).collect();
    // "Current balance" can be that of the end. It is, if it fits.
    let owned = |claim: &balances::Claim| claim.value.map(|v| owned(v, is_card));
    let closing = out.closing.or_else(|| {
        let now = claims
            .iter()
            .filter(|c| [Role::Now, Role::Bare].contains(&c.role));
        now.filter_map(owned).find(|closing| {
            let fits =
                |rows: &[Row]| check_rows(opening, Some(*closing), rows).status == "verified";
            opening.is_some()
                && in_order(&kept, choices, is_card, is_owed, opening, &fits)
                    .is_some_and(|(_, rows)| fits(&rows))
        })
    });
    out.closing = closing;
    let verified = |rows: &[Row]| check_rows(opening, closing, rows).status == "verified";
    in_time(started)?;
    let result = |raws: &[&Raw]| in_order(raws, choices, is_card, is_owed, opening, &verified);
    let adds_up = |raws: &[&Raw]| result(raws).map(|r| r.1).filter(|rows| verified(rows));
    // Not only a row that no balance covers: these don't fit.
    let contradicts = |raws: &[&Raw]| {
        result(raws).is_some_and(|(_, rows)| check_rows(opening, closing, &rows).status == "held")
    };
    // The balances show that the doubtful ones belong in the account.
    let proves = |raws: &[&Raw], doubtful: &dyn Fn(&Raw) -> bool| {
        adds_up(raws).is_some_and(|rows| covers(opening, &rows, raws, doubtful))
    };
    // The others add up without the doubtful ones, with a balance above and below each of them.
    let goes_without = |all: &[&Raw], rest: &[&Raw]| {
        contradicts(all)
            && adds_up(rest).is_some_and(|rows| leaves_out(opening, closing, &rows, all))
    };
    let left_out = |cancelled: bool| {
        let rows = raws.iter().filter(|r| r.not_booked);
        rows.filter(|r| r.is_cancelled == cancelled).count()
    };
    out.pending = pending_lines.len() + left_out(false);
    if left_out(true) > 0 {
        let cancelled = count(left_out(true), "cancelled payment");
        out.notes.push(format!("{cancelled} left out."));
    }
    if kept.is_empty() {
        return problem("no_rows", ONLY_PENDING);
    }
    let page = |r: &&Raw| r.row.page;
    if !table.is_pdf
        && kept.iter().map(page).min() != kept.iter().map(page).max()
        && adds_up(&kept).is_none()
    {
        return problem(
            "several_sheets",
            "This file has more than one sheet with payments, and they don't follow each other. Save each sheet as its own file.",
        );
    }
    // Balances only settle this if some payments, and so the balances, are in the account's currency.
    let is_mixed = kept.iter().any(|r| r.foreign.is_none());
    if kept.iter().any(|r| r.foreign.is_some())
        && !(is_mixed && proves(&kept, &|r| r.foreign.is_some()))
    {
        let mut count: BTreeMap<&str, usize> = BTreeMap::new();
        for code in kept.iter().filter_map(|r| r.foreign.as_deref()) {
            *count.entry(code).or_default() += 1;
        }
        let one = |(code, n): (&str, usize)| {
            format!("{code} ({n} payment{})", if n == 1 { "" } else { "s" })
        };
        out.other_currencies = count.into_iter().map(one).collect();
        match choices.other_currency.as_deref() {
            Some("same") => {}
            Some("skip") if !is_mixed => {
                return problem(
                    "no_rows",
                    format!(
                        "Nothing is left to import: this file is in {}.",
                        out.other_currencies.join(", ")
                    ),
                )
            }
            Some("skip") => {
                out.currencies_skipped = true;
                kept.retain(|r| r.foreign.is_none());
            }
            _ if !is_mixed && !choices.trying => {
                let codes: Vec<&str> = out
                    .other_currencies
                    .iter()
                    .filter_map(|c| c.split(' ').next())
                    .collect();
                let codes = codes.join(" and ");
                return problem(
                    "wrong_currency",
                    format!("This statement is in {codes}, but this account is in {currency}. Choose or add an account in {codes}."),
                );
            }
            _ => out.asks.push("otherCurrency"),
        }
    }
    // "Total" with the sum of what stands above it.
    let mut above = [Debit, Credit, Amount].map(|f| (f, 0));
    kept.retain(|r| {
        let sum = above.iter_mut().find(|a| a.0 == r.column);
        match sum {
            Some((_, sum)) if r.is_total => !(is_sum_only(&r.row.description) && *sum == r.value),
            Some((_, sum)) => {
                *sum += r.value;
                true
            }
            None => true,
        }
    });
    if kept.iter().any(|r| r.is_total) && !proves(&kept, &|r| r.is_total) {
        let rest: Vec<&Raw> = kept.iter().copied().filter(|r| !r.is_total).collect();
        if goes_without(&kept, &rest) {
            let others: Vec<&&Raw> = kept.iter().filter(|r| r.elsewhere).collect();
            if let Some(first) = others.first() {
                out.notes.push(format!(
                    "{} left out: {} in a second table, from {} on.",
                    count(others.len(), "payment"),
                    if others.len() == 1 {
                        "it is"
                    } else {
                        "they are"
                    },
                    where_is(grid.lines[first.at].0)
                ));
            }
            kept = rest;
        } else {
            let totals = kept.iter().filter(|r| r.is_total);
            out.total_rows = totals.map(|r| r.row.clone()).collect();
            match choices.total_rows.as_deref() {
                Some("import") => {}
                Some("skip") => kept = rest,
                _ => out.asks.push("totalRows"),
            }
        }
    }
    if kept.iter().any(|r| r.taken_back) && !proves(&kept, &|r| r.taken_back) {
        let rest: Vec<&Raw> = kept.iter().copied().filter(|r| !r.taken_back).collect();
        if goes_without(&kept, &rest) {
            kept = rest;
        } else {
            out.taken_back = kept
                .iter()
                .filter(|r| r.taken_back)
                .map(|r| r.row.clone())
                .collect();
            match choices.taken_back.as_deref() {
                Some("import") => {}
                Some("skip") => kept = rest,
                _ => out.asks.push("takenBack"),
            }
        }
    }
    if kept.is_empty() {
        return problem("no_rows", "There are no payments in this file.");
    }

    in_time(started)?;
    match result(&kept) {
        Some((side, rows)) => {
            out.used.unsigned_is = side.or(out.used.unsigned_is);
            if !unreadable.is_empty() && !verified(&rows) {
                return refuse_unreadable(&unreadable);
            }
            let found = check_rows(opening, closing, &rows);
            // The first payment is above all balances, unless there is one at the start.
            let is_first = |r: &Raw| rows.first().is_some_and(|f| f.position == r.row.position);
            let is_shown =
                |r: &&&Raw| found.status == "verified" && (opening.is_some() || !is_first(r));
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
            // Two columns printed so close to each other that they were read as one.
            let is_glued = |i: &usize| {
                let amounts = |r: &&Raw| {
                    let cell = cell(&r.row.cells, Some(i));
                    let words = cell.split_whitespace();
                    let is_money = |w: &&str| w.contains(['.', ',']) && is_amount(w) && !is_date(w);
                    words.filter(is_money).count()
                };
                kept.iter().any(|r| amounts(r) > 1)
            };
            if table.is_pdf
                && found.status != "verified"
                && !choices.trying
                && out.unused_columns.iter().any(is_glued)
            {
                return problem("unknown_layout", cant_read(table));
            }
            // Every balance around the payments is one that they lead to, or it isn't understood.
            let mut known: Vec<i64> = found.opening.into_iter().collect();
            for row in &rows {
                let before = known.last().copied().unwrap_or(0);
                known.push(before + net(row.amount, row.direction).unwrap_or(0));
            }
            let is_known = |v: i64| known.iter().any(|k| k.abs() == v.abs());
            let ends_proven = opening.is_some() && closing.is_some() && found.status == "verified";
            let unclear = claims.iter().find(|c| {
                let fits = c.value.is_some_and(|v| is_known(v.0));
                let matters = match c.role {
                    Role::Now | Role::Dated | Role::Bare | Role::Unclear => !ends_proven,
                    // Another start or end than the one that was used.
                    Role::Start | Role::End | Role::Brought | Role::Carried => true,
                };
                matters && !fits
            });
            if let Some(claim) = unclear.filter(|_| found.status != "held") {
                out.unclear_balance = true;
                out.notes.push(format!(
                    "zanto doesn't understand this balance in the file: \"{}\".",
                    claim.text
                ));
            }
            let used: Vec<usize> = raws
                .iter()
                .flat_map(|r| r.first..=r.at)
                .chain(pending_lines.iter().copied())
                .chain(empty.iter().copied())
                .chain(unreadable_at.iter().copied())
                .map(|n| grid.at[n])
                .chain(claims.iter().flat_map(|c| [c.line, c.value_line]))
                .chain((0..table.lines.len()).filter(|i| grid.is_header[*i]))
                .collect();
            let unread = unread(table, used, &found, &rows, &raws, decimals, separator);
            let is_paid = |i: &usize| {
                let cells = &table.lines[*i].cells;
                cells.iter().any(|c| dates_begin(&c.text))
            };
            let unread: Vec<usize> = match ends_proven {
                true => unread.into_iter().filter(is_paid).collect(),
                false => unread,
            };
            let is_missed = |i: &usize| is_paid(i) && sections[*i] != Some(Section::Other);
            if (found.status == "held" || !choices.trying && !ends_proven)
                && unread.iter().any(is_missed)
            {
                let lines = unread
                    .iter()
                    .filter(|i| is_missed(i))
                    .map(|i| &table.lines[*i]);
                let lines: Vec<String> = lines
                    .map(|l| format!("{}: \"{}\"", where_is(l), text_of(l)))
                    .collect();
                return refuse_unreadable(&lines);
            }
            if !unread.is_empty() && !choices.trying && found.status != "held" {
                out.unclear_balance |= !ends_proven;
                let lines = unread
                    .iter()
                    .take(3)
                    .map(|i| format!("\"{}\"", text_of(&table.lines[*i])));
                let more = if unread.len() > 3 { ", …" } else { "" };
                out.notes.push(format!(
                    "zanto didn't read {}: {}{more}.",
                    count(unread.len(), "line"),
                    lines.collect::<Vec<_>>().join(", ")
                ));
            }
            // Amounts without a sign, and one answer for all of them is wrong.
            let is_plain = |r: &&Raw| r.row.direction.is_none() && r.value > 0;
            let is_one_wrong = found.status == "held" && choices.unsigned_is.is_some();
            // Without a start nothing shows the first one, which the others could be turned round with.
            if (is_one_wrong || !is_owed && opening.is_none())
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
            if opening.is_none() && found.status == "verified" {
                let start = claims
                    .iter()
                    .filter(|c| c.role != Role::Now)
                    .filter_map(owned);
                out.opening = start.into_iter().find(|v| found.opening == Some(*v));
            }
            if found.status != "verified"
                && !choices.trying
                && out.asks.is_empty()
                && !choices.columns.contains_key(&Date)
            {
                let unclear = columns::unclear(&grid.columns, &out.unused_columns, &kept, &money);
                if !unclear.is_empty() {
                    out.asks.push("columns");
                }
            }
            if is_name_unsure {
                out.notes.push(INCOMPLETE_NAMES.to_string());
            }
            let left_out = empty.iter().chain(&unreadable_at).copied();
            let is_dated = |i: &usize| is_date(cell(&grid.lines[*i].1, fields.get(&Date)));
            // "13/09/2026, 10:12  My bank": a browser prints this above and below each page.
            let is_edge = |i: usize| {
                let page = |i: usize| table.lines.get(i).map(|l| l.page);
                table.is_pdf && (i == 0 || page(i - 1) != page(i) || page(i + 1) != page(i))
            };
            let left_out = left_out.filter(|i| !is_edge(grid.at[*i]));
            let left_out: Vec<usize> = left_out.filter(is_dated).collect();
            if !left_out.is_empty() {
                let names: Vec<String> = left_out
                    .iter()
                    .take(3)
                    .map(|i| {
                        let cells = &grid.lines[*i].1;
                        let name = cell(cells, fields.get(&Description));
                        cut(
                            if name.is_empty() {
                                cell(cells, fields.get(&Date))
                            } else {
                                name
                            },
                            60,
                        )
                    })
                    .collect();
                let more = if left_out.len() > 3 { ", …" } else { "" };
                out.notes.push(format!(
                    "{} without an amount left out: {}{more}.",
                    count(left_out.len(), "line"),
                    names.join(", ")
                ));
            }
            if out.asks.is_empty() {
                out.rows = rows;
            }
        }
        None => {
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
            let is_hidden = opening.is_none() && has_balance && kept.iter().all(is_plain);
            let asked = oldest.filter(|_| is_hidden);
            let asked = asked.or(plain.max_by_key(|r| r.value));
            out.unsigned_row = asked.map(|r| r.row.clone());
            for raw in kept
                .iter()
                .filter(|r| r.row.direction.is_none() && r.unclear_type)
            {
                let kind = cell(&raw.row.cells, fields.get(&Mark)).to_string();
                if out.kinds.iter().all(|k| !k.0.eq_ignore_ascii_case(&kind)) {
                    out.kinds.push((kind, raw.row.clone()));
                }
            }
            let has_kinds = !out.kinds.is_empty() && kept.iter().all(|r| r.value > 0);
            out.asks
                .push(if has_kinds { "kinds" } else { "unsignedIs" });
        }
    }
    Ok(out)
}

fn text_of(line: &Line) -> String {
    let cells: Vec<&str> = line.cells.iter().map(|c| c.text.trim()).collect();
    cut(cells.join(" ").trim(), 80)
}

/// 2 in "6.11", which is a date in other places.
fn fraction_len(text: &str, separator: char) -> usize {
    let fraction = text.rsplit_once(separator).map_or("", |(_, f)| f);
    if text.matches(['.', '/', '-']).count() == 1 {
        fraction.len()
    } else {
        0
    }
}

fn dates_begin(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().take(3).collect();
    (1..=words.len()).any(|n| is_date(&words[..n].join(" ")))
}

/// Words for an amount that is no payment and no balance.
const NO_PAYMENT: &[&str] = &[
    "limit",
    "minimum",
    "available",
    "average",
    "points",
    "reward",
    "rewards",
    "interest",
    "rate",
    "apr",
    "aer",
    "ear",
    "fee",
    "fees",
    "overdraft",
    "tax",
    "credit line",
];

/// The lines with an amount of money that nothing explains. Whatever isn't a payment, a balance,
/// or a sum of them ends here, wherever in the file it stands. Text alone is no amount.
fn unread(
    table: &Table,
    mut used: Vec<usize>,
    found: &Check,
    rows: &[Row],
    raws: &[Raw],
    decimals: u32,
    separator: char,
) -> Vec<usize> {
    used.sort_unstable();
    let mut known: std::collections::HashSet<i64> = [0].into();
    // A table of daily balances goes by day, the payments can go by section.
    let mut by_day: Vec<&Row> = rows.iter().collect();
    by_day.sort_by(|a, b| a.date.cmp(&b.date));
    let mut daily = found.opening;
    for row in by_day {
        daily = daily.map(|d| d + net(row.amount, row.direction).unwrap_or(0));
        known.extend(daily.map(i64::abs));
    }
    let mut running = found.opening;
    known.extend(running.map(i64::abs));
    // Also of rows that were left out.
    known.extend(raws.iter().filter_map(|r| r.row.balance.map(i64::abs)));
    let (mut paid_in, mut paid_out) = (0, 0);
    for row in rows {
        let net = net(row.amount, row.direction).unwrap_or(0);
        if net > 0 {
            paid_in += net;
        } else {
            paid_out -= net;
        }
        running = running.map(|r| r + net);
        known.extend(running.map(i64::abs));
    }
    known.extend([
        paid_in,
        paid_out,
        (paid_in - paid_out).abs(),
        paid_in + paid_out,
    ]);
    let read = |c: &Cell| {
        let text = printed(&c.text);
        let value = parse_amount(text, decimals, separator).ok()?;
        let has_cents = decimals == 0 || table.typed_numbers || text.contains(separator);
        let is_day =
            is_date(text) && !(decimals > 0 && fraction_len(text, separator) == decimals as usize);
        (has_cents && !is_day).then_some(value.abs())
    };
    let label = |l: &Line| {
        let words = l.cells.iter();
        let words = words.filter(|c| read(c).is_none() && !is_date(&c.text));
        words
            .map(|c| c.text.to_lowercase())
            .collect::<Vec<_>>()
            .join(" ")
    };
    let is_other = |text: &str| {
        text.contains('%')
            || text
                .split(|c: char| !c.is_alphanumeric())
                .any(|w| NO_PAYMENT.contains(&w))
    };
    (0..table.lines.len())
        .filter(|i| used.binary_search(i).is_err())
        .filter(|i| {
            let line = &table.lines[*i];
            let mut values = line.cells.iter().filter_map(read).peekable();
            if values.peek().is_none() || values.all(|v| known.contains(&v)) {
                return false;
            }
            let own = label(line);
            // The words can stand above the numbers.
            let above = i.checked_sub(1).map(|a| label(&table.lines[a]));
            let is_box = own.is_empty() && above.is_some_and(|a| is_other(&a));
            let is_dated = line.cells.iter().any(|c| dates_begin(&c.text));
            !is_box && (is_dated || !is_other(&own) || balances::names_end(&own))
        })
        .collect()
}

/// "1 line", "3 lines".
fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// Finds a second account in a PDF, from what is printed around the payments.
#[derive(Default)]
struct Accounts {
    /// The last digits printed after each label.
    now: BTreeMap<&'static str, String>,
    /// The same, for the payments so far.
    used: BTreeMap<&'static str, String>,
    openings: Vec<i64>,
    last_closing: Option<i64>,
    /// An opening balance that follows from nothing before it.
    new_start: bool,
    any_payment: bool,
    several: bool,
}

impl Accounts {
    fn payment(&mut self) {
        self.any_payment = true;
        self.several |= self.new_start;
        for (label, number) in &self.now {
            let used = self.used.entry(label).or_insert_with(|| number.clone());
            self.several |= used != number;
        }
    }

    fn line(&mut self, text: &str, opens: Option<Printed>, closes: Option<Printed>) {
        const LABELS: [&str; 7] = [
            "account number",
            "account no",
            "a/c no",
            "card number",
            "card no",
            "card ending in",
            "iban",
        ];
        let text = text.to_lowercase();
        // "Account,Savings" in a CSV.
        if let Some(name) = text.strip_prefix("account ").filter(|n| !n.contains(' ')) {
            self.now.insert("account", name.to_string());
        }
        for label in LABELS {
            let Some((_, rest)) = text.split_once(label) else {
                continue;
            };
            let is_part = |word: &&str| {
                word.contains(|c: char| c.is_ascii_digit() || c == '*' || c == 'x')
                    && !word.contains(['/', '.', ','])
            };
            let number: String = rest
                .trim_start_matches(['.', ':', '#', ' '])
                .split_whitespace()
                .take_while(is_part)
                .flat_map(str::chars)
                .filter(char::is_ascii_digit)
                .collect();
            if number.len() >= 3 {
                self.now
                    .insert(label, number[number.len().saturating_sub(4)..].to_string());
            }
        }
        if let Some((opening, _)) = opens {
            let follows = self.openings.contains(&opening) || self.last_closing == Some(opening);
            self.new_start = self.any_payment && self.last_closing.is_some() && !follows;
            self.openings.push(opening);
        }
        if let Some((closing, _)) = closes {
            self.last_closing = Some(closing);
        }
    }
}

/// A column that says which account each payment belongs to.
fn names_several_accounts(columns: &[String], raws: &[Raw]) -> bool {
    columns.iter().enumerate().any(|(i, name)| {
        let words: Vec<String> = name
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .collect();
        let is_account = match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            ["account"] => true,
            ["account", kind] => ["number", "no", "name", "id", "type"].contains(&kind),
            _ => false,
        };
        let mut values: Vec<&str> = raws.iter().map(|r| cell(&r.row.cells, Some(&i))).collect();
        values.sort_unstable();
        values.dedup();
        is_account && values.iter().filter(|v| !v.is_empty()).count() > 1
    })
}

/// What the words around the payments say about the statement.
struct Words {
    /// It prints what is owed.
    owed: bool,
    card: bool,
    bank: bool,
}

fn words_around(table: &Table, row_lines: &[usize]) -> Words {
    const CARD: [&str; 8] = [
        "minimum payment",
        "minimum amount due",
        "payment due",
        "total dues",
        "total amount due",
        "credit limit",
        "credit card statement",
        "available credit",
    ];
    const OWED: [&str; 8] = [
        "billing cycle",
        "purchases",
        "cash advances",
        "you owe",
        "owed",
        "owing",
        "new charges",
        "statement balance",
    ];
    const BANK: [&str; 5] = [
        "current account",
        "checking",
        "savings account",
        "overdraft",
        "sort code",
    ];
    let lines = table.lines.iter().enumerate();
    let around = lines.filter(|(i, _)| row_lines.binary_search(i).is_err());
    let text: Vec<String> = around.map(|(_, l)| text_of(l).to_lowercase()).collect();
    let any = |words: &[&str]| text.iter().any(|t| words.iter().any(|w| t.contains(w)));
    let card = any(&CARD);
    Words {
        owed: card || any(&OWED),
        card,
        bank: any(&BANK),
    }
}

type Rows = Vec<Row>;

/// Balances say nothing about the rows up to the first one, if the opening balance is unknown.
/// So they settle no doubt there.
fn covers(
    opening: Option<i64>,
    rows: &[Row],
    raws: &[&Raw],
    doubtful: &dyn Fn(&Raw) -> bool,
) -> bool {
    let first = rows.iter().position(|r| r.balance.is_some());
    let unknown = &rows[..first.map_or(rows.len(), |i| i + 1)];
    opening.is_some()
        || !raws
            .iter()
            .any(|raw| doubtful(raw) && unknown.iter().any(|r| r.position == raw.row.position))
}

/// Nothing but the balances above and below a line proves that it isn't a payment, or its own
/// balance, if it is the one above it once more.
/// The same goes for a row of another table whose balance follows from nothing here.
fn leaves_out(opening: Option<i64>, closing: Option<i64>, rest: &[Row], all: &[&Raw]) -> bool {
    let (first, last) = match rest {
        [first, .., last] => (first.position, last.position),
        _ => return opening.is_some() && closing.is_some(),
    };
    let (above, below) = match first > last {
        true => (closing, opening),
        false => (opening, closing),
    };
    let printed = || rest.iter().filter(|r| r.balance.is_some());
    all.iter()
        .map(|raw| (&raw.row, raw.elsewhere))
        .filter(|(row, _)| rest.iter().all(|r| r.position != row.position))
        .all(|(row, elsewhere)| {
            let before = printed().filter(|r| r.position < row.position);
            let last = before.max_by_key(|r| r.position);
            let is_same = row.balance.is_some() && last.is_some_and(|r| r.balance == row.balance);
            is_same
                || elsewhere && row.balance.is_some()
                || (above.is_some() || last.is_some())
                    && (below.is_some() || printed().any(|r| r.position > row.position))
        })
}

/// The rows from old to new, each with its direction, and the direction that an amount
/// without a sign has. `None`: the file doesn't say if money came in or went out.
fn in_order(
    raws: &[&Raw],
    choices: &Choices,
    is_card: bool,
    is_owed: bool,
    opening: Option<i64>,
    verified: &dyn Fn(&[Row]) -> bool,
) -> Option<(Option<String>, Rows)> {
    let (first, last) = (&raws.first()?.row.date, &raws.last()?.row.date);
    let turned: Vec<&Raw> = raws.iter().rev().copied().collect();
    // The order within a day can be the other way round. Only the balances tell.
    let (mut usual, mut other) = (raws.to_vec(), turned);
    if first > last {
        std::mem::swap(&mut usual, &mut other);
    }
    other.sort_by(|a, b| a.row.date.cmp(&b.row.date));
    let fees = raws.iter().any(|r| r.fee.is_some());
    let mut best = None;
    for order in [usual, other] {
        // The amount can already contain the fee.
        let tried = match (fees, choices.fee_inside) {
            (true, None) => vec![true, false],
            (_, inside) => vec![inside != Some(true)],
        };
        for with_fees in tried {
            let unsigned_is = choices.unsigned_is.as_deref();
            let found = directions(
                &order,
                unsigned_is,
                is_card,
                is_owed,
                opening,
                with_fees,
                verified,
            );
            if found.as_ref().is_some_and(|(_, rows)| verified(rows)) {
                return found;
            }
            // Nor can one that the balances contradict be the best.
            let is_wrong =
                |f: &(Option<String>, Rows)| check_rows(opening, None, &f.1).status == "held";
            if best.as_ref().is_none_or(is_wrong) && !found.as_ref().is_some_and(is_wrong) {
                best = found.or(best);
            } else {
                best = best.or(found);
            }
        }
    }
    best
}

fn directions(
    raws: &[&Raw],
    unsigned_is: Option<&str>,
    is_card: bool,
    is_owed: bool,
    opening: Option<i64>,
    with_fees: bool,
    verified: &dyn Fn(&[Row]) -> bool,
) -> Option<(Option<String>, Rows)> {
    let rows = |direction: &dyn Fn(&Raw) -> Option<&'static str>| -> Rows {
        raws.iter()
            .flat_map(|r| r.rows(direction(r), with_fees))
            .collect()
    };
    let signed = |r: &Raw, side: &str| match (side == "in") == (r.value > 0) {
        true => "in",
        false => "out",
    };
    let by_sign = |side: &str| {
        (
            Some(side.to_string()),
            rows(&|r| r.row.direction.or_else(|| Some(signed(r, side)))),
        )
    };

    // A minus and "credit" in one row.
    let marked: Vec<&&Raw> = raws
        .iter()
        .filter(|r| r.column == Amount && r.row.direction.is_some())
        .collect();
    let as_bank = marked
        .iter()
        .all(|r| r.row.direction == Some(signed(r, "in")));
    let as_card = is_card
        && marked
            .iter()
            .all(|r| r.row.direction == Some(signed(r, "out")));
    if marked.iter().any(|r| r.value < 0) && !as_bank && !as_card {
        let by_mark = rows(&|r| r.row.direction);
        let usual = if is_card { "out" } else { "in" };
        let against = |r: &Raw| r.column == Amount && r.row.direction != Some(signed(r, usual));
        let settles = |rows: &Rows| verified(rows) && covers(opening, rows, raws, &against);
        if settles(&by_mark) {
            return Some((None, by_mark));
        }
        let ignoring_marks = |side: &str| {
            (
                Some(side.to_string()),
                rows(&|r| match r.column {
                    Amount => Some(signed(r, side)),
                    _ => r.row.direction,
                }),
            )
        };
        return match unsigned_is {
            Some(side) => Some(ignoring_marks(side)),
            None => ["in", "out"]
                .map(ignoring_marks)
                .into_iter()
                .find(|(_, rows)| settles(rows)),
        };
    }

    let unmarked: Vec<&&Raw> = raws.iter().filter(|r| r.row.direction.is_none()).collect();
    let has = |d| raws.iter().any(|r| r.row.direction == Some(d));
    let negative = unmarked.iter().any(|r| r.value < 0);
    if unmarked.is_empty() {
        return Some((None, rows(&|r| r.row.direction)));
    }
    // "Refund", "Fee": one answer for all of them would be wrong for some.
    let has_balances = raws.iter().all(|r| r.row.balance.is_some());
    let signs = raws.iter().any(|r| r.column == Amount && r.value < 0);
    if !signs && unmarked.iter().any(|r| r.unclear_type) && !(is_owed && has_balances) {
        return None;
    }
    // Rows with a minus show what an amount without one means.
    let shown = [("in", as_bank), ("out", as_card)];
    let shown = match (shown, marked.is_empty()) {
        ([(side, true), (_, false)] | [(_, false), (side, true)], false) if signs => Some(side),
        _ => None,
    };
    let guess = !unmarked.iter().any(|r| r.unclear_type);
    let side = if let Some(side) = unsigned_is.or(shown) {
        side
    } else if negative && !is_card {
        "in"
    } else if negative {
        if !is_owed {
            return None;
        }
        // Banks disagree on what a minus means on a card.
        let fits: Vec<&'static str> = ["out", "in"]
            .into_iter()
            .filter(|side| verified(&by_sign(side).1))
            .collect();
        match fits.as_slice() {
            [side] => *side,
            _ => return None,
        }
    } else if guess && has("in") && !has("out")
        || is_card
            && is_owed
            && (opening.is_some() || raws.iter().all(|r| r.row.balance.is_none()))
            && verified(&by_sign("out").1)
    {
        "out"
    } else if guess && has("out") && !has("in") {
        "in"
    } else if has_balances && is_owed {
        let mut before = opening;
        let found = raws.iter().flat_map(|r| {
            let change = before
                .zip(r.row.balance)
                .map(|(a, b)| if b > a { "in" } else { "out" });
            before = r.row.balance;
            r.rows(r.row.direction.or(change), with_fees)
        });
        return Some((None, found.collect()));
    } else {
        return None;
    };
    Some(by_sign(side))
}

pub(super) fn check_rows(opening: Option<i64>, closing: Option<i64>, rows: &[Row]) -> Check {
    let nets: Vec<_> = rows
        .iter()
        .map(|r| (net(r.amount, r.direction), r.balance))
        .collect();
    check(opening, closing, &nets)
}

struct Reading {
    dates: Vec<String>,
    period: Option<(String, String)>,
    /// All dates are inside the printed period (or none is printed).
    in_period: bool,
    needs_year: bool,
}

/// Read all dates one way, or `None` if one of them doesn't fit.
fn read_dates(
    raws: &[Raw],
    day_first: bool,
    period: Option<&(String, String)>,
    statement_date: Option<&str>,
    year: Option<i64>,
) -> Option<Reading> {
    let read: Vec<(String, bool)> = raws
        .iter()
        .map(|r| date_with_year(&r.date, day_first))
        .collect::<Option<_>>()?;
    let booked = |dates: &[String], fits: &dyn Fn(&String) -> bool| {
        dates.iter().zip(raws).all(|(d, r)| r.not_booked || fits(d))
    };
    let printed = period;
    let period = printed
        .and_then(|(a, b)| Some((parse_date(a, day_first)?, parse_date(b, day_first)?)))
        .filter(|(a, b)| a <= b);
    let end = period
        .as_ref()
        .map(|p| p.1.clone())
        .or_else(|| parse_date(statement_date?, day_first));
    let has_year = read.iter().all(|(_, full)| *full);
    // shortcut: a statement without years covers less than a year.
    let with_years = |newest: &str, year: i64| -> Option<Vec<String>> {
        read.iter()
            .map(|(date, full)| match full {
                true => Some(date.clone()),
                false => parse_date(
                    &format!(
                        "{:04}{}",
                        if date[5..] > *newest { year - 1 } else { year },
                        &date[4..]
                    ),
                    true,
                ),
            })
            .collect()
    };
    let dates = match (&end, year) {
        (Some(end), None) => with_years(&end[5..], end[..4].parse().ok()?)?,
        (_, Some(year)) if !has_year => {
            // The newest row is the first or the last: whichever gives the shorter statement.
            let days = |d: &String| {
                d[..4].parse::<i64>().unwrap_or(0) * 372
                    + d[5..7].parse::<i64>().unwrap_or(0) * 31
                    + d[8..].parse::<i64>().unwrap_or(0)
            };
            [read.last()?, read.first()?]
                .into_iter()
                .filter_map(|(date, _)| with_years(&date[5..], year))
                .min_by_key(|dates| {
                    dates.iter().map(days).max().unwrap_or(0)
                        - dates.iter().map(days).min().unwrap_or(0)
                })?
        }
        _ => read.iter().map(|(date, _)| date.clone()).collect(),
    };
    // Card purchases can be a few weeks older than the statement.
    let in_period = match &period {
        Some((a, b)) => booked(&dates, &|d| d <= b && month_before(a) <= *d),
        None => printed.is_none(),
    };
    // A statement covers three months at most, and a card's purchases can be older.
    let end = end.map(|end| (1..=4).fold(end, |day, _| month_before(&day)));
    let year_fits = match &end {
        Some(oldest) => in_period && (period.is_some() || booked(&dates, &|d| d >= oldest)),
        None => false,
    };
    Some(Reading {
        dates,
        period: period.filter(|_| in_period),
        in_period,
        needs_year: !has_year && !year_fits && year.is_none(),
    })
}

/// The same day a month earlier. Only for comparing: it may not be a real date.
fn month_before(date: &str) -> String {
    match (date[..4].parse::<i64>(), date[5..7].parse::<i64>()) {
        (Ok(y), Ok(1)) => format!("{:04}-12{}", y - 1, &date[7..]),
        (Ok(y), Ok(m)) => format!("{y:04}-{:02}{}", m - 1, &date[7..]),
        _ => date.to_string(),
    }
}

#[cfg(test)]
#[path = "statement_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "statement_random_tests.rs"]
mod random_tests;
