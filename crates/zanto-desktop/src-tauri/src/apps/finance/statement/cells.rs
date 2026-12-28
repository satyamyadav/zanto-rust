//! What one cell or one line of text says.

use super::*;

/// "07 Jun" is none: "Jun" isn't a currency.
pub(super) fn is_amount(s: &str) -> bool {
    (parse_amount(s, 3, '.').is_ok() || parse_amount(s, 3, ',').is_ok())
        && !(s.contains(char::is_alphabetic) && is_date(s))
}

/// "-" and blank mean nothing was printed.
pub(super) fn printed(s: &str) -> &str {
    let s = s.trim();
    if s.chars().any(char::is_alphanumeric) {
        s
    } else {
        ""
    }
}

/// A money cell's value, `None` if nothing is printed.
pub(super) fn money(cell: &str, decimals: u32, separator: char) -> Result<Option<i64>, String> {
    match printed(cell) {
        "" => Ok(None),
        text => parse_amount(text, decimals, separator)
            .map(Some)
            .map_err(|e| match text.len() {
                0..=40 => e,
                _ => format!("\"{}\" is not a readable amount", cut(text, 40)),
            }),
    }
}

/// What the user owns, from a balance as printed. A card prints money owed; CR then
/// means the bank owes the user.
pub(super) fn owned((value, mark): Printed, is_card: bool) -> i64 {
    match mark {
        Some("in") if is_card => value.abs(),
        Some("out") => -value.abs(),
        _ if is_card => -value,
        _ => value,
    }
}

/// `in` or `out` if the text says CR or DR, or OD for overdrawn. "C$" is a currency.
pub(super) fn mark(text: &str) -> Option<&'static str> {
    text.replace("C$", "$")
        .split(|c: char| !c.is_alphabetic())
        .find_map(|w| match w.to_uppercase().as_str() {
            "CR" | "C" | "CREDIT" | "DEPOSIT" => Some("in"),
            "DR" | "D" | "OD" | "DEBIT" | "WITHDRAWAL" => Some("out"),
            _ => None,
        })
}

/// `in` or `out` if the text says nothing else.
pub(super) fn only_mark(text: &str) -> Option<&'static str> {
    let words = || {
        text.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
    };
    mark(text).filter(|found| words().all(|w| mark(w) == Some(found)))
}

/// The same for a column of its own, which has more to say.
pub(super) fn type_mark(text: &str) -> Option<&'static str> {
    match text.trim().to_lowercase().as_str() {
        "in" | "income" | "incoming" | "received" | "money in" | "paid in" | "transfer in"
        | "direct deposit" => Some("in"),
        "out" | "outgoing" | "purchase" | "sale" | "money out" | "paid out" | "transfer out"
        | "direct debit" | "card purchase" | "cash withdrawal" | "atm withdrawal" => Some("out"),
        _ => only_mark(text),
    }
}

/// A currency that the text names, other than `own`.
pub(super) fn other_currency(text: &str, own: &str) -> Option<String> {
    let code = text
        .split(|c: char| !c.is_ascii_alphabetic())
        .find(|w| CURRENCIES.has(w));
    let sign = || {
        let dollars = [
            ("US$", "USD"),
            ("C$", "CAD"),
            ("CA$", "CAD"),
            ("A$", "AUD"),
            ("AU$", "AUD"),
            ("HK$", "HKD"),
            ("S$", "SGD"),
            ("NZ$", "NZD"),
            ("R$", "BRL"),
        ];
        let word: String = {
            let before = text.split_once('$')?.0;
            let start = before
                .rfind(|c: char| !c.is_ascii_alphabetic())
                .map_or(0, |i| i + 1);
            before.get(start..).unwrap_or("").to_uppercase() + "$"
        };
        let named = dollars.iter().find(|(sign, _)| *sign == word).map(|d| d.1);
        // Many countries write only "$".
        let is_dollar = own.ends_with('D')
            && CURRENCIES.has(own)
            && !["AED", "KWD", "BHD", "JOD"].contains(&own);
        named.or((!is_dollar && own != "MXN").then_some("$"))
    };
    let others = [('€', "EUR"), ('£', "GBP"), ('₹', "INR")];
    code.or_else(|| {
        others
            .into_iter()
            .find(|(sign, _)| text.contains(*sign))
            .map(|o| o.1)
    })
    .or_else(sign)
    .filter(|code| *code != own)
    .map(String::from)
}

/// The currency that a line names for the whole file: "Account currency: USD", or "Currency"
/// with the code below it.
pub(super) fn stated_currency(lines: &[Line], i: usize) -> Option<&str> {
    let code = |word: &'_ str| CURRENCIES.all().find(|c| *c == word);
    let words = |c: &Cell| -> Vec<String> {
        let words = c.text.split(|c: char| !c.is_alphanumeric());
        words.filter(|w| !w.is_empty()).map(String::from).collect()
    };
    let all: Vec<String> = lines[i].cells.iter().flat_map(words).collect();
    let after = all.iter().position(|w| w.eq_ignore_ascii_case("currency"));
    let amounts_in = all.windows(2).position(|w| w[0].eq_ignore_ascii_case("in"));
    let is_about_amounts = all.iter().any(|w| w.eq_ignore_ascii_case("amounts"));
    if let Some(found) = after
        .and_then(|at| {
            all[at + 1..]
                .iter()
                .find(|w| !["is", "code", "of", "account"].contains(&w.to_lowercase().as_str()))
        })
        .and_then(|w| code(w))
        .or_else(|| code(&all[amounts_in.filter(|_| is_about_amounts)? + 1]))
    {
        return Some(found);
    }
    let label = lines[i]
        .cells
        .iter()
        .find(|c| c.text.trim().to_lowercase().ends_with("currency"))?;
    let below = lines.get(i + 1).filter(|l| l.page == lines[i].page)?;
    let below = below
        .cells
        .iter()
        .find(|c| c.x0 <= label.x1 && c.x1 >= label.x0)?;
    code(below.text.trim())
}

/// No more of a cell than a message or a list can show.
pub(super) fn cut(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_string(),
    }
}

/// An amount as printed, and if it says CR or DR.
pub(super) type Printed = (i64, Option<&'static str>);

/// An amount at the end of a label, like "Opening balance on 1 Dec: AED 45,000.00 CR".
pub(super) fn amount_after(text: &str, decimals: u32, separator: char) -> Option<Printed> {
    // "Closing balance - 5.00" is no minus, "Closing balance -5.00" is one.
    let text = text.trim().trim_start_matches([':', ' ']);
    let text = text.strip_prefix("- ").unwrap_or(text).trim();
    let words: Vec<&str> = text.split_whitespace().collect();
    // The 5 of "as of 05 Oct" is no amount.
    let is_day = words.windows(2).any(|w| is_date(&w.join(" ")));
    if let Some(v) = parse_amount(text, decimals, separator)
        .ok()
        .filter(|_| !is_day)
    {
        return Some((v, mark(text)));
    }
    let i = words
        .iter()
        .rposition(|w| w.contains(|c: char| c.is_ascii_digit()))?;
    // Only a number with decimals: "as of 1 Dec 2026" is not an amount.
    let fraction = words[i]
        .rsplit_once(separator)?
        .1
        .chars()
        .filter(char::is_ascii_digit)
        .count();
    let amount = words[i..].join(" ");
    let value = parse_amount(&amount, decimals, separator).ok()?;
    (decimals > 0 && fraction == decimals as usize).then(|| (value, mark(&amount)))
}

pub(super) fn cell<'a>(cells: &'a [String], column: Option<&usize>) -> &'a str {
    column.and_then(|i| cells.get(*i)).map_or("", |s| s.trim())
}

/// Short enough for a message.
pub(super) fn text_of(line: &Line) -> String {
    cut(&full_text(line), 80)
}

pub(super) fn full_text(line: &Line) -> String {
    let cells: Vec<&str> = line.cells.iter().map(|c| c.text.trim()).collect();
    cells.join(" ").trim().to_string()
}

/// 2 in "6.11" or "6.11-", which is a date in other places.
pub(super) fn fraction_len(text: &str, separator: char) -> usize {
    let text = text.trim_matches(|c: char| !c.is_ascii_digit());
    let fraction = text.rsplit_once(separator).map_or("", |(_, f)| f);
    if text.matches(['.', ',', '/', '-']).count() == 1 {
        fraction.len()
    } else {
        0
    }
}

/// "1 line", "3 lines".
pub(super) fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}
