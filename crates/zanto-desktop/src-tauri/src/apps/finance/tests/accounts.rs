use super::*;

#[test]
fn account_balances_with_transfer() {
    let accounts = [account("Checking", 100000), account("Card", 0)];
    let txns = [
        Txn {
            account: "Card".into(),
            ..txn(TxnKind::Expense, 5000, "2026-06-01")
        },
        Txn {
            to: Some(Arrival {
                account: "Card".into(),
                amount: 20000,
                currency: "USD".into(),
                date: "2026-06-01".into(),
            }),
            ..txn(TxnKind::Transfer, 20000, "2026-06-01")
        },
        txn(TxnKind::Income, 50000, "2026-06-01"),
    ];
    let b = compute_balances(&accounts, &txns);
    assert_eq!(b["Checking"], 130000); // 1000 + 500 income − 200 transfer out
    assert_eq!(b["Card"], 15000); // 0 − 50 expense + 200 transfer in
}

#[test]
fn currencies_are_never_added_together() {
    let (app, ds, _dir) = app_and_store();
    save_account(
        &app,
        &ds,
        json!({ "name": "Dubai", "currency": "aed", "opening_balance": 1000 }),
    );
    save_account(
        &app,
        &ds,
        json!({ "name": "Kuwait", "currency": "KWD", "opening_balance": 1.5 }),
    );
    let m = today_month();
    app.action(&ds, "add_transaction", json!({ "amount": 100, "account": "Dubai", "category": "dining", "date": format!("{m}-01") })).unwrap();
    app.action(&ds, "add_transaction", json!({ "amount": 0.125, "account": "Kuwait", "category": "dining", "date": format!("{m}-01") })).unwrap();
    app.action(
        &ds,
        "save_budgets",
        json!({ "budgets": [{ "category": "dining", "limit": 500 }] }),
    )
    .unwrap();
    app.action(
        &ds,
        "save_budgets",
        json!({ "currency": "KWD", "budgets": [{ "category": "dining", "limit": 2 }] }),
    )
    .unwrap();
    app.action(
        &ds,
        "save_goals",
        json!({ "goals": [{ "name": "Trip", "account": "Kuwait", "target": 10 }] }),
    )
    .unwrap();

    let aed = app.query(&ds, "overview", json!({})).unwrap(); // the first account's currency
    assert_eq!(aed["currency"], "AED");
    assert_eq!(aed["currencies"], json!(["AED", "KWD"]));
    assert_eq!(
        (&aed["spent"], &aed["net_worth"]),
        (&json!(100.0), &json!(900.0))
    );
    assert_eq!(aed["budget_status"][0]["limit"], 500.0);
    assert_eq!(aed["goal_status"], json!([]));

    let kwd = app
        .query(&ds, "overview", json!({ "currency": "KWD" }))
        .unwrap();
    assert_eq!(
        (&kwd["spent"], &kwd["net_worth"]),
        (&json!(0.125), &json!(1.375))
    );
    assert_eq!(kwd["budget_status"][0]["limit"], 2.0);
    assert_eq!(kwd["goal_status"][0]["current"], 1.375);

    let month = app
        .query(&ds, "monthly_summary", json!({ "currency": "KWD" }))
        .unwrap();
    assert_eq!(
        (&month["total"], &month["currency"]),
        (&json!(0.125), &json!("KWD"))
    );

    assert!(app
        .action(
            &ds,
            "add_transfer",
            json!({ "amount": 5, "from_account": "Dubai", "to_account": "Kuwait" })
        )
        .is_err());
}

#[test]
fn accounts_are_saved_one_at_a_time_by_id() {
    let (app, ds, _dir) = app_and_store();
    let bank = save_account(
        &app,
        &ds,
        json!({ "name": "Bank", "type": "checking", "opening_balance": 1000 }),
    );
    let card = save_account(
        &app,
        &ds,
        json!({ "name": "Card", "type": "credit", "opening_balance": -650 }),
    );
    app.action(
        &ds,
        "add_transaction",
        json!({ "amount": 100, "account": "Bank" }),
    )
    .unwrap();

    // Renaming keeps the transactions, the opening balance, and leaves no copy behind.
    save_account(&app, &ds, json!({ "id": bank, "name": "Main bank" }));
    let list = app.query(&ds, "accounts", json!({})).unwrap()["accounts"].clone();
    assert_eq!(list.as_array().unwrap().len(), 2);
    let main = find(&list, "id", bank);
    assert_eq!(
        (&main["name"], &main["type"]),
        (&json!("Main bank"), &json!("checking"))
    );
    assert_eq!(
        (&main["opening_balance"], &main["balance"]),
        (&json!(1000.0), &json!(900.0))
    );
    assert_eq!(find(&list, "id", card)["opening_balance"], -650.0);

    // The AI changes an account by name; a balance it leaves out is kept, 0 is not.
    app.dispatch_tool(
        &ds,
        "add_account",
        json!({ "name": "Main bank", "type": "savings" }),
    )
    .unwrap()
    .unwrap();
    let list = app.query(&ds, "accounts", json!({})).unwrap()["accounts"].clone();
    assert_eq!(find(&list, "id", bank)["opening_balance"], 1000.0);
    app.dispatch_tool(
        &ds,
        "add_account",
        json!({ "name": "Main bank", "opening_balance": 0 }),
    )
    .unwrap()
    .unwrap();
    let list = app.query(&ds, "accounts", json!({})).unwrap()["accounts"].clone();
    assert_eq!(find(&list, "id", bank)["opening_balance"], 0.0);
    assert_eq!(find(&list, "id", bank)["type"], "savings");

    let refused = |action: &str, args: Value| {
        assert!(
            app.action(&ds, action, args.clone()).is_err(),
            "{action} {args}"
        )
    };
    refused("save_account", json!({ "id": card, "name": "Main bank" })); // name taken
    refused("save_account", json!({ "id": 999, "name": "X" }));
    refused("save_account", json!({ "id": bank, "currency": "AED" })); // has transactions
    refused("save_account", json!({ "id": card, "currency": "AED" })); // -650 of what?
    refused("delete_account", json!({ "id": bank })); // has transactions
    save_account(
        &app,
        &ds,
        json!({ "id": card, "name": "Card", "currency": "AED", "opening_balance": -2400 }),
    );
    app.action(&ds, "delete_account", json!({ "id": card }))
        .unwrap();
    assert_eq!(
        app.query(&ds, "accounts", json!({})).unwrap()["accounts"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}
