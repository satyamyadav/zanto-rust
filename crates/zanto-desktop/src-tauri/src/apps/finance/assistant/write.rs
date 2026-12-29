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

/// What the model gave, as far as the user gave it too. A value that fails is a doubt, and
/// the form asks.
struct Given {
    said: Said,
    doubt: bool,
}

impl Given {
    fn of(turn: &Turn) -> Self {
        Given {
            said: Said::of(turn),
            doubt: false,
        }
    }

    fn keep<T>(&mut self, value: Option<T>, passes: impl Fn(&Said, &T) -> bool) -> Option<T> {
        let had = value.is_some();
        let kept = value.filter(|v| passes(&self.said, v));
        self.doubt |= had && kept.is_none();
        kept
    }

    fn text(&mut self, value: Option<String>) -> Option<String> {
        self.keep(value, |s, v| s.text(v))
    }

    /// A category by its own name. One that doesn't exist is chosen in the form.
    fn category(&mut self, env: &Env, value: Option<String>) -> Option<String> {
        let named = self.text(value)?;
        let found = category_named(env, &named).ok();
        self.doubt |= found.is_none();
        found
    }

    fn amount(&mut self, value: Option<Number>, currency: &str) -> Option<String> {
        let kept = self.keep(value, |s, v| s.amount(v, currency));
        kept.map(|n| typed_as(&n))
    }

    /// A balance: the sign counts too.
    fn balance(&mut self, value: Option<Number>, currency: &str) -> Option<String> {
        let kept = self.keep(value, |s, v| s.balance(v, currency));
        kept.map(|n| typed_as(&n))
    }

    fn day(&mut self, given: Option<&str>, ahead: bool) -> Option<String> {
        let day = self.said.day(given, ahead);
        self.doubt |= day.doubt;
        day.value
    }
}

/// A number as a field shows it.
fn typed_as(n: &Number) -> String {
    let text = n.to_string();
    text.strip_suffix(".0").unwrap_or(&text).to_string()
}

fn field(name: &str, label: &str, kind: FieldKind, value: Option<String>) -> Field {
    Field {
        name: name.into(),
        label: label.into(),
        kind,
        required: true,
        options: Vec::new(),
        value,
    }
}

fn choice(name: &str, label: &str, options: Vec<String>, value: Option<String>) -> Field {
    Field {
        options,
        ..field(name, label, FieldKind::Choice, value)
    }
}

fn optional(f: Field) -> Field {
    Field {
        required: false,
        ..f
    }
}

type Values = serde_json::Map<String, Value>;

fn value(values: &Values, name: &str) -> Option<String> {
    let text = match values.get(name)? {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => typed_as(n),
        _ => return None,
    };
    (!text.is_empty()).then_some(text)
}

fn need(values: &Values, fields: &[Field], name: &str) -> Result<String, String> {
    value(values, name).ok_or_else(|| {
        let label = fields.iter().find(|f| f.name == name);
        format!("Fill in \"{}\".", label.map_or(name, |f| &f.label))
    })
}

/// The amount of a field. `shown`: what the field started with; that is read as the number it
/// is, what the user typed as they write it.
fn entered(
    text: &str,
    shown: Option<&str>,
    currency: &str,
) -> Result<(Number, i64, String), String> {
    let dec = decimals(currency);
    let number = (shown == Some(text))
        .then(|| text.parse::<Number>().ok())
        .flatten();
    let minor = match number {
        Some(n) => amount_from_json(&Value::Number(n), dec)?,
        None => amount_from_json(&json!(text), dec)?,
    };
    let exact = signed(minor, dec);
    let number = exact
        .parse()
        .map_err(|_| format!("\"{text}\" is too large"))?;
    Ok((number, minor, format!("{exact} {currency}")))
}

fn shown_in<'a>(fields: &'a [Field], name: &str) -> Option<&'a str> {
    let field = fields.iter().find(|f| f.name == name)?;
    field.value.as_deref()
}

/// Shows the form if something is missing or in doubt, and shows it again with the reason as
/// long as `check` finds fault with what was sent. The flag: the user saw the form.
async fn form<T>(
    turn: &Turn,
    title: &str,
    mut fields: Vec<Field>,
    mut doubt: bool,
    check: impl Fn(&Values, &[Field]) -> Result<T, String>,
) -> Result<(T, bool), ToolError> {
    let mut heading = title.to_string();
    let first = fields.clone();
    loop {
        let filled = fill(turn, &heading, fields.clone(), doubt).await;
        let Some(filled) = filled else {
            return Err(error(format!(
                "The user skipped the form. {NOTHING} Don't ask again."
            )));
        };
        match check(&filled.values, &first) {
            Ok(out) => return Ok((out, filled.asked)),
            Err(why) if !filled.asked => return Err(error(format!("{why} {NOTHING}"))),
            Err(why) => {
                heading = format!("{title}. {why}");
                doubt = true;
                for f in &mut fields {
                    f.value = value(&filled.values, &f.name);
                }
            }
        }
    }
}

/// The form was open for a while: what is kept of `old` must still be so.
fn unchanged(env: &Env, list: &str, old: &Value, keys: &[&str]) -> Result<(), ToolError> {
    let all = env.query(list, json!({}))?;
    let rows = all[list].as_array().cloned().unwrap_or_default();
    let now = rows.iter().find(|r| r["id"] == old["id"]);
    match now.is_some_and(|now| keys.iter().all(|k| now[k] == old[k])) {
        true => Ok(()),
        false => Err(error(format!("It was changed meanwhile. {NOTHING}"))),
    }
}

struct Open {
    id: i64,
    name: String,
    currency: String,
}

/// The accounts that can be chosen, and `also` if it is a closed one.
fn open_accounts(env: &Env, also: Option<i64>) -> Result<Vec<Open>, ToolError> {
    let all = env.read(|c, ws| Ok(load_accounts(c, ws)?))?;
    let open = all.into_iter().filter(|a| !a.closed || also == Some(a.id));
    Ok(open
        .map(|a| Open {
            id: a.id,
            name: a.name,
            currency: a.currency,
        })
        .collect())
}

fn names(all: &[Open]) -> Vec<String> {
    all.iter().map(|a| a.name.clone()).collect()
}

fn category_names(env: &Env, kind: Option<&str>) -> Result<Vec<String>, ToolError> {
    let all = env.read(|c, ws| Ok(load_categories(c, ws)?))?;
    let all = all.into_iter().filter(|c| kind.is_none_or(|k| c.kind == k));
    Ok(all.map(|c| c.name).collect())
}

fn main_of(env: &Env) -> Result<String, ToolError> {
    env.read(|c, ws| Ok(main_currency(c, ws)?))
}

/// The one account of a payment or a statement: the named one, else the only one. The field
/// is there if there is something to choose.
fn pick_account(
    env: &Env,
    g: &mut Given,
    named: Option<String>,
) -> Result<(Option<Open>, Option<Field>), ToolError> {
    let had = named.is_some();
    let named = named.filter(|n| g.said.text(n));
    let found = named.as_deref().map(|n| account_named(env, n));
    let also = found.as_ref().and_then(|f| f.as_ref().ok()).map(|f| f.0);
    let mut open = open_accounts(env, also)?;
    let at = match (also, found) {
        (Some(id), _) => open.iter().position(|a| a.id == id),
        (None, Some(Err(unknown))) if open.len() <= 1 => return Err(unknown),
        (None, _) if open.len() == 1 => Some(0),
        _ => None,
    };
    if open.is_empty() {
        return Err(error(format!("There is no account yet. {NOTHING}")));
    }
    let value = at.map(|at| open[at].name.clone());
    // A name that the user didn't give is no doubt if there is nothing to choose.
    g.doubt |= had && value.is_none();
    let field = (open.len() > 1).then(|| choice("account", "Account", names(&open), value));
    Ok((at.map(|at| open.swap_remove(at)), field))
}

pub(crate) async fn add_transaction(env: &Env<'_>, turn: &Turn, a: AddTransaction) -> ToolResult {
    let mut g = Given::of(turn);
    let (account, account_field) = pick_account(env, &mut g, a.account)?;
    let currency = match &account {
        Some(a) => a.currency.clone(),
        None => main_of(env)?,
    };
    let asked_category = a.category.is_some();
    let category = g.category(env, a.category);
    let name = g.text(a.name);
    let amount = g.amount(a.amount, &currency);
    let direction = g.keep(a.direction, |s, d| s.direction(*d == Direction::In));
    let direction = direction.map(|d| match d {
        Direction::Out => "Expense".to_string(),
        Direction::In => "Income".to_string(),
    });
    let date = g.day(a.date.as_deref(), false);
    let asked_note = a.note.is_some();
    let note = g.text(a.note);

    let mut fields = vec![
        field("name", "Name", FieldKind::Text, name),
        field("amount", "Amount", FieldKind::Number, amount),
        choice(
            "direction",
            "In or out",
            vec!["Expense".into(), "Income".into()],
            direction,
        ),
        field("date", "Date", FieldKind::Date, date),
    ];
    fields.extend(account_field);
    if asked_category {
        let all = category_names(env, None)?;
        fields.push(optional(choice("category", "Category", all, category)));
    }
    // A form has at most 6 fields; a note that the user gave is kept all the same.
    let note_shown = asked_note && fields.len() < 6;
    if note_shown {
        let f = field("note", "Note", FieldKind::Text, note.clone());
        fields.push(optional(f));
    }
    // What is saved without a field is told.
    let title = match note.as_ref().filter(|_| !note_shown) {
        Some(note) => format!("Add a payment with the note \"{}\"", cut(note)),
        None => "Add a payment".to_string(),
    };
    let ((args, summary), _) = form(turn, &title, fields, g.doubt, |v, fields| {
        let (id, currency) = match value(v, "account") {
            Some(name) => account_named(env, &name).map_err(|e| e.text)?,
            None => match &account {
                Some(a) => (a.id, a.currency.clone()),
                None => return Err("Fill in \"Account\".".into()),
            },
        };
        let name = need(v, fields, "name")?;
        let text = need(v, fields, "amount")?;
        let (amount, minor, shown) = entered(&text, shown_in(fields, "amount"), &currency)?;
        if minor == 0 {
            return Err("The amount must be more than 0.".into());
        }
        let direction = match need(v, fields, "direction")?.as_str() {
            "Income" => "in",
            _ => "out",
        };
        let date = valid_date(&need(v, fields, "date")?)?;
        let note = match note_shown {
            true => value(v, "note"),
            false => note.clone(),
        };
        let args = json!({ "accountId": id, "direction": direction, "name": name, "amount": amount,
            "date": date, "category": value(v, "category"), "note": note });
        let summary = format!("Added: {}, {direction} {shown}, {date}", cut(&name));
        Ok((args, summary))
    })
    .await?;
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
    let mut g = Given::of(turn);
    let mut side =
        |name: Option<String>, from: bool| -> Result<Option<(i64, String, String)>, ToolError> {
            let kept = g.keep(name, |s, n| s.text(n) && !s.turned_round(n, from));
            let Some(name) = kept else {
                return Ok(None);
            };
            let (id, currency) = account_named(env, &name)?;
            Ok(Some((id, currency, name)))
        };
    let (from, to) = (side(a.from_account, true)?, side(a.to_account, false)?);
    let main = main_of(env)?;
    let currency = from.as_ref().map_or(&main, |f| &f.1).clone();
    let other = to.as_ref().map_or(&main, |t| &t.1).clone();
    let amount = g.amount(a.amount, &currency);
    let asked_arrives = a.to_amount.is_some();
    let arrives = g.amount(a.to_amount, &other);
    let date = g.day(a.date.as_deref(), false);
    let mut options = open_accounts(env, None)?;
    for side in [&from, &to].into_iter().flatten() {
        if !options.iter().any(|a| a.id == side.0) {
            options.extend(
                open_accounts(env, Some(side.0))?
                    .into_iter()
                    .filter(|a| a.id == side.0),
            );
        }
    }
    let spelled = |side: &Option<(i64, String, String)>| {
        let id = side.as_ref()?.0;
        options.iter().find(|a| a.id == id).map(|a| a.name.clone())
    };
    let mut fields = vec![
        choice("from", "From", names(&options), spelled(&from)),
        choice("to", "To", names(&options), spelled(&to)),
        field("amount", "Amount", FieldKind::Number, amount),
        field("date", "Date", FieldKind::Date, date),
    ];
    if asked_arrives {
        let f = field("arrives", "Amount that arrives", FieldKind::Number, arrives);
        fields.push(optional(f));
    }
    let ((out, to, arrives, summary), _) =
        form(turn, "Add a transfer", fields, g.doubt, |v, fields| {
            let side = |key: &str| -> Result<(i64, String, String), String> {
                let name = need(v, fields, key)?;
                let (id, currency) = account_named(env, &name).map_err(|e| e.text)?;
                Ok((id, currency, name))
            };
            let ((from, currency, from_name), (to, other, to_name)) = (side("from")?, side("to")?);
            if from == to {
                return Err("Choose two different accounts.".into());
            }
            let read = |name: &str, text: &str, currency: &str| {
                entered(text, shown_in(fields, name), currency)
            };
            let (amount, minor, shown) = read("amount", &need(v, fields, "amount")?, &currency)?;
            if minor == 0 {
                return Err("The amount must be more than 0.".into());
            }
            let arrives = value(v, "arrives")
                .map(|text| read("arrives", &text, &other))
                .transpose()?
                .map(|a| a.0);
            let date = valid_date(&need(v, fields, "date")?)?;
            let summary =
                format!("Added a transfer of {shown} from {from_name} to {to_name}, {date}");
            let out = json!({ "accountId": from, "direction": "out",
                "name": format!("Transfer to {to_name}"), "amount": amount, "date": date });
            Ok((out, to, arrives, summary))
        })
        .await?;
    let text = format!("Add this transfer?\n{summary}");
    change(
        env,
        turn,
        false,
        "Add",
        summary,
        |_, _| Ok(text.clone().into()),
        |c, ws| {
            let id = ledger::add(c, ws, &out)?["id"].clone();
            let link = json!({ "id": id, "accountId": to, "otherAmount": arrives });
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
    let excluded = set.excluded;
    let currency = env.read(|c, ws| Ok(payment(c, ws, ids[0])?.currency))?;
    let mut g = Given::of(turn);
    let mut fields = Vec::new();
    if let Some(name) = set.account {
        let name = g.text(Some(name));
        let found = name.map(|n| account_named(env, &n)).transpose()?;
        let options = open_accounts(env, found.as_ref().map(|f| f.0))?;
        let spelled = found.and_then(|f| options.iter().find(|a| a.id == f.0));
        let spelled = spelled.map(|a| a.name.clone());
        fields.push(choice("account", "Account", names(&options), spelled));
    }
    if let Some(category) = set.category {
        let none = category.eq_ignore_ascii_case("none");
        let kept = g.keep(Some(category), |s, c| {
            match c.eq_ignore_ascii_case("none") {
                true => s.any(&[
                    "none",
                    "no category",
                    "uncategorized",
                    "uncategorised",
                    "remove the category",
                ]),
                false => s.text(c),
            }
        });
        let kept = match kept {
            Some(_) if none => Some("None".to_string()),
            Some(c) => {
                let found = category_named(env, &c).ok();
                g.doubt |= found.is_none();
                found
            }
            None => None,
        };
        let mut options = category_names(env, None)?;
        options.push("None".into());
        fields.push(choice("category", "Category", options, kept));
    }
    if let Some(name) = set.name {
        let name = g.text(Some(name));
        fields.push(field("name", "Name", FieldKind::Text, name));
    }
    // An empty note takes the note away: there is no value to ask for.
    let no_note =
        set.note.as_ref().is_some_and(|n| n.trim().is_empty()) && g.said.any(&["note", "notes"]);
    if let Some(note) = set.note.filter(|_| !no_note) {
        let note = g.text(Some(note));
        fields.push(field("note", "Note", FieldKind::Text, note));
    }
    if let Some(date) = set.date {
        let date = g.said.said_day(&date, false);
        g.doubt |= date.doubt;
        fields.push(field("date", "Date", FieldKind::Date, date.value));
    }
    if let Some(amount) = set.amount {
        let amount = g.amount(Some(amount), &currency);
        fields.push(field("amount", "Amount", FieldKind::Number, amount));
    }
    if fields.is_empty() && excluded.is_none() && !no_note {
        return Err(error(format!("Say what to change. {NOTHING}")));
    }
    // Which payment the values are for.
    let of = env.read(|c, ws| Ok(lines(c, ws, &ids)?.1))?;
    let title = match of.as_slice() {
        [one] => format!("Change this payment: {one}"),
        _ => format!("Change {}", payments_word(ids.len())),
    };
    // With nothing to ask there is no form, also for `excluded` alone.
    let ((mut set, mut what, printed), _) = form(turn, &title, fields, g.doubt, |v, fields| {
        let mut set = Values::new();
        let mut what = Vec::new();
        let mut printed = false;
        for f in fields {
            let text = need(v, fields, &f.name)?;
            match f.name.as_str() {
                "account" => {
                    let (id, _) = account_named(env, &text).map_err(|e| e.text)?;
                    set.insert("accountId".into(), json!(id));
                    what.push(format!("account {text}"));
                    printed = true;
                }
                "category" if text == "None" => {
                    set.insert("category".into(), Value::Null);
                    what.push("no category".into());
                }
                "category" => {
                    let name = category_named(env, &text).map_err(|e| e.text)?;
                    what.push(format!("category {name}"));
                    set.insert("category".into(), json!(name));
                }
                "name" => {
                    what.push(format!("name {}", cut(&text)));
                    set.insert("name".into(), json!(text));
                }
                "note" => {
                    set.insert("note".into(), json!(text));
                    what.push("a new note".into());
                }
                "date" => {
                    let date = valid_date(&text)?;
                    what.push(format!("date {date}"));
                    set.insert("date".into(), json!(date));
                    printed = true;
                }
                _ => {
                    let (amount, _, shown) = entered(&text, shown_in(fields, "amount"), &currency)?;
                    set.insert("amount".into(), Value::Number(amount));
                    what.push(format!("amount {shown}"));
                    printed = true;
                }
            }
        }
        Ok((set, what, printed))
    })
    .await?;
    if no_note {
        set.insert("note".into(), json!(""));
        what.push("no note".into());
    }
    match excluded {
        Some(true) => what.push("not counted".into()),
        Some(false) => what.push("counted again".into()),
        None => {}
    }
    let imported: bool = env.read(|c, ws| {
        let all = Found::by_ids(ws, &ids).read(c, "source", "", |r| r.get::<_, String>(0))?;
        Ok(all.iter().any(|s| s != "manual"))
    })?;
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
            if !set.is_empty() {
                for id in &ids {
                    ledger::update(c, ws, &json!({ "id": id, "set": set }))?;
                }
            }
            // `update` keeps the category if it is null.
            if set.get("category") == Some(&Value::Null) {
                set_category(c, ws, &json!({ "ids": ids, "category": null }))?;
            }
            if let Some(excluded) = excluded {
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
    let remove = a.remove == Some(true);
    let main = main_of(env)?;
    let mut g = Given::of(turn);
    let (category, currency, limit) = if remove {
        // It asks before it removes, and names what it removes.
        let known = a
            .category
            .as_deref()
            .and_then(|c| category_named(env, c).ok());
        let category = match known {
            Some(c) => c,
            None => {
                let options = category_names(env, Some("expense"))?;
                let fields = vec![choice("category", "Category", options, None)];
                form(turn, "Remove a budget", fields, false, |v, f| {
                    need(v, f, "category")
                })
                .await?
                .0
            }
        };
        let currency = match &a.currency {
            Some(c) => currency_code(c).map_err(error)?,
            None => main,
        };
        (category, currency, None)
    } else {
        let category = g.category(env, a.category);
        let currency = match &a.currency {
            Some(given) => {
                let code = currency_code(given);
                let said = g.said.text(given) || code.as_ref().is_ok_and(|c| g.said.currency(c));
                match code {
                    _ if said => currency_code(given).map_err(error)?,
                    Ok(code) if code == main => code,
                    _ => {
                        g.doubt = true;
                        main
                    }
                }
            }
            None => main,
        };
        let limit = g.amount(a.limit, &currency);
        let options = category_names(env, Some("expense"))?;
        let fields = vec![
            choice("category", "Category", options, category),
            field("limit", "Monthly limit", FieldKind::Number, limit),
            field("currency", "Currency", FieldKind::Text, Some(currency)),
        ];
        let (out, _) = form(turn, "Set a budget", fields, g.doubt, |v, fields| {
            let category = need(v, fields, "category")?;
            let category = category_named(env, &category).map_err(|e| e.text)?;
            let currency = currency_code(&need(v, fields, "currency")?)?;
            let limit = need(v, fields, "limit")?;
            let (limit, _, shown) = entered(&limit, shown_in(fields, "limit"), &currency)?;
            Ok((category, currency, Some((limit, shown))))
        })
        .await?;
        out
    };
    let all = env.query("budgets", json!({ "month": &today()[..7] }))?;
    let old = all["budgets"].as_array().and_then(|all| {
        all.iter()
            .find(|b| b["category"] == json!(category) && b["currency"] == json!(currency))
    });
    let (args, summary) = match limit {
        None => {
            let old = old.ok_or_else(|| {
                error(format!("{category} has no budget in {currency}. {NOTHING}"))
            })?;
            let summary = format!(
                "Removed the budget of {} for {category}",
                money(&old["limit"], &currency)
            );
            (json!({ "id": old["id"] }), summary)
        }
        Some((limit, shown)) => {
            let args = json!({ "category": category, "currency": currency, "limit": limit });
            (args, format!("Budget for {category}: {shown} a month"))
        }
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
    let find = |name: &str| {
        let wanted = name.trim().to_lowercase();
        all.iter()
            .find(|g| g["name"].as_str().unwrap_or("").to_lowercase() == wanted)
    };
    let goals: Vec<&str> = all.iter().filter_map(|g| g["name"].as_str()).collect();
    let goals = goals.join(", ");
    let remove = a.remove == Some(true);
    let (args, summary) = if remove {
        let name = match a.name {
            Some(name) => name,
            None => {
                let options = all
                    .iter()
                    .filter_map(|g| Some(g["name"].as_str()?.to_string()));
                let fields = vec![choice("name", "Goal", options.collect(), None)];
                form(turn, "Remove a goal", fields, false, |v, f| {
                    need(v, f, "name")
                })
                .await?
                .0
            }
        };
        let old = find(&name).ok_or_else(|| {
            error(format!(
                "There is no goal \"{name}\". Goals: {goals}. {NOTHING}"
            ))
        })?;
        (
            json!({ "id": old["id"] }),
            format!("Removed the goal {name}"),
        )
    } else {
        let mut g = Given::of(turn);
        let name = g.text(a.name);
        let old = name.as_deref().and_then(find);
        // Whether it is a new goal, which needs a kind, an account and a target.
        let new = name.is_some() && old.is_none();
        let unknown = name.is_none();
        let account = a.account;
        let asked_account = account.is_some();
        let account = g.text(account);
        let account = account.map(|n| account_named(env, &n)).transpose()?;
        let open = open_accounts(env, account.as_ref().map(|a| a.0))?;
        let mut account_name = account
            .as_ref()
            .and_then(|a| open.iter().find(|o| o.id == a.0));
        if new && account_name.is_none() && open.len() == 1 {
            account_name = open.first();
        }
        let currency = match account_name {
            Some(a) => a.currency.clone(),
            None => match old {
                Some(o) => o["currency"].as_str().unwrap_or("").to_string(),
                None => main_of(env)?,
            },
        };
        let account_name = account_name.map(|a| a.name.clone());
        let asked_kind = a.kind.is_some();
        let kind = g.keep(a.kind, |s, k| match k {
            GoalKind::Save => s.any(&["save", "saving", "savings"]),
            GoalKind::Payoff => s.any(&[
                "pay off",
                "payoff",
                "paying off",
                "paid off",
                "debt",
                "loan",
            ]),
        });
        let kind = kind.map(|k| match k {
            GoalKind::Save => "Save".to_string(),
            GoalKind::Payoff => "Pay off".to_string(),
        });
        let asked_target = a.target.is_some();
        let target = g.amount(a.target, &currency);
        let asked_date = a.target_date.is_some();
        let date = a.target_date.and_then(|d| {
            let date = g.said.said_day(&d, true);
            g.doubt |= date.doubt;
            date.value
        });
        let show = |asked: bool| new || unknown || asked;
        let needed = |f: Field| if new { f } else { optional(f) };
        let mut fields = vec![field("name", "Goal", FieldKind::Text, name)];
        if show(asked_kind) {
            let options = vec!["Save".into(), "Pay off".into()];
            fields.push(needed(choice("kind", "Kind", options, kind)));
        }
        if show(asked_account) {
            fields.push(needed(choice(
                "account",
                "Account",
                names(&open),
                account_name,
            )));
        }
        if show(asked_target) {
            fields.push(needed(field("target", "Target", FieldKind::Number, target)));
        }
        if show(asked_date) {
            let f = field("date", "Target date", FieldKind::Date, date);
            fields.push(optional(f));
        }
        let (out, asked) = form(turn, "Save a goal", fields, g.doubt, |v, fields| {
            let name = need(v, fields, "name")?;
            let old = find(&name);
            let mut args = match old {
                Some(g) => json!({ "id": g["id"], "name": g["name"], "kind": g["kind"],
                    "accountId": g["accountId"], "target": g["target"], "targetDate": g["targetDate"] }),
                None => json!({ "name": name }),
            };
            if let Some(kind) = value(v, "kind") {
                args["kind"] = json!(if kind == "Pay off" { "debt" } else { "savings" });
            }
            if let Some(account) = value(v, "account") {
                args["accountId"] = json!(account_named(env, &account).map_err(|e| e.text)?.0);
            }
            let id = args["accountId"].as_i64();
            let currency = match id {
                Some(id) => env
                    .read(|c, ws| Ok(self::account(c, ws, id)?.currency))
                    .map_err(|e| e.text)?,
                None => currency.clone(),
            };
            if let Some(target) = value(v, "target") {
                let shown = shown_in(fields, "target");
                args["target"] = json!(entered(&target, shown, &currency)?.0);
            }
            if let Some(date) = value(v, "date") {
                args["targetDate"] = json!(valid_date(&date)?);
            }
            if args["kind"].is_null() || args["accountId"].is_null() || args["target"].is_null() {
                return Err(format!(
                    "A new goal needs kind, account and target. Goals: {goals}."
                ));
            }
            let verb = if old.is_some() { "Changed" } else { "Added" };
            let target = money(&args["target"], &currency);
            Ok((args, format!("{verb} the goal {name}, target {target}")))
        })
        .await?;
        if let Some(old) = all.iter().find(|g| asked && g["id"] == out.0["id"]) {
            let keys = ["name", "kind", "accountId", "target", "targetDate"];
            unchanged(env, "goals", old, &keys)?;
        }
        out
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
    let mut g = Given::of(turn);
    let name = g.text(a.name);
    let kind = g.keep(a.kind, |s, k| s.direction(*k == CategoryType::Income));
    let kind = kind.map(|k| match k {
        CategoryType::Expense => "Expense".to_string(),
        CategoryType::Income => "Income".to_string(),
    });
    let fields = vec![
        field("name", "Name", FieldKind::Text, name),
        choice(
            "type",
            "Type",
            vec!["Expense".into(), "Income".into()],
            kind,
        ),
    ];
    let ((args, summary), _) = form(turn, "Add a category", fields, g.doubt, |v, fields| {
        let name = need(v, fields, "name")?;
        let kind = need(v, fields, "type")?.to_lowercase();
        let summary = format!("Added the {kind} category {name}");
        Ok((json!({ "name": name, "type": kind }), summary))
    })
    .await?;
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
    let mut g = Given::of(turn);
    let contains = g.text(a.contains);
    let category = g.category(env, a.category);
    let options = category_names(env, None)?;
    let fields = vec![
        field("contains", "Text in the name", FieldKind::Text, contains),
        choice("category", "Category", options, category),
    ];
    let ((contains, category), _) = form(turn, "Add a rule", fields, g.doubt, |v, fields| {
        let contains = need(v, fields, "contains")?.to_lowercase();
        let category = need(v, fields, "category")?;
        let category = category_named(env, &category).map_err(|e| e.text)?;
        Ok((contains, category))
    })
    .await?;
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
    let new = old.is_none();
    let main = main_of(env)?;
    let old_currency = old.and_then(|o| o["currency"].as_str());
    let mut g = Given::of(turn);

    let asked_name = a.name.is_some();
    let name = g.text(a.name);
    let asked_kind = a.kind.is_some();
    // For a new account, "checking" is zanto's own start.
    let kind = a.kind.filter(|k| {
        let said = match k {
            AccountType::Checking => g.said.any(&["checking", "current"]),
            AccountType::Savings => g.said.any(&["savings", "saving"]),
            AccountType::Credit => g.said.any(&["credit"]),
            AccountType::Cash => g.said.any(&["cash"]),
        };
        let fails = !said && !(new && *k == AccountType::Checking);
        g.doubt |= fails;
        !fails
    });
    let kind = kind
        .or((new && !asked_kind).then_some(AccountType::Checking))
        .map(|k| match k {
            AccountType::Checking => "Checking".to_string(),
            AccountType::Savings => "Savings".to_string(),
            AccountType::Credit => "Credit".to_string(),
            AccountType::Cash => "Cash".to_string(),
        });
    let asked_currency = a.currency.is_some();
    let currency = match &a.currency {
        Some(given) => {
            let code = currency_code(given);
            let said = g.said.text(given) || code.as_ref().is_ok_and(|c| g.said.currency(c));
            match code {
                _ if said => Some(currency_code(given).map_err(error)?),
                Ok(code) if new && code == main => Some(code),
                _ => {
                    g.doubt = true;
                    new.then(|| main.clone())
                }
            }
        }
        None => new.then(|| main.clone()),
    };
    let amount_in = currency
        .clone()
        .or(old_currency.map(str::to_string))
        .unwrap_or(main);
    let asked_balance = a.balance.is_some();
    let balance = g.balance(a.balance, &amount_in);
    let date = asked_balance
        .then(|| g.day(a.balance_date.as_deref(), false))
        .flatten();

    let mut fields = Vec::new();
    if new || asked_name {
        fields.push(field("name", "Name", FieldKind::Text, name));
    }
    if new || asked_kind {
        let options = ["Checking", "Savings", "Credit", "Cash"];
        let options = options.iter().map(|o| o.to_string()).collect();
        fields.push(choice("type", "Type", options, kind));
    }
    if new || asked_currency {
        fields.push(field("currency", "Currency", FieldKind::Text, currency));
    }
    if new || asked_balance {
        let balance = field("balance", "Balance", FieldKind::Number, balance);
        // With no balance named, the day starts with today.
        let date = if asked_balance { date } else { Some(today()) };
        let date = field("balance_date", "Balance date", FieldKind::Date, date);
        // A balance that the model named has to be filled in; else it can stay empty.
        match asked_balance {
            true => fields.extend([balance, date]),
            false => fields.extend([optional(balance), optional(date)]),
        }
    }
    let title = match old {
        Some(o) => format!(
            "Change the account {}",
            cut(o["name"].as_str().unwrap_or(""))
        ),
        None => "Save an account".to_string(),
    };
    let ((args, summary, before, has_balance), asked) =
        form(turn, &title, fields, g.doubt, |v, fields| {
            let wanted = |name: &str| -> Result<Option<String>, String> {
                match fields.iter().find(|f| f.name == name) {
                    Some(f) if f.required => need(v, fields, name).map(Some),
                    _ => Ok(value(v, name)),
                }
            };
            let name = wanted("name")?.map_or_else(|| kept("name"), |n| json!(n));
            let kind = wanted("type")?.map_or_else(|| kept("type"), |k| json!(k.to_lowercase()));
            let currency = match wanted("currency")? {
                Some(c) => currency_code(&c)?,
                None => old_currency.unwrap_or("").to_string(),
            };
            let Some(shown_name) = name.as_str().map(cut) else {
                return Err("A new account needs a name.".into());
            };
            let mut args = json!({ "id": a.id, "name": name, "type": kind, "currency": currency });
            let mut summary = match old {
                Some(_) => format!("Changed the account {shown_name} ({currency})"),
                None => format!("Added the account {shown_name} ({currency})"),
            };
            let mut before = String::new();
            let balance = wanted("balance")?;
            if let Some(text) = &balance {
                let shown = shown_in(fields, "balance");
                let (amount, _, shown) = entered(text, shown, &currency)?;
                let date = match value(v, "balance_date") {
                    Some(d) => valid_date(&d)?,
                    None => today(),
                };
                args["balance"] = json!({ "amount": amount, "date": date });
                summary += &format!(", balance {shown} on {date}");
                if let Some(o) = old {
                    before = format!("\nBalance now: {}", money(&o["balance"], &currency));
                }
            }
            Ok((args, summary, before, balance.is_some()))
        })
        .await?;
    if let Some(old) = old.filter(|_| asked) {
        unchanged(
            env,
            "accounts",
            old,
            &["name", "type", "currency", "balance"],
        )?;
    }
    // The form showed everything of a new account: it isn't asked a second time.
    let asks = has_balance && !(asked && new);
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
    let mut g = Given::of(turn);
    let (found, account_field) = pick_account(env, &mut g, a.account)?;
    let fields = account_field.into_iter().collect();
    let ((account, account_name), _) = form(
        turn,
        "Import into which account?",
        fields,
        g.doubt,
        |v, _| match value(v, "account") {
            Some(name) => {
                let (id, _) = account_named(env, &name).map_err(|e| e.text)?;
                Ok((id, name))
            }
            None => match &found {
                Some(a) => Ok((a.id, a.name.clone())),
                None => Err("Fill in \"Account\".".into()),
            },
        },
    )
    .await?;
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
            account_name,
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
                account_name, done["added"], done["alreadyThere"], done["toReview"]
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
