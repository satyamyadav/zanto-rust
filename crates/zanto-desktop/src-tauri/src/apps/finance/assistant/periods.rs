//! The period that a message names (spec 12, "Periods"). The model reads simple periods well,
//! so zanto reads one only in a few forms, and only if nothing else in the message is about
//! time, nothing is negated and only listed words stand beside it. All else, also a mistyped
//! word, is left to the model's `period`, which `period_forms` reads.

use super::period_forms::{in_words, period_of_model};
use super::report::CODES;
use super::said::{count, currency_of, day_number, has_words, month_word, plain, MONTHS};
use super::*;

/// What may stand before the period, besides the start and punctuation.
const BEFORE: &str = "\
    spending spend spent expenses income earn earned receive received payments transactions \
    balance balances budget budgets show me chart table graph list total totals what did do \
    i we much how was were is are have has go went pay paid cost come came compare about \
    give see draw summary";
/// Words that are looked past: what is before them has to be allowed. "not in May" is not.
const PAST: &str = "in for during of on out over my the";
/// Beside one of these, "aside" excludes nothing.
const PUT: &str = "put puts putting set sets setting";
/// A message with one of these anywhere, or with "n't", may mean all but the period.
const NOT: &str =
    "not no never dont without except excluding exclude excluded but minus skip ignore apart";
/// What excludes something, which zanto can't do: the answer says so. "Not" or "but" alone
/// doesn't.
const LEFT_OUT: &str = "without,except,excluding,exclude,excluded,minus,skip,ignore,apart from,leave out,leaving out,everything but,all but,ignoring,removed,removing,remove,net of,sans,barring,not in,not counting,not including,don't count,don't include,dont count,dont include,besides,beside,instead of,rather than,aside from,outside of,anything but";
/// These exclude only what is named right after them: "bar groceries", not "at the bar".
const LEFT_OUT_BEFORE_NAME: &str = "outside,bar,beyond,on top of,less";
/// With these, and those above, zanto adds no name to `only`: a comparison or two wishes.
const TWO_WISHES: &str = "compare,compared,comparison,versus,vs,than,all my,overall,in total and,difference,share,percent,percentage,proportion,fraction,part of,most of,rank,ranked,ranking,among";
/// Before the name of an account, category or shop they are looked past too.
const BEFORE_NAME: &str = "at from into with";
/// At the start of a message only: "and last month?"
const FIRST: &str = "and now";
/// What may follow the period, each followed by the end, punctuation or one of these again.
const AFTER: &str = "\
    spending expenses income payments transactions balance balances budget budgets total \
    chart table graph cost me only please pls thanks shopping";
/// "by account", "per category".
const GROUPS: &str = "category month account shop";
/// "as a table", "in a chart".
const SHAPES: &str = "chart table graph number list";
/// Before these words "may" and "march" are months: "May spending".
const NUMBERS: &str =
    "spending expenses income payments transactions balance balances budget budgets";
/// After these, "may" and "march" are months.
const LEADS: &str = "in for since from to and of during last this vs between compare";
/// Words about time: beside its one period, a message has none of them, no name of a month,
/// no digit and no "this week". "by month", "weekly" and names of the user don't count.
const TIME: &str = "\
    day days week weeks month months quarter quarters year years today tonight tomorrow \
    yesterday yday last next past previous since until till before after ago fortnight \
    fortnights weekend weekends daily weekly monthly quarterly yearly annual annually recent \
    recently lately latest earlier later ytd mtd date morning afternoon evening night spring \
    summer autumn winter monday tuesday wednesday thursday friday saturday sunday";
/// Words that name a time. "may" is one only after `LED`, as is a year.
const WHEN: &str = "\
    yesterday today tonight day days week weeks weekend month months quarter quarters year \
    years since ago christmas easter spring summer autumn winter january february march april \
    june july august september october november december jan feb mar apr jun jul aug sep sept \
    oct nov dec";
const LED: &str = "in for of during since last this";
pub(super) const UNITS: &str =
    "day days week weeks month months year years quarter quarters fortnight weekend";

pub(super) fn among(list: &str, word: &str) -> bool {
    list.split(' ').any(|w| w == word)
}

/// In the text of a message, where a name of the user stood.
const NAME: &str = "\u{1}";

/// A first and a last day, or two months beside each other.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Period {
    pub(super) from: String,
    pub(super) to: String,
    /// Two months named to compare them, the earlier first.
    pub(super) two: Option<[String; 2]>,
}

impl Period {
    pub(super) fn days(from: impl Into<String>, to: impl Into<String>) -> Period {
        Period {
            from: from.into(),
            to: to.into(),
            two: None,
        }
    }

    pub(super) fn month(month: &str) -> Option<Period> {
        let (from, to) = month_days(month).ok()?;
        Some(Period::days(from, to))
    }

    pub(super) fn months(from: &str, to: &str) -> Option<Period> {
        Some(Period::days(
            month_days(from).ok()?.0,
            month_days(to).ok()?.1,
        ))
    }

    pub(super) fn one_month(&self) -> bool {
        self.two.is_none() && self.from.get(..7) == self.to.get(..7)
    }

    /// A month from its first day to its last, or to `today`.
    pub(super) fn whole_month(&self, today: &str) -> bool {
        self.one_month()
            && self.from.ends_with("-01")
            && (self.to == today || month_days(&self.from[..7]).is_ok_and(|d| d.1 == self.to))
    }

    pub(super) fn all_months(&self) -> Vec<String> {
        if let Some(two) = &self.two {
            return two.to_vec();
        }
        let index = |day: &str| {
            let part = |r: std::ops::Range<usize>| day[r].parse::<i64>().unwrap_or(0);
            part(0..4) * 12 + part(5..7) - 1
        };
        (index(&self.from)..=index(&self.to))
            .take(1200)
            .map(|n| format!("{:04}-{:02}", n / 12, n % 12 + 1))
            .collect()
    }

    /// As a title says it, on `today`.
    pub(super) fn label(&self, today: &str) -> String {
        if let Some([a, b]) = &self.two {
            return match a[..4] == b[..4] {
                true => format!("{} and {}", month_name(a), month_year(b)),
                false => format!("{} and {}", month_year(a), month_year(b)),
            };
        }
        let (from, to) = (&self.from, &self.to);
        if from == to {
            return day_label(from);
        }
        let (a, b) = (&from[..7], &to[..7]);
        let whole = from.ends_with("-01")
            && (month_days(b).is_ok_and(|d| d.1 == *to) || to.as_str() == today);
        if !whole {
            return format!("{} to {}", day_label(from), day_label(to));
        }
        match () {
            _ if a == b => month_year(a),
            _ if from[5..] == *"01-01" && to[5..] == *"12-31" && a[..4] == b[..4] => a[..4].into(),
            _ if a[..4] == b[..4] => format!("{} to {}", month_name(a), month_year(b)),
            _ => format!("{} to {}", month_year(a), month_year(b)),
        }
    }
}

/// "October"
pub(super) fn month_name(month: &str) -> String {
    let number: usize = month.get(5..7).and_then(|m| m.parse().ok()).unwrap_or(1);
    let name = MONTHS[number.clamp(1, 12) - 1];
    name[..1].to_uppercase() + &name[1..]
}

/// "October 2026"
pub(super) fn month_year(month: &str) -> String {
    format!("{} {}", month_name(month), &month[..4])
}

/// "Oct 2026"
pub(super) fn short_month(month: &str) -> String {
    format!("{} {}", &month_name(month)[..3], &month[..4])
}

/// "3 Mar 2026"
pub(super) fn day_label(day: &str) -> String {
    let number: u32 = day[8..10].parse().unwrap_or(0);
    format!("{number} {}", short_month(&day[..7]))
}

/// The month `back` months before the month of `day`.
pub(super) fn month_before(day: &str, back: i64) -> String {
    let part = |r: std::ops::Range<usize>| day[r].parse::<i64>().unwrap_or(0);
    let n = part(0..4) * 12 + part(5..7) - 1 - back;
    format!("{:04}-{:02}", n.div_euclid(12), n.rem_euclid(12) + 1)
}

/// "dollars", "aed": "spending in dollars in May".
fn is_currency(word: &str) -> bool {
    currency_of(word, true).is_some()
        || CODES
            .split_whitespace()
            .any(|code| code.eq_ignore_ascii_case(word))
}

/// A year, "2026".
pub(super) fn year_of(word: &str) -> Option<i64> {
    let year = word.parse().ok()?;
    (word.len() == 4 && (1900..=2100).contains(&year)).then_some(year)
}

/// The words of a message, as periods are read in them.
pub(super) struct Words<'a> {
    /// `,` stands for punctuation, `NAME` for a name of the user.
    pub(super) all: Vec<String>,
    pub(super) today: &'a str,
}

impl<'a> Words<'a> {
    pub(super) fn new(text: &str, today: &'a str) -> Words<'a> {
        let text = text.replace('’', "'");
        let mark = |c: char| ",;:!?()\"…".contains(c);
        let mut words = Vec::new();
        for chunk in text.split_whitespace() {
            for part in chunk.split_inclusive(mark) {
                let word = part.trim_end_matches(mark);
                let ends = word.len() < part.len() || word.ends_with('.');
                let word = word.trim_matches('.');
                // "October's", "what's".
                let word = word.strip_suffix("'s").unwrap_or(word);
                words.extend((!word.is_empty()).then_some(word));
                words.extend(ends.then_some(","));
            }
        }
        let mut all: Vec<String> = Vec::new();
        for (i, w) in words.iter().enumerate() {
            // "November, 2025", "December 3, 2025".
            let before_year = words.get(i + 1).is_some_and(|n| year_of(n).is_some());
            let dated = |w: &String| {
                let w = w.rsplit('-').next().unwrap_or(w);
                month_word(w).is_some() || day_number(w).is_some()
            };
            if *w == "," && before_year && all.last().is_some_and(dated) {
                continue;
            }
            all.push(w.to_string());
        }
        Words { all, today }
    }

    pub(super) fn word(&self, i: usize) -> &str {
        self.all.get(i).map_or("", String::as_str)
    }

    pub(super) fn back(&self, i: usize, n: usize) -> &str {
        i.checked_sub(n).map_or("", |at| self.word(at))
    }

    pub(super) fn this_year(&self) -> i64 {
        self.today[..4].parse().unwrap_or(0)
    }

    fn negated(&self) -> bool {
        (0..self.all.len()).any(|i| {
            let w = self.word(i);
            among(NOT, w) || w.ends_with("n't") || w == "other" && self.word(i + 1) == "than"
        })
    }

    /// The length of the words at `i` that say how to group: "by month", "per week", "monthly".
    fn grouping(&self, i: usize) -> usize {
        let unit = |w: &str| matches!(w, "day" | "week" | "month" | "quarter" | "year");
        match (self.word(i), self.word(i + 1)) {
            (w, "by") if unit(w) && self.word(i + 2) == w => 3,
            ("by" | "per", w) if unit(w) => 2,
            ("daily" | "weekly" | "monthly" | "quarterly" | "yearly", _) => 1,
            _ => 0,
        }
    }

    /// Nothing but what is listed stands before the period that begins at `i`.
    pub(super) fn opens(&self, mut i: usize) -> bool {
        // "the month of May", "month by month in May".
        let month = |i: usize| self.word(i) == "month" && matches!(self.word(i + 1), "of" | "by");
        while i > 0 {
            if let Some(n) = (1..=3.min(i)).rev().find(|n| self.grouping(i - n) == *n) {
                i -= n;
                continue;
            }
            let w = self.back(i, 1);
            let at = i - 1;
            let next = match self.word(i) {
                "my" | "the" => self.word(i + 1),
                next => next,
            };
            if w == "," || among(BEFORE, w) || at == 0 && among(FIRST, w) {
                return true;
            }
            let past = among(PAST, w)
                || month(at)
                || is_currency(w) && self.back(i, 2) == "in"
                || w == NAME
                || among(BEFORE_NAME, w) && next == NAME
                || w == "account" && self.back(i, 2) == NAME;
            i = match () {
                _ if past => at,
                // "by category for May".
                _ if among(GROUPS, w) && self.back(i, 2) == "by" => at - 1,
                _ => return false,
            };
        }
        true
    }

    /// Nothing but what is listed follows the period that ends before `i`.
    pub(super) fn closes(&self, mut i: usize) -> bool {
        while i < self.all.len() {
            let (w, next) = (self.word(i), self.word(i + 1));
            // Past "a", "an", "my" or "the".
            let skip = i + 1 + usize::from(matches!(next, "a" | "an" | "my" | "the"));
            i = match w {
                "," => return true,
                _ if self.grouping(i) > 0 => i + self.grouping(i),
                _ if among(AFTER, w) => i + 1,
                "by" | "per" if among(GROUPS, next) => i + 2,
                "as" | "in" if among(SHAPES, self.word(skip)) => skip + 1,
                "of" if among(NUMBERS, next) => i + 1,
                "in" if is_currency(next) => i + 2,
                "on" | "at" | "from" | "into" | "in" | "for" | "with"
                    if self.word(skip) == NAME =>
                {
                    skip + 1 + usize::from(self.word(skip + 1) == "account")
                }
                _ => return false,
            };
        }
        true
    }

    /// The end of the month by its whole name, with a year, or of the year at `i`. "may",
    /// "march" and a year are not always a time.
    fn named(&self, i: usize) -> Option<usize> {
        let (w, next, back) = (self.word(i), self.word(i + 1), self.back(i, 1));
        let month = |w: &str| MONTHS.contains(&w);
        let joins = |w: &str| matches!(w, "and" | "vs" | "to");
        if month(w) {
            let meant = !matches!(w, "may" | "march")
                || year_of(next).is_some()
                || among(LEADS, back)
                || among(NUMBERS, next)
                || joins(next) && month(self.word(i + 2));
            return meant.then(|| i + 1 + usize::from(year_of(next).is_some()));
        }
        year_of(w)?;
        let led = matches!(
            back,
            "in" | "for" | "during" | "of" | "since" | "from" | "between" | "compare"
        ) || joins(back)
            && (year_of(self.back(i, 2)).is_some() || month(self.back(i, 2)))
            || joins(next) && year_of(self.word(i + 2)).is_some();
        led.then_some(i + 1)
    }

    /// The end of the one period at `i`: "yesterday", "last week", "this May", "last 3 days",
    /// a month or a year.
    fn single(&self, i: usize) -> Option<usize> {
        let (next, third) = (self.word(i + 1), self.word(i + 2));
        match self.word(i) {
            "yesterday" | "today" => Some(i + 1),
            "this" | "last" if matches!(next, "week" | "month" | "quarter" | "year") => Some(i + 2),
            "last" if count(next).is_some_and(|n| n >= 1) && among(UNITS, third) => Some(i + 3),
            "this" | "last" if MONTHS.contains(&next) => Some(i + 2),
            _ => self.named(i),
        }
    }

    /// The end of the phrase at `i` that names a period: one, "since" one, or two months or
    /// years that are joined.
    fn phrase(&self, i: usize) -> Option<usize> {
        let two = |at: usize, joins: &str| {
            let at = self.named(at)?;
            self.named(at + 1).filter(|_| among(joins, self.word(at)))
        };
        match self.word(i) {
            "since" => self.single(i + 1),
            "from" => two(i + 1, "to"),
            "between" => two(i + 1, "and"),
            _ => two(i, "to and vs").or_else(|| self.single(i)),
        }
    }

    /// Something about time stands outside the words of `phrase`.
    fn time_beside(&self, phrase: &std::ops::Range<usize>) -> bool {
        let mut parts = Vec::new();
        let mut i = 0;
        while i < self.all.len() {
            if i == phrase.start {
                parts.push("");
                i = phrase.end;
            } else if self.grouping(i) > 0 {
                i += self.grouping(i);
            } else {
                // Also "Oct-Nov", "mid-october", "'25".
                let word = self.word(i).split(|c: char| !c.is_alphanumeric());
                parts.extend(word.filter(|p| !p.is_empty()));
                i += 1;
            }
        }
        parts.iter().enumerate().any(|(at, w)| {
            w.contains(|c: char| c.is_ascii_digit())
                || month_word(w).is_some()
                || among(TIME, w)
                || *w == "this" && parts.get(at + 1).is_some_and(|n| among(UNITS, n))
        })
    }

    /// The period of a message: one phrase, nothing else about time, no negation, and only
    /// listed words beside it.
    fn message(&self) -> Option<Period> {
        let (start, end) = (0..self.all.len()).find_map(|i| Some((i, self.phrase(i)?)))?;
        let plain = !self.negated() && !self.time_beside(&(start..end));
        if !plain || !self.opens(start) || !self.closes(end) {
            return None;
        }
        // "compare October to November" are two months, not all between them.
        let compare = self.all[..start].iter().any(|w| w == "compare");
        let phrase = self.all[start..end].iter().map(|w| match w.as_str() {
            "to" if compare => "and",
            w => w,
        });
        in_words(&phrase.collect::<Vec<_>>().join(" "), self.today)
    }
}

/// `text` with `NAME` where one of `names` stands. A name that is only about time, such as
/// "October", stays.
fn without_names(mut text: String, names: &[String]) -> String {
    let mut names: Vec<String> = names.iter().map(|n| plain(n)).collect();
    names.retain(|name| {
        name.split(|c: char| !c.is_alphabetic())
            .any(|w| w.len() > 2 && !about_time(w) && !["for", "the", "and"].contains(&w))
    });
    // "Everyday Account" before "Everyday".
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    for name in names {
        let mut from = 0;
        while let Some(at) = text[from..].find(&name).map(|at| from + at) {
            let end = at + name.len();
            let before = text[..at].chars().next_back();
            let after = text[end..].chars().next();
            if before.is_some_and(char::is_alphanumeric) || after.is_some_and(char::is_alphanumeric)
            {
                from = at + name.chars().next().map_or(1, char::len_utf8);
                continue;
            }
            text.replace_range(at..end, &format!(" {NAME} "));
            from = at;
        }
    }
    text
}

/// The period that a message names, on `today`. `names` are the user's accounts, categories
/// and shops: "October" in the shop "October Cafe" is no time.
pub(super) fn period_in(text: &str, today: &str, names: &[String]) -> Option<Period> {
    let text = without_names(plain(text), names);
    Words::new(&text, today).message()
}

/// The message has a negation: "not from Cash". `names` as in `period_in`: "No Frills" is none.
pub(super) fn negated(message: &str, names: &[String]) -> bool {
    Words::new(&without_names(plain(message), names), "").negated()
}

/// The message excludes something. `names` as in `period_in`.
pub(super) fn leaves_out(message: &str, names: &[String]) -> bool {
    // A category "Other" would take the word from "other than".
    let message = plain(message).replace("other than", "except");
    let text = without_names(message, names);
    let words = Words::new(&text, "").all.join(" ");
    let before_name = |w: &str| {
        let the = ["", "my ", "the "];
        the.iter()
            .any(|the| words.contains(&format!("{w} {the}{NAME}")))
    };
    LEFT_OUT.split(',').any(|w| has_words(&words, w))
        || set_apart(&words)
        || LEFT_OUT_BEFORE_NAME
            .split(',')
            .any(|w| has_words(&words, w) && before_name(w))
}

/// "rent aside", "take the rent out", "non-rent". "Put aside" is money saved, and "taken out
/// of my account" money spent.
fn set_apart(words: &str) -> bool {
    let all: Vec<&str> = words.split(' ').collect();
    let saved = all.iter().any(|w| among(PUT, w));
    (0..all.len()).any(|i| {
        let next = |n: usize| all.get(i + n).copied().unwrap_or("");
        match all[i] {
            "aside" => !saved,
            "take" | "taking" | "taken" => next(1) == "out" && !among("of from", next(2)),
            "non" | "non-" => next(1) == NAME,
            _ => false,
        }
    })
}

/// The message may want something else than what it names: all but that, or that beside
/// something else. `names` as in `period_in`.
pub(super) fn may_want_more(message: &str, names: &[String]) -> bool {
    let text = without_names(plain(message), names);
    let words = Words::new(&text, "").all.join(" ");
    let mut lists = [LEFT_OUT_BEFORE_NAME, TWO_WISHES].into_iter();
    lists.any(|list| list.split(',').any(|w| has_words(&words, w)))
        // A comma is a word of its own, and cuts the lists above.
        || has_words(&words, "in total , and")
        || leaves_out(message, names)
        || negated(message, names)
}

/// The message names a time. "by month", "every week" and the user's `names` don't.
pub(super) fn says_time(message: &str, names: &[String]) -> bool {
    let text = without_names(plain(message), names);
    let words = Words::new(&text, "");
    let mut i = 0;
    while i < words.all.len() {
        let grouped = words.grouping(i);
        if grouped > 0 {
            i += grouped;
            continue;
        }
        let led = among(LED, words.back(i, 1));
        let each = matches!(words.back(i, 1), "each" | "every");
        // Also "Oct-Nov".
        let mut parts = words.word(i).split(|c: char| !c.is_alphanumeric());
        if !each && parts.any(|w| among(WHEN, w) || led && (w == "may" || year_of(w).is_some())) {
            return true;
        }
        i += 1;
    }
    false
}

/// A word that names a time: "May", "month", "last".
fn about_time(word: &str) -> bool {
    month_word(word).is_some()
        || among(UNITS, word)
        || year_of(word).is_some()
        || matches!(
            word,
            "yesterday" | "today" | "last" | "this" | "next" | "past" | "previous" | "daily"
        )
        || matches!(word, "weekly" | "monthly" | "yearly" | "all" | "time")
}

/// The period of a message, else of the model's `period`.
pub(super) fn period_of(
    message: &str,
    model: Option<&str>,
    today: &str,
    names: &[String],
) -> Option<Period> {
    period_in(message, today, names).or_else(|| model.and_then(|p| period_of_model(p, today)))
}

/// `text` without its words about time: "groceries last month" is "groceries".
pub(super) fn without_time(text: &str, today: &str) -> String {
    if in_words(text, today).is_some() {
        return String::new();
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    if !words.iter().any(|w| about_time(w)) {
        return text.to_string();
    }
    let rest = words.into_iter();
    let rest = rest.filter(|w| !about_time(w) && !["the", "in", "for", "of"].contains(w));
    rest.collect::<Vec<_>>().join(" ")
}
