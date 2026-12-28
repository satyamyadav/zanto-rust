//! Which column is the amount, and how amounts are written.

use super::*;

/// The file read by the only amount column that can be meant. `None`: there is no doubt, or a
/// question.
pub(super) fn by_own_column(r: &Reader, out: &mut Statement) -> Option<Result<Statement, Problem>> {
    let (table, choices, is_card, currency, grid, fields) = (
        r.table, r.choices, r.is_card, r.currency, &r.grid, &r.fields,
    );
    // "Amount" and "Amount (AED)": one of them is what happened in this account.
    if grid.header.is_some() && !fields.contains_key(&Debit) && !fields.contains_key(&Credit) {
        let is_day = |i: usize| {
            grid.lines
                .iter()
                .any(|(_, cells)| is_date(cell(cells, Some(&i))))
        };
        let is_one = |i: &usize| header_field(&grid.columns[*i]) == Some(Amount) && !is_day(*i);
        out.amount_columns = (0..grid.columns.len()).filter(is_one).collect();
        if out.amount_columns.len() < 2 {
            out.amount_columns.clear();
        }
    }
    if !out.amount_columns.is_empty() && !choices.columns.contains_key(&Amount) {
        let with = |i: usize| {
            let mut choices = choices.clone();
            choices.columns.insert(Amount, i);
            choices.trying = false;
            read(table, &choices, is_card, currency)
        };
        let only = |mut found: Vec<usize>| found.pop().filter(|_| found.is_empty());
        let columns = || out.amount_columns.iter().copied();
        let names_own = |i: &usize| {
            let words = grid.columns[*i].split(|c: char| !c.is_alphanumeric());
            !currency.is_empty() && words.clone().any(|w| w == currency)
        };
        let adds_up = |i: &usize| with(*i).is_ok_and(|s| s.check().status == "verified");
        let found = only(columns().filter(names_own).collect())
            // Each try reads the whole file.
            .or_else(|| only(columns().take(5).filter(adds_up).collect()));
        if let Some(i) = found {
            return Some(with(i));
        }
        out.asks.push("amountColumn");
        out.used.columns.remove(&Amount);
    }

    None
}

/// The sign between the whole and the cents, decided by all amounts together.
pub(super) fn decimal_sign(r: &Reader, out: &mut Statement) -> Result<char, Problem> {
    let (table, choices, is_card, currency, decimals, grid, fields) = (
        r.table, r.choices, r.is_card, r.currency, r.decimals, &r.grid, &r.fields,
    );
    // How amounts are written, decided by all of them together.
    let amounts: Vec<&str> = grid
        .lines
        .iter()
        .flat_map(|(_, cells)| MONEY.iter().map(|f| cell(cells, fields.get(f))))
        .collect();
    let fits_typed = || {
        let mut read = amounts.iter().filter(|a| is_amount(a));
        read.all(|a| parse_amount(a, decimals, '.').is_ok())
    };
    // "12.500" in dollars is twelve and a half of something else, or twelve thousand five hundred.
    let thousandths = |a: &&&str| {
        let text = a.trim_matches(|c: char| !c.is_ascii_digit());
        text.matches('.').count() == 1 && fraction_len(text, '.') == 3
            || text.contains(',') && text.rsplit_once('.').is_some_and(|(_, f)| f.len() == 3)
    };
    let written = || {
        amounts
            .iter()
            .filter(|a| is_amount(a) && a.contains(['.', ',']))
    };
    if decimals == 2 && written().next().is_some() && written().all(|a| thousandths(&a)) {
        let example = written().next().map_or("", |a| a.trim());
        return problem(
            "wrong_currency",
            format!("The amounts in this file have three decimals, like {example}, but this account is in {currency}. Choose or add an account in the currency of the statement."),
        );
    }
    let separator =
        if table.typed_numbers && fits_typed() {
            '.'
        } else {
            match decimal_separator(&amounts, decimals) {
                Ok(Some(s)) => s,
                Ok(None) => {
                    let is_open = |a: &&&str| {
                        parse_amount(a, decimals, '.').ok() != parse_amount(a, decimals, ',').ok()
                    };
                    let unclear: Vec<&&str> = amounts.iter().filter(is_open).collect();
                    let known = choices.decimal.filter(|c| [',', '.'].contains(c));
                    let fits = |decimal: char| {
                        let choices = Choices {
                            decimal: Some(decimal),
                            trying: true,
                            ..choices.clone()
                        };
                        read(table, &choices, is_card, currency)
                            .is_ok_and(|s| s.check().status == "verified")
                    };
                    // Where the money has three decimals, 640.000 is six hundred and forty.
                    if decimals == 3 && unclear.iter().all(|a| !a.contains(',')) {
                        '.'
                    } else if let Some(known) = known.filter(|_| choices.trying) {
                        known
                    } else {
                        // Printed balances say more than an answer.
                        match (fits('.'), fits(',')) {
                            (true, false) => '.',
                            (false, true) => ',',
                            _ => known.unwrap_or_else(|| {
                                let best = unclear.iter().find(|a| a.ends_with("000"));
                                out.unclear_amount =
                                    best.or(unclear.first()).map(|a| a.trim().to_string());
                                out.asks.push("decimal");
                                '.'
                            }),
                        }
                    }
                }
                Err(_) => return problem(
                    "mixed_numbers",
                    "The amounts in this file mix two number styles, like 1,234.50 and 1.234,50.",
                ),
            }
        };
    // Remember only what this file really shows.
    if amounts
        .iter()
        .any(|a| parse_amount(a, decimals, '.').ok() != parse_amount(a, decimals, ',').ok())
    {
        out.used.decimal = Some(separator);
    }
    Ok(separator)
}
