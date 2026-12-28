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
    /// To keep it out of error messages.
    secret: Option<String>,
    /// Only for the user's own server, which is asked in our own way.
    server: Option<reqwest::Client>,
}

impl CloudClient {
    pub fn new(provider: Provider, key: String) -> Self {
        Self::with(provider, Some(AuthData::from_single(key)), None)
    }

    /// The user's own server. `address` must have passed `address::check`.
    pub fn server(address: &str, key: Option<String>) -> Self {
        let secret = key.filter(|k| !k.is_empty());
        // The library wants a key; a server without one doesn't read it.
        let auth = AuthData::from_single(secret.clone().unwrap_or_else(|| "no-key".into()));
        let base = crate::address::api_base(address);
        let mut client = Self::with(Provider::Server, Some(auth), Some(&base));
        client.secret = secret;
        client
    }

    /// `address`: for tests, and the user's own server.
    pub(super) fn with(provider: Provider, key: Option<AuthData>, address: Option<&str>) -> Self {
        let server = (provider == Provider::Server).then(super::server::http);
        let secret = key.as_ref().and_then(|k| k.single_key_value().ok());
        // The library appends its paths, so the address must end with one "/".
        let address =
            address.map(|a| Endpoint::from_owned(format!("{}/", a.trim().trim_end_matches('/'))));
        let auth = key.clone();
        let to = address.clone();
        let mut builder = Client::builder()
            .with_web_config(
                genai::WebConfig::default()
                    .with_connect_timeout(std::time::Duration::from_secs(10)),
            )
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
            ));
        if let Some(http) = &server {
            builder = builder.with_reqwest(http.clone());
        }
        let client = builder.build();
        CloudClient {
            provider,
            client,
            key,
            address,
            secret,
            server,
        }
    }

    /// Never guessed from the name, except which of OpenAI's two services has the model.
    fn kind(&self, model: &str) -> AdapterKind {
        match self.provider {
            Provider::Ollama => AdapterKind::Ollama,
            Provider::Anthropic => AdapterKind::Anthropic,
            Provider::Gemini => AdapterKind::Gemini,
            Provider::Server => AdapterKind::OpenAI,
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
        } else if self.provider == Provider::Server {
            // Sends nothing, and keeps the library from reading "-high" in the name.
            o = o.with_reasoning_effort(ReasoningEffort::Budget(0));
        }
        o
    }

    fn error(&self, e: genai::Error) -> ChatError {
        problem(self.provider, &e, self.secret.as_deref())
    }
}

#[async_trait]
impl ModelClient for CloudClient {
    async fn models(&self) -> Result<Vec<ModelInfo>, ChatError> {
        // The library's own list follows redirects and uses the system's proxy.
        if let Some(http) = &self.server {
            let address = self.address.as_ref().map_or("", |a| a.base_url());
            return super::server::models(http, address, self.secret.as_deref()).await;
        }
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
        let mut tuning = req.options.clone();
        // The "Responses" service refuses these two.
        if self.kind(&req.model) == AdapterKind::OpenAIResp {
            (tuning.seed, tuning.stop) = (None, Vec::new());
        }
        let mut options = self.options(&tuning);
        if self.provider == Provider::Server {
            // Exactly the name that was looked at: the library cuts off all before "::".
            options = options.with_extra_body(serde_json::json!({"model": req.model}));
        }
        let model = ModelIden::new(self.kind(&req.model), req.model);
        let mut messages = vec![ChatMessage::system(req.system)];
        messages.extend(req.messages);
        let chat = ChatRequest::new(messages).with_tools(req.tools);
        let answer = self
            .client
            .exec_chat_stream(model, chat, Some(&options))
            .await
            .map_err(|e| self.error(e))?;
        let provider = self.provider;
        let secret = self.secret.clone();
        let events = answer.stream.flat_map(move |event| {
            futures::stream::iter(match event {
                Ok(ChatStreamEvent::Chunk(c)) => vec![Ok(ModelEvent::Text(c.content))],
                Ok(ChatStreamEvent::ReasoningChunk(c)) => vec![Ok(ModelEvent::Thinking(c.content))],
                Ok(ChatStreamEvent::End(end)) => ended(end).into_iter().map(Ok).collect(),
                Ok(_) => vec![],
                Err(e) => vec![Err(problem(provider, &e, secret.as_deref()))],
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

fn problem(provider: Provider, e: &genai::Error, secret: Option<&str>) -> ChatError {
    let (code, detail) = explain(e, secret);
    // "Nothing answers there" means no internet for an online service.
    let code = match code {
        ErrorCode::NotRunning if provider != Provider::Server => ErrorCode::Offline,
        code => code,
    };
    ChatError::new(code, Some(provider), detail)
}

/// The code, and a detail without anything that was sent: the status and the provider's short
/// message.
fn explain(e: &genai::Error, secret: Option<&str>) -> (ErrorCode, String) {
    use genai::webc::Error as Web;
    let web = match e {
        genai::Error::WebModelCall { webc_error, .. }
        | genai::Error::WebAdapterCall { webc_error, .. } => Some(webc_error),
        _ => None,
    };
    let lost = (ErrorCode::Offline, "no connection".to_string());
    let (status, body) = match (e, web) {
        (genai::Error::HttpError { status, body, .. }, _)
        | (_, Some(Web::ResponseFailedStatus { status, body, .. })) => {
            (status.as_u16(), body.as_str())
        }
        (_, Some(Web::Reqwest(e))) if e.is_timeout() => {
            return (ErrorCode::Timeout, "no answer in time".into());
        }
        (_, Some(Web::Reqwest(_))) => return lost,
        // The library boxes what went wrong while streaming.
        (genai::Error::WebStream { error, .. }, _) => {
            if let Some(inner @ genai::Error::HttpError { .. }) = error.downcast_ref() {
                return explain(inner, secret);
            }
            let never = error
                .downcast_ref::<reqwest::Error>()
                .is_some_and(reqwest::Error::is_connect);
            return match never {
                true => (ErrorCode::NotRunning, "no connection".to_string()),
                false => lost,
            };
        }
        (genai::Error::RequiresApiKey { .. } | genai::Error::NoAuthData { .. }, _) => (401, ""),
        _ => return (ErrorCode::Other, "the answer could not be read".into()),
    };
    refused(status, body, secret)
}

fn refused(status: u16, body: &str, secret: Option<&str>) -> (ErrorCode, String) {
    let body: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    let body = body.get(0).unwrap_or(&body);
    let error = &body["error"];
    let message = error["message"].as_str().unwrap_or_default();
    let all = format!("{} {} {message}", error["code"], error["type"]).to_lowercase();
    let says = |words: &[&str]| words.iter().any(|w| all.contains(w));
    let code = if says(&["insufficient_quota", "credit balance", "billing"]) {
        ErrorCode::NoCredit
    } else if says(&[
        "context_length_exceeded",
        "prompt is too long",
        "maximum context",
        "input token count",
    ]) {
        ErrorCode::TooLong
    } else if says(&["content_filter", "content_policy", "safety"]) {
        ErrorCode::Refused
    } else if says(&["api key not valid", "api_key_invalid"]) {
        ErrorCode::BadKey
    } else {
        match status {
            401 | 403 => ErrorCode::BadKey,
            402 => ErrorCode::NoCredit,
            404 => ErrorCode::NoModel,
            413 => ErrorCode::TooLong,
            429 | 500.. => ErrorCode::Busy,
            _ => ErrorCode::Other,
        }
    };
    // Some providers repeat a part of the key.
    let mut words: Vec<&str> = message.split_whitespace().collect();
    words.retain(|w| {
        !w.contains("sk-")
            && !w.contains('*')
            && !w.starts_with("AIza")
            && secret.is_none_or(|s| s.is_empty() || !w.contains(s))
    });
    let message = words.join(" ");
    let detail = format!("HTTP {status}: {message}");
    (code, detail.chars().take(300).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_refusal_has_its_code_and_no_key_is_told() {
        let code = |status, body: &str| refused(status, body, Some("secret-1")).0;
        let body = |m: &str| format!(r#"{{"error":{{"message":"{m}"}}}}"#);
        for (status, message, wanted) in [
            (401, "no", ErrorCode::BadKey),
            (404, "no", ErrorCode::NoModel),
            (429, "slow down", ErrorCode::Busy),
            (503, "no", ErrorCode::Busy),
            (429, "insufficient_quota", ErrorCode::NoCredit),
            (400, "Your credit balance is too low", ErrorCode::NoCredit),
            (400, "prompt is too long: 9 tokens", ErrorCode::TooLong),
            (400, "rejected by content_filter", ErrorCode::Refused),
            (400, "API key not valid", ErrorCode::BadKey),
            (418, "no", ErrorCode::Other),
        ] {
            assert_eq!(code(status, &body(message)), wanted, "{status} {message}");
        }
        let told = refused(
            401,
            &body("Wrong key secret-1 sk-abc****xyz given"),
            Some("secret-1"),
        );
        assert_eq!(told.1, "HTTP 401: Wrong key given");
    }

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
