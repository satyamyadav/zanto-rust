//! Ollama, with a client of its own: only so the window can be set (`num_ctx`), and nothing is
//! cut without a word (02 section 3.3).

use super::{ModelClient, ModelEvent, ModelInfo, ModelRequest, ModelStream, Provider, ToolCall};
use crate::chat::{ChatError, ErrorCode};
use async_trait::async_trait;
use futures::StreamExt;
use genai::chat::{Binary, BinarySource, ChatMessage, ChatRole, ContentPart, Usage};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::time::Duration;

/// A loaded model that grew above this is unloaded after the answer: memory grows with each
/// question, and a 16 GB Mac must stay usable.
pub const MEMORY_LIMIT: u64 = 10_500_000_000;

pub struct OllamaClient {
    address: String,
    http: reqwest::Client,
}

fn error(code: ErrorCode, detail: impl Into<String>) -> ChatError {
    ChatError::new(code, Some(Provider::Ollama), detail)
}

fn refused(status: u16, message: &str) -> ChatError {
    let lower = message.to_lowercase();
    let code = if lower.contains("context size") || lower.contains("too long") {
        ErrorCode::TooLong
    } else if status == 404 || lower.contains("not found") {
        ErrorCode::NoModel
    } else if status == 429 || status >= 500 {
        ErrorCode::Busy
    } else {
        ErrorCode::Other
    };
    let message: String = message.chars().take(250).collect();
    error(code, format!("HTTP {status}: {message}"))
}

impl OllamaClient {
    pub fn new(address: &str) -> Self {
        let address = address.trim().trim_end_matches('/').to_string();
        let mut http = reqwest::Client::builder().connect_timeout(Duration::from_secs(10));
        // A proxy would take what is meant for this computer out of it.
        if crate::settings::is_here(&address) {
            http = http.no_proxy();
        }
        OllamaClient {
            address,
            http: http.build().expect("the HTTP client starts"),
        }
    }

    async fn call(&self, path: &str, body: Option<Value>) -> Result<reqwest::Response, ChatError> {
        let url = format!("{}{path}", self.address);
        let request = match body {
            Some(body) => self
                .http
                .post(url)
                .header("content-type", "application/json")
                .body(body.to_string()),
            None => self.http.get(url),
        };
        let response = request.send().await.map_err(|e| match e.is_connect() {
            true => error(ErrorCode::NotRunning, "no connection"),
            false => error(ErrorCode::Offline, "the connection was lost"),
        })?;
        let status = response.status().as_u16();
        if status < 300 {
            return Ok(response);
        }
        let body: Value =
            serde_json::from_slice(&response.bytes().await.unwrap_or_default()).unwrap_or_default();
        Err(refused(status, body["error"].as_str().unwrap_or_default()))
    }

    async fn json(&self, path: &str, body: Option<Value>) -> Result<Value, ChatError> {
        let response = self.call(path, body).await?;
        let bytes = response.bytes().await;
        bytes
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or_else(|| error(ErrorCode::Other, "the answer could not be read"))
    }

    /// The largest window and what the model can do.
    pub async fn show(&self, model: &str) -> Result<ModelInfo, ChatError> {
        let found = self
            .json("/api/show", Some(json!({"model": model})))
            .await?;
        let window = found["model_info"].as_object().and_then(|info| {
            let mut entries = info.iter();
            let (_, n) = entries.find(|(k, _)| k.ends_with(".context_length"))?;
            n.as_u64().map(|n| n as usize)
        });
        let can = |what: &str| {
            let all = found["capabilities"].as_array();
            all.map(|all| all.iter().any(|c| c == what))
        };
        Ok(ModelInfo {
            name: model.into(),
            window,
            tools: can("tools"),
            images: can("vision"),
            size_bytes: None,
            remote: found["remote_host"].as_str().is_some_and(|h| !h.is_empty()),
        })
    }

    /// What must be known before anything is sent: a model may run on Ollama's own servers.
    /// If it can't be found out, nothing may be sent.
    pub async fn look(&self, model: &str) -> Result<ModelInfo, ChatError> {
        tokio::time::timeout(Duration::from_secs(10), self.show(model))
            .await
            .unwrap_or_else(|_| Err(error(ErrorCode::Offline, "no answer about the model")))
    }

    /// Download a model. `progress`: bytes done and in all. Dropping this stops it.
    pub async fn pull(&self, model: &str, progress: impl Fn(u64, u64)) -> Result<(), ChatError> {
        let response = self
            .call("/api/pull", Some(json!({"model": model})))
            .await?;
        let mut lines = lines(response);
        while let Some(line) = lines.next().await {
            let line = line?;
            if let Some(message) = line["error"].as_str() {
                return Err(refused(500, message));
            }
            if line["status"] == "success" {
                return Ok(());
            }
            if let (Some(done), Some(total)) = (line["completed"].as_u64(), line["total"].as_u64())
            {
                progress(done, total);
            }
        }
        Err(error(ErrorCode::Offline, "the download was cut off"))
    }

    /// Unload the model if it holds more memory than `limit`. It loads again when needed.
    pub async fn unload_above(&self, model: &str, limit: u64) -> Result<bool, ChatError> {
        let running = self.json("/api/ps", None).await?;
        let big = running["models"].as_array().is_some_and(|all| {
            all.iter()
                .any(|m| m["name"] == model && m["size"].as_u64() > Some(limit))
        });
        if big {
            self.call(
                "/api/generate",
                Some(json!({"model": model, "keep_alive": 0})),
            )
            .await?;
        }
        Ok(big)
    }
}

/// One JSON value per line.
fn lines(
    response: reqwest::Response,
) -> futures::stream::BoxStream<'static, Result<Value, ChatError>> {
    let start = (response, Vec::<u8>::new());
    futures::stream::unfold(Some(start), |state| async {
        let (mut response, mut held) = state?;
        loop {
            if let Some(end) = held.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = held.drain(..=end).collect();
                if line.len() == 1 {
                    continue;
                }
                let value = serde_json::from_slice(&line)
                    .map_err(|_| error(ErrorCode::Other, "the answer could not be read"));
                return Some((value, Some((response, held))));
            }
            match response.chunk().await {
                Ok(Some(more)) => held.extend_from_slice(&more),
                Ok(None) if held.is_empty() => return None,
                Ok(None) => held.push(b'\n'),
                Err(_) => {
                    let lost = error(ErrorCode::Offline, "the connection was lost");
                    return Some((Err(lost), None));
                }
            }
        }
    })
    .boxed()
}

/// As `/api/chat` wants them.
fn messages(system: &str, chat: &[ChatMessage]) -> Vec<Value> {
    let mut names: HashMap<&str, &str> = HashMap::new();
    let mut out = vec![json!({"role": "system", "content": system})];
    for message in chat {
        let parts = message.content.parts();
        let mut text = String::new();
        let mut images = Vec::new();
        let mut calls = Vec::new();
        for part in parts {
            match part {
                ContentPart::Text(t) => text.push_str(t),
                ContentPart::Binary(Binary {
                    source: BinarySource::Base64(data),
                    ..
                }) => images.push(data.to_string()),
                ContentPart::ToolCall(c) => {
                    names.insert(&c.call_id, &c.fn_name);
                    calls.push(
                        json!({"function": {"name": c.fn_name, "arguments": c.fn_arguments}}),
                    );
                }
                ContentPart::ToolResponse(r) => {
                    let name = names.get(r.call_id.as_str()).copied().unwrap_or_default();
                    out.push(json!({"role": "tool", "tool_name": name, "content": r.content}));
                }
                _ => {}
            }
        }
        if matches!(message.role, ChatRole::Tool) {
            continue;
        }
        let role = match message.role {
            ChatRole::User => "user",
            ChatRole::System => "system",
            _ => "assistant",
        };
        let mut one = json!({"role": role, "content": text});
        if !images.is_empty() {
            one["images"] = json!(images);
        }
        if !calls.is_empty() {
            one["tool_calls"] = json!(calls);
        }
        out.push(one);
    }
    out
}

fn body(req: &ModelRequest) -> Value {
    let t = &req.options;
    let mut options = Map::new();
    options.insert("num_ctx".into(), json!(req.window));
    for (name, value) in [
        ("temperature", json!(t.temperature)),
        ("top_p", json!(t.top_p)),
        ("seed", json!(t.seed)),
        ("num_predict", json!(t.max_tokens)),
    ] {
        if !value.is_null() {
            options.insert(name.into(), value);
        }
    }
    if !t.stop.is_empty() {
        options.insert("stop".into(), json!(t.stop));
    }
    let tools: Vec<Value> = req
        .tools
        .iter()
        .map(|tool| {
            json!({"type": "function", "function": {
                "name": tool.name.to_string(),
                "description": tool.description,
                "parameters": tool.schema,
            }})
        })
        .collect();
    json!({
        "model": req.model,
        "messages": messages(&req.system, &req.messages),
        "tools": tools,
        "stream": true,
        "think": t.thinking == Some(true),
        "truncate": false,
        "shift": false,
        "keep_alive": "10m",
        "options": options,
    })
}

fn events(line: Result<Value, ChatError>) -> Vec<Result<ModelEvent, ChatError>> {
    let line = match line {
        Ok(line) => line,
        Err(e) => return vec![Err(e)],
    };
    if let Some(message) = line["error"].as_str() {
        return vec![Err(refused(500, message))];
    }
    let mut out = Vec::new();
    let message = &line["message"];
    let filled = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    if let Some(text) = filled(&message["thinking"]) {
        out.push(ModelEvent::Thinking(text));
    }
    if let Some(text) = filled(&message["content"]) {
        out.push(ModelEvent::Text(text));
    }
    if let Some(calls) = message["tool_calls"].as_array() {
        let calls = calls.iter().map(|c| ToolCall {
            call_id: filled(&c["id"])
                .unwrap_or_else(|| format!("call-{}", uuid::Uuid::new_v4().simple())),
            fn_name: c["function"]["name"].as_str().unwrap_or_default().into(),
            fn_arguments: c["function"]["arguments"].clone(),
            thought_signatures: None,
        });
        out.push(ModelEvent::ToolCalls(calls.collect()));
    }
    if line["done"] == true {
        let count = |k: &str| line[k].as_i64().map(|n| n as i32);
        let usage = Usage {
            prompt_tokens: count("prompt_eval_count"),
            completion_tokens: count("eval_count"),
            ..Default::default()
        };
        out.push(ModelEvent::Done { usage: Some(usage) });
    }
    out.into_iter().map(Ok).collect()
}

#[async_trait]
impl ModelClient for OllamaClient {
    async fn models(&self) -> Result<Vec<ModelInfo>, ChatError> {
        let tags = self.json("/api/tags", None).await?;
        let mut all = Vec::new();
        for tag in tags["models"].as_array().into_iter().flatten() {
            let Some(name) = tag["name"].as_str() else {
                continue;
            };
            let mut info = self.show(name).await.unwrap_or_else(|_| ModelInfo {
                name: name.into(),
                ..Default::default()
            });
            info.size_bytes = tag["size"].as_u64();
            info.remote |= tag["remote_host"].as_str().is_some_and(|h| !h.is_empty());
            all.push(info);
        }
        Ok(all)
    }

    async fn stream(&self, req: ModelRequest) -> Result<ModelStream, ChatError> {
        let response = self.call("/api/chat", Some(body(&req))).await?;
        // A stream that ends without "done" was cut off.
        let lines = lines(response)
            .map(Some)
            .chain(futures::stream::iter([None]));
        let events = lines
            .scan(false, |done, line| {
                let out = match line {
                    Some(line) => {
                        let out = events(line);
                        *done |= out
                            .iter()
                            .any(|e| matches!(e, Err(_) | Ok(ModelEvent::Done { .. })));
                        out
                    }
                    None if !*done => {
                        vec![Err(error(ErrorCode::Offline, "the connection was lost"))]
                    }
                    None => vec![],
                };
                futures::future::ready(Some(futures::stream::iter(out)))
            })
            .flatten();
        Ok(events.boxed())
    }
}

#[cfg(test)]
#[path = "ollama_tests.rs"]
mod tests;
