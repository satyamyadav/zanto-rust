//! Which lines are payments.

use super::*;

pub(super) enum Kind {
    /// Date text (none: same as the row above).
    Transaction(Option<String>),
    /// More of a neighbouring row's description.
    Text,
    /// Looks like a transaction but can't be read.
    Unreadable(String),
    Other,
}

/// Only the words of a sum: "Total deposits and other additions", "Total 45.00 USD".
pub(super) fn is_sum_only(text: &str) -> bool {
    let is_month = |w: &str| is_date(&format!("1 {w} 2024"));
    text.split(|c: char| !c.is_alphabetic()).all(|w| {
        w.is_empty()
            || SUMMED.has(&w.to_lowercase())
            || CURRENCIES.has(&w.to_uppercase())
            || is_month(w)
    })
}

/// Its last cell is an amount of its own.
fn ends_with_amount(line: &Line, name: &str) -> bool {
    let is_last = |c: &Cell| c.text.contains(['.', ',']) && is_amount(&c.text);
    let mut cells = line.cells.iter().filter(|c| is_last(c));
    cells.any(|c| name != c.text && name.ends_with(c.text.trim()))
}

pub(super) fn says_balance(text: &str) -> bool {
    let text = text.to_lowercase();
    let mut words = text.split(|c: char| !c.is_alphanumeric() && c != '/');
    text.is_empty()
        || words.any(|w| BALANCE.has(w) || CARRIED.has(w) || ["opening", "closing"].contains(&w))
}

#[derive(Clone)]
pub(super) struct Raw {
    /// Index of its line in the grid.
    pub(super) at: usize,
    /// The same of its first line: the date can stand above the amount.
    pub(super) first: usize,
    pub(super) row: Row,
    pub(super) date: String,
    /// It has a date of its own.
    pub(super) dated: bool,
    /// Signed as printed. For debit and credit columns the direction is already known.
    pub(super) value: i64,
    pub(super) column: Field,
    /// Printed in a column of its own, on top of the amount.
    pub(super) fee: Option<i64>,
    pub(super) balance_marked: bool,
    /// The currency the row names, if it isn't the account's.
    pub(super) foreign: Option<String>,
    pub(super) not_booked: bool,
    /// Maybe a sum, and not a payment.
    pub(super) is_total: bool,
    /// Nothing but its missing date says so.
    pub(super) is_undated: bool,
    /// The other lines have one each, so that of the line above may be wrong for this one.
    pub(super) is_day_unsure: bool,
    pub(super) is_cancelled: bool,
    /// It stands below the header of another table.
    pub(super) elsewhere: bool,
    /// Paid, and maybe paid back.
    pub(super) taken_back: bool,
    /// `section` is only what an earlier heading said: another table may have begun.
    pub(super) is_section_unsure: bool,
    /// Its column for CR or DR says something else.
    pub(super) unclear_type: bool,
    pub(super) section: Option<Section>,
}

impl Raw {
    /// The payment, and its fee as a payment of its own. The balance is after both.
    pub(super) fn rows(&self, direction: Option<&'static str>, with_fee: bool) -> Vec<Row> {
        let mut rows = vec![Row {
            direction,
            ..self.row.clone()
        }];
        if let Some(fee) = self.fee.filter(|_| with_fee) {
            rows[0].balance = None;
            rows.push(Row {
                position: self.row.position + 1,
                amount: fee,
                direction: Some("out"),
                ..self.row.clone()
            });
        }
        rows
    }
}

/// The days of the first and the last booked payment. A doubtful one says nothing about the order,
/// unless all are.
pub(super) fn days(raws: &[Raw]) -> (&str, &str) {
    let is_all = raws.iter().all(|r| r.not_booked || r.is_total);
    let days = raws.iter();
    let mut days = days.filter(|r| !r.not_booked && (is_all || !r.is_total));
    let first = days.next().map_or("", |r| r.row.date.as_str());
    (
        first,
        days.next_back().map_or(first, |r| r.row.date.as_str()),
    )
}

/// A dated line whose amount is printed on the next line.
struct Waiting {
    line: usize,
    text: String,
    balance: Option<i64>,
    /// It holds something like an amount itself.
    has_number: bool,
}

/// The lines of the table, sorted.
pub(super) struct Sorted {
    /// Of each line of the grid.
    pub(super) kinds: Vec<Kind>,
    pub(super) raws: Vec<Raw>,
    /// Payments of 0.00, or without any amount.
    pub(super) empty: Vec<usize>,
    /// Some names can be longer than what was read.
    pub(super) is_name_unsure: bool,
    /// Pending payments without a date of their own.
    pub(super) pending_lines: Vec<usize>,
    /// A line above all payments with nothing but a balance.
    pub(super) first_balance: Option<(usize, i64)>,
    /// Payments without a date in a file that prints one on each line, or can: a CSV.
    pub(super) day_from_above: Vec<usize>,
}

pub(super) fn sort(r: &Reader, headings: &Headings) -> Result<Sorted, Problem> {
    let (table, choices, is_card, currency, separator, grid, fields) = (
        r.table,
        r.choices,
        r.is_card,
        r.currency,
        r.separator,
        &r.grid,
        &r.fields,
    );
    let money = |text: &str| r.money(text);
    // "Debit (AED)" in an account in dollars.
    let foreign_header = |field: Field| {
        let header = grid.columns.get(*fields.get(&field)?)?;
        (!currency.is_empty()).then(|| other_currency(header, currency))?
    };
    let foreign_headers = [Debit, Credit, Amount, Balance].map(foreign_header);
    // "Billing amount (SAR)": whatever the shop's currency was, this is the account's.
    let is_own_header = |field: Field| {
        let header = fields.get(&field).and_then(|i| grid.columns.get(*i));
        let mut words = header
            .map_or("", |h| h.as_str())
            .split(|c: char| !c.is_alphanumeric());
        !currency.is_empty() && words.any(|w| w == currency)
    };

    let Headings {
        section: sections,
        after,
        named,
        at: headings,
        is_points,
        ..
    } = headings;
    // Amounts without decimals in a column where others have them.
    let fraction = |text: &str| {
        text.trim_end()
            .rsplit_once(separator)
            .is_some_and(|(_, f)| f.starts_with(|c: char| c.is_ascii_digit()))
    };
    let with_fraction = [Debit, Credit, Amount].map(|f| {
        grid.lines
            .iter()
            .any(|(_, cells)| fraction(cell(cells, fields.get(&f))))
    });

    // Sort the lines into transactions, more description, and the rest.
    let mut kinds: Vec<Kind> = Vec::new();
    let mut raws: Vec<Raw> = Vec::new();
    let mut previous_date: Option<String> = None;
    // A dated line whose amount is printed on the next line: its description and balance.
    let mut waiting: Option<Waiting> = None;
    // Dated lines with only a balance, like "Balance of the day" in any language.
    let mut balances: Vec<(usize, i64)> = Vec::new();
    // Payments of 0.00, or without any amount.
    let mut empty: Vec<usize> = Vec::new();
    let mut is_name_unsure = false;
    // Pending payments without a date of their own.
    let mut pending_lines: Vec<usize> = Vec::new();
    let mut no_amount = |kinds: &mut Vec<Kind>,
                         Waiting {
                             line,
                             text,
                             balance,
                             has_number,
                         }: Waiting| match balance {
        Some(balance) if says_balance(&text) => balances.push((line, balance)),
        None if text.is_empty() => {}
        _ if has_number => {
            let text = text_of(grid.lines[line].0);
            kinds[line] = Kind::Unreadable(format!("\"{text}\""));
        }
        _ => kinds[line] = Kind::Unreadable("no amount".to_string()),
    };
    for (i, (line, cells)) in grid.lines.iter().enumerate() {
        r.in_time()?;
        // The last day of the pending payments isn't that of the first booked one.
        let is_new = |n: usize| sections[grid.at[i]] != sections[grid.at[n]];
        if i.checked_sub(1).is_some_and(is_new) {
            previous_date = None;
        }
        // A currency below its amount is no amount.
        let get = |f| match cell(cells, fields.get(&f)) {
            text if MONEY.contains(&f) && CURRENCIES.has(text) => "",
            text => text,
        };
        let (date, description) = (get(Date), get(Description));
        let texts = [description, date];
        let labelled = |labels: List| texts.iter().any(|t| labels.starts(t));
        let dated = is_date(date);
        let in_amounts = [Debit, Credit, Amount, Fee].map(|f| printed(get(f)));
        let has_amount = in_amounts.iter().any(|a| !a.is_empty());
        // "New Balance Yoga 1042" is a name.
        let is_name = has_amount
            && description.contains(char::is_alphabetic)
            && !balances::is_plain(description);
        // Without a date, "Opening balance" can stand in any column.
        let undated = cells.iter().map(String::as_str).filter(|_| !dated);
        let is_balance = !is_name
            && texts.into_iter().chain(undated).any(|t| {
                let named = [Role::Start, Role::End, Role::Brought, Role::Carried];
                let is_plain = !dated && balances::is_plain(t);
                balances::role(t).is_some_and(|role| is_plain || named.contains(&role))
            });
        let is_sum = labelled(SUMS);
        let is_total =
            is_balance || is_sum || labelled(TOTALS) && (!dated || is_sum_only(description));
        let section = sections[grid.at[i]];
        // Of another table: its payments count only if the balances or the user say so.
        // So do those below pending ones, if nothing says where these end.
        let is_other = section == Some(Section::Other);
        // Below "Interest rates", but the balance goes on.
        let is_row = dated && has_amount && !printed(get(Balance)).is_empty();
        let is_no_payment = section == Some(Section::Daily) || is_other && !is_row;
        let ended = after[grid.at[i]];
        let is_doubtful = grid.is_other[i]
            || is_other
            || grid.is_again[i] && !named[grid.at[i]]
            || ended == Some(Section::NotBooked);
        let has_cents = table.typed_numbers
            || [Debit, Credit, Amount]
                .iter()
                .any(|f| fraction(printed(get(*f))));
        let says = |words: List| [get(Status), date].iter().any(|t| words.starts(t));
        let is_cancelled = says(CANCELLED);
        // A payment that isn't booked yet has no balance.
        let is_later = section == Some(Section::NotBooked);
        let has_balance = !printed(get(Balance)).is_empty();
        let is_doubtful = is_doubtful || is_later && has_balance;
        let not_booked = is_later && !has_balance || is_cancelled || says(NOT_BOOKED);
        // "-1,234.00" without quotes is two cells: "-1" and "234.00".
        let is_split = !table.is_pdf
            && !table.typed_numbers
            && [Debit, Credit, Amount]
                .iter()
                .zip(with_fraction)
                .any(|(f, others)| {
                    let next = fields
                        .get(f)
                        .map(|c| c + 1)
                        .filter(|c| !MONEY.iter().any(|f| fields.get(f) == Some(c)))
                        .and_then(|c| cells.get(c))
                        .map_or("", |c| c.trim());
                    let is_free = |c: usize| !fields.values().any(|f| *f == c);
                    // "Gate, 24" is two cells as well, so the amount stands one further.
                    let is_shifted = fields
                        .get(f)
                        .is_some_and(|c| is_free(c + 1) && fraction(next) && is_amount(next));
                    others
                        && separator == '.'
                        && !printed(get(*f)).is_empty()
                        && !fraction(get(*f))
                        && (is_shifted
                            || next.split_once('.').is_some_and(|(whole, rest)| {
                                whole.len() == 3
                                    && (whole.to_string() + rest)
                                        .bytes()
                                        .all(|b| b.is_ascii_digit())
                            }))
                });
        let too_wide =
            !table.is_pdf && cells.iter().skip(grid.columns.len()).any(|c| !c.is_empty());

        // "CR" in small letters below an amount or a balance belongs to that one.
        let alone: Vec<(Field, &'static str)> = MONEY
            .iter()
            .filter(|f| !printed(get(**f)).is_empty())
            .map_while(|f| Some((*f, only_mark(get(*f))?)))
            .collect();
        let money_cells = MONEY
            .iter()
            .filter(|f| !printed(get(**f)).is_empty())
            .count();
        if !alone.is_empty() && alone.len() == money_cells && !dated {
            if let Some(above) = raws.last_mut().filter(|r| r.row.page == line.page) {
                for (field, direction) in alone {
                    if field == Balance {
                        let printed = above
                            .row
                            .balance
                            .and_then(|b| net(b.abs(), Some(direction)));
                        above.row.balance = printed.map(|b| owned((b, Some(direction)), is_card));
                        above.balance_marked = true;
                    } else if above.column == Amount {
                        above.row.direction = above.row.direction.or(Some(direction));
                    }
                }
                kinds.push(if description.is_empty() {
                    Kind::Other
                } else {
                    Kind::Text
                });
                continue;
            }
        }

        // A sentence below the table, in the first column of a CSV.
        let mut filled = cells.iter().filter(|c| !c.is_empty());
        let is_note = !dated
            && filled.next().is_some_and(|c| {
                let is_word = |w: &&str| w.chars().filter(|c| c.is_alphabetic()).count() > 1;
                c.split_whitespace().filter(is_word).count() > 3
            })
            && filled.next().is_none();

        let kind = if (is_balance || is_sum) && !(dated && has_amount)
            || is_note && has_amount
            // An account number.
            || grid.above_header[i] && !dated && !has_cents && with_fraction.contains(&true)
            // Balances of the day, or rates.
            || is_no_payment
            || is_doubtful && is_points[grid.at[i]] && has_amount && !has_cents && with_fraction.contains(&true)
            || headings.binary_search(&grid.at[i]).is_ok()
        {
            Kind::Other
        } else if not_booked && has_amount && !dated {
            pending_lines.push(i);
            Kind::Other
        } else if (too_wide || is_split) && (dated || has_amount) {
            Kind::Unreadable(
                "it has more or fewer values than the heading of the table".to_string(),
            )
        } else {
            let amount = [Debit, Credit, Amount].map(|f| money(get(f)));
            // Without a known header, the header is a line like the others.
            let is_header = grid.header.is_none()
                && !dated
                && !in_amounts
                    .iter()
                    .any(|a| a.contains(|c: char| c.is_ascii_digit()));
            // "Previous balance" in a language zanto doesn't know, in the place of the date.
            let is_label = grid.header.is_none()
                && !date.is_empty()
                && !date.contains(|c: char| c.is_ascii_digit());
            match amount {
                _ if !has_amount && dated && (is_doubtful || grid.above_header[i]) => Kind::Other,
                _ if !has_amount && dated && period_in(&text_of(line)).is_some() => Kind::Other,
                _ if !has_amount && dated => {
                    let balance = money(get(Balance)).ok().flatten();
                    let balance = balance.map(|b| owned((b, mark(get(Balance))), is_card));
                    let has_number = |(c, text): (usize, &String)| {
                        fields.get(&Balance) != Some(&c) && !numbers(r, text).is_empty()
                    };
                    let next = Waiting {
                        line: i,
                        text: description.to_string(),
                        balance,
                        has_number: cells.iter().enumerate().any(has_number),
                    };
                    if let Some(w) = waiting.replace(next) {
                        no_amount(&mut kinds, w);
                    }
                    previous_date = Some(date.to_string());
                    Kind::Other
                }
                // A line that says less than a payment, but too much for a note.
                _ if !has_amount
                    && !is_total
                    && !printed(get(Balance)).is_empty()
                    && date.contains(|c: char| c.is_ascii_digit()) =>
                {
                    Kind::Unreadable(format!("\"{}\" is not a readable date", cut(date, 40)))
                }
                _ if !has_amount => {
                    let others = cells.iter().enumerate().any(|(c, text)| {
                        !text.is_empty()
                            && fields.get(&Description) != Some(&c)
                            && fields.get(&Reference) != Some(&c)
                            && !CURRENCIES.has(text.trim())
                    });
                    // A name and the text beside it, both on two lines.
                    // Or a name that goes on below the date it is printed together with.
                    let merged = i.checked_sub(1).map(|n| grid.lines[n].0).filter(|a| {
                        let first = a.cells.first().map_or("", |c| c.text.as_str());
                        dates_begin(first) && !is_date(first) && a.page == line.page
                    });
                    let is_words =
                        !date.is_empty() && !date.starts_with(|c: char| c.is_ascii_digit());
                    is_name_unsure |= merged.is_some() && table.is_pdf && is_words && !is_total;
                    is_name_unsure |= others
                        && !description.is_empty()
                        && !raws.is_empty()
                        && date.is_empty()
                        && !is_total
                        && cells.iter().all(|c| numbers(r, c).is_empty());
                    if others || description.is_empty() && !table.is_pdf {
                        Kind::Other
                    } else {
                        Kind::Text
                    }
                }
                _ if is_header => Kind::Other,
                _ if !dated && !date.is_empty() && !is_total && !is_label => {
                    Kind::Unreadable(format!("\"{}\" is not a readable date", cut(date, 40)))
                }
                // "10 Oct 2026 Charlie -35.36" in one piece: the day of the line above is another.
                _ if !dated && line.cells.len() == 1 && dates_begin(description) => {
                    Kind::Unreadable("its date isn't in a column of its own".to_string())
                }
                _ if !dated && previous_date.is_none() && (is_total || grid.header.is_none()) => {
                    Kind::Other
                }
                _ if !dated && previous_date.is_none() => Kind::Unreadable("no date".to_string()),
                [Err(e), _, _] | [_, Err(e), _] | [_, _, Err(e)] => Kind::Unreadable(e),
                [Ok(debit), Ok(credit), Ok(amount)] => {
                    let mut nonzero = [(Debit, debit), (Credit, credit), (Amount, amount)]
                        .into_iter()
                        .filter_map(|(f, v)| Some((f, v.filter(|v| *v != 0)?)));
                    let fee = money(get(Fee)).map(|f| f.map(i64::abs).filter(|f| *f != 0));
                    let found = (nonzero.next(), nonzero.next());
                    match (found, fee, money(get(Balance))) {
                        (_, Err(e), _) | (_, _, Err(e)) => Kind::Unreadable(e),
                        // shortcut: a row of 0.00 changes no money and is only counted, until someone misses one.
                        ((None, _), Ok(None), _) => {
                            if dated && !is_total {
                                empty.push(i);
                            }
                            Kind::Other
                        }
                        ((_, Some(_)), _, _) if is_total && !dated => Kind::Other,
                        ((_, Some(_)), _, _) => {
                            Kind::Unreadable("more than one amount".to_string())
                        }
                        // The columns of this page stand elsewhere: the amount is in the name, and
                        // the balance in its place.
                        (_, _, Ok(None))
                            if table.is_pdf
                                && fields.contains_key(&Balance)
                                && ends_with_amount(line, description) =>
                        {
                            Kind::Unreadable("more than one amount".to_string())
                        }
                        ((first, None), Ok(fee), Ok(balance)) => {
                            let balance_mark =
                                mark(get(Balance)).or_else(|| only_mark(get(BalanceMark)));
                            // Only a fee: it is the payment.
                            let (column, value) = first.unwrap_or((Debit, fee.unwrap_or(0)));
                            let direction = match column {
                                Debit => Some("out"),
                                Credit => Some("in"),
                                _ => type_mark(get(Mark))
                                    .or_else(|| {
                                        match choices.kinds.get(&get(Mark).to_lowercase()) {
                                            Some(side) if side == "in" => Some("in"),
                                            Some(_) => Some("out"),
                                            None => None,
                                        }
                                    })
                                    .or_else(|| mark(get(Amount))),
                            };
                            // A sign in a column of its own.
                            let value = if column == Amount && get(Mark) == "-" {
                                -value.abs()
                            } else {
                                value
                            };
                            let description_cell = description;
                            let description = match description {
                                "" if is_label => date.to_string(),
                                text => text.to_string(),
                            };
                            let mut balance = balance.map(|b| owned((b, balance_mark), is_card));
                            // Only the value date is printed on each line.
                            let mut has_date = dated
                                || cells.iter().enumerate().any(|(c, text)| {
                                    // "11.06" is an amount as well.
                                    let own = [Description, Reference, Fee];
                                    let mut own = own.iter().chain(&MONEY);
                                    !own.any(|f| fields.get(f) == Some(&c)) && is_date(text)
                                });
                            let mut first_line = i;
                            if !dated && !is_total {
                                // An amount and a name of its own: that is another payment, and
                                // the line above it has one that can't be read.
                                let is_own = |w: &Waiting| w.has_number && !description.is_empty();
                                if let Some(w) = waiting.take_if(|w| is_own(w)) {
                                    no_amount(&mut kinds, w);
                                } else if let Some(w) = waiting.take() {
                                    has_date = true;
                                    first_line = w.line;
                                    balance = balance.or(w.balance);
                                }
                            }
                            let named = get(Currency);
                            let foreign = if currency.is_empty() || is_own_header(column) {
                                None
                            } else if !named.is_empty() {
                                let own = named.split(|c: char| !c.is_alphanumeric());
                                let is_own = own.clone().any(|w| w.eq_ignore_ascii_case(currency));
                                (!is_own).then(|| named.to_uppercase())
                            } else {
                                let header = match column {
                                    Debit => &foreign_headers[0],
                                    Credit => &foreign_headers[1],
                                    _ => &foreign_headers[2],
                                };
                                other_currency(get(column), currency)
                                    .or_else(|| header.clone())
                                    .or_else(|| other_currency(get(Balance), currency))
                                    .or_else(|| foreign_headers[3].clone())
                            };
                            let date = if dated {
                                date.to_string()
                            } else {
                                previous_date.clone().unwrap_or_default()
                            };
                            raws.push(Raw {
                                at: i,
                                first: first_line,
                                row: Row {
                                    position: 0,
                                    page: line.page,
                                    line: line.number,
                                    cells: cells.clone(),
                                    date: String::new(),
                                    description,
                                    reference: get(Reference).to_string(),
                                    category: get(Category).to_string(),
                                    amount: value.abs(),
                                    direction,
                                    balance,
                                },
                                date: date.clone(),
                                dated: has_date,
                                value,
                                column,
                                fee: fee.filter(|_| first.is_some()),
                                balance_marked: balance_mark.is_some(),
                                foreign,
                                not_booked,
                                is_cancelled,
                                is_total: is_total
                                    || is_doubtful
                                    || List("pending").starts(description_cell),
                                is_undated: false,
                                is_day_unsure: false,
                                elsewhere: is_doubtful,
                                taken_back: TAKEN_BACK.starts(get(Status)),
                                unclear_type: column == Amount
                                    && direction.is_none()
                                    && !printed(get(Mark)).is_empty(),
                                section: section.or(ended),
                                is_section_unsure: section.is_none() && ended.is_some(),
                            });
                            previous_date = Some(date.clone());
                            Kind::Transaction(dated.then_some(date))
                        }
                    }
                }
            }
        };
        let kind = match kind {
            Kind::Unreadable(_) if is_doubtful || grid.above_header[i] => Kind::Other,
            Kind::Text if grid.above_header[i] => Kind::Other,
            kind => kind,
        };
        if matches!(kind, Kind::Transaction(Some(_))) {
            if let Some(w) = waiting.take() {
                no_amount(&mut kinds, w);
            }
        }
        kinds.push(kind);
    }
    if let Some(w) = waiting.filter(|w| !w.text.is_empty()) {
        no_amount(&mut kinds, w);
    }
    if raws.len() + raws.iter().filter(|r| r.fee.is_some()).count() > MAX_ROWS {
        return too_many_rows();
    }

    // Some statements print a date only once a day. If this one doesn't, an amount without a
    // date may be a sum below the table.
    let last_dated = raws.iter().rposition(|r| r.dated).unwrap_or(0);
    let grouped = raws[..last_dated.min(raws.len())]
        .iter()
        .any(|r| !r.dated && !r.is_total);
    if !grouped {
        raws.retain_mut(|raw| {
            if raw.dated {
                return true;
            }
            let name = match raw.row.description.as_str() {
                "" => cell(&raw.row.cells, fields.get(&Date)),
                name => name,
            };
            // "Interest" beside a balance is a payment.
            let is_sum = raw.row.balance.is_none() || TOTAL.is_in(&name.to_lowercase());
            if !name.is_empty() && is_sum_only(name) && is_sum
                || balances::is_plain(name)
                || SUMS.starts(name)
            {
                kinds[raw.at] = Kind::Other;
                return false;
            }
            // Beside a balance of its own it is a payment, and that balance has to fit.
            raw.is_undated = !raw.is_total && raw.row.balance.is_none();
            raw.is_total |= raw.is_undated;
            true
        });
    }
    // If it does, they go on after the last date, but not after a gap or a line of another kind.
    let mut largest_gap: f64 = 0.0;
    let mut is_apart = false;
    for i in 1..raws.len() {
        let (above, here) = (raws[i - 1].at, raws[i].at);
        let (a, b) = (grid.lines[above].0, grid.lines[here].0);
        let gap = (b.y - a.y) / (here - above) as f64;
        if a.page != b.page {
            continue;
        }
        if i > last_dated {
            is_apart |= gap > 1.5 * largest_gap.max(1.0)
                || kinds[above + 1..here]
                    .iter()
                    .any(|k| matches!(k, Kind::Other));
            raws[i].is_total |= is_apart && !raws[i].dated && raws[i].row.balance.is_none();
        }
        largest_gap = largest_gap.max(gap);
    }

    // A line with only a balance belongs to the row above it.
    let mut first_balance: Option<(usize, i64)> = None;
    for (line, balance) in balances {
        match raws.iter_mut().rfind(|r| r.at < line) {
            Some(above) if above.row.balance.is_none() => above.row.balance = Some(balance),
            Some(above) if above.row.balance == Some(balance) => {}
            Some(_) => kinds[line] = Kind::Unreadable("no amount".to_string()),
            None => first_balance = first_balance.or(Some((line, balance))),
        }
    }

    // A file that prints the same date twice prints it on each line. Between two days nobody knows
    // the date of a line without one.
    let printed: Vec<&Raw> = raws.iter().filter(|r| r.dated && !r.not_booked).collect();
    let is_same = |w: &&[&Raw]| {
        let between = &kinds[w[0].at + 1..w[1].at];
        between.iter().all(|k| matches!(k, Kind::Text))
            && w[0].row.page == w[1].row.page
            && w[0].date == w[1].date
    };
    let repeats = printed.windows(2).filter(is_same).count();
    let is_blank = |r: &Raw| !r.dated && (!r.is_total || r.is_undated);
    let blank = raws.iter().filter(|r| is_blank(r)).count();
    let mut day_from_above = Vec::new();
    if blank > 0 && (repeats > 0 || !table.is_pdf) {
        let mut next: Vec<Option<String>> = vec![None; raws.len()];
        let mut below = None;
        for (i, raw) in raws.iter().enumerate().rev() {
            next[i] = below.clone();
            if raw.dated && !raw.not_booked {
                below = Some(raw.date.clone());
            }
        }
        let mut next = next.into_iter();
        raws.retain_mut(|raw| {
            let is_open = next.next().is_none_or(|n| n.as_ref() != Some(&raw.date));
            let is_unsure = is_open && is_blank(raw) && !raw.not_booked;
            if blank > repeats {
                day_from_above.extend(is_unsure.then_some(raw.at));
                return true;
            }
            raw.is_day_unsure = is_unsure;
            // One that may be a sum is asked about.
            let is_lost = raw.is_day_unsure && !raw.is_total;
            if is_lost {
                kinds[raw.at] = Kind::Unreadable("no date".to_string());
            }
            !is_lost
        });
    }

    let mut position = 0;
    for raw in &mut raws {
        raw.row.position = position;
        position += 1 + usize::from(raw.fee.is_some());
    }

    Ok(Sorted {
        kinds,
        raws,
        empty,
        is_name_unsure,
        pending_lines,
        first_balance,
        day_from_above,
    })
}
