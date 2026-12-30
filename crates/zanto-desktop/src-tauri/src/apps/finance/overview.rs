//! The Overview: one month in one currency.

use super::*;

pub(super) fn overview(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let now = today();
    let this_month = &now[..7];
    let month = text(args, "month").unwrap_or(this_month);
    let main = main_currency(c, ws)?;
    let currency = text(args, "currency").map_or_else(|| Ok(main.clone()), currency_code)?;
    let dec = decimals(&currency);
    let major = |minor: i64| to_major(minor, dec);
    let (_, to) = month_days(month)?;

    let six = last_n_months(month, 6);
    let by_month = income_and_spending(c, ws, &currency, &format!("{}-01", six[0]), &to)?;
    let of = |month: &str| by_month.get(month).copied().unwrap_or_default();
    let (income, spent) = of(month);
    let all = Filter {
        currency: Some(currency.clone()),
        ..Default::default()
    };
    let with_data: Vec<(String, i64)> = Found::new(c, ws, &all)?.read(
        c,
        "substr(date, 1, 7), COUNT(*)",
        &format!("{NOT_ON_DEPOSIT} GROUP BY 1 ORDER BY 1 DESC"),
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let mut months: Vec<&str> = with_data.iter().map(|m| m.0.as_str()).collect();
    if !months.contains(&this_month) {
        months.push(this_month);
        months.sort_unstable_by(|a, b| b.cmp(a));
    }

    let mut categories: Vec<(Option<String>, i64)> = spent_by_category(c, ws, month)?
        .into_iter()
        .filter(|((of, _), _)| *of == currency)
        .map(|((_, category), minor)| (category, minor))
        .collect();
    categories.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let others = categories.split_off(categories.len().min(5));

    let mut budgets = load_budgets(c, ws, month)?;
    budgets.retain(|b| b.currency == currency);
    let mut subscriptions = find_subscriptions(c, ws)?;
    subscriptions.retain(|s| s.currency == currency);
    let left = if month == this_month && currency == main {
        left_to_spend(c, ws, spent, &budgets, &subscriptions, this_month)?
    } else {
        Value::Null
    };
    let full = |b: &Budget, other: &Budget| b.spent as i128 * other.limit as i128;
    budgets.sort_by(|a, b| full(b, a).cmp(&full(a, b)));
    let uncategorized = Filter {
        categories: Some(vec![None]),
        counts: Some("both".into()),
        ..Default::default()
    };
    let uncategorized = Found::new(c, ws, &uncategorized)?.read(c, "COUNT(*)", "", |r| r.get(0))?;
    let uncategorized: i64 = uncategorized[0];

    let mut out = account_totals(c, ws, &now)?;
    out["month"] = json!(month);
    out["thisMonth"] = json!(this_month);
    out["months"] = json!(months);
    out["latestMonth"] = json!(with_data.first().map(|m| &m.0));
    out["currency"] = json!(currency);
    // A currency that only balances are typed in has no month to show. The main one stays.
    let accounts = load_accounts(c, ws)?;
    let mut shown = currencies(c, ws)?;
    shown.retain(|of| {
        let pays = |a: &Account| a.currency == *of && a.kind != BALANCE_ONLY;
        *of == main || accounts.iter().any(pays)
    });
    out["currencies"] = json!(shown);
    out["count"] = json!(with_data.iter().find(|m| m.0 == month).map_or(0, |m| m.1));
    out["spent"] = json!(major(spent));
    out["income"] = json!(major(income));
    out["net"] = json!(major(income - spent));
    out["leftToSpend"] = left;
    out["byMonth"] = six
        .iter()
        .map(|m| json!({ "month": m, "income": major(of(m).0), "spent": major(of(m).1) }))
        .collect();
    out["categories"] = categories
        .iter()
        .map(|(category, minor)| json!({ "category": category, "amount": major(*minor) }))
        .collect();
    out["others"] = match others.is_empty() {
        true => Value::Null,
        false => json!({
            "categories": others.iter().map(|o| &o.0).collect::<Vec<_>>(),
            "amount": major(others.iter().map(|o| o.1).sum()),
        }),
    };
    out["budgets"] = budgets.iter().take(4).map(Budget::to_json).collect();
    out["subscriptions"] = subscriptions.iter().map(Subscription::to_json).collect();
    out["subscriptionsTotal"] = json!(major(subscriptions.iter().map(|s| s.amount).sum()));
    out["uncategorized"] = json!(uncategorized);
    out["quality"] = quality(c, ws, Some(&currency))?;
    Ok(out)
}

/// By month `YYYY-MM`. The same rows as the filters `counts: income` and `counts: spending`.
fn income_and_spending(
    c: &Connection,
    ws: &str,
    currency: &str,
    from: &str,
    to: &str,
) -> Res<HashMap<String, (i64, i64)>> {
    let mut out: HashMap<String, (i64, i64)> = HashMap::new();
    for counts in ["income", "spending"] {
        let filter = Filter {
            currency: Some(currency.to_string()),
            from: Some(from.to_string()),
            to: Some(to.to_string()),
            counts: Some(counts.to_string()),
            ..Default::default()
        };
        let rows: Vec<(String, i64)> = Found::new(c, ws, &filter)?.read(
            c,
            &format!("substr(date, 1, 7), {SPENT}"),
            "GROUP BY 1",
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        for (month, spent) in rows {
            let entry = out.entry(month).or_default();
            match counts {
                "income" => entry.0 = -spent,
                _ => entry.1 = spent,
            }
        }
    }
    Ok(out)
}

/// What the monthly income leaves after spending, budgets and subscriptions still due.
pub(super) fn left_to_spend(
    c: &Connection,
    ws: &str,
    spent: i64,
    budgets: &[Budget],
    subscriptions: &[Subscription],
    this_month: &str,
) -> Res<Value> {
    let Some((currency, Some(income))) = stored_settings(c, ws)? else {
        return Ok(json!({ "state": "no_income" }));
    };
    if has_old_data(c, ws)? {
        return Ok(json!({ "state": "old_data" }));
    }
    let in_budgets: i64 = budgets.iter().map(|b| (b.limit - b.spent).max(0)).sum();
    // One in a category with a budget is in that budget already.
    let has_budget = |s: &Subscription| {
        budgets
            .iter()
            .any(|b| Some(&b.category) == s.category.as_ref())
    };
    let due: i64 = subscriptions
        .iter()
        .filter(|s| s.next_date.starts_with(this_month) && !s.last_date.starts_with(this_month))
        .filter(|s| !has_budget(s))
        .map(|s| s.amount)
        .sum();
    let major = |minor| to_major(minor, decimals(&currency));
    Ok(json!({
        "state": "ok", "amount": major(income - spent - in_budgets - due), "income": major(income),
        "spent": major(spent), "budgets": major(in_budgets), "subscriptions": major(due),
    }))
}
