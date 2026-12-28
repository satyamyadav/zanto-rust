//! One answer of the assistant.
//! shortcut: no limit of rounds, no time limits, no second tries: 2c (02 sections 4.1 to 4.6).

use super::fallback::extract_raw_tool_calls;
use super::tools::run_calls;
use super::types::{
    ChatError, ErrorCode, MessageMeta, MsgState, Notice, NoticeKind, Turn, TurnEnd, TurnEvent,
    TurnResult, Usage, UserInput,
};
use super::{history, prompt};
use crate::models::{GenaiTool, ModelClient, ModelEvent, ModelRequest, ToolCall};
use crate::settings::Tuning;
use crate::store::{Store, StoreError};
use crate::tools::ToolSet;
use futures::StreamExt;
use genai::chat::{ChatMessage, ContentPart, MessageContent, ToolResponse};

/// Who answers.
pub struct Model<'a> {
    pub client: &'a dyn ModelClient,
    pub name: String,
    /// In tokens.
    pub window: usize,
    pub tuning: Tuning,
}

/// Answer one question. The chat exists already; everything is saved in it, also if the answer
/// fails or is stopped.
pub async fn run_turn(
    turn: &Turn,
    model: &Model<'_>,
    store: &Store,
    tools: &ToolSet,
    input: UserInput,
) -> TurnResult {
    turn.send(TurnEvent::Started);
    let mut run = Run {
        turn,
        model,
        store,
        tools,
        messages: Vec::new(),
        text: String::new(),
        usage: Usage::default(),
        used: Vec::new(),
    };
    let end = match run.answer(input).await {
        Ok(true) => TurnEnd::Stopped,
        Ok(false) => TurnEnd::Done,
        Err(e) => TurnEnd::Failed(e),
    };
    let (state, error) = match &end {
        TurnEnd::Done => (MsgState::Done, None),
        TurnEnd::Stopped => (MsgState::Stopped, None),
        TurnEnd::Failed(e) => (MsgState::Failed, Some(e.clone())),
    };
    turn.send(TurnEvent::Ended {
        state,
        error,
        usage: run.usage,
    });
    TurnResult {
        end,
        text: run.text,
        usage: run.usage,
    }
}

pub(super) fn unsaved(e: StoreError) -> ChatError {
    ChatError::new(
        ErrorCode::Other,
        None,
        format!("the chat could not be saved: {e}"),
    )
}

struct Run<'a> {
    turn: &'a Turn,
    model: &'a Model<'a>,
    store: &'a Store,
    tools: &'a ToolSet,
    /// The whole chat.
    messages: Vec<ChatMessage>,
    text: String,
    usage: Usage,
    /// Tools of this answer, and whether they worked.
    used: Vec<(String, bool)>,
}

/// What the model said to one request.
#[derive(Default)]
struct Said {
    text: String,
    thinking: String,
    calls: Vec<ToolCall>,
    /// Stopped or failed in the middle.
    broken: Option<Option<ChatError>>,
}

impl Run<'_> {
    /// Whether it was stopped.
    async fn answer(&mut self, input: UserInput) -> Result<bool, ChatError> {
        let chat = self.store.load_session(&self.turn.chat_id);
        self.messages = chat.map_err(unsaved)?.messages;
        let question = MessageMeta {
            turn_id: Some(self.turn.turn_id.clone()),
            attachments: input.attachments.clone(),
            ..Default::default()
        };
        self.save(ChatMessage::user(input.text.as_str()), &question)?;
        let system = prompt::instructions(self.tools, &input);
        loop {
            let said = self.ask(&system).await;
            let mut meta = MessageMeta {
                turn_id: Some(self.turn.turn_id.clone()),
                thinking: said.thinking,
                ..Default::default()
            };
            if !said.text.trim().is_empty() {
                self.text = said.text.clone();
            }
            if let Some(error) = said.broken {
                meta.state = match error {
                    Some(_) => MsgState::Failed,
                    None => MsgState::Stopped,
                };
                meta.error = error.clone();
                self.save(ChatMessage::assistant(said.text), &meta)?;
                return error.map_or(Ok(true), Err);
            }
            let mut calls = said.calls;
            let mut text = said.text;
            if calls.is_empty() {
                calls = extract_raw_tool_calls(&text);
                if calls.is_empty() {
                    self.remarks(&text, &mut meta);
                    self.save(ChatMessage::assistant(text), &meta)?;
                    return Ok(false);
                }
                text.clear();
            }

            // Saved before the tools run, so that nothing they change is without a trace.
            let at = self.save(with_calls(text, calls.clone()), &meta)?;
            run_calls(self.turn, self.store, self.tools, &calls, &mut meta).await?;
            let stopped = self.turn.cancel.stopped();
            if stopped {
                meta.state = MsgState::Stopped;
            }
            self.store
                .set_message_meta(&self.turn.chat_id, at, &meta)
                .map_err(unsaved)?;
            for tool in &meta.tools {
                self.used.push((tool.name.clone(), tool.ok));
                let result = match tool.ok {
                    true => tool.text.clone(),
                    false => format!("error: {}", tool.text),
                };
                let answer = ToolResponse::new(tool.id.clone(), result);
                self.save(ChatMessage::from(answer), &MessageMeta::default())?;
            }
            if stopped {
                return Ok(true);
            }
        }
    }

    /// One request to the model.
    async fn ask(&mut self, system: &str) -> Said {
        let mut said = Said::default();
        let offered = self.tools.offered(&self.turn.flags);
        let request = ModelRequest {
            model: self.model.name.clone(),
            system: system.into(),
            messages: history::to_send(&self.messages),
            tools: offered.iter().map(|d| (d.schema)()).collect(),
            options: self.model.tuning.clone(),
            window: self.model.window,
        };
        let sent = size(&request);
        let cancel = &self.turn.cancel;
        let mut events = tokio::select! {
            biased;
            () = cancel.wait() => {
                said.broken = Some(None);
                return said;
            }
            events = self.model.client.stream(request) => match events {
                Ok(events) => events,
                Err(e) => {
                    said.broken = Some(Some(e));
                    return said;
                }
            },
        };
        let mut usage = None;
        loop {
            let event = tokio::select! {
                biased;
                () = cancel.wait() => {
                    said.broken = Some(None);
                    break;
                }
                event = events.next() => event,
            };
            match event {
                None => break,
                Some(Err(e)) => {
                    said.broken = Some(Some(e));
                    break;
                }
                Some(Ok(ModelEvent::Text(text))) => {
                    said.text.push_str(&text);
                    self.turn.send(TurnEvent::Text { text });
                }
                Some(Ok(ModelEvent::Thinking(text))) => {
                    said.thinking.push_str(&text);
                    self.turn.send(TurnEvent::Thinking { text });
                }
                Some(Ok(ModelEvent::ToolCalls(calls))) => said.calls.extend(calls),
                Some(Ok(ModelEvent::Done { usage: u })) => usage = u,
            }
        }
        let count = |n: Option<i32>| n.map(|n| n.max(0) as u32);
        let input = usage.as_ref().and_then(|u| count(u.prompt_tokens));
        let output = usage.as_ref().and_then(|u| count(u.completion_tokens));
        self.usage.estimated |= input.is_none() || output.is_none();
        self.usage.input_tokens += input.unwrap_or(sent.div_ceil(4) as u32);
        self.usage.output_tokens += output.unwrap_or(said.text.chars().count().div_ceil(4) as u32);
        said
    }

    fn remarks(&self, answer: &str, meta: &mut MessageMeta) {
        for source in self.tools.more() {
            if let Some(text) = source.remark(self.turn, answer, &self.used) {
                let notice = Notice {
                    kind: NoticeKind::Remark,
                    text: Some(text),
                };
                meta.notices.push(notice.clone());
                self.turn.send(TurnEvent::Notice(notice));
            }
        }
    }

    /// Add a message to the chat. Its position comes back.
    fn save(&mut self, message: ChatMessage, meta: &MessageMeta) -> Result<usize, ChatError> {
        let at = self.messages.len();
        let meta = (*meta != MessageMeta::default()).then(|| serde_json::json!(meta));
        self.store
            .append_message_meta(&self.turn.chat_id, at, &message, meta.as_ref())
            .map_err(unsaved)?;
        self.messages.push(message);
        Ok(at)
    }
}

/// The text goes before the calls, but after what some models want back first.
fn with_calls(text: String, calls: Vec<ToolCall>) -> ChatMessage {
    let message = ChatMessage::from(calls);
    if text.trim().is_empty() {
        return message;
    }
    let mut parts = message.content.into_parts();
    let first = parts
        .iter()
        .position(|p| matches!(p, ContentPart::ToolCall(_)));
    parts.insert(first.unwrap_or(0), ContentPart::from_text(text));
    ChatMessage::assistant(MessageContent::from_parts(parts))
}

/// In characters.
fn size(r: &ModelRequest) -> usize {
    let text = |m: &ChatMessage| m.content.size();
    r.system.len()
        + r.messages.iter().map(text).sum::<usize>()
        + r.tools.iter().map(GenaiTool::size).sum::<usize>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ask::Nobody;
    use crate::chat::{Block, BlockKind, BlockOrigin, Cancel, Stop, TurnEvents};
    use crate::models::{FakeClient, ModelInfo, Step};
    use crate::permissions::PermissionGuard;
    use crate::settings::SettingsFile;
    use crate::store::Session;
    use crate::tools::{Group, ToolDef, ToolError, ToolResult, ToolSource, tool};
    use serde_json::{Value, json};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tempfile::TempDir;

    #[derive(Default)]
    struct Heard(Mutex<Vec<String>>);
    impl TurnEvents for Heard {
        fn send(&self, turn: &Turn, event: TurnEvent) {
            let (name, data) = event.message(turn);
            let what = ["text", "name", "ok", "state"].map(|k| match &data[k] {
                Value::Null => String::new(),
                Value::String(s) => format!(" {s}"),
                other => format!(" {other}"),
            });
            self.0.lock().unwrap().push(name + &what.concat());
        }
    }

    /// `look` shows a card and has seen finance data, `fail` fails.
    struct Money;
    #[async_trait::async_trait]
    impl ToolSource for Money {
        fn defs(&self) -> Vec<ToolDef> {
            #[derive(schemars::JsonSchema)]
            #[allow(dead_code)]
            struct None {}
            [
                (
                    "look",
                    (|| tool::<None>("look", "Look.")) as fn() -> GenaiTool,
                ),
                ("fail", || tool::<None>("fail", "Fail.")),
            ]
            .map(|(name, schema)| ToolDef {
                name,
                group: Group::App,
                read_only: true,
                schema,
            })
            .into()
        }
        async fn run(&self, turn: &Turn, name: &str, _: Value) -> ToolResult {
            if name == "fail" {
                return Err(ToolError::new("no such month"));
            }
            turn.flags.set_finance();
            turn.show(Block {
                kind: BlockKind::Transactions,
                title: "October".into(),
                data: json!({}),
                origin: BlockOrigin::App,
                as_of: None,
                has_finance: true,
                side: false,
            });
            Ok("42".into())
        }
        fn instructions(&self) -> String {
            "Say the currency.".into()
        }
        fn remark(&self, _: &Turn, _: &str, used: &[(String, bool)]) -> Option<String> {
            used.is_empty().then(|| "zanto didn't look this up.".into())
        }
    }

    struct Chat {
        store: Store,
        tools: ToolSet,
        heard: Arc<Heard>,
        turn: Turn,
        stop: Stop,
        _dir: TempDir,
    }

    fn chat() -> Chat {
        let dir = TempDir::new().unwrap();
        let store = Store::open_at(&dir.path().join("zanto.db")).unwrap();
        let session = Session::new("", "default");
        store.save_session(&session).unwrap();
        let file = SettingsFile::open(dir.path().join("settings.json"));
        let tools = ToolSet::for_chat(
            Arc::new(PermissionGuard::new(Arc::new(file))),
            &ModelInfo::default(),
            vec![Arc::new(Money)],
            |_| false,
        );
        let heard = Arc::new(Heard::default());
        let (stop, cancel) = Cancel::new();
        let flags = Arc::new(store.flags(&session.id).unwrap());
        let turn = Turn::new(session.id, cancel, flags, Arc::new(Nobody), heard.clone());
        Chat {
            store,
            tools,
            heard,
            turn,
            stop,
            _dir: dir,
        }
    }

    impl Chat {
        async fn ask(&self, client: &FakeClient, text: &str) -> TurnResult {
            let model = Model {
                client,
                name: "m".into(),
                window: 1000,
                tuning: Tuning::default(),
            };
            let input = UserInput {
                text: text.into(),
                ..Default::default()
            };
            run_turn(&self.turn, &model, &self.store, &self.tools, input).await
        }
        fn saved(&self) -> Vec<Option<Value>> {
            self.store.load_message_meta(&self.turn.chat_id).unwrap()
        }
    }

    #[tokio::test]
    async fn an_answer_with_steps_is_shown_and_saved() {
        let chat = chat();
        let client = FakeClient::new([
            vec![
                Step::text("Let me look."),
                Step::call("1", "look", json!({})),
                Step::call("2", "fail", json!({})),
            ],
            vec![Step::text("It was "), Step::text("42.")],
        ]);
        let result = chat.ask(&client, "How much?").await;
        assert_eq!(
            (result.end, result.text.as_str()),
            (TurnEnd::Done, "It was 42.")
        );
        assert!(result.usage.estimated && result.usage.input_tokens > 0);
        assert_eq!(
            *chat.heard.0.lock().unwrap(),
            [
                "turn_started",
                "turn_text Let me look.",
                "turn_tool look",
                "turn_tool fail",
                "turn_block",
                "turn_tool_done 42 true",
                "turn_tool_done no such month false",
                "turn_text It was ",
                "turn_text 42.",
                "turn_ended done",
            ]
        );
        let saved = chat.saved();
        assert_eq!(saved.len(), 5, "question, calls, two results, answer");
        let steps = saved[1].as_ref().unwrap();
        assert_eq!(steps["tools"][1]["ok"], false);
        assert_eq!(steps["blocks"][0]["title"], "October");
        assert!(chat.store.flags(&chat.turn.chat_id).unwrap().finance());

        let sent = client.requests();
        assert!(sent[0].system.contains("Say the currency."));
        let names = |i: usize| -> Vec<String> {
            sent[i].tools.iter().map(|t| t.name.to_string()).collect()
        };
        assert_eq!(names(0), ["look", "fail", "fetch_url", "suggest_next"]);
        assert_eq!(
            names(1),
            ["look", "fail", "suggest_next"],
            "no web after finance data"
        );
        let last = &sent[1].messages;
        assert_eq!(last[1].content.first_text(), Some("Let me look."));
        assert_eq!(
            last[3].content.tool_responses()[0].content,
            json!("error: no such month")
        );
    }

    #[tokio::test]
    async fn a_failure_keeps_the_text_so_far_and_the_question() {
        let chat = chat();
        let busy = ChatError::new(ErrorCode::Busy, None, "HTTP 503");
        let client = FakeClient::new([vec![Step::text("It w"), Step::Fail(busy.clone())]])
            .then_refuse(busy.clone());
        for text in ["It w", ""] {
            let result = chat.ask(&client, "How much?").await;
            assert_eq!(result.end, TurnEnd::Failed(busy.clone()));
            assert_eq!(result.text, text);
            let saved = chat.saved().pop().flatten().unwrap();
            assert_eq!(saved["state"], "failed");
            assert_eq!(saved["error"]["code"], "busy");
        }
        // The empty answer isn't sent, and an amount nobody looked up is marked.
        let client = FakeClient::new([vec![Step::text("5 EUR")]]);
        chat.ask(&client, "And now?").await;
        assert_eq!(client.requests()[0].messages.len(), 4);
        let saved = chat.saved().pop().flatten().unwrap();
        assert_eq!(saved["notices"][0]["text"], "zanto didn't look this up.");
    }

    #[tokio::test]
    async fn stop_ends_the_wait_for_the_model() {
        let long = Duration::from_secs(60);
        let mut connecting = FakeClient::new([vec![]]);
        connecting.connecting = long;
        let answering = FakeClient::new([vec![Step::text("It w"), Step::Wait(long)]]);
        for (client, text) in [(connecting, ""), (answering, "It w")] {
            let chat = chat();
            let stopped = async {
                tokio::time::sleep(Duration::from_millis(30)).await;
                chat.stop.stop();
            };
            let both = async { tokio::join!(chat.ask(&client, "How much?"), stopped).0 };
            let result = tokio::time::timeout(Duration::from_secs(1), both).await;
            let result = result.expect("within a second");
            assert_eq!((result.end, result.text.as_str()), (TurnEnd::Stopped, text));
            let saved = chat.saved().pop().flatten().unwrap();
            assert_eq!(saved["state"], "stopped");
        }
    }
}
