//! Which files the assistant's tools may touch.

use crate::ask::{Answer, Ask, Preview};
use crate::chat::Turn;
use crate::settings::{Settings, SettingsFile};
use crate::tools::ToolError;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    Read,
    /// Always asks.
    Change,
}

/// One for the whole program. Folders that are allowed for good are read from the settings
/// each time, so removing one there counts at once.
pub struct PermissionGuard {
    settings: Arc<SettingsFile>,
    /// Reading, in one chat, until zanto closes: the chat, and a file or folder.
    granted: Mutex<Vec<(String, PathBuf)>>,
    /// One question at a time, so that one answer also counts for equal ones that wait.
    asking: tokio::sync::Mutex<()>,
}

impl PermissionGuard {
    pub fn new(settings: Arc<SettingsFile>) -> Self {
        PermissionGuard {
            settings,
            granted: Mutex::default(),
            asking: tokio::sync::Mutex::default(),
        }
    }

    pub fn settings(&self) -> Settings {
        self.settings.get()
    }

    /// The path to open: only this one, never the text from the model. Asks the user if needed.
    /// `preview`: what a change would do.
    pub async fn check(
        &self,
        turn: &Turn,
        tool: &str,
        path: &str,
        access: Access,
        preview: Option<Preview>,
    ) -> Result<PathBuf, ToolError> {
        let path = resolve(path);
        let free = || access == Access::Read && self.may_read(&turn.chat_id, &path);
        if free() {
            return Ok(path);
        }
        let _one = self.asking.lock().await;
        if free() {
            return Ok(path);
        }
        let folder = match path.is_dir() {
            true => path.clone(),
            false => path.parent().unwrap_or(&path).to_path_buf(),
        };
        let ask = Ask::File {
            tool: tool.into(),
            access,
            path: path.display().to_string(),
            folder: folder.display().to_string(),
            can_always: access == Access::Read,
            preview,
        };
        match (turn.interactor.ask(Some(turn), ask).await, access) {
            (Answer::Once, _) => {}
            (Answer::Chat, Access::Read) => self.grant(&turn.chat_id, path.clone()),
            (Answer::Always, Access::Read) => {
                self.settings
                    .update(|s| s.folders.push(folder))
                    .map_err(ToolError::new)?;
            }
            _ => return Err(ToolError::new("the user didn't allow it")),
        }
        Ok(path)
    }

    /// The user attached this file, or allowed it in this chat.
    pub fn grant(&self, chat_id: &str, path: PathBuf) {
        self.granted.lock().unwrap().push((chat_id.into(), path));
    }

    pub fn forget_chat(&self, chat_id: &str) {
        self.granted.lock().unwrap().retain(|(c, _)| c != chat_id);
    }

    fn may_read(&self, chat_id: &str, path: &Path) -> bool {
        let s = self.settings();
        let project = s.project_folder.iter().map(|p| &p.path);
        let context = s.context_folders.iter().filter(|c| c.on).map(|c| &c.path);
        s.folders
            .iter()
            .chain(project)
            .chain(context)
            .any(|folder| path.starts_with(resolve(&folder.to_string_lossy())))
            || self
                .granted
                .lock()
                .unwrap()
                .iter()
                .any(|(chat, allowed)| chat == chat_id && path.starts_with(allowed))
    }
}

/// Expands a leading `~` to the user's home directory.
fn expand_tilde(path: &str) -> String {
    if path == "~" || path.starts_with("~/") || path.starts_with("~\\") {
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap_or_else(|_| ".".to_string());
        format!("{}{}", home, &path[1..])
    } else {
        path.to_string()
    }
}

/// Resolves a path to canonical absolute form. For paths that don't exist yet
/// (e.g. a file about to be written), canonicalizes the parent and appends the filename.
fn resolve(path: &str) -> PathBuf {
    let expanded = expand_tilde(path);
    let p = PathBuf::from(&expanded);
    if let Ok(c) = std::fs::canonicalize(&p) {
        return c;
    }
    if let (Some(parent), Some(name)) = (p.parent(), p.file_name()) {
        let base = if parent == Path::new("") {
            std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
        } else if let Ok(c) = std::fs::canonicalize(parent) {
            c
        } else {
            parent.to_path_buf()
        };
        return base.join(name);
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::testing::{Script, turn};
    use tempfile::TempDir;

    fn guard(dir: &TempDir) -> PermissionGuard {
        PermissionGuard::new(Arc::new(SettingsFile::open(
            dir.path().join("settings.json"),
        )))
    }

    #[test]
    fn a_tilde_is_the_home_folder() {
        let home = std::env::var("HOME").unwrap();
        assert!(resolve("~/some_nonexistent_path_xyz").starts_with(home));
    }

    #[tokio::test]
    async fn an_answer_counts_as_far_as_it_says() {
        let dir = TempDir::new().unwrap();
        let guard = guard(&dir);
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "x").unwrap();
        let path = file.to_str().unwrap();
        // How many questions two reads and two changes in chat "1" cause, and a read in "2".
        for (answer, reads, other) in [
            (Answer::Once, 2, 1),
            (Answer::Chat, 1, 1),
            (Answer::Always, 1, 0),
        ] {
            let asked = Script::new([answer.clone(), answer.clone()]);
            let one = turn("1", asked.clone());
            for _ in 0..2 {
                guard
                    .check(&one, "read_file", path, Access::Read, None)
                    .await
                    .unwrap();
            }
            assert_eq!(asked.count(), reads, "{answer:?}");
            let asked = Script::new([Answer::Once]);
            let two = turn("2", asked.clone());
            let read = guard.check(&two, "read_file", path, Access::Read, None);
            read.await.unwrap();
            assert_eq!(asked.count(), other, "{answer:?}");

            // A change asks each time, whatever was allowed, and "Always" isn't an answer to it.
            let asked = Script::new([Answer::Once, Answer::Always, Answer::No]);
            let one = turn("1", asked.clone());
            for good in [true, false, false] {
                let change = guard.check(&one, "write_file", path, Access::Change, None);
                assert_eq!(change.await.is_ok(), good);
            }
            assert_eq!(asked.count(), 3);
            guard.forget_chat("1");
        }
    }

    #[tokio::test]
    async fn a_folder_removed_in_the_settings_is_closed_at_once() {
        let dir = TempDir::new().unwrap();
        let guard = guard(&dir);
        let folder = dir.path().to_path_buf();
        let path = folder.to_str().unwrap();
        guard
            .settings
            .update(|s| s.folders.push(folder.clone()))
            .unwrap();
        let nobody = turn("1", Script::new([Answer::No]));
        let read = || guard.check(&nobody, "list_directory", path, Access::Read, None);
        assert!(read().await.is_ok());
        guard.settings.update(|s| s.folders.clear()).unwrap();
        assert!(read().await.is_err());
    }
}
