//! Accounts that only have a typed balance (deposit or investment).

use super::*;

/// The arguments of `save_account` for such an account, with a balance if `balance` has one.
fn deposit(name: &str, currency: &str, balance: Option<(f64, &str)>) -> Value {
    let mut args = json!({ "name": name, "type": "investment", "currency": currency });
    if let Some((amount, date)) = balance {
        args["balance"] = json!({ "amount": amount, "date": date });
    }
    args
}

fn add_deposit(f: &Finance, name: &str, currency: &str, balance: Option<(f64, &str)>) -> i64 {
    save_account(&f.0, &f.1, deposit(name, currency, balance))
}

/// Type a balance. The answer is the id of the change.
fn type_balance(f: &Finance, id: i64, amount: f64, date: &str) -> Value {
    let account = one(f, id, json!({}));
    let mut args = deposit(
        account["name"].as_str().unwrap(),
        account["currency"].as_str().unwrap(),
        Some((amount, date)),
    );
    args["id"] = json!(id);
    act(f, "save_account", args)["change"].clone()
}

fn one(f: &Finance, id: i64, args: Value) -> Value {
    find(&ask(f, "accounts", args)["accounts"], "id", id)
}

/// Balance and its day, at the end of `day`.
fn on(f: &Finance, id: i64, day: &str) -> (f64, Value) {
    let a = one(f, id, json!({ "on": day }));
    assert_eq!(a["asOf"], a["balanceDate"]);
    (a["balance"].as_f64().unwrap(), a["asOf"].clone())
}

fn now(f: &Finance, id: i64) -> (f64, Value) {
    on(f, id, &today())
}

fn undo_change(f: &Finance, change: &Value) {
    let out = act(f, "undo", json!({ "ids": [change] }));
    assert_eq!(out["blockedBy"], json!([]), "{out}");
}

fn count(f: &Finance, table: &str) -> i64 {
    f.1.with_conn(|c| c.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)))
        .unwrap()
}

#[test]
fn the_example_of_the_spec() {
    let f = app_and_store();
    let yesterday = days_ago(&f, 1);
    let everyday = save_account(
        &f.0,
        &f.1,
        json!({ "name": "Everyday", "balance": { "amount": 5000, "date": &yesterday } }),
    );
    let pune = add_deposit(&f, "Pune deposit", "INR", Some((200_000.0, &yesterday)));
    act(&f, "save_rate", json!({ "from": "INR", "rate": 0.012 }));
    let state = || {
        let overview = ask(&f, "overview", json!({}));
        [
            one(&f, everyday, json!({}))["balance"].clone(),
            one(&f, pune, json!({}))["balance"].clone(),
            overview["spent"].clone(),
            overview["combined"]["amount"].clone(),
        ]
        .map(|v| v.as_f64().unwrap())
    };
    assert_eq!(state(), [5000.0, 200_000.0, 0.0, 7400.0]);

    let out = typed(&f, everyday, &today(), "To Pune", -1000.0);
    assert_eq!(state(), [4000.0, 200_000.0, 1000.0, 6400.0]);

    act(
        &f,
        "set_excluded",
        json!({ "ids": [out], "value": "transfer" }),
    );
    assert_eq!(state(), [4000.0, 200_000.0, 0.0, 6400.0]);

    type_balance(&f, pune, 283_000.0, &today());
    assert_eq!(state(), [4000.0, 283_000.0, 0.0, 7396.0]);
}

#[test]
fn typing_a_balance_changes_no_spending_income_left_to_spend_or_budget() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    act(
        &f,
        "save_money_settings",
        json!({ "currency": "USD", "monthlyIncome": 3000 }),
    );
    typed(&f, bank, &today(), "Pay", 2000.0);
    typed(&f, bank, &today(), "Shop", -40.0);
    act(
        &f,
        "save_budget",
        json!({ "category": "Fun", "currency": "USD", "limit": 100 }),
    );
    let month = &today()[..7];
    let numbers = || {
        let overview = ask(&f, "overview", json!({}));
        let budgets = ask(&f, "budgets", json!({ "month": month }));
        let kept = [
            "spent",
            "income",
            "net",
            "leftToSpend",
            "byMonth",
            "categories",
            "budgets",
            "subscriptions",
        ];
        (kept.map(|k| overview[k].clone()), budgets)
    };
    let before = numbers();
    assert_eq!(before.0[3]["state"], "ok");

    let pune = add_deposit(&f, "Pune deposit", "USD", Some((500.0, &days_ago(&f, 90))));
    type_balance(&f, pune, 9000.0, &today());
    type_balance(&f, pune, 100.0, &today());
    add_deposit(&f, "Not typed", "USD", None);
    assert_eq!(numbers(), before);
}

#[test]
fn the_balance_of_a_day_is_the_last_one_typed_for_it_or_earlier() {
    let f = app_and_store();
    let id = add_deposit(&f, "Pune deposit", "INR", None);
    assert_eq!(now(&f, id), (0.0, Value::Null));

    let june = type_balance(&f, id, 600.0, "2026-06-03");
    let march = type_balance(&f, id, 300.0, "2026-03-03");
    assert_eq!(now(&f, id), (600.0, json!("2026-06-03")));
    assert_eq!(on(&f, id, "2026-06-03"), (600.0, json!("2026-06-03")));
    assert_eq!(on(&f, id, "2026-06-02"), (300.0, json!("2026-03-03")));
    assert_eq!(on(&f, id, "2026-03-31"), (300.0, json!("2026-03-03")));
    assert_eq!(on(&f, id, "2026-02-28"), (0.0, Value::Null));

    undo_change(&f, &march);
    assert_eq!(now(&f, id), (600.0, json!("2026-06-03")));
    assert_eq!(on(&f, id, "2026-03-31"), (0.0, Value::Null));
    undo_change(&f, &june);
    assert_eq!(now(&f, id), (0.0, Value::Null));
    assert_eq!(count(&f, "fin_balances"), 0);
}

#[test]
fn the_same_day_again_replaces_the_balance_and_undo_brings_it_back() {
    let f = app_and_store();
    let id = add_deposit(&f, "Pune deposit", "USD", None);
    let first = type_balance(&f, id, 100.0, "2026-06-03");
    let second = type_balance(&f, id, 250.25, "2026-06-03");
    assert_eq!(now(&f, id).0, 250.25);
    assert_eq!(count(&f, "fin_balances"), 1);

    // The first can't be undone while the second is on top of it.
    let blocked = act(&f, "undo", json!({ "ids": [first] }));
    assert_eq!(blocked["blockedBy"][0]["id"], second);
    undo_change(&f, &second);
    assert_eq!(now(&f, id).0, 100.0);
    undo_change(&f, &first);
    assert_eq!(now(&f, id), (0.0, Value::Null));
}

#[test]
fn a_balance_is_kept_in_the_smallest_unit_and_never_of_the_future() {
    let f = app_and_store();
    let yen = add_deposit(&f, "Yen", "JPY", Some((1500.0, &today())));
    let dinar = add_deposit(&f, "Dinar", "KWD", Some((1.234, &today())));
    let stored: String =
        f.1.with_conn(|c| {
            c.query_row(
                "SELECT group_concat(typeof(amount_minor) || ' ' || amount_minor, ', ')
                 FROM (SELECT amount_minor FROM fin_balances ORDER BY account_id)",
                [],
                |r| r.get(0),
            )
        })
        .unwrap();
    assert_eq!(stored, "integer 1500, integer 1234");
    assert_eq!((now(&f, yen).0, now(&f, dinar).0), (1500.0, 1.234));
    let fraction =
        f.1.with_conn(|c| c.execute("UPDATE fin_balances SET amount_minor = 10.5", params![]));
    assert!(fraction.is_err());

    let mut late = deposit("Late", "USD", Some((1.0, &days_ago(&f, -1))));
    assert!(refused(&f, "save_account", late.clone()).contains("future"));
    late["balance"] = json!({ "amount": 1.001, "date": today() });
    refused(&f, "save_account", late);
    assert_eq!(count(&f, "fin_accounts"), 2);
    assert_eq!(count(&f, "fin_balances"), 2);
}

#[test]
fn the_currency_is_fixed_once_a_balance_is_typed() {
    let f = app_and_store();
    let id = add_deposit(&f, "Pune deposit", "USD", None);
    let mut args = deposit("Pune deposit", "INR", None);
    args["id"] = json!(id);
    act(&f, "save_account", args.clone());

    type_balance(&f, id, 10.0, &today());
    args["currency"] = json!("USD");
    assert!(refused(&f, "save_account", args.clone()).contains("currency"));
    args["balance"] = json!({ "amount": 10, "date": today() });
    assert!(refused(&f, "save_account", args).contains("currency"));
    assert_eq!(one(&f, id, json!({}))["currency"], "INR");
}

#[test]
fn the_kind_cant_change_to_or_from_it() {
    let f = app_and_store();
    let pune = add_deposit(&f, "Pune deposit", "USD", None);
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    for (id, name, kind) in [
        (pune, "Pune deposit", "savings"),
        (bank, "Bank", "investment"),
    ] {
        let args = json!({ "id": id, "name": name, "type": kind, "currency": "USD" });
        assert!(refused(&f, "save_account", args).contains("kind"));
    }
    assert_eq!(one(&f, pune, json!({}))["type"], "investment");
    assert_eq!(one(&f, bank, json!({}))["type"], "checking");
}

#[test]
fn closing_types_0_for_today_and_undo_restores_both() {
    let f = app_and_store();
    let id = add_deposit(&f, "Pune deposit", "USD", Some((900.0, &days_ago(&f, 10))));
    for typed_today in [false, true] {
        if typed_today {
            type_balance(&f, id, 950.0, &today());
        }
        let before = now(&f, id);
        assert_eq!(worth(&f, "USD"), before.0);
        let closed = act(&f, "close_account", json!({ "id": id }))["change"].clone();
        assert_eq!(now(&f, id), (0.0, json!(today())));
        assert_eq!(one(&f, id, json!({}))["closed"], true);
        assert_eq!(worth(&f, "USD"), 0.0);
        // The older days keep what they had.
        assert_eq!(on(&f, id, &days_ago(&f, 1)).0, 900.0);

        undo_change(&f, &closed);
        assert_eq!(now(&f, id), before);
        assert_eq!(one(&f, id, json!({}))["closed"], false);
    }
    // Reopening keeps the 0.
    act(&f, "close_account", json!({ "id": id }));
    act(&f, "reopen_account", json!({ "id": id }));
    assert_eq!(now(&f, id).0, 0.0);

    // Another kind of account gets no balance.
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let rows = count(&f, "fin_balances");
    act(&f, "close_account", json!({ "id": bank }));
    assert_eq!(count(&f, "fin_balances"), rows);
}

#[test]
fn an_old_balance_still_counts_and_says_so() {
    let f = app_and_store();
    let id = add_deposit(&f, "Pune deposit", "USD", Some((70.0, &days_ago(&f, 36))));
    let old = || one(&f, id, json!({}))["balanceOld"].clone();
    assert_eq!((old(), worth(&f, "USD")), (json!(true), 70.0));
    assert_eq!(
        find(&ask(&f, "overview", json!({}))["accounts"], "id", id)["balanceOld"],
        true
    );
    type_balance(&f, id, 80.0, &days_ago(&f, 35));
    assert_eq!(old(), false);

    // Unknown is not old: it has the other note.
    let none = add_deposit(&f, "Not typed", "USD", None);
    assert_eq!(one(&f, none, json!({}))["balanceOld"], false);
    assert_eq!(one(&f, none, json!({}))["balanceDate"], Value::Null);
    assert_eq!(worth(&f, "USD"), 80.0);

    // A closed one that was paid out has nothing to include.
    act(&f, "close_account", json!({ "id": id }));
    let later = days_ago(&f, -40);
    assert_eq!(one(&f, id, json!({ "on": later }))["balanceOld"], false);
}

#[test]
fn each_currency_has_its_own_total_until_the_user_types_a_rate() {
    let f = app_and_store();
    save_account(
        &f.0,
        &f.1,
        json!({ "name": "Bank", "balance": { "amount": 100, "date": today() } }),
    );
    add_deposit(&f, "Pune deposit", "INR", Some((5000.0, &today())));
    add_deposit(&f, "Shares", "USD", Some((20.0, &today())));
    let totals = ask(&f, "accounts", json!({}));
    assert_eq!(worth(&f, "USD"), 120.0);
    assert_eq!(worth(&f, "INR"), 5000.0);
    assert_eq!(totals["combined"], Value::Null);
    act(&f, "save_rate", json!({ "from": "INR", "rate": 0.012 }));
    assert_eq!(ask(&f, "accounts", json!({}))["combined"]["amount"], 180.0);
}

#[test]
fn a_goal_follows_the_typed_balance_and_keeps_the_account() {
    let f = app_and_store();
    let id = add_deposit(&f, "Pune deposit", "USD", Some((250.0, &today())));
    let goal = json!({ "name": "House", "kind": "savings", "accountId": id, "target": 1000 });
    act(&f, "save_goal", goal);
    let goals = || ask(&f, "goals", json!({}))["goals"][0].clone();
    assert_eq!(
        (goals()["reached"].clone(), goals()["rest"].clone()),
        (json!(250.0), json!(750.0))
    );
    assert_eq!(one(&f, id, json!({}))["inUse"], true);
    assert!(refused(&f, "delete_account", json!({ "id": id })).contains("Close it"));
}

#[test]
fn deleting_takes_the_balances_along_and_undo_brings_them_back() {
    let f = app_and_store();
    let id = add_deposit(&f, "Pune deposit", "USD", Some((250.0, "2026-03-03")));
    type_balance(&f, id, 300.0, "2026-06-03");
    assert_eq!(one(&f, id, json!({}))["inUse"], false);
    let deleted = act(&f, "delete_account", json!({ "id": id }))["change"].clone();
    assert_eq!(count(&f, "fin_balances"), 0);
    undo_change(&f, &deleted);
    assert_eq!(now(&f, id), (300.0, json!("2026-06-03")));
    assert_eq!(on(&f, id, "2026-05-01"), (250.0, json!("2026-03-03")));
}

#[test]
fn adding_the_account_cant_be_undone_under_a_later_balance() {
    let f = app_and_store();
    let mut args = deposit("Pune deposit", "USD", Some((250.0, "2026-03-03")));
    args["type"] = json!("investment");
    let out = act(&f, "save_account", args);
    let id = out["id"].as_i64().unwrap();
    let later = type_balance(&f, id, 300.0, "2026-06-03");
    let blocked = act(&f, "undo", json!({ "ids": [out["change"]] }));
    assert_eq!(blocked["blockedBy"][0]["id"], later);
    act(&f, "undo", json!({ "ids": [out["change"], later] }));
    assert_eq!(count(&f, "fin_accounts"), 0);
    assert_eq!(count(&f, "fin_balances"), 0);
}
