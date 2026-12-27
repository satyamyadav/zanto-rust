//! Transactions and transfers: add, change, delete, list.

use super::*;

impl FinanceApp {
    pub(super) fn do_add_transaction(
        &self,
        data: &DataStore,
        args: Value,
    ) -> Result<Value, String> {
        self.ensure_store(data)?;
        // Which of the user's own accounts this belongs to. Defaults to Cash.
        let account = text(&args, "account")
            .unwrap_or(DEFAULT_ACCOUNT)
            .to_string();
        let currency = self.account_currency(data, &account)?;
        let merchant = text(&args, "merchant").unwrap_or("").to_string();
        let mut t = Txn {
            id: 0,
            kind: txn_kind(args.get("type")),
            amount: positive_amount(&args, "amount", &currency)?,
            // Keep a requested category only if it's known; else try merchant rules;
            // else "uncategorized" (review queue).
            category: self.resolve_category(data, &merchant, text(&args, "category")),
            date: date_or_today(&args)?,
            note: text(&args, "note").unwrap_or("").to_string(),
            source: "manual".to_string(),
            to: None,
            currency,
            merchant,
            account,
        };

        let ws = data.workspace().to_string();
        t.id = sql(data, |c| {
            let tx = c.unchecked_transaction()?;
            let account_id = ensure_account_id(&tx, &ws, &t.account)?;
            let id = insert_txn(&tx, &ws, account_id, &t, None)?;
            matching::recheck(&tx, &ws, id)?;
            tx.commit()?;
            Ok(id)
        })?;
        Ok(json!({ "status": "added", "id": t.id, "record": self.stored(data, t.id)?.to_json() }))
    }

    /// One transaction (not a transfer) as it is stored.
    pub(super) fn stored(&self, data: &DataStore, id: i64) -> Result<Txn, String> {
        let ws = data.workspace().to_string();
        sql(data, |c| load_txns(c, &ws, Some(id)))?
            .pop()
            .ok_or_else(|| format!("no transaction with id {id}"))
    }

    /// Edit a transaction by id. Only the provided fields are changed.
    pub(super) fn do_update_transaction(
        &self,
        data: &DataStore,
        args: Value,
    ) -> Result<Value, String> {
        self.ensure_store(data)?;
        let id = id_arg(&args)?;
        let ws = data.workspace().to_string();
        let mut t = self.stored(data, id)?;

        if args.get("type").is_some() {
            t.kind = txn_kind(args.get("type"));
        }
        if args.get("amount").is_some() {
            t.amount = positive_amount(&args, "amount", &t.currency)?;
        }
        if let Some(date) = args.get("date").and_then(|v| v.as_str()) {
            t.date = valid_date(date)?;
        }
        let given = |key: &str| args.get(key).and_then(|v| v.as_str()).map(str::to_string);
        t.merchant = given("merchant").unwrap_or(t.merchant);
        t.note = given("note").unwrap_or(t.note);
        // Edits go through the same category enforcement as adds.
        if args.get("category").is_some() || args.get("merchant").is_some() {
            let requested = given("category").unwrap_or(t.category);
            t.category = self.resolve_category(data, &t.merchant, Some(&requested));
        }

        sql(data, |c| {
            let tx = c.unchecked_transaction()?;
            let category_id = category_id_for(&tx, &ws, &t.category)?;
            tx.execute(
                "UPDATE fin_transactions SET direction=?1, amount_minor=?2, merchant=?3,
                   notes=?4, transaction_date=?5, category_id=?6 WHERE id=?7 AND workspace=?8",
                params![
                    direction(t.kind),
                    t.amount,
                    t.merchant,
                    t.note,
                    t.date,
                    category_id,
                    id,
                    ws
                ],
            )?;
            if ["type", "amount", "date"]
                .iter()
                .any(|key| args.get(key).is_some())
            {
                matching::recheck(&tx, &ws, id)?;
            }
            tx.commit()
        })?;
        Ok(json!({ "status": "updated", "id": id, "record": self.stored(data, id)?.to_json() }))
    }

    /// Delete a transaction by id. Idempotent at the store layer.
    pub(super) fn do_delete_transaction(
        &self,
        data: &DataStore,
        args: Value,
    ) -> Result<Value, String> {
        self.ensure_store(data)?;
        let id = args
            .get("id")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| "delete_transaction requires an integer `id`".to_string())?;
        let ws = data.workspace().to_string();
        data.with_conn(|c| {
            c.execute(
                "DELETE FROM fin_transactions WHERE id = ?1 AND workspace = ?2 AND transfer_id IS NULL",
                params![id, ws],
            )?;
            Ok(())
        })
        .map_err(|e| e.to_string())?;
        Ok(json!({ "status": "deleted", "id": id }))
    }

    pub(super) fn compute_transactions(
        &self,
        data: &DataStore,
        args: Value,
    ) -> Result<Value, String> {
        let category = args.get("category").and_then(|v| v.as_str());
        let month = args.get("month").and_then(|v| v.as_str());
        let txns = self.load_all(data)?;
        // `statement`: only what this imported file contains.
        let of_statement: Option<HashSet<(bool, i64)>> =
            match args.get("statement").and_then(|v| v.as_i64()) {
                None => None,
                Some(id) => Some(sql(data, |c| {
                    c.prepare(
                        "SELECT t.transfer_id IS NOT NULL, COALESCE(t.transfer_id, t.id)
                     FROM fin_statement_rows r JOIN fin_transactions t ON t.id = r.transaction_id
                     WHERE r.statement_id = ?1 AND t.workspace = ?2",
                    )?
                    .query_map(params![id, data.workspace()], |r| {
                        Ok((r.get(0)?, r.get(1)?))
                    })?
                    .collect()
                })?),
            };
        let rows: Vec<Value> = txns
            .iter()
            .filter(|t| {
                of_statement
                    .as_ref()
                    .is_none_or(|ids| ids.contains(&(t.kind == TxnKind::Transfer, t.id)))
            })
            .filter(|t| category.is_none_or(|c| t.category == c))
            .filter(|t| month.is_none_or(|m| t.date.contains(m)))
            .map(|t| {
                let mut row = t.to_json();
                // Transfer ids come from their own table and can equal a transaction's
                // id. As text they can never reach update/delete_transaction.
                row["id"] = match t.kind {
                    TxnKind::Transfer => json!(format!("tr:{}", t.id)),
                    _ => json!(t.id),
                };
                row
            })
            .collect();
        Ok(json!({ "rows": rows }))
    }

    /// Every transaction and transfer of this workspace, in all currencies.
    pub(super) fn load_all(&self, data: &DataStore) -> Result<Vec<Txn>, String> {
        self.ensure_store(data)?;
        let ws = data.workspace().to_string();
        sql(data, |c| {
            let mut txns = load_txns(c, &ws, None)?;
            txns.extend(load_transfers(c, &ws)?);
            Ok(txns)
        })
    }

    pub(super) fn agent_categorize(&self, data: &DataStore, args: Value) -> Result<Value, String> {
        let ids: Vec<i64> = args
            .get("ids")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|v| v.as_i64()).collect())
            .unwrap_or_default();
        let category = args
            .get("category")
            .and_then(|v| v.as_str())
            .ok_or("category is required")?
            .to_string();
        let mut updated = 0u64;
        let mut resolved = 0u64; // rows that actually landed in the requested category
        for id in ids {
            if let Ok(res) =
                self.do_update_transaction(data, json!({ "id": id, "category": category }))
            {
                updated += 1;
                let landed = res
                    .get("record")
                    .and_then(|r| r.get("category"))
                    .and_then(|v| v.as_str());
                if landed.is_some_and(|c| c.eq_ignore_ascii_case(&category)) {
                    resolved += 1;
                }
            }
        }
        // `updated` = rows touched; `resolved` = rows that actually landed in
        // `category`. They differ when the category isn't a known one and no
        // rule matches, so the row falls back to "uncategorized" — report that
        // honestly rather than claiming success.
        Ok(json!({ "updated": resolved, "touched": updated, "category": category }))
    }

    /// Record a transfer between two of the user's accounts: one transaction out,
    /// one in, linked. Neutral to income/expense. Between currencies, `to_amount` is
    /// what arrived.
    pub(super) fn do_add_transfer(&self, data: &DataStore, args: Value) -> Result<Value, String> {
        self.ensure_store(data)?;
        let from = text(&args, "from_account")
            .unwrap_or(DEFAULT_ACCOUNT)
            .to_string();
        let to = text(&args, "to_account").unwrap_or("").to_string();
        if to.is_empty() || from == to {
            return Err("a transfer needs distinct from/to accounts".to_string());
        }
        let currency = self.account_currency(data, &from)?;
        let to_currency = self.account_currency(data, &to)?;
        let amount = positive_amount(&args, "amount", &currency)?;
        let to_amount = match args.get("to_amount") {
            None | Some(Value::Null) if to_currency != currency => {
                return Err(format!("the accounts have different currencies: give `to_amount`, what arrived in {to_currency}"))
            }
            None | Some(Value::Null) => amount,
            Some(_) => positive_amount(&args, "to_amount", &to_currency)?,
        };
        if to_currency == currency && to_amount != amount {
            return Err(
                "both amounts must be equal in one currency; record a fee as its own expense"
                    .to_string(),
            );
        }
        let date = date_or_today(&args)?;
        let mut t = Txn {
            id: 0,
            kind: TxnKind::Transfer,
            amount,
            currency,
            category: "transfer".to_string(),
            to: Some(Arrival {
                account: to,
                amount: to_amount,
                currency: to_currency,
                date: date.clone(),
            }),
            date,
            merchant: String::new(),
            note: text(&args, "note").unwrap_or("").to_string(),
            account: from,
            source: "manual".to_string(),
        };

        let ws = data.workspace().to_string();
        t.id = sql(data, |c| {
            let tx = c.unchecked_transaction()?;
            let from_id = ensure_account_id(&tx, &ws, &t.account)?;
            let to_id = ensure_account_id(&tx, &ws, &t.to.as_ref().unwrap().account)?;
            tx.execute(
                "INSERT INTO fin_transfers (workspace, transfer_date) VALUES (?1, ?2)",
                params![ws, t.date],
            )?;
            let id = tx.last_insert_rowid();
            for (account_id, kind, amount) in [
                (from_id, TxnKind::Expense, amount),
                (to_id, TxnKind::Income, to_amount),
            ] {
                let side = Txn {
                    kind,
                    amount,
                    category: String::new(),
                    ..t.clone()
                };
                let side = insert_txn(&tx, &ws, account_id, &side, Some(id))?;
                matching::recheck(&tx, &ws, side)?;
            }
            tx.commit()?;
            Ok(id)
        })?;
        Ok(json!({ "status": "added", "id": t.id, "record": t.to_json() }))
    }
}

/// Regular transactions (no transfers) of a workspace, or just the one with `id`.
pub(super) fn load_txns(
    conn: &Connection,
    ws: &str,
    id: Option<i64>,
) -> rusqlite::Result<Vec<Txn>> {
    conn.prepare(
        "SELECT t.id, t.direction, t.amount_minor, acc.currency,
                COALESCE(cat.name, 'uncategorized'), t.transaction_date, t.merchant, t.notes,
                acc.name, t.source, acc.type
         FROM fin_transactions t
         JOIN fin_accounts acc ON acc.id = t.account_id
         LEFT JOIN fin_categories cat ON cat.id = t.category_id
         WHERE t.workspace = ?1 AND t.transfer_id IS NULL AND (?2 IS NULL OR t.id = ?2)
         ORDER BY t.id",
    )?
    .query_map(params![ws, id], |r| {
        Ok(Txn {
            id: r.get(0)?,
            kind: TxnKind::of(
                r.get::<_, String>(1)? == "in",
                &r.get::<_, String>(10)?,
                &r.get::<_, String>(6)?,
            ),
            amount: r.get(2)?,
            currency: r.get(3)?,
            category: r.get(4)?,
            date: r.get(5)?,
            merchant: r.get(6)?,
            note: r.get(7)?,
            account: r.get(8)?,
            to: None,
            source: r.get(9)?,
        })
    })?
    .collect()
}

/// Transfers of a workspace, each pair of linked rows as one item.
pub(super) fn load_transfers(conn: &Connection, ws: &str) -> rusqlite::Result<Vec<Txn>> {
    conn.prepare(
        "SELECT tr.id, o.amount_minor, fa.currency, tr.transfer_date, o.notes, fa.name, ta.name, o.source,
                i.amount_minor, ta.currency, i.transaction_date
         FROM fin_transfers tr
         JOIN fin_transactions o ON o.transfer_id = tr.id AND o.direction = 'out'
         JOIN fin_transactions i ON i.transfer_id = tr.id AND i.direction = 'in'
         JOIN fin_accounts fa ON fa.id = o.account_id
         JOIN fin_accounts ta ON ta.id = i.account_id
         WHERE tr.workspace = ?1
         ORDER BY tr.id",
    )?
    .query_map(params![ws], |r| {
        Ok(Txn {
            id: r.get(0)?,
            kind: TxnKind::Transfer,
            amount: r.get(1)?,
            currency: r.get(2)?,
            category: "transfer".to_string(),
            date: r.get(3)?,
            merchant: String::new(),
            note: r.get(4)?,
            account: r.get(5)?,
            to: Some(Arrival { account: r.get(6)?, amount: r.get(8)?, currency: r.get(9)?, date: r.get(10)? }),
            source: r.get(7)?,
        })
    })?
    .collect()
}

/// How a transaction is stored: money `in` or `out` of its account.
pub(super) fn direction(kind: TxnKind) -> &'static str {
    if kind == TxnKind::Expense {
        "out"
    } else {
        "in"
    }
}

pub(super) fn insert_txn(
    conn: &Connection,
    ws: &str,
    account_id: i64,
    t: &Txn,
    transfer_id: Option<i64>,
) -> rusqlite::Result<i64> {
    let category_id = category_id_for(conn, ws, &t.category)?;
    conn.prepare_cached(
        "INSERT INTO fin_transactions
           (workspace, account_id, category_id, transfer_id, amount_minor, direction,
            merchant, notes, transaction_date, source, created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
    )?
    .execute(params![
        ws,
        account_id,
        category_id,
        transfer_id,
        t.amount,
        direction(t.kind),
        t.merchant,
        t.note,
        t.date,
        t.source,
        unix_now_pub() as i64
    ])?;
    Ok(conn.last_insert_rowid())
}

pub(super) fn txn_kind(v: Option<&Value>) -> TxnKind {
    match v.and_then(|v| v.as_str()) {
        Some("income") => TxnKind::Income,
        _ => TxnKind::Expense,
    }
}

/// A transaction in a few words, for a question or a label.
pub(super) fn short(t: &Txn) -> String {
    let name = if t.merchant.is_empty() {
        "a transaction"
    } else {
        &t.merchant
    };
    format!(
        "{name}, {} {}, {}",
        to_major(t.amount, decimals(&t.currency)),
        t.currency,
        t.date
    )
}
