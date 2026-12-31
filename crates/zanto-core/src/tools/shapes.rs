//! The tools of zanto-core: names, descriptions and arguments. The model reads every word
//! here with each question, so they are short. The desktop app adds its own (`assistant.rs`).

use super::{Group, ToolDef, tool};
use crate::chat::BlockKind;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

pub const TOOLS: &[ToolDef] = &[
    ToolDef {
        name: "list_directory",
        group: Group::Files,
        read_only: true,
        schema: || tool::<ListDirectory>("list_directory", "List the files in a folder."),
    },
    ToolDef {
        name: "read_file",
        group: Group::Files,
        read_only: true,
        schema: || tool::<ReadFile>("read_file", "Read a plain text file."),
    },
    ToolDef {
        name: "search_files",
        group: Group::Files,
        read_only: true,
        schema: || tool::<SearchFiles>("search_files", "Find files by name in a folder and below."),
    },
    ToolDef {
        name: "read_document",
        group: Group::Documents,
        read_only: true,
        schema: || {
            tool::<ReadDocument>(
                "read_document",
                "Read the text of a PDF, Word, Excel, CSV or HTML file.",
            )
        },
    },
    ToolDef {
        name: "write_file",
        group: Group::ChangeFiles,
        read_only: false,
        schema: || {
            tool::<WriteFile>(
                "write_file",
                "Write a file the user named. The user is asked first.",
            )
        },
    },
    ToolDef {
        name: "edit_file",
        group: Group::ChangeFiles,
        read_only: false,
        schema: || {
            tool::<EditFile>(
                "edit_file",
                "Replace a text that appears exactly once in a file. The user is asked first.",
            )
        },
    },
    // Not `read_only`, so that it never runs beside a tool that may just see finance data.
    ToolDef {
        name: "fetch_url",
        group: Group::Web,
        read_only: false,
        schema: || tool::<FetchUrl>("fetch_url", "Read a web page."),
    },
    ToolDef {
        name: "run_command",
        group: Group::Commands,
        read_only: false,
        schema: || {
            tool::<RunCommand>(
                "run_command",
                "Run a shell command. The user is asked first.",
            )
        },
    },
    ToolDef {
        name: "show",
        group: Group::Library,
        read_only: false,
        schema: || {
            tool::<Show>(
                "show",
                "Show a card in the chat, for content you made. \
                 table: {columns:[{key,label,align?}],rows:[{key:value}]}. \
                 chart: {type:line|bar|area|pie,labels,series:[{name,values}]}. \
                 metric: {items:[{label,value,note?}]}. list: {items:[text]}. \
                 facts: {items:[{label,value}]}. text: Markdown. html: one page.",
            )
        },
    },
    ToolDef {
        name: "save_document",
        group: Group::Library,
        read_only: false,
        schema: || {
            tool::<SaveDocument>(
                "save_document",
                "Save something to the user's Library. Only if the user asks for it.",
            )
        },
    },
    ToolDef {
        name: "list_saved",
        group: Group::Library,
        read_only: true,
        schema: || tool::<ListSaved>("list_saved", "Find items in the user's Library."),
    },
    ToolDef {
        name: "read_saved",
        group: Group::Library,
        read_only: true,
        schema: || tool::<ReadSaved>("read_saved", "Read an item of the user's Library."),
    },
    ToolDef {
        name: "suggest_next",
        group: Group::NextSteps,
        read_only: false,
        schema: || {
            tool::<SuggestNext>(
                "suggest_next",
                "Offer the user what to ask next, below your answer. Call it last.",
            )
        },
    },
];

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SuggestNext {
    /// At most 3, 80 characters each, as the user would write them
    pub texts: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ListDirectory {
    pub path: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReadFile {
    pub path: String,
    /// First line, from 1
    pub from_line: Option<usize>,
    /// How many lines
    pub lines: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SearchFiles {
    pub path: String,
    /// Such as **/*.pdf
    pub pattern: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReadDocument {
    pub path: String,
    /// Start at this character
    pub from: Option<usize>,
    /// Most characters to return
    pub max: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WriteFile {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EditFile {
    pub path: String,
    pub old_text: String,
    pub new_text: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FetchUrl {
    pub url: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RunCommand {
    pub command: String,
    /// Folder to run it in
    pub folder: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Show {
    pub kind: ShowKind,
    pub title: String,
    pub data: Value,
    /// side: beside the chat, for longer texts
    pub place: Option<Place>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Chat,
    Side,
}

// What the assistant may make itself: `BlockKind` without the cards of the app. A plain
// comment: `///` would go to the model with each question.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ShowKind {
    Table,
    Chart,
    Metric,
    List,
    Facts,
    Text,
    Html,
}

impl From<ShowKind> for BlockKind {
    fn from(kind: ShowKind) -> Self {
        match kind {
            ShowKind::Table => BlockKind::Table,
            ShowKind::Chart => BlockKind::Chart,
            ShowKind::Metric => BlockKind::Metric,
            ShowKind::List => BlockKind::List,
            ShowKind::Facts => BlockKind::Facts,
            ShowKind::Text => BlockKind::Text,
            ShowKind::Html => BlockKind::Html,
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SaveDocument {
    pub title: String,
    pub kind: ShowKind,
    /// As data in show
    pub content: Value,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ListSaved {
    pub search: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReadSaved {
    pub id: i64,
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_argument_is_described_by_an_object() {
        for def in super::TOOLS {
            let schema = (def.schema)().schema.unwrap();
            for (name, value) in schema["properties"].as_object().into_iter().flatten() {
                assert!(value.is_object(), "{}.{name}: {value}", def.name);
            }
        }
    }
}
