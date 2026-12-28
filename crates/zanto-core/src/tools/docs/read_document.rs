//! The text of a document. PDFs and spreadsheets are read with the same code, and the same
//! limits, as statements for the import.

use super::parse_table::{MAX_BYTES, ReadError, Table, limits, read_table};
use crate::chat::Turn;
use crate::tools::files::{READING_TIME, name_of, open_file, text_of};
use crate::tools::shapes::ReadDocument;
use crate::tools::web::extract_text;
use crate::tools::{ToolError, ToolResult, ToolSet, blocking, outside};
use std::io::Read;
use std::path::Path;

/// Characters, if the model doesn't say.
const USUAL_TEXT: usize = 32_000;
/// Whatever the model says.
const MOST_TEXT: usize = 100_000;
const MOST_ROWS: usize = 200;

pub(in crate::tools) async fn run(set: &ToolSet, turn: &Turn, a: ReadDocument) -> ToolResult {
    let path = set.open(turn, "read_document", &a.path).await?;
    // 0 would throw the whole document away.
    let max = a
        .max
        .filter(|n| *n > 0)
        .unwrap_or(USUAL_TEXT)
        .min(MOST_TEXT);
    let from = a.from.unwrap_or(0);
    let file = path.clone();
    let (text, more) = blocking(turn, READING_TIME, move || {
        let all = read(&file)?;
        let mut rest = all.chars().skip(from);
        let text: String = rest.by_ref().take(max).collect();
        Ok((text, rest.next().is_some()))
    })
    .await?;
    set.look_for_finance(turn, &path).await?;
    let text = outside::wrap(&name_of(&path), &text);
    Ok(match more {
        true => format!("{text}\n[the document goes on: from = {}]", from + max),
        false => text,
    })
}

pub(in crate::tools) fn read(path: &Path) -> ToolResult {
    let name = name_of(path);
    let kind = Path::new(&name).extension().unwrap_or_default();
    let kind = kind.to_string_lossy().to_ascii_lowercase();
    if [
        "png", "jpg", "jpeg", "webp", "gif", "bmp", "tiff", "tif", "heic",
    ]
    .contains(&kind.as_str())
    {
        return Err(ToolError::new("this is a picture, it has no text to read"));
    }
    let (file, size) = open_file(path)?;
    if size > MAX_BYTES {
        return Err(ToolError::new("the file is larger than 50 MB"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|_| ToolError::new("the file could not be read"))?;
    match kind.as_str() {
        "pdf" | "xlsx" | "xls" | "xlsm" | "xlsb" | "ods" => match read_table(&name, &bytes, None) {
            Ok(table) => Ok(as_text(&table)),
            Err(ReadError::NoText(_)) => Err(ToolError::new(
                "this PDF has pages that are only pictures, it can't be read",
            )),
            Err(e) => Err(ToolError::new(e.to_string())),
        },
        "docx" => read_word(&bytes),
        "html" | "htm" => Ok(extract_text(&text_of(&bytes)?).text),
        _ => text_of(&bytes),
    }
}

fn as_text(table: &Table) -> String {
    let (between, part) = match table.is_pdf {
        true => ("  ", "Page"),
        false => (" | ", "Sheet"),
    };
    let mut out = String::new();
    for lines in table.lines.chunk_by(|a, b| a.page == b.page) {
        out.push_str(&format!("# {part} {}\n", lines[0].page));
        let most = if table.is_pdf { lines.len() } else { MOST_ROWS };
        for line in lines.iter().take(most) {
            let cells: Vec<&str> = line.cells.iter().map(|c| c.text.as_str()).collect();
            out.push_str(&cells.join(between));
            out.push('\n');
        }
        if lines.len() > most {
            out.push_str(&format!("[{} more rows left out]\n", lines.len() - most));
        }
    }
    out
}

/// The text of the main part of a Word file, a zip file with XML. A library would follow
/// nested tables as deep as a hostile file has them, and end the whole program.
fn read_word(bytes: &[u8]) -> ToolResult {
    let damaged = || ToolError::new("this Word file is damaged");
    limits::check_zip(bytes).map_err(|e| ToolError::new(e.to_string()))?;
    let name = b"word/document.xml";
    let mut at = 0;
    while let Some(found) = limits::find(&bytes[at..], b"PK\x03\x04") {
        let head = &bytes[at + found..];
        at += found + 4;
        let number = |i: usize| {
            Some(usize::from(u16::from_le_bytes([
                *head.get(i)?,
                *head.get(i + 1)?,
            ])))
        };
        let (Some(packed), Some(length), Some(extra)) = (number(8), number(26), number(28)) else {
            break;
        };
        if head.get(30..30 + length) != Some(name) {
            continue;
        }
        let data = head.get(30 + length + extra..).ok_or_else(damaged)?;
        let xml = match packed {
            // Not packed: up to the next part of the zip file.
            0 => data[..limits::find(data, b"PK").unwrap_or(data.len())].to_vec(),
            _ => {
                limits::inflate(data, limits::MAX_UNPACKED)
                    .map_err(|e| ToolError::new(e.to_string()))?
                    .0
            }
        };
        let xml = String::from_utf8_lossy(&xml);
        // Line breaks of the XML itself mean nothing.
        let mut out = String::new();
        for part in xml.split('<').skip(1) {
            let (tag, text) = part.split_once('>').ok_or_else(damaged)?;
            match tag.trim_end_matches('/').split_whitespace().next() {
                Some("w:t") => out.push_str(&crate::tools::web::decode_entities(text)),
                Some("w:tab") => out.push('\t'),
                Some("w:br" | "/w:p" | "/w:tr") => out.push('\n'),
                Some("/w:tc") => out.push_str(" | "),
                _ => {}
            }
        }
        return Ok(out);
    }
    Err(damaged())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::testing::{Place, Script, turn};
    use serde_json::json;

    /// A Word file with this body, not packed.
    fn word(body: &str) -> Vec<u8> {
        let xml =
            format!("<?xml version=\"1.0\"?>\n<w:document><w:body>{body}</w:body></w:document>");
        let name = "word/document.xml";
        let mut out = b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\0\0\0\0".to_vec();
        out.extend((xml.len() as u32).to_le_bytes());
        out.extend((xml.len() as u32).to_le_bytes());
        out.extend([name.len() as u8, 0, 0, 0]);
        out.extend(name.bytes());
        out.extend(xml.bytes());
        out.extend(b"PK\x01\x02");
        out
    }

    fn read_as(name: &str, bytes: &[u8]) -> ToolResult {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        read(&path)
    }

    #[test]
    fn each_kind_gives_its_text() {
        let text = "# Title\nbody";
        assert_eq!(read_as("notes.md", text.as_bytes()).unwrap(), text);
        assert_eq!(read_as("noext", b"M\xfcller").unwrap(), "Müller");
        let utf16: Vec<u8> = "\u{feff}Tee\t5"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(read_as("bank.TSV", &utf16).unwrap(), "Tee\t5");
        let html = "<body><script>x()</script><p>Hello</p><p>World</p></body>";
        assert_eq!(read_as("page.HTM", html.as_bytes()).unwrap(), "Hello World");
        let body = "<w:p><w:r><w:t xml:space=\"preserve\">A &amp; </w:t></w:r>\n<w:r><w:tab/><w:t>B</w:t></w:r></w:p>\
            <w:tbl><w:tr><w:tc><w:p><w:t>1</w:t></w:p></w:tc></w:tr></w:tbl><w:tblPr>no</w:tblPr>";
        assert_eq!(read_as("a.docx", &word(body)).unwrap(), "A & \tB\n1\n | \n");
        for (name, bytes) in [
            ("photo.PNG", &b"x"[..]),
            ("a.zip", b"PK\x03\x04\0\0"),
            ("a.docx", b"not a zip"),
            ("a.docx", b"PK\x03\x04"),
            ("a.pdf", b"%PDF-1.4 broken"),
            ("a.xlsx", b"PK\x03\x04 broken"),
        ] {
            assert!(read_as(name, bytes).is_err(), "{name}");
        }
    }

    #[test]
    fn a_word_file_nested_very_deep_does_no_harm() {
        let deep = "<w:tbl><w:tr><w:tc>".repeat(300_000);
        assert_eq!(read_as("a.docx", &word(&deep)).unwrap(), "");
    }

    #[test]
    fn a_long_sheet_is_cut() {
        use super::super::parse_table::{Cell, Line};
        let line = |page, number| Line {
            page,
            number,
            y: 0.0,
            size: 1.0,
            cells: ["a", "b"]
                .map(|t| Cell {
                    text: t.into(),
                    x0: 0.0,
                    x1: 0.0,
                })
                .into(),
        };
        let mut lines: Vec<Line> = (1..=250).map(|n| line(1, n)).collect();
        lines.push(line(2, 1));
        let table = Table {
            lines,
            is_pdf: false,
            typed_numbers: true,
        };
        let text = as_text(&table);
        assert!(text.starts_with("# Sheet 1\na | b\n"));
        assert!(text.ends_with("[50 more rows left out]\n# Sheet 2\na | b\n"));
        assert_eq!(text.matches("a | b").count(), 201);
    }

    #[tokio::test]
    async fn a_model_gets_at_most_so_much_and_can_go_on() {
        let place = Place::new(|_| false);
        place.file("long.txt", &"ä".repeat(MOST_TEXT + 5));
        std::fs::File::create(place.file("huge.txt", ""))
            .unwrap()
            .set_len(MAX_BYTES + 1)
            .unwrap();
        let turn = turn("1", Script::new([]));
        let read = async |args| place.set.run(&turn, "read_document", args).await;
        let first = read(json!({"path": "long.txt", "max": 10_000_000}))
            .await
            .unwrap();
        assert_eq!(first.matches('ä').count(), MOST_TEXT);
        assert!(first.ends_with("[the document goes on: from = 100000]"));
        let last = read(json!({"path": "long.txt", "from": MOST_TEXT}))
            .await
            .unwrap();
        assert_eq!(last.matches('ä').count(), 5);
        let error = read(json!({"path": "huge.txt"})).await.unwrap_err();
        assert!(error.text.contains("50 MB"));
    }
}
