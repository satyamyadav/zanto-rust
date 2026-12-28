//! What a line of its own says about the payments below it.

use super::*;

/// What a line of its own says about the payments below it.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Section {
    /// They have this direction.
    Money(&'static str),
    NotBooked,
    /// Balances of the day, and no payments.
    Daily,
    /// Rates or plans, and no payments.
    Other,
}

/// "Add-on card 5123XXXXXXXX9929": the payments of another card of the same account.
fn is_card_title(line: &Line) -> bool {
    let mut filled = line.cells.iter().filter(|c| !printed(&c.text).is_empty());
    let only = filled.next().filter(|_| filled.next().is_none());
    only.is_some_and(|c| {
        let digits = |w: &str| w.chars().filter(char::is_ascii_digit).count() >= 4;
        let text = c.text.to_lowercase();
        text.contains("card") && !dates_begin(&text) && text.split_whitespace().any(digits)
    })
}

/// "Online and Electronic Banking Deductions": nothing but the words of a heading, and one way.
fn direction_of(title: &str) -> Option<&'static str> {
    // On a card these are money in.
    if title == "electronic payments" {
        return Some("out");
    }
    let words = || {
        title
            .split(|c: char| !c.is_alphabetic())
            .filter(|w| !w.is_empty())
    };
    let has = |list: List| words().any(|w| list.has(w));
    let all = [IN_SUMS, OUT_SUMS, HEADING_WORDS];
    if !words().all(|w| all.iter().any(|l| l.has(w))) {
        return None;
    }
    match (has(IN_SUMS), has(OUT_SUMS)) {
        (true, false) => Some("in"),
        (false, true) => Some("out"),
        _ => None,
    }
}

/// `None`: no heading. `Some(None)`: one that ends the section above it.
pub(super) fn heading(line: &Line, is_card: bool) -> Option<Option<Section>> {
    let mut cells = line.cells.iter().filter(|c| !printed(&c.text).is_empty());
    // "Other Deductions   There was 1 Other Deduction totaling $7.00."
    let is_sentence = |c: &Cell| c.text.split_whitespace().count() > 5;
    let text = cells
        .next()
        .filter(|_| cells.all(is_sentence))?
        .text
        .to_lowercase();
    let text = text
        .replace('&', "and")
        .replace("continued", "")
        .replace("installment", "instalment");
    // "Schedule of charges (from 1 November)"
    let text = text
        .split_once(" (")
        .map_or(text.as_str(), |(title, _)| title);
    // "Pending from 1 April 2026 to 30 April 2026"
    let text = match text.split_once(" from ") {
        Some((title, rest)) if period_in(rest).is_some() => title,
        _ => text,
    };
    let text = text
        .trim_end_matches(|c: char| !c.is_alphabetic())
        .trim_start();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    // "Daily balance: 957.00" is a balance itself.
    let has_digit = |c: &Cell| c.text.contains(|c: char| c.is_ascii_digit());
    let section = if IN_HEADINGS.has(&text) || is_card && text == "payments" {
        Section::Money("in")
    } else if OUT_HEADINGS.has(&text) {
        Section::Money("out")
    } else if LATER_HEADINGS.has(&text) {
        Section::NotBooked
    } else if OTHER_HEADINGS.has(&text) {
        Section::Other
    } else if DAILY_HEADINGS.has(&text) && !line.cells.iter().any(has_digit) {
        Section::Daily
    } else if BOOKED_HEADINGS.has(&text) {
        return Some(None);
    } else if let Some(direction) = direction_of(&text) {
        Section::Money(direction)
    } else {
        return None;
    };
    Some(Some(section))
}

/// The headings of the file, for each line of the table.
pub(super) struct Headings {
    /// What the heading above it says.
    pub(super) section: Vec<Option<Section>>,
    /// The one that ended above it with something zanto doesn't know: it may still go on.
    pub(super) after: Vec<Option<Section>>,
    /// A known heading stands above the header of its table.
    pub(super) named: Vec<bool>,
    /// The lines that are a heading.
    pub(super) at: Vec<usize>,
    /// It is about points.
    pub(super) is_points: Vec<bool>,
    /// At the top of a page stands something that is a heading, or a part of a name.
    pub(super) is_name_unsure: bool,
}

pub(super) fn headings(r: &Reader) -> Headings {
    let (table, is_card, grid, fields) = (r.table, r.is_card, &r.grid, &r.fields);
    // The heading above each line.
    let mut section = None;
    let mut headings: Vec<usize> = Vec::new();
    // "TRANSFER" and below it "Scheduled payments", both in the column for names: that is a name.
    // At the top of a page it can be either.
    let mut is_top_name = false;
    let name = fields.get(&Description);
    let is_only_name = |n: usize| {
        let mut filled = grid.lines[n].1.iter().enumerate();
        filled.all(|(c, text)| text.is_empty() || Some(&c) == name)
    };
    let is_paid = |n: usize| {
        let get = |f| r.get(&grid.lines[n].1, f);
        let has_amount = [Debit, Credit, Amount].iter().any(|f| is_amount(get(*f)));
        let name = get(Description);
        // "Total Energies" is a shop.
        has_amount && (!TOTALS.starts(name) || !is_sum_only(name))
    };
    // For each line, the last one above it that is more than a name, and the last payment.
    let (mut other, mut paid) = (None, None);
    let above: Vec<(Option<usize>, Option<usize>)> = (0..grid.lines.len())
        .map(|n| {
            let found = (other, paid);
            other = if is_only_name(n) { other } else { Some(n) };
            paid = if is_paid(n) { Some(n) } else { paid };
            found
        })
        .collect();
    let mut is_wrapped = |i: usize| {
        let Ok(n) = grid.at.binary_search(&i) else {
            return false;
        };
        // Below a name stands no payment without one.
        let is_nameless = grid.lines.get(n + 1).is_some_and(|(_, cells)| {
            let has_amount = [Debit, Credit, Amount]
                .iter()
                .any(|f| is_amount(r.get(cells, *f)));
            has_amount && is_date(r.get(cells, Date)) && r.get(cells, Description).is_empty()
        });
        if name == Some(&0) || is_nameless || !is_only_name(n) {
            return false;
        }
        let page = |n: usize| grid.lines[n].0.page;
        let (other, payment) = above[n];
        is_top_name |= payment.is_some_and(|a| page(a) != page(n));
        // A name goes on where it began.
        let start = |n: usize| grid.lines[n].0.cells.iter().map(|c| c.x0);
        let is_below = |a: usize| {
            let size = grid.lines[n].0.size;
            let own = start(n).next().unwrap_or(0.0);
            !table.is_pdf || start(a).any(|x| (x - own).abs() < size)
        };
        other.is_some_and(|a| is_paid(a) && page(a) == page(n) && is_below(a))
    };
    // One text where the dates stand, right above a header or a payment: a title that zanto
    // doesn't know. At the edge of a page it can be the name of the bank.
    let is_unknown_title = |i: usize| {
        let line = &table.lines[i];
        let next = table.lines.get(i + 1).filter(|l| l.page == line.page);
        let is_begin = i == 0 || table.lines[i - 1].page != line.page;
        let mut filled = line.cells.iter().filter(|c| !c.text.trim().is_empty());
        let only = filled.next().filter(|_| filled.next().is_none());
        !is_begin
            && only.is_some_and(|c| {
                c.text.contains(char::is_alphabetic) && numbers(r, &c.text).is_empty()
            })
            && next.is_some_and(|l| {
                grid.is_header[i + 1] || l.cells.iter().any(|c| dates_begin(&c.text))
            })
            && grid
                .at
                .binary_search(&i)
                .is_ok_and(|n| !r.get(&grid.lines[n].1, Date).is_empty())
    };
    let is_row = |line: &Line| {
        let mut cells = line.cells.iter();
        cells.any(|c| dates_begin(&c.text) || !numbers(r, &c.text).is_empty())
    };
    let mut after: Vec<Option<Section>> = Vec::new();
    let mut ended = None;
    // The page of the last line below the heading.
    let mut last_page = None;
    let sections: Vec<Option<Section>> = (0..table.lines.len())
        .map(|i| {
            let page = table.lines[i].page;
            // "Pending" in the column for it is about one payment.
            let place = grid.at.binary_search(&i);
            let is_status = place.is_ok_and(|n| !r.get(&grid.lines[n].1, Status).is_empty());
            // Right above a header it is a title, wherever it stands.
            let next = table.lines.get(i + 1).filter(|l| l.page == page);
            let is_title = next.is_some_and(|_| grid.is_header[i + 1]);
            let found = heading(&table.lines[i], is_card);
            let found = found.filter(|_| is_title || !is_status && !is_wrapped(i));
            if let Some(found) = found {
                (section, ended, last_page) = (found, None, None);
                headings.push(i);
            } else if last_page == Some(page) && (grid.is_header[i] || is_unknown_title(i)) {
                ended = section.take().or(ended);
                last_page = None;
            } else if last_page.is_some()
                && grid.is_header[i]
                && matches!(section, Some(Section::Daily | Section::Other))
            {
                section = None;
            } else if !grid.is_header[i] && is_row(&table.lines[i]) {
                last_page = Some(page);
            }
            after.push(ended);
            section
        })
        .collect();
    let mut last = false;
    let mut is_named = false;
    let named = (0..table.lines.len())
        .map(|i| {
            if headings.binary_search(&i).is_ok() || is_card_title(&table.lines[i]) {
                (last, is_named) = (true, true);
            } else if grid.is_header[i] {
                is_named = std::mem::take(&mut last);
            }
            is_named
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
    Headings {
        section: sections,
        after,
        named,
        at: headings,
        is_points,
        is_name_unsure: is_top_name,
    }
}
