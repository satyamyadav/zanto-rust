//! PDF text as lines of cells, each with its position on the page. Generic: which
//! cell belongs to which column is the caller's decision.

use super::parse_table::{Cell, Line, ReadError, Table};
use pdf_extract::{
    Document, Error, LoadOptions, MediaBox, Object, OutputDev, OutputError, Transform,
};
use std::time::{Duration, Instant};

mod checks;

const MAX_PAGES: usize = 300;
/// A page of a statement has a few thousand.
const MAX_GLYPHS: usize = 3_000_000;
/// The caller stops waiting after 60 seconds. The work itself has to end as well.
const MAX_TIME: Duration = Duration::from_secs(60);

pub(super) fn damaged() -> ReadError {
    ReadError::Damaged("This PDF is damaged.".to_string())
}

struct Glyph {
    page: u32,
    /// Distance of the baseline from the top of the page.
    y: f64,
    x0: f64,
    x1: f64,
    size: f64,
    text: String,
}

struct Glyphs {
    page: u32,
    top: f64,
    all: Vec<Glyph>,
    until: Instant,
}

impl Glyphs {
    fn is_full(&self) -> bool {
        self.all.len() >= MAX_GLYPHS || Instant::now() > self.until
    }
}

impl OutputDev for Glyphs {
    fn begin_page(
        &mut self,
        page: u32,
        media: &MediaBox,
        _: Option<(f64, f64, f64, f64)>,
    ) -> Result<(), OutputError> {
        (self.page, self.top) = (page, media.ury);
        Ok(())
    }

    fn output_character(
        &mut self,
        t: &Transform,
        width: f64,
        _spacing: f64,
        font_size: f64,
        text: &str,
    ) -> Result<(), OutputError> {
        if self.is_full() {
            return Err(std::io::Error::other("too much text").into());
        }
        // Slanted or turned text is a watermark or a margin note.
        if t.m11 <= 0.0 || t.m12.abs() > 0.05 * t.m11 {
            return Ok(());
        }
        self.all.push(Glyph {
            page: self.page,
            y: self.top - t.m32,
            x0: t.m31,
            x1: t.m31 + width * font_size * t.m11,
            size: (font_size * t.m22).abs(),
            text: text.to_string(),
        });
        Ok(())
    }

    fn end_page(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
    fn begin_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
    fn end_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
    fn end_line(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
}

/// A word that text recognition found on a scanned page, in points from the top left.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub page: u32,
    /// The middle of the word.
    pub y: f64,
    pub x0: f64,
    pub x1: f64,
    /// Letter height.
    pub size: f64,
    pub text: String,
}

/// Recognised words as the table of a PDF with text, so that the same reader takes it.
pub fn table_from_words(words: &[Word]) -> Table {
    let mut glyphs = Vec::with_capacity(words.len() * 2);
    for w in words {
        let glyph = |x0, x1, text: &str| Glyph {
            page: w.page,
            y: w.y,
            x0,
            x1,
            size: w.size,
            text: text.to_string(),
        };
        glyphs.push(glyph(w.x0, w.x1, &w.text));
        // Words stay apart however close they are.
        glyphs.push(glyph(w.x1, w.x1, " "));
    }
    Table {
        lines: lines(glyphs),
        is_pdf: true,
        typed_numbers: false,
    }
}

/// A scan with more pages is refused.
pub const MAX_SCAN_PAGES: usize = 20;
/// More than a page scanned at 600 dpi. A larger picture only costs memory.
const MAX_IMAGE_PIXELS: i64 = 80_000_000;

/// What has to be true before a scanned file is given to the system to draw: the limits of
/// every PDF, at most `MAX_SCAN_PAGES`, and no huge pictures. Gives the number of pages.
pub fn check_scan(bytes: &[u8], password: Option<&str>) -> Result<usize, ReadError> {
    std::panic::catch_unwind(|| {
        checks::before_loading(bytes)?;
        let options = password.map(LoadOptions::with_password).unwrap_or_default();
        let doc = Document::load_mem_with_options(bytes, options).map_err(|_| damaged())?;
        let pages = doc.get_pages().len();
        if pages == 0 {
            return Err(damaged());
        }
        if pages > MAX_SCAN_PAGES {
            return Err(ReadError::TooLarge(format!(
                "This scan has more than {MAX_SCAN_PAGES} pages. Scan it in parts."
            )));
        }
        for object in doc.objects.values() {
            let Object::Stream(stream) = object else {
                continue;
            };
            let number = |key: &[u8]| {
                let value = stream.dict.get(key).ok()?;
                doc.dereference(value).ok()?.1.as_i64().ok()
            };
            if let (Some(w), Some(h)) = (number(b"Width"), number(b"Height"))
                && (w < 0 || h < 0 || w.saturating_mul(h) > MAX_IMAGE_PIXELS)
            {
                return Err(ReadError::TooLarge(
                    "A picture in this PDF is too large.".to_string(),
                ));
            }
        }
        Ok(pages)
    })
    .unwrap_or_else(|_| Err(damaged()))
}

/// Read every line of a PDF. A page that shows something but holds no text (a scan)
/// refuses the whole file.
pub(super) fn read_pdf(bytes: &[u8], password: Option<&str>) -> Result<Vec<Line>, ReadError> {
    // The library can panic on a damaged file.
    std::panic::catch_unwind(|| read(bytes, password)).unwrap_or_else(|_| Err(damaged()))
}

fn read(bytes: &[u8], password: Option<&str>) -> Result<Vec<Line>, ReadError> {
    checks::before_loading(bytes)?;
    // The password has to be given while loading: decrypting afterwards gives 0 pages.
    let options = password.map(LoadOptions::with_password).unwrap_or_default();
    let mut doc = match Document::load_mem_with_options(bytes, options) {
        Ok(doc) if doc.is_encrypted() => return Err(ReadError::PasswordNeeded),
        Ok(doc) => doc,
        Err(Error::InvalidPassword | Error::Decryption(_)) if password.is_some() => {
            return Err(ReadError::WrongPassword);
        }
        Err(Error::InvalidPassword | Error::Decryption(_)) => {
            return Err(ReadError::PasswordNeeded);
        }
        Err(_) => return Err(damaged()),
    };
    let pages = doc.get_pages();
    if pages.is_empty() {
        return Err(ReadError::Damaged("This PDF has no pages.".to_string()));
    }
    if pages.len() > MAX_PAGES {
        return Err(ReadError::TooLarge(format!(
            "This PDF has more than {MAX_PAGES} pages."
        )));
    }

    let covered = checks::after_loading(&mut doc, &pages)?;
    if !covered.is_empty() {
        return Err(ReadError::NoText(covered));
    }
    list_every_width(&mut doc)?;
    let mut glyphs = Glyphs {
        page: 0,
        top: 0.0,
        all: Vec::new(),
        until: Instant::now() + MAX_TIME,
    };
    if pdf_extract::output_doc(&doc, &mut glyphs).is_err() {
        return Err(if glyphs.is_full() {
            ReadError::TooLarge("This PDF has too much text.".to_string())
        } else {
            damaged()
        });
    }
    let with_text: std::collections::HashSet<u32> = glyphs
        .all
        .iter()
        .filter(|g| !g.text.trim().is_empty())
        .map(|g| g.page)
        .collect();
    let no_text: Vec<u32> = pages
        .keys()
        .copied()
        .filter(|p| !with_text.contains(p))
        .collect();
    // A page that is simply blank is fine, if others have text.
    let scans: Vec<u32> = no_text
        .iter()
        .copied()
        .filter(|p| {
            doc.get_page_images(pages[p])
                .map_or(true, |images| !images.is_empty())
        })
        .collect();
    if !scans.is_empty() {
        return Err(ReadError::NoText(scans));
    }
    if no_text.len() == pages.len() {
        return Err(ReadError::Damaged(
            "This PDF has no text. Ask your bank's website for the CSV or Excel file.".to_string(),
        ));
    }
    Ok(lines(readable(glyphs.all)))
}

/// Some banks print hidden words for screen readers, like "blank." in an empty column. Nobody
/// can read text that is much smaller than the rest.
fn readable(mut glyphs: Vec<Glyph>) -> Vec<Glyph> {
    let mut sizes: Vec<f64> = glyphs.iter().map(|g| g.size).collect();
    sizes.sort_by(f64::total_cmp);
    let usual = sizes.get(sizes.len() / 2).copied().unwrap_or(0.0);
    glyphs.retain(|g| 3.0 * g.size >= usual);
    glyphs
}

/// Fonts list letter widths as `first [w w w]` or `first last w`. pdf-extract 0.12
/// misreads the second form, which puts letters in the wrong place, so write it as the
/// first.
fn list_every_width(doc: &mut Document) -> Result<(), ReadError> {
    // One short range can stand for any number of widths.
    let mut left: i64 = 65_536;
    let mut fixed = Vec::new();
    for (id, object) in &doc.objects {
        let Ok(font) = object.as_dict() else { continue };
        let Some(widths) = font
            .get(b"W")
            .ok()
            .and_then(|w| doc.dereference(w).ok()?.1.as_array().ok())
        else {
            continue;
        };
        let mut out = Vec::new();
        let mut rest = widths.as_slice();
        loop {
            match rest {
                [
                    first,
                    list @ (Object::Array(_) | Object::Reference(_)),
                    tail @ ..,
                ] => {
                    out.extend([
                        first.clone(),
                        doc.dereference(list).map_or(list, |(_, o)| o).clone(),
                    ]);
                    rest = tail;
                }
                [
                    Object::Integer(first),
                    Object::Integer(last),
                    width,
                    tail @ ..,
                ] => {
                    let count = last.saturating_sub(*first).saturating_add(1).max(0);
                    left = left.saturating_sub(count);
                    if left < 0 {
                        return Err(damaged());
                    }
                    out.extend([
                        Object::Integer(*first),
                        Object::Array(vec![width.clone(); count as usize]),
                    ]);
                    rest = tail;
                }
                _ => break,
            }
        }
        fixed.push((*id, out));
    }
    for (id, widths) in fixed {
        if let Some(Ok(font)) = doc.objects.get_mut(&id).map(Object::as_dict_mut) {
            font.set("W", Object::Array(widths));
        }
    }
    Ok(())
}

/// Group characters by baseline, then split each line where the gap is wider than
/// any space between words.
fn lines(mut glyphs: Vec<Glyph>) -> Vec<Line> {
    glyphs.sort_by(|a, b| a.page.cmp(&b.page).then(a.y.total_cmp(&b.y)));
    let mut rows: Vec<Vec<Glyph>> = Vec::new();
    for g in glyphs {
        match rows.last_mut() {
            Some(row)
                if row[0].page == g.page && g.y - row[0].y <= 0.35 * row[0].size.max(g.size) =>
            {
                row.push(g)
            }
            _ => rows.push(vec![g]),
        }
    }

    let mut out: Vec<Line> = Vec::new();
    for mut row in rows {
        row.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        let mut cells: Vec<Cell> = Vec::new();
        let mut previous: Option<&Glyph> = None;
        let mut space = false;
        for g in &row {
            if g.text.trim().is_empty() {
                space = true;
                continue;
            }
            match (cells.last_mut(), previous) {
                // Bold text is sometimes the same letter printed twice.
                (_, Some(p)) if p.text == g.text && g.x0 - p.x0 < 0.1 * g.size => continue,
                (Some(cell), Some(p)) if g.x0 - p.x1 <= 0.6 * g.size => {
                    if space || g.x0 - p.x1 > 0.15 * g.size {
                        cell.text.push(' ');
                    }
                    cell.text.push_str(&as_printed(&g.text));
                    cell.x1 = g.x1;
                }
                _ => cells.push(Cell {
                    text: as_printed(&g.text),
                    x0: g.x0,
                    x1: g.x1,
                }),
            }
            previous = Some(g);
            space = false;
        }
        if cells.is_empty() {
            continue;
        }
        for cell in &mut cells {
            if cell.text.contains(is_right_to_left) {
                cell.text = reading_order(&cell.text);
            }
        }
        let page = row[0].page;
        let number = out
            .last()
            .filter(|l| l.page == page)
            .map_or(1, |l| l.number + 1);
        out.push(Line {
            page,
            number,
            y: row[0].y,
            size: row[0].size,
            cells,
        });
    }
    out
}

/// Arabic and Hebrew letters.
fn is_right_to_left(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{65F}' | '\u{66E}'..='\u{8FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFC}')
}

/// One glyph can stand for several letters. From left to right they are the wrong way round,
/// like the glyphs around them.
fn as_printed(glyph: &str) -> String {
    // Two or three letters that a font draws as one.
    const JOINED: [&str; 7] = ["ff", "fi", "fl", "ffi", "ffl", "st", "st"];
    let letters: String = glyph
        .chars()
        .map(|c| match c {
            '\u{FB00}'..='\u{FB06}' => JOINED[c as usize - 0xFB00].to_string(),
            c => c.to_string(),
        })
        .collect();
    match letters.contains(is_right_to_left) {
        true => letters.chars().rev().collect(),
        false => letters,
    }
}

/// Letters sorted from left to right, in the order in which a person reads them.
/// shortcut: in a line with Latin words between two Arabic ones, the parts stay in their places.
fn reading_order(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let is_latin = |c: char| c.is_alphabetic() && !is_right_to_left(c);
    let is_whole = !text.contains(is_latin);
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if !is_whole && !is_right_to_left(chars[i]) {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let end = chars[i..]
            .iter()
            .position(|c| is_latin(*c))
            .map_or(chars.len(), |n| i + n);
        let end = match is_whole {
            true => end,
            false => (i..end)
                .rfind(|n| is_right_to_left(chars[*n]))
                .map_or(end, |n| n + 1),
        };
        // Numbers inside keep their own order.
        let mut rest = &chars[i..end];
        while let Some(&last) = rest.last() {
            let is_number = |c: &char| c.is_numeric() || ['.', ',', '/', ':', '-'].contains(c);
            let digits = rest.iter().rev().take_while(|c| is_number(c)).count();
            let part = if last.is_numeric() { digits } else { 1 };
            let (before, number) = rest.split_at(rest.len() - part);
            for c in number {
                match c {
                    '(' if part == 1 => out.push(')'),
                    ')' if part == 1 => out.push('('),
                    c => out.push_str(&plain_letter(*c)),
                }
            }
            rest = before;
        }
        i = end;
    }
    out
}

/// Fonts have up to four shapes of an Arabic letter. Text has only the letter itself.
fn plain_letter(shape: char) -> String {
    // In the order of Unicode from U+FE80 on, each with the number of its shapes.
    const LETTERS: &str =
        "ء1آ2أ2ؤ2إ2ئ4ا2ب4ة2ت4ث4ج4ح4خ4د2ذ2ر2ز2س4ش4ص4ض4ط4ظ4ع4غ4ف4ق4ك4ل4م4ن4ه4و2ى2ي4";
    const WITH_LAM: [&str; 4] = ["لآ", "لأ", "لإ", "لا"];
    let mut left = match shape {
        '\u{FE80}'..='\u{FEF4}' => shape as u32 - 0xFE80,
        // Some fonts take the Persian shapes of these two.
        '\u{FB8E}'..='\u{FB91}' => return "ك".to_string(),
        '\u{FBFC}'..='\u{FBFF}' => return "ي".to_string(),
        '\u{FEF5}'..='\u{FEFC}' => return WITH_LAM[(shape as usize - 0xFEF5) / 2].to_string(),
        _ => return shape.to_string(),
    };
    let mut letters = LETTERS.chars();
    while let (Some(letter), Some(shapes)) = (letters.next(), letters.next()) {
        let shapes = shapes.to_digit(10).unwrap_or(1);
        if left < shapes {
            return letter.to_string();
        }
        left -= shapes;
    }
    shape.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    include!("testdata/make_pdf.rs");

    fn word(text: &str, x: f64, y: f64) -> Vec<Glyph> {
        text.chars()
            .enumerate()
            .map(|(i, c)| {
                let x0 = x + 5.0 * i as f64;
                Glyph {
                    page: 1,
                    y,
                    x0,
                    x1: x0 + 5.0,
                    size: 10.0,
                    text: c.to_string(),
                }
            })
            .collect()
    }

    fn texts(glyphs: Vec<Glyph>) -> Vec<Vec<String>> {
        lines(glyphs)
            .into_iter()
            .map(|l| l.cells.into_iter().map(|c| c.text).collect())
            .collect()
    }

    #[test]
    fn splits_lines_by_baseline_and_cells_by_gap() {
        // Out of order, with a slightly raised word and a 3-point space.
        let glyphs = [
            word("4.50", 100.0, 21.0),
            word("Car", 0.0, 20.0),
            word("EMI", 18.0, 20.5),
            word("Next", 0.0, 32.0),
        ];
        assert_eq!(
            texts(glyphs.into_iter().flatten().collect()),
            [vec!["Car EMI", "4.50"], vec!["Next"]]
        );
    }

    #[test]
    fn letters_printed_twice_are_read_once() {
        let glyphs = word("Total 11", 0.0, 10.0)
            .into_iter()
            .chain(word("Total 11", 0.3, 10.0))
            .collect();
        assert_eq!(texts(glyphs), [vec!["Total 11"]]);
    }

    #[test]
    fn letters_drawn_as_one_are_read_as_letters() {
        let printed = "O\u{FB03}ce \u{FB01}ve \u{FB02}at \u{FB00} \u{FB04} \u{FB06}op";
        assert_eq!(
            texts(word(printed, 0.0, 10.0)),
            [["Office five flat ff ffl stop"]]
        );
    }

    #[test]
    fn arabic_is_read_from_right_to_left() {
        for (printed, read) in [
            // The shapes of "شراء نقاط بيع", from left to right.
            (
                "Bakery \u{FECA}\u{FEF4}\u{FE91} \u{FEC1}\u{FE8E}\u{FED8}\u{FEE7} \u{FE80}\u{FE8D}\u{FEAE}\u{FEB7}",
                "Bakery شراء نقاط بيع",
            ),
            ("(1,250.00) 12 \u{FEFB}", "لا 12 (1,250.00)"),
            ("Tea 5", "Tea 5"),
        ] {
            assert_eq!(texts(word(printed, 0.0, 10.0)), [[read]]);
        }
        let shapes = ('\u{FE80}'..='\u{FEF4}').map(plain_letter);
        assert_eq!(
            shapes
                .filter(|l| ('\u{621}'..='\u{64A}').contains(&l.chars().next().unwrap()))
                .count(),
            0x75
        );
        assert_eq!(plain_letter('\u{FEF4}'), "ي");
    }

    #[test]
    fn reads_a_real_pdf_with_positions() {
        let pdf = make_pdf(&[
            vec![(40.0, 100.0, "Car EMI"), (300.0, 100.0, ">3,213.00")],
            vec![(40.0, 50.0, "Page two")],
        ]);
        let lines = read_pdf(&pdf, None).unwrap();
        let got: Vec<_> = lines
            .iter()
            .map(|l| (l.page, l.number, l.cells.len()))
            .collect();
        assert_eq!(got, [(1, 1, 2), (2, 1, 1)]);
        let amount = &lines[0].cells[1];
        assert_eq!(amount.text, "3,213.00");
        assert!((amount.x1 - 300.0).abs() < 1.0, "right edge {}", amount.x1);
        assert!((lines[0].y - 100.0).abs() < 1.0 && (lines[0].size - 10.0).abs() < 0.5);
    }

    #[test]
    fn width_ranges_are_written_out() {
        let mut doc = Document::new();
        let id = doc.add_object(pdf_extract::dictionary! { "Subtype" => "CIDFontType2",
        "W" => vec![5.into(), vec![Object::from(500)].into(), 7.into(), 9.into(), 722.into()] });
        list_every_width(&mut doc).unwrap();
        let widths = doc.get_dictionary(id).unwrap().get(b"W").unwrap();
        assert_eq!(
            widths,
            &Object::from(vec![
                5.into(),
                vec![Object::from(500)].into(),
                7.into(),
                vec![Object::from(722); 3].into()
            ])
        );
    }

    #[test]
    fn a_page_without_text_refuses_the_file() {
        let blank = make_pdf(&[vec![]]);
        // Nothing is on it, so it is no scan either.
        let refused = read_pdf(&blank, None).unwrap_err().to_string();
        assert!(refused.starts_with("This PDF has no text."), "{refused}");

        // An image on page 2 and no text: a scan.
        let mut doc = Document::load_mem(&make_pdf(&[vec![(40.0, 50.0, "Text")], vec![]])).unwrap();
        let image = pdf_extract::Stream::new(
            pdf_extract::dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => 1, "Height" => 1,
            "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8 },
            vec![0],
        );
        let id = doc.add_object(image);
        let page = doc.get_pages()[&2];
        doc.add_xobject(page, "Im1", id).unwrap();
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        assert_eq!(read_pdf(&bytes, None), Err(ReadError::NoText(vec![2])));
    }

    #[test]
    fn recognised_words_become_a_table() {
        let word = |text: &str, x0: f64, x1: f64| Word {
            page: 1,
            y: 10.0,
            x0,
            x1,
            size: 8.0,
            text: text.to_string(),
        };
        let table = table_from_words(&[
            word("Car", 0.0, 14.0),
            word("EMI", 14.5, 30.0),
            word("4.50", 90.0, 110.0),
        ]);
        let cells: Vec<_> = table.lines[0]
            .cells
            .iter()
            .map(|c| c.text.as_str())
            .collect();
        assert_eq!(cells, ["Car EMI", "4.50"]);
    }

    #[test]
    fn a_scan_has_limits() {
        assert_eq!(check_scan(&make_pdf(&vec![vec![]; 20]), None), Ok(20));
        let many = check_scan(&make_pdf(&vec![vec![]; 21]), None);
        assert!(matches!(many, Err(ReadError::TooLarge(_))), "{many:?}");
        assert!(check_scan(b"%PDF-1.5 broken", None).is_err());

        let mut doc = Document::load_mem(&make_pdf(&[vec![]])).unwrap();
        let huge = pdf_extract::Stream::new(
            pdf_extract::dictionary! { "Subtype" => "Image", "Width" => 100_000, "Height" => 100_000 },
            vec![0],
        );
        doc.add_object(huge);
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        assert!(matches!(
            check_scan(&bytes, None),
            Err(ReadError::TooLarge(_))
        ));
    }

    #[test]
    fn a_password_is_needed_and_checked() {
        use pdf_extract::{EncryptionState, EncryptionVersion, Permissions};
        let mut doc = Document::load_mem(&make_pdf(&[vec![(40.0, 50.0, "Secret text")]])).unwrap();
        let version = EncryptionVersion::V2 {
            document: &doc,
            owner_password: "owner",
            user_password: "user",
            key_length: 128,
            permissions: Permissions::all(),
        };
        let state = EncryptionState::try_from(version).unwrap();
        doc.encrypt(&state).unwrap();
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();

        assert_eq!(read_pdf(&bytes, None), Err(ReadError::PasswordNeeded));
        assert_eq!(
            read_pdf(&bytes, Some("nope")),
            Err(ReadError::WrongPassword)
        );
        assert_eq!(
            read_pdf(&bytes, Some("user")).unwrap()[0].cells[0].text,
            "Secret text"
        );
    }
}
