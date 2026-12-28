//! What is printed around the payments: the period, the balances, the account.

use super::*;

pub(super) struct Surroundings {
    /// First and last line with a payment.
    pub(super) rows: (usize, usize),
    /// As printed.
    pub(super) period: Option<(String, String)>,
    pub(super) date: Option<String>,
    /// Years that the file prints itself.
    pub(super) years: Vec<i64>,
    pub(super) claims: Vec<balances::Claim>,
    /// Another currency than the account's.
    pub(super) currency: Option<String>,
}

pub(super) fn surroundings(
    r: &Reader,
    raws: &[Raw],
    owners: &[Option<usize>],
    first_balance: Option<(usize, i64)>,
) -> Result<Surroundings, Problem> {
    let (table, choices, currency, decimals, separator, grid, fields) = (
        r.table,
        r.choices,
        r.currency,
        r.decimals,
        r.separator,
        &r.grid,
        &r.fields,
    );
    let money = |text: &str| r.money(text);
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
    if accounts.several || (!table.is_pdf && names_several_accounts(&grid.columns, raws)) {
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
    Ok(Surroundings {
        rows: (first_row, last_row),
        period: period_text,
        date: statement_date,
        years,
        claims,
        currency: file_currency,
    })
}
