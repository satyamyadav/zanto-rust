//! The models, and who runs them. Everything above this talks to a `ModelClient`.

mod cloud;
mod fake;
mod ollama;

pub use cloud::CloudClient;
pub use fake::{FakeClient, Step};
pub use ollama::{MEMORY_LIMIT, OllamaClient};

use crate::chat::{ChatError, ErrorCode};
use crate::keys;
use crate::settings::{Settings, Tuning};
use async_trait::async_trait;
use futures::stream::BoxStream;
use serde::{Deserialize, Serialize};

// Rows in the database and all requests have the library's format.
pub use genai::chat::{ChatMessage, Tool as GenaiTool, ToolCall, Usage as GenaiUsage};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Ollama,
    Anthropic,
    OpenAI,
    Gemini,
}

impl Provider {
    pub const ALL: [Provider; 4] = [
        Provider::Ollama,
        Provider::Anthropic,
        Provider::OpenAI,
        Provider::Gemini,
    ];

    /// As saved, and as the window names it.
    pub fn id(self) -> &'static str {
        match self {
            Provider::Ollama => "ollama",
            Provider::Anthropic => "anthropic",
            Provider::OpenAI => "openai",
            Provider::Gemini => "gemini",
        }
    }

    pub fn from_id(id: &str) -> Option<Provider> {
        Provider::ALL.into_iter().find(|p| p.id() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            Provider::Ollama => "Ollama",
            Provider::Anthropic => "Anthropic",
            Provider::OpenAI => "OpenAI",
            Provider::Gemini => "Google",
        }
    }
}

/// The provider always goes with the name: a name alone doesn't say where data is sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelRef {
    pub provider: Provider,
    pub model: String,
}

#[async_trait]
pub trait ModelClient: Send + Sync {
    async fn models(&self) -> Result<Vec<ModelInfo>, ChatError>;
    async fn stream(&self, req: ModelRequest) -> Result<ModelStream, ChatError>;
}

pub type ModelStream = BoxStream<'static, Result<ModelEvent, ChatError>>;

/// None: the provider doesn't say.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub name: String,
    pub window: Option<usize>,
    pub tools: Option<bool>,
    pub images: Option<bool>,
    pub size_bytes: Option<u64>,
    /// Ollama runs it on its own servers.
    pub remote: bool,
}

#[derive(Debug, Clone)]
pub struct ModelRequest {
    pub model: String,
    pub system: String,
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<GenaiTool>,
    pub options: Tuning,
    /// In tokens.
    pub window: usize,
}

#[derive(Debug, Clone)]
pub enum ModelEvent {
    Text(String),
    Thinking(String),
    ToolCalls(Vec<ToolCall>),
    Done { usage: Option<GenaiUsage> },
}

/// Where Ollama is, unless the user says otherwise.
pub const OLLAMA_ADDRESS: &str = "http://localhost:11434";

/// The client for a provider, with the address and the key that the user set up.
pub fn client_for(
    settings: &Settings,
    provider: Provider,
) -> Result<Box<dyn ModelClient>, ChatError> {
    if provider == Provider::Ollama {
        let address = settings.options(provider).address;
        return Ok(Box::new(OllamaClient::new(
            address.as_deref().unwrap_or(OLLAMA_ADDRESS),
        )));
    }
    let key = keys::read(provider)
        .ok_or_else(|| ChatError::new(ErrorCode::BadKey, Some(provider), "no key is saved"))?;
    Ok(Box::new(CloudClient::new(provider, key)))
}

/// The window of a model whose provider doesn't say.
pub fn usual_window(provider: Provider) -> usize {
    match provider {
        Provider::Ollama => 16_384,
        Provider::Anthropic => 200_000,
        Provider::OpenAI => 128_000,
        Provider::Gemini => 1_000_000,
    }
}
