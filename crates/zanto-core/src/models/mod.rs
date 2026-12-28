//! The models, and who runs them. Everything above this talks to a `ModelClient`.

mod cloud;
mod fake;
mod ollama;
mod server;
#[cfg(test)]
mod server_tests;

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
    /// A server of the user's own that speaks the OpenAI API.
    Server,
}

impl Provider {
    pub const ALL: [Provider; 5] = [
        Provider::Ollama,
        Provider::Anthropic,
        Provider::OpenAI,
        Provider::Gemini,
        Provider::Server,
    ];

    /// As saved, and as the window names it.
    pub fn id(self) -> &'static str {
        match self {
            Provider::Ollama => "ollama",
            Provider::Anthropic => "anthropic",
            Provider::OpenAI => "openai",
            Provider::Gemini => "gemini",
            Provider::Server => "server",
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
            Provider::Server => "your server",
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
    let options = settings.options(provider);
    // A hand-written address obeys the same rules as a typed one.
    let checked = |address: &str| {
        crate::address::check(address)
            .map_err(|why| ChatError::new(ErrorCode::Other, Some(provider), why))
    };
    match provider {
        Provider::Ollama => {
            let address = checked(options.address.as_deref().unwrap_or(OLLAMA_ADDRESS))?;
            Ok(Box::new(OllamaClient::new(&address)))
        }
        Provider::Server => {
            let address = options.address.as_deref().ok_or_else(|| {
                ChatError::new(ErrorCode::Other, Some(provider), "no server is set up")
            })?;
            let key = options.key_saved.then(|| keys::read_for(address)).flatten();
            Ok(Box::new(CloudClient::server(&checked(address)?, key)))
        }
        _ => {
            let key = keys::read(provider).ok_or_else(|| {
                ChatError::new(ErrorCode::BadKey, Some(provider), "no key is saved")
            })?;
            Ok(Box::new(CloudClient::new(provider, key)))
        }
    }
}

/// What must be known of a model before anything is sent: whether what it gets is passed on,
/// and whether it can use tools. For an online provider there is nothing to ask.
pub async fn look(settings: &Settings, model: &ModelRef) -> Result<ModelInfo, ChatError> {
    let options = settings.options(model.provider);
    match model.provider {
        Provider::Ollama => {
            let address = options.address.as_deref().unwrap_or(OLLAMA_ADDRESS);
            OllamaClient::new(address).look(&model.model).await
        }
        Provider::Server => {
            let address = options.address.as_deref().unwrap_or_default();
            let remote = server::passes_on(address, &model.model).await?;
            // Some servers say how much a model reads at once. If it can't be asked, the
            // chat itself says what is wrong.
            let listed = match client_for(settings, model.provider) {
                Ok(client) => client.models().await.unwrap_or_default(),
                Err(_) => Vec::new(),
            };
            let found = listed.into_iter().find(|m| m.name == model.model);
            Ok(ModelInfo {
                name: model.model.clone(),
                window: found.and_then(|m| m.window),
                tools: options.no_tools.contains(&model.model).then_some(false),
                remote,
                ..Default::default()
            })
        }
        _ => Ok(ModelInfo::default()),
    }
}

/// The window of a model whose provider doesn't say.
pub fn usual_window(provider: Provider) -> usize {
    match provider {
        Provider::Ollama | Provider::Server => 16_384,
        Provider::Anthropic => 200_000,
        Provider::OpenAI => 128_000,
        Provider::Gemini => 1_000_000,
    }
}
