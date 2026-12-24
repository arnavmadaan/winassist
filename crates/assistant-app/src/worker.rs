//! Background worker. Runs on the tokio runtime, owns the conversations (main
//! chat and the on-screen overlay), and talks to the UI thread through channels.

use crate::secrets;
use crate::voice::{TranscriptTo, VoiceEvent};
use assistant_core::agent::{ConfirmRequest, TurnContext, system_prompt};
use assistant_core::config::Config;
use assistant_core::llm::{
    LlmError, LlmProvider, Message, ProviderSettings, Reasoning, build_provider,
};
use assistant_core::policy::Risk;
use assistant_core::screen::{
    CaptureOpts, ContextBundle, ReplaceTarget, ScreenBackend, ScreenSession, TargetWindow,
};
use assistant_core::tools::ToolContext;
use assistant_core::{Agent, AgentEvent, Confirmer, ToolRegistry};
use assistant_remote::hub::Hub;
use assistant_remote::protocol::{PHONE_TOOLS, PcMsg};
use assistant_screen::prompt::{
    CONTROL_ADDENDUM, Chips, NO_CONTROL_ADDENDUM, OVERLAY_ADDENDUM, context_block,
};
use assistant_screen::quick::{self, QuickAction};
use assistant_tools::alarms::Alarm;
use async_trait::async_trait;
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::{Mutex, mpsc, oneshot};

pub enum Command {
    Send(String),
    /// A message typed on a paired phone.
    SendFromPhone(String),
    /// Turn a recording (16 kHz mono) into text.
    Transcribe {
        audio: Vec<i16>,
        reply: TranscriptTo,
    },
    Stop,
    NewChat,
    UpdateConfig(Box<Config>),
    /// Run one settings tool for the phone Settings screen (no model involved).
    PhoneTool {
        req: u64,
        name: String,
        args: serde_json::Value,
        device: String,
    },
    /// The Sky panel on a phone (see `phone_sky.rs`).
    PhoneSky(crate::phone_sky::Request),
    /// Hotkey pressed over `hwnd`: capture context and start a fresh overlay session.
    OverlaySummon {
        hwnd: u64,
        summon_id: u64,
    },
    /// A prompt typed in the overlay. `agent` forces agent mode even with a selection.
    OverlaySend {
        text: String,
        chips: Chips,
        agent: bool,
    },
    OverlayQuick {
        action: QuickAction,
    },
    OverlayReplace {
        text: String,
    },
    OverlayUndo,
    OverlayCopy {
        text: String,
    },
    /// Close: stop any running task and give focus back to the target.
    OverlayClose {
        refocus: bool,
    },
    OverlayStop,
    /// Move the overlay conversation into the main chat.
    OverlayToChat,
}

pub enum UiEvent {
    Agent(AgentEvent),
    /// A chat approval request (also shown on phones); answer it through
    /// `Hub::approvals` with this id. `raise`: bring the window to the front.
    Confirm {
        req: ConfirmRequest,
        id: u64,
        raise: bool,
    },
    /// An overlay approval request, shown in the overlay (and on phones). The
    /// channel closes when a phone answered first.
    OverlayConfirm(ConfirmRequest, oneshot::Sender<bool>),
    AlarmFired(Alarm),
    Overlay(OverlayEvent),
    /// A phone sent a chat message.
    RemoteUser {
        text: String,
        device: String,
    },
    /// A phone started a new chat.
    ChatCleared,
    /// A phone changed the WinAssist settings (already saved).
    ConfigChanged {
        cfg: Box<Config>,
        device: String,
    },
    /// Voice input on this PC.
    Voice(VoiceEvent),
    /// Something changed elsewhere (e.g. a phone answered an approval); repaint.
    Refresh,
}

pub enum OverlayEvent {
    Context {
        summon_id: u64,
        bundle: Box<ContextBundle>,
    },
    ContextFailed {
        summon_id: u64,
        error: String,
        window: Option<TargetWindow>,
    },
    Agent(AgentEvent),
    Quick {
        text: String,
        replace: bool,
    },
    QuickFailed(String),
    /// A prompt over a selection turned out to be a command, not about the
    /// text: run it as an agent task.
    NeedsAgent {
        text: String,
    },
    Replaced {
        verified: bool,
        note: Option<String>,
    },
    Notice(String),
    /// The main chat now holds the overlay conversation (for "Open in chat").
    MovedToChat,
}

/// Sends events to the UI and wakes it up (even when the window is hidden).
/// Chat events are mirrored to paired phones through the hub.
#[derive(Clone)]
pub struct UiSink {
    tx: std::sync::mpsc::Sender<UiEvent>,
    ctx: eframe::egui::Context,
    pub hub: Arc<Hub>,
}

impl UiSink {
    pub fn new(
        tx: std::sync::mpsc::Sender<UiEvent>,
        ctx: eframe::egui::Context,
        hub: Arc<Hub>,
    ) -> Self {
        Self { tx, ctx, hub }
    }
    pub fn send(&self, e: UiEvent) {
        match &e {
            UiEvent::Agent(a) => {
                if let Some(m) = PcMsg::from_agent(a) {
                    self.hub.publish(m);
                }
            }
            UiEvent::AlarmFired(a) => self.hub.publish(PcMsg::Alarm {
                label: a.label.clone(),
                at: a.next.format("%H:%M").to_string(),
            }),
            _ => {}
        }
        let _ = self.tx.send(e);
        self.ctx.request_repaint();
    }
    fn overlay(&self, e: OverlayEvent) {
        self.send(UiEvent::Overlay(e));
    }
}

/// Chat approval requests go to the desktop dialog and every connected phone;
/// the first answer wins.
struct HubConfirmer {
    sink: UiSink,
    /// The request came from a phone and may be operating another app: don't
    /// put the WinAssist window over that app while a phone can answer.
    from_phone: bool,
}

/// Overlay approval requests are answered in the overlay or on a phone.
struct OverlayConfirmer(UiSink);

/// Withdraws an approval request from the phones if the task that asked is
/// stopped before anyone answers.
struct Withdraw<'a>(&'a Hub, u64);
impl Drop for Withdraw<'_> {
    fn drop(&mut self) {
        if let Some(m) = self.0.approvals.resolve(self.1, false, "Desktop") {
            self.0.publish(m);
        }
    }
}

#[async_trait]
impl Confirmer for OverlayConfirmer {
    async fn confirm(&self, req: ConfirmRequest) -> bool {
        let hub = &self.0.hub;
        let (id, msg, mut phone) = hub.approvals.request(req.clone());
        let _withdraw = Withdraw(hub, id);
        hub.publish(msg);
        let (tx, desktop) = oneshot::channel();
        self.0.send(UiEvent::OverlayConfirm(req, tx));
        tokio::select! {
            r = desktop => {
                let ok = r.unwrap_or(false);
                match hub.approvals.resolve(id, ok, "Desktop") {
                    Some(m) => {
                        hub.publish(m);
                        ok
                    }
                    // A phone was a moment faster; its answer was announced.
                    None => phone.await.unwrap_or(false),
                }
            }
            r = &mut phone => r.unwrap_or(false),
        }
    }
}

#[async_trait]
impl Confirmer for HubConfirmer {
    async fn confirm(&self, req: ConfirmRequest) -> bool {
        let hub = &self.sink.hub;
        let (id, msg, rx) = hub.approvals.request(req.clone());
        hub.publish(msg);
        let raise = !self.from_phone || hub.phones_connected() == 0;
        self.sink.send(UiEvent::Confirm { req, id, raise });
        rx.await.unwrap_or(false)
    }
}

/// A settings change from the phone Settings screen. Same checks as a model
/// tool call: only settings tools, the tool must be enabled, risky changes
/// need approval. Changes (not reads) are shown in the chat as a record.
#[allow(clippy::too_many_arguments)]
async fn run_phone_tool(
    registry: Arc<ToolRegistry>,
    policy: assistant_core::policy::Policy,
    ctx: ToolContext,
    sink: UiSink,
    req: u64,
    name: String,
    args: serde_json::Value,
    device: String,
) {
    let args = if args.is_null() { json!({}) } else { args };
    let reply = |ok: bool, output: serde_json::Value| {
        sink.hub.publish(PcMsg::ToolResult {
            req,
            name: name.clone(),
            ok,
            output,
        })
    };
    let tool = match registry.get(&name) {
        Some(t) if PHONE_TOOLS.contains(&name.as_str()) && policy.is_enabled(&name) => t,
        Some(_) if PHONE_TOOLS.contains(&name.as_str()) => {
            return reply(
                false,
                json!({"error": format!("{name} is switched off in WinAssist Settings > Safety")}),
            );
        }
        _ => {
            return reply(
                false,
                json!({"error": format!("{name} can't be used from the phone")}),
            );
        }
    };
    let assessment = match tool.assess(&args, &ctx) {
        Ok(a) => a,
        Err(e) => return reply(false, json!({"error": e.to_string()})),
    };
    let record = assessment.risk >= Risk::Normal;
    let id = format!("phone-{req}");
    if record {
        sink.send(UiEvent::Agent(AgentEvent::ToolStarted {
            id: id.clone(),
            name: name.clone(),
            summary: format!("{} (from {device})", assessment.summary),
            risk: assessment.risk,
            args: assistant_core::tools::redact_secrets(&args),
        }));
    }
    if policy.needs_confirmation(assessment.risk) {
        let confirmer = HubConfirmer {
            sink: sink.clone(),
            from_phone: false,
        };
        let ok = confirmer
            .confirm(ConfirmRequest {
                tool: name.clone(),
                summary: assessment.summary.clone(),
                risk: assessment.risk,
                args: assistant_core::tools::redact_secrets(&args),
            })
            .await;
        if !ok {
            if record {
                sink.send(UiEvent::Agent(AgentEvent::ToolDenied { id }));
            }
            return reply(false, json!({"error": "Not allowed."}));
        }
    }
    let (ok, output) = match tool.invoke(args, &ctx).await {
        Ok(v) => (true, v),
        Err(e) => (false, json!({"error": e.to_string()})),
    };
    if record {
        sink.send(UiEvent::Agent(AgentEvent::ToolFinished {
            id,
            ok,
            output: assistant_remote::protocol::clip(&output.to_string(), 2000),
        }));
    }
    reply(ok, output);
}

fn user_name() -> String {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "the user".into())
}

fn settings(cfg: &Config, reasoning: Reasoning) -> ProviderSettings {
    ProviderSettings {
        kind: cfg.provider.kind,
        base_url: cfg.provider.base_url.clone(),
        model: cfg.provider.model.clone(),
        api_key: secrets::get(cfg.provider.kind).unwrap_or_default(),
        reasoning,
        supports_images: cfg.provider.supports_images(),
    }
}

pub fn provider(cfg: &Config, reasoning: Reasoning) -> Result<Arc<dyn LlmProvider>, String> {
    build_provider(settings(cfg, reasoning))
        .map(Arc::from)
        .map_err(|e| match e {
            LlmError::MissingKey(_) => format!("{e}. Open Settings to add your key."),
            e => e.to_string(),
        })
}

/// Ends the turn on screen if its task crashes, which would otherwise look
/// like endless work.
struct EndIfCrashed<F: Fn(AgentEvent)>(F);

impl<F: Fn(AgentEvent)> Drop for EndIfCrashed<F> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let sorry = "Something went wrong inside WinAssist. Try again, or start a new chat.";
            self.0(AgentEvent::Error(sorry.into()));
            self.0(AgentEvent::TurnDone);
        }
    }
}

/// State of the current overlay summon.
#[derive(Default)]
struct OverlayState {
    bundle: Option<ContextBundle>,
    session: Option<Arc<ScreenSession>>,
    history: Arc<Mutex<Vec<Message>>>,
    task: Option<tokio::task::JoinHandle<()>>,
    /// Last replace, for Undo.
    replaced: Option<TargetWindow>,
}

pub struct Worker {
    pub cfg: Config,
    pub registry: Arc<ToolRegistry>,
    pub data_dir: std::path::PathBuf,
    pub sink: UiSink,
    pub screen: Option<Arc<dyn ScreenBackend>>,
    /// Shared with the backend: set by Esc / the stop hotkey.
    pub stop: Arc<AtomicBool>,
    /// The model in use refused a picture.
    pub no_images: Arc<AtomicBool>,
}

impl Worker {
    fn chat_prompt(&self, control: bool) -> Message {
        let base = system_prompt(&user_name(), &self.cfg.allowed_roots);
        Message::system(if control {
            format!("{base}{CONTROL_ADDENDUM}")
        } else if self.screen.is_some() {
            format!("{base}{NO_CONTROL_ADDENDUM}")
        } else {
            base
        })
    }

    /// May a chat task operate apps? From a phone this needs the same
    /// permission as moving the mouse from it, given on the PC.
    fn chat_may_control(&self, from_phone: bool) -> bool {
        self.screen.is_some()
            && (self.cfg.overlay.screen_tools_in_chat
                || (from_phone && self.cfg.remote.allow_control))
    }

    fn overlay_prompt(&self) -> Vec<Message> {
        vec![Message::system(format!(
            "{}{OVERLAY_ADDENDUM}",
            system_prompt(&user_name(), &self.cfg.allowed_roots)
        ))]
    }

    fn tool_ctx(&self, session: Option<Arc<ScreenSession>>, screen: bool) -> ToolContext {
        ToolContext {
            allowed_roots: self.cfg.allowed_roots.clone(),
            data_dir: self.data_dir.clone(),
            screen: if screen { self.screen.clone() } else { None },
            session,
        }
    }

    pub fn session(&self, target: Option<TargetWindow>) -> ScreenSession {
        let mut s = ScreenSession::new(target, self.cfg.overlay.pixel_actions, self.stop.clone());
        s.screenshots_disabled = !self.cfg.overlay.allow_screenshots;
        s.blocked_apps = self.cfg.overlay.blocked_apps.clone();
        s.no_images = self.no_images.clone();
        s
    }

    fn new_session(&self, target: Option<TargetWindow>) -> Arc<ScreenSession> {
        Arc::new(self.session(target))
    }

    /// For the chat: works on whatever app is in front as the task goes on.
    fn chat_screen_session(&self) -> Arc<ScreenSession> {
        let mut s = self.session(None);
        s.follow_foreground = true;
        Arc::new(s)
    }

    /// Screen tools are offered only with a backend, in overlay sessions (or in
    /// chat when enabled); screenshots only for models that take images.
    fn filter(&self, screen: bool) -> assistant_core::agent::ToolFilter {
        let images = self.cfg.provider.supports_images();
        let has_backend = self.screen.is_some();
        Arc::new(move |name: &str| {
            if !assistant_screen::is_screen_tool(name) {
                return true;
            }
            screen && has_backend && (images || name != "screen_screenshot")
        })
    }
}

/// What is in front on the PC, for a chat task that may operate apps, so "this
/// page" or "the selected text" mean something.
async fn front_app_block(screen: &dyn ScreenBackend, session: &ScreenSession) -> Option<String> {
    session.set_selection(None);
    let win = screen.foreground().await.ok()?;
    if win.elevated || session.is_blocked(&win) {
        return None;
    }
    let opts = CaptureOpts {
        // Reading must not press keys in the app.
        clipboard_fallback: false,
        ..Default::default()
    };
    let bundle = screen.capture_context(win.hwnd, opts).await.ok()?;
    session.set_target(bundle.window.clone());
    session.set_selection(bundle.selection.clone());
    context_block(&bundle, Chips::default())
}

pub async fn run(mut w: Worker, mut rx: mpsc::UnboundedReceiver<Command>) {
    let history = Arc::new(Mutex::new(vec![w.chat_prompt(false)]));
    let mut current: Option<tokio::task::JoinHandle<()>> = None;
    let mut ov = OverlayState::default();
    let mut chat_session: Option<Arc<ScreenSession>> = None;
    let phone_sky = crate::phone_sky::PhoneSky::default();

    while let Some(cmd) = rx.recv().await {
        match cmd {
            Command::Send(_) | Command::SendFromPhone(_) => {
                let (text, from_phone) = match cmd {
                    Command::Send(t) => (t, false),
                    Command::SendFromPhone(t) => (t, true),
                    _ => unreachable!(),
                };
                if current.as_ref().is_some_and(|h| !h.is_finished()) {
                    // The desktop UI prevents this; a phone may not know yet.
                    w.sink.send(UiEvent::Agent(AgentEvent::Error(
                        "WinAssist is still working on the previous request.".into(),
                    )));
                    continue;
                }
                let provider = match provider(&w.cfg, w.cfg.provider.reasoning) {
                    Ok(p) => p,
                    Err(e) => {
                        w.sink.send(UiEvent::Agent(AgentEvent::Error(e)));
                        w.sink.send(UiEvent::Agent(AgentEvent::TurnDone));
                        continue;
                    }
                };
                let screen = w.chat_may_control(from_phone);
                if screen && chat_session.is_none() {
                    chat_session = Some(w.chat_screen_session());
                }
                if let Some(s) = &chat_session {
                    s.begin_task();
                    s.set_selection(None);
                }
                w.stop.store(false, Ordering::SeqCst);
                let ctx = w.tool_ctx(chat_session.clone().filter(|_| screen), screen);
                let mut policy = w.cfg.policy.clone();
                if from_phone && w.cfg.remote.confirm_all_from_phone {
                    policy.confirm = assistant_core::policy::ConfirmMode::AllChanges;
                }
                let mut agent = Agent::new(provider, w.registry.clone(), policy, ctx);
                agent.tool_filter = Some(w.filter(screen));
                if screen {
                    // Operating an app takes a few steps per window.
                    agent.max_steps = 40;
                }
                let prompt = w.chat_prompt(screen);
                let (h, s) = (history.clone(), w.sink.clone());
                current = Some(tokio::spawn(async move {
                    let _end = EndIfCrashed(|e| s.send(UiEvent::Agent(e)));
                    let mut h = h.lock().await;
                    match h.first_mut() {
                        Some(first) => *first = prompt,
                        None => h.push(prompt),
                    }
                    #[cfg(windows)]
                    let _awake = screen.then(assistant_screen::win::KeepAwake::start);
                    // At the PC the model looks when it needs to; not every
                    // message should send along what is in the app behind.
                    let context_block = match (&agent.ctx.screen, &agent.ctx.session) {
                        (Some(b), Some(session)) if from_phone => {
                            front_app_block(b.as_ref(), session).await
                        }
                        _ => None,
                    };
                    let turn = TurnContext {
                        context_block,
                        images: vec![],
                    };
                    let emit = |e: AgentEvent| s.send(UiEvent::Agent(e));
                    let confirmer = HubConfirmer {
                        sink: s.clone(),
                        from_phone,
                    };
                    if agent
                        .run_turn_with(&mut h, &text, turn, &emit, &confirmer)
                        .await
                        .is_err()
                    {
                        // Drop the failed user message so a retry doesn't duplicate it.
                        if h.last()
                            .is_some_and(|m| m.role == assistant_core::llm::Role::User)
                        {
                            h.pop();
                        }
                        s.send(UiEvent::Agent(AgentEvent::TurnDone));
                    }
                }));
            }
            Command::Transcribe { audio, reply } => {
                let target = w
                    .cfg
                    .voice
                    .resolve(w.cfg.provider.kind, secrets::get_speech);
                let auto_send = w.cfg.voice.auto_send;
                let s = w.sink.clone();
                tokio::spawn(async move {
                    let started = std::time::Instant::now();
                    let seconds = audio.len() as f32 / assistant_core::speech::RATE as f32;
                    let result = match target {
                        Ok(t) => {
                            let r = t
                                .transcribe(assistant_core::speech::encode_wav(&audio))
                                .await;
                            // Never log what was said.
                            tracing::info!(
                                service = t.service.id(),
                                ok = r.is_ok(),
                                seconds,
                                ms = started.elapsed().as_millis() as u64,
                                "voice.transcribe"
                            );
                            r
                        }
                        Err(e) => Err(e),
                    };
                    match reply {
                        TranscriptTo::Desktop { id } => {
                            s.send(UiEvent::Voice(VoiceEvent::Done { id, result }))
                        }
                        TranscriptTo::Phone { req } => {
                            let ok = result.is_ok();
                            let text = result.unwrap_or_else(|e| e);
                            s.hub.publish(PcMsg::Transcript {
                                req,
                                ok,
                                text,
                                send: ok && auto_send,
                            });
                        }
                    }
                });
            }
            Command::Stop => {
                // Text being typed into an app checks this between characters.
                w.stop.store(true, Ordering::SeqCst);
                for r in w.sink.hub.approvals.deny_all("Stop") {
                    w.sink.hub.publish(r);
                }
                if let Some(h) = current.take() {
                    h.abort();
                    w.sink
                        .send(UiEvent::Agent(AgentEvent::Error("Stopped.".into())));
                    w.sink.send(UiEvent::Agent(AgentEvent::TurnDone));
                }
            }
            Command::NewChat => {
                for r in w.sink.hub.approvals.deny_all("New chat") {
                    w.sink.hub.publish(r);
                }
                if let Some(h) = current.take() {
                    h.abort();
                }
                *history.lock().await = vec![w.chat_prompt(false)];
                chat_session = None;
            }
            Command::PhoneTool {
                req,
                name,
                args,
                device,
            } => {
                let ctx = w.tool_ctx(None, false);
                let mut policy = w.cfg.policy.clone();
                if w.cfg.remote.confirm_all_from_phone {
                    policy.confirm = assistant_core::policy::ConfirmMode::AllChanges;
                }
                tokio::spawn(run_phone_tool(
                    w.registry.clone(),
                    policy,
                    ctx,
                    w.sink.clone(),
                    req,
                    name,
                    args,
                    device,
                ));
            }
            Command::PhoneSky(req) => phone_sky.handle(&w, req),
            Command::UpdateConfig(c) => {
                // The next turn builds its system prompt from these settings.
                w.cfg = *c;
                w.no_images = Arc::default();
                chat_session = None;
            }

            // ---------------------------------------------------------- overlay
            Command::OverlaySummon { hwnd, summon_id } => {
                if let Some(t) = ov.task.take() {
                    t.abort();
                }
                w.stop.store(false, Ordering::SeqCst);
                ov = OverlayState {
                    history: Arc::new(Mutex::new(w.overlay_prompt())),
                    ..Default::default()
                };
                let Some(screen) = w.screen.clone() else {
                    w.sink.overlay(OverlayEvent::ContextFailed {
                        summon_id,
                        error: "Screen context is only available on Windows.".into(),
                        window: None,
                    });
                    continue;
                };
                // Opened over WinAssist itself: the app behind it is meant.
                let window = match hwnd {
                    0 => screen.foreground().await,
                    h => screen.window(h).await,
                };
                let window = match window {
                    Ok(win) => win,
                    Err(e) => {
                        w.sink.overlay(OverlayEvent::ContextFailed {
                            summon_id,
                            error: e.to_string(),
                            window: None,
                        });
                        continue;
                    }
                };
                let session = w.new_session(Some(window.clone()));
                ov.session = Some(session.clone());
                if session.is_blocked(&window) {
                    let mut b = ContextBundle::new(window);
                    b.blocked = true;
                    b.notes.push(format!(
                        "{} is on your blocked-apps list, so nothing was read from it.",
                        b.window.process_name
                    ));
                    ov.bundle = Some(b.clone());
                    w.sink.overlay(OverlayEvent::Context {
                        summon_id,
                        bundle: Box::new(b),
                    });
                    continue;
                }
                let opts = CaptureOpts {
                    selection: w.cfg.overlay.auto_attach_selection,
                    clipboard_fallback: w.cfg.overlay.clipboard_fallback,
                    ..Default::default()
                };
                let hwnd = window.hwnd;
                match screen.capture_context(hwnd, opts).await {
                    Ok(mut b) => {
                        if w.cfg.overlay.auto_attach_window
                            && !b.window.elevated
                            && let Ok(s) = screen.snapshot(hwnd, Default::default()).await
                        {
                            b.outline = Some(assistant_screen::outline::render(
                                &s,
                                assistant_screen::outline::OutlineOpts { token_budget: 3000 },
                            ));
                        }
                        session.set_selection(b.selection.clone());
                        ov.bundle = Some(b.clone());
                        w.sink.overlay(OverlayEvent::Context {
                            summon_id,
                            bundle: Box::new(b),
                        });
                    }
                    Err(e) => {
                        let mut b = ContextBundle::new(window.clone());
                        b.notes.push(format!("Couldn't read the window: {e}"));
                        ov.bundle = Some(b);
                        w.sink.overlay(OverlayEvent::ContextFailed {
                            summon_id,
                            error: e.to_string(),
                            window: Some(window),
                        });
                    }
                }
            }
            Command::OverlaySend {
                text,
                chips,
                agent: force_agent,
            } => {
                if let Some(t) = ov.task.as_mut() {
                    // A quick action that asked for the agent is just ending.
                    let ended = t.is_finished()
                        || tokio::time::timeout(std::time::Duration::from_millis(200), t)
                            .await
                            .is_ok();
                    if !ended {
                        continue;
                    }
                    ov.task = None;
                }
                w.stop.store(false, Ordering::SeqCst);
                let selection = ov
                    .bundle
                    .as_ref()
                    .and_then(|b| b.selection.clone())
                    .filter(|_| chips.selection);
                // A prompt over a selection without "Agent" is a quick transform/answer.
                if let Some(sel) = selection.filter(|_| !force_agent) {
                    let app = ov
                        .bundle
                        .as_ref()
                        .map(|b| b.window.process_name.clone())
                        .unwrap_or_default();
                    ov.task = Some(spawn_quick(&w, QuickAction::Custom(text), sel.text, app));
                    continue;
                }
                let reasoning = if w.cfg.overlay.think_harder {
                    Reasoning::High
                } else {
                    w.cfg.provider.reasoning
                };
                let provider = match provider(&w.cfg, reasoning) {
                    Ok(p) => p,
                    Err(e) => {
                        w.sink.overlay(OverlayEvent::Agent(AgentEvent::Error(e)));
                        w.sink.overlay(OverlayEvent::Agent(AgentEvent::TurnDone));
                        continue;
                    }
                };
                let session = ov.session.clone().unwrap_or_else(|| w.new_session(None));
                if !chips.selection {
                    session.set_selection(None);
                }
                let mut agent = Agent::new(
                    provider,
                    w.registry.clone(),
                    w.cfg.policy.clone(),
                    w.tool_ctx(Some(session), true),
                );
                agent.max_steps = 40;
                agent.tool_filter = Some(w.filter(true));
                let turn = TurnContext {
                    context_block: ov.bundle.as_ref().and_then(|b| context_block(b, chips)),
                    images: vec![],
                };
                let (h, s) = (ov.history.clone(), w.sink.clone());
                ov.task = Some(tokio::spawn(async move {
                    let _end = EndIfCrashed(|e| s.overlay(OverlayEvent::Agent(e)));
                    let mut h = h.lock().await;
                    let emit = |e: AgentEvent| s.overlay(OverlayEvent::Agent(e));
                    if agent
                        .run_turn_with(&mut h, &text, turn, &emit, &OverlayConfirmer(s.clone()))
                        .await
                        .is_err()
                    {
                        if h.last()
                            .is_some_and(|m| m.role == assistant_core::llm::Role::User)
                        {
                            h.pop();
                        }
                        s.overlay(OverlayEvent::Agent(AgentEvent::TurnDone));
                    }
                }));
            }
            Command::OverlayQuick { action } => {
                if ov.task.as_ref().is_some_and(|t| !t.is_finished()) {
                    continue;
                }
                let Some(b) = ov.bundle.as_ref() else {
                    continue;
                };
                let Some(sel) = b.selection.clone() else {
                    w.sink
                        .overlay(OverlayEvent::QuickFailed("Select some text first.".into()));
                    continue;
                };
                if let QuickAction::Translate(lang) = &action
                    && w.cfg.overlay.translate_to != *lang
                {
                    w.cfg.overlay.translate_to = lang.clone();
                    let _ = w.cfg.save();
                }
                let app = b.window.process_name.clone();
                ov.task = Some(spawn_quick(&w, action, sel.text, app));
            }
            Command::OverlayReplace { text } => {
                let (Some(screen), Some(b)) = (w.screen.clone(), ov.bundle.clone()) else {
                    continue;
                };
                let target = ReplaceTarget {
                    window: b.window.clone(),
                    selection: b.selection.clone(),
                };
                let original = b
                    .selection
                    .as_ref()
                    .map(|s| s.text.clone())
                    .unwrap_or_default();
                let text = quick::reapply_whitespace(&original, &text);
                ov.replaced = Some(b.window.clone());
                let s = w.sink.clone();
                tokio::spawn(async move {
                    match screen.replace_selection(&target, &text).await {
                        Ok(o) => s.overlay(OverlayEvent::Replaced {
                            verified: o.verified,
                            note: o.note,
                        }),
                        Err(e) => s.overlay(OverlayEvent::QuickFailed(format!(
                            "Couldn't replace the text: {e}"
                        ))),
                    }
                });
            }
            Command::OverlayUndo => {
                let (Some(screen), Some(win)) = (w.screen.clone(), ov.replaced.clone()) else {
                    continue;
                };
                let s = w.sink.clone();
                tokio::spawn(async move {
                    match screen.undo(&win).await {
                        Ok(()) => s.overlay(OverlayEvent::Notice(
                            "Undone (sent Ctrl+Z to the app).".into(),
                        )),
                        Err(e) => {
                            s.overlay(OverlayEvent::QuickFailed(format!("Couldn't undo: {e}")))
                        }
                    }
                });
            }
            Command::OverlayCopy { text } => {
                let Some(screen) = w.screen.clone() else {
                    continue;
                };
                let s = w.sink.clone();
                tokio::spawn(async move {
                    match screen.copy_text(&text).await {
                        Ok(()) => s.overlay(OverlayEvent::Notice("Copied.".into())),
                        Err(e) => s.overlay(OverlayEvent::QuickFailed(e.to_string())),
                    }
                });
            }
            Command::OverlayStop => {
                w.stop.store(true, Ordering::SeqCst);
                if let Some(t) = ov.task.take() {
                    t.abort();
                    w.sink
                        .overlay(OverlayEvent::Agent(AgentEvent::Error("Stopped.".into())));
                    w.sink.overlay(OverlayEvent::Agent(AgentEvent::TurnDone));
                }
            }
            Command::OverlayClose { refocus } => {
                // Only stop what the overlay started: a chat or phone task may
                // be operating another app.
                if let Some(t) = ov.task.take().filter(|t| !t.is_finished()) {
                    w.stop.store(true, Ordering::SeqCst);
                    t.abort();
                }
                if refocus && let (Some(screen), Some(b)) = (w.screen.clone(), ov.bundle.as_ref()) {
                    let h = b.window.hwnd;
                    tokio::spawn(async move {
                        let _ = screen.focus_window(h).await;
                    });
                }
            }
            Command::OverlayToChat => {
                if let Some(h) = current.take() {
                    h.abort();
                }
                let mut moved = ov.history.lock().await.clone();
                if let Some(first) = moved.first_mut() {
                    *first = w.chat_prompt(false);
                }
                *history.lock().await = moved;
                w.sink.overlay(OverlayEvent::MovedToChat);
            }
        }
    }
}

fn spawn_quick(
    w: &Worker,
    action: QuickAction,
    selection: String,
    app: String,
) -> tokio::task::JoinHandle<()> {
    // Quick actions: no tools, thinking off, fast.
    let p = provider(&w.cfg, Reasoning::Off);
    let s = w.sink.clone();
    tokio::spawn(async move {
        let p = match p {
            Ok(p) => p,
            Err(e) => return s.overlay(OverlayEvent::QuickFailed(e)),
        };
        let started = std::time::Instant::now();
        match quick::run(p.as_ref(), &action, &selection, &app).await {
            Ok(r) => {
                tracing::info!(ms = started.elapsed().as_millis() as u64, "sky.quick");
                if let (true, QuickAction::Custom(text)) = (r.act, &action) {
                    return s.overlay(OverlayEvent::NeedsAgent { text: text.clone() });
                }
                s.overlay(OverlayEvent::Quick {
                    text: r.text,
                    replace: r.replace,
                })
            }
            Err(e) => s.overlay(OverlayEvent::QuickFailed(e.to_string())),
        }
    })
}
