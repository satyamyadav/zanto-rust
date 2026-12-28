//! Is it one account, and a card or a bank account?

use super::*;

/// Finds a second account in a PDF, from what is printed around the payments.
#[derive(Default)]
pub(super) struct Accounts {
    /// The last digits printed after each label.
    pub(super) now: BTreeMap<&'static str, String>,
    /// The same, for the payments so far.
    pub(super) used: BTreeMap<&'static str, String>,
    pub(super) openings: Vec<i64>,
    pub(super) last_closing: Option<i64>,
    /// An opening balance that follows from nothing before it.
    pub(super) new_start: bool,
    pub(super) any_payment: bool,
    pub(super) several: bool,
}

impl Accounts {
    pub(super) fn payment(&mut self) {
        self.any_payment = true;
        self.several |= self.new_start;
        for (label, number) in &self.now {
            let used = self.used.entry(label).or_insert_with(|| number.clone());
            self.several |= used != number;
        }
    }

    pub(super) fn line(&mut self, text: &str, opens: Option<Printed>, closes: Option<Printed>) {
        const LABELS: [&str; 8] = [
            "account ending in",
            "account number",
            "account no",
            "a/c no",
            "card number",
            "card no",
            "card ending in",
            "iban",
        ];
        let text = text.to_lowercase();
        // "Account,Savings" in a CSV.
        if let Some(name) = text.strip_prefix("account ").filter(|n| !n.contains(' ')) {
            self.now.insert("account", name.to_string());
        }
        // "Everyday account 12345678", "Account: Rainy Day Savings ...7702"
        let words: Vec<&str> = text.split_whitespace().collect();
        if let [first, .., before, number] = words[..] {
            let number = number.trim_start_matches(|c: char| ".*x#".contains(c));
            let is_title = before == "account" && number.len() >= 6
                || first.trim_end_matches(':') == "account" && number.len() >= 4;
            let is_number = number.bytes().all(|b| b.is_ascii_digit());
            if words.len() <= 6 && is_title && is_number {
                self.now
                    .insert("account", number[number.len() - 4..].to_string());
            }
        }
        for label in LABELS {
            let Some((_, rest)) = text.split_once(label) else {
                continue;
            };
            let is_part = |word: &&str| {
                word.contains(|c: char| c.is_ascii_digit() || c == '*' || c == 'x')
                    && !word.contains(['/', '.', ','])
            };
            let number: String = rest
                .trim_start_matches(['.', ':', '#', ' '])
                .split_whitespace()
                .take_while(is_part)
                .flat_map(str::chars)
                .filter(char::is_ascii_digit)
                .collect();
            if number.len() >= 3 {
                self.now
                    .insert(label, number[number.len().saturating_sub(4)..].to_string());
            }
        }
        if let Some((opening, _)) = opens {
            let follows = self.openings.contains(&opening) || self.last_closing == Some(opening);
            self.new_start = self.any_payment && self.last_closing.is_some() && !follows;
            self.openings.push(opening);
        }
        if let Some((closing, _)) = closes {
            self.last_closing = Some(closing);
        }
    }
}

/// A column that says which account each payment belongs to.
pub(super) fn names_several_accounts(columns: &[String], raws: &[Raw]) -> bool {
    columns.iter().enumerate().any(|(i, name)| {
        let words: Vec<String> = name
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .collect();
        let is_account = match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            ["account"] | ["iban"] => true,
            ["account", kind] => ["number", "no", "name", "id", "type"].contains(&kind),
            _ => false,
        };
        let mut values: Vec<&str> = raws.iter().map(|r| cell(&r.row.cells, Some(&i))).collect();
        values.sort_unstable();
        values.dedup();
        // "Current" and "Savings", and not what was bought.
        let is_kind = |v: &&str| v.is_empty() || ACCOUNT_KINDS.is_in(&v.to_lowercase());
        let is_account = is_account || words[..] == ["product"] && values.iter().all(is_kind);
        is_account && values.iter().filter(|v| !v.is_empty()).count() > 1
    })
}

/// How many cards a column names. They are paid from one account.
pub(super) fn cards(columns: &[String], raws: &[Raw]) -> usize {
    let is_card = |name: &str| {
        let name = name.to_lowercase();
        let words: Vec<&str> = name
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        words[..] == ["card"]
            || words.starts_with(&["card", "no"])
            || words.starts_with(&["card", "number"])
    };
    let all = columns.iter().enumerate().filter(|(_, name)| is_card(name));
    let values = all.map(|(i, _)| {
        let cells = raws.iter().map(|r| cell(&r.row.cells, Some(&i)));
        let mut values: Vec<&str> = cells.filter(|v| !v.is_empty()).collect();
        values.sort_unstable();
        values.dedup();
        values.len()
    });
    values.max().unwrap_or(0)
}

/// What the words around the payments say about the statement.
pub(super) struct Words {
    /// It prints what is owed.
    pub(super) owed: bool,
    pub(super) card: bool,
    pub(super) bank: bool,
}

pub(super) fn words_around<'a>(
    table: &Table,
    is_name: &dyn Fn(usize) -> bool,
    is_header: &[bool],
    names: impl IntoIterator<Item = &'a str>,
) -> Words {
    let lines = table.lines.iter().enumerate();
    let around = lines.filter(|(i, _)| !is_name(*i));
    let (headers, text): (Vec<_>, Vec<_>) = around
        .map(|(i, l)| (is_header[i], text_of(l).to_lowercase()))
        .partition(|(is_header, _)| *is_header);
    let any = |words: List| headers.iter().chain(&text).any(|(_, t)| words.is_in(t));
    // A title or a number, not a sentence. "Debit card 1188" is of a bank account.
    // "Card No." above a column is no title.
    let is_card = |(_, t): &(bool, String)| {
        CARD_TITLES.is_in(t) && !t.contains("debit") && t.split_whitespace().count() <= 8
    };
    // The bank thanks for what was paid to a card.
    let thanks =
        |n: &str| n.to_lowercase().contains("payment") && n.to_lowercase().contains("thank you");
    let has_limit = any(CARD);
    // "Aoyama Sample Card", as the first line of the file.
    let first = text.first().map(|(_, t)| t.trim()).unwrap_or_default();
    let is_title = first.ends_with(" card") && !first.contains("debit");
    let card = has_limit || is_title || text.iter().any(is_card) || names.into_iter().any(thanks);
    Words {
        owed: has_limit || any(OWED),
        card,
        bank: any(BANK),
    }
}
