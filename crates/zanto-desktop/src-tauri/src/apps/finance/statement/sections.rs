//! What a line of its own says about the payments below it.

use super::*;

/// What a line of its own says about the payments below it.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Section {
    /// They have this direction.
    Money(&'static str),
    NotBooked,
    /// Rates or balances of the day, and no payments.
    Other,
}

/// `None`: no heading. `Some(None)`: one that ends the section above it.
pub(super) fn heading(line: &Line, is_card: bool) -> Option<Option<Section>> {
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
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    // "Daily balance: 957.00" is a balance itself.
    let has_digit = |c: &Cell| c.text.contains(|c: char| c.is_ascii_digit());
    let section = if IN_HEADINGS.has(&text) || is_card && text == "payments" {
        Section::Money("in")
    } else if OUT_HEADINGS.has(&text) {
        Section::Money("out")
    } else if LATER_HEADINGS.has(&text) {
        Section::NotBooked
    } else if OTHER_HEADINGS.has(&text) && !line.cells.iter().any(has_digit) {
        Section::Other
    } else if BOOKED_HEADINGS.has(&text) {
        return Some(None);
    } else {
        return None;
    };
    Some(Some(section))
}

/// The headings of the file, for each line of the table.
pub(super) struct Headings {
    /// What the heading above it says.
    pub(super) section: Vec<Option<Section>>,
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
    Headings {
        section: sections,
        at: headings,
        is_points,
        is_name_unsure: is_top_name,
    }
}
