//! The tools of the assistant: one table (`shapes`), one place that runs them, one rule for
//! which chat gets which.

pub mod docs;
mod files;
mod library;
mod run_command;
pub mod shapes;
mod web;

use crate::chat::{ChatFlags, NextStep, Turn};
use crate::models::{GenaiTool, ModelInfo};
use crate::permissions::PermissionGuard;
use crate::settings::Settings;
use async_trait::async_trait;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Group {
    /// Reading files.
    Files,
    ChangeFiles,
    Documents,
    Web,
    Commands,
    Library,
    /// `suggest_next`: its call ends the answer (2c).
    NextSteps,
    /// Finance, `ask` and `open_page`.
    App,
}

#[derive(Clone, Copy)]
pub struct ToolDef {
    pub name: &'static str,
    pub group: Group,
    /// Runs together with others that stand next to it.
    pub read_only: bool,
    pub schema: fn() -> GenaiTool,
}

/// For the model and for the user.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolError {
    pub text: String,
}

impl ToolError {
    pub fn new(text: impl Into<String>) -> Self {
        ToolError { text: text.into() }
    }
}

/// Every failure is an `Err`, also wrong arguments.
pub type ToolResult = Result<String, ToolError>;

/// Tools that live outside zanto-core. A tool shows cards with `turn.show`, asks with
/// `turn.interactor`, and sets `turn.flags` before it returns what it has read.
#[async_trait]
pub trait ToolSource: Send + Sync {
    fn defs(&self) -> Vec<ToolDef>;
    async fn run(&self, turn: &Turn, name: &str, args: Value) -> ToolResult;

    /// Rules for the model, the same in every chat.
    fn instructions(&self) -> String {
        String::new()
    }
    /// What changes often and is read last: the currency, what the user is looking at.
    fn now(&self, _looking_at: Option<&Value>) -> String {
        String::new()
    }
    /// What zanto adds below a finished answer, such as "Nothing was changed." `used`: the
    /// tools of this answer, and whether they worked.
    fn remark(&self, _turn: &Turn, _answer: &str, _used: &[(String, bool)]) -> Option<String> {
        None
    }
    /// zanto's own next steps, computed without a model. They come before the assistant's.
    fn next_steps(&self, _turn: &Turn, _used: &[(String, bool)]) -> Vec<NextStep> {
        Vec::new()
    }
}

/// What one answer may use. Built once per turn; the flags of the chat are looked at again
/// before each request and each call.
pub struct ToolSet {
    guard: Arc<PermissionGuard>,
    settings: Settings,
    more: Vec<Arc<dyn ToolSource>>,
    /// Whether a file looks like a bank statement. The reader is in the desktop app.
    pub is_statement: fn(&Path) -> bool,
    defs: Vec<ToolDef>,
}

impl ToolSet {
    pub fn for_chat(
        guard: Arc<PermissionGuard>,
        model: &ModelInfo,
        more: Vec<Arc<dyn ToolSource>>,
        is_statement: fn(&Path) -> bool,
    ) -> ToolSet {
        let mut defs = Vec::new();
        if model.tools != Some(false) {
            defs.extend(more.iter().flat_map(|source| source.defs()));
            defs.extend(shapes::TOOLS);
        }
        ToolSet {
            settings: guard.settings(),
            guard,
            more,
            is_statement,
            defs,
        }
    }

    pub fn offered(&self, flags: &ChatFlags) -> Vec<ToolDef> {
        let offered = |d: &&ToolDef| self.refusal(d.group, flags).is_none();
        self.defs.iter().filter(offered).copied().collect()
    }

    pub fn more(&self) -> &[Arc<dyn ToolSource>] {
        &self.more
    }

    pub fn project(&self) -> Option<PathBuf> {
        self.settings
            .project_folder
            .as_ref()
            .map(|p| p.path.clone())
    }

    /// Why this chat can't use these tools now.
    fn refusal(&self, group: Group, flags: &ChatFlags) -> Option<&'static str> {
        const FINANCE: Option<&str> =
            Some("not available in this chat because it has seen finance data");
        let s = &self.settings;
        match group {
            Group::App => None,
            // A web page could have written them.
            Group::NextSteps => flags
                .outside()
                .then_some("not available in this chat because it has seen a web page or command"),
            Group::Library => Some("the Library isn't ready yet"), // 3c takes this line out
            Group::Files | Group::Documents => {
                let some = flags.files()
                    || !s.folders.is_empty()
                    || s.project_folder.is_some()
                    || s.context_folders.iter().any(|c| c.on);
                (!some).then_some("the user has not shared any file or folder")
            }
            Group::ChangeFiles | Group::Web | Group::Commands if flags.finance() => FINANCE,
            Group::ChangeFiles => s
                .project_folder
                .is_none()
                .then_some("no project folder is set"),
            Group::Commands => {
                (!s.commands_enabled).then_some("commands are switched off in the settings")
            }
            Group::Web => None,
        }
    }

    pub async fn run(&self, turn: &Turn, name: &str, args: Value) -> ToolResult {
        let def = self.defs.iter().find(|d| d.name == name);
        let def = def.ok_or_else(|| ToolError::new(format!("there is no tool {name}")))?;
        if let Some(why) = self.refusal(def.group, &turn.flags) {
            return Err(ToolError::new(why));
        }
        if turn.cancel.stopped() {
            return Err(ToolError::new("stopped by the user"));
        }
        if def.group == Group::App {
            let owns = |s: &&Arc<dyn ToolSource>| s.defs().iter().any(|d| d.name == name);
            let source = self.more.iter().find(owns).expect("its table named it");
            return source.run(turn, name, args).await;
        }
        match name {
            "list_directory" => files::list_directory(self, turn, parse(args)?).await,
            "read_file" => files::read_file(self, turn, parse(args)?).await,
            "search_files" => files::search_files(self, turn, parse(args)?).await,
            "write_file" => files::write_file(self, turn, parse(args)?).await,
            "edit_file" => files::edit_file(self, turn, parse(args)?).await,
            "read_document" => docs::read_document::run(self, turn, parse(args)?).await,
            "fetch_url" => web::fetch_url(turn, parse(args)?).await,
            "run_command" => run_command::run(self, turn, parse(args)?).await,
            "show" => library::show(self, turn, parse(args)?).await,
            "save_document" => library::save_document(self, turn, parse(args)?).await,
            "list_saved" => library::list_saved(self, turn, parse(args)?).await,
            "read_saved" => library::read_saved(self, turn, parse(args)?).await,
            // shortcut: nothing shows them yet; 2c sends and saves them.
            "suggest_next" => {
                parse::<shapes::SuggestNext>(args).and(Err(ToolError::new("this isn't ready yet")))
            }
            _ => unreachable!("{name} is in the table"),
        }
    }
}

pub fn parse<A: DeserializeOwned>(args: Value) -> Result<A, ToolError> {
    // Some models send null instead of nothing.
    let args = match args {
        Value::Null => Value::Object(Default::default()),
        args => args,
    };
    serde_json::from_value(args).map_err(|e| ToolError::new(format!("invalid arguments: {e}")))
}

/// The description for the model, with only what it needs from the generated schema.
pub fn tool<A: JsonSchema>(name: &str, description: &str) -> GenaiTool {
    let settings =
        schemars::generate::SchemaSettings::draft07().with(|s| s.inline_subschemas = true);
    let mut schema = settings
        .into_generator()
        .into_root_schema_for::<A>()
        .to_value();
    shorten(&mut schema);
    GenaiTool::new(name)
        .with_description(description)
        .with_schema(schema)
}

fn shorten(schema: &mut Value) {
    let Some(map) = schema.as_object_mut() else {
        return;
    };
    for key in ["$schema", "title", "format", "minimum", "default"] {
        map.remove(key);
    }
    // An argument that may be left out needs no "or null".
    if let Some(Value::Array(types)) = map.get_mut("type") {
        types.retain(|t| t != "null");
        if let [one] = types.as_slice() {
            let one = one.clone();
            map.insert("type".into(), one);
        }
    }
    if let Some(Value::Array(values)) = map.get_mut("enum") {
        values.retain(|v| !v.is_null());
    }
    if let Some(Value::Array(any)) = map.get_mut("anyOf") {
        any.retain(|s| s["type"] != "null");
        if let [Value::Object(one)] = any.as_slice() {
            let one = one.clone();
            map.remove("anyOf");
            map.extend(one);
        }
    }
    if let Some(Value::Object(properties)) = map.get_mut("properties") {
        properties.values_mut().for_each(shorten);
    }
    for key in ["items", "additionalProperties", "anyOf"] {
        match map.get_mut(key) {
            Some(Value::Array(all)) => all.iter_mut().for_each(shorten),
            Some(one) => shorten(one),
            None => {}
        }
    }
    // Again, for what came out of "anyOf".
    for key in ["title", "format", "minimum"] {
        map.remove(key);
    }
}

/// For tests of tools, here and in the desktop app.
pub mod testing {
    use crate::ask::{Answer, Ask, Interactor};
    use crate::chat::{Cancel, Silent, Turn};
    use async_trait::async_trait;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    /// Gives these answers, one after another, and then only "no".
    #[derive(Default)]
    pub struct Script {
        answers: Mutex<VecDeque<Answer>>,
        pub asked: Mutex<Vec<Ask>>,
    }

    impl Script {
        pub fn new(answers: impl IntoIterator<Item = Answer>) -> Arc<Self> {
            Arc::new(Script {
                answers: Mutex::new(answers.into_iter().collect()),
                asked: Mutex::default(),
            })
        }

        pub fn count(&self) -> usize {
            self.asked.lock().unwrap().len()
        }
    }

    #[async_trait]
    impl Interactor for Script {
        async fn ask(&self, _: Option<&Turn>, ask: Ask) -> Answer {
            self.asked.lock().unwrap().push(ask);
            self.answers
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Answer::No)
        }
    }

    pub fn turn(chat_id: &str, interactor: Arc<dyn Interactor>) -> Turn {
        let cancel = Cancel::new().1;
        Turn::new(
            chat_id.into(),
            cancel,
            Arc::default(),
            interactor,
            Arc::new(Silent),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{Script, turn};
    use super::*;
    use crate::ask::Answer;
    use crate::settings::{ProjectFolder, SettingsFile};
    use serde_json::json;
    use tempfile::TempDir;

    fn set(dir: &TempDir, settings: Settings, tools: Option<bool>) -> ToolSet {
        let file = SettingsFile::open(dir.path().join("settings.json"));
        let model = ModelInfo {
            tools,
            ..Default::default()
        };
        file.update(|s| *s = settings).unwrap();
        let guard = Arc::new(PermissionGuard::new(Arc::new(file)));
        ToolSet::for_chat(guard, &model, vec![], |_| false)
    }

    fn all(dir: &TempDir) -> Settings {
        let mut all = Settings::default();
        all.commands_enabled = true;
        all.project_folder = Some(ProjectFolder {
            path: dir.path().into(),
            trusted: None,
        });
        all
    }

    #[test]
    fn a_chat_gets_only_what_it_may_use() {
        let dir = TempDir::new().unwrap();
        let names = |s: &ToolSet, f: &ChatFlags| -> Vec<&str> {
            s.offered(f).iter().map(|d| d.name).collect()
        };
        let plain = set(&dir, Settings::default(), None);
        assert_eq!(
            names(&plain, &ChatFlags::default()),
            ["fetch_url", "suggest_next"]
        );
        let reading = [
            "list_directory",
            "read_file",
            "search_files",
            "read_document",
        ];
        let flags = ChatFlags::default();
        flags.set_files();
        assert_eq!(
            names(&plain, &flags),
            [&reading[..], &["fetch_url", "suggest_next"]].concat()
        );
        let full = set(&dir, all(&dir), None);
        assert_eq!(names(&full, &ChatFlags::default()).len(), 9);
        let flags = ChatFlags::default();
        flags.set_finance();
        let next = [&reading[..], &["suggest_next"]].concat();
        assert_eq!(names(&full, &flags), next);
        flags.set_outside();
        assert_eq!(names(&full, &flags), reading);
        assert!(names(&set(&dir, all(&dir), Some(false)), &flags).is_empty());
    }

    #[tokio::test]
    async fn a_tool_that_isnt_offered_doesnt_run_and_every_failure_is_an_error() {
        let dir = TempDir::new().unwrap();
        let asked = Script::new([Answer::Run]);
        let turn = turn("1", asked.clone());
        let error = async |set: &ToolSet, name: &str, args: Value| {
            set.run(&turn, name, args).await.unwrap_err().text
        };
        let run = json!({"command": "echo hi"});
        let off = set(&dir, Settings::default(), None);
        assert!(
            error(&off, "run_command", run.clone())
                .await
                .contains("switched off")
        );
        let full = set(&dir, all(&dir), None);
        assert!(error(&full, "nothing", json!({})).await.contains("no tool"));
        assert!(
            error(&full, "read_file", json!({}))
                .await
                .contains("invalid arguments")
        );
        assert!(
            error(&full, "read_file", json!({"path": "gone.txt"}))
                .await
                .contains("opened")
        );
        turn.flags.set_finance();
        for (name, args) in [
            ("run_command", run),
            ("fetch_url", json!({"url": "https://example.com"})),
            ("write_file", json!({"path": "a.txt", "content": "x"})),
        ] {
            assert!(
                error(&full, name, args).await.contains("finance data"),
                "{name}"
            );
        }
        assert_eq!(asked.count(), 0);
    }

    #[test]
    fn descriptions_are_short_and_say_what_is_needed() {
        let schema = |name: &str| {
            let def = shapes::TOOLS.iter().find(|d| d.name == name).unwrap();
            (def.schema)().schema.unwrap()
        };
        assert_eq!(
            schema("read_document"),
            json!({"type": "object", "required": ["path"], "properties": {
                "path": {"type": "string"},
                "from": {"type": "integer", "description": "Start at this character"},
                "max": {"type": "integer", "description": "Most characters to return"}}})
        );
        let show = schema("show");
        assert_eq!(show["properties"]["place"]["enum"], json!(["chat", "side"]));
        assert_eq!(show["properties"]["kind"]["enum"][6], "html");
        for def in shapes::TOOLS {
            assert_eq!((def.schema)().name.to_string(), def.name);
        }
    }
}
