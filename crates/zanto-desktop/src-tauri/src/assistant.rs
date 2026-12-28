//! What the assistant can do in zanto, beside the tools of zanto-core: Finance, `ask` and
//! `open_page`. Names, descriptions and arguments of the tools are here; the model reads
//! every word of them with each question. What they do in Finance is in
//! `apps/finance/assistant.rs`.

#![allow(dead_code)] // the arguments are read once 2d builds the tools

use crate::ipc::not_ready;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Number, Value};
use zanto_core::ask::{FieldKind, FormPlace};
use zanto_core::chat::Turn;
use zanto_core::models::GenaiTool;
use zanto_core::tools::{parse, tool, Group, ToolDef, ToolError, ToolResult, ToolSource};

/// Finance, `ask` and `open_page`.
pub struct AppTools;

const INSTRUCTIONS: &str = "Use the tools for every number and never estimate or add up yourself. \
Say the period and the currency. Mention doubts that a tool names. \
No investment or tax advice. A bank statement goes to import_statement.";

#[async_trait::async_trait]
impl ToolSource for AppTools {
    fn defs(&self) -> Vec<ToolDef> {
        let def = |(name, read_only, schema)| ToolDef {
            name,
            group: Group::App,
            read_only,
            schema,
        };
        TOOLS.iter().copied().map(def).collect()
    }

    async fn run(&self, turn: &Turn, name: &str, args: Value) -> ToolResult {
        match name {
            "finance_facts" => finance_facts(turn, parse(args)?).await,
            "month_summary" => month_summary(turn, parse(args)?).await,
            "find_transactions" => find_transactions(turn, parse(args)?).await,
            "add_transaction" => add_transaction(turn, parse(args)?).await,
            "add_transfer" => add_transfer(turn, parse(args)?).await,
            "change_transactions" => change_transactions(turn, parse(args)?).await,
            "delete_transactions" => delete_transactions(turn, parse(args)?).await,
            "set_budget" => set_budget(turn, parse(args)?).await,
            "set_goal" => set_goal(turn, parse(args)?).await,
            "add_category" => add_category(turn, parse(args)?).await,
            "add_rule" => add_rule(turn, parse(args)?).await,
            "save_account" => save_account(turn, parse(args)?).await,
            "import_statement" => import_statement(turn, parse(args)?).await,
            "list_reviews" => list_reviews(turn, parse(args)?).await,
            "answer_review" => answer_review(turn, parse(args)?).await,
            "undo_last" => undo_last(turn, parse(args)?).await,
            "open_page" => open_page(turn, parse(args)?).await,
            "ask" => ask(turn, parse(args)?).await,
            _ => Err(ToolError::new(format!("there is no tool {name}"))),
        }
    }

    fn instructions(&self) -> String {
        INSTRUCTIONS.into()
    }
}

type Row = (&'static str, bool, fn() -> GenaiTool);

/// Name, whether it only reads, and the description.
const TOOLS: &[Row] = &[
    ("finance_facts", true, || {
        tool::<Nothing>("finance_facts", "Accounts with balances, categories, budgets, goals, subscriptions, left to spend, months with data.")
    }),
    ("month_summary", true, || {
        tool::<MonthSummary>(
            "month_summary",
            "Income and spending of a month, by category, against the month before.",
        )
    }),
    ("find_transactions", true, || {
        tool::<FindTransactions>(
            "find_transactions",
            "Find payments. Gives 20 rows, and the count and sums of all that were found.",
        )
    }),
    ("add_transaction", false, || {
        tool::<AddTransaction>("add_transaction", "Add a payment.")
    }),
    ("add_transfer", false, || {
        tool::<AddTransfer>(
            "add_transfer",
            "Add a transfer between two of the user's accounts.",
        )
    }),
    ("change_transactions", false, || {
        tool::<ChangeTransactions>(
            "change_transactions",
            "Change payments. Only the given fields.",
        )
    }),
    ("delete_transactions", false, || {
        tool::<DeleteTransactions>(
            "delete_transactions",
            "Delete payments. The user is asked first.",
        )
    }),
    ("set_budget", false, || {
        tool::<SetBudget>(
            "set_budget",
            "Set or remove the monthly budget of a category.",
        )
    }),
    ("set_goal", false, || {
        tool::<SetGoal>(
            "set_goal",
            "Set, change or remove a goal. Only the given fields.",
        )
    }),
    ("add_category", false, || {
        tool::<AddCategory>("add_category", "Add a category.")
    }),
    ("add_rule", false, || {
        tool::<AddRule>(
            "add_rule",
            "Always give payments with this text in their name this category.",
        )
    }),
    ("save_account", false, || {
        tool::<SaveAccount>("save_account", "Add an account, or change one by its id.")
    }),
    ("import_statement", false, || {
        tool::<ImportStatement>(
            "import_statement",
            "Import a bank statement file into an account. The user is asked first.",
        )
    }),
    ("list_reviews", true, || {
        tool::<Nothing>(
            "list_reviews",
            "Pairs of payments that may be the same or a transfer.",
        )
    }),
    ("answer_review", false, || {
        tool::<AnswerReview>(
            "answer_review",
            "Answer such a pair. The user is asked first.",
        )
    }),
    ("undo_last", false, || {
        tool::<Nothing>(
            "undo_last",
            "Undo the last change in Finance. The user is asked first.",
        )
    }),
    ("open_page", false, || {
        tool::<OpenPage>("open_page", "Show a page of zanto beside the chat.")
    }),
    ("ask", false, || {
        tool::<AskUser>(
            "ask",
            "Ask the user for details with a small form of at most 6 fields. Never for passwords.",
        )
    }),
];

// ── Arguments ────────────────────────────────────────────────────────────────
// Categories and accounts are given by name, days as 2026-10-31. Amounts are ordinary
// numbers, above 0: Finance turns them into the smallest unit.

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Nothing {}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MonthSummary {
    /// 2026-10 or October
    pub month: String,
    pub currency: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FindTransactions {
    /// In the name or note
    pub text: Option<String>,
    /// Day or month, such as 2026-10-31
    pub from: Option<String>,
    pub to: Option<String>,
    /// "none": without one
    pub category: Option<String>,
    pub account: Option<String>,
    pub kind: Option<Kind>,
    pub min: Option<Number>,
    pub max: Option<Number>,
    pub sort: Option<Sort>,
    pub offset: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Out,
    In,
    Transfer,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    Newest,
    Oldest,
    Largest,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Out,
    In,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddTransaction {
    pub name: String,
    pub amount: Number,
    pub direction: Direction,
    /// Default today
    pub date: Option<String>,
    /// Needed if there are several
    pub account: Option<String>,
    pub category: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddTransfer {
    pub from_account: String,
    pub to_account: String,
    pub amount: Number,
    /// What arrives, if the currencies differ
    pub to_amount: Option<Number>,
    pub date: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ChangeTransactions {
    pub ids: Vec<i64>,
    pub set: ChangeFields,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ChangeFields {
    pub category: Option<String>,
    pub name: Option<String>,
    pub date: Option<String>,
    pub amount: Option<Number>,
    pub note: Option<String>,
    pub account: Option<String>,
    /// Don't count it
    pub excluded: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeleteTransactions {
    pub ids: Vec<i64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetBudget {
    pub category: String,
    pub limit: Option<Number>,
    pub currency: Option<String>,
    pub remove: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetGoal {
    pub name: String,
    pub kind: Option<GoalKind>,
    pub account: Option<String>,
    pub target: Option<Number>,
    pub target_date: Option<String>,
    pub remove: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum GoalKind {
    Save,
    Payoff,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddCategory {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: CategoryType,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum CategoryType {
    Expense,
    Income,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddRule {
    pub contains: String,
    pub category: String,
    /// Change older payments too
    pub also_older: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SaveAccount {
    pub id: Option<i64>,
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<AccountType>,
    pub currency: Option<String>,
    /// Below 0: owed
    pub balance: Option<Number>,
    pub balance_date: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum AccountType {
    Checking,
    Savings,
    Credit,
    Cash,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ImportStatement {
    pub path: String,
    pub account: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AnswerReview {
    pub id: i64,
    pub same: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct OpenPage {
    pub page: PageName,
    pub filter: Option<PageFilter>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PageName {
    Overview,
    Transactions,
    Accounts,
    Budgets,
    Import,
    Categories,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PageFilter {
    pub month: Option<String>,
    pub text: Option<String>,
    pub category: Option<String>,
    pub account: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AskUser {
    pub title: String,
    pub fields: Vec<AskField>,
    /// inline: about something in your answer
    pub place: Option<FormPlace>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AskField {
    pub name: String,
    pub label: String,
    pub kind: FieldKind,
    pub required: Option<bool>,
    /// For choice
    pub options: Option<Vec<String>>,
}

// ── What they do: 2d (spec 06, section 7) ────────────────────────────────────

macro_rules! not_built {
    ($($name:ident: $args:ty),* $(,)?) => {$(
        async fn $name(_: &Turn, _: $args) -> ToolResult {
            Err(ToolError::new("this isn't ready yet"))
        }
    )*};
}
not_built! {
    finance_facts: Nothing,
    month_summary: MonthSummary,
    find_transactions: FindTransactions,
    add_transaction: AddTransaction,
    add_transfer: AddTransfer,
    change_transactions: ChangeTransactions,
    delete_transactions: DeleteTransactions,
    set_budget: SetBudget,
    set_goal: SetGoal,
    add_category: AddCategory,
    add_rule: AddRule,
    save_account: SaveAccount,
    import_statement: ImportStatement,
    list_reviews: Nothing,
    answer_review: AnswerReview,
    undo_last: Nothing,
    open_page: OpenPage,
    ask: AskUser,
}

/// `Suggestion[]` for "Sort by shop". The model only sees the names of shops and categories.
#[tauri::command]
pub async fn suggest_categories(statement_id: Option<i64>) -> Result<Value, String> {
    not_ready(statement_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use zanto_core::tools::shapes::TOOLS as CORE;

    #[test]
    fn names_are_unique_and_what_a_money_chat_reads_stays_small() {
        let app = AppTools.defs();
        let all: Vec<&ToolDef> = app.iter().chain(CORE).collect();
        let names: HashSet<&str> = all.iter().map(|d| d.name).collect();
        assert_eq!(names.len(), all.len());
        for def in &all {
            assert_eq!((def.schema)().name.to_string(), def.name);
        }
        // 3 characters are about one token. zanto-core adds about 100 tokens of its own.
        let files = [
            Group::Files,
            Group::ChangeFiles,
            Group::Documents,
            Group::Commands,
        ];
        let money = all.iter().filter(|d| !files.contains(&d.group));
        let size: usize = money.map(|d| (d.schema)().size()).sum();
        let tokens = size / 3 + INSTRUCTIONS.len() / 4;
        assert!(tokens <= 2_800, "{tokens}");
    }

    #[tokio::test]
    async fn every_tool_in_the_list_can_be_called() {
        use zanto_core::tools::testing::{turn, Script};
        let turn = turn("1", Script::new([]));
        for def in AppTools.defs() {
            let answer = AppTools.run(&turn, def.name, serde_json::json!({})).await;
            let text = answer.unwrap_err().text;
            assert!(!text.contains("no tool"), "{}: {text}", def.name);
        }
    }
}
