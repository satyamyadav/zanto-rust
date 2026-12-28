//! The tools that change something. Small changes that can be undone run at once; the others
//! ask first, and ask again if what they showed changed meanwhile.

use super::*;
use serde_json::Number;

const NOTHING: &str = "Nothing was changed.";

/// What a question shows, and everything that must still be the same after the yes.
struct Asked {
    text: String,
    state: String,
}

impl From<String> for Asked {
    fn from(text: String) -> Self {
        Asked {
            state: text.clone(),
            text,
        }
    }
}

async fn confirm(turn: &Turn, text: String, yes: &str) -> Result<(), ToolError> {
    let ask = Ask::Confirm {
        text,
        yes: yes.into(),
        no: "Cancel".into(),
    };
    match turn.interactor.ask(Some(turn), ask).await {
        Answer::Yes => Ok(()),
        _ => Err(error(format!("The user said no. {NOTHING}"))),
    }
}

/// After an operation: which answer did it.
fn mark(env: &Env, turn: &Turn, operation: Option<i64>) -> Result<(), ToolError> {
    if let Some(id) = operation {
        sql(env.data, |c| {
            c.execute(
                "UPDATE fin_operations SET turn_id = ?2 WHERE id = ?1",
                params![id, turn.turn_id],
            )
        })
        .map_err(error)?;
    }
    Ok(())
}

fn stopped(turn: &Turn) -> Result<(), ToolError> {
    match turn.cancel.stopped() {
        true => Err(error(format!("Stopped by the user. {NOTHING}"))),
        false => Ok(()),
    }
}

/// One change in Finance that can be undone. `ask`: the question, also after a web page.
/// `summary`: what the change card and the model read.
async fn change(
    env: &Env<'_>,
    turn: &Turn,
    ask: bool,
    yes: &str,
    summary: String,
    describe: impl Fn(&Connection, &str) -> Res<Asked>,
    act: impl Fn(&Connection, &str) -> Res<()>,
) -> ToolResult {
    let ask = ask || turn.flags.outside();
    for _ in 0..3 {
        let shown = env.read(&describe)?;
        if ask {
            confirm(turn, shown.text.clone(), yes).await?;
        }
        stopped(turn)?;
        let (operation, done) = undo::recorded(env.data, "ai", &summary, || {
            in_one_go(env.data, |c, ws| {
                if ask && describe(c, ws)?.state != shown.state {
                    return Ok(false);
                }
                act(c, ws)?;
                Ok(true)
            })
        })
        .map_err(error)?;
        if !done.map_err(|e| error(format!("{e} {NOTHING}")))? {
            continue;
        }
        mark(env, turn, operation)?;
        let Some(id) = operation else {
            return Ok(format!("{NOTHING} It is already so."));
        };
        let data = json!({ "operationId": id, "text": summary });
        card(turn, BlockKind::Change, summary.clone(), data);
        return Ok(format!("Done: {summary}. The user can undo it."));
    }
    Err(error(format!("The data keeps changing. {NOTHING}")))
}

fn number(n: &Number, currency: &str) -> Result<(Value, String), ToolError> {
    let dec = decimals(currency);
    let minor = amount_from_json(&Value::Number(n.clone()), dec).map_err(error)?;
    let shown = format!("{} {currency}", signed(minor, dec));
    Ok((Value::Number(n.clone()), shown))
}

fn date_or_today(given: &Option<String>) -> Result<String, ToolError> {
    match given {
        Some(d) => valid_date(d).map_err(error),
        None => Ok(today()),
    }
}

/// The named account, or the only one. Otherwise the user chooses in a form: a question in
/// words would make them type the name.
async fn pick_account(
    env: &Env<'_>,
    turn: &Turn,
    given: Option<&str>,
) -> Result<(i64, String), ToolError> {
    let named = given.map(|name| account_named(env, name));
    if let Some(Ok(found)) = named {
        return Ok(found);
    }
    let mut open = env.read(|c, ws| Ok(load_accounts(c, ws)?))?;
    open.retain(|a| !a.closed);
    match (open.as_slice(), named) {
        ([one], None) => return Ok((one.id, one.currency.clone())),
        ([] | [_], Some(Err(unknown))) => return Err(unknown),
        ([], _) => return Err(error(format!("There is no account yet. {NOTHING}"))),
        _ => {}
    }
    let ask = Ask::Form {
        title: "Which account?".into(),
        fields: vec![Field {
            name: "account".into(),
            label: "Account".into(),
            kind: FieldKind::Choice,
            required: true,
            options: open.iter().map(|a| a.name.clone()).collect(),
        }],
        place: Default::default(),
    };
    if let Answer::Form(values) = turn.interactor.ask(Some(turn), ask).await {
        if let Some(a) = open.iter().find(|a| values["account"] == a.name.as_str()) {
            return Ok((a.id, a.currency.clone()));
        }
    }
    Err(error(format!(
        "The user didn't choose an account. {NOTHING} Don't ask again."
    )))
}

pub(crate) async fn add_transaction(env: &Env<'_>, turn: &Turn, a: AddTransaction) -> ToolResult {
    let (account, currency) = pick_account(env, turn, a.account.as_deref()).await?;
    let category = a.category.as_deref().map(|c| category_named(env, c));
    let category = category.transpose()?;
    let (amount, shown) = number(&a.amount, &currency)?;
    let date = date_or_today(&a.date)?;
    let direction = match a.direction {
        Direction::Out => "out",
        Direction::In => "in",
    };
    let args = json!({ "accountId": account, "direction": direction, "name": a.name, "amount": amount,
        "date": date, "category": category, "note": a.note });
    let summary = format!("Added: {}, {direction} {shown}, {date}", cut(&a.name));
    let text = format!("Add this payment?\n{summary}");
    change(
        env,
        turn,
        false,
        "Add",
        summary,
        |_, _| Ok(text.clone().into()),
        |c, ws| ledger::add(c, ws, &args).map(drop),
    )
    .await
}

pub(crate) async fn add_transfer(env: &Env<'_>, turn: &Turn, a: AddTransfer) -> ToolResult {
    let (from, currency) = account_named(env, &a.from_account)?;
    let (to, other) = account_named(env, &a.to_account)?;
    if from == to {
        return Err(error(format!("Choose two different accounts. {NOTHING}")));
    }
    let (amount, shown) = number(&a.amount, &currency)?;
    let arrives = a
        .to_amount
        .as_ref()
        .map(|n| number(n, &other))
        .transpose()?;
    let date = date_or_today(&a.date)?;
    let summary = format!(
        "Added a transfer of {shown} from {} to {}, {date}",
        a.from_account, a.to_account
    );
    let text = format!("Add this transfer?\n{summary}");
    let out = json!({ "accountId": from, "direction": "out", "name": format!("Transfer to {}", a.to_account),
        "amount": amount, "date": date });
    change(
        env,
        turn,
        false,
        "Add",
        summary,
        |_, _| Ok(text.clone().into()),
        |c, ws| {
            let id = ledger::add(c, ws, &out)?["id"].clone();
            let link = json!({ "id": id, "accountId": to,
                "otherAmount": arrives.as_ref().map(|a| a.0.clone()) });
            link_transfer(c, ws, &link).map(drop)
        },
    )
    .await
}

#[derive(Clone, Copy)]
enum Listed {
    Payment,
    Account,
    Pair,
}

/// Whether a result of this chat, or the page the user is on, showed this id. Names can't
/// fake it: a row starts its line, and an account's id is the last "(id " of its line.
fn was_shown(turn: &Turn, kind: Listed, id: i64) -> bool {
    turn.has_seen(|tool, text| {
        if tool == "looking_at" {
            let page: Value = serde_json::from_str(text).unwrap_or_default();
            let key = match kind {
                Listed::Payment => "ids",
                Listed::Account => "accountIds",
                Listed::Pair => return false,
            };
            return [&page[key], &page["filter"][key]]
                .iter()
                .any(|ids| ids.as_array().is_some_and(|a| a.contains(&json!(id))));
        }
        let row = |mark: &str| {
            let start = format!("id {id}{mark}");
            text.lines().any(|line| line.starts_with(&start))
        };
        match (kind, tool) {
            (Listed::Payment, "find_transactions") => row(" |"),
            (Listed::Pair, "list_reviews") => row(":"),
            (Listed::Account, "finance_facts") => text.lines().any(|line| {
                line.starts_with("- ")
                    && line
                        .rsplit_once("(id ")
                        .is_some_and(|(_, rest)| rest.starts_with(&format!("{id},")))
            }),
            _ => false,
        }
    })
}

/// Models make up ids. Before anything changes by id, the chat must have shown it.
fn shown(turn: &Turn, kind: Listed, ids: &[i64]) -> Result<(), ToolError> {
    let Some(id) = ids.iter().find(|id| !was_shown(turn, kind, **id)) else {
        return Ok(());
    };
    let tool = match kind {
        Listed::Payment => "find_transactions",
        Listed::Account => "finance_facts",
        Listed::Pair => "list_reviews",
    };
    Err(error(format!(
        "Nothing in this chat has shown id {id}. Call {tool} first and take the id from it. {NOTHING}"
    )))
}

/// The payments of `ids` that exist, one line each.
fn lines(c: &Connection, ws: &str, ids: &[i64]) -> Res<(Vec<i64>, Vec<String>)> {
    let rows = Found::by_ids(ws, ids).to_json(c, 0, -1)?;
    let found = rows.iter().filter_map(|r| r["id"].as_i64()).collect();
    let lines = rows.iter().map(|r| {
        let text = |key: &str| cut(r[key].as_str().unwrap_or(""));
        format!(
            "{} {} {} {} ({}, {}){}",
            text("date"),
            text("name"),
            text("direction"),
            money(&r["amount"], &text("currency")),
            r["category"].as_str().unwrap_or("no category"),
            text("account"),
            if r["transfer"].is_object() {
                ", transfer"
            } else {
                ""
            },
        )
    });
    Ok((found, lines.collect()))
}

fn question(title: &str, lines: &[String]) -> Asked {
    let mut text = format!("{title}\n{}", lines[..lines.len().min(10)].join("\n"));
    if lines.len() > 10 {
        text += &format!("\n… and {} more", lines.len() - 10);
    }
    Asked {
        text,
        state: format!("{title}\n{}", lines.join("\n")),
    }
}

fn payments_word(n: usize) -> String {
    format!("{n} {}", if n == 1 { "payment" } else { "payments" })
}

fn existing(env: &Env, ids: &[i64]) -> Result<Vec<i64>, ToolError> {
    let found = env.read(|c, ws| Ok(lines(c, ws, ids)?.0))?;
    match found.is_empty() {
        true => Err(error(format!(
            "None of these ids exist. Use find_transactions to get ids. {NOTHING}"
        ))),
        false => Ok(found),
    }
}

fn some_of(found: usize, asked: &[i64]) -> String {
    let asked = asked.iter().collect::<HashSet<_>>().len();
    match found == asked {
        true => payments_word(found),
        false => format!("{found} of {asked} payments (the other ids don't exist)"),
    }
}

pub(crate) async fn change_transactions(
    env: &Env<'_>,
    turn: &Turn,
    a: ChangeTransactions,
) -> ToolResult {
    shown(turn, Listed::Payment, &a.ids)?;
    let ids = existing(env, &a.ids)?;
    let set = a.set;
    let mut fields = serde_json::Map::new();
    let mut what = Vec::new();
    let account = set.account.as_deref().map(|n| account_named(env, n));
    let account = account.transpose()?;
    if let Some((id, _)) = &account {
        fields.insert("accountId".into(), json!(id));
        what.push(format!("account {}", set.account.as_deref().unwrap_or("")));
    }
    if let Some(category) = &set.category {
        match category.eq_ignore_ascii_case("none") {
            true => {
                fields.insert("category".into(), Value::Null);
                what.push("no category".into());
            }
            false => {
                let name = category_named(env, category)?;
                what.push(format!("category {name}"));
                fields.insert("category".into(), json!(name));
            }
        }
    }
    if let Some(name) = &set.name {
        fields.insert("name".into(), json!(name));
        what.push(format!("name {}", cut(name)));
    }
    if let Some(note) = &set.note {
        fields.insert("note".into(), json!(note));
        what.push("a new note".into());
    }
    if let Some(date) = &set.date {
        let date = valid_date(date).map_err(error)?;
        what.push(format!("date {date}"));
        fields.insert("date".into(), json!(date));
    }
    if let Some(amount) = &set.amount {
        fields.insert("amount".into(), Value::Number(amount.clone()));
        let currency = env.read(|c, ws| Ok(payment(c, ws, ids[0])?.currency))?;
        what.push(format!("amount {}", number(amount, &currency)?.1));
    }
    match set.excluded {
        Some(true) => what.push("not counted".into()),
        Some(false) => what.push("counted again".into()),
        None => {}
    }
    if what.is_empty() {
        return Err(error(format!("Say what to change. {NOTHING}")));
    }
    let imported: bool = env.read(|c, ws| {
        let all = Found::by_ids(ws, &ids).read(c, "source", "", |r| r.get::<_, String>(0))?;
        Ok(all.iter().any(|s| s != "manual"))
    })?;
    let printed = set.amount.is_some() || set.date.is_some() || account.is_some();
    let ask = ids.len() > 1 || (imported && printed);
    let what = what.join(", ");
    let summary = format!("Changed {}: {what}", some_of(ids.len(), &a.ids));
    let title = format!("Change these {} to: {what}?", payments_word(ids.len()));
    change(
        env,
        turn,
        ask,
        "Change",
        summary,
        |c, ws| Ok(question(&title, &lines(c, ws, &ids)?.1)),
        |c, ws| {
            if !fields.is_empty() {
                for id in &ids {
                    ledger::update(c, ws, &json!({ "id": id, "set": fields }))?;
                }
            }
            // `update` keeps the category if it is null.
            if fields.get("category") == Some(&Value::Null) {
                set_category(c, ws, &json!({ "ids": ids, "category": null }))?;
            }
            if let Some(excluded) = set.excluded {
                let value = excluded.then_some("other");
                set_excluded(c, ws, &json!({ "ids": ids, "value": value }))?;
            }
            Ok(())
        },
    )
    .await
}

pub(crate) async fn delete_transactions(
    env: &Env<'_>,
    turn: &Turn,
    a: DeleteTransactions,
) -> ToolResult {
    shown(turn, Listed::Payment, &a.ids)?;
    let ids = existing(env, &a.ids)?;
    let summary = format!("Deleted {}", some_of(ids.len(), &a.ids));
    let title = format!(
        "Delete {}? A transfer goes with both its sides.",
        payments_word(ids.len())
    );
    change(
        env,
        turn,
        true,
        "Delete",
        summary,
        |c, ws| Ok(question(&title, &lines(c, ws, &ids)?.1)),
        |c, ws| ledger::delete(c, ws, &json!({ "ids": ids })).map(drop),
    )
    .await
}

pub(crate) async fn set_budget(env: &Env<'_>, turn: &Turn, a: SetBudget) -> ToolResult {
    let category = category_named(env, &a.category)?;
    let currency = match &a.currency {
        Some(c) => currency_code(c).map_err(error)?,
        None => env.read(|c, ws| Ok(main_currency(c, ws)?))?,
    };
    let remove = a.remove == Some(true);
    let all = env.query("budgets", json!({ "month": &today()[..7] }))?;
    let old = all["budgets"].as_array().and_then(|all| {
        all.iter()
            .find(|b| b["category"] == json!(category) && b["currency"] == json!(currency))
    });
    let (args, summary) = if remove {
        let old =
            old.ok_or_else(|| error(format!("{category} has no budget in {currency}. {NOTHING}")))?;
        let summary = format!(
            "Removed the budget of {} for {category}",
            money(&old["limit"], &currency)
        );
        (json!({ "id": old["id"] }), summary)
    } else {
        let limit = a
            .limit
            .as_ref()
            .ok_or_else(|| error(format!("Say the limit. {NOTHING}")))?;
        let (limit, shown) = number(limit, &currency)?;
        let args = json!({ "category": category, "currency": currency, "limit": limit });
        (args, format!("Budget for {category}: {shown} a month"))
    };
    let text = format!("{summary}?");
    change(
        env,
        turn,
        remove,
        if remove { "Remove" } else { "Save" },
        summary,
        |_, _| Ok(text.clone().into()),
        |c, ws| match remove {
            true => delete_row(c, ws, "fin_budgets", "budget", &args).map(drop),
            false => save_budget(c, ws, &args).map(drop),
        },
    )
    .await
}

pub(crate) async fn set_goal(env: &Env<'_>, turn: &Turn, a: SetGoal) -> ToolResult {
    let all = env.query("goals", json!({}))?;
    let all = all["goals"].as_array().cloned().unwrap_or_default();
    let wanted = a.name.trim().to_lowercase();
    let old = all
        .iter()
        .find(|g| g["name"].as_str().unwrap_or("").to_lowercase() == wanted);
    let names: Vec<&str> = all.iter().filter_map(|g| g["name"].as_str()).collect();
    let names = names.join(", ");
    let remove = a.remove == Some(true);
    let (args, summary) = if remove {
        let old = old.ok_or_else(|| {
            error(format!(
                "There is no goal \"{}\". Goals: {names}. {NOTHING}",
                a.name
            ))
        })?;
        (
            json!({ "id": old["id"] }),
            format!("Removed the goal {}", a.name),
        )
    } else {
        let mut args = match old {
            Some(g) => json!({ "id": g["id"], "name": g["name"], "kind": g["kind"],
                "accountId": g["accountId"], "target": g["target"], "targetDate": g["targetDate"] }),
            None => json!({ "name": a.name }),
        };
        if let Some(kind) = a.kind {
            args["kind"] = json!(match kind {
                GoalKind::Save => "savings",
                GoalKind::Payoff => "debt",
            });
        }
        if let Some(name) = &a.account {
            args["accountId"] = json!(account_named(env, name)?.0);
        }
        if let Some(target) = &a.target {
            args["target"] = json!(target);
        }
        if let Some(date) = &a.target_date {
            args["targetDate"] = json!(valid_date(date).map_err(error)?);
        }
        if args["kind"].is_null() || args["accountId"].is_null() || args["target"].is_null() {
            return Err(error(format!(
                "A new goal needs kind, account and target. Goals: {names}. {NOTHING}"
            )));
        }
        let verb = if old.is_some() { "Changed" } else { "Added" };
        let currency = env.read(|c, ws| {
            let id = args["accountId"].as_i64().unwrap_or(0);
            Ok(account(c, ws, id)?.currency)
        })?;
        let target = money(&args["target"], &currency);
        (args, format!("{verb} the goal {}, target {target}", a.name))
    };
    let text = format!("{summary}?");
    change(
        env,
        turn,
        remove,
        if remove { "Remove" } else { "Save" },
        summary,
        |_, _| Ok(text.clone().into()),
        |c, ws| match remove {
            true => delete_row(c, ws, "fin_goals", "goal", &args).map(drop),
            false => save_goal(c, ws, &args).map(drop),
        },
    )
    .await
}

pub(crate) async fn add_category(env: &Env<'_>, turn: &Turn, a: AddCategory) -> ToolResult {
    let kind = match a.kind {
        CategoryType::Expense => "expense",
        CategoryType::Income => "income",
    };
    let args = json!({ "name": a.name, "type": kind });
    let summary = format!("Added the {kind} category {}", a.name);
    let text = format!("{summary}?");
    change(
        env,
        turn,
        false,
        "Add",
        summary,
        |_, _| Ok(text.clone().into()),
        |c, ws| save_category(c, ws, &args).map(drop),
    )
    .await
}

pub(crate) async fn add_rule(env: &Env<'_>, turn: &Turn, a: AddRule) -> ToolResult {
    let category = category_named(env, &a.category)?;
    let contains = a.contains.trim().to_lowercase();
    if contains.is_empty() {
        return Err(error(format!("Give a part of the name. {NOTHING}")));
    }
    let older_ids = |c: &Connection, ws: &str| {
        let id = category_id(c, ws, &category)?;
        older(c, ws, &contains, id)
    };
    let count = env.read(older_ids)?.len();
    let args = json!({ "contains": contains, "category": category, "alsoOlder": a.also_older });
    let mut summary = format!("Rule: payments with \"{contains}\" get the category {category}");
    if a.also_older {
        summary += &format!(", also {count} older ones");
    }
    change(
        env,
        turn,
        a.also_older,
        "Change",
        summary.clone(),
        |c, ws| {
            let ids = older_ids(c, ws)?;
            Ok(question(&format!("{summary}?"), &lines(c, ws, &ids)?.1))
        },
        |c, ws| save_rule(c, ws, &args).map(drop),
    )
    .await
}

pub(crate) async fn save_account_tool(env: &Env<'_>, turn: &Turn, a: SaveAccount) -> ToolResult {
    let accounts = env.query("accounts", json!({}))?;
    let accounts = accounts["accounts"].as_array().cloned().unwrap_or_default();
    if let Some(id) = a.id {
        shown(turn, Listed::Account, &[id])?;
    }
    let old = match a.id {
        Some(id) => Some(
            accounts
                .iter()
                .find(|x| x["id"] == json!(id))
                .ok_or_else(|| {
                    let names: Vec<String> = accounts
                        .iter()
                        .map(|x| format!("{} (id {})", x["name"].as_str().unwrap_or(""), x["id"]))
                        .collect();
                    error(format!(
                        "There is no account with id {id}. Accounts: {}. {NOTHING}",
                        names.join(", ")
                    ))
                })?,
        ),
        None => None,
    };
    let kept = |key: &str| old.map_or(Value::Null, |o| o[key].clone());
    let name = a.name.clone().map_or_else(|| kept("name"), |n| json!(n));
    let kind = match a.kind {
        Some(AccountType::Checking) => json!("checking"),
        Some(AccountType::Savings) => json!("savings"),
        Some(AccountType::Credit) => json!("credit"),
        Some(AccountType::Cash) => json!("cash"),
        None if old.is_some() => kept("type"),
        None => json!("checking"),
    };
    let currency = match &a.currency {
        Some(c) => currency_code(c).map_err(error)?,
        None => match old {
            Some(o) => o["currency"].as_str().unwrap_or("").to_string(),
            None => env.read(|c, ws| Ok(main_currency(c, ws)?))?,
        },
    };
    let Some(shown_name) = name.as_str().map(cut) else {
        return Err(error(format!("A new account needs a name. {NOTHING}")));
    };
    let mut args = json!({ "id": a.id, "name": name, "type": kind, "currency": currency });
    let mut summary = match old {
        Some(_) => format!("Changed the account {shown_name} ({currency})"),
        None => format!("Added the account {shown_name} ({currency})"),
    };
    let mut before = String::new();
    if let Some(balance) = &a.balance {
        let (amount, shown) = number(balance, &currency)?;
        let date = date_or_today(&a.balance_date)?;
        args["balance"] = json!({ "amount": amount, "date": date });
        summary += &format!(", balance {shown} on {date}");
        if let Some(o) = old {
            before = format!("\nBalance now: {}", money(&o["balance"], &currency));
        }
    }
    let asks = a.balance.is_some();
    let id = a.id;
    change(
        env,
        turn,
        asks,
        "Save",
        summary.clone(),
        |c, ws| {
            // The balance can have moved since it was shown.
            let now = match id {
                Some(id) => balances(c, ws, &today())?.get(&id).copied(),
                None => None,
            };
            let text = format!("{summary}?{before}");
            Ok(Asked {
                state: format!("{text} {now:?}"),
                text,
            })
        },
        |c, ws| save_account(c, ws, &args).map(drop),
    )
    .await
}

pub(crate) async fn import_statement_tool(
    env: &Env<'_>,
    turn: &Turn,
    a: ImportStatement,
) -> ToolResult {
    let (account, _) = account_named(env, &a.account)?;
    let path = std::path::PathBuf::from(&a.path);
    let args = json!({ "accountId": account, "choices": {}, "balances": null });
    for _ in 0..3 {
        let known = known(env.data, &args).map_err(error)?;
        let file = crate::ipc::finance::read_file(env.picked, path.clone(), None, known)
            .await
            .map_err(|e| {
                error(format!(
                    "{} {NOTHING}",
                    e.trim_end_matches('.').to_string() + "."
                ))
            })?;
        let preview = preview_statement(env.data, &file, &args).map_err(error)?;
        let by_hand = "Tell the user to import it on the Import page.";
        if let Some(problem) = preview["problem"]["text"].as_str() {
            return Err(error(format!("{problem} {NOTHING}")));
        }
        if preview["asks"].as_array().is_some_and(|a| !a.is_empty()) {
            return Err(error(format!(
                "zanto has questions about this file. {by_hand} {NOTHING}"
            )));
        }
        let result = &preview["result"];
        let rows = result["rows"].as_array().map_or(0, Vec::len);
        let text = format!(
            "Import {} into {}?\n{} from {} to {}",
            preview["file"].as_str().unwrap_or("this file"),
            a.account,
            payments_word(rows),
            result["start"].as_str().unwrap_or(""),
            result["end"].as_str().unwrap_or(""),
        );
        confirm(turn, text.clone(), "Import").await?;
        stopped(turn)?;
        // Looked at again: the data may have changed meanwhile.
        if preview_statement(env.data, &file, &args).map_err(error)? != preview {
            continue;
        }
        let answer = import_statement(env.data, &file, &args, "ai").map_err(error)?;
        let done = &answer["imported"];
        if !done.is_object() {
            return Err(error(format!(
                "The file wasn't imported. {by_hand} {NOTHING}"
            )));
        }
        let operation = done["change"].as_i64();
        mark(env, turn, operation)?;
        let summary = match done["status"].as_str() {
            Some("held") => format!(
                "The statement is held: none of its {} is counted until the user checks it on the Import page",
                payments_word(rows)
            ),
            _ => format!(
                "Imported into {}: {} added, {} already there, {} to review",
                a.account, done["added"], done["alreadyThere"], done["toReview"]
            ),
        };
        if let Some(id) = operation {
            let data = json!({ "operationId": id, "text": summary });
            card(turn, BlockKind::Change, summary.clone(), data);
        }
        return Ok(format!("{summary}. The file had {}.", payments_word(rows)));
    }
    Err(error(format!("The data keeps changing. {NOTHING}")))
}

pub(crate) async fn answer_review(env: &Env<'_>, turn: &Turn, a: AnswerReview) -> ToolResult {
    let open = |c: &Connection, ws: &str| -> Res<Value> {
        let all = matching::list_reviews(c, ws)?;
        let pairs = all["matches"].as_array().cloned().unwrap_or_default();
        let found = pairs.iter().find(|m| m["id"] == json!(a.id)).cloned();
        found.ok_or_else(|| {
            let ids: Vec<String> = pairs.iter().map(|m| m["id"].to_string()).collect();
            format!(
                "There is no open pair with id {}. Open ids: {}. {NOTHING}",
                a.id,
                ids.join(", ")
            )
            .into()
        })
    };
    shown(turn, Listed::Pair, &[a.id])?;
    let kind = env.read(open)?["kind"].clone();
    let what = match (kind.as_str(), a.same) {
        (Some("same"), true) => "the same payment, keep one",
        (Some("same"), false) => "two different payments",
        (_, true) => "a transfer",
        (_, false) => "not a transfer",
    };
    let summary = format!("Answered a pair: {what}");
    let args = json!({ "ids": [a.id] });
    change(
        env,
        turn,
        true,
        "Confirm",
        summary,
        |c, ws| Ok(format!("Mark as {what}?\n{}", pair(&open(c, ws)?)).into()),
        |c, ws| match a.same {
            true => matching::confirm(c, ws, &args).map(drop),
            false => matching::reject(c, ws, &args).map(drop),
        },
    )
    .await
}

pub(crate) async fn undo_last(env: &Env<'_>, turn: &Turn) -> ToolResult {
    let last = || -> Result<Value, ToolError> {
        let all = env.query("changes", json!({}))?;
        let first = all["changes"].get(0).cloned();
        first.ok_or_else(|| error(format!("There is nothing to undo. {NOTHING}")))
    };
    for _ in 0..3 {
        let shown = last()?;
        let what = cut(shown["label"].as_str().unwrap_or(""));
        let who = match shown["by"].as_str() {
            Some("ai") => "the assistant",
            _ => "you",
        };
        let time = shown["time"].as_str().unwrap_or("");
        confirm(
            turn,
            format!("Undo this change by {who} ({time})?\n{what}"),
            "Undo",
        )
        .await?;
        stopped(turn)?;
        if last()?["id"] != shown["id"] {
            continue;
        }
        let out = undo::undo(env.data, &json!({ "ids": [shown["id"]] })).map_err(error)?;
        if out["blockedBy"].as_array().is_some_and(|a| !a.is_empty()) {
            return Err(error(format!("Later changes are in the way. {NOTHING}")));
        }
        return Ok(format!("Undone: {what}."));
    }
    Err(error(format!("The data keeps changing. {NOTHING}")))
}
