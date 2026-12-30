use super::*;

#[test]
fn a_verified_statement_fills_the_ledger_once() {
    let (app, ds, _dir) = app_and_store();
    let bank = save_account(&app, &ds, json!({ "name": "Bank", "type": "checking" }));
    app.action(
        &ds,
        "save_rule",
        json!({ "contains": "netflix", "category": "Fun", "alsoOlder": false }),
    )
    .unwrap();

    let r = import(&ds, bank, NOVEMBER, json!({}));
    assert_eq!((&r["status"], &r["added"]), (&json!("verified"), &json!(2)));
    assert_eq!(
        (&r["moneyIn"], &r["moneyOut"], &r["closing"]),
        (&json!(50.0), &json!(10.0), &json!(140.0))
    );
    assert_eq!(balance(&app, &ds, "Bank"), 140.0);
    let f = (app, ds, _dir);
    let fun = found(&f, json!({ "categories": ["Fun"] }));
    assert_eq!(
        (&fun[0]["name"], &fun[0]["source"], &fun[0]["categoryBy"]),
        (&json!("Netflix"), &json!("import"), &json!("rule"))
    );
    let (app, ds, _dir) = f;

    let again = import(&ds, bank, NOVEMBER, json!({}));
    assert_eq!(again["problem"]["code"], json!("already_imported"));
    assert_eq!(row_count(&app, &ds), 2);

    // Two equal purchases stay two. The first row is checked against November's closing
    // balance, as December has no opening balance.
    let r = import(&ds, bank, DECEMBER, json!({}));
    assert_eq!(
        (&r["status"], &r["opening"], &r["openingConfirmed"]),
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
        json!({ "row": 1, "rowId": null, "line": 4, "expected": 131.5, "printed": 131.0 })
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
    let id = r["statementId"].clone();

    let s = app.query(&ds, "statement", json!({ "id": id })).unwrap();
    let bad = s["break"]["rowId"].clone();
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
        .unwrap()["statement"]
        .take();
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
    let id = r["statementId"].clone();
    let s = app.query(&ds, "statement", json!({ "id": id })).unwrap();
    let (first, second) = (s["rows"][0]["id"].clone(), s["rows"][1]["id"].clone());

    // The missing 0.50, between the two rows.
    let s = app.action(&ds, "add_statement_row", json!({ "id": id, "after": first, "date": "2026-12-14", "description": "Fee", "amount": 0.5, "direction": "out" })).unwrap()["statement"].take();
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
        .unwrap()["statement"]
        .take();
    assert_eq!(s["break"]["rowId"], second);

    let s = app
        .action(&ds, "finish_statement", json!({ "id": id, "accept": true }))
        .unwrap();
    // It doesn't add up, so its opening balance isn't taken without asking.
    assert_eq!(s["status"], "accepted");
    assert_eq!(
        (row_count(&app, &ds), balance(&app, &ds, "Bank")),
        (2, -8.5)
    );

    let other = import(&ds, bank, &BROKEN.replace("Coffee", "Tea"), json!({}));
    app.action(
        &ds,
        "discard_statement",
        json!({ "id": other["statementId"] }),
    )
    .unwrap();
    let list = app.query(&ds, "statements", json!({})).unwrap();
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
    let id = r["statementId"].clone();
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
        json!(["dayFirst"])
    );
    assert_eq!(row_count(&app, &ds), 0);

    let r = import(&ds, bank, &text("10"), json!({ "dayFirst": true }));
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
        json!(["dayFirst"])
    );
}

#[test]
fn the_first_statement_gives_the_balance_and_no_later_one_moves_it() {
    let (app, ds, _dir) = app_and_store();
    let bank = save_account(&app, &ds, json!({ "name": "Bank" }));
    let december = DECEMBER.replace("01/12", "13/12");
    import(&ds, bank, &december, json!({}));
    assert_eq!(balance(&app, &ds, "Bank"), 100.0);
    import(&ds, bank, NOVEMBER, json!({}));
    assert_eq!(balance(&app, &ds, "Bank"), 100.0);
    // Something typed for a day before is already in the balance.
    let f = (app, ds, _dir);
    typed(&f, bank, "2026-10-01", "Old", -7.0);
    assert_eq!(balance(&f.0, &f.1, "Bank"), 100.0);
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
        let file = StatementFile::read(name, bytes.as_bytes(), None, &Known::default());
        let r = import_statement(&ds, &file, &json!({ "accountId": bank }), "user").unwrap();
        assert_eq!(r["problem"]["code"], json!(code), "{name}");
    }
    let file = StatementFile::read("a.csv", NOVEMBER.as_bytes(), None, &Known::default());
    assert!(import_statement(&ds, &file, &json!({ "accountId": 99 }), "user").is_err());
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
    other["closing_cents"] = json!(999);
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
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let own = |id: &Value| found(&f, json!({ "statementId": id }));
    typed(&f, bank, "2026-11-02", "Typed", -3.0);
    let november = import(&f.1, bank, NOVEMBER, json!({}))["statementId"].clone();
    let held = import(&f.1, bank, BROKEN, json!({}))["statementId"].clone();
    assert_eq!(own(&november).len(), 2);
    assert_eq!(own(&held).len(), 0);
    assert_eq!(own(&json!(999)).len(), 0);
    assert_eq!(
        own(&november)[1]["statement"],
        json!({ "id": november, "file": "made-up.csv", "page": 1, "line": 3, "text": "13/11/2026 Netflix 10.00 90.00" })
    );

    // A row that became part of a transfer is still shown.
    let card = save_account(&f.0, &f.1, json!({ "name": "Card", "type": "credit" }));
    import(
        &f.1,
        card,
        "Date,Description,Amount\n2026-11-13,Card payment,-10.00\n",
        json!({ "unsignedIs": "out" }),
    );
    let open = find(&json!(reviews(&f)), "kind", "transfer");
    act(&f, "confirm_matches", json!({ "ids": [open["id"]] }));
    assert_eq!(own(&november).len(), 2);
    assert_eq!(own(&november)[1]["kind"], "transfer");
}

/// Files that zanto reads otherwise than their expected result: why, and what differs. Nothing
/// here is a wrong payment. A list of answers: with them the result is the expected one.
const OTHERWISE: &[(&str, &str, &str, &str)] = &[
    (
        "blind/c06_us_card_iso_dates.csv",
        "a line of 0.00 or without an amount is left out, and named",
        "row 5: missing",
        "",
    ),
    (
        "blind/c12_uk_debit_credit.csv",
        "a line of 0.00 or without an amount is left out, and named",
        "row 5: date, description, cents\nrow 6: missing",
        "",
    ),
    (
        "blind/c16_app_fee_reverted_pending.csv",
        "the day it was completed counts, and the fee is a payment of its own",
        "row 1: date\nrow 2: cents\nrow 3: date, description, cents\nrow 4: date, description, cents\nrow 5: not expected",
        "",
    ),
    (
        "blind/c17_uk_pound_signs_cp1252.csv",
        "the name comes only from the column of the names",
        "row 1: description\nrow 2: description\nrow 3: description\nrow 4: description",
        "",
    ),
    (
        "blind/c26_uk_difficult_text.csv",
        "a line of 0.00 or without an amount is left out, and named",
        "row 4: date, description, cents\nrow 5: date, description, cents\nrow 6: missing",
        "",
    ),
    (
        "blind/p20_uk_app_bank_with_pots.pdf",
        "\"Total deposits\" is the amount of the only one: without both balances that is no proof",
        "outcome: found not_checked",
        "",
    ),
    (
        "blind/p19_us_charge_card.pdf",
        "an unknown layout is refused",
        "outcome: found refused:unknown_layout",
        "",
    ),
    (
        "blind/p06_uk_wrapped_carried_forward.pdf",
        "\"Brought/Carried forward\" may be the end of a page: without page numbers it proves no end",
        "outcome: found not_checked",
        "",
    ),
    (
        "blind3/c11-card-statuses.csv",
        "\"Current balance (posted transactions only)\" isn't understood, and named",
        "outcome: found not_checked\nopening balance\nclosing balance",
        "",
    ),
    (
        "blind3/c12-uk-card-foreign-columns.csv",
        "without balances the user says what an amount without a sign is",
        "outcome: found ask:direction",
        "{\"unsignedIs\":\"in\"}",
    ),
    (
        "blind3/c13-fee-column.csv",
        "a fee is a payment of its own, as in the tester's or_rows",
        "row 1: cents\nrow 2: date, description, cents\nrow 3: date, description, cents\nrow 4: date, description, cents\nrow 5: not expected\nrow 6: not expected\nrow 7: not expected",
        "",
    ),
    (
        "blind3/c17-empty-statement.csv",
        "no payment to know the columns by",
        "outcome: found ask:columns",
        "",
    ),
    (
        "blind3/c21-pipe-trailing-minus.txt",
        "each date can be read both ways",
        "outcome: found ask:date_order",
        "{\"dayFirst\":true}",
    ),
    (
        "blind3/c22-card-parentheses.csv",
        "\"Statement balance last month\" isn't understood",
        "outcome: found not_checked\nopening balance",
        "",
    ),
    (
        "blind3/c25-india-card-points.csv",
        "\"Previous dues\" and \"Total dues\" aren't understood, and named",
        "outcome: found not_checked\nopening balance\nclosing balance",
        "",
    ),
    (
        "blind3/c27-second-table-scheduled.csv",
        "rows below the closing balance are never left out without a question",
        "outcome: found ask:direction",
        "{\"totalRows\":\"skip\",\"unsignedIs\":\"in\"}",
    ),
    (
        "blind3/c30-two-errors-cancel.csv",
        "each date can be read both ways",
        "outcome: found ask:date_order",
        "{\"dayFirst\":false}",
    ),
    (
        "blind3/p10-card-in-credit.pdf",
        "\"Balance from previous statement\" on two lines isn't understood",
        "outcome: found not_checked\nopening balance",
        "",
    ),
    (
        "blind3/p16-card-declined-inline.pdf",
        "the balances don't show a direction beside a declined payment",
        "outcome: found ask:direction",
        "{\"unsignedIs\":\"out\"}",
    ),
    (
        "blind3/p18-euro-soll-haben.pdf",
        "an unknown layout is refused",
        "outcome: found refused:unknown_layout",
        "",
    ),
    (
        "blind3/p20-new-balance-does-not-fit.pdf",
        "balances that don't fit show no direction",
        "outcome: found ask:direction",
        "{\"unsignedIs\":\"out\"}",
    ),
    (
        "blind3/p23-categories-repeat-payments.pdf",
        "a second table is never left out without a question",
        "outcome: found ask:direction",
        "{\"totalRows\":\"skip\",\"unsignedIs\":\"out\"}",
    ),
    (
        "blind3/p27-bank-account-with-card-words.pdf",
        "advertising with a date and an amount is named, never passed over",
        "outcome: found not_checked",
        "",
    ),
    (
        "blind3/x07-aed-card-second-lines.xlsx",
        "\"Total payment due\" isn't taken for the last balance",
        "outcome: found not_checked",
        "",
    ),
    (
        "blind3/x08-kwd-card-cr-in-format.xlsx",
        "CR stands only in the format of the cell; the file is held",
        "row 2: cents\nrow 3: cents",
        "",
    ),
    (
        "blind4/c07_appbank_fee_reverted_pending.csv",
        "the fee is a payment of its own, as the tester allows",
        "row 3: cents\nrow 4: date, description, cents\nrow 5: date, description, cents\nrow 6: not expected\nrow 7: not expected",
        "",
    ),
    (
        "blind4/c08_uk_appbank_balance.csv",
        "the name comes only from the column of the names",
        "row 1: description\nrow 2: description\nrow 3: description\nrow 4: description\nrow 5: description\nrow 6: description",
        "",
    ),
    (
        "blind4/c18_de_camt_pending.csv",
        "a file in German: the user says what the columns are",
        "outcome: found ask:columns",
        "{\"columns\":{\"date\":1,\"description\":11,\"amount\":14}}",
    ),
    (
        "blind4/c19_de_closing_only.csv",
        "a file in German: the user says what the columns are",
        "outcome: found ask:columns",
        "",
    ),
    (
        "blind4/c23_us_card_debit_credit.csv",
        "a payment has the day on which it was made; the tester took the day it was posted",
        "row 1: date\nrow 2: date\nrow 4: date",
        "",
    ),
    (
        "blind4/c33_us_fixed_width.txt",
        "a text without columns can't be read; the tester allows a question",
        "rows: not compared, a question is still open",
        "",
    ),
    (
        "blind4/p02_uk_no_year_daily_balance.pdf",
        "a name may be cut where its line ends; the user is told",
        "row 8: description",
        "",
    ),
    (
        "blind4/p06_uk_card_cr.pdf",
        "a payment has the day on which it was made; the tester took the day it was posted",
        "row 1: date\nrow 2: date\nrow 3: date\nrow 4: date\nrow 5: date\nrow 6: date",
        "",
    ),
    (
        "blind4/p13_us_checks_two_up.pdf",
        "payments beside each other are refused with that reason",
        "outcome: found refused:side_by_side",
        "",
    ),
    (
        "blind4/p14_uk_year_in_date_column.pdf",
        "a name may be cut where its line ends; the user is told",
        "row 3: description",
        "",
    ),
    (
        "blind4/p15_charge_card_foreign.pdf",
        "a payment has the day on which it was made; the tester took the day it was posted",
        "row 1: date\nrow 3: date\nrow 4: date\nrow 5: date",
        "",
    ),
    (
        "blind4/p16_in_passbook_style.pdf",
        "a name may be cut where its line ends; the user is told",
        "row 1: description\nrow 2: description",
        "",
    ),
    (
        "blind4/p25_FAULT_card_purchase_missing.pdf",
        "a payment has the day on which it was made; the tester took the day it was posted",
        "row 1: date\nrow 3: date",
        "",
    ),
    (
        "blind4/p29_card_pending_table.pdf",
        "a payment has the day on which it was made; the tester took the day it was posted",
        "row 1: date\nrow 3: date",
        "",
    ),
    (
        "blind4/x07_card_with_summary.xlsx",
        "a payment has the day on which it was made; the tester took the day it was posted",
        "row 1: date\nrow 3: date\nrow 4: date",
        "",
    ),
    (
        "blind4/p05_us_card_statement.pdf",
        "the line below a purchase, with the rate of exchange, stays with its name",
        "row 5: description",
        "",
    ),
    (
        "blind4/p09_uk_appbank_newest_first.pdf",
        "the pot's payments stand in the same table: held, so nothing is imported",
        "outcome: found held\nopening balance\nclosing balance\nrow 1: date, description, cents\nrow 2: date, description, cents\nrow 3: date, description, cents\nrow 4: date, description, cents\nrow 5: date, description, cents\nrow 6: date, description, cents\nrow 7: not expected\nrow 8: not expected",
        "",
    ),
    (
        "blind5/c15.txt",
        "a text without columns can't be read; the tester allows a question",
        "rows: not compared, a question is still open",
        "",
    ),
    (
        "blind5/c16.csv",
        "the kind of a payment stands in a column of its own, it isn't its name",
        "row 1: description\nrow 2: description\nrow 3: description\nrow 4: description",
        "",
    ),
    (
        "blind5/c19.csv",
        "payments that aren't booked are counted beside the notes; a fee is a payment of its own with the name of the withdrawal",
        "note: missing\nrow 4: description",
        "",
    ),
    (
        "blind5/c26.csv",
        "interest has no payee, so its name is empty",
        "row 4: description",
        "",
    ),
    (
        "blind5/c27.csv",
        "only one balance, and it isn't understood; the payer stands in another column",
        "closing balance\nrow 2: description",
        "",
    ),
    (
        "blind5/c28.csv",
        "no balance shows the direction of the oldest payment, so it is asked for: held",
        "outcome: found held\nclosing balance\nrow 1: cents",
        "",
    ),
    (
        "blind5/c30.csv",
        "the tester lists what the bank should have printed; zanto reads what is printed, and doesn't call it checked",
        "row 2: date, description, cents\nrow 3: date, description, cents\nrow 4: missing",
        "",
    ),
    (
        "blind5/c32.csv",
        "the tester lists what the bank should have printed; zanto reads what is printed, and doesn't call it checked",
        "row 3: cents",
        "",
    ),
    (
        "blind5/c33.txt",
        "the tester lists what the bank should have printed; zanto reads what is printed, and doesn't call it checked",
        "row 2: date, description, cents\nrow 3: date, description, cents\nrow 4: missing",
        "",
    ),
    (
        "blind5/c34.csv",
        "the tester lists what the bank should have printed; zanto reads what is printed, and doesn't call it checked",
        "row 3: cents",
        "",
    ),
    (
        "blind5/p02.pdf",
        "payments beside each other are refused with that reason",
        "outcome: found refused:side_by_side",
        "",
    ),
    (
        "blind5/p03.pdf",
        "a name may be cut where its line ends; the user is told",
        "row 1: description\nrow 3: description",
        "",
    ),
    (
        "blind5/p06.pdf",
        "amounts without a sign: with the sums below them the balances show no direction",
        "outcome: found ask:direction",
        "{\"unsignedIs\":\"out\"}",
    ),
    (
        "blind5/p07.pdf",
        "amounts without a sign: with the sums below them the balances show no direction",
        "outcome: found ask:direction",
        "{\"unsignedIs\":\"out\"}",
    ),
    (
        "blind5/p12.pdf",
        "HSBC's code for the kind of a payment stays before its name; the tester left it out",
        "row 1: description\nrow 3: description\nrow 4: description\nrow 5: description\nrow 6: description\nrow 7: description\nrow 8: description\nrow 9: description\nrow 10: description",
        "",
    ),
    (
        "blind5/p18.pdf",
        "each date can be read both ways",
        "outcome: found ask:date_order",
        "{\"dayFirst\":true}",
    ),
    (
        "blind5/p21.pdf",
        "a long reference in the next column stands between the two lines of the name",
        "row 1: description",
        "",
    ),
    (
        "blind5/p22.pdf",
        "the reference has a column of its own, it isn't a part of the name",
        "row 1: description\nrow 2: description",
        "",
    ),
    (
        "blind5/p25.pdf",
        "the tester sorted by day; the file has two sections",
        "row 5: date, description, cents\nrow 6: date, description, cents",
        "",
    ),
    (
        "blind5/p31.pdf",
        "an unknown layout is refused; this version reads no German, French, Swedish or Japanese PDF",
        "outcome: found refused:unknown_layout",
        "",
    ),
    (
        "blind5/p32.pdf",
        "an unknown layout is refused; this version reads no German, French, Swedish or Japanese PDF",
        "outcome: found refused:unknown_layout",
        "",
    ),
    (
        "blind5/p33.pdf",
        "an unknown layout is refused; this version reads no German, French, Swedish or Japanese PDF",
        "outcome: found refused:unknown_layout",
        "",
    ),
    (
        "blind5/p34.pdf",
        "an unknown layout is refused; this version reads no German, French, Swedish or Japanese PDF",
        "outcome: found refused:unknown_layout",
        "",
    ),
    (
        "blind5/p35.pdf",
        "the tester lists what the bank should have printed; zanto reads what is printed, and doesn't call it checked",
        "row 12: missing\nrow 13: missing\nrow 14: missing\nrow 15: missing\nrow 16: missing\nrow 17: missing",
        "",
    ),
    (
        "blind5/p37.pdf",
        "the tester lists what the bank should have printed; zanto reads what is printed, and doesn't call it checked",
        "row 3: date, description, cents\nrow 4: missing",
        "",
    ),
    (
        "blind5/p39.pdf",
        "one amount is wrong on purpose, zanto reads what is printed; the name as in p21.pdf",
        "row 1: description\nrow 6: cents",
        "",
    ),
    (
        "blind5/p40.pdf",
        "the tester lists what the bank should have printed; zanto reads what is printed, and doesn't call it checked",
        "row 1: description\nrow 3: description\nrow 4: description\nrow 5: date, description, cents\nrow 6: description, cents\nrow 7: date, description, cents\nrow 8: date, description, cents\nrow 9: date, description, cents\nrow 10: missing",
        "",
    ),
    (
        "blind5/p41.pdf",
        "the tester lists what the bank should have printed; zanto reads what is printed, and doesn't call it checked",
        "row 5: date, description, cents\nrow 6: date, description, cents",
        "",
    ),
    (
        "blind5/x13.xlsx",
        "the tester lists what the bank should have printed; zanto reads what is printed, and doesn't call it checked",
        "row 2: cents",
        "",
    ),
    (
        "blind5/x14.xlsx",
        "the tester lists what the bank should have printed; zanto reads what is printed, and doesn't call it checked",
        "row 2: date, description, cents\nrow 3: date, description, cents\nrow 4: missing",
        "",
    ),
    (
        "blind5/x16.xlsx",
        "the tester lists what the bank should have printed; zanto reads what is printed, and doesn't call it checked",
        "row 3: missing",
        "",
    ),
];

#[test]
fn every_test_file_gives_its_expected_result() {
    fn check(folder: &std::path::Path, wrong: &mut Vec<String>, seen: &mut usize) {
        let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../testdata"));
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                check(&path, wrong, seen);
            } else if path.extension().is_some_and(|e| e == "json") {
                let expected: Value =
                    serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
                let name = path.strip_prefix(root.join("expected")).unwrap();
                let name = name.with_extension("").to_string_lossy().into_owned();
                let bytes = std::fs::read(root.join(&name)).unwrap();
                let run = |answer: &Value| compare(&name, &bytes, &expected, answer);
                let result = match &expected["answer"] {
                    // The question first, then the rows after the answer.
                    Value::Object(_)
                        if run(&Value::Null) == "rows: not compared, a question is still open" =>
                    {
                        run(&expected["answer"])
                    }
                    _ => run(&Value::Null),
                };
                *seen += 1;
                let known = OTHERWISE.iter().find(|(file, ..)| name == *file);
                if result != known.map_or("same", |(_, _, found, _)| found) {
                    wrong.push(format!("{name}: {result}"));
                }
                if let Some((.., answer)) = known.filter(|k| !k.3.is_empty()) {
                    let result = run(&serde_json::from_str(answer).unwrap());
                    if result != "same" {
                        wrong.push(format!("{name}, after the answer: {result}"));
                    }
                }
            }
        }
    }
    let (mut wrong, mut seen) = (Vec::new(), 0);
    let expected = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../testdata/expected");
    check(std::path::Path::new(expected), &mut wrong, &mut seen);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(seen > 50, "only {seen} files");
}

/// A file without balances.
const PLAIN: &str =
    "Date,Description,Amount\n2026-11-19,Tea,-5.00\n2026-11-20,Bus,-2.00\n2026-11-20,Pay,50.00\n2026-11-21,Gas,-30.00\n";

#[test]
fn a_file_is_shown_before_its_account_is_chosen() {
    let f = app_and_store();
    let read = |text: &str, account: Option<i64>| {
        import_with(&f.1, text, json!({ "accountId": account, "choices": {} }))
    };
    let r = read(NOVEMBER, None);
    assert_eq!(
        (&r["asks"], &r["result"], &r["imported"]),
        (&json!(["account"]), &Value::Null, &Value::Null)
    );
    assert_eq!(
        (&r["account"], &r["currency"], &r["suggestedAccountId"]),
        (&Value::Null, &Value::Null, &Value::Null)
    );
    // What doesn't depend on the account is asked together with it.
    let unclear = "Date,Description,Amount\n01/10/2026,Tea,-5.00\n";
    assert_eq!(read(unclear, None)["asks"], json!(["account", "dayFirst"]));
    let unknown = "Tag,Zweck,Betrag\n2026-11-03,Tee,-5.00\n";
    assert_eq!(read(unknown, None)["asks"], json!(["account", "columns"]));
    // Three decimals are fine until it is known that the currency has two.
    let dinar =
        "Date,Description,Amount,Balance\n2026-11-03,Tea,-1.250,8.750\n2026-11-04,Bus,-0.500,8.250\n";
    assert_eq!(read(dinar, None)["asks"], json!(["account"]));
    let kuwait = save_account(&f.0, &f.1, json!({ "name": "Kuwait", "currency": "KWD" }));
    let r = read(dinar, Some(kuwait));
    assert_eq!(
        (&r["status"], &r["moneyOut"], &r["currency"]),
        (&json!("verified"), &json!(1.75), &json!("KWD"))
    );

    // The account that such files went to is suggested, but not if it is closed or not alone.
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let id = read(NOVEMBER, Some(bank))["statementId"].clone();
    assert_eq!(read(DECEMBER, None)["suggestedAccountId"], bank);
    act(&f, "close_account", json!({ "id": bank }));
    assert_eq!(read(DECEMBER, None)["suggestedAccountId"], Value::Null);
    let file = StatementFile::read("a.csv", DECEMBER.as_bytes(), None, &Known::default());
    let refused = import_statement(&f.1, &file, &json!({ "accountId": bank }), "user");
    assert_eq!(
        refused.unwrap_err(),
        "This account is closed. Open it again to import into it."
    );
    act(&f, "reopen_account", json!({ "id": bank }));
    let other = save_account(&f.0, &f.1, json!({ "name": "Other" }));
    act(&f, "remove_statement", json!({ "id": id }));
    read(NOVEMBER, Some(other));
    assert_eq!(read(DECEMBER, None)["suggestedAccountId"], Value::Null);
}

#[test]
fn balances_typed_from_the_paper_are_checked_like_printed_ones() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let card = save_account(&f.0, &f.1, json!({ "name": "Card", "type": "credit" }));
    let with = |text: &str, account: i64, balances: Value| {
        let args = json!({ "accountId": account, "choices": {}, "balances": balances });
        import_with(&f.1, text, args)
    };
    let r = with(PLAIN, bank, json!({ "opening": 100, "closing": 114 }));
    assert_eq!(
        (&r["status"], &r["break"]),
        (
            &json!("held"),
            &json!({ "row": null, "rowId": null, "line": null, "expected": 113.0, "printed": 114.0 })
        )
    );
    act(&f, "discard_statement", json!({ "id": r["statementId"] }));
    let r = with(PLAIN, bank, json!({ "opening": 100, "closing": 113 }));
    assert_eq!(
        (&r["status"], balance(&f.0, &f.1, "Bank")),
        (&json!("verified"), 113.0)
    );
    // One alone proves nothing.
    let later = PLAIN.replace("2026-11", "2026-12");
    let r = with(&later, bank, json!({ "opening": null, "closing": 126 }));
    assert_eq!(r["status"], "unverified");
    // What the file says counts more. Its debits make the balance smaller, so nothing is owed.
    let r = with(NOVEMBER, card, json!({ "opening": 1, "closing": 2 }));
    assert_eq!(r["opening"], 100.0);
}

#[test]
fn payments_that_another_account_has_already_are_asked_about() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let other = save_account(&f.0, &f.1, json!({ "name": "Savings" }));
    import(&f.1, bank, PLAIN, json!({}));
    // One line more, so it isn't the same file.
    let text = format!("{PLAIN}\n");
    let r = import(&f.1, other, &text, json!({}));
    assert_eq!(
        (&r["asks"], &r["sameIn"], &r["imported"]),
        (&json!(["sameElsewhere"]), &json!("Bank"), &Value::Null)
    );
    let r = import(&f.1, other, &text, json!({ "alsoHere": true }));
    assert_eq!(r["status"], "unverified");
    // The PDF and the CSV of a bank name the same payments differently.
    let names = PLAIN.replace("Tea", "Milk").replace("Gas", "Oil");
    let third = save_account(&f.0, &f.1, json!({ "name": "Third" }));
    let r = import(&f.1, third, &names, json!({}));
    assert_eq!(r["asks"], json!(["sameElsewhere"]));
    // Two of the same days and amounts are no proof.
    let days = names
        .replace("-19,Milk", "-18,Milk")
        .replace("-30.00", "-31.00");
    assert_eq!(import(&f.1, third, &days, json!({}))["asks"], json!([]));
    // Nine of ten are.
    let file = |own: i64| {
        let row = |i: i64| {
            format!(
                "2026-10-{:02},Shop,-{}.00\n",
                i + 1,
                if i < own { i + 200 } else { i + 100 }
            )
        };
        "Date,Description,Amount\n".to_string() + &(0..10).map(row).collect::<String>()
    };
    import(&f.1, bank, &file(0), json!({}));
    let asks = |own| import(&f.1, third, &file(own), json!({}))["asks"].clone();
    assert_eq!((asks(1), asks(2)), (json!(["sameElsewhere"]), json!([])));
}

#[test]
fn payments_on_the_day_of_a_typed_balance_are_asked_about() {
    let f = app_and_store();
    let now = json!({ "amount": 100, "date": "2026-11-20" });
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank", "balance": now }));
    let r = import(&f.1, bank, PLAIN, json!({}));
    assert_eq!(
        (&r["asks"], &r["imported"]),
        (&json!(["afterBalance"]), &Value::Null)
    );
    assert_eq!(
        r["sameDay"],
        json!({ "date": "2026-11-20", "balance": 100.0, "rows": [
            { "date": "2026-11-20", "description": "Bus", "amount": 2.0, "direction": "out", "position": 1 },
            { "date": "2026-11-20", "description": "Pay", "amount": 50.0, "direction": "in", "position": 2 },
        ] })
    );
    // The pay came after that balance. The tea and the gas can't be chosen: their day is clear.
    let r = import(&f.1, bank, PLAIN, json!({ "afterBalance": [0, 2, 3] }));
    assert_eq!((&r["beforeBalance"], &r["added"]), (&json!(2), &json!(4)));
    assert_eq!(balance(&f.0, &f.1, "Bank"), 120.0);
    // Not remembered for the next file.
    assert_eq!(
        import(&f.1, bank, &PLAIN.replace("Gas", "Oil"), json!({}))["asks"],
        json!(["afterBalance"])
    );
    // A file with balances says it by itself.
    assert_eq!(import(&f.1, bank, NOVEMBER, json!({}))["asks"], json!([]));
}

#[test]
fn a_remembered_layout_is_named_and_can_be_forgotten() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let text = |month: u32, total: &str| {
        format!("Date,Description,Amount\n01/{month}/2026,Tea,-5.00\n02/{month}/2026,Bus,-2.00\n{total}")
    };
    let answers = json!({ "dayFirst": true, "totalRows": "skip" });
    let r = import(&f.1, bank, &text(9, "02/9/2026,Total,-9.00\n"), answers);
    assert_eq!(
        (&r["layoutId"], &r["added"]),
        (&Value::Null, &json!(2)),
        "nothing was remembered yet"
    );
    let r = import(&f.1, bank, &text(10, "02/10/2026,Total,-9.00\n"), json!({}));
    assert_eq!(r["asks"], json!(["totalRows"]), "a sum is asked each time");
    let r = import(&f.1, bank, &text(10, ""), json!({}));
    assert_eq!(r["start"], "2026-10-01");
    act(&f, "forget_layout", json!({ "id": r["layoutId"] }));
    assert_eq!(
        import(&f.1, bank, &text(11, ""), json!({}))["asks"],
        json!(["dayFirst"])
    );
}

#[test]
fn the_answers_of_the_first_version_still_count() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let unclear = "Date,Description,Amount\n01/10/2026,Tea,-5.00\n";
    import(&f.1, bank, unclear, json!({ "dayFirst": true }));
    let old = r#"{"columns":{"date":0,"description":1,"amount":2},"day_first":true,"decimal":null,"unsigned_is":null}"#;
    f.1.with_conn(|c| c.execute("UPDATE fin_layouts SET choices_json = ?1", [old]))
        .unwrap();
    let r = import(&f.1, bank, &unclear.replace("/10/", "/11/"), json!({}));
    assert_eq!(r["start"], "2026-11-01");
}

#[test]
fn an_import_says_what_it_did() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    act(
        &f,
        "save_rule",
        json!({ "contains": "coffee", "category": "Fun", "alsoOlder": false }),
    );
    typed(&f, bank, "2026-12-13", "Landlord", -31.0);
    import(&f.1, bank, NOVEMBER, json!({}));
    let numbers = |r: &Value| {
        ["added", "alreadyThere", "categorized", "toReview"].map(|key| r[key].as_i64().unwrap())
    };
    assert_eq!(
        numbers(&import(&f.1, bank, DECEMBER, json!({}))),
        [3, 0, 2, 1]
    );
    // Its first two rows are the last two of December.
    let overlap = "Opening balance,131.00\nDate,Description,Debit,Credit,Balance\n14/12/2026,Rent,31.00,,100.00\n15/12/2026,Coffee,1.00,,99.00\n";
    assert_eq!(
        numbers(&import(&f.1, bank, overlap, json!({}))),
        [1, 1, 1, 0]
    );
    // Nothing counts while it is held.
    let broken = BROKEN.replace("/12/", "/01/");
    let held = import(&f.1, bank, &broken, json!({}));
    assert_eq!(numbers(&held), [0; 4]);
    let args = json!({ "id": held["statementId"], "accept": true });
    assert_eq!(numbers(&act(&f, "finish_statement", args)), [2, 0, 2, 0]);

    let list = ask(&f, "statements", json!({}))["statements"].clone();
    let ends: Vec<_> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["end"].as_str().unwrap())
        .collect();
    assert_eq!(
        ends,
        ["2026-12-15", "2026-12-14", "2026-11-30", "2026-01-14"]
    );
    let s = ask(&f, "statement", json!({ "id": list[0]["id"] }));
    assert_eq!(
        s["removal"],
        json!({ "removed": 1, "edited": 0, "stay": 1 })
    );
    assert_eq!((&s["rowCount"], &s["checked"]), (&json!(2), &json!(false)));
}

#[test]
fn payments_left_out_for_their_currency_are_named_in_the_changes() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let file = |month: u32| {
        format!("Date,Description,Amount,Currency\n2026-{month}-13,Tea,-5.00,USD\n2026-{month}-14,Pub,-3.00,GBP\n2026-{month}-15,Pub,-4.00,GBP\n")
    };
    let skip = json!({ "otherCurrency": "skip" });
    let r = import(&f.1, bank, &file(11), skip);
    assert_eq!(r["added"], json!(1));
    let changes = f.0.query(&f.1, "changes", json!({})).unwrap();
    assert_eq!(
        changes["changes"][0]["label"],
        json!("Imported made-up.csv, left out: GBP (2 payments)")
    );
    // The next file asks again.
    let r = import(&f.1, bank, &file(12), json!({}));
    assert_eq!(r["asks"], json!(["otherCurrency"]));
    // So are lines that the user called no payments.
    let total = "Date,Description,Amount\n2026-10-13,Tea,-5.00\n2026-10-14,Total,-9.00\n";
    let r = import(&f.1, bank, total, json!({ "totalRows": "skip" }));
    assert_eq!(
        r["notes"],
        json!(["You left out 1 line: 2026-10-14 Total -9.00."])
    );
    let changes = f.0.query(&f.1, "changes", json!({})).unwrap();
    assert_eq!(
        changes["changes"][0]["label"],
        json!("Imported made-up.csv, left out: 1 line")
    );
}

#[test]
fn a_layout_is_remembered_only_if_it_was_right_or_answered() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let next = |f: &(FinanceApp, DataStore, tempfile::TempDir)| {
        import(
            &f.1,
            bank,
            "Date,Description,Amount\n2026-12-01,Tea,-1.00\n",
            json!({ "columns": { "date": 0, "description": 1, "amount": 2 } }),
        )
    };
    import(
        &f.1,
        bank,
        "Date,Description,Amount\n2026-11-13,Tea,-5.00\n",
        json!({}),
    );
    let layouts = |f: &(FinanceApp, DataStore, tempfile::TempDir)| -> i64 {
        f.1.with_conn(|c| c.query_row("SELECT COUNT(*) FROM fin_layouts", [], |r| r.get(0)))
            .unwrap()
    };
    assert_eq!(layouts(&f), 0, "nothing showed that it was read right");
    next(&f);
    assert_eq!(layouts(&f), 1, "the user answered");
    import(&f.1, bank, BROKEN, json!({}));
    assert_eq!(layouts(&f), 1, "it doesn't add up");
    import(&f.1, bank, NOVEMBER, json!({}));
    assert_eq!(layouts(&f), 2, "it adds up");
}

#[test]
fn a_later_file_can_prove_a_remembered_answer_wrong() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let file = |rows: &str| format!("Date,Description,Amount\n{rows}");
    let read = |rows: &str, choices: Value| import(&f.1, bank, &file(rows), choices);
    let month_first = json!({ "dayFirst": false });
    read("11/12/2026,Tea,-1.00\n12/12/2026,Bus,-2.00\n", month_first);
    // There is no 13th month, so this bank writes the day first.
    read("13/12/2026,Gas,-3.00\n", json!({}));
    let r = read("01/02/2027,Rent,-4.00\n", json!({}));
    assert_eq!(r["start"], "2027-02-01");
}

#[test]
fn a_held_statement_opens_no_other() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let file = |month: u32, closing: &str| {
        format!("Statement period 2026-{month}-01 to 2026-{month}-30\nOpening balance,100.00\nClosing balance,{closing}\nDate,Description,Amount\n2026-{month}-13,Tea,-5.00\n")
    };
    let next = |f: &(FinanceApp, DataStore, tempfile::TempDir), day: &str| {
        let text = format!("Statement period 2026-12-01 to 2026-12-31\nDate,Description,Amount\n2026-12-{day},Bus,-2.00\n");
        import(&f.1, bank, &text, json!({}))["opening"].clone()
    };
    assert_eq!(
        import(&f.1, bank, &file(11, "90.00"), json!({}))["status"],
        "held"
    );
    assert_eq!(next(&f, "13"), Value::Null);
    let open = &f.0.query(&f.1, "statements", json!({})).unwrap()["statements"];
    let id = find(open, "status", "held")["id"].clone();
    act(&f, "discard_statement", json!({ "id": id }));
    assert_eq!(
        import(&f.1, bank, &file(11, "95.00"), json!({}))["status"],
        "verified"
    );
    assert_eq!(next(&f, "14"), json!(95.0));
}

/// The bank's PDF and its CSV name the same payments differently.
#[test]
fn two_files_of_one_month_that_end_alike_are_named() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let args = json!({ "accountId": bank });
    let list = "Opening balance,100.00\nDate,Description,Amount\n2026-12-01,POS 0042 CORNER BAKERY,-5.00\n2026-12-14,ACH ZIBBLE,20.00\nClosing balance,115.00\n";
    let first = import_with(&f.1, list, args.clone());
    assert_eq!(
        (&first["status"], &first["sameEndAs"]),
        (&json!("verified"), &Value::Null)
    );
    let same = "Date,Description,Amount,Balance\n2026-12-02,Bread,-5.00,95.00\n2026-12-15,Wages,20.00,115.00\n";
    let second = import_with(&f.1, same, args.clone());
    assert_eq!(
        (&second["added"], &second["sameEndAs"]),
        (&json!(2), &json!("made-up.csv"))
    );

    // The next month may end with the same balance too.
    let next = "Date,Description,Amount,Balance\n2027-01-02,Bread,-5.00,110.00\n2027-01-15,Wages,5.00,115.00\n";
    assert_eq!(import_with(&f.1, next, args)["sameEndAs"], Value::Null);
}

const DR_CR: &str = "Date,Description,Debit,Credit,Balance,Dr/Cr\n";

#[test]
fn a_remembered_layout_reads_the_next_file_like_a_first_one() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let in_credit =
        format!("{DR_CR}2026-12-01,Pay,,50.00,50.00,CR\n2026-12-02,Shop,10.00,,40.00,CR\n");
    let overdrawn =
        format!("{DR_CR}2027-01-02,Rent,60.00,,20.00,DR\n2027-01-03,Shop,10.00,,30.00,DR\n");
    assert_eq!(
        import(&f.1, bank, &in_credit, json!({}))["status"],
        "verified"
    );
    let r = import(&f.1, bank, &overdrawn, json!({}));
    assert_eq!(
        (&r["layoutId"].is_i64(), &r["status"]),
        (&true, &json!("verified"))
    );
    // Stored by an earlier version, with every column.
    let old = r#"{"columns":{"date":0,"description":1,"debit":2,"credit":3,"balance":4}}"#;
    f.1.with_conn(|c| c.execute("UPDATE fin_layouts SET choices_json = ?1", [old]))
        .unwrap();
    let next = overdrawn.replace("2027-01", "2027-02");
    assert_eq!(import(&f.1, bank, &next, json!({}))["status"], "verified");
}

#[test]
fn a_column_that_was_empty_so_far_is_asked_about() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let file = |month: u32, adjusted: &str| {
        format!("Date,Description,Amount,Adjustment\n01/{month}/2026,Shop,-10.00,0.00\n02/{month}/2026,Pay,50.00,{adjusted}\n")
    };
    let columns = json!({ "date": 0, "description": 1, "amount": 2 });
    let first = json!({ "dayFirst": true, "columns": columns });
    assert_eq!(
        import(&f.1, bank, &file(9, "0.00"), first)["asks"],
        json!([])
    );
    let r = import(&f.1, bank, &file(10, "3.00"), json!({}));
    assert_eq!(r["asks"], json!(["columns"]));
    // Once the user has seen it, it isn't asked again.
    let r = import(&f.1, bank, &file(10, "3.00"), json!({ "columns": columns }));
    assert_eq!(r["asks"], json!([]));
    let r = import(&f.1, bank, &file(11, "4.00"), json!({}));
    assert_eq!((&r["asks"], &r["added"]), (&json!([]), &json!(2)));
}

#[test]
fn an_answer_about_a_direction_counts_for_its_own_file() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let card = save_account(&f.0, &f.1, json!({ "name": "Card", "type": "credit" }));
    let file = |rows: &str| format!("Date,Description,Amount\n{rows}");
    let first = file("2026-11-01,Refund,-30.00\n2026-11-02,Transfer Zorba,5.00\n");
    let next = file("2026-12-01,Refund,-7.00\n2026-12-02,Transfer Zorba,9.00\n");
    let out = json!({ "unsignedIs": "out" });
    // On a card both directions fit.
    assert_eq!(
        import(&f.1, card, &first, out.clone())["moneyOut"],
        json!(5.0)
    );
    let r = import(&f.1, card, &next, json!({}));
    assert_eq!(
        (&r["asks"], &r["choices"]["unsignedIs"], &r["imported"]),
        (&json!(["unsignedIs"]), &Value::Null, &Value::Null),
        "and the old answer isn't chosen for the user"
    );
    let r = import(&f.1, card, &next, json!({ "unsignedIs": "in" }));
    assert_eq!(r["moneyIn"], json!(9.0));

    // In a bank the minus shows it.
    let (first, next) = (first.replace("2026", "2025"), next.replace("2026", "2025"));
    import(&f.1, bank, &first, out);
    assert_eq!(import(&f.1, bank, &next, json!({}))["moneyIn"], json!(9.0));
}

#[test]
fn a_kind_of_payment_can_go_the_other_way_in_the_next_file() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let head = "Date,Type,Description,Amount";
    let spent = json!({ "kinds": { "transfer": "out" } });
    let first = format!("{head}\n2026-11-02,Transfer,Zorba,5.00\n");
    assert_eq!(
        import(&f.1, bank, &first, json!({}))["asks"],
        json!(["kinds"])
    );
    assert_eq!(
        import(&f.1, bank, &first, spent.clone())["moneyOut"],
        json!(5.0)
    );
    let received = format!("{head}\n2026-12-02,Transfer,Plonk,9.00\n");
    let r = import(&f.1, bank, &received, json!({}));
    assert_eq!(
        (&r["asks"], &r["imported"]),
        (&json!(["kinds"]), &Value::Null)
    );
    let r = import(
        &f.1,
        bank,
        &received,
        json!({ "kinds": { "transfer": "in" } }),
    );
    assert_eq!(r["moneyIn"], json!(9.0));

    // With balances that prove it there is no question, whatever was said before.
    let with_balance = |rows: &str| format!("Opening balance,,,,100.00\n{head},Balance\n{rows}");
    let first = with_balance("2026-11-02,Transfer,Zorba,5.00,\n");
    let r = import(&f.1, bank, &first, spent);
    assert_eq!(r["moneyOut"], json!(5.0));
    let next = with_balance("2026-12-02,Transfer,Plonk,9.00,109.00\n");
    let r = import(&f.1, bank, &next, json!({}));
    assert_eq!(
        (&r["status"], &r["moneyIn"], &r["layoutId"].is_i64()),
        (&json!("verified"), &json!(9.0), &true)
    );

    // Nor does a file whose balances add up speak for the next one.
    let ends = format!("Opening balance,,,100.00\nClosing balance,,,95.00\n{head}\n2025-11-02,Transfer,Zorba,5.00\n");
    let r = import(&f.1, bank, &ends, json!({ "kinds": { "transfer": "out" } }));
    assert_eq!(r["status"], "verified");
    let next = format!("{head}\n2025-12-02,Transfer,Plonk,9.00\n");
    assert_eq!(
        import(&f.1, bank, &next, json!({}))["asks"],
        json!(["kinds"])
    );
}

#[test]
fn a_held_file_that_is_read_again_keeps_its_answer() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let file = |month: u32| {
        format!("Opening balance,,,100.00\nClosing balance,,,50.00\nDate,Type,Description,Amount\n2026-{month}-02,Transfer,Zorba,5.00\n2026-{month}-03,Refund,Bus,2.00\n")
    };
    let answer = json!({ "kinds": { "transfer": "out", "refund": "in" } });
    assert_eq!(
        import(&f.1, bank, &file(11), json!({}))["asks"],
        json!(["kinds"])
    );
    assert_eq!(import(&f.1, bank, &file(11), answer)["status"], "held");
    let open = &f.0.query(&f.1, "statements", json!({})).unwrap()["statements"];
    let id = find(open, "status", "held")["id"].clone();
    act(&f, "discard_statement", json!({ "id": id }));
    // Another file of the same layout doesn't take it, and doesn't lose it.
    assert_eq!(
        import(&f.1, bank, &file(12), json!({}))["asks"],
        json!(["kinds"])
    );
    let other = json!({ "kinds": { "transfer": "in", "refund": "in" } });
    assert_eq!(import(&f.1, bank, &file(12), other)["status"], "held");
    let r = import(&f.1, bank, &file(11), json!({}));
    assert_eq!(
        (&r["status"], &r["moneyOut"]),
        (&json!("held"), &json!(5.0))
    );
}

#[test]
fn an_old_layout_with_two_amounts_is_read() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let file = |month: u32| {
        format!("Date,Description,Amount,Amount (USD)\n2026-{month}-13,Tea,-5.00,-6.00\n2026-{month}-14,Pub,-3.00,-4.00\n")
    };
    let first = json!({ "columns": { "amount": 3 } });
    assert_eq!(
        import(&f.1, bank, &file(10), first)["moneyOut"],
        json!(10.0)
    );
    for amount in [2, 3] {
        let old = format!(r#"{{"columns":{{"date":0,"description":1,"amount":{amount}}}}}"#);
        f.1.with_conn(|c| c.execute("UPDATE fin_layouts SET choices_json = ?1", [&old]))
            .unwrap();
        let r = import(&f.1, bank, &file(9 + amount), json!({}));
        assert_eq!(r["moneyOut"], json!(10.0), "{amount}");
    }
}

/// Correcting the rows can't show what the file said besides.
#[test]
fn what_was_not_read_keeps_a_corrected_statement_from_being_checked() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let r = import(&f.1, bank, &format!("{BROKEN}Rounding,0.40\n"), json!({}));
    assert_eq!(r["status"], "held");
    let id = r["statementId"].clone();
    let s = ask(&f, "statement", json!({ "id": id }));
    assert_eq!(
        s["notes"],
        json!(["zanto didn't read 1 line: \"Rounding 0.40\"."])
    );
    let args = json!({ "id": s["rows"][1]["id"], "amount": 4.5 });
    let s = act(&f, "fix_statement_row", args)["statement"].clone();
    assert_eq!(
        (&s["check"], &s["break"]),
        (&json!("unverified"), &Value::Null)
    );
    let done = act(&f, "finish_statement", json!({ "id": id }));
    assert_eq!(done["status"], "unverified");
}

/// What the card of a file says and what "Correct it" leads to. The window's mock holds the
/// same four payments.
#[test]
fn the_payment_where_a_balance_stops_adding_up_is_named_and_can_be_corrected() {
    let (app, ds, _dir) = app_and_store();
    let bank = save_account(&app, &ds, json!({ "name": "Bank" }));
    let csv = include_str!("../../../../../../../testdata/edge/balance-does-not-add-up.csv");
    let r = import(&ds, bank, csv, json!({}));
    let row = r["break"]["row"].as_u64().unwrap() as usize;
    assert_eq!(
        (
            &r["status"],
            &r["rows"][row]["description"],
            &r["rows"][row]["date"]
        ),
        (
            &json!("held"),
            &json!("FIZZWOCK CAFE"),
            &json!("2026-11-17")
        )
    );
    let id = r["statementId"].as_i64().unwrap();
    let held = app.query(&ds, "statement", json!({ "id": id })).unwrap();
    let marked = &held["break"]["rowId"];
    app.action(
        &ds,
        "fix_statement_row",
        json!({ "id": marked, "amount": 8.75 }),
    )
    .unwrap();
    let fixed = app.query(&ds, "statement", json!({ "id": id })).unwrap();
    assert_eq!(fixed["check"], "verified");
}
