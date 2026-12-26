//! A file with a table in it (PDF, CSV/TSV, spreadsheet) as plain lines of cells.
//! Nothing is interpreted: the header can be on any line, and the caller finds it.

use super::pdf_table::read_pdf;
use std::fmt;
use std::io::Cursor;
use std::path::Path;

/// Larger files are refused before they are read.
pub const MAX_BYTES: u64 = 50 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub text: String,
    /// Left and right edge on a PDF page. In other files, both are the column number.
    pub x0: f64,
    pub x1: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// The PDF page, else 1.
    pub page: u32,
    /// Line on the page, or in the file, from 1.
    pub number: u32,
    /// Distance from the top of the page, and letter height. In other files: the line
    /// number and 1.
    pub y: f64,
    pub size: f64,
    pub cells: Vec<Cell>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub lines: Vec<Line>,
    pub is_pdf: bool,
    /// The file stores real numbers, so "." always marks the decimals.
    pub typed_numbers: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ReadError {
    PasswordNeeded,
    WrongPassword,
    /// These pages hold no text.
    NoText(Vec<u32>),
    TooLarge(String),
    Unsupported(String),
    Damaged(String),
}

impl ReadError {
    /// A fixed word per kind, safe to print or log.
    pub fn code(&self) -> &'static str {
        match self {
            Self::PasswordNeeded => "password_needed",
            Self::WrongPassword => "wrong_password",
            Self::NoText(_) => "no_text",
            Self::TooLarge(_) => "too_large",
            Self::Unsupported(_) => "unsupported",
            Self::Damaged(_) => "damaged",
        }
    }
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PasswordNeeded => write!(f, "this file needs a password"),
            Self::WrongPassword => write!(f, "the password is not correct"),
            Self::NoText(pages) => {
                let pages: Vec<String> = pages.iter().map(u32::to_string).collect();
                write!(
                    f,
                    "no text on page {}: scans are not supported yet",
                    pages.join(", ")
                )
            }
            Self::TooLarge(s) | Self::Unsupported(s) | Self::Damaged(s) => write!(f, "{s}"),
        }
    }
}

/// Read a whole file, never a part of it. `name` only gives the file type.
pub fn read_table(name: &str, bytes: &[u8], password: Option<&str>) -> Result<Table, ReadError> {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if bytes.len() as u64 > MAX_BYTES {
        return Err(ReadError::TooLarge(
            "the file is larger than 50 MB".to_string(),
        ));
    }
    let (rows, typed_numbers) = match ext.as_str() {
        "pdf" => {
            return Ok(Table {
                lines: read_pdf(bytes, password)?,
                is_pdf: true,
                typed_numbers: false,
            });
        }
        "csv" | "tsv" | "txt" => (read_delimited(bytes)?, false),
        "xlsx" | "xls" | "xlsm" | "xlsb" | "ods" => read_spreadsheet(bytes)?,
        _ => {
            return Err(ReadError::Unsupported(format!(
                "\".{ext}\" files can't be read (use PDF, CSV, TSV, Excel or ODS)"
            )));
        }
    };
    let lines = rows
        .into_iter()
        .filter(|(_, cells)| cells.iter().any(|c| !c.is_empty()))
        .map(|(number, cells)| Line {
            page: 1,
            number,
            y: number as f64,
            size: 1.0,
            cells: cells
                .into_iter()
                .enumerate()
                .map(|(i, text)| Cell {
                    text,
                    x0: i as f64,
                    x1: i as f64,
                })
                .collect(),
        })
        .collect::<Vec<_>>();
    if lines.is_empty() {
        return Err(ReadError::Damaged("the file is empty".to_string()));
    }
    Ok(Table {
        lines,
        is_pdf: false,
        typed_numbers,
    })
}

/// Line number and cells.
type Rows = Vec<(u32, Vec<String>)>;

/// The separator is the one that gives the most lines the same number of cells.
fn read_delimited(bytes: &[u8]) -> Result<Rows, ReadError> {
    std::str::from_utf8(bytes).map_err(|_| {
        ReadError::Unsupported(
            "the file is not UTF-8 text; save it as UTF-8 and try again".to_string(),
        )
    })?;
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
        let mut counts = std::collections::HashMap::new();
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
        .ok_or_else(|| ReadError::Damaged("the file could not be read as a table".to_string()))
}

/// The first sheet that isn't empty, and whether it holds real numbers.
fn read_spreadsheet(bytes: &[u8]) -> Result<(Rows, bool), ReadError> {
    use calamine::{Data, Reader};
    let mut book = calamine::open_workbook_auto_from_rs(Cursor::new(bytes)).map_err(|e| {
        let e = e.to_string();
        if e.contains("password") {
            ReadError::Unsupported("remove the password from this spreadsheet first".to_string())
        } else {
            ReadError::Damaged(format!("the spreadsheet could not be read: {e}"))
        }
    })?;
    let sheet = book
        .worksheets()
        .into_iter()
        .map(|(_, range)| range)
        .find(|range| !range.is_empty())
        .ok_or_else(|| ReadError::Damaged("the spreadsheet is empty".to_string()))?;
    let first = sheet.start().map_or(0, |(row, _)| row);
    let typed = sheet
        .used_cells()
        .any(|(_, _, c)| matches!(c, Data::Float(_)));
    let rows = sheet
        .rows()
        .enumerate()
        .map(|(i, row)| {
            (
                first + i as u32 + 1,
                row.iter().map(cell_to_string).collect(),
            )
        })
        .collect();
    Ok((rows, typed))
}

/// Render a spreadsheet cell to a trimmed string. Date-typed cells are emitted as
/// `YYYY-MM-DD` rather than their raw Excel serial number (`45810`) — otherwise
/// every date-derived feature breaks for XLSX imports (review H1).
fn cell_to_string(c: &calamine::Data) -> String {
    use calamine::Data;
    match c {
        Data::DateTime(dt) => {
            excel_serial_to_ymd(dt.as_f64()).unwrap_or_else(|| dt.as_f64().to_string())
        }
        // ISO datetime (ODS) — keep just the date part.
        Data::DateTimeIso(s) => s.split('T').next().unwrap_or(s).trim().to_string(),
        // A computed balance can be stored as 84782.49999999999.
        Data::Float(f) => {
            let s = format!("{f:.6}");
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        }
        other => other.to_string().trim().to_string(),
    }
}
/// Convert an Excel/ODS date serial to `YYYY-MM-DD`. Excel counts days from the
/// 1899-12-30 epoch (the offset that already absorbs the fictional 1900-02-29
/// leap-day bug for any real statement date). Returns None for non-positive serials.
fn excel_serial_to_ymd(serial: f64) -> Option<String> {
    if !serial.is_finite() || serial < 1.0 {
        return None;
    }
    // Days since the Unix epoch: Excel serial 25569 == 1970-01-01.
    let days = serial.floor() as i64 - 25569;
    let (y, m, d) = civil_from_days(days);
    Some(format!("{y:04}-{m:02}-{d:02}"))
}

/// Civil date (year, month, day) from a day count since 1970-01-01
/// (Howard Hinnant's algorithm — the inverse of `days_from_civil`).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = (if z >= 0 { z } else { z - 146096 }) / 146097;
    let doe = z - era * 146097; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365; // [0, 399]
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32; // [1, 12]
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(name: &str, text: &str) -> Vec<Vec<String>> {
        let table = read_table(name, text.as_bytes(), None).unwrap();
        table
            .lines
            .into_iter()
            .map(|l| l.cells.into_iter().map(|c| c.text).collect())
            .collect()
    }

    #[test]
    fn keeps_every_line_and_its_number() {
        let text = "My Bank\n\nDate,Description,Amount\n2026-06-01,\"Cafe, Dubai\",-12.50\n";
        assert_eq!(
            cells("s.csv", text),
            [
                vec!["My Bank"],
                vec!["Date", "Description", "Amount"],
                vec!["2026-06-01", "Cafe, Dubai", "-12.50"]
            ]
        );
        let table = read_table("s.csv", text.as_bytes(), None).unwrap();
        assert_eq!(
            table.lines.iter().map(|l| l.number).collect::<Vec<_>>(),
            [1, 3, 4]
        );
    }

    #[test]
    fn finds_the_separator() {
        let text = "Datum;Text;Betrag;Saldo\n01.12.2026;Cafe;-12,50;1.234,50\n02.12.2026;Tee;-1,50;1.233,00\n";
        assert_eq!(
            cells("s.csv", text)[1],
            ["01.12.2026", "Cafe", "-12,50", "1.234,50"]
        );
        assert_eq!(cells("s.tsv", "a\tb\n1\t2,5\n")[1], ["1", "2,5"]);
        assert_eq!(cells("s.csv", "a,b,c\n1,x;y,3\n")[1], ["1", "x;y", "3"]);
    }

    #[test]
    fn refuses_what_it_cannot_read() {
        let code = |name: &str, bytes: &[u8]| read_table(name, bytes, None).unwrap_err().code();
        assert_eq!(code("x.docx", b"a"), "unsupported");
        assert_eq!(code("x.csv", b""), "damaged");
        assert_eq!(code("x.csv", b"caf\xe9,1\n"), "unsupported");
        assert_eq!(code("x.pdf", b"not a pdf"), "damaged");
        assert_eq!(code("x.xlsx", b"not a spreadsheet"), "damaged");
        assert_eq!(
            code("x.csv", &vec![b'a'; MAX_BYTES as usize + 1]),
            "too_large"
        );
    }

    #[test]
    fn spreadsheet_numbers_lose_float_noise() {
        let float = |f| cell_to_string(&calamine::Data::Float(f));
        assert_eq!(float(84782.49999999999), "84782.5");
        assert_eq!(float(0.1 + 0.2), "0.3");
        assert_eq!(float(43000.0), "43000");
        assert_eq!(float(-12.505), "-12.505");
    }

    #[test]
    fn excel_serial_converts_to_iso_date() {
        // Canonical anchors: serial 44197 == 2021-01-01; 45810 == 2025-06-02.
        assert_eq!(excel_serial_to_ymd(44197.0).as_deref(), Some("2021-01-01"));
        assert_eq!(excel_serial_to_ymd(45810.0).as_deref(), Some("2025-06-02"));
        assert_eq!(excel_serial_to_ymd(0.0), None);
    }
}
