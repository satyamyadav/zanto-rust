//! Every answer has the shape that the window expects. The fixtures are checked against
//! `ipc.ts` by TypeScript, and here against real answers.

use super::*;
use std::collections::{BTreeMap, BTreeSet};

type Shape = BTreeMap<String, BTreeSet<&'static str>>;

/// Each path of a value, such as `.rows[].name`, with the types found there.
fn shape(v: &Value) -> Shape {
    fn walk(path: String, v: &Value, out: &mut Shape) {
        let name = match v {
            Value::Null => "null",
            Value::Bool(_) => "bool",
            Value::Number(_) => "number",
            Value::String(_) => "string",
            Value::Array(items) => {
                items
                    .iter()
                    .for_each(|item| walk(format!("{path}[]"), item, out));
                "array"
            }
            Value::Object(fields) => {
                fields
                    .iter()
                    .for_each(|(key, v)| walk(format!("{path}.{key}"), v, out));
                "object"
            }
        };
        out.entry(path).or_default().insert(name);
    }
    let mut out = Shape::new();
    walk(String::new(), v, &mut out);
    out
}

/// Null by the types of `ipc.ts`, but never in the fixtures.
const NULL_TOO: [&str; 4] = [
    ".category",
    ".question.typed",
    ".others.categories[]",
    ".closing",
];

/// Something for every field and list of the answers.
fn full() -> Finance {
    let f = app_and_store();
    let [bank, card, euro] = [
        ("Bank", "checking", "USD"),
        ("Card", "credit", "USD"),
        ("Euro", "checking", "EUR"),
    ]
    .map(|(name, kind, currency)| {
        save_account(
            &f.0,
            &f.1,
            json!({ "name": name, "type": kind, "currency": currency }),
        )
    });
    act(
        &f,
        "save_money_settings",
        json!({ "currency": "USD", "monthlyIncome": 1000 }),
    );
    act(&f, "save_rate", json!({ "from": "EUR", "rate": 1.1 }));
    import(&f.1, bank, NOVEMBER, json!({}));
    let balance = json!({ "amount": 1, "date": "2026-11-20" });
    let bank_now = json!({ "id": bank, "name": "Bank", "type": "checking", "currency": "USD", "balance": balance });
    act(&f, "save_account", bank_now);
    let later = "Opening balance,999.00\nDate,Description,Debit,Credit,Balance\n05/12/2026,Tea,1.00,,998.00\n";
    // Maybe the same as a printed one, once typed later and once before.
    typed(&f, bank, "2026-11-14", "Film", -10.0);
    typed(&f, bank, "2026-12-06", "Tea", -1.0);
    import(&f.1, bank, later, json!({}));
    typed(&f, euro, &today(), "Bahn", -3.0);
    for (i, category) in [
        "Home", "Fun", "Fees", "Gifts", "Travel", "Health", "Shopping",
    ]
    .iter()
    .enumerate()
    {
        for day in [130, 100, 70, 40, 10] {
            let id = typed(&f, bank, &days_ago(&f, day), category, -10.0 - i as f64);
            act(
                &f,
                "set_category",
                json!({ "ids": [id], "category": category }),
            );
        }
        let now = typed(&f, bank, &today(), category, -500.0 - i as f64);
        act(
            &f,
            "set_category",
            json!({ "ids": [now], "category": category }),
        );
    }
    act(
        &f,
        "save_budget",
        json!({ "category": "Fun", "currency": "USD", "limit": 9 }),
    );
    act(
        &f,
        "save_rule",
        json!({ "contains": "fun", "category": "Fun", "alsoOlder": false }),
    );
    for (id, name) in [(bank, "To card"), (card, "Unknown")] {
        typed(&f, id, &today(), name, -7.0);
    }
    let sent = found(&f, json!({ "text": "to card" }))[0]["id"].clone();
    act(
        &f,
        "link_transfer",
        json!({ "id": sent, "accountId": card }),
    );
    let lent = typed(&f, bank, &today(), "Lent", -7.0);
    act(
        &f,
        "set_excluded",
        json!({ "ids": [lent], "value": "other" }),
    );
    let goal = json!({ "name": "Trip", "kind": "savings", "accountId": bank, "target": 100_000, "targetDate": "2099-01-01" });
    act(&f, "save_goal", goal);
    let unread = format!("{BROKEN}Rounding,0.40\n");
    import(&f.1, bank, &unread, json!({}));
    f
}

#[test]
fn every_answer_has_the_shape_the_window_expects() {
    let f = full();
    let this_month = json!({ "month": &today()[..7] });
    let held = find(
        &ask(&f, "statements", json!({}))["statements"],
        "status",
        "held",
    );
    let queries = [
        ("accounts", json!({})),
        ("budgets", this_month.clone()),
        ("categories", json!({})),
        ("changes", json!({})),
        ("goals", json!({})),
        ("money_settings", json!({})),
        ("overview", this_month),
        ("reviews", json!({})),
        ("rules", json!({})),
        ("statement", json!({ "id": held["id"] })),
        ("statements", json!({})),
        ("subscriptions", json!({})),
        (
            "transactions",
            json!({ "filter": {}, "offset": 0, "limit": 200 }),
        ),
    ];
    let mut wrong = Vec::new();
    for (query, args) in queries {
        let path = format!(
            "{}/../contract/fixtures/finance/{query}.json",
            env!("CARGO_MANIFEST_DIR")
        );
        let fixture: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        // Its id is one of the mock's.
        if query != "statement" {
            ask(&f, query, fixture["args"].clone());
        }
        let (want, got) = (shape(&fixture["answer"]), shape(&ask(&f, query, args)));
        for path in want.keys().filter(|path| !got.contains_key(*path)) {
            wrong.push(format!("{query}{path} is missing"));
        }
        for (path, types) in &got {
            let Some(want) = want.get(path) else {
                // The fixture of the overview has no gap; `accounts` checks their fields.
                if query != "overview" || !path.starts_with(".quality.gaps[]") {
                    wrong.push(format!("{query}{path} is extra"));
                }
                continue;
            };
            for t in types.difference(want) {
                if *t != "null" || !NULL_TOO.iter().any(|end| path.ends_with(end)) {
                    wrong.push(format!("{query}{path} is {t}, not {want:?}"));
                }
            }
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// `ReadFile` and `Imported` of `ipc.ts` have no example file.
#[test]
fn a_read_file_has_the_shape_the_window_expects() {
    let f = app_and_store();
    let bank = save_account(&f.0, &f.1, json!({ "name": "Bank" }));
    let args = json!({ "accountId": bank, "choices": { "dayFirst": true }, "balances": null });
    let known = known(&f.1, &args).unwrap();
    let file = StatementFile::read("made-up.csv", BROKEN.as_bytes(), None, &known);
    let answer = import_statement(&f.1, &file, &args, "user").unwrap();
    let keys = |v: &Value| {
        v.as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(
        keys(&answer),
        "account amountColumns asks choices columns currency dateOrders feeRow file imported kinds layoutId looksLike otherCurrencies problem \
         result sameDay sameIn sample suggestedAccountId takenBackRows totalRows unclearAmount unsignedRow unusedColumns"
    );
    assert_eq!(
        keys(&answer["result"]),
        "beforeBalance break closing end moneyIn moneyOut notes opening openingConfirmed pending rows start status"
    );
    assert_eq!(
        keys(&answer["result"]["break"]),
        "expected line printed row rowId"
    );
    assert_eq!(
        keys(&answer["result"]["rows"][0]),
        "amount date description direction"
    );
    assert_eq!(
        keys(&answer["imported"]),
        "added alreadyThere categorized change sameEndAs statementId status toReview"
    );
    assert_eq!(
        answer["choices"],
        json!({ "columns": { "date": 0, "description": 1, "debit": 2, "credit": 3, "balance": 4 }, "dayFirst": true, "decimal": "." })
    );
    let problem = import_statement(&f.1, &file, &args, "user").unwrap();
    assert_eq!(
        (keys(&problem), keys(&problem["problem"])),
        ("problem".into(), "code text".into())
    );
}
