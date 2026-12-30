//! Scanned statements: what may reach the payments, and the ten invented scans.

use super::*;
use crate::scan::{Doubt, Picture, Scan, Variant};
use std::sync::Arc;
use zanto_core::tools::docs::pdf_table::Word;

/// A scanned page as typed-in words: two payments from 100.00 to 85.00.
fn typed_scan() -> Scan {
    let lines: [&[(&str, f64)]; 5] = [
        &[
            ("Date", 40.0),
            ("Description", 130.0),
            ("Amount", 400.0),
            ("Balance", 500.0),
        ],
        &[("Opening balance", 40.0), ("100.00", 500.0)],
        &[
            ("2026-11-03", 40.0),
            ("TEA", 130.0),
            ("-5.00", 400.0),
            ("95.00", 500.0),
        ],
        &[
            ("2026-11-05", 40.0),
            ("BOOKS", 130.0),
            ("-10.00", 400.0),
            ("85.00", 500.0),
        ],
        &[("Closing balance", 40.0), ("85.00", 500.0)],
    ];
    let words: Vec<Word> = lines
        .iter()
        .enumerate()
        .flat_map(|(i, line)| {
            line.iter().map(move |(text, x)| Word {
                page: 1,
                y: 100.0 + 20.0 * i as f64,
                x0: *x,
                x1: x + 5.0 * text.len() as f64,
                size: 8.0,
                text: text.to_string(),
            })
        })
        .collect();
    let doubt = Doubt {
        page: 1,
        y: 160.0,
        why: "Read in two ways: 10.00 or 18.00".into(),
    };
    Scan {
        variants: vec![Variant::typed(&words, vec![doubt])],
        pictures: vec![Picture {
            width: 600.0,
            height: 800.0,
            jpeg: "aGk=".into(),
        }],
    }
}

fn import_scan(f: &Finance, account: i64) -> Value {
    let args = json!({ "accountId": account, "choices": {} });
    let known = known(&f.1, &args).unwrap();
    let file = StatementFile::unread("scan.pdf").scanned(Ok(Arc::new(typed_scan())), &known);
    import_statement(&f.1, &file, &args, "user").unwrap()
}

#[test]
fn a_scan_counts_only_after_a_yes_for_every_payment_and_both_balances() {
    let (app, ds, dir) = app_and_store();
    let f = (app, ds, dir);
    let account = save_account(&f.0, &f.1, json!({ "name": "Everyday" }));
    let out = import_scan(&f, account);
    assert_eq!(out["scan"], true, "{out}");
    assert_eq!(out["imported"]["status"], "held", "{out}");
    let id = out["imported"]["statementId"].clone();
    let counted = || {
        ask(
            &f,
            "transactions",
            json!({ "filter": {}, "offset": 0, "limit": 100 }),
        )["rows"]
            .as_array()
            .unwrap()
            .len()
    };
    let statement = || ask(&f, "statement", json!({ "id": id }));
    assert_eq!(counted(), 0);

    let s = statement();
    assert_eq!(
        s["rows"][1]["doubt"], "Read in two ways: 10.00 or 18.00",
        "{s}"
    );
    assert_eq!(
        (
            s["rows"][0]["doubt"].as_str(),
            s["rows"][0]["place"].as_f64()
        ),
        (Some(""), Some(0.175))
    );
    assert!(
        ask(&f, "scan_page", json!({ "id": id, "page": 1 }))["image"]
            .as_str()
            .unwrap()
            .ends_with("aGk=")
    );

    // "Add anyway" changes nothing about it.
    let finish = |accept: bool| {
        f.0.action(
            &f.1,
            "finish_statement",
            json!({ "id": id, "accept": accept }),
        )
    };
    assert!(finish(true).unwrap_err().contains("every payment"));
    let yes = |row: usize| {
        act(
            &f,
            "confirm_statement_row",
            json!({ "id": s["rows"][row]["id"] }),
        )
    };
    yes(0);
    assert!(
        finish(true).unwrap_err().contains("every payment"),
        "one row is unconfirmed"
    );
    yes(1);
    assert!(
        finish(true).unwrap_err().contains("balance"),
        "no balance is confirmed"
    );
    act(
        &f,
        "confirm_statement_balance",
        json!({ "id": id, "which": "opening", "amount": 100 }),
    );
    assert!(
        finish(true).unwrap_err().contains("balance"),
        "one balance is missing"
    );
    act(
        &f,
        "confirm_statement_balance",
        json!({ "id": id, "which": "closing", "amount": 84 }),
    );
    assert_eq!(finish(true).unwrap_err(), "The balance doesn't add up yet.");
    assert_eq!(counted(), 0);
    act(
        &f,
        "confirm_statement_balance",
        json!({ "id": id, "which": "closing", "amount": 85 }),
    );
    assert_eq!(finish(false).unwrap()["added"], 2);
    assert_eq!(counted(), 2);
    assert_eq!(statement()["scan"], true, "it stays marked as from a scan");
}

/// A scan that was confirmed is a checked statement like any file.
#[test]
fn a_confirmed_scan_lists_its_days_like_a_file() {
    let f = app_and_store();
    let account = save_account(&f.0, &f.1, json!({ "name": "Everyday" }));
    typed(&f, account, "2026-11-04", "Novel", -10.2);
    let id = import_scan(&f, account)["imported"]["statementId"].clone();
    let rows = ask(&f, "statement", json!({ "id": id }))["rows"].clone();
    for row in rows.as_array().unwrap() {
        act(&f, "confirm_statement_row", json!({ "id": row["id"] }));
    }
    for (which, amount) in [("opening", 100), ("closing", 85)] {
        let args = json!({ "id": id, "which": which, "amount": amount });
        act(&f, "confirm_statement_balance", args);
    }
    assert_eq!(reviews(&f).len(), 0, "a held statement proves nothing");
    let done = act(&f, "finish_statement", json!({ "id": id }));
    assert_eq!(
        (&done["status"], &done["toReview"]),
        (&json!("verified"), &json!(1))
    );
    assert_eq!(reviews(&f)[0]["reason"], "statement");
}

/// The expected payments as (date, cents), with the words of the name.
type Payment = (String, i64, String);

/// Pairs of the best alignment; `None` on one side: lost or made up.
fn align(want: &[Payment], got: &[Payment]) -> Vec<(Option<usize>, Option<usize>)> {
    let cost = |a: &Payment, b: &Payment| {
        4 * i32::from(a.1 != b.1) + 3 * i32::from(a.0 != b.0) + 2 * i32::from(a.2 != b.2)
    };
    const GAP: i32 = 5;
    let (n, m) = (want.len(), got.len());
    let mut d = vec![vec![0; m + 1]; n + 1];
    for i in 0..=n {
        for j in 0..=m {
            d[i][j] = match (i, j) {
                (0, _) => GAP * j as i32,
                (_, 0) => GAP * i as i32,
                _ => (d[i - 1][j - 1] + cost(&want[i - 1], &got[j - 1]))
                    .min(d[i - 1][j] + GAP)
                    .min(d[i][j - 1] + GAP),
            };
        }
    }
    let (mut i, mut j, mut out) = (n, m, Vec::new());
    while i + j > 0 {
        if i > 0 && j > 0 && d[i][j] == d[i - 1][j - 1] + cost(&want[i - 1], &got[j - 1]) {
            (i, j) = (i - 1, j - 1);
            out.push((Some(i), Some(j)));
        } else if i > 0 && d[i][j] == d[i - 1][j] + GAP {
            i -= 1;
            out.push((Some(i), None));
        } else {
            j -= 1;
            out.push((None, Some(j)));
        }
    }
    out
}

/// Slow (the system reads each page): `cargo test -p zanto-desktop the_ten_scans -- --ignored --nocapture`.
#[test]
#[ignore]
#[cfg(target_os = "macos")]
fn the_ten_scans_have_no_wrong_amount_or_date_without_a_mark() {
    let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../testdata");
    let mut files: Vec<_> = std::fs::read_dir(data.join("scans"))
        .unwrap()
        .map(|f| f.unwrap().path())
        .collect();
    files.sort();
    let (mut total, mut unread, mut wrong, mut unmarked, mut names, mut balances, mut marked) =
        (0, 0, 0, 0, 0, 0, 0);
    for path in files {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let truth: Value = serde_json::from_slice(
            &std::fs::read(data.join(format!("scan-trial/{name}.json"))).unwrap(),
        )
        .unwrap();
        let (app, ds, dir) = app_and_store();
        let account = save_account(
            &app,
            &ds,
            json!({ "name": "A", "currency": truth["account_currency"], "type": truth["account_type"] }),
        );
        let f = (app, ds, dir);
        let args = json!({ "accountId": account, "choices": {} });
        let known = known(&f.1, &args).unwrap();
        let started = std::time::Instant::now();
        let bytes = std::fs::read(&path).unwrap();
        let file = StatementFile::read(&format!("{name}.pdf"), &bytes, None, &known);
        assert!(file.needs_scan());
        let file = file.scanned(crate::scan::scan(&bytes, None), &known);
        let out = import_statement(&f.1, &file, &args, "user").unwrap();
        let want: Vec<Payment> = truth["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                (
                    r["date"].as_str().unwrap().to_string(),
                    r["cents"].as_i64().unwrap(),
                    r["description"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        total += want.len();
        if !out["imported"].is_object() {
            unread += want.len();
            println!("{name}: not read: {} {}", out["problem"], out["asks"]);
            continue;
        }
        let id = out["imported"]["statementId"].clone();
        let s = ask(&f, "statement", json!({ "id": id }));
        let dec = if truth["account_currency"] == "KWD" {
            3
        } else {
            2
        };
        let cents = |v: &Value| amount_from_json(v, dec).unwrap();
        let rows = s["rows"].as_array().unwrap();
        let got: Vec<Payment> = rows
            .iter()
            .map(|r| {
                let amount = cents(&r["amount"]);
                let amount = match r["direction"].as_str() {
                    Some("in") => amount,
                    Some(_) => -amount,
                    None => 0,
                };
                (
                    r["date"].as_str().unwrap().to_string(),
                    amount,
                    r["description"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        let (mut bad, mut bad_unmarked, mut bad_names) = (0, 0, 0);
        for (a, b) in align(&want, &got) {
            let same = matches!((a, b), (Some(a), Some(b)) if want[a].0 == got[b].0 && want[a].1 == got[b].1);
            if !same {
                bad += 1;
                // A lost payment has no row to mark: only the balances show it.
                if b.is_some_and(|b| rows[b]["doubt"] == "") {
                    bad_unmarked += 1;
                }
                println!(
                    "  {name}: wanted {:?}, got {:?} [{}]",
                    a.map(|a| &want[a]),
                    b.map(|b| &got[b]),
                    b.map_or("lost", |b| rows[b]["doubt"].as_str().unwrap())
                );
            } else if let (Some(a), Some(b)) = (a, b) {
                let letters = |t: &str| {
                    t.chars()
                        .filter(|c| c.is_alphanumeric())
                        .collect::<String>()
                        .to_lowercase()
                };
                bad_names += usize::from(letters(&want[a].2) != letters(&got[b].2));
            }
        }
        let bad_balances = ["opening", "closing"]
            .iter()
            .filter(|k| {
                !s[**k].is_null() && cents(&s[**k]) != truth[format!("{k}_cents")].as_i64().unwrap()
            })
            .count();
        let missing = ["opening", "closing"]
            .iter()
            .filter(|k| s[**k].is_null())
            .count();
        let marks = rows.iter().filter(|r| r["doubt"] != "").count();
        println!("{name}: {} payments, {bad} wrong or lost ({bad_unmarked} unmarked), {bad_names} names, {marks} marked, {bad_balances} balances wrong, {missing} not found, {:.0?}", want.len(), started.elapsed());
        wrong += bad;
        unmarked += bad_unmarked;
        names += bad_names;
        balances += bad_balances;
        marked += marks;
    }
    println!("TOTAL: {total} payments, {unread} not read, {wrong} wrong or lost, {unmarked} wrong and unmarked, {names} names wrong, {marked} marked, {balances} balances wrong");
    assert_eq!(unmarked, 0);
}
