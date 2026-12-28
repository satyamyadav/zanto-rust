//! Online providers, through `genai`.

use super::{
    ModelClient, ModelEvent, ModelInfo, ModelRequest, ModelStream, Provider, usual_window,
};
use crate::chat::{ChatError, ErrorCode};
use crate::settings::Tuning;
use async_trait::async_trait;
use futures::StreamExt;
use genai::adapter::AdapterKind;
use genai::chat::{
    ChatMessage, ChatOptions, ChatRequest, ChatStreamEvent, ReasoningEffort, StreamEnd,
};
use genai::resolver::{AuthData, AuthResolver, Endpoint, ProviderConfig, ServiceTargetResolver};
use genai::{Client, ModelIden, ServiceTarget};

pub struct CloudClient {
    provider: Provider,
    client: Client,
    key: Option<AuthData>,
    address: Option<Endpoint>,
}

impl CloudClient {
    pub fn new(provider: Provider, key: String) -> Self {
        Self::with(provider, Some(AuthData::from_single(key)), None)
    }

    /// `address`: for Ollama, until it has a client of its own.
    pub(super) fn with(provider: Provider, key: Option<AuthData>, address: Option<&str>) -> Self {
        // The library appends its paths, so the address must end with one "/".
        let address =
            address.map(|a| Endpoint::from_owned(format!("{}/", a.trim().trim_end_matches('/'))));
        let auth = key.clone();
        let to = address.clone();
        let client = Client::builder()
            .with_auth_resolver(AuthResolver::from_resolver_fn(
                move |_: ModelIden| -> Result<Option<AuthData>, genai::resolver::Error> {
                    Ok(auth.clone())
                },
            ))
            .with_service_target_resolver(ServiceTargetResolver::from_resolver_fn(
                move |mut target: ServiceTarget| -> Result<ServiceTarget, genai::resolver::Error> {
                    if let Some(to) = &to {
                        target.endpoint = to.clone();
                    }
                    Ok(target)
                },
            ))
            .build();
        CloudClient {
            provider,
            client,
            key,
            address,
        }
    }

    /// Never guessed from the name, except which of OpenAI's two services has the model.
    fn kind(&self, model: &str) -> AdapterKind {
        match self.provider {
            Provider::Ollama => AdapterKind::Ollama,
            Provider::Anthropic => AdapterKind::Anthropic,
            Provider::Gemini => AdapterKind::Gemini,
            Provider::OpenAI => match AdapterKind::from_model(model) {
                Ok(AdapterKind::OpenAIResp) => AdapterKind::OpenAIResp,
                _ => AdapterKind::OpenAI,
            },
        }
    }

    fn options(&self, t: &Tuning) -> ChatOptions {
        let mut o = ChatOptions::default()
            .with_capture_tool_calls(true)
            .with_capture_usage(true);
        o.temperature = t.temperature;
        o.max_tokens = t.max_tokens;
        o.top_p = t.top_p;
        o.seed = t.seed;
        o.stop_sequences = t.stop.clone();
        if t.thinking == Some(true) {
            o = o.with_reasoning_effort(ReasoningEffort::Medium);
        }
        o
    }

    fn error(&self, e: genai::Error) -> ChatError {
        let (code, detail) = explain(&e, self.provider);
        ChatError::new(code, Some(self.provider), detail)
    }
}

#[async_trait]
impl ModelClient for CloudClient {
    async fn models(&self) -> Result<Vec<ModelInfo>, ChatError> {
        let config = ProviderConfig {
            endpoint: self.address.clone(),
            auth: self.key.clone(),
        };
        let names = self.client.all_model_names(self.kind(""), config).await;
        let info = |name| ModelInfo {
            name,
            window: (self.provider != Provider::Ollama).then(|| usual_window(self.provider)),
            ..Default::default()
        };
        Ok(names
            .map_err(|e| self.error(e))?
            .into_iter()
            .map(info)
            .collect())
    }

    async fn stream(&self, req: ModelRequest) -> Result<ModelStream, ChatError> {
        let model = ModelIden::new(self.kind(&req.model), req.model);
        let mut messages = vec![ChatMessage::system(req.system)];
        messages.extend(req.messages);
        let chat = ChatRequest::new(messages).with_tools(req.tools);
        let answer = self
            .client
            .exec_chat_stream(model, chat, Some(&self.options(&req.options)))
            .await
            .map_err(|e| self.error(e))?;
        let provider = self.provider;
        let events = answer.stream.flat_map(move |event| {
            futures::stream::iter(match event {
                Ok(ChatStreamEvent::Chunk(c)) => vec![Ok(ModelEvent::Text(c.content))],
                Ok(ChatStreamEvent::ReasoningChunk(c)) => vec![Ok(ModelEvent::Thinking(c.content))],
                Ok(ChatStreamEvent::End(end)) => ended(end).into_iter().map(Ok).collect(),
                Ok(_) => vec![],
                Err(e) => {
                    let (code, detail) = explain(&e, provider);
                    vec![Err(ChatError::new(code, Some(provider), detail))]
                }
            })
        });
        Ok(events.boxed())
    }
}

fn ended(end: StreamEnd) -> Vec<ModelEvent> {
    let usage = end.captured_usage.clone();
    let calls = end.captured_into_tool_calls().unwrap_or_default();
    let calls = (!calls.is_empty()).then_some(ModelEvent::ToolCalls(calls));
    calls
        .into_iter()
        .chain([ModelEvent::Done { usage }])
        .collect()
}

/// The code, and a detail without anything that was sent.
// shortcut: only the HTTP status is looked at, "no credit" and "too long" need the body: 2c.
fn explain(e: &genai::Error, provider: Provider) -> (ErrorCode, String) {
    use genai::webc::Error as Web;
    let web = match e {
        genai::Error::WebModelCall { webc_error, .. }
        | genai::Error::WebAdapterCall { webc_error, .. } => Some(webc_error),
        _ => None,
    };
    let status = match (e, web) {
        (genai::Error::HttpError { status, .. }, _)
        | (_, Some(Web::ResponseFailedStatus { status, .. })) => status.as_u16(),
        (_, Some(Web::Reqwest(e))) if e.is_timeout() => {
            return (ErrorCode::Timeout, "no answer in time".into());
        }
        (_, Some(Web::Reqwest(e))) if e.is_connect() => {
            let code = match provider {
                Provider::Ollama => ErrorCode::NotRunning,
                _ => ErrorCode::Offline,
            };
            return (code, "no connection".into());
        }
        (genai::Error::RequiresApiKey { .. } | genai::Error::NoAuthData { .. }, _) => 401,
        _ => return (ErrorCode::Other, "the answer could not be read".into()),
    };
    let code = match status {
        401 | 403 => ErrorCode::BadKey,
        404 => ErrorCode::NoModel,
        429 | 500.. => ErrorCode::Busy,
        _ => ErrorCode::Other,
    };
    (code, format!("HTTP {status}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name must never decide where data goes: this one would be sent to DeepSeek.
    #[test]
    fn the_provider_is_never_guessed_from_the_name() {
        let ollama = CloudClient::with(Provider::Ollama, None, Some("http://localhost:1"));
        assert_eq!(ollama.kind("deepseek-r1"), AdapterKind::Ollama);
        assert_eq!(ollama.kind("gpt-4o"), AdapterKind::Ollama);
        let openai = CloudClient::new(Provider::OpenAI, "k".into());
        assert_eq!(openai.kind("claude-x"), AdapterKind::OpenAI);
        assert_eq!(openai.kind("gpt-5"), AdapterKind::OpenAIResp);
    }
}
