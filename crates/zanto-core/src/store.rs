//! The database file: opening it safely, its versions, and the saved chats in it.
//! Finance has its own tables in the same file (`data::DataStore`).

use crate::chat::history::auto_title;
use crate::chat::{ChatFlags, ChatInfo, ChatState, MessageMeta, Msg, MsgRole};
use crate::models::{ModelRef, Provider};
use crate::time::{new_id, unix_now};
use genai::chat::{ChatMessage, ChatRole};
use rusqlite::config::DbConfig;
use rusqlite::{Connection, ErrorCode, OptionalExtension, params};
use rusqlite_migration::{M, Migrations};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, OnceLock};

/// Marks a file as zanto's ("ZNTO"). A file from before version 6 has 0.
pub const APPLICATION_ID: i32 = 0x5A4E_544F;

/// Why the database can't be used. Nothing was changed in any of these cases.
#[derive(Debug, PartialEq)]
pub enum OpenError {
    /// Not a zanto database, or a broken one.
    Damaged(String),
    /// Saved by a newer zanto.
    Newer,
    /// In use by another program, or no right to open it.
    Locked(String),
    NoSpace,
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Damaged(e) => write!(f, "the database is damaged: {e}"),
            Self::Newer => write!(f, "the database was saved by a newer zanto"),
            Self::Locked(e) => write!(f, "the database can't be opened: {e}"),
            Self::NoSpace => write!(f, "the disk is full"),
        }
    }
}
impl std::error::Error for OpenError {}

impl From<rusqlite::Error> for OpenError {
    fn from(e: rusqlite::Error) -> Self {
        match e.sqlite_error_code() {
            Some(ErrorCode::DiskFull) => Self::NoSpace,
            Some(
                ErrorCode::DatabaseBusy
                | ErrorCode::DatabaseLocked
                | ErrorCode::CannotOpen
                | ErrorCode::ReadOnly
                | ErrorCode::PermissionDenied
                | ErrorCode::SystemIoFailure,
            ) => Self::Locked(e.to_string()),
            _ => Self::Damaged(e.to_string()),
        }
    }
}

impl From<std::io::Error> for OpenError {
    fn from(e: std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::StorageFull => Self::NoSpace,
            _ => Self::Locked(e.to_string()),
        }
    }
}

/// `zanto.db` in the data folder, or `$ZANTO_DB`.
pub fn db_path() -> Option<PathBuf> {
    match std::env::var_os("ZANTO_DB") {
        Some(path) => Some(path.into()),
        None => crate::settings::data_dir().map(|d| d.join("zanto.db")),
    }
}

/// The only way to open the database. It is checked first, and copied before its
/// version goes up.
pub fn open_database(path: &Path) -> Result<Connection, OpenError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let _turn = take_turn(path)?;
    let (mut conn, version, tables) = open_checked(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    if version < VERSION {
        let copy = match tables {
            0 => None,
            _ => Some(copy_database(&conn, path, "before-update")?),
        };
        if let Err(e) = migrations().to_latest(&mut conn) {
            // Nothing was changed, and each new try would leave one more copy.
            if let Some(copy) = copy {
                let _ = std::fs::remove_file(copy);
            }
            return Err(match e {
                rusqlite_migration::Error::RusqliteError { err, .. } => err.into(),
                e => OpenError::Damaged(e.to_string()),
            });
        }
    }
    Ok(conn)
}

/// One program at a time (app and command line) may open, copy or replace the database,
/// until the answer is dropped.
pub fn take_turn(database: &Path) -> Result<std::fs::File, OpenError> {
    // Writing to the file also tells a full disk from a locked one, which SQLite doesn't.
    let mut turn = std::fs::File::create(database.with_extension("lock"))?;
    turn.lock()?;
    turn.write_all(b"zanto")?;
    Ok(turn)
}

/// Open a file only if it is a whole database of zanto that this version can read. Its
/// version stays as it is. With it come that version and the number of tables.
pub fn open_checked(path: &Path) -> Result<(Connection, i32, i32), OpenError> {
    // SQLite would throw away what is in the `-wal`.
    let size = |p: &Path| std::fs::metadata(p).map_or(0, |m| m.len());
    if path.exists() && size(path) == 0 && size(&path.with_extension("db-wal")) > 0 {
        return Err(OpenError::Damaged("the file is empty".into()));
    }
    let conn = Connection::open(path)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    // Closing a refused file must not merge or delete what lies next to it (`-wal`).
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
    if conn.is_readonly("main")? {
        return Err(OpenError::Locked("it is read-only".into()));
    }
    let number = |pragma: &str| conn.pragma_query_value(None, pragma, |r| r.get::<_, i32>(0));
    let version = number("user_version")?;
    let (tables, ours): (i32, i32) = conn.query_row(
        "SELECT COUNT(*), COUNT(*) FILTER (WHERE name IN ('sessions', 'data_stores')) FROM sqlite_schema",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let known = match number("application_id")? {
        APPLICATION_ID => true,
        0 => tables == 0 || ours > 0,
        _ => false,
    };
    if !known {
        return Err(OpenError::Damaged("it belongs to another program".into()));
    }
    if version > VERSION {
        return Err(OpenError::Newer);
    }
    let check: String = conn.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
    if check != "ok" {
        return Err(OpenError::Damaged(check));
    }
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, false)?;
    Ok((conn, version, tables))
}

/// Save a complete copy as `<name>-<date-time>.db` next to the database. It gets this
/// name only when it is complete.
pub fn copy_database(conn: &Connection, path: &Path, name: &str) -> Result<PathBuf, OpenError> {
    let part = path.with_file_name(format!("{name}.part"));
    // Left behind by a try that was stopped.
    let _ = std::fs::remove_file(&part);
    if let Err(e) = conn.execute("VACUUM INTO ?1", [part.to_string_lossy()]) {
        let _ = std::fs::remove_file(&part);
        return Err(e.into());
    }
    let copy = free_path(&path.with_file_name(format!("{name}-{}.db", file_time())));
    std::fs::rename(part, &copy)?;
    Ok(copy)
}

/// The local time for a file name.
pub fn file_time() -> String {
    chrono::Local::now().format("%Y-%m-%d-%H%M%S").to_string()
}

/// `path`, or `…-2`, `…-3` if it exists: a file is never overwritten.
pub fn free_path(path: &Path) -> PathBuf {
    let part = |p: Option<&std::ffi::OsStr>| p.unwrap_or_default().to_string_lossy().into_owned();
    let (stem, ending) = (part(path.file_stem()), part(path.extension()));
    std::iter::once(path.to_path_buf())
        .chain((2..).map(|n| path.with_file_name(format!("{stem}-{n}.{ending}"))))
        .find(|p| !p.exists())
        .expect("a free number exists")
}

/// The number of migrations below.
const VERSION: i32 = 8;

fn migrations() -> &'static Migrations<'static> {
    static MIGRATIONS: OnceLock<Migrations<'static>> = OnceLock::new();
    MIGRATIONS.get_or_init(|| {
        Migrations::new(vec![
            M::up(
                "CREATE TABLE IF NOT EXISTS sessions (
                    id          TEXT PRIMARY KEY,
                    title       TEXT NOT NULL DEFAULT '',
                    workspace   TEXT NOT NULL DEFAULT '',
                    created_at  INTEGER NOT NULL,
                    updated_at  INTEGER NOT NULL
                );
                CREATE TABLE IF NOT EXISTS messages (
                    id          INTEGER PRIMARY KEY AUTOINCREMENT,
                    session_id  TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                    position    INTEGER NOT NULL,
                    role        TEXT NOT NULL,
                    content     TEXT NOT NULL,
                    UNIQUE(session_id, position)
                );",
            ),
            // Sessions are scoped to the active micro-app (NULL = general mode).
            M::up("ALTER TABLE sessions ADD COLUMN app_id TEXT;"),
            // Archive flag (0/1), session summary text, per-message metadata JSON.
            M::up("ALTER TABLE sessions ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;"),
            M::up("ALTER TABLE sessions ADD COLUMN summary TEXT;"),
            M::up("ALTER TABLE messages ADD COLUMN metadata TEXT;"),
            // 6: `APPLICATION_ID`. A restore recognises the file by it.
            M::up("PRAGMA application_id = 1515082831;"),
            // 7: what belongs to a chat. A chat of a beta's command line has a folder as its
            // workspace.
            M::up(
                "ALTER TABLE sessions ADD COLUMN provider TEXT;
                 ALTER TABLE sessions ADD COLUMN model TEXT;
                 ALTER TABLE sessions ADD COLUMN skill TEXT;
                 ALTER TABLE sessions ADD COLUMN saw_finance INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE sessions ADD COLUMN saw_outside INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE sessions ADD COLUMN summary_upto INTEGER;
                 ALTER TABLE sessions ADD COLUMN deleted_at INTEGER;
                 ALTER TABLE sessions ADD COLUMN made_by TEXT NOT NULL DEFAULT 'app';
                 UPDATE sessions SET saw_finance = 1 WHERE app_id = 'finance';
                 UPDATE sessions SET made_by = 'cli' WHERE workspace <> 'default';",
            ),
            // 8: the Library, and the pictures of chats.
            M::up(
                "CREATE TABLE IF NOT EXISTS library (
                   id INTEGER PRIMARY KEY, title TEXT NOT NULL,
                   kind TEXT NOT NULL CHECK(kind IN ('text','html','table','chart','metric','list','facts','image')),
                   content TEXT NOT NULL, mime TEXT NOT NULL, chat_id TEXT,
                   has_finance INTEGER NOT NULL DEFAULT 0, from_web INTEGER NOT NULL DEFAULT 0,
                   origin TEXT NOT NULL CHECK(origin IN ('app','assistant')), as_of TEXT,
                   created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, deleted_at INTEGER );
                 CREATE INDEX IF NOT EXISTS library_updated ON library(deleted_at, updated_at DESC);
                 CREATE TABLE IF NOT EXISTS chat_files (id INTEGER PRIMARY KEY, chat_id TEXT, mime TEXT NOT NULL,
                   bytes BLOB NOT NULL, created_at INTEGER NOT NULL);",
            ),
        ])
    })
}

#[derive(Debug)]
pub enum StoreError {
    Db(rusqlite::Error),
    Open(OpenError),
    Json(serde_json::Error),
    NotFound(String),
    AmbiguousPrefix(String),
    NoDataDir,
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Db(e) => write!(f, "database error: {e}"),
            Self::Open(e) => write!(f, "{e}"),
            Self::Json(e) => write!(f, "json error: {e}"),
            Self::NotFound(id) => write!(f, "session not found: {id}"),
            Self::AmbiguousPrefix(p) => write!(f, "ambiguous session prefix: {p}"),
            Self::NoDataDir => write!(f, "could not resolve app data directory"),
        }
    }
}

impl std::error::Error for StoreError {}
impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Db(e)
    }
}
impl From<OpenError> for StoreError {
    fn from(e: OpenError) -> Self {
        Self::Open(e)
    }
}
impl From<serde_json::Error> for StoreError {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

/// A saved message.
#[derive(Debug, Clone)]
pub struct Row {
    pub id: i64,
    pub position: usize,
    pub role: String,
    /// None: it can't be read.
    pub message: Option<ChatMessage>,
    pub meta: Option<serde_json::Value>,
}

impl From<Row> for Msg {
    fn from(row: Row) -> Msg {
        // Rows of a beta have other things beside the text, or nothing.
        let meta: MessageMeta = row
            .meta
            .and_then(|m| serde_json::from_value(m).ok())
            .unwrap_or_default();
        let text = row.message.as_ref().and_then(|m| m.content.first_text());
        Msg {
            id: row.id,
            role: match row.role.as_str() {
                "user" => MsgRole::User,
                _ => MsgRole::Assistant,
            },
            text: text.unwrap_or_default().to_string(),
            broken: row.message.is_none(),
            turn_id: meta.turn_id,
            state: meta.state,
            error: meta.error,
            attachments: meta.attachments,
            thinking: meta.thinking,
            tools: meta.tools,
            blocks: meta.blocks,
            notices: meta.notices,
            next_steps: meta.next_steps,
        }
    }
}

const CHAT: &str = "id, title, updated_at, archived, provider, model, skill, saw_finance,
    (SELECT json_extract(metadata, '$.state') FROM messages
     WHERE session_id = sessions.id ORDER BY position DESC LIMIT 1)";

fn chat_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ChatInfo> {
    let provider: Option<String> = r.get(4)?;
    Ok(ChatInfo {
        id: r.get(0)?,
        title: r.get(1)?,
        updated_at: r.get::<_, i64>(2)? as u64,
        archived: r.get(3)?,
        state: match r.get::<_, Option<String>>(8)?.as_deref() {
            Some("failed") => ChatState::Failed,
            _ => ChatState::Idle,
        },
        provider: provider.as_deref().and_then(Provider::from_id),
        model: r.get(5)?,
        skill: r.get(6)?,
        saw_finance: r.get(7)?,
    })
}

pub struct Session {
    pub id: String,
    pub title: String,
    pub workspace: String,
    pub app_id: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
    pub archived: bool,
    pub summary: Option<String>,
    pub messages: Vec<ChatMessage>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SessionMeta {
    pub id: String,
    pub title: String,
    pub workspace: String,
    pub app_id: Option<String>,
    pub created_at: u64,
    pub updated_at: u64,
    pub message_count: usize,
    pub archived: bool,
}

impl Session {
    pub fn new(title: impl Into<String>, workspace: impl Into<String>) -> Self {
        let now = unix_now();
        Session {
            id: new_id(),
            title: title.into(),
            workspace: workspace.into(),
            app_id: None,
            created_at: now,
            updated_at: now,
            archived: false,
            summary: None,
            messages: Vec::new(),
        }
    }
}

pub struct Store {
    conn: Mutex<Connection>,
}

// Connection is Send but not Sync; wrapping in Mutex makes Store Send + Sync.
unsafe impl Sync for Store {}

impl Store {
    /// Open `db_path()`.
    pub fn open() -> Result<Self, StoreError> {
        Self::open_at(&db_path().ok_or(StoreError::NoDataDir)?)
    }

    pub fn open_at(path: &Path) -> Result<Self, StoreError> {
        Ok(Store {
            conn: Mutex::new(open_database(path)?),
        })
    }

    /// For `library.rs`.
    pub(crate) fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap()
    }

    /// Upsert the session metadata row (does not touch messages).
    pub fn save_session(&self, session: &Session) -> Result<(), StoreError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO sessions (id, title, workspace, app_id, created_at, updated_at, archived, summary, made_by)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, iif(?3 = 'default', 'app', 'cli'))
             ON CONFLICT(id) DO UPDATE SET updated_at = excluded.updated_at",
            params![session.id, session.title, session.workspace, session.app_id, session.created_at as i64, session.updated_at as i64, session.archived as i64, session.summary],
        )?;
        Ok(())
    }

    /// Add a message behind the others, and give its position. Refused for a deleted chat. The
    /// first question also becomes the title.
    pub fn append(
        &self,
        session_id: &str,
        msg: &ChatMessage,
        metadata: Option<&serde_json::Value>,
    ) -> Result<usize, StoreError> {
        let content = serde_json::to_string(msg)?;
        let metadata = metadata.map(serde_json::to_string).transpose()?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let title = match msg.role {
            ChatRole::User => auto_title(std::slice::from_ref(msg)),
            _ => String::new(),
        };
        let found = tx.execute(
            "UPDATE sessions SET updated_at = ?2, title = iif(title = '', ?3, title)
             WHERE id = ?1 AND deleted_at IS NULL",
            params![session_id, unix_now() as i64, title],
        )?;
        if found == 0 {
            return Err(StoreError::NotFound(session_id.into()));
        }
        let at: i64 = tx.query_row(
            "SELECT coalesce(max(position) + 1, 0) FROM messages WHERE session_id = ?1",
            params![session_id],
            |r| r.get(0),
        )?;
        tx.execute(
            "INSERT INTO messages (session_id, position, role, content, metadata) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![session_id, at, role_str(&msg.role), content, metadata],
        )?;
        tx.commit()?;
        Ok(at as usize)
    }

    /// All messages in order. One that can't be read has no `message`; the rest opens.
    pub fn rows(&self, session_id: &str) -> Result<Vec<Row>, StoreError> {
        self.rows_where(session_id, i64::MAX, -1)
    }

    /// The newest `limit` before the row `before`, oldest first.
    fn rows_where(&self, id: &str, before: i64, limit: i64) -> Result<Vec<Row>, StoreError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, position, role, content, metadata FROM messages
             WHERE session_id = ?1 AND id < ?2 ORDER BY position DESC LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![id, before, limit], |r| {
            let content: String = r.get(3)?;
            let meta: Option<String> = r.get(4)?;
            Ok(Row {
                id: r.get(0)?,
                position: r.get::<_, i64>(1)? as usize,
                role: r.get(2)?,
                message: serde_json::from_str(&content).ok(),
                meta: meta.and_then(|m| serde_json::from_str(&m).ok()),
            })
        })?;
        let mut rows = rows.collect::<Result<Vec<_>, _>>()?;
        rows.reverse();
        Ok(rows)
    }

    /// A page of a chat for the window, and whether there is more. Reading changes nothing.
    pub fn read_chat(
        &self,
        id: &str,
        before: Option<i64>,
        limit: usize,
    ) -> Result<(Vec<Msg>, bool), StoreError> {
        let mut rows = self.rows_where(id, before.unwrap_or(i64::MAX), -1)?;
        // Results of tools are shown with the call.
        rows.retain(|r| r.role != "tool" && r.role != "system");
        let more = rows.len() > limit;
        let rows = rows.split_off(rows.len().saturating_sub(limit));
        Ok((rows.into_iter().map(Msg::from).collect(), more))
    }

    /// The summary of the older messages, and the last position it covers.
    pub fn summary(&self, id: &str) -> Result<(Option<String>, Option<usize>), StoreError> {
        let conn = self.conn.lock().unwrap();
        let found = conn.query_row(
            "SELECT summary, summary_upto FROM sessions WHERE id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get::<_, Option<i64>>(1)?.map(|n| n as usize))),
        );
        found
            .optional()?
            .ok_or_else(|| StoreError::NotFound(id.into()))
    }

    pub fn set_summary_upto(
        &self,
        id: &str,
        summary: Option<&str>,
        upto: usize,
    ) -> Result<(), StoreError> {
        self.change(
            "UPDATE sessions SET summary = ?2, summary_upto = ?3 WHERE id = ?1",
            params![id, summary, upto as i64],
        )
    }

    fn change(&self, sql: &str, params: &[&dyn rusqlite::ToSql]) -> Result<(), StoreError> {
        let conn = self.conn.lock().unwrap();
        match conn.execute(sql, params)? {
            0 => Err(StoreError::NotFound("chat".into())),
            _ => Ok(()),
        }
    }

    /// Each part by its own change, never the whole row.
    pub fn set_title(&self, id: &str, title: &str) -> Result<(), StoreError> {
        let sql = "UPDATE sessions SET title = ?2 WHERE id = ?1";
        self.change(sql, params![id, title])
    }

    pub fn set_model(&self, id: &str, model: &ModelRef) -> Result<(), StoreError> {
        let sql = "UPDATE sessions SET provider = ?2, model = ?3 WHERE id = ?1";
        self.change(sql, params![id, model.provider.id(), model.model])
    }

    /// An empty one takes it away.
    pub fn set_skill(&self, id: &str, skill: &str) -> Result<(), StoreError> {
        let sql = "UPDATE sessions SET skill = nullif(?2, '') WHERE id = ?1";
        self.change(sql, params![id, skill])
    }

    /// The chats that use a skill, after it got a new name.
    pub fn rename_skill(&self, old: &str, new: &str) -> Result<(), StoreError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE sessions SET skill = ?2 WHERE skill = ?1",
            params![old, new],
        )?;
        Ok(())
    }

    pub fn trash_chat(&self, id: &str) -> Result<(), StoreError> {
        let sql = "UPDATE sessions SET deleted_at = ?2 WHERE id = ?1";
        self.change(sql, params![id, unix_now() as i64])
    }

    pub fn restore_chat(&self, id: &str) -> Result<(), StoreError> {
        let sql = "UPDATE sessions SET deleted_at = NULL WHERE id = ?1";
        self.change(sql, params![id])
    }

    pub fn chat_info(&self, id: &str) -> Result<ChatInfo, StoreError> {
        let conn = self.conn.lock().unwrap();
        let sql = format!("SELECT {CHAT} FROM sessions WHERE id = ?1");
        let found = conn.query_row(&sql, params![id], chat_row);
        found
            .optional()?
            .ok_or_else(|| StoreError::NotFound(id.into()))
    }

    /// The chats of the app, newest first, and how many there are.
    pub fn list_chats(
        &self,
        archived: bool,
        search: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> Result<(Vec<ChatInfo>, usize), StoreError> {
        let conn = self.conn.lock().unwrap();
        let filter = "FROM sessions WHERE made_by = 'app' AND deleted_at IS NULL
                      AND archived = ?1 AND instr(lower(title), lower(?2)) >= iif(?2 = '', 0, 1)";
        let search = search.unwrap_or_default().trim();
        let total: i64 = conn.query_row(
            &format!("SELECT count(*) {filter}"),
            params![archived, search],
            |r| r.get(0),
        )?;
        let mut stmt = conn.prepare(&format!(
            "SELECT {CHAT} {filter} ORDER BY updated_at DESC, rowid DESC LIMIT ?3 OFFSET ?4"
        ))?;
        let chats = stmt.query_map(
            params![archived, search, limit as i64, offset as i64],
            chat_row,
        )?;
        Ok((chats.collect::<Result<_, _>>()?, total as usize))
    }

    /// For "Try again": delete everything after the last question, in one transaction.
    pub fn delete_after(&self, id: &str, position: usize) -> Result<(), StoreError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM messages WHERE session_id = ?1 AND position > ?2",
            params![id, position as i64],
        )?;
        tx.execute(
            "UPDATE sessions SET summary = NULL, summary_upto = NULL
             WHERE id = ?1 AND summary_upto >= ?2",
            params![id, position as i64],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Replace what is saved beside one message.
    pub fn set_message_meta(
        &self,
        session_id: &str,
        pos: usize,
        meta: &MessageMeta,
    ) -> Result<(), StoreError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE messages SET metadata = ?1 WHERE session_id = ?2 AND position = ?3",
            params![serde_json::to_string(meta)?, session_id, pos as i64],
        )?;
        Ok(())
    }

    /// What the chat has seen so far.
    pub fn flags(&self, id: &str) -> Result<ChatFlags, StoreError> {
        let conn = self.conn.lock().unwrap();
        let found = conn.query_row(
            "SELECT saw_finance, saw_outside FROM sessions WHERE id = ?1",
            params![id],
            |r| {
                Ok(ChatFlags {
                    saw_finance: AtomicBool::new(r.get(0)?),
                    saw_outside: AtomicBool::new(r.get(1)?),
                    has_files: AtomicBool::default(),
                })
            },
        );
        found
            .optional()?
            .ok_or_else(|| StoreError::NotFound(id.into()))
    }

    /// Never takes one back.
    pub fn save_flags(&self, id: &str, flags: &ChatFlags) -> Result<(), StoreError> {
        let conn = self.conn.lock().unwrap();
        let n = conn.execute(
            "UPDATE sessions SET saw_finance = max(saw_finance, ?1), saw_outside = max(saw_outside, ?2)
             WHERE id = ?3",
            params![flags.finance(), flags.outside(), id],
        )?;
        match n {
            0 => Err(StoreError::NotFound(id.into())),
            _ => Ok(()),
        }
    }

    /// Load per-message metadata, positionally parallel to `Session.messages`.
    pub fn load_message_meta(
        &self,
        session_id: &str,
    ) -> Result<Vec<Option<serde_json::Value>>, StoreError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt =
            conn.prepare("SELECT metadata FROM messages WHERE session_id = ?1 ORDER BY position")?;
        stmt.query_map(params![session_id], |r| r.get::<_, Option<String>>(0))?
            .map(|r| {
                r.map_err(StoreError::from).and_then(|opt| match opt {
                    Some(s) => Ok(Some(serde_json::from_str(&s)?)),
                    None => Ok(None),
                })
            })
            .collect()
    }

    /// Load a full session including all messages.
    pub fn load_session(&self, id: &str) -> Result<Session, StoreError> {
        let conn = self.conn.lock().unwrap();

        let row = conn.query_row(
            "SELECT title, workspace, app_id, created_at, updated_at, archived, summary FROM sessions WHERE id = ?1",
            params![id],
            |r| Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, Option<String>>(6)?,
            )),
        );

        let (title, workspace, app_id, created_at, updated_at, archived, summary) = match row {
            Ok(r) => r,
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                return Err(StoreError::NotFound(id.to_string()));
            }
            Err(e) => return Err(e.into()),
        };

        let mut stmt =
            conn.prepare("SELECT content FROM messages WHERE session_id = ?1 ORDER BY position")?;

        let messages: Result<Vec<ChatMessage>, StoreError> = stmt
            .query_map(params![id], |r| r.get::<_, String>(0))?
            .map(|r| {
                r.map_err(StoreError::from)
                    .and_then(|s| serde_json::from_str(&s).map_err(StoreError::from))
            })
            .collect();

        Ok(Session {
            id: id.to_string(),
            title,
            workspace,
            app_id,
            created_at: created_at as u64,
            updated_at: updated_at as u64,
            archived: archived != 0,
            summary,
            messages: messages?,
        })
    }

    pub fn delete_session(&self, id: &str) -> Result<(), StoreError> {
        let conn = self.conn.lock().unwrap();
        let n = conn.execute("DELETE FROM sessions WHERE id = ?1", params![id])?;
        if n == 0 {
            return Err(StoreError::NotFound(id.to_string()));
        }
        Ok(())
    }

    /// List non-archived sessions, optionally filtered by workspace/app.
    /// Unpaginated (all rows). Prefer `list_sessions_page` for large lists.
    pub fn list_sessions(
        &self,
        workspace_filter: Option<&str>,
        app_filter: Option<&str>,
    ) -> Result<Vec<SessionMeta>, StoreError> {
        self.list_sessions_filtered(workspace_filter, app_filter, false, 0, None)
    }

    /// List archived sessions, optionally filtered by workspace/app.
    pub fn list_sessions_archived(
        &self,
        workspace_filter: Option<&str>,
        app_filter: Option<&str>,
    ) -> Result<Vec<SessionMeta>, StoreError> {
        self.list_sessions_filtered(workspace_filter, app_filter, true, 0, None)
    }

    /// List one page of sessions (newest-first), windowed by `offset`/`limit`.
    /// `archived` selects the active (false) or archived (true) list.
    pub fn list_sessions_page(
        &self,
        workspace_filter: Option<&str>,
        app_filter: Option<&str>,
        archived: bool,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<SessionMeta>, StoreError> {
        self.list_sessions_filtered(workspace_filter, app_filter, archived, offset, Some(limit))
    }

    /// Shared list query. `limit == None` returns all rows from `offset`
    /// onward; `Some(n)` windows to at most `n` rows. Ordered newest-first.
    fn list_sessions_filtered(
        &self,
        workspace_filter: Option<&str>,
        app_filter: Option<&str>,
        archived: bool,
        offset: usize,
        limit: Option<usize>,
    ) -> Result<Vec<SessionMeta>, StoreError> {
        let conn = self.conn.lock().unwrap();

        let mut sql = String::from(
            "SELECT s.id, s.title, s.workspace, s.created_at, s.updated_at, COUNT(m.id), s.app_id, s.archived
             FROM sessions s LEFT JOIN messages m ON m.session_id = s.id",
        );
        // archived flag is always constrained; workspace/app are optional.
        let mut conds: Vec<&str> = vec![if archived {
            "s.archived = 1"
        } else {
            "s.archived = 0"
        }];
        let mut binds: Vec<String> = Vec::new();
        if let Some(ws) = workspace_filter {
            conds.push("s.workspace = ?");
            binds.push(ws.to_string());
        }
        if let Some(app) = app_filter {
            conds.push("s.app_id = ?");
            binds.push(app.to_string());
        }
        sql.push_str(" WHERE ");
        sql.push_str(&conds.join(" AND "));
        sql.push_str(" GROUP BY s.id ORDER BY s.updated_at DESC");
        // LIMIT/OFFSET bound as params. SQLite needs a LIMIT to honour an OFFSET,
        // so an unbounded page (limit None) uses LIMIT -1 (all rows).
        match limit {
            Some(n) => binds.push(n.to_string()),
            None => binds.push("-1".to_string()),
        }
        binds.push(offset.to_string());
        sql.push_str(" LIMIT ? OFFSET ?");

        let mut stmt = conn.prepare(&sql)?;
        stmt.query_map(rusqlite::params_from_iter(binds.iter()), row_to_meta)?
            .map(|r| r.map_err(StoreError::from))
            .collect()
    }

    /// Set or clear the archived flag on a session.
    pub fn set_archived(&self, id: &str, archived: bool) -> Result<(), StoreError> {
        let conn = self.conn.lock().unwrap();
        let n = conn.execute(
            "UPDATE sessions SET archived = ?1 WHERE id = ?2",
            params![archived as i64, id],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound(id.to_string()));
        }
        Ok(())
    }

    /// Set or clear the session summary text.
    pub fn set_summary(&self, id: &str, summary: Option<&str>) -> Result<(), StoreError> {
        let conn = self.conn.lock().unwrap();
        let n = conn.execute(
            "UPDATE sessions SET summary = ?1 WHERE id = ?2",
            params![summary, id],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound(id.to_string()));
        }
        Ok(())
    }

    pub fn last_session_id(&self, workspace_filter: Option<&str>) -> Option<String> {
        let conn = self.conn.lock().unwrap();
        if let Some(ws) = workspace_filter {
            conn.query_row(
                "SELECT id FROM sessions WHERE workspace = ?1 ORDER BY updated_at DESC LIMIT 1",
                params![ws],
                |r| r.get::<_, String>(0),
            )
            .ok()
        } else {
            conn.query_row(
                "SELECT id FROM sessions ORDER BY updated_at DESC LIMIT 1",
                [],
                |r| r.get::<_, String>(0),
            )
            .ok()
        }
    }

    /// Find a session ID by exact match or unique prefix. Returns error if ambiguous.
    pub fn find_by_prefix(&self, prefix: &str) -> Result<String, StoreError> {
        let conn = self.conn.lock().unwrap();
        let pattern = format!("{}%", prefix);
        let mut stmt =
            conn.prepare("SELECT id FROM sessions WHERE id LIKE ?1 ORDER BY updated_at DESC")?;
        let ids: Vec<String> = stmt
            .query_map(params![pattern], |r| r.get::<_, String>(0))?
            .filter_map(|r| r.ok())
            .collect();

        match ids.len() {
            0 => Err(StoreError::NotFound(prefix.to_string())),
            1 => Ok(ids.into_iter().next().unwrap()),
            _ => {
                if let Some(exact) = ids.iter().find(|id| id.as_str() == prefix) {
                    Ok(exact.clone())
                } else {
                    Err(StoreError::AmbiguousPrefix(prefix.to_string()))
                }
            }
        }
    }

    pub fn clear(&self, workspace_filter: Option<&str>) -> Result<usize, StoreError> {
        let conn = self.conn.lock().unwrap();
        let n = if let Some(ws) = workspace_filter {
            conn.execute("DELETE FROM sessions WHERE workspace = ?1", params![ws])?
        } else {
            conn.execute("DELETE FROM sessions", [])?
        };
        Ok(n)
    }
}

fn row_to_meta(r: &rusqlite::Row<'_>) -> rusqlite::Result<SessionMeta> {
    Ok(SessionMeta {
        id: r.get(0)?,
        title: r.get(1)?,
        workspace: r.get(2)?,
        created_at: r.get::<_, i64>(3)? as u64,
        updated_at: r.get::<_, i64>(4)? as u64,
        message_count: r.get::<_, i64>(5)? as usize,
        app_id: r.get::<_, Option<String>>(6)?,
        archived: r.get::<_, i64>(7)? != 0,
    })
}

fn role_str(role: &ChatRole) -> &'static str {
    match role {
        ChatRole::User => "user",
        ChatRole::Assistant => "assistant",
        ChatRole::System => "system",
        ChatRole::Tool => "tool",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn temp_store() -> (Store, TempDir) {
        let dir = TempDir::new().unwrap();
        let store = Store::open_at(&dir.path().join("test.db")).unwrap();
        (store, dir)
    }

    fn make_session(workspace: &str) -> Session {
        Session::new("test session", workspace)
    }

    /// Names in the folder that start with `start`.
    fn files(dir: &TempDir, start: &str) -> Vec<String> {
        let names = std::fs::read_dir(dir.path()).unwrap();
        names
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.starts_with(start))
            .collect()
    }

    #[test]
    fn a_chat_is_added_to_renamed_read_and_trashed_without_loss() {
        let (store, _dir) = temp_store();
        let s = Session::new("", "default");
        store.save_session(&s).unwrap();
        store.append(&s.id, &ChatMessage::user("hi"), None).unwrap();
        store.set_title(&s.id, "Mine").unwrap();
        store.save_session(&s).unwrap();
        assert_eq!(
            store
                .append(&s.id, &ChatMessage::assistant("yo"), None)
                .unwrap(),
            1
        );
        assert_eq!(store.chat_info(&s.id).unwrap().title, "Mine");
        store
            .conn
            .lock()
            .unwrap()
            .execute("UPDATE messages SET content = '{' WHERE position = 0", [])
            .unwrap();
        let (page, more) = store.read_chat(&s.id, None, 1).unwrap();
        assert!(more && page[0].text == "yo");
        let (older, more) = store.read_chat(&s.id, Some(page[0].id), 9).unwrap();
        assert!(!more && older[0].broken);
        store.delete_after(&s.id, 0).unwrap();
        assert_eq!(store.rows(&s.id).unwrap().len(), 1);

        store.trash_chat(&s.id).unwrap();
        assert!(store.append(&s.id, &ChatMessage::user("x"), None).is_err());
        assert_eq!(store.list_chats(false, None, 0, 9).unwrap().1, 0);
        store.restore_chat(&s.id).unwrap();
        assert_eq!(store.list_chats(false, Some("min"), 0, 9).unwrap().1, 1);
        assert_eq!(store.list_chats(false, Some("other"), 0, 9).unwrap().1, 0);
    }

    /// A database as version 5 left it, with one chat.
    fn version_5(path: &Path) {
        let mut conn = Connection::open(path).unwrap();
        migrations().to_version(&mut conn, 5).unwrap();
        conn.execute(
            "INSERT INTO sessions (id, title, created_at, updated_at) VALUES ('a', 'Old chat', 1, 1)",
            [],
        )
        .unwrap();
    }

    #[test]
    fn an_update_makes_a_copy_first_and_keeps_the_chats() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("zanto.db");
        version_5(&path);
        let conn = open_database(&path).unwrap();
        let read = |c: &Connection| -> (i32, i32, String) {
            c.query_row(
                "SELECT (SELECT * FROM pragma_user_version), (SELECT * FROM pragma_application_id), title FROM sessions",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap()
        };
        assert_eq!(read(&conn), (VERSION, APPLICATION_ID, "Old chat".into()));
        let copies = files(&dir, "before-update-");
        assert_eq!(copies.len(), 1);
        let copy = Connection::open(dir.path().join(&copies[0])).unwrap();
        assert_eq!(read(&copy), (5, 0, "Old chat".into()));
        // Opening it again changes nothing.
        drop(conn);
        open_database(&path).unwrap();
        assert_eq!(files(&dir, "before-update-").len(), 1);
    }

    #[test]
    fn old_chats_get_their_flags_and_their_maker() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("zanto.db");
        let mut conn = Connection::open(&path).unwrap();
        migrations().to_version(&mut conn, 6).unwrap();
        conn.execute_batch(
            "INSERT INTO sessions (id, workspace, app_id, created_at, updated_at) VALUES
               ('app', 'default', NULL, 1, 1), ('money', 'default', 'finance', 1, 1), ('cli', '/some/folder', NULL, 1, 1);",
        )
        .unwrap();
        // As beta.3 wrote it.
        conn.execute(
            "INSERT INTO messages (session_id, position, role, content) VALUES ('app', 0, 'user', ?1)",
            [r#"{"role":"User","content":[{"Text":"hi"}],"options":null}"#],
        )
        .unwrap();
        drop(conn);
        let store = Store::open_at(&path).unwrap();
        let row = |id: &str| -> (bool, String) {
            let sql = "SELECT saw_finance, made_by FROM sessions WHERE id = ?1";
            let conn = store.conn.lock().unwrap();
            conn.query_row(sql, [id], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
        };
        assert_eq!(row("app"), (false, "app".into()));
        assert_eq!(row("money"), (true, "app".into()));
        assert_eq!(row("cli"), (false, "cli".into()));
        let old = store.load_session("app").unwrap();
        assert_eq!(old.messages[0].content.first_text(), Some("hi"));

        // New ones as well, and a flag is never taken back.
        let new = Session::new("", "/some/folder");
        store.save_session(&new).unwrap();
        assert_eq!(row(&new.id).1, "cli");
        let flags = store.flags(&new.id).unwrap();
        assert!(!flags.finance() && !flags.outside());
        flags.set_outside();
        store.save_flags(&new.id, &flags).unwrap();
        store.save_flags(&new.id, &ChatFlags::default()).unwrap();
        assert!(store.flags(&new.id).unwrap().outside());
        assert!(store.save_flags("gone", &flags).is_err());
    }

    #[test]
    fn a_new_database_needs_no_copy() {
        let dir = TempDir::new().unwrap();
        open_database(&dir.path().join("new/zanto.db")).unwrap();
        assert_eq!(migrations().validate(), Ok(()));
        assert!(files(&dir, "before").is_empty());
    }

    #[test]
    fn the_chats_of_the_app_show_after_the_update_and_those_of_the_command_line_dont() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("zanto.db");
        version_5(&path);
        let old = Connection::open(&path).unwrap();
        old.execute_batch(
            "UPDATE sessions SET workspace = 'default';
             INSERT INTO sessions (id, title, workspace, created_at, updated_at) VALUES ('b', 'x', '/p', 1, 1);",
        )
        .unwrap();
        old.execute(
            "INSERT INTO messages (session_id, position, role, content) VALUES ('a', 0, 'user', ?1)",
            params![serde_json::to_string(&ChatMessage::user("hello")).unwrap()],
        )
        .unwrap();
        drop(old);
        let store = Store::open_at(&path).unwrap();
        let (chats, total) = store.list_chats(false, None, 0, 9).unwrap();
        assert_eq!((total, chats[0].title.as_str()), (1, "Old chat"));
        assert_eq!(store.read_chat("a", None, 9).unwrap().0[0].text, "hello");
    }

    #[test]
    fn without_a_copy_there_is_no_update() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("zanto.db");
        version_5(&path);
        // A folder with the name of the copy: it can't be written.
        let part = dir.path().join("before-update.part");
        std::fs::create_dir(&part).unwrap();
        assert!(open_database(&path).is_err());
        let version = |c: &Connection| -> i32 {
            c.pragma_query_value(None, "user_version", |r| r.get(0))
                .unwrap()
        };
        assert_eq!(version(&Connection::open(&path).unwrap()), 5);
        assert!(files(&dir, "before-update-").is_empty());

        // Half a copy, left by a try that was stopped, is no copy.
        std::fs::remove_dir(&part).unwrap();
        std::fs::write(&part, "half").unwrap();
        open_database(&path).unwrap();
        let copies = files(&dir, "before-update");
        assert_eq!(copies.len(), 1);
        let copy = Connection::open(dir.path().join(&copies[0])).unwrap();
        assert_eq!(version(&copy), 5);
    }

    #[test]
    fn a_failed_update_leaves_no_copy() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("zanto.db");
        version_5(&path);
        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "user_version", 4).unwrap();
        drop(conn);
        // Step 5 adds a column that exists already.
        assert!(open_database(&path).is_err());
        assert!(files(&dir, "before-update").is_empty());
    }

    #[test]
    fn two_programs_can_start_at_the_same_time() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("zanto.db");
        version_5(&path);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| open_database(&path).unwrap());
            }
        });
        assert_eq!(files(&dir, "before-update-").len(), 1);
    }

    #[test]
    fn a_file_that_cant_be_used_is_left_as_it_is() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("zanto.db");
        let wal = dir.path().join("zanto.db-wal");
        let refused = |what: &str| {
            let read = || (std::fs::read(&path).unwrap(), std::fs::read(&wal).ok());
            let before = read();
            let error = open_database(&path).expect_err(what);
            assert!(read() == before, "{what}");
            error
        };

        std::fs::write(&path, "just some text, long enough to be no header at all").unwrap();
        assert!(matches!(refused("text"), OpenError::Damaged(_)));

        std::fs::write(&path, "").unwrap();
        std::fs::write(&wal, "all that was entered").unwrap();
        assert!(matches!(refused("empty"), OpenError::Damaged(_)));
        std::fs::remove_file(&wal).unwrap();

        // Saved by a newer zanto that crashed: the last changes are in the `-wal`.
        let conn = open_database(&path).unwrap();
        conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
            .unwrap();
        conn.pragma_update(None, "user_version", VERSION + 1)
            .unwrap();
        drop(conn);
        assert!(wal.exists());
        assert_eq!(refused("newer"), OpenError::Newer);

        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "user_version", VERSION).unwrap();
        conn.pragma_update(None, "application_id", 7).unwrap();
        conn.pragma_update(None, "journal_mode", "DELETE").unwrap();
        drop(conn);
        assert!(matches!(refused("another program"), OpenError::Damaged(_)));

        let conn = Connection::open(&path).unwrap();
        conn.pragma_update(None, "application_id", APPLICATION_ID)
            .unwrap();
        conn.execute_batch(
            "CREATE TABLE t(x);
             WITH n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5000)
             INSERT INTO t SELECT i FROM n;",
        )
        .unwrap();
        drop(conn);
        let whole = std::fs::read(&path).unwrap();
        // Cut off, as after a full disk.
        std::fs::write(&path, &whole[..whole.len() / 2]).unwrap();
        assert!(matches!(refused("cut off"), OpenError::Damaged(_)));
        // One bad page near the end: only the check notices.
        let mut bad = whole.clone();
        let page = whole.len() - 4096;
        bad[page..].fill(0xFF);
        std::fs::write(&path, &bad).unwrap();
        assert!(matches!(refused("bad page"), OpenError::Damaged(_)));

        std::fs::remove_file(&path).unwrap();
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE songs(x);").unwrap();
        drop(conn);
        assert!(matches!(refused("without a mark"), OpenError::Damaged(_)));
        assert!(files(&dir, "before").is_empty());
    }

    #[test]
    fn data_from_before_the_mark_is_accepted() {
        // Finance alone made this file: it never had the tables of the chats.
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("zanto.db");
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE data_stores(x); CREATE TABLE fin_accounts(x);")
            .unwrap();
        drop(conn);
        open_database(&path).unwrap();
        assert_eq!(files(&dir, "before-update-").len(), 1);
    }

    #[test]
    fn only_a_broken_file_is_called_damaged() {
        use rusqlite::ffi;
        let state =
            |code| OpenError::from(rusqlite::Error::SqliteFailure(ffi::Error::new(code), None));
        for code in [
            ffi::SQLITE_BUSY,
            ffi::SQLITE_LOCKED,
            ffi::SQLITE_READONLY,
            ffi::SQLITE_CANTOPEN,
            ffi::SQLITE_PERM,
            ffi::SQLITE_IOERR,
        ] {
            assert!(matches!(state(code), OpenError::Locked(_)), "{code}");
        }
        for code in [ffi::SQLITE_CORRUPT, ffi::SQLITE_NOTADB] {
            assert!(matches!(state(code), OpenError::Damaged(_)), "{code}");
        }
        assert_eq!(state(ffi::SQLITE_FULL), OpenError::NoSpace);
        let full = std::io::Error::from(std::io::ErrorKind::StorageFull);
        assert_eq!(OpenError::from(full), OpenError::NoSpace);

        let dir = TempDir::new().unwrap();
        let path = dir.path().join("zanto.db");
        open_database(&path).unwrap();
        let mut rights = std::fs::metadata(&path).unwrap().permissions();
        rights.set_readonly(true);
        std::fs::set_permissions(&path, rights).unwrap();
        assert!(matches!(open_database(&path), Err(OpenError::Locked(_))));
        // A folder in place of the file.
        let folder = dir.path().join("folder.db");
        std::fs::create_dir(&folder).unwrap();
        assert!(matches!(open_database(&folder), Err(OpenError::Locked(_))));
    }

    #[test]
    fn save_and_load_roundtrip() {
        let (store, _dir) = temp_store();
        let mut s = make_session("/ws/a");
        s.title = "my title".to_string();
        store.save_session(&s).unwrap();
        let loaded = store.load_session(&s.id).unwrap();
        assert_eq!(loaded.id, s.id);
        assert_eq!(loaded.title, "my title");
        assert_eq!(loaded.workspace, "/ws/a");
        assert!(loaded.messages.is_empty());
    }

    #[test]
    fn append_and_load_messages() {
        let (store, _dir) = temp_store();
        let s = make_session("/ws/a");
        store.save_session(&s).unwrap();
        let m0 = ChatMessage::user("hello");
        let m1 = ChatMessage::assistant("hi there");
        store.append(&s.id, &m0, None).unwrap();
        store.append(&s.id, &m1, None).unwrap();
        let loaded = store.load_session(&s.id).unwrap();
        assert_eq!(loaded.messages.len(), 2);
        assert_eq!(loaded.messages[0].content.first_text().unwrap(), "hello");
        assert_eq!(loaded.messages[1].content.first_text().unwrap(), "hi there");
    }

    #[test]
    fn last_session_id_returns_most_recent() {
        let (store, _dir) = temp_store();
        let mut s1 = make_session("/ws");
        let mut s2 = make_session("/ws");
        s1.updated_at = 100;
        s2.updated_at = 200;
        store.save_session(&s1).unwrap();
        store.save_session(&s2).unwrap();
        assert_eq!(store.last_session_id(None).unwrap(), s2.id);
    }

    #[test]
    fn find_by_prefix_exact() {
        let (store, _dir) = temp_store();
        let s = make_session("/ws");
        store.save_session(&s).unwrap();
        assert_eq!(store.find_by_prefix(&s.id).unwrap(), s.id);
    }

    #[test]
    fn find_by_prefix_partial() {
        let (store, _dir) = temp_store();
        let s = make_session("/ws");
        store.save_session(&s).unwrap();
        let prefix = &s.id[..10];
        assert_eq!(store.find_by_prefix(prefix).unwrap(), s.id);
    }

    #[test]
    fn find_by_prefix_ambiguous() {
        let (store, _dir) = temp_store();
        // Force two sessions with the same timestamp prefix by saving both
        // before any time can elapse. IDs share the same timestamp portion.
        let s1 = make_session("/ws");
        let s2 = make_session("/ws");
        store.save_session(&s1).unwrap();
        store.save_session(&s2).unwrap();
        // Both start with the date portion (15 chars). If UUIDs differ, an
        // 8-char prefix of s1 might not be shared — only test ambiguity if
        // the first 8 chars actually match both IDs.
        let prefix8 = &s1.id[..8];
        let both_match = s2.id.starts_with(prefix8);
        if both_match {
            assert!(matches!(
                store.find_by_prefix(prefix8),
                Err(StoreError::AmbiguousPrefix(_))
            ));
        }
        // If they don't share the prefix, the test is vacuously satisfied —
        // UUID randomness makes forced collision impractical without seeding.
    }

    #[test]
    fn list_sessions_workspace_filter() {
        let (store, _dir) = temp_store();
        let s_a = make_session("/ws/a");
        let s_b = make_session("/ws/b");
        store.save_session(&s_a).unwrap();
        store.save_session(&s_b).unwrap();
        let list = store.list_sessions(Some("/ws/a"), None).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, s_a.id);
    }

    #[test]
    fn delete_cascades_messages() {
        let (store, _dir) = temp_store();
        let s = make_session("/ws");
        store.save_session(&s).unwrap();
        store.append(&s.id, &ChatMessage::user("hi"), None).unwrap();
        store.delete_session(&s.id).unwrap();
        assert!(matches!(
            store.load_session(&s.id),
            Err(StoreError::NotFound(_))
        ));
    }

    #[test]
    fn archived_round_trip() {
        let (store, _dir) = temp_store();
        let s = make_session("/ws");
        store.save_session(&s).unwrap();
        assert!(!store.load_session(&s.id).unwrap().archived);
        store.set_archived(&s.id, true).unwrap();
        assert!(store.load_session(&s.id).unwrap().archived);
        store.set_archived(&s.id, false).unwrap();
        assert!(!store.load_session(&s.id).unwrap().archived);
    }

    #[test]
    fn summary_persist_and_load() {
        let (store, _dir) = temp_store();
        let s = make_session("/ws");
        store.save_session(&s).unwrap();
        assert!(store.load_session(&s.id).unwrap().summary.is_none());
        store.set_summary(&s.id, Some("a recap")).unwrap();
        assert_eq!(
            store.load_session(&s.id).unwrap().summary.as_deref(),
            Some("a recap")
        );
        store.set_summary(&s.id, None).unwrap();
        assert!(store.load_session(&s.id).unwrap().summary.is_none());
    }

    #[test]
    fn message_metadata_round_trip() {
        let (store, _dir) = temp_store();
        let s = make_session("/ws");
        store.save_session(&s).unwrap();
        let meta = serde_json::json!({ "kind": "artifact", "n": 7 });
        store.append(&s.id, &ChatMessage::user("hi"), None).unwrap();
        store
            .append(&s.id, &ChatMessage::assistant("yo"), Some(&meta))
            .unwrap();
        let loaded = store.load_message_meta(&s.id).unwrap();
        assert_eq!(loaded.len(), 2);
        assert!(loaded[0].is_none());
        assert_eq!(loaded[1].as_ref().unwrap(), &meta);
    }

    #[test]
    fn list_sessions_excludes_archived() {
        let (store, _dir) = temp_store();
        let active = make_session("/ws");
        let archived = make_session("/ws");
        store.save_session(&active).unwrap();
        store.save_session(&archived).unwrap();
        store.set_archived(&archived.id, true).unwrap();
        let list = store.list_sessions(Some("/ws"), None).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, active.id);
        assert!(!list[0].archived);
        let arch = store.list_sessions_archived(Some("/ws"), None).unwrap();
        assert_eq!(arch.len(), 1);
        assert_eq!(arch[0].id, archived.id);
        assert!(arch[0].archived);
    }

    #[test]
    fn list_sessions_page_windows_newest_first() {
        let (store, _dir) = temp_store();
        // Insert 25 sessions with strictly increasing updated_at so order is
        // deterministic (newest-first = highest updated_at first).
        let mut ids = Vec::new();
        for i in 0..25u64 {
            let mut s = make_session("/ws");
            s.updated_at = 1000 + i;
            store.save_session(&s).unwrap();
            ids.push(s.id);
        }
        // ids[24] is newest. Page through in chunks of 10.
        let page_size = 10;
        let p0 = store
            .list_sessions_page(Some("/ws"), None, false, 0, page_size)
            .unwrap();
        assert_eq!(p0.len(), 10);
        assert_eq!(p0[0].id, ids[24]); // newest first
        assert_eq!(p0[9].id, ids[15]);
        let p1 = store
            .list_sessions_page(Some("/ws"), None, false, 10, page_size)
            .unwrap();
        assert_eq!(p1.len(), 10);
        assert_eq!(p1[0].id, ids[14]);
        assert_eq!(p1[9].id, ids[5]);
        let p2 = store
            .list_sessions_page(Some("/ws"), None, false, 20, page_size)
            .unwrap();
        assert_eq!(p2.len(), 5); // remainder
        assert_eq!(p2[0].id, ids[4]);
        assert_eq!(p2[4].id, ids[0]);
        // Offset past the end yields empty.
        assert!(
            store
                .list_sessions_page(Some("/ws"), None, false, 100, page_size)
                .unwrap()
                .is_empty()
        );
        // Unpaginated list still returns all rows.
        assert_eq!(store.list_sessions(Some("/ws"), None).unwrap().len(), 25);
    }
}
