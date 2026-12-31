//! Typed payments that a checked statement doesn't have (`matching::ask_typed`).

use super::*;

/// A checked statement: a running balance over rows of (date, text, minor units).
fn file(opening: i64, rows: &[(&str, &str, i64)]) -> String {
    let amount = |minor: i64| format!("{}.{:02}", minor / 100, minor % 100);
    let mut out = format!(
        "Opening balance,{}\nDate,Description,Debit,Credit,Balance\n",
        amount(opening)
    );
    let mut balance = opening;
    for (date, text, minor) in rows {
        balance += minor;
        let (debit, credit) = match *minor < 0 {
            true => (amount(-minor), String::new()),
            false => (String::new(), amount(*minor)),
        };
        out += &format!("{date},{text},{debit},{credit},{}\n", amount(balance));
    }
    out
}

/// November from the 1st to the 30th: a payment of 1,000.00 on the 17th.
fn november() -> String {
    file(
        500000,
        &[
            ("2026-11-01", "Fee", -200),
            ("2026-11-17", "TRF 88", -100000),
            ("2026-11-30", "Fee", -500),
        ],
    )
}

fn bank() -> (Finance, i64) {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    (f, bank)
}

/// Each open question: its reason, the date of the typed payment and of the other one.
fn asked(f: &Finance) -> Vec<String> {
    let mut out: Vec<String> = reviews(f)
        .iter()
        .map(|m| {
            let day = |side: &str| m[side]["date"].as_str().unwrap().to_string();
            let reason = m["reason"].as_str().unwrap();
            format!("{reason} {} {}", day("first"), day("second"))
        })
        .collect();
    out.sort();
    out
}

fn question(f: &Finance) -> Value {
    let mut open = reviews(f);
    assert_eq!(open.len(), 1, "{open:?}");
    open.remove(0)
}

fn answer(f: &Finance, action: &str) -> Value {
    let id = question(f)["id"].clone();
    act(f, action, json!({ "ids": [id] }))
}

fn undo(f: &Finance, done: &Value) {
    act(f, "undo", json!({ "ids": [done["change"]] }));
}

fn typed_balance(f: &Finance, account: i64, name: &str, amount: f64, date: &str) {
    act(
        f,
        "save_account",
        json!({ "id": account, "name": name, "type": "checking", "currency": "USD",
                "balance": { "amount": amount, "date": date } }),
    );
}

#[test]
fn a_payment_that_the_statement_has_days_later_is_asked_about_and_counted_once() {
    let (f, bank) = bank();
    typed_balance(&f, bank, "Bank", 5000.0, "2026-10-31");
    let typed = act(
        &f,
        "add_transaction",
        json!({ "accountId": bank, "direction": "out", "name": "Landlord", "amount": 1000,
                "date": "2026-11-13", "category": "Home", "note": "flat" }),
    )["id"]
        .clone();
    assert_eq!(balance(&f.0, &f.1, "Bank"), 4000.0);
    let rows = [
        ("2026-11-17", "TRF 88", -100000),
        ("2026-11-30", "Fee", -700),
    ];
    let done = import(&f.1, bank, &file(500000, &rows), json!({}));
    assert_eq!(
        (&done["status"], &done["toReview"]),
        (&json!("verified"), &json!(1))
    );
    assert_eq!(balance(&f.0, &f.1, "Bank"), 2993.0);
    // The file starts after the typed day: the typed balance says nothing was in between.
    assert_eq!(asked(&f), ["statement 2026-11-13 2026-11-17"]);
    let open = question(&f);
    assert_eq!(open["first"]["id"], typed);
    assert!(open["first"]["statement"].is_null() && !open["second"]["statement"].is_null());
    let waiting = |f: &Finance| ask(f, "accounts", json!({}))["quality"]["matchesWaiting"].clone();
    assert_eq!(waiting(&f), json!(1));

    let same = answer(&f, "confirm_matches");
    assert_eq!(balance(&f.0, &f.1, "Bank"), 3993.0);
    let rows = found(&f, json!({ "categories": ["Home"] }));
    assert_eq!(rows.len(), 1);
    let kept = &rows[0];
    assert_eq!(
        (
            &kept["id"],
            &kept["name"],
            &kept["note"],
            &kept["date"],
            &kept["amount"]
        ),
        (
            &typed,
            &json!("Landlord"),
            &json!("flat"),
            &json!("2026-11-17"),
            &json!(1000.0)
        )
    );
    assert_eq!((reviews(&f).len(), found(&f, json!({})).len()), (0, 2));

    undo(&f, &same);
    assert_eq!(balance(&f.0, &f.1, "Bank"), 2993.0);
    assert_eq!(asked(&f), ["statement 2026-11-13 2026-11-17"]);
}

#[test]
fn the_same_payment_takes_the_amount_of_the_statement() {
    let (f, bank) = bank();
    let rows = [
        ("2026-11-01", "Fee", -200),
        ("2026-11-17", "TRF 88", -100050),
    ];
    typed(&f, bank, "2026-11-13", "Landlord", -1000.0);
    import(&f.1, bank, &file(500000, &rows), json!({}));
    assert_eq!(asked(&f), ["statement 2026-11-13 2026-11-17"]);
    answer(&f, "confirm_matches");
    assert_eq!(
        found(&f, json!({ "text": "Landlord" }))[0]["amount"],
        json!(1000.5)
    );
    assert_eq!(balance(&f.0, &f.1, "Bank"), 3997.5);
}

#[test]
fn a_payment_that_no_row_can_be_is_removed_or_kept() {
    let (f, bank) = bank();
    typed(&f, bank, "2026-11-10", "Sofa", -200.0);
    import(&f.1, bank, &november(), json!({}));
    assert_eq!(asked(&f), ["missing 2026-11-10 2026-11-10"]);
    assert_eq!(balance(&f.0, &f.1, "Bank"), 3793.0);
    let id = question(&f)["id"].clone();
    // There is nothing to make one payment of.
    assert!(f
        .0
        .action(&f.1, "confirm_matches", json!({ "ids": [id] }))
        .is_err());
    assert_eq!(found(&f, json!({ "text": "Sofa" })).len(), 1);

    let removed = answer(&f, "remove_typed");
    assert_eq!(balance(&f.0, &f.1, "Bank"), 3993.0);
    assert_eq!(
        (
            found(&f, json!({ "text": "Sofa" })).len(),
            reviews(&f).len()
        ),
        (0, 0)
    );
    undo(&f, &removed);
    assert_eq!(asked(&f), ["missing 2026-11-10 2026-11-10"]);

    let kept = answer(&f, "reject_matches");
    assert_eq!(
        (reviews(&f).len(), balance(&f.0, &f.1, "Bank")),
        (0, 3793.0)
    );
    undo(&f, &kept);
    assert_eq!(asked(&f), ["missing 2026-11-10 2026-11-10"]);
}

#[test]
fn what_proves_nothing_is_not_asked_about() {
    // A file without balances.
    let (f, bank_) = bank();
    typed(&f, bank_, "2026-11-10", "Sofa", -200.0);
    let plain = "Date,Description,Amount\n2026-11-01,Fee,-2.00\n2026-11-30,Fee,-5.00\n";
    assert_eq!(
        import(&f.1, bank_, plain, json!({}))["status"],
        json!("unverified")
    );
    assert_eq!(asked(&f), Vec::<String>::new());

    // A file that the user accepted although it doesn't add up, and the held one before that.
    let (f, bank_) = bank();
    typed(&f, bank_, "2026-11-10", "Sofa", -200.0);
    let broken = november().replace("3998.00", "3000.00");
    let done = import(&f.1, bank_, &broken, json!({}));
    assert_eq!(done["status"], json!("held"));
    assert_eq!(asked(&f), Vec::<String>::new());
    act(
        &f,
        "finish_statement",
        json!({ "id": done["statementId"], "accept": true }),
    );
    assert_eq!(asked(&f), Vec::<String>::new());
    // Neither do its days count when a later file is checked.
    let december = [("2026-12-01", "Fee", -100), ("2026-12-31", "Fee", -100)];
    let done = import(&f.1, bank_, &file(100000, &december), json!({}));
    assert_eq!(done["status"], json!("verified"));
    assert_eq!(asked(&f), Vec::<String>::new());

    let (f, bank_) = bank();
    import(&f.1, bank_, &november(), json!({}));
    // The first day may be cut, later days are not listed, a booking can be days late.
    for day in [
        "2026-11-01",
        "2026-12-01",
        "2026-10-20",
        "2026-11-28",
        "2026-11-27",
    ] {
        typed(&f, bank_, day, "Sofa", -200.0);
    }
    assert_eq!(asked(&f), Vec::<String>::new());
    typed(&f, bank_, "2026-11-26", "Sofa", -200.0);
    assert_eq!(asked(&f), ["missing 2026-11-26 2026-11-26"]);

    // Paired within 3 days: only the question about the pair.
    let (f, bank_) = bank();
    typed(&f, bank_, "2026-11-15", "Landlord", -1000.0);
    import(&f.1, bank_, &november(), json!({}));
    assert_eq!(asked(&f), ["near 2026-11-15 2026-11-17"]);
    // Another one for the same row waits, until the pair is answered.
    typed(&f, bank_, "2026-11-10", "Landlord", -1000.0);
    assert_eq!(asked(&f), ["near 2026-11-15 2026-11-17"]);
    answer(&f, "confirm_matches");
    assert_eq!(asked(&f), ["missing 2026-11-10 2026-11-10"]);

    // And is asked about the row, if the pair was two payments.
    let (f, bank_) = bank();
    typed(&f, bank_, "2026-11-15", "Landlord", -1000.0);
    import(&f.1, bank_, &november(), json!({}));
    typed(&f, bank_, "2026-11-10", "Landlord", -1000.0);
    answer(&f, "reject_matches");
    assert_eq!(asked(&f), ["statement 2026-11-10 2026-11-17"]);

    // A row that the user deleted is in the statement all the same.
    let (f, bank_) = bank();
    import(&f.1, bank_, &november(), json!({}));
    let row = found(&f, json!({ "text": "TRF" }))[0]["id"].clone();
    act(&f, "delete_transactions", json!({ "ids": [row] }));
    typed(&f, bank_, "2026-11-10", "Landlord", -1000.0);
    assert_eq!(asked(&f), Vec::<String>::new());
}

#[test]
fn a_twin_has_the_same_direction_and_about_the_same_amount_and_day() {
    let (f, bank) = bank();
    import(&f.1, bank, &november(), json!({}));
    let tried = |day: &str, amount: f64| {
        let id = typed(&f, bank, day, "X", amount);
        let out = asked(&f);
        act(&f, "delete_transactions", json!({ "ids": [id] }));
        assert_eq!(reviews(&f).len(), 0);
        out.first()
            .map(|q| q.split(' ').next().unwrap().to_string())
    };
    let twin = Some("statement".to_string());
    let none = Some("missing".to_string());
    assert_eq!(tried("2026-11-07", -1000.0), twin); // 10 days
    assert_eq!(tried("2026-11-06", -1000.0), none); // 11 days
    assert_eq!(tried("2026-11-13", -950.0), twin); // 5%
    assert_eq!(tried("2026-11-13", -1050.0), twin);
    assert_eq!(tried("2026-11-13", -949.99), none);
    assert_eq!(tried("2026-11-13", -1050.01), none);
    assert_eq!(tried("2026-11-13", 1000.0), none); // money in

    // One row serves one payment: the closest amount, then day.
    typed(&f, bank, "2026-11-13", "Far", -990.0);
    typed(&f, bank, "2026-11-08", "Close", -999.0);
    assert_eq!(
        asked(&f),
        [
            "missing 2026-11-13 2026-11-13",
            "statement 2026-11-08 2026-11-17"
        ]
    );
}

#[test]
fn an_answer_holds_through_later_imports_and_edits() {
    let december = || {
        file(
            399300,
            &[("2026-12-01", "Fee", -100), ("2026-12-20", "Fee", -100)],
        )
    };
    for (action, amount) in [("reject_matches", -1000.0), ("reject_matches", -200.0)] {
        let (f, bank) = bank();
        let id = typed(&f, bank, "2026-11-10", "Landlord", amount);
        let done = import(&f.1, bank, &november(), json!({}));
        let first = question(&f);
        answer(&f, action);
        import(&f.1, bank, &december(), json!({}));
        act(
            &f,
            "update_transaction",
            json!({ "id": id, "set": { "date": "2026-11-09" } }),
        );
        act(
            &f,
            "update_transaction",
            json!({ "id": id, "set": { "amount": 990 } }),
        );
        assert_eq!(asked(&f), Vec::<String>::new(), "{first}");
        // Also after the file with the other one of the two is gone, and back.
        act(&f, "remove_statement", json!({ "id": done["statementId"] }));
        import(&f.1, bank, &november(), json!({}));
        assert_eq!(asked(&f), Vec::<String>::new(), "{first}");
    }
}

#[test]
fn every_change_of_a_payment_asks_again() {
    let (f, bank) = bank();
    let cash = save_account(&f.0, &f.1, json!({ "name": "Cash", "type": "cash" }));
    import(&f.1, bank, &november(), json!({}));
    // Typed after the import.
    let id = typed(&f, bank, "2026-11-10", "Sofa", -200.0);
    let first = question(&f)["id"].clone();
    let change = |set: Value| act(&f, "update_transaction", json!({ "id": id, "set": set }));
    change(json!({ "date": "2026-12-10" }));
    assert_eq!(reviews(&f).len(), 0);
    change(json!({ "date": "2026-11-12" }));
    assert_ne!(question(&f)["id"], first);
    change(json!({ "accountId": cash }));
    assert_eq!(reviews(&f).len(), 0);
    change(json!({ "accountId": bank }));
    change(json!({ "amount": 1000 }));
    assert_eq!(asked(&f), ["statement 2026-11-12 2026-11-17"]);
    let deleted = act(&f, "delete_transactions", json!({ "ids": [id] }));
    assert_eq!(reviews(&f).len(), 0);
    undo(&f, &deleted);
    assert_eq!(asked(&f), ["statement 2026-11-12 2026-11-17"]);
    // A question that still holds keeps its id when something else happens.
    let open = question(&f)["id"].clone();
    typed(&f, cash, "2026-11-10", "Tea", -2.0);
    assert_eq!(question(&f)["id"], open);
}

#[test]
fn removing_a_statement_removes_its_questions() {
    let (f, bank) = bank();
    typed(&f, bank, "2026-11-10", "Sofa", -200.0);
    let done = import(&f.1, bank, &november(), json!({}));
    assert_eq!(reviews(&f).len(), 1);
    let removed = act(&f, "remove_statement", json!({ "id": done["statementId"] }));
    assert_eq!(reviews(&f).len(), 0);
    undo(&f, &removed);
    assert_eq!(asked(&f), ["missing 2026-11-10 2026-11-10"]);

    // Undo of the import too.
    let (f, bank) = self::bank();
    typed(&f, bank, "2026-11-10", "Sofa", -200.0);
    import(&f.1, bank, &november(), json!({}));
    let last = ask(&f, "changes", json!({}))["changes"][0]["id"].clone();
    act(&f, "undo", json!({ "ids": [last] }));
    assert_eq!(reviews(&f).len(), 0);
}

#[test]
fn the_order_of_the_imports_makes_no_difference() {
    let october = file(
        600000,
        &[("2026-10-01", "Fee", -100), ("2026-10-31", "Rent", -99900)],
    );
    // October ends with what November starts with.
    let november = november();
    let mut seen = Vec::new();
    for files in [[&october, &november], [&november, &october]] {
        let (f, bank) = bank();
        typed(&f, bank, "2026-10-10", "Sofa", -200.0);
        typed(&f, bank, "2026-10-25", "Rent", -999.5);
        typed(&f, bank, "2026-11-01", "Chair", -80.0);
        for file in files {
            import(&f.1, bank, file, json!({}));
        }
        seen.push(asked(&f));
    }
    // The 1st of November follows the 31st of October, so it is listed too.
    assert_eq!(
        seen[0],
        [
            "missing 2026-10-10 2026-10-10",
            "missing 2026-11-01 2026-11-01",
            "statement 2026-10-25 2026-10-31"
        ]
    );
    assert_eq!(seen[0], seen[1]);
}

#[test]
fn the_days_between_two_equal_balances_are_listed_too() {
    // November ends with 3993.00.
    for (opening, expected) in [(399300, 1), (390000, 0)] {
        let (f, bank) = bank();
        import(&f.1, bank, &november(), json!({}));
        typed(&f, bank, "2026-12-10", "Sofa", -200.0);
        let later = file(
            opening,
            &[("2026-12-20", "Fee", -100), ("2026-12-31", "Fee", -100)],
        );
        import(&f.1, bank, &later, json!({}));
        assert_eq!(asked(&f).len(), expected, "{opening}");
    }
}

#[test]
fn a_typed_balance_extends_what_is_listed() {
    let (f, bank) = bank();
    typed(&f, bank, "2026-11-10", "Sofa", -200.0);
    let late = file(
        500000,
        &[("2026-11-20", "Fee", -200), ("2026-11-30", "Fee", -500)],
    );
    import(&f.1, bank, &late, json!({}));
    assert_eq!(reviews(&f).len(), 0);
    typed_balance(&f, bank, "Bank", 5000.0, "2026-10-31");
    assert_eq!(asked(&f), ["missing 2026-11-10 2026-11-10"]);
    typed_balance(&f, bank, "Bank", 4000.0, "2026-10-31");
    assert_eq!(reviews(&f).len(), 0);
}

/// A transfer typed from Bank to another account: the id of the side in Bank.
fn typed_transfer(f: &Finance, bank: i64, other: i64, date: &str, amount: f64) -> Value {
    let id = typed(f, bank, date, "Move", -amount);
    act(f, "link_transfer", json!({ "id": id, "accountId": other }));
    id
}

#[test]
fn removing_a_typed_transfer_removes_both_sides() {
    for kind in ["checking", "credit"] {
        let f = app_and_store();
        let bank = save_account(&f.0, &f.1, json!({ "name": "Bank", "type": kind }));
        let cash = save_account(&f.0, &f.1, json!({ "name": "Cash", "type": "cash" }));
        typed_transfer(&f, bank, cash, "2026-11-10", 200.0);
        import(&f.1, bank, &november(), json!({}));
        assert_eq!(asked(&f), ["missing 2026-11-10 2026-11-10"], "{kind}");
        assert_eq!(question(&f)["otherTyped"], true, "{kind}");
        let before = sides(&f);
        let done = answer(&f, "remove_typed");
        // The TRF row of the file stays.
        assert_eq!(sides(&f).len(), 1, "{kind} {before:?}");
        assert_eq!(found(&f, json!({ "text": "Move" })).len(), 0, "{kind}");
        assert_eq!(balance(&f.0, &f.1, "Cash"), 0.0, "{kind}");
        undo(&f, &done);
        assert_eq!(sides(&f), before, "{kind}");
        assert_eq!(asked(&f), ["missing 2026-11-10 2026-11-10"], "{kind}");
    }
}

/// The card of a twin: the typed transfer goes, the statement's payment stays.
#[test]
fn removing_a_typed_transfer_with_a_twin_removes_both_sides() {
    let (f, bank) = bank();
    let savings = save_account(&f.0, &f.1, json!({ "name": "Savings", "type": "savings" }));
    typed_transfer(&f, bank, savings, "2026-11-10", 1000.0);
    import(&f.1, bank, &november(), json!({}));
    assert_eq!(asked(&f), ["statement 2026-11-10 2026-11-17"]);
    assert_eq!(question(&f)["otherTyped"], true);
    let done = answer(&f, "remove_typed");
    assert_eq!(sides(&f), ["Bank expense 2026-11-17"]);
    assert_eq!(reviews(&f).len(), 0);
    undo(&f, &done);
    assert_eq!(sides(&f).len(), 3);
    assert_eq!(asked(&f), ["statement 2026-11-10 2026-11-17"]);
}

#[test]
fn a_side_that_a_file_has_stays_when_the_typed_one_goes() {
    let (f, bank) = bank();
    let savings = save_account(&f.0, &f.1, json!({ "name": "Savings", "type": "savings" }));
    let into = "Date,Description,Amount\n2026-11-10,TRF IN,200.00\n";
    import(&f.1, savings, into, json!({ "unsignedIs": "in" }));
    let id = typed(&f, bank, "2026-11-10", "Move", -200.0);
    let line = found(&f, json!({ "text": "TRF IN" }))[0]["id"].clone();
    act(&f, "link_transfer", json!({ "id": id, "otherId": line }));
    import(&f.1, bank, &november(), json!({}));
    assert_eq!(question(&f)["otherTyped"], false);
    let done = answer(&f, "remove_typed");
    let rows = found(&f, json!({ "text": "TRF IN" }));
    assert_eq!(
        (&rows[0]["account"], &rows[0]["kind"]),
        (&json!("Savings"), &json!("income"))
    );
    assert_eq!(found(&f, json!({ "text": "Move" })).len(), 0);
    undo(&f, &done);
    assert_eq!(found(&f, json!({ "text": "Move" })).len(), 1);
    assert_eq!(
        found(&f, json!({ "text": "TRF IN" }))[0]["kind"],
        "transfer"
    );
}

/// The other side was typed, then a file had it and the user said "Same payment".
#[test]
fn a_typed_side_that_was_merged_with_a_row_counts_as_from_a_file() {
    let (f, bank) = bank();
    let savings = save_account(&f.0, &f.1, json!({ "name": "Savings", "type": "savings" }));
    typed_transfer(&f, bank, savings, "2026-11-10", 200.0);
    let into = "Date,Description,Amount\n2026-11-10,TRF IN,200.00\n";
    import(&f.1, savings, into, json!({ "unsignedIs": "in" }));
    answer(&f, "confirm_matches");
    import(&f.1, bank, &november(), json!({}));
    assert_eq!(question(&f)["otherTyped"], false);
    answer(&f, "remove_typed");
    assert_eq!(
        sides(&f),
        ["Bank expense 2026-11-17", "Savings income 2026-11-10"]
    );
}

/// Both sides are asked about. One answer, or both at once, removes each side once and takes
/// the other question along; a question about something else stays.
#[test]
fn the_questions_about_both_sides_go_with_one_removal() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let savings = save_account(&f.0, &f.1, json!({ "name": "Savings", "type": "savings" }));
    typed_transfer(&f, bank, savings, "2026-11-10", 200.0);
    typed(&f, bank, "2026-11-12", "Cinema", -40.0);
    import(&f.1, bank, &november(), json!({}));
    let other = file(
        100000,
        &[("2026-11-01", "Fee", -200), ("2026-11-30", "Fee", -500)],
    );
    import(&f.1, savings, &other, json!({}));
    let open = reviews(&f);
    assert_eq!(open.len(), 3, "{open:?}");
    let ids: Vec<&Value> = open
        .iter()
        .filter(|m| m["first"]["name"] != "Cinema")
        .map(|m| &m["id"])
        .collect();
    assert_eq!(ids.len(), 2);
    for ids in [vec![ids[0]], vec![ids[1]], vec![ids[0], ids[1]]] {
        let done = act(&f, "remove_typed", json!({ "ids": ids }));
        assert_eq!(asked(&f), ["missing 2026-11-12 2026-11-12"], "{ids:?}");
        assert_eq!(found(&f, json!({ "kind": "transfer" })).len(), 0);
        assert_eq!(found(&f, json!({ "text": "Cinema" })).len(), 1);
        undo(&f, &done);
        assert_eq!(reviews(&f).len(), 3, "{ids:?}");
        assert_eq!(found(&f, json!({ "kind": "transfer" })).len(), 2);
    }
}

#[test]
fn a_deposit_follows_the_same_payment_and_loses_its_row_with_a_removed_one() {
    let (f, bank) = bank();
    let pune = save_account(
        &f.0,
        &f.1,
        json!({ "name": "Pune", "type": "investment",
                "balance": { "amount": 5000, "date": "2026-11-01" } }),
    );
    let id = typed(&f, bank, "2026-11-13", "To Pune", -1000.0);
    act(&f, "link_transfer", json!({ "id": id, "accountId": pune }));
    let rows = [
        ("2026-11-01", "Fee", -200),
        ("2026-11-17", "TRF 88", -100050),
    ];
    import(&f.1, bank, &file(500000, &rows), json!({}));
    assert_eq!(balance(&f.0, &f.1, "Pune"), 6000.0);

    let same = answer(&f, "confirm_matches");
    assert_eq!(balance(&f.0, &f.1, "Pune"), 6000.5);
    let sides = found(&f, json!({ "text": "Pune" }));
    assert_eq!(sides.len(), 2);
    assert!(sides
        .iter()
        .all(|s| s["amount"].as_f64().unwrap().abs() == 1000.5));
    undo(&f, &same);
    assert_eq!(balance(&f.0, &f.1, "Pune"), 6000.0);

    assert_eq!(question(&f)["otherTyped"], true);
    let removed = answer(&f, "remove_typed");
    assert_eq!(balance(&f.0, &f.1, "Pune"), 5000.0);
    assert_eq!(found(&f, json!({ "text": "Pune" })).len(), 0);
    undo(&f, &removed);
    assert_eq!(balance(&f.0, &f.1, "Pune"), 6000.0);
}

/// The row is a transfer to another account and the typed one isn't, or the other way round: the
/// one that stays is in that transfer.
#[test]
fn the_same_payment_stays_in_its_transfer() {
    for link_typed in [true, false] {
        let (f, bank) = bank();
        let cash = save_account(&f.0, &f.1, json!({ "name": "Cash", "type": "cash" }));
        let id = typed(&f, bank, "2026-11-10", "Took out", -1000.0);
        import(&f.1, bank, &november(), json!({}));
        let side = match link_typed {
            true => id.clone(),
            false => found(&f, json!({ "text": "TRF" }))[0]["id"].clone(),
        };
        act(
            &f,
            "link_transfer",
            json!({ "id": side, "accountId": cash }),
        );
        let open: Vec<Value> = reviews(&f);
        let twin = open.iter().find(|m| m["reason"] == "statement").unwrap();
        act(&f, "confirm_matches", json!({ "ids": [twin["id"]] }));
        let kept = found(&f, json!({ "text": "Took out" }));
        let kept = kept.iter().find(|r| r["id"] == id).unwrap();
        assert_eq!(
            (&kept["kind"], &kept["date"]),
            (&json!("transfer"), &json!("2026-11-17")),
            "{link_typed}"
        );
    }
}

/// An open question about a transfer is answered first.
#[test]
fn a_payment_in_an_open_transfer_pair_waits() {
    let (f, bank) = bank();
    let cash = save_account(&f.0, &f.1, json!({ "name": "Cash", "type": "cash" }));
    import(&f.1, bank, &november(), json!({}));
    typed(&f, cash, "2026-11-10", "In", 200.0);
    typed(&f, bank, "2026-11-10", "Out", -200.0);
    assert_eq!(question(&f)["kind"], json!("transfer"));
    answer(&f, "reject_matches");
    assert_eq!(asked(&f), ["missing 2026-11-10 2026-11-10"]);
}

#[test]
fn a_row_that_shares_a_word_goes_before_a_closer_amount() {
    let (f, bank) = bank();
    typed(&f, bank, "2026-11-13", "Quimble groceries", -40.0);
    let rows = [
        ("2026-11-01", "Fee", -200),
        ("2026-11-14", "POS ZORBLAT MARKET", -4010),
        ("2026-11-17", "POS QUIMBLE GROCER #0033", -4150),
        ("2026-11-30", "Fee", -500),
    ];
    import(&f.1, bank, &file(500000, &rows), json!({}));
    assert_eq!(asked(&f), ["statement 2026-11-13 2026-11-17"]);
}

/// Numbers, short words and words of any bank line say nothing about the shop.
#[test]
fn words_that_any_line_has_do_not_count_as_shared() {
    let (f, bank) = bank();
    typed(&f, bank, "2026-11-13", "Card payment at 0033", -40.0);
    let rows = [
        ("2026-11-01", "Fee", -200),
        ("2026-11-14", "ZORBLAT MARKET", -4010),
        ("2026-11-17", "CARD PAYMENT AT 0033", -4150),
        ("2026-11-30", "Fee", -500),
    ];
    import(&f.1, bank, &file(500000, &rows), json!({}));
    assert_eq!(asked(&f), ["statement 2026-11-13 2026-11-14"]);
}

#[test]
fn same_payment_uses_the_users_correction_of_the_statements_one() {
    let (f, bank) = bank();
    import(&f.1, bank, &november(), json!({}));
    let row = found(&f, json!({ "text": "TRF" }))[0]["id"].clone();
    let set = json!({ "date": "2026-11-16", "amount": 1030, "category": "Home", "note": "fixed" });
    act(&f, "update_transaction", json!({ "id": row, "set": set }));
    let id = typed(&f, bank, "2026-11-10", "Landlord", -1000.0);
    assert_eq!(asked(&f), ["statement 2026-11-10 2026-11-16"]);
    let open = question(&f);
    assert_eq!(
        open["second"]["amount"].as_f64().map(f64::abs),
        Some(1030.0)
    );
    assert_eq!(balance(&f.0, &f.1, "Bank"), 2963.0);

    let same = answer(&f, "confirm_matches");
    assert_eq!(balance(&f.0, &f.1, "Bank"), 3963.0);
    let kept = found(&f, json!({ "categories": ["Home"] }));
    assert_eq!(kept.len(), 1);
    assert_eq!(
        (
            &kept[0]["id"],
            &kept[0]["name"],
            &kept[0]["note"],
            &kept[0]["date"],
            &kept[0]["amount"]
        ),
        (
            &id,
            &json!("Landlord"),
            &json!("fixed"),
            &json!("2026-11-16"),
            &json!(1030.0)
        )
    );
    undo(&f, &same);
    assert_eq!(balance(&f.0, &f.1, "Bank"), 2963.0);
    assert_eq!(asked(&f), ["statement 2026-11-10 2026-11-16"]);
}

/// The file's own amount is not what the search goes by.
#[test]
fn a_corrected_row_is_a_twin_by_what_it_says_now() {
    let (f, bank) = bank();
    import(&f.1, bank, &november(), json!({}));
    let row = found(&f, json!({ "text": "TRF" }))[0]["id"].clone();
    typed(&f, bank, "2026-11-13", "Landlord", -1000.0);
    answer(&f, "reject_matches");
    act(
        &f,
        "update_transaction",
        json!({ "id": row, "set": { "amount": 100000 } }),
    );
    // 1000.00 in the file, 100,000.00 now.
    typed(&f, bank, "2026-11-10", "Sofa", -1000.0);
    assert_eq!(asked(&f), ["missing 2026-11-10 2026-11-10"]);
    act(
        &f,
        "update_transaction",
        json!({ "id": row, "set": { "amount": 20 } }),
    );
    assert_eq!(asked(&f), ["missing 2026-11-10 2026-11-10"]);
    typed(&f, bank, "2026-11-12", "Tea", -20.0);
    assert_eq!(
        asked(&f),
        [
            "missing 2026-11-10 2026-11-10",
            "statement 2026-11-12 2026-11-17"
        ]
    );
}

/// A transfer typed from Bank to Savings, then a file of each, and "Yes, a transfer" for the
/// two lines.
fn typed_and_imported_transfer(day: &str) -> (Finance, i64, i64) {
    let (f, bank) = bank();
    let savings = save_account(&f.0, &f.1, json!({ "name": "Savings", "type": "savings" }));
    let sent = typed(&f, bank, day, "Move", -1000.0);
    act(
        &f,
        "link_transfer",
        json!({ "id": sent, "accountId": savings }),
    );
    import(&f.1, bank, &november(), json!({}));
    let into = "Date,Description,Amount\n2026-11-17,TRF IN,1000.00\n";
    import(&f.1, savings, into, json!({ "unsignedIs": "in" }));
    let open = reviews(&f);
    let lines = open.iter().find(|m| m["kind"] == "transfer").unwrap();
    act(&f, "confirm_matches", json!({ "ids": [lines["id"]] }));
    (f, bank, savings)
}

fn sides(f: &Finance) -> Vec<String> {
    let mut out: Vec<String> = found(f, json!({}))
        .iter()
        .filter(|p| p["name"] != "Fee")
        .map(|p| format!("{} {} {}", p["account"], p["kind"], p["date"]).replace('"', ""))
        .collect();
    out.sort();
    out
}

#[test]
fn same_payment_of_two_transfers_leaves_one_transfer() {
    // 7 days apart: "Same payment" of the typed one. 2 days apart: an ordinary pair, asked for
    // either side.
    for (day, account, kept) in [
        ("2026-11-10", "Bank", "2026-11-17"),
        ("2026-11-15", "Bank", "2026-11-15"),
        ("2026-11-15", "Savings", "2026-11-15"),
    ] {
        let (f, _, _) = typed_and_imported_transfer(day);
        let before = sides(&f);
        assert_eq!(before.len(), 4, "{before:?}");
        let pair = reviews(&f)
            .into_iter()
            .find(|m| m["kind"] == "same" && m["first"]["account"] == account)
            .unwrap();
        let same = act(&f, "confirm_matches", json!({ "ids": [pair["id"]] }));
        assert_eq!(
            sides(&f),
            [
                format!("Bank transfer {kept}"),
                format!("Savings transfer {kept}")
            ],
            "{day} {account}"
        );
        assert_eq!(reviews(&f).len(), 0, "{day} {account}");
        // Each side stands for the line of its file.
        let files: i64 = f
            .1
            .with_conn(|c| {
                c.query_row(
                    "SELECT COUNT(DISTINCT t.id) FROM fin_transactions t
                     JOIN fin_statement_rows r ON r.transaction_id = t.id WHERE t.transfer_id IS NOT NULL",
                    [],
                    |r| r.get(0),
                )
            })
            .unwrap();
        assert_eq!(files, 2);
        undo(&f, &same);
        assert_eq!(sides(&f), before);
    }
}

#[test]
fn same_payment_is_refused_if_a_side_of_a_transfer_would_count_again() {
    // Another account.
    let (f, bank_) = bank();
    let savings = save_account(&f.0, &f.1, json!({ "name": "Savings", "type": "savings" }));
    let cash = save_account(&f.0, &f.1, json!({ "name": "Cash", "type": "cash" }));
    let sent = typed(&f, bank_, "2026-11-10", "Move", -1000.0);
    act(
        &f,
        "link_transfer",
        json!({ "id": sent, "accountId": savings }),
    );
    import(&f.1, bank_, &november(), json!({}));
    let row = found(&f, json!({ "text": "TRF" }))[0]["id"].clone();
    act(&f, "link_transfer", json!({ "id": row, "accountId": cash }));
    let before = sides(&f);
    let id = question(&f)["id"].clone();
    let refused =
        f.0.action(&f.1, "confirm_matches", json!({ "ids": [id] }))
            .unwrap_err();
    assert!(
        refused
            == "One of these payments is a transfer with Savings, the other with Cash. Open one of \
                them in Transactions and choose \"Not a transfer\", then answer again.",
        "{refused}"
    );
    assert_eq!((sides(&f), reviews(&f).len()), (before.clone(), 1));
    // Answered with others, it says which one it is, and nothing is decided.
    typed(&f, bank_, "2026-11-05", "Sofa", -200.0);
    let mut open = reviews(&f);
    open.sort_by_key(|m| m["reason"] == "missing");
    let ids: Vec<&Value> = open.iter().map(|m| &m["id"]).collect();
    let several =
        f.0.action(&f.1, "confirm_matches", json!({ "ids": ids }))
            .unwrap_err();
    assert_eq!(several, format!("Move, 10 Nov, 1000.00: {refused}"));
    assert_eq!(reviews(&f).len(), 2);

    // The same account, and each side there is a line of a file.
    let (f, bank_) = bank();
    let savings = save_account(&f.0, &f.1, json!({ "name": "Savings", "type": "savings" }));
    let file = |rows: &str| format!("Date,Description,Amount\n{rows}");
    import(
        &f.1,
        bank_,
        &file("2026-11-10,Bus,-1.00\n2026-11-13,OUT A,-50.00\n2026-11-20,Gum,-2.00\n"),
        json!({}),
    );
    import(
        &f.1,
        bank_,
        &file("2026-11-11,Pen,-3.00\n2026-11-14,OUT B,-50.00\n2026-11-19,Cup,-4.00\n"),
        json!({}),
    );
    let into = file("2026-11-13,IN A,50.00\n2026-11-14,IN B,50.00\n");
    import(&f.1, savings, &into, json!({ "unsignedIs": "in" }));
    let named = |name: &str| found(&f, json!({ "text": name }))[0]["id"].clone();
    for (out, into) in [("OUT A", "IN A"), ("OUT B", "IN B")] {
        let args = json!({ "id": named(out), "otherId": named(into) });
        act(&f, "link_transfer", args);
    }
    let id = question(&f)["id"].clone();
    let refused =
        f.0.action(&f.1, "confirm_matches", json!({ "ids": [id] }))
            .unwrap_err();
    assert_eq!(
        refused,
        "Each of these payments is a transfer with its own statement line in Savings. Open one of \
         them in Transactions and choose \"Not a transfer\", then answer again."
    );
    let sides = found(&f, json!({}));
    assert_eq!(sides.iter().filter(|p| p["kind"] == "transfer").count(), 4);
}

/// A card that is paid off is at 0 at the end of one month and the start of a later one, with a
/// month of payments between them.
#[test]
fn days_between_two_balances_of_0_are_not_listed() {
    let september = file(
        100000,
        &[("2026-09-01", "Fee", -50000), ("2026-09-30", "Fee", -50000)],
    );
    let november = file(
        0,
        &[("2026-11-01", "Refund", 100), ("2026-11-30", "Fee", -100)],
    );
    let (f, bank_) = bank();
    import(&f.1, bank_, &september, json!({}));
    import(&f.1, bank_, &november, json!({}));
    typed(&f, bank_, "2026-10-15", "Sofa", -200.0);
    assert_eq!(asked(&f), Vec::<String>::new());

    // Nor after a typed balance of 0.
    let (f, bank_) = bank();
    typed_balance(&f, bank_, "Bank", 0.0, "2026-09-30");
    import(&f.1, bank_, &november, json!({}));
    typed(&f, bank_, "2026-10-15", "Sofa", -200.0);
    assert_eq!(asked(&f), Vec::<String>::new());
}

#[test]
fn deleting_a_payment_asks_again() {
    let (f, bank) = bank();
    import(&f.1, bank, &november(), json!({}));
    typed(&f, bank, "2026-11-13", "Far", -990.0);
    let close = typed(&f, bank, "2026-11-08", "Close", -999.0);
    assert_eq!(
        asked(&f),
        [
            "missing 2026-11-13 2026-11-13",
            "statement 2026-11-08 2026-11-17"
        ]
    );
    // The row is free for the other one.
    act(&f, "delete_transactions", json!({ "ids": [close] }));
    assert_eq!(asked(&f), ["statement 2026-11-13 2026-11-17"]);
}

/// The typed balance's day in the tests of all orders.
const DAY: &str = "2026-11-15";

/// Type the balance of `account` for `date`, as if on that very day (`anchor_at`): what is in
/// the account was typed before it, what is typed from now on after it.
fn balance_on(f: &Finance, account: i64, name: &str, amount: f64, date: &str) {
    typed_balance(f, account, name, amount, date);
    f.1.with_conn(|c| {
        c.execute(
            "UPDATE fin_transactions SET created_at = 500 WHERE account_id = ?1",
            [account],
        )?;
        c.execute(
            "UPDATE fin_accounts SET anchor_at = 1000 WHERE id = ?1",
            [account],
        )
    })
    .unwrap();
}

fn cents(f: &Finance, name: &str) -> i64 {
    minor(&json!(balance(&f.0, &f.1, name)))
}

#[test]
fn after_same_payment_the_balance_has_the_payment_once_in_every_order() {
    let days = ["2026-11-13", DAY, "2026-11-17"];
    for balance_first in [true, false] {
        for typed_day in days {
            for row_day in days {
                for marked in [false, true] {
                    // Only a row of the balance's day can be said not to be in it.
                    if marked && row_day != DAY {
                        continue;
                    }
                    let case = format!("{balance_first} {typed_day} {row_day} {marked}");
                    let (f, bank) = bank();
                    if balance_first {
                        balance_on(&f, bank, "Bank", 3000.0, DAY);
                    }
                    typed(&f, bank, typed_day, "Landlord", -1000.0);
                    if !balance_first {
                        balance_on(&f, bank, "Bank", 3000.0, DAY);
                    }
                    if marked {
                        let plain = format!("Date,Description,Amount\n{row_day},TRF 88,-1000.50\n");
                        import(&f.1, bank, &plain, json!({ "afterBalance": [0] }));
                    }
                    let rows = [
                        ("2026-11-01", "Fee", -200),
                        (row_day, "TRF 88", -100050),
                        ("2026-11-30", "Fee", -500),
                    ];
                    import(&f.1, bank, &file(500000, &rows), json!({}));
                    // The row of the two files is one first.
                    if marked {
                        assert_eq!(question(&f)["reason"], "near", "{case}");
                        answer(&f, "confirm_matches");
                    }
                    let typed_counts = typed_day > DAY || (typed_day == DAY && balance_first);
                    let row_counts = row_day > DAY || marked;
                    let base = 300000 - 500;
                    let before =
                        base - 100000 * i64::from(typed_counts) - 100050 * i64::from(row_counts);
                    assert_eq!(cents(&f, "Bank"), before, "{case}");

                    let same = answer(&f, "confirm_matches");
                    // On its own day it counts if it did before, on another as the row did.
                    let counts = match typed_day == row_day {
                        true => typed_counts || row_counts,
                        false => row_counts,
                    };
                    let after = base - 100050 * i64::from(counts);
                    assert_eq!(cents(&f, "Bank"), after, "{case}");
                    undo(&f, &same);
                    assert_eq!(cents(&f, "Bank"), before, "{case}");
                }
            }
        }
    }
}

#[test]
fn the_merged_other_side_of_a_transfer_counts_once_in_every_order() {
    let days = ["2026-11-13", DAY, "2026-11-17"];
    // What is done, in this order: the balance of Savings is typed ("balance"), the typed
    // payment or the statement's one is made a transfer to it.
    let orders = [
        ["balance", "typed", "row"],
        ["typed", "balance", "row"],
        ["row", "balance", "typed"],
        ["typed", "row", "balance"],
    ];
    for order in orders {
        for typed_day in days {
            for row_day in days {
                let case = format!("{order:?} {typed_day} {row_day}");
                let (f, bank_) = bank();
                let savings =
                    save_account(&f.0, &f.1, json!({ "name": "Savings", "type": "savings" }));
                let sent = typed(&f, bank_, typed_day, "Move", -1000.0);
                let rows = [
                    ("2026-11-01", "Fee", -200),
                    (row_day, "TRF 88", -100050),
                    ("2026-11-30", "Fee", -500),
                ];
                import(&f.1, bank_, &file(500000, &rows), json!({}));
                let row = found(&f, json!({ "text": "TRF" }))[0]["id"].clone();
                let balance_first = order[0] == "balance";
                let mut typed_balance_yet = false;
                // Whether each side was made after the balance.
                let (mut typed_after, mut row_after) = (false, false);
                for step in order {
                    if step == "balance" {
                        balance_on(&f, savings, "Savings", 500.0, DAY);
                        typed_balance_yet = true;
                        continue;
                    }
                    let (id, after) = match step {
                        "typed" => (&sent, &mut typed_after),
                        _ => (&row, &mut row_after),
                    };
                    *after = typed_balance_yet || balance_first;
                    act(
                        &f,
                        "link_transfer",
                        json!({ "id": id, "accountId": savings }),
                    );
                }
                let counts = |day: &str, after: bool| day > DAY || (day == DAY && after);
                let (stays, goes) = (counts(typed_day, typed_after), counts(row_day, row_after));
                let before = 50000 + 100000 * i64::from(stays) + 100050 * i64::from(goes);
                assert_eq!(cents(&f, "Savings"), before, "{case}");
                answer(&f, "confirm_matches");
                let counts = match typed_day == row_day {
                    true => stays || goes,
                    false => goes,
                };
                assert_eq!(
                    cents(&f, "Savings"),
                    50000 + 100050 * i64::from(counts),
                    "{case}"
                );
            }
        }
    }
}

/// The other side that stays is a line of a file, the one that goes was typed. It is still one
/// line of the file afterwards, and counts as one.
#[test]
fn an_imported_other_side_counts_as_before() {
    let (f, bank_) = bank();
    let savings = save_account(&f.0, &f.1, json!({ "name": "Savings", "type": "savings" }));
    // The balance first, then the file: its line of that day is in the balance.
    balance_on(&f, savings, "Savings", 500.0, DAY);
    import(
        &f.1,
        savings,
        "Date,Description,Amount\n2026-11-15,IN A,1000.00\n",
        json!({ "unsignedIs": "in", "afterBalance": [] }),
    );
    let sent = typed(&f, bank_, "2026-11-10", "Move", -1000.0);
    let line = found(&f, json!({ "text": "IN A" }))[0]["id"].clone();
    act(&f, "link_transfer", json!({ "id": sent, "otherId": line }));
    import(&f.1, bank_, &november(), json!({}));
    let row = found(&f, json!({ "text": "TRF" }))[0]["id"].clone();
    act(
        &f,
        "link_transfer",
        json!({ "id": row, "accountId": savings }),
    );
    // The typed side of the 17th counts, the line of the balance's day is in the balance.
    assert_eq!(cents(&f, "Savings"), 150000);
    let open = reviews(&f);
    let typed_one = open.iter().find(|m| m["reason"] == "statement").unwrap();
    act(&f, "confirm_matches", json!({ "ids": [typed_one["id"]] }));
    assert_eq!(cents(&f, "Savings"), 50000);
}

/// As a user does it: the balance is typed today, then an older payment, and the bank booked it
/// today.
#[test]
fn a_payment_moved_to_the_day_of_the_balance_stays_in_it() {
    let (f, bank) = bank();
    let (today_, typed_day) = (today(), days_ago(&f, 6));
    typed_balance(&f, bank, "Bank", 3000.0, &today_);
    // A minute passes: both are stored in seconds.
    f.1.with_conn(|c| c.execute("UPDATE fin_accounts SET anchor_at = anchor_at - 60", []))
        .unwrap();
    let id = typed(&f, bank, &typed_day, "Landlord", -1000.0);
    assert_eq!(balance(&f.0, &f.1, "Bank"), 3000.0);
    let text = file(
        400000,
        &[
            (&days_ago(&f, 29), "Fee", 100),
            (&days_ago(&f, 28), "Back", -100),
            (&today_, "TRF 88", -100000),
        ],
    );
    let imported = import(&f.1, bank, &text, json!({}));
    let same = answer(&f, "confirm_matches");
    assert_eq!(balance(&f.0, &f.1, "Bank"), 3000.0);

    undo(&f, &same);
    assert_eq!(balance(&f.0, &f.1, "Bank"), 3000.0);
    answer(&f, "confirm_matches");
    assert_eq!(balance(&f.0, &f.1, "Bank"), 3000.0);

    // Changing it: another day and back, as for the row.
    for date in [days_ago(&f, 2), today_.clone()] {
        act(
            &f,
            "update_transaction",
            json!({ "id": id, "set": { "date": date } }),
        );
        assert_eq!(balance(&f.0, &f.1, "Bank"), 3000.0, "{date}");
    }
    // A new balance, for that day and for an earlier one.
    typed_balance(&f, bank, "Bank", 2500.0, &today_);
    assert_eq!(balance(&f.0, &f.1, "Bank"), 2500.0);
    typed_balance(&f, bank, "Bank", 4000.0, &days_ago(&f, 3));
    assert_eq!(balance(&f.0, &f.1, "Bank"), 3000.0);
    typed_balance(&f, bank, "Bank", 3000.0, &today_);
    act(
        &f,
        "remove_statement",
        json!({ "id": imported["statementId"] }),
    );
    assert_eq!(balance(&f.0, &f.1, "Bank"), 3000.0);
}

/// The days around the day of the typed balance.
const AROUND: [&str; 3] = ["2026-11-14", DAY, "2026-11-16"];

/// "Same" of two entries: the one that stays is on top of the typed balance if and only if one
/// of them was, and then not dated before it. Two that are joined without asking keep the day
/// that the user typed or corrected.
#[test]
fn after_same_the_balance_has_what_was_on_top_of_it_before() {
    // In this order: the balance is typed ("B"); a payment is typed ("T"); a file with one row
    // is imported ("R", "S"). The first entry is the one that stays.
    let near: [&[&str]; 9] = [
        &["B", "T", "R"],
        &["T", "B", "R"],
        &["T", "R", "B"],
        &["B", "R", "T"],
        &["R", "B", "T"],
        &["R", "T", "B"],
        &["B", "R", "S"],
        &["R", "B", "S"],
        &["R", "S", "B"],
    ];
    // The same two files with a reference: joined by itself.
    let exact: [&[&str]; 3] = [&["B", "R", "E"], &["R", "B", "E"], &["R", "E", "B"]];
    let mut wrong = Vec::new();
    for order in near.into_iter().chain(exact) {
        let by_itself = order.contains(&"E");
        let two_files = by_itself || order.contains(&"S");
        for first_day in AROUND {
            for second_day in AROUND {
                if by_itself && first_day != second_day {
                    continue;
                }
                let days = [first_day, second_day];
                // The user moves one of them to another day, right after it was made. Of two
                // that are joined by themselves only the first is there to be moved.
                let mut moves = vec![None];
                for (i, day) in days.iter().enumerate().take(2 - usize::from(by_itself)) {
                    let to = AROUND.iter().filter(|d| *d != day);
                    moves.extend(to.map(|d| Some((i, *d))));
                }
                for moved in moves {
                    for marks in [[false, false], [false, true], [true, false], [true, true]] {
                        let (f, bank) = bank();
                        let entries: Vec<&str> =
                            order.iter().copied().filter(|s| *s != "B").collect();
                        // Of the balance's day, but not in it: the mark, or typed later.
                        let mut later = [false; 2];
                        // Only a row of that day, imported after the balance, can be marked.
                        let can = |i: usize| {
                            let at = |s: &str| order.iter().position(|x| *x == s);
                            entries[i] != "T" && days[i] == DAY && at("B") < at(entries[i])
                        };
                        if (0..2).any(|i| marks[i] && !can(i)) {
                            continue;
                        }
                        let case =
                            format!("{order:?} {first_day} {second_day} {moved:?} {marks:?}");
                        // The day of each now.
                        let mut now = days;
                        let (mut balance_typed, mut i) = (false, 0);
                        for step in order {
                            if *step == "B" {
                                balance_on(&f, bank, "Bank", 3000.0, DAY);
                                balance_typed = true;
                                // A new balance takes the marks away.
                                later = [false; 2];
                                continue;
                            }
                            let day = days[i];
                            let id = if *step == "T" {
                                later[i] = balance_typed;
                                Some(typed(&f, bank, day, "Landlord", -1000.0))
                            } else {
                                // Two files share days only if each starts before both rows.
                                // The fee is before the balance's day, so it never counts.
                                let fee = match *step {
                                    "R" if two_files => "2026-11-01,Fee R,,-1.00\n",
                                    "S" | "E" if two_files => "2026-11-02,Fee S,,-2.00\n",
                                    _ => "",
                                };
                                let reference = if by_itself { "FT-883120" } else { "" };
                                let text = format!(
                                    "Date,Description,Reference,Amount\n{day},TRF {step},{reference},-1000.00\n{fee}"
                                );
                                let choices = match balance_typed && day == DAY {
                                    true if marks[i] => json!({ "afterBalance": [0] }),
                                    true => json!({ "afterBalance": [] }),
                                    false => json!({}),
                                };
                                import(&f.1, bank, &text, choices);
                                later[i] = marks[i];
                                let row = found(&f, json!({ "text": format!("TRF {step}") }));
                                row.first().map(|r| r["id"].clone())
                            };
                            if let Some((_, to)) = moved.filter(|m| m.0 == i) {
                                let args = json!({ "id": id, "set": { "date": to } });
                                act(&f, "update_transaction", args);
                                now[i] = to;
                            }
                            i += 1;
                        }
                        let counts = |i: usize| now[i] > DAY || (now[i] == DAY && later[i]);
                        // A day that was typed or corrected stays, else the first one's.
                        let by_user =
                            |i: usize| entries[i] == "T" || moved.is_some_and(|m| m.0 == i);
                        let kept = usize::from(!by_user(0) && by_user(1));
                        let (counted, date) = if by_itself {
                            // As if nothing was said: the day stays, a mark of either one too.
                            let marked = marks[0] || marks[1];
                            (now[0] > DAY || (now[0] == DAY && marked), now[0])
                        } else {
                            let counted = counts(0) || counts(1);
                            let date = match counted && now[kept] <= DAY {
                                true => DAY,
                                false => now[kept],
                            };
                            (counted, date)
                        };
                        let expected = 300000 - 100000 * i64::from(counted);
                        let same = (!by_itself).then(|| {
                            let on_top = (0..2).filter(|i| counts(*i)).count() as i64;
                            let before = 300000 - 100000 * on_top;
                            assert_eq!(cents(&f, "Bank"), before, "{case}");
                            assert_eq!(reviews(&f).len(), 1, "{case}");
                            (before, answer(&f, "confirm_matches"))
                        });
                        let all = found(&f, json!({}));
                        assert_eq!(all.len(), 1 + 2 * usize::from(two_files), "{case}");
                        let stays = all.iter().find(|r| r["amount"] == 1000.0).expect(&case);
                        let after = cents(&f, "Bank");
                        if (after, stays["date"].as_str()) != (expected, Some(date)) {
                            let got = &stays["date"];
                            wrong.push(format!("{case}: {after} {got}, not {expected} {date}"));
                        }
                        if let Some((before, same)) = same {
                            undo(&f, &same);
                            assert_eq!(cents(&f, "Bank"), before, "{case}");
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
}

/// A file's row of yesterday that the user says was today, and a payment typed for yesterday:
/// both are in the balance typed for today, and so is the one that stays.
#[test]
fn two_that_are_in_the_balance_stay_in_it_after_same() {
    let (f, bank) = bank();
    balance_on(&f, bank, "Bank", 3000.0, DAY);
    let text = "Date,Description,Amount\n2026-11-14,TRF 88,-1000.00\n";
    import(&f.1, bank, text, json!({}));
    let row = found(&f, json!({ "text": "TRF" }))[0]["id"].clone();
    act(
        &f,
        "update_transaction",
        json!({ "id": row, "set": { "date": DAY } }),
    );
    assert_eq!(balance(&f.0, &f.1, "Bank"), 3000.0);
    typed(&f, bank, "2026-11-14", "Landlord", -1000.0);
    assert_eq!(balance(&f.0, &f.1, "Bank"), 3000.0);
    answer(&f, "confirm_matches");
    assert_eq!(balance(&f.0, &f.1, "Bank"), 3000.0);
}

/// Two files have the same row. The first one's was moved to the day before the balance's and
/// renamed; the second one's is said to have come later. Nobody is asked, so the day stays.
/// With `typed_first` a typed payment was made one with the first file's row before that.
#[test]
fn joining_by_itself_leaves_the_day_that_the_user_set() {
    for typed_first in [false, true] {
        let (f, bank) = bank();
        balance_on(&f, bank, "Bank", 3000.0, DAY);
        let file = |fee: &str| {
            format!("Date,Description,Reference,Amount\n{DAY},TRF 88,FT-883120,-1000.00\n{fee}")
        };
        if typed_first {
            typed(&f, bank, "2026-11-14", "Landlord", -1000.0);
        }
        import(
            &f.1,
            bank,
            &file("2026-11-01,Fee A,,-1.00\n"),
            json!({ "afterBalance": [] }),
        );
        if typed_first {
            answer(&f, "confirm_matches");
        } else {
            let row = found(&f, json!({ "text": "TRF" }))[0]["id"].clone();
            let set = json!({ "date": "2026-11-14", "name": "Landlord" });
            act(&f, "update_transaction", json!({ "id": row, "set": set }));
        }
        assert_eq!(balance(&f.0, &f.1, "Bank"), 3000.0, "{typed_first}");
        import(
            &f.1,
            bank,
            &file("2026-11-02,Fee B,,-2.00\n"),
            json!({ "afterBalance": [0] }),
        );
        let kept = found(&f, json!({ "text": "Landlord" }));
        assert_eq!(kept[0]["date"], json!("2026-11-14"), "{typed_first}");
        assert_eq!(found(&f, json!({})).len(), 3, "{typed_first}");
        assert_eq!(balance(&f.0, &f.1, "Bank"), 3000.0, "{typed_first}");
    }
}

/// The two other sides of a "near" pair of transfers are one too, with the same rule.
#[test]
fn after_same_the_other_side_keeps_what_was_not_in_its_balance() {
    // "B": the balance of Savings is typed. "T": the typed payment is made a transfer to it,
    // "R": the statement's one is. "L": the same, with a line of a file of Savings.
    let orders = [
        ["B", "T", "R"],
        ["B", "R", "T"],
        ["T", "B", "R"],
        ["R", "B", "T"],
        ["T", "R", "B"],
        ["B", "T", "L"],
        ["B", "L", "T"],
        ["T", "B", "L"],
        ["L", "B", "T"],
        ["T", "L", "B"],
    ];
    let mut wrong = Vec::new();
    for order in orders {
        let line = order.contains(&"L");
        for typed_day in AROUND {
            for row_day in AROUND {
                for row_first in [false, true] {
                    for marked in [false, true] {
                        let at = |s: &str| order.iter().position(|x| *x == s);
                        if marked && !(line && row_day == DAY && at("B") < at("L")) {
                            continue;
                        }
                        let case = format!("{order:?} {typed_day} {row_day} {row_first} {marked}");
                        let (f, bank_) = bank();
                        let savings = save_account(
                            &f.0,
                            &f.1,
                            json!({ "name": "Savings", "type": "savings" }),
                        );
                        let row = || {
                            let text =
                                format!("Date,Description,Amount\n{row_day},TRF 88,-1000.00\n");
                            import(&f.1, bank_, &text, json!({}));
                            found(&f, json!({ "text": "TRF" }))[0]["id"].clone()
                        };
                        let typed_one = || typed(&f, bank_, typed_day, "Move", -1000.0);
                        let (sent, row) = match row_first {
                            true => {
                                let row = row();
                                (typed_one(), row)
                            }
                            false => (typed_one(), row()),
                        };
                        // The other sides of `sent` and `row`: of the day, but not in it.
                        let mut later = [false; 2];
                        let mut balance_typed = false;
                        for step in order {
                            match step {
                                "B" => {
                                    balance_on(&f, savings, "Savings", 500.0, DAY);
                                    balance_typed = true;
                                    later = [false; 2];
                                }
                                "L" => {
                                    let text = format!(
                                        "Date,Description,Amount\n{row_day},IN A,1000.00\n"
                                    );
                                    let mut choices = json!({ "unsignedIs": "in" });
                                    if balance_typed && row_day == DAY {
                                        choices["afterBalance"] =
                                            if marked { json!([0]) } else { json!([]) };
                                    }
                                    import(&f.1, savings, &text, choices);
                                    later[1] = marked;
                                    let other =
                                        found(&f, json!({ "text": "IN A" }))[0]["id"].clone();
                                    act(
                                        &f,
                                        "link_transfer",
                                        json!({ "id": row, "otherId": other }),
                                    );
                                }
                                _ => {
                                    let (i, id, day) = match step {
                                        "T" => (0, &sent, typed_day),
                                        _ => (1, &row, row_day),
                                    };
                                    later[i] = balance_typed && day == DAY;
                                    let args = json!({ "id": id, "accountId": savings });
                                    act(&f, "link_transfer", args);
                                }
                            }
                        }
                        let days = [typed_day, row_day];
                        let counts = |i: usize| days[i] > DAY || (days[i] == DAY && later[i]);
                        // The other side of the payment that stays; of it and a typed copy the
                        // line's day gives way to the typed one.
                        let kept = usize::from(row_first && !line);
                        let counted = counts(0) || counts(1);
                        let expected = 50000 + 100000 * i64::from(counted);
                        let date = match counted && days[kept] <= DAY {
                            true => DAY,
                            false => days[kept],
                        };
                        let before = 50000 + 100000 * (0..2).filter(|i| counts(*i)).count() as i64;
                        assert_eq!(cents(&f, "Savings"), before, "{case}");
                        let open = reviews(&f);
                        let near = open.iter().find(|m| m["reason"] == "near").expect(&case);
                        act(&f, "confirm_matches", json!({ "ids": [near["id"]] }));
                        let both = found(&f, json!({}));
                        assert_eq!(both.len(), 2, "{case}");
                        let there = both
                            .iter()
                            .find(|r| r["account"] == "Savings")
                            .expect(&case);
                        let after = cents(&f, "Savings");
                        if (after, there["date"].as_str()) != (expected, Some(date)) {
                            let got = &there["date"];
                            wrong.push(format!("{case}: {after} {got}, not {expected} {date}"));
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
}
