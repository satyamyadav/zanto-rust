//! The program against a small fake Ollama of its own: no model is needed.
use assert_cmd::Command;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use tempfile::TempDir;

/// Answers every question with "PONG". Returns its address.
fn fake_ollama() -> String {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in server.incoming().map_while(Result::ok) {
            let mut head = BufReader::new(stream.try_clone().unwrap());
            let (mut first, mut line, mut length) = (String::new(), String::new(), 0);
            head.read_line(&mut first).unwrap();
            while head.read_line(&mut line).unwrap() > 2 {
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                line.clear();
            }
            head.read_exact(&mut vec![0; length]).unwrap();
            let body = if first.contains("/api/chat") {
                "{\"message\":{\"content\":\"PONG\"}}\n{\"done\":true}\n"
            } else {
                "{}"
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    address
}

struct Harness {
    folder: TempDir,
    home: TempDir,
}

impl Harness {
    fn new() -> Self {
        let h = Harness {
            folder: TempDir::new().unwrap(),
            home: TempDir::new().unwrap(),
        };
        let settings = serde_json::json!({
            "version": 1,
            "assistant": {"on": true, "provider": "ollama", "model": "fake"},
            "providers": {"ollama": {"address": fake_ollama()}},
        });
        std::fs::write(h.settings(), settings.to_string()).unwrap();
        h
    }

    fn settings(&self) -> std::path::PathBuf {
        self.home.path().join("settings.json")
    }

    fn run(&self, args: &[&str]) -> (Option<i32>, String, String) {
        let mut cmd = Command::cargo_bin("zanto").unwrap();
        let out = cmd
            .current_dir(self.folder.path())
            .env("ZANTO_HOME", self.home.path())
            .env("ZANTO_DB", self.home.path().join("zanto.db"))
            .args(args)
            .output()
            .unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        (out.status.code(), text(&out.stdout), text(&out.stderr))
    }
}

#[test]
fn without_a_model_it_says_so_and_saves_nothing() {
    let h = Harness::new();
    std::fs::remove_file(h.settings()).unwrap();
    let refused = |args: &[&str], text: &str| {
        let (code, _, said) = h.run(args);
        assert_eq!(code, Some(2), "{args:?}");
        assert!(said.contains(text), "{said}");
    };
    refused(&["hello"], "No model is set up.");
    refused(
        &["--provider", "groq", "--model", "x", "hello"],
        "ollama, anthropic",
    );
    refused(&["--model", "x", "hello"], "--provider");
    assert_eq!(std::fs::read_dir(h.folder.path()).unwrap().count(), 0);
}

#[test]
fn a_question_is_answered_and_its_session_handled() {
    let h = Harness::new();
    let (code, out, err) = h.run(&["ping"]);
    assert_eq!((code, out.as_str()), (Some(0), "PONG\n"), "{err}");
    assert_eq!(std::fs::read_dir(h.folder.path()).unwrap().count(), 0);

    let (code, _, err) = h.run(&["-s", "nothing", "ping"]);
    assert_eq!(code, Some(2), "{err}");

    // Without a terminal nothing is deleted without --yes.
    let (code, _, err) = h.run(&["sessions", "clear"]);
    assert_eq!(code, Some(1), "{err}");
    assert!(err.contains("Delete 1 session(s)?"), "{err}");
    let (code, out, _) = h.run(&["sessions", "clear", "--yes"]);
    assert_eq!((code, out.as_str()), (Some(0), "Deleted 1 session(s).\n"));
    assert_eq!(h.run(&["sessions", "list"]).1, "No sessions found.\n");
}
