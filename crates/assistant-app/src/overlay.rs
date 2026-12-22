//! The on-screen overlay ("Sky"): a small always-on-top window summoned by the
//! hotkey over whatever app you're in. Shows context chips, a prompt, quick
//! actions for the selection, results with Replace/Undo/Copy, tool cards and
//! approvals for agent tasks.
//!
//! It is an egui *immediate* viewport owned by the root app (so it shares the
//! app's state directly). While the main window is hidden in the tray the root
//! ui still runs, because eframe keeps painting a root whose child viewport is
//! visible; the first frame is requested with `RequestPaintWhileHidden`.

use crate::voice::{Target, Voice};
use crate::worker::{Command, OverlayEvent};
use assistant_core::AgentEvent;
use assistant_core::agent::ConfirmRequest;
use assistant_core::policy::Risk;
use assistant_core::screen::ContextBundle;
use assistant_screen::prompt::Chips;
use assistant_screen::quick::QuickAction;
use eframe::egui::{
    self, Color32, RichText, ScrollArea, TextEdit, ViewportBuilder, ViewportCommand, ViewportId,
};
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};

const WIDTH: f32 = 560.0;
const HEIGHT: f32 = 460.0;
/// Open the overlay at the latest this long after the hotkey, even if the
/// context isn't back yet.
const OPEN_DEADLINE: Duration = Duration::from_millis(600);

enum Status {
    Running,
    Ok,
    Failed(String),
    Denied,
}

enum OItem {
    User(String),
    Assistant(String),
    Tool {
        id: String,
        summary: String,
        risk: Risk,
        status: Status,
    },
    Error(String),
    Notice(String),
}

struct QuickRes {
    label: String,
    text: String,
    replace: bool,
}

pub struct Overlay {
    /// The viewport exists (shown).
    pub open: bool,
    /// Hotkey pressed, waiting for context (or the deadline) before showing.
    pending: Option<Instant>,
    summon_id: u64,
    summoned_at: Instant,
    pub target_hwnd: u64,
    bundle: Option<ContextBundle>,
    error: Option<String>,
    chips: Chips,
    input: String,
    agent: bool,
    items: Vec<OItem>,
    busy: bool,
    /// The last assistant item is still being streamed.
    live: bool,
    result: Option<QuickRes>,
    replaced: bool,
    pub confirms: VecDeque<(ConfirmRequest, oneshot::Sender<bool>)>,
    /// A prompt was sent and its turn hasn't ended. Agent events and approval
    /// requests that arrive after a stop (the aborted task can still emit one)
    /// are dropped.
    turn_open: bool,
    /// "Allow for this task": approve the rest of this turn's Normal-risk
    /// actions without asking. Never covers Dangerous actions or screenshots.
    allow_task: bool,
    pos: Option<egui::Pos2>,
    had_focus: bool,
    frames: u32,
    translate_to: String,
}

impl Overlay {
    pub fn new(translate_to: String) -> Self {
        Self {
            open: false,
            pending: None,
            summon_id: 0,
            summoned_at: Instant::now(),
            target_hwnd: 0,
            bundle: None,
            error: None,
            chips: Chips::default(),
            input: String::new(),
            agent: false,
            items: vec![],
            busy: false,
            live: false,
            result: None,
            replaced: false,
            confirms: VecDeque::new(),
            turn_open: false,
            allow_task: false,
            pos: None,
            had_focus: false,
            frames: 0,
            translate_to,
        }
    }

    pub fn wants_paint(&self) -> bool {
        self.open || self.pending.is_some()
    }

    /// Hotkey pressed over `hwnd` (captured before anything of ours was shown).
    pub fn summon(
        &mut self,
        hwnd: u64,
        at: Instant,
        cmd: &mpsc::UnboundedSender<Command>,
        attach_window: bool,
    ) {
        if self.open {
            // Second press while open: close (toggle).
            self.close(cmd, true);
            return;
        }
        // Over one of our own windows (hwnd 0 / ours): reuse the last target.
        let hwnd = if hwnd == 0 { self.target_hwnd } else { hwnd };
        self.summon_id += 1;
        self.summoned_at = at;
        self.target_hwnd = hwnd;
        self.pending = Some(at);
        self.bundle = None;
        self.error = None;
        self.chips = Chips {
            window: attach_window,
            ..Chips::default()
        };
        self.input.clear();
        self.agent = false;
        self.items.clear();
        self.busy = false;
        self.turn_open = false;
        self.allow_task = false;
        self.result = None;
        self.replaced = false;
        self.pos = None;
        self.had_focus = false;
        self.frames = 0;
        let _ = cmd.send(Command::OverlaySummon {
            hwnd,
            summon_id: self.summon_id,
        });
    }

    pub fn close(&mut self, cmd: &mpsc::UnboundedSender<Command>, refocus: bool) {
        self.open = false;
        self.pending = None;
        self.busy = false;
        self.turn_open = false;
        self.allow_task = false;
        for (_, tx) in self.confirms.drain(..) {
            let _ = tx.send(false);
        }
        let _ = cmd.send(Command::OverlayClose { refocus });
    }

    /// Show the window now (context arrived or deadline passed).
    fn reveal(&mut self, ppp: f32) {
        self.pending = None;
        self.open = true;
        self.pos = self.position(ppp);
    }

    /// Below the caret/selection, else near the mouse; clamped to the monitor
    /// work area. Returned in points.
    fn position(&self, ppp: f32) -> Option<egui::Pos2> {
        #[cfg(windows)]
        {
            use assistant_screen::win::foreground::{cursor_pos, work_area_at};
            let anchor: Option<assistant_core::screen::Rect> = self
                .bundle
                .as_ref()
                .and_then(|b| {
                    b.selection
                        .as_ref()
                        .and_then(|s| s.caret_rect)
                        .or(b.focused.as_ref().map(|f| f.rect))
                })
                .filter(|r| !r.is_empty() && r.h < 300);
            let (x, y) = match anchor {
                Some(r) => (r.x, r.bottom() + 8),
                None => {
                    let (cx, cy) = cursor_pos();
                    (cx - (WIDTH * ppp / 2.0) as i32, cy + 16)
                }
            };
            let wa = work_area_at(x.max(0), y.max(0));
            let (w, h) = ((WIDTH * ppp) as i32, (HEIGHT * ppp) as i32);
            let mut px = x.clamp(wa.x, (wa.right() - w).max(wa.x));
            let mut py = y;
            if py + h > wa.bottom() {
                // Not enough room below: go above the anchor.
                py = anchor.map(|r| r.y - h - 8).unwrap_or(wa.bottom() - h);
            }
            py = py.clamp(wa.y, (wa.bottom() - h).max(wa.y));
            px = px.max(wa.x);
            Some(egui::pos2(px as f32 / ppp, py as f32 / ppp))
        }
        #[cfg(not(windows))]
        {
            let _ = ppp;
            None
        }
    }

    pub fn on_event(&mut self, e: OverlayEvent) {
        match e {
            OverlayEvent::Context { summon_id, bundle } => {
                if summon_id != self.summon_id {
                    return;
                }
                self.bundle = Some(*bundle);
                if self.pending.is_some() {
                    self.pending = Some(Instant::now() - OPEN_DEADLINE); // reveal next frame
                }
            }
            OverlayEvent::ContextFailed {
                summon_id,
                error,
                window,
            } => {
                if summon_id != self.summon_id {
                    return;
                }
                self.error = Some(error);
                if let Some(w) = window {
                    self.bundle = Some(ContextBundle::new(w));
                }
                if self.pending.is_some() {
                    self.pending = Some(Instant::now() - OPEN_DEADLINE);
                }
            }
            OverlayEvent::Agent(a) => self.on_agent(a),
            OverlayEvent::Quick {
                text,
                replace,
                label,
            } => {
                self.busy = false;
                self.turn_open = false;
                self.allow_task = false;
                self.result = Some(QuickRes {
                    label,
                    text,
                    replace,
                });
            }
            OverlayEvent::QuickFailed(m) => {
                self.busy = false;
                self.turn_open = false;
                self.allow_task = false;
                self.items.push(OItem::Error(m));
            }
            OverlayEvent::Replaced { verified, note } => {
                self.replaced = true;
                self.items.push(OItem::Notice(if verified {
                    "Replaced in the app.".into()
                } else {
                    note.unwrap_or_else(|| "Pasted into the app.".into())
                }));
            }
            // Handled by the app, which can send commands.
            OverlayEvent::NeedsAgent { .. } => {}
            OverlayEvent::Notice(n) => self.items.push(OItem::Notice(n)),
            OverlayEvent::MovedToChat => {}
        }
    }

    /// An approval request from the overlay's agent.
    pub fn push_confirm(&mut self, req: ConfirmRequest, tx: oneshot::Sender<bool>) {
        if self.turn_open && self.allow_task && covered_by_task_allow(&req) {
            let _ = tx.send(true);
        } else if self.turn_open {
            self.confirms.push_back((req, tx));
        } else {
            let _ = tx.send(false);
        }
    }

    fn on_agent(&mut self, e: AgentEvent) {
        if !self.turn_open {
            return;
        }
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
                    Some(OItem::Assistant(s)) if was_live => s.push_str(&t),
                    _ => self.items.push(OItem::Assistant(t)),
                }
            }
            AgentEvent::AssistantText(t) => match self.items.last_mut() {
                Some(OItem::Assistant(s)) if was_live => *s = t,
                _ => self.items.push(OItem::Assistant(t)),
            },
            AgentEvent::ToolStarted {
                id, summary, risk, ..
            } => self.items.push(OItem::Tool {
                id,
                summary,
                risk,
                status: Status::Running,
            }),
            AgentEvent::ToolFinished { id, ok, output } => self.set_tool(
                &id,
                if ok {
                    Status::Ok
                } else {
                    Status::Failed(output)
                },
            ),
            AgentEvent::ToolDenied { id } => self.set_tool(&id, Status::Denied),
            AgentEvent::Usage(_) => {}
            AgentEvent::Error(m) => self.items.push(OItem::Error(m)),
            AgentEvent::TurnDone => {
                self.busy = false;
                self.turn_open = false;
                self.allow_task = false;
                // A finished or stopped turn can't use an approval any more.
                for (_, tx) in self.confirms.drain(..) {
                    let _ = tx.send(false);
                }
                for it in &mut self.items {
                    if let OItem::Tool {
                        status: s @ Status::Running,
                        ..
                    } = it
                    {
                        *s = Status::Failed("cancelled".into());
                    }
                }
            }
        }
    }

    fn set_tool(&mut self, tool_id: &str, st: Status) {
        if let Some(OItem::Tool { status, .. }) = self
            .items
            .iter_mut()
            .rev()
            .find(|i| matches!(i, OItem::Tool { id, .. } if id == tool_id))
        {
            *status = st;
        }
    }

    fn viewport_id() -> ViewportId {
        ViewportId::from_hash_of("winassist-overlay")
    }

    /// Call from `App::logic` every frame.
    pub fn logic(&mut self, ctx: &egui::Context) {
        if let Some(since) = self.pending {
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::RequestPaintWhileHidden);
            let wait = OPEN_DEADLINE.saturating_sub(since.elapsed());
            ctx.request_repaint_after(wait.max(Duration::from_millis(10)));
        }
        if self.open && self.frames < 3 {
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint();
        }
    }

    /// Call from `App::ui` every frame. Returns true if "Open in chat" was clicked.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        cmd: &mpsc::UnboundedSender<Command>,
        mut voice: Option<&mut Voice>,
    ) -> bool {
        if let Some(since) = self.pending
            && since.elapsed() >= OPEN_DEADLINE
        {
            self.reveal(ctx.pixels_per_point());
        }
        if !self.open {
            return false;
        }
        let mut builder = ViewportBuilder::default()
            .with_title("WinAssist")
            .with_decorations(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_resizable(false)
            .with_active(true)
            .with_inner_size([WIDTH, HEIGHT]);
        if let Some(p) = self.pos {
            builder = builder.with_position(p);
        }
        let mut to_chat = false;
        ctx.show_viewport_immediate(Self::viewport_id(), builder, |ui, _class| {
            to_chat = self.ui(ui, cmd, voice.as_deref_mut());
        });
        to_chat
    }

    /// `voice` is `None` when voice input is off.
    fn ui(
        &mut self,
        ui: &mut egui::Ui,
        cmd: &mpsc::UnboundedSender<Command>,
        mut voice: Option<&mut Voice>,
    ) -> bool {
        let listening = voice
            .as_ref()
            .is_some_and(|v| v.active_for(Target::Overlay));
        self.frames += 1;
        if self.frames == 1 {
            ui.ctx().send_viewport_cmd(ViewportCommand::Focus);
            tracing::info!(
                ms = self.summoned_at.elapsed().as_millis() as u64,
                "sky.summon (hotkey → overlay drawn)"
            );
        }
        // Close: window close, Esc, or click elsewhere (unless busy/approval).
        let (close_req, esc, focused) = ui.input(|i| {
            (
                i.viewport().close_requested(),
                i.key_pressed(egui::Key::Escape),
                i.viewport().focused,
            )
        });
        if focused == Some(true) {
            self.had_focus = true;
        }
        if close_req {
            self.close(cmd, true);
            return false;
        }
        if esc {
            if listening {
                if let Some(v) = voice.as_deref_mut() {
                    v.cancel();
                }
            } else if self.busy {
                // Stop wins over any open approval: deny it too.
                for (_, tx) in self.confirms.drain(..) {
                    let _ = tx.send(false);
                }
                let _ = cmd.send(Command::OverlayStop);
            } else if let Some((_, tx)) = self.confirms.pop_front() {
                let _ = tx.send(false);
            } else {
                self.close(cmd, true);
                return false;
            }
        }
        if self.had_focus
            && focused == Some(false)
            && !self.busy
            && !listening
            && self.confirms.is_empty()
        {
            self.close(cmd, false);
            return false;
        }

        let mut to_chat = false;
        let frame = egui::Frame::new()
            .fill(ui.visuals().panel_fill)
            .stroke(egui::Stroke::new(1.5, Color32::from_rgb(37, 99, 235)))
            .inner_margin(10.0);
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
            self.chips_row(ui);
            ui.separator();
            self.prompt_row(ui, cmd, voice.as_deref_mut());
            if let Some(v) = voice {
                v.status(ui, Target::Overlay);
            }
            self.quick_row(ui, cmd);
            ui.separator();
            self.approval(ui);
            to_chat = self.results(ui, cmd);
        });
        to_chat
    }

    fn chips_row(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let chip = |ui: &mut egui::Ui, text: String, on: bool| -> bool {
                let t = if on {
                    format!("{text}  ×")
                } else {
                    format!("+ {text}")
                };
                let fill = if on {
                    Color32::from_rgb(219, 234, 254)
                } else {
                    ui.visuals().faint_bg_color
                };
                ui.add(
                    egui::Button::new(RichText::new(t).small().color(if on {
                        Color32::from_rgb(30, 64, 175)
                    } else {
                        ui.visuals().text_color()
                    }))
                    .fill(fill)
                    .corner_radius(10.0),
                )
                .clicked()
            };
            match &self.bundle {
                None => {
                    ui.spinner();
                    ui.label(RichText::new("Reading the app…").small().weak());
                }
                Some(b) => {
                    let label: String = b.window.label().chars().take(48).collect();
                    if chip(ui, label, self.chips.app) {
                        self.chips.app = !self.chips.app;
                    }
                    if let Some(s) = &b.selection {
                        let preview: String = s
                            .text
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" ")
                            .chars()
                            .take(36)
                            .collect();
                        if chip(
                            ui,
                            format!("Selected: \"{preview}…\""),
                            self.chips.selection,
                        ) {
                            self.chips.selection = !self.chips.selection;
                        }
                    }
                    if !b.blocked
                        && !b.window.elevated
                        && chip(ui, "Window".into(), self.chips.window)
                    {
                        self.chips.window = !self.chips.window;
                    }
                }
            }
        });
        if let Some(b) = &self.bundle {
            for n in &b.notes {
                ui.label(
                    RichText::new(n)
                        .small()
                        .color(Color32::from_rgb(217, 119, 6)),
                );
            }
            if b.window.elevated {
                ui.label(
                    RichText::new("Admin window: WinAssist can't read or act in it.")
                        .small()
                        .color(Color32::from_rgb(217, 119, 6)),
                );
            }
        }
        if let Some(e) = &self.error {
            ui.label(
                RichText::new(e)
                    .small()
                    .color(Color32::from_rgb(220, 38, 38)),
            );
        }
        if self.chips.window && self.bundle.as_ref().is_some_and(|b| b.outline.is_none()) {
            ui.label(
                RichText::new(
                    "The model will read the window outline when it needs it (screen tools).",
                )
                .small()
                .weak(),
            );
        }
    }

    /// Text from the microphone: send it, or leave it in the box to check.
    pub fn spoken(&mut self, text: String, send: bool, cmd: &mpsc::UnboundedSender<Command>) {
        let fresh = self.input.trim().is_empty();
        if !fresh && !self.input.ends_with(' ') {
            self.input.push(' ');
        }
        self.input.push_str(&text);
        if send && fresh && !self.busy && self.confirms.is_empty() {
            self.submit(cmd);
        }
    }

    /// Run `text` as an agent task (it was already shown as the user's prompt).
    pub fn run_as_agent(&mut self, text: String, cmd: &mpsc::UnboundedSender<Command>) {
        // Stopped or closed while the model was deciding.
        if !self.turn_open {
            return;
        }
        let _ = cmd.send(Command::OverlaySend {
            text,
            chips: self.chips,
            agent: true,
        });
    }

    fn submit(&mut self, cmd: &mpsc::UnboundedSender<Command>) {
        let text = self.input.trim().to_string();
        self.items.push(OItem::User(text.clone()));
        self.input.clear();
        self.busy = true;
        self.turn_open = true;
        self.result = None;
        let _ = cmd.send(Command::OverlaySend {
            text,
            chips: self.chips,
            agent: self.agent,
        });
    }

    fn prompt_row(
        &mut self,
        ui: &mut egui::Ui,
        cmd: &mpsc::UnboundedSender<Command>,
        voice: Option<&mut Voice>,
    ) {
        ui.horizontal(|ui| {
            let mic = if voice.is_some() { 38.0 } else { 0.0 };
            let w = ui.available_width() - 130.0 - mic;
            let edit = ui.add_sized(
                [w, 28.0],
                TextEdit::singleline(&mut self.input).hint_text("Ask or tell WinAssist…"),
            );
            if self.frames <= 3 || (!edit.has_focus() && ui.memory(|m| m.focused().is_none()) && self.confirms.is_empty()) {
                edit.request_focus();
            }
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if let Some(v) = voice {
                v.button(ui, Target::Overlay, egui::vec2(32.0, 28.0));
            }
            ui.checkbox(&mut self.agent, "Agent")
                .on_hover_text("Let WinAssist operate the app (read the window, click, type). Without it, a prompt over selected text just transforms or answers.");
            if self.busy {
                if ui.button("Stop").clicked() {
                    let _ = cmd.send(Command::OverlayStop);
                }
            } else if (ui.button("Send").clicked() || enter) && !self.input.trim().is_empty() {
                self.submit(cmd);
            }
        });
    }

    fn quick_row(&mut self, ui: &mut egui::Ui, cmd: &mpsc::UnboundedSender<Command>) {
        let has_sel =
            self.chips.selection && self.bundle.as_ref().is_some_and(|b| b.selection.is_some());
        if !has_sel {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for a in QuickAction::buttons(&self.translate_to) {
                if matches!(a, QuickAction::Translate(_)) {
                    continue;
                }
                if ui
                    .add_enabled(!self.busy, egui::Button::new(a.label()).small())
                    .clicked()
                {
                    self.run_quick(a, cmd);
                }
            }
            // Translate (with its language field) always gets a row of its own.
            ui.end_row();
            if ui
                .add_enabled(!self.busy, egui::Button::new("Translate to").small())
                .clicked()
            {
                self.run_quick(QuickAction::Translate(self.translate_to.clone()), cmd);
            }
            ui.add(TextEdit::singleline(&mut self.translate_to).desired_width(120.0));
        });
    }

    fn run_quick(&mut self, a: QuickAction, cmd: &mpsc::UnboundedSender<Command>) {
        self.busy = true;
        self.result = None;
        self.items.push(OItem::User(a.label()));
        let _ = cmd.send(Command::OverlayQuick { action: a });
    }

    fn approval(&mut self, ui: &mut egui::Ui) {
        let Some((req, _)) = self.confirms.front() else {
            return;
        };
        let mut decision = None;
        let mut allow_task = false;
        egui::Frame::new()
            .fill(Color32::from_rgb(254, 243, 199))
            .corner_radius(8.0)
            .inner_margin(8.0)
            .show(ui, |ui| {
                ui.label(
                    RichText::new(match (req.tool.as_str(), req.risk) {
                        ("screen_screenshot", _) => "Allow a screenshot?",
                        (_, Risk::Dangerous) => "Approve this risky action?",
                        _ => "Approve this action?",
                    })
                    .strong()
                    .color(Color32::from_rgb(120, 53, 15)),
                );
                ui.label(RichText::new(&req.summary).color(Color32::BLACK));
                ui.horizontal(|ui| {
                    if ui.button(RichText::new("Allow").strong()).clicked() {
                        decision = Some(true);
                    }
                    if ui.button("Deny").clicked() {
                        decision = Some(false);
                    }
                    if covered_by_task_allow(req)
                        && ui
                            .button("Allow for this task")
                            .on_hover_text("Also allow this task's other low-risk steps. Risky actions still ask.")
                            .clicked()
                    {
                        decision = Some(true);
                        allow_task = true;
                    }
                });
            });
        if let Some(d) = decision
            && let Some((_, tx)) = self.confirms.pop_front()
        {
            let _ = tx.send(d);
        }
        if allow_task {
            self.allow_task = true;
            // Anything else already waiting that the allowance covers goes through.
            let waiting: Vec<_> = self.confirms.drain(..).collect();
            for (req, tx) in waiting {
                if covered_by_task_allow(&req) {
                    let _ = tx.send(true);
                } else {
                    self.confirms.push_back((req, tx));
                }
            }
        }
    }

    fn results(&mut self, ui: &mut egui::Ui, cmd: &mpsc::UnboundedSender<Command>) -> bool {
        let mut to_chat = false;
        ScrollArea::vertical()
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .max_height(ui.available_height() - 34.0)
            .show(ui, |ui| {
                for it in &self.items {
                    match it {
                        OItem::User(t) => {
                            ui.label(
                                RichText::new(format!("› {t}"))
                                    .color(Color32::from_rgb(37, 99, 235)),
                            );
                        }
                        OItem::Assistant(t) => {
                            ui.label(t);
                        }
                        OItem::Tool {
                            summary,
                            risk,
                            status,
                            ..
                        } => {
                            let (tag, color) = match status {
                                Status::Running => ("…", Color32::GRAY),
                                Status::Ok => ("OK", Color32::from_rgb(22, 163, 74)),
                                Status::Failed(_) => ("Failed", Color32::from_rgb(220, 38, 38)),
                                Status::Denied => ("Denied", Color32::from_rgb(217, 119, 6)),
                            };
                            let r = ui.label(
                                RichText::new(format!(
                                    "[{tag}] {summary}{}",
                                    if *risk == Risk::Dangerous {
                                        " · risky"
                                    } else {
                                        ""
                                    }
                                ))
                                .small()
                                .color(color),
                            );
                            if let Status::Failed(e) = status {
                                r.on_hover_text(e);
                            }
                        }
                        OItem::Error(e) => {
                            ui.colored_label(Color32::from_rgb(220, 38, 38), e);
                        }
                        OItem::Notice(n) => {
                            ui.label(RichText::new(n).italics().weak());
                        }
                    }
                }
                if let Some(r) = &self.result {
                    egui::Frame::new()
                        .fill(ui.visuals().faint_bg_color)
                        .corner_radius(8.0)
                        .inner_margin(8.0)
                        .show(ui, |ui| {
                            ui.label(RichText::new(&r.label).small().weak());
                            ui.label(&r.text);
                        });
                }
                if self.busy {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Working… (Esc to stop)").weak());
                    });
                }
            });
        ui.horizontal(|ui| {
            let editable = self
                .bundle
                .as_ref()
                .and_then(|b| b.selection.as_ref())
                .is_some_and(|s| s.editable);
            if let Some(r) = &self.result {
                if r.replace && editable && ui.button(RichText::new("Replace").strong()).clicked() {
                    let _ = cmd.send(Command::OverlayReplace {
                        text: r.text.clone(),
                    });
                }
                if r.replace
                    && editable
                    && ui.button("Insert below").clicked()
                    && let Some(orig) = self
                        .bundle
                        .as_ref()
                        .and_then(|b| b.selection.as_ref())
                        .map(|s| s.text.clone())
                {
                    let _ = cmd.send(Command::OverlayReplace {
                        text: format!("{}\n\n{}", orig.trim_end(), r.text.trim()),
                    });
                }
                if ui.button("Copy").clicked() {
                    let _ = cmd.send(Command::OverlayCopy {
                        text: r.text.clone(),
                    });
                }
            }
            if self.replaced && ui.button("Undo").clicked() {
                let _ = cmd.send(Command::OverlayUndo);
                self.replaced = false;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Close").clicked() {
                    self.close(cmd, true);
                }
                if !self.items.is_empty() && ui.small_button("Open in chat").clicked() {
                    let _ = cmd.send(Command::OverlayToChat);
                    to_chat = true;
                }
            });
        });
        to_chat
    }

    /// Transcript lines for "Open in chat": (is_user, text).
    pub fn transcript(&self) -> Vec<(bool, String)> {
        self.items
            .iter()
            .filter_map(|i| match i {
                OItem::User(t) => Some((true, t.clone())),
                OItem::Assistant(t) => Some((false, t.clone())),
                _ => None,
            })
            .chain(self.result.as_ref().map(|r| (false, r.text.clone())))
            .collect()
    }
}

/// Which approvals "Allow for this task" may answer: Normal-risk actions only.
/// Dangerous actions (send, delete, pay, …) and screenshots always ask.
fn covered_by_task_allow(req: &ConfirmRequest) -> bool {
    req.risk != Risk::Dangerous && req.tool != "screen_screenshot"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(tool: &str, risk: Risk) -> ConfirmRequest {
        ConfirmRequest {
            tool: tool.into(),
            summary: String::new(),
            risk,
            args: serde_json::Value::Null,
        }
    }

    #[test]
    fn task_allowance_never_covers_dangerous_or_screenshots() {
        assert!(covered_by_task_allow(&req("input_click_at", Risk::Normal)));
        assert!(!covered_by_task_allow(&req("ui_click", Risk::Dangerous)));
        assert!(!covered_by_task_allow(&req(
            "screen_screenshot",
            Risk::Normal
        )));
    }

    #[test]
    fn approvals_after_a_stop_are_denied() {
        let mut o = Overlay::new("English".into());
        let (tx, rx) = oneshot::channel();
        o.push_confirm(req("ui_click", Risk::Normal), tx);
        assert_eq!(rx.blocking_recv(), Ok(false));
        assert!(o.confirms.is_empty());
    }

    #[test]
    fn allow_for_this_task_auto_approves_normal_only() {
        let mut o = Overlay::new("English".into());
        o.turn_open = true;
        o.allow_task = true;
        let (tx, rx) = oneshot::channel();
        o.push_confirm(req("input_type", Risk::Normal), tx);
        assert_eq!(rx.blocking_recv(), Ok(true));
        let (tx, _rx) = oneshot::channel();
        o.push_confirm(req("ui_click", Risk::Dangerous), tx);
        assert_eq!(o.confirms.len(), 1);
    }
}
