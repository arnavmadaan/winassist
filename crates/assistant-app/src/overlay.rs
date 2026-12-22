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
use crate::theme::{self, Arrow, COBALT, Kind, PAD, Step, WALL, pal};
use crate::voice::{Target, Voice};
use crate::worker::{Command, OverlayEvent};
use assistant_core::AgentEvent;
use assistant_core::agent::ConfirmRequest;
use assistant_core::policy::Risk;
use assistant_core::screen::ContextBundle;
use assistant_screen::prompt::Chips;
use assistant_screen::quick::QuickAction;
use eframe::egui::{
    self, Align2, Color32, Margin, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Vec2,
    ViewportBuilder, ViewportCommand, ViewportId, pos2, vec2,
};
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};

const WIDTH: f32 = 560.0;
/// Tall enough for an answer. With nothing to show yet the window is only as
/// tall as its controls.
const HEIGHT: f32 = 500.0;
/// First guess for that; measured once drawn.
const IDLE_HEIGHT: f32 = 244.0;
/// The bars: what you type, what it is about, and the quick actions.
const PROMPT: f32 = 62.0;
const ABOUT: f32 = 36.0;
const QUICK: f32 = 44.0;
const FOOT: f32 = 48.0;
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
        let p = pal(ui);
        theme::wall(ui);
        // Inside the outline.
        const EDGE: i8 = WALL as i8;
        let bar = |top, bottom| {
            egui::Frame::new().inner_margin(Margin {
                left: EDGE,
                right: EDGE,
                top,
                bottom,
            })
        };
        let top = egui::Panel::top("sky-top")
            .show_separator_line(false)
            .frame(bar(EDGE, 0))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                self.prompt_row(ui, cmd, voice.as_deref_mut());
                if let Some(v) = voice {
                    v.status(ui, Target::Overlay);
                }
                self.about_row(ui);
                // An approval needs the room, and nothing else can run anyway.
                if self.confirms.is_empty() {
                    self.quick_grid(ui, cmd);
                }
                ui.min_rect().height()
            });
        let foot = egui::Panel::bottom("sky-foot")
            .show_separator_line(false)
            .frame(bar(0, EDGE))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                self.result_row(ui, cmd);
                to_chat = self.footer(ui, cmd);
                ui.min_rect().height()
            });
        egui::CentralPanel::default()
            .frame(bar(0, 0))
            .show(ui, |ui| self.results(ui));
        let whole = ui.ctx().viewport_rect();
        ui.painter().rect_stroke(
            whole,
            0.0,
            Stroke::new(WALL, p.ink),
            egui::StrokeKind::Inside,
        );
        let quiet = self.items.is_empty()
            && self.result.is_none()
            && self.confirms.is_empty()
            && !self.busy;
        let want = if quiet {
            (top.inner + foot.inner + 2.0 * WALL).ceil()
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
    /// Painted cells are part of the question; press one to add or drop it.
    fn about_row(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);
        let size = vec2(ui.available_width(), ABOUT + WALL);
        let (all, _) = ui.allocate_exact_size(size, Sense::hover());
        theme::hline(ui, all.x_range(), all.bottom());
        let mut bar = all.with_max_y(all.bottom() - WALL);
        let font = theme::semi(14.0);
        match &self.bundle {
            None => {
                ui.painter().text(
                    bar.left_center() + vec2(14.0, 0.0),
                    Align2::LEFT_CENTER,
                    "Reading the app…",
                    font,
                    p.muted,
                );
                ui.ctx().request_repaint_after(Duration::from_millis(60));
            }
            Some(b) => {
                let mut cell = |bar: &mut Rect, id: &str, text: &str, on: &mut bool| {
                    let text = if *on {
                        text.to_string()
                    } else {
                        format!("+ {text}")
                    };
                    let w = theme::cell_width(ui, &text, font.clone()).min(bar.width());
                    let rect = Rect::from_min_size(bar.min, vec2(w, bar.height()));
                    bar.min.x += w + WALL;
                    let kind = if *on { Kind::Ink } else { Kind::Secondary };
                    ui.push_id(id, |ui| {
                        if theme::block(ui, rect, &text, kind, font.clone())
                            .on_hover_text(if *on { "Leave this out" } else { "Add this" })
                            .clicked()
                        {
                            *on = !*on;
                        }
                    });
                    if !*on {
                        theme::vline(ui, rect.right(), rect.y_range());
                    }
                };
                let label = shorten(&b.window.label(), 24);
                cell(&mut bar, "app", &label, &mut self.chips.app);
                if let Some(s) = &b.selection {
                    let words = s.text.split_whitespace().collect::<Vec<_>>().join(" ");
                    let label = format!("“{}”", shorten(&words, 24));
                    cell(&mut bar, "selection", &label, &mut self.chips.selection);
                }
                if !b.blocked && !b.window.elevated {
                    cell(&mut bar, "window", "Whole window", &mut self.chips.window);
                }
            }
        }
        let mut notes: Vec<(egui::Color32, String)> = vec![];
        if let Some(b) = &self.bundle {
            notes.extend(b.notes.iter().map(|n| (p.warn, n.clone())));
            if b.window.elevated {
                let t = "Admin window: WinAssist can't read or act in it.";
                notes.push((p.warn, t.into()));
            }
        }
        if let Some(e) = &self.error {
            theme::alert(ui, e);
        }
        if self.chips.window && self.bundle.as_ref().is_some_and(|b| b.outline.is_none()) {
            let t = "The model reads the window when it needs to.";
            notes.push((p.muted, t.into()));
        }
        if notes.is_empty() {
            return;
        }
        egui::Frame::new()
            .inner_margin(Margin::symmetric(14, 9))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                for (ink, t) in &notes {
                    theme::message(ui, *ink, t);
                }
            });
        theme::hline(ui, all.x_range(), ui.min_rect().bottom());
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
        let p = pal(ui);
        let size = vec2(ui.available_width(), PROMPT + WALL);
        let (all, _) = ui.allocate_exact_size(size, Sense::hover());
        theme::hline(ui, all.x_range(), all.bottom());
        let mut bar = all.with_max_y(all.bottom() - WALL);
        let corner = bar.with_max_x(bar.left() + PROMPT);
        theme::slab(ui.painter(), corner, COBALT);
        theme::mark(ui.painter(), corner.center(), 38.0, Color32::WHITE);
        bar.min.x += PROMPT;
        let end = bar.with_min_x(bar.right() - PROMPT);
        bar.max.x = end.left();
        let speak = voice.is_some().then(|| {
            let w = theme::cell_width(ui, "Speak", theme::semi(15.0));
            let rect = bar.with_min_x(bar.right() - w);
            bar.max.x -= w + WALL;
            theme::vline(ui, bar.right(), rect.y_range());
            rect
        });
        ui.visuals_mut().text_cursor.stroke = Stroke::new(WALL, p.ink);
        let edit = ui.put(
            bar.shrink2(vec2(14.0, 0.0)),
            TextEdit::singleline(&mut self.input)
                .font(theme::semi(20.0))
                .frame(egui::Frame::NONE)
                .align(Align2::LEFT_CENTER)
                .hint_text(RichText::new("Tell it what to do here").font(theme::semi(20.0))),
        );
        if self.frames <= 3
            || (!edit.has_focus()
                && ui.memory(|m| m.focused().is_none())
                && self.confirms.is_empty())
        {
            edit.request_focus();
        }
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if let (Some(v), Some(rect)) = (voice, speak) {
            v.cell(ui, rect, Target::Overlay, Kind::Secondary);
        }
        if self.busy {
            if theme::block(ui, end, "Stop", Kind::Danger, theme::semi(15.5)).clicked() {
                let _ = cmd.send(Command::OverlayStop);
            }
            return;
        }
        let send = theme::sign(ui, end, Arrow::Up, "Send", Kind::Primary).clicked();
        if (send || enter) && !self.input.trim().is_empty() {
            self.submit(cmd);
        }
    }

    /// Everything that can be done to the selection, four to a row.
    fn quick_grid(&mut self, ui: &mut egui::Ui, cmd: &mpsc::UnboundedSender<Command>) {
        let has_sel =
            self.chips.selection && self.bundle.as_ref().is_some_and(|b| b.selection.is_some());
        if !has_sel {
            return;
        }
        let mut run = None;
        let size = vec2(ui.available_width(), 2.0 * QUICK);
        let (all, _) = ui.allocate_exact_size(size, Sense::hover());
        let w = all.width() / 4.0;
        for row in 1..=2 {
            theme::hline(ui, all.x_range(), all.top() + row as f32 * QUICK);
        }
        ui.add_enabled_ui(!self.busy, |ui| {
            use QuickAction::*;
            let lang = self.translate_to.clone();
            let actions = [
                FixGrammar,
                Rewrite,
                Shorter,
                Formal,
                Casual,
                Explain,
                Translate(lang),
            ];
            for (i, a) in actions.into_iter().enumerate() {
                let at = all.min + vec2((i % 4) as f32 * w, (i / 4) as f32 * QUICK);
                let mut rect = Rect::from_min_size(at, vec2(w, QUICK - WALL));
                if i % 4 > 0 {
                    theme::vline(ui, rect.left(), rect.y_range());
                    rect.min.x += WALL;
                }
                let label = match a {
                    Translate(_) => "Translate to".to_string(),
                    _ => a.label(),
                };
                if theme::block(ui, rect, &label, Kind::Secondary, theme::semi(15.0)).clicked() {
                    run = Some(a);
                }
            }
            let slot = Rect::from_min_max(all.min + vec2(3.0 * w, QUICK), all.max);
            let slot = slot.with_max_y(slot.bottom() - WALL);
            theme::vline(ui, slot.left(), slot.y_range());
            ui.put(
                slot.with_min_x(slot.left() + WALL),
                TextEdit::singleline(&mut self.translate_to)
                    .frame(
                        egui::Frame::new()
                            .fill(pal(ui).field)
                            .inner_margin(Margin::symmetric(12, 0)),
                    )
                    .align(Align2::LEFT_CENTER)
                    .font(theme::semi(15.0)),
            );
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
        let (paint, ink) = crate::ui::approval_paint(risky);
        let back = ui.painter().add(egui::Shape::Noop);
        let slab = egui::Frame::new().show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let w = ui.available_width();
            let title = if req.tool == "screen_screenshot" {
                "Allow a screenshot?"
            } else {
                crate::ui::approval_title(risky)
            };
            let g = theme::pour(ui, &req.summary, vec2(w - 2.0 * PAD, 104.0), (18.0, 42.0));
            let size = vec2(w, 40.0 + g.size().y + 18.0);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            ui.painter().text(
                rect.min + vec2(PAD, 13.0),
                Align2::LEFT_TOP,
                title,
                theme::semi(15.0),
                ink,
            );
            theme::words(ui, rect.min + vec2(PAD, 38.0), g, ink);
            decision = theme::two_answers(ui, ink, "Deny", "Allow", 66.0);
            if covered_by_task_allow(req) {
                let (rect, _) = ui.allocate_exact_size(vec2(w, 46.0), Sense::hover());
                let label = "Allow for this task";
                if theme::block(ui, rect, label, Kind::Ink, theme::semi(16.0))
                    .on_hover_text(
                        "Also allow this task's other low-risk steps. Risky actions still ask.",
                    )
                    .clicked()
                {
                    decision = Some(true);
                    allow_task = true;
                }
            }
        });
        let rect = slab.response.rect;
        ui.painter()
            .set(back, theme::slab_shape(ui.ctx(), rect, paint));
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
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        self.approval(ui);
        ScrollArea::vertical()
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let n = self.items.len();
                for (i, it) in self.items.iter().enumerate() {
                    let last = i + 1 == n && !self.busy
                        || matches!(self.items.get(i + 1), Some(OItem::User(_)));
                    match it {
                        OItem::User(t) => {
                            let w = ui.available_width();
                            let g = ui.painter().layout(
                                t.clone(),
                                theme::semi(17.0),
                                Color32::WHITE,
                                w - 28.0,
                            );
                            let size = vec2(w, g.size().y + 18.0);
                            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                            theme::slab(ui.painter(), rect, COBALT);
                            if i > 0 {
                                theme::hline(ui, rect.x_range(), rect.top() + 1.0);
                            }
                            theme::words(ui, rect.min + vec2(14.0, 9.0), g, Color32::WHITE);
                        }
                        OItem::Assistant(t) => {
                            let under = ui.painter().add(egui::Shape::Noop);
                            let (_, rect) =
                                theme::beside(ui, (12, 16), |ui| markdown::show(ui, t, 16.0));
                            if last || self.live {
                                theme::terminus(ui.painter(), rect.left(), rect.top());
                            } else {
                                ui.painter()
                                    .set(under, theme::line_shape(rect.left(), rect.y_range()));
                            }
                        }
                        OItem::Tool {
                            summary,
                            risk,
                            status,
                            ..
                        } => {
                            let s = match status {
                                Status::Running => Step::Running,
                                Status::Ok => Step::Ok,
                                Status::Failed(_) => Step::Failed,
                                Status::Denied => Step::Denied,
                            };
                            let risky = *risk == Risk::Dangerous;
                            let r = theme::step_row(ui, summary, risky, s, None, 40.0);
                            if let Status::Failed(e) = status {
                                r.on_hover_text(e);
                            }
                        }
                        OItem::Error(e) => theme::alert(ui, e),
                        OItem::Notice(n) => {
                            egui::Frame::new()
                                .inner_margin(Margin::symmetric(14, 10))
                                .show(ui, |ui| theme::note(ui, n));
                        }
                    }
                }
                if let Some(r) = &self.result {
                    // A short result is set large.
                    let size = if r.text.chars().count() < 180 {
                        25.0
                    } else {
                        16.5
                    };
                    egui::Frame::new()
                        .inner_margin(Margin::symmetric(14, 16))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            markdown::show(ui, &r.text, size);
                        });
                }
                let waiting = matches!(
                    self.items.last(),
                    Some(OItem::Tool {
                        status: Status::Running,
                        ..
                    })
                );
                if self.busy && !self.live && !waiting && self.confirms.is_empty() {
                    theme::roller(ui, "Working. Esc stops it.");
                }
            });
    }

    /// What to do with the result.
    fn result_row(&mut self, ui: &mut egui::Ui, cmd: &mpsc::UnboundedSender<Command>) {
        if self.result.is_none() && !self.replaced {
            return;
        }
        let size = vec2(ui.available_width(), FOOT + WALL);
        let (all, _) = ui.allocate_exact_size(size, Sense::hover());
        theme::hline(ui, all.x_range(), all.top() + WALL);
        let bar = all.with_min_y(all.top() + WALL);
        let font = theme::semi(16.0);
        let selection = self.bundle.as_ref().and_then(|b| b.selection.as_ref());
        let mut x = bar.left();
        let mut cell = |label: &str, kind: Kind, extra: f32| {
            let w = theme::cell_width(ui, label, font.clone()) + extra;
            let rect = Rect::from_min_max(pos2(x, bar.top()), pos2(x + w, bar.bottom()));
            x += w + WALL;
            theme::vline(ui, rect.right(), rect.y_range());
            theme::block(ui, rect, label, kind, font.clone()).clicked()
        };
        if let Some(r) = &self.result {
            if r.replace
                && let Some(sel) = selection.filter(|s| s.editable)
            {
                if cell("Replace", Kind::Primary, 110.0) {
                    let _ = cmd.send(Command::OverlayReplace {
                        text: r.text.clone(),
                    });
                }
                if cell("Insert below", Kind::Secondary, 0.0) {
                    let _ = cmd.send(Command::OverlayReplace {
                        text: format!("{}\n\n{}", sel.text.trim_end(), r.text.trim()),
                    });
                }
            }
            if cell("Copy", Kind::Secondary, 0.0) {
                let _ = cmd.send(Command::OverlayCopy {
                    text: r.text.clone(),
                });
            }
        }
        if self.replaced && cell("Undo", Kind::Secondary, 0.0) {
            let _ = cmd.send(Command::OverlayUndo);
            self.replaced = false;
        }
    }

    /// The window's own controls. True when "Open in chat" was clicked.
    fn footer(&mut self, ui: &mut egui::Ui, cmd: &mpsc::UnboundedSender<Command>) -> bool {
        let mut to_chat = false;
        let content = !self.items.is_empty()
            || self.result.is_some()
            || !self.confirms.is_empty()
            || self.busy;
        // With nothing above it but another bar, that bar's wall is enough.
        let wall = if content { WALL } else { 0.0 };
        let size = vec2(ui.available_width(), FOOT + wall);
        let (all, _) = ui.allocate_exact_size(size, Sense::hover());
        if content {
            theme::hline(ui, all.x_range(), all.top() + WALL);
        }
        let mut bar = all.with_min_y(all.top() + wall);
        let font = theme::semi(15.0);
        if theme::cell(ui, &mut bar, "Close", Kind::Secondary, font.clone())
            .on_hover_text("Esc")
            .clicked()
        {
            self.close(cmd, true);
        }
        if !self.items.is_empty()
            && theme::cell(ui, &mut bar, "Open in chat", Kind::Secondary, font).clicked()
        {
            let _ = cmd.send(Command::OverlayToChat);
            to_chat = true;
        }
        theme::bar_switch(ui, &mut bar, &mut self.agent, "Let it use the app")
            .on_hover_text("WinAssist may read the window, click and type in it. Without this, a question about selected text is only answered.");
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

fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.into();
    }
    let cut: String = s.chars().take(max - 1).collect();
    format!("{}…", cut.trim_end())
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
