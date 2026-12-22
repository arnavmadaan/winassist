//! Streaming responses (server-sent events).
//!
//! Each provider's stream is folded back into the same JSON shape as its
//! non-streaming response, so `parse_response` stays the one place that
//! understands a reply. Text deltas are reported as they arrive.

use serde_json::{Map, Value, json};

/// Splits a byte stream into SSE events (`event:` name, joined `data:` lines).
#[derive(Default)]
pub struct SseParser {
    buf: Vec<u8>,
    event: Option<String>,
    data: Vec<String>,
}

impl SseParser {
    /// Feed bytes; returns the events completed by them.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<(Option<String>, String)> {
        self.buf.extend_from_slice(bytes);
        let mut out = vec![];
        while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end_matches(['\n', '\r']);
            if line.is_empty() {
                if !self.data.is_empty() || self.event.is_some() {
                    out.push((self.event.take(), self.data.join("\n")));
                    self.data.clear();
                }
            } else if let Some(v) = line.strip_prefix("data:") {
                self.data.push(v.strip_prefix(' ').unwrap_or(v).to_string());
            } else if let Some(v) = line.strip_prefix("event:") {
                self.event = Some(v.trim().to_string());
            } // comments (":") and other fields are ignored
        }
        out
    }

    /// Whatever is left when the connection closes.
    pub fn finish(&mut self) -> Option<(Option<String>, String)> {
        let mut rest = std::mem::take(&mut self.buf);
        rest.push(b'\n'); // an unterminated last line still counts
        let mut out = self.push(&rest);
        if !self.data.is_empty() {
            out.push((self.event.take(), self.data.join("\n")));
            self.data.clear();
        }
        out.pop()
    }
}

/// OpenAI-compatible chat completion chunks (DeepSeek, OpenAI, custom).
#[derive(Default)]
pub struct OpenAiAssembler {
    content: String,
    reasoning: Option<String>,
    /// index -> (id, name, arguments)
    calls: Vec<(String, String, String)>,
    finish_reason: Option<Value>,
    usage: Option<Value>,
    pub done: bool,
}

impl OpenAiAssembler {
    /// The reply ended on purpose (rather than the connection dropping).
    pub fn complete(&self) -> bool {
        self.done || self.finish_reason.is_some()
    }

    /// Returns new visible text, if any.
    pub fn feed(&mut self, data: &str) -> Result<Option<String>, String> {
        let data = data.trim();
        if data == "[DONE]" {
            self.done = true;
            return Ok(None);
        }
        if data.is_empty() {
            return Ok(None);
        }
        let v: Value = serde_json::from_str(data).map_err(|e| e.to_string())?;
        if let Some(e) = v.get("error").filter(|e| !e.is_null()) {
            return Err(e
                .get("message")
                .and_then(Value::as_str)
                .map(String::from)
                .unwrap_or_else(|| e.to_string()));
        }
        if let Some(u) = v.get("usage").filter(|u| !u.is_null()) {
            self.usage = Some(u.clone());
        }
        let Some(choice) = v.pointer("/choices/0") else {
            return Ok(None);
        };
        if let Some(f) = choice.get("finish_reason").filter(|f| !f.is_null()) {
            self.finish_reason = Some(f.clone());
        }
        let Some(delta) = choice.get("delta") else {
            return Ok(None);
        };
        if let Some(r) = delta.get("reasoning_content").and_then(Value::as_str) {
            self.reasoning.get_or_insert_with(String::new).push_str(r);
        }
        if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
            for c in calls {
                let id = c
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|i| !i.is_empty());
                let i = match c.get("index").and_then(Value::as_u64) {
                    // A bogus index must not make us allocate forever.
                    Some(i) if i > 255 => return Err("bad tool call index".into()),
                    Some(i) => i as usize,
                    // No index (some local servers): a new id starts a new call.
                    None => match self.calls.last() {
                        Some(last) if id.is_none_or(|id| id == last.0) => self.calls.len() - 1,
                        _ => self.calls.len(),
                    },
                };
                while self.calls.len() <= i {
                    self.calls.push(Default::default());
                }
                let slot = &mut self.calls[i];
                if let Some(id) = id {
                    slot.0 = id.to_string();
                }
                if let Some(n) = c.pointer("/function/name").and_then(Value::as_str)
                    && slot.1 != n
                {
                    // Some servers repeat the full name in every chunk.
                    slot.1.push_str(n);
                }
                if let Some(a) = c.pointer("/function/arguments").and_then(Value::as_str) {
                    slot.2.push_str(a);
                }
            }
        }
        match delta.get("content").and_then(Value::as_str) {
            Some(t) if !t.is_empty() => {
                self.content.push_str(t);
                Ok(Some(t.to_string()))
            }
            _ => Ok(None),
        }
    }

    /// The equivalent non-streaming response.
    pub fn finish(self) -> Value {
        let mut msg = Map::new();
        msg.insert("role".into(), json!("assistant"));
        msg.insert("content".into(), json!(self.content));
        if let Some(r) = self.reasoning {
            msg.insert("reasoning_content".into(), json!(r));
        }
        if !self.calls.is_empty() {
            let calls: Vec<Value> = self
                .calls
                .into_iter()
                .map(|(id, name, args)| {
                    json!({"id": id, "type": "function", "function": {"name": name, "arguments": args}})
                })
                .collect();
            msg.insert("tool_calls".into(), json!(calls));
        }
        json!({
            "choices": [{"message": Value::Object(msg), "finish_reason": self.finish_reason}],
            "usage": self.usage.unwrap_or(Value::Null),
        })
    }
}

/// OpenAI Responses API events. The last event carries the whole response, so
/// only the visible text is followed along the way.
#[derive(Default)]
pub struct ResponsesAssembler {
    items: Vec<Value>,
    response: Option<Value>,
    pub done: bool,
}

impl ResponsesAssembler {
    pub fn feed(&mut self, data: &str) -> Result<Option<String>, String> {
        let data = data.trim();
        if data.is_empty() || data == "[DONE]" {
            return Ok(None);
        }
        let mut v: Value = serde_json::from_str(data).map_err(|e| e.to_string())?;
        match v.get("type").and_then(Value::as_str).unwrap_or_default() {
            "response.output_text.delta" | "response.refusal.delta" => {
                return Ok(v
                    .get("delta")
                    .and_then(Value::as_str)
                    .filter(|t| !t.is_empty())
                    .map(String::from));
            }
            "response.output_item.done" => self.items.push(v["item"].take()),
            "response.completed" | "response.incomplete" | "response.failed" => {
                self.response = Some(v["response"].take());
                self.done = true;
            }
            "error" => {
                return Err(v
                    .pointer("/error/message")
                    .or_else(|| v.get("message"))
                    .and_then(Value::as_str)
                    .map(String::from)
                    .unwrap_or_else(|| v.to_string()));
            }
            _ => {}
        }
        Ok(None)
    }

    /// The equivalent non-streaming response, if the stream got to its end.
    pub fn finish(self) -> Option<Value> {
        let mut r = self.response?;
        if r["output"].as_array().is_none_or(Vec::is_empty) {
            r["output"] = Value::Array(self.items);
        }
        Some(r)
    }
}

/// Anthropic Messages API events.
#[derive(Default)]
pub struct AnthropicAssembler {
    message: Map<String, Value>,
    blocks: Vec<Value>,
    /// Partial JSON for tool_use inputs, by block index.
    partial_json: Vec<String>,
    pub done: bool,
}

impl AnthropicAssembler {
    pub fn feed(&mut self, event: Option<&str>, data: &str) -> Result<Option<String>, String> {
        if data.trim().is_empty() {
            return Ok(None);
        }
        let v: Value = serde_json::from_str(data).map_err(|e| e.to_string())?;
        let kind = event
            .map(String::from)
            .or_else(|| v.get("type").and_then(Value::as_str).map(String::from))
            .unwrap_or_default();
        match kind.as_str() {
            "message_start" => {
                if let Some(Value::Object(m)) = v.get("message") {
                    self.message = m.clone();
                }
            }
            "content_block_start" => {
                let i = v.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                let mut b = v.get("content_block").cloned().unwrap_or(json!({}));
                if b.get("type").and_then(Value::as_str) == Some("tool_use") {
                    b["input"] = json!({});
                }
                while self.blocks.len() <= i {
                    self.blocks.push(json!({}));
                    self.partial_json.push(String::new());
                }
                self.blocks[i] = b;
            }
            "content_block_delta" => {
                let i = v.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                let Some(b) = self.blocks.get_mut(i) else {
                    return Ok(None);
                };
                let d = v.get("delta").cloned().unwrap_or(json!({}));
                let append = |b: &mut Value, key: &str, s: &str| {
                    let cur = b.get(key).and_then(Value::as_str).unwrap_or("").to_string();
                    b[key] = json!(cur + s);
                };
                match d.get("type").and_then(Value::as_str) {
                    Some("text_delta") => {
                        let t = d.get("text").and_then(Value::as_str).unwrap_or("");
                        append(b, "text", t);
                        if !t.is_empty() {
                            return Ok(Some(t.to_string()));
                        }
                    }
                    Some("input_json_delta") => {
                        let p = d.get("partial_json").and_then(Value::as_str).unwrap_or("");
                        self.partial_json[i].push_str(p);
                    }
                    Some("thinking_delta") => append(
                        b,
                        "thinking",
                        d.get("thinking").and_then(Value::as_str).unwrap_or(""),
                    ),
                    Some("signature_delta") => append(
                        b,
                        "signature",
                        d.get("signature").and_then(Value::as_str).unwrap_or(""),
                    ),
                    _ => {}
                }
            }
            "content_block_stop" => {
                let i = v.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                if let (Some(b), Some(raw)) = (self.blocks.get_mut(i), self.partial_json.get(i))
                    && b.get("type").and_then(Value::as_str) == Some("tool_use")
                    && !raw.trim().is_empty()
                {
                    b["input"] = super::parse_arguments(raw);
                }
            }
            "message_delta" => {
                if let Some(Value::Object(d)) = v.get("delta") {
                    for (k, val) in d {
                        self.message.insert(k.clone(), val.clone());
                    }
                }
                if let Some(Value::Object(u)) = v.get("usage") {
                    let usage = self.message.entry("usage").or_insert_with(|| json!({}));
                    for (k, val) in u {
                        usage[k] = val.clone();
                    }
                }
            }
            "message_stop" => self.done = true,
            "error" => {
                return Err(v
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .map(String::from)
                    .unwrap_or_else(|| v.to_string()));
            }
            _ => {} // ping
        }
        Ok(None)
    }

    pub fn finish(mut self) -> Value {
        // A block left open by a dropped or cut-off stream never got its
        // input; `parse_response` checks the stop reason before using it.
        self.message
            .insert("content".into(), Value::Array(self.blocks));
        Value::Object(self.message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{anthropic, openai_compat};

    fn events(raw: &str, chunk: usize) -> Vec<(Option<String>, String)> {
        let mut p = SseParser::default();
        let mut out = vec![];
        for c in raw.as_bytes().chunks(chunk) {
            out.extend(p.push(c));
        }
        out.extend(p.finish());
        out
    }

    #[test]
    fn parser_handles_split_chunks_and_crlf() {
        let raw = "event: a\r\ndata: {\"x\":1}\r\n\r\n: comment\n\ndata: line1\ndata: line2\n\ndata: tail";
        for chunk in [1, 3, 7, 100] {
            let ev = events(raw, chunk);
            assert_eq!(ev[0], (Some("a".into()), "{\"x\":1}".into()));
            assert_eq!(ev[1], (None, "line1\nline2".into()));
            assert_eq!(ev[2], (None, "tail".into()));
            assert_eq!(ev.len(), 3);
        }
    }

    #[test]
    fn openai_stream_matches_non_streaming() {
        let raw = concat!(
            "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"reasoning_content\":\"think \"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"more\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"type\":\"function\",\"function\":{\"name\":\"theme_set\",\"arguments\":\"\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"{\\\"mode\\\":\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"\\\"dark\\\"}\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":1,\"id\":\"c2\",\"function\":{\"name\":\"volume_get\",\"arguments\":\"{}\"}}]}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n",
            "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":5}}\n\n",
            "data: [DONE]\n\n"
        );
        let mut a = OpenAiAssembler::default();
        let mut text = String::new();
        for (_, d) in events(raw, 5) {
            if let Some(t) = a.feed(&d).unwrap() {
                text.push_str(&t);
            }
        }
        assert!(a.done);
        assert_eq!(text, "Hello");
        let r = openai_compat::parse_response("deepseek", &a.finish()).unwrap();
        assert_eq!(r.message.content, "Hello");
        assert_eq!(r.message.tool_calls.len(), 2);
        assert_eq!(r.message.tool_calls[0].name, "theme_set");
        assert_eq!(r.message.tool_calls[0].arguments, json!({"mode": "dark"}));
        assert_eq!(r.message.tool_calls[1].id, "c2");
        assert_eq!(
            r.message.replay.unwrap().data,
            json!({"reasoning_content": "think more"})
        );
        assert_eq!((r.usage.input_tokens, r.usage.output_tokens), (12, 5));
    }

    #[test]
    fn openai_stream_without_indexes() {
        let mut a = OpenAiAssembler::default();
        for d in [
            r#"{"choices":[{"delta":{"tool_calls":[{"id":"a","function":{"name":"x","arguments":"{\"n\":"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"id":"a","function":{"name":"x","arguments":"1}"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"id":"b","function":{"name":"y","arguments":"{}"}}]}}]}"#,
        ] {
            a.feed(d).unwrap();
        }
        assert!(!a.complete(), "no finish_reason and no [DONE] yet");
        a.feed(r#"{"error":null,"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#)
            .unwrap();
        assert!(a.complete());
        let r = openai_compat::parse_response("custom", &a.finish()).unwrap();
        let c = &r.message.tool_calls;
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].name.as_str(), c[1].name.as_str()), ("x", "y"));
        assert_eq!(c[0].arguments, json!({"n": 1}));
    }

    #[test]
    fn openai_stream_error_is_reported() {
        let mut a = OpenAiAssembler::default();
        assert_eq!(
            a.feed("{\"error\":{\"message\":\"rate limited\"}}"),
            Err("rate limited".into())
        );
    }

    #[test]
    fn anthropic_stream_matches_non_streaming() {
        let raw = concat!(
            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"m\",\"role\":\"assistant\",\"content\":[],\"usage\":{\"input_tokens\":20,\"output_tokens\":1}}}\n\n",
            "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"hmm\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"signature_delta\",\"signature\":\"sig\"}}\n\n",
            "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
            "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
            "event: ping\ndata: {\"type\":\"ping\"}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"Sure, \"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"done.\"}}\n\n",
            "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":1}\n\n",
            "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":2,\"content_block\":{\"type\":\"tool_use\",\"id\":\"t1\",\"name\":\"volume_set\",\"input\":{}}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"level\\\":\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"30}\"}}\n\n",
            "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":2}\n\n",
            "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"},\"usage\":{\"output_tokens\":42}}\n\n",
            "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"
        );
        let mut a = AnthropicAssembler::default();
        let mut text = String::new();
        for (e, d) in events(raw, 11) {
            if let Some(t) = a.feed(e.as_deref(), &d).unwrap() {
                text.push_str(&t);
            }
        }
        assert!(a.done);
        assert_eq!(text, "Sure, done.");
        let v = a.finish();
        let r = anthropic::parse_response(&v).unwrap();
        assert_eq!(r.message.content, "Sure, done.");
        assert_eq!(r.message.tool_calls[0].arguments, json!({"level": 30}));
        assert_eq!((r.usage.input_tokens, r.usage.output_tokens), (20, 42));
        // Thinking block with its signature is kept for replay.
        let blocks = r.message.replay.unwrap().data;
        assert_eq!(blocks[0]["thinking"], "hmm");
        assert_eq!(blocks[0]["signature"], "sig");
    }

    #[test]
    fn anthropic_refusal_and_error() {
        let mut a = AnthropicAssembler::default();
        a.feed(Some("message_start"), "{\"message\":{\"content\":[]}}")
            .unwrap();
        a.feed(
            Some("message_delta"),
            "{\"delta\":{\"stop_reason\":\"refusal\"}}",
        )
        .unwrap();
        assert!(matches!(
            anthropic::parse_response(&a.finish()),
            Err(crate::llm::LlmError::Refused(_))
        ));
        let mut a = AnthropicAssembler::default();
        assert_eq!(
            a.feed(
                Some("error"),
                "{\"type\":\"error\",\"error\":{\"message\":\"overloaded\"}}"
            ),
            Err("overloaded".into())
        );
    }
}
