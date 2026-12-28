//! Shell commands: only if switched on, and only after a yes to each one.

use super::shapes::RunCommand;
use super::{ToolError, ToolResult, ToolSet};
use crate::ask::{Answer, Ask};
use crate::chat::Turn;
use std::path::PathBuf;

pub(super) async fn run(set: &ToolSet, turn: &Turn, a: RunCommand) -> ToolResult {
    let folder = a
        .folder
        .map(PathBuf::from)
        .or_else(|| set.project())
        .or_else(std::env::home_dir)
        .ok_or_else(|| ToolError::new("no folder is set"))?;
    let ask = Ask::Command {
        command: a.command.clone(),
        folder: folder.display().to_string(),
    };
    if turn.interactor.ask(Some(turn), ask).await != Answer::Run {
        return Err(ToolError::new("the user didn't allow it"));
    }
    let failed = |e: String| ToolError::new(format!("the command could not run: {e}"));
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new("sh")
            .args(["-c", &a.command])
            .current_dir(folder)
            .output()
    })
    .await
    .map_err(|e| failed(e.to_string()))?
    .map_err(|e| failed(e.to_string()))?;

    turn.flags.set_outside();
    let mut result = format!("exit {}", output.status.code().unwrap_or(-1));
    for (title, text) in [("", output.stdout), ("[stderr]\n", output.stderr)] {
        let text = String::from_utf8_lossy(&text);
        if !text.is_empty() {
            result.push_str(&format!("\n{title}{}", text.trim_end()));
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::super::testing::{Script, turn};
    use super::*;
    use crate::models::ModelInfo;
    use crate::permissions::PermissionGuard;
    use crate::settings::SettingsFile;
    use serde_json::json;
    use std::sync::Arc;

    #[tokio::test]
    async fn every_command_asks() {
        let dir = tempfile::tempdir().unwrap();
        let file = SettingsFile::open(dir.path().join("settings.json"));
        file.update(|s| s.commands_enabled = true).unwrap();
        let guard = Arc::new(PermissionGuard::new(Arc::new(file)));
        let set = ToolSet::for_chat(guard, &ModelInfo::default(), vec![], |_| false);
        let asked = Script::new([Answer::Run, Answer::Always]);
        let turn = turn("1", asked.clone());
        let args = json!({"command": "echo hi", "folder": dir.path()});
        let first = set.run(&turn, "run_command", args.clone()).await;
        assert_eq!(first, Ok("exit 0\nhi".into()));
        assert!(turn.flags.outside());
        // "Always" isn't an answer to this question.
        assert!(set.run(&turn, "run_command", args).await.is_err());
        assert_eq!(asked.count(), 2);
    }
}
