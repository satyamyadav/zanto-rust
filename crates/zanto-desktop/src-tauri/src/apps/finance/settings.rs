//! The user's profile and the widget layout.

use super::*;

/// Dashboard widget layout — the one remaining JSON store. Widgets are pure UI
/// layout (no integrity to enforce, no `fin_*` table), so they stay in the
/// schemaless `DataStore` rather than typed SQLite.
pub(super) const WIDGETS_STORE: &str = "finance_widgets";

/// Every dashboard widget kind the UI can render. The save validator and
/// `default_widgets()` both draw from this list so they can't drift (the default
/// layout previously shipped kinds `do_save_widgets` rejected → save dropped them).
pub(super) const WIDGET_KINDS: &[&str] = &[
    "kpi",
    "chart",
    "table",
    "budget",
    "subscriptions",
    "accounts",
    "goals",
    "forecast",
];

pub(super) struct Profile {
    pub(super) currency: String,
    pub(super) monthly_income: Option<i64>,
}

impl FinanceApp {
    /// The saved profile, or `{ "setup": false }` when none exists.
    pub(super) fn get_profile(&self, data: &DataStore) -> Result<Value, String> {
        self.ensure_store(data)?;
        Ok(match self.load_profile(data)? {
            None => json!({ "setup": false }),
            Some(p) => json!({
                "setup": true,
                "monthly_income": p.monthly_income.map(|m| to_major(m, decimals(&p.currency))),
                "currency": p.currency,
                "categories": self.profile_categories(data),
            }),
        })
    }

    pub(super) fn load_profile(&self, data: &DataStore) -> Result<Option<Profile>, String> {
        let ws = data.workspace().to_string();
        sql(data, |c| {
            c.query_row(
                "SELECT currency, monthly_income_minor FROM fin_profile WHERE workspace = ?1",
                params![ws],
                |r| {
                    Ok(Profile {
                        currency: r.get(0)?,
                        monthly_income: r.get(1)?,
                    })
                },
            )
            .optional()
        })
    }

    /// Persist the onboarding profile into `fin_profile` (one row per workspace) and
    /// ensure each supplied category exists in `fin_categories`. Returns the SAME
    /// profile JSON shape as before. Categories default when omitted.
    pub(super) fn do_save_profile(&self, data: &DataStore, args: Value) -> Result<Value, String> {
        self.ensure_store(data)?;

        let currency = currency_code(text(&args, "currency").unwrap_or(FALLBACK_CURRENCY))?;
        let monthly_income = match args.get("monthly_income") {
            None | Some(Value::Null) => None,
            Some(v) => Some(amount_from_json(v, decimals(&currency))?),
        };

        let categories: Vec<String> = match args.get("categories").and_then(|v| v.as_array()) {
            Some(arr) => {
                let cats: Vec<String> = arr
                    .iter()
                    .filter_map(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                if cats.is_empty() {
                    DEFAULT_CATEGORIES.iter().map(|s| s.to_string()).collect()
                } else {
                    cats
                }
            }
            None => DEFAULT_CATEGORIES.iter().map(|s| s.to_string()).collect(),
        };

        let ws = data.workspace().to_string();
        data.with_conn(|c| {
            for name in &categories {
                ensure_category_id(c, &ws, name)?;
            }
            c.execute(
                "INSERT INTO fin_profile (workspace, currency, monthly_income_minor)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(workspace) DO UPDATE SET
                   currency = excluded.currency,
                   monthly_income_minor = excluded.monthly_income_minor",
                params![ws, currency, monthly_income],
            )?;
            Ok(())
        })
        .map_err(|e| e.to_string())?;

        Ok(json!({
            "setup": true,
            "currency": currency,
            "monthly_income": monthly_income.map(|m| to_major(m, decimals(&currency))),
            "categories": categories,
            "saved_at": unix_now_pub(),
        }))
    }

    pub(super) fn ensure_widgets_store(&self, data: &DataStore) -> Result<(), String> {
        data.create_store(WIDGETS_STORE).map_err(|e| e.to_string())
    }

    /// The saved dashboard widget list. Picks the row with the greatest
    /// `saved_at` (last write wins). Returns `{ widgets: [...] }`. When none has
    /// been saved, returns a sensible default layout mirroring the fixed F1
    /// dashboard (balance + this-month KPIs, the 6-month chart, top categories).
    pub(super) fn get_widgets(&self, data: &DataStore) -> Result<Value, String> {
        match latest_singleton(data, WIDGETS_STORE, "widgets") {
            Some(widgets) => Ok(json!({ "widgets": widgets })),
            None => Ok(json!({ "widgets": default_widgets() })),
        }
    }

    /// Persist the dashboard widget list. Only the recognized fields (`kind`,
    /// `title`, `source`) of each widget are kept.
    pub(super) fn do_save_widgets(&self, data: &DataStore, args: Value) -> Result<Value, String> {
        self.ensure_widgets_store(data)?;

        let widgets: Vec<Value> = match args.get("widgets").and_then(|v| v.as_array()) {
            Some(arr) => arr
                .iter()
                .filter_map(|w| {
                    let kind = w.get("kind").and_then(|v| v.as_str())?;
                    if !WIDGET_KINDS.contains(&kind) {
                        return None;
                    }
                    let source = w.get("source").and_then(|v| v.as_str()).unwrap_or("");
                    let title = w.get("title").and_then(|v| v.as_str()).unwrap_or("");
                    Some(json!({ "kind": kind, "title": title, "source": source }))
                })
                .collect(),
            None => Vec::new(),
        };

        save_singleton(data, WIDGETS_STORE, "widgets", json!(widgets))
    }
}

/// Default dashboard widgets mirroring the fixed F1 layout. Each `source`
/// names a slice of the `overview` query result.
pub(super) fn default_widgets() -> Value {
    json!([
        { "kind": "kpi", "title": "Net worth", "source": "net_worth" },
        { "kind": "kpi", "title": "Balance", "source": "balance" },
        { "kind": "kpi", "title": "This month", "source": "month_total" },
        { "kind": "kpi", "title": "Income", "source": "income" },
        { "kind": "kpi", "title": "Net", "source": "net_cash_flow" },
        { "kind": "chart", "title": "Spending — last 6 months", "source": "series" },
        { "kind": "table", "title": "Top categories", "source": "top_categories" },
        { "kind": "budget", "title": "Budget vs actual", "source": "budget_status" },
        { "kind": "subscriptions", "title": "Subscriptions", "source": "recurring" },
        { "kind": "accounts", "title": "Accounts", "source": "accounts" },
        { "kind": "goals", "title": "Goals", "source": "goal_status" },
        { "kind": "forecast", "title": "Forecast", "source": "forecast" },
    ])
}

/// Read the latest value stored under `key` in a latest-wins singleton JSON store
/// (widgets only, post-W5). Returns the `key` field of the row with the greatest
/// `saved_at`, or None when the store is empty.
pub(super) fn latest_singleton(data: &DataStore, store: &str, key: &str) -> Option<Value> {
    data.create_store(store).ok()?;
    let rows = data.query(store, &Query::default()).ok()?;
    rows.into_iter()
        .max_by_key(|r| r.data.get("saved_at").and_then(|v| v.as_u64()).unwrap_or(0))
        .and_then(|r| r.data.get(key).cloned())
}

/// Persist `value` under `key` in a singleton JSON store (widgets only, post-W5),
/// UPDATING the existing row in place (and pruning older duplicates).
pub(super) fn save_singleton(
    data: &DataStore,
    store: &str,
    key: &str,
    value: Value,
) -> Result<Value, String> {
    data.create_store(store).map_err(|e| e.to_string())?;
    let record = json!({ key: value, "saved_at": unix_now_pub() });
    let rows = data
        .query(store, &Query::default())
        .map_err(|e| e.to_string())?;
    let latest = rows
        .iter()
        .max_by_key(|r| r.data.get("saved_at").and_then(|v| v.as_u64()).unwrap_or(0))
        .map(|r| r.id);
    match latest {
        Some(id) => {
            data.update(store, id, &record).map_err(|e| e.to_string())?;
            // Prune older rows so legacy multi-row stores converge to one.
            for r in &rows {
                if r.id != id {
                    let _ = data.delete(store, r.id);
                }
            }
        }
        None => {
            data.insert(store, &record).map_err(|e| e.to_string())?;
        }
    }
    Ok(record)
}
