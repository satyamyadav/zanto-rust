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
        if outside {
            turn.flags.set_outside();
        }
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
    assert!(text.contains("Groceries"), "{text}");
    assert_eq!(t.count(), 3);
    let some = t
        .ok(
            "change_transactions",
            json!({ "ids": [t.id("Metro Card"), 999], "set": { "note": "x" } }),
        )
        .await;
    assert!(some.contains("1 of 2"), "{some}");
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
    let text = t
        .ok("delete_transactions", json!({ "ids": [both[0], 999] }))
        .await;
    assert!(text.contains("1 of 2"), "{text}");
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
    call(&t.env(), &turn, "add_transaction", args)
        .await
        .unwrap();
    let turns = [turn.turn_id.clone()];
    let changed = changed_by(&t.f.1, &turns).unwrap();
    assert_eq!((changed.count, changed.can_undo), (1, true));
    undo_all_by(&t.f.1, &turns).unwrap();
    assert_eq!(t.count(), 3);
}

#[test]
fn a_statement_is_known_by_its_dated_amounts() {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str, text: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    };
    let statement = "Date,Description,Amount\n2026-11-13,Tea,-5.00\n2026-11-14,Cake,-4.50\n";
    assert!(is_statement(&file("a.csv", statement)));
    assert!(!is_statement(&file("b.csv", "Shopping list\nTea\nCake\n")));
}
