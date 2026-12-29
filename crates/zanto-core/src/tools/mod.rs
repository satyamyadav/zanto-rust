//! The tools of the assistant: one table (`shapes`), one place that runs them, one rule for
//! which chat gets which.

pub mod changed;
pub mod docs;
mod files;
pub(crate) mod library;
pub mod outside;
mod run_command;
pub mod shapes;
mod statement;
pub use statement::is_statement;
mod web;
pub use web::load_picture;

use crate::chat::{ChatFlags, Done, NextStep, Turn};
use crate::models::{GenaiTool, ModelInfo};
use crate::permissions::PermissionGuard;
use crate::settings::Settings;
use async_trait::async_trait;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub use run_command::end_all as end_all_commands;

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
    /// Whether this tool changes data and shows what it did. After such calls zanto words
    /// the end of the answer itself, with `closing_line`.
    fn is_change(&self, _name: &str) -> bool {
        false
    }
    /// Whether this tool only shows or asks: it reads no data and changes none. Words that
    /// come with it after a change are no more wanted than the last ones.
    fn shows_only(&self, _name: &str) -> bool {
        false
    }
    /// Whether this tool has a result that zanto's line leaves out, so that the model's
    /// words are kept, as after reading.
    fn needs_words(&self, _name: &str) -> bool {
        false
    }
    /// That line. `done`: what the calls of this answer saved or the user declined, with the
    /// names of the tools.
    fn closing_line(&self, _done: &[(String, Done)]) -> String {
        String::new()
    }
}

/// What one answer may use. Built once per turn; the flags of the chat and the settings are
/// looked at again before each request and each call.
pub struct ToolSet {
    guard: Arc<PermissionGuard>,
    more: Vec<Arc<dyn ToolSource>>,
    /// Whether a file looks like a bank statement: `is_statement`, or a fake in tests.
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
            guard,
            more,
            is_statement,
            defs,
        }
    }

    pub fn offered(&self, flags: &ChatFlags) -> Vec<ToolDef> {
        let settings = self.guard.settings();
        let offered = |d: &&ToolDef| refusal(d.group, flags, &settings).is_none();
        self.defs.iter().filter(offered).copied().collect()
    }

    /// Whether this is a tool of the app that only reads.
    pub fn reads_app(&self, name: &str) -> bool {
        self.defs
            .iter()
            .any(|d| d.name == name && d.group == Group::App && d.read_only)
    }

    /// Whether this tool only shows or asks, see `ToolSource::shows_only`.
    pub fn shows_only(&self, name: &str) -> bool {
        matches!(name, "show" | "suggest_next") || self.more.iter().any(|s| s.shows_only(name))
    }

    pub fn more(&self) -> &[Arc<dyn ToolSource>] {
        &self.more
    }

    pub fn project(&self) -> Option<PathBuf> {
        self.guard.settings().project_folder.map(|p| p.path)
    }

    /// Whether this chat may use these tools now. Asked again after each question to the user:
    /// the answer can take long, and the settings can change meanwhile.
    fn allowed(&self, turn: &Turn, group: Group) -> Result<(), ToolError> {
        if turn.cancel.stopped() {
            return Err(ToolError::new(STOPPED));
        }
        let why = refusal(group, &turn.flags, &self.guard.settings());
        why.map_or(Ok(()), |why| Err(ToolError::new(why)))
    }

    pub async fn run(&self, turn: &Turn, name: &str, args: Value) -> ToolResult {
        let def = self.defs.iter().find(|d| d.name == name);
        let def = def.ok_or_else(|| ToolError::new(format!("there is no tool {name}")))?;
        self.allowed(turn, def.group)?;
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
            "fetch_url" => web::fetch_url(self, turn, parse(args)?).await,
            "run_command" => run_command::run(self, turn, parse(args)?).await,
            "show" => library::show(self, turn, parse(args)?).await,
            "save_document" => library::save_document(self, turn, parse(args)?).await,
            "list_saved" => library::list_saved(self, turn, parse(args)?).await,
            "read_saved" => library::read_saved(self, turn, parse(args)?).await,
            // The turn takes the texts from the call, and ends the answer.
            "suggest_next" => parse::<shapes::SuggestNext>(args).map(|_| "shown".into()),
            _ => unreachable!("{name} is in the table"),
        }
    }
}

const STOPPED: &str = "stopped by the user";

/// Why a chat can't use these tools now.
fn refusal(group: Group, flags: &ChatFlags, s: &Settings) -> Option<&'static str> {
    const FINANCE: Option<&str> =
        Some("not available in this chat because it has seen finance data");
    match group {
        Group::App | Group::Library => None,
        // A web page could have written them.
        Group::NextSteps => flags
            .outside()
            .then_some("not available in this chat because it has seen a web page or command"),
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
        Group::Web => web::client()
            .is_none()
            .then_some("web pages can't be opened on this computer"),
    }
}

/// Reading and searching: on a thread of its own, until it ends, takes too long or is stopped.
/// The thread itself can't be ended, so `work` needs limits of its own.
async fn blocking<T: Send + 'static>(
    turn: &Turn,
    limit: Duration,
    work: impl FnOnce() -> Result<T, ToolError> + Send + 'static,
) -> Result<T, ToolError> {
    tokio::select! {
        biased;
        () = turn.cancel.wait() => Err(ToolError::new(STOPPED)),
        done = tokio::time::timeout(limit, tokio::task::spawn_blocking(work)) => match done {
            Ok(Ok(result)) => result,
            // The libraries can panic on a damaged file.
            Ok(Err(_)) => Err(ToolError::new("the file could not be read")),
            Err(_) => Err(ToolError::new("this took too long")),
        },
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
    // Schemars writes "any value" as `true`; Ollama refuses the whole request for it.
    if *schema == Value::Bool(true) {
        *schema = Value::Object(Default::default());
    }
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
    for key in ["items", "anyOf"] {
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

    /// A project folder with commands switched on, beside zanto's own folder.
    #[cfg(test)]
    pub struct Place {
        pub set: super::ToolSet,
        root: std::path::PathBuf,
        _dir: tempfile::TempDir,
    }

    #[cfg(test)]
    impl Place {
        pub fn new(is_statement: fn(&std::path::Path) -> bool) -> Place {
            use crate::settings::{ProjectFolder, SettingsFile};
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().canonicalize().unwrap();
            std::fs::create_dir(root.join("files")).unwrap();
            let settings = SettingsFile::open(root.join("data/settings.json"));
            let change = settings.update(|s| {
                s.commands_enabled = true;
                s.project_folder = Some(ProjectFolder {
                    path: root.join("files"),
                    trusted: None,
                });
            });
            change.unwrap();
            let guard = crate::permissions::PermissionGuard::new(Arc::new(settings));
            let model = crate::models::ModelInfo::default();
            Place {
                set: super::ToolSet::for_chat(Arc::new(guard), &model, vec![], is_statement),
                root,
                _dir: dir,
            }
        }

        pub fn data(&self) -> &std::path::Path {
            self.set.guard.data_folder()
        }

        /// The project folder.
        pub fn files(&self) -> std::path::PathBuf {
            self.root.join("files")
        }

        /// A file in the project folder.
        pub fn file(&self, name: &str, text: &str) -> std::path::PathBuf {
            self.outside(&format!("files/{name}"), text)
        }

        /// A file that nobody allowed.
        pub fn outside(&self, name: &str, text: &str) -> std::path::PathBuf {
            let path = self.root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            path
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
        let file = SettingsFile::open(dir.path().join("data/settings.json"));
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
        let library = ["show", "save_document", "list_saved", "read_saved"];
        assert_eq!(
            names(&plain, &ChatFlags::default()),
            [&["fetch_url"][..], &library, &["suggest_next"]].concat()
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
            [&reading[..], &["fetch_url"], &library, &["suggest_next"]].concat()
        );
        let full = set(&dir, all(&dir), None);
        assert_eq!(names(&full, &ChatFlags::default()).len(), 13);
        let flags = ChatFlags::default();
        flags.set_finance();
        let next = [&reading[..], &library, &["suggest_next"]].concat();
        assert_eq!(names(&full, &flags), next);
        flags.set_outside();
        assert_eq!(names(&full, &flags), [&reading[..], &library].concat());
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
