//! Finding, testing and downloading models (02 sections 3.3 and 3.5).

use super::base::Base;
use futures_util::StreamExt;
use serde::Serialize;
use serde_json::json;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Runtime, State};
use zanto_core::chat::{Cancel, ChatError, ErrorCode, Stop};
use zanto_core::models::{
    client_for, usual_window, ChatMessage, CloudClient, GenaiTool, ModelClient, ModelEvent,
    ModelInfo, ModelRequest, OllamaClient, Provider, OLLAMA_ADDRESS,
};
use zanto_core::settings::{Settings, Tuning};
use zanto_core::{address, keys};

/// `problem` instead of an error, so that the setup can tell "not running" from the rest.
#[derive(Serialize)]
pub struct ModelList {
    pub models: Vec<ModelInfo>,
    pub problem: Option<ChatError>,
    /// Of the address that was asked: what is sent there leaves this Mac.
    pub online: bool,
    pub host: Option<String>,
}

#[derive(Serialize)]
pub struct ModelTest {
    pub ok: bool,
    pub problem: Option<ChatError>,
    pub window: Option<usize>,
    pub tools: Option<bool>,
    pub images: Option<bool>,
    pub seconds: f32,
}

/// The saved address of Ollama, or the one not saved yet.
pub(super) fn ollama(settings: &Settings, address: Option<&str>) -> OllamaClient {
    let saved = settings.options(Provider::Ollama).address;
    OllamaClient::new(address.or(saved.as_deref()).unwrap_or(OLLAMA_ADDRESS))
}

fn client(
    settings: &Settings,
    provider: Provider,
    key: Option<String>,
    address: Option<&str>,
) -> Result<Box<dyn ModelClient>, ChatError> {
    match (provider, key.filter(|k| !k.is_empty())) {
        (Provider::Ollama, _) => Ok(Box::new(ollama(settings, address))),
        (Provider::Server, typed) => {
            let asked = asked(settings, provider, address);
            let saved = settings.options(provider);
            // A saved key goes only to the address it was saved with.
            let same = asked.is_some() && asked == saved.address;
            let address = asked.ok_or_else(|| {
                ChatError::new(ErrorCode::Other, Some(provider), "no server is set up")
            })?;
            let key = typed.or_else(|| {
                let kept = saved.key_saved && same;
                kept.then(|| keys::read_for(&address)).flatten()
            });
            Ok(Box::new(CloudClient::server(&address, key)))
        }
        (_, Some(key)) => Ok(Box::new(CloudClient::new(provider, key))),
        (_, None) => client_for(settings, provider),
    }
}

/// The typed address, or the saved one.
fn asked(settings: &Settings, provider: Provider, typed: Option<&str>) -> Option<String> {
    let typed = typed.map(|t| t.trim().trim_end_matches('/').to_string());
    typed.or_else(|| settings.options(provider).address)
}

/// Nothing is asked at an address that may not be used.
fn usable(settings: &Settings, provider: Provider, typed: Option<&str>) -> Result<(), String> {
    if matches!(provider, Provider::Ollama | Provider::Server) {
        if let Some(address) = asked(settings, provider, typed) {
            address::check(&address)?;
        }
    }
    Ok(())
}

async fn listed(client: &dyn ModelClient, provider: Provider) -> Result<Vec<ModelInfo>, ChatError> {
    tokio::time::timeout(Duration::from_secs(10), client.models())
        .await
        .unwrap_or_else(|_| Err(ChatError::new(ErrorCode::Timeout, Some(provider), "")))
}

/// `key`, `address`: not saved yet, as in the next one.
#[tauri::command]
pub async fn list_models(
    base: State<'_, Base>,
    provider: Provider,
    key: Option<String>,
    address: Option<String>,
) -> Result<ModelList, String> {
    let settings = base.settings.get();
    usable(&settings, provider, address.as_deref())?;
    let at = asked(&settings, provider, address.as_deref());
    let online = match (provider, &at) {
        (Provider::Ollama | Provider::Server, Some(a)) => !address::is_here(a),
        _ => settings.is_online(provider),
    };
    let host = at.as_deref().and_then(address::host);
    let found = match client(&settings, provider, key, address.as_deref()) {
        Ok(client) => listed(client.as_ref(), provider).await,
        Err(e) => Err(e),
    };
    Ok(match found {
        Ok(models) => ModelList {
            models,
            problem: None,
            online,
            host,
        },
        Err(problem) => ModelList {
            models: Vec::new(),
            problem: Some(problem),
            online,
            host,
        },
    })
}

/// One short request: whether it answered, and whether it called the tool.
async fn answers(
    client: &dyn ModelClient,
    request: ModelRequest,
    provider: Provider,
) -> Result<(bool, bool), ChatError> {
    let all = async {
        let mut events = client.stream(request).await?;
        let (mut said, mut called) = (false, false);
        while let Some(event) = events.next().await {
            match event? {
                ModelEvent::Text(t) => said |= !t.trim().is_empty(),
                ModelEvent::ToolCalls(calls) => called |= !calls.is_empty(),
                _ => {}
            }
        }
        Ok((said, called))
    };
    let wait = Duration::from_secs(if matches!(provider, Provider::Ollama | Provider::Server) {
        300
    } else {
        120
    });
    tokio::time::timeout(wait, all)
        .await
        .unwrap_or_else(|_| Err(ChatError::new(ErrorCode::Timeout, Some(provider), "")))
}

async fn tried(
    client: &dyn ModelClient,
    provider: Provider,
    model: &str,
    info: &ModelInfo,
    test: &mut ModelTest,
) -> Result<(), ChatError> {
    let request = |text: &str, tools| ModelRequest {
        model: model.into(),
        system: "Answer shortly.".into(),
        messages: vec![ChatMessage::user(text)],
        tools,
        options: Tuning::default(),
        window: 4096,
    };
    listed(client, provider).await?;
    let (said, _) = answers(client, request("Say OK.", Vec::new()), provider).await?;
    if !said {
        return Err(ChatError::new(ErrorCode::Empty, Some(provider), ""));
    }
    test.ok = true;
    if info.tools != Some(false) {
        let ping = GenaiTool::new("ping")
            .with_description("A test.")
            .with_schema(json!({"type": "object", "properties": {}}));
        let ask = request("Call the tool ping.", vec![ping]);
        // A failure here only means: it can chat, but can't use tools.
        test.tools = Some(answers(client, ask, provider).await.is_ok_and(|a| a.1));
    } else {
        test.tools = Some(false);
    }
    Ok(())
}

#[tauri::command]
pub async fn test_model(
    base: State<'_, Base>,
    provider: Provider,
    model: String,
    key: Option<String>,
    address: Option<String>,
) -> Result<ModelTest, String> {
    let settings = base.settings.get();
    usable(&settings, provider, address.as_deref())?;
    let start = Instant::now();
    let mut info = ModelInfo {
        window: Some(usual_window(provider)),
        ..Default::default()
    };
    if provider == Provider::Ollama {
        if let Ok(found) = ollama(&settings, address.as_deref()).show(&model).await {
            info = found;
        }
    }
    let mut test = ModelTest {
        ok: false,
        problem: None,
        window: info.window,
        tools: None,
        images: info.images,
        seconds: 0.0,
    };
    let done = match client(&settings, provider, key, address.as_deref()) {
        Ok(client) => tried(client.as_ref(), provider, &model, &info, &mut test).await,
        Err(e) => Err(e),
    };
    test.problem = done.err();
    test.seconds = start.elapsed().as_secs_f32();
    Ok(test)
}

static PULL: Mutex<Option<Stop>> = Mutex::new(None);

/// Download with Ollama. Answers at the end; meanwhile `pull_progress {model, done, total}`.
#[tauri::command]
pub async fn pull_model<R: Runtime>(
    app: AppHandle<R>,
    base: State<'_, Base>,
    model: String,
) -> Result<(), String> {
    let (stop, cancel) = Cancel::new();
    *PULL.lock().unwrap() = Some(stop);
    let client = ollama(&base.settings.get(), None);
    let pull = client.pull(&model, |done, total| {
        let progress = json!({"model": model, "done": done, "total": total});
        let _ = app.emit("pull_progress", progress);
    });
    tokio::select! {
        () = cancel.wait() => Err("The download was cancelled.".into()),
        done = pull => done.map_err(|e| e.to_string()),
    }
}

#[tauri::command]
pub async fn cancel_pull() -> Result<(), String> {
    if let Some(stop) = PULL.lock().unwrap().take() {
        stop.stop();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_address_is_checked_and_the_saved_one_stands_in() {
        let mut s = Settings::default();
        let server = Provider::Server;
        s.providers.entry(server).or_default().address = Some("http://localhost:1".into());
        assert_eq!(asked(&s, server, None).unwrap(), "http://localhost:1");
        assert_eq!(
            asked(&s, server, Some(" https://a.example/ ")).unwrap(),
            "https://a.example"
        );
        assert!(usable(&s, server, Some("http://a.example")).is_err());
        assert!(usable(&s, server, Some("https://a.example")).is_ok());
        assert!(usable(&s, Provider::OpenAI, Some("junk")).is_ok());
    }
}
