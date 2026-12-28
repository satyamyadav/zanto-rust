//! Finding, testing and downloading models: 2c fills this (spec 02, sections 3.3 and 3.5).

use super::not_ready;
use serde::Serialize;
use zanto_core::chat::ChatError;
use zanto_core::models::{ModelInfo, Provider};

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

/// `key`, `address`: not saved yet, as in the next one.
#[tauri::command]
pub async fn list_models(
    provider: Provider,
    key: Option<String>,
    address: Option<String>,
) -> Result<ModelList, String> {
    not_ready((provider, key, address))
}

#[tauri::command]
pub async fn test_model(
    provider: Provider,
    model: String,
    key: Option<String>,
    address: Option<String>,
) -> Result<ModelTest, String> {
    not_ready((provider, model, key, address))
}

/// Download with Ollama. Answers at the end; meanwhile `pull_progress {model, done, total}`.
#[tauri::command]
pub async fn pull_model(model: String) -> Result<(), String> {
    not_ready(model)
}

#[tauri::command]
pub async fn cancel_pull() -> Result<(), String> {
    not_ready(())
}
