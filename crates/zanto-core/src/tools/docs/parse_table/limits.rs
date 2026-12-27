//! Statement files come from outside. The libraries that read them trust the numbers a file
//! states, so a small file could fill the memory or never end, and neither can be caught
//! afterwards. This is checked before a library sees the file.

use super::ReadError;

/// What all packed parts of a file may hold together. Less in tests, which pack that much.
pub(in crate::tools::docs) const MAX_UNPACKED: usize =
    if cfg!(test) { 32 } else { 256 } * 1024 * 1024;
/// Rows times columns of a sheet.
pub(super) const MAX_CELLS: u64 = 2_000_000;

pub(in crate::tools::docs) fn too_large() -> ReadError {
    ReadError::TooLarge("This file is too large when unpacked.".to_string())
}

pub(super) fn sheet_too_large() -> ReadError {
    ReadError::TooLarge(
        "This sheet is too large. Copy the payments to a new file and import that.".to_string(),
    )
}

fn damaged() -> ReadError {
    ReadError::Damaged("This spreadsheet is damaged.".to_string())
}

pub(in crate::tools::docs) fn find(bytes: &[u8], what: &[u8]) -> Option<usize> {
    bytes.windows(what.len()).position(|w| w == what)
}

fn u16_at(b: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize)
}

fn u32_at(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize)
}

// ---- DEFLATE (RFC 1951), because the libraries unpack without a limit ----

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    hold: u32,
    count: u32,
}

impl Bits<'_> {
    fn take(&mut self, n: u32) -> Option<usize> {
        while self.count < n {
            self.hold |= u32::from(*self.data.get(self.at)?) << self.count;
            self.at += 1;
            self.count += 8;
        }
        let value = self.hold & ((1 << n) - 1);
        self.hold >>= n;
        self.count -= n;
        Some(value as usize)
    }
}

struct Codes {
    counts: [usize; 16],
    symbols: Vec<usize>,
}

impl Codes {
    fn new(lengths: &[usize]) -> Self {
        let mut counts = [0; 16];
        lengths.iter().for_each(|l| counts[*l] += 1);
        counts[0] = 0;
        let mut symbols: Vec<usize> = (0..lengths.len()).filter(|s| lengths[*s] > 0).collect();
        symbols.sort_by_key(|s| lengths[*s]);
        Self { counts, symbols }
    }

    fn read(&self, bits: &mut Bits) -> Option<usize> {
        let (mut code, mut first, mut index) = (0, 0, 0);
        for count in &self.counts[1..] {
            code |= bits.take(1)?;
            if code < first + count {
                return self.symbols.get(index + code - first).copied();
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

/// The unpacked data and how many bytes it took. Broken data ends early, as it does in the
/// libraries.
pub(in crate::tools::docs) fn inflate(
    data: &[u8],
    limit: usize,
) -> Result<(Vec<u8>, usize), ReadError> {
    let (mut out, mut bits) = (
        Vec::new(),
        Bits {
            data,
            at: 0,
            hold: 0,
            count: 0,
        },
    );
    // `None`: broken, or over the limit.
    let _ = blocks(&mut bits, &mut out, limit);
    if out.len() > limit {
        return Err(too_large());
    }
    Ok((out, bits.at))
}

fn blocks(bits: &mut Bits, out: &mut Vec<u8>, limit: usize) -> Option<()> {
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    loop {
        let last = bits.take(1)? == 1;
        let (literals, distances) = match bits.take(2)? {
            0 => {
                (bits.hold, bits.count) = (0, 0);
                let length = u16_at(bits.data, bits.at)?;
                bits.at += 4;
                out.extend_from_slice(bits.data.get(bits.at..bits.at + length)?);
                bits.at += length;
                (None, None)
            }
            1 => {
                let mut lengths = [8; 288];
                lengths[144..256].fill(9);
                lengths[256..280].fill(7);
                (Some(Codes::new(&lengths)), Some(Codes::new(&[5; 30])))
            }
            2 => {
                let (literals, distances) = (bits.take(5)? + 257, bits.take(5)? + 1);
                let count = bits.take(4)? + 4;
                let mut lengths = [0; 19];
                for at in &ORDER[..count] {
                    lengths[*at] = bits.take(3)?;
                }
                let codes = Codes::new(&lengths);
                let mut lengths: Vec<usize> = Vec::new();
                while lengths.len() < literals + distances {
                    let (value, times) = match codes.read(bits)? {
                        16 => (*lengths.last()?, 3 + bits.take(2)?),
                        17 => (0, 3 + bits.take(3)?),
                        18 => (0, 11 + bits.take(7)?),
                        length => (length, 1),
                    };
                    lengths.extend(std::iter::repeat_n(value, times));
                }
                (
                    Some(Codes::new(&lengths[..literals])),
                    Some(Codes::new(&lengths[literals..literals + distances])),
                )
            }
            _ => return None,
        };
        if let (Some(literals), Some(distances)) = (literals, distances) {
            symbols(bits, out, limit, &literals, &distances)?;
        }
        if last || out.len() > limit {
            return Some(());
        }
    }
}

fn symbols(
    bits: &mut Bits,
    out: &mut Vec<u8>,
    limit: usize,
    literals: &Codes,
    distances: &Codes,
) -> Option<()> {
    while out.len() <= limit {
        let length = match literals.read(bits)? {
            byte @ 0..=255 => {
                out.push(byte as u8);
                continue;
            }
            256 => break,
            symbol @ 257..=264 => symbol - 254,
            285 => 258,
            symbol @ 265..=284 => {
                let extra = (symbol - 261) / 4;
                ((4 + (symbol - 265) % 4) << extra) + 3 + bits.take(extra as u32)?
            }
            _ => return None,
        };
        let distance = match distances.read(bits)? {
            symbol @ 0..=3 => symbol + 1,
            symbol => {
                let extra = symbol / 2 - 1;
                ((2 + symbol % 2) << extra) + 1 + bits.take(extra as u32)?
            }
        };
        let from = out.len().checked_sub(distance)?;
        for i in from..from + length {
            out.push(out[i]);
        }
    }
    Some(())
}

// ---- spreadsheets ----

/// Refuse a zip file (xlsx, xlsb, ods) that unpacks to too much, or that asks for too much
/// memory in one of its tables.
pub(super) fn check_zip(bytes: &[u8]) -> Result<(), ReadError> {
    states_too_much(bytes)?;
    let mut left = MAX_UNPACKED;
    let mut at = 0;
    // Every entry the library can open starts with this mark, wherever the directory of the
    // file says it is.
    while let Some(found) = find(&bytes[at..], b"PK\x03\x04") {
        let start = at + found;
        at = start + 4;
        let (Some(name), Some(extra)) = (u16_at(bytes, start + 26), u16_at(bytes, start + 28))
        else {
            break;
        };
        let data = bytes.get(start + 30 + name + extra..).unwrap_or(&[]);
        let (out, taken) = inflate(data, left)?;
        states_too_much(&out)?;
        left = left
            .checked_sub(out.len() + taken)
            .filter(|left| *left > 0)
            .ok_or_else(too_large)?;
    }
    Ok(())
}

fn number(text: &[u8]) -> u64 {
    text.iter()
        .take_while(|b| b.is_ascii_digit())
        .fold(0u64, |n, b| {
            n.saturating_mul(10).saturating_add(u64::from(b - b'0'))
        })
}

/// The number after `name="` in an XML tag.
fn attribute(tag: &[u8], name: &[u8]) -> Option<u64> {
    let rest = match name {
        [] => tag,
        _ => &tag[find(tag, name)? + name.len()..],
    };
    let digits = rest.iter().position(u8::is_ascii_digit)?;
    Some(number(&rest[digits..]))
}

fn states_too_much(xml: &[u8]) -> Result<(), ReadError> {
    let mut rest = xml;
    while let Some(at) = find(rest, b"uniqueCount") {
        rest = &rest[at + 11..];
        if attribute(&rest[..rest.len().min(40)], b"").is_some_and(|n| n > 10_000_000) {
            return Err(damaged());
        }
    }
    if find(xml, b"<table:table-row").is_none() {
        return Ok(());
    }
    // ODS: one tag can stand for many cells.
    let (mut before, mut rows, mut waiting, mut widest) = (0u64, 0u64, 0u64, 0u64);
    let (mut repeated, mut column, mut width) = (1u64, 0u64, 0u64);
    for tag in xml.split(|b| *b == b'<').skip(1) {
        let tag = &tag[..tag.iter().position(|b| *b == b'>').unwrap_or(tag.len())];
        if tag.starts_with(b"table:table ") || tag == b"table:table" {
            before += rows * widest;
            (rows, waiting, widest) = (0, 0, 0);
        } else if tag.starts_with(b"table:table-row") {
            repeated = attribute(tag, b"number-rows-repeated").unwrap_or(1);
            (column, width) = (0, 0);
        } else if tag.starts_with(b"table:table-cell") || tag.starts_with(b"table:covered") {
            column = column.saturating_add(attribute(tag, b"number-columns-repeated").unwrap_or(1));
            if !tag.ends_with(b"/") || find(tag, b"office:").is_some() {
                width = column;
            }
        } else if tag == b"/table:table-row" {
            waiting = waiting.saturating_add(repeated);
            if width > 0 {
                rows = rows.saturating_add(waiting);
                (waiting, widest) = (0, widest.max(width));
            }
            if before + rows.saturating_mul(widest) > MAX_CELLS {
                return Err(sheet_too_large());
            }
        }
    }
    Ok(())
}

const END_OF_CHAIN: usize = 0xFFFF_FFFE;

/// Refuse an old Excel file whose sectors go round in circles, or whose cells are spread
/// over too large an area.
pub(super) fn check_xls(bytes: &[u8]) -> Result<(), ReadError> {
    let size = if u16_at(bytes, 30) == Some(12) {
        4096
    } else {
        512
    };
    let sectors = bytes.len() / size;
    let sector = |id: usize| -> &[u8] {
        let start = id.saturating_add(1).saturating_mul(size);
        bytes
            .get(start..bytes.len().min(start.saturating_add(size)))
            .unwrap_or(&[])
    };
    let words =
        |b: &[u8]| -> Vec<usize> { (0..b.len() / 4).filter_map(|i| u32_at(b, 4 * i)).collect() };

    // The list of sectors that hold the sector table, itself a chain.
    let mut lists = words(bytes.get(76..512).ok_or_else(damaged)?);
    let mut next = u32_at(bytes, 68).ok_or_else(damaged)?;
    let mut steps = 0;
    while next < 0xFFFF_FFFA {
        steps += 1;
        let list = words(sector(next));
        let Some((last, ids)) = list.split_last().filter(|_| steps <= sectors) else {
            return Err(damaged());
        };
        lists.extend(ids);
        next = *last;
    }
    let mut table: Vec<usize> = Vec::new();
    for id in lists.into_iter().filter(|id| *id < 0xFFFF_FFFC) {
        table.extend(words(sector(id)));
        if table.len() > 2 * sectors + size {
            return Err(damaged());
        }
    }
    no_circles(&table)?;
    let chain = |start: usize| -> Vec<u8> {
        let (mut out, mut id) = (Vec::new(), start);
        while id != END_OF_CHAIN && !sector(id).is_empty() {
            out.extend_from_slice(sector(id));
            id = table.get(id).copied().unwrap_or(END_OF_CHAIN);
        }
        out
    };

    // Small streams are in sectors of 64 bytes, with a table of their own.
    let small_table = words(&chain(u32_at(bytes, 60).ok_or_else(damaged)?));
    no_circles(&small_table)?;
    let directory = chain(u32_at(bytes, 48).ok_or_else(damaged)?);
    let small = u32_at(&directory, 116).map_or(Vec::new(), &chain);
    for entry in directory.chunks_exact(128) {
        let name: Vec<u8> = entry[..64].iter().copied().filter(|b| *b != 0).collect();
        if !(name.eq_ignore_ascii_case(b"workbook") || name.eq_ignore_ascii_case(b"book")) {
            continue;
        }
        let (Some(start), Some(length)) = (u32_at(entry, 116), u32_at(entry, 120)) else {
            continue;
        };
        let mut stream = Vec::new();
        if length < 4096 {
            let mut id = start;
            while let Some(part) = id
                .checked_mul(64)
                .and_then(|at| small.get(at..small.len().min(at + 64)))
            {
                stream.extend_from_slice(part);
                match small_table.get(id) {
                    Some(next) if *next != END_OF_CHAIN => id = *next,
                    _ => break,
                }
            }
        } else {
            stream = chain(start);
        }
        stream.truncate(length);
        check_cells(&stream)?;
    }
    Ok(())
}

/// Each entry names the next one. Following them has to end.
fn no_circles(next: &[usize]) -> Result<(), ReadError> {
    let mut seen_from = vec![usize::MAX; next.len()];
    for start in 0..next.len() {
        let mut at = start;
        while at < next.len() && seen_from[at] == usize::MAX {
            seen_from[at] = start;
            at = next[at];
        }
        if at < next.len() && seen_from[at] == start {
            return Err(damaged());
        }
    }
    Ok(())
}

/// The records of an old Excel file: kind and data, until its end mark.
fn records(mut stream: &[u8]) -> impl Iterator<Item = (usize, &[u8])> {
    std::iter::from_fn(move || {
        let kind = u16_at(stream, 0).filter(|kind| *kind != 0x000A)?;
        let end = 4 + u16_at(stream, 2)?;
        let data = stream.get(4..end)?;
        stream = &stream[end..];
        Some((kind, data))
    })
}

fn check_cells(stream: &[u8]) -> Result<(), ReadError> {
    let mut total = 0u64;
    for (_, sheet) in records(stream).filter(|(kind, _)| *kind == 0x0085) {
        let start = u32_at(sheet, 0).unwrap_or(0);
        let (mut rows, mut columns) = ((usize::MAX, 0), (usize::MAX, 0));
        for (kind, data) in records(stream.get(start..).unwrap_or(&[])) {
            if kind == 0x0200 {
                // The size the sheet states. A whole empty sheet has 16.7 million cells.
                let (first, end, columns) = match data.len() {
                    14 => (u32_at(data, 0), u32_at(data, 4), 8),
                    _ => (u16_at(data, 0), u16_at(data, 2), 4),
                };
                let across = (u16_at(data, columns + 2).unwrap_or(0) as u64).max(1);
                let down = (end.unwrap_or(0) as u64).wrapping_sub(first.unwrap_or(0) as u64);
                if down.saturating_mul(across) > 17_000_000 {
                    return Err(damaged());
                }
            }
            if matches!(
                kind,
                0x0203 | 0x0204 | 0x0205 | 0x027E | 0x00FD | 0x00BD | 0x0006
            ) {
                let (Some(row), Some(column)) = (u16_at(data, 0), u16_at(data, 2)) else {
                    continue;
                };
                // 0x00BD holds several cells, 6 bytes each.
                let last = column + if kind == 0x00BD { data.len() / 6 } else { 0 };
                rows = (rows.0.min(row), rows.1.max(row));
                columns = (columns.0.min(column), columns.1.max(last));
            }
        }
        if rows.0 <= rows.1 {
            total += (rows.1 - rows.0 + 1) as u64 * (columns.1 - columns.0 + 1) as u64;
        }
        if total > MAX_CELLS {
            return Err(sheet_too_large());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::read_table;
    use super::*;
    use pdf_extract::{Stream, dictionary};

    /// `data` as DEFLATE.
    fn packed(data: Vec<u8>) -> Vec<u8> {
        let mut stream = Stream::new(dictionary! {}, data);
        stream.compress().unwrap();
        assert!(stream.dict.has(b"Filter"), "too short to be packed");
        stream.content[2..].to_vec()
    }

    /// A zip file: each entry is a name and its packed data.
    fn zip(entries: &[(&str, Vec<u8>, usize)]) -> Vec<u8> {
        let (mut out, mut directory) = (Vec::new(), Vec::new());
        for (name, data, size) in entries {
            let mut head = vec![20, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            head.extend((data.len() as u32).to_le_bytes());
            head.extend((*size as u32).to_le_bytes());
            head.extend([name.len() as u8, 0, 0, 0]);
            directory.extend(b"PK\x01\x02\x14\0");
            directory.extend(&head);
            directory.extend([0; 10]);
            directory.extend((out.len() as u32).to_le_bytes());
            directory.extend(name.bytes());
            out.extend(b"PK\x03\x04");
            out.extend(head);
            out.extend(name.bytes());
            out.extend(data);
        }
        let start = out.len() as u32;
        let count = entries.len() as u8;
        out.extend(&directory);
        out.extend(b"PK\x05\x06\0\0\0\0");
        out.extend([count, 0, count, 0]);
        out.extend((directory.len() as u32).to_le_bytes());
        out.extend(start.to_le_bytes());
        out.extend([0, 0]);
        out
    }

    fn xlsx(sheet: &str, strings: &str) -> Vec<u8> {
        const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let entry = |name, text: &str| {
            let text = text.to_string() + &" ".repeat(200);
            (name, packed(text.clone().into_bytes()), text.len())
        };
        zip(&[
            entry(
                "xl/workbook.xml",
                &format!(
                    "<workbook xmlns:r=\"{R}\"><sheets><sheet name=\"A\" sheetId=\"1\" r:id=\"r1\"/></sheets></workbook>"
                ),
            ),
            entry(
                "xl/_rels/workbook.xml.rels",
                &format!(
                    "<Relationships><Relationship Id=\"r1\" Type=\"{R}/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>"
                ),
            ),
            entry("xl/sharedStrings.xml", strings),
            entry(
                "xl/worksheets/sheet1.xml",
                &format!("<worksheet><sheetData>{sheet}</sheetData></worksheet>"),
            ),
        ])
    }

    fn code(name: &str, bytes: &[u8]) -> &'static str {
        read_table(name, bytes, None).map_or_else(|e| e.code(), |_| "read")
    }

    #[test]
    fn unpacks_what_the_library_packed() {
        // Text, repeats and noise: all kinds of blocks.
        let mut data: Vec<u8> = (0..60_000u32).map(|i| (i * i / 7 % 251) as u8).collect();
        data.extend(b"Date,Description,Amount\n".repeat(500));
        data.extend(vec![0; 100_000]);
        assert_eq!(inflate(&packed(data.clone()), data.len()).unwrap().0, data);
        // The shortest kind of block.
        assert_eq!(inflate(&packed(vec![7; 90]), 90).unwrap().0, [7; 90]);
        assert!(inflate(&packed(data.clone()), data.len() - 1).is_err());
        assert_eq!(inflate(b"\xff\xff", 9).unwrap().0, b"");
        assert_eq!(inflate(b"", 9).unwrap().0, b"");
    }

    #[test]
    fn a_small_spreadsheet_that_unpacks_to_a_lot_is_refused() {
        let cell = "<row r=\"1\"><c r=\"A1\"><v>1</v></c></row>";
        assert_eq!(
            code("a.xlsx", &xlsx(cell, "<sst uniqueCount=\"0\"></sst>")),
            "read"
        );
        let mut bomb = xlsx(cell, "<sst></sst>");
        let big = packed(vec![b' '; MAX_UNPACKED + 1]);
        assert!(big.len() < 1_000_000);
        bomb.extend(zip(&[("xl/styles.xml", big, MAX_UNPACKED + 1)]));
        assert_eq!(code("a.xlsx", &bomb), "too_large");
        // A stated count alone sets the memory aside.
        let count = "<sst count=\"1\" uniqueCount=\"99999999999999\"></sst>";
        assert_eq!(code("a.xlsx", &xlsx(cell, count)), "damaged");
    }

    #[test]
    fn cells_in_far_corners_are_no_block() {
        let far = "<row r=\"1\"><c r=\"A1\"><v>1</v></c></row><row r=\"1048576\"><c r=\"XFD1048576\"><v>2</v></c></row>";
        let table = read_table("a.xlsx", &xlsx(far, "<sst></sst>"), None).unwrap();
        assert_eq!(table.lines.len(), 2);
        let rows: String = (1..200)
            .map(|r| {
                format!(
                    "<row r=\"{r}\"><c r=\"XFD{r}\"><v>1</v></c><c r=\"A{r}\"><v>1</v></c></row>"
                )
            })
            .collect();
        assert_eq!(code("a.xlsx", &xlsx(&rows, "<sst></sst>")), "too_large");

        let ods = "<table:table table:name=\"A\"><table:table-row table:number-rows-repeated=\"60000\"><table:table-cell table:number-columns-repeated=\"16000\"/><table:table-cell office:value=\"1\"/></table:table-row></table:table>";
        assert!(states_too_much(ods.as_bytes()).is_err());
        // An empty rest of a sheet is normal.
        let normal = ods.replace("office:value=\"1\"", "");
        assert!(states_too_much(normal.as_bytes()).is_ok());
    }

    /// An old Excel file with one sheet that has `records` in it.
    fn xls(records: &[(u16, &[u8])]) -> Vec<u8> {
        let record = |kind: u16, data: &[u8]| {
            let mut out = kind.to_le_bytes().to_vec();
            out.extend((data.len() as u16).to_le_bytes());
            out.extend(data);
            out
        };
        let bof = record(0x0809, &[0, 6, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let sheet = |start: u32| {
            record(
                0x0085,
                &[&start.to_le_bytes()[..], &[0, 0, 1, 0, b'A']].concat(),
            )
        };
        let start = bof.len() + sheet(0).len() + 4;
        let mut book = [bof.clone(), sheet(start as u32), record(0x000A, &[]), bof].concat();
        for (kind, data) in records {
            book.extend(record(*kind, data));
        }
        book.extend(record(0x000A, &[]));
        book.resize(4096, 0);

        let word = |n: u32| n.to_le_bytes();
        let mut head = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1".to_vec();
        head.resize(24, 0);
        head.extend([0x3E, 0, 3, 0, 0xFE, 0xFF, 9, 0, 6, 0]);
        head.resize(44, 0);
        for n in [1, 1, 0, 4096, 0xFFFF_FFFE, 0, 0xFFFF_FFFE, 0, 0] {
            head.extend(word(n));
        }
        head.resize(512, 0xFF);
        // Sector 0: the table. 1: the directory. 2 to 9: the workbook.
        let mut table: Vec<u8> = [0xFFFF_FFFD, 0xFFFF_FFFE]
            .into_iter()
            .flat_map(word)
            .collect();
        (3..10).for_each(|n| table.extend(word(n)));
        table.extend(word(0xFFFF_FFFE));
        table.resize(512, 0xFF);
        let mut directory = Vec::new();
        for (name, start, length) in [("Root Entry", 0xFFFF_FFFE, 0), ("Workbook", 2, 4096)] {
            let mut entry: Vec<u8> = name.bytes().flat_map(|b| [b, 0]).collect();
            entry.resize(116, 0);
            entry.extend(word(start));
            entry.extend(word(length));
            entry.resize(128, 0);
            directory.extend(entry);
        }
        directory.resize(512, 0);
        [head, table, directory, book].concat()
    }

    /// Row, column and the number 12.5.
    fn number_at(row: u16, column: u16) -> Vec<u8> {
        let place = [row.to_le_bytes(), column.to_le_bytes(), [0, 0]].concat();
        [place, 12.5f64.to_le_bytes().to_vec()].concat()
    }

    #[test]
    fn an_old_excel_file_is_read_and_a_hostile_one_refused() {
        let good = xls(&[(0x0203, &number_at(0, 0)), (0x0203, &number_at(2, 1))]);
        let table = read_table("a.xls", &good, None).unwrap();
        let rows: Vec<Vec<&str>> = table
            .lines
            .iter()
            .map(|l| l.cells.iter().map(|c| c.text.as_str()).collect())
            .collect();
        assert_eq!(rows, [["12.5", ""], ["", "12.5"]]);

        let far = xls(&[
            (0x0203, &number_at(0, 0)),
            (0x0203, &number_at(65535, 65535)),
        ]);
        assert_eq!(code("a.xls", &far), "too_large");
        let stated = [[0; 4], [255; 4], [0, 0, 0, 1], [0; 4]].concat();
        assert_eq!(code("a.xls", &xls(&[(0x0200, &stated[..14])])), "damaged");

        // The workbook's sectors in a circle, and the list of the table's sectors.
        let mut circle = good.clone();
        circle[512 + 4 * 9..][..4].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(code("a.xls", &circle), "damaged");
        let mut circle = good.clone();
        circle[68..72].copy_from_slice(&0u32.to_le_bytes());
        circle[512 + 508..][..4].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(code("a.xls", &circle), "damaged");
    }

    #[test]
    fn a_cut_or_changed_file_never_breaks_the_reader() {
        let cell = "<row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"B1\"><v>1.5</v></c></row>";
        for (name, good) in [
            (
                "a.xlsx",
                xlsx(cell, "<sst uniqueCount=\"1\"><si><t>Tea</t></si></sst>"),
            ),
            (
                "a.xls",
                xls(&[(0x0203, &number_at(0, 0)), (0x0203, &number_at(2, 1))]),
            ),
        ] {
            assert_eq!(code(name, &good), "read");
            for i in (0..good.len()).step_by(29) {
                let _ = read_table(name, &good[..i], None);
                for byte in [0, 0xFF, good[i] ^ 0x10] {
                    let mut changed = good.clone();
                    changed[i] = byte;
                    let _ = read_table(name, &changed, None);
                }
            }
        }
    }
}
