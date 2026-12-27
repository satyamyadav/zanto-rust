//! Categories and the rules that choose them.

use super::*;

/// Default expense categories seeded when a profile omits them.
pub(super) const DEFAULT_CATEGORIES: &[&str] = &[
    "groceries",
    "dining",
    "transport",
    "utilities",
    "rent",
    "entertainment",
    "other",
];

impl FinanceApp {
    /// The known category names (the seeded/typed `fin_categories` for this
    /// workspace), or the defaults when somehow empty — so category enforcement
    /// still works before onboarding.
    pub(super) fn profile_categories(&self, data: &DataStore) -> Vec<String> {
        let ws = data.workspace().to_string();
        let cats = data
            .with_conn(|c| category_names(c, &ws))
            .unwrap_or_default();
        if cats.is_empty() {
            DEFAULT_CATEGORIES.iter().map(|s| s.to_string()).collect()
        } else {
            cats
        }
    }

    /// All saved merchant→category rules, each carrying its `id` and the category
    /// NAME (the resolver works over names).
    pub(super) fn get_category_rules(&self, data: &DataStore) -> Result<Vec<Value>, String> {
        self.ensure_store(data)?;
        let ws = data.workspace().to_string();
        let mut rules = sql(data, |c| load_rules(c, &ws))?;
        rules.sort_by_key(|r| r.id);
        Ok(rules
            .iter()
            .map(|r| json!({ "id": r.id, "merchant_contains": r.contains, "category": r.category }))
            .collect())
    }

    /// A requested known category wins; else a matching rule.
    pub(super) fn resolve_category(
        &self,
        data: &DataStore,
        merchant: &str,
        requested: Option<&str>,
    ) -> Result<Option<(i64, &'static str)>, String> {
        let ws = data.workspace().to_string();
        let (cats, rules) = sql(data, |c| {
            Ok((load_categories(c, &ws)?, load_rules(c, &ws)?))
        })?;
        Ok(requested
            .and_then(|name| find_category(&cats, name))
            .map(|id| (id, "user"))
            .or_else(|| by_rule(&rules, merchant)))
    }

    pub(super) fn do_save_category_rule(
        &self,
        data: &DataStore,
        args: Value,
    ) -> Result<Value, String> {
        self.ensure_store(data)?;
        let merchant_contains = args
            .get("merchant_contains")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_lowercase();
        let category = args
            .get("category")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if merchant_contains.is_empty() || category.is_empty() {
            return Err("a rule needs a non-empty merchant_contains and category".to_string());
        }
        let ws = data.workspace().to_string();
        let id = data
            .with_conn(|c| {
                // A rule needs a real category row (FK). Create it (expense) if new.
                let category_id = ensure_category_id(c, &ws, &category)?;
                c.execute(
                    "INSERT INTO fin_category_rules (workspace, merchant_contains, category_id) VALUES (?1, ?2, ?3)
                     ON CONFLICT(workspace, merchant_contains) DO UPDATE SET category_id = excluded.category_id",
                    params![ws, merchant_contains, category_id],
                )?;
                c.query_row(
                    "SELECT id FROM fin_category_rules WHERE workspace = ?1 AND merchant_contains = ?2",
                    params![ws, merchant_contains],
                    |r| r.get::<_, i64>(0),
                )
            })
            .map_err(|e| e.to_string())?;
        let record = json!({ "merchant_contains": merchant_contains, "category": category });
        Ok(json!({ "status": "saved", "id": id, "record": record }))
    }

    pub(super) fn do_delete_category_rule(
        &self,
        data: &DataStore,
        args: Value,
    ) -> Result<Value, String> {
        self.ensure_store(data)?;
        let id = args
            .get("id")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| "delete_category_rule requires an integer `id`".to_string())?;
        let ws = data.workspace().to_string();
        data.with_conn(|c| {
            c.execute(
                "DELETE FROM fin_category_rules WHERE id = ?1 AND workspace = ?2",
                params![id, ws],
            )?;
            Ok(())
        })
        .map_err(|e| e.to_string())?;
        Ok(json!({ "status": "deleted", "id": id }))
    }
}

/// The category id for a known category NAME (case-insensitive), or NULL when the
/// name is "uncategorized"/empty/unknown — matching "uncategorized → no category".
pub(super) fn category_id_for(
    conn: &Connection,
    ws: &str,
    name: &str,
) -> rusqlite::Result<Option<i64>> {
    if name.is_empty() || name.eq_ignore_ascii_case("uncategorized") {
        return Ok(None);
    }
    conn.prepare_cached(
        "SELECT id FROM fin_categories WHERE workspace = ?1 AND name = ?2 COLLATE NOCASE",
    )?
    .query_row(params![ws, name], |r| r.get::<_, i64>(0))
    .optional()
}

/// Resolve a category id by name, CREATING it (expense type) if missing. Used where
/// a name must become a real FK target (rules, budgets, profile categories). Returns
/// None only for "uncategorized"/empty.
pub(super) fn ensure_category_id(
    conn: &Connection,
    ws: &str,
    name: &str,
) -> rusqlite::Result<Option<i64>> {
    if name.is_empty() || name.eq_ignore_ascii_case("uncategorized") {
        return Ok(None);
    }
    if let Some(id) = category_id_for(conn, ws, name)? {
        return Ok(Some(id));
    }
    conn.execute(
        "INSERT OR IGNORE INTO fin_categories (workspace, name, type) VALUES (?1, ?2, 'expense')",
        params![ws, name],
    )?;
    category_id_for(conn, ws, name)
}

/// All category names for a workspace, ordered by id (insertion order).
pub(super) fn category_names(conn: &Connection, ws: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt =
        conn.prepare("SELECT name FROM fin_categories WHERE workspace = ?1 ORDER BY id")?;
    let rows = stmt.query_map(params![ws], |r| r.get::<_, String>(0))?;
    rows.collect()
}

pub(super) struct Category {
    pub(super) id: i64,
    pub(super) name: String,
}

pub(super) fn load_categories(c: &Connection, ws: &str) -> rusqlite::Result<Vec<Category>> {
    c.prepare_cached("SELECT id, name FROM fin_categories WHERE workspace = ?1 ORDER BY id")?
        .query_map([ws], |r| {
            Ok(Category {
                id: r.get(0)?,
                name: r.get(1)?,
            })
        })?
        .collect()
}

/// By its name, ignoring case.
pub(super) fn find_category(categories: &[Category], name: &str) -> Option<i64> {
    let name = name.trim().to_lowercase();
    categories
        .iter()
        .find(|c| c.name.to_lowercase() == name)
        .map(|c| c.id)
}

pub(super) struct Rule {
    pub(super) id: i64,
    /// In lower case.
    pub(super) contains: String,
    pub(super) category_id: i64,
    pub(super) category: String,
}

/// The one that wins comes first: the longest text; of equal length, the oldest.
pub(super) fn load_rules(c: &Connection, ws: &str) -> rusqlite::Result<Vec<Rule>> {
    c.prepare_cached(
        "SELECT r.id, r.merchant_contains, r.category_id, cat.name
         FROM fin_category_rules r JOIN fin_categories cat ON cat.id = r.category_id
         WHERE r.workspace = ?1 ORDER BY LENGTH(r.merchant_contains) DESC, r.id",
    )?
    .query_map([ws], |r| {
        Ok(Rule {
            id: r.get(0)?,
            contains: r.get(1)?,
            category_id: r.get(2)?,
            category: r.get(3)?,
        })
    })?
    .collect()
}

/// `text` is in the name or in its normal form, ignoring case.
pub(super) fn named(name: &str, text: &str) -> bool {
    name.to_lowercase().contains(text) || shop(name).contains(text)
}

/// The category that the rules give this name, and who chose it.
pub(super) fn by_rule(rules: &[Rule], name: &str) -> Option<(i64, &'static str)> {
    rules
        .iter()
        .find(|r| named(name, &r.contains))
        .map(|r| (r.category_id, "rule"))
}

/// The normal form of a name, to know the same shop again: lower case, without digits,
/// dates, `*` and `#`. "NETFLIX 0312" and "NETFLIX 03DEC" are "netflix". If nothing is left,
/// the whole name in lower case.
pub(super) fn shop(name: &str) -> String {
    const MONTHS: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let lower = name.to_lowercase();
    // Numbers become "0", with the signs between them: "03/12" and "12:30" are one each.
    let mut words = String::new();
    let mut chars = lower.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            let mut ahead = chars.clone();
            while let Some(next) = ahead.next() {
                let joins = matches!(next, '-' | '.' | '/' | ':')
                    && ahead.peek().is_some_and(char::is_ascii_digit);
                if !next.is_ascii_digit() && !joins {
                    break;
                }
                chars.next();
            }
            words.push_str(" 0 ");
        } else {
            words.push(if matches!(c, '*' | '#') { ' ' } else { c });
        }
    }
    let words: Vec<&str> = words.split_whitespace().collect();
    let number = |i: usize| words.get(i) == Some(&"0");
    // A month is part of a date only beside a number.
    let month = |w: &str| {
        MONTHS
            .iter()
            .any(|m| w == *m || w == &m[..3] || (w == "sept" && *m == "september"))
    };
    let kept: Vec<&str> = (0..words.len())
        .filter(|&i| {
            !number(i) && !(month(words[i]) && (number(i + 1) || (i > 0 && number(i - 1))))
        })
        .map(|i| words[i])
        .collect();
    if kept.is_empty() {
        return lower.trim().to_string();
    }
    kept.join(" ")
}
