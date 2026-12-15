//! Provider-neutral chat types and the [`LlmProvider`] trait.

mod anthropic;
pub mod mock;
mod openai_compat;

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
        }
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
