//! Dates, the period of the statement, and the year that is not printed.

use super::*;

pub(super) fn is_date(s: &str) -> bool {
    date_with_year(s, true)
        .or_else(|| date_with_year(s, false))
        .is_some()
}

/// What stands first in a date of three numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum First {
    Day,
    Month,
    Year,
}

impl First {
    fn name(self) -> &'static str {
        match self {
            First::Day => "day",
            First::Month => "month",
            First::Year => "year",
        }
    }

    pub(super) fn parse(self, s: &str) -> Option<String> {
        let full = (self == First::Year).then(|| year_first(s)).flatten();
        parse_date(full.as_deref().unwrap_or(s), self != First::Month)
    }
}

/// "26-03-02" as "2026-03-02". `None`: its year can't stand first.
fn year_first(s: &str) -> Option<String> {
    let s = s.trim();
    let is_place = |(i, b): (usize, u8)| match i {
        2 | 5 => b"-/.".contains(&b) && b == s.as_bytes()[2],
        8 => !b.is_ascii_digit(),
        _ => b.is_ascii_digit(),
    };
    (s.len() >= 8 && s.bytes().take(9).enumerate().all(is_place)).then(|| format!("20{s}"))
}

/// A date, or one without a year read as if in 2024 (a leap year, so 29 Feb exists).
pub(super) fn date_with_year(s: &str, day_first: bool) -> Option<(String, bool)> {
    // Only for speed: most texts are none.
    if !s.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    // "Mon 14 Dec 2026"
    let is_weekday = |word: &str| {
        let word = word.to_lowercase();
        ["mon", "tue", "wed", "thu", "fri", "sat", "sun"].contains(&word.get(..3).unwrap_or(""))
            && (word.len() <= 5 || word.ends_with("day"))
    };
    let s = s
        .split_once([' ', ','])
        .filter(|(word, _)| is_weekday(word))
        .map_or(s, |(_, rest)| rest.trim());
    if let Some(date) = parse_date(s, day_first) {
        return Some((date, true));
    }
    // 20261231
    if s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit()) {
        let date = format!("{}-{}-{}", &s[..4], &s[4..6], &s[6..]);
        return parse_date(&date, true).map(|date| (date, true));
    }
    if s.chars().filter(|c| c.is_ascii_digit()).count() > 4 {
        return None;
    }
    parse_date(&format!("{s} 2024"), day_first).map(|date| (date, false))
}

/// Every full date in a line of text, as printed.
pub(super) fn dates_in(text: &str) -> Vec<String> {
    // A number or a month. Only for speed: most words are neither.
    let begins_date = |w: &str| {
        let w = w.trim_start_matches(|c: char| !c.is_alphanumeric());
        w.starts_with(|c: char| c.is_ascii_digit()) || month_named(&w.to_lowercase()).is_some()
    };
    let text = text.replace(['–', '—', ':', '(', ')', ';'], " ");
    let words: Vec<String> = text
        .split_whitespace()
        .flat_map(|w| {
            // "01/12/2026-31/12/2026"
            let halves: Vec<&str> = w.split('-').collect();
            match halves.as_slice() {
                [a, b] if a.contains(['/', '.']) && b.contains(['/', '.']) => {
                    vec![a.to_string(), b.to_string()]
                }
                // "Dec 12 2025-Jan 11 2026"
                [a, b]
                    if a.len() == 4
                        && a.parse::<u32>().is_ok()
                        && month_named(&b.to_lowercase()).is_some() =>
                {
                    vec![a.to_string(), b.to_string()]
                }
                _ => vec![w.to_string()],
            }
        })
        .collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let most = if begins_date(&words[i]) { 3 } else { 0 };
        let taken = (1..=most.min(words.len() - i)).rev().find(|n| {
            let s = words[i..i + n].join(" ");
            parse_date(&s, true)
                .or_else(|| parse_date(&s, false))
                .is_some()
        });
        if let Some(n) = taken {
            let date = words[i..i + n].join(" ");
            out.push(
                date.trim_matches(|c: char| !c.is_alphanumeric())
                    .to_string(),
            );
        }
        i += taken.unwrap_or(1);
    }
    out
}

/// Two dates with nothing but "to" between them: the period of a statement. "Earn 5% from 1
/// December to 31 December" is none.
pub(super) fn period_in(text: &str) -> Option<(String, String)> {
    // "December 9, 2025 - January 8, 2026 Account number: 0000009999 ORSON BLYTHE"
    let label = text.to_lowercase().find(" account n");
    let before = label.and_then(|at| text.get(..at));
    let text = before.filter(|b| dates_in(b).len() == 2).unwrap_or(text);
    let mut dates = dates_in(text);
    let mut with_year = None;
    if let [to] = dates.as_slice() {
        // "22 Aug - 21 Sep 2026": the year stands only once.
        let (printed, full) = day_before(text, to)?;
        with_year = Some(full);
        dates.insert(0, printed);
    }
    let [from, to] = dates.as_slice() else {
        return None;
    };
    let around = text.replacen(from.as_str(), " ", 1).to_lowercase();
    let around = around.replacen(&to.to_lowercase(), " ", 1);
    let mut words = around
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty());
    // "Earn 5% back on transactions from 1 April to 30 June"
    let names_period = words.clone().any(|w| PERIOD_WORDS.has(w)) && !text.contains('%');
    if !(names_period || words.all(|w| SMALL_WORDS.has(w))) {
        return None;
    }
    let plain = |s: &str| s.replace([',', ' '], "").to_lowercase();
    let (text, from_plain, to_plain) = (plain(text), plain(from), plain(to));
    let (_, rest) = text.split_once(&from_plain)?;
    let (between, _) = rest.split_once(&to_plain)?;
    [
        "to", "-", "–", "—", "through", "thru", "a", "al", "au", "bis", "até", "hasta", "until",
        "till", "and", "to:", "todate", "todate:",
    ]
    .contains(&between)
    .then(|| (with_year.unwrap_or(from.clone()), to.clone()))
}

/// The words of a line are those of a period: "Statement period: 1 Dec 2026 to 31 Dec 2026".
pub(super) fn is_only_period(text: &str) -> bool {
    let is_month = |w: &str| is_date(&format!("1 {w} 2024"));
    text.to_lowercase()
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| !w.is_empty() && !is_month(w))
        .all(|w| PERIOD_WORDS.has(w) || SMALL_WORDS.has(w))
}

/// The day without a year that stands before `to`: as printed, and with the year it must have.
pub(super) fn day_before(text: &str, to: &str) -> Option<(String, String)> {
    let before = &text[..text.find(to)?];
    let words: Vec<&str> = before
        .split(|c: char| c.is_whitespace() || ['–', '—', ':', '('].contains(&c))
        .filter(|w| !w.is_empty())
        .collect();
    let links = ["-", "to", "through", "thru", "until", "till"];
    let linked = |w: &&str| links.contains(&w.to_lowercase().as_str());
    let words = &words[..words.len() - usize::from(words.last().is_some_and(linked))];
    let end = parse_date(to, true).or_else(|| parse_date(to, false))?;
    let year: i64 = end[..4].parse().ok()?;
    let dated = |day: &str, year: i64| {
        let date = format!("{day} {year}");
        parse_date(&date, true).map(|read| (date, read))
    };
    let day = words[words.len().saturating_sub(2)..].join(" ");
    // "1 - 28 Feb 2025"
    if let ([.., own], Some((_, month))) = (words, to.split_once(' ')) {
        if own.len() <= 2
            && own.bytes().all(|b| b.is_ascii_digit())
            && to.starts_with(|c: char| c.is_ascii_digit())
        {
            let month = month.rsplit_once(' ').map_or(month, |m| m.0);
            let (date, _) = dated(&format!("{own} {month}"), year)?;
            return Some((own.to_string(), date));
        }
    }
    let (this_year, read) = dated(&day, year)?;
    let full = if read <= end {
        this_year
    } else {
        dated(&day, year - 1)?.0
    };
    Some((day, full))
}

/// The date of the statement itself, after or below its label. Not one from a sentence.
pub(super) fn closing_date(lines: &[Line], i: usize, text: &str) -> Option<String> {
    const LABELS: [&str; 11] = [
        "statement balance as of",
        "statement date",
        "date of statement",
        "statement closing date",
        "closing date",
        "statement period ending",
        "period ending",
        "statement ending",
        "statement as of",
        "statement as at",
        "statement",
    ];
    // "Date 17/08/26" beside the name of the customer.
    let own = |c: &Cell| {
        let rest = c
            .text
            .trim()
            .strip_prefix("Date")?
            .trim_start_matches([' ', ':']);
        is_date(rest).then(|| rest.to_string())
    };
    if let Some(date) = lines[i].cells.iter().find_map(own) {
        return Some(date);
    }
    let lower = text.to_lowercase();
    let label = LABELS.iter().find(|l| lower.contains(*l))?;
    let after = |text: &str| {
        let text = text.trim_start_matches([' ', ':', '-', '–', '.']);
        let date = dates_in(text).into_iter().next()?;
        text.starts_with(date.split(' ').next()?).then_some(date)
    };
    let rest = lower.split_once(label)?.1;
    if let Some(date) = after(rest) {
        return Some(date);
    }
    let cell = lines[i]
        .cells
        .iter()
        .find(|c| c.text.trim().to_lowercase() == **label)?;
    let below = lines.get(i + 1).filter(|l| l.page == lines[i].page)?;
    let below = below
        .cells
        .iter()
        .find(|c| c.x0 <= cell.x1 && c.x1 >= cell.x0)?;
    after(&below.text)
}

/// The end of the period, or else the day of the statement, as printed.
pub(super) fn last_day(lines: &[Line]) -> Option<String> {
    let periods = lines.iter().map(full_text).filter(|t| is_only_period(t));
    let period = periods.filter_map(|t| period_in(&t)).next();
    let mut cells = lines.iter().flat_map(|l| &l.cells);
    let period = period.or_else(|| cells.find_map(|c| period_in(&c.text)));
    let own = || (0..lines.len()).find_map(|i| closing_date(lines, i, &full_text(&lines[i])));
    period.map(|p| p.1).or_else(own)
}

pub(super) fn dates_begin(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().take(3).collect();
    (1..=words.len()).any(|n| is_date(&words[..n].join(" ")))
}

pub(super) struct Reading {
    pub(super) dates: Vec<String>,
    pub(super) period: Option<(String, String)>,
    /// All dates are inside the printed period (or none is printed).
    pub(super) in_period: bool,
    pub(super) needs_year: bool,
}

/// Read all dates one way, or `None` if one of them doesn't fit.
pub(super) fn read_dates(
    raws: &[Raw],
    first: First,
    period: Option<&(String, String)>,
    statement_date: Option<&str>,
    year: Option<i64>,
) -> Option<Reading> {
    let read: Vec<(String, bool)> = raws
        .iter()
        .map(|r| match first {
            First::Year => Some((parse_date(&year_first(&r.date)?, true)?, true)),
            _ => date_with_year(&r.date, first == First::Day),
        })
        .collect::<Option<_>>()?;
    let booked = |dates: &[String], fits: &dyn Fn(&String) -> bool| {
        dates.iter().zip(raws).all(|(d, r)| r.not_booked || fits(d))
    };
    let printed = period;
    let period = printed
        .and_then(|(a, b)| Some((a, first.parse(a)?, first.parse(b)?)))
        // "26-01-01 to 26-01-31" is a month, and not 30 years.
        .filter(|(text, a, b)| {
            let is_short = || span(&[a.clone(), b.clone()]) <= 366;
            a <= b && (year_first(text).is_none() || is_short())
        })
        .map(|(_, a, b)| (a, b));
    let end = period
        .as_ref()
        .map(|p| p.1.clone())
        .or_else(|| first.parse(statement_date?));
    let has_year = read.iter().all(|(_, full)| *full);
    // shortcut: a statement without years covers less than a year.
    let with_years = |newest: &str, year: i64| -> Option<Vec<String>> {
        read.iter()
            .map(|(date, full)| match full {
                true => Some(date.clone()),
                false => parse_date(
                    &format!(
                        "{:04}{}",
                        if date[5..] > *newest { year - 1 } else { year },
                        &date[4..]
                    ),
                    true,
                ),
            })
            .collect()
    };
    let dates = match (&end, year) {
        (Some(end), None) => with_years(&end[5..], end[..4].parse().ok()?)?,
        (_, Some(year)) if !has_year => {
            // The newest row is the first or the last: whichever gives the shorter statement.
            let days = |d: &String| {
                d[..4].parse::<i64>().unwrap_or(0) * 372
                    + d[5..7].parse::<i64>().unwrap_or(0) * 31
                    + d[8..].parse::<i64>().unwrap_or(0)
            };
            [read.last()?, read.first()?]
                .into_iter()
                .filter_map(|(date, _)| with_years(&date[5..], year))
                .min_by_key(|dates| {
                    dates.iter().map(days).max().unwrap_or(0)
                        - dates.iter().map(days).min().unwrap_or(0)
                })?
        }
        _ => read.iter().map(|(date, _)| date.clone()).collect(),
    };
    // Card purchases can be a few weeks older than the statement.
    let in_period = match &period {
        Some((a, b)) => booked(&dates, &|d| d <= b && month_before(a) <= *d),
        None => printed.is_none(),
    };
    // A statement covers three months at most, and a card's purchases can be older.
    let end = end.map(|end| (1..=4).fold(end, |day, _| month_before(&day)));
    let year_fits = match &end {
        Some(oldest) => in_period && (period.is_some() || booked(&dates, &|d| d >= oldest)),
        None => false,
    };
    Some(Reading {
        dates,
        period: period.filter(|_| in_period),
        in_period,
        needs_year: !has_year && !year_fits && year.is_none(),
    })
}

/// No statement has payments of the days after it, and a card's are a month older at most.
fn doubt_period(r: &Reader, raws: &[Raw], around: &Surroundings, out: &mut Statement) {
    let (from, to) = around.period.as_ref().map(|p| (&p.0, &p.1)).unzip();
    // "01/08/2026" can be two days: the earlier start and the later end.
    let read = |d: &String| [First::Day, First::Month].map(|first| first.parse(d));
    let from = from.and_then(|d| read(d).into_iter().flatten().min());
    let from = from.map(|d| month_before(&d));
    let to = to.or(around.date.as_ref());
    let to = to.and_then(|d| read(d).into_iter().flatten().max());
    let is_outside = |raw: &&Raw| {
        let day = &raw.row.date;
        !raw.not_booked
            && (from.as_ref().is_some_and(|from| day < from)
                || to.as_ref().is_some_and(|to| day > to))
    };
    let outside: Vec<&Raw> = raws.iter().filter(is_outside).collect();
    if !outside.is_empty() {
        out.is_doubtful = true;
        out.notes.push(format!(
            "{} outside the time of this statement: {}.",
            count(outside.len(), "payment"),
            some_of(
                outside
                    .iter()
                    .map(|raw| { format!("{} {}", raw.row.date, text_of(r.grid.lines[raw.at].0)) })
            )
        ));
    }
}

/// Days from the first to the last one.
fn span(dates: &[String]) -> i64 {
    let days = || dates.iter().filter_map(|d| date_ordinal(d));
    days().max().unwrap_or(0) - days().min().unwrap_or(0)
}

/// The same day a month earlier. Only for comparing: it may not be a real date.
pub(super) fn month_before(date: &str) -> String {
    match (date[..4].parse::<i64>(), date[5..7].parse::<i64>()) {
        (Ok(y), Ok(1)) => format!("{:04}-12{}", y - 1, &date[7..]),
        (Ok(y), Ok(m)) => format!("{y:04}-{:02}{}", m - 1, &date[7..]),
        _ => date.to_string(),
    }
}

/// Gives each payment its date, and says what stands first in it.
pub(super) fn settle_dates(
    r: &Reader,
    raws: &mut [Raw],
    around: &Surroundings,
    out: &mut Statement,
) -> Result<First, Problem> {
    let (table, choices, grid) = (r.table, r.choices, &r.grid);
    let where_is = |line: &Line| r.where_is(line);
    let years = &around.years;
    // An answer counts only for a year that the file doesn't print itself.
    let year = choices.year.filter(|y| {
        years
            .iter()
            .max()
            .is_none_or(|newest| newest.abs_diff(*y) <= 1)
    });
    // What stands first, and the year if none is printed.
    let reading_of = |first: First| {
        let read = |year| {
            let (period, date) = (around.period.as_ref(), around.date.as_deref());
            read_dates(raws, first, period, date, year)
        };
        read(None).filter(|r| !r.needs_year).or_else(|| read(year))
    };
    let readings: Vec<(First, Reading)> = [First::Day, First::Month, First::Year]
        .into_iter()
        .filter_map(|first| Some((first, reading_of(first)?)))
        .collect();
    let mut fitting: Vec<&(First, Reading)> =
        readings.iter().filter(|(_, r)| r.in_period).collect();
    if fitting.is_empty() {
        fitting = readings.iter().collect();
    }
    if fitting.iter().any(|(_, r)| !r.needs_year) {
        fitting.retain(|(_, r)| !r.needs_year);
    }
    // "26-03-02": only a year in four digits, or a period, shows that the year stands first.
    if let Some(at) = fitting.iter().position(|(first, _)| *first == First::Year) {
        let is_near = |(_, reading): &&(First, Reading)| {
            let year = |d: &String| d[..4].parse::<i64>().unwrap_or(0);
            let mut days = reading.dates.iter().map(year);
            days.all(|day| years.iter().any(|y| y.abs_diff(day) <= 1))
        };
        // "13/12/26" and "14/12/26" are a day apart, and no year. A printed "2013" can be about
        // anything.
        let own = span(&fitting[at].1.dates);
        let is_shorter = |f: &&(First, Reading)| f.0 != First::Year && span(&f.1.dates) < own;
        let is_near = |f: &&(First, Reading)| is_near(f) || is_shorter(f);
        if fitting.iter().any(|f| is_near(f) && !is_shorter(f)) {
            fitting.retain(is_near);
        } else if fitting.iter().any(is_shorter) {
            fitting.remove(at);
        }
    }
    let mut different = fitting.iter().filter(|f| f.1.dates != fitting[0].1.dates);
    let reading = match (fitting.first(), different.next()) {
        (None, _) => {
            return problem(
                "mixed_dates",
                "The dates in this file mix two styles: day first and month first.",
            )
        }
        (Some(only), None) => *only,
        (Some(first), _) => {
            let answer = match (choices.year_first, choices.day_first) {
                (Some(true), _) => Some(First::Year),
                (_, Some(true)) => Some(First::Day),
                (_, Some(false)) => Some(First::Month),
                _ => None,
            };
            let found = fitting.iter().find(|(first, _)| Some(*first) == answer);
            found.copied().unwrap_or_else(|| {
                out.asks.push("dayFirst");
                out.date_orders = fitting.iter().map(|(first, _)| first.name()).collect();
                *first
            })
        }
    };
    if reading.1.needs_year {
        let without = |r: &&Raw| {
            !r.not_booked
                && date_with_year(&r.date, reading.0 != First::Month).is_some_and(|d| !d.1)
        };
        if raws.iter().any(|r| !r.not_booked && !without(&r)) {
            let line = raws.iter().find(without).map_or(0, |r| r.at);
            let line = where_is(grid.lines[line].0);
            return r.refuse(&[format!("{line}: the date has no year")]);
        }
        out.asks.push("year");
    }
    if !table.is_pdf {
        // Excel turns some dates of a text into real ones, with day and month the wrong way round.
        let is_real = |r: &&Raw| r.date.len() == 10 && r.date.as_bytes()[4] == b'-';
        let is_text = |r: &&Raw| r.date.contains('/') || r.date.contains('.');
        if let Some(text) = raws
            .iter()
            .find(is_text)
            .filter(|_| raws.iter().any(|r| is_real(&r)))
        {
            if raws
                .iter()
                .filter(is_real)
                .all(|r| r.date[8..].parse::<u32>().is_ok_and(|d| d <= 12))
            {
                return problem(
                    "mixed_dates",
                    format!(
                        "Some dates are real dates and others are text, like in {}, so day and month can be the wrong way round. Take the CSV or PDF of this statement from your bank instead.",
                        where_is(grid.lines[text.at].0)
                    ),
                );
            }
        }
    }
    let is_open = |(_, r): &(First, Reading)| r.dates != reading.1.dates;
    if readings.len() == 1 || readings.iter().any(is_open) {
        out.used.day_first = (reading.0 != First::Year).then_some(reading.0 == First::Day);
        out.used.year_first = (reading.0 == First::Year).then_some(true);
    }
    out.period = reading.1.period.clone();
    for (raw, date) in raws.iter_mut().zip(&reading.1.dates) {
        raw.row.date = date.clone();
    }
    doubt_period(r, raws, around, out);

    Ok(reading.0)
}
