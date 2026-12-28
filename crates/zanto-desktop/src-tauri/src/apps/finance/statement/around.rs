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
    /// By their numbers: "Page 2 of 3" without the others.
    pub(super) pages_missing: bool,
    /// The numbers show that all are there.
    pub(super) pages_complete: bool,
    /// How many cards a column of the file names.
    pub(super) cards: usize,
}

/// "Page1of3" as "page", "1", "of", "3".
fn unglued(word: &str) -> Vec<&str> {
    let is_number = |w: &str| w.bytes().all(|b| b.is_ascii_digit());
    let (page, rest) = match word.strip_prefix("page").filter(|w| w.len() < 9) {
        Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => ("page", rest),
        _ => ("", word),
    };
    match rest.split_once("of") {
        Some((n, all)) if is_number(n) && is_number(all) => vec![page, n, "of", all],
        _ => vec![page, rest],
    }
}

/// "Page 2 of 3", "P. 2/3", "Page no: 2 | 3": the number of a page and of all of them, and whether
/// it says so. "2 of 3" can be a payment by instalments as well.
pub(super) fn page_number(text: &str) -> Option<(u32, Option<u32>, bool)> {
    let text = text.to_lowercase().replace(['/', '|'], " / ");
    let text = text.replace(['.', ':'], " ").replace("out of", "of");
    let words = text
        .split_whitespace()
        .map(|w| w.trim_matches(['-', '–', '#', '(', ')']));
    let words: Vec<&str> = words.flat_map(unglued).filter(|w| !w.is_empty()).collect();
    let number = |i: usize| {
        let n = words.get(i)?.parse::<u32>().ok();
        n.filter(|n| (1..1000).contains(n))
    };
    let has = |i: usize, list: List| words.get(i).is_some_and(|w| list.has(w));
    // The number at `i`, that of all, and where they end.
    let read = |i: usize| {
        let n = number(i)?;
        let of = has(i + 1, List("of|/|von|de|di|sur"));
        // "Page 1 / Page 3"
        let i_all = i + 2 + usize::from(has(i + 2, PAGE));
        let all = number(i_all).filter(|all| of && n <= *all);
        Some((n, all, if all.is_some() { i_all } else { i } + 1))
    };
    let mut named = (0..words.len()).filter(|i| has(*i, PAGE)).filter_map(|i| {
        let is_numbered = has(i + 1, List("no|nr|number|num"));
        let (n, all, end) = read(i + 1 + usize::from(is_numbered))?;
        // Some banks count the sheets of all statements.
        let is_line = i == 0 && end == words.len() && !has(i, List("sheet"));
        (all.is_some() || is_line).then_some((n, all, true))
    });
    let bare = || read(0).filter(|(_, all, end)| all.is_some() && *end == words.len());
    named
        .next()
        .or_else(|| bare().map(|(n, all, _)| (n, all, false)))
}

/// The first or the last line of its page.
fn is_at_edge(lines: &[Line], i: usize) -> bool {
    let is_here = |l: Option<&Line>| l.is_some_and(|l| l.page == lines[i].page);
    !is_here(i.checked_sub(1).and_then(|i| lines.get(i))) || !is_here(lines.get(i + 1))
}

/// The number of each page and of all of them, where the page prints it.
fn page_numbers(table: &Table) -> Vec<(u32, (u32, Option<u32>))> {
    let mut out: Vec<(u32, (u32, Option<u32>))> = Vec::new();
    for (i, line) in table.lines.iter().enumerate() {
        if out.last().is_none_or(|p| p.0 != line.page) {
            let found = page_number(&text_of(line));
            let found = found.filter(|f| f.2 || is_at_edge(&table.lines, i));
            out.extend(found.map(|(n, all, _)| (line.page, (n, all))));
        }
    }
    out
}

/// The file begins with "Page 2", or says that something stands before it.
fn begins_later(table: &Table, numbers: &[(u32, (u32, Option<u32>))]) -> bool {
    let first = table.lines.first().map_or(0, |l| l.page);
    let is_second = numbers
        .first()
        .is_some_and(|(page, found)| *page == first && found.0 > 1);
    let mut top = table.lines.iter().take_while(|l| l.page == first);
    is_second && numbers.iter().all(|n| n.1 .0 != 1)
        || top.any(|l| COMES_FROM.is_in(&text_of(l).to_lowercase()))
}

/// `(some are missing, all are there)`
fn pages(table: &Table) -> (bool, bool) {
    let numbers = page_numbers(table);
    let begins_later = begins_later(table, &numbers);
    let numbers: Vec<(u32, Option<u32>)> = numbers.into_iter().map(|n| n.1).collect();
    let in_file = table.lines.last().map_or(0, |l| l.page) as usize;
    // All of them in any order: some save the last page first.
    let mut sorted: Vec<u32> = numbers.iter().map(|n| n.0).collect();
    sorted.sort_unstable();
    let whole = numbers.len() as u32;
    if whole > 0 && numbers.iter().all(|n| n.1 == Some(whole)) && sorted.into_iter().eq(1..=whole) {
        return (false, true);
    }
    // Pages that print no number of their own.
    let silent = in_file.saturating_sub(numbers.len());
    let mut gone = 0;
    let mut before: Option<(u32, Option<u32>)> = None;
    for (n, all) in &numbers {
        // 1 begins a statement, also behind another one.
        let (last, whole) = before.unwrap_or((0, None));
        if *n == 1 || *n <= last {
            gone += whole.map_or(0, |w| w.saturating_sub(last)) + n - 1;
        } else {
            gone += n - last - 1;
        }
        before = Some((*n, *all));
    }
    gone += before.map_or(0, |(n, all)| all.map_or(0, |all| all - n));
    let has_end = before.is_some_and(|b| b.1.is_some());
    let last = table.lines.iter().rev().take(3);
    let mut last = last.filter(|l| l.page as usize == in_file);
    let goes_on = last.any(|l| GOES_ON.is_in(&text_of(l).to_lowercase()));
    let is_missing = gone as usize > silent || goes_on || begins_later;
    (is_missing, !is_missing && has_end)
}

/// The start and the end balance among the claims.
pub(super) fn settle_balances(
    around: &Surroundings,
    raws: &[Raw],
    first_of: First,
) -> (Option<usize>, Option<usize>) {
    let days = days(raws);
    let day = |text: &str| {
        // A day without a year is in one of the years of the payments.
        let (first, last) = days;
        let in_year = |of: &str| first_of.parse(&format!("{text} {}", of.get(..4)?));
        let own =
            in_year(first).filter(|d| (first.min(last)..=first.max(last)).contains(&d.as_str()));
        first_of.parse(text).or(own).or_else(|| in_year(last))
    };
    let lines = around.rows;
    balances::settle(&around.claims, &balances::Around { lines, days }, &day)
}

/// Payments below the end balance, or above the start, are none of this statement: standing
/// orders, or what comes next month. Only the balances or the user can say that they are.
pub(super) fn doubt_outside(
    raws: &mut [Raw],
    grid: &Grid,
    claims: &[balances::Claim],
    (start, end): (Option<usize>, Option<usize>),
) {
    let (first, last) = days(raws);
    let is_turned = first > last;
    for (claim, is_below) in [(start, is_turned), (end, !is_turned)] {
        let Some(line) = claim.map(|i| claims[i].line) else {
            continue;
        };
        let is_out = |raw: &Raw| (grid.at[raw.at] > line) == is_below;
        // A summary above or below all payments is about all of them.
        if (raws.iter())
            .filter(|r| !r.not_booked && !r.is_total)
            .all(is_out)
        {
            continue;
        }
        for raw in raws.iter_mut().filter(|r| is_out(r)) {
            (raw.is_total, raw.elsewhere) = (true, true);
        }
    }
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
    let is_left_out = choices.total_rows.as_deref() == Some("skip");
    let is_payment = choices.total_rows.as_deref() == Some("import");
    let payments = || {
        raws.iter()
            .filter(|r| is_payment || !r.is_total || r.elsewhere && !is_left_out)
    };
    let row_lines: Vec<usize> = payments().map(|r| grid.at[r.at]).collect();
    let mut booked = payments().filter(|r| !r.not_booked).map(|r| grid.at[r.at]);
    let first_row = booked.next().unwrap_or(0);
    let last_row = booked.next_back().unwrap_or(first_row);
    let mut period_text: Option<(String, String)> = None;
    // "Your fees for the period … are below": maybe of another one.
    let mut in_sentence: Option<(String, String)> = None;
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
            let found = line.cells.iter().find_map(|c| header_period(&c.text));
            period_text = period_text.or(found.map(|f| f.1));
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
            let found =
                period_in(&text).or_else(|| line.cells.iter().find_map(|c| period_in(&c.text)));
            // "… for the period October 01, 2026 -", and its end on the next line.
            let next = table.lines.get(i + 1).filter(|l| l.page == line.page);
            let next = next.filter(|_| found.is_none() && text.trim_end().ends_with(['-', '–']));
            let found = found.or_else(|| period_in(&format!("{text} {}", full_text(next?))));
            match is_only_period(&text) {
                true => period_text = period_text.or(found),
                false => in_sentence = in_sentence.or(found),
            }
            years.extend(dates_in(&text).iter().filter_map(|d| {
                let date = parse_date(d, true).or_else(|| parse_date(d, false))?;
                // The 26 of "26-03-02" can be anything.
                d.contains(&date[..4])
                    .then(|| date[..4].parse::<i64>().ok())?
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
    // Not if the file was made later than the year that follows from it.
    let is_newest = |p: &(String, String)| {
        let end = parse_date(&p.1, true).or_else(|| parse_date(&p.1, false));
        let year = end.and_then(|d| d[..4].parse::<i64>().ok());
        year >= years.iter().max().copied()
    };
    period_text = period_text.or(in_sentence.filter(is_newest));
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
    let is_apart = |first: First| {
        let read = |d: &String| first.parse(d);
        let end = period_text.as_ref().and_then(|(_, to)| read(to));
        end.zip(statement_date.as_ref().and_then(read))
            .is_some_and(|(a, b)| {
                month_before(&month_before(a.as_str().max(b.as_str()))).as_str()
                    > a.as_str().min(b.as_str())
            })
    };
    if [First::Day, First::Month, First::Year]
        .into_iter()
        .all(is_apart)
    {
        (period_text, statement_date) = (None, None);
    }
    let (pages_missing, pages_complete) = match table.is_pdf {
        true => pages(table),
        false => (false, false),
    };
    Ok(Surroundings {
        rows: (first_row, last_row),
        period: period_text,
        date: statement_date,
        years,
        claims,
        currency: file_currency,
        pages_missing,
        pages_complete,
        cards: cards(&grid.columns, raws),
    })
}
