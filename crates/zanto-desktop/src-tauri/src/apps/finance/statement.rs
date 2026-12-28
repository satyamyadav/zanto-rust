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
mod balances;
mod cells;
mod check;
mod columns;
mod complete;
mod dates;
mod grid;
mod header;
mod names;
mod rows;
mod sections;
mod words;
use balances::Role;
pub(super) use check::{check, check_rows, Check};
use {
    accounts::*, cells::*, check::*, dates::*, grid::*, header::*, rows::*, sections::*, words::*,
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
    // At the top of a page it can be either.
    let mut is_top_name = false;
    let mut is_wrapped = |i: usize| {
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
        let is_paid = |n: usize| {
            let get = |f| cell(&grid.lines[n].1, fields.get(&f));
            let has_amount = [Debit, Credit, Amount].iter().any(|f| is_amount(get(*f)));
            has_amount && !TOTALS.starts(get(Description))
        };
        // Below a name stands no payment without one.
        let is_nameless = grid.lines.get(n + 1).is_some_and(|(_, cells)| {
            let get = |f| cell(cells, fields.get(&f));
            is_date(get(Date)) && get(Description).is_empty()
        });
        let could_be = name != Some(&0) && !is_nameless && is_only_name(n);
        if !could_be {
            return false;
        }
        let page = |n: usize| grid.lines[n].0.page;
        let above = (0..n).rev().find(|a| !is_only_name(*a));
        let is_below = above.is_some_and(|a| is_paid(a) && page(a) == page(n));
        let payment = (0..n).rev().find(|a| is_paid(*a));
        is_top_name |= payment.is_some_and(|a| page(a) != page(n));
        is_below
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
    // "Reward points earned" above a table, until the next header or heading.
    let (mut in_points, mut above_names_points) = (false, false);
    let is_points: Vec<bool> = (0..table.lines.len())
        .map(|i| {
            let text = text_of(&table.lines[i]).to_lowercase();
            let names_points = POINTS.is_in(&text) && !text.contains(|c: char| c.is_ascii_digit());
            let is_next = grid.is_header[i] && !above_names_points;
            if names_points || is_next || headings.binary_search(&i).is_ok() {
                in_points = names_points;
            }
            above_names_points = names_points;
            in_points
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
            text if MONEY.contains(&f) && CURRENCIES.has(text) => "",
            text => text,
        };
        let (date, description) = (get(Date), get(Description));
        let texts = [description, date];
        let labelled = |labels: List| texts.iter().any(|t| labels.starts(t));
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
                let is_plain = !dated && balances::is_plain(t);
                balances::role(t).is_some_and(|role| is_plain || named.contains(&role))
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
        let says = |words: List| [get(Status), date].iter().any(|t| words.starts(t));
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
            || is_doubtful && is_points[grid.at[i]] && has_amount && !has_cents && with_fraction.contains(&true)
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
                            && !CURRENCIES.has(text.trim())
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
                                    || List("pending").starts(description_cell),
                                is_undated: false,
                                elsewhere: is_doubtful,
                                taken_back: TAKEN_BACK.starts(get(Status)),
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
                || SUMS.starts(name)
            {
                kinds[raw.at] = Kind::Other;
                return false;
            }
            // Beside a balance of its own it is a payment, and that balance has to fit.
            raw.is_undated = !raw.is_total && raw.row.balance.is_none();
            raw.is_total |= raw.is_undated;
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
                .any(|l| l.starts(status))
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
    is_name_unsure |= is_top_name;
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
                        "Some dates are real dates and others are text, like in {}, so day and month can be the wrong way round. Take the CSV or PDF of this statement from your bank instead.",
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
