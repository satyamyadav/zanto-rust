use super::*;

fn overview(f: &Finance, args: Value) -> Value {
    ask(f, "overview", args)
}

/// What is left of this month's money: an account with data of today, and an income.
fn ready() -> (Finance, i64) {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    typed(&f, bank, &today(), "Tea", -10.0);
    act(&f, "save_money_settings", json!({ "monthlyIncome": 1000 }));
    (f, bank)
}

fn left(f: &Finance) -> Value {
    overview(f, json!({}))["leftToSpend"].clone()
}

#[test]
fn the_parts_of_left_to_spend() {
    let (f, bank) = ready();
    assert_eq!(
        left(&f),
        json!({ "state": "ok", "amount": 990.0, "income": 1000.0, "spent": 10.0, "budgets": 0.0, "subscriptions": 0.0 })
    );
    // What is left in each budget, never less than 0.
    let film = typed(&f, bank, &today(), "Film", -50.0);
    act(
        &f,
        "set_category",
        json!({ "ids": [film], "category": "Fun" }),
    );
    for (category, limit) in [("Fun", 40), ("Home", 300)] {
        act(
            &f,
            "save_budget",
            json!({ "category": category, "currency": "USD", "limit": limit }),
        );
    }
    assert_eq!(
        (&left(&f)["budgets"], &left(&f)["amount"]),
        (&json!(300.0), &json!(640.0))
    );
    typed(&f, bank, &today(), "Car", -700.0);
    assert_eq!(left(&f)["amount"], -60.0);

    assert_eq!(
        overview(&f, json!({ "month": "2026-01" }))["leftToSpend"],
        Value::Null
    );
    assert_eq!(
        overview(&f, json!({ "currency": "EUR" }))["leftToSpend"],
        Value::Null
    );
    act(&f, "save_money_settings", json!({ "monthlyIncome": null }));
    assert_eq!(left(&f), json!({ "state": "no_income" }));
}

#[test]
fn only_subscriptions_still_due_this_month_are_subtracted() {
    let (f, _) = ready();
    let s = |next: &str, last: &str, category: Option<&str>| Subscription {
        shop: "s".into(),
        name: "S".into(),
        category: category.map(String::from),
        currency: "USD".into(),
        first: 500,
        amount: 500,
        min: 500,
        max: 500,
        last_date: last.into(),
        next_date: next.into(),
        by_hand: false,
    };
    let budget = Budget {
        id: 1,
        category: "Home".into(),
        currency: "USD".into(),
        limit: 0,
        spent: 0,
    };
    let budgets = [budget];
    let due = |s: Subscription| {
        let left = f.1.with_conn(|c| {
            Ok(
                super::super::overview::left_to_spend(c, "/ws", 0, &budgets, &[s], "2026-12")
                    .map_err(|e| e.0),
            )
        });
        minor(&left.unwrap().unwrap()["subscriptions"])
    };
    assert_eq!(due(s("2026-12-31", "2026-11-30", None)), 500);
    assert_eq!(due(s("2027-01-01", "2026-12-01", None)), 0, "next month");
    assert_eq!(
        due(s("2026-12-31", "2026-12-01", None)),
        0,
        "charged already"
    );
    assert_eq!(
        due(s("2026-12-31", "2026-11-30", Some("Home"))),
        0,
        "in its budget"
    );
    assert_eq!(due(s("2026-12-31", "2026-11-30", Some("Fun"))), 500);
}

#[test]
fn a_bill_typed_ahead_is_not_subtracted_twice() {
    let (f, bank) = ready();
    let (_, end) = month_days(&today()[..7]).unwrap();
    let before = |days: i64| {
        let args = params![end, format!("-{days} days")];
        f.1.with_conn(|c| c.query_row("SELECT date(?1, ?2)", args, |r| r.get::<_, String>(0)))
            .unwrap()
    };
    for days in [91, 61, 31] {
        typed(&f, bank, &before(days), "Rent", -300.0);
    }
    let parts = || {
        [
            left(&f)["spent"].clone(),
            left(&f)["subscriptions"].clone(),
            left(&f)["amount"].clone(),
        ]
    };
    assert_eq!(parts(), [10.0, 300.0, 690.0]);
    typed(&f, bank, &end, "Rent", -300.0);
    assert_eq!(parts(), [310.0, 0.0, 690.0]);
}

#[test]
fn left_to_spend_needs_data_of_every_open_bank_and_card_account() {
    let (f, _) = ready();
    let card = save_account(&f.0, &f.1, json!({ "name": "Card", "type": "credit" }));
    save_account(&f.0, &f.1, json!({ "name": "Savings", "type": "savings" }));
    let state = || left(&f)["state"].clone();
    assert_eq!(state(), "old_data", "the card has none");
    typed(&f, card, &days_ago(&f, 8), "Old", -1.0);
    typed(&f, card, &days_ago(&f, -3), "Planned", -1.0);
    assert_eq!(state(), "old_data");
    act(&f, "close_account", json!({ "id": card }));
    assert_eq!(state(), "ok", "a closed account doesn't make data old");
    act(&f, "reopen_account", json!({ "id": card }));
    typed(&f, card, &days_ago(&f, 7), "Newer", -1.0);
    assert_eq!(state(), "ok");
}

#[test]
fn a_month_shows_its_own_numbers() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let euro = save_account(&f.0, &f.1, json!({ "name": "Euro", "currency": "EUR" }));
    let categories = ["Home", "Fun", "Fees", "Gifts", "Travel", "Health"];
    for (i, category) in categories.iter().enumerate() {
        let id = typed(&f, bank, "2026-05-31", category, -10.0 * (i + 1) as f64);
        act(
            &f,
            "set_category",
            json!({ "ids": [id], "category": category }),
        );
        let limit = if i == 0 { 5 } else { 1000 };
        act(
            &f,
            "save_budget",
            json!({ "category": category, "currency": "USD", "limit": limit }),
        );
    }
    typed(&f, bank, "2026-05-01", "?", -5.0);
    typed(&f, bank, "2026-03-15", "Pay", 70.0);
    typed(&f, euro, "2026-06-15", "Bahn", -3.0);
    let may = overview(&f, json!({ "month": "2026-05" }));
    assert_eq!(
        [&may["count"], &may["spent"], &may["income"], &may["net"]],
        [&json!(7), &json!(215.0), &json!(0.0), &json!(-215.0)]
    );
    let bars: Vec<&Value> = may["categories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| &c["category"])
        .collect();
    assert_eq!(bars, ["Health", "Travel", "Gifts", "Fees", "Fun"]);
    assert_eq!(
        may["others"],
        json!({ "categories": ["Home", null], "amount": 15.0 })
    );
    let budgets: Vec<&Value> = may["budgets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| &b["category"])
        .collect();
    assert_eq!(
        budgets,
        ["Home", "Health", "Travel", "Gifts"],
        "the fullest, not the largest"
    );
    assert_eq!(
        (
            may["byMonth"].as_array().unwrap().len(),
            &may["byMonth"][0]["month"]
        ),
        (6, &json!("2025-12"))
    );
    assert_eq!(
        may["byMonth"][3],
        json!({ "month": "2026-03", "income": 70.0, "spent": 0.0 })
    );
    assert_eq!(may["months"], json!([&today()[..7], "2026-05", "2026-03"]));
    assert_eq!(
        (&may["latestMonth"], &may["currencies"]),
        (&json!("2026-05"), &json!(["USD", "EUR"]))
    );
    assert_eq!(may["uncategorized"], 3, "in all months and currencies");
    let march = overview(&f, json!({ "month": "2026-03" }));
    assert_eq!(
        (&march["categories"], &march["others"]),
        (&json!([]), &Value::Null)
    );
    assert!(f
        .0
        .query(&f.1, "overview", json!({ "month": "March" }))
        .is_err());
}

/// A small random generator, so that a failure can be repeated.
pub(super) struct Dice(pub(super) u64);

impl Dice {
    pub(super) fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

/// Every number of the overview is the sum of the rows that a click on it shows.
#[test]
fn totals_equal_their_rows_in_1000_random_ledgers() {
    let mut dice = Dice(20261227);
    let f = app_and_store();
    // Twice as fast: most of the time SQLite only reads the text of the queries.
    f.1.with_conn(|c| {
        c.set_prepared_statement_cache_capacity(200);
        Ok(())
    })
    .unwrap();
    for (name, kind, currency) in [
        ("Bank", "checking", "USD"),
        ("Card", "credit", "USD"),
        ("Euro", "checking", "EUR"),
    ] {
        save_account(
            &f.0,
            &f.1,
            json!({ "name": name, "type": kind, "currency": currency }),
        );
    }
    let names = ["Tea", "PAYMENT", "Refund payment", "Bus 12"];
    for round in 0..1000 {
        f.1.with_conn(|c| {
            c.execute_batch("BEGIN; DELETE FROM fin_transactions; DELETE FROM fin_transfers")?;
            for _ in 0..25 {
                let category = Some(dice.roll(17) as i64).filter(|c| *c > 0);
                let by = ["user", "rule", "file", "ai"][dice.roll(4) as usize];
                c.execute(
                    "INSERT INTO fin_transactions (workspace, account_id, category_id, category_by, amount_minor, direction,
                                                   merchant, transaction_date, created_at, excluded, deleted_at)
                     VALUES ('/ws', ?1, ?2, CASE WHEN ?2 IS NOT NULL THEN ?3 END, ?4, ?5, ?6, ?7, 0, ?8, ?9)",
                    params![
                        1 + dice.roll(3) as i64, category, by, 1 + dice.roll(99_999) as i64, ["in", "out"][dice.roll(2) as usize],
                        names[dice.roll(4) as usize], format!("2026-0{}-{:02}", 1 + dice.roll(3), 1 + dice.roll(28)),
                        [None, None, None, None, None, None, Some("other"), Some("transfer")][dice.roll(8) as usize],
                        (dice.roll(10) == 0).then_some(1),
                    ],
                )?;
            }
            // A transfer between two accounts, if there is a pair.
            c.execute("INSERT INTO fin_transfers (id, workspace, transfer_date) VALUES (1, '/ws', '2026-01-01')", [])?;
            c.execute("UPDATE fin_transactions SET transfer_id = 1 WHERE id = (SELECT MIN(id) FROM fin_transactions WHERE direction = 'out')", [])?;
            c.execute_batch("COMMIT")
        })
        .unwrap();

        let currency = ["USD", "EUR"][round % 2];
        let ov = overview(&f, json!({ "month": "2026-03", "currency": currency }));
        let sum = |extra: Value| -> i64 {
            let mut filter =
                json!({ "currency": currency, "from": "2026-03-01", "to": "2026-03-31" });
            filter
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            let rows = found(&f, filter);
            rows.iter()
                .map(|r| {
                    if r["direction"] == "in" {
                        minor(&r["amount"])
                    } else {
                        -minor(&r["amount"])
                    }
                })
                .sum()
        };
        let context = format!("round {round}");
        assert_eq!(
            minor(&ov["income"]),
            sum(json!({ "counts": "income" })),
            "{context}"
        );
        assert_eq!(
            minor(&ov["spent"]),
            -sum(json!({ "counts": "spending" })),
            "{context}"
        );
        assert_eq!(
            minor(&ov["net"]),
            sum(json!({ "counts": "both" })),
            "{context}"
        );
        for m in &ov["byMonth"].as_array().unwrap()[3..] {
            let (from, to) = month_days(m["month"].as_str().unwrap()).unwrap();
            let of = |counts: &str| sum(json!({ "from": from, "to": to, "counts": counts }));
            assert_eq!(
                (minor(&m["income"]), minor(&m["spent"])),
                (of("income"), -of("spending")),
                "{context}"
            );
        }
        let mut bars = 0;
        for c in ov["categories"].as_array().unwrap() {
            assert_eq!(
                minor(&c["amount"]),
                -sum(json!({ "counts": "spending", "categories": [c["category"]] })),
                "{context}"
            );
            bars += minor(&c["amount"]);
        }
        if !ov["others"].is_null() {
            let rows =
                -sum(json!({ "counts": "spending", "categories": ov["others"]["categories"] }));
            assert_eq!(minor(&ov["others"]["amount"]), rows, "{context}");
            bars += rows;
        }
        assert_eq!(bars, minor(&ov["spent"]), "{context}");
        let without = found(&f, json!({ "categories": [null], "counts": "both" })).len();
        assert_eq!(ov["uncategorized"], without, "{context}");
    }
}

/// The month `back` months before this one.
fn ago(back: usize) -> String {
    last_n_months(&today()[..7], back + 1).swap_remove(0)
}

/// The first and last month of the chart when `month` is open.
fn chart(f: &Finance, month: &str, currency: &str) -> (String, String) {
    let shown = overview(f, json!({ "month": month, "currency": currency }));
    let six = shown["byMonth"].as_array().unwrap();
    assert_eq!(six.len(), 6);
    let at = |i: usize| six[i]["month"].as_str().unwrap().to_string();
    (at(0), at(5))
}

fn paid(f: &Finance, account: i64, back: usize, amount: f64) {
    typed(f, account, &format!("{}-01", ago(back)), "Tea", amount);
}

/// The six months of the chart when `month` is open.
fn six(f: &Finance, month: &str) -> Vec<String> {
    let shown = overview(f, json!({ "month": month }));
    let six = shown["byMonth"].as_array().unwrap();
    six.iter()
        .map(|m| m["month"].as_str().unwrap().to_string())
        .collect()
}

/// Opens `month`, then every month of its chart.
fn stays(f: &Finance, month: &str) {
    let shown = six(f, month);
    assert!(shown.contains(&month.to_string()), "{month} in {shown:?}");
    for other in &shown {
        assert_eq!(six(f, other), shown, "{month}, then {other}");
    }
}

/// The month `n` months after this one.
fn ahead(n: i32) -> String {
    let today = today();
    let at = today[..4].parse::<i32>().unwrap() * 12 + today[5..7].parse::<i32>().unwrap() - 1 + n;
    format!("{:04}-{:02}", at / 12, at % 12 + 1)
}

#[test]
fn opening_a_month_of_the_chart_never_moves_it() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    for back in 0..20 {
        paid(&f, bank, back, -10.0);
    }
    // Typed ahead, more than a year away.
    typed(&f, bank, &format!("{}-01", ahead(14)), "Tea", -1.0);
    for back in 0..20 {
        stays(&f, &ago(back));
    }
    for n in 1..=14 {
        stays(&f, &ahead(n));
    }
    // Blocks of six, counted back from this month; across the turn of the year.
    for (open, first, last) in [(0, 5, 0), (5, 5, 0), (6, 11, 6), (11, 11, 6), (12, 17, 12)] {
        assert_eq!(
            chart(&f, &ago(open), "USD"),
            (ago(first), ago(last)),
            "{open}"
        );
    }
    // Typed ahead: blocks counted forward from this month.
    for (open, first, last) in [(1, 1, 6), (6, 1, 6), (7, 7, 12), (14, 13, 18)] {
        assert_eq!(
            chart(&f, &ahead(open), "USD"),
            (ahead(first), ahead(last)),
            "{open} ahead"
        );
    }
}

#[test]
fn with_old_data_the_blocks_are_counted_from_the_newest_payments() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    for back in 4..24 {
        paid(&f, bank, back, -10.0);
    }
    for back in 4..24 {
        stays(&f, &ago(back));
    }
    assert_eq!(chart(&f, &ago(10), "USD"), (ago(15), ago(10)));
    // Nothing yet in the months after them: they show the newest six.
    for back in 0..4 {
        assert_eq!(chart(&f, &ago(back), "USD"), (ago(9), ago(4)), "{back}");
    }
}

#[test]
fn old_data_ends_the_chart_only_once_half_of_it_would_be_empty() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let euro = save_account(&f.0, &f.1, json!({ "name": "Euro", "currency": "EUR" }));
    assert_eq!(chart(&f, &ago(0), "USD"), (ago(5), ago(0)), "no data");
    // Each currency by its own payments.
    paid(&f, bank, 2, -10.0);
    paid(&f, euro, 3, -10.0);
    paid(&f, euro, 5, -10.0);
    assert_eq!(chart(&f, &ago(0), "USD"), (ago(5), ago(0)), "two empty");
    assert_eq!(chart(&f, &ago(2), "USD"), (ago(5), ago(0)));
    for back in [0, 3, 5, 8] {
        assert_eq!(chart(&f, &ago(back), "EUR"), (ago(8), ago(3)), "{back}");
    }
    assert_eq!(chart(&f, &ago(9), "EUR"), (ago(14), ago(9)));
}

#[test]
fn the_month_before_is_known_also_for_the_first_column() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    paid(&f, bank, 7, -30.0);
    paid(&f, bank, 5, -20.0);
    paid(&f, bank, 0, -10.0);
    let before = |back| overview(&f, json!({ "month": ago(back) }))["before"].clone();
    let month = |back, spent: f64| json!({ "month": ago(back), "income": 0.0, "spent": spent });
    // The first column: its month before isn't in the chart, and is empty here.
    assert_eq!(before(5), month(6, 0.0));
    assert_eq!(before(6), month(7, 30.0));
    assert_eq!(before(0), month(1, 0.0));
    assert_eq!(before(7), Value::Null, "before the first payment");
}
