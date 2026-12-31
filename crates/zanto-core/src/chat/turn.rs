//! One answer of the assistant (02 sections 4, 5 and 6).

use super::fallback::extract_raw_tool_calls;
use super::history::{self, estimate, estimate_json};
use super::tools::{STOPPED, run_calls};
use super::types::{
    Attachment, ChatError, ChatFlags, Done, ErrorCode, MessageMeta, MsgState, NextStep, Notice,
    NoticeKind, ToolUse, Turn, TurnEnd, TurnEvent, TurnResult, Usage, UserInput,
};
use super::{BlockOrigin, prompt};
use crate::ask::{Answer, Ask};
use crate::models::{
    GenaiTool, GenaiUsage, ModelClient, ModelEvent, ModelRequest, Provider, ToolCall,
};
use crate::settings::{Settings, SettingsFile, Tuning};
use crate::store::{Store, StoreError};
use crate::tools::outside::Unmark;
use crate::tools::{ToolSet, library};
use genai::chat::{ChatMessage, ChatRole, ContentPart, MessageContent, ToolResponse};
use std::collections::HashMap;
use std::sync::atomic::Ordering::SeqCst;
use std::time::Duration;
use tokio::time::{Instant, sleep, timeout};

/// Who answers.
pub struct Model<'a> {
    pub client: &'a dyn ModelClient,
    pub provider: Provider,
    pub name: String,
    /// In tokens.
    pub window: usize,
    pub tuning: Tuning,
    /// For the consent to send finance data.
    pub settings: &'a SettingsFile,
    /// The server passes it on: Ollama runs it on its own servers.
    pub remote: bool,
    /// Where the client sends. If the saved address is another one by now, nothing that
    /// needs a yes is sent: the yes would be for that other one.
    pub address: Option<String>,
    pub limits: Limits,
}

/// How long to wait, and how often to ask.
#[derive(Debug, Clone)]
pub struct Limits {
    pub first_word: Duration,
    pub silence: Duration,
    /// Then the screen says that the model is loading.
    pub loading: Duration,
    /// Before the second and third try.
    pub retries: [Duration; 2],
    /// Requests of one answer.
    pub rounds: usize,
}

impl Limits {
    pub fn of(provider: Provider) -> Limits {
        // A model on a computer of the user's own may be slow.
        let local = matches!(provider, Provider::Ollama | Provider::Server);
        let wait = Duration::from_secs(if local { 300 } else { 120 });
        Limits {
            first_word: wait,
            silence: wait,
            loading: Duration::from_secs(if local { 15 } else { 3600 }),
            retries: [Duration::from_secs(2), Duration::from_secs(6)],
            rounds: if provider == Provider::Ollama { 10 } else { 25 },
        }
    }
}

impl<'a> Model<'a> {
    pub fn new(
        client: &'a dyn ModelClient,
        provider: Provider,
        name: String,
        window: usize,
        settings: &'a SettingsFile,
    ) -> Self {
        Model {
            client,
            provider,
            name,
            window,
            tuning: settings.get().tuning,
            settings,
            remote: false,
            address: settings.get().options(provider).address,
            limits: Limits::of(provider),
        }
    }

    fn online(&self) -> bool {
        self.remote || self.settings.get().is_online(self.provider)
    }

    fn moved(&self) -> bool {
        self.settings.get().options(self.provider).address != self.address
    }
}

/// Characters of one attached document.
const MOST_ATTACHED: usize = 30_000;
/// Bytes of one answer. A server could send without end.
const LONGEST_ANSWER: usize = 1_000_000;
/// So many of the latest questions are sent with their pictures.
const PICTURE_QUESTIONS: usize = 4;
const SUMMARY_FAILED: &str =
    "Older messages could not be summarized. The assistant no longer sees them.";
const NOT_ALLOWED: &str = "the user didn't allow it";
const SUGGEST: &str = "suggest_next";
const CUT_OFF: &str = "The assistant stopped there. If you asked for more, ask again.";
const ENOUGH: &str = " (Three searches found nothing. Answer now with what you have.)";
const CONTINUE: &str = "The assistant has been working for a while. Continue?";

/// The question before finance data goes online. It names who gets it, or the host.
pub fn consent_question(settings: &Settings, provider: Provider) -> Ask {
    let name = match provider {
        // A server on this Mac is asked for only if it passes the data on, which is Ollama.
        Provider::Server if !settings.is_online(provider) => "Ollama's online service".into(),
        _ => settings.name_of(provider),
    };
    Ask::Confirm {
        text: format!(
            "Send finance data to {name}? To answer, the assistant sends the transactions, \
             amounts and names it looks up, and the pictures of this chat, to {name}. zanto itself keeps no copy anywhere else."
        ),
        yes: format!("Allow for {name}"),
        no: "Not now".into(),
    }
}

/// What a new chat costs before the user types: instructions and tools.
pub fn instruction_tokens(tools: &ToolSet, flags: &ChatFlags) -> usize {
    let offered = tools.offered(flags);
    let schemas: Vec<GenaiTool> = offered.iter().map(|d| (d.schema)()).collect();
    estimate(&prompt::instructions(tools, &UserInput::default())) + tools_size(&schemas)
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
    let mut run = Run::new(turn, model, store, tools);
    let end = run.answer(input).await;
    run.end(end)
}

/// Run the last question of the chat again, after `Store::delete_after`.
pub async fn run_again(
    turn: &Turn,
    model: &Model<'_>,
    store: &Store,
    tools: &ToolSet,
    input: UserInput,
) -> TurnResult {
    turn.send(TurnEvent::Started);
    let mut run = Run::new(turn, model, store, tools);
    let end = run.again(input).await;
    run.end(end)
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
    /// The whole chat, as it may be sent.
    messages: Vec<history::Placed>,
    text: String,
    usage: Usage,
    /// Tools of this answer, and whether they worked.
    used: Vec<(String, bool)>,
    /// What this answer saved, and what the user declined.
    done: Vec<(String, Done)>,
    /// The next words of the model are not shown: zanto's line takes their place.
    quiet: bool,
    /// The chat had seen finance data before this question, so its history holds some.
    old_finance: bool,
    declined: bool,
    /// Said under the answer: what of the attached files wasn't sent.
    remarks: Vec<String>,
    /// The stored pictures of questions, by position.
    pictures: HashMap<usize, Vec<(i64, String)>>,
}

/// What the model said to one request.
#[derive(Default)]
struct Said {
    text: String,
    /// The words as the model wrote them. A call in words is read from these, so that taking
    /// the mark of `outside` out of them makes none.
    written: String,
    thinking: String,
    calls: Vec<ToolCall>,
    /// Stopped or failed in the middle.
    broken: Option<Option<ChatError>>,
}

impl<'a> Run<'a> {
    fn new(turn: &'a Turn, model: &'a Model<'a>, store: &'a Store, tools: &'a ToolSet) -> Self {
        Run {
            turn,
            model,
            store,
            tools,
            messages: Vec::new(),
            text: String::new(),
            usage: Usage::default(),
            used: Vec::new(),
            done: Vec::new(),
            quiet: false,
            old_finance: false,
            declined: false,
            remarks: Vec::new(),
            pictures: HashMap::new(),
        }
    }

    /// `Ok(true)`: stopped.
    fn end(self, end: Result<bool, ChatError>) -> TurnResult {
        let end = match end {
            Ok(true) => TurnEnd::Stopped,
            Ok(false) => TurnEnd::Done,
            Err(e) => TurnEnd::Failed(e),
        };
        let (state, error) = match &end {
            TurnEnd::Done => (MsgState::Done, None),
            TurnEnd::Stopped => (MsgState::Stopped, None),
            TurnEnd::Failed(e) => (MsgState::Failed, Some(e.clone())),
        };
        self.turn.send(TurnEvent::Ended {
            state,
            error,
            usage: self.usage,
        });
        TurnResult {
            end,
            text: self.text,
            usage: self.usage,
        }
    }

    fn load(&mut self) -> Result<(), ChatError> {
        let rows = self.store.rows(&self.turn.chat_id).map_err(unsaved)?;
        let placed = rows.into_iter().filter_map(|row| {
            let mut message = row.message?;
            if row.role == "user"
                && let Some(files) = row.meta.as_ref().and_then(|m| m["attachments"].as_array())
            {
                // Any picture can show a statement, so each counts as finance data.
                if files
                    .iter()
                    .any(|a| a["isImage"] == true || a["fileId"].is_i64())
                {
                    self.turn.flags.set_finance();
                }
                let pictures = files
                    .iter()
                    .filter_map(|a| Some((a["fileId"].as_i64()?, a["name"].as_str()?.to_string())));
                self.pictures.insert(row.position, pictures.collect());
            }
            // The first part is what the user typed; the others are attached files.
            if row.role == "user"
                && let Some(typed) = message.content.first_text()
                && !typed.starts_with("\n[Attached file: ")
            {
                let day = row.meta.as_ref().and_then(|m| m["day"].as_str());
                self.turn.said_on(typed, day.unwrap_or(""));
            }
            let answers = row.meta.as_ref().and_then(|m| m["answers"].as_array());
            for answer in answers.into_iter().flatten().filter_map(|a| a.as_str()) {
                self.turn.heard_before(answer);
            }
            let tools = row.meta.as_ref().and_then(|m| m["tools"].as_array());
            for tool in tools.into_iter().flatten() {
                if let (Some(name), Some(text), Some(true)) = (
                    tool["name"].as_str(),
                    tool["text"].as_str(),
                    tool["ok"].as_bool(),
                ) {
                    self.turn.saw(name, text);
                }
            }
            let stopped = row.meta.is_some_and(|m| m["state"] == "stopped");
            let empty = !message.content.contains_tool_call()
                && message
                    .content
                    .joined_texts()
                    .is_none_or(|t| t.trim().is_empty());
            if stopped && empty && row.role == "assistant" {
                message = ChatMessage::assistant("[stopped by the user]");
            }
            Some((row.position, message))
        });
        self.messages = placed.collect();
        Ok(())
    }

    async fn answer(&mut self, input: UserInput) -> Result<bool, ChatError> {
        self.load()?;
        self.old_finance = self.turn.flags.finance();
        let finance =
            |a: &Attachment| a.as_statement.is_some() || a.is_image || a.file_id.is_some();
        if input.attachments.iter().any(finance) {
            self.turn.flags.set_finance();
            self.old_finance = true;
        }
        let question = MessageMeta {
            turn_id: Some(self.turn.turn_id.clone()),
            attachments: input.attachments.clone(),
            day: Some(crate::time::today()),
            ..Default::default()
        };
        self.turn.said(&input.text);
        // The text the user typed stays the first part, which is what the screen shows.
        let mut parts = vec![ContentPart::from_text(input.text.clone())];
        // The documents of one message get at most half of what is free (02 section 5).
        let window = self.model.window;
        let taken = instruction_tokens(self.tools, &self.turn.flags) + (window / 4).min(8192);
        let mut left = window.saturating_sub(taken) / 2 * 4;
        for file in &input.attachments {
            if let Some(id) = file.file_id {
                self.store
                    .claim_picture(id, &self.turn.chat_id)
                    .map_err(unsaved)?;
                let at = self.messages.last().map_or(0, |(at, _)| at + 1);
                self.pictures
                    .entry(at)
                    .or_default()
                    .push((id, file.name.clone()));
            }
            let Some(path) = &file.path else { continue };
            parts.push(ContentPart::from_text(format!("\n[Attached file: {path}]")));
            if file.is_image {
                continue;
            }
            let shared = file.as_statement.is_some();
            let most = left.min(MOST_ATTACHED);
            let (text, note, used) =
                library::attached(self.tools, self.turn, path, shared, most).await;
            left -= used.min(left);
            parts.push(ContentPart::from_text(format!("\n{text}")));
            self.remarks.extend(note);
        }
        self.save(
            ChatMessage::user(MessageContent::from_parts(parts)),
            &question,
        )?;
        self.rounds(input).await
    }

    async fn again(&mut self, input: UserInput) -> Result<bool, ChatError> {
        self.load()?;
        self.old_finance = self.turn.flags.finance();
        self.rounds(input).await
    }

    async fn rounds(&mut self, mut input: UserInput) -> Result<bool, ChatError> {
        let attached = self.messages.iter().any(|(_, m)| {
            m.content
                .texts()
                .iter()
                .any(|t| t.contains("[Attached file: "))
        });
        if attached || !input.attachments.is_empty() {
            self.turn.flags.set_files();
        }
        self.store
            .save_flags(&self.turn.chat_id, &self.turn.flags)
            .map_err(unsaved)?;
        // Skill and context files get at most a quarter of the window.
        let most = self.model.window;
        let mut remarks = std::mem::take(&mut self.remarks);
        for (what, text) in [
            ("skill", &mut input.skill),
            ("context files", &mut input.context),
        ] {
            if let Some(text) = text
                && estimate(text) > most / 8
            {
                *text = history::cut(text, most / 2);
                remarks.push(format!("zanto sent only the start of your {what}."));
            }
        }
        let system = prompt::instructions(self.tools, &input);
        if let Some(page) = &input.looking_at {
            self.turn.saw("looking_at", &page.to_string());
        }

        let local = self.model.provider == Provider::Ollama;
        let (mut rounds, mut same, mut empty_searches) = (0, 0, 0);
        let mut last_call = None;
        let mut without_tools = false;
        let mut notices = Vec::new();
        // The last calls were all changes, all went well, and the model's words aren't
        // needed: it may do more, but zanto words the end.
        let mut closing = false;
        for text in remarks {
            self.notice(&mut notices, NoticeKind::Remark, Some(text));
        }
        loop {
            if self.turn.cancel.stopped() {
                return self.stopped(notices);
            }
            if !self.consented().await && self.old_finance {
                // What was saved stays saved: that is no failure of the answer.
                if closing {
                    return self.close_cut_off(String::new(), notices);
                }
                // Not a matter of a yes: that would be for the new address.
                let error = match self.model.moved() {
                    true => self.error(ErrorCode::Other, "The address was changed. Try again."),
                    false => self.error(ErrorCode::NeedsConsent, ""),
                };
                return self.failed(error, String::new(), String::new(), notices);
            }
            if self.turn.cancel.stopped() {
                return self.stopped(notices);
            }
            rounds += 1;
            without_tools |= local && rounds >= self.model.limits.rounds;
            let request = match self.request(&system, without_tools, &mut notices).await? {
                Ok(request) => request,
                Err(None) => return self.stopped(notices),
                Err(Some(_)) if closing => return self.close_cut_off(String::new(), notices),
                Err(Some(error)) => {
                    return self.failed(error, String::new(), String::new(), notices);
                }
            };
            let offered: Vec<String> = request.tools.iter().map(|t| t.name.to_string()).collect();
            self.quiet = closing;
            let said = self.ask(request, &mut notices).await;
            if !said.text.trim().is_empty() && !closing {
                self.text = said.text.clone();
            }
            // Whether the window has words of this request, zanto's line before them.
            let streamed = !closing && !said.text.is_empty();
            match said.broken {
                Some(Some(_)) if closing => return self.close_cut_off(said.thinking, notices),
                Some(Some(error)) => return self.failed(error, said.text, said.thinking, notices),
                Some(None) => {
                    // Words that were held back stay unseen.
                    let words = if closing { String::new() } else { said.text };
                    return self.stopped_after(words, streamed, said.thinking, notices);
                }
                None => {}
            }
            let mut meta = MessageMeta {
                thinking: said.thinking,
                notices: std::mem::take(&mut notices),
                ..self.meta()
            };
            let mut calls = said.calls;
            let mut text = said.text;
            let had_words = !text.trim().is_empty();
            // A local model may write its call as text.
            if calls.is_empty() && local {
                calls = extract_raw_tool_calls(&said.written, &offered);
                if !calls.is_empty() {
                    text.clear();
                    self.text.clear();
                }
            }
            // With more than the end of the answer in them, held back words are as any
            // others.
            if closing {
                if without_tools || calls.iter().all(|c| self.tools.shows_only(&c.fn_name)) {
                    if calls.is_empty() || without_tools {
                        let cut = (without_tools && self.saved()).then_some(CUT_OFF);
                        return self.close(meta, Vec::new(), cut);
                    }
                    text.clear();
                } else if !text.is_empty() && !calls.iter().any(|c| self.is_change(&c.fn_name)) {
                    self.text = text.clone();
                    self.turn.send(TurnEvent::Text { text: text.clone() });
                }
            }
            if calls.is_empty() || without_tools {
                // The tool rounds ran out: the user may have asked for more.
                let cut = (without_tools && self.saved()).then_some(CUT_OFF);
                // The window has the line without that sentence.
                if cut.is_some() && streamed {
                    self.turn.send(TurnEvent::TextDropped);
                }
                let text = self.behind_line(text, streamed && cut.is_none(), cut);
                self.finish(&text, &mut meta);
                self.save(ChatMessage::assistant(text), &meta)?;
                return Ok(false);
            }

            for call in &calls {
                let now = Some((call.fn_name.clone(), call.fn_arguments.to_string()));
                same = if now == last_call { same + 1 } else { 1 };
                last_call = now;
            }
            // Words said before a change has happened must not stay as a claim of it.
            let changing = calls.iter().any(|c| self.is_change(&c.fn_name));
            let only_suggest = calls.iter().all(|c| c.fn_name == SUGGEST);
            // zanto's line stands before the model's last words: these, if the model only
            // suggests what to do next.
            let line = self.line().is_some();
            let last_words = line && only_suggest && !text.trim().is_empty();
            if changing {
                text.clear();
                if streamed {
                    self.text.clear();
                    self.turn.send(TurnEvent::TextDropped);
                }
            } else if last_words {
                text = self.behind_line(text, true, None);
            } else if line && streamed {
                // Not the last words after all: the line waits.
                self.turn.send(TurnEvent::TextDropped);
                if !text.is_empty() {
                    self.turn.send(TurnEvent::Text { text: text.clone() });
                }
            }
            // Saved before the tools run, so that nothing they change is without a trace.
            let message = with_calls(text, calls.clone());
            let at = self.save(message, &meta)?;
            let done = run_calls(self.turn, self.store, self.tools, &calls, &mut meta).await?;
            let declined = done
                .iter()
                .any(|(name, d)| *d == Done::Declined && self.is_change(name));
            let changes_and_shows = calls
                .iter()
                .all(|c| self.is_change(&c.fn_name) || self.tools.shows_only(&c.fn_name));
            let all_ok = meta
                .tools
                .iter()
                .all(|t| t.ok || self.tools.shows_only(&t.name));
            let was_closing = closing;
            self.done.extend(done);
            if !self.consented().await {
                for tool in &mut meta.tools {
                    (tool.ok, tool.text) = (false, NOT_ALLOWED.into());
                }
            }
            for tool in &meta.tools {
                self.used.push((tool.name.clone(), tool.ok));
                // Only after the step: a call can't use what it has not read yet.
                if tool.ok {
                    self.turn.saw(&tool.name, &tool.text);
                }
                if is_search(&tool.name) {
                    empty_searches = if found_nothing(tool) {
                        empty_searches + 1
                    } else {
                        0
                    };
                }
            }
            closing =
                !self.words_needed() && changes_and_shows && all_ok && (changing || was_closing);
            let stopped = self.turn.cancel.stopped();
            if stopped {
                meta.state = MsgState::Stopped;
            }
            // `suggest_next` ends the answer, unless nothing was said yet. Words with a
            // change count too, though they aren't shown: zanto words the end.
            let suggested = !stopped && meta.tools.iter().any(|t| t.name == SUGGEST && t.ok);
            let ends = !stopped
                && (last_words || (suggested && !changing && !closing && !self.text.is_empty()));
            // Skip or No ends the answer, unless the model has something read to tell.
            let close = !stopped
                && !last_words
                && ((declined && !self.has_to_tell())
                    || (ends && self.line().is_some())
                    || (suggested
                        && closing
                        && (was_closing || had_words || !self.text.is_empty())));
            if ends && !close {
                let answer = self.text.clone();
                self.finish(&answer, &mut meta);
            }
            self.store
                .set_message_meta(&self.turn.chat_id, at, &meta)
                .map_err(unsaved)?;
            for (i, tool) in meta.tools.iter().enumerate() {
                let mut result = match tool.ok {
                    true => tool.text.clone(),
                    false => format!("error: {}", tool.text),
                };
                if empty_searches >= 3 && i + 1 == meta.tools.len() {
                    result.push_str(ENOUGH);
                    empty_searches = 0;
                }
                let mut answer = ToolResponse::new(tool.id.clone(), result);
                // Google wants the name too.
                answer.fn_name = Some(tool.name.clone());
                self.save(ChatMessage::from(answer), &MessageMeta::default())?;
            }
            if stopped {
                // What was saved stays saved: the user only stopped the rest.
                if self.saved() && !last_words {
                    return self.stopped(Vec::new());
                }
                return Ok(true);
            }
            if close {
                return self.close(self.meta(), meta.tools, None);
            }
            if ends {
                return Ok(false);
            }
            if same >= 3 || (!local && rounds >= self.model.limits.rounds) {
                let ask = Ask::Confirm {
                    text: CONTINUE.into(),
                    yes: "Continue".into(),
                    no: "Stop here".into(),
                };
                match self.question(ask).await {
                    Some(Answer::Yes) => (rounds, same) = (0, 0),
                    Some(_) if closing || self.line().is_some() => {
                        return self.close(self.meta(), Vec::new(), None);
                    }
                    Some(_) => {
                        let mut meta = self.meta();
                        self.finish("", &mut meta);
                        self.save(ChatMessage::assistant(""), &meta)?;
                        return Ok(false);
                    }
                    None if self.saved() => return self.stopped(Vec::new()),
                    None => return Ok(true),
                }
            }
        }
    }

    fn meta(&self) -> MessageMeta {
        MessageMeta {
            turn_id: Some(self.turn.turn_id.clone()),
            ..Default::default()
        }
    }

    fn error(&self, code: ErrorCode, detail: &str) -> ChatError {
        ChatError::new(code, Some(self.model.provider), detail)
    }

    fn stopped(&mut self, notices: Vec<Notice>) -> Result<bool, ChatError> {
        self.stopped_after(String::new(), false, String::new(), notices)
    }

    /// Stopped, with what was said until then.
    fn stopped_after(
        &mut self,
        words: String,
        streamed: bool,
        thinking: String,
        notices: Vec<Notice>,
    ) -> Result<bool, ChatError> {
        let meta = MessageMeta {
            state: MsgState::Stopped,
            thinking,
            notices,
            ..self.meta()
        };
        let text = self.behind_line(words, streamed, None);
        self.save(ChatMessage::assistant(text), &meta)?;
        Ok(true)
    }

    fn failed(
        &mut self,
        error: ChatError,
        text: String,
        thinking: String,
        notices: Vec<Notice>,
    ) -> Result<bool, ChatError> {
        let meta = MessageMeta {
            state: MsgState::Failed,
            error: Some(error.clone()),
            thinking,
            notices,
            ..self.meta()
        };
        let streamed = !text.is_empty();
        let text = self.behind_line(text, streamed, None);
        self.save(ChatMessage::assistant(text), &meta)?;
        Err(error)
    }

    fn is_change(&self, name: &str) -> bool {
        self.tools.more().iter().any(|s| s.is_change(name))
    }

    fn saved(&self) -> bool {
        self.done
            .iter()
            .any(|(name, d)| *d != Done::Declined && self.is_change(name))
    }

    /// Whether this answer has something that only the model can tell: a reading tool of
    /// the app has worked, or one that needs its words was called.
    fn has_to_tell(&self) -> bool {
        let needs = |name: &str| self.tools.more().iter().any(|s| s.needs_words(name));
        self.used
            .iter()
            .any(|(name, ok)| (*ok && self.tools.reads_app(name)) || needs(name))
    }

    /// Whether the model has more to tell than what zanto's line says: see `has_to_tell`,
    /// or something failed after a change. A tool that only shows or asks doesn't count.
    fn words_needed(&self) -> bool {
        let changed = self
            .used
            .iter()
            .position(|(name, ok)| *ok && self.is_change(name));
        let failed = |(name, ok): &(String, bool)| !ok && !self.tools.shows_only(name);
        self.has_to_tell() || changed.is_some_and(|at| self.used[at..].iter().any(failed))
    }

    /// The source whose change it was words the line.
    fn closing_line(&self) -> String {
        let source = self
            .tools
            .more()
            .iter()
            .find(|s| self.used.iter().any(|(name, _)| s.is_change(name)));
        source.map_or_else(String::new, |s| s.closing_line(&self.done))
    }

    /// That line, once this answer has saved or the user has declined something.
    fn line(&self) -> Option<String> {
        let any = self.done.iter().any(|(name, _)| self.is_change(name));
        any.then(|| self.closing_line())
    }

    /// The last message of an answer: zanto's line, if there is one, before the model's
    /// `words`. `streamed`: the window has had words, and so the line before them.
    /// `after`: what stands behind the line.
    fn behind_line(&mut self, words: String, streamed: bool, after: Option<&str>) -> String {
        let Some(mut line) = self.line() else {
            return words;
        };
        if let Some(after) = after {
            line = format!("{line} {after}");
        }
        self.text = match words.trim().is_empty() {
            true => line.clone(),
            false => format!("{line}\n\n{words}"),
        };
        if !streamed {
            let text = match after {
                Some(_) => self.text.clone(),
                None => line,
            };
            self.turn.send(TurnEvent::Text { text });
        }
        self.text.clone()
    }

    /// End the answer with zanto's line in place of the model's words. `calls`: of the last
    /// round, for what the assistant suggests next. `after`: what stands behind the line.
    fn close(
        &mut self,
        mut meta: MessageMeta,
        calls: Vec<ToolUse>,
        after: Option<&str>,
    ) -> Result<bool, ChatError> {
        let mut line = self.closing_line();
        if let Some(after) = after {
            line = format!("{line} {after}");
        }
        self.turn.send(TurnEvent::Text { text: line.clone() });
        self.text = line.clone();
        meta.tools = calls;
        self.finish("", &mut meta);
        meta.tools.clear();
        self.save(ChatMessage::assistant(line), &meta)?;
        Ok(false)
    }

    /// The model can't go on after a save: the line, and that there may be more to do.
    fn close_cut_off(&mut self, thinking: String, notices: Vec<Notice>) -> Result<bool, ChatError> {
        let meta = MessageMeta {
            thinking,
            notices,
            ..self.meta()
        };
        self.close(meta, Vec::new(), Some(CUT_OFF))
    }

    fn notice(&self, notices: &mut Vec<Notice>, kind: NoticeKind, text: Option<String>) {
        let notice = Notice { kind, text };
        notices.push(notice.clone());
        self.turn.send(TurnEvent::Notice(notice));
    }

    /// Ask the user. None: stopped meanwhile.
    async fn question(&self, ask: Ask) -> Option<Answer> {
        tokio::select! {
            biased;
            () = self.turn.cancel.wait() => None,
            answer = self.turn.interactor.ask(Some(self.turn), ask) => Some(answer),
        }
    }

    /// Whether what this chat has seen may be sent to the model. Asked before every request.
    async fn consented(&mut self) -> bool {
        let provider = self.model.provider;
        if !self.turn.flags.saw_finance.load(SeqCst) {
            return true;
        }
        if self.model.moved() {
            return false;
        }
        if !self.model.online()
            || self
                .model
                .settings
                .get()
                .finance_consent
                .contains(&provider)
        {
            return true;
        }
        if self.declined {
            return false;
        }
        let ask = consent_question(&self.model.settings.get(), provider);
        // The address may change while the question is open.
        if self.question(ask).await == Some(Answer::Yes) && !self.model.moved() {
            // If it can't be saved, it counts for this time only. The file may have another
            // address by now: another program can have saved it.
            let _ = self.model.settings.update(|s| {
                let same = s.options(provider).address == self.model.address;
                if same && !s.finance_consent.contains(&provider) {
                    s.finance_consent.push(provider);
                }
            });
            return !self.model.moved();
        }
        self.declined = true;
        false
    }

    /// Pictures are added only now, and only to the latest questions. Later the model sees
    /// their names.
    fn with_pictures(&self, mut messages: Vec<history::Placed>) -> Vec<history::Placed> {
        let questions = messages
            .iter_mut()
            .filter(|(_, m)| matches!(m.role, ChatRole::User));
        for (i, (at, message)) in questions.rev().enumerate() {
            let Some(pictures) = self.pictures.get(at) else {
                continue;
            };
            let mut parts = message.content.clone().into_parts();
            for (id, name) in pictures {
                let found = (i < PICTURE_QUESTIONS)
                    .then(|| self.store.picture(*id).ok().flatten())
                    .flatten();
                parts.push(match found {
                    Some((mime, data)) => {
                        ContentPart::from_binary_base64(mime, data, Some(name.clone()))
                    }
                    None => ContentPart::from_text(format!("\n[picture: {name}]")),
                });
            }
            message.content = MessageContent::from_parts(parts);
        }
        messages
    }

    /// The next request, with the history fitted into the window. `Err(None)`: stopped.
    async fn request(
        &mut self,
        system: &str,
        without_tools: bool,
        notices: &mut Vec<Notice>,
    ) -> Result<Result<ModelRequest, Option<ChatError>>, ChatError> {
        let offered = match without_tools {
            true => Vec::new(),
            false => self.tools.offered(&self.turn.flags),
        };
        let tools: Vec<GenaiTool> = offered.iter().map(|d| (d.schema)()).collect();
        let window = self.model.window;
        let taken = estimate(system) + tools_size(&tools) + (window / 4).min(8192);
        let (mut summary, after) = self.store.summary(&self.turn.chat_id).map_err(unsaved)?;
        let budget = window.saturating_sub(taken);
        let tidied = self.with_pictures(history::tidy(self.messages.clone()));
        let left = budget.saturating_sub(summary.as_deref().map_or(0, estimate));
        let Some(fit) = history::fit(&tidied, after, left) else {
            return Ok(Err(Some(self.error(ErrorCode::TooLong, ""))));
        };
        if let Some(upto) = fit.upto {
            let new = tokio::select! {
                biased;
                () = self.turn.cancel.wait() => return Ok(Err(None)),
                new = timeout(
                    self.model.limits.first_word,
                    history::summarize(self.model, summary.as_deref(), &fit.dropped),
                ) => new,
            };
            match new {
                Ok(Ok(new)) => {
                    summary = Some(new);
                    self.notice(notices, NoticeKind::Summarized, None);
                }
                _ => self.notice(
                    notices,
                    NoticeKind::SummaryFailed,
                    Some(SUMMARY_FAILED.into()),
                ),
            }
            self.store
                .set_summary_upto(&self.turn.chat_id, summary.as_deref(), upto)
                .map_err(unsaved)?;
        }
        let mut system = system.to_string();
        if let Some(summary) = summary {
            system = format!("{system}\n\nEarlier in this chat, summarized:\n{summary}");
        }
        Ok(Ok(ModelRequest {
            model: self.model.name.clone(),
            system,
            messages: fit.send,
            tools,
            options: self.model.tuning.clone(),
            window,
        }))
    }

    /// One request, tried again if that may help and nothing was shown.
    async fn ask(&mut self, request: ModelRequest, notices: &mut Vec<Notice>) -> Said {
        let mut again = self.model.limits.retries.iter();
        let mut was_empty = false;
        loop {
            let sent = size(&request);
            let mut said = self.once(request.clone(), notices).await;
            self.count(sent, &said);
            let shown = !said.0.text.is_empty();
            let wait = match &said.0.broken {
                Some(Some(e))
                    if !shown && matches!(e.code, ErrorCode::Busy | ErrorCode::Offline) =>
                {
                    again.next().copied()
                }
                // No words are fine where zanto has a line to show.
                None if !shown
                    && said.0.calls.is_empty()
                    && !self.quiet
                    && self.line().is_none() =>
                {
                    if was_empty {
                        said.0.broken = Some(Some(self.error(ErrorCode::Empty, "")));
                        None
                    } else {
                        was_empty = true;
                        Some(Duration::ZERO)
                    }
                }
                _ => None,
            };
            let Some(wait) = wait else {
                return said.0;
            };
            if !wait.is_zero() {
                self.notice(notices, NoticeKind::TryingAgain, None);
                tokio::select! {
                    biased;
                    () = self.turn.cancel.wait() => {
                        said.0.broken = Some(None);
                        return said.0;
                    }
                    () = sleep(wait) => {}
                }
            }
        }
    }

    async fn once(
        &mut self,
        request: ModelRequest,
        notices: &mut Vec<Notice>,
    ) -> (Said, Option<GenaiUsage>) {
        let mut said = Said::default();
        let mut usage = None;
        let limits = &self.model.limits;
        let cancel = &self.turn.cancel;
        let start = Instant::now();
        let mut loading = Some(start + limits.loading);
        let mut deadline = start + limits.first_word;
        let client = self.model.client;
        let mut connecting = Some(client.stream(request));
        let mut events = None;
        let mut unmark = Unmark::default();
        loop {
            let next = async {
                match (&mut connecting, &mut events) {
                    (Some(c), _) => Next::Connected(c.await),
                    (None, Some(e)) => Next::Event(futures::StreamExt::next(e).await),
                    (None, None) => Next::Event(None),
                }
            };
            let next = tokio::select! {
                biased;
                () = cancel.wait() => {
                    said.broken = Some(None);
                    break;
                }
                next = next => next,
                () = sleep_until(loading) => Next::Slow,
                () = tokio::time::sleep_until(deadline) => {
                    said.broken = Some(Some(self.error(ErrorCode::Timeout, "")));
                    break;
                }
            };
            let event = match next {
                Next::Slow => {
                    loading = None;
                    self.notice(notices, NoticeKind::LoadingModel, None);
                    continue;
                }
                Next::Connected(found) => {
                    connecting = None;
                    match found {
                        Ok(stream) => events = Some(stream),
                        Err(e) => {
                            said.broken = Some(Some(e));
                            break;
                        }
                    }
                    continue;
                }
                Next::Event(None) => break,
                Next::Event(Some(Err(e))) => {
                    said.broken = Some(Some(e));
                    break;
                }
                Next::Event(Some(Ok(event))) => event,
            };
            loading = None;
            deadline = Instant::now() + limits.silence;
            match event {
                ModelEvent::Text(text) => {
                    said.written.push_str(&text);
                    let text = unmark.push(&text);
                    self.heard(&mut said, text);
                }
                ModelEvent::Thinking(text) => {
                    said.thinking.push_str(&text);
                    self.turn.send(TurnEvent::Thinking { text });
                }
                ModelEvent::ToolCalls(calls) => said.calls.extend(calls),
                ModelEvent::Done { usage: u } => usage = u,
            }
            if said.written.len() + said.thinking.len() > LONGEST_ANSWER {
                said.broken = Some(Some(
                    self.error(ErrorCode::Other, "the answer was too long"),
                ));
                break;
            }
        }
        self.heard(&mut said, unmark.end());
        (said, usage)
    }

    /// Words of the answer: kept, and shown unless they are held back.
    fn heard(&self, said: &mut Said, text: String) {
        if text.is_empty() {
            return;
        }
        if !self.quiet
            && said.text.is_empty()
            && let Some(line) = self.line()
        {
            let text = format!("{line}\n\n");
            self.turn.send(TurnEvent::Text { text });
        }
        said.text.push_str(&text);
        if !self.quiet {
            self.turn.send(TurnEvent::Text { text });
        }
    }

    fn count(&mut self, sent: usize, (said, usage): &(Said, Option<GenaiUsage>)) {
        let count = |n: Option<i32>| n.map(|n| n.max(0) as u32);
        let input = usage.as_ref().and_then(|u| count(u.prompt_tokens));
        let output = usage.as_ref().and_then(|u| count(u.completion_tokens));
        self.usage.estimated |= input.is_none() || output.is_none();
        self.usage.input_tokens += input.unwrap_or(sent as u32);
        let used = u64::from(input.unwrap_or(sent as u32));
        self.usage.context = (used * 100 / self.model.window.max(1) as u64).min(100) as u8;
        self.usage.output_tokens += output.unwrap_or(estimate(&said.text) as u32);
    }

    /// Remarks and next steps below a finished answer.
    fn finish(&self, answer: &str, meta: &mut MessageMeta) {
        // zanto's line says what was changed: no remark on the words may say otherwise.
        let answer = match self.line() {
            Some(_) => "",
            None => answer,
        };
        for source in self.tools.more() {
            if let Some(text) = source.remark(self.turn, answer, &self.used) {
                self.notice(&mut meta.notices, NoticeKind::Remark, Some(text));
            }
        }
        let more = self.tools.more().iter();
        let mut steps: Vec<NextStep> = more
            .flat_map(|s| s.next_steps(self.turn, &self.used))
            .collect();
        // A web page could have written the assistant's.
        if !self.turn.flags.outside() {
            let suggested = meta
                .tools
                .iter()
                .filter(|t| t.name == "suggest_next" && t.ok)
                .filter_map(|t| t.args["texts"].as_array())
                .flatten()
                .filter_map(|t| t.as_str())
                .map(str::trim)
                .filter(|t| !t.is_empty());
            steps.extend(suggested.map(|t| NextStep {
                text: t.chars().take(80).collect(),
                from: BlockOrigin::Assistant,
                page: None,
            }));
        }
        steps.truncate(3);
        if !steps.is_empty() {
            meta.next_steps = steps.clone();
            self.turn.send(TurnEvent::NextSteps { steps });
        }
    }

    /// Add a message to the chat. Its position comes back.
    fn save(&mut self, message: ChatMessage, meta: &MessageMeta) -> Result<usize, ChatError> {
        let meta = (*meta != MessageMeta::default()).then(|| serde_json::json!(meta));
        let at = self
            .store
            .append(&self.turn.chat_id, &message, meta.as_ref())
            .map_err(unsaved)?;
        self.messages.push((at, message));
        Ok(at)
    }
}

enum Next {
    Connected(Result<crate::models::ModelStream, ChatError>),
    Event(Option<Result<ModelEvent, ChatError>>),
    Slow,
}

async fn sleep_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

fn is_search(name: &str) -> bool {
    name.starts_with("search_") || name.starts_with("find_") || name == "list_saved"
}

fn found_nothing(tool: &ToolUse) -> bool {
    let text = tool.text.trim();
    !tool.ok && tool.text != STOPPED
        || text.is_empty()
        || text == "[]"
        || ["No ", "Nothing"].iter().any(|s| text.starts_with(s))
}

fn tools_size(tools: &[GenaiTool]) -> usize {
    tools.iter().map(tool_tokens).sum()
}

pub(super) fn tool_tokens(tool: &GenaiTool) -> usize {
    let schema = tool.schema.as_ref().map(|s| s.to_string());
    estimate_json(&format!(
        "{}{}{}",
        tool.name,
        tool.description.as_deref().unwrap_or_default(),
        schema.unwrap_or_default()
    ))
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

/// In tokens, about.
fn size(r: &ModelRequest) -> usize {
    estimate(&r.system)
        + r.messages.iter().map(history::tokens).sum::<usize>()
        + tools_size(&r.tools)
}

#[cfg(test)]
#[path = "turn_tests.rs"]
mod tests;
