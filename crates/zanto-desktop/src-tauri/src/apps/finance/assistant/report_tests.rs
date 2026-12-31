//! Spec 12, acceptance 1 to 4 as far as Rust shows them: `report` against sums that these
//! tests make from `testdata/sam/ledger.json` themselves. All other data is invented here.

use super::*;
use crate::apps::finance::assistant::period_forms::{in_words, period_of_model};
use crate::apps::finance::matching::tests::Finance;
use crate::apps::finance::tests::{app_and_store, save_account, typed};
use crate::assistant::call;
use std::collections::BTreeMap;
use std::sync::Arc;
use zanto_core::chat::{Block, TurnEvent, TurnEvents};
use zanto_core::tools::testing::{turn, Script};

#[derive(Default)]
struct Cards(Mutex<Vec<Block>>);

impl TurnEvents for Cards {
    fn send(&self, _: &Turn, event: TurnEvent) {
        if let TurnEvent::Block { block } = event {
            self.0.lock().unwrap().push(block);
        }
    }
}

struct T {
    f: Finance,
    picked: Picked,
}

impl T {
    fn new() -> T {
        T {
            f: app_and_store(),
            picked: Picked::default(),
        }
    }

    fn env(&self) -> Env<'_> {
        Env {
            data: &self.f.1,
            picked: &self.picked,
        }
    }

    fn act(&self, name: &str, args: Value) -> Value {
        self.f.0.action(&self.f.1, name, args).unwrap()
    }

    fn account(&self, args: Value) -> i64 {
        save_account(&self.f.0, &self.f.1, args)
    }

    fn pay(&self, account: i64, date: &str, name: &str, amount: f64, category: &str) {
        let direction = if amount < 0.0 { "out" } else { "in" };
        self.act(
            "add_transaction",
            json!({ "accountId": account, "direction": direction, "name": name,
                "amount": amount.abs(), "date": date, "category": category }),
        );
    }

    /// `report` after the user wrote `message`: the result and the blocks.
    async fn report(&self, message: &str, args: Value) -> (Result<String, String>, Vec<Block>) {
        let cards = Arc::new(Cards::default());
        let mut turn = turn("1", Script::new([]));
        turn.events = cards.clone();
        turn.said(message);
        let out = call(&self.env(), &turn, "report", args).await;
        assert!(turn.flags.finance());
        let blocks = std::mem::take(&mut *cards.0.lock().unwrap());
        // Every block is one the window and the Library take, without an amount in a text.
        for block in &blocks {
            let (kind, data) = zanto_core::library::as_saved(block).unwrap();
            zanto_core::library::check(&kind, &data).unwrap();
            assert!(block.has_finance && block.as_of == Some(today()));
            for text in [&data["notes"], &data["doubts"]] {
                let text = text.to_string();
                assert!(!text.contains(".00") && !text.contains(".50"), "{text}");
            }
        }
        (out.map(|o| o.to_string()).map_err(|e| e.text), blocks)
    }

    async fn one(&self, message: &str, args: Value) -> (String, Block) {
        let (out, mut blocks) = self.report(message, args).await;
        let out = out.unwrap();
        assert_eq!(blocks.len(), 1, "{out}");
        (out, blocks.remove(0))
    }
}

// ── testdata/sam ─────────────────────────────────────────────────────────────

fn category_name(c: &str) -> String {
    match c {
        "dining" => "Eating out".into(),
        c => c[..1].to_uppercase() + &c[1..],
    }
}

struct Ledger {
    json: Value,
}

struct Line {
    account: String,
    date: String,
    name: String,
    cents: i64,
    category: Option<String>,
    transfer: bool,
}

impl Ledger {
    fn lines(&self) -> Vec<Line> {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let all = self.json["payments"].as_array().unwrap().iter();
        all.map(|p| Line {
            account: text(&p["account"]),
            date: text(&p["date"]),
            name: text(&p["description"]),
            cents: p["cents"].as_i64().unwrap(),
            category: p["category"].as_str().map(category_name),
            transfer: !p["transfer"].is_null(),
        })
        .collect()
    }

    fn account_name(&self, id: &str) -> String {
        let all = self.json["accounts"].as_array().unwrap().iter();
        let mut found = all.filter(|a| a["id"] == id);
        found.next().unwrap()["name"].as_str().unwrap().into()
    }

    /// Spending or income between two months, in cents, grouped as `by` says.
    fn sums(&self, show: &str, from: &str, to: &str, by: &str) -> BTreeMap<String, i64> {
        let mut lines = self.lines();
        lines.retain(|l| !l.transfer && &l.date[..7] >= from && &l.date[..7] <= to);
        // The newest first, so that a shop has the name of its newest payment.
        lines.reverse();
        lines.sort_by(|a, b| b.date.cmp(&a.date));
        let income = |l: &Line| matches!(l.category.as_deref(), Some("Salary" | "Interest"));
        lines.retain(|l| income(l) == (show == "income"));
        let mut names: HashMap<String, String> = HashMap::new();
        let mut out = BTreeMap::new();
        for l in &lines {
            let key = match by {
                "category" => l.category.clone().unwrap_or(NO_CATEGORY.into()),
                "month" => short_month(&l.date[..7]),
                "account" => self.account_name(&l.account),
                _ => names
                    .entry(shop(&l.name))
                    .or_insert_with(|| short(&l.name))
                    .clone(),
            };
            let cents = if show == "income" { l.cents } else { -l.cents };
            *out.entry(key).or_insert(0) += cents;
        }
        out
    }
}

/// The ledger as a zanto database, its transfers as the ledger joins them.
fn sam() -> (T, Ledger, HashMap<String, i64>) {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../testdata/sam/ledger.json");
    let ledger = Ledger {
        json: serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap(),
    };
    let t = T::new();
    let mut ids = HashMap::new();
    for a in ledger.json["accounts"].as_array().unwrap() {
        let opening = a["opening_cents"].as_i64().unwrap() as f64 / 100.0;
        let id = t.account(json!({ "name": a["name"], "type": a["type"],
            "balance": { "amount": opening, "date": "2024-11-30" } }));
        ids.insert(a["id"].as_str().unwrap().to_string(), id);
    }
    for (name, kind) in [
        ("Subscriptions", "expense"),
        ("Rent", "expense"),
        ("Interest", "income"),
    ] {
        t.act("save_category", json!({ "name": name, "type": kind }));
    }
    t.f.1
        .with_conn(|c| {
            c.execute_batch("BEGIN")?;
            for (at, p) in ledger.json["payments"].as_array().unwrap().iter().enumerate() {
                let cents = p["cents"].as_i64().unwrap();
                let number = |v: &str| v[1..].parse::<i64>().unwrap();
                // Both sides have the same number for their transfer: the earlier payment.
                let transfer = p["transfer"]
                    .as_str()
                    .map(|other| number(other).min(at as i64 + 1));
                if let Some(id) = transfer {
                    c.execute("INSERT OR IGNORE INTO fin_transfers (id, workspace, transfer_date) VALUES (?1, '/ws', ?2)", params![id, p["date"].as_str()])?;
                }
                c.execute(
                    "INSERT INTO fin_transactions (workspace, account_id, category_id, category_by, amount_minor, direction, merchant, transaction_date, created_at, transfer_id)
                     VALUES ('/ws', ?1, (SELECT id FROM fin_categories WHERE workspace = '/ws' AND name = ?2), 'file', ?3, ?4, ?5, ?6, 0, ?7)",
                    params![ids[p["account"].as_str().unwrap()], p["category"].as_str().map(category_name), cents.abs(),
                        if cents < 0 { "out" } else { "in" }, p["description"].as_str(), p["date"].as_str(), transfer],
                )?;
            }
            c.execute_batch("COMMIT")
        })
        .unwrap();
    for b in ledger.json["budgets"].as_array().unwrap() {
        t.act(
            "save_budget",
            json!({ "category": category_name(b["category"].as_str().unwrap()), "currency": "USD",
                "limit": b["cents"].as_i64().unwrap() as f64 / 100.0 }),
        );
    }
    (t, ledger, ids)
}

fn cents(v: &Value) -> i64 {
    (v.as_f64().unwrap_or_else(|| panic!("no number: {v}")) * 100.0).round() as i64
}

/// The rows of a block, by their name.
fn values(block: &Block, column: usize) -> BTreeMap<String, i64> {
    let data = &block.data;
    match block.kind {
        BlockKind::Chart => {
            let labels = data["labels"].as_array().unwrap().iter();
            labels
                .zip(data["series"][column]["values"].as_array().unwrap())
                .map(|(l, v)| (l.as_str().unwrap().into(), cents(v)))
                .collect()
        }
        BlockKind::Table => {
            let key = data["columns"][column + 1]["key"].as_str().unwrap();
            data["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| (r["name"].as_str().unwrap().into(), cents(&r[key])))
                .collect()
        }
        _ => panic!("{block:?}"),
    }
}

#[tokio::test]
async fn spending_and_income_by_everything_are_the_sums_of_the_rows() {
    let (t, ledger, _) = sam();
    let periods = [
        ("in October 2026", "2026-10", "2026-10"),
        ("from August to November 2026", "2026-08", "2026-11"),
        ("in 2025", "2025-01", "2025-12"),
    ];
    for show in ["spending", "income"] {
        for by in ["category", "month", "account", "shop"] {
            for (words, from, to) in periods {
                let message = format!("show my {show} {words}");
                let args = json!({ "show": show, "by": by, "as": "table" });
                let (out, block) = t.one(&message, args).await;
                let want = ledger.sums(show, from, to, by);
                let total: i64 = want.values().sum();
                let got = values(&block, 0);
                assert_eq!(got, want, "{show} by {by} {words}");
                assert_eq!(cents(&block.data["total"]), total, "{show} {by} {words}");
                let told = exact(total, "USD");
                assert!(out.contains(&told), "{told} in {out}");

                // A chart of the same: the largest and the rest add up to the same.
                let args = json!({ "show": show, "by": by, "as": "chart" });
                let (_, chart) = t.one(&message, args).await;
                assert_eq!(chart.kind, BlockKind::Chart);
                let drawn = values(&chart, 0);
                assert_eq!(drawn.values().sum::<i64>(), total, "{show} {by} {words}");
                assert_eq!(chart.data["flat"], json!(by != "month"));
                // What is below 0 stays by name, outside "All others".
                let above = want.values().filter(|v| **v >= 0).count();
                if by != "month" && above > 5 {
                    let rest = format!("All others ({})", above - 5);
                    assert!(drawn.contains_key(&rest), "{drawn:?}");
                    let mut largest: Vec<i64> = want.values().copied().collect();
                    largest.sort_by(|a, b| b.cmp(a));
                    let named: Vec<i64> = chart.data["series"][0]["values"].as_array().unwrap()
                        [..5]
                        .iter()
                        .map(cents)
                        .collect();
                    assert_eq!(named, largest[..5], "{show} {by} {words}");
                }

                let args = json!({ "show": show, "by": by, "as": "number" });
                let (_, number) = t.one(&message, args).await;
                assert_eq!(number.kind, BlockKind::Metric);
                assert_eq!(cents(&number.data["items"][0]["value"]), total);
            }
        }
    }
}

#[tokio::test]
async fn two_named_months_are_columns_and_the_default_follows_the_period() {
    let (t, ledger, _) = sam();
    let (_, block) = t
        .one(
            "compare my spending in September and November 2026",
            json!({ "show": "spending" }),
        )
        .await;
    assert_eq!(block.kind, BlockKind::Chart, "{}", block.title);
    assert_eq!(
        block.title,
        "Spending by category, September and November 2026"
    );
    assert_eq!(block.data["filter"], Value::Null);
    for (column, month) in ["2026-09", "2026-11"].iter().enumerate() {
        let want = ledger.sums("spending", month, month, "category");
        let drawn = values(&block, column);
        assert_eq!(drawn.values().sum::<i64>(), want.values().sum::<i64>());
    }

    // One month: by category, flat bars. More: by month.
    let (_, block) = t
        .one("spending in October 2026", json!({ "show": "spending" }))
        .await;
    assert_eq!(block.title, "Spending by category, October 2026");
    assert_eq!(block.data["flat"], json!(true));
    assert_eq!(
        block.data["filter"],
        json!({ "from": "2026-10-01", "to": "2026-10-31",
        "counts": "spending", "currency": "USD" })
    );
    let (_, block) = t
        .one(
            "spending from August to November 2026",
            json!({ "show": "spending" }),
        )
        .await;
    assert_eq!(block.title, "Spending by month, August to November 2026");
    assert_eq!(
        block.data["labels"],
        json!(["Aug 2026", "Sep 2026", "Oct 2026", "Nov 2026"])
    );
    assert_eq!(block.data["flat"], json!(false));

    // No period: the newest month with payments. "By month" without one: 6 months.
    let (_, block) = t
        .one("show my spending", json!({ "show": "spending" }))
        .await;
    assert_eq!(block.title, "Spending by category, November 2026");
    let (_, block) = t
        .one(
            "show my spending by month",
            json!({ "show": "spending", "by": "month" }),
        )
        .await;
    assert_eq!(block.title, "Spending by month, June to November 2026");
    let want = ledger.sums("spending", "2026-06", "2026-11", "month");
    assert_eq!(values(&block, 0), want);

    // At most 12 months in a chart, and it says so.
    let (_, block) = t
        .one("spending in 2025", json!({ "show": "spending" }))
        .await;
    assert_eq!(block.data["labels"].as_array().unwrap().len(), 12);
    let (_, block) = t
        .one("spending since October 2025", json!({ "show": "spending" }))
        .await;
    assert!(
        block.title.ends_with("the newest 12 months"),
        "{}",
        block.title
    );
    assert!(
        block.title.contains("data until November 2026"),
        "{}",
        block.title
    );
    assert_eq!(block.data["labels"][11], json!("Nov 2026"));
    let bars: i64 = values(&block, 0).values().sum();
    assert_eq!(cents(&block.data["total"]), bars);

    // Fewer than 3 groups: a table. One value: a number.
    let (_, block) = t
        .one("income in October 2026", json!({ "show": "income" }))
        .await;
    assert_eq!(block.kind, BlockKind::Table);
    let (_, block) = t
        .one(
            "my Utilities in October 2026 by account",
            json!({ "show": "spending",
            "by": "category", "only": "Utilities" }),
        )
        .await;
    let shops = ledger.sums("spending", "2026-10", "2026-10", "shop");
    assert!(block.data["report"]["by"] == json!("shop"), "{shops:?}");
}

#[tokio::test]
async fn balances_by_account_and_month_are_those_of_the_ledger() {
    let (t, ledger, _) = sam();
    let held = |account: &str, month: &str| {
        ledger.json["month_end_balances"][account][month]
            .as_i64()
            .unwrap()
    };
    let months = [
        "2026-06", "2026-07", "2026-08", "2026-09", "2026-10", "2026-11",
    ];
    for (message, month) in [
        ("balances today", "2026-11"),
        ("balances on 31 August 2026", "2026-08"),
    ] {
        // A day of a month is the model's to read.
        let args = |mut a: Value| {
            a["period"] = json!(if month == "2026-08" {
                "31 August 2026"
            } else {
                "today"
            });
            a
        };
        let (out, block) = t.one(message, args(json!({ "show": "balances" }))).await;
        let want: BTreeMap<String, i64> = ["bank", "savings", "card"]
            .iter()
            .map(|a| (ledger.account_name(a), held(a, month)))
            .collect();
        assert_eq!(values(&block, 0), want, "{message}");
        let total: i64 = want.values().sum();
        assert!(
            out.contains(&format!("Total USD: {}", exact(total, "USD"))),
            "{out}"
        );
        let (_, table) = t
            .one(message, args(json!({ "show": "balances", "as": "table" })))
            .await;
        assert_eq!(values(&table, 0)["Total"], total);
        let (_, number) = t
            .one(message, args(json!({ "show": "balances", "as": "number" })))
            .await;
        assert_eq!(cents(&number.data["items"][0]["value"]), total);
    }
    // By month, at each month end: a line.
    let message = "my balances from June to November 2026";
    let (_, block) = t.one(message, json!({ "show": "balances" })).await;
    assert_eq!(block.data["type"], json!("line"), "{}", block.title);
    let want: BTreeMap<String, i64> = months
        .iter()
        .map(|m| {
            let sum = ["bank", "savings", "card"].iter().map(|a| held(a, m)).sum();
            (short_month(m), sum)
        })
        .collect();
    assert_eq!(values(&block, 0), want);
    // Month ends are never added up.
    assert_eq!(block.data["total"], Value::Null);
    let (_, number) = t
        .one(
            message,
            json!({ "show": "balances", "by": "month", "as": "number" }),
        )
        .await;
    let last = want[&short_month("2026-11")];
    assert_eq!(cents(&number.data["items"][0]["value"]), last);
    assert_eq!(cents(&number.data["total"]), last);
    assert!(
        number.title.ends_with("end of Nov 2026"),
        "{}",
        number.title
    );
    let (_, table) = t
        .one(
            message,
            json!({ "show": "balances", "by": "month", "as": "table" }),
        )
        .await;
    let drawn: Vec<i64> = table.data["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| cents(&r["USD"]))
        .collect();
    assert_eq!(drawn.iter().sum::<i64>(), want.values().sum::<i64>());
    // Two months: a column each.
    let (_, block) = t
        .one(
            "balances in September and November 2026",
            json!({ "show": "balances" }),
        )
        .await;
    assert_eq!(values(&block, 0)["Credit Card"], held("card", "2026-09"));
    assert_eq!(values(&block, 1)["Credit Card"], held("card", "2026-11"));
}

#[tokio::test]
async fn budgets_are_those_of_the_rows() {
    let (t, ledger, _) = sam();
    let spent = ledger.sums("spending", "2026-10", "2026-10", "category");
    let (out, block) = t
        .one(
            "how are my budgets in October 2026",
            json!({ "show": "budgets" }),
        )
        .await;
    assert_eq!(block.kind, BlockKind::Table);
    assert_eq!(block.title, "Budgets, October 2026");
    let rows = block.data["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    for row in rows {
        let name = row["name"].as_str().unwrap();
        let used = spent.get(name).copied().unwrap_or(0);
        assert_eq!(cents(&row["spent"]), used, "{name}");
        let left = cents(&row["budget"]) - used;
        match left < 0 {
            true => assert_eq!((cents(&row["over"]), row["left"].is_null()), (-left, true)),
            false => assert_eq!((cents(&row["left"]), row["over"].is_null()), (left, true)),
        }
        assert!(out.contains(name), "{out}");
    }
    let (_, chart) = t
        .one(
            "budgets in October 2026",
            json!({ "show": "budgets", "by": "shop", "as": "chart" }),
        )
        .await;
    assert_eq!(chart.data["series"].as_array().unwrap().len(), 2);
    let (_, one) = t
        .one(
            "my groceries budget in October 2026",
            json!({ "show": "budgets", "only": "Groceries", "as": "number" }),
        )
        .await;
    assert_eq!(one.data["rows"].as_array().unwrap().len(), 1);
    // Without a period: the newest month with payments.
    let (_, block) = t
        .one("my budgets this month", json!({ "show": "budgets" }))
        .await;
    assert!(block.title.ends_with("November 2026") || block.title.ends_with(&today()[..4]));
}

#[tokio::test]
async fn wrong_arguments_do_what_the_spec_says() {
    let (t, _, _) = sam();
    for args in [json!({}), json!({ "show": "money" }), json!({ "show": 5 })] {
        let (out, blocks) = t.report("show it", args).await;
        let text = out.unwrap_err();
        assert!(
            ["spending", "income", "balances", "budgets"]
                .iter()
                .all(|w| text.contains(w)),
            "{text}"
        );
        assert!(blocks.is_empty());
    }
    let message = "spending in October 2026";
    let plain = t.one(message, json!({ "show": "spending" })).await.1;
    for args in [
        // An unknown argument and an unreadable period.
        json!({ "show": "spending", "colour": "red", "period": "soon" }),
        // `by` and `as` that don't fit, or aren't texts.
        json!({ "show": "spending", "by": "week", "as": "pie" }),
        json!({ "show": "spending", "by": 3, "as": ["chart"], "only": null }),
        // The message wins over the model's period.
        json!({ "show": "spending", "period": "2026-08" }),
        // `only` that the user never said.
        json!({ "show": "spending", "only": "Groceries" }),
        json!({ "show": "spending", "only": "Narnia" }),
    ] {
        let block = t.one(message, args.clone()).await.1;
        assert_eq!(block.title, plain.title, "{args}");
        assert_eq!(block.data["series"], plain.data["series"], "{args}");
    }
    // The model's period counts if the message has none, and a number is a year.
    let block = t
        .one(
            "and groceries",
            json!({ "show": "spending", "period": "August", "only": "Groceries" }),
        )
        .await
        .1;
    assert!(block.title.contains("August"), "{}", block.title);
    let block = t
        .one("show it", json!({ "show": "spending", "period": 2025 }))
        .await
        .1;
    assert!(block.title.ends_with("2025"), "{}", block.title);
    let block = t
        .one(
            "show it",
            json!({ "show": "spending", "period": "2026-08..2026-09" }),
        )
        .await
        .1;
    assert_eq!(block.data["report"]["from"], json!("2026-08-01"));
    assert_eq!(block.data["report"]["to"], json!("2026-09-30"));

    // `only` that the user said, and there is no such thing.
    let (out, blocks) = t
        .report(
            "what did I spend on Narnia in October 2026",
            json!({ "show": "spending", "only": "Narnia" }),
        )
        .await;
    let text = out.unwrap_err();
    assert!(
        text.starts_with("There is no category \"Narnia\". Categories: "),
        "{text}"
    );
    assert!(text.contains("Groceries") && blocks.is_empty(), "{text}");
    let (out, _) = t
        .report(
            "balance of my Narnia account",
            json!({ "show": "balances", "only": "Narnia" }),
        )
        .await;
    assert!(out
        .unwrap_err()
        .starts_with("There is no account \"Narnia\". Accounts: Everyday Account"));
}

#[tokio::test]
async fn only_is_a_category_an_account_or_a_shop_as_the_words_say() {
    let (t, ledger, ids) = sam();
    // A word that zanto knows, singular and plural.
    for (message, only) in [
        ("what did restaurants cost me in October 2026", "Eating out"),
        ("what did restaurants cost me in October 2026", "restaurant"),
        ("eating out in October 2026", "eating out"),
    ] {
        let (out, block) = t
            .one(message, json!({ "show": "spending", "only": only }))
            .await;
        assert!(
            block.title.starts_with("Spending on Eating out by shop"),
            "{}",
            block.title
        );
        let want = ledger.sums("spending", "2026-10", "2026-10", "category")["Eating out"];
        assert_eq!(cents(&block.data["total"]), want, "{out}");
    }
    let (_, block) = t
        .one(
            "grocery spending from August to November 2026",
            json!({ "show": "spending", "only": "Groceries" }),
        )
        .await;
    assert!(
        block.title.starts_with("Spending on Groceries by month"),
        "{}",
        block.title
    );

    // A shop: one level down is by month.
    let (_, block) = t
        .one(
            "what did I spend at Fizzwock from August to November 2026",
            json!({ "show": "spending", "by": "shop", "only": "Fizzwock" }),
        )
        .await;
    let want: i64 = -ledger
        .lines()
        .iter()
        .filter(|l| l.name.contains("FIZZWOCK") && &l.date[..7] >= "2026-08")
        .map(|l| l.cents)
        .sum::<i64>();
    assert!(
        block.title.starts_with("Spending at FIZZWOCK"),
        "{}",
        block.title
    );
    assert!(block.title.contains("by month"), "{}", block.title);
    assert_eq!(values(&block, 0).values().sum::<i64>(), want);

    // An account: one level down is by category, in its currency.
    let message = "what did I pay from my Credit Card account in October 2026";
    let (_, block) = t
        .one(
            message,
            json!({ "show": "spending", "by": "account", "only": "Credit Card", "as": "table" }),
        )
        .await;
    assert_eq!(
        block.title,
        "Spending from Credit Card by category, October 2026"
    );
    assert_eq!(block.data["filter"]["accountIds"], json!([ids["card"]]));
    let want: i64 = -ledger
        .lines()
        .iter()
        .filter(|l| l.account == "card" && !l.transfer && l.date.starts_with("2026-10"))
        .map(|l| l.cents)
        .sum::<i64>();
    assert_eq!(values(&block, 0).values().sum::<i64>(), want);

    // Several shops are added up, and the title says so.
    let (_, block) = t
        .one(
            "spending at testville in October 2026",
            json!({ "show": "spending", "only": "testville" }),
        )
        .await;
    assert!(
        block.title.contains("shops with \"testville\""),
        "{}",
        block.title
    );
}

#[tokio::test]
async fn one_name_of_a_category_an_account_and_a_shop_goes_by_the_word_before_it() {
    let t = T::new();
    let travel = t.account(json!({ "name": "Travel" }));
    let other = t.account(json!({ "name": "Wallet" }));
    t.pay(travel, "2026-10-01", "Corner Bakery", -1.0, "Groceries");
    t.pay(other, "2026-10-02", "Travel Shop", -2.0, "Groceries");
    t.pay(other, "2026-10-03", "Rail", -4.0, "Travel");
    for (words, total, title) in [
        ("Travel", 400, "Spending on Travel"),
        ("spent on travel", 400, "Spending on Travel"),
        ("spent at Travel", 200, "Spending at Travel Shop"),
        ("spent from Travel", 400, "Spending on Travel"),
        ("spent from my Travel account", 100, "Spending from Travel"),
    ] {
        let message = format!("{words} in October 2026");
        let (_, block) = t
            .one(
                &message,
                json!({ "show": "spending", "only": "Travel", "as": "number" }),
            )
            .await;
        assert!(block.title.starts_with(title), "{words}: {}", block.title);
        assert_eq!(cents(&block.data["items"][0]["value"]), total, "{words}");
    }
}

#[tokio::test]
async fn nothing_found_draws_nothing_and_names_the_data() {
    let (t, _, _) = sam();
    for (message, args, names) in [
        (
            "spending in March 2023",
            json!({ "show": "spending" }),
            "March 2023",
        ),
        (
            "spending in May 2027",
            json!({ "show": "spending", "by": "month" }),
            "May 2027",
        ),
        (
            "budgets in May 2027",
            json!({ "show": "budgets" }),
            "May 2027 hasn't started.",
        ),
        (
            "balances on 3 May 2090",
            json!({ "show": "balances", "period": "3 May 2090" }),
            "3 May 2090 is in the future.",
        ),
        (
            "income at Fizzwock in October 2026",
            json!({ "show": "income", "only": "Fizzwock" }),
            "October 2026",
        ),
    ] {
        let (out, blocks) = t.report(message, args).await;
        match out {
            Ok(out) => {
                assert!(
                    out.contains(names) && out.contains("Nothing was drawn."),
                    "{out}"
                );
                assert!(out.contains("Data from 2024-12 to 2026-11."), "{out}");
            }
            // No shop of that name has income.
            Err(e) => assert!(e.contains("There is no category"), "{e}"),
        }
        assert!(blocks.is_empty(), "{message}");
    }
}

/// Invented: accounts in USD, AED and KWD, one without a balance, a deposit, and a shop that
/// gave more back than it took.
fn three_currencies() -> T {
    let t = T::new();
    let typed = |date: &str, amount: f64| json!({ "amount": amount, "date": date });
    let usd = t.account(json!({ "name": "Everyday", "balance": typed("2026-09-30", 100.0) }));
    let aed = t.account(
        json!({ "name": "Dubai", "currency": "AED", "balance": typed("2026-09-30", 500.0) }),
    );
    let kwd = t.account(
        json!({ "name": "Kuwait", "currency": "KWD", "balance": typed("2026-09-30", 7.125) }),
    );
    let unknown = t.account(json!({ "name": "Cash box", "type": "cash" }));
    let gold = t.account(
        json!({ "name": "Gold", "type": "investment", "balance": typed("2026-10-15", 1000.0) }),
    );
    t.pay(usd, "2026-10-02", "Corner Bakery", -10.0, "Groceries");
    t.pay(usd, "2026-10-03", "Metro", -20.0, "Transport");
    t.pay(usd, "2026-10-04", "Cinema", -5.0, "Shopping");
    t.pay(usd, "2026-10-05", "Big Store", 8.0, "Utilities");
    t.pay(unknown, "2026-10-06", "Kiosk", -2.0, "Groceries");
    t.pay(aed, "2026-10-07", "Souk", -1200.0, "Groceries");
    t.pay(kwd, "2026-10-08", "Dates", -1.234, "Groceries");
    t.pay(usd, "2026-11-02", "Corner Bakery", -3.0, "Groceries");
    t.act(
        "link_transfer",
        json!({ "id": payment(&t, usd, "2026-10-20", -50.0), "accountId": gold }),
    );
    t
}

/// A payment on an account, its id.
fn payment(t: &T, account: i64, date: &str, amount: f64) -> Value {
    typed(&t.f, account, date, "To gold", amount)
}

#[tokio::test]
async fn currencies_are_never_added() {
    let t = three_currencies();
    let message = "spending in October 2026";
    let (out, block) = t
        .one(message, json!({ "show": "spending", "as": "table" }))
        .await;
    // 10 + 20 + 5 + 2 - 8 = 29. The transfer into the deposit is no spending.
    assert_eq!(cents(&block.data["total"]), 2900);
    assert_eq!(block.data["currency"], json!("USD"));
    assert!(block.title.ends_with("(USD)"), "{}", block.title);
    assert_eq!(
        block.data["also"],
        json!([{ "currency": "KWD", "amount": 1.234 }, { "currency": "AED", "amount": 1200.0 }])
    );
    assert!(
        out.contains("Also 1.234 KWD and 1200.00 AED spent, not in this chart."),
        "{out}"
    );
    // What refunds make below 0 is last, and in the total.
    let rows = block.data["rows"].as_array().unwrap();
    assert_eq!(rows.last().unwrap()["name"], json!("Utilities"));
    assert_eq!(cents(&rows.last().unwrap()["v0"]), -800);

    for (message, currency, total) in [
        ("AED spending in October 2026", "AED", 1200.0),
        ("spending in dollars in October 2026", "USD", 29.0),
        ("my KWD spending in October 2026", "KWD", 1.234),
    ] {
        let (_, block) = t
            .one(message, json!({ "show": "spending", "as": "number" }))
            .await;
        assert_eq!(block.data["currency"], json!(currency));
        assert_eq!(block.data["items"][0]["value"], json!(total), "{message}");
    }
    // The currency of the `only` account.
    let (_, block) = t
        .one(
            "spending from Dubai in October 2026",
            json!({ "show": "spending", "only": "Dubai" }),
        )
        .await;
    assert_eq!(block.data["currency"], json!("AED"));
    // The first with data, if the main one has none.
    let (_, block) = t
        .one(
            "spending on 7 October 2026",
            json!({ "show": "spending", "period": "7 October 2026" }),
        )
        .await;
    assert_eq!(block.data["currency"], json!("AED"), "{}", block.title);
}

#[tokio::test]
async fn balances_of_several_currencies_unknown_ones_and_a_deposit() {
    let t = three_currencies();
    let (out, block) = t
        .one(
            "balances on 31 October 2026",
            json!({ "show": "balances", "period": "31 October 2026" }),
        )
        .await;
    assert_eq!(block.kind, BlockKind::Table);
    let rows = block.data["rows"].as_array().unwrap();
    let row = |name: &str, currency: &str| {
        let mut found = rows
            .iter()
            .filter(|r| r["name"] == name && r["currency"] == currency);
        found
            .next()
            .unwrap_or_else(|| panic!("{name} {currency}: {rows:?}"))["v0"]
            .clone()
    };
    // 100 - 10 - 20 - 5 + 8 - 50 on the account, 1000 + 50 after the typed day on the deposit.
    assert_eq!(row("Everyday", "USD"), json!(23.0));
    assert_eq!(row("Gold", "USD"), json!(1050.0));
    assert_eq!(row("Cash box", "USD"), json!("unknown"));
    assert_eq!(row("Total", "USD"), json!(1073.0));
    assert_eq!(row("Total", "AED"), json!(-700.0));
    assert_eq!(row("Total", "KWD"), json!(5.891));
    assert_eq!(rows.iter().filter(|r| r["name"] == "Total").count(), 3);
    let notes = block.data["notes"].to_string();
    assert!(
        notes.contains("Not exact: the balance of Cash box is unknown."),
        "{notes}"
    );
    assert!(
        out.contains("Cash box: unknown") && out.contains("Total KWD: 5.891 KWD"),
        "{out}"
    );
    assert!(!out.contains("Total: ") && !out.contains("1778"), "{out}");

    // A chart or a number: one block per currency.
    let (_, blocks) = t
        .report(
            "balances on 31 October 2026 as a chart",
            json!({ "show": "balances", "as": "chart", "period": "31 October 2026" }),
        )
        .await;
    let currencies: Vec<&Value> = blocks.iter().map(|b| &b.data["currency"]).collect();
    assert_eq!(currencies, [&json!("USD"), &json!("AED"), &json!("KWD")]);
    let usd = &blocks[0].data;
    let at = usd["labels"]
        .as_array()
        .unwrap()
        .iter()
        .position(|l| l == "Cash box");
    assert_eq!(usd["series"][0]["values"][at.unwrap()], Value::Null);
    assert_eq!(usd["total"], json!(1073.0));

    // By month: the unknown account is left out and named, the deposit before its first value.
    let (_, blocks) = t
        .report(
            "my balances from September to November 2026",
            json!({ "show": "balances", "as": "chart" }),
        )
        .await;
    let usd = &blocks[0].data;
    assert_eq!(usd["type"], json!("line"));
    // September: only the account. October: 23 + 1050. November: 20 + 1050.
    assert_eq!(usd["series"][0]["values"], json!([100.0, 1073.0, 1070.0]));
    let notes = usd["notes"].to_string();
    assert!(
        notes.contains("the balance of Cash box is unknown"),
        "{notes}"
    );
    assert!(
        notes.contains("Gold is left out before its first typed balance."),
        "{notes}"
    );

    // A deposit typed long ago is said.
    let (_, block) = t
        .one(
            "balance of Gold on 30 November 2026",
            json!({ "show": "balances", "only": "Gold", "period": "30 November 2026" }),
        )
        .await;
    assert_eq!(block.kind, BlockKind::Metric);
    assert_eq!(block.data["items"][0]["value"], json!(1050.0));
    assert!(
        block.data["notes"]
            .to_string()
            .contains("Includes Gold, last typed on 15 Oct 2026."),
        "{}",
        block.data["notes"]
    );
    let (_, block) = t
        .one(
            "balance of the Cash box today",
            json!({ "show": "balances", "only": "Cash box" }),
        )
        .await;
    assert_eq!(block.data["items"][0]["value"], json!("unknown"));
}

#[tokio::test]
async fn the_result_of_one_month_has_everything_and_stays_short() {
    let t = three_currencies();
    t.act(
        "save_budget",
        json!({ "category": "Groceries", "currency": "USD", "limit": 5 }),
    );
    let (out, _) = t
        .one("spending in October 2026", json!({ "show": "spending" }))
        .await;
    for part in [
        "report: spending, by category, 2026-10-01 to 2026-10-31, USD.",
        "Total spent: 29.00 USD.",
        "- Transport: 20.00 USD",
        "2026-10: income 0.00 USD, spent 29.00 USD, income minus spent -29.00 USD.",
        "No data for the month before (2026-09).",
        "Budgets in 2026-10:",
        "- Groceries: spent 12.00 USD of 5.00 USD, 7.00 USD over",
        "Over budget in 2026-10: Groceries.",
        "Moved between own accounts, not spending: 50.00 USD into Gold.",
        "No doubts about the data.",
    ] {
        assert!(out.contains(part), "{part}: {out}");
    }
    // A day isn't a month: nothing of the month beside it.
    let (out, _) = t
        .one(
            "spending on 2 October 2026",
            json!({ "show": "spending", "period": "2 October 2026" }),
        )
        .await;
    assert!(
        !out.contains("Budgets") && !out.contains("month before"),
        "{out}"
    );
    let (out, _) = t
        .one(
            "spending in November 2026 by shop",
            json!({ "show": "spending", "by": "shop" }),
        )
        .await;
    assert!(
        out.contains("Month before (2026-10): income 0.00 USD, spent 29.00 USD."),
        "{out}"
    );
    assert!(
        out.contains("Categories:\n- Groceries: 3.00 USD, month before 12.00 USD"),
        "{out}"
    );

    // 30 categories with long names, budgets and many shops.
    let t = T::new();
    let account = t.account(json!({ "name": "Everyday" }));
    let mut total = 0;
    for n in 0..30 {
        let name = format!("A category with a long long name, number {n:02}");
        t.act("save_category", json!({ "name": name, "type": "expense" }));
        t.act(
            "save_budget",
            json!({ "category": name, "currency": "USD", "limit": 100 + n }),
        );
        for month in ["09", "10"] {
            t.pay(
                account,
                &format!("2026-{month}-05"),
                &format!("Shop {n}"),
                -f64::from(n + 1),
                &name,
            );
        }
        total += i64::from(n + 1) * 100;
    }
    for by in ["category", "shop"] {
        let (out, _) = t
            .one(
                "spending in October 2026",
                json!({ "show": "spending", "by": by }),
            )
            .await;
        assert!(out.chars().count() <= 3000, "{}", out.chars().count());
        assert!(
            out.contains(&exact(total, "USD")) && out.contains(" more"),
            "{out}"
        );
        // The largest stays, the smallest goes first, and the doubts are last.
        assert!(out.contains(": 30.00 USD"), "{out}");
        assert!(!out.contains(": 1.00 USD, month before"), "{out}");
        assert!(out.ends_with("No doubts about the data."), "{out}");
    }
}

#[tokio::test]
async fn a_missing_statement_is_a_doubt_only_in_its_period() {
    let (t, _, ids) = sam();
    for (name, start, end, opening, closing) in [
        ("a.csv", "2026-03-01", "2026-03-31", 100, 200),
        ("b.csv", "2026-05-01", "2026-05-31", 900, 950),
    ] {
        t.f.1
            .with_conn(|c| {
                c.execute(
                    "INSERT INTO fin_statements (workspace, account_id, file_name, file_sha256, period_start, period_end, opening_minor, closing_minor, status, created_at)
                     VALUES ('/ws', ?1, ?2, ?2, ?3, ?4, ?5, ?6, 'verified', 0)",
                    params![ids["bank"], name, start, end, opening, closing],
                )
            })
            .unwrap();
    }
    let (out, block) = t
        .one("spending in April 2026", json!({ "show": "spending" }))
        .await;
    assert!(
        out.contains("1 thing may still change these numbers"),
        "{out}"
    );
    assert!(block.data["doubts"][0]
        .as_str()
        .unwrap()
        .contains("Everyday Account"));
    let (out, block) = t
        .one("spending in October 2026", json!({ "show": "spending" }))
        .await;
    assert!(out.ends_with("No doubts about the data."), "{out}");
    assert_eq!(block.data["doubts"], json!([]));
}

#[test]
fn words_name_periods() {
    let range = |from: &str, to: &str| Some((from.to_string(), to.to_string(), false));
    let two = |from: &str, to: &str| Some((from.to_string(), to.to_string(), true));
    // A Friday, 1 January.
    let new_year = "2027-01-01";
    // A Wednesday.
    let later = "2026-12-30";
    for (today, words, want) in [
        (
            later,
            "what did I spend yesterday?",
            range("2026-12-29", "2026-12-29"),
        ),
        (later, "on 3 December", range("2026-12-03", "2026-12-03")),
        (
            later,
            "on 2026-11-05 please",
            range("2026-11-05", "2026-11-05"),
        ),
        (later, "this week", range("2026-12-28", "2026-12-30")),
        (later, "last week", range("2026-12-21", "2026-12-27")),
        (later, "this month", range("2026-12-01", "2026-12-30")),
        (later, "this year", range("2026-01-01", "2026-12-30")),
        (later, "last month", range("2026-11-01", "2026-11-30")),
        (later, "last year", range("2025-01-01", "2025-12-31")),
        (
            later,
            "the last 3 months",
            range("2026-10-01", "2026-12-30"),
        ),
        (later, "past six months", range("2026-07-01", "2026-12-30")),
        (later, "since August", range("2026-08-01", "2026-12-30")),
        (later, "since 3 December", range("2026-12-03", "2026-12-30")),
        (
            later,
            "August to November",
            range("2026-08-01", "2026-11-30"),
        ),
        (
            later,
            "from August until November 2025",
            range("2025-08-01", "2025-11-30"),
        ),
        (
            later,
            "between March and June",
            range("2026-03-01", "2026-06-30"),
        ),
        (later, "in October", range("2026-10-01", "2026-10-31")),
        (later, "in may", range("2026-05-01", "2026-05-31")),
        (later, "March 2025", range("2025-03-01", "2025-03-31")),
        (
            later,
            "October and November",
            two("2026-10-01", "2026-11-30"),
        ),
        (
            later,
            "September vs October",
            two("2026-09-01", "2026-10-31"),
        ),
        (
            later,
            "this month and last month",
            two("2026-11-01", "2026-12-30"),
        ),
        (later, "in 2025", range("2025-01-01", "2025-12-31")),
        (later, "may I see my spending", None),
        (later, "show the market", None),
        (later, "and by shop?", None),
        (later, "I paid 2025 for it", None),
        (new_year, "this year", range("2027-01-01", "2027-01-01")),
        (new_year, "last month", range("2026-12-01", "2026-12-31")),
        (new_year, "last 3 months", range("2026-11-01", "2027-01-01")),
        (new_year, "this month", range("2027-01-01", "2027-01-01")),
        (new_year, "this week", range("2026-12-28", "2027-01-01")),
        (new_year, "last week", range("2026-12-21", "2026-12-27")),
        (new_year, "yesterday", range("2026-12-31", "2026-12-31")),
        (new_year, "last year", range("2026-01-01", "2026-12-31")),
        (new_year, "since August", range("2026-08-01", "2027-01-01")),
        (
            new_year,
            "August to November",
            range("2026-08-01", "2026-11-30"),
        ),
        (
            new_year,
            "December and January",
            two("2026-12-01", "2027-01-31"),
        ),
        (
            new_year,
            "November to January",
            range("2026-11-01", "2027-01-31"),
        ),
    ] {
        // These are forms of the model's `period` only: a message leaves them to it.
        let model_only = [
            "on 3 December",
            "on 2026-11-05 please",
            "past six months",
            "since 3 December",
            "from August until November 2025",
            "this month and last month",
        ]
        .contains(&words);
        if model_only {
            assert_eq!(period_in(words, today, &[]), None, "{words}");
        }
        let got = match model_only {
            true => in_words(words, today),
            false => period_in(words, today, &[]),
        };
        let got = got.map(|p| (p.from, p.to, p.two.is_some()));
        assert_eq!(got, want, "{words} on {today}");
    }
    for (words, from) in [
        ("May", "2026-05-01"),
        ("2025", "2025-01-01"),
        ("2026-11", "2026-11-01"),
    ] {
        assert_eq!(in_words(words, later).unwrap().from, from, "{words}");
    }
    let label = |words: &str| period_in(words, later, &[]).unwrap().label(later);
    assert_eq!(label("this month"), "December 2026");
    assert_eq!(label("last year"), "2025");
    assert_eq!(label("this week"), "28 Dec 2026 to 30 Dec 2026");
    assert_eq!(label("December and January"), "January and December 2026");
    assert_eq!(
        label("November to January"),
        "November 2025 to January 2026"
    );
}

#[tokio::test]
async fn from_an_account_is_not_part_of_the_name() {
    for (message, args, name, account) in [
        (
            "Coffee 4 from Everyday",
            json!({ "name": "Coffee from Everyday", "amount": 4 }),
            "Coffee",
            "Everyday",
        ),
        (
            "Coffee 4 from my Everyday Account",
            json!({ "name": "Coffee from my Everyday Account", "amount": 4 }),
            "Coffee",
            "Everyday",
        ),
        // The model gives the account in its own argument.
        (
            "Coffee 4 from Everyday",
            json!({ "name": "Coffee", "amount": 4, "account": "Everyday" }),
            "Coffee",
            "Everyday",
        ),
        // The account's name is longer than what the user says.
        (
            "Tea 4 from Salary",
            json!({ "name": "Tea from Salary", "amount": 4 }),
            "Tea",
            "Salary account",
        ),
        // No such account: the name stays.
        (
            "Coffee from Nero 4 from Everyday",
            json!({ "name": "Coffee from Nero", "amount": 4, "account": "Everyday" }),
            "Coffee from Nero",
            "Everyday",
        ),
    ] {
        let t = T::new();
        t.account(json!({ "name": "Everyday" }));
        t.account(json!({ "name": "Salary account" }));
        let turn = turn("1", Script::new([]));
        turn.said(&format!("I spent: {message}"));
        let mut args = args;
        args["direction"] = json!("out");
        args["category"] = Value::Null;
        call(&t.env(), &turn, "add_transaction", args.clone())
            .await
            .unwrap_or_else(|e| panic!("{message} {args}: {}", e.text));
        let all = t.f.0.query(
            &t.f.1,
            "transactions",
            json!({ "filter": {}, "offset": 0, "limit": 9 }),
        );
        let row = all.unwrap()["rows"][0].clone();
        assert_eq!(row["name"], json!(name), "{message} {args}");
        assert_eq!(row["account"], json!(account), "{message} {args}");
    }
}

#[tokio::test]
async fn from_a_deposit_still_shows_the_form() {
    let t = T::new();
    t.account(json!({ "name": "Everyday" }));
    t.account(json!({ "name": "Gold", "type": "investment" }));
    let asked = Script::new([]);
    let turn = turn("1", asked.clone());
    turn.said("spent 4 on coffee from Gold");
    let args = json!({ "name": "coffee from Gold", "amount": 4, "direction": "out" });
    call(&t.env(), &turn, "add_transaction", args)
        .await
        .unwrap_err();
    assert_eq!(asked.count(), 1);
    let ask = format!("{:?}", asked.asked.lock().unwrap()[0]);
    assert!(ask.contains("moved to or from Gold"), "{ask}");
}

#[tokio::test]
async fn a_report_offers_a_budget_as_the_month_did() {
    let (t, _, _) = sam();
    let turn = turn("1", Script::new([]));
    let steps = next_steps(&t.env(), &turn, &[("report".to_string(), true)]);
    let texts: Vec<&str> = steps.iter().map(|s| s.text.as_str()).collect();
    assert!(texts.len() <= 2, "{texts:?}");
    assert!(texts.contains(&"Set a budget for Rent"), "{texts:?}");
}

/// Every case on 30 December 2026, a Wednesday, but where the row says otherwise. `Some`: from,
/// to and whether it is two months beside each other. `None`: zanto reads no period.
#[test]
fn a_period_is_read_only_if_every_word_about_time_is_part_of_it() {
    let range = |from: &str, to: &str| Some((from.to_string(), to.to_string(), false));
    let two = |from: &str, to: &str| Some((from.to_string(), to.to_string(), true));
    let names = ["October Cafe", "May Store", "Everyday"].map(String::from);
    let none = None;
    let model_only = [
        "since the month before last",
        "from August to last month",
        "from August until now",
        "from August to today",
        "this month last year",
        "October last year",
        "October vs last month",
        "compare October with November",
        "this month compared to last month",
        "from 5 to 12 November",
        "between 5 and 12 November",
        "November 5 to 12",
        "5-12 November",
        "from 1 November to 15 November",
        "past 2 weeks",
        "2 months ago",
        "a week ago",
        "3 days ago",
        "the month before last",
        "the day before yesterday",
        "on 25.12.2026",
        "twice a week, in October",
        "August - November",
        "August – November",
        "after tax, my income in October",
    ];
    for (words, want) in [
        ("since last month", range("2026-11-01", "2026-12-30")),
        ("since last week", range("2026-12-21", "2026-12-30")),
        ("since last year", range("2025-01-01", "2026-12-30")),
        ("since 2025", range("2025-01-01", "2026-12-30")),
        ("since yesterday", range("2026-12-29", "2026-12-30")),
        (
            "since the month before last",
            range("2026-10-01", "2026-12-30"),
        ),
        (
            "from August to last month",
            range("2026-08-01", "2026-11-30"),
        ),
        ("from August until now", range("2026-08-01", "2026-12-30")),
        ("from August to today", range("2026-08-01", "2026-12-30")),
        (
            "from November 2025 to January",
            range("2025-11-01", "2026-01-31"),
        ),
        ("this month last year", range("2025-12-01", "2025-12-31")),
        ("October last year", range("2025-10-01", "2025-10-31")),
        ("October vs last month", two("2026-10-01", "2026-11-30")),
        (
            "compare October with November",
            two("2026-10-01", "2026-11-30"),
        ),
        (
            "compare October to November",
            two("2026-10-01", "2026-11-30"),
        ),
        (
            "this month compared to last month",
            two("2026-11-01", "2026-12-30"),
        ),
        ("from 5 to 12 November", range("2026-11-05", "2026-11-12")),
        (
            "between 5 and 12 November",
            range("2026-11-05", "2026-11-12"),
        ),
        ("November 5 to 12", range("2026-11-05", "2026-11-12")),
        ("5-12 November", range("2026-11-05", "2026-11-12")),
        (
            "from 1 November to 15 November",
            range("2026-11-01", "2026-11-15"),
        ),
        ("last December", range("2025-12-01", "2025-12-31")),
        ("last March", range("2026-03-01", "2026-03-31")),
        ("last 30 days", range("2026-12-01", "2026-12-30")),
        ("past 2 weeks", range("2026-12-17", "2026-12-30")),
        ("the last 2 years", range("2025-01-01", "2026-12-30")),
        ("last quarter", range("2026-07-01", "2026-09-30")),
        ("this quarter", range("2026-10-01", "2026-12-30")),
        ("2 months ago", range("2026-10-01", "2026-10-31")),
        ("a week ago", range("2026-12-21", "2026-12-27")),
        ("3 days ago", range("2026-12-27", "2026-12-27")),
        ("the month before last", range("2026-10-01", "2026-10-31")),
        (
            "the day before yesterday",
            range("2026-12-28", "2026-12-28"),
        ),
        ("compare 2025 and 2026", range("2025-01-01", "2026-12-30")),
        ("2025 vs 2026", range("2025-01-01", "2026-12-30")),
        ("on 25.12.2026", range("2026-12-25", "2026-12-25")),
        (
            "spending by month last year",
            range("2025-01-01", "2025-12-31"),
        ),
        ("month by month in 2025", range("2025-01-01", "2025-12-31")),
        (
            "twice a week, in October",
            range("2026-10-01", "2026-10-31"),
        ),
        ("this week's shopping", range("2026-12-28", "2026-12-30")),
        ("August - November", range("2026-08-01", "2026-11-30")),
        ("August – November", range("2026-08-01", "2026-11-30")),
        ("May and June", two("2026-05-01", "2026-06-30")),
        ("March payments vs April", None),
        ("March vs April payments", two("2026-03-01", "2026-04-30")),
        ("May spending last year", None),
        ("the top 5 October payments", None),
        ("spending by October", None),
        ("up to today", None),
        ("spending until today", None),
        (
            "spending at October Cafe last month",
            range("2026-11-01", "2026-11-30"),
        ),
        (
            "after tax, my income in October",
            range("2026-10-01", "2026-10-31"),
        ),
        // Words that are not a period.
        ("may I see my spending", none.clone()),
        ("and may I see my spending", none.clone()),
        ("May I have it", none.clone()),
        ("we march to the shop", none.clone()),
        ("march me through my spending", none.clone()),
        ("spending at October Cafe", none.clone()),
        ("how much at May Store", none.clone()),
        ("spending at April", none.clone()),
        ("my second account", none.clone()),
        ("a second coffee", none.clone()),
        ("week's shopping", none.clone()),
        ("monthly spending", none.clone()),
        ("spending by month", none.clone()),
        ("show the market", none.clone()),
        ("and by shop?", none.clone()),
        ("I paid 2025 for it", none.clone()),
        ("the decent marchpane", none.clone()),
        ("this account", none.clone()),
        ("the last one", none.clone()),
        ("what Jan paid me back", none.clone()),
        // A word about time is left over: the model's period counts.
        ("the last week of October", none.clone()),
        ("the first week of November", none.clone()),
        ("week's shopping in October", none.clone()),
        ("until March 2026", none.clone()),
        ("before March", none.clone()),
        ("after October", none.clone()),
        ("at the end of October", none.clone()),
        ("in mid November", none.clone()),
        ("this year except December", none.clone()),
        ("not in October", none.clone()),
        ("yesterday and last week", none.clone()),
        ("the last 3 months of 2025", none.clone()),
        ("October, November and December", none.clone()),
        ("next month", none.clone()),
        ("last summer and in 2025", none.clone()),
        ("on Friday last month", none.clone()),
        ("year to date", none.clone()),
        ("the past month", none.clone()),
    ] {
        let read = period_in(words, "2026-12-30", &names);
        let got = match model_only.contains(&words) {
            // Forms of the model's `period` only: a message leaves them to it.
            true => {
                assert_eq!(read, None, "{words}");
                in_words(words, "2026-12-30")
            }
            false => read,
        };
        let got = got.map(|p| (p.from, p.to, p.two.is_some()));
        assert_eq!(got, want, "{words}");
    }
    // "The last one that is over", said in December.
    let p = period_in("last December", "2025-12-10", &[]).unwrap();
    assert_eq!(
        (p.from.as_str(), p.to.as_str()),
        ("2024-12-01", "2024-12-31")
    );
}

#[tokio::test]
async fn a_period_that_is_not_understood_leaves_the_models_one() {
    let (t, _, _) = sam();
    let (_, block) = t
        .one(
            "my spending in the last week of October 2026",
            json!({ "show": "spending", "period": "2026-10-25 to 2026-10-31" }),
        )
        .await;
    assert!(
        block.title.contains("25 Oct 2026 to 31 Oct 2026"),
        "{}",
        block.title
    );
}

#[tokio::test]
async fn closed_accounts_count_on_the_days_that_they_held_something() {
    let t = T::new();
    let typed = |date: &str, amount: f64| json!({ "amount": amount, "date": date });
    let everyday = t.account(json!({ "name": "Everyday", "balance": typed("2026-05-01", 1000.0) }));
    let old = t.account(json!({ "name": "Old Bank", "balance": typed("2026-05-01", 500.0) }));
    let deposit = t.account(
        json!({ "name": "Deposit", "type": "investment", "balance": typed("2026-06-15", 9000.0) }),
    );
    // Held nothing on any day.
    let empty = t.account(json!({ "name": "Empty", "balance": typed("2026-05-01", 0.0) }));
    // Never typed: unknown, not 0, as on the Accounts page.
    let never = t.account(json!({ "name": "Wallet", "type": "cash" }));
    t.pay(never, "2026-05-02", "Found", 3.0, "Shopping");
    t.pay(never, "2026-05-03", "Gum", -3.0, "Shopping");
    // Never typed and never a payment: not listed once it is closed.
    let blank = t.account(json!({ "name": "Blank", "type": "cash" }));
    t.pay(old, "2026-11-01", "Closing", -500.0, "Shopping");
    t.pay(everyday, "2026-11-02", "Coffee", -4.0, "Groceries");
    t.account(
        json!({ "id": deposit, "name": "Deposit", "type": "investment",
        "balance": typed("2026-11-30", 0.0) }),
    );
    for id in [old, deposit, empty, never, blank] {
        t.act("close_account", json!({ "id": id }));
    }
    let page = |day: &str| {
        let all =
            t.f.0
                .query(&t.f.1, "accounts", json!({ "on": day }))
                .unwrap();
        cents(&all["totals"][0]["amount"])
    };
    let (_, block) = t
        .one(
            "balances in June and December 2026",
            json!({ "show": "balances", "as": "table" }),
        )
        .await;
    let rows = block.data["rows"].as_array().unwrap();
    let row = |name: &str| {
        let found = rows.iter().find(|r| r["name"] == name);
        let r = found.unwrap_or_else(|| panic!("{name}: {rows:?}"));
        (r["v0"].clone(), r["v1"].clone())
    };
    assert_eq!(row("Old Bank"), (json!(500.0), json!(0.0)));
    assert_eq!(row("Deposit"), (json!(9000.0), json!(0.0)));
    // Everyday, Old Bank, Deposit, the unknown one and the total: not the one that held nothing.
    assert_eq!(rows.len(), 5, "{rows:?}");
    assert_eq!(row("Wallet"), (json!("unknown"), json!("unknown")));
    let notes = block.data["notes"].to_string();
    assert!(
        notes.contains("Not exact: the balance of Wallet is unknown."),
        "{notes}"
    );
    let total = row("Total");
    assert_eq!(cents(&total.0), page("2026-06-30"));
    assert_eq!(cents(&total.1), page(&today()));
    assert_eq!(cents(&total.0), 1_050_000);

    // Each month end as the page has it.
    let (_, block) = t
        .one(
            "balances from June to November 2026",
            json!({ "show": "balances" }),
        )
        .await;
    let values = block.data["series"][0]["values"].as_array().unwrap();
    for (value, day) in values.iter().zip([
        "2026-06-30",
        "2026-07-31",
        "2026-08-31",
        "2026-09-30",
        "2026-10-31",
        "2026-11-30",
    ]) {
        assert_eq!(cents(value), page(day), "{day}");
    }
    // Today they all hold nothing: only what nobody knows is listed beside Everyday.
    let (_, block) = t
        .one(
            "balances today",
            json!({ "show": "balances", "as": "table" }),
        )
        .await;
    let names: Vec<&Value> = block.data["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["name"])
        .collect();
    assert_eq!(
        names,
        [&json!("Everyday"), &json!("Wallet"), &json!("Total")]
    );
}

#[tokio::test]
async fn from_an_account_only_where_its_name_ends() {
    let t = T::new();
    for name in ["Cash", "Everyday Account", "Visa", "Savings"] {
        t.account(json!({ "name": name }));
    }
    for (message, takes) in [
        ("lunch from Cash", Some("Cash")),
        ("lunch from Cash.", Some("Cash")),
        ("lunch from Cash, please", Some("Cash")),
        ("lunch from Cash 4", Some("Cash")),
        ("lunch from Cash yesterday", Some("Cash")),
        ("lunch from Cash on Monday", Some("Cash")),
        ("lunch from Cash for Ann", Some("Cash")),
        ("lunch from Everyday", Some("Everyday Account")),
        (
            "lunch from my Everyday Account today",
            Some("Everyday Account"),
        ),
        ("lunch from Cash Cafe", None),
        ("lunch from Everyday Deli", None),
        ("lunch from Visa Store", None),
        ("lunch from Savings Bank", None),
        ("lunch from the Cash Corner", None),
        ("lunch from Cash-Point", None),
        ("lunch from Cash & Carry", None),
    ] {
        let said = Said::new(today(), message.into(), vec![message.into()]);
        let found = ["Cash", "Everyday Account", "Visa", "Savings"]
            .into_iter()
            .find(|a| said.says_from(a));
        assert_eq!(found, takes, "{message}");
    }
    // The name stays and the account is asked.
    let asked = Script::new([]);
    let turn = turn("1", asked.clone());
    turn.said("spent 4: lunch from Cash Cafe");
    let args = json!({ "name": "lunch from Cash Cafe", "amount": 4, "direction": "out" });
    call(&t.env(), &turn, "add_transaction", args)
        .await
        .unwrap_err();
    let ask = format!("{:?}", asked.asked.lock().unwrap()[0]);
    assert!(ask.contains("lunch from Cash Cafe"), "{ask}");
}

#[test]
fn unknown_rows_that_are_cut_are_counted_not_added_as_nothing() {
    let parts = |known: usize, unknown: usize| {
        let row = |n: usize, value: Option<i64>| {
            (
                value,
                "USD".to_string(),
                format!("- {n}: {}", "x".repeat(200)),
            )
        };
        let rows = (0..known)
            .map(|n| row(n, Some(1_000_000 + n as i64)))
            .chain((0..unknown).map(|n| row(100 + n, None)));
        vec![Part {
            head: "Balances:".into(),
            summed: true,
            rows: rows.collect(),
        }]
    };
    // Unknown rows go first: 4 of the 7 are cut, and none counts as 0.
    let out = told(parts(10, 7), "");
    assert!(!out.contains("0.00 USD"), "{out}");
    assert!(out.contains("- and 4 more, 4 unknown"), "{out}");
    let out = told(parts(20, 3), "");
    assert!(out.contains(" USD and 3 unknown"), "{out}");
}

#[tokio::test]
async fn one_title_has_one_total() {
    let t = T::new();
    let account = t.account(json!({ "name": "Everyday" }));
    let now = today();
    let (first, last) = month_days(&now[..7]).unwrap();
    t.pay(account, &first, "Bakery", -10.0, "Groceries");
    t.pay(account, &last, "Market", -100.0, "Groceries");
    t.pay(account, &last, "Employer", 50.0, "Salary");
    t.act(
        "save_budget",
        json!({ "category": "Groceries", "currency": "USD", "limit": 500 }),
    );
    // On the last day of a month nothing is later.
    let (spent, income) = match now == last {
        true => ("110.00", "50.00"),
        false => ("10.00", "0.00"),
    };
    let (out, block) = t
        .one("spending this month", json!({ "show": "spending" }))
        .await;
    assert_eq!(
        cents(&block.data["total"]),
        spent.replace('.', "").parse::<i64>().unwrap()
    );
    for part in [
        format!("Total spent: {spent} USD."),
        format!("income {income} USD, spent {spent} USD"),
        format!("- Groceries: spent {spent} USD of 500.00 USD"),
    ] {
        assert!(out.contains(&part), "{part}: {out}");
    }
}

#[tokio::test]
async fn an_only_that_is_a_time_or_not_said_is_dropped() {
    let (t, _, _) = sam();
    for (message, only) in [
        ("spending this month", "this month"),
        ("spending in May 2026", "May"),
        ("my weekly spending", "weekly"),
        ("spending in October 2026", "Travel"),
    ] {
        let args = json!({ "show": "spending", "only": only });
        let (out, blocks) = t.report(message, args).await;
        out.unwrap_or_else(|e| panic!("{message}: {e}"));
        for block in blocks {
            assert!(!block.title.contains(" on "), "{message}: {}", block.title);
        }
    }
    let args = json!({ "show": "spending", "only": "Yachts" });
    let (out, blocks) = t.report("spending on Yachts", args).await;
    assert!(out.unwrap_err().contains("There is no category"));
    assert!(blocks.is_empty());
}

#[test]
fn currencies_that_a_message_names() {
    let all = ["USD", "AED", "TRY", "ALL", "TOP"].map(String::from);
    let has = |c: &str| (Some(c.to_string()), None);
    let not = |c: &str| (None, Some(c.to_string()));
    for (text, want) in [
        ("spending in aed", has("AED")),
        ("spending in dollars", has("USD")),
        ("spending in EUR", not("EUR")),
        ("spending in eur", not("EUR")),
        ("my euros", not("EUR")),
        ("show £ spending", not("GBP")),
        ("in KWD please", not("KWD")),
        ("try to show all my top shops", (None, None)),
        ("spending in TRY", has("TRY")),
        ("spending in ALL", has("ALL")),
        ("my TOP spending", has("TOP")),
        ("SHOW ALL MY TOP SHOPS", (None, None)),
        ("the cup and the pen", (None, None)),
        ("USD and EUR", (Some("USD".into()), Some("EUR".into()))),
    ] {
        assert_eq!(named_currency(text, &all), want, "{text}");
    }
}

#[tokio::test]
async fn a_currency_that_no_account_has_is_said() {
    let t = three_currencies();
    for (show, message) in [
        ("spending", "spending in EUR in October 2026"),
        ("balances", "balances in EUR on 31 October 2026"),
        ("balances", "balances in EUR on 31 October 2026 as a chart"),
    ] {
        let args = json!({ "show": show, "period": "31 October 2026" });
        let (out, blocks) = t.report(message, args).await;
        let out = out.unwrap();
        assert!(out.contains("No account in EUR."), "{message}: {out}");
        for block in blocks {
            let notes = block.data["notes"].to_string();
            assert_eq!(notes.matches("No account in EUR.").count(), 1, "{message}");
        }
    }
}

/// (message, the model's `period`, what is shown on 30 December 2026). `None`: the default.
type Read = (&'static str, &'static str, Option<&'static str>);

#[track_caller]
fn shown(rows: &[Read]) {
    let today = "2026-12-30";
    let names = [
        "Everyday Account",
        "everyday",
        "Savings",
        "Groceries",
        "Eating out",
        "restaurants",
        "Netflix",
        "October Cafe",
        "May Fair",
        "No Frills",
    ]
    .map(String::from);
    let wrong: Vec<String> = rows
        .iter()
        .filter_map(|(message, model, want)| {
            let got = period_of(message, Some(model), today, &names).map(|p| p.label(today));
            (got.as_deref() != *want)
                .then(|| format!("{message} | {model} | {got:?}, not {want:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn the_message_wins_over_the_models_period_where_only_listed_words_stand_beside_it() {
    // The model is wrong in every row.
    const M: &str = "2024-01";
    let oct = Some("October 2026");
    let nov = Some("November 2026");
    let both = Some("October and November 2026");
    let since = Some("August to December 2026");
    let range = Some("August to October 2026");
    shown(&[
        ("Show my spending in October", M, oct),
        ("What did I spend last month?", M, nov),
        (
            "Show my income this year",
            M,
            Some("January to December 2026"),
        ),
        (
            "Spending by category for September",
            M,
            Some("September 2026"),
        ),
        ("Chart my expenses since August", M, since),
        ("How much did I spend from August to October?", M, range),
        ("Show spending in November 2025", M, Some("November 2025")),
        ("Show spending in November, 2025", M, Some("November 2025")),
        ("What did I spend last year?", M, Some("2025")),
        ("Spending this month", M, Some("December 2026")),
        ("Compare October and November spending", M, both),
        (
            "Show me the last 3 months of spending by month",
            M,
            Some("October to December 2026"),
        ),
        ("Income in March 2026", M, Some("March 2026")),
        (
            "How much went on groceries in August?",
            M,
            Some("August 2026"),
        ),
        ("Show my budgets for November", M, nov),
        ("What did I spend yesterday?", M, Some("29 Dec 2026")),
        (
            "What did I spend last week?",
            M,
            Some("21 Dec 2026 to 27 Dec 2026"),
        ),
        ("Show spending in 2025", M, Some("2025")),
        (
            "Spending in the last quarter",
            M,
            Some("July to September 2026"),
        ),
        ("My spending in May", M, Some("May 2026")),
        (
            "spending between September and November",
            M,
            Some("September to November 2026"),
        ),
        ("October spending", M, oct),
        ("October's spending, please", M, oct),
        ("May spending as a table", M, Some("May 2026")),
        ("spending in October by category", M, oct),
        ("spending in October in a chart", M, oct),
        ("spending last month per shop", M, nov),
        ("what about October?", M, oct),
        ("and last month?", M, nov),
        ("spending in October on groceries", M, oct),
        ("how much did I spend on restaurants last month", M, nov),
        ("spending at Netflix last year", M, Some("2025")),
        ("spending at October Cafe last month", M, nov),
        ("spending from my Everyday Account in October", M, oct),
        ("income into Savings in October", M, oct),
        ("spending from Savings last month", M, nov),
        (
            "How much did groceries cost me in August?",
            M,
            Some("August 2026"),
        ),
        ("balances today", M, Some("30 Dec 2026")),
        ("spending in dollars in October", M, oct),
        ("spending in October in AED", M, oct),
        ("spending this year", M, Some("January to December 2026")),
        ("how much went out in October", M, oct),
        ("spending at No Frills last month", M, nov),
        ("What did I spend in January?", M, Some("January 2026")),
        ("spending in February", M, Some("February 2026")),
        ("Show my June spending", M, Some("June 2026")),
        ("expenses for April", M, Some("April 2026")),
        ("income for July", M, Some("July 2026")),
        (
            "how much did I earn in September",
            M,
            Some("September 2026"),
        ),
        ("What did I spend in 2024?", M, Some("2024")),
        ("spending today", M, Some("30 Dec 2026")),
        ("Show today's spending", M, Some("30 Dec 2026")),
        ("spending this week", M, Some("28 Dec 2026 to 30 Dec 2026")),
        (
            "this week's spending",
            M,
            Some("28 Dec 2026 to 30 Dec 2026"),
        ),
        ("spending this quarter", M, Some("October to December 2026")),
        ("income last year", M, Some("2025")),
        ("balances last month", M, Some("November 2026")),
        ("budgets this month", M, Some("December 2026")),
        (
            "spending in the last 7 days",
            M,
            Some("24 Dec 2026 to 30 Dec 2026"),
        ),
        ("spending last 30 days", M, Some("December 2026")),
        (
            "spending for the last 6 months",
            M,
            Some("July to December 2026"),
        ),
        (
            "spending in the last two weeks",
            M,
            Some("17 Dec 2026 to 30 Dec 2026"),
        ),
        (
            "income in the last 2 years",
            M,
            Some("January 2025 to December 2026"),
        ),
        ("spending since March", M, Some("March to December 2026")),
        (
            "spending since last month",
            M,
            Some("November to December 2026"),
        ),
        (
            "spending since 2025",
            M,
            Some("January 2025 to December 2026"),
        ),
        (
            "income since January 2026",
            M,
            Some("January to December 2026"),
        ),
        ("spending from March to May", M, Some("March to May 2026")),
        (
            "spending between June and August",
            M,
            Some("June to August 2026"),
        ),
        ("spending May to July", M, Some("May to July 2026")),
        (
            "October vs November spending",
            M,
            Some("October and November 2026"),
        ),
        (
            "spending in October and November",
            M,
            Some("October and November 2026"),
        ),
        (
            "compare 2025 and 2026",
            M,
            Some("January 2025 to December 2026"),
        ),
        (
            "spending from 2025 to 2026",
            M,
            Some("January 2025 to December 2026"),
        ),
        ("my expenses in August 2025", M, Some("August 2025")),
        ("chart of spending in March", M, Some("March 2026")),
        ("table of income in April", M, Some("April 2026")),
        ("total spending in July", M, Some("July 2026")),
        ("spending in June by category", M, Some("June 2026")),
        ("monthly spending in 2025", M, Some("2025")),
        ("spending per month in 2025", M, Some("2025")),
        (
            "spending by month since June",
            M,
            Some("June to December 2026"),
        ),
        ("spending in October per week", M, Some("October 2026")),
        ("how much did I spend last May", M, Some("May 2026")),
        ("spending this May", M, Some("May 2026")),
        (
            "how much did we spend at restaurants in August",
            M,
            Some("August 2026"),
        ),
        ("May spending", M, Some("May 2026")),
        ("spending in March", M, Some("March 2026")),
        (
            "Make a chart of my spending per month for the last 20 months",
            M,
            Some("May 2025 to December 2026"),
        ),
        (
            "spending per month for the last 20 months",
            M,
            Some("May 2025 to December 2026"),
        ),
        (
            "spending by month over the last 8 months",
            M,
            Some("May to December 2026"),
        ),
        (
            "spending monthly for the last 2 years",
            M,
            Some("January 2025 to December 2026"),
        ),
    ]);
}

#[test]
fn a_word_beside_the_period_that_is_not_listed_leaves_it_to_the_model() {
    // The message's own words would show something else.
    let m = Some("March 2024");
    let rows: Vec<Read> = [
        "spending without December",
        "spending, not in December",
        "spending skip December",
        "spending, skip December",
        "spending minus December",
        "spending apart from December",
        "apart from December, what did I spend?",
        "apart from Savings in December",
        "spending everything but December",
        "show everything but December",
        "spending but for December",
        "spending except October",
        "spending except for October",
        "spending except in October",
        "spending except groceries in October",
        "spending other than November",
        "spending excluding the October payments",
        "spending without the month of December",
        "spending from August till date",
        "spending August onwards",
        "spending from August onwards",
        "spending from August upto now",
        "spending from August",
        "spending up to October",
        "spending until October",
        "spending before October",
        "spending after October",
        "spending by October",
        "spending Augus to November",
        "spending October and Novembr",
        "spending November '25",
        "spending this month and last",
        "spending this month, and last month too",
        "spending this year excluding June",
        "December excluded",
        "spending October excluded",
        "October spending excluded",
        "spending in December skipped",
        "spending in October minus rent",
        "spending in October without rent",
        "spending in October 500",
        "spending in October week 2",
        "spending in the first week of November",
        "spending in the last week of October",
        "spending at the end of October",
        "spending in mid November",
        "spending in early November",
        "spending - December",
        "spending -December",
        "spending !December is no period",
        "spending not December",
        "spending sans December",
        "spending barring December",
        "spending outside December",
        "spending besides December",
        "spending blorp December",
        "spending December blorp",
        "spending zibber last month",
        "spending last month zibber",
        "spending wexcept October",
        "leave out December",
        "ignore December",
        "forget last month",
        "spending in every month but December",
        "spending in October or thereabouts",
        "spending December–ish",
        "spending at Blorp Diner last month",
        "October, November and December",
        "not last month, October",
        "spending on Friday last month",
        "spending next month",
        // A negation anywhere, also beside words that would do.
        "don't show December",
        "don’t show December",
        "dont show December",
        "I didn't ask, show December",
        "spending in October, except the rent",
        "spending in October, not the rent",
        "spending in October, but no rent",
        "never mind rent, show October",
        "other than rent, what did I spend in October",
        "apart from rent, spending in October",
        "skip the rent: spending in October",
        "ignore the rent, show October",
        "excluding rent, show October",
        "minus the rent, what did I spend last month",
        "March last year",
        "spending March last year",
        "Table of what I spent on 5 October",
        "spending from October through November",
        "spending August till today",
        "spending over the past two months",
        "spending for the month of October",
        "spending May, June and July",
        "show me March, April and May spending",
        "my spending March, April",
        "spending March, April, May",
        "spending march & april",
        "spending in June - 2025",
        "spending in November - 2025",
        "spending in November – 2025",
        "spending June - 2024",
        "spending in Nov 25",
        "spending for May 25",
        "spending in the month of May 25",
        "spending in Dec 24",
        "spending for Sept 24",
        "spending in Jan 26",
        "spending for March 25",
        "spending Jan-Mar 25",
        "spending Nov 24 to Feb 25",
        "spending Aug '25 to Oct '25",
        "spending Dec '25",
        "2025 spending in May",
        "2025 expenses for June",
        "spending in May without Cash",
        "spending from August to date",
        "spending from August to present",
        "spending from August till present",
        "spending from March on",
        "spending August and after",
        "spending August and later",
        "spending August forward",
        "spending starting August",
        "spending from August so far",
        "spending from 1st August till date",
        "spending from 5 December onwards",
        "spending prior to March",
        "how much did I pay March last year",
        "spending March a year ago",
        "March, last year",
        "last year March",
        "payments march this year",
        "March last year to now",
        "what did I spend in May last year",
        "spending from Augus to November",
        "spending from August to Novemebr",
        "spending from August untill now",
        "spending from 1 Novemebr to 15 December",
        "spending in Ocotber last year",
        "this and last month",
        "this November vs last November",
        "spending aside from December",
        "spending leaving out December",
        "spending ignoring December",
        "spending no December",
        "every month except for December",
        "spending outside of December",
        "spending save for December",
        "the first of last month",
        "spending on the fifth of November",
        "spending in 2000 AED",
        "I'd like my June spending",
        "list my payments from June",
        "spending per category in June",
        "how does October compare to November",
        "is my November spending higher than October",
        "How much money did I have at the end of September?",
        "spending in Oct-Nov",
        "spending in mid-October",
        "spending in October yesterday",
        "spending in Sept",
        "spending on Monday in October",
    ]
    .into_iter()
    .map(|message| (message, "2024-03", m))
    .collect();
    assert!(rows.len() >= 80, "{}", rows.len());
    shown(&rows);
    // A period of the model that can't be read either is the default.
    shown(&[
        ("spending without December", "except December", None),
        ("spending without December", "until March", None),
        ("spending without December", "", None),
    ]);
}

#[test]
fn an_open_end_of_the_model_is_since() {
    let since = Some("August to December 2026");
    shown(&[
        ("show it", "August 2026 to present", since),
        ("show it", "August to now", since),
        ("show it", "August 2026 - present", since),
        ("show it", "2026-08..present", since),
        ("show it", "August to date", since),
        ("show it", "from August till date", since),
        ("show it", "August onwards", since),
        ("show it", "From August onward", since),
        ("show it", "since August onwards", since),
        ("show it", "August until now", since),
        ("show it", "August up to now", since),
        ("show it", "since August", since),
        ("show it", "since 2026-08", since),
        // The examples of the error are all read.
        ("show it", "2026-08", Some("August 2026")),
        ("show it", "last month", Some("November 2026")),
        (
            "show it",
            "2026-08..2026-10",
            Some("August to October 2026"),
        ),
        // Still unreadable.
        ("show it", "onwards", None),
        ("show it", "Augus onwards", None),
        ("show it", "before August", None),
        ("show it", "all time", None),
    ]);
}

#[tokio::test]
async fn an_unreadable_period_of_the_model_is_sent_back_once() {
    let (t, _, _) = sam();
    // What the model sends in turn, in one answer. None: it is sent back. Else the title's
    // end, and whether the block says that the time wasn't understood.
    type Try = (Option<&'static str>, Option<(&'static str, bool)>);
    let rows: [(&str, &[Try]); 6] = [
        (
            "spending around October",
            &[
                (Some("Augus"), None),
                (Some("2026-08"), Some(("August 2026", true))),
            ],
        ),
        (
            "spending around October",
            &[(Some("Augus"), None), (Some("Augus"), Some(("", true)))],
        ),
        (
            "spending around October",
            &[(Some("Augus"), None), (None, Some(("", true)))],
        ),
        // The message names no time: nothing to say.
        (
            "show my spending",
            &[(Some("all time"), None), (None, Some(("", false)))],
        ),
        // The user's own words were read: the model's don't matter.
        (
            "spending in October 2026",
            &[(Some("Augus"), Some(("October 2026", false)))],
        ),
        ("show it", &[(None, Some(("", false)))]),
    ];
    let newest = t.one("show it", json!({ "show": "spending" })).await.1;
    let newest = newest.title.rsplit(", ").next().unwrap().to_string();
    for show in ["spending", "budgets", "balances"] {
        for (message, tries) in rows {
            let cards = Arc::new(Cards::default());
            let mut turn = turn("1", Script::new([]));
            turn.events = cards.clone();
            turn.said(message);
            for (period, want) in tries {
                let args = json!({ "show": show, "period": period });
                let out = call(&t.env(), &turn, "report", args).await;
                let blocks = std::mem::take(&mut *cards.0.lock().unwrap());
                let Some((title, misread)) = want else {
                    let text = out.unwrap_err().text;
                    let given = period.unwrap_or_default();
                    assert_eq!(
                        text,
                        format!(
                            "zanto can't read the period \"{given}\". Send it like \"2026-08\", \
                             \"last month\" or \"2026-08..2026-10\"."
                        )
                    );
                    assert!(blocks.is_empty());
                    continue;
                };
                let out = out.unwrap().to_string();
                let block = &blocks[0];
                let notes = block.data["notes"].to_string();
                assert_eq!(
                    notes.contains("I didn't understand the time you asked for."),
                    *misread,
                    "{show} {period:?}: {notes}"
                );
                assert_eq!(out.contains("I didn't understand"), *misread, "{out}");
                if show == "spending" {
                    let title = if title.is_empty() { &newest } else { *title };
                    assert!(block.title.ends_with(title), "{}", block.title);
                }
                if show == "spending" && *misread {
                    let shown = if title.is_empty() { &newest } else { *title };
                    let note = format!("Shown: {shown}. I didn't understand");
                    assert!(notes.contains(&note) && out.contains(&note), "{notes}");
                }
            }
        }
    }
    // Nothing found: the answer says it too.
    let (t, turn) = (T::new(), turn("1", Script::new([])));
    let id = t.account(json!({ "name": "Everyday" }));
    t.pay(id, "2026-05-03", "Grocer", -8.0, "Groceries");
    turn.said("income around October");
    let args = json!({ "show": "income", "period": "Augus" });
    assert!(call(&t.env(), &turn, "report", args.clone()).await.is_err());
    let out = call(&t.env(), &turn, "report", args)
        .await
        .unwrap()
        .to_string();
    assert!(
        out.contains("No income found for May 2026 in USD. I didn't"),
        "{out}"
    );
}

const LEFT: &str = "zanto can't leave anything out here.";
const UNREAD: &str = "I didn't understand the time you asked for.";

#[tokio::test]
async fn what_is_excluded_is_said() {
    let (t, _, _) = sam();
    // The model leaves the excluded month to the period.
    let excluding = [
        "spending minus December",
        "spending without December",
        "spending except groceries",
        "spending excluding rent",
        "spending, exclude December",
        "December excluded",
        "skip December",
        "ignore the rent",
        "apart from December, what did I spend?",
        "spending other than rent",
        "leave out December",
        "everything but December",
        "all but December",
        "spending sans December",
        "spending not in December",
        "spending, not counting December",
        "spending leaving out rent",
        "spending not including rent",
        "don’t count December",
        "Without December, please",
    ];
    let others = [
        "but show it as a table",
        "why did I not save",
        "why don't I save",
        "I didn't ask for a chart",
        "not a chart, a table",
        "but what did I spend?",
        "isn't that a lot?",
        "no, show my spending",
        "never mind, show my spending",
        "I don't get it, but show spending",
        "but why is it so high?",
        "don't hide anything",
        "spending without a category",
        "spending at No Frills",
    ];
    let id = t.account(json!({ "name": "Extra" }));
    t.pay(id, "2026-12-03", "NO FRILLS", -8.0, "Groceries");
    for show in ["spending", "budgets", "balances"] {
        let rows = excluding.iter().map(|m| (m, true));
        for (message, noted) in rows.chain(others.iter().map(|m| (m, false))) {
            let args = json!({ "show": show, "period": "2026-12" });
            let (out, blocks) = t.report(message, args).await;
            let out = out.unwrap();
            assert!(!blocks.is_empty(), "{show} {message}: {out}");
            for block in &blocks {
                let notes = block.data["notes"].to_string();
                assert_eq!(notes.contains(LEFT), noted, "{show} {message}: {notes}");
            }
            assert_eq!(out.contains(LEFT), noted, "{show} {message}: {out}");
            if noted && show != "balances" {
                let note = format!("Shown: December 2026. {LEFT}");
                assert!(out.contains(&note), "{out}");
            }
        }
    }
}

#[tokio::test]
async fn after_a_refused_period_every_block_says_so_and_one_note_only() {
    let t = three_currencies();
    // The message, the second try, and the note.
    for (message, second, want) in [
        ("spending before October", "2026-08..2026-09", Some(UNREAD)),
        ("balances before October", "2026-09", Some(UNREAD)),
        ("balances minus October", "2026-09", Some(LEFT)),
        ("balances in September 2026", "2026-08", None),
    ] {
        for show in ["spending", "budgets", "balances"] {
            let cards = Arc::new(Cards::default());
            let mut turn = turn("1", Script::new([]));
            turn.events = cards.clone();
            turn.said(message);
            let args = |period: &str| json!({ "show": show, "period": period, "as": "chart" });
            let first = call(&t.env(), &turn, "report", args("Augus")).await;
            // A period of the message is read at once: nothing is refused.
            assert_eq!(first.is_err(), want.is_some(), "{message}");
            // Twice: the note stays for the whole answer.
            for _ in 0..2 {
                let out = call(&t.env(), &turn, "report", args(second)).await;
                let out = out.unwrap().to_string();
                let blocks = std::mem::take(&mut *cards.0.lock().unwrap());
                for text in blocks.iter().map(|b| b.data["notes"].to_string()) {
                    for note in [LEFT, UNREAD] {
                        let is = want == Some(note);
                        assert_eq!(text.contains(note), is, "{show} {message}: {text}");
                    }
                }
                for note in [LEFT, UNREAD] {
                    let count = usize::from(want == Some(note));
                    assert_eq!(out.matches(note).count(), count, "{show} {message}: {out}");
                }
            }
        }
    }
}

#[tokio::test]
async fn an_answer_without_a_drawing_says_it_too() {
    let t = T::new();
    let none = "There are no budgets yet. Nothing was drawn.";
    for (show, period, start) in [
        ("budgets", "2026-12", none),
        ("balances", "2027-01", "January 2027 is in the future."),
        ("balances", "2026-12", "There is no account yet."),
        ("spending", "2026-12", "No spending found for December 2026"),
    ] {
        if show == "spending" {
            let id = t.account(json!({ "name": "Everyday" }));
            t.pay(id, "2026-05-03", "Grocer", -8.0, "Groceries");
        }
        let args = json!({ "show": show, "period": period });
        let (out, blocks) = t.report("show it, minus rent", args).await;
        let out = out.unwrap();
        assert!(blocks.is_empty() && out.contains(start), "{out}");
        // Nothing is shown, so no "Shown: ...".
        assert!(!out.contains("Shown: ") && out.contains(LEFT), "{out}");
    }
}

#[tokio::test]
async fn a_period_word_as_only_is_dropped_unless_a_whole_name_was_said() {
    let t = T::new();
    let everyday = t.account(json!({ "name": "Everyday" }));
    t.pay(everyday, "2026-05-03", "MAY FAIR", -12.0, "Shopping");
    t.pay(everyday, "2026-05-04", "Grocer", -8.0, "Groceries");
    for (message, only, total) in [
        ("spending in May 2026", "May", 20.0),
        ("spending in May 2026", "May 2026", 20.0),
        ("spending in May 2026", "last month", 20.0),
        ("spending in May 2026", "month", 20.0),
        ("spending at May Fair in May 2026", "May Fair", 12.0),
        ("spending at May Fair in May 2026", "May", 12.0),
        ("spending on groceries in May 2026", "groceries in May", 8.0),
    ] {
        let args = json!({ "show": "spending", "by": "shop", "only": only, "as": "number" });
        let (_, block) = t.one(message, args).await;
        assert_eq!(block.data["total"], json!(total), "{message} {only}");
    }
}

#[tokio::test]
async fn what_is_not_known_is_not_nothing() {
    let t = T::new();
    let everyday = t.account(json!({ "name": "Everyday" }));
    t.pay(everyday, "2026-08-03", "Grocer", -8.0, "Groceries");
    t.pay(everyday, "2026-09-03", "Grocer", -9.0, "Groceries");
    let (out, block) = t
        .one(
            "spending from June to September 2026",
            json!({ "show": "spending", "as": "table" }),
        )
        .await;
    assert!(out.contains("- Jun 2026: no data\n"), "{out}");
    assert!(
        out.contains("No data from June 2026 to July 2026."),
        "{out}"
    );
    assert_eq!(block.data["rows"][0]["v0"], json!("no data"));
    assert_eq!(block.data["rows"][2]["v0"], json!(8.0));
    assert_eq!(
        block.data["notes"],
        json!(["No data from June 2026 to July 2026."])
    );
    let (out, block) = t
        .one(
            "compare July 2026 and August 2026",
            json!({ "show": "spending", "as": "table" }),
        )
        .await;
    assert!(out.contains("July 2026 no data"), "{out}");
    assert!(out.contains("- Groceries: no data, 8.00 USD"), "{out}");
    assert_eq!(block.data["notes"], json!(["No data for July 2026."]));
    let (out, _) = t
        .one(
            "spending on groceries in August 2026",
            json!({ "show": "spending", "only": "groceries" }),
        )
        .await;
    assert!(
        out.contains("No data for the month before (2026-07)."),
        "{out}"
    );

    t.act(
        "save_budget",
        json!({ "category": "Groceries", "currency": "USD", "limit": 100 }),
    );
    let (out, block) = t
        .one("my budgets this month", json!({ "show": "budgets" }))
        .await;
    let month = month_year(&today()[..7]);
    let line = format!("No payments in {month}.");
    assert!(out.contains(&line), "{out}");
    assert_eq!(block.data["notes"], json!([line]));
}

#[test]
fn a_name_with_a_currency_word_is_no_currency() {
    let all = ["USD", "GBP"].map(String::from);
    for text in [
        "spending at Pound Shop",
        "spending at Dollar Tree last month",
        "ALL my spending",
        "show ALL my payments",
    ] {
        assert_eq!(named_currency(text, &all[..1]), (None, None), "{text}");
        assert_eq!(named_currency(text, &all), (None, None), "{text}");
    }
    let usd = (Some("USD".into()), None);
    for text in [
        "in dollar",
        "my dollar spending",
        "how many dollars did I spend",
    ] {
        assert_eq!(named_currency(text, &all), usd, "{text}");
    }
}

#[tokio::test]
async fn from_an_account_beside_another_account_changes_nothing() {
    for (message, name, model, saved) in [
        (
            "received 50 into Everyday, refund from Visa",
            "refund from Visa",
            "Everyday",
            "Everyday",
        ),
        (
            "received 100 cash back from Cash, put it in Savings",
            "cash back from Cash",
            "Savings",
            "Savings",
        ),
        (
            "spent 5 on a fee from Savings, paid with Visa",
            "fee from Savings",
            "Visa",
            "Visa",
        ),
        (
            "paid 9 with my Visa for a transfer from Cash",
            "transfer from Cash",
            "Visa",
            "Visa",
        ),
        (
            "received 40 gift from Cash, into Everyday Account",
            "gift from Cash",
            "Everyday",
            "Everyday",
        ),
        (
            "paid 30 from Everyday for a gift card from Visa",
            "gift card from Visa",
            "Everyday",
            "Everyday",
        ),
        // The name ends elsewhere, or is nothing but the account.
        (
            "spent 4: lunch from Cash with Tom",
            "lunch from Cash with Tom",
            "Cash",
            "Cash",
        ),
        ("spent 4 from Cash", "from Cash", "Cash", "Cash"),
        (
            "paid 30 from Everyday for a gift card from Visa",
            "gift card from Visa",
            "Visa",
            "Visa",
        ),
    ] {
        let t = T::new();
        for account in ["Everyday", "Visa", "Cash", "Savings"] {
            t.account(json!({ "name": account }));
        }
        let turn = turn("1", Script::new([]));
        turn.said(message);
        let amount: f64 = message
            .split_whitespace()
            .find_map(|w| w.trim_end_matches(':').parse().ok())
            .unwrap();
        let direction = if message.starts_with("received") {
            "in"
        } else {
            "out"
        };
        let args =
            json!({ "name": name, "amount": amount, "account": model, "direction": direction });
        call(&t.env(), &turn, "add_transaction", args)
            .await
            .unwrap_or_else(|e| panic!("{message}: {}", e.text));
        let all = t.f.0.query(
            &t.f.1,
            "transactions",
            json!({ "filter": {}, "offset": 0, "limit": 9 }),
        );
        let row = all.unwrap()["rows"][0].clone();
        assert_eq!(row["name"], json!(name), "{message}");
        assert_eq!(row["account"], json!(saved), "{message}");
    }
}

#[tokio::test]
async fn from_an_account_acts_only_where_nothing_else_can_be_meant() {
    let tea = json!({ "name": "tea from Cash", "amount": 6, "direction": "out" });
    for (message, args) in [
        ("paid 6 for tea, not from Cash", tea.clone()),
        ("don't take it from Cash, paid 6 for tea", tea.clone()),
        (
            "received 200 from Savings",
            json!({ "name": "from Savings", "amount": 200, "direction": "in" }),
        ),
        (
            "received 500 salary from Visa",
            json!({ "name": "salary from Visa", "amount": 500, "direction": "in" }),
        ),
        // Also if the model turns it round.
        (
            "received 200 gift from Cash",
            json!({ "name": "gift from Cash", "amount": 200, "direction": "out" }),
        ),
        // Neither the name nor an account of the model has it.
        (
            "paid 6 for tea from Cash",
            json!({ "name": "tea", "amount": 6, "direction": "out" }),
        ),
        // Two "from": it isn't clear which one is meant.
        (
            "paid 6 for a present from Tom from Cash",
            json!({ "name": "present from Tom from Cash", "amount": 6, "direction": "out" }),
        ),
        // An account that the model gives is never replaced, also one the user didn't say.
        (
            "paid 6 for tea from Cash",
            json!({ "name": "tea", "amount": 6, "direction": "out", "account": "Visa" }),
        ),
    ] {
        let t = T::new();
        for account in ["Everyday", "Visa", "Cash", "Savings"] {
            t.account(json!({ "name": account }));
        }
        let asked = Script::new([]);
        let turn = turn("1", asked.clone());
        turn.said(message);
        let out = call(&t.env(), &turn, "add_transaction", args).await;
        assert!(out.is_err() && asked.count() == 1, "{message}");
    }
}

// ── The order of the periods ─────────────────────────────────────────────────

const UNASKED: &str = "I didn't get the time you asked for.";

#[tokio::test]
async fn the_order_is_the_messages_period_then_the_models_then_the_default() {
    let (t, _, _) = sam();
    for (message, model, end) in [
        (
            "Show my spending in October",
            Some("September 2026"),
            "October 2026",
        ),
        ("spending in October 2026", None, "October 2026"),
        // "around" is not listed, so zanto reads no period in these.
        (
            "spending around October",
            Some("September 2026"),
            "September 2026",
        ),
        ("show my spending", None, "November 2026"),
    ] {
        let mut args = json!({ "show": "spending" });
        if let Some(model) = model {
            args["period"] = json!(model);
        }
        let (out, block) = t.one(message, args).await;
        assert!(block.title.ends_with(end), "{message}: {}", block.title);
        assert!(!out.contains(UNASKED) && !out.contains(UNREAD), "{out}");
    }
}

#[tokio::test]
async fn a_time_that_neither_zanto_nor_the_model_read_is_said() {
    let (t, _, _) = sam();
    let asked = [
        "spending around October",
        "what did Christmas cost me",
        "spending in Oct-Nov",
        "spending since Easter",
        "what did I spend that weekend",
    ];
    let not_asked = [
        "show my spending",
        "may I see my spending",
        "show my spending by month",
        "monthly spending",
        "spending per week",
        "what do I spend every month",
        "spending over 2000",
        "spending at October Cafe",
    ];
    let id = t.account(json!({ "name": "Extra" }));
    t.pay(id, "2026-11-03", "OCTOBER CAFE", -8.0, "Groceries");
    let note = format!("Shown: November 2026. {UNASKED}");
    let rows = asked.iter().map(|m| (m, true));
    for (message, noted) in rows.chain(not_asked.iter().map(|m| (m, false))) {
        let (out, block) = t.one(message, json!({ "show": "spending" })).await;
        assert_eq!(out.contains(&note), noted, "{message}: {out}");
        assert_eq!(out.contains(UNASKED), noted, "{message}: {out}");
        let notes = block.data["notes"].to_string();
        assert_eq!(notes.contains(&note), noted, "{message}: {notes}");
    }
}

#[tokio::test]
async fn budgets_by_account_are_said_to_be_none() {
    let (t, _, _) = sam();
    let message = "Show my budgets from my credit card account";
    let args = json!({ "show": "budgets", "only": "Credit Card" });
    let (out, blocks) = t.report(message, args).await;
    assert_eq!(
        out.unwrap_err(),
        "Budgets have no accounts. Leave `only` out."
    );
    assert!(blocks.is_empty());
}

#[tokio::test]
async fn an_only_that_names_a_grouping_is_dropped() {
    let (t, _, _) = sam();
    for only in [
        "Category",
        "categories",
        "account",
        "shop",
        "shops",
        "month",
        "spending",
        "expenses",
    ] {
        let message = format!("show my spending by {only}");
        for show in ["spending", "budgets", "balances"] {
            let args = json!({ "show": show, "only": only });
            let (out, blocks) = t.report(&message, args).await;
            out.unwrap_or_else(|e| panic!("{show} {only}: {e}"));
            let titles: Vec<&String> = blocks.iter().map(|b| &b.title).collect();
            let filtered =
                |t: &&String| t.contains(" at ") || t.contains(" on ") || t.contains(" from ");
            assert!(
                !blocks.is_empty() && !titles.iter().any(filtered),
                "{titles:?}"
            );
        }
    }
    // A category of that name is one.
    t.act(
        "save_category",
        json!({ "name": "Shop", "type": "expense" }),
    );
    let id = t.account(json!({ "name": "Extra" }));
    t.pay(id, "2026-11-03", "Kiosk", -8.0, "Shop");
    let args = json!({ "show": "spending", "only": "Shop" });
    let block = t.one("spending on Shop", args).await.1;
    assert!(
        block.title.starts_with("Spending on Shop"),
        "{}",
        block.title
    );
}

#[tokio::test]
async fn too_many_years_are_a_period_that_cant_be_read() {
    let (t, _, _) = sam();
    for show in ["spending", "budgets", "balances"] {
        let args = json!({ "show": show, "period": "last 1000 years", "by": "month" });
        let (out, blocks) = t.report("show the last 1000 years", args).await;
        let text = out.unwrap_err();
        assert!(
            text.starts_with("zanto can't read the period \"last 1000 years\"."),
            "{text}"
        );
        assert!(blocks.is_empty());
    }
    for period in ["last 1000 years", "1000 years ago"] {
        assert!(period_of_model(period, "2026-12-30").is_none(), "{period}");
    }
    assert!(period_of_model("last 100 years", "2026-12-30").is_some());
}

// ── Several names in `only` ──────────────────────────────────────────────────

#[tokio::test]
async fn a_category_and_an_account_are_applied_together() {
    let (t, ledger, ids) = sam();
    let all = ledger.lines();
    let mut drawn = 0;
    for (category, account, id) in [
        ("Groceries", "Credit Card", "card"),
        ("Eating out", "Everyday Account", "bank"),
        // With refunds; the card is paid by transfers.
        ("Shopping", "Credit Card", "card"),
    ] {
        for (words, from, to) in [
            ("in October 2026", "2026-10", "2026-10"),
            ("in 2025", "2025-01", "2025-12"),
        ] {
            let sum: i64 = -all
                .iter()
                .filter(|l| l.account == id && !l.transfer)
                .filter(|l| l.category.as_deref() == Some(category))
                .filter(|l| &l.date[..7] >= from && &l.date[..7] <= to)
                .map(|l| l.cents)
                .sum::<i64>();
            let message = format!("what did {category} on my {account} cost {words}");
            for only in [
                json!(format!("{category}, {account}")),
                json!(format!("{account} and {category}")),
                json!(format!("{category} + {account}")),
                json!(format!("{category}&{account}")),
                json!([category, account]),
                json!(json!([category, account]).to_string()),
            ] {
                let args = json!({ "show": "spending", "only": only, "as": "number" });
                let (out, block) = t.one(&message, args).await;
                assert_eq!(
                    cents(&block.data["items"][0]["value"]),
                    sum,
                    "{message} {only}"
                );
                assert!(
                    block
                        .title
                        .starts_with(&format!("Spending on {category} from {account}, ")),
                    "{}",
                    block.title
                );
                let line = format!(", only category {category}, account {account}, USD.");
                assert!(out.contains(&line), "{line}: {out}");
                assert!(out.contains(&exact(sum, "USD")), "{out}");
                assert!(
                    !out.contains("Shown: ") && !out.contains("Budgets in"),
                    "{out}"
                );
                assert_eq!(block.data["filter"]["categories"], json!([category]));
                assert_eq!(block.data["filter"]["accountIds"], json!([ids[id]]));
                assert_eq!(
                    block.data["report"]["only"],
                    json!({ "category": category, "account": account })
                );
                drawn += 1;
            }
        }
    }
    assert_eq!(drawn, 36);
    // One level down from both: by shop, then by month.
    let message = "groceries on my credit card in October 2026";
    let args = json!({ "show": "spending", "only": "Groceries, Credit Card" });
    assert_eq!(t.one(message, args).await.1.data["report"]["by"], "shop");
    // A shop and an account.
    let want: i64 = -all
        .iter()
        .filter(|l| l.account == "card" && l.name.contains("FIZZWOCK"))
        .filter(|l| l.date.starts_with("2026-10"))
        .map(|l| l.cents)
        .sum::<i64>();
    let args = json!({ "show": "spending", "only": "Fizzwock, Credit Card", "as": "number" });
    let (_, block) = t
        .one("Fizzwock with my credit card in October 2026", args)
        .await;
    assert_eq!(cents(&block.data["items"][0]["value"]), want);
    // A name that the user never said is dropped, the other stays.
    let args = json!({ "show": "spending", "only": "Groceries, Credit Card", "as": "number" });
    let (_, block) = t.one("groceries in October 2026", args).await;
    assert_eq!(
        block.data["report"]["only"],
        json!({ "category": "Groceries" })
    );
    // Two shops aren't added.
    let args = json!({ "show": "spending", "only": "Fizzwock, Zorblat" });
    let (out, blocks) = t.report("Fizzwock and Zorblat", args).await;
    assert_eq!(
        out.unwrap_err(),
        "`only` takes one shop. Call once for each."
    );
    assert!(blocks.is_empty());
}

/// Invented: two accounts in USD, one in AED and a closed one.
fn four_accounts() -> (T, [i64; 4]) {
    let t = T::new();
    let ids = [
        json!({ "name": "Everyday" }),
        json!({ "name": "Visa" }),
        json!({ "name": "Dubai", "currency": "AED" }),
        json!({ "name": "Old" }),
    ]
    .map(|mut a| {
        a["balance"] = json!({ "amount": 500.0, "date": "2026-09-30" });
        t.account(a)
    });
    let [everyday, visa, dubai, old] = ids;
    t.pay(everyday, "2026-10-01", "Grocer", -10.0, "Groceries");
    t.pay(visa, "2026-10-02", "Grocer", -20.0, "Groceries");
    // A refund.
    t.pay(visa, "2026-10-03", "Grocer", 4.0, "Groceries");
    t.pay(visa, "2026-10-04", "Metro", -7.0, "Transport");
    t.pay(dubai, "2026-10-05", "Souk", -100.0, "Groceries");
    t.pay(old, "2026-10-06", "Barnes & Noble", -30.0, "Shopping");
    t.pay(old, "2026-10-07", "Marks and Spencer", -2.0, "Groceries");
    let moved = payment(&t, everyday, "2026-10-08", -50.0);
    t.act("link_transfer", json!({ "id": moved, "accountId": visa }));
    t.act("close_account", json!({ "id": old }));
    (t, ids)
}

#[tokio::test]
async fn two_of_a_kind_are_added_and_currencies_never() {
    let (t, ids) = four_accounts();
    for (message, only, total) in [
        ("groceries from Visa", "Groceries, Visa", 16.0),
        ("Everyday and Visa", "Everyday and Visa", 33.0),
        ("groceries and transport", "Groceries, Transport", 35.0),
        (
            "groceries and transport from Visa",
            "Groceries, Transport, Visa",
            23.0,
        ),
        // A closed account, and names that have a separator.
        ("groceries from Old", "Groceries, Old", 2.0),
        ("at Barnes & Noble from Old", "Barnes & Noble, Old", 30.0),
        (
            "at Marks and Spencer from Old",
            "Marks and Spencer and Old",
            2.0,
        ),
    ] {
        let message = format!("spending {message} in October 2026");
        let args = json!({ "show": "spending", "only": only, "as": "number" });
        let (_, block) = t.one(&message, args).await;
        assert_eq!(
            block.data["total"],
            json!(total),
            "{message}: {}",
            block.title
        );
    }
    let message = "spending from Everyday and Visa in October 2026";
    let args = json!({ "show": "spending", "only": "Everyday, Visa" });
    let (out, block) = t.one(message, args).await;
    assert!(
        block
            .title
            .starts_with("Spending from Everyday and Visa by category"),
        "{}",
        block.title
    );
    assert!(out.contains(", only accounts Everyday and Visa, "), "{out}");
    assert_eq!(block.data["filter"]["accountIds"], json!(ids[..2]));
    // Accounts in two currencies: one is drawn, the other is said.
    let args = json!({ "show": "spending", "only": "Groceries, Visa, Dubai", "as": "number" });
    let (out, block) = t
        .one("groceries from Visa and Dubai in October 2026", args)
        .await;
    assert_eq!(block.data["total"], json!(16.0));
    assert_eq!(
        block.data["also"],
        json!([{ "currency": "AED", "amount": 100.0 }])
    );
    assert!(out.contains("Also 100.00 AED spent"), "{out}");
    // Balances take accounts, budgets categories.
    let args = json!({ "show": "balances", "only": "Everyday, Visa", "as": "table" });
    let (_, block) = t.one("balance of Everyday and Visa", args).await;
    let names: Vec<&str> = block.data["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert_eq!(names.len(), 3, "{names:?}");
    t.act(
        "save_budget",
        json!({ "category": "Groceries", "currency": "USD", "limit": 100 }),
    );
    t.act(
        "save_budget",
        json!({ "category": "Transport", "currency": "USD", "limit": 100 }),
    );
    let args = json!({ "show": "budgets", "only": "Groceries, Transport" });
    let (_, block) = t
        .one("groceries and transport budgets in October 2026", args)
        .await;
    assert_eq!(block.data["rows"].as_array().unwrap().len(), 2);
    for (show, only, want) in [
        (
            "balances",
            "Groceries, Visa",
            "Balances take only accounts in `only`. Leave \"Groceries\" out.",
        ),
        (
            "balances",
            "Metro",
            "Balances take only accounts in `only`. Leave \"Metro\" out.",
        ),
        (
            "budgets",
            "Groceries, Visa",
            "Budgets have no accounts. Leave \"Visa\" out of `only`.",
        ),
        (
            "budgets",
            "Metro",
            "Budgets take only categories in `only`. Leave \"Metro\" out.",
        ),
    ] {
        let message = "groceries, Metro and Visa in October 2026";
        let (out, blocks) = t
            .report(message, json!({ "show": show, "only": only }))
            .await;
        assert_eq!(out.unwrap_err(), want);
        assert!(blocks.is_empty());
    }
}

#[tokio::test]
async fn a_named_account_or_category_that_does_not_limit_the_block_is_said() {
    let (t, ids) = four_accounts();
    t.pay(ids[0], "2026-10-09", "VISA CAFE", -1.0, "Groceries");
    const ACCOUNTS: &str = "Shown: all accounts.";
    const CATEGORIES: &str = "Shown: all categories.";
    // The message, `show`, `by`, `only`, the note.
    for (message, show, by, only, want) in [
        (
            "groceries from Visa",
            "spending",
            "category",
            "Groceries",
            None,
        ),
        ("groceries from Visa", "spending", "shop", "Groceries", None),
        ("spending from Visa", "spending", "category", "", None),
        (
            "spending from my Everyday account",
            "spending",
            "month",
            "",
            None,
        ),
        ("spending from Visa", "spending", "account", "", None),
        ("spending from Visa", "spending", "category", "Visa", None),
        ("groceries from Visa", "spending", "category", "Visa", None),
        ("groceries from Visa", "spending", "shop", "Visa", None),
        ("my grocery spending", "spending", "shop", "", None),
        ("my grocery spending", "spending", "category", "", None),
        ("my grocery spending", "spending", "shop", "Groceries", None),
        ("groceries from Visa", "spending", "shop", "", None),
        (
            "budgets and my Visa",
            "budgets",
            "category",
            "",
            Some(ACCOUNTS),
        ),
        ("groceries budget", "budgets", "category", "", None),
        (
            "Visa balance by month",
            "balances",
            "month",
            "",
            Some(ACCOUNTS),
        ),
        ("Visa balance", "balances", "account", "", None),
        (
            "groceries and balances by month",
            "balances",
            "month",
            "",
            None,
        ),
        (
            "how much did I transfer to Visa",
            "spending",
            "category",
            "",
            None,
        ),
        ("money moved to Visa", "spending", "category", "", None),
        // Only inside the name of a shop.
        (
            "spending at Visa Cafe",
            "spending",
            "category",
            "Visa Cafe",
            None,
        ),
        ("what did I spend", "spending", "category", "", None),
        // zanto doesn't guess between two, or take an everyday word: then it is said.
        (
            "spending from Everyday and Visa",
            "spending",
            "category",
            "",
            Some(ACCOUNTS),
        ),
        (
            "my everyday spending",
            "spending",
            "shop",
            "",
            Some(ACCOUNTS),
        ),
        (
            "groceries and transport",
            "spending",
            "shop",
            "",
            Some(CATEGORIES),
        ),
    ] {
        if show == "budgets" {
            t.act(
                "save_budget",
                json!({ "category": "Groceries", "currency": "USD", "limit": 100 }),
            );
        }
        let message = format!("{message} in October 2026");
        let args = json!({ "show": show, "by": by, "only": only, "period": "October 2026" });
        let (out, blocks) = t.report(&message, args).await;
        let out = out.unwrap();
        assert!(!blocks.is_empty(), "{message}: {out}");
        for block in &blocks {
            let notes = block.data["notes"].to_string();
            for note in [ACCOUNTS, CATEGORIES] {
                let is = want == Some(note);
                assert_eq!(notes.contains(note), is, "{show} {by} {message}: {notes}");
                assert_eq!(out.contains(note), is, "{show} {by} {message}: {out}");
            }
        }
    }
    // One "Shown:" note: why the time differs comes first.
    let args = json!({ "show": "spending", "only": "" });
    let (out, block) = t.one("spending from Visa around October", args).await;
    assert_eq!(out.matches("Shown: ").count(), 1, "{out}");
    assert!(out.contains(UNASKED), "{out}");
    assert!(!block.data["notes"].to_string().contains(ACCOUNTS));
}

/// Invented: accounts and categories with names that are everyday words too.
fn named_accounts() -> T {
    named_accounts_ids().0
}

/// The same, with the ids of its accounts.
fn named_accounts_ids() -> (T, [i64; 4]) {
    let t = T::new();
    let ids = ["Everyday", "Credit Card", "Cash", "Savings"].map(|name| {
        t.account(json!({ "name": name,
            "balance": { "amount": 500.0, "date": "2026-08-31" } }))
    });
    let [everyday, card, cash, savings] = ids;
    t.pay(everyday, "2026-10-01", "Grocer", -10.0, "Groceries");
    t.pay(card, "2026-09-02", "Grocer", -4.0, "Groceries");
    t.pay(card, "2026-10-02", "Grocer", -20.0, "Groceries");
    t.pay(card, "2026-10-03", "Metro", -7.0, "Transport");
    t.pay(cash, "2026-10-04", "Kiosk", -3.0, "Other");
    t.pay(cash, "2026-10-05", "Market", -5.0, "Shopping");
    t.pay(card, "2026-09-05", "Market", -6.0, "Shopping");
    t.pay(everyday, "2026-10-06", "Employer", 900.0, "Salary");
    t.pay(savings, "2026-10-07", "Bank", 2.0, "Other income");
    (t, ids)
}

#[tokio::test]
async fn a_named_account_or_category_that_the_model_left_out_is_added() {
    let t = named_accounts();
    // The message, `show`, `by`, `only`, and what the block is limited to. "": nothing.
    for (message, show, by, only, want) in [
        (
            "groceries with my credit card",
            "spending",
            "",
            "Groceries",
            "category Groceries, account Credit Card",
        ),
        (
            "groceries with my credit card",
            "spending",
            "shop",
            "Credit Card",
            "category Groceries, account Credit Card",
        ),
        (
            "groceries with my credit card",
            "spending",
            "shop",
            "",
            "category Groceries, account Credit Card",
        ),
        (
            "what did I spend on my credit card",
            "spending",
            "",
            "",
            "account Credit Card",
        ),
        (
            "groceries at Grocer with my credit card",
            "spending",
            "",
            "Grocer",
            "account Credit Card, shop Grocer",
        ),
        (
            "salary into my Everyday account",
            "income",
            "",
            "Salary",
            "category Salary, account Everyday",
        ),
        // Split by it.
        (
            "groceries with my credit card",
            "spending",
            "account",
            "Groceries",
            "category Groceries",
        ),
        (
            "groceries with my credit card",
            "spending",
            "category",
            "Credit Card",
            "account Credit Card",
        ),
        ("groceries", "spending", "account", "", "category Groceries"),
        // Two of a kind: neither.
        ("credit card and Savings account", "spending", "", "", ""),
        ("Everyday and my credit card", "spending", "shop", "", ""),
        (
            "groceries and transport with my credit card",
            "spending",
            "",
            "",
            "account Credit Card",
        ),
        // Negation, exclusion and transfers.
        ("spending not from my credit card", "spending", "", "", ""),
        ("spending without Cash", "spending", "shop", "", ""),
        ("everything but groceries", "spending", "shop", "", ""),
        (
            "spending except on my cash account",
            "spending",
            "shop",
            "",
            "",
        ),
        ("move 50 to Savings", "spending", "shop", "", ""),
        (
            "what did I transfer to my credit card",
            "spending",
            "",
            "",
            "",
        ),
        // Everyday words without a plain sign.
        ("my everyday spending", "spending", "shop", "", ""),
        ("what did I spend in cash", "spending", "shop", "", ""),
        // "cash" names the category Cash too: two.
        ("paid in cash on groceries", "spending", "shop", "", ""),
        ("spending at other shops", "spending", "shop", "", ""),
        ("spending on my other accounts", "spending", "shop", "", ""),
        ("how did the other card do", "spending", "shop", "", ""),
        (
            "I was shopping, what did I spend",
            "spending",
            "shop",
            "",
            "",
        ),
        ("any other income", "income", "shop", "", ""),
        // With one. "Cash" is a category too: the word alone says neither.
        ("spending from my cash", "spending", "shop", "", ""),
        (
            "spending from my cash account",
            "spending",
            "shop",
            "",
            "account Cash",
        ),
        (
            "spending with my Everyday",
            "spending",
            "shop",
            "",
            "account Everyday",
        ),
        (
            "spending on the Everyday account",
            "spending",
            "shop",
            "",
            "account Everyday",
        ),
        (
            "what went on my shopping",
            "spending",
            "shop",
            "",
            "category Shopping",
        ),
        // Income doesn't limit spending.
        (
            "how much of my salary did I spend",
            "spending",
            "shop",
            "",
            "",
        ),
    ] {
        let message = format!("{message} in October 2026");
        let args = json!({ "show": show, "by": by, "only": only });
        let (out, block) = t.one(&message, args).await;
        let limit = match want {
            "" => "2026-10-31, USD.".to_string(),
            want => format!("2026-10-31, only {want}, USD."),
        };
        assert!(out.contains(&limit), "{message}: {out}");
        // The title names them too.
        for part in want.split(", ").filter(|p| !p.is_empty()) {
            let name = part.split_once(' ').unwrap().1;
            assert!(block.title.contains(name), "{message}: {}", block.title);
        }
    }
    // Several months are split by month: the category isn't seen there.
    let message = "groceries with my credit card from September to October 2026";
    let args = json!({ "show": "spending", "period": "2026-09..2026-10" });
    let (out, block) = t.one(message, args).await;
    assert!(
        out.contains(", only category Groceries, account Credit Card, "),
        "{out}"
    );
    assert_eq!(block.data["total"], json!(24.0), "{}", block.title);
    assert!(!out.contains("Shown: "), "{out}");
}

#[tokio::test]
async fn a_limit_of_the_model_to_another_account_is_left_as_it_is() {
    let t = named_accounts();
    let turn = turn("1", Script::new([]));
    turn.said("what about Everyday");
    turn.said("groceries with my credit card in October 2026");
    let args = json!({ "show": "spending", "only": "Everyday", "by": "shop" });
    let out = call(&t.env(), &turn, "report", args).await;
    let out = out.unwrap().to_string();
    assert!(
        out.contains("only category Groceries, account Everyday, "),
        "{out}"
    );
}

/// What `report` says if the message wants all but what it names.
const NOTHING_LEFT_OUT: &str = "zanto can't leave anything out here.";

#[tokio::test]
async fn no_name_is_added_where_the_message_may_want_something_else() {
    let t = named_accounts();
    // The message, and whether the answer says that nothing can be left out.
    for (message, note) in [
        ("what did I spend besides groceries", true),
        ("what else did I spend beside groceries", true),
        ("spending instead of groceries", true),
        ("spending rather than groceries", true),
        ("spending outside groceries", true),
        ("spending outside of my credit card", true),
        ("spending aside from groceries", true),
        ("spending bar groceries", true),
        ("spending beyond groceries", true),
        ("on top of groceries, what did I spend", true),
        ("anything but groceries", true),
        ("everything but my credit card", true),
        ("all but groceries", true),
        ("spending less groceries", true),
        // Such a word without a name right after it.
        ("did I spend less on groceries", false),
        ("groceries at the bar", false),
        ("groceries when I was outside", false),
        // Comparisons and two wishes.
        ("compare my groceries", false),
        ("groceries compared with my credit card", false),
        ("a comparison for groceries", false),
        ("groceries versus my credit card", false),
        ("groceries vs. my credit card", false),
        ("are groceries more than 20", false),
        ("groceries on my credit card and all my groceries", false),
        ("groceries and my spending overall", false),
        ("groceries, and in total and on my credit card", false),
        ("the difference on my credit card", false),
        ("what share was groceries", false),
        ("what percent was groceries", false),
        ("what percentage was on my credit card", false),
        ("groceries as a proportion", false),
    ] {
        let message = format!("{message} in October 2026");
        let args = json!({ "show": "spending", "only": "", "by": "shop" });
        let (out, _) = t.one(&message, args).await;
        assert!(out.contains("2026-10-31, USD."), "{message}: {out}");
        assert_eq!(out.contains(NOTHING_LEFT_OUT), note, "{message}: {out}");
    }
    // "how much of" stops nothing.
    let args = json!({ "show": "spending", "only": "Groceries", "by": "shop" });
    let message = "how much of my groceries came out of the Everyday account in October 2026";
    let (out, _) = t.one(message, args).await;
    assert!(
        out.contains("only category Groceries, account Everyday, "),
        "{out}"
    );
}

#[tokio::test]
async fn an_everyday_category_bought_with_a_named_account_is_added() {
    let t = named_accounts();
    let both = "category Shopping, account Credit Card";
    let card = "account Credit Card";
    for (message, want) in [
        ("how much shopping did I put on my credit card", both),
        ("September shopping on my credit card", both),
        ("shopping on my credit card", both),
        ("my shopping with the credit card", both),
        ("the shopping from my credit card", both),
        ("what did I pay for shopping with my credit card", both),
        ("how much did I spend on shopping with my credit card", both),
        // Not a thing there.
        ("I was shopping a lot with my credit card", card),
        ("I went shopping with my credit card", card),
        ("I am going shopping with my credit card", card),
        ("other shops on my credit card", card),
        ("other things on my credit card", card),
        // No account named that way, or two.
        ("how much shopping did I do", ""),
        ("how much shopping went to my credit card", card),
        (
            "how much shopping on my credit card and Savings account",
            "",
        ),
    ] {
        let message = match message.starts_with("September") {
            true => message.to_string(),
            false => format!("{message} in September 2026"),
        };
        let args = json!({ "show": "spending", "only": "", "by": "shop", "period": "2026-09" });
        let (out, _) = t.one(&message, args).await;
        let limit = match want {
            "" => "2026-09-30, USD.".to_string(),
            want => format!("2026-09-30, only {want}, USD."),
        };
        assert!(out.contains(&limit), "{message}: {out}");
    }
}

/// Runs each message of September 2026 and compares what the block is limited to, "" for
/// nothing, and whether it says that nothing can be left out.
async fn limited(t: &T, show: &str, rows: &[(&str, &str)], note: bool) {
    for (message, want) in rows {
        let message = format!("{message} in September 2026");
        let args = json!({ "show": show, "only": "", "by": "shop", "period": "2026-09" });
        let (out, _) = t.one(&message, args).await;
        let limit = match *want {
            "" => "2026-09-30, USD.".to_string(),
            want => format!("2026-09-30, only {want}, USD."),
        };
        assert!(out.contains(&limit), "{message}: {out}");
        assert_eq!(out.contains(NOTHING_LEFT_OUT), note, "{message}: {out}");
    }
}

/// `named_accounts` with something of each September.
fn september() -> T {
    let (t, [everyday, card, _, savings]) = named_accounts_ids();
    for (account, category) in [
        (card, "Home"),
        (card, "Travel"),
        (everyday, "Groceries"),
        (savings, "Groceries"),
    ] {
        t.pay(account, "2026-09-07", "Stall", -2.0, category);
    }
    t.pay(everyday, "2026-09-08", "Employer", 900.0, "Salary");
    t.pay(savings, "2026-09-09", "Bank", 3.0, "Other income");
    t
}

#[tokio::test]
async fn shopping_bought_with_a_named_account_is_added_in_any_wording() {
    let t = september();
    let both = "category Shopping, account Credit Card";
    let added = [
        "how much did shopping on my credit card cost",
        "what did shopping by my credit card come to",
        "how much of the shopping was on my credit card",
        "all shopping on my credit card",
        "did shopping with my credit card go up",
        "cost of shopping by the credit card",
    ];
    limited(&t, "spending", &added.map(|m| (m, both)), false).await;
    let card = "account Credit Card";
    let not = [
        "when I was shopping on my credit card, what did I spend",
        "what did I spend, we were shopping with my credit card",
        "I am shopping with my credit card, what did I spend",
        "I'm shopping with my credit card, what did I spend",
        "I have been shopping with my credit card, what did I spend",
        "I went out shopping with my credit card",
        "I go shopping with my credit card",
        "she goes shopping with my credit card",
        "I have gone shopping with my credit card",
        "what did some other shopping on my credit card come to",
        "another shopping on my credit card",
        "food shopping on my credit card",
        "my shopping list on my credit card",
        "the shopping bags from my credit card",
        "the shopping centre on my credit card",
        "the shopping trip on my credit card",
        "my shopping account and what is on my credit card",
        "the home insurance on my credit card",
        "my travel card and what is on my credit card",
    ];
    limited(&t, "spending", &not.map(|m| (m, card)), false).await;
}

#[tokio::test]
async fn shopping_bought_with_an_account_without_an_article_is_added() {
    let (t, [everyday, _, cash, savings]) = named_accounts_ids();
    let visa = t.account(json!({ "name": "Visa",
        "balance": { "amount": 500.0, "date": "2026-08-31" } }));
    // Each has shopping in September: the card has it already.
    for account in [everyday, cash, savings, visa] {
        t.pay(account, "2026-09-10", "Market", -1.0, "Shopping");
    }
    let both = "category Shopping, account Credit Card";
    let added = [
        ("what did shopping by credit card come to", both),
        ("how much did shopping on credit card cost", both),
        ("shopping with credit card", both),
        ("the shopping from credit card", both),
        ("shopping by Visa", "category Shopping, account Visa"),
        // An everyday name with "account" or "card".
        (
            "shopping with cash account",
            "category Shopping, account Cash",
        ),
        (
            "shopping on Everyday account",
            "category Shopping, account Everyday",
        ),
        (
            "shopping on Everyday card",
            "category Shopping, account Everyday",
        ),
        (
            "shopping from Savings account",
            "category Shopping, account Savings",
        ),
    ];
    limited(&t, "spending", &added, false).await;
    let card = "account Credit Card";
    let not = [
        ("I went shopping with credit card", card),
        ("I was shopping with credit card", card),
        ("shopping list on credit card", card),
        ("other shopping on credit card", card),
        ("food shopping by credit card", card),
        ("how much shopping went to credit card", card),
        ("shopping with cash", ""),
        // "Cash" is a category too: two.
        ("shopping with cash card", ""),
        ("how much did I spend on everyday shopping", ""),
        ("shopping from Savings", "account Savings"),
        ("shopping on credit card and Visa", ""),
        ("shopping by credit card and Savings account", ""),
    ];
    limited(&t, "spending", &not, false).await;
}

#[tokio::test]
async fn more_words_leave_something_out() {
    let t = september();
    let messages = [
        "spending with my credit card, groceries aside",
        "leave groceries aside, what did I spend on my credit card",
        "ignoring groceries, what did I spend on my credit card",
        "take out groceries from my credit card spending",
        "spending on my credit card taking out groceries",
        "spending on my credit card with groceries taken out",
        "spending on my credit card with groceries removed",
        "remove groceries from my credit card spending",
        "removing groceries, spending on my credit card",
        "spending on my credit card net of groceries",
        "non-groceries spending on my credit card",
        "non-grocery spending on my credit card",
        "spending on my credit card after groceries",
        "spending on my credit card after the groceries",
    ];
    limited(&t, "spending", &messages.map(|m| (m, "")), true).await;
    // Money put aside or taken from an account excludes nothing.
    let card = "account Credit Card";
    let kept = [
        "I put money aside, what did I spend on my credit card",
        "I set some aside, what did I spend on my credit card",
        "how much was taken out of the Credit Card account",
        "what did I take out from my credit card account",
        "spending on my credit card after Friday",
    ];
    for message in kept {
        let args = json!({ "show": "spending", "only": "", "by": "shop", "period": "2026-09" });
        let (out, _) = t.one(&format!("{message} in September 2026"), args).await;
        assert!(!out.contains(NOTHING_LEFT_OUT), "{message}: {out}");
        assert!(out.contains(card), "{message}: {out}");
    }
}

#[tokio::test]
async fn money_that_goes_into_an_account_is_not_spending_from_it() {
    let t = september();
    let messages = [
        "how much did I put into my Savings account",
        "what did I send to my Savings account",
        "how much did I pay off my credit card",
        "how much did I pay my credit card off",
        "what did I pay towards my credit card",
        "what did I pay into my Savings account",
        "how much did I deposit into the Savings account",
        "how much did I top up my Everyday account",
        "what did I save in my Savings account",
        "how much did I set aside in my Savings account",
        "what did I add to my Savings account",
    ];
    limited(&t, "spending", &messages.map(|m| (m, "")), false).await;
    let from = [
        (
            "add up what I spent in my Savings account",
            "account Savings",
        ),
        (
            "how much did I put on my credit card",
            "account Credit Card",
        ),
    ];
    limited(&t, "spending", &from, false).await;
    let income = [(
        "what interest did I put into my Savings account",
        "account Savings",
    )];
    limited(&t, "income", &income, false).await;
}

#[tokio::test]
async fn no_name_is_added_to_a_question_about_a_share() {
    let t = september();
    let messages = [
        "what fraction was on my credit card",
        "what part of my spending was on my credit card",
        "was most of it on my credit card",
        "rank my credit card",
        "where does my credit card rank",
        "among all, what did my credit card do",
        "spending in total, and on my credit card",
    ];
    limited(&t, "spending", &messages.map(|m| (m, "")), false).await;
}

#[tokio::test]
async fn a_single_number_says_that_it_is_of_all() {
    let (t, ids) = four_accounts();
    t.pay(ids[0], "2026-10-09", "Grocer", -5.0, "Groceries");
    for (message, show, by, note) in [
        (
            "my everyday spending",
            "spending",
            "account",
            "Shown: all accounts.",
        ),
        (
            "how much groceries and transport",
            "spending",
            "category",
            "Shown: all categories.",
        ),
        (
            "my Visa balance",
            "balances",
            "account",
            "Shown: all accounts.",
        ),
    ] {
        let message = format!("{message} in October 2026");
        let args = json!({ "show": show, "by": by, "as": "number", "only": "",
            "period": "2026-10" });
        let (out, blocks) = t.report(&message, args).await;
        let out = out.unwrap();
        assert!(out.contains(note), "{message}: {out}");
        assert!(
            blocks[0].data["notes"].to_string().contains(note),
            "{message}"
        );
    }
}

#[tokio::test]
async fn only_takes_at_most_twenty_names() {
    let t = named_accounts();
    for given in [
        vec!["Groceries"; 21].join(", "),
        vec!["Groceries"; 300].join("\n"),
        vec!["x"; 300].join(" and "),
    ] {
        let args = json!({ "show": "spending", "only": given });
        let (out, blocks) = t.report("groceries in October 2026", args).await;
        assert_eq!(out.unwrap_err(), "`only` takes at most 20 names.");
        assert!(blocks.is_empty());
    }
    let args = json!({ "show": "spending", "only": vec!["Groceries"; 20].join(", ") });
    t.one("groceries in October 2026", args).await;
}

// ── What the window draws ────────────────────────────────────────────────────

const LONG: &str = "A very long name of a shop in the middle of Testville harbour";

#[tokio::test]
async fn show_as_table_has_every_row_and_a_cut_name_comes_whole() {
    let t = T::new();
    let account = t.account(json!({ "name": "Everyday", "type": "checking", "currency": "USD" }));
    for (at, name) in [LONG, "B", "C", "D", "E", "F", "G"].iter().enumerate() {
        t.pay(
            account,
            "2026-10-05",
            name,
            -(70.0 - at as f64),
            "Groceries",
        );
    }
    t.pay(account, "2026-10-06", "Returned", 4.0, "Groceries");
    let (_, block) = t
        .one(
            "spending by shop in October 2026",
            json!({ "show": "spending", "by": "shop" }),
        )
        .await;
    let cut: String = LONG.chars().take(40).collect();
    assert_eq!(block.data["labels"][0], json!(cut));
    assert_eq!(block.data["labels"][5], json!("All others (2)"));
    assert_eq!(block.data["full"], json!({ cut.clone(): LONG }));
    let all = &block.data["all"];
    assert_eq!(
        all["labels"],
        json!([cut, "B", "C", "D", "E", "F", "G", "Returned"])
    );
    assert_eq!(all["series"][0]["name"], block.data["series"][0]["name"]);
    let sum = |series: &Value| -> i64 {
        series[0]["values"]
            .as_array()
            .unwrap()
            .iter()
            .map(cents)
            .sum()
    };
    assert_eq!(sum(&all["series"]), sum(&block.data["series"]));
    // Five or fewer: the block has them all already.
    let (_, block) = t
        .one(
            "spending by category in October 2026",
            json!({ "show": "spending" }),
        )
        .await;
    assert_eq!(block.data["all"], Value::Null);
    assert_eq!(block.data["full"], Value::Null);
}

#[tokio::test]
async fn open_shows_exactly_the_rows_or_is_not_offered() {
    // A shop: the text filter of the page finds more than zanto counted.
    let (t, _, _) = sam();
    let (_, block) = t
        .one(
            "spending at FIZZWOCK in October 2026",
            json!({ "show": "spending", "only": "FIZZWOCK" }),
        )
        .await;
    assert_eq!(block.data["filter"], Value::Null);
    assert_eq!(block.data["exactRows"], json!(false));
    // Budgets: the categories that have one.
    let (_, block) = t
        .one("my budgets in October 2026", json!({ "show": "budgets" }))
        .await;
    let listed: Vec<&Value> = block.data["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| &row["name"])
        .collect();
    assert_eq!(block.data["filter"]["categories"], json!(listed));
    assert_eq!(block.data["exactRows"], json!(true));
    // Balances have no rows behind them.
    let (_, block) = t
        .one("my balances", json!({ "show": "balances", "as": "chart" }))
        .await;
    assert_eq!(block.data["exactRows"], json!(false));
    // More than 12 months: from the first that is drawn.
    let t = T::new();
    let account = t.account(json!({ "name": "Everyday", "type": "checking", "currency": "USD" }));
    for month in ["2025-08", "2025-12", "2026-11"] {
        t.pay(account, &format!("{month}-05"), "Shop", -10.0, "Groceries");
    }
    let (_, block) = t
        .one(
            "spending from August 2025 to November 2026",
            json!({ "show": "spending", "period": "2025-08..2026-11" }),
        )
        .await;
    assert_eq!(
        block.data["labels"][0],
        json!("Dec 2025"),
        "{}",
        block.title
    );
    assert_eq!(block.data["months"][0], json!("2025-12"));
    assert_eq!(block.data["months"].as_array().unwrap().len(), 12);
    assert_eq!(block.data["filter"]["from"], json!("2025-12-01"));
    assert_eq!(block.data["exactRows"], json!(true));
}

#[tokio::test]
async fn a_total_that_is_not_exact_says_so_in_its_own_row() {
    let t = T::new();
    t.account(
        json!({ "name": "Everyday", "type": "checking", "currency": "USD",
        "balance": { "amount": 100.0, "date": today() } }),
    );
    t.account(json!({ "name": "Old card", "type": "credit", "currency": "USD" }));
    t.account(json!({ "name": "Dubai", "type": "checking", "currency": "AED" }));
    let (_, block) = t
        .one(
            "my balances as a table",
            json!({ "show": "balances", "as": "table" }),
        )
        .await;
    let rows = block.data["rows"].as_array().unwrap();
    let totals: Vec<(&str, &Value)> = rows
        .iter()
        .filter(|r| r["name"] == "Total")
        .map(|r| (r["currency"].as_str().unwrap(), &r["note"]))
        .collect();
    assert_eq!(
        totals,
        [
            (
                "USD",
                &json!("Not exact: the balance of Old card is unknown.")
            ),
            ("AED", &json!("Not exact: the balance of Dubai is unknown.")),
        ]
    );
}

/// USD payments every month from September 2025 to October 2026, and an AED account.
fn fourteen_months() -> (T, i64, i64) {
    let t = T::new();
    let usd = t.account(json!({ "name": "Everyday", "type": "checking", "currency": "USD" }));
    let aed = t.account(json!({ "name": "Dubai", "type": "checking", "currency": "AED" }));
    for back in 0..14 {
        let month = month_before("2026-10-01", back);
        t.pay(usd, &format!("{month}-15"), "Shop", -10.0, "Groceries");
    }
    t.pay(aed, "2025-09-05", "Souk", -5000.0, "Groceries");
    (t, usd, aed)
}

#[tokio::test]
async fn a_cut_chart_says_only_what_is_of_its_months() {
    let (t, usd, aed) = fourteen_months();
    // A statement seems to be missing in September 2025, a month that isn't drawn.
    for (name, start, end, opening, closing) in [
        ("a.csv", "2025-08-01", "2025-09-10", 100, 200),
        ("b.csv", "2025-10-20", "2025-10-31", 900, 950),
    ] {
        t.f.1
            .with_conn(|c| {
                c.execute(
                    "INSERT INTO fin_statements (workspace, account_id, file_name, file_sha256, period_start, period_end, opening_minor, closing_minor, status, created_at)
                     VALUES ('/ws', ?1, ?2, ?2, ?3, ?4, ?5, ?6, 'verified', 0)",
                    params![usd, name, start, end, opening, closing],
                )
            })
            .unwrap();
    }
    let ask = || json!({ "show": "spending", "period": "2025-07..2026-10" });
    let (out, block) = t
        .one(
            "spending from July 2025 to October 2026 without rent",
            ask(),
        )
        .await;
    assert_eq!(block.data["labels"][0], json!("Nov 2025"));
    assert_eq!(block.data["also"], json!([]));
    assert_eq!(block.data["doubts"], json!([]));
    assert_eq!(
        block.data["notes"],
        json!(["Shown: November 2025 to October 2026. zanto can't leave anything out here."])
    );
    let period = "July 2025 to October 2026";
    for told in [
        format!("Total spent, {period}: "),
        "The chart shows only November 2025 to October 2026.".into(),
        format!("AED spent, {period}, not in this total."),
        "No data from July 2025 to August 2025.".into(),
        "1 thing may still change these numbers".into(),
    ] {
        assert!(out.contains(&told), "{told} in {out}");
    }
    // Both ends, before everything else that the model reads.
    let first = out.lines().nth(1);
    assert_eq!(
        first,
        Some("The chart shows only November 2025 to October 2026.")
    );
    // What is in a drawn month is in the line, and only that.
    t.pay(aed, "2026-03-05", "Souk", -7.0, "Groceries");
    let (_, block) = t
        .one("spending from July 2025 to October 2026", ask())
        .await;
    assert_eq!(
        block.data["also"],
        json!([{ "currency": "AED", "amount": 7.0 }])
    );
    // A table has every month, so it says the whole period.
    let args = json!({ "show": "spending", "period": "2025-07..2026-10", "as": "table" });
    let (out, block) = t.one("spending from July 2025 to October 2026", args).await;
    assert_eq!(block.data["also"][0]["amount"], json!(5007.0));
    assert_eq!(block.data["doubts"].as_array().unwrap().len(), 1);
    assert!(out.contains("Total spent: "), "{out}");
}

#[tokio::test]
async fn a_cut_line_of_balances_says_only_what_is_of_its_months() {
    let (t, _, _) = fourteen_months();
    t.account(
        json!({ "name": "Gold", "type": "investment", "currency": "USD",
        "balance": { "date": "2025-10-15", "amount": 1000.0 } }),
    );
    let args = json!({ "show": "balances", "by": "month", "period": "2025-09..2026-10",
        "only": "Gold" });
    let (out, block) = t
        .one("balances of Gold from September 2025 to October 2026", args)
        .await;
    let left_out = "Gold is left out before its first typed balance.";
    assert_eq!(block.data["labels"][0], json!("Nov 2025"));
    let notes = block.data["notes"].to_string();
    assert!(!notes.contains(left_out), "{notes}");
    let first = out.lines().nth(1);
    assert_eq!(
        first,
        Some("The chart shows only November 2025 to October 2026.")
    );
    assert!(out.contains(left_out), "{out}");
}

#[tokio::test]
async fn more_than_500_groups_say_how_many_show_as_table_leaves_out() {
    let t = T::new();
    let account = t.account(json!({ "name": "Everyday", "type": "checking", "currency": "USD" }));
    for i in 0..503u32 {
        let letter = |n: u32| char::from(b'a' + (n % 26) as u8);
        let name = format!("Shop {}{}", letter(i / 26), letter(i));
        t.pay(account, "2026-10-05", &name, -1.0, "Groceries");
    }
    let (_, block) = t
        .one(
            "spending by shop in October 2026",
            json!({ "show": "spending", "by": "shop" }),
        )
        .await;
    assert_eq!(block.data["all"]["labels"].as_array().unwrap().len(), 500);
    assert_eq!(
        block.data["all"]["note"],
        json!("3 more rows are not shown.")
    );
}

/// Longer than a row, and two that differ only after what a row has.
const STALL: &str = "Harbour Fruit And Vegetable Stall Of Testville";

#[tokio::test]
async fn shops_that_are_cut_alike_are_never_added_together() {
    let t = T::new();
    let account = t.account(json!({ "name": "Everyday", "type": "checking", "currency": "USD" }));
    let cut: String = STALL.chars().take(40).collect();
    let north = format!("{STALL} North");
    let south = format!("{STALL} South");
    let alone = "Lighthouse Keepers Cooperative Of Testville Bay";
    // The name of the shop's newest payment, and its payments.
    let shops: [(&str, &[(&str, i64)]); 5] = [
        (&north, &[(north.as_str(), 1100), (north.as_str(), 2200)]),
        (&south, &[(south.as_str(), 4400)]),
        // A shop of its own: exactly what the two are cut to.
        (&cut, &[(cut.as_str(), 800)]),
        (alone, &[(alone, 550)]),
        // One shop in two spellings.
        (
            "ZORBLAT MARKET",
            &[("ZORBLAT MARKET #0029", 300), ("ZORBLAT MARKET", 200)],
        ),
    ];
    let mut ledger: BTreeMap<String, i64> = BTreeMap::new();
    for (day, (shown, payments)) in shops.iter().enumerate() {
        for (at, (name, cents)) in payments.iter().enumerate() {
            // The newest last, and the first shop the newest of all.
            let date = format!("2026-10-{:02}", 20 - 3 * day + at);
            t.pay(account, &date, name, -(*cents as f64) / 100.0, "Groceries");
            *ledger.entry((*shown).to_string()).or_default() += cents;
        }
    }
    let (out, block) = t
        .one(
            "spending by shop in October 2026",
            json!({ "show": "spending", "by": "shop", "as": "table" }),
        )
        .await;
    let whole = |label: &str| {
        block.data["full"][label]
            .as_str()
            .unwrap_or(label)
            .to_string()
    };
    let rows = block.data["rows"].as_array().unwrap();
    let shown: BTreeMap<String, i64> = rows
        .iter()
        .map(|r| (whole(r["name"].as_str().unwrap()), cents(&r["v0"])))
        .collect();
    assert_eq!(shown, ledger);
    assert_eq!(rows.len(), shops.len());
    // Three are cut to the same: each has its own label, and the whole name on hover.
    let full = &block.data["full"];
    assert_eq!(full[format!("{cut} (1)")], json!(north));
    assert_eq!(full[format!("{cut} (2)")], json!(south));
    assert_eq!(full[format!("{cut} (3)")], json!(cut));
    assert_eq!(
        full[alone.chars().take(40).collect::<String>()],
        json!(alone)
    );
    assert!(out.contains(&format!("- {cut} (2): 44.00 USD")), "{out}");

    // A shop without the longer ones beside it has its own name, not theirs.
    t.pay(account, "2026-11-05", &cut, -1.0, "Groceries");
    let (_, block) = t
        .one(
            "spending by shop in November 2026",
            json!({ "show": "spending", "by": "shop", "as": "table" }),
        )
        .await;
    assert_eq!(block.data["rows"][0]["name"], json!(cut));
    assert_eq!(block.data["full"], Value::Null);
}

#[tokio::test]
async fn a_budgets_cut_name_is_never_that_of_an_account() {
    let t = T::new();
    let (account, category) = (format!("{STALL} North"), format!("{STALL} South"));
    let cut: String = STALL.chars().take(40).collect();
    let id = t.account(json!({ "name": account, "type": "checking", "currency": "USD" }));
    t.act(
        "save_category",
        json!({ "name": category, "type": "expense" }),
    );
    t.act(
        "save_budget",
        json!({ "category": category, "limit": 500.0, "currency": "USD" }),
    );
    t.pay(id, "2026-10-05", "Shop", -10.0, &category);
    for shape in ["table", "chart"] {
        let (_, block) = t
            .one(
                "my budgets in October 2026",
                json!({ "show": "budgets", "as": shape }),
            )
            .await;
        assert_eq!(
            block.data["full"],
            json!({ cut.clone(): category }),
            "{shape}"
        );
    }
}

#[tokio::test]
async fn accounts_and_categories_that_are_cut_alike_have_rows_of_their_own() {
    let t = T::new();
    let names = [format!("{STALL} North"), format!("{STALL} South")];
    let cut: String = STALL.chars().take(40).collect();
    let labels = [format!("{cut} (1)"), format!("{cut} (2)")];
    for (at, name) in names.iter().enumerate() {
        let account = t.account(json!({ "name": name, "type": "checking", "currency": "USD",
            "balance": { "amount": 100.0, "date": "2026-10-01" } }));
        t.act("save_category", json!({ "name": name, "type": "expense" }));
        t.act(
            "save_budget",
            json!({ "category": name, "limit": 500.0, "currency": "USD" }),
        );
        t.pay(account, "2026-10-05", "Shop", -10.0 * (at + 1) as f64, name);
    }
    let by_name = |block: &Block, key: &str| -> BTreeMap<String, i64> {
        let rows = block.data["rows"].as_array().unwrap().iter();
        rows.filter(|r| r["name"] != "Total")
            .map(|r| (r["name"].as_str().unwrap().to_string(), cents(&r[key])))
            .collect()
    };
    let expected =
        |a: i64, b: i64| BTreeMap::from([(labels[0].clone(), a), (labels[1].clone(), b)]);
    for (message, args, key, sums) in [
        (
            "spending by account in October 2026",
            json!({ "show": "spending", "by": "account", "as": "table" }),
            "v0",
            expected(1000, 2000),
        ),
        (
            "my balances",
            json!({ "show": "balances", "as": "table" }),
            "v0",
            expected(9000, 8000),
        ),
        (
            "my budgets in October 2026",
            json!({ "show": "budgets" }),
            "spent",
            expected(1000, 2000),
        ),
    ] {
        let (_, block) = t.one(message, args).await;
        assert_eq!(by_name(&block, key), sums, "{message}");
        for (label, name) in labels.iter().zip(&names) {
            assert_eq!(block.data["full"][label], json!(name), "{message}");
        }
    }
}
