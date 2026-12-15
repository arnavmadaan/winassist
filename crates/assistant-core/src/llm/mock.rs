//! A scripted provider for tests and offline demos.

use super::*;
use std::sync::Mutex;

/// Returns pre-recorded responses in order and records every request.
pub struct MockProvider {
    script: Mutex<std::collections::VecDeque<Message>>,
    pub requests: Mutex<Vec<Vec<Message>>>,
}

impl MockProvider {
    pub fn new(script: Vec<Message>) -> Self {
        Self {
            script: Mutex::new(script.into()),
            requests: Mutex::new(vec![]),
        }
    }
}

#[async_trait]
impl LlmProvider for MockProvider {
    fn id(&self) -> &str {
        "mock"
    }
    fn model(&self) -> &str {
        "mock"
    }
    async fn chat(
        &self,
        messages: &[Message],
        _tools: &[ToolSpec],
    ) -> Result<ChatResponse, LlmError> {
        self.requests.lock().unwrap().push(messages.to_vec());
        let message = self
            .script
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Message::assistant("(mock script exhausted)"));
        Ok(ChatResponse {
            message,
            usage: Usage::default(),
        })
    }
}
