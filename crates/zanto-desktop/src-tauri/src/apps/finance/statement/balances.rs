//! The balances printed around the payments. Every line that looks like a start or an end
//! balance is found here. One that isn't understood keeps the file from being "checked".

use super::{amount_after, dates_in, is_amount, is_date, only_mark, parse_amount, printed};
use super::{Printed, CURRENCIES};
use zanto_core::tools::docs::parse_table::{Cell, Line};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Role {
    Start,
    End,
    /// Carried over from the page or statement before, or to the next one.
    Brought,
    Carried,
    /// "Balance as on 1 Sep 2026": its day decides.
    Dated,
    /// "Current balance", "Total amount due": the end, or that of today.
    Now,
    /// Only "Balance".
    Bare,
    /// It names a start or an end, but not clearly which.
    Unclear,
}

#[derive(Debug, Clone)]
pub(super) struct Claim {
    /// Index in `Table::lines`.
    pub(super) line: usize,
    /// Its value stands on this line.
    pub(super) value_line: usize,
    pub(super) role: Role,
    /// As printed.
    pub(super) date: Option<String>,
    /// `None`: there is a number, but it can't be read.
    pub(super) value: Option<Printed>,
    /// For the user.
    pub(super) text: String,
}

const BALANCE: &[&str] = &[
    "balance",
    "bal",
    "saldo",
    "solde",
    "kontostand",
    "الرصيد",
    "رصيد",
];
const START: &[&str] = &[
    "opening",
    "previous",
    "starting",
    "beginning",
    "start",
    "prior",
    "old",
    "last",
    "initial",
    "anterior",
    "inicial",
    "ancien",
    "الافتتاحي",
    "السابق",
];
const END: &[&str] = &[
    "closing",
    "new",
    "ending",
    "end",
    "final",
    "nouveau",
    "الختامي",
];
/// Words that change nothing about which balance it is.
const PLAIN: &[&str] = &[
    "the",
    "on",
    "as",
    "at",
    "of",
    "in",
    "to",
    "for",
    "your",
    "is",
    "a",
    "and",
    "from",
    "this",
    "account",
    "statement",
    "total",
    "ledger",
    "book",
    "page",
    "period",
    "day",
    "date",
    "amount",
    "savings",
    "checking",
    "personal",
    "card",
    "cr",
    "dr",
    "rs",
    "was",
    "by",
];
const NOW: &[&str] = &[
    "current",
    "cleared",
    "due",
    "dues",
    "outstanding",
    "owed",
    "owing",
    "payable",
    "today",
    "now",
];
/// Balances of another kind.
const OTHER: &[&str] = &[
    "minimum",
    "min",
    "average",
    "avg",
    "available",
    "daily",
    "monthly",
    "reward",
    "rewards",
    "point",
    "points",
    "pending",
    "overdraft",
    "limit",
    "required",
    "interest",
    "apr",
    "rate",
    "subject",
    "lowest",
    "highest",
    "low",
    "high",
    "pot",
    "pots",
    "transfer",
    "transfers",
    "credits",
    "uncollected",
    "fee",
];

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '/')
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect()
}

/// The first date in a label, or a day without its year: "06 Jan".
fn date_in(label: &str) -> Option<String> {
    dates_in(label).into_iter().next().or_else(|| {
        let words: Vec<&str> = label.split_whitespace().collect();
        let mut pairs = words.windows(2).map(|w| w.join(" "));
        pairs.find(|w| w.contains(char::is_alphabetic) && is_date(w))
    })
}

/// Nothing but the words of a balance, and maybe a date.
pub(super) fn is_plain(label: &str) -> bool {
    let mut rest = label.to_string();
    if let Some(date) = date_in(label) {
        rest = rest.replace(&date, " ");
    }
    role(&rest).is_some() && words(&rest).iter().all(|w| is_known(w) || is_month(w))
}

/// "Available balance at end of statement": whatever kind of balance it is, it is the last one.
pub(super) fn names_end(label: &str) -> bool {
    let words = words(label);
    let any = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
    any(BALANCE) && any(END)
}

fn is_month(word: &str) -> bool {
    is_date(&format!("1 {word} 2024")) || is_date(&format!("1 {word}"))
}

fn is_known(word: &str) -> bool {
    const CARRIED: [&str; 9] = [
        "b/f", "b/d", "bf", "c/f", "cf", "brought", "carried", "forward", "fwd",
    ];
    [BALANCE, START, END, PLAIN, NOW, &CARRIED]
        .iter()
        .any(|l| l.contains(&word))
        || CURRENCIES.contains(&word.to_uppercase().as_str())
}

/// What the label says. `None`: it isn't about the balance of the account.
pub(super) fn role(label: &str) -> Option<Role> {
    let words: Vec<String> = words(label)
        .into_iter()
        .filter(|w| !w.contains(|c: char| c.is_ascii_digit()) && !is_month(w))
        .collect();
    let any = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
    let forward = any(&["forward", "fwd"]);
    let brought = any(&["b/f", "b/d", "bf"]) || (forward && any(&["brought"]));
    let carried = any(&["c/f", "cf"]) || (forward && any(&["carried"]));
    let is_due = any(&["due", "dues"]) && any(&["amount", "total"]);
    if !(any(BALANCE) || brought || carried || is_due) || any(OTHER) {
        return None;
    }
    let start = any(START) || (forward && !carried && !brought);
    let end = any(END);
    let all_known = words.iter().all(|w| is_known(w));
    // "Opening balance of savings pot 2" starts like one. In a long sentence it says nothing.
    let starts_with = |list: &[&str]| {
        let first = words.iter().take(2).map(String::as_str);
        first.clone().any(|w| list.contains(&w)) && first.clone().any(|w| BALANCE.contains(&w))
    };
    match (brought || start, carried || end) {
        (true, true) => Some(Role::Unclear),
        (true, false) if brought => Some(Role::Brought),
        (false, true) if carried => Some(Role::Carried),
        (true, false) if all_known || starts_with(START) => Some(Role::Start),
        (false, true) if all_known || starts_with(END) => Some(Role::End),
        (false, false) if !all_known => None,
        (false, false) if any(NOW) => Some(Role::Now),
        (false, false) if date_in(label).is_some() => Some(Role::Dated),
        (false, false) if any(&["this"]) => Some(Role::End),
        (false, false) => Some(Role::Bare),
        _ if words.len() <= 8 => Some(Role::Unclear),
        _ => None,
    }
}

/// The value of a label: behind it, to its right, or below it.
fn value(
    lines: &[Line],
    i: usize,
    at: usize,
    decimals: u32,
    separator: char,
) -> Option<(usize, Option<Printed>)> {
    // "= $178.90" is one as well.
    let read = |text: &str| match parse_amount(text, decimals, separator) {
        Ok(value) => Some((value, super::mark(text))),
        Err(_) => amount_after(text.trim_start_matches(['=', ' ']), decimals, separator),
    };
    let cells = &lines[i].cells;
    let label = &cells[at];
    // Behind the last word of the label, so that "Closing balance - 5.00" is no minus.
    let lower = label.text.to_lowercase();
    let ends = [
        BALANCE,
        START,
        END,
        NOW,
        &["forward", "b/f", "c/f", "b/d", "statement", "total"],
    ];
    let end = ends.iter().flat_map(|l| l.iter());
    let end = end.filter_map(|w| Some(lower.rfind(w)? + w.len())).max();
    let rest = end.and_then(|end| label.text.get(end..)).unwrap_or("");
    let is_number = |text: &str| {
        let text = printed(text);
        text.contains(|c: char| c.is_ascii_digit())
            && !is_date(text)
            && !text.contains(|c: char| c.is_alphabetic())
    };
    if let Some(found) = amount_after(rest, decimals, separator) {
        return Some((i, Some(found)));
    }
    let right = cells[at + 1..]
        .iter()
        .filter(|c| !printed(&c.text).is_empty());
    let right: Vec<&str> = right
        .map(|c| c.text.as_str())
        .take_while(|t| read(t).is_some() || is_number(t) || only_mark(t).is_some())
        .collect();
    // "Ending balance   7   $1,865.24": the 7 counts the payments.
    let has_fraction = |t: &&&str| {
        let digits = |t: &str| t.chars().take_while(char::is_ascii_digit).count();
        t.rsplit_once(separator)
            .is_some_and(|(_, f)| digits(f) == decimals as usize)
    };
    let numbers: Vec<&&str> = right.iter().filter(|t| only_mark(t).is_none()).collect();
    if let Some(number) = numbers
        .iter()
        .copied()
        .find(|t| has_fraction(t))
        .or(numbers.first().copied())
    {
        let marked = right.iter().find_map(|t| only_mark(t));
        return Some((i, read(number).map(|(v, own)| (v, own.or(marked)))));
    }
    // "£339.63   Account balance"
    if let Some(before) = cells[..at].last().filter(|c| is_amount(&c.text)) {
        return Some((i, read(&before.text)));
    }
    let near = lines[i + 1..]
        .iter()
        .take(2)
        .filter(|l| l.page == lines[i].page);
    let below = |c: &&Cell| c.x0 <= label.x1 && c.x1 >= label.x0 && is_amount(&c.text);
    let found = near
        .enumerate()
        .find_map(|(n, l)| Some((n, l.cells.iter().find(below)?)));
    // Unless it is a box with "Statement date" and a balance in one row.
    let is_other_line =
        |l: &Line| l.cells.len() != cells.len() && l.cells.iter().any(|c| is_date(&c.text));
    found
        .filter(|(n, _)| !is_other_line(&lines[i + 1 + n]))
        .map(|(n, c)| (i + 1 + n, read(&c.text)))
}

/// Every balance that line `i` names. `own`: what stands in its balance column.
pub(super) fn claims(
    lines: &[Line],
    i: usize,
    own: &str,
    decimals: u32,
    separator: char,
) -> Vec<Claim> {
    let cells = &lines[i].cells;
    let all = cells
        .iter()
        .map(|c| c.text.trim())
        .collect::<Vec<_>>()
        .join(" ");
    let mut out: Vec<Claim> = Vec::new();
    // "Reward points summary", and below it "Opening balance".
    let is_points = |l: &Line| {
        let text = l.cells[0].text.to_lowercase();
        l.cells.len() == 1 && text.contains("points")
    };
    if lines[i.saturating_sub(2)..i].iter().any(is_points) {
        return out;
    }
    // With its own place in the balance column, the whole line is one label.
    if let Ok(balance) = parse_amount(printed(own), decimals, separator) {
        let words = cells
            .iter()
            .map(|c| c.text.trim())
            .filter(|t| !is_amount(t));
        let label = words.collect::<Vec<_>>().join(" ");
        out.extend(role(&label).map(|role| Claim {
            line: i,
            value_line: i,
            role,
            date: date_in(&label),
            value: Some((balance, super::mark(own))),
            text: super::cut(&all, 80),
        }));
        return out;
    }
    for (at, cell) in cells.iter().enumerate() {
        let Some(role) = role(&cell.text) else {
            continue;
        };
        let Some((value_line, value)) = value(lines, i, at, decimals, separator) else {
            continue;
        };
        out.push(Claim {
            line: i,
            value_line,
            role,
            date: date_in(&cell.text),
            value,
            text: super::cut(&all, 80),
        });
    }
    // "Previous balance … Current balance" in one row: both belong to the statement.
    if out.iter().any(|c| c.role == Role::Start) {
        out.iter_mut()
            .filter(|c| c.role == Role::Now)
            .for_each(|c| c.role = Role::End);
    }
    out
}

/// The payments, as far as they matter here: index of the first and last line, and their days.
pub(super) struct Around<'a> {
    pub(super) lines: (usize, usize),
    pub(super) days: (&'a str, &'a str),
}

/// The start and the end balance among the `claims`, each with its index.
pub(super) fn settle(
    claims: &[Claim],
    around: &Around,
    day: &dyn Fn(&str) -> Option<String>,
) -> (Option<usize>, Option<usize>) {
    let (first, last) = around.lines;
    let with = |role: Role| (0..claims.len()).filter(move |i| claims[*i].role == role);
    let readable = |i: &usize| claims[*i].value.is_some();
    let (oldest, newest) = (
        around.days.0.min(around.days.1),
        around.days.0.max(around.days.1),
    );
    // Pages carry balances over as well, so only the outermost ones count.
    let above = |i: &usize| claims[*i].line < first;
    let below = |i: &usize| claims[*i].line > last;
    let turned = around.days.0 > around.days.1
        || (around.days.0 == around.days.1
            && (with(Role::Brought).any(|i| below(&i)) || with(Role::Carried).any(|i| above(&i))));
    let dated = |is_start: bool| {
        // Between the payments, it is the balance of that day.
        let is_outside = |i: &usize| above(i) || below(i);
        with(Role::Dated)
            .filter(readable)
            .filter(is_outside)
            .find(|i| {
                let Some(day) = claims[*i].date.as_deref().and_then(day) else {
                    return false;
                };
                match (day.as_str() <= oldest, day.as_str() >= newest) {
                    (true, true) => above(i) == (is_start != turned),
                    (true, false) => is_start,
                    (false, true) => !is_start,
                    _ => false,
                }
            })
    };
    // The only one in the file is about the file, above or below the payments.
    let only = |role: Role| {
        let mut all = with(role);
        let one = all.next().filter(|_| all.next().is_none());
        one.filter(|i| above(i) || below(i))
    };
    let brought = match turned {
        true => with(Role::Brought).rfind(below),
        false => with(Role::Brought).find(above),
    }
    .or_else(|| only(Role::Brought));
    let carried = match turned {
        true => with(Role::Carried).find(above),
        false => with(Role::Carried).rfind(below),
    }
    .or_else(|| only(Role::Carried));
    let start = with(Role::Start)
        .find(readable)
        .or(brought)
        .or_else(|| dated(true));
    let end = with(Role::End)
        .rfind(readable)
        .or(carried)
        .or_else(|| dated(false));
    (start.filter(readable), end.filter(readable))
}
