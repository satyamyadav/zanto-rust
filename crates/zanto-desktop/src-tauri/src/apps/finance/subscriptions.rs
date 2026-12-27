//! Payments that come every month: found by themselves, or named by the user.

use super::*;

pub(super) struct Subscription {
    pub(super) shop: String,
    pub(super) name: String,
    pub(super) category: Option<String>,
    pub(super) currency: String,
    /// Of the first charge: the name for good, with the shop (`key`).
    pub(super) first: i64,
    pub(super) amount: i64,
    pub(super) min: i64,
    pub(super) max: i64,
    pub(super) last_date: String,
    pub(super) next_date: String,
    pub(super) by_hand: bool,
}

impl Subscription {
    pub(super) fn key(&self) -> String {
        format!("{}:{}:{}", self.shop, self.currency, self.first)
    }

    /// Amounts up to 20 % apart are the same one.
    fn covers(&self, shop: &str, currency: &str, amount: i64) -> bool {
        self.shop == shop
            && self.currency == currency
            && near(self.min, amount)
            && near(amount, self.max)
    }

    pub(super) fn to_json(&self) -> Value {
        let major = |minor| to_major(minor, decimals(&self.currency));
        json!({
            "id": self.key(), "shop": self.shop, "name": self.name, "category": self.category, "currency": self.currency,
            "amount": major(self.amount), "min": major(self.min), "max": major(self.max),
            "lastDate": self.last_date, "nextDate": self.next_date, "byHand": self.by_hand,
        })
    }
}

/// `high` is at most 20 % above `low`.
fn near(low: i64, high: i64) -> bool {
    high * 5 <= low * 6
}

struct Charge {
    id: i64,
    date: String,
    day: i64,
    name: String,
    category: Option<String>,
    amount: i64,
}

/// One subscription from its charges, oldest first.
fn made_of(
    c: &Connection,
    shop: &str,
    currency: &str,
    charges: &[&Charge],
    gap: i64,
    by_hand: bool,
) -> rusqlite::Result<Subscription> {
    let last = charges[charges.len() - 1];
    let amounts = || charges.iter().map(|c| c.amount);
    Ok(Subscription {
        shop: shop.to_string(),
        name: last.name.clone(),
        category: last.category.clone(),
        currency: currency.to_string(),
        first: charges[0].amount,
        amount: last.amount,
        min: amounts().min().unwrap_or(0),
        max: amounts().max().unwrap_or(0),
        last_date: last.date.clone(),
        next_date: c.query_row(
            "SELECT date(?1, ?2)",
            [&last.date, &format!("+{gap} days")],
            |r| r.get(0),
        )?,
        by_hand,
    })
}

/// The next expected one first.
pub(super) fn find_subscriptions(c: &Connection, ws: &str) -> Res<Vec<Subscription>> {
    let now = date_ordinal(&today()).unwrap_or(0);
    let spending = Filter {
        // One typed ahead for a later day of this month is in "spent", so it isn't due again.
        to: Some(month_days(&today()[..7])?.1),
        kind: Some("out".into()),
        counts: Some("spending".into()),
        ..Default::default()
    };
    let rows = Found::new(c, ws, &spending)?.read(
        c,
        "id, date, name, category, amount, currency",
        "ORDER BY date, id",
        |r| {
            let date: String = r.get(1)?;
            let charge = Charge {
                id: r.get(0)?,
                day: date_ordinal(&date).unwrap_or(0),
                date,
                name: r.get(2)?,
                category: r.get(3)?,
                amount: r.get(4)?,
            };
            Ok((r.get::<_, String>(5)?, charge))
        },
    )?;
    let mut by_shop: HashMap<(String, String), Vec<Charge>> = HashMap::new();
    for (currency, charge) in rows {
        by_shop
            .entry((shop(&charge.name), currency))
            .or_default()
            .push(charge);
    }
    let hidden = marks(c, ws, "recurring")?;
    let bills = marks(c, ws, "bill")?;
    let mut out: Vec<Subscription> = Vec::new();
    for ((shop, currency), charges) in &by_shop {
        // Each charge is in one subscription only, or two could get the same `key`.
        let mut used: HashSet<i64> = HashSet::new();
        // From the smallest amount up, one joins while it is near the smallest of its group.
        let mut sorted: Vec<&Charge> = charges.iter().collect();
        sorted.sort_by_key(|c| c.amount);
        while let Some(smallest) = sorted.first() {
            let size = sorted.partition_point(|c| near(smallest.amount, c.amount));
            let mut group: Vec<&Charge> = sorted.drain(..size).collect();
            group.sort_by_key(|c| (c.day, c.id));
            let mut gaps: Vec<i64> = group.windows(2).map(|w| w[1].day - w[0].day).collect();
            gaps.sort_unstable();
            let is_monthly = group.len() >= 3
                && (26..=35).contains(&gaps[gaps.len() / 2])
                && now - group[group.len() - 1].day <= 70;
            if is_monthly {
                used.extend(group.iter().map(|c| c.id));
                out.push(made_of(
                    c,
                    shop,
                    currency,
                    &group,
                    gaps[gaps.len() / 2],
                    false,
                )?);
            }
        }
        for bill in charges.iter().filter(|c| bills.contains(&c.id.to_string())) {
            if !used.contains(&bill.id) {
                let near_it = |c: &&Charge| {
                    near(c.amount, bill.amount)
                        && near(bill.amount, c.amount)
                        && !used.contains(&c.id)
                };
                let charges: Vec<&Charge> = charges.iter().filter(near_it).collect();
                out.push(made_of(c, shop, currency, &charges, 30, true)?);
                used.extend(charges.iter().map(|c| c.id));
            }
        }
    }
    out.retain(|s| !hidden.iter().any(|key| hides(key, s)));
    out.sort_by(|a, b| {
        a.next_date
            .cmp(&b.next_date)
            .then_with(|| a.key().cmp(&b.key()))
    });
    Ok(out)
}

/// `key` (of this one, or of an earlier state of it) is a "not a subscription" of the user.
fn hides(key: &str, s: &Subscription) -> bool {
    // The amounts of a bill can be more than 20 % apart, then it doesn't cover its own first.
    if key == s.key() {
        return true;
    }
    let parts: Vec<&str> = key.rsplitn(3, ':').collect();
    let [amount, currency, shop] = parts[..] else {
        return false;
    };
    amount
        .parse()
        .is_ok_and(|amount| s.covers(shop, currency, amount))
}

/// "This is a monthly bill": adds one by hand, if it isn't known already.
pub(super) fn add_bill(c: &Connection, ws: &str, id: i64) -> Res<()> {
    let p = payment(c, ws, id)?;
    if p.kind != "expense" {
        return Err("Only a payment that you made can be a monthly bill.".into());
    }
    let form = shop(&p.name);
    let known = find_subscriptions(c, ws)?;
    if known.iter().any(|s| s.covers(&form, &p.currency, p.amount)) {
        return Ok(());
    }
    add_mark(c, ws, "bill", &id.to_string())?;
    // The user has changed their mind about "not a subscription".
    for key in marks(c, ws, "recurring")? {
        let amount = key
            .strip_prefix(&format!("{form}:{}:", p.currency))
            .and_then(|a| a.parse().ok());
        if amount.is_some_and(|a| near(a, p.amount) && near(p.amount, a)) {
            c.execute(
                "DELETE FROM fin_marks WHERE workspace = ?1 AND kind = 'recurring' AND key = ?2",
                [ws, &key],
            )?;
        }
    }
    Ok(())
}

pub(super) fn subscriptions(c: &Connection, ws: &str) -> Res<Value> {
    let list = find_subscriptions(c, ws)?;
    let mut totals = Vec::new();
    for currency in currencies(c, ws)? {
        let mut amounts = list
            .iter()
            .filter(|s| s.currency == currency)
            .map(|s| s.amount)
            .peekable();
        if amounts.peek().is_some() {
            let total = to_major(amounts.sum(), decimals(&currency));
            totals.push(json!({ "currency": currency, "amount": total }));
        }
    }
    let list: Vec<Value> = list.iter().map(Subscription::to_json).collect();
    Ok(json!({ "subscriptions": list, "totals": totals }))
}
