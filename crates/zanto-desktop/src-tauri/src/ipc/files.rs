//! Files the user picked in the system dialog or dropped on the window. zanto opens
//! no other file, whatever path the window sends.

use super::base::Base;
use crate::apps::finance::assistant::is_statement;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use tauri::{Runtime, State, Url, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use zanto_core::library::base64_of;
use zanto_core::store::Store;
use zanto_core::tools::changed::{self, ChangedFile};
use zanto_core::tools::load_picture;

const MOST_FILES: usize = 20;

/// Remembered until zanto closes.
#[derive(Default)]
pub struct Picked {
    files: Mutex<HashSet<PathBuf>>,
    /// Those of them that were chosen for the assistant. It may read one only after
    /// `send_message` has allowed it for its chat.
    attached: Mutex<HashSet<PathBuf>>,
    /// Reported by the window's own drop event, not yet asked for.
    dropped: Mutex<HashSet<PathBuf>>,
}

impl Picked {
    pub fn drop_event(&self, paths: &[PathBuf]) {
        self.dropped.lock().unwrap().extend(paths.iter().cloned());
    }

    fn accept(&self, paths: Vec<PathBuf>, purpose: Purpose) -> Result<Vec<PickedFile>, String> {
        let is_dropped = {
            let dropped = self.dropped.lock().unwrap();
            paths.iter().all(|p| dropped.contains(p))
        };
        if !is_dropped {
            return Err(NOT_PICKED.into());
        }
        self.add(paths, purpose)
    }

    /// All of them or none.
    pub fn add(&self, paths: Vec<PathBuf>, purpose: Purpose) -> Result<Vec<PickedFile>, String> {
        if paths.len() > MOST_FILES {
            return Err(format!("Choose at most {MOST_FILES} files at once."));
        }
        let files = paths
            .iter()
            .map(|p| describe(p, purpose))
            .collect::<Result<_, _>>()?;
        if purpose == Purpose::Attach {
            self.attached.lock().unwrap().extend(paths.iter().cloned());
        }
        self.files.lock().unwrap().extend(paths);
        Ok(files)
    }

    /// For `send_message`: only such a file may be allowed for a chat.
    pub fn check_attached(&self, path: &Path) -> Result<(), String> {
        if self.attached.lock().unwrap().contains(path) {
            return Ok(());
        }
        Err(NOT_PICKED.into())
    }

    pub fn check(&self, path: &Path) -> Result<(), String> {
        if self.files.lock().unwrap().contains(path) {
            return Ok(());
        }
        Err(NOT_PICKED.into())
    }
}

const NOT_PICKED: &str = "choose this file again: zanto only opens files you picked";

/// What the files are for.
#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Purpose {
    Statement,
    /// For the assistant.
    Attach,
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PickedFile {
    path: PathBuf,
    name: String,
    size: u64,
    is_image: bool,
    /// Looks like a bank statement. Only found out for `Purpose::Attach`.
    statement: bool,
}

fn describe(path: &Path, purpose: Purpose) -> Result<PickedFile, String> {
    let about =
        std::fs::metadata(path).map_err(|e| format!("the file could not be opened: {e}"))?;
    if !about.is_file() {
        return Err("Drop files, not folders".into());
    }
    let kind = path.extension().unwrap_or_default().to_ascii_lowercase();
    let is_image = ["png", "jpg", "jpeg", "webp", "gif", "heic"]
        .iter()
        .any(|k| kind == *k);
    Ok(PickedFile {
        path: path.into(),
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into(),
        size: about.len(),
        is_image,
        statement: purpose == Purpose::Attach && !is_image && is_statement(path),
    })
}

/// Let the user choose files. Empty if they cancel.
#[tauri::command]
pub async fn pick_files<R: Runtime>(
    window: WebviewWindow<R>,
    picked: State<'_, Picked>,
    purpose: Purpose,
) -> Result<Vec<PickedFile>, String> {
    let paths = window
        .dialog()
        .file()
        .set_parent(&window)
        .blocking_pick_files()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| p.into_path().ok())
        .collect();
    picked.add(paths, purpose)
}

#[tauri::command(async)]
pub fn accept_dropped(
    picked: State<'_, Picked>,
    paths: Vec<PathBuf>,
    purpose: Purpose,
) -> Result<Vec<PickedFile>, String> {
    picked.accept(paths, purpose)
}

fn web_address(url: &str) -> Result<Url, String> {
    Url::parse(url)
        .ok()
        .filter(|u| ["http", "https", "mailto"].contains(&u.scheme()))
        .ok_or_else(|| "zanto only opens web and mail addresses.".into())
}

/// Open an address in the user's browser or mail program.
#[tauri::command(async)]
pub fn open_url(url: String) -> Result<(), String> {
    tauri_plugin_opener::open_url(web_address(&url)?, None::<&str>)
        .map_err(|e| format!("The address could not be opened: {e}"))
}

/// Open the Ollama app, or its website if macOS finds no such app. True: the app was opened.
/// The window sends nothing, so it can't choose what is started.
#[tauri::command(async)]
pub fn open_ollama() -> Result<bool, String> {
    let app = || {
        let open = std::process::Command::new("/usr/bin/open")
            .args(["-a", "Ollama"])
            .status();
        open.is_ok_and(|s| s.success())
    };
    ollama_or_website(app, |url| {
        tauri_plugin_opener::open_url(url, None::<&str>).map_err(|e| e.to_string())
    })
}

fn ollama_or_website(
    app: impl FnOnce() -> bool,
    website: impl FnOnce(&str) -> Result<(), String>,
) -> Result<bool, String> {
    if app() {
        return Ok(true);
    }
    website("https://ollama.com")
        .map_err(|e| format!("Ollama's website could not be opened: {e}"))?;
    Ok(false)
}

/// Show a file in its folder. It isn't opened.
#[tauri::command(async)]
pub fn show_in_finder(path: PathBuf) -> Result<(), String> {
    tauri_plugin_opener::reveal_item_in_dir(path)
        .map_err(|e| format!("The file could not be shown: {e}"))
}

// ── For the chat: 3a and 3c (spec 01, section 6.3) ───────────────────────────

/// The kinds that only show something. Programs, scripts and links to other places aren't here.
const DOCUMENTS: [&str; 14] = [
    "pdf", "txt", "md", "csv", "tsv", "xlsx", "xls", "ods", "docx", "png", "jpg", "jpeg", "gif",
    "webp",
];

/// Whether a path from the text of an answer may be looked at. Under some folders macOS asks
/// the computer named in the path, and so a path could carry an amount out.
fn is_here(path: &Path) -> bool {
    let mut names = Vec::new();
    for part in path.components() {
        match part {
            Component::Normal(name) => names.push(name.to_string_lossy().to_lowercase()),
            Component::ParentDir => return false,
            _ => {}
        }
    }
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let names = names
        .strip_prefix(&["system", "volumes", "data"])
        .unwrap_or(&names);
    path.is_absolute() && !matches!(names, ["net" | "network" | "home", ..])
}

/// The file behind all links, and whether it is a document: decided by the file that opens,
/// not by the name in the text.
fn target(path: &Path) -> Result<(PathBuf, bool), String> {
    let gone = || "This file was not found.".to_string();
    if !is_here(path) {
        return Err(gone());
    }
    let real = path.canonicalize().map_err(|_| gone())?;
    let kind = |p: &Path| {
        let kind = p.extension().unwrap_or_default().to_ascii_lowercase();
        DOCUMENTS.iter().any(|d| kind == *d)
    };
    let document = real.is_file() && kind(path) && kind(&real);
    Ok((real, document))
}

/// For "@" in the ask box.
#[tauri::command]
pub async fn list_files(base: State<'_, Base>, typed: String) -> Result<Vec<String>, String> {
    let found = super::chats::guard(&base).find_files(&typed);
    Ok(found
        .into_iter()
        .filter_map(|p| p.into_os_string().into_string().ok())
        .collect())
}

/// Open a document in its program; other kinds of files are shown in Finder.
#[tauri::command(async)]
pub fn open_path(path: PathBuf) -> Result<(), String> {
    match target(&path)? {
        (real, true) => tauri_plugin_opener::open_path(real, None::<&str>)
            .map_err(|e| format!("The file could not be opened: {e}")),
        (real, false) => show_in_finder(real),
    }
}

/// Those of `paths` that are full paths of existing files or folders.
#[tauri::command]
pub async fn which_exist(mut paths: Vec<String>) -> Result<Vec<String>, String> {
    paths.retain(|p| is_here(Path::new(p)) && Path::new(p).exists());
    Ok(paths)
}

/// `Picture`. Refused for a chat or an item with finance data.
#[tauri::command]
pub async fn load_remote_image(
    base: State<'_, Base>,
    url: String,
    chat_id: Option<String>,
    library_id: Option<i64>,
) -> Result<serde_json::Value, String> {
    may_load(base.chats()?, chat_id.as_deref(), library_id)?;
    let (mime, bytes) = load_picture(&url).await?;
    Ok(serde_json::json!({"mime": mime, "data": base64_of(&bytes)}))
}

/// The address of a picture could carry an amount out.
fn may_load(store: &Store, chat_id: Option<&str>, library_id: Option<i64>) -> Result<(), String> {
    let mut finance = chat_id.is_none() && library_id.is_none();
    if let Some(id) = chat_id {
        finance |= store.flags(id).map_err(|e| e.to_string())?.finance();
    }
    if let Some(id) = library_id {
        finance |= store
            .read_item(id)
            .map_err(|e| e.to_string())?
            .0
            .has_finance;
    }
    match finance {
        true => Err("Pictures from the web aren't loaded beside finance data.".into()),
        false => Ok(()),
    }
}

/// `FileCopy[]`, newest first: old versions of files that the assistant changed.
#[tauri::command(async)]
pub fn list_changed_files(base: State<'_, Base>) -> Vec<ChangedFile> {
    changed::list(base.settings.folder())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ollama_website_is_opened_only_without_the_app() {
        let never = |_: &str| -> Result<(), String> { panic!("the website") };
        assert_eq!(ollama_or_website(|| true, never), Ok(true));
        let mut opened = String::new();
        let site = |url: &str| {
            opened = url.into();
            Ok(())
        };
        assert_eq!(ollama_or_website(|| false, site), Ok(false));
        assert_eq!(opened, "https://ollama.com");
        let broken = ollama_or_website(|| false, |_| Err("no browser".into()));
        assert!(broken.unwrap_err().contains("no browser"));
    }

    #[test]
    fn only_dropped_files_are_accepted() {
        let dir = tempfile::tempdir().unwrap();
        let [mine, other] = ["mine.csv", "other.csv"].map(|n| dir.path().join(n));
        std::fs::write(&mine, "1234").unwrap();
        std::fs::write(
            &other,
            "Date,Description,Amount\n2026-11-13,Tea,-5.00\n2026-11-14,Rent,-900.00\n",
        )
        .unwrap();
        let picked = Picked::default();
        assert!(picked
            .accept(vec![mine.clone()], Purpose::Statement)
            .is_err());
        picked.drop_event(&[mine.clone(), dir.path().into()]);
        assert!(picked.check(&mine).is_err(), "a drop alone opens nothing");
        assert!(picked
            .accept(vec![mine.clone(), other.clone()], Purpose::Statement)
            .is_err());
        let folder = picked.accept(vec![mine.clone(), dir.path().into()], Purpose::Statement);
        assert_eq!(folder, Err("Drop files, not folders".into()));
        assert!(picked.check(&mine).is_err(), "all or none");

        let files = picked
            .accept(vec![mine.clone()], Purpose::Statement)
            .unwrap();
        assert_eq!((files[0].name.as_str(), files[0].size), ("mine.csv", 4));
        assert!(picked.check(&mine).is_ok());
        assert!(picked.check(&other).is_err());
        assert!(
            picked.check_attached(&mine).is_err(),
            "not for the assistant"
        );

        let picture = dir.path().join("a.PNG");
        std::fs::write(&picture, "1").unwrap();
        let files = picked.add(vec![other.clone(), picture], Purpose::Attach);
        let found = files
            .unwrap()
            .into_iter()
            .map(|f| (f.is_image, f.statement));
        assert_eq!(found.collect::<Vec<_>>(), [(false, true), (true, false)]);
        assert!(picked.check_attached(&other).is_ok() && picked.check_attached(&mine).is_err());
        assert!(picked
            .add(vec![mine; MOST_FILES + 1], Purpose::Attach)
            .is_err());
    }

    #[test]
    fn only_documents_open_and_nothing_asks_another_computer() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        for name in ["a.PDF", "run.command", "noending", "b.svg"] {
            std::fs::write(at(name), "x").unwrap();
        }
        std::fs::create_dir(at("Program.pdf")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(at("run.command"), at("link.pdf")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(at("a.PDF"), at("link.command")).unwrap();
        let opens = |name: &str| target(&at(name)).unwrap();
        assert_eq!(opens("a.PDF"), (at("a.PDF").canonicalize().unwrap(), true));
        for name in ["run.command", "noending", "b.svg", "Program.pdf"] {
            assert!(!opens(name).1, "{name}");
        }
        #[cfg(unix)]
        for name in ["link.pdf", "link.command"] {
            assert!(!opens(name).1, "{name}");
        }
        assert!(target(&at("gone.pdf")).is_err());

        for bad in [
            "/net/500.a.example/a.pdf",
            "//NET/500.a.example/a.pdf",
            "/./Network/Servers/a.example/a.pdf",
            "/System/Volumes/Data/home/a.pdf",
            "/tmp/../net/a.example/a.pdf",
            "a.pdf",
        ] {
            assert!(!is_here(Path::new(bad)), "{bad}");
            assert!(target(Path::new(bad)).is_err(), "{bad}");
        }
        let there = at("a.PDF").display().to_string();
        let asked = vec![there.clone(), "/net/a.example".into(), "a.pdf".into()];
        let found = tauri::async_runtime::block_on(which_exist(asked));
        assert_eq!(found, Ok(vec![there]));
    }

    #[test]
    fn no_picture_is_loaded_beside_finance_data() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(&dir.path().join("zanto.db")).unwrap();
        let chat = zanto_core::store::Session::new("", "default");
        store.save_session(&chat).unwrap();
        let item = |has_finance| {
            let new = zanto_core::library::New {
                title: "A".into(),
                kind: "text".into(),
                content: "a".into(),
                has_finance,
                chat_id: None,
                origin: zanto_core::chat::BlockOrigin::Assistant,
                as_of: None,
                from_web: false,
            };
            Some(store.save_item(new).unwrap().id)
        };
        let (plain, finance) = (item(false), item(true));
        let id = Some(chat.id.as_str());
        assert!(may_load(&store, id, None).is_ok() && may_load(&store, None, plain).is_ok());
        assert!(may_load(&store, None, None).is_err());
        assert!(may_load(&store, id, finance).is_err());
        assert!(may_load(&store, Some("other"), None).is_err());
        let flags = store.flags(&chat.id).unwrap();
        flags.set_finance();
        store.save_flags(&chat.id, &flags).unwrap();
        assert!(may_load(&store, id, None).is_err());
        assert!(may_load(&store, id, plain).is_err());
    }

    #[test]
    fn only_web_and_mail_addresses_open() {
        for good in [
            "https://example.com/a?b=1",
            "http://example.com",
            "mailto:a@example.com",
        ] {
            assert!(web_address(good).is_ok(), "{good}");
        }
        for bad in [
            "file:///etc/hosts",
            "javascript:alert(1)",
            "ssh://x",
            "/etc/hosts",
            "",
            " ",
        ] {
            assert!(web_address(bad).is_err(), "{bad}");
        }
    }
}
