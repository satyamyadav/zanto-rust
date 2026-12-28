//! Questions to the user, shown by the window: 2b fills this (spec 01, section 8). Until then
//! nobody is asked, which counts as "no".
//!
//! Events: `ask {id, chatId, turnId, waiting, kind, …}` with the fields of `Ask`, and
//! `ask_closed {id}`.

use crate::ipc::not_ready;
use serde_json::Value;
use tauri::{AppHandle, Runtime};
use zanto_core::ask::{Answer, Ask, Interactor};
use zanto_core::chat::Turn;

/// One queue for the whole program.
#[derive(Default)]
pub struct Questions;

#[async_trait::async_trait]
impl Interactor for Questions {
    async fn ask(&self, _: Option<&Turn>, _: Ask) -> Answer {
        Answer::No
    }
}

/// `value`: `once`, `chat`, `always`, `run`, `yes`, `no`, or the fields of a form.
#[tauri::command]
pub async fn answer(id: String, value: Value) -> Result<(), String> {
    not_ready((id, value))
}

/// zanto is closing. Commands of the assistant that still run must end here.
pub fn on_exit<R: Runtime>(_: &AppHandle<R>) {}
