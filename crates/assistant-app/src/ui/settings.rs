//! The Settings screen and the "Pair a phone" dialog.

use super::*;
use crate::theme::{self, Kind, pal};
use crate::{icons, release_ui};
use eframe::egui::{Align, FontId, Frame, Layout, Margin, Sense, Stroke, vec2};

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Tab {
    #[default]
    Model,
    Voice,
    Safety,
    Folders,
    Phone,
    OnScreen,
    General,
}

const TABS: [(Tab, &str, &str); 7] = [
    (Tab::Model, icons::SPARKLE, "Model"),
    (Tab::Voice, icons::MICROPHONE, "Voice"),
    (Tab::Safety, icons::SHIELD_WARNING, "Safety"),
    (Tab::Folders, icons::FOLDER, "Folders"),
    (Tab::Phone, icons::DEVICE_MOBILE, "Phone"),
    (Tab::OnScreen, icons::APP_WINDOW, "On-screen"),
    (Tab::General, icons::SLIDERS_HORIZONTAL, "General"),
];

/// Is there anything to save?
fn dirty(d: &SettingsDraft, cfg: &Config) -> bool {
    !d.key_input.trim().is_empty()
        || !d.voice_key.trim().is_empty()
        || !d.token_input.trim().is_empty()
        || serde_json::to_value(&d.cfg).ok() != serde_json::to_value(cfg).ok()
}

fn tab_button(ui: &mut egui::Ui, glyph: &str, name: &str, on: bool, wide: bool) -> egui::Response {
    let p = pal(ui);
    let w = if wide { ui.available_width() } else { 38.0 };
    let (rect, r) = ui.allocate_exact_size(vec2(w, 38.0), Sense::click());
    let fill = if on {
        p.accent_soft
    } else if r.hovered() || r.has_focus() {
        p.raised
    } else {
        Color32::TRANSPARENT
    };
    let ink = if on { p.accent } else { p.muted };
    ui.painter().rect_filled(rect, 9.0, fill);
    ui.painter().text(
        rect.left_center() + vec2(19.0, 0.0),
        egui::Align2::CENTER_CENTER,
        glyph,
        theme::icon_font(17.0),
        ink,
    );
    if wide {
        ui.painter().text(
            rect.left_center() + vec2(36.0, 0.0),
            egui::Align2::LEFT_CENTER,
            name,
            theme::semi(14.0),
            if on { p.accent } else { p.text },
        );
    }
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, name));
    if wide { r } else { r.on_hover_text(name) }
}

/// A password field with a save button beside it. True when it was pressed.
fn key_field(ui: &mut egui::Ui, value: &mut String, hint: &str, save: &str) -> bool {
    ui.horizontal(|ui| {
        let w = ui.available_width() - 108.0;
        ui.add(
            theme::text_box(value)
                .password(true)
                .hint_text(hint)
                .desired_width(w),
        );
        theme::button_sized(ui, None, save, Kind::Secondary, vec2(100.0, 34.0)).clicked()
            && !value.trim().is_empty()
    })
    .inner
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
        let bar = |x, y| {
            Frame::new()
                .fill(p.bg)
                .inner_margin(Margin::symmetric(x, y))
        };
        egui::Panel::top("settings-top")
            .show_separator_line(false)
            .frame(bar(16, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_height(38.0);
                    if theme::icon_button(ui, icons::ARROW_LEFT, "Back to chat", Kind::Quiet, 34.0)
                        .clicked()
                    {
                        open = false;
                    }
                    ui.label(RichText::new("Settings").font(theme::display(17.0)));
                });
            });
        egui::Panel::bottom("settings-save")
            .show_separator_line(true)
            .frame(bar(16, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_height(36.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let kind = if changed {
                            Kind::Primary
                        } else {
                            Kind::Secondary
                        };
                        if theme::button_sized(ui, None, "Save settings", kind, vec2(120.0, 36.0))
                            .clicked()
                        {
                            save = true;
                        }
                        if changed && theme::button(ui, "Discard", Kind::Quiet).clicked() {
                            open = false;
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            let text = match (d.status.is_empty(), changed) {
                                (true, true) => "Not saved yet",
                                _ => &d.status,
                            };
                            ui.add(
                                egui::Label::new(RichText::new(text).size(13.0).color(p.muted))
                                    .wrap(),
                            );
                        });
                    });
                });
            });
        let wide = ui.available_width() > 500.0;
        egui::Panel::left("settings-tabs")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(if wide { 148.0 } else { 58.0 })
            .frame(Frame::new().fill(p.bg).inner_margin(Margin {
                left: 12,
                right: 6,
                top: 2,
                bottom: 8,
            }))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (tab, glyph, name) in TABS {
                    if tab_button(ui, glyph, name, d.tab == tab, wide).clicked() {
                        d.tab = tab;
                        d.status.clear();
                    }
                }
            });
        egui::CentralPanel::default()
            .frame(Frame::new().fill(p.bg).inner_margin(Margin {
                left: 6,
                right: 0,
                top: 2,
                bottom: 0,
            }))
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .id_salt(d.tab as u8)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // Room for the scroll bar, and a readable width.
                        let right = (ui.available_width() - 620.0).clamp(16.0, 127.0);
                        Frame::new()
                            .inner_margin(Margin {
                                right: right as i8,
                                ..Margin::ZERO
                            })
                            .show(ui, |ui| match d.tab {
                                Tab::Model => model(ui, &mut d),
                                Tab::Voice => voice(ui, &mut d),
                                Tab::Safety => self.safety(ui, &mut d),
                                Tab::Folders => folders(ui, &mut d),
                                Tab::Phone => pair_clicked = self.phone(ui, &mut d),
                                Tab::OnScreen => self.on_screen(ui, &mut d),
                                Tab::General => self.general(ui, &mut d),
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

    fn safety(&self, ui: &mut egui::Ui, d: &mut SettingsDraft) {
        theme::card(ui, "When to ask you first", |ui| {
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
        theme::card(ui, "Tools", |ui| {
            theme::note(ui, "Turn off anything WinAssist should never do.");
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
    }

    fn phone(&self, ui: &mut egui::Ui, d: &mut SettingsDraft) -> bool {
        let p = pal(ui);
        let mut pair = false;
        let state = self.remote.state();
        theme::card(ui, "Your phone", |ui| {
            theme::switch(
                ui,
                &mut d.cfg.remote.enabled,
                "Let my phone reach WinAssist",
                "Chat, approvals and the live screen, end-to-end encrypted.",
            );
            release_ui::phone_status(ui, &state, self.remote.phones_connected());
            ui.add_enabled_ui(state.url().is_some(), |ui| {
                pair = theme::button_sized(
                    ui,
                    Some(icons::DEVICE_MOBILE),
                    "Pair a phone…",
                    Kind::Primary,
                    vec2(0.0, 36.0),
                )
                .clicked();
            });
            for dev in self.remote.devices() {
                ui.horizontal(|ui| {
                    ui.set_min_height(38.0);
                    ui.label(theme::icon(icons::DEVICE_MOBILE, 18.0, p.muted));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if theme::button(ui, "Remove", Kind::Quiet).clicked() {
                            self.remote.revoke(&dev.id);
                        }
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.add(egui::Label::new(&dev.name).truncate());
                            let local = |t: chrono::DateTime<chrono::Utc>, f: &str| {
                                t.with_timezone(&chrono::Local).format(f).to_string()
                            };
                            theme::note(
                                ui,
                                format!(
                                    "Paired {}{}",
                                    local(dev.paired_at, "%d %b"),
                                    dev.last_seen
                                        .map(|t| format!(", last seen {}", local(t, "%d %b %H:%M")))
                                        .unwrap_or_default()
                                ),
                            );
                        });
                    });
                });
            }
        });
        ui.add_enabled_ui(d.cfg.remote.enabled, |ui| {
            theme::card(ui, "What a phone may do", |ui| {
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
            theme::card(ui, "Address", |ui| {
                release_ui::phone_address(ui, &mut d.cfg.remote, &mut d.token_input);
                ui.horizontal(|ui| {
                    ui.label("Port");
                    ui.add(egui::DragValue::new(&mut d.cfg.remote.port).range(1024..=65535));
                });
            });
        });
        pair
    }

    fn on_screen(&self, ui: &mut egui::Ui, d: &mut SettingsDraft) {
        let o = &mut d.cfg.overlay;
        theme::card(ui, "Pop-up over any app", |ui| {
            theme::switch(
                ui,
                &mut o.enabled,
                "Turn on the pop-up",
                "Press the shortcut in any app and ask about what's on screen.",
            );
            ui.columns(2, |c| {
                theme::field(&mut c[0], "Open it");
                c[0].add(theme::text_box(&mut o.hotkey));
                theme::field(&mut c[1], "Stop everything");
                c[1].add(theme::text_box(&mut o.stop_hotkey));
            });
            if let Some(e) = &self.hotkey_error {
                theme::message(
                    ui,
                    icons::WARNING,
                    pal(ui).danger,
                    &format!("Hotkey problem: {e}"),
                );
            }
        });
        theme::card(ui, "What it reads", |ui| {
            theme::switch(
                ui,
                &mut o.auto_attach_selection,
                "Selected text",
                "Read when the pop-up opens.",
            );
            theme::switch(
                ui,
                &mut o.clipboard_fallback,
                "Copy it if needed",
                "Uses Ctrl+C where an app can't be read, then restores your clipboard.",
            );
            theme::switch(
                ui,
                &mut o.auto_attach_window,
                "The whole window",
                "Attach an outline of it every time.",
            );
            theme::switch(
                ui,
                &mut o.allow_screenshots,
                "Screenshots",
                "Asks once per session.",
            );
        });
        theme::card(ui, "What it does", |ui| {
            theme::switch(
                ui,
                &mut o.screen_tools_in_chat,
                "Operate apps from the main chat too",
                "",
            );
            theme::switch(
                ui,
                &mut o.think_harder,
                "Think harder",
                "Better at long screen tasks, but slower.",
            );
            theme::field(ui, "Raw mouse and keyboard");
            theme::segmented(
                ui,
                &mut o.pixel_actions,
                &[
                    (PixelPolicy::AskEach, "Ask every time"),
                    (PixelPolicy::AskOnce, "Once per task"),
                    (PixelPolicy::Off, "Off"),
                ],
            );
        });
        theme::card(ui, "Private apps", |ui| {
            theme::note(
                ui,
                "Never read or controlled. One .exe per line; * matches anything.",
            );
            let mut blocked = o.blocked_apps.join("\n");
            if ui
                .add(
                    TextEdit::multiline(&mut blocked)
                        .margin(Margin::symmetric(10, 8))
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
        });
    }

    fn general(&self, ui: &mut egui::Ui, d: &mut SettingsDraft) {
        theme::card(ui, "Appearance", |ui| {
            theme::segmented(
                ui,
                &mut d.cfg.appearance,
                &[
                    (Appearance::System, "Same as Windows"),
                    (Appearance::Light, "Light"),
                    (Appearance::Dark, "Dark"),
                ],
            );
        });
        theme::card(ui, "Running", |ui| {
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
        theme::card(ui, "Updates", |ui| {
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
        let dark = ctx.global_style().visuals.dark_mode;
        let modal = egui::Modal::new(egui::Id::unique("winassist-pair")).frame(theme::dialog(dark)).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 88.0).min(360.0));
            ui.horizontal(|ui| {
                ui.label(RichText::new("Pair a phone").font(theme::display(18.0)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::icon_button(ui, icons::X, "Close", Kind::Quiet, 32.0).clicked() {
                        open = false;
                    }
                });
            });
            match &p.link {
                Err(e) => theme::message(ui, icons::WARNING, pal(ui).danger, e),
                Ok(link) if !used => {
                    ui.label("Scan this with your phone's camera and open the link.");
                    if let Some(t) = &p.qr {
                        ui.vertical_centered(|ui| {
                            // White in both themes: cameras need the contrast.
                            Frame::new().fill(Color32::WHITE).stroke(Stroke::new(1.0, pal(ui).line)).corner_radius(12.0).inner_margin(6.0).show(ui, |ui| {
                                ui.add(egui::Image::new(t).fit_to_exact_size(vec2(240.0, 240.0)));
                            });
                        });
                    }
                    theme::note(ui, "It works once and expires in 5 minutes. Only share it with your own phone.");
                    toggled = theme::switch(ui, &mut allow, "Let my phones control this PC", "Mouse, keyboard and apps.").changed();
                    if theme::button_sized(ui, Some(icons::COPY), "Copy link", Kind::Secondary, vec2(ui.available_width(), 38.0)).clicked() {
                        ui.ctx().copy_text(link.clone());
                    }
                }
                Ok(_) => {
                    ui.label(RichText::new("Done: the code was used or has expired.").font(theme::semi(14.5)));
                    ui.label("Paired phones are listed in Settings › Phone, where you can remove them.");
                }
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
    let p = pal(ui);
    let stored = secrets::get(d.cfg.provider.kind);
    let kind = d.cfg.provider.kind;
    if stored.is_none() && kind != ProviderKind::Custom {
        Frame::new().fill(theme::COBALT).corner_radius(14.0).inner_margin(Margin::same(18)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(theme::icon(icons::STAR, 26.0, Color32::WHITE));
            ui.label(RichText::new("One key and you're set").font(theme::display(21.0)).color(Color32::WHITE));
            ui.label(RichText::new("WinAssist thinks with a model you pick. Paste an API key below; it is only saved on this PC.").color(Color32::WHITE));
        });
        ui.add_space(4.0);
    }
    theme::card(ui, "Provider", |ui| {
        egui::ComboBox::from_id_salt("provider")
            .width(ui.available_width())
            .selected_text(kind.label())
            .show_ui(ui, |ui| {
                for k in ProviderKind::ALL {
                    ui.selectable_value(&mut d.cfg.provider.kind, k, k.label());
                }
            });
        if d.cfg.provider.kind != kind {
            let r = d.cfg.provider.reasoning;
            d.cfg.provider = ProviderProfile {
                reasoning: r,
                ..ProviderProfile::defaults(d.cfg.provider.kind)
            };
            d.key_input.clear();
        }
        let kind = d.cfg.provider.kind;
        theme::field(ui, "API key");
        let stored = secrets::get(kind);
        if let Some(k) = &stored {
            ui.horizontal(|ui| {
                ui.label(theme::icon(icons::LOCK_SIMPLE, 14.0, p.ok));
                ui.label(RichText::new(secrets::mask(k)).monospace());
                if theme::button(ui, "Remove", Kind::Quiet).clicked() {
                    d.status = match secrets::delete(kind) {
                        Ok(()) => "Key removed.".into(),
                        Err(e) => format!("{e}"),
                    };
                }
            });
            theme::note(ui, "Saved in Windows Credential Manager.");
        }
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
    theme::card(ui, "Model", |ui| {
        ui.add(theme::text_box(&mut d.cfg.provider.model));
        if !d.cfg.provider.kind.suggested_models().is_empty() {
            ui.horizontal_wrapped(|ui| {
                for m in d.cfg.provider.kind.suggested_models() {
                    if theme::chip(ui, None, m, d.cfg.provider.model == *m, None).clicked() {
                        d.cfg.provider.model = m.to_string();
                    }
                }
            });
        }
        theme::field(ui, "Reasoning");
        theme::segmented(
            ui,
            &mut d.cfg.provider.reasoning,
            &[
                (Reasoning::Off, "Off (fastest)"),
                (Reasoning::Low, "Low"),
                (Reasoning::High, "High"),
            ],
        );
        theme::field(ui, "Base URL");
        ui.add(theme::text_box(&mut d.cfg.provider.base_url).font(FontId::proportional(13.5)));
    });
}

fn voice(ui: &mut egui::Ui, d: &mut SettingsDraft) {
    let p = pal(ui);
    theme::card(ui, "Speech recognition", |ui| {
        egui::ComboBox::from_id_salt("speech")
            .width(ui.available_width())
            .selected_text(d.cfg.voice.service.label())
            .show_ui(ui, |ui| {
                for s in SpeechService::ALL {
                    if ui
                        .selectable_value(&mut d.cfg.voice.service, s, s.label())
                        .clicked()
                    {
                        // An address or model typed for another service doesn't carry over.
                        d.cfg.voice.base_url.clear();
                        d.cfg.voice.model.clear();
                        d.voice_key.clear();
                    }
                }
            });
        let service = d.cfg.voice.service;
        if service == SpeechService::Off {
            return;
        }
        match d
            .cfg
            .voice
            .resolve(d.cfg.provider.kind, secrets::get_speech)
        {
            Ok(t) => theme::message(
                ui,
                icons::CHECK_CIRCLE,
                p.ok,
                &format!("Ready: recordings go to {}.", t.service.label()),
            ),
            Err(e) => theme::message(ui, icons::WARNING, p.warn, &e),
        }
        if service == SpeechService::Custom {
            theme::field(ui, "Address");
            ui.add(
                theme::text_box(&mut d.cfg.voice.base_url).hint_text("http://localhost:8000/v1"),
            );
        }
        if matches!(
            service,
            SpeechService::OpenAi | SpeechService::Groq | SpeechService::Custom
        ) {
            theme::field(ui, "Speech model");
            ui.add(theme::text_box(&mut d.cfg.voice.model).hint_text(service.default_model()));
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
    if d.cfg.voice.service != SpeechService::Off {
        theme::card(ui, "Talking", |ui| {
            theme::switch(
                ui,
                &mut d.cfg.voice.auto_send,
                "Send as soon as I stop talking",
                "Off: the text waits in the box for you to check.",
            );
            theme::field(ui, "Talk shortcut");
            ui.add(theme::text_box(&mut d.cfg.voice.hotkey));
            theme::note(ui, "Works in any app. Leave it empty for none.");
        });
    }
}

fn folders(ui: &mut egui::Ui, d: &mut SettingsDraft) {
    let p = pal(ui);
    theme::card(ui, "Allowed folders", |ui| {
        theme::note(
            ui,
            "File tools can only read and change things inside these folders.",
        );
        let mut remove = None;
        for (i, r) in d.cfg.allowed_roots.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.set_min_height(34.0);
                ui.label(theme::icon(icons::FOLDER, 17.0, p.accent));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::icon_button(ui, icons::X, "Remove this folder", Kind::Quiet, 28.0)
                        .clicked()
                    {
                        remove = Some(i);
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(r.display().to_string()).truncate());
                    });
                });
            });
        }
        if let Some(i) = remove {
            d.cfg.allowed_roots.remove(i);
        }
        ui.horizontal(|ui| {
            let w = ui.available_width() - 108.0;
            ui.add(
                theme::text_box(&mut d.new_root)
                    .hint_text("C:\\Users\\you\\Documents")
                    .desired_width(w),
            );
            if theme::button_sized(ui, None, "Add folder", Kind::Secondary, vec2(100.0, 34.0))
                .clicked()
            {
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
