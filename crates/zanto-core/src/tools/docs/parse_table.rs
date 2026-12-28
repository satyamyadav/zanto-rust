//! A file with a table in it (PDF, CSV/TSV, spreadsheet) as plain lines of cells.
//! Nothing is interpreted: the header can be on any line, and the caller finds it.

use super::pdf_table::read_pdf;
use std::collections::BTreeMap;
use std::fmt;
use std::io::Cursor;
use std::path::Path;

pub(super) mod limits;
mod text;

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
    /// The PDF page, or the sheet, from 1.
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
    /// These pages hold no text, or only hidden text over a picture.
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
            Self::PasswordNeeded => write!(f, "This file needs a password."),
            Self::WrongPassword => write!(f, "The password is not correct."),
            Self::NoText(_) => write!(
                f,
                "This PDF is a scan. zanto can't read it safely yet. Ask your bank's website for the PDF or CSV."
            ),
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
            "This file is larger than 50 MB.".to_string(),
        ));
    }
    let (sheets, typed_numbers) = match ext.as_str() {
        "pdf" => {
            return Ok(Table {
                lines: read_pdf(bytes, password)?,
                is_pdf: true,
                typed_numbers: false,
            });
        }
        // Banks call text and web pages ".xls", so the content decides.
        "csv" | "tsv" | "txt" | "xlsx" | "xls" | "xlsm" | "xlsb" | "ods" => {
            if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"\xD0\xCF\x11\xE0") {
                read_spreadsheet(bytes)?
            } else {
                (vec![text::read(bytes)?], false)
            }
        }
        _ => {
            return Err(ReadError::Unsupported(format!(
                "zanto can't read \".{ext}\" files. Use PDF, CSV or Excel."
            )));
        }
    };
    let mut lines = Vec::new();
    for (sheet, rows) in (1..).zip(sheets) {
        // Only separators, and fewer than above: the file is cut off there, which the reader has
        // to see.
        let is_cut = |last: &[(u32, Vec<String>)]| matches!(last, [.., a, b] if (2..a.1.len()).contains(&b.1.len()));
        let cut = rows.last().filter(|_| is_cut(&rows)).map(|r| r.0);
        for (number, cells) in rows {
            if cells.iter().all(String::is_empty) && cut != Some(number) {
                continue;
            }
            let cells = cells.into_iter().enumerate().map(|(i, text)| Cell {
                text,
                x0: i as f64,
                x1: i as f64,
            });
            lines.push(Line {
                page: sheet,
                number,
                y: f64::from(number),
                size: 1.0,
                cells: cells.collect(),
            });
        }
    }
    if lines.is_empty() {
        return Err(ReadError::Damaged("This file is empty.".to_string()));
    }
    Ok(Table {
        lines,
        is_pdf: false,
        typed_numbers,
    })
}

/// Line number and cells.
type Rows = Vec<(u32, Vec<String>)>;

/// Every visible sheet, and whether one holds real numbers.
fn read_spreadsheet(bytes: &[u8]) -> Result<(Vec<Rows>, bool), ReadError> {
    if bytes.starts_with(b"PK") {
        limits::check_zip(bytes)?;
    } else {
        limits::check_xls(bytes)?;
    }
    // The library can panic on a damaged file.
    std::panic::catch_unwind(|| sheets(bytes)).unwrap_or_else(|_| {
        Err(ReadError::Damaged(
            "This spreadsheet is damaged.".to_string(),
        ))
    })
}

fn sheets(bytes: &[u8]) -> Result<(Vec<Rows>, bool), ReadError> {
    use calamine::{Data, Reader, SheetType, SheetVisible, Sheets};
    let damaged = || ReadError::Damaged("This spreadsheet is damaged.".to_string());
    let mut book = calamine::open_workbook_auto_from_rs(Cursor::new(bytes)).map_err(|_| {
        // An Excel file with a password is an old container around the new format.
        let utf16: Vec<u8> = "EncryptedPackage".bytes().flat_map(|b| [b, 0]).collect();
        if limits::find(bytes, &utf16).is_some() {
            ReadError::Unsupported("Remove the password from this spreadsheet first.".to_string())
        } else {
            damaged()
        }
    })?;
    let mut typed = false;
    let mut out = Vec::new();
    for sheet in book.sheets_metadata().to_vec() {
        if sheet.typ != SheetType::WorkSheet || sheet.visible != SheetVisible::Visible {
            continue;
        }
        // Cell by cell: as one block, two cells in far corners would fill the memory.
        let mut cells: BTreeMap<(u32, u32), Data> = BTreeMap::new();
        macro_rules! collect {
            ($book:expr) => {{
                let mut reader = $book
                    .worksheet_cells_reader(&sheet.name)
                    .map_err(|_| damaged())?;
                while let Some(cell) = reader.next_cell().map_err(|_| damaged())? {
                    cells.insert(cell.get_position(), cell.get_value().clone().into());
                    if cells.len() as u64 > limits::MAX_CELLS {
                        return Err(limits::sheet_too_large());
                    }
                }
            }};
        }
        match &mut book {
            Sheets::Xlsx(book) => collect!(book),
            Sheets::Xlsb(book) => collect!(book),
            other => {
                let range = other.worksheet_range(&sheet.name).map_err(|_| damaged())?;
                let (row, column) = range.start().unwrap_or_default();
                cells.extend(
                    range
                        .used_cells()
                        .map(|(r, c, value)| ((row + r as u32, column + c as u32), value.clone())),
                );
            }
        }
        cells.retain(|_, value| *value != Data::Empty);
        typed |= cells
            .values()
            .any(|c| matches!(c, Data::Float(_) | Data::Int(_)));
        let first = cells.keys().map(|(_, column)| *column).min().unwrap_or(0);
        let last = cells.keys().map(|(_, column)| *column).max().unwrap_or(0);
        let mut rows: BTreeMap<u32, Vec<String>> = BTreeMap::new();
        for ((row, column), value) in cells {
            if rows.len() as u64 * u64::from(last - first + 1) > limits::MAX_CELLS {
                return Err(limits::sheet_too_large());
            }
            let cells = rows
                .entry(row + 1)
                .or_insert_with(|| vec![String::new(); (last - first + 1) as usize]);
            cells[(column - first) as usize] = cell_to_string(&value);
        }
        out.push(rows.into_iter().collect());
    }
    Ok((out, typed))
}

/// A spreadsheet cell as text. Dates become `YYYY-MM-DD`, not Excel's day number.
fn cell_to_string(c: &calamine::Data) -> String {
    use calamine::Data;
    match c {
        Data::DateTime(dt) if dt.as_f64() >= 1.0 => {
            let (year, month, day, ..) = dt.to_ymd_hms_milli();
            format!("{year:04}-{month:02}-{day:02}")
        }
        Data::DateTime(dt) => dt.as_f64().to_string(),
        // ISO datetime (ODS): keep just the date part.
        Data::DateTimeIso(s) => s.split('T').next().unwrap_or(s).trim().to_string(),
        // A computed balance can be stored as 84782.49999999999.
        Data::Float(f) => {
            let s = format!("{f:.6}");
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        }
        other => other.to_string().trim().to_string(),
    }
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
    fn reads_japanese_and_western_files_without_unicode() {
        let first = |bytes: &[u8]| {
            let table = read_table("s.csv", bytes, None).unwrap();
            table.lines[0].cells[0].text.clone()
        };
        // Shift-JIS, then Windows-1252.
        assert_eq!(
            first(b"\x93\xfa\x95t,\x93\xe0\x97e,\x8b\xe0\x8az\n1,2,3\n"),
            "日付"
        );
        assert_eq!(
            first(b"M\xfcller Caf\xe9 Gr\xf6\xdfl,1.00\n1,2\n"),
            "Müller Café Größl"
        );
        assert_eq!(
            first(b"\xc4\xd6\xdc\xe4\xf6\xfc\xdf \xa3\xa3,1\n1,2\n"),
            "ÄÖÜäöüß ££"
        );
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
    fn a_quotation_mark_never_swallows_rows() {
        let read = |rows: &str| {
            read_table(
                "s.csv",
                format!("Date,Text,Amount\n{rows}").as_bytes(),
                None,
            )
        };
        for (rows, line) in [
            ("1,\"A,-1\n2,B,2\n3,C,3\n", 2),
            ("1,A,-1\n2,\"B,2\n3,C,3\n4,\"D\",4\n", 3),
            ("1,\"A,-1\n2,\"B\",2\n", 2),
            ("1,\"A,-1\n2,B,2\n3,\",3\n", 2),
        ] {
            let refused = read(rows).unwrap_err().to_string();
            assert!(
                refused.contains(&format!("on line {line} ")),
                "{rows}: {refused}"
            );
        }
        for (rows, count) in [
            ("1,\"1 Main St, Dubai\nUAE\",-1\n2,B,2\n", 3),
            ("1,\"A \"\"big\"\" shop\",-1\n2,5\" pipe,2\n", 3),
            ("1,\"Joe\"s shop,-1\n2,B,2\n", 3),
        ] {
            assert_eq!(read(rows).unwrap().lines.len(), count, "{rows}");
        }
    }

    #[test]
    fn millions_of_empty_cells_are_refused() {
        let commas = (",".repeat(999) + "x\n").repeat(3000);
        let refused = read_table("s.csv", commas.as_bytes(), None).unwrap_err();
        assert_eq!(refused.code(), "too_large");
    }

    #[test]
    fn an_error_says_nothing_of_a_library() {
        for (name, bytes) in [
            ("x.xlsx", &b"PK\x03\x04 no spreadsheet"[..]),
            ("x.pdf", b"%PDF-1.4 no pdf"),
        ] {
            let text = read_table(name, bytes, None).unwrap_err().to_string();
            assert!(text.ends_with(" is damaged."), "{text}");
        }
    }

    #[test]
    fn refuses_what_it_cannot_read() {
        let code = |name: &str, bytes: &[u8]| read_table(name, bytes, None).unwrap_err().code();
        assert_eq!(code("x.docx", b"a"), "unsupported");
        assert_eq!(code("x.csv", b""), "damaged");
        assert_eq!(code("x.pdf", b"not a pdf"), "damaged");
        assert_eq!(code("x.xlsx", b"PK\x03\x04 not a spreadsheet"), "damaged");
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
    fn excel_days_become_dates() {
        use calamine::{Data, ExcelDateTime, ExcelDateTimeType};
        let date = |serial, is_1904| {
            let day = ExcelDateTime::new(serial, ExcelDateTimeType::DateTime, is_1904);
            cell_to_string(&Data::DateTime(day))
        };
        assert_eq!(date(44197.0, false), "2021-01-01");
        assert_eq!(date(45810.75, false), "2025-06-02");
        // Files from old Macs count from 1904.
        assert_eq!(date(44348.0, true), "2025-06-02");
    }
}
