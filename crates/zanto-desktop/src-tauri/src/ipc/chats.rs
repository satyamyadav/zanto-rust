//! Chats and answers (02 sections 4, 8 and 9). Progress goes to the window as the events of
//! `TurnEvent::message`.

use super::base::Base;
use super::files::Picked;
use super::models::ollama;
use super::{changed, Area};
use crate::apps::finance::assistant as finance;
use crate::assistant::AppTools;
use crate::interaction::Questions;
use async_trait::async_trait;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, Runtime, State};
use tauri_plugin_notification::{Notification, NotificationExt};
use tokio::sync::Semaphore;
use zanto_core::ask::{Answer, Ask, Interactor};
use zanto_core::chat::{
    consent_question, run_again, run_turn, Attachment, Cancel, ChatError, ChatInfo, ChatState,
    Model, Msg, MsgState, Stop, Turn, TurnEvent, TurnEvents, UserInput,
};
use zanto_core::context::{load_context, read_skill_in, SkillScope};
use zanto_core::models::{
    client_for, look, usual_window, ModelClient, ModelInfo, ModelRef, ModelRequest, ModelStream,
    Provider, MEMORY_LIMIT,
};
use zanto_core::permissions::PermissionGuard;
use zanto_core::settings::Settings;
use zanto_core::store::{Row, Store, StoreError};
use zanto_core::tools::{outside, ToolSet, ToolSource};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    pub chat_id: String,
    pub turn_id: String,
}

#[derive(Serialize)]
pub struct ChatList {
    pub chats: Vec<ChatInfo>,
    pub total: usize,
}

/// Oldest first.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Messages {
    pub messages: Vec<Msg>,
    pub has_more: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Retry {
    /// None: nothing was started, because of `changes`.
    pub turn_id: Option<String>,
    /// How many changes "Try again" would leave behind.
    pub changes: usize,
    pub can_undo: bool,
}

struct Running {
    turn_id: String,
    stop: Stop,
    state: ChatState,
}

/// The answers being given, by chat: one per chat.
static RUNNING: LazyLock<Mutex<HashMap<String, Running>>> = LazyLock::new(Mutex::default);
/// Three at once, the others wait.
static SLOTS: Semaphore = Semaphore::const_new(3);

/// One for the whole program: it remembers what was allowed in each chat.
pub(super) fn guard(base: &Base) -> Arc<PermissionGuard> {
    static GUARD: OnceLock<Arc<PermissionGuard>> = OnceLock::new();
    GUARD
        .get_or_init(|| Arc::new(PermissionGuard::new(base.settings.clone())))
        .clone()
}

fn set_state(chat_id: &str, state: ChatState) {
    if let Some(running) = RUNNING.lock().unwrap().get_mut(chat_id) {
        running.state = state;
    }
}

fn info(mut chat: ChatInfo) -> ChatInfo {
    if let Some(running) = RUNNING.lock().unwrap().get(&chat.id) {
        chat.state = running.state;
    }
    chat
}

/// Only the entry of this turn: the next one of the chat may be there already.
fn forget(chat_id: &str, turn_id: &str) {
    let mut running = RUNNING.lock().unwrap();
    if running.get(chat_id).is_some_and(|r| r.turn_id == turn_id) {
        running.remove(chat_id);
    }
}

/// Says it outside the window too, if that isn't in front and the switch is on. Only these
/// fixed texts: never anything from the chat.
fn notify<R: Runtime>(app: &AppHandle<R>, text: &str) {
    let on = app
        .try_state::<Base>()
        .is_some_and(|b| b.settings.get().notifications);
    let front = app
        .get_webview_window("main")
        .is_some_and(|w| w.is_focused().unwrap_or(true));
    if !on || front || app.try_state::<Notification<R>>().is_none() {
        return;
    }
    if let Err(e) = app
        .notification()
        .builder()
        .title("zanto")
        .body(text)
        .show()
    {
        eprintln!("no notification: {e}");
    }
}

/// Sends the events to the window. Text is joined for 30 ms, so that a fast model doesn't
/// flood it.
struct Window<R: Runtime> {
    app: AppHandle<R>,
    held: Arc<Mutex<Option<(Value, String)>>>,
}

fn flush<R: Runtime>(app: &AppHandle<R>, held: &mut Option<(Value, String)>) {
    if let Some((mut data, text)) = held.take() {
        data["text"] = text.into();
        let _ = app.emit("turn_text", data);
    }
}

impl<R: Runtime> TurnEvents for Window<R> {
    fn send(&self, turn: &Turn, event: TurnEvent) {
        let mut held = self.held.lock().unwrap();
        if let TurnEvent::Text { text } = &event {
            if let Some((_, so_far)) = held.as_mut() {
                so_far.push_str(text);
                return;
            }
            *held = Some((event.message(turn).1, text.clone()));
            let (app, held) = (self.app.clone(), self.held.clone());
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_millis(30)).await;
                flush(&app, &mut held.lock().unwrap());
            });
            return;
        }
        flush(&self.app, &mut held);
        if let TurnEvent::Ended { state, .. } = &event {
            // The window sends a waiting message as soon as it hears this.
            forget(&turn.chat_id, &turn.turn_id);
            match state {
                MsgState::Done => notify(&self.app, "Your answer is ready"),
                MsgState::Failed => notify(&self.app, "The answer failed"),
                MsgState::Stopped => {}
            }
        }
        let (name, data) = event.message(turn);
        if let Err(e) = self.app.emit(&name, data) {
            eprintln!("the window was not told: {e}");
        }
    }
}

/// The queue of questions, and the mark "needs you" meanwhile.
struct Asking<R: Runtime>(Arc<Questions>, AppHandle<R>);

#[async_trait]
impl<R: Runtime> Interactor for Asking<R> {
    async fn ask(&self, from: Option<&Turn>, ask: Ask) -> Answer {
        let chat = from.map(|t| t.chat_id.as_str()).unwrap_or_default();
        set_state(chat, ChatState::NeedsYou);
        changed(&self.1, Area::Chats);
        notify(&self.1, "zanto has a question");
        let answer = self.0.ask(from, ask).await;
        set_state(chat, ChatState::Running);
        changed(&self.1, Area::Chats);
        answer
    }
}

/// Turning the assistant off stops every running answer.
pub(super) fn stop_all() {
    let running: Vec<String> = RUNNING.lock().unwrap().keys().cloned().collect();
    running.iter().for_each(|chat| stop(chat));
}

/// For a provider without a key: the question is saved, and the answer says why.
struct Refuses(ChatError);

#[async_trait]
impl ModelClient for Refuses {
    async fn models(&self) -> Result<Vec<ModelInfo>, ChatError> {
        Err(self.0.clone())
    }
    async fn stream(&self, _: ModelRequest) -> Result<ModelStream, ChatError> {
        Err(self.0.clone())
    }
}

fn skill(settings: &Settings, name: Option<&str>) -> Option<String> {
    let (scope, name) = name?.split_once(':')?;
    let project = settings.project_folder.as_ref();
    let skill = match scope {
        "own" => read_skill_in(SkillScope::Global, None, name),
        "folder" => {
            let folder = project.filter(|p| p.trusted == Some(true))?;
            read_skill_in(SkillScope::Project, Some(&folder.path), name)
        }
        _ => None,
    };
    skill.map(|s| s.body)
}

fn model_of(settings: &Settings, chat: &ChatInfo) -> Result<ModelRef, String> {
    let own = chat.provider.zip(chat.model.clone());
    let own = own.map(|(provider, model)| ModelRef { provider, model });
    settings
        .assistant
        .on
        .then(|| own.or_else(|| settings.model()))
        .flatten()
        .ok_or_else(|| "The assistant isn't set up yet.".to_string())
}

fn text(e: StoreError) -> String {
    match e {
        StoreError::NotFound(_) => "This chat doesn't exist any more.".into(),
        e => e.to_string(),
    }
}

/// Start the answer to a new question, or to the last one again. Gives the id of the turn.
fn start<R: Runtime>(
    app: AppHandle<R>,
    chat_id: String,
    input: UserInput,
    again: bool,
) -> Result<String, String> {
    let base = app.state::<Base>();
    let store = base.chats()?;
    let settings = base.settings.get();
    let chat = store.chat_info(&chat_id).map_err(text)?;
    let model = model_of(&settings, &chat)?;
    let flags = Arc::new(store.flags(&chat_id).map_err(text)?);
    let (stop, cancel) = Cancel::new();
    let events = Arc::new(Window {
        app: app.clone(),
        held: Arc::default(),
    });
    let questions = app.state::<Arc<Questions>>().inner().clone();
    let asking = Arc::new(Asking(questions, app.clone()));
    let turn = Turn::new(chat_id.clone(), cancel.clone(), flags, asking, events);
    let turn_id = turn.turn_id.clone();
    {
        let mut running = RUNNING.lock().unwrap();
        if running.contains_key(&chat_id) {
            return Err("The assistant is still answering in this chat.".into());
        }
        let now = Running {
            turn_id: turn_id.clone(),
            stop,
            state: ChatState::Running,
        };
        running.insert(chat_id.clone(), now);
    }
    changed(&app, Area::Chats);
    let ended = turn_id.clone();
    tauri::async_runtime::spawn(async move {
        answer(&app, turn, model, settings, chat.skill, input, again).await;
        forget(&chat_id, &ended);
        changed(&app, Area::Chats);
    });
    Ok(turn_id)
}

async fn answer<R: Runtime>(
    app: &AppHandle<R>,
    turn: Turn,
    model: ModelRef,
    settings: Settings,
    chosen: Option<String>,
    mut input: UserInput,
    again: bool,
) {
    let _slot = match SLOTS.try_acquire() {
        Ok(slot) => Some(slot),
        Err(_) => {
            set_state(&turn.chat_id, ChatState::Waiting);
            changed(app, Area::Chats);
            turn.send(TurnEvent::Notice(zanto_core::chat::Notice {
                kind: zanto_core::chat::NoticeKind::WaitingForAnotherChat,
                text: None,
            }));
            let slot = tokio::select! {
                () = turn.cancel.wait() => None,
                slot = SLOTS.acquire() => slot.ok(),
            };
            set_state(&turn.chat_id, ChatState::Running);
            changed(app, Area::Chats);
            slot
        }
    };
    let base = app.state::<Base>();
    let Ok(store) = base.chats() else { return };
    let local = (model.provider == Provider::Ollama).then(|| ollama(&settings, None));
    let mut info = ModelInfo::default();
    let mut window = usual_window(model.provider);
    let mut client = client_for(&settings, model.provider);
    if matches!(model.provider, Provider::Ollama | Provider::Server) {
        let shown = tokio::select! {
            () = turn.cancel.wait() => Ok(ModelInfo::default()),
            shown = look(&settings, &model) => shown,
        };
        match shown {
            Ok(shown) => info = shown,
            Err(e) => client = Err(e),
        }
        let wanted = settings.options(model.provider).window.unwrap_or(window);
        window = wanted
            .clamp(4096, 131_072)
            .min(info.window.unwrap_or(usize::MAX));
    }
    let client = client.unwrap_or_else(|e| Box::new(Refuses(e)));
    let tools: Arc<dyn ToolSource> = app.state::<Arc<AppTools>>().inner().clone();
    let tools = ToolSet::for_chat(guard(&base), &info, vec![tools], finance::is_statement);
    input.skill = skill(&settings, chosen.as_deref());
    let (context, finance) = load_context(&settings.context_folders, finance::is_statement);
    // As if a tool had read them: no web and commands, and online only with the user's yes.
    if finance {
        turn.flags.set_finance();
    }
    input.context = (!context.is_empty()).then(|| outside::wrap("context files", &context));
    let name = model.model.clone();
    let mut with = Model::new(
        client.as_ref(),
        model.provider,
        name,
        window,
        &base.settings,
    );
    // A trusted project folder may bring its own answer settings.
    with.tuning = settings.with_project().tuning;
    with.remote = info.remote;
    // The client goes there, whatever is saved later.
    with.address = settings.options(with.provider).address;
    match again {
        true => run_again(&turn, &with, store, &tools, input).await,
        false => run_turn(&turn, &with, store, &tools, input).await,
    };
    // A tool may have changed something.
    changed(app, Area::Finance);
    changed(app, Area::Library);
    if let Some(local) = local.filter(|_| !info.remote) {
        let _ = local.unload_above(&model.model, MEMORY_LIMIT).await;
    }
}

/// Without a chat: a new one. Answers at once.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // the names of the command
pub async fn send_message<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    picked: State<'_, Picked>,
    chat_id: Option<String>,
    text: String,
    attachments: Vec<Attachment>,
    looking_at: Option<Value>,
    // Only for a new chat. None: the one used last; empty: none.
    skill: Option<String>,
) -> Result<Sent, String> {
    let store = base.chats()?;
    let paths: Vec<PathBuf> = attachments
        .iter()
        .filter_map(|a| a.path.clone().map(PathBuf::from))
        .collect();
    // Only files that the user picked or dropped for the assistant, not those for the import.
    for path in &paths {
        picked.check_attached(path)?;
    }
    let chat_id = match chat_id {
        Some(id) => id,
        None => {
            if let Some(skill) = skill {
                remember_skill(&base, &skill)?;
                changed(&app, Area::Settings);
            }
            new_chat(store, &base.settings.get())?
        }
    };
    for path in paths {
        guard(&base).grant(&chat_id, path);
    }
    let input = UserInput {
        text,
        attachments,
        looking_at,
        ..Default::default()
    };
    let turn_id = start(app, chat_id.clone(), input, false)?;
    Ok(Sent { chat_id, turn_id })
}

fn remember_skill(base: &Base, skill: &str) -> Result<(), String> {
    let skill = (!skill.is_empty()).then(|| skill.to_string());
    base.settings.update(|s| s.last_skill = skill)?;
    Ok(())
}

/// A new chat takes the model and skill used last.
fn new_chat(store: &Store, settings: &Settings) -> Result<String, String> {
    // A trusted project folder may bring its own model and skill.
    let settings = settings.with_project();
    let model = settings
        .model()
        .ok_or("The assistant isn't set up yet.".to_string())?;
    let session = zanto_core::store::Session::new("", "default");
    store.save_session(&session).map_err(text)?;
    store.set_model(&session.id, &model).map_err(text)?;
    if let Some(skill) = &settings.last_skill {
        store.set_skill(&session.id, skill).map_err(text)?;
    }
    Ok(session.id)
}

/// The tools of a part of a chat that changed something: finance, and files.
fn changes(rows: &[Row]) -> (bool, usize) {
    let tools = AppTools.defs();
    let finance = |name: &str| {
        !["ask", "open_page"].contains(&name)
            && tools.iter().any(|d| d.name == name && !d.read_only)
    };
    let used: Vec<String> = rows
        .iter()
        .filter_map(|r| r.meta.as_ref()?["tools"].as_array())
        .flatten()
        .filter(|t| t["ok"] == true)
        .filter_map(|t| t["name"].as_str().map(str::to_string))
        .collect();
    let files = used
        .iter()
        .filter(|n| *n == "write_file" || *n == "edit_file");
    (used.iter().any(|n| finance(n)), files.count())
}

/// `changes`: what to do with changes that the answer made: `undo`, `keep`, or none to be told.
#[tauri::command]
pub async fn retry_turn<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    picked: State<'_, Picked>,
    chat_id: String,
    changes: Option<String>,
) -> Result<Retry, String> {
    if RUNNING.lock().unwrap().contains_key(&chat_id) {
        return Err("The assistant is still answering in this chat.".into());
    }
    let store = base.chats()?;
    let mut rows = store.rows(&chat_id).map_err(text)?;
    let at = rows
        .iter()
        .rposition(|r| r.role == "user")
        .ok_or("There is nothing to try again.")?;
    let after = rows.split_off(at + 1);
    let question = Msg::from(rows.pop().expect("the question"));
    let turn_ids: Vec<String> = question.turn_id.iter().cloned().collect();
    let (in_finance, files) = self::changes(&after);
    let done = match in_finance {
        true => Some(finance::changed_by(base.data()?, &turn_ids)?),
        false => None,
    };
    let count = files + done.as_ref().map_or(0, |d| d.count);
    let can_undo = files == 0 && done.as_ref().is_none_or(|d| d.can_undo);
    match changes.as_deref() {
        None if count > 0 => {
            return Ok(Retry {
                turn_id: None,
                changes: count,
                can_undo,
            })
        }
        Some("undo") if count > 0 => {
            if !can_undo {
                return Err("The changes can't be undone any more.".into());
            }
            finance::undo_all_by(base.data()?, &turn_ids)?;
            changed(&app, Area::Finance);
        }
        _ => {}
    }
    store
        .delete_after(&chat_id, question_position(store, &chat_id, question.id)?)
        .map_err(text)?;
    let input = UserInput {
        text: question.text,
        attachments: question.attachments,
        ..Default::default()
    };
    grant_again(&guard(&base), &picked, &chat_id, &input.attachments);
    let turn_id = start(app, chat_id, input, true)?;
    Ok(Retry {
        turn_id: Some(turn_id),
        changes: 0,
        can_undo: true,
    })
}

/// Only what the user picked since zanto was opened: a restored backup could name any file.
/// For others the assistant has to ask.
fn grant_again(guard: &PermissionGuard, picked: &Picked, chat_id: &str, files: &[Attachment]) {
    let paths = files.iter().filter_map(|a| a.path.as_ref());
    for path in paths.map(PathBuf::from) {
        if picked.check_attached(&path).is_ok() {
            guard.grant(chat_id, path);
        }
    }
}

fn question_position(store: &Store, chat_id: &str, id: i64) -> Result<usize, String> {
    let rows = store.rows(chat_id).map_err(text)?;
    let row = rows.iter().find(|r| r.id == id);
    Ok(row.ok_or("There is nothing to try again.")?.position)
}

#[tauri::command]
pub async fn stop_turn(chat_id: String) -> Result<(), String> {
    stop(&chat_id);
    Ok(())
}

fn stop(chat_id: &str) {
    if let Some(running) = RUNNING.lock().unwrap().get(chat_id) {
        running.stop.stop();
    }
}

#[tauri::command]
pub async fn list_chats(
    base: State<'_, Base>,
    archived: bool,
    search: Option<String>,
    offset: usize,
    limit: usize,
) -> Result<ChatList, String> {
    let (chats, total) = base
        .chats()?
        .list_chats(archived, search.as_deref(), offset, limit)
        .map_err(text)?;
    Ok(ChatList {
        chats: chats.into_iter().map(info).collect(),
        total,
    })
}

/// The newest, or those before the message `before`.
#[tauri::command]
pub async fn read_chat(
    base: State<'_, Base>,
    chat_id: String,
    before: Option<i64>,
    limit: usize,
) -> Result<Messages, String> {
    let store = base.chats()?;
    let (messages, has_more) = store.read_chat(&chat_id, before, limit).map_err(text)?;
    Ok(Messages { messages, has_more })
}

/// Change only what is given. An empty `skill` takes it away.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // the names of the command
pub async fn update_chat<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    chat_id: String,
    title: Option<String>,
    archived: Option<bool>,
    provider: Option<Provider>,
    model: Option<String>,
    skill: Option<String>,
) -> Result<ChatInfo, String> {
    let store = base.chats()?;
    if let Some((provider, model)) = provider.zip(model.filter(|m| !m.is_empty())) {
        // The history goes along to the new model.
        let chat = store.chat_info(&chat_id).map_err(text)?;
        let settings = base.settings.get();
        if chat.saw_finance
            && settings.is_online(provider)
            && !settings.finance_consent.contains(&provider)
        {
            let questions = app.state::<Arc<Questions>>().inner().clone();
            let ask = consent_question(&settings, provider);
            let yes = questions.ask(None, ask).await == Answer::Yes;
            // The address may change while the question is open: the yes was for the other.
            let same =
                base.settings.get().options(provider).address == settings.options(provider).address;
            if !(yes && same) {
                return Err("Finance data may not be sent there.".into());
            }
            base.settings.update(|s| {
                if s.options(provider).address == settings.options(provider).address {
                    s.finance_consent.push(provider)
                }
            })?;
        }
        let model = ModelRef { provider, model };
        store.set_model(&chat_id, &model).map_err(text)?;
    }
    if let Some(title) = title {
        store.set_title(&chat_id, title.trim()).map_err(text)?;
    }
    if let Some(archived) = archived {
        store.set_archived(&chat_id, archived).map_err(text)?;
    }
    if let Some(skill) = skill {
        store.set_skill(&chat_id, &skill).map_err(text)?;
        remember_skill(&base, &skill)?;
        changed(&app, Area::Settings);
    }
    changed(&app, Area::Chats);
    Ok(info(store.chat_info(&chat_id).map_err(text)?))
}

#[tauri::command]
pub async fn delete_chat<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    chat_id: String,
) -> Result<(), String> {
    stop(&chat_id);
    base.chats()?.trash_chat(&chat_id).map_err(text)?;
    guard(&base).forget_chat(&chat_id);
    changed(&app, Area::Chats);
    Ok(())
}

#[tauri::command]
pub async fn restore_chat<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    chat_id: String,
) -> Result<(), String> {
    base.chats()?.restore_chat(&chat_id).map_err(text)?;
    changed(&app, Area::Chats);
    Ok(())
}

#[cfg(test)]
pub(crate) mod testing {
    use std::io::{Read, Write};
    use std::sync::{Arc, Mutex};

    /// An Ollama that answers everything with `body`, and the paths that were asked for.
    pub fn ollama(body: &'static str) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let kept = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut start = [0; 65536];
                let n = stream.read(&mut start).unwrap();
                let start = String::from_utf8_lossy(&start[..n]).into_owned();
                let path = start.split(' ').nth(1).unwrap_or_default();
                kept.lock().unwrap().push(path.to_string());
                let length = body.len();
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all((head + body).as_bytes());
            }
        });
        (address, asked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn try_again_allows_only_files_the_user_picked() {
        use super::super::files::Purpose;
        use zanto_core::permissions::Access;
        use zanto_core::tools::testing::{turn, Script};
        let dir = tempfile::tempdir().unwrap();
        let [mine, other] = ["mine.txt", "other.txt"].map(|n| dir.path().join(n));
        for file in [&mine, &other] {
            std::fs::write(file, "x").unwrap();
        }
        let picked = Picked::default();
        picked.add(vec![mine.clone()], Purpose::Attach).unwrap();
        let file = SettingsFile::open(dir.path().join("data/settings.json"));
        let guard = PermissionGuard::new(Arc::new(file));
        let saved: Vec<Attachment> = [&mine, &other]
            .map(|p| serde_json::json!({"path": p, "name": "a", "size": 1, "isImage": false}))
            .map(|a| serde_json::from_value(a).unwrap())
            .into();
        let asked = Script::new([Answer::No]);
        let turn = turn("1", asked.clone());
        grant_again(&guard, &picked, &turn.chat_id, &saved);
        let mut may = Vec::new();
        for path in [&mine, &other] {
            let path = path.to_str().unwrap();
            let read = guard.check(&turn, "read_file", path, Access::Read, None);
            may.push(read.await.is_ok());
        }
        assert_eq!((may, asked.count()), (vec![true, false], 1));
    }

    /// One question with a bank file in a context folder. The paths Ollama was asked for,
    /// and whether the chat has seen finance data.
    fn ask_with_a_bank_file(shown: &'static str) -> (Vec<String>, bool) {
        use tauri::test::{mock_builder, mock_context, noop_assets};
        use tauri::Listener;
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("notes");
        std::fs::create_dir(&folder).unwrap();
        let bank = "Date\tText\tAmount\n01.02.2026\tShop\t-5,00\n02.02.2026\tShop\t-6,00\n";
        std::fs::write(folder.join("bank.txt"), bank).unwrap();
        let (address, asked) = testing::ollama(shown);
        let app = crate::with_commands(mock_builder())
            .manage(Base::new(dir.path(), dir.path().join("zanto.db")))
            .build(mock_context(noop_assets()))
            .unwrap();
        let base = app.state::<Base>();
        base.start();
        let update = |s: &mut Settings| {
            s.assistant.on = true;
            s.assistant.provider = Some(Provider::Ollama);
            s.assistant.model = Some("m".into());
            s.providers.entry(Provider::Ollama).or_default().address = Some(address);
            let folder = zanto_core::settings::ContextFolder {
                path: folder,
                on: true,
            };
            s.context_folders = vec![folder];
        };
        base.settings.update(update).unwrap();
        let (send, ended) = std::sync::mpsc::channel();
        app.listen_any("turn_ended", move |_| send.send(()).unwrap());
        let handle = app.handle().clone();
        let sent = tauri::async_runtime::block_on(send_message(
            handle,
            app.state(),
            app.state(),
            None,
            "hello".into(),
            Vec::new(),
            None,
            None,
        ))
        .unwrap();
        ended.recv_timeout(Duration::from_secs(60)).unwrap();
        let flags = base.chats().unwrap().flags(&sent.chat_id).unwrap();
        let asked = asked.lock().unwrap().clone();
        (asked, flags.finance())
    }

    #[test]
    fn a_bank_file_in_a_context_folder_counts_as_finance_data() {
        let answer = r#"{"message":{"content":"hi"},"done":true}"#;
        let (asked, finance) = ask_with_a_bank_file(answer);
        assert!(asked.contains(&"/api/chat".into()), "{asked:?}");
        assert!(finance);
    }

    #[test]
    fn nothing_is_sent_to_a_model_that_ollama_says_nothing_about() {
        let (asked, _) = ask_with_a_bank_file("not known");
        assert!(asked.contains(&"/api/show".into()), "{asked:?}");
        assert!(!asked.contains(&"/api/chat".into()), "{asked:?}");
    }

    use zanto_core::chat::instruction_tokens;
    use zanto_core::settings::SettingsFile;

    #[test]
    fn try_again_knows_what_changed() {
        let row = |name: &str, ok: bool| Row {
            id: 1,
            position: 1,
            role: "assistant".into(),
            message: None,
            meta: Some(serde_json::json!({"tools": [{"name": name, "ok": ok}]})),
        };
        assert_eq!(changes(&[row("add_transaction", true)]), (true, 0));
        assert_eq!(changes(&[row("add_transaction", false)]), (false, 0));
        assert_eq!(
            changes(&[row("find_transactions", true), row("ask", true)]),
            (false, 0)
        );
        assert_eq!(changes(&[row("write_file", true)]), (false, 1));
    }

    #[test]
    fn a_new_chats_instructions_stay_under_3000_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let file = Arc::new(SettingsFile::open(dir.path().join("settings.json")));
        let guard = Arc::new(PermissionGuard::new(file));
        let tools = ToolSet::for_chat(
            guard,
            &ModelInfo::default(),
            vec![Arc::new(AppTools)],
            finance::is_statement,
        );
        let tokens = instruction_tokens(&tools, &Default::default());
        assert!(tokens <= 3000, "{tokens}");
    }
}
