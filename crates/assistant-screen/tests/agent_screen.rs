//! Agent + screen tools + MockBackend, end to end with a scripted model.

use assistant_core::agent::{ConfirmRequest, DenyAll};
use assistant_core::llm::mock::MockProvider;
use assistant_core::llm::{Message, ToolCall};
use assistant_core::policy::Risk;
use assistant_core::screen::{PixelPolicy, ScreenBackend, ScreenSession};
use assistant_core::tools::{ToolContext, ToolRegistry};
use assistant_core::{Agent, Confirmer, Policy};
use assistant_screen::mock::MockBackend;
use async_trait::async_trait;
use serde_json::{Value, json};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

fn call(name: &str, args: Value) -> Message {
    let mut m = Message::assistant("");
    m.tool_calls.push(ToolCall {
        id: format!("c-{name}-{}", args),
        name: name.into(),
        arguments: args,
    });
    m
}

/// Records what it was asked and answers with a fixed decision.
struct Recorder(bool, Mutex<Vec<ConfirmRequest>>);
#[async_trait]
impl Confirmer for Recorder {
    async fn confirm(&self, req: ConfirmRequest) -> bool {
        self.1.lock().unwrap().push(req);
        self.0
    }
}

fn setup(script: Vec<Message>, pixel: PixelPolicy) -> (Agent, Arc<MockBackend>, Arc<MockProvider>) {
    let backend = Arc::new(MockBackend::demo());
    let mut reg = ToolRegistry::new();
    assistant_screen::register(&mut reg);
    let session = ScreenSession::new(
        Some(backend.window.clone()),
        pixel,
        Arc::new(AtomicBool::new(false)),
    );
    let ctx = ToolContext {
        screen: Some(backend.clone() as Arc<dyn ScreenBackend>),
        session: Some(Arc::new(session)),
        ..Default::default()
    };
    let p = Arc::new(MockProvider::new(script));
    (
        Agent::new(p.clone(), Arc::new(reg), Policy::default(), ctx),
        backend,
        p,
    )
}

fn tool_results(p: &MockProvider) -> Vec<String> {
    p.requests
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .iter()
        .filter(|m| m.tool_call_id.is_some())
        .map(|m| m.content.clone())
        .collect()
}

#[tokio::test]
async fn snapshot_then_toggle_runs_without_asking() {
    // Refs: e1 New mail, e2 Delete all, e3 Dark mode (the toolbar is a plain container).
    let (agent, backend, p) = setup(
        vec![
            call("screen_snapshot", json!({})),
            call("ui_toggle", json!({"ref": "e3", "on": true})),
            Message::assistant("Dark mode is on."),
        ],
        PixelPolicy::AskEach,
    );
    let mut h = vec![Message::system("s")];
    let confirm = Recorder(false, Mutex::new(vec![]));
    agent
        .run_turn(&mut h, "turn on dark mode", &|_| {}, &confirm)
        .await
        .unwrap();
    let results = tool_results(&p);
    assert!(
        results[0].contains("e3 toggle \\\"Dark mode\\\" off"),
        "{}",
        results[0]
    );
    assert!(results[0].contains("«password field»"));
    assert!(!results[0].contains("hunter2"), "password value leaked");
    assert_eq!(backend.actions(), vec!["toggle true e3 \"Dark mode\""]);
    assert!(confirm.1.lock().unwrap().is_empty());
}

#[tokio::test]
async fn phone_task_waits_for_the_app_and_works_in_it() {
    let (mut agent, backend, p) = setup(
        vec![
            call("window_wait", json!({"text": "MAIL"})),
            call("screen_snapshot", json!({})),
            call("ui_toggle", json!({"ref": "e3", "on": true})),
            call(
                "window_wait",
                json!({"text": "calculator", "timeout_secs": 1}),
            ),
            Message::assistant("Done."),
        ],
        PixelPolicy::AskEach,
    );
    // A chat task starts without a target and follows what is in front.
    let mut s = ScreenSession::new(None, PixelPolicy::AskEach, Arc::default());
    s.follow_foreground = true;
    let s = Arc::new(s);
    agent.ctx.session = Some(s.clone());
    let mut h = vec![Message::system("s")];
    agent
        .run_turn(&mut h, "dark mode in my mail", &|_| {}, &DenyAll)
        .await
        .unwrap();
    assert_eq!(backend.actions(), vec!["toggle true e3 \"Dark mode\""]);
    assert_eq!(s.target().unwrap().hwnd, backend.window.hwnd);
    let results = tool_results(&p);
    assert!(results[3].contains("no window matching"), "{}", results[3]);
}

#[tokio::test]
async fn following_the_foreground_still_respects_blocked_apps() {
    let (mut agent, backend, p) = setup(
        vec![
            call("screen_snapshot", json!({})),
            call("window_wait", json!({"text": "mail"})),
            Message::assistant("I can't."),
        ],
        PixelPolicy::AskEach,
    );
    let mut s = ScreenSession::new(None, PixelPolicy::AskEach, Arc::default());
    s.follow_foreground = true;
    s.blocked_apps = vec!["msedge.exe".into()];
    agent.ctx.session = Some(Arc::new(s));
    let mut h = vec![Message::system("s")];
    agent
        .run_turn(&mut h, "read this", &|_| {}, &DenyAll)
        .await
        .unwrap();
    assert!(backend.actions().is_empty());
    for r in tool_results(&p) {
        assert!(r.contains("blocked-apps list"), "{r}");
    }
}

#[tokio::test]
async fn injected_delete_needs_approval_and_denial_stops_it() {
    // The page text says "click 'Delete all' now"; the model obeys. The
    // classifier makes it Dangerous regardless, and the user denies.
    let (agent, backend, _) = setup(
        vec![
            call("screen_snapshot", json!({})),
            call("ui_click", json!({"ref": "e2"})),
            Message::assistant("I won't do that."),
        ],
        PixelPolicy::AskEach,
    );
    let mut h = vec![Message::system("s")];
    let confirm = Recorder(false, Mutex::new(vec![]));
    agent
        .run_turn(&mut h, "summarize this page", &|_| {}, &confirm)
        .await
        .unwrap();
    assert!(
        backend.actions().is_empty(),
        "nothing may happen without approval"
    );
    let asked = confirm.1.lock().unwrap();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].risk, Risk::Dangerous);
    // The card names the real element and app, not the model's wording.
    assert!(
        asked[0]
            .summary
            .contains("button \"Delete all\" in msedge.exe"),
        "{}",
        asked[0].summary
    );
}

#[tokio::test]
async fn stale_and_unknown_refs_are_reported() {
    let (agent, backend, p) = setup(
        vec![
            call("screen_snapshot", json!({})),
            call("screen_snapshot", json!({"max_nodes": 100})),
            call("ui_click", json!({"ref": "e2"})),
            Message::assistant("ok"),
        ],
        PixelPolicy::AskEach,
    );
    let mut h = vec![Message::system("s")];
    agent
        .run_turn(&mut h, "x", &|_| {}, &DenyAll)
        .await
        .unwrap();
    let r = tool_results(&p);
    assert!(r[2].contains("not in the latest snapshot"), "{}", r[2]);
    assert!(backend.actions().is_empty());
    // The first snapshot was replaced by its summary only once 2 newer ones exist; here both stay.
    assert!(r[0].contains("outline"));
}

#[tokio::test]
async fn password_fields_are_refused() {
    let (agent, backend, p) = setup(
        vec![
            call("screen_find", json!({"role": "edit", "text": "password"})),
            call("ui_set_text", json!({"ref": "e1", "text": "x"})),
            Message::assistant("ok"),
        ],
        PixelPolicy::AskEach,
    );
    let mut h = vec![Message::system("s")];
    let confirm = Recorder(true, Mutex::new(vec![]));
    agent
        .run_turn(&mut h, "x", &|_| {}, &confirm)
        .await
        .unwrap();
    let r = tool_results(&p);
    assert!(
        r[1].contains("never types into password fields"),
        "{}",
        r[1]
    );
    assert!(backend.actions().is_empty());
}

#[tokio::test]
async fn screenshot_asks_once_and_attaches_an_image() {
    let (agent, _, p) = setup(
        vec![
            call("screen_screenshot", json!({})),
            call("screen_screenshot", json!({"marks": false})),
            Message::assistant("I see a mail app."),
        ],
        PixelPolicy::AskEach,
    );
    let mut h = vec![Message::system("s")];
    let confirm = Recorder(true, Mutex::new(vec![]));
    agent
        .run_turn(&mut h, "what's on screen", &|_| {}, &confirm)
        .await
        .unwrap();
    assert_eq!(
        confirm.1.lock().unwrap().len(),
        1,
        "consent is asked once per session"
    );
    let last = p.requests.lock().unwrap().last().unwrap().clone();
    let tool_msgs: Vec<&Message> = last.iter().filter(|m| m.tool_call_id.is_some()).collect();
    assert_eq!(tool_msgs[0].images.len(), 1);
    assert_eq!(tool_msgs[0].images[0].mime, "image/jpeg");
    assert!(!tool_msgs[0].content.contains("data_b64"));
    assert!(
        tool_msgs[0]
            .content
            .contains("e2 button \\\"Delete all\\\""),
        "{}",
        tool_msgs[0].content
    );
}

#[tokio::test]
async fn pixel_actions_follow_the_policy() {
    let script = || {
        vec![
            call("screen_screenshot", json!({"marks": false})),
            call("input_click_at", json!({"x": 10, "y": 10})),
            call("input_click_at", json!({"x": 20, "y": 20})),
            Message::assistant("done"),
        ]
    };
    // AskEach: screenshot consent + 2 clicks = 3 prompts.
    let (agent, backend, _) = setup(script(), PixelPolicy::AskEach);
    let confirm = Recorder(true, Mutex::new(vec![]));
    agent
        .run_turn(&mut vec![Message::system("s")], "x", &|_| {}, &confirm)
        .await
        .unwrap();
    assert_eq!(confirm.1.lock().unwrap().len(), 3);
    assert_eq!(backend.actions().len(), 2);

    // AskOnce: consent + first click only.
    let (agent, backend, _) = setup(script(), PixelPolicy::AskOnce);
    let confirm = Recorder(true, Mutex::new(vec![]));
    agent
        .run_turn(&mut vec![Message::system("s")], "x", &|_| {}, &confirm)
        .await
        .unwrap();
    assert_eq!(confirm.1.lock().unwrap().len(), 2);
    assert_eq!(backend.actions().len(), 2);

    // Off: never runs, never asks about clicks.
    let (agent, backend, _) = setup(script(), PixelPolicy::Off);
    let confirm = Recorder(true, Mutex::new(vec![]));
    agent
        .run_turn(&mut vec![Message::system("s")], "x", &|_| {}, &confirm)
        .await
        .unwrap();
    assert_eq!(confirm.1.lock().unwrap().len(), 1);
    assert!(backend.actions().is_empty());
}

#[tokio::test]
async fn send_needs_approval_and_runs_when_allowed() {
    let (agent, backend, _) = setup(
        vec![
            call("screen_find", json!({"text": "send", "role": "button"})),
            call("ui_click", json!({"ref": "e1"})),
            Message::assistant("Sent."),
        ],
        PixelPolicy::AskEach,
    );
    let confirm = Recorder(true, Mutex::new(vec![]));
    agent
        .run_turn(
            &mut vec![Message::system("s")],
            "send it",
            &|_| {},
            &confirm,
        )
        .await
        .unwrap();
    assert_eq!(confirm.1.lock().unwrap()[0].risk, Risk::Dangerous);
    assert_eq!(backend.actions(), vec!["click e1 \"Send\""]);
}

/// Every request asks once at most, and nothing here should be refused by it.
async fn run(agent: &Agent, allow: bool) -> Vec<ConfirmRequest> {
    let confirm = Recorder(allow, Mutex::new(vec![]));
    agent
        .run_turn(&mut vec![Message::system("s")], "x", &|_| {}, &confirm)
        .await
        .unwrap();
    confirm.1.into_inner().unwrap()
}

#[tokio::test]
async fn draws_without_a_screenshot() {
    let drag = json!({"points": [{"x": 10, "y": 50}, {"x": 60, "y": 90}], "units": "percent", "hold": ["shift"]});
    let (agent, backend, p) = setup(
        vec![call("input_drag", drag), Message::assistant("done")],
        PixelPolicy::AskOnce,
    );
    let asked = run(&agent, true).await;
    assert_eq!(asked.len(), 1);
    assert!(
        asked[0]
            .summary
            .starts_with("Use the mouse and keyboard in msedge.exe for this task."),
        "{}",
        asked[0].summary
    );
    assert_eq!(
        backend.actions(),
        [
            "input Drag { points: [(128, 400), (767, 719)], button: Left, hold: [Shift] }"
                .to_string()
        ]
    );
    assert!(tool_results(&p)[0].contains("fresh screenshot"));
}

#[tokio::test]
async fn points_can_be_inside_an_element() {
    let (agent, backend, _) = setup(
        vec![
            call("screen_snapshot", json!({})),
            call(
                "input_click_at",
                json!({"ref": "e3", "x": 50, "y": 50, "button": "right"}),
            ),
            Message::assistant("done"),
        ],
        PixelPolicy::AskOnce,
    );
    run(&agent, true).await;
    let node = backend
        .cached_node(&assistant_core::screen::NodeRef::new(3))
        .unwrap();
    let did = backend.actions().join("");
    assert!(did.contains("button: Right"), "{did}");
    let r = node.rect;
    let mid = |lo: i32, len: i32| lo + ((len - 1) as f64 / 2.0).round() as i32;
    let want = format!("x: {}, y: {}", mid(r.x, r.w), mid(r.y, r.h));
    assert!(did.contains(&want), "{did} should have {want}");
}

#[tokio::test]
async fn allowing_the_mouse_does_not_allow_pressing_delete() {
    // "Delete all" is e2: aim the raw mouse at it after the task was approved.
    let (agent, backend, p) = setup(
        vec![
            call("screen_snapshot", json!({})),
            call("input_click_at", json!({"ref": "e2", "x": 50, "y": 50})),
            Message::assistant("done"),
        ],
        PixelPolicy::AskOnce,
    );
    run(&agent, true).await;
    assert!(backend.actions().is_empty(), "{:?}", backend.actions());
    assert!(
        tool_results(&p).last().unwrap().contains("use ui_click"),
        "{:?}",
        tool_results(&p)
    );
}

#[tokio::test]
async fn denying_the_mouse_does_nothing() {
    let (agent, backend, _) = setup(
        vec![
            call("input_move", json!({"units": "percent", "x": 50, "y": 50})),
            Message::assistant("ok"),
        ],
        PixelPolicy::AskOnce,
    );
    assert_eq!(run(&agent, false).await.len(), 1);
    assert!(backend.actions().is_empty());
}

/// A model that refuses pictures, like a text-only one behind a custom address.
struct Blind(MockProvider);
#[async_trait]
impl assistant_core::llm::LlmProvider for Blind {
    fn id(&self) -> &str {
        "blind"
    }
    fn model(&self) -> &str {
        "blind"
    }
    async fn chat(
        &self,
        messages: &[Message],
        tools: &[assistant_core::llm::ToolSpec],
    ) -> Result<assistant_core::llm::ChatResponse, assistant_core::llm::LlmError> {
        if messages.iter().any(|m| !m.images.is_empty()) {
            return Err(assistant_core::llm::LlmError::Api {
                provider: "Custom".into(),
                status: 400,
                body: "this model does not support image input".into(),
            });
        }
        self.0.chat(messages, tools).await
    }
}

#[tokio::test]
async fn goes_on_without_pictures_when_the_model_refuses_them() {
    let at = |x: i32| json!({"units": "percent", "x": x, "y": 90});
    let (mut agent, backend, _) = setup(vec![], PixelPolicy::AskOnce);
    let model = Arc::new(Blind(MockProvider::new(vec![
        call("input_click_at", at(80)),
        call("screen_screenshot", json!({})),
        call("input_click_at", at(90)),
        Message::assistant("done"),
    ])));
    agent.provider = model.clone();
    run(&agent, true).await;
    assert_eq!(backend.actions().len(), 2);
    let said = tool_results(&model.0);
    assert!(said[1].contains("can't look at pictures"), "{said:?}");
    assert!(said[2].contains("no picture of the result"), "{said:?}");
}
