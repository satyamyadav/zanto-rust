//! Exact money and dates. Money is an `i64` in the currency's smallest unit;
//! anything unreadable is an error, never 0.

use serde_json::Value;

/// Largest amount kept. An `f64` holds any 15 digits exactly, so an amount
/// survives the trip to the screen and back.
const MAX_MINOR: i64 = 999_999_999_999_999;

const SYMBOLS: &str = "$€£¥₹₩₫₺₽₪฿₱₦₴₸";

/// `" aed "` → `"AED"`. Three letters; the code itself is not looked up.
pub(super) fn currency_code(s: &str) -> Result<String, String> {
    let code = s.trim().to_uppercase();
    if code.len() == 3 && code.chars().all(|c| c.is_ascii_uppercase()) {
        Ok(code)
    } else {
        Err(format!("\"{s}\" is not a currency code like USD"))
    }
}

/// Decimal places of a currency (ISO 4217).
pub(super) fn decimals(currency: &str) -> u32 {
    match currency {
        "BIF" | "CLP" | "DJF" | "GNF" | "ISK" | "JPY" | "KMF" | "KRW" | "PYG" | "RWF" | "UGX"
        | "UYI" | "VND" | "VUV" | "XAF" | "XOF" | "XPF" => 0,
        "BHD" | "IQD" | "JOD" | "KWD" | "LYD" | "OMR" | "TND" => 3,
        _ => 2,
    }
}

/// For the screen and the AI only. Never calculate with the result.
pub(super) fn to_major(minor: i64, decimals: u32) -> f64 {
    minor as f64 / 10f64.powi(decimals as i32)
}

/// Exact, for a file: 1050 → "10.50".
pub(super) fn plain_amount(minor: i64, decimals: u32) -> String {
    let unit = 10i64.pow(decimals);
    match decimals {
        0 => minor.to_string(),
        d => format!(
            "{}.{:0width$}",
            minor / unit,
            minor % unit,
            width = d as usize
        ),
    }
}

/// Read an amount from JSON: a number, or text whose separators are clear.
pub(super) fn amount_from_json(v: &Value, decimals: u32) -> Result<i64, String> {
    match v {
        Value::Number(n) => {
            let s = n.to_string();
            parse_amount(s.strip_suffix(".0").unwrap_or(&s), decimals, '.')
        }
        Value::String(s) => {
            let separator = decimal_separator(&[s], decimals)?.ok_or_else(|| {
                format!("in \"{s}\" it is unclear if \",\" or \".\" marks the decimals")
            })?;
            parse_amount(s, decimals, separator)
        }
        _ => Err("the amount is missing".to_string()),
    }
}

/// Decide the decimal separator once for a whole column; `None` if both fit and give
/// different amounts. Unreadable cells are ignored here; the caller reports them.
pub(super) fn decimal_separator(values: &[&str], decimals: u32) -> Result<Option<char>, String> {
    let reads: Vec<_> = values
        .iter()
        .map(|s| {
            (
                parse_amount(s, decimals, '.').ok(),
                parse_amount(s, decimals, ',').ok(),
            )
        })
        .filter(|(dot, comma)| dot.is_some() || comma.is_some())
        .collect();
    if reads.iter().all(|(dot, comma)| dot == comma) {
        return Ok(Some('.'));
    }
    let dot_fits = reads.iter().all(|(dot, _)| dot.is_some());
    let comma_fits = reads.iter().all(|(_, comma)| comma.is_some());
    match (dot_fits, comma_fits) {
        (true, false) => Ok(Some('.')),
        (false, true) => Ok(Some(',')),
        (true, true) => Ok(None),
        (false, false) => Err("the amounts mix two number styles".to_string()),
    }
}

/// Parse one signed amount. Money out is negative: `-5`, `5-`, `(5)`, `$-5`, `5 Dr`.
pub(super) fn parse_amount(s: &str, decimals: u32, decimal: char) -> Result<i64, String> {
    let bad = || format!("\"{}\" is not a readable amount", s.trim());
    // "1,234.00(Dr)"
    let plain = s.trim_end().strip_suffix(')').and_then(|t| {
        let (number, mark) = t.rsplit_once('(')?;
        ["CR", "DR"]
            .contains(&mark.trim().to_uppercase().as_str())
            .then(|| format!("{number} {mark}"))
    });
    let s = plain.as_deref().unwrap_or(s);
    let first = s.find(|c: char| c.is_ascii_digit()).ok_or_else(bad)?;
    let last = s.rfind(|c: char| c.is_ascii_digit()).ok_or_else(bad)?;
    let (mut before, body, after) = (&s[..first], &s[first..=last], &s[last + 1..]);

    // ".50" has no digit before the separator; in "Rs.50" the dot belongs to "Rs".
    let mut bare_fraction = false;
    if let Some(rest) = before.strip_suffix(decimal) {
        if !rest.ends_with(|c: char| c.is_alphabetic()) {
            before = rest;
            bare_fraction = true;
        }
    }

    // "$20.11 ⧫" can be paid over time. Other signs can say that it isn't paid at all.
    let after = after.trim_end_matches('⧫');

    // Around the digits only signs, brackets, a currency and CR/DR may appear.
    let (mut minus, mut open, mut close, mut plus) = (0, 0, 0, 0);
    let (mut credit, mut debit) = (false, false);
    for (part, is_before) in [(before, true), (after, false)] {
        let mut word = String::new();
        for c in part.chars().chain([' ']) {
            if c.is_alphabetic() {
                word.push(c.to_ascii_uppercase());
                continue;
            }
            match word.as_str() {
                "CR" => credit = true,
                "DR" => debit = true,
                w if w.chars().count() > 3 => return Err(bad()),
                _ => {}
            }
            let after_word = !word.is_empty();
            word.clear();
            match c {
                '-' | '−' => minus += 1,
                '+' => plus += 1,
                '(' if is_before => open += 1,
                ')' if !is_before => close += 1,
                '.' if after_word => {}
                c if c.is_whitespace() || SYMBOLS.contains(c) => {}
                _ => return Err(bad()),
            }
        }
    }
    let marks = minus + open;
    if open != close || marks + plus > 1 || (credit && (debit || marks > 0)) || (debit && plus > 0)
    {
        return Err(bad());
    }

    let (whole, fraction) = if bare_fraction {
        ("0", body)
    } else {
        body.split_once(decimal).unwrap_or((body, ""))
    };
    // Some banks print 8.75000. Three digits could be thousands.
    let fraction = match fraction.len() {
        4.. => fraction.trim_end_matches('0'),
        _ => fraction,
    };
    if fraction.len() > decimals as usize {
        return Err(format!(
            "\"{}\" has too many digits after the decimal sign",
            s.trim()
        ));
    }
    let groups: Vec<&str> = whole
        .split(|c: char| {
            c.is_whitespace() || c == '\'' || c == '’' || (c != decimal && (c == ',' || c == '.'))
        })
        .collect();
    // 1,234,567 and the Indian 12,34,567: the last group always has three digits. In 0.500 the
    // dot can't stand between thousands.
    let grouped = groups.len() == 1
        || (groups[0].len() <= 3
            && !groups[0].starts_with('0')
            && groups[groups.len() - 1].len() == 3
            && groups[1..].iter().all(|g| g.len() == 2 || g.len() == 3));
    let digits = format!(
        "{}{fraction:0<width$}",
        groups.concat(),
        width = decimals as usize
    );
    if !grouped || groups[0].is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return Err(bad());
    }
    let minor = digits
        .parse::<i64>()
        .ok()
        .filter(|m| *m <= MAX_MINOR)
        .ok_or_else(|| format!("\"{}\" is too large", s.trim()))?;
    Ok(if marks > 0 || debit { -minor } else { minor })
}

/// Accept only a real calendar date written `YYYY-MM-DD`.
pub(super) fn valid_date(s: &str) -> Result<String, String> {
    let s = s.trim();
    match parse_date(s, true) {
        Some(d) if d == s => Ok(d),
        _ => Err(format!("\"{s}\" is not a valid date (use YYYY-MM-DD)")),
    }
}

/// 12 for "dec" and "december".
pub(super) fn month_named(word: &str) -> Option<u32> {
    let at = "janfebmaraprmayjunjulaugsepoctnovdec".find(word.get(..3)?)?;
    (at % 3 == 0).then_some(at as u32 / 3 + 1)
}

/// Parse a statement date into `YYYY-MM-DD`. A time after the date is ignored.
/// Dates without a year are not read.
pub(super) fn parse_date(s: &str, day_first: bool) -> Option<String> {
    let s = match s.find(':') {
        Some(i) => s[..i]
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .trim_end_matches(['T', ' ']),
        None => s,
    };
    // "11/02/26*" is the day it was booked.
    let s = s.trim_end().trim_end_matches('*');
    let mut parts: Vec<String> = Vec::new();
    let mut previous = ' ';
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            let joins =
                previous.is_ascii_alphanumeric() && previous.is_ascii_digit() == c.is_ascii_digit();
            // "2nd Oct"
            let is_ordinal = |p: &String| ["st", "nd", "rd", "th"].contains(&p.as_str());
            if !joins && parts.len() > 1 && parts.last().is_some_and(is_ordinal) {
                parts.pop();
            }
            match parts.last_mut() {
                Some(p) if joins => p.push(c.to_ascii_lowercase()),
                _ => parts.push(c.to_ascii_lowercase().to_string()),
            }
            if parts.len() > 3 {
                return None;
            }
        } else if !matches!(c, '-' | '/' | '.' | ',' | ' ') {
            return None;
        }
        previous = c;
    }
    let [a, b, c] = parts.as_slice() else {
        return None;
    };
    let named = |p: &str| p.starts_with(|c: char| c.is_ascii_alphabetic());
    // "1,012.15" is an amount.
    if [a, b, c].iter().any(|p| p.len() == 3 && !named(p)) {
        return None;
    }
    let (y, m, d) = if a.len() == 4 && !named(a) {
        (a, b, c)
    } else if named(a) || (!named(b) && !day_first) {
        (c, a, b)
    } else {
        (c, b, a)
    };
    let month: u32 = if named(m) {
        month_named(m)?
    } else {
        m.parse().ok()?
    };
    let year: i64 = match y.len() {
        2 => 2000 + y.parse::<i64>().ok()?,
        4 => y.parse().ok()?,
        _ => return None,
    };
    let day: u32 = d.parse().ok()?;
    let real = (1900..=2100).contains(&year)
        && (1..=12).contains(&month)
        && (1..=days_in_month(year, month)).contains(&day);
    real.then(|| format!("{year:04}-{month:02}-{day:02}"))
}

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400; // [0, 399]
    let mp = (m + 9) % 12; // Mar = 0 .. Feb = 11
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Parse a `YYYY-MM-DD` date into a day ordinal, or None if malformed.
pub(super) fn date_ordinal(date: &str) -> Option<i64> {
    let mut parts = date.split('-').map(|p| p.parse::<i64>().ok());
    Some(days_from_civil(
        parts.next()??,
        parts.next()??,
        parts.next()??,
    ))
}

/// Days in a civil month (leap-year aware).
pub(super) fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// The `n` months ending at `end` (inclusive), oldest → newest, as `YYYY-MM`.
pub(super) fn last_n_months(end: &str, n: usize) -> Vec<String> {
    // Parse "YYYY-MM"; fall back to a single-element series on malformed input.
    let (year, month) = match (
        end.get(..4).and_then(|s| s.parse::<i32>().ok()),
        end.get(5..7).and_then(|s| s.parse::<u32>().ok()),
    ) {
        (Some(y), Some(m)) if (1..=12).contains(&m) => (y, m),
        _ => return vec![end.to_string()],
    };
    // Walk back from the end month.
    let mut out: Vec<String> = Vec::with_capacity(n);
    let mut y = year;
    let mut m = month as i32;
    for _ in 0..n {
        out.push(format!("{y:04}-{m:02}"));
        m -= 1;
        if m == 0 {
            m = 12;
            y -= 1;
        }
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_every_accepted_style() {
        for (text, minor) in [
            ("1,234,567.00", 123456700),
            ("1,234,567", 123456700),
            ("12,34,567.00", 123456700),
            ("1.234,50", 123450),
            ("1.234.567,89", 123456789),
            ("1 234,50", 123450),
            ("3,50", 350),
            ("1,234", 123400),
            ("1.234", 123400),
            ("(12.50)", -1250),
            ("12.50-", -1250),
            ("-12.50", -1250),
            ("−12.50", -1250),
            ("$-12.50", -1250),
            ("-$12.50", -1250),
            ("+12.50", 1250),
            ("12.50 CR", 1250),
            ("12.50 Dr", -1250),
            ("12.50DR", -1250),
            ("$12.50 ⧫", 1250),
            ("AED 12.5", 1250),
            ("Rs.50", 5000),
            ("₹ .50", 50),
            ("0.00", 0),
        ] {
            assert_eq!(amount_from_json(&json!(text), 2), Ok(minor), "{text}");
        }
        assert_eq!(amount_from_json(&json!(12.5), 2), Ok(1250));
        assert_eq!(amount_from_json(&json!(-650), 2), Ok(-65000));
        assert_eq!(amount_from_json(&json!(1200.0), 0), Ok(1200)); // a whole f64 in yen
        assert_eq!(amount_from_json(&json!(1.234), 3), Ok(1234));
    }

    #[test]
    fn unreadable_amounts_are_errors_not_zero() {
        for text in [
            "",
            "abc",
            "n/a",
            "-",
            "12%",
            "12.5.0",
            "1,23",
            "1,2345",
            "12.505",
            "(12.50",
            "(-5)",
            "-5 CR",
            "12.50*",
            "--5",
            "Page 3 of 9",
            "2026-12-01",
            "99999999999999999999",
        ] {
            let got = parse_amount(text, 2, '.');
            assert!(got.is_err(), "{text:?} gave {got:?}");
        }
        assert!(amount_from_json(&json!(null), 2).is_err());
        assert!(amount_from_json(&json!(12.505), 2).is_err());
        assert!(amount_from_json(&json!("1200.50"), 0).is_err());
    }

    #[test]
    fn separator_is_decided_by_the_whole_column() {
        // Alone, "1.234" dinar could be 1.234 or 1234; its neighbour settles it.
        assert_eq!(decimal_separator(&["1.234"], 3), Ok(None));
        assert!(amount_from_json(&json!("1.234"), 3).is_err());
        assert_eq!(decimal_separator(&["1.234", "10.5"], 3), Ok(Some('.')));
        assert_eq!(decimal_separator(&["1.234", "10,5"], 3), Ok(Some(',')));
        assert_eq!(
            decimal_separator(&["1,234", "10.50", "n/a", ""], 2),
            Ok(Some('.'))
        );
        assert!(decimal_separator(&["10,50", "10.50"], 2).is_err());
    }

    #[test]
    fn amounts_survive_a_round_trip_through_the_screen() {
        for decimals in [0, 2, 3] {
            for minor in [0, 1, 7, 10, 99, 1005, 123_456_789, MAX_MINOR, -MAX_MINOR] {
                assert_eq!(
                    amount_from_json(&json!(to_major(minor, decimals)), decimals),
                    Ok(minor)
                );
            }
        }
    }

    #[test]
    fn dates() {
        for text in [
            "2026-12-01",
            "01/12/2026",
            "1.12.26",
            "01 Dec 2026",
            "01-DEC-26",
            "01DEC2026",
            "December 1, 2026",
            "2026/12/01",
            "2026-12-01T00:00:00",
            "2026-12-01 10:30",
            "1st Dec 2026",
            "December 1st, 2026",
            "01/12/26*",
        ] {
            assert_eq!(
                parse_date(text, true).as_deref(),
                Some("2026-12-01"),
                "{text}"
            );
        }
        assert_eq!(
            parse_date("12/01/2026", false).as_deref(),
            Some("2026-12-01")
        );
        for text in [
            "",
            "x",
            "31/02/2026",
            "2026-13-01",
            "03 DEC",
            "20261201",
            "1/2/3/4",
            "1,012.15",
        ] {
            assert_eq!(parse_date(text, true), None, "{text}");
        }
        assert!(valid_date("2024-02-29").is_ok());
        for text in ["2026-02-29", "2026-2-9", "01/12/2026", ""] {
            assert!(valid_date(text).is_err(), "{text}");
        }
    }
}
