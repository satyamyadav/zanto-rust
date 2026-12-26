//! Statement import for the finance app: header mapping, turning rows into exact
//! amounts and dates, and the import-dedupe hash.

use super::aggregate::TxnKind;
use super::money::{day_first, decimal_separator, parse_amount, parse_date};
use serde_json::{json, Value};

/// Heuristic column mapping for a statement's headers: best-effort match of
/// date / merchant / category, and either debit+credit or a single amount.
pub(crate) fn suggest_mapping(headers: &[String]) -> Value {
    let find = |keys: &[&str]| -> Option<String> {
        headers
            .iter()
            .find(|h| {
                let hl = h.to_lowercase();
                keys.iter().any(|k| hl.contains(k))
            })
            .cloned()
    };
    let mut m = serde_json::Map::new();
    if let Some(h) = find(&["date"]) {
        m.insert("date".into(), json!(h));
    }
    if let Some(h) = find(&[
        "description",
        "merchant",
        "payee",
        "name",
        "details",
        "narration",
    ]) {
        m.insert("merchant".into(), json!(h));
    }
    if let Some(h) = find(&["category"]) {
        m.insert("category".into(), json!(h));
    }
    let debit = find(&["debit", "withdrawal", "paid out", "money out"]);
    let credit = find(&["credit", "deposit", "paid in", "money in"]);
    if debit.is_some() || credit.is_some() {
        if let Some(d) = debit {
            m.insert("debit".into(), json!(d));
        }
        if let Some(c) = credit {
            m.insert("credit".into(), json!(c));
        }
    } else if let Some(h) = find(&["amount", "value", "total"]) {
        m.insert("amount".into(), json!(h));
    }
    Value::Object(m)
}

/// A statement row ready to store. `amount` is positive minor units.
#[derive(Debug)]
pub(super) struct ImportRow {
    pub(super) kind: TxnKind,
    pub(super) amount: i64,
    pub(super) merchant: String,
    pub(super) category: Option<String>,
    pub(super) date: String,
}

/// Map statement rows using `mapping` (field → header name). A row that can't be
/// read becomes an error entry; a file whose number or date style is unclear is
/// refused as a whole.
pub(super) fn read_rows(
    headers: &[String],
    rows: &[Vec<String>],
    mapping: &Value,
    decimals: u32,
) -> Result<(Vec<ImportRow>, Vec<Value>), String> {
    let column = |key: &str| {
        let header = mapping.get(key).and_then(|v| v.as_str())?;
        headers.iter().position(|h| h.eq_ignore_ascii_case(header))
    };
    fn cell(row: &[String], column: Option<usize>) -> &str {
        column.and_then(|i| row.get(i)).map_or("", |s| s.trim())
    }
    let [date, merchant, category, amount, debit, credit] =
        ["date", "merchant", "category", "amount", "debit", "credit"].map(column);

    let cells = |columns: &[Option<usize>]| -> Vec<&str> {
        rows.iter().flat_map(|r| columns.iter().map(|c| cell(r, *c))).collect()
    };
    let separator = decimal_separator(&cells(&[amount, debit, credit]), decimals)?;
    let day_first = day_first(&cells(&[date]))?;

    let read = |row: &[String]| -> Result<ImportRow, String> {
        let money = |column| match cell(row, column) {
            "" => Ok(0),
            text => parse_amount(text, decimals, separator),
        };
        let signed = match (money(amount)?, money(debit)?.abs(), money(credit)?.abs()) {
            (0, 0, 0) => return Err("no amount — map a debit/credit or amount column".to_string()),
            (0, out, 0) => -out,
            (0, 0, inn) => inn,
            (0, _, _) => return Err("both a debit and a credit amount".to_string()),
            (signed, _, _) => signed,
        };
        let date = cell(row, date);
        Ok(ImportRow {
            kind: if signed < 0 { TxnKind::Expense } else { TxnKind::Income },
            amount: signed.abs(),
            merchant: cell(row, merchant).to_string(),
            category: Some(cell(row, category)).filter(|c| !c.is_empty()).map(String::from),
            date: parse_date(date, day_first).ok_or(format!("\"{date}\" is not a readable date"))?,
        })
    };
    let (mut good, mut errors) = (Vec::new(), Vec::new());
    for (i, row) in rows.iter().enumerate() {
        match read(row) {
            Ok(r) => good.push(r),
            Err(reason) => errors.push(json!({ "row": i, "reason": reason })),
        }
    }
    Ok((good, errors))
}

/// A stable identity hash for import dedupe, over date + amount + merchant
/// (case-insensitive) + account. `DefaultHasher::new()` uses fixed keys →
/// deterministic across runs, which is all dedupe needs.
pub(super) fn import_hash(date: &str, amount: i64, merchant: &str, account: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    format!("{date}|{amount}|{}|{}", merchant.to_lowercase(), account.to_lowercase()).hash(&mut h);
    format!("{:016x}", h.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(rows: &[&[&str]]) -> Vec<Vec<String>> {
        rows.iter().map(|r| r.iter().map(|c| c.to_string()).collect()).collect()
    }

    #[test]
    fn maps_debit_credit_and_signed_amount() {
        let rows = table(&[
            &["Date", "Description", "Debit", "Credit"],
            &["13/06/2026", "Cafe", "12.50", ""],
            &["02/06/2026", "Payroll", "0.00", "2,000.00"],
            &["04/06/2026", "Opening balance", "", ""],
            &["05/06/2026", "Broken", "abc", ""],
            &["someday", "No date", "1.00", ""],
            &["06/06/2026", "Both", "1.00", "1.00"],
        ]);
        let mapping = json!({ "date": "date", "merchant": "Description", "debit": "Debit", "credit": "Credit" });
        let (good, errors) = read_rows(&rows[0], &rows[1..], &mapping, 2).unwrap();
        let got: Vec<_> = good.iter().map(|r| (r.kind, r.amount, r.date.as_str(), r.merchant.as_str())).collect();
        assert_eq!(got, [
            (TxnKind::Expense, 1250, "2026-06-13", "Cafe"),
            (TxnKind::Income, 200000, "2026-06-02", "Payroll"),
        ]);
        let failed: Vec<_> = errors.iter().map(|e| e["row"].as_i64().unwrap()).collect();
        assert_eq!(failed, [2, 3, 4, 5]);

        // A single signed amount column: negative = expense.
        let rows = table(&[&["Date", "Amount"], &["2026-06-03", "$-5"]]);
        let (good, _) = read_rows(&rows[0], &rows[1..], &json!({ "date": "Date", "amount": "Amount" }), 2).unwrap();
        assert_eq!((good[0].kind, good[0].amount), (TxnKind::Expense, 500));
    }

    #[test]
    fn unclear_day_order_refuses_the_file() {
        let rows = table(&[&["Date", "Amount"], &["01/12/2026", "5"]]);
        let mapping = json!({ "date": "Date", "amount": "Amount" });
        assert!(read_rows(&rows[0], &rows[1..], &mapping, 2).is_err());
    }

    #[test]
    fn suggest_mapping_detects_columns() {
        let m = suggest_mapping(&[
            "Transaction Date".into(),
            "Details".into(),
            "Debit".into(),
            "Credit".into(),
        ]);
        assert_eq!(m["date"], json!("Transaction Date"));
        assert_eq!(m["merchant"], json!("Details"));
        assert_eq!(m["debit"], json!("Debit"));
        assert_eq!(m["credit"], json!("Credit"));
    }

    #[test]
    fn import_hash_stable_case_insensitive_and_account_scoped() {
        let a = import_hash("2026-06-01", 1250, "Cafe", "Checking");
        assert_eq!(a, import_hash("2026-06-01", 1250, "CAFE", "checking")); // same row → same hash
        assert_ne!(a, import_hash("2026-06-02", 1250, "Cafe", "Checking")); // different date
        assert_ne!(a, import_hash("2026-06-01", 1250, "Cafe", "Savings")); // same row, different account
    }
}
