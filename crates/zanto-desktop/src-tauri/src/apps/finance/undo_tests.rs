//! Undo is tested by comparing every finance table before and after.

use super::super::matching::tests::{act, ledger, reviews, with_balance, Finance, LONG};
use super::super::tests::{app_and_store, balance, import, save_account, BROKEN, NOVEMBER};
use super::*;

/// Every row of every table that undo covers.
fn dump(f: &Finance) -> Vec<String> {
    let mut out = Vec::new();
    f.1.with_conn(|c| {
        for table in TABLES {
            let json = as_json(&columns(c, table)?, "");
            let mut read =
                c.prepare(&format!("SELECT rowid, {json} FROM {table} ORDER BY rowid"))?;
            let rows = read.query_map([], |r| {
                Ok(format!(
                    "{table} {} {}",
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?
                ))
            })?;
            for row in rows {
                out.push(row?);
            }
        }
        Ok(())
    })
    .unwrap();
    out
}

fn last(f: &Finance) -> Value {
    list_changes(&f.1).unwrap()["changes"][0].clone()
}

fn undo_last(f: &Finance) -> Result<Value, String> {
    f.0.action(&f.1, "undo", json!({ "id": last(f)["id"] }))
}

/// Every action, one after the other; each is undone, compared, and done again.
#[test]
fn undo_puts_back_exactly_what_was_there() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let card = save_account(&f.0, &f.1, json!({ "name": "Card", "type": "credit" }));
    let inr = save_account(&f.0, &f.1, json!({ "name": "Mumbai", "currency": "INR" }));
    let held = import(&f.1, bank, BROKEN, json!({}))["statement_id"].clone();
    let rows = f.0.query(&f.1, "statement", json!({ "id": held })).unwrap()["rows"].clone();
    let t = act(
        &f,
        "add_transaction",
        json!({ "amount": 5, "merchant": "Tea", "account": "Bank", "date": "2026-12-03" }),
    )["id"]
        .clone();
    let rule = act(
        &f,
        "save_category_rule",
        json!({ "merchant_contains": "tea", "category": "dining" }),
    )["id"]
        .clone();
    let steps = [
        (
            "add_transaction",
            json!({ "amount": 7, "merchant": "Bus", "account": "New" }),
        ),
        (
            "update_transaction",
            json!({ "id": t, "amount": 9, "category": "dining" }),
        ),
        (
            "categorize_transactions",
            json!({ "ids": [t], "category": "rent" }),
        ),
        (
            "save_account",
            json!({ "id": inr, "name": "Pune", "opening_balance": 3 }),
        ),
        ("delete_account", json!({ "id": inr })),
        ("save_rate", json!({ "from": "INR", "rate": 0.012 })),
        ("save_rate", json!({ "from": "INR", "rate": null })),
        (
            "add_transfer",
            json!({ "amount": 4, "from_account": "Bank", "to_account": "Card", "date": "2026-12-01" }),
        ),
        (
            "save_budgets",
            json!({ "budgets": [{ "category": "dining", "limit": 90 }, { "category": "new", "limit": 9 }] }),
        ),
        (
            "save_budgets",
            json!({ "budgets": [{ "category": "dining", "limit": 80 }] }),
        ),
        (
            "save_goals",
            json!({ "goals": [{ "name": "Trip", "account": "Bank", "target": 10 }] }),
        ),
        (
            "save_goals",
            json!({ "goals": [{ "name": "Trip", "account": "Bank", "target": 20 }] }),
        ),
        ("delete_category_rule", json!({ "id": rule })),
        (
            "save_profile",
            json!({ "currency": "USD", "monthly_income": 10 }),
        ),
        (
            "fix_statement_row",
            json!({ "id": rows[1]["id"], "amount": 4.5 }),
        ),
        (
            "add_statement_row",
            json!({ "id": held, "after": rows[1]["id"], "date": "2026-12-14", "description": "Fee", "amount": 1, "direction": "out" }),
        ),
        (
            "fix_statement_row",
            json!({ "id": rows[0]["id"], "ignored": true }),
        ),
        ("finish_statement", json!({ "id": held, "accept": true })),
        ("use_statement_opening", json!({ "id": held })),
        ("delete_transaction", json!({ "id": t })),
    ];
    for (name, args) in steps {
        let before = dump(&f);
        act(&f, name, args.clone());
        assert_ne!(before, dump(&f), "{name} changed nothing");
        undo_last(&f).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(before, dump(&f), "{name}");
        act(&f, name, args);
    }
    let _ = card;

    // Imports and matches, which touch the most tables.
    let long = with_balance(10000, LONG);
    let card_file = "Date,Description,Reference,Amount\n2026-12-09,Rent by card,,200.00\n2026-12-20,Payment,FT9,-9.99\n";
    for (account, text, choices) in [
        (bank, long.as_str(), json!({})),
        (card, card_file, json!({ "unsigned_is": "out" })),
    ] {
        let before = dump(&f);
        import(&f.1, account, text, choices.clone());
        undo_last(&f).unwrap();
        assert_eq!(before, dump(&f));
        import(&f.1, account, text, choices);
    }
    let mut kinds = Vec::new();
    while let Some(open) = reviews(&f).first() {
        kinds.push(open["kind"].clone());
        for name in ["reject_matches", "confirm_matches"] {
            let before = dump(&f);
            act(&f, name, json!({ "ids": [open["id"]] }));
            undo_last(&f).unwrap();
            assert_eq!(before, dump(&f), "{name}");
        }
        act(&f, "confirm_matches", json!({ "ids": [open["id"]] }));
    }
    assert!(
        kinds.contains(&json!("same")) && kinds.contains(&json!("transfer")),
        "{kinds:?}"
    );
}

#[test]
fn a_later_change_blocks_undo_until_it_is_undone() {
    let f = app_and_store();
    save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let account = last(&f);
    let t = act(
        &f,
        "add_transaction",
        json!({ "amount": 5, "account": "Bank" }),
    )["id"]
        .clone();
    let added = last(&f);
    act(&f, "update_transaction", json!({ "id": t, "amount": 6 }));
    let before = dump(&f);
    for blocked in [&account, &added] {
        assert_eq!(
            f.0.action(&f.1, "undo", json!({ "id": blocked["id"] })),
            Err(CHANGED_SINCE.to_string())
        );
    }
    assert_eq!(before, dump(&f));
    for _ in 0..3 {
        undo_last(&f).unwrap();
    }
    assert_eq!(
        (ledger(&f).len(), &list_changes(&f.1).unwrap()["changes"]),
        (0, &json!([]))
    );
    assert!(f
        .0
        .action(&f.1, "undo", json!({ "id": added["id"] }))
        .is_err());
    // Refused actions and questions leave no entry.
    assert!(f
        .0
        .action(&f.1, "add_transaction", json!({ "amount": "x" }))
        .is_err());
    f.0.query(&f.1, "overview", json!({})).unwrap();
    assert_eq!(list_changes(&f.1).unwrap()["changes"], json!([]));
}

#[test]
fn undoing_an_import_keeps_what_another_statement_also_has() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let first: i64 = LONG[..3].iter().map(|r| r.2).sum();
    import(&f.1, bank, &with_balance(10000, LONG), json!({}));
    let long = last(&f)["id"].clone();
    import(
        &f.1,
        bank,
        &with_balance(10000 + first, &LONG[3..6]),
        json!({}),
    );
    assert_eq!(ledger(&f).len(), 7);

    act(&f, "undo", json!({ "id": long }));
    assert_eq!(ledger(&f).len(), 3);
    // The account now starts where the remaining statement starts.
    let end = 10000 + LONG[..6].iter().map(|r| r.2).sum::<i64>();
    assert_eq!(balance(&f.0, &f.1, "Bank"), end as f64 / 100.0);
    // And the file can be imported again.
    assert_eq!(
        import(&f.1, bank, &with_balance(10000, LONG), json!({}))["already_there"],
        json!(3)
    );
    assert_eq!(ledger(&f).len(), 7);
}

#[test]
fn only_the_latest_operations_are_kept() {
    let f = app_and_store();
    for i in 1..=KEPT + 5 {
        act(&f, "add_transaction", json!({ "amount": i }));
    }
    let count = |table: &str| {
        f.1.with_conn(|c| {
            c.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| {
                r.get::<_, i64>(0)
            })
        })
        .unwrap()
    };
    assert_eq!(count("fin_operations"), KEPT);
    assert!(count("fin_changes") <= 2 * KEPT);
}

#[test]
fn a_large_import_is_undone_quickly() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let rows: Vec<(u32, &str, i64)> = (0..5000).map(|i| (1 + i / 180, "Coffee", -450)).collect();
    let before = dump(&f);
    let started = std::time::Instant::now();
    import(&f.1, bank, &with_balance(9_000_000, &rows), json!({}));
    let imported = started.elapsed();
    undo_last(&f).unwrap();
    eprintln!(
        "5000 rows: imported in {imported:?}, undone in {:?}",
        started.elapsed() - imported
    );
    assert_eq!(before, dump(&f));
}

#[test]
fn the_ai_must_ask_before_risky_changes() {
    let f = app_and_store();
    save_account(&f.0, &f.1, json!({ "name": "Bank", "opening_balance": 5 }));
    let t = act(
        &f,
        "add_transaction",
        json!({ "amount": 5, "merchant": "Tea", "account": "Bank", "date": "2026-12-01" }),
    )["id"]
        .clone();
    let ask = |name: &str, args: Value| f.0.confirmation(&f.1, name, &args);
    assert_eq!(
        ask("delete_transaction", json!({ "id": t })).unwrap(),
        "Delete Tea, 5 USD, 2026-12-01?"
    );
    assert!(ask(
        "categorize_transactions",
        json!({ "ids": [t, 2], "category": "rent" })
    )
    .is_some());
    assert!(ask(
        "add_account",
        json!({ "name": "Bank", "opening_balance": 9 })
    )
    .is_some());
    for zero in [json!(0), json!("0.00")] {
        assert!(ask("set_budget", json!({ "category": "rent", "limit": zero })).is_some());
    }
    assert!(ask(
        "add_account",
        json!({ "name": "Bank", "opening_balance": 5.125, "currency": "BHD" })
    )
    .is_some());
    assert!(ask(
        "add_account",
        json!({ "name": "Bank", "opening_balance": "9.00" })
    )
    .is_some());
    assert!(f
        .0
        .dispatch_tool(&f.1, "confirm_match", json!({ "id": 99 }))
        .unwrap()
        .is_err());
    assert!(ask("undo_last", json!({})).unwrap().contains("Added Tea"));
    for (name, args) in [
        ("add_transaction", json!({ "amount": 5 })),
        (
            "categorize_transactions",
            json!({ "ids": [t], "category": "rent" }),
        ),
        (
            "add_account",
            json!({ "name": "Bank", "opening_balance": 5 }),
        ),
        (
            "add_account",
            json!({ "name": "Other", "opening_balance": 9 }),
        ),
        ("set_budget", json!({ "category": "rent", "limit": 5 })),
    ] {
        assert_eq!(ask(name, args), None, "{name}");
    }
    // What the AI does is in the list too, and its undo gives back the exact totals.
    let before = dump(&f);
    f.0.dispatch_tool(&f.1, "delete_transaction", json!({ "id": t }))
        .unwrap()
        .unwrap();
    assert_eq!(
        (&last(&f)["by"], &last(&f)["label"]),
        (&json!("ai"), &json!("Deleted Tea, 5 USD, 2026-12-01"))
    );
    f.0.dispatch_tool(&f.1, "undo_last", json!({}))
        .unwrap()
        .unwrap();
    assert_eq!(before, dump(&f));
    import(&f.1, 1, NOVEMBER, json!({}));
}
