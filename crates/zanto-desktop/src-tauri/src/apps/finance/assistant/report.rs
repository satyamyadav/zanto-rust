//! `report` (spec 12): the model says what to show, zanto adds up and draws the block. The
//! model never gives a number. Rows and balances come from the queries of the pages.

use super::periods::*;
use super::said::{account_words, currency_of, ends_name, has_words, month_word, plain};
use super::*;
use crate::assistant::Report;
use serde_json::Map;

/// The most characters of what the model gets back.
const MOST_TOLD: usize = 3000;
/// The newest months that a chart draws, and the largest groups.
const MOST_MONTHS: usize = 12;
const LARGEST: usize = 5;
const MOST_ROWS: usize = 500;
const MOST_BLOCKS: usize = 3;
const NO_CATEGORY: &str = "Without a category";
/// The currency codes of ISO 4217: one that is named and that no account has is said.
pub(super) const CODES: &str =
    "AED AFN ALL AMD ANG AOA ARS AUD AWG AZN BAM BBD BDT BGN BHD BIF BMD BND \
    BOB BRL BSD BTN BWP BYN BZD CAD CDF CHF CLP CNY COP CRC CUP CVE CZK DJF DKK DOP DZD EGP ERN \
    ETB EUR FJD FKP GBP GEL GHS GIP GMD GNF GTQ GYD HKD HNL HTG HUF IDR ILS INR IQD IRR ISK JMD \
    JOD JPY KES KGS KHR KMF KPW KRW KWD KYD KZT LAK LBP LKR LRD LSL LYD MAD MDL MGA MKD MMK MNT \
    MOP MRU MUR MVR MWK MXN MYR MZN NAD NGN NIO NOK NPR NZD OMR PAB PEN PGK PHP PKR PLN PYG QAR \
    RON RSD RUB RWF SAR SBD SCR SDG SEK SGD SHP SLE SOS SRD SSP STN SVC SYP SZL THB TJS TMT TND \
    TOP TRY TTD TWD TZS UAH UGX USD UYU UZS VES VND VUV WST XAF XCD XOF XPF YER ZAR ZMW ZWG";
/// Codes that are words too: a currency only in capitals.
const WORD_CODES: &str = "ALL AMD ANG ARS AWG BAM BOB COP CUP GEL KHR LAK MAD MOP MUR NAD PAB \
    PEN PHP RON RUB SAR SOS TOP TRY YER";

#[derive(Debug, Clone, Copy, PartialEq)]
enum Show {
    Spending,
    Income,
    Balances,
    Budgets,
}

impl Show {
    fn word(self) -> &'static str {
        match self {
            Show::Spending => "spending",
            Show::Income => "income",
            Show::Balances => "balances",
            Show::Budgets => "budgets",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Show::Spending => "Spending",
            Show::Income => "Income",
            Show::Balances => "Balances",
            Show::Budgets => "Budgets",
        }
    }

    /// The first is the default.
    fn by(self) -> &'static [By] {
        match self {
            Show::Spending | Show::Income => &[By::Category, By::Month, By::Account, By::Shop],
            Show::Balances => &[By::Account, By::Month],
            Show::Budgets => &[By::Category],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum By {
    Category,
    Month,
    Account,
    Shop,
}

impl By {
    fn word(self) -> &'static str {
        match self {
            By::Category => "category",
            By::Month => "month",
            By::Account => "account",
            By::Shop => "shop",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum As {
    Chart,
    Table,
    Number,
}

// ── "only" ───────────────────────────────────────────────────────────────────

/// What names a grouping or an argument, not a thing.
const ARGUMENTS: &str = "category categories month months account accounts shop shops spending \
    expenses income payments balance balances budget budgets chart table number";

/// One name of `only`.
enum One {
    Category(String),
    Account(Chosen),
    /// The words that stand in the shop's name form.
    Shop {
        words: String,
        title: String,
    },
}

struct Chosen {
    id: i64,
    name: String,
    currency: String,
}

/// What the block is limited to: of each kind that has something, all have to hold.
#[derive(Default)]
struct Only {
    categories: Vec<String>,
    accounts: Vec<Chosen>,
    /// The words and the title.
    shop: Option<(String, String)>,
}

impl Only {
    fn is_all(&self) -> bool {
        self.categories.is_empty() && self.accounts.is_empty() && self.shop.is_none()
    }

    /// Two categories or accounts are added together; one shop at a time.
    fn add(&mut self, one: One) -> Result<(), ToolError> {
        match one {
            One::Category(name) => {
                if !self.categories.contains(&name) {
                    self.categories.push(name);
                }
            }
            One::Account(account) => {
                if !self.accounts.iter().any(|a| a.id == account.id) {
                    self.accounts.push(account);
                }
            }
            One::Shop { words, title } => {
                if self.shop.as_ref().is_some_and(|s| s.0 != words) {
                    return Err(error("`only` takes one shop. Call once for each."));
                }
                self.shop = Some((words, title));
            }
        }
        Ok(())
    }

    fn category_names(&self) -> Vec<String> {
        self.categories.iter().map(|c| short(c)).collect()
    }

    fn account_names(&self) -> Vec<String> {
        self.accounts.iter().map(|a| short(&a.name)).collect()
    }
}

/// What the call works with.
struct Data {
    accounts: Vec<Account>,
    categories: Vec<Category>,
    /// The names of all payments of accounts for payments, the newest first.
    names: Vec<String>,
}

fn data(env: &Env) -> Result<Data, ToolError> {
    env.read(|c, ws| {
        Ok(Data {
            accounts: load_accounts(c, ws)?,
            categories: load_categories(c, ws)?,
            names: Found::new(c, ws, &Filter::default())?.read(
                c,
                "name",
                &format!("{NOT_ON_DEPOSIT} ORDER BY date DESC, id DESC"),
                |r| r.get(0),
            )?,
        })
    })
}

/// The shops whose name form has `words`: each by the name of its newest payment.
fn shops_with(data: &Data, words: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let all = data.names.iter().filter_map(|name| {
        let form = shop(name);
        (has_words(&form, words) && seen.insert(form)).then(|| short(name))
    });
    all.collect()
}

/// A singular, and both plurals.
fn forms(word: &str) -> Vec<String> {
    let one = match word.strip_suffix("ies") {
        Some(stem) => format!("{stem}y"),
        None => word.strip_suffix('s').unwrap_or(word).to_string(),
    };
    let mut all = vec![word.to_string(), format!("{one}s"), format!("{one}es")];
    if let Some(stem) = one.strip_suffix('y') {
        all.push(format!("{stem}ies"));
    }
    all.push(one);
    all
}

/// The most names that `only` may have.
const MOST_NAMES: usize = 20;

/// The names in `only`: the lines of a list, each as a whole or cut at ",", "+", "&" and
/// "and". A name of the user that has one of these stays whole.
fn parts_of(given: &str, data: &Data) -> Result<Vec<String>, ToolError> {
    let too_many = || error(format!("`only` takes at most {MOST_NAMES} names."));
    let is_name = |text: &str| {
        let text = plain(text);
        let accounts = data.accounts.iter();
        let mut accounts = accounts.flat_map(|a| account_words(&a.name));
        accounts.any(|name| name == text)
            || data.categories.iter().any(|c| plain(&c.name) == text)
            || category_meant(&data.categories, &text).is_some()
            || !shops_with(data, &shop(&text)).is_empty()
    };
    let mut out = Vec::new();
    let mut cut = 0;
    for line in given.lines() {
        // Byte for byte as `line`, so that the places fit.
        let small = line.to_ascii_lowercase();
        let signs = small.match_indices([',', '+', '&']);
        let mut cuts: Vec<(usize, usize)> = signs
            .chain(small.match_indices(" and "))
            .map(|(at, cut)| (at, at + cut.len()))
            .collect();
        cuts.sort_unstable();
        let mut pieces = Vec::new();
        let mut from = 0;
        for (at, to) in cuts.into_iter().chain([(line.len(), line.len())]) {
            if at >= from && !line[from..at].trim().is_empty() {
                pieces.push((from, at));
            }
            from = from.max(to);
        }
        // Before the names are looked up: that takes long for many pieces. A name may be
        // several.
        cut += pieces.len();
        if cut > 2 * MOST_NAMES {
            return Err(too_many());
        }
        let mut first = 0;
        while first < pieces.len() {
            let joined = |last: usize| line[pieces[first].0..pieces[last].1].trim();
            // The longest name that begins here, else the one piece.
            let last = (first + 1..pieces.len())
                .rev()
                .find(|&last| is_name(joined(last)))
                .unwrap_or(first);
            out.push(joined(last).to_string());
            first = last + 1;
        }
    }
    match out.len() > MOST_NAMES {
        true => Err(too_many()),
        false => Ok(out),
    }
}

/// `only` as zanto uses it: each of its names, as far as `one_of` takes it.
fn only_of(show: Show, given: Option<&str>, said: &Said, data: &Data) -> Result<Only, ToolError> {
    let parts = parts_of(given.unwrap_or(""), data)?;
    let mut only = Only::default();
    for part in &parts {
        if let Some(one) = one_of(show, part, parts.len() > 1, said, data)? {
            only.add(one)?;
        }
    }
    Ok(only)
}

/// One name of `only`. One that the user never said is dropped; one that they said and
/// that there is nothing of is refused. `of_several`: the refusal says which one.
fn one_of(
    show: Show,
    given: &str,
    of_several: bool,
    said: &Said,
    data: &Data,
) -> Result<Option<One>, ToolError> {
    let mut wanted = plain(given);
    // "May" or "this month" as `only` is the model's mistake, unless the user said a whole name
    // that has it: "at May Fair".
    let said_whole = || {
        let accounts = data.accounts.iter().flat_map(|a| account_words(&a.name));
        let categories = data.categories.iter().flat_map(|c| words_for(&c.name));
        let shops = data.names.iter().flat_map(|n| [plain(&short(n)), shop(n)]);
        let mut all = accounts.chain(categories).chain(shops);
        all.any(|name| has_words(&name, &wanted) && said.text(&name))
    };
    if !said_whole() {
        wanted = without_time(&wanted, &today());
    }
    // A grouping or an argument as `only` is the model's mistake too: "Category", "shop".
    let accounts = data.accounts.iter().map(|a| &a.name);
    let mut own = accounts.chain(data.categories.iter().map(|c| &c.name));
    if wanted.is_empty() || among(ARGUMENTS, &wanted) && !own.any(|n| plain(n) == wanted) {
        return Ok(None);
    }
    let account = data
        .accounts
        .iter()
        .find(|a| plain(&a.name) == wanted)
        .or_else(|| {
            let mut all = data.accounts.iter();
            all.find(|a| account_words(&a.name).contains(&wanted))
        });
    let category = category_meant(&data.categories, &wanted);
    let shop_words = shop(&wanted);
    let mut words = forms(&wanted);
    words.extend(account.iter().flat_map(|a| account_words(&a.name)));
    if let Some(c) = category {
        words.extend(words_for(&c.name).iter().flat_map(|w| forms(w)));
    }
    let spoken: Vec<&String> = words.iter().filter(|w| said.text(w)).collect();
    if spoken.is_empty() {
        return Ok(None);
    }
    let flows = matches!(show, Show::Spending | Show::Income);
    let category = category.filter(|_| flows || show == Show::Budgets);
    let budget_account = show == Show::Budgets && account.is_some();
    let account = account.filter(|_| flows || show == Show::Balances);
    let shops = match flows {
        true => shops_with(data, &shop_words),
        false => Vec::new(),
    };
    let now = said.now();
    let after = |lead: &str, end: &str| {
        words.iter().any(|w| {
            ["", "my ", "the "]
                .iter()
                .any(|the| has_words(now, &format!("{lead} {the}{w}{end}")))
        })
    };
    let as_account = account.map(|a| {
        One::Account(Chosen {
            id: a.id,
            name: a.name.clone(),
            currency: a.currency.clone(),
        })
    });
    let as_category = category.map(|c| One::Category(c.name.clone()));
    let as_shop = (!shops.is_empty()).then(|| One::Shop {
        words: shop_words.clone(),
        title: match shops.as_slice() {
            [one] => one.clone(),
            [a, b] => format!("{a} and {b}"),
            all => format!("{} shops with \"{shop_words}\"", all.len()),
        },
    });
    let said_account = after("from", " account") || after("in", " account");
    let mut order = [as_category, as_account, as_shop];
    if said_account || after("from", "") && category.is_none() {
        order.swap(0, 1);
    } else if after("at", "") {
        order.swap(0, 2);
    }
    if after("on", "") {
        order.sort_by_key(|o| !matches!(o, Some(One::Category(_))));
    }
    if let Some(only) = order.into_iter().flatten().next() {
        return Ok(Some(only));
    }
    let given = given.trim();
    let left_out = match of_several {
        true => format!("\"{given}\" out of `only`"),
        false => "`only` out".into(),
    };
    if budget_account {
        return Err(error(format!(
            "Budgets have no accounts. Leave {left_out}."
        )));
    }
    // What there is, and the block can't be limited to.
    let known = category_meant(&data.categories, &wanted).is_some()
        || !shops_with(data, &shop_words).is_empty();
    if known && show == Show::Balances {
        return Err(error(format!(
            "Balances take only accounts in `only`. Leave \"{given}\" out."
        )));
    }
    if known && show == Show::Budgets {
        return Err(error(format!(
            "Budgets take only categories in `only`. Leave \"{given}\" out."
        )));
    }
    let (what, all, names) = match show == Show::Balances || has_words(now, "account") {
        true => (
            "account",
            "Accounts",
            data.accounts.iter().map(|a| a.name.as_str()).collect(),
        ),
        false => (
            "category",
            "Categories",
            data.categories
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
        ),
    };
    Err(error(format!(
        "There is no {what} \"{given}\". {all}: {}.",
        names.join(", ")
    )))
}

// ── Rows ─────────────────────────────────────────────────────────────────────

/// A payment that counts as spending or as income.
struct Row {
    date: String,
    category: Option<String>,
    account: i64,
    name: String,
    currency: String,
    /// What it adds: a refund takes from spending.
    minor: i64,
}

/// The rows of the pages' filters `counts: spending` and `counts: income`.
fn rows(env: &Env, show: Show, period: &Period, only: &Only) -> Result<Vec<Row>, ToolError> {
    env.read(|c, ws| {
        let filter = Filter {
            from: Some(period.from.clone()),
            to: Some(period.to.clone()),
            counts: Some(show.word().into()),
            categories: (!only.categories.is_empty())
                .then(|| only.categories.iter().cloned().map(Some).collect()),
            account_ids: (!only.accounts.is_empty())
                .then(|| only.accounts.iter().map(|a| a.id).collect()),
            ..Default::default()
        };
        let sign = if show == Show::Income { -1 } else { 1 };
        let mut all = Found::new(c, ws, &filter)?.read(
            c,
            "date, category, account_id, name, currency,
             CASE direction WHEN 'out' THEN amount ELSE -amount END",
            "ORDER BY date DESC, id DESC",
            |r| {
                Ok(Row {
                    date: r.get(0)?,
                    category: r.get(1)?,
                    account: r.get(2)?,
                    name: r.get(3)?,
                    currency: r.get(4)?,
                    minor: sign * r.get::<_, i64>(5)?,
                })
            },
        )?;
        if let Some(two) = &period.two {
            all.retain(|r| two.iter().any(|m| r.date.starts_with(m.as_str())));
        }
        if let Some((words, _)) = &only.shop {
            all.retain(|r| has_words(&shop(&r.name), words));
        }
        Ok(all)
    })
}

/// Rows by what they belong to, a column for each of `columns`. Amounts in minor units; None:
/// nobody knows it.
struct Grid {
    /// What each row is, and its values.
    rows: Vec<(String, Vec<Option<i64>>)>,
    columns: Vec<String>,
}

impl Grid {
    fn sum(row: &[Option<i64>]) -> i64 {
        row.iter().flatten().sum()
    }

    /// None: nobody knows any value of the column.
    fn totals(&self) -> Vec<Option<i64>> {
        (0..self.columns.len())
            .map(|at| Grid::column(&self.rows, at))
            .collect()
    }

    fn column(rows: &[(String, Vec<Option<i64>>)], at: usize) -> Option<i64> {
        let known: Vec<i64> = rows.iter().filter_map(|r| r.1[at]).collect();
        (!known.is_empty()).then(|| known.iter().sum())
    }

    /// The largest first: what is below 0 is last by that, and what nobody knows.
    fn largest_first(&mut self) {
        self.rows.sort_by_cached_key(|(name, row)| {
            let known = row.iter().any(Option::is_some);
            (!known, -Grid::sum(row), name.clone())
        });
    }
}

fn number(minor: Option<i64>, currency: &str) -> Value {
    minor.map_or(Value::Null, |m| json!(to_major(m, decimals(currency))))
}

fn exact(minor: i64, currency: &str) -> String {
    format!("{} {currency}", signed(minor, decimals(currency)))
}

/// The names of the user that a row has only the start of.
fn cut_names(data: &Data) -> Vec<(String, String)> {
    let accounts: Vec<&str> = data.accounts.iter().map(|a| a.name.as_str()).collect();
    let categories: Vec<&str> = data.categories.iter().map(|c| c.name.as_str()).collect();
    let shops = data.names.iter().map(|n| (short(n), n.as_str()));
    let all = labels(&accounts).into_iter().zip(accounts);
    all.chain(labels(&categories).into_iter().zip(categories))
        .chain(shops)
        .filter(|(label, full)| label != full)
        .map(|(label, full)| (label, full.to_string()))
        .collect()
}

/// The names of different things as their rows have them, in the order given: cut, and those
/// that are cut alike with a number.
fn labels(names: &[&str]) -> Vec<String> {
    let mut alike: HashMap<String, usize> = HashMap::new();
    for name in names {
        *alike.entry(short(name)).or_default() += 1;
    }
    let mut seen: HashMap<String, usize> = HashMap::new();
    let label = |name: &&str| {
        let cut = short(name);
        if alike[&cut] == 1 {
            return cut;
        }
        let number = seen.entry(cut.clone()).or_default();
        *number += 1;
        format!("{cut} ({number})")
    };
    names.iter().map(label).collect()
}

/// Sends a block of `report`, with the whole of the names that it shows cut: "full", which the
/// window has on hover. Only names that are in the block.
fn send(
    turn: &Turn,
    kind: BlockKind,
    title: String,
    mut data: Map<String, Value>,
    full: &[(String, String)],
) {
    let labels = [data.get("labels"), data.get("all").map(|a| &a["labels"])];
    let labels = labels.into_iter().flatten().filter_map(Value::as_array);
    let rows = data.get("rows").and_then(Value::as_array).into_iter();
    let shown: HashSet<&str> = labels
        .flatten()
        .chain(rows.flatten().map(|row| &row["name"]))
        .filter_map(Value::as_str)
        .collect();
    let mut names = Map::new();
    for (cut, name) in full.iter().filter(|f| shown.contains(f.0.as_str())) {
        names.entry(cut.clone()).or_insert_with(|| json!(name));
    }
    if !names.is_empty() {
        data.insert("full".into(), Value::Object(names));
    }
    card(turn, kind, title, Value::Object(data));
}

fn not_shown(rows: usize) -> String {
    format!("{rows} more rows are not shown.")
}

/// A name as a row or a title has it.
fn short(name: &str) -> String {
    name.chars().take(40).collect::<String>().replace('\n', " ")
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Shape {
    Number,
    Table,
    /// Upright bars by month.
    Bars,
    /// Flat bars with name and amount.
    Flat,
    Line,
}

/// Which block the result is (spec 12, "The block").
fn shape(show: Show, by: By, wanted: Option<As>, grid: &Grid) -> Shape {
    let chart = match (show, by) {
        (Show::Balances, By::Month) => Shape::Line,
        (_, By::Month) => Shape::Bars,
        _ => Shape::Flat,
    };
    match wanted {
        Some(As::Number) if show != Show::Budgets => Shape::Number,
        Some(As::Chart) => chart,
        Some(_) => Shape::Table,
        None if show == Show::Budgets => Shape::Table,
        None if grid.rows.len() * grid.columns.len() == 1 => Shape::Number,
        None if by == By::Month || grid.rows.len() >= 3 => chart,
        None => Shape::Table,
    }
}

/// What a block says beside its values.
struct Meta {
    title: String,
    currency: String,
    /// "Spent", "Income", "Balance": the name of a single column.
    what: &'static str,
    by: By,
    /// Beside the values, never with an amount.
    notes: Vec<String>,
    /// Sent with every block: `filter`, `report`, `also`, `doubts`.
    more: Map<String, Value>,
    /// For `send`.
    full: Vec<(String, String)>,
}

/// The block, saved in the chat as every card of zanto. Its amounts are only numbers, so that
/// "Hide amounts" can hide them.
fn draw(turn: &Turn, shape: Shape, mut grid: Grid, mut meta: Meta) {
    let currency = meta.currency.clone();
    let value = |minor: Option<i64>| number(minor, &currency);
    let columns = grid.columns.clone();
    let name_of = |column: &str| match columns.len() {
        1 => format!("{} ({currency})", meta.what),
        _ => format!("{column} ({currency})"),
    };
    let mut data = std::mem::take(&mut meta.more);
    data.insert("currency".into(), json!(currency));
    // Balances of several months are never added: the number is that of the last one.
    let month_ends = meta.what == "Balance" && meta.by == By::Month;
    if month_ends && shape == Shape::Number {
        grid.rows.drain(..grid.rows.len().saturating_sub(1));
        if let Some((month, _)) = grid.rows.first() {
            meta.title = format!("{}, end of {month}", meta.title);
        }
    }
    // Before the totals: a total is that of the bars.
    if meta.by == By::Month && matches!(shape, Shape::Bars | Shape::Line) {
        let extra = grid.rows.len().saturating_sub(MOST_MONTHS);
        if extra > 0 {
            grid.rows.drain(..extra);
            meta.title += &format!(", the newest {MOST_MONTHS} months");
            // What "Open" shows, and the months, are those of the bars.
            if let Some(months) = data.get_mut("months").and_then(Value::as_array_mut) {
                months.drain(..months.len().saturating_sub(MOST_MONTHS));
                let first = months.first().and_then(Value::as_str).unwrap_or_default();
                let from = format!("{first}-01");
                if let Some(filter) = data.get_mut("filter").and_then(Value::as_object_mut) {
                    filter.insert("from".into(), json!(from));
                }
            }
        }
    }
    let totals = grid.totals();
    if let ([one], false) = (totals.as_slice(), month_ends && shape != Shape::Number) {
        data.insert("total".into(), value(*one));
    }
    let kind = match shape {
        Shape::Number => {
            let items: Vec<Value> = columns
                .iter()
                .zip(totals)
                .map(|(column, sum)| {
                    let value = sum.map_or(json!("unknown"), |s| value(Some(s)));
                    json!({ "label": name_of(column), "value": value })
                })
                .collect();
            data.insert("items".into(), json!(items));
            BlockKind::Metric
        }
        Shape::Table => {
            let first = match meta.by {
                By::Category => "Category",
                By::Month => "Month",
                By::Account => "Account",
                By::Shop => "Shop",
            };
            let mut heads = vec![json!({ "key": "name", "label": first, "align": "left" })];
            heads.extend(columns.iter().enumerate().map(|(at, column)| {
                json!({ "key": format!("v{at}"), "label": name_of(column), "align": "right", "money": true })
            }));
            if grid.rows.len() > MOST_ROWS {
                let cut = grid.rows.len() - MOST_ROWS;
                grid.rows.truncate(MOST_ROWS);
                meta.notes.push(not_shown(cut));
            }
            let rows: Vec<Value> = grid
                .rows
                .iter()
                .map(|(name, values)| {
                    let mut row = Map::new();
                    row.insert("name".into(), json!(name));
                    for (at, v) in values.iter().enumerate() {
                        let shown = match v {
                            Some(_) => value(*v),
                            // Of payments: a month before the first one.
                            None if meta.what != "Balance" => json!("no data"),
                            None => json!("unknown"),
                        };
                        row.insert(format!("v{at}"), shown);
                    }
                    Value::Object(row)
                })
                .collect();
            data.insert("columns".into(), json!(heads));
            data.insert("rows".into(), json!(rows));
            BlockKind::Table
        }
        _ => {
            if shape == Shape::Flat && grid.rows.len() > LARGEST {
                // The largest by name, the rest as one. What is below 0 or unknown stays by
                // name, last.
                let (below, mut rows): (Vec<_>, Vec<_>) = std::mem::take(&mut grid.rows)
                    .into_iter()
                    .partition(|r| Grid::sum(&r.1) < 0 || r.1.iter().all(Option::is_none));
                if rows.len() > LARGEST {
                    // Every row, for "Show as table".
                    let every = || rows.iter().chain(&below).take(MOST_ROWS);
                    let labels: Vec<&String> = every().map(|r| &r.0).collect();
                    let series: Vec<Value> = columns
                        .iter()
                        .enumerate()
                        .map(|(at, column)| {
                            let values: Vec<Value> = every().map(|r| value(r.1[at])).collect();
                            json!({ "name": name_of(column), "values": values })
                        })
                        .collect();
                    let mut all = json!({ "labels": labels, "series": series });
                    let cut = (rows.len() + below.len()).saturating_sub(MOST_ROWS);
                    if cut > 0 {
                        all["note"] = json!(not_shown(cut));
                    }
                    data.insert("all".into(), all);
                    let rest = rows.split_off(LARGEST);
                    let sums = (0..columns.len())
                        .map(|at| Grid::column(&rest, at))
                        .collect();
                    rows.push((format!("All others ({})", rest.len()), sums));
                }
                rows.extend(below);
                grid.rows = rows;
            }
            let labels: Vec<&str> = grid.rows.iter().map(|r| r.0.as_str()).collect();
            let series: Vec<Value> = columns
                .iter()
                .enumerate()
                .map(|(at, column)| {
                    let values: Vec<Value> = grid.rows.iter().map(|r| value(r.1[at])).collect();
                    json!({ "name": name_of(column), "values": values })
                })
                .collect();
            data.insert(
                "type".into(),
                json!(if shape == Shape::Line { "line" } else { "bar" }),
            );
            data.insert("flat".into(), json!(shape == Shape::Flat));
            data.insert("labels".into(), json!(labels));
            data.insert("series".into(), json!(series));
            BlockKind::Chart
        }
    };
    data.insert("notes".into(), json!(meta.notes));
    send(turn, kind, meta.title, data, &meta.full);
}

// ── What the model gets ──────────────────────────────────────────────────────

/// A part of the result: a heading and its rows. A row: what it is worth (None: nobody knows),
/// in which currency, and the line.
#[derive(Default)]
struct Part {
    head: String,
    /// Cut rows add up to a number that means something.
    summed: bool,
    rows: Vec<(Option<i64>, String, String)>,
}

impl Part {
    fn line(text: impl Into<String>) -> Part {
        Part {
            head: text.into(),
            ..Default::default()
        }
    }
}

/// A chart that is cut to the newest months, with both ends.
fn shows_only(from: &str, to: &str) -> Part {
    Part::line(format!(
        "The chart shows only {} to {}.",
        month_year(from),
        month_year(to)
    ))
}

/// The result, the doubts last, at most `MOST_TOLD` characters: the smallest rows of the
/// longest list go first, so that every list keeps its largest.
fn told(mut parts: Vec<Part>, doubts: &str) -> String {
    let frame = outside(String::new()).len() + doubts.chars().count() + 1;
    let most = MOST_TOLD.saturating_sub(frame);
    // Per part: the rows that are gone, how many of them are unknown, and their sum.
    let mut gone = vec![(0usize, 0usize, 0i64, String::new()); parts.len()];
    loop {
        let text = parts
            .iter()
            .zip(&gone)
            .flat_map(|(part, (n, unknown, sum, currency))| {
                let rest = match (part.summed, unknown) {
                    (true, 0) => format!(", {}", exact(*sum, currency)),
                    (true, u) if u < n => {
                        format!(", {} and {u} unknown", exact(*sum, currency))
                    }
                    (_, 0) => String::new(),
                    (_, u) => format!(", {u} unknown"),
                };
                let more = (*n > 0).then(|| format!("- and {n} more{rest}"));
                let head = (!part.head.is_empty()).then(|| part.head.clone());
                let rows = part.rows.iter().map(|r| r.2.clone());
                head.into_iter().chain(rows).chain(more).collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
            .join("\n");
        let longest = parts
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.rows.is_empty())
            .max_by_key(|(_, p)| p.rows.iter().map(|r| r.2.len()).sum::<usize>())
            .map(|(at, p)| {
                let size = |i: &usize| p.rows[*i].0.map_or(0, i64::abs);
                let smallest = (0..p.rows.len()).rev().min_by_key(size);
                (at, smallest.unwrap_or(0))
            });
        match longest.filter(|_| text.chars().count() > most) {
            Some((at, i)) => {
                let row = parts[at].rows.remove(i);
                let (n, unknown, sum, _) = gone[at];
                gone[at] = (
                    n + 1,
                    unknown + usize::from(row.0.is_none()),
                    sum + row.0.unwrap_or(0),
                    row.1,
                );
            }
            None => {
                let text: String = text.chars().take(most).collect();
                return format!("{}\n{doubts}", outside(text));
            }
        }
    }
}

// ── Doubts ───────────────────────────────────────────────────────────────────

/// Only what zanto knows may still change the numbers. A missing statement only if it is in
/// the period.
fn open_doubts(
    env: &Env,
    currency: Option<&str>,
    period: &Period,
) -> Result<Vec<String>, ToolError> {
    let q = env.read(|c, ws| Ok(quality(c, ws, currency)?))?;
    let mut all = Vec::new();
    for (key, one, many) in [
        (
            "matchesWaiting",
            "possible double or transfer waits for an answer",
            "possible doubles or transfers wait for an answer",
        ),
        (
            "heldStatements",
            "statement is held and not counted",
            "statements are held and not counted",
        ),
        (
            "uncheckedStatements",
            "statement is not checked against a balance",
            "statements are not checked against a balance",
        ),
    ] {
        match q[key].as_i64().unwrap_or(0) {
            0 => {}
            1 => all.push(format!("1 {one}")),
            n => all.push(format!("{n} {many}")),
        }
    }
    for gap in q["gaps"].as_array().into_iter().flatten() {
        let text = |key: &str| gap[key].as_str().unwrap_or("").to_string();
        let (from, to) = (text("from"), text("to"));
        if from < period.to && to > period.from && from.len() == 10 && to.len() == 10 {
            all.push(format!(
                "a statement of {} seems to be missing between {} and {}",
                short(&text("account")),
                day_label(&from),
                day_label(&to)
            ));
        }
    }
    Ok(all)
}

fn say_doubts(all: &[String]) -> String {
    let head = match all.len() {
        0 => return "No doubts about the data.".into(),
        1 => "1 thing may still change these numbers, say it".into(),
        n => format!("{n} things may still change these numbers, say them"),
    };
    let list: String = all.join("; ").chars().take(500).collect();
    format!("{head}: {list}.")
}

// ── The call ─────────────────────────────────────────────────────────────────

/// What one call asks for, after the defaults.
struct Query {
    show: Show,
    by: Option<By>,
    shape: Option<As>,
    only: Only,
    /// From the message, else from the model.
    period: Option<Period>,
    /// The model's period was refused in this answer, and the message's own wasn't read.
    misread: bool,
    /// No period is from the message or the model, and the message names a time.
    unasked: bool,
    /// The message excludes something.
    leaves_out: bool,
    today: String,
    /// The currency of an account that the message names.
    named: Option<String>,
    /// A currency that it names and no account has.
    missing: Option<String>,
    /// The names that rows show cut, each with the whole one.
    full: Vec<(String, String)>,
    /// The message names an account of the user, or a category.
    names_account: bool,
    names_category: bool,
}

impl Query {
    /// The query as zanto ran it: the first line of the result.
    fn line(&self, by: By, period: &Period, currency: &str) -> String {
        let kind = |one: &str, many: &str, names: Vec<String>| match names.len() {
            0 => None,
            1 => Some(format!("{one} {}", names[0])),
            _ => Some(format!("{many} {}", names.join(" and "))),
        };
        let kinds: Vec<String> = [
            kind("category", "categories", self.only.category_names()),
            kind("account", "accounts", self.only.account_names()),
            self.only.shop.as_ref().map(|s| format!("shop {}", s.1)),
        ]
        .into_iter()
        .flatten()
        .collect();
        let only = match kinds.is_empty() {
            true => String::new(),
            false => format!(", only {}", kinds.join(", ")),
        };
        let days = match &period.two {
            Some([a, b]) => format!("{a} and {b}"),
            None => format!("{} to {}", period.from, period.to),
        };
        format!(
            "report: {}, by {}, {days}{only}, {currency}. zanto drew it in the chat; don't draw it again.",
            self.show.word(),
            by.word()
        )
    }

    /// For the block: what "Open" shows, and the query for a follow-up.
    fn saved(&self, by: By, period: &Period, currency: &str) -> Map<String, Value> {
        let mut kinds = Map::new();
        let one_or_all = |names: Vec<&String>| match names.as_slice() {
            [] => None,
            [one] => Some(json!(one)),
            all => Some(json!(all)),
        };
        let categories = one_or_all(self.only.categories.iter().collect());
        kinds.extend(categories.map(|c| ("category".to_string(), c)));
        let accounts = one_or_all(self.only.accounts.iter().map(|a| &a.name).collect());
        kinds.extend(accounts.map(|a| ("account".to_string(), a)));
        if let Some((words, _)) = &self.only.shop {
            kinds.insert("shop".into(), json!(words));
        }
        let only = match kinds.is_empty() {
            true => Value::Null,
            false => Value::Object(kinds),
        };
        let mut filter = Map::new();
        if matches!(self.show, Show::Spending | Show::Income) && period.two.is_none() {
            filter.insert("from".into(), json!(period.from));
            filter.insert("to".into(), json!(period.to));
            filter.insert("counts".into(), json!(self.show.word()));
        } else if self.show == Show::Budgets {
            filter.insert("from".into(), json!(period.from));
            filter.insert("to".into(), json!(period.to));
            filter.insert("counts".into(), json!("spending"));
        }
        // No filter of the page finds the payments of a shop as zanto does: its text is also
        // looked for in notes and in the middle of words.
        if self.only.shop.is_some() {
            filter.clear();
        }
        if !filter.is_empty() {
            filter.insert("currency".into(), json!(currency));
            if !self.only.categories.is_empty() {
                filter.insert("categories".into(), json!(self.only.categories));
            }
            if !self.only.accounts.is_empty() {
                let ids: Vec<i64> = self.only.accounts.iter().map(|a| a.id).collect();
                filter.insert("accountIds".into(), json!(ids));
            }
        }
        let mut out = Map::new();
        // "Open" on Transactions is offered only with this: the filter finds what was counted.
        // A block saved before has none, and its filter may find other rows.
        out.insert("exactRows".into(), json!(!filter.is_empty()));
        out.insert(
            "filter".into(),
            match filter.is_empty() {
                true => Value::Null,
                false => Value::Object(filter),
            },
        );
        let query = json!({ "show": self.show.word(), "by": by.word(), "from": period.from,
            "to": period.to, "months": period.two, "only": only,
            "as": self.shape.map(|s| match s { As::Chart => "chart", As::Table => "table", As::Number => "number" }) });
        out.insert("report".into(), query);
        out
    }

    /// Why what was asked for and what is answered differ.
    fn why(&self) -> Option<&'static str> {
        match () {
            _ if self.leaves_out => Some("zanto can't leave anything out here."),
            _ if self.misread => Some("I didn't understand the time you asked for."),
            _ if self.unasked => Some("I didn't get the time you asked for."),
            _ => None,
        }
    }

    /// The one note of a drawing that says so: first why the time or what is left out
    /// differs, else that the block has more than the message named. `by`: how it is split,
    /// none for a single number.
    fn note(&self, shown: &str, by: Option<By>) -> Option<String> {
        if let Some(why) = self.why() {
            return Some(format!("Shown: {shown}. {why}"));
        }
        let all = match () {
            _ if self.names_account && self.only.accounts.is_empty() && by != Some(By::Account) => {
                "accounts"
            }
            _ if self.names_category
                && self.only.categories.is_empty()
                && by != Some(By::Category) =>
            {
                "categories"
            }
            _ => return None,
        };
        Some(format!("Shown: all {all}."))
    }

    /// `line` and why, for an answer without a drawing: nothing is shown there.
    fn noted(&self, line: String) -> String {
        match self.why() {
            Some(why) => format!("{line} {why}"),
            None => line,
        }
    }

    /// " on Groceries from Visa"; "" without `only`.
    fn of_only(&self) -> String {
        let mut out = String::new();
        let categories = self.only.category_names();
        if !categories.is_empty() {
            out += &format!(" on {}", categories.join(" and "));
        }
        if let Some((_, title)) = &self.only.shop {
            out += &format!(" at {title}");
        }
        let accounts = self.only.account_names();
        if !accounts.is_empty() {
            let word = match self.show {
                Show::Balances => "of",
                Show::Income => "into",
                _ => "from",
            };
            out += &format!(" {word} {}", accounts.join(" and "));
        }
        out
    }

    /// "Spending on Groceries by shop, October 2026"
    fn title(&self, by: Option<By>, period: &str) -> String {
        let only = self.of_only();
        let by = by.map_or(String::new(), |by| format!(" by {}", by.word()));
        format!("{}{only}{by}, {period}", self.show.title())
    }
}

/// The currencies that a message names: the first that an account has, and the first that none
/// has. By a code, a word or a sign. `text` as typed: some codes are words.
fn named_currency(text: &str, all: &[String]) -> (Option<String>, Option<String>) {
    let small = text.chars().any(char::is_lowercase);
    let (mut has, mut missing) = (None, None);
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c.is_ascii_digit() || "?!,.:;()/'\"-".contains(c))
        .filter(|w| !w.is_empty())
        .collect();
    // "Pound Shop" and "Dollar Tree" are names: one "pound" or "dollar" is money only where
    // nothing but these follows.
    let ends = |at: usize| {
        words.get(at + 1).is_none_or(|next| {
            let next = next.to_lowercase();
            let of_money = [
                "please", "spending", "expenses", "income", "balance", "balances",
            ];
            let more = [
                "budget", "budgets", "payments", "accounts", "account", "only",
            ];
            of_money.contains(&next.as_str()) || more.contains(&next.as_str())
        })
    };
    for (at, &word) in words.iter().enumerate() {
        let code = word.to_uppercase();
        let is_code = CODES.split_whitespace().any(|c| c == code) || all.contains(&code);
        let means: Vec<&str> = match is_code {
            true if WORD_CODES.split_whitespace().any(|c| c == code)
                && !(word == code && small) =>
            {
                continue
            }
            true => vec![code.as_str()],
            false => {
                let name = word.to_lowercase();
                let one = name.len() > 3 && !name.ends_with('s') && name.is_ascii();
                if one && !ends(at) {
                    continue;
                }
                currency_of(&name, true).map_or(Vec::new(), |codes| codes.to_vec())
            }
        };
        let Some(first) = means.first() else {
            continue;
        };
        match all.iter().find(|c| means.contains(&c.as_str())) {
            Some(c) => has = has.or(Some(c.clone())),
            // "ALL my spending" is no currency.
            None if is_code
                && WORD_CODES.split_whitespace().any(|c| c == code)
                && !(at > 0 && words[at - 1].eq_ignore_ascii_case("in")) => {}
            None => missing = missing.or(Some(first.to_string())),
        }
    }
    (has, missing)
}

/// An account or a category that the message names, and the words that name it there.
struct Named<'a> {
    name: &'a str,
    words: Vec<String>,
}

/// The user's accounts and categories that the message names. A word that only stands in a
/// longer name of the other kind or of a shop doesn't count.
fn names_of_message<'a>(
    said: &Said,
    data: &'a Data,
    only: &Only,
) -> (Vec<Named<'a>>, Vec<Named<'a>>) {
    let shops: Vec<String> = data
        .names
        .iter()
        .flat_map(|n| [plain(&short(n)), shop(n)])
        .collect();
    let accounts: Vec<String> = data
        .accounts
        .iter()
        .flat_map(|a| account_words(&a.name))
        .collect();
    let categories: Vec<String> = data
        .categories
        .iter()
        .flat_map(|c| words_for(&c.name))
        .flat_map(|w| forms(&w))
        .collect();
    // The words of the shop that the block is limited to name that shop.
    let of_shop = only.shop.as_ref().map(|s| s.0.as_str());
    let named = |name: &'a str, mut words: Vec<String>, others: &[String]| {
        words.retain(|term| {
            let longer = others.iter().chain(&shops).filter(|o| *o != term);
            let longer: Vec<String> = longer.cloned().collect();
            !of_shop.is_some_and(|s| has_words(s, term)) && said.mentions_now(term, &longer)
        });
        (!words.is_empty()).then_some(Named { name, words })
    };
    let of_accounts = data.accounts.iter().filter_map(|a| {
        let words = account_words(&a.name).into_iter().collect();
        named(&a.name, words, &categories)
    });
    let of_categories = data.categories.iter().filter_map(|c| {
        let words = words_for(&c.name).iter().flat_map(|w| forms(w)).collect();
        named(&c.name, words, &accounts)
    });
    (of_accounts.collect(), of_categories.collect())
}

/// Names that people use in a sentence for other things too: "my everyday spending", "in
/// cash", "other shops".
const EVERYDAY_WORDS: &str = "everyday daily main current personal joint general own new old \
    spare extra business home fun travel cash shopping spending other";

fn everyday_word(term: &str) -> bool {
    term == "other income" || forms(term).iter().any(|w| among(EVERYDAY_WORDS, w))
}

/// The message has `term` as a name for sure: "from my cash", and of an account also "cash
/// card". "other card" is another card.
fn plain_sign(message: &str, term: &str, account: bool) -> bool {
    let beside = account
        && !forms(term).iter().any(|w| w == "other")
        && ["account", "card"]
            .iter()
            .any(|word| has_words(message, &format!("{term} {word}")));
    beside
        || ["from", "with", "on", "in", "for", "into"]
            .iter()
            .any(|lead| {
                let part = format!("{lead} my {term}");
                message.match_indices(&part).any(|(at, _)| {
                    let before = message[..at].chars().next_back();
                    !before.is_some_and(char::is_alphanumeric)
                        && ends_name(&message[at + part.len()..])
                })
            })
}

/// Before "shopping", these make it something that was done, or another thing: "I went
/// shopping", "food shopping".
const NOT_BOUGHT: &str = "was were am is are been be went go going gone goes doing done i'm we're \
    other another food grocery window weekly";
/// Between those and "shopping": "went out shopping".
const ADVERBS: &str = "out just";
/// After a category's word, these make it part of another thing: "shopping list", "travel card".
const LONGER: &str = "list lists bag bags centre centres center centers trip trips shop shops \
    card cards account accounts insurance";

/// The message has the one-word category `term` as a thing, and says where it was paid from:
/// "how much did shopping by credit card cost", not "I was shopping". "shopping" counts
/// anywhere else, the other everyday words only after a few. "other" never is one.
fn bought_with(message: &str, term: &str, account: &Named) -> bool {
    let paid_from = account.words.iter().any(|name| {
        // "by credit card". "shopping with cash" says no account for sure: an everyday name
        // needs "my" or "the", or "account" or "card" after it.
        let everyday = everyday_word(name) || forms(name).iter().any(|w| w == "savings");
        ["on", "with", "from", "by"].iter().any(|lead| {
            let after = |part: &str| has_words(message, &format!("{lead} {part}"));
            let bare = match everyday {
                true => after(&format!("{name} account")) || after(&format!("{name} card")),
                false => after(name),
            };
            bare || ["my", "the"]
                .iter()
                .any(|the| after(&format!("{the} {name}")))
        })
    });
    let words = Words::new(message, "");
    let thing = (0..words.all.len()).any(|i| {
        let before = words.back(i, 1);
        let bought = match term {
            "shopping" => {
                !among(NOT_BOUGHT, before)
                    && !(among(ADVERBS, before) && among(NOT_BOUGHT, words.back(i, 2)))
            }
            _ => {
                i == 0
                    || ["much", "my", "the", "for", "on"].contains(&before)
                    || month_word(before).is_some()
            }
        };
        words.word(i) == term && bought && !among(LONGER, words.word(i + 1))
    });
    paid_from && thing && term != "other"
}

/// The message has money going into the account: "put into my savings", "pay off my credit
/// card". It isn't spending from it.
fn goes_into(message: &str, account: &Named) -> bool {
    let words = Words::new(message, "").all;
    let has = |list: &str| words.iter().any(|w| among(list, w));
    // "add up" is a sum.
    let added = words.iter().enumerate().any(|(i, w)| {
        among("add adds added adding", w) && words.get(i + 1).is_none_or(|n| n != "up")
    });
    let moved = added
        || has(
            "put puts putting send sends sending sent deposit deposits deposited depositing \
            save saves saved saving move moves moved moving",
        )
        || has("set sets setting") && has("aside");
    let paid = has("pay pays paid paying");
    let topped = has("top tops topped topping");
    account.words.iter().any(|name| {
        let after = |leads: &str| {
            leads.split(' ').any(|lead| {
                ["", "my ", "the "]
                    .iter()
                    .any(|the| has_words(message, &format!("{lead} {the}{name}")))
            })
        };
        moved && after("into to towards off in")
            || paid && (after("into to towards off") || has_words(message, &format!("{name} off")))
            || topped && (after("up") || has_words(message, &format!("{name} up")))
    })
}

/// The category and the account that the model left out of `only`, for zanto to add: the
/// message names exactly one of the kind, `only` has none of that kind, and the block isn't
/// split by it. An everyday word counts only with a plain sign, or for a category as
/// `bought_with` says, and a word for both kinds not at all.
fn left_out_names(
    message: &str,
    show: Show,
    split: By,
    data: &Data,
    only: &Only,
    (accounts, categories): (&[Named], &[Named]),
) -> Vec<One> {
    let kind = match show {
        Show::Spending => "expense",
        Show::Income => "income",
        Show::Balances | Show::Budgets => return Vec::new(),
    };
    // Income doesn't limit spending: "how much of my salary did I spend".
    let categories: Vec<&Named> = categories
        .iter()
        .filter(|n| {
            let mut all = data.categories.iter();
            all.any(|c| c.name == n.name && c.kind == kind)
        })
        .collect();
    let accounts: Vec<&Named> = accounts.iter().collect();
    // Counted before the everyday words go: "Everyday and Visa" are two.
    let one = |all: &[&Named], others: &[&Named], account: bool| match all {
        [n] => {
            let sure = n.words.iter().any(|w| {
                let bought = || match accounts.as_slice() {
                    [from] => !account && bought_with(message, w, from),
                    _ => false,
                };
                (!everyday_word(w) || plain_sign(message, w, account) || bought())
                    && !others.iter().any(|o| o.words.contains(w))
            });
            sure.then(|| n.name.to_string())
        }
        _ => None,
    };
    let category = one(&categories, &accounts, false)
        .filter(|_| only.categories.is_empty() && split != By::Category);
    let account = one(&accounts, &categories, true)
        .filter(|_| only.accounts.is_empty() && split != By::Account)
        .filter(|name| {
            let mut all = accounts.iter().filter(|a| a.name == name);
            show != Show::Spending || !all.any(|a| goes_into(message, a))
        });
    let account = account.and_then(|name| data.accounts.iter().find(|a| a.name == name));
    let account = account.map(|a| {
        One::Account(Chosen {
            id: a.id,
            name: a.name.clone(),
            currency: a.currency.clone(),
        })
    });
    category
        .map(One::Category)
        .into_iter()
        .chain(account)
        .collect()
}

/// The message is about money that moved between accounts.
fn about_transfers(message: &str) -> bool {
    let words = [
        "transfer",
        "transfers",
        "transferred",
        "move",
        "moved",
        "moving",
    ];
    words.iter().any(|w| has_words(message, w))
}

/// "spending after rent", "non-grocery spending": all but that category.
fn all_but_category(message: &str, categories: &[Category]) -> bool {
    let words = categories.iter().flat_map(|c| words_for(&c.name));
    words.flat_map(|w| forms(&w)).any(|w| {
        ["after ", "after my ", "after the ", "non-", "non "]
            .iter()
            .any(|lead| has_words(message, &format!("{lead}{w}")))
    })
}

/// "No account in EUR."
fn no_account(currency: &str) -> String {
    format!("No account in {currency}.")
}

pub(crate) fn report(env: &Env, turn: &Turn, args: Report) -> ToolResult {
    let wanted = args.show.as_deref().unwrap_or("").trim().to_lowercase();
    let show = [Show::Spending, Show::Income, Show::Balances, Show::Budgets]
        .into_iter()
        .find(|s| s.word() == wanted)
        .ok_or_else(|| error("`show` must be spending, income, balances or budgets."))?;
    let said = Said::of(turn);
    let today = today();
    let data = data(env)?;
    let mut only = only_of(show, args.only.as_deref(), &said, &data)?;
    let word = |given: &Option<String>| given.as_deref().unwrap_or("").trim().to_lowercase();
    let by = word(&args.by);
    let shape = match word(&args.shape).as_str() {
        "chart" => Some(As::Chart),
        "table" => Some(As::Table),
        "number" => Some(As::Number),
        _ => None,
    };
    // What may stand beside a period: "groceries in May". Their names may hold words about time:
    // "October Cafe".
    let accounts = data.accounts.iter().flat_map(|a| account_words(&a.name));
    let categories = data.categories.iter().flat_map(|c| words_for(&c.name));
    let mut names: Vec<String> = accounts
        .chain(categories)
        .chain(data.names.iter().cloned())
        .collect();
    // The part of a shop's name that the user said.
    if let Some((words, _)) = &only.shop {
        names.push(words.clone());
    }
    let period = period_of(said.now(), args.period.as_deref(), &today, &names);
    // Refused once, so that the model says it again; then the default, and the block says so.
    if let (None, Some(given)) = (&period, &args.period) {
        if turn.retry() {
            let given: String = given.chars().take(40).collect();
            return Err(error(format!(
                "zanto can't read the period \"{given}\". Send it like \"2026-08\", \"last month\" \
                 or \"2026-08..2026-10\"."
            )));
        }
    }
    let unread = period_in(said.now(), &today, &names).is_none();
    // Names of the user that have such a word exclude nothing: "No Frills", "Without a
    // category".
    let shop_names = data.names.iter().flat_map(|n| [short(n), shop(n)]);
    names.extend(shop_names.collect::<Vec<_>>());
    names.push(NO_CATEGORY.into());
    let all_but = all_but_category(said.now(), &data.categories);
    let leaves_out = all_but || leaves_out(said.now(), &names);
    let timed = says_time(said.now(), &names);
    // Also if the model's second try can be read: it may be another time.
    let misread = turn.retried() && unread && timed;
    let unasked = period.is_none() && args.period.is_none() && timed;
    let (accounts, categories) = match about_transfers(said.now()) {
        true => Default::default(),
        false => names_of_message(&said, &data, &only),
    };
    let (names_account, names_category) = (!accounts.is_empty(), !categories.is_empty());
    let by = show.by().iter().copied().find(|b| b.word() == by);
    if !all_but && !may_want_more(said.now(), &names) {
        // How the block is split, as far as the call says: by default several months in a
        // row are split by month.
        let split = by.unwrap_or(match &period {
            Some(p) if !p.one_month() && p.two.is_none() => By::Month,
            _ => By::Category,
        });
        let named = (accounts.as_slice(), categories.as_slice());
        for one in left_out_names(said.now(), show, split, &data, &only, named) {
            only.add(one)?;
        }
    }
    let all = env.read(|c, ws| Ok(currencies(c, ws)?))?;
    let typed = turn.words().0.last().map_or(String::new(), |w| w.0.clone());
    let (named, missing) = named_currency(&typed, &all);
    let ask = Query {
        by,
        show,
        shape,
        only,
        period,
        misread,
        unasked,
        leaves_out,
        today,
        named,
        missing,
        full: cut_names(&data),
        names_account,
        // Balances have no categories.
        names_category: names_category && show != Show::Balances,
    };
    let out = match show {
        Show::Balances => balance_report(env, turn, ask),
        Show::Budgets => budget_report(env, turn, &data, ask),
        Show::Spending | Show::Income => flow_report(env, turn, &data, ask),
    }?;
    // Nothing is left for `show` to draw, also if there was nothing to draw.
    turn.set_drawn();
    Ok(out)
}

/// The currency of a block: the `only` accounts' if they share one, else one that the message names, else the
/// main one, else the first with data.
fn currency_for(env: &Env, ask: &Query, has: impl Fn(&str) -> bool) -> Result<String, ToolError> {
    if let [first, rest @ ..] = ask.only.accounts.as_slice() {
        if rest.iter().all(|a| a.currency == first.currency) {
            return Ok(first.currency.clone());
        }
    }
    if let Some(named) = &ask.named {
        return Ok(named.clone());
    }
    let all = env.read(|c, ws| Ok(currencies(c, ws)?))?;
    // The main one is first.
    let with = all.iter().find(|c| has(c)).or(all.first());
    Ok(with.cloned().unwrap_or_default())
}

fn nothing(what: String, months: &[String]) -> ToolResult {
    Ok(format!("{what} Nothing was drawn. {}", data_from(months)))
}

/// Spending or income.
fn flow_report(env: &Env, turn: &Turn, data: &Data, mut ask: Query) -> ToolResult {
    let months = months(env)?;
    let newest = months
        .iter()
        .find(|m| m.as_str() <= &ask.today[..7])
        .or(months.first())
        .cloned()
        .unwrap_or_else(|| ask.today[..7].to_string());
    // `only` and `by` of the same one thing: one level down.
    let one = |by: By| match by {
        By::Category => ask.only.categories.len() == 1,
        By::Account => ask.only.accounts.len() == 1,
        By::Shop => ask.only.shop.is_some(),
        By::Month => false,
    };
    let same = one(ask.by.unwrap_or(By::Category));
    let by_month = ask.by == Some(By::Month) || (same && ask.by == Some(By::Shop));
    let period = match ask.period.take() {
        Some(period) => period,
        None if by_month => {
            let first = month_before(&format!("{newest}-01"), 5);
            Period::months(&first, &newest).ok_or_else(|| error("There are no payments yet."))?
        }
        None => Period::month(&newest).ok_or_else(|| error("There are no payments yet."))?,
    };
    let months_named = period.two.is_some();
    let mut by = ask.by.unwrap_or(match period.one_month() || months_named {
        true => By::Category,
        false => By::Month,
    });
    if same {
        by = ask.by.unwrap_or(By::Category);
        // Down until it is a thing that the block isn't limited to.
        while one(by) {
            by = match by {
                By::Account => By::Category,
                By::Category if period.one_month() => By::Shop,
                _ => By::Month,
            };
        }
    }
    let all = rows(env, ask.show, &period, &ask.only)?;
    let currency = currency_for(env, &ask, |c| all.iter().any(|r| r.currency == c))?;
    let label = period.label(&ask.today);
    let what = match ask.show {
        Show::Income => "income",
        _ => "spending",
    };
    let mine: Vec<&Row> = all.iter().filter(|r| r.currency == currency).collect();
    // What is in other currencies from a day on is told, never added.
    let others = |from: &str| {
        let mut also: Vec<(String, i64)> = Vec::new();
        for r in &all {
            if r.currency == currency || r.date.as_str() < from {
                continue;
            }
            match also.iter_mut().find(|a| a.0 == r.currency) {
                Some(a) => a.1 += r.minor,
                None => also.push((r.currency.clone(), r.minor)),
            }
        }
        also
    };
    let also = others("");
    let verb = match ask.show {
        Show::Income => "received",
        _ => "spent",
    };
    let also_line = |also: &[(String, i64)]| {
        let all: Vec<String> = also.iter().map(|a| exact(a.1, &a.0)).collect();
        format!("Also {} {verb}, not in this chart.", all.join(" and "))
    };
    if mine.is_empty() {
        let of = ask.of_only();
        let mut line = format!("No {what}{of} found for {label} in {currency}.");
        if !also.is_empty() {
            line = format!(
                "{line} {}",
                also_line(&also).replace(", not in this chart", "")
            );
        }
        if let Some(missing) = &ask.missing {
            line = format!("{} {line}", no_account(missing));
        }
        return nothing(ask.noted(line), &months);
    }

    let mut title_end = label.clone();
    let columns: Vec<String> = match (&period.two, by) {
        (Some(two), By::Category | By::Account | By::Shop) => {
            two.iter().map(|m| month_year(m)).collect()
        }
        _ => vec![what.to_string()],
    };
    let column = |r: &Row| match &period.two {
        Some(two) if columns.len() == 2 => usize::from(r.date.starts_with(two[1].as_str())),
        _ => 0,
    };
    let mut groups: Vec<(String, Vec<Option<i64>>)> = Vec::new();
    let mut add = |key: String, at: usize, minor: i64| {
        let place = groups.iter().position(|g| g.0 == key).unwrap_or_else(|| {
            groups.push((key, vec![Some(0); columns.len()]));
            groups.len() - 1
        });
        *groups[place].1[at].get_or_insert(0) += minor;
    };
    let mut drawn_months = Vec::new();
    if by == By::Month {
        // Months after the newest payment aren't drawn.
        let latest = months.first().cloned().unwrap_or_default();
        drawn_months = period.all_months();
        let all_months = drawn_months.len();
        drawn_months.retain(|m| *m <= latest);
        if drawn_months.len() < all_months {
            title_end += &format!(", data until {}", month_year(&latest));
        }
        for month in &drawn_months {
            add(month.clone(), 0, 0);
        }
    }
    // Accounts and shops by what they are, not by the shown name: two may be cut alike.
    // What each is, and its whole name; a shop is named as its newest payment is.
    let mut things: Vec<(String, &str)> = match by {
        By::Account => (data.accounts.iter())
            .map(|a| (a.id.to_string(), a.name.as_str()))
            .collect(),
        _ => Vec::new(),
    };
    for r in &mine {
        let key = match by {
            By::Category => r.category.clone().unwrap_or_else(|| NO_CATEGORY.into()),
            By::Month => r.date[..7].to_string(),
            By::Account => r.account.to_string(),
            By::Shop => {
                let form = shop(&r.name);
                if !things.iter().any(|t| t.0 == form) {
                    things.push((form.clone(), &r.name));
                }
                form
            }
        };
        add(key, column(r), r.minor);
    }
    let names: Vec<&str> = things.iter().map(|t| t.1).collect();
    let shown = labels(&names);
    for group in &mut groups {
        if let Some(at) = things.iter().position(|t| t.0 == group.0) {
            group.0.clone_from(&shown[at]);
        }
    }
    if by == By::Shop {
        // The whole name of each row is its own, not that of another shop that is cut alike.
        let rows: HashSet<&String> = shown.iter().collect();
        ask.full.retain(|f| !rows.contains(&f.0));
        let cut = shown
            .iter()
            .zip(&names)
            .filter(|(label, name)| label != *name);
        ask.full
            .extend(cut.map(|(label, name)| (label.clone(), name.to_string())));
    }
    let mut grid = Grid {
        rows: groups,
        columns,
    };
    // Before the first payment of all nothing is known: that is not 0.
    let first = months.last().cloned().unwrap_or_default();
    let mut unknown: Vec<String> = Vec::new();
    if let Some(two) = period.two.as_ref().filter(|_| grid.columns.len() == 2) {
        for (at, month) in two.iter().enumerate().filter(|(_, m)| **m < first) {
            grid.rows.iter_mut().for_each(|r| r.1[at] = None);
            unknown.push(month_year(month));
        }
    }
    if by == By::Month {
        for row in grid.rows.iter_mut().filter(|r| r.0 < first) {
            row.1.iter_mut().for_each(|v| *v = None);
        }
        let early = drawn_months.iter().filter(|m| **m < first);
        unknown.extend(early.map(|m| month_year(m)));
        grid.rows.sort_by(|a, b| a.0.cmp(&b.0));
        for row in &mut grid.rows {
            row.0 = short_month(&row.0);
        }
    } else {
        grid.largest_first();
    }

    let doubts = open_doubts(env, Some(&currency), &period)?;
    let block = shape(ask.show, by, ask.shape, &grid);
    let single = block == Shape::Number;
    let mut title = ask.title((!single).then_some(by), &title_end);
    let several = env.read(|c, ws| Ok(currencies(c, ws)?.len() > 1))?;
    if several {
        title += &format!(" ({currency})");
    }
    // A chart of months is cut to the newest ones (`draw`): what the block says is of those.
    let cut_at = match by == By::Month && block == Shape::Bars {
        true => drawn_months.len().saturating_sub(MOST_MONTHS),
        false => 0,
    };
    let drawn = (cut_at > 0).then(|| {
        let from = format!("{}-01", drawn_months[cut_at]);
        Period::days(from, period.to.clone())
    });
    let mut more = ask.saved(by, &period, &currency);
    let also_data: Vec<Value> = drawn
        .as_ref()
        .map_or_else(|| also.clone(), |p| others(&p.from))
        .iter()
        .map(|a| json!({ "currency": a.0, "amount": number(Some(a.1), &a.0) }))
        .collect();
    more.insert("also".into(), json!(also_data));
    let drawn_doubts = match &drawn {
        Some(p) => open_doubts(env, Some(&currency), p)?,
        None => doubts.clone(),
    };
    more.insert("doubts".into(), json!(drawn_doubts));
    if by == By::Month {
        let shown = drawn_months.len().saturating_sub(match block {
            Shape::Bars => MOST_MONTHS,
            _ => MOST_ROWS,
        });
        more.insert("months".into(), json!(drawn_months[shown..]));
    }

    // ── What the model gets ──
    let amount = |minor: i64| exact(minor, &currency);
    let known = |v: Option<i64>| v.map_or("no data".to_string(), amount);
    let total: i64 = grid.totals().iter().flatten().sum();
    // First of all: the model may be asked which months the chart shows.
    let mut parts = Vec::new();
    if cut_at > 0 {
        let drawn = &drawn_months[cut_at..];
        parts.extend(drawn.last().map(|to| shows_only(&drawn[0], to)));
    }
    parts.push(Part::line(ask.line(by, &period, &currency)));
    let totals: Vec<String> = match grid.columns.len() {
        1 => vec![amount(total)],
        _ => grid
            .columns
            .iter()
            .zip(grid.totals())
            .map(|(c, sum)| format!("{c} {}", known(sum)))
            .collect(),
    };
    let totals = totals.join(", ");
    parts.push(Part::line(match cut_at {
        0 => format!("Total {verb}: {totals}."),
        // The block has fewer months than this total.
        _ => format!("Total {verb}, {label}: {totals}."),
    }));
    // The month before and the rest of the month, only for a whole month: beside a day or
    // a week they would be taken for it.
    let whole = period.whole_month(&ask.today);
    let before = match whole {
        true => month_before(&period.from, 1),
        false => String::new(),
    };
    let previous = match Period::month(&before) {
        Some(p) => rows(env, ask.show, &p, &ask.only)?,
        None => Vec::new(),
    };
    let previous: Vec<&Row> = previous.iter().filter(|r| r.currency == currency).collect();
    let of_category = |rows: &[&Row], name: &str| -> i64 {
        rows.iter()
            .filter(|r| r.category.as_deref().unwrap_or(NO_CATEGORY) == name)
            .map(|r| r.minor)
            .sum()
    };
    let compare = !previous.is_empty() && by == By::Category;
    let lines = grid.rows.iter().map(|(name, values)| {
        let sum = values
            .iter()
            .any(Option::is_some)
            .then(|| Grid::sum(values));
        let values: Vec<String> = values.iter().map(|v| known(*v)).collect();
        let mut line = format!("- {name}: {}", values.join(", "));
        if compare {
            line += &format!(", month before {}", amount(of_category(&previous, name)));
        }
        (sum, currency.clone(), line)
    });
    parts.push(Part {
        head: match grid.columns.len() {
            1 => format!("By {}:", by.word()),
            _ => format!("By {}, {}:", by.word(), grid.columns.join(" and ")),
        },
        summed: grid.columns.len() == 1,
        rows: lines.collect(),
    });
    if whole {
        parts.extend(month_parts(
            env, &ask, &period, &before, by, &currency, &mine, &previous,
        )?);
    }
    if !also.is_empty() {
        let line = also_line(&also);
        parts.push(Part::line(match cut_at {
            0 => line,
            _ => line.replace(
                ", not in this chart",
                &format!(", {label}, not in this total"),
            ),
        }));
    }
    let notes_of = |label: &str, unknown: &[String]| {
        let mut notes: Vec<String> = ask
            .note(label, (!single).then_some(by))
            .into_iter()
            .collect();
        notes.extend(ask.missing.iter().map(|c| no_account(c)));
        notes.extend(match unknown {
            [] => None,
            [one] => Some(format!("No data for {one}.")),
            [one, .., last] => Some(format!("No data from {one} to {last}.")),
        });
        notes
    };
    let told_notes = notes_of(&label, &unknown);
    parts.extend(told_notes.iter().map(Part::line));
    let notes = match &drawn {
        Some(p) => {
            let early = drawn_months[cut_at..].iter().filter(|m| **m < first);
            let early: Vec<String> = early.map(|m| month_year(m)).collect();
            notes_of(&p.label(&ask.today), &early)
        }
        None => told_notes,
    };
    draw(
        turn,
        block,
        grid,
        Meta {
            title,
            currency: currency.clone(),
            what: match ask.show {
                Show::Income => "Income",
                _ => "Spent",
            },
            by,
            notes,
            more,
            full: ask.full,
        },
    );
    Ok(told(parts, &say_doubts(&doubts)))
}

/// What a result of one month also says, as `month_summary` does. With `only`, what is about
/// all payments stays out.
#[allow(clippy::too_many_arguments)]
fn month_parts(
    env: &Env,
    ask: &Query,
    period: &Period,
    before: &str,
    by: By,
    currency: &str,
    mine: &[&Row],
    previous: &[&Row],
) -> Result<Vec<Part>, ToolError> {
    let amount = |minor: i64| exact(minor, currency);
    let sum = |rows: &[&Row]| rows.iter().map(|r| r.minor).sum::<i64>();
    let mut out = Vec::new();
    let all = ask.only.is_all();
    let month = &period.from[..7];
    // Of the same days as the block: "this month" ends today, so a later payment isn't in it.
    let flows = |show: Show| -> Result<Vec<Row>, ToolError> {
        let mut all = rows(env, show, period, &Only::default())?;
        all.retain(|r| r.currency == currency);
        Ok(all)
    };
    let spending = flows(Show::Spending)?;
    if all {
        let then = env.query("overview", json!({ "month": before, "currency": currency }))?;
        let value = |q: &Value, key: &str| money(&q[key], currency);
        let income: i64 = flows(Show::Income)?.iter().map(|r| r.minor).sum();
        let spent: i64 = spending.iter().map(|r| r.minor).sum();
        out.push(Part::line(format!(
            "{month}: income {}, spent {}, income minus spent {}.",
            amount(income),
            amount(spent),
            amount(income - spent)
        )));
        out.push(Part::line(match then["count"].as_i64().unwrap_or(0) {
            0 => format!("No data for the month before ({before})."),
            _ => format!(
                "Month before ({before}): income {}, spent {}.",
                value(&then, "income"),
                value(&then, "spent")
            ),
        }));
    } else {
        let first = months(env)?.last().cloned().unwrap_or_default();
        out.push(Part::line(match previous.is_empty() {
            true if *before < *first => format!("No data for the month before ({before})."),
            true => format!("Nothing of this in the month before ({before})."),
            false => format!("Month before ({before}): {}.", amount(sum(previous))),
        }));
    }
    let (income, transfers) =
        env.read(|c, ws| income_and_transfers(c, ws, &period.from, &period.to, currency))?;
    let mut budgets = env.read(|c, ws| load_budgets(c, ws, month))?;
    for b in &mut budgets {
        let mine = spending
            .iter()
            .filter(|r| r.category.as_deref() == Some(b.category.as_str()));
        b.spent = mine.map(|r| r.minor).sum();
    }
    let group = |rows: &[&Row]| {
        let mut all: Vec<(String, i64)> = Vec::new();
        for r in rows {
            let name = r.category.clone().unwrap_or_else(|| NO_CATEGORY.into());
            match all.iter_mut().find(|g| g.0 == name) {
                Some(g) => g.1 += r.minor,
                None => all.push((name, r.minor)),
            }
        }
        all.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        all
    };
    // By another thing than category, the categories are said too.
    if all && by != By::Category {
        let then = group(previous);
        let rows = group(mine).into_iter().map(|(name, minor)| {
            let mut line = format!("- {name}: {}", amount(minor));
            if !previous.is_empty() {
                let was = then.iter().find(|g| g.0 == name).map_or(0, |g| g.1);
                line += &format!(", month before {}", amount(was));
            }
            (Some(minor), currency.to_string(), line)
        });
        out.push(Part {
            head: "Categories:".into(),
            summed: true,
            rows: rows.collect(),
        });
    }
    if all && ask.show == Show::Spending && !income.is_empty() {
        let rows = income.into_iter().map(|(name, spent)| {
            let name = name.unwrap_or_else(|| "without a category".into());
            let line = format!("- {name}: {}", amount(-spent));
            (Some(-spent), currency.to_string(), line)
        });
        out.push(Part {
            head: "Income by kind:".into(),
            summed: true,
            rows: rows.collect(),
        });
    }
    // A budget is of all accounts and shops: beside a part of them it would be taken for theirs.
    let whole_categories = ask.only.accounts.is_empty() && ask.only.shop.is_none();
    let budgets: Vec<&Budget> = budgets
        .iter()
        .filter(|b| b.currency == currency && ask.show == Show::Spending)
        .filter(|b| all || whole_categories && ask.only.categories.contains(&b.category))
        .collect();
    if !budgets.is_empty() {
        let over: Vec<&str> = budgets
            .iter()
            .filter(|b| b.spent > b.limit)
            .map(|b| b.category.as_str())
            .collect();
        let rows = budgets
            .iter()
            .map(|b| (Some(b.limit), currency.to_string(), budget_line(b)));
        out.push(Part {
            head: format!("Budgets in {month}:"),
            summed: false,
            rows: rows.collect(),
        });
        out.push(Part::line(match over.is_empty() {
            true => format!("No budget was exceeded in {month}."),
            false => format!("Over budget in {month}: {}.", over.join(", ")),
        }));
    }
    if all && !transfers.is_empty() {
        out.push(Part::line(format!(
            "Moved between own accounts, not spending: {}.",
            transfers.join(", ")
        )));
    }
    Ok(out)
}

fn budget_line(b: &Budget) -> String {
    let amount = |minor: i64| exact(minor, &b.currency);
    let left = b.limit - b.spent;
    let rest = match left < 0 {
        true => format!("{} over", amount(-left)),
        false => format!("{} left", amount(left)),
    };
    format!(
        "- {}: spent {} of {}, {rest}",
        short(&b.category),
        amount(b.spent),
        amount(b.limit)
    )
}

// ── Budgets ──────────────────────────────────────────────────────────────────

/// Budgets are monthly: the last month of the period that has begun.
fn budget_report(env: &Env, turn: &Turn, data: &Data, ask: Query) -> ToolResult {
    let months = months(env)?;
    let this = ask.today[..7].to_string();
    let month = match &ask.period {
        Some(p) if p.from[..7] > *this => {
            let label = month_year(&p.from[..7]);
            let line = format!("{label} hasn't started.");
            return nothing(ask.noted(line), &months);
        }
        Some(p) => p.to[..7].to_string().min(this.clone()),
        None if months.contains(&this) => this.clone(),
        None => months
            .iter()
            .find(|m| m.as_str() < this.as_str())
            .cloned()
            .unwrap_or_else(|| this.clone()),
    };
    let period = Period::month(&month).ok_or_else(|| error("There are no budgets."))?;
    let budgets = env.read(|c, ws| load_budgets(c, ws, &month))?;
    if budgets.is_empty() {
        let line = "There are no budgets yet. Nothing was drawn.".into();
        return Ok(ask.noted(line));
    }
    if month != this && !months.contains(&month) {
        let line = format!("No payments in {}.", month_year(&month));
        return nothing(ask.noted(line), &months);
    }
    let currency = currency_for(env, &ask, |c| budgets.iter().any(|b| b.currency == c))?;
    let mut mine: Vec<&Budget> = budgets
        .iter()
        .filter(|b| b.currency == currency)
        .filter(|b| ask.only.is_all() || ask.only.categories.contains(&b.category))
        .collect();
    if mine.is_empty() {
        let of = match ask.only.categories.as_slice() {
            [] => String::new(),
            all => format!(" for {}", all.join(" and ")),
        };
        let missing = ask.missing.as_deref().map(no_account);
        let line = format!(
            "{}There is no budget{of} in {currency}. Nothing was drawn.",
            missing.map_or(String::new(), |m| m + " ")
        );
        return Ok(ask.noted(line));
    }
    // The fullest first, as on the Overview.
    let full = |b: &Budget, other: &Budget| b.spent as i128 * other.limit as i128;
    mine.sort_by(|a, b| full(b, a).cmp(&full(a, b)));
    let label = period.label(&ask.today);
    let mut title = ask.title(None, &label);
    if data.accounts.iter().any(|a| a.currency != currency) {
        title += &format!(" ({currency})");
    }
    let spent = rows(env, Show::Spending, &period, &ask.only)?;
    let mut also: Vec<(String, i64)> = Vec::new();
    for r in spent.iter().filter(|r| r.currency != currency) {
        match also.iter_mut().find(|a| a.0 == r.currency) {
            Some(a) => a.1 += r.minor,
            None => also.push((r.currency.clone(), r.minor)),
        }
    }
    let doubts = open_doubts(env, Some(&currency), &period)?;
    let mut more = ask.saved(By::Category, &period, &currency);
    let also_data: Vec<Value> = also
        .iter()
        .map(|a| json!({ "currency": a.0, "amount": number(Some(a.1), &a.0) }))
        .collect();
    more.insert("also".into(), json!(also_data));
    more.insert("doubts".into(), json!(doubts));
    let value = |minor: i64| number(Some(minor), &currency);
    let all: Vec<&str> = data.categories.iter().map(|c| c.name.as_str()).collect();
    let named: HashMap<&str, String> = all.iter().copied().zip(labels(&all)).collect();
    // The rows are categories: an account or a shop that is cut alike has no say on hover.
    let full: Vec<(String, String)> = (named.iter())
        .filter(|(name, label)| label.as_str() != **name)
        .map(|(name, label)| (label.clone(), name.to_string()))
        .collect();
    let name_of = |b: &Budget| {
        let label = named.get(b.category.as_str()).cloned();
        label.unwrap_or_else(|| short(&b.category))
    };
    let mut block = more;
    block.insert("currency".into(), json!(currency));
    // "Open" shows the payments of the budgets that are listed, not all spending.
    if let Some(filter) = block.get_mut("filter").and_then(Value::as_object_mut) {
        let listed: Vec<&str> = mine.iter().map(|b| b.category.as_str()).collect();
        filter.insert("categories".into(), json!(listed));
    }
    let mut notes: Vec<String> = ask.note(&label, Some(By::Category)).into_iter().collect();
    notes.extend(ask.missing.iter().map(|c| no_account(c)));
    if !months.contains(&month) {
        notes.push(format!("No payments in {}.", month_year(&month)));
    }
    block.insert("notes".into(), json!(notes));
    let kind = match ask.shape {
        Some(As::Chart) => {
            let labels: Vec<String> = mine.iter().map(|b| name_of(b)).collect();
            let series = |name: &str, of: fn(&Budget) -> i64| {
                let values: Vec<Value> = mine.iter().map(|b| value(of(b))).collect();
                json!({ "name": format!("{name} ({currency})"), "values": values })
            };
            block.insert("type".into(), json!("bar"));
            block.insert("flat".into(), json!(true));
            block.insert("labels".into(), json!(labels));
            block.insert(
                "series".into(),
                json!([series("Budget", |b| b.limit), series("Spent", |b| b.spent)]),
            );
            BlockKind::Chart
        }
        _ => {
            let column = |key: &str, label: &str| json!({ "key": key, "label": format!("{label} ({currency})"), "align": "right", "money": true });
            block.insert(
                "columns".into(),
                json!([
                    { "key": "name", "label": "Category", "align": "left" },
                    column("budget", "Budget"),
                    column("spent", "Spent"),
                    column("left", "Left"),
                    column("over", "Over"),
                ]),
            );
            let rows: Vec<Value> = mine
                .iter()
                .map(|b| {
                    let left = b.limit - b.spent;
                    json!({ "name": name_of(b), "budget": value(b.limit), "spent": value(b.spent),
                        "left": (left >= 0).then(|| value(left)), "over": (left < 0).then(|| value(-left)) })
                })
                .collect();
            block.insert("rows".into(), json!(rows));
            BlockKind::Table
        }
    };
    send(turn, kind, title, block, &full);

    let amount = |minor: i64| exact(minor, &currency);
    let (limit, used): (i64, i64) = mine
        .iter()
        .fold((0, 0), |sum, b| (sum.0 + b.limit, sum.1 + b.spent));
    let over: Vec<&str> = mine
        .iter()
        .filter(|b| b.spent > b.limit)
        .map(|b| b.category.as_str())
        .collect();
    let mut parts = vec![
        Part::line(ask.line(By::Category, &period, &currency)),
        Part::line(format!(
            "All budgets: spent {} of {}.",
            amount(used),
            amount(limit)
        )),
        Part {
            head: format!("Budgets in {month}:"),
            summed: false,
            rows: mine
                .iter()
                .map(|b| (Some(b.limit), currency.clone(), budget_line(b)))
                .collect(),
        },
        Part::line(match over.is_empty() {
            true => format!("No budget was exceeded in {month}."),
            false => format!("Over budget in {month}: {}.", over.join(", ")),
        }),
    ];
    if !also.is_empty() {
        let all: Vec<String> = also.iter().map(|a| exact(a.1, &a.0)).collect();
        parts.push(Part::line(format!(
            "Also {} spent, not in this table.",
            all.join(" and ")
        )));
    }
    parts.extend(notes.iter().map(Part::line));
    Ok(told(parts, &say_doubts(&doubts)))
}

// ── Balances ─────────────────────────────────────────────────────────────────

/// An account at the end of a day, as the Accounts page has it.
#[derive(Clone)]
struct Held {
    id: i64,
    name: String,
    currency: String,
    /// None: nobody knows it.
    minor: Option<i64>,
    /// The typed day of a deposit or investment, if it is old.
    old: Option<String>,
    closed: bool,
    deposit: bool,
    /// Never a payment and never a typed balance.
    blank: bool,
}

fn held(env: &Env, day: &str) -> Result<Vec<Held>, ToolError> {
    env.read(|c, ws| {
        let shown = account_totals(c, ws, day)?;
        let minor = balances(c, ws, day)?;
        let all = shown["accounts"].as_array().cloned().unwrap_or_default();
        let names = all.iter().map(|a| a["name"].as_str().unwrap_or(""));
        let names = labels(&names.collect::<Vec<_>>());
        let mut blank = c.prepare_cached(
            "SELECT anchor_minor IS NULL
                 AND NOT EXISTS (SELECT 1 FROM fin_ledger WHERE account_id = a.id)
                 AND NOT EXISTS (SELECT 1 FROM fin_balances WHERE account_id = a.id)
             FROM fin_accounts a WHERE id = ?1",
        )?;
        Ok(all
            .iter()
            .zip(names)
            .map(|(a, name)| {
                let id = a["id"].as_i64().unwrap_or(0);
                let text = |key: &str| a[key].as_str().unwrap_or("").to_string();
                let deposit = a["type"] == BALANCE_ONLY;
                Ok(Held {
                    blank: blank.query_row([id], |r| r.get(0))?,
                    id,
                    name,
                    currency: text("currency"),
                    minor: match a["balanceDate"].as_str() {
                        Some(_) => minor.get(&id).copied(),
                        None => None,
                    },
                    old: (a["balanceOld"] == json!(true)).then(|| text("balanceDate")),
                    closed: a["closed"] == json!(true),
                    deposit,
                })
            })
            .collect::<rusqlite::Result<_>>()?)
    })
}

/// "Not exact: the balance of X is unknown", as the Overview says it.
fn not_exact(unknown: &[&str]) -> Option<String> {
    match unknown {
        [] => None,
        [one] => Some(format!("Not exact: the balance of {one} is unknown.")),
        all => Some(format!(
            "Not exact: the balances of {} are unknown.",
            all.join(", ")
        )),
    }
}

fn old_note(a: &Held) -> Option<String> {
    let typed = a.old.as_ref()?;
    Some(format!(
        "Includes {}, last typed on {}.",
        a.name,
        day_label(typed)
    ))
}

fn balance_report(env: &Env, turn: &Turn, mut ask: Query) -> ToolResult {
    let months = months(env)?;
    let today = ask.today.clone();
    let asked = ask.period.take();
    if let Some(p) = asked.as_ref().filter(|p| p.from > today) {
        let label = p.label(&today);
        let line = format!("{label} is in the future.");
        return nothing(ask.noted(line), &months);
    }
    let many = asked
        .as_ref()
        .is_some_and(|p| p.two.is_none() && !p.one_month());
    let by = ask.by.unwrap_or(match many {
        true => By::Month,
        false => By::Account,
    });
    let period = match asked {
        Some(p) => p,
        None if by == By::Month => {
            let first = month_days(&month_before(&today, 5)).map_err(error)?.0;
            Period::days(first, today.clone())
        }
        None => Period::days(today.clone(), today.clone()),
    };
    // The days whose balances are shown: each month's end, never past today.
    let end = |month: &str| month_days(month).map(|d| d.1.min(today.clone()));
    let days: Vec<String> = match (by, &period.two) {
        (By::Month, _) => {
            let mut all = period.all_months();
            all.retain(|m| m.as_str() <= &today[..7]);
            all.iter().map(|m| end(m)).collect::<Result<_, _>>()
        }
        (_, Some(two)) => two.iter().map(|m| end(m)).collect(),
        _ => Ok(vec![period.to.clone().min(today.clone())]),
    }
    .map_err(error)?;
    let at: Vec<Vec<Held>> = days
        .iter()
        .map(|d| held(env, d))
        .collect::<Result<_, _>>()?;
    let label = match by {
        By::Month => period.label(&today),
        _ if period.two.is_some() => format!("end of {}", period.label(&today)),
        _ if days.first() == Some(&today) => format!("today {}", day_label(&today)),
        _ => day_label(days.first().unwrap_or(&today)),
    };
    let Some(last) = at.last().filter(|l| !l.is_empty()) else {
        let line = "There is no account yet. Nothing was drawn.".into();
        return Ok(ask.noted(line));
    };
    let only: Vec<i64> = ask.only.accounts.iter().map(|a| a.id).collect();
    let all = env.read(|c, ws| Ok(currencies(c, ws)?))?;
    let named = ask.named.clone();
    let of_day = |day: usize, id: i64| at[day].iter().find(|a| a.id == id).and_then(|a| a.minor);
    // A closed account is paid out if it holds nothing on each of the days shown, and one
    // that never had anything isn't listed.
    let listed = |a: &Held| match only.is_empty() {
        false => only.contains(&a.id),
        true => {
            !(a.closed && (a.blank || (0..days.len()).all(|d| of_day(d, a.id) == Some(0))))
                && named.as_deref().is_none_or(|c| a.currency == c)
        }
    };
    let mine: Vec<&Held> = last.iter().filter(|a| listed(a)).collect();
    let in_use: Vec<&String> = all
        .iter()
        .filter(|c| mine.iter().any(|a| a.currency == **c))
        .collect();
    if mine.is_empty() {
        let of = named.map_or(String::new(), |c| format!(" in {c}"));
        let line = format!("There is no account{of}. Nothing was drawn.");
        return Ok(ask.noted(line));
    }
    if by == By::Month && !(0..days.len()).any(|d| mine.iter().any(|a| of_day(d, a.id).is_some())) {
        let names: Vec<&str> = mine.iter().map(|a| a.name.as_str()).collect();
        let line = not_exact(&names).unwrap_or_default();
        return Ok(ask.noted(format!("{line} Nothing was drawn.")));
    }
    let doubts = open_doubts(env, None, &period)?;
    let columns: Vec<String> = match by {
        By::Month => vec!["Balance".into()],
        _ if days.len() == 2 => days.iter().map(|d| month_year(&d[..7])).collect(),
        _ => vec!["Balance".into()],
    };
    let month_labels: Vec<String> = days.iter().map(|d| short_month(&d[..7])).collect();

    let mut parts = vec![Part::line(
        ask.line(
            by,
            &period,
            &in_use
                .iter()
                .map(|c| c.as_str())
                .collect::<Vec<_>>()
                .join(" and "),
        ),
    )];
    // All accounts in one table, if it is asked for or several currencies came without a wish.
    let one_table = ask.shape == Some(As::Table) || ask.shape.is_none() && in_use.len() > 1;
    // A line is cut to the newest months (`draw`): what its block says is of those.
    let cut_at = match by == By::Month && !one_table && matches!(ask.shape, None | Some(As::Chart))
    {
        true => days.len().saturating_sub(MOST_MONTHS),
        false => 0,
    };
    if let (true, Some(to)) = (cut_at > 0, days.last()) {
        parts.insert(0, shows_only(&days[cut_at][..7], &to[..7]));
    }
    let drawn_doubts = match cut_at {
        0 => doubts.clone(),
        at => {
            let from = format!("{}-01", &days[at][..7]);
            open_doubts(env, None, &Period::days(from, period.to.clone()))?
        }
    };
    // Per currency: its grid and what it says beside it.
    let mut blocks: Vec<(String, Grid, Vec<String>)> = Vec::new();
    for currency in &in_use {
        let accounts: Vec<&&Held> = mine.iter().filter(|a| a.currency == **currency).collect();
        // Of the days from `first` on.
        let notes_from = |first: usize| {
            let mut notes: Vec<String> = accounts.iter().filter_map(|a| old_note(a)).collect();
            let unknown: Vec<&str> = accounts
                .iter()
                .filter(|a| (first..days.len()).any(|d| of_day(d, a.id).is_none()))
                // Before its first typed balance a deposit is only left out.
                .filter(|a| !(a.deposit && by == By::Month && a.minor.is_some()))
                .map(|a| a.name.as_str())
                .collect();
            notes.extend(not_exact(&unknown));
            let deposits = accounts.iter().filter(|a| by == By::Month && a.deposit);
            for a in deposits {
                if a.minor.is_some() && (first..days.len()).any(|d| of_day(d, a.id).is_none()) {
                    notes.push(format!(
                        "{} is left out before its first typed balance.",
                        a.name
                    ));
                }
            }
            notes
        };
        let notes = notes_from(0);
        let grid = match by {
            By::Month => {
                let rows = days.iter().enumerate().map(|(d, _)| {
                    let known: Vec<i64> = accounts.iter().filter_map(|a| of_day(d, a.id)).collect();
                    let sum = (!known.is_empty()).then(|| known.iter().sum());
                    (month_labels[d].clone(), vec![sum])
                });
                Grid {
                    rows: rows.collect(),
                    columns: columns.clone(),
                }
            }
            _ => {
                let rows = accounts.iter().map(|a| {
                    let values = (0..days.len()).map(|d| of_day(d, a.id));
                    (a.name.clone(), values.collect())
                });
                let mut grid = Grid {
                    rows: rows.collect(),
                    columns: columns.clone(),
                };
                grid.largest_first();
                grid
            }
        };
        let amount = |v: Option<i64>| v.map_or("unknown".into(), |m| exact(m, currency));
        if by == By::Account {
            let totals: Vec<String> = (0..days.len())
                .map(|d| {
                    let known: Vec<i64> = grid.rows.iter().filter_map(|r| r.1[d]).collect();
                    amount((!known.is_empty()).then(|| known.iter().sum()))
                })
                .collect();
            parts.push(Part::line(format!(
                "Total {currency}: {}.",
                totals.join(", ")
            )));
        }
        let lines = grid.rows.iter().map(|(name, values)| {
            let shown: Vec<String> = values.iter().map(|v| amount(*v)).collect();
            (
                values
                    .iter()
                    .any(Option::is_some)
                    .then(|| Grid::sum(values)),
                currency.to_string(),
                format!("- {name}: {}", shown.join(", then ")),
            )
        });
        parts.push(Part {
            head: match by {
                By::Month => format!("{currency} at each month end:"),
                _ => format!("Balances in {currency}, debts below 0:"),
            },
            summed: by == By::Account && days.len() == 1,
            rows: lines.collect(),
        });
        if !notes.is_empty() {
            parts.push(Part::line(notes.join(" ")));
        }
        blocks.push((currency.to_string(), grid, notes_from(cut_at)));
    }

    let more = |currency: &str| {
        let mut more = ask.saved(by, &period, currency);
        more.insert("also".into(), json!([]));
        more.insert("doubts".into(), json!(drawn_doubts));
        if by == By::Month {
            let shown: Vec<&str> = days.iter().map(|d| &d[..7]).collect();
            more.insert("months".into(), json!(shown));
        }
        more
    };
    // Every block says these, one table only once.
    let most = if one_table { 1 } else { MOST_BLOCKS };
    let missing = ask.missing.as_deref().map(no_account);
    let single = !one_table
        && blocks
            .iter()
            .take(most)
            .any(|(_, grid, _)| shape(Show::Balances, by, ask.shape, grid) == Shape::Number);
    for note in missing
        .into_iter()
        .chain(ask.note(&label, (!single).then_some(by)))
    {
        parts.push(Part::line(note.clone()));
        for block in blocks.iter_mut().take(most) {
            block.2.insert(0, note.clone());
        }
    }
    if one_table {
        let mut data = more(&blocks[0].0);
        balance_table(&mut data, by, &columns, &blocks);
        let title = ask.title(Some(by), &label);
        send(turn, BlockKind::Table, title, data, &ask.full);
    } else {
        let several = all.len() > 1;
        for (currency, grid, notes) in blocks.into_iter().take(MOST_BLOCKS) {
            let block = shape(Show::Balances, by, ask.shape, &grid);
            let mut title = ask.title((block != Shape::Number).then_some(by), &label);
            if several {
                title += &format!(" ({currency})");
            }
            let meta = Meta {
                title,
                more: more(&currency),
                currency,
                what: "Balance",
                by,
                notes,
                full: ask.full.clone(),
            };
            // A table of balances ends with the total.
            match block {
                Shape::Table => {
                    let mut data = meta.more;
                    let one = [(meta.currency.clone(), grid, meta.notes)];
                    balance_table(&mut data, by, &columns, &one);
                    send(turn, BlockKind::Table, meta.title, data, &meta.full);
                }
                _ => draw(turn, block, grid, meta),
            }
        }
    }
    Ok(told(parts, &say_doubts(&doubts)))
}

/// By account: all accounts, then a total for each currency. By month: a column of totals for
/// each currency. A cell has the currency of its column or of its row.
fn balance_table(
    data: &mut Map<String, Value>,
    by: By,
    columns: &[String],
    blocks: &[(String, Grid, Vec<String>)],
) {
    let cell = |v: Option<i64>, currency: &str| match v {
        Some(_) => number(v, currency),
        None => json!("unknown"),
    };
    let several = blocks.len() > 1;
    let mut heads = vec![
        json!({ "key": "name", "label": if by == By::Month { "Month" } else { "Account" }, "align": "left" }),
    ];
    let mut rows: Vec<Value> = Vec::new();
    if by == By::Month {
        for (currency, _, _) in blocks {
            heads.push(
                json!({ "key": currency, "label": format!("Balance ({currency})"),
                "align": "right", "money": true, "currency": currency }),
            );
        }
        let months = blocks.first().map_or(0, |b| b.1.rows.len());
        for at in 0..months.min(MOST_ROWS) {
            let mut row = Map::new();
            row.insert("name".into(), json!(blocks[0].1.rows[at].0));
            for (currency, grid, _) in blocks {
                row.insert(currency.clone(), cell(grid.rows[at].1[0], currency));
            }
            rows.push(Value::Object(row));
        }
    } else {
        for (at, column) in columns.iter().enumerate() {
            let label = match several {
                true => column.clone(),
                false => format!("{column} ({})", blocks[0].0),
            };
            heads.push(
                json!({ "key": format!("v{at}"), "label": label, "align": "right", "money": true }),
            );
        }
        if several {
            heads.push(json!({ "key": "currency", "label": "Currency", "align": "left" }));
        }
        let row = |name: &str, currency: &str, values: Vec<Value>| {
            let mut row = Map::new();
            row.insert("name".into(), json!(name));
            for (at, v) in values.into_iter().enumerate() {
                row.insert(format!("v{at}"), v);
            }
            row.insert("currency".into(), json!(currency));
            Value::Object(row)
        };
        for (currency, grid, _) in blocks {
            for (name, values) in grid.rows.iter().take(MOST_ROWS) {
                let values = values.iter().map(|v| cell(*v, currency)).collect();
                rows.push(row(name, currency, values));
            }
        }
        for (currency, grid, notes) in blocks {
            let totals = (0..columns.len()).map(|at| {
                let known: Vec<i64> = grid.rows.iter().filter_map(|r| r.1[at]).collect();
                cell((!known.is_empty()).then(|| known.iter().sum()), currency)
            });
            let mut total = row("Total", currency, totals.collect());
            // Said at the total it belongs to.
            if let Some(note) = notes.iter().find(|n| n.starts_with("Not exact:")) {
                total["note"] = json!(note);
            }
            rows.push(total);
        }
        rows.truncate(MOST_ROWS);
    }
    let notes: Vec<&String> = blocks.iter().flat_map(|b| &b.2).collect();
    data.insert(
        "currency".into(),
        match several {
            true => Value::Null,
            false => json!(blocks[0].0),
        },
    );
    data.insert("columns".into(), json!(heads));
    data.insert("rows".into(), json!(rows));
    data.insert("notes".into(), json!(notes));
}

#[cfg(test)]
#[path = "report_tests.rs"]
mod tests;
