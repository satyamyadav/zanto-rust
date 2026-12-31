//! Every form of a period that zanto reads in the model's `period`, which is only a period:
//! "may" and "2025" need no word before them, and "-", "until", days and "2 months ago" are
//! understood. A message is read by the fewer forms of `periods`, which gives the phrase it
//! accepts to `in_words` for its days.

use super::periods::*;
use super::said::{count, date_of, day_number, month_word, plain};
use super::*;

const UNTIL: &str = "to until till through thru";

/// "2026-11" as a number of month and year.
fn iso_month(word: &str) -> Option<(u32, i64)> {
    let (year, month) = word.split_once('-')?;
    let month: u32 = (month.len() == 2).then(|| month.parse().ok()).flatten()?;
    if !(1..=12).contains(&month) {
        return None;
    }
    Some((month, year_of(year)?))
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Grain {
    Day,
    Week,
    Month,
    Quarter,
    Year,
    /// "last 3 months", "since".
    Many,
}

#[derive(Debug, Clone)]
enum What {
    /// A month by name, with its year if that was said.
    Month(u32, Option<i64>),
    /// A day of a month: "3 Dec".
    Date(u32, u32, Option<i64>),
    Days(String, String, Grain),
}

/// Words that name one period.
struct Atom {
    at: usize,
    end: usize,
    what: What,
}

/// A period with its days known.
struct Span {
    from: String,
    to: String,
    grain: Grain,
}

impl What {
    fn year(&self) -> Option<i64> {
        match self {
            What::Month(_, year) | What::Date(_, _, year) => *year,
            What::Days(..) => None,
        }
    }

    /// Without a year of its own: of `year`.
    fn in_year(&self, year: i64) -> Option<Span> {
        let (from, to, grain) = match self {
            What::Month(month, of) => {
                let (from, to) =
                    month_days(&format!("{:04}-{month:02}", of.unwrap_or(year))).ok()?;
                (from, to, Grain::Month)
            }
            What::Date(month, day, of) => {
                let day = format!("{:04}-{month:02}-{day:02}", of.unwrap_or(year));
                let day = valid_date(&day).ok()?;
                (day.clone(), day, Grain::Day)
            }
            What::Days(from, to, grain) => (from.clone(), to.clone(), *grain),
        };
        Some(Span { from, to, grain })
    }

    /// The latest one that has begun by `day`.
    fn not_after(&self, day: &str) -> Option<Span> {
        let year: i64 = day[..4].parse().ok()?;
        let span = self.in_year(year);
        match span {
            Some(s) if s.from.as_str() <= day || self.year().is_some() => Some(s),
            _ if matches!(self, What::Days(..)) => span,
            _ => self.in_year(year - 1),
        }
    }

    /// The first one that begins on `day` or later.
    fn not_before(&self, day: &str) -> Option<Span> {
        let year: i64 = day[..4].parse().ok()?;
        let span = self.in_year(year);
        match span {
            Some(s) if s.from.as_str() >= day || self.year().is_some() => Some(s),
            _ if matches!(self, What::Days(..)) => span,
            _ => self.in_year(year + 1),
        }
    }
}

/// The words of a period. Only here "..", "Oct-Nov" and "5-12 November" are ranges.
fn split<'a>(text: &str, today: &'a str) -> Words<'a> {
    let text = text.replace("..", " to ");
    let text = text.replace(" - ", " to ").replace(" – ", " to ");
    let mut words = Words::new(&text, today);
    let mut all = Vec::new();
    for (i, w) in words.all.iter().enumerate() {
        let month_next = words
            .all
            .get(i + 1)
            .is_some_and(|n| month_word(n).is_some());
        match w.split_once('-') {
            Some((a, b))
                if (month_next && day_number(a).zip(day_number(b)).is_some())
                    || month_word(a).zip(month_word(b)).is_some() =>
            {
                all.extend([a, "to", b].map(String::from));
            }
            _ => all.push(w.clone()),
        }
    }
    words.all = all;
    words
}

/// The period that words name, if they are only a period.
pub(super) fn in_words(text: &str, today: &str) -> Option<Period> {
    split(&plain(text), today).period()
}

impl Words<'_> {
    fn month_at(&self, i: usize) -> Option<u32> {
        month_word(self.word(i))
    }

    fn days(&self, from: i64, to: i64, grain: Grain) -> What {
        What::Days(date_of(from), date_of(to), grain)
    }

    /// The calendar month `back` months ago, this one only up to today.
    fn month_ago(&self, back: i64) -> Option<What> {
        let month = month_before(self.today, back);
        let (from, to) = month_days(&month).ok()?;
        let to = to.min(self.today.to_string());
        Some(What::Days(from, to, Grain::Month))
    }

    /// The week, month, quarter or year `back` of them ago; this one only up to today.
    fn unit_ago(&self, unit: &str, back: i64) -> Option<What> {
        let now = date_ordinal(self.today)?;
        // 1970-01-01 was a Thursday.
        let monday = now - (now + 3).rem_euclid(7);
        let month: i64 = self.today[5..7].parse().ok()?;
        match unit.trim_end_matches('s') {
            "day" => Some(self.days(now - back, now - back, Grain::Day)),
            "week" => {
                let first = monday - 7 * back;
                Some(self.days(first, (first + 6).min(now), Grain::Week))
            }
            "month" => self.month_ago(back),
            "quarter" => {
                let last = (month - 1) % 3 + 3 * (back - 1) + 1;
                let from = month_before(self.today, last + 2);
                let (from, _) = month_days(&from).ok()?;
                let (_, to) = month_days(&month_before(self.today, last)).ok()?;
                Some(What::Days(
                    from,
                    to.min(self.today.to_string()),
                    Grain::Quarter,
                ))
            }
            "year" => {
                let year = self.this_year() - back;
                let to = format!("{year}-12-31").min(self.today.to_string());
                Some(What::Days(format!("{year}-01-01"), to, Grain::Year))
            }
            _ => None,
        }
    }

    /// The last `n` days, weeks, months or years, this one included.
    fn last_units(&self, unit: &str, n: i64) -> Option<What> {
        let now = date_ordinal(self.today)?;
        let from = match unit.trim_end_matches('s') {
            "day" => date_of(now - (n - 1)),
            "week" => date_of(now - (7 * n - 1)),
            "month" => month_days(&month_before(self.today, n - 1)).ok()?.0,
            "year" => format!("{}-01-01", self.this_year() - (n - 1)),
            _ => return None,
        };
        Some(What::Days(from, self.today.to_string(), Grain::Many))
    }

    /// "3 Dec", "3rd of December 2025", "Dec 3": the atom at `i`.
    fn date_at(&self, i: usize) -> Option<Atom> {
        let of = usize::from(self.word(i + 1) == "of");
        let (month, day, mut end) = match (day_number(self.word(i)), self.month_at(i + 1 + of)) {
            (Some(day), Some(month)) => (month, day, i + 2 + of),
            _ => {
                let month = self.month_at(i)?;
                let day = day_number(self.word(i + 1))?;
                (month, day, i + 2)
            }
        };
        let year = year_of(self.word(end));
        end += usize::from(year.is_some());
        Some(Atom {
            at: i,
            end,
            what: What::Date(month, day, year),
        })
    }

    fn atom_at(&self, i: usize) -> Option<Atom> {
        let atom = |len: usize, what: Option<What>| {
            what.map(|what| Atom {
                at: i,
                end: i + len,
                what,
            })
        };
        let w = self.word(i);
        let (next, third) = (self.word(i + 1), self.word(i + 2));
        let today = || What::Days(self.today.into(), self.today.into(), Grain::Day);
        if valid_date(w).is_ok_and(|d| d == w) {
            return atom(1, Some(What::Days(w.into(), w.into(), Grain::Day)));
        }
        // "25.12.2026", "25/12/2026".
        if w.matches(['/', '.']).count() == 2 {
            let day = said::span(w, self.today).filter(|s| s.0 == s.1);
            return atom(1, day.map(|(a, b)| What::Days(a, b, Grain::Day)));
        }
        if w == "day" && next == "before" && third == "yesterday" {
            return atom(3, self.unit_ago("day", 2));
        }
        if matches!(w, "yesterday" | "yday") {
            return atom(1, self.unit_ago("day", 1));
        }
        if w == "today" || w == "now" && among(UNTIL, self.back(i, 1)) {
            return atom(1, Some(today()));
        }
        if let Some(date) = self.date_at(i) {
            return Some(date);
        }
        // "2 months ago", "a week ago".
        let n = match w {
            "a" | "an" => Some(1),
            _ => count(w),
        };
        if let (Some(n), "ago") = (n, third) {
            return atom(3, self.unit_ago(next, n));
        }
        if matches!(w, "week" | "month" | "year") && next == "before" && third == "last" {
            return atom(3, self.unit_ago(w, 2));
        }
        if matches!(w, "last" | "past" | "previous") {
            if let Some(n) = count(next).filter(|n| *n >= 1) {
                if among(UNITS, third) {
                    return atom(3, self.last_units(third, n));
                }
            }
        }
        if matches!(w, "this" | "last" | "previous") {
            let back = i64::from(w != "this");
            if matches!(next, "week" | "month" | "quarter" | "year") {
                return atom(2, self.unit_ago(next, back));
            }
            // "last December": the last one that is over.
            if let Some(month) = self.month_at(i + 1) {
                if year_of(third).is_none() && day_number(third).is_none() {
                    let now: u32 = self.today[5..7].parse().ok()?;
                    let before = month > now || back == 1 && month == now;
                    let year = self.this_year() - i64::from(before);
                    return atom(2, Some(What::Month(month, Some(year))));
                }
                return None;
            }
        }
        if let Some((month, year)) = iso_month(w) {
            return atom(1, Some(What::Month(month, Some(year))));
        }
        if let Some(month) = self.month_at(i) {
            let year = year_of(next);
            let len = 1 + usize::from(year.is_some());
            return atom(len, Some(What::Month(month, year)));
        }
        let year = year_of(w)?;
        let to = format!("{year}-12-31");
        atom(
            1,
            Some(What::Days(format!("{year}-01-01"), to, Grain::Year)),
        )
    }

    /// "October last year", "this month last year": a month of another year.
    fn moved(&self, mut atom: Atom) -> Atom {
        let back = match (self.word(atom.end), self.word(atom.end + 1)) {
            ("last", "year") => 1,
            ("this", "year") => 0,
            _ => return atom,
        };
        let year = self.this_year() - back;
        let month = match &atom.what {
            What::Month(month, None) => Some(*month),
            What::Days(from, _, Grain::Month) => from[5..7].parse().ok(),
            _ => None,
        };
        if let Some(month) = month {
            atom.what = What::Month(month, Some(year));
            atom.end += 2;
        }
        atom
    }

    fn atoms(&self) -> Vec<Atom> {
        let mut all: Vec<Atom> = Vec::new();
        let mut i = 0;
        while i < self.all.len() {
            match self.atom_at(i) {
                Some(atom) => {
                    let atom = self.moved(atom);
                    i = atom.end;
                    all.push(atom);
                }
                None => i += 1,
            }
        }
        // "from 5 to 12 November", "November 5 to 12": the month of the other day.
        let joins = |w: &str| w == "and" || among(UNTIL, w);
        let mut extra = Vec::new();
        for atom in &all {
            let What::Date(month, _, year) = atom.what else {
                continue;
            };
            let day = |at: usize, day: u32| Atom {
                at,
                end: at + 1,
                what: What::Date(month, day, year),
            };
            let free = |at: usize| !all.iter().any(|a| (a.at..a.end).contains(&at));
            if let Some(at) = atom.at.checked_sub(2) {
                if let Some(d) = day_number(self.word(at)).filter(|_| free(at)) {
                    if joins(self.word(at + 1)) {
                        extra.push(day(at, d));
                    }
                }
            }
            let at = atom.end + 1;
            if let Some(d) = day_number(self.word(at)).filter(|_| free(at)) {
                if joins(self.word(atom.end)) {
                    extra.push(day(at, d));
                }
            }
        }
        all.extend(extra);
        all.sort_by_key(|a| a.at);
        all
    }

    /// The one period that the words name, if only what is listed stands beside it.
    pub(super) fn period(&self) -> Option<Period> {
        let atoms = self.atoms();
        let mut start = atoms.first()?.at;
        let end = atoms.last()?.end;
        while self.back(start, 1) == "the" {
            start -= 1;
        }
        let since = self.back(start, 1) == "since";
        // The word that belongs to the period: "since May", "from May to June".
        let opener = match self.back(start, 1) {
            "since" => true,
            "from" => atoms.len() == 2 && among(UNTIL, self.word(atoms[0].end)),
            "between" => atoms.len() == 2,
            _ => false,
        };
        start -= usize::from(opener);
        let today = self.today;
        let period = match atoms.as_slice() {
            [one] => {
                let span = one.what.not_after(today)?;
                match since {
                    true => Period::days(span.from, today),
                    false => Period::days(span.from, span.to),
                }
            }
            [a, b] => {
                let mut gap: Vec<&str> = (a.end..b.at).map(|i| self.word(i)).collect();
                while matches!(gap.last(), Some(&"the" | &"in" | &"for")) {
                    gap.pop();
                }
                let asked = |w: &str| (0..a.at).any(|i| self.word(i) == w);
                let range = match gap.as_slice() {
                    ["to"] if asked("compare") => false,
                    [w] if among(UNTIL, w) => true,
                    ["and"] if asked("between") => true,
                    ["and" | "vs" | "versus" | "or" | "than" | "against" | "with"] => false,
                    ["compared", "to" | "with"] => false,
                    _ => return None,
                };
                match range {
                    true => {
                        // A year said for one side is that of the other too.
                        let (from, to) = match (a.what.year(), &a.what, b.what.year()) {
                            (Some(_), _, None) => {
                                let from = a.what.not_after(today)?;
                                let to = b.what.not_before(&from.from)?;
                                (from, to)
                            }
                            (None, What::Days(..), None) => {
                                let from = a.what.not_after(today)?;
                                (from, b.what.not_after(today)?)
                            }
                            _ => {
                                let to = b.what.not_after(today)?;
                                (a.what.not_after(&to.from)?, to)
                            }
                        };
                        Period::days(from.from, to.to)
                    }
                    false if since => return None,
                    false => {
                        let y = b.what.not_after(today)?;
                        let x = match (a.what.year(), b.what.year()) {
                            (None, Some(_)) => a.what.not_after(&y.from)?,
                            _ => a.what.not_after(today)?,
                        };
                        let (x, y) = if x.from <= y.from { (x, y) } else { (y, x) };
                        let months = [x.from[..7].to_string(), y.from[..7].to_string()];
                        match (x.grain, y.grain) {
                            (Grain::Month, Grain::Month) => {
                                let mut both = Period::days(x.from, x.to.max(y.to));
                                both.two = (months[0] != months[1]).then_some(months);
                                both
                            }
                            (Grain::Year, Grain::Year) => {
                                Period::days(x.from, y.to.min(today.to_string()))
                            }
                            _ => return None,
                        }
                    }
                }
            }
            _ => return None,
        };
        let alone = self.opens(start) && self.closes(end);
        // "last 1000 years" is no period: days are only of the years that zanto knows.
        let known = year_of(period.from.get(..4)?).is_some();
        (alone && known && period.from <= period.to).then_some(period)
    }
}

/// The ends by which the model says "and it goes on".
const OPEN_ENDS: &str = "onwards,onward,to the present,until present,up to now,upto now,\
    until now,till now,up to date,until date,till date,to present,to now,to date";

/// The model's `period`: "August onwards" and "August to present" are "since August".
pub(super) fn period_of_model(text: &str, today: &str) -> Option<Period> {
    let text = plain(text).replace("..", " to ");
    let text = text.replace(" - ", " to ").replace(" – ", " to ");
    let rest = OPEN_ENDS
        .split(',')
        .find_map(|end| text.strip_suffix(end)?.strip_suffix(' '));
    let text = match rest {
        Some(rest) => {
            let rest = rest.strip_prefix("from ").unwrap_or(rest);
            format!("since {}", rest.strip_prefix("since ").unwrap_or(rest))
        }
        None => text,
    };
    in_words(&text, today)
}
