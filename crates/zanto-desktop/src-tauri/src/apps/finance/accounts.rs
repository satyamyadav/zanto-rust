//! Accounts, their balances, currencies and exchange rates.

use super::*;

/// Used until the user chose a currency or made an account.
const FALLBACK_CURRENCY: &str = "USD";

/// The kind of account that has no payments of its own: "Deposit or investment". The user
/// types its balance (`fin_balances`), and its only rows are its side of transfers, which
/// move that balance. `ledger::unlink` takes such a row away with its transfer.
pub(super) const BALANCE_ONLY: &str = "investment";

/// Such an account takes no payments: whatever would put one there is refused.
pub(super) fn takes_payments(a: &Account) -> Result<(), String> {
    match a.kind == BALANCE_ONLY {
        true => Err(format!(
            "{} only has a balance. Type a new one instead.",
            a.name
        )),
        false => Ok(()),
    }
}

pub(super) struct Account {
    pub(super) id: i64,
    pub(super) name: String,
    pub(super) kind: String,
    pub(super) currency: String,
    /// The last day that is in the known balance.
    pub(super) anchor_date: Option<String>,
    /// The balance was typed for that very day, at this time.
    pub(super) anchor_at: Option<i64>,
    anchor: Option<i64>,
    anchor_statement: Option<i64>,
    pub(super) closed: bool,
}

impl Account {
    /// The balance the user typed, and its day.
    pub(super) fn typed_balance(&self) -> Option<(&str, i64)> {
        let typed = self.anchor.filter(|_| self.anchor_statement.is_none());
        self.anchor_date.as_deref().zip(typed)
    }
}

pub(super) fn load_accounts(c: &Connection, ws: &str) -> rusqlite::Result<Vec<Account>> {
    c.prepare_cached(
        "SELECT id, name, type, currency, anchor_date, anchor_at, anchor_minor, anchor_statement_id, archived
         FROM fin_accounts WHERE workspace = ?1 ORDER BY archived, id",
    )?
    .query_map([ws], |r| {
        Ok(Account {
            id: r.get(0)?,
            name: r.get(1)?,
            kind: r.get(2)?,
            currency: r.get(3)?,
            anchor_date: r.get(4)?,
            anchor_at: r.get(5)?,
            anchor: r.get(6)?,
            anchor_statement: r.get(7)?,
            closed: r.get(8)?,
        })
    })?
    .collect()
}

pub(super) fn account(c: &Connection, ws: &str, id: i64) -> Res<Account> {
    let mut all = load_accounts(c, ws)?.into_iter();
    all.find(|a| a.id == id)
        .ok_or_else(|| missing("account", id))
}

/// Each account's balance at the end of `day`, by its id.
///
/// A deposit or investment has the last balance typed for that day or earlier, plus its
/// transfers after the typed day. A typed balance covers its whole day. Before the first one
/// it is 0, whatever the transfers (`typed_day` says whether there is one). All others:
/// the known balance (anchor) plus what came after its day. Of that day itself only what was
/// typed later, or what the user said wasn't in it (`matching::restate` and `keep_counted` end
/// "typed later" where two payments become one). Without a known balance: all rows.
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
                               OR (t.source = 'manual' AND t.created_at > a.anchor_at)), 0) AS later
               FROM fin_accounts a LEFT JOIN fin_ledger t ON t.account_id = a.id
               WHERE a.workspace = ?1 AND a.type != ?3)
         GROUP BY id
         UNION ALL
         SELECT a.id, COALESCE(b.amount_minor + (SELECT COALESCE(SUM(CASE direction WHEN 'in' THEN amount_minor ELSE -amount_minor END), 0)
                                                 FROM fin_ledger WHERE account_id = a.id
                                                   AND transaction_date > b.balance_date AND transaction_date <= ?2), 0)
         FROM fin_accounts a LEFT JOIN fin_balances b ON b.account_id = a.id AND b.balance_date =
           (SELECT MAX(balance_date) FROM fin_balances WHERE account_id = a.id AND balance_date <= ?2)
         WHERE a.workspace = ?1 AND a.type = ?3",
    )?
    .query_map([ws, day, BALANCE_ONLY], |r| Ok((r.get(0)?, r.get(1)?)))?
    .collect()
}

/// The day of the typed balance that `balances` starts from for a deposit or investment, and
/// whether that is more than 35 days before `day`. `None`: nothing is typed, so it is unknown.
fn typed_day(c: &Connection, id: i64, day: &str) -> rusqlite::Result<Option<(String, bool)>> {
    c.prepare_cached(
        "SELECT balance_date, balance_date < date(?2, '-35 days') FROM fin_balances
         WHERE account_id = ?1 AND balance_date <= ?2 ORDER BY balance_date DESC LIMIT 1",
    )?
    .query_row(params![id, day], |r| Ok((r.get(0)?, r.get(1)?)))
    .optional()
}

/// The transfers of a deposit or investment that are after the typed day `typed` (all of them
/// without one), up to `day`: how many, and the day of the last one.
fn transfers_after(
    c: &Connection,
    id: i64,
    typed: Option<&str>,
    day: &str,
) -> rusqlite::Result<(i64, Option<String>)> {
    c.prepare_cached(
        "SELECT COUNT(*), MAX(transaction_date) FROM fin_ledger
         WHERE account_id = ?1 AND transaction_date > ?2 AND transaction_date <= ?3",
    )?
    .query_row(params![id, typed.unwrap_or(""), day], |r| {
        Ok((r.get(0)?, r.get(1)?))
    })
}

/// What a deposit or investment says after a transfer of `date` was put on it, `deposit` of
/// `link_transfer` in `ipc.ts`:
/// `{ id, name, currency, balance: number | null, coveredBy: "YYYY-MM-DD" | null }`.
/// `balance` is that of today, null while no balance is typed. `coveredBy` is the typed day
/// that has the transfer in it already, so the balance didn't move. Below 0 is shown as it is.
pub(super) fn after_transfer(
    c: &Connection,
    ws: &str,
    a: &Account,
    date: &str,
) -> rusqlite::Result<Value> {
    let today = today();
    let typed = typed_day(c, a.id, &today)?.map(|t| t.0);
    let balance = match &typed {
        Some(_) => Some(to_major(
            balances(c, ws, &today)?[&a.id],
            decimals(&a.currency),
        )),
        None => None,
    };
    Ok(json!({
        "id": a.id, "name": a.name, "currency": a.currency, "balance": balance,
        "coveredBy": typed.filter(|day| date <= day.as_str()),
    }))
}

/// The accounts whose balance on `day` is known: a typed or imported one for a bank account,
/// card or cash, a typed one of that day or earlier for a deposit or investment. What `balances`
/// has for any other is only the payments added up, or 0.
pub(super) fn known_balances(
    c: &Connection,
    ws: &str,
    day: &str,
) -> rusqlite::Result<HashSet<i64>> {
    let mut known = HashSet::new();
    for a in load_accounts(c, ws)? {
        let is_known = match a.kind == BALANCE_ONLY {
            true => typed_day(c, a.id, day)?.is_some(),
            false => a.anchor_date.is_some(),
        };
        if is_known {
            known.insert(a.id);
        }
    }
    Ok(known)
}

/// The last day an account has data for: a payment, or the end of a statement.
const AS_OF: &str = "NULLIF(MAX(
    COALESCE((SELECT MAX(transaction_date) FROM fin_ledger WHERE account_id = a.id AND transaction_date <= ?2), ''),
    COALESCE((SELECT MAX(period_end) FROM fin_statements WHERE account_id = a.id AND status != 'held'), '')), '')";

/// `accounts`, `totals`, `combined` and `rates` of `AccountTotals` in `ipc.ts`.
pub(super) fn account_totals(c: &Connection, ws: &str, day: &str) -> Res<Value> {
    let balances = balances(c, ws, day)?;
    let mut list = Vec::new();
    let mut totals: Vec<(String, i64)> = Vec::new();
    for currency in currencies(c, ws)? {
        totals.push((currency, 0));
    }
    let mut more = c.prepare_cached(&format!(
        "SELECT {AS_OF}, s.id, s.file_name, s.period_end, s.period_end < date(?2, '-35 days')
         FROM fin_accounts a LEFT JOIN fin_statements s ON s.id =
           (SELECT id FROM fin_statements WHERE account_id = a.id AND status != 'held' ORDER BY period_end DESC, id DESC LIMIT 1)
         WHERE a.id = ?1"
    ))?;
    for a in load_accounts(c, ws)? {
        let balance = balances[&a.id];
        if let Some(total) = totals.iter_mut().find(|t| t.0 == a.currency) {
            total.1 += balance;
        }
        let (as_of, last, old) = more.query_row(params![a.id, today()], |r| {
            let last = r.get::<_, Option<i64>>(1)?.map(|id| {
                Ok::<_, rusqlite::Error>(json!({
                    "id": id, "file": r.get::<_, String>(2)?, "end": r.get::<_, String>(3)?,
                }))
            });
            Ok((
                r.get::<_, Option<String>>(0)?,
                last.transpose()?,
                r.get::<_, Option<bool>>(4)?,
            ))
        })?;
        let mut entry = json!({
            "id": a.id, "name": a.name, "type": a.kind, "currency": a.currency,
            "balance": to_major(balance, decimals(&a.currency)), "balanceDate": a.anchor_date, "asOf": as_of,
            "closed": a.closed, "inUse": in_use(c, a.id)?, "lastStatement": last,
            "importDue": !a.closed && old == Some(true),
            "question": balance_question(c, ws, &a)?.map(|q| q.to_json(&a)),
        });
        // For a deposit or investment `balanceDate` is the typed day, `transfers` how many
        // came after it (all of them without one), and `asOf` the later of the typed day and
        // the last of those. Without a typed balance both days are null.
        if a.kind == BALANCE_ONLY {
            let typed = typed_day(c, a.id, day)?;
            let date = typed.as_ref().map(|t| t.0.as_str());
            let (transfers, last) = transfers_after(c, a.id, date, day)?;
            entry["balanceDate"] = json!(date);
            entry["asOf"] = json!(date.map(|d| last.as_deref().unwrap_or(d)));
            entry["transfers"] = json!(transfers);
            // Still counted, so the total has to name it. A closed one that holds 0 is paid out.
            let is_old = typed.is_some_and(|t| t.1) && !(a.closed && balance == 0);
            entry["balanceOld"] = json!(is_old);
        }
        list.push(entry);
    }
    totals.retain(|(currency, _)| list.iter().any(|a| a["currency"] == json!(currency)));
    let main = main_currency(c, ws)?;
    let rates = load_rates(c, ws)?;
    let money = |(currency, minor): &(String, i64)| json!({ "currency": currency, "amount": to_major(*minor, decimals(currency)) });
    let shown = rates.0.iter().filter(|r| r.to == main);
    let shown =
        shown.map(|r| json!({ "from": r.from, "rate": r.rate_e8 as f64 / 1e8, "date": r.date }));
    Ok(json!({
        "accounts": list, "totals": totals.iter().map(money).collect::<Vec<_>>(),
        "combined": rates.combine(&totals, &main).map(|sum| money(&(main.clone(), sum))),
        "rates": shown.collect::<Vec<_>>(),
    }))
}

pub(super) fn accounts(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let day = text(args, "on").map_or_else(|| Ok(today()), valid_date)?;
    let mut out = account_totals(c, ws, &day)?;
    out["quality"] = quality(c, ws, None)?;
    Ok(out)
}

/// An open bank or card account has no data of the last 7 days, so "left to spend" would lie.
pub(super) fn has_old_data(c: &Connection, ws: &str) -> rusqlite::Result<bool> {
    c.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM fin_accounts a WHERE workspace = ?1 AND NOT archived AND type IN ('checking','credit')
                           AND COALESCE({AS_OF}, '') < date(?2, '-7 days'))"
        ),
        params![ws, today()],
        |r| r.get(0),
    )
}

fn in_use(c: &Connection, id: i64) -> rusqlite::Result<bool> {
    c.prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM fin_transactions WHERE account_id = ?1)
             OR EXISTS(SELECT 1 FROM fin_goals WHERE account_id = ?1)
             OR EXISTS(SELECT 1 FROM fin_statements WHERE account_id = ?1)",
    )?
    .query_row([id], |r| r.get(0))
}

// ---- the balance ----

/// A statement says something else than what the user typed, or has the only balance there is
/// but didn't add up.
pub(super) struct Question {
    pub(super) key: String,
    date: String,
    typed: Option<i64>,
    statement: i64,
    statement_id: i64,
    file: String,
}

impl Question {
    fn to_json(&self, a: &Account) -> Value {
        let dec = decimals(&a.currency);
        json!({
            "key": self.key, "date": self.date, "typed": self.typed.map(|m| to_major(m, dec)),
            "statement": to_major(self.statement, dec), "statementId": self.statement_id, "file": self.file,
        })
    }
}

/// Worked out each time, so it is never lost. The newest statement that knows the day decides.
pub(super) fn balance_question(
    c: &Connection,
    ws: &str,
    a: &Account,
) -> rusqlite::Result<Option<Question>> {
    if a.anchor_statement.is_some() {
        return Ok(None);
    }
    let found: Option<(i64, String, String, i64)> = match &a.anchor_date {
        None => c
            .prepare_cached(
                "SELECT id, file_name, date(period_start, '-1 day'), opening_minor FROM fin_statements
                 WHERE account_id = ?1 AND status = 'accepted' AND opening_minor IS NOT NULL
                 ORDER BY period_start, id LIMIT 1",
            )?
            .query_row([a.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .optional()?,
        Some(day) => c
            .prepare_cached(
                "SELECT s.id, s.file_name, ?2, s.opening_minor + COALESCE(
                    (SELECT SUM(CASE COALESCE(fixed_direction, direction) WHEN 'in' THEN 1 ELSE -1 END
                                * COALESCE(fixed_amount_minor, amount_minor))
                     FROM fin_statement_rows WHERE statement_id = s.id AND NOT ignored AND COALESCE(fixed_date, row_date) <= ?2), 0)
                 FROM fin_statements s
                 WHERE s.account_id = ?1 AND s.status = 'verified' AND s.opening_minor IS NOT NULL
                   AND ?2 BETWEEN date(s.period_start, '-1 day') AND s.period_end
                 ORDER BY s.id DESC LIMIT 1",
            )?
            .query_row(params![a.id, day], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .optional()?,
    };
    let Some((statement_id, file, date, statement)) = found else {
        return Ok(None);
    };
    let typed = a.anchor;
    let typed_text = typed.map_or("-".to_string(), |m| m.to_string());
    let key = format!("{}:{typed_text}:{statement}", a.id);
    let same = typed.is_some() && balances(c, ws, &date)?[&a.id] == statement;
    if same || marks(c, ws, "balance")?.contains(&key) {
        return Ok(None);
    }
    Ok(Some(Question {
        key,
        date,
        typed,
        statement,
        statement_id,
        file,
    }))
}

/// A new known balance. What the user said about the old one ("not in it yet") no longer holds.
fn set_balance(
    c: &Connection,
    id: i64,
    minor: i64,
    date: &str,
    at: Option<i64>,
    statement: Option<i64>,
) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE fin_accounts SET anchor_minor = ?2, anchor_date = ?3, anchor_at = ?4, anchor_statement_id = ?5 WHERE id = ?1",
        params![id, minor, date, at, statement],
    )?;
    c.execute(
        "UPDATE fin_transactions SET after_anchor = 0 WHERE account_id = ?1 AND after_anchor",
        [id],
    )?;
    Ok(())
}

pub(super) fn use_statement_balance(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let a = account(
        c,
        ws,
        args["accountId"].as_i64().ok_or("Choose an account.")?,
    )?;
    let q = balance_question(c, ws, &a)?.ok_or("There is no open question about this account.")?;
    set_balance(c, a.id, q.statement, &q.date, None, Some(q.statement_id))?;
    matching::ask_typed_all(c, ws)?;
    Ok(json!({}))
}

// ---- changing accounts ----

pub(super) fn save_account(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let name = text(args, "name").ok_or("Give the account a name.")?;
    let kind = text(args, "type").unwrap_or("");
    if !matches!(
        kind,
        "checking" | "savings" | "credit" | "cash" | BALANCE_ONLY
    ) {
        return Err(format!("There is no account type \"{kind}\".").into());
    }
    let currency = currency_code(text(args, "currency").unwrap_or(""))?;
    let id = args["id"].as_i64();
    let taken = |a: &Account| a.name.to_lowercase() == name.to_lowercase() && Some(a.id) != id;
    if load_accounts(c, ws)?.iter().any(taken) {
        return Err(format!("There is already an account \"{name}\".").into());
    }
    let balance = match &args["balance"] {
        Value::Null => None,
        b => {
            let date = valid_date(text(b, "date").unwrap_or(""))?;
            if date > today() {
                return Err("The day of the balance can't be in the future.".into());
            }
            Some((amount_from_json(&b["amount"], decimals(&currency))?, date))
        }
    };
    let id = match id {
        None => {
            c.execute(
                "INSERT INTO fin_accounts (workspace, name, type, currency) VALUES (?1, ?2, ?3, ?4)",
                params![ws, name, kind, currency],
            )?;
            c.last_insert_rowid()
        }
        Some(id) => {
            let old = account(c, ws, id)?;
            if (old.kind == BALANCE_ONLY) != (kind == BALANCE_ONLY) {
                return Err("The kind can't change to or from a deposit or investment.".into());
            }
            if old.currency != currency {
                if has_typed_balances(c, id)? {
                    return Err(
                        "The currency can't change, because a balance is typed in it.".into(),
                    );
                }
                if in_use(c, id)? {
                    return Err("The currency can't change, because this account is in use.".into());
                }
                if old.anchor.is_some() && balance.is_none() {
                    return Err("Type the balance in the new currency.".into());
                }
            }
            c.execute(
                "UPDATE fin_accounts SET name = ?2, type = ?3, currency = ?4 WHERE id = ?1",
                params![id, name, kind, currency],
            )?;
            id
        }
    };
    if let Some((minor, date)) = balance {
        if kind == BALANCE_ONLY {
            type_balance(c, ws, id, &date, minor)?;
        } else {
            let now = (date == today()).then(|| unix_now() as i64);
            set_balance(c, id, minor, &date, now, None)?;
            // A typed balance can say since when the statements are complete.
            matching::ask_typed_all(c, ws)?;
        }
    }
    Ok(json!({ "id": id }))
}

fn has_typed_balances(c: &Connection, id: i64) -> rusqlite::Result<bool> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM fin_balances WHERE account_id = ?1)",
        [id],
        |r| r.get(0),
    )
}

/// One balance per account and day: the same day again replaces it.
fn type_balance(
    c: &Connection,
    ws: &str,
    id: i64,
    date: &str,
    minor: i64,
) -> rusqlite::Result<usize> {
    c.execute(
        "INSERT INTO fin_balances (workspace, account_id, balance_date, amount_minor) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(account_id, balance_date) DO UPDATE SET amount_minor = excluded.amount_minor",
        params![ws, id, date, minor],
    )
}

pub(super) fn close_account(c: &Connection, ws: &str, args: &Value, closed: bool) -> Res<Value> {
    let a = account(c, ws, id_arg(args)?)?;
    c.execute(
        "UPDATE fin_accounts SET archived = ?2 WHERE id = ?1",
        params![a.id, closed],
    )?;
    // A closed account still counts, so what is paid out must not stay in the total.
    if closed && a.kind == BALANCE_ONLY {
        type_balance(c, ws, a.id, &today(), 0)?;
    }
    Ok(json!({}))
}

pub(super) fn delete_account(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let a = account(c, ws, id_arg(args)?)?;
    if in_use(c, a.id)? {
        return Err("This account is in use. Close it instead.".into());
    }
    c.execute("DELETE FROM fin_accounts WHERE id = ?1", [a.id])?;
    Ok(json!({}))
}

// ---- currencies and rates ----

/// What the user chose, else the first account's.
pub(super) fn main_currency(c: &Connection, ws: &str) -> rusqlite::Result<String> {
    c.query_row(
        "SELECT COALESCE((SELECT currency FROM fin_profile WHERE workspace = ?1),
                         (SELECT currency FROM fin_accounts WHERE workspace = ?1 ORDER BY id LIMIT 1), ?2)",
        [ws, FALLBACK_CURRENCY],
        |r| r.get(0),
    )
}

/// The main one first, then in the order of the accounts.
pub(super) fn currencies(c: &Connection, ws: &str) -> rusqlite::Result<Vec<String>> {
    let mut out = vec![main_currency(c, ws)?];
    for a in load_accounts(c, ws)? {
        if !out.contains(&a.currency) {
            out.push(a.currency);
        }
    }
    Ok(out)
}

/// An exchange rate the user typed: 1 `from` = `rate_e8` / 10^8 `to`.
pub(super) struct Rate {
    pub(super) from: String,
    pub(super) to: String,
    pub(super) rate_e8: i64,
    pub(super) date: String,
}

pub(super) struct Rates(pub(super) Vec<Rate>);

pub(super) fn load_rates(c: &Connection, ws: &str) -> rusqlite::Result<Rates> {
    c.prepare_cached(
        "SELECT from_currency, to_currency, rate_e8, rate_date FROM fin_rates WHERE workspace = ?1 ORDER BY from_currency",
    )?
    .query_map([ws], |r| {
        Ok(Rate {
            from: r.get(0)?,
            to: r.get(1)?,
            rate_e8: r.get(2)?,
            date: r.get(3)?,
        })
    })?
    .collect::<rusqlite::Result<_>>()
    .map(Rates)
}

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

    /// Everything in the main currency, or nothing if there is only one or a rate is missing.
    fn combine(&self, totals: &[(String, i64)], main: &str) -> Option<i64> {
        if totals.len() < 2 {
            return None;
        }
        let mut sum = 0i128;
        for (currency, minor) in totals {
            if currency == main {
                sum += *minor as i128;
                continue;
            }
            let mut rates = self.0.iter();
            let r = rates.find(|r| r.from == *currency && r.to == main)?;
            let top = *minor as i128 * r.rate_e8 as i128 * 10i128.pow(decimals(main));
            let bottom = 10i128.pow(8 + decimals(currency));
            sum += (top + top.signum() * bottom / 2) / bottom;
        }
        i64::try_from(sum).ok()
    }
}

/// 1 `from` is `rate` of the main currency. No rate removes it.
pub(super) fn save_rate(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let from = currency_code(text(args, "from").unwrap_or(""))?;
    let main = main_currency(c, ws)?;
    if from == main {
        return Err(format!("{main} is already the main currency.").into());
    }
    if args["rate"].is_null() {
        c.execute(
            "DELETE FROM fin_rates WHERE workspace = ?1 AND from_currency = ?2 AND to_currency = ?3",
            params![ws, from, main],
        )?;
        return Ok(json!({}));
    }
    let rate = args["rate"].as_f64().map(|r| (r * 1e8).round());
    let rate = rate
        .filter(|r| (1.0..1e15).contains(r))
        .ok_or("The rate must be a number above 0.")? as i64;
    c.execute(
        "INSERT INTO fin_rates (workspace, from_currency, to_currency, rate_e8, rate_date) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(workspace, from_currency, to_currency)
         DO UPDATE SET rate_e8 = excluded.rate_e8, rate_date = excluded.rate_date",
        params![ws, from, main, rate, today()],
    )?;
    // More amounts in two currencies can agree now.
    matching::recheck_transfers(c, ws)?;
    Ok(json!({}))
}

// ---- Settings > Money ----

pub(super) fn money_settings(c: &Connection, ws: &str) -> Res<Value> {
    let (currency, income) = stored_settings(c, ws)?.unzip();
    let income = income.flatten().map(|m| {
        let currency: &Option<String> = &currency;
        to_major(m, decimals(currency.as_deref().unwrap_or("")))
    });
    Ok(json!({ "currency": currency, "monthlyIncome": income }))
}

/// The main currency and the monthly income, once the user chose.
pub(super) fn stored_settings(
    c: &Connection,
    ws: &str,
) -> rusqlite::Result<Option<(String, Option<i64>)>> {
    c.query_row(
        "SELECT currency, monthly_income_minor FROM fin_profile WHERE workspace = ?1",
        [ws],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()
}

/// A new main currency clears the income and the rates: they were about the old one.
pub(super) fn save_money_settings(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let main = main_currency(c, ws)?;
    let currency = text(args, "currency").map_or_else(|| Ok(main.clone()), currency_code)?;
    c.execute(
        "INSERT INTO fin_profile (workspace, currency) VALUES (?1, ?2)
         ON CONFLICT(workspace) DO UPDATE SET currency = excluded.currency",
        [ws, &currency],
    )?;
    if currency != main {
        c.execute("DELETE FROM fin_rates WHERE workspace = ?1", [ws])?;
        c.execute(
            "UPDATE fin_profile SET monthly_income_minor = NULL WHERE workspace = ?1",
            [ws],
        )?;
    }
    if let Some(income) = args.get("monthlyIncome") {
        let income = match income {
            Value::Null => None,
            _ => Some(positive_amount(args, "monthlyIncome", &currency)?),
        };
        c.execute(
            "UPDATE fin_profile SET monthly_income_minor = ?2 WHERE workspace = ?1",
            params![ws, income],
        )?;
    }
    Ok(json!({}))
}
