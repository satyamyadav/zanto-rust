//! The header of a table, and what each of its columns is for.

use super::*;

/// The field a header cell names, if every word in it belongs in a header.
pub(super) fn header_field(cell: &str) -> Option<Field> {
    let lower = cell.to_lowercase();
    let compact: String = lower
        .chars()
        .map(|c| if c == '_' { '/' } else { c })
        .filter(|c| c.is_alphanumeric() || *c == '/')
        .collect();
    if [
        "dr/cr",
        "cr/dr",
        "d/c",
        "c/d",
        "debit/credit",
        "credit/debit",
        "type",
        "transactiontype",
        "transaction/type",
        "direction",
    ]
    .contains(&compact.trim_end_matches("indicator"))
    {
        return Some(Mark);
    }
    match compact.as_str() {
        "value" | "net" | "netamount" => return Some(Amount),
        "in" => return Some(Credit),
        "out" | "payments" => return Some(Debit),
        "ledger" => return Some(Balance),
        _ => {}
    }
    let phrases = lower
        .replace("paid out", "debit")
        .replace("money out", "debit")
        .replace("paid in", "credit")
        .replace("money in", "credit")
        .replace("counter party", "counterparty")
        .replace("merchant category", "category");
    let words: Vec<&str> = phrases
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let mut found: Option<Field> = None;
    let mut transaction = false;
    for word in words {
        let field = match word {
            "date" | "dt" => Date,
            "description" | "desc" | "details" | "detail" | "narration" | "narrative"
            | "particulars" | "merchant" | "payee" | "remarks" | "memo" | "name"
            | "counterparty" | "partner" | "beneficiary" | "text" | "shop" | "store" => Description,
            "reference" | "ref" | "cheque" | "chq" | "check" | "instrument" => Reference,
            "category" => Category,
            "debit" | "debits" | "withdrawal" | "withdrawals" | "dr" | "subtractions"
            | "withdrawn" | "debited" | "subtracted" | "outgoing" => Debit,
            "credit" | "credits" | "deposit" | "deposits" | "cr" | "additions" | "receipts"
            | "credited" | "added" | "incoming" | "refund" | "refunds" => Credit,
            "balance" | "bal" | "owed" => Balance,
            "amount" | "amt" => Amount,
            "fee" | "fees" | "charge" | "charges" | "commission" => Fee,
            "currency" | "ccy" | "curr" => Currency,
            "status" | "state" => Status,
            "transaction" | "transactions" | "trans" | "tran" | "txn" => {
                transaction = true;
                continue;
            }
            "id" | "no" | "number" if transaction => Reference,
            "started" | "completed" | "sale" => continue,
            "paid" if found == Some(Date) => continue,
            "time" if found == Some(Date) => continue,
            "value" | "posting" | "posted" | "post" | "booking" | "effective" | "closing"
            | "running" | "available" | "in" | "of" | "or" | "the" | "no" | "number" | "id"
            | "and" | "payment" | "type" | "rs" | "billing" | "billed" | "ending" | "daily" => {
                continue
            }
            "new" | "account" | "ledger" | "book" | "booked" | "cleared"
                if lower.contains("bal") =>
            {
                continue
            }
            // The same again in Arabic or Hindi.
            w if w.chars().all(|c| !c.is_ascii()) => continue,
            // A currency code, like "Debit (AED)".
            w if CURRENCIES.has(&w.to_uppercase()) => continue,
            _ => return None,
        };
        found = match (found, field) {
            (None, f) => Some(f),
            (Some(a), b) if a == b => found,
            // "Withdrawal (Dr) / Deposit (Cr)"
            (Some(Debit), Credit) | (Some(Credit), Debit) if lower.contains('/') => Some(Mark),
            (Some(Mark), Debit | Credit) => Some(Mark),
            // "Withdrawals/Subtractions" is one thing.
            (Some(a @ (Debit | Credit | Fee)), Amount) => Some(a),
            (Some(Amount), b @ (Debit | Credit | Fee)) => Some(b),
            // "Amount in local currency"
            (Some(Amount), Currency) | (Some(Currency), Amount) => Some(Amount),
            _ => return None,
        };
    }
    found.or(transaction.then_some(Description))
}

/// The fields of a header line: a date and at least two others.
pub(super) fn header_fields(line: &Line) -> Option<BTreeMap<Field, usize>> {
    let mut fields = BTreeMap::new();
    for (i, cell) in line.cells.iter().enumerate() {
        if let Some(field) = header_field(&cell.text) {
            // "Transaction date" is better than "Value date", whichever comes first.
            let worse: &[&str] = match field {
                Date => &["value", "started"],
                Description => &["detail", "remark", "memo"],
                Balance => &["available"],
                Amount => &["value"],
                Mark => &["type"],
                _ => &[],
            };
            // The later in the list, the worse.
            let rank = |text: &str| {
                let text = text.to_lowercase();
                worse.iter().rposition(|w| text.contains(w))
            };
            let replaces = fields
                .get(&field)
                .is_some_and(|j: &usize| rank(&line.cells[*j].text) > rank(&cell.text));
            if replaces {
                fields.insert(field, i);
            } else {
                fields.entry(field).or_insert(i);
            }
        }
    }
    let is = |i: &usize, words: &[&str]| {
        let text = line.cells[*i].text.trim().to_lowercase();
        words.contains(&text.as_str())
    };
    // "Trans" and "Post" above two dates.
    if !fields.contains_key(&Date) {
        let find = |words: &[&str]| (0..line.cells.len()).find(|i| is(i, words));
        if let (Some(day), Some(_)) = (find(&["trans", "tran"]), find(&["post", "posted"])) {
            fields.retain(|_, i| *i != day);
            fields.insert(Date, day);
            let name = (0..line.cells.len())
                .find(|i| *i != day && header_field(&line.cells[*i].text) == Some(Description));
            fields.extend(name.map(|i| (Description, i)));
        }
    }
    // Beside "Credit" or "Payments", and without another amount, "Charges" are what was spent.
    let charges = fields.get(&Fee).copied();
    if let Some(i) = charges.filter(|i| is(i, &["charge", "charges"])) {
        let paid = fields.get(&Debit).copied();
        let is_paid = paid.is_some_and(|i| is(&i, &["payments"]));
        if !fields.contains_key(&Amount)
            && (is_paid || paid.is_none())
            && (is_paid != fields.contains_key(&Credit))
        {
            fields.remove(&Fee);
            fields.insert(Debit, i);
            fields.extend(paid.map(|i| (Credit, i)));
        }
    }
    // Beside another amount, "Value" is the day it counts from.
    let is_value = |i: &usize| line.cells[*i].text.trim().eq_ignore_ascii_case("value");
    if (fields.contains_key(&Debit) || fields.contains_key(&Credit))
        && fields.get(&Amount).is_some_and(is_value)
    {
        fields.remove(&Amount);
    }
    // Only beside "Receipts" are "Payments" money out.
    let is_payments = |i: &usize| line.cells[*i].text.trim().eq_ignore_ascii_case("payments");
    if !fields.contains_key(&Credit) && fields.get(&Debit).is_some_and(is_payments) {
        fields.remove(&Debit);
    }
    // "Withdrawal (Dr) / Deposit (Cr)" is the only column with amounts.
    if ![Debit, Credit, Amount]
        .iter()
        .any(|f| fields.contains_key(f))
    {
        let is_both = |i: &usize| {
            let text = line.cells[*i].text.to_lowercase();
            text.contains("withdrawal") && text.contains("deposit")
        };
        if let Some(i) = fields.get(&Mark).copied().filter(is_both) {
            fields.remove(&Mark);
            fields.insert(Amount, i);
        }
    }
    (fields.len() >= 3 && fields.contains_key(&Date)).then_some(fields)
}

/// Most lines a header is printed over ("Transaction" above "Date").
pub(super) const HEADER_LINES: usize = 3;

/// A longer cell is no header. Trying to split a long one takes long.
pub(super) const MAX_HEADER: usize = 100;

/// Header lines below each other as one, joining the cells that share a column.
pub(super) fn stacked(lines: &[Line]) -> Option<Line> {
    let close = |w: &[Line]| w[0].page == w[1].page && w[1].y - w[0].y <= 1.8 * w[1].size;
    // "Opening balance 1,005.45" and "Page 1 of 2" above or below it are no part of it.
    let is_other =
        |l: &Line| l.cells.iter().any(|c| is_amount(&c.text)) || page_number(&text_of(l)).is_some();
    if !lines.windows(2).all(close) || lines.len() > 1 && lines.iter().any(is_other) {
        return None;
    }
    let split =
        |l: &Line| -> Vec<Cell> { l.cells.iter().cloned().flat_map(split_header).collect() };
    let mut out = lines.first()?.clone();
    out.cells = split(&out);
    for cell in lines[1..].iter().flat_map(split) {
        match out
            .cells
            .iter_mut()
            .find(|c| c.x0 < cell.x1 && cell.x0 < c.x1)
        {
            Some(above) => {
                above.text = format!("{} {}", above.text, cell.text);
                (above.x0, above.x1) = (above.x0.min(cell.x0), above.x1.max(cell.x1));
            }
            None => out.cells.push(cell.clone()),
        }
    }
    out.cells.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    Some(out)
}

/// "Transaction Details for Statement Period: 29 Sep 26 to 28 Oct 26": the title and the period.
pub(super) fn header_period(text: &str) -> Option<(&str, (String, String))> {
    let (title, rest) = text.split_once(" for ")?;
    Some((title, period_in(rest)?))
}

/// "Value Dt Withdrawal Amt." is two headers printed close to each other.
pub(super) fn split_header(mut cell: Cell) -> Vec<Cell> {
    if let Some((title, _)) = header_period(&cell.text) {
        cell.text = title.to_string();
    }
    if header_field(&cell.text).is_some() || cell.text.len() > MAX_HEADER {
        return vec![cell];
    }
    let spaces = cell.text.match_indices(' ').map(|(i, _)| i);
    let parts = spaces
        .map(|i| (&cell.text[..i], &cell.text[i + 1..]))
        .find(|(a, b)| header_field(a).is_some() && header_field(b).is_some());
    let Some((a, b)) = parts else {
        return vec![cell];
    };
    let letter = (cell.x1 - cell.x0) / cell.text.chars().count().max(1) as f64;
    let part = |text: &str, x0: f64| Cell {
        text: text.to_string(),
        x0,
        x1: x0 + letter * text.chars().count() as f64,
    };
    vec![
        part(a, cell.x0),
        part(b, cell.x1 - letter * b.chars().count() as f64),
    ]
}

/// The `n` lines from `i` on as one header. The cells of a CSV or Excel file are never split.
pub(super) fn header_line(table: &Table, i: usize, n: usize) -> Option<Line> {
    let lines = table.lines.get(i..i + n)?;
    match table.is_pdf {
        true => stacked(lines),
        false => lines.first().cloned(),
    }
}

/// The header starting at line `i`, and how many lines it takes.
pub(super) fn header_at(table: &Table, i: usize) -> Option<(usize, Line, BTreeMap<Field, usize>)> {
    let most = if table.is_pdf { HEADER_LINES } else { 1 };
    let known = |line: &Line| {
        let cells = line.cells.iter();
        cells.filter(|c| header_field(&c.text).is_some()).count() as i64
    };
    (1..=most)
        .filter_map(|n| {
            let line = header_line(table, i, n)?;
            let fields = header_fields(&line)?;
            let known_here = known(&line);
            // A name or a title above it, that only makes it harder to read, is no part.
            let mut below = (1..n).filter_map(|k| header_line(table, i + n - k, k));
            if below.any(|below| known(&below) > known_here) {
                return None;
            }
            Some((2 * known_here - line.cells.len() as i64, n, line, fields))
        })
        .max_by_key(|(score, n, _, _)| (*score, *n))
        .map(|(_, n, line, fields)| (n, line, fields))
}

pub(super) fn same_header(a: &Line, b: &Line) -> bool {
    a.cells.len() == b.cells.len()
        && a.cells
            .iter()
            .zip(&b.cells)
            .all(|(a, b)| a.text.eq_ignore_ascii_case(&b.text))
}

/// For each column of a second header, the column of the first one with the same use. `None`: it
/// is a table of another kind.
pub(super) fn same_uses(
    line: &Line,
    header: &Line,
    first: &BTreeMap<Field, usize>,
) -> Option<Vec<Option<usize>>> {
    // The same columns in another order.
    let mut free: Vec<usize> = (0..header.cells.len()).collect();
    let same = line.cells.iter().map(|c| {
        let is_it = |i: &usize| header.cells[*i].text.eq_ignore_ascii_case(&c.text);
        let at = free.iter().position(is_it)?;
        Some(Some(free.remove(at)))
    });
    let same: Option<Vec<Option<usize>>> = same.collect();
    if same.is_some() && free.is_empty() {
        return same;
    }
    let fields = header_fields(line)?;
    let use_of = |i: usize| fields.iter().find(|(_, c)| **c == i).map(|(f, _)| *f);
    let columns: Vec<Option<usize>> = (0..line.cells.len())
        .map(|i| match use_of(i)? {
            // "Check #" is all that such a table says about a payment.
            Reference if !first.contains_key(&Reference) => first.get(&Description).copied(),
            field => first.get(&field).copied(),
        })
        .collect();
    columns.iter().all(Option::is_some).then_some(columns)
}

/// A line of words above the columns: the header of a table that zanto doesn't know.
pub(super) fn is_unknown_header(line: &Line, money: &[(f64, f64)]) -> bool {
    let has_digit = |c: &Cell| c.text.contains(|c: char| c.is_ascii_digit());
    let is_word = |c: &&Cell| {
        c.text.contains(char::is_alphabetic)
            && only_mark(&c.text).is_none()
            && !CURRENCIES.has(c.text.trim())
    };
    let is_over = |c: &Cell| money.iter().any(|m| c.x0 <= m.1 && m.0 <= c.x1);
    !line.cells.iter().any(has_digit)
        && line.cells.iter().filter(is_word).count() > 1
        && line.cells.iter().filter(is_word).any(is_over)
}

/// One text in the place of the dates of a CSV: the title of what follows, whatever that is.
pub(super) fn is_title(line: &Line, date: Option<&usize>) -> bool {
    let mut filled = (line.cells.iter().enumerate()).filter(|(_, c)| !c.text.trim().is_empty());
    let first = filled.next().filter(|_| filled.next().is_none());
    first.is_some_and(|(i, c)| {
        Some(&i) == date
            && c.text.contains(char::is_alphabetic)
            && !c.text.contains(|c: char| c.is_ascii_digit())
            && heading(line, false).is_none()
    })
}
