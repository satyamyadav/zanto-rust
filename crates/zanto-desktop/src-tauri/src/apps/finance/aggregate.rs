//! Deterministic finance aggregation: the pure functions that turn transactions,
//! accounts, budgets and goals into the numbers the dashboard shows. No DataStore,
//! no I/O. Every function takes ONE currency's data; sums are whole minor units and
//! become ordinary numbers only in the JSON they return.

use super::money::{decimals, to_major};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(super) enum TxnKind {
    Income,
    Expense,
    /// A move between the user's own accounts — neutral to income/expense.
    Transfer,
    /// Money back on a credit card: lowers spending, is not income.
    Refund,
    /// A bill payment on a credit card whose other side isn't linked: neutral.
    Payment,
}

impl TxnKind {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            TxnKind::Income => "income",
            TxnKind::Expense => "expense",
            TxnKind::Transfer => "transfer",
            TxnKind::Refund => "refund",
            TxnKind::Payment => "payment",
        }
    }

    /// What a stored transaction is. On a card, money in is a refund or a payment.
    pub(super) fn of(is_in: bool, account_type: &str, merchant: &str) -> Self {
        if !is_in {
            return TxnKind::Expense;
        }
        if account_type != "credit" {
            return TxnKind::Income;
        }
        // shortcut: known by English words until the payment is linked to the bank's side; add
        // words or a manual choice if another language needs it.
        let text = merchant.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
        if has(&["payment", "pymt", "autopay", "auto pay"])
            && !has(&["refund", "reversal", "returned"])
        {
            TxnKind::Payment
        } else {
            TxnKind::Refund
        }
    }
}

/// Where a transfer arrived.
#[derive(Debug, Clone)]
pub(super) struct Arrival {
    pub(super) account: String,
    pub(super) amount: i64,
    pub(super) currency: String,
    pub(super) date: String,
}

/// A stored transaction, or a transfer (`account` → `to`) as one item.
#[derive(Debug, Clone)]
pub(super) struct Txn {
    pub(super) id: i64,
    pub(super) kind: TxnKind,
    pub(super) amount: i64, // minor units, always positive; the sign comes from `kind`
    pub(super) currency: String,
    pub(super) category: String,
    pub(super) date: String, // always a valid YYYY-MM-DD (CHECK in schema.rs)
    pub(super) merchant: String,
    pub(super) note: String,
    pub(super) account: String,
    pub(super) to: Option<Arrival>, // transfers only
    pub(super) source: String,
}

impl Txn {
    pub(super) fn month(&self) -> &str {
        &self.date[..7]
    }

    /// How much this adds to the total of `kind`. Refunds lower spending.
    pub(super) fn counts(&self, kind: TxnKind) -> i64 {
        match (kind, self.kind) {
            (a, b) if a == b => self.amount,
            (TxnKind::Expense, TxnKind::Refund) => -self.amount,
            _ => 0,
        }
    }

    fn is_spending(&self) -> bool {
        matches!(self.kind, TxnKind::Expense | TxnKind::Refund)
    }

    /// The record shape the UI and the AI read.
    pub(super) fn to_json(&self) -> Value {
        let mut v = json!({
            "type": self.kind.as_str(), "date": self.date,
            "amount": to_major(self.amount, decimals(&self.currency)), "currency": self.currency,
            "category": self.category, "note": self.note, "source": self.source,
            "account": self.account,
        });
        if let Some(to) = &self.to {
            v["to_account"] = json!(to.account);
            if to.currency != self.currency {
                v["to_amount"] = json!(to_major(to.amount, decimals(&to.currency)));
                v["to_currency"] = json!(to.currency);
            }
        } else {
            v["merchant"] = json!(self.merchant);
        }
        v
    }
}

pub(super) struct Account {
    pub(super) id: i64,
    pub(super) name: String,
    pub(super) kind: String,
    pub(super) currency: String,
    pub(super) opening: i64,
    /// Set if the opening balance comes from a statement: the balance on that day.
    pub(super) opening_date: Option<String>,
}

pub(super) struct Budget {
    pub(super) category: String,
    pub(super) currency: String,
    pub(super) limit: i64,
}

pub(super) struct Goal {
    pub(super) name: String,
    pub(super) kind: String, // savings | debt
    pub(super) account: String,
    pub(super) currency: String,
    pub(super) target: i64,
    pub(super) target_date: Option<String>,
}

// Recurring-charge detection thresholds (named so they're tunable).
const RECUR_MIN_OCCURRENCES: usize = 3;
const RECUR_MIN_MONTHS: usize = 3;
const RECUR_MIN_GAP_DAYS: i64 = 25;
const RECUR_MAX_GAP_DAYS: i64 = 35;
/// Two charges missed: it has ended. One may only be missing from the latest import.
const RECUR_ENDED_DAYS: i64 = 2 * RECUR_MAX_GAP_DAYS;

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400; // [0, 399]
    let mp = (m + 9) % 12; // Mar = 0 .. Feb = 11
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Parse a `YYYY-MM-DD` date into a day ordinal, or None if malformed.
pub(super) fn date_ordinal(date: &str) -> Option<i64> {
    let mut parts = date.split('-').map(|p| p.parse::<i64>().ok());
    Some(days_from_civil(
        parts.next()??,
        parts.next()??,
        parts.next()??,
    ))
}

/// Detect recurring expenses: same merchant + ~amount, ≥3 occurrences across ≥3
/// distinct months with a ~monthly median gap. Sorted by monthly_total desc.
pub(super) fn detect_recurring(txns: &[Txn], today: &str, dec: u32) -> Vec<Value> {
    let today = date_ordinal(today).unwrap_or(0);
    // (merchant_lower, amount rounded to whole unit) → its charges
    let mut groups: HashMap<(String, i64), Vec<(i64, &Txn)>> = HashMap::new();
    for t in txns {
        if t.kind != TxnKind::Expense || t.merchant.trim().is_empty() {
            continue;
        }
        let Some(ord) = date_ordinal(&t.date) else {
            continue;
        };
        let whole = to_major(t.amount, dec).round() as i64;
        groups
            .entry((t.merchant.to_lowercase(), whole))
            .or_default()
            .push((ord, t));
    }

    let mut found: Vec<(i64, Value)> = Vec::new();
    for mut charges in groups.into_values() {
        let months: HashSet<&str> = charges.iter().map(|(_, t)| t.month()).collect();
        if charges.len() < RECUR_MIN_OCCURRENCES || months.len() < RECUR_MIN_MONTHS {
            continue;
        }
        charges.sort_by_key(|(ord, _)| *ord);
        if today - charges[charges.len() - 1].0 > RECUR_ENDED_DAYS {
            continue;
        }
        let mut gaps: Vec<i64> = charges.windows(2).map(|w| w[1].0 - w[0].0).collect();
        gaps.sort_unstable();
        if !(RECUR_MIN_GAP_DAYS..=RECUR_MAX_GAP_DAYS).contains(&gaps[gaps.len() / 2]) {
            continue;
        }
        let count = charges.len();
        let average = divide(charges.iter().map(|(_, t)| t.amount).sum(), count as f64);
        found.push((
            average,
            json!({
                "merchant": charges[0].1.merchant, "amount": to_major(average, dec), "count": count,
                "last_date": charges[count - 1].1.date, "monthly_total": to_major(average, dec),
            }),
        ));
    }
    found.sort_by_key(|(amount, _)| std::cmp::Reverse(*amount));
    found.into_iter().map(|(_, v)| v).collect()
}

/// Divide and round once, to the nearest minor unit.
fn divide(minor: i64, by: f64) -> i64 {
    (minor as f64 / by).round() as i64
}

/// Expense totals keyed by (month, category).
pub(super) fn spend_by_month_category(txns: &[Txn]) -> HashMap<(&str, &str), i64> {
    let mut out = HashMap::new();
    for t in txns.iter().filter(|t| t.is_spending()) {
        *out.entry((t.month(), t.category.as_str())).or_insert(0) += t.counts(TxnKind::Expense);
    }
    out
}

pub(super) fn spend_by_category(txns: &[Txn]) -> HashMap<&str, i64> {
    let mut out = HashMap::new();
    for t in txns.iter().filter(|t| t.is_spending()) {
        *out.entry(t.category.as_str()).or_insert(0) += t.counts(TxnKind::Expense);
    }
    out
}

/// Total of one kind per month.
pub(super) fn total_by_month(txns: &[Txn], kind: TxnKind) -> HashMap<&str, i64> {
    let mut out = HashMap::new();
    for t in txns {
        *out.entry(t.month()).or_insert(0) += t.counts(kind);
    }
    out
}

/// Per-category totals, highest first (ties by name, so the order is stable).
pub(super) fn ranked(totals: HashMap<&str, i64>) -> Vec<(&str, i64)> {
    let mut v: Vec<_> = totals.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    v
}

/// Per-category expense series over the given months (top ~5 categories by total).
/// Returns `{ months, categories: [{ category, data: [..per month..] }] }`.
pub(super) fn compute_trends_data(txns: &[Txn], months: &[String], dec: u32) -> Value {
    let spend = spend_by_month_category(txns);
    let mut totals: HashMap<&str, i64> = HashMap::new();
    for ((month, category), amount) in &spend {
        if months.iter().any(|m| m == month) {
            *totals.entry(category).or_insert(0) += amount;
        }
    }
    let categories: Vec<Value> = ranked(totals)
        .into_iter()
        .take(5)
        .map(|(c, _)| json!({ "category": c, "data": category_series(&spend, months, c, dec) }))
        .collect();
    json!({ "months": months, "categories": categories })
}

/// One category's spend for each month.
pub(super) fn category_series(
    spend: &HashMap<(&str, &str), i64>,
    months: &[String],
    category: &str,
    dec: u32,
) -> Vec<f64> {
    months
        .iter()
        .map(|m| to_major(*spend.get(&(m.as_str(), category)).unwrap_or(&0), dec))
        .collect()
}

/// Rest-of-month run-rate forecast. `prev_months` are the complete months used
/// for the average baseline. Projects this month's end net worth by adding only
/// the *remaining* expected income/expense to the (month-to-date-inclusive) net
/// worth. Expected = max(month-to-date, 3-month average).
pub(super) fn compute_forecast_data(
    txns: &[Txn],
    net_worth: i64,
    this_month: &str,
    prev_months: &[String],
    dec: u32,
) -> Value {
    let month_and_average = |kind| {
        let by_month = total_by_month(txns, kind);
        let get = |m: &str| *by_month.get(m).unwrap_or(&0);
        let sum = prev_months.iter().map(|m| get(m)).sum();
        (
            get(this_month),
            divide(sum, prev_months.len().max(1) as f64),
        )
    };
    let (mtd_exp, avg_exp) = month_and_average(TxnKind::Expense);
    let (mtd_inc, avg_inc) = month_and_average(TxnKind::Income);
    let expected_expense = mtd_exp.max(avg_exp);
    let expected_income = mtd_inc.max(avg_inc);
    let projected = net_worth + (expected_income - mtd_inc) - (expected_expense - mtd_exp);
    json!({
        "month": this_month,
        "projected_net_worth": to_major(projected, dec),
        "expected_income": to_major(expected_income, dec),
        "expected_expense": to_major(expected_expense, dec),
        "avg_monthly_expense": to_major(avg_exp, dec),
        "month_to_date_income": to_major(mtd_inc, dec),
        "month_to_date_expense": to_major(mtd_exp, dec),
    })
}

/// Goal progress derived from the linked account's balance. Savings: current vs
/// target; debt: amount still owed (a liability account's negative balance).
pub(super) fn compute_goal_status(
    goals: &[Goal],
    balances: &HashMap<&str, i64>,
    dec: u32,
) -> Vec<Value> {
    goals
        .iter()
        .map(|g| {
            // A goal without an account must never claim complete just because a
            // missing balance reads as 0.
            let linked = balances.get(g.account.as_str());
            let balance = *linked.unwrap_or(&0);
            let linked = linked.is_some();
            let share = |part: i64| (part as f64 / g.target as f64).clamp(0.0, 1.0);
            let mut out = json!({
                "name": g.name, "kind": g.kind, "account": g.account, "linked": linked,
                "target": to_major(g.target, dec), "target_date": g.target_date,
            });
            if g.kind == "debt" {
                let owed = (-balance).max(0);
                out["owed"] = json!(to_major(owed, dec));
                out["progress"] = json!(match (g.target > 0, owed) {
                    (true, _) => 1.0 - share(owed),
                    (false, 0) => 1.0,
                    (false, _) => 0.0,
                });
                out["complete"] = json!(linked && owed == 0);
            } else {
                let current = balance.max(0);
                out["current"] = json!(to_major(current, dec));
                out["progress"] = json!(if g.target > 0 { share(current) } else { 0.0 });
                out["remaining"] = json!(to_major((g.target - current).max(0), dec));
                out["complete"] = json!(linked && g.target > 0 && current >= g.target);
            }
            out
        })
        .collect()
}

/// Balance per account name: opening + income − expense, with transfers moving
/// money from one account to the other. What happened before an opening balance's date
/// is already in it.
pub(super) fn compute_balances<'a>(accounts: &'a [Account], txns: &[Txn]) -> HashMap<&'a str, i64> {
    let mut balances: HashMap<&str, i64> = accounts
        .iter()
        .map(|a| (a.name.as_str(), a.opening))
        .collect();
    let since: HashMap<&str, &str> = accounts
        .iter()
        .filter_map(|a| Some((a.name.as_str(), a.opening_date.as_deref()?)))
        .collect();
    let mut add = |name: &str, amount: i64, date: &str| {
        if since.get(name).is_some_and(|day| date < *day) {
            return;
        }
        if let Some(b) = balances.get_mut(name) {
            *b += amount;
        }
    };
    for t in txns {
        match t.kind {
            TxnKind::Income | TxnKind::Refund | TxnKind::Payment => {
                add(&t.account, t.amount, &t.date)
            }
            TxnKind::Expense => add(&t.account, -t.amount, &t.date),
            TxnKind::Transfer => {
                add(&t.account, -t.amount, &t.date);
                if let Some(to) = &t.to {
                    add(&to.account, to.amount, &to.date);
                }
            }
        }
    }
    balances
}

/// An exchange rate the user typed: 1 `from` = `rate_e8` / 10^8 `to`.
pub(super) struct Rate {
    pub(super) from: String,
    pub(super) to: String,
    pub(super) rate_e8: i64,
    pub(super) date: String,
}

pub(super) struct Rates(pub(super) Vec<Rate>);

impl Rates {
    /// How many `to` one `from` is, also through a third currency both have a rate to. Only
    /// for comparing.
    pub(super) fn get(&self, from: &str, to: &str) -> Option<f64> {
        let one = |a: &str, b: &str| {
            let direct = self
                .0
                .iter()
                .find(|r| r.from == a && r.to == b)
                .map(|r| r.rate_e8 as f64 / 1e8);
            let inverse = || {
                self.0
                    .iter()
                    .find(|r| r.from == b && r.to == a)
                    .map(|r| 1e8 / r.rate_e8 as f64)
            };
            direct.or_else(inverse)
        };
        one(from, to).or_else(|| {
            self.0
                .iter()
                .find_map(|r| Some(one(from, &r.to)? * one(&r.to, to)?))
        })
    }

    /// Everything in one currency, or null if there is only one or a rate is missing.
    pub(super) fn combine(&self, totals: &[(String, i64)], main: &str) -> Value {
        if totals.iter().all(|(c, _)| c == main) {
            return Value::Null;
        }
        let (mut sum, mut used) = (0i128, Vec::new());
        for (currency, minor) in totals {
            if currency == main {
                sum += *minor as i128;
                continue;
            }
            let Some(r) = self.0.iter().find(|r| r.from == *currency && r.to == main) else {
                return Value::Null;
            };
            let top = *minor as i128 * r.rate_e8 as i128 * 10i128.pow(decimals(main));
            let bottom = 10i128.pow(8 + decimals(currency));
            sum += (top + top.signum() * bottom / 2) / bottom;
            used.push(json!({ "from": r.from, "rate": r.rate_e8 as f64 / 1e8, "date": r.date }));
        }
        json!({ "currency": main, "total": to_major(sum as i64, decimals(main)), "rates": used })
    }
}

/// Budget vs actual for the current month. `f` is the fraction of the month
/// elapsed (day/days-in-month) used for a run-rate projection. Returns
/// (budget_status, over_budget, pace_warnings): `budget_status` is one row per
/// budgeted category (with `projected` + `on_track_to_exceed`); `over_budget` is
/// already over; `pace_warnings` is projected-to-exceed but not yet over.
pub(super) fn compute_budget_status(
    budgets: &[Budget],
    spent_by_cat: &HashMap<&str, i64>,
    f: f64,
    dec: u32,
) -> (Vec<Value>, Vec<Value>, Vec<Value>) {
    let major = |minor| to_major(minor, dec);
    let (mut status, mut over, mut pace) = (Vec::new(), Vec::new(), Vec::new());
    for b in budgets {
        let (category, limit) = (&b.category, b.limit);
        let spent = *spent_by_cat.get(category.as_str()).unwrap_or(&0);
        let is_over = spent > limit;
        let projected = if f > 0.0 { divide(spent, f) } else { spent };
        let on_track = !is_over && projected > limit;
        status.push(json!({
            "category": category, "limit": major(limit), "spent": major(spent),
            "pct": spent as f64 / limit as f64, "over": is_over,
            "projected": major(projected), "on_track_to_exceed": on_track,
        }));
        if is_over {
            over.push(json!({ "category": category, "limit": major(limit), "spent": major(spent), "by": major(spent - limit) }));
        } else if on_track {
            pace.push(json!({ "category": category, "limit": major(limit), "spent": major(spent), "projected": major(projected) }));
        }
    }
    (status, over, pace)
}

/// Days in a civil month (leap-year aware).
pub(super) fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// The `n` months ending at `end` (inclusive), oldest → newest, as `YYYY-MM`.
pub(super) fn last_n_months(end: &str, n: usize) -> Vec<String> {
    // Parse "YYYY-MM"; fall back to a single-element series on malformed input.
    let (year, month) = match (
        end.get(..4).and_then(|s| s.parse::<i32>().ok()),
        end.get(5..7).and_then(|s| s.parse::<u32>().ok()),
    ) {
        (Some(y), Some(m)) if (1..=12).contains(&m) => (y, m),
        _ => return vec![end.to_string()],
    };
    // Walk back from the end month.
    let mut out: Vec<String> = Vec::with_capacity(n);
    let mut y = year;
    let mut m = month as i32;
    for _ in 0..n {
        out.push(format!("{y:04}-{m:02}"));
        m -= 1;
        if m == 0 {
            m = 12;
            y -= 1;
        }
    }
    out.reverse();
    out
}
