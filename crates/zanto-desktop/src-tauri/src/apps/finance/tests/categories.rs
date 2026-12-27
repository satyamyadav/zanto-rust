use super::*;

#[test]
fn resolve_category_prefers_profile_then_rules_then_uncategorized() {
    let cats = vec!["dining".to_string(), "transport".to_string()];
    let rules = vec![json!({ "merchant_contains": "starbucks", "category": "dining" })];
    // requested category in the profile (case-insensitive) → profile casing
    assert_eq!(
        resolve_category_pure("x", Some("Dining"), &cats, &rules),
        "dining"
    );
    // merchant matches a rule
    assert_eq!(
        resolve_category_pure("STARBUCKS #5", None, &cats, &rules),
        "dining"
    );
    // requested not in profile + no rule → uncategorized
    assert_eq!(
        resolve_category_pure("Acme", Some("foobar"), &cats, &rules),
        "uncategorized"
    );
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
