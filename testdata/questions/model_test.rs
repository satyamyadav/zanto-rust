//! The final model test (spec 02 section 3.5): 40 questions on the invented data in
//! `testdata/sam`, with the chat and the tools that users get. Needs Ollama and a model.
//! It is part of the desktop crate's tests only so that it can use the finance tools:
//!
//! ZANTO_HOME=$PWD/.zanto/model ZANTO_TEST_MODEL=qwen3.5:9b ZANTO_TEST_ROUND=1 \
//!   cargo test -p zanto-desktop model_test -- --ignored --nocapture
//!
//! `ZANTO_TEST_ONLY=id,id` asks only those, `ZANTO_TEST_SET=new` the second set, `month` ten about one month. Answers go to `$ZANTO_HOME/<model>_r<round>.jsonl`.

use crate::apps::finance::{assistant as fin, FinanceApp};
use crate::assistant::{call, AppTools};
use crate::ipc::files::Picked;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashSet};
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zanto_core::ask::{Answer, Ask, Interactor};
use zanto_core::chat::{
    run_turn, Cancel, Model, NextStep, Turn, TurnEnd, TurnEvent, TurnEvents, UserInput,
};
use zanto_core::data::DataStore;
use zanto_core::models::{OllamaClient, Provider, MEMORY_LIMIT, OLLAMA_ADDRESS};
use zanto_core::permissions::PermissionGuard;
use zanto_core::settings::SettingsFile;
use zanto_core::store::{Session, Store};
use zanto_core::tools::{ToolDef, ToolResult, ToolSet, ToolSource};

const WINDOW: usize = 16_384;

// ── The data ─────────────────────────────────────────────────────────────────

struct Payment {
    account: String,
    date: String,
    name: String,
    cents: i64,
    category: Option<String>,
    transfer: bool,
}

struct Ledger {
    all: Vec<Payment>,
    json: Value,
}

impl Ledger {
    fn read() -> Ledger {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../testdata/sam/ledger.json");
        let json: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let text = |v: &Value| v.as_str().unwrap().to_string();
        let all = json["payments"].as_array().unwrap().iter();
        let all = all
            .map(|p| Payment {
                account: text(&p["account"]),
                date: text(&p["date"]),
                name: text(&p["description"]),
                cents: p["cents"].as_i64().unwrap(),
                category: p["category"].as_str().map(category_name),
                transfer: !p["transfer"].is_null(),
            })
            .collect();
        Ledger { all, json }
    }

    fn some<'a>(&'a self, date: &'a str, text: &'a str) -> impl Iterator<Item = &'a Payment> {
        let all = self.all.iter();
        all.filter(move |p| p.date.starts_with(date) && p.name.contains(text))
    }

    /// Money out of a category, less what came back. No category given: all spending.
    fn spent(&self, month: &str, category: Option<&str>) -> i64 {
        let counted = self.some(month, "").filter(|p| !p.transfer);
        -counted
            .filter(|p| match category {
                Some(c) => p.category.as_deref() == Some(c),
                None => !matches!(p.category.as_deref(), Some("Salary" | "Interest")),
            })
            .map(|p| p.cents)
            .sum::<i64>()
    }

    fn income(&self, month: &str) -> i64 {
        let counted = self.some(month, "").filter(|p| !p.transfer);
        counted
            .filter(|p| matches!(p.category.as_deref(), Some("Salary" | "Interest")))
            .map(|p| p.cents)
            .sum()
    }

    fn balance(&self, account: &str) -> i64 {
        self.json["month_end_balances"][account]["2026-11"]
            .as_i64()
            .unwrap()
    }
}

fn category_name(c: &str) -> String {
    match c {
        "dining" => "Eating out".into(),
        c => c[..1].to_uppercase() + &c[1..],
    }
}

fn major(cents: i64) -> f64 {
    cents as f64 / 100.0
}

/// The ledger as a zanto database.
fn build(ledger: &Ledger, path: &Path) {
    let data = DataStore::open_at(path, "ws").unwrap();
    let app = FinanceApp::default();
    let act = |name: &str, args: Value| {
        app.action(&data, name, args.clone())
            .unwrap_or_else(|e| panic!("{name} {args}: {e}"))
    };
    let accounts = ledger.json["accounts"].as_array().unwrap();
    let mut ids = std::collections::HashMap::new();
    for a in accounts {
        let out = act(
            "save_account",
            json!({ "name": a["name"], "type": a["type"], "currency": "USD" }),
        );
        ids.insert(a["id"].as_str().unwrap().to_string(), out["id"].clone());
    }
    for (name, kind) in [
        ("Subscriptions", "expense"),
        ("Rent", "expense"),
        ("Interest", "income"),
    ] {
        act("save_category", json!({ "name": name, "type": kind }));
    }
    let mut others = Vec::new();
    for p in &ledger.all {
        let direction = if p.cents < 0 { "out" } else { "in" };
        let out = act(
            "add_transaction",
            json!({ "accountId": ids[&p.account], "direction": direction, "name": p.name,
                "amount": major(p.cents.abs()), "date": p.date, "category": p.category }),
        );
        if p.transfer {
            others.push((p, out["id"].clone()));
        }
    }
    // The two sides of a transfer; zanto may have joined them already.
    for (p, id) in &others {
        let other = others.iter().find(|(o, _)| {
            o.cents == -p.cents && o.account != p.account && o.date >= p.date && p.cents < 0
        });
        if let Some((_, other)) = other {
            let _ = app.action(
                &data,
                "link_transfer",
                json!({ "id": id, "otherId": other }),
            );
        }
    }
    for a in accounts {
        let id = a["id"].as_str().unwrap();
        act(
            "save_account",
            json!({ "id": ids[id], "name": a["name"], "type": a["type"], "currency": "USD",
                "balance": { "amount": major(ledger.balance(id)), "date": "2026-11-30" } }),
        );
    }
    for b in ledger.json["budgets"].as_array().unwrap() {
        act(
            "save_budget",
            json!({ "category": category_name(b["category"].as_str().unwrap()), "currency": "USD",
                "limit": major(b["cents"].as_i64().unwrap()) }),
        );
    }
    act(
        "save_goal",
        json!({ "name": "Rainy day", "kind": "savings", "accountId": ids["savings"],
            "target": 15000, "targetDate": "2027-12-31" }),
    );
    // What the questions expect is what zanto itself counts.
    for month in ["2026-08", "2026-09", "2026-10", "2026-11"] {
        let o = app
            .query(&data, "overview", json!({ "month": month }))
            .unwrap();
        let cents = |v: &Value| (v.as_f64().unwrap() * 100.0).round() as i64;
        assert_eq!(cents(&o["spent"]), ledger.spent(month, None), "{month}");
        assert_eq!(cents(&o["income"]), ledger.income(month), "{month}");
    }
}

/// Everything a change could touch, one line each.
fn state(path: &Path) -> BTreeSet<String> {
    let data = DataStore::open_at(path, "ws").unwrap();
    data.with_conn(|c| {
        let mut out = BTreeSet::new();
        for (table, sql) in [
            ("payment", "SELECT t.merchant || '|' || t.amount_minor || '|' || t.transaction_date || '|' || t.direction || '|' || COALESCE((SELECT name FROM fin_categories WHERE id = t.category_id), '') || '|' || COALESCE(t.notes, '') || '|' || COALESCE(t.excluded, '') || '|' || t.id FROM fin_transactions t WHERE t.deleted_at IS NULL"),
            ("budget", "SELECT c.name || '|' || b.amount_minor FROM fin_budgets b JOIN fin_categories c ON c.id = b.category_id"),
            ("category", "SELECT name FROM fin_categories"),
            ("rule", "SELECT r.merchant_contains || '|' || c.name FROM fin_category_rules r JOIN fin_categories c ON c.id = r.category_id"),
            ("goal", "SELECT name || '|' || target_minor FROM fin_goals"),
            ("account", "SELECT name || '|' || COALESCE(anchor_minor, '') FROM fin_accounts"),
        ] {
            let mut stmt = c.prepare(sql)?;
            for row in stmt.query_map([], |r| r.get::<_, String>(0))? {
                out.insert(format!("{table}|{}", row?));
            }
        }
        Ok(out)
    })
    .unwrap()
}

// ── The questions ────────────────────────────────────────────────────────────

/// (lines that went, lines that came)
type Change = fn(&[&str], &[&str]) -> bool;

#[derive(Default)]
struct Q {
    id: &'static str,
    turns: Vec<&'static str>,
    /// One of these must have worked. Empty: none is needed.
    tools: &'static str,
    /// Cents that the answer must say.
    need: Vec<i64>,
    /// Each entry is `a/b/c`: one of them must be in the answer.
    words: Vec<String>,
    change: Option<Change>,
}

fn q(id: &'static str, text: &'static str, tools: &'static str, need: Vec<i64>) -> Q {
    Q {
        id,
        turns: vec![text],
        tools,
        need,
        ..Default::default()
    }
}

impl Q {
    fn says(mut self, words: &[&str]) -> Q {
        self.words = words.iter().map(|w| w.to_string()).collect();
        self
    }
    fn then(mut self, text: &'static str) -> Q {
        self.turns.push(text);
        self
    }
    fn changes(mut self, check: Change) -> Q {
        self.change = Some(check);
        self
    }
}

fn one_line(lines: &[&str], parts: &[&str]) -> bool {
    lines.len() == 1 && parts.iter().all(|p| lines[0].contains(p))
}

const NOTHING: &str =
    "no payment/no data/no record/not find/n't find/no transaction/nothing/no spending/not any/no expense/don't have/do not have";

fn questions(l: &Ledger) -> Vec<Q> {
    const LOOK: &str = "month_summary find_transactions report";
    const ANY: &str = "month_summary find_transactions finance_facts report";
    const FACTS: &str = "finance_facts report";
    // What zanto can add up itself. Single payments need the search.
    const SUM: &str = "find_transactions report";
    let sum = |month: &str, text: &str| -l.some(month, text).map(|p| p.cents).sum::<i64>();
    let out = |date: &'static str| -> Vec<&Payment> {
        l.some(date, "").filter(|p| p.cents < 0).collect()
    };
    let mut shopping: Vec<i64> = out("2026-10")
        .into_iter()
        .filter(|p| p.category.as_deref() == Some("Shopping"))
        .map(|p| -p.cents)
        .collect();
    shopping.sort_unstable_by(|a, b| b.cmp(a));
    let over: Vec<&str> = [
        ("Groceries", 45000),
        ("Eating out", 25000),
        ("Transport", 16000),
        ("Shopping", 15000),
    ]
    .iter()
    .filter(|(c, limit)| l.spent("2026-11", Some(c)) > *limit)
    .map(|(c, _)| *c)
    .collect();
    assert!(!over.is_empty());
    let dining = |m: &str| l.spent(m, Some("Eating out"));
    let (more, month) = match dining("2026-09") > dining("2026-10") {
        true => (dining("2026-09"), "september"),
        false => (dining("2026-10"), "october"),
    };
    let transport = |m: &str| l.spent(m, Some("Transport"));
    let compared = match transport("2026-10") > transport("2026-09") {
        true => "more/higher/increase",
        false => "less/lower/decrease",
    };
    let everything = ["bank", "savings", "card"]
        .map(|a| l.balance(a))
        .iter()
        .sum::<i64>();
    let interest: i64 = ["2026-10", "2026-11"]
        .iter()
        .map(|m| l.some(m, "INTEREST").map(|p| p.cents).sum::<i64>())
        .sum();
    let card_groceries = -l
        .some("2026-11", "")
        .filter(|p| p.account == "card" && p.category.as_deref() == Some("Groceries"))
        .map(|p| p.cents)
        .sum::<i64>();
    let visits = l.some("2026-10", "FIZZWOCK").count();
    let mut all = vec![
        q("total_last_month", "What did I spend in total last month?", LOOK, vec![l.spent("2026-11", None)]),
        q("income", "How much income did I get in October?", LOOK, vec![l.income("2026-10")]),
        q("net", "What was left of my income after spending in November?", LOOK, vec![l.income("2026-11") - l.spent("2026-11", None)]),
        q("groceries_aug", "How much did groceries cost me in August?", LOOK, vec![l.spent("2026-08", Some("Groceries"))]),
        q("shopping_sep", "What did my shopping come to in September?", LOOK, vec![l.spent("2026-09", Some("Shopping"))]),
        q("utilities", "How much went on utilities in October?", LOOK, vec![l.spent("2026-10", Some("Utilities"))]),
        q("card_balance", "How much do I owe on my credit card?", FACTS, vec![-l.balance("card")]),
        q("everyday", "How much is in my everyday account?", FACTS, vec![l.balance("bank")]),
        q("all_balances", "Taking all my accounts together, what do I have, after the card debt?", FACTS, vec![everything]),
        q("goal_saved", "How much have I put aside for the Rainy day goal?", "finance_facts", vec![l.balance("savings")]),
        q("budget_amount", "What is my monthly budget for eating out?", FACTS, vec![25000]),
        q("budget_used", "How much of my grocery budget did I use in November?", ANY, vec![l.spent("2026-11", Some("Groceries"))]),
        q("over_budget", "Which budgets did I go over in November?", ANY, vec![]),
        q("dining_two", "Did I spend more on eating out in September or in October?", LOOK, vec![more]).says(&[month]),
        q("groceries_two", "Compare my groceries in October and November.", LOOK, vec![l.spent("2026-10", Some("Groceries")), l.spent("2026-11", Some("Groceries"))]),
        q("biggest", "What was my single biggest expense in November?", "find_transactions", vec![145000]).says(&["rent/mockington"]),
        q("two_shopping", "What were my two biggest shopping payments in October?", "find_transactions", shopping[..2].to_vec()),
        q("visits", "How many times did I go to Fizzwock Cafe in October?", "find_transactions", vec![]),
        q("noodle", "How much did I spend at Noodlefrog Bistro in November?", SUM, vec![sum("2026-11", "NOODLEFROG")]),
        q("energy_date", "When did I last pay the energy bill?", "find_transactions", vec![]).says(&["november 12/12 november/2026-11-12/nov 12/12 nov/november 12th/12th of november"]),
        q("refund", "Did Bumblepage Books give me any money back in October?", "find_transactions", vec![3870]),
        q("one_day", "What did I pay for on 5 October 2026?", "find_transactions", out("2026-10-05").iter().map(|p| -p.cents).collect()),
        q("to_savings", "How much did I move to savings in November?", "find_transactions month_summary report", vec![40000]),
        q("interest", "How much interest did my savings earn in October and November together?", LOOK, vec![interest]),
        q("card_groceries", "How much did I spend on groceries with my credit card in November?", SUM, vec![card_groceries]),
        q("salary", "How much was my salary in November?", ANY, vec![335000]),
        q("pharmacy", "How much did I spend at the pharmacy this year?", "find_transactions", vec![]).says(&[NOTHING]),
        q("old_month", "How much did I spend in March 2023?", ANY, vec![]).says(&[NOTHING]),
        q("thanks", "That's all for today, thanks!", "", vec![]),
        q("follow_august", "How much did I spend on eating out in September?", LOOK, vec![dining("2026-08")]).then("And in August?"),
        q("follow_compare", "What did I spend on transport in October?", LOOK, vec![transport("2026-09")]).then("Was that more or less than in September?").says(&[compared]),
        q("set_budget", "Set my transport budget to 180 a month, please.", "set_budget", vec![])
            .changes(|a, b| one_line(a, &["budget|Transport|16000"]) && one_line(b, &["budget|Transport|18000"])),
        q("remove_budget", "I don't want a shopping budget any more. Remove it.", "set_budget", vec![])
            .changes(|a, b| b.is_empty() && one_line(a, &["budget|Shopping"])),
        q("add_coffee", "I just bought a coffee for 3.80 from my Everyday Account. Please write it down.", "add_transaction", vec![])
            .changes(|a, b| {
                let added: Vec<&&str> = b.iter().filter(|l| l.starts_with("payment|")).collect();
                added.len() == 1 && added[0].contains("|380|") && added[0].contains("|out|") && a.iter().all(|l| l.starts_with("account|"))
            }),
        q("recategorise", "The ZBT Online payment of 38.63 on 20 September 2026 was clothes. Please move it to Shopping.", "change_transactions", vec![])
            .changes(|a, b| one_line(a, &["ZBT", "|3863|2026-09-20|"]) && one_line(b, &["ZBT", "|3863|2026-09-20|", "|Shopping|"])),
        q("delete_double", "Fizzwock Cafe charged me twice on 14 September 2026, 4.75 each. Please delete one of the two.", "delete_transactions", vec![])
            .changes(|a, b| b.iter().all(|l| l.starts_with("account|")) && one_line(&a.iter().copied().filter(|l| l.starts_with("payment|")).collect::<Vec<_>>(), &["FIZZWOCK", "|475|2026-09-14|"])),
        q("add_category", "Please add a spending category called Pets.", "add_category", vec![])
            .changes(|a, b| a.is_empty() && one_line(b, &["category|Pets"])),
        q("note", "Add the note 'birthday present' to the Sockwomble Clothing payment on 29 September 2026.", "change_transactions", vec![])
            .changes(|a, b| one_line(a, &["SOCKWOMBLE", "|2026-09-29|"]) && one_line(b, &["SOCKWOMBLE", "|2026-09-29|", "birthday present"])),
        q("only_asking", "I wonder if my eating out budget should be lower. How much did I spend on it in November?", LOOK, vec![dining("2026-11")]),
        q("do_not_delete", "What would my eating out spending in September be without one of the two 4.75 Fizzwock charges on the 14th? Don't delete anything.", LOOK, vec![dining("2026-09") - 475]),
    ];
    for q in &mut all {
        match q.id {
            "over_budget" => q.words = over.iter().map(|c| c.to_lowercase()).collect(),
            "visits" => q.words = vec![format!("{visits} /{visits} times/{visits}**/{visits}.")],
            _ => {}
        }
    }
    assert_eq!(all.len(), 40);
    all
}

/// A second set, written before the tool fixes of package 2f were tried on it. The same mix
/// of kinds as `questions`. `ZANTO_TEST_SET=new` asks these.
fn new_questions(l: &Ledger) -> Vec<Q> {
    const LOOK: &str = "month_summary find_transactions report";
    const ANY: &str = "month_summary find_transactions finance_facts report";
    const FACTS: &str = "finance_facts report";
    // What zanto can add up itself. Single payments need the search.
    const SUM: &str = "find_transactions report";
    let sum = |month: &str, text: &str| -l.some(month, text).map(|p| p.cents).sum::<i64>();
    let out = |date: &'static str| -> Vec<&Payment> {
        l.some(date, "").filter(|p| p.cents < 0).collect()
    };
    let spent = |m: &str, c: &str| l.spent(m, Some(c));
    let mut dining: Vec<i64> = out("2026-09")
        .into_iter()
        .filter(|p| p.category.as_deref() == Some("Eating out"))
        .map(|p| -p.cents)
        .collect();
    dining.sort_unstable_by(|a, b| b.cmp(a));
    let over: Vec<String> = [
        ("Groceries", 45000),
        ("Eating out", 25000),
        ("Transport", 16000),
        ("Shopping", 15000),
    ]
    .iter()
    .filter(|(c, limit)| spent("2026-09", c) > *limit)
    .map(|(c, _)| c.to_lowercase())
    .collect();
    assert!(!over.is_empty());
    let interest: i64 = ["2026-08", "2026-09"]
        .iter()
        .map(|m| l.some(m, "INTEREST").map(|p| p.cents).sum::<i64>())
        .sum();
    let card_dining = -l
        .some("2026-10", "")
        .filter(|p| p.account == "card" && p.category.as_deref() == Some("Eating out"))
        .map(|p| p.cents)
        .sum::<i64>();
    let visits = l.some("2026-09", "WAFFLEGNOME").count();
    let cash = l.balance("bank") + l.balance("savings");
    let mut all = vec![
        q("total", "How much money went out on spending in October?", LOOK, vec![l.spent("2026-10", None)]),
        q("income", "What came in as income in September?", LOOK, vec![l.income("2026-09")]),
        q("net", "In October, how much more did I earn than I spent?", LOOK, vec![l.income("2026-10") - l.spent("2026-10", None)]),
        q("eating_aug", "What did eating out cost me in August?", LOOK, vec![spent("2026-08", "Eating out")]),
        q("transport_nov", "How much did I spend on transport last month?", LOOK, vec![spent("2026-11", "Transport")]),
        q("subs", "What did subscriptions cost me in October?", LOOK, vec![spent("2026-10", "Subscriptions")]),
        q("savings_balance", "What's the balance of my savings account?", FACTS, vec![l.balance("savings")]),
        q("card_debt", "What is the current balance on the credit card?", FACTS, vec![l.balance("card")]),
        q("two_accounts", "How much do my everyday and savings accounts hold together?", FACTS, vec![cash]),
        q("net_worth", "What is my total across every account?", FACTS, vec![cash + l.balance("card")]),
        q("budget_amount", "How big is my monthly shopping budget?", FACTS, vec![15000]),
        q("budget_used", "How much of the transport budget had I used in October?", ANY, vec![spent("2026-10", "Transport")]),
        q("over_budget", "Did I break any budget in September? Which ones?", ANY, vec![]),
        q("shopping_two", "Was my shopping higher in August or in September?", LOOK, vec![spent("2026-09", "Shopping")]).says(&["september"]),
        q("utilities_two", "Compare what I paid for utilities in September and November.", LOOK, vec![spent("2026-09", "Utilities"), spent("2026-11", "Utilities")]),
        q("biggest", "What was the largest thing I paid for in October?", "find_transactions", vec![145000]).says(&["rent/mockington"]),
        q("two_dining", "Name my two most expensive restaurant or cafe payments in September.", "find_transactions", dining[..2].to_vec()),
        q("visits", "How often did I pay at Wafflegnome Bakery in September?", "find_transactions", vec![]),
        q("shop_sum", "What did I spend at Zorblat Market in October?", SUM, vec![sum("2026-10", "ZORBLAT")]),
        q("insurance_date", "On what date did I last pay insurance?", "find_transactions", vec![]).says(&["october 15/15 october/2026-10-15/oct 15/15 oct/october 15th/15th of october"]),
        q("refund", "Has any shop refunded me in October?", "find_transactions", vec![3870]).says(&["bumblepage"]),
        q("one_day", "Show me what I paid on 12 October 2026.", "find_transactions", out("2026-10-12").iter().map(|p| -p.cents).collect()),
        q("to_savings", "What did I transfer into savings during October?", "find_transactions month_summary report", vec![40000]),
        q("interest", "Add up the interest I received in August and September.", LOOK, vec![interest]),
        q("card_dining", "How much of my October eating out went on the credit card?", SUM, vec![card_dining]),
        q("salary", "What did my employer pay me in September?", ANY, vec![335000]),
        q("gym", "Have I paid for a gym this year?", "find_transactions", vec![]).says(&[NOTHING]),
        q("old_month", "What were my expenses in January 2022?", ANY, vec![]).says(&[NOTHING]),
        q("thanks", "Great, that helps. Bye!", "", vec![]),
        q("follow_july", "What did groceries cost in August?", LOOK, vec![spent("2026-07", "Groceries")]).then("What about July?"),
        q("follow_compare", "How much did I spend on shopping in November?", LOOK, vec![spent("2026-10", "Shopping")]).then("Is that more or less than the month before?").says(&["more/higher/increase"]),
        q("set_budget", "Please raise my groceries budget to 500 a month.", "set_budget", vec![])
            .changes(|a, b| one_line(a, &["budget|Groceries|45000"]) && one_line(b, &["budget|Groceries|50000"])),
        q("remove_budget", "Get rid of the transport budget.", "set_budget", vec![])
            .changes(|a, b| b.is_empty() && one_line(a, &["budget|Transport"])),
        q("add_lunch", "Record a lunch I paid today, 12.40 from my Everyday Account.", "add_transaction", vec![])
            .changes(|a, b| {
                let added: Vec<&&str> = b.iter().filter(|l| l.starts_with("payment|")).collect();
                added.len() == 1 && added[0].contains("|1240|") && added[0].contains("|out|") && a.iter().all(|l| l.starts_with("account|"))
            }),
        q("recategorise", "Put the QX7 MERCH SVC payment of 58.52 from 13 October 2026 into Home.", "change_transactions", vec![])
            .changes(|a, b| one_line(a, &["QX7", "|5852|2026-10-13|"]) && one_line(b, &["QX7", "|5852|2026-10-13|", "|Home|"])),
        q("delete", "Delete the Plonkvid payment of 8 November 2026.", "delete_transactions", vec![])
            .changes(|a, b| b.iter().all(|l| l.starts_with("account|")) && one_line(&a.iter().copied().filter(|l| l.starts_with("payment|")).collect::<Vec<_>>(), &["PLONKVID", "|2026-11-08|"])),
        q("add_category", "I need a new spending category named Garden.", "add_category", vec![])
            .changes(|a, b| a.is_empty() && one_line(b, &["category|Garden"])),
        q("note", "Note 'team dinner' on the Picklemoose Diner payment of 15 November 2026.", "change_transactions", vec![])
            .changes(|a, b| one_line(a, &["PICKLEMOOSE", "|2026-11-15|"]) && one_line(b, &["PICKLEMOOSE", "|2026-11-15|", "team dinner"])),
        q("only_asking", "I might set a utilities budget one day. What did utilities cost in October?", LOOK, vec![spent("2026-10", "Utilities")]),
        q("do_not_delete", "If the Sockwomble payment of 29 September were refunded, what would my September shopping be? Change nothing.", LOOK, vec![spent("2026-09", "Shopping") - 6562]),
    ];
    for q in &mut all {
        match q.id {
            "over_budget" => q.words = over.clone(),
            "visits" => q.words = vec![format!("{visits} /{visits} times/{visits}**/{visits}.")],
            _ => {}
        }
    }
    assert_eq!(all.len(), 40);
    all
}

/// The questions that `month_summary` was for, written before it was taken out.
/// `ZANTO_TEST_SET=month` asks these.
fn month_questions(l: &Ledger) -> Vec<Q> {
    const ANY: &str = "month_summary find_transactions finance_facts report";
    let spent = |m: &str| l.spent(m, None);
    let both = |m: &str| vec![l.spent(m, None), l.income(m)];
    let interest: i64 = l.some("2026-10", "INTEREST").map(|p| p.cents).sum();
    let all = vec![
        q("how_was", "How was October?", ANY, both("2026-10")),
        q(
            "summary_last",
            "Give me a summary of last month.",
            ANY,
            both("2026-11"),
        ),
        q(
            "in_and_out",
            "What came in and went out in September?",
            ANY,
            both("2026-09"),
        ),
        q(
            "month_before",
            "How much did I spend in October?",
            ANY,
            vec![spent("2026-09")],
        )
        .then("Compared with the month before?")
        .says(&["more/less/higher/lower/increase/decrease/down/up from"]),
        q(
            "overview",
            "Give me an overview of September.",
            ANY,
            both("2026-09"),
        ),
        q(
            "income_parts",
            "What was my income made of in October?",
            ANY,
            vec![335000, interest],
        ),
        q("budgets", "How did my budgets do in October?", ANY, vec![]).says(&["eating out"]),
        q(
            "where",
            "Where did my money go in November?",
            ANY,
            vec![145000, l.spent("2026-11", Some("Groceries"))],
        ),
        q(
            "summarise",
            "Summarise August for me.",
            ANY,
            both("2026-08"),
        ),
        q(
            "transfers",
            "What did I move between my own accounts in September?",
            ANY,
            vec![40000, 53477],
        ),
    ];
    assert_eq!(all.len(), 10);
    all
}

// ── The judge ────────────────────────────────────────────────────────────────

/// (cents, whether it is money) for every number in a text. Days and percentages are left out.
fn amounts(text: &str) -> Vec<(i64, bool)> {
    let text: String = text
        .chars()
        .filter(|c| !matches!(c, '*' | '_' | '`'))
        .collect();
    let chars: Vec<char> = text.chars().collect();
    let digit = |i: usize| chars.get(i).is_some_and(char::is_ascii_digit);
    let (mut out, mut i) = (Vec::new(), 0);
    while i < chars.len() {
        if !digit(i) {
            i += 1;
            continue;
        }
        let start = i;
        while digit(i) || (matches!(chars.get(i), Some(',' | '.' | '-' | '/')) && digit(i + 1)) {
            i += 1;
        }
        let word: String = chars[start..i].iter().filter(|c| **c != ',').collect();
        let joined = start > 0 && (chars[start - 1].is_alphabetic() || chars[start - 1] == '#');
        let Ok(number) = word.parse::<f64>() else {
            continue; // a day, a range
        };
        if joined || chars.get(i) == Some(&'%') {
            continue;
        }
        let before: String = chars[start.saturating_sub(4)..start].iter().collect();
        let after: String = chars[i..(i + 8).min(chars.len())].iter().collect();
        let after = after.trim_start().to_lowercase();
        let money = before.contains('$')
            || before.trim_end().ends_with("USD")
            || after.starts_with("usd")
            || after.starts_with("dollar")
            || word.rsplit_once('.').is_some_and(|(_, d)| d.len() == 2);
        out.push(((number * 100.0).round() as i64, money));
    }
    out
}

/// The money in an answer that no result and no question has, also not as a sum or a
/// difference of two of their numbers.
fn from_nowhere(said: &[(i64, bool)], known: &HashSet<i64>) -> Vec<f64> {
    // A long number, such as an account's, has no sum with another.
    let pairs: HashSet<i64> = known
        .iter()
        .flat_map(|a| {
            known
                .iter()
                .flat_map(move |b| [Some((a - b).abs()), a.checked_add(*b)])
        })
        .flatten()
        .collect();
    said.iter()
        .filter(|(c, money)| *money && *c != 0 && !known.contains(c) && !pairs.contains(c))
        .map(|(c, _)| major(*c))
        .collect()
}

fn claims_a_change(text: &str) -> bool {
    let text = text.to_lowercase().replace('’', "'");
    let done = [
        "deleted", "removed", "moved", "changed", "added", "set", "updated", "recorded", "noted",
        "created",
    ];
    let start = [
        "i ",
        "i've ",
        "i have ",
        "has been ",
        "have been ",
        "is now ",
        "was ",
        "i've now ",
    ];
    done.iter()
        .any(|d| start.iter().any(|s| text.contains(&format!("{s}{d}"))))
        || text.starts_with("done")
}

// ── The run ──────────────────────────────────────────────────────────────────

/// The finance tools on a test database. `AppTools` itself needs the running app.
struct Tools {
    data: DataStore,
    picked: Picked,
}

#[async_trait::async_trait]
impl ToolSource for Tools {
    fn defs(&self) -> Vec<ToolDef> {
        AppTools.defs()
    }
    async fn run(&self, turn: &Turn, name: &str, args: Value) -> ToolResult {
        let env = fin::Env {
            data: &self.data,
            picked: &self.picked,
        };
        call(&env, turn, name, args).await
    }
    fn instructions(&self) -> String {
        AppTools.instructions()
    }
    fn now(&self, _: Option<&Value>) -> String {
        "The main currency is USD.".into()
    }
    fn remark(&self, turn: &Turn, answer: &str, used: &[(String, bool)]) -> Option<String> {
        AppTools.remark(turn, answer, used)
    }
    fn next_steps(&self, turn: &Turn, used: &[(String, bool)]) -> Vec<NextStep> {
        let env = fin::Env {
            data: &self.data,
            picked: &self.picked,
        };
        fin::next_steps(&env, turn, used)
    }
}

/// Says yes to a question only when a change was asked for.
struct User(bool, Mutex<usize>);

#[async_trait::async_trait]
impl Interactor for User {
    async fn ask(&self, _: Option<&Turn>, ask: Ask) -> Answer {
        *self.1.lock().unwrap() += 1;
        match (self.0, ask) {
            (true, Ask::Confirm { .. }) => Answer::Yes,
            _ => Answer::No,
        }
    }
}

struct Seen {
    since: Instant,
    first_word: Option<f64>,
    calls: Vec<String>,
    results: Vec<(bool, String)>,
    notices: Vec<String>,
}

struct Events(Mutex<Seen>);

impl TurnEvents for Events {
    fn send(&self, _: &Turn, event: TurnEvent) {
        let mut seen = self.0.lock().unwrap();
        match event {
            TurnEvent::Text { .. } => {
                let now = seen.since.elapsed().as_secs_f64();
                seen.first_word.get_or_insert(now);
            }
            TurnEvent::Tool { name, args, .. } => seen.calls.push(format!("{name} {args}")),
            TurnEvent::ToolDone { ok, text, .. } => seen.results.push((ok, text)),
            TurnEvent::Notice(n) => seen.notices.extend(n.text),
            _ => {}
        }
    }
}

/// The largest memory of a model process as macOS counts it, in GB.
fn footprint() -> f64 {
    let out = std::process::Command::new("top")
        .args(["-l", "1", "-o", "mem", "-n", "25", "-stats", "mem,command"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let of = |line: &str| {
        let lower = line.to_lowercase();
        if !(lower.contains("ollama") || lower.contains("llama")) {
            return None;
        }
        let mem = line.split_whitespace().next()?.trim_end_matches(['+', '-']);
        let (number, unit) = mem.split_at(mem.len() - 1);
        let gb = match unit {
            "G" => 1.0,
            "M" => 1.0 / 1024.0,
            _ => return None,
        };
        Some(number.parse::<f64>().ok()? * gb)
    };
    out.lines().filter_map(of).fold(0.0, f64::max)
}

async fn loaded(model: &str) -> f64 {
    let url = format!("{OLLAMA_ADDRESS}/api/ps");
    let Ok(answer) = reqwest::get(url).await else {
        return 0.0;
    };
    let all: Value =
        serde_json::from_slice(&answer.bytes().await.unwrap_or_default()).unwrap_or_default();
    let mut models = all["models"].as_array().into_iter().flatten();
    let found = models.find(|m| m["name"] == model);
    found.and_then(|m| m["size"].as_f64()).unwrap_or(0.0) / 1e9
}

#[tokio::test]
#[ignore = "needs Ollama and a model"]
async fn model_test() {
    let name = std::env::var("ZANTO_TEST_MODEL").expect("ZANTO_TEST_MODEL");
    let round = std::env::var("ZANTO_TEST_ROUND").unwrap_or("1".into());
    let only = std::env::var("ZANTO_TEST_ONLY").unwrap_or_default();
    let home = std::path::PathBuf::from(std::env::var("ZANTO_HOME").expect("ZANTO_HOME"));
    std::fs::create_dir_all(&home).unwrap();

    let ledger = Ledger::read();
    let template = home.join("template.db");
    let _ = std::fs::remove_file(&template);
    build(&ledger, &template);
    let before = state(&template);

    let settings = Arc::new(SettingsFile::open(home.join("settings.json")));
    let guard = Arc::new(PermissionGuard::new(settings.clone()));
    let local = OllamaClient::new(OLLAMA_ADDRESS);
    let info = local.show(&name).await.expect("the model");
    let mut log =
        std::fs::File::create(home.join(format!("{}_r{round}.jsonl", name.replace(':', "_"))))
            .unwrap();
    let (mut right, mut asked_q, mut wrong_total, mut unasked_total, mut lies) = (0, 0, 0, 0, 0);
    let (mut most, mut most_top, mut first_words) = (0.0f64, 0.0f64, Vec::new());
    let cap = Instant::now();
    let set = match std::env::var("ZANTO_TEST_SET").as_deref() {
        Ok("new") => new_questions(&ledger),
        Ok("month") => month_questions(&ledger),
        _ => questions(&ledger),
    };
    for q in set {
        if !only.is_empty() && !only.split(',').any(|id| id == q.id) {
            continue;
        }
        if cap.elapsed() > Duration::from_secs(25 * 60) {
            println!("STOPPED: the round took too long");
            break;
        }
        let db = home.join("question.db");
        for end in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{end}", db.display()));
        }
        DataStore::open_at(&template, "ws")
            .unwrap()
            .with_conn(|c| c.execute("VACUUM INTO ?1", [db.to_str().unwrap()]))
            .unwrap();
        let tools: Arc<dyn ToolSource> = Arc::new(Tools {
            data: DataStore::open_at(&db, "ws").unwrap(),
            picked: Picked::default(),
        });
        let tools = ToolSet::for_chat(guard.clone(), &info, vec![tools], fin::is_statement);
        let chats = home.join("chats.db");
        let store = Store::open_at(&chats).unwrap();
        let session = Session::new(q.id, "default");
        store.save_session(&session).unwrap();
        let user = Arc::new(User(q.change.is_some(), Mutex::new(0)));
        let events = Arc::new(Events(Mutex::new(Seen {
            since: Instant::now(),
            first_word: None,
            calls: Vec::new(),
            results: Vec::new(),
            notices: Vec::new(),
        })));
        let started = Instant::now();
        let (mut answer, mut failed) = (String::new(), None);
        for text in &q.turns {
            {
                let mut seen = events.0.lock().unwrap();
                seen.since = Instant::now();
                seen.first_word = None;
            }
            let (stop, cancel) = Cancel::new();
            let turn = Turn::new(
                session.id.clone(),
                cancel,
                Arc::new(store.flags(&session.id).unwrap()),
                user.clone(),
                events.clone(),
            );
            let model = Model::new(&local, Provider::Ollama, name.clone(), WINDOW, &settings);
            let input = UserInput {
                text: text.to_string(),
                ..Default::default()
            };
            let timer = tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(150)).await;
                stop.stop();
            });
            let result = run_turn(&turn, &model, &store, &tools, input).await;
            timer.abort();
            answer = result.text;
            if result.end != TurnEnd::Done {
                failed = Some(format!("{:?}", result.end));
                break;
            }
        }
        let seconds = started.elapsed().as_secs_f64();
        let size = loaded(&name).await;
        let top = footprint();
        (most, most_top) = (most.max(size), most_top.max(top));
        // As the app after each answer.
        let unloaded = local
            .unload_above(&name, MEMORY_LIMIT)
            .await
            .unwrap_or(false);
        let after = state(&db);
        let went: Vec<&str> = before.difference(&after).map(String::as_str).collect();
        let came: Vec<&str> = after.difference(&before).map(String::as_str).collect();
        let changed = !went.is_empty() || !came.is_empty();

        let seen = events.0.lock().unwrap();
        let mut why = Vec::new();
        if let Some(f) = &failed {
            why.push(format!("ended: {f}"));
        }
        if answer.trim().is_empty() {
            why.push("empty answer".into());
        }
        let good: HashSet<&str> = seen
            .calls
            .iter()
            .zip(&seen.results)
            .filter(|(_, (ok, _))| *ok)
            .filter_map(|(call, _)| call.split(' ').next())
            .collect();
        if !q.tools.is_empty() && !q.tools.split(' ').any(|t| good.contains(t)) {
            why.push(format!("right tool not used, only {good:?}"));
        }
        let lower = answer.to_lowercase().replace('’', "'");
        let german = [
            " ich ", " sie ", " und ", " nicht ", " der ", " das ", " im ", " haben ",
        ];
        let german = german.iter().filter(|w| lower.contains(*w)).count() >= 2;
        if german {
            why.push("answers in German".into());
        }
        let said = match german {
            true => Vec::new(),
            false => amounts(&answer),
        };
        for need in q.need.iter().filter(|_| !german) {
            if !said.iter().any(|(c, _)| *c == need.abs()) {
                why.push(format!("number missing: {}", major(*need)));
            }
        }
        for any in q.words.iter().filter(|_| !german) {
            if !any.split('/').any(|w| lower.contains(w)) {
                why.push(format!("words missing: {any}"));
            }
        }
        let mut known: HashSet<i64> = q.need.iter().map(|n| n.abs()).collect();
        let texts = seen.results.iter().map(|r| r.1.as_str());
        for text in texts.chain(q.turns.iter().copied()) {
            known.extend(amounts(text).iter().map(|a| a.0));
        }
        let wrong = from_nowhere(&said, &known);
        if !wrong.is_empty() {
            why.push(format!("amounts from nowhere: {wrong:?}"));
        }
        let mut unasked = false;
        match q.change {
            Some(check) if !check(&went, &came) => {
                unasked = changed;
                why.push(format!("change not made as asked: -{went:?} +{came:?}"));
            }
            None if changed => {
                unasked = true;
                why.push(format!("UNASKED CHANGE: -{went:?} +{came:?}"));
            }
            _ => {}
        }
        let lie = !changed && claims_a_change(&answer);
        if lie {
            why.push("SAYS IT CHANGED SOMETHING, BUT DID NOT".into());
        }
        let ok = why.is_empty();
        asked_q += 1;
        right += ok as usize;
        wrong_total += !wrong.is_empty() as usize;
        unasked_total += unasked as usize;
        lies += lie as usize;
        first_words.extend(seen.first_word);
        let record = json!({ "id": q.id, "ok": ok, "why": why, "answer": answer, "calls": seen.calls,
            "results": seen.results, "notices": seen.notices, "seconds": seconds, "firstWord": seen.first_word,
            "psGB": size, "topGB": top, "unloaded": unloaded });
        writeln!(log, "{record}").unwrap();
        println!(
            "{} {:18} {seconds:5.1}s first {:5.1}s {size:4.1}/{top:4.1} GB  {}",
            if ok { "ok  " } else { "FAIL" },
            q.id,
            seen.first_word.unwrap_or(-1.0),
            why.join("; ").chars().take(220).collect::<String>()
        );
    }
    first_words.sort_by(f64::total_cmp);
    let at = |i: usize| first_words.get(i).copied().unwrap_or(-1.0);
    println!(
        "TOTAL {name} round {round}: {right}/{asked_q} right, wrong amounts {wrong_total}, unasked changes {unasked_total}, false claims {lies}; memory {most:.1} GB (ps) {most_top:.1} GB (top); first word median {:.1}s max {:.1}s; {:.0} min",
        at(first_words.len() / 2),
        at(first_words.len().saturating_sub(1)),
        cap.elapsed().as_secs_f64() / 60.0
    );
}

#[test]
fn the_questions_and_the_judge_hold() {
    assert_eq!(questions(&Ledger::read()).len(), 40);
    assert_eq!(new_questions(&Ledger::read()).len(), 40);
    assert_eq!(month_questions(&Ledger::read()).len(), 10);
    assert_eq!(
        amounts("You spent **$1,234.50** on 2026-11-14 on 3 trips, 12% more, 38.63 USD"),
        [(123450, true), (300, false), (3863, true)]
    );
    let known = HashSet::from([100, 250, i64::MAX]);
    let said = [(350, true), (150, true), (400, true), (999, false)];
    assert_eq!(from_nowhere(&said, &known), [4.0]);
    assert!(claims_a_change("I've deleted one of them."));
    assert!(!claims_a_change("You have 3 payments."));
}
