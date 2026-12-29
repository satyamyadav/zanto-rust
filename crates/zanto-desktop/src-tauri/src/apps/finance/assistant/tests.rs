//! Spec 06 test 9: each tool with wrong names and ids, and whether it asks. Invented data.

use super::*;
use crate::apps::finance::matching::tests::Finance;
use crate::apps::finance::tests::{app_and_store, save_account, typed};
use crate::assistant::call;
use std::sync::Arc;
use zanto_core::ask::{Answer, Ask, Interactor};
use zanto_core::chat::Turn;
use zanto_core::data::DataStore;
use zanto_core::tools::testing::{turn, Script};

struct T {
    f: Finance,
    picked: Picked,
    account: i64,
}

/// The words of a user who asks for exactly what the arguments say.
fn say(turn: &Turn, args: &Value) {
    fn words(v: &Value, out: &mut String) {
        match v {
            Value::String(s) => *out += &format!("{s} , "),
            Value::Number(n) => *out += &format!("{n} , "),
            Value::Array(a) => a.iter().for_each(|v| words(v, out)),
            Value::Object(o) => o.values().for_each(|v| words(v, out)),
            _ => {}
        }
    }
    let mut out = "spent and received: ".to_string();
    words(args, &mut out);
    turn.said(&out);
}

fn setup() -> T {
    let f = app_and_store();
    let account = save_account(&f.0, &f.1, json!({ "name": "Everyday" }));
    typed(&f, account, "2026-10-03", "Corner Bakery", -4.5);
    typed(&f, account, "2026-10-09", "Metro Card", -20.0);
    typed(&f, account, "2026-10-25", "Example Payroll", 2000.0);
    T {
        f,
        picked: Picked::default(),
        account,
    }
}

impl T {
    fn env(&self) -> Env<'_> {
        Env {
            data: &self.f.1,
            picked: &self.picked,
        }
    }

    /// What the reading tools say about all there is.
    async fn listed(&self) -> Vec<(&'static str, String)> {
        let turn = turn("1", Script::new([]));
        let mut out = Vec::new();
        for tool in ["finance_facts", "find_transactions", "list_reviews"] {
            let text = call(&self.env(), &turn, tool, json!({})).await;
            out.push((tool, text.unwrap().to_string()));
        }
        out
    }

    /// The result, how often it asked, and the turn.
    async fn run_as(
        &self,
        name: &str,
        args: Value,
        answers: Vec<Answer>,
        outside: bool,
    ) -> (ToolResult, Arc<Script>) {
        let asked = Script::new(answers);
        let turn = turn("1", asked.clone());
        // As in a chat where everything was looked up before.
        for (tool, text) in self.listed().await {
            turn.saw(tool, &text);
        }
        if outside {
            turn.flags.set_outside();
        }
        say(&turn, &args);
        (call(&self.env(), &turn, name, args).await, asked)
    }

    async fn ok(&self, name: &str, args: Value) -> String {
        let (out, asked) = self.run_as(name, args, vec![Answer::Yes], false).await;
        let _ = asked;
        out.unwrap_or_else(|e| panic!("{name}: {}", e.text))
    }

    async fn err(&self, name: &str, args: Value) -> String {
        self.run_as(name, args, vec![Answer::Yes], false)
            .await
            .0
            .unwrap_err()
            .text
    }

    fn id(&self, name: &str) -> i64 {
        let all = self.f.0.query(
            &self.f.1,
            "transactions",
            json!({ "filter": {}, "offset": 0, "limit": 100 }),
        );
        let all = all.unwrap();
        let row = all["rows"].as_array().unwrap().iter();
        let mut row = row.filter(|r| r["name"] == name);
        row.next().unwrap()["id"].as_i64().unwrap()
    }

    fn count(&self) -> i64 {
        let q = json!({ "filter": {}, "offset": 0, "limit": 100 });
        let all = self.f.0.query(&self.f.1, "transactions", q).unwrap();
        all["total"].as_i64().unwrap()
    }
}

#[tokio::test]
async fn reading_gives_amounts_periods_and_doubts() {
    let t = setup();
    let facts = t.ok("finance_facts", json!({})).await;
    assert!(
        facts.contains("Everyday") && facts.contains("USD"),
        "{facts}"
    );
    let month = t.ok("month_summary", json!({ "month": "October" })).await;
    assert!(
        month.contains("2026-10") && month.contains("24.50 USD") && month.contains("2000.00 USD"),
        "{month}"
    );
    let empty = t.ok("month_summary", json!({ "month": "2025-10" })).await;
    assert!(
        empty.contains("No payments") && empty.contains("2026-10"),
        "{empty}"
    );
    let found = t
        .ok("find_transactions", json!({ "sort": "largest" }))
        .await;
    assert!(
        found.contains("2 payments") && !found.contains("Payroll"),
        "{found}"
    );
    assert!(
        found.contains("left out") && found.contains("<outside"),
        "{found}"
    );
    let none = t
        .ok("find_transactions", json!({ "text": "nothing here" }))
        .await;
    assert!(
        none.contains("No payments") && none.contains("2026-10"),
        "{none}"
    );
}

#[tokio::test]
async fn wrong_names_and_ids_change_nothing() {
    let t = setup();
    let wrong = [
        ("find_transactions", json!({ "category": "Foood" })),
        ("find_transactions", json!({ "account": "Nope" })),
        (
            "add_transaction",
            json!({ "name": "x", "amount": 1, "direction": "out", "category": "Foood" }),
        ),
        (
            "add_transfer",
            json!({ "from_account": "Everyday", "to_account": "Nope", "amount": 1 }),
        ),
        ("set_budget", json!({ "category": "Foood", "limit": 5 })),
        (
            "set_goal",
            json!({ "name": "Trip", "kind": "save", "account": "Nope", "target": 5 }),
        ),
        (
            "add_rule",
            json!({ "contains": "metro", "category": "Foood", "also_older": false }),
        ),
        ("save_account", json!({ "id": 999, "name": "x" })),
        (
            "change_transactions",
            json!({ "ids": [999], "set": { "note": "x" } }),
        ),
        ("delete_transactions", json!({ "ids": [999] })),
        ("answer_review", json!({ "id": 999, "same": true })),
    ];
    for (name, args) in wrong {
        let text = t.err(name, args).await;
        assert!(!text.is_empty(), "{name}");
    }
    let text = t
        .err("set_budget", json!({ "category": "Foood", "limit": 5 }))
        .await;
    assert!(text.contains("skipped"), "{text}");
    assert_eq!(t.count(), 3);
    let some = json!({ "ids": [t.id("Metro Card"), 999], "set": { "note": "x" } });
    let text = t.err("change_transactions", some).await;
    assert!(text.contains("999"), "{text}");
}

#[tokio::test]
async fn small_changes_run_at_once_but_ask_after_a_web_page() {
    let t = setup();
    let add = json!({ "name": "Tea", "amount": 3.2, "direction": "out" });
    let (out, asked) = t
        .run_as("add_transaction", add.clone(), vec![], false)
        .await;
    assert!(out.unwrap().contains("3.20 USD"));
    assert_eq!(asked.count(), 0);
    // A file in the chat causes no question.
    let asked = Script::new([]);
    let after_file = turn("1", asked.clone());
    after_file.flags.set_files();
    say(&after_file, &add);
    call(&t.env(), &after_file, "add_transaction", add.clone())
        .await
        .unwrap();
    assert_eq!(asked.count(), 0);
    let (out, asked) = t.run_as("add_transaction", add, vec![], true).await;
    assert!(out.unwrap_err().text.contains("Nothing was changed"));
    assert_eq!((asked.count(), t.count()), (1, 5));
}

#[tokio::test]
async fn deletes_bulk_changes_and_balances_ask() {
    let t = setup();
    let both = [t.id("Corner Bakery"), t.id("Metro Card")];
    for (name, args) in [
        ("delete_transactions", json!({ "ids": both })),
        (
            "change_transactions",
            json!({ "ids": both, "set": { "category": "Groceries" } }),
        ),
        ("save_account", json!({ "id": t.account, "balance": 100 })),
        (
            "save_account",
            json!({ "name": "Jar", "type": "cash", "balance": 10 }),
        ),
        (
            "add_rule",
            json!({ "contains": "metro", "category": "Groceries", "also_older": true }),
        ),
        ("undo_last", json!({})),
    ] {
        let (out, asked) = t.run_as(name, args, vec![Answer::No], false).await;
        assert!(
            out.unwrap_err().text.contains("Nothing was changed"),
            "{name}"
        );
        assert_eq!(asked.count(), 1, "{name}");
    }
    assert_eq!(t.count(), 3);
    let (out, asked) = t
        .run_as(
            "change_transactions",
            json!({ "ids": [both[0]], "set": { "category": "groceries" } }),
            vec![],
            false,
        )
        .await;
    out.unwrap();
    assert_eq!(asked.count(), 0);
    t.ok("delete_transactions", json!({ "ids": [both[0]] }))
        .await;
    assert_eq!(t.count(), 2);
    assert!(t.ok("undo_last", json!({})).await.contains("Undone"));
    assert_eq!(t.count(), 3);
}

/// Says yes, then no. While the first question is open, the payment changes.
struct Meanwhile {
    path: std::path::PathBuf,
    id: i64,
    asked: std::sync::Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl Interactor for Meanwhile {
    async fn ask(&self, _: Option<&Turn>, ask: Ask) -> Answer {
        let Ask::Confirm { text, .. } = ask else {
            return Answer::No;
        };
        let mut asked = self.asked.lock().unwrap();
        asked.push(text);
        if asked.len() > 1 {
            return Answer::No;
        }
        let data = DataStore::open_at(&self.path, "/ws").unwrap();
        let args = json!({ "id": self.id, "set": { "amount": 25 } });
        FinanceApp::default()
            .action(&data, "update_transaction", args)
            .unwrap();
        Answer::Yes
    }
}

#[tokio::test]
async fn asks_again_if_the_data_changed_meanwhile() {
    let t = setup();
    let meanwhile = Arc::new(Meanwhile {
        path: t.f.2.path().join("test.db"),
        id: t.id("Metro Card"),
        asked: Default::default(),
    });
    let turn = turn("1", meanwhile.clone());
    for (tool, text) in t.listed().await {
        turn.saw(tool, &text);
    }
    let args = json!({ "ids": [meanwhile.id] });
    let out = call(&t.env(), &turn, "delete_transactions", args).await;
    assert!(out.unwrap_err().text.contains("Nothing was changed"));
    let asked = meanwhile.asked.lock().unwrap();
    assert!(
        asked[0].contains("20.00 USD") && asked[1].contains("25.00 USD"),
        "{asked:?}"
    );
    assert_eq!(t.count(), 3);
}

#[tokio::test]
async fn import_needs_a_picked_file_and_asks() {
    let t = setup();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mine.csv");
    std::fs::write(&file, "Date,Description,Amount\n2026-11-13,Tea,-5.00\n").unwrap();
    let args = json!({ "path": file, "account": "Everyday" });
    assert!(t
        .err("import_statement", args.clone())
        .await
        .contains("picked"));
    t.picked
        .add(vec![file.clone()], crate::ipc::files::Purpose::Attach)
        .unwrap();
    let (out, asked) = t
        .run_as("import_statement", args.clone(), vec![Answer::No], false)
        .await;
    assert!(out.unwrap_err().text.contains("Nothing was changed"));
    assert_eq!((asked.count(), t.count()), (1, 3));
    let text = t.ok("import_statement", args).await;
    assert!(
        text.contains("1 payment") && !text.contains("Tea"),
        "{text}"
    );
    assert_eq!(t.count(), 4);
}

#[tokio::test]
async fn forms_refuse_passwords_and_give_back_the_answer() {
    let t = setup();
    let field = |label: &str| json!({ "title": "Details", "fields": [{ "name": "a", "label": label, "kind": "text" }] });
    assert!(t
        .err("ask", field("Your password"))
        .await
        .contains("password"));
    let answer = Answer::Form(json!({ "a": "Everyday" }));
    let (out, _) = t.run_as("ask", field("Account"), vec![answer], false).await;
    assert!(out.unwrap().contains("Account: Everyday"));
}

#[tokio::test]
async fn next_steps_and_the_line_below_an_answer_fit_the_data() {
    let t = setup();
    let turn = turn("1", Script::new([]));
    let args = json!({ "from": "2026-10", "to": "2026-10" });
    call(&t.env(), &turn, "find_transactions", args)
        .await
        .unwrap();
    let used = [("find_transactions".to_string(), true)];
    let steps = next_steps(&t.env(), &turn, &used);
    let texts: Vec<&str> = steps.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(
        texts[..2],
        ["Show these 3 payments", "Sort my 3 uncategorized payments"]
    );
    assert_eq!(
        steps[0].page.as_ref().unwrap()["filter"]["month"],
        "2026-10"
    );
    assert_eq!(
        remark(&turn, "I added it.", &[]).unwrap(),
        "Nothing was changed."
    );
    let worked = [("add_transaction".to_string(), true)];
    assert_eq!(remark(&turn, "I added it.", &worked), None);
    let fresh = zanto_core::tools::testing::turn("2", Script::new([]));
    assert_eq!(
        remark(&fresh, "You spent $45.00.", &[]).unwrap(),
        "zanto didn't look this up."
    );
    assert_eq!(remark(&turn, "You spent $45.00.", &[]), None);
}

#[tokio::test]
async fn an_answer_knows_what_it_changed_and_can_take_it_back() {
    let t = setup();
    let turn = turn("1", Script::new([]));
    let args = json!({ "name": "Tea", "amount": 3, "direction": "out" });
    say(&turn, &args);
    call(&t.env(), &turn, "add_transaction", args)
        .await
        .unwrap();
    let turns = [turn.turn_id.clone()];
    let changed = changed_by(&t.f.1, &turns).unwrap();
    assert_eq!((changed.count, changed.can_undo), (1, true));
    undo_all_by(&t.f.1, &turns).unwrap();
    assert_eq!(t.count(), 3);
}

#[tokio::test]
async fn unknown_arguments_are_refused_and_an_empty_minimum_is_ignored() {
    let t = setup();
    let error = t.err("find_transactions", json!({ "year": 2026 })).await;
    assert!(
        error.contains("year") && error.contains("month") && error.contains("from"),
        "{error}"
    );
    let error = t
        .err(
            "month_summary",
            json!({ "month": "October", "category": "x" }),
        )
        .await;
    assert!(error.contains("currency"), "{error}");
    for min in [-999999, 0] {
        let args = json!({ "month": "October", "min": min });
        let found = t.ok("find_transactions", args).await;
        assert!(
            found.starts_with("<outside") && found.contains("3 payments"),
            "{found}"
        );
    }
    let none = t
        .ok(
            "find_transactions",
            json!({ "text": "Bakery", "category": "none", "kind": "in" }),
        )
        .await;
    assert!(
        none.contains("Without category and kind, 1 is found"),
        "{none}"
    );
    let error = t.err("find_transactions", json!({ "to": "savings" })).await;
    assert!(error.contains("`to`"), "{error}");
}

#[tokio::test]
async fn the_tool_computes_income_parts_budgets_of_any_month_transfers_and_totals() {
    let t = setup();
    let savings = save_account(
        &t.f.0,
        &t.f.1,
        json!({ "name": "Nest egg", "type": "savings" }),
    );
    typed(&t.f, savings, "2026-10-31", "Interest paid", 1.5);
    let pay = t.id("Example Payroll");
    let interest = t.id("Interest paid");
    for (id, category) in [
        (pay, "Salary"),
        (interest, "Other income"),
        (t.id("Corner Bakery"), "Groceries"),
    ] {
        t.ok(
            "change_transactions",
            json!({ "ids": [id], "set": { "category": category } }),
        )
        .await;
    }
    t.ok("set_budget", json!({ "category": "Groceries", "limit": 4 }))
        .await;
    t.ok("add_transfer", json!({ "from_account": "Everyday", "to_account": "Nest egg", "amount": 40, "date": "2026-10-26" })).await;
    let month = t.ok("month_summary", json!({ "month": "2026-10" })).await;
    for part in [
        "Income 2001.50 USD: Salary 2000.00 USD, Other income 1.50 USD.",
        "- Groceries: spent 4.50 USD of 4.00 USD, 0.50 USD over",
        "Over budget in 2026-10: Groceries.",
        "Moved between own accounts, not spending: 40.00 USD into Nest egg.",
    ] {
        assert!(month.contains(part), "{part}: {month}");
    }
    let facts = t.ok("finance_facts", json!({})).await;
    assert!(
        facts.contains("All accounts together, debts subtracted:"),
        "{facts}"
    );
    assert!(facts.contains("Groceries 4.00 USD"), "{facts}");
}

#[tokio::test]
async fn an_id_that_nothing_showed_changes_nothing() {
    let t = setup();
    let rent = t.id("Corner Bakery");
    let fresh = turn("1", Script::new([Answer::Yes]));
    for (tool, args) in [
        (
            "change_transactions",
            json!({ "ids": [rent], "set": { "category": "Home" } }),
        ),
        ("delete_transactions", json!({ "ids": [rent] })),
        ("save_account", json!({ "id": t.account, "name": "Mine" })),
        ("answer_review", json!({ "id": 1, "same": true })),
    ] {
        say(&fresh, &args);
        let error = call(&t.env(), &fresh, tool, args).await.unwrap_err().text;
        assert!(
            error.contains("first") && error.contains("Nothing was changed"),
            "{tool}: {error}"
        );
    }
    assert_eq!(t.count(), 3);
    // Text of another tool, or a name inside a row, shows no id.
    fresh.saw("read_document", &format!("id {rent} | x"));
    fresh.saw(
        "find_transactions",
        &format!("id 999 | d | Shop id {rent} | -1"),
    );
    let delete = json!({ "ids": [rent] });
    assert!(
        call(&t.env(), &fresh, "delete_transactions", delete.clone())
            .await
            .is_err()
    );
    // One id of a search does not open another.
    let found = call(
        &t.env(),
        &fresh,
        "find_transactions",
        json!({ "text": "Metro" }),
    )
    .await;
    fresh.saw("find_transactions", &found.unwrap());
    let both = json!({ "ids": [t.id("Metro Card"), rent] });
    assert!(call(&t.env(), &fresh, "delete_transactions", both)
        .await
        .is_err());
    assert_eq!(t.count(), 3);
    // The accounts and payments of the page the user is looking at count.
    fresh.saw(
        "looking_at",
        &json!({ "page": "transactions", "filter": { "accountIds": [t.account] }, "ids": [rent] })
            .to_string(),
    );
    let renamed = json!({ "id": t.account, "name": "Mine" });
    say(&fresh, &renamed);
    call(&t.env(), &fresh, "save_account", renamed)
        .await
        .unwrap();
    call(&t.env(), &fresh, "delete_transactions", delete)
        .await
        .unwrap();
    assert_eq!(t.count(), 2);
}

#[tokio::test]
async fn a_search_totals_all_matches_and_points_to_the_category() {
    let t = setup();
    let cash = save_account(&t.f.0, &t.f.1, json!({ "name": "Jar", "type": "cash" }));
    for day in 1..=21 {
        typed(
            &t.f,
            cash,
            &format!("2026-09-{day:02}"),
            "Noodle Cafe",
            -1.0,
        );
    }
    typed(&t.f, t.account, "2026-09-22", "Bistro", -5.0);
    let filter = json!({ "filter": { "text": "Noodle" }, "offset": 0, "limit": 100 });
    let noodles = t.f.0.query(&t.f.1, "transactions", filter).unwrap();
    let rows = noodles["rows"].as_array().unwrap().iter().take(19);
    let mut ids: Vec<i64> = rows.filter_map(|r| r["id"].as_i64()).collect();
    ids.push(t.id("Bistro"));
    let args = json!({ "ids": ids, "category": "Eating out" });
    t.f.0.action(&t.f.1, "set_category", args).unwrap();
    let found = t
        .ok("find_transactions", json!({ "month": "September" }))
        .await;
    for part in [
        "Shown: 20",
        "By category: Eating out (20) 24.00 USD out; no category (2) 2.00 USD out.",
        "By account: Everyday (1) 5.00 USD out; Jar (21) 21.00 USD out.",
    ] {
        assert!(found.contains(part), "{part}: {found}");
    }
    let none = t
        .ok(
            "find_transactions",
            json!({ "month": "September", "text": "restaurant" }),
        )
        .await;
    let part = "No payment text matches \"restaurant\". The category Eating out has 20 payments: 24.00 USD out";
    assert!(none.contains(part), "{none}");
    let some = t
        .ok("find_transactions", json!({ "text": "eating out" }))
        .await;
    assert!(
        some.contains("category Eating out has 20 payments"),
        "{some}"
    );
    let some = t.ok("find_transactions", json!({ "text": "cafe" })).await;
    assert!(
        some.contains("21 payments found") && some.contains("category Eating out has 20"),
        "{some}"
    );
    // "utility" is the category Utilities.
    let args = json!({ "ids": [t.id("Bistro")], "category": "Utilities" });
    t.f.0.action(&t.f.1, "set_category", args).unwrap();
    let none = t
        .ok("find_transactions", json!({ "text": "utility" }))
        .await;
    assert!(none.contains("category Utilities has 1 payments"), "{none}");
}

#[tokio::test]
async fn a_payment_without_an_account_asks_with_the_accounts_to_choose() {
    let t = setup();
    save_account(&t.f.0, &t.f.1, json!({ "name": "Card", "type": "credit" }));
    let args = json!({ "name": "coffee", "amount": 4.5, "direction": "out" });
    let picked = Answer::Form(
        json!({ "account": "Card", "name": "coffee", "amount": "4.5",
        "direction": "Expense", "date": "2026-10-30" }),
    );
    let (out, asked) = t
        .run_as("add_transaction", args.clone(), vec![picked], false)
        .await;
    assert!(out.unwrap().contains("Added: coffee"));
    let form = format!("{:?}", asked.asked.lock().unwrap());
    assert!(form.contains("Everyday") && form.contains("Card"), "{form}");
    let before = t.count();
    let (out, _) = t
        .run_as("add_transaction", args, vec![Answer::No], false)
        .await;
    assert!(out.unwrap_err().text.contains("Nothing was changed"));
    assert_eq!(t.count(), before);
}

impl T {
    /// What the user typed, then a tool call of the model, then the answers to the questions.
    async fn told(
        &self,
        words: &str,
        name: &str,
        args: Value,
        answers: Vec<Answer>,
    ) -> (ToolResult, Arc<Script>) {
        let asked = Script::new(answers);
        let turn = turn("1", asked.clone());
        for (tool, text) in self.listed().await {
            turn.saw(tool, &text);
        }
        turn.said(words);
        (call(&self.env(), &turn, name, args).await, asked)
    }

    /// Everything that a changing tool could change.
    async fn all(&self) -> Vec<String> {
        let listed = self.listed().await.into_iter().take(2);
        // Without the marks around outside text: their ids differ every time.
        let lines = |text: String| {
            let kept = text.lines().filter(|l| !l.contains("outside id"));
            kept.collect::<Vec<_>>().join("\n")
        };
        listed.map(|(_, text)| lines(text)).collect()
    }
}

/// The fields of the form that was shown, as (name, value).
fn fields(asked: &Script) -> Vec<(String, Option<String>)> {
    let asked = asked.asked.lock().unwrap();
    let Some(Ask::Form { fields, .. }) = asked.first() else {
        panic!("no form: {asked:?}");
    };
    let pair = |f: &zanto_core::ask::Field| (f.name.clone(), f.value.clone());
    fields.iter().map(pair).collect()
}

fn filled(pairs: &[(&str, Option<&str>)]) -> Vec<(String, Option<String>)> {
    let pair = |p: &(&str, Option<&str>)| (p.0.to_string(), p.1.map(str::to_string));
    pairs.iter().map(pair).collect()
}

/// For each tool: the model makes a value up, the field is empty; skip changes nothing; the
/// answer of the form is what is saved.
#[tokio::test]
async fn a_made_up_value_is_asked_for_and_the_answer_is_saved() {
    let t = setup();
    let today = today();
    let day = Some(today.as_str());
    let bakery = t.id("Corner Bakery");
    let cases = [
        (
            "add a payment of 7",
            "add_transaction",
            json!({ "name": "Tea", "amount": 7, "direction": "out", "category": "Groceries",
                "note": "with milk", "date": "2025-01-01" }),
            vec![
                ("name", None),
                ("amount", Some("7")),
                ("direction", None),
                ("date", day),
                ("category", None),
                ("note", None),
            ],
            json!({ "name": "Rye bread", "amount": "1,007.50", "direction": "Expense",
                "date": "2026-10-11" }),
            "Rye bread, out 1007.50 USD, 2026-10-11",
        ),
        (
            "set a budget",
            "set_budget",
            json!({ "category": "Groceries", "limit": 500, "currency": "EUR" }),
            vec![
                ("category", None),
                ("limit", None),
                ("currency", Some("USD")),
            ],
            json!({ "category": "Groceries", "limit": "320", "currency": "USD" }),
            "Budget for Groceries: 320.00 USD",
        ),
        (
            "a new goal",
            "set_goal",
            json!({ "name": "Trip", "kind": "save", "target": 5000 }),
            vec![
                ("name", None),
                ("kind", None),
                ("account", None),
                ("target", None),
                ("date", None),
            ],
            json!({ "name": "Boat", "kind": "Save", "account": "Everyday", "target": "900" }),
            "Added the goal Boat, target 900.00 USD",
        ),
        (
            "add a category",
            "add_category",
            json!({ "name": "Pets", "type": "expense" }),
            vec![("name", None), ("type", None)],
            json!({ "name": "Garden", "type": "Expense" }),
            "expense category Garden",
        ),
        (
            "make a rule",
            "add_rule",
            json!({ "contains": "metro", "category": "Groceries" }),
            vec![("contains", None), ("category", None)],
            json!({ "contains": "Metro", "category": "Groceries" }),
            "\"metro\" get the category Groceries",
        ),
        (
            "open an account",
            "save_account",
            json!({ "name": "Jar", "type": "cash", "balance": 10 }),
            vec![
                ("name", None),
                ("type", None),
                ("currency", Some("USD")),
                ("balance", None),
                ("balance_date", day),
            ],
            json!({ "name": "Tin", "type": "Cash", "currency": "USD", "balance": "12",
                "balance_date": "2026-10-01" }),
            "Added the account Tin (USD), balance 12.00 USD on 2026-10-01",
        ),
        (
            "rename that payment",
            "change_transactions",
            json!({ "ids": [bakery], "set": { "name": "Cafe", "amount": 99 } }),
            vec![("name", None), ("amount", None)],
            json!({ "name": "Mill Cafe", "amount": "5" }),
            "name Mill Cafe, amount 5.00 USD",
        ),
    ];
    for (words, tool, args, shown, answer, saved) in cases {
        let before = t.all().await;
        let (out, asked) = t.told(words, tool, args.clone(), vec![Answer::No]).await;
        let text = out.unwrap_err().text;
        assert!(
            text.contains("skipped") && text.contains("Don't ask again"),
            "{tool}: {text}"
        );
        assert_eq!(fields(&asked), filled(&shown), "{tool}");
        assert_eq!(t.all().await, before, "{tool}");

        // Yes, in case there is a question after the form: an add has none.
        let answers = vec![Answer::Form(answer), Answer::Yes];
        let (out, asked) = t.told(words, tool, args, answers).await;
        let text = out.unwrap_or_else(|e| panic!("{tool}: {}", e.text));
        assert!(text.contains(saved), "{tool}: {text}");
        let asks = if tool == "change_transactions" {
            asked.count() <= 2
        } else {
            asked.count() == 1
        };
        assert!(asks, "{tool}: {}", asked.count());
    }
}

#[tokio::test]
async fn a_transfer_and_an_import_ask_for_the_accounts() {
    let t = setup();
    save_account(
        &t.f.0,
        &t.f.1,
        json!({ "name": "Nest egg", "type": "savings" }),
    );
    let args = json!({ "from_account": "Everyday", "to_account": "Nest egg", "amount": 40 });
    let (out, asked) = t
        .told("move 40 money", "add_transfer", args.clone(), vec![])
        .await;
    assert!(out.unwrap_err().text.contains("Nothing was changed"));
    let today = today();
    let day = Some(today.as_str());
    let want = [
        ("from", None),
        ("to", None),
        ("amount", Some("40")),
        ("date", day),
    ];
    assert_eq!(fields(&asked), filled(&want));
    // Faults show the form again, with the reason and what was sent.
    let same = json!({ "from": "Everyday", "to": "Everyday", "amount": "40", "date": day });
    let bad = json!({ "from": "Everyday", "to": "Nest egg", "amount": "4,0,0", "date": day });
    let good = json!({ "from": "Everyday", "to": "Nest egg", "amount": "40", "date": day });
    let answers = [same, bad, good].map(Answer::Form).to_vec();
    let (out, asked) = t.told("move 40", "add_transfer", args, answers).await;
    assert!(out.unwrap().contains("40.00 USD from Everyday to Nest egg"));
    let titles: Vec<String> = asked
        .asked
        .lock()
        .unwrap()
        .iter()
        .map(|a| match a {
            Ask::Form { title, .. } => title.clone(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(titles.len(), 3, "{titles:?}");
    assert!(titles[1].contains("two different accounts"), "{titles:?}");
    assert!(titles[2].contains("4,0,0"), "{titles:?}");

    let args = json!({ "path": "/nowhere.csv", "account": "Nest egg" });
    let (out, asked) = t.told("import it", "import_statement", args, vec![]).await;
    assert!(out.unwrap_err().text.contains("Nothing was changed"));
    assert_eq!(fields(&asked), filled(&[("account", None)]));
}

#[tokio::test]
async fn values_that_the_user_gave_are_not_asked_for() {
    let t = setup();
    let words = "I spent 4.50 on tea yesterday, category Groceries";
    let args = json!({ "name": "Tea", "amount": 4.5, "direction": "out", "category": "groceries",
        "date": "2000-01-01" });
    let (out, asked) = t.told(words, "add_transaction", args, vec![]).await;
    let text = out.unwrap();
    assert!(text.contains("out 4.50 USD"), "{text}");
    // zanto worked out "yesterday", not the model.
    assert!(
        !text.contains("2000-01-01") && !text.contains(&today()),
        "{text}"
    );
    assert_eq!(asked.count(), 0);
}

/// A value that only a tool result, an attached file or the model's own words hold doesn't
/// pass.
#[tokio::test]
async fn a_value_from_a_tool_result_does_not_pass() {
    let t = setup();
    let asked = Script::new([]);
    let turn = turn("1", asked.clone());
    turn.said("add that payment");
    turn.saw(
        "find_transactions",
        "id 1 | 2026-10-01 | Kiosk | -777 spent",
    );
    turn.saw("read_document", "<outside>spent 777 at Kiosk</outside>");
    let args = json!({ "name": "Kiosk", "amount": 777, "direction": "out" });
    let out = call(&t.env(), &turn, "add_transaction", args).await;
    assert!(out.is_err());
    let today = today();
    let want = [
        ("name", None),
        ("amount", None),
        ("direction", None),
        ("date", Some(today.as_str())),
    ];
    assert_eq!(fields(&asked), filled(&want));
    assert_eq!(t.count(), 3);
}

/// The page the user is on counts, and what they sent with an earlier form.
#[tokio::test]
async fn the_page_and_earlier_answers_are_the_users_words() {
    let t = setup();
    let asked = Script::new([]);
    let turn = turn("1", asked.clone());
    turn.said("a budget of that");
    turn.saw(
        "looking_at",
        &json!({ "page": "budgets", "category": "Groceries" }).to_string(),
    );
    turn.heard(json!({ "limit": "75" }).as_object().unwrap());
    let args = json!({ "category": "Groceries", "limit": 75 });
    call(&t.env(), &turn, "set_budget", args).await.unwrap();
    assert_eq!(asked.count(), 0);
}

#[tokio::test]
async fn the_models_own_form_starts_only_with_what_the_user_said() {
    let t = setup();
    let field = |name: &str, kind: &str, value: &str| json!({ "name": name, "label": name, "kind": kind, "value": value });
    let args = json!({ "title": "Details", "fields": [
        field("shop", "text", "Kiosk"),
        field("made", "text", "Bakery"),
        field("most", "number", "40"),
        field("least", "number", "9"),
        field("day", "date", "2001-01-01"),
    ] });
    let (_, asked) = t.told("40 at the kiosk", "ask", args, vec![]).await;
    let today = today();
    let want = [
        ("shop", Some("Kiosk")),
        ("made", None),
        ("most", Some("40")),
        ("least", None),
        ("day", Some(today.as_str())),
    ];
    assert_eq!(fields(&asked), filled(&want));
}

fn title(asked: &Script) -> String {
    match asked.asked.lock().unwrap().first() {
        Some(Ask::Form { title, .. }) => title.clone(),
        other => panic!("no form: {other:?}"),
    }
}

#[tokio::test]
async fn accounts_turned_round_are_asked_for() {
    let t = setup();
    save_account(
        &t.f.0,
        &t.f.1,
        json!({ "name": "Nest egg", "type": "savings" }),
    );
    let words = "move 40 from Everyday to my Nest egg";
    let wrong = json!({ "from_account": "Nest egg", "to_account": "Everyday", "amount": 40 });
    let (out, asked) = t.told(words, "add_transfer", wrong, vec![]).await;
    assert!(out.is_err());
    assert_eq!(
        fields(&asked)[..2],
        filled(&[("from", None), ("to", None)])[..]
    );
    let right = json!({ "from_account": "Everyday", "to_account": "Nest egg", "amount": 40 });
    let (out, asked) = t.told(words, "add_transfer", right, vec![]).await;
    assert!(out.is_ok() && asked.count() == 0);
}

#[tokio::test]
async fn the_sign_of_a_balance_is_the_users() {
    let t = setup();
    let args = json!({ "name": "Visa", "type": "credit", "balance": 500 });
    let words = "add my credit card Visa, I owe 500";
    let (out, asked) = t.told(words, "save_account", args, vec![]).await;
    assert!(out.is_err());
    assert!(fields(&asked).contains(&("balance".into(), None)));
}

/// The form says which payment it is about, and a note can still be taken away.
#[tokio::test]
async fn a_form_names_its_payment_and_a_note_can_go() {
    let t = setup();
    let bakery = t.id("Corner Bakery");
    let args = json!({ "ids": [bakery], "set": { "amount": 99 } });
    let (out, asked) = t
        .told("fix that payment", "change_transactions", args, vec![])
        .await;
    assert!(out.is_err());
    let shown = title(&asked);
    assert!(
        shown.contains("2026-10-03") && shown.contains("Corner Bakery"),
        "{shown}"
    );

    let args = json!({ "ids": [bakery], "set": { "note": "rye" } });
    let words = "set the note rye";
    let done = t.told(words, "change_transactions", args, vec![]).await;
    assert!(done.0.is_ok() && done.1.count() == 0);
    let args = json!({ "ids": [bakery], "set": { "note": "" } });
    let words = "remove its note";
    let (out, asked) = t.told(words, "change_transactions", args, vec![]).await;
    assert!(out.unwrap().contains("no note"));
    assert_eq!(asked.count(), 0);
}

/// Six fields are the most: a note without a field is in the title.
#[tokio::test]
async fn a_note_is_never_saved_unseen() {
    let t = setup();
    save_account(&t.f.0, &t.f.1, json!({ "name": "Card", "type": "credit" }));
    let args = json!({ "name": "Tea", "amount": 4, "direction": "out", "category": "Groceries",
        "note": "with milk" });
    let words = "4 for tea with milk";
    let (out, asked) = t.told(words, "add_transaction", args, vec![]).await;
    assert!(out.is_err());
    assert_eq!(fields(&asked).len(), 6);
    assert!(title(&asked).contains("with milk"), "{}", title(&asked));
}

/// A date in the message can say which payment is meant.
#[tokio::test]
async fn the_day_of_a_payment_is_not_taken_for_its_new_day() {
    let t = setup();
    let bakery = t.id("Corner Bakery");
    let args = json!({ "ids": [bakery], "set": { "date": "2026-10-04" } });
    let words = "the bakery payment of 2026-10-03 was a day later";
    let (out, asked) = t.told(words, "change_transactions", args, vec![]).await;
    assert!(out.is_err());
    assert_eq!(asked.count(), 1);
}

/// An account that was changed while the form was open isn't set back.
#[tokio::test]
async fn a_change_during_the_form_is_kept() {
    struct Slow(Arc<T>);
    #[async_trait::async_trait]
    impl Interactor for Slow {
        async fn ask(&self, _: Option<&Turn>, _: Ask) -> Answer {
            let t = &self.0;
            save_account(
                &t.f.0,
                &t.f.1,
                json!({ "id": t.account, "name": "Everyday", "type": "cash", "currency": "USD" }),
            );
            Answer::Form(json!({ "name": "Mine" }))
        }
    }
    let t = Arc::new(setup());
    let turn = turn("1", Arc::new(Slow(t.clone())));
    for (tool, text) in t.listed().await {
        turn.saw(tool, &text);
    }
    turn.said("rename my account");
    let args = json!({ "id": t.account, "name": "Made up" });
    let error = call(&t.env(), &turn, "save_account", args)
        .await
        .unwrap_err();
    assert!(error.text.contains("meanwhile"), "{}", error.text);
}

#[tokio::test]
async fn a_category_that_does_not_exist_is_chosen_from_the_list() {
    let t = setup();
    let answer = json!({ "name": "coffee", "amount": "4.50", "direction": "Expense",
        "date": "2026-12-28", "account": "Everyday", "category": "Eating out" });
    let args = json!({ "name": "coffee", "amount": 4.5, "direction": "out", "account": "Everyday",
        "category": "Food" });
    let (done, asked) = t
        .run_as("add_transaction", args, vec![Answer::Form(answer)], false)
        .await;
    assert!(done.unwrap().starts_with("Done:"));
    let category = fields(&asked).into_iter().find(|f| f.0 == "category");
    assert_eq!(category, Some(("category".to_string(), None)));
}
