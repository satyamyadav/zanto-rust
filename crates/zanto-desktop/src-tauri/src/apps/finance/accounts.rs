//! Accounts, their currencies and the user's exchange rates.

use super::*;

/// Account a transaction belongs to when none is given (also the seeded account).
pub(super) const DEFAULT_ACCOUNT: &str = "Cash";

/// Used until the user has an account or a profile.
pub(super) const FALLBACK_CURRENCY: &str = "USD";

pub(super) struct Account {
    pub(super) id: i64,
    pub(super) name: String,
    pub(super) kind: String,
    pub(super) currency: String,
    pub(super) anchor: Option<i64>,
}

/// Each account's balance at the end of `day`, by its id.
///
/// The known balance (anchor) plus what came after its day. Of that day itself only what was
/// typed later, or what the user said wasn't in it. Without a known balance: all rows.
pub(super) fn balances(c: &Connection, ws: &str, day: &str) -> rusqlite::Result<HashMap<i64, i64>> {
    c.prepare_cached(
        "SELECT id, COALESCE(anchor_minor, 0) + COALESCE(SUM(CASE
             WHEN anchor_date IS NULL OR ?2 >= anchor_date THEN
               CASE WHEN later OR (date <= ?2 AND (anchor_date IS NULL OR date > anchor_date)) THEN net ELSE 0 END
             WHEN date > ?2 AND date <= anchor_date AND NOT later THEN -net
             ELSE 0 END), 0)
         FROM (SELECT a.id, a.anchor_minor, a.anchor_date, t.transaction_date AS date,
                      CASE t.direction WHEN 'in' THEN t.amount_minor ELSE -t.amount_minor END AS net,
                      COALESCE(t.transaction_date = a.anchor_date AND (t.after_anchor
                               OR (t.source = 'manual' AND t.created_at >= a.anchor_at)), 0) AS later
               FROM fin_accounts a LEFT JOIN fin_ledger t ON t.account_id = a.id
               WHERE a.workspace = ?1)
         GROUP BY id",
    )?
    .query_map([ws, day], |r| Ok((r.get(0)?, r.get(1)?)))?
    .collect()
}

impl FinanceApp {
    /// The currency of an account, or the main one if the account is new.
    pub(super) fn account_currency(&self, data: &DataStore, name: &str) -> Result<String, String> {
        let ws = data.workspace().to_string();
        sql(data, |c| {
            c.query_row(
                "SELECT currency FROM fin_accounts WHERE workspace = ?1 AND name = ?2",
                params![ws, name],
                |r| r.get(0),
            )
            .optional()?
            .map_or_else(|| main_currency(c, &ws), Ok)
        })
    }

    /// `args.currency`, else the main currency.
    pub(super) fn currency_arg(&self, data: &DataStore, args: &Value) -> Result<String, String> {
        let ws = data.workspace().to_string();
        match text(args, "currency") {
            Some(c) => currency_code(c),
            None => sql(data, |c| main_currency(c, &ws)),
        }
    }

    /// The user's accounts with their current balances:
    /// `{ accounts: [{id, name, type, currency, opening_balance, balance}] }`. `combined`
    /// is the total in the main currency, if the user typed every rate it needs.
    pub(super) fn get_accounts(&self, data: &DataStore) -> Result<Value, String> {
        self.ensure_store(data)?;
        let ws = data.workspace().to_string();
        let (accounts, balances, main, rates, quality) = sql(data, |c| {
            Ok((
                load_accounts(c, &ws)?,
                balances(c, &ws, &today())?,
                main_currency(c, &ws)?,
                load_rates(c, &ws)?,
                quality(c, &ws, None)?,
            ))
        })?;
        let mut totals: Vec<(String, i64)> = Vec::new();
        for a in &accounts {
            let balance = balances[&a.id];
            match totals.iter_mut().find(|(c, _)| *c == a.currency) {
                Some((_, total)) => *total += balance,
                None => totals.push((a.currency.clone(), balance)),
            }
        }
        let combined = rates.combine(&totals, &main);
        let accounts: Vec<Value> = accounts
            .iter()
            .map(|a| {
                let dec = decimals(&a.currency);
                json!({
                    "id": a.id, "name": a.name, "type": a.kind, "currency": a.currency,
                    "opening_balance": to_major(a.anchor.unwrap_or(0), dec),
                    "balance": to_major(balances[&a.id], dec),
                })
            })
            .collect();
        let rates: Vec<Value> = rates
            .0
            .iter()
            .filter(|r| r.to == main)
            .map(|r| json!({ "from": r.from, "rate": r.rate_e8 as f64 / 1e8, "date": r.date }))
            .collect();
        Ok(
            json!({ "accounts": accounts, "main_currency": main, "rates": rates, "combined": combined, "quality": quality }),
        )
    }

    /// Save the user's rate: 1 `args.from` = `args.rate` of the main currency. No rate
    /// removes it.
    pub(super) fn do_save_rate(&self, data: &DataStore, args: Value) -> Result<Value, String> {
        self.ensure_store(data)?;
        let ws = data.workspace().to_string();
        let from = currency_code(text(&args, "from").unwrap_or(""))?;
        let main = sql(data, |c| main_currency(c, &ws))?;
        if from == main {
            return Err(format!("{main} is already the main currency"));
        }
        let rate_e8 = match args.get("rate") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_f64()
                    .map(|r| (r * 1e8).round())
                    .filter(|r| (1.0..1e15).contains(r))
                    .ok_or("the rate must be a number above 0")? as i64,
            ),
        };
        sql(data, |c| {
            let tx = c.unchecked_transaction()?;
            match rate_e8 {
                None => tx.execute(
                    "DELETE FROM fin_rates WHERE workspace = ?1 AND from_currency = ?2 AND to_currency = ?3",
                    params![ws, from, main],
                )?,
                Some(rate) => tx.execute(
                    "INSERT INTO fin_rates (workspace, from_currency, to_currency, rate_e8, rate_date) VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(workspace, from_currency, to_currency)
                     DO UPDATE SET rate_e8 = excluded.rate_e8, rate_date = excluded.rate_date",
                    params![ws, from, main, rate, today()],
                )?,
            };
            matching::recheck_transfers(&tx, &ws)?;
            tx.commit()
        })?;
        self.get_accounts(data)
    }

    /// Create an account, or change the one with `args.id`. Fields left out keep
    /// their stored value.
    pub(super) fn do_save_account(&self, data: &DataStore, args: Value) -> Result<Value, String> {
        self.ensure_store(data)?;
        let ws = data.workspace().to_string();
        let accounts = sql(data, |c| load_accounts(c, &ws))?;
        let existing = match args.get("id") {
            None | Some(Value::Null) => None,
            Some(id) => Some(
                accounts
                    .iter()
                    .find(|a| Some(a.id) == id.as_i64())
                    .ok_or_else(|| format!("no account with id {id}"))?,
            ),
        };
        let id = existing.map(|a| a.id);

        let name = text(&args, "name")
            .or(existing.map(|a| a.name.as_str()))
            .ok_or("an account needs a name")?;
        if accounts.iter().any(|a| a.name == name && Some(a.id) != id) {
            return Err(format!("an account named \"{name}\" already exists"));
        }
        let kind = normalize_account_type(
            text(&args, "type")
                .or(existing.map(|a| a.kind.as_str()))
                .unwrap_or("cash"),
        );
        let currency = match (text(&args, "currency"), existing) {
            (Some(c), _) => currency_code(c)?,
            (None, Some(a)) => a.currency.clone(),
            (None, None) => self.currency_arg(data, &args)?,
        };
        let changes_currency = existing.is_some_and(|a| a.currency != currency);
        if let Some(id) = id.filter(|_| changes_currency) {
            if sql(data, |c| account_in_use(c, id))? {
                return Err(
                    "the currency can't change: this account has transactions, statements or goals"
                        .to_string(),
                );
            }
        }
        let opening = match (args.get("opening_balance"), existing) {
            (Some(v), _) if !v.is_null() => Some(amount_from_json(v, decimals(&currency))?),
            (_, Some(a)) if a.anchor.is_some() && changes_currency => {
                return Err("give the opening balance in the new currency".to_string())
            }
            _ => None,
        };

        // The opening balance of old, before every payment, until the typed balance of a day comes.
        let since = opening.map(|_| "1970-01-01");
        sql(data, |c| {
            match id {
            Some(id) => c.execute(
                "UPDATE fin_accounts SET name = ?1, type = ?2, currency = ?3, anchor_minor = COALESCE(?4, anchor_minor),
                        anchor_date = COALESCE(?5, anchor_date), anchor_statement_id = CASE WHEN ?4 IS NULL THEN anchor_statement_id END
                 WHERE id = ?6",
                params![name, kind, currency, opening, since, id],
            ),
            None => c.execute(
                "INSERT INTO fin_accounts (workspace, name, type, currency, anchor_minor, anchor_date)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![ws, name, kind, currency, opening, since],
            ),
        }
        })?;
        self.get_accounts(data)
    }

    /// Delete an account that has no transactions, transfers, statements or goals.
    pub(super) fn do_delete_account(&self, data: &DataStore, args: Value) -> Result<Value, String> {
        self.ensure_store(data)?;
        let id = id_arg(&args)?;
        let ws = data.workspace().to_string();
        if sql(data, |c| account_in_use(c, id))? {
            return Err(
                "this account has transactions, statements or goals, so it can't be deleted"
                    .to_string(),
            );
        }
        let n = sql(data, |c| {
            c.execute(
                "DELETE FROM fin_accounts WHERE id = ?1 AND workspace = ?2",
                params![id, ws],
            )
        })?;
        if n == 0 {
            return Err(format!("no account with id {id}"));
        }
        self.get_accounts(data)
    }
}

/// Map an arbitrary stored account-type string onto the CHECK-allowed set
/// (`checking|savings|credit|cash|investment`). `card` is accepted as a legacy
/// alias for `credit`. Anything unrecognized → `cash`, matching the JSON era's
/// lenient default. This set is the single source of truth — it must match the
/// `fin_accounts.type` CHECK in schema.rs and the
/// AccountsTab dropdown.
pub(super) fn normalize_account_type(t: &str) -> &'static str {
    match t.to_lowercase().as_str() {
        "checking" => "checking",
        "savings" => "savings",
        "credit" | "card" => "credit",
        "investment" => "investment",
        _ => "cash",
    }
}

/// Resolve an account id by name for this workspace, creating it (default type
/// `cash`) if missing — mirrors the JSON era where any referenced account name was
/// valid. The seeded default account is "Cash".
pub(super) fn ensure_account_id(conn: &Connection, ws: &str, name: &str) -> rusqlite::Result<i64> {
    let name = if name.is_empty() {
        DEFAULT_ACCOUNT
    } else {
        name
    };
    if let Some(id) = conn
        .query_row(
            "SELECT id FROM fin_accounts WHERE workspace = ?1 AND name = ?2",
            params![ws, name],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
    {
        return Ok(id);
    }
    let typ = if name == DEFAULT_ACCOUNT {
        "cash"
    } else {
        "checking"
    };
    conn.execute(
        "INSERT INTO fin_accounts (workspace, name, type, currency) VALUES (?1, ?2, ?3, ?4)",
        params![ws, name, typ, main_currency(conn, ws)?],
    )?;
    Ok(conn.last_insert_rowid())
}

pub(super) fn load_accounts(conn: &Connection, ws: &str) -> rusqlite::Result<Vec<Account>> {
    conn.prepare(
        "SELECT id, name, type, currency, anchor_minor FROM fin_accounts WHERE workspace = ?1 ORDER BY id",
    )?
    .query_map(params![ws], |r| {
        Ok(Account {
            id: r.get(0)?,
            name: r.get(1)?,
            kind: r.get(2)?,
            currency: r.get(3)?,
            anchor: r.get(4)?,
        })
    })?
    .collect()
}

pub(super) fn account_in_use(conn: &Connection, id: i64) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM fin_transactions WHERE account_id = ?1)
             OR EXISTS(SELECT 1 FROM fin_goals WHERE account_id = ?1)
             OR EXISTS(SELECT 1 FROM fin_statements WHERE account_id = ?1)",
        params![id],
        |r| r.get(0),
    )
}

/// The currencies the user's accounts use, oldest account first.
pub(super) fn account_currencies(conn: &Connection, ws: &str) -> rusqlite::Result<Vec<String>> {
    conn.prepare(
        "SELECT currency FROM fin_accounts WHERE workspace = ?1 GROUP BY currency ORDER BY MIN(id)",
    )?
    .query_map(params![ws], |r| r.get(0))?
    .collect()
}

/// The currency to use when none is named: the profile's, unless no account uses
/// it; else the first account's.
pub(super) fn main_currency(conn: &Connection, ws: &str) -> rusqlite::Result<String> {
    let used = account_currencies(conn, ws)?;
    let profile: Option<String> = conn
        .query_row(
            "SELECT currency FROM fin_profile WHERE workspace = ?1",
            params![ws],
            |r| r.get(0),
        )
        .optional()?;
    Ok(profile
        .filter(|p| used.is_empty() || used.contains(p))
        .or(used.into_iter().next())
        .unwrap_or_else(|| FALLBACK_CURRENCY.to_string()))
}

pub(super) fn load_rates(conn: &Connection, ws: &str) -> rusqlite::Result<Rates> {
    conn.prepare("SELECT from_currency, to_currency, rate_e8, rate_date FROM fin_rates WHERE workspace = ?1 ORDER BY from_currency")?
        .query_map(params![ws], |r| {
            Ok(Rate { from: r.get(0)?, to: r.get(1)?, rate_e8: r.get(2)?, date: r.get(3)? })
        })?
        .collect::<rusqlite::Result<_>>()
        .map(Rates)
}
