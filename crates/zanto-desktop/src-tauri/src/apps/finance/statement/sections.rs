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
