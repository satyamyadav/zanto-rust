/// End-to-end CLI tests. All but the first need Ollama on this computer, with the model
/// named in `ZANTO_TEST_MODEL`, and are skipped by plain `cargo test`.
///
/// Run with: `ZANTO_TEST_MODEL=… cargo test -p zanto-cli -- --include-ignored`
use assert_cmd::Command;
use std::fs;
use tempfile::TempDir;

struct Harness {
    workspace: TempDir,
    db_dir: TempDir,
}

impl Harness {
    fn new() -> Self {
        let workspace = TempDir::new().unwrap();
        let db_dir = TempDir::new().unwrap();

        let settings = serde_json::json!({
            "version": 1,
            "assistant": {"on": true, "provider": "ollama",
                          "model": std::env::var("ZANTO_TEST_MODEL").unwrap_or_default()},
            "commands_enabled": true,
            "folders": [workspace.path()],
            "project_folder": {"path": workspace.path(), "trusted": null}
        });
        let file = workspace.path().join("settings.json");
        fs::write(file, settings.to_string()).unwrap();

        Self { workspace, db_dir }
    }

    fn db_path(&self) -> String {
        self.db_dir
            .path()
            .join("test.db")
            .to_str()
            .unwrap()
            .to_string()
    }

    fn cmd(&self) -> Command {
        let mut cmd = Command::cargo_bin("zanto").unwrap();
        cmd.current_dir(self.workspace.path())
            .env("ZANTO_DB", self.db_path())
            .env("ZANTO_HOME", self.workspace.path())
            // Yes to the one question that a change or a command asks.
            .write_stdin("y\n");
        cmd
    }

    fn stdout(&self, args: &[&str]) -> String {
        let out = self.cmd().args(args).output().unwrap();
        assert!(
            out.status.success(),
            "exit {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    }
}

#[test]
fn without_a_model_it_says_so_and_saves_nothing() {
    let h = Harness::new();
    fs::remove_file(h.workspace.path().join("settings.json")).unwrap();
    let refused = |args: &[&str], text: &str| {
        let out = h.cmd().args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(said.contains(text), "{said}");
    };
    refused(&["hello"], "No model is set up.");
    refused(
        &["--provider", "groq", "--model", "x", "hello"],
        "ollama, anthropic",
    );
    refused(&["--model", "x", "hello"], "--provider");
    assert_eq!(fs::read_dir(h.workspace.path()).unwrap().count(), 0);
}

#[test]
#[ignore]
fn one_shot_returns_output() {
    let h = Harness::new();
    let out = h.stdout(&["say the word PONG and nothing else"]);
    assert!(
        out.to_uppercase().contains("PONG"),
        "expected PONG in output, got:\n{out}"
    );
}

#[test]
#[ignore]
fn list_directory_tool_used() {
    let h = Harness::new();
    fs::write(h.workspace.path().join("probe.txt"), "sentinel").unwrap();

    let out = h.stdout(&["list all files in the current working directory"]);
    assert!(
        out.to_lowercase().contains("probe"),
        "expected 'probe' in output, got:\n{out}"
    );
}

#[test]
#[ignore]
fn write_file_creates_file() {
    let h = Harness::new();
    let target = h.workspace.path().join("result.txt");

    h.stdout(&["write the text HELLO to result.txt"]);

    assert!(target.exists(), "result.txt was not created");
    let content = fs::read_to_string(&target).unwrap();
    assert!(
        content.to_uppercase().contains("HELLO"),
        "expected HELLO in file, got: {content}"
    );
}

#[test]
#[ignore]
fn session_persists_across_runs() {
    let h = Harness::new();

    h.stdout(&["please remember the number 7741 for me"]);

    // Get the session id from the list
    let list = h.stdout(&["sessions", "list"]);
    let session_id = list
        .lines()
        .nth(2)
        .and_then(|line| line.split_whitespace().next())
        .unwrap_or("")
        .to_string();
    assert!(!session_id.is_empty(), "no session id in:\n{list}");

    let second = h.stdout(&[
        "--session",
        &session_id,
        "what number did I ask you to remember?",
    ]);
    assert!(
        second.contains("7741"),
        "expected 7741 in answer, got:\n{second}"
    );
}

#[test]
#[ignore]
fn new_flag_starts_fresh_session() {
    let h = Harness::new();

    h.stdout(&["hello"]);
    h.stdout(&["--new", "hello again"]);

    let list = h.stdout(&["sessions", "list"]);
    let session_count = list
        .lines()
        .skip(2)
        .filter(|l| !l.trim().is_empty())
        .count();
    assert!(session_count >= 2, "expected >= 2 sessions, got:\n{list}");
}

#[test]
#[ignore]
fn edit_file_modifies_content() {
    let h = Harness::new();
    let file = h.workspace.path().join("edit_target.txt");
    fs::write(&file, "the original line\nsome other content\n").unwrap();

    h.stdout(&["Use the edit_file tool to edit edit_target.txt: \
         replace the exact string 'the original line' with 'the modified line'"]);

    let content = fs::read_to_string(&file).unwrap();
    assert!(
        content.contains("the modified line"),
        "expected file to contain 'the modified line', got:\n{content}"
    );
    assert!(
        !content.contains("the original line"),
        "expected 'the original line' to be removed, got:\n{content}"
    );
}

#[test]
#[ignore]
fn shell_runs_command() {
    let h = Harness::new();

    let out = h.stdout(&["run the shell command: echo zanto-shell-test"]);
    assert!(
        out.contains("zanto-shell-test"),
        "expected 'zanto-shell-test' in output, got:\n{out}"
    );
}
