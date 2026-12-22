//! The Settings screen and the "Pair a phone" dialog.

use super::chat::{FOOT, HEAD, header, heading};
use super::*;
use crate::release_ui;
use crate::theme::{self, Arrow, Kind, PAD, WALL, pal};
use eframe::egui::{FontId, Frame, Margin, Rect, Sense, Vec2, pos2, vec2};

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

const TABS: [(Tab, &str); 7] = [
    (Tab::Model, "Model"),
    (Tab::Voice, "Voice"),
    (Tab::Safety, "Safety"),
    (Tab::Folders, "Folders"),
    (Tab::Phone, "Phone"),
    (Tab::OnScreen, "On-screen"),
    (Tab::General, "General"),
];

/// Is there anything to save?
fn dirty(d: &SettingsDraft, cfg: &Config) -> bool {
    !d.key_input.trim().is_empty()
        || !d.voice_key.trim().is_empty()
        || !d.token_input.trim().is_empty()
        || serde_json::to_value(&d.cfg).ok() != serde_json::to_value(cfg).ok()
}

/// Height of a tab, with its wall.
const TAB: f32 = 58.0;

fn tab_button(ui: &mut egui::Ui, name: &str, on: bool, size: f32, tall: f32) -> egui::Response {
    let p = pal(ui);
    let w = ui.available_width();
    let (rect, r) = ui.allocate_exact_size(vec2(w, tall), Sense::click());
    theme::hline(ui, rect.x_range(), rect.bottom());
    let over = r.hovered() || r.has_focus();
    let ink = match (on, over) {
        (true, _) => {
            theme::slab(ui.painter(), rect, p.ink);
            p.on_ink
        }
        (_, true) => {
            theme::slab(ui.painter(), rect, theme::COBALT);
            Color32::WHITE
        }
        _ => p.ink,
    };
    let left = if size > 15.0 { PAD } else { 10.0 };
    ui.painter().text(
        rect.left_center() + vec2(left, -1.0),
        egui::Align2::LEFT_CENTER,
        name,
        theme::display(size),
        ink,
    );
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, name));
    r
}

/// A password field with a save button beside it. True when it was pressed.
fn key_field(ui: &mut egui::Ui, value: &mut String, hint: &str, save: &str) -> bool {
    ui.horizontal(|ui| {
        let w = ui.available_width() - 118.0;
        ui.add(
            theme::text_box(value)
                .password(true)
                .hint_text(hint)
                .desired_width(w),
        );
        theme::button_sized(ui, save, Kind::Ink, vec2(110.0, 38.0)).clicked()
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
        let bare = || theme::bare(0, 0);
        egui::Panel::top("settings-top")
            .show_separator_line(false)
            .frame(bare())
            .show(ui, |ui| {
                let bar = header(ui);
                let corner = Rect::from_min_size(bar.min, Vec2::splat(HEAD));
                if theme::sign(ui, corner, Arrow::Left, "Back to chat", Kind::Ink).clicked() {
                    open = false;
                }
                heading(ui, bar.with_min_x(corner.right()), "Settings", p.ink);
            });
        egui::Panel::bottom("settings-save")
            .show_separator_line(false)
            .frame(bare())
            .show(ui, |ui| {
                let size = vec2(ui.available_width(), FOOT);
                let (mut bar, _) = ui.allocate_exact_size(size, Sense::hover());
                theme::slab(ui.painter(), bar, p.ink);
                let mut cut = |bar: &mut Rect, w: f32, label: &str, kind| {
                    let rect = bar.with_min_x(bar.right() - w);
                    bar.max.x -= w + WALL;
                    ui.painter().rect_filled(
                        bar.with_min_x(bar.right()).with_max_x(rect.left()),
                        0.0,
                        p.muted_on_ink.gamma_multiply(0.5),
                    );
                    theme::block(ui, rect, label, kind, theme::semi(17.0)).clicked()
                };
                let kind = if changed { Kind::Primary } else { Kind::Ink };
                save = cut(&mut bar, 156.0, "Save settings", kind);
                if changed && cut(&mut bar, 100.0, "Discard", Kind::Ink) {
                    open = false;
                }
                let text = match (d.status.is_empty(), changed) {
                    (true, true) => "Not saved yet",
                    (true, false) => "Nothing changed yet",
                    _ => &d.status,
                };
                let ink = if changed { p.on_ink } else { p.muted_on_ink };
                let g = ui.painter().layout(
                    text.into(),
                    theme::semi(15.0),
                    ink,
                    bar.width() - PAD - 10.0,
                );
                let at = pos2(bar.left() + PAD, bar.center().y - g.size().y / 2.0);
                ui.painter().with_clip_rect(bar).galley(at, g, ink);
            });
        // Narrow windows get narrower tabs and a thinner wall.
        let (tabs, size, wall) = if ui.available_width() > 500.0 {
            (176.0, 18.0, 17.0)
        } else {
            (104.0, 13.5, 6.0)
        };
        egui::Panel::left("settings-tabs")
            .resizable(false)
            .show_separator_line(false)
            .exact_size(tabs + wall)
            .frame(bare())
            .show(ui, |ui| {
                let all = ui.max_rect();
                ui.painter()
                    .rect_filled(all.with_min_x(all.right() - wall), 0.0, p.ink);
                ui.set_max_width(tabs);
                ui.spacing_mut().item_spacing.y = 0.0;
                let tall = TAB.min(all.height() / TABS.len() as f32);
                for (tab, name) in TABS {
                    if tab_button(ui, name, d.tab == tab, size, tall).clicked() {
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
                    // A readable width; past it the wall is bare.
                    const WIDE: f32 = 640.0;
                    let all = ui.available_width();
                    let view = ui.clip_rect();
                    if all > WIDE + 60.0 {
                        theme::vline(ui, view.left() + WIDE, view.y_range());
                    }
                    ui.set_max_width(all.min(WIDE));
                    Frame::new()
                        .inner_margin(Margin::symmetric(PAD as i8, 6))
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
        theme::group(ui, "Tools", |ui| {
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
                    pair = theme::button_sized(
                        ui,
                        "Pair a phone",
                        Kind::Primary,
                        vec2(ui.available_width(), 46.0),
                    )
                    .clicked();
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
            theme::group(ui, "Address", |ui| {
                release_ui::phone_address(ui, &mut d.cfg.remote, &mut d.token_input);
                theme::loose(ui, |ui| {
                    theme::field(ui, "Port");
                    ui.add_sized(
                        [100.0, 38.0],
                        egui::DragValue::new(&mut d.cfg.remote.port).range(1024..=65535),
                    );
                });
            });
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
                "Press the shortcut in any app and ask about what's on screen.",
            );
            theme::loose(ui, |ui| {
                ui.columns(2, |c| {
                    theme::field(&mut c[0], "Open it");
                    c[0].add(theme::text_box(&mut o.hotkey));
                    theme::field(&mut c[1], "Stop everything");
                    c[1].add(theme::text_box(&mut o.stop_hotkey));
                });
                if let Some(e) = &self.hotkey_error {
                    theme::message(ui, pal(ui).danger, &format!("Hotkey problem: {e}"));
                }
            });
        });
        theme::group(ui, "What it reads", |ui| {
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
        theme::group(ui, "What it does", |ui| {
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
            theme::loose(ui, |ui| {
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
        });
        theme::group(ui, "Private apps", |ui| {
            theme::loose(ui, |ui| {
                theme::note(
                    ui,
                    "Never read or controlled. One .exe per line; * matches anything.",
                );
                let mut blocked = o.blocked_apps.join("\n");
                if ui
                    .add(
                        TextEdit::multiline(&mut blocked)
                            .margin(Margin::symmetric(12, 9))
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
        theme::group(ui, "Running", |ui| {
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
        let paint = theme::palette(ctx.global_style().visuals.dark_mode).bg;
        let modal = theme::rise(ctx, "winassist-pair", paint, None, |ui| {
            let ink = pal(ui).ink;
            ui.add_space(WALL);
            let mut bar = header(ui);
            if theme::cell(ui, &mut bar, "Close", Kind::Secondary, theme::semi(14.5)).clicked() {
                open = false;
            }
            heading(ui, bar, "Pair a phone", ink);
            let link = match &p.link {
                Ok(link) if !used => link,
                other => {
                    Frame::new()
                        .inner_margin(Margin::symmetric(PAD as i8, 22))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = 8.0;
                            match other {
                                Err(e) => theme::message(ui, pal(ui).danger, e),
                                Ok(_) => {
                                    let done = "Done: the code was used or has expired.";
                                    ui.label(RichText::new(done).font(theme::display(22.0)));
                                    ui.label("Paired phones are listed in Settings › Phone, where you can remove them.");
                                }
                            }
                        });
                    return;
                }
            };
            // White in both themes: cameras need the contrast.
            let side = 264.0f32.min(win.height() - 260.0).max(180.0);
            let (row, _) = ui.allocate_exact_size(vec2(win.width(), side), Sense::hover());
            let code = Rect::from_min_size(row.min, Vec2::splat(side));
            ui.painter().rect_filled(code, 0.0, Color32::WHITE);
            if let Some(t) = &p.qr {
                egui::Image::new(t).paint_at(ui, code.shrink(8.0));
            }
            theme::vline(ui, code.right(), row.y_range());
            theme::hline(ui, row.x_range(), row.bottom() + WALL);
            let text = Rect::from_min_max(
                pos2(code.right() + WALL + 16.0, row.top() + 14.0),
                row.max - vec2(PAD, 10.0),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(text), |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                let space = vec2(text.width(), text.height() * 0.58);
                let g = theme::pour(ui, "Point your phone's camera here", space, (18.0, 46.0));
                ui.add(egui::Label::new(g).selectable(false));
                theme::note(ui, "Open the link it finds. It works once, for 5 minutes. Only share it with your own phone.");
            });
            ui.advance_cursor_after_rect(row);
            ui.add_space(WALL);
            Frame::new()
                .inner_margin(Margin::symmetric(PAD as i8, 0))
                .show(ui, |ui| {
                    toggled = theme::switch(
                        ui,
                        &mut allow,
                        "Let my phones control this PC",
                        "Mouse, keyboard and apps.",
                    )
                    .changed();
                });
            let (rect, _) = ui.allocate_exact_size(vec2(win.width(), 62.0), Sense::hover());
            if theme::block(ui, rect, "Copy link", Kind::Primary, theme::display(20.0)).clicked() {
                ui.ctx().copy_text(link.clone());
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
        let w = ui.available_width();
        let title = theme::pour(ui, "One key and you're set", vec2(w, 110.0), (24.0, 48.0));
        let why = "WinAssist thinks with a model you pick. Paste an API key below; it is only saved on this PC.";
        let why = ui
            .painter()
            .layout(why.into(), theme::semi(15.0), Color32::WHITE, w);
        let th = title.size().y;
        let size = vec2(w, th + why.size().y + 44.0);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let slab = rect.expand2(vec2(PAD, 0.0)).with_min_y(rect.top() - 6.0);
        theme::slab(ui.painter(), slab, theme::COBALT);
        ui.painter()
            .galley(rect.min + vec2(0.0, 12.0), title, Color32::WHITE);
        ui.painter()
            .galley(rect.min + vec2(0.0, th + 24.0), why, Color32::WHITE);
    }
    theme::group(ui, "Provider", |ui| {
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
    theme::group(ui, "Model", |ui| {
        theme::loose(ui, |ui| {
            ui.add(theme::text_box(&mut d.cfg.provider.model));
            if !d.cfg.provider.kind.suggested_models().is_empty() {
                let now = d.cfg.provider.model.clone();
                let mut pick: &str = &now;
                let all = d.cfg.provider.kind.suggested_models();
                let all: Vec<_> = all.iter().map(|m| (*m, *m)).collect();
                theme::segmented(ui, &mut pick, &all);
                if pick != now {
                    d.cfg.provider.model = pick.to_string();
                }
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
            ui.add(theme::text_box(&mut d.cfg.provider.base_url).font(FontId::proportional(14.0)));
        })
    });
}

fn voice(ui: &mut egui::Ui, d: &mut SettingsDraft) {
    let p = pal(ui);
    theme::group(ui, "Speech recognition", |ui| {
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
                Err(e) => theme::message(ui, p.warn, &e),
            }
            if service == SpeechService::Custom {
                theme::field(ui, "Address");
                ui.add(
                    theme::text_box(&mut d.cfg.voice.base_url)
                        .hint_text("http://localhost:8000/v1"),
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
                ui.add(theme::text_box(&mut d.cfg.voice.hotkey));
                theme::note(ui, "Works in any app. Leave it empty for none.");
            });
        });
    }
}

fn folders(ui: &mut egui::Ui, d: &mut SettingsDraft) {
    theme::group(ui, "Allowed folders", |ui| {
        theme::loose(ui, |ui| {
            theme::note(
                ui,
                "File tools can only read and change things inside these folders.",
            )
        });
        theme::hline(
            ui,
            ui.max_rect().expand2(vec2(PAD, 0.0)).x_range(),
            ui.cursor().top(),
        );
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
            ui.horizontal(|ui| {
                let w = ui.available_width() - 128.0;
                ui.add(
                    theme::text_box(&mut d.new_root)
                        .hint_text("C:\\Users\\you\\Documents")
                        .desired_width(w),
                );
                if theme::button_sized(ui, "Add folder", Kind::Ink, vec2(120.0, 38.0)).clicked() {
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
    });
}
