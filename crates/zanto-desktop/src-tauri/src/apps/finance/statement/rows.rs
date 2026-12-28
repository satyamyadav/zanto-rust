//! Which lines are payments.

use super::*;

pub(super) enum Kind {
    /// Date text (none: same as the row above).
    Transaction(Option<String>),
    /// More of a neighbouring row's description.
    Text,
    /// Looks like a transaction but can't be read.
    Unreadable(String),
    Other,
}

/// Only the words of a sum: "Total deposits and other additions", "Total 45.00 USD".
pub(super) fn is_sum_only(text: &str) -> bool {
    let is_month = |w: &str| is_date(&format!("1 {w} 2024"));
    text.split(|c: char| !c.is_alphabetic()).all(|w| {
        w.is_empty()
            || SUMMED.has(&w.to_lowercase())
            || CURRENCIES.has(&w.to_uppercase())
            || is_month(w)
    })
}

pub(super) fn says_balance(text: &str) -> bool {
    let text = text.to_lowercase();
    let mut words = text.split(|c: char| !c.is_alphanumeric() && c != '/');
    text.is_empty()
        || words.any(|w| BALANCE.has(w) || CARRIED.has(w) || ["opening", "closing"].contains(&w))
}

#[derive(Clone)]
pub(super) struct Raw {
    /// Index of its line in the grid.
    pub(super) at: usize,
    /// The same of its first line: the date can stand above the amount.
    pub(super) first: usize,
    pub(super) row: Row,
    pub(super) date: String,
    /// It has a date of its own.
    pub(super) dated: bool,
    /// Signed as printed. For debit and credit columns the direction is already known.
    pub(super) value: i64,
    pub(super) column: Field,
    /// Printed in a column of its own, on top of the amount.
    pub(super) fee: Option<i64>,
    pub(super) balance_marked: bool,
    /// The currency the row names, if it isn't the account's.
    pub(super) foreign: Option<String>,
    pub(super) not_booked: bool,
    /// Maybe a sum, and not a payment.
    pub(super) is_total: bool,
    /// Nothing but its missing date says so.
    pub(super) is_undated: bool,
    pub(super) is_cancelled: bool,
    /// It stands below the header of another table.
    pub(super) elsewhere: bool,
    /// Paid, and maybe paid back.
    pub(super) taken_back: bool,
    /// Its column for CR or DR says something else.
    pub(super) unclear_type: bool,
    pub(super) section: Option<Section>,
}

impl Raw {
    /// The payment, and its fee as a payment of its own. The balance is after both.
    pub(super) fn rows(&self, direction: Option<&'static str>, with_fee: bool) -> Vec<Row> {
        let mut rows = vec![Row {
            direction,
            ..self.row.clone()
        }];
        if let Some(fee) = self.fee.filter(|_| with_fee) {
            rows[0].balance = None;
            rows.push(Row {
                position: self.row.position + 1,
                amount: fee,
                direction: Some("out"),
                ..self.row.clone()
            });
        }
        rows
    }
}
