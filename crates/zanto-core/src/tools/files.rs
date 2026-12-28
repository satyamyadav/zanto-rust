//! Files and folders.

use super::shapes::{EditFile, ListDirectory, ReadFile, SearchFiles, WriteFile};
use super::{ToolError, ToolResult, ToolSet};
use crate::ask::Preview;
use crate::chat::Turn;
use crate::permissions::Access;
use std::path::{Path, PathBuf};

impl ToolSet {
    /// The path to open for a path from the model. A relative one starts at the project folder.
    pub(super) async fn open(
        &self,
        turn: &Turn,
        tool: &str,
        path: &str,
        access: Access,
        preview: Option<Preview>,
    ) -> Result<PathBuf, ToolError> {
        let path = match self.project() {
            _ if path.starts_with('~') || Path::new(path).is_absolute() => path.to_string(),
            Some(project) => project.join(path).to_string_lossy().into_owned(),
            None => return Err(ToolError::new("no folder is set, give the full path")),
        };
        self.guard.check(turn, tool, &path, access, preview).await
    }
}

fn failed(what: &str) -> impl Fn(std::io::Error) -> ToolError {
    move |e| ToolError::new(format!("{what}: {e}"))
}

const NOT_OPENED: &str = "the file could not be opened";
const NOT_SAVED: &str = "the file could not be saved";

pub(super) async fn list_directory(set: &ToolSet, turn: &Turn, a: ListDirectory) -> ToolResult {
    let path = set
        .open(turn, "list_directory", &a.path, Access::Read, None)
        .await?;
    let entries = std::fs::read_dir(path).map_err(failed("the folder could not be opened"))?;
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok())
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let slash = if e.path().is_dir() { "/" } else { "" };
            name + slash
        })
        .collect();
    names.sort();
    Ok(match names.is_empty() {
        true => "(empty folder)".into(),
        false => names.join("\n"),
    })
}

pub(super) async fn read_file(set: &ToolSet, turn: &Turn, a: ReadFile) -> ToolResult {
    let path = set
        .open(turn, "read_file", &a.path, Access::Read, None)
        .await?;
    let text = std::fs::read_to_string(path).map_err(failed(NOT_OPENED))?;
    if a.from_line.is_none() && a.lines.is_none() {
        return Ok(text);
    }
    let lines = text.lines().skip(a.from_line.unwrap_or(1).max(1) - 1);
    let lines: Vec<&str> = lines.take(a.lines.unwrap_or(usize::MAX)).collect();
    Ok(lines.join("\n"))
}

pub(super) async fn search_files(set: &ToolSet, turn: &Turn, a: SearchFiles) -> ToolResult {
    let path = set
        .open(turn, "search_files", &a.path, Access::Read, None)
        .await?;
    let pattern = globset::Glob::new(&a.pattern)
        .map_err(|e| ToolError::new(e.to_string()))?
        .compile_matcher();
    let found: Vec<String> = walkdir::WalkDir::new(&path)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file() && pattern.is_match(e.path()))
        .map(|e| e.path().display().to_string())
        .collect();
    Ok(match found.is_empty() {
        true => format!("no file matches {}", a.pattern),
        false => found.join("\n"),
    })
}

pub(super) async fn write_file(set: &ToolSet, turn: &Turn, a: WriteFile) -> ToolResult {
    let preview = Preview {
        old: None,
        new: a.content.clone(),
    };
    let path = set
        .open(turn, "write_file", &a.path, Access::Change, Some(preview))
        .await?;
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(failed(NOT_SAVED))?;
    }
    std::fs::write(&path, &a.content).map_err(failed(NOT_SAVED))?;
    Ok(format!("wrote {}", path.display()))
}

pub(super) async fn edit_file(set: &ToolSet, turn: &Turn, a: EditFile) -> ToolResult {
    let preview = Preview {
        old: Some(a.old_text.clone()),
        new: a.new_text.clone(),
    };
    let path = set
        .open(turn, "edit_file", &a.path, Access::Change, Some(preview))
        .await?;
    let text = std::fs::read_to_string(&path).map_err(failed(NOT_OPENED))?;
    match text.matches(&a.old_text).count() {
        1 => {}
        0 => return Err(ToolError::new("old_text is not in the file")),
        n => {
            return Err(ToolError::new(format!(
                "old_text is {n} times in the file, it must be there once"
            )));
        }
    }
    let text = text.replacen(&a.old_text, &a.new_text, 1);
    std::fs::write(&path, text).map_err(failed(NOT_SAVED))?;
    Ok(format!("changed {}", path.display()))
}
