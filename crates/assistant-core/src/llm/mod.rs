//! Provider-neutral chat types and the [`LlmProvider`] trait.

mod anthropic;
pub mod images;
pub mod mock;
mod openai_compat;
mod openai_responses;
pub mod sse;

pub use anthropic::AnthropicProvider;
pub use openai_compat::OpenAiCompatProvider;
pub use openai_responses::OpenAiResponsesProvider;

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
    #[error("{0}")]
    BadAddress(String),
    #[error("{}", http_message(provider, source))]
    Http {
        provider: String,
        #[source]
        source: reqwest::Error,
    },
    #[error("{}", api_message(provider, *status, body))]
    Api {
        provider: String,
        status: u16,
        body: String,
    },
    #[error("could not understand {provider} response: {detail}")]
    BadResponse { provider: String, detail: String },
    /// The reply stopped before it was complete (connection dropped, server
    /// error mid-stream, or the output limit was hit during a tool call).
    /// Nothing from it is run.
    #[error("{provider} stopped before finishing: {detail}")]
    Interrupted { provider: String, detail: String },
    #[error("the model declined the request: {0}")]
    Refused(String),
}

/// Whether `address` can be the start of a request. The error is for people.
pub fn check_address(address: &str) -> Result<(), String> {
    let address = address.trim();
    match reqwest::Url::parse(address) {
        Ok(u) if matches!(u.scheme(), "http" | "https") && u.has_host() => Ok(()),
        _ if address.is_empty() => Err("Enter the service's address in Settings.".into()),
        _ => Err(format!(
            "\"{address}\" is not a web address. In Settings, set Address to the one your service \
             gives, starting with https:// (or http:// for a server on this PC)."
        )),
    }
}

fn http_message(provider: &str, e: &reqwest::Error) -> String {
    if e.is_timeout() {
        return format!("{provider} did not answer in time. Try again in a moment.");
    }
    if e.is_connect() {
        return format!(
            "Could not reach {provider}. Check your internet connection and the Address in Settings."
        );
    }
    // reqwest hides the interesting part in the source chain.
    let mut detail = e.to_string();
    let mut cur = std::error::Error::source(e);
    while let Some(s) = cur {
        detail = s.to_string();
        cur = s.source();
    }
    format!("Lost the connection to {provider}: {detail}")
}

/// Error text for people: what went wrong, what to do, then the provider's words.
fn api_message(provider: &str, status: u16, body: &str) -> String {
    let said = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            v.pointer("/error/message")
                .or_else(|| v.get("message"))
                .or_else(|| v.get("error"))
                .and_then(Value::as_str)
                .map(String::from)
        })
        .unwrap_or_else(|| body.trim().to_string());
    let hint = match status {
        401 => "The API key was not accepted. Check it in Settings.",
        402 => "Your account with this provider is out of credit.",
        403 => "This API key is not allowed to do that.",
        404 => "Not found. Check the model name and Address in Settings.",
        429 if body.contains("insufficient_quota") => {
            "Your account with this provider is out of credit."
        }
        429 => "Too many requests right now. Wait a moment and try again.",
        500..=599 => "The provider is having problems. Try again in a moment.",
        _ => "The request was refused.",
    };
    if said.is_empty() || said == "{}" {
        return format!("{hint} ({provider} {status})");
    }
    format!("{hint} ({provider} {status}: {said})")
}

/// Waits between attempts when a provider is briefly unavailable.
const RETRY_WAITS_MS: [u64; 2] = [800, 3000];
/// Longest `Retry-After` WinAssist waits for; beyond that the user is told.
const MAX_RETRY_AFTER_SECS: u64 = 20;

/// Send a request, retrying brief outages (connection failures, 429, 5xx).
/// Nothing has been shown or run at this point, so a retry is always safe.
/// Returns only successful responses.
pub(crate) async fn send(
    provider: &str,
    req: reqwest::RequestBuilder,
) -> Result<reqwest::Response, LlmError> {
    let mut attempt = 0;
    loop {
        // A request that could not be built (a bad header, say) can't be cloned;
        // sending it returns the reason.
        let Some(this) = req.try_clone() else {
            return req.send().await.map_err(|source| LlmError::Http {
                provider: provider.into(),
                source,
            });
        };
        let backoff = RETRY_WAITS_MS.get(attempt).copied();
        attempt += 1;
        let wait = match this.send().await {
            Ok(r) if r.status().is_success() => return Ok(r),
            Ok(r) => {
                let status = r.status().as_u16();
                let after = r
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.trim().parse::<u64>().ok());
                let body = r.text().await.unwrap_or_default();
                let brief = matches!(status, 408 | 429 | 500..=599)
                    && !body.contains("insufficient_quota")
                    && after.is_none_or(|s| s <= MAX_RETRY_AFTER_SECS);
                match backoff.filter(|_| brief) {
                    Some(ms) => after.map_or(ms, |s| (s * 1000).max(ms)),
                    None => {
                        return Err(LlmError::Api {
                            provider: provider.into(),
                            status,
                            body: openai_compat::truncate(&body, 2000),
                        });
                    }
                }
            }
            Err(e) => match backoff.filter(|_| e.is_connect()) {
                Some(ms) => ms,
                None => {
                    return Err(LlmError::Http {
                        provider: provider.into(),
                        source: e,
                    });
                }
            },
        };
        tracing::info!(provider, attempt, wait, "retrying model request");
        tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
    }
}

/// Tool arguments must be a JSON object. Anything else is kept under
/// `__invalid_json` so the tool layer can tell the model what was wrong.
pub(crate) fn parse_arguments(raw: &str) -> Value {
    if raw.trim().is_empty() {
        return serde_json::json!({});
    }
    match serde_json::from_str::<Value>(raw) {
        Ok(v @ Value::Object(_)) => v,
        Ok(Value::Null) => serde_json::json!({}),
        _ => serde_json::json!({"__invalid_json": raw}),
    }
}

/// Appended to a text reply that hit the output limit.
pub(crate) const CUT_OFF_NOTE: &str = "\n\n(This reply was cut off because it got too long.)";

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

/// Read an SSE response, feeding each event to `feed`, which returns whether
/// the stream is over. If the server ignored `stream: true` and sent plain
/// JSON, returns that JSON instead.
pub(crate) async fn read_stream(
    provider: &str,
    mut resp: reqwest::Response,
    mut feed: impl FnMut(Option<&str>, &str) -> Result<bool, String>,
) -> Result<Option<Value>, LlmError> {
    let http = |e| LlmError::Http {
        provider: provider.into(),
        source: e,
    };
    let stopped = |detail: String| LlmError::Interrupted {
        provider: provider.into(),
        detail,
    };
    let is_json = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("application/json"));
    if is_json {
        let text = resp.text().await.map_err(http)?;
        return serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| LlmError::BadResponse {
                provider: provider.into(),
                detail: e.to_string(),
            });
    }
    let mut parser = sse::SseParser::default();
    while let Some(chunk) = resp.chunk().await.map_err(http)? {
        for (event, data) in parser.push(&chunk) {
            if feed(event.as_deref(), &data).map_err(stopped)? {
                return Ok(None);
            }
        }
    }
    if let Some((event, data)) = parser.finish() {
        feed(event.as_deref(), &data).map_err(stopped)?;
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
    /// Default model. Verified against provider docs on 2026-12-22; see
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
    /// images are allowed in user and tool messages. OpenAI and unknown
    /// endpoints: always send them in a user message, which works everywhere.
    pub fn tool_images(self) -> bool {
        matches!(self, Self::DeepSeek | Self::Anthropic)
    }
    /// Whether to try images (screenshots). Unknown endpoints get them too: if
    /// the model refuses, the agent repeats the request without them.
    pub fn default_supports_images(self) -> bool {
        true
    }
    pub fn suggested_models(self) -> &'static [&'static str] {
        match self {
            Self::DeepSeek => &["deepseek-flash", "deepseek-v4-pro"],
            Self::OpenAi => &["gpt-6-luna", "gpt-6.3-astra"],
            Self::Anthropic => &[
                "claude-opus-5-5",
                "claude-opus-5-6",
                "claude-sonnet-5-6",
                "claude-haiku-5-5",
            ],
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

pub fn build_provider(mut s: ProviderSettings) -> Result<Box<dyn LlmProvider>, LlmError> {
    s.base_url = s.base_url.trim().to_string();
    check_address(&s.base_url).map_err(LlmError::BadAddress)?;
    if s.api_key.trim().is_empty() && s.kind != ProviderKind::Custom {
        return Err(LlmError::MissingKey(s.kind.label().to_string()));
    }
    let http = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(15))
        // Time without any data, not for the whole reply: long answers and
        // deep thinking stream for minutes.
        .read_timeout(std::time::Duration::from_secs(180))
        .build()
        .map_err(|e| LlmError::Http {
            provider: s.kind.id().into(),
            source: e,
        })?;
    Ok(match s.kind {
        ProviderKind::Anthropic => Box::new(AnthropicProvider::new(http, s)),
        ProviderKind::OpenAi => Box::new(OpenAiResponsesProvider::new(http, s)),
        ProviderKind::DeepSeek | ProviderKind::Custom => {
            Box::new(OpenAiCompatProvider::new(http, s))
        }
    })
}
