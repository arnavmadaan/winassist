//! The chat screen: conversation, the bar, approvals and alarms.

use super::*;
use crate::markdown;
use crate::theme::{self, BLUE, Icon, Kind, RED, Step, pal};
use eframe::egui::{self, Align, Frame, Label, Layout, Margin, Rect, Sense, Vec2, pos2, vec2};

/// Height of the row at the top of every screen.
pub(super) const HEAD: f32 = 44.0;
/// Height of the bar with one line in it.
const BAR: f32 = 64.0;

/// Things to try, shown in an empty chat. Clicking one sends it.
const IDEAS: [&str; 4] = [
    "What's using the most memory?",
    "Switch to dark mode",
    "Remind me in 20 minutes to stretch",
    "Find the PDFs in my Downloads",
];

impl App {
    pub(super) fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), HEAD),
            Layout::right_to_left(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.add_space(12.0);
                if theme::quiet(ui, "Settings").clicked() {
                    self.open_settings();
                }
                if !self.items.is_empty() && theme::quiet(ui, "New chat").clicked() {
                    let _ = self.cmd.send(Command::NewChat);
                    self.remote.hub.publish(PcMsg::ChatCleared);
                    self.items.clear();
                    self.busy = false;
                }
                self.alarms_button(ui);
            },
        );
    }

    fn alarms_button(&mut self, ui: &mut egui::Ui) {
        let upcoming = self.alarms.list();
        if upcoming.is_empty() {
            return;
        }
        let name = format!("Alarms ({})", upcoming.len());
        let r = theme::quiet(ui, &name);
        egui::Popup::menu(&r)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                Frame::new()
                    .inner_margin(Margin::symmetric(8, 2))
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
        ScrollArea::vertical()
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                theme::column(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let mut i = 0;
                    while i < self.items.len() {
                        let steps = self.items[i..]
                            .iter()
                            .take_while(|it| matches!(it, Item::Tool { .. }))
                            .count();
                        if steps > 0 {
                            ui.add_space(6.0);
                            did(ui, i, &self.items[i..i + steps]);
                            i += steps;
                        } else {
                            item(ui, i, &self.items[i]);
                            i += 1;
                        }
                    }
                    let waiting = matches!(
                        self.items.last(),
                        Some(Item::Tool {
                            status: ToolStatus::Running,
                            ..
                        })
                    );
                    if self.busy && !self.live && !waiting {
                        ui.add_space(6.0);
                        theme::step_row(ui, "Working", Step::Running, None);
                    }
                    ui.add_space(28.0);
                });
            });
    }

    /// An empty chat: something to try, right above where you type.
    fn welcome(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);
        let mut pick = None;
        let h = ui.available_height();
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                theme::column(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    // Everything stands on the bar.
                    let id = ui.scope_id().with("welcome height");
                    let own = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(290.0);
                    ui.add_space((h - own - 16.0).max(0.0));
                    let top = ui.cursor().top();
                    let title = RichText::new("What can I do for you?").font(theme::semi(29.0));
                    ui.add(Label::new(title.color(p.ink)).selectable(false));
                    ui.add_space(4.0);
                    let mut tip = String::new();
                    if self.cfg.overlay.enabled {
                        tip = format!("{} brings me up in any app.", self.cfg.overlay.hotkey);
                    }
                    if self.voice_on() && !self.cfg.voice.hotkey.is_empty() {
                        tip += &format!(" {} lets you say it.", self.cfg.voice.hotkey);
                    }
                    if !tip.is_empty() {
                        theme::note(ui, tip.trim());
                    }
                    ui.add_space(14.0);
                    for text in IDEAS {
                        if idea(ui, text) {
                            pick = Some(text);
                        }
                    }
                    let now = ui.cursor().top() - top;
                    if (now - own).abs() > 0.5 {
                        ui.data_mut(|d| d.insert_temp(id, now));
                        ui.ctx().request_repaint();
                    }
                });
            });
        if let Some(t) = pick {
            let draft = std::mem::replace(&mut self.input, t.into());
            self.send();
            self.input = draft;
        }
    }

    pub(super) fn composer(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let mic = self.voice_on();
        if mic && self.voice.has_problem(Target::Chat) {
            theme::column(ui, |ui| self.voice.problem(ui, Target::Chat));
            ui.add_space(10.0);
        }
        let listening = mic && self.voice.active_for(Target::Chat);
        if listening && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.voice.cancel();
        }
        theme::bar(ui, BLUE, |ui| {
            if listening {
                let size = vec2(ui.available_width(), BAR);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                self.voice.listen(ui, rect, Target::Chat);
            } else {
                self.text_line(ui, mic);
            }
        });
    }

    /// The bar while it takes text.
    fn text_line(&mut self, ui: &mut egui::Ui, mic: bool) {
        let id = egui::Id::unique("composer");
        let start = ui.cursor().min;
        let full = ui.available_width();
        let buttons = if mic { 104.0 } else { 60.0 };
        let w = full - 22.0 - buttons - 4.0;
        let slot = Rect::from_min_size(start + vec2(22.0, 0.0), vec2(w, BAR));
        let font = theme::regular(18.0);
        let edit = ui
            .scope_builder(egui::UiBuilder::new().max_rect(slot), |ui| {
                ScrollArea::vertical()
                    .max_height(170.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.add(
                            TextEdit::multiline(&mut self.input)
                                .id(id)
                                .frame(Frame::NONE.inner_margin(Margin::symmetric(0, 21)))
                                .font(font.clone())
                                .text_color(Color32::WHITE)
                                .hint_text(
                                    RichText::new("Tell me what to do")
                                        .font(font)
                                        .color(theme::veil(0.86)),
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
        // Keep the cursor in the bar so you can just start typing.
        let idle = self.settings.is_none() && self.confirms.is_empty() && self.fired.is_empty();
        if idle && !edit.has_focus() && ui.memory(|m| m.focused().is_none()) {
            edit.request_focus();
        }
        let enter =
            edit.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
        let h = edit.rect.height().clamp(BAR, 170.0);
        let all = Rect::from_min_size(start, vec2(full, h));
        ui.advance_cursor_after_rect(all);
        // The buttons stay at the last line of a long message.
        let end = Rect::from_center_size(
            all.right_bottom() - vec2(32.0, BAR / 2.0),
            Vec2::splat(44.0),
        );
        if mic {
            let rect = end.translate(vec2(-48.0, 0.0));
            self.voice.button(ui, rect, Target::Chat);
        }
        if self.busy {
            if theme::round(ui, end, Icon::Stop, "Stop", Kind::OnBar).clicked() {
                let _ = self.cmd.send(Command::Stop);
            }
            return;
        }
        if theme::round(ui, end, Icon::Up, "Send", Kind::OnBar).clicked() || enter {
            self.send();
            edit.request_focus();
        }
    }

    pub(super) fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some((req, _)) = self.confirms.front() else {
            return;
        };
        let mut decision = None;
        let waiting = self.confirms.len() - 1;
        let color = if req.risk == Risk::Dangerous {
            RED
        } else {
            BLUE
        };
        let room = ctx.content_rect().height() * 0.3;
        theme::dock(ctx, "winassist-confirm", color, |ui| {
            approval(
                ui,
                &req.tool,
                &req.summary,
                req.risk == Risk::Dangerous,
                room,
            );
            theme::more(ui, "Details", Color32::WHITE, |ui| {
                ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(&req.tool).monospace());
                    let args = serde_json::to_string_pretty(&req.args).unwrap_or_default();
                    ui.label(RichText::new(args).monospace());
                });
            });
            if waiting > 0 {
                ui.label(RichText::new(format!("{waiting} more after this")).size(15.0));
            }
            decision = theme::two_answers(ui, "Deny", "Allow");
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
        theme::dock(ctx, "winassist-alarm", BLUE, |ui| {
            let line = |text: String, font| Label::new(RichText::new(text).font(font)).wrap();
            let mut what = a.next.format("%a %d %b").to_string();
            if a.missed {
                what = format!("Missed, {what}");
            }
            ui.add(line(what, theme::regular(15.0)));
            ui.spacing_mut().item_spacing.y = 0.0;
            let time = a.next.format("%H:%M").to_string();
            ui.add(line(time, theme::semi(76.0)));
            ui.add(line(a.label.clone(), theme::semi(22.0)));
            ui.add_space(6.0);
            answer = theme::two_answers(ui, "Snooze 10 min", "Dismiss");
        });
        if answer == Some(false) {
            self.alarms.snooze(&a, 10);
        }
        if answer.is_some() {
            self.fired.pop_front();
            ctx.request_repaint();
        }
    }
}

/// The words of an approval, on the bar. Also used by the pop-up.
pub fn approval(ui: &mut egui::Ui, tool: &str, summary: &str, risky: bool, room: f32) {
    let ask = match (tool, risky) {
        ("screen_screenshot", _) => "Can I take a screenshot?",
        (_, true) => "This one is risky. Is it OK?",
        _ => "Is this OK?",
    };
    ui.label(RichText::new(ask).size(15.0));
    ScrollArea::vertical()
        .id_salt("summary")
        .max_height(room.max(80.0))
        .show(ui, |ui| {
            let summary = RichText::new(summary).font(theme::semi(21.0));
            ui.add(Label::new(summary).wrap().selectable(true));
        });
}

/// Something to try: plain text until you point at it. True when pressed.
fn idea(ui: &mut egui::Ui, text: &str) -> bool {
    let p = pal(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
    let over = r.hovered() || r.has_focus();
    if over {
        ui.painter()
            .rect_filled(rect.expand2(vec2(14.0, 0.0)), 12.0, p.hover);
        let at = pos2(rect.right() - 8.0, rect.center().y);
        theme::icon(ui.painter(), at, 17.0, Icon::Right, p.ink);
    }
    ui.painter().text(
        rect.left_center(),
        egui::Align2::LEFT_CENTER,
        text,
        theme::regular(17.0),
        p.ink,
    );
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn item(ui: &mut egui::Ui, i: usize, it: &Item) {
    match it {
        Item::User(t) => {
            ui.add_space(if i == 0 { 10.0 } else { 34.0 });
            theme::request(ui, t);
        }
        Item::PhoneUser(t, device) => {
            ui.add_space(if i == 0 { 10.0 } else { 34.0 });
            theme::note(ui, format!("From {device}"));
            theme::request(ui, t);
        }
        Item::Assistant(t) => {
            ui.add_space(10.0);
            ui.scope(|ui| markdown::show(ui, t, 16.5));
        }
        Item::Error(e) => {
            ui.add_space(10.0);
            theme::alert(ui, e);
        }
        Item::Notice(n) => {
            ui.add_space(14.0);
            theme::note(ui, n);
        }
        Item::Tool { .. } => {}
    }
}

/// Whether something is unfolded, and how to change that.
fn fold(ui: &egui::Ui, key: impl egui::AsIdSalt) -> (egui::Id, bool) {
    let id = ui.make_persistent_id(key);
    (id, ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false))
}

fn state(it: &Item) -> Step {
    match it {
        Item::Tool { status, .. } => match status {
            ToolStatus::Running => Step::Running,
            ToolStatus::Ok(_) => Step::Ok,
            ToolStatus::Failed(_) => Step::Failed,
            ToolStatus::Denied => Step::Denied,
        },
        _ => Step::Ok,
    }
}

/// What was done, one after the other. Several steps fold into one line, but
/// one that failed or was denied always shows.
fn did(ui: &mut egui::Ui, first: usize, steps: &[Item]) {
    let mut all = true;
    if steps.len() > 1 {
        let (id, open) = fold(ui, ("steps", first));
        all = open;
        let running = steps.iter().find(|s| state(s) == Step::Running);
        let (text, sign) = match running {
            Some(Item::Tool { summary, .. }) => (summary.clone(), Step::Running),
            _ => (format!("{} steps", steps.len()), Step::Ok),
        };
        if theme::step_row(ui, &text, sign, Some(open)).clicked() {
            ui.data_mut(|d| d.insert_temp(id, !open));
        }
    }
    for (n, s) in steps.iter().enumerate() {
        let bad = matches!(state(s), Step::Failed | Step::Denied);
        if all || bad {
            step(ui, first + n, s);
        }
    }
}

/// One step. It opens to show what was asked and what came back.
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
    let (id, open) = fold(ui, ("step", i));
    if theme::step_row(ui, summary, state(it), Some(open)).clicked() {
        ui.data_mut(|d| d.insert_temp(id, !open));
    }
    if !open {
        return;
    }
    let result = match status {
        ToolStatus::Ok(o) | ToolStatus::Failed(o) => o.chars().take(3000).collect::<String>(),
        ToolStatus::Denied => "You denied this action.".into(),
        ToolStatus::Running => "Still running.".into(),
    };
    ui.add_space(4.0);
    theme::well(ui, |ui| {
        ui.label(summary);
        let risky = if *risk == Risk::Dangerous {
            ", risky"
        } else {
            ""
        };
        let what = format!("{name}{risky}");
        ui.label(RichText::new(what).monospace().color(p.muted));
        ui.label(RichText::new(args).monospace());
        ui.label(RichText::new(result).monospace());
    });
    ui.add_space(8.0);
}
