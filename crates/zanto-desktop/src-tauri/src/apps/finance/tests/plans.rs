use super::overview::Dice;
use super::*;

/// The first day of the month `n` months ago.
fn month_ago(f: &Finance, n: u32) -> String {
    f.1.with_conn(|c| {
        let args = params![today(), format!("-{n} months")];
        c.query_row("SELECT date(?1, 'start of month', ?2)", args, |r| r.get(0))
    })
    .unwrap()
}

#[test]
fn a_budget_per_category_and_currency() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let save = |category: &str, currency: &str, limit: Value| json!({ "category": category, "currency": currency, "limit": limit });
    for limit in [100, 40] {
        act(&f, "save_budget", save("fun", "USD", json!(limit)));
    }
    act(&f, "save_budget", save("Fun", "EUR", json!(7)));
    let [film, back] = [("Film", -50.0), ("Film back", 5.0)]
        .map(|(name, amount)| typed(&f, bank, "2026-11-30", name, amount));
    act(
        &f,
        "set_category",
        json!({ "ids": [film, back], "category": "Fun" }),
    );
    let budgets = ask(&f, "budgets", json!({ "month": "2026-11" }))["budgets"].clone();
    assert_eq!(
        budgets,
        json!([
            { "id": 1, "category": "Fun", "currency": "USD", "limit": 40.0, "spent": 45.0, "left": -5.0 },
            { "id": budgets[1]["id"], "category": "Fun", "currency": "EUR", "limit": 7.0, "spent": 0.0, "left": 7.0 }
        ])
    );
    assert_eq!(
        ask(&f, "budgets", json!({ "month": "2026-12" }))["budgets"][0]["spent"],
        0.0
    );
    for bad in [
        save("Nope", "USD", json!(1)),
        save("Fun", "dollars", json!(1)),
        save("Fun", "USD", json!(0)),
    ] {
        refused(&f, "save_budget", bad);
    }
    assert!(f
        .0
        .query(&f.1, "budgets", json!({ "month": "2026-13" }))
        .is_err());
    act(&f, "delete_budget", json!({ "id": 1 }));
    assert_eq!(
        refused(&f, "delete_budget", json!({ "id": 1 })),
        "There is no budget with the id 1."
    );
}

#[test]
fn a_budget_is_suggested_only_from_three_full_months() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let spend = |months: u32, amount: f64| {
        let id = typed(&f, bank, &month_ago(&f, months), "Film", -amount);
        act(
            &f,
            "set_category",
            json!({ "ids": [id], "category": "Fun" }),
        );
    };
    let suggestions =
        || ask(&f, "budgets", json!({ "month": &today()[..7] }))["suggestions"].clone();
    spend(0, 500.0); // this month isn't full yet
    spend(1, 10.0);
    spend(3, 20.01);
    assert_eq!(suggestions(), json!([]), "a month is missing");
    typed(&f, bank, &month_ago(&f, 2), "No category", -1.0);
    // (10 + 0 + 20.01) / 3 = 10.0033
    assert_eq!(
        suggestions(),
        json!([{ "category": "Fun", "currency": "USD", "amount": 10.0 }])
    );
    act(
        &f,
        "save_budget",
        json!({ "category": "Fun", "currency": "USD", "limit": 9 }),
    );
    assert_eq!(suggestions(), json!([]));
}

#[test]
fn goals_show_what_is_reached_and_needed() {
    let f = app_and_store();
    let on = "2026-01-01";
    let bank = save_account(
        &f.0,
        &f.1,
        json!({ "name": "Bank", "balance": { "amount": 250, "date": on } }),
    );
    let card = save_account(
        &f.0,
        &f.1,
        json!({ "name": "Card", "type": "credit", "balance": { "amount": -300, "date": on } }),
    );
    let goal = |account: i64, kind: &str, target: f64, date: Value| json!({ "name": "G", "kind": kind, "accountId": account, "target": target, "targetDate": date });
    // A bit more than ten months from now.
    let date: String =
        f.1.with_conn(|c| {
            c.query_row(
                "SELECT date(?1, 'start of month', '+11 months')",
                [today()],
                |r| r.get(0),
            )
        })
        .unwrap();
    let id = act(&f, "save_goal", goal(bank, "savings", 1250.05, json!(date)))["id"].clone();
    act(&f, "save_goal", goal(card, "debt", 1000.0, Value::Null));
    let goals = ask(&f, "goals", json!({}))["goals"].clone();
    let months = if today().ends_with("-01") { 11 } else { 10 };
    assert_eq!(
        goals[0],
        json!({ "id": id, "name": "G", "kind": "savings", "accountId": bank, "account": "Bank", "currency": "USD", "target": 1250.05,
                "reached": 250.0, "rest": 1000.05, "targetDate": date, "monthly": if months == 10 { 100.01 } else { 90.92 }, "problem": null })
    );
    assert_eq!(
        [
            &goals[1]["reached"],
            &goals[1]["rest"],
            &goals[1]["monthly"]
        ],
        [&json!(700.0), &json!(300.0), &Value::Null]
    );
    assert_eq!(
        refused(&f, "save_goal", goal(bank, "savings", 5.0, Value::Null)),
        "This account already has a goal."
    );
    let mut changed = goal(bank, "savings", 200.0, json!(date));
    changed["id"] = id.clone();
    act(&f, "save_goal", changed);
    let first = ask(&f, "goals", json!({}))["goals"][0].clone();
    assert_eq!(
        [&first["rest"], &first["monthly"]],
        [&json!(0.0), &Value::Null],
        "reached"
    );
    act(&f, "delete_goal", json!({ "id": id }));
    assert_eq!(
        ask(&f, "goals", json!({}))["goals"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

/// Both can come from version 1.
#[test]
fn a_second_goal_on_an_account_and_one_without_don_t_count() {
    let f = app_and_store();
    let bank = save_account(
        &f.0,
        &f.1,
        json!({ "name": "Bank", "balance": { "amount": 250, "date": "2026-01-01" } }),
    );
    f.1.with_conn(|c| {
        for account in [Some(bank), Some(bank), None] {
            c.execute(
                "INSERT INTO fin_goals (workspace, name, kind, account_id, currency, target_minor, target_date)
                 VALUES ('/ws', 'G', 'savings', ?1, 'USD', 100000, '2999-01-01')",
                [account],
            )?;
        }
        Ok(())
    })
    .unwrap();
    let goals = ask(&f, "goals", json!({}))["goals"].clone();
    let shown = |i: usize| {
        [
            &goals[i]["problem"],
            &goals[i]["reached"],
            &goals[i]["rest"],
        ]
        .map(Clone::clone)
    };
    assert_eq!(shown(0), [Value::Null, json!(250.0), json!(750.0)]);
    assert_eq!(shown(1), [json!("not_counted"), json!(0.0), json!(1000.0)]);
    assert_eq!(shown(2), [json!("no_account"), json!(0.0), json!(1000.0)]);
    assert_eq!(
        (&goals[1]["monthly"], &goals[2]["account"]),
        (&Value::Null, &Value::Null)
    );
}

// ---- subscriptions ----

fn list(f: &Finance) -> Vec<(String, i64, bool)> {
    let all = ask(f, "subscriptions", json!({}))["subscriptions"].clone();
    let one = |s: &Value| {
        (
            s["shop"].as_str().unwrap().to_string(),
            minor(&s["amount"]),
            s["byHand"] == true,
        )
    };
    let mut out: Vec<_> = all.as_array().unwrap().iter().map(one).collect();
    out.sort();
    out
}

fn charge(f: &Finance, bank: i64, name: &str, amounts: &[f64], days: &[i64]) {
    for (amount, day) in amounts.iter().zip(days) {
        typed(f, bank, &days_ago(f, *day), name, -amount);
    }
}

#[test]
fn subscriptions_are_found() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let monthly = [65, 35, 5];
    charge(&f, bank, "APPLE 1", &[2.99, 2.99, 2.99], &monthly);
    charge(&f, bank, "Apple 2", &[9.99, 9.99, 11.98], &monthly); // up to 20 % more
    charge(&f, bank, "Two only", &[5.0, 5.0], &monthly);
    charge(&f, bank, "Too much", &[5.0, 5.0, 6.01], &monthly);
    charge(&f, bank, "Weekly", &[5.0, 5.0, 5.0], &[19, 12, 5]);
    charge(&f, bank, "Ended", &[5.0, 5.0, 5.0], &[131, 101, 71]);
    charge(&f, bank, "Just", &[5.0, 5.0, 5.0], &[130, 100, 70]);
    charge(&f, bank, "Middle", &[5.0, 5.0, 5.0], &[61, 31, 6]); // 30 and 25: the longer
    charge(&f, bank, "Planned", &[5.0, 5.0, 5.0], &[30, 0, -31]);
    let one = |shop: &str, amount: i64| (shop.to_string(), amount, false);
    assert_eq!(
        list(&f),
        [
            one("apple", 299),
            one("apple", 1198),
            one("just", 500),
            one("middle", 500)
        ]
    );

    let answer = ask(&f, "subscriptions", json!({}));
    let apple = find(&answer["subscriptions"], "amount", 11.98);
    assert_eq!(
        [
            &apple["min"],
            &apple["max"],
            &apple["name"],
            &apple["lastDate"],
            &apple["nextDate"]
        ],
        [
            &json!(9.99),
            &json!(11.98),
            &json!("Apple 2"),
            &json!(days_ago(&f, 5)),
            &json!(days_ago(&f, -25))
        ]
    );
    assert_eq!(
        answer["totals"],
        json!([{ "currency": "USD", "amount": 24.97 }])
    );

    // "Not a subscription" is about this one, also when the price changes a little.
    act(
        &f,
        "dismiss",
        json!({ "kind": "recurring", "key": apple["id"] }),
    );
    charge(&f, bank, "Apple 2", &[10.5], &[1]);
    assert_eq!(
        list(&f),
        [one("apple", 299), one("just", 500), one("middle", 500)]
    );
    let again = json!({ "kind": "recurring", "key": apple["id"] });
    assert_eq!(refused(&f, "dismiss", again), "This is no longer open.");
}

#[test]
fn a_monthly_bill_is_added_by_hand() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let rent = typed(&f, bank, &days_ago(&f, 20), "Rent 11", -900.0);
    let bill = |id: &Value| {
        act(
            &f,
            "dismiss",
            json!({ "kind": "bill", "key": id.to_string() }),
        )["change"]
            .clone()
    };
    assert_eq!(list(&f), []);
    bill(&rent);
    let hand = ("rent".to_string(), 90000, true);
    assert_eq!(list(&f), [hand]);
    assert_eq!(bill(&rent), Value::Null, "already there");
    let key = ask(&f, "subscriptions", json!({}))["subscriptions"][0]["id"].clone();
    act(&f, "dismiss", json!({ "kind": "recurring", "key": key }));
    assert_eq!(list(&f), []);
    // The user changes their mind.
    let newer = typed(&f, bank, &days_ago(&f, 1), "Rent 12", -910.0);
    bill(&newer);
    assert_eq!(list(&f), [("rent".to_string(), 91000, true)]);
    act(&f, "delete_transactions", json!({ "ids": [rent, newer] }));
    assert_eq!(list(&f), []);
    let pay = typed(&f, bank, "2026-11-01", "Pay", 5.0);
    refused(
        &f,
        "dismiss",
        json!({ "kind": "bill", "key": pay.to_string() }),
    );
}

#[test]
fn a_goal_of_another_workspace_is_left_alone() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    f.1.with_conn(|c| {
        c.execute_batch(
            "INSERT INTO fin_goals (id, workspace, name, kind, currency, target_minor) VALUES (7, '/other', 'Theirs', 'savings', 'USD', 100)",
        )
    })
    .unwrap();
    let goal = json!({ "id": 7, "name": "Mine", "kind": "savings", "accountId": bank, "target": 5, "targetDate": null });
    assert_eq!(
        refused(&f, "save_goal", goal),
        "There is no goal with the id 7."
    );
}

#[test]
fn a_bill_beside_a_subscription_takes_none_of_its_charges() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    charge(
        &f,
        bank,
        "Power",
        &[11.0, 10.0, 12.0, 10.5],
        &[100, 70, 40, 10],
    );
    let more = typed(&f, bank, &days_ago(&f, 5), "Power", -13.0);
    act(
        &f,
        "dismiss",
        json!({ "kind": "bill", "key": more.to_string() }),
    );
    let all = ask(&f, "subscriptions", json!({}))["subscriptions"].clone();
    let bill = find(&all, "byHand", true);
    assert_eq!(
        [&bill["min"], &bill["id"]],
        [&json!(13.0), &json!("power:USD:1300")]
    );
    assert_eq!(all.as_array().unwrap().len(), 2);

    // Charges up to 20 % below and above the bill: "not a subscription" still works.
    charge(&f, bank, "Water", &[12.0, 8.4], &[90, 50]);
    let water = typed(&f, bank, &days_ago(&f, 5), "Water", -10.0);
    act(
        &f,
        "dismiss",
        json!({ "kind": "bill", "key": water.to_string() }),
    );
    act(
        &f,
        "dismiss",
        json!({ "kind": "recurring", "key": "water:USD:1200" }),
    );
    assert!(list(&f).iter().all(|s| s.0 != "water"));
}

#[test]
fn subscriptions_never_share_an_id() {
    let f = app_and_store();
    save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let mut dice = Dice(20261227);
    for round in 0..500 {
        let ids = f.1.with_conn(|c| {
            c.execute_batch("DELETE FROM fin_marks; DELETE FROM fin_transactions")?;
            for _ in 0..12 {
                c.execute(
                    "INSERT INTO fin_transactions (workspace, account_id, amount_minor, direction, merchant, transaction_date, created_at)
                     VALUES ('/ws', 1, ?1, 'out', 'Power', date(?2, ?3), 0)",
                    params![800 + dice.roll(80) as i64 * 10, today(), format!("-{} days", dice.roll(130))],
                )?;
                if dice.roll(2) == 0 {
                    add_mark(c, "/ws", "bill", &c.last_insert_rowid().to_string())?;
                }
            }
            Ok(find_subscriptions(c, "/ws").map_err(|e| e.0))
        });
        let ids: Vec<String> = ids
            .unwrap()
            .unwrap()
            .iter()
            .map(Subscription::key)
            .collect();
        let different: HashSet<&String> = ids.iter().collect();
        assert_eq!(different.len(), ids.len(), "round {round}: {ids:?}");
    }
}

// ---- goals on a balance that nobody knows ----

/// Reached, rest and monthly of each goal.
fn progress(f: &Finance) -> Vec<[Value; 3]> {
    let goals = ask(f, "goals", json!({}))["goals"].clone();
    let shown = |g: &Value| [&g["reached"], &g["rest"], &g["monthly"]].map(Clone::clone);
    goals.as_array().unwrap().iter().map(shown).collect()
}

fn add_goal(f: &Finance, account: i64, kind: &str) {
    let goal = json!({ "name": kind, "kind": kind, "accountId": account, "target": 500_000, "targetDate": "2099-01-01" });
    act(f, "save_goal", goal);
}

const UNKNOWN: [Value; 3] = [Value::Null, Value::Null, Value::Null];

#[test]
fn a_goal_says_nothing_about_progress_until_the_balance_is_typed() {
    for kind in ["checking", "investment"] {
        for goal in ["savings", "debt"] {
            let f = app_and_store();
            let account = json!({ "name": "A", "type": kind });
            let id = save_account(&f.0, &f.1, account);
            add_goal(&f, id, goal);
            assert_eq!(progress(&f), [UNKNOWN], "{kind} {goal}");
            // Its payments alone don't make it known.
            if kind == "checking" {
                typed(&f, id, "2026-01-02", "Pay", 100.0);
                assert_eq!(progress(&f), [UNKNOWN], "{goal}");
            }
            // A true 0 is a balance like any other.
            let zero = json!({ "id": id, "name": "A", "type": kind, "balance": { "amount": 0, "date": today() } });
            save_account(&f.0, &f.1, zero);
            let [reached, rest, monthly] = progress(&f).remove(0);
            let expected = match goal {
                "savings" => (json!(0.0), json!(500_000.0), true),
                // Nothing is owed any more.
                _ => (json!(500_000.0), json!(0.0), false),
            };
            assert_eq!(
                (reached, rest, monthly.is_number()),
                expected,
                "{kind} {goal}"
            );
        }
    }
}

#[test]
fn a_statement_makes_the_balance_of_a_goal_known() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    add_goal(&f, bank, "savings");
    assert_eq!(progress(&f), [UNKNOWN]);
    import(&f.1, bank, NOVEMBER, json!({}));
    let [reached, rest, monthly] = progress(&f).remove(0);
    assert_eq!((reached, rest), (json!(140.0), json!(499_860.0)));
    assert!(monthly.is_number());
}
