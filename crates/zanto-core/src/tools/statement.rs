//! Whether a file holds finance data. In doubt it does: the chat then loses the web and
//! command tools, which costs less than a bank statement that leaves the computer.

use super::docs::read_document;
use std::path::Path;

/// Words between a day and an amount that still belong together.
const NEAR: usize = 30;

/// A file with a day and an amount close to each other, whatever its kind. A file that can't
/// be read counts too.
// shortcut: also says yes to a note with a date and a price, and no to amounts without
// decimals or a currency (a yen statement as plain text); use the statement reader of the
// desktop app if that matters.
pub fn is_statement(path: &Path) -> bool {
    let kind = path.extension().unwrap_or_default().to_string_lossy();
    // A picture has no text that a tool could read.
    let picture = [
        "png", "jpg", "jpeg", "webp", "gif", "bmp", "tiff", "tif", "heic",
    ];
    if picture.contains(&kind.to_ascii_lowercase().as_str()) {
        return false;
    }
    read_document::read(path).map_or(true, |text| day_near_amount(&text))
}

fn day_near_amount(text: &str) -> bool {
    let words = words(text);
    let (mut day, mut amount) = (None, None);
    for (i, word) in words.iter().enumerate() {
        let beside = |j: usize| words.get(j).map_or("", String::as_str);
        let before = i.checked_sub(1).map_or("", beside);
        if is_day(word, before, beside(i + 1)) {
            day = Some(i);
        } else if is_amount(word, before, beside(i + 1)) {
            amount = Some(i);
        }
        if let (Some(a), Some(b)) = (day, amount)
            && a.abs_diff(b) <= NEAR
        {
            return true;
        }
    }
    false
}

/// The words in lower case, without the tags of a web page or a bank's XML.
fn words(text: &str) -> Vec<String> {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        let (before, tag) = rest.split_at(at);
        plain.push_str(before);
        plain.push(' ');
        let opens = tag[1..].starts_with(|c: char| c.is_ascii_alphabetic() || "/!?".contains(c));
        rest = match tag.find('>').filter(|_| opens) {
            Some(end) => &tag[end + 1..],
            None => &tag[1..],
        };
    }
    plain.push_str(rest);
    let plain = plain.replace("&nbsp;", " ").to_lowercase();
    let mut out = Vec::new();
    for part in plain.split(|c: char| c.is_whitespace() || "|;\"'=*`()[]{}".contains(c)) {
        // A comma between columns, not the one before two decimals.
        let mut start = 0;
        for (i, _) in part.match_indices(',') {
            let after = &part.as_bytes()[i + 1..];
            let decimals = after.len() >= 2
                && after[..2].iter().all(u8::is_ascii_digit)
                && !after
                    .get(2)
                    .is_some_and(|b| b.is_ascii_digit() || *b == b'.');
            let grouped = after.len() >= 3 && after[..3].iter().all(u8::is_ascii_digit);
            if !decimals && !grouped {
                out.push(part[start..i].to_string());
                start = i + 1;
            }
        }
        out.push(part[start..].to_string());
    }
    out.retain(|w| !w.is_empty());
    out
}

fn is_month(word: &str) -> bool {
    const MONTHS: &str = "january february march april may june july august september october \
        november december januar februar märz mai juni juli oktober dezember janvier février \
        mars avril juin juillet août septembre octobre novembre décembre enero febrero marzo \
        abril mayo junio julio agosto septiembre octubre noviembre diciembre";
    const SHORT: &str = "jan feb mar apr may jun jul aug sep sept oct nov dec mär mrz okt dez";
    let word = word.trim_end_matches('.');
    MONTHS
        .split_whitespace()
        .chain(SHORT.split_whitespace())
        .any(|m| m == word)
}

/// 3, 3., 3rd or 2026.
fn is_number_of_a_day(word: &str) -> bool {
    let digits = word.trim_end_matches(['.', ',', 's', 't', 'n', 'd', 'r', 'h']);
    matches!(digits.len(), 1 | 2 | 4) && digits.bytes().all(|b| b.is_ascii_digit())
}

fn is_day(word: &str, before: &str, after: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric());
    if is_month(word) {
        return is_number_of_a_day(before) || is_number_of_a_day(after);
    }
    let parts: Vec<&str> = word.split(['-', '/', '.']).collect();
    let number = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    match parts.as_slice() {
        // 20261103 and 20261103120000, as in OFX files.
        [one] => {
            let day = one.get(..8).filter(|d| number(d));
            day.is_some_and(|d| {
                (d.starts_with("19") || d.starts_with("20"))
                    && ("01"..="12").contains(&&d[4..6])
                    && ("01"..="31").contains(&&d[6..8])
            })
        }
        // 03/10
        [a, b] => word.contains('/') && [a, b].iter().all(|p| number(p) && p.len() <= 2),
        // 2026-10-03, 3.10.26, 03-oct-2026. Also 2026-10-03T12:00.
        [a, b, c, ..] => {
            let c = c.split('t').next().unwrap_or(c);
            number(a) && (number(b) || is_month(b)) && number(c)
        }
        [] => false,
    }
}

/// 4.50, -4,50, $5, 5 EUR or -20.
fn is_amount(word: &str, before: &str, after: &str) -> bool {
    const CURRENCIES: [&str; 15] = [
        "$", "€", "£", "¥", "₹", "usd", "eur", "gbp", "chf", "inr", "aed", "jpy", "cad", "aud",
        "rs",
    ];
    let marked = CURRENCIES
        .iter()
        .any(|c| word.starts_with(c) || word.ends_with(c) || before == *c || after == *c);
    let number = word.trim_matches(|c: char| !c.is_ascii_digit() && c != '-');
    let digits = number.trim_start_matches('-');
    if digits.is_empty()
        || !digits
            .bytes()
            .all(|b| b.is_ascii_digit() || b".,".contains(&b))
    {
        return false;
    }
    let decimals = digits
        .rsplit_once(['.', ','])
        .is_some_and(|(_, d)| matches!(d.len(), 1 | 2));
    marked || decimals || (number.starts_with('-') && word.starts_with('-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_near_an_amount_is_finance_data_in_any_kind_of_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            is_statement(&path)
        };
        for (name, text) in [
            ("a.csv", "Date,Name,Amount\n2026-10-03,Tea,-4.50\n"),
            ("b.csv", "Day;Text;Out\n3 Oct;Tea;4,50\n"),
            ("one.txt", "13.11.2026 Corner Bakery 4,50 EUR"),
            (
                "bank.md",
                "| Date | Payee | Amount |\n|---|---|---|\n| 2026-11-13 | Tea | -5.00 |\n",
            ),
            (
                "bank.html",
                "<table><tr><td>13/11/2026</td><td class=\"a b\">Tea</td><td>&nbsp;5.00</td></tr></table>",
            ),
            (
                "bank.xls",
                "<html><tr><td>November 13, 2026</td><td>$5</td></tr></html>",
            ),
            (
                "bank.ofx",
                "<STMTTRN><DTPOSTED>20261113120000<TRNAMT>-5.00<NAME>Tea</STMTTRN>",
            ),
            ("us.csv", "11/13/2026,Rent,\"1,450\",-1450\n"),
            ("broken.pdf", "%PDF-1.4 broken"),
            ("broken.docx", "not a zip"),
        ] {
            assert!(file(name, text), "{name}");
        }
        for (name, text) in [
            ("list.txt", "Shopping list\nTea\nCake\n"),
            ("price.txt", "Tea 2.50\nCake 3.00\n"),
            (
                "dates.md",
                "# Plan\nMeet on 3 May. You may market it in march.\n",
            ),
            ("photo.png", "x"),
        ] {
            assert!(!file(name, text), "{name}");
        }
    }
}
