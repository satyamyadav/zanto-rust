use super::*;

fn balance_of(f: &Finance, id: i64, on: Option<&str>) -> i64 {
    let accounts = ask(f, "accounts", json!({ "on": on }));
    minor(&find(&accounts["accounts"], "id", id)["balance"])
}

fn set_balance(f: &Finance, id: i64, amount: f64, date: &str) {
    let account = json!({ "id": id, "name": "Bank", "type": "checking", "currency": "USD",
                          "balance": { "amount": amount, "date": date } });
    act(f, "save_account", account);
}

fn question(f: &Finance, id: i64) -> Value {
    find(&ask(f, "accounts", json!({}))["accounts"], "id", id)["question"].clone()
}

#[test]
fn currencies_are_never_added_together() {
    let f = app_and_store();
    let accounts = [
        ("Dubai", "AED", 1000.0),
        ("Kuwait", "KWD", 1.5),
        ("Tokyo", "JPY", 500.0),
    ];
    for (name, currency, amount) in accounts {
        let balance = json!({ "amount": amount, "date": "2026-01-01" });
        save_account(
            &f.0,
            &f.1,
            json!({ "name": name, "currency": currency, "balance": balance }),
        );
    }
    let now = today();
    typed(&f, 1, &now, "Food", -100.0);
    typed(&f, 2, &now, "Food", -0.125);
    let all = ask(&f, "accounts", json!({}));
    assert_eq!(
        all["totals"],
        json!([{ "currency": "AED", "amount": 900.0 }, { "currency": "KWD", "amount": 1.375 }, { "currency": "JPY", "amount": 500.0 }])
    );
    assert_eq!(all["combined"], Value::Null);
    for (currency, spent) in [("AED", 100.0), ("KWD", 0.125), ("JPY", 0.0)] {
        assert_eq!(
            ask(&f, "overview", json!({ "currency": currency }))["spent"],
            spent
        );
    }
    let rate = |from: &str, rate: f64| act(&f, "save_rate", json!({ "from": from, "rate": rate }));
    rate("KWD", 12.0);
    assert_eq!(
        ask(&f, "accounts", json!({}))["combined"],
        Value::Null,
        "a rate is missing"
    );
    rate("JPY", 0.025);
    // 900 + 1.375 × 12 + 500 × 0.025
    let combined = json!({ "currency": "AED", "amount": 929.0 });
    assert_eq!(ask(&f, "accounts", json!({}))["combined"], combined);
    assert_eq!(
        refused(&f, "save_rate", json!({ "from": "AED", "rate": 2 })),
        "AED is already the main currency."
    );
}

#[test]
fn a_balance_typed_for_a_past_day_counts_only_what_came_after() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    typed(&f, bank, "2026-11-05", "Before", -10.0);
    typed(&f, bank, "2026-11-10", "Same day", -20.0);
    typed(&f, bank, "2026-11-12", "After", -30.0);
    assert_eq!(
        balance_of(&f, bank, None),
        -6000,
        "unknown: the sum of the rows"
    );
    set_balance(&f, bank, 500.0, "2026-11-10");
    assert_eq!(balance_of(&f, bank, None), 47000);
    // Backwards too: at the end of each day.
    assert_eq!(balance_of(&f, bank, Some("2026-11-11")), 50000);
    assert_eq!(balance_of(&f, bank, Some("2026-11-09")), 52000);
    assert_eq!(balance_of(&f, bank, Some("2026-11-04")), 53000);

    let add = |date: &str| {
        let row = json!({ "accountId": bank, "direction": "out", "name": "Late", "amount": 1, "date": date });
        act(&f, "add_transaction", row)["beforeBalance"].clone()
    };
    assert_eq!(
        [add("2026-11-10"), add("2026-11-11")],
        [json!(true), json!(false)]
    );
    assert_eq!(balance_of(&f, bank, None), 46900);
}

#[test]
fn a_balance_typed_for_today_counts_what_is_typed_later_today() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let (now, tomorrow) = (today(), days_ago(&f, -1));
    typed(&f, bank, &now, "Coffee", -5.0);
    set_balance(&f, bank, 100.0, &now);
    assert_eq!(balance_of(&f, bank, None), 10000, "the coffee is in it");
    typed(&f, bank, &now, "Lunch", -20.0);
    assert_eq!(balance_of(&f, bank, None), 8000);
    typed(&f, bank, &tomorrow, "Rent", -50.0);
    assert_eq!(balance_of(&f, bank, None), 8000, "not before its day");
    assert_eq!(balance_of(&f, bank, Some(&tomorrow)), 3000);
    // Older rows, typed or from a file, don't move it.
    typed(&f, bank, &days_ago(&f, 3), "Old", -7.0);
    import(&f.1, bank, NOVEMBER, json!({}));
    assert_eq!(balance_of(&f, bank, None), 8000);
    // A new balance clears the old marks: lunch is in this one.
    set_balance(&f, bank, 70.0, &now);
    assert_eq!(balance_of(&f, bank, None), 7000);
    let future = json!({ "id": bank, "name": "Bank", "type": "checking", "currency": "USD", "balance": { "amount": 1, "date": tomorrow } });
    assert_eq!(
        refused(&f, "save_account", future),
        "The day of the balance can't be in the future."
    );
}

#[test]
fn a_statement_that_disagrees_with_the_typed_balance_asks() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    set_balance(&f, bank, 95.0, "2026-11-20");
    assert_eq!(question(&f, bank), Value::Null);
    let id = import(&f.1, bank, NOVEMBER, json!({}))["statementId"].clone();
    // 100 − 10 on the 13th; the pay of the 30th comes later.
    let asked = question(&f, bank);
    assert_eq!(
        asked,
        json!({ "key": asked["key"], "date": "2026-11-20", "typed": 95.0, "statement": 90.0, "statementId": id, "file": "made-up.csv" })
    );
    assert_eq!(
        balance_of(&f, bank, None),
        14500,
        "a file never moves a balance by itself"
    );

    // Only a checked statement asks, and without the rows that the user left out.
    let sql = |sql: &str| f.1.with_conn(|c| c.execute_batch(sql)).unwrap();
    sql("UPDATE fin_statements SET status = 'accepted'");
    assert_eq!(question(&f, bank), Value::Null);
    sql("UPDATE fin_statements SET status = 'verified'; UPDATE fin_statement_rows SET ignored = 1");
    assert_eq!(question(&f, bank)["statement"], 100.0);
    sql("UPDATE fin_statement_rows SET ignored = 0");

    let keep = json!({ "kind": "balance", "key": asked["key"] });
    let kept = act(&f, "dismiss", keep.clone());
    assert_eq!(question(&f, bank), Value::Null);
    assert_eq!(refused(&f, "dismiss", keep), "This is no longer open.");
    assert_eq!(
        refused(&f, "use_statement_balance", json!({ "accountId": bank })),
        "There is no open question about this account."
    );
    act(&f, "undo", json!({ "ids": [kept["change"]] }));

    act(&f, "use_statement_balance", json!({ "accountId": bank }));
    assert_eq!(
        (question(&f, bank), balance_of(&f, bank, None)),
        (Value::Null, 14000)
    );
    // Other numbers are a new question.
    set_balance(&f, bank, 96.0, "2026-11-20");
    assert_eq!(question(&f, bank)["typed"], 96.0);
    set_balance(&f, bank, 90.0, "2026-11-20");
    assert_eq!(question(&f, bank), Value::Null);
}

#[test]
fn an_accepted_statement_sets_no_balance_but_asks() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let id = import(&f.1, bank, BROKEN, json!({}))["statementId"].clone();
    act(&f, "finish_statement", json!({ "id": id, "accept": true }));
    let account = ask(&f, "accounts", json!({}))["accounts"][0].clone();
    assert_eq!(
        (&account["balance"], &account["balanceDate"]),
        (&json!(-8.5), &Value::Null)
    );
    let asked = &account["question"];
    assert_eq!(
        (&asked["typed"], &asked["statement"], &asked["date"]),
        (&Value::Null, &json!(140.0), &json!("2026-12-12"))
    );
    act(&f, "use_statement_balance", json!({ "accountId": bank }));
    assert_eq!(balance_of(&f, bank, None), 13150);
}

#[test]
fn accounts_are_closed_or_deleted_but_never_lost() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let empty = save_account(&f.0, &f.1, json!({ "name": "Empty" }));
    typed(&f, bank, "2026-11-01", "Tea", -5.0);
    let named = |id: Value, name: &str, currency: &str| json!({ "id": id, "name": name, "type": "checking", "currency": currency });
    assert_eq!(
        refused(&f, "save_account", named(json!(empty), "BANK", "USD")),
        "There is already an account \"BANK\"."
    );
    assert_eq!(
        refused(&f, "save_account", named(json!(bank), "Bank", "EUR")),
        "The currency can't change, because this account is in use."
    );
    act(&f, "save_account", named(json!(empty), "Empty", "EUR"));
    assert_eq!(
        refused(&f, "delete_account", json!({ "id": bank })),
        "This account is in use. Close it instead."
    );
    assert_eq!(
        refused(&f, "delete_account", json!({ "id": 99 })),
        "There is no account with the id 99."
    );

    act(&f, "close_account", json!({ "id": bank }));
    let all = ask(&f, "accounts", json!({}));
    assert_eq!(
        (&all["accounts"][1]["name"], &all["accounts"][1]["closed"]),
        (&json!("Bank"), &json!(true)),
        "last"
    );
    assert_eq!(all["totals"][0]["amount"], -5.0, "its balance still counts");
    act(&f, "reopen_account", json!({ "id": bank }));
    act(&f, "delete_account", json!({ "id": empty }));
    let all = ask(&f, "accounts", json!({}));
    assert_eq!(
        (
            all["accounts"].as_array().unwrap().len(),
            &all["accounts"][0]["closed"]
        ),
        (1, &json!(false))
    );
}

#[test]
fn an_account_says_until_when_it_has_data() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let dated = |days: i64| {
        let day = days_ago(&f, days);
        format!("Date,Description,Amount\n{day},Tea,-1.00\n")
    };
    let get = || ask(&f, "accounts", json!({}))["accounts"][0].clone();
    assert_eq!(
        (&get()["asOf"], &get()["lastStatement"]),
        (&Value::Null, &Value::Null)
    );
    import(&f.1, bank, &dated(36), json!({}));
    assert_eq!(
        (&get()["importDue"], &get()["asOf"]),
        (&json!(true), &json!(days_ago(&f, 36)))
    );
    typed(&f, bank, &days_ago(&f, -5), "Planned", -1.0);
    typed(&f, bank, &days_ago(&f, 4), "Bus", -1.0);
    assert_eq!(
        (&get()["importDue"], &get()["asOf"]),
        (&json!(true), &json!(days_ago(&f, 4)))
    );
    import(&f.1, bank, &dated(35), json!({}));
    assert_eq!(
        (&get()["importDue"], &get()["lastStatement"]["end"]),
        (&json!(false), &json!(days_ago(&f, 35)))
    );
}

#[test]
fn a_new_main_currency_clears_the_income_and_the_rates() {
    let f = app_and_store();
    for (name, currency) in [("A", "USD"), ("B", "EUR")] {
        save_account(&f.0, &f.1, json!({ "name": name, "currency": currency }));
    }
    let settings = || ask(&f, "money_settings", json!({}));
    assert_eq!(
        settings(),
        json!({ "currency": null, "monthlyIncome": null })
    );
    act(&f, "save_rate", json!({ "from": "EUR", "rate": 1.1 }));
    act(
        &f,
        "save_money_settings",
        json!({ "currency": "USD", "monthlyIncome": 2600.5 }),
    );
    assert_eq!(
        settings(),
        json!({ "currency": "USD", "monthlyIncome": 2600.5 })
    );
    let rates = || ask(&f, "accounts", json!({}))["rates"].clone();
    assert_eq!(
        rates(),
        json!([{ "from": "EUR", "rate": 1.1, "date": today() }])
    );

    let change = act(&f, "save_money_settings", json!({ "currency": "EUR" }))["change"].clone();
    assert_eq!(
        settings(),
        json!({ "currency": "EUR", "monthlyIncome": null })
    );
    let stored = f
        .1
        .with_conn(|c| c.query_row("SELECT COUNT(*) FROM fin_rates", [], |r| r.get::<_, i64>(0)));
    assert_eq!(stored.unwrap(), 0);
    act(&f, "undo", json!({ "ids": [change] }));
    assert_eq!(
        (
            settings()["monthlyIncome"].clone(),
            rates()[0]["rate"].clone()
        ),
        (json!(2600.5), json!(1.1))
    );
    act(&f, "save_money_settings", json!({ "monthlyIncome": null }));
    assert_eq!(
        settings(),
        json!({ "currency": "USD", "monthlyIncome": null })
    );
}

/// "Not in the balance yet" was about the balance of the first account.
#[test]
fn a_payment_that_moves_to_another_account_is_in_the_balance_there() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    set_balance(&f, bank, 100.0, &today());
    let lunch = typed(&f, bank, &today(), "Lunch", -20.0);
    assert_eq!(balance_of(&f, bank, None), 8000);
    let balance = json!({ "amount": 50, "date": today() });
    let other = save_account(&f.0, &f.1, json!({ "name": "Other", "balance": balance }));
    act(
        &f,
        "update_transaction",
        json!({ "id": lunch, "set": { "accountId": other } }),
    );
    assert_eq!(
        [balance_of(&f, bank, None), balance_of(&f, other, None)],
        [10000, 5000]
    );
}

#[test]
fn only_a_checked_statement_raises_the_balance_question() {
    let plain = "Opening balance,100.00\nDate,Description,Amount\n13/11/2026,Netflix,-10.00\n30/11/2026,Pay,50.00\n";
    let f = app_and_store();
    let new = |name: &str, amount: f64| {
        let balance = json!({ "amount": amount, "date": "2026-11-20" });
        save_account(&f.0, &f.1, json!({ "name": name, "balance": balance }))
    };
    // Held, then accepted, then without a check.
    let bank = new("Bank", 95.0);
    let broken = NOVEMBER.replace("140.00", "141.00");
    let id = import(&f.1, bank, &broken, json!({}))["statementId"].clone();
    assert_eq!(question(&f, bank), Value::Null, "held");
    act(&f, "finish_statement", json!({ "id": id, "accept": true }));
    assert_eq!(question(&f, bank), Value::Null, "accepted");
    let other = new("Other", 95.0);
    assert_eq!(
        import(&f.1, other, plain, json!({}))["status"],
        "unverified"
    );
    assert_eq!(question(&f, other), Value::Null, "not checked");

    // A row that the user left out isn't in the statement's balance.
    let third = new("Third", 90.0);
    let twice = NOVEMBER.replace("30/11/2026", "14/11/2026,Netflix,10.00,,90.00\n30/11/2026");
    let held = import(&f.1, third, &twice, json!({}));
    assert_eq!(held["status"], "held");
    let rows = ask(&f, "statement", json!({ "id": held["statementId"] }))["rows"].clone();
    act(
        &f,
        "fix_statement_row",
        json!({ "id": rows[1]["id"], "ignored": true }),
    );
    act(
        &f,
        "finish_statement",
        json!({ "id": held["statementId"], "accept": false }),
    );
    assert_eq!(question(&f, third), Value::Null, "90 is right");
    let other = json!({ "id": third, "name": "Third", "type": "checking", "currency": "USD",
        "balance": { "amount": 80, "date": "2026-11-20" } });
    act(&f, "save_account", other);
    assert_eq!(question(&f, third)["statement"], 90.0);
}

#[test]
fn a_held_statement_gives_an_account_no_balance() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let id = import(&f.1, bank, BROKEN, json!({}))["statementId"].clone();
    let state = || {
        let a = ask(&f, "accounts", json!({}))["accounts"][0].clone();
        [&a["balance"], &a["balanceDate"], &a["question"]].map(Value::clone)
    };
    assert_eq!(state(), [json!(0.0), Value::Null, Value::Null]);
    // Also not when another one goes.
    let november = import(&f.1, bank, NOVEMBER, json!({}))["statementId"].clone();
    assert_eq!(state()[0], 140.0);
    act(&f, "remove_statement", json!({ "id": november }));
    assert_eq!(state(), [json!(0.0), Value::Null, Value::Null]);
    act(&f, "discard_statement", json!({ "id": id }));
    assert_eq!(state(), [json!(0.0), Value::Null, Value::Null]);
}
