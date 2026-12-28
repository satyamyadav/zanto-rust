//! What became of each line of the file. Each one is explained, or it is unread, and a file with an
//! unread line is never "checked". Whatever isn't recognised here is unread: that a line isn't
//! a clean amount is no reason to pass over it.

use super::*;
use std::collections::{BTreeSet, HashMap, HashSet};

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Outcome {
    Payment,
    /// Part of the name of a payment.
    Part,
    Header,
    /// Balances and sums that the payments lead to.
    Fits,
    /// Pending or cancelled.
    Later,
    /// By the answer of the user, or because the balances show that nothing happened.
    LeftOut,
    /// Name, amount and day of a payment on another page, like in a list of the largest ones.
    Repeats,
    /// Its numbers are something else, by a rule of `is_no_payment`. Named, if the balances don't
    /// show that no payment is missing.
    Other,
    /// Nothing that could be money.
    Words,
    Unread {
        why: String,
        /// It begins with a date, like a payment.
        dated: bool,
    },
}

/// Every number of a text that could be money. `None`: like one, but it can't be read.
pub(super) fn numbers(r: &Reader, text: &str) -> Vec<Option<i64>> {
    let text = printed(text);
    let decimals = r.decimals as usize;
    let is_fraction = |t: &str| {
        let part = t.rsplit_once([',', '.']).map_or("", |(_, f)| f);
        let is_digit = |c: char| c.is_ascii_digit() || ['O', 'o', 'l', 'I'].contains(&c);
        part.len() == decimals && part.chars().all(is_digit)
    };
    // "6.11" is a date in other places.
    if text.is_empty()
        || is_date(text) && !(decimals > 0 && fraction_len(text, r.separator) == decimals)
    {
        return vec![];
    }
    let has_whole = decimals == 0 || r.table.typed_numbers;
    if let Ok(value) = parse_amount(text, r.decimals, r.separator) {
        let is_money = has_whole || is_fraction(text.trim_matches(|c: char| !c.is_ascii_digit()));
        return if is_money {
            vec![Some(value.abs())]
        } else {
            vec![]
        };
    }
    let mut rest = text.to_string();
    for date in dates_in(text) {
        // "3 3.00-", "8.19 09" and "1,10" are no dates.
        let is_money = |w: &str| decimals > 0 && fraction_len(w, r.separator) == decimals;
        if !date.split_whitespace().any(is_money) {
            rest = rest.replacen(&date, " ", 1);
        }
    }
    let words: Vec<&str> = rest.split_whitespace().collect();
    let read = |(i, word): (usize, &&str)| {
        let is_rate = word.contains('%') || words.get(i + 1).is_some_and(|w| w.starts_with('%'));
        // "50.00*", "(15.00)", "USD85.00", "5O.00"
        let core = word.trim_matches(|c: char| !c.is_alphanumeric());
        let from = core.find(|c: char| c.is_ascii_digit())?;
        let core = &core[from..];
        let is_money = match decimals {
            0 => core.contains(',') || word.contains(['¥', '₩', '￥']),
            _ => is_fraction(core),
        };
        // "10:12", "01/12", "1.2.3"
        let is_other = core.contains([':', '/'])
            || is_date(core) && fraction_len(core, r.separator) != decimals;
        (is_money && !is_rate && !is_other).then(|| {
            parse_amount(core, r.decimals, r.separator)
                .ok()
                .map(i64::abs)
        })
    };
    words.iter().enumerate().filter_map(read).collect()
}

/// The words of a line that name nothing but a number: "Account 12345", "Page 3".
const NUMBERED: List = List(
    "account|acct|a/c|checking|savings|current|count|no|nr|number|ref|reference|id|page|statement|card|ending|branch|code|sort|\
     points|year|phone|tel|fax|box|days|to|von|of",
);

/// "Hotel stay 45": a whole number at the end of a dated line, that nothing says is something else.
fn whole_at_end(text: &str) -> Option<i64> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let [.., before, last] = words[..] else {
        return None;
    };
    let last = last.trim_matches(|c: char| !c.is_ascii_digit() && c != ',' && c != '.');
    let before = before.to_lowercase();
    let before = before.trim_matches(|c: char| !c.is_alphanumeric());
    let is_name = before.contains(char::is_alphabetic) && !is_date(&format!("1 {before} 2024"));
    (last.len() <= 6 && is_name && !NUMBERED.has(before) && !last.contains([',', '.']))
        .then(|| last.parse().ok())?
}

/// The amounts of a line, each with the words that say what it is.
fn labelled(r: &Reader, i: usize) -> Vec<(String, Option<i64>)> {
    let lines = &r.table.lines;
    let cells = &lines[i].cells;
    let words = |c: &Cell| {
        let is_word = |w: &&str| w.contains(char::is_alphabetic);
        let words = c.text.split_whitespace().filter(is_word);
        words.collect::<Vec<_>>().join(" ").to_lowercase()
    };
    let mut out = Vec::new();
    for (at, c) in cells.iter().enumerate() {
        let found = numbers(r, &c.text);
        if found.is_empty() {
            continue;
        }
        // "USD 45.00" says nothing about it.
        let own = |t: &String| t.len() > 3;
        let left = || cells[..at].iter().rev().map(words).find(own);
        let above = || {
            let near = lines[..i].iter().rev().take(2);
            let mut near = near.filter(|l| l.page == lines[i].page);
            near.find_map(|l| {
                let over = l.cells.iter().find(|a| a.x0 <= c.x1 && c.x0 <= a.x1);
                over.map(words).filter(own)
            })
        };
        let right = || cells[at + 1..].iter().map(words).find(own);
        let label = Some(words(c)).filter(own).or_else(left);
        let label = label.or_else(above).or_else(right).unwrap_or_default();
        // "Dr Count", and below it 3.
        let is_whole = !c.text.contains([',', '.']);
        if is_whole && label.split_whitespace().any(|w| NUMBERED.has(w)) {
            continue;
        }
        out.extend(found.into_iter().map(|v| (label.clone(), v)));
    }
    out
}

/// The only rules by which an amount may be passed over. Each is a reason, and has a test.
fn is_no_payment(r: &Reader, i: usize, label: &str, headings: &Headings) -> bool {
    let line = &r.table.lines[i];
    let text = full_text(line);
    let small = text.to_lowercase();
    // A rate and what it was counted on: "Cash advances 29.99% 124.86 3.18".
    headings.section[i] == Some(Section::Other)
        || text.contains('%')
        || is_of_a_year(&small)
        // "Generated On: 02-NOV-2026  Generated By: 70099887"
        || MADE.starts(&small)
        || is_sentence(r, line, &text)
        || r.table.is_pdf && ends_sentence(r, i)
        // A fee that wasn't taken: "Monthly service fee 10.00  You paid 0.00".
        || small.split_once("you paid").is_some_and(|(_, paid)| numbers(r, paid) == [Some(0)])
        || is_limit(label)
}

/// "Total fees charged in 2026".
fn is_of_a_year(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    let is_year = |w: &[&str]| {
        let year = w[1].trim_matches(|c: char| !c.is_ascii_digit());
        w[0] == "in" && year.len() == 4 && year.starts_with("20")
    };
    List("year to date|year-to-date|last year|this year|calendar year").is_in(text)
        || words.windows(2).any(is_year)
}

/// The bank explains something, in one cell or cut at its commas.
fn is_sentence(r: &Reader, line: &Line, text: &str) -> bool {
    let mut filled = line.cells.iter().filter(|c| !printed(&c.text).is_empty());
    // Also "12.50*".
    let is_number =
        |t: &str| t.contains(|c: char| c.is_ascii_digit()) && !t.contains(char::is_alphabetic);
    let is_one = match r.table.is_pdf {
        true => filled.count() == 1,
        false => !filled.any(|c| is_number(&c.text)),
    };
    // "Refund due to you, not paid yet: 60.00" says how much it is.
    let is_label =
        numbers(r, text).len() == 1 && text.rsplit_once(':').is_some_and(|(_, v)| is_amount(v));
    // "… 3 December Hotel 45.00" may be a payment, "… for deposits above 500.00" is none.
    let mut from_end = text.split_whitespace().rev();
    let is_last = from_end
        .next()
        .is_some_and(|w| is_amount(w.trim_end_matches('*')) && !w.ends_with('.'))
        && !from_end
            .next()
            .is_some_and(|w| List("above|below|over|under|than").has(w));
    is_one
        && text.split_whitespace().count() >= 8
        && !is_label
        && !(is_last && !dates_in(text).is_empty())
}

/// The last words of a sentence, on the next line: "to 40.00."
fn ends_sentence(r: &Reader, i: usize) -> bool {
    let near = || {
        r.table.lines[..i]
            .iter()
            .rev()
            .take(2)
            .flat_map(|l| &l.cells)
    };
    let goes_on = |text: &str| {
        let text = text.trim_end().to_lowercase();
        text.split_whitespace().count() >= 6 && (!text.ends_with('.') || text.ends_with(" rs."))
    };
    r.table.lines[i].cells.iter().any(|c| {
        c.text.trim_end().ends_with('.')
            && !numbers(r, &c.text).is_empty()
            && near().any(|a| (a.x0 - c.x0).abs() < 2.0 && goes_on(&a.text))
    })
}

/// "Credit limit", "Minimum payment", "Points". What the bank takes is money, whatever else the
/// label says, and the last balance has to fit, whatever kind it is.
fn is_limit(label: &str) -> bool {
    let mut words = label.split(|c: char| !c.is_alphanumeric());
    let is_taken = words
        .clone()
        .any(|w| List("fee|fees|charge|charges|charged|refund|refunded|paid").has(w));
    !is_taken
        && !balances::names_end(label)
        && (words.any(|w| NO_PAYMENT.has(w)) || NO_PAYMENT_PHRASES.is_in(label))
}

/// "Total", "Balance", "Purchases". "Service fee" can be one payment.
fn says_sum(label: &str) -> bool {
    let sums = List(
        "deposits|withdrawals|debits|credits|payments|purchases|charges|fees|additions|\
         subtractions|refunds|received|spent|paid|money|opening|closing",
    );
    let mut words = label.split(|c: char| !c.is_alphanumeric() && c != '/');
    words.any(|w| [TOTAL, BALANCE, CARRIED, sums].iter().any(|l| l.has(w)))
}

/// A browser prints the time of printing above or below each page.
pub(super) fn is_printed_at(line: &Line) -> bool {
    let text = text_of(line);
    let mut words = text.split([' ', ',']).filter(|w| !w.is_empty());
    let day = words.next().is_some_and(is_date);
    let time = words.next().and_then(|w| w.split_once(':'));
    day && time.is_some_and(|(h, m)| {
        h.parse::<u8>().is_ok() && m.get(..2).is_some_and(|m| m.parse::<u8>().is_ok())
    })
}

/// There are words beside its dates and amounts.
fn has_name(line: &Line) -> bool {
    line.cells.iter().any(|c| {
        let mut text = c.text.clone();
        for date in dates_in(&c.text) {
            text = text.replacen(&date, " ", 1);
        }
        let mut words = text.split(|c: char| !c.is_alphabetic());
        let is_word = |w: &str| {
            let is_unit = CURRENCIES.has(&w.to_uppercase()) || mark(w).is_some();
            w.chars().count() > 1 && !is_unit
        };
        !is_date(&c.text) && words.any(is_word)
    })
}

/// What the payments lead to.
struct Known {
    balances: HashSet<i64>,
    sums: HashSet<i64>,
    paid_in: i64,
    paid_out: i64,
}

impl Known {
    fn of(rows: &[Row], raws: &[Raw], opening: Option<i64>) -> Known {
        let net = |r: &Row| net(r.amount, r.direction).unwrap_or(0);
        // A table of daily balances goes by day, the payments can go by section.
        let mut by_day: Vec<&Row> = rows.iter().collect();
        by_day.sort_by(|a, b| a.date.cmp(&b.date));
        // Also of rows that were left out.
        let own = raws.iter().filter_map(|r| r.row.balance);
        let mut balances: HashSet<i64> = own.chain(opening).map(i64::abs).collect();
        for order in [rows.iter().collect(), by_day] {
            let mut running = opening;
            for row in order {
                running = running.map(|b| b + net(row));
                balances.extend(running.map(i64::abs));
            }
        }
        let paid = |is_in: bool| -> i64 {
            let nets = rows.iter().map(net).filter(|n| (*n > 0) == is_in);
            nets.map(i64::abs).sum()
        };
        let (paid_in, paid_out) = (paid(true), paid(false));
        Known {
            balances,
            sums: [
                paid_in,
                paid_out,
                (paid_in - paid_out).abs(),
                paid_in + paid_out,
            ]
            .into(),
            paid_in,
            paid_out,
        }
    }
}

/// "Total" of what stands above it, from any payment on: what is paid in, out, and both, up to
/// each of them.
#[derive(Default)]
struct Above {
    now: [i64; 3],
    before: HashSet<(usize, i64)>,
}

impl Above {
    fn add(&mut self, value: i64) {
        self.before.extend(self.now.into_iter().enumerate());
        self.now[usize::from(value < 0)] += value.abs();
        self.now[2] += value;
    }
    fn has(&self, sum: i64) -> bool {
        let is_since = |(i, now): (usize, i64)| {
            self.before.contains(&(i, now - sum)) || self.before.contains(&(i, now + sum))
        };
        self.now.into_iter().enumerate().any(is_since)
    }
}

/// Values below each other, or beside each other, that together are all that was paid in or out:
/// "Purchases 390.00", "Fees 29.00".
fn add_up(values: &[(usize, i64)], known: &Known) -> HashSet<(usize, i64)> {
    let mut out = HashSet::new();
    for from in 0..values.len() {
        let mut sum = 0;
        for (n, (_, value)) in values[from..].iter().take(12).enumerate() {
            sum += value;
            if n > 0 && sum > 0 && [known.paid_in, known.paid_out].contains(&sum) {
                out.extend(&values[from..=from + n]);
            }
        }
    }
    out
}

/// The lines from the start balance to the end balance, with nothing between them but amounts
/// that lead from one to the other: "Payments 200.00 CR", "Interest 3.88".
fn summary(told: &Told, amounts: &[Vec<(String, Option<i64>)>]) -> BTreeSet<usize> {
    let (Some(from), Some(to)) = (told.found.opening, told.closing) else {
        return BTreeSet::new();
    };
    // More of them could lead anywhere.
    const MOST: usize = 8;
    let lines = |balance: i64, role: Role| {
        let claims = told.claims.iter().filter(move |c| c.role == role);
        let is_it = move |c: &&balances::Claim| c.value.is_some_and(|v| v.0.abs() == balance.abs());
        claims.filter(is_it).map(|c| c.value_line)
    };
    for start in lines(from, Role::Start) {
        let ends = lines(to, Role::End).chain(lines(to, Role::Now));
        for end in ends.filter(|end| (start..start + 13).contains(end)) {
            let values = amounts[start..=end].iter().flatten().map(|(_, v)| *v);
            let Some(values) = values.collect::<Option<Vec<i64>>>() else {
                continue;
            };
            // The balances themselves are the first and the last.
            let is_known = |b: i64| move |v: &i64| v.abs() == b.abs();
            let first = values.iter().position(is_known(from));
            let last = values.iter().rposition(is_known(to));
            let Some(between) = first.zip(last).and_then(|(a, b)| values.get(a + 1..b)) else {
                continue;
            };
            let between: Vec<i64> = between.iter().filter(|v| **v != 0).copied().collect();
            let has_payment = told.sorted.raws.iter().any(|raw| {
                let at = told.at[raw.at];
                start <= at && at <= end
            });
            let leads = (0..1u32 << between.len().min(MOST)).any(|signs| {
                let sign = |i: usize| if signs >> i & 1 == 0 { 1 } else { -1 };
                let sum: i64 = between.iter().enumerate().map(|(i, v)| sign(i) * v).sum();
                sum == to - from
            });
            if between.len() <= MOST && !has_payment && leads {
                return (start..=end).collect();
            }
        }
    }
    BTreeSet::new()
}

/// What the payments say about each line. `rows` are those that are imported.
pub(super) struct Told<'a> {
    pub(super) headings: &'a Headings,
    pub(super) sorted: &'a Sorted,
    /// Of each line of the grid, its line in the table.
    pub(super) at: &'a [usize],
    /// For each line of the table, the payment whose name it is a part of.
    pub(super) owners: &'a [Option<usize>],
    pub(super) claims: &'a [balances::Claim],
    pub(super) rows: &'a [Row],
    pub(super) found: &'a Check,
    pub(super) closing: Option<i64>,
    /// The balances at both ends are printed, and prove the payments.
    pub(super) ends_proven: bool,
    /// Lines without an amount, between balances that show that nothing is missing.
    pub(super) harmless: &'a [usize],
}

pub(super) struct Found {
    /// The outcome of each line of the file.
    pub(super) lines: Vec<Outcome>,
    /// The first balance that isn't understood.
    pub(super) unclear: Option<String>,
    /// Lines with a sum that doesn't follow from payments that don't add up.
    pub(super) unproven: Vec<usize>,
}

pub(super) fn outcomes(r: &Reader, told: &Told) -> Result<Found, Problem> {
    let (table, grid) = (r.table, &r.grid);
    let (raws, rows) = (&told.sorted.raws, told.rows);
    let is_held = told.found.status == "held";
    let mut known = Known::of(rows, raws, told.found.opening);
    // That it doesn't fit is said already.
    known.balances.extend(told.closing.map(i64::abs));
    // "Pending charges 163.20"
    let later = raws.iter().filter(|r| r.not_booked).map(|r| r.value);
    known.sums.insert(later.sum::<i64>().abs());
    let all = table.lines.len();
    let mut out: Vec<Option<Outcome>> = vec![None; all];

    let imported: HashMap<usize, i64> = rows
        .iter()
        .map(|r| (r.position, net(r.amount, r.direction).unwrap_or(0)))
        .collect();
    let mut paid: Vec<Option<i64>> = vec![None; all];
    for raw in raws {
        let own = imported.get(&raw.row.position).copied();
        paid[grid.at[raw.at]] = own;
        let outcome = match (own.is_some(), raw.not_booked) {
            (true, _) => Outcome::Payment,
            (_, true) => Outcome::Later,
            _ => Outcome::LeftOut,
        };
        for at in [raw.first, raw.at] {
            out[grid.at[at]] = Some(outcome.clone());
        }
    }
    // A payment of 0.00, beside a balance that didn't change.
    for i in &told.sorted.empty {
        let mut all = labelled(r, grid.at[*i]).into_iter();
        if all.all(|(_, v)| v.is_some_and(|v| v == 0 || known.balances.contains(&v))) {
            out[grid.at[*i]] = Some(Outcome::LeftOut);
        }
    }
    // "Purchases 388.72" in a box: all below one heading.
    let is_new = |i: usize| grid.is_header[i] || told.headings.at.binary_search(&i).is_ok();
    let starts: Vec<usize> = (0..all).filter(|i| is_new(*i)).chain([all]).collect();
    for part in starts.windows(2) {
        let own = paid[part[0]..part[1]].iter().flatten();
        known.sums.insert(own.sum::<i64>().abs());
    }
    for i in &told.sorted.pending_lines {
        out[grid.at[*i]] = Some(Outcome::Later);
    }
    for i in told.harmless {
        out[grid.at[*i]] = Some(Outcome::LeftOut);
    }

    // Balances first: one that doesn't fit is told by its name.
    let is_known = |v: i64| known.balances.contains(&v.abs());
    let mut doubted: HashSet<(usize, i64)> = HashSet::new();
    let mut understood: HashSet<(usize, i64)> = HashSet::new();
    let mut unclear = None;
    for claim in told.claims {
        // "Current balance" can be that of the day on which the file was made.
        let is_later = claim.role == Role::Now && told.ends_proven;
        let is_last = |v: i64| told.found.end.is_none_or(|end| end.abs() == v.abs());
        match claim.value {
            Some((v, _)) if is_known(v) && (claim.role != Role::Now || is_last(v)) => {
                understood.insert((claim.value_line, v.abs()));
            }
            Some((value, _)) => {
                doubted.insert((claim.value_line, value.abs()));
                if !is_later && unclear.is_none() {
                    unclear = Some(claim.text.clone());
                }
            }
            None => unclear = unclear.or_else(|| Some(claim.text.clone())),
        }
    }

    // What stands beside or below a sum, to add up.
    let is_dated = |i: usize| {
        let cells = &table.lines[i].cells;
        let first = cells.iter().find(|c| !printed(&c.text).is_empty());
        let place = grid.at.binary_search(&i).ok();
        first.is_some_and(|c| dates_begin(&c.text))
            || place.is_some_and(|n| is_date(r.get(&grid.lines[n].1, Date)))
    };
    let amounts: Vec<Vec<(String, Option<i64>)>> = (0..all)
        .map(|i| match out[i] {
            Some(_) => vec![],
            None => labelled(r, i),
        })
        .collect();
    let undated = (0..all).filter(|i| out[*i].is_none() && !is_dated(*i));
    let values: Vec<(usize, i64)> = undated
        .flat_map(|i| amounts[i].iter().filter_map(move |(_, v)| Some((i, (*v)?))))
        // "Purchases 388.72   New balance 709.17"
        .filter(|(_, value)| !known.balances.contains(value))
        .collect();
    let together = add_up(&values, &known);
    let single: HashSet<i64> = rows.iter().map(|r| r.amount).collect();

    let same_as_paid = |i: usize, value: i64| {
        let text = text_of(&table.lines[i]).to_lowercase();
        rows.iter().any(|row| {
            row.amount == value
                && row.page != table.lines[i].page
                && !row.description.is_empty()
                && text.contains(&row.description.to_lowercase())
        })
    };
    let unreadable = |i: usize| {
        let place = grid.at.binary_search(&i).ok()?;
        match &told.sorted.kinds[place] {
            Kind::Unreadable(why) => Some(why.clone()),
            _ => None,
        }
    };

    // The numbers below "Opening balance", "Debits", "Closing balance" are no payment.
    let is_value = |i: usize| told.claims.iter().any(|c| c.value_line == i);
    let mut above = Above::default();
    // In a box, or behind the sums.
    let is_last_balance = |v: i64| {
        told.found.status == "verified" && told.found.end.is_some_and(|end| end.abs() == v)
    };
    let summary = summary(told, &amounts);
    let unproven = std::cell::RefCell::new(BTreeSet::new());
    for i in 0..all {
        if i % 1000 == 0 {
            r.in_time()?;
        }
        if let Some(value) = paid[i] {
            above.add(value);
        }
        if out[i].is_some() {
            continue;
        }
        let line = &table.lines[i];
        let dated = is_dated(i);
        let quoted = || format!("\"{}\"", text_of(line));
        let is_part = grid
            .at
            .binary_search(&i)
            .is_ok_and(|n| told.owners[n].is_some());
        // Below "Statement date" and "Minimum payment", or "Daily balances", a date is no payment.
        let section = told.headings.section[i];
        let is_listed = matches!(section, Some(Section::Other | Section::Daily));
        // "4.07" can be an amount as well.
        let has_date = dated
            || line.cells.iter().any(|c| {
                // "9.00 DR 09/10/2026"
                let beside = || {
                    let date = dates_in(&c.text).into_iter().next();
                    date.is_some_and(|d| is_amount(&c.text.replacen(&d, "", 1)))
                };
                // "4.15 09 Oct Bravo"
                let behind = c.text.split_once(' ');
                let is_behind = behind.is_some_and(|(v, rest)| is_amount(v) && dates_begin(rest));
                is_date(&c.text) && !is_amount(&c.text) || is_behind || beside()
            });
        let is_named = has_date && !is_listed && has_name(line);
        let is_made = !dated && MADE.starts(&text_of(line).to_lowercase());
        // Words beside a date and an amount are those of a payment, whatever else fits.
        // "Totals 1,501.25 300.00", in and out.
        let own = &amounts[i];
        let is_paid_sum = |(_, v): &(_, Option<i64>)| v.is_some_and(|v| known.sums.contains(&v));
        // "Total 1,450.00 5,310.00 14,485.00": the balance behind them.
        let sums = own.iter().take_while(|v| is_paid_sum(v)).count();
        let is_totals = sums > 1
            && own[sums..]
                .iter()
                .all(|(_, v)| v.is_some_and(is_last_balance));
        let is_fitting = |(label, value): &(String, Option<i64>)| {
            let Some(value) = *value else { return false };
            if value == 0 || doubted.contains(&(i, value)) {
                return true;
            }
            // "Debit" beside a name is the kind of a payment.
            let is_kind = !label.is_empty() && only_mark(label).is_some();
            let names_sum = !is_kind && (is_sum_only(label) || balances::is_plain(label));
            let fits = known.balances.contains(&value)
                || known.sums.contains(&value)
                || above.has(value) && !single.contains(&value);
            if is_named {
                // "3 May Interest paid 5.00" can be there once more.
                let is_clear = TOTAL.is_in(label) || balances::is_plain(label);
                let is_new = !single.contains(&value) || told.ends_proven && is_clear;
                return names_sum && fits && is_new;
            }
            if told.ends_proven {
                let is_single = names_sum && single.contains(&value);
                // "Closing balance 24.00 3,816.00", below a column for the tax in each amount.
                let is_beside = understood.iter().any(|u| u.0 == i) && balances::is_plain(label);
                // "02/13 Kennels 12.00" is no sum of the only fee, also 12.00.
                let is_twin =
                    has_date && single.contains(&value) && !known.balances.contains(&value);
                return fits && !is_twin
                    || is_single
                    || is_beside
                    || together.contains(&(i, value))
                    || summary.contains(&i);
            }
            // Nothing shows that no payment is missing. In a statement that doesn't add up, no sum fits.
            let is_sum = label.is_empty() || says_sum(label);
            let is_proven = fits && (is_totals || !single.contains(&value));
            if is_held && is_sum && !fits {
                unproven.borrow_mut().insert(i);
            }
            is_sum && (is_held || is_proven)
                || understood.contains(&(i, value))
                || is_last_balance(value)
        };
        // "ground rent 1,140.00 agreed", in the column for names and nothing beside it.
        let is_text = grid.at.binary_search(&i).is_ok_and(|n| {
            let cells = &grid.lines[n].1;
            let last = r.get(cells, Description);
            // "Commission 1.39" below the amount in the other currency.
            let is_beside = [Date, Debit, Credit, Amount, Balance]
                .iter()
                .all(|f| r.get(cells, *f).is_empty());
            told.ends_proven && is_beside && !own.iter().any(|(label, _)| says_sum(label))
                || matches!(told.sorted.kinds[n], Kind::Text)
                    && !last.split_whitespace().last().is_some_and(is_amount)
        });
        // An amount and a balance beside each other are no words of a name.
        let has_money = |c: &&Cell| !numbers(r, &c.text).is_empty();
        let is_row = line.cells.iter().filter(has_money).count() > 1;
        // "2.99 CR PLONKA ZORBA": with its direction it is a payment in one piece.
        let is_paid = line.cells.iter().any(|c| {
            let words: Vec<&str> = c.text.split_whitespace().collect();
            let is_marked = |w: &[&str]| is_amount(w[0]) && only_mark(w[1]).is_some();
            let is_minus = |w: &&&str| w.starts_with('-') && is_amount(w.trim_end_matches('*'));
            let mut ends = words.first().into_iter().chain(words.last());
            words.windows(2).any(is_marked) || words.len() > 1 && ends.any(|w| is_minus(&w))
        });
        let rest: Vec<_> = own.iter().filter(|a| !is_fitting(a)).collect();
        let whole = || {
            let text = text_of(line);
            // Points are whole numbers, and no money.
            let is_no_money = told.headings.is_points[i] || is_printed_at(line);
            dated && !is_no_money && own.is_empty() && whole_at_end(&text).is_some()
        };
        let is_excused = |(label, value): &(String, Option<i64>)| {
            *value == Some(0) || is_no_payment(r, i, label, told.headings)
        };
        out[i] = Some(match unreadable(i) {
            // "Pending" above the first table that zanto knows.
            _ if section == Some(Section::NotBooked)
                && !own.is_empty()
                && grid.at.binary_search(&i).is_err() =>
            {
                Outcome::Later
            }
            Some(why) if !is_value(i) && (dated || !own.iter().all(is_excused)) => {
                Outcome::Unread { why, dated: true }
            }
            _ if (is_part || is_text)
                && !is_row
                && !(is_paid && !own.is_empty())
                && !(has_date && !own.is_empty()) =>
            {
                // An amount that no name shows.
                match is_part || rest.is_empty() {
                    true => Outcome::Part,
                    false => Outcome::Other,
                }
            }
            _ if rest.is_empty() && whole() => Outcome::Unread {
                why: quoted(),
                dated,
            },
            _ if rest.is_empty() && grid.is_header[i] => Outcome::Header,
            _ if rest.is_empty() && own.is_empty() => Outcome::Words,
            _ if rest.is_empty() => Outcome::Fits,
            _ if rest
                .iter()
                .all(|(_, v)| v.is_some_and(|v| same_as_paid(i, v))) =>
            {
                Outcome::Repeats
            }
            _ if (!is_named || is_made) && rest.iter().all(|a| is_excused(a)) => Outcome::Other,
            _ => Outcome::Unread {
                why: quoted(),
                dated: has_date && !is_listed,
            },
        });
    }
    Ok(Found {
        lines: out.into_iter().flatten().collect(),
        unclear,
        unproven: unproven.into_inner().into_iter().collect(),
    })
}
