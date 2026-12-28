//! Every column of the file is used, or known to do no harm. What a column holds counts as
//! much as its header.

use super::{cell, header_field, is_amount, is_date, mark, only_mark, Field, Line, Raw};
use super::{List, BOOKED, KINDS, NOT_BOOKED};
use std::collections::BTreeMap;

/// A cell that says only in or out: "CR", "D", "+".
fn is_mark(text: &str) -> bool {
    ["+", "-"].contains(&text.trim()) || only_mark(text).is_some()
}

/// "Info", with "Umsatz vorgemerkt" beside a payment that isn't booked yet.
pub(super) fn find_status(fields: &mut BTreeMap<Field, usize>, lines: &[(&Line, Vec<String>)]) {
    let is = |list: List, c: &str| list.has(&c.to_lowercase());
    let has_date = |cells: &&Vec<String>| is_date(cell(cells, fields.get(&Field::Date)));
    let rows: Vec<_> = lines.iter().map(|(_, c)| c).filter(has_date).collect();
    let status = (0..rows.first().map_or(0, |r| r.len())).find(|i| {
        let filled = || {
            rows.iter()
                .map(|r| cell(r, Some(i)))
                .filter(|c| !c.is_empty())
        };
        !fields.values().any(|f| f == i)
            && filled().all(|c| is(NOT_BOOKED, c) || is(BOOKED, c))
            && filled().any(|c| is(NOT_BOOKED, c))
    });
    if let Some(i) = status {
        fields.entry(Field::Status).or_insert(i);
    }
}

/// Corrects what the header said, from what stands below it.
pub(super) fn settle(
    fields: &mut BTreeMap<Field, usize>,
    columns: &[String],
    lines: &[(&Line, Vec<String>)],
) {
    use Field::*;
    let Some(&date) = fields.get(&Date) else {
        return;
    };
    let rows: Vec<&Vec<String>> = lines
        .iter()
        .map(|(_, cells)| cells)
        .filter(|cells| {
            // Some banks print a date only once.
            let is_paid = |f: &Field| {
                fields
                    .get(f)
                    .is_some_and(|i| is_amount(cell(cells, Some(i))))
            };
            is_date(cell(cells, Some(&date))) || [Debit, Credit, Amount].iter().any(is_paid)
        })
        .collect();
    let column = |i: usize| {
        rows.iter()
            .map(move |r| cell(r, Some(&i)))
            .filter(|c| !c.is_empty())
    };
    let all = |i: usize, is: &dyn Fn(&str) -> bool| column(i).next().is_some() && column(i).all(is);

    // "Debit/Credit" can hold the amount itself.
    if let Some(&at) = fields.get(&Mark) {
        if all(at, &is_amount) {
            fields.remove(&Mark);
            fields.entry(Amount).or_insert(at);
        }
    }
    // Behind the balance, where the amounts say in or out themselves, it is the balance's.
    let behind = fields.get(&Balance).map(|b| b + 1);
    let is_signed = |i: &usize| {
        column(*i).any(|c| c.starts_with(['-', '(']) || c.ends_with('-') || mark(c).is_some())
    };
    // So it is if it is empty wherever the balance is.
    let goes_with_balance = |m: &usize| {
        let is_empty = |r: &Vec<String>, i: usize| cell(r, Some(&i)).is_empty();
        let pairs = || {
            rows.iter()
                .map(|r| (is_empty(r, *m), is_empty(r, m.saturating_sub(1))))
        };
        pairs().all(|(a, b)| a == b) && pairs().any(|(a, _)| a)
    };
    if fields
        .get(&Mark)
        .is_some_and(|m| Some(*m) == behind && all(*m, &is_mark))
        && (fields.contains_key(&Debit) && fields.contains_key(&Credit)
            || fields.get(&Amount).is_some_and(is_signed)
            || fields.get(&Mark).is_some_and(goes_with_balance)
            || (0..columns.len()).any(|i| all(i, &is_mark) && !fields.values().any(|f| *f == i)))
    {
        fields.remove(&Mark);
    }
    // "Transaction" above "DEBIT" and "CREDIT", and the name in "Details".
    let is_kind = |c: &str| {
        let mut words = c
            .split(|c: char| !c.is_alphabetic())
            .filter(|w| !w.is_empty());
        words.all(|w| KINDS.has(&w.to_lowercase()))
    };
    if fields.get(&Description).is_some_and(|i| all(*i, &is_kind)) {
        let is_name = |i: &usize| {
            !fields.values().any(|f| f == i)
                && header_field(&columns[*i]) == Some(Description)
                && column(*i).any(|c| !is_kind(c))
        };
        let name = (0..columns.len()).find(is_name);
        fields.extend(name.map(|i| (Description, i)));
    }
    let has_amount = [Debit, Credit, Amount]
        .iter()
        .any(|f| fields.contains_key(f));
    for i in 0..columns.len() {
        if !all(i, &is_mark) || fields.values().any(|f| *f == i) {
            continue;
        }
        // The mark behind a balance is about the balance.
        if i > 0 && fields.get(&Balance) == Some(&(i - 1)) {
            fields.insert(BalanceMark, i);
        } else if has_amount && !fields.contains_key(&Mark) {
            fields.insert(Mark, i);
        }
    }
    let name = |f: &Field| {
        fields
            .get(f)
            .and_then(|i| columns.get(*i))
            .map_or(String::new(), |c| c.to_lowercase())
    };
    // Without the fee already.
    if name(&Amount)
        .split(|c: char| !c.is_alphabetic())
        .any(|w| w == "net")
    {
        fields.remove(&Fee);
    }
    // The same amount twice: signed, and in columns of its own.
    if let (Some(&amount), Some(&debit), Some(&credit)) =
        (fields.get(&Amount), fields.get(&Debit), fields.get(&Credit))
    {
        let plain = |c: &str| c.trim().trim_start_matches(['-', '+']).trim().to_string();
        let same = |r: &&Vec<String>| {
            let sides: Vec<String> = [debit, credit]
                .iter()
                .map(|i| plain(cell(r, Some(i))))
                .filter(|c| !c.is_empty())
                .collect();
            let own = plain(cell(r, Some(&amount)));
            sides.is_empty() || sides.contains(&own)
        };
        if rows.iter().all(same) {
            fields.remove(&Amount);
        }
    }
}

/// The direction that a column behind the balance says, if it says the same in each line. It can
/// be about the balance as well.
pub(super) fn open_mark(
    fields: &BTreeMap<Field, usize>,
    lines: &[(&Line, Vec<String>)],
) -> Option<&'static str> {
    let at = fields.get(&Field::Mark)?;
    if fields.get(&Field::Balance)? + 1 != *at {
        return None;
    }
    let marks = lines.iter().map(|(_, cells)| cell(cells, Some(at)));
    let mut marks = marks.filter(|c| !c.is_empty()).map(only_mark);
    let first = marks.next()??;
    marks.all(|m| m == Some(first)).then_some(first)
}

/// Words of a header whose numbers are no money of this account.
const HARMLESS: &str = "no nr num number id ref reference serial seq sequence sr sl ser s unit units qty quantity point points reward rewards \
    count code sort branch br init sol card account cheque check chq slip rate year month week day page time mcc \
    date local original foreign intl international source transaction zip postcode phone exchange";

/// Columns that hold a mark or a number like an amount, and that nothing explains.
pub(super) fn unclear(
    columns: &[String],
    unused: &[usize],
    raws: &[&Raw],
    money: &dyn Fn(&str) -> Result<Option<i64>, String>,
) -> Vec<usize> {
    let is_unclear = |i: &usize| {
        let header = columns[*i].to_lowercase();
        let mut words = header
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty());
        let cells: Vec<&str> = raws
            .iter()
            .map(|r| cell(&r.row.cells, Some(i)))
            .filter(|c| !c.is_empty())
            .collect();
        if cells.is_empty() {
            return false;
        }
        if cells.iter().all(|c| is_mark(c)) {
            return true;
        }
        // The amount once more.
        let is_own = |r: &&Raw| {
            let value = money(cell(&r.row.cells, Some(i))).ok().flatten();
            value.is_none_or(|v| v.abs() == r.row.amount)
        };
        if raws.iter().all(is_own) {
            return false;
        }
        // "Net amount" is without the fee already.
        let is_net = columns.iter().any(|c| c.to_lowercase().starts_with("net"));
        if is_net && header_field(&columns[*i]) == Some(Field::Fee) {
            return false;
        }
        let is_zero = |c: &&str| !c.contains(|c: char| ('1'..='9').contains(&c));
        // "Value" with dates is the second date. "3.20" can be both.
        !cells.iter().any(|c| is_date(c) && !is_amount(c))
            && 2 * cells.iter().filter(|c| is_amount(c)).count() > cells.len()
            && !cells.iter().all(is_zero)
            && !words.any(|w| {
                HARMLESS
                    .split_whitespace()
                    .any(|h| h == w.trim_end_matches(|c: char| c.is_ascii_digit()))
            })
            && header_field(&columns[*i]) != Some(Field::Date)
    };
    unused.iter().copied().filter(is_unclear).collect()
}
