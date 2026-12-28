//! Why a payment of a scanned statement needs a second look: what the readings didn't agree on,
//! and what doesn't fit the rest of the file. And where it is on the page.

use super::statement::{net, Row, Statement};
use crate::scan::{Picture, Variant};

/// Per row of `s`: the reason ("" if none) and the place, as a part of the page's height.
pub(super) fn marks(
    s: &Statement,
    read: &Variant,
    pictures: &[Picture],
) -> Vec<(String, Option<f64>)> {
    let rows = &s.rows;
    let ys: Vec<Option<f64>> = rows
        .iter()
        .map(|r| {
            read.table
                .lines
                .iter()
                .find(|l| l.page == r.page && l.number == r.line)
                .map(|l| l.y)
        })
        .collect();
    let mut why: Vec<Vec<String>> = vec![Vec::new(); rows.len()];
    for d in &read.doubts {
        let on_page = || {
            rows.iter()
                .zip(&ys)
                .enumerate()
                .filter_map(|(i, (r, y))| y.filter(|_| r.page == d.page).map(|y| (i, y - d.y)))
        };
        let mut hit: Vec<usize> = on_page()
            .filter(|(_, off)| off.abs() <= 5.0)
            .map(|(i, _)| i)
            .collect();
        if hit.is_empty() {
            // Between two payments: a name or an amount can be above or below its line.
            let before = on_page()
                .filter(|(_, off)| (-30.0..0.0).contains(off))
                .max_by(|a, b| a.1.total_cmp(&b.1));
            let after = on_page()
                .filter(|(_, off)| (0.0..=14.0).contains(off))
                .min_by(|a, b| a.1.total_cmp(&b.1));
            hit = before.into_iter().chain(after).map(|(i, _)| i).collect();
        }
        for i in hit {
            why[i].push(d.why.clone());
        }
    }
    unfitting(rows, s.period.as_ref(), &mut why);
    rows.iter()
        .zip(ys)
        .zip(why)
        .map(|((r, y), mut why)| {
            why.dedup();
            why.truncate(3);
            let height = pictures
                .get(r.page.saturating_sub(1) as usize)
                .map(|p| p.height);
            (
                why.join(". "),
                y.zip(height).map(|(y, h)| (y / h).clamp(0.0, 1.0)),
            )
        })
        .collect()
}

/// The digits after the separator of a printed amount.
fn decimals_of(cell: &str) -> Option<usize> {
    let t = cell.trim_matches(|c: char| !c.is_ascii_digit());
    let (whole, cents) = t.split_at(t.rfind(['.', ','])?);
    let cents = &cents[1..];
    ((2..=3).contains(&cents.len())
        && cents.bytes().all(|b| b.is_ascii_digit())
        && !whole.is_empty()
        && whole
            .bytes()
            .all(|b| b.is_ascii_digit() || b == b',' || b == b'.'))
    .then_some(cents.len())
}

fn unfitting(rows: &[Row], period: Option<&(String, String)>, why: &mut [Vec<String>]) {
    let rising = rows.windows(2).filter(|p| p[1].date > p[0].date).count();
    let falling = rows.windows(2).filter(|p| p[1].date < p[0].date).count();
    for i in 1..rows.len() {
        let (a, b) = (&rows[i - 1].date, &rows[i].date);
        if if rising >= falling { b < a } else { b > a } {
            why[i - 1].push("The dates are out of order here".into());
            why[i].push("The dates are out of order here".into());
        }
    }
    let used: Vec<Vec<usize>> = rows
        .iter()
        .map(|r| r.cells.iter().filter_map(|c| decimals_of(c)).collect())
        .collect();
    let three =
        used.iter().flatten().filter(|n| **n == 3).count() * 2 > used.iter().flatten().count();
    let usual = if three { 3 } else { 2 };
    for (i, r) in rows.iter().enumerate() {
        if period.is_some_and(|(from, to)| r.date < *from || r.date > *to) {
            why[i].push("The date is outside the statement's period".into());
        }
        if used[i].iter().any(|n| *n != usual) {
            why[i].push("This amount has other decimals than the rest".into());
        }
    }
    // Balances beside the payments, oldest first or newest first.
    let fits = |older: &Row, newer: &Row| {
        Some(older.balance? + net(newer.amount, newer.direction)? == newer.balance?)
    };
    let count = |newest_first: bool| {
        rows.windows(2)
            .filter(|p| if newest_first { fits(&p[1], &p[0]) } else { fits(&p[0], &p[1]) } == Some(true))
            .count()
    };
    let newest_first = count(true) > count(false);
    for i in 1..rows.len() {
        let (older, newer) = if newest_first { (i, i - 1) } else { (i - 1, i) };
        if fits(&rows[older], &rows[newer]) == Some(false) {
            why[newer].push("The balance printed after it doesn't fit".into());
        }
    }
}
