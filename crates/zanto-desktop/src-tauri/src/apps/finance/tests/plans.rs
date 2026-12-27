use super::*;

#[test]
fn goal_status_savings_and_debt() {
    let goal = |name: &str, kind: &str, account: &str, target| Goal {
        name: name.into(),
        kind: kind.into(),
        account: account.into(),
        currency: "USD".into(),
        target,
        target_date: None,
    };
    let goals = [
        goal("Emergency", "savings", "Savings", 1000000),
        goal("Pay off card", "debt", "Card", 100000),
        goal("No account", "debt", "", 100000),
    ];
    let s = compute_goal_status(
        &goals,
        &HashMap::from([("Savings", 250000), ("Card", -80000)]),
        2,
    );
    assert_eq!(
        (&s[0]["current"], &s[0]["complete"]),
        (&json!(2500.0), &json!(false))
    );
    assert_eq!(s[0]["progress"], 0.25);
    assert_eq!(s[1]["owed"], 800.0);
    assert!((s[1]["progress"].as_f64().unwrap() - 0.2).abs() < 1e-9); // 1 - 800/1000
    assert_eq!(s[2]["complete"], false); // nothing linked, so never "done"
}

#[test]
fn budget_status_flags_overspend_and_pace() {
    let budgets = [Budget {
        category: "dining".into(),
        currency: "USD".into(),
        limit: 20000,
    }];
    let (status, over, _) =
        compute_budget_status(&budgets, &HashMap::from([("dining", 24000)]), 1.0, 2);
    assert_eq!(status[0]["over"], true);
    assert_eq!(over[0]["by"], 40.0);

    let (status, over, _) = compute_budget_status(&budgets, &HashMap::new(), 1.0, 2);
    assert_eq!(status[0]["spent"], 0.0);
    assert!(over.is_empty());

    let (status, over, pace) =
        compute_budget_status(&budgets, &HashMap::from([("dining", 16000)]), 0.6, 2);
    assert!(over.is_empty());
    assert_eq!(pace.len(), 1);
    assert_eq!(status[0]["on_track_to_exceed"], true);
}

#[test]
fn budgets_and_goals_round_trip_shapes() {
    let (app, ds, _dir) = app_and_store();
    app.action(
        &ds,
        "save_budgets",
        json!({ "budgets": [{ "category": "dining", "limit": 200 }] }),
    )
    .unwrap();
    let b = app.query(&ds, "budgets", json!({})).unwrap();
    assert_eq!(b["budgets"][0]["category"], "dining");
    assert_eq!(b["budgets"][0]["limit"], 200.0);

    save_account(
        &app,
        &ds,
        json!({ "name": "Savings", "type": "savings", "opening_balance": 0 }),
    );
    app.action(&ds, "save_goals", json!({ "goals": [{ "name": "Emergency", "kind": "savings", "account": "Savings", "target": 1000 }] })).unwrap();
    let g = app.query(&ds, "goals", json!({})).unwrap();
    assert_eq!(g["goals"][0]["name"], "Emergency");
    assert_eq!(g["goals"][0]["kind"], "savings");
    assert_eq!(g["goals"][0]["account"], "Savings");
    assert_eq!(g["goals"][0]["target"], 1000.0);
}

#[test]
fn failed_saves_keep_the_old_budgets_and_goals() {
    let (app, ds, _dir) = app_and_store();
    app.action(
        &ds,
        "save_budgets",
        json!({ "budgets": [{ "category": "dining", "limit": 200 }] }),
    )
    .unwrap();
    app.action(
        &ds,
        "save_goals",
        json!({ "goals": [{ "name": "A", "target": 5 }] }),
    )
    .unwrap();
    // Make the database itself fail part-way through each save.
    ds.with_conn(|c| {
        c.execute_batch(
            "CREATE TRIGGER b BEFORE INSERT ON fin_budgets WHEN NEW.amount_minor = 666 BEGIN SELECT RAISE(ABORT, 'x'); END;
             CREATE TRIGGER g BEFORE INSERT ON fin_goals WHEN NEW.target_minor = 666 BEGIN SELECT RAISE(ABORT, 'x'); END;",
        )
    })
    .unwrap();
    assert!(app.action(&ds, "save_budgets", json!({ "budgets": [{ "category": "rent", "limit": 1 }, { "category": "other", "limit": 6.66 }] })).is_err());
    assert!(app
        .action(
            &ds,
            "save_goals",
            json!({ "goals": [{ "name": "B", "target": 1 }, { "name": "C", "target": 6.66 }] })
        )
        .is_err());
    let budgets = app.query(&ds, "budgets", json!({})).unwrap();
    assert_eq!(
        budgets["budgets"],
        json!([{ "category": "dining", "currency": "USD", "limit": 200.0 }])
    );
    let goals = app.query(&ds, "goals", json!({})).unwrap();
    assert_eq!(goals["goals"].as_array().unwrap().len(), 1);
    assert_eq!(goals["goals"][0]["name"], "A");
}
