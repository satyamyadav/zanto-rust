//! Text files as rows of cells: CSV in any usual encoding, and web pages that a bank calls
//! ".xls".

use super::limits::{MAX_CELLS, sheet_too_large};
use super::{ReadError, Rows};
use std::collections::HashMap;

pub(super) fn read(bytes: &[u8]) -> Result<Rows, ReadError> {
    let text = decode(bytes).ok_or_else(|| {
        ReadError::Damaged("This is not a table that zanto can read.".to_string())
    })?;
    let start = text.trim_start();
    if !start.starts_with('<') {
        return read_delimited(&text);
    }
    if start.to_ascii_lowercase().contains("<table") {
        return read_html(start);
    }
    Err(ReadError::Unsupported(
        "zanto can't read this kind of Excel file. Save it as .xlsx or CSV and try again."
            .to_string(),
    ))
}

/// UTF-8, UTF-16 or Windows-1252. `None`: not text.
fn decode(bytes: &[u8]) -> Option<String> {
    let zeros = |odd: usize| {
        let part = &bytes[..bytes.len().min(1000)];
        2 * part
            .iter()
            .skip(odd)
            .step_by(2)
            .filter(|b| **b == 0)
            .count()
            > part.len() / 2
    };
    let utf16 = |bytes: &[u8], read: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes.chunks_exact(2).map(|b| read([b[0], b[1]])).collect();
        String::from_utf16(&units).ok()
    };
    let text = match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8(rest.to_vec()).ok()?,
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes)?,
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes)?,
        _ if zeros(1) => utf16(bytes, u16::from_le_bytes)?,
        _ if zeros(0) => utf16(bytes, u16::from_be_bytes)?,
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => text.to_string(),
            Err(_) => bytes.iter().map(|b| windows_1252(*b)).collect(),
        },
    };
    let is_text = |c: char| !c.is_control() || matches!(c, '\n' | '\r' | '\t' | '\x0C');
    // Some banks end a file with a control character.
    let odd = text.chars().filter(|c| !is_text(*c)).count();
    (odd <= 1 && !text.contains('\0')).then_some(text)
}

fn windows_1252(byte: u8) -> char {
    const HIGH: &str = "€\u{81}‚ƒ„…†‡ˆ‰Š‹Œ\u{8d}Ž\u{8f}\u{90}‘’“”•–—˜™š›œ\u{9d}žŸ";
    match byte {
        0x80..=0x9F => HIGH.chars().nth(usize::from(byte) - 0x80).unwrap_or(' '),
        _ => char::from(byte),
    }
}

/// The separator is the one that gives the most lines the same number of cells.
fn read_delimited(text: &str) -> Result<Rows, ReadError> {
    let bytes = text.as_bytes();
    let read = |delimiter: u8| -> Result<Rows, String> {
        csv::ReaderBuilder::new()
            .delimiter(delimiter)
            .flexible(true)
            .has_headers(false)
            .from_reader(bytes)
            .records()
            .map(|r| {
                let r = r.map_err(|e| e.to_string())?;
                // The reported position is before any blank lines; count those too.
                let (line, byte) = r
                    .position()
                    .map_or((0, 0), |p| (p.line() as u32, p.byte() as usize));
                let blank = bytes[byte..]
                    .iter()
                    .take_while(|b| matches!(b, b'\n' | b'\r'))
                    .filter(|b| **b == b'\n')
                    .count();
                Ok((
                    line + blank as u32,
                    r.iter().map(|s| s.trim().to_string()).collect(),
                ))
            })
            .collect()
    };
    let score = |rows: &Rows| {
        let mut counts = HashMap::new();
        for (_, cells) in rows.iter().filter(|(_, cells)| cells.len() > 1) {
            *counts.entry(cells.len()).or_insert(0usize) += 1;
        }
        counts
            .into_iter()
            .map(|(cells, lines)| (lines, cells))
            .max()
            .unwrap_or_default()
    };
    b",;\t|"
        .iter()
        .filter_map(|d| read(*d).ok())
        .rev()
        .max_by_key(score)
        .ok_or_else(|| ReadError::Damaged("This file could not be read as a table.".to_string()))
}

/// The rows of every table of a web page. Line numbers count the rows.
fn read_html(html: &str) -> Result<Rows, ReadError> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    // Column → how many more rows a cell from above takes there.
    let mut from_above: HashMap<usize, u64> = HashMap::new();
    let mut open: Option<usize> = None;
    let mut hidden: Option<&str> = None;
    let mut cells = 0;
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        let text = &rest[..at];
        rest = &rest[at..];
        if let (Some(row), Some(column), None) = (rows.last_mut(), open, hidden) {
            row[column].push_str(text);
        }
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map_or("", |end| &rest[end + 3..]);
            continue;
        }
        let end = rest.find('>').unwrap_or(rest.len());
        let tag = rest[1..end].to_ascii_lowercase();
        rest = rest.get(end + 1..).unwrap_or("");
        let name = tag.split(|c: char| c.is_whitespace()).next().unwrap_or("");
        if let Some(until) = hidden {
            hidden = Some(until).filter(|until| *until != name);
            continue;
        }
        let times = |key: &str| -> u64 {
            let value = tag.split_once(key).map_or("", |(_, v)| v);
            let digits = value.trim_start_matches(['=', '"', '\'', ' ']);
            let end = digits
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(digits.len());
            digits[..end].parse().unwrap_or(1).clamp(1, 1000)
        };
        match name {
            "script" => hidden = Some("/script"),
            "style" => hidden = Some("/style"),
            "/td" | "/th" | "/tr" | "/table" => open = None,
            "table" | "tr" => {
                open = None;
                let done = rows.last().map_or(0, Vec::len);
                from_above.retain(|column, left| {
                    *left -= u64::from(*column >= done);
                    *left > 0 && name == "tr"
                });
                rows.push(Vec::new());
            }
            "td" | "th" => {
                let (across, down) = (times("colspan"), times("rowspan"));
                if rows.is_empty() {
                    rows.push(Vec::new());
                }
                let Some(row) = rows.last_mut() else { break };
                while let Some(left) = from_above.get_mut(&row.len()).filter(|left| **left > 0) {
                    *left -= 1;
                    row.push(String::new());
                }
                open = Some(row.len());
                for _ in 0..across {
                    from_above.insert(row.len(), down - 1);
                    row.push(String::new());
                }
                cells += across;
                if cells > MAX_CELLS {
                    return Err(sheet_too_large());
                }
            }
            "br" | "br/" | "p" | "div" => {
                if let (Some(row), Some(column)) = (rows.last_mut(), open) {
                    row[column].push(' ');
                }
            }
            _ => {}
        }
    }
    let clean = |cell: String| {
        let words: Vec<String> = entities(&cell)
            .split_whitespace()
            .map(String::from)
            .collect();
        words.join(" ")
    };
    Ok((1..)
        .zip(rows)
        .map(|(n, row)| (n, row.into_iter().map(clean).collect()))
        .collect())
}

/// `&amp;`, `&nbsp;`, `&#233;` and the like. An unknown one stays as it is.
fn entities(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.bytes().take(10).position(|b| b == b';');
        let found = end.and_then(|end| match &rest[1..end] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            "euro" => Some('€'),
            "pound" => Some('£'),
            "minus" => Some('-'),
            code => {
                let code = code.strip_prefix('#')?;
                let number = match code.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                    None => code.parse().ok()?,
                };
                char::from_u32(number)
            }
        });
        match (found, end) {
            (Some(c), Some(end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(bytes: &[u8]) -> Vec<Vec<String>> {
        read(bytes)
            .unwrap()
            .into_iter()
            .map(|(_, row)| row)
            .collect()
    }

    #[test]
    fn reads_the_usual_encodings() {
        let text = "Date,Text\n1,Café – 5 €\n";
        let utf16 = |f: fn(u16) -> [u8; 2]| text.encode_utf16().flat_map(f).collect::<Vec<u8>>();
        let windows = b"Date,Text\n1,Caf\xe9 \x96 5 \x80\n".to_vec();
        for bytes in [
            [b"\xEF\xBB\xBF", text.as_bytes()].concat(),
            text.as_bytes().to_vec(),
            [b"\xFF\xFE".to_vec(), utf16(u16::to_le_bytes)].concat(),
            [b"\xFE\xFF".to_vec(), utf16(u16::to_be_bytes)].concat(),
            utf16(u16::to_le_bytes),
            utf16(u16::to_be_bytes),
            windows,
        ] {
            assert_eq!(cells(&bytes), [["Date", "Text"], ["1", "Café – 5 €"]]);
        }
        for bad in [&b"\x01\x02\x03\x04"[..], b"a\0b,1\n"] {
            assert!(read(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_web_page_is_read_like_a_sheet() {
        let html = "<html><style>td {}</style><TABLE><tr><td colspan=\"2\">My <b>Bank</b><td>x</tr>
            <!-- <tr><td>no --><tr><th rowspan=2>Date<th>A &amp; B<br>C<th>D</tr><tr><td>E&nbsp;1<td>&#233;</tr></TABLE>";
        assert_eq!(
            cells(html.as_bytes()),
            [
                &[][..],
                &["My Bank", "", "x"],
                &["Date", "A & B C", "D"],
                &["", "E 1", "é"]
            ]
        );
        // Broken ones end somewhere.
        for bad in [
            "<table><td",
            "<table><tr></td><td>&#xFFFFFFFF;",
            "<table><!--",
            "<table><script>",
        ] {
            let _ = read(bad.as_bytes());
        }
        let wide = "<table>".to_string() + &"<td colspan=1000>".repeat(3000);
        assert_eq!(read(wide.as_bytes()).unwrap_err().code(), "too_large");
        let xml = "<?xml version=\"1.0\"?><Workbook><Row><Cell/></Row></Workbook>";
        assert_eq!(read(xml.as_bytes()).unwrap_err().code(), "unsupported");
    }
}
