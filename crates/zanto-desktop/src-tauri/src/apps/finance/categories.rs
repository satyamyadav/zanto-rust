//! Categories, the rules that choose them, and shops.

use super::*;

pub(super) struct Category {
    pub(super) id: i64,
    pub(super) name: String,
    pub(super) kind: String,
}

pub(super) fn load_categories(c: &Connection, ws: &str) -> rusqlite::Result<Vec<Category>> {
    c.prepare_cached("SELECT id, name, type FROM fin_categories WHERE workspace = ?1 ORDER BY id")?
        .query_map([ws], |r| {
            Ok(Category {
                id: r.get(0)?,
                name: r.get(1)?,
                kind: r.get(2)?,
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

/// The payments that a rule for `contains` changes, or would change: never one that the user
/// categorized, nor one that another rule wins.
pub(super) fn older(c: &Connection, ws: &str, contains: &str, category_id: i64) -> Res<Vec<i64>> {
    let mut rules = load_rules(c, ws)?;
    if !rules.iter().any(|r| r.contains == contains) {
        // As the youngest, it loses against rules of equal length.
        let length = |text: &str| text.chars().count();
        let place = rules.partition_point(|r| length(&r.contains) >= length(contains));
        rules.insert(
            place,
            Rule {
                id: 0,
                contains: contains.to_string(),
                category_id,
                category: String::new(),
            },
        );
    }
    let rows = Found::new(c, ws, &Filter::default())?.read(
        c,
        "id, name",
        &format!(
            "AND category_id IS NOT {category_id} AND category_by IS NOT 'user' AND kind NOT IN ('transfer','payment')"
        ),
        |r| Ok((r.get(0)?, r.get::<_, String>(1)?)),
    )?;
    let mut wins: HashMap<String, bool> = HashMap::new();
    Ok(rows
        .into_iter()
        .filter(|(_, name)| {
            *wins.entry(name.clone()).or_insert_with(|| {
                let first = rules.iter().find(|r| named(name, &r.contains));
                first.is_some_and(|r| r.contains == contains)
            })
        })
        .map(|(id, _): (i64, _)| id)
        .collect())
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

/// The id of a category that must exist.
pub(super) fn category_id(c: &Connection, ws: &str, name: &str) -> Res<i64> {
    find_category(&load_categories(c, ws)?, name)
        .ok_or_else(|| format!("There is no category \"{name}\".").into())
}

pub(super) fn categories(c: &Connection, ws: &str) -> Res<Value> {
    let list: Vec<Value> = c
        .prepare_cached(
            "SELECT id, name, type, (SELECT COUNT(*) FROM fin_ledger WHERE category_id = cat.id),
                    (SELECT COUNT(*) FROM fin_budgets WHERE category_id = cat.id),
                    (SELECT COUNT(*) FROM fin_category_rules WHERE category_id = cat.id)
             FROM fin_categories cat WHERE workspace = ?1 ORDER BY id",
        )?
        .query_map([ws], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "type": r.get::<_, String>(2)?,
                "count": r.get::<_, i64>(3)?, "budgets": r.get::<_, i64>(4)?, "rules": r.get::<_, i64>(5)?,
            }))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(json!({ "categories": list }))
}

/// The rules, and the shops that have payments without a category.
pub(super) fn rules(c: &Connection, ws: &str) -> Res<Value> {
    let names: Vec<(String, i64)> = Found::new(c, ws, &Filter::default())?.read(
        c,
        "name, COUNT(*)",
        &format!("{NOT_ON_DEPOSIT} GROUP BY name"),
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let names: Vec<(String, String, i64)> = names
        .into_iter()
        .map(|(name, count)| (name.to_lowercase(), shop(&name), count))
        .collect();
    let mut rules = load_rules(c, ws)?;
    rules.sort_by_key(|r| r.id);
    let rules: Vec<Value> = rules
        .iter()
        .map(|r| {
            let hit = |(name, shop, _): &&(String, String, i64)| {
                name.contains(&r.contains) || shop.contains(&r.contains)
            };
            let count: i64 = names.iter().filter(hit).map(|n| n.2).sum();
            json!({ "id": r.id, "contains": r.contains, "category": r.category, "count": count })
        })
        .collect();
    Ok(json!({ "rules": rules, "shops": shops(c, ws)? }))
}

fn shops(c: &Connection, ws: &str) -> Res<Vec<Value>> {
    struct Shop {
        /// Of the newest payment.
        name: String,
        count: i64,
        /// Money in and out, in the order of `currencies`.
        sums: Vec<(i64, i64)>,
    }
    let currencies = currencies(c, ws)?;
    let without = Filter {
        categories: Some(vec![None]),
        counts: Some("both".into()),
        ..Default::default()
    };
    let rows = Found::new(c, ws, &without)?.read(
        c,
        "name, currency, amount, direction",
        "ORDER BY date DESC, id DESC",
        |r| {
            let row: (String, String, i64, String) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
            Ok(row)
        },
    )?;
    let mut shops: HashMap<String, Shop> = HashMap::new();
    for (name, currency, amount, direction) in rows {
        let entry = shops.entry(shop(&name)).or_insert_with(|| Shop {
            name,
            count: 0,
            sums: vec![(0, 0); currencies.len()],
        });
        entry.count += 1;
        let at = currencies.iter().position(|c| *c == currency).unwrap_or(0);
        match direction.as_str() {
            "in" => entry.sums[at].0 += amount,
            _ => entry.sums[at].1 += amount,
        }
    }
    let sums = |s: &Shop| -> Vec<Value> {
        let used = currencies
            .iter()
            .zip(&s.sums)
            .filter(|(_, s)| **s != (0, 0));
        used.map(|(currency, (i, o))| sum_json(currency, *i, *o))
            .collect()
    };
    // Only for the order: the largest total in any one currency.
    let size = |s: &Shop| {
        let all = currencies.iter().zip(&s.sums);
        all.map(|(currency, (i, o))| to_major(i + o, decimals(currency)))
            .fold(0.0, f64::max)
    };
    let mut shops: Vec<(String, Shop)> = shops.into_iter().collect();
    shops.sort_by(|(a, x), (b, y)| size(y).total_cmp(&size(x)).then_with(|| a.cmp(b)));
    Ok(shops
        .iter()
        .map(|(shop, s)| json!({ "shop": shop, "name": s.name, "count": s.count, "sums": sums(s) }))
        .collect())
}

// ---- changing them ----

pub(super) fn save_category(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let name = text(args, "name").ok_or("Give the category a name.")?;
    let id = args["id"].as_i64();
    let all = load_categories(c, ws)?;
    if find_category(&all, name).is_some_and(|known| Some(known) != id) {
        return Err(format!("There is already a category \"{name}\".").into());
    }
    if let Some(id) = id {
        if !all.iter().any(|c| c.id == id) {
            return Err(missing("category", id));
        }
        c.execute(
            "UPDATE fin_categories SET name = ?2 WHERE id = ?1",
            params![id, name],
        )?;
        return Ok(json!({ "id": id }));
    }
    let kind = text(args, "type").unwrap_or("");
    if !matches!(kind, "income" | "expense") {
        return Err("Say if the category is for income or for spending.".into());
    }
    c.execute(
        "INSERT INTO fin_categories (workspace, name, type) VALUES (?1, ?2, ?3)",
        [ws, name, kind],
    )?;
    Ok(json!({ "id": c.last_insert_rowid() }))
}

/// The other one's budget stays, and this one's goes.
pub(super) fn merge_category(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let all = load_categories(c, ws)?;
    let find = |id: i64| {
        all.iter()
            .find(|c| c.id == id)
            .ok_or_else(|| missing("category", id))
    };
    let from = find(id_arg(args)?)?;
    let into = find(
        args["intoId"]
            .as_i64()
            .ok_or("Choose the other category.")?,
    )?;
    if from.id == into.id || from.kind != into.kind {
        return Err("Only two categories of the same type can be merged.".into());
    }
    remove_category(c, from.id, Some(into.id))?;
    Ok(json!({}))
}

/// Its payments stay, without a category. Its rules and budgets go.
pub(super) fn delete_category(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let id = id_arg(args)?;
    if !load_categories(c, ws)?.iter().any(|c| c.id == id) {
        return Err(missing("category", id));
    }
    remove_category(c, id, None)?;
    Ok(json!({}))
}

/// Deleted payments point at it too, so not only `fin_ledger`.
fn remove_category(c: &Connection, id: i64, into: Option<i64>) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE fin_transactions SET category_id = ?2, category_by = CASE WHEN ?2 IS NOT NULL THEN category_by END
         WHERE category_id = ?1",
        params![id, into],
    )?;
    c.execute(
        "UPDATE fin_category_rules SET category_id = ?2 WHERE category_id = ?1 AND ?2 IS NOT NULL",
        params![id, into],
    )?;
    c.execute(
        "DELETE FROM fin_category_rules WHERE category_id = ?1",
        [id],
    )?;
    c.execute("DELETE FROM fin_budgets WHERE category_id = ?1", [id])?;
    c.execute("DELETE FROM fin_categories WHERE id = ?1", [id])?;
    Ok(())
}

pub(super) fn save_rule(c: &Connection, ws: &str, args: &Value) -> Res<Value> {
    let contains = text(args, "contains").unwrap_or("").to_lowercase();
    if contains.is_empty() {
        return Err("Type a part of the name.".into());
    }
    let category = category_id(c, ws, text(args, "category").unwrap_or(""))?;
    let rules = load_rules(c, ws)?;
    let known = rules.iter().find(|r| r.contains == contains).map(|r| r.id);
    let id = match (args["id"].as_i64(), known) {
        (Some(id), Some(other)) if id != other => {
            return Err(format!("There is already a rule for \"{contains}\".").into())
        }
        (Some(id), _) if !rules.iter().any(|r| r.id == id) => return Err(missing("rule", id)),
        (Some(id), _) | (None, Some(id)) => {
            c.execute(
                "UPDATE fin_category_rules SET merchant_contains = ?2, category_id = ?3 WHERE id = ?1",
                params![id, contains, category],
            )?;
            id
        }
        (None, None) => {
            c.execute(
                "INSERT INTO fin_category_rules (workspace, merchant_contains, category_id) VALUES (?1, ?2, ?3)",
                params![ws, contains, category],
            )?;
            c.last_insert_rowid()
        }
    };
    let older = older(c, ws, &contains, category)?;
    if args["alsoOlder"] == json!(true) {
        for id in &older {
            c.prepare_cached(
                "UPDATE fin_transactions SET category_id = ?2, category_by = 'rule' WHERE id = ?1",
            )?
            .execute([id, &category])?;
        }
    }
    Ok(json!({ "id": id, "older": older.len() }))
}
