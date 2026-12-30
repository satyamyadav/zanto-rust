//! A model that follows a script, for tests.

use super::{ModelClient, ModelEvent, ModelInfo, ModelRequest, ModelStream, ToolCall};
use crate::chat::ChatError;
use async_trait::async_trait;
use futures::StreamExt;
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;

#[derive(Debug, Clone)]
pub enum Step {
    Event(ModelEvent),
    Wait(Duration),
    /// Tells the test that everything before it has arrived.
    Reached(Arc<Notify>),
    /// The stream breaks here.
    Fail(ChatError),
}

impl Step {
    pub fn text(text: &str) -> Step {
        Step::Event(ModelEvent::Text(text.into()))
    }

    /// Several calls in one answer: give each its own `id`.
    pub fn call(id: &str, name: &str, args: Value) -> Step {
        Step::Event(ModelEvent::ToolCalls(vec![ToolCall {
            call_id: id.into(),
            fn_name: name.into(),
            fn_arguments: args,
            thought_signatures: None,
        }]))
    }
}

/// One entry of the script per request.
#[derive(Default)]
pub struct FakeClient {
    script: Mutex<VecDeque<Result<Vec<Step>, ChatError>>>,
    pub models: Vec<ModelInfo>,
    /// Before the first word of each answer.
    pub connecting: Duration,
    requests: Mutex<Vec<ModelRequest>>,
}

impl FakeClient {
    pub fn new(script: impl IntoIterator<Item = Vec<Step>>) -> Self {
        FakeClient {
            script: Mutex::new(script.into_iter().map(Ok).collect()),
            ..Default::default()
        }
    }

    /// The next request is refused.
    pub fn then_refuse(self, error: ChatError) -> Self {
        self.script.lock().unwrap().push_back(Err(error));
        self
    }

    /// And then answered again.
    pub fn then_answer(self, steps: Vec<Step>) -> Self {
        self.script.lock().unwrap().push_back(Ok(steps));
        self
    }

    /// Everything that was sent to the model.
    pub fn requests(&self) -> Vec<ModelRequest> {
        self.requests.lock().unwrap().clone()
    }
}

#[async_trait]
impl ModelClient for FakeClient {
    async fn models(&self) -> Result<Vec<ModelInfo>, ChatError> {
        Ok(self.models.clone())
    }

    async fn stream(&self, req: ModelRequest) -> Result<ModelStream, ChatError> {
        self.requests.lock().unwrap().push(req);
        tokio::time::sleep(self.connecting).await;
        let next = self.script.lock().unwrap().pop_front();
        let steps = next.expect("the script has no answer for this request")?;
        let events = futures::stream::iter(steps).filter_map(|step| async move {
            match step {
                Step::Event(e) => Some(Ok(e)),
                Step::Fail(e) => Some(Err(e)),
                Step::Wait(time) => {
                    tokio::time::sleep(time).await;
                    None
                }
                Step::Reached(there) => {
                    there.notify_one();
                    None
                }
            }
        });
        Ok(events.boxed())
    }
}
