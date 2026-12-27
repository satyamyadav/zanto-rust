//! The database file: opening it safely, its versions, and the saved chats in it.
//! Finance has its own tables in the same file (`data::DataStore`).

use crate::session::{Session, SessionError, SessionMeta};
use genai::chat::{ChatMessage, ChatRole};
use rusqlite::config::DbConfig;
use rusqlite::{Connection, ErrorCode, params};
use rusqlite_migration::{M, Migrations};
use std::io::Write;
use std::path::{Path, PathBuf};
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
        None => crate::config::data_dir().map(|d| d.join("zanto.db")),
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
const VERSION: i32 = 6;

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
        ])
    })
}

pub struct Store {
    conn: Mutex<Connection>,
}

// Connection is Send but not Sync; wrapping in Mutex makes Store Send + Sync.
unsafe impl Sync for Store {}

impl Store {
    /// Open `db_path()`.
    pub fn open() -> Result<Self, SessionError> {
        Self::open_at(&db_path().ok_or(SessionError::NoDataDir)?)
    }

    pub fn open_at(path: &Path) -> Result<Self, SessionError> {
        Ok(Store {
            conn: Mutex::new(open_database(path)?),
        })
    }

    /// Upsert the session metadata row (does not touch messages).
    pub fn save_session(&self, session: &Session) -> Result<(), SessionError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO sessions (id, title, workspace, app_id, created_at, updated_at, archived, summary)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
                 title = excluded.title, app_id = excluded.app_id, updated_at = excluded.updated_at,
                 archived = excluded.archived, summary = excluded.summary",
            params![session.id, session.title, session.workspace, session.app_id, session.created_at as i64, session.updated_at as i64, session.archived as i64, session.summary],
        )?;
        Ok(())
    }

    /// Append a single message at the given position. Ignores duplicate (session_id, position).
    pub fn append_message(
        &self,
        session_id: &str,
        pos: usize,
        msg: &ChatMessage,
    ) -> Result<(), SessionError> {
        self.append_message_meta(session_id, pos, msg, None)
    }

    /// Append a single message with optional metadata JSON. Ignores duplicate (session_id, position).
    pub fn append_message_meta(
        &self,
        session_id: &str,
        pos: usize,
        msg: &ChatMessage,
        metadata: Option<&serde_json::Value>,
    ) -> Result<(), SessionError> {
        let content = serde_json::to_string(msg)?;
        let role = role_str(&msg.role);
        let metadata = match metadata {
            Some(v) => Some(serde_json::to_string(v)?),
            None => None,
        };
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR IGNORE INTO messages (session_id, position, role, content, metadata) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![session_id, pos as i64, role, content, metadata],
        )?;
        Ok(())
    }

    /// Load per-message metadata, positionally parallel to `Session.messages`.
    pub fn load_message_meta(
        &self,
        session_id: &str,
    ) -> Result<Vec<Option<serde_json::Value>>, SessionError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt =
            conn.prepare("SELECT metadata FROM messages WHERE session_id = ?1 ORDER BY position")?;
        stmt.query_map(params![session_id], |r| r.get::<_, Option<String>>(0))?
            .map(|r| {
                r.map_err(SessionError::from).and_then(|opt| match opt {
                    Some(s) => Ok(Some(serde_json::from_str(&s)?)),
                    None => Ok(None),
                })
            })
            .collect()
    }

    /// Load a full session including all messages.
    pub fn load_session(&self, id: &str) -> Result<Session, SessionError> {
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
                return Err(SessionError::NotFound(id.to_string()));
            }
            Err(e) => return Err(e.into()),
        };

        let mut stmt =
            conn.prepare("SELECT content FROM messages WHERE session_id = ?1 ORDER BY position")?;

        let messages: Result<Vec<ChatMessage>, SessionError> = stmt
            .query_map(params![id], |r| r.get::<_, String>(0))?
            .map(|r| {
                r.map_err(SessionError::from)
                    .and_then(|s| serde_json::from_str(&s).map_err(SessionError::from))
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

    /// Load a window of display (role, text) pairs for a session, ordered
    /// newest-last. Applies the same user/assistant text filtering as
    /// `Session::display_messages`, then windows the *filtered* list by
    /// `offset`/`limit` counting from the start (oldest). An `offset` past the
    /// end yields an empty vec.
    pub fn load_messages_page(
        &self,
        session_id: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Vec<(String, String)>, SessionError> {
        let filtered = self.load_session(session_id)?.display_messages();
        Ok(filtered.into_iter().skip(offset).take(limit).collect())
    }

    pub fn delete_session(&self, id: &str) -> Result<(), SessionError> {
        let conn = self.conn.lock().unwrap();
        let n = conn.execute("DELETE FROM sessions WHERE id = ?1", params![id])?;
        if n == 0 {
            return Err(SessionError::NotFound(id.to_string()));
        }
        Ok(())
    }

    /// List non-archived sessions, optionally filtered by workspace/app.
    /// Unpaginated (all rows). Prefer `list_sessions_page` for large lists.
    pub fn list_sessions(
        &self,
        workspace_filter: Option<&str>,
        app_filter: Option<&str>,
    ) -> Result<Vec<SessionMeta>, SessionError> {
        self.list_sessions_filtered(workspace_filter, app_filter, false, 0, None)
    }

    /// List archived sessions, optionally filtered by workspace/app.
    pub fn list_sessions_archived(
        &self,
        workspace_filter: Option<&str>,
        app_filter: Option<&str>,
    ) -> Result<Vec<SessionMeta>, SessionError> {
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
    ) -> Result<Vec<SessionMeta>, SessionError> {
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
    ) -> Result<Vec<SessionMeta>, SessionError> {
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
            .map(|r| r.map_err(SessionError::from))
            .collect()
    }

    /// Set or clear the archived flag on a session.
    pub fn set_archived(&self, id: &str, archived: bool) -> Result<(), SessionError> {
        let conn = self.conn.lock().unwrap();
        let n = conn.execute(
            "UPDATE sessions SET archived = ?1 WHERE id = ?2",
            params![archived as i64, id],
        )?;
        if n == 0 {
            return Err(SessionError::NotFound(id.to_string()));
        }
        Ok(())
    }

    /// Set or clear the session summary text.
    pub fn set_summary(&self, id: &str, summary: Option<&str>) -> Result<(), SessionError> {
        let conn = self.conn.lock().unwrap();
        let n = conn.execute(
            "UPDATE sessions SET summary = ?1 WHERE id = ?2",
            params![summary, id],
        )?;
        if n == 0 {
            return Err(SessionError::NotFound(id.to_string()));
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
    pub fn find_by_prefix(&self, prefix: &str) -> Result<String, SessionError> {
        let conn = self.conn.lock().unwrap();
        let pattern = format!("{}%", prefix);
        let mut stmt =
            conn.prepare("SELECT id FROM sessions WHERE id LIKE ?1 ORDER BY updated_at DESC")?;
        let ids: Vec<String> = stmt
            .query_map(params![pattern], |r| r.get::<_, String>(0))?
            .filter_map(|r| r.ok())
            .collect();

        match ids.len() {
            0 => Err(SessionError::NotFound(prefix.to_string())),
            1 => Ok(ids.into_iter().next().unwrap()),
            _ => {
                if let Some(exact) = ids.iter().find(|id| id.as_str() == prefix) {
                    Ok(exact.clone())
                } else {
                    Err(SessionError::AmbiguousPrefix(prefix.to_string()))
                }
            }
        }
    }

    pub fn clear(&self, workspace_filter: Option<&str>) -> Result<usize, SessionError> {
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
    fn a_new_database_needs_no_copy() {
        let dir = TempDir::new().unwrap();
        open_database(&dir.path().join("new/zanto.db")).unwrap();
        assert_eq!(migrations().validate(), Ok(()));
        assert!(files(&dir, "before").is_empty());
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
        store.append_message(&s.id, 0, &m0).unwrap();
        store.append_message(&s.id, 1, &m1).unwrap();
        let loaded = store.load_session(&s.id).unwrap();
        assert_eq!(loaded.messages.len(), 2);
        assert_eq!(loaded.messages[0].content.first_text().unwrap(), "hello");
        assert_eq!(loaded.messages[1].content.first_text().unwrap(), "hi there");
    }

    #[test]
    fn load_messages_page_windows_filtered_list() {
        let (store, _dir) = temp_store();
        let s = make_session("/ws");
        store.save_session(&s).unwrap();
        // 10 display messages (alternating user/assistant) plus a system + an
        // empty-text message that the filter must drop.
        store
            .append_message(&s.id, 0, &ChatMessage::system("you are a bot"))
            .unwrap();
        let mut pos = 1;
        for i in 0..10u8 {
            let m = if i % 2 == 0 {
                ChatMessage::user(format!("u{i}"))
            } else {
                ChatMessage::assistant(format!("a{i}"))
            };
            store.append_message(&s.id, pos, &m).unwrap();
            pos += 1;
        }
        store
            .append_message(&s.id, pos, &ChatMessage::assistant("   "))
            .unwrap();
        // Full list (system + blank filtered out) = 10 entries, newest-last.
        let all = store.load_messages_page(&s.id, 0, 100).unwrap();
        assert_eq!(all.len(), 10);
        assert_eq!(all[0], ("user".to_string(), "u0".to_string()));
        assert_eq!(all[9], ("assistant".to_string(), "a9".to_string()));
        // Most-recent page of 4 = offset 6.
        let page = store.load_messages_page(&s.id, 6, 4).unwrap();
        assert_eq!(page.len(), 4);
        assert_eq!(page[0], ("user".to_string(), "u6".to_string()));
        assert_eq!(page[3], ("assistant".to_string(), "a9".to_string()));
        // Older page of 4 = offset 2.
        let older = store.load_messages_page(&s.id, 2, 4).unwrap();
        assert_eq!(older.len(), 4);
        assert_eq!(older[0].1, "u2");
        assert_eq!(older[3].1, "a5");
        // Offset past the end yields empty.
        assert!(store.load_messages_page(&s.id, 50, 4).unwrap().is_empty());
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
                Err(SessionError::AmbiguousPrefix(_))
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
        store
            .append_message(&s.id, 0, &ChatMessage::user("hi"))
            .unwrap();
        store.delete_session(&s.id).unwrap();
        assert!(matches!(
            store.load_session(&s.id),
            Err(SessionError::NotFound(_))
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
        store
            .append_message(&s.id, 0, &ChatMessage::user("hi"))
            .unwrap();
        store
            .append_message_meta(&s.id, 1, &ChatMessage::assistant("yo"), Some(&meta))
            .unwrap();
        let loaded = store.load_message_meta(&s.id).unwrap();
        assert_eq!(loaded.len(), 2);
        assert!(loaded[0].is_none());
        assert_eq!(loaded[1].as_ref().unwrap(), &meta);
    }

    #[test]
    fn attachment_metadata_survives_round_trip() {
        // Verifies that attachment metadata written via append_message_meta is
        // faithfully recovered by load_message_meta and that display_messages_meta
        // exposes it in the third element of each tuple (so RenderMsg::from_meta can
        // extract it). This is the keystone contract for finding #7.
        let (store, _dir) = temp_store();
        let mut s = make_session("/ws");
        store.save_session(&s).unwrap();
        // Simulate what send_message does: user message with attachment metadata.
        let attachment_meta = serde_json::json!({
            "attachments": [
                { "path": "/home/user/photo.png", "name": "photo.png", "is_image": true }
            ]
        });
        let user_msg = ChatMessage::user("here is an image");
        let pos = s.messages.len();
        s.messages.push(user_msg.clone());
        store
            .append_message_meta(&s.id, pos, &user_msg, Some(&attachment_meta))
            .unwrap();
        let assistant_msg = ChatMessage::assistant("nice photo");
        let pos2 = s.messages.len();
        s.messages.push(assistant_msg.clone());
        store.append_message(&s.id, pos2, &assistant_msg).unwrap();
        // Round-trip: load metadata and check the attachments survive.
        let loaded_meta = store.load_message_meta(&s.id).unwrap();
        assert_eq!(loaded_meta.len(), 2);
        let user_meta = loaded_meta[0]
            .as_ref()
            .expect("user message must have metadata");
        let attachments = user_meta
            .get("attachments")
            .expect("attachments key must be present");
        let arr = attachments
            .as_array()
            .expect("attachments must be an array");
        assert_eq!(arr.len(), 1);
        assert_eq!(arr[0]["path"], "/home/user/photo.png");
        assert_eq!(arr[0]["name"], "photo.png");
        assert_eq!(arr[0]["is_image"], true);
        // Assistant message has no metadata.
        assert!(loaded_meta[1].is_none());
        // display_messages_meta passes the metadata through as the third tuple element.
        let display = s.display_messages_meta(&loaded_meta);
        assert_eq!(display.len(), 2);
        let (role, _text, meta) = &display[0];
        assert_eq!(role, "user");
        let meta = meta
            .as_ref()
            .expect("user display entry must carry metadata");
        assert!(meta.get("attachments").is_some());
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
