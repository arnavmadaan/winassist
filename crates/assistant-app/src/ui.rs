//! The main window: its state and events. The screens are in `ui/`.

mod chat;
mod settings;

pub use chat::approval;

use crate::overlay::Overlay;
use crate::secrets;
use crate::voice::{Target, Voice};
use crate::worker::{Command, OverlayEvent, UiEvent};
use assistant_core::agent::ConfirmRequest;
use assistant_core::config::{Appearance, Config, ProviderProfile};
use assistant_core::llm::{ProviderKind, Reasoning};
use assistant_core::policy::{ConfirmMode, Risk};
use assistant_core::screen::PixelPolicy;
use assistant_core::speech::SpeechService;
use assistant_core::{AgentEvent, ToolRegistry};
use assistant_remote::protocol::PcMsg;
use assistant_tools::alarms::{Alarm, AlarmStore};
use eframe::egui::{self, Color32, RichText, ScrollArea, TextEdit, ViewportCommand};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::mpsc;

enum ToolStatus {
    Running,
    Ok(String),
    Failed(String),
    Denied,
}

enum Item {
    User(String),
    /// Typed on a paired phone.
    PhoneUser(String, String),
    Assistant(String),
    Tool {
        id: String,
        name: String,
        summary: String,
        risk: Risk,
        args: String,
        status: ToolStatus,
    },
    Error(String),
    Notice(String),
}

/// The "Pair a phone" window: QR code and link.
struct PairView {
    link: Result<String, String>,
    qr: Option<egui::TextureHandle>,
}

struct SettingsDraft {
    tab: settings::Tab,
    cfg: Config,
    key_input: String,
    voice_key: String,
    token_input: String,
    new_root: String,
    status: String,
}

pub struct App {
    /// `--background`: hide the window as soon as eframe shows it, until this
    /// deadline. eframe always shows the root window after its first paint,
    /// ignoring `with_visible(false)`.
    pub hide_until: Option<std::time::Instant>,
    /// Painted frames so far (eframe shows the window after the first one).
    painted: u32,
    /// The theme the window frame was last coloured for.
    dressed: Option<bool>,
    hides_sent: u8,
    cfg: Config,
    cmd: mpsc::UnboundedSender<Command>,
    events: std::sync::mpsc::Receiver<UiEvent>,
    items: Vec<Item>,
    input: String,
    busy: bool,
    /// The last assistant item is still being streamed.
    live: bool,
    tokens: (u64, u64),
    confirms: VecDeque<(ConfirmRequest, u64)>,
    remote: Arc<crate::remote::Remote>,
    updates: Arc<crate::updater::Updater>,
    pair: Option<PairView>,
    fired: VecDeque<Alarm>,
    /// When the alarm sound started, while it plays.
    ringing: Option<std::time::Instant>,
    alarms: Arc<AlarmStore>,
    registry: Arc<ToolRegistry>,
    settings: Option<SettingsDraft>,
    quitting: Arc<AtomicBool>,
    overlay: Overlay,
    voice: Voice,
    /// Test hook (WINASSIST_SUMMON_AFTER=<seconds>): summon the overlay once.
    summon_at: Option<std::time::Instant>,
    /// Window to use when the hotkey can't tell (mock backend on Linux).
    default_target: u64,
    hotkey_error: Option<String>,
    #[cfg(windows)]
    hotkeys: Option<crate::hotkey::Hotkeys>,
    #[cfg(windows)]
    _tray: Option<tray_icon::TrayIcon>,
}

impl App {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        cfg: Config,
        cmd: mpsc::UnboundedSender<Command>,
        events: std::sync::mpsc::Receiver<UiEvent>,
        alarms: Arc<AlarmStore>,
        registry: Arc<ToolRegistry>,
        quitting: Arc<AtomicBool>,
        remote: Arc<crate::remote::Remote>,
        updates: Arc<crate::updater::Updater>,
        default_target: u64,
        voice: Voice,
    ) -> Self {
        crate::theme::install(&cc.egui_ctx);
        crate::theme::apply(&cc.egui_ctx, cfg.appearance);
        crate::theme::watch_windows(&cc.egui_ctx);

        #[cfg(windows)]
        let tray = match crate::tray::create(cc.egui_ctx.clone(), quitting.clone()) {
            Ok(t) => Some(t),
            Err(e) => {
                tracing::error!("tray icon: {e}");
                None
            }
        };

        #[cfg(windows)]
        let (hotkeys, hotkey_error) = if cfg.overlay.enabled {
            match crate::hotkey::Hotkeys::new(
                cc.egui_ctx.clone(),
                &cfg.overlay.hotkey,
                &cfg.overlay.stop_hotkey,
                &cfg.voice.hotkey,
            ) {
                Ok(h) => {
                    let e = h.error.clone();
                    (Some(h), e)
                }
                Err(e) => (None, Some(e)),
            }
        } else {
            (None, None)
        };
        #[cfg(not(windows))]
        let hotkey_error: Option<String> = None;
        let summon_at = std::env::var("WINASSIST_SUMMON_AFTER")
            .ok()
            .and_then(|s| s.parse::<f64>().ok())
            .map(|secs| std::time::Instant::now() + std::time::Duration::from_secs_f64(secs));

        let has_key =
            secrets::get(cfg.provider.kind).is_some() || cfg.provider.kind == ProviderKind::Custom;
        let cfg_translate = cfg.overlay.translate_to.clone();
        let mut app = Self {
            hide_until: None,
            painted: 0,
            dressed: None,
            hides_sent: 0,
            cfg,
            cmd,
            events,
            items: vec![],
            input: String::new(),
            busy: false,
            live: false,
            tokens: (0, 0),
            confirms: VecDeque::new(),
            remote,
            updates,
            pair: None,
            fired: VecDeque::new(),
            ringing: None,
            alarms,
            registry,
            settings: None,
            quitting,
            overlay: Overlay::new(cfg_translate),
            voice,
            summon_at,
            default_target,
            hotkey_error,
            #[cfg(windows)]
            hotkeys,
            #[cfg(windows)]
            _tray: tray,
        };
        // An empty chat shows what to try; without a key, start in Settings.
        if !has_key {
            app.open_settings();
        }
        app
    }

    fn open_settings(&mut self) {
        self.open_settings_at(settings::Tab::default())
    }

    fn open_settings_at(&mut self, tab: settings::Tab) {
        self.settings = Some(SettingsDraft {
            tab,
            cfg: self.cfg.clone(),
            key_input: String::new(),
            voice_key: String::new(),
            token_input: String::new(),
            new_root: String::new(),
            status: String::new(),
        });
    }

    fn drain_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.events.try_recv() {
            match ev {
                UiEvent::Agent(e) => self.on_agent(e),
                UiEvent::Confirm { req, id, raise } => {
                    self.confirms.push_back((req, id));
                    if raise {
                        crate::tray_show(ctx);
                    }
                }
                UiEvent::OverlayConfirm(req, tx) => {
                    if self.overlay.wants_paint() {
                        self.overlay.push_confirm(req, tx);
                    } else {
                        let _ = tx.send(false);
                    }
                }
                UiEvent::Overlay(OverlayEvent::MovedToChat) => {}
                UiEvent::Overlay(OverlayEvent::NeedsAgent { text }) => {
                    self.overlay.run_as_agent(text, &self.cmd)
                }
                UiEvent::Voice(e) => {
                    if let Some((target, text)) = self.voice.on_event(e) {
                        self.spoken(target, text);
                    }
                }
                UiEvent::Overlay(e) => self.overlay.on_event(e),
                UiEvent::RemoteUser { text, device } => {
                    self.items.push(Item::PhoneUser(text, device));
                    self.busy = true;
                }
                UiEvent::ChatCleared => {
                    self.items.clear();
                    self.busy = false;
                }
                UiEvent::ConfigChanged { cfg, device } => {
                    self.items
                        .push(Item::Notice(format!("Settings changed from {device}.")));
                    if let Some(d) = self.settings.as_mut() {
                        d.cfg = (*cfg).clone();
                        d.status = format!("Changed from {device}.");
                    }
                    self.cfg = *cfg;
                }
                UiEvent::Refresh => {}
                UiEvent::AlarmFired(a) => {
                    if crate::notify::is_loud(&a) && crate::notify::start_ringing() {
                        self.ringing = Some(std::time::Instant::now());
                    }
                    crate::notify::alarm(&a, self.ringing.is_some());
                    self.fired.push_back(a);
                    crate::tray_show(ctx);
                }
            }
        }
        // Approvals answered on a phone (or cancelled) close here too.
        let approvals = &self.remote.hub.approvals;
        self.confirms.retain(|(_, id)| approvals.is_pending(*id));
        self.overlay.confirms.retain(|(_, tx)| !tx.is_closed());
    }

    fn on_agent(&mut self, e: AgentEvent) {
        // Token usage arrives between the streamed text and the final text.
        let was_live = self.live;
        if !matches!(e, AgentEvent::Usage(_)) {
            self.live = false;
        }
        match e {
            AgentEvent::Thinking => self.busy = true,
            AgentEvent::AssistantDelta(t) => {
                self.live = true;
                match self.items.last_mut() {
                    Some(Item::Assistant(s)) if was_live => s.push_str(&t),
                    _ => self.items.push(Item::Assistant(t)),
                }
            }
            AgentEvent::AssistantText(t) => match self.items.last_mut() {
                Some(Item::Assistant(s)) if was_live => *s = t,
                _ => self.items.push(Item::Assistant(t)),
            },
            AgentEvent::ToolStarted {
                id,
                name,
                summary,
                risk,
                args,
            } => self.items.push(Item::Tool {
                id,
                name,
                summary,
                risk,
                args: serde_json::to_string_pretty(&args).unwrap_or_default(),
                status: ToolStatus::Running,
            }),
            AgentEvent::ToolFinished { id, ok, output } => self.set_tool(
                &id,
                if ok {
                    ToolStatus::Ok(output)
                } else {
                    ToolStatus::Failed(output)
                },
            ),
            AgentEvent::ToolDenied { id } => self.set_tool(&id, ToolStatus::Denied),
            AgentEvent::Usage(u) => {
                self.tokens.0 += u.input_tokens;
                self.tokens.1 += u.output_tokens;
            }
            AgentEvent::Error(m) => self.items.push(Item::Error(m)),
            AgentEvent::TurnDone => {
                self.busy = false;
                for it in &mut self.items {
                    if let Item::Tool {
                        status: s @ ToolStatus::Running,
                        ..
                    } = it
                    {
                        *s = ToolStatus::Failed("cancelled".into());
                    }
                }
            }
        }
    }

    fn set_tool(&mut self, tool_id: &str, st: ToolStatus) {
        if let Some(Item::Tool { status, .. }) = self
            .items
            .iter_mut()
            .rev()
            .find(|i| matches!(i, Item::Tool { id, .. } if id == tool_id))
        {
            *status = st;
        }
    }

    /// Text from the microphone: send it, or leave it in the box to check.
    fn spoken(&mut self, target: Target, text: String) {
        let send = self.cfg.voice.auto_send;
        if target == Target::Overlay {
            return self.overlay.spoken(text, send, &self.cmd);
        }
        // Never send a half-typed message on the user's behalf.
        let fresh = self.input.trim().is_empty();
        if !fresh && !self.input.ends_with(char::is_whitespace) {
            self.input.push(' ');
        }
        self.input.push_str(&text);
        if send && fresh {
            self.send();
        }
    }

    /// Does the shortcut that opens the pop-up work?
    fn summons(&self) -> bool {
        #[cfg(windows)]
        return self.hotkeys.as_ref().is_some_and(|h| h.summons());
        #[cfg(not(windows))]
        self.cfg.overlay.enabled
    }

    fn voice_on(&self) -> bool {
        self.cfg.voice.service != SpeechService::Off
    }

    fn send(&mut self) {
        let text = self.input.trim().to_string();
        if text.is_empty() || self.busy {
            return;
        }
        self.items.push(Item::User(text.clone()));
        self.remote.hub.publish(PcMsg::User {
            text: text.clone(),
            from: "Desktop".into(),
        });
        self.input.clear();
        self.busy = true;
        let _ = self.cmd.send(Command::Send(text));
    }

    fn poll_hotkeys(&mut self) {
        if let Some(at) = self.summon_at
            && std::time::Instant::now() >= at
        {
            self.summon_at = None;
            #[cfg(windows)]
            let fg = {
                let h = assistant_screen::win::foreground::foreground_hwnd();
                if assistant_screen::win::foreground::is_own(h) {
                    0
                } else {
                    assistant_screen::win::foreground::raw(h)
                }
            };
            #[cfg(not(windows))]
            let fg = 0;
            let hwnd = if fg == 0 { self.default_target } else { fg };
            self.overlay.summon(
                hwnd,
                std::time::Instant::now(),
                &self.cmd,
                self.cfg.overlay.auto_attach_window,
            );
        }
        #[cfg(windows)]
        if let Some(h) = &self.hotkeys {
            for hit in h.poll() {
                match hit {
                    crate::hotkey::Hit::Summon { hwnd, at } => {
                        let own = assistant_screen::win::foreground::is_own(
                            assistant_screen::win::foreground::hwnd(hwnd),
                        );
                        let hwnd = if own { 0 } else { hwnd };
                        self.overlay.summon(
                            hwnd,
                            at,
                            &self.cmd,
                            self.cfg.overlay.auto_attach_window,
                        );
                    }
                    crate::hotkey::Hit::Voice { hwnd, at } => {
                        if self.cfg.voice.service == SpeechService::Off {
                            continue;
                        }
                        let own = assistant_screen::win::foreground::is_own(
                            assistant_screen::win::foreground::hwnd(hwnd),
                        );
                        if self.voice.is_active() {
                            // Second press: done talking.
                            self.voice.finish();
                        } else if self.overlay.wants_paint() {
                            self.voice.start(Target::Overlay);
                        } else if own {
                            self.voice.start(Target::Chat);
                        } else {
                            self.overlay.summon(
                                hwnd,
                                at,
                                &self.cmd,
                                self.cfg.overlay.auto_attach_window,
                            );
                            self.voice.start(Target::Overlay);
                        }
                    }
                    crate::hotkey::Hit::Stop => {
                        self.voice.cancel();
                        let _ = self.cmd.send(Command::OverlayStop);
                        let _ = self.cmd.send(Command::Stop);
                    }
                }
            }
        }
    }

    fn handle_close(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested())
            && self.cfg.close_to_tray
            && cfg!(windows)
            && !self.quitting.load(Ordering::SeqCst)
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
    }
}

impl eframe::App for App {
    /// Runs even while the window is hidden in the tray.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_events(ctx);
        self.handle_close(ctx);
        if let Some(until) = self.hide_until {
            if std::time::Instant::now() >= until {
                self.hide_until = None;
            } else if self.painted > 0 {
                // eframe has shown the window after the first paint: hide it
                // again (a few times, in case one raced the show).
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                self.hides_sent += 1;
                if self.hides_sent >= 3 {
                    self.hide_until = None;
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_millis(30));
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
            }
        }
        crate::theme::apply(ctx, self.cfg.appearance);
        self.poll_hotkeys();
        if let Some(at) = self.summon_at {
            // Nothing else wakes an idle app for the test hook.
            ctx.request_repaint_after(at.saturating_duration_since(std::time::Instant::now()));
        }
        self.overlay.logic(ctx);
        if self.voice.active_for(Target::Overlay) && !self.overlay.wants_paint() {
            self.voice.cancel();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.painted = self.painted.saturating_add(1);
        let ctx = ui.ctx().clone();
        let dark = ui.visuals().dark_mode;
        // The window exists once something has been painted.
        if self.painted > 1 && self.dressed != Some(dark) {
            crate::theme::dress_windows(dark);
            self.dressed = Some(dark);
        }
        crate::theme::paste_menu(&ctx);
        let bare = || egui::Frame::NONE;
        crate::theme::page(ui);
        if matches!(self.updates.state(), crate::updater::State::Ready(..)) {
            let mut quit = false;
            egui::Panel::top("update")
                .show_separator_line(false)
                .frame(bare())
                .show(ui, |ui| {
                    let mut error = None;
                    quit = crate::release_ui::update_bar(ui, &self.updates, self.busy, &mut error);
                    if let Some(e) = error {
                        self.items.push(Item::Error(e));
                    }
                });
            if quit {
                self.quitting.store(true, Ordering::SeqCst);
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
        if self.settings.is_some() {
            self.settings_screen(ui);
        } else {
            egui::Panel::top("top")
                .show_separator_line(false)
                .frame(bare())
                .show(ui, |ui| self.top_bar(ui));
            egui::Panel::bottom("composer")
                .show_separator_line(false)
                .frame(bare())
                .show(ui, |ui| self.composer(ui));
            egui::CentralPanel::default()
                .frame(bare())
                .show(ui, |ui| self.transcript(ui));
        }
        self.pair_window(&ctx);
        self.alarm_dialog(&ctx);
        self.confirm_dialog(&ctx);
        let voice = (self.cfg.voice.service != SpeechService::Off).then_some(&mut self.voice);
        if self.overlay.show(&ctx, &self.cmd, voice) {
            // "Open in chat": carry the overlay conversation over.
            self.items.clear();
            for (user, t) in self.overlay.transcript() {
                self.items.push(if user {
                    Item::User(t)
                } else {
                    Item::Assistant(t)
                });
            }
            self.overlay.close(&self.cmd, false);
            crate::tray_show(&ctx);
        }
    }
}
