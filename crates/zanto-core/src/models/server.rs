//! A model server of the user's own that speaks the OpenAI API (10 section 3). The chat goes
//! through `CloudClient`; here is what that library doesn't do our way.

use super::{ModelInfo, Provider};
use crate::address;
use crate::chat::{ChatError, ErrorCode};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::time::Duration;

/// For every address that the user typed. A redirect would take the data somewhere else, and
/// a proxy would take it out of this computer.
pub(super) fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .connect_timeout(Duration::from_secs(10))
        .build()
        .expect("the HTTP client starts")
}

/// More than any list or description of models has.
const MOST: usize = 16_000_000;
/// Of one model's name.
const LONGEST_NAME: usize = 300;

/// None: it was cut off, or never ends.
pub(super) async fn body(mut response: reqwest::Response) -> Option<Vec<u8>> {
    let mut all = Vec::new();
    while let Some(more) = response.chunk().await.ok()? {
        all.extend_from_slice(&more);
        if all.len() > MOST {
            return None;
        }
    }
    Some(all)
}

/// Ollama passes models with such names on to its own servers, and may not say so.
pub(super) fn is_cloud_name(model: &str) -> bool {
    let model = model.to_lowercase();
    model.ends_with(":cloud") || model.ends_with("-cloud")
}

fn error(code: ErrorCode, detail: impl Into<String>) -> ChatError {
    ChatError::new(code, Some(Provider::Server), detail)
}

/// The answer's body, if it was a plain yes.
async fn get(http: &reqwest::Client, url: String, key: Option<&str>) -> Result<Value, ChatError> {
    let mut request = http.get(url).timeout(Duration::from_secs(10));
    if let Some(key) = key {
        request = request.header("authorization", format!("Bearer {key}"));
    }
    let response = request.send().await.map_err(|e| match e.is_connect() {
        true => error(ErrorCode::NotRunning, "no connection"),
        false => error(ErrorCode::Offline, "the connection was lost"),
    })?;
    let status = response.status().as_u16();
    let code = match status {
        200..300 => None,
        401 | 403 => Some(ErrorCode::BadKey),
        429 | 500.. => Some(ErrorCode::Busy),
        _ => Some(ErrorCode::Other),
    };
    if let Some(code) = code {
        return Err(error(code, format!("HTTP {status}")));
    }
    let body = body(response).await.unwrap_or_default();
    serde_json::from_slice(&body)
        .map_err(|_| error(ErrorCode::Other, "the answer could not be read"))
}

pub(super) async fn models(
    http: &reqwest::Client,
    address: &str,
    key: Option<&str>,
) -> Result<Vec<ModelInfo>, ChatError> {
    let found = get(http, format!("{}/models", address::api_base(address)), key).await?;
    let all = found["data"]
        .as_array()
        .ok_or_else(|| error(ErrorCode::Other, "this server has no list of models"))?;
    let remote = on_ollamas_servers(http, address).await;
    let mut known = HashSet::new();
    Ok(all
        .iter()
        .filter_map(|m| {
            let name = m["id"].as_str().filter(|n| n.len() <= LONGEST_NAME)?;
            // The window can't show a name twice.
            if !known.insert(name) {
                return None;
            }
            // vLLM and llama.cpp say how much a model reads at once.
            let window = [&m["max_model_len"], &m["context_length"]]
                .into_iter()
                .find_map(Value::as_u64);
            Some(ModelInfo {
                name: name.into(),
                window: window.map(|w| w as usize),
                remote: remote.iter().any(|r| r == name)
                    || (address::is_here(address) && is_cloud_name(name)),
                ..Default::default()
            })
        })
        .collect())
}

/// Ollama also speaks the OpenAI API, and runs some models on its own servers. Such a server
/// on this computer is not "here". Other servers know nothing of this and give no names.
async fn on_ollamas_servers(http: &reqwest::Client, address: &str) -> Vec<String> {
    let Some(origin) = address::origin(address).filter(|_| address::is_here(address)) else {
        return Vec::new();
    };
    let tags = get(http, format!("{origin}/api/tags"), None).await;
    let tags = tags.unwrap_or_default();
    let all = tags["models"].as_array().into_iter().flatten();
    all.filter(|m| m["remote_host"].as_str().is_some_and(|h| !h.is_empty()))
        .filter_map(|m| m["name"].as_str().map(Into::into))
        .collect()
}

/// Whether a server on this computer passes this model's data on. If it can't be found out,
/// nothing may be sent.
pub(super) async fn passes_on(address: &str, model: &str) -> Result<bool, ChatError> {
    let Some(origin) = address::origin(address).filter(|_| address::is_here(address)) else {
        return Ok(false);
    };
    if is_cloud_name(model) {
        return Ok(true);
    }
    let request = http()
        .post(format!("{origin}/api/show"))
        .header("content-type", "application/json")
        .body(json!({"model": model}).to_string())
        .timeout(Duration::from_secs(10));
    let response = request.send().await.map_err(|e| match e.is_connect() {
        true => error(ErrorCode::NotRunning, "no connection"),
        false => error(ErrorCode::Offline, "no answer about the model"),
    })?;
    match response.status().as_u16() {
        200..300 => {}
        // Not Ollama: it has no such page, or wants its key for it.
        ..=499 | 501 => return Ok(false),
        status => return Err(error(ErrorCode::Busy, format!("HTTP {status}"))),
    }
    let body = body(response)
        .await
        .ok_or_else(|| error(ErrorCode::Offline, "no answer about the model"))?;
    let shown: Value = serde_json::from_slice(&body).unwrap_or_default();
    Ok(shown["remote_host"].as_str().is_some_and(|h| !h.is_empty()))
}
