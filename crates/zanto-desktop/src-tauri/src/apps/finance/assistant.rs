//! Finance for the assistant: 2d fills this (spec 06, sections 7.1 to 7.3).

use super::*;
use std::path::Path;

/// Whether the statement reader finds dated amounts in a file.
/// shortcut: says yes to every file, so that a chat which has read one is treated as one with
/// finance data; 2d asks the reader.
#[allow(dead_code)] // for `ToolSet::for_chat`: 2c
pub fn is_statement(_: &Path) -> bool {
    true
}

/// What answers of the assistant changed, for "Try again" (02 section 4.6).
#[allow(dead_code)] // for `retry_turn`: 2c
pub struct Changed {
    pub count: usize,
    /// Everything can still be undone.
    pub can_undo: bool,
}

#[allow(dead_code)] // for `retry_turn`: 2c
pub fn changed_by(_: &DataStore, _turn_ids: &[String]) -> Result<Changed, String> {
    Err("This isn't ready yet.".into())
}

#[allow(dead_code)] // for `retry_turn`: 2c
pub fn undo_all_by(_: &DataStore, _turn_ids: &[String]) -> Result<(), String> {
    Err("This isn't ready yet.".into())
}
