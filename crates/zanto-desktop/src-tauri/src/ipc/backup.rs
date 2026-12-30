//! Copies of the data: the ones zanto makes itself, backup, restore and delete.
//!
//! A restore and a delete are only prepared while zanto runs. They are done at the next
//! start, before anything opens the database (`finish_restore`, `finish_delete`).

use super::base::{plain, Base};
use super::{changed, Area};
use crate::apps::finance;
use serde::Serialize;
use serde_json::{json, Value};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use tauri::{AppHandle, Runtime, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use zanto_core::context::validate_skill_name;
use zanto_core::keys;
use zanto_core::models::Provider;
use zanto_core::rusqlite::{self, params, Connection};
use zanto_core::settings::{FileState, Settings};
use zanto_core::store::{file_time, free_path, open_checked, take_turn, OpenError};
use zanto_core::time::{format_ts_display, unix_now};

/// Names of the copies zanto makes next to the database.
const COPIES: [&str; 5] = [
    "before-update-",
    "before-restore-",
    "before-delete-",
    OLD_FINANCE,
    DAMAGED,
];
/// Finance data of beta.3, which this version can't read.
pub const OLD_FINANCE: &str = "zanto-before-finance-v2";
const DAMAGED: &str = "zanto-damaged-";

/// What the user chose, already checked. A new choice replaces it.
const CHECKED: &str = "restore-check.db";
/// The next start puts this in the place of the database.
const PENDING: &str = "restore-pending.db";
/// The next start deletes everything. Holds `ALL` if the copies go too.
const DELETE: &str = "delete-pending";
const ALL: &str = "with all copies";

#[derive(Serialize)]
pub struct Copy {
    pub name: String,
    date: String,
    bytes: u64,
}

/// The copies zanto made itself, newest first.
pub fn copies(database: &Path) -> Vec<Copy> {
    let files = database.parent().and_then(|dir| dir.read_dir().ok());
    let mut found: Vec<_> = files
        .into_iter()
        .flatten()
        .filter_map(|file| {
            let file = file.ok()?;
            let name = file.file_name().into_string().ok()?;
            if !name.ends_with(".db") || !COPIES.iter().any(|c| name.starts_with(c)) {
                return None;
            }
            let about = file.metadata().ok().filter(|m| m.is_file())?;
            let time = about.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
            Some((time, name, about.len()))
        })
        .collect();
    found.sort();
    let copy = |(time, name, bytes): (std::time::Duration, String, u64)| Copy {
        name,
        date: format_ts_display(time.as_secs()),
        bytes,
    };
    found.into_iter().rev().map(copy).collect()
}

/// The copies to offer when the data can't be opened: only those a restore accepts.
pub fn for_restore(database: &Path) -> Vec<Copy> {
    let mut found = copies(database);
    found.retain(|c| open_backup(&database.with_file_name(&c.name)).is_ok());
    found
}

// ── Files of a database ──────────────────────────────────────────────────────

/// SQLite keeps these next to a database. A `-wal` or `-journal` left behind would be
/// applied to whatever file gets the database's name.
const BESIDE: [&str; 3] = ["-wal", "-shm", "-journal"];

fn beside(database: &Path, ending: &str) -> PathBuf {
    let mut name = database.as_os_str().to_owned();
    name.push(ending);
    name.into()
}

fn unless_missing(result: std::io::Result<()>) -> std::io::Result<()> {
    match result {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// The database comes last: if a step fails, the next start still finds it.
pub fn move_database(from: &Path, to: &Path) -> std::io::Result<()> {
    for ending in BESIDE.into_iter().chain([""]) {
        unless_missing(std::fs::rename(beside(from, ending), beside(to, ending)))?;
    }
    Ok(())
}

fn remove_database(path: &Path) -> std::io::Result<()> {
    for ending in BESIDE.into_iter().chain([""]) {
        remove(&beside(path, ending))?;
    }
    Ok(())
}

/// The error names the file: the user may have locked it in the Finder.
fn remove(path: &Path) -> std::io::Result<()> {
    unless_missing(std::fs::remove_file(path)).map_err(|e| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        std::io::Error::new(e.kind(), format!("{name}: {e}"))
    })
}

/// Really on the disk. Some network drives can't promise that, which is no error.
fn to_disk(file: &Path) -> std::io::Result<()> {
    const ENOTSUP: i32 = 45;
    let synced = std::fs::File::options().write(true).open(file)?.sync_all();
    match synced {
        Err(e) if e.kind() == ErrorKind::Unsupported || e.raw_os_error() == Some(ENOTSUP) => Ok(()),
        synced => synced,
    }
}

/// Keep a damaged database under another name, which is the answer.
pub fn set_aside(database: &Path) -> std::io::Result<PathBuf> {
    let kept = free_path(&database.with_file_name(format!("{DAMAGED}{}.db", file_time())));
    move_database(database, &kept).inspect_err(|_| {
        let _ = move_database(&kept, database);
    })?;
    Ok(kept)
}

/// Close it as one file, with nothing beside it. Refused while another program has it open.
fn close(conn: Connection) -> Result<(), OpenError> {
    let mode: String = conn.query_row("PRAGMA journal_mode = DELETE", [], |r| r.get(0))?;
    if mode != "delete" {
        return Err(OpenError::Locked("it is in use".into()));
    }
    conn.close().map_err(|(_, e)| e.into())
}

fn check_whole(conn: &Connection) -> Result<(), OpenError> {
    let check: String = conn.query_row("PRAGMA integrity_check(1)", [], |r| r.get(0))?;
    match check.as_str() {
        "ok" => Ok(()),
        _ => Err(OpenError::Damaged(check)),
    }
}

// ── Making a copy ────────────────────────────────────────────────────────────

/// Save data, settings and skills as one file, checked and safely on the disk. `to` is
/// replaced. Keys are only in the keychain and never get here.
fn write_copy(
    conn: &Connection,
    folder: &Path,
    settings: Option<Settings>,
    to: &Path,
    date: &str,
) -> Result<(), OpenError> {
    remove_database(to)?;
    let write = || {
        conn.execute("VACUUM INTO ?1", [to.to_string_lossy()])?;
        let copy = Connection::open(to)?;
        copy.execute_batch(
            "DROP TABLE IF EXISTS backup_files;
             CREATE TABLE backup_files (name TEXT PRIMARY KEY, content BLOB NOT NULL);",
        )?;
        let add = |name: &str, content: &[u8]| {
            copy.execute(
                "INSERT INTO backup_files VALUES (?1, ?2)",
                params![name, content],
            )
        };
        add("date", date.as_bytes())?;
        if let Some(settings) = settings {
            let text = serde_json::to_vec(&settings.for_backup()).map_err(std::io::Error::from)?;
            add("settings.json", &text)?;
        }
        for path in skills(folder)? {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            add(&format!("skills/{name}"), &std::fs::read(&path)?)?;
        }
        check_whole(&copy)?;
        close(copy)?;
        to_disk(to)?;
        Ok(())
    };
    let written = write();
    if written.is_err() {
        let _ = remove_database(to);
    }
    written
}

/// The user's own skill files, also those that are links to a file elsewhere.
fn skills(folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    let files = match folder.join("skills").read_dir() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        files => files?,
    };
    let mut found = Vec::new();
    for file in files {
        let file = file?;
        if file.path().is_file() && is_skill(&file.file_name().to_string_lossy()) {
            found.push(file.path());
        }
    }
    Ok(found)
}

fn is_skill(file: &str) -> bool {
    file.strip_suffix(".md")
        .is_some_and(|name| validate_skill_name(name).is_ok())
}

/// The settings to save, unless their file can't be read.
fn settings_now(base: &Base) -> Option<Settings> {
    (base.settings.state() != FileState::Damaged).then(|| base.settings.get())
}

/// Keep a copy next to the database. It gets its name only when it is complete.
fn keep_copy(base: &Base, conn: &Connection, name: &str) -> Result<PathBuf, OpenError> {
    let part = base.path.with_file_name(format!("{name}.part"));
    let date = format_ts_display(unix_now());
    write_copy(conn, &base.folder, settings_now(base), &part, &date)?;
    let copy = free_path(
        &base
            .path
            .with_file_name(format!("{name}-{}.db", file_time())),
    );
    std::fs::rename(part, &copy)?;
    Ok(copy)
}

/// A second connection to the open data: it sees only finished changes.
fn data_now(base: &Base) -> Result<Connection, String> {
    base.data()?;
    if !base.path.exists() {
        return Err("The file with your data is gone.".into());
    }
    open_checked(&base.path)
        .map(|(conn, ..)| conn)
        .map_err(|e| plain(&e).1.into())
}

const BACKUP: &str = "zantobackup";

fn back_up(base: &Base, target: &Path) -> Result<(), String> {
    back_up_at(base, target, &unix_now)
}

/// The clock is read once: the file, the settings in it and those here name the same time.
fn back_up_at(base: &Base, target: &Path, clock: &dyn Fn() -> u64) -> Result<(), String> {
    let _one = base.chosen.lock().unwrap();
    // No file of zanto ends like this, so none can be replaced by mistake.
    if target.extension().is_none_or(|e| e != BACKUP) {
        return Err(format!(
            "Choose a name that ends with .{BACKUP}. Nothing was saved."
        ));
    }
    let date = format_ts_display(clock());
    let settings = settings_now(base).map(|mut s| {
        s.backup.last = Some(date.clone());
        s
    });
    // Here first: SQLite doesn't work well on every disk a backup may go to.
    let made = base.path.with_file_name("backup.part");
    write_copy(&data_now(base)?, &base.folder, settings, &made, &date)
        .map_err(|e| format!("The backup was not made. {}", plain(&e).1))?;

    // An older backup with this name stays until the new one is complete.
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    let part = target.with_file_name(format!(".{name}.part"));
    let saved = std::fs::copy(&made, &part)
        .and_then(|_| to_disk(&part))
        .and_then(|()| std::fs::rename(&part, target));
    let _ = std::fs::remove_file(made);
    saved.map_err(|e| {
        let _ = std::fs::remove_file(&part);
        let why = match e.kind() {
            ErrorKind::StorageFull => "There isn't enough room. Choose another place.".into(),
            ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => {
                "zanto isn't allowed to save there. Choose another folder.".into()
            }
            ErrorKind::NotFound => "The folder isn't there any more.".into(),
            _ => e.to_string(),
        };
        format!("The backup was not saved. {why}")
    })?;
    // The backup is made, also if this fails.
    if let Err(e) = base.settings.update(|s| s.backup.last = Some(date)) {
        eprintln!("the day of the backup was not saved: {e}");
    }
    Ok(())
}

// ── Restore ──────────────────────────────────────────────────────────────────

#[derive(Debug, PartialEq, Serialize)]
pub struct BackupInfo {
    id: String,
    date: String,
    accounts: i64,
    transactions: i64,
    chats: i64,
}

/// The only view in zanto's own data.
const LEDGER: &str =
    "CREATE VIEW fin_ledger AS SELECT * FROM fin_transactions WHERE deleted_at IS NULL";

/// Open a file only if it can take the place of the data. The error is for the user.
fn open_backup(path: &Path) -> Result<Connection, String> {
    let broken = "This file is damaged, or it isn't a backup of zanto.";
    let newer = "This backup was made by a newer zanto. Please update zanto first.";
    let (conn, _, tables) = open_checked(path).map_err(|e| match e {
        OpenError::Damaged(_) => broken,
        OpenError::Newer => newer,
        e => plain(&e).1,
    })?;
    // First: a trigger or view of someone else would run in all that follows, also later.
    let foreign: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type IN ('trigger', 'view') AND sql IS NOT ?1)",
            [LEDGER],
            |r| r.get(0),
        )
        .map_err(|_| broken)?;
    let ours = conn.prepare("SELECT title, workspace, created_at FROM sessions");
    if tables == 0 || foreign || ours.is_err() || check_whole(&conn).is_err() {
        return Err(broken.into());
    }
    drop(ours);
    let of_a_beta: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('fin_transactions') WHERE name = 'amount')",
            [],
            |r| r.get(0),
        )
        .map_err(|_| broken)?;
    if of_a_beta {
        return Err(
            "This file is from a test version of zanto. Its finance data can't be read any more."
                .into(),
        );
    }
    if finance::is_newer(&conn).map_err(|_| broken)? {
        return Err(newer.into());
    }
    Ok(conn)
}

/// Check the file on a copy of it, which `prepare_restore` then uses.
fn inspect(base: &Base, file: &Path) -> Result<BackupInfo, String> {
    let mut chosen = base.chosen.lock().unwrap();
    *chosen = None;
    let unread = |e: std::io::Error| format!("The file could not be read: {e}");
    let mut from = std::fs::File::open(file).map_err(unread)?;
    // Before copying a large film.
    let mut start = Vec::new();
    from.by_ref()
        .take(16)
        .read_to_end(&mut start)
        .map_err(unread)?;
    if start != b"SQLite format 3\0" {
        return Err("This file isn't a backup of zanto.".into());
    }
    if std::fs::metadata(beside(file, "-wal")).is_ok_and(|m| m.len() > 0) {
        return Err(
            "This file is in use, so its latest changes are missing. Choose a backup.".into(),
        );
    }
    let checked = base.path.with_file_name(CHECKED);
    let mut copy = || {
        remove_database(&checked)?;
        let mut to = std::fs::File::create(&checked)?;
        std::io::copy(&mut start.chain(&mut from), &mut to)?;
        to.sync_all()
    };
    let info = copy()
        .map_err(|e| format!("The file could not be copied. {}", plain(&e.into()).1))
        .and_then(|()| {
            let conn = open_backup(&checked)?;
            saved_files(&conn).map_err(|e| plain(&e.into()).1)?;
            let info = describe(&conn, file);
            close(conn).map_err(|e| plain(&e).1)?;
            Ok(info)
        });
    match &info {
        Ok(info) => *chosen = Some(info.id.clone()),
        Err(_) => {
            let _ = remove_database(&checked);
        }
    }
    info
}

fn describe(conn: &Connection, file: &Path) -> BackupInfo {
    // An older file may not have every table.
    let count = |table: &str| {
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap_or(0)
    };
    let changed = || {
        let time = std::fs::metadata(file).and_then(|m| m.modified()).ok()?;
        Some(time.duration_since(UNIX_EPOCH).ok()?.as_secs())
    };
    BackupInfo {
        id: unique(),
        date: saved_file(conn, "date")
            .and_then(|date| String::from_utf8(date).ok())
            .unwrap_or_else(|| format_ts_display(changed().unwrap_or_default())),
        accounts: count("fin_accounts"),
        transactions: count("fin_transactions"),
        chats: count("sessions"),
    }
}

fn unique() -> String {
    static LAST: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    LAST.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        .to_string()
}

fn saved_file(conn: &Connection, name: &str) -> Option<Vec<u8>> {
    conn.query_row(
        "SELECT content FROM backup_files WHERE name = ?1",
        [name],
        |r| r.get(0),
    )
    .ok()
}

fn check_word(word: &str, typed: &str) -> Result<(), String> {
    match typed.trim() == word {
        true => Ok(()),
        false => Err(format!("Type \"{word}\" to go on.")),
    }
}

/// Nothing has changed yet when this is done: the next start does the rest.
fn prepare_restore(base: &Base, id: &str, typed: &str) -> Result<(), String> {
    check_word("restore", typed)?;
    let mut chosen = base.chosen.lock().unwrap();
    if chosen.as_deref() != Some(id) {
        return Err("Choose the backup again.".into());
    }
    let [checked, pending] = [CHECKED, PENDING].map(|n| base.path.with_file_name(n));
    remove_database(&pending)
        .and_then(|()| std::fs::rename(checked, pending))
        .map_err(|e| format!("The restore could not be prepared: {e}"))?;
    *chosen = None;
    Ok(())
}

/// Called before the database is opened: put a prepared restore in its place.
/// Answers what the user must know if that failed.
pub fn finish_restore(base: &Base) -> Option<String> {
    // Left if zanto ended before the user confirmed it.
    let _ = remove_database(&base.path.with_file_name(CHECKED));
    let pending = base.path.with_file_name(PENDING);
    if !pending.exists() {
        return None;
    }
    let _turn = match take_turn(&base.path) {
        Ok(turn) => turn,
        Err(e) => return Some(plain(&e).1.into()),
    };
    // Another start may have done it while this one waited.
    if !pending.exists() {
        return None;
    }
    let written = match replace_data(base, &pending) {
        Ok(written) => written,
        Err(why) => {
            // Not again at each start: by then there may be new data.
            let _ = remove_database(&pending);
            return Some(format!(
                "The backup was not restored. Your data is as before. {why}"
            ));
        }
    };
    written.err().map(|e| {
        eprintln!("restored without all settings: {e}");
        "Your data was restored, but not all of your settings.".into()
    })
}

/// Settings and skills from a backup.
struct Files {
    settings: Option<Vec<u8>>,
    skills: Vec<(String, Vec<u8>)>,
    /// The present ones are in a copy. If not, they stay.
    replace: bool,
}

/// Until the last rename the old data is in its place, whole. If zanto is stopped before it,
/// the next start does everything again, so the settings must stay in the backup until they
/// are written. The inner error: all is restored, but not the settings.
fn replace_data(base: &Base, pending: &Path) -> Result<Result<(), String>, String> {
    let text = |e: OpenError| plain(&e).1.to_string();
    // Again: it may have been cut off since, or zanto is an older one now.
    let new = open_backup(pending)?;
    let mut files = saved_files(&new).map_err(|e| text(e.into()))?;

    let old = match base.path.exists() {
        true => open_checked(&base.path),
        // Only leftovers of it, or nothing.
        false => Err(OpenError::Damaged("the file is missing".into())),
    };
    let copied = old.and_then(|(old, ..)| {
        let copy = keep_copy(base, &old, "before-restore")?;
        close(old).inspect_err(|_| {
            let _ = std::fs::remove_file(copy);
        })
    });
    let aside = match copied {
        Ok(()) => None,
        // It can't be copied, so its files stay under another name.
        Err(OpenError::Damaged(_)) => Some(set_aside(&base.path).map_err(|e| text(e.into()))?),
        Err(e) => return Err(text(e)),
    };
    files.replace = aside.is_none();
    let written = write_files(base, files);
    let finish = || {
        new.execute_batch("DROP TABLE IF EXISTS backup_files")?;
        close(new)?;
        Ok(std::fs::rename(pending, &base.path)?)
    };
    if let Err(e) = finish() {
        if let Some(aside) = aside {
            let _ = move_database(&aside, &base.path);
        }
        return Err(text(e));
    }
    Ok(written)
}

fn saved_files(conn: &Connection) -> rusqlite::Result<Files> {
    let mut files = Files {
        settings: None,
        skills: Vec::new(),
        replace: true,
    };
    // A copy made before an update has none.
    if !conn.table_exists(None, "backup_files")? {
        return Ok(files);
    }
    let mut all = conn.prepare("SELECT name, content FROM backup_files")?;
    for file in all.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))? {
        let (name, content) = file?;
        if name == "settings.json" {
            files.settings = Some(content);
        } else if let Some(skill) = name.strip_prefix("skills/") {
            files.skills.push((skill.into(), content));
        }
    }
    Ok(files)
}

fn write_files(base: &Base, files: Files) -> Result<(), String> {
    let replace = |path: &Path| files.replace || !path.exists();
    let folder = base.folder.join("skills");
    // The backup may come from anywhere: its names are no paths.
    for (name, text) in files.skills.iter().filter(|(name, _)| is_skill(name)) {
        let path = folder.join(name);
        if replace(&path) {
            // A new file takes the place of a link. Its target isn't zanto's.
            let new = folder.join(format!("{name}.new"));
            std::fs::create_dir_all(&folder)
                .and_then(|()| std::fs::write(&new, text))
                .and_then(|()| std::fs::rename(&new, path))
                .map_err(|e| e.to_string())?;
        }
    }
    if let Some(settings) = &files.settings {
        if replace(&base.folder.join("settings.json")) {
            let settings: Settings = serde_json::from_slice(settings).map_err(|e| e.to_string())?;
            base.settings.update(|now| {
                let mut new = settings.for_backup();
                // About the files on this Mac.
                new.old_data_notice_done = now.old_data_notice_done;
                *now = new;
            })?;
        }
    }
    Ok(())
}

// ── Delete ───────────────────────────────────────────────────────────────────

fn delete_copy_named(database: &Path, name: &str) -> Result<(), String> {
    // Only a name from the list: what the window sends is never used as a path.
    let copy = copies(database)
        .into_iter()
        .find(|c| c.name == name)
        .ok_or("This copy isn't there any more.")?;
    remove_database(&database.with_file_name(copy.name))
        .map_err(|e| format!("The copy could not be deleted: {e}"))
}

/// Nothing is deleted yet, except the keys. If a step fails, nothing will be.
fn prepare_delete(
    base: &Base,
    typed: &str,
    keep_a_copy: bool,
    delete_keys: impl Fn() -> Result<(), String>,
) -> Result<(), String> {
    check_word("delete", typed)?;
    let _one = base.chosen.lock().unwrap();
    let data = data_now(base)?;
    let copy = match keep_a_copy {
        true => Some(
            keep_copy(base, &data, "before-delete")
                .map_err(|e| format!("Nothing was deleted. {}", plain(&e).1))?,
        ),
        false => None,
    };
    let mark = base.path.with_file_name(DELETE);
    delete_keys()
        .and_then(|()| {
            std::fs::write(&mark, if keep_a_copy { "" } else { ALL }).map_err(|e| {
                let _ = std::fs::remove_file(&mark);
                e.to_string()
            })
        })
        .map_err(|e| {
            if let Some(copy) = copy {
                let _ = std::fs::remove_file(copy);
            }
            // Some keys may be gone already.
            format!("Your data was not deleted. {e}")
        })
}

fn delete_keys() -> Result<(), String> {
    Provider::ALL
        .into_iter()
        .try_for_each(|p| keys::clear(p).map_err(|e| format!("The keychain can't be changed: {e}")))
}

/// Called before the database is opened. Until everything is gone, the data must stay
/// closed: the next start deletes again, and would take new data with it.
pub fn finish_delete(base: &Base) -> Result<(), String> {
    let mark = base.path.with_file_name(DELETE);
    if !mark.exists() {
        return Ok(());
    }
    let _turn = take_turn(&base.path).map_err(|e| plain(&e).1)?;
    delete_all(base, &mark)
        .map_err(|e| format!("zanto could not delete everything. Please try again. ({e})"))
}

/// Only names that zanto uses itself. Documents of older versions stay in `artifacts`.
fn delete_all(base: &Base, mark: &Path) -> Result<(), String> {
    let copies_too = match std::fs::read(mark) {
        Ok(text) => text == ALL.as_bytes(),
        // Another start was faster.
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.to_string()),
    };
    let delete = || {
        remove_database(&base.path)?;
        for name in [PENDING, CHECKED, "backup.part"] {
            remove_database(&base.path.with_file_name(name))?;
        }
        for name in ["update", "restore", "delete"] {
            remove_database(&base.path.with_file_name(format!("before-{name}.part")))?;
        }
        let folder = base.folder.join("skills");
        if folder.is_symlink() {
            // What it leads to isn't zanto's.
            remove(&folder)?;
        }
        for path in skills(&base.folder)? {
            remove(&path)?;
        }
        // Stays if the user keeps something else in it.
        let _ = std::fs::remove_dir(folder);
        // Old versions of the user's files, which nobody would find any more.
        let changed = base.folder.join(zanto_core::tools::changed::FOLDER);
        match changed.is_symlink() {
            true => remove(&changed)?,
            false if changed.exists() => std::fs::remove_dir_all(changed)?,
            false => {}
        }
        for name in ["settings.json", "settings.json.new"] {
            remove(&base.folder.join(name))?;
        }
        if copies_too {
            for copy in copies(&base.path) {
                remove_database(&base.path.with_file_name(copy.name))?;
            }
            for file in base.folder.read_dir()? {
                let file = file?;
                let name = file.file_name().to_string_lossy().into_owned();
                let ours =
                    name.starts_with("settings-damaged-") || name.starts_with("settings-beta");
                if ours && name.ends_with(".json") && file.file_type()?.is_file() {
                    remove(&file.path())?;
                }
            }
        }
        std::io::Result::Ok(())
    };
    delete().map_err(|e| e.to_string())?;
    // As new, but without telling about the copy of a beta again.
    base.settings.update(|s| s.old_data_notice_done = true)?;
    std::fs::remove_file(mark).map_err(|e| e.to_string())
}

// ── Commands ─────────────────────────────────────────────────────────────────

/// `None`: the user closed the dialog.
#[tauri::command]
pub async fn make_backup<R: Runtime>(
    app: AppHandle<R>,
    window: WebviewWindow<R>,
    base: State<'_, Base>,
) -> Result<Option<Value>, String> {
    let target = window
        .dialog()
        .file()
        .set_parent(&window)
        .add_filter("Backup of zanto", &[BACKUP])
        .set_file_name(format!("zanto-{}.{BACKUP}", &file_time()[..10]))
        .blocking_save_file();
    let Some(target) = target else {
        return Ok(None);
    };
    let target = target.into_path().map_err(|e| e.to_string())?;
    back_up(&base, &target)?;
    changed(&app, Area::Settings);
    Ok(Some(json!({ "path": target })))
}

#[tauri::command]
pub async fn inspect_backup<R: Runtime>(
    window: WebviewWindow<R>,
    base: State<'_, Base>,
) -> Result<Option<BackupInfo>, String> {
    let mut dialog = window
        .dialog()
        .file()
        .set_parent(&window)
        .add_filter("Backup of zanto", &[BACKUP, "db"]);
    // The data can't be opened: show the copies zanto made.
    if base.data().is_err() && !for_restore(&base.path).is_empty() {
        dialog = dialog.set_directory(&base.folder);
    }
    let Some(file) = dialog.blocking_pick_file() else {
        return Ok(None);
    };
    let file = file.into_path().map_err(|e| e.to_string())?;
    inspect(&base, &file).map(Some)
}

/// zanto starts again after this.
#[tauri::command(async)]
pub fn restore_backup<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    id: String,
    typed: String,
) -> Result<(), String> {
    prepare_restore(&base, &id, &typed)?;
    app.request_restart();
    Ok(())
}

#[tauri::command(async)]
pub fn list_copies(base: State<'_, Base>) -> Vec<Copy> {
    copies(&base.path)
}

#[tauri::command(async)]
pub fn delete_copy(base: State<'_, Base>, name: String) -> Result<(), String> {
    delete_copy_named(&base.path, &name)
}

/// zanto starts again after this.
#[tauri::command(async)]
pub fn delete_everything<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    typed: String,
    keep_copy: bool,
) -> Result<(), String> {
    prepare_delete(&base, &typed, keep_copy, delete_keys)?;
    app.request_restart();
    Ok(())
}

#[cfg(test)]
#[path = "backup_tests.rs"]
mod tests;
