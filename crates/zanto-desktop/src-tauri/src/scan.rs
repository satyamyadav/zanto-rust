//! Scanned statements: macOS reads each page at three sizes (`scan/scan.swift`), the three
//! vote on every number, and what they don't agree on is marked for the user. The words then
//! go to the same table reader as a PDF with text. Nothing leaves the Mac.
//!
//! Everything but the reading of the pages is plain Rust, tested with typed-in words.

use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use zanto_core::tools::docs::parse_table::Table;
use zanto_core::tools::docs::pdf_table::{table_from_words, Word};

/// The sizes a page is read at, times 300 dpi.
const ZOOMS: [f64; 3] = [0.8, 1.0, 1.25];
/// More doubtful numbers than this in 100, and the scan is refused.
const MAX_DOUBTFUL: usize = 15;
const TOO_FAINT: &str = "This scan is too faint to read safely. Scan it again at 300 dpi, or ask your bank's website for the PDF or CSV.";
const CANCELLED: &str = "Reading was cancelled.";

/// A number the readings don't agree on, at its place.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Doubt {
    pub page: u32,
    pub y: f64,
    pub why: String,
}

/// One way to read the file.
pub(crate) struct Variant {
    pub table: Table,
    pub doubts: Vec<Doubt>,
    numbers: usize,
    doubtful: usize,
}

impl Variant {
    pub(crate) fn too_faint(&self) -> Option<&'static str> {
        (self.numbers == 0 || self.doubtful * 100 > self.numbers * MAX_DOUBTFUL)
            .then_some(TOO_FAINT)
    }
}

/// The straightened page, for the screen.
#[derive(Debug, Clone)]
pub(crate) struct Picture {
    /// In points, like the places of the words.
    pub width: f64,
    pub height: f64,
    /// Base64.
    pub jpeg: String,
}

pub(crate) struct Scan {
    pub variants: Vec<Variant>,
    pub pictures: Vec<Picture>,
}

#[cfg(test)]
impl Variant {
    /// A reading typed in by a test, with every number agreed on but `doubts`.
    pub(crate) fn typed(words: &[Word], doubts: Vec<Doubt>) -> Self {
        Variant {
            table: table_from_words(words),
            numbers: 100,
            doubtful: doubts.len(),
            doubts,
        }
    }
}

// ---- reading, one file at a time ----

/// Counts the presses of "Cancel": a reading that began before one stops.
static CANCELS: AtomicU64 = AtomicU64::new(0);
/// The last readings by SHA-256: a file is read again for each answer and for the import,
/// which has to store exactly what the user saw.
static READ: Mutex<Vec<(String, Arc<Scan>)>> = Mutex::new(Vec::new());
const KEPT: usize = 8;

pub(crate) fn cancel() {
    CANCELS.fetch_add(1, Ordering::SeqCst);
}

/// Stops at the next page after `cancel`. Slow: run it off the async threads.
pub(crate) fn scan(bytes: &[u8], password: Option<&str>) -> Result<Arc<Scan>, String> {
    let began = CANCELS.load(Ordering::SeqCst);
    let cancelled = || CANCELS.load(Ordering::SeqCst) != began;
    let key = format!("{:x}", Sha256::digest(bytes));
    let mut kept = READ.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, scan)) = kept.iter().find(|(k, _)| *k == key) {
        return Ok(scan.clone());
    }
    if cancelled() {
        return Err(CANCELLED.into());
    }
    let pages = zanto_core::tools::docs::pdf_table::check_scan(bytes, password)
        .map_err(|e| e.to_string())?;
    let scan = Arc::new(read(bytes, password, pages, &cancelled)?);
    kept.push((key, scan.clone()));
    if kept.len() > KEPT {
        kept.remove(0);
    }
    Ok(scan)
}

#[cfg(not(target_os = "macos"))]
fn read(_: &[u8], _: Option<&str>, _: usize, _: &dyn Fn() -> bool) -> Result<Scan, String> {
    Err("This PDF is a scan. zanto can only read scans on a Mac. Ask your bank's website for the PDF or CSV.".into())
}

#[cfg(target_os = "macos")]
mod system {
    use std::ffi::{c_char, CStr};

    extern "C" {
        pub fn zanto_scan_read(
            data: *const u8,
            length: usize,
            password: *const c_char,
            page: i32,
            zooms: *const f64,
            count: usize,
        ) -> *mut c_char;
        pub fn zanto_scan_draw(
            data: *const u8,
            length: usize,
            password: *const c_char,
            page: i32,
            turn: f64,
        ) -> *mut c_char;
        pub fn zanto_scan_pages(data: *const u8, length: usize, password: *const c_char) -> i32;
        pub fn zanto_scan_free(s: *mut c_char);
    }

    /// Takes over a string of the Swift side.
    pub fn take(s: *mut c_char) -> Option<String> {
        if s.is_null() {
            return None;
        }
        // SAFETY: not null, ends in 0 (`strdup`), and is freed once, here.
        unsafe {
            let text = CStr::from_ptr(s).to_string_lossy().into_owned();
            zanto_scan_free(s);
            Some(text)
        }
    }
}

#[cfg(target_os = "macos")]
fn read(
    bytes: &[u8],
    password: Option<&str>,
    pages: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<Scan, String> {
    use system::*;
    const DAMAGED: &str = "This PDF is damaged.";
    let password = password
        .map(std::ffi::CString::new)
        .transpose()
        .map_err(|_| "The password is not correct.")?;
    let password = password.as_ref().map_or(std::ptr::null(), |p| p.as_ptr());
    let (data, length) = (bytes.as_ptr(), bytes.len());
    // SAFETY: `data` and `password` live longer than these calls, which only read them.
    let found = unsafe { zanto_scan_pages(data, length, password) };
    if usize::try_from(found) != Ok(pages) {
        return Err(DAMAGED.into());
    }
    let mut readings: [Vec<Seen>; 3] = Default::default();
    let mut pictures = Vec::new();
    for page in 0..pages {
        if cancelled() {
            return Err(CANCELLED.into());
        }
        // SAFETY: as above; `ZOOMS` is read up to its length.
        let text = take(unsafe {
            zanto_scan_read(
                data,
                length,
                password,
                page as i32,
                ZOOMS.as_ptr(),
                ZOOMS.len(),
            )
        });
        let text = text.ok_or(DAMAGED)?;
        let mut turn = 0.0;
        for line in text.lines() {
            let f: Vec<&str> = line.splitn(6, '\t').collect();
            let number = |i: usize| {
                f.get(i)
                    .and_then(|t| t.parse::<f64>().ok())
                    .filter(|n| n.is_finite())
            };
            if f[0] == "turn" {
                turn = number(1).unwrap_or(0.0);
                continue;
            }
            let (Ok(z), Some(y), Some(x0), Some(x1), Some(h), Some(text)) = (
                f[0].parse::<usize>(),
                number(1),
                number(2),
                number(3),
                number(4),
                f.get(5),
            ) else {
                continue;
            };
            if let Some(reading) = readings.get_mut(z) {
                reading.push(Seen {
                    page: page as u32 + 1,
                    y,
                    x0,
                    x1,
                    h,
                    text: (*text).into(),
                    repaired: false,
                });
            }
        }
        // SAFETY: as above.
        let drawn = take(unsafe { zanto_scan_draw(data, length, password, page as i32, turn) })
            .ok_or(DAMAGED)?;
        let mut parts = drawn.splitn(3, '\t');
        let mut side = || parts.next().and_then(|t| t.parse().ok()).ok_or(DAMAGED);
        let (width, height) = (side()?, side()?);
        pictures.push(Picture {
            width,
            height,
            jpeg: parts.next().ok_or(DAMAGED)?.into(),
        });
    }
    Ok(Scan {
        variants: variants(readings),
        pictures,
    })
}

// ---- votes ----

/// A word of one reading.
#[derive(Debug, Clone, PartialEq)]
struct Seen {
    page: u32,
    y: f64,
    x0: f64,
    x1: f64,
    h: f64,
    text: String,
    /// A comma read as a point was put right.
    repaired: bool,
}

const CURRENCIES: [char; 4] = ['$', '£', '€', '₹'];

fn has_digit(t: &str) -> bool {
    t.bytes().any(|b| b.is_ascii_digit())
}

/// "(£1,234.50)CR" as ("(£", "1,234.50", ")CR"). None: not a number with its signs.
fn parts(t: &str) -> Option<(&str, &str, &str)> {
    let from = t.find(|c: char| c.is_ascii_digit())?;
    let to = t.rfind(|c: char| c.is_ascii_digit())? + 1;
    let (before, core, after) = (&t[..from], &t[from..to], &t[to..]);
    let mark: String = after.chars().filter(|c| !"()-".contains(*c)).collect();
    let ok = before
        .chars()
        .all(|c| "-+(".contains(c) || CURRENCIES.contains(&c))
        && before.chars().count() <= 3
        && ["", "CR", "DR"].contains(&mark.to_ascii_uppercase().as_str())
        && core
            .chars()
            .all(|c| c.is_ascii_digit() || ".,:;".contains(c));
    ok.then_some((before, core, after))
}

fn is_money(t: &str) -> bool {
    parts(t).is_some_and(|(_, core, _)| {
        core.split_once('.').is_some_and(|(whole, cents)| {
            (2..=3).contains(&cents.len())
                && cents.bytes().all(|b| b.is_ascii_digit())
                && whole.bytes().all(|b| b.is_ascii_digit() || b == b',')
        })
    })
}

fn is_date(t: &str) -> bool {
    let p: Vec<&str> = t.split(['/', '.', '-']).collect();
    p.len() == 3
        && p.iter()
            .all(|x| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit()))
        && p[0].len() <= 2
        && p[1].len() <= 2
        && (2..=4).contains(&p[2].len())
}

/// The number with "," between thousands and "." before the decimals, if that changes no digit.
fn repaired(t: &str, decimals: usize) -> Option<String> {
    let (before, core, after) = parts(t)?;
    let groups: Vec<&str> = core.split(['.', ',', ':', ';']).collect();
    let (last, rest) = groups.split_last()?;
    let is_time = core.contains(':') && !core.contains(['.', ',', ';']);
    let fits = !rest.is_empty()
        && last.len() == decimals
        && groups.iter().all(|g| !g.is_empty())
        && rest[1..].iter().all(|g| (2..=3).contains(&g.len()))
        && (rest.len() > 1 || decimals == 2)
        && !is_time
        && !is_date(core);
    fits.then(|| format!("{before}{}.{last}{after}", rest.join(",")))
}

/// Look-alike letters and dashes, currency signs read as letters, separators, and a sign that
/// stands apart from its number.
fn tidy(mut words: Vec<Seen>) -> Vec<Seen> {
    const ODD: &str = "АВЕКМНОРСТУХасеорхугДіІЅЈ–—−’‘";
    const PLAIN: &str = "ABEKMHOPCTYXaceopxyrDiISJ---''";
    for w in &mut words {
        w.text = w
            .text
            .chars()
            .map(|c| {
                ODD.chars()
                    .position(|o| o == c)
                    .and_then(|i| PLAIN.chars().nth(i))
                    .unwrap_or(c)
            })
            .collect();
    }
    let money: Vec<&str> = words
        .iter()
        .filter(|w| is_money(&w.text))
        .map(|w| w.text.as_str())
        .collect();
    let three = money
        .iter()
        .filter(|t| {
            parts(t)
                .and_then(|p| p.1.split_once('.'))
                .is_some_and(|c| c.1.len() == 3)
        })
        .count()
        * 2
        > money.len();
    let enough = money.len() >= 3;
    #[allow(clippy::needless_range_loop)] // each word is read and changed
    for i in 0..words.len() {
        let mut t = words[i].text.clone();
        // A currency sign read as a letter; never a digit.
        let sign = match t.chars().next() {
            Some('S') => Some('$'),
            Some('E') => Some('£'),
            _ => None,
        };
        if let Some(sign) = sign.filter(|_| {
            t[1..].starts_with(|c: char| c.is_ascii_digit()) && repaired_or_money(&t[1..])
        }) {
            t = format!("{sign}{}", &t[1..]);
        }
        if enough && !is_money(&t) && !is_date(&t) {
            if let Some(better) = repaired(&t, if three { 3 } else { 2 }) {
                words[i].repaired = better != t;
                t = better;
            }
        }
        words[i].text = t;
    }
    let mut gone = vec![];
    for line in lines_of(&words) {
        for pair in line.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if matches!(words[a].text.as_str(), "-" | "+")
                && is_money(&words[b].text)
                && words[b].x0 - words[a].x1 < 1.5 * words[b].h
            {
                words[b].text = format!("{}{}", words[a].text, words[b].text);
                words[b].x0 = words[a].x0;
                words[b].repaired |= words[a].repaired;
                gone.push(a);
            }
        }
    }
    let mut at = 0;
    words.retain(|_| {
        at += 1;
        !gone.contains(&(at - 1))
    });
    words
}

fn repaired_or_money(t: &str) -> bool {
    is_money(t) || repaired(t, 2).is_some()
}

/// The words of each printed line, from left to right.
fn lines_of(words: &[Seen]) -> Vec<Vec<usize>> {
    let mut order: Vec<usize> = (0..words.len()).collect();
    order.sort_by(|a, b| {
        words[*a]
            .page
            .cmp(&words[*b].page)
            .then(words[*a].y.total_cmp(&words[*b].y))
    });
    let mut out: Vec<Vec<usize>> = Vec::new();
    for i in order {
        let w = &words[i];
        match out.last_mut() {
            Some(line)
                if words[line[0]].page == w.page
                    && w.y - words[line[0]].y <= 0.3 * w.h.max(words[line[0]].h) =>
            {
                line.push(i)
            }
            _ => out.push(vec![i]),
        }
    }
    for line in &mut out {
        line.sort_by(|a, b| words[*a].x0.total_cmp(&words[*b].x0));
    }
    out
}

/// The same place in another reading.
fn near<'a>(w: &Seen, other: &'a [Seen]) -> Vec<&'a Seen> {
    other
        .iter()
        .filter(|x| {
            x.page == w.page
                && (x.y - w.y).abs() < 0.5 * w.h
                && x.x1.min(w.x1) - x.x0.max(w.x0) > 0.5 * (x.x1 - x.x0).min(w.x1 - w.x0)
        })
        .collect()
}

/// `base` with the numbers two of three agree on, the doubts, and how many numbers there are
/// and how many of them are doubtful.
fn vote(base: &[Seen], others: [&[Seen]; 2]) -> (Vec<Seen>, Vec<Doubt>, usize, usize) {
    let key = |t: &str| {
        t.chars()
            .filter(|c| !CURRENCIES.contains(c))
            .collect::<String>()
    };
    let mut out = base.to_vec();
    let mut doubts = Vec::new();
    let (mut numbers, mut doubtful) = (0, 0);
    for w in &mut out {
        if !has_digit(&w.text) {
            continue;
        }
        numbers += 1;
        let mut votes = vec![w.text.clone()];
        for other in others {
            let found = near(w, other);
            if !found.is_empty() {
                votes.push(
                    found
                        .iter()
                        .map(|x| x.text.as_str())
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            }
        }
        let mut distinct: Vec<(String, usize, String)> = Vec::new();
        for v in &votes {
            match distinct.iter_mut().find(|d| d.0 == key(v)) {
                Some(d) => d.1 += 1,
                None => distinct.push((key(v), 1, v.clone())),
            }
        }
        let why = if distinct.len() > 1 {
            Some(format!(
                "Read in two ways: {}",
                distinct
                    .iter()
                    .map(|d| d.2.as_str())
                    .collect::<Vec<_>>()
                    .join(" or ")
            ))
        } else if votes.len() < 3 {
            Some(format!("Not every reading saw {}", w.text))
        } else {
            w.repaired
                .then(|| format!("A separator in {} was put right", w.text))
        };
        if let Some(top) = distinct
            .iter()
            .find(|d| d.1 >= 2 && d.0 != key(&w.text) && !d.0.contains(' '))
        {
            w.text = top.2.clone();
        }
        if let Some(why) = why {
            doubtful += 1;
            doubts.push(Doubt {
                page: w.page,
                y: w.y,
                why,
            });
        }
    }
    // Numbers that only the other readings saw.
    for other in others {
        for w in other
            .iter()
            .filter(|w| has_digit(&w.text) && near(w, base).is_empty())
        {
            if !doubts.iter().any(|d| {
                d.page == w.page && (d.y - w.y).abs() < 0.5 * w.h && d.why.ends_with(&w.text)
            }) {
                numbers += 1;
                doubtful += 1;
                doubts.push(Doubt {
                    page: w.page,
                    y: w.y,
                    why: format!("Only one reading saw {}", w.text),
                });
            }
        }
    }
    (out, doubts, numbers, doubtful)
}

/// Words that stand close but belong to two columns are pushed apart: where their edges line
/// up with the lines above and below. `wide`: also where the line-up is less exact.
fn split_columns(words: &[Seen], wide: bool) -> Vec<Word> {
    let mut w = words.to_vec();
    // The box is higher than the letters.
    w.iter_mut().for_each(|x| x.h *= 0.8);
    let lines = lines_of(&w);
    let big = |a: &Seen, b: &Seen| b.x0 - a.x1 > 0.6 * a.h.max(b.h);
    // (page, edge) of every left and every right end of a cell.
    let (mut lefts, mut rights) = (Vec::new(), Vec::new());
    for line in &lines {
        for (at, &i) in line.iter().enumerate() {
            let x = &w[i];
            if at == 0 || big(&w[line[at - 1]], x) {
                lefts.push((x.page, x.x0));
            }
            if is_money(&x.text) && line.get(at + 1).is_none_or(|&n| big(x, &w[n])) {
                rights.push((x.page, x.x1));
            }
        }
    }
    let lined = |edges: &[(u32, f64)], page: u32, v: f64, by: f64| {
        edges
            .iter()
            .filter(|e| e.0 == page && (e.1 - v).abs() < by)
            .count()
            >= 4
    };
    let six_digits = |t: &str| {
        t.as_bytes()
            .windows(6)
            .any(|s| s.iter().all(u8::is_ascii_digit))
    };
    for line in &lines {
        for at in 0..line.len().saturating_sub(1) {
            let (i, j) = (line[at], line[at + 1]);
            let (x, n) = (&w[i], &w[j]);
            if big(x, n) {
                continue;
            }
            let gap = n.x0 - x.x1;
            let mut new = is_money(&x.text) && is_money(&n.text)
                || at == 0 && is_date(&x.text)
                || is_date(&n.text) && x.text.len() >= 6 && x.text.bytes().all(|b| b.is_ascii_digit())
                // Vision rounds the places of words, so a narrow gap says nothing: does the edge
                // stand above or below the edges of other cells?
                || gap > 0.2 * x.h && (lined(&lefts, x.page, n.x0, 1.5) || lined(&rights, x.page, x.x1, 1.5))
                || is_money(&n.text) && six_digits(&x.text);
            if wide && !new {
                let has_number = line.iter().any(|&k| has_digit(&w[k].text));
                new = lined(&lefts, x.page, n.x0, 0.27 * x.h)
                    || lined(
                        &rights,
                        x.page,
                        x.x1,
                        if has_number { 0.16 } else { 0.45 } * x.h,
                    );
            }
            let need = 0.7 * x.h.max(n.h) - gap;
            if new && need > 0.0 {
                w[i].x1 -= need / 2.0;
                w[j].x0 += need / 2.0;
            }
        }
    }
    w.into_iter()
        .map(|x| Word {
            page: x.page,
            y: x.y,
            x0: x.x0,
            x1: x.x1,
            size: x.h,
            text: x.text,
        })
        .collect()
}

/// Each reading in turn as the base, each with both ways of splitting.
fn variants(readings: [Vec<Seen>; 3]) -> Vec<Variant> {
    let [a, b, c] = readings.map(tidy);
    let mut out = Vec::new();
    for (base, others) in [(&b, [&a, &c]), (&a, [&b, &c]), (&c, [&a, &b])] {
        let (words, doubts, numbers, doubtful) = vote(base, [others[0], others[1]]);
        for wide in [false, true] {
            out.push(Variant {
                table: table_from_words(&split_columns(&words, wide)),
                doubts: doubts.clone(),
                numbers,
                doubtful,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(text: &str, x0: f64, y: f64) -> Seen {
        let x1 = x0 + 5.0 * text.chars().count() as f64;
        Seen {
            page: 1,
            y,
            x0,
            x1,
            h: 10.0,
            text: text.into(),
            repaired: false,
        }
    }
    fn texts(words: &[Seen]) -> Vec<&str> {
        words.iter().map(|w| w.text.as_str()).collect()
    }

    #[test]
    fn two_of_three_win_and_the_number_is_marked() {
        let read = |t: &str| vec![seen(t, 100.0, 50.0), seen("Tea", 0.0, 50.0)];
        let (words, doubts, numbers, doubtful) =
            vote(&read("88.91"), [&read("38.91"), &read("38.91")]);
        assert_eq!(texts(&words), ["38.91", "Tea"]);
        assert_eq!(doubts[0].why, "Read in two ways: 88.91 or 38.91");
        assert_eq!((numbers, doubtful), (1, 1));
        let (_, doubts, ..) = vote(&read("38.91"), [&read("38.91"), &read("38.91")]);
        assert_eq!(doubts, []);
    }

    #[test]
    fn a_number_one_reading_misses_or_alone_sees_is_marked() {
        let one = vec![seen("12.00", 100.0, 50.0)];
        let (_, doubts, ..) = vote(&one, [&one, &[]]);
        assert_eq!(doubts[0].why, "Not every reading saw 12.00");
        let (words, doubts, numbers, _) = vote(&[], [&one, &[]]);
        assert_eq!((words.len(), numbers), (0, 1));
        assert_eq!(doubts[0].why, "Only one reading saw 12.00");
    }

    #[test]
    fn a_point_read_for_a_comma_is_put_right_without_changing_a_digit() {
        let page: Vec<Seen> = [
            "1.00",
            "2.00",
            "3.00",
            "108.342.75",
            "10:30",
            "04.11.2026",
            "S12.50",
            "E7,25",
            "-",
            "4.00",
        ]
        .iter()
        .enumerate()
        .map(|(i, t)| seen(t, 0.0, 20.0 * i as f64))
        .collect();
        let mut page = page;
        // The "-" stands just left of the last number.
        page[9].x0 = 8.0;
        page[9].y = page[8].y;
        let tidied = tidy(page);
        assert_eq!(
            texts(&tidied),
            [
                "1.00",
                "2.00",
                "3.00",
                "108,342.75",
                "10:30",
                "04.11.2026",
                "$12.50",
                "£7.25",
                "-4.00"
            ]
        );
        assert!(tidied[3].repaired && !tidied[0].repaired);
    }

    #[test]
    fn close_columns_that_line_up_are_split() {
        // Five lines of two amounts, 3 points apart: two columns, not one.
        let words: Vec<Seen> = (0..5)
            .flat_map(|i| {
                let y = 20.0 * f64::from(i);
                [seen("12.00", 100.0, y), seen("990.00", 128.0, y)]
            })
            .collect();
        let table = table_from_words(&split_columns(&words, false));
        assert!(
            table.lines.iter().all(|l| l.cells.len() == 2),
            "{:?}",
            table.lines[0]
        );
    }

    #[test]
    fn more_than_15_doubtful_numbers_of_100_refuse_the_scan() {
        let variant = |numbers, doubtful| Variant {
            table: table_from_words(&[]),
            doubts: vec![],
            numbers,
            doubtful,
        };
        assert!(variant(100, 15).too_faint().is_none());
        assert!(variant(100, 16).too_faint().is_some());
        assert!(variant(0, 0).too_faint().is_some());
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_broken_file_is_an_error_not_a_crash() {
        assert!(scan(b"%PDF-1.7 nonsense", None).is_err());
        assert!(scan(b"not a pdf at all", None).is_err());
    }
}
