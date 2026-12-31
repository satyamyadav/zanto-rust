//! What the chat, the tools and the screens share. `ui/ipc.ts` has the same types.

use crate::ask::Interactor;
use crate::models::Provider;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

// ── A running answer ─────────────────────────────────────────────────────────

/// What a call that changes data did. The tool says it, and zanto words the end of the
/// answer from it, never from the model's arguments.
#[derive(Debug, Clone, PartialEq)]
pub enum Done {
    /// With the day of what was saved, if the answer names it.
    Saved(Option<String>),
    /// The user skipped the form or said no.
    Declined,
}

/// One answer of the assistant, from the question to the end.
pub struct Turn {
    pub chat_id: String,
    /// Also on every change in Finance that this answer makes.
    pub turn_id: String,
    pub cancel: Cancel,
    pub flags: Arc<ChatFlags>,
    pub interactor: Arc<dyn Interactor>,
    pub events: Arc<dyn TurnEvents>,
    /// Shown by the tool that is running, not saved yet.
    shown: Mutex<Vec<Block>>,
    /// What the model was given: (tool, result), of the whole chat.
    seen: Mutex<Vec<(String, String)>>,
    /// The user's own words: what they typed, question by question, the current one last.
    /// Each with the day it was asked; empty if that isn't known.
    said: Mutex<Vec<(String, String)>>,
    /// What the user answered in forms, of the whole chat.
    answered: Mutex<Vec<String>>,
    /// Of those, the ones of this answer's forms.
    answered_now: Mutex<Vec<String>>,
    /// Of those, what isn't saved yet.
    unsaved: Mutex<Vec<String>>,
    /// Said by the tool that is running, not taken yet.
    done: Mutex<Vec<Done>>,
    /// zanto has drawn this answer's numbers from the user's data.
    drawn: AtomicBool,
    /// A tool has refused an argument once, so that the model tries again.
    retried: AtomicBool,
}

impl Turn {
    pub fn new(
        chat_id: String,
        cancel: Cancel,
        flags: Arc<ChatFlags>,
        interactor: Arc<dyn Interactor>,
        events: Arc<dyn TurnEvents>,
    ) -> Self {
        Turn {
            chat_id,
            turn_id: uuid::Uuid::new_v4().to_string(),
            cancel,
            flags,
            interactor,
            events,
            shown: Mutex::default(),
            seen: Mutex::default(),
            said: Mutex::default(),
            answered: Mutex::default(),
            answered_now: Mutex::default(),
            unsaved: Mutex::default(),
            done: Mutex::default(),
            drawn: AtomicBool::new(false),
            retried: AtomicBool::new(false),
        }
    }

    /// A result that went to the model. "looking_at" is the page the user asks from.
    pub fn saw(&self, tool: &str, text: &str) {
        self.seen.lock().unwrap().push((tool.into(), text.into()));
    }

    /// For tools that take an id: whether something of this chat showed it.
    pub fn has_seen(&self, mut found: impl FnMut(&str, &str) -> bool) -> bool {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .any(|(t, text)| found(t, text))
    }

    /// A question as the user typed it. Never a tool result, a file or the model's text.
    pub fn said(&self, text: &str) {
        self.said_on(text, &crate::time::today());
    }

    pub(crate) fn said_on(&self, text: &str, day: &str) {
        self.said.lock().unwrap().push((text.into(), day.into()));
    }

    /// The values that the user sent with a form.
    pub fn heard(&self, values: &Map<String, Value>) {
        let texts = values.values().filter_map(|v| match v {
            Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        });
        let texts: Vec<String> = texts.collect();
        self.unsaved.lock().unwrap().extend(texts.clone());
        self.answered_now.lock().unwrap().extend(texts.clone());
        self.answered.lock().unwrap().extend(texts);
    }

    /// An answer of an earlier question, as it was saved.
    pub(crate) fn heard_before(&self, text: &str) {
        self.answered.lock().unwrap().push(text.into());
    }

    pub(crate) fn take_unsaved(&self) -> Vec<String> {
        std::mem::take(&mut self.unsaved.lock().unwrap())
    }

    /// The questions of the user with their days, the current one last, and the answers in
    /// forms.
    pub fn words(&self) -> (Vec<(String, String)>, Vec<String>) {
        let said = self.said.lock().unwrap().clone();
        (said, self.answered.lock().unwrap().clone())
    }

    /// The answers in the forms of this answer only.
    pub fn answered_now(&self) -> Vec<String> {
        self.answered_now.lock().unwrap().clone()
    }

    pub fn send(&self, event: TurnEvent) {
        self.events.send(self, event);
    }

    /// For tools: show a card in the chat. It is saved with the answer.
    pub fn show(&self, block: Block) {
        self.shown.lock().unwrap().push(block.clone());
        self.send(TurnEvent::Block { block });
    }

    /// The app has drawn numbers of the user's data itself: `show` draws none beside it.
    pub fn set_drawn(&self) {
        self.drawn.store(true, SeqCst);
    }

    pub(crate) fn drawn(&self) -> bool {
        self.drawn.load(SeqCst)
    }

    /// For a tool that refuses an argument so that the model tries again: true only the
    /// first time in this answer, so that it can't go on for ever.
    pub fn retry(&self) -> bool {
        !self.retried.swap(true, SeqCst)
    }

    /// Whether `retry` was used in this answer.
    pub fn retried(&self) -> bool {
        self.retried.load(SeqCst)
    }

    /// For tools that change data: what they did.
    pub fn done(&self, done: Done) {
        self.done.lock().unwrap().push(done);
    }

    pub(crate) fn take_done(&self) -> Vec<Done> {
        std::mem::take(&mut self.done.lock().unwrap())
    }

    pub(crate) fn take_shown(&self) -> Vec<Block> {
        std::mem::take(&mut self.shown.lock().unwrap())
    }
}

/// Whether the user pressed Stop.
#[derive(Clone)]
pub struct Cancel(watch::Receiver<bool>);

/// The other end of `Cancel`.
pub struct Stop(watch::Sender<bool>);

impl Cancel {
    pub fn new() -> (Stop, Cancel) {
        let (stop, cancel) = watch::channel(false);
        (Stop(stop), Cancel(cancel))
    }

    /// A tool that changes data asks this just before it saves.
    pub fn stopped(&self) -> bool {
        *self.0.borrow()
    }

    /// For `select!`: ends when the user presses Stop, and never otherwise.
    pub async fn wait(&self) {
        if self.0.clone().wait_for(|stopped| *stopped).await.is_err() {
            std::future::pending().await
        }
    }
}

impl Stop {
    pub fn stop(&self) {
        self.0.send_replace(true);
    }
}

/// What a chat has seen. The first two are never taken back. Tools only set them; the chat
/// saves them before the result of the tool goes anywhere.
#[derive(Debug, Default)]
pub struct ChatFlags {
    pub saw_finance: AtomicBool,
    pub saw_outside: AtomicBool,
    /// A file is attached.
    pub has_files: AtomicBool,
}

impl ChatFlags {
    pub fn finance(&self) -> bool {
        self.saw_finance.load(SeqCst)
    }
    pub fn outside(&self) -> bool {
        self.saw_outside.load(SeqCst)
    }
    pub fn files(&self) -> bool {
        self.has_files.load(SeqCst)
    }
    pub fn set_finance(&self) {
        self.saw_finance.store(true, SeqCst)
    }
    pub fn set_outside(&self) {
        self.saw_outside.store(true, SeqCst)
    }
    pub fn set_files(&self) {
        self.has_files.store(true, SeqCst)
    }
}

/// The question of the user.
#[derive(Debug, Clone, Default)]
pub struct UserInput {
    pub text: String,
    pub attachments: Vec<Attachment>,
    /// The page the user asked from (`Page` in `ui/stores/nav`), as the window sent it.
    pub looking_at: Option<Value>,
    /// The text of the chosen skill, and of the context files.
    pub skill: Option<String>,
    pub context: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// A stored picture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_id: Option<i64>,
    pub name: String,
    pub size: u64,
    pub is_image: bool,
    /// The user lets the assistant read this bank statement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub as_statement: Option<AsStatement>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AsStatement {
    Read,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TurnEnd {
    Done,
    Stopped,
    Failed(ChatError),
}

#[derive(Debug, Clone)]
pub struct TurnResult {
    pub end: TurnEnd,
    /// The answer, without steps and thinking.
    pub text: String,
    pub usage: Usage,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub input_tokens: u32,
    pub output_tokens: u32,
    /// Counted by zanto, because the provider said nothing.
    pub estimated: bool,
    /// How full the window was with the last request, in percent.
    #[serde(default)]
    pub context: u8,
}

// ── Events ───────────────────────────────────────────────────────────────────

pub trait TurnEvents: Send + Sync {
    /// Must not wait: the answer goes on meanwhile.
    fn send(&self, turn: &Turn, event: TurnEvent);
}

/// Drops everything.
pub struct Silent;

impl TurnEvents for Silent {
    fn send(&self, _: &Turn, _: TurnEvent) {}
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type")]
pub enum TurnEvent {
    #[serde(rename = "turn_started")]
    Started,
    #[serde(rename = "turn_text")]
    Text { text: String },
    /// Take back the text since the last step: it claimed a change before it happened.
    #[serde(rename = "turn_text_dropped")]
    TextDropped,
    #[serde(rename = "turn_thinking")]
    Thinking { text: String },
    #[serde(rename = "turn_tool")]
    Tool {
        id: String,
        name: String,
        args: Value,
    },
    #[serde(rename = "turn_tool_done")]
    ToolDone { id: String, ok: bool, text: String },
    #[serde(rename = "turn_block")]
    Block { block: Block },
    #[serde(rename = "turn_notice")]
    Notice(Notice),
    /// After the text, before the end.
    #[serde(rename = "turn_next_steps")]
    NextSteps { steps: Vec<NextStep> },
    #[serde(rename = "turn_ended")]
    Ended {
        state: MsgState,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<ChatError>,
        usage: Usage,
    },
}

impl TurnEvent {
    /// For the window: the name of the event and what it carries.
    pub fn message(&self, turn: &Turn) -> (String, Value) {
        let mut all = json!(self);
        let name = all["type"].as_str().unwrap_or_default().to_string();
        all["chatId"] = json!(turn.chat_id);
        all["turnId"] = json!(turn.turn_id);
        (name, all)
    }
}

/// A thin line in the chat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    pub kind: NoticeKind,
    /// Only for `Remark`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeKind {
    Summarized,
    SummaryFailed,
    LoadingModel,
    TryingAgain,
    /// Another three chats are answering.
    WaitingForAnotherChat,
    /// zanto adds something to the answer: "Nothing was changed."
    Remark,
}

/// A button under the last answer, at most 3 of them. One of zanto sends `text` or opens
/// `page`; one of the assistant only puts `text` into the ask box.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NextStep {
    pub text: String,
    pub from: BlockOrigin,
    /// `{page, filter?}`, the arguments of the tool `open_page`. Only from zanto.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<Value>,
}

// ── Errors ───────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatError {
    pub code: ErrorCode,
    pub provider: Option<Provider>,
    /// Only shown under "Details". Never the library's own text: it can hold the request.
    pub detail: String,
}

impl ChatError {
    pub fn new(code: ErrorCode, provider: Option<Provider>, detail: impl Into<String>) -> Self {
        ChatError {
            code,
            provider,
            detail: detail.into(),
        }
    }
}

/// For the command line and logs. The screens have their own texts.
impl std::fmt::Display for ChatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let code = json!(self.code);
        write!(f, "{}", code.as_str().unwrap_or_default())?;
        if let Some(p) = self.provider {
            write!(f, " ({})", p.label())?;
        }
        match self.detail.as_str() {
            "" => Ok(()),
            detail => write!(f, ": {detail}"),
        }
    }
}
impl std::error::Error for ChatError {}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    NotRunning,
    NoModel,
    BadKey,
    NoCredit,
    Busy,
    Offline,
    TooLong,
    Refused,
    Timeout,
    Empty,
    /// The model is online, and the user hasn't allowed sending finance data.
    NeedsConsent,
    Other,
}

// ── Cards ────────────────────────────────────────────────────────────────────

/// A card in a chat. What `data` holds for each kind: `BlockData` in `ui/ipc.ts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    pub kind: BlockKind,
    pub title: String,
    pub data: Value,
    /// "app" only for cards that zanto computed itself.
    pub origin: BlockOrigin,
    /// "2026-12-27"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub as_of: Option<String>,
    pub has_finance: bool,
    /// Asked for by `show`: open it beside the chat.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub side: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockKind {
    Table,
    Chart,
    Metric,
    List,
    Facts,
    Text,
    Html,
    /// Only from finance tools, as are the next two.
    MonthSummary,
    Transactions,
    Change,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BlockOrigin {
    App,
    Assistant,
}

// ── Saved messages ───────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MsgState {
    #[default]
    Done,
    Stopped,
    Failed,
}

/// `messages.metadata`: what the screens need beside the text. Rows from a beta have
/// `{segments, stopped, blocks, usage}` instead, or nothing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MessageMeta {
    pub state: MsgState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ChatError>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub thinking: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolUse>,
    /// The day of a question: "yesterday" in it counts from there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub day: Option<String>,
    /// What the user sent with the forms of these tools.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<Block>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<Notice>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub next_steps: Vec<NextStep>,
}

/// A step of the assistant, finished.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolUse {
    pub id: String,
    pub name: String,
    pub args: Value,
    pub ok: bool,
    pub text: String,
}

/// A message as `read_chat` gives it to the window: a question, or one part of an answer (the
/// text before some steps, and those steps). Parts of one answer have the same `turnId`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Msg {
    pub id: i64,
    pub role: MsgRole,
    pub text: String,
    /// Can't be read: "This message can't be shown."
    pub broken: bool,
    pub turn_id: Option<String>,
    pub state: MsgState,
    pub error: Option<ChatError>,
    pub attachments: Vec<Attachment>,
    pub thinking: String,
    pub tools: Vec<ToolUse>,
    pub blocks: Vec<Block>,
    pub notices: Vec<Notice>,
    pub next_steps: Vec<NextStep>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MsgRole {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatInfo {
    pub id: String,
    pub title: String,
    /// Seconds since 1970.
    pub updated_at: u64,
    pub archived: bool,
    pub state: ChatState,
    pub provider: Option<Provider>,
    pub model: Option<String>,
    /// `own:<name>` or `folder:<name>`.
    pub skill: Option<String>,
    pub saw_finance: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatState {
    Idle,
    Running,
    /// For another chat to finish.
    Waiting,
    NeedsYou,
    Failed,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ask::Nobody;

    fn turn(cancel: Cancel) -> Turn {
        Turn::new(
            "c1".into(),
            cancel,
            Arc::default(),
            Arc::new(Nobody),
            Arc::new(Silent),
        )
    }

    #[test]
    fn events_have_the_names_and_shapes_of_the_window() {
        let turn = turn(Cancel::new().1);
        let message = |e: TurnEvent| {
            let (name, mut data) = e.message(&turn);
            assert_eq!(
                (&data["chatId"], &data["turnId"]),
                (&json!("c1"), &json!(turn.turn_id))
            );
            assert_eq!(data["type"], name);
            for key in ["type", "chatId", "turnId"] {
                data.as_object_mut().unwrap().remove(key);
            }
            (name, data)
        };
        assert_eq!(
            message(TurnEvent::Started),
            ("turn_started".into(), json!({}))
        );
        let notice = Notice {
            kind: NoticeKind::SummaryFailed,
            text: None,
        };
        assert_eq!(
            message(TurnEvent::Notice(notice)),
            ("turn_notice".into(), json!({"kind": "summary_failed"}))
        );
        let step = NextStep {
            text: "Show these 12 payments".into(),
            from: BlockOrigin::App,
            page: Some(json!({"page": "transactions"})),
        };
        assert_eq!(
            message(TurnEvent::NextSteps { steps: vec![step] }),
            (
                "turn_next_steps".into(),
                json!({"steps": [{"text": "Show these 12 payments", "from": "app",
                                  "page": {"page": "transactions"}}]})
            )
        );
        let old: MessageMeta = serde_json::from_value(json!({"state": "done"})).unwrap();
        assert!(old.next_steps.is_empty());
        let ended = TurnEvent::Ended {
            state: MsgState::Failed,
            error: Some(ChatError::new(
                ErrorCode::BadKey,
                Some(Provider::OpenAI),
                "401",
            )),
            usage: Usage::default(),
        };
        assert_eq!(
            message(ended),
            (
                "turn_ended".into(),
                json!({"state": "failed", "error": {"code": "bad_key", "provider": "openai", "detail": "401"},
                       "usage": {"inputTokens": 0, "outputTokens": 0, "estimated": false, "context": 0}})
            )
        );
    }

    #[tokio::test]
    async fn stop_wakes_everyone_who_waits_and_nothing_else_does() {
        let (stop, cancel) = Cancel::new();
        let waits = |c: Cancel| async move {
            tokio::time::timeout(std::time::Duration::from_millis(20), c.wait())
                .await
                .is_err()
        };
        assert!(waits(cancel.clone()).await);
        stop.stop();
        assert!(cancel.stopped() && !waits(cancel).await);
        // A lost `Stop` isn't a stop.
        let (stop, cancel) = Cancel::new();
        drop(stop);
        assert!(!cancel.stopped() && waits(cancel).await);
    }
}
