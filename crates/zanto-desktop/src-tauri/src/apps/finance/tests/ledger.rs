use super::*;

#[test]
fn add_transaction_returns_legacy_shape_and_categorizes() {
    let (app, ds, _dir) = app_and_store();
    let out = app
        .action(&ds, "add_transaction", json!({ "amount": 42.5, "merchant": "DMart", "category": "groceries", "date": "2026-06-10" }))
        .unwrap();
    assert_eq!(out["status"], "added");
    let rec = &out["record"];
    assert_eq!(rec["type"], "expense");
    assert_eq!(rec["amount"], 42.5);
    assert_eq!(rec["category"], "groceries");
    assert_eq!(rec["merchant"], "DMart");
    assert_eq!(rec["account"], "Cash");

    // An unknown category falls back to uncategorized.
    let out2 = app
        .action(
            &ds,
            "add_transaction",
            json!({ "amount": 5, "category": "zzz-unknown" }),
        )
        .unwrap();
    assert_eq!(out2["record"]["category"], "uncategorized");
}

#[test]
fn query_transactions_filters_by_category_and_month() {
    let (app, ds, _dir) = app_and_store();
    app.action(
        &ds,
        "add_transaction",
        json!({ "amount": 10, "category": "groceries", "date": "2026-06-01" }),
    )
    .unwrap();
    app.action(
        &ds,
        "add_transaction",
        json!({ "amount": 20, "category": "dining", "date": "2026-06-02" }),
    )
    .unwrap();
    app.action(
        &ds,
        "add_transaction",
        json!({ "amount": 30, "category": "groceries", "date": "2026-05-15" }),
    )
    .unwrap();

    let by_cat = app
        .query(&ds, "list_transactions", json!({ "category": "groceries" }))
        .unwrap();
    assert_eq!(by_cat["rows"].as_array().unwrap().len(), 2);

    let by_month = app
        .query(&ds, "list_transactions", json!({ "month": "2026-06" }))
        .unwrap();
    assert_eq!(by_month["rows"].as_array().unwrap().len(), 2);
    // Rows carry an id for edit/delete.
    assert!(by_month["rows"][0]["id"].is_i64());
}

#[test]
fn update_and_delete_transaction_round_trip() {
    let (app, ds, _dir) = app_and_store();
    let added = app
        .action(
            &ds,
            "add_transaction",
            json!({ "amount": 10, "category": "dining" }),
        )
        .unwrap();
    let id = added["id"].as_i64().unwrap();

    let upd = app
        .action(
            &ds,
            "update_transaction",
            json!({ "id": id, "amount": 99, "type": "income" }),
        )
        .unwrap();
    assert_eq!(upd["status"], "updated");
    assert_eq!(upd["record"]["amount"], 99.0);
    assert_eq!(upd["record"]["type"], "income");

    let del = app
        .action(&ds, "delete_transaction", json!({ "id": id }))
        .unwrap();
    assert_eq!(del["status"], "deleted");
    let rows = app.query(&ds, "list_transactions", json!({})).unwrap();
    assert!(rows["rows"].as_array().unwrap().is_empty());
}

#[test]
fn add_transfer_neutral_to_balance_moves_between_accounts() {
    let (app, ds, _dir) = app_and_store();
    save_account(
        &app,
        &ds,
        json!({ "name": "Checking", "type": "checking", "opening_balance": 1000 }),
    );
    save_account(
        &app,
        &ds,
        json!({ "name": "Card", "type": "card", "opening_balance": 0 }),
    );
    let out = app
        .action(
            &ds,
            "add_transfer",
            json!({ "amount": 200, "from_account": "Checking", "to_account": "Card" }),
        )
        .unwrap();
    assert_eq!(out["status"], "added");
    assert_eq!(out["record"]["type"], "transfer");

    let ov = app.query(&ds, "overview", json!({})).unwrap();
    let accts = ov["accounts"].as_array().unwrap();
    let bal = |n: &str| {
        accts.iter().find(|a| a["name"] == n).unwrap()["balance"]
            .as_f64()
            .unwrap()
    };
    assert_eq!(bal("Checking"), 800.0);
    assert_eq!(bal("Card"), 200.0);
    assert_eq!(ov["net_worth"], 1000.0); // transfer nets to zero
}

#[test]
fn categorize_reports_resolved_not_requested_category() {
    // Regression: agent_categorize returned the REQUESTED category and counted every
    // row as updated, even when an unknown category silently fell back to uncategorized.
    let (app, ds, _dir) = app_and_store();
    let m = today_month();
    app.dispatch_tool(
        &ds,
        "add_account",
        json!({ "name": "Checking", "type": "checking", "opening_balance": 0 }),
    )
    .unwrap()
    .unwrap();
    let added = app.dispatch_tool(&ds, "add_transaction", json!({ "amount": 5, "merchant": "X", "account": "Checking", "date": format!("{m}-10") })).unwrap().unwrap();
    let id = match added {
        AppResult::Data(v) => v["id"].as_i64(),
        _ => None,
    }
    .unwrap();

    // A bogus category with no matching rule resolves to "uncategorized".
    let res = match app
        .dispatch_tool(
            &ds,
            "categorize_transactions",
            json!({ "ids": [id], "category": "not_a_real_category" }),
        )
        .unwrap()
        .unwrap()
    {
        AppResult::Data(v) => v,
        _ => panic!("expected data"),
    };
    assert_eq!(
        res["updated"], 0,
        "no row actually landed in the bogus category"
    );
    let list = app.query(&ds, "list_transactions", json!({})).unwrap();
    let row = list["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap();
    assert_eq!(
        row["category"], "uncategorized",
        "row stays uncategorized, not falsely reported"
    );
}

#[test]
fn transfer_rows_carry_namespaced_id() {
    // Regression: transfers (separate AUTOINCREMENT table) surfaced in the txn list
    // with a bare numeric id that could collide with a fin_transactions id; the UI
    // could then update/delete the wrong row. Transfer ids are now strings ("tr:N").
    let (app, ds, _dir) = app_and_store();
    save_account(
        &app,
        &ds,
        json!({ "name": "Checking", "type": "checking", "opening_balance": 1000 }),
    );
    save_account(
        &app,
        &ds,
        json!({ "name": "Card", "type": "credit", "opening_balance": 0 }),
    );
    app.action(
        &ds,
        "add_transfer",
        json!({ "amount": 200, "from_account": "Checking", "to_account": "Card" }),
    )
    .unwrap();
    let list = app.query(&ds, "list_transactions", json!({})).unwrap();
    let transfer = list["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["type"] == "transfer")
        .unwrap();
    assert!(
        transfer["id"].is_string(),
        "transfer id must be a namespaced string, not a bare integer"
    );
    assert!(transfer["id"].as_str().unwrap().starts_with("tr:"));
    // And a transaction keeps its integer id (editable).
    assert!(list["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["type"] != "transfer")
        .all(|r| r["id"].is_i64()));
}

#[test]
fn bad_amounts_and_dates_are_refused_on_every_path() {
    let (app, ds, _dir) = app_and_store();
    let id = app
        .action(&ds, "add_transaction", json!({ "amount": 5 }))
        .unwrap()["id"]
        .clone();
    for (action, args) in [
        ("add_transaction", json!({ "amount": "abc" })),
        ("add_transaction", json!({ "amount": 0 })),
        ("add_transaction", json!({})),
        ("add_transaction", json!({ "amount": 1.005 })),
        (
            "add_transaction",
            json!({ "amount": 5, "date": "01/12/2026" }),
        ),
        ("update_transaction", json!({ "id": id, "amount": "abc" })),
        (
            "update_transaction",
            json!({ "id": id, "date": "2026-02-30" }),
        ),
        (
            "add_transfer",
            json!({ "amount": "x", "from_account": "Cash", "to_account": "B" }),
        ),
        (
            "save_account",
            json!({ "name": "B", "opening_balance": "abc" }),
        ),
        (
            "save_account",
            json!({ "name": "B", "currency": "dollars" }),
        ),
        (
            "save_goals",
            json!({ "goals": [{ "name": "G", "target": "abc" }] }),
        ),
        (
            "save_budgets",
            json!({ "budgets": [{ "category": "dining", "limit": "abc" }] }),
        ),
        ("save_budgets", json!({})),
        (
            "save_profile",
            json!({ "currency": "USD", "monthly_income": "abc" }),
        ),
    ] {
        assert!(
            app.action(&ds, action, args.clone()).is_err(),
            "{action} accepted {args}"
        );
    }
    let rows = app.query(&ds, "list_transactions", json!({})).unwrap();
    assert_eq!(rows["rows"].as_array().unwrap().len(), 1);
    assert_eq!(rows["rows"][0]["amount"], 5.0);
    let accounts = app.query(&ds, "accounts", json!({})).unwrap();
    assert_eq!(
        accounts["accounts"].as_array().unwrap().len(),
        1,
        "a refused entry must not leave an account behind"
    );
}

#[test]
fn sums_are_exact() {
    let (app, ds, _dir) = app_and_store();
    for _ in 0..10 {
        app.action(&ds, "add_transaction", json!({ "amount": 0.1 }))
            .unwrap();
    }
    let ov = app.query(&ds, "overview", json!({})).unwrap();
    assert_eq!(ov["spent"], 1.0); // 0.9999999999999999 with floats
    assert_eq!(ov["net_worth"], -1.0);
}
