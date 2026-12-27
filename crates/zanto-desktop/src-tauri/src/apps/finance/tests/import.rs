use super::*;

#[test]
fn a_verified_statement_fills_the_ledger_once() {
    let (app, ds, _dir) = app_and_store();
    let bank = save_account(&app, &ds, json!({ "name": "Bank", "type": "checking" }));
    app.action(
        &ds,
        "save_category_rule",
        json!({ "merchant_contains": "netflix", "category": "entertainment" }),
    )
    .unwrap();

    let r = import(&ds, bank, NOVEMBER, json!({}));
    assert_eq!(
        (&r["status"], &r["row_count"], &r["asks_opening"]),
        (&json!("verified"), &json!(2), &json!(false))
    );
    assert_eq!(
        (&r["money_in"], &r["money_out"], &r["closing"]),
        (&json!(50.0), &json!(10.0), &json!(140.0))
    );
    assert_eq!(balance(&app, &ds, "Bank"), 140.0);
    let rows = app
        .query(
            &ds,
            "list_transactions",
            json!({ "category": "entertainment" }),
        )
        .unwrap();
    assert_eq!(
        find(&rows["rows"], "merchant", "Netflix")["source"],
        json!("import")
    );

    let again = import(&ds, bank, NOVEMBER, json!({}));
    assert_eq!(again["problem"]["code"], json!("already_imported"));
    assert_eq!(row_count(&app, &ds), 2);

    // Two equal purchases stay two. The first row is checked against November's closing
    // balance, as December has no opening balance.
    let r = import(&ds, bank, DECEMBER, json!({}));
    assert_eq!(
        (&r["status"], &r["opening"], &r["opening_confirmed"]),
        (&json!("verified"), &json!(140.0), &json!(true))
    );
    assert_eq!(
        (row_count(&app, &ds), balance(&app, &ds, "Bank")),
        (5, 100.0)
    );

    assert!(app
        .action(&ds, "delete_account", json!({ "id": bank }))
        .is_err());
}

#[test]
fn a_first_row_that_does_not_follow_the_last_statement_is_held() {
    let (app, ds, _dir) = app_and_store();
    let bank = save_account(&app, &ds, json!({ "name": "Bank" }));
    import(&ds, bank, NOVEMBER, json!({}));
    let r = import(
        &ds,
        bank,
        &DECEMBER.replacen("4.50,,135.50", "5.50,,135.50", 1),
        json!({}),
    );
    assert_eq!(
        (&r["status"], &r["break"]["line"]),
        (&json!("held"), &json!(2))
    );
    assert_eq!(balance(&app, &ds, "Bank"), 140.0);
}

#[test]
fn a_held_statement_waits_until_it_is_corrected() {
    let (app, ds, dir) = app_and_store();
    let bank = save_account(&app, &ds, json!({ "name": "Bank" }));
    let r = import(&ds, bank, BROKEN, json!({}));
    assert_eq!(r["status"], json!("held"));
    assert_eq!(
        r["break"],
        json!({ "row": 1, "line": 4, "expected": 131.5, "printed": 131.0 })
    );
    assert_eq!((row_count(&app, &ds), balance(&app, &ds, "Bank")), (0, 0.0));

    // It survives a restart.
    drop((app, ds));
    let ds = DataStore::open_at(&dir.path().join("test.db"), "/ws").unwrap();
    let app = FinanceApp::default();
    let list = app.query(&ds, "statements", json!({})).unwrap();
    assert_eq!(
        (
            &list["statements"][0]["status"],
            &list["statements"][0]["account"]
        ),
        (&json!("held"), &json!("Bank"))
    );
    let id = r["statement_id"].clone();

    let s = app.query(&ds, "statement", json!({ "id": id })).unwrap();
    let bad = s["break"]["row_id"].clone();
    assert_eq!(bad, s["rows"][1]["id"]);
    assert!(app
        .action(&ds, "finish_statement", json!({ "id": id }))
        .is_err());
    for wrong in [
        json!({ "amount": 0 }),
        json!({ "amount": "x" }),
        json!({ "date": "2026-02-30" }),
        json!({ "direction": "up" }),
    ] {
        let mut args = wrong.clone();
        args["id"] = bad.clone();
        assert!(
            app.action(&ds, "fix_statement_row", args).is_err(),
            "{wrong}"
        );
    }

    let s = app
        .action(
            &ds,
            "fix_statement_row",
            json!({ "id": bad, "amount": 4.5 }),
        )
        .unwrap();
    assert_eq!(
        (&s["check"], &s["break"]),
        (&json!("verified"), &Value::Null)
    );
    // What was printed is kept next to the correction.
    assert_eq!(
        (&s["rows"][1]["amount"], &s["rows"][1]["printed"]["amount"]),
        (&json!(4.5), &json!(4.0))
    );
    assert_eq!(
        (&s["rows"][1]["changed"], &s["rows"][0]["changed"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(row_count(&app, &ds), 0);

    let s = app
        .action(&ds, "finish_statement", json!({ "id": id }))
        .unwrap();
    assert_eq!(s["status"], json!("verified"));
    assert_eq!(
        (row_count(&app, &ds), balance(&app, &ds, "Bank")),
        (2, 131.0)
    );
    // Now it is in the ledger, so it can't be changed or put in twice.
    for (action, args) in [
        ("finish_statement", json!({ "id": id })),
        ("discard_statement", json!({ "id": id })),
        ("fix_statement_row", json!({ "id": bad, "amount": 9 })),
    ] {
        assert!(app.action(&ds, action, args).is_err(), "{action}");
    }
    assert_eq!(row_count(&app, &ds), 2);
}

#[test]
fn held_rows_can_be_added_ignored_accepted_or_discarded() {
    let (app, ds, _dir) = app_and_store();
    let bank = save_account(&app, &ds, json!({ "name": "Bank" }));
    let r = import(&ds, bank, BROKEN, json!({}));
    let id = r["statement_id"].clone();
    let s = app.query(&ds, "statement", json!({ "id": id })).unwrap();
    let (first, second) = (s["rows"][0]["id"].clone(), s["rows"][1]["id"].clone());

    // The missing 0.50, between the two rows.
    let s = app.action(&ds, "add_statement_row", json!({ "id": id, "after": first, "date": "2026-12-14", "description": "Fee", "amount": 0.5, "direction": "out" })).unwrap();
    assert_eq!(
        (
            &s["check"],
            &s["rows"][1]["added"],
            &s["rows"][1]["description"]
        ),
        (&json!("verified"), &json!(true), &json!("Fee"))
    );
    let s = app
        .action(
            &ds,
            "fix_statement_row",
            json!({ "id": s["rows"][1]["id"], "ignored": true }),
        )
        .unwrap();
    assert_eq!(s["break"]["row_id"], second);

    let s = app
        .action(&ds, "finish_statement", json!({ "id": id, "accept": true }))
        .unwrap();
    // It doesn't add up, so its opening balance isn't taken without asking.
    assert_eq!(
        (&s["status"], &s["asks_opening"]),
        (&json!("accepted"), &json!(true))
    );
    assert_eq!(
        (row_count(&app, &ds), balance(&app, &ds, "Bank")),
        (2, -8.5)
    );
    app.action(&ds, "use_statement_opening", json!({ "id": id }))
        .unwrap();
    assert_eq!(balance(&app, &ds, "Bank"), 131.5);

    let other = import(&ds, bank, &BROKEN.replace("Coffee", "Tea"), json!({}));
    let list = app
        .action(
            &ds,
            "discard_statement",
            json!({ "id": other["statement_id"] }),
        )
        .unwrap();
    assert_eq!(list["statements"].as_array().unwrap().len(), 1);
    assert_eq!(
        import(&ds, bank, &BROKEN.replace("Coffee", "Tea"), json!({}))["status"],
        json!("held")
    );
}

#[test]
fn an_unknown_direction_must_be_answered_even_when_accepting() {
    let (app, ds, _dir) = app_and_store();
    let bank = save_account(&app, &ds, json!({ "name": "Bank" }));
    let r = import(
        &ds,
        bank,
        "Date,Description,Amount,Balance\n13/12/2026,Pay,100,110.00\n14/12/2026,Tea,5.25,104.75\n",
        json!({}),
    );
    assert_eq!(
        (&r["status"], &r["rows"][0]["direction"]),
        (&json!("held"), &Value::Null)
    );
    let id = r["statement_id"].clone();
    assert!(app
        .action(&ds, "finish_statement", json!({ "id": id, "accept": true }))
        .is_err());
    let s = app.query(&ds, "statement", json!({ "id": id })).unwrap();
    app.action(
        &ds,
        "fix_statement_row",
        json!({ "id": s["rows"][0]["id"], "direction": "in" }),
    )
    .unwrap();
    app.action(&ds, "finish_statement", json!({ "id": id }))
        .unwrap();
    assert_eq!(balance(&app, &ds, "Bank"), 104.75);
}

#[test]
fn answers_are_remembered_per_account() {
    let (app, ds, _dir) = app_and_store();
    let bank = save_account(&app, &ds, json!({ "name": "Bank" }));
    let other = save_account(&app, &ds, json!({ "name": "Other" }));
    let text = |month: &str| {
        format!("Date,Description,Amount\n01/{month}/2026,Tea,-5.25\n02/{month}/2026,Tea,-5.25\n")
    };
    assert_eq!(
        import(&ds, bank, &text("10"), json!({}))["asks"],
        json!(["day_first"])
    );
    assert_eq!(row_count(&app, &ds), 0);

    let r = import(&ds, bank, &text("10"), json!({ "day_first": true }));
    assert_eq!(
        (&r["status"], &r["start"]),
        (&json!("unverified"), &json!("2026-10-01"))
    );
    assert_eq!(
        import(&ds, bank, &text("11"), json!({}))["start"],
        json!("2026-11-01")
    );
    // Another bank with the same column names may write dates the other way.
    assert_eq!(
        import(&ds, other, &text("12"), json!({}))["asks"],
        json!(["day_first"])
    );
}

#[test]
fn the_opening_balance_comes_from_the_earliest_statement() {
    let (app, ds, _dir) = app_and_store();
    let bank = save_account(&app, &ds, json!({ "name": "Bank" }));
    import(&ds, bank, &DECEMBER.replace("01/12", "13/12"), json!({}));
    assert_eq!(balance(&app, &ds, "Bank"), 100.0);
    // An earlier file moves the start back; the balance now stays the same.
    import(&ds, bank, NOVEMBER, json!({}));
    let accounts = app.query(&ds, "accounts", json!({})).unwrap();
    assert_eq!(
        (
            &accounts["accounts"][0]["opening_balance"],
            &accounts["accounts"][0]["balance"]
        ),
        (&json!(100.0), &json!(100.0))
    );
    // Something typed for a day before the first statement is already in its balance.
    app.action(
        &ds,
        "add_transaction",
        json!({ "amount": 7, "account": "Bank", "date": "2026-10-01" }),
    )
    .unwrap();
    assert_eq!(balance(&app, &ds, "Bank"), 100.0);

    // A typed opening balance is only replaced if the user agrees.
    let typed = save_account(&app, &ds, json!({ "name": "Typed", "opening_balance": 5 }));
    let r = import(&ds, typed, &NOVEMBER.replace("Netflix", "Water"), json!({}));
    assert_eq!(
        (&r["asks_opening"], balance(&app, &ds, "Typed")),
        (&json!(true), 45.0)
    );
    app.action(
        &ds,
        "use_statement_opening",
        json!({ "id": r["statement_id"] }),
    )
    .unwrap();
    assert_eq!(balance(&app, &ds, "Typed"), 140.0);
}

#[test]
fn refused_files_change_nothing() {
    let (app, ds, _dir) = app_and_store();
    let bank = save_account(&app, &ds, json!({ "name": "Bank" }));
    for (name, bytes, code) in [
        ("a.docx", "x", "unsupported"),
        ("a.pdf", "x", "damaged"),
        ("a.csv", "", "damaged"),
        (
            "a.csv",
            "Date,Description,Amount\n13/12/2026,Tea,abc\n",
            "unreadable_rows",
        ),
    ] {
        let file = StatementFile::read(name, bytes.as_bytes(), None);
        let r = import_statement(&ds, &file, &json!({ "account_id": bank }), "user").unwrap();
        assert_eq!(r["problem"]["code"], json!(code), "{name}");
    }
    let file = StatementFile::read("a.csv", NOVEMBER.as_bytes(), None);
    assert!(import_statement(&ds, &file, &json!({ "account_id": 99 }), "user").is_err());
    assert_eq!(
        app.query(&ds, "statements", json!({})).unwrap(),
        json!({ "statements": [] })
    );
}

#[test]
fn the_private_checker_prints_no_text_or_amounts() {
    for text in [
        NOVEMBER,
        BROKEN,
        "Date,Description,Amount\n13/12/2026,Tea,abc\n",
        "secret,words\n",
    ] {
        let out = describe(
            "Netflix.csv",
            text.as_bytes(),
            None,
            false,
            "USD",
            &Value::Null,
        );
        for private in [
            "Netflix", "Coffee", "Tea", "abc", "secret", "4.50", "140", "2026",
        ] {
            assert!(!out.contains(private), "{private:?} in {out}");
        }
    }
    assert!(
        describe("a.csv", BROKEN.as_bytes(), None, false, "USD", &Value::Null)
            .starts_with("result: held\nbreaks at: row 2\n")
    );
}

#[test]
fn the_private_checker_compares_with_expected_rows() {
    let text = "Date,Description,Amount,Balance\n2026-11-03,Tea,-4.50,95.50\n2026-11-04,Pay,10.00,105.50\n";
    let row = |date: &str, text: &str, cents: i64| json!({ "date": date, "description": text, "cents": cents, "currency": "USD" });
    let good = json!({
        "account_type": "checking", "account_currency": "USD", "outcome": "checked",
        "opening_cents": null, "closing_cents": null,
        "rows": [row("2026-11-03", "Tea", -450), row("2026-11-04", "Pay", 1000)],
    });
    let run = |text: &str, expected: &Value, choices: &Value| {
        compare("a.csv", text.as_bytes(), expected, choices)
    };
    assert_eq!(run(text, &good, &Value::Null), "same");

    let mut other = good.clone();
    other["outcome"] = json!("held");
    other["closing_cents"] = json!(10550);
    other["rows"] = json!([row("2026-11-02", "Tea", 450)]);
    assert_eq!(
        run(text, &other, &Value::Null),
        "outcome: found checked\nclosing balance\nrow 1: date, cents\nrow 2: not expected"
    );

    // A question first, then the rows after the answer.
    let foreign = text.replace("Date,Description,Amount,Balance", "Tag,Zweck,Betrag,Saldo");
    let mut asked = good.clone();
    asked["outcome"] = json!("ask:columns");
    asked["then"] = json!("checked");
    let answer = json!({ "columns": { "date": 0, "description": 1, "amount": 2, "balance": 3 } });
    assert_eq!(
        run(&foreign, &asked, &Value::Null),
        "rows: not compared, a question is still open"
    );
    assert_eq!(run(&foreign, &asked, &answer), "same");
}

#[test]
fn a_statement_shows_exactly_its_own_transactions() {
    let (app, ds, _dir) = app_and_store();
    let bank = save_account(&app, &ds, json!({ "name": "Bank" }));
    let own = |id: &Value| {
        let rows = app
            .query(&ds, "list_transactions", json!({ "statement": id }))
            .unwrap()["rows"]
            .clone();
        let mut names: Vec<String> = rows
            .as_array()
            .unwrap()
            .iter()
            .map(|r| format!("{} {}", r["type"], r["merchant"]))
            .collect();
        names.sort();
        names
    };
    app.action(
        &ds,
        "add_transaction",
        json!({ "amount": 3, "merchant": "Typed", "account": "Bank" }),
    )
    .unwrap();
    let november = import(&ds, bank, NOVEMBER, json!({}))["statement_id"].clone();
    let held = import(&ds, bank, BROKEN, json!({}))["statement_id"].clone();
    assert_eq!(own(&november).len(), 2);
    assert_eq!(own(&held).len(), 0);
    assert_eq!(own(&json!(999)).len(), 0);

    // A row that became part of a transfer is still shown.
    let card = save_account(&app, &ds, json!({ "name": "Card", "type": "credit" }));
    import(
        &ds,
        card,
        "Date,Description,Amount\n2026-11-13,Card payment,-10.00\n",
        json!({ "unsigned_is": "out" }),
    );
    let open = app.query(&ds, "reviews", json!({})).unwrap()["matches"].clone();
    let transfer = open
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["kind"] == json!("transfer"))
        .unwrap()["id"]
        .clone();
    app.action(&ds, "confirm_matches", json!({ "ids": [transfer] }))
        .unwrap();
    assert_eq!(own(&november).len(), 2);
    assert!(own(&november).iter().any(|n| n.contains("transfer")));
}
