//! OpenAI Responses API client.
//!
//! OpenAI's current models only accept function tools together with reasoning
//! through this API; on Chat Completions they reject tools unless reasoning is
//! off, and some of them can't switch it off. Conversations are stateless
//! (`store: false`): WinAssist sends the whole history, including the model's
//! encrypted reasoning items, on every request.

use super::*;
use serde_json::{Map, json};

pub struct OpenAiResponsesProvider {
    http: reqwest::Client,
    s: ProviderSettings,
}

impl OpenAiResponsesProvider {
    pub fn new(http: reqwest::Client, s: ProviderSettings) -> Self {
        Self { http, s }
    }
}

/// `reasoning.effort` for a model, or `None` for models without reasoning.
fn effort(model: &str, r: Reasoning) -> Option<&'static str> {
    if ["gpt-3", "gpt-4", "chatgpt"]
        .iter()
        .any(|p| model.starts_with(p))
    {
        return None;
    }
    // Only some models can turn reasoning off; the others reject "none".
    let can_be_off = ["gpt-6-luna", "gpt-6-sol"]
        .iter()
        .any(|p| model.starts_with(p));
    Some(match r {
        Reasoning::Off if can_be_off => "none",
        Reasoning::Off | Reasoning::Low => "low",
        Reasoning::High => "high",
    })
}

/// Build the JSON request body. Pure so it can be unit-tested.
pub(crate) fn build_body(s: &ProviderSettings, messages: &[Message], tools: &[ToolSpec]) -> Value {
    let instructions: Vec<&str> = messages
        .iter()
        .filter(|m| m.role == Role::System)
        .map(|m| m.content.as_str())
        .collect();
    let messages = images::prepare(messages, s.supports_images, s.kind.tool_images());
    let mut input: Vec<Value> = vec![];
    for m in messages.iter() {
        match m.role {
            Role::System => {}
            Role::User => {
                let mut parts = vec![json!({"type": "input_text", "text": m.content})];
                parts.extend(m.images.iter().map(|i| {
                    json!({"type": "input_image", "image_url": i.data_url(), "detail": i.detail.as_str()})
                }));
                input.push(json!({"role": "user", "content": parts}));
            }
            Role::Tool => input.push(json!({
                "type": "function_call_output",
                "call_id": m.tool_call_id.clone().unwrap_or_default(),
                "output": m.content,
            })),
            Role::Assistant => {
                // The model's own items go back unchanged, but only to the
                // model that made them.
                if let Some(items) = m
                    .replay
                    .as_ref()
                    .filter(|r| r.provider == "openai" && r.data["model"] == json!(s.model))
                    .and_then(|r| r.data["output"].as_array())
                {
                    input.extend(items.iter().cloned());
                    continue;
                }
                if !m.content.is_empty() {
                    input.push(json!({"role": "assistant", "content": m.content}));
                }
                for c in &m.tool_calls {
                    input.push(json!({
                        "type": "function_call",
                        "call_id": c.id,
                        "name": c.name,
                        "arguments": c.arguments.to_string(),
                    }));
                }
            }
        }
    }
    let mut body = Map::new();
    body.insert("model".into(), json!(s.model));
    if !instructions.is_empty() {
        body.insert("instructions".into(), json!(instructions.join("\n\n")));
    }
    body.insert("input".into(), Value::Array(input));
    body.insert("store".into(), json!(false));
    if !tools.is_empty() {
        // Without an explicit `strict: false`, OpenAI rewrites the schemas so
        // that every optional argument becomes required.
        let t: Vec<Value> = tools
            .iter()
            .map(|t| json!({"type": "function", "name": t.name, "description": t.description, "parameters": t.parameters, "strict": false}))
            .collect();
        body.insert("tools".into(), Value::Array(t));
    }
    if let Some(e) = effort(&s.model, s.reasoning) {
        body.insert("reasoning".into(), json!({"effort": e}));
        if e != "none" {
            body.insert("include".into(), json!(["reasoning.encrypted_content"]));
        }
    }
    Value::Object(body)
}

/// Parse a Responses API response. Pure so it can be unit-tested.
pub(crate) fn parse_response(model: &str, v: &Value) -> Result<ChatResponse, LlmError> {
    let stopped = |detail: &str| LlmError::Interrupted {
        provider: "openai".into(),
        detail: detail.into(),
    };
    let status = v.get("status").and_then(Value::as_str).unwrap_or_default();
    if matches!(status, "failed" | "cancelled") {
        return Err(stopped(
            v.pointer("/error/message")
                .and_then(Value::as_str)
                .unwrap_or(status),
        ));
    }
    let output =
        v.get("output")
            .and_then(Value::as_array)
            .ok_or_else(|| LlmError::BadResponse {
                provider: "openai".into(),
                detail: "missing output".into(),
            })?;
    let mut text = String::new();
    let mut tool_calls = vec![];
    for item in output {
        let field = |k: &str| item.get(k).and_then(Value::as_str).unwrap_or_default();
        match field("type") {
            "message" => {
                for p in item["content"].as_array().into_iter().flatten() {
                    let t = p.get("text").or_else(|| p.get("refusal"));
                    text.push_str(t.and_then(Value::as_str).unwrap_or_default());
                }
            }
            "function_call" => tool_calls.push(ToolCall {
                id: field("call_id").into(),
                name: field("name").into(),
                arguments: parse_arguments(field("arguments")),
            }),
            _ => {} // reasoning items are kept via replay
        }
    }
    let mut replay = Some(Replay {
        provider: "openai".into(),
        data: json!({"model": model, "output": output}),
    });
    if status == "incomplete" {
        if v.pointer("/incomplete_details/reason") == Some(&json!("content_filter")) {
            return Err(LlmError::Refused(
                "OpenAI's content filter blocked it".into(),
            ));
        }
        // A cut-off tool call must never run with half its arguments.
        if !tool_calls.is_empty() || text.trim().is_empty() {
            return Err(stopped(
                "the reply got too long. Ask for it in smaller parts.",
            ));
        }
        text.push_str(CUT_OFF_NOTE);
        replay = None; // incomplete items can't be sent back
    }
    let count = |p: &str| v.pointer(p).and_then(Value::as_u64).unwrap_or(0);
    Ok(ChatResponse {
        message: Message {
            role: Role::Assistant,
            content: text,
            tool_calls,
            tool_call_id: None,
            is_error: false,
            replay,
            images: vec![],
            prune_note: None,
        },
        usage: Usage {
            input_tokens: count("/usage/input_tokens"),
            output_tokens: count("/usage/output_tokens"),
        },
    })
}

#[async_trait]
impl LlmProvider for OpenAiResponsesProvider {
    fn id(&self) -> &str {
        "openai"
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
        let url = format!("{}/responses", self.s.base_url.trim_end_matches('/'));
        let req = self.http.post(url).bearer_auth(&self.s.api_key).json(&body);
        let resp = super::send("openai", req).await?;
        let mut asm = super::sse::ResponsesAssembler::default();
        let plain = super::read_stream("openai", resp, |_, data| {
            if let Some(t) = asm.feed(data)? {
                on_text(&t);
            }
            Ok(asm.done)
        })
        .await?;
        let v = plain
            .or_else(|| asm.finish())
            .ok_or_else(|| LlmError::Interrupted {
                provider: "openai".into(),
                detail: "the connection closed early".into(),
            })?;
        parse_response(&self.s.model, &v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(model: &str, reasoning: Reasoning) -> ProviderSettings {
        ProviderSettings {
            kind: ProviderKind::OpenAi,
            base_url: "https://api.openai.com/v1".into(),
            model: model.into(),
            api_key: "k".into(),
            reasoning,
            supports_images: true,
        }
    }

    #[test]
    fn effort_per_model() {
        assert_eq!(effort("gpt-6-luna", Reasoning::Off), Some("none"));
        assert_eq!(effort("gpt-6.3-astra", Reasoning::Off), Some("low"));
        assert_eq!(effort("gpt-6-luna", Reasoning::High), Some("high"));
        assert_eq!(effort("gpt-4.1", Reasoning::High), None);
    }

    #[test]
    fn body_shape_and_replay() {
        let reply = json!({
            "status": "completed",
            "output": [
                {"type": "reasoning", "id": "rs_1", "summary": [], "encrypted_content": "enc"},
                {"type": "function_call", "id": "fc_1", "call_id": "call_1", "name": "files_list", "arguments": "{\"path\":\"~\"}", "status": "completed"}
            ],
            "usage": {"input_tokens": 7, "output_tokens": 3}
        });
        let r = parse_response("gpt-6-luna", &reply).unwrap();
        assert_eq!(r.message.tool_calls[0].id, "call_1");
        assert_eq!(r.message.tool_calls[0].arguments, json!({"path": "~"}));
        assert_eq!((r.usage.input_tokens, r.usage.output_tokens), (7, 3));

        let img = ImagePart {
            mime: "image/jpeg".into(),
            data_b64: "QUJD".into(),
            detail: ImageDetail::Low,
        };
        let msgs = [
            Message::system("sys"),
            Message::user("list"),
            r.message,
            Message::tool_result("call_1", "{}", false).with_images(vec![img]),
        ];
        let tools = [ToolSpec {
            name: "files_list".into(),
            description: "d".into(),
            parameters: json!({"type": "object", "properties": {}}),
        }];
        let b = build_body(&s("gpt-6-luna", Reasoning::High), &msgs, &tools);
        assert_eq!(b["instructions"], "sys");
        assert_eq!(b["store"], false);
        assert_eq!(b["reasoning"]["effort"], "high");
        assert_eq!(b["tools"][0]["name"], "files_list");
        assert_eq!(b["tools"][0]["strict"], false);
        let i = b["input"].as_array().unwrap();
        assert_eq!(i[0]["content"][0]["type"], "input_text");
        assert_eq!(i[1]["encrypted_content"], "enc");
        assert_eq!(i[2]["call_id"], "call_1");
        assert_eq!(i[3]["type"], "function_call_output");
        assert!(i[3]["output"].is_string());
        assert_eq!(i[4]["content"][1]["type"], "input_image");

        // Another model gets the plain form without the encrypted reasoning.
        let b = build_body(&s("gpt-6.3-astra", Reasoning::Off), &msgs, &tools);
        let i = b["input"].as_array().unwrap();
        assert_eq!(i[1]["type"], "function_call");
        assert_eq!(i[1]["arguments"], "{\"path\":\"~\"}");
        assert!(!b.to_string().contains("encrypted_content\":"));
    }

    #[test]
    fn incomplete_and_failed() {
        let msg = json!({"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "Half"}]});
        let v = json!({"status": "incomplete", "incomplete_details": {"reason": "max_output_tokens"}, "output": [msg]});
        let r = parse_response("m", &v).unwrap();
        assert!(r.message.content.contains("cut off") && r.message.replay.is_none());
        let call =
            json!({"type": "function_call", "call_id": "c", "name": "n", "arguments": "{\"a\""});
        let v = json!({"status": "incomplete", "output": [call]});
        assert!(parse_response("m", &v).is_err());
        let v = json!({"status": "failed", "error": {"message": "boom"}, "output": []});
        assert!(
            parse_response("m", &v)
                .unwrap_err()
                .to_string()
                .contains("boom")
        );
    }
}
