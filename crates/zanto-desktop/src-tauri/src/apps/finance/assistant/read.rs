//! The tools that only look, the next steps and the line below an answer.

use super::*;

/// The newest month with payments that has this number, or this very month.
fn month_of(given: &str, months: &[String]) -> Result<String, ToolError> {
    let given = given.trim().to_lowercase();
    if month_days(&given).is_ok() {
        return Ok(given);
    }
    // "this month", "last month" and other words for one whole month.
    if let Some((from, to)) = said::span(&given, &today()) {
        let month = from.get(..7).unwrap_or_default();
        if from.ends_with("-01") && month_days(month).is_ok_and(|m| m.1 == to) {
            return Ok(month.into());
        }
    }
    let mut words = given.split_whitespace();
    let number = words.next().and_then(month_named);
    let number = number.ok_or_else(|| error("Give the month as 2026-10 or October."))?;
    if let Some(year) = words.next().and_then(|y| y.parse::<u32>().ok()) {
        return Ok(format!("{year}-{number:02}"));
    }
    let tail = format!("-{number:02}");
    Ok(months
        .iter()
        .find(|m| m.ends_with(&tail))
        .cloned()
        .unwrap_or_else(|| latest(&tail, &today())))
}

/// The last month with this ending ("-09") that has begun.
fn latest(tail: &str, today: &str) -> String {
    let year: u32 = today[..4].parse().unwrap_or(0);
    let begun = *tail <= today[4..7];
    format!("{}{tail}", if begun { year } else { year - 1 })
}

/// The months with payments, the newest first.
pub(super) fn months(env: &Env) -> Result<Vec<String>, ToolError> {
    env.read(|c, ws| {
        Ok(Found::new(c, ws, &Filter::default())?.read(
            c,
            "DISTINCT substr(date, 1, 7)",
            &format!("{NOT_ON_DEPOSIT} ORDER BY 1 DESC"),
            |r| r.get(0),
        )?)
    })
}

pub(super) fn data_from(months: &[String]) -> String {
    match (months.last(), months.first()) {
        (Some(from), Some(to)) => format!("Data from {from} to {to}."),
        _ => "There are no payments yet.".into(),
    }
}

/// The balance of an account, as `accounts` has it. One that nobody knows (`known_balances`)
/// is not said: its payments added up, or 0, would be false.
pub(super) fn balance_text(a: &Value) -> String {
    match a["balanceDate"].is_null() {
        true => "unknown".into(),
        false => money(&a["balance"], a["currency"].as_str().unwrap_or("")),
    }
}

pub(crate) fn finance_facts(env: &Env) -> ToolResult {
    let accounts = env.query("accounts", json!({}))?;
    let categories = env.query("categories", json!({}))?;
    let goals = env.query("goals", json!({}))?;
    let subscriptions = env.query("subscriptions", json!({}))?;
    let overview = env.query("overview", json!({}))?;
    let currency = overview["currency"].as_str().unwrap_or("").to_string();
    let month = overview["month"].as_str().unwrap_or("").to_string();
    let budgets = env.query("budgets", json!({ "month": month }))?;
    let empty = Vec::new();
    let list = |v: &Value| v.as_array().unwrap_or(&empty).clone();
    let text = |v: &Value| cut(v.as_str().unwrap_or(""));

    let mut out = format!(
        "Today is {}. Main currency: {currency}.\nAccounts:",
        today()
    );
    for a in list(&accounts["accounts"]) {
        let deposit = a["type"] == BALANCE_ONLY;
        out += &format!(
            "\n- {} (id {}, {}{}): balance {}",
            text(&a["name"]),
            a["id"],
            match deposit {
                true => "deposit or investment".to_string(),
                false => text(&a["type"]),
            },
            if a["closed"] == json!(true) {
                ", closed"
            } else {
                ""
            },
            balance_text(&a),
        );
        out += &match (deposit, a["balanceDate"].as_str()) {
            (true, Some(typed)) => format!(", last typed {typed}"),
            // Said here, or a model answers "import a statement".
            (true, None) => ", which the user types (no payments, no statement import)".into(),
            (false, _) => format!(", data until {}", a["asOf"].as_str().unwrap_or("nothing")),
        };
    }
    let names = list(&categories["categories"]);
    let of = |kind: &str| {
        let all = names.iter().filter(|c| c["type"] == kind);
        all.map(|c| text(&c["name"])).collect::<Vec<_>>().join(", ")
    };
    for total in list(&accounts["totals"]) {
        let cur = text(&total["currency"]);
        out += &format!(
            "\nAll accounts together, debts subtracted: {}",
            money(&total["amount"], &cur)
        );
        let unknown: Vec<String> = list(&accounts["accounts"])
            .iter()
            .filter(|a| a["currency"] == total["currency"] && a["balanceDate"].is_null())
            .map(|a| text(&a["name"]))
            .collect();
        if !unknown.is_empty() {
            let of = match unknown.len() {
                1 => "balance of",
                _ => "balances of",
            };
            out += &format!(", not exact: unknown {of} {}", unknown.join(", "));
        }
    }
    out += &format!("\nSpending categories: {}", of("expense"));
    out += &format!("\nIncome categories: {}", of("income"));
    out += "\nMonthly budgets (month_summary has what was spent of them in a month):";
    for b in list(&budgets["budgets"]) {
        let cur = text(&b["currency"]);
        out += &format!("\n- {} {}", text(&b["category"]), money(&b["limit"], &cur));
    }
    out += "\nGoals:";
    for g in list(&goals["goals"]) {
        let cur = text(&g["currency"]);
        let name = text(&g["name"]);
        let target = money(&g["target"], &cur);
        if g["problem"] == "not_counted" {
            out += &format!(
                "\n- {name}: target {target}, not counted, another goal uses this account"
            );
            continue;
        }
        out += &match g["reached"].is_null() {
            true => format!(
                "\n- {name}: target {target}. The balance of {} is unknown.",
                text(&g["account"])
            ),
            false => format!(
                "\n- {name}: reached {} of {target}",
                money(&g["reached"], &cur)
            ),
        };
    }
    out += "\nSubscriptions:";
    for s in list(&subscriptions["subscriptions"]) {
        out += &format!(
            "\n- {}: {}, next {}",
            text(&s["name"]),
            money(&s["amount"], &text(&s["currency"])),
            text(&s["nextDate"])
        );
    }
    let left = &overview["leftToSpend"];
    let m = |key: &str| money(&left[key], &currency);
    out += &match left["state"].as_str() {
        Some("ok") => format!(
            "\nLeft to spend this month: {} (income {} - spent {} - open budgets {} - subscriptions due {})",
            m("amount"), m("income"), m("spent"), m("budgets"), m("subscriptions")
        ),
        Some("no_income") => "\nLeft to spend: unknown, no monthly income is set.".into(),
        Some("old_data") => "\nLeft to spend: unknown, the data is older than a week.".into(),
        _ => String::new(),
    };
    out += &format!("\n{}", data_from(&months(env)?));
    let quality = doubts(&overview["quality"]);
    Ok(format!("{}\n{quality}", outside(out)))
}

/// The income of some days by category (below 0, as `SPENT` adds up), and what went between own
/// accounts: the receiving account and how much.
#[allow(clippy::type_complexity)]
pub(super) fn income_and_transfers(
    c: &Connection,
    ws: &str,
    from: &str,
    to: &str,
    currency: &str,
) -> Res<(Vec<(Option<String>, i64)>, Vec<String>)> {
    let mut filter = Filter {
        currency: Some(currency.to_string()),
        from: Some(from.into()),
        to: Some(to.into()),
        counts: Some("income".into()),
        ..Default::default()
    };
    let income: Vec<(Option<String>, i64)> = Found::new(c, ws, &filter)?.read(
        c,
        &format!("category, {SPENT}"),
        "GROUP BY category ORDER BY 2",
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    (filter.counts, filter.kind) = (None, Some("transfer".into()));
    let transfers: Vec<(i64, i64)> = Found::new(c, ws, &filter)?.read(
        c,
        "account_id, SUM(amount)",
        "AND direction = 'in' GROUP BY account_id",
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let accounts = load_accounts(c, ws)?;
    let dec = decimals(currency);
    let transfers = transfers
        .iter()
        .filter_map(|(id, minor)| {
            let account = accounts.iter().find(|a| a.id == *id)?;
            let amount = signed(*minor, dec);
            Some(format!("{amount} {currency} into {}", cut(&account.name)))
        })
        .collect();
    Ok((income, transfers))
}

pub(crate) fn month_summary(env: &Env, turn: &Turn, args: MonthSummary) -> ToolResult {
    let months = months(env)?;
    let month = month_of(&args.month, &months)?;
    let mut query = json!({ "month": month });
    if let Some(currency) = &args.currency {
        query["currency"] = json!(currency);
    }
    let now = env.query("overview", query.clone())?;
    let currency = now["currency"].as_str().unwrap_or("").to_string();
    if now["count"] == json!(0) {
        let near = months
            .first()
            .map_or(String::new(), |m| format!(" Did you mean {m}?"));
        return Ok(format!(
            "No payments in {month} in {currency}. {}{near}",
            data_from(&months)
        ));
    }
    let before = last_n_months(&month, 2)[0].clone();
    query["month"] = json!(before);
    let previous = env.query("overview", query)?;
    let has_previous = previous["count"].as_i64().unwrap_or(0) > 0;
    let spent_in = |month: &str| {
        env.read(|c, ws| {
            let all = spent_by_category(c, ws, month)?.into_iter();
            Ok(all
                .filter(|((of, _), _)| *of == currency)
                .map(|((_, category), minor)| (category, minor))
                .collect::<HashMap<_, _>>())
        })
    };
    let (this, last) = (spent_in(&month)?, spent_in(&before)?);
    let mut categories: Vec<_> = this.into_iter().collect();
    categories.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let dec = decimals(&currency);
    let amount = |minor: i64| format!("{} {currency}", signed(minor, dec));
    let (income, budgets, transfers) = env.read(|c, ws| {
        let (from, to) = month_days(&month)?;
        let (income, transfers) = income_and_transfers(c, ws, &from, &to, &currency)?;
        let mut budgets = load_budgets(c, ws, &month)?;
        budgets.retain(|b| b.currency == currency);
        Ok((income, budgets, transfers))
    })?;
    let mut out = format!(
        "{month}, {currency}.\nIncome {}",
        money(&now["income"], &currency)
    );
    let parts: Vec<String> = income
        .into_iter()
        .map(|(name, spent)| {
            let name = name.unwrap_or_else(|| "without a category".into());
            format!("{name} {}", amount(-spent))
        })
        .collect();
    if !parts.is_empty() {
        out += &format!(": {}", parts.join(", "));
    }
    out += &format!(
        ".\nSpent {}.\nIncome minus spent: {}.",
        money(&now["spent"], &currency),
        money(&now["net"], &currency),
    );
    out += &match has_previous {
        true => format!(
            "\nMonth before ({before}): income {}, spent {}.",
            money(&previous["income"], &currency),
            money(&previous["spent"], &currency)
        ),
        false => format!("\nNo data for the month before ({before})."),
    };
    out += "\nSpending by category:";
    let mut shown = Vec::new();
    for (name, minor) in categories {
        let before_minor = last.get(&name).copied().unwrap_or(0);
        let name = name.unwrap_or_else(|| "Without a category".into());
        out += &format!("\n- {name}: {}", amount(minor));
        if has_previous {
            out += &format!(", month before {}", amount(before_minor));
        }
        shown.push(json!({ "name": name, "amount": to_major(minor, dec), "previous": to_major(before_minor, dec) }));
    }
    if !budgets.is_empty() {
        out += &format!("\nBudgets in {month}:");
        let mut over = Vec::new();
        for b in &budgets {
            let left = b.limit - b.spent;
            let rest = match left < 0 {
                true => format!("{} over", amount(-left)),
                false => format!("{} left", amount(left)),
            };
            out += &format!(
                "\n- {}: spent {} of {}, {rest}",
                b.category,
                amount(b.spent),
                amount(b.limit)
            );
            if left < 0 {
                over.push(b.category.as_str());
            }
        }
        out += &match over.is_empty() {
            true => format!("\nNo budget was exceeded in {month}."),
            false => format!("\nOver budget in {month}: {}.", over.join(", ")),
        };
    }
    if !transfers.is_empty() {
        out += &format!(
            "\nMoved between own accounts, not spending: {}.",
            transfers.join(", ")
        );
    }
    let data = json!({
        "month": month, "currency": currency, "income": now["income"], "spent": now["spent"], "net": now["net"],
        "previous": has_previous.then(|| json!({ "month": before, "income": previous["income"],
            "spent": previous["spent"], "net": previous["net"] })),
        "categories": shown, "quality": now["quality"],
    });
    card(
        turn,
        BlockKind::MonthSummary,
        format!("Month {month}"),
        data,
    );
    Ok(format!("{}\n{}", outside(out), doubts(&now["quality"])))
}

/// A day, or the first or last day of a month.
fn day(given: &str, months: &[String], end: bool) -> Result<String, ToolError> {
    if let Some((from, to)) = said::span(given, &today()) {
        return Ok(if end { to } else { from });
    }
    if let Ok(day) = valid_date(given) {
        return Ok(day);
    }
    let (from, to) = month_days(&month_of(given, months)?).map_err(error)?;
    Ok(if end { to } else { from })
}

pub(crate) fn account_named(env: &Env, name: &str) -> Result<(i64, String), ToolError> {
    let all = env.read(|c, ws| Ok(load_accounts(c, ws)?))?;
    let wanted = name.trim().to_lowercase();
    match all.iter().find(|a| a.name.to_lowercase() == wanted) {
        Some(a) => Ok((a.id, a.currency.clone())),
        None => {
            let names: Vec<&str> = all.iter().map(|a| a.name.as_str()).collect();
            Err(error(format!(
                "There is no account \"{name}\". Accounts: {}.",
                names.join(", ")
            )))
        }
    }
}

/// The category as it is spelled.
pub(crate) fn category_named(env: &Env, name: &str) -> Result<String, ToolError> {
    let all = env.read(|c, ws| Ok(load_categories(c, ws)?))?;
    match find_category(&all, name) {
        Some(id) => Ok(all
            .into_iter()
            .find(|c| c.id == id)
            .map(|c| c.name)
            .unwrap_or_default()),
        None => {
            let names: Vec<&str> = all.iter().map(|c| c.name.as_str()).collect();
            Err(error(format!(
                "There is no category \"{name}\". Categories: {}.",
                names.join(", ")
            )))
        }
    }
}

/// The last search of each answer, for "Show these 12 payments". Answers run beside each other.
static SEARCHED: Mutex<Vec<(String, i64, Value)>> = Mutex::new(Vec::new());
/// So many are kept: far more than run at once. The oldest goes.
const SEARCHES_KEPT: usize = 64;

pub(crate) fn find_transactions(env: &Env, turn: &Turn, args: FindTransactions) -> ToolResult {
    let months = months(env)?;
    let mut filter = serde_json::Map::new();
    let mut put = |key: &str, value: Value| filter.insert(key.into(), value);
    let read_day = |key: &str, given: Option<&String>, end: bool| {
        let given = given.or(args.month.as_ref());
        let read = given.map(|d| {
            day(d, &months, end).map_err(|_| {
                error(format!(
                    "`{key}` takes a day such as 2026-10-31 or a month."
                ))
            })
        });
        read.transpose()
    };
    let from = read_day("from", args.from.as_ref(), false)?;
    let to = read_day("to", args.to.as_ref(), true)?;
    // The pages can filter by one month, a text, a category and an account.
    let mut page = serde_json::Map::new();
    let mut fits_page = true;
    match (&from, &to) {
        (None, None) => {}
        (Some(a), Some(b)) if month_days(&a[..7]).is_ok_and(|d| d.0 == *a && d.1 == *b) => {
            page.insert("month".into(), json!(a[..7]));
        }
        _ => fits_page = false,
    }
    if let Some(from) = from {
        put("from", json!(from));
    }
    if let Some(to) = to {
        put("to", json!(to));
    }
    if let Some(text) = &args.text {
        put("text", json!(text));
        page.insert("text".into(), json!(text));
    }
    if let Some(category) = &args.category {
        if category.eq_ignore_ascii_case("none") {
            put("categories", json!([null]));
            fits_page = false;
        } else {
            let name = category_named(env, category)?;
            put("categories", json!([name]));
            page.insert("category".into(), json!(name));
        }
    }
    if let Some(account) = &args.account {
        put("accountIds", json!([account_named(env, account)?.0]));
        page.insert("account".into(), json!(account));
    }
    if let Some(kind) = args.kind {
        let kind = match kind {
            Kind::Out => "out",
            Kind::In => "in",
            Kind::Transfer => "transfer",
        };
        put("kind", json!(kind));
        fits_page = false;
    }
    for (key, value) in [("min", &args.min), ("max", &args.max)] {
        // Models fill in a minimum of 0 or less when they mean none.
        let empty = |v: &&serde_json::Number| key == "min" && v.as_f64().is_some_and(|v| v <= 0.0);
        if let Some(value) = value.as_ref().filter(|v| !empty(v)) {
            put(key, json!(value.as_f64().map(f64::abs)));
            fits_page = false;
        }
    }
    let largest = args.sort == Some(Sort::Largest);
    let spending_only = largest && args.kind.is_none();
    if spending_only {
        put("counts", json!("spending"));
        fits_page = false;
    }
    let filter = Value::Object(filter);
    let offset = i64::from(args.offset.unwrap_or(0));
    let order = match args.sort {
        Some(Sort::Largest) => "amount DESC, date DESC, id DESC",
        Some(Sort::Oldest) => "date, id",
        _ => "date DESC, id DESC",
    };
    let (total, sums, rows) = env.read(|c, ws| {
        let found = Found::new(c, ws, &filter_arg(&json!({ "filter": filter }))?)?;
        let all = transactions(c, ws, &json!({ "filter": filter, "offset": 0, "limit": 0 }))?;
        let ids: Vec<i64> = match largest {
            true => largest_of_each(c, ws, &found, order, offset)?,
            false => found.read(
                c,
                "id",
                &format!("ORDER BY {order} LIMIT 20 OFFSET {offset}"),
                |r| r.get(0),
            )?,
        };
        let mut rows = Found::by_ids(ws, &ids).to_json(c, 0, -1)?;
        rows.sort_by_key(|r| ids.iter().position(|id| r["id"] == json!(id)));
        Ok((
            all["total"].as_i64().unwrap_or(0),
            all["sums"].clone(),
            rows,
        ))
    })?;
    let note = match spending_only {
        true => " Sorted by size: income and own transfers are left out.",
        false => "",
    };
    if total == 0 {
        let mut out = format!("No payments found.{note} {}", data_from(&months));
        out += &without_filters(env, &filter)?;
        if let Some(hint) = category_hint(env, &filter)? {
            out = format!(
                "No payment text matches \"{}\". {hint} {}",
                args.text.as_deref().unwrap_or(""),
                data_from(&months)
            );
        }
        return Ok(out);
    }
    let asked = match (filter["from"].as_str(), filter["to"].as_str()) {
        (None, None) => data_from(&months),
        (from, to) => format!(
            "Period: {} to {}.",
            from.unwrap_or("the start"),
            to.unwrap_or("today")
        ),
    };
    let mut out = format!("{} found. {asked}{note}", payments_word(total));
    if sums.as_array().is_some_and(|s| s.len() > 1) {
        if largest {
            out += " Several currencies: the largest of each currency is listed, the main \
                    currency first. Amounts of different currencies aren't compared.";
        }
        if !filter["min"].is_null() || !filter["max"].is_null() {
            out += " Several currencies: `min` and `max` were compared with each payment's \
                    amount in its own currency.";
        }
    }
    for s in sums.as_array().into_iter().flatten() {
        let cur = s["currency"].as_str().unwrap_or("");
        // Each transfer has two sides.
        out += &match args.kind {
            Some(Kind::Transfer) => {
                format!(
                    "\nTotal moved between own accounts: {}.",
                    money(&s["out"], cur)
                )
            }
            _ => format!(
                "\nTotal of all {total} found: {} out, {} in.",
                money(&s["out"], cur),
                money(&s["in"], cur)
            ),
        };
    }
    out += &env.read(|c, ws| {
        let found = Found::new(c, ws, &filter_arg(&json!({ "filter": filter }))?)?;
        let accounts = load_accounts(c, ws)?;
        let account = |id: &Option<String>| {
            let found = accounts.iter().find(|a| Some(a.id.to_string()) == *id);
            found.map_or_else(String::new, |a| cut(&a.name))
        };
        let categories = totals(c, &found, "category", |name| {
            name.clone().unwrap_or_else(|| "no category".into())
        })?;
        let by_account = totals(c, &found, "CAST(account_id AS TEXT)", account)?;
        Ok(format!(
            "\nBy category: {categories}.\nBy account: {by_account}."
        ))
    })?;
    if let Some(hint) = category_hint(env, &filter)? {
        out += &format!("\nOnly names and notes were searched. {hint}");
    }
    out += &format!("\nShown: {} from number {}.", rows.len(), offset + 1);
    let mut seen = HashSet::new();
    let mut equal = false;
    for r in &rows {
        let text = |key: &str| cut(r[key].as_str().unwrap_or(""));
        let sign = if r["direction"] == "out" { "-" } else { "+" };
        let amount = money(&r["amount"], &text("currency"));
        equal |= !seen.insert(format!("{} {sign}{amount}", text("name")));
        out += &format!(
            "\nid {} | {} | {} | {sign}{amount} | {} | {}",
            r["id"],
            text("date"),
            text("name"),
            r["category"].as_str().unwrap_or("no category"),
            text("account"),
        );
    }
    if equal {
        out += "\nSome payments are equal: either one may be taken.";
    }
    let quality = env.read(|c, ws| Ok(quality(c, ws, None)?))?;
    let data =
        json!({ "filter": filter, "rows": rows, "total": total, "sums": sums, "quality": quality });
    card(turn, BlockKind::Transactions, payments_word(total), data);
    if let (true, Ok(mut searched)) = (fits_page, SEARCHED.lock()) {
        let link = json!({ "page": "transactions", "filter": Value::Object(page) });
        searched.retain(|s| s.0 != turn.turn_id);
        searched.push((turn.turn_id.clone(), total, link));
        if searched.len() > SEARCHES_KEPT {
            searched.remove(0);
        }
    }
    Ok(format!("{}\n{}", outside(out), doubts(&quality)))
}

/// The ids of a list of the largest payments. An amount is only compared with others of its
/// currency: the 20 are shared between the currencies, what one of them doesn't need goes to
/// the others, and they are listed by currency, the main one first. `offset` goes on in the
/// same order.
fn largest_of_each(
    c: &Connection,
    ws: &str,
    found: &Found,
    order: &str,
    offset: i64,
) -> Res<Vec<i64>> {
    let all: Vec<(i64, String)> =
        found.read(c, "id, currency", &format!("ORDER BY {order}"), |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let mut by_currency = Vec::new();
    for currency in currencies(c, ws)? {
        let of_it = all.iter().filter(|p| p.1 == currency).map(|p| p.0);
        let of_it: Vec<i64> = of_it.collect();
        if !of_it.is_empty() {
            by_currency.push(of_it);
        }
    }
    let share = (20 / by_currency.len().max(1)).max(1);
    // Turn by turn, a share of each currency.
    let mut turns: Vec<(usize, usize, usize, i64)> = Vec::new();
    for (at, ids) in by_currency.iter().enumerate() {
        let ranked = ids.iter().enumerate();
        turns.extend(ranked.map(|(rank, id)| (rank / share, at, rank, *id)));
    }
    turns.sort_unstable();
    let offset = usize::try_from(offset).unwrap_or(0);
    let mut shown: Vec<_> = turns.into_iter().skip(offset).take(20).collect();
    shown.sort_unstable_by_key(|t| (t.1, t.2));
    Ok(shown.into_iter().map(|t| t.3).collect())
}

fn payments_word(n: i64) -> String {
    format!("{n} {}", if n == 1 { "payment" } else { "payments" })
}

/// "Eating out (20) 25.00 USD out; ..." over everything that was found, not only the rows shown.
fn totals(
    c: &Connection,
    found: &Found,
    by: &str,
    name: impl Fn(&Option<String>) -> String,
) -> Res<String> {
    let mut rows: Vec<(Option<String>, String, i64, i64, i64)> = found.read(
        c,
        &format!(
            "{by}, currency, COUNT(*), SUM(CASE direction WHEN 'out' THEN amount ELSE 0 END),
             SUM(CASE direction WHEN 'out' THEN 0 ELSE amount END)"
        ),
        "GROUP BY 1, 2",
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )?;
    // By name, what has none last.
    rows.sort_by_cached_key(|r| (r.0.is_none(), name(&r.0), r.1.clone()));
    let parts: Vec<String> = rows
        .iter()
        .map(|(key, currency, count, out, back)| {
            let dec = decimals(currency);
            let sums: Vec<String> = [(*out, "out"), (*back, "in")]
                .iter()
                .filter(|(minor, _)| *minor != 0)
                .map(|(minor, way)| format!("{} {currency} {way}", signed(*minor, dec)))
                .collect();
            format!("{} ({count}) {}", name(key), sums.join(", "))
        })
        .collect();
    Ok(parts.join("; "))
}

/// The words people use for a category, beside its name.
const ALSO_CALLED: [(&str, &[&str]); 2] = [
    ("eating out", &["restaurant", "cafe", "café", "dining"]),
    ("salary", &["employer", "paycheck", "wages"]),
];

/// Singular: "utility" means Utilities.
fn one(word: &str) -> String {
    match word.strip_suffix("ies") {
        Some(stem) => format!("{stem}y"),
        None => word.trim_end_matches('s').to_string(),
    }
}

/// The category that these words mean: its name, also in the singular or plural, or a word
/// that people use for it. `text` in lower case.
pub(super) fn category_meant<'a>(all: &'a [Category], text: &str) -> Option<&'a Category> {
    let wanted = one(text);
    all.iter().find(|category| {
        let name = category.name.to_lowercase();
        one(&name) == wanted
            || ALSO_CALLED
                .iter()
                .any(|(of, words)| *of == name && words.iter().any(|w| one(w) == wanted))
    })
}

/// The words that mean this category, to know whether the user said one of them.
pub(super) fn words_for(category: &str) -> Vec<String> {
    let name = category.to_lowercase();
    let also = ALSO_CALLED.iter().filter(|(of, _)| *of == name);
    let also = also.flat_map(|(_, words)| words.iter().map(|w| w.to_string()));
    std::iter::once(name.clone()).chain(also).collect()
}

/// Models search the names for a category. Says what that category holds in the same period.
fn category_hint(env: &Env, filter: &Value) -> Result<Option<String>, ToolError> {
    let text = filter["text"].as_str().unwrap_or("").trim().to_lowercase();
    if text.is_empty() || filter.get("categories").is_some() {
        return Ok(None);
    }
    let all = env.read(|c, ws| Ok(load_categories(c, ws)?))?;
    let Some(category) = category_meant(&all, &text) else {
        return Ok(None);
    };
    let mut wider = filter.clone();
    if let Some(map) = wider.as_object_mut() {
        map.remove("text");
        map.insert("categories".into(), json!([category.name]));
    }
    let found = env.read(|c, ws| {
        let found = Found::new(c, ws, &filter_arg(&json!({ "filter": wider }))?)?;
        let count: Vec<i64> = found.read(c, "COUNT(*)", "", |r| r.get(0))?;
        let sums = totals(c, &found, "NULL", |_| String::new())?;
        Ok((count[0], sums))
    })?;
    Ok((found.0 > 0).then(|| {
        // The sums without the count that `totals` puts before them.
        let sums: Vec<&str> = found
            .1
            .split("; ")
            .filter_map(|part| part.split_once(") ").map(|p| p.1))
            .collect();
        format!(
            "The category {} has {} payments: {}. Search with category, not text, to list them.",
            category.name,
            found.0,
            sums.join("; ")
        )
    }))
}

/// A search often finds nothing only because of a filter that the model filled in.
fn without_filters(env: &Env, filter: &Value) -> Result<String, ToolError> {
    let mut wider = filter.as_object().cloned().unwrap_or_default();
    let mut dropped = Vec::new();
    for (key, name) in [
        ("categories", "category"),
        ("accountIds", "account"),
        ("kind", "kind"),
        ("min", "min"),
        ("max", "max"),
    ] {
        if wider.remove(key).is_some() {
            dropped.push(name);
        }
    }
    if dropped.is_empty() || !wider.contains_key("text") {
        return Ok(String::new());
    }
    let found = env.read(|c, ws| {
        let args = json!({ "filter": wider, "offset": 0, "limit": 0 });
        transactions(c, ws, &args)
    })?;
    Ok(match found["total"].as_i64().unwrap_or(0) {
        0 => String::new(),
        n => format!(
            " Without {}, {n} {} found: search again without it.",
            dropped.join(" and "),
            if n == 1 { "is" } else { "are" }
        ),
    })
}

pub(crate) fn list_reviews(env: &Env) -> ToolResult {
    let all = env.query("reviews", json!({}))?;
    let pairs = all["matches"].as_array().cloned().unwrap_or_default();
    if pairs.is_empty() {
        return Ok("No questions wait for an answer.".into());
    }
    let lines: Vec<String> = pairs.iter().map(pair).collect();
    Ok(outside(lines.join("\n")))
}

pub(crate) fn pair(m: &Value) -> String {
    let one = |p: &Value| {
        let text = |key: &str| cut(p[key].as_str().unwrap_or(""));
        let amount = money(&p["amount"], &text("currency"));
        format!(
            "{} {} {} {amount} ({})",
            text("date"),
            text("name"),
            text("direction"),
            text("account")
        )
    };
    if m["reason"] == json!("missing") {
        return format!(
            "id {}: typed, not in the statement: {}",
            m["id"],
            one(&m["first"])
        );
    }
    let what = match m["kind"].as_str() {
        Some("same") => "the same payment?",
        _ => "a transfer between own accounts?",
    };
    format!(
        "id {}: {what} {} AND {}",
        m["id"],
        one(&m["first"]),
        one(&m["second"])
    )
}

pub(crate) fn open_page(env: &Env, args: OpenPage) -> ToolResult {
    if let Some(filter) = &args.filter {
        if let Some(name) = &filter.category {
            category_named(env, name)?;
        }
        if let Some(name) = &filter.account {
            account_named(env, name)?;
        }
    }
    let page = format!("{:?}", args.page);
    Ok(format!(
        "zanto shows the page {page} beside the chat. Nothing was changed."
    ))
}

/// zanto's own buttons under an answer (04 section 5). Each sends exactly its text, or opens
/// its page.
pub(crate) fn next_steps(env: &Env, turn: &Turn, used: &[(String, bool)]) -> Vec<NextStep> {
    let used_finance = used.iter().any(|(name, ok)| {
        *ok && !matches!(name.as_str(), "ask" | "suggest_next")
            && crate::assistant::is_app_tool(name)
    });
    if !used_finance {
        return Vec::new();
    }
    let step = |text: String, page: Option<Value>| NextStep {
        text,
        from: BlockOrigin::App,
        page,
    };
    let mut out = Vec::new();
    if let Ok(searched) = SEARCHED.lock() {
        if let Some((_, total, page)) = searched.iter().find(|s| s.0 == turn.turn_id) {
            let payments = if *total == 1 { "payment" } else { "payments" };
            out.push(step(
                format!("Show these {total} {payments}"),
                Some(page.clone()),
            ));
        }
    }
    let Ok(overview) = env.query("overview", json!({})) else {
        return out;
    };
    match overview["uncategorized"].as_i64().unwrap_or(0) {
        0 => {}
        1 => out.push(step("Sort my 1 uncategorized payment".into(), None)),
        n => out.push(step(format!("Sort my {n} uncategorized payments"), None)),
    }
    let summed = used
        .iter()
        .any(|(name, ok)| *ok && matches!(name.as_str(), "month_summary" | "report"));
    if summed {
        let month = overview["latestMonth"].as_str().unwrap_or("");
        let currency = overview["currency"].as_str().unwrap_or("");
        let without = env.read(|c, ws| {
            let budgets = load_budgets(c, ws, month)?;
            let mut spent: Vec<_> = spent_by_category(c, ws, month)?.into_iter().collect();
            spent.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            Ok(spent.into_iter().find_map(|((of, category), minor)| {
                category.filter(|name| {
                    of == currency
                        && minor > 0
                        && !budgets
                            .iter()
                            .any(|b| b.category == *name && b.currency == of)
                })
            }))
        });
        if let Ok(Some(name)) = without {
            out.push(step(format!("Set a budget for {name}"), None));
        }
    }
    out.truncate(3);
    out
}

/// Whether the answer says that something was changed. A short list of words per language;
/// the change card stays the proof.
fn claims_change(answer: &str) -> bool {
    let answer = answer.to_lowercase().replace('’', "'");
    const DONE: [&str; 11] = [
        "added",
        "changed",
        "deleted",
        "removed",
        "updated",
        "set",
        "created",
        "imported",
        "categorized",
        "saved",
        "recorded",
    ];
    const BEFORE: [&str; 7] = [
        "i ",
        "i've ",
        "i have ",
        "has been ",
        "have been ",
        "successfully ",
        "was successfully ",
    ];
    const OTHER: [&str; 9] = [
        "ich habe",
        "wurde hinzugefügt",
        "wurde gelöscht",
        "wurde geändert",
        "j'ai ajouté",
        "j'ai supprimé",
        "he añadido",
        "he eliminado",
        "he cambiado",
    ];
    let english = BEFORE
        .iter()
        .any(|b| DONE.iter().any(|d| answer.contains(&format!("{b}{d}"))));
    english || OTHER.iter().any(|w| answer.contains(w))
}

fn names_an_amount(answer: &str) -> bool {
    let words: Vec<&str> = answer.split_whitespace().collect();
    let currency = |w: &str| {
        let w = w.trim_matches(|c: char| !c.is_alphanumeric() && !"$€£₹¥".contains(c));
        ["USD", "EUR", "GBP", "INR", "CHF", "AED", "JPY"].contains(&w)
            || matches!(w, "$" | "€" | "£" | "₹" | "¥")
    };
    words.iter().enumerate().any(|(i, w)| {
        let digit = w.contains(|c: char| c.is_ascii_digit());
        let symbol = w.contains(['$', '€', '£', '₹', '¥']);
        let beside =
            (i > 0 && currency(words[i - 1])) || words.get(i + 1).is_some_and(|w| currency(w));
        digit && (symbol || beside)
    })
}

/// What zanto adds below an answer (06 section 7.2).
pub(crate) fn remark(turn: &Turn, answer: &str, used: &[(String, bool)]) -> Option<String> {
    let changed = used
        .iter()
        .any(|(name, ok)| *ok && crate::assistant::changes(name));
    let mut out = Vec::new();
    if !changed && claims_change(answer) {
        out.push("Nothing was changed.");
    }
    if !turn.flags.finance() && names_an_amount(answer) {
        out.push("zanto didn't look this up.");
    }
    (!out.is_empty()).then(|| out.join(" "))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_month_without_a_year_is_never_in_the_future() {
        assert_eq!(super::latest("-09", "2027-02-01"), "2026-09");
        assert_eq!(super::latest("-02", "2027-02-01"), "2027-02");
    }
}
