use super::*;
use crate::settings::Tuning;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Answers each request with the next of these, and keeps what it got.
pub(crate) async fn server(answers: Vec<(u16, &str)>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let got: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = got.clone();
    let answers: Vec<(u16, String)> = answers.into_iter().map(|(s, b)| (s, b.into())).collect();
    tokio::spawn(async move {
        for (status, body) in answers {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 4096];
            loop {
                let n = socket.read(&mut chunk).await.unwrap();
                request.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&request).into_owned();
                let Some((head, sent)) = text.split_once("\r\n\r\n") else {
                    continue;
                };
                let length = head
                    .lines()
                    .find_map(|l| {
                        l.to_lowercase()
                            .strip_prefix("content-length:")?
                            .trim()
                            .parse()
                            .ok()
                    })
                    .unwrap_or(0usize);
                if sent.len() >= length || n == 0 {
                    seen.lock().unwrap().push(text);
                    break;
                }
            }
            let head = format!("HTTP/1.1 {status} X\r\nConnection: close\r\n\r\n");
            socket.write_all((head + &body).as_bytes()).await.unwrap();
        }
    });
    (address, got)
}

fn request() -> ModelRequest {
    ModelRequest {
        model: "m".into(),
        system: "s".into(),
        messages: vec![ChatMessage::user("hi")],
        tools: vec![crate::models::GenaiTool::new("look")],
        options: Tuning::default(),
        window: 8192,
    }
}

async fn all(address: &str) -> Vec<Result<ModelEvent, ChatError>> {
    match OllamaClient::new(address).stream(request()).await {
        Ok(stream) => stream.collect().await,
        Err(e) => vec![Err(e)],
    }
}

#[tokio::test]
async fn chat_with_thinking_and_tools_and_the_window_is_always_sent() {
    let body = concat!(
        r#"{"message":{"content":"","thinking":"hm"},"done":false}"#,
        "\n",
        r#"{"message":{"content":"Hi","tool_calls":[{"id":"c1","function":{"name":"look","arguments":{"a":1}}}]},"done":false}"#,
        "\n",
        r#"{"message":{"content":""},"done":true,"prompt_eval_count":5,"eval_count":2}"#,
        "\n",
    );
    let (address, got) = server(vec![(200, body)]).await;
    let events: Vec<ModelEvent> = all(&address)
        .await
        .into_iter()
        .map(Result::unwrap)
        .collect();
    assert!(matches!(&events[0], ModelEvent::Thinking(t) if t == "hm"));
    assert!(matches!(&events[1], ModelEvent::Text(t) if t == "Hi"));
    assert!(matches!(&events[2], ModelEvent::ToolCalls(c) if c[0].fn_arguments["a"] == 1));
    assert!(
        matches!(&events[3], ModelEvent::Done { usage: Some(u) } if u.prompt_tokens == Some(5))
    );
    let sent = got.lock().unwrap()[0].clone();
    for part in [
        r#""num_ctx":8192"#,
        r#""truncate":false"#,
        r#""shift":false"#,
        r#""think":false"#,
    ] {
        assert!(sent.contains(part), "{part}: {sent}");
    }
}

#[tokio::test]
async fn missing_model_too_long_cut_off_and_not_running() {
    let code = async |status, body| {
        let (address, _) = server(vec![(status, body)]).await;
        all(&address).await.pop().unwrap().unwrap_err().code
    };
    assert_eq!(
        code(404, r#"{"error":"model 'm' not found"}"#).await,
        ErrorCode::NoModel
    );
    let long =
        r#"{"error":"request (3016 tokens) exceeds the available context size (2048 tokens)"}"#;
    assert_eq!(code(400, long).await, ErrorCode::TooLong);
    assert_eq!(code(503, "{}").await, ErrorCode::Busy);
    let cut = "{\"message\":{\"content\":\"Hal\"},\"done\":false}\n";
    assert_eq!(code(200, cut).await, ErrorCode::Offline);
    let gone = all("http://127.0.0.1:1").await.pop().unwrap().unwrap_err();
    assert_eq!(gone.code, ErrorCode::NotRunning);
}

#[tokio::test]
async fn a_model_that_grew_too_big_is_unloaded() {
    let running = r#"{"models":[{"name":"m","size":12000000000}]}"#;
    let (address, got) = server(vec![(200, running), (200, "{}")]).await;
    let client = OllamaClient::new(&address);
    assert!(client.unload_above("m", MEMORY_LIMIT).await.unwrap());
    assert!(got.lock().unwrap()[1].contains(r#""keep_alive":0"#));
}

#[tokio::test]
async fn what_is_meant_for_this_computer_never_goes_through_a_proxy() {
    const AGAIN: &str = "ZANTO_TEST_PROXY";
    if std::env::var_os(AGAIN).is_none() {
        // The proxy is a variable of the whole process: in one of its own.
        let name = "what_is_meant_for_this_computer_never_goes_through_a_proxy";
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args([name, "--nocapture"])
            .env(AGAIN, "1")
            .env("http_proxy", "http://127.0.0.1:1")
            .env_remove("no_proxy")
            .env_remove("NO_PROXY")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&run.stderr);
        assert!(run.status.success(), "{said}");
        return;
    }
    let (address, _) = server(vec![(200, "{}")]).await;
    assert!(OllamaClient::new(&address).look("m").await.is_ok());
    // Elsewhere a proxy may be the only way.
    let away = OllamaClient::new("http://a.example").look("m").await;
    assert_eq!(away.unwrap_err().code, ErrorCode::NotRunning);
}

/// By hand, with the Ollama of this computer: `cargo test -- --ignored real_ollama`.
#[tokio::test]
#[ignore]
async fn real_ollama() {
    let client = OllamaClient::new(super::super::OLLAMA_ADDRESS);
    let models = client.models().await.unwrap();
    println!("{models:?}");
    let mut req = request();
    req.model = std::env::var("MODEL").unwrap();
    req.messages = vec![ChatMessage::user("Say OK.")];
    req.tools.clear();
    let events: Vec<_> = client.stream(req).await.unwrap().collect().await;
    println!("{events:?}");
}
