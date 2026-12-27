//! The month overview, summaries, subscriptions and forecast.

use super::*;

/// Which currency a total is for, and which others the user has.
pub(super) struct View {
    pub(super) currency: String,
    pub(super) currencies: Vec<String>,
    pub(super) dec: u32,
    /// How far this currency's totals can be trusted (`matching::quality`).
    pub(super) quality: Value,
}

impl FinanceApp {
    pub(super) fn compute_monthly_summary(
        &self,
        data: &DataStore,
        args: Value,
    ) -> Result<Value, String> {
        let month = text(&args, "month").map_or_else(|| today()[..7].to_string(), String::from);
        let (view, txns) = self.load_view(data, &args)?;
        let major = |minor| to_major(minor, view.dec);

        let in_month: Vec<Txn> = txns
            .into_iter()
            .filter(|t| t.date.starts_with(&month))
            .collect();
        let sum = |kind| in_month.iter().map(|t| t.counts(kind)).sum::<i64>();
        let (income, total) = (sum(TxnKind::Income), sum(TxnKind::Expense));
        let by_category: Vec<Value> = ranked(spend_by_category(&in_month))
            .into_iter()
            .map(|(c, t)| json!({ "category": c, "total": major(t) }))
            .collect();
        Ok(json!({
            "month": month, "currency": view.currency, "currencies": view.currencies,
            "income": major(income), "total": major(total), "net": major(income - total),
            "by_category": by_category, "quality": view.quality,
        }))
    }

    /// Dashboard overview for one currency (`args.currency`, else the main one):
    /// one month (`args.month`, else this one), the 6 months up to it, account balances,
    /// budgets and goals. Balances, `safe_to_spend` and the forecast are always as of today.
    /// `empty: true` when that currency has no transactions yet.
    pub(super) fn compute_overview(&self, data: &DataStore, args: &Value) -> Result<Value, String> {
        let (view, all) = self.load_view(data, args)?;
        let dec = view.dec;
        let major = |minor| to_major(minor, dec);
        let ws = data.workspace().to_string();
        let accounts: Vec<Account> = sql(data, |c| load_accounts(c, &ws))?
            .into_iter()
            .filter(|a| a.currency == view.currency)
            .collect();
        let budgets: Vec<Budget> = sql(data, |c| load_budgets(c, &ws))?
            .into_iter()
            .filter(|b| b.currency == view.currency)
            .collect();
        let goals: Vec<Goal> = sql(data, |c| load_goals(c, &ws))?
            .into_iter()
            .filter(|g| g.currency == view.currency)
            .collect();

        let now = today();
        let this_month = now[..7].to_string(); // YYYY-MM
        let shown = match text(args, "month") {
            Some(m) => valid_date(&format!("{m}-01"))?[..7].to_string(),
            None => this_month.clone(),
        };
        // 6 months (oldest → newest) ending at the shown month.
        let months = last_n_months(&shown, 6);
        let income_by_month = total_by_month(&all, TxnKind::Income);
        let spend_by_month = total_by_month(&all, TxnKind::Expense);
        let month_of = |totals: &HashMap<&str, i64>, m: &str| *totals.get(m).unwrap_or(&0);
        let income = month_of(&income_by_month, &shown);
        let spent = month_of(&spend_by_month, &shown);
        let lifetime: i64 =
            income_by_month.values().sum::<i64>() - spend_by_month.values().sum::<i64>();
        let uncategorized_count = all
            .iter()
            .filter(|t| t.kind == TxnKind::Expense && t.category == "uncategorized")
            .count();

        // Budget vs actual. `f` = fraction of the month elapsed, for the pace warning.
        let spend = spend_by_month_category(&all);
        let categories_of = |m: &str| -> HashMap<&str, i64> {
            spend
                .iter()
                .filter(|((month, _), _)| *month == m)
                .map(|((_, category), total)| (*category, *total))
                .collect()
        };
        let by_category = categories_of(&shown);
        let part = |range: std::ops::Range<usize>| now[range].parse::<u32>().unwrap_or(1);
        let f = if shown == this_month {
            part(8..10) as f64 / days_in_month(part(0..4) as i64, part(5..7)) as f64
        } else {
            1.0 // complete, so there is no pace to warn about
        };
        let (budget_status, over_budget, pace_warnings) =
            compute_budget_status(&budgets, &by_category, f, dec);
        let spent_now = categories_of(&this_month);
        let unspent_budgets: i64 = budgets
            .iter()
            .map(|b| (b.limit - spent_now.get(b.category.as_str()).unwrap_or(&0).max(&0)).max(0))
            .sum();

        let top_categories: Vec<Value> = ranked(by_category)
            .into_iter()
            .take(5)
            .map(|(c, total)| {
                json!({ "category": c, "total": major(total), "trend": category_series(&spend, &months, c, dec) })
            })
            .collect();

        let by_id = sql(data, |c| balances(c, &ws, &now))?;
        let balances: HashMap<&str, i64> = accounts
            .iter()
            .map(|a| (a.name.as_str(), by_id[&a.id]))
            .collect();
        let net_worth: i64 = balances.values().sum();
        let goal_status = compute_goal_status(&goals, &balances, dec);

        // Month-over-month change in spend.
        let previous = month_of(&spend_by_month, &months[4]);
        let mom_pct = if previous > 0 {
            (spent - previous) as f64 / previous as f64
        } else {
            0.0
        };

        // The 3 complete months before this one are the run-rate baseline.
        let forecast = compute_forecast_data(
            &all,
            net_worth,
            &this_month,
            &last_n_months(&this_month, 4)[..3],
            dec,
        );

        // Safe-to-spend: the monthly_income setting (or this month's income) minus
        // what's spent and what's still budgeted but unspent. Never negative.
        let base_income = self
            .load_profile(data)?
            .filter(|p| p.currency == view.currency)
            .and_then(|p| p.monthly_income)
            .filter(|v| *v > 0)
            .unwrap_or(month_of(&income_by_month, &this_month));
        let safe_to_spend =
            (base_income - month_of(&spend_by_month, &this_month) - unspent_budgets).max(0);

        // Months to choose from, newest first.
        let choices: BTreeSet<&str> = all
            .iter()
            .map(Txn::month)
            .chain([this_month.as_str(), shown.as_str()])
            .collect();
        let month_choices: Vec<&str> = choices.into_iter().rev().collect();

        const MON: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        let trend_months: Vec<&str> = months
            .iter()
            .map(|m| MON[m[5..7].parse::<usize>().unwrap_or(1) - 1])
            .collect();
        // Cashflow per month: income / spend / savings (= income − spend, ≥ 0).
        let monthly: Vec<Value> = months
            .iter()
            .zip(&trend_months)
            .map(|(m, label)| {
                let (inc, sp) = (month_of(&income_by_month, m), month_of(&spend_by_month, m));
                json!({ "month": label, "income": major(inc), "spend": major(sp), "savings": major((inc - sp).max(0)) })
            })
            .collect();
        let series: Vec<f64> = months
            .iter()
            .map(|m| major(month_of(&spend_by_month, m)))
            .collect();
        let accounts: Vec<Value> = accounts
            .iter()
            .map(|a| json!({ "name": a.name, "type": a.kind, "balance": major(balances[a.name.as_str()]) }))
            .collect();

        Ok(json!({
            "empty": all.is_empty(),
            "currency": view.currency,
            "currencies": view.currencies,
            "balance": major(lifetime),
            "month": shown,
            "is_this_month": shown == this_month,
            "month_choices": month_choices,
            "income": major(income),
            "month_total": major(spent),
            "spent": major(spent),
            "net_cash_flow": major(income - spent),
            "net": major(income - spent),
            "transaction_count": all.len(),
            "category_breakdown": top_categories,
            "top_categories": top_categories,
            "uncategorized_count": uncategorized_count,
            "budget_status": budget_status,
            "over_budget": over_budget,
            "pace_warnings": pace_warnings,
            "mom_delta": major(spent - previous),
            "mom_pct": mom_pct,
            "accounts": accounts,
            "net_worth": major(net_worth),
            "goal_status": goal_status,
            "projected_net_worth": forecast["projected_net_worth"],
            "series": { "labels": months, "data": series },
            "safe_to_spend": major(safe_to_spend),
            "trend_months": trend_months,
            "monthly": monthly,
            "subscriptions": detect_recurring(&all, &now, dec),
            "latest_date": all.iter().map(|t| &t.date).max(), // null when empty
            "quality": view.quality,
        }))
    }

    /// The transactions of one currency: `args.currency`, else the main one.
    pub(super) fn load_view(
        &self,
        data: &DataStore,
        args: &Value,
    ) -> Result<(View, Vec<Txn>), String> {
        self.ensure_store(data)?;
        let ws = data.workspace().to_string();
        let (main, mut currencies) = sql(data, |c| {
            Ok((main_currency(c, &ws)?, account_currencies(c, &ws)?))
        })?;
        let currency = match text(args, "currency") {
            Some(c) => currency_code(c)?,
            None => main,
        };
        if currencies.is_empty() {
            currencies.push(currency.clone());
        }
        let mut txns = self.load_all(data)?;
        // A transfer between two currencies changes a balance in both.
        txns.retain(|t| {
            t.currency == currency || t.to.as_ref().is_some_and(|to| to.currency == currency)
        });
        let quality = sql(data, |c| quality(c, &ws, Some(&currency)))?;
        Ok((
            View {
                dec: decimals(&currency),
                currency,
                currencies,
                quality,
            },
            txns,
        ))
    }

    /// Recurring/subscription detection over all transactions of one currency.
    pub(super) fn compute_recurring(
        &self,
        data: &DataStore,
        args: &Value,
    ) -> Result<Value, String> {
        let (view, txns) = self.load_view(data, args)?;
        Ok(
            json!({ "currency": view.currency, "items": detect_recurring(&txns, &today(), view.dec), "quality": view.quality }),
        )
    }

    /// Rest-of-this-month cash-flow forecast (run-rate + 3-month averages).
    pub(super) fn compute_forecast(&self, data: &DataStore, args: &Value) -> Result<Value, String> {
        let (view, txns) = self.load_view(data, args)?;
        let ws = data.workspace().to_string();
        let mut accounts = sql(data, |c| load_accounts(c, &ws))?;
        accounts.retain(|a| a.currency == view.currency);
        let by_id = sql(data, |c| balances(c, &ws, &today()))?;
        let net_worth = accounts.iter().map(|a| by_id[&a.id]).sum();
        let months = last_n_months(&today()[..7], 4);
        let mut out = compute_forecast_data(&txns, net_worth, &months[3], &months[..3], view.dec);
        out["currency"] = json!(view.currency);
        out["quality"] = view.quality;
        Ok(out)
    }

    /// Per-category 6-month expense trends + overall month-over-month change.
    pub(super) fn compute_trends(&self, data: &DataStore, args: &Value) -> Result<Value, String> {
        let (view, txns) = self.load_view(data, args)?;
        let months = last_n_months(&today()[..7], 6);
        let mut trends = compute_trends_data(&txns, &months, view.dec);
        let by_month = total_by_month(&txns, TxnKind::Expense);
        let get = |m: &String| *by_month.get(m.as_str()).unwrap_or(&0);
        let (this, last) = (get(&months[5]), get(&months[4]));
        trends["currency"] = json!(view.currency);
        trends["quality"] = view.quality;
        trends["mom_delta"] = json!(to_major(this - last, view.dec));
        trends["mom_pct"] = json!(if last > 0 {
            (this - last) as f64 / last as f64
        } else {
            0.0
        });
        Ok(trends)
    }
}
