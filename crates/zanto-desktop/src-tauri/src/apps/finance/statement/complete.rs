//! Notices a CSV or Excel file that stops in the middle: a payment at its edge says less than
//! all the others do.

use super::{cell, is_date, printed, Field, Kind, Line, Raw, MONEY};
use std::collections::BTreeMap;

/// Digits or letters at the end: 4 for "02/09/2026", 2 for "2026-09-02" and "1,250.00".
fn tail(text: &str) -> usize {
    let text = text.trim();
    text.chars()
        .rev()
        .take_while(|c| c.is_alphanumeric())
        .count()
}

/// The signs between its digits.
fn parts(text: &str) -> usize {
    let text = text.trim().trim_start_matches('-');
    text.matches(['.', '/', '-', ':']).count()
}

/// "02/09/2026" as "99/99/9999".
fn shape(text: &str) -> String {
    let sign = |c: char| match c {
        c if c.is_ascii_digit() => '9',
        c if c.is_alphabetic() => 'a',
        c => c,
    };
    text.chars().map(sign).collect()
}

/// How short lines below a table begin.
const BELOW: [&str; 14] = [
    "",
    "end",
    "page",
    "total",
    "totals",
    "note",
    "notes",
    "generated",
    "printed",
    "created",
    "statement",
    "copyright",
    "disclaimer",
    "thank",
];

/// The line on which the file is cut off, if it is. `width`: cells of the header.
pub(super) fn cut_line(
    lines: &[(&Line, Vec<String>)],
    kinds: &[Kind],
    raws: &[Raw],
    fields: &BTreeMap<Field, usize>,
    width: usize,
    typed_numbers: bool,
) -> Option<usize> {
    let end = lines.len().checked_sub(1)?;
    let cells = |i: usize| &lines[i].1;
    let get = |i: usize, field| printed(cell(cells(i), fields.get(&field)));
    let booked = |i: &usize| raws.iter().any(|r| r.at == *i && !r.not_booked);
    let paid: Vec<usize> = raws.iter().map(|r| r.at).collect();
    let others = |i: usize| paid.iter().copied().filter(move |o| *o != i);
    let first = *paid.first()?;

    // Fewer cells than every other payment, and than the header.
    let is_short = |i: usize| {
        let least = others(i).map(|o| cells(o).len()).min().unwrap_or(width);
        cells(i).len() < least.min(width.max(1))
    };
    let begins = |i: usize| cells(i).first().map_or("", |c| c.trim());
    // "09/0" or "tx_00" begins like the payments do. A note below the table doesn't.
    // "Corner sh" in the column for names, if it doesn't end the statement.
    let is_name = |i: usize| {
        let words: Vec<String> = begins(i).split(' ').map(str::to_lowercase).collect();
        fields.get(&Field::Description) == Some(&0)
            && cells(i).len() == 1
            && matches!(kinds[i], Kind::Text)
            && (1..5).contains(&words.len())
            && !BELOW.contains(&words[0].trim_matches(|c: char| !c.is_alphanumeric()))
            && !begins(i).ends_with(['.', ':', '*'])
    };
    // "Corner shop,114" where the others have "Name,1037,…". An amount can also be a sum.
    let is_money = |k: usize| MONEY.iter().any(|f| fields.get(f) == Some(&k));
    let has_alike = |i: usize, o: usize| {
        let mut pairs = cells(i).iter().zip(cells(o)).enumerate().skip(1);
        pairs.any(|(k, (own, other))| {
            own.contains(|c: char| c.is_ascii_digit())
                && !is_money(k)
                && shape(other).starts_with(&shape(own))
        })
    };
    let is_payment = |i: usize| {
        let begins_alike = |o: usize| shape(begins(o)).starts_with(&shape(begins(i)));
        // "Debi" where others say "Debit", "Ma" where they say "Mar 16".
        let is_word_cut = |o: usize| {
            let own = begins(i);
            !own.is_empty() && begins(o).starts_with(own)
                || own.len() < 4 && begins_alike(o) && is_date(begins(o))
        };
        paid.contains(&i)
            || begins(i).contains(|c: char| c.is_ascii_digit()) && others(i).any(begins_alike)
            || others(i).any(is_word_cut)
            || others(i).any(|o| has_alike(i, o))
            || is_name(i)
            || cells(i).iter().any(|c| is_date(c))
            // The rest of a name, or half a payment: all the other lines are whole.
            || begins(i).is_empty() && (first..i).all(|j| cells(j).len() >= width)
    };
    // No empty line and no note between it and the last payment.
    let follows = |i: usize| {
        others(i).next_back().is_some_and(|o| {
            let step = |j: usize| lines[j].0.number + 1 == lines[j + 1].0.number;
            (o..i).all(step) && (o..i).all(|j| cells(j).len() >= width)
        })
    };
    if is_short(end) && is_payment(end) && (paid.contains(&end) || follows(end)) {
        return Some(end);
    }

    // No balance, where every other payment has one.
    let has_balance = |i: usize| !get(i, Field::Balance).is_empty();
    let is_alone = |i: usize| {
        let rest: Vec<usize> = others(i).filter(booked).collect();
        booked(&i) && !has_balance(i) && rest.len() > 1 && rest.into_iter().all(has_balance)
    };
    if let Some(i) = [end, first]
        .into_iter()
        .find(|i| paid.contains(i) && is_alone(*i))
    {
        return Some(i);
    }

    // "21" or "02/09/20" in the last cell, where all the others go on. A cut balance is noticed
    // because it doesn't add up.
    if typed_numbers || !paid.contains(&end) {
        return None;
    }
    let last = cells(end).iter().rposition(|c| !c.trim().is_empty())?;
    let is_amount = [Field::Debit, Field::Credit, Field::Amount]
        .iter()
        .any(|f| fields.get(f) == Some(&last));
    let own = cell(cells(end), Some(&last));
    let rest: Vec<&str> = others(end)
        .map(|o| cell(cells(o), Some(&last)))
        .filter(|c| !c.is_empty())
        .collect();
    let is_day = rest.iter().all(|c| is_date(c) && c.len() >= 8);
    let goes_on = |c: &&str| tail(c) > tail(own) || parts(c) > parts(own);
    // One bank writes 100 for 100.00: a few others say nothing.
    let enough = if is_day { 1 } else { 3 };
    let is_cut = rest.len() >= enough && rest.iter().all(goes_on);
    ((is_day || is_amount) && is_cut).then_some(end)
}
