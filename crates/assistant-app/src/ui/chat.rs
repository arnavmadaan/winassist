//! The chat screen: header, conversation, text box, approvals and alarms.

use super::*;
use crate::theme::{self, Kind, Step, pal};
use crate::{icons, markdown};
use eframe::egui::{Align, Align2, FontId, Frame, Label, Layout, Margin, Sense, Stroke, vec2};

/// Text lines are easier to read when they don't run across a wide window.
const COLUMN: f32 = 720.0;

/// Things to try, shown in an empty chat. Clicking one sends it.
const IDEAS: [(&str, &str); 4] = [
    (icons::CHART_BAR, "What's using the most memory?"),
    (icons::MOON, "Switch to dark mode"),
    (icons::ALARM, "Remind me in 20 minutes to stretch"),
    (icons::MAGNIFYING_GLASS, "Find the PDFs in my Downloads"),
];

/// Lay `body` out in a centred column.
fn column<R>(ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let side = ((ui.available_width() - COLUMN) / 2.0).max(0.0) as i8 as f32;
    Frame::new()
        .inner_margin(Margin::symmetric(side as i8, 0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui)
        })
        .inner
}

impl App {
    pub(super) fn top_bar(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);
        ui.horizontal(|ui| {
            ui.set_height(38.0);
            ui.label(theme::icon(icons::STAR, 20.0, p.accent));
            ui.label(RichText::new("WinAssist").font(theme::display(17.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if theme::icon_button(ui, icons::GEAR_SIX, "Settings", Kind::Quiet, 34.0).clicked()
                {
                    self.open_settings();
                }
                if theme::icon_button(ui, icons::NOTE_PENCIL, "New chat", Kind::Quiet, 34.0)
                    .clicked()
                {
                    let _ = self.cmd.send(Command::NewChat);
                    self.remote.hub.publish(PcMsg::ChatCleared);
                    self.items.clear();
                    self.busy = false;
                }
                self.alarms_button(ui);
                // Whatever space is left shows the model, truncated if needed.
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(
                        Label::new(
                            RichText::new(&self.cfg.provider.model)
                                .size(12.5)
                                .color(p.muted),
                        )
                        .truncate(),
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

    fn alarms_button(&mut self, ui: &mut egui::Ui) {
        let upcoming = self.alarms.list();
        if upcoming.is_empty() {
            return;
        }
        let p = pal(ui);
        let name = format!("Alarms ({})", upcoming.len());
        let r = theme::icon_button(ui, icons::BELL, &name, Kind::Quiet, 34.0);
        ui.painter()
            .circle_filled(r.rect.center() + vec2(7.0, -7.0), 4.5, p.bg);
        ui.painter()
            .circle_filled(r.rect.center() + vec2(7.0, -7.0), 3.0, p.accent);
        egui::Popup::menu(&r)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(290.0);
                ui.label(RichText::new("Coming up").font(theme::semi(15.0)));
                for a in upcoming {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(a.next.format("%H:%M").to_string())
                                .font(theme::display(17.0)),
                        );
                        ui.vertical(|ui| {
                            ui.set_width(165.0);
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.add(Label::new(RichText::new(&a.label).size(13.5)).truncate());
                            let when = a.next.format("%a %d %b").to_string();
                            theme::note(
                                ui,
                                match a.repeat {
                                    assistant_tools::alarms::Repeat::Once => when,
                                    r => format!("{when} · {}", format!("{r:?}").to_lowercase()),
                                },
                            );
                        });
                        if theme::icon_button(ui, icons::X, "Cancel this alarm", Kind::Quiet, 28.0)
                            .clicked()
                        {
                            self.alarms.cancel(&a.id);
                        }
                    });
                }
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
                column(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 14.0;
                    ui.add_space(6.0);
                    let mut i = 0;
                    while i < self.items.len() {
                        if matches!(self.items[i], Item::Tool { .. }) {
                            // Steps in a row share one card.
                            let n = self.items[i..]
                                .iter()
                                .take_while(|t| matches!(t, Item::Tool { .. }))
                                .count();
                            steps(ui, i, &self.items[i..i + n]);
                            i += n;
                        } else {
                            message(ui, &self.items[i]);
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
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().size(15.0).color(pal(ui).accent));
                            ui.label(RichText::new("Working…").color(pal(ui).muted));
                        });
                    }
                    ui.add_space(6.0);
                });
            });
    }

    /// An empty chat: what this is and something to try.
    fn welcome(&mut self, ui: &mut egui::Ui) {
        let p = pal(ui);
        let mut pick = None;
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let content = 400.0;
                ui.add_space(((ui.available_height() - content) / 2.0).max(8.0));
                Frame::new()
                    .inner_margin(Margin::symmetric(
                        ((ui.available_width() - 460.0) / 2.0).clamp(8.0, 120.0) as i8,
                        0,
                    ))
                    .show(ui, |ui| {
                        ui.label(theme::icon(icons::STAR, 56.0, p.accent));
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("What should\nI do for you?").font(theme::display(30.0)),
                        );
                        let mut tip = format!(
                            "Press {} in any app to bring me up over it.",
                            self.cfg.overlay.hotkey
                        );
                        if self.voice_on() && !self.cfg.voice.hotkey.is_empty() {
                            tip += &format!(" {} lets you say it.", self.cfg.voice.hotkey);
                        }
                        ui.label(RichText::new(tip).color(p.muted));
                        ui.add_space(10.0);
                        ui.spacing_mut().item_spacing.y = 6.0;
                        for (glyph, text) in IDEAS {
                            if idea(ui, glyph, text).clicked() {
                                pick = Some(text);
                            }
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
        let p = pal(ui);
        let mic = self.voice_on();
        column(ui, |ui| {
            if mic {
                self.voice.status(ui, Target::Chat);
                if self.voice.active_for(Target::Chat)
                    && ui.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    self.voice.cancel();
                }
            }
            let id = egui::Id::unique("composer");
            let focused = ui.memory(|m| m.has_focus(id));
            Frame::new()
                .fill(p.surface)
                .stroke(Stroke::new(
                    if focused { 1.5 } else { 1.0 },
                    if focused { p.accent } else { p.line },
                ))
                .corner_radius(16.0)
                .inner_margin(Margin {
                    left: 14,
                    right: 7,
                    top: 7,
                    bottom: 7,
                })
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let buttons = if mic { 2.0 * 34.0 + 12.0 } else { 34.0 + 6.0 };
                        let w = ui.available_width() - buttons;
                        let edit = ui
                            .allocate_ui(vec2(w, 34.0), |ui| {
                                ui.set_width(w);
                                ScrollArea::vertical()
                                    .max_height(130.0)
                                    .stick_to_bottom(true)
                                    .show(ui, |ui| {
                                        ui.add(
                                            TextEdit::multiline(&mut self.input)
                                                .id(id)
                                                .frame(
                                                    Frame::NONE
                                                        .inner_margin(Margin::symmetric(0, 8)),
                                                )
                                                .hint_text("Ask WinAssist…")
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
                        let idle = self.settings.is_none()
                            && self.confirms.is_empty()
                            && self.fired.is_empty();
                        if idle && !edit.has_focus() && ui.memory(|m| m.focused().is_none()) {
                            edit.request_focus();
                        }
                        let enter = edit.has_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
                        // The buttons stay on the last line of a long message.
                        let drop = (edit.rect.height().min(130.0) - 34.0).max(0.0);
                        let low = |ui: &mut egui::Ui, add: &mut dyn FnMut(&mut egui::Ui)| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                ui.add_space(drop);
                                add(ui);
                            });
                        };
                        if mic {
                            low(ui, &mut |ui| self.voice.button(ui, Target::Chat, 34.0));
                        }
                        low(ui, &mut |ui| {
                            if self.busy {
                                if theme::icon_button(ui, icons::SQUARE, "Stop", Kind::Danger, 34.0)
                                    .clicked()
                                {
                                    let _ = self.cmd.send(Command::Stop);
                                }
                                return;
                            }
                            let ready = !self.input.trim().is_empty();
                            let kind = if ready {
                                Kind::Primary
                            } else {
                                Kind::Secondary
                            };
                            if theme::icon_button(ui, icons::ARROW_UP, "Send", kind, 34.0).clicked()
                                || enter
                            {
                                self.send();
                                edit.request_focus();
                            }
                        });
                    });
                });
        });
    }

    pub(super) fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some((req, _)) = self.confirms.front() else {
            return;
        };
        let mut decision = None;
        let dark = ctx.global_style().visuals.dark_mode;
        egui::Modal::new(egui::Id::unique("winassist-confirm"))
            .frame(theme::dialog(dark))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 88.0).min(420.0));
                let p = pal(ui);
                let risky = req.risk == Risk::Dangerous;
                approval_heading(ui, risky);
                ui.add_space(2.0);
                Frame::new()
                    .fill(if risky { p.danger_soft } else { p.accent_soft })
                    .corner_radius(10.0)
                    .inner_margin(Margin::symmetric(14, 12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(&req.summary).size(15.0));
                    });
                egui::CollapsingHeader::new(RichText::new("Details").size(13.0).color(p.muted))
                    .show(ui, |ui| {
                        ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                            ui.label(RichText::new(&req.tool).monospace().color(p.muted));
                            ui.label(
                                RichText::new(
                                    serde_json::to_string_pretty(&req.args).unwrap_or_default(),
                                )
                                .monospace(),
                            );
                        });
                    });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let half = vec2((ui.available_width() - 8.0) / 2.0, 40.0);
                    if theme::button_sized(ui, None, "Deny", Kind::Secondary, half).clicked()
                        || ui.input(|i| i.key_pressed(egui::Key::Escape))
                    {
                        decision = Some(false);
                    }
                    let yes = if risky { Kind::Danger } else { Kind::Primary };
                    if theme::button_sized(ui, None, "Allow", yes, half).clicked() {
                        decision = Some(true);
                    }
                });
                if self.confirms.len() > 1 {
                    theme::note(ui, format!("{} more waiting", self.confirms.len() - 1));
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
        let mut done = false;
        // Lime in both themes, so it is unmistakably not an approval.
        let frame = theme::dialog(false)
            .fill(theme::LIME)
            .stroke(Stroke::NONE)
            .inner_margin(Margin::same(24));
        egui::Modal::new(egui::Id::unique("winassist-alarm"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 96.0).min(320.0));
                let ink = theme::INK;
                ui.horizontal(|ui| {
                    ui.label(theme::icon(icons::ALARM, 18.0, ink));
                    ui.label(
                        RichText::new(if a.missed { "Missed alarm" } else { "Alarm" })
                            .font(theme::semi(14.5))
                            .color(ink),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(a.next.format("%a %d %b").to_string())
                                .size(13.5)
                                .color(ink),
                        );
                    });
                });
                ui.label(
                    RichText::new(a.next.format("%H:%M").to_string())
                        .font(theme::display(64.0))
                        .color(ink),
                );
                ui.label(RichText::new(&a.label).font(theme::semi(18.0)).color(ink));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let half = vec2((ui.available_width() - 8.0) / 2.0, 42.0);
                    if ink_button(ui, "Snooze 10 min", half, false).clicked() {
                        self.alarms.snooze(&a, 10);
                        done = true;
                    }
                    if ink_button(ui, "Dismiss", half, true).clicked() {
                        done = true;
                    }
                });
            });
        if done {
            self.fired.pop_front();
            ctx.request_repaint();
        }
    }
}

/// "Approve this action?" with its shield. Also used by the pop-up.
pub fn approval_heading(ui: &mut egui::Ui, risky: bool) {
    let p = pal(ui);
    ui.horizontal(|ui| {
        let (glyph, ink) = if risky {
            (icons::SHIELD_WARNING, p.danger)
        } else {
            (icons::QUESTION, p.accent)
        };
        ui.label(theme::icon(glyph, 22.0, ink));
        ui.label(
            RichText::new(if risky {
                "Approve this risky action?"
            } else {
                "Approve this action?"
            })
            .font(theme::semi(17.0)),
        );
    });
}

/// A button on the lime alarm card, whose colours don't follow the theme.
fn ink_button(ui: &mut egui::Ui, label: &str, size: egui::Vec2, solid: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    let (fill, ink) = if solid {
        (theme::INK, Color32::WHITE)
    } else {
        (Color32::TRANSPARENT, theme::INK)
    };
    let fill = if r.hovered() {
        fill.lerp_to_gamma(theme::INK.gamma_multiply(0.8), 0.2)
    } else {
        fill
    };
    ui.painter().rect(
        rect,
        10.0,
        fill,
        Stroke::new(1.5, theme::INK),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        theme::semi(14.0),
        ink,
    );
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    r
}

/// A suggestion in the empty chat.
fn idea(ui: &mut egui::Ui, glyph: &str, text: &str) -> egui::Response {
    let p = pal(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
    let (fill, line) = if r.hovered() || r.has_focus() {
        (p.accent_soft, p.accent)
    } else {
        (p.surface, p.line)
    };
    ui.painter().rect(
        rect,
        11.0,
        fill,
        Stroke::new(1.0, line),
        egui::StrokeKind::Inside,
    );
    let mid = rect.left_center();
    ui.painter().text(
        mid + vec2(24.0, 0.0),
        Align2::CENTER_CENTER,
        glyph,
        theme::icon_font(17.0),
        p.accent,
    );
    ui.painter().text(
        mid + vec2(46.0, 0.0),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(14.5),
        p.text,
    );
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    r
}

/// What the user said, in a blue bubble on the right.
fn bubble(ui: &mut egui::Ui, text: &str, device: Option<&str>) {
    ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
        Frame::new()
            .fill(theme::COBALT)
            .corner_radius(egui::CornerRadius {
                nw: 16,
                ne: 16,
                sw: 16,
                se: 5,
            })
            .inner_margin(Margin::symmetric(14, 9))
            .show(ui, |ui| {
                // Only as wide as the words.
                let max = ui.available_width() * 0.82;
                let words = ui.painter().layout(
                    text.into(),
                    egui::TextStyle::Body.resolve(ui.style()),
                    Color32::WHITE,
                    max,
                );
                let from = device.map_or(0.0, |d| 24.0 + 6.5 * d.chars().count() as f32);
                let w = words.size().x.max(from).min(max).ceil() + 1.0;
                ui.allocate_ui_with_layout(vec2(w, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(w);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    if let Some(d) = device {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let soft = Color32::from_white_alpha(205);
                            ui.label(theme::icon(icons::DEVICE_MOBILE, 12.0, soft));
                            ui.label(RichText::new(d).size(12.0).color(soft));
                        });
                    }
                    ui.label(RichText::new(text).color(Color32::WHITE));
                });
            });
    });
}

fn message(ui: &mut egui::Ui, it: &Item) {
    let p = pal(ui);
    match it {
        Item::User(t) => bubble(ui, t, None),
        Item::PhoneUser(t, device) => bubble(ui, t, Some(device)),
        Item::Assistant(t) => {
            ui.vertical(|ui| markdown::show(ui, t, 14.5));
        }
        Item::Error(e) => {
            Frame::new()
                .fill(p.danger_soft)
                .corner_radius(10.0)
                .inner_margin(Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    theme::message(ui, icons::WARNING, p.danger, e);
                });
        }
        Item::Notice(n) => theme::note(ui, n),
        Item::Tool { .. } => {}
    }
}

/// Consecutive steps in one card. Each opens to show what was asked and what
/// came back.
fn steps(ui: &mut egui::Ui, first: usize, items: &[Item]) {
    let p = pal(ui);
    Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(12.0)
        .inner_margin(Margin::symmetric(12, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 2.0;
            for (i, it) in items.iter().enumerate() {
                let Item::Tool {
                    name,
                    summary,
                    risk,
                    args,
                    status,
                    ..
                } = it
                else {
                    continue;
                };
                let id = ui.make_persistent_id(("step", first + i));
                let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
                let row = ui
                    .horizontal(|ui| {
                        ui.set_min_height(26.0);
                        theme::step_icon(
                            ui,
                            match status {
                                ToolStatus::Running => Step::Running,
                                ToolStatus::Ok(_) => Step::Ok,
                                ToolStatus::Failed(_) => Step::Failed,
                                ToolStatus::Denied => Step::Denied,
                            },
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let caret = if open {
                                icons::CARET_DOWN
                            } else {
                                icons::CARET_RIGHT
                            };
                            ui.label(theme::icon(caret, 11.0, p.muted));
                            if *risk == Risk::Dangerous {
                                theme::tag(ui, "Risky", p.danger, p.danger_soft);
                            }
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.add(
                                    Label::new(RichText::new(summary).size(13.5))
                                        .truncate()
                                        .selectable(false),
                                );
                            });
                        });
                    })
                    .response
                    .interact(Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                row.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, summary));
                if row.clicked() {
                    open = !open;
                    ui.data_mut(|d| d.insert_temp(id, open));
                }
                if open {
                    let result = match status {
                        ToolStatus::Ok(o) | ToolStatus::Failed(o) => {
                            o.chars().take(3000).collect::<String>()
                        }
                        ToolStatus::Denied => "You denied this action.".into(),
                        ToolStatus::Running => "Still running.".into(),
                    };
                    Frame::new()
                        .fill(p.raised)
                        .corner_radius(8.0)
                        .inner_margin(Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(summary);
                            ui.label(RichText::new(name).monospace().color(p.muted));
                            ui.label(RichText::new(args).monospace());
                            ui.separator();
                            ui.label(RichText::new(result).monospace());
                        });
                    ui.add_space(4.0);
                }
            }
        });
}
