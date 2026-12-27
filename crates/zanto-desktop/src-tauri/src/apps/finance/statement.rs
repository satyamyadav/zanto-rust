//! Reading a bank or card statement: find the table, decide how its dates and
//! amounts are written, and check the balances. No storage and no AI.
//!
//! Amounts are minor units. Balances are always "what the user owns", so a card's
//! printed balance (money owed) is negated while reading.

use super::money::{decimal_separator, decimals, parse_amount, parse_date};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zanto_core::tools::docs::parse_table::{Cell, Line, Table};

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
}
use Field::*;

/// What the window can choose for a column: `ColumnUse` in `ipc.ts`.
fn is_choice(field: &Field) -> bool {
    !matches!(field, Fee | Currency | Status)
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
    /// `Row::position` of the rows that came after the account's typed balance.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) after_balance: Option<Vec<usize>>,
}

impl Choices {
    /// What the user said, else what is remembered. The year, the sums and the payments after
    /// the balance are about one file only.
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
            other_currency: self.other_currency.or(known.other_currency),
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

#[derive(Debug)]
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
    pub(super) other_currencies: Vec<String>,
    /// Rows that may be sums and not payments.
    pub(super) total_rows: Vec<Row>,
    /// Pending or cancelled rows, left out.
    pub(super) pending: usize,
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
    ]
    .contains(&compact.trim_end_matches("indicator"))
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
            "fee" | "fees" | "charges" | "commission" => Fee,
            "currency" | "ccy" | "curr" => Currency,
            "status" | "state" => Status,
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
            let worse = match field {
                Date => "value",
                Description => "detail",
                Balance => "available",
                _ => "\0",
            };
            let replaces = fields.get(&field).is_some_and(|j: &usize| {
                line.cells[*j].text.to_lowercase().contains(worse)
                    && !cell.text.to_lowercase().contains(worse)
            });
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
    has_header: bool,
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
    let mut fields = found;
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
        has_header: header.is_some(),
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

/// The text starts with one of `starts`, as whole words.
fn starts_with_any(s: &str, starts: &[&str]) -> bool {
    let s = s.trim().to_lowercase();
    starts.iter().any(|p| {
        s.strip_prefix(p)
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric()))
    })
}

const TOTALS: &[&str] = &["total", "totals", "sub total", "subtotal", "grand total"];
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

/// `in` or `out` if the text says nothing else.
fn only_mark(text: &str) -> Option<&'static str> {
    let words = || {
        text.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
    };
    mark(text).filter(|found| words().all(|w| mark(w) == Some(found)))
}

/// Payments that didn't happen, or not yet.
const NOT_BOOKED: &[&str] = &[
    "pending",
    "processing",
    "authorised",
    "authorized",
    "cancelled",
    "canceled",
    "declined",
    "failed",
    "rejected",
    "reverted",
    "voided",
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
    let sign = [('€', "EUR"), ('£', "GBP"), ('₹', "INR")]
        .into_iter()
        .find_map(|(sign, code)| text.contains(sign).then_some(code));
    text.split(|c: char| !c.is_ascii_alphabetic())
        .find(|w| CURRENCIES.contains(w))
        .or(sign)
        .filter(|code| *code != own)
        .map(String::from)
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
    // "Closing balance - 5.00" is no minus, "Closing balance -5.00" is one.
    let text = text.trim().trim_start_matches([':', ' ']);
    let text = text.strip_prefix("- ").unwrap_or(text).trim();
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
    /// Index of its line in the grid.
    at: usize,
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

/// Lines with a date and an amount: at least three, or some below a header.
fn has_payments(table: &Table) -> bool {
    let rows = table.lines.iter().filter(|l| {
        let is_row = |date: &Cell| {
            is_date(&date.text)
                && l.cells
                    .iter()
                    .any(|c| !std::ptr::eq(c, date) && is_amount(&c.text))
        };
        l.cells.iter().any(is_row)
    });
    let needed = match (0..table.lines.len()).any(|i| header_at(table, i).is_some()) {
        true => 1,
        false => 3,
    };
    rows.take(needed).count() == needed
}

/// Read a statement. `is_card`: balances are money owed, plain amounts are purchases.
/// `currency` is the account's.
pub(super) fn read(
    table: &Table,
    choices: &Choices,
    is_card: bool,
    currency: &str,
) -> Result<Statement, Problem> {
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
    let last_sheet = table.lines.last().map_or(1, |l| l.page);
    if !table.is_pdf && table.lines.first().is_some_and(|l| l.page != last_sheet) {
        let sheets: Vec<Table> = (1..=last_sheet)
            .map(|page| Table {
                lines: table
                    .lines
                    .iter()
                    .filter(|l| l.page == page)
                    .cloned()
                    .collect(),
                ..table.clone()
            })
            .filter(|sheet| !sheet.lines.is_empty())
            .collect();
        let mut with_payments = sheets.iter().filter(|sheet| has_payments(sheet));
        return match (with_payments.next(), with_payments.next()) {
            (Some(_), Some(_)) => problem(
                "several_sheets",
                "This file has more than one sheet with payments. Save each sheet as its own file.",
            ),
            (sheet, _) => read(sheet.unwrap_or(&sheets[0]), choices, is_card, currency),
        };
    }

    let decimals = decimals(currency);
    let grid = grid(table, &choices.columns)?;
    let mut fields = grid.fields.clone();
    let has = |fields: &BTreeMap<Field, usize>, f| fields.contains_key(&f);
    let mut out = Statement {
        sample: grid
            .lines
            .iter()
            .map(|(_, cells)| cells)
            .filter(|cells| cells.iter().filter(|c| !c.is_empty()).count() >= 2)
            .take(SAMPLE_ROWS)
            .cloned()
            .collect(),
        columns: grid.columns.clone(),
        fingerprint: grid.fingerprint.clone(),
        asks: Vec::new(),
        unused_columns: Vec::new(),
        amount_columns: Vec::new(),
        other_currencies: Vec::new(),
        total_rows: Vec::new(),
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
    if !has(&fields, Date) || !(has(&fields, Amount) || has(&fields, Debit) || has(&fields, Credit))
    {
        out.asks.push("columns");
        return Ok(out);
    }

    // "Amount" and "Amount (AED)": one of them is what happened in this account.
    if grid.has_header && !has(&fields, Debit) && !has(&fields, Credit) {
        let is_one = |i: &usize| header_field(&grid.columns[*i]) == Some(Amount);
        out.amount_columns = (0..grid.columns.len()).filter(is_one).collect();
        if out.amount_columns.len() < 2 {
            out.amount_columns.clear();
        }
    }
    if !out.amount_columns.is_empty() && !choices.columns.contains_key(&Amount) {
        let with = |i: usize| {
            let mut choices = choices.clone();
            choices.columns.insert(Amount, i);
            read(table, &choices, is_card, currency)
        };
        let only = |mut found: Vec<usize>| found.pop().filter(|_| found.is_empty());
        let columns = || out.amount_columns.iter().copied();
        let names_own = |i: &usize| {
            let words = grid.columns[*i].split(|c: char| !c.is_alphanumeric());
            !currency.is_empty() && words.clone().any(|w| w == currency)
        };
        let adds_up = |i: &usize| {
            with(*i).is_ok_and(|s| check_rows(s.opening, s.closing, &s.rows).status == "verified")
        };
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
    let separator =
        if table.typed_numbers && fits_typed() {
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
    let foreign_headers = [Debit, Credit, Amount].map(foreign_header);

    // Sort the lines into transactions, more description, and the rest.
    let mut kinds: Vec<Kind> = Vec::new();
    let mut raws: Vec<Raw> = Vec::new();
    let mut previous_date: Option<String> = None;
    // A dated line whose amount is printed on the next line: its description and balance.
    let mut waiting: Option<(usize, String, Option<i64>)> = None;
    // Dated lines with only a balance, like "Balance of the day" in any language.
    let mut balances: Vec<(usize, i64)> = Vec::new();
    let mut no_amount =
        |kinds: &mut Vec<Kind>, (line, _, balance): (usize, String, Option<i64>)| match balance {
            Some(balance) => balances.push((line, balance)),
            None => kinds[line] = Kind::Unreadable("no amount".to_string()),
        };
    for (i, (line, cells)) in grid.lines.iter().enumerate() {
        let get = |f| cell(cells, fields.get(&f));
        let (date, description) = (get(Date), get(Description));
        let texts = [description, date];
        let labelled = |labels: &[&str]| texts.iter().any(|t| starts_with_any(t, labels));
        let dated = is_date(date);
        let in_amounts = [Debit, Credit, Amount, Fee].map(|f| printed(get(f)));
        let has_amount = in_amounts.iter().any(|a| !a.is_empty());
        let is_balance = [OPENING, CLOSING, FORWARD_IN, FORWARD_OUT]
            .iter()
            .any(|l| labelled(l));
        let is_total = is_balance || labelled(TOTALS);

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

        let kind = if is_balance && !(dated && has_amount) {
            Kind::Other
        } else {
            let amount = [Debit, Credit, Amount].map(|f| money(get(f)));
            // Without a known header, the header is a line like the others.
            let is_header = !grid.has_header
                && !dated
                && !in_amounts
                    .iter()
                    .any(|a| a.contains(|c: char| c.is_ascii_digit()));
            // "Previous balance" in a language zanto doesn't know, in the place of the date.
            let is_label = !grid.has_header
                && !date.is_empty()
                && !date.contains(|c: char| c.is_ascii_digit());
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
                    let balance = money(get(Balance)).ok().flatten();
                    let balance = balance.map(|b| owned((b, mark(get(Balance))), is_card));
                    if let Some(w) = waiting.replace((i, description.to_string(), balance)) {
                        no_amount(&mut kinds, w);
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
                _ if is_header => Kind::Other,
                _ if !dated && !date.is_empty() && !is_total && !is_label => {
                    Kind::Unreadable(format!("\"{date}\" is not a readable date"))
                }
                _ if !dated && previous_date.is_none() && (is_total || !grid.has_header) => {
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
                        // shortcut: a row of 0.00 changes no money and is not kept, until someone misses one.
                        ((None, _), Ok(None), _) => Kind::Other,
                        ((_, Some(_)), _, _) => {
                            Kind::Unreadable("more than one amount".to_string())
                        }
                        ((first, None), Ok(fee), Ok(balance)) => {
                            let balance_mark = mark(get(Balance));
                            // Only a fee: it is the payment.
                            let (column, value) = first.unwrap_or((Debit, fee.unwrap_or(0)));
                            let direction = match column {
                                Debit => Some("out"),
                                Credit => Some("in"),
                                _ => only_mark(get(Mark)).or_else(|| mark(get(Amount))),
                            };
                            let mut description = match description {
                                "" if is_label => date.to_string(),
                                text => text.to_string(),
                            };
                            let mut balance = balance.map(|b| owned((b, balance_mark), is_card));
                            if !dated && !is_total {
                                if let Some((_, first, printed)) = waiting.take() {
                                    description =
                                        format!("{first} {description}").trim().to_string();
                                    balance = balance.or(printed);
                                }
                            }
                            let named = get(Currency);
                            let foreign = if currency.is_empty() {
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
                                other_currency(get(column), currency).or_else(|| header.clone())
                            };
                            let date = if dated {
                                date.to_string()
                            } else {
                                previous_date.clone().unwrap_or_default()
                            };
                            raws.push(Raw {
                                at: i,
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
                                dated,
                                value,
                                column,
                                fee: fee.filter(|_| first.is_some()),
                                balance_marked: balance_mark.is_some(),
                                foreign,
                                not_booked: starts_with_any(get(Status), NOT_BOOKED),
                                is_total,
                            });
                            previous_date = Some(date.clone());
                            Kind::Transaction(dated.then_some(date))
                        }
                    }
                }
            }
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
            if raw.is_total {
                kinds[raw.at] = Kind::Other;
                return false;
            }
            raw.is_total = true;
            true
        });
    }

    // A line with only a balance belongs to the row above it.
    let mut first_balance = None;
    for (line, balance) in balances {
        match raws.iter_mut().rfind(|r| r.at < line) {
            Some(above) if above.row.balance.is_none() => above.row.balance = Some(balance),
            Some(above) if above.row.balance == Some(balance) => {}
            Some(_) => kinds[line] = Kind::Unreadable("no amount".to_string()),
            None => first_balance = first_balance.or(Some((line, balance))),
        }
    }

    // A payment that came back, in a column where the others have no minus.
    for (column, back) in [(Debit, "in"), (Credit, "out")] {
        let mut same = raws
            .iter_mut()
            .filter(|r| r.column == column)
            .collect::<Vec<_>>();
        if same.iter().any(|r| r.value > 0) {
            same.iter_mut()
                .filter(|r| r.value < 0)
                .for_each(|r| r.row.direction = Some(back));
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
            || [NOT_BOOKED, BOOKED]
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
                "Some rows can't be read: {}{more}.",
                unreadable[..unreadable.len().min(3)].join("; ")
            ),
        )
    };
    let unreadable: Vec<String> = kinds
        .iter()
        .zip(&grid.lines)
        .filter_map(|(k, (line, _))| match k {
            Kind::Unreadable(why) => Some(format!("{}: {why}", where_is(line))),
            _ => None,
        })
        .collect();
    if raws.is_empty() {
        return if unreadable.is_empty() {
            problem("no_rows", "There are no payments in this file.")
        } else {
            refuse_unreadable(&unreadable)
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
    for raw in &mut raws {
        if let Some((above, below)) = around.remove(&raw.at) {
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
    let payments = || raws.iter().filter(|r| !r.is_total);
    let row_lines: Vec<usize> = payments().map(|r| grid.at[r.at]).collect();
    let first_row = row_lines.first().copied().unwrap_or(0);
    let last_row = row_lines.last().copied().unwrap_or(0);
    let mut period_text: Option<(String, String)> = None;
    let mut statement_date: Option<String> = None;
    let mut forward: (Option<Printed>, Option<Printed>) = (None, None);
    let (mut opening, mut closing): (Option<Printed>, Option<Printed>) = (None, None);
    let mut accounts = Accounts::default();
    for (i, line) in table.lines.iter().enumerate() {
        if row_lines.binary_search(&i).is_ok() {
            accounts.payment();
            continue;
        }
        if grid.headers.contains(&i) {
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
        let (opens, closes) = (find(OPENING), find(CLOSING));
        let is_description = grid.at.binary_search(&i).is_ok_and(|n| owners[n].is_some());
        if table.is_pdf && !is_description {
            accounts.line(&text, opens, closes);
        }
        opening = opening.or(opens);
        closing = closes.or(closing);
        // Pages also carry balances over, so only the outermost ones count.
        if i < first_row {
            forward.0 = forward.0.or_else(|| find(FORWARD_IN));
        }
        if i > last_row {
            forward.1 = find(FORWARD_OUT).or(forward.1);
        }
    }
    if accounts.several || (!table.is_pdf && names_several_accounts(&grid.columns, &raws)) {
        return problem(
            "several_accounts",
            "This file has more than one account. zanto can't split it yet.",
        );
    }
    opening = opening.or(forward.0);
    closing = closing.or(forward.1);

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
    let readings: Vec<(bool, Reading)> = [true, false]
        .into_iter()
        .filter_map(|d| Some((d, read_dates(d, choices.year)?)))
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

    // What belongs in the account. Where the balances add up, nobody has to be asked.
    let (opening, closing) = (out.opening, out.closing);
    let verified = |rows: &[Row]| check_rows(opening, closing, rows).status == "verified";
    let result = |raws: &[&Raw]| {
        in_order(
            raws,
            choices.unsigned_is.as_deref(),
            is_card,
            opening,
            &verified,
        )
    };
    let adds_up = |raws: &[&Raw]| result(raws).map(|r| r.1).filter(|rows| verified(rows));
    // The balances show that the doubtful ones belong in the account.
    let proves = |raws: &[&Raw], doubtful: &dyn Fn(&Raw) -> bool| {
        adds_up(raws).is_some_and(|rows| covers(opening, &rows, raws, doubtful))
    };
    out.pending = raws.iter().filter(|r| r.not_booked).count();
    let mut kept: Vec<&Raw> = raws.iter().filter(|r| !r.not_booked).collect();
    if kept.is_empty() {
        return problem(
            "no_rows",
            "This file has only pending or cancelled payments. They come with your next file.",
        );
    }
    if kept.iter().any(|r| r.foreign.is_some()) && !proves(&kept, &|r| r.foreign.is_some()) {
        out.other_currencies = kept.iter().filter_map(|r| r.foreign.clone()).collect();
        out.other_currencies.sort();
        out.other_currencies.dedup();
        match choices.other_currency.as_deref() {
            Some("same") => {}
            Some("skip") => kept.retain(|r| r.foreign.is_none()),
            _ => out.asks.push("otherCurrency"),
        }
    }
    if kept.iter().any(|r| r.is_total) && !proves(&kept, &|r| r.is_total) {
        let rest: Vec<&Raw> = kept.iter().copied().filter(|r| !r.is_total).collect();
        if adds_up(&kept).is_none() && adds_up(&rest).is_some() {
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
    if kept.is_empty() {
        return problem("no_rows", "There are no payments in this file.");
    }

    match result(&kept) {
        Some((side, rows)) => {
            out.used.unsigned_is = side.or(out.used.unsigned_is);
            // A row that can't be read only does no harm if the balances add up without it.
            if !unreadable.is_empty() && !verified(&rows) {
                return refuse_unreadable(&unreadable);
            }
            let found = check_rows(opening, closing, &rows);
            if let Some((line, balance)) = first_balance {
                let fits = |b: Option<i64>| b.is_none_or(|b| b.abs() == balance.abs());
                if !fits(found.opening) && !fits(found.end) {
                    let line = where_is(grid.lines[line].0);
                    return refuse_unreadable(&[format!("{line}: no amount")]);
                }
            }
            if out.asks.is_empty() {
                out.rows = rows;
            }
        }
        None => out.asks.push("unsignedIs"),
    }
    Ok(out)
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
            ["account", kind] => ["number", "no", "name", "id"].contains(&kind),
            _ => false,
        };
        let mut values: Vec<&str> = raws.iter().map(|r| cell(&r.row.cells, Some(&i))).collect();
        values.sort_unstable();
        values.dedup();
        is_account && values.iter().filter(|v| !v.is_empty()).count() > 1
    })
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

/// The rows from old to new, each with its direction, and the direction that an amount
/// without a sign has. `None`: the file doesn't say if money came in or went out.
fn in_order(
    raws: &[&Raw],
    unsigned_is: Option<&str>,
    is_card: bool,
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
        for with_fees in if fees { vec![true, false] } else { vec![true] } {
            let found = directions(&order, unsigned_is, is_card, opening, with_fees, verified);
            if found.as_ref().is_some_and(|(_, rows)| verified(rows)) {
                return found;
            }
            best = best.or(found);
        }
    }
    best
}

fn directions(
    raws: &[&Raw],
    unsigned_is: Option<&str>,
    is_card: bool,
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
    let side = if let Some(side) = unsigned_is {
        side
    } else if negative && !is_card {
        "in"
    } else if negative {
        // Banks disagree on what a minus means on a card.
        let fits: Vec<&'static str> = ["out", "in"]
            .into_iter()
            .filter(|side| verified(&by_sign(side).1))
            .collect();
        match fits.as_slice() {
            [side] => *side,
            _ => return None,
        }
    } else if is_card || (has("in") && !has("out")) {
        "out"
    } else if has("out") && !has("in") {
        "in"
    } else if raws.iter().all(|r| r.row.balance.is_some()) {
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
