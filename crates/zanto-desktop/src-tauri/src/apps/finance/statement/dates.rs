//! Dates, the period of the statement, and the year that is not printed.

use super::*;

pub(super) fn is_date(s: &str) -> bool {
    date_with_year(s, true)
        .or_else(|| date_with_year(s, false))
        .is_some()
}

/// A date, or one without a year read as if in 2024 (a leap year, so 29 Feb exists).
pub(super) fn date_with_year(s: &str, day_first: bool) -> Option<(String, bool)> {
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
    let has_two_parts = s.chars().filter(|c| c.is_ascii_digit()).count() <= 4;
    parse_date(&format!("{s} 2024"), day_first)
        .filter(|_| has_two_parts)
        .map(|date| (date, false))
}

/// Every full date in a line of text, as printed.
pub(super) fn dates_in(text: &str) -> Vec<String> {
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
                _ => vec![w.to_string()],
            }
        })
        .collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let taken = (1..=3.min(words.len() - i)).rev().find(|n| {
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
    const LABELS: [&str; 10] = [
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
    day_first: bool,
    period: Option<&(String, String)>,
    statement_date: Option<&str>,
    year: Option<i64>,
) -> Option<Reading> {
    let read: Vec<(String, bool)> = raws
        .iter()
        .map(|r| date_with_year(&r.date, day_first))
        .collect::<Option<_>>()?;
    let booked = |dates: &[String], fits: &dyn Fn(&String) -> bool| {
        dates.iter().zip(raws).all(|(d, r)| r.not_booked || fits(d))
    };
    let printed = period;
    let period = printed
        .and_then(|(a, b)| Some((parse_date(a, day_first)?, parse_date(b, day_first)?)))
        .filter(|(a, b)| a <= b);
    let end = period
        .as_ref()
        .map(|p| p.1.clone())
        .or_else(|| parse_date(statement_date?, day_first));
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

/// The same day a month earlier. Only for comparing: it may not be a real date.
pub(super) fn month_before(date: &str) -> String {
    match (date[..4].parse::<i64>(), date[5..7].parse::<i64>()) {
        (Ok(y), Ok(1)) => format!("{:04}-12{}", y - 1, &date[7..]),
        (Ok(y), Ok(m)) => format!("{y:04}-{:02}{}", m - 1, &date[7..]),
        _ => date.to_string(),
    }
}

/// Gives each payment its date. True: the day comes before the month.
pub(super) fn settle_dates(
    r: &Reader,
    raws: &mut [Raw],
    around: &Surroundings,
    out: &mut Statement,
) -> Result<bool, Problem> {
    let (table, choices, grid) = (r.table, r.choices, &r.grid);
    let where_is = |line: &Line| r.where_is(line);
    let years = &around.years;
    // Day or month first, and the year if none is printed.
    let read_dates = |day_first: bool, year: Option<i64>| -> Option<Reading> {
        read_dates(
            raws,
            day_first,
            around.period.as_ref(),
            around.date.as_deref(),
            year,
        )
    };
    // An answer counts only for a year that the file doesn't print itself.
    let year = choices.year.filter(|y| {
        years
            .iter()
            .max()
            .is_none_or(|newest| newest.abs_diff(*y) <= 1)
    });
    let reading_of = |day_first: bool| {
        read_dates(day_first, None)
            .filter(|r| !r.needs_year)
            .or_else(|| read_dates(day_first, year))
    };
    let readings: Vec<(bool, Reading)> = [true, false]
        .into_iter()
        .filter_map(|d| Some((d, reading_of(d)?)))
        .collect();
    let mut fitting: Vec<&(bool, Reading)> = readings.iter().filter(|(_, r)| r.in_period).collect();
    if fitting.is_empty() {
        fitting = readings.iter().collect();
    }
    let reading = match fitting.as_slice() {
        [] => {
            return problem(
                "mixed_dates",
                "The dates in this file mix two styles: day first and month first.",
            )
        }
        [(_, a), (_, b)] if a.dates != b.dates => choices
            .day_first
            .and_then(|d| {
                fitting
                    .iter()
                    .find(|(day_first, _)| *day_first == d)
                    .copied()
            })
            .unwrap_or_else(|| {
                out.asks.push("dayFirst");
                fitting[0]
            }),
        _ => fitting[0],
    };
    if reading.1.needs_year {
        let without =
            |r: &&Raw| !r.not_booked && date_with_year(&r.date, reading.0).is_some_and(|d| !d.1);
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
    if !matches!(readings.as_slice(), [(_, a), (_, b)] if a.dates == b.dates) {
        out.used.day_first = Some(reading.0);
    }
    out.period = reading.1.period.clone();
    for (raw, date) in raws.iter_mut().zip(&reading.1.dates) {
        raw.row.date = date.clone();
    }

    Ok(reading.0)
}
