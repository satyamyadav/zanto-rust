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
        const LABELS: [&str; 7] = [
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
            ["account"] => true,
            ["account", kind] => ["number", "no", "name", "id", "type"].contains(&kind),
            _ => false,
        };
        let mut values: Vec<&str> = raws.iter().map(|r| cell(&r.row.cells, Some(&i))).collect();
        values.sort_unstable();
        values.dedup();
        is_account && values.iter().filter(|v| !v.is_empty()).count() > 1
    })
}

/// What the words around the payments say about the statement.
pub(super) struct Words {
    /// It prints what is owed.
    pub(super) owed: bool,
    pub(super) card: bool,
    pub(super) bank: bool,
}

pub(super) fn words_around(table: &Table, is_name: &dyn Fn(usize) -> bool) -> Words {
    let lines = table.lines.iter().enumerate();
    let around = lines.filter(|(i, _)| !is_name(*i));
    let text: Vec<String> = around.map(|(_, l)| text_of(l).to_lowercase()).collect();
    let any = |words: List| text.iter().any(|t| words.is_in(t));
    let card = any(CARD);
    Words {
        owed: card || any(OWED),
        card,
        bank: any(BANK),
    }
}
