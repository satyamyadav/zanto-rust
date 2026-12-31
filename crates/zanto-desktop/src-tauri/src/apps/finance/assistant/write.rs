//! The tools that change something. Small changes that can be undone run at once; the others
//! ask first, and ask again if what they showed changed meanwhile.

use super::periods::negated;
use super::said::{account_words, has_words, plain, MONTHS};
use super::*;
use serde_json::Number;

const NOTHING: &str = "Nothing was changed.";

/// What a change says beside its summary, from what it did. Empty: nothing.
#[derive(Default)]
struct Note(String);

impl From<()> for Note {
    fn from(_: ()) -> Self {
        Note::default()
    }
}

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
        _ => {
            turn.done(Done::Declined);
            Err(error(format!("The user said no. {NOTHING}")))
        }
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

/// A summary of what was done, as the yes/no card names it: what will happen, if the user
/// says yes. The card after the change keeps the summary.
fn before_yes(summary: &str) -> String {
    let words = [
        // These two cards start with their own question.
        ("Added: ", ""),
        ("Added a transfer of ", ""),
        ("Added ", "Add "),
        ("Changed ", "Change "),
        ("Removed ", "Remove "),
    ];
    let found = words
        .iter()
        .find_map(|(done, will)| Some(format!("{will}{}", summary.strip_prefix(done)?)));
    found.unwrap_or_else(|| summary.to_string())
}

/// One change in Finance that can be undone. `ask`: the question, also after a web page.
/// `summary`: what the change card and the model read. `saves`: the money that is saved, each
/// number if there is one with its currency; another currency in the user's words asks too.
/// `day`: of an added payment or transfer, which the answer names.
#[allow(clippy::too_many_arguments)]
async fn change<N: Into<Note>>(
    env: &Env<'_>,
    turn: &Turn,
    ask: bool,
    yes: &str,
    saves: &[(Option<Number>, String)],
    summary: String,
    day: Option<String>,
    describe: impl Fn(&Connection, &str) -> Res<Asked>,
    act: impl Fn(&Connection, &str) -> Res<N>,
) -> ToolResult {
    let line = wrote_line(turn, saves);
    let ask = ask || line.is_some() || turn.flags.outside();
    let line = line.unwrap_or_default();
    for _ in 0..3 {
        let shown = env.read(&describe)?;
        if ask {
            confirm(turn, format!("{}{line}", shown.text), yes).await?;
        }
        stopped(turn)?;
        let (operation, done) = undo::recorded(env.data, "ai", &summary, || {
            in_one_go(env.data, |c, ws| {
                if ask && describe(c, ws)?.state != shown.state {
                    return Ok(None);
                }
                Ok(Some(act(c, ws)?.into()))
            })
        })
        .map_err(error)?;
        let Some(Note(note)) = done.map_err(|e| error(format!("{e} {NOTHING}")))? else {
            continue;
        };
        mark(env, turn, operation)?;
        let Some(id) = operation else {
            return Ok(format!("{NOTHING} It is already so."));
        };
        // The card has the note too: after a change the model's words are not shown.
        let (text, said) = match note.is_empty() {
            true => (summary.clone(), format!("{summary}.")),
            false => {
                let both = format!("{summary}. {note}");
                (both.clone(), both)
            }
        };
        let data = json!({ "operationId": id, "text": text });
        card(turn, BlockKind::Change, summary.clone(), data);
        turn.done(Done::Saved(day));
        return Ok(format!("Done: {said} The user can undo it."));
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

    /// A number that is written with another currency than it would be saved in isn't filled
    /// in. The reason, if there was one to leave out.
    fn leave_out(&mut self, field: &mut Field, why: Option<String>) -> Option<String> {
        let why = why.filter(|_| field.value.is_some())?;
        field.value = None;
        self.doubt = true;
        Some(why)
    }

    fn day(&mut self, given: Option<&str>, ahead: bool) -> Option<String> {
        let day = self.said.day(given, ahead);
        self.doubt |= day.doubt;
        day.value
    }
}

/// Why a number that was written with another currency has to be typed.
fn other_than(subject: &str, currency: &str, wrote: &str, enter: &str) -> String {
    format!("{subject} is in {currency}, but you wrote {wrote}. Enter {enter}.")
}

const IN_THE_CHOSEN: &str = "the amount in the currency of the account you choose";

/// What to type: with accounts to choose from, the chosen one's currency counts.
fn to_enter(choice: bool, currency: &str) -> String {
    match choice {
        true => IN_THE_CHOSEN.into(),
        false => format!("the amount in {currency}"),
    }
}

/// The line of a yes/no card if the user wrote another currency than what is saved.
fn wrote_line(turn: &Turn, saves: &[(Option<Number>, String)]) -> Option<String> {
    let wrote = Said::of(turn).wrote_other(saves)?;
    Some(format!("\nYou wrote {wrote}."))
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

/// As `entered`, for an amount that can't be 0 or below: a payment, a transfer, a limit.
fn positive(text: &str, shown: Option<&str>, currency: &str) -> Result<(Number, String), String> {
    let (number, minor, exact) = entered(text, shown, currency)?;
    match minor {
        1.. => Ok((number, exact)),
        _ => Err("The amount must be more than 0.".into()),
    }
}

fn shown_in<'a>(fields: &'a [Field], name: &str) -> Option<&'a str> {
    let field = fields.iter().find(|f| f.name == name)?;
    field.value.as_deref()
}

/// Why a sent form is shown again, and the fields that come back empty.
struct Again {
    why: String,
    empty: Vec<&'static str>,
}

impl From<String> for Again {
    fn from(why: String) -> Self {
        Again {
            why,
            empty: Vec::new(),
        }
    }
}

impl From<&str> for Again {
    fn from(why: &str) -> Self {
        why.to_string().into()
    }
}

/// A number that zanto filled in and the user left isn't theirs for another currency than
/// they wrote: with such a reason the form comes back with it empty. Typed again, it is.
fn retyped(
    values: &Values,
    first: &[Field],
    amounts: &[&'static str],
    why: Option<String>,
) -> Result<(), Again> {
    let Some(why) = why else {
        return Ok(());
    };
    let left = amounts.iter().copied().filter(|name| {
        shown_in(first, name).is_some_and(|shown| value(values, name).as_deref() == Some(shown))
    });
    let empty: Vec<_> = left.collect();
    match empty.is_empty() {
        true => Ok(()),
        false => Err(Again { why, empty }),
    }
}

/// Shows the form if something is missing or in doubt, and shows it again with the reason as
/// long as `check` finds fault with what was sent. `hint` and `why` head the form the first time;
/// when it is shown again, the hint stays and the fault takes the place of `why`.
/// The flag: the user saw the form.
async fn form<T>(
    turn: &Turn,
    title: &str,
    mut fields: Vec<Field>,
    mut doubt: bool,
    hint: Option<Hint>,
    why: Option<String>,
    check: impl Fn(&Values, &[Field]) -> Result<T, Again>,
) -> Result<(T, bool), ToolError> {
    let headed = |why: Option<String>| {
        let hint = hint.as_ref().map(|h| h.0.clone());
        match both(hint, why) {
            Some(why) => format!("{title}. {why}"),
            None => title.to_string(),
        }
    };
    let mut heading = headed(why);
    let mut first = fields.clone();
    loop {
        let filled = fill(turn, &heading, fields.clone(), doubt).await;
        let Some(filled) = filled else {
            turn.done(Done::Declined);
            return Err(error(format!(
                "The user skipped the form. {NOTHING} Don't ask again."
            )));
        };
        match check(&filled.values, &first) {
            Ok(out) => return Ok((out, filled.asked)),
            Err(again) if !filled.asked => return Err(error(format!("{} {NOTHING}", again.why))),
            Err(again) => {
                heading = headed(Some(again.why));
                doubt = true;
                for f in &mut fields {
                    f.value = value(&filled.values, &f.name);
                }
                let both = fields.iter_mut().chain(&mut first);
                for f in both.filter(|f| again.empty.contains(&f.name.as_str())) {
                    f.value = None;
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
    /// A deposit or investment: it takes no payments.
    deposit: bool,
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
            deposit: a.kind == BALANCE_ONLY,
        })
        .collect())
}

/// `open_accounts` for a payment, a file or a moved payment.
fn payment_accounts(env: &Env, also: Option<i64>) -> Result<Vec<Open>, ToolError> {
    let mut all = open_accounts(env, also)?;
    all.retain(|a| !a.deposit);
    Ok(all)
}

/// The line of a payment form about a deposit. A type of its own: it is not one of the reasons
/// that a fault takes the place of.
struct Hint(String);

/// A deposit or investment takes no payments. `model`: the account that the model gives for a
/// payment or a moved one. A line for the form if it is a deposit or the current question has
/// a deposit's name or kind. Refused only if the question has nothing but that deposit as the
/// side of the money. Returns the model's account if the user said it and it is no deposit.
fn for_payment(
    env: &Env,
    said: &Said,
    model: Option<&str>,
    // `model` is what `from_an_account` found in the message.
    found: bool,
) -> Result<(Option<String>, Option<Hint>), ToolError> {
    let all = env.read(|c, ws| Ok(load_accounts(c, ws)?))?;
    let (deposits, others): (Vec<Account>, Vec<Account>) =
        all.into_iter().partition(|a| a.kind == BALANCE_ONLY);
    let others: Vec<String> = others.into_iter().map(|a| a.name).collect();
    let wanted = model.map(|n| n.trim().to_lowercase());
    let given = deposits
        .iter()
        .find(|a| wanted.as_deref() == Some(a.name.to_lowercase().as_str()));
    let only = given.filter(|a| {
        // "into Gold bond" is not "into Gold".
        let name = a.name.to_lowercase();
        let rest = deposits.iter().filter(|d| d.id != a.id);
        let longer = rest.filter(|d| d.name.to_lowercase().contains(&name));
        let longer = longer.map(|d| d.name.clone());
        let beside: Vec<String> = others.iter().cloned().chain(longer).collect();
        said.only_side_now(&a.name, &beside)
    });
    if let Some(a) = only {
        // The hint: money back from a deposit is often tried as a payment first.
        takes_payments(a).map_err(|why| {
            error(format!(
                "{why} Money moved to or from it is add_transfer. {NOTHING}"
            ))
        })?;
    }
    let spoken: Vec<&Account> = deposits
        .iter()
        .filter(|a| {
            // "Gold" inside "Gold bond" is not the deposit "Gold".
            let rest = deposits.iter().filter(|d| d.id != a.id);
            let longer = others.iter().chain(rest.map(|d| &d.name)).cloned();
            said.mentions_now(&a.name, &longer.collect::<Vec<_>>())
        })
        .collect();
    let meant = given.filter(|g| spoken.iter().any(|a| a.id == g.id));
    let of = match (meant, spoken.as_slice()) {
        (Some(a), _) | (None, &[a]) => Some(a.name.clone()),
        (None, []) => {
            let word = |w: &&str| said.mentions_now(w, &others);
            let unnamed = !deposits.is_empty() && DEPOSIT_WORDS.iter().any(word);
            let given = given.map(|a| a.name.clone());
            given.or(unnamed.then(|| "a deposit".into()))
        }
        (None, [rest @ .., last]) if rest.len() < 3 => {
            let rest: Vec<&str> = rest.iter().map(|a| a.name.as_str()).collect();
            Some(format!("{} or {}", rest.join(", "), last.name))
        }
        _ => Some("a deposit".into()),
    };
    let line = of.map(|of| {
        Hint(format!(
            "If this money moved to or from {of}, skip this and say it is a transfer."
        ))
    });
    let named = model.filter(|n| given.is_none() && (found || said.text(n)));
    Ok((named.map(str::to_string), line))
}

/// The reasons that a form is headed with.
fn both(first: Option<String>, then: Option<String>) -> Option<String> {
    match (first, then) {
        (Some(first), Some(then)) => Some(format!("{first} {then}")),
        (first, then) => first.or(then),
    }
}

const DEPOSIT_WORDS: &[&str] = &["deposit", "deposits", "investment", "investments"];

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

/// The account, its field, and the line of `for_payment`.
type AccountPick = (Option<Open>, Option<Field>, Option<Hint>);

/// The one account of a payment or a statement: the named one, else the only one. The field
/// is there if there is something to choose.
fn pick_account(
    env: &Env,
    g: &mut Given,
    named: Option<String>,
    from: bool,
) -> Result<AccountPick, ToolError> {
    let had = named.is_some();
    let (named, line) = for_payment(env, &g.said, named.as_deref(), from)?;
    let found = named.as_deref().map(|n| account_named(env, n));
    let also = found.as_ref().and_then(|f| f.as_ref().ok()).map(|f| f.0);
    let mut open = payment_accounts(env, also)?;
    let at = match (also, found) {
        (Some(id), _) => open.iter().position(|a| a.id == id),
        (None, Some(Err(unknown))) if open.len() <= 1 => return Err(unknown),
        (None, _) if open.len() == 1 => Some(0),
        _ => None,
    };
    if open.is_empty() {
        let what = match open_accounts(env, None)?.is_empty() {
            true => "There is no account yet.",
            false => "There is no bank account, card or cash account yet.",
        };
        return Err(error(format!("{what} {NOTHING}")));
    }
    let value = at.map(|at| open[at].name.clone());
    // A name that the user didn't give is no doubt if there is nothing to choose.
    g.doubt |= had && value.is_none();
    let field = (open.len() > 1).then(|| choice("account", "Account", names(&open), value));
    Ok((at.map(|at| open.swap_remove(at)), field, line))
}

/// "4 for coffee from Everyday", money out: the account that takes payments, and the name
/// without "from" it. Only if nothing else can be meant: the message has one "from", names one
/// account, by that "from", and negates nothing; the model gave no account or this one, and its
/// name ends with "from" it, or doesn't have that beside the account. None: the model's
/// arguments are used.
fn from_an_account(
    env: &Env,
    said: &Said,
    a: &AddTransaction,
) -> Result<Option<(String, Option<String>)>, ToolError> {
    let message = said.now();
    let froms = message.split(|c: char| !c.is_alphanumeric());
    let froms = froms.filter(|w| *w == "from").count();
    if a.direction != Some(Direction::Out) || said.says_money_in() || froms != 1 {
        return Ok(None);
    }
    let all = env.read(|c, ws| Ok(load_accounts(c, ws)?))?;
    let mut words: Vec<(String, &Account)> = all
        .iter()
        .flat_map(|a| account_words(&a.name).map(|w| (w, a)))
        .collect();
    // A longer name is taken out first: "Everyday Savings" doesn't name "Everyday".
    words.sort_by_key(|w| std::cmp::Reverse(w.0.len()));
    let mut rest = message.to_string();
    let mut named: Vec<&Account> = Vec::new();
    for (word, account) in words {
        if has_words(&rest, &word) {
            rest = rest.replace(&word, ",");
            if !named.iter().any(|a| a.id == account.id) {
                named.push(account);
            }
        }
    }
    let names: Vec<String> = all.iter().map(|a| a.name.clone()).collect();
    let one = match named.as_slice() {
        [one] if !one.closed && one.kind != BALANCE_ONLY => one,
        _ => return Ok(None),
    };
    let model = a.account.as_deref().map(plain);
    if !said.says_from(&one.name)
        || negated(message, &names)
        || model.is_some_and(|m| !account_words(&one.name).contains(&m))
    {
        return Ok(None);
    }
    let name = match &a.name {
        Some(name) if has_from(name, &one.name) => {
            let cut = without_from(name.clone(), &one.name);
            // It has "from" the account in another place, or is nothing else.
            if cut == *name {
                return Ok(None);
            }
            Some(cut)
        }
        // Without it in the name and without an account, the model saw no account here.
        _ if a.account.is_none() => return Ok(None),
        name => name.clone(),
    };
    Ok(Some((one.name.clone(), name)))
}

/// "from Everyday", "from my Everyday account".
fn from_words(account: &str) -> impl Iterator<Item = String> {
    let all = account_words(account).into_iter();
    all.flat_map(|a| ["", "my ", "the "].map(|the| format!("from {the}{a}")))
}

fn has_from(name: &str, account: &str) -> bool {
    let name = plain(name);
    from_words(account).any(|part| has_words(&name, &part))
}

/// `name` without "from <account>" at its end; whole if it doesn't end so, or has nothing else.
fn without_from(name: String, account: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let small: Vec<String> = words
        .iter()
        .map(|w| w.trim_end_matches([',', '.']).to_lowercase())
        .collect();
    let small = small.join(" ");
    let end = from_words(account).find_map(|part| {
        let count = part.split_whitespace().count();
        (count < words.len() && small.ends_with(&format!(" {part}"))).then_some(count)
    });
    match end {
        Some(n) => words[..words.len() - n].join(" "),
        None => name,
    }
}

pub(crate) async fn add_transaction(
    env: &Env<'_>,
    turn: &Turn,
    mut a: AddTransaction,
) -> ToolResult {
    let mut g = Given::of(turn);
    let from = from_an_account(env, &g.said, &a)?;
    let found = from.is_some();
    if let Some((account, name)) = from {
        (a.account, a.name) = (Some(account), name);
    }
    let (account, account_field, transfer) = pick_account(env, &mut g, a.account, found)?;
    // Then the user decides: it is never saved by itself.
    g.doubt |= transfer.is_some();
    let currency = match &account {
        Some(a) => a.currency.clone(),
        None => main_of(env)?,
    };
    let asked_category = a.category.is_some();
    let category = g.category(env, a.category);
    let name = g.text(a.name);
    let amount = g.amount(a.amount.clone(), &currency);
    let direction = g.keep(a.direction, |s, d| s.direction(*d == Direction::In));
    let direction = direction.map(|d| match d {
        Direction::Out => "Expense".to_string(),
        Direction::In => "Income".to_string(),
    });
    let date = g.day(a.date.as_deref(), false);
    let asked_note = a.note.is_some();
    let note = g.text(a.note);

    // While the account is open, its currency isn't known.
    let why = account.as_ref().zip(a.amount).and_then(|(account, n)| {
        let wrote = g.said.wrote_other(&[(Some(n), currency.clone())])?;
        let enter = to_enter(account_field.is_some(), &currency);
        Some(other_than(&account.name, &currency, wrote, &enter))
    });
    let mut amount = field("amount", "Amount", FieldKind::Number, amount);
    let why = g.leave_out(&mut amount, why);
    let mut fields = vec![
        field("name", "Name", FieldKind::Text, name),
        amount,
        choice(
            "direction",
            "In or out",
            vec!["Expense".into(), "Income".into()],
            direction,
        ),
        field("date", "Date", FieldKind::Date, date),
    ];
    let choice_of_account = account_field.is_some();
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
    let ((args, summary, saves, into), _) = form(turn, &title, fields, g.doubt, transfer, why, |v, fields| {
        let (id, currency, into) = match value(v, "account") {
            Some(name) => {
                let (id, currency) = account_named(env, &name).map_err(|e| e.text)?;
                (id, currency, name)
            }
            None => match &account {
                Some(a) => (a.id, a.currency.clone(), a.name.clone()),
                None => return Err("Fill in \"Account\".".into()),
            },
        };
        let name = need(v, fields, "name")?;
        let text = need(v, fields, "amount")?;
        let (amount, shown) = positive(&text, shown_in(fields, "amount"), &currency)?;
        let saves = [(Some(amount.clone()), currency.clone())];
        let why = g.said.wrote_other(&saves);
        let why = why.map(|wrote| {
            let enter = to_enter(choice_of_account, &currency);
            other_than(&into, &currency, wrote, &enter)
        });
        retyped(v, fields, &["amount"], why)?;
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
        Ok((args, summary, saves, into))
    })
    .await?;
    let day = args["date"].as_str().map(str::to_string);
    // The model was asked twice for one sentence: a second payment only with a yes.
    let again = added_here(env, turn, &args, &saves[0].1)?;
    let twice = match again {
        true => "This same payment was already added just now.\n",
        false => "",
    };
    let text = format!(
        "{twice}Add this payment to {into}?\n{}",
        before_yes(&summary)
    );
    change(
        env,
        turn,
        again,
        "Add",
        &saves,
        summary,
        day,
        |_, _| Ok(text.clone().into()),
        |c, ws| ledger::add(c, ws, &args).map(drop),
    )
    .await
}

/// Whether this answer has added the same payment as `args` of `ledger::add`.
fn added_here(env: &Env, turn: &Turn, args: &Value, currency: &str) -> Result<bool, ToolError> {
    let amount = positive_amount(args, "amount", currency).map_err(error)?;
    let found = sql(env.data, |c| {
        c.query_row(
            "SELECT EXISTS(SELECT 1 FROM fin_operations o
               JOIN fin_changes x ON x.operation_id = o.id
                 AND x.table_name = 'fin_transactions' AND x.before_json IS NULL
               JOIN fin_transactions t ON t.id = x.row_id
               WHERE o.turn_id = ?1 AND t.account_id = ?2 AND t.amount_minor = ?3
                 AND t.direction = ?4 AND t.transaction_date = ?5
                 AND t.merchant = ?6 COLLATE NOCASE AND t.deleted_at IS NULL)",
            params![
                turn.turn_id,
                args["accountId"].as_i64(),
                amount,
                args["direction"].as_str(),
                args["date"].as_str(),
                args["name"].as_str(),
            ],
            |r| r.get(0),
        )
    });
    found.map_err(error)
}

const TYPE_BOTH: &str = "Type both balances.";

/// What happened to the balance of a deposit or investment, `deposit` of `link_transfer`, in
/// the words of the screens (`transferSaved` in `words.ts`). Empty without one.
fn deposit_line(deposit: &Value, date: &str) -> String {
    let Some(name) = deposit["name"].as_str().map(cut) else {
        return String::new();
    };
    if deposit["balance"].is_null() {
        return format!("Type the balance of {name} once, and zanto counts from there.");
    }
    let value = money(
        &deposit["balance"],
        deposit["currency"].as_str().unwrap_or(""),
    );
    if let Some(covered) = deposit["coveredBy"].as_str() {
        let covered = written(covered);
        return format!("Your balance of {covered} already has it, so {name} stays {value}. If not, change the balance.");
    }
    if date > today().as_str() {
        let date = written(date);
        return format!(
            "It is dated {date}, so {name} is still {value}. zanto counts it from that day."
        );
    }
    match deposit["balance"].as_f64().is_some_and(|b| b < 0.0) {
        true => format!("{name} is now {value}. Type what is left in it, or close it."),
        false => format!("{name} is now {value}."),
    }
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
    let is_deposit = |id: i64| -> Result<bool, ToolError> {
        env.read(|c, ws| Ok(account(c, ws, id)?.kind == BALANCE_ONLY))
    };
    if let (Some(from), Some(to)) = (&from, &to) {
        // One deposit straight to another: nothing to ask that could help.
        if from.0 != to.0 && is_deposit(from.0)? && is_deposit(to.0)? {
            return Err(error(format!("{TYPE_BOTH} {NOTHING}")));
        }
    }
    let main = main_of(env)?;
    let currency = from.as_ref().map_or(&main, |f| &f.1).clone();
    let other = to.as_ref().map_or(&main, |t| &t.1).clone();
    let amount = g.amount(a.amount.clone(), &currency);
    let asked_arrives = a.to_amount.is_some();
    let arrives = g.amount(a.to_amount.clone(), &other);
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
    // A number isn't filled in if it is written for another currency than its side's. While
    // the other side is open, that one's currency can be named too.
    let why = |g: &Given,
               n: Option<Number>,
               side: &Option<(i64, String, String)>,
               opposite: &Option<(i64, String, String)>| {
        let (n, (_, currency, _)) = (n?, side.as_ref()?);
        let wrote = match opposite {
            Some((_, other, _)) => g
                .said
                .wrote_other(&[(Some(n), currency.clone()), (None, other.clone())]),
            None => g.said.beside_other(&n, currency),
        }?;
        Some(other_than(&spelled(side)?, currency, wrote, IN_THE_CHOSEN))
    };
    let mut amount = field("amount", "Amount", FieldKind::Number, amount);
    let out_why = why(&g, a.amount, &from, &to);
    let mut reason = g.leave_out(&mut amount, out_why);
    let mut fields = vec![
        choice("from", "From", names(&options), spelled(&from)),
        choice("to", "To", names(&options), spelled(&to)),
        amount,
        field("date", "Date", FieldKind::Date, date),
    ];
    // Between currencies there is no transfer without what arrives. While the accounts are
    // open, the field is there if they can differ.
    let differ = from.is_some() && to.is_some() && currency != other;
    let open = from.is_none() || to.is_none();
    let can_differ = open && options.iter().any(|a| a.currency != options[0].currency);
    if asked_arrives || differ || can_differ {
        let mut f = field("arrives", "Amount that arrives", FieldKind::Number, arrives);
        let in_why = why(&g, a.to_amount, &to, &from);
        let arrives_why = g.leave_out(&mut f, in_why);
        reason = reason.or(arrives_why);
        f.required = differ;
        fields.push(f);
    }
    let ((first, other_side, other_amount, summary, saves), _) = form(
        turn,
        "Add a transfer",
        fields,
        g.doubt,
        None,
        reason,
        |v, fields| {
            let side = |key: &str| -> Result<(i64, String, String), String> {
                let name = need(v, fields, key)?;
                let (id, currency) = account_named(env, &name).map_err(|e| e.text)?;
                Ok((id, currency, name))
            };
            let ((from, currency, from_name), (to, other, to_name)) = (side("from")?, side("to")?);
            if from == to {
                return Err("Choose two different accounts.".into());
            }
            let money_back = is_deposit(from).map_err(|e| e.text)?;
            if money_back && is_deposit(to).map_err(|e| e.text)? {
                return Err(TYPE_BOTH.into());
            }
            let read = |name: &str, text: &str, currency: &str| {
                positive(text, shown_in(fields, name), currency)
            };
            let (amount, shown) = read("amount", &need(v, fields, "amount")?, &currency)?;
            let arrives = value(v, "arrives")
                .map(|text| read("arrives", &text, &other))
                .transpose()?;
            let number = arrives.as_ref().map(|a| a.0.clone());
            let saves = [
                (Some(amount.clone()), currency.clone()),
                (number.clone(), other.clone()),
            ];
            let why = g.said.wrote_other(&saves).map(|wrote| {
                // The side whose number it stands beside, else the one that sends.
                let beside = |n: &Number, c: &str| g.said.beside_other(n, c).is_some();
                match number.as_ref().is_some_and(|n| beside(n, &other))
                    && !beside(&amount, &currency)
                {
                    true => other_than(&to_name, &other, wrote, IN_THE_CHOSEN),
                    false => other_than(&from_name, &currency, wrote, IN_THE_CHOSEN),
                }
            });
            retyped(v, fields, &["amount", "arrives"], why)?;
            let arrives_in = match arrives {
                Some((_, shown)) if currency != other => format!(", {shown} arrives"),
                None if currency != other => {
                    let why = format!(
                        "{to_name} is in {other}. Enter the amount that arrives in {other}."
                    );
                    return Err(why.into());
                }
                _ => String::new(),
            };
            let date = valid_date(&need(v, fields, "date")?)?;
            let summary = format!(
                "Added a transfer of {shown} from {from_name} to {to_name}{arrives_in}, {date}"
            );
            // What arrives counts only between currencies.
            let (sent, received) = match currency != other {
                true => (amount.clone(), number.unwrap_or(amount)),
                false => (amount.clone(), amount),
            };
            // A deposit takes no payment: from one, the receiving side is added first.
            let (first, second, second_amount) = match money_back {
                false => (
                    json!({ "accountId": from, "direction": "out",
                        "name": format!("Transfer to {to_name}"), "amount": sent, "date": date }),
                    to,
                    received,
                ),
                true => (
                    json!({ "accountId": to, "direction": "in",
                        "name": format!("Transfer from {from_name}"), "amount": received, "date": date }),
                    from,
                    sent,
                ),
            };
            let second_amount = (currency != other).then_some(second_amount);
            Ok((first, second, second_amount, summary, saves))
        },
    )
    .await?;
    let day = first["date"].as_str().map(str::to_string);
    let text = format!("Add this transfer?\n{}", before_yes(&summary));
    change(
        env,
        turn,
        false,
        "Add",
        &saves,
        summary,
        day,
        |_, _| Ok(text.clone().into()),
        |c, ws| {
            let id = ledger::add(c, ws, &first)?["id"].clone();
            let link = json!({ "id": id, "accountId": other_side, "otherAmount": other_amount });
            let done = link_transfer(c, ws, &link)?;
            let date = first["date"].as_str().unwrap_or("");
            Ok(Note(deposit_line(&done["deposit"], date)))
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
    let currencies = env.read(|c, ws| {
        let all = ids.iter().map(|id| Ok(payment(c, ws, *id)?.currency));
        all.collect::<Res<std::collections::BTreeSet<String>>>()
    })?;
    // An amount and an account go with one currency.
    if currencies.len() > 1 && (set.amount.is_some() || set.account.is_some()) {
        return Err(error(format!(
            "These payments are in different currencies. Change them separately. {NOTHING}"
        )));
    }
    // Read only for those two.
    let currency = currencies.into_iter().next().unwrap_or_default();
    let mut g = Given::of(turn);
    let mut fields = Vec::new();
    let mut transfer = None;
    if let Some(name) = set.account {
        let (name, line) = for_payment(env, &g.said, Some(&name), false)?;
        g.doubt |= line.is_some();
        transfer = line;
        let found = name.map(|n| account_named(env, &n)).transpose()?;
        let options = payment_accounts(env, found.as_ref().map(|f| f.0))?;
        let spelled = found.and_then(|f| options.iter().find(|a| a.id == f.0));
        let spelled = spelled.map(|a| a.name.clone());
        fields.push(choice("account", "Account", names(&options), spelled));
    }
    // Leaving out, and taking a note or a category away, have no value to check: the yes/no
    // card asks.
    let no_category = set
        .category
        .as_ref()
        .is_some_and(|c| c.trim().eq_ignore_ascii_case("none"));
    if let Some(category) = set.category.filter(|_| !no_category) {
        let kept = g.category(env, Some(category));
        let mut options = category_names(env, None)?;
        options.push("None".into());
        fields.push(choice("category", "Category", options, kept));
    }
    if let Some(name) = set.name {
        let name = g.text(Some(name));
        fields.push(field("name", "Name", FieldKind::Text, name));
    }
    let no_note = set.note.as_ref().is_some_and(|n| n.trim().is_empty());
    if let Some(note) = set.note.filter(|_| !no_note) {
        let note = g.text(Some(note));
        fields.push(field("note", "Note", FieldKind::Text, note));
    }
    if let Some(date) = set.date {
        let date = g.said.said_day(&date, false);
        g.doubt |= date.doubt;
        fields.push(field("date", "Date", FieldKind::Date, date.value));
    }
    let other = |g: &Given, n: &Number| {
        let wrote = g.said.wrote_other(&[(Some(n.clone()), currency.clone())])?;
        let subject = match ids.len() {
            1 => "This payment",
            _ => "Each of these payments",
        };
        let enter = format!("the amount in {currency}");
        Some(other_than(subject, &currency, wrote, &enter))
    };
    let mut reason = None;
    if let Some(n) = set.amount {
        let amount = g.amount(Some(n.clone()), &currency);
        let mut amount = field("amount", "Amount", FieldKind::Number, amount);
        let why = other(&g, &n);
        reason = g.leave_out(&mut amount, why);
        fields.push(amount);
    }
    let takes_away = excluded.is_some() || no_note || no_category;
    if fields.is_empty() && !takes_away {
        return Err(error(format!("Say what to change. {NOTHING}")));
    }
    // Which payment the values are for.
    let of = env.read(|c, ws| Ok(lines(c, ws, &ids)?.1))?;
    let title = match of.as_slice() {
        [one] => format!("Change this payment: {one}"),
        _ => format!("Change {}", payments_word(ids.len())),
    };
    // With nothing to fill there is no form.
    let ((mut set, mut what, printed, saves), _) = form(
        turn,
        &title,
        fields,
        g.doubt,
        transfer,
        reason,
        |v, fields| {
            let mut set = Values::new();
            let mut what = Vec::new();
            let mut printed = false;
            let mut saves = Vec::new();
            for f in fields {
                let text = need(v, fields, &f.name)?;
                match f.name.as_str() {
                    "account" => {
                        let (id, other) = account_named(env, &text).map_err(|e| e.text)?;
                        if other != currency {
                            return Err(format!(
                                "{text} is in {other}, but this payment is in {currency}. Choose \
                             an account in {currency}."
                            )
                            .into());
                        }
                        saves = vec![(None, other)];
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
                        let (amount, shown) =
                            positive(&text, shown_in(fields, "amount"), &currency)?;
                        retyped(v, fields, &["amount"], other(&g, &amount))?;
                        saves = vec![(Some(amount.clone()), currency.clone())];
                        set.insert("amount".into(), Value::Number(amount));
                        what.push(format!("amount {shown}"));
                        printed = true;
                    }
                }
            }
            Ok((set, what, printed, saves))
        },
    )
    .await?;
    if no_category {
        set.insert("category".into(), Value::Null);
        what.push("no category".into());
    }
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
    let ask = takes_away || ids.len() > 1 || (imported && printed);
    let what = what.join(", ");
    let summary = format!("Changed {}: {what}", some_of(ids.len(), &a.ids));
    let title = match ids.len() {
        1 => format!("Change this payment to: {what}?"),
        n => format!("Change these {} to: {what}?", payments_word(n)),
    };
    change(
        env,
        turn,
        ask,
        "Change",
        &saves,
        summary,
        None,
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
        &[],
        summary,
        None,
        |c, ws| Ok(question(&title, &lines(c, ws, &ids)?.1)),
        |c, ws| ledger::delete(c, ws, &json!({ "ids": ids })).map(drop),
    )
    .await
}

pub(crate) async fn set_budget(env: &Env<'_>, turn: &Turn, a: SetBudget) -> ToolResult {
    let remove = a.remove == Some(true);
    let main = main_of(env)?;
    let mut g = Given::of(turn);
    let (category, currency, limit, saves) = if remove {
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
                form(
                    turn,
                    "Remove a budget",
                    fields,
                    false,
                    None,
                    None,
                    |v, f| Ok(need(v, f, "category")?),
                )
                .await?
                .0
            }
        };
        let currency = match &a.currency {
            Some(c) => currency_code(c).map_err(error)?,
            None => main,
        };
        let saves = [(None, currency.clone())];
        (category, currency, None, saves)
    } else {
        let category = g.category(env, a.category);
        // The main currency; another one only from the form.
        g.doubt |= a
            .currency
            .as_deref()
            .is_some_and(|c| currency_code(c).ok().as_ref() != Some(&main));
        let currency = main;
        let in_it = |g: &Given, n: &Number, currency: &str| {
            let wrote = g
                .said
                .wrote_other(&[(Some(n.clone()), currency.to_string())])?;
            let enter = "the limit in that currency, or change the currency";
            Some(other_than("This budget", currency, wrote, enter))
        };
        let limit = g.amount(a.limit.clone(), &currency);
        let mut limit = field("limit", "Monthly limit", FieldKind::Number, limit);
        let why = a.limit.and_then(|n| in_it(&g, &n, &currency));
        let reason = g.leave_out(&mut limit, why);
        let options = category_names(env, Some("expense"))?;
        let fields = vec![
            choice("category", "Category", options, category),
            limit,
            field("currency", "Currency", FieldKind::Text, Some(currency)),
        ];
        let (out, _) = form(
            turn,
            "Set a budget",
            fields,
            g.doubt,
            None,
            reason,
            |v, fields| {
                let category = need(v, fields, "category")?;
                let category = category_named(env, &category).map_err(|e| e.text)?;
                let currency = currency_code(&need(v, fields, "currency")?)?;
                let limit = need(v, fields, "limit")?;
                let (limit, shown) = positive(&limit, shown_in(fields, "limit"), &currency)?;
                retyped(v, fields, &["limit"], in_it(&g, &limit, &currency))?;
                let saves = [(Some(limit.clone()), currency.clone())];
                Ok((category, currency, Some((limit, shown)), saves))
            },
        )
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
    let text = format!("{}?", before_yes(&summary));
    change(
        env,
        turn,
        remove,
        if remove { "Remove" } else { "Save" },
        &saves,
        summary,
        None,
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
    let (args, summary, saves, into) = if remove {
        let name = match a.name {
            Some(name) => name,
            None => {
                let options = all
                    .iter()
                    .filter_map(|g| Some(g["name"].as_str()?.to_string()));
                let fields = vec![choice("name", "Goal", options.collect(), None)];
                form(turn, "Remove a goal", fields, false, None, None, |v, f| {
                    Ok(need(v, f, "name")?)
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
            Vec::new(),
            None,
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
        let known = account_name.is_some() || old.is_some();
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
        let target = g.amount(a.target.clone(), &currency);
        let asked_date = a.target_date.is_some();
        let date = a.target_date.and_then(|d| {
            let date = g.said.said_day(&d, true);
            g.doubt |= date.doubt;
            date.value
        });
        let show = |asked: bool| new || unknown || asked;
        let needed = |f: Field| if new { f } else { optional(f) };
        let choice_of_account = show(asked_account) && open.len() > 1;
        // While the account of a new goal is open, its currency isn't known.
        let why = a.target.filter(|_| known).and_then(|n| {
            let wrote = g.said.wrote_other(&[(Some(n), currency.clone())])?;
            let subject = account_name.as_deref().unwrap_or("This goal");
            let enter = to_enter(choice_of_account, &currency);
            Some(other_than(subject, &currency, wrote, &enter))
        });
        let mut reason = None;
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
            let mut target = field("target", "Target", FieldKind::Number, target);
            reason = g.leave_out(&mut target, why);
            fields.push(needed(target));
        }
        if show(asked_date) {
            let f = field("date", "Target date", FieldKind::Date, date);
            fields.push(optional(f));
        }
        let (out, asked) = form(turn, "Save a goal", fields, g.doubt, None, reason, |v, fields| {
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
            let into = id
                .map(|id| env.read(|c, ws| Ok(self::account(c, ws, id)?.name)))
                .transpose()
                .map_err(|e| e.text)?;
            let mut number = None;
            if let Some(target) = value(v, "target") {
                let shown = shown_in(fields, "target");
                let target = positive(&target, shown, &currency)?.0;
                let saves = [(Some(target.clone()), currency.clone())];
                let why = g.said.wrote_other(&saves).map(|wrote| {
                    let subject = into.as_deref().unwrap_or("This goal");
                    let enter = to_enter(choice_of_account, &currency);
                    other_than(subject, &currency, wrote, &enter)
                });
                retyped(v, fields, &["target"], why)?;
                args["target"] = json!(target);
                number = Some(target);
            }
            let money_sent = number.is_some() || value(v, "account").is_some();
            let saves: Vec<_> = money_sent
                .then(|| (number, currency.clone()))
                .into_iter()
                .collect();
            if let Some(date) = value(v, "date") {
                args["targetDate"] = json!(valid_date(&date)?);
            }
            if args["kind"].is_null() || args["accountId"].is_null() || args["target"].is_null() {
                let why = format!("A new goal needs kind, account and target. Goals: {goals}.");
                return Err(why.into());
            }
            let verb = if old.is_some() { "Changed" } else { "Added" };
            let target = money(&args["target"], &currency);
            let summary = format!("{verb} the goal {name}, target {target}");
            Ok((args, summary, saves, into))
        })
        .await?;
        if let Some(old) = all.iter().find(|g| asked && g["id"] == out.0["id"]) {
            let keys = ["name", "kind", "accountId", "target", "targetDate"];
            unchanged(env, "goals", old, &keys)?;
        }
        out
    };
    let text = match into {
        Some(account) => format!("{}, in {account}?", before_yes(&summary)),
        None => format!("{}?", before_yes(&summary)),
    };
    change(
        env,
        turn,
        remove,
        if remove { "Remove" } else { "Save" },
        &saves,
        summary,
        None,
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
    let ((args, summary), _) = form(
        turn,
        "Add a category",
        fields,
        g.doubt,
        None,
        None,
        |v, fields| {
            let name = need(v, fields, "name")?;
            let kind = need(v, fields, "type")?.to_lowercase();
            let summary = format!("Added the {kind} category {name}");
            Ok((json!({ "name": name, "type": kind }), summary))
        },
    )
    .await?;
    let text = format!("{}?", before_yes(&summary));
    change(
        env,
        turn,
        false,
        "Add",
        &[],
        summary,
        None,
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
    let ((contains, category), _) = form(
        turn,
        "Add a rule",
        fields,
        g.doubt,
        None,
        None,
        |v, fields| {
            let contains = need(v, fields, "contains")?.to_lowercase();
            let category = need(v, fields, "category")?;
            let category = category_named(env, &category).map_err(|e| e.text)?;
            Ok((contains, category))
        },
    )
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
        &[],
        summary.clone(),
        None,
        |c, ws| {
            let ids = older_ids(c, ws)?;
            Ok(question(&format!("{summary}?"), &lines(c, ws, &ids)?.1))
        },
        |c, ws| save_rule(c, ws, &args).map(drop),
    )
    .await
}

const DEPOSIT_KIND: &str = "Deposit or investment";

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
    let old_deposit = old.is_some_and(|o| o["type"] == BALANCE_ONLY);
    let said_deposit = g.said.any(DEPOSIT_WORDS);
    let said_checking = g.said.any(&["checking", "current"]);
    if let (Some(_), Some(k)) = (old, a.kind) {
        let to_deposit = k == AccountType::Investment;
        let said = match k {
            AccountType::Investment => said_deposit,
            AccountType::Checking => said_checking,
            AccountType::Savings => g.said.any(&["savings", "saving"]),
            AccountType::Credit => g.said.any(&["credit"]),
            AccountType::Cash => g.said.any(&["cash"]),
        };
        if to_deposit != old_deposit && said {
            return Err(error(format!(
                "The kind can't change to or from a deposit or investment. {NOTHING}"
            )));
        }
    }
    // The kind of a deposit or investment is fixed, and no other account can become one.
    let kind_given = a
        .kind
        .filter(|k| !old_deposit && (new || *k != AccountType::Investment));
    let asked_kind = !old_deposit && a.kind.is_some();
    // For a new account, "checking" is zanto's own start. If the user spoke of a deposit and
    // the model names no kind, the form asks, with the deposit filled in.
    let kind = kind_given.filter(|k| {
        let said = match k {
            AccountType::Checking => said_checking,
            AccountType::Savings => g.said.any(&["savings", "saving"]),
            AccountType::Credit => g.said.any(&["credit"]),
            AccountType::Cash => g.said.any(&["cash"]),
            AccountType::Investment => said_deposit,
        };
        let start = new && *k == AccountType::Checking && !said_deposit;
        let fails = !said && !start;
        g.doubt |= fails;
        !fails
    });
    let spoke_of_one = said_deposit && !said_checking;
    let start = match spoke_of_one {
        true => AccountType::Investment,
        false => AccountType::Checking,
    };
    g.doubt |= new && !asked_kind && spoke_of_one;
    let kind = kind
        .or((new && !asked_kind).then_some(start))
        .map(|k| match k {
            AccountType::Checking => "Checking".to_string(),
            AccountType::Savings => "Savings".to_string(),
            AccountType::Credit => "Credit".to_string(),
            AccountType::Cash => "Cash".to_string(),
            AccountType::Investment => DEPOSIT_KIND.to_string(),
        });
    let asked_currency = a.currency.is_some();
    let currency = match (&a.currency, old_currency) {
        // An account keeps its currency unless the form changes it.
        (Some(given), Some(old)) => {
            g.doubt |= currency_code(given).ok().as_deref() != Some(old);
            Some(old.to_string())
        }
        (Some(given), None) => {
            let code = currency_code(given);
            let said = g.said.text(given) || code.as_ref().is_ok_and(|c| g.said.currency(c));
            match code {
                _ if said => Some(currency_code(given).map_err(error)?),
                Ok(code) if code == main => Some(code),
                _ => {
                    g.doubt = true;
                    Some(main.clone())
                }
            }
        }
        (None, _) => new.then(|| main.clone()),
    };
    let amount_in = currency
        .clone()
        .or(old_currency.map(str::to_string))
        .unwrap_or(main);
    let asked_balance = a.balance.is_some();
    let balance = g.balance(a.balance.clone(), &amount_in);
    let called = name.as_deref().or(old.and_then(|o| o["name"].as_str()));
    let called = called.map_or("This account".to_string(), cut);
    let in_it = |g: &Given, n: &Number, currency: &str, account: &str| {
        let wrote = g
            .said
            .wrote_other(&[(Some(n.clone()), currency.to_string())])?;
        let enter = "the balance in the currency of the account";
        Some(other_than(account, currency, wrote, enter))
    };
    let mut reason = None;
    let date = asked_balance
        .then(|| g.day(a.balance_date.as_deref(), false))
        .flatten();

    let mut fields = Vec::new();
    if new || asked_name {
        fields.push(field("name", "Name", FieldKind::Text, name));
    }
    if new || asked_kind {
        let mut options = vec!["Checking", "Savings", "Credit", "Cash"];
        if new {
            options.push(DEPOSIT_KIND);
        }
        let options = options.iter().map(|o| o.to_string()).collect();
        fields.push(choice("type", "Type", options, kind));
    }
    if new || asked_currency {
        fields.push(field("currency", "Currency", FieldKind::Text, currency));
    }
    if new || asked_balance {
        let mut balance = field("balance", "Balance", FieldKind::Number, balance);
        let why = a.balance.and_then(|n| in_it(&g, &n, &amount_in, &called));
        reason = g.leave_out(&mut balance, why);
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
    let ((args, summary, before, has_balance, saves), asked) =
        form(turn, &title, fields, g.doubt, None, reason, |v, fields| {
            let wanted = |name: &str| -> Result<Option<String>, String> {
                match fields.iter().find(|f| f.name == name) {
                    Some(f) if f.required => need(v, fields, name).map(Some),
                    _ => Ok(value(v, name)),
                }
            };
            let name = wanted("name")?.map_or_else(|| kept("name"), |n| json!(n));
            let kind = wanted("type")?.map_or_else(
                || kept("type"),
                |k| match k.as_str() {
                    DEPOSIT_KIND => json!(BALANCE_ONLY),
                    _ => json!(k.to_lowercase()),
                },
            );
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
            let mut number = None;
            if let Some(text) = &balance {
                let shown = shown_in(fields, "balance");
                let (amount, _, shown) = entered(text, shown, &currency)?;
                let why = in_it(&g, &amount, &currency, &shown_name);
                retyped(v, fields, &["balance"], why)?;
                number = Some(amount.clone());
                let date = match value(v, "balance_date") {
                    Some(d) => valid_date(&d)?,
                    None => today(),
                };
                args["balance"] = json!({ "amount": amount, "date": date });
                summary += &format!(", balance {shown} on {date}");
                if let Some(o) = old {
                    before = format!("\nBalance now: {}", balance_text(o));
                }
            }
            // Only if money or its currency is saved.
            let money_sent = new || balance.is_some() || value(v, "currency").is_some();
            let saves: Vec<_> = money_sent
                .then(|| (number, currency.clone()))
                .into_iter()
                .collect();
            Ok((args, summary, before, balance.is_some(), saves))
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
        &saves,
        summary.clone(),
        None,
        |c, ws| {
            // The balance can have moved since it was shown.
            let now = match id {
                Some(id) => balances(c, ws, &today())?.get(&id).copied(),
                None => None,
            };
            let text = format!("{}?{before}", before_yes(&summary));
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
    let (found, account_field, _) = pick_account(env, &mut g, a.account, false)?;
    let fields = account_field.into_iter().collect();
    let ((account, account_name, currency), _) = form(
        turn,
        "Import into which account?",
        fields,
        g.doubt,
        None,
        None,
        |v, _| match value(v, "account") {
            Some(name) => {
                let (id, currency) = account_named(env, &name).map_err(|e| e.text)?;
                Ok((id, name, currency))
            }
            None => match &found {
                Some(a) => Ok((a.id, a.name.clone(), a.currency.clone())),
                None => Err("Fill in \"Account\".".into()),
            },
        },
    )
    .await?;
    let path = std::path::PathBuf::from(&a.path);
    let args = json!({ "accountId": account, "choices": {}, "balances": null });
    let line = wrote_line(turn, &[(None, currency.clone())]);
    let into = match &line {
        Some(_) => format!("{account_name} ({currency})"),
        None => account_name.clone(),
    };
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
            "Import {} into {into}?\n{} from {} to {}{}",
            preview["file"].as_str().unwrap_or("this file"),
            payments_word(rows),
            result["start"].as_str().unwrap_or(""),
            result["end"].as_str().unwrap_or(""),
            line.as_deref().unwrap_or_default(),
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
            turn.done(Done::Saved(None));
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
    let found = env.read(open)?;
    let missing = found["reason"] == json!("missing");
    if missing && a.same {
        return Err(error(format!(
            "The statement doesn't have this payment, so there is nothing to keep as one. To remove it, delete the payment. {NOTHING}"
        )));
    }
    if a.same && found["kind"] == json!("same") {
        let side = |name: &str| found[name]["id"].as_i64().unwrap_or_default();
        // Refused before the user is asked for a yes.
        env.read(|c, _| {
            matching::check_transfers(c, side("first"), side("second")).map(|()| Value::Null)
        })?;
    }
    let statement = found["reason"] == json!("statement");
    let (question, done) = match (found["kind"].as_str(), a.same) {
        (_, false) if missing => ("Keep the payment you typed?", "Kept the payment you typed"),
        (Some("same"), true) if statement => (
            "Count these as one payment, with the statement's amount and date?",
            "Counted once, with the statement's amount and date",
        ),
        (Some("same"), true) => ("Count these as one payment?", "Counted once"),
        (Some("same"), false) => (
            "Keep both, as two different payments?",
            "Kept both as two payments",
        ),
        (_, true) => ("Mark these two as a transfer?", "Marked as a transfer"),
        (_, false) => (
            "Mark these two as not a transfer?",
            "Marked as not a transfer",
        ),
    };
    let summary = format!("Answered a question: {done}");
    let args = json!({ "ids": [a.id] });
    change(
        env,
        turn,
        true,
        "Confirm",
        &[],
        summary,
        None,
        |c, ws| Ok(format!("{question}\n{}", pair(&open(c, ws)?)).into()),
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
        turn.done(Done::Saved(None));
        return Ok(format!("Undone: {what}."));
    }
    Err(error(format!("The data keeps changing. {NOTHING}")))
}

/// Whether a tool adds, changes, deletes or undoes something, so that zanto words the end of
/// the answer. A statement's result needs the assistant's words.
pub(crate) fn is_change(name: &str) -> bool {
    matches!(
        name,
        "add_transaction"
            | "add_transfer"
            | "set_budget"
            | "set_goal"
            | "save_account"
            | "add_category"
            | "add_rule"
            | "change_transactions"
            | "delete_transactions"
            | "undo_last"
    )
}

/// The line that ends an answer after changes, from what was saved. No amounts: the change
/// cards show them, and "Hide amounts" doesn't cover text. An import isn't named: its card
/// shows it.
pub(crate) fn closing_line(done: &[(String, Done)]) -> String {
    let mut saved = Vec::new();
    let mut declined = Vec::new();
    let mut imported = false;
    for (tool, done) in done {
        match done {
            Done::Saved(_) if tool == "import_statement" => imported = true,
            Done::Declined if tool == "import_statement" => {}
            Done::Saved(day) => saved.push((tool.as_str(), day.as_deref())),
            Done::Declined => declined.push(tool.as_str()),
        }
    }
    let mut out = saved_line(&saved);
    if !declined.is_empty() {
        let adds = |t: &&str| {
            matches!(
                *t,
                "add_transaction" | "add_transfer" | "add_category" | "add_rule"
            )
        };
        let what = if declined.iter().all(adds) {
            "added"
        } else {
            "changed"
        };
        out = match (out.is_empty(), imported) {
            (true, false) => format!("Nothing was {what}."),
            (true, true) => format!("Nothing else was {what}."),
            (false, _) => format!("{out} Nothing else was {what}."),
        };
    }
    match out.is_empty() {
        true => "Nothing was changed.".into(),
        false => out,
    }
}

/// Changes of one kind, for one sentence.
struct Kind<'a> {
    tool: &'a str,
    count: usize,
    days: Vec<&'a str>,
}

/// A sentence for each kind of change, in the order they happened, or nothing. Past four,
/// the rest is counted.
fn saved_line(saved: &[(&str, Option<&str>)]) -> String {
    let mut kinds: Vec<Kind> = Vec::new();
    // Nothing is put together across an undo: "2 payments" would hide that one was undone.
    let mut from = 0;
    for &(tool, day) in saved {
        let undo = tool == "undo_last";
        if undo {
            from = kinds.len().saturating_sub(1);
        }
        let at = match kinds[from..].iter().position(|k| k.tool == tool) {
            Some(at) => from + at,
            None => {
                kinds.push(Kind {
                    tool,
                    count: 0,
                    days: Vec::new(),
                });
                kinds.len() - 1
            }
        };
        kinds[at].count += 1;
        kinds[at].days.extend(day);
        if undo {
            from = at;
        }
    }
    let out: Vec<String> = kinds.into_iter().map(sentence).collect();
    out.join(" ")
}

fn sentence(mut kind: Kind) -> String {
    kind.days.sort_unstable();
    kind.days.dedup();
    let days: Vec<String> = kind.days.into_iter().map(written).collect();
    let dated = match days.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    };
    let count = kind.count;
    let one = |one: &str, many: &str| match count {
        1 => format!("the {one}"),
        _ => format!("{count} {many}"),
    };
    match kind.tool {
        "add_transaction" => format!("Added {}, dated {dated}.", one("payment", "payments")),
        "add_transfer" => format!("Added {}, dated {dated}.", one("transfer", "transfers")),
        "add_category" => format!("Added {}.", one("category", "categories")),
        "add_rule" => format!("Added {}.", one("rule", "rules")),
        "answer_review" => format!("Answered {}.", one("question", "questions")),
        "set_budget" => "Changed your budgets.".into(),
        "set_goal" => "Changed your goals.".into(),
        "save_account" => "Changed your accounts.".into(),
        "change_transactions" => "Changed your payments.".into(),
        "delete_transactions" => "Deleted from your payments.".into(),
        "undo_last" if count == 1 => "The last change was undone.".into(),
        "undo_last" => format!("The last {count} changes were undone."),
        _ => "Done.".into(),
    }
}

/// "2026-12-30" as the window writes days: "30 Dec 2026".
pub(crate) fn written(day: &str) -> String {
    let mut parts = day.splitn(3, '-');
    let year = parts.next().unwrap_or_default();
    let month = parts.next().and_then(|m| m.parse::<usize>().ok());
    let date = parts.next().and_then(|d| d.parse::<u8>().ok());
    match (month.and_then(|m| MONTHS.get(m.wrapping_sub(1))), date) {
        (Some(month), Some(date)) => {
            format!(
                "{date} {}{} {year}",
                month[..1].to_uppercase(),
                &month[1..3]
            )
        }
        _ => day.to_string(),
    }
}
