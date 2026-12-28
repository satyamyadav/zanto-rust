use async_trait::async_trait;
use clap::{Parser, Subcommand};
use std::io::Write;
use std::sync::Arc;
use zanto_core::ask::{Answer, Ask, Interactor};
use zanto_core::chat::history::auto_title;
use zanto_core::chat::{Cancel, Model, Silent, Turn, TurnEnd, UserInput, run_turn};
use zanto_core::models::{ModelClient, ModelInfo, ModelRef, Provider, client_for, usual_window};
use zanto_core::permissions::{Access, PermissionGuard};
use zanto_core::settings::{Settings, SettingsFile, data_dir};
use zanto_core::store::{Session, Store};
use zanto_core::time::{format_ts_display, unix_now};
use zanto_core::tools::ToolSet;

// ---- CLI definition ----

#[derive(Parser)]
#[command(name = "zanto", about = "AI assistant with filesystem tools")]
struct Cli {
    /// Question to ask; omit to start an interactive session
    question: Option<String>,

    /// Model, together with --provider. Without both: the one set up in the zanto app
    #[arg(short, long, requires = "provider")]
    model: Option<String>,

    /// ollama, anthropic, openai or gemini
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
    Delete { id: String },
    /// Delete sessions (current workspace by default)
    Clear {
        /// Clear sessions from all workspaces
        #[arg(long)]
        all: bool,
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
    async fn ask(&self, _: Option<&Turn>, ask: Ask) -> Answer {
        use Answer::*;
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
            // Only finance tools ask with a form, and they aren't here.
            Ask::Form { .. } => return No,
        };
        eprintln!("\n[zanto] {text}");
        choose(answers).await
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
    let mut chat = Chat {
        store,
        session,
        client,
        model,
        settings,
        guard: Arc::new(PermissionGuard::new(file.clone())),
        file,
    };
    let good = match args.question {
        Some(q) => chat.answer(&q).await,
        None => {
            chat.interactive().await;
            true
        }
    };
    if !good {
        std::process::exit(1);
    }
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

    if let Some(ref id_or_prefix) = session_arg {
        match store.find_by_prefix(id_or_prefix) {
            Ok(id) => {
                if let Ok(s) = store.load_session(&id) {
                    eprintln!("[zanto] resumed session: {} — {}", s.id, s.title);
                    return s;
                }
            }
            Err(e) => eprintln!("[zanto] session not found: {e}"),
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
    model: ModelRef,
    settings: Settings,
    guard: Arc<PermissionGuard>,
    file: Arc<SettingsFile>,
}

impl Chat {
    /// Print the answer. Whether it worked.
    async fn answer(&mut self, question: &str) -> bool {
        match self.ask(question).await {
            Ok((end, text)) => {
                println!("{text}");
                match end {
                    TurnEnd::Failed(e) => eprintln!("Error: {e}"),
                    _ => return true,
                }
            }
            Err(e) => eprintln!("Error: {e}"),
        }
        false
    }

    async fn ask(
        &mut self,
        question: &str,
    ) -> Result<(TurnEnd, String), Box<dyn std::error::Error>> {
        if self.session.title.is_empty() {
            self.session.title = auto_title(&[zanto_core::models::ChatMessage::user(question)]);
        }
        self.session.updated_at = unix_now();
        self.store.save_session(&self.session)?;
        let turn = Turn::new(
            self.session.id.clone(),
            Cancel::new().1,
            Arc::new(self.store.flags(&self.session.id)?),
            Arc::new(Terminal),
            Arc::new(Silent),
        );
        // No finance tools here.
        let tools = ToolSet::for_chat(
            self.guard.clone(),
            &ModelInfo::default(),
            Vec::new(),
            |_| false,
        );
        let provider = self.model.provider;
        let window = self.settings.options(provider).window;
        let model = Model::new(
            self.client.as_ref(),
            provider,
            self.model.model.clone(),
            window.unwrap_or(usual_window(provider)),
            &self.file,
        );
        let input = UserInput {
            text: question.into(),
            ..Default::default()
        };
        let result = run_turn(&turn, &model, &self.store, &tools, input).await;
        Ok((result.end, result.text))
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

fn handle_sessions(action: SessionAction, workspace: &str) {
    let store = match Store::open() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Error opening session DB: {e}");
            return;
        }
    };

    match action {
        SessionAction::List { all } => {
            let filter = if all { None } else { Some(workspace) };
            match store.list_sessions(filter, None) {
                Ok(sessions) if sessions.is_empty() => println!("No sessions found."),
                Ok(sessions) => {
                    println!("  {:<22}  {:<43}  {:>4}  UPDATED", "ID", "TITLE", "MSGS");
                    println!("  {:-<22}  {:-<43}  {:-<4}  {:-<16}", "", "", "", "");
                    for s in sessions {
                        let title = truncate(&s.title, 43);
                        println!(
                            "  {:<22}  {:<43}  {:>4}  {}",
                            s.id,
                            title,
                            s.message_count,
                            format_ts_display(s.updated_at)
                        );
                    }
                }
                Err(e) => eprintln!("Error: {e}"),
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
                Err(e) => eprintln!("Error: {e}"),
            }
        }

        SessionAction::Delete { id } => {
            let id = resolve_id(&store, &id);
            match store.delete_session(&id) {
                Ok(_) => println!("Deleted session {id}."),
                Err(e) => eprintln!("Error: {e}"),
            }
        }

        SessionAction::Clear { all } => {
            let filter = if all { None } else { Some(workspace) };
            match store.clear(filter) {
                Ok(n) => println!("Deleted {n} session(s)."),
                Err(e) => eprintln!("Error: {e}"),
            }
        }
    }
}

fn resolve_id(store: &Store, id_or_prefix: &str) -> String {
    store.find_by_prefix(id_or_prefix).unwrap_or_else(|e| {
        eprintln!("[zanto] {e}");
        id_or_prefix.to_string()
    })
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max - 1).collect::<String>())
    }
}
