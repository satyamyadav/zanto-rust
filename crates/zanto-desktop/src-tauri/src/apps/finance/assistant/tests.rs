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

/// A typed payment that a checked statement doesn't have: there is nothing to make one of.
#[tokio::test]
async fn a_typed_payment_without_a_row_is_kept_or_deleted_not_merged() {
    let t = setup();
    let file = "Opening balance,100.00\nDate,Description,Debit,Credit,Balance\n\
                2026-10-01,Fee,1.00,,99.00\n2026-10-30,Fee,1.00,,98.00\n";
    crate::apps::finance::tests::import(&t.f.1, t.account, file, json!({}));
    let listed = t.ok("list_reviews", json!({})).await;
    assert!(
        listed.contains("typed, not in the statement") && !listed.contains("AND"),
        "{listed}"
    );
    let open = crate::apps::finance::matching::tests::reviews(&t.f);
    let id = open[0]["id"].clone();
    let error = t
        .err("answer_review", json!({ "id": id, "same": true }))
        .await;
    assert!(error.contains("delete the payment"), "{error}");
    assert_eq!(t.count(), 5);
    t.ok("answer_review", json!({ "id": id, "same": false }))
        .await;
    let left = crate::apps::finance::matching::tests::reviews(&t.f);
    assert_eq!((left.len(), t.count()), (open.len() - 1, 5));
}

/// What the yes/no card asks for `answer_review`, for each kind of question and both answers.
#[tokio::test]
async fn each_answer_to_a_question_is_asked_in_a_sentence() {
    let file = "Opening balance,100.00\nDate,Description,Debit,Credit,Balance\n\
                2026-10-01,Fee,1.00,,99.00\n2026-10-30,Fee,1.00,,98.00\n";
    let import = crate::apps::finance::tests::import;
    let reviews = crate::apps::finance::matching::tests::reviews;
    for (case, same, question) in [
        ("missing", false, "Keep the payment you typed?"),
        (
            "statement",
            true,
            "Count these as one payment, with the statement's amount and date?",
        ),
        ("statement", false, "Keep both, as two different payments?"),
        ("near", true, "Count these as one payment?"),
        ("near", false, "Keep both, as two different payments?"),
        ("transfer", true, "Mark these two as a transfer?"),
        ("transfer", false, "Mark these two as not a transfer?"),
    ] {
        let t = setup();
        if case == "transfer" {
            let cash = save_account(&t.f.0, &t.f.1, json!({ "name": "Cash", "type": "cash" }));
            typed(&t.f, t.account, "2026-10-15", "Out", -30.0);
            typed(&t.f, cash, "2026-10-15", "In", 30.0);
        } else {
            match case {
                "statement" => typed(&t.f, t.account, "2026-10-20", "Fee", -1.0),
                "near" => typed(&t.f, t.account, "2026-10-29", "Fee", -1.0),
                _ => Value::Null,
            };
            import(&t.f.1, t.account, file, json!({}));
        }
        let open = reviews(&t.f);
        let found = open.iter().find(|m| m["reason"] == case).unwrap();
        let args = json!({ "id": found["id"], "same": same });
        let (out, asked) = t
            .run_as("answer_review", args, vec![Answer::No], false)
            .await;
        assert!(out.is_err() || asked.count() == 1, "{case} {same}");
        let shown = format!("{:?}", asked.asked.lock().unwrap());
        assert!(shown.contains(&format!("{question}\\n")), "{case}: {shown}");
    }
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
async fn answers_that_run_beside_each_other_keep_their_own_search() {
    let t = setup();
    let turns = [turn("1", Script::new([])), turn("2", Script::new([]))];
    let searches = [json!({ "month": "2026-10" }), json!({ "text": "Bakery" })];
    for (turn, args) in turns.iter().zip(searches) {
        call(&t.env(), turn, "find_transactions", args)
            .await
            .unwrap();
    }
    let used = [("find_transactions".to_string(), true)];
    let first = |turn| next_steps(&t.env(), turn, &used).swap_remove(0).text;
    assert_eq!(first(&turns[0]), "Show these 3 payments");
    assert_eq!(first(&turns[1]), "Show these 1 payment");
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
        self.told_after(&[], words, name, args, answers).await
    }

    /// As `told`, after these earlier messages of the chat.
    async fn told_after(
        &self,
        earlier: &[&str],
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
        for message in earlier {
            turn.said(message);
        }
        turn.said(words);
        (call(&self.env(), &turn, name, args).await, asked)
    }

    /// Everything that a changing tool could change: the finance tables as they are stored.
    fn all(&self) -> Vec<String> {
        let tables = sql(&self.f.1, |c| {
            let names = "SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'fin\\_%' ESCAPE '\\' ORDER BY name";
            let names: Vec<String> = c
                .prepare(names)?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            let mut out = Vec::new();
            for name in names {
                let mut all = c.prepare(&format!("SELECT * FROM {name} ORDER BY rowid"))?;
                let columns = all.column_count();
                let mut rows = all.query([])?;
                while let Some(row) = rows.next()? {
                    let values = (0..columns).map(|i| row.get::<_, rusqlite::types::Value>(i));
                    let values = values.collect::<Result<Vec<_>, _>>()?;
                    out.push(format!("{name} {values:?}"));
                }
            }
            Ok(out)
        });
        tables.unwrap()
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
        let before = t.all();
        let (out, asked) = t.told(words, tool, args.clone(), vec![Answer::No]).await;
        let text = out.unwrap_err().text;
        assert!(
            text.contains("skipped") && text.contains("Don't ask again"),
            "{tool}: {text}"
        );
        assert_eq!(fields(&asked), filled(&shown), "{tool}");
        assert_eq!(t.all(), before, "{tool}");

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
    let answers = vec![Answer::Yes];
    let (out, asked) = t.told(words, "change_transactions", args, answers).await;
    assert!(out.unwrap().contains("no note"));
    assert!(confirmed(&asked).contains("no note"));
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

/// The text of the only question, a yes/no card.
fn confirmed(asked: &Script) -> String {
    match asked.asked.lock().unwrap().as_slice() {
        [Ask::Confirm { text, .. }] => text.clone(),
        other => panic!("not one yes/no card: {other:?}"),
    }
}

impl T {
    /// One call that asks with the yes/no card: "No" changes nothing, "Yes" saves.
    async fn carded(&self, words: &str, args: Value, names: &str) {
        let before = self.all();
        let tool = "change_transactions";
        let (out, asked) = self.told(words, tool, args.clone(), vec![Answer::No]).await;
        assert!(out.unwrap_err().text.contains("Nothing was changed"));
        assert!(confirmed(&asked).contains(names), "{}", confirmed(&asked));
        assert_eq!(self.all(), before, "{words}");
        let (out, asked) = self.told(words, tool, args, vec![Answer::Yes]).await;
        out.unwrap();
        assert!(confirmed(&asked).contains(names));
        assert_ne!(self.all(), before, "{words}");
    }
}

#[tokio::test]
async fn leaving_a_payment_out_always_asks() {
    let t = setup();
    let ids = [t.id("Corner Bakery")];
    let args = json!({ "ids": ids, "set": { "excluded": true } });
    t.carded("hello", args, "not counted").await;
    let args = json!({ "ids": ids, "set": { "excluded": false } });
    t.carded("hello", args, "counted again").await;
}

#[tokio::test]
async fn clearing_a_note_or_a_category_always_asks() {
    let t = setup();
    let ids = [t.id("Corner Bakery")];
    let args = json!({ "ids": ids, "set": { "note": "june", "category": "Groceries" } });
    let (out, _) = t
        .told(
            "set the note june, category Groceries",
            "change_transactions",
            args,
            vec![],
        )
        .await;
    out.unwrap();
    let args = json!({ "ids": ids, "set": { "note": "", "name": "Salary" } });
    t.carded("keep the note, rename it to Salary", args, "no note")
        .await;
    let args = json!({ "ids": ids, "set": { "category": "none", "name": "Cafe" } });
    let words = "show payments with no category. rename it to Cafe";
    t.carded(words, args, "no category").await;
}

#[tokio::test]
async fn a_form_does_not_replace_the_card() {
    let t = setup();
    let ids = [t.id("Corner Bakery")];
    for (set, names) in [
        (json!({ "name": "Cafe", "excluded": true }), "not counted"),
        (json!({ "name": "Cafe", "note": "" }), "no note"),
        (json!({ "name": "Cafe", "category": "None" }), "no category"),
    ] {
        let before = t.all();
        let args = json!({ "ids": ids, "set": set });
        let answers = vec![Answer::Form(json!({ "name": "Mill" })), Answer::No];
        let (out, asked) = t
            .told("rename it", "change_transactions", args, answers)
            .await;
        assert!(out.is_err());
        assert_eq!(fields(&asked), filled(&[("name", None)]));
        let card = format!("{:?}", asked.asked.lock().unwrap()[1]);
        assert!(
            card.starts_with("Confirm") && card.contains(names),
            "{card}"
        );
        assert_eq!(t.all(), before, "{names}");
    }
    // "None" that the user picked in the form needs no second question.
    let args = json!({ "ids": ids, "set": { "category": "Groceries" } });
    let answers = vec![Answer::Form(json!({ "category": "None" }))];
    let (out, asked) = t
        .told("change it", "change_transactions", args, answers)
        .await;
    out.unwrap();
    assert_eq!(asked.count(), 1);
}

#[tokio::test]
async fn an_unreadable_day_is_asked_for() {
    let t = setup();
    for words in ["spent 6 on tea 12-03", "spent 6 on tea, 3rd"] {
        let args = json!({ "name": "tea", "amount": 6, "direction": "out" });
        let (out, asked) = t.told(words, "add_transaction", args, vec![]).await;
        assert!(out.is_err(), "{words}");
        assert!(fields(&asked).contains(&("date".into(), None)), "{words}");
    }
    assert_eq!(t.count(), 3);
}

#[tokio::test]
async fn an_amount_below_zero_is_refused() {
    let t = setup();
    save_account(
        &t.f.0,
        &t.f.1,
        json!({ "name": "Nest egg", "type": "savings" }),
    );
    let today = today();
    let cases = [
        (
            "add_transaction",
            json!({ "name": "Tea", "direction": "out" }),
            json!({ "account": "Everyday", "name": "Tea", "direction": "Expense", "date": today }),
            "amount",
        ),
        (
            "add_transfer",
            json!({ "from_account": "Everyday", "to_account": "Nest egg" }),
            json!({ "from": "Everyday", "to": "Nest egg", "date": today }),
            "amount",
        ),
        (
            "set_budget",
            json!({ "category": "Groceries" }),
            json!({ "category": "Groceries", "currency": "USD" }),
            "limit",
        ),
        (
            "change_transactions",
            json!({ "ids": [t.id("Metro Card")], "set": { "amount": 77 } }),
            json!({}),
            "amount",
        ),
    ];
    for (tool, args, answer, key) in cases {
        let before = t.all();
        let mut bad = answer;
        bad[key] = json!("-5.00");
        let words = "Tea Everyday Nest egg Groceries: I spent it";
        let answers = vec![Answer::Form(bad)];
        let (out, asked) = t.told(words, tool, args, answers).await;
        assert!(out.is_err(), "{tool}");
        assert_eq!(asked.count(), 2, "{tool}");
        let again = format!("{:?}", asked.asked.lock().unwrap()[1]);
        assert!(again.contains("more than 0"), "{tool}: {again}");
        assert_eq!(t.all(), before, "{tool}");
    }
    // An opening balance may be owed.
    let args = json!({ "name": "Visa", "type": "credit", "balance": -500 });
    let words = "add the credit card Visa with balance -500";
    let (out, _) = t.told(words, "save_account", args, vec![Answer::Yes]).await;
    assert!(out.unwrap().contains("-500.00 USD"));
}

#[tokio::test]
async fn another_currency_than_the_one_used_is_asked_for() {
    let t = setup();
    save_account(
        &t.f.0,
        &t.f.1,
        json!({ "name": "Nest egg", "type": "savings" }),
    );
    let metro = t.id("Metro Card");
    for (words, tool, args, empty) in [
        (
            "change it to 5 euros",
            "change_transactions",
            json!({ "ids": [metro], "set": { "amount": 5 } }),
            "amount",
        ),
        (
            "budget of 300 euros for Groceries",
            "set_budget",
            json!({ "category": "Groceries", "limit": 300 }),
            "limit",
        ),
        (
            "budget of 300 euros for Groceries",
            "set_budget",
            json!({ "category": "Groceries", "limit": 300, "currency": "USD" }),
            "limit",
        ),
        (
            "spent 5 euros on tea from Everyday",
            "add_transaction",
            json!({ "name": "tea", "amount": 5, "direction": "out", "account": "Everyday" }),
            "amount",
        ),
        (
            "move €40 from Everyday to Nest egg",
            "add_transfer",
            json!({ "from_account": "Everyday", "to_account": "Nest egg", "amount": 40 }),
            "amount",
        ),
        (
            "save 900eur in Everyday for Boat",
            "set_goal",
            json!({ "name": "Boat", "kind": "save", "account": "Everyday", "target": 900 }),
            "target",
        ),
    ] {
        let (out, asked) = t.told(words, tool, args, vec![]).await;
        assert!(out.is_err(), "{tool}: {words}");
        assert!(
            fields(&asked).contains(&(empty.into(), None)),
            "{tool}: {words}"
        );
    }
    // The currency that is used may be named.
    let args = json!({ "category": "Groceries", "limit": 300 });
    let words = "budget of $300 for Groceries";
    let (out, asked) = t.told(words, "set_budget", args, vec![]).await;
    assert!(out.is_ok() && asked.count() == 0);
}

/// Made-up values of the tools that the first such test leaves out.
#[tokio::test]
async fn more_made_up_values_are_asked_for() {
    let t = setup();
    save_account(
        &t.f.0,
        &t.f.1,
        json!({ "name": "Nest egg", "type": "savings" }),
    );
    let today = today();
    let day = Some(today.as_str());
    let bakery = t.id("Corner Bakery");
    for (words, tool, args, shown) in [
        (
            "change that payment",
            "change_transactions",
            json!({ "ids": [bakery], "set": { "account": "Nest egg", "category": "Groceries", "note": "milk" } }),
            vec![("account", None), ("category", None), ("note", None)],
        ),
        (
            "move money from Everyday to Nest egg",
            "add_transfer",
            json!({ "from_account": "Everyday", "to_account": "Nest egg", "amount": 40, "date": "2025-01-01" }),
            vec![
                ("from", Some("Everyday")),
                ("to", Some("Nest egg")),
                ("amount", None),
                ("date", day),
            ],
        ),
        (
            "save 900 in Everyday for Boat",
            "set_goal",
            json!({ "name": "Boat", "kind": "save", "account": "Everyday", "target": 900, "target_date": "2030-01-01" }),
            vec![
                ("name", Some("Boat")),
                ("kind", Some("Save")),
                ("account", Some("Everyday")),
                ("target", Some("900")),
                ("date", None),
            ],
        ),
        (
            "change that one",
            "save_account",
            json!({ "id": t.account, "type": "savings" }),
            vec![("type", None)],
        ),
        (
            "change that one",
            "save_account",
            json!({ "id": t.account, "currency": "EUR" }),
            vec![("currency", Some("USD"))],
        ),
    ] {
        let before = t.all();
        let (out, asked) = t.told(words, tool, args, vec![]).await;
        assert!(out.is_err(), "{tool}");
        assert_eq!(fields(&asked), filled(&shown), "{tool}");
        assert_eq!(t.all(), before, "{tool}");
    }
}

#[tokio::test]
async fn an_import_uses_the_account_of_the_form() {
    let t = setup();
    let jar = save_account(&t.f.0, &t.f.1, json!({ "name": "Jar", "type": "savings" }));
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mine.csv");
    std::fs::write(&file, "Date,Description,Amount\n2026-11-13,Tea,-5.00\n").unwrap();
    t.picked
        .add(vec![file.clone()], crate::ipc::files::Purpose::Attach)
        .unwrap();
    let args = json!({ "path": file });
    let before = t.all();
    let (out, asked) = t
        .told("import it", "import_statement", args.clone(), vec![])
        .await;
    assert!(out.unwrap_err().text.contains("skipped"));
    assert_eq!(asked.count(), 1);
    assert_eq!(t.all(), before);
    let answers = vec![Answer::Form(json!({ "account": "Jar" })), Answer::Yes];
    let (out, _) = t.told("import it", "import_statement", args, answers).await;
    assert!(out.unwrap().contains("Imported into Jar"));
    let filter = json!({ "filter": { "accountIds": [jar] }, "offset": 0, "limit": 10 });
    let rows = t.f.0.query(&t.f.1, "transactions", filter).unwrap();
    assert_eq!(rows["total"], 1);
}

#[tokio::test]
async fn all_values_said_gives_no_question() {
    let t = setup();
    for (words, tool, args) in [
        (
            "save 900 in Everyday for Boat",
            "set_goal",
            json!({ "name": "Boat", "kind": "save", "account": "Everyday", "target": 900 }),
        ),
        (
            "open a cash account Jar in USD",
            "save_account",
            json!({ "name": "Jar", "type": "cash", "currency": "USD" }),
        ),
        (
            "add an expense category Pets",
            "add_category",
            json!({ "name": "Pets", "type": "expense" }),
        ),
        (
            "always put metro under Groceries",
            "add_rule",
            json!({ "contains": "metro", "category": "Groceries" }),
        ),
    ] {
        let before = t.all();
        let (out, asked) = t.told(words, tool, args, vec![]).await;
        out.unwrap_or_else(|e| panic!("{tool}: {}", e.text));
        assert_eq!(asked.count(), 0, "{tool}");
        assert_ne!(t.all(), before, "{tool}");
    }
}

/// Stop while the form is open: also an answer that still arrives changes nothing.
#[tokio::test]
async fn stop_changes_nothing() {
    struct Stopping(std::sync::Mutex<Option<zanto_core::chat::Stop>>);
    #[async_trait::async_trait]
    impl Interactor for Stopping {
        async fn ask(&self, _: Option<&Turn>, _: Ask) -> Answer {
            self.0.lock().unwrap().as_ref().unwrap().stop();
            Answer::Form(json!({ "category": "Groceries", "limit": "320", "currency": "USD" }))
        }
    }
    let t = setup();
    let (stop, cancel) = zanto_core::chat::Cancel::new();
    let mut turn = turn("1", Arc::new(Stopping(Some(stop).into())));
    turn.cancel = cancel;
    turn.said("set a budget");
    let before = t.all();
    let error = call(&t.env(), &turn, "set_budget", json!({}))
        .await
        .unwrap_err();
    assert!(error.text.contains("Stopped"), "{}", error.text);
    assert_eq!(t.all(), before);
}

/// An amount counts only from the latest message and the forms of this answer.
#[tokio::test]
async fn an_amount_of_an_earlier_message_is_asked_for() {
    let t = setup();
    save_account(
        &t.f.0,
        &t.f.1,
        json!({ "name": "Nest egg", "type": "savings" }),
    );
    let bakery = t.id("Corner Bakery");
    let coffee =
        json!({ "name": "coffee", "amount": 40, "direction": "out", "account": "Everyday" });
    let number = json!({ "name": "most", "label": "Most", "kind": "number", "value": "40" });
    for (words, tool, args, empty) in [
        (
            "I also paid for coffee",
            "add_transaction",
            coffee.clone(),
            vec!["amount"],
        ),
        ("Cash", "add_transaction", coffee, vec!["amount"]),
        (
            "move it from Everyday to Nest egg",
            "add_transfer",
            json!({ "from_account": "Everyday", "to_account": "Nest egg", "amount": 40, "to_amount": 30 }),
            vec!["amount", "arrives"],
        ),
        (
            "a budget for Groceries",
            "set_budget",
            json!({ "category": "Groceries", "limit": 40 }),
            vec!["limit"],
        ),
        (
            "save in Everyday for Boat",
            "set_goal",
            json!({ "name": "Boat", "kind": "save", "account": "Everyday", "target": 40 }),
            vec!["target"],
        ),
        (
            "open a cash account Jar in USD",
            "save_account",
            json!({ "name": "Jar", "type": "cash", "balance": 40 }),
            vec!["balance"],
        ),
        (
            "change its balance",
            "save_account",
            json!({ "id": t.account, "balance": 40 }),
            vec!["balance"],
        ),
        (
            "fix that payment",
            "change_transactions",
            json!({ "ids": [bakery], "set": { "amount": 40 } }),
            vec!["amount"],
        ),
        (
            "ask me",
            "ask",
            json!({ "title": "Details", "fields": [number] }),
            vec!["most"],
        ),
    ] {
        let before = t.all();
        let earlier = ["I spent 40 on tea, 30 arrives"];
        let (_, asked) = t.told_after(&earlier, words, tool, args, vec![]).await;
        let shown = fields(&asked);
        for name in empty {
            assert!(shown.contains(&(name.into(), None)), "{tool}: {shown:?}");
        }
        assert_eq!(t.all(), before, "{tool}");
    }
}

/// The labels of the form that was shown, as "label: value".
fn labelled(asked: &Script) -> Vec<String> {
    match asked.asked.lock().unwrap().first() {
        Some(Ask::Form { fields, .. }) => fields
            .iter()
            .map(|f| format!("{}: {}", f.label, f.value.as_deref().unwrap_or("")))
            .collect(),
        other => panic!("no form: {other:?}"),
    }
}

#[tokio::test]
async fn yen_and_quid_are_other_currencies() {
    let t = setup();
    save_account(&t.f.0, &t.f.1, json!({ "name": "Cash", "type": "cash" }));
    for words in [
        "I spent ¥500 on tea from Cash",
        "I spent 500 quid on tea from Cash",
    ] {
        let args = json!({ "name": "tea", "amount": 500, "direction": "out", "account": "Cash" });
        let (out, asked) = t.told(words, "add_transaction", args, vec![]).await;
        assert!(out.is_err(), "{words}");
        assert!(labelled(&asked).contains(&"Amount: ".into()), "{words}");
    }
    let args = json!({ "category": "Groceries", "limit": 500 });
    let words = "a budget of ¥500 for Groceries";
    let (out, asked) = t.told(words, "set_budget", args, vec![]).await;
    assert!(out.is_err());
    assert!(fields(&asked).contains(&("limit".into(), None)));
}

#[tokio::test]
async fn each_side_of_a_transfer_has_its_own_currency() {
    let t = setup();
    save_account(
        &t.f.0,
        &t.f.1,
        json!({ "name": "Travel", "type": "savings", "currency": "EUR" }),
    );
    let args = |amount: u32, arrives: u32| {
        json!({ "from_account": "Everyday", "to_account": "Travel", "amount": amount,
            "to_amount": arrives })
    };
    for (words, sent, arrives, empty) in [
        (
            "move 100 euros from Everyday to Travel",
            100,
            100,
            vec!["Amount: "],
        ),
        (
            "from Everyday to Travel I pay 100 dollars, 90 euros arrive",
            90,
            100,
            vec!["Amount: ", "Amount that arrives: "],
        ),
        (
            "from Everyday to Travel: EUR 100 out, $90 in",
            100,
            90,
            vec!["Amount: ", "Amount that arrives: "],
        ),
        (
            "from Everyday to Travel: €100 out, 90 US dollars in",
            100,
            90,
            vec!["Amount: ", "Amount that arrives: "],
        ),
    ] {
        let before = t.all();
        let (out, asked) = t
            .told(words, "add_transfer", args(sent, arrives), vec![])
            .await;
        assert!(out.is_err(), "{words}");
        let shown = labelled(&asked);
        for field in empty {
            assert!(shown.contains(&field.into()), "{words}: {shown:?}");
        }
        assert_eq!(t.all(), before, "{words}");
    }
    for words in [
        "from Everyday to Travel I pay 100 dollars, 90 euros arrive",
        "from Everyday to Travel: USD 100 out, €90 in",
        "from Everyday to Travel: 100 out, 90 in",
    ] {
        let (out, asked) = t.told(words, "add_transfer", args(100, 90), vec![]).await;
        let text = out.unwrap();
        assert_eq!(asked.count(), 0, "{words}");
        // The answer names the day that was saved.
        assert!(text.contains(&today()), "{text}");
    }
}

#[tokio::test]
async fn a_day_in_an_unknown_spelling_is_not_taken_for_today() {
    let t = setup();
    for words in [
        "spent 6 on tea on 12.03",
        "spent 6 on tea on 3.12.",
        "spent 6 on tea on the 3",
        "spent 6 on tea 12 - 03",
    ] {
        let args = json!({ "name": "tea", "amount": 6, "direction": "out" });
        let (out, asked) = t.told(words, "add_transaction", args, vec![]).await;
        assert!(out.is_err(), "{words}");
        assert!(fields(&asked).contains(&("date".into(), None)), "{words}");
    }
    for (words, amount) in [
        ("spent 12.03 on tea", 12.03),
        ("spent: tea 12.03", 12.03),
        ("paid 12.50 for tea", 12.5),
        ("paid for coffee for 3.10", 3.1),
    ] {
        let name = if words.contains("tea") {
            "tea"
        } else {
            "coffee"
        };
        let args = json!({ "name": name, "amount": amount, "direction": "out" });
        let (out, asked) = t.told(words, "add_transaction", args, vec![]).await;
        let text = out.unwrap_or_else(|e| panic!("{words}: {}", e.text));
        assert!(
            asked.count() == 0 && text.contains(&today()),
            "{words}: {text}"
        );
    }
}

#[tokio::test]
async fn a_goal_target_below_zero_is_refused() {
    let t = setup();
    let before = t.all();
    let answer = json!({ "name": "Boat", "kind": "Save", "account": "Everyday", "target": "-5" });
    let answers = vec![Answer::Form(answer)];
    let (out, asked) = t.told("a new goal", "set_goal", json!({}), answers).await;
    assert!(out.is_err());
    assert_eq!(asked.count(), 2);
    let again = format!("{:?}", asked.asked.lock().unwrap()[1]);
    assert!(again.contains("more than 0"), "{again}");
    assert_eq!(t.all(), before);
}

/// Everyday and Cash in USD, Travel in EUR.
fn with_travel() -> T {
    let t = setup();
    save_account(&t.f.0, &t.f.1, json!({ "name": "Cash", "type": "cash" }));
    save_account(
        &t.f.0,
        &t.f.1,
        json!({ "name": "Travel", "type": "savings", "currency": "EUR" }),
    );
    t
}

/// The title of the form that was asked as number `at`.
fn heading(asked: &Script, at: usize) -> String {
    match asked.asked.lock().unwrap().get(at) {
        Some(Ask::Form { title, .. }) => title.clone(),
        other => panic!("no form: {other:?}"),
    }
}

/// A payment can't move to an account of another currency: said in the form.
#[tokio::test]
async fn a_payment_does_not_move_to_another_currency() {
    let t = with_travel();
    let before = t.all();
    let args = json!({ "ids": [t.id("Metro Card")], "set": { "account": "Travel", "amount": 5 } });
    let answers = vec![Answer::Form(json!({ "account": "Travel", "amount": "5" }))];
    let (out, asked) = t
        .told("change it, 5 dollars", "change_transactions", args, answers)
        .await;
    assert!(out.is_err());
    assert_eq!(asked.count(), 2);
    let again = heading(&asked, 1);
    assert!(again.contains("Travel is in EUR"), "{again}");
    assert_eq!(t.all(), before);
}

#[tokio::test]
async fn no_amount_label_names_a_currency() {
    let t = with_travel();
    for (words, tool, args, label) in [
        (
            "spent 5 euros on tea",
            "add_transaction",
            json!({ "name": "tea", "amount": 5, "direction": "out" }),
            "Amount: 5",
        ),
        (
            "spent some euros on tea",
            "add_transaction",
            json!({ "name": "tea", "direction": "out", "account": "Everyday" }),
            "Amount: ",
        ),
        ("move some euros", "add_transfer", json!({}), "Amount: "),
        (
            "move some euros from Everyday",
            "add_transfer",
            json!({ "from_account": "Everyday" }),
            "Amount: ",
        ),
        ("a goal in euros", "set_goal", json!({}), "Target: "),
        (
            "a goal in euros for Everyday",
            "set_goal",
            json!({ "account": "Everyday" }),
            "Target: ",
        ),
    ] {
        let (_, asked) = t.told(words, tool, args, vec![]).await;
        let shown = labelled(&asked);
        assert!(shown.contains(&label.into()), "{tool}: {shown:?}");
    }
}

/// Whether the field "Amount that arrives" was shown, and as required.
fn arrives(asked: &Script) -> Option<(Option<String>, bool)> {
    match asked.asked.lock().unwrap().first() {
        Some(Ask::Form { fields, .. }) => fields
            .iter()
            .find(|f| f.name == "arrives")
            .map(|f| (f.value.clone(), f.required)),
        other => panic!("no form: {other:?}"),
    }
}

#[tokio::test]
async fn a_transfer_between_currencies_asks_what_arrives() {
    let t = with_travel();
    let sent = json!({ "from": "Everyday", "to": "Travel", "amount": "100", "date": today() });
    let mut both = sent.clone();
    both["arrives"] = json!("90");
    let args = json!({ "from_account": "Everyday", "to_account": "Travel", "amount": 100 });
    let words = "move 100 from Everyday to Travel";
    let answers = vec![Answer::Form(both.clone())];
    let (out, asked) = t.told(words, "add_transfer", args, answers).await;
    out.unwrap();
    assert_eq!(arrives(&asked), Some((None, true)));

    // The accounts are picked in the form.
    let answers = vec![Answer::Form(sent), Answer::Form(both)];
    let args = json!({ "amount": 100 });
    let (out, asked) = t.told("move 100", "add_transfer", args, answers).await;
    out.unwrap();
    assert_eq!(asked.count(), 2);
    assert_eq!(arrives(&asked), Some((None, false)));
    let again = heading(&asked, 1);
    assert!(again.contains("amount that arrives in EUR"), "{again}");

    // One currency: no question, and nothing more that has to be filled in.
    let args = json!({ "from_account": "Everyday", "to_account": "Cash", "amount": 100 });
    let words = "move 100 from Everyday to Cash";
    let (out, asked) = t.told(words, "add_transfer", args, vec![]).await;
    out.unwrap();
    assert_eq!(asked.count(), 0);
    let args = json!({ "from_account": "Everyday", "to_account": "Cash" });
    let words = "move it from Everyday to Cash";
    let (_, asked) = t.told(words, "add_transfer", args, vec![]).await;
    assert!(arrives(&asked).is_none_or(|a| !a.1));
}

#[tokio::test]
async fn an_emptied_amount_that_arrives_is_required() {
    let t = with_travel();
    let args = json!({ "from_account": "Everyday", "to_account": "Travel", "amount": 100,
        "to_amount": 90 });
    let words = "move 100 dollars from Everyday to Travel, 90 pounds arrive";
    let (_, asked) = t.told(words, "add_transfer", args, vec![]).await;
    assert_eq!(arrives(&asked), Some((None, true)));
}

#[tokio::test]
async fn the_wide_yen_sign_is_yen() {
    let t = setup();
    let args = json!({ "name": "tea", "amount": 500, "direction": "out" });
    let words = "I spent \u{ffe5}500 on tea";
    let (out, asked) = t.told(words, "add_transaction", args, vec![]).await;
    assert!(out.is_err());
    assert!(labelled(&asked).contains(&"Amount: ".into()));
}

/// Everyday and Cash in USD, Travel in EUR, London in GBP.
fn with_london() -> T {
    let t = with_travel();
    save_account(
        &t.f.0,
        &t.f.1,
        json!({ "name": "London", "type": "savings", "currency": "GBP" }),
    );
    t
}

/// The value of a field of the form that was asked as number `at`.
fn value_at(asked: &Script, at: usize, name: &str) -> Option<String> {
    match asked.asked.lock().unwrap().get(at) {
        Some(Ask::Form { fields, .. }) => {
            let field = fields.iter().find(|f| f.name == name);
            field.unwrap_or_else(|| panic!("no {name}")).value.clone()
        }
        other => panic!("no form: {other:?}"),
    }
}

fn forms(answers: &[Value]) -> Vec<Answer> {
    answers.iter().map(|a| Answer::Form(a.clone())).collect()
}

impl T {
    /// The forms are answered, then one yes/no card with `names`: "No" saves nothing, "Yes"
    /// saves. What was asked before the "No".
    async fn last_card(
        &self,
        words: &str,
        tool: &str,
        args: Value,
        answers: &[Value],
        names: &[&str],
    ) -> Arc<Script> {
        let before = self.all();
        let mut said = forms(answers);
        said.push(Answer::No);
        let (out, no) = self.told(words, tool, args.clone(), said).await;
        assert!(out.is_err(), "{words}");
        assert_eq!(no.count(), answers.len() + 1, "{words}: {:?}", no.asked);
        let card = match no.asked.lock().unwrap().last() {
            Some(Ask::Confirm { text, .. }) => text.clone(),
            other => panic!("{words}: no yes/no card: {other:?}"),
        };
        for name in names {
            assert!(card.contains(name), "{words}: {name}: {card}");
        }
        assert_eq!(self.all(), before, "{words}");
        let mut said = forms(answers);
        said.push(Answer::Yes);
        let (out, yes) = self.told(words, tool, args, said).await;
        out.unwrap_or_else(|e| panic!("{words}: {}", e.text));
        assert_eq!(yes.count(), answers.len() + 1, "{words}");
        assert_ne!(self.all(), before, "{words}");
        no
    }

    /// The forms are answered and it is saved, with no other question.
    async fn saved(&self, words: &str, tool: &str, args: Value, answers: &[Value]) -> String {
        let before = self.all();
        let (out, asked) = self.told(words, tool, args, forms(answers)).await;
        let text = out.unwrap_or_else(|e| panic!("{words}: {}", e.text));
        assert_eq!(asked.count(), answers.len(), "{words}: {:?}", asked.asked);
        assert_ne!(self.all(), before, "{words}");
        text
    }
}

fn moved(from: &str, to: &str, amount: &str, arrives: Option<&str>) -> Value {
    let mut out = json!({ "from": from, "to": to, "amount": amount, "date": today() });
    if let Some(arrives) = arrives {
        out["arrives"] = json!(arrives);
    }
    out
}

fn tea(account: &str, amount: &str) -> Value {
    json!({ "name": "tea", "amount": amount, "direction": "Expense", "date": today(),
        "account": account })
}

fn boat(account: &str, target: &str) -> Value {
    json!({ "name": "Boat", "kind": "Save", "account": account, "target": target })
}

/// Another currency than the accounts picked in the form: the last card says so.
#[tokio::test]
async fn a_transfer_in_other_currencies_than_written_is_asked_at_the_end() {
    let t = with_london();
    t.last_card(
        "move pounds from Everyday",
        "add_transfer",
        json!({ "from_account": "Everyday" }),
        &[moved("Travel", "Cash", "5", Some("7"))],
        &[
            "5.00 EUR",
            "Travel",
            "Cash",
            "7.00 USD",
            "You wrote pounds.",
        ],
    )
    .await;
    let t = with_london();
    let asked = t
        .last_card(
            "move 5 dollars to Travel",
            "add_transfer",
            json!({ "to_account": "Travel", "amount": 5, "to_amount": 5 }),
            &[moved("London", "Travel", "4", Some("6"))],
            &["4.00 GBP", "6.00 EUR", "You wrote dollars."],
        )
        .await;
    assert_eq!(value_at(&asked, 0, "amount"), Some("5".into()));
    assert_eq!(value_at(&asked, 0, "arrives"), None);
    let first = heading(&asked, 0);
    assert!(
        first.contains("Travel is in EUR, but you wrote dollars."),
        "{first}"
    );
    let t = with_london();
    let asked = t
        .last_card(
            "move 5 pounds from Everyday",
            "add_transfer",
            json!({ "from_account": "Everyday", "amount": 5 }),
            &[
                moved("Travel", "Cash", "6", None),
                moved("Travel", "Cash", "6", Some("6")),
            ],
            &["6.00 EUR", "You wrote pounds."],
        )
        .await;
    assert_eq!(value_at(&asked, 0, "amount"), None);
    let again = heading(&asked, 1);
    assert!(again.contains("amount that arrives in USD"), "{again}");
}

#[tokio::test]
async fn an_account_picked_in_the_form_is_named_on_the_last_card() {
    let t = with_london();
    let args = json!({ "name": "tea", "amount": 5, "direction": "out", "account": "Everyday" });
    let asked = t
        .last_card(
            "I spent 5 pounds on tea from Everyday",
            "add_transaction",
            args,
            &[tea("Travel", "5")],
            &["Travel", "5.00 EUR", "You wrote pounds."],
        )
        .await;
    assert!(labelled(&asked).contains(&"Amount: ".into()));
    let t = with_london();
    let asked = t
        .last_card(
            "save 5 pounds in Everyday for Boat",
            "set_goal",
            json!({ "name": "Boat", "kind": "save", "account": "Everyday", "target": 5 }),
            &[boat("Travel", "5")],
            &["Travel", "5.00 EUR", "You wrote pounds."],
        )
        .await;
    assert!(labelled(&asked).contains(&"Target: ".into()));
}

#[tokio::test]
async fn swapped_sides_are_asked_again() {
    let words = "I pay 100 dollars, 90 euros arrive";
    let args = json!({ "amount": 100, "to_amount": 90 });
    let t = with_london();
    let answer = [moved("Everyday", "Travel", "100", Some("90"))];
    let (out, asked) = t
        .told(words, "add_transfer", args.clone(), forms(&answer))
        .await;
    out.unwrap();
    assert_eq!(asked.count(), 1);
    assert_eq!(value_at(&asked, 0, "amount"), Some("100".into()));
    assert_eq!(value_at(&asked, 0, "arrives"), Some("90".into()));

    let turned = moved("Travel", "Everyday", "100", Some("90"));
    let asked = t
        .last_card(
            words,
            "add_transfer",
            args,
            &[turned.clone(), turned],
            &["100.00 EUR", "90.00 USD", "You wrote dollars."],
        )
        .await;
    assert_eq!(value_at(&asked, 1, "amount"), None);
    assert_eq!(value_at(&asked, 1, "arrives"), None);
    let again = heading(&asked, 1);
    assert!(
        again.contains("Travel is in EUR, but you wrote dollars."),
        "{again}"
    );
}

/// A number that zanto filled in isn't saved in another currency than it was written in: the
/// user types it, and then says yes.
#[tokio::test]
async fn a_filled_in_amount_is_typed_again_for_another_currency() {
    let args = json!({ "name": "tea", "amount": 5, "direction": "out" });
    let words = "I spent 5 dollars on tea";
    let t = with_london();
    let asked = t
        .last_card(
            words,
            "add_transaction",
            args.clone(),
            &[tea("Travel", "5"), tea("Travel", "4.60")],
            &["4.60 EUR", "You wrote dollars."],
        )
        .await;
    assert_eq!(value_at(&asked, 0, "amount"), Some("5".into()));
    assert_eq!(value_at(&asked, 1, "amount"), None);
    let again = heading(&asked, 1);
    let reason = "Travel is in EUR, but you wrote dollars. Enter the amount in the currency of \
        the account you choose.";
    assert!(again.contains(reason), "{again}");
    // The same number, typed: it is the user's own.
    t.last_card(
        words,
        "add_transaction",
        args.clone(),
        &[tea("Travel", "5"), tea("Travel", "5")],
        &["5.00 EUR", "You wrote dollars."],
    )
    .await;
    let text = t
        .saved(words, "add_transaction", args, &[tea("Everyday", "5")])
        .await;
    assert!(text.contains("5.00 USD"), "{text}");

    let asked = t
        .last_card(
            "save $900 for Boat",
            "set_goal",
            json!({ "name": "Boat", "kind": "save", "target": 900 }),
            &[boat("Travel", "900"), boat("Travel", "800")],
            &["800.00 EUR", "Travel", "You wrote dollars."],
        )
        .await;
    assert_eq!(value_at(&asked, 1, "target"), None);

    let sent = moved("Everyday", "Cash", "100", None);
    let asked = t
        .last_card(
            "move 100 euros",
            "add_transfer",
            json!({ "amount": 100 }),
            &[sent.clone(), sent],
            &["100.00 USD", "You wrote euros."],
        )
        .await;
    assert_eq!(value_at(&asked, 1, "amount"), None);

    // The currency of a budget is a field.
    let limit = json!({ "category": "Groceries", "limit": "300", "currency": "EUR" });
    let asked = t
        .last_card(
            "a budget of 300 dollars",
            "set_budget",
            json!({ "limit": 300 }),
            &[limit.clone(), limit],
            &["300.00 EUR", "You wrote dollars."],
        )
        .await;
    assert_eq!(value_at(&asked, 1, "limit"), None);
    let again = heading(&asked, 1);
    assert!(
        again.contains("This budget is in EUR, but you wrote dollars."),
        "{again}"
    );
}

#[tokio::test]
async fn a_known_currency_leaves_another_one_out_of_the_form() {
    let t = with_london();
    let args = json!({ "name": "tea", "amount": 5, "direction": "out", "account": "Everyday" });
    for words in [
        "paid 5 for tea from Everyday, in euros",
        "spent 5 euros on tea from Everyday",
    ] {
        let asked = t
            .last_card(
                words,
                "add_transaction",
                args.clone(),
                &[tea("Everyday", "5")],
                &["5.00 USD", "Everyday", "You wrote euros."],
            )
            .await;
        assert_eq!(value_at(&asked, 0, "amount"), None, "{words}");
        let first = heading(&asked, 0);
        assert!(
            first.contains("Everyday is in USD, but you wrote euros."),
            "{first}"
        );
    }
}

#[tokio::test]
async fn a_budget_and_a_new_account_in_another_currency_than_written() {
    let limit = |limit: &str, currency: &str| json!({ "category": "Groceries", "limit": limit, "currency": currency });
    for given in [None, Some("USD"), Some("EUR")] {
        let t = setup();
        let words = "budget of 300 euros for Groceries";
        let mut args = json!({ "category": "Groceries", "limit": 300 });
        if let Some(currency) = given {
            args["currency"] = json!(currency);
        }
        let asked = t
            .last_card(
                words,
                "set_budget",
                args.clone(),
                &[limit("330", "USD")],
                &["330.00 USD", "You wrote euros."],
            )
            .await;
        assert_eq!(value_at(&asked, 0, "limit"), None, "{given:?}");
        assert_eq!(value_at(&asked, 0, "currency"), Some("USD".into()));
        let first = heading(&asked, 0);
        assert!(
            first.contains("This budget is in USD, but you wrote euros."),
            "{first}"
        );
        let text = t
            .saved(words, "set_budget", args, &[limit("300", "EUR")])
            .await;
        assert!(text.contains("300.00 EUR"), "{text}");
    }
    let jar = |currency: &str| {
        json!({ "name": "Jar", "type": "Cash", "currency": currency, "balance": "100",
            "balance_date": today() })
    };
    let words = "open a cash account Jar with 100 euros";
    let args = json!({ "name": "Jar", "type": "cash", "balance": 100 });
    let t = setup();
    let asked = t
        .last_card(
            words,
            "save_account",
            args.clone(),
            &[jar("USD")],
            &["Jar (USD)", "100.00 USD", "You wrote euros."],
        )
        .await;
    assert_eq!(value_at(&asked, 0, "balance"), None);
    assert_eq!(value_at(&asked, 0, "currency"), Some("USD".into()));
    let t = setup();
    let text = t.saved(words, "save_account", args, &[jar("EUR")]).await;
    assert!(text.contains("100.00 EUR"), "{text}");
}

/// The words don't change the currency of an account that there is.
#[tokio::test]
async fn an_account_keeps_its_currency_unless_the_form_changes_it() {
    let t = setup();
    let answer = json!({ "currency": "USD", "balance": "100", "balance_date": today() });
    let asked = t
        .last_card(
            "set Everyday balance to 100 euros",
            "save_account",
            json!({ "id": t.account, "balance": 100, "currency": "EUR" }),
            &[answer],
            &["(USD)", "You wrote euros."],
        )
        .await;
    assert_eq!(value_at(&asked, 0, "balance"), None);
    assert_eq!(value_at(&asked, 0, "currency"), Some("USD".into()));
}

#[tokio::test]
async fn one_yes_no_card_carries_the_currency_line() {
    let t = setup();
    let ids = [t.id("Corner Bakery"), t.id("Metro Card")];
    let asked = t
        .last_card(
            "set both to 5 euros",
            "change_transactions",
            json!({ "ids": ids, "set": { "amount": 5 } }),
            &[json!({ "amount": "5" })],
            &[
                "Corner Bakery",
                "Metro Card",
                "5.00 USD",
                "You wrote euros.",
            ],
        )
        .await;
    assert_eq!(value_at(&asked, 0, "amount"), None);

    let t = with_travel();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mine.csv");
    std::fs::write(&file, "Date,Description,Amount\n2026-11-13,Tea,-5.00\n").unwrap();
    t.picked
        .add(vec![file.clone()], crate::ipc::files::Purpose::Attach)
        .unwrap();
    t.last_card(
        "import it into Everyday, it is in euros",
        "import_statement",
        json!({ "path": file, "account": "Everyday" }),
        &[],
        &["Everyday (USD)", "You wrote euros."],
    )
    .await;
}

#[tokio::test]
async fn an_hour_in_words_is_asked_for() {
    let t = setup();
    let args = json!({ "name": "tea", "amount": 5, "direction": "out" });
    let words = "I paid 5 in the evening for tea";
    let (out, asked) = t.told(words, "add_transaction", args, vec![]).await;
    assert!(out.is_err());
    assert_eq!(value_at(&asked, 0, "amount"), None);
}

/// Metro Card in USD, "tea" and "Ferry" in EUR.
async fn mixed() -> T {
    let t = with_travel();
    for name in ["tea", "Ferry"] {
        let args = json!({ "name": name, "amount": 5, "direction": "out", "account": "Travel" });
        let words = format!("I spent 5 euros on {name} from Travel");
        t.saved(&words, "add_transaction", args, &[]).await;
    }
    t
}

#[tokio::test]
async fn payments_in_two_currencies_get_no_common_amount_or_account() {
    let t = mixed().await;
    let ids = [t.id("tea"), t.id("Metro Card")];
    let before = t.all();
    for (words, set) in [
        ("make both 8 euros", json!({ "amount": 8 })),
        ("make both 8", json!({ "amount": 8 })),
        ("move both to Travel", json!({ "account": "Travel" })),
        (
            "make both 8 and Groceries",
            json!({ "amount": 8, "category": "Groceries" }),
        ),
    ] {
        let args = json!({ "ids": ids, "set": set });
        let answers = vec![Answer::Yes];
        let (out, asked) = t.told(words, "change_transactions", args, answers).await;
        assert_eq!(
            out.unwrap_err().text,
            "These payments are in different currencies. Change them separately. \
             Nothing was changed.",
            "{words}"
        );
        assert_eq!(asked.count(), 0, "{words}: {:?}", asked.asked);
        assert_eq!(t.all(), before, "{words}");
    }
}

#[tokio::test]
async fn payments_in_two_currencies_take_a_common_category() {
    let t = mixed().await;
    let ids = [t.id("tea"), t.id("Metro Card")];
    let args = json!({ "ids": ids, "set": { "category": "Groceries" } });
    let words = "put both in Groceries";
    t.last_card(
        words,
        "change_transactions",
        args,
        &[],
        &["category Groceries"],
    )
    .await;
}

#[tokio::test]
async fn payments_in_one_currency_take_a_common_amount() {
    let t = mixed().await;
    let ids = [t.id("tea"), t.id("Ferry")];
    let args = json!({ "ids": ids, "set": { "amount": 8 } });
    t.last_card(
        "make both 8 euros",
        "change_transactions",
        args,
        &[],
        &["amount 8.00 EUR?"],
    )
    .await;
}

/// With no account to choose, the reason names the currency.
#[tokio::test]
async fn without_a_choice_of_accounts_the_reason_names_the_currency() {
    let t = setup();
    let args = json!({ "name": "tea", "amount": 5, "direction": "out" });
    let words = "I spent 5 euros on tea";
    let (_, asked) = t.told(words, "add_transaction", args, vec![]).await;
    let first = heading(&asked, 0);
    assert!(
        first.ends_with("Everyday is in USD, but you wrote euros. Enter the amount in USD."),
        "{first}"
    );
    // The same reason when the form comes back.
    let sent = forms(&[tea("Everyday", "5")]);
    let args = json!({ "name": "tea", "amount": 5, "direction": "out" });
    let words = "I spent 5 on tea, not in euros";
    let (_, asked) = t.told(words, "add_transaction", args, sent).await;
    let shown = heading(&asked, 0);
    assert!(shown.ends_with("Enter the amount in USD."), "{shown}");

    // A goal that there is, changed without its account.
    let t = with_travel();
    let args = json!({ "name": "Boat", "kind": "save", "account": "Travel", "target": 500 });
    let words = "save 500 euros in Travel for Boat";
    t.saved(words, "set_goal", args, &[]).await;
    let args = json!({ "name": "Boat", "target": 700 });
    let words = "change the Boat goal to 700 dollars";
    let answers = forms(&[json!({ "name": "Boat", "target": "" })]);
    let (_, asked) = t.told(words, "set_goal", args, answers).await;
    let first = heading(&asked, 0);
    assert!(
        first.ends_with("This goal is in EUR, but you wrote dollars. Enter the amount in EUR."),
        "{first}"
    );
}

#[tokio::test]
async fn every_way_to_write_another_currency_is_typed_again() {
    let args = json!({ "name": "tea", "amount": 5, "direction": "out" });
    for (words, wrote) in [
        ("I spent 5 USD on tea", "You wrote USD."),
        ("I spent $5 on tea", "You wrote dollars."),
        ("I spent 5 pounds on tea", "You wrote pounds."),
    ] {
        let t = with_travel();
        let asked = t
            .last_card(
                words,
                "add_transaction",
                args.clone(),
                &[tea("Travel", "5"), tea("Travel", "5")],
                &["5.00 EUR", "Travel", wrote],
            )
            .await;
        assert_eq!(value_at(&asked, 0, "amount"), Some("5".into()), "{words}");
        assert_eq!(value_at(&asked, 1, "amount"), None, "{words}");
    }
}

/// The account is changed again and again after the reason: the last one counts.
#[tokio::test]
async fn the_last_account_picked_decides_about_the_card() {
    let args = json!({ "name": "tea", "amount": 5, "direction": "out" });
    let words = "I spent 5 dollars on tea";
    let first = [tea("Travel", "5"), tea("Everyday", "")];
    let t = with_travel();
    let mut answers = first.to_vec();
    answers.extend([tea("Travel", ""), tea("Everyday", "5")]);
    let text = t
        .saved(words, "add_transaction", args.clone(), &answers)
        .await;
    assert!(text.contains("5.00 USD"), "{text}");
    let mut answers = first.to_vec();
    answers.push(tea("Travel", "5"));
    let t = with_travel();
    t.last_card(
        words,
        "add_transaction",
        args,
        &answers,
        &["5.00 EUR", "Travel", "You wrote dollars."],
    )
    .await;
}

// ── zanto words the end of an answer that changed something ──────────────────

#[test]
fn the_lines_of_zanto() {
    let saved = |tool: &str| (tool.to_string(), Done::Saved(None));
    let dated = |tool: &str, day: &str| (tool.to_string(), Done::Saved(Some(day.into())));
    let no = |tool: &str| (tool.to_string(), Done::Declined);
    let transfer = dated("add_transfer", "2026-12-30");
    let tea = dated("add_transaction", "2026-12-29");
    for (done, line) in [
        (
            vec![transfer.clone()],
            "Added the transfer, dated 30 Dec 2026.",
        ),
        (
            vec![dated("add_transfer", "2026-01-02"), transfer.clone()],
            "Added 2 transfers, dated 2 Jan 2026 and 30 Dec 2026.",
        ),
        (vec![saved("add_category")], "Added the category."),
        (
            vec![saved("add_category"), saved("add_category")],
            "Added 2 categories.",
        ),
        (vec![saved("add_rule")], "Added the rule."),
        (vec![saved("set_budget")], "Changed your budgets."),
        (vec![saved("save_account")], "Changed your accounts."),
        (vec![saved("change_transactions")], "Changed your payments."),
        (
            vec![saved("delete_transactions")],
            "Deleted from your payments.",
        ),
        (vec![saved("answer_review")], "Answered the question."),
        (vec![saved("undo_last")], "The last change was undone."),
        (
            vec![saved("undo_last"), saved("undo_last")],
            "The last 2 changes were undone.",
        ),
        (
            vec![saved("set_goal"), saved("add_rule"), saved("set_goal")],
            "Changed your goals. Added the rule.",
        ),
        (
            vec![saved("set_goal"), transfer.clone()],
            "Changed your goals. Added the transfer, dated 30 Dec 2026.",
        ),
        // Every kind gets its sentence, so that an undo is never hidden.
        (
            vec![
                saved("set_goal"),
                saved("set_budget"),
                saved("add_rule"),
                saved("add_category"),
            ],
            "Changed your goals. Changed your budgets. Added the rule. Added the category.",
        ),
        (
            vec![
                saved("set_goal"),
                saved("set_budget"),
                saved("add_rule"),
                saved("add_category"),
                tea.clone(),
                tea.clone(),
                saved("undo_last"),
            ],
            "Changed your goals. Changed your budgets. Added the rule. Added the category. \
             Added 2 payments, dated 29 Dec 2026. The last change was undone.",
        ),
        (vec![no("add_transfer")], "Nothing was added."),
        (vec![no("set_budget")], "Nothing was changed."),
        // An import has its own card: it isn't named, and a declined one isn't counted.
        (
            vec![saved("import_statement"), tea],
            "Added the payment, dated 29 Dec 2026.",
        ),
        (
            vec![no("import_statement"), transfer],
            "Added the transfer, dated 30 Dec 2026.",
        ),
        (
            vec![saved("import_statement"), no("delete_transactions")],
            "Nothing else was changed.",
        ),
        (Vec::new(), "Nothing was changed."),
    ] {
        assert_eq!(closing_line(&done), line, "{done:?}");
    }
    assert!(!is_change("import_statement") && !is_change("answer_review"));
}

#[tokio::test]
async fn a_yes_no_card_names_what_will_happen_not_what_has() {
    let t = with_travel();
    let goal = json!({ "name": "Boat", "kind": "save", "account": "Everyday", "target": 900 });
    t.ok("set_goal", goal).await;
    t.ok(
        "set_budget",
        json!({ "category": "Groceries", "limit": 50 }),
    )
    .await;
    let bakery = t.id("Corner Bakery");
    let cases = [
        (
            "add_transaction",
            json!({ "name": "tea", "amount": 3, "direction": "out", "account": "Everyday",
                "date": "2026-10-30" }),
            "Add this payment to Everyday?\ntea, out 3.00 USD, 2026-10-30",
        ),
        (
            "add_transfer",
            json!({ "from_account": "Everyday", "to_account": "Travel", "amount": 10,
                "to_amount": 9, "date": "2026-10-30" }),
            "Add this transfer?\n10.00 USD from Everyday to Travel, 9.00 EUR arrives, 2026-10-30",
        ),
        (
            "add_category",
            json!({ "name": "Pets", "type": "expense" }),
            "Add the expense category Pets?",
        ),
        (
            "set_goal",
            json!({ "name": "Kite", "kind": "save", "account": "Everyday", "target": 90 }),
            "Add the goal Kite, target 90.00 USD, in Everyday?",
        ),
        (
            "set_goal",
            json!({ "name": "Boat", "target": 950 }),
            "Change the goal Boat, target 950.00 USD",
        ),
        (
            "set_goal",
            json!({ "name": "Boat", "remove": true }),
            "Remove the goal Boat?",
        ),
        (
            "set_budget",
            json!({ "category": "Groceries", "remove": true }),
            "Remove the budget of 50.00 USD for Groceries?",
        ),
        (
            "save_account",
            json!({ "name": "Tin", "type": "cash", "currency": "USD", "balance": 12 }),
            "Add the account Tin (USD), balance 12.00 USD on ",
        ),
        (
            "save_account",
            json!({ "id": t.account, "balance": 70 }),
            "Change the account Everyday (USD), balance 70.00 USD on ",
        ),
        (
            "delete_transactions",
            json!({ "ids": [bakery] }),
            "Delete 1 payment?",
        ),
        (
            "change_transactions",
            json!({ "ids": [bakery], "set": { "note": "x" } }),
            "Change this payment to: a new note?",
        ),
    ];
    for (name, args, card) in cases {
        let (out, asked) = t.run_as(name, args, vec![Answer::No], true).await;
        assert!(out.unwrap_err().text.contains("said no"), "{name}");
        let text = confirmed(&asked);
        assert!(text.starts_with(card), "{name}: {text}");
        // A payment that is listed can be named anything; zanto's own words come first.
        for past in ["Added", "Changed", "Deleted", "Removed"] {
            assert!(!text.contains(past), "{name}: {text}");
        }
    }
}

#[tokio::test]
async fn the_side_where_a_transfer_arrives_says_from() {
    let t = with_travel();
    let args = json!({ "from_account": "Everyday", "to_account": "Travel", "amount": 10,
        "to_amount": 9, "date": "2026-10-30" });
    t.ok("add_transfer", args).await;
    let q = json!({ "filter": { "kind": "transfer" }, "offset": 0, "limit": 10 });
    let all = t.f.0.query(&t.f.1, "transactions", q).unwrap();
    let mut sides: Vec<(&str, &str, &str)> = all["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let text = |key: &str| r[key].as_str().unwrap();
            (text("account"), text("direction"), text("name"))
        })
        .collect();
    sides.sort_unstable();
    assert_eq!(
        sides,
        [
            ("Everyday", "out", "Transfer to Travel"),
            ("Travel", "in", "Transfer from Everyday"),
        ]
    );
}

#[tokio::test]
async fn the_largest_payments_of_several_currencies_are_never_compared() {
    let t = with_travel();
    let kuwait = json!({ "name": "Kuwait", "currency": "KWD" });
    let kuwait = save_account(&t.f.0, &t.f.1, kuwait);
    let travel = 3;
    typed(&t.f, travel, "2026-10-11", "Hotel", -40.0);
    // 5,000 of the smallest unit, more than the 4,000 of the hotel.
    typed(&t.f, kuwait, "2026-10-12", "Dates", -5.0);
    let found = t
        .ok("find_transactions", json!({ "sort": "largest" }))
        .await;
    let at = |name: &str| found.find(&format!("| {name} |")).unwrap();
    // The main currency first, then each of the others: by currency, not by number.
    assert!(at("Metro Card") < at("Corner Bakery"), "{found}");
    assert!(at("Corner Bakery") < at("Hotel"), "{found}");
    assert!(at("Hotel") < at("Dates"), "{found}");
    assert!(
        found.contains("the largest of each currency is listed, the main currency first"),
        "{found}"
    );
    assert!(!found.contains("`min`"), "{found}");

    // The limit is shared: 20 from the main currency would leave no room for the others.
    for n in 0..30 {
        typed(&t.f, t.account, "2026-10-13", &format!("Shop {n}"), -100.0);
        typed(&t.f, travel, "2026-10-13", &format!("Stall {n}"), -1.0);
    }
    let found = t
        .ok("find_transactions", json!({ "sort": "largest" }))
        .await;
    let rows = |currency: &str, text: &str| {
        let rows = text.lines().filter(|l| l.starts_with("id "));
        rows.filter(|l| l.contains(currency)).count()
    };
    // 6 of each in turn; what the one Kuwaiti payment leaves goes to the others.
    assert_eq!(
        (
            rows("USD", &found),
            rows("EUR", &found),
            rows("KWD", &found)
        ),
        (12, 7, 1),
        "{found}"
    );
    assert!(found.contains("Shown: 20 from number 1."), "{found}");
    let rest = t
        .ok(
            "find_transactions",
            json!({ "sort": "largest", "offset": 20 }),
        )
        .await;
    let ids = |text: &str| -> Vec<String> {
        let rows = text.lines().filter(|l| l.starts_with("id "));
        rows.map(|l| l.split(" |").next().unwrap().into()).collect()
    };
    let first = ids(&found);
    assert!(ids(&rest).iter().all(|id| !first.contains(id)), "{rest}");

    for limit in [json!({ "min": 1 }), json!({ "max": 1000 })] {
        let found = t.ok("find_transactions", limit).await;
        assert!(
            found.contains("each payment's amount in its own currency"),
            "{found}"
        );
    }
    let one = t
        .ok(
            "find_transactions",
            json!({ "sort": "largest", "min": 4, "account": "Everyday" }),
        )
        .await;
    assert!(!one.contains("currency"), "{one}");
}

// ---- accounts that only have a balance (spec 13) ----

fn setup_with_deposit() -> (T, i64) {
    let t = setup();
    let args = json!({ "name": "Pune deposit", "type": "investment" });
    let pune = save_account(&t.f.0, &t.f.1, args);
    (t, pune)
}

#[tokio::test]
async fn a_payment_for_an_account_with_only_a_balance_is_a_clear_error() {
    let (t, _) = setup_with_deposit();
    let text = "Pune deposit only has a balance. Type a new one instead.";
    let add =
        json!({ "name": "Fee", "amount": 500, "direction": "out", "account": "Pune deposit" });
    let words = "add a 500 Fee to Pune deposit";
    let (out, _) = t.told(words, "add_transaction", add, vec![]).await;
    assert!(out.unwrap_err().text.contains(text));
    let ids = [t.id("Corner Bakery"), t.id("Metro Card")];
    for ids in [&ids[..1], &ids[..]] {
        let args = json!({ "ids": ids, "set": { "account": "Pune deposit" } });
        let words = "move it to Pune deposit";
        let (out, _) = t.told(words, "change_transactions", args, vec![]).await;
        assert!(out.unwrap_err().text.contains(text));
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("mine.csv");
    std::fs::write(&file, "Date,Description,Amount\n2026-11-13,Tea,-5.00\n").unwrap();
    t.picked
        .add(vec![file.clone()], crate::ipc::files::Purpose::Attach)
        .unwrap();
    let args = json!({ "path": file, "account": "Pune deposit" });
    let words = "import this into Pune deposit";
    let (out, _) = t.told(words, "import_statement", args, vec![]).await;
    assert!(out.unwrap_err().text.contains(text));
    assert_eq!(t.count(), 3);
    let all = t.f.0.query(&t.f.1, "accounts", json!({})).unwrap();
    let everyday = crate::apps::finance::tests::find(&all["accounts"], "id", t.account);
    assert_eq!(everyday["lastStatement"], Value::Null);
    let q = json!({ "filter": { "accountIds": [t.account] }, "offset": 0, "limit": 10 });
    assert_eq!(t.f.0.query(&t.f.1, "transactions", q).unwrap()["total"], 3);
}

/// Acceptance 6: typed in chat, then the statement with it.
#[tokio::test]
async fn a_transfer_typed_in_chat_and_then_imported_is_one_payment() {
    let (t, _) = setup_with_deposit();
    let args = json!({ "from_account": "Everyday", "to_account": "Pune deposit", "amount": 40, "date": "2026-10-26" });
    t.ok("add_transfer", args).await;
    // Both sides.
    assert_eq!(t.count(), 5);
    let statement = "Date,Description,Amount\n2026-10-27,NEFT TD 4471,-40.00\n";
    crate::apps::finance::tests::import(&t.f.1, t.account, statement, json!({}));
    let reviews = t.f.0.query(&t.f.1, "reviews", json!({})).unwrap();
    for question in reviews["matches"].as_array().unwrap() {
        let args = json!({ "ids": [question["id"]] });
        t.f.0.action(&t.f.1, "confirm_matches", args).unwrap();
    }
    let q = json!({ "filter": { "min": 40, "max": 40 }, "offset": 0, "limit": 10 });
    let found = t.f.0.query(&t.f.1, "transactions", q).unwrap();
    // One payment, and the deposit's side of it.
    assert_eq!(found["total"], 2, "{found}");
    assert_eq!(t.count(), 5);
    assert!(
        found["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["kind"] == "transfer"),
        "{found}"
    );
}

#[tokio::test]
async fn facts_call_an_untyped_deposit_balance_unknown() {
    let (t, pune) = setup_with_deposit();
    let args = json!({ "from_account": "Everyday", "to_account": "Pune deposit", "amount": 40, "date": "2026-10-26" });
    t.ok("add_transfer", args).await;
    let facts = t.ok("finance_facts", json!({})).await;
    let line = format!("Pune deposit (id {pune}, deposit or investment): balance unknown");
    assert!(facts.contains(&line), "{facts}");
    let typed = json!({ "id": pune, "name": "Pune deposit", "type": "investment", "currency": "USD",
        "balance": { "amount": 500, "date": "2026-10-01" } });
    t.f.0.action(&t.f.1, "save_account", typed).unwrap();
    let facts = t.ok("finance_facts", json!({})).await;
    let line = format!("Pune deposit (id {pune}, deposit or investment): balance 540.00 USD, last typed 2026-10-01");
    assert!(facts.contains(&line), "{facts}");
}

#[tokio::test]
async fn facts_give_no_progress_for_a_goal_on_an_unknown_balance() {
    let t = setup();
    let jar = save_account(&t.f.0, &t.f.1, json!({ "name": "Jar", "type": "cash" }));
    let goal = json!({ "name": "Jar", "kind": "savings", "accountId": jar, "target": 900 });
    t.f.0.action(&t.f.1, "save_goal", goal).unwrap();
    let facts = t.ok("finance_facts", json!({})).await;
    assert!(
        facts.contains("\n- Jar: target 900.00 USD. The balance of Jar is unknown."),
        "{facts}"
    );
    assert!(!facts.contains("Jar: reached"), "{facts}");
}

#[tokio::test]
async fn money_back_typed_in_chat_and_then_imported_is_one_payment() {
    let (t, _) = setup_with_deposit();
    let args = json!({ "from_account": "Pune deposit", "to_account": "Everyday", "amount": 40, "date": "2026-10-26" });
    t.ok("add_transfer", args).await;
    assert_eq!(t.count(), 5);
    let statement = "Date,Description,Amount\n2026-10-27,NEFT TD 4471,40.00\n";
    crate::apps::finance::tests::import(&t.f.1, t.account, statement, json!({}));
    let reviews = t.f.0.query(&t.f.1, "reviews", json!({})).unwrap();
    for m in reviews["matches"].as_array().unwrap() {
        let args = json!({ "matchId": m["id"], "same": true });
        t.f.0.action(&t.f.1, "answer_match", args).unwrap();
    }
    assert_eq!(t.count(), 5);
}

/// A deposit's name, or the words for one: the form, never a refusal or a save alone.
const MAYBE: &[&str] = &[
    "I paid 500 to the deposit protection scheme",
    "I got 500 back from the deposit on the bottles",
    "I paid 500 for tea and moved 100 to the deposit",
    "received 500 from a deposit",
    "I got 100 back from the deposit",
    "put 500 into my deposit",
    "I spent 60 on the deposit for the hall",
    "I spent 500 on investment advice",
    "{name} paid me back 500",
    "{name} gave me 500",
    "I cashed {name}, 500",
    "{name} 500",
    "I put 500 in {name}",
    "I spent 500 on the {name}",
    "I got 500 back from my fixed deposit",
];

/// Ordinary payments: as without a deposit. But "car" is the name of one of the deposits.
const PLAIN: &[&str] = &[
    "I spent 500 on the car",
    "I paid 500 from Deposit box",
    "I spent 4 on tea",
];

const NAMES: [&str; 6] = ["Pot", "Car", "Gold", "House", "Holiday", "HDFC"];

/// The amount of a sentence, and whether it is money in.
fn meant(words: &str) -> (i64, bool) {
    let amount = [("tea and", 500), ("100 back", 100), ("60 ", 60), (" 4 ", 4)];
    let amount = amount.iter().find(|a| words.contains(a.0));
    let incoming = ["got ", "received", "paid me", "gave me", "cashed"];
    (
        amount.map_or(500, |a| a.1),
        incoming.iter().any(|w| words.contains(w)),
    )
}

/// One ordinary account or two, a deposit of each name, open or closed, and every account that
/// the model can give. Then what each sentence does.
#[tokio::test]
async fn words_about_a_deposit_never_refuse_and_never_save_alone() {
    for (name, closed, two) in NAMES.iter().flat_map(|n| {
        [(false, false), (false, true), (true, false), (true, true)].map(|(c, t)| (*n, c, t))
    }) {
        let t = setup();
        if two {
            save_account(
                &t.f.0,
                &t.f.1,
                json!({ "name": "Deposit box", "type": "cash" }),
            );
        }
        let args = json!({ "name": name, "type": "investment" });
        let deposit = save_account(&t.f.0, &t.f.1, args);
        if closed {
            let args = json!({ "id": deposit });
            t.f.0.action(&t.f.1, "close_account", args).unwrap();
        }
        let line = |of: &str| {
            format!("If this money moved to or from {of}, skip this and say it is a transfer.")
        };
        for (sentence, maybe) in MAYBE
            .iter()
            .map(|s| (s, true))
            .chain(PLAIN.iter().map(|s| (s, false)))
        {
            let words = sentence.replace("{name}", name);
            let (amount, incoming) = meant(&words);
            let lower = words.to_lowercase();
            let named = lower
                .split(|c: char| !c.is_alphanumeric())
                .any(|w| w == name.to_lowercase());
            for model in [None, Some("Nowhere Bank"), Some(name)] {
                // With two accounts a name that fits none is asked for, as before.
                if !two && words.contains("Deposit box") {
                    continue;
                }
                let why = format!("{words}: {name}, closed {closed}, two {two}, {model:?}");
                let direction = if incoming { "in" } else { "out" };
                let mut args = json!({ "name": "it", "amount": amount, "direction": direction });
                if let Some(model) = model {
                    args["account"] = json!(model);
                }
                // The deposit given for a payment is never saved by itself either.
                let hinted = maybe || named || model == Some(name);
                let asks = hinted || two;
                let before = t.count();
                let words_said = format!("{words} (it)");
                let answers = if asks { vec![Answer::No] } else { vec![] };
                let (out, asked) = t
                    .told(&words_said, "add_transaction", args.clone(), answers)
                    .await;
                assert_eq!(asked.count(), usize::from(asks), "{why}: {out:?}");
                if !asks {
                    out.unwrap_or_else(|e| panic!("{why}: {}", e.text));
                    assert_eq!(t.count(), before + 1, "{why}");
                    continue;
                }
                assert!(out.unwrap_err().text.contains("skipped"), "{why}");
                assert_eq!(t.count(), before, "{why}");
                assert_eq!(heading(&asked, 0).contains("skip this"), hinted, "{why}");
                if hinted {
                    let unnamed = model != Some(name) && !named;
                    let of = if unnamed { "a deposit" } else { name };
                    let title = heading(&asked, 0);
                    assert!(title.contains(&line(of)), "{why}: {title}");
                }
                if let Some(Ask::Form { fields, .. }) = asked.asked.lock().unwrap().first() {
                    let account = fields.iter().find(|f| f.name == "account");
                    assert_eq!(account.is_some(), two, "{why}");
                    assert!(
                        account.is_none_or(|f| f.options == ["Everyday", "Deposit box"]),
                        "{why}"
                    );
                }
                let mut sent = json!({ "name": "it", "amount": amount.to_string(),
                    "direction": if incoming { "Income" } else { "Expense" }, "date": today() });
                if two {
                    sent["account"] = json!("Everyday");
                }
                let (out, _) = t
                    .told(
                        &words_said,
                        "add_transaction",
                        args,
                        vec![Answer::Form(sent)],
                    )
                    .await;
                let text = out.unwrap_or_else(|e| panic!("{why}: {}", e.text));
                assert!(text.contains("Added: it"), "{why}: {text}");
                assert_eq!(t.count(), before + 1, "{why}");
                // On the ordinary account, not beside it.
                let q = json!({ "filter": { "accountIds": [t.account] }, "offset": 0, "limit": 1 });
                let own = t.f.0.query(&t.f.1, "transactions", q).unwrap();
                assert_eq!(own["total"].as_i64(), Some(t.count()), "{why}");
            }
        }
    }
}

#[tokio::test]
async fn without_a_deposit_its_words_change_nothing() {
    for name in NAMES {
        let t = setup();
        for sentence in MAYBE.iter().chain(PLAIN) {
            let words = sentence.replace("{name}", name);
            let (amount, _) = meant(&words);
            let args = json!({ "name": "it", "amount": amount, "direction": "out" });
            let before = t.count();
            // Both directions are said, so none is asked for.
            let words = format!("{words} (it, spent, received)");
            let (out, asked) = t.told(&words, "add_transaction", args, vec![]).await;
            out.unwrap_or_else(|e| panic!("{words}: {}", e.text));
            assert_eq!(asked.count(), 0, "{words}");
            assert_eq!(t.count(), before + 1, "{words}");
        }
    }
}

#[tokio::test]
async fn an_account_named_after_a_deposit_is_not_the_deposit() {
    let t = setup();
    for (name, kind) in [("Pot savings card", "credit"), ("Pot", "investment")] {
        save_account(&t.f.0, &t.f.1, json!({ "name": name, "type": kind }));
    }
    let args = json!({ "name": "tea", "amount": 40, "direction": "out",
        "account": "Pot savings card" });
    let words = "I spent 40 on tea from Pot savings card";
    let (out, asked) = t.told(words, "add_transaction", args.clone(), vec![]).await;
    assert!(out.unwrap().contains("Added: tea"));
    assert_eq!(asked.count(), 0);
    let words = "I spent 40 on tea, Pot savings card to Pot";
    let (out, asked) = t
        .told(words, "add_transaction", args, vec![Answer::No])
        .await;
    assert!(out.unwrap_err().text.contains("skipped"));
    assert!(heading(&asked, 0).contains("from Pot, skip"));
}

/// A deposit of an earlier message, a second thing in the message, and a moved payment.
#[tokio::test]
async fn a_deposit_that_is_not_the_only_thing_meant_gets_a_form() {
    let (t, _) = setup_with_deposit();
    let pot = json!({ "name": "Pot", "type": "investment" });
    save_account(&t.f.0, &t.f.1, pot);
    let fee = json!({ "name": "tea", "amount": 40, "direction": "out", "account": "Pot" });
    for (earlier, words) in [
        (vec![], "I spent 40 on tea and moved 100 to Pot"),
        (vec![], "move 40 from Everyday to Pot, tea"),
        (vec!["what is in Pot"], "I spent 40 on tea"),
    ] {
        let (out, asked) = t
            .told_after(
                &earlier,
                words,
                "add_transaction",
                fee.clone(),
                vec![Answer::No],
            )
            .await;
        assert!(out.unwrap_err().text.contains("skipped"), "{words}");
        assert!(heading(&asked, 0).contains("from Pot, skip"), "{words}");
    }
    assert_eq!(t.count(), 3);
    // Moving a payment: the model gives another account than the deposit that is meant.
    let args = json!({ "ids": [t.id("Metro Card")], "set": { "account": "Everyday" } });
    let words = "move the Everyday one into my deposit";
    let (_, asked) = t
        .told(words, "change_transactions", args, vec![Answer::No])
        .await;
    assert!(heading(&asked, 0).contains("a deposit, skip this"));
}

/// The line of a payment form names the deposit that is meant, not the first of the accounts.
#[tokio::test]
async fn the_line_of_a_form_names_the_deposit_that_is_meant() {
    let t = setup();
    for name in ["Car", "Gold", "Gold bond", "Pot", "House"] {
        let args = json!({ "name": name, "type": "investment" });
        save_account(&t.f.0, &t.f.1, args);
    }
    let two = "I spent 20 on car wash and put 100 into Gold";
    for (words, model, of) in [
        (two, Some("Gold"), "Gold"),
        (two, Some("car"), "Car"),
        (two, None, "Car or Gold"),
        (two, Some("Everyday"), "Car or Gold"),
        (two, Some("Pot"), "Car or Gold"),
        ("I spent 100 on car wash", Some("Gold"), "Car"),
        ("I spent 100 on tea", Some("Gold"), "Gold"),
        ("put 100 into Gold bond", None, "Gold bond"),
        ("100 for Gold and Gold bond", None, "Gold or Gold bond"),
        ("100 for car, Gold, Pot", None, "Car, Gold or Pot"),
        ("100 for car, Gold, Pot, House", None, "a deposit"),
        ("100 for car, Gold, Pot, House", Some("Pot"), "Pot"),
    ] {
        let mut args = json!({ "name": "it", "amount": 100, "direction": "out" });
        if let Some(model) = model {
            args["account"] = json!(model);
        }
        let (_, asked) = t
            .told(words, "add_transaction", args, vec![Answer::No])
            .await;
        let title = heading(&asked, 0);
        let line =
            format!("If this money moved to or from {of}, skip this and say it is a transfer.");
        assert!(title.ends_with(&line), "{words}, {model:?}: {title}");
    }
}

/// A form that comes back says what is wrong, and still has the deposit hint.
#[tokio::test]
async fn a_form_shown_again_keeps_the_deposit_hint() {
    let (t, _) = setup_with_deposit();
    let args = json!({ "name": "tea", "amount": 40, "direction": "out" });
    let sent = json!({ "name": "tea", "amount": "abc", "direction": "Expense", "date": today() });
    let (_, asked) = t
        .told(
            "I spent 40 on tea and put 100 into Pune deposit",
            "add_transaction",
            args,
            vec![Answer::Form(sent), Answer::No],
        )
        .await;
    let hint = "If this money moved to or from Pune deposit, skip this and say it is a transfer.";
    let first = heading(&asked, 0);
    assert!(first.ends_with(hint), "{first}");
    let again = heading(&asked, 1);
    assert!(
        again.starts_with(&format!("{first} ")) && again.len() > first.len() + 1,
        "{again}"
    );
}

/// The reason about a currency is for the first form: the currency can be another one by then.
#[tokio::test]
async fn a_form_shown_again_drops_the_reason_about_the_currency() {
    let budget = json!({ "category": "Groceries", "limit": "abc", "currency": "EUR" });
    let jar = json!({ "name": "Jar", "type": "Cash", "currency": "EUR", "balance": "abc",
        "balance_date": today() });
    let everyday = json!({ "currency": "EUR", "balance": "abc", "balance_date": today() });
    for (words, tool, args, sent) in [
        (
            "budget of 300 euros for Groceries",
            "set_budget",
            json!({ "category": "Groceries", "limit": 300 }),
            budget,
        ),
        (
            "open a cash account Jar with 100 euros",
            "save_account",
            json!({ "name": "Jar", "type": "cash", "balance": 100 }),
            jar,
        ),
        (
            "Everyday has 100 euros",
            "save_account",
            json!({ "id": 0, "balance": 100 }),
            everyday,
        ),
    ] {
        let t = setup();
        let mut args = args;
        if args.get("id").is_some() {
            args["id"] = json!(t.account);
        }
        let answers = vec![Answer::Form(sent), Answer::No];
        let (_, asked) = t.told(words, tool, args, answers).await;
        let first = heading(&asked, 0);
        assert!(first.contains("but you wrote euros."), "{words}: {first}");
        let again = heading(&asked, 1);
        assert!(!again.contains("but you wrote"), "{words}: {again}");
        assert!(again.contains("abc"), "{words}: {again}");
    }
}

/// A payment form with both: the hint stays, the reason about the currency goes.
#[tokio::test]
async fn a_form_shown_again_keeps_the_hint_without_the_currency_reason() {
    let (t, _) = setup_with_deposit();
    let args = json!({ "name": "tea", "amount": 40, "direction": "out", "account": "Everyday" });
    let sent = json!({ "name": "tea", "amount": "abc", "direction": "Expense", "date": today() });
    let (_, asked) = t
        .told(
            "I spent 40 euros on tea and put 100 into Pune deposit",
            "add_transaction",
            args,
            vec![Answer::Form(sent), Answer::No],
        )
        .await;
    let hint = "If this money moved to or from Pune deposit, skip this and say it is a transfer.";
    let first = heading(&asked, 0);
    assert!(first.contains(hint), "{first}");
    assert!(first.contains("but you wrote euros."), "{first}");
    let again = heading(&asked, 1);
    assert!(again.contains(hint), "{again}");
    assert!(!again.contains("but you wrote"), "{again}");
    assert!(again.contains("abc"), "{again}");
}

/// "into Gold bond" is not "into Gold": that one isn't refused by name.
#[tokio::test]
async fn a_longer_deposit_name_is_not_the_shorter_deposit() {
    let t = setup();
    for name in ["Gold", "Gold bond"] {
        let args = json!({ "name": name, "type": "investment" });
        save_account(&t.f.0, &t.f.1, args);
    }
    let args = json!({ "name": "it", "amount": 100, "direction": "out", "account": "Gold" });
    let (out, asked) = t
        .told(
            "put 100 into Gold bond",
            "add_transaction",
            args,
            vec![Answer::No],
        )
        .await;
    assert!(out.unwrap_err().text.contains("skipped"));
    let title = heading(&asked, 0);
    assert!(title.contains("from Gold bond, skip"), "{title}");
}
