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
            let length = match head.contains("Content-Length") {
                true => String::new(),
                false => format!("Content-Length: {}\r\n", body.len()),
            };
            let all =
                format!("HTTP/1.1 {status} X\r\n{head}{length}Connection: close\r\n\r\n{body}");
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

/// The library reads "::" and endings like "-high" in a name. Then another model would answer
/// than the one that was looked at, and that one may run on Ollama's servers.
#[tokio::test]
async fn the_model_that_was_looked_at_is_the_one_that_is_asked() {
    for model in ["big-cloud-high", "x::big", "phi-none"] {
        let (address, seen) = server(openai);
        let client = CloudClient::server(&address, None);
        let asked = ModelRequest {
            model: model.into(),
            ..request()
        };
        let events = client.stream(asked).await.unwrap();
        let _: Vec<_> = events.collect().await;
        let seen = seen.lock().unwrap();
        let body = seen[0].split_once("\r\n\r\n").unwrap().1;
        let body: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["model"], model);
        assert!(body["reasoning_effort"].is_null(), "{body}");
    }
}

#[tokio::test]
async fn if_a_server_here_cant_say_where_a_model_runs_nothing_is_sent() {
    let (failing, _) = server(|_| (500, String::new(), "{}".into()));
    assert!(super::server::passes_on(&failing, "m").await.is_err());
    // Cut off in the middle.
    let (cut, _) = server(|_| (200, "Content-Length: 999\r\n".into(), "{".into()));
    assert!(super::server::passes_on(&cut, "m").await.is_err());
    // Not Ollama: it wants its key, or knows no such page.
    let (other, _) = server(|_| (401, String::new(), "{}".into()));
    assert!(!super::server::passes_on(&other, "m").await.unwrap());
}

/// Ollama may pass such a name on without saying so.
#[tokio::test]
async fn a_name_that_says_cloud_is_online_whatever_the_server_says() {
    let (address, _) = server(|_| (200, String::new(), "{}".into()));
    for model in ["glm-5:cloud", "gpt-oss:120b-cloud"] {
        assert!(super::server::passes_on(&address, model).await.unwrap());
        let ollama = crate::models::OllamaClient::new(&address);
        assert!(ollama.look(model).await.unwrap().remote, "{model}");
    }
}

#[tokio::test]
async fn a_list_that_repeats_itself_or_never_ends_does_no_harm() {
    let (address, _) = server(|path| match path {
        "/v1/models" => {
            let long = "x".repeat(5000);
            let all = format!(r#"{{"data":[{{"id":"a"}},{{"id":"a"}},{{"id":"{long}"}}]}}"#);
            (200, String::new(), all)
        }
        _ => (404, String::new(), "{}".into()),
    });
    let models = CloudClient::server(&address, None).models().await.unwrap();
    let names: Vec<_> = models.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["a"], "the window can't show the same one twice");
    let (huge, _) = server(|_| {
        let body = format!(r#"{{"data":[], "x":"{}"}}"#, "x".repeat(20_000_000));
        (200, String::new(), body)
    });
    assert!(CloudClient::server(&huge, None).models().await.is_err());
}

/// An answer that waited for its turn has the old address, but would read the new key.
#[tokio::test]
async fn a_key_goes_only_to_the_address_it_was_saved_for() {
    use crate::{keys, models::client_for, settings::Settings};
    let (old, seen) = server(openai);
    let at = |address: &str| {
        let mut s = Settings::default();
        let o = s.providers.entry(Provider::Server).or_default();
        (o.address, o.key_saved) = (Some(address.into()), true);
        s
    };
    keys::known_for_tests(
        Provider::Server,
        &keys::bound("https://new.example", "new-key"),
    );
    let client = client_for(&at(&old), Provider::Server).unwrap();
    client.models().await.unwrap();
    assert!(!seen.lock().unwrap().iter().any(|r| r.contains("new-key")));
    assert_eq!(
        keys::read_for("https://new.example").as_deref(),
        Some("new-key")
    );
    assert_eq!(keys::read_for("https://new.example/v1"), None);
}
