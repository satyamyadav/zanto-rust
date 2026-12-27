//! Undo is tested by comparing every finance table before and after.

use super::super::matching::tests::{act, found, ledger, reviews, with_balance, Finance, LONG};
use super::super::tests::{app_and_store, balance, import, save_account, typed, BROKEN, NOVEMBER};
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

fn all(f: &Finance) -> Value {
    f.0.query(&f.1, "changes", json!({})).unwrap()["changes"].take()
}

fn last(f: &Finance) -> Value {
    all(f)[0].clone()
}

fn undo_last(f: &Finance) -> Result<Value, String> {
    f.0.action(&f.1, "undo", json!({ "ids": [last(f)["id"]] }))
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
    let on = "2026-12-03";
    let t = typed(&f, bank, on, "Tea", -5.0);
    let more = typed(&f, bank, on, "Tea house", -6.0);
    let sent = typed(&f, bank, "2026-10-01", "Sent", -4.0);
    typed(&f, card, "2026-12-08", "Landlord", -200.0);
    let id = |args: Value, name: &str| act(&f, name, args)["id"].clone();
    let tea = json!({ "contains": "tea", "category": "Fun", "alsoOlder": false });
    let rule = id(tea, "save_rule");
    let extra = id(
        json!({ "name": "Extra", "type": "expense" }),
        "save_category",
    );
    let old = id(json!({ "name": "Old", "type": "expense" }), "save_category");
    let new = typed(&f, bank, on, "New", -1.0);
    act(
        &f,
        "save_budget",
        json!({ "category": "Extra", "currency": "USD", "limit": 9 }),
    );
    act(
        &f,
        "set_category",
        json!({ "ids": [new], "category": "Extra" }),
    );
    let budget =
        f.0.query(&f.1, "budgets", json!({ "month": "2026-12" }))
            .unwrap()["budgets"][0]["id"]
            .clone();
    let goal = json!({ "name": "Trip", "kind": "savings", "accountId": bank, "target": 10, "targetDate": null });
    let goal = id(goal, "save_goal");
    let pune = json!({ "id": inr, "name": "Pune", "type": "savings", "currency": "INR", "balance": { "amount": 3, "date": on } });
    let steps = [
        (
            "add_transaction",
            json!({ "accountId": bank, "direction": "out", "name": "Bus", "amount": 7, "date": on }),
        ),
        (
            "update_transaction",
            json!({ "id": t, "set": { "amount": 9, "category": "Fun" } }),
        ),
        (
            "set_category",
            json!({ "ids": [t, more], "category": "Home" }),
        ),
        ("set_excluded", json!({ "ids": [t], "value": "other" })),
        ("link_transfer", json!({ "id": sent, "accountId": card })),
        ("unlink_transfer", json!({ "id": sent })),
        ("save_account", pune),
        ("close_account", json!({ "id": inr })),
        ("reopen_account", json!({ "id": inr })),
        ("delete_account", json!({ "id": inr })),
        ("save_rate", json!({ "from": "INR", "rate": 0.012 })),
        ("save_rate", json!({ "from": "INR", "rate": null })),
        (
            "save_budget",
            json!({ "category": "Fun", "currency": "USD", "limit": 90 }),
        ),
        (
            "save_budget",
            json!({ "category": "Fun", "currency": "USD", "limit": 80 }),
        ),
        ("delete_budget", json!({ "id": budget })),
        (
            "save_goal",
            json!({ "id": goal, "name": "Trip", "kind": "savings", "accountId": bank, "target": 20, "targetDate": on }),
        ),
        ("delete_goal", json!({ "id": goal })),
        (
            "save_rule",
            json!({ "contains": "bus", "category": "Transport", "alsoOlder": true }),
        ),
        ("delete_rule", json!({ "id": rule })),
        ("save_category", json!({ "id": extra, "name": "Extras" })),
        ("merge_category", json!({ "id": extra, "intoId": old })),
        ("delete_category", json!({ "id": old })),
        (
            "save_money_settings",
            json!({ "currency": "USD", "monthlyIncome": 10 }),
        ),
        ("save_money_settings", json!({ "currency": "EUR" })),
        ("dismiss", json!({ "kind": "bill", "key": t.to_string() })),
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
        ("mark_checked", json!({ "id": held })),
        ("delete_transactions", json!({ "ids": [t, more] })),
        ("remove_statement", json!({ "id": held })),
    ];
    for (name, args) in steps {
        let before = dump(&f);
        act(&f, name, args.clone());
        assert_ne!(before, dump(&f), "{name} changed nothing");
        undo_last(&f).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(before, dump(&f), "{name}");
        act(&f, name, args);
    }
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
fn later_changes_that_are_in_the_way_are_named_and_undone_together() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let account = last(&f)["id"].clone();
    let tea = typed(&f, bank, "2026-12-03", "Tea", -5.0);
    let added = last(&f)["id"].clone();
    save_account(&f.0, &f.1, json!({ "name": "Other" }));
    act(
        &f,
        "update_transaction",
        json!({ "id": tea, "set": { "amount": 6 } }),
    );
    let changed = last(&f)["id"].clone();
    let undo = |ids: Value| f.0.action(&f.1, "undo", json!({ "ids": ids })).unwrap();
    let before = dump(&f);
    // The other account has nothing to do with it.
    for (id, blocked) in [
        (&added, json!([changed])),
        (&account, json!([changed, added])),
    ] {
        let answer = undo(json!([id]));
        let ids = answer["blockedBy"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].clone());
        assert_eq!(ids.collect::<Vec<_>>(), *blocked.as_array().unwrap());
    }
    assert_eq!(before, dump(&f), "nothing was undone");
    assert_eq!(
        undo(json!([account, changed, added]))["blockedBy"],
        json!([])
    );
    assert_eq!(
        (ledger(&f).len(), all(&f).as_array().unwrap().len()),
        (0, 1)
    );
    for gone in [json!([added]), json!([])] {
        assert!(f.0.action(&f.1, "undo", json!({ "ids": gone })).is_err());
    }
    // Refused actions, those that change nothing, and questions leave no entry.
    assert!(f.0.action(&f.1, "delete_goal", json!({ "id": 7 })).is_err());
    let nothing = act(&f, "delete_transactions", json!({ "ids": [tea] }));
    assert_eq!(nothing, json!({ "count": 0, "change": null }));
    f.0.query(&f.1, "overview", json!({})).unwrap();
    assert_eq!(all(&f).as_array().unwrap().len(), 1);
}

#[test]
fn a_name_that_is_used_again_blocks_undo_too() {
    let f = app_and_store();
    let first = act(
        &f,
        "save_category",
        json!({ "name": "Pets", "type": "expense" }),
    );
    act(&f, "delete_category", json!({ "id": first["id"] }));
    let deleted = last(&f)["id"].clone();
    let again = act(
        &f,
        "save_category",
        json!({ "name": "Pets", "type": "expense" }),
    );
    let answer = act(&f, "undo", json!({ "ids": [deleted] }));
    assert_eq!(answer["blockedBy"][0]["id"], again["change"]);
    let both = act(&f, "undo", json!({ "ids": [deleted, again["change"]] }));
    assert_eq!(both, json!({ "change": null, "blockedBy": [] }));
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

    act(&f, "undo", json!({ "ids": [long] }));
    assert_eq!(ledger(&f).len(), 3);
    // The account now starts where the remaining statement starts.
    let end = 10000 + LONG[..6].iter().map(|r| r.2).sum::<i64>();
    assert_eq!(balance(&f.0, &f.1, "Bank"), end as f64 / 100.0);
    // Without the second file nothing has them any more. A change since then is in the way.
    let second = all(&f)[0]["id"].clone();
    let one = found(&f, json!({}))[0]["id"].clone();
    let note = json!({ "id": one, "set": { "note": "mine" } });
    let note = act(&f, "update_transaction", note)["change"].clone();
    let blocked = act(&f, "undo", json!({ "ids": [second] }));
    assert_eq!(blocked["blockedBy"][0]["id"], note);
    assert_eq!(ledger(&f).len(), 3);
    act(&f, "undo", json!({ "ids": [note] }));
    act(&f, "undo", json!({ "ids": [second] }));
    assert_eq!((ledger(&f).len(), balance(&f.0, &f.1, "Bank")), (0, 0.0));
    import(
        &f.1,
        bank,
        &with_balance(10000 + first, &LONG[3..6]),
        json!({}),
    );
    // And the file can be imported again.
    assert_eq!(
        import(&f.1, bank, &with_balance(10000, LONG), json!({}))["already_there"],
        json!(3)
    );
    assert_eq!(ledger(&f).len(), 7);
}

#[test]
fn undoing_a_change_brings_its_question_back() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let films = typed(&f, bank, "2026-11-14", "Films", -10.0);
    import(&f.1, bank, NOVEMBER, json!({}));
    let open = reviews(&f);
    assert_eq!(open.len(), 1);
    let note = json!({ "id": films, "set": { "note": "with Ann" } });
    act(&f, "update_transaction", note);
    undo_last(&f).unwrap();
    assert_eq!(reviews(&f), open);

    // But not if one of the two was deleted since.
    let note = json!({ "id": films, "set": { "note": "with Ann" } });
    let note = act(&f, "update_transaction", note)["change"].clone();
    act(
        &f,
        "delete_transactions",
        json!({ "ids": [open[0]["second"]["id"]] }),
    );
    let undone = act(&f, "undo", json!({ "ids": [note] }));
    assert_eq!(undone["blockedBy"], json!([]));
    assert_eq!(reviews(&f).len(), 0);
}

#[test]
fn no_payment_stays_without_a_statement_after_its_import_was_undone() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let same = "Date,Description,Amount\n2026-11-14,Films,-10.00\n";
    import(&f.1, bank, NOVEMBER, json!({}));
    let november = last(&f)["id"].clone();
    import(&f.1, bank, same, json!({}));
    act(
        &f,
        "confirm_matches",
        json!({ "ids": [reviews(&f)[0]["id"]] }),
    );
    let undone = act(&f, "undo", json!({ "ids": [november] }));
    assert_eq!(undone["blockedBy"], json!([]));
    assert_eq!(ledger(&f).len(), 1, "the other file has it too");
    undo_last(&f).unwrap();
    let left = found(&f, json!({}));
    assert_eq!((left.len(), &left[0]["name"]), (1, &json!("Films")));
}

#[test]
fn a_match_can_t_be_undone_after_its_payment_was_deleted() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let films = typed(&f, bank, "2026-11-14", "Films", -10.0);
    import(&f.1, bank, NOVEMBER, json!({}));
    let confirmed = json!({ "ids": [reviews(&f)[0]["id"]] });
    let confirmed = act(&f, "confirm_matches", confirmed)["change"].clone();
    let deleted = act(&f, "delete_transactions", json!({ "ids": [films] }))["change"].clone();
    let blocked = act(&f, "undo", json!({ "ids": [confirmed] }));
    assert_eq!(blocked["blockedBy"][0]["id"], deleted);
    act(&f, "undo", json!({ "ids": [confirmed, deleted] }));
    assert_eq!((ledger(&f).len(), reviews(&f).len()), (3, 1));
}

#[test]
fn only_the_latest_operations_are_kept() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    for i in 1..=KEPT + 5 {
        typed(&f, bank, "2026-12-03", "", i as f64);
    }
    assert_eq!(all(&f).as_array().unwrap().len(), 50);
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
fn the_list_of_changes_says_what_happened_and_to_how_many() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let [tea, milk] = ["Tea", "Milk"].map(|name| typed(&f, bank, "2026-12-01", name, -5.0));
    act(&f, "delete_transactions", json!({ "ids": [tea] }));
    let shown = |c: Value| (c["label"].clone(), c["count"].clone(), c["import"].clone());
    let what = |label: &str, count: i64, import: bool| (json!(label), json!(count), json!(import));
    assert_eq!(shown(last(&f)), what("Deleted Tea 5.00", 1, false));
    let long = import(&f.1, bank, &with_balance(10000, LONG), json!({}));
    assert_eq!(shown(last(&f)), what("Imported made-up.csv", 7, true));
    act(
        &f,
        "set_category",
        json!({ "ids": [milk], "category": "Home" }),
    );
    act(
        &f,
        "remove_statement",
        json!({ "id": long["statement_id"] }),
    );
    assert_eq!(
        shown(last(&f)),
        what("Removed made-up.csv with 7 payments", 7, false)
    );
}
