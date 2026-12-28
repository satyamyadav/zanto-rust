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

mod accounts;
mod amounts;
mod around;
mod balances;
mod cells;
mod check;
mod columns;
mod complete;
mod dates;
mod grid;
mod header;
mod names;
mod reader;
mod rows;
mod sections;
mod words;
use balances::Role;
pub(super) use check::{check, check_rows, Check};
use {
    accounts::*, amounts::*, around::*, cells::*, check::*, dates::*, grid::*, header::*,
    reader::*, rows::*, sections::*, words::*,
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
    let choices = &Choices {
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
    let Sorted {
        kinds,
        mut raws,
        empty,
        pending_lines,
        first_balance,
    } = sort(&r, &headings)?;
    let sections = &headings.section;
    let (grid, fields, separator) = (&r.grid, &r.fields, r.separator);
    let money = |text: &str| r.money(text);
    let where_is = |line: &Line| r.where_is(line);
    // Columns that hold something zanto doesn't use are named.
    let status_is_clear = grid.lines.iter().all(|(_, cells)| {
        let status = cell(cells, fields.get(&Status));
        status.is_empty()
            || [NOT_BOOKED, CANCELLED, TAKEN_BACK, BOOKED]
                .iter()
                .any(|l| l.starts(status))
    });
    out.unused_columns = (0..grid.columns.len())
        .filter(|i| {
            !fields
                .iter()
                .any(|(f, c)| c == i && (*f != Status || status_is_clear))
                && !out.amount_columns.contains(i)
        })
        .filter(|i| raws.iter().any(|r| !cell(&r.row.cells, Some(i)).is_empty()))
        .collect();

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
            r.refuse(&unreadable)
        };
    }

    r.in_time()?;
    let (owners, is_name_unsure) = names::join(&r, &kinds, &mut raws);
    let is_name_unsure = is_name_unsure || headings.is_name_unsure;
    let around = surroundings(&r, &raws, &owners, first_balance)?;
    let is_day_first = settle_dates(&r, &mut raws, &around, &mut out)?;
    let Surroundings {
        rows: (first_row, last_row),
        claims,
        currency: file_currency,
        ..
    } = around;
    let is_payment = choices.total_rows.as_deref() == Some("import");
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
        let in_year = |of: &str| parse_date(&format!("{text} {}", of.get(..4)?), is_day_first);
        let own =
            in_year(first).filter(|d| (first.min(last)..=first.max(last)).contains(&d.as_str()));
        parse_date(text, is_day_first)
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
        let kept = raws
            .iter()
            .filter(|r| !r.not_booked && (!r.is_total || is_payment));
        kept.cloned().collect()
    };
    let status = |raws: &[Raw], opening: Option<i64>, closing: Option<i64>| {
        let kept = booked(raws);
        let status = |rows: &[Row]| check_rows(opening, closing, rows).status;
        let verified = |rows: &[Row]| status(rows) == "verified";
        let kept: Vec<&Raw> = kept.iter().collect();
        in_order(&kept, choices, is_card, true, opening, &verified)
            .map_or("held", |(_, rows)| status(&rows))
    };
    let fits = |raws: &[Raw], opening, closing| status(raws, opening, closing) == "verified";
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
    // "Purchases" below a payment is a part of its name.
    let is_name = |i: usize| {
        let at = grid.at.binary_search(&i);
        at.is_ok_and(|n| matches!(kinds[n], Kind::Text | Kind::Transaction(_)))
    };
    let words = words_around(table, &is_name);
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
            // "CR" on some of them says what the others are.
            || raws.iter().any(|r| r.row.direction.is_some());
        let owed = status(&raws, out.opening, out.closing);
        if is_said && owed != "verified" {
            flip(&mut raws, &mut out);
            let own = status(&raws, out.opening, out.closing);
            if own != "verified" && (owed != "held" || own == "held") {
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
            return r.refuse(&unreadable);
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
    r.in_time()?;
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
        // Between payments it can be one, and the amount beside it wrong.
        let is_between = |r: &&Raw| {
            let is_named = is_sum_only(&r.row.description) || SUMS.starts(&r.row.description);
            r.is_undated && !is_named && rest.iter().any(|o| o.at > r.at)
        };
        if goes_without(&kept, &rest) && !kept.iter().any(is_between) {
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

    r.in_time()?;
    match result(&kept) {
        Some((side, rows)) => {
            out.used.unsigned_is = side.or(out.used.unsigned_is);
            if !unreadable.is_empty() && !verified(&rows) {
                return r.refuse(&unreadable);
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
                // Not the line its date comes from: that can be a payment of its own.
                .map(|r| r.at)
                .chain(pending_lines.iter().copied())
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
                return r.refuse(&lines);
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
                .any(|w| NO_PAYMENT.has(w))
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

#[cfg(test)]
#[path = "statement_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "statement_random_tests.rs"]
mod random_tests;
