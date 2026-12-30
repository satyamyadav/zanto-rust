//! Matching through the real app: import made-up statements, look at the ledger.

use super::super::tests::{app_and_store, balance, find, import, save_account, typed, worth};
use super::*;

pub(in super::super) type Finance = (FinanceApp, DataStore, tempfile::TempDir);

/// What the ledger says, in an order that doesn't depend on the imports.
pub(in super::super) fn ledger(f: &Finance) -> Vec<String> {
    let mut out: Vec<String> = found(f, json!({}))
        .iter()
        .map(|r| format!("{} {} {} {}", r["date"], r["kind"], r["amount"], r["name"]))
        .collect();
    out.sort();
    out
}

/// The payments of a filter, newest first.
pub(in super::super) fn found(f: &Finance, filter: Value) -> Vec<Value> {
    let args = json!({ "filter": filter, "offset": 0, "limit": 100_000 });
    let rows = f.0.query(&f.1, "transactions", args).unwrap()["rows"].take();
    rows.as_array().unwrap().clone()
}

pub(in super::super) fn reviews(f: &Finance) -> Vec<Value> {
    f.0.query(&f.1, "reviews", json!({})).unwrap()["matches"]
        .as_array()
        .unwrap()
        .clone()
}

pub(in super::super) fn act(f: &Finance, action: &str, args: Value) -> Value {
    f.0.action(&f.1, action, args).unwrap()
}

fn overview(f: &Finance, currency: &str) -> Value {
    f.0.query(&f.1, "overview", json!({ "currency": currency }))
        .unwrap()
}

/// A statement with a running balance over `rows` of (day in December, text, minor units).
pub(in super::super) fn with_balance(opening: i64, rows: &[(u32, &str, i64)]) -> String {
    let mut out = format!(
        "Opening balance,{:.2}\nDate,Description,Debit,Credit,Balance\n",
        opening as f64 / 100.0
    );
    let mut balance = opening;
    for (day, text, amount) in rows {
        balance += amount;
        let amount_text = format!("{:.2}", amount.abs() as f64 / 100.0);
        let (debit, credit) = if *amount < 0 {
            (amount_text, String::new())
        } else {
            (String::new(), amount_text)
        };
        out += &format!(
            "2026-12-{day:02},{text},{debit},{credit},{:.2}\n",
            balance as f64 / 100.0
        );
    }
    out
}

pub(in super::super) const LONG: &[(u32, &str, i64)] = &[
    (1, "Pay", 50000),
    (3, "Coffee", -450),
    (3, "Coffee", -450), // two equal purchases on one day
    (9, "Rent", -20000),
    (14, "Coffee", -450),
    (15, "Coffee", -450),
    (20, "Shop", -999),
];

#[test]
fn overlapping_statements_give_the_same_ledger_in_either_order() {
    let long = with_balance(10000, LONG);
    let first: i64 = LONG[..3].iter().map(|r| r.2).sum();
    let short = with_balance(10000 + first, &LONG[3..6]);
    let mut seen = Vec::new();
    for files in [[&long, &short], [&short, &long]] {
        let f = app_and_store();
        let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
        import(&f.1, bank, files[0], json!({}));
        let r = import(&f.1, bank, files[1], json!({}));
        assert_eq!((&r["alreadyThere"], &r["toReview"]), (&json!(3), &json!(0)));
        assert_eq!(
            balance(&f.0, &f.1, "Bank"),
            (10000 + LONG.iter().map(|r| r.2).sum::<i64>()) as f64 / 100.0
        );
        seen.push(ledger(&f));
    }
    assert_eq!(seen[0].len(), LONG.len());
    assert_eq!(seen[0], seen[1]);
}

#[test]
fn without_balances_only_equal_whole_days_link_by_themselves() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let file = |rows: &str| format!("Date,Description,Amount\n{rows}");
    import(&f.1, bank, &file("2026-12-01,Pay,900.00\n2026-12-13,Tea,-5.00\n2026-12-13,Tea,-5.00\n2026-12-20,Bus,-2.00\n"), json!({}));
    // The 13th has two teas in both files. The 20th may be cut short in the first file.
    let r = import(
        &f.1,
        bank,
        &file("2026-12-10,Gas,-30.00\n2026-12-13,Tea,-5.00\n2026-12-13,Tea,-5.00\n2026-12-20,Bus,-2.00\n2026-12-24,Gift,-9.00\n"),
        json!({}),
    );
    assert_eq!(
        (&r["status"], &r["alreadyThere"], &r["toReview"]),
        (&json!("unverified"), &json!(2), &json!(1))
    );
    assert_eq!(ledger(&f).len(), 7); // the bus counts twice until the user decides
    let open = reviews(&f);
    assert_eq!(
        (&open[0]["kind"], &open[0]["reason"]),
        (&json!("same"), &json!("near"))
    );
    act(&f, "confirm_matches", json!({ "ids": [open[0]["id"]] }));
    assert_eq!((ledger(&f).len(), reviews(&f).len()), (6, 0));
    assert!(f
        .0
        .action(&f.1, "confirm_matches", json!({ "ids": [open[0]["id"]] }))
        .is_err());

    // Three teas against two: not equal, so nothing links by itself.
    let r = import(&f.1, bank, &file("2026-12-12,Cab,-8.00\n2026-12-13,Tea,-5.00\n2026-12-13,Tea,-5.00\n2026-12-13,Tea,-5.00\n2026-12-14,Cab,-8.00\n"), json!({}));
    assert_eq!((&r["alreadyThere"], &r["toReview"]), (&json!(0), &json!(2)));
}

#[test]
fn consecutive_statements_ask_nothing() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    import(&f.1, bank, &with_balance(10000, &LONG[..5]), json!({}));
    let opening = 10000 + LONG[..5].iter().map(|r| r.2).sum::<i64>();
    let r = import(&f.1, bank, &with_balance(opening, &LONG[5..]), json!({}));
    assert_eq!((&r["alreadyThere"], &r["toReview"]), (&json!(0), &json!(0))); // coffee on the 14th and 15th
}

#[test]
fn a_typed_entry_is_only_suggested_and_a_no_is_remembered() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    act(
        &f,
        "add_transaction",
        json!({ "accountId": bank, "direction": "out", "name": "Landlord", "amount": 200, "date": "2026-12-08", "category": "Home" }),
    );
    let r = import(&f.1, bank, &with_balance(10000, LONG), json!({}));
    assert_eq!((&r["alreadyThere"], &r["toReview"]), (&json!(0), &json!(1)));
    let open = &reviews(&f)[0];
    assert_eq!(
        (
            &open["first"]["source"],
            &open["second"]["statement"]["file"]
        ),
        (&json!("manual"), &json!("made-up.csv"))
    );

    // The typed entry is older, so it stays, with its category.
    act(&f, "confirm_matches", json!({ "ids": [open["id"]] }));
    let rows = found(&f, json!({ "categories": ["Home"] }));
    assert_eq!((rows.len(), &rows[0]["name"]), (1, &json!("Landlord")));

    // The other way round: typed after the import.
    let gift = typed(&f, bank, "2026-12-21", "Gift", -9.99);
    let open = reviews(&f);
    assert_eq!(open.len(), 1);
    act(&f, "reject_matches", json!({ "ids": [open[0]["id"]] }));
    act(
        &f,
        "update_transaction",
        json!({ "id": gift, "set": { "date": "2026-12-20" } }),
    );
    assert_eq!(reviews(&f).len(), 0);
    // A changed amount withdraws an open question.
    let shop = typed(&f, bank, "2026-12-20", "", -9.99);
    assert_eq!(reviews(&f).len(), 1);
    act(
        &f,
        "update_transaction",
        json!({ "id": shop, "set": { "amount": 3 } }),
    );
    assert_eq!(reviews(&f).len(), 0);
}

#[test]
fn one_reference_with_two_amounts_is_a_conflict() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let file = |amount: &str| {
        format!("Date,Description,Reference,Amount\n2026-12-13,Hotel,FT881,-{amount}\n2026-12-14,Bus,POS,-1.00\n2026-12-15,Bus,POS,-{amount}\n")
    };
    import(&f.1, bank, &file("80.00"), json!({}));
    let r = import(&f.1, bank, &file("95.00"), json!({}));
    let open = reviews(&f);
    assert_eq!(
        (&r["toReview"], &open[0]["reason"]),
        (&json!(1), &json!("conflict"))
    ); // "POS" identifies nothing
}

/// This month, so that the overview counts it.
fn today_day(day: u32) -> String {
    format!("{}-{day:02}", &today()[..7])
}

#[test]
fn card_payments_and_refunds() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank", "currency": "AED" }));
    let card = save_account(
        &f.0,
        &f.1,
        json!({ "name": "Card", "type": "credit", "currency": "AED" }),
    );
    let d = today_day;
    import(
        &f.1,
        bank,
        &format!(
            "Date,Description,Amount\n{},Pay,1000.00\n{},To card,-300.00\n",
            d(1),
            d(2)
        ),
        json!({}),
    );
    import(&f.1, card, &format!("Date,Description,Amount\n{},Shoes,120.00\n{},Payment received,-300.00\n{},Shoes returned,-20.00\n", d(1), d(3), d(4)),
        json!({ "unsignedIs": "out" }));

    let before = overview(&f, "AED");
    assert_eq!(
        (&before["income"], &before["spent"]),
        (&json!(1000.0), &json!(400.0))
    ); // 300 + 120 − 20
    assert_eq!(before["quality"]["matchesWaiting"], json!(1));
    let open = reviews(&f);
    assert_eq!(
        (
            &open[0]["kind"],
            &open[0]["first"]["account"],
            &open[0]["second"]["account"]
        ),
        (&json!("transfer"), &json!("Bank"), &json!("Card"))
    );

    act(&f, "confirm_matches", json!({ "ids": [open[0]["id"]] }));
    let after = overview(&f, "AED");
    assert_eq!(
        (&after["income"], &after["spent"], &after["totals"]),
        (&json!(1000.0), &json!(100.0), &before["totals"])
    );
    assert_eq!(
        (balance(&f.0, &f.1, "Bank"), balance(&f.0, &f.1, "Card")),
        (700.0, 200.0)
    );
}

#[test]
fn every_transfer_candidate_is_listed_and_one_reference_decides() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let savings = save_account(&f.0, &f.1, json!({ "name": "Savings", "type": "savings" }));
    let file = |rows: &str| format!("Date,Description,Reference,Amount\n{rows}");
    import(
        &f.1,
        bank,
        &file("2026-12-13,Out,FT2611,-50.00\n2026-12-14,Out,,-70.00\n"),
        json!({}),
    );
    let r = import(
        &f.1,
        savings,
        &file("2026-12-13,In,FT2611,50.00\n2026-12-14,In,,70.00\n2026-12-15,In,,70.00\n"),
        json!({ "unsignedIs": "in" }),
    );
    assert_eq!(r["toReview"], json!(2));
    assert!(ledger(&f).iter().any(|r| r.contains("transfer")));
    let open = reviews(&f);
    act(&f, "confirm_matches", json!({ "ids": [open[0]["id"]] }));
    assert_eq!(reviews(&f).len(), 0); // the other candidate can't be true any more
}

#[test]
fn a_typed_transfer_survives_importing_both_sides() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let savings = save_account(&f.0, &f.1, json!({ "name": "Savings", "type": "savings" }));
    let sent = typed(&f, bank, "2026-12-13", "", -50.0);
    act(
        &f,
        "link_transfer",
        json!({ "id": sent, "accountId": savings }),
    );
    let file =
        |amount: &str| format!("Date,Description,Reference,Amount\n2026-12-13,Move,FT1,{amount}\n");
    import(&f.1, bank, &file("-50.00"), json!({}));
    import(&f.1, savings, &file("50.00"), json!({ "unsignedIs": "in" })); // links to the bank's row by reference
    for _ in 0..2 {
        let open = reviews(&f);
        act(&f, "confirm_matches", json!({ "ids": [open[0]["id"]] }));
    }
    assert_eq!((ledger(&f).len(), reviews(&f).len()), (2, 0));
    assert_eq!(
        (balance(&f.0, &f.1, "Bank"), balance(&f.0, &f.1, "Savings")),
        (-50.0, 50.0)
    );
}

#[test]
fn currencies_meet_only_through_a_typed_rate() {
    let f = app_and_store();
    let aed = save_account(&f.0, &f.1, json!({ "name": "Dubai", "currency": "AED" }));
    let inr = save_account(&f.0, &f.1, json!({ "name": "Mumbai", "currency": "INR" }));
    import(
        &f.1,
        aed,
        "Date,Description,Amount\n2026-12-13,Send,-100.00\n",
        json!({}),
    );
    import(
        &f.1,
        inr,
        "Date,Description,Amount\n2026-12-14,Receive,2300.00\n",
        json!({ "unsignedIs": "in" }),
    );
    let accounts = f.0.query(&f.1, "accounts", json!({})).unwrap();
    assert_eq!(
        (reviews(&f).len(), &accounts["combined"]),
        (0, &Value::Null)
    );

    act(&f, "save_rate", json!({ "from": "INR", "rate": 0.0425 }));
    let accounts = f.0.query(&f.1, "accounts", json!({})).unwrap();
    // −100 + 2300 × 0.0425 = −2.25
    assert_eq!(
        accounts["combined"],
        json!({ "currency": "AED", "amount": -2.25 })
    );
    assert_eq!(accounts["rates"][0]["date"], json!(today()));
    let open = reviews(&f);
    assert_eq!(open.len(), 1);
    act(&f, "confirm_matches", json!({ "ids": [open[0]["id"]] }));
    for (currency, total) in [("AED", -100.0), ("INR", 2300.0)] {
        assert_eq!(worth(&f, currency), total);
        assert_eq!(overview(&f, currency)["net"], json!(0.0), "{currency}");
    }

    let sent = typed(&f, aed, &today(), "", -10.0);
    let link = json!({ "id": sent, "accountId": inr, "otherAmount": 230 });
    act(&f, "link_transfer", link);
    assert_eq!(
        (balance(&f.0, &f.1, "Dubai"), balance(&f.0, &f.1, "Mumbai")),
        (-110.0, 2530.0)
    );
    for bad in [json!(0), json!(-1), json!("x")] {
        assert!(f
            .0
            .action(&f.1, "save_rate", json!({ "from": "INR", "rate": bad }))
            .is_err());
    }
    act(&f, "save_rate", json!({ "from": "INR", "rate": null }));
    let accounts = f.0.query(&f.1, "accounts", json!({})).unwrap();
    assert_eq!(accounts["combined"], Value::Null);
}

#[test]
fn a_missing_statement_is_noticed() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    import(&f.1, bank, &with_balance(10000, &LONG[..3]), json!({}));
    let middle = 10000 + LONG[..3].iter().map(|r| r.2).sum::<i64>();
    let late = middle + LONG[3].2;
    import(&f.1, bank, &with_balance(late, &LONG[4..]), json!({}));
    let gaps = |f: &Finance| overview(f, "USD")["quality"]["gaps"].clone();
    assert_eq!(
        gaps(&f),
        json!([{ "key": "1:2026-12-03:2026-12-14", "accountId": 1, "account": "Bank", "from": "2026-12-03", "to": "2026-12-14" }])
    );
    import(&f.1, bank, &with_balance(middle, &LONG[3..4]), json!({}));
    assert_eq!(gaps(&f), json!([]));
    let rows = f.0.query(&f.1, "accounts", json!({})).unwrap();
    assert_eq!(
        find(&rows["accounts"], "name", "Bank")["balance"],
        json!(balance(&f.0, &f.1, "Bank"))
    );
}

#[test]
fn the_largest_statement_matches_quickly() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let rows: Vec<(u32, &str, i64)> = (0..5000).map(|i| (1 + i / 180, "Coffee", -450)).collect();
    import(&f.1, bank, &with_balance(9_000_000, &rows), json!({}));
    let started = std::time::Instant::now();
    let again = with_balance(9_000_000, &rows).replace("Coffee", "coffee");
    assert_eq!(
        import(&f.1, bank, &again, json!({}))["alreadyThere"],
        json!(5000)
    );
    eprintln!("5000 matching rows: {:?}", started.elapsed());
    assert_eq!(ledger(&f).len(), 5000);
}

#[test]
fn a_monthly_bill_stays_one_when_its_payment_is_merged() {
    // The mark is on the entry that goes, then on both.
    for both in [false, true] {
        let f = app_and_store();
        let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
        let mine = typed(&f, bank, "2026-12-08", "Landlord", -200.0);
        import(&f.1, bank, &with_balance(10000, LONG), json!({}));
        let open = reviews(&f)[0].clone();
        let printed = open["second"]["id"].clone();
        assert_eq!(open["first"]["id"], mine);
        let mut bills = vec![printed];
        bills.extend(both.then_some(mine));
        for id in bills {
            act(
                &f,
                "dismiss",
                json!({ "kind": "bill", "key": id.to_string() }),
            );
        }
        let count = || {
            let list = f.0.query(&f.1, "subscriptions", json!({})).unwrap();
            list["subscriptions"].as_array().unwrap().len()
        };
        assert!(count() >= 1);
        let change = act(&f, "confirm_matches", json!({ "ids": [open["id"]] }))["change"].clone();
        assert_eq!(count(), 1);
        act(&f, "undo", json!({ "ids": [change] }));
        assert_eq!(count(), if both { 2 } else { 1 });
    }
}

/// Two accounts, one file each, and what the second import says.
fn both_sides(currency: &str, out: &str, into: &str) -> (Finance, Value) {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let other = json!({ "name": "Savings", "type": "savings", "currency": currency });
    let savings = save_account(&f.0, &f.1, other);
    let file = |rows: &str| format!("Date,Description,Reference,Amount\n{rows}");
    import(&f.1, bank, &file(out), json!({}));
    let answer = import(&f.1, savings, &file(into), json!({ "unsignedIs": "in" }));
    (f, answer)
}

#[test]
fn a_transfer_links_by_itself_only_with_one_clear_reference() {
    let out = "2026-12-13,Out,FT2611,-50.00\n";
    let into = "2026-12-13,In,FT2611,50.00\n";
    for (why, currency, out, into, linked) in [
        ("clear", "USD", out, into, true),
        (
            "too short",
            "USD",
            "2026-12-13,Out,12345,-50.00\n",
            "2026-12-13,In,12345,50.00\n",
            false,
        ),
        ("another currency", "EUR", out, into, false),
        (
            "two candidates",
            "USD",
            out,
            "2026-12-13,In,FT2611,50.00\n2026-12-14,In,FT2611,50.00\n",
            false,
        ),
        (
            "on another payment too",
            "USD",
            out,
            "2026-12-13,In,FT2611,50.00\n2026-12-14,In,FT2611,7.00\n",
            false,
        ),
    ] {
        let (f, _) = both_sides(currency, out, into);
        let is_transfer = ledger(&f).iter().any(|r| r.contains("transfer"));
        assert_eq!(is_transfer, linked, "{why}");
    }

    // Two currencies agree only by a typed rate, which is no proof.
    let f = app_and_store();
    act(&f, "save_rate", json!({ "from": "AED", "rate": 0.25 }));
    let rows =
        |amount: &str| format!("Date,Description,Reference,Amount\n2026-12-13,A,FT2611,{amount}\n");
    for (currency, amount) in [("USD", "-50.00"), ("AED", "200.00")] {
        let account = json!({ "name": currency, "currency": currency });
        let account = save_account(&f.0, &f.1, account);
        import(&f.1, account, &rows(amount), json!({ "unsignedIs": "in" }));
    }
    let open = reviews(&f);
    assert_eq!(
        (open.len(), &open[0]["kind"]),
        (1, &json!("transfer")),
        "{open:?}"
    );
}

#[test]
fn a_payment_moved_to_another_account_is_found_there() {
    let rows = "Date,Description,Amount\n2026-12-01,Pay,900.00\n2026-12-13,Tea,-5.00\n2026-12-20,Bus,-2.00\n";
    // Moved before the other account's file came, and after.
    for moved_first in [true, false] {
        let f = app_and_store();
        let a = save_account(&f.0, &f.1, json!({ "name": "A" }));
        let b = save_account(&f.0, &f.1, json!({ "name": "B" }));
        import(
            &f.1,
            a,
            "Date,Description,Amount\n2026-12-13,Tea,-5.00\n",
            json!({}),
        );
        let tea = found(&f, json!({}))[0]["id"].clone();
        let go = || {
            act(
                &f,
                "update_transaction",
                json!({ "id": tea, "set": { "accountId": b } }),
            )
        };
        if moved_first {
            go();
        }
        import(&f.1, b, rows, json!({}));
        if !moved_first {
            go();
        }
        let open = reviews(&f);
        assert_eq!(open.len(), 1, "moved first: {moved_first}");
        act(&f, "confirm_matches", json!({ "ids": [open[0]["id"]] }));
        assert_eq!(ledger(&f).len(), 3);
        assert_eq!(
            (balance(&f.0, &f.1, "A"), balance(&f.0, &f.1, "B")),
            (0.0, 893.0)
        );
    }
}

#[test]
fn an_open_question_survives_the_move_to_another_account() {
    let f = app_and_store();
    let a = save_account(&f.0, &f.1, json!({ "name": "A" }));
    let b = save_account(&f.0, &f.1, json!({ "name": "B" }));
    for name in ["SHOP 1", "SHOP 2"] {
        let text = format!("Date,Description,Amount\n2026-12-13,{name},-5.00\n");
        import(&f.1, a, &text, json!({}));
    }
    let moved = json!({ "id": reviews(&f)[0]["first"]["id"], "set": { "accountId": b } });
    act(&f, "update_transaction", moved);
    assert_eq!(reviews(&f).len(), 1);
}

#[test]
fn a_deleted_payment_stays_deleted_and_nobody_is_asked() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let file = |rows: &str| format!("Date,Description,Amount\n{rows}");
    import(&f.1, bank, &file("2026-12-01,Pay,900.00\n2026-12-13,Tea,-5.00\n2026-12-13,Tea,-5.00\n2026-12-20,Bus,-2.00\n"), json!({}));
    for name in ["Tea", "Bus"] {
        let id = found(&f, json!({ "text": name }))[0]["id"].clone();
        act(&f, "delete_transactions", json!({ "ids": [id] }));
    }
    assert_eq!(ledger(&f).len(), 2);
    // The same month in another format: other names, and one tea more.
    let r = import(&f.1, bank, &file("2026-12-01,PAY LTD,900.00\n2026-12-13,TEA HOUSE,-5.00\n2026-12-13,TEA HOUSE,-5.00\n2026-12-13,TEA HOUSE,-5.00\n2026-12-20,Bus,-2.00\n"), json!({}));
    // One tea and the bus are the deleted ones. The bus and the tea are only the days that both cover.
    assert_eq!(r["alreadyThere"], json!(2));
    let open = reviews(&f);
    assert_eq!(open.len(), 2); // pay and tea
    for m in &open {
        act(&f, "confirm_matches", json!({ "ids": [m["id"]] }));
    }
    assert_eq!(ledger(&f).len(), 3); // pay, the tea that was kept, and the new one

    // On the last day of the first file, another name is another payment.
    let r = import(
        &f.1,
        bank,
        &file("2026-12-20,Lunch,-2.00\n2026-12-28,Gas,-30.00\n"),
        json!({}),
    );
    assert_eq!((&r["alreadyThere"], &r["added"]), (&json!(0), &json!(2)));
}

#[test]
fn a_deleted_payment_takes_nothing_else_with_it() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let file = |rows: &str| format!("Date,Description,Amount\n{rows}");
    let rows =
        "2026-12-01,Pay,900.00\n2026-12-13,Tea,-5.00\n2026-12-13,Bun,-5.00\n2026-12-20,Bus,-2.00\n";
    import(&f.1, bank, &file(rows), json!({}));
    for name in ["Tea", "Bus"] {
        let id = found(&f, json!({ "text": name }))[0]["id"].clone();
        act(&f, "delete_transactions", json!({ "ids": [id] }));
    }
    // One payment of 5.00 is left in both files, so it is the bun, whatever it is called. A bus
    // on another day is not the deleted one, and nobody is asked about that.
    let again = "2026-12-13,Tea,-5.00\n2026-12-19,Bus,-2.00\n";
    let r = import(&f.1, bank, &file(again), json!({}));
    assert_eq!(r["alreadyThere"], json!(0));
    let open = reviews(&f);
    assert_eq!(open.len(), 1);
    let names = [&open[0]["first"]["name"], &open[0]["second"]["name"]];
    assert!(names.contains(&&json!("Bun")), "{names:?}");
}

#[test]
fn different_balances_are_different_payments() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let file = |balance: &str| {
        format!("Date,Description,Amount,Balance\n2026-12-01,Pay,900.00,\n2026-12-13,Tea,-5.00,{balance}\n2026-12-20,Bus,-2.00,\n")
    };
    import(&f.1, bank, &file("895.00"), json!({}));
    let r = import(&f.1, bank, &file("695.00"), json!({}));
    assert_eq!(r["alreadyThere"], json!(0));
    let teas = reviews(&f)
        .iter()
        .filter(|m| m["first"]["name"] == "Tea")
        .count();
    assert_eq!(teas, 1);
}

#[test]
fn a_repeated_reference_proves_no_conflict() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let file = |a: &str, b: &str| {
        format!("Date,Description,Reference,Amount\n2026-12-13,Hotel,FT881,-{a}\n2026-12-13,Hotel fee,FT881,-{b}\n")
    };
    import(&f.1, bank, &file("80.00", "3.00"), json!({}));
    let r = import(&f.1, bank, &file("95.00", "4.00"), json!({}));
    assert_eq!(r["toReview"], json!(0));
}

#[test]
fn what_the_user_corrected_survives_whichever_entry_stays() {
    // One month in two files that say it differently. The user corrects the first or the second.
    for corrected in [0, 1] {
        let f = app_and_store();
        let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
        import(
            &f.1,
            bank,
            "Date,Description,Amount\n2026-12-13,SHOP 1,-5.00\n",
            json!({}),
        );
        import(
            &f.1,
            bank,
            "Date,Description,Amount\n2026-12-13,SHOP 2,-5.00\n",
            json!({}),
        );
        let open = reviews(&f)[0].clone();
        let ids = [&open["first"]["id"], &open["second"]["id"]];
        let set = json!({ "name": "Bakery", "amount": 6, "date": "2026-12-12", "category": "Fun", "note": "mine" });
        act(
            &f,
            "update_transaction",
            json!({ "id": ids[corrected], "set": set }),
        );
        act(
            &f,
            "set_excluded",
            json!({ "ids": [ids[corrected]], "value": "other" }),
        );
        act(
            &f,
            "update_transaction",
            json!({ "id": ids[1 - corrected], "set": { "note": "other note" } }),
        );
        act(
            &f,
            "confirm_matches",
            json!({ "ids": [reviews(&f)[0]["id"]] }),
        );
        let kept = found(&f, json!({}));
        assert_eq!(kept.len(), 1);
        let kept = &kept[0];
        assert_eq!(
            (
                &kept["name"],
                &kept["amount"],
                &kept["date"],
                &kept["category"],
                &kept["excluded"]
            ),
            (
                &json!("Bakery"),
                &json!(6.0),
                &json!("2026-12-12"),
                &json!("Fun"),
                &json!("other")
            ),
            "corrected: {corrected}"
        );
        let note = kept["note"].as_str().unwrap();
        assert!(
            note.contains("mine") && note.contains("other note"),
            "{note}"
        );
    }
}

#[test]
fn the_category_of_the_user_is_better_than_the_one_of_a_rule() {
    for chosen in [0, 1] {
        let f = app_and_store();
        let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
        for name in ["SHOP 1", "SHOP 2"] {
            let text = format!("Date,Description,Amount\n2026-12-13,{name},-5.00\n");
            import(&f.1, bank, &text, json!({}));
        }
        let open = reviews(&f)[0].clone();
        let ids = [&open["first"]["id"], &open["second"]["id"]];
        act(
            &f,
            "set_category",
            json!({ "ids": [ids[chosen]], "category": "Fun" }),
        );
        let rule = json!({ "contains": "shop", "category": "Shopping", "alsoOlder": true });
        act(&f, "save_rule", rule);
        let open = json!({ "ids": [reviews(&f)[0]["id"]] });
        act(&f, "confirm_matches", open);
        assert_eq!(found(&f, json!({}))[0]["category"], "Fun", "{chosen}");
    }
}

#[test]
fn a_transfer_always_counts_as_one_after_a_merge() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let savings = save_account(&f.0, &f.1, json!({ "name": "Savings", "type": "savings" }));
    let sent = typed(&f, bank, "2026-12-13", "", -50.0);
    act(
        &f,
        "link_transfer",
        json!({ "id": sent, "accountId": savings }),
    );
    import(
        &f.1,
        bank,
        "Date,Description,Amount\n2026-12-13,Move,-50.00\n",
        json!({}),
    );
    let open = reviews(&f)[0].clone();
    act(
        &f,
        "set_excluded",
        json!({ "ids": [open["second"]["id"]], "value": "other" }),
    );
    act(&f, "confirm_matches", json!({ "ids": [open["id"]] }));
    let wrong: i64 = sql(&f.1, |c| {
        let both = "SELECT COUNT(*) FROM fin_transactions WHERE transfer_id IS NOT NULL AND excluded IS NOT NULL";
        c.query_row(both, [], |r| r.get(0))
    })
    .unwrap();
    assert_eq!(wrong, 0);
}

#[test]
fn a_payment_after_the_typed_balance_stays_after_it_when_merged() {
    for extra_is_after in [true, false] {
        let f = app_and_store();
        let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
        import(
            &f.1,
            bank,
            "Date,Description,Amount\n2026-12-13,Tea,-5.00\n",
            json!({}),
        );
        import(
            &f.1,
            bank,
            "Date,Description,Amount\n2026-12-13,TEA,-5.00\n",
            json!({}),
        );
        let open = reviews(&f)[0].clone();
        let side = if extra_is_after { "second" } else { "first" };
        sql(&f.1, |c| {
            c.execute(
                "UPDATE fin_transactions SET after_anchor = 1 WHERE id = ?1",
                [open[side]["id"].as_i64()],
            )
        })
        .unwrap();
        act(&f, "confirm_matches", json!({ "ids": [open["id"]] }));
        let after: i64 = sql(&f.1, |c| {
            c.query_row("SELECT SUM(after_anchor) FROM fin_transactions", [], |r| {
                r.get(0)
            })
        })
        .unwrap();
        assert_eq!(after, 1);
    }
}

#[test]
fn what_checked_statements_list() {
    let file = |start, end, opening, closing| Checked {
        start,
        end,
        opening: Some(opening),
        closing: Some(closing),
    };
    // One after the other count as one; the first day of the first may be cut.
    let two = [file(1, 10, 5, 7), file(11, 20, 7, 9)];
    assert_eq!(covered(&two, None), [(2, 20)]);
    // One day between them: each alone, unless the balance stayed the same.
    let apart = [file(1, 10, 5, 7), file(12, 20, 8, 9)];
    assert_eq!(covered(&apart, None), [(2, 10), (13, 20)]);
    assert_eq!(
        covered(&[file(1, 10, 5, 7), file(15, 20, 7, 9)], None),
        [(2, 20)]
    );
    // One inside another keeps the end and balance of the longer one.
    assert_eq!(
        covered(
            &[file(1, 30, 5, 7), file(5, 10, 6, 6), file(40, 50, 7, 9)],
            None
        ),
        [(2, 50)]
    );
    // A typed balance before the start, equal to it.
    assert_eq!(covered(&[file(10, 20, 5, 7)], Some((3, 5))), [(4, 20)]);
    assert_eq!(covered(&[file(10, 20, 5, 7)], Some((3, 6))), [(11, 20)]);
    assert_eq!(covered(&[file(10, 20, 5, 7)], Some((10, 5))), [(11, 20)]);
}
