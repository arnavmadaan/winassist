//! Real HTTP round trips against a local server that behaves like each
//! provider: headers, retries, streaming, dropped connections and error text.

use assistant_core::llm::{
    LlmError, LlmProvider, Message, ProviderKind, ProviderSettings, Reasoning, ToolSpec,
    build_provider,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

struct Seen {
    head: String,
    body: Value,
}

/// Serve `replies` (raw HTTP) in order, one per connection; the last repeats.
async fn serve(replies: Vec<String>) -> (String, Arc<Mutex<Vec<Seen>>>) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(vec![]));
    let log = seen.clone();
    tokio::spawn(async move {
        for n in 0.. {
            let (mut s, _) = l.accept().await.unwrap();
            let mut buf = vec![];
            let (head, body) = loop {
                let mut chunk = [0u8; 8192];
                let got = s.read(&mut chunk).await.unwrap();
                assert!(got > 0, "client closed early");
                buf.extend_from_slice(&chunk[..got]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some((h, b)) = text.split_once("\r\n\r\n") {
                    let h = h.to_lowercase();
                    let len: usize = h
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length: "))
                        .unwrap()
                        .parse()
                        .unwrap();
                    if b.len() >= len {
                        break (h, serde_json::from_str(b).unwrap());
                    }
                }
            };
            log.lock().unwrap().push(Seen { head, body });
            let r = replies.get(n).or(replies.last()).unwrap();
            // Two writes, so events are split across packets.
            let (a, b) = r.split_at(r.len() * 2 / 3);
            s.write_all(a.as_bytes()).await.unwrap();
            s.flush().await.unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            s.write_all(b.as_bytes()).await.unwrap();
            s.shutdown().await.unwrap();
        }
    });
    (url, seen)
}

fn sse(events: &[&str]) -> String {
    let mut out = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\
                   connection: close\r\n\r\n: keep-alive\n\n"
        .to_string();
    for e in events {
        out += &format!("data: {e}\n\n");
    }
    out
}

fn status(code: u16, extra: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\n{extra}connection: close\r\n\r\n{body}",
        body.len()
    )
}

fn provider(kind: ProviderKind, url: &str, model: &str) -> Box<dyn LlmProvider> {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    build_provider(ProviderSettings {
        kind,
        base_url: url.into(),
        model: model.into(),
        api_key: "test-key".into(),
        reasoning: Reasoning::Off,
        supports_images: true,
    })
    .unwrap()
}

fn tools() -> Vec<ToolSpec> {
    vec![ToolSpec {
        name: "volume_set".into(),
        description: "d".into(),
        parameters: json!({"type": "object", "properties": {"level": {"type": "integer"}}}),
    }]
}

const DS_TEXT: &str = r#"{"choices":[{"delta":{"content":"Hello there"}}]}"#;
const DS_STOP: &str = r#"{"choices":[{"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":3,"completion_tokens":2}}"#;

#[tokio::test]
async fn deepseek_round_trip_after_a_brief_outage() {
    let (url, seen) = serve(vec![
        status(503, "", "{}"),
        sse(&[DS_TEXT, DS_STOP, "[DONE]"]),
    ])
    .await;
    let live = Mutex::new(String::new());
    let r = provider(ProviderKind::DeepSeek, &url, "deepseek-flash")
        .chat_stream(&[Message::user("hi")], &tools(), &|t| {
            live.lock().unwrap().push_str(t)
        })
        .await
        .unwrap();
    assert_eq!(r.message.content, "Hello there");
    assert_eq!(*live.lock().unwrap(), "Hello there");
    assert_eq!(r.usage.input_tokens, 3);
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2, "503 is retried once");
    assert!(seen[1].head.starts_with("post /chat/completions "));
    assert!(seen[1].head.contains("authorization: bearer test-key"));
    assert_eq!(seen[1].body["thinking"]["type"], "disabled");
}

#[tokio::test]
async fn dropped_connection_is_not_a_finished_reply() {
    let half = r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c","function":{"name":"volume_set","arguments":"{}"}}]}}]}"#;
    let (url, _) = serve(vec![sse(&[DS_TEXT, half])]).await;
    let e = provider(ProviderKind::DeepSeek, &url, "deepseek-flash")
        .chat(&[Message::user("hi")], &tools())
        .await
        .unwrap_err();
    assert!(matches!(e, LlmError::Interrupted { .. }), "{e}");
}

#[tokio::test]
async fn account_errors_are_explained_and_not_retried() {
    for (code, body, provider_text) in [
        (401, r#"{"error":{"message":"bad key"}}"#, "bad key"),
        (402, r#"{"error":{"message":"low balance"}}"#, "low balance"),
        (
            429,
            r#"{"error":{"code":"insufficient_quota","message":"no quota"}}"#,
            "no quota",
        ),
        (
            404,
            r#"{"error":{"message":"no such model"}}"#,
            "no such model",
        ),
    ] {
        let (url, seen) = serve(vec![status(code, "", body)]).await;
        let e = provider(ProviderKind::DeepSeek, &url, "m")
            .chat(&[Message::user("hi")], &[])
            .await
            .unwrap_err()
            .to_string();
        println!("{code}: {e}");
        assert!(e.contains(provider_text), "{e}");
        assert!(!e.contains('{'), "no raw JSON: {e}");
        assert_eq!(seen.lock().unwrap().len(), 1);
    }
    // A long Retry-After is reported instead of hanging.
    let (url, seen) = serve(vec![status(429, "retry-after: 600\r\n", "{}")]).await;
    let e = provider(ProviderKind::DeepSeek, &url, "m")
        .chat(&[Message::user("hi")], &[])
        .await
        .unwrap_err();
    println!("429 long: {e}");
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn unreachable_server_is_an_error() {
    let e = provider(ProviderKind::Custom, "http://127.0.0.1:1", "m")
        .chat(&[Message::user("hi")], &[])
        .await
        .unwrap_err();
    println!("unreachable: {e}");
}

/// A model name typed as the address used to crash the request task, and the
/// chat then showed "Working" forever.
#[test]
fn an_address_that_is_not_one_is_explained() {
    for bad in [
        "deepseek-ai/DeepSeek-V4.1-Flash-1214",
        "api.deepinfra.com/v1",
        "file:///etc/x",
        " ",
    ] {
        for kind in ProviderKind::ALL {
            let r = build_provider(ProviderSettings {
                kind,
                base_url: bad.into(),
                model: "m".into(),
                api_key: "k".into(),
                reasoning: Reasoning::Off,
                supports_images: false,
            });
            let Err(e) = r else {
                panic!("{bad:?} was accepted")
            };
            assert!(e.to_string().contains("ddress"), "{e}");
        }
    }
}

/// A key with a line break can't go in a header: an error, not a crash.
#[tokio::test]
async fn a_request_that_cannot_be_built_is_an_error() {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let p = build_provider(ProviderSettings {
        kind: ProviderKind::Custom,
        base_url: "http://127.0.0.1:1".into(),
        model: "m".into(),
        api_key: "two\nlines".into(),
        reasoning: Reasoning::Off,
        supports_images: false,
    })
    .unwrap();
    assert!(p.chat(&[Message::user("hi")], &[]).await.is_err());
}

#[tokio::test]
async fn openai_uses_the_responses_api() {
    let (url, seen) = serve(vec![sse(&[
        r#"{"type":"response.created","response":{"status":"in_progress","output":[]}}"#,
        r#"{"type":"response.output_text.delta","delta":"Turning "}"#,
        r#"{"type":"response.output_text.delta","delta":"it down."}"#,
        r#"{"type":"response.completed","response":{"status":"completed","usage":{"input_tokens":9,"output_tokens":4},"output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Turning it down."}]},{"type":"function_call","call_id":"call_1","name":"volume_set","arguments":"{\"level\":20}"}]}}"#,
    ])])
    .await;
    let live = Mutex::new(String::new());
    let r = provider(ProviderKind::OpenAi, &format!("{url}/v1"), "gpt-6-luna")
        .chat_stream(
            &[Message::system("s"), Message::user("quieter")],
            &tools(),
            &|t| live.lock().unwrap().push_str(t),
        )
        .await
        .unwrap();
    assert_eq!(*live.lock().unwrap(), "Turning it down.");
    assert_eq!(r.message.content, "Turning it down.");
    assert_eq!(r.message.tool_calls[0].arguments, json!({"level": 20}));
    let seen = seen.lock().unwrap();
    assert!(seen[0].head.starts_with("post /v1/responses "));
    assert_eq!(seen[0].body["reasoning"]["effort"], "none");
}

#[tokio::test]
async fn openai_stream_error_event() {
    let (url, _) = serve(vec![sse(&[
        r#"{"type":"error","code":"x","message":"server busy"}"#,
    ])])
    .await;
    let e = provider(ProviderKind::OpenAi, &url, "gpt-6-luna")
        .chat(&[Message::user("hi")], &[])
        .await
        .unwrap_err();
    assert!(e.to_string().contains("server busy"), "{e}");
}

#[tokio::test]
async fn anthropic_headers_and_stream() {
    let (url, seen) = serve(vec![sse(&[
        r#"{"type":"message_start","message":{"role":"assistant","content":[],"usage":{"input_tokens":5,"output_tokens":1}}}"#,
        r#"{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"t1","name":"volume_set","input":{}}}"#,
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"level\":20}"}}"#,
        r#"{"type":"content_block_stop","index":0}"#,
        r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":8}}"#,
        r#"{"type":"message_stop"}"#,
    ])])
    .await;
    let r = provider(ProviderKind::Anthropic, &url, "claude-opus-5-5")
        .chat(&[Message::user("quieter")], &tools())
        .await
        .unwrap();
    assert_eq!(r.message.tool_calls[0].arguments, json!({"level": 20}));
    let seen = seen.lock().unwrap();
    let h = &seen[0].head;
    println!("{h}");
    assert!(h.contains("x-api-key: test-key"));
    assert!(h.contains("anthropic-version: 2026-10-21"));
    assert!(h.contains("thinking-binding-controls-2026-08-01"));
}
