//! API keys: in the system's keychain, or in an environment variable. Nowhere else.

use crate::models::Provider;
use crate::settings::own_data_folder;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// Read once: macOS may ask the user each time.
static KNOWN: LazyLock<Mutex<HashMap<Provider, String>>> = LazyLock::new(Mutex::default);

/// Builds with their own data folder also have their own keys.
fn service() -> &'static str {
    match own_data_folder() {
        true => "zanto-dev",
        false => "zanto",
    }
}

fn entry(p: Provider) -> Result<keyring::Entry, String> {
    keyring::Entry::new(service(), p.id()).map_err(|e| e.to_string())
}

/// None: no variable holds its key. The user's own server has its key in the keychain only,
/// so that it never goes to another address than the one it was saved with.
fn variable(p: Provider) -> Option<&'static str> {
    match p {
        Provider::Ollama | Provider::Server => None,
        Provider::Anthropic => Some("ANTHROPIC_API_KEY"),
        Provider::OpenAI => Some("OPENAI_API_KEY"),
        Provider::Gemini => Some("GEMINI_API_KEY"),
    }
}

/// The keychain first.
pub fn read(p: Provider) -> Option<String> {
    if p == Provider::Ollama {
        return None;
    }
    if let Some(key) = KNOWN.lock().unwrap().get(&p) {
        return Some(key.clone());
    }
    let saved = entry(p).and_then(|e| e.get_password().map_err(|e| e.to_string()));
    let key = saved
        .ok()
        .filter(|k| !k.is_empty())
        .or_else(|| from_environment(p))?;
    KNOWN.lock().unwrap().insert(p, key.clone());
    Some(key)
}

/// It can't be deleted in the app.
pub fn from_environment(p: Provider) -> Option<String> {
    std::env::var(variable(p)?).ok().filter(|k| !k.is_empty())
}

pub fn save(p: Provider, key: &str) -> Result<(), String> {
    let failed = |e: keyring::Error| format!("The key could not be saved: {e}");
    let entry = entry(p)?;
    entry.set_password(key).map_err(failed)?;
    // Only then it is "Saved".
    if entry.get_password().map_err(failed)? != key {
        return Err("The key could not be saved: it reads back differently.".into());
    }
    KNOWN.lock().unwrap().insert(p, key.into());
    Ok(())
}

pub fn clear(p: Provider) -> Result<(), String> {
    KNOWN.lock().unwrap().remove(&p);
    match entry(p)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_in_progress_have_their_own_keys_and_ollama_has_none() {
        assert_eq!(service(), "zanto-dev");
        assert_eq!(read(Provider::Ollama), None);
    }
}
