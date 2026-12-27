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
fn category_rules_resolve_on_add() {
    let (app, ds, _dir) = app_and_store();
    app.action(
        &ds,
        "save_category_rule",
        json!({ "merchant_contains": "starbucks", "category": "dining" }),
    )
    .unwrap();
    let rules = app.query(&ds, "category_rules", json!({})).unwrap();
    assert_eq!(rules["rules"][0]["merchant_contains"], "starbucks");
    assert_eq!(rules["rules"][0]["category"], "dining");

    // A txn at STARBUCKS with no category → rule applies.
    let out = app
        .action(
            &ds,
            "add_transaction",
            json!({ "amount": 6, "merchant": "STARBUCKS #5" }),
        )
        .unwrap();
    assert_eq!(out["record"]["category"], "dining");
}
