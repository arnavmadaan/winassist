//! Background chat worker. Runs on the tokio runtime, owns the conversation,
//! and talks to the UI thread through channels.

use crate::secrets;
use assistant_core::agent::{ConfirmRequest, system_prompt};
use assistant_core::config::Config;
use assistant_core::llm::{Message, ProviderSettings, build_provider};
use assistant_core::tools::ToolContext;
use assistant_core::{Agent, AgentEvent, Confirmer, ToolRegistry};
use assistant_tools::alarms::Alarm;
use async_trait::async_trait;
use std::sync::Arc;
use tokio::sync::{Mutex, mpsc, oneshot};

pub enum Command {
    Send(String),
    Stop,
    NewChat,
    UpdateConfig(Box<Config>),
}

pub enum UiEvent {
    Agent(AgentEvent),
    Confirm(ConfirmRequest, oneshot::Sender<bool>),
    AlarmFired(Alarm),
}

/// Sends events to the UI and wakes it up (even when the window is hidden).
#[derive(Clone)]
pub struct UiSink {
    tx: std::sync::mpsc::Sender<UiEvent>,
    ctx: eframe::egui::Context,
}

impl UiSink {
    pub fn new(tx: std::sync::mpsc::Sender<UiEvent>, ctx: eframe::egui::Context) -> Self {
        Self { tx, ctx }
    }
    pub fn send(&self, e: UiEvent) {
        let _ = self.tx.send(e);
        self.ctx.request_repaint();
    }
}

struct UiConfirmer(UiSink);

#[async_trait]
impl Confirmer for UiConfirmer {
    async fn confirm(&self, req: ConfirmRequest) -> bool {
        let (tx, rx) = oneshot::channel();
        self.0.send(UiEvent::Confirm(req, tx));
        rx.await.unwrap_or(false)
    }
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
            Command::Send(text) => {
                if current.as_ref().is_some_and(|h| !h.is_finished()) {
                    continue; // UI prevents this; ignore just in case.
                }
                let settings = ProviderSettings {
                    kind: cfg.provider.kind,
                    base_url: cfg.provider.base_url.clone(),
                    model: cfg.provider.model.clone(),
                    api_key: secrets::get(cfg.provider.kind).unwrap_or_default(),
                    reasoning: cfg.provider.reasoning,
                    supports_images: cfg.provider.supports_images(),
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
                    ..Default::default()
                };
                let agent = Agent::new(provider, registry.clone(), cfg.policy.clone(), ctx);
                let (h, s) = (history.clone(), sink.clone());
                current = Some(tokio::spawn(async move {
                    let mut h = h.lock().await;
                    let emit = |e: AgentEvent| s.send(UiEvent::Agent(e));
                    if agent
                        .run_turn(&mut h, &text, &emit, &UiConfirmer(s.clone()))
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
                if let Some(h) = current.take() {
                    h.abort();
                    sink.send(UiEvent::Agent(AgentEvent::Error("Stopped.".into())));
                    sink.send(UiEvent::Agent(AgentEvent::TurnDone));
                }
            }
            Command::NewChat => {
                if let Some(h) = current.take() {
                    h.abort();
                }
                *history.lock().await = fresh(&cfg);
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
