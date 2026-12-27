use super::*;

/// The state of the money: every payment, and the balances.
fn state(f: &Finance) -> (Vec<String>, f64) {
    (super::super::matching::tests::ledger(f), worth(f, "USD"))
}

fn remove(f: &Finance, id: &Value) -> Value {
    act(f, "remove_statement", json!({ "id": id }))["change"].clone()
}

#[test]
fn removing_a_statement_takes_only_what_nothing_else_has() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let card = save_account(&f.0, &f.1, json!({ "name": "Card", "type": "credit" }));
    let films = typed(&f, bank, "2026-11-13", "Films", -10.0);
    let november = import(&f.1, bank, NOVEMBER, json!({}))["statement_id"].clone();
    act(
        &f,
        "confirm_matches",
        json!({ "ids": [reviews(&f)[0]["id"]] }),
    );
    let december = import(&f.1, bank, DECEMBER, json!({}))["statement_id"].clone();
    // One edited, one that a second file has too, one linked, one deleted.
    let rows = found(&f, json!({ "statementId": december }));
    let edited = json!({ "id": rows[0]["id"], "set": { "note": "changed" } });
    act(&f, "update_transaction", edited);
    act(
        &f,
        "link_transfer",
        json!({ "id": rows[0]["id"], "accountId": card }),
    );
    act(&f, "delete_transactions", json!({ "ids": [rows[1]["id"]] }));
    let again = "Opening balance,140.00\nDate,Description,Debit,Credit,Balance\n01/12/2026,Coffee,4.50,,135.50\n";
    import(&f.1, bank, again, json!({}));

    let removal = |id: &Value| f.1.with_conn(|c| removal(c, id.as_i64().unwrap())).unwrap();
    assert_eq!(
        removal(&december),
        json!({ "removed": 1, "edited": 1, "stay": 1 })
    );
    assert_eq!(
        removal(&november),
        json!({ "removed": 1, "edited": 0, "stay": 1 })
    );
    let before = state(&f);
    let undo = remove(&f, &december);
    let left = found(&f, json!({ "from": "2026-12-01" }));
    assert_eq!(left.len(), 2);
    assert_eq!(
        (
            &left[0]["account"],
            &left[0]["kind"],
            left[0].get("transfer")
        ),
        (&json!("Card"), &json!("refund"), None),
        "the other side stays and counts again"
    );
    assert_eq!(left[1]["name"], "Coffee");
    act(&f, "undo", json!({ "ids": [undo] }));
    assert_eq!(state(&f), before);

    // A typed payment stays, only its link goes.
    remove(&f, &november);
    let films = find(&json!(found(&f, json!({}))), "id", films);
    assert_eq!(
        (&films["name"], films.get("statement")),
        (&json!("Films"), None)
    );
    assert_eq!(
        refused(&f, "remove_statement", json!({ "id": november })),
        format!("There is no statement with the id {november}.")
    );
}

#[test]
fn removing_a_statement_gives_back_the_balance_it_replaced() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let balance_date = || ask(&f, "accounts", json!({}))["accounts"][0]["balanceDate"].clone();
    let december = import(&f.1, bank, DECEMBER, json!({}))["statement_id"].clone();
    let unsure = "Opening balance,140.00\nDate,Description,Debit,Credit,Balance\n01/12/2026,Coffee,4.50,,135.50\n01/12/2026,Coffee,4.50,,131.00\n14/12/2026,Rent,31.00,,100.00\n";
    remove(&f, &december);
    assert_eq!((balance_date(), worth(&f, "USD")), (Value::Null, 0.0));

    // The first one gave the balance; without it the earliest checked one does.
    let november = import(&f.1, bank, NOVEMBER, json!({}))["statement_id"].clone();
    let december = import(&f.1, bank, unsure, json!({}))["statement_id"].clone();
    assert_eq!(
        (balance_date(), worth(&f, "USD")),
        (json!("2026-11-12"), 100.0)
    );
    let undo = remove(&f, &november);
    assert_eq!(
        (balance_date(), worth(&f, "USD")),
        (json!("2026-11-30"), 100.0)
    );
    act(&f, "undo", json!({ "ids": [undo] }));
    assert_eq!(balance_date(), "2026-11-12");
    // Not the one that gave it: nothing moves.
    remove(&f, &december);
    assert_eq!(
        (balance_date(), worth(&f, "USD")),
        (json!("2026-11-12"), 140.0)
    );
    // A typed balance is nobody's.
    let typed = json!({ "id": bank, "name": "Bank", "type": "checking", "currency": "USD", "balance": { "amount": 5, "date": "2026-12-01" } });
    act(&f, "save_account", typed);
    remove(&f, &november);
    assert_eq!(
        (balance_date(), worth(&f, "USD")),
        (json!("2026-12-01"), 5.0)
    );
    // The file can go into another account now.
    let other = save_account(&f.0, &f.1, json!({ "name": "Other" }));
    assert_eq!(
        import(&f.1, other, NOVEMBER, json!({}))["status"],
        "verified"
    );
}

#[test]
fn undo_brings_back_no_balance_of_a_removed_statement() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let id = import(&f.1, bank, NOVEMBER, json!({}))["statement_id"].clone();
    let balance = json!({ "amount": 5, "date": "2026-12-01" });
    let account = json!({ "id": bank, "name": "Bank", "type": "checking", "currency": "USD", "balance": balance });
    let typed = act(&f, "save_account", account)["change"].clone();
    remove(&f, &id);
    let undone = act(&f, "undo", json!({ "ids": [typed] }));
    assert_eq!(undone["blockedBy"], json!([]));
    let account = ask(&f, "accounts", json!({}))["accounts"][0].clone();
    assert_eq!(
        [&account["balance"], &account["balanceDate"]],
        [&json!(0.0), &Value::Null]
    );
}

#[test]
fn a_held_statement_can_t_be_removed_only_discarded() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let id = import(&f.1, bank, BROKEN, json!({}))["statement_id"].clone();
    assert_eq!(
        refused(&f, "remove_statement", json!({ "id": id })),
        "This statement isn't in your payments yet."
    );
}

#[test]
fn the_user_can_end_the_warnings() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let euro = save_account(&f.0, &f.1, json!({ "name": "Euro", "currency": "EUR" }));
    let id = import(
        &f.1,
        euro,
        "Date,Description,Amount\n2026-11-13,Tea,-5.00\n",
        json!({}),
    )["statement_id"]
        .clone();
    import(&f.1, bank, NOVEMBER, json!({}));
    import(&f.1, bank, BROKEN, json!({}));
    let later = "Opening balance,999.00\nDate,Description,Debit,Credit,Balance\n05/12/2026,Tea,1.00,,998.00\n";
    import(&f.1, bank, later, json!({}));
    let quality =
        |currency: &str| ask(&f, "overview", json!({ "currency": currency }))["quality"].clone();
    let numbers =
        |q: &Value| [&q["heldStatements"], &q["uncheckedStatements"]].map(|n| n.as_i64().unwrap());
    assert_eq!(
        [numbers(&quality("USD")), numbers(&quality("EUR"))],
        [[1, 0], [0, 1]],
        "each currency its own"
    );
    assert_eq!(numbers(&ask(&f, "accounts", json!({}))["quality"]), [1, 1]);

    act(&f, "mark_checked", json!({ "id": id }));
    assert_eq!(numbers(&quality("EUR")), [0, 0]);
    assert_eq!(
        act(&f, "mark_checked", json!({ "id": id }))["change"],
        Value::Null
    );
    let gap = quality("USD")["gaps"][0].clone();
    assert_eq!(
        (&gap["from"], &gap["to"]),
        (&json!("2026-11-30"), &json!("2026-12-05"))
    );
    act(&f, "dismiss", json!({ "kind": "gap", "key": gap["key"] }));
    assert_eq!(quality("USD")["gaps"], json!([]));

    act(&f, "forget_layout", json!({ "id": 1 }));
    let left = f.1.with_conn(|c| {
        c.query_row("SELECT COUNT(*) FROM fin_layouts WHERE id = 1", [], |r| {
            r.get::<_, i64>(0)
        })
    });
    assert_eq!(left.unwrap(), 0);
}

#[test]
fn a_deleted_typed_payment_goes_with_its_statement() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let films = typed(&f, bank, "2026-11-13", "Films", -10.0);
    let id = import(&f.1, bank, NOVEMBER, json!({}))["statement_id"].clone();
    act(
        &f,
        "confirm_matches",
        json!({ "ids": [reviews(&f)[0]["id"]] }),
    );
    act(&f, "delete_transactions", json!({ "ids": [films] }));
    remove(&f, &id);
    let left = f.1.with_conn(|c| {
        c.query_row("SELECT COUNT(*) FROM fin_transactions", [], |r| {
            r.get::<_, i64>(0)
        })
    });
    assert_eq!(left.unwrap(), 0);
}
