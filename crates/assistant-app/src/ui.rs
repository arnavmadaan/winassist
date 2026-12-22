//! The chat window, settings panel, confirmation dialog and alarm pop-ups.

use crate::overlay::Overlay;
use crate::secrets;
use crate::voice::{Target, Voice};
use crate::worker::{Command, OverlayEvent, UiEvent};
use assistant_core::agent::ConfirmRequest;
use assistant_core::config::{Config, ProviderProfile};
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
        let mut style = (*cc.egui_ctx.global_style()).clone();
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        cc.egui_ctx.set_global_style(style);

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
        if has_key {
            app.items.push(Item::Notice(format!(
                "Hi! I can manage files, apps, alarms and scheduled tasks. Press {} in any app to bring me up over it. Using {} · {}.",
                app.cfg.overlay.hotkey,
                app.cfg.provider.kind.label(),
                app.cfg.provider.model
            )));
        } else {
            app.items.push(Item::Notice(
                "Welcome to WinAssist! Add an API key to get started (DeepSeek is the default)."
                    .into(),
            ));
            app.open_settings();
        }
        app
    }

    fn open_settings(&mut self) {
        self.settings = Some(SettingsDraft {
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

    // ------------------------------------------------------------ views

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("WinAssist");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Settings").clicked() {
                    self.open_settings();
                }
                if ui.button("New chat").clicked() {
                    let _ = self.cmd.send(Command::NewChat);
                    self.remote.hub.publish(PcMsg::ChatCleared);
                    self.items.clear();
                    self.busy = false;
                }
                let upcoming = self.alarms.list();
                if !upcoming.is_empty() {
                    ui.menu_button(format!("Alarms ({})", upcoming.len()), |ui| {
                        for a in upcoming {
                            ui.horizontal(|ui| {
                                ui.label(format!(
                                    "{}  {}  ({:?})",
                                    a.next.format("%a %d %b %H:%M"),
                                    a.label,
                                    a.repeat
                                ));
                                if ui.small_button("Cancel").clicked() {
                                    self.alarms.cancel(&a.id);
                                }
                            });
                        }
                    });
                }
                // Whatever space is left shows the model, truncated if needed.
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(&self.cfg.provider.model).weak()).truncate(),
                    )
                    .on_hover_text(format!(
                        "{} · {}\nTokens this session: {} in / {} out",
                        self.cfg.provider.kind.label(),
                        self.cfg.provider.model,
                        self.tokens.0,
                        self.tokens.1
                    ));
                });
            });
        });
    }

    fn transcript(&mut self, ui: &mut egui::Ui) {
        ScrollArea::vertical()
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for it in &self.items {
                    match it {
                        Item::User(t) => {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                                egui::Frame::new()
                                    .fill(Color32::from_rgb(37, 99, 235))
                                    .corner_radius(10.0)
                                    .inner_margin(8.0)
                                    .show(ui, |ui| {
                                        ui.set_max_width(ui.available_width() * 0.8);
                                        ui.label(RichText::new(t).color(Color32::WHITE));
                                    });
                            });
                        }
                        Item::PhoneUser(t, device) => {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                                egui::Frame::new()
                                    .fill(Color32::from_rgb(37, 99, 235))
                                    .corner_radius(10.0)
                                    .inner_margin(8.0)
                                    .show(ui, |ui| {
                                        ui.set_max_width(ui.available_width() * 0.8);
                                        ui.vertical(|ui| {
                                            ui.label(
                                                RichText::new(format!("📱 {device}"))
                                                    .small()
                                                    .color(Color32::from_gray(220)),
                                            );
                                            ui.label(RichText::new(t).color(Color32::WHITE));
                                        });
                                    });
                            });
                        }
                        Item::Assistant(t) => {
                            egui::Frame::new()
                                .fill(ui.visuals().faint_bg_color)
                                .corner_radius(10.0)
                                .inner_margin(8.0)
                                .show(ui, |ui| {
                                    ui.set_max_width(ui.available_width() * 0.9);
                                    ui.label(t);
                                });
                        }
                        Item::Tool {
                            name,
                            summary,
                            risk,
                            args,
                            status,
                            ..
                        } => {
                            let (icon, color) = match status {
                                ToolStatus::Running => ("…", Color32::GRAY),
                                ToolStatus::Ok(_) => ("OK", Color32::from_rgb(22, 163, 74)),
                                ToolStatus::Failed(_) => ("Failed", Color32::from_rgb(220, 38, 38)),
                                ToolStatus::Denied => ("Denied", Color32::from_rgb(217, 119, 6)),
                            };
                            let risk_tag = match risk {
                                Risk::Safe => "",
                                Risk::Normal => " · change",
                                Risk::Dangerous => " · risky",
                            };
                            egui::CollapsingHeader::new(
                                RichText::new(format!("[{icon}] {summary}")).color(color),
                            )
                            .id_salt(ui.next_auto_id())
                            .show(ui, |ui| {
                                ui.label(RichText::new(format!("{name}{risk_tag}")).small().weak());
                                ui.label(RichText::new(args).monospace().small());
                                match status {
                                    ToolStatus::Ok(o) | ToolStatus::Failed(o) => {
                                        let shown: String = o.chars().take(3000).collect();
                                        ui.label(RichText::new(shown).monospace().small());
                                    }
                                    ToolStatus::Denied => {
                                        ui.label("You denied this action.");
                                    }
                                    ToolStatus::Running => {}
                                }
                            });
                        }
                        Item::Error(e) => {
                            ui.colored_label(Color32::from_rgb(220, 38, 38), format!("Error: {e}"));
                        }
                        Item::Notice(n) => {
                            ui.label(RichText::new(n).italics().weak());
                        }
                    }
                }
                if self.busy {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Working…").weak());
                    });
                }
            });
    }

    fn composer(&mut self, ui: &mut egui::Ui) {
        let mic = self.voice_on();
        if mic {
            self.voice.status(ui, Target::Chat);
            if self.voice.active_for(Target::Chat) && ui.input(|i| i.key_pressed(egui::Key::Escape))
            {
                self.voice.cancel();
            }
        }
        ui.horizontal(|ui| {
            let w = ui.available_width() - if mic { 124.0 } else { 80.0 };
            let edit = ui.add_sized(
                [w, 36.0],
                TextEdit::multiline(&mut self.input)
                    .hint_text("Ask WinAssist… (Enter to send, Shift+Enter for a new line)")
                    .desired_rows(1)
                    // Plain Enter sends, so it must not add a line first.
                    .return_key(egui::KeyboardShortcut::new(
                        egui::Modifiers::SHIFT,
                        egui::Key::Enter,
                    )),
            );
            // Keep the cursor in the composer so you can just start typing.
            let idle = self.settings.is_none() && self.confirms.is_empty() && self.fired.is_empty();
            if idle && !edit.has_focus() && ui.memory(|m| m.focused().is_none()) {
                edit.request_focus();
            }
            let enter = edit.has_focus()
                && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
            if mic {
                self.voice.button(ui, Target::Chat, egui::vec2(36.0, 36.0));
            }
            if self.busy {
                if ui
                    .add_sized([70.0, 36.0], egui::Button::new("Stop"))
                    .clicked()
                {
                    let _ = self.cmd.send(Command::Stop);
                }
            } else if ui
                .add_sized([70.0, 36.0], egui::Button::new("Send"))
                .clicked()
                || enter
            {
                self.send();
                edit.request_focus();
            }
        });
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some((req, _)) = self.confirms.front() else {
            return;
        };
        let mut decision = None;
        egui::Modal::new(egui::Id::unique("winassist-confirm")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.heading(if req.risk == Risk::Dangerous {
                "Approve this risky action?"
            } else {
                "Approve this action?"
            });
            ui.label(RichText::new(&req.summary).strong());
            egui::CollapsingHeader::new("Details").show(ui, |ui| {
                ui.label(
                    RichText::new(format!("tool: {}", req.tool))
                        .monospace()
                        .small(),
                );
                ui.label(
                    RichText::new(serde_json::to_string_pretty(&req.args).unwrap_or_default())
                        .monospace()
                        .small(),
                );
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(RichText::new("Allow").strong()).clicked() {
                    decision = Some(true);
                }
                if ui.button("Deny").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    decision = Some(false);
                }
            });
        });
        if let Some(d) = decision
            && let Some((_, id)) = self.confirms.pop_front()
            && let Some(r) = self.remote.hub.approvals.resolve(id, d, "Desktop")
        {
            self.remote.hub.publish(r);
        }
    }

    fn alarm_dialog(&mut self, ctx: &egui::Context) {
        if let Some(since) = self.ringing {
            // Rings until dismissed, for at most five minutes.
            const LIMIT: std::time::Duration = std::time::Duration::from_secs(300);
            let left = LIMIT.saturating_sub(since.elapsed());
            if left.is_zero() || !self.fired.iter().any(crate::notify::is_loud) {
                crate::notify::stop_ringing();
                self.ringing = None;
            } else {
                ctx.request_repaint_after(left);
            }
        }
        let Some(a) = self.fired.front().cloned() else {
            return;
        };
        let mut done = false;
        egui::Modal::new(egui::Id::unique("winassist-alarm")).show(ctx, |ui| {
            ui.set_width(360.0);
            ui.heading(if a.missed { "Missed alarm" } else { "Alarm" });
            ui.label(RichText::new(&a.label).size(20.0));
            ui.label(RichText::new(a.next.format("%a %d %b %H:%M").to_string()).weak());
            ui.horizontal(|ui| {
                if ui.button("Dismiss").clicked() {
                    done = true;
                }
                if ui.button("Snooze 10 min").clicked() {
                    self.alarms.snooze(&a, 10);
                    done = true;
                }
            });
        });
        if done {
            self.fired.pop_front();
            ctx.request_repaint();
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let Some(d) = self.settings.as_mut() else {
            return;
        };
        let mut open = true;
        let mut save = false;
        let mut pair_clicked = false;
        egui::Window::new("Settings").open(&mut open).collapsible(false).resizable(true).default_width(440.0).max_width(ctx.content_rect().width() - 24.0).constrain(true).vscroll(true).default_height(ctx.content_rect().height() - 60.0).max_height(ctx.content_rect().height() - 60.0).show(ctx, |ui| {
            ui.heading("Model provider");
            let before = d.cfg.provider.kind;
            egui::ComboBox::from_label("Provider").selected_text(d.cfg.provider.kind.label()).show_ui(ui, |ui| {
                for k in ProviderKind::ALL {
                    ui.selectable_value(&mut d.cfg.provider.kind, k, k.label());
                }
            });
            if d.cfg.provider.kind != before {
                let r = d.cfg.provider.reasoning;
                d.cfg.provider = ProviderProfile { reasoning: r, ..ProviderProfile::defaults(d.cfg.provider.kind) };
                d.key_input.clear();
            }
            let kind = d.cfg.provider.kind;
            ui.horizontal(|ui| {
                ui.label("Model");
                ui.text_edit_singleline(&mut d.cfg.provider.model);
            });
            ui.horizontal_wrapped(|ui| {
                for m in kind.suggested_models() {
                    if ui.small_button(*m).clicked() {
                        d.cfg.provider.model = m.to_string();
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label("Base URL");
                ui.text_edit_singleline(&mut d.cfg.provider.base_url);
            });
            ui.horizontal(|ui| {
                ui.label("Reasoning");
                ui.selectable_value(&mut d.cfg.provider.reasoning, Reasoning::Off, "Off (fastest)");
                ui.selectable_value(&mut d.cfg.provider.reasoning, Reasoning::Low, "Low");
                ui.selectable_value(&mut d.cfg.provider.reasoning, Reasoning::High, "High");
            });

            ui.separator();
            ui.heading("API key");
            let stored = secrets::get(kind);
            ui.label(match &stored {
                Some(k) => format!("Saved in Windows Credential Manager: {}", secrets::mask(k)),
                None => "No key saved for this provider.".into(),
            });
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(&mut d.key_input).password(true).hint_text("Paste a new key").desired_width(280.0));
                if ui.button("Save key").clicked() && !d.key_input.trim().is_empty() {
                    d.status = match secrets::set(kind, &d.key_input) {
                        Ok(()) => "Key saved.".into(),
                        Err(e) => format!("Could not save key: {e}"),
                    };
                    d.key_input.clear();
                }
                if stored.is_some() && ui.button("Remove").clicked() {
                    d.status = match secrets::delete(kind) {
                        Ok(()) => "Key removed.".into(),
                        Err(e) => format!("{e}"),
                    };
                }
            });
            if kind == ProviderKind::DeepSeek {
                ui.hyperlink_to("Get a DeepSeek API key", "https://platform.deepseek.com/api_keys");
            }

            ui.separator();
            ui.heading("Voice");
            ui.horizontal(|ui| {
                egui::ComboBox::from_label("Speech recognition").selected_text(d.cfg.voice.service.label()).show_ui(ui, |ui| {
                    for s in SpeechService::ALL {
                        if ui.selectable_value(&mut d.cfg.voice.service, s, s.label()).clicked() {
                            // An address or model typed for another service doesn't carry over.
                            d.cfg.voice.base_url.clear();
                            d.cfg.voice.model.clear();
                            d.voice_key.clear();
                        }
                    }
                });
            });
            let service = d.cfg.voice.service;
            if service != SpeechService::Off {
                match d.cfg.voice.resolve(d.cfg.provider.kind, secrets::get_speech) {
                    Ok(t) => ui.label(RichText::new(format!("Ready: recordings go to {}.", t.service.label())).weak()),
                    Err(e) => ui.colored_label(Color32::from_rgb(217, 119, 6), e),
                };
                if service == SpeechService::Custom {
                    ui.horizontal(|ui| {
                        ui.label("Address");
                        ui.add(TextEdit::singleline(&mut d.cfg.voice.base_url).hint_text("http://localhost:8000/v1").desired_width(240.0));
                    });
                }
                if matches!(service, SpeechService::OpenAi | SpeechService::Groq | SpeechService::Custom) {
                    ui.horizontal(|ui| {
                        ui.label("Speech model");
                        ui.add(TextEdit::singleline(&mut d.cfg.voice.model).hint_text(service.default_model()).desired_width(200.0));
                    });
                }
                if service != SpeechService::Auto {
                    ui.horizontal(|ui| {
                        ui.add(TextEdit::singleline(&mut d.voice_key).password(true).hint_text(format!("{} key", service.label())).desired_width(240.0));
                        if ui.button("Save speech key").clicked() && !d.voice_key.trim().is_empty() {
                            d.status = match secrets::set_speech(service, &d.voice_key) {
                                Ok(()) => "Key saved.".into(),
                                Err(e) => format!("Could not save key: {e}"),
                            };
                            d.voice_key.clear();
                        }
                    });
                }
                ui.checkbox(&mut d.cfg.voice.auto_send, "Send as soon as I stop talking (off: let me check the text first)");
                ui.horizontal(|ui| {
                    ui.label("Talk hotkey");
                    ui.add(TextEdit::singleline(&mut d.cfg.voice.hotkey).desired_width(140.0));
                    ui.label(RichText::new("works in any app; empty = none").weak());
                });
            }

            ui.separator();
            ui.heading("Safety");
            ui.radio_value(&mut d.cfg.policy.confirm, ConfirmMode::DangerousOnly, "Ask before risky actions (delete, overwrite, end process, run scripts, scheduled tasks)");
            ui.radio_value(&mut d.cfg.policy.confirm, ConfirmMode::AllChanges, "Ask before every change");
            egui::CollapsingHeader::new("Enabled tools").show(ui, |ui| {
                for name in self.registry.names() {
                    let mut on = d.cfg.policy.is_enabled(name);
                    if ui.checkbox(&mut on, name).changed() {
                        d.cfg.policy.disabled_tools.retain(|t| t != name);
                        if !on {
                            d.cfg.policy.disabled_tools.push(name.to_string());
                        }
                    }
                }
            });

            ui.separator();
            ui.heading("Allowed folders");
            ui.label(RichText::new("File tools can only read and change things inside these folders.").weak());
            let mut remove = None;
            for (i, r) in d.cfg.allowed_roots.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.monospace(r.display().to_string());
                    if ui.small_button("Remove").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                d.cfg.allowed_roots.remove(i);
            }
            ui.horizontal(|ui| {
                ui.text_edit_singleline(&mut d.new_root);
                if ui.button("Add folder").clicked() {
                    let p = PathBuf::from(d.new_root.trim());
                    if p.is_dir() {
                        d.cfg.allowed_roots.push(p);
                        d.new_root.clear();
                    } else {
                        d.status = "That folder does not exist.".into();
                    }
                }
            });

            ui.separator();
            ui.heading("Phone");
            ui.checkbox(&mut d.cfg.remote.enabled, "Let my phone reach WinAssist (chat, approvals, screen)");
            ui.add_enabled_ui(d.cfg.remote.enabled, |ui| {
                crate::release_ui::phone_address(ui, &mut d.cfg.remote, &mut d.token_input);
                ui.checkbox(&mut d.cfg.remote.allow_control, "Allow paired phones to control this PC (mouse, keyboard and apps)");
                ui.checkbox(&mut d.cfg.remote.confirm_all_from_phone, "Ask before every change requested from a phone");
                ui.horizontal(|ui| {
                    ui.label("Port");
                    ui.add(egui::DragValue::new(&mut d.cfg.remote.port).range(1024..=65535));
                });
            });
            let state = self.remote.state();
            crate::release_ui::phone_status(ui, &state, self.remote.phones_connected());
            if ui.add_enabled(state.url().is_some(), egui::Button::new("Pair a phone…")).clicked() {
                pair_clicked = true;
            }
            for dev in self.remote.devices() {
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "📱 {}  ·  paired {}{}",
                        dev.name,
                        dev.paired_at.with_timezone(&chrono::Local).format("%d %b"),
                        dev.last_seen.map(|t| format!(", last seen {}", t.with_timezone(&chrono::Local).format("%d %b %H:%M"))).unwrap_or_default()
                    ));
                    if ui.small_button("Remove").clicked() {
                        self.remote.revoke(&dev.id);
                    }
                });
            }

            ui.separator();
            ui.heading("On-screen assistant");
            ui.checkbox(&mut d.cfg.overlay.enabled, "Enable the hotkey overlay");
            ui.horizontal(|ui| {
                ui.label("Hotkey");
                ui.add(TextEdit::singleline(&mut d.cfg.overlay.hotkey).desired_width(140.0));
                ui.label("Stop");
                ui.add(TextEdit::singleline(&mut d.cfg.overlay.stop_hotkey).desired_width(140.0));
            });
            if let Some(e) = &self.hotkey_error {
                ui.colored_label(Color32::from_rgb(220, 38, 38), format!("Hotkey problem: {e}"));
            }
            ui.checkbox(&mut d.cfg.overlay.auto_attach_selection, "Read the selected text when summoned");
            ui.checkbox(&mut d.cfg.overlay.clipboard_fallback, "If needed, copy the selection with Ctrl+C (clipboard is restored)");
            ui.checkbox(&mut d.cfg.overlay.auto_attach_window, "Attach an outline of the whole window when summoned");
            ui.checkbox(&mut d.cfg.overlay.allow_screenshots, "Allow screenshots (asks once per session)");
            ui.checkbox(&mut d.cfg.overlay.screen_tools_in_chat, "Screen control in the main chat too");
            ui.checkbox(&mut d.cfg.overlay.think_harder, "Think harder for screen tasks (slower)");
            ui.horizontal(|ui| {
                ui.label("Raw mouse/keyboard");
                ui.selectable_value(&mut d.cfg.overlay.pixel_actions, PixelPolicy::AskEach, "Ask every time");
                ui.selectable_value(&mut d.cfg.overlay.pixel_actions, PixelPolicy::AskOnce, "Ask once per task");
                ui.selectable_value(&mut d.cfg.overlay.pixel_actions, PixelPolicy::Off, "Off");
            });
            ui.label("Never read or control these apps (one .exe per line, * allowed):");
            let mut blocked = d.cfg.overlay.blocked_apps.join("\n");
            if ui.add(TextEdit::multiline(&mut blocked).desired_rows(3).desired_width(f32::INFINITY)).changed() {
                d.cfg.overlay.blocked_apps = blocked.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
            }

            ui.separator();
            ui.checkbox(&mut d.cfg.close_to_tray, "Keep running in the tray when the window is closed");
            if cfg!(windows) {
                ui.checkbox(&mut d.cfg.start_at_login, "Start WinAssist when I sign in (quietly, in the tray)");
            }
            ui.separator();
            crate::release_ui::updates(ui, &self.updates, &mut d.cfg.updates);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(RichText::new("Save settings").strong()).clicked() {
                    save = true;
                }
                ui.label(&d.status);
            });
        });
        if save
            && let Err(e) =
                crate::release_ui::save_phone_address(&mut d.cfg.remote, &mut d.token_input)
        {
            d.status = e;
            save = false;
        }
        if save {
            self.updates.set_automatic(d.cfg.updates.automatic);
            if d.cfg.start_at_login != crate::autostart::is_enabled()
                && let Err(e) = crate::autostart::set(d.cfg.start_at_login)
            {
                d.cfg.start_at_login = crate::autostart::is_enabled();
                d.status = format!("Could not change start at login: {e}");
            }
            // A pasted key counts even without pressing "Save key" first.
            let mut key_error = None;
            if !d.key_input.trim().is_empty() {
                key_error = secrets::set(d.cfg.provider.kind, &d.key_input).err();
                d.key_input.clear();
            }
            if !d.voice_key.trim().is_empty() {
                key_error = secrets::set_speech(d.cfg.voice.service, &d.voice_key)
                    .err()
                    .or(key_error);
                d.voice_key.clear();
            }
            let cfg = d.cfg.clone();
            match cfg.save() {
                Ok(()) if key_error.is_some() => {
                    d.status = format!("Could not save key: {}", key_error.unwrap())
                }
                Ok(()) => d.status = "Settings saved.".into(),
                Err(e) => d.status = format!("Could not save: {e}"),
            }
            self.remote.apply(&cfg.remote, &cfg.provider.model);
            self.remote.set_config(&cfg, Some("PC"));
            #[cfg(windows)]
            if self.cfg.overlay.hotkey != cfg.overlay.hotkey
                || self.cfg.overlay.stop_hotkey != cfg.overlay.stop_hotkey
                || self.cfg.overlay.enabled != cfg.overlay.enabled
                || self.cfg.voice.hotkey != cfg.voice.hotkey
            {
                if !cfg.overlay.enabled {
                    self.hotkeys = None;
                    self.hotkey_error = None;
                } else if let Some(h) = self.hotkeys.as_mut() {
                    h.set(
                        &cfg.overlay.hotkey,
                        &cfg.overlay.stop_hotkey,
                        &cfg.voice.hotkey,
                    );
                    self.hotkey_error = h.error.clone();
                } else {
                    match crate::hotkey::Hotkeys::new(
                        ctx.clone(),
                        &cfg.overlay.hotkey,
                        &cfg.overlay.stop_hotkey,
                        &cfg.voice.hotkey,
                    ) {
                        Ok(h) => {
                            self.hotkey_error = h.error.clone();
                            self.hotkeys = Some(h);
                        }
                        Err(e) => self.hotkey_error = Some(e),
                    }
                }
            }
            self.cfg = cfg.clone();
            let _ = self.cmd.send(Command::UpdateConfig(Box::new(cfg)));
        }
        if pair_clicked {
            let link = self.remote.pair_link();
            let qr = link
                .as_ref()
                .ok()
                .and_then(|l| assistant_remote::server::qr_rgba(l, 6))
                .map(|(rgba, n)| {
                    ctx.load_texture(
                        "pair-qr",
                        egui::ColorImage::from_rgba_unmultiplied([n, n], &rgba),
                        egui::TextureOptions::NEAREST,
                    )
                });
            self.pair = Some(PairView { link, qr });
        }
        if !open {
            self.settings = None;
        }
    }

    fn pair_window(&mut self, ctx: &egui::Context) {
        let Some(p) = &self.pair else {
            return;
        };
        let mut open = true;
        let used = !self.remote.pairing_open();
        let mut allow = self.cfg.remote.allow_control;
        let mut toggled = false;
        egui::Window::new("Pair a phone").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
            match &p.link {
                Err(e) => {
                    ui.label(e);
                }
                Ok(link) if !used => {
                    ui.label("Scan with your phone's camera, then open the link. The code works once and expires in 5 minutes.");
                    if let Some(t) = &p.qr {
                        ui.add(egui::Image::new(t).fit_to_exact_size(egui::vec2(260.0, 260.0)));
                    }
                    if ui
                        .checkbox(&mut allow, "Let my phones control this PC: mouse, keyboard and apps")
                        .changed()
                    {
                        toggled = true;
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Copy link").clicked() {
                            ui.ctx().copy_text(link.clone());
                        }
                        ui.label(RichText::new("Only share it with your own phone.").weak().small());
                    });
                }
                Ok(_) => {
                    ui.label(RichText::new("Done: the code was used or has expired.").strong());
                    ui.label("Paired phones are listed in Settings › Phone, where you can remove them.");
                }
            }
        });
        if toggled {
            self.cfg.remote.allow_control = allow;
            if let Some(d) = self.settings.as_mut() {
                d.cfg.remote.allow_control = allow;
            }
            if let Err(e) = self.cfg.save() {
                self.items
                    .push(Item::Error(format!("Could not save settings: {e}")));
            }
            self.remote
                .apply(&self.cfg.remote, &self.cfg.provider.model);
            self.remote.set_config(&self.cfg, Some("PC"));
            let _ = self
                .cmd
                .send(Command::UpdateConfig(Box::new(self.cfg.clone())));
        }
        if !open {
            self.pair = None;
        }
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
        egui::Panel::top("top").show(ui, |ui| self.top_bar(ui));
        if matches!(self.updates.state(), crate::updater::State::Ready(..)) {
            let mut quit = false;
            egui::Panel::top("update").show(ui, |ui| {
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
        egui::Panel::bottom("composer").show(ui, |ui| {
            ui.add_space(4.0);
            self.composer(ui);
            ui.add_space(4.0);
        });
        egui::CentralPanel::default().show(ui, |ui| self.transcript(ui));
        self.settings_window(&ctx);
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
