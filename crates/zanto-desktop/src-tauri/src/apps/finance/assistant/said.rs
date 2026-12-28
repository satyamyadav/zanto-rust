//! Whether the user gave a value, and which day their words mean. A value of the model counts
//! only if it is in what the user typed, in a form they sent, or on the page they are on.
//! English words only for days and directions: in other languages the form asks.

use super::*;
use serde_json::Number;

/// The user's words, and today.
pub(crate) struct Said {
    today: String,
    /// The current question, and the day it was asked.
    now: (String, String),
    /// The current question, the earlier ones and the answers in forms, each with its day.
    said: Vec<(String, String)>,
    /// The page they are on. It gives names; an amount, a day or a direction has to be said.
    page: Vec<String>,
}

/// The day for a field, and whether the user has to be asked.
#[derive(Debug, PartialEq)]
pub(crate) struct Day {
    pub(crate) value: Option<String>,
    pub(crate) doubt: bool,
}

pub(crate) const OUT: &[&str] = &[
    "spent", "spend", "spending", "paid", "pay", "paying", "expense", "expenses", "bought", "cost",
    "costs",
];
pub(crate) const IN: &[&str] = &[
    "received", "receive", "income", "earned", "earning", "got paid", "refund", "refunded",
];
const OWED: &[&str] = &[
    "owe",
    "owed",
    "owing",
    "debt",
    "overdrawn",
    "minus",
    "negative",
];

/// All the text on the page, not its numbers: ids aren't amounts.
fn leaves(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|v| leaves(v, out)),
        Value::Object(o) => o.values().for_each(|v| leaves(v, out)),
        _ => {}
    }
}

fn plain(text: &str) -> String {
    let text = text.to_lowercase();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `part` in `text`, not inside a longer word. Both as `plain` gives them.
fn has_words(text: &str, part: &str) -> bool {
    !part.is_empty()
        && text.match_indices(part).any(|(at, _)| {
            let before = text[..at].chars().next_back();
            let after = text[at + part.len()..].chars().next();
            !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
        })
}

impl Said {
    pub(crate) fn of(turn: &Turn) -> Said {
        let (typed, answered) = turn.words();
        let mut page = Vec::new();
        turn.has_seen(|tool, text| {
            if tool == "looking_at" {
                leaves(&serde_json::from_str(text).unwrap_or_default(), &mut page);
            }
            false
        });
        let mut said = Said::new(today(), String::new(), answered);
        let mut typed = typed.iter().map(|(text, day)| (plain(text), day.clone()));
        said.said.extend(typed.clone());
        said.now = typed.next_back().unwrap_or_default();
        said.page = page.iter().map(|t| plain(t)).collect();
        said
    }

    pub(crate) fn new(today: String, now: String, all: Vec<String>) -> Said {
        Said {
            now: (plain(&now), today.clone()),
            said: all.iter().map(|t| (plain(t), today.clone())).collect(),
            page: Vec::new(),
            today,
        }
    }

    fn texts(&self) -> impl Iterator<Item = &String> {
        self.said.iter().map(|t| &t.0)
    }

    pub(crate) fn text(&self, value: &str) -> bool {
        let value = plain(value);
        self.texts().chain(&self.page).any(|t| has_words(t, &value))
    }

    pub(crate) fn any(&self, words: &[&str]) -> bool {
        self.texts().any(|t| words.iter().any(|w| has_words(t, w)))
    }

    /// The user used a word for money in (`true`) or out. If the current question has one,
    /// the earlier ones don't count.
    pub(crate) fn direction(&self, incoming: bool) -> bool {
        let used = |t: &str, incoming: bool| {
            // "I was paid" is money in, not out.
            let mut t = t.replace("income tax", "tax");
            for paid in [
                "got paid",
                "i was paid",
                "i've been paid",
                "i have been paid",
                "paid me",
            ] {
                t = t.replace(paid, "received");
            }
            let words = if incoming { IN } else { OUT };
            words.iter().any(|w| has_words(&t, w))
        };
        let now = &self.now.0;
        match used(now, true) || used(now, false) {
            true => used(now, incoming),
            false => self.texts().any(|t| used(t, incoming)),
        }
    }

    /// The user said "to" this account where the model says "from", or the other way round.
    pub(crate) fn turned_round(&self, account: &str, from: bool) -> bool {
        let account = plain(account);
        let after = |t: &str, words: &[&str]| {
            words.iter().any(|w| {
                ["", "my ", "the "]
                    .iter()
                    .any(|the| has_words(t, &format!("{w} {the}{account}")))
            })
        };
        let (own, other): (&[&str], &[&str]) = match from {
            true => (&["from", "out of"], &["to", "into"]),
            false => (&["to", "into"], &["from", "out of"]),
        };
        let now = &self.now.0;
        let texts: Vec<&String> = match has_words(now, &account) {
            true => vec![now],
            false => self.texts().collect(),
        };
        texts.iter().any(|t| after(t, other)) && !texts.iter().any(|t| after(t, own))
    }

    /// The same number is in the user's words: 1,000 is 1000. Below 0 also needs "-" or a
    /// word such as "owe".
    pub(crate) fn amount(&self, value: &Number, currency: &str) -> bool {
        self.number(value, currency, false)
    }

    /// As `amount`, and a number that the user wrote as below 0 doesn't pass as one above.
    pub(crate) fn balance(&self, value: &Number, currency: &str) -> bool {
        self.number(value, currency, true)
    }

    fn number(&self, value: &Number, currency: &str, signed: bool) -> bool {
        let dec = decimals(currency);
        let Ok(wanted) = amount_from_json(&Value::Number(value.clone()), dec) else {
            return false;
        };
        self.texts().any(|t| {
            let owed = OWED.iter().any(|w| has_words(t, w));
            numbers(t).into_iter().any(|(minus, n)| {
                let minor = amount_from_json(&Value::String(n), dec);
                let below = minus || owed;
                let sign = match wanted {
                    0 => true,
                    1.. => !signed || !below,
                    _ => below,
                };
                minor.is_ok_and(|m| m == wanted.abs()) && sign
            })
        })
    }

    pub(crate) fn currency(&self, code: &str) -> bool {
        let names: &[&str] = match code {
            "USD" => &["dollar", "dollars"],
            "EUR" => &["euro", "euros"],
            "GBP" => &["pound", "pounds"],
            "INR" => &["rupee", "rupees", "rs"],
            _ => &[],
        };
        let sign = match code {
            "USD" => Some('$'),
            "EUR" => Some('€'),
            "GBP" => Some('£'),
            "INR" => Some('₹'),
            _ => None,
        };
        self.text(code)
            || self.any(names)
            || sign.is_some_and(|s| self.texts().any(|t| t.contains(s)))
    }

    /// The day of the current question. `given`: what the model says, taken only if the user
    /// wrote that day. `ahead`: a day without a year is the next one, else the last one.
    /// With no day said, today.
    pub(crate) fn day(&self, given: Option<&str>, ahead: bool) -> Day {
        let now = days_in(&self.now.0, &self.now.1, ahead);
        let given = given.map(str::trim).filter(|g| !g.is_empty());
        // The model may hand on the user's words, such as "yesterday".
        let given = given.map(|g| match days_in(g, &self.today, ahead) {
            Days { days, vague: false } if days.len() == 1 => days[0].clone(),
            _ => g.to_string(),
        });
        let same = |found: &Days| given.clone().filter(|g| found.days.contains(g));
        let sure = |value: String| Day {
            value: Some(value),
            doubt: false,
        };
        match now.days.as_slice() {
            [one] if !now.vague => return sure(one.clone()),
            [] if !now.vague => {}
            _ => {
                return match same(&now) {
                    Some(day) => sure(day),
                    None => Day {
                        value: None,
                        doubt: true,
                    },
                }
            }
        }
        let Some(given) = &given else {
            return sure(self.today.clone());
        };
        let mut earlier = self.said.iter().map(|(t, day)| days_in(t, day, ahead));
        if earlier.any(|found| same(&found).is_some()) {
            return sure(given.clone());
        }
        Day {
            value: Some(self.today.clone()),
            doubt: *given != self.today,
        }
    }

    /// The day for a field that has no day of its own to start with: only one that the user
    /// said. If the model means another day than the one they said, the form asks: theirs can
    /// be about something else, such as which payment it is.
    pub(crate) fn said_day(&self, given: &str, ahead: bool) -> Day {
        let any = |(t, day): &(String, String)| !days_in(t, day, ahead).days.is_empty();
        let day = self.day(Some(given), ahead);
        if day.doubt || !self.said.iter().any(any) {
            return Day {
                value: None,
                doubt: true,
            };
        }
        let words = days_in(given, &self.today, ahead).days;
        let same = day.value.iter().any(|d| words.contains(d));
        Day {
            doubt: !same,
            ..day
        }
    }
}

/// What can stand right at a number: "40usd", "Rs50".
const UNITS: &[&str] = &[
    "usd", "eur", "gbp", "inr", "chf", "jpy", "cad", "aud", "rs", "dollar", "dollars", "euro",
    "euros", "pound", "pounds", "rupee", "rupees", "bucks",
];

const TIMES: &[&str] = &[
    "k", "m", "mn", "b", "bn", "l", "cr", "lakh", "lakhs", "lac", "lacs", "crore", "crores",
    "grand", "hundred", "thousand", "million", "billion", "dozen",
];

const PERIODS: &[&str] = &[
    "day", "days", "week", "weeks", "month", "months", "year", "years",
];

/// The numbers of a text, each with whether "-" stands before it. Left out are parts of dates,
/// times, account numbers, names and paths, and numbers with "k", "lakh" and the like.
fn numbers(text: &str) -> Vec<(bool, String)> {
    let mut out = Vec::new();
    let words: Vec<&str> = text.split_whitespace().collect();
    // The word `by` places on, without the signs around it.
    let word = |i: usize, by: isize| {
        let w = i.checked_add_signed(by).and_then(|i| words.get(i));
        w.map_or("", |w| w.trim_matches(|c: char| !c.is_alphanumeric()))
    };
    let month = |w: &str| month_word(w).is_some();
    let short = |w: &str| (1..=3).contains(&w.len()) && w.bytes().all(|b| b.is_ascii_digit());
    for (i, whole) in words.iter().enumerate() {
        let chars: Vec<char> = whole.chars().collect();
        let digit = |at: usize| chars.get(at).is_some_and(char::is_ascii_digit);
        let joined = (0..chars.len()).any(|at| {
            digit(at) && matches!(chars.get(at + 1), Some('/' | '-' | ':')) && digit(at + 2)
        });
        if joined || whole.contains("://") || whole.contains('@') || whole.starts_with(['/', '~']) {
            continue;
        }
        // "1 000" can be one number.
        let next = words.get(i + 1).copied().unwrap_or("");
        let before = i.checked_sub(1).map_or("", |i| words[i]);
        if (short(whole)
            && word(i, 1).len() == 3
            && short(word(i, 1))
            && next.starts_with(|c: char| c.is_ascii_digit()))
            || (whole.starts_with(|c: char| c.is_ascii_digit())
                && word(i, 0).len() == 3
                && short(word(i, 0))
                && short(before))
        {
            continue;
        }
        let mut at = 0;
        while at < chars.len() {
            if !digit(at) {
                at += 1;
                continue;
            }
            let start = at;
            while digit(at) || (matches!(chars.get(at), Some(',' | '.' | '\'')) && digit(at + 1)) {
                at += 1;
            }
            let number: String = chars[start..at].iter().collect();
            let letters = |c: &&char| c.is_alphabetic();
            let mut prefix: Vec<char> = chars[..start]
                .iter()
                .rev()
                .take_while(letters)
                .copied()
                .collect();
            prefix.reverse();
            let prefix: String = prefix.into_iter().collect();
            let suffix: String = chars[at..].iter().take_while(letters).collect();
            let unit = |w: &str| w.is_empty() || UNITS.contains(&w);
            let sign = start
                .checked_sub(1)
                .is_some_and(|b| "#*•_".contains(chars[b]));
            let name = match chars.get(at) {
                Some('%' | '*' | '_') => true,
                Some('.') => chars.get(at + 1).is_some_and(|c| c.is_alphanumeric()),
                _ => false,
            };
            if !unit(&prefix) || !unit(&suffix) || sign || name {
                continue;
            }
            if at == chars.len() && TIMES.contains(&word(i, 1)) {
                continue;
            }
            if let Ok(n) = number.parse::<u32>() {
                let next = if word(i, 1) == "of" {
                    word(i, 2)
                } else {
                    word(i, 1)
                };
                let day = (1..=31).contains(&n) && (month(next) || month(word(i, -1)));
                let year = number.len() == 4
                    && YEARS.contains(&n)
                    && (month(word(i, -1))
                        || (day_number(word(i, -1)).is_some()
                            && (month(word(i, -2)) || word(i, -2) == "of")));
                if day || year || PERIODS.contains(&word(i, 1)) {
                    continue;
                }
            }
            let mut ahead = chars[..start]
                .iter()
                .rev()
                .skip_while(|c| "$€£₹".contains(**c));
            let minus = matches!(ahead.next(), Some('-' | '−'))
                && !ahead.next().is_some_and(|c| c.is_alphanumeric());
            out.push((minus, number));
        }
    }
    out
}

const YEARS: std::ops::RangeInclusive<u32> = 1900..=2100;

#[derive(Debug, Default, PartialEq)]
struct Days {
    days: Vec<String>,
    /// Something like a period, a weekday alone or "03/04".
    vague: bool,
}

const WEEKDAYS: [&str; 7] = [
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];

/// A weekday, also "Fri". "sat" and "sun" are words too: only where a day is meant.
fn weekday_word(word: &str, before: &str) -> Option<i64> {
    let short = match word {
        "tues" => "tue",
        "thur" | "thurs" => "thu",
        _ => word,
    };
    if matches!(short, "sat" | "sun") && !["on", "last", "next", "this"].contains(&before) {
        return None;
    }
    let at = WEEKDAYS
        .iter()
        .position(|d| *d == word || &d[..3] == short)?;
    Some(at as i64)
}

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// Only the whole name or its first three letters: "market" isn't March.
fn month_word(word: &str) -> Option<u32> {
    let at = MONTHS
        .iter()
        .position(|m| *m == word || &m[..3] == word || (word == "sept" && *m == "september"))?;
    Some(at as u32 + 1)
}

fn count(word: &str) -> Option<i64> {
    const WORDS: [&str; 10] = [
        "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    ];
    if word == "a" || word == "an" {
        return Some(1);
    }
    match WORDS.iter().position(|w| *w == word) {
        Some(at) => Some(at as i64 + 1),
        None => word.parse().ok().filter(|n| (0..=1000).contains(n)),
    }
}

/// The number of "3", "3rd".
fn day_number(word: &str) -> Option<u32> {
    let end = ["st", "nd", "rd", "th"];
    let word = end
        .iter()
        .find_map(|e| word.strip_suffix(e))
        .unwrap_or(word);
    (word.len() <= 2)
        .then(|| word.parse().ok())
        .flatten()
        .filter(|d| (1..=31).contains(d))
}

/// The date of days since 1970-01-01 (Howard Hinnant's algorithm).
fn date_of(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn ordinal(date: &str) -> i64 {
    date_ordinal(date).unwrap_or_default()
}

/// 0 for Monday.
fn weekday(days: i64) -> i64 {
    (days + 3).rem_euclid(7)
}

/// The same day `months` later, or the last day of that month.
fn add_months(date: &str, months: i64) -> Option<String> {
    let part = |r: std::ops::Range<usize>| date.get(r)?.parse::<i64>().ok();
    let n = part(0..4)? * 12 + part(5..7)? - 1 + months;
    let (year, month) = (n.div_euclid(12), n.rem_euclid(12) as u32 + 1);
    let day = (part(8..10)? as u32).min(days_in_month(year, month));
    valid_date(&format!("{year:04}-{month:02}-{day:02}")).ok()
}

/// A day without a year: the last one that has passed, or the next one.
fn without_year(month: u32, day: u32, today: &str, ahead: bool) -> Option<String> {
    let year: i64 = today.get(..4)?.parse().ok()?;
    (0..=8)
        .map(|n| if ahead { year + n } else { year - n })
        .filter_map(|y| valid_date(&format!("{y:04}-{month:02}-{day:02}")).ok())
        .find(|d| match ahead {
            true => d.as_str() >= today,
            false => d.as_str() <= today,
        })
}

/// The days that a text names, as zanto reads them.
fn days_in(text: &str, today: &str, ahead: bool) -> Days {
    let text = text.to_lowercase();
    let words: Vec<&str> = text
        .split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '/' | '.')))
        .flat_map(|w| {
            // A dot belongs to a number, as in "4.50" and "25.12.2026".
            let number = w.chars().all(|c| c.is_ascii_digit() || c == '.');
            let all: Vec<&str> = match number {
                true => vec![w],
                false => w.split('.').collect(),
            };
            all
        })
        .map(|w| w.trim_matches(['-', '/', '.']))
        .filter(|w| !w.is_empty())
        .collect();
    let now = ordinal(today);
    let word = |i: usize| words.get(i).copied().unwrap_or("");
    let back = |i: usize, n: usize| i.checked_sub(n).map_or("", word);
    let mut out = Days::default();
    let mut add = |day: Option<String>| match day {
        Some(day) => {
            if !out.days.contains(&day) {
                out.days.push(day);
            }
        }
        None => out.vague = true,
    };
    for (i, &w) in words.iter().enumerate() {
        let numeric = w.starts_with(|c: char| c.is_ascii_digit());
        let dotted = {
            let parts: Vec<&str> = w.split('.').collect();
            parts.len() == 3 && parts[..2].iter().all(|p| p.len() <= 2) && parts[2].len() != 3
        };
        if numeric && (w.contains('/') || w.contains('-') || dotted) {
            let parts: Vec<&str> = w.split(['/', '-', '.']).collect();
            let number = |p: &str| p.parse::<u32>().ok();
            match parts.as_slice() {
                [y, _, _] if y.len() == 4 => add(valid_date(w).ok()),
                // "03/04/2026" can be read two ways.
                [a, b, _] => {
                    let clear = number(a) > Some(12) || number(b) > Some(12) || a == b;
                    add(clear.then(|| parse_date(w, number(a) > Some(12))).flatten())
                }
                [_, _] if w.contains('/') || parts[0].len() == 4 => add(None),
                _ => {}
            }
            continue;
        }
        match w {
            "today" => add(Some(today.into())),
            "yesterday" if back(i, 2) == "day" && back(i, 1) == "before" => {
                add(Some(date_of(now - 2)))
            }
            "yesterday" => add(Some(date_of(now - 1))),
            "tomorrow" if back(i, 2) == "day" && back(i, 1) == "after" => {
                add(Some(date_of(now + 2)))
            }
            "tomorrow" => add(Some(date_of(now + 1))),
            "weekend" | "fortnight" => add(None),
            "day" if back(i, 1) == "other" => add(None),
            "day"
                if matches!(word(i + 1), "before" | "after")
                    && !matches!(word(i + 2), "yesterday" | "tomorrow") =>
            {
                add(None)
            }
            "few" | "couple"
                if PERIODS.contains(&word(i + 1))
                    || (word(i + 1) == "of" && PERIODS.contains(&word(i + 2))) =>
            {
                add(None)
            }
            // "3 days back", "2 weeks from now".
            _ if PERIODS.contains(&w)
                && count(back(i, 1)).is_some()
                && (matches!(
                    word(i + 1),
                    "back" | "earlier" | "later" | "before" | "after"
                ) || (word(i + 1) == "from" && word(i + 2) == "now")) =>
            {
                add(None)
            }
            // "3 days ago", "a week ago".
            "ago" => {
                let n = count(back(i, 2));
                add(n.and_then(|n| match back(i, 1) {
                    "day" | "days" => Some(date_of(now - n)),
                    "week" | "weeks" => Some(date_of(now - 7 * n)),
                    "month" | "months" => add_months(today, -n),
                    "year" | "years" => add_months(today, -12 * n),
                    _ => None,
                }))
            }
            "in" => {
                let step = match word(i + 2) {
                    "day" | "days" => Some(1),
                    "week" | "weeks" => Some(7),
                    _ => None,
                };
                if let (Some(n), Some(step)) = (count(word(i + 1)), step) {
                    add(Some(date_of(now + step * n)));
                } else if matches!(word(i + 2), "month" | "months" | "year" | "years") {
                    let n = count(word(i + 1));
                    let months = if word(i + 2).starts_with('m') { 1 } else { 12 };
                    if let Some(n) = n {
                        add(add_months(today, months * n));
                    }
                }
            }
            "last" | "next" | "this" | "past" | "previous" => {
                let next = word(i + 1);
                if matches!(next, "week" | "month" | "year" | "night" | "quarter")
                    || matches!(next, "days" | "weeks" | "months" | "years")
                    || (count(next).is_some()
                        && matches!(word(i + 2), "days" | "weeks" | "months" | "years"))
                {
                    add(None);
                }
            }
            _ => {}
        }
        if let Some(wanted) = weekday_word(w, back(i, 1)) {
            add(match back(i, 1) {
                // Never today.
                "last" => Some(date_of(now - 1 - (weekday(now - 1) - wanted).rem_euclid(7))),
                "next" => Some(date_of(now + 1 + (wanted - weekday(now + 1)).rem_euclid(7))),
                _ => None,
            });
        }
        if let Some(month) = month_word(w) {
            // "3 Dec", "3rd of December", "Dec 3".
            let before = match back(i, 1) {
                "of" => back(i, 2),
                before => before,
            };
            let after = word(i + 1);
            let nth = |w: &str| day_number(w).is_some() && w.ends_with(['t', 'd', 'h']);
            let found = match (day_number(before), day_number(after)) {
                // "20 Dec 3", "3 Dec 25": which one is the day?
                (Some(_), Some(_)) if !nth(before) && !nth(after) => {
                    add(None);
                    continue;
                }
                (Some(d), Some(_)) if nth(before) => Some((d, i + 1)),
                (_, Some(d)) => Some((d, i + 2)),
                (Some(d), None) => Some((d, i + 1)),
                (None, None) => None,
            };
            match found {
                Some((day, after)) => {
                    let year = word(after);
                    let is_year = year.len() == 4 && year.parse().is_ok_and(|y| YEARS.contains(&y));
                    add(match is_year {
                        true => valid_date(&format!("{year}-{month:02}-{day:02}")).ok(),
                        false => without_year(month, day, today, ahead),
                    });
                }
                // A month alone is a period. "may" and "march" are words too.
                None => {
                    let lead = ["in", "last", "this", "next", "of", "for", "since", "during"];
                    let is_word = matches!(w, "may" | "mar" | "march" | "jan" | "jun");
                    if lead.contains(&back(i, 1)) || !is_word {
                        add(None);
                    }
                }
            }
        }
        // "on the 5th", "on 5th"
        if matches!(back(i, 1), "the" | "on")
            && w.ends_with(['t', 'h', 'd'])
            && numeric
            && day_number(w).is_some()
            && month_word(word(i + 1)).is_none()
            && word(i + 1) != "of"
        {
            add(None);
        }
    }
    out
}

/// The first and last day that the words mean, for looking things up: "yesterday",
/// "last week", "this month", "last year", "3 Dec". None: not such words.
pub(crate) fn span(words: &str, today: &str) -> Option<(String, String)> {
    let words = plain(words);
    let now = ordinal(today);
    let monday = now - weekday(now);
    let week = |from: i64| Some((date_of(from), date_of(from + 6)));
    let month = |back: i64| {
        let first = format!("{}-01", today.get(..7)?);
        month_days(&add_months(&first, -back)?[..7]).ok()
    };
    let year = |back: i64| {
        let year = today.get(..4)?.parse::<i64>().ok()? - back;
        Some((format!("{year}-01-01"), format!("{year}-12-31")))
    };
    match words.as_str() {
        "this week" => week(monday),
        "last week" => week(monday - 7),
        "next week" => week(monday + 7),
        "this month" => month(0),
        "last month" => month(1),
        "next month" => month(-1),
        "this year" => year(0),
        "last year" => year(1),
        "next year" => year(-1),
        _ => match days_in(&words, today, false) {
            Days { days, vague: false } if days.len() == 1 => {
                Some((days[0].clone(), days[0].clone()))
            }
            _ => None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Friday.
    const TODAY: &str = "2027-01-01";

    fn said(now: &str) -> Said {
        Said::new(TODAY.into(), now.into(), vec![now.into()])
    }

    fn number(n: f64) -> Number {
        Number::from_f64(n).unwrap()
    }

    #[test]
    fn a_text_passes_only_as_whole_words() {
        let s = said("I spent 40 on Tea at Corner  Bakery, instead of steak");
        for yes in ["tea", "TEA", "Corner Bakery", "steak"] {
            assert!(s.text(yes), "{yes}");
        }
        for no in ["Food", "stead", "Corn", "", "tea bags"] {
            assert!(!s.text(no), "{no}");
        }
    }

    #[test]
    fn an_amount_passes_only_as_the_same_number() {
        for (words, n, yes) in [
            ("spent 1,000 on rent", 1000.0, true),
            ("spent 1000 on rent", 1000.0, true),
            ("spent $4.50.", 4.5, true),
            ("Rs 1,00,000", 100000.0, true),
            ("40usd", 40.0, true),
            ("spent four fifty", 450.0, false),
            ("spent 40", 400.0, false),
            ("spent 4.5k", 4.5, false),
            ("spent 5 lakh", 5.0, false),
            ("on 2026-10-25", 2026.0, false),
            ("on 3/4", 3.0, false),
            ("I owe 100", -100.0, true),
            ("balance -100", -100.0, true),
            ("I have 100", -100.0, false),
        ] {
            assert_eq!(said(words).amount(&number(n), "USD"), yes, "{words} {n}");
        }
    }

    #[test]
    fn a_direction_needs_a_word_for_it() {
        for (words, incoming, yes) in [
            ("I spent 4", false, true),
            ("paid rent", false, true),
            ("an expense", false, true),
            ("I received 4", true, true),
            ("income of 4", true, true),
            ("I got paid", true, true),
            ("I got paid", false, false),
            ("lunch 4", false, false),
            ("lunch 4", true, false),
            ("unpaid", false, false),
        ] {
            assert_eq!(said(words).direction(incoming), yes, "{words} {incoming}");
        }
        assert!(said("5 euros").currency("EUR") && said("€5").currency("EUR"));
        assert!(!said("5").currency("EUR"));
    }

    #[test]
    fn words_become_days_across_a_month_and_a_year_end() {
        for (words, day) in [
            ("today", "2027-01-01"),
            ("yesterday", "2026-12-31"),
            ("the day before yesterday", "2026-12-30"),
            ("tomorrow", "2027-01-02"),
            ("3 days ago", "2026-12-29"),
            ("two weeks ago", "2026-12-18"),
            ("in 2 weeks", "2027-01-15"),
            ("in 31 days", "2027-02-01"),
            ("last Friday", "2026-12-25"),
            ("last Thursday", "2026-12-31"),
            ("next Monday", "2027-01-04"),
            ("next Friday", "2027-01-08"),
            ("3 Dec", "2026-12-03"),
            ("Dec 3rd", "2026-12-03"),
            ("the 3rd of December", "2026-12-03"),
            ("3 December 2025", "2025-12-03"),
            ("2026-12-03", "2026-12-03"),
            ("25/12/2026", "2026-12-25"),
            ("1 Jan", "2027-01-01"),
            ("29 Feb", "2024-02-29"),
        ] {
            let found = days_in(words, TODAY, false);
            assert_eq!(
                (found.days, found.vague),
                (vec![day.into()], false),
                "{words}"
            );
        }
        // For a goal, the next one.
        assert_eq!(days_in("3 Dec", TODAY, true).days, ["2027-12-03"]);
        assert_eq!(days_in("2 Jan", TODAY, true).days, ["2027-01-02"]);
        assert_eq!(
            days_in("a month ago", "2027-03-31", false).days,
            ["2027-02-28"]
        );
        for unclear in [
            "last month",
            "next week",
            "this year",
            "03/04",
            "03/04/2026",
            "on Friday",
            "in December",
            "on the 5th",
            "a few days ago",
        ] {
            let found = days_in(unclear, TODAY, false);
            assert!(found.vague && found.days.is_empty(), "{unclear} {found:?}");
        }
        for none in ["spent 4.50 at the market", "you may add 5", "tea for 40"] {
            assert_eq!(days_in(none, TODAY, false), Days::default(), "{none}");
        }
    }

    #[test]
    fn the_day_of_a_field() {
        let day = |value: Option<&str>, doubt| Day {
            value: value.map(str::to_string),
            doubt,
        };
        // zanto calculates it, whatever the model says.
        let s = said("tea yesterday");
        assert_eq!(
            s.day(Some("2020-01-01"), false),
            day(Some("2026-12-31"), false)
        );
        assert_eq!(s.day(None, false), day(Some("2026-12-31"), false));
        let s = said("tea");
        assert_eq!(s.day(None, false), day(Some(TODAY), false));
        assert_eq!(s.day(Some(TODAY), false), day(Some(TODAY), false));
        assert_eq!(s.day(Some("2026-05-05"), false), day(Some(TODAY), true));
        assert_eq!(said("tea last month").day(None, false), day(None, true));
        // Said earlier in the chat.
        let s = Said::new(
            TODAY.into(),
            "Everyday".into(),
            vec!["tea yesterday".into(), "Everyday".into()],
        );
        assert_eq!(
            s.day(Some("2026-12-31"), false),
            day(Some("2026-12-31"), false)
        );
    }

    #[test]
    fn words_become_periods_for_looking_up() {
        for (words, from, to) in [
            ("yesterday", "2026-12-31", "2026-12-31"),
            ("this week", "2026-12-28", "2027-01-03"),
            ("last week", "2026-12-21", "2026-12-27"),
            ("this month", "2027-01-01", "2027-01-31"),
            ("Last Month", "2026-12-01", "2026-12-31"),
            ("this year", "2027-01-01", "2027-12-31"),
            ("last year", "2026-01-01", "2026-12-31"),
        ] {
            let want = Some((from.to_string(), to.to_string()));
            assert_eq!(span(words, TODAY), want, "{words}");
        }
        for not in ["October", "2026-10", "savings", ""] {
            assert_eq!(span(not, TODAY), None, "{not}");
        }
    }
    #[test]
    fn digits_of_other_things_are_no_amount() {
        for (words, n) in [
            ("spent on 25-12-2026", 25.0),
            ("spent on 25-12-2026", 2026.0),
            ("tea on 3 Dec", 3.0),
            ("tea on Dec 3rd, 2025", 2025.0),
            ("tea on the 3rd of December", 3.0),
            ("tea 3 days ago", 3.0),
            ("tea at 10:30", 30.0),
            ("tea at 5pm", 5.0),
            ("card 1234-5678-9012", 9012.0),
            ("card xx9012", 9012.0),
            ("card *9012", 9012.0),
            ("invoice INV500", 500.0),
            ("file /stmt/500.csv", 500.0),
            ("10% off", 10.0),
            ("spent 10 000", 10.0),
            ("5 billion", 5.0),
            ("1.5", 15.0),
        ] {
            assert!(!said(words).amount(&number(n), "USD"), "{words} {n}");
        }
        for (words, n) in [
            ("rs.50 for tea", 50.0),
            ("Rs50", 50.0),
            ("40€/month", 40.0),
            ("(40)", 40.0),
            ("tea 4, lunch 10.", 10.0),
            ("1.000,50", 1000.5),
        ] {
            assert!(said(words).amount(&number(n), "EUR"), "{words} {n}");
        }
    }

    #[test]
    fn a_balance_keeps_the_sign_of_the_user() {
        for (words, n, yes) in [
            ("balance -100", 100.0, false),
            ("I owe 100 on it", 100.0, false),
            ("I owe 100 on it", -100.0, true),
            ("balance 100", 100.0, true),
        ] {
            assert_eq!(said(words).balance(&number(n), "USD"), yes, "{words} {n}");
        }
        // Owing something else in another message.
        let s = Said::new(
            TODAY.into(),
            "balance 100".into(),
            vec!["I owe Sam".into(), "balance 100".into()],
        );
        assert!(!s.amount(&number(-100.0), "USD"));
    }

    #[test]
    fn a_direction_is_not_turned_round() {
        for (words, incoming, yes) in [
            ("the rent was paid", true, false),
            ("the rent was paid", false, true),
            ("I was paid 40", true, true),
            ("Sam paid me 40", false, false),
            ("Sam paid me 40", true, true),
            ("income tax 40", true, false),
        ] {
            assert_eq!(said(words).direction(incoming), yes, "{words} {incoming}");
        }
        // The current message decides.
        let all = vec!["I spent 4".into(), "received 40".into()];
        let s = Said::new(TODAY.into(), "received 40".into(), all);
        assert!(s.direction(true) && !s.direction(false));
    }

    #[test]
    fn a_day_that_is_not_understood_is_never_taken_for_today() {
        for (words, day) in [
            ("the day after tomorrow", "2027-01-03"),
            ("last Fri", "2026-12-25"),
            ("25.12.2026", "2026-12-25"),
            ("3rd Dec 25 dollars", "2026-12-03"),
            ("3 Dec 1500 for rent", "2026-12-03"),
        ] {
            let found = days_in(words, TODAY, false);
            assert_eq!(found.days, [day], "{words}");
            assert!(!found.vague, "{words}");
        }
        for unclear in [
            "on Fri",
            "on 5th",
            "03.04.2026",
            "3 days back",
            "2 weeks from now",
            "the other day",
            "a couple of days ago",
            "dec rent",
            "spent 20 Dec 3",
            "3 Dec 25",
        ] {
            let found = days_in(unclear, TODAY, false);
            assert!(found.vague && found.days.is_empty(), "{unclear} {found:?}");
        }
        for none in ["1.000.000 for it", "the sun lamp", "4.50 for tea"] {
            assert_eq!(days_in(none, TODAY, false), Days::default(), "{none}");
        }
    }

    #[test]
    fn a_day_in_words_counts_from_the_day_it_was_said() {
        let mut s = said("Everyday");
        s.said.push(("tea yesterday".into(), "2026-12-20".into()));
        assert!(!s.day(Some("2026-12-19"), false).doubt);
        assert!(s.day(Some("2026-12-31"), false).doubt);
        // Of an old chat the day isn't known.
        s.said[1].1 = String::new();
        assert!(s.day(Some("2026-12-31"), false).doubt);
        // The model can hand on the words.
        let mut s = said("Everyday");
        s.said.push(("tea yesterday".into(), TODAY.into()));
        let day = s.day(Some("yesterday"), false);
        assert_eq!(
            (day.value.as_deref(), day.doubt),
            (Some("2026-12-31"), false)
        );
    }

    #[test]
    fn a_new_date_is_asked_for_if_the_user_named_another_day() {
        // The day says which payment, not its new date.
        let s = said("the payment of yesterday was a day earlier");
        let day = s.said_day("2026-12-30", false);
        assert!(day.doubt);
        assert!(!s.said_day("2026-12-31", false).doubt);
        assert!(said("change it").said_day(TODAY, false).doubt);
    }

    #[test]
    fn a_page_gives_names_only() {
        let mut s = said("add that");
        s.page = vec!["income".into(), "2026-10-01".into(), "saving".into()];
        assert!(s.text("Income") && !s.direction(true) && !s.any(&["saving"]));
        assert!(s.day(Some("2026-10-01"), false).doubt);
    }
}
