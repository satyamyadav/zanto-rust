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
    let held = import(&f.1, bank, BROKEN, json!({}))["statementId"].clone();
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
        (card, card_file, json!({ "unsignedIs": "out" })),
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
        // "Same payment" needs a row, and only a typed payment can be removed by itself.
        let answers: &[&str] = match open["reason"].as_str() {
            Some("statement") => &["reject_matches", "remove_typed", "confirm_matches"],
            Some("missing") => &["remove_typed", "reject_matches"],
            _ => &["reject_matches", "confirm_matches"],
        };
        for name in answers {
            let before = dump(&f);
            act(&f, name, json!({ "ids": [open["id"]] }));
            undo_last(&f).unwrap();
            assert_eq!(before, dump(&f), "{name}");
        }
        act(
            &f,
            answers[answers.len() - 1],
            json!({ "ids": [open["id"]] }),
        );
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
        import(&f.1, bank, &with_balance(10000, LONG), json!({}))["alreadyThere"],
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
    act(&f, "remove_statement", json!({ "id": long["statementId"] }));
    assert_eq!(
        shown(last(&f)),
        what("Removed made-up.csv with 7 payments", 7, false)
    );
}

/// Undo `change`; the ids of what is in the way.
fn in_way(f: &Finance, change: &Value) -> Vec<Value> {
    let out = act(f, "undo", json!({ "ids": [change] }));
    let blocked = out["blockedBy"].as_array().unwrap();
    blocked.iter().map(|b| b["id"].clone()).collect()
}

#[test]
fn an_imported_payment_never_comes_back_without_its_statement() {
    // The typed payment is there first, or comes later: either can be the one that stays.
    for typed_first in [true, false] {
        let f = app_and_store();
        let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
        let films = || typed(&f, bank, "2026-11-13", "Films", -10.0);
        if typed_first {
            films();
        }
        let november = import(&f.1, bank, NOVEMBER, json!({}))["statementId"].clone();
        if !typed_first {
            films();
        }
        let before = dump(&f);
        let ids = json!({ "ids": [reviews(&f)[0]["id"]] });
        let confirmed = act(&f, "confirm_matches", ids)["change"].clone();
        let removed = act(&f, "remove_statement", json!({ "id": november }))["change"].clone();
        let left = dump(&f);

        assert_eq!(in_way(&f, &confirmed), std::slice::from_ref(&removed));
        assert_eq!(left, dump(&f));
        assert!(in_way(&f, &removed).is_empty());
        assert!(in_way(&f, &confirmed).is_empty());
        assert_eq!(before, dump(&f), "typed first: {typed_first}");
    }
}

#[test]
fn what_a_later_change_still_needs_is_not_taken_away() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let first = import(&f.1, bank, NOVEMBER, json!({}))["change"].clone();
    let before = dump(&f);
    let same = NOVEMBER.replace("Date,", "Period 01/11/2026 - 30/11/2026\nDate,");
    let second = import(&f.1, bank, &same, json!({}));
    let removed = act(
        &f,
        "remove_statement",
        json!({ "id": second["statementId"] }),
    );
    let (second, removed) = (second["change"].clone(), removed["change"].clone());

    // The removed statement's rows were about the payments of the first one.
    assert_eq!(in_way(&f, &first), [removed.clone(), second.clone()]);
    assert!(in_way(&f, &removed).is_empty());
    assert!(in_way(&f, &second).is_empty());
    assert_eq!(before, dump(&f));

    // The same with a category that a payment had for a while.
    let tea = typed(&f, bank, "2026-12-01", "Tea", -5.0);
    let args = json!({ "name": "Drinks", "type": "expense" });
    let made = act(&f, "save_category", args)["change"].clone();
    let set = |name: &str| {
        let args = json!({ "ids": [tea], "category": name });
        act(&f, "set_category", args)["change"].clone()
    };
    let (drinks, fun) = (set("Drinks"), set("Fun"));
    assert_eq!(in_way(&f, &made), [fun.clone(), drinks.clone()]);
    assert!(in_way(&f, &fun).is_empty());
    assert!(in_way(&f, &drinks).is_empty());
    assert!(in_way(&f, &made).is_empty());
}

/// The one change in the way of `change`; undoing it first must be enough.
fn undo_after(f: &Finance, change: &Value, blocker: &Value) {
    let before = dump(f);
    assert_eq!(in_way(f, change), std::slice::from_ref(blocker));
    assert_eq!(before, dump(f), "a refused undo changes nothing");
    assert!(in_way(f, blocker).is_empty());
    assert!(in_way(f, change).is_empty());
}

#[test]
fn a_file_that_was_imported_again_blocks_undoing_its_removal() {
    let f = app_and_store();
    let known = json!({ "amount": 7, "date": "2026-11-12" });
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank", "balance": known }));
    let id = import(&f.1, bank, NOVEMBER, json!({}))["statementId"].clone();
    let removed = act(&f, "remove_statement", json!({ "id": id }))["change"].clone();
    let again = import(&f.1, bank, NOVEMBER, json!({}))["change"].clone();
    // It has nothing to do with it, so it isn't named.
    typed(&f, bank, "2026-12-03", "Tea", -5.0);
    undo_after(&f, &removed, &again);
    assert_eq!(ledger(&f).len(), 3);

    // The same with how its columns are read.
    import(
        &f.1,
        bank,
        &format!("{NOVEMBER}\n"),
        json!({ "dayFirst": true }),
    );
    let layout = |sql: &str| {
        f.1.with_conn(|c| c.query_row(sql, [], |r| r.get::<_, i64>(0)))
    };
    let layout = layout("SELECT MAX(id) FROM fin_layouts").unwrap();
    let forgot = act(&f, "forget_layout", json!({ "id": layout }))["change"].clone();
    let more = with_balance(14000, LONG);
    let again = import(&f.1, bank, &more, json!({ "dayFirst": true }))["change"].clone();
    typed(&f, bank, "2026-12-04", "Tea", -5.0);
    undo_after(&f, &forgot, &again);
}

#[test]
fn a_typed_payment_that_a_statement_has_now_is_not_taken_away_alone() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    typed(&f, bank, "2026-11-13", "Films", -10.0);
    let added = last(&f)["id"].clone();
    import(&f.1, bank, NOVEMBER, json!({}));
    let ids = json!({ "ids": [reviews(&f)[0]["id"]] });
    let confirmed = act(&f, "confirm_matches", ids)["change"].clone();
    undo_after(&f, &added, &confirmed);
    assert_eq!(ledger(&f).len(), 2);
}

#[test]
fn a_change_that_was_taken_back_by_hand_is_still_in_the_way() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let tea = typed(&f, bank, "2026-12-03", "Tea", -5.0);
    let added = last(&f)["id"].clone();
    let exclude = |value: Value| {
        let args = json!({ "ids": [tea], "value": value });
        act(&f, "set_excluded", args)["change"].clone()
    };
    let (out, back) = (exclude(json!("other")), exclude(Value::Null));
    // The payment looks as it was added, but without it these two could never be undone.
    assert_eq!(in_way(&f, &added), [back.clone(), out.clone()]);
    assert!(in_way(&f, &back).is_empty());
    assert!(in_way(&f, &out).is_empty());
    assert!(in_way(&f, &added).is_empty());
}

#[test]
fn a_statement_that_a_balance_comes_from_is_not_undone_alone() {
    let f = app_and_store();
    let balance_from = |id: i64| {
        let args = json!({ "accountId": id });
        act(&f, "use_statement_balance", args)["change"].clone()
    };
    let known = json!({ "amount": 7, "date": "2026-11-12" });
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank", "balance": known }));
    let november = import(&f.1, bank, NOVEMBER, json!({}))["change"].clone();
    undo_after(&f, &november, &balance_from(bank));

    // The same if it was held, and goes back to that.
    let other = save_account(&f.0, &f.1, json!({ "name": "Other" }));
    let id = import(&f.1, other, BROKEN, json!({}))["statementId"].clone();
    let finish = json!({ "id": id, "accept": true });
    let finished = act(&f, "finish_statement", finish)["change"].clone();
    undo_after(&f, &finished, &balance_from(other));
}

#[test]
fn a_payment_keeps_a_statement_from_before_it_was_edited() {
    // Two files have the film; a third one gets it by a match.
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let first = import(&f.1, bank, NOVEMBER, json!({}))["change"].clone();
    let second = import(&f.1, bank, &format!("{NOVEMBER}\n"), json!({}));
    assert_eq!(second["alreadyThere"], 2);
    let second = second["change"].clone();
    assert!(in_way(&f, &first).is_empty());
    let film = found(&f, json!({ "from": "2026-11-13", "to": "2026-11-13" }))[0]["id"].clone();
    let note = json!({ "id": film, "set": { "note": "with Ann" } });
    let note = act(&f, "update_transaction", note)["change"].clone();
    let third = "Date,Description,Amount\n2026-11-14,Films,-10.00\n";
    import(&f.1, bank, third, json!({}));
    let ids = json!({ "ids": [reviews(&f)[0]["id"]] });
    let confirmed = act(&f, "confirm_matches", ids)["change"].clone();

    // Without the second file only the match would hold it, and then the note is lost.
    undo_after(&f, &second, &note);
    assert!(in_way(&f, &confirmed).is_empty());
    assert_eq!(found(&f, json!({}))[0]["name"], "Films");
}

#[test]
fn a_match_that_kept_a_payment_through_a_removal_waits_for_the_removal() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let november = import(&f.1, bank, NOVEMBER, json!({}))["statementId"].clone();
    let films = "Date,Description,Amount\n2026-11-14,Films,-10.00\n";
    import(&f.1, bank, films, json!({}));
    let ids = json!({ "ids": [reviews(&f)[0]["id"]] });
    let confirmed = act(&f, "confirm_matches", ids)["change"].clone();
    let removed = act(&f, "remove_statement", json!({ "id": november }))["change"].clone();
    // The payment of the removed file is there only because of the match.
    let again = import(&f.1, bank, &format!("{NOVEMBER}\n"), json!({}))["change"].clone();
    assert_eq!(in_way(&f, &confirmed), [again.clone(), removed.clone()]);
    for change in [&again, &removed, &confirmed] {
        assert!(in_way(&f, change).is_empty());
    }
    assert_eq!(ledger(&f).len(), 3);
}

#[test]
fn a_payment_does_not_come_back_with_a_category_that_is_gone() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let tea = typed(&f, bank, "2026-12-03", "Tea", -5.0);
    let drinks = json!({ "name": "Drinks", "type": "expense" });
    let drinks = act(&f, "save_category", drinks)["id"].clone();
    act(
        &f,
        "set_category",
        json!({ "ids": [tea], "category": "Drinks" }),
    );
    let deleted = act(&f, "delete_transactions", json!({ "ids": [tea] }))["change"].clone();
    let category = act(&f, "delete_category", json!({ "id": drinks }))["change"].clone();
    undo_after(&f, &deleted, &category);
    assert_eq!(found(&f, json!({}))[0]["category"], "Drinks");
}

#[test]
fn a_balance_found_in_another_statement_is_not_in_the_way() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let november = import(&f.1, bank, NOVEMBER, json!({}))["statementId"].clone();
    let removed = act(&f, "remove_statement", json!({ "id": november }))["change"].clone();
    let typed = json!({ "id": bank, "name": "Bank", "type": "checking", "currency": "USD", "balance": { "amount": 7, "date": "2026-11-12" } });
    let typed = act(&f, "save_account", typed)["change"].clone();
    import(&f.1, bank, &with_balance(14000, LONG), json!({}));
    // Now December's file gives the balance.
    assert!(in_way(&f, &typed).is_empty());
    assert!(in_way(&f, &removed).is_empty());
    assert_eq!(ledger(&f).len(), 9);
}

#[test]
fn a_payment_that_is_in_a_transfer_again_is_not_asked_about() {
    // The question is open, or its answer is undone after the removal.
    for answered in [false, true] {
        let f = app_and_store();
        let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
        let card = save_account(&f.0, &f.1, json!({ "name": "Card", "type": "credit" }));
        let cash = save_account(&f.0, &f.1, json!({ "name": "Cash", "type": "cash" }));
        let november = import(&f.1, bank, NOVEMBER, json!({}))["statementId"].clone();
        let pay = found(&f, json!({ "from": "2026-11-30" }))[0]["id"].clone();
        act(&f, "link_transfer", json!({ "id": pay, "accountId": card }));
        let removed = act(&f, "remove_statement", json!({ "id": november }))["change"].clone();
        typed(&f, cash, "2026-11-30", "Withdrawn", 50.0);
        let open = reviews(&f)[0].clone();
        assert_eq!(open["kind"], "transfer");
        let mut undo = vec![removed];
        if answered {
            act(&f, "reject_matches", json!({ "ids": [open["id"]] }));
            undo.push(last(&f)["id"].clone());
        }
        for change in &undo {
            assert!(in_way(&f, change).is_empty());
        }
        assert_eq!(reviews(&f).len(), 0, "answered: {answered}");
    }
}

#[test]
fn a_damaged_history_row_is_an_error_and_not_a_crash() {
    for (column, damaged) in [
        ("before_json", "5"),
        ("before_json", "{}"),
        ("before_json", "[1]"),
        ("after_json", "\"text\""),
        ("after_json", "{"),
    ] {
        let (app, data, _dir) = crate::apps::finance::tests::app_and_store();
        let id = crate::apps::finance::tests::save_account(&app, &data, json!({ "name": "Bank" }));
        let renamed = json!({ "id": id, "name": "Mine", "type": "checking", "currency": "USD" });
        app.action(&data, "save_account", renamed).unwrap();
        let operation = crate::apps::finance::sql(&data, |c| {
            c.execute(
                &format!(
                    "UPDATE fin_changes SET {column} = ?1 WHERE table_name = 'fin_accounts'
                       AND operation_id = (SELECT MAX(id) FROM fin_operations)"
                ),
                [damaged],
            )?;
            c.query_row("SELECT MAX(id) FROM fin_operations", [], |r| {
                r.get::<_, i64>(0)
            })
        })
        .unwrap();
        let out = super::undo(&data, &json!({ "ids": [operation] }));
        assert_eq!(
            out.unwrap_err(),
            "This can't be undone: its history is damaged."
        );
    }
}
