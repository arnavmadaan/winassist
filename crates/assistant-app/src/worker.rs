//! Background chat worker. Runs on the tokio runtime, owns the conversation,
//! and talks to the UI thread through channels.

use crate::secrets;
use assistant_core::agent::{ConfirmRequest, system_prompt};
use assistant_core::config::Config;
use assistant_core::llm::{Message, ProviderSettings, build_provider};
use assistant_core::policy::Risk;
use assistant_core::tools::ToolContext;
use assistant_core::{Agent, AgentEvent, Confirmer, ToolRegistry};
use assistant_remote::hub::Hub;
use assistant_remote::protocol::{PHONE_TOOLS, PcMsg};
use assistant_tools::alarms::Alarm;
use async_trait::async_trait;
use serde_json::json;
use std::sync::Arc;
use tokio::sync::{Mutex, mpsc};

pub enum Command {
    Send(String),
    /// A message typed on a paired phone.
    SendFromPhone(String),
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
}

pub enum UiEvent {
    Agent(AgentEvent),
    /// An approval request; answer it through `Hub::approvals` with this id.
    Confirm(ConfirmRequest, u64),
    AlarmFired(Alarm),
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
    /// Something changed elsewhere (e.g. a phone answered an approval); repaint.
    Refresh,
}

/// Sends events to the UI and wakes it up (even when the window is hidden).
/// Chat events are mirrored to paired phones through the hub.
#[derive(Clone)]
pub struct UiSink {
    tx: std::sync::mpsc::Sender<UiEvent>,
    ctx: eframe::egui::Context,
    hub: Arc<Hub>,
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
}

/// Approval requests go to the desktop dialog and every connected phone; the
/// first answer wins.
struct HubConfirmer(UiSink);

#[async_trait]
impl Confirmer for HubConfirmer {
    async fn confirm(&self, req: ConfirmRequest) -> bool {
        let (id, msg, rx) = self.0.hub.approvals.request(req.clone());
        self.0.hub.publish(msg);
        self.0.send(UiEvent::Confirm(req, id));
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
        let ok = HubConfirmer(sink.clone())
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

pub async fn run(
    mut cfg: Config,
    registry: Arc<ToolRegistry>,
    data_dir: std::path::PathBuf,
    sink: UiSink,
    mut rx: mpsc::UnboundedReceiver<Command>,
) {
    let fresh = |cfg: &Config| {
        vec![Message::system(system_prompt(
            &user_name(),
            &cfg.allowed_roots,
        ))]
    };
    let history = Arc::new(Mutex::new(fresh(&cfg)));
    let mut current: Option<tokio::task::JoinHandle<()>> = None;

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
                    sink.send(UiEvent::Agent(AgentEvent::Error(
                        "WinAssist is still working on the previous request.".into(),
                    )));
                    continue;
                }
                let settings = ProviderSettings {
                    kind: cfg.provider.kind,
                    base_url: cfg.provider.base_url.clone(),
                    model: cfg.provider.model.clone(),
                    api_key: secrets::get(cfg.provider.kind).unwrap_or_default(),
                    reasoning: cfg.provider.reasoning,
                };
                let provider = match build_provider(settings) {
                    Ok(p) => Arc::from(p),
                    Err(e) => {
                        sink.send(UiEvent::Agent(AgentEvent::Error(format!(
                            "{e}. Open Settings to add your key."
                        ))));
                        sink.send(UiEvent::Agent(AgentEvent::TurnDone));
                        continue;
                    }
                };
                let ctx = ToolContext {
                    allowed_roots: cfg.allowed_roots.clone(),
                    data_dir: data_dir.clone(),
                };
                let mut policy = cfg.policy.clone();
                if from_phone && cfg.remote.confirm_all_from_phone {
                    policy.confirm = assistant_core::policy::ConfirmMode::AllChanges;
                }
                let agent = Agent::new(provider, registry.clone(), policy, ctx);
                let (h, s) = (history.clone(), sink.clone());
                current = Some(tokio::spawn(async move {
                    let mut h = h.lock().await;
                    let emit = |e: AgentEvent| s.send(UiEvent::Agent(e));
                    if agent
                        .run_turn(&mut h, &text, &emit, &HubConfirmer(s.clone()))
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
            Command::Stop => {
                for r in sink.hub.approvals.deny_all("Stop") {
                    sink.hub.publish(r);
                }
                if let Some(h) = current.take() {
                    h.abort();
                    sink.send(UiEvent::Agent(AgentEvent::Error("Stopped.".into())));
                    sink.send(UiEvent::Agent(AgentEvent::TurnDone));
                }
            }
            Command::NewChat => {
                for r in sink.hub.approvals.deny_all("New chat") {
                    sink.hub.publish(r);
                }
                if let Some(h) = current.take() {
                    h.abort();
                }
                *history.lock().await = fresh(&cfg);
            }
            Command::PhoneTool {
                req,
                name,
                args,
                device,
            } => {
                let ctx = ToolContext {
                    allowed_roots: cfg.allowed_roots.clone(),
                    data_dir: data_dir.clone(),
                };
                let mut policy = cfg.policy.clone();
                if cfg.remote.confirm_all_from_phone {
                    policy.confirm = assistant_core::policy::ConfirmMode::AllChanges;
                }
                tokio::spawn(run_phone_tool(
                    registry.clone(),
                    policy,
                    ctx,
                    sink.clone(),
                    req,
                    name,
                    args,
                    device,
                ));
            }
            Command::UpdateConfig(c) => {
                let roots_changed = c.allowed_roots != cfg.allowed_roots;
                cfg = *c;
                if roots_changed {
                    let mut h = history.lock().await;
                    if let Some(first) = h.first_mut() {
                        *first = Message::system(system_prompt(&user_name(), &cfg.allowed_roots));
                    }
                }
            }
        }
    }
}
