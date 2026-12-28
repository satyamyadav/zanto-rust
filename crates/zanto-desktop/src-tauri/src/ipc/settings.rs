//! Settings of the assistant: 3b fills this (spec 02 section 7, 04 section 6, 01 section 3.1b).
//! Each command changes one part and answers with `Settings` of `ipc.ts` (`base::for_window`).

use super::not_ready;
use serde::Deserialize;
use serde_json::Value;
use std::path::PathBuf;
use zanto_core::models::Provider;
use zanto_core::settings::{ContextFolder, Tuning};

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FolderUse {
    /// The assistant may read it.
    Read,
    Project,
    Context,
}

/// Refuses an empty model.
#[tauri::command]
pub async fn set_assistant(
    on: bool,
    provider: Option<Provider>,
    model: Option<String>,
) -> Result<Value, String> {
    not_ready((on, provider, model))
}

#[tauri::command]
pub async fn set_tuning(tuning: Tuning) -> Result<Value, String> {
    not_ready(tuning)
}

/// Change only what is given. `finance_consent`: whether finance data may be sent there.
#[tauri::command]
pub async fn set_provider_options(
    provider: Provider,
    address: Option<String>,
    window: Option<usize>,
    finance_consent: Option<bool>,
) -> Result<Value, String> {
    not_ready((provider, address, window, finance_consent))
}

#[tauri::command]
pub async fn set_key(provider: Provider, key: String) -> Result<Value, String> {
    not_ready((provider, key))
}

#[tauri::command]
pub async fn clear_key(provider: Provider) -> Result<Value, String> {
    not_ready(provider)
}

/// The only way to add a folder: the user chooses it in the system dialog.
#[tauri::command]
pub async fn pick_folder(purpose: FolderUse) -> Result<Value, String> {
    not_ready(purpose)
}

/// Can only take folders and sites away.
#[tauri::command]
pub async fn set_folders(folders: Vec<PathBuf>, sites: Vec<String>) -> Result<Value, String> {
    not_ready((folders, sites))
}

/// Change only what is given. `context_folders` can be switched and taken away, not added.
#[tauri::command]
pub async fn set_advanced(
    commands_enabled: Option<bool>,
    show_context: Option<bool>,
    notifications: Option<bool>,
    context_folders: Option<Vec<ContextFolder>>,
    remove_project_folder: Option<bool>,
) -> Result<Value, String> {
    not_ready((
        commands_enabled,
        show_context,
        notifications,
        context_folders,
        remove_project_folder,
    ))
}

/// `ProjectContent`: what the project folder brings.
#[tauri::command]
pub async fn read_project_folder() -> Result<Value, String> {
    not_ready(())
}

/// The answer to "Use the skills and settings in House?"
#[tauri::command]
pub async fn trust_project_folder(trusted: bool) -> Result<Value, String> {
    not_ready(trusted)
}
