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

/// `problem` instead of an error, so that the setup can tell "not running" from the rest.
#[derive(Serialize)]
pub struct ModelList {
    pub models: Vec<ModelInfo>,
    pub problem: Option<ChatError>,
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
        (_, Some(key)) => Ok(Box::new(CloudClient::new(provider, key))),
        (_, None) => client_for(settings, provider),
    }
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
    let found = match client(&settings, provider, key, address.as_deref()) {
        Ok(client) => listed(client.as_ref(), provider).await,
        Err(e) => Err(e),
    };
    Ok(match found {
        Ok(models) => ModelList {
            models,
            problem: None,
        },
        Err(problem) => ModelList {
            models: Vec::new(),
            problem: Some(problem),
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
    let wait = Duration::from_secs(if provider == Provider::Ollama {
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
