//! Budgets and goals.

use super::*;

/// The first and last day of a month `YYYY-MM`.
pub(super) fn month_days(month: &str) -> Result<(String, String), String> {
    let first = valid_date(&format!("{month}-01"))?;
    // Checked just now.
    let (year, number) = (first[..4].parse(), first[5..7].parse());
    let last = days_in_month(year.unwrap_or(0), number.unwrap_or(0));
    Ok((first.clone(), format!("{}-{last}", &first[..7])))
}

/// What was spent in a month, by currency and category.
pub(super) fn spent_by_category(
    c: &Connection,
    ws: &str,
    month: &str,
) -> Res<HashMap<(String, Option<String>), i64>> {
    let (from, to) = month_days(month)?;
    let filter = Filter {
        from: Some(from),
        to: Some(to),
        counts: Some("spending".into()),
        ..Default::default()
    };
    let rows = Found::new(c, ws, &filter)?.read(
        c,
        &format!("currency, category, {SPENT}"),
        "GROUP BY currency, category",
        |r| Ok(((r.get(0)?, r.get(1)?), r.get(2)?)),
    )?;
    Ok(rows.into_iter().collect())
}

pub(super) struct Budget {
    pub(super) id: i64,
    pub(super) category: String,
    pub(super) currency: String,
    pub(super) limit: i64,
    pub(super) spent: i64,
}

impl Budget {
    pub(super) fn to_json(&self) -> Value {
        let dec = decimals(&self.currency);
        json!({
            "id": self.id, "category": self.category, "currency": self.currency, "limit": to_major(self.limit, dec),
            "spent": to_major(self.spent, dec), "left": to_major(self.limit - self.spent, dec),
        })
    }
}

pub(super) fn load_budgets(c: &Connection, ws: &str, month: &str) -> Res<Vec<Budget>> {
    let spent = spent_by_category(c, ws, month)?;
    let list = c
        .prepare_cached(
            "SELECT b.id, cat.name, b.currency, b.amount_minor FROM fin_budgets b
             JOIN fin_categories cat ON cat.id = b.category_id WHERE b.workspace = ?1 ORDER BY b.id",
        )?
        .query_map([ws], |r| {
            let (category, currency): (String, String) = (r.get(1)?, r.get(2)?);
            let of = (currency.clone(), Some(category.clone()));
            Ok(Budget {
                id: r.get(0)?,
                limit: r.get(3)?,
                spent: spent.get(&of).copied().unwrap_or(0),
                category,
                currency,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(list)
}

pub(super) fn budgets(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let budgets = load_budgets(c, ws, text(args, "month").unwrap_or(""))?;
    let main = main_currency(c, ws)?;
    Ok(json!({
        "budgets": budgets.iter().map(Budget::to_json).collect::<Vec<_>>(),
        "suggestions": suggestions(c, ws, &budgets, &main)?, "quality": quality(c, ws, None)?,
    }))
}

/// The average of the last 3 full months, for categories without a budget. Only if there are 3.
fn suggestions(c: &Connection, ws: &str, budgets: &[Budget], currency: &str) -> Res<Vec<Value>> {
    let mut sums: HashMap<String, i64> = HashMap::new();
    for month in &last_n_months(&today()[..7], 4)[..3] {
        let (from, to) = month_days(month)?;
        let month_filter = Filter {
            from: Some(from),
            to: Some(to),
            currency: Some(currency.to_string()),
            ..Default::default()
        };
        if Found::new(c, ws, &month_filter)?
            .read(c, "id", &format!("{NOT_ON_DEPOSIT} LIMIT 1"), |_| Ok(()))?
            .is_empty()
        {
            return Ok(Vec::new());
        }
        for ((of, category), spent) in spent_by_category(c, ws, month)? {
            if let Some(category) = category.filter(|_| of == currency) {
                *sums.entry(category).or_default() += spent;
            }
        }
    }
    let has_budget = |name: &str| {
        let mut all = budgets.iter();
        all.any(|b| b.category == name && b.currency == currency)
    };
    let mut out = Vec::new();
    for category in load_categories(c, ws)? {
        let average = (sums.get(&category.name).copied().unwrap_or(0) + 1) / 3;
        if category.kind == "expense" && average > 0 && !has_budget(&category.name) {
            let amount = to_major(average, decimals(currency));
            out.push(json!({ "category": category.name, "currency": currency, "amount": amount }));
        }
    }
    Ok(out)
}

/// One budget per category and currency: a second one replaces the limit.
pub(super) fn save_budget(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let category = category_id(c, ws, text(args, "category").unwrap_or(""))?;
    let currency = currency_code(text(args, "currency").unwrap_or(""))?;
    let limit = positive_amount(args, "limit", &currency)?;
    c.execute(
        "INSERT INTO fin_budgets (workspace, category_id, currency, amount_minor) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(workspace, category_id, currency) DO UPDATE SET amount_minor = excluded.amount_minor",
        params![ws, category, currency, limit],
    )?;
    Ok(json!({}))
}

// ---- goals ----

pub(super) fn goals(c: &Connection, ws: &str) -> Res<Value> {
    let now = today();
    let balances = balances(c, ws, &now)?;
    let known = known_balances(c, ws, &now)?;
    let list: Vec<Value> = c
        .prepare_cached(
            "SELECT g.id, g.name, g.kind, g.account_id, a.name, COALESCE(a.currency, g.currency), g.target_minor, g.target_date,
                    EXISTS(SELECT 1 FROM fin_goals WHERE account_id = g.account_id AND id < g.id)
             FROM fin_goals g LEFT JOIN fin_accounts a ON a.id = g.account_id WHERE g.workspace = ?1 ORDER BY g.id",
        )?
        .query_map([ws], |r| {
            let (kind, account_id): (String, Option<i64>) = (r.get(2)?, r.get(3)?);
            let (currency, target): (String, i64) = (r.get(5)?, r.get(6)?);
            let date: Option<String> = r.get(7)?;
            let problem = match account_id {
                None => Some("no_account"),
                Some(_) if r.get(8)? => Some("not_counted"),
                _ => None,
            };
            // Two goals can't use the same money: the second one has nothing.
            let counted = account_id.filter(|_| problem.is_none());
            // How far it is can't be said from a balance that nobody knows: no number at all.
            let progress = match counted {
                None => Some((0, target)),
                Some(id) if !known.contains(&id) => None,
                Some(id) if kind == "debt" => {
                    let owed = (-balances[&id]).max(0);
                    Some(((target - owed).max(0), owed))
                }
                Some(id) => Some((balances[&id].max(0), (target - balances[&id]).max(0))),
            };
            let monthly = date
                .as_deref()
                .filter(|d| counted.is_some() && *d > now.as_str())
                .zip(progress.map(|p| p.1).filter(|rest| *rest > 0))
                .map(|(d, rest)| divide_up(rest, full_months(&now, d)));
            let dec = decimals(&currency);
            Ok(json!({
                "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "kind": kind, "accountId": account_id,
                "account": r.get::<_, Option<String>>(4)?, "currency": currency, "target": to_major(target, dec),
                "reached": progress.map(|p| to_major(p.0, dec)), "rest": progress.map(|p| to_major(p.1, dec)), "targetDate": date,
                "monthly": monthly.map(|m| to_major(m, dec)), "problem": problem,
            }))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(json!({ "goals": list }))
}

/// Rounded up, so that the months really are enough.
fn divide_up(minor: i64, months: i64) -> i64 {
    (minor + months - 1) / months
}

/// Whole months between two days, at least 1: in the last one everything is needed.
fn full_months(from: &str, to: &str) -> i64 {
    let number = |text: &str| text.parse::<i64>().unwrap_or(0);
    let months = |day: &str| number(&day[..4]) * 12 + number(&day[5..7]);
    let unfinished = i64::from(to[8..] < from[8..]);
    (months(to) - months(from) - unfinished).max(1)
}

pub(super) fn save_goal(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let name = text(args, "name").ok_or("Give the goal a name.")?;
    let kind = text(args, "kind").unwrap_or("");
    if !matches!(kind, "savings" | "debt") {
        return Err(format!("There is no goal type \"{kind}\".").into());
    }
    let a = account(
        c,
        ws,
        args["accountId"].as_i64().ok_or("Choose an account.")?,
    )?;
    let target = positive_amount(args, "target", &a.currency)?;
    let date = text(args, "targetDate").map(valid_date).transpose()?;
    let id = args["id"].as_i64();
    let taken: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM fin_goals WHERE account_id = ?1 AND id IS NOT ?2)",
        params![a.id, id],
        |r| r.get(0),
    )?;
    if taken {
        return Err("This account already has a goal.".into());
    }
    let id = match id {
        None => {
            c.execute(
                "INSERT INTO fin_goals (workspace, name, kind, account_id, currency, target_minor, target_date)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![ws, name, kind, a.id, a.currency, target, date],
            )?;
            c.last_insert_rowid()
        }
        Some(id) => {
            let changed = c.execute(
                "UPDATE fin_goals SET name = ?2, kind = ?3, account_id = ?4, currency = ?5, target_minor = ?6, target_date = ?7
                 WHERE id = ?1 AND workspace = ?8",
                params![id, name, kind, a.id, a.currency, target, date, ws],
            )?;
            if changed == 0 {
                return Err(missing("goal", id));
            }
            id
        }
    };
    Ok(json!({ "id": id }))
}
