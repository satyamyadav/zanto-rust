//! What a sign means, and whether balances are money owed.

use super::*;

/// Gives directions to amounts whose column says them, and turns the balances of a card if they
/// are what is left. True: they are what is owed, for sure.
pub(super) fn settle_signs(
    r: &Reader,
    sorted: &mut Sorted,
    // As printed.
    (opening, closing): (Option<Printed>, Option<Printed>),
    out: &mut Statement,
) -> Result<bool, Problem> {
    let (table, choices, is_card, grid) = (r.table, r.choices, r.is_card, &r.grid);
    let where_is = |line: &Line| r.where_is(line);
    let kinds = &sorted.kinds;
    let raws = &mut sorted.raws;
    let is_payment = choices.total_rows.as_deref() == Some("import");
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
    // "34.00 DR" in the column for money out is no refund.
    for raw in raws.iter_mut().filter(|r| r.value < 0) {
        let own = mark(r.get(&raw.row.cells, raw.column));
        if raw.column != Amount && own.is_some() && own == raw.row.direction {
            raw.value = -raw.value;
        }
    }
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
        let set = |raws: &mut [Raw], is_minus_back: bool| {
            for raw in raws.iter_mut().filter(|r| r.column == column) {
                let is_back = (raw.value < 0) == is_minus_back;
                raw.row.direction = Some(if is_back { back } else { usual });
            }
        };
        // A payment that came back, or a bank that prints money out with a minus.
        set(raws, true);
        if fits(raws, out.opening, out.closing) {
            // Above the first balance, a minus can be both.
            let mut same = raws.clone();
            for raw in same.iter_mut().filter(|r| r.column == column) {
                raw.row.direction = Some(usual);
            }
            if fits(&same, out.opening, out.closing) {
                let is_it = |r: &&Raw| r.column == column && r.value < 0;
                let line = raws.iter().find(is_it).map_or(0, |r| r.at);
                out.is_doubtful = true;
                out.notes.push(format!(
                    "The file doesn't show if a minus is money in or out: \"{}\".",
                    text_of(grid.lines[line].0)
                ));
            }
        } else {
            set(raws, false);
            if !fits(raws, out.opening, out.closing) {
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
                set(raws, true);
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
    let words = words_around(
        table,
        &is_name,
        &grid.is_header,
        raws.iter().map(|r| r.row.description.as_str()),
    );
    let is_marked = |p: Option<Printed>| p.is_some_and(|p| p.1.is_some());
    // A bank that prints what is owed with a minus has only those. Then nobody knows.
    let own = raws.iter().filter_map(|r| r.row.balance).map(|b| -b);
    let ends = [opening, closing].into_iter().flatten().map(|p| p.0);
    let mut balances = own.chain(ends).filter(|b| *b != 0).peekable();
    let is_plus = balances.peek().is_none() || balances.any(|b| b > 0);
    let is_owed = !is_card
        || words.owed && is_plus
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
        let flip = |raws: &mut [Raw], out: &mut Statement| {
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
        // "CR" on some of them says what the others are.
        let is_marked = raws.iter().any(|r| r.row.direction.is_some());
        let is_said = !is_owed && (choices.unsigned_is.is_some() || is_marked);
        let owed = status(raws, out.opening, out.closing);
        if is_said && owed != "verified" {
            flip(raws, out);
            // Balances that fit are better than some that don't, also if they prove less.
            let own = status(raws, out.opening, out.closing);
            if own != "verified" && (own == "held" || owed != "held") {
                flip(raws, out);
            }
        }
    }
    Ok(is_owed)
}
