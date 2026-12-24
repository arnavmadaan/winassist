//! The on-screen overlay ("Sky"): a small always-on-top window summoned by the
//! hotkey over whatever app you're in. Shows context chips, a prompt, quick
//! actions for the selection, results with Replace/Undo/Copy, tool cards and
//! approvals for agent tasks.
//!
//! It is an egui *immediate* viewport owned by the root app (so it shares the
//! app's state directly). While the main window is hidden in the tray the root
//! ui still runs, because eframe keeps painting a root whose child viewport is
//! visible; the first frame is requested with `RequestPaintWhileHidden`.

use crate::markdown;
use crate::theme::{self, BAR, BLUE, Cell, Icon, Kind, RED, Step, WALL, pal};
use crate::voice::{Target, Voice};
use crate::worker::{Command, OverlayEvent};
use assistant_core::AgentEvent;
use assistant_core::agent::ConfirmRequest;
use assistant_core::policy::Risk;
use assistant_core::screen::ContextBundle;
use assistant_screen::prompt::Chips;
use assistant_screen::quick::QuickAction;
use eframe::egui::{
    self, Align, Align2, Color32, Frame, Layout, Margin, RichText, ScrollArea, Sense, Stroke,
    TextEdit, Vec2, ViewportBuilder, ViewportCommand, ViewportId, vec2,
};
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};

const WIDTH: f32 = 560.0;
/// Tall enough for an answer. With nothing to show yet the window is only as
/// tall as its controls.
const HEIGHT: f32 = 500.0;
/// In the corner, after a task started using apps: room for the last steps and
/// a short answer.
const ASIDE_HEIGHT: f32 = 320.0;
/// First guess for the idle height; measured once drawn.
const IDLE_HEIGHT: f32 = 240.0;
/// Height of a row of blocks.
const ROW: f32 = 45.0;
/// Text starts this far from the edge.
const EDGE: i8 = 22;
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
        status: Status,
    },
    Error(String),
    Notice(String),
}

struct QuickRes {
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
    /// The task has started using apps, so this should be in the corner.
    using_apps: bool,
    /// It is.
    aside: bool,
    /// Bottom edge to keep when the window sits above the text, not below it.
    bottom: Option<f32>,
    height: f32,
    resizes: u8,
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
            using_apps: false,
            aside: false,
            bottom: None,
            height: IDLE_HEIGHT,
            resizes: 0,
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
        self.using_apps = false;
        self.aside = false;
        self.bottom = None;
        self.height = IDLE_HEIGHT;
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
    fn position(&mut self, ppp: f32) -> Option<egui::Pos2> {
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
                py = py.clamp(wa.y, (wa.bottom() - h).max(wa.y));
                self.bottom = Some((py + h) as f32 / ppp);
            }
            px = px.max(wa.x);
            Some(egui::pos2(px as f32 / ppp, py as f32 / ppp))
        }
        #[cfg(not(windows))]
        {
            let _ = ppp;
            None
        }
    }

    /// Get out of the way of a task: to the bottom right of the same screen.
    /// It stays there with the answer, growing upwards.
    fn step_aside(&mut self, ppp: f32) {
        self.aside = true;
        #[cfg(windows)]
        {
            let (x, y) = self
                .pos
                .map_or((0, 0), |p| ((p.x * ppp) as i32 + 1, (p.y * ppp) as i32 + 1));
            let wa = assistant_screen::win::foreground::work_area_at(x, y);
            let right = wa.right() as f32 / ppp - WIDTH - 12.0;
            let bottom = wa.bottom() as f32 / ppp - 12.0;
            self.pos = Some(egui::pos2(right, bottom - self.height));
            self.bottom = Some(bottom);
        }
        #[cfg(not(windows))]
        let _ = ppp;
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
            OverlayEvent::Quick { text, replace } => {
                self.busy = false;
                self.turn_open = false;
                self.allow_task = false;
                self.result = Some(QuickRes { text, replace });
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
                id, name, summary, ..
            } => {
                self.using_apps |= uses_app(&name);
                self.items.push(OItem::Tool {
                    id,
                    summary,
                    status: Status::Running,
                })
            }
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
        if self.using_apps && !self.aside {
            self.step_aside(ctx.pixels_per_point());
        }
        let mut builder = ViewportBuilder::default()
            .with_title("WinAssist")
            .with_decorations(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_resizable(false)
            .with_active(true)
            .with_inner_size([WIDTH, self.height]);
        if let Some(mut p) = self.pos {
            if let Some(b) = self.bottom {
                p.y = b - self.height;
            }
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
        if self.frames <= 2 {
            theme::dress_windows(ui.visuals().dark_mode);
        }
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
        // A task moves the focus to the app it uses. That isn't someone clicking
        // elsewhere, so the answer stays until they have been here again.
        if self.busy {
            self.had_focus = false;
        } else if focused == Some(true) {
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

        theme::paste_menu(ui.ctx());
        let mut to_chat = false;
        let p = pal(ui);
        let whole = ui.ctx().viewport_rect();
        theme::page(ui);
        let top = egui::Panel::top("sky-top")
            .show_separator_line(false)
            .frame(Frame::NONE)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                // The bar turns into the question, and nothing else can run anyway.
                if !self.confirms.is_empty() {
                    self.approval(ui);
                } else {
                    self.prompt_row(ui, cmd, voice.as_deref_mut());
                    if let Some(v) = voice
                        && v.has_problem(Target::Overlay)
                    {
                        padded(ui, |ui| v.problem(ui, Target::Overlay));
                    }
                    // In the corner there is only room for the answer.
                    if !self.aside {
                        self.about_row(ui);
                        self.quick_actions(ui, cmd);
                    }
                }
                ui.min_rect().height()
            });
        let foot = egui::Panel::bottom("sky-foot")
            .show_separator_line(false)
            .frame(Frame::NONE)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                self.result_row(ui, cmd);
                to_chat = self.footer(ui, cmd);
                ui.min_rect().height()
            });
        let gap = Margin {
            top: 8,
            ..Margin::ZERO
        };
        egui::CentralPanel::default()
            .frame(Frame::new().inner_margin(gap))
            .show(ui, |ui| self.results(ui));
        // The outer wall, for windows of the same colour behind it.
        ui.painter().rect_stroke(
            whole,
            0.0,
            Stroke::new(WALL, p.line),
            egui::StrokeKind::Inside,
        );
        let quiet = self.items.is_empty()
            && self.result.is_none()
            && self.confirms.is_empty()
            && !self.busy;
        let want = if quiet {
            (top.inner + foot.inner).ceil()
        } else if self.aside && self.confirms.is_empty() {
            ASIDE_HEIGHT
        } else {
            HEIGHT
        };
        if want != self.height {
            self.height = want;
            self.resizes = 0;
            ui.ctx().request_repaint();
            // The window's size comes from the root's next pass.
            ui.ctx().request_repaint_of(ViewportId::ROOT);
        } else if (whole.height() - want).abs() > 1.5 && self.resizes < 10 {
            // A size change right after the window opens can get lost.
            self.resizes += 1;
            let size = vec2(WIDTH, want);
            ui.ctx().send_viewport_cmd(ViewportCommand::InnerSize(size));
            ui.ctx().request_repaint_after(Duration::from_millis(40));
        }
        to_chat
    }

    /// What the question is about: the app, the selection, the whole window.
    /// Press one to leave it out or to add it.
    fn about_row(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);
        let mut notes: Vec<(Color32, String)> = vec![];
        match &self.bundle {
            None => {
                padded(ui, |ui| theme::note(ui, "Looking at the app…"));
                ui.ctx().request_repaint_after(Duration::from_millis(60));
            }
            Some(b) => {
                let mut parts: Vec<(String, &mut bool)> = vec![];
                if let Some(s) = &b.selection {
                    let words = s.text.split_whitespace().collect::<Vec<_>>().join(" ");
                    parts.push((
                        format!("“{}”", shorten(&words, 22)),
                        &mut self.chips.selection,
                    ));
                }
                parts.push((shorten(&b.window.label(), 22), &mut self.chips.app));
                if !b.blocked && !b.window.elevated {
                    parts.push(("Whole window".into(), &mut self.chips.window));
                }
                about(ui, &mut parts);
                notes.extend(b.notes.iter().map(|n| (p.warn, n.clone())));
                if b.window.elevated {
                    let t = "Admin window: WinAssist can't read or act in it.";
                    notes.push((p.warn, t.into()));
                }
                if self.chips.window && b.outline.is_none() {
                    let t = "The model reads the window when it needs to.";
                    notes.push((p.muted, t.into()));
                }
            }
        }
        if self.error.is_none() && notes.is_empty() {
            return;
        }
        padded(ui, |ui| {
            if let Some(e) = &self.error {
                theme::alert(ui, e);
            }
            for (ink, t) in &notes {
                theme::message(ui, *ink, t);
            }
        });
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
        let size = vec2(ui.available_width(), BAR);
        let (bar, _) = ui.allocate_exact_size(size, Sense::hover());
        theme::slab(ui.painter(), bar, BLUE);
        let mic = voice.is_some();
        let mut voice = voice;
        if let Some(v) = voice.as_deref_mut()
            && v.active_for(Target::Overlay)
        {
            v.listen(ui, bar, Target::Overlay);
            return theme::floor(ui, bar);
        }
        let end = bar.with_min_x(bar.right() - BAR);
        let text = bar
            .with_min_x(bar.left() + EDGE as f32)
            .with_max_x(end.left() - if mic { BAR + 14.0 } else { 14.0 });
        let font = theme::regular(17.5);
        let edit = ui
            .scope(|ui| {
                theme::on_bar(ui, BLUE);
                ui.put(
                    text,
                    TextEdit::singleline(&mut self.input)
                        .font(font.clone())
                        .text_color(Color32::WHITE)
                        .frame(Frame::NONE)
                        .align(Align2::LEFT_CENTER)
                        .hint_text(
                            RichText::new("Tell me what to do here")
                                .font(font)
                                .color(theme::veil(0.86)),
                        ),
                )
            })
            .inner;
        // Read before the focus is given back below: egui then forgets it was lost.
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if self.frames <= 3
            || (!edit.has_focus()
                && ui.memory(|m| m.focused().is_none())
                && self.confirms.is_empty())
        {
            edit.request_focus();
        }
        if let Some(v) = voice {
            v.button(ui, end.translate(vec2(-BAR, 0.0)), Target::Overlay);
        }

        if self.busy {
            if theme::block(ui, end, Icon::Stop, "Stop", Kind::OnBar).clicked() {
                let _ = cmd.send(Command::OverlayStop);
            }
            return theme::floor(ui, bar);
        }
        let send = theme::block(ui, end, Icon::Up, "Send", Kind::OnBar).clicked();
        theme::floor(ui, bar);
        if (send || enter) && !self.input.trim().is_empty() {
            self.submit(cmd);
        }
    }

    /// Everything that can be done to the selection.
    fn quick_actions(&mut self, ui: &mut egui::Ui, cmd: &mpsc::UnboundedSender<Command>) {
        let has_sel =
            self.chips.selection && self.bundle.as_ref().is_some_and(|b| b.selection.is_some());
        if !has_sel {
            return;
        }
        let mut run = None;
        ui.add_enabled_ui(!self.busy, |ui| {
            use QuickAction::*;
            let all = [FixGrammar, Rewrite, Shorter, Formal, Casual, Explain];
            let names = all.clone().map(|a| a.label());
            let cells: Vec<_> = names
                .iter()
                .map(|n| Cell::new(n, Kind::Secondary))
                .collect();
            theme::row(ui, ROW, &cells, |n, r| {
                if r.clicked() {
                    run = Some(all[n].clone());
                }
            });
            // The language is typed right beside its action.
            let size = vec2(ui.available_width(), ROW);
            let (row, _) = ui.allocate_exact_size(size, Sense::hover());
            let inside = row.with_max_y(row.bottom() - WALL);
            let left = inside.with_max_x(row.left() + 150.0);
            let kind = Kind::Secondary;
            let cells = egui::UiBuilder::new().max_rect(left);
            ui.scope_builder(cells, |ui| {
                theme::row(ui, ROW, &[Cell::new("Translate to", kind)], |_, r| {
                    if r.clicked() {
                        run = Some(Translate(self.translate_to.clone()));
                    }
                });
            });
            let field = inside.with_min_x(left.right());
            ui.painter().rect_filled(field, 0.0, pal(ui).surface);
            ui.put(
                field.shrink2(vec2(16.0, 0.0)),
                TextEdit::singleline(&mut self.translate_to)
                    .frame(Frame::NONE)
                    .align(Align2::LEFT_CENTER)
                    .font(theme::regular(15.0)),
            );
            theme::side(ui, field);
            theme::sink(ui.painter(), field.with_min_x(field.left() + WALL));
            theme::floor(ui, row);
        });
        if let Some(a) = run {
            self.run_quick(a, cmd);
        }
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
        let risky = req.risk == Risk::Dangerous;
        theme::question(ui, if risky { RED } else { BLUE }, |ui| {
            crate::ui::approval(ui, &req.tool, &req.summary, risky, 110.0);
            decision = theme::two_answers(ui, "Deny", "Allow");
            if covered_by_task_allow(req) {
                // Under the other two, just as wide.
                if theme::answer(ui, "Allow for this task", Kind::OnBarDark, 0.0..=1.0) {
                    decision = Some(true);
                    allow_task = true;
                }
                ui.add_space(62.0);
            }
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

    fn results(&mut self, ui: &mut egui::Ui) {
        ScrollArea::vertical()
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                Frame::new()
                    .inner_margin(Margin::symmetric(EDGE, 4))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 0.0;
                        theme::beside_line(ui, |ui| self.said(ui));
                    });
            });
    }

    fn said(&self, ui: &mut egui::Ui) {
        let mut line: Option<theme::Line> = None;
        for (i, it) in self.items.iter().enumerate() {
            match it {
                OItem::User(t) => {
                    if let Some(l) = line.take() {
                        l.end(ui);
                    }
                    ui.add_space(if i == 0 { 10.0 } else { 22.0 });
                    line = Some(theme::Line::start(ui));
                    theme::request(ui, t);
                }
                OItem::Assistant(t) => {
                    ui.add_space(8.0);
                    ui.scope(|ui| markdown::show(ui, t, 16.0));
                }
                OItem::Tool {
                    summary, status, ..
                } => {
                    let s = match status {
                        Status::Running => Step::Running,
                        Status::Ok => Step::Ok,
                        Status::Failed(_) => Step::Failed,
                        Status::Denied => Step::Denied,
                    };
                    let r = theme::step_row(ui, summary, s, None);
                    if let Status::Failed(e) = status {
                        r.on_hover_text(e);
                    }
                }
                OItem::Error(e) => {
                    ui.add_space(8.0);
                    theme::alert(ui, e);
                }
                OItem::Notice(n) => {
                    ui.add_space(8.0);
                    theme::note(ui, n);
                }
            }
        }
        if let Some(r) = &self.result {
            ui.add_space(6.0);
            // A short result is set larger.
            let size = if r.text.chars().count() < 180 {
                21.0
            } else {
                16.0
            };
            ui.scope(|ui| markdown::show(ui, &r.text, size));
        }
        let waiting = matches!(
            self.items.last(),
            Some(OItem::Tool {
                status: Status::Running,
                ..
            })
        );
        if self.busy && !self.live && !waiting && self.confirms.is_empty() {
            ui.add_space(4.0);
            theme::step_row(ui, "Working", Step::Running, None);
        }
        if let Some(l) = line {
            l.end(ui);
        }
        ui.add_space(8.0);
    }

    /// What to do with the result.
    fn result_row(&mut self, ui: &mut egui::Ui, cmd: &mpsc::UnboundedSender<Command>) {
        if self.result.is_none() && !self.replaced {
            return;
        }
        let selection = self.bundle.as_ref().and_then(|b| b.selection.as_ref());
        let mut cells = vec![];
        if let Some(r) = &self.result {
            if r.replace && selection.is_some_and(|s| s.editable) {
                cells.push(Cell::new("Replace", Kind::Primary));
                cells.push(Cell::new("Insert below", Kind::Secondary));
            }
            cells.push(Cell::new("Copy", Kind::Secondary));
        }
        if self.replaced {
            cells.push(Cell::new("Undo", Kind::Secondary));
        }
        let mut hit = None;
        theme::floor(ui, ui.cursor().with_max_y(ui.cursor().top() + WALL));
        ui.add_space(WALL);
        theme::row(ui, ROW + 4.0, &cells, |n, r| {
            if r.clicked() {
                hit = Some(cells[n].label);
            }
        });
        let text = self.result.as_ref().map(|r| r.text.clone());
        let send = match (hit, text) {
            (Some("Replace"), Some(text)) => Command::OverlayReplace { text },
            (Some("Insert below"), Some(text)) => {
                let before = selection.map_or("", |s| s.text.trim_end());
                Command::OverlayReplace {
                    text: format!("{before}\n\n{}", text.trim()),
                }
            }
            (Some("Copy"), Some(text)) => Command::OverlayCopy { text },
            (Some("Undo"), _) => {
                self.replaced = false;
                Command::OverlayUndo
            }
            _ => return,
        };
        let _ = cmd.send(send);
    }

    /// The window's own controls. True when "Open in chat" was clicked.
    fn footer(&mut self, ui: &mut egui::Ui, cmd: &mpsc::UnboundedSender<Command>) -> bool {
        let mut to_chat = false;
        ui.add_space(9.0);
        ui.horizontal(|ui| {
            ui.add_space(EDGE as f32);
            theme::small_switch(ui, &mut self.agent, "Let it use the app")
                .on_hover_text("WinAssist may read the window, click and type in it. Without this, a question about selected text is only answered.");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(EDGE as f32 - 11.0);
                if theme::quiet(ui, "Close").on_hover_text("Esc").clicked() {
                    self.close(cmd, true);
                }
                if !self.items.is_empty() && theme::quiet(ui, "Open in chat").clicked() {
                    let _ = cmd.send(Command::OverlayToChat);
                    to_chat = true;
                }
            });
        });
        ui.add_space(9.0 + WALL);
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

/// What the question may be about, side by side: a tick when it is part of it,
/// a plus when it could be. Press one to change that.
fn about(ui: &mut egui::Ui, parts: &mut [(String, &mut bool)]) {
    let cells: Vec<_> = parts
        .iter()
        .map(|(label, on)| Cell {
            label,
            icon: Some(if **on { Icon::Check } else { Icon::Plus }),
            kind: Kind::Quiet,
        })
        .collect();
    let mut hit = None;
    theme::row(ui, ROW, &cells, |n, r| {
        let on = *parts[n].1;
        r.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, cells[n].label)
        });
        let hint = if on { "Leave this out" } else { "Add this" };
        if r.on_hover_text(hint).clicked() {
            hit = Some(n);
        }
    });
    if let Some(n) = hit {
        *parts[n].1 = !*parts[n].1;
    }
}

/// Text between the edges of the window.
fn padded<R>(ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui) -> R) -> R {
    Frame::new()
        .inner_margin(Margin::symmetric(EDGE, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            body(ui)
        })
        .inner
}

fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.into();
    }
    let cut: String = s.chars().take(max - 1).collect();
    format!("{}…", cut.trim_end())
}

/// Tools that act in a window, which the pop-up would cover.
fn uses_app(tool: &str) -> bool {
    ["ui_", "input_", "window_wait", "window_focus"]
        .iter()
        .any(|p| tool.starts_with(p))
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
