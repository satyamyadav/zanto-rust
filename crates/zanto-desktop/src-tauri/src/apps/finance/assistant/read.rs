//! The tools that only look, the next steps and the line below an answer.

use super::*;

/// The newest month with payments that has this number, or this very month.
fn month_of(given: &str, months: &[String]) -> Result<String, ToolError> {
    let given = given.trim().to_lowercase();
    if month_days(&given).is_ok() {
        return Ok(given);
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
        .unwrap_or_else(|| format!("{}{tail}", &today()[..4])))
}

/// The months with payments, the newest first.
fn months(env: &Env) -> Result<Vec<String>, ToolError> {
    env.read(|c, ws| {
        Ok(Found::new(c, ws, &Filter::default())?.read(
            c,
            "DISTINCT substr(date, 1, 7)",
            "ORDER BY 1 DESC",
            |r| r.get(0),
        )?)
    })
}

fn period(months: &[String]) -> String {
    match (months.last(), months.first()) {
        (Some(from), Some(to)) => format!("Data from {from} to {to}."),
        _ => "There are no payments yet.".into(),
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
        let cur = text(&a["currency"]);
        out += &format!(
            "\n- {} (id {}, {}{}): balance {}, data until {}",
            text(&a["name"]),
            a["id"],
            text(&a["type"]),
            if a["closed"] == json!(true) {
                ", closed"
            } else {
                ""
            },
            money(&a["balance"], &cur),
            a["asOf"].as_str().unwrap_or("nothing"),
        );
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
        out += &format!(
            "\n- {}: reached {} of {}",
            text(&g["name"]),
            money(&g["reached"], &cur),
            money(&g["target"], &cur)
        );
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
    out += &format!("\n{}", period(&months(env)?));
    let quality = doubts(&overview["quality"]);
    Ok(format!("{}\n{quality}", outside(out)))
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
            period(&months)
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
        let mut filter = Filter {
            currency: Some(currency.clone()),
            from: Some(from),
            to: Some(to),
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
        let transfers: Vec<String> = transfers
            .iter()
            .filter_map(|(id, minor)| {
                let account = accounts.iter().find(|a| a.id == *id)?;
                Some(format!("{} into {}", amount(*minor), cut(&account.name)))
            })
            .collect();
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

/// The last search of the running answer, for "Show these 12 payments".
static SEARCHED: Mutex<Option<(String, i64, Value)>> = Mutex::new(None);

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
        let ids: Vec<i64> = found.read(
            c,
            "id",
            &format!("ORDER BY {order} LIMIT 20 OFFSET {offset}"),
            |r| r.get(0),
        )?;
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
        let mut out = format!("No payments found.{note} {}", period(&months));
        out += &without_filters(env, &filter)?;
        return Ok(out);
    }
    let asked = match (filter["from"].as_str(), filter["to"].as_str()) {
        (None, None) => period(&months),
        (from, to) => format!(
            "Period: {} to {}.",
            from.unwrap_or("the start"),
            to.unwrap_or("today")
        ),
    };
    let mut out = format!("{total} payments found. {asked}{note}");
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
    card(
        turn,
        BlockKind::Transactions,
        format!("{total} payments"),
        data,
    );
    if let (true, Ok(mut searched)) = (fits_page, SEARCHED.lock()) {
        let link = json!({ "page": "transactions", "filter": Value::Object(page) });
        *searched = Some((turn.turn_id.clone(), total, link));
    }
    Ok(format!("{}\n{}", outside(out), doubts(&quality)))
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
        return Ok("No pairs wait for an answer.".into());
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
        if let Some((_, total, page)) = searched.as_ref().filter(|s| s.0 == turn.turn_id) {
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
    let summed = used.iter().any(|(name, ok)| *ok && name == "month_summary");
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
