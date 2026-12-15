//! Provider-neutral chat types and the [`LlmProvider`] trait.

mod anthropic;
pub mod images;
pub mod mock;
mod openai_compat;
pub mod sse;

pub use anthropic::AnthropicProvider;
pub use openai_compat::OpenAiCompatProvider;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

/// A tool invocation requested by the model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// Arguments as a JSON value (already parsed from the provider's wire format).
    pub arguments: Value,
}

/// Provider-specific data that must be sent back verbatim on later requests
/// (DeepSeek `reasoning_content`, Claude `thinking` blocks). Only replayed to
/// the provider that produced it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Replay {
    pub provider: String,
    pub data: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    /// Text content. For `Role::Tool` this is the tool result (JSON text).
    #[serde(default)]
    pub content: String,
    /// Tool calls made by the assistant in this message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    /// For `Role::Tool`: the id of the call this result answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    /// For `Role::Tool`: whether the tool failed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_error: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay: Option<Replay>,
    /// Images attached to a user or tool message (screenshots). Never sent on
    /// assistant messages. See [`images`] for per-provider encoding.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImagePart>,
    /// For bulky tool results (window snapshots): a one-line summary that
    /// replaces the content once the result is old. See [`images::prune`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prune_note: Option<String>,
}

/// How much detail a vision model should spend on an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageDetail {
    Low,
    #[default]
    Auto,
    High,
}

impl ImageDetail {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Auto => "auto",
            Self::High => "high",
        }
    }
}

/// An inline image (base64), e.g. a JPEG screenshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImagePart {
    pub mime: String,
    pub data_b64: String,
    #[serde(default)]
    pub detail: ImageDetail,
}

impl ImagePart {
    pub fn data_url(&self) -> String {
        format!("data:{};base64,{}", self.mime, self.data_b64)
    }
}

impl Message {
    pub fn system(text: impl Into<String>) -> Self {
        Self::plain(Role::System, text)
    }
    pub fn user(text: impl Into<String>) -> Self {
        Self::plain(Role::User, text)
    }
    pub fn assistant(text: impl Into<String>) -> Self {
        Self::plain(Role::Assistant, text)
    }
    pub fn tool_result(
        call_id: impl Into<String>,
        content: impl Into<String>,
        is_error: bool,
    ) -> Self {
        Self {
            role: Role::Tool,
            content: content.into(),
            tool_calls: vec![],
            tool_call_id: Some(call_id.into()),
            is_error,
            replay: None,
            images: vec![],
            prune_note: None,
        }
    }
    fn plain(role: Role, text: impl Into<String>) -> Self {
        Self {
            role,
            content: text.into(),
            tool_calls: vec![],
            tool_call_id: None,
            is_error: false,
            replay: None,
            images: vec![],
            prune_note: None,
        }
    }
    /// Attach images (user and tool messages only).
    pub fn with_images(mut self, images: Vec<ImagePart>) -> Self {
        self.images = images;
        self
    }
}

/// A tool as advertised to the model.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    /// JSON Schema (object) for the arguments.
    pub parameters: Value,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, Clone)]
pub struct ChatResponse {
    /// The assistant message (text and/or tool calls).
    pub message: Message,
    pub usage: Usage,
}

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("no API key configured for {0}")]
    MissingKey(String),
    #[error("HTTP error talking to {provider}: {source}")]
    Http {
        provider: String,
        #[source]
        source: reqwest::Error,
    },
    #[error("{provider} returned {status}: {body}")]
    Api {
        provider: String,
        status: u16,
        body: String,
    },
    #[error("could not understand {provider} response: {detail}")]
    BadResponse { provider: String, detail: String },
    #[error("the model declined the request: {0}")]
    Refused(String),
}

#[async_trait]
pub trait LlmProvider: Send + Sync {
    /// Stable identifier, e.g. `deepseek`, `openai`, `anthropic`.
    fn id(&self) -> &str;
    fn model(&self) -> &str;
    async fn chat(
        &self,
        messages: &[Message],
        tools: &[ToolSpec],
    ) -> Result<ChatResponse, LlmError>;

    /// Like `chat`, but reports visible text as it is generated. Providers
    /// without streaming just call `chat` (no deltas).
    async fn chat_stream(
        &self,
        messages: &[Message],
        tools: &[ToolSpec],
        on_text: &(dyn for<'a> Fn(&'a str) + Send + Sync),
    ) -> Result<ChatResponse, LlmError> {
        let _ = on_text;
        self.chat(messages, tools).await
    }
}

/// Read an SSE response, feeding each event to `feed`. If the server ignored
/// `stream: true` and sent plain JSON, returns that JSON instead.
pub(crate) async fn read_stream(
    provider: &str,
    mut resp: reqwest::Response,
    mut feed: impl FnMut(Option<&str>, &str) -> Result<bool, String>,
) -> Result<Option<serde_json::Value>, LlmError> {
    let http = |e| LlmError::Http {
        provider: provider.into(),
        source: e,
    };
    let bad = |d: String| LlmError::BadResponse {
        provider: provider.into(),
        detail: d,
    };
    let is_sse = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("text/event-stream"));
    if !is_sse {
        let text = resp.text().await.map_err(http)?;
        return serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| bad(e.to_string()));
    }
    let mut parser = sse::SseParser::default();
    let mut done = false;
    while let Some(chunk) = resp.chunk().await.map_err(http)? {
        for (event, data) in parser.push(&chunk) {
            done |= feed(event.as_deref(), &data).map_err(&bad)?;
        }
        if done {
            break;
        }
    }
    if !done && let Some((event, data)) = parser.finish() {
        feed(event.as_deref(), &data).map_err(&bad)?;
    }
    Ok(None)
}

/// Which backend a profile talks to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    #[default]
    DeepSeek,
    OpenAi,
    Anthropic,
    /// Any other OpenAI-compatible endpoint (Ollama, LM Studio, OpenRouter, ...).
    Custom,
}

impl ProviderKind {
    pub const ALL: [ProviderKind; 4] =
        [Self::DeepSeek, Self::OpenAi, Self::Anthropic, Self::Custom];

    pub fn id(self) -> &'static str {
        match self {
            Self::DeepSeek => "deepseek",
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
            Self::Custom => "custom",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::DeepSeek => "DeepSeek",
            Self::OpenAi => "OpenAI",
            Self::Anthropic => "Anthropic Claude",
            Self::Custom => "Custom (OpenAI-compatible)",
        }
    }
    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::DeepSeek => "https://api.deepseek.com",
            Self::OpenAi => "https://api.openai.com/v1",
            Self::Anthropic => "https://api.anthropic.com",
            Self::Custom => "http://localhost:11434/v1",
        }
    }
    /// Default model. Verified against provider docs on 2026-12-15; see
    /// docs/research/llm-providers.md.
    pub fn default_model(self) -> &'static str {
        match self {
            Self::DeepSeek => "deepseek-flash",
            Self::OpenAi => "gpt-6-luna",
            Self::Anthropic => "claude-opus-5-5",
            Self::Custom => "llama3.1",
        }
    }
    /// Whether this provider accepts images inside tool results. When it
    /// doesn't, images are hoisted into a user message after the tool results
    /// (see [`images::hoist_tool_images`]). DeepSeek: per its vision guide,
    /// images are allowed in user and tool messages. OpenAI Chat Completions
    /// and unknown endpoints: assume not.
    pub fn tool_images(self) -> bool {
        matches!(self, Self::DeepSeek | Self::Anthropic)
    }
    /// Whether the default model of this provider accepts images at all.
    pub fn default_supports_images(self) -> bool {
        !matches!(self, Self::Custom)
    }
    pub fn suggested_models(self) -> &'static [&'static str] {
        match self {
            Self::DeepSeek => &["deepseek-flash", "deepseek-v4-pro"],
            Self::OpenAi => &["gpt-6-luna", "gpt-6.3-astra"],
            Self::Anthropic => &["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"],
            Self::Custom => &[],
        }
    }
}

/// How hard the model should think. `Off` is fastest; DeepSeek and OpenAI-compatible
/// providers map it to "thinking disabled". Claude Opus 5.5 cannot disable thinking,
/// so `Off` maps to effort `low` there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Reasoning {
    #[default]
    Off,
    Low,
    High,
}

/// Everything needed to build a provider.
#[derive(Debug, Clone)]
pub struct ProviderSettings {
    pub kind: ProviderKind,
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub reasoning: Reasoning,
    /// The model accepts image input. If false, images are replaced by a note
    /// and `screen_screenshot` is not offered.
    pub supports_images: bool,
}

pub fn build_provider(s: ProviderSettings) -> Result<Box<dyn LlmProvider>, LlmError> {
    if s.api_key.trim().is_empty() && s.kind != ProviderKind::Custom {
        return Err(LlmError::MissingKey(s.kind.label().to_string()));
    }
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(180))
        .build()
        .map_err(|e| LlmError::Http {
            provider: s.kind.id().into(),
            source: e,
        })?;
    Ok(match s.kind {
        ProviderKind::Anthropic => Box::new(AnthropicProvider::new(http, s)),
        _ => Box::new(OpenAiCompatProvider::new(http, s)),
    })
}
