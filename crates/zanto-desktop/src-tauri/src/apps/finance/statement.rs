//! Reading a bank or card statement: find the table, decide how its dates and
//! amounts are written, and check the balances. No storage and no AI.
//!
//! Amounts are minor units. Balances are always "what the user owns", so a card's
//! printed balance (money owed) is negated while reading.

use super::money::{decimal_separator, parse_amount, parse_date};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zanto_core::tools::docs::parse_table::{Cell, Line, Table};

const MAX_ROWS: usize = 5000;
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
}
use Field::*;

const MONEY: [Field; 4] = [Debit, Credit, Amount, Balance];

/// What the file may not settle by itself. Filled by the user or a remembered layout;
/// what the file does settle wins, except for `columns` and `unsigned_is`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Choices {
    /// Column number of each field. Empty: use the header.
    pub(super) columns: BTreeMap<Field, usize>,
    pub(super) day_first: Option<bool>,
    pub(super) decimal: Option<char>,
    /// Direction of an amount without a minus sign: `in` or `out`.
    pub(super) unsigned_is: Option<String>,
    /// Year of the last row, for dates like "03 DEC".
    #[serde(skip_serializing)]
    pub(super) year: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Row {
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

#[derive(Debug)]
pub(super) struct Statement {
    pub(super) columns: Vec<String>,
    pub(super) sample: Vec<Vec<String>>,
    /// Identifies files of the same layout.
    pub(super) fingerprint: String,
    /// Questions for the user, as `Choices` field names. If any, there are no rows.
    pub(super) asks: Vec<&'static str>,
    /// The choices this reading used.
    pub(super) used: Choices,
    /// Oldest first.
    pub(super) rows: Vec<Row>,
    pub(super) period: Option<(String, String)>,
    pub(super) opening: Option<i64>,
    pub(super) closing: Option<i64>,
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
    out.status = if checked && last_checked == rows.len() {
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
    ]
    .contains(&compact.as_str())
    {
        return Some(Mark);
    }
    let phrases = lower
        .replace("paid out", "debit")
        .replace("money out", "debit")
        .replace("paid in", "credit")
        .replace("money in", "credit");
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
            | "particulars" | "merchant" | "payee" | "remarks" | "memo" | "name" => Description,
            "reference" | "ref" | "cheque" | "chq" | "check" | "instrument" => Reference,
            "category" => Category,
            "debit" | "debits" | "withdrawal" | "withdrawals" | "dr" => Debit,
            "credit" | "credits" | "deposit" | "deposits" | "cr" => Credit,
            "balance" => Balance,
            "amount" | "amt" => Amount,
            "transaction" | "transactions" | "trans" | "tran" | "txn" => {
                transaction = true;
                continue;
            }
            "value" | "posting" | "posted" | "post" | "booking" | "effective" | "closing"
            | "running" | "available" | "in" | "of" | "the" | "no" | "number" | "id" | "rs" => {
                continue
            }
            // A currency code, like "Debit (AED)".
            w if w.len() == 3 && cell.contains(&w.to_uppercase()) => continue,
            _ => return None,
        };
        found = match (found, field) {
            (None, f) => Some(f),
            (Some(a), b) if a == b => found,
            (Some(a @ (Debit | Credit)), Amount) => Some(a),
            (Some(Amount), b @ (Debit | Credit)) => Some(b),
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
            let replaces = field == Date
                && fields
                    .get(&Date)
                    .is_some_and(|j: &usize| line.cells[*j].text.to_lowercase().contains("value"));
            if replaces {
                fields.insert(field, i);
            } else {
                fields.entry(field).or_insert(i);
            }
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
    if let Some(date) = parse_date(s, day_first) {
        return Some((date, true));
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
struct Align {
    /// The side on which amounts do.
    by: Edge,
    /// Text starts where its header starts. If not, the header is centred.
    text_left: bool,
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
        if ["CR", "DR"].contains(&cell.text.to_uppercase().as_str()) && !fields.contains_key(&Mark)
        {
            let nearest = || money_distance(cell, spans, fields, align.by).map(|(_, i)| i);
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
        let money = money_distance(cell, spans, fields, align.by).filter(|_| is_amount(&cell.text));
        let column = match (money, under) {
            (Some((m, i)), Some((u, _))) if m <= u + 0.5 * line.size => {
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
        put(column, &cell.text);
    }
    out
}

// ---- lines to rows ----

/// The table's lines, each with its cells in columns.
struct Grid<'a> {
    columns: Vec<String>,
    fields: BTreeMap<Field, usize>,
    fingerprint: String,
    lines: Vec<(&'a Line, Vec<String>)>,
    /// Index in `Table::lines` of each of `lines`.
    at: Vec<usize>,
    /// Index in `Table::lines` of the header and its repeats.
    headers: Vec<usize>,
}

/// Most lines a header is printed over ("Transaction" above "Date").
const HEADER_LINES: usize = 3;

/// Header lines below each other as one, joining the cells that share a column.
fn stacked(lines: &[Line]) -> Option<Line> {
    let close = |w: &[Line]| w[0].page == w[1].page && w[1].y - w[0].y <= 1.5 * w[1].size;
    if !lines.windows(2).all(close) {
        return None;
    }
    let mut out = lines.first()?.clone();
    for cell in lines[1..].iter().flat_map(|l| &l.cells) {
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

/// The header starting at line `i`, and how many lines it takes.
fn header_at(table: &Table, i: usize) -> Option<(usize, Line, BTreeMap<Field, usize>)> {
    let most = if table.is_pdf { HEADER_LINES } else { 1 };
    (1..=most)
        .filter_map(|n| {
            let line = stacked(table.lines.get(i..i + n)?)?;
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

fn grid<'a>(table: &'a Table, chosen: &BTreeMap<Field, usize>) -> Result<Grid<'a>, Problem> {
    let kind = if table.is_pdf { "pdf" } else { "table" };
    let header = (0..table.lines.len()).find_map(|i| {
        let (n, line, fields) = header_at(table, i)?;
        // Skip a summary box that only looks like a header.
        let followed = table.lines[i + n..].iter().take(20).any(|l| {
            l.cells
                .iter()
                .any(|c| is_date(&c.text) || c.text.split(' ').next().is_some_and(is_date))
        });
        followed.then_some((i, n, line, fields))
    });
    let height = header.as_ref().map_or(1, |h| h.1);

    let (start, columns, found, fingerprint, mut at_spans) = match &header {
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
                return problem("no_table", "no table with dates and amounts was found");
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
    let fields = if chosen.is_empty() {
        found
    } else {
        chosen.clone()
    };
    if fields.values().any(|i| *i >= columns.len()) {
        return problem("bad_choice", "a chosen column does not exist in this file");
    }

    // Repeated headers: skip them, and whatever a later page prints above its own.
    let repeats: Vec<(usize, Line)> = header.as_ref().map_or(Vec::new(), |(_, n, h, _)| {
        (start..table.lines.len())
            .filter_map(|i| Some((i, stacked(table.lines.get(i..i + n)?)?)))
            .filter(|(_, line)| same_header(line, h))
            .collect()
    });
    let mut headers: Vec<usize> = header
        .iter()
        .map(|h| h.0)
        .chain(repeats.iter().map(|r| r.0))
        .collect();
    headers = headers.into_iter().flat_map(|i| i..i + height).collect();
    let first_page = table
        .lines
        .get(start.saturating_sub(1))
        .map_or(1, |l| l.page);
    let body: Vec<usize> = (start..table.lines.len())
        .filter(|i| {
            let page = table.lines[*i].page;
            !headers.contains(i)
                && (page == first_page
                    || !repeats.iter().any(|(r, line)| r > i && line.page == page))
        })
        .collect();

    let by = [Edge::Right, Edge::Left, Edge::Middle]
        .into_iter()
        .map(|by| {
            let cost: f64 = body
                .iter()
                .flat_map(|i| &table.lines[*i].cells)
                .filter(|c| is_amount(&c.text))
                .filter_map(|c| money_distance(c, &at_spans, &fields, by))
                .map(|(d, _)| d.min(50.0))
                .sum();
            (cost, by)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(Edge::Right, |(_, by)| by);
    let mut starts: Vec<f64> = body
        .iter()
        .flat_map(|i| {
            table.lines[*i]
                .cells
                .iter()
                .map(|c| (c, table.lines[*i].size))
        })
        .filter(|(c, _)| !is_amount(&c.text))
        .map(|(c, size)| {
            at_spans
                .iter()
                .map(|s| (s.0 - c.x0).abs())
                .fold(f64::MAX, f64::min)
                / size
        })
        .collect();
    starts.sort_by(f64::total_cmp);
    let align = Align {
        by,
        text_left: starts
            .get(starts.len() / 2)
            .is_none_or(|middle| *middle < 1.0),
    };

    let mut lines = Vec::new();
    let mut next_repeat = repeats.iter().peekable();
    for &i in &body {
        while let Some(r) = next_repeat.next_if(|r| r.0 < i) {
            at_spans = spans(&r.1);
        }
        let line = &table.lines[i];
        let cells = if table.is_pdf {
            place(line, &at_spans, &fields, header.is_some(), &align)
        } else {
            line.cells.iter().map(|c| c.text.clone()).collect()
        };
        lines.push((line, cells));
    }
    Ok(Grid {
        columns,
        fields,
        fingerprint,
        lines,
        at: body,
        headers,
    })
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

fn starts_with_any(s: &str, starts: &[&str]) -> bool {
    let s = s.trim().to_lowercase();
    starts.iter().any(|p| s.starts_with(p))
}

const TOTALS: &[&str] = &["total", "sub total", "subtotal", "grand total"];
const OPENING: &[&str] = &[
    "opening balance",
    "previous balance",
    "starting balance",
    "beginning balance",
    "start balance",
];
const CLOSING: &[&str] = &[
    "closing balance",
    "new balance",
    "ending balance",
    "end balance",
];
const FORWARD_IN: &[&str] = &[
    "balance brought forward",
    "brought forward",
    "balance b/f",
    "b/f",
];
const FORWARD_OUT: &[&str] = &[
    "balance carried forward",
    "carried forward",
    "balance c/f",
    "c/f",
];

/// A money cell's value, `None` if nothing is printed.
fn money(cell: &str, decimals: u32, separator: char) -> Result<Option<i64>, String> {
    match printed(cell) {
        "" => Ok(None),
        text => parse_amount(text, decimals, separator).map(Some),
    }
}

/// What the user owns, from a balance as printed. A card prints money owed; CR then
/// means the bank owes the user.
fn owned((value, mark): Printed, is_card: bool) -> i64 {
    match mark {
        Some("in") if is_card => value.abs(),
        Some(_) if is_card => -value.abs(),
        _ if is_card => -value,
        _ => value,
    }
}

/// `in` or `out` if the text says CR or DR.
fn mark(text: &str) -> Option<&'static str> {
    text.split(|c: char| !c.is_alphabetic())
        .find_map(|w| match w.to_uppercase().as_str() {
            "CR" | "C" | "CREDIT" | "DEPOSIT" => Some("in"),
            "DR" | "D" | "DEBIT" | "WITHDRAWAL" => Some("out"),
            _ => None,
        })
}

/// Give each text line to the row it is printed closest to. Neighbours are joined
/// smallest gap first, and a group never holds two rows.
fn owners(lines: &[(&Line, Vec<String>)], kinds: &[Kind], is_pdf: bool) -> Vec<Option<usize>> {
    let mut group: Vec<usize> = (0..lines.len()).collect();
    let mut owner: Vec<Option<usize>> = kinds
        .iter()
        .enumerate()
        .map(|(i, k)| matches!(k, Kind::Transaction(_)).then_some(i))
        .collect();
    let mut gaps: Vec<(f64, usize)> = (1..lines.len())
        .filter(|&i| {
            let joins = |k: &Kind| matches!(k, Kind::Text | Kind::Transaction(_));
            joins(&kinds[i - 1]) && joins(&kinds[i]) && lines[i - 1].0.page == lines[i].0.page
        })
        .map(|i| (lines[i].0.y - lines[i - 1].0.y, i))
        .filter(|(gap, i)| !is_pdf || *gap <= 2.2 * lines[*i].0.size)
        .collect();
    gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, i) in gaps {
        let (a, b) = (group[i - 1], group[i]);
        if owner[a].is_some() && owner[b].is_some() {
            continue;
        }
        owner[a] = owner[a].or(owner[b]);
        group.iter_mut().filter(|g| **g == b).for_each(|g| *g = a);
    }
    group.iter().map(|g| owner[*g]).collect()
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
            out.push(words[i..i + n].join(" ").trim_end_matches(',').to_string());
        }
        i += taken.unwrap_or(1);
    }
    out
}

/// An amount as printed, and if it says CR or DR.
type Printed = (i64, Option<&'static str>);

/// An amount at the end of a label, like "Opening balance on 1 Dec: AED 45,000.00 CR".
fn amount_after(text: &str, decimals: u32, separator: char) -> Option<Printed> {
    let text = text.trim().trim_start_matches([':', '-', ' ']);
    if let Ok(v) = parse_amount(text, decimals, separator) {
        return Some((v, mark(text)));
    }
    let words: Vec<&str> = text.split_whitespace().collect();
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

/// The amount printed after, or below, a label that starts a cell.
fn labelled(
    lines: &[Line],
    i: usize,
    labels: &[&str],
    decimals: u32,
    separator: char,
) -> Option<Printed> {
    let cells = &lines[i].cells;
    let at = cells
        .iter()
        .position(|c| starts_with_any(&c.text, labels))?;
    let label = labels
        .iter()
        .filter(|l| starts_with_any(&cells[at].text, &[l]))
        .map(|l| l.len())
        .max()?;
    let rest: String = cells[at].text.trim().chars().skip(label).collect();
    if let Some(v) = amount_after(&rest, decimals, separator) {
        return Some(v);
    }
    if let Some(next) = cells[at + 1..]
        .iter()
        .find(|c| !printed(&c.text).is_empty())
    {
        if let Some(v) = amount_after(&next.text, decimals, separator) {
            return Some(v);
        }
    }
    let below = lines[i + 1..]
        .iter()
        .take(2)
        .filter(|l| l.page == lines[i].page);
    below
        .flat_map(|l| &l.cells)
        .find(|c| c.x0 <= cells[at].x1 && c.x1 >= cells[at].x0 && is_amount(&c.text))
        .and_then(|c| {
            Some((
                parse_amount(&c.text, decimals, separator).ok()?,
                mark(&c.text),
            ))
        })
}

// ---- reading ----

struct Raw {
    row: Row,
    date: String,
    /// Signed as printed. For debit and credit columns the direction is already known.
    value: i64,
    balance_marked: bool,
}

/// Read a statement. `is_card`: balances are money owed, plain amounts are purchases.
pub(super) fn read(
    table: &Table,
    choices: &Choices,
    is_card: bool,
    decimals: u32,
) -> Result<Statement, Problem> {
    let grid = grid(table, &choices.columns)?;
    let mut out = Statement {
        sample: grid
            .lines
            .iter()
            .map(|(_, cells)| cells)
            .filter(|cells| cells.iter().filter(|c| !c.is_empty()).count() >= 2)
            .take(SAMPLE_ROWS)
            .cloned()
            .collect(),
        columns: grid.columns,
        fingerprint: grid.fingerprint,
        asks: Vec::new(),
        used: Choices {
            columns: grid.fields.clone(),
            ..choices.clone()
        },
        rows: Vec::new(),
        period: None,
        opening: None,
        closing: None,
    };
    let fields = grid.fields;
    let has = |f| fields.contains_key(&f);
    if !has(Date) || !(has(Amount) || has(Debit) || has(Credit)) {
        out.asks.push("columns");
        return Ok(out);
    }
    fn cell<'a>(cells: &'a [String], column: Option<&usize>) -> &'a str {
        column.and_then(|i| cells.get(*i)).map_or("", |s| s.trim())
    }

    // How amounts are written, decided by all of them together.
    let amounts: Vec<&str> = grid
        .lines
        .iter()
        .flat_map(|(_, cells)| MONEY.iter().map(|f| cell(cells, fields.get(f))))
        .collect();
    let separator = if table.typed_numbers {
        '.'
    } else {
        match decimal_separator(&amounts, decimals) {
            Ok(Some(s)) => s,
            Ok(None) => choices
                .decimal
                .filter(|c| [',', '.'].contains(c))
                .unwrap_or_else(|| {
                    out.asks.push("decimal");
                    '.'
                }),
            Err(e) => return problem("mixed_numbers", e),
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

    // Sort the lines into transactions, more description, and the rest.
    let mut kinds: Vec<Kind> = Vec::new();
    let mut raws: BTreeMap<usize, Raw> = BTreeMap::new();
    let mut previous_date: Option<String> = None;
    // A dated line whose amount is printed on the next line.
    let mut waiting: Option<(usize, String)> = None;
    for (i, (line, cells)) in grid.lines.iter().enumerate() {
        let get = |f| cell(cells, fields.get(&f));
        let (date, description) = (get(Date), get(Description));
        let texts = [description, date];
        let labelled = |labels: &[&str]| texts.iter().any(|t| starts_with_any(t, labels));
        let kind = if [OPENING, CLOSING, FORWARD_IN, FORWARD_OUT]
            .iter()
            .any(|l| labelled(l))
            || (!is_date(date) && labelled(TOTALS))
        {
            Kind::Other
        } else {
            let amount = [Debit, Credit, Amount].map(|f| money(get(f)));
            let has_amount = [Debit, Credit, Amount]
                .iter()
                .any(|f| !printed(get(*f)).is_empty());
            let dated = is_date(date);
            match amount {
                _ if !has_amount
                    && dated
                    && description.is_empty()
                    && printed(get(Balance)).is_empty() =>
                {
                    previous_date = Some(date.to_string());
                    Kind::Other
                }
                _ if !has_amount && dated => {
                    if let Some((w, _)) = waiting.replace((i, description.to_string())) {
                        kinds[w] = Kind::Unreadable("no amount".to_string());
                    }
                    previous_date = Some(date.to_string());
                    Kind::Other
                }
                _ if !has_amount => {
                    let others = cells.iter().enumerate().any(|(c, text)| {
                        !text.is_empty()
                            && fields.get(&Description) != Some(&c)
                            && fields.get(&Reference) != Some(&c)
                    });
                    if others || description.is_empty() {
                        Kind::Other
                    } else {
                        Kind::Text
                    }
                }
                _ if !dated && !date.is_empty() => {
                    Kind::Unreadable(format!("\"{date}\" is not a readable date"))
                }
                _ if !dated && previous_date.is_none() => Kind::Unreadable("no date".to_string()),
                [Err(e), _, _] | [_, Err(e), _] | [_, _, Err(e)] => Kind::Unreadable(e),
                [Ok(debit), Ok(credit), Ok(amount)] => {
                    let mut nonzero = [debit, credit, amount]
                        .into_iter()
                        .enumerate()
                        .filter_map(|(c, v)| Some((c, v.filter(|v| *v != 0)?)));
                    match (nonzero.next(), nonzero.next(), money(get(Balance))) {
                        (_, _, Err(e)) => Kind::Unreadable(e),
                        // shortcut: a row of 0.00 changes no money and is not kept, until someone misses one.
                        (None, _, _) => Kind::Other,
                        (Some(_), Some(_), _) => {
                            Kind::Unreadable("more than one amount".to_string())
                        }
                        (Some((column, value)), None, Ok(balance)) => {
                            let balance_mark = mark(get(Balance));
                            let direction = match column {
                                0 => Some("out"),
                                1 => Some("in"),
                                _ => mark(get(Mark)).or_else(|| mark(get(Amount))),
                            };
                            let mut description = description.to_string();
                            if !dated {
                                if let Some((_, first)) = waiting.take() {
                                    description =
                                        format!("{first} {description}").trim().to_string();
                                }
                            }
                            let balance = balance.map(|b| owned((b, balance_mark), is_card));
                            let date = if dated {
                                date.to_string()
                            } else {
                                previous_date.clone().unwrap_or_default()
                            };
                            raws.insert(
                                i,
                                Raw {
                                    row: Row {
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
                                    value,
                                    balance_marked: balance_mark.is_some(),
                                },
                            );
                            previous_date = Some(date.clone());
                            Kind::Transaction(dated.then_some(date))
                        }
                    }
                }
            }
        };
        if matches!(kind, Kind::Transaction(Some(_))) {
            if let Some((w, _)) = waiting.take() {
                kinds[w] = Kind::Unreadable("no amount".to_string());
            }
        }
        kinds.push(kind);
    }
    if let Some((w, text)) = waiting {
        if !text.is_empty() {
            kinds[w] = Kind::Unreadable("no amount".to_string());
        }
    }
    if raws.len() > MAX_ROWS {
        return problem(
            "too_many_rows",
            format!("the file has more than {MAX_ROWS} rows"),
        );
    }
    let unreadable: Vec<String> = kinds
        .iter()
        .zip(&grid.lines)
        .filter_map(|(k, (line, _))| match k {
            Kind::Unreadable(why) if table.is_pdf => {
                Some(format!("page {} line {}: {why}", line.page, line.number))
            }
            Kind::Unreadable(why) => Some(format!("line {}: {why}", line.number)),
            _ => None,
        })
        .collect();
    let refuse_unreadable = || {
        let more = if unreadable.len() > 3 {
            format!(" and {} more", unreadable.len() - 3)
        } else {
            String::new()
        };
        problem(
            "unreadable_rows",
            format!(
                "some rows can't be read: {}{more}",
                unreadable[..unreadable.len().min(3)].join("; ")
            ),
        )
    };
    if raws.is_empty() {
        return if unreadable.is_empty() {
            problem("no_rows", "no transactions were found")
        } else {
            refuse_unreadable()
        };
    }

    // Wrapped descriptions, in the order they are printed.
    let owners = owners(&grid.lines, &kinds, table.is_pdf);
    let mut around: BTreeMap<usize, (Vec<&str>, Vec<&str>)> = BTreeMap::new();
    for (i, owner) in owners.iter().enumerate() {
        if let (Kind::Text, Some(owner)) = (&kinds[i], owner) {
            let (above, below) = around.entry(*owner).or_default();
            let text = cell(&grid.lines[i].1, fields.get(&Description));
            if i < *owner {
                above.push(text)
            } else {
                below.push(text)
            }
        }
    }
    for (owner, (above, below)) in around {
        if let Some(raw) = raws.get_mut(&owner) {
            let own = std::mem::take(&mut raw.row.description);
            let parts = above
                .into_iter()
                .chain([own.as_str()])
                .chain(below)
                .filter(|s| !s.is_empty());
            raw.row.description = parts.collect::<Vec<_>>().join(" ");
        }
    }

    // What is printed around the rows: period and balances.
    let row_lines: Vec<usize> = raws.keys().map(|i| grid.at[*i]).collect();
    let (first_row, last_row) = (row_lines[0], row_lines[row_lines.len() - 1]);
    let mut period_text: Option<(String, String)> = None;
    let mut statement_date: Option<String> = None;
    let mut forward: (Option<Printed>, Option<Printed>) = (None, None);
    let (mut opening, mut closing): (Option<Printed>, Option<Printed>) = (None, None);
    for (i, line) in table.lines.iter().enumerate() {
        if row_lines.binary_search(&i).is_ok() || grid.headers.contains(&i) {
            continue;
        }
        let text = line
            .cells
            .iter()
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let dates = dates_in(&text);
        if let ([from, to], None) = (dates.as_slice(), &period_text) {
            period_text = Some((from.clone(), to.clone()));
        }
        if let ([date], None, true) = (
            dates.as_slice(),
            &statement_date,
            text.to_lowercase().contains("statement"),
        ) {
            statement_date = Some(date.clone());
        }
        let find = |labels| labelled(&table.lines, i, labels, decimals, separator);
        opening = opening.or_else(|| find(OPENING));
        closing = find(CLOSING).or(closing);
        // Pages also carry balances over, so only the outermost ones count.
        if i < first_row {
            forward.0 = forward.0.or_else(|| find(FORWARD_IN));
        }
        if i > last_row {
            forward.1 = find(FORWARD_OUT).or(forward.1);
        }
    }
    opening = opening.or(forward.0);
    closing = closing.or(forward.1);

    // Day or month first, and the year if none is printed.
    let mut raws: Vec<Raw> = raws.into_values().collect();
    let read_dates = |day_first: bool, year: Option<i64>| -> Option<Reading> {
        read_dates(
            &raws,
            day_first,
            period_text.as_ref(),
            statement_date.as_deref(),
            year,
        )
    };
    let readings: Vec<(bool, Reading)> = [true, false]
        .into_iter()
        .filter_map(|d| Some((d, read_dates(d, choices.year)?)))
        .collect();
    let mut fitting: Vec<&(bool, Reading)> = readings.iter().filter(|(_, r)| r.in_period).collect();
    if fitting.is_empty() {
        fitting = readings.iter().collect();
    }
    let reading = match fitting.as_slice() {
        [] => return problem("mixed_dates", "the dates mix two styles"),
        [(_, a), (_, b)] if a.dates != b.dates => choices
            .day_first
            .and_then(|d| {
                fitting
                    .iter()
                    .find(|(day_first, _)| *day_first == d)
                    .copied()
            })
            .unwrap_or_else(|| {
                out.asks.push("day_first");
                fitting[0]
            }),
        _ => fitting[0],
    };
    if reading.1.needs_year {
        out.asks.push("year");
    }
    if !matches!(readings.as_slice(), [(_, a), (_, b)] if a.dates == b.dates) {
        out.used.day_first = Some(reading.0);
    }
    out.period = reading.1.period.clone();
    for (raw, date) in raws.iter_mut().zip(&reading.1.dates) {
        raw.row.date = date.clone();
    }

    // Some card exports print money owed as a negative balance.
    out.opening = opening.map(|p| owned(p, is_card));
    out.closing = closing.map(|p| owned(p, is_card));
    if is_card {
        let mut unmarked: Vec<&mut i64> = raws
            .iter_mut()
            .filter(|r| !r.balance_marked)
            .filter_map(|r| r.row.balance.as_mut())
            .chain(
                out.opening
                    .as_mut()
                    .filter(|_| opening.is_some_and(|p| p.1.is_none())),
            )
            .chain(
                out.closing
                    .as_mut()
                    .filter(|_| closing.is_some_and(|p| p.1.is_none())),
            )
            .collect();
        if unmarked.iter().map(|b| **b).sum::<i64>() > 0 {
            unmarked.iter_mut().for_each(|b| **b = -**b);
        }
    }

    // Oldest first. If all dates are equal, the balances tell.
    let (first, last) = (&raws[0].row.date, &raws[raws.len() - 1].row.date);
    let same_day = first == last;
    if first > last {
        raws.reverse();
    }

    // Money in or out.
    let try_unsigned = |raws: &[Raw], unsigned_is: &str| -> Vec<Row> {
        raws.iter()
            .map(|r| {
                let plain = if unsigned_is == "in" { "in" } else { "out" };
                let other = if unsigned_is == "in" { "out" } else { "in" };
                Row {
                    direction: r
                        .row
                        .direction
                        .or(Some(if r.value < 0 { other } else { plain })),
                    ..r.row.clone()
                }
            })
            .collect()
    };
    let (opening, closing) = (out.opening, out.closing);
    let verified = |rows: &[Row]| check_rows(opening, closing, rows).status == "verified";
    let decide = |raws: &[Raw]| -> Option<(Option<String>, Vec<Row>)> {
        let unmarked: Vec<&Raw> = raws.iter().filter(|r| r.row.direction.is_none()).collect();
        let marked = |d| raws.iter().any(|r| r.row.direction == Some(d));
        let negative = unmarked.iter().any(|r| r.value < 0);
        if unmarked.is_empty() {
            return Some((None, raws.iter().map(|r| r.row.clone()).collect()));
        }
        let side = if let Some(side) = choices.unsigned_is.as_deref() {
            side
        } else if negative && !is_card {
            "in"
        } else if negative {
            // Banks disagree on what a minus means on a card.
            let fits: Vec<&str> = ["out", "in"]
                .into_iter()
                .filter(|s| verified(&try_unsigned(raws, s)))
                .collect();
            match fits.as_slice() {
                [side] => *side,
                _ => return None,
            }
        } else if is_card || (marked("in") && !marked("out")) {
            "out"
        } else if marked("out") && !marked("in") {
            "in"
        } else if raws.iter().all(|r| r.row.balance.is_some()) {
            let mut before = opening;
            let rows = raws.iter().map(|r| {
                let change = before
                    .zip(r.row.balance)
                    .map(|(a, b)| if b > a { "in" } else { "out" });
                before = r.row.balance;
                Row {
                    direction: r.row.direction.or(change),
                    ..r.row.clone()
                }
            });
            return Some((None, rows.collect()));
        } else {
            return None;
        };
        Some((Some(side.to_string()), try_unsigned(raws, side)))
    };
    let mut decided = decide(&raws);
    if same_day && !decided.as_ref().is_some_and(|(_, rows)| verified(rows)) {
        raws.reverse();
        decided = decide(&raws).filter(|(_, rows)| verified(rows)).or(decided);
    }
    match decided {
        Some((side, rows)) => {
            out.used.unsigned_is = side;
            // A row that can't be read only does no harm if the balances add up without it.
            if !unreadable.is_empty() && !verified(&rows) {
                return refuse_unreadable();
            }
            if out.asks.is_empty() {
                out.rows = rows;
            }
        }
        None => out.asks.push("unsigned_is"),
    }
    Ok(out)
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
        (Some(end), _) => with_years(&end[5..], end[..4].parse().ok()?)?,
        (None, Some(year)) if !has_year => {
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
        Some((a, b)) => dates.iter().all(|d| d <= b && month_before(a) <= *d),
        None => printed.is_none(),
    };
    Some(Reading {
        dates,
        period,
        in_period,
        needs_year: !has_year && end.is_none() && year.is_none(),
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
