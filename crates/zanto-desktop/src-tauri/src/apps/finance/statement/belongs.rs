//! Which rows belong in the account. The balances may add a row that is in doubt, and may leave
//! out a sum. Everything else is for the user to say: no payment is left out without an answer.

use super::*;

/// What the balances say about a choice of rows.
pub(super) struct Proof<'a> {
    pub(super) r: &'a Reader<'a>,
    pub(super) is_owed: bool,
    pub(super) opening: Option<i64>,
    pub(super) closing: Option<i64>,
}

impl Proof<'_> {
    pub(super) fn verified(&self, rows: &[Row]) -> bool {
        check_rows(self.opening, self.closing, rows).status == "verified"
    }

    pub(super) fn result(&self, raws: &[&Raw]) -> Option<(Option<String>, Rows)> {
        let Reader {
            choices, is_card, ..
        } = self.r;
        let verified = |rows: &[Row]| self.verified(rows);
        in_order(
            raws,
            choices,
            *is_card,
            self.is_owed,
            self.opening,
            &verified,
        )
    }

    fn adds_up(&self, raws: &[&Raw]) -> Option<Rows> {
        self.result(raws).map(|r| r.1).filter(|r| self.verified(r))
    }

    /// Not only a row that no balance covers: these don't fit.
    fn contradicts(&self, raws: &[&Raw]) -> bool {
        let status = |rows: &Rows| check_rows(self.opening, self.closing, rows).status;
        self.result(raws).is_some_and(|(_, r)| status(&r) == "held")
    }

    /// The balances show that the doubtful ones belong in the account.
    fn proves(&self, raws: &[&Raw], doubtful: &dyn Fn(&Raw) -> bool) -> bool {
        self.adds_up(raws)
            .is_some_and(|rows| covers(self.opening, &rows, raws, doubtful))
    }

    /// And that it doesn't add up without them: a payment and its refund change nothing together.
    fn needs(&self, raws: &[&Raw], doubtful: &dyn Fn(&Raw) -> bool) -> bool {
        let has_own = |r: &&&Raw| r.row.balance.is_some();
        let rest = without(raws, doubtful);
        // Nothing else could be the statement.
        if rest.is_empty() {
            return self.adds_up(raws).is_some();
        }
        self.proves(raws, doubtful)
            && (raws.iter().filter(|r| doubtful(r)).all(|r| has_own(&r))
                || self.adds_up(&rest).is_none())
    }

    /// The others add up without the doubtful ones, with a balance above and below each of them.
    fn goes_without(&self, all: &[&Raw], rest: &[&Raw]) -> bool {
        self.contradicts(all)
            && self
                .adds_up(rest)
                .is_some_and(|rows| leaves_out(self.opening, self.closing, &rows, all))
    }
}

fn without<'a>(raws: &[&'a Raw], doubtful: &dyn Fn(&Raw) -> bool) -> Vec<&'a Raw> {
    raws.iter().copied().filter(|r| !doubtful(r)).collect()
}

/// "Total withdrawals", "Closing balance". "Service fee" has only words of a sum, and is none.
fn names_sum(raw: &Raw) -> bool {
    let name = raw.row.description.to_lowercase();
    let mut words = name.split(|c: char| !c.is_alphanumeric());
    SUMS.starts(&name)
        || is_sum_only(&name) && (name.is_empty() || words.any(|w| TOTAL.has(w) || BALANCE.has(w)))
}

/// Which of the booked rows are imported. If only the user can tell, there is a question.
pub(super) fn belonging<'a>(
    proof: &Proof,
    raws: &'a [Raw],
    out: &mut Statement,
) -> Result<Vec<&'a Raw>, Problem> {
    let Reader {
        table,
        choices,
        currency,
        ..
    } = proof.r;
    let mut kept: Vec<&Raw> = raws.iter().filter(|r| !r.not_booked).collect();
    if kept.is_empty() {
        return problem("no_rows", ONLY_PENDING);
    }
    // The payments of another sheet go on where those of the first one end, or the user says
    // whether they count.
    let first = kept.iter().map(|r| r.row.page).min();
    let is_next = |r: &Raw| Some(r.row.page) != first;
    // One with the same balance as before goes on nowhere: it is the same payment once more.
    let is_again = |r: &&Raw| {
        let is_it = |o: &&Raw| !is_next(o) && (&o.date, o.value) == (&r.date, r.value);
        let mut same = kept.iter().filter(|o| is_it(o));
        is_next(r) && r.row.balance.is_some() && same.any(|o| o.row.balance == r.row.balance)
    };
    let is_repeated = kept.iter().any(is_again);
    if !table.is_pdf
        && kept.iter().any(|r| is_next(r))
        && (is_repeated || proof.adds_up(&kept).is_none())
    {
        let main = without(&kept, &is_next);
        let has_balance = kept.iter().any(|r| is_next(r) && r.row.balance.is_some());
        if has_balance || proof.adds_up(&main).is_none() {
            return problem(
                "several_sheets",
                "This file has more than one sheet with payments, and they don't follow each other. Save each sheet as its own file.",
            );
        }
    }
    // Balances only settle this if some payments, and so the balances, are in the account's currency.
    let is_mixed = kept.iter().any(|r| r.foreign.is_none());
    if kept.iter().any(|r| r.foreign.is_some())
        && !(is_mixed && proof.proves(&kept, &|r| r.foreign.is_some()))
    {
        let mut count: BTreeMap<&str, usize> = BTreeMap::new();
        for code in kept.iter().filter_map(|r| r.foreign.as_deref()) {
            *count.entry(code).or_default() += 1;
        }
        let one = |(code, n): (&str, usize)| {
            format!("{code} ({n} payment{})", if n == 1 { "" } else { "s" })
        };
        out.other_currencies = count.into_iter().map(one).collect();
        match choices.other_currency.as_deref() {
            Some("same") => {}
            Some("skip") if !is_mixed => {
                return problem(
                    "no_rows",
                    format!(
                        "Nothing is left to import: this file is in {}.",
                        out.other_currencies.join(", ")
                    ),
                )
            }
            Some("skip") => {
                out.left_out.clone_from(&out.other_currencies);
                kept.retain(|r| r.foreign.is_none());
            }
            _ if !is_mixed && !choices.trying => {
                let codes: Vec<&str> = out
                    .other_currencies
                    .iter()
                    .filter_map(|c| c.split(' ').next())
                    .collect();
                let codes = codes.join(" and ");
                return problem(
                    "wrong_currency",
                    format!("This statement is in {codes}, but this account is in {currency}. Choose or add an account in {codes}."),
                );
            }
            _ => out.asks.push("otherCurrency"),
        }
    }
    // "Total" with the sum of what stands above it. If that is one payment, it can be a second one.
    let is_payment = choices.total_rows.as_deref() == Some("import");
    let mut above = [Debit, Credit, Amount].map(|f| (f, 0, 0));
    let mut sums = Vec::new();
    kept.retain(|r| {
        let Some((_, sum, size)) = above.iter_mut().find(|a| a.0 == r.column) else {
            return true;
        };
        if r.is_total && !is_payment && names_sum(r) && *sum == r.value && *size > 1 {
            sums.push(*r);
            return false;
        }
        if !r.is_total {
            *sum += r.value;
            *size += 1;
        }
        true
    });
    if !sums.is_empty() {
        let named = named(proof.r, &sums);
        out.notes.push(format!("Left out as a sum: {named}."));
    }
    // A payment without a balance on another sheet could stand for any line here.
    let is_beside = |r: &&Raw| is_next(r) && r.row.balance.is_none();
    let is_day_unsure =
        kept.iter().any(|r| r.is_day_unsure) || !table.is_pdf && kept.iter().any(is_beside);
    if kept.iter().any(|r| r.is_total) && (is_day_unsure || !proof.needs(&kept, &|r| r.is_total)) {
        let is_sum = |r: &Raw| r.is_total && !r.elsewhere && (names_sum(r) || !r.dated);
        // Without a word of a sum it can be a payment, and the amount beside it wrong.
        let is_open = kept.iter().any(|r| r.is_undated && !names_sum(r));
        let rest = without(&kept, &is_sum);
        // The balance behind a sum is that of a payment. One of its own is a step on the way.
        let ends = [proof.opening, proof.closing];
        let is_step = |r: &&Raw| {
            let own = r.row.balance;
            own.is_some() && !ends.contains(&own) && !rest.iter().any(|o| o.row.balance == own)
        };
        let is_settled = !is_open
            && !kept.iter().any(|r| is_sum(r) && is_step(r))
            && (table.is_pdf || !kept.iter().any(is_beside))
            && rest.len() < kept.len()
            && proof.goes_without(&kept, &rest)
            && (!rest.iter().any(|r| r.is_total) || proof.needs(&rest, &|r| r.is_total));
        if is_settled {
            kept = rest;
        } else {
            let totals: Vec<&Raw> = kept.iter().copied().filter(|r| r.is_total).collect();
            out.total_rows = totals.iter().map(|r| r.row.clone()).collect();
            match choices.total_rows.as_deref() {
                Some("import") => {}
                Some("skip") => {
                    leave_out(proof.r, &totals, out);
                    kept.retain(|r| !r.is_total);
                }
                _ => out.asks.push("totalRows"),
            }
        }
    }
    if kept.iter().any(|r| r.taken_back) && !proof.needs(&kept, &|r| r.taken_back) {
        let rest = without(&kept, &|r| r.taken_back);
        if proof.goes_without(&kept, &rest) {
            let gone = kept.len() - rest.len();
            out.notes.push(format!(
                "{} left out: the balances don't contain {}.",
                count(gone, "reversed or refunded payment"),
                if gone == 1 { "it" } else { "them" }
            ));
            kept = rest;
        } else {
            let taken_back: Vec<&Raw> = kept.iter().copied().filter(|r| r.taken_back).collect();
            out.taken_back = taken_back.iter().map(|r| r.row.clone()).collect();
            match choices.taken_back.as_deref() {
                Some("import") => {}
                Some("skip") => {
                    leave_out(proof.r, &taken_back, out);
                    kept = rest;
                }
                _ => out.asks.push("takenBack"),
            }
        }
    }
    if kept.is_empty() {
        return problem("no_rows", "There are no payments in this file.");
    }
    Ok(kept)
}

/// The first three, with day and amount.
fn named(r: &Reader, rows: &[&Raw]) -> String {
    let names = rows.iter().take(3).map(|raw| {
        let (row, sign) = (&raw.row, if raw.value < 0 { "-" } else { "" });
        let amount = plain_amount(row.amount, r.decimals);
        format!("{} {} {sign}{amount}", row.date, cut(&row.description, 40))
    });
    let more = if rows.len() > 3 { ", …" } else { "" };
    names.collect::<Vec<_>>().join(", ") + more
}

/// What the user left out is said, also after the import.
fn leave_out(r: &Reader, rows: &[&Raw], out: &mut Statement) {
    let lines = count(rows.len(), "line");
    let names = named(r, rows);
    out.notes.push(format!("You left out {lines}: {names}."));
    out.left_out.push(lines);
}
