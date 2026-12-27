use super::*;

fn ids(rows: &[Value]) -> Vec<i64> {
    rows.iter().map(|r| r["id"].as_i64().unwrap()).collect()
}

fn one(f: &Finance, id: &Value) -> Value {
    find(&json!(found(f, json!({}))), "id", id.clone())
}

/// Two accounts, and a payment of each kind: (id, kind).
fn some_of_all() -> (Finance, Vec<(i64, &'static str)>) {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let card = save_account(&f.0, &f.1, json!({ "name": "Card", "type": "credit" }));
    let cash = save_account(&f.0, &f.1, json!({ "name": "Cash", "type": "cash" }));
    let add = |account: i64, day: u32, name: &str, amount: f64, category: Value| {
        let direction = if amount < 0.0 { "out" } else { "in" };
        let date = format!("2026-11-{day:02}");
        let row = json!({ "accountId": account, "direction": direction, "name": name, "amount": amount.abs(), "date": date, "category": category });
        act(&f, "add_transaction", row)["id"].as_i64().unwrap()
    };
    let none = Value::Null;
    let mut out = vec![
        (add(bank, 1, "Pay", 1000.0, json!("Salary")), "income"),
        (add(bank, 2, "Gift", 50.0, none.clone()), "income"),
        (
            add(bank, 3, "Shoes back", 30.0, json!("Shopping")),
            "refund",
        ),
        (add(bank, 4, "Shoes", -80.0, json!("Shopping")), "expense"),
        (add(card, 5, "Shoes back", 12.5, none.clone()), "refund"),
        (
            add(card, 6, "PAYMENT RECEIVED", 200.0, none.clone()),
            "payment",
        ),
        (
            add(card, 7, "AUTOPAY REVERSAL", 9.0, none.clone()),
            "refund",
        ),
        (
            add(card, 8, "Autopay thanks", 11.0, json!("Shopping")),
            "refund",
        ),
        (
            add(card, 9, "Cashback", 3.0, json!("Other income")),
            "income",
        ),
    ];
    let sent = add(bank, 10, "To cash", -40.0, none.clone());
    act(
        &f,
        "link_transfer",
        json!({ "id": sent, "accountId": cash }),
    );
    out.push((sent, "transfer"));
    let lent = add(bank, 11, "Abroad", -70.0, none);
    act(&f, "link_transfer", json!({ "id": lent, "outside": true }));
    out.push((lent, "transfer"));
    (f, out)
}

#[test]
fn what_a_payment_counts_as() {
    let (f, rows) = some_of_all();
    for (id, kind) in &rows {
        assert_eq!(
            one(&f, &json!(id))["kind"],
            *kind,
            "{}",
            one(&f, &json!(id))
        );
    }
    let count = |counts: &str| ids(&found(&f, json!({ "counts": counts }))).len();
    assert_eq!(
        (count("income"), count("spending"), count("both")),
        (3, 5, 8)
    );

    // A rule or a file can't turn a card payment into a refund, only the user.
    let payment = json!(rows[5].0);
    act(
        &f,
        "save_rule",
        json!({ "contains": "payment", "category": "Shopping", "alsoOlder": true }),
    );
    assert_eq!(one(&f, &payment)["category"], Value::Null);
    f.1.with_conn(|c| {
        c.execute(
            "UPDATE fin_transactions SET category_id = 1, category_by = 'rule' WHERE id = ?1",
            [rows[5].0],
        )
    })
    .unwrap();
    assert_eq!(one(&f, &payment)["kind"], "payment");
    act(
        &f,
        "set_category",
        json!({ "ids": [payment], "category": "Shopping" }),
    );
    assert_eq!(one(&f, &payment)["kind"], "refund");

    // "Don't count this" leaves only the balance.
    let before = worth(&f, "USD");
    act(
        &f,
        "set_excluded",
        json!({ "ids": [rows[3].0], "value": "other" }),
    );
    assert_eq!(
        (count("spending"), worth(&f, "USD")),
        (5, before),
        "one more, one less"
    );
    assert_eq!(
        ids(&found(&f, json!({ "excluded": true }))),
        [rows[10].0, rows[3].0]
    );
}

#[test]
fn every_part_of_a_filter() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let yen = save_account(&f.0, &f.1, json!({ "name": "Yen", "currency": "JPY" }));
    let a = typed(&f, bank, "2026-11-01", "GRÜNER MARKT 0312", -12.5);
    let b = typed(&f, bank, "2026-11-01", "Tea", 1250.0);
    let c = typed(&f, yen, "2026-11-02", "Tea 100%", -1250.0);
    act(
        &f,
        "update_transaction",
        json!({ "id": b, "set": { "note": "Für Oma" } }),
    );
    act(
        &f,
        "set_category",
        json!({ "ids": [a], "category": "groceries" }),
    );
    let hits = |filter: Value| json!(ids(&found(&f, filter)));
    assert_eq!(
        hits(json!({})),
        json!([c, b, a]),
        "newest first, then the larger id"
    );
    for (filter, want) in [
        (json!({ "text": "grüner markt" }), json!([a])),
        (json!({ "text": " FÜR " }), json!([b])),
        (json!({ "text": "12.50" }), json!([a])),
        (json!({ "text": "1,250" }), json!([c, b])),
        (json!({ "text": "100%" }), json!([c])),
        (json!({ "text": "_" }), json!([])),
        (json!({ "from": "2026-11-02" }), json!([c])),
        (json!({ "to": "2026-11-01" }), json!([b, a])),
        (json!({ "accountIds": [yen] }), json!([c])),
        (json!({ "accountIds": [] }), json!([])),
        (json!({ "categories": ["Groceries"] }), json!([a])),
        (json!({ "categories": [null] }), json!([c, b])),
        (
            json!({ "categories": [null, "Groceries"] }),
            json!([c, b, a]),
        ),
        (json!({ "kind": "in" }), json!([b])),
        (json!({ "kind": "out" }), json!([c, a])),
        (json!({ "kind": "transfer" }), json!([])),
        (json!({ "min": 12.5, "max": 1249.99 }), json!([a])),
        (json!({ "max": 12.5 }), json!([a])),
        (json!({ "text": "-12.50" }), json!([a])),
        (json!({ "min": 1250 }), json!([c, b])),
        (json!({ "currency": "JPY", "text": "tea" }), json!([c])),
        (json!({ "excluded": false, "counts": "income" }), json!([b])),
    ] {
        assert_eq!(hits(filter.clone()), want, "{filter}");
    }
    let part = |offset, limit| {
        ask(
            &f,
            "transactions",
            json!({ "filter": {}, "offset": offset, "limit": limit }),
        )
    };
    let page = part(1, 1);
    assert_eq!(
        (json!(ids(page["rows"].as_array().unwrap())), &page["total"]),
        (json!([b]), &json!(3))
    );
    assert_eq!(
        page["sums"],
        json!([{ "currency": "USD", "in": 1250.0, "out": 12.5 }, { "currency": "JPY", "in": 0.0, "out": 1250.0 }])
    );
    for bad in [
        json!({ "from": "1.11.2026" }),
        json!({ "kind": "both" }),
        json!({ "colour": 1 }),
    ] {
        let args = json!({ "filter": bad, "offset": 0, "limit": 1 });
        assert!(f.0.query(&f.1, "transactions", args).is_err());
    }
}

#[test]
fn a_payment_is_added_and_changed() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let other = save_account(&f.0, &f.1, json!({ "name": "Other" }));
    let euro = save_account(&f.0, &f.1, json!({ "name": "Euro", "currency": "EUR" }));
    act(
        &f,
        "save_rule",
        json!({ "contains": "tea", "category": "Fun", "alsoOlder": false }),
    );
    let id = typed(&f, bank, "2026-11-01", "Tea", -5.0);
    let t = one(&f, &id);
    assert_eq!(
        (&t["category"], &t["categoryBy"], &t["edited"]),
        (&json!("Fun"), &json!("rule"), &json!(false))
    );
    let set = |fields: Value| act(&f, "update_transaction", json!({ "id": id, "set": fields }));
    assert_eq!(
        set(json!({ "name": "Tea", "amount": 5 }))["change"],
        Value::Null,
        "nothing is different"
    );
    set(json!({ "category": null }));
    let t = one(&f, &id);
    assert_eq!(
        (&t["category"], &t["categoryBy"], &t["edited"]),
        (&Value::Null, &Value::Null, &json!(false))
    );
    set(
        json!({ "accountId": other, "direction": "in", "name": "Milk", "amount": 7.25, "date": "2026-11-02", "note": "n", "category": "home" }),
    );
    let t = one(&f, &id);
    assert_eq!(
        [
            &t["account"],
            &t["direction"],
            &t["name"],
            &t["amount"],
            &t["date"],
            &t["note"],
            &t["category"],
            &t["categoryBy"],
            &t["edited"]
        ],
        [
            &json!("Other"),
            &json!("in"),
            &json!("Milk"),
            &json!(7.25),
            &json!("2026-11-02"),
            &json!("n"),
            &json!("Home"),
            &json!("user"),
            &json!(true)
        ]
    );
    let refuse =
        |fields: Value| refused(&f, "update_transaction", json!({ "id": id, "set": fields }));
    assert_eq!(
        refuse(json!({ "accountId": euro })),
        "That account has another currency."
    );
    assert_eq!(
        refuse(json!({ "name": "x", "category": "Nope" })),
        "There is no category \"Nope\"."
    );
    assert_eq!(one(&f, &id), t, "all or nothing");

    let row = |key: &str, value: Value| {
        let mut row = json!({ "accountId": bank, "direction": "out", "name": "X", "amount": 1, "date": "2026-11-01" });
        row[key] = value;
        row
    };
    for (key, bad) in [
        ("amount", json!(0)),
        ("amount", json!("abc")),
        ("amount", json!(1.005)),
        ("amount", Value::Null),
        ("date", json!("01/12/2026")),
        ("date", json!("2026-02-30")),
        ("date", Value::Null),
        ("direction", json!("up")),
        ("direction", Value::Null),
        ("accountId", json!(99)),
        ("accountId", Value::Null),
        ("category", json!("Nope")),
    ] {
        refused(&f, "add_transaction", row(key, bad.clone()));
    }
    assert_eq!(
        (
            row_count(&f.0, &f.1),
            ask(&f, "accounts", json!({}))["accounts"]
                .as_array()
                .unwrap()
                .len()
        ),
        (1, 3)
    );
}

#[test]
fn the_three_ways_to_a_transfer_and_back() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let save = save_account(&f.0, &f.1, json!({ "name": "Savings" }));
    let euro = save_account(&f.0, &f.1, json!({ "name": "Euro", "currency": "EUR" }));
    let out = typed(&f, bank, "2026-11-01", "Move", -50.0);
    let less = typed(&f, save, "2026-11-20", "Move", 49.0);
    let same = typed(&f, save, "2026-11-20", "Arrived", 50.0);
    let link = |args: Value| refused(&f, "link_transfer", args);
    assert_eq!(
        link(json!({ "id": out, "otherId": less })),
        "Both sides must have the same amount."
    );
    assert_eq!(
        link(json!({ "id": out, "otherId": out })),
        "A transfer needs money out of one account and into another."
    );
    assert_eq!(
        link(json!({ "id": out, "accountId": euro })),
        "The accounts have different currencies. How much arrived?"
    );
    assert_eq!(
        row_count(&f.0, &f.1),
        3,
        "a refused one leaves no other side"
    );

    act(&f, "link_transfer", json!({ "id": out, "otherId": same }));
    assert_eq!(
        one(&f, &out)["transfer"],
        json!({ "otherId": same, "otherAccount": "Savings", "otherAmount": 50.0, "otherCurrency": "USD" })
    );
    for fields in [
        json!({ "amount": 5 }),
        json!({ "accountId": save }),
        json!({ "direction": "in" }),
    ] {
        assert_eq!(
            refused(
                &f,
                "update_transaction",
                json!({ "id": out, "set": fields })
            ),
            "Unlink the transfer first."
        );
    }
    act(
        &f,
        "update_transaction",
        json!({ "id": out, "set": { "amount": 50, "date": "2026-11-20", "name": "Moved" } }),
    );

    // Unlinked it stays so, also when a new rate or payment makes zanto look again.
    act(&f, "unlink_transfer", json!({ "id": same }));
    assert_eq!(
        (
            one(&f, &out)["kind"].clone(),
            one(&f, &same)["kind"].clone()
        ),
        (json!("expense"), json!("income"))
    );
    act(&f, "save_rate", json!({ "from": "EUR", "rate": 1.1 }));
    act(
        &f,
        "update_transaction",
        json!({ "id": out, "set": { "name": "Again" } }),
    );
    assert_eq!(reviews(&f).len(), 0);
    assert_eq!(one(&f, &out).get("transfer"), None);
    assert_eq!(
        refused(&f, "unlink_transfer", json!({ "id": out })),
        "This payment isn't a transfer."
    );

    act(
        &f,
        "link_transfer",
        json!({ "id": out, "accountId": euro, "otherAmount": 45.5 }),
    );
    assert_eq!(worth(&f, "EUR"), 45.5);
    assert_eq!(
        act(&f, "delete_transactions", json!({ "ids": [out] }))["count"],
        2,
        "both sides"
    );
    assert_eq!((row_count(&f.0, &f.1), worth(&f, "EUR")), (2, 0.0));

    act(&f, "link_transfer", json!({ "id": less, "outside": true }));
    assert_eq!(
        (
            one(&f, &less)["kind"].clone(),
            one(&f, &less)["excluded"].clone()
        ),
        (json!("transfer"), json!("transfer"))
    );
    act(&f, "unlink_transfer", json!({ "id": less }));
    assert_eq!(one(&f, &less)["kind"], "income");
}

#[test]
fn a_deleted_payment_never_comes_back() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    import(&f.1, bank, NOVEMBER, json!({}));
    let netflix = found(&f, json!({ "text": "netflix" }))[0]["id"].clone();
    act(&f, "delete_transactions", json!({ "ids": [netflix] }));
    // Nowhere: not in a list, a total, a balance, or a count.
    assert_eq!((row_count(&f.0, &f.1), worth(&f, "USD")), (1, 150.0));
    assert_eq!(found(&f, json!({ "statementId": 1 })).len(), 1);
    assert_eq!(
        ask(&f, "overview", json!({ "month": "2026-11" }))["spent"],
        0.0
    );
    assert_eq!(
        act(&f, "delete_transactions", json!({ "ids": [netflix] }))["count"],
        0
    );

    // Not a side of a transfer, nor the same as a typed one.
    let card = save_account(&f.0, &f.1, json!({ "name": "Card", "type": "credit" }));
    let typed_one = typed(&f, bank, "2026-11-13", "Netflix", -10.0);
    typed(&f, card, "2026-11-13", "Payment", 10.0);
    assert_eq!(
        reviews(&f).iter().filter(|m| m["kind"] == "same").count(),
        0
    );
    act(&f, "delete_transactions", json!({ "ids": [typed_one] }));
    assert_eq!(reviews(&f).len(), 0);
    // Another file has it too.
    let r = import(&f.1, bank, &NOVEMBER.replace("Pay,", "Pay ,"), json!({}));
    assert_eq!(
        (&r["already_there"], &r["to_review"]),
        (&json!(2), &json!(0))
    );
    assert_eq!(found(&f, json!({ "text": "netflix" })), Vec::<Value>::new());
}

#[test]
fn deleting_answers_the_open_question_as_not_the_same() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let tea = typed(&f, bank, "2026-11-13", "Films", -10.0);
    import(&f.1, bank, NOVEMBER, json!({}));
    let open = reviews(&f);
    assert_eq!(open.len(), 1);
    let imported = open[0]["second"]["id"].clone();
    act(&f, "delete_transactions", json!({ "ids": [imported] }));
    assert_eq!(reviews(&f).len(), 0);
    assert_eq!(
        refused(&f, "confirm_matches", json!({ "ids": [open[0]["id"]] })),
        "this was already decided"
    );
    assert_eq!(one(&f, &tea)["name"], "Films", "the other one stays");
}

/// A typed payment that was matched with a file is deleted, then a later file has it too.
#[test]
fn a_deleted_typed_payment_with_a_statement_row_stays_deleted() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let tea = typed(&f, bank, "2026-11-13", "Films", -10.0);
    import(&f.1, bank, NOVEMBER, json!({}));
    act(
        &f,
        "confirm_matches",
        json!({ "ids": [reviews(&f)[0]["id"]] }),
    );
    assert_eq!(
        act(&f, "delete_transactions", json!({ "ids": [tea] }))["count"],
        1
    );
    import(&f.1, bank, &NOVEMBER.replace("Pay,", "Pay ,"), json!({}));
    assert_eq!((row_count(&f.0, &f.1), reviews(&f).len()), (1, 0));
}

#[test]
fn an_edited_payment_is_not_doubled_by_a_later_file() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    import(&f.1, bank, NOVEMBER, json!({}));
    let netflix = found(&f, json!({ "text": "netflix" }))[0]["id"].clone();
    let set = json!({ "name": "Films", "amount": 11, "date": "2026-10-01" });
    act(
        &f,
        "update_transaction",
        json!({ "id": netflix, "set": set }),
    );
    let r = import(&f.1, bank, &NOVEMBER.replace("Pay,", "Pay ,"), json!({}));
    assert_eq!(r["already_there"], 2);
    let t = one(&f, &netflix);
    assert_eq!(
        (
            row_count(&f.0, &f.1),
            &t["name"],
            &t["amount"],
            &t["edited"]
        ),
        (2, &json!("Films"), &json!(11.0), &json!(true))
    );

    // An open question about the row of the file doesn't vanish with a changed date.
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    typed(&f, bank, "2026-11-14", "Films", -10.0);
    import(&f.1, bank, NOVEMBER, json!({}));
    let second = reviews(&f)[0]["second"]["id"].clone();
    act(
        &f,
        "update_transaction",
        json!({ "id": second, "set": { "date": "2026-10-01" } }),
    );
    assert_eq!(reviews(&f).len(), 1);
}

#[test]
fn a_corrected_misread_row_is_not_doubled_by_a_later_file() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let id = import(&f.1, bank, BROKEN, json!({}))["statement_id"].clone();
    let rows = ask(&f, "statement", json!({ "id": id }))["rows"].clone();
    act(
        &f,
        "fix_statement_row",
        json!({ "id": rows[1]["id"], "amount": 4.5 }),
    );
    act(&f, "finish_statement", json!({ "id": id, "accept": false }));
    let right = BROKEN.replace("4.00", "4.50");
    assert_eq!(import(&f.1, bank, &right, json!({}))["already_there"], 2);
    assert_eq!(row_count(&f.0, &f.1), 2);
}

#[test]
fn merging_keeps_what_the_user_typed() {
    for typed_first in [true, false] {
        let f = app_and_store();
        let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
        act(
            &f,
            "save_rule",
            json!({ "contains": "netflix", "category": "Fees", "alsoOlder": false }),
        );
        let add = || {
            let row = json!({ "accountId": bank, "direction": "out", "name": "Films", "amount": 10, "date": "2026-11-13", "category": "Fun", "note": "mine" });
            let id = act(&f, "add_transaction", row)["id"].clone();
            act(&f, "set_excluded", json!({ "ids": [id], "value": "other" }));
        };
        if typed_first {
            add();
        }
        import(&f.1, bank, NOVEMBER, json!({}));
        if !typed_first {
            add();
        }
        act(
            &f,
            "confirm_matches",
            json!({ "ids": [reviews(&f)[0]["id"]] }),
        );
        let kept = found(&f, json!({ "from": "2026-11-13", "to": "2026-11-13" }));
        assert_eq!(kept.len(), 1);
        let kept = &kept[0];
        assert_eq!(
            [
                &kept["category"],
                &kept["categoryBy"],
                &kept["note"],
                &kept["excluded"],
                &kept["source"]
            ],
            [
                &json!("Fun"),
                &json!("user"),
                &json!("mine"),
                &json!("other"),
                &json!("manual")
            ],
            "typed first: {typed_first}"
        );
        assert!(kept["statement"].is_object());
    }
}

/// Read the way a spreadsheet does: quotes, doubled quotes, line breaks inside.
fn read_csv(text: &str) -> Vec<Vec<String>> {
    let (mut rows, mut row, mut cell, mut quoted) = (Vec::new(), Vec::new(), String::new(), false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => cell.extend(chars.next()),
            '"' => quoted = !quoted,
            ',' if !quoted => row.push(std::mem::take(&mut cell)),
            '\r' if !quoted => {}
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            c => cell.push(c),
        }
    }
    rows
}

#[test]
fn a_csv_has_exactly_the_filtered_rows_and_runs_nothing() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "-Bank" }));
    let names = [
        "=1+1",
        "@SUM(A1)",
        "+4",
        " =2",
        "-x",
        "\tx",
        "a \"b\", c\nd",
        "Müller 日本",
        "plain - 5",
    ];
    for name in names {
        typed(&f, bank, "2026-11-01", name, -1234.5);
    }
    // Names are trimmed on the way in, so write these as a file could.
    f.1.with_conn(|c| {
        c.execute(
            "UPDATE fin_transactions SET merchant = ' =2', notes = '=n' WHERE id = 4",
            [],
        )
    })
    .unwrap();
    f.1.with_conn(|c| {
        c.execute(
            "UPDATE fin_transactions SET merchant = char(9) || 'x' WHERE id = 6",
            [],
        )
    })
    .unwrap();
    typed(&f, bank, "2026-12-01", "Not in the filter", -1.0);
    let (file, csv) = export(&f.1, &json!({ "to": "2026-11-30" })).unwrap();
    assert_eq!(file, format!("zanto-payments-{}.csv", today()));
    assert!(csv.starts_with('\u{feff}'));
    let rows = read_csv(csv.trim_start_matches('\u{feff}'));
    assert_eq!(
        rows[0],
        ["date", "name", "amount", "currency", "account", "category", "note", "kind"]
    );
    let got: Vec<&str> = rows[1..].iter().rev().map(|r| r[1].as_str()).collect();
    assert_eq!(
        got,
        [
            "'=1+1",
            "'@SUM(A1)",
            "'+4",
            "' =2",
            "'-x",
            "'\tx",
            "a \"b\", c\nd",
            "Müller 日本",
            "plain - 5"
        ]
    );
    assert_eq!(
        rows[6],
        [
            "2026-11-01",
            "' =2",
            "-1234.50",
            "USD",
            "'-Bank",
            "",
            "'=n",
            "expense"
        ]
    );
    assert_eq!(plain_amount(5, 3), "0.005");
    assert_eq!(plain_amount(5, 0), "5");
    assert!(export(&f.1, &json!({ "from": "x" })).is_err());
}

#[test]
fn sums_are_exact() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    for _ in 0..10 {
        typed(&f, bank, &today(), "", -0.1);
    }
    let ov = ask(&f, "overview", json!({}));
    assert_eq!((&ov["spent"], worth(&f, "USD")), (&json!(1.0), -1.0)); // 0.9999999999999999 with floats
}

#[test]
fn an_amount_with_three_decimals_is_found() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank", "currency": "KWD" }));
    let row = json!({ "accountId": bank, "direction": "out", "name": "Tea", "amount": 1.234, "date": "2026-11-01" });
    act(&f, "add_transaction", row);
    for text in ["1.234", "1,234", "-1.234"] {
        assert_eq!(found(&f, json!({ "text": text })).len(), 1, "{text}");
    }
}

#[test]
fn a_transfer_is_never_also_not_counted() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let cash = save_account(&f.0, &f.1, json!({ "name": "Cash", "type": "cash" }));
    let sent = typed(&f, bank, "2026-11-01", "Move", -5.0);
    let not_counted = json!({ "ids": [sent], "value": "other" });
    act(&f, "set_excluded", not_counted.clone());
    act(
        &f,
        "link_transfer",
        json!({ "id": sent, "accountId": cash }),
    );
    assert_eq!(one(&f, &sent)["excluded"], Value::Null);
    assert_eq!(act(&f, "set_excluded", not_counted)["count"], 0);
    assert_eq!(one(&f, &sent)["excluded"], Value::Null);
}

#[test]
fn arguments_of_the_wrong_type_are_refused() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let id = typed(&f, bank, "2026-11-01", "Tea", -5.0);
    act(
        &f,
        "set_category",
        json!({ "ids": [id], "category": "Fun" }),
    );
    let before = one(&f, &id);
    for (key, action, args) in [
        (
            "category",
            "set_category",
            json!({ "ids": [id], "category": 5 }),
        ),
        (
            "category",
            "update_transaction",
            json!({ "id": id, "set": { "category": 5 } }),
        ),
        (
            "accountId",
            "update_transaction",
            json!({ "id": id, "set": { "accountId": "x" } }),
        ),
        ("set", "update_transaction", json!({ "id": id, "set": "x" })),
        ("value", "set_excluded", json!({ "ids": [id], "value": 3 })),
        (
            "id",
            "save_account",
            json!({ "id": "x", "name": "New", "type": "cash", "currency": "USD" }),
        ),
        (
            "alsoOlder",
            "save_rule",
            json!({ "contains": "tea", "category": "Home", "alsoOlder": "yes" }),
        ),
        (
            "monthlyIncome",
            "save_money_settings",
            json!({ "monthlyIncome": "5" }),
        ),
    ] {
        assert_eq!(
            refused(&f, action, args),
            format!("`{key}` has the wrong type.")
        );
    }
    assert!(f.0.query(&f.1, "overview", json!({ "month": 5 })).is_err());
    assert_eq!(one(&f, &id), before);
}
