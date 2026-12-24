//! The Settings screen and the "Pair a phone" dialog.

use super::chat::HEAD;
use super::*;
use crate::release_ui;
use crate::theme::{self, BLUE, Icon, Kind, pal};
use assistant_core::llm::check_address;
use eframe::egui::{Frame, Margin, Rect, Sense, Vec2, pos2, vec2};

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Tab {
    #[default]
    Model,
    Voice,
    PopUp,
    Phone,
    Safety,
    General,
}

const TABS: [(Tab, &str); 6] = [
    (Tab::Model, "Model"),
    (Tab::Voice, "Voice"),
    (Tab::PopUp, "Pop-up"),
    (Tab::Phone, "Phone"),
    (Tab::Safety, "Safety"),
    (Tab::General, "General"),
];

/// Is there anything to save?
fn dirty(d: &SettingsDraft, cfg: &Config) -> bool {
    !d.key_input.trim().is_empty()
        || !d.voice_key.trim().is_empty()
        || !d.token_input.trim().is_empty()
        || serde_json::to_value(&d.cfg).ok() != serde_json::to_value(cfg).ok()
}

fn tab_button(ui: &mut egui::Ui, name: &str, on: bool) -> bool {
    let p = pal(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
    let ink = if on || r.hovered() || r.has_focus() {
        let fill = if on { p.ink } else { p.muted };
        ui.painter().rect_filled(rect, 0.0, fill);
        if on {
            theme::sink(ui.painter(), rect.with_max_y(rect.bottom() - theme::WALL));
        }
        p.on_ink
    } else {
        p.ink
    };
    ui.painter().text(
        rect.left_center() + vec2(16.0, -1.0),
        egui::Align2::LEFT_CENTER,
        name,
        theme::semi(15.5),
        ink,
    );
    theme::floor(ui, rect);
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, name));
    r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Short, to fit the save bar.
fn check_addresses(cfg: &Config) -> Result<(), String> {
    let v = &cfg.voice;
    let voice = v.service == SpeechService::Custom && !v.base_url.trim().is_empty();
    if check_address(&cfg.provider.base_url).is_err() {
        Err("The model's Address must be a web address, starting with https://".into())
    } else if voice && check_address(&v.base_url).is_err() {
        Err("The Voice address must be a web address, starting with https://".into())
    } else {
        Ok(())
    }
}

/// A password field with a save button beside it. True when it was pressed.
fn key_field(ui: &mut egui::Ui, value: &mut String, hint: &str, save: &str) -> bool {
    let text = theme::text_box(value).password(true).hint_text(hint);
    theme::text_and_button(ui, text, save) && !value.trim().is_empty()
}

impl App {
    pub(super) fn settings_screen(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let p = pal(ui);
        let mut open = true;
        let mut save = false;
        let mut pair_clicked = false;
        let Some(mut d) = self.settings.take() else {
            return;
        };
        let changed = dirty(&d, &self.cfg);
        let bare = || Frame::NONE;
        egui::Panel::top("settings-top")
            .show_separator_line(false)
            .frame(bare())
            .show(ui, |ui| {
                let size = vec2(ui.available_width(), HEAD);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                let at = Rect::from_min_size(rect.min, Vec2::splat(HEAD - theme::WALL));
                if theme::block(ui, at, Icon::Back, "Back to chat", Kind::Quiet).clicked() {
                    open = false;
                }
                theme::side(ui, at.translate(vec2(at.width(), 0.0)));
                ui.painter().text(
                    pos2(at.right() + 19.0, at.center().y),
                    egui::Align2::LEFT_CENTER,
                    "Settings",
                    theme::display(17.0),
                    p.ink,
                );
                theme::floor(ui, rect);
            });
        // The bar is only here when there is something to save.
        if changed || !d.status.is_empty() {
            egui::Panel::bottom("settings-save")
                .show_separator_line(false)
                .frame(bare())
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    if !changed {
                        theme::column(ui, |ui| {
                            ui.add_space(8.0);
                            ui.label(&d.status);
                            ui.add_space(16.0);
                        });
                        return;
                    }
                    theme::bar(ui, BLUE, |ui| {
                        let size = vec2(ui.available_width(), theme::BAR);
                        let (mut bar, _) = ui.allocate_exact_size(size, Sense::hover());
                        let mut press = |label: &str, kind| {
                            let w = theme::button_width(ui, label) + 22.0;
                            let rect = bar.with_min_x(bar.right() - w);
                            bar.max.x -= w;
                            let hit = theme::button_at(ui, rect, label, kind, theme::semi(16.0));
                            theme::side(ui, rect);
                            hit.clicked()
                        };
                        save = press("Save", Kind::OnBar);
                        if press("Discard", Kind::OnBarQuiet) {
                            open = false;
                        }
                        let text = if d.status.is_empty() {
                            "Save your changes?"
                        } else {
                            &d.status
                        };
                        let room = bar.width() - 2.0 * theme::PAD;
                        let g = ui.painter().layout(
                            text.into(),
                            theme::regular(16.0),
                            Color32::WHITE,
                            room,
                        );
                        let at = pos2(bar.left() + theme::PAD, bar.center().y - g.size().y / 2.0);
                        ui.painter().galley(at, g, Color32::WHITE);
                    });
                });
        }
        // Narrow windows get narrower tabs.
        let wide = ui.available_width() > 500.0;
        let (tabs, gap) = if wide { (142.0, 24i8) } else { (100.0, 14i8) };
        egui::Panel::left("settings-tabs")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(tabs)
            .frame(Frame::new().inner_margin(Margin {
                right: theme::WALL as i8,
                ..Margin::ZERO
            }))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let all = ui.max_rect();
                theme::side(
                    ui,
                    all.with_min_x(all.right())
                        .with_max_x(all.right() + theme::WALL),
                );
                for (tab, name) in TABS {
                    if tab_button(ui, name, d.tab == tab) {
                        d.tab = tab;
                        d.status.clear();
                    }
                }
            });
        egui::CentralPanel::default().frame(bare()).show(ui, |ui| {
            ScrollArea::vertical()
                .id_salt(d.tab as u8)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    // A readable width.
                    ui.set_max_width(ui.available_width().min(580.0));
                    Frame::new()
                        .inner_margin(Margin {
                            left: gap,
                            right: 24,
                            top: 20,
                            bottom: 0,
                        })
                        .show(ui, |ui| {
                            // Each tab remembers its own unfolded parts.
                            ui.push_id(d.tab as u8, |ui| match d.tab {
                                Tab::Model => self.model(ui, &mut d),
                                Tab::Voice => voice(ui, &mut d),
                                Tab::PopUp => self.on_screen(ui, &mut d),
                                Tab::Phone => pair_clicked = self.phone(ui, &mut d),
                                Tab::Safety => self.safety(ui, &mut d),
                                Tab::General => self.general(ui, &mut d),
                            });
                        });
                });
        });
        // Esc goes back, unless it would throw something away.
        if !changed
            && self.pair.is_none()
            && self.confirms.is_empty()
            && self.fired.is_empty()
            && ui.input(|i| i.key_pressed(egui::Key::Escape))
            && ctx.memory(|m| m.focused().is_none())
        {
            open = false;
        }
        self.settings = Some(d);
        self.settings_actions(&ctx, save, pair_clicked);
        if !open {
            self.settings = None;
        }
    }

    /// Save, and start pairing, after the screen has been drawn.
    fn settings_actions(&mut self, ctx: &egui::Context, mut save: bool, pair_clicked: bool) {
        let Some(d) = self.settings.as_mut() else {
            return;
        };
        if save
            && let Err(e) =
                crate::release_ui::save_phone_address(&mut d.cfg.remote, &mut d.token_input)
        {
            d.status = e;
            save = false;
        }
        if save && let Err(e) = check_addresses(&d.cfg) {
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
            if let Some(e) = &self.hotkey_error
                && d.status == "Settings saved."
            {
                d.status = format!("Settings saved, but {e}");
            }
            theme::apply(ctx, cfg.appearance);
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
    }

    fn model(&self, ui: &mut egui::Ui, d: &mut SettingsDraft) {
        model(ui, d);
        if self.tokens != (0, 0) {
            ui.add_space(12.0);
            let (read, written) = self.tokens;
            theme::note(
                ui,
                format!("Used since you opened WinAssist: {read} tokens read, {written} written."),
            );
        }
        ui.add_space(20.0);
    }

    fn safety(&self, ui: &mut egui::Ui, d: &mut SettingsDraft) {
        theme::group(ui, "When to ask you first", |ui| {
            let c = &mut d.cfg.policy.confirm;
            theme::choice(
                ui,
                c,
                ConfirmMode::DangerousOnly,
                "Before risky actions",
                "Deleting, overwriting, ending a process, running scripts, scheduled tasks.",
            );
            theme::choice(
                ui,
                c,
                ConfirmMode::AllChanges,
                "Before every change",
                "Anything that changes the PC, even small settings.",
            );
        });
        theme::group(ui, "Using other apps", |ui| {
            let o = &mut d.cfg.overlay;
            theme::switch(
                ui,
                &mut o.screen_tools_in_chat,
                "Use my apps",
                "When you ask in this window, WinAssist may click, draw and type in other apps.",
            );
            theme::loose(ui, |ui| {
                theme::field(ui, "Ask before using the mouse and keyboard");
                theme::segmented(
                    ui,
                    &mut o.pixel_actions,
                    &[
                        (PixelPolicy::AskOnce, "Once per task"),
                        (PixelPolicy::AskEach, "Every time"),
                        (PixelPolicy::Off, "Never use them"),
                    ],
                );
            });
        });
        folders(ui, d);
        theme::more(ui, "What it can do", pal(ui).accent, |ui| {
            theme::loose(ui, |ui| {
                theme::note(ui, "Turn off anything WinAssist should never do.")
            });
            for name in self.registry.names() {
                let mut on = d.cfg.policy.is_enabled(name);
                if theme::switch(ui, &mut on, &tool_label(name), "").changed() {
                    d.cfg.policy.disabled_tools.retain(|t| t != name);
                    if !on {
                        d.cfg.policy.disabled_tools.push(name.to_string());
                    }
                }
            }
        });
        ui.add_space(20.0);
    }

    fn phone(&self, ui: &mut egui::Ui, d: &mut SettingsDraft) -> bool {
        let mut pair = false;
        let state = self.remote.state();
        theme::group(ui, "Your phone", |ui| {
            theme::switch(
                ui,
                &mut d.cfg.remote.enabled,
                "Let my phone reach WinAssist",
                "Chat, approvals and the live screen, end-to-end encrypted.",
            );
            theme::loose(ui, |ui| {
                release_ui::phone_status(ui, &state, self.remote.phones_connected());
                ui.add_enabled_ui(state.url().is_some(), |ui| {
                    pair = theme::button(ui, "Pair a phone", Kind::Primary).clicked();
                });
            });
            for dev in self.remote.devices() {
                let local = |t: chrono::DateTime<chrono::Utc>, f: &str| {
                    t.with_timezone(&chrono::Local).format(f).to_string()
                };
                let when = format!(
                    "Paired {}{}",
                    local(dev.paired_at, "%d %b"),
                    dev.last_seen
                        .map(|t| format!(", last seen {}", local(t, "%d %b %H:%M")))
                        .unwrap_or_default()
                );
                ui.push_id(&dev.id, |ui| {
                    if theme::entry(ui, &dev.name, &when, "Remove") {
                        self.remote.revoke(&dev.id);
                    }
                });
            }
        });
        ui.add_enabled_ui(d.cfg.remote.enabled, |ui| {
            theme::group(ui, "What a phone may do", |ui| {
                theme::switch(
                    ui,
                    &mut d.cfg.remote.allow_control,
                    "Control this PC",
                    "Paired phones can use the mouse, keyboard and apps.",
                );
                theme::switch(
                    ui,
                    &mut d.cfg.remote.confirm_all_from_phone,
                    "Ask before every change",
                    "For anything requested from a phone.",
                );
            });
            theme::more(ui, "Address and port", pal(ui).accent, |ui| {
                release_ui::phone_address(ui, &mut d.cfg.remote, &mut d.token_input);
                theme::loose(ui, |ui| {
                    theme::field(ui, "Port");
                    ui.add_sized(
                        [100.0, 38.0],
                        egui::DragValue::new(&mut d.cfg.remote.port).range(1024..=65535),
                    );
                });
            });
            ui.add_space(20.0);
        });
        pair
    }

    fn on_screen(&self, ui: &mut egui::Ui, d: &mut SettingsDraft) {
        let o = &mut d.cfg.overlay;
        theme::group(ui, "Pop-up over any app", |ui| {
            theme::switch(
                ui,
                &mut o.enabled,
                "Turn on the pop-up",
                "Press the shortcut in any app and type what you want done.",
            );
            theme::loose(ui, |ui| {
                ui.columns(2, |c| {
                    theme::field(&mut c[0], "Open it");
                    theme::typed(&mut c[0], theme::text_box(&mut o.hotkey));
                    theme::field(&mut c[1], "Stop everything");
                    theme::typed(&mut c[1], theme::text_box(&mut o.stop_hotkey));
                });
                if let Some(e) = &self.hotkey_error {
                    theme::message(ui, pal(ui).danger, e);
                }
            });
        });
        theme::group(ui, "What it reads", |ui| {
            theme::switch(
                ui,
                &mut o.auto_attach_selection,
                "Selected text",
                "When the pop-up opens.",
            );
            theme::switch(
                ui,
                &mut o.auto_attach_window,
                "The whole window",
                "Every time, as an outline.",
            );
            theme::switch(
                ui,
                &mut o.allow_screenshots,
                "Screenshots",
                "Asks you first, once per session.",
            );
        });
        theme::more(ui, "More options", pal(ui).accent, |ui| {
            ui.add_space(4.0);
            theme::switch(
                ui,
                &mut o.clipboard_fallback,
                "Copy text an app won't share",
                "With Ctrl+C. Your clipboard is put back afterwards.",
            );
            theme::switch(
                ui,
                &mut o.think_harder,
                "Think harder",
                "Better at long screen tasks, but slower.",
            );
            ui.add_space(16.0);
            theme::group(ui, "Private apps", |ui| {
                theme::loose(ui, |ui| {
                    theme::note(
                        ui,
                        "Never read or controlled. One .exe on each line; * matches anything.",
                    );
                    let mut blocked = o.blocked_apps.join("\n");
                    if ui
                        .add(
                            TextEdit::multiline(&mut blocked)
                                .margin(Margin::symmetric(12, 10))
                                .desired_rows(4)
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        o.blocked_apps = blocked
                            .lines()
                            .map(str::trim)
                            .filter(|l| !l.is_empty())
                            .map(String::from)
                            .collect();
                    }
                })
            });
        });
        ui.add_space(20.0);
    }

    fn general(&self, ui: &mut egui::Ui, d: &mut SettingsDraft) {
        theme::group(ui, "Appearance", |ui| {
            theme::loose(ui, |ui| {
                theme::segmented(
                    ui,
                    &mut d.cfg.appearance,
                    &[
                        (Appearance::System, "Same as Windows"),
                        (Appearance::Light, "Light"),
                        (Appearance::Dark, "Dark"),
                    ],
                );
            })
        });
        theme::group(ui, "In the background", |ui| {
            theme::switch(
                ui,
                &mut d.cfg.close_to_tray,
                "Keep running when closed",
                "Stays in the tray, so alarms, shortcuts and your phone keep working.",
            );
            if cfg!(windows) {
                theme::switch(
                    ui,
                    &mut d.cfg.start_at_login,
                    "Start when I sign in",
                    "Quietly, in the tray.",
                );
            }
        });
        theme::group(ui, "Updates", |ui| {
            release_ui::updates(ui, &self.updates, &mut d.cfg.updates)
        });
    }

    pub(super) fn pair_window(&mut self, ctx: &egui::Context) {
        let Some(p) = &self.pair else {
            return;
        };
        let mut open = true;
        let used = !self.remote.pairing_open();
        let mut allow = self.cfg.remote.allow_control;
        let mut toggled = false;
        let win = ctx.content_rect();
        let modal = theme::dock(ctx, "winassist-pair", BLUE, |ui| {
            let big = |t: &str| RichText::new(t).font(theme::display(22.0));
            let link = match &p.link {
                Ok(link) if !used => link,
                other => {
                    match other {
                        Err(e) => {
                            ui.label(big("That didn't work"));
                            ui.label(e);
                        }
                        Ok(_) => {
                            ui.label(big("Done"));
                            ui.label("The code was used or has expired. Paired phones are listed in Settings › Phone, where you can remove them.");
                        }
                    }
                    ui.add_space(8.0);
                    open &= !theme::button(ui, "Close", Kind::OnBar).clicked();
                    ui.add_space(20.0);
                    return;
                }
            };
            ui.label(big("Point your phone's camera here"));
            ui.label("Open the link it finds. It works once, for 5 minutes. Only share it with your own phone.");
            ui.add_space(8.0);
            // White in both themes: cameras need the contrast.
            let side = 250.0f32.min(win.height() - 330.0).max(170.0);
            let size = vec2(ui.available_width(), side);
            let (row, _) = ui.allocate_exact_size(size, Sense::hover());
            let code = Rect::from_min_size(row.min, Vec2::splat(side));
            ui.painter().rect_filled(code, 0.0, Color32::WHITE);
            if let Some(t) = &p.qr {
                egui::Image::new(t).paint_at(ui, code.shrink(10.0));
            }
            ui.add_space(10.0);
            toggled = theme::small_switch(ui, &mut allow, "Let my phones control this PC")
                .on_hover_text("Mouse, keyboard and apps")
                .changed();
            match theme::two_answers(ui, "Close", "Copy link") {
                Some(true) => ui.ctx().copy_text(link.clone()),
                Some(false) => open = false,
                None => {}
            }
        });
        open &= !modal.should_close();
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
}

/// "theme_set" as "Theme set".
fn tool_label(name: &str) -> String {
    let mut s = name.replace('_', " ");
    if let Some(c) = s.get_mut(..1) {
        c.make_ascii_uppercase();
    }
    s
}

fn model(ui: &mut egui::Ui, d: &mut SettingsDraft) {
    let stored = secrets::get(d.cfg.provider.kind);
    let kind = d.cfg.provider.kind;
    if stored.is_none() && kind != ProviderKind::Custom {
        ui.label(RichText::new("One key and you're set").font(theme::display(25.0)));
        ui.label("WinAssist thinks with a model you pick. Paste its API key below. It is only saved on this PC.");
        ui.add_space(24.0);
    }
    theme::group(ui, "Who does the thinking", |ui| {
        for k in ProviderKind::ALL {
            theme::choice(ui, &mut d.cfg.provider.kind, k, k.label(), "");
        }
        if d.cfg.provider.kind != kind {
            let r = d.cfg.provider.reasoning;
            d.cfg.provider = ProviderProfile {
                reasoning: r,
                ..ProviderProfile::defaults(d.cfg.provider.kind)
            };
            d.key_input.clear();
        }
    });
    theme::group(ui, "API key", |ui| {
        let kind = d.cfg.provider.kind;
        let stored = secrets::get(kind);
        if let Some(k) = &stored {
            let sub = "Saved in Windows Credential Manager.";
            if theme::entry(ui, &secrets::mask(k), sub, "Remove") {
                d.status = match secrets::delete(kind) {
                    Ok(()) => "Key removed.".into(),
                    Err(e) => format!("{e}"),
                };
            }
        }
        theme::loose(ui, |ui| {
            let hint = if stored.is_some() {
                "Paste a new key to replace it"
            } else {
                "Paste your key"
            };
            if key_field(ui, &mut d.key_input, hint, "Save key") {
                d.status = match secrets::set(kind, &d.key_input) {
                    Ok(()) => "Key saved.".into(),
                    Err(e) => format!("Could not save key: {e}"),
                };
                d.key_input.clear();
            }
            if kind == ProviderKind::DeepSeek {
                ui.hyperlink_to(
                    "Get a DeepSeek API key",
                    "https://platform.deepseek.com/api_keys",
                );
            }
        });
    });
    let address = |ui: &mut egui::Ui, d: &mut SettingsDraft| {
        theme::field(ui, "Address");
        theme::typed(ui, theme::text_box(&mut d.cfg.provider.base_url));
    };
    theme::group(ui, "Model", |ui| {
        theme::loose(ui, |ui| {
            let all = d.cfg.provider.kind.suggested_models();
            if all.len() > 1 {
                let now = d.cfg.provider.model.clone();
                let mut pick: &str = &now;
                let all: Vec<_> = all.iter().map(|m| (*m, *m)).collect();
                theme::segmented(ui, &mut pick, &all);
                if pick != now {
                    d.cfg.provider.model = pick.to_string();
                }
            }
            theme::typed(ui, theme::text_box(&mut d.cfg.provider.model));
            if d.cfg.provider.kind == ProviderKind::Custom {
                address(ui, d);
            }
        })
    });
    theme::more(ui, "More options", pal(ui).accent, |ui| {
        theme::loose(ui, |ui| {
            theme::field(ui, "Think before answering");
            theme::segmented(
                ui,
                &mut d.cfg.provider.reasoning,
                &[
                    (Reasoning::Off, "Off (fastest)"),
                    (Reasoning::Low, "A little"),
                    (Reasoning::High, "A lot"),
                ],
            );
            if d.cfg.provider.kind != ProviderKind::Custom {
                address(ui, d);
            }
        })
    });
}

fn voice(ui: &mut egui::Ui, d: &mut SettingsDraft) {
    let p = pal(ui);
    theme::group(ui, "Who turns speech into text", |ui| {
        let before = d.cfg.voice.service;
        for s in SpeechService::ALL {
            theme::choice(ui, &mut d.cfg.voice.service, s, s.label(), "");
        }
        if d.cfg.voice.service != before {
            // An address or model typed for another service doesn't carry over.
            d.cfg.voice.base_url.clear();
            d.cfg.voice.model.clear();
            d.voice_key.clear();
        }
        let service = d.cfg.voice.service;
        if service == SpeechService::Off {
            return;
        }
        theme::loose(ui, |ui| {
            match d
                .cfg
                .voice
                .resolve(d.cfg.provider.kind, secrets::get_speech)
            {
                Ok(t) => theme::message(
                    ui,
                    p.ok,
                    &format!("Ready: recordings go to {}.", t.service.label()),
                ),
                // Worded for the chat; here the reader is already in the right place.
                Err(e) => theme::message(
                    ui,
                    p.warn,
                    &e.replace(
                        "Add one in Settings > Voice",
                        "Choose one above to add its key",
                    )
                    .replace(" in Settings > Voice", ""),
                ),
            }
            if service == SpeechService::Custom {
                theme::field(ui, "Address");
                theme::typed(
                    ui,
                    theme::text_box(&mut d.cfg.voice.base_url)
                        .hint_text("http://localhost:8000/v1"),
                );
            }
            if matches!(
                service,
                SpeechService::OpenAi | SpeechService::Groq | SpeechService::Custom
            ) {
                theme::field(ui, "Speech model");
                theme::typed(
                    ui,
                    theme::text_box(&mut d.cfg.voice.model).hint_text(service.default_model()),
                );
            }
            if service != SpeechService::Auto {
                theme::field(ui, &format!("{} key", service.label()));
                if key_field(ui, &mut d.voice_key, "Paste a key for speech", "Save key") {
                    d.status = match secrets::set_speech(service, &d.voice_key) {
                        Ok(()) => "Key saved.".into(),
                        Err(e) => format!("Could not save key: {e}"),
                    };
                    d.voice_key.clear();
                }
            }
        });
    });
    if d.cfg.voice.service != SpeechService::Off {
        theme::group(ui, "Talking", |ui| {
            theme::switch(
                ui,
                &mut d.cfg.voice.auto_send,
                "Send as soon as I stop talking",
                "Off: the text waits in the box for you to check.",
            );
            theme::loose(ui, |ui| {
                theme::field(ui, "Talk shortcut");
                theme::typed(ui, theme::text_box(&mut d.cfg.voice.hotkey));
                theme::note(ui, "Works in any app. Leave it empty for none.");
            });
        });
    }
}

fn folders(ui: &mut egui::Ui, d: &mut SettingsDraft) {
    theme::group(ui, "Folders it may use", |ui| {
        theme::loose(ui, |ui| {
            theme::note(ui, "It can't open or change files anywhere else.")
        });
        let mut remove = None;
        for (i, r) in d.cfg.allowed_roots.iter().enumerate() {
            ui.push_id(i, |ui| {
                if theme::entry(ui, &r.display().to_string(), "", "Remove") {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            d.cfg.allowed_roots.remove(i);
        }
        theme::loose(ui, |ui| {
            let text = theme::text_box(&mut d.new_root).hint_text("C:\\Users\\you\\Documents");
            if theme::text_and_button(ui, text, "Add folder") {
                let path = PathBuf::from(d.new_root.trim());
                if path.is_dir() {
                    d.cfg.allowed_roots.push(path);
                    d.new_root.clear();
                } else {
                    d.status = "That folder does not exist.".into();
                }
            }
        });
    });
}
