//! Questions to the user. Who shows them decides how: the window has a queue
//! (`interaction.rs` of the desktop app), the command line asks on the terminal.

use crate::chat::Turn;
use crate::permissions::Access;
use async_trait::async_trait;
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Ask {
    File {
        tool: String,
        access: Access,
        path: String,
        /// The folder that "Always" would cover.
        folder: String,
        can_always: bool,
        /// Only for `Access::Change`.
        preview: Option<Preview>,
    },
    Site {
        url: String,
        host: String,
    },
    Command {
        command: String,
        folder: String,
    },
    /// Changes in Finance, "Continue?", sending finance data to an online model.
    Confirm {
        text: String,
        yes: String,
        no: String,
    },
    Form {
        title: String,
        fields: Vec<Field>,
        place: FormPlace,
    },
}

/// Only forms have a choice. Questions about safety are never inline: the text of an answer
/// must not look like one.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum FormPlace {
    /// In place of the ask box.
    #[default]
    Box,
    /// A card in the answer.
    Inline,
}

/// What a change would do, at most 200 lines each.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Preview {
    /// None: a new file.
    pub old: Option<String>,
    pub new: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Field {
    pub name: String,
    pub label: String,
    pub kind: FieldKind,
    pub required: bool,
    /// Only for `FieldKind::Choice`.
    pub options: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum FieldKind {
    Text,
    Number,
    Date,
    Choice,
}

/// Whoever asks treats an answer that doesn't belong to its question as `No`.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    No,
    /// Only this time.
    Once,
    /// In this chat.
    Chat,
    Always,
    /// To `Command`.
    Run,
    /// To `Confirm`.
    Yes,
    /// To `Form`: the fields by name.
    Form(Value),
}

#[async_trait]
pub trait Interactor: Send + Sync {
    /// `from`: None for a question that no answer of the assistant caused. A stopped turn
    /// gets `No`.
    async fn ask(&self, from: Option<&Turn>, ask: Ask) -> Answer;
}

/// Says no to everything: for scripts and tests.
pub struct Nobody;

#[async_trait]
impl Interactor for Nobody {
    async fn ask(&self, _: Option<&Turn>, _: Ask) -> Answer {
        Answer::No
    }
}
