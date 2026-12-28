//! What the assistant's tools may open: files, folders and web sites.

use crate::ask::{Answer, Ask, Preview};
use crate::chat::Turn;
use crate::settings::{Settings, SettingsFile};
use crate::tools::ToolError;
use serde::Serialize;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    Read,
    /// Always asks.
    Change,
}

const NOT_ALLOWED: &str = "the user didn't allow it";

/// One for the whole program. What is allowed for good is read from the settings each time,
/// so removing it there counts at once.
pub struct PermissionGuard {
    settings: Arc<SettingsFile>,
    /// Reading, in one chat, until zanto closes: the chat, and a file or folder.
    granted: Mutex<Vec<(String, PathBuf)>>,
    /// The chat, and the exact host.
    sites: Mutex<HashSet<(String, String)>>,
    /// One question at a time in each chat, so that one answer also counts for equal ones
    /// that wait.
    asking: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl PermissionGuard {
    pub fn new(settings: Arc<SettingsFile>) -> Self {
        PermissionGuard {
            settings,
            granted: Mutex::default(),
            sites: Mutex::default(),
            asking: Mutex::default(),
        }
    }

    pub fn settings(&self) -> Settings {
        self.settings.get()
    }

    #[cfg(test)]
    pub(crate) fn change(&self, change: impl FnOnce(&mut Settings)) {
        self.settings.update(change).unwrap();
    }

    /// zanto's own folder. No tool may open anything in it.
    pub fn data_folder(&self) -> &Path {
        self.settings.folder()
    }

    /// Where a full path really leads. Says nothing about whether it may be opened, except
    /// that zanto's own data never may.
    pub fn real_path(&self, path: &str) -> Result<PathBuf, ToolError> {
        let path = resolve(path)?;
        if path.ancestors().any(|p| self.is_data_folder(p)) {
            return Err(ToolError::new("zanto's own data can't be opened"));
        }
        Ok(path)
    }

    pub fn is_data_folder(&self, path: &Path) -> bool {
        same(path, self.data_folder())
    }

    /// The path to open: only this one, never the text from the model. Asks the user if needed.
    /// `preview`: what a change would do.
    // shortcut: another program could put a link in its place between this check and the use;
    // accepted for an app with one user, open relative to a checked folder if that changes.
    pub async fn check(
        &self,
        turn: &Turn,
        tool: &str,
        path: &str,
        access: Access,
        preview: Option<Preview>,
    ) -> Result<PathBuf, ToolError> {
        let text = path;
        let path = self.real_path(text)?;
        let free = || access == Access::Read && self.may_read(&turn.chat_id, &path);
        if free() {
            return Ok(path);
        }
        let _one = self.my_turn(turn).await?;
        if free() {
            return Ok(path);
        }
        let folder = match path.is_dir() {
            true => path.clone(),
            false => path.parent().unwrap_or(&path).to_path_buf(),
        };
        let can_always = access == Access::Read && !self.is_too_much(&folder);
        let ask = Ask::File {
            tool: tool.into(),
            access,
            path: visible(&path.to_string_lossy(), false),
            folder: visible(&folder.to_string_lossy(), false),
            can_always,
            preview,
        };
        let answer = turn.interactor.ask(Some(turn), ask).await;
        if turn.cancel.stopped() {
            return Err(ToolError::new("stopped by the user"));
        }
        // The yes was for what the user saw.
        if answer != Answer::No && self.real_path(text)? != path {
            return Err(ToolError::new("the file was moved in the meantime"));
        }
        match (answer, access) {
            (Answer::Once, _) => {}
            (Answer::Chat, Access::Read) => self.grant(&turn.chat_id, path.clone()),
            (Answer::Always, Access::Read) if can_always => {
                self.settings
                    .update(|s| s.folders.push(folder))
                    .map_err(ToolError::new)?;
            }
            _ => return Err(ToolError::new(NOT_ALLOWED)),
        }
        Ok(path)
    }

    /// For "@" in the ask box: files whose name holds `typed`, in the folders that are allowed
    /// for good and the project folder. Names only: nothing is opened. The nearest come first.
    // shortcut: at most 5,000 names or 200 ms per search, so a file deep in a big folder can be
    // missed; keep an index if that happens.
    pub fn find_files(&self, typed: &str) -> Vec<PathBuf> {
        const MOST: usize = 20;
        let started = std::time::Instant::now();
        let typed = typed.to_lowercase();
        let s = self.settings();
        let project = s.project_folder.iter().map(|p| &p.path);
        let context = s.context_folders.iter().filter(|c| c.on).map(|c| &c.path);
        let mut folders: VecDeque<PathBuf> = s
            .folders
            .iter()
            .chain(project)
            .chain(context)
            .filter_map(|f| self.real_path(&f.to_string_lossy()).ok())
            .collect();
        let (mut found, mut seen) = (Vec::new(), 0);
        while let Some(folder) = folders.pop_front() {
            let Ok(entries) = std::fs::read_dir(folder) else {
                continue;
            };
            for entry in entries.flatten() {
                seen += 1;
                if seen > 5000 || started.elapsed().as_millis() > 200 {
                    return found;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                // A link could lead out of the folder, so none is followed.
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if name.starts_with('.') {
                    continue;
                }
                let path = entry.path();
                if kind.is_dir() && !self.is_data_folder(&path) {
                    folders.push_back(path);
                } else if kind.is_file()
                    && name.to_lowercase().contains(&typed)
                    && !found.contains(&path)
                {
                    found.push(path);
                    if found.len() == MOST {
                        return found;
                    }
                }
            }
        }
        found
    }

    /// Asks once for each site and chat.
    pub async fn check_site(&self, turn: &Turn, url: &Url) -> Result<(), ToolError> {
        let host = url.host_str().unwrap_or_default().to_string();
        let mine = (turn.chat_id.clone(), host.clone());
        let free =
            || self.sites.lock().unwrap().contains(&mine) || self.settings().sites.contains(&host);
        if free() {
            return Ok(());
        }
        let _one = self.my_turn(turn).await?;
        if free() {
            return Ok(());
        }
        let ask = Ask::Site {
            url: url.to_string(),
            host: host.clone(),
        };
        let answer = turn.interactor.ask(Some(turn), ask).await;
        if turn.cancel.stopped() {
            return Err(ToolError::new("stopped by the user"));
        }
        match answer {
            Answer::Chat => {
                self.sites.lock().unwrap().insert(mine);
            }
            Answer::Always => {
                self.settings
                    .update(|s| s.sites.push(host))
                    .map_err(ToolError::new)?;
            }
            _ => return Err(ToolError::new(NOT_ALLOWED)),
        }
        Ok(())
    }

    async fn my_turn(&self, turn: &Turn) -> Result<tokio::sync::OwnedMutexGuard<()>, ToolError> {
        let chat = {
            let mut all = self.asking.lock().unwrap();
            all.entry(turn.chat_id.clone()).or_default().clone()
        };
        tokio::select! {
            biased;
            () = turn.cancel.wait() => Err(ToolError::new("stopped by the user")),
            one = chat.lock_owned() => Ok(one),
        }
    }

    /// The user attached this file, or allowed it in this chat.
    pub fn grant(&self, chat_id: &str, path: PathBuf) {
        // One that leads nowhere can't be read later either.
        if let Ok(path) = resolve(&path.to_string_lossy()) {
            self.granted.lock().unwrap().push((chat_id.into(), path));
        }
    }

    pub fn forget_chat(&self, chat_id: &str) {
        self.granted.lock().unwrap().retain(|(c, _)| c != chat_id);
        self.sites.lock().unwrap().retain(|(c, _)| c != chat_id);
        self.asking.lock().unwrap().remove(chat_id);
    }

    fn may_read(&self, chat_id: &str, path: &Path) -> bool {
        let s = self.settings();
        let project = s.project_folder.iter().map(|p| &p.path);
        let context = s.context_folders.iter().filter(|c| c.on).map(|c| &c.path);
        let mut folders = s.folders.iter().chain(project).chain(context);
        folders.any(|f| resolve(&f.to_string_lossy()).is_ok_and(|f| path.starts_with(f)))
            || self
                .granted
                .lock()
                .unwrap()
                .iter()
                .any(|(chat, allowed)| chat == chat_id && path.starts_with(allowed))
    }

    /// Folders that hold nearly everything are never allowed for good.
    fn is_too_much(&self, folder: &Path) -> bool {
        let home = std::env::home_dir().unwrap_or_default();
        ["/", "/Users", "/Volumes", "/System/Volumes/Data"]
            .map(Path::new)
            .into_iter()
            .chain([home.as_path(), self.data_folder()])
            .any(|p| p.ancestors().any(|p| same(p, folder)))
    }
}

/// The same place on the disk, whatever it is called: a Mac has a second name for every
/// folder of the user, below `/System/Volumes/Data`.
fn same(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let id = |p: &Path| std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino()));
        if let (Some(a), Some(b)) = (id(a), id(b)) {
            return a == b;
        }
    }
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.into());
    real(a) == real(b)
}

/// Expands a leading `~` to the user's home directory.
fn expand_tilde(path: &str) -> PathBuf {
    match (path.strip_prefix('~'), std::env::home_dir()) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
            home.join(rest.trim_start_matches(['/', '\\']))
        }
        _ => path.into(),
    }
}

/// The real place of a full path, without links and "..". What doesn't exist yet is added as
/// it is, and may hold neither.
fn resolve(path: &str) -> Result<PathBuf, ToolError> {
    let refused = || ToolError::new("this path can't be used, give the full path of a file");
    let mut base = expand_tilde(path);
    if !base.is_absolute() {
        return Err(refused());
    }
    let mut rest: Vec<OsString> = Vec::new();
    loop {
        match std::fs::canonicalize(&base) {
            Ok(real) => return Ok(rest.into_iter().rev().fold(real, |p, name| p.join(name))),
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(refused()),
            // A link that leads nowhere: something could be written through it.
            Err(_) if base.is_symlink() => return Err(refused()),
            Err(_) => {}
        }
        // No name: "..".
        rest.push(base.file_name().ok_or_else(refused)?.to_owned());
        if !base.pop() {
            return Err(refused());
        }
    }
}

/// For questions: characters that would hide or reorder what the user reads are written out.
pub fn visible(text: &str, several_lines: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let hidden = match c {
            '\n' | '\t' => !several_lines,
            '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}' => true,
            '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' => true,
            '\u{e0000}'..='\u{e007f}' => true,
            c => c.is_control(),
        };
        match hidden {
            true => out.extend(c.escape_default()),
            false => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::ContextFolder;
    use crate::tools::testing::{Script, turn};
    use tempfile::TempDir;

    /// `data` for zanto itself, and `files` for the user.
    fn guard() -> (PermissionGuard, PathBuf, TempDir) {
        let dir = TempDir::new().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for name in ["data", "files"] {
            std::fs::create_dir(root.join(name)).unwrap();
        }
        let settings = SettingsFile::open(root.join("data/settings.json"));
        settings.update(|_| {}).unwrap();
        (PermissionGuard::new(Arc::new(settings)), root, dir)
    }

    async fn read(guard: &PermissionGuard, turn: &Turn, path: &Path) -> Result<PathBuf, ToolError> {
        let path = path.to_str().unwrap();
        guard
            .check(turn, "read_file", path, Access::Read, None)
            .await
    }

    #[test]
    fn files_are_listed_only_from_allowed_folders_and_never_through_links() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for f in [
            "in/sub/Note.txt",
            "in/.hidden-note",
            "out/note2.txt",
            "data/note3.txt",
        ] {
            let path = root.join(f);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "x").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("out"), root.join("in/link")).unwrap();
        std::fs::create_dir_all(root.join("data")).unwrap();
        let settings = Arc::new(SettingsFile::open(root.join("data/settings.json")));
        let guard = PermissionGuard::new(settings);
        assert!(guard.find_files("note").is_empty());
        guard.change(|s| s.folders = vec![root.join("in"), root.join("data")]);
        assert_eq!(guard.find_files("note"), [root.join("in/sub/Note.txt")]);
        for n in 0..30 {
            std::fs::write(root.join(format!("in/{n}.md")), "x").unwrap();
        }
        assert_eq!(guard.find_files(".md").len(), 20);
    }

    #[test]
    fn a_tilde_is_the_home_folder() {
        let home = std::env::home_dir().unwrap().canonicalize().unwrap();
        assert!(
            resolve("~/some_nonexistent_path_xyz")
                .unwrap()
                .starts_with(home)
        );
        for bad in [
            "",
            "a.txt",
            "../a",
            "~someone/a",
            "/\0",
            &format!("/{}", "a/".repeat(9000)),
        ] {
            assert!(resolve(bad).is_err(), "{:.20}", bad);
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_path_is_judged_by_where_it_leads() {
        use std::os::unix::fs::symlink;
        let (guard, root, _dir) = guard();
        let allowed = root.join("files/allowed");
        for folder in ["files/allowed/in", "files/allowed-other", "files/out"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        std::fs::write(root.join("files/out/x"), "x").unwrap();
        std::fs::write(allowed.join("a"), "x").unwrap();
        symlink(root.join("files/out"), allowed.join("link")).unwrap();
        symlink(root.join("files/gone"), allowed.join("dangling")).unwrap();
        symlink("loop", allowed.join("loop")).unwrap();
        guard
            .settings
            .update(|s| s.folders.push(allowed.clone()))
            .unwrap();
        let nobody = Script::new([]);
        let turn = turn("1", nobody.clone());
        for good in ["a", "in/../a", "./in", "new/file", "link/../allowed/a"] {
            assert!(
                read(&guard, &turn, &allowed.join(good)).await.is_ok(),
                "{good}"
            );
        }
        for refused in [
            "nope/../../out",
            "nope/../a",
            "link/../nope/../allowed/a",
            "dangling",
            "dangling/x",
            "loop",
            "a/x",
        ] {
            assert!(
                read(&guard, &turn, &allowed.join(refused)).await.is_err(),
                "{refused}"
            );
        }
        assert_eq!(nobody.count(), 0, "refused without a question");
        for asked in [
            "link/x",
            "link/new",
            "../allowed-other",
            "../out/x",
            "in/../../out/x",
        ] {
            assert!(
                read(&guard, &turn, &allowed.join(asked)).await.is_err(),
                "{asked}"
            );
        }
        assert_eq!(nobody.count(), 5);
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn another_spelling_is_the_same_file() {
        let (guard, root, _dir) = guard();
        std::fs::write(root.join("files/Budget.txt"), "x").unwrap();
        let nobody = turn("1", Script::new([]));
        guard.grant("1", root.join("files/budget.TXT"));
        assert!(
            read(&guard, &nobody, &root.join("FILES/BUDGET.txt"))
                .await
                .is_ok()
        );
        for data in ["DATA/settings.json", "Data/zanto.db", "files/../dAta"] {
            let error = read(&guard, &nobody, &root.join(data)).await.unwrap_err();
            assert!(error.text.contains("own data"), "{data}: {}", error.text);
        }
        // The second name of the same folder.
        let second = format!(
            "/System/Volumes/Data{}",
            root.join("data/zanto.db").display()
        );
        assert!(Path::new(&second).parent().unwrap().exists());
        let error = read(&guard, &nobody, Path::new(&second)).await.unwrap_err();
        assert!(error.text.contains("own data"), "{}", error.text);
    }

    #[tokio::test]
    async fn an_answer_counts_as_far_as_it_says() {
        let (guard, root, _dir) = guard();
        let file = root.join("files/a.txt");
        std::fs::write(&file, "x").unwrap();
        std::fs::write(root.join("files/b.txt"), "x").unwrap();
        // How many questions two reads and two changes in chat "1" cause, and a read in "2".
        for (answer, reads, other) in [
            (Answer::Once, 2, 1),
            (Answer::Chat, 1, 1),
            (Answer::Always, 1, 0),
        ] {
            let asked = Script::new([answer.clone(), answer.clone()]);
            let one = turn("1", asked.clone());
            for _ in 0..2 {
                read(&guard, &one, &file).await.unwrap();
            }
            assert_eq!(asked.count(), reads, "{answer:?}");
            // "Always" is for the folder, the others for the file.
            let nobody = turn("1", Script::new([]));
            let neighbour = read(&guard, &nobody, &root.join("files/b.txt")).await;
            assert_eq!(neighbour.is_ok(), answer == Answer::Always, "{answer:?}");
            let asked = Script::new([Answer::Once]);
            let two = turn("2", asked.clone());
            read(&guard, &two, &file).await.unwrap();
            assert_eq!(asked.count(), other, "{answer:?}");

            // A change asks each time, whatever was allowed, and "Always" isn't an answer to it.
            let asked = Script::new([Answer::Once, Answer::Always, Answer::Chat, Answer::No]);
            let one = turn("1", asked.clone());
            for good in [true, false, false, false] {
                let path = file.to_str().unwrap();
                let change = guard.check(&one, "write_file", path, Access::Change, None);
                assert_eq!(change.await.is_ok(), good);
            }
            assert_eq!(asked.count(), 4);
            guard.forget_chat("1");
        }
        // After a restart: "Always" is still there, the rest isn't.
        let path = root.join("data/settings.json");
        let again = PermissionGuard::new(Arc::new(SettingsFile::open(path)));
        let nobody = turn("1", Script::new([]));
        assert!(
            read(&again, &nobody, &root.join("files/b.txt"))
                .await
                .is_ok()
        );
    }

    #[tokio::test]
    async fn always_is_not_offered_for_nearly_everything_or_for_zantos_data() {
        let (guard, root, _dir) = guard();
        let home = std::env::home_dir().unwrap();
        for folder in ["/", "/Users", "/Volumes", home.to_str().unwrap()]
            .map(PathBuf::from)
            .into_iter()
            .chain([root.clone()])
            .filter(|f| f.exists())
        {
            // An answer that wasn't offered isn't one.
            let asked = Script::new([Answer::Always]);
            assert!(
                read(&guard, &turn("1", asked.clone()), &folder)
                    .await
                    .is_err()
            );
            let Ask::File { can_always, .. } = asked.asked.lock().unwrap()[0].clone() else {
                panic!()
            };
            assert!(!can_always, "{folder:?}");
        }
        assert!(guard.settings().folders.is_empty());
        // Even if the folder around it is allowed.
        guard
            .settings
            .update(|s| s.folders.push(root.clone()))
            .unwrap();
        guard.grant("1", root.join("data"));
        let asked = Script::new([Answer::Once, Answer::Once]);
        let one = turn("1", asked.clone());
        for data in ["data", "data/settings.json", "data/new/x", "files/../data"] {
            assert!(
                read(&guard, &one, &root.join(data)).await.is_err(),
                "{data}"
            );
            let path = root.join(data);
            let change = guard.check(
                &one,
                "write_file",
                path.to_str().unwrap(),
                Access::Change,
                None,
            );
            assert!(change.await.is_err(), "{data}");
        }
        assert!(read(&guard, &one, &root.join("files")).await.is_ok());
        assert_eq!(asked.count(), 0);
    }

    #[tokio::test]
    async fn a_folder_removed_in_the_settings_is_closed_at_once() {
        let (guard, root, _dir) = guard();
        let folder = root.join("files");
        guard
            .settings
            .update(|s| {
                s.folders.push(folder.clone());
                s.context_folders.push(ContextFolder {
                    path: folder.clone(),
                    on: true,
                });
            })
            .unwrap();
        let nobody = turn("1", Script::new([]));
        assert!(read(&guard, &nobody, &folder).await.is_ok());
        guard.settings.update(|s| s.folders.clear()).unwrap();
        assert!(
            read(&guard, &nobody, &folder).await.is_ok(),
            "still a context folder"
        );
        guard
            .settings
            .update(|s| s.context_folders[0].on = false)
            .unwrap();
        assert!(read(&guard, &nobody, &folder).await.is_err());
    }

    #[tokio::test]
    async fn one_answer_counts_for_equal_questions_that_wait() {
        let (guard, root, _dir) = guard();
        let asked = Script::new([Answer::Always]);
        let one = turn("1", asked.clone());
        let paths = ["a", "b", "c"].map(|n| root.join("files").join(n));
        let all = futures::future::join_all(paths.iter().map(|p| read(&guard, &one, p))).await;
        assert!(all.iter().all(Result::is_ok));
        assert_eq!(asked.count(), 1);
    }

    #[test]
    fn nothing_hides_in_a_question() {
        assert_eq!(visible("Büro/家 a.txt", false), "Büro/家 a.txt");
        assert_eq!(visible("a\u{202e}gpj.exe\n", false), "a\\u{202e}gpj.exe\\n");
        assert_eq!(visible("a\n\tb\x1b[2J", true), "a\n\tb\\u{1b}[2J");
    }
}
