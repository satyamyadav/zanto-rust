use crate::chat::ErrorCode;
use crate::models::{ChatMessage, CloudClient, ModelClient, ModelEvent, ModelRequest, Provider};
use crate::settings::Tuning;
use futures::StreamExt;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

type Seen = Arc<Mutex<Vec<String>>>;

/// Answers by path, and keeps each request.
fn server(answer: fn(&str) -> (u16, String, String)) -> (String, Seen) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let seen: Seen = Arc::default();
    let kept = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut start = [0; 65536];
            let n = stream.read(&mut start).unwrap();
            let request = String::from_utf8_lossy(&start[..n]).into_owned();
            let path = request.split(' ').nth(1).unwrap_or_default().to_string();
            kept.lock().unwrap().push(request);
            let (status, head, body) = answer(&path);
            let length = body.len();
            let all = format!(
                "HTTP/1.1 {status} X\r\n{head}Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
            );
            let _ = stream.write_all(all.as_bytes());
        }
    });
    (address, seen)
}

fn request() -> ModelRequest {
    ModelRequest {
        model: "local/m".into(),
        system: "s".into(),
        messages: vec![ChatMessage::user("hello")],
        tools: Vec::new(),
        options: Tuning::default(),
        window: 4096,
    }
}

async fn said(client: &CloudClient) -> Result<String, ErrorCode> {
    let mut events = client.stream(request()).await.map_err(|e| e.code)?;
    let mut text = String::new();
    while let Some(event) = events.next().await {
        if let ModelEvent::Text(t) = event.map_err(|e| e.code)? {
            text.push_str(&t);
        }
    }
    Ok(text)
}

fn openai(path: &str) -> (u16, String, String) {
    let body = match path {
        "/v1/models" => r#"{"data":[{"id":"local/m","max_model_len":8192},{"id":"other"}]}"#.into(),
        "/v1/chat/completions" => concat!(
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"hi\"}}]}\n\n",
            "data: [DONE]\n\n"
        )
        .into(),
        _ => return (404, String::new(), "{}".into()),
    };
    (200, String::new(), body)
}

#[tokio::test]
async fn an_openai_server_is_listed_and_answers_with_the_key_as_a_header_only() {
    let (address, seen) = server(openai);
    let client = CloudClient::server(&address, Some("key-123".into()));
    let models = client.models().await.unwrap();
    assert_eq!(
        (models[0].name.as_str(), models[0].window, models.len()),
        ("local/m", Some(8192), 2)
    );
    assert_eq!(said(&client).await, Ok("hi".into()));
    let seen = seen.lock().unwrap();
    let chat = seen
        .iter()
        .find(|r| r.starts_with("POST /v1/chat/"))
        .unwrap();
    assert!(chat.contains("authorization: Bearer key-123"));
    for request in seen.iter() {
        let (head, body) = request.split_once("\r\n\r\n").unwrap();
        assert!(!body.contains("key-123") && !head.lines().next().unwrap().contains("key-123"));
    }
}

#[tokio::test]
async fn a_redirect_is_never_followed() {
    static ELSEWHERE: Mutex<String> = Mutex::new(String::new());
    let (elsewhere, reached) = server(openai);
    *ELSEWHERE.lock().unwrap() = elsewhere;
    let (address, _) = server(|path| {
        let to = format!("Location: {}{path}\r\n", ELSEWHERE.lock().unwrap());
        (307, to, String::new())
    });
    let client = CloudClient::server(&address, Some("key-123".into()));
    assert!(client.models().await.is_err());
    assert!(said(&client).await.is_err());
    let ollama = crate::models::OllamaClient::new(&address);
    assert!(ollama.show("m").await.is_err());
    assert!(reached.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_refusal_doesnt_tell_the_key_and_a_missing_server_is_said() {
    let (address, _) = server(|_| {
        let body = r#"{"error":{"message":"wrong key key-123 given"}}"#;
        (401, String::new(), body.into())
    });
    let client = CloudClient::server(&address, Some("key-123".into()));
    let mut events = client.stream(request()).await.unwrap();
    let error = loop {
        if let Err(e) = events.next().await.unwrap() {
            break e;
        }
    };
    assert_eq!(
        (error.code, error.provider),
        (ErrorCode::BadKey, Some(Provider::Server))
    );
    assert!(!format!("{error:?}").contains("key-123"), "{error:?}");
    let gone = CloudClient::server("http://127.0.0.1:1", None);
    assert_eq!(gone.models().await.unwrap_err().code, ErrorCode::NotRunning);
}

#[tokio::test]
async fn ollama_behind_the_openai_api_still_names_its_online_models() {
    let (address, _) = server(|path| {
        let body = match path {
            "/v1/models" => r#"{"data":[{"id":"a"},{"id":"b:cloud"}]}"#,
            "/api/tags" => r#"{"models":[{"name":"a"},{"name":"b:cloud","remote_host":"x"}]}"#,
            _ => r#"{"remote_host":"https://x"}"#,
        };
        (200, String::new(), body.into())
    });
    let client = CloudClient::server(&address, None);
    let remote: Vec<bool> = client
        .models()
        .await
        .unwrap()
        .iter()
        .map(|m| m.remote)
        .collect();
    assert_eq!(remote, [false, true]);
    assert!(super::server::passes_on(&address, "b:cloud").await.unwrap());
    let (plain, _) = server(openai);
    assert!(!super::server::passes_on(&plain, "local/m").await.unwrap());
}
