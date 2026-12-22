//! The chat screen: header, conversation, text box, approvals and alarms.

use super::*;
use crate::markdown;
use crate::theme::{self, Arrow, COBALT, CORAL, INK, Kind, PAD, Step, WALL, pal};
use eframe::egui::{self, Align2, Frame, Label, Margin, Rangef, Rect, Sense, Vec2, pos2, vec2};

/// Height of the bar at the top of every screen.
pub(super) const HEAD: f32 = 46.0;
/// Height of the bar at the bottom.
pub(super) const FOOT: f32 = 70.0;

/// Things to try, shown in an empty chat. Clicking one sends it.
const IDEAS: [&str; 4] = [
    "What's using the most memory?",
    "Switch to dark mode",
    "Remind me in 20 minutes to stretch",
    "Find the PDFs in my Downloads",
];

/// Where the mark is cast into the wall of an empty chat: larger than fits.
pub(super) fn mark_place(win: Rect) -> Rect {
    let size = (win.height() * 0.95).min(win.width() * 1.25);
    let c = pos2(
        win.left() + (win.width() * 0.68).max(win.width() - size * 0.42),
        win.top() + win.height() * 0.41,
    );
    Rect::from_center_size(c, Vec2::splat(size))
}

/// The bar at the top: a wall under it, a sign at its corner, a name. Returns
/// what is left of it, for cells at the right end, and where the name ends.
pub(super) fn header(ui: &mut egui::Ui) -> Rect {
    let size = vec2(ui.available_width(), HEAD + WALL);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    theme::hline(ui, rect.x_range(), rect.bottom());
    rect.with_max_y(rect.bottom() - WALL)
}

pub(super) fn heading(ui: &egui::Ui, bar: Rect, text: &str, ink: Color32) -> Rect {
    ui.painter().with_clip_rect(bar).text(
        bar.left_center() + vec2(16.0, 0.0),
        Align2::LEFT_CENTER,
        text,
        theme::display(17.0),
        ink,
    )
}

impl App {
    pub(super) fn top_bar(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);
        let mut bar = header(ui);
        let corner = Rect::from_min_size(bar.min, Vec2::splat(HEAD));
        theme::slab(ui.painter(), corner, COBALT);
        theme::mark(ui.painter(), corner.center(), 30.0, Color32::WHITE);
        bar.min.x += HEAD;
        let font = theme::semi(14.5);
        if theme::cell(ui, &mut bar, "Settings", Kind::Secondary, font.clone()).clicked() {
            self.open_settings();
        }
        if theme::cell(ui, &mut bar, "New chat", Kind::Secondary, font).clicked() {
            let _ = self.cmd.send(Command::NewChat);
            self.remote.hub.publish(PcMsg::ChatCleared);
            self.items.clear();
            self.busy = false;
        }
        self.alarms_button(ui, &mut bar);
        let name = heading(ui, bar, "WinAssist", p.ink);
        // Whatever space is left shows the model, truncated if needed.
        let rest = Rect::from_min_max(
            pos2(name.right() + 12.0, bar.center().y - 9.0),
            pos2(bar.right() - 10.0, bar.center().y + 10.0),
        );
        if rest.width() > 40.0 {
            let model = RichText::new(&self.cfg.provider.model)
                .size(13.0)
                .color(p.muted);
            ui.scope_builder(egui::UiBuilder::new().max_rect(rest), |ui| {
                ui.add(Label::new(model).truncate()).on_hover_text(format!(
                    "{} · {}\nTokens this session: {} in / {} out",
                    self.cfg.provider.kind.label(),
                    self.cfg.provider.model,
                    self.tokens.0,
                    self.tokens.1
                ))
            });
        }
    }

    fn alarms_button(&mut self, ui: &mut egui::Ui, bar: &mut Rect) {
        let upcoming = self.alarms.list();
        if upcoming.is_empty() {
            return;
        }
        let name = format!("Alarms ({})", upcoming.len());
        let r = theme::cell(ui, bar, &name, Kind::Secondary, theme::semi(14.5));
        egui::Popup::menu(&r)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                Frame::new()
                    .inner_margin(Margin::symmetric(PAD as i8, 0))
                    .show(ui, |ui| {
                        ui.set_width(300.0);
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for a in upcoming {
                            let when = a.next.format("%H:%M, %a %d %b").to_string();
                            let when = match a.repeat {
                                assistant_tools::alarms::Repeat::Once => when,
                                r => format!("{when}, {}", format!("{r:?}").to_lowercase()),
                            };
                            if theme::entry(ui, &a.label, &when, "Cancel") {
                                self.alarms.cancel(&a.id);
                            }
                        }
                    });
            });
    }

    pub(super) fn transcript(&mut self, ui: &mut egui::Ui) {
        if self.items.is_empty() && !self.busy {
            return self.welcome(ui);
        }
        let request = |i: &Item| matches!(i, Item::User(_) | Item::PhoneUser(..));
        let latest = self.items.iter().rposition(request);
        ScrollArea::vertical()
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let mut asked = false;
                for (i, it) in self.items.iter().enumerate() {
                    // The line stops at the last thing said about a request.
                    let last = match self.items.get(i + 1) {
                        Some(next) => request(next),
                        None => !self.busy || self.live,
                    };
                    asked |= request(it);
                    item(ui, i, it, latest == Some(i), asked.then_some(last));
                }
                let waiting = matches!(
                    self.items.last(),
                    Some(Item::Tool {
                        status: ToolStatus::Running,
                        ..
                    })
                );
                if self.busy && !self.live && !waiting {
                    theme::roller(ui, "Working");
                }
                ui.add_space(24.0);
            });
    }

    /// An empty chat: the mark cast into the wall, and something to try.
    fn welcome(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);
        let mut pick = None;
        const ROW: f32 = 43.0;
        let (w, h) = (ui.available_width(), ui.available_height());
        let size = (w * 0.115).min(h * 0.13).clamp(38.0, 104.0).round();
        let title = theme::poured(ui, "What\nshould\nI do?", size);
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let mut tip = format!("{} brings me up over any app.", self.cfg.overlay.hotkey);
                if self.voice_on() && !self.cfg.voice.hotkey.is_empty() {
                    tip += &format!(" {} lets you say it.", self.cfg.voice.hotkey);
                }
                let tip = ui
                    .painter()
                    .layout(tip, theme::semi(14.5), p.ink, (w * 0.46).max(200.0));
                let top = ui.cursor().min;
                let tip_h = 16.0 + tip.size().y;
                let block = title.size().y + 26.0 + WALL + ROW * IDEAS.len() as f32;
                let gap = (h - tip_h - block).max(20.0);
                ui.painter().galley(top + vec2(PAD, 16.0), tip, p.ink);
                ui.painter()
                    .galley(top + vec2(PAD - 2.0, tip_h + gap), title.clone(), p.ink);
                ui.add_space(tip_h + gap + title.size().y + 26.0);
                let y = ui.cursor().top() + WALL;
                theme::hline(ui, Rangef::new(top.x, top.x + w), y);
                ui.add_space(WALL);
                for (i, text) in IDEAS.into_iter().enumerate() {
                    let (rect, _) = ui.allocate_exact_size(vec2(w, ROW), Sense::hover());
                    let cell = rect.with_max_y(rect.bottom() - 2.0);
                    if i + 1 < IDEAS.len() {
                        theme::hline(ui, rect.x_range(), rect.bottom());
                    }
                    if theme::block(ui, cell, text, Kind::Secondary, theme::semi(16.0)).clicked() {
                        pick = Some(text);
                    }
                }
            });
        if let Some(t) = pick {
            let draft = std::mem::replace(&mut self.input, t.into());
            self.send();
            self.input = draft;
        }
    }

    pub(super) fn composer(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);
        let mic = self.voice_on();
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        if mic {
            self.voice.status(ui, Target::Chat);
            if self.voice.active_for(Target::Chat) && ui.input(|i| i.key_pressed(egui::Key::Escape))
            {
                self.voice.cancel();
            }
        }
        let id = egui::Id::unique("composer");
        let back = ui.painter().add(egui::Shape::Noop);
        let start = ui.cursor().min;
        let full = ui.available_width();
        let speak = if mic {
            theme::cell_width(ui, "Speak", theme::semi(15.0)) + WALL
        } else {
            0.0
        };
        let w = full - PAD - speak - FOOT - 8.0;
        let slot = Rect::from_min_size(start + vec2(PAD, 0.0), vec2(w, FOOT));
        let edit = ui
            .scope_builder(egui::UiBuilder::new().max_rect(slot), |ui| {
                ui.visuals_mut().text_cursor.stroke = egui::Stroke::new(WALL, p.on_ink);
                ui.visuals_mut().weak_text_color = Some(p.muted_on_ink);
                ScrollArea::vertical()
                    .max_height(170.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.add(
                            TextEdit::multiline(&mut self.input)
                                .id(id)
                                .frame(Frame::NONE.inner_margin(Margin::symmetric(0, 24)))
                                .font(theme::semi(18.0))
                                .text_color(p.on_ink)
                                .hint_text(
                                    RichText::new("Tell it what to do").font(theme::semi(18.0)),
                                )
                                .desired_rows(1)
                                .desired_width(w)
                                // Plain Enter sends, so it must not add a line first.
                                .return_key(egui::KeyboardShortcut::new(
                                    egui::Modifiers::SHIFT,
                                    egui::Key::Enter,
                                )),
                        )
                    })
                    .inner
            })
            .inner;
        // Keep the cursor in the composer so you can just start typing.
        let idle = self.settings.is_none() && self.confirms.is_empty() && self.fired.is_empty();
        if idle && !edit.has_focus() && ui.memory(|m| m.focused().is_none()) {
            edit.request_focus();
        }
        let enter =
            edit.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
        let h = edit.rect.height().clamp(FOOT, 170.0);
        let bar = Rect::from_min_size(start, vec2(full, h));
        ui.painter()
            .set(back, theme::slab_shape(ui.ctx(), bar, p.ink));
        ui.advance_cursor_after_rect(bar);
        let end = bar.with_min_x(bar.right() - FOOT);
        if mic {
            let rect = Rect::from_min_max(
                pos2(end.left() - speak + WALL, bar.top()),
                end.left_bottom(),
            );
            let wall = rect.translate(vec2(-WALL, 0.0));
            ui.painter().rect_filled(
                wall.with_max_x(rect.left()),
                0.0,
                p.muted_on_ink.gamma_multiply(0.5),
            );
            self.voice.cell(
                ui,
                rect.with_max_x(rect.right() - WALL),
                Target::Chat,
                Kind::Ink,
            );
        }
        if self.busy {
            if theme::block(ui, end, "Stop", Kind::Danger, theme::semi(16.0)).clicked() {
                let _ = self.cmd.send(Command::Stop);
            }
            return;
        }
        if theme::sign(ui, end, Arrow::Up, "Send", Kind::Primary).clicked() || enter {
            self.send();
            edit.request_focus();
        }
    }

    pub(super) fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some((req, _)) = self.confirms.front() else {
            return;
        };
        let mut decision = None;
        let risky = req.risk == Risk::Dangerous;
        let (paint, ink) = approval_paint(risky);
        let win = ctx.content_rect();
        theme::rise(ctx, "winassist-confirm", paint, None, |ui| {
            Frame::new()
                .inner_margin(Margin::symmetric(PAD as i8, 18))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let v = ui.visuals_mut();
                    v.override_text_color = Some(ink);
                    // The little triangle at Details.
                    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered] {
                        w.fg_stroke.color = ink;
                    }
                    ui.spacing_mut().item_spacing.y = 8.0;
                    ui.label(RichText::new(approval_title(risky)).font(theme::semi(16.0)));
                    let space = vec2(ui.available_width(), (win.height() * 0.28).max(80.0));
                    let g = theme::pour(ui, &req.summary, space, (20.0, 56.0));
                    let (rect, _) = ui.allocate_exact_size(
                        vec2(space.x, g.size().y.max(win.height() * 0.16)),
                        Sense::hover(),
                    );
                    theme::words(ui, rect.min, g, ink);
                    egui::CollapsingHeader::new(RichText::new("Details").font(theme::semi(15.0)))
                        .show(ui, |ui| {
                            ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new(&req.tool).monospace());
                                ui.label(
                                    RichText::new(
                                        serde_json::to_string_pretty(&req.args).unwrap_or_default(),
                                    )
                                    .monospace(),
                                );
                            });
                        });
                    if self.confirms.len() > 1 {
                        let more = format!("{} more waiting", self.confirms.len() - 1);
                        ui.label(RichText::new(more).font(theme::semi(15.0)));
                    }
                });
            decision = theme::two_answers(ui, ink, "Deny", "Allow", 88.0);
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                decision = Some(false);
            }
        });
        if let Some(d) = decision
            && let Some((_, id)) = self.confirms.pop_front()
            && let Some(r) = self.remote.hub.approvals.resolve(id, d, "Desktop")
        {
            self.remote.hub.publish(r);
        }
    }

    pub(super) fn alarm_dialog(&mut self, ctx: &egui::Context) {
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
        let mut answer = None;
        let win = ctx.content_rect();
        // Lime and the whole window, so it is unmistakably not an approval.
        theme::rise(
            ctx,
            "winassist-alarm",
            theme::LIME,
            Some(win.height()),
            |ui| {
                let (w, foot) = (win.width(), 92.0);
                let (bar, _) = ui.allocate_exact_size(vec2(w, HEAD + WALL), Sense::hover());
                let y = bar.bottom() - WALL..=bar.bottom();
                ui.painter()
                    .rect_filled(Rect::from_x_y_ranges(bar.x_range(), y), 0.0, INK);
                let corner = Rect::from_min_size(bar.min, vec2(HEAD, HEAD + WALL));
                ui.painter().rect_filled(corner, 0.0, INK);
                theme::mark(ui.painter(), corner.center(), 30.0, theme::LIME);
                let what = if a.missed { "Missed alarm" } else { "Alarm" };
                heading(ui, bar.with_min_x(corner.right()), what, INK);
                ui.painter().text(
                    bar.right_center() - vec2(PAD, 0.0),
                    Align2::RIGHT_CENTER,
                    a.next.format("%a %d %b").to_string(),
                    theme::semi(14.5),
                    INK,
                );
                let label = theme::pour(ui, &a.label, vec2(w - 2.0 * PAD, 96.0), (18.0, 44.0));
                let body = win.height() - bar.height() - foot;
                let (rect, _) = ui.allocate_exact_size(vec2(w, body), Sense::hover());
                let lh = label.size().y;
                let digits = Rect::from_min_max(
                    rect.min + vec2(PAD, 20.0),
                    pos2(rect.right() - PAD, rect.bottom() - lh - 34.0),
                );
                let (hours, minutes) = (
                    a.next.format("%H").to_string(),
                    a.next.format("%M").to_string(),
                );
                theme::digits(ui, digits, &[&hours, &minutes], INK);
                theme::words(
                    ui,
                    pos2(rect.left() + PAD, rect.bottom() - lh - 18.0),
                    label,
                    INK,
                );
                answer = theme::two_answers(ui, INK, "Snooze 10 min", "Dismiss", foot);
            },
        );
        if answer == Some(false) {
            self.alarms.snooze(&a, 10);
        }
        if answer.is_some() {
            self.fired.pop_front();
            ctx.request_repaint();
        }
    }
}

/// Paint and text colour of an approval. Also used by the pop-up.
pub fn approval_paint(risky: bool) -> (Color32, Color32) {
    if risky {
        (CORAL, INK)
    } else {
        (COBALT, Color32::WHITE)
    }
}

pub fn approval_title(risky: bool) -> &'static str {
    if risky {
        "Approve this risky action?"
    } else {
        "Approve this action?"
    }
}

/// What the user said, on a blue slab across the window. The latest is poured
/// as large as it goes.
fn request(ui: &mut egui::Ui, i: usize, text: &str, device: Option<&str>, latest: bool) {
    let w = ui.available_width();
    let space = w - theme::BESIDE - PAD;
    let big = latest && text.chars().count() <= 140;
    let g = if big {
        theme::pour(ui, text, vec2(space, 190.0), (24.0, 64.0))
    } else {
        ui.painter().layout(
            text.into(),
            theme::semi(18.0),
            Color32::WHITE,
            space.min(760.0),
        )
    };
    let pad = if big { 18.0 } else { 12.0 };
    let from = if device.is_some() { 20.0 } else { 0.0 };
    let size = vec2(w, g.size().y + 2.0 * pad + from);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let t = if latest {
        theme::landing(ui, egui::Id::unique(("request", i, text)))
    } else {
        1.0
    };
    theme::slab(ui.painter(), rect.with_max_x(rect.left() + w * t), COBALT);
    if let Some(d) = device {
        ui.painter().text(
            rect.min + vec2(theme::BESIDE, pad - 2.0),
            Align2::LEFT_TOP,
            format!("From {d}"),
            theme::semi(13.5),
            Color32::WHITE,
        );
    }
    let at = rect.min + vec2(theme::BESIDE, pad + from);
    theme::words(ui, at, g, Color32::WHITE);
}

/// `last`: is this the end of the line? None when nothing was asked yet.
fn item(ui: &mut egui::Ui, i: usize, it: &Item, latest: bool, last: Option<bool>) {
    let p = pal(ui);
    let under = ui.painter().add(egui::Shape::Noop);
    let rect = match it {
        Item::User(t) => return request(ui, i, t, None, latest),
        Item::PhoneUser(t, device) => return request(ui, i, t, Some(device), latest),
        Item::Tool { .. } => return step(ui, i, it),
        Item::Error(e) => return theme::alert(ui, e),
        Item::Assistant(t) => theme::beside(ui, (15, 24), |ui| markdown::show(ui, t, 16.0)).1,
        Item::Notice(n) => {
            theme::beside(ui, (11, 11), |ui| {
                ui.label(RichText::new(n).font(theme::semi(14.0)).color(p.muted))
            })
            .1
        }
    };
    match last {
        Some(false) => {
            ui.painter()
                .set(under, theme::line_shape(rect.left(), rect.y_range()));
        }
        Some(true) => theme::terminus(ui.painter(), rect.left(), rect.top()),
        None => {}
    }
}

/// One step on the line. It opens to show what was asked and what came back.
fn step(ui: &mut egui::Ui, i: usize, it: &Item) {
    let Item::Tool {
        name,
        summary,
        risk,
        args,
        status,
        ..
    } = it
    else {
        return;
    };
    let p = pal(ui);
    let id = ui.make_persistent_id(("step", i));
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let s = match status {
        ToolStatus::Running => Step::Running,
        ToolStatus::Ok(_) => Step::Ok,
        ToolStatus::Failed(_) => Step::Failed,
        ToolStatus::Denied => Step::Denied,
    };
    let risky = *risk == Risk::Dangerous;
    let row = theme::step_row(ui, summary, risky, s, Some(open), 44.0)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if row.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    if !open {
        return;
    }
    let result = match status {
        ToolStatus::Ok(o) | ToolStatus::Failed(o) => o.chars().take(3000).collect::<String>(),
        ToolStatus::Denied => "You denied this action.".into(),
        ToolStatus::Running => "Still running.".into(),
    };
    let under = ui.painter().add(egui::Shape::Noop);
    let (_, rect) = theme::beside(ui, (12, 16), |ui| {
        ui.label(summary);
        ui.label(RichText::new(name).monospace().color(p.muted));
        ui.label(RichText::new(args).monospace());
        ui.label(RichText::new(result).monospace());
    });
    ui.painter().set(
        under,
        vec![
            egui::Shape::rect_filled(rect.with_min_x(rect.left() + 48.0), 0.0, p.field),
            theme::line_shape(rect.left(), rect.y_range()),
        ],
    );
    theme::hline(ui, rect.x_range(), rect.bottom());
    theme::line(
        ui.painter(),
        rect.left(),
        Rangef::new(rect.bottom() - WALL, rect.bottom()),
    );
}
