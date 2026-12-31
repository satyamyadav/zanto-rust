//! Whole answers of the assistant with a scripted model and the real finance tools: after a
//! change zanto words the end. Invented data.

use super::{ask, call, AppTools};
use crate::apps::finance::assistant::{written, Env};
use crate::apps::finance::tests::{app_and_store, save_account};
use crate::apps::finance::FinanceApp;
use crate::ipc::files::{Picked, Purpose};
use serde_json::{json, Value};
use std::sync::Arc;
use zanto_core::ask::{Answer, Ask};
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
        self.run_with(cancel, client, text, Script::new(answers))
            .await
    }

    /// The text of the answer. `asked` keeps what was asked.
    async fn run_with(
        &self,
        cancel: Cancel,
        client: &FakeClient,
        text: &str,
        asked: Arc<Script>,
    ) -> (TurnEnd, String) {
        let flags = Arc::new(self.store.flags(&self.chat).unwrap());
        let turn = Turn::new(self.chat.clone(), cancel, flags, asked, Arc::new(Silent));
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

// ---- deposits and investments (spec 13) ----

/// The day of the typed balances.
const TYPED: &str = "2026-10-01";

impl T {
    fn app<T>(&self, f: impl FnOnce(&FinanceApp) -> Result<T, String>) -> T {
        f(&FinanceApp::default()).unwrap()
    }

    fn action(&self, name: &str, args: Value) -> Value {
        self.app(|app| app.action(&self.data, name, args))
    }

    fn accounts(&self) -> Value {
        self.app(|app| app.query(&self.data, "accounts", json!({})))
    }

    fn account(&self, name: &str) -> Value {
        let all = self.accounts()["accounts"].as_array().unwrap().clone();
        all.into_iter().find(|a| a["name"] == name).unwrap()
    }

    fn add(&self, name: &str, kind: &str, currency: &str, balance: Option<f64>) -> Value {
        let mut args = json!({ "name": name, "type": kind, "currency": currency });
        if let Some(amount) = balance {
            args["balance"] = json!({ "amount": amount, "date": TYPED });
        }
        self.action("save_account", args)["id"].clone()
    }

    /// The rows of an account, the newest first: direction, amount and name.
    fn rows(&self, name: &str) -> Vec<(String, f64, String)> {
        let id = self.account(name)["id"].clone();
        let q = json!({ "filter": { "accountIds": [id] }, "offset": 0, "limit": 20 });
        let all = self.app(|app| app.query(&self.data, "transactions", q));
        let rows = all["rows"].as_array().unwrap().iter();
        rows.map(|r| {
            let text = |key: &str| r[key].as_str().unwrap().to_string();
            (
                text("direction"),
                r["amount"].as_f64().unwrap(),
                text("name"),
            )
        })
        .collect()
    }

    fn balance(&self, name: &str) -> f64 {
        self.account(name)["balance"].as_f64().unwrap()
    }
}

fn row(direction: &str, amount: f64, name: &str) -> (String, f64, String) {
    (direction.into(), amount, name.into())
}

fn moves(from: &str, to: &str, amount: f64) -> Step {
    let args = json!({ "from_account": from, "to_account": to, "amount": amount });
    Step::call("1", "add_transfer", args)
}

fn filled(from: &str, to: &str, amount: &str, arrives: Option<&str>, date: &str) -> Answer {
    let mut form = json!({ "from": from, "to": to, "amount": amount, "date": date });
    if let Some(arrives) = arrives {
        form["arrives"] = json!(arrives);
    }
    Answer::Form(form)
}

/// One call of the model, then its words. What zanto showed, the turn's questions, and what
/// the tool answered.
struct Did {
    text: String,
    asked: Arc<Script>,
    told: String,
    saved: String,
}

async fn does(t: &T, words: &str, call: Step, answers: Vec<Answer>) -> Did {
    let talk = talk(t);
    let client = FakeClient::new([vec![call], vec![Step::text(CLAIM)]]);
    let asked = Script::new(answers);
    let (end, text) = talk
        .run_with(Cancel::new().1, &client, words, asked.clone())
        .await;
    assert_eq!(end, TurnEnd::Done);
    let told = client
        .requests()
        .get(1)
        .map_or_else(String::new, |r| format!("{:?}", r.messages.last().unwrap()));
    let saved = talk.saved();
    Did {
        text,
        asked,
        told: if told.is_empty() { saved.clone() } else { told },
        saved,
    }
}

/// The words of the change card.
fn talk_card(saved: &str) -> &str {
    let (_, card) = saved
        .split_once("\"text\": String(\"Added a transfer")
        .expect(saved);
    card.split_once("\")").expect(saved).0
}

fn added() -> String {
    format!("Added the transfer, dated {}.", today())
}

#[tokio::test]
async fn a_transfer_to_a_deposit_makes_both_sides_and_says_its_balance() {
    for (currency, start, amount, now) in [
        ("JPY", 5000.0, 400.0, "5400 JPY"),
        ("USD", 5000.0, 400.25, "5400.25 USD"),
        ("KWD", 5000.0, 400.5, "5400.500 KWD"),
    ] {
        let t = setup();
        t.add("Bank", "checking", currency, None);
        t.add("Pot", "investment", currency, Some(start));
        let words = format!("I moved {amount} from Bank to Pot today");
        let did = does(&t, &words, moves("Bank", "Pot", amount), vec![]).await;
        assert_eq!(did.asked.count(), 0, "{currency}");
        assert_eq!(did.text, added());
        let note = format!("Pot is now {now}.");
        assert!(did.saved.contains(&note), "{}", did.saved);
        assert!(did.told.contains(&note), "{}", did.told);
        // The card says it: after a change the model's words are not shown.
        let card = talk_card(&did.saved);
        assert!(card.ends_with(&format!(". {note}")), "{card}");
        assert_eq!(t.rows("Bank"), [row("out", amount, "Transfer to Pot")]);
        assert_eq!(t.rows("Pot"), [row("in", amount, "Transfer from Bank")]);
        assert_eq!(t.balance("Pot"), start + amount);
    }
}

#[tokio::test]
async fn money_back_from_a_deposit_adds_the_receiving_side_first_and_links_it() {
    for (currency, amount, now, below) in [
        ("JPY", 100.0, "4900 JPY", "-1100 JPY"),
        ("USD", 100.5, "4899.50 USD", "-1101.00 USD"),
        ("KWD", 100.5, "4899.500 KWD", "-1101.000 KWD"),
    ] {
        let t = setup();
        t.add("Bank", "checking", currency, None);
        t.add("Pot", "investment", currency, Some(5000.0));
        let words = format!("I got {amount} back from Pot into Bank");
        let did = does(&t, &words, moves("Pot", "Bank", amount), vec![]).await;
        assert_eq!((did.asked.count(), did.text), (0, added()), "{currency}");
        let note = format!("Pot is now {now}.");
        assert!(did.saved.contains(&note), "{}", did.saved);
        assert_eq!(t.rows("Bank"), [row("in", amount, "Transfer from Pot")]);
        assert_eq!(t.rows("Pot"), [row("out", amount, "Transfer to Bank")]);
        // Both sides are one transfer: no income.
        let q = json!({ "filter": { "kind": "transfer" }, "offset": 0, "limit": 10 });
        let found = t.app(|app| app.query(&t.data, "transactions", q));
        assert_eq!(found["total"], 2, "{found}");

        // More than is there.
        let more = 5900.0 + amount;
        let words = format!("I got {more} back from Pot into Bank");
        let did = does(&t, &words, moves("Pot", "Bank", more), vec![]).await;
        let note = format!("Pot is now {below}. Type what is left in it, or close it.");
        assert!(did.saved.contains(&note), "{currency}: {}", did.saved);
    }
}

#[tokio::test]
async fn a_covered_unknown_or_later_transfer_says_why_the_balance_stays() {
    // On the typed day.
    for (from, to) in [("Everyday", "Pot"), ("Pot", "Everyday")] {
        let t = setup();
        t.add("Pot", "investment", "USD", Some(5000.0));
        let words = "move 40 between them";
        let form = filled(from, to, "40", None, TYPED);
        let call = Step::call("1", "add_transfer", json!({ "amount": 40 }));
        let did = does(&t, words, call, vec![form]).await;
        let note = "Your balance of 1 Oct 2026 already has it, so Pot stays 5000.00 USD. \
                    If not, change the balance.";
        assert!(did.saved.contains(note), "{}", did.saved);
        assert_eq!(t.balance("Pot"), 5000.0);
    }
    // No typed balance: nothing is added up.
    for (from, to) in [("Everyday", "Pot"), ("Pot", "Everyday")] {
        let t = setup();
        t.add("Pot", "investment", "USD", None);
        let words = format!("move 40 from {from} to {to}");
        let did = does(&t, &words, moves(from, to, 40.0), vec![]).await;
        let note = "Type the balance of Pot once, and zanto counts from there.";
        assert!(did.saved.contains(note), "{}", did.saved);
        assert!(!did.saved.contains("is now"), "{}", did.saved);
        assert_eq!(t.rows("Pot").len(), 1);
    }
    // Dated later.
    let t = setup();
    t.add("Pot", "investment", "USD", Some(5000.0));
    let form = filled("Everyday", "Pot", "40", None, "2099-01-05");
    let call = Step::call("1", "add_transfer", json!({ "amount": 40 }));
    let did = does(&t, "move 40", call, vec![form]).await;
    let note =
        "It is dated 5 Jan 2099, so Pot is still 5000.00 USD. zanto counts it from that day.";
    assert!(did.saved.contains(note), "{}", did.saved);
}

#[tokio::test]
async fn an_ordinary_transfer_says_nothing_about_a_deposit() {
    let t = setup();
    t.add("Bank", "savings", "USD", None);
    let did = does(
        &t,
        "move 40 from Everyday to Bank",
        moves("Everyday", "Bank", 40.0),
        vec![],
    )
    .await;
    assert!(
        did.told.contains("Bank, ") && did.told.contains(". The user can undo it."),
        "{}",
        did.told
    );
    assert!(
        !did.saved.contains("is now") && !did.saved.contains("balance"),
        "{}",
        did.saved
    );
}

#[tokio::test]
async fn what_arrives_in_another_currency_is_asked_for_and_never_made_up() {
    for (from, to, sent, arrives, note) in [
        (
            "Everyday",
            "Yen pot",
            "10",
            "1500",
            "Yen pot is now 201500 JPY.",
        ),
        (
            "Yen pot",
            "Everyday",
            "1500",
            "10",
            "Yen pot is now 198500 JPY.",
        ),
        (
            "Everyday",
            "Dinar pot",
            "10",
            "3.5",
            "Dinar pot is now 203.500 KWD.",
        ),
        (
            "Dinar pot",
            "Everyday",
            "3.5",
            "10",
            "Dinar pot is now 196.500 KWD.",
        ),
    ] {
        let t = setup();
        t.add("Yen pot", "investment", "JPY", Some(200_000.0));
        t.add("Dinar pot", "investment", "KWD", Some(200.0));
        let amount: f64 = sent.parse().unwrap();
        // The model makes up what arrives.
        let args =
            json!({ "from_account": from, "to_account": to, "amount": amount, "to_amount": 7 });
        let words = format!("move {sent} from {from} to {to}");

        // Skip saves nothing.
        let call = Step::call("1", "add_transfer", args.clone());
        let did = does(&t, &words, call, vec![Answer::No]).await;
        assert_eq!(did.text, "Nothing was added.");
        assert!(t.rows("Everyday").is_empty() && t.rows(to).is_empty() && t.rows(from).is_empty());

        let today_is = crate::apps::finance::today();
        let form = filled(from, to, sent, Some(arrives), &today_is);
        let call = Step::call("1", "add_transfer", args);
        let did = does(&t, &words, call, vec![form]).await;
        match did.asked.asked.lock().unwrap().first() {
            Some(Ask::Form { fields, .. }) => {
                let f = fields.iter().find(|f| f.name == "arrives").unwrap();
                assert_eq!((f.value.clone(), f.required), (None, true));
            }
            other => panic!("no form: {other:?}"),
        }
        assert!(did.saved.contains(note), "{}", did.saved);
        let arrived: f64 = arrives.parse().unwrap();
        let other = if from == "Everyday" { to } else { from };
        assert_eq!(
            t.rows("Everyday")[0].1,
            if from == "Everyday" { amount } else { arrived }
        );
        assert_eq!(
            t.rows(other)[0].1,
            if from == "Everyday" { arrived } else { amount }
        );
    }
}

#[tokio::test]
async fn a_made_up_amount_is_asked_for() {
    for (from, to) in [("Everyday", "Pot"), ("Pot", "Everyday")] {
        let t = setup();
        t.add("Pot", "investment", "USD", Some(5000.0));
        let words = format!("move money from {from} to {to}");
        let did = does(&t, &words, moves(from, to, 999.0), vec![Answer::No]).await;
        assert_eq!(
            (did.asked.count(), did.text.as_str()),
            (1, "Nothing was added.")
        );
        assert_eq!(t.balance("Pot"), 5000.0);
        assert!(t.rows("Everyday").is_empty());
    }
}

#[tokio::test]
async fn from_one_deposit_to_another_is_refused() {
    let t = setup();
    t.add("Pot", "investment", "USD", Some(5000.0));
    t.add("Jar", "investment", "USD", Some(100.0));
    let did = does(
        &t,
        "move 40 from Pot to Jar",
        moves("Pot", "Jar", 40.0),
        vec![],
    )
    .await;
    assert_eq!(did.asked.count(), 0);
    assert!(
        did.told
            .contains("Type both balances. Nothing was changed."),
        "{}",
        did.told
    );
    // Picked in the form: asked again with the reason.
    let call = Step::call("1", "add_transfer", json!({ "amount": 40 }));
    let form = filled("Pot", "Jar", "40", None, TYPED);
    let did = does(&t, "move 40", call, vec![form, Answer::No]).await;
    match did.asked.asked.lock().unwrap().get(1) {
        Some(Ask::Form { title, .. }) => assert!(title.contains("Type both balances."), "{title}"),
        other => panic!("no second form: {other:?}"),
    }
    assert!(t.rows("Pot").is_empty() && t.rows("Jar").is_empty() && t.rows("Everyday").is_empty());
}

#[tokio::test]
async fn undo_takes_back_both_sides_of_a_transfer_typed_in_chat() {
    for (from, to) in [("Everyday", "Pot"), ("Pot", "Everyday")] {
        let t = setup();
        t.add("Pot", "investment", "USD", Some(5000.0));
        let words = format!("move 40 from {from} to {to}");
        does(&t, &words, moves(from, to, 40.0), vec![]).await;
        assert_ne!(t.balance("Pot"), 5000.0);
        let undo = Step::call("1", "undo_last", json!({}));
        does(&t, "undo that", undo, vec![Answer::Yes]).await;
        assert_eq!(t.balance("Pot"), 5000.0);
        assert!(t.rows("Pot").is_empty() && t.rows("Everyday").is_empty());
    }
}

/// The values that a form offered in the field `name`.
fn offered(did: &Did, name: &str) -> Vec<String> {
    match did.asked.asked.lock().unwrap().first() {
        Some(Ask::Form { fields, .. }) => {
            let field = fields.iter().find(|f| f.name == name);
            field.unwrap_or_else(|| panic!("no {name}")).options.clone()
        }
        other => panic!("no form: {other:?}"),
    }
}

#[tokio::test]
async fn lists_for_payments_and_files_leave_deposits_out() {
    let t = setup();
    t.add("Bank", "savings", "USD", None);
    t.add("Pot", "investment", "USD", Some(5000.0));
    let both = ["Everyday", "Bank"];
    let all = ["Everyday", "Bank", "Pot"];

    let did = does(
        &t,
        "I spent 4 on tea",
        adds("1", "tea", 4.0),
        vec![Answer::No],
    )
    .await;
    assert_eq!(offered(&did, "account"), both);
    t.imports("1", ROWS);
    let file = t.dir.path().join("november.csv");
    let call = Step::call("1", "import_statement", json!({ "path": file }));
    let did = does(&t, "import my statement", call, vec![Answer::No]).await;
    assert_eq!(offered(&did, "account"), both);
    let call = Step::call("1", "add_transfer", json!({ "amount": 4 }));
    let did = does(&t, "move 4", call, vec![Answer::No]).await;
    assert_eq!(offered(&did, "from"), all);
    assert_eq!(offered(&did, "to"), all);
    let goal = json!({ "name": "Boat", "kind": "save", "target": 5 });
    let call = Step::call("1", "set_goal", goal);
    let did = does(&t, "save 5 for Boat", call, vec![Answer::No]).await;
    assert_eq!(offered(&did, "account"), all);
    // Moving a payment.
    does(
        &t,
        "I spent 4 on tea from Everyday",
        tea_from("Everyday"),
        vec![],
    )
    .await;
    let q = json!({ "filter": {}, "offset": 0, "limit": 10 });
    let id = t.app(|app| app.query(&t.data, "transactions", q))["rows"][0]["id"].clone();
    let moved = json!({ "ids": [id], "set": { "account": "Nowhere" } });
    let talk = talk(&t);
    let client = FakeClient::new([
        vec![reads("0")],
        vec![Step::call("1", "change_transactions", moved)],
        vec![Step::text(CLAIM)],
    ]);
    let asked = Script::new([Answer::No]);
    talk.run_with(Cancel::new().1, &client, "move it", asked.clone())
        .await;
    let did = Did {
        text: String::new(),
        asked,
        told: String::new(),
        saved: String::new(),
    };
    assert_eq!(offered(&did, "account"), both);
}

fn tea_from(account: &str) -> Step {
    let args = json!({ "name": "tea", "amount": 4, "direction": "out", "account": account });
    Step::call("1", "add_transaction", args)
}

const REFUSED: &str = "Pot only has a balance. Type a new one instead. Money moved to or from it \
                       is add_transfer. Nothing was changed.";

/// The title of the form that was shown first.
fn headed(did: &Did) -> String {
    match did.asked.asked.lock().unwrap().first() {
        Some(Ask::Form { title, .. }) => title.clone(),
        other => panic!("no form: {other:?}"),
    }
}

#[tokio::test]
async fn money_from_or_to_an_unnamed_deposit_is_asked_about() {
    for words in [
        "I got 100 back from the deposit",
        "I got 100 back from my fixed deposit",
        "I put 100 into the investment",
    ] {
        let t = setup();
        t.add("Pot", "investment", "USD", Some(5000.0));
        let did = does(&t, words, adds("1", "back", 100.0), vec![Answer::No]).await;
        assert!(
            headed(&did).contains("from a deposit, skip this"),
            "{words}"
        );
        assert!(t.rows("Everyday").is_empty(), "{words}");
    }
    // No deposit: saved as before. An account that the user named doesn't end the question.
    let t = setup();
    let words = "I paid a 4 fee into my deposit";
    does(&t, words, adds("1", "fee", 4.0), vec![]).await;
    assert_eq!(t.rows("Everyday").len(), 1);
    t.add("Pot", "investment", "USD", None);
    let words = "I paid 4 for tea from Everyday into my deposit";
    let did = does(&t, words, tea_from("Everyday"), vec![Answer::No]).await;
    assert!(headed(&did).contains("skip this"));
    assert_eq!(t.rows("Everyday").len(), 1);
}

#[tokio::test]
async fn only_a_deposit_that_the_model_gives_and_the_user_names_is_refused() {
    // With one other account and with two.
    for more in [false, true] {
        for (words, account) in [
            ("add a 50 payment to Pot", Some("Pot")),
            ("add a 50 payment into my Pot", Some("Pot")),
            // The model names something else, or nothing, or the user didn't name it.
            ("add a 50 payment to my Pot", None),
            ("add a 50 payment to my Pot", Some("Everyday")),
            ("add a 50 payment to my deposit", Some("Pot")),
        ] {
            let refused = account == Some("Pot") && words.ends_with("Pot");
            let t = setup();
            t.add("Pot", "investment", "USD", Some(5000.0));
            if more {
                t.add("Bank", "savings", "USD", None);
            }
            let mut args = json!({ "name": "fee", "amount": 50, "direction": "out" });
            if let Some(account) = account {
                args["account"] = json!(account);
            }
            let call = Step::call("1", "add_transaction", args);
            let did = does(&t, words, call, vec![Answer::No]).await;
            assert_eq!(did.asked.count(), usize::from(!refused), "{words}");
            assert_eq!(did.told.contains(REFUSED), refused, "{words}: {}", did.told);
            assert!(
                t.rows("Everyday").is_empty() && t.rows("Pot").is_empty(),
                "{words}"
            );

            // A file is always confirmed, so only the refusal is its own.
            let path = t.dir.path().join("november.csv");
            t.imports("1", ROWS);
            let mut args = json!({ "path": path });
            if let Some(account) = account {
                args["account"] = json!(account);
            }
            let call = Step::call("1", "import_statement", args);
            let did = does(&t, words, call, vec![Answer::No]).await;
            assert_eq!(did.told.contains(REFUSED), refused, "{words}: {}", did.told);
            assert!(t.rows("Everyday").is_empty(), "{words}");
        }
    }
    // A payment that is there, moved.
    let t = setup();
    t.add("Pot", "investment", "USD", Some(5000.0));
    does(&t, "I spent 4 on tea", tea_from("Everyday"), vec![]).await;
    let q = json!({ "filter": {}, "offset": 0, "limit": 10 });
    let id = t.app(|app| app.query(&t.data, "transactions", q))["rows"][0]["id"].clone();
    let talk = talk(&t);
    let moved = json!({ "ids": [id], "set": { "account": "Pot" } });
    let client = FakeClient::new([
        vec![reads("0")],
        vec![Step::call("1", "change_transactions", moved)],
        vec![Step::text(CLAIM)],
    ]);
    let asked = Script::new([]);
    talk.run_with(Cancel::new().1, &client, "move it to Pot", asked.clone())
        .await;
    assert_eq!(asked.count(), 0);
    let told = format!("{:?}", client.requests()[2].messages.last().unwrap());
    assert!(told.contains(REFUSED), "{told}");
    assert_eq!(t.rows("Everyday").len(), 1);
}

#[tokio::test]
async fn the_same_payment_twice_in_one_answer_is_confirmed() {
    for (answer, rows) in [(Answer::No, 1), (Answer::Yes, 2)] {
        let t = setup();
        let talk = talk(&t);
        let client = FakeClient::new([
            vec![adds("1", "tea", 4.0)],
            vec![adds("2", "tea", 4.0)],
            vec![Step::text(CLAIM)],
        ]);
        let asked = Script::new([answer]);
        talk.run_with(Cancel::new().1, &client, "I spent 4 on tea", asked.clone())
            .await;
        match asked.asked.lock().unwrap().first() {
            Some(Ask::Confirm { text, .. }) => {
                assert!(text.contains("already added just now"), "{text}")
            }
            other => panic!("no card: {other:?}"),
        }
        assert_eq!(t.rows("Everyday").len(), rows);
    }
    // Asked again in the next message: as before.
    let t = setup();
    for _ in 0..2 {
        let did = does(&t, "I spent 4 on tea", adds("1", "tea", 4.0), vec![]).await;
        assert_eq!(did.asked.count(), 0);
    }
    assert_eq!(t.rows("Everyday").len(), 2);
}

#[tokio::test]
async fn a_payment_that_mentions_a_deposit_is_still_added() {
    let t = setup();
    t.add("Pot", "investment", "USD", None);
    let args = json!({ "name": "Pot fee", "amount": 4, "direction": "out", "account": "Everyday" });
    let call = Step::call("1", "add_transaction", args);
    let sent = json!({ "name": "Pot fee", "amount": "4", "direction": "Expense",
        "date": "2026-10-30" });
    let words = "I paid 4 Pot fee from Everyday";
    let did = does(&t, words, call, vec![Answer::Form(sent)]).await;
    match did.asked.asked.lock().unwrap().first() {
        Some(Ask::Form { title, .. }) => {
            assert!(title.contains("from Pot, skip this"), "{title}")
        }
        other => panic!("no form: {other:?}"),
    }
    assert_eq!(t.rows("Everyday").len(), 1);
}

#[tokio::test]
async fn only_deposits_are_no_account_for_a_payment() {
    let (app, data, dir) = app_and_store();
    save_account(&app, &data, json!({ "name": "Pot", "type": "investment" }));
    let t = T {
        dir,
        data,
        picked: Arc::default(),
    };
    let did = does(&t, "I spent 4 on tea", adds("1", "tea", 4.0), vec![]).await;
    let text = "There is no bank account, card or cash account yet. Nothing was changed.";
    assert!(did.told.contains(text), "{}", did.told);
}

fn saves(args: Value) -> Step {
    Step::call("1", "save_account", args)
}

#[tokio::test]
async fn an_account_is_a_deposit_only_if_the_user_said_so() {
    for (words, kind) in [
        ("add my fixed deposit Pot", Some("investment")),
        ("add my investment Pot", Some("investment")),
    ] {
        for (currency, balance, shown) in [
            ("JPY", 5000.0, "5000 JPY"),
            ("USD", 5000.5, "5000.50 USD"),
            ("KWD", 5000.125, "5000.125 KWD"),
        ] {
            let t = setup();
            let mut args = json!({ "name": "Pot", "currency": currency, "balance": balance });
            if let Some(kind) = kind {
                args["type"] = json!(kind);
            }
            let words = format!("{words} with {balance} {currency}");
            let did = does(&t, &words, saves(args), vec![Answer::Yes]).await;
            assert!(did.saved.contains(shown), "{}", did.saved);
            let pot = t.account("Pot");
            assert_eq!(
                (pot["type"].as_str(), t.balance("Pot")),
                (Some("investment"), balance)
            );
        }
    }
    // The model names no kind: the form, with the deposit filled in.
    let t = setup();
    let form = json!({ "name": "Pot", "type": "Deposit or investment", "currency": "USD" });
    let args = json!({ "name": "Pot" });
    let did = does(
        &t,
        "add my fixed deposit Pot",
        saves(args),
        vec![Answer::Form(form)],
    )
    .await;
    match did.asked.asked.lock().unwrap().first() {
        Some(Ask::Form { fields, .. }) => {
            let kind = fields.iter().find(|f| f.name == "type").unwrap();
            assert_eq!(kind.value.as_deref(), Some("Deposit or investment"));
        }
        other => panic!("no form: {other:?}"),
    }
    assert_eq!(t.account("Pot")["type"], "investment");
    // Without a balance it stays unknown.
    let t = setup();
    let args = json!({ "name": "Pot", "type": "investment" });
    does(&t, "add an investment Pot", saves(args), vec![]).await;
    assert_eq!(t.account("Pot")["balanceDate"], Value::Null);
    // The model says it, the user didn't: the form, which Skip leaves.
    let t = setup();
    let args = json!({ "name": "Pot", "type": "investment" });
    let did = does(&t, "add an account Pot", saves(args), vec![Answer::No]).await;
    assert_eq!(
        (did.asked.count(), did.text.as_str()),
        (1, "Nothing was changed.")
    );
    assert!(offered(&did, "type").contains(&"Deposit or investment".to_string()));
    assert_eq!(t.accounts()["accounts"].as_array().unwrap().len(), 1);
    // The user says deposit, the model says checking: the form.
    let t = setup();
    let args = json!({ "name": "Pot", "type": "checking" });
    let form =
        Answer::Form(json!({ "name": "Pot", "type": "Deposit or investment", "currency": "USD" }));
    let did = does(&t, "add a deposit Pot", saves(args), vec![form]).await;
    assert_eq!(did.asked.count(), 1);
    assert_eq!(t.account("Pot")["type"], "investment");
}

#[tokio::test]
async fn a_balance_typed_in_chat_says_what_it_was() {
    let t = setup();
    let id = t.add("Pot", "investment", "USD", None);
    for (words, balance, before) in [
        ("Pot is worth 700 now", 700, "Balance now: unknown"),
        ("Pot is worth 800 now", 800, "Balance now: 700.00 USD"),
    ] {
        let talk = talk(&t);
        let args = json!({ "id": id, "balance": balance });
        let client = FakeClient::new([
            vec![Step::call("0", "finance_facts", json!({}))],
            vec![saves(args)],
            vec![Step::text(CLAIM)],
        ]);
        let asked = Script::new([Answer::Yes]);
        talk.run_with(Cancel::new().1, &client, words, asked.clone())
            .await;
        match asked.asked.lock().unwrap().first() {
            Some(Ask::Confirm { text, .. }) => assert!(text.contains(before), "{text}"),
            other => panic!("no card: {other:?}"),
        }
        assert_eq!(t.balance("Pot"), balance as f64);
    }
}

#[tokio::test]
async fn the_kind_of_an_account_does_not_change_to_or_from_a_deposit() {
    let t = setup();
    let pot = t.add("Pot", "investment", "USD", None);
    let everyday = t.account("Everyday")["id"].clone();
    for (words, id, kind) in [
        ("make Pot a savings account", &pot, "savings"),
        ("make Everyday a fixed deposit", &everyday, "investment"),
    ] {
        let talk = talk(&t);
        let client = FakeClient::new([
            vec![Step::call("0", "finance_facts", json!({}))],
            vec![saves(json!({ "id": id, "type": kind }))],
            vec![Step::text(CLAIM)],
        ]);
        let asked = Script::new([]);
        talk.run_with(Cancel::new().1, &client, words, asked.clone())
            .await;
        let told = format!("{:?}", client.requests()[2].messages.last().unwrap());
        let text = "The kind can't change to or from a deposit or investment. Nothing was changed.";
        assert!(told.contains(text), "{told}");
        assert_eq!(asked.count(), 0);
    }
    assert_eq!(t.account("Pot")["type"], "investment");
    assert_eq!(t.account("Everyday")["type"], "checking");
}

/// What `finance_facts` answers.
async fn facts(t: &T) -> String {
    let did = does(
        t,
        "what do I have?",
        Step::call("1", "finance_facts", json!({})),
        vec![],
    )
    .await;
    did.told
}

#[tokio::test]
async fn facts_say_what_is_not_known() {
    let t = setup();
    t.add("Pot", "investment", "USD", None);
    t.add("Card", "credit", "USD", Some(-20.0));
    let told = facts(&t).await;
    for text in [
        "deposit or investment): balance unknown, which the user types (no payments, no statement import)",
        "checking): balance unknown, data until nothing",
        "All accounts together, debts subtracted: -20.00 USD, not exact: unknown balances of Everyday, Pot",
    ] {
        assert!(told.contains(text), "{text}: {told}");
    }
    assert!(!told.contains("balance 0.00"), "{told}");
    // All known.
    let t = setup();
    for (name, currency, balance, shown) in [
        ("Yen", "JPY", 7.0, "7 JPY"),
        ("Dollar", "USD", 7.5, "7.50 USD"),
        ("Dinar", "KWD", 7.125, "7.125 KWD"),
    ] {
        t.add(name, "investment", currency, Some(balance));
        let told = facts(&t).await;
        let line = format!("deposit or investment): balance {shown}, last typed {TYPED}");
        assert!(told.contains(&line), "{told}");
        // Only Everyday, in dollars, is unknown: no other total says so.
        if currency != "USD" {
            let total = format!("debts subtracted: {shown}\\n");
            assert!(told.contains(&total), "{told}");
        }
    }
}

#[tokio::test]
async fn a_second_goal_on_one_account_is_not_said_as_reached_nothing() {
    let t = setup();
    let pot = t.add("Pot", "investment", "USD", Some(500.0));
    let other = t.add("Bank", "savings", "USD", Some(1.0));
    let goal = |name: &str, account: &Value| json!({ "name": name, "kind": "savings", "accountId": account, "target": 900 });
    t.action("save_goal", goal("Boat", &pot));
    t.action("save_goal", goal("Bike", &other));
    // A backup or an older version can hold two goals on one account.
    let db = zanto_core::rusqlite::Connection::open(t.dir.path().join("test.db")).unwrap();
    db.execute("UPDATE fin_goals SET account_id = ?1", [pot.as_i64()])
        .unwrap();
    let told = facts(&t).await;
    assert!(
        told.contains("Boat: reached 500.00 USD of 900.00 USD"),
        "{told}"
    );
    assert!(
        told.contains("Bike: target 900.00 USD, not counted, another goal uses this account"),
        "{told}"
    );
    assert!(!told.contains("Bike: reached"), "{told}");
}

#[test]
fn the_model_is_told_what_zanto_keeps_of_a_deposit() {
    let text = AppTools.instructions();
    assert!(text.contains("zanto only keeps the balance you type, and your transfers."));
    assert!(
        text.contains("takes no payments or statements: money into or out of one is add_transfer")
    );
}

#[tokio::test]
async fn show_draws_nothing_after_a_report() {
    let t = setup();
    let talk = talk(&t);
    let report = Step::call("1", "report", json!({ "show": "spending" }));
    let chart = json!({ "kind": "chart", "title": "Mine", "data": {
        "type": "bar", "labels": ["a"], "series": [{ "name": "b", "values": [1] }] } });
    let client = FakeClient::new([
        vec![report],
        vec![Step::call("2", "show", chart)],
        vec![Step::text("Done.")],
    ]);
    talk.say(&client, "show my spending", vec![]).await;
    let rows = talk.store.rows(&talk.chat).unwrap();
    let all = format!("{:?}", rows.iter().map(|r| &r.message).collect::<Vec<_>>());
    assert!(all.contains("zanto already drew it"), "{all}");
}
