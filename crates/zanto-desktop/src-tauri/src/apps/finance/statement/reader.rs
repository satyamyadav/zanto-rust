//! What every step of the reading needs to know about the file.

use super::*;

pub(super) struct Reader<'a> {
    pub(super) table: &'a Table,
    pub(super) choices: &'a Choices,
    /// Balances are money owed, plain amounts are purchases.
    pub(super) is_card: bool,
    /// The account's.
    pub(super) currency: &'a str,
    pub(super) decimals: u32,
    /// Between the whole and the cents.
    pub(super) separator: char,
    pub(super) grid: Grid<'a>,
    pub(super) fields: BTreeMap<Field, usize>,
}

impl Reader<'_> {
    pub(super) fn in_time(&self) -> Result<(), Problem> {
        in_time(self.choices.started)
    }

    pub(super) fn money(&self, text: &str) -> Result<Option<i64>, String> {
        money(text, self.decimals, self.separator)
    }

    /// The cell of a field.
    pub(super) fn get<'c>(&self, cells: &'c [String], field: Field) -> &'c str {
        cell(cells, self.fields.get(&field))
    }

    pub(super) fn where_is(&self, line: &Line) -> String {
        match self.table.is_pdf {
            true => format!("page {} line {}", line.page, line.number),
            false => format!("line {}", line.number),
        }
    }

    pub(super) fn refuse<T>(&self, unreadable: &[String]) -> Result<T, Problem> {
        let more = match unreadable.len() {
            0..=3 => String::new(),
            n => format!(" and {} more", n - 3),
        };
        problem(
            "unreadable_rows",
            format!(
                "{} Not readable: {}{more}.",
                cant_read(self.table),
                unreadable[..unreadable.len().min(3)].join("; ")
            ),
        )
    }
}
