//! Budgets and goals.

use super::*;

impl FinanceApp {
    /// The saved per-category budgets as `{ budgets: [{category, currency, limit}] }`.
    pub(super) fn get_budgets(&self, data: &DataStore) -> Result<Value, String> {
        self.ensure_store(data)?;
        let ws = data.workspace().to_string();
        let budgets: Vec<Value> = sql(data, |c| load_budgets(c, &ws))?
            .iter()
            .map(|b| json!({ "category": b.category, "currency": b.currency, "limit": to_major(b.limit, decimals(&b.currency)) }))
            .collect();
        Ok(json!({ "budgets": budgets }))
    }

    /// Replace the budgets of one currency (`args.currency`, else the main one). A
    /// limit of 0 removes the budget. All or nothing.
    pub(super) fn do_save_budgets(&self, data: &DataStore, args: Value) -> Result<Value, String> {
        self.ensure_store(data)?;
        let currency = self.currency_arg(data, &args)?;
        let budgets: Vec<Budget> = list(&args, "budgets")?
            .iter()
            .map(|b| read_budget(b, &currency))
            .collect::<Result<_, _>>()?;
        let ws = data.workspace().to_string();
        sql(data, |c| {
            let tx = c.unchecked_transaction()?;
            tx.execute(
                "DELETE FROM fin_budgets WHERE workspace = ?1 AND currency = ?2",
                params![ws, currency],
            )?;
            for b in &budgets {
                save_budget(&tx, &ws, b)?;
            }
            tx.commit()
        })?;
        self.get_budgets(data)
    }

    /// The user's savings/debt goals (`{ goals: [{name, kind, account, currency,
    /// target, target_date}] }`).
    pub(super) fn get_goals(&self, data: &DataStore) -> Result<Value, String> {
        self.ensure_store(data)?;
        let ws = data.workspace().to_string();
        let goals: Vec<Value> = sql(data, |c| load_goals(c, &ws))?
            .iter()
            .map(|g| {
                json!({
                    "name": g.name, "kind": g.kind, "account": g.account, "currency": g.currency,
                    "target": to_major(g.target, decimals(&g.currency)), "target_date": g.target_date,
                })
            })
            .collect();
        Ok(json!({ "goals": goals }))
    }

    /// Persist goals (replace-set, all or nothing). A goal uses its account's
    /// currency; without an account, its own `currency` or the main one.
    pub(super) fn do_save_goals(&self, data: &DataStore, args: Value) -> Result<Value, String> {
        self.ensure_store(data)?;
        let mut goals: Vec<Goal> = Vec::new();
        for g in list(&args, "goals")? {
            let account = text(g, "account").unwrap_or("").to_string();
            let currency = if account.is_empty() {
                self.currency_arg(data, g)?
            } else {
                self.account_currency(data, &account)?
            };
            goals.push(Goal {
                name: text(g, "name").ok_or("a goal needs a name")?.to_string(),
                kind: if text(g, "kind") == Some("debt") {
                    "debt"
                } else {
                    "savings"
                }
                .to_string(),
                target: amount_from_json(&g["target"], decimals(&currency))?.abs(),
                target_date: text(g, "target_date").map(valid_date).transpose()?,
                account,
                currency,
            });
        }
        let ws = data.workspace().to_string();
        sql(data, |c| {
            let tx = c.unchecked_transaction()?;
            tx.execute("DELETE FROM fin_goals WHERE workspace = ?1", params![ws])?;
            for g in &goals {
                let account_id = match g.account.as_str() {
                    "" => None,
                    name => Some(ensure_account_id(&tx, &ws, name)?),
                };
                tx.execute(
                    "INSERT INTO fin_goals (workspace, name, kind, account_id, currency, target_minor, target_date)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![ws, g.name, g.kind, account_id, g.currency, g.target, g.target_date],
                )?;
            }
            tx.commit()
        })?;
        self.get_goals(data)
    }
}

pub(super) fn load_budgets(conn: &Connection, ws: &str) -> rusqlite::Result<Vec<Budget>> {
    conn.prepare(
        "SELECT cat.name, b.currency, b.amount_minor
         FROM fin_budgets b
         JOIN fin_categories cat ON cat.id = b.category_id
         WHERE b.workspace = ?1 ORDER BY b.id",
    )?
    .query_map(params![ws], |r| {
        Ok(Budget {
            category: r.get(0)?,
            currency: r.get(1)?,
            limit: r.get(2)?,
        })
    })?
    .collect()
}

pub(super) fn read_budget(v: &Value, currency: &str) -> Result<Budget, String> {
    let category = text(v, "category")
        .filter(|c| !c.eq_ignore_ascii_case("uncategorized"))
        .ok_or("a budget needs a category")?;
    Ok(Budget {
        category: category.to_string(),
        currency: currency.to_string(),
        limit: amount_from_json(&v["limit"], decimals(currency))?.abs(),
    })
}

/// Set one category's budget; a limit of 0 removes it.
pub(super) fn save_budget(conn: &Connection, ws: &str, b: &Budget) -> rusqlite::Result<()> {
    let category_id = ensure_category_id(conn, ws, &b.category)?;
    if b.limit == 0 {
        conn.execute(
            "DELETE FROM fin_budgets WHERE workspace = ?1 AND category_id = ?2 AND currency = ?3",
            params![ws, category_id, b.currency],
        )?;
    } else {
        conn.execute(
            "INSERT INTO fin_budgets (workspace, category_id, currency, amount_minor) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(workspace, category_id, currency) DO UPDATE SET amount_minor = excluded.amount_minor",
            params![ws, category_id, b.currency, b.limit],
        )?;
    }
    Ok(())
}

pub(super) fn load_goals(conn: &Connection, ws: &str) -> rusqlite::Result<Vec<Goal>> {
    conn.prepare(
        "SELECT g.name, g.kind, COALESCE(a.name, ''), g.currency, g.target_minor, g.target_date
         FROM fin_goals g
         LEFT JOIN fin_accounts a ON a.id = g.account_id
         WHERE g.workspace = ?1 ORDER BY g.id",
    )?
    .query_map(params![ws], |r| {
        Ok(Goal {
            name: r.get(0)?,
            kind: r.get(1)?,
            account: r.get(2)?,
            currency: r.get(3)?,
            target: r.get(4)?,
            target_date: r.get(5)?,
        })
    })?
    .collect()
}
