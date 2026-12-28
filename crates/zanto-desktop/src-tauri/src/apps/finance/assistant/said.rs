//! Whether the user gave a value, and which day their words mean. A value of the model counts
//! only if it is in what the user typed, in a form they sent, or on the page they are on.
//! English words only for days and directions: in other languages the form asks.

use super::*;
use serde_json::Number;

/// The user's words, and today.
pub(crate) struct Said {
    today: String,
    /// The current question.
    now: String,
    /// The current question, the earlier ones, the answers in forms and the page.
    all: Vec<String>,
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
        let (mut said, answered) = turn.words();
        let now = said.last().cloned().unwrap_or_default();
        said.extend(answered);
        turn.has_seen(|tool, text| {
            if tool == "looking_at" {
                leaves(&serde_json::from_str(text).unwrap_or_default(), &mut said);
            }
            false
        });
        Said::new(today(), now, said)
    }

    pub(crate) fn new(today: String, now: String, all: Vec<String>) -> Said {
        Said {
            today,
            now: plain(&now),
            all: all.iter().map(|t| plain(t)).collect(),
        }
    }

    pub(crate) fn text(&self, value: &str) -> bool {
        let value = plain(value);
        self.all.iter().any(|t| has_words(t, &value))
    }

    pub(crate) fn any(&self, words: &[&str]) -> bool {
        words.iter().any(|w| self.text(w))
    }

    /// The user used a word for money in (`true`) or out.
    pub(crate) fn direction(&self, incoming: bool) -> bool {
        self.all.iter().any(|t| {
            // "got paid" is money in, not out.
            let t = t
                .replace("got paid", "received")
                .replace("was paid", "received");
            let words = if incoming { IN } else { OUT };
            words.iter().any(|w| has_words(&t, w))
        })
    }

    /// The same number is in the user's words: 1,000 is 1000. Below 0 also needs "-" or a
    /// word such as "owe".
    pub(crate) fn amount(&self, value: &Number, currency: &str) -> bool {
        let dec = decimals(currency);
        let Ok(wanted) = amount_from_json(&Value::Number(value.clone()), dec) else {
            return false;
        };
        let owed = wanted < 0 && self.any(OWED);
        self.all.iter().flat_map(|t| numbers(t)).any(|(minus, n)| {
            let minor = amount_from_json(&Value::String(n), dec);
            minor.is_ok_and(|m| m == wanted.abs()) && (wanted >= 0 || minus || owed)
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
            || sign.is_some_and(|s| self.all.iter().any(|t| t.contains(s)))
    }

    /// The day of the current question. `given`: what the model says, taken only if the user
    /// wrote that day. `ahead`: a day without a year is the next one, else the last one.
    /// With no day said, today.
    pub(crate) fn day(&self, given: Option<&str>, ahead: bool) -> Day {
        let now = days_in(&self.now, &self.today, ahead);
        let given = given.map(str::trim).filter(|g| !g.is_empty());
        let same = |found: &Days| given.filter(|g| found.days.iter().any(|d| d == g));
        let sure = |value: String| Day {
            value: Some(value),
            doubt: false,
        };
        match now.days.as_slice() {
            [one] if !now.vague => return sure(one.clone()),
            [] if !now.vague => {}
            _ => {
                return match same(&now) {
                    Some(day) => sure(day.into()),
                    None => Day {
                        value: None,
                        doubt: true,
                    },
                }
            }
        }
        let Some(given) = given else {
            return sure(self.today.clone());
        };
        let earlier = |t: &String| same(&days_in(t, &self.today, ahead)).is_some();
        if self.all.iter().any(earlier) {
            return sure(given.into());
        }
        Day {
            value: Some(self.today.clone()),
            doubt: given != self.today,
        }
    }

    /// The day for a field that has no day of its own to start with: only one that the user
    /// said.
    pub(crate) fn said_day(&self, given: &str, ahead: bool) -> Option<String> {
        let any = |t: &String| !days_in(t, &self.today, ahead).days.is_empty();
        let day = self.day(Some(given), ahead);
        day.value.filter(|_| !day.doubt && self.all.iter().any(any))
    }
}

/// The numbers of a text, each with whether "-" stands before it. Parts of dates and numbers
/// with "k", "lakh" and the like are left out.
fn numbers(text: &str) -> Vec<(bool, String)> {
    let mut out = Vec::new();
    let words: Vec<&str> = text.split_whitespace().collect();
    for (i, word) in words.iter().enumerate() {
        let chars: Vec<char> = word.chars().collect();
        let digit = |at: usize| chars.get(at).is_some_and(char::is_ascii_digit);
        let date = (0..chars.len()).any(|at| {
            let year = (at..at + 4).all(digit) && chars.get(at + 4) == Some(&'-') && digit(at + 5);
            year || (digit(at) && chars.get(at + 1) == Some(&'/') && digit(at + 2))
        });
        if date {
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
            let rest: String = chars[at..].iter().collect();
            let next = words.get(i + 1).copied().unwrap_or("");
            let times = |w: &str| {
                let w = w.trim_end_matches(|c: char| !c.is_alphanumeric());
                [
                    "k", "m", "lakh", "lakhs", "lac", "crore", "thousand", "million", "hundred",
                ]
                .contains(&w)
            };
            if times(&rest) || (rest.is_empty() && times(next)) {
                continue;
            }
            let minus = chars[..start]
                .iter()
                .rev()
                .find(|c| !"$€£₹".contains(**c))
                .is_some_and(|c| *c == '-' || *c == '−');
            out.push((minus, number));
        }
    }
    out
}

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
        .split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '/'))
        .map(|w| w.trim_matches(|c| c == '-' || c == '/'))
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
        if numeric && (w.contains('/') || w.contains('-')) {
            let parts: Vec<&str> = w.split(['/', '-']).collect();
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
            "tomorrow" => add(Some(date_of(now + 1))),
            "weekend" | "fortnight" => add(None),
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
        if let Some(wanted) = WEEKDAYS.iter().position(|d| *d == w) {
            let wanted = wanted as i64;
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
            let found = day_number(before)
                .map(|d| (d, i + 1))
                .or_else(|| day_number(word(i + 1)).map(|d| (d, i + 2)));
            match found {
                Some((day, after)) => {
                    let year = word(after);
                    add(match year.len() == 4 && year.parse::<u32>().is_ok() {
                        true => valid_date(&format!("{year}-{month:02}-{day:02}")).ok(),
                        false => without_year(month, day, today, ahead),
                    });
                }
                // A month alone is a period. "may" and "march" are words too.
                None => {
                    let lead = ["in", "last", "this", "next", "of", "for", "since", "during"];
                    let is_word = matches!(w, "may" | "mar" | "march" | "jan" | "jun");
                    if lead.contains(&back(i, 1)) || (w == MONTHS[month as usize - 1] && !is_word) {
                        add(None);
                    }
                }
            }
        }
        // "on the 5th"
        if back(i, 1) == "the"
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
}
