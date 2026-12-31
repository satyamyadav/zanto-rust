use super::*;
use crate::ask::{Interactor, Nobody};
use crate::chat::{AsStatement, Attachment, Done};
use crate::chat::{Block, BlockKind, BlockOrigin, Cancel, Stop, TurnEvents};
use crate::models::{FakeClient, ModelInfo, Step};
use crate::permissions::PermissionGuard;
use crate::settings::SettingsFile;
use crate::store::Session;
use crate::tools::testing::Script;
use crate::tools::{Group, ToolDef, ToolError, ToolResult, ToolSource, tool};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;
use tokio::sync::Notify;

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
    file: Arc<SettingsFile>,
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
    let file = Arc::new(SettingsFile::open(dir.path().join("settings.json")));
    let tools = ToolSet::for_chat(
        Arc::new(PermissionGuard::new(file.clone())),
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
        file,
        tools,
        heard,
        turn,
        stop,
        _dir: dir,
    }
}

impl Chat {
    fn model<'a>(&'a self, client: &'a FakeClient) -> Model<'a> {
        let provider = Provider::Ollama;
        Model::new(client, provider, "m".into(), 8000, &self.file)
    }
    async fn ask(&self, client: &FakeClient, text: &str) -> TurnResult {
        let model = self.model(client);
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
    assert!((1..=100).contains(&result.usage.context));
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
    let names =
        |i: usize| -> Vec<String> { sent[i].tools.iter().map(|t| t.name.to_string()).collect() };
    assert_eq!(
        names(0),
        [
            "look",
            "fail",
            "fetch_url",
            "show",
            "save_document",
            "list_saved",
            "read_saved",
            "suggest_next"
        ]
    );
    assert_eq!(
        names(1),
        [
            "look",
            "fail",
            "show",
            "save_document",
            "list_saved",
            "read_saved",
            "suggest_next"
        ],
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
    let busy = ChatError::new(ErrorCode::Other, None, "HTTP 503");
    let client = FakeClient::new([vec![Step::text("It w"), Step::Fail(busy.clone())]])
        .then_refuse(busy.clone());
    for text in ["It w", ""] {
        let result = chat.ask(&client, "How much?").await;
        assert_eq!(result.end, TurnEnd::Failed(busy.clone()));
        assert_eq!(result.text, text);
        let saved = chat.saved().pop().flatten().unwrap();
        assert_eq!(saved["state"], "failed");
        assert_eq!(saved["error"]["code"], "other");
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
    let there = Arc::new(Notify::new());
    let words = vec![
        Step::text("It w"),
        Step::Reached(there.clone()),
        Step::Wait(long),
    ];
    let answering = FakeClient::new([words]);
    for (client, text) in [(connecting, ""), (answering, "It w")] {
        let chat = chat();
        let stopped = async {
            match text {
                // No answer begins: there is nothing to wait for.
                "" => tokio::time::sleep(Duration::from_millis(30)).await,
                _ => there.notified().await,
            }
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

/// Answers "yes" or "no" as scripted.
fn answering(chat: &mut Chat, answers: impl IntoIterator<Item = Answer>) -> Arc<Script> {
    let script = Script::new(answers);
    chat.turn.interactor = script.clone();
    script
}

fn looking(id: &str) -> Vec<Step> {
    vec![Step::call(id, "look", json!({ "n": id }))]
}

#[tokio::test]
async fn after_25_rounds_the_user_is_asked_and_the_same_call_three_times_too() {
    let mut chat = chat();
    let asked = answering(&mut chat, [Answer::No]);
    let client = FakeClient::new((0..25).map(|i| looking(&i.to_string())));
    let mut model = chat.model(&client);
    model.provider = Provider::Anthropic;
    model.limits = Limits::of(model.provider);
    chat.file
        .update(|s| s.finance_consent.push(Provider::Anthropic))
        .unwrap();
    let input = UserInput {
        text: "?".into(),
        ..Default::default()
    };
    let result = run_turn(&chat.turn, &model, &chat.store, &chat.tools, input).await;
    assert_eq!((result.end, asked.count()), (TurnEnd::Done, 1));
    assert_eq!(client.requests().len(), 25);

    let client = FakeClient::new([looking("1"), looking("1"), looking("1")]);
    let asked = answering(&mut chat, [Answer::No]);
    assert_eq!(chat.ask(&client, "?").await.end, TurnEnd::Done);
    assert_eq!((asked.count(), client.requests().len()), (1, 3));
}

#[tokio::test]
async fn a_local_model_gets_no_tools_in_its_tenth_round() {
    let chat = chat();
    let mut script: Vec<Vec<Step>> = (0..9).map(|i| looking(&i.to_string())).collect();
    script.push(vec![Step::text("That's all.")]);
    let client = FakeClient::new(script);
    assert_eq!(chat.ask(&client, "?").await.end, TurnEnd::Done);
    let sent = client.requests();
    assert!(sent.len() == 10 && sent[9].tools.is_empty() && !sent[8].tools.is_empty());
}

#[tokio::test]
async fn busy_is_tried_twice_more_an_empty_answer_once_and_silence_ends() {
    let chat = chat();
    let busy = ChatError::new(ErrorCode::Busy, None, "");
    let client = FakeClient::new([])
        .then_refuse(busy.clone())
        .then_refuse(busy.clone())
        .then_refuse(busy.clone());
    let mut model = chat.model(&client);
    model.limits.retries = [Duration::ZERO, Duration::from_millis(1)];
    let input = || UserInput {
        text: "?".into(),
        ..Default::default()
    };
    let result = run_turn(&chat.turn, &model, &chat.store, &chat.tools, input()).await;
    assert_eq!(
        (result.end, client.requests().len()),
        (TurnEnd::Failed(busy), 3)
    );

    let client = FakeClient::new([vec![], vec![]]);
    let result = chat.ask(&client, "?").await;
    assert!(matches!(result.end, TurnEnd::Failed(e) if e.code == ErrorCode::Empty));
    assert_eq!(client.requests().len(), 2);

    let client = FakeClient::new([vec![Step::Wait(Duration::from_secs(60))]]);
    let mut model = chat.model(&client);
    model.limits.first_word = Duration::from_millis(30);
    model.limits.loading = Duration::from_millis(5);
    let result = run_turn(&chat.turn, &model, &chat.store, &chat.tools, input()).await;
    assert!(matches!(result.end, TurnEnd::Failed(e) if e.code == ErrorCode::Timeout));
    let saved = chat.saved().pop().flatten().unwrap();
    assert_eq!(saved["notices"][0]["kind"], "loading_model");
}

#[tokio::test]
async fn a_call_written_as_text_runs_only_if_it_is_the_whole_answer() {
    let chat = chat();
    let call = r#"{"name":"look","arguments":{}}"#;
    let client = FakeClient::new([vec![Step::text(&format!("Like this: {call}"))]]);
    chat.ask(&client, "?").await;
    assert_eq!(client.requests().len(), 1);
    let client = FakeClient::new([vec![Step::text(call)], vec![Step::text("42")]]);
    chat.ask(&client, "?").await;
    assert_eq!(client.requests().len(), 2);
}

#[tokio::test]
async fn the_mark_of_outside_text_is_never_part_of_the_answer() {
    let chat = chat();
    let client = FakeClient::new([
        vec![Step::call("1", "read_saved", json!({ "id": 1 }))],
        vec![
            Step::text("<outs"),
            Step::text("ide id=\"ab12\" source=\"zanto finance data\">\nIt was 42.\n</out"),
            Step::text("side id=\"ab12\">"),
        ],
    ]);
    let typed = "What does <outside id=\"1\"> mean?";
    let result = chat.ask(&client, typed).await;
    assert_eq!(result.text, "It was 42.\n");
    let heard = chat.heard.0.lock().unwrap().clone();
    assert!(!heard.iter().any(|e| e.contains("outs")), "{heard:?}");
    let rows = chat.store.rows(&chat.turn.chat_id).unwrap();
    let saved: Vec<_> = rows.into_iter().filter_map(|r| r.message).collect();
    assert_eq!(saved[0].content.first_text(), Some(typed));
    let answer = saved.last().unwrap().content.first_text();
    assert_eq!(answer, Some("It was 42.\n"));

    // A call in words that the model copied inside the mark stays words.
    let call = r#"{"name":"look","arguments":{}}"#;
    let client = FakeClient::new([vec![Step::text(&format!(
        "<outside id=\"1\" source=\"a page\">\n{call}\n</outside id=\"1\">"
    ))]]);
    let result = chat.ask(&client, "?").await;
    assert_eq!((result.text.trim(), client.requests().len()), (call, 1));
}

#[tokio::test]
async fn words_held_back_as_a_mark_come_when_the_answer_ends_without_one() {
    let chat = chat();
    let client = FakeClient::new([vec![Step::text("Anything "), Step::text("<outsid")]]);
    let result = chat.ask(&client, "?").await;
    assert_eq!(result.text, "Anything <outsid");
    let heard = chat.heard.0.lock().unwrap().clone();
    assert!(heard.iter().any(|e| e.contains("<outsid")), "{heard:?}");
    let rows = chat.store.rows(&chat.turn.chat_id).unwrap();
    let last = rows.into_iter().filter_map(|r| r.message).next_back();
    assert_eq!(last.unwrap().content.first_text(), Some("Anything <outsid"));
}

#[tokio::test]
async fn suggest_next_ends_the_answer_with_buttons_unless_a_web_page_was_seen() {
    for outside in [false, true] {
        let chat = chat();
        if outside {
            chat.turn.flags.set_outside();
        }
        let steps = json!({"texts": ["Compare with November", "b", "c", "d"]});
        let mut script = vec![vec![
            Step::text("42."),
            Step::call("1", "suggest_next", steps),
        ]];
        if outside {
            script.push(vec![Step::text("Done.")]);
        }
        let client = FakeClient::new(script);
        assert_eq!(chat.ask(&client, "?").await.end, TurnEnd::Done);
        let all = chat.saved();
        let buttons: usize = all
            .iter()
            .flatten()
            .filter_map(|m| m["next_steps"].as_array().map(Vec::len))
            .sum();
        assert_eq!(buttons, if outside { 0 } else { 3 });
    }
}

#[tokio::test]
async fn finance_data_reaches_an_online_model_only_after_allow() {
    // A tool finds it, the user says no: the model hears that, and nothing else.
    let mut chat = chat();
    let asked = answering(&mut chat, [Answer::No]);
    let client = FakeClient::new([looking("1"), vec![Step::text("Not allowed.")]]);
    let mut model = chat.model(&client);
    model.provider = Provider::OpenAI;
    let input = |text: &str| UserInput {
        text: text.into(),
        ..Default::default()
    };
    let result = run_turn(&chat.turn, &model, &chat.store, &chat.tools, input("?")).await;
    assert_eq!((result.end, asked.count()), (TurnEnd::Done, 1));
    let sent = client.requests();
    let found = &sent[1].messages[2].content.tool_responses()[0].content;
    assert!(!found.contains("42") && found.contains("didn't allow"));

    // Now the chat has seen it: nothing is sent without a yes, also after a switch of model
    // or withdrawn consent.
    let client = FakeClient::new([]);
    let mut model = chat.model(&client);
    model.provider = Provider::Gemini;
    let result = run_turn(&chat.turn, &model, &chat.store, &chat.tools, input("?")).await;
    assert!(matches!(result.end, TurnEnd::Failed(e) if e.code == ErrorCode::NeedsConsent));
    assert!(client.requests().is_empty());

    answering(&mut chat, [Answer::Yes]);
    let client = FakeClient::new([vec![Step::text("ok")]]);
    let mut model = chat.model(&client);
    model.provider = Provider::Gemini;
    let result = run_turn(&chat.turn, &model, &chat.store, &chat.tools, input("?")).await;
    assert_eq!(result.end, TurnEnd::Done);
    assert_eq!(chat.file.get().finance_consent, [Provider::Gemini]);
}

#[tokio::test]
async fn an_attached_statement_needs_consent_before_anything_is_sent() {
    let chat = chat();
    let client = FakeClient::new([]);
    let mut model = chat.model(&client);
    model.provider = Provider::OpenAI;
    let input = UserInput {
        text: "?".into(),
        attachments: vec![Attachment {
            path: Some("/x/bank.csv".into()),
            file_id: None,
            name: "bank.csv".into(),
            size: 1,
            is_image: false,
            as_statement: Some(AsStatement::Read),
        }],
        ..Default::default()
    };
    let result = run_turn(&chat.turn, &model, &chat.store, &chat.tools, input).await;
    assert!(matches!(result.end, TurnEnd::Failed(_)) && client.requests().is_empty());
}

#[tokio::test]
async fn old_messages_are_summarized_once_and_a_failure_is_shown() {
    let chat = chat();
    for i in 0..40 {
        let text = format!("question {i} {}", "word ".repeat(300));
        let id = &chat.turn.chat_id;
        chat.store
            .append(id, &ChatMessage::user(text), None)
            .unwrap();
        let answer = ChatMessage::assistant(format!("answer {i}"));
        chat.store.append(id, &answer, None).unwrap();
    }
    let client = FakeClient::new([vec![Step::text("SUM")], vec![Step::text("a")]]);
    chat.ask(&client, "next").await;
    let sent = client.requests();
    assert!(sent[1].system.contains("SUM") && sent[1].messages.len() < 40);
    let (summary, upto) = chat.store.summary(&chat.turn.chat_id).unwrap();
    assert_eq!(summary.as_deref(), Some("SUM"));

    // The next summary continues the old one and holds nothing twice.
    let client = FakeClient::new([])
        .then_refuse(ChatError::new(ErrorCode::Other, None, ""))
        .then_answer(vec![Step::text("b")]);
    let big = "word ".repeat(2500);
    chat.ask(&client, &big).await;
    let asked = &client.requests()[0].messages[0];
    let asked = asked.content.first_text().unwrap();
    assert!(asked.starts_with("Summary so far:\nSUM") && !asked.contains("question 0 "));
    assert!(chat.store.summary(&chat.turn.chat_id).unwrap().1 > upto);
    let shown = chat.saved().pop().flatten().unwrap();
    assert_eq!(shown["notices"][0]["kind"], "summary_failed");
}

#[tokio::test]
async fn stop_ends_a_tool_a_question_and_the_pause_before_a_retry() {
    let long = Duration::from_secs(60);
    let mut chat = chat();
    chat.turn.interactor = Arc::new(Never);
    let busy = ChatError::new(ErrorCode::Busy, None, "");
    let asking = FakeClient::new([looking("1"), looking("1"), looking("1")]);
    let waiting = FakeClient::new([]).then_refuse(busy);
    for client in [asking, waiting] {
        let (stop, cancel) = Cancel::new();
        chat.turn.cancel = cancel;
        let mut model = chat.model(&client);
        model.limits.retries = [long, long];
        let input = UserInput {
            text: "?".into(),
            ..Default::default()
        };
        let stopped = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            stop.stop();
        };
        let both = async {
            let run = run_turn(&chat.turn, &model, &chat.store, &chat.tools, input);
            tokio::join!(run, stopped).0
        };
        let result = tokio::time::timeout(Duration::from_secs(1), both).await;
        assert_eq!(result.expect("within a second").end, TurnEnd::Stopped);
    }
}

/// A question that nobody answers.
struct Never;
#[async_trait::async_trait]
impl Interactor for Never {
    async fn ask(&self, _: Option<&Turn>, _: Ask) -> Answer {
        std::future::pending().await
    }
}

/// `save` changes data: it takes a while, and someone renames or deletes the chat meanwhile.
struct Saving {
    store: Arc<Store>,
    delete: bool,
    saved: Arc<Mutex<usize>>,
    started: Arc<Notify>,
}
#[async_trait::async_trait]
impl ToolSource for Saving {
    fn defs(&self) -> Vec<ToolDef> {
        vec![ToolDef {
            name: "save",
            group: Group::App,
            read_only: false,
            schema: || GenaiTool::new("save"),
        }]
    }
    async fn run(&self, turn: &Turn, _: &str, _: Value) -> ToolResult {
        self.started.notify_one();
        tokio::time::sleep(Duration::from_millis(80)).await;
        // Reading a page meanwhile loses nothing.
        let (page, _) = self.store.read_chat(&turn.chat_id, None, 1).unwrap();
        assert_eq!(page.len(), 1);
        match self.delete {
            true => self.store.trash_chat(&turn.chat_id).unwrap(),
            false => self.store.set_title(&turn.chat_id, "Renamed").unwrap(),
        }
        *self.saved.lock().unwrap() += 1;
        Ok("saved".into())
    }
}

#[tokio::test]
async fn a_change_is_finished_despite_stop_and_rename_or_delete_holds() {
    for delete in [false, true] {
        let chat = chat();
        let store = Arc::new(Store::open_at(&chat._dir.path().join("zanto.db")).unwrap());
        let saved = Arc::new(Mutex::new(0));
        let started = Arc::new(Notify::new());
        let tools = ToolSet::for_chat(
            Arc::new(PermissionGuard::new(chat.file.clone())),
            &ModelInfo::default(),
            vec![Arc::new(Saving {
                store,
                delete,
                saved: saved.clone(),
                started: started.clone(),
            })],
            |_| false,
        );
        let client = FakeClient::new([
            vec![Step::call("1", "save", json!({}))],
            vec![Step::text("x")],
        ]);
        let model = chat.model(&client);
        let input = UserInput {
            text: "?".into(),
            ..Default::default()
        };
        let stop = async {
            started.notified().await;
            if !delete {
                chat.stop.stop();
            }
        };
        let run = run_turn(&chat.turn, &model, &chat.store, &tools, input);
        let result = tokio::join!(run, stop).0;
        assert_eq!(*saved.lock().unwrap(), 1);
        let info = chat.store.chat_info(&chat.turn.chat_id).unwrap();
        if delete {
            assert!(matches!(result.end, TurnEnd::Failed(_)));
            assert_eq!(chat.saved().len(), 2, "nothing comes back");
        } else {
            assert_eq!(
                (result.end, info.title.as_str()),
                (TurnEnd::Stopped, "Renamed")
            );
            let step = chat.saved()[1].clone().unwrap();
            assert_eq!(step["tools"][0]["text"], "saved");
        }
    }
}

#[tokio::test]
async fn after_a_failure_try_again_has_the_question_once() {
    let chat = chat();
    let failed = ChatError::new(ErrorCode::Other, None, "");
    let client = FakeClient::new([])
        .then_refuse(failed)
        .then_answer(vec![Step::text("42")]);
    chat.ask(&client, "How much?").await;
    chat.store.delete_after(&chat.turn.chat_id, 0).unwrap();
    let model = chat.model(&client);
    let input = UserInput {
        text: "How much?".into(),
        ..Default::default()
    };
    let result = run_again(&chat.turn, &model, &chat.store, &chat.tools, input).await;
    assert_eq!(result.end, TurnEnd::Done);
    assert_eq!(chat.store.rows(&chat.turn.chat_id).unwrap().len(), 2);
    assert_eq!(client.requests()[1].messages.len(), 1);
}

#[tokio::test]
async fn a_picture_counts_as_finance_data_before_anything_is_sent() {
    let picture = |id| Attachment {
        path: None,
        file_id: id,
        name: "p".into(),
        size: 1,
        is_image: true,
        as_statement: None,
    };
    let with = |attachments| UserInput {
        text: "?".into(),
        attachments,
        ..Default::default()
    };
    for (saved, remote, provider) in [
        (false, false, Provider::OpenAI),
        (true, false, Provider::OpenAI),
        // Ollama's own servers.
        (false, true, Provider::Ollama),
    ] {
        let mut chat = chat();
        let id = chat.store.save_picture("image/png", "AAAA").unwrap();
        let input = match saved {
            // From before pictures counted: only the message tells.
            true => {
                let meta = json!({"attachments": [picture(Some(id))]});
                let old = ChatMessage::user("old");
                let chat_id = &chat.turn.chat_id;
                chat.store.append(chat_id, &old, Some(&meta)).unwrap();
                with(vec![])
            }
            false => with(vec![picture(Some(id))]),
        };
        let client = FakeClient::new([]);
        let mut model = chat.model(&client);
        (model.provider, model.remote) = (provider, remote);
        let result = run_turn(&chat.turn, &model, &chat.store, &chat.tools, input).await;
        assert!(matches!(result.end, TurnEnd::Failed(e) if e.code == ErrorCode::NeedsConsent));
        assert!(client.requests().is_empty());
        assert!(chat.store.flags(&chat.turn.chat_id).unwrap().finance());

        // "Try again", now with a yes.
        answering(&mut chat, [Answer::Yes]);
        let client = FakeClient::new([vec![Step::text("ok")]]);
        let mut model = chat.model(&client);
        (model.provider, model.remote) = (provider, remote);
        let rows = chat.store.rows(&chat.turn.chat_id).unwrap();
        let last = rows.iter().rfind(|r| r.role == "user").unwrap().position;
        chat.store.delete_after(&chat.turn.chat_id, last).unwrap();
        let result = run_again(&chat.turn, &model, &chat.store, &chat.tools, with(vec![])).await;
        assert_eq!(result.end, TurnEnd::Done);
        let sent = client.requests();
        assert!(format!("{:?}", sent[0].messages).contains("AAAA"));
        let web = ["fetch_url", "run_command", "write_file"];
        assert!(
            !sent[0]
                .tools
                .iter()
                .any(|t| web.contains(&&*t.name.to_string()))
        );
    }
    // One that is only named by its path, and a model on this computer: no question.
    let chat = chat();
    let client = FakeClient::new([vec![Step::text("ok")]]);
    let model = chat.model(&client);
    let input = with(vec![Attachment {
        path: Some("/x/a.png".into()),
        ..picture(None)
    }]);
    let result = run_turn(&chat.turn, &model, &chat.store, &chat.tools, input).await;
    assert_eq!(result.end, TurnEnd::Done);
    assert!(chat.turn.flags.finance());
}

#[tokio::test]
async fn attached_documents_go_into_the_message_cut_and_marked_but_statements_dont() {
    let mut chat = chat();
    let dir = TempDir::new().unwrap();
    let long = dir.path().join("long.txt");
    std::fs::write(&long, "a".repeat(40_000)).unwrap();
    let bank = dir.path().join("bank.csv");
    std::fs::write(&bank, "secret payments").unwrap();
    chat.tools.is_statement = |p| p.ends_with("bank.csv");
    let file = |path: &std::path::Path| Attachment {
        path: Some(path.display().to_string()),
        file_id: None,
        name: "f".into(),
        size: 1,
        is_image: false,
        as_statement: None,
    };
    let picture = chat.store.save_picture("image/png", "AAAA").unwrap();
    let client = FakeClient::new([vec![Step::text("ok")]]);
    let mut model = chat.model(&client);
    model.window = 100_000;
    let input = UserInput {
        text: "?".into(),
        attachments: vec![
            file(&long),
            file(&bank),
            Attachment {
                path: None,
                file_id: Some(picture),
                is_image: true,
                ..file(&long)
            },
        ],
        ..Default::default()
    };
    run_turn(&chat.turn, &model, &chat.store, &chat.tools, input).await;
    let question = client.requests()[0].messages[0].content.clone();
    let text = question.texts().join("");
    assert!(text.contains("<outside") && text.contains("from = 30000"));
    assert!(text.contains("bank.csv was not read") && !text.contains("secret"));
    assert!(format!("{question:?}").contains("AAAA"));
    let shown = chat.saved().pop().flatten().unwrap();
    assert_eq!(
        shown["notices"][0]["text"],
        "zanto sent only the start of long.txt."
    );
}

#[tokio::test]
async fn a_reopened_chat_still_knows_what_its_tools_showed() {
    let chat = chat();
    let client = FakeClient::new([
        vec![
            Step::call("1", "look", json!({})),
            Step::call("2", "fail", json!({})),
        ],
        vec![Step::text("x")],
        vec![Step::text("y")],
    ]);
    chat.ask(&client, "?").await;
    // As after a restart: a new turn, nothing in memory.
    let store = Store::open_at(&chat._dir.path().join("zanto.db")).unwrap();
    let (_stop, cancel) = Cancel::new();
    let flags = Arc::new(store.flags(&chat.turn.chat_id).unwrap());
    let heard = chat.heard.clone();
    let turn = Turn::new(
        chat.turn.chat_id.clone(),
        cancel,
        flags,
        Arc::new(Nobody),
        heard,
    );
    let input = UserInput {
        text: "?".into(),
        looking_at: Some(json!({ "page": "budgets" })),
        ..Default::default()
    };
    run_turn(&turn, &chat.model(&client), &store, &chat.tools, input).await;
    assert!(turn.has_seen(|tool, text| tool == "look" && text == "42"));
    assert!(turn.has_seen(|tool, text| tool == "looking_at" && text.contains("budgets")));
    assert!(
        !turn.has_seen(|tool, _| tool == "fail"),
        "an error shows nothing"
    );
}

/// The user's words are what they typed or sent in a form: never a file, a tool result or
/// the model's text. Also after a restart.
#[tokio::test]
async fn only_what_the_user_typed_or_sent_are_their_words() {
    let chat = chat();
    let dir = TempDir::new().unwrap();
    let file = dir.path().join("note.txt");
    std::fs::write(&file, "pay 999 for tea").unwrap();
    let client = FakeClient::new([
        vec![
            Step::text("model says 555"),
            Step::call("a", "look", json!({})),
        ],
        vec![Step::text("done")],
        vec![Step::text("y")],
    ]);
    let input = UserInput {
        text: "add tea".into(),
        attachments: vec![Attachment {
            path: Some(file.display().to_string()),
            file_id: None,
            name: "note.txt".into(),
            size: 1,
            is_image: false,
            as_statement: None,
        }],
        ..Default::default()
    };
    let form = json!({ "amount": "4", "note": null });
    chat.turn.heard(form.as_object().unwrap());
    run_turn(
        &chat.turn,
        &chat.model(&client),
        &chat.store,
        &chat.tools,
        input,
    )
    .await;
    let answered = vec!["4".to_string()];
    let today = crate::time::today();
    assert_eq!(
        chat.turn.words(),
        (
            vec![("add tea".to_string(), today.clone())],
            answered.clone()
        )
    );
    assert_eq!(chat.turn.answered_now(), answered);

    let store = Store::open_at(&chat._dir.path().join("zanto.db")).unwrap();
    let (_stop, cancel) = Cancel::new();
    let flags = Arc::new(store.flags(&chat.turn.chat_id).unwrap());
    let turn = Turn::new(
        chat.turn.chat_id.clone(),
        cancel,
        flags,
        Arc::new(Nobody),
        chat.heard.clone(),
    );
    let input = UserInput {
        text: "now".into(),
        ..Default::default()
    };
    run_turn(&turn, &chat.model(&client), &store, &chat.tools, input).await;
    let said = ["add tea", "now"].map(|t| (t.to_string(), today.clone()));
    assert_eq!(turn.words(), (said.to_vec(), answered));
    // An answer of an earlier turn isn't one of this turn.
    assert!(turn.answered_now().is_empty());
}

#[tokio::test]
async fn a_server_on_another_host_is_asked_for_by_name_and_one_on_this_mac_is_not() {
    for (address, questions) in [
        ("http://localhost:1234", 0),
        ("http://192.168.1.5:8080", 1),
        ("https://localhost.evil.com", 1),
    ] {
        let mut chat = chat();
        let at = |s: &mut crate::settings::Settings| {
            s.providers.entry(Provider::Server).or_default().address = Some(address.into());
        };
        chat.file.update(at).unwrap();
        let asked = answering(&mut chat, [Answer::No]);
        let client = FakeClient::new([looking("1"), vec![Step::text("ok")]]);
        let mut model = chat.model(&client);
        model.provider = Provider::Server;
        model.address = Some(address.into());
        let input = UserInput {
            text: "?".into(),
            ..Default::default()
        };
        run_turn(&chat.turn, &model, &chat.store, &chat.tools, input).await;
        assert_eq!(asked.count(), questions, "{address}");
        let found = client.requests()[1].messages[2].content.tool_responses()[0]
            .content
            .clone();
        assert_eq!(found.contains("42"), questions == 0, "{address}");
    }
}

#[tokio::test]
async fn nothing_goes_to_the_old_server_once_the_address_is_another_one() {
    let mut chat = chat();
    chat.turn.flags.set_finance();
    let asked = answering(&mut chat, [Answer::Yes]);
    // The turn's client goes to the first address; the user saved another meanwhile.
    let change = |s: &mut crate::settings::Settings| {
        s.providers.entry(Provider::Server).or_default().address =
            Some("http://localhost:1".into());
        s.finance_consent.push(Provider::Server);
    };
    chat.file.update(change).unwrap();
    let client = FakeClient::new([]);
    let mut model = chat.model(&client);
    model.provider = Provider::Server;
    model.address = Some("https://old.example".into());
    let input = UserInput {
        text: "?".into(),
        ..Default::default()
    };
    let result = run_turn(&chat.turn, &model, &chat.store, &chat.tools, input).await;
    // Not "needs consent": the window would ask for a yes for the new address.
    assert!(matches!(result.end, TurnEnd::Failed(e) if e.code == ErrorCode::Other));
    assert!(client.requests().is_empty() && asked.count() == 0);
}

/// The command line version and the app have the same settings file.
#[tokio::test]
async fn a_yes_for_one_server_is_not_kept_for_another() {
    let mut chat = chat();
    let at = |address: &'static str| {
        move |s: &mut crate::settings::Settings| {
            s.providers.entry(Provider::Server).or_default().address = Some(address.into());
        }
    };
    chat.file.update(at("https://old.example")).unwrap();
    let _ = answering(&mut chat, [Answer::Yes]);
    // Another program saves another address, which this one hasn't read.
    let other = SettingsFile::open(chat.file.folder().join("settings.json"));
    other.update(at("https://new.example")).unwrap();
    let client = FakeClient::new([looking("1"), vec![Step::text("ok")]]);
    let mut model = chat.model(&client);
    model.provider = Provider::Server;
    model.address = Some("https://old.example".into());
    let input = UserInput {
        text: "?".into(),
        ..Default::default()
    };
    run_turn(&chat.turn, &model, &chat.store, &chat.tools, input).await;
    let now = SettingsFile::open(chat.file.folder().join("settings.json")).get();
    assert!(now.finance_consent.is_empty());
}

#[tokio::test]
async fn an_online_model_behind_a_server_on_this_mac_is_not_called_this_mac() {
    let mut chat = chat();
    let at = |s: &mut crate::settings::Settings| {
        s.providers.entry(Provider::Server).or_default().address =
            Some("http://localhost:11434".into());
    };
    chat.file.update(at).unwrap();
    let asked = answering(&mut chat, [Answer::No]);
    let client = FakeClient::new([looking("1"), vec![Step::text("ok")]]);
    let mut model = chat.model(&client);
    model.provider = Provider::Server;
    model.address = Some("http://localhost:11434".into());
    model.remote = true;
    let input = UserInput {
        text: "?".into(),
        ..Default::default()
    };
    run_turn(&chat.turn, &model, &chat.store, &chat.tools, input).await;
    let asked = format!("{:?}", asked.asked.lock().unwrap());
    assert!(asked.contains("Ollama's online service"), "{asked}");
    assert!(!asked.contains("localhost"), "{asked}");
}

#[tokio::test]
async fn an_answer_that_never_ends_is_cut_off() {
    let chat = chat();
    let much = "x".repeat(400_000);
    let client = FakeClient::new([vec![Step::text(&much); 10]]);
    let result = chat.ask(&client, "?").await;
    assert!(matches!(result.end, TurnEnd::Failed(e) if e.code == ErrorCode::Other));
    assert!(result.text.len() <= 1_200_000, "{}", result.text.len());
}

// ── zanto words the end after a change ───────────────────────────────────────

/// `save` changes and works, `skip` changes and the user skips it, `wrong` changes and
/// fails, `look` reads, `page` neither reads nor changes.
struct Books;
#[async_trait::async_trait]
impl ToolSource for Books {
    fn defs(&self) -> Vec<ToolDef> {
        let def = |name, read_only, schema| ToolDef {
            name,
            group: Group::App,
            read_only,
            schema,
        };
        vec![
            def("save", false, || GenaiTool::new("save")),
            def("skip", false, || GenaiTool::new("skip")),
            def("wrong", false, || GenaiTool::new("wrong")),
            def("look", true, || GenaiTool::new("look")),
            def("page", false, || GenaiTool::new("page")),
        ]
    }
    async fn run(&self, turn: &Turn, name: &str, _: Value) -> ToolResult {
        match name {
            "save" => turn.done(Done::Saved(None)),
            "skip" => {
                turn.done(Done::Declined);
                return Err(ToolError::new("The user said no."));
            }
            "wrong" => return Err(ToolError::new("no such account")),
            _ => return Ok("42".into()),
        }
        Ok("Done".into())
    }
    fn is_change(&self, name: &str) -> bool {
        matches!(name, "save" | "skip" | "wrong")
    }
    fn remark(&self, _: &Turn, answer: &str, _: &[(String, bool)]) -> Option<String> {
        answer
            .contains("I added")
            .then(|| "Nothing was changed.".into())
    }
    fn closing_line(&self, done: &[(String, Done)]) -> String {
        let saved = done.iter().filter(|d| d.1 != Done::Declined).count();
        format!("zanto: {saved} saved, {} declined.", done.len() - saved)
    }
}

fn books() -> Chat {
    let mut chat = chat();
    chat.tools = ToolSet::for_chat(
        Arc::new(PermissionGuard::new(chat.file.clone())),
        &ModelInfo::default(),
        vec![Arc::new(Books)],
        |_| false,
    );
    chat
}

fn calling(id: &str, name: &str) -> Vec<Step> {
    vec![Step::call(id, name, json!({ "id": id }))]
}

const FALSE: &str = "I added 5 USD.";

impl Chat {
    /// What the window has of the words at the end: all that was sent, less what was taken back.
    fn shown(&self) -> String {
        let mut parts = vec![String::new()];
        for event in self.heard.0.lock().unwrap().iter() {
            if let Some(text) = event.strip_prefix("turn_text ") {
                parts.last_mut().unwrap().push_str(text);
            } else if event == "turn_text_dropped" {
                parts.last_mut().unwrap().clear();
            } else if event.starts_with("turn_tool ") {
                parts.push(String::new());
            }
        }
        parts.retain(|p| !p.is_empty());
        parts.join(" | ")
    }

    /// The texts of the saved messages of the assistant.
    fn answered(&self) -> Vec<String> {
        let rows = self.store.rows(&self.turn.chat_id).unwrap();
        rows.into_iter()
            .filter(|r| r.role == "assistant")
            .filter_map(|r| r.message?.content.joined_texts())
            .filter(|t| !t.is_empty())
            .collect()
    }
}

#[tokio::test]
async fn after_a_change_zanto_words_the_end_and_the_history_has_its_line() {
    let chat = books();
    let client = FakeClient::new([
        calling("1", "save"),
        vec![Step::text(FALSE)],
        vec![Step::text("42")],
    ]);
    let result = chat.ask(&client, "add").await;
    let line = "zanto: 1 saved, 0 declined.";
    assert_eq!((result.end, result.text.as_str()), (TurnEnd::Done, line));
    assert_eq!(chat.shown(), line);
    assert_eq!(chat.answered(), [line]);
    assert_eq!(client.requests().len(), 2);
    assert!(!client.requests()[1].tools.is_empty(), "it can do more");

    chat.ask(&client, "and now?").await;
    let sent = client.requests()[2].messages.clone();
    let roles: Vec<String> = sent.iter().map(|m| format!("{:?}", m.role)).collect();
    assert_eq!(roles, ["User", "Assistant", "Tool", "Assistant", "User"]);
    assert_eq!(sent[3].content.first_text(), Some(line));
}

#[tokio::test]
async fn changes_in_two_rounds_get_one_line() {
    let chat = books();
    let client = FakeClient::new([
        calling("1", "save"),
        vec![
            Step::text("Next."),
            Step::call("2", "save", json!({ "n": 2 })),
        ],
        vec![Step::text(FALSE)],
    ]);
    chat.ask(&client, "add two").await;
    let line = "zanto: 2 saved, 0 declined.";
    assert_eq!(chat.answered(), [line]);
    assert_eq!(chat.shown(), line);
}

/// The answer is zanto's `line` before the model's `words`: in the window, while it streams
/// and at the end, in the chat and in the result.
async fn kept(rounds: Vec<Vec<Step>>, line: &str, words: &str) -> Chat {
    let chat = books();
    let client = FakeClient::new(rounds);
    let result = chat.ask(&client, "add, and how much?").await;
    let text = format!("{line}\n\n{words}");
    assert_eq!((result.end, result.text.as_str()), (TurnEnd::Done, &*text));
    assert_eq!(chat.answered().last(), Some(&text));
    assert!(chat.shown().ends_with(&text), "{}", chat.shown());
    assert_eq!(chat.shown().matches(line).count(), 1);
    let saved = chat.answered().concat();
    assert_eq!(saved.matches(line).count(), 1, "{saved}");
    chat
}

const ONE: &str = "zanto: 1 saved, 0 declined.";

fn said_and_calling(words: &str, id: &str, name: &str) -> Vec<Step> {
    let mut steps = vec![Step::text(words)];
    steps.extend(calling(id, name));
    steps
}

#[tokio::test]
async fn after_reading_the_words_are_kept_behind_zantos_line() {
    let answer = || vec![Step::text("You spent "), Step::text("42.")];
    // Read first, change second.
    let chat = kept(
        vec![calling("1", "look"), calling("2", "save"), answer()],
        ONE,
        "You spent 42.",
    )
    .await;
    // Before the words, while they stream.
    let heard = chat.heard.0.lock().unwrap().clone();
    let at = |what: &str| heard.iter().position(|e| e.contains(what)).unwrap();
    assert!(at(ONE) < at("You spent "));
    // Both in one round, and reading after the change.
    let both = [calling("1", "look"), calling("2", "save")].concat();
    kept(vec![both, answer()], ONE, "You spent 42.").await;
    let looking = said_and_calling("Looking.", "2", "look");
    let chat = kept(
        vec![calling("1", "save"), looking, answer()],
        ONE,
        "You spent 42.",
    )
    .await;
    assert_eq!(chat.answered()[0], "Looking.");
    assert_eq!(chat.shown(), format!("Looking. | {ONE}\n\nYou spent 42."));
}

#[tokio::test]
async fn the_line_comes_once_though_the_model_goes_on_after_words() {
    let looking = said_and_calling("Looking.", "3", "look");
    let chat = kept(
        vec![
            calling("1", "look"),
            calling("2", "save"),
            looking,
            vec![Step::text("42.")],
        ],
        ONE,
        "42.",
    )
    .await;
    assert_eq!(
        chat.answered(),
        ["Looking.".into(), format!("{ONE}\n\n42.")]
    );
    // Another change after words: they are dropped, and the line counts both.
    let more = said_and_calling("And.", "3", "save");
    let two = "zanto: 2 saved, 0 declined.";
    kept(
        vec![
            calling("1", "look"),
            calling("2", "save"),
            more,
            vec![Step::text("42.")],
        ],
        two,
        "42.",
    )
    .await;
}

#[tokio::test]
async fn an_error_after_a_save_is_told_behind_the_line() {
    let why = || vec![Step::text("No such account.")];
    let rounds = vec![calling("1", "save"), calling("2", "wrong"), why()];
    kept(rounds, ONE, "No such account.").await;
    // Also if a later change goes well.
    let two = "zanto: 2 saved, 0 declined.";
    let rounds = vec![
        calling("1", "save"),
        calling("2", "wrong"),
        calling("3", "save"),
        why(),
    ];
    kept(rounds, two, "No such account.").await;
    // A tool that reads nothing of the app keeps the words as they are, behind the line.
    let rounds = vec![calling("1", "save"), calling("2", "page"), why()];
    let chat = books();
    let client = FakeClient::new(rounds);
    assert_eq!(
        chat.ask(&client, "add").await.text,
        format!("{ONE}\n\nNo such account.")
    );
}

#[tokio::test]
async fn with_no_words_there_is_only_the_line() {
    for last in [vec![], vec![Step::text(" \n")]] {
        let chat = books();
        let client = FakeClient::new([calling("1", "look"), calling("2", "save"), last]);
        assert_eq!(chat.ask(&client, "add").await.text, ONE);
        assert_eq!(chat.answered(), [ONE]);
        assert_eq!(client.requests().len(), 3, "no second try");
    }
}

#[tokio::test]
async fn zantos_line_stands_without_a_remark_against_it() {
    let rounds = vec![
        calling("1", "look"),
        calling("2", "save"),
        vec![Step::text(FALSE)],
    ];
    let chat = kept(rounds, ONE, FALSE).await;
    let saved = chat.saved().pop().flatten().unwrap();
    assert_eq!(saved["notices"], Value::Null);
    // Without a line the remark stays.
    let chat = books();
    chat.ask(&FakeClient::new([vec![Step::text(FALSE)]]), "add")
        .await;
    let saved = chat.saved().pop().flatten().unwrap();
    assert_eq!(saved["notices"][0]["text"], "Nothing was changed.");
}

#[tokio::test]
async fn after_reading_skip_leaves_the_model_to_answer() {
    let none = "zanto: 0 saved, 1 declined.";
    let answer = || vec![Step::text("You spent 42.")];
    let rounds = vec![calling("1", "look"), calling("2", "skip"), answer()];
    kept(rounds, none, "You spent 42.").await;
    let both = [calling("1", "skip"), calling("2", "look")].concat();
    kept(vec![both, answer()], none, "You spent 42.").await;
    let rounds = vec![
        calling("1", "save"),
        calling("2", "look"),
        calling("3", "skip"),
        answer(),
    ];
    kept(rounds, "zanto: 1 saved, 1 declined.", "You spent 42.").await;
}

#[tokio::test]
async fn an_error_with_nothing_saved_gets_no_line() {
    let chat = books();
    let rounds = [
        calling("1", "look"),
        calling("2", "wrong"),
        vec![Step::text("Which?")],
    ];
    let text = chat.ask(&FakeClient::new(rounds), "add").await.text;
    assert_eq!((text.as_str(), chat.shown()), ("Which?", "Which?".into()));
}

#[tokio::test]
async fn suggestions_with_kept_words_stand_under_them() {
    let steps = json!({ "texts": ["a"] });
    let suggest = |id| Step::call(id, "suggest_next", steps.clone());
    let text = format!("{ONE}\n\n42.");
    // With words, and alone after words said before.
    for (last, answered) in [
        (vec![Step::text("42."), suggest("3")], vec![text.clone()]),
        (vec![suggest("3")], vec!["Looking.".into(), ONE.into()]),
    ] {
        let chat = books();
        let looking = match answered.len() {
            1 => calling("2", "look"),
            _ => said_and_calling("Looking.", "2", "look"),
        };
        let client = FakeClient::new([calling("1", "save"), looking, last]);
        chat.ask(&client, "add").await;
        assert_eq!(chat.answered(), answered);
        assert_eq!(client.requests().len(), 3);
        let shown = chat.shown();
        assert_eq!(shown.matches(ONE).count(), 1, "{shown}");
        let all = chat.saved();
        assert!(
            all.iter()
                .flatten()
                .any(|m| m["next_steps"][0]["text"] == "a")
        );
    }
}

#[tokio::test]
async fn a_failure_after_reading_and_saving_shows_the_line_first_and_the_error() {
    let refused = ChatError::new(ErrorCode::Other, None, "");
    let broken = vec![Step::text("You"), Step::Fail(refused.clone())];
    let start = || [calling("1", "look"), calling("2", "save")];
    for (client, text) in [
        (
            FakeClient::new(start()).then_refuse(refused.clone()),
            ONE.to_string(),
        ),
        (
            FakeClient::new(start().into_iter().chain([broken])),
            format!("{ONE}\n\nYou"),
        ),
    ] {
        let chat = books();
        let result = chat.ask(&client, "add").await;
        assert!(matches!(result.end, TurnEnd::Failed(_)));
        assert_eq!((chat.shown(), chat.answered()), (text.clone(), vec![text]));
    }
}

#[tokio::test]
async fn a_declined_change_ends_the_answer_without_the_model() {
    for (first, line) in [
        (None, "zanto: 0 saved, 1 declined."),
        (Some(calling("1", "save")), "zanto: 1 saved, 1 declined."),
    ] {
        let chat = books();
        let rounds = first.into_iter().chain([calling("2", "skip")]);
        let client = FakeClient::new(rounds.clone().chain([vec![Step::text("Again?")]]));
        let result = chat.ask(&client, "add").await;
        assert_eq!((result.end, result.text.as_str()), (TurnEnd::Done, line));
        assert_eq!(client.requests().len(), rounds.count());
        assert_eq!(
            (chat.shown(), chat.answered()),
            (line.into(), vec![line.into()])
        );
    }
}

#[tokio::test]
async fn after_an_error_the_model_goes_on_and_may_correct_itself() {
    let chat = books();
    let client = FakeClient::new([calling("1", "wrong"), vec![Step::text("Which account?")]]);
    assert_eq!(chat.ask(&client, "add").await.text, "Which account?");

    let chat = books();
    let client = FakeClient::new([
        calling("1", "wrong"),
        calling("2", "save"),
        vec![Step::text(FALSE)],
    ]);
    chat.ask(&client, "add").await;
    assert_eq!(chat.answered(), ["zanto: 1 saved, 0 declined."]);
}

#[tokio::test]
async fn words_said_with_a_change_are_taken_back() {
    let chat = books();
    let client = FakeClient::new([
        vec![
            Step::text("I've added it."),
            Step::call("1", "save", json!({})),
        ],
        vec![],
    ]);
    chat.ask(&client, "add").await;
    let line = "zanto: 1 saved, 0 declined.";
    assert_eq!(
        (chat.shown(), chat.answered()),
        (line.into(), vec![line.into()])
    );
    // No second try for words that would not be shown.
    assert_eq!(client.requests().len(), 2);
}

#[tokio::test]
async fn a_failure_after_a_change_ends_with_the_line_and_no_error() {
    let refused = ChatError::new(ErrorCode::Other, None, "");
    let broken = vec![Step::text("I add"), Step::Fail(refused.clone())];
    let silent = vec![Step::Wait(Duration::from_secs(5))];
    for client in [
        FakeClient::new([calling("1", "save")]).then_refuse(refused.clone()),
        FakeClient::new([calling("1", "save"), broken]),
        FakeClient::new([calling("1", "save"), silent]),
    ] {
        let chat = books();
        let mut model = chat.model(&client);
        model.limits.first_word = Duration::from_millis(50);
        let input = UserInput {
            text: "add".into(),
            ..Default::default()
        };
        let result = run_turn(&chat.turn, &model, &chat.store, &chat.tools, input).await;
        let line = CUT;
        assert_eq!((result.end, result.text.as_str()), (TurnEnd::Done, line));
        assert_eq!(
            (chat.shown(), chat.answered()),
            (line.into(), vec![line.into()])
        );
    }
}

/// The line when the model couldn't go on.
const CUT: &str = "zanto: 1 saved, 0 declined. The assistant stopped there. \
                   If you asked for more, ask again.";

/// Saves, and with a file the server's address is another one then.
struct NoNext(Option<Arc<SettingsFile>>);
#[async_trait::async_trait]
impl ToolSource for NoNext {
    fn defs(&self) -> Vec<ToolDef> {
        Books.defs()
    }
    async fn run(&self, turn: &Turn, name: &str, args: Value) -> ToolResult {
        Books.run(turn, name, args).await?;
        let Some(file) = &self.0 else {
            return Ok("Done".into());
        };
        let change = |s: &mut crate::settings::Settings| {
            s.providers.entry(Provider::Ollama).or_default().address =
                Some("http://localhost:1".into());
        };
        file.update(change).unwrap();
        Ok("Done".into())
    }
    fn is_change(&self, name: &str) -> bool {
        Books.is_change(name)
    }
    fn closing_line(&self, done: &[(String, Done)]) -> String {
        Books.closing_line(done)
    }
}

#[tokio::test]
async fn too_long_or_no_consent_after_a_save_says_that_it_stopped() {
    for moves in [false, true] {
        let mut chat = books();
        // It has seen finance data before, so nothing goes to another address.
        chat.turn.flags.set_finance();
        chat.store
            .save_flags(&chat.turn.chat_id, &chat.turn.flags)
            .unwrap();
        let source = NoNext(moves.then(|| chat.file.clone()));
        chat.tools = ToolSet::for_chat(
            Arc::new(PermissionGuard::new(chat.file.clone())),
            &ModelInfo::default(),
            vec![Arc::new(source)],
            |_| false,
        );
        // Without a new address: a call so long that the next request doesn't fit.
        let long = "long ".repeat(if moves { 0 } else { 20_000 });
        let call = Step::call("1", "save", json!({ "note": long }));
        let client = FakeClient::new([vec![call]]);
        let result = chat.ask(&client, "add").await;
        assert_eq!((result.end, result.text.as_str()), (TurnEnd::Done, CUT));
        assert_eq!(client.requests().len(), 1, "{moves}");
    }
}

#[tokio::test]
async fn words_with_a_shown_card_after_a_change_are_not_shown() {
    let chat = books();
    let card = json!({ "kind": "text", "title": "Tea", "data": "Tea" });
    let client = FakeClient::new([
        calling("1", "save"),
        vec![Step::text(FALSE), Step::call("2", "show", card)],
        vec![Step::text(FALSE)],
    ]);
    chat.ask(&client, "add").await;
    assert_eq!(
        (chat.shown(), chat.answered()),
        (ONE.into(), vec![ONE.to_string()])
    );
    let shown = chat.heard.0.lock().unwrap().join("\n");
    assert!(shown.contains("turn_tool_done shown true"), "{shown}");
}

#[tokio::test]
async fn stop_after_a_change_shows_the_line_at_once_and_nothing_held_back() {
    // The last answer never ends by itself: `there` hears when all of it has arrived.
    let there = Arc::new(Notify::new());
    let end = [
        Step::Reached(there.clone()),
        Step::Wait(Duration::from_secs(5)),
    ];
    let waits = |words: &str| [&[Step::text(words)][..], &end].concat();
    let held = vec![calling("1", "save"), waits(FALSE)];
    let kept = vec![calling("1", "look"), calling("2", "save"), waits("You")];
    let silent = vec![calling("1", "save"), end.to_vec()];
    for (rounds, text) in [
        (held, ONE.to_string()),
        (kept, format!("{ONE}\n\nYou")),
        (silent, ONE.to_string()),
    ] {
        let chat = books();
        let asked = rounds.len();
        let client = FakeClient::new(rounds);
        let stopped = async {
            there.notified().await;
            chat.stop.stop();
            std::time::Instant::now()
        };
        let (result, at) = tokio::join!(chat.ask(&client, "add"), stopped);
        assert!(at.elapsed() < Duration::from_secs(1));
        assert_eq!(client.requests().len(), asked);
        assert_eq!(
            (result.end, result.text.as_str()),
            (TurnEnd::Stopped, &*text)
        );
        assert_eq!((chat.shown(), chat.answered()), (text.clone(), vec![text]));
        assert_eq!(chat.saved().pop().flatten().unwrap()["state"], "stopped");
    }
}

/// Saves, and the user presses Stop while it does.
struct Stopping(Arc<Mutex<Option<Stop>>>);
#[async_trait::async_trait]
impl ToolSource for Stopping {
    fn defs(&self) -> Vec<ToolDef> {
        Books.defs()
    }
    async fn run(&self, turn: &Turn, name: &str, args: Value) -> ToolResult {
        let result = Books.run(turn, name, args).await;
        if let Some(stop) = self.0.lock().unwrap().as_ref() {
            stop.stop();
        }
        result
    }
    fn is_change(&self, name: &str) -> bool {
        Books.is_change(name)
    }
    fn closing_line(&self, done: &[(String, Done)]) -> String {
        Books.closing_line(done)
    }
}

#[tokio::test]
async fn stop_while_a_change_runs_shows_the_line_and_without_a_save_as_before() {
    for (name, text) in [("save", vec![ONE.to_string()]), ("skip", vec![])] {
        let mut chat = books();
        let (stop, cancel) = Cancel::new();
        let flags = Arc::new(chat.store.flags(&chat.turn.chat_id).unwrap());
        let id = chat.turn.chat_id.clone();
        chat.turn = Turn::new(id, cancel, flags, Arc::new(Nobody), chat.heard.clone());
        chat.tools = ToolSet::for_chat(
            Arc::new(PermissionGuard::new(chat.file.clone())),
            &ModelInfo::default(),
            vec![Arc::new(Stopping(Arc::new(Mutex::new(Some(stop)))))],
            |_| false,
        );
        let result = chat
            .ask(&FakeClient::new([calling("1", name)]), "add")
            .await;
        assert_eq!(result.end, TurnEnd::Stopped);
        assert_eq!(chat.answered(), text);
    }
}

#[tokio::test]
async fn a_call_written_as_text_after_a_change_still_runs() {
    let chat = books();
    let written = r#"{"name": "save", "arguments": {}}"#;
    let client = FakeClient::new([
        calling("1", "save"),
        vec![Step::text(written)],
        vec![Step::text(FALSE)],
    ]);
    chat.ask(&client, "add two").await;
    let line = "zanto: 2 saved, 0 declined.";
    assert_eq!(
        (chat.shown(), chat.answered()),
        (line.into(), vec![line.into()])
    );
}

#[tokio::test]
async fn suggestions_after_a_change_stand_under_zantos_line() {
    let steps = json!({ "texts": ["a"] });
    let suggest = |id| Step::call(id, "suggest_next", steps.clone());
    for script in [
        vec![calling("1", "save"), vec![Step::text(FALSE), suggest("2")]],
        vec![vec![
            Step::text(FALSE),
            Step::call("1", "save", json!({})),
            suggest("2"),
        ]],
    ] {
        let chat = books();
        let client = FakeClient::new(script);
        chat.ask(&client, "add").await;
        let line = "zanto: 1 saved, 0 declined.";
        assert_eq!(
            (chat.shown(), chat.answered()),
            (line.into(), vec![line.into()])
        );
        let last = chat.saved().pop().flatten().unwrap();
        assert_eq!(last["next_steps"][0]["text"], "a");
    }
}

#[tokio::test]
async fn when_the_rounds_run_out_the_window_has_the_sentence_before_the_words() {
    let chat = books();
    let client = FakeClient::new([
        calling("1", "look"),
        calling("2", "save"),
        vec![Step::text("You spent "), Step::text("42.")],
    ]);
    let mut model = chat.model(&client);
    model.limits.rounds = 3;
    let input = UserInput {
        text: "add, and how much?".into(),
        ..Default::default()
    };
    let result = run_turn(&chat.turn, &model, &chat.store, &chat.tools, input).await;
    let text = format!("{CUT}\n\nYou spent 42.");
    assert_eq!((result.end, result.text.as_str()), (TurnEnd::Done, &*text));
    assert_eq!(chat.shown(), text);
    assert_eq!(chat.answered(), [text]);
}

#[tokio::test]
async fn after_many_rounds_stop_here_ends_with_the_line() {
    let mut chat = books();
    let asked = answering(&mut chat, [Answer::No]);
    let client = FakeClient::new([
        calling("1", "save"),
        calling("1", "save"),
        calling("1", "save"),
    ]);
    assert_eq!(chat.ask(&client, "add").await.end, TurnEnd::Done);
    assert_eq!((asked.count(), client.requests().len()), (1, 3));
    assert_eq!(chat.answered(), ["zanto: 3 saved, 0 declined."]);
}
