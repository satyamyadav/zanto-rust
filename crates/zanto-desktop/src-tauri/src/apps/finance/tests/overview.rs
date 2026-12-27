use super::*;

#[test]
fn trends_builds_per_category_expense_series() {
    let months = vec!["2026-05".to_string(), "2026-06".to_string()];
    let txns = [
        txn(TxnKind::Expense, 1000, "2026-05-10"),
        txn(TxnKind::Expense, 2000, "2026-06-10"),
        txn(TxnKind::Income, 100000, "2026-06-01"),
    ];
    let t = compute_trends_data(&txns, &months, 2);
    assert_eq!(
        t["categories"],
        json!([{ "category": "dining", "data": [10.0, 20.0] }])
    ); // income excluded
}

#[test]
fn detect_recurring_finds_monthly_charge() {
    let charge = |merchant: &str, date: &str| Txn {
        merchant: merchant.into(),
        ..txn(TxnKind::Expense, 999, date)
    };
    let charges = [
        charge("Netflix", "2026-04-03"),
        charge("Netflix", "2026-05-03"),
        charge("netflix", "2026-06-03"),
        charge("Coffee", "2026-06-01"),
    ];
    // Still listed when one charge is missing, gone after two.
    assert_eq!(detect_recurring(&charges, "2026-08-12", 2).len(), 1);
    assert!(detect_recurring(&charges, "2026-08-13", 2).is_empty());
    let items = detect_recurring(&charges, "2026-06-10", 2);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["merchant"], "Netflix");
    assert_eq!(items[0]["amount"], 9.99);
    assert_eq!(items[0]["count"], 3);
    assert_eq!(items[0]["last_date"], "2026-06-03");
}

#[test]
fn forecast_projects_from_run_rate() {
    let txns = [
        txn(TxnKind::Expense, 100000, "2026-03-15"),
        txn(TxnKind::Expense, 100000, "2026-04-15"),
        txn(TxnKind::Expense, 100000, "2026-05-15"),
        txn(TxnKind::Expense, 30000, "2026-06-10"),
    ];
    let prev = vec![
        "2026-03".to_string(),
        "2026-04".to_string(),
        "2026-05".to_string(),
    ];
    let f = compute_forecast_data(&txns, 500000, "2026-06", &prev, 2);
    assert_eq!(f["avg_monthly_expense"], 1000.0);
    assert_eq!(f["expected_expense"], 1000.0); // max(300, 1000)
    assert_eq!(f["projected_net_worth"], 4300.0); // 5000 + 0 − (1000−300)
}

#[test]
fn full_round_trip_overview_categorized() {
    let (app, ds, _dir) = app_and_store();
    // save_profile → save_account → add_transaction → overview.
    app.action(
        &ds,
        "save_profile",
        json!({ "currency": "GBP", "monthly_income": 3000, "categories": ["groceries", "rent"] }),
    )
    .unwrap();
    save_account(
        &app,
        &ds,
        json!({ "name": "Checking", "type": "checking", "opening_balance": 1000 }),
    );

    let m = today_month();
    app.action(&ds, "add_transaction", json!({ "type": "income", "amount": 3000, "account": "Checking", "date": format!("{m}-01") })).unwrap();
    app.action(&ds, "add_transaction", json!({ "amount": 200, "category": "groceries", "account": "Checking", "date": format!("{m}-05") })).unwrap();
    app.action(&ds, "add_transaction", json!({ "amount": 800, "category": "rent", "account": "Checking", "date": format!("{m}-03") })).unwrap();

    let ov = app.query(&ds, "overview", json!({})).unwrap();
    assert_eq!(ov["empty"], false);
    assert_eq!(ov["income"], 3000.0);
    assert_eq!(ov["month_total"], 1000.0); // 200 + 800
    assert_eq!(ov["net_cash_flow"], 2000.0);
    assert_eq!(ov["balance"], 2000.0); // 3000 income − 1000 expense
    assert_eq!(ov["net_worth"], 3000.0); // opening 1000 + 3000 − 1000

    // Top categories reflect the typed→legacy reconstruction.
    let top = ov["top_categories"].as_array().unwrap();
    let rent = top.iter().find(|c| c["category"] == "rent").unwrap();
    assert_eq!(rent["total"], 800.0);
    let groc = top.iter().find(|c| c["category"] == "groceries").unwrap();
    assert_eq!(groc["total"], 200.0);

    // monthly_summary agrees.
    let ms = app
        .query(&ds, "monthly_summary", json!({ "month": m }))
        .unwrap();
    assert_eq!(ms["total"], 1000.0);
    assert_eq!(ms["income"], 3000.0);
}

#[test]
fn overview_emits_financev1_fields() {
    let (app, ds, _dir) = app_and_store();
    let m = today_month();
    app.action(
        &ds,
        "save_profile",
        json!({ "currency": "AED", "monthly_income": 3000 }),
    )
    .unwrap();
    save_account(
        &app,
        &ds,
        json!({ "name": "Checking", "type": "checking", "opening_balance": 0 }),
    );
    app.action(&ds, "add_transaction", json!({ "type": "income", "amount": 3000, "account": "Checking", "date": format!("{m}-01") })).unwrap();
    app.action(&ds, "add_transaction", json!({ "amount": 200, "category": "groceries", "account": "Checking", "date": format!("{m}-05") })).unwrap();

    let ov = app.query(&ds, "overview", json!({})).unwrap();
    // The additive FinanceV1 fields exist with the right shapes.
    assert_eq!(ov["currency"], "AED");
    assert_eq!(ov["spent"], 200.0);
    assert_eq!(ov["net"], 2800.0); // 3000 − 200
    assert!(ov["safe_to_spend"].as_f64().unwrap() >= 0.0);
    assert!(
        ov["monthly"].as_array().unwrap().len() == 6,
        "6-month cashflow series"
    );
    // each monthly entry has income/spend/savings
    let last = ov["monthly"].as_array().unwrap().last().unwrap();
    assert!(
        last.get("income").is_some()
            && last.get("spend").is_some()
            && last.get("savings").is_some()
    );
    assert!(ov["trend_months"].as_array().unwrap().len() == 6);
    assert!(ov["category_breakdown"].is_array());
    assert!(ov["subscriptions"].is_array());
}

#[test]
fn an_earlier_month_changes_only_what_belongs_to_that_month() {
    let (app, ds, _dir) = app_and_store();
    save_account(&app, &ds, json!({ "name": "Bank", "opening_balance": 100 }));
    let months = last_n_months(&today_month(), 8);
    let (old, now) = (&months[0], &months[7]);
    let add = |kind: &str, amount: i64, category: &str, month: &str| {
        app.action(&ds, "add_transaction", json!({ "type": kind, "amount": amount, "category": category, "merchant": "x", "account": "Bank", "date": format!("{month}-01") })).unwrap();
    };
    add("income", 1000, "income", now);
    add("expense", 200, "dining", now);
    add("income", 500, "income", old);
    add("expense", 90, "rent", old);
    app.action(&ds, "save_budgets", json!({ "budgets": [{ "category": "rent", "limit": 80 }, { "category": "dining", "limit": 300 }] })).unwrap();

    let today = app.query(&ds, "overview", json!({})).unwrap();
    let past = app.query(&ds, "overview", json!({ "month": old })).unwrap();
    assert_eq!(
        (&today["spent"], &today["income"], &today["is_this_month"]),
        (&json!(200.0), &json!(1000.0), &json!(true))
    );
    assert_eq!(
        (&past["spent"], &past["income"], &past["is_this_month"]),
        (&json!(90.0), &json!(500.0), &json!(false))
    );
    assert_eq!(today["safe_to_spend"], json!(620.0)); // 1000 - 200 - 80 - 100
    for same in [
        "safe_to_spend",
        "net_worth",
        "projected_net_worth",
        "month_choices",
        "goal_status",
    ] {
        assert_eq!(past[same], today[same], "{same}");
    }
    assert_eq!(past["month_choices"], json!([now, old]));
    assert_eq!(past["monthly"][5]["spend"], json!(90.0));
    assert_eq!(past["over_budget"].as_array().unwrap().len(), 1);
    assert_eq!(past["pace_warnings"], json!([]));
    for bad in ["2026-13", "june", "2026-1"] {
        assert!(
            app.query(&ds, "overview", json!({ "month": bad })).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn overview_subscriptions_populated_from_recurring() {
    // Regression: compute_overview read `.get("recurring")` but compute_recurring
    // returns `{items:[...]}`, so subscriptions were ALWAYS empty on the real backend.
    let (app, ds, _dir) = app_and_store();
    save_account(
        &app,
        &ds,
        json!({ "name": "Checking", "type": "checking", "opening_balance": 0 }),
    );
    // ≥3 charges across ≥3 consecutive months with a ~monthly (25–35d) gap → recurring.
    for month in last_n_months(&today_month(), 3) {
        let date = format!("{month}-01");
        app.action(
            &ds,
            "add_transaction",
            json!({ "amount": 9.99, "merchant": "Netflix", "account": "Checking", "date": date }),
        )
        .unwrap();
    }
    let ov = app.query(&ds, "overview", json!({})).unwrap();
    let subs = ov["subscriptions"].as_array().unwrap();
    assert!(
        subs.iter().any(|s| s["merchant"] == "Netflix"),
        "subscriptions must surface the detected recurring charge (was always [] before the key fix)"
    );
}
