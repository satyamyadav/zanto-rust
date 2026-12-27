//! What has to be true before the PDF libraries see a file: they unpack without a limit,
//! follow forms into themselves and believe every number. See `parse_table/limits.rs`.

use super::super::parse_table::ReadError;
use super::super::parse_table::limits::{MAX_UNPACKED, find, inflate, too_large};
use super::damaged;
use pdf_extract::content::Content;
use pdf_extract::{Dictionary, Document, Object, ObjectId, Stream};
use std::collections::BTreeMap;

/// The number after `key` in a dictionary as text.
fn stated(dict: &[u8], key: &[u8]) -> Vec<u64> {
    let mut out = Vec::new();
    let mut rest = dict;
    while let Some(at) = find(rest, key) {
        rest = &rest[at + key.len()..];
        let digits = rest.trim_ascii_start();
        let end = digits.iter().take_while(|b| b.is_ascii_digit()).count();
        if let Ok(text) = std::str::from_utf8(&digits[..end]) {
            out.push(text.parse().unwrap_or(if end > 0 { u64::MAX } else { 0 }));
        }
    }
    out
}

/// A dictionary with `#46` in its names written as `F`.
fn plain_names(dict: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(dict.len());
    let mut i = 0;
    while i < dict.len() {
        let hex = dict
            .get(i + 1..i + 3)
            .filter(|_| dict[i] == b'#')
            .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        out.push(hex.unwrap_or(dict[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    out
}

/// While loading, the library unpacks the streams that hold other objects.
pub(super) fn before_loading(bytes: &[u8]) -> Result<(), ReadError> {
    let encrypted = find(bytes, b"/Encrypt").is_some();
    let mut left = MAX_UNPACKED;
    let mut at = 0;
    while let Some(found) = find(&bytes[at..], b"stream") {
        let head = &bytes[at..at + found];
        at += found + 6;
        if head.ends_with(b"end") {
            continue;
        }
        let start = head.windows(3).rposition(|w| w == b"obj").unwrap_or(0);
        let dict = plain_names(&head[start..]);
        let has = |word: &[u8]| find(&dict, word).is_some();
        // They become the size of a buffer.
        let sizes: [&[u8]; 3] = [b"/Columns", b"/Colors", b"/BitsPerComponent"];
        if sizes
            .iter()
            .any(|k| stated(&dict, k).iter().any(|n| *n > 100_000))
        {
            return Err(damaged());
        }
        // The widths of the columns in the list of objects. All 0: the list never ends.
        let widths = find(&dict, b"/W[").or_else(|| find(&dict, b"/W ["));
        if let Some(from) = widths {
            let text = String::from_utf8_lossy(&dict[from..]);
            let inside = text.split(['[', ']']).nth(1).unwrap_or("");
            let numbers: Vec<u64> = inside
                .split_whitespace()
                .map(|n| n.parse().unwrap_or(u64::MAX))
                .collect();
            if numbers.iter().all(|n| *n == 0) || numbers.iter().any(|n| *n > 8) {
                return Err(damaged());
            }
        }
        let holds_objects = has(b"ObjStm") || widths.is_some();
        let filters = dict.windows(6).filter(|w| *w == b"Decode").count();
        if holds_objects && (has(b"LZW") || filters - usize::from(has(b"DecodeParms")) > 1) {
            return Err(damaged());
        }
        let data = &bytes[at..];
        let data = data.strip_prefix(b"\r").unwrap_or(data);
        let data = data.strip_prefix(b"\n").unwrap_or(data);
        if encrypted && holds_objects {
            // Its real size can't be known here.
            let length = find(data, b"endstream").unwrap_or(data.len());
            left = left.checked_sub(64 * length).ok_or_else(too_large)?;
        }
        // Two bytes of the zlib format come first.
        let (out, taken) = inflate(data.get(2..).unwrap_or(&[]), MAX_UNPACKED)?;
        let counts = if has(b"Image") && !holds_objects {
            0
        } else {
            out.len()
        };
        left = left.checked_sub(counts + taken).ok_or_else(too_large)?;
    }
    Ok(())
}

/// A stream's data, if that is not more than `limit`.
fn unpacked(stream: &Stream, limit: usize) -> Result<Vec<u8>, ReadError> {
    let mut data = stream.content.clone();
    for filter in stream.filters().unwrap_or_default() {
        data = match filter {
            b"FlateDecode" => inflate(data.get(2..).unwrap_or(&[]), limit)?.0,
            // It grows at most 1,400 times.
            b"LZWDecode" if data.len() > 100_000 => return Err(too_large()),
            b"LZWDecode" | b"ASCII85Decode" => {
                let part = pdf_extract::dictionary! { "Filter" => Object::Name(filter.to_vec()) };
                let part = Stream::new(part, data);
                part.decompressed_content().unwrap_or_default()
            }
            _ => break,
        };
    }
    if data.len() > limit {
        return Err(too_large());
    }
    Ok(data)
}

/// One entry of a table from character codes to text can stand for billions.
fn characters(cmap: &[u8]) -> u64 {
    let mut total = 0u64;
    let mut rest = cmap;
    while let Some(at) = find(rest, b"beginbfrange") {
        rest = &rest[at + 12..];
        let part = &rest[..find(rest, b"endbfrange").unwrap_or(rest.len())];
        let (mut codes, mut in_list) = (Vec::new(), false);
        for word in part.split_inclusive(|b| matches!(b, b'<' | b'>' | b'[' | b']')) {
            match word.last() {
                Some(b'[') => in_list = true,
                Some(b']') => {
                    in_list = false;
                    codes.push(0);
                }
                Some(b'>') if !in_list => {
                    let hex = word.iter().filter_map(|b| char::from(*b).to_digit(16));
                    codes.push(hex.fold(0u32, |n, digit| (n << 4) | digit));
                }
                _ => {}
            }
        }
        for range in codes.chunks_exact(3) {
            total += u64::from(range[1].saturating_sub(range[0])) + 1;
        }
    }
    total
}

/// The pages whose text is hidden behind a picture: a scan that went through text
/// recognition. What the user sees and what zanto would read can differ there.
pub(super) fn after_loading(
    doc: &mut Document,
    pages: &BTreeMap<u32, ObjectId>,
) -> Result<Vec<u32>, ReadError> {
    let (mut left, mut codes) = (MAX_UNPACKED, 0);
    for object in doc.objects.values_mut() {
        let Object::Stream(stream) = object else {
            continue;
        };
        if is_named(&stream.dict, b"Subtype", b"Image") {
            // The library would read pictures as if they were text.
            stream.content.clear();
            stream.dict.remove(b"Filter");
            continue;
        }
        let data = unpacked(stream, left)?;
        left -= data.len();
        codes += characters(&data);
    }
    if codes > 1_000_000 {
        return Err(damaged());
    }

    let doc = &*doc;
    let empty = Dictionary::new();
    let mut walk = Walk {
        doc,
        left: MAX_UNPACKED,
        page_area: 0.0,
        covered: 0.0,
        text: false,
        hidden: false,
    };
    let mut hidden = Vec::new();
    for (number, id) in pages {
        let page = doc.get_dictionary(*id).map_err(|_| damaged())?;
        // A page's settings can come from the pages above it.
        let mut above = vec![page];
        while let Some(parent) = above.last().and_then(|p| walk.dictionary(p, b"Parent")) {
            above.push(parent);
            if above.len() > 100 {
                return Err(damaged());
            }
        }
        let inherited = |key: &[u8]| above.iter().find(|p| p.has(key)).copied();
        let edges = inherited(b"MediaBox").map_or(Vec::new(), |p| walk.numbers(p, b"MediaBox"));
        walk.page_area = match edges[..] {
            [a, b, c, d] => ((c - a) * (d - b)).abs(),
            _ => 612.0 * 792.0,
        };
        (walk.covered, walk.text, walk.hidden) = (0.0, false, false);
        let resources = inherited(b"Resources")
            .and_then(|p| walk.dictionary(p, b"Resources"))
            .unwrap_or(&empty);
        // The same stream can be named any number of times.
        let sizes = doc.get_page_contents(*id).into_iter().filter_map(|id| {
            let stream = doc.get_object(id).ok()?.as_stream().ok()?;
            Some(unpacked(stream, MAX_UNPACKED).map_or(MAX_UNPACKED, |data| data.len()))
        });
        let mut size = 0usize;
        for part in sizes {
            size += part;
            if size > MAX_CONTENT {
                return Err(too_large());
            }
        }
        let content = doc.get_page_content(*id).unwrap_or_default();
        walk.content(&content, resources, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], 0)?;
        if walk.hidden && walk.covers() {
            hidden.push(*number);
        }
    }
    Ok(hidden)
}

/// What draws one page or form.
const MAX_CONTENT: usize = 16 * 1024 * 1024;
/// The parts of it: in memory each takes about 200 bytes. A full page has some ten thousand.
const MAX_PARTS: usize = 1_000_000;
/// Drawings inside each other. The library copies all its settings for each.
const MAX_SAVED: usize = 1000;

fn parts(content: &[u8]) -> usize {
    let is_mark = |b: u8| b"[]<>(){}/".contains(&b);
    let mut before = b' ';
    let starts = |b: &&u8| {
        let starts = is_mark(**b)
            || (!b.is_ascii_whitespace() && (before.is_ascii_whitespace() || is_mark(before)));
        before = **b;
        starts
    };
    content.iter().filter(starts).count()
}

fn is_named(dict: &Dictionary, key: &[u8], name: &[u8]) -> bool {
    dict.get(key)
        .and_then(Object::as_name)
        .is_ok_and(|n| n == name)
}

/// Follows what a page draws, as the library will.
struct Walk<'a> {
    doc: &'a Document,
    left: usize,
    page_area: f64,
    /// The area of the pictures so far.
    covered: f64,
    text: bool,
    /// Invisible text, or text under a picture.
    hidden: bool,
}

type Matrix = [f64; 6];

fn times(a: Matrix, b: Matrix) -> Matrix {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

impl<'a> Walk<'a> {
    fn object(&self, dict: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
        Some(self.doc.dereference(dict.get(key).ok()?).ok()?.1)
    }

    fn dictionary(&self, dict: &'a Dictionary, key: &[u8]) -> Option<&'a Dictionary> {
        self.object(dict, key)?.as_dict().ok()
    }

    fn numbers(&self, dict: &'a Dictionary, key: &[u8]) -> Vec<f64> {
        let list = self.object(dict, key).and_then(|o| o.as_array().ok());
        list.into_iter()
            .flatten()
            .filter_map(|n| Some(f64::from(self.doc.dereference(n).ok()?.1.as_float().ok()?)))
            .collect()
    }

    fn covers(&self) -> bool {
        self.covered >= 0.7 * self.page_area
    }

    fn content(
        &mut self,
        content: &[u8],
        resources: &'a Dictionary,
        start: Matrix,
        depth: usize,
    ) -> Result<(), ReadError> {
        if depth > 20 {
            return Err(damaged());
        }
        if content.len() > MAX_CONTENT || parts(content) > MAX_PARTS {
            return Err(too_large());
        }
        self.left = self
            .left
            .checked_sub(content.len() + 1000)
            .ok_or_else(too_large)?;
        // Broken content is the library's to report.
        let Ok(content) = Content::decode(content) else {
            return Ok(());
        };
        let mut now = (start, 0);
        let mut saved = Vec::new();
        for op in content.operations {
            let numbers: Vec<f64> = op
                .operands
                .iter()
                .filter_map(|o| Some(f64::from(o.as_float().ok()?)))
                .collect();
            match (op.operator.as_str(), numbers.as_slice()) {
                ("q", _) if saved.len() >= MAX_SAVED => return Err(damaged()),
                ("q", _) => saved.push(now),
                ("Q", _) => now = saved.pop().unwrap_or(now),
                ("cm", &[a, b, c, d, e, f]) => now.0 = times([a, b, c, d, e, f], now.0),
                ("Tr", [mode]) => now.1 = *mode as i64,
                ("Tj" | "TJ" | "'" | "\"", _) if op.operands.iter().any(prints) => {
                    self.text = true;
                    self.hidden |= now.1 == 3;
                }
                ("Do", _) => {
                    let name = op.operands.first().and_then(|o| o.as_name().ok());
                    let drawn = name
                        .zip(self.dictionary(resources, b"XObject"))
                        .and_then(|(name, all)| self.object(all, name)?.as_stream().ok());
                    let Some(drawn) = drawn else { continue };
                    if is_named(&drawn.dict, b"Subtype", b"Image") {
                        // One that can be seen through covers nothing.
                        if ![&b"SMask"[..], b"Mask", b"ImageMask"]
                            .iter()
                            .any(|k| drawn.dict.has(k))
                        {
                            let [a, b, c, d, ..] = now.0;
                            self.covered += (a * d - b * c).abs();
                            self.hidden |= self.text && self.covers();
                        }
                        continue;
                    }
                    let own = self
                        .dictionary(&drawn.dict, b"Resources")
                        .unwrap_or(resources);
                    let matrix = match self.numbers(&drawn.dict, b"Matrix")[..] {
                        [a, b, c, d, e, f] => times([a, b, c, d, e, f], now.0),
                        _ => now.0,
                    };
                    let inside = unpacked(drawn, MAX_CONTENT)?;
                    self.content(&inside, own, matrix, depth + 1)?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// Whether a text operand has more than spaces.
fn prints(operand: &Object) -> bool {
    match operand {
        Object::String(text, _) => text.iter().any(|b| !matches!(b, 0 | 3 | b' ')),
        Object::Array(parts) => parts.iter().any(prints),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::super::read_pdf;
    use super::*;
    use pdf_extract::dictionary;

    include!("../testdata/make_pdf.rs");

    /// A one-page PDF with "Tea 5.00", changed by `change`.
    fn pdf(change: impl FnOnce(&mut Document, ObjectId)) -> Vec<u8> {
        let mut doc = Document::load_mem(&make_pdf(&[vec![(40.0, 50.0, "Tea 5.00")]])).unwrap();
        let page = doc.get_pages()[&1];
        change(&mut doc, page);
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        bytes
    }

    fn code(bytes: &[u8]) -> &'static str {
        read_pdf(bytes, None).map_or_else(|e| e.code(), |_| "read")
    }

    fn form(doc: &mut Document, content: Vec<u8>, inside: &[(&str, ObjectId)]) -> ObjectId {
        let mut forms = Dictionary::new();
        for (name, id) in inside {
            forms.set(*name, *id);
        }
        let resources = dictionary! { "XObject" => forms };
        let dict =
            dictionary! { "Type" => "XObject", "Subtype" => "Form", "Resources" => resources };
        let mut stream = Stream::new(dict, content);
        let _ = stream.compress();
        doc.add_object(stream)
    }

    fn draw(doc: &mut Document, page: ObjectId, form: ObjectId) {
        doc.add_xobject(page, "F", form).unwrap();
        doc.add_to_page_content(
            page,
            Content {
                operations: vec![pdf_extract::content::Operation::new("Do", vec!["F".into()])],
            },
        )
        .unwrap();
    }

    #[test]
    fn a_small_pdf_that_unpacks_to_a_lot_is_refused() {
        let bomb = pdf(|doc, page| {
            let id = form(doc, vec![b' '; MAX_UNPACKED + 1], &[]);
            draw(doc, page, id);
        });
        assert!(bomb.len() < 1_000_000);
        assert_eq!(code(&bomb), "too_large");

        // Many small ones that together are too much, and one stream named many times.
        let many = pdf(|doc, _| {
            for _ in 0..30 {
                form(doc, vec![b' '; MAX_UNPACKED / 20], &[]);
            }
        });
        assert_eq!(code(&many), "too_large");
        let named = pdf(|doc, page| {
            let id = form(doc, vec![b' '; MAX_CONTENT / 10], &[]);
            let page = doc.get_object_mut(page).unwrap().as_dict_mut().unwrap();
            page.set("Contents", vec![Object::Reference(id); 1000]);
        });
        assert_eq!(code(&named), "too_large");
    }

    #[test]
    fn many_small_parts_are_refused() {
        let drawn = |content: &str| {
            pdf(|doc, page| {
                let content = content.as_bytes().to_vec();
                doc.change_page_content(page, content).unwrap();
            })
        };
        let text = "BT /F1 10 Tf 40 50 Td (Tea 5.00) Tj ET ";
        assert_eq!(
            code(&drawn(&(text.to_string() + &"q Q ".repeat(1000)))),
            "read"
        );
        assert_eq!(code(&drawn(&"q Q ".repeat(MAX_PARTS))), "too_large");
        assert_eq!(code(&drawn(&"[".repeat(MAX_PARTS + 1))), "too_large");
        assert_eq!(
            code(&drawn(&(text.to_string() + &"q ".repeat(MAX_SAVED + 1)))),
            "damaged"
        );
    }

    #[test]
    fn a_form_that_draws_itself_ends() {
        let itself = pdf(|doc, page| {
            let id = form(doc, b"/F Do".to_vec(), &[]);
            let me = dictionary! { "XObject" => dictionary! { "F" => id } };
            let stream = doc.get_object_mut(id).unwrap().as_stream_mut().unwrap();
            stream.dict.set("Resources", me);
            draw(doc, page, id);
        });
        assert_eq!(code(&itself), "damaged");

        // Ten forms, each drawing the next one a thousand times.
        let laughs = pdf(|doc, page| {
            let mut id = form(doc, b"q Q".to_vec(), &[]);
            for _ in 0..10 {
                id = form(doc, b"/F Do ".repeat(1000), &[("F", id)]);
            }
            draw(doc, page, id);
        });
        assert_eq!(code(&laughs), "too_large");
    }

    #[test]
    fn numbers_that_stand_for_too_much_are_refused() {
        // One range of widths, and one of characters.
        let font = |doc: &mut Document, key: &str, value: Object| {
            let mut font = dictionary! { "Type" => "Font", "Subtype" => "CIDFontType2" };
            font.set(key, value);
            doc.add_object(font);
        };
        let widths = |last: i64| Object::from(vec![0.into(), last.into(), 500.into()]);
        assert_eq!(code(&pdf(|doc, _| font(doc, "W", widths(65_535)))), "read");
        assert_eq!(
            code(&pdf(|doc, _| font(doc, "W", widths(65_536)))),
            "damaged"
        );
        assert_eq!(
            code(&pdf(|doc, _| font(doc, "W", widths(i64::MAX)))),
            "damaged"
        );
        let two = pdf(|doc, _| {
            font(doc, "W", widths(40_000));
            font(doc, "W", widths(40_000));
        });
        assert_eq!(code(&two), "damaged");

        let cmap = |last: &str| {
            let text = format!("1 beginbfrange <0000> <{last}> <0041> endbfrange");
            pdf(|doc, _| {
                doc.add_object(Stream::new(Dictionary::new(), text.into_bytes()));
            })
        };
        assert_eq!(
            (code(&cmap("00ff")), code(&cmap("ffffffff"))),
            ("read", "damaged")
        );

        // The list of objects: rows of no width, and a buffer of any size.
        for bad in [
            "/W[0 0 0]/Index[0 99999999999]",
            "/W [1 99999999999 1]",
            "/#57[0 0 0]",
            "/W[1 2 1]/Filter/FlateDecode/DecodeParms<</Predictor 12/Columns 99999999999>>",
        ] {
            let text = format!(
                "%PDF-1.5\n1 0 obj<</Type/XRef/Size 1{bad}>>stream\nx\nendstream endobj\nstartxref\n9\n%%EOF"
            );
            assert_eq!(code(text.as_bytes()), "damaged", "{bad}");
        }
    }

    #[test]
    fn a_page_above_itself_is_refused() {
        let circle = pdf(|doc, page| {
            let dict = doc.get_object_mut(page).unwrap().as_dict_mut().unwrap();
            let above = dict.get(b"Parent").unwrap().as_reference().unwrap();
            dict.remove(b"MediaBox");
            let above = doc.get_object_mut(above).unwrap().as_dict_mut().unwrap();
            above.set("Parent", page);
        });
        assert_eq!(code(&circle), "damaged");
    }

    /// A page drawn by `content`, with a picture `P` and one that can be seen through, `S`.
    fn picture(content: &str) -> Vec<u8> {
        pdf(|doc, page| {
            for (name, key) in [("P", "X"), ("S", "SMask")] {
                let mut image = dictionary! { "Type" => "XObject", "Subtype" => "Image", "Width" => 1,
                "Height" => 1, "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8 };
                image.set(key, 0);
                let id = doc.add_object(Stream::new(image, vec![0]));
                doc.add_xobject(page, name, id).unwrap();
            }
            doc.change_page_content(page, content.as_bytes().to_vec())
                .unwrap();
        })
    }

    #[test]
    fn a_scan_with_hidden_text_is_a_scan() {
        let text = |mode: u8| format!("BT {mode} Tr /F1 10 Tf 40 50 Td (Tea 5.00) Tj ET");
        let full = "q 600 0 0 800 0 0 cm /P Do Q";
        assert_eq!(code(&picture(&format!("{full} {}", text(3)))), "no_text");
        assert_eq!(code(&picture(&format!("{} {full}", text(3)))), "no_text");
        // Text that a picture was drawn over.
        assert_eq!(code(&picture(&format!("{} {full}", text(0)))), "no_text");
        // In strips.
        let strips: String = (0..8)
            .map(|i| format!("q 600 0 0 100 0 {} cm /P Do Q ", 100 * i))
            .collect();
        assert_eq!(code(&picture(&format!("{strips} {}", text(3)))), "no_text");

        // Paper in the background, a logo, a watermark: the text can be seen.
        assert_eq!(code(&picture(&format!("{full} {}", text(0)))), "read");
        let logo = "q 60 0 0 80 0 0 cm /P Do Q";
        assert_eq!(code(&picture(&format!("{} {logo}", text(0)))), "read");
        assert_eq!(
            code(&picture(&format!(
                "{} {}",
                text(0),
                full.replace("/P", "/S")
            ))),
            "read"
        );
    }

    #[test]
    fn a_cut_or_changed_file_never_breaks_the_reader() {
        let good = pdf(|doc, page| {
            let id = form(doc, b"BT /F1 10 Tf 40 90 Td (Form) Tj ET".to_vec(), &[]);
            draw(doc, page, id);
            doc.compress();
        });
        for i in (0..good.len()).step_by(37) {
            let _ = read_pdf(&good[..i], None);
            for byte in [b'0', b'9', 0xFF] {
                let mut changed = good.clone();
                changed[i] = byte;
                let _ = read_pdf(&changed, None);
            }
        }
    }
}
