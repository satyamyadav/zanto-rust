//! Payments and transfers: find, add, change, delete.

use super::*;
use serde::Deserialize;
use zanto_core::rusqlite::{params_from_iter, types::Value as SqlValue, Row};

/// Money in on a card (`t`) is a bill payment, not a refund.
// shortcut: known by English words until the payment is linked to the bank's side, or the user
// gives it a category; add words if another language needs it.
pub(super) const CARD_PAYMENT: &str = "((t.merchant LIKE '%payment%' OR t.merchant LIKE '%pymt%'
    OR t.merchant LIKE '%autopay%' OR t.merchant LIKE '%auto pay%') AND NOT (t.merchant LIKE '%refund%'
    OR t.merchant LIKE '%reversal%' OR t.merchant LIKE '%returned%'))";

/// Every payment with its account, its category and what it counts as. All lists and totals
/// read this, so they always agree.
fn payments() -> String {
    format!(
        "(SELECT t.id, t.workspace, t.transaction_date AS date, t.merchant AS name, t.notes AS note,
                 t.amount_minor AS amount, t.direction, t.account_id, a.name AS account, a.currency,
                 t.category_id, cat.name AS category, t.category_by, t.excluded,
                 t.edited_at IS NOT NULL AS edited, t.source, t.transfer_id,
                 CASE WHEN t.transfer_id IS NOT NULL OR t.excluded = 'transfer' THEN 'transfer'
                      WHEN t.direction = 'out' THEN 'expense'
                      WHEN a.type != 'credit' THEN CASE cat.type WHEN 'expense' THEN 'refund' ELSE 'income' END
                      WHEN {CARD_PAYMENT} AND (cat.id IS NULL OR t.category_by IS NOT 'user') THEN 'payment'
                      WHEN cat.type = 'income' THEN 'income'
                      ELSE 'refund' END AS kind
          FROM fin_ledger t JOIN fin_accounts a ON a.id = t.account_id
          LEFT JOIN fin_categories cat ON cat.id = t.category_id)"
    )
}

/// A condition on `payments()`: without the rows of a deposit or investment. They are only
/// the other side of a transfer, so month numbers and shops don't see them.
pub(super) const NOT_ON_DEPOSIT: &str =
    "AND account_id NOT IN (SELECT id FROM fin_accounts WHERE type = 'investment')";

/// How much a payment adds to the spending: refunds lower it.
pub(super) const SPENT: &str = "SUM(CASE direction WHEN 'out' THEN amount ELSE -amount END)";

/// `TxFilter` in `ipc.ts`.
#[derive(Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub(super) struct Filter {
    pub(super) text: Option<String>,
    pub(super) from: Option<String>,
    pub(super) to: Option<String>,
    pub(super) account_ids: Option<Vec<i64>>,
    pub(super) categories: Option<Vec<Option<String>>>,
    pub(super) kind: Option<String>,
    pub(super) min: Option<f64>,
    pub(super) max: Option<f64>,
    pub(super) statement_id: Option<i64>,
    pub(super) excluded: Option<bool>,
    pub(super) currency: Option<String>,
    pub(super) counts: Option<String>,
}

/// The payments that a filter finds: a condition on `payments()`, with its values.
pub(super) struct Found {
    condition: String,
    values: Vec<SqlValue>,
}

impl Found {
    pub(super) fn by_ids(ws: &str, ids: &[i64]) -> Self {
        Self {
            condition: "workspace = ? AND id IN (SELECT value FROM json_each(?))".into(),
            values: vec![ws.to_string().into(), json!(ids).to_string().into()],
        }
    }

    pub(super) fn new(c: &Connection, ws: &str, f: &Filter) -> Res<Self> {
        let mut found = Self {
            condition: "workspace = ?".into(),
            values: vec![ws.to_string().into()],
        };
        let mut and = |condition: &str, value: Option<SqlValue>| {
            found.condition += &format!(" AND {condition}");
            found.values.extend(value);
        };
        if let Some(from) = &f.from {
            and("date >= ?", Some(valid_date(from)?.into()));
        }
        if let Some(to) = &f.to {
            and("date <= ?", Some(valid_date(to)?.into()));
        }
        if let Some(ids) = &f.account_ids {
            and(
                "account_id IN (SELECT value FROM json_each(?))",
                Some(json!(ids).to_string().into()),
            );
        }
        if let Some(names) = &f.categories {
            let none = if names.contains(&None) {
                "category IS NULL"
            } else {
                "0"
            };
            and(
                &format!("({none} OR category IN (SELECT value FROM json_each(?)))"),
                Some(json!(names).to_string().into()),
            );
        }
        match f.kind.as_deref() {
            None => {}
            Some("transfer") => and("kind = 'transfer'", None),
            Some(d @ ("in" | "out")) => and(
                "kind != 'transfer' AND direction = ?",
                Some(d.to_string().into()),
            ),
            Some(other) => return Err(format!("unknown kind: {other}").into()),
        }
        if let Some(id) = f.statement_id {
            and(
                "id IN (SELECT transaction_id FROM fin_statement_rows WHERE statement_id = ?)",
                Some(id.into()),
            );
        }
        match f.excluded {
            None => {}
            Some(true) => and("excluded IS NOT NULL", None),
            Some(false) => and("excluded IS NULL", None),
        }
        if let Some(currency) = &f.currency {
            and("currency = ?", Some(currency.clone().into()));
        }
        match f.counts.as_deref() {
            None => {}
            Some("income") => and("excluded IS NULL AND kind = 'income'", None),
            Some("spending") => and("excluded IS NULL AND kind IN ('expense','refund')", None),
            Some("both") => and(
                "excluded IS NULL AND kind IN ('income','expense','refund')",
                None,
            ),
            Some(other) => return Err(format!("unknown counts: {other}").into()),
        }

        // SQLite doesn't know the shop, nor lower case beyond ASCII, nor a currency's decimals.
        let wanted = f.text.as_deref().unwrap_or("").trim().to_lowercase();
        if !wanted.is_empty() || f.min.is_some() || f.max.is_some() {
            let digits = !wanted.contains(char::is_alphabetic);
            // "1.234" can be meant both ways. The sign doesn't matter.
            let typed = |dec: u32| -> Vec<i64> {
                let read = |separator| parse_amount(&wanted, dec, separator).ok().map(i64::abs);
                ['.', ','].into_iter().filter_map(read).collect()
            };
            let mut amounts: HashMap<String, Vec<i64>> = HashMap::new();
            let ids = found.read(c, "id, name, note, amount, currency", "", |r| {
                let (id, name, note): (i64, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
                let (amount, currency): (i64, String) = (r.get(3)?, r.get(4)?);
                let dec = decimals(&currency);
                let is_text = named(&name, &wanted)
                    || note.to_lowercase().contains(&wanted)
                    || digits
                        && amounts
                            .entry(currency)
                            .or_insert_with(|| typed(dec))
                            .contains(&amount);
                let shown = to_major(amount, dec);
                let fits = is_text
                    && f.min.is_none_or(|min| shown >= min)
                    && f.max.is_none_or(|max| shown <= max);
                Ok(fits.then_some(id))
            })?;
            let ids: Vec<i64> = ids.into_iter().flatten().collect();
            return Ok(Self::by_ids(ws, &ids));
        }
        Ok(found)
    }

    /// `columns` of `payments()`; `rest` can group and sort.
    pub(super) fn read<T>(
        &self,
        c: &Connection,
        columns: &str,
        rest: &str,
        f: impl FnMut(&Row) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<Vec<T>> {
        c.prepare_cached(&format!(
            "SELECT {columns} FROM {} WHERE {} {rest}",
            payments(),
            self.condition
        ))?
        .query_map(params_from_iter(&self.values), f)?
        .collect()
    }

    /// The number of payments, and per currency what came in and went out.
    fn sums(&self, c: &Connection, ws: &str) -> rusqlite::Result<(i64, Vec<Value>)> {
        let mut sums = self.read(
            c,
            "currency, COUNT(*), SUM(CASE direction WHEN 'in' THEN amount ELSE 0 END),
             SUM(CASE direction WHEN 'out' THEN amount ELSE 0 END)",
            "GROUP BY currency",
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get(2)?,
                    r.get(3)?,
                ))
            },
        )?;
        let order = currencies(c, ws)?;
        sums.sort_by_key(|s| order.iter().position(|o| *o == s.0));
        let total = sums.iter().map(|s| s.1).sum();
        let sums = sums
            .iter()
            .map(|(currency, _, i, o)| sum_json(currency, *i, *o));
        Ok((total, sums.collect()))
    }

    /// As `Tx` in `ipc.ts`, the newest first. `limit` -1: all.
    pub(super) fn to_json(
        &self,
        c: &Connection,
        offset: i64,
        limit: i64,
    ) -> rusqlite::Result<Vec<Value>> {
        let mut read = c.prepare_cached(&format!(
            "SELECT p.id, p.date, p.name, p.note, p.amount, p.currency, p.direction, p.kind, p.account_id, p.account,
                    p.category, p.category_by, p.excluded, p.edited, p.source,
                    s.id, s.file_name, r.page, r.line, r.raw_json, o.id, oa.name, o.amount_minor, oa.currency
             FROM (SELECT * FROM {} WHERE {} ORDER BY date DESC, id DESC LIMIT ? OFFSET ?) p
             LEFT JOIN fin_statement_rows r ON r.id = (SELECT MIN(id) FROM fin_statement_rows WHERE transaction_id = p.id)
             LEFT JOIN fin_statements s ON s.id = r.statement_id
             LEFT JOIN fin_ledger o ON o.transfer_id = p.transfer_id AND o.id != p.id
             LEFT JOIN fin_accounts oa ON oa.id = o.account_id
             ORDER BY p.date DESC, p.id DESC",
            payments(),
            self.condition
        ))?;
        let part = [SqlValue::from(limit), SqlValue::from(offset)];
        let rows = read.query_map(params_from_iter(self.values.iter().chain(&part)), |r| {
            let (name, currency): (String, String) = (r.get(2)?, r.get(5)?);
            let mut out = json!({
                "id": r.get::<_, i64>(0)?, "date": r.get::<_, String>(1)?, "shop": shop(&name), "name": name,
                "note": r.get::<_, String>(3)?, "amount": to_major(r.get(4)?, decimals(&currency)), "currency": currency,
                "direction": r.get::<_, String>(6)?, "kind": r.get::<_, String>(7)?,
                "accountId": r.get::<_, i64>(8)?, "account": r.get::<_, String>(9)?,
                "category": r.get::<_, Option<String>>(10)?, "categoryBy": r.get::<_, Option<String>>(11)?,
                "excluded": r.get::<_, Option<String>>(12)?, "edited": r.get::<_, bool>(13)?,
                "source": r.get::<_, String>(14)?,
            });
            if let Some(id) = r.get::<_, Option<i64>>(15)? {
                let cells: Vec<String> = r
                    .get::<_, Option<String>>(19)?
                    .and_then(|raw| serde_json::from_str(&raw).ok())
                    .unwrap_or_default();
                let cells: Vec<&str> = cells.iter().map(|c| c.trim()).filter(|c| !c.is_empty()).collect();
                out["statement"] = json!({
                    "id": id, "file": r.get::<_, String>(16)?, "page": r.get::<_, i64>(17)?,
                    "line": r.get::<_, i64>(18)?, "text": cells.join(" "),
                });
            }
            if let Some(id) = r.get::<_, Option<i64>>(20)? {
                let currency: String = r.get(23)?;
                out["transfer"] = json!({
                    "otherId": id, "otherAccount": r.get::<_, String>(21)?,
                    "otherAmount": to_major(r.get(22)?, decimals(&currency)), "otherCurrency": currency,
                });
            }
            Ok(out)
        })?;
        rows.collect()
    }
}

/// `Sum` in `ipc.ts`.
pub(super) fn sum_json(currency: &str, money_in: i64, money_out: i64) -> Value {
    let dec = decimals(currency);
    json!({ "currency": currency, "in": to_major(money_in, dec), "out": to_major(money_out, dec) })
}

pub(super) fn filter_arg(args: &Value) -> Res<Filter> {
    serde_json::from_value(args["filter"].clone())
        .map_err(|e| format!("a filter can't be read: {e}").into())
}

pub(super) fn transactions(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let part = |key: &str| {
        args[key]
            .as_i64()
            .filter(|n| *n >= 0)
            .ok_or_else(|| format!("`{key}` must be a number"))
    };
    let found = Found::new(c, ws, &filter_arg(args)?)?;
    let (total, sums) = found.sums(c, ws)?;
    Ok(json!({
        "rows": found.to_json(c, part("offset")?, part("limit")?)?, "total": total, "sums": sums,
        "quality": quality(c, ws, None)?,
    }))
}

// ---- one payment ----

/// A payment to store.
pub(super) struct NewTxn<'a> {
    pub(super) account_id: i64,
    pub(super) direction: &'a str,
    pub(super) name: &'a str,
    pub(super) note: &'a str,
    pub(super) amount: i64,
    pub(super) date: &'a str,
    /// Its id, and who chose it.
    pub(super) category: Option<(i64, &'static str)>,
    pub(super) source: &'static str,
}

pub(super) fn insert_txn(c: &Connection, ws: &str, t: &NewTxn) -> rusqlite::Result<i64> {
    c.prepare_cached(
        "INSERT INTO fin_transactions (workspace, account_id, category_id, category_by, amount_minor, direction,
                                       merchant, notes, transaction_date, source, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
    )?
    .execute(params![
        ws,
        t.account_id,
        t.category.map(|c| c.0),
        t.category.map(|c| c.1),
        t.amount,
        t.direction,
        t.name,
        t.note,
        t.date,
        t.source,
        unix_now() as i64
    ])?;
    Ok(c.last_insert_rowid())
}

/// Store a typed payment. If the account's balance was typed for the same day, before this,
/// it isn't in it yet. Returns the id, and if the balance stays as it is.
fn type_in(
    c: &Connection,
    ws: &str,
    t: &NewTxn,
    account: &Account,
) -> rusqlite::Result<(i64, bool)> {
    let id = insert_txn(c, ws, t)?;
    let known = account.anchor_date.as_deref();
    let after = known == Some(t.date) && account.anchor_at.is_some();
    if after {
        c.execute(
            "UPDATE fin_transactions SET after_anchor = 1 WHERE id = ?1",
            [id],
        )?;
    }
    Ok((id, !after && known.is_some_and(|day| t.date <= day)))
}

/// What the actions need to know of a stored payment.
pub(super) struct Payment {
    pub(super) id: i64,
    pub(super) name: String,
    pub(super) date: String,
    pub(super) amount: i64,
    pub(super) currency: String,
    pub(super) direction: String,
    pub(super) kind: String,
    pub(super) account_id: i64,
    pub(super) transfer_id: Option<i64>,
}

/// Those that still exist, the newest first.
pub(super) fn by_ids(c: &Connection, ws: &str, ids: &[i64]) -> rusqlite::Result<Vec<Payment>> {
    Found::by_ids(ws, ids).read(
        c,
        "id, name, date, amount, currency, direction, kind, account_id, transfer_id",
        "ORDER BY date DESC, id DESC",
        |r| {
            Ok(Payment {
                id: r.get(0)?,
                name: r.get(1)?,
                date: r.get(2)?,
                amount: r.get(3)?,
                currency: r.get(4)?,
                direction: r.get(5)?,
                kind: r.get(6)?,
                account_id: r.get(7)?,
                transfer_id: r.get(8)?,
            })
        },
    )
}

pub(super) fn payment(c: &Connection, ws: &str, id: i64) -> Res<Payment> {
    let found = by_ids(c, ws, &[id])?.pop();
    found.ok_or_else(|| missing("payment", id))
}

fn direction_arg(args: &Value) -> Res<Option<&str>> {
    match text(args, "direction") {
        Some(d) if !matches!(d, "in" | "out") => {
            Err(format!("\"{d}\" is not \"in\" or \"out\".").into())
        }
        d => Ok(d),
    }
}

pub(super) fn add(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let account = account(
        c,
        ws,
        args["accountId"].as_i64().ok_or("Choose an account.")?,
    )?;
    takes_payments(&account)?;
    let name = text(args, "name").unwrap_or("");
    let category = match text(args, "category") {
        Some(name) => Some((category_id(c, ws, name)?, "user")),
        None => by_rule(&load_rules(c, ws)?, name),
    };
    let new = NewTxn {
        account_id: account.id,
        direction: direction_arg(args)?.ok_or("Say if this is money in or out.")?,
        name,
        note: text(args, "note").unwrap_or(""),
        amount: positive_amount(args, "amount", &account.currency)?,
        date: &valid_date(text(args, "date").unwrap_or(""))?,
        category,
        source: "manual",
    };
    let (id, before_balance) = type_in(c, ws, &new, &account)?;
    matching::recheck(c, ws, id)?;
    Ok(json!({ "id": id, "beforeBalance": before_balance }))
}

pub(super) fn update(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let old = payment(c, ws, id_arg(args)?)?;
    let set = &args["set"];
    let given = |key: &str| set.get(key).filter(|v| !v.is_null());
    let amount = given("amount")
        .map(|_| positive_amount(set, "amount", &old.currency))
        .transpose()?;
    let direction = direction_arg(set)?;
    let account_id = given("accountId").and_then(|v| v.as_i64());
    let date = given("date")
        .map(|v| valid_date(v.as_str().unwrap_or("")))
        .transpose()?;
    let moved = account_id.is_some_and(|id| id != old.account_id);
    if old.transfer_id.is_some()
        && (moved
            || amount.is_some_and(|a| a != old.amount)
            || direction.is_some_and(|d| d != old.direction))
    {
        return Err("Unlink the transfer first.".into());
    }
    if let Some(id) = account_id.filter(|_| moved) {
        let to = account(c, ws, id)?;
        takes_payments(&to)?;
        if to.currency != old.currency {
            return Err("That account has another currency.".into());
        }
    }
    let changed = c.execute(
        "UPDATE fin_transactions AS t SET account_id = n.account, amount_minor = n.amount, direction = n.direction,
           transaction_date = n.date, merchant = n.name, notes = n.note, edited_at = ?8,
           after_anchor = after_anchor AND t.account_id = n.account
         FROM (SELECT id, COALESCE(?2, account_id) AS account, COALESCE(?3, amount_minor) AS amount,
                      COALESCE(?4, direction) AS direction, COALESCE(?5, transaction_date) AS date,
                      COALESCE(?6, merchant) AS name, COALESCE(?7, notes) AS note
               FROM fin_transactions WHERE id = ?1) n
         WHERE t.id = n.id AND (t.account_id, t.amount_minor, t.direction, t.transaction_date, t.merchant, t.notes)
                        IS NOT (n.account, n.amount, n.direction, n.date, n.name, n.note)",
        params![old.id, account_id, amount, direction, date, set["name"].as_str(), set["note"].as_str(), unix_now() as i64],
    )?;
    if let Some(category) = set.get("category") {
        categorize(c, ws, &[old.id], category.as_str())?;
    }
    if changed > 0 {
        matching::recheck(c, ws, old.id)?;
    }
    Ok(json!({ "count": 1 }))
}

/// `None` takes the category away.
fn categorize(c: &Connection, ws: &str, ids: &[i64], category: Option<&str>) -> Res<()> {
    let category = category.map(|name| category_id(c, ws, name)).transpose()?;
    let mut set = c.prepare_cached(
        "UPDATE fin_transactions SET category_id = ?2, category_by = CASE WHEN ?2 IS NOT NULL THEN 'user' END
         WHERE id = ?1",
    )?;
    for id in ids {
        set.execute(params![id, category])?;
    }
    Ok(())
}

/// A transfer goes with both its sides.
pub(super) fn delete(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let mut count = 0;
    for p in by_ids(c, ws, &ids_arg(args)?)? {
        match p.transfer_id {
            None => count += delete_payment(c, p.id)?,
            Some(transfer) => {
                let parts = unlink(c, transfer)?;
                count += usize::from(parts.removed_from.is_some());
                for id in parts.stay {
                    count += delete_payment(c, id)?;
                }
            }
        }
    }
    matching::ask_typed_all(c, ws)?;
    Ok(json!({ "count": count }))
}

/// One with a statement row keeps answering for it, so that no later file brings it back.
/// Its open questions end as "not the same".
pub(super) fn delete_payment(c: &Connection, id: i64) -> rusqlite::Result<usize> {
    c.prepare_cached(
        "UPDATE fin_matches SET status = 'rejected' WHERE ?1 IN (first_id, second_id)",
    )?
    .execute([id])?;
    let hidden = c
        .prepare_cached(
            "UPDATE fin_transactions SET deleted_at = ?2 WHERE id = ?1 AND deleted_at IS NULL
               AND EXISTS(SELECT 1 FROM fin_statement_rows WHERE transaction_id = ?1)",
        )?
        .execute(params![id, unix_now() as i64])?;
    let gone = c
        .prepare_cached("DELETE FROM fin_transactions WHERE id = ?1 AND deleted_at IS NULL")?
        .execute([id])?;
    Ok(hidden + gone)
}

pub(super) fn set_category(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let mut rows = by_ids(c, ws, &ids_arg(args)?)?;
    rows.retain(|p| p.kind != "transfer");
    let category = text(args, "category");
    let ids: Vec<i64> = rows.iter().map(|p| p.id).collect();
    categorize(c, ws, &ids, category)?;

    // "Always for this shop?", unless a rule does it already.
    let mut offer = Value::Null;
    if let (Some(category), Some(first)) = (category, rows.first()) {
        let form = shop(&first.name);
        let category_id = category_id(c, ws, category)?;
        if rows.iter().all(|p| shop(&p.name) == form)
            && by_rule(&load_rules(c, ws)?, &first.name).is_none_or(|(id, _)| id != category_id)
        {
            let more = older(c, ws, &form, category_id)?.len();
            offer = json!({ "shop": form, "name": first.name, "more": more });
        }
    }
    Ok(json!({ "count": rows.len(), "offer": offer }))
}

pub(super) fn set_excluded(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let value = text(args, "value");
    if value.is_some_and(|v| !matches!(v, "transfer" | "other")) {
        return Err("`value` must be \"transfer\", \"other\" or null".into());
    }
    let mut rows = by_ids(c, ws, &ids_arg(args)?)?;
    rows.retain(|p| p.transfer_id.is_none());
    for p in &rows {
        c.prepare_cached("UPDATE fin_transactions SET excluded = ?2 WHERE id = ?1")?
            .execute(params![p.id, value])?;
    }
    Ok(json!({ "count": rows.len() }))
}

// ---- transfers ----

/// Make `id` one side of a transfer. The other is `otherId`, a new row in `accountId` (with
/// `otherAmount` if the currencies differ), or nothing (`outside`). One that was marked without
/// another side can get one this way too.
///
/// If `accountId` is a deposit or investment, the answer has `deposit` (`after_transfer`).
pub(super) fn link_transfer(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let p = payment(c, ws, id_arg(args)?)?;
    if p.transfer_id.is_some() {
        return Err("This payment is already part of a transfer.".into());
    }
    if args["outside"] == json!(true) {
        mark_transfer(c, p.id)?;
        return Ok(json!({}));
    }
    let mut deposit = None;
    let other = if let Some(id) = args["otherId"].as_i64() {
        payment(c, ws, id)?
    } else {
        let to = account(
            c,
            ws,
            args["accountId"].as_i64().ok_or("Choose an account.")?,
        )?;
        if to.kind == BALANCE_ONLY && account(c, ws, p.account_id)?.kind == BALANCE_ONLY {
            return Err("Type both balances.".into());
        }
        let same = to.currency == p.currency;
        if !same && args["otherAmount"].is_null() {
            return Err("The accounts have different currencies. How much arrived?".into());
        }
        // The name that zanto gives one side of a transfer is turned round for the other. Any
        // other name, such as one from a statement, stays.
        let from = account(c, ws, p.account_id)?.name;
        let (here, there) = match p.direction.as_str() {
            "out" => ("to", "from"),
            _ => ("from", "to"),
        };
        let name = match p.name == format!("Transfer {here} {}", to.name) {
            true => format!("Transfer {there} {from}"),
            false => p.name.clone(),
        };
        let new = NewTxn {
            account_id: to.id,
            direction: if p.direction == "in" { "out" } else { "in" },
            name: &name,
            note: "",
            amount: if same {
                p.amount
            } else {
                positive_amount(args, "otherAmount", &to.currency)?
            },
            date: &p.date,
            category: None,
            source: "manual",
        };
        let other = payment(c, ws, type_in(c, ws, &new, &to)?.0)?;
        deposit = Some(to).filter(|a| a.kind == BALANCE_ONLY);
        other
    };
    if other.transfer_id.is_some() {
        return Err("This payment is already part of a transfer.".into());
    }
    if p.account_id == other.account_id || p.direction == other.direction {
        return Err("A transfer needs money out of one account and into another.".into());
    }
    if p.currency == other.currency && p.amount != other.amount {
        return Err("Both sides must have the same amount.".into());
    }
    let (from, to) = if p.direction == "out" {
        (&p, &other)
    } else {
        (&other, &p)
    };
    matching::make_transfer(c, ws, from.id, to.id)?;
    // The new side can be in a file already.
    matching::recheck(c, ws, other.id)?;
    Ok(match deposit {
        Some(a) => json!({ "deposit": after_transfer(c, ws, &a, &p.date)? }),
        None => json!({}),
    })
}

/// A transfer of which only this side is a payment.
fn mark_transfer(c: &Connection, id: i64) -> rusqlite::Result<usize> {
    c.execute(
        "UPDATE fin_transactions SET excluded = 'transfer' WHERE id = ?1",
        [id],
    )
}

/// Both sides stay and count again, and are never linked by themselves. The row of a deposit
/// or investment is removed instead, and the answer says whose:
/// `removedFrom: { id, name }` of `unlink_transfer` in `ipc.ts`.
pub(super) fn unlink_transfer(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let p = payment(c, ws, id_arg(args)?)?;
    let Some(transfer) = p.transfer_id else {
        if p.kind != "transfer" {
            return Err("This payment isn't a transfer.".into());
        }
        c.execute(
            "UPDATE fin_transactions SET excluded = NULL WHERE id = ?1",
            [p.id],
        )?;
        return Ok(json!({}));
    };
    let parts = unlink(c, transfer)?;
    if let [from, to] = parts.stay[..] {
        matching::insert_match(c, ws, "transfer", "rejected", from, to, "transfer")?;
    }
    matching::ask_typed_all(c, ws)?;
    Ok(match parts.removed_from {
        Some((id, name)) => json!({ "removedFrom": { "id": id, "name": name } }),
        None => json!({}),
    })
}

/// What `unlink` left behind.
pub(super) struct Unlinked {
    /// The sides that stay, as payments of their own: money out, then in.
    pub(super) stay: Vec<i64>,
    /// The deposit or investment whose row went with the transfer: its id and name.
    pub(super) removed_from: Option<(i64, String)>,
}

/// The one way a transfer comes apart. A deposit or investment takes no payments, so its row
/// goes with the transfer: left alone it would count as income or spending.
pub(super) fn unlink(c: &Connection, transfer: i64) -> rusqlite::Result<Unlinked> {
    let sides: Vec<(i64, i64, String, bool)> = c
        .prepare_cached(
            "SELECT t.id, a.id, a.name, a.type = ?2 FROM fin_transactions t
             JOIN fin_accounts a ON a.id = t.account_id
             WHERE t.transfer_id = ?1 ORDER BY t.direction DESC",
        )?
        .query_map(params![transfer, BALANCE_ONLY], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    c.prepare_cached("UPDATE fin_transactions SET transfer_id = NULL WHERE transfer_id = ?1")?
        .execute([transfer])?;
    c.prepare_cached("DELETE FROM fin_transfers WHERE id = ?1")?
        .execute([transfer])?;
    let mut out = Unlinked {
        stay: Vec::new(),
        removed_from: None,
    };
    for (id, account, name, deposit) in sides {
        if deposit {
            c.prepare_cached("DELETE FROM fin_transactions WHERE id = ?1")?
                .execute([id])?;
            out.removed_from = Some((account, name));
        } else {
            out.stay.push(id);
        }
    }
    Ok(out)
}

/// The text of a CSV file with exactly the payments of a filter.
pub(super) fn to_csv(c: &Connection, ws: &str, filter: &Filter) -> Res<String> {
    // Excel reads the text as UTF-8 only with this mark.
    let mut out = "\u{feff}date,name,amount,currency,account,category,note,kind\r\n".to_string();
    let columns =
        "date, name, amount, direction, currency, account, COALESCE(category, ''), note, kind";
    let lines =
        Found::new(c, ws, filter)?.read(c, columns, "ORDER BY date DESC, id DESC", |r| {
            let text = |i: usize| r.get::<_, String>(i).map(|t| csv_text(&t));
            let (amount, currency): (i64, String) = (r.get(2)?, r.get(4)?);
            let sign = if r.get::<_, String>(3)? == "out" {
                "-"
            } else {
                ""
            };
            let amount = plain_amount(amount, decimals(&currency));
            let (name, account, category, note) = (text(1)?, text(5)?, text(6)?, text(7)?);
            let (date, kind): (String, String) = (r.get(0)?, r.get(8)?);
            Ok(format!(
                "{date},{name},{sign}{amount},{currency},{account},{category},{note},{kind}\r\n"
            ))
        })?;
    out.extend(lines);
    Ok(out)
}

/// A spreadsheet would run a text that starts like a formula, so it gets a `'`.
fn csv_text(text: &str) -> String {
    let runs =
        text.trim_start().starts_with(['=', '+', '-', '@']) || text.starts_with(['\t', '\r']);
    let mark = if runs { "'" } else { "" };
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{mark}{}\"", text.replace('"', "\"\""))
    } else {
        format!("{mark}{text}")
    }
}
