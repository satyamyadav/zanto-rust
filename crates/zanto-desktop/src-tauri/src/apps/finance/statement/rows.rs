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
#[derive(Default)]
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
    /// Interest and fees without a date, below a heading for them.
    pub(super) day_from_end: Vec<usize>,
    /// Payments right below the start balance, which has their day.
    pub(super) day_from_start: usize,
}

pub(super) fn sort(r: &Reader, headings: &Headings) -> Result<Sorted, Problem> {
    let mut sorter = Sorter::new(r, headings);
    for i in 0..r.grid.lines.len() {
        r.in_time()?;
        let kind = sorter.line(i);
        sorter.out.kinds.push(kind);
    }
    if let Some(w) = sorter.waiting.take().filter(|w| !w.text.is_empty()) {
        sorter.no_amount(w);
    }
    let Sorter {
        mut out, balances, ..
    } = sorter;
    let fees = out.raws.iter().filter(|r| r.fee.is_some()).count();
    if out.raws.len() + fees > MAX_ROWS {
        return too_many_rows();
    }
    doubt_undated(r, &mut out);
    add_balances(&mut out, balances);
    doubt_days(r, &mut out);
    let mut position = 0;
    for raw in &mut out.raws {
        raw.row.position = position;
        position += 1 + usize::from(raw.fee.is_some());
    }
    Ok(out)
}

/// What a line says, before anything is made of it.
struct Facts<'a> {
    line: &'a Line,
    cells: &'a [String],
    date: &'a str,
    description: &'a str,
    dated: bool,
    has_amount: bool,
    is_total: bool,
    /// It can't be a payment beside a date and an amount either.
    is_plain_sum: bool,
    /// It counts only if the balances or the user say so.
    is_doubtful: bool,
    is_cancelled: bool,
    not_booked: bool,
    has_cents: bool,
    /// Balances of the day, or rates.
    is_no_payment: bool,
    section: Option<Section>,
    ended: Option<Section>,
}

/// "21.49%(v)(d)" in a cell of its own.
fn is_rate(cell: &Cell) -> bool {
    cell.text.starts_with(|c: char| c.is_ascii_digit()) && cell.text.contains('%')
}

struct Sorter<'a> {
    r: &'a Reader<'a>,
    headings: &'a Headings,
    /// "Debit (AED)" in an account in dollars. Of debit, credit, amount and balance.
    foreign_headers: [Option<String>; 4],
    /// Of debit, credit and amount: some have decimals.
    with_fraction: [bool; 3],
    previous_date: Option<String>,
    /// That is the day of the start balance.
    is_start_day: bool,
    /// The headings of interest and fees, and the last day of the statement as printed.
    charges: Vec<usize>,
    last_day: Option<String>,
    /// Lines of balances whose names stand above them.
    values: Vec<usize>,
    /// A dated line whose amount is printed on the next line: its description and balance.
    waiting: Option<Waiting>,
    /// Dated lines with only a balance, like "Balance of the day" in any language.
    balances: Vec<(usize, i64)>,
    out: Sorted,
}

impl<'a> Sorter<'a> {
    fn new(r: &'a Reader<'a>, headings: &'a Headings) -> Self {
        let foreign_header = |field: Field| {
            let header = r.grid.columns.get(*r.fields.get(&field)?)?;
            (!r.currency.is_empty()).then(|| other_currency(header, r.currency))?
        };
        let lines = &r.table.lines;
        let is_charge = |i: &&usize| CHARGE_HEADINGS.is_in(&text_of(&lines[**i]).to_lowercase());
        let charges: Vec<usize> = headings.at.iter().filter(is_charge).copied().collect();
        let ends = |i: usize| balances::claims(lines, i, "", r.decimals, r.separator);
        let ends = (0..lines.len())
            .filter(|i| r.table.is_pdf && !r.grid.is_header[*i])
            .flat_map(ends);
        let ends =
            ends.filter(|c| c.line != c.value_line && [Role::Start, Role::End].contains(&c.role));
        let mut sorter = Sorter {
            values: ends.map(|c| c.value_line).collect(),
            r,
            headings,
            last_day: (r.table.is_pdf && !charges.is_empty())
                .then(|| last_day(lines))
                .flatten(),
            charges,
            foreign_headers: [Debit, Credit, Amount, Balance].map(foreign_header),
            with_fraction: [false; 3],
            previous_date: None,
            is_start_day: false,
            waiting: None,
            balances: Vec::new(),
            out: Sorted::default(),
        };
        sorter.with_fraction = [Debit, Credit, Amount].map(|f| {
            let mut lines = r.grid.lines.iter();
            lines.any(|(_, cells)| sorter.fraction(r.get(cells, f)))
        });
        sorter
    }

    /// It has decimals.
    fn fraction(&self, text: &str) -> bool {
        text.trim_end()
            .rsplit_once(self.r.separator)
            .is_some_and(|(_, f)| f.starts_with(|c: char| c.is_ascii_digit()))
    }

    /// A currency below its amount is no amount.
    fn get(&self, cells: &'a [String], field: Field) -> &'a str {
        match cell(cells, self.r.fields.get(&field)) {
            text if MONEY.contains(&field) && CURRENCIES.has(text) => "",
            text => text,
        }
    }

    /// Banks print no day beside interest and fees below their own heading: they are of the last
    /// one. Unless a payment below that heading has a day.
    fn charged_at_end(&self, i: usize) -> Option<String> {
        let at = &self.r.grid.at;
        let heading = self.headings.at.iter().rfind(|h| **h < at[i])?;
        let is_first = self.out.raws.last().is_none_or(|r| at[r.at] < *heading)
            || self
                .out
                .day_from_end
                .last()
                .is_some_and(|n| at[*n] > *heading);
        (is_first && self.waiting.is_none() && self.charges.contains(heading))
            .then(|| self.last_day.clone())?
    }

    fn no_amount(&mut self, w: Waiting) {
        match w.balance {
            Some(balance) if says_balance(&w.text) => self.balances.push((w.line, balance)),
            None if w.text.is_empty() => {}
            _ if w.has_number => {
                let text = text_of(self.r.grid.lines[w.line].0);
                self.out.kinds[w.line] = Kind::Unreadable(format!("\"{text}\""));
            }
            _ => self.out.kinds[w.line] = Kind::Unreadable("no amount".to_string()),
        }
    }

    fn facts(&self, i: usize) -> Facts<'a> {
        let (table, grid) = (self.r.table, &self.r.grid);
        let (line, cells) = (grid.lines[i].0, &grid.lines[i].1);
        let at = grid.at[i];
        let get = |f| self.get(cells, f);
        let (date, description) = (get(Date), get(Description));
        let texts = [description, date];
        let labelled = |labels: List| texts.iter().any(|t| labels.starts(t));
        let dated = is_date(date);
        let has_amount = [Debit, Credit, Amount, Fee]
            .iter()
            .any(|f| !printed(get(*f)).is_empty());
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
        let is_plain_sum = is_balance || labelled(SUMS);
        // "Card 4418 Withdrawals Subtotal"
        let ends_total = |t: &str| {
            let last = t.split_whitespace().last().unwrap_or("").to_lowercase();
            !dated && TOTAL.has(&last) && is_sum_only(t)
        };
        let is_total = is_plain_sum
            || labelled(TOTALS) && (!dated || is_sum_only(description))
            || ends_total(description);
        // Of another table: its payments count only if the balances or the user say so.
        // So do those below pending ones, if nothing says where these end.
        let (section, ended) = (self.headings.section[at], self.headings.after[at]);
        let is_other = section == Some(Section::Other);
        let has_balance = !printed(get(Balance)).is_empty();
        // Below "Interest rates", but the balance goes on.
        let is_row = dated && has_amount && has_balance;
        let says = |words: List| [get(Status), date].iter().any(|t| words.starts(t));
        let is_cancelled = says(CANCELLED);
        // A payment that isn't booked yet has no balance.
        let is_later = section == Some(Section::NotBooked);
        Facts {
            line,
            cells,
            date,
            description,
            dated,
            has_amount,
            is_total,
            is_plain_sum,
            is_doubtful: grid.is_other[i]
                || is_other
                || grid.is_again[i] && !self.headings.named[at]
                || ended == Some(Section::NotBooked)
                || is_later && has_balance,
            is_cancelled,
            not_booked: is_later && !has_balance || is_cancelled || says(NOT_BOOKED),
            has_cents: table.typed_numbers
                || [Debit, Credit, Amount]
                    .iter()
                    .any(|f| self.fraction(printed(get(*f)))),
            is_no_payment: section == Some(Section::Daily) || is_other && !is_row,
            section,
            ended,
        }
    }

    /// "-1,234.00" without quotes is two cells: "-1" and "234.00".
    fn is_split(&self, cells: &'a [String]) -> bool {
        let fields = &self.r.fields;
        if self.r.table.is_pdf || self.r.table.typed_numbers || self.r.separator != '.' {
            return false;
        }
        let is_free = |c: usize| !fields.values().any(|f| *f == c);
        let mut columns = [Debit, Credit, Amount].iter().zip(self.with_fraction);
        columns.any(|(f, others)| {
            let next = fields
                .get(f)
                .map(|c| c + 1)
                .filter(|c| !MONEY.iter().any(|f| fields.get(f) == Some(c)))
                .and_then(|c| cells.get(c))
                .map_or("", |c| c.trim());
            // "Gate, 24" is two cells as well, so the amount stands one further.
            let is_shifted = fields
                .get(f)
                .is_some_and(|c| is_free(c + 1) && self.fraction(next) && is_amount(next));
            let is_rest = || {
                next.split_once('.').is_some_and(|(whole, rest)| {
                    let mut digits = whole.bytes().chain(rest.bytes());
                    whole.len() == 3 && digits.all(|b| b.is_ascii_digit())
                })
            };
            let own = self.get(cells, *f);
            others && !printed(own).is_empty() && !self.fraction(own) && (is_shifted || is_rest())
        })
    }

    /// "CR" in small letters below an amount or a balance belongs to that one.
    fn marks_above(&mut self, f: &Facts<'a>) -> bool {
        let get = |field| self.get(f.cells, field);
        let mut filled = MONEY.iter().filter(|m| !printed(get(**m)).is_empty());
        let marks: Option<Vec<(Field, &'static str)>> = filled
            .by_ref()
            .map(|m| Some((*m, only_mark(get(*m))?)))
            .collect();
        let Some(marks) = marks.filter(|m| !m.is_empty() && !f.dated) else {
            return false;
        };
        let above = self.out.raws.last_mut();
        let Some(above) = above.filter(|r| r.row.page == f.line.page) else {
            return false;
        };
        for (field, direction) in marks {
            if field == Balance {
                let printed = above.row.balance;
                let printed = printed.and_then(|b| net(b.abs(), Some(direction)));
                above.row.balance = printed.map(|b| owned((b, Some(direction)), self.r.is_card));
                above.balance_marked = true;
            } else if above.column == Amount {
                above.row.direction = above.row.direction.or(Some(direction));
            }
        }
        true
    }

    fn line(&mut self, i: usize) -> Kind {
        let (table, grid) = (self.r.table, &self.r.grid);
        // The last day of the pending payments isn't that of the first booked one.
        let sections = &self.headings.section;
        let is_new = |n: usize| sections[grid.at[i]] != sections[grid.at[n]];
        if i.checked_sub(1).is_some_and(is_new) {
            self.previous_date = None;
        }
        let f = self.facts(i);
        if self.marks_above(&f) {
            return match f.description.is_empty() {
                true => Kind::Other,
                false => Kind::Text,
            };
        }
        // "1 Oct Start balance", and the payments of that day below it.
        if f.dated && f.is_plain_sum && !f.has_amount && self.previous_date.is_none() {
            self.previous_date = Some(f.date.to_string());
            self.is_start_day = true;
        }
        self.is_start_day &= !f.dated || f.is_plain_sum;
        let mut more = f.cells.iter().skip(grid.columns.len());
        let too_wide = !table.is_pdf && more.any(|c| !c.is_empty());
        // A sentence below the table, in the first column of a CSV.
        let mut filled = f.cells.iter().filter(|c| !c.is_empty());
        let is_note = !f.dated
            && filled.next().is_some_and(|c| {
                let is_word = |w: &&str| w.chars().filter(|c| c.is_alphabetic()).count() > 1;
                c.split_whitespace().filter(is_word).count() > 3
            })
            && filled.next().is_none();
        let has_payment = f.dated && f.has_amount;
        let is_whole = !f.has_cents && self.with_fraction.contains(&true);

        let kind = if f.is_plain_sum && !has_payment
            || !f.dated && self.values.contains(&grid.at[i])
            || !f.dated && f.line.cells.iter().any(is_rate)
            || is_note && f.has_amount
            // An account number.
            || grid.above_header[i] && !f.dated && is_whole
            || f.is_no_payment
            || (f.is_doubtful || POINTS.is_in(&f.description.to_lowercase()))
                && self.headings.is_points[grid.at[i]]
                && f.has_amount
                && is_whole
            || self.headings.at.binary_search(&grid.at[i]).is_ok()
        {
            Kind::Other
        } else if f.not_booked && f.has_amount && !f.dated {
            self.out.pending_lines.push(i);
            Kind::Other
        } else if (too_wide || self.is_split(f.cells)) && (f.dated || f.has_amount) {
            Kind::Unreadable(
                "it has more or fewer values than the heading of the table".to_string(),
            )
        } else if f.has_amount {
            self.with_amount(i, &f)
        } else {
            self.without_amount(i, &f)
        };
        let kind = match kind {
            Kind::Unreadable(_) if f.is_doubtful || grid.above_header[i] => Kind::Other,
            Kind::Text if grid.above_header[i] => Kind::Other,
            kind => kind,
        };
        if matches!(kind, Kind::Transaction(Some(_))) {
            if let Some(w) = self.waiting.take() {
                self.no_amount(w);
            }
        }
        kind
    }

    fn without_amount(&mut self, i: usize, f: &Facts<'a>) -> Kind {
        let (r, table) = (self.r, self.r.table);
        let (date, own) = (f.date, self.get(f.cells, Balance));
        let has_digit = date.contains(|c: char| c.is_ascii_digit());
        if f.dated {
            let is_no_row = f.is_doubtful || r.grid.above_header[i];
            if is_no_row || period_in(&text_of(f.line)).is_some() {
                return Kind::Other;
            }
            let balance = r.money(own).ok().flatten();
            let has_number = |(c, text): (usize, &String)| {
                r.fields.get(&Balance) != Some(&c) && !numbers(r, text).is_empty()
            };
            let next = Waiting {
                line: i,
                text: f.description.to_string(),
                balance: balance.map(|b| owned((b, mark(own)), r.is_card)),
                has_number: f.cells.iter().enumerate().any(has_number),
            };
            if let Some(w) = self.waiting.replace(next) {
                self.no_amount(w);
            }
            self.previous_date = Some(date.to_string());
            return Kind::Other;
        }
        // A line that says less than a payment, but too much for a note.
        if !f.is_total && !printed(own).is_empty() && has_digit {
            return Kind::Unreadable(format!("\"{}\" is not a readable date", cut(date, 40)));
        }
        let others = f.cells.iter().enumerate().any(|(c, text)| {
            !text.is_empty()
                && r.fields.get(&Description) != Some(&c)
                && r.fields.get(&Reference) != Some(&c)
                && !CURRENCIES.has(text.trim())
        });
        // A name and the text beside it, both on two lines.
        let is_wrapped = others
            && !f.description.is_empty()
            && !self.out.raws.is_empty()
            && date.is_empty()
            && f.cells.iter().all(|c| numbers(r, c).is_empty());
        // Or a name that goes on below the date it is printed together with.
        let above = i.checked_sub(1).map(|n| r.grid.lines[n].0);
        let is_merged = table.is_pdf
            && !date.is_empty()
            && !date.starts_with(|c: char| c.is_ascii_digit())
            && above.is_some_and(|a| {
                let first = a.cells.first().map_or("", |c| c.text.as_str());
                dates_begin(first) && !is_date(first) && a.page == f.line.page
            });
        self.out.is_name_unsure |= !f.is_total && (is_wrapped || is_merged);
        match others || f.description.is_empty() && !table.is_pdf {
            true => Kind::Other,
            false => Kind::Text,
        }
    }

    fn with_amount(&mut self, i: usize, f: &Facts<'a>) -> Kind {
        let r = self.r;
        let get = |field| self.get(f.cells, field);
        let (dated, date, is_total) = (f.dated, f.date, f.is_total);
        // Without a known header, the header is a line like the others.
        let is_header = r.grid.header.is_none()
            && !dated
            && ![Debit, Credit, Amount, Fee]
                .iter()
                .any(|m| printed(get(*m)).contains(|c: char| c.is_ascii_digit()));
        if is_header {
            return Kind::Other;
        }
        let at_end = match dated || is_total {
            true => None,
            false => self.charged_at_end(i),
        };
        // "Previous balance" in a language zanto doesn't know, in the place of the date.
        let is_label = (r.grid.header.is_none() || at_end.is_some())
            && !date.is_empty()
            && !date.contains(|c: char| c.is_ascii_digit());
        if !dated && !date.is_empty() && !is_total && !is_label {
            return Kind::Unreadable(format!("\"{}\" is not a readable date", cut(date, 40)));
        }
        // "10 Oct 2026 Charlie -35.36" in one piece: the day of the line above is another.
        if !dated && f.line.cells.len() == 1 && dates_begin(f.description) {
            return Kind::Unreadable("its date isn't in a column of its own".to_string());
        }
        let is_dateless = !dated && self.previous_date.is_none() && at_end.is_none();
        if is_dateless && (is_total || r.grid.header.is_none()) {
            return Kind::Other;
        }
        let mut found: Vec<(Field, i64)> = Vec::new();
        for field in [Debit, Credit, Amount] {
            match r.money(get(field)) {
                Err(e) => return Kind::Unreadable(e),
                Ok(value) => found.extend(value.filter(|v| *v != 0).map(|v| (field, v))),
            }
        }
        let (fee, balance) = match (r.money(get(Fee)), r.money(get(Balance))) {
            (Err(e), _) | (_, Err(e)) => return Kind::Unreadable(e),
            (Ok(fee), Ok(balance)) => (fee.map(i64::abs).filter(|f| *f != 0), balance),
        };
        // shortcut: a row of 0.00 changes no money and is only counted, until someone misses one.
        if found.is_empty() && fee.is_none() {
            if dated && !is_total {
                self.out.empty.push(i);
            }
            return Kind::Other;
        }
        if is_dateless {
            return Kind::Unreadable("no date".to_string());
        }
        if found.len() > 1 && is_total && !dated {
            return Kind::Other;
        }
        // The columns of this page can stand elsewhere: then the amount is in the name, and the
        // balance in its place.
        let is_moved = r.table.is_pdf
            && balance.is_none()
            && r.fields.contains_key(&Balance)
            && ends_with_amount(f.line, f.description);
        if found.len() > 1 || is_moved {
            return Kind::Unreadable("more than one amount".to_string());
        }
        let mut raw = self.payment(i, f, is_label, found.first().copied(), fee, balance);
        if let Some(day) = at_end {
            (raw.date, raw.dated) = (day, true);
            self.out.day_from_end.push(i);
        } else {
            self.previous_date = Some(raw.date.clone());
        }
        self.out.day_from_start += usize::from(self.is_start_day && !raw.dated);
        self.out.raws.push(raw);
        Kind::Transaction(dated.then(|| date.to_string()))
    }

    fn payment(
        &mut self,
        i: usize,
        f: &Facts<'a>,
        is_label: bool,
        found: Option<(Field, i64)>,
        fee: Option<i64>,
        balance: Option<i64>,
    ) -> Raw {
        let r = self.r;
        let cells = f.cells;
        let (kind, own) = (self.get(cells, Mark), self.get(cells, Balance));
        // Only a fee: it is the payment.
        let (column, value) = found.unwrap_or((Debit, fee.unwrap_or(0)));
        let direction = match column {
            Debit => Some("out"),
            Credit => Some("in"),
            _ => type_mark(kind)
                .or_else(|| {
                    let side = r.choices.kinds.get(&kind.to_lowercase())?;
                    Some(if side == "in" { "in" } else { "out" })
                })
                .or_else(|| mark(self.get(cells, Amount))),
        };
        // A sign in a column of its own.
        let is_minus = column == Amount && kind == "-";
        let value = if is_minus { -value.abs() } else { value };
        let balance_mark = mark(own).or_else(|| only_mark(self.get(cells, BalanceMark)));
        let mut balance = balance.map(|b| owned((b, balance_mark), r.is_card));
        // Only the value date is printed on each line.
        let mut dated = f.dated || other_day(r, cells).is_some();
        let mut first = i;
        if !f.dated && !f.is_total {
            // An amount and a name of its own: that is another payment, and the line above it has
            // one that can't be read.
            let is_own = |w: &Waiting| w.has_number && !f.description.is_empty();
            match self.waiting.take() {
                Some(w) if is_own(&w) => self.no_amount(w),
                Some(w) => {
                    dated = true;
                    first = w.line;
                    balance = balance.or(w.balance);
                }
                None => {}
            }
        }
        let date = match f.dated {
            true => f.date.to_string(),
            false => self.previous_date.clone().unwrap_or_default(),
        };
        Raw {
            at: i,
            first,
            row: Row {
                position: 0,
                page: f.line.page,
                line: f.line.number,
                cells: cells.to_vec(),
                date: String::new(),
                description: match f.description {
                    "" if is_label => f.date.to_string(),
                    text => text.to_string(),
                },
                reference: self.get(cells, Reference).to_string(),
                category: self.get(cells, Category).to_string(),
                amount: value.abs(),
                direction,
                balance,
            },
            date,
            dated,
            value,
            column,
            fee: fee.filter(|_| found.is_some()),
            balance_marked: balance_mark.is_some(),
            foreign: self.foreign(cells, column),
            not_booked: f.not_booked,
            is_cancelled: f.is_cancelled,
            is_total: f.is_total || f.is_doubtful || List("pending").starts(f.description),
            is_undated: false,
            is_day_unsure: false,
            elsewhere: f.is_doubtful,
            taken_back: TAKEN_BACK.starts(self.get(cells, Status)),
            unclear_type: column == Amount && direction.is_none() && !printed(kind).is_empty(),
            section: f.section.or(f.ended),
            is_section_unsure: f.section.is_none() && f.ended.is_some(),
        }
    }

    /// The currency that a payment names, if it isn't that of the account.
    fn foreign(&self, cells: &'a [String], column: Field) -> Option<String> {
        let currency = self.r.currency;
        let words = |text: &str| -> Vec<String> {
            let words = text.split(|c: char| !c.is_alphanumeric());
            words.map(str::to_string).collect()
        };
        // "Billing amount (SAR)": whatever the shop's currency was, this is the account's.
        let header = self.r.fields.get(&column);
        let header = header.and_then(|i| self.r.grid.columns.get(*i));
        let is_own_header = header.is_some_and(|h| words(h).iter().any(|w| w == currency));
        if currency.is_empty() || is_own_header {
            return None;
        }
        let named = self.get(cells, Currency);
        if !named.is_empty() {
            let is_own = words(named)
                .iter()
                .any(|w| w.eq_ignore_ascii_case(currency));
            return (!is_own).then(|| named.to_uppercase());
        }
        let header = match column {
            Debit => 0,
            Credit => 1,
            _ => 2,
        };
        other_currency(self.get(cells, column), currency)
            .or_else(|| self.foreign_headers[header].clone())
            .or_else(|| other_currency(self.get(cells, Balance), currency))
            .or_else(|| self.foreign_headers[3].clone())
    }
}

/// A date in a column that isn't used, like "Value date". "11.06" is an amount as well.
fn other_day<'a>(r: &Reader, cells: &'a [String]) -> Option<&'a String> {
    let used = [Date, Description, Reference, Fee];
    let is_used = |c: usize| {
        let mut used = used.iter().chain(&MONEY);
        used.any(|f| r.fields.get(f) == Some(&c))
    };
    let mut others = cells.iter().enumerate();
    let found = others.find(|(c, text)| !is_used(*c) && is_date(text));
    found.map(|(_, text)| text)
}

/// Some statements print a date only once a day. If this one doesn't, an amount without a date may
/// be a sum below the table.
fn doubt_undated(r: &Reader, out: &mut Sorted) {
    let (raws, kinds) = (&mut out.raws, &mut out.kinds);
    let last_dated = raws.iter().rposition(|r| r.dated).unwrap_or(0);
    let mut above = raws.iter().take(last_dated);
    if !above.any(|r| !r.dated && !r.is_total) {
        raws.retain_mut(|raw| {
            if raw.dated {
                return true;
            }
            let name = match raw.row.description.as_str() {
                "" => r.get(&raw.row.cells, Date),
                name => name,
            };
            // "Interest" and "Service fee" can be payments, "Fees" beside a balance as well.
            let small = name.to_lowercase();
            let one = List("fee|interest|payment|withdrawal|deposit|refund|charge");
            let is_sum = TOTAL.is_in(&small)
                || raw.row.balance.is_none() && !small.split(' ').any(|w| one.has(w));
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
        let (a, b) = (r.grid.lines[above].0, r.grid.lines[here].0);
        let gap = (b.y - a.y) / (here - above) as f64;
        if a.page != b.page {
            continue;
        }
        if i > last_dated {
            let mut between = kinds[above + 1..here].iter();
            is_apart |=
                gap > 1.5 * largest_gap.max(1.0) || between.any(|k| matches!(k, Kind::Other));
            raws[i].is_total |= is_apart && !raws[i].dated && raws[i].row.balance.is_none();
        }
        largest_gap = largest_gap.max(gap);
    }
}

/// A line with only a balance belongs to the row above it.
fn add_balances(out: &mut Sorted, balances: Vec<(usize, i64)>) {
    for (line, balance) in balances {
        match out.raws.iter_mut().rfind(|r| r.at < line) {
            Some(above) if above.row.balance.is_none() => above.row.balance = Some(balance),
            Some(above) if above.row.balance == Some(balance) => {}
            Some(_) => out.kinds[line] = Kind::Unreadable("no amount".to_string()),
            None => out.first_balance = out.first_balance.or(Some((line, balance))),
        }
    }
}

/// A file that prints the same date twice prints it on each line. Between two days nobody knows
/// the date of a line without one.
fn doubt_days(r: &Reader, out: &mut Sorted) {
    let (raws, kinds) = (&mut out.raws, &mut out.kinds);
    let printed: Vec<&Raw> = raws.iter().filter(|r| r.dated && !r.not_booked).collect();
    let is_same = |w: &&[&Raw]| {
        let between = &kinds[w[0].at + 1..w[1].at];
        between
            .iter()
            .all(|k| matches!(k, Kind::Text | Kind::Other))
            && w[0].row.page == w[1].row.page
            && w[0].date == w[1].date
    };
    let repeats = printed.windows(2).filter(is_same).count();
    // Two dates that are the same on each line, and here the day of the line above is another.
    let days = |raw: &Raw| {
        let own = Some(r.get(&raw.row.cells, Date)).filter(|d| !d.is_empty());
        (own.map(String::from), other_day(r, &raw.row.cells).cloned())
    };
    let is_twice = raws.iter().all(|r| {
        let (own, other) = days(r);
        own.is_none() || other.is_none() || own == other
    });
    // Only a page prints a day once for all its payments.
    if is_twice || !r.table.is_pdf {
        // Where the others have it, a line without either has lost it.
        let has_other = raws.iter().any(|r| matches!(days(r), (None, Some(_))));
        let is_wrong = |r: &&Raw| {
            let (own, other) = days(r);
            own.is_none() && other.map_or(has_other, |d| d != r.date) && !r.not_booked
        };
        out.day_from_above = raws.iter().filter(is_wrong).map(|r| r.at).collect();
    }
    // "Total Energies" can be a payment.
    let is_name = |r: &Raw| !r.elsewhere && !is_sum_only(&r.row.description);
    let is_blank = |r: &Raw| !r.dated && (!r.is_total || r.is_undated || is_name(r));
    let blank = raws.iter().filter(|r| is_blank(r)).count();
    if blank == 0 {
        return;
    }
    if repeats == 0 && r.table.is_pdf {
        // One line without a day is no habit. Interest is often printed without one, and the
        // first payment of a bank that prints each day has lost its own.
        let is_charge = |r: &Raw| {
            let name = r.row.description.to_lowercase();
            let mut words = name.split(|c: char| !c.is_alphabetic());
            words.any(|w| List("fee|fees|interest|charge|charges|charged").has(w))
        };
        let is_blank = |r: &&Raw| is_blank(r);
        let habit = raws
            .iter()
            .filter(is_blank)
            // A sum has no day either.
            .filter(|r| !is_charge(r) && is_name(r) && (!r.is_total || r.is_undated))
            .count();
        if habit < 2 + out.day_from_start {
            let above = raws.iter().filter(is_blank).map(|r| r.at);
            out.day_from_above = above.collect();
        }
        return;
    }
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
            out.day_from_above.extend(is_unsure.then_some(raw.at));
            return true;
        }
        raw.is_day_unsure = is_unsure;
        // One that may be a sum is asked about, or the balances need it: then the day is told.
        out.day_from_above
            .extend((is_unsure && raw.is_total).then_some(raw.at));
        let is_lost = raw.is_day_unsure && !raw.is_total;
        if is_lost {
            kinds[raw.at] = Kind::Unreadable("no date".to_string());
        }
        !is_lost
    });
}
