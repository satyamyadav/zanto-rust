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
        sql(data, |c| category_rules(c, &ws))
    }

    /// Resolve a category: a requested known category wins; else a matching merchant
    /// rule; else "uncategorized".
    pub(super) fn resolve_category(
        &self,
        data: &DataStore,
        merchant: &str,
        requested: Option<&str>,
    ) -> String {
        let cats = self.profile_categories(data);
        let rules = self.get_category_rules(data).unwrap_or_default();
        resolve_category_pure(merchant, requested, &cats, &rules)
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
                    "INSERT INTO fin_category_rules (workspace, merchant_contains, category_id)
                     VALUES (?1, ?2, ?3)",
                    params![ws, merchant_contains, category_id],
                )?;
                Ok(c.last_insert_rowid())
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

/// All merchant→category rules, oldest first.
pub(super) fn category_rules(conn: &Connection, ws: &str) -> rusqlite::Result<Vec<Value>> {
    conn.prepare(
        "SELECT r.id, r.merchant_contains, cat.name
         FROM fin_category_rules r
         JOIN fin_categories cat ON cat.id = r.category_id
         WHERE r.workspace = ?1 ORDER BY r.id",
    )?
    .query_map(params![ws], |r| {
        Ok(json!({
            "id": r.get::<_, i64>(0)?,
            "merchant_contains": r.get::<_, String>(1)?,
            "category": r.get::<_, String>(2)?,
        }))
    })?
    .collect()
}

/// Pure category resolution (no DataStore): a requested category that's in the
/// known list wins (normalized to the stored casing); else the first merchant rule
/// whose `merchant_contains` is a case-insensitive substring of the merchant; else
/// "uncategorized".
pub(super) fn resolve_category_pure(
    merchant: &str,
    requested: Option<&str>,
    cats: &[String],
    rules: &[Value],
) -> String {
    if let Some(req) = requested.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(found) = cats.iter().find(|c| c.eq_ignore_ascii_case(req)) {
            return found.clone();
        }
    }
    let ml = merchant.to_lowercase();
    for rule in rules {
        let sub = rule
            .get("merchant_contains")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let cat = rule.get("category").and_then(|v| v.as_str()).unwrap_or("");
        if !sub.is_empty() && !cat.is_empty() && ml.contains(&sub.to_lowercase()) {
            return cat.to_string();
        }
    }
    "uncategorized".to_string()
}
