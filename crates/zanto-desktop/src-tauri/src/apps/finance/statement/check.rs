//! Do the balances prove the rows, and which way does each amount go?

use super::*;

#[derive(Debug, Clone, PartialEq)]
pub(in super::super) struct Check {
    /// `verified`, `unverified` or `held`.
    pub(in super::super) status: &'static str,
    /// The first row that doesn't fit, or `None` for the closing balance.
    pub(in super::super) row: Option<usize>,
    pub(in super::super) expected: Option<i64>,
    pub(in super::super) printed: Option<i64>,
    /// Given, or worked out from the first printed balance.
    pub(in super::super) opening: Option<i64>,
    pub(in super::super) opening_confirmed: bool,
    /// The balance after the last row.
    pub(in super::super) end: Option<i64>,
}

impl Check {
    /// Balances that fit are no proof if something in the file wasn't understood.
    pub(in super::super) fn doubt(&mut self, is_doubtful: bool) {
        if is_doubtful && self.status == "verified" {
            self.status = "unverified";
        }
    }
}

/// `rows` holds each row's signed amount (`None`: direction unknown) and printed balance.
pub(in super::super) fn check(
    opening: Option<i64>,
    closing: Option<i64>,
    rows: &[(Option<i64>, Option<i64>)],
) -> Check {
    let mut out = Check {
        status: "held",
        row: None,
        expected: None,
        printed: None,
        opening,
        opening_confirmed: opening.is_some(),
        end: None,
    };
    if let Some(i) = rows.iter().position(|(net, _)| net.is_none()) {
        out.row = Some(i);
        return out;
    }
    let net = |rows: &[(Option<i64>, Option<i64>)]| rows.iter().filter_map(|r| r.0).sum::<i64>();
    let first_printed = rows.iter().position(|(_, balance)| balance.is_some());
    // Only what stands between two balances is proven. Of a file that begins without one, the
    // first row can't be; the window says so. More than that is too much.
    let unproven = opening.is_none() && first_printed.is_some_and(|i| i > 0);
    // Without an opening balance, the first printed one can't be checked itself.
    let (start, first_checked) = match (opening, first_printed, closing) {
        (Some(o), _, _) => (o, 0),
        (None, Some(i), _) => (rows[i].1.unwrap_or(0) - net(&rows[..=i]), i + 1),
        (None, None, Some(c)) => (c - net(rows), rows.len() + 1),
        (None, None, None) => {
            out.status = "unverified";
            return out;
        }
    };
    out.opening = Some(start);

    let mut running = start;
    let mut checked = false;
    let mut last_checked = first_checked;
    for (i, (net, balance)) in rows.iter().enumerate() {
        running += net.unwrap_or(0);
        let Some(printed) = balance else { continue };
        if *printed != running {
            (out.row, out.expected, out.printed) = (Some(i), Some(running), Some(*printed));
            return out;
        }
        if i >= first_checked {
            checked = true;
            last_checked = i + 1;
        }
    }
    out.end = Some(running);
    if let Some(closing) = closing.filter(|_| last_checked <= rows.len()) {
        if closing != running {
            (out.expected, out.printed) = (Some(running), Some(closing));
            return out;
        }
        checked = true;
        last_checked = rows.len();
    }
    out.status = if checked && last_checked == rows.len() && !unproven {
        "verified"
    } else {
        "unverified"
    };
    out
}

pub(super) type Rows = Vec<Row>;

/// Balances say nothing about the rows up to the first one, if the opening balance is unknown.
/// So they settle no doubt there.
pub(super) fn covers(
    opening: Option<i64>,
    rows: &[Row],
    raws: &[&Raw],
    doubtful: &dyn Fn(&Raw) -> bool,
) -> bool {
    let first = rows.iter().position(|r| r.balance.is_some());
    let unknown = &rows[..first.map_or(rows.len(), |i| i + 1)];
    opening.is_some()
        || !raws
            .iter()
            .any(|raw| doubtful(raw) && unknown.iter().any(|r| r.position == raw.row.position))
}

/// Nothing but the balances above and below a line proves that it isn't a payment, or its own
/// balance, if it is the one above it once more.
/// The same goes for a row of another table whose balance follows from nothing here.
pub(super) fn leaves_out(
    opening: Option<i64>,
    closing: Option<i64>,
    rest: &[Row],
    all: &[&Raw],
) -> bool {
    let (first, last) = match rest {
        [first, .., last] => (first.position, last.position),
        _ => return opening.is_some() && closing.is_some(),
    };
    let (above, below) = match first > last {
        true => (closing, opening),
        false => (opening, closing),
    };
    let printed = || rest.iter().filter(|r| r.balance.is_some());
    all.iter()
        .map(|raw| (&raw.row, raw.elsewhere))
        .filter(|(row, _)| rest.iter().all(|r| r.position != row.position))
        .all(|(row, elsewhere)| {
            let before = printed().filter(|r| r.position < row.position);
            let last = before.max_by_key(|r| r.position);
            let is_same = row.balance.is_some() && last.is_some_and(|r| r.balance == row.balance);
            is_same
                || elsewhere && row.balance.is_some()
                || (above.is_some() || last.is_some())
                    && (below.is_some() || printed().any(|r| r.position > row.position))
        })
}

/// The rows from old to new, each with its direction, and the direction that an amount
/// without a sign has. `None`: the file doesn't say if money came in or went out.
pub(super) fn in_order(
    raws: &[&Raw],
    choices: &Choices,
    is_card: bool,
    is_owed: bool,
    opening: Option<i64>,
    verified: &dyn Fn(&[Row]) -> bool,
) -> Option<(Option<String>, Rows)> {
    let (first, last) = (&raws.first()?.row.date, &raws.last()?.row.date);
    let turned: Vec<&Raw> = raws.iter().rev().copied().collect();
    // The order within a day can be the other way round. Only the balances tell.
    let (mut usual, mut other) = (raws.to_vec(), turned);
    if first > last {
        std::mem::swap(&mut usual, &mut other);
    }
    other.sort_by(|a, b| a.row.date.cmp(&b.row.date));
    let fees = raws.iter().any(|r| r.fee.is_some());
    let mut best = None;
    let mut proven: Option<(Option<String>, Rows)> = None;
    for (is_turned, order) in [(false, usual), (true, other)] {
        // The amount can already contain the fee.
        let tried = match (fees, choices.fee_inside) {
            (true, None) => vec![true, false],
            (_, inside) => vec![inside != Some(true)],
        };
        for with_fees in tried {
            let unsigned_is = choices.unsigned_is.as_deref();
            let found = directions(
                &order,
                unsigned_is,
                is_card,
                is_owed,
                opening,
                with_fees,
                verified,
            );
            if found.as_ref().is_some_and(|(_, rows)| verified(rows)) {
                // All on one day, and each order shows another direction: nobody can tell.
                match (&proven, &found) {
                    (Some(a), Some(b)) if ways(&a.1) != ways(&b.1) => return None,
                    (Some(_), _) => return proven,
                    _ => {}
                }
                // The other way round than the file, and no direction printed: a wrong amount
                // can look like this as well.
                let is_guessed = order.iter().any(|r| r.row.direction.is_none())
                    && found.as_ref().is_some_and(|f| f.0.is_none());
                if first != last && is_turned && is_guessed {
                    return None;
                }
                if first != last {
                    return found;
                }
                proven = found;
                break;
            }
            // Nor can one that the balances contradict be the best.
            let is_wrong =
                |f: &(Option<String>, Rows)| check_rows(opening, None, &f.1).status == "held";
            if best.as_ref().is_none_or(is_wrong) && !found.as_ref().is_some_and(is_wrong) {
                best = found.or(best);
            } else {
                best = best.or(found);
            }
        }
    }
    proven.or(best)
}

/// Which way each payment goes.
fn ways(rows: &[Row]) -> BTreeMap<usize, Option<&'static str>> {
    rows.iter().map(|r| (r.position, r.direction)).collect()
}

pub(super) fn directions(
    raws: &[&Raw],
    unsigned_is: Option<&str>,
    is_card: bool,
    is_owed: bool,
    opening: Option<i64>,
    with_fees: bool,
    verified: &dyn Fn(&[Row]) -> bool,
) -> Option<(Option<String>, Rows)> {
    let rows = |direction: &dyn Fn(&Raw) -> Option<&'static str>| -> Rows {
        raws.iter()
            .flat_map(|r| r.rows(direction(r), with_fees))
            .collect()
    };
    let signed = |r: &Raw, side: &str| match (side == "in") == (r.value > 0) {
        true => "in",
        false => "out",
    };
    let by_sign = |side: &str| {
        (
            Some(side.to_string()),
            rows(&|r| r.row.direction.or_else(|| Some(signed(r, side)))),
        )
    };

    // A minus and "credit" in one row.
    let marked: Vec<&&Raw> = raws
        .iter()
        .filter(|r| r.column == Amount && r.row.direction.is_some())
        .collect();
    let as_bank = marked
        .iter()
        .all(|r| r.row.direction == Some(signed(r, "in")));
    let as_card = is_card
        && marked
            .iter()
            .all(|r| r.row.direction == Some(signed(r, "out")));
    if marked.iter().any(|r| r.value < 0) && !as_bank && !as_card {
        let by_mark = rows(&|r| r.row.direction);
        let usual = if is_card { "out" } else { "in" };
        let against = |r: &Raw| r.column == Amount && r.row.direction != Some(signed(r, usual));
        let settles = |rows: &Rows| verified(rows) && covers(opening, rows, raws, &against);
        if settles(&by_mark) {
            return Some((None, by_mark));
        }
        let ignoring_marks = |side: &str| {
            (
                Some(side.to_string()),
                rows(&|r| match r.column {
                    Amount => Some(signed(r, side)),
                    _ => r.row.direction,
                }),
            )
        };
        return match unsigned_is {
            Some(side) => Some(ignoring_marks(side)),
            None => ["in", "out"]
                .map(ignoring_marks)
                .into_iter()
                .find(|(_, rows)| settles(rows)),
        };
    }

    let unmarked: Vec<&&Raw> = raws.iter().filter(|r| r.row.direction.is_none()).collect();
    let has = |d| raws.iter().any(|r| r.row.direction == Some(d));
    let negative = unmarked.iter().any(|r| r.value < 0);
    if unmarked.is_empty() {
        return Some((None, rows(&|r| r.row.direction)));
    }
    // "Refund", "Fee": one answer for all of them would be wrong for some.
    let has_balances = raws.iter().all(|r| r.row.balance.is_some());
    let signs = raws.iter().any(|r| r.column == Amount && r.value < 0);
    if !signs && unmarked.iter().any(|r| r.unclear_type) && !(is_owed && has_balances) {
        return None;
    }
    // Rows with a minus show what an amount without one means.
    let shown = [("in", as_bank), ("out", as_card)];
    let shown = match (shown, marked.is_empty()) {
        ([(side, true), (_, false)] | [(_, false), (side, true)], false) if signs => Some(side),
        _ => None,
    };
    let guess = !unmarked.iter().any(|r| r.unclear_type);
    let side = if let Some(side) = unsigned_is.or(shown) {
        side
    } else if negative && !is_card {
        "in"
    } else if negative {
        if !is_owed {
            return None;
        }
        // Banks disagree on what a minus means on a card.
        let fits: Vec<&'static str> = ["out", "in"]
            .into_iter()
            .filter(|side| verified(&by_sign(side).1))
            .collect();
        match fits.as_slice() {
            [side] => *side,
            _ => return None,
        }
    } else if guess && has("in") && !has("out")
        || is_card
            && is_owed
            && (opening.is_some() || raws.iter().all(|r| r.row.balance.is_none()))
            && verified(&by_sign("out").1)
    {
        "out"
    } else if guess && has("out") && !has("in") {
        "in"
    } else if has_balances && is_owed {
        let mut before = opening;
        let found = raws.iter().flat_map(|r| {
            let change = before
                .zip(r.row.balance)
                .map(|(a, b)| if b > a { "in" } else { "out" });
            before = r.row.balance;
            r.rows(r.row.direction.or(change), with_fees)
        });
        return Some((None, found.collect()));
    } else {
        return None;
    };
    Some(by_sign(side))
}

pub(in super::super) fn check_rows(
    opening: Option<i64>,
    closing: Option<i64>,
    rows: &[Row],
) -> Check {
    let nets: Vec<_> = rows
        .iter()
        .map(|r| (net(r.amount, r.direction), r.balance))
        .collect();
    check(opening, closing, &nets)
}
