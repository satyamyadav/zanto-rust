use super::*;

#[test]
fn the_longest_rule_wins_and_of_equal_ones_the_oldest() {
    let (_, ds, _dir) = app_and_store();
    open(&ds).unwrap();
    let find = |name: &str| {
        ds.with_conn(|c| Ok(by_rule(&load_rules(c, "/ws")?, name)))
            .unwrap()
    };
    ds.with_conn(|c| {
        c.execute_batch(
            "INSERT INTO fin_category_rules (id, workspace, merchant_contains, category_id) VALUES
               (1, '/ws', 'amz', 1), (2, '/ws', 'amz video', 2), (3, '/ws', 'xyz', 3), (4, '/ws', 'caf\u{e9}', 4)",
        )
    })
    .unwrap();
    assert_eq!(find("AMZ Market"), Some((1, "rule")));
    assert_eq!(
        find("AMZ 0312 VIDEO"),
        Some((2, "rule")),
        "in the normal form"
    );
    assert_eq!(find("xyz amz"), Some((1, "rule")), "equal length");
    assert_eq!(find("CAF\u{c9} Nord"), Some((4, "rule")));
    assert_eq!(find("Acme"), None);
}

#[test]
fn the_normal_form_of_a_shop() {
    for (name, form) in [
        ("NETFLIX 0312", "netflix"),
        ("Netflix  03DEC", "netflix"),
        ("NETFLIX 12/03/2026 #4433", "netflix"),
        ("AMZ*Prime 12 March", "amz prime"),
        ("May Flowers", "may flowers"),
        ("7-11", "7-11"),
        ("4711 #2", "4711 #2"),
        ("Joe's Caf\u{c9}", "joe's caf\u{e9}"),
    ] {
        assert_eq!(shop(name), form, "{name}");
    }
}

#[test]
fn a_rule_changes_older_payments_but_never_the_users_choice() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let [a, b, c, d] = ["KIOSK 1", "Kiosk 2", "KIOSK*3 NORTH", "Kiosk 4"]
        .map(|n| typed(&f, bank, "2026-11-01", n, -5.0));
    let category = |id: &Value| {
        let t = find(&json!(found(&f, json!({}))), "id", id.clone());
        (
            t["category"].as_str().map(String::from),
            t["categoryBy"].as_str().map(String::from),
        )
    };
    let by = |category: &str, by: &str| (Some(category.to_string()), Some(by.to_string()));
    act(
        &f,
        "set_category",
        json!({ "ids": [d], "category": "Gifts" }),
    );
    // "Always for this shop?": the two others that nobody has categorized.
    let answer = act(&f, "set_category", json!({ "ids": [a], "category": "Fun" }));
    assert_eq!(
        answer["offer"],
        json!({ "shop": "kiosk", "name": "KIOSK 1", "more": 2 })
    );
    let rule = json!({ "contains": " Kiosk ", "category": "Fun", "alsoOlder": false });
    let id = act(&f, "save_rule", rule)["id"].clone();
    assert_eq!(category(&b), (None, None));

    // The longer one wins, and the same text again replaces the category.
    act(
        &f,
        "save_rule",
        json!({ "contains": "kiosk north", "category": "Travel", "alsoOlder": true }),
    );
    let again = act(
        &f,
        "save_rule",
        json!({ "contains": "kiosk", "category": "Fees", "alsoOlder": true }),
    );
    assert_eq!((&again["id"], &again["older"]), (&id, &json!(1)));
    assert_eq!(
        [category(&a), category(&b)],
        [by("Fun", "user"), by("Fees", "rule")]
    );
    assert_eq!(
        [category(&c), category(&d)],
        [by("Travel", "rule"), by("Gifts", "user")]
    );
    // No offer if a rule does it already.
    let answer = act(
        &f,
        "set_category",
        json!({ "ids": [b], "category": "Fees" }),
    );
    assert_eq!(answer["offer"], Value::Null);

    let rules = ask(&f, "rules", json!({}))["rules"].clone();
    assert_eq!(
        rules[0],
        json!({ "id": id, "contains": "kiosk", "category": "Fees", "count": 4 })
    );
    let clash =
        json!({ "id": id, "contains": "kiosk north", "category": "Fun", "alsoOlder": false });
    assert_eq!(
        refused(&f, "save_rule", clash),
        "There is already a rule for \"kiosk north\"."
    );
    let empty = json!({ "contains": " ", "category": "Fun", "alsoOlder": false });
    assert_eq!(refused(&f, "save_rule", empty), "Type a part of the name.");
}

#[test]
fn several_payments_get_a_category_at_once() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let card = save_account(&f.0, &f.1, json!({ "name": "Card", "type": "credit" }));
    let [a, b, c] = ["Tea", "Bus", "Move"].map(|n| typed(&f, bank, "2026-11-01", n, -5.0));
    act(&f, "link_transfer", json!({ "id": c, "accountId": card }));
    let answer = act(
        &f,
        "set_category",
        json!({ "ids": [a, b, c, 99], "category": "Fun" }),
    );
    assert_eq!(
        (&answer["count"], &answer["offer"]),
        (&json!(2), &Value::Null),
        "no transfer, two shops"
    );
    assert_eq!(found(&f, json!({ "categories": ["Fun"] })).len(), 2);
    act(
        &f,
        "set_category",
        json!({ "ids": [a, b], "category": null }),
    );
    assert_eq!(found(&f, json!({ "categories": ["Fun"] })).len(), 0);
}

#[test]
fn categories_are_renamed_merged_and_deleted() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let list = || ask(&f, "categories", json!({}))["categories"].clone();
    let id = |name: &str| find(&list(), "name", name)["id"].clone();
    let [a, b] = ["Tea", "Bus"].map(|n| typed(&f, bank, "2026-11-01", n, -5.0));
    act(
        &f,
        "set_category",
        json!({ "ids": [a, b], "category": "Fun" }),
    );
    act(
        &f,
        "save_rule",
        json!({ "contains": "tea", "category": "Fun", "alsoOlder": false }),
    );
    for (category, limit) in [("Fun", 10), ("Travel", 20)] {
        act(
            &f,
            "save_budget",
            json!({ "category": category, "currency": "USD", "limit": limit }),
        );
    }
    act(
        &f,
        "save_category",
        json!({ "id": id("Fun"), "name": "Joy" }),
    );
    let joy = find(&list(), "name", "Joy");
    assert_eq!(
        (&joy["count"], &joy["budgets"], &joy["rules"]),
        (&json!(2), &json!(1), &json!(1))
    );
    let clash = json!({ "id": joy["id"], "name": "TRAVEL" });
    assert_eq!(
        refused(&f, "save_category", clash),
        "There is already a category \"TRAVEL\"."
    );

    let merge = |into: &str| json!({ "id": joy["id"], "intoId": id(into) });
    let same_type = "Only two categories of the same type can be merged.";
    assert_eq!(refused(&f, "merge_category", merge("Salary")), same_type);
    assert_eq!(refused(&f, "merge_category", merge("Joy")), same_type);
    act(&f, "merge_category", merge("Travel"));
    let travel = find(&list(), "name", "Travel");
    assert_eq!(
        (&travel["count"], &travel["budgets"], &travel["rules"]),
        (&json!(2), &json!(1), &json!(1))
    );
    let budgets = ask(&f, "budgets", json!({ "month": "2026-11" }))["budgets"].clone();
    assert_eq!(
        (budgets.as_array().unwrap().len(), &budgets[0]["limit"]),
        (1, &json!(20.0))
    );

    act(&f, "delete_category", json!({ "id": travel["id"] }));
    assert_eq!(found(&f, json!({ "categories": [null] })).len(), 2);
    assert_eq!(ask(&f, "rules", json!({}))["rules"], json!([]));
    assert_eq!(
        ask(&f, "budgets", json!({ "month": "2026-11" }))["budgets"],
        json!([])
    );
}

/// They still point at the category, so it couldn't go.
#[test]
fn a_category_of_a_deleted_payment_can_go() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    import(&f.1, bank, NOVEMBER, json!({}));
    let t = found(&f, json!({ "text": "netflix" }))[0]["id"].clone();
    act(&f, "set_category", json!({ "ids": [t], "category": "Fun" }));
    act(&f, "delete_transactions", json!({ "ids": [t] }));
    let fun = find(
        &ask(&f, "categories", json!({}))["categories"],
        "name",
        "Fun",
    );
    assert_eq!(fun["count"], 0);
    act(&f, "delete_category", json!({ "id": fun["id"] }));
}

#[test]
fn shops_without_a_category_come_with_the_largest_total_first() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let euro = save_account(&f.0, &f.1, json!({ "name": "Euro", "currency": "EUR" }));
    typed(&f, bank, "2026-11-01", "TEA 1", -5.0);
    typed(&f, euro, "2026-11-02", "Tea 2", 6.0);
    typed(&f, bank, "2026-11-03", "Bus", -7.0);
    let lent = typed(&f, bank, "2026-11-03", "Lent", -100.0);
    act(
        &f,
        "set_excluded",
        json!({ "ids": [lent], "value": "other" }),
    );
    let tea = json!({ "shop": "tea", "name": "Tea 2", "count": 2, "sums": [
        { "currency": "USD", "in": 0.0, "out": 5.0 }, { "currency": "EUR", "in": 6.0, "out": 0.0 }] });
    let bus = json!({ "shop": "bus", "name": "Bus", "count": 1, "sums": [{ "currency": "USD", "in": 0.0, "out": 7.0 }] });
    assert_eq!(ask(&f, "rules", json!({}))["shops"], json!([bus, tea]));
}
