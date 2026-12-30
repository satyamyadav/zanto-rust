//! Whole answers of the assistant with a scripted model and the real finance tools: after a
//! change zanto words the end. Invented data.

use super::{ask, call, AppTools};
use crate::apps::finance::assistant::{written, Env};
use crate::apps::finance::tests::{app_and_store, save_account};
use crate::ipc::files::{Picked, Purpose};
use serde_json::{json, Value};
use std::sync::Arc;
use zanto_core::ask::Answer;
use zanto_core::chat::{
    run_turn, Cancel, ChatError, Done, ErrorCode, Model, Silent, Turn, TurnEnd, UserInput,
};
use zanto_core::data::DataStore;
use zanto_core::models::{FakeClient, ModelInfo, Provider, Step};
use zanto_core::permissions::PermissionGuard;
use zanto_core::settings::SettingsFile;
use zanto_core::store::{Session, Store};
use zanto_core::tools::testing::Script;
use zanto_core::tools::{parse, ToolDef, ToolResult, ToolSet, ToolSource};

/// The finance tools as the app has them, on the test's data.
struct OnData(std::path::PathBuf, Arc<Picked>);

#[async_trait::async_trait]
impl ToolSource for OnData {
    fn defs(&self) -> Vec<ToolDef> {
        AppTools.defs()
    }
    async fn run(&self, turn: &Turn, name: &str, args: Value) -> ToolResult {
        let data = DataStore::open_at(&self.0, "/ws").unwrap();
        // A form needs no data.
        if name == "ask" {
            return ask(turn, parse(args)?).await;
        }
        let env = Env {
            data: &data,
            picked: &self.1,
        };
        call(&env, turn, name, args).await
    }
    fn is_change(&self, name: &str) -> bool {
        AppTools.is_change(name)
    }
    fn shows_only(&self, name: &str) -> bool {
        AppTools.shows_only(name)
    }
    fn needs_words(&self, name: &str) -> bool {
        AppTools.needs_words(name)
    }
    fn closing_line(&self, done: &[(String, Done)]) -> String {
        AppTools.closing_line(done)
    }
}

/// One dollar account.
struct T {
    dir: tempfile::TempDir,
    data: DataStore,
    picked: Arc<Picked>,
}

fn setup() -> T {
    let (app, data, dir) = app_and_store();
    save_account(&app, &data, json!({ "name": "Everyday" }));
    let picked = Arc::default();
    T { dir, data, picked }
}

impl T {
    fn count(&self) -> i64 {
        let q = json!({ "filter": {}, "offset": 0, "limit": 10 });
        let app = crate::apps::finance::FinanceApp::default();
        let all = app.query(&self.data, "transactions", q).unwrap();
        all["total"].as_i64().unwrap()
    }
}

fn today() -> String {
    written(&crate::apps::finance::today())
}

/// A chat with a scripted model and the real tools.
struct Talk {
    store: Store,
    settings: Arc<SettingsFile>,
    tools: ToolSet,
    chat: String,
    _dir: tempfile::TempDir,
}

fn talk(t: &T) -> Talk {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_at(&dir.path().join("zanto.db")).unwrap();
    let session = Session::new("", "default");
    store.save_session(&session).unwrap();
    let settings = Arc::new(SettingsFile::open(dir.path().join("settings.json")));
    let tools = ToolSet::for_chat(
        Arc::new(PermissionGuard::new(settings.clone())),
        &ModelInfo::default(),
        vec![Arc::new(OnData(
            t.dir.path().join("test.db"),
            t.picked.clone(),
        ))],
        |_| false,
    );
    Talk {
        store,
        settings,
        tools,
        chat: session.id,
        _dir: dir,
    }
}

impl Talk {
    /// The text of the answer, and the changes cards it showed.
    async fn say(&self, client: &FakeClient, text: &str, answers: Vec<Answer>) -> String {
        let (end, text) = self.run(Cancel::new().1, client, text, answers).await;
        assert_eq!(end, TurnEnd::Done);
        text
    }

    async fn run(
        &self,
        cancel: Cancel,
        client: &FakeClient,
        text: &str,
        answers: Vec<Answer>,
    ) -> (TurnEnd, String) {
        let flags = Arc::new(self.store.flags(&self.chat).unwrap());
        let turn = Turn::new(
            self.chat.clone(),
            cancel,
            flags,
            Script::new(answers),
            Arc::new(Silent),
        );
        let model = Model::new(client, Provider::Ollama, "m".into(), 8000, &self.settings);
        let input = UserInput {
            text: text.into(),
            ..Default::default()
        };
        let result = run_turn(&turn, &model, &self.store, &self.tools, input).await;
        (result.end, result.text)
    }

    /// What zanto added below the answers.
    fn remarks(&self) -> String {
        let all = self.store.load_message_meta(&self.chat).unwrap();
        let notices: Vec<_> = all.iter().flatten().map(|m| &m["notices"]).collect();
        format!("{notices:?}")
    }

    /// The words that are kept of the assistant's messages.
    fn texts(&self) -> String {
        let rows = self.store.rows(&self.chat).unwrap();
        let words: Vec<_> = rows
            .into_iter()
            .filter(|r| r.role == "assistant")
            .filter_map(|r| r.message?.content.joined_texts())
            .collect();
        words.join(" | ")
    }

    fn saved(&self) -> String {
        format!("{:?}", self.store.load_message_meta(&self.chat).unwrap())
    }
}

fn adds(id: &str, name: &str, amount: f64) -> Step {
    let args = json!({ "name": name, "amount": amount, "direction": "out" });
    Step::call(id, "add_transaction", args)
}

const CLAIM: &str = "I added a tea transaction for 5 USD.";

#[tokio::test]
async fn after_a_save_the_line_names_the_day_and_nothing_the_model_said() {
    let t = setup();
    let talk = talk(&t);
    let day = today();
    let client = FakeClient::new([
        vec![Step::text("I've added it."), adds("1", "tea", 4.6)],
        vec![Step::text(CLAIM)],
    ]);
    let text = talk.say(&client, "I spent 4.60 on tea", vec![]).await;
    assert_eq!(text, format!("Added the payment, dated {day}."));
    assert_eq!(t.count(), 1);
    let saved = talk.saved();
    assert!(saved.contains("operationId"), "{saved}");
    let client = FakeClient::new([vec![Step::text("Yes.")]]);
    talk.say(&client, "did it work?", vec![]).await;
    let sent = format!("{:?}", client.requests()[0].messages);
    assert!(sent.contains(&text) && !sent.contains(CLAIM) && !sent.contains("I've added"));
}

#[tokio::test]
async fn two_payments_in_two_rounds_get_one_line() {
    let t = setup();
    let client = FakeClient::new([
        vec![adds("1", "coffee", 3.0)],
        vec![adds("2", "taxi", 12.0)],
        vec![Step::text(CLAIM)],
    ]);
    let text = talk(&t)
        .say(&client, "I paid 3 for coffee and 12 for a taxi", vec![])
        .await;
    let day = today();
    assert_eq!(text, format!("Added 2 payments, dated {day}."));
    assert_eq!(t.count(), 2);
}

#[tokio::test]
async fn skip_and_no_end_the_answer() {
    let t = setup();
    // No amount in the words: the form. The script's answer is "no", which skips it.
    let client = FakeClient::new([vec![adds("1", "tea", 4.6)], vec![Step::text("How much?")]]);
    let text = talk(&t).say(&client, "I had tea", vec![]).await;
    assert_eq!(
        (text.as_str(), client.requests().len()),
        ("Nothing was added.", 1)
    );

    // Another currency: a yes/no card.
    let client = FakeClient::new([vec![adds("1", "tea", 4.6)], vec![Step::text("Sure?")]]);
    let filled =
        json!({ "name": "tea", "amount": "5", "direction": "Expense", "date": "2026-10-30" });
    let answers = vec![Answer::Form(filled), Answer::No];
    let text = talk(&t).say(&client, "4.6 pounds for tea", answers).await;
    assert_eq!(
        (text.as_str(), client.requests().len()),
        ("Nothing was added.", 1)
    );
    assert_eq!(t.count(), 0);

    // Saved first, then skipped: the line doesn't deny the first.
    let client = FakeClient::new([
        vec![adds("1", "coffee", 3.0)],
        vec![adds("2", "taxi", 12.0)],
    ]);
    let text = talk(&t)
        .say(&client, "I paid 3 for coffee and a taxi", vec![])
        .await;
    let day = today();
    assert_eq!(
        text,
        format!("Added the payment, dated {day}. Nothing else was added.")
    );
    assert_eq!(t.count(), 1);
}

fn reads(id: &str) -> Step {
    Step::call(id, "find_transactions", json!({}))
}

#[tokio::test]
async fn a_question_and_a_payment_get_the_line_and_then_the_models_answer() {
    let spent = "You have spent nothing before this.";
    let day = today();
    let line = format!("Added the payment, dated {day}.");
    for rounds in [
        // Read first, change second; the other way round; both at once.
        vec![vec![reads("1")], vec![adds("2", "lunch", 5.0)]],
        vec![vec![adds("1", "lunch", 5.0)], vec![reads("2")]],
        vec![vec![reads("1"), adds("2", "lunch", 5.0)]],
    ] {
        let t = setup();
        let talk = talk(&t);
        let last = [vec![Step::text(spent)]];
        let client = FakeClient::new(rounds.into_iter().chain(last));
        let asked = "How much did I spend, and add lunch 5";
        let text = talk.say(&client, asked, vec![]).await;
        assert_eq!(text, format!("{line}\n\n{spent}"));
        assert!(talk.saved().contains("operationId"));
        assert_eq!(t.count(), 1);
    }
}

#[tokio::test]
async fn an_error_after_a_save_stands_behind_the_line_and_alone_without_one() {
    let why = "I couldn't find that account.";
    let wrong = |id| {
        let args = json!({ "name": "taxi", "amount": 3, "direction": "out", "account": "Nowhere" });
        Step::call(id, "find_transactions", args)
    };
    let t = setup();
    let client = FakeClient::new([
        vec![adds("1", "coffee", 3.0)],
        vec![wrong("2")],
        vec![Step::text(why)],
    ]);
    let text = talk(&t).say(&client, "I paid 3 for coffee", vec![]).await;
    let day = today();
    assert_eq!(text, format!("Added the payment, dated {day}.\n\n{why}"));

    let client = FakeClient::new([vec![wrong("1")], vec![Step::text(why)]]);
    let text = talk(&t).say(&client, "find the taxi", vec![]).await;
    assert_eq!(text, why);
}

#[tokio::test]
async fn after_reading_a_skipped_form_leaves_the_model_to_answer_without_a_remark() {
    let t = setup();
    let talk = talk(&t);
    let claim = "I added nothing to it, you spent 0.";
    let client = FakeClient::new([
        vec![reads("1")],
        vec![adds("2", "tea", 4.6)],
        vec![Step::text(claim)],
    ]);
    let asked = "What did I spend, and I had tea";
    let text = talk.say(&client, asked, vec![]).await;
    assert_eq!(text, format!("Nothing was added.\n\n{claim}"));
    // The claim would get the remark; the line says what happened.
    let remarks = talk.remarks();
    assert!(!remarks.contains("Nothing was changed."), "{remarks}");
    assert_eq!(t.count(), 0);
}

#[tokio::test]
async fn the_second_form_of_a_round_still_comes_after_the_first_is_skipped() {
    let filled =
        json!({ "name": "lunch", "amount": "5", "direction": "Expense", "date": "2026-10-30" });
    for (second, line, count) in [
        (
            Answer::Form(filled),
            "Added the payment, dated 30 Oct 2026. Nothing else was added.",
            1,
        ),
        (Answer::No, "Nothing was added.", 0),
    ] {
        let t = setup();
        let client = FakeClient::new([vec![adds("1", "tea", 4.6), adds("2", "lunch", 5.0)]]);
        let answers = vec![Answer::No, second];
        let text = talk(&t).say(&client, "tea and lunch", answers).await;
        assert_eq!((text.as_str(), t.count()), (line, count));
    }
}

#[tokio::test]
async fn stop_while_the_model_goes_on_after_a_save_shows_the_line() {
    let t = setup();
    let talk = talk(&t);
    let there = std::sync::Arc::new(tokio::sync::Notify::new());
    let wait = Step::Wait(std::time::Duration::from_secs(5));
    let going_on = vec![Step::Reached(there.clone()), wait];
    let client = FakeClient::new([vec![adds("1", "tea", 4.6)], going_on]);
    let (stop, cancel) = Cancel::new();
    let stopped = async {
        there.notified().await;
        stop.stop();
        std::time::Instant::now()
    };
    let asked = talk.run(cancel, &client, "I spent 4.60 on tea", vec![]);
    let ((end, text), at) = tokio::join!(asked, stopped);
    assert!(at.elapsed() < std::time::Duration::from_secs(1));
    let day = today();
    assert_eq!(
        (end, text),
        (TurnEnd::Stopped, format!("Added the payment, dated {day}."))
    );
    assert_eq!(t.count(), 1);
}

/// Two November payments. In the other file the balance doesn't add up, so it is held.
const ROWS: &str = "Date,Description,Amount\n2026-11-13,Netflix,-10.00\n2026-11-14,Tea,-5.00\n";
const BROKEN: &str = "Opening balance,140.00\nDate,Description,Debit,Credit,Balance\n\
                      13/11/2026,Netflix,4.50,,135.50\n14/11/2026,Tea,4.00,,131.00\n";

impl T {
    /// A file that the user has chosen, and the call that imports it.
    fn imports(&self, id: &str, content: &str) -> Step {
        let file = self.dir.path().join("november.csv");
        std::fs::write(&file, content).unwrap();
        self.picked
            .add(vec![file.clone()], Purpose::Attach)
            .unwrap();
        let args = json!({ "path": file, "account": "Everyday" });
        Step::call(id, "import_statement", args)
    }
}

const IMPORTED: &str = "Your November statement is dealt with.";
const ASKED: &str = "Import the file into Everyday, I spent 3 on coffee";

#[tokio::test]
async fn an_import_is_not_in_the_line_and_the_models_words_stay() {
    for (order, content, answer, count) in [
        ("same round", ROWS, Answer::Yes, 3),
        ("two rounds", ROWS, Answer::Yes, 3),
        ("add first", ROWS, Answer::Yes, 3),
        ("same round", ROWS, Answer::No, 1),
        ("two rounds", ROWS, Answer::No, 1),
        ("add first", ROWS, Answer::No, 1),
        ("same round", BROKEN, Answer::Yes, 1),
        ("two rounds", BROKEN, Answer::Yes, 1),
        ("add first", BROKEN, Answer::Yes, 1),
    ] {
        let t = setup();
        let (import, add) = (t.imports("1", content), adds("2", "coffee", 3.0));
        let mut script = match order {
            "same round" => vec![vec![import, add]],
            "two rounds" => vec![vec![import], vec![add]],
            _ => vec![vec![add], vec![import]],
        };
        script.push(vec![Step::text(IMPORTED)]);
        let talk = talk(&t);
        let text = talk
            .say(&FakeClient::new(script), ASKED, vec![answer.clone()])
            .await;
        let case = format!("{order} {answer:?} {}", talk.saved());
        let day = today();
        let line = format!("Added the payment, dated {day}.");
        assert_eq!(text, format!("{line}\n\n{IMPORTED}"), "{case}");
        assert_eq!(t.count(), count, "{case}");
    }
}

#[tokio::test]
async fn an_import_alone_gets_no_line_and_a_declined_change_after_it_says_else() {
    for (content, answer) in [
        (ROWS, Answer::Yes),
        (ROWS, Answer::No),
        (BROKEN, Answer::Yes),
    ] {
        let t = setup();
        let client = FakeClient::new([vec![t.imports("1", content)], vec![Step::text(IMPORTED)]]);
        let text = talk(&t)
            .say(&client, "Import the file into Everyday", vec![answer])
            .await;
        assert_eq!(text, IMPORTED);
    }
    // "tea" has no amount in the words: the form, which is skipped.
    let t = setup();
    let client = FakeClient::new([
        vec![t.imports("1", ROWS)],
        vec![adds("2", "tea", 4.6)],
        vec![Step::text(IMPORTED)],
    ]);
    let answers = vec![Answer::Yes, Answer::No];
    let asked = "Import the file into Everyday, I had tea";
    let text = talk(&t).say(&client, asked, answers).await;
    assert_eq!(text, format!("Nothing else was added.\n\n{IMPORTED}"));
}

fn pets(id: &str) -> Step {
    let args = json!({ "name": "Pets", "type": "expense" });
    Step::call(id, "add_category", args)
}

fn undoes(id: &str) -> Step {
    Step::call(id, "undo_last", json!({}))
}

#[tokio::test]
async fn each_kind_of_change_gets_its_sentence_in_the_order_it_happened() {
    let day = today();
    let paid = format!("Added the payment, dated {day}.");
    let undone = "The last change was undone.";
    let coffee = |id| adds(id, "coffee", 3.0);
    for (calls, line) in [
        (
            vec![coffee("1"), pets("2")],
            format!("{paid} Added the category."),
        ),
        (
            vec![pets("1"), coffee("2")],
            format!("Added the category. {paid}"),
        ),
        (
            vec![coffee("1"), pets("2"), coffee("3")],
            format!("Added 2 payments, dated {day}. Added the category."),
        ),
        (vec![coffee("1"), undoes("2")], format!("{paid} {undone}")),
        // Put together with the first, "2 payments" would hide that one was undone.
        (
            vec![coffee("1"), undoes("2"), coffee("3")],
            format!("{paid} {undone} {paid}"),
        ),
        // Nor is anything put together across the second one.
        (
            vec![coffee("1"), undoes("2"), coffee("3"), undoes("4")],
            format!("{paid} {undone} {paid} {undone}"),
        ),
    ] {
        let t = setup();
        let mut script: Vec<Vec<Step>> = calls.into_iter().map(|c| vec![c]).collect();
        script.push(vec![Step::text(CLAIM)]);
        let asked = "I paid 3 for coffee, add the category Pets";
        let answers = vec![Answer::Yes, Answer::Yes];
        let text = talk(&t).say(&FakeClient::new(script), asked, answers).await;
        assert_eq!(text, line);
    }
}

#[tokio::test]
async fn a_successful_undo_says_so() {
    let t = setup();
    let talk = talk(&t);
    let client = FakeClient::new([vec![adds("1", "tea", 4.6)], vec![Step::text("")]]);
    talk.say(&client, "I spent 4.60 on tea", vec![]).await;
    let client = FakeClient::new([vec![undoes("2")], vec![Step::text("It is gone.")]]);
    let text = talk.say(&client, "undo that", vec![Answer::Yes]).await;
    assert_eq!(text, "The last change was undone.");
    assert_eq!(t.count(), 0);
}

fn opens(id: &str) -> Step {
    Step::call(id, "open_page", json!({ "page": "transactions" }))
}

fn asks(id: &str) -> Step {
    let field = json!({ "name": "note", "label": "Note", "kind": "text" });
    Step::call(id, "ask", json!({ "title": "A note?", "fields": [field] }))
}

#[tokio::test]
async fn after_a_save_words_with_a_page_or_a_form_are_not_shown() {
    let tea = || adds("1", "tea", 4.6);
    for script in [
        vec![vec![tea()], vec![Step::text(CLAIM), opens("2")]],
        vec![vec![tea(), opens("2")]],
        vec![vec![tea()], vec![opens("2")]],
        vec![vec![tea()], vec![Step::text(CLAIM), asks("2")]],
        vec![vec![asks("2"), tea()]],
    ] {
        let t = setup();
        let talk = talk(&t);
        let mut script = script;
        script.push(vec![Step::text(CLAIM)]);
        let answers = vec![Answer::Form(json!({ "note": "x" }))];
        let client = FakeClient::new(script);
        let text = talk.say(&client, "I spent 4.60 on tea", answers).await;
        assert_eq!(text, format!("Added the payment, dated {}.", today()));
        let kept = talk.texts();
        assert!(!kept.contains(CLAIM), "{kept}");
    }
}

#[tokio::test]
async fn with_something_read_or_imported_words_with_a_page_stay() {
    for import in [false, true] {
        let t = setup();
        let talk = talk(&t);
        let first = match import {
            true => t.imports("1", ROWS),
            false => reads("1"),
        };
        let client = FakeClient::new([
            vec![first],
            vec![adds("2", "coffee", 3.0)],
            vec![Step::text("Here is the list."), opens("3")],
            vec![Step::text(IMPORTED)],
        ]);
        let text = talk.say(&client, ASKED, vec![Answer::Yes]).await;
        let line = format!("Added the payment, dated {}.", today());
        assert_eq!(text, format!("{line}\n\n{IMPORTED}"));
        let kept = talk.texts();
        assert!(kept.contains("Here is the list."), "{kept}");
    }
}

#[tokio::test]
async fn when_the_model_fails_after_a_save_the_line_says_that_it_stopped() {
    let t = setup();
    let failed = Step::Fail(ChatError::new(ErrorCode::Refused, None, "no"));
    let client = FakeClient::new([vec![adds("1", "coffee", 3.0)], vec![failed]]);
    let text = talk(&t)
        .say(&client, "I paid 3 for coffee and 12 for a taxi", vec![])
        .await;
    let day = today();
    assert_eq!(
        text,
        format!(
            "Added the payment, dated {day}. \
             The assistant stopped there. If you asked for more, ask again."
        )
    );
    assert_eq!(t.count(), 1);
}

/// A tool that only shows or asks, and fails.
fn shows_nothing(id: &str, name: &str) -> Step {
    let args = match name {
        "open_page" => json!({ "page": "nonsense" }),
        _ => json!({ "title": "A note?", "fields": [] }),
    };
    Step::call(id, name, args)
}

#[tokio::test]
async fn a_page_or_a_form_that_fails_after_a_save_keeps_no_words() {
    let tea = || adds("1", "tea", 4.6);
    for name in ["open_page", "ask"] {
        let fails = || shows_nothing("2", name);
        for script in [
            vec![
                vec![tea()],
                vec![fails()],
                vec![Step::text(CLAIM), opens("3")],
            ],
            vec![vec![tea(), fails()], vec![Step::text(CLAIM), opens("3")]],
            vec![vec![tea()], vec![fails()]],
        ] {
            let t = setup();
            let talk = talk(&t);
            let mut script = script;
            script.push(vec![Step::text(CLAIM)]);
            let client = FakeClient::new(script);
            let text = talk.say(&client, "I spent 4.60 on tea", vec![]).await;
            assert_eq!(text, format!("Added the payment, dated {}.", today()));
            let kept = talk.texts();
            assert!(!kept.contains(CLAIM), "{kept}");
            let saved = talk.saved();
            assert!(saved.contains(r#""ok": Bool(false)"#), "{saved}");
        }
    }
}

const STOPPED_THERE: &str = "The assistant stopped there. If you asked for more, ask again.";
const MANY: &str =
    "I paid 21 and 22 and 23 and 24 and 25 and 26 and 27 and 28 and 29 and 30 for coffee";

/// One payment in each of `count` rounds.
fn payments(count: u32) -> impl Iterator<Item = Vec<Step>> {
    (1..=count).map(|n| vec![adds(&n.to_string(), "coffee", (20 + n).into())])
}

#[tokio::test]
async fn when_the_tool_rounds_run_out_after_a_save_the_line_says_that_it_stopped() {
    // A local model is asked without tools in its tenth round. It may still write or call.
    for last in [
        vec![Step::text(CLAIM)],
        vec![],
        vec![adds("10", "coffee", 30.0)],
    ] {
        let t = setup();
        let client = FakeClient::new(payments(9).chain([last]));
        let text = talk(&t).say(&client, MANY, vec![]).await;
        let day = today();
        assert_eq!(
            text,
            format!("Added 9 payments, dated {day}. {STOPPED_THERE}")
        );
        assert_eq!((t.count(), client.requests().len()), (9, 10));
        assert!(client.requests()[9].tools.is_empty());
    }
}

#[tokio::test]
async fn when_the_rounds_run_out_the_models_words_follow_that_sentence() {
    let day = today();
    for import in [false, true] {
        let t = setup();
        let first = match import {
            true => t.imports("0", ROWS),
            false => reads("0"),
        };
        let rounds = [vec![first]].into_iter().chain(payments(8));
        let client = FakeClient::new(rounds.chain([vec![Step::text(IMPORTED)]]));
        let asked = format!("{MANY}. Import the file into Everyday");
        let text = talk(&t).say(&client, &asked, vec![Answer::Yes]).await;
        assert_eq!(
            text,
            format!("Added 8 payments, dated {day}. {STOPPED_THERE}\n\n{IMPORTED}")
        );
    }
}

#[tokio::test]
async fn when_the_rounds_run_out_without_a_change_nothing_is_added_to_the_answer() {
    let t = setup();
    let looks = (0..9).map(|n| {
        let args = json!({ "name": format!("tea {n}") });
        vec![Step::call(&n.to_string(), "find_transactions", args)]
    });
    let client = FakeClient::new(looks.chain([vec![Step::text("Nothing there.")]]));
    let text = talk(&t).say(&client, "find the tea", vec![]).await;
    assert_eq!(
        (text.as_str(), client.requests().len()),
        ("Nothing there.", 10)
    );
}
