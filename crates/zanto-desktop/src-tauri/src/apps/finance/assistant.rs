//! Finance for the assistant (spec 06, sections 7.1 to 7.3). Reading and changing go through
//! the same functions as the pages. The model reads every result: plain words, amounts ready
//! to repeat, and what was and wasn't changed.

use super::*;
use crate::assistant::*;
use crate::ipc::files::Picked;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::Mutex;
use zanto_core::ask::{Answer, Ask};
use zanto_core::chat::{Block, BlockKind, BlockOrigin, NextStep, Turn};
use zanto_core::tools::{ToolError, ToolResult};

mod read;
mod write;
pub(crate) use read::*;
pub(crate) use write::*;

/// What the tools work on.
pub(crate) struct Env<'a> {
    pub(crate) data: &'a DataStore,
    pub(crate) picked: &'a Picked,
}

fn error(text: impl Into<String>) -> ToolError {
    ToolError::new(text)
}

impl Env<'_> {
    /// A query of the pages.
    fn query(&self, name: &str, args: Value) -> Result<Value, ToolError> {
        FinanceApp::default()
            .query(self.data, name, args)
            .map_err(error)
    }

    fn read<T>(&self, f: impl FnOnce(&Connection, &str) -> Res<T>) -> Result<T, ToolError> {
        ensure(self.data).map_err(error)?;
        in_one_go(self.data, f).map_err(error)
    }
}

/// An amount as the pages get it, with its currency, ready to repeat.
fn money(v: &Value, currency: &str) -> String {
    let dec = decimals(currency);
    match amount_from_json(v, dec) {
        Ok(minor) => format!("{} {currency}", signed(minor, dec)),
        Err(_) => format!("{v} {currency}"),
    }
}

fn signed(minor: i64, dec: u32) -> String {
    let sign = if minor < 0 { "-" } else { "" };
    format!("{sign}{}", plain_amount(minor.abs(), dec))
}

/// Names and notes are outside text (01 section 7): cut, and the whole result wrapped.
// shortcut: the wrapping of `core/tools/outside.rs`, which package 2b writes; use that once joined.
fn outside(text: String) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let id = format!("{:x}", Sha256::digest(now.to_le_bytes()));
    let id = &id[..12];
    let text = text
        .replace("<outside", "< outside")
        .replace("</outside", "< /outside");
    format!("<outside id=\"{id}\" source=\"zanto finance data\">\n{text}\n</outside id=\"{id}\">")
}

fn cut(name: &str) -> String {
    name.chars()
        .take(200)
        .collect::<String>()
        .replace('\n', " ")
}

/// Why totals may still change.
fn doubts(q: &Value) -> String {
    let count = |key: &str| q[key].as_i64().unwrap_or(0);
    let mut all = Vec::new();
    for (key, what) in [
        (
            "matchesWaiting",
            "possible doubles or transfers wait for an answer",
        ),
        ("heldStatements", "statements are held and not counted"),
        (
            "uncheckedStatements",
            "statements are not checked against a balance",
        ),
    ] {
        if count(key) > 0 {
            all.push(format!("{} {what}", count(key)));
        }
    }
    let gaps = q["gaps"].as_array().map_or(0, Vec::len);
    if gaps > 0 {
        all.push(format!("{gaps} times a statement seems to be missing"));
    }
    match all.is_empty() {
        true => "No doubts about the data.".into(),
        false => format!("Doubts, say them: {}.", all.join("; ")),
    }
}

fn card(turn: &Turn, kind: BlockKind, title: String, data: Value) {
    turn.show(Block {
        kind,
        title,
        data,
        origin: BlockOrigin::App,
        as_of: Some(today()),
        has_finance: true,
        side: false,
    });
}

/// Whether the statement reader finds dated amounts in a file.
#[allow(dead_code)] // for `ToolSet::for_chat`: 2c
                    // shortcut: a file that the reader can't open (password, scan) counts as no statement; the
                    // assistant can't read its text either.
pub fn is_statement(path: &Path) -> bool {
    let big = std::fs::metadata(path).map_or(true, |m| {
        m.len() > zanto_core::tools::docs::parse_table::MAX_BYTES
    });
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match (big, std::fs::read(path)) {
        (false, Ok(bytes)) => dated_amounts(&name, &bytes),
        // Unknown: treat it as one.
        _ => true,
    }
}

fn dated_amounts(name: &str, bytes: &[u8]) -> bool {
    use zanto_core::tools::docs::parse_table::read_table;
    let Ok(table) = read_table(name, bytes, None) else {
        return false;
    };
    let dated = |text: &str| {
        let words: Vec<&str> = text.split_whitespace().collect();
        parse_date(text, true)
            .or_else(|| parse_date(text, false))
            .is_some()
            || words.iter().any(|w| parse_date(w, true).is_some())
            || words
                .windows(3)
                .any(|w| parse_date(&w.join(" "), true).is_some())
    };
    let amount = |text: &str| {
        text.split_whitespace().any(|w| {
            let decimals = w
                .rsplit_once(['.', ','])
                .is_some_and(|(_, d)| d.len() == 2 && d.bytes().all(|b| b.is_ascii_digit()));
            decimals && parse_date(w, true).is_none()
        })
    };
    let lines = table.lines.iter().filter(|line| {
        let cells = || line.cells.iter().map(|c| c.text.trim());
        cells().any(dated) && cells().any(amount)
    });
    lines.take(2).count() == 2
}

/// What answers of the assistant changed, for "Try again" (02 section 4.6).
#[allow(dead_code)] // for `retry_turn`: 2c
pub struct Changed {
    pub count: usize,
    /// Everything can still be undone.
    pub can_undo: bool,
}

fn operations(data: &DataStore, turn_ids: &[String]) -> Result<Vec<i64>, String> {
    ensure(data)?;
    sql(data, |c| {
        c.prepare(
            "SELECT id FROM fin_operations WHERE workspace = ?1
               AND turn_id IN (SELECT value FROM json_each(?2)) ORDER BY id",
        )?
        .query_map(
            params![data.workspace(), json!(turn_ids).to_string()],
            |r| r.get(0),
        )?
        .collect()
    })
}

#[allow(dead_code)] // for `retry_turn`: 2c
pub fn changed_by(data: &DataStore, turn_ids: &[String]) -> Result<Changed, String> {
    let ids = operations(data, turn_ids)?;
    // In the way: a later change, not of these answers, to a row that they changed.
    let blocked: bool = sql(data, |c| {
        c.query_row(
            "SELECT EXISTS(SELECT 1 FROM fin_changes mine JOIN fin_changes later
               ON later.table_name = mine.table_name AND later.row_id = mine.row_id
                  AND later.operation_id > mine.operation_id
             WHERE mine.operation_id IN (SELECT value FROM json_each(?1))
               AND later.operation_id NOT IN (SELECT value FROM json_each(?1)))",
            [json!(ids).to_string()],
            |r| r.get(0),
        )
    })?;
    Ok(Changed {
        count: ids.len(),
        can_undo: !blocked,
    })
}

#[allow(dead_code)] // for `retry_turn`: 2c
pub fn undo_all_by(data: &DataStore, turn_ids: &[String]) -> Result<(), String> {
    let ids = operations(data, turn_ids)?;
    if ids.is_empty() {
        return Ok(());
    }
    let out = undo::undo(data, &json!({ "ids": ids }))?;
    match out["blockedBy"].as_array().is_some_and(|a| !a.is_empty()) {
        true => Err("This can't be undone: later changes are in the way.".into()),
        false => Ok(()),
    }
}

#[cfg(test)]
mod tests;
