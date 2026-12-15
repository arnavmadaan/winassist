//! OpenAI-compatible Chat Completions client. Used for DeepSeek (default),
//! OpenAI, and any custom endpoint that speaks the same wire format.

use super::*;
use serde_json::{Map, json};

pub struct OpenAiCompatProvider {
    http: reqwest::Client,
    s: ProviderSettings,
}

impl OpenAiCompatProvider {
    pub fn new(http: reqwest::Client, s: ProviderSettings) -> Self {
        Self { http, s }
    }

    fn endpoint(&self) -> String {
        format!("{}/chat/completions", self.s.base_url.trim_end_matches('/'))
    }
}

/// Build the JSON request body. Pure so it can be unit-tested.
pub(crate) fn build_body(s: &ProviderSettings, messages: &[Message], tools: &[ToolSpec]) -> Value {
    let provider = s.kind.id();
    let messages = images::prepare(messages, s.supports_images, s.kind.tool_images());
    let msgs: Vec<Value> = messages
        .iter()
        .map(|m| encode_message(provider, m))
        .collect();
    let mut body = Map::new();
    body.insert("model".into(), json!(s.model));
    body.insert("messages".into(), Value::Array(msgs));
    if !tools.is_empty() {
        let t: Vec<Value> = tools
            .iter()
            .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.parameters}}))
            .collect();
        body.insert("tools".into(), Value::Array(t));
        body.insert("tool_choice".into(), json!("auto"));
    }
    match (s.kind, s.reasoning) {
        // DeepSeek: thinking is ON by default, so turn it off explicitly for speed.
        (ProviderKind::DeepSeek, Reasoning::Off) => {
            body.insert("thinking".into(), json!({"type": "disabled"}));
        }
        (ProviderKind::DeepSeek, r) => {
            body.insert("thinking".into(), json!({"type": "enabled"}));
            body.insert(
                "reasoning_effort".into(),
                json!(if r == Reasoning::Low { "low" } else { "high" }),
            );
        }
        (ProviderKind::OpenAi, Reasoning::Low) => {
            body.insert("reasoning_effort".into(), json!("low"));
        }
        (ProviderKind::OpenAi, Reasoning::High) => {
            body.insert("reasoning_effort".into(), json!("high"));
        }
        _ => {}
    }
    Value::Object(body)
}

fn encode_message(provider: &str, m: &Message) -> Value {
    match m.role {
        Role::System => json!({"role": "system", "content": m.content}),
        Role::User => json!({"role": "user", "content": content_with_images(m)}),
        Role::Tool => json!({
            "role": "tool",
            "tool_call_id": m.tool_call_id.clone().unwrap_or_default(),
            "content": content_with_images(m),
        }),
        Role::Assistant => {
            let mut o = Map::new();
            o.insert("role".into(), json!("assistant"));
            o.insert(
                "content".into(),
                if m.content.is_empty() {
                    Value::Null
                } else {
                    json!(m.content)
                },
            );
            if !m.tool_calls.is_empty() {
                let calls: Vec<Value> = m
                    .tool_calls
                    .iter()
                    .map(|c| json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.arguments.to_string()}}))
                    .collect();
                o.insert("tool_calls".into(), Value::Array(calls));
            }
            // DeepSeek thinking mode + tools: reasoning_content MUST be sent back,
            // otherwise the API returns 400.
            if let Some(r) = &m.replay
                && r.provider == provider
                && let Some(rc) = r.data.get("reasoning_content")
            {
                o.insert("reasoning_content".into(), rc.clone());
            }
            Value::Object(o)
        }
    }
}

/// Plain string, or `[text, image_url…]` parts when the message has images.
fn content_with_images(m: &Message) -> Value {
    if m.images.is_empty() {
        return json!(m.content);
    }
    let mut parts = vec![json!({"type": "text", "text": m.content})];
    for i in &m.images {
        parts.push(json!({"type": "image_url", "image_url": {"url": i.data_url(), "detail": i.detail.as_str()}}));
    }
    Value::Array(parts)
}

/// Parse a Chat Completions response. Pure so it can be unit-tested.
pub(crate) fn parse_response(provider: &str, v: &Value) -> Result<ChatResponse, LlmError> {
    let bad = |d: &str| LlmError::BadResponse {
        provider: provider.into(),
        detail: d.into(),
    };
    let msg = v
        .pointer("/choices/0/message")
        .ok_or_else(|| bad("missing choices[0].message"))?;
    let content = msg
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let mut tool_calls = vec![];
    if let Some(calls) = msg.get("tool_calls").and_then(Value::as_array) {
        for c in calls {
            let id = c
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| bad("tool call without id"))?;
            let name = c
                .pointer("/function/name")
                .and_then(Value::as_str)
                .ok_or_else(|| bad("tool call without name"))?;
            let raw = c
                .pointer("/function/arguments")
                .and_then(Value::as_str)
                .unwrap_or("{}");
            // Keep malformed JSON as a string so the agent can report the error to the model.
            let arguments = serde_json::from_str(if raw.trim().is_empty() { "{}" } else { raw })
                .unwrap_or_else(|_| json!({"__invalid_json": raw}));
            tool_calls.push(ToolCall {
                id: id.into(),
                name: name.into(),
                arguments,
            });
        }
    }
    let replay = msg
        .get("reasoning_content")
        .filter(|r| !r.is_null())
        .map(|rc| Replay {
            provider: provider.into(),
            data: json!({"reasoning_content": rc}),
        });
    let usage = Usage {
        input_tokens: v
            .pointer("/usage/prompt_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        output_tokens: v
            .pointer("/usage/completion_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
    };
    Ok(ChatResponse {
        message: Message {
            role: Role::Assistant,
            content,
            tool_calls,
            tool_call_id: None,
            is_error: false,
            replay,
            images: vec![],
            prune_note: None,
        },
        usage,
    })
}

#[async_trait]
impl LlmProvider for OpenAiCompatProvider {
    fn id(&self) -> &str {
        self.s.kind.id()
    }
    fn model(&self) -> &str {
        &self.s.model
    }

    async fn chat(
        &self,
        messages: &[Message],
        tools: &[ToolSpec],
    ) -> Result<ChatResponse, LlmError> {
        let provider = self.id().to_string();
        let body = build_body(&self.s, messages, tools);
        let mut req = self.http.post(self.endpoint()).json(&body);
        if !self.s.api_key.is_empty() {
            req = req.bearer_auth(&self.s.api_key);
        }
        let resp = req.send().await.map_err(|e| LlmError::Http {
            provider: provider.clone(),
            source: e,
        })?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| LlmError::Http {
            provider: provider.clone(),
            source: e,
        })?;
        if !status.is_success() {
            return Err(LlmError::Api {
                provider,
                status: status.as_u16(),
                body: truncate(&text, 2000),
            });
        }
        let v: Value = serde_json::from_str(&text).map_err(|e| LlmError::BadResponse {
            provider: provider.clone(),
            detail: e.to_string(),
        })?;
        parse_response(&provider, &v)
    }

    async fn chat_stream(
        &self,
        messages: &[Message],
        tools: &[ToolSpec],
        on_text: &(dyn for<'a> Fn(&'a str) + Send + Sync),
    ) -> Result<ChatResponse, LlmError> {
        let provider = self.id().to_string();
        let mut body = build_body(&self.s, messages, tools);
        body["stream"] = json!(true);
        if matches!(self.s.kind, ProviderKind::DeepSeek | ProviderKind::OpenAi) {
            body["stream_options"] = json!({"include_usage": true});
        }
        let mut req = self.http.post(self.endpoint()).json(&body);
        if !self.s.api_key.is_empty() {
            req = req.bearer_auth(&self.s.api_key);
        }
        let resp = req.send().await.map_err(|e| LlmError::Http {
            provider: provider.clone(),
            source: e,
        })?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(LlmError::Api {
                provider,
                status: status.as_u16(),
                body: truncate(&text, 2000),
            });
        }
        let mut asm = super::sse::OpenAiAssembler::default();
        let plain = super::read_stream(&provider, resp, |_, data| {
            if let Some(t) = asm.feed(data)? {
                on_text(&t);
            }
            Ok(asm.done)
        })
        .await?;
        let v = plain.unwrap_or_else(|| asm.finish());
        parse_response(&provider, &v)
    }
}

pub(crate) fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(kind: ProviderKind, reasoning: Reasoning) -> ProviderSettings {
        ProviderSettings {
            kind,
            base_url: kind.default_base_url().into(),
            model: kind.default_model().into(),
            api_key: "k".into(),
            reasoning,
            supports_images: true,
        }
    }

    #[test]
    fn deepseek_off_disables_thinking() {
        let b = build_body(
            &settings(ProviderKind::DeepSeek, Reasoning::Off),
            &[Message::user("hi")],
            &[],
        );
        assert_eq!(b["thinking"]["type"], "disabled");
        assert!(b.get("tools").is_none());
        assert_eq!(b["model"], "deepseek-flash");
    }

    #[test]
    fn deepseek_replays_reasoning_content() {
        let mut a = Message::assistant("");
        a.tool_calls.push(ToolCall {
            id: "c1".into(),
            name: "x".into(),
            arguments: json!({"a": 1}),
        });
        a.replay = Some(Replay {
            provider: "deepseek".into(),
            data: json!({"reasoning_content": "because"}),
        });
        let tools = [ToolSpec {
            name: "x".into(),
            description: "d".into(),
            parameters: json!({"type": "object"}),
        }];
        let b = build_body(
            &settings(ProviderKind::DeepSeek, Reasoning::High),
            &[Message::user("hi"), a],
            &tools,
        );
        let m = &b["messages"][1];
        assert_eq!(m["reasoning_content"], "because");
        assert_eq!(m["content"], Value::Null);
        assert_eq!(m["tool_calls"][0]["function"]["arguments"], "{\"a\":1}");
        assert_eq!(b["reasoning_effort"], "high");
        assert_eq!(b["tools"][0]["function"]["name"], "x");
    }

    #[test]
    fn replay_not_sent_to_other_provider() {
        let mut a = Message::assistant("ok");
        a.replay = Some(Replay {
            provider: "deepseek".into(),
            data: json!({"reasoning_content": "r"}),
        });
        let b = build_body(&settings(ProviderKind::OpenAi, Reasoning::Off), &[a], &[]);
        assert!(b["messages"][0].get("reasoning_content").is_none());
    }

    #[test]
    fn parses_tool_calls_and_reasoning() {
        let v = json!({
            "choices": [{"message": {
                "role": "assistant", "content": null, "reasoning_content": "think",
                "tool_calls": [{"id": "call_1", "type": "function", "function": {"name": "files_list", "arguments": "{\"path\":\"~\"}"}}]
            }}],
            "usage": {"prompt_tokens": 10, "completion_tokens": 5}
        });
        let r = parse_response("deepseek", &v).unwrap();
        assert_eq!(r.message.tool_calls[0].arguments["path"], "~");
        assert_eq!(r.message.replay.unwrap().data["reasoning_content"], "think");
        assert_eq!(r.usage.output_tokens, 5);
    }

    #[test]
    fn malformed_arguments_are_kept() {
        let v = json!({"choices": [{"message": {"tool_calls": [{"id": "c", "function": {"name": "n", "arguments": "{oops"}}]}}]});
        let r = parse_response("deepseek", &v).unwrap();
        assert_eq!(r.message.tool_calls[0].arguments["__invalid_json"], "{oops");
    }

    fn img() -> ImagePart {
        ImagePart {
            mime: "image/jpeg".into(),
            data_b64: "QUJD".into(),
            detail: ImageDetail::Low,
        }
    }

    fn tool_turn() -> Vec<Message> {
        let mut a = Message::assistant("");
        a.tool_calls.push(ToolCall {
            id: "c1".into(),
            name: "screen_screenshot".into(),
            arguments: json!({}),
        });
        a.images.push(img()); // must never be sent on an assistant message
        vec![
            Message::user("what's on screen?"),
            a,
            Message::tool_result("c1", "{\"width\":10}", false).with_images(vec![img()]),
        ]
    }

    #[test]
    fn deepseek_images_in_user_and_tool_messages() {
        let mut msgs = tool_turn();
        msgs[0].images.push(img());
        let b = build_body(
            &settings(ProviderKind::DeepSeek, Reasoning::Off),
            &msgs,
            &[],
        );
        let expected = json!([
            {"role": "user", "content": [
                {"type": "text", "text": "what's on screen?"},
                {"type": "image_url", "image_url": {"url": "data:image/jpeg;base64,QUJD", "detail": "low"}}
            ]},
            {"role": "assistant", "content": null, "tool_calls": [
                {"id": "c1", "type": "function", "function": {"name": "screen_screenshot", "arguments": "{}"}}
            ]},
            {"role": "tool", "tool_call_id": "c1", "content": [
                {"type": "text", "text": "{\"width\":10}"},
                {"type": "image_url", "image_url": {"url": "data:image/jpeg;base64,QUJD", "detail": "low"}}
            ]}
        ]);
        assert_eq!(b["messages"], expected);
    }

    #[test]
    fn openai_hoists_tool_images_into_user_message() {
        let b = build_body(
            &settings(ProviderKind::OpenAi, Reasoning::Off),
            &tool_turn(),
            &[],
        );
        let m = b["messages"].as_array().unwrap();
        assert_eq!(m.len(), 4);
        assert!(m[2]["content"].is_string());
        assert_eq!(m[3]["role"], "user");
        assert_eq!(m[3]["content"][0]["text"], "[Screenshot from tool call c1]");
        assert_eq!(m[3]["content"][1]["type"], "image_url");
    }

    #[test]
    fn text_only_models_get_a_note() {
        let mut s = settings(ProviderKind::Custom, Reasoning::Off);
        s.supports_images = false;
        let b = build_body(&s, &tool_turn(), &[]);
        assert!(!b.to_string().contains("image_url"));
        assert!(
            b["messages"][2]["content"]
                .as_str()
                .unwrap()
                .contains("image omitted")
        );
    }
}
