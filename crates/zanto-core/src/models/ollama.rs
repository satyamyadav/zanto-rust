//! Ollama. shortcut: goes through `genai`, which can't set the window (`num_ctx`), so long
//! chats lose their beginning; 2c replaces the inside with a client of its own.

use super::{CloudClient, ModelClient, ModelInfo, ModelRequest, ModelStream, Provider};
use crate::chat::ChatError;
use async_trait::async_trait;

pub struct OllamaClient(CloudClient);

impl OllamaClient {
    pub fn new(address: &str) -> Self {
        OllamaClient(CloudClient::with(Provider::Ollama, None, Some(address)))
    }
}

#[async_trait]
impl ModelClient for OllamaClient {
    async fn models(&self) -> Result<Vec<ModelInfo>, ChatError> {
        self.0.models().await
    }

    async fn stream(&self, req: ModelRequest) -> Result<ModelStream, ChatError> {
        self.0.stream(req).await
    }
}
