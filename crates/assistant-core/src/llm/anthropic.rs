//! Anthropic Messages API client (raw HTTP; there is no official Rust SDK).

use super::*;
use serde_json::{Map, json};

const API_VERSION: &str = "2026-10-21";
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
const THINKING_BETA: &str = "thinking-binding-controls-2026-08-01";
const MAX_TOKENS: u32 = 32_000;

pub struct AnthropicProvider {
    http: reqwest::Client,
    s: ProviderSettings,
}

impl AnthropicProvider {
    pub fn new(http: reqwest::Client, s: ProviderSettings) -> Self {
        Self { http, s }
    }
}

/// Models that support the server-side refusal fallback (`fallbacks: "default"`).
fn supports_fallbacks(model: &str) -> bool {
    [
        "claude-opus-5-6",
        "claude-opus-5-5",
        "claude-opus-5",
        "claude-sonnet-5-6",
        "claude-sonnet-5-5",
        "claude-fable-5-1",
        "claude-fable-5-2",
    ]
    .contains(&model)
}

/// Claude 4.6 and later think adaptively and take an effort level. Older
/// models (Haiku 4.5, Sonnet 4.5, ...) reject both settings.
fn adaptive_thinking(model: &str) -> bool {
    let Some(rest) = model.strip_prefix("claude-") else {
        return false;
    };
    // "claude-<family>-<major>-<minor>"; the oldest ids put the number first.
    let mut nums = rest.split('-').map(|p| p.parse::<u32>().ok());
    if nums.next().flatten().is_some() {
        return false;
    }
    match (nums.next().flatten(), nums.next().flatten()) {
        // The second number may be a date ("claude-sonnet-4-20250514").
        (Some(4), Some(minor)) => (6..100).contains(&minor),
        (Some(major), _) => major >= 5,
        _ => false,
    }
}

fn is_thinking(b: &Value) -> bool {
    matches!(
        b["type"].as_str(),
        Some("thinking") | Some("redacted_thinking")
    )
}

/// After a refusal fallback, what the first model thought or wanted to run
/// before the last `fallback` marker must be neither run nor sent back.
fn drop_before_fallback(blocks: &[Value]) -> Vec<Value> {
    let last = blocks.iter().rposition(|b| b["type"] == "fallback");
    blocks
        .iter()
        .enumerate()
        .filter(|(i, b)| {
            last.is_none_or(|l| *i >= l) || !(is_thinking(b) || b["type"] == "tool_use")
        })
        .map(|(_, b)| b.clone())
        .collect()
}

pub(crate) fn build_body(s: &ProviderSettings, messages: &[Message], tools: &[ToolSpec]) -> Value {
    let system: Vec<&str> = messages
        .iter()
        .filter(|m| m.role == Role::System)
        .map(|m| m.content.as_str())
        .collect();
    let messages = images::prepare(messages, s.supports_images, true);
    let mut out: Vec<Value> = vec![];
    for m in messages.iter().filter(|m| m.role != Role::System) {
        match m.role {
            Role::User => {
                let mut blocks = vec![json!({"type": "text", "text": m.content})];
                blocks.extend(m.images.iter().map(image_block));
                out.push(json!({"role": "user", "content": blocks}))
            }
            Role::Tool => {
                let content = if m.images.is_empty() {
                    json!(m.content)
                } else {
                    let mut c = vec![json!({"type": "text", "text": m.content})];
                    c.extend(m.images.iter().map(image_block));
                    Value::Array(c)
                };
                let block = json!({
                    "type": "tool_result",
                    "tool_use_id": m.tool_call_id.clone().unwrap_or_default(),
                    "content": content,
                    "is_error": m.is_error,
                });
                // All results for one assistant turn must go in a single user message.
                match out.last_mut() {
                    Some(last)
                        if last["role"] == "user"
                            && last["content"][0]["type"] == "tool_result" =>
                    {
                        last["content"].as_array_mut().unwrap().push(block);
                    }
                    _ => out.push(json!({"role": "user", "content": [block]})),
                }
            }
            Role::Assistant => {
                // Replay Claude's own content verbatim (keeps thinking blocks valid).
                if let Some(r) = m.replay.as_ref().filter(|r| r.provider == "anthropic") {
                    let mut blocks = r.data.as_array().cloned().unwrap_or_default();
                    if !supports_fallbacks(&s.model)
                        && blocks.iter().any(|b| b["type"] == "fallback")
                    {
                        // The model was switched to one that doesn't know them.
                        blocks.retain(|b| b["type"] != "fallback" && !is_thinking(b));
                    }
                    if !blocks.is_empty() {
                        out.push(json!({"role": "assistant", "content": blocks}));
                    }
                    continue;
                }
                let mut blocks = vec![];
                if !m.content.is_empty() {
                    blocks.push(json!({"type": "text", "text": m.content}));
                }
                for c in &m.tool_calls {
                    blocks.push(json!({"type": "tool_use", "id": c.id, "name": c.name, "input": c.arguments}));
                }
                if !blocks.is_empty() {
                    out.push(json!({"role": "assistant", "content": blocks}));
                }
            }
            Role::System => unreachable!(),
        }
    }
    let mut body = Map::new();
    body.insert("model".into(), json!(s.model));
    body.insert("max_tokens".into(), json!(MAX_TOKENS));
    if !system.is_empty() {
        body.insert("system".into(), json!(system.join("\n\n")));
    }
    body.insert("messages".into(), Value::Array(out));
    if !tools.is_empty() {
        let t: Vec<Value> = tools
            .iter()
            .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.parameters}))
            .collect();
        body.insert("tools".into(), Value::Array(t));
    }
    if adaptive_thinking(&s.model) {
        // Thinking cannot be turned off on the current models, so "Off" maps to
        // the lowest effort.
        let effort = match s.reasoning {
            Reasoning::Off | Reasoning::Low => "low",
            Reasoning::High => "high",
        };
        body.insert("output_config".into(), json!({"effort": effort}));
        // Claude ties each thinking block to the exact history before it, and
        // rejects the request if that changed. WinAssist does change it: old
        // screenshots are pruned, and tools or folders can change in Settings.
        // Ask Claude to skip the affected thinking instead of failing.
        body.insert(
            "thinking".into(),
            json!({"type": "adaptive", "block_binding": {"prefix_mismatch_behavior": "drop_block"}}),
        );
    }
    if supports_fallbacks(&s.model) {
        body.insert("fallbacks".into(), json!("default"));
    }
    Value::Object(body)
}

fn image_block(i: &ImagePart) -> Value {
    json!({"type": "image", "source": {"type": "base64", "media_type": i.mime, "data": i.data_b64}})
}

pub(crate) fn parse_response(v: &Value) -> Result<ChatResponse, LlmError> {
    let bad = |d: &str| LlmError::BadResponse {
        provider: "anthropic".into(),
        detail: d.into(),
    };
    if v.get("stop_reason").and_then(Value::as_str) == Some("refusal") {
        let why = v
            .pointer("/stop_details/explanation")
            .and_then(Value::as_str)
            .unwrap_or("no reason given");
        return Err(LlmError::Refused(why.to_string()));
    }
    let blocks = v
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| bad("missing content"))?;
    let blocks = drop_before_fallback(blocks);
    let mut text = String::new();
    let mut tool_calls = vec![];
    for b in &blocks {
        match b.get("type").and_then(Value::as_str) {
            Some("text") => {
                text.push_str(b.get("text").and_then(Value::as_str).unwrap_or_default())
            }
            Some("tool_use") => tool_calls.push(ToolCall {
                id: b
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| bad("tool_use without id"))?
                    .into(),
                name: b
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| bad("tool_use without name"))?
                    .into(),
                arguments: b
                    .get("input")
                    .filter(|i| i.is_object())
                    .cloned()
                    .unwrap_or(json!({})),
            }),
            _ => {} // thinking blocks etc. are kept via replay
        }
    }
    let stop = v.get("stop_reason").and_then(Value::as_str);
    let stopped = |detail: String| LlmError::Interrupted {
        provider: "anthropic".into(),
        detail,
    };
    match stop {
        Some("max_tokens" | "model_context_window_exceeded") => {
            // A cut-off tool call must never run with half its arguments.
            if !tool_calls.is_empty() || text.trim().is_empty() {
                return Err(stopped(
                    "the reply got too long. Ask for it in smaller parts.".into(),
                ));
            }
            text.push_str(CUT_OFF_NOTE);
        }
        Some("tool_use") | None => {}
        Some(other) if !tool_calls.is_empty() => {
            return Err(stopped(format!("unexpected stop ({other})")));
        }
        _ => {}
    }
    let usage = Usage {
        input_tokens: v
            .pointer("/usage/input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        output_tokens: v
            .pointer("/usage/output_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
    };
    Ok(ChatResponse {
        message: Message {
            role: Role::Assistant,
            content: text,
            tool_calls,
            tool_call_id: None,
            is_error: false,
            replay: Some(Replay {
                provider: "anthropic".into(),
                data: Value::Array(blocks),
            }),
            images: vec![],
            prune_note: None,
        },
        usage,
    })
}

#[async_trait]
impl LlmProvider for AnthropicProvider {
    fn id(&self) -> &str {
        "anthropic"
    }
    fn model(&self) -> &str {
        &self.s.model
    }

    async fn chat(
        &self,
        messages: &[Message],
        tools: &[ToolSpec],
    ) -> Result<ChatResponse, LlmError> {
        self.chat_stream(messages, tools, &|_| {}).await
    }

    async fn chat_stream(
        &self,
        messages: &[Message],
        tools: &[ToolSpec],
        on_text: &(dyn for<'a> Fn(&'a str) + Send + Sync),
    ) -> Result<ChatResponse, LlmError> {
        let mut body = build_body(&self.s, messages, tools);
        body["stream"] = json!(true);
        let url = format!("{}/v1/messages", self.s.base_url.trim_end_matches('/'));
        let mut betas = vec![];
        if body.get("fallbacks").is_some() {
            betas.push(FALLBACK_BETA);
        }
        if body.get("thinking").is_some() {
            betas.push(THINKING_BETA);
        }
        let mut req = self
            .http
            .post(url)
            .header("x-api-key", &self.s.api_key)
            .header("anthropic-version", API_VERSION)
            .json(&body);
        if !betas.is_empty() {
            req = req.header("anthropic-beta", betas.join(","));
        }
        let resp = super::send("anthropic", req).await?;
        let mut asm = super::sse::AnthropicAssembler::default();
        let plain = super::read_stream("anthropic", resp, |event, data| {
            if let Some(t) = asm.feed(event, data)? {
                on_text(&t);
            }
            Ok(asm.done)
        })
        .await?;
        let v = match plain {
            Some(v) => v,
            None if asm.done => asm.finish(),
            None => {
                return Err(LlmError::Interrupted {
                    provider: "anthropic".into(),
                    detail: "the connection closed early".into(),
                });
            }
        };
        parse_response(&v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s() -> ProviderSettings {
        ProviderSettings {
            kind: ProviderKind::Anthropic,
            base_url: "https://api.anthropic.com".into(),
            model: "claude-opus-5-5".into(),
            api_key: "k".into(),
            reasoning: Reasoning::Off,
            supports_images: true,
        }
    }

    #[test]
    fn groups_tool_results_into_one_user_message() {
        let mut a = Message::assistant("");
        a.tool_calls = vec![
            ToolCall {
                id: "t1".into(),
                name: "a".into(),
                arguments: json!({}),
            },
            ToolCall {
                id: "t2".into(),
                name: "b".into(),
                arguments: json!({}),
            },
        ];
        let msgs = vec![
            Message::system("sys"),
            Message::user("hi"),
            a,
            Message::tool_result("t1", "r1", false),
            Message::tool_result("t2", "r2", true),
        ];
        let b = build_body(&s(), &msgs, &[]);
        assert_eq!(b["system"], "sys");
        let m = b["messages"].as_array().unwrap();
        assert_eq!(m.len(), 3);
        assert_eq!(m[2]["content"].as_array().unwrap().len(), 2);
        assert_eq!(m[2]["content"][1]["is_error"], true);
        assert_eq!(b["output_config"]["effort"], "low");
        assert_eq!(b["fallbacks"], "default");
    }

    #[test]
    fn parses_and_replays_blocks() {
        let v = json!({"content": [
            {"type": "thinking", "thinking": "", "signature": "sig"},
            {"type": "text", "text": "Sure."},
            {"type": "tool_use", "id": "toolu_1", "name": "files_list", "input": {"path": "~"}}
        ], "stop_reason": "tool_use", "usage": {"input_tokens": 3, "output_tokens": 4}});
        let r = parse_response(&v).unwrap();
        assert_eq!(r.message.content, "Sure.");
        assert_eq!(r.message.tool_calls[0].name, "files_list");
        let b = build_body(&s(), &[Message::user("x"), r.message], &[]);
        assert_eq!(b["messages"][1]["content"][0]["type"], "thinking");
    }

    #[test]
    fn settings_match_the_model_generation() {
        for m in [
            "claude-opus-5-5",
            "claude-opus-5-6",
            "claude-haiku-5-5",
            "claude-opus-5",
            "claude-sonnet-4-6",
        ] {
            assert!(adaptive_thinking(m), "{m}");
        }
        for m in [
            "claude-haiku-4-5",
            "claude-sonnet-4-20250514",
            "claude-3-5-haiku-20241022",
            "other",
        ] {
            assert!(!adaptive_thinking(m), "{m}");
        }
        let b = build_body(&s(), &[Message::user("x")], &[]);
        assert_eq!(
            b["thinking"]["block_binding"]["prefix_mismatch_behavior"],
            "drop_block"
        );
        let old = ProviderSettings {
            model: "claude-haiku-4-5".into(),
            ..s()
        };
        let b = build_body(&old, &[Message::user("x")], &[]);
        assert!(b.get("thinking").is_none() && b.get("output_config").is_none());
    }

    #[test]
    fn nothing_from_before_a_fallback_runs_or_is_replayed() {
        let v = json!({"stop_reason": "tool_use", "content": [
            {"type": "thinking", "thinking": "", "signature": "a"},
            {"type": "text", "text": "Let me "},
            {"type": "tool_use", "id": "t0", "name": "files_delete", "input": {"path": "x"}},
            {"type": "fallback", "from": {"model": "a"}, "to": {"model": "b"}},
            {"type": "thinking", "thinking": "", "signature": "b"},
            {"type": "tool_use", "id": "t1", "name": "files_list", "input": {"path": "~"}}
        ]});
        let r = parse_response(&v).unwrap();
        assert_eq!(r.message.tool_calls.len(), 1);
        assert_eq!(r.message.tool_calls[0].id, "t1");
        let kinds = |b: &Value| -> Vec<String> {
            b["messages"][0]["content"]
                .as_array()
                .unwrap()
                .iter()
                .map(|b| b["type"].as_str().unwrap().to_string())
                .collect()
        };
        let b = build_body(&s(), std::slice::from_ref(&r.message), &[]);
        assert_eq!(kinds(&b), ["text", "fallback", "thinking", "tool_use"]);
        let haiku = ProviderSettings {
            model: "claude-haiku-5-5".into(),
            ..s()
        };
        let b = build_body(&haiku, &[r.message], &[]);
        assert_eq!(kinds(&b), ["text", "tool_use"]);
    }

    #[test]
    fn cut_off_replies() {
        let call = json!({"type": "tool_use", "id": "t", "name": "files_write", "input": {}});
        let v = json!({"stop_reason": "max_tokens", "content": [call]});
        assert!(matches!(
            parse_response(&v),
            Err(LlmError::Interrupted { .. })
        ));
        let v = json!({"stop_reason": "max_tokens", "content": [{"type": "text", "text": "a"}]});
        assert!(
            parse_response(&v)
                .unwrap()
                .message
                .content
                .contains("cut off")
        );
    }

    #[test]
    fn refusal_is_an_error() {
        let v = json!({"content": [], "stop_reason": "refusal", "stop_details": {"explanation": "nope"}});
        assert!(matches!(parse_response(&v), Err(LlmError::Refused(_))));
    }

    #[test]
    fn images_in_tool_results_and_user_messages() {
        let img = ImagePart {
            mime: "image/jpeg".into(),
            data_b64: "QUJD".into(),
            detail: ImageDetail::Auto,
        };
        let mut a = Message::assistant("");
        a.tool_calls.push(ToolCall {
            id: "t1".into(),
            name: "screen_screenshot".into(),
            arguments: json!({}),
        });
        let msgs = vec![
            Message::user("look").with_images(vec![img.clone()]),
            a,
            Message::tool_result("t1", "{}", false).with_images(vec![img]),
        ];
        let b = build_body(&s(), &msgs, &[]);
        let image = json!({"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": "QUJD"}});
        assert_eq!(b["messages"][0]["content"][1], image);
        assert_eq!(
            b["messages"][2]["content"][0]["content"],
            json!([{"type": "text", "text": "{}"}, image])
        );
    }
}
