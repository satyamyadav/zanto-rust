//! Chats and answers: 2c fills this (spec 02, sections 4, 8 and 9). Progress goes to the window
//! as the events of `TurnEvent::message`.

use super::not_ready;
use serde::Serialize;
use serde_json::Value;
use zanto_core::chat::{Attachment, ChatInfo, Msg};
use zanto_core::models::Provider;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    pub chat_id: String,
    pub turn_id: String,
}

#[derive(Serialize)]
pub struct ChatList {
    pub chats: Vec<ChatInfo>,
    pub total: usize,
}

/// Oldest first.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Messages {
    pub messages: Vec<Msg>,
    pub has_more: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Retry {
    /// None: nothing was started, because of `changes`.
    pub turn_id: Option<String>,
    /// How many changes "Try again" would leave behind.
    pub changes: usize,
    pub can_undo: bool,
}

/// Without a chat: a new one. Answers at once.
#[tauri::command]
pub async fn send_message(
    chat_id: Option<String>,
    text: String,
    attachments: Vec<Attachment>,
    looking_at: Option<Value>,
) -> Result<Sent, String> {
    not_ready((chat_id, text, attachments, looking_at))
}

/// `changes`: what to do with changes that the answer made: `undo`, `keep`, or none to be told.
#[tauri::command]
pub async fn retry_turn(chat_id: String, changes: Option<String>) -> Result<Retry, String> {
    not_ready((chat_id, changes))
}

#[tauri::command]
pub async fn stop_turn(chat_id: String) -> Result<(), String> {
    not_ready(chat_id)
}

#[tauri::command]
pub async fn list_chats(
    archived: bool,
    search: Option<String>,
    offset: usize,
    limit: usize,
) -> Result<ChatList, String> {
    not_ready((archived, search, offset, limit))
}

/// The newest, or those before the message `before`.
#[tauri::command]
pub async fn read_chat(
    chat_id: String,
    before: Option<i64>,
    limit: usize,
) -> Result<Messages, String> {
    not_ready((chat_id, before, limit))
}

/// Change only what is given. An empty `skill` takes it away.
#[tauri::command]
pub async fn update_chat(
    chat_id: String,
    title: Option<String>,
    archived: Option<bool>,
    provider: Option<Provider>,
    model: Option<String>,
    skill: Option<String>,
) -> Result<ChatInfo, String> {
    not_ready((chat_id, title, archived, provider, model, skill))
}

#[tauri::command]
pub async fn delete_chat(chat_id: String) -> Result<(), String> {
    not_ready(chat_id)
}

#[tauri::command]
pub async fn restore_chat(chat_id: String) -> Result<(), String> {
    not_ready(chat_id)
}
