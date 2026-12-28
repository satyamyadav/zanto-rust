use async_trait::async_trait;
use clap::{Parser, Subcommand};
use serde_json::Value;
use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use zanto_core::ask::{Answer, Ask, Field, FieldKind, Interactor};
use zanto_core::chat::history::auto_title;
use zanto_core::chat::{
    Cancel, Model, NoticeKind, Stop, Turn, TurnEnd, TurnEvent, TurnEvents, UserInput, run_turn,
};
use zanto_core::context::load_context;
use zanto_core::models::{
    MEMORY_LIMIT, ModelClient, ModelInfo, ModelRef, OLLAMA_ADDRESS, OllamaClient, Provider,
    client_for, look, usual_window,
};
use zanto_core::permissions::{Access, PermissionGuard};
use zanto_core::settings::{Settings, SettingsFile, data_dir};
use zanto_core::store::{Session, SessionMeta, Store};
use zanto_core::time::{format_ts_display, unix_now};
use zanto_core::tools::{ToolSet, is_statement, outside};

// ---- CLI definition ----

#[derive(Parser)]
#[command(name = "zanto", about = "AI assistant with filesystem tools")]
struct Cli {
    /// Question to ask; omit to start an interactive session
    question: Option<String>,

    /// Model, together with --provider. Without both: the one set up in the zanto app
    #[arg(short, long, requires = "provider")]
    model: Option<String>,

    /// ollama, anthropic, openai, gemini or server (set up in the app)
    #[arg(short, long, requires = "model", value_parser = provider)]
    provider: Option<Provider>,

    /// Resume a specific session by ID or prefix
    #[arg(short, long)]
    session: Option<String>,

    /// Force a new session instead of resuming the last one
    #[arg(short = 'n', long)]
    new: bool,

    /// Title for a new session
    #[arg(short, long)]
    title: Option<String>,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Manage conversation sessions
    Sessions {
        #[command(subcommand)]
        action: SessionAction,
    },
}

#[derive(Subcommand)]
enum SessionAction {
    /// List sessions (current workspace by default)
    List {
        /// Show sessions from all workspaces
        #[arg(long)]
        all: bool,
    },
    /// Print all messages in a session
    Show { id: String },
    /// Delete a session
    Delete {
        id: String,
        /// Don't ask
        #[arg(long)]
        yes: bool,
    },
    /// Delete sessions (current workspace by default)
    Clear {
        /// Clear sessions from all workspaces
        #[arg(long)]
        all: bool,
        /// Don't ask
        #[arg(long)]
        yes: bool,
    },
}

fn provider(id: &str) -> Result<Provider, String> {
    let ids = Provider::ALL.map(Provider::id).join(", ");
    Provider::from_id(id).ok_or(format!("use one of {ids}"))
}

// ---- Questions ----

struct Terminal;

#[async_trait]
impl Interactor for Terminal {
    async fn ask(&self, from: Option<&Turn>, ask: Ask) -> Answer {
        use Answer::*;
        // No one to ask.
        if !std::io::stdin().is_terminal() {
            return No;
        }
        let (text, answers): (String, &[(char, &str, Answer)]) = match &ask {
            Ask::File {
                access,
                path,
                folder,
                can_always,
                preview,
                ..
            } => {
                let old = preview.as_ref().and_then(|p| p.old.as_ref());
                let old = old.map(|t| format!("\n--- old\n{t}")).unwrap_or_default();
                let new = preview.as_ref().map(|p| format!("\n--- new\n{}", p.new));
                let text = match access {
                    Access::Read => format!("read {path}?"),
                    Access::Change => format!("change {path}?{old}{}", new.unwrap_or_default()),
                };
                let answers: &[_] = match (access, can_always) {
                    (Access::Change, _) => &[('y', "change", Once), ('n', "no", No)],
                    (_, true) => &[
                        ('o', "only this time", Once),
                        ('c', "in this chat", Chat),
                        ('a', "always for the folder", Always),
                        ('n', "no", No),
                    ],
                    (_, false) => &[
                        ('o', "only this time", Once),
                        ('c', "in this chat", Chat),
                        ('n', "no", No),
                    ],
                };
                let folder = if *can_always { folder } else { "" };
                (format!("{text}\n  folder: {folder}"), answers)
            }
            Ask::Site { url, host } => (
                format!("open {host}? {url}"),
                &[
                    ('c', "in this chat", Chat),
                    ('a', "always", Always),
                    ('n', "no", No),
                ],
            ),
            Ask::Command { command, folder } => (
                format!("run this in {folder}?\n{command}"),
                &[('y', "run once", Run), ('n', "don't run", No)],
            ),
            Ask::Confirm { text, yes, no } => (
                text.clone(),
                &[('y', yes.as_str(), Yes), ('n', no.as_str(), No)],
            ),
            Ask::Form { title, fields, .. } => {
                eprintln!("\n[zanto] {title}\n  Enter keeps what is shown, /skip leaves the form.");
                let Some(turn) = from else {
                    return fill_in(fields).await;
                };
                return tokio::select! {
                    () = turn.cancel.wait() => No,
                    answer = fill_in(fields) => answer,
                };
            }
        };
        eprintln!("\n[zanto] {text}");
        let Some(turn) = from else {
            return choose(answers).await;
        };
        // shortcut: after Ctrl+C here, the waiting read takes the next line typed. Use a
        // reader thread of our own if that annoys.
        tokio::select! {
            () = turn.cancel.wait() => No,
            answer = choose(answers) => answer,
        }
    }
}

async fn choose(answers: &[(char, &str, Answer)]) -> Answer {
    use tokio::io::AsyncBufReadExt;
    let list = answers
        .iter()
        .map(|(key, text, _)| format!("({key}) {text}"));
    eprintln!("  {}", list.collect::<Vec<_>>().join("  "));
    let mut reader = tokio::io::BufReader::new(tokio::io::stdin());
    loop {
        eprint!("> ");
        std::io::stderr().flush().ok();
        let mut line = String::new();
        // No one there is a no.
        if !matches!(reader.read_line(&mut line).await, Ok(n) if n > 0) {
            return Answer::No;
        }
        let key = line.trim().to_lowercase().chars().next();
        match answers.iter().find(|(k, ..)| Some(*k) == key) {
            Some((.., answer)) => return answer.clone(),
            None => eprintln!("  please enter one of the letters"),
        }
    }
}

/// What one line of the terminal means for a field. None: it doesn't fit, ask again.
fn typed(field: &Field, line: &str) -> Option<Value> {
    let line = line.trim();
    let line = match line.is_empty() {
        true => field.value.as_deref().unwrap_or(""),
        false => line,
    };
    if line.is_empty() {
        return (!field.required).then_some(Value::Null);
    }
    if field.kind != FieldKind::Choice {
        return Some(line.into());
    }
    let option = field.options.iter().find(|o| o.eq_ignore_ascii_case(line));
    option.map(|o| o.as_str().into())
}

/// A form, field by field.
async fn fill_in(fields: &[Field]) -> Answer {
    use tokio::io::AsyncBufReadExt;
    let mut reader = tokio::io::BufReader::new(tokio::io::stdin());
    let mut values = serde_json::Map::new();
    for field in fields {
        let options = match field.options.is_empty() {
            true => String::new(),
            false => format!(" ({})", field.options.join(", ")),
        };
        let shown = field.value.as_ref().map(|v| format!(" [{v}]"));
        loop {
            eprint!(
                "  {}{options}{}: ",
                field.label,
                shown.as_deref().unwrap_or("")
            );
            std::io::stderr().flush().ok();
            let mut line = String::new();
            // No one there is a no.
            if !matches!(reader.read_line(&mut line).await, Ok(n) if n > 0)
                || line.trim() == "/skip"
            {
                return Answer::No;
            }
            if let Some(value) = typed(field, &line) {
                values.insert(field.name.clone(), value);
                break;
            }
        }
    }
    Answer::Form(values.into())
}

// ---- Output ----

/// The answer goes to stdout as it arrives, everything else to stderr.
#[derive(Default)]
struct Screen {
    /// Whether the last thing on stdout was part of a line.
    open: AtomicBool,
}

impl Screen {
    fn end_line(&self) {
        if self.open.swap(false, SeqCst) {
            println!();
        }
    }
}

impl TurnEvents for Screen {
    fn send(&self, _: &Turn, event: TurnEvent) {
        match event {
            TurnEvent::Text { text } => {
                // A closed pipe is no reason to lose the chat.
                let mut out = std::io::stdout();
                let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
                self.open.store(!text.ends_with('\n'), SeqCst);
            }
            TurnEvent::Tool { name, args, .. } => {
                self.end_line();
                eprintln!("[zanto] {name} {args}");
            }
            TurnEvent::Notice(notice) => {
                self.end_line();
                match notice.kind {
                    NoticeKind::Remark => eprintln!("[zanto] {}", notice.text.unwrap_or_default()),
                    NoticeKind::LoadingModel => eprintln!("[zanto] loading the model"),
                    NoticeKind::TryingAgain => eprintln!("[zanto] trying again"),
                    NoticeKind::Summarized => eprintln!("[zanto] older messages were summarized"),
                    NoticeKind::SummaryFailed => {
                        eprintln!("[zanto] older messages could not be summarized")
                    }
                    NoticeKind::WaitingForAnotherChat => {}
                }
            }
            _ => {}
        }
    }
}

/// Ends the running answer at Ctrl+C.
type Running = Arc<Mutex<Option<Stop>>>;

fn on_ctrl_c(running: Running) {
    tokio::spawn(async move {
        while tokio::signal::ctrl_c().await.is_ok() {
            match running.lock().unwrap().take() {
                Some(stop) => stop.stop(),
                // Nothing to stop or to save.
                None => std::process::exit(130),
            }
        }
    });
}

// ---- Entry point ----

#[tokio::main]
async fn main() {
    let args = Cli::parse();

    let workspace = std::fs::canonicalize(".")
        .unwrap_or_else(|_| std::path::PathBuf::from("."))
        .to_string_lossy()
        .to_string();

    // Handle sessions subcommand — no LLM needed
    if let Some(Commands::Sessions { action }) = args.command {
        handle_sessions(action, &workspace);
        return;
    }

    let Some(folder) = data_dir() else {
        stop("no home folder", 1)
    };
    let file = Arc::new(SettingsFile::open(folder.join("settings.json")));
    let settings = file.get();
    let given = args.provider.zip(args.model);
    let given = given.map(|(provider, model)| ModelRef { provider, model });
    let Some(model) = given.or_else(|| settings.model()) else {
        stop(
            "No model is set up. Use the zanto app, or --provider with --model.",
            2,
        )
    };
    let client = client_for(&settings, model.provider).unwrap_or_else(|e| stop(&e.to_string(), 1));
    let store = Store::open().unwrap_or_else(|e| stop(&e.to_string(), 1));
    let session = resolve_session(&store, &workspace, args.session, args.new, args.title);

    // As the app: what the model can do, and how large its window is.
    let local = (model.provider == Provider::Ollama).then(|| {
        let address = settings.options(Provider::Ollama).address;
        OllamaClient::new(address.as_deref().unwrap_or(OLLAMA_ADDRESS))
    });
    let mut info = ModelInfo::default();
    let mut window = usual_window(model.provider);
    if matches!(model.provider, Provider::Ollama | Provider::Server) {
        let shown = look(&settings, &model).await;
        info = shown.unwrap_or_else(|e| stop(&e.to_string(), 1));
        let wanted = settings.options(model.provider).window.unwrap_or(window);
        window = wanted
            .clamp(4096, 131_072)
            .min(info.window.unwrap_or(usize::MAX));
    }

    let running = Running::default();
    on_ctrl_c(running.clone());
    let mut chat = Chat {
        store,
        session,
        client,
        local: local.filter(|_| !info.remote),
        info,
        window,
        model,
        settings,
        guard: Arc::new(PermissionGuard::new(file.clone())),
        file,
        running,
    };
    let code = match args.question {
        Some(q) => chat.answer(&q).await,
        None => {
            chat.interactive().await;
            0
        }
    };
    // Not `return`: a read of stdin may still be waiting.
    std::process::exit(code);
}

fn stop(message: &str, code: i32) -> ! {
    eprintln!("{message}");
    std::process::exit(code)
}

// ---- Session helpers ----

fn resolve_session(
    store: &Store,
    workspace: &str,
    session_arg: Option<String>,
    force_new: bool,
    title: Option<String>,
) -> Session {
    if force_new {
        return Session::new(title.unwrap_or_default(), workspace);
    }

    if let Some(prefix) = session_arg {
        let id = resolve_id(store, &prefix);
        match store.load_session(&id) {
            Ok(s) => {
                eprintln!("[zanto] resumed session: {} — {}", s.id, s.title);
                return s;
            }
            Err(e) => stop(&e.to_string(), 2),
        }
    }

    if let Some(id) = store.last_session_id(Some(workspace))
        && let Ok(s) = store.load_session(&id)
    {
        eprintln!("[zanto] resumed session: {} — {}", s.id, s.title);
        return s;
    }

    Session::new(title.unwrap_or_default(), workspace)
}

// ---- Chat ----

struct Chat {
    store: Store,
    session: Session,
    client: Box<dyn ModelClient>,
    /// Set for a model on this computer: its memory is looked after.
    local: Option<OllamaClient>,
    info: ModelInfo,
    window: usize,
    model: ModelRef,
    settings: Settings,
    guard: Arc<PermissionGuard>,
    file: Arc<SettingsFile>,
    running: Running,
}

impl Chat {
    /// Print the answer. The exit code.
    async fn answer(&mut self, question: &str) -> i32 {
        match self.ask(question).await {
            Ok(TurnEnd::Done) => return 0,
            Ok(TurnEnd::Stopped) => {
                eprintln!("[zanto] stopped");
                return 130;
            }
            Ok(TurnEnd::Failed(e)) => eprintln!("Error: {e}"),
            Err(e) => eprintln!("Error: {e}"),
        }
        1
    }

    async fn ask(&mut self, question: &str) -> Result<TurnEnd, Box<dyn std::error::Error>> {
        if self.session.title.is_empty() {
            self.session.title = auto_title(&[zanto_core::models::ChatMessage::user(question)]);
        }
        self.session.updated_at = unix_now();
        self.store.save_session(&self.session)?;
        let (stop, cancel) = Cancel::new();
        let screen = Arc::new(Screen::default());
        let turn = Turn::new(
            self.session.id.clone(),
            cancel,
            Arc::new(self.store.flags(&self.session.id)?),
            Arc::new(Terminal),
            screen.clone(),
        );
        // No finance tools and no skills here.
        let tools = ToolSet::for_chat(self.guard.clone(), &self.info, Vec::new(), is_statement);
        let provider = self.model.provider;
        let mut model = Model::new(
            self.client.as_ref(),
            provider,
            self.model.model.clone(),
            self.window,
            &self.file,
        );
        model.tuning = self.settings.with_project().tuning;
        model.remote = self.info.remote;
        model.address = self.settings.options(provider).address;
        let (context, finance) = load_context(&self.settings.context_folders, is_statement);
        if finance {
            turn.flags.set_finance();
        }
        let input = UserInput {
            text: question.into(),
            context: (!context.is_empty()).then(|| outside::wrap("context files", &context)),
            ..Default::default()
        };
        *self.running.lock().unwrap() = Some(stop);
        let result = run_turn(&turn, &model, &self.store, &tools, input).await;
        self.running.lock().unwrap().take();
        screen.end_line();
        if let Some(local) = &self.local {
            let _ = local.unload_above(&self.model.model, MEMORY_LIMIT).await;
        }
        Ok(result.end)
    }

    async fn interactive(&mut self) {
        use tokio::io::AsyncBufReadExt;

        println!("zanto interactive — Ctrl+D or 'exit' to quit");
        let mut reader = tokio::io::BufReader::new(tokio::io::stdin());
        loop {
            print!("\n> ");
            std::io::stdout().flush().ok();

            let mut line = String::new();
            match reader.read_line(&mut line).await {
                Ok(0) => break,
                Err(e) => {
                    eprintln!("Error reading input: {e}");
                    break;
                }
                Ok(_) => {}
            }
            match line.trim() {
                "" => {}
                "exit" | "quit" => break,
                q => {
                    self.answer(q).await;
                }
            }
        }
    }
}

// ---- Sessions subcommand ----

/// The chats of the command line. The app's chats are never listed or touched: theirs is the
/// workspace "default", which no folder has.
fn chats(store: &Store, workspace: Option<&str>) -> Vec<SessionMeta> {
    match store.list_sessions(workspace, None) {
        Ok(mut all) => {
            all.retain(|s| s.workspace != "default");
            all
        }
        Err(e) => stop(&e.to_string(), 1),
    }
}

/// The one chat that starts like this, or exit code 2.
fn resolve_id(store: &Store, prefix: &str) -> String {
    let mut all = chats(store, None);
    all.retain(|s| s.id.starts_with(prefix));
    let exact = all.iter().position(|s| s.id == prefix);
    match (exact, all.len()) {
        (Some(i), _) => all.swap_remove(i).id,
        (None, 1) => all.swap_remove(0).id,
        (None, 0) => stop(&format!("There is no session \"{prefix}\"."), 2),
        (None, n) => stop(&format!("{n} sessions start with \"{prefix}\"."), 2),
    }
}

fn delete(store: &Store, ids: &[String], yes: bool) {
    if ids.is_empty() {
        println!("No sessions found.");
        return;
    }
    if !yes {
        eprint!("Delete {} session(s)? (y/n) > ", ids.len());
        std::io::stderr().flush().ok();
        let mut line = String::new();
        let terminal = std::io::stdin().is_terminal();
        if !terminal || std::io::stdin().read_line(&mut line).is_err() || line.trim() != "y" {
            stop("Nothing was deleted. Use --yes in scripts.", 1);
        }
    }
    for id in ids {
        if let Err(e) = store.delete_session(id) {
            stop(&e.to_string(), 1);
        }
    }
    println!("Deleted {} session(s).", ids.len());
}

fn handle_sessions(action: SessionAction, workspace: &str) {
    let store = match Store::open() {
        Ok(s) => s,
        Err(e) => stop(&format!("Error opening session DB: {e}"), 1),
    };
    let here = |all: bool| (!all).then_some(workspace);

    match action {
        SessionAction::List { all } => {
            let sessions = chats(&store, here(all));
            if sessions.is_empty() {
                println!("No sessions found.");
                return;
            }
            println!("  {:<22}  {:<43}  {:>4}  UPDATED", "ID", "TITLE", "MSGS");
            println!("  {:-<22}  {:-<43}  {:-<4}  {:-<16}", "", "", "", "");
            for s in sessions {
                println!(
                    "  {:<22}  {:<43}  {:>4}  {}",
                    s.id,
                    truncate(&s.title, 43),
                    s.message_count,
                    format_ts_display(s.updated_at)
                );
            }
        }

        SessionAction::Show { id } => {
            let id = resolve_id(&store, &id);
            match store.load_session(&id) {
                Ok(session) => {
                    println!("Session: {} — {}", session.id, session.title);
                    println!("Workspace: {}", session.workspace);
                    println!();
                    for msg in &session.messages {
                        let role = format!("{:?}", msg.role).to_lowercase();
                        let text = msg.content.first_text().unwrap_or("[non-text content]");
                        println!("[{role}] {text}");
                        println!();
                    }
                }
                Err(e) => stop(&e.to_string(), 1),
            }
        }

        SessionAction::Delete { id, yes } => delete(&store, &[resolve_id(&store, &id)], yes),

        SessionAction::Clear { all, yes } => {
            let ids: Vec<String> = chats(&store, here(all)).into_iter().map(|s| s.id).collect();
            delete(&store, &ids, yes);
        }
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max - 1).collect::<String>())
    }
}

#[cfg(test)]
mod form_tests {
    use super::*;

    #[test]
    fn enter_keeps_what_the_field_shows() {
        let field = |required, value: Option<&str>| Field {
            name: "a".into(),
            label: "A".into(),
            kind: FieldKind::Choice,
            required,
            options: vec!["Out".into(), "In".into()],
            value: value.map(str::to_string),
        };
        assert_eq!(typed(&field(true, Some("Out")), "\n"), Some("Out".into()));
        assert_eq!(typed(&field(true, Some("Out")), "in\n"), Some("In".into()));
        assert_eq!(typed(&field(true, None), "\n"), None);
        assert_eq!(typed(&field(false, None), "\n"), Some(Value::Null));
        assert_eq!(typed(&field(true, None), "maybe"), None);
    }
}
