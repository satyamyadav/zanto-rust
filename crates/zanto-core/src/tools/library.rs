//! Cards and saved items. Only the names and shapes are here: 3c fills them (spec 05), and
//! until then they aren't offered (`ToolSet::refusal`).

use super::shapes::{ListSaved, ReadSaved, SaveDocument, Show};
use super::{ToolError, ToolResult, ToolSet};
use crate::chat::Turn;

fn not_ready() -> ToolResult {
    Err(ToolError::new("this isn't ready yet"))
}

pub(super) async fn show(_: &ToolSet, _: &Turn, _: Show) -> ToolResult {
    not_ready()
}

pub(super) async fn save_document(_: &ToolSet, _: &Turn, _: SaveDocument) -> ToolResult {
    not_ready()
}

pub(super) async fn list_saved(_: &ToolSet, _: &Turn, _: ListSaved) -> ToolResult {
    not_ready()
}

pub(super) async fn read_saved(_: &ToolSet, _: &Turn, _: ReadSaved) -> ToolResult {
    not_ready()
}
