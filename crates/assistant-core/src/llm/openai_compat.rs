//! OpenAI-compatible Chat Completions client. Used for DeepSeek (default) and
//! any custom endpoint that speaks the same wire format. OpenAI itself uses
//! the Responses API (see `openai_responses`).

use super::*;
use serde_json::{Map, json};

/// DeepSeek's default output limit is 8K tokens, too small to write a long file.
const DEEPSEEK_MAX_TOKENS: u32 = 32_000;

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
    let mut msgs: Vec<Value> = messages
        .iter()
        .map(|m| encode_message(provider, m))
        .collect();
    if s.kind == ProviderKind::DeepSeek && s.reasoning != Reasoning::Off {
        // With thinking on, DeepSeek wants `reasoning_content` on every past
        // assistant turn, including ones made with thinking off or by another
        // provider earlier in the chat.
        for m in msgs.iter_mut().filter(|m| m["role"] == "assistant") {
            if m.get("reasoning_content").is_none() {
                m["reasoning_content"] = json!("");
            }
        }
    }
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
    if s.kind == ProviderKind::DeepSeek {
        body.insert("max_tokens".into(), json!(DEEPSEEK_MAX_TOKENS));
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
        // DeepInfra's models think unless told not to. Other servers may refuse
        // a field they don't know, so they get none.
        (ProviderKind::Custom, r) if s.base_url.contains("://api.deepinfra.com/") => {
            let effort = match r {
                Reasoning::Off => "none",
                Reasoning::Low => "low",
                Reasoning::High => "high",
            };
            body.insert("reasoning_effort".into(), json!(effort));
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
                if m.content.is_empty() && !m.tool_calls.is_empty() {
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
    let mut content = msg
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let has_calls = msg
        .get("tool_calls")
        .and_then(Value::as_array)
        .is_some_and(|c| !c.is_empty());
    match v
        .pointer("/choices/0/finish_reason")
        .and_then(Value::as_str)
    {
        // A cut-off tool call must never run with half its arguments.
        Some("length") if has_calls || content.trim().is_empty() => {
            return Err(LlmError::Interrupted {
                provider: provider.into(),
                detail: "the reply got too long. Ask for it in smaller parts.".into(),
            });
        }
        Some("length") => content.push_str(CUT_OFF_NOTE),
        Some("content_filter") => {
            return Err(LlmError::Refused(
                "the provider's content filter blocked it".into(),
            ));
        }
        Some(r @ ("insufficient_system_resource" | "aborted")) => {
            return Err(LlmError::Interrupted {
                provider: provider.into(),
                detail: r.replace('_', " "),
            });
        }
        _ => {}
    }
    let mut tool_calls = vec![];
    if let Some(calls) = msg.get("tool_calls").and_then(Value::as_array) {
        for c in calls {
            // Some local servers leave the id out.
            let id = c
                .get("id")
                .and_then(Value::as_str)
                .filter(|i| !i.is_empty())
                .map(String::from)
                .unwrap_or_else(new_call_id);
            let name = c
                .pointer("/function/name")
                .and_then(Value::as_str)
                .filter(|n| !n.is_empty())
                .ok_or_else(|| bad("tool call without name"))?;
            let arguments = match c.pointer("/function/arguments") {
                Some(Value::String(raw)) => parse_arguments(raw),
                // Some servers send an object instead of a JSON string.
                Some(o @ Value::Object(_)) => o.clone(),
                _ => json!({}),
            };
            tool_calls.push(ToolCall {
                id,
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
        self.chat_stream(messages, tools, &|_| {}).await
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
        if self.s.kind == ProviderKind::DeepSeek {
            body["stream_options"] = json!({"include_usage": true});
        }
        let mut req = self.http.post(self.endpoint()).json(&body);
        if !self.s.api_key.is_empty() {
            req = req.bearer_auth(&self.s.api_key);
        }
        let resp = super::send(&provider, req).await?;
        let mut asm = super::sse::OpenAiAssembler::default();
        let plain = super::read_stream(&provider, resp, |_, data| {
            if let Some(t) = asm.feed(data)? {
                on_text(&t);
            }
            Ok(asm.done)
        })
        .await?;
        let v = match plain {
            Some(v) => v,
            None if asm.complete() => asm.finish(),
            None => {
                return Err(LlmError::Interrupted {
                    provider,
                    detail: "the connection closed early".into(),
                });
            }
        };
        parse_response(&provider, &v)
    }
}

fn new_call_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let t = chrono::Utc::now().timestamp_millis();
    format!("call_{t}_{}", N.fetch_add(1, Ordering::Relaxed))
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
    fn only_deepinfra_is_told_how_hard_to_think() {
        let mut s = settings(ProviderKind::Custom, Reasoning::Off);
        assert!(build_body(&s, &[], &[]).get("reasoning_effort").is_none());
        s.base_url = "https://api.deepinfra.com/v1/openai".into();
        assert_eq!(build_body(&s, &[], &[])["reasoning_effort"], "none");
        s.reasoning = Reasoning::High;
        assert_eq!(build_body(&s, &[], &[])["reasoning_effort"], "high");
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
        let b = build_body(&settings(ProviderKind::Custom, Reasoning::Off), &[a], &[]);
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

    fn finished(reason: &str, msg: Value) -> Result<ChatResponse, LlmError> {
        parse_response(
            "deepseek",
            &json!({"choices": [{"message": msg, "finish_reason": reason}]}),
        )
    }

    #[test]
    fn cut_off_replies_are_not_treated_as_finished() {
        let call = json!({"content": "", "tool_calls": [{"id": "c", "function": {"name": "files_write", "arguments": "{\"path\": \"a.txt\", \"content\": \"half"}}]});
        assert!(matches!(
            finished("length", call),
            Err(LlmError::Interrupted { .. })
        ));
        let text = finished("length", json!({"content": "Once upon"})).unwrap();
        assert!(text.message.content.starts_with("Once upon"));
        assert!(text.message.content.contains("cut off"));
        assert!(matches!(
            finished("insufficient_system_resource", json!({"content": "a"})),
            Err(LlmError::Interrupted { .. })
        ));
        assert!(matches!(
            finished("content_filter", json!({"content": ""})),
            Err(LlmError::Refused(_))
        ));
        assert!(finished("stop", json!({"content": "ok"})).is_ok());
    }

    #[test]
    fn lenient_with_local_servers() {
        // No id, object arguments, `null` arguments.
        let r = finished(
            "tool_calls",
            json!({"tool_calls": [
                {"function": {"name": "a", "arguments": {"x": 1}}},
                {"id": "", "function": {"name": "b", "arguments": "null"}}
            ]}),
        )
        .unwrap();
        let c = &r.message.tool_calls;
        assert_eq!(c[0].arguments, json!({"x": 1}));
        assert_eq!(c[1].arguments, json!({}));
        assert!(!c[0].id.is_empty() && c[0].id != c[1].id);
    }

    #[test]
    fn deepseek_thinking_turned_on_mid_chat() {
        let msgs = [Message::user("hi"), Message::assistant("hello")];
        let on = build_body(
            &settings(ProviderKind::DeepSeek, Reasoning::High),
            &msgs,
            &[],
        );
        assert_eq!(on["messages"][1]["reasoning_content"], "");
        let off = build_body(
            &settings(ProviderKind::DeepSeek, Reasoning::Off),
            &msgs,
            &[],
        );
        assert!(off["messages"][1].get("reasoning_content").is_none());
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
    fn custom_servers_get_tool_images_in_a_user_message() {
        let b = build_body(
            &settings(ProviderKind::Custom, Reasoning::Off),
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
