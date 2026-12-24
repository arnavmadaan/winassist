//! Settings sections for the phone address and updates, and the update bar.

use crate::theme::{self, Kind};
use crate::updater::{State, Updater, VERSION};
use assistant_core::config::{RemoteSettings, RemoteTransport, UpdateSettings};
use assistant_remote::tunnel::TunnelState;
use eframe::egui::{self, RichText};

const RELEASES: &str = "https://github.com/arnavmadaan/winassist/releases/latest";

/// How the phone reaches this PC. `token` is the paste box for a new
/// Cloudflare tunnel token.
pub fn phone_address(ui: &mut egui::Ui, r: &mut RemoteSettings, token: &mut String) {
    let t = &mut r.transport;
    use RemoteTransport::*;
    for (this, label, hint) in [
        (Tailscale, "Permanent, free", "Needs a Tailscale account."),
        (
            CloudflareNamed,
            "Permanent, on my own domain",
            "Needs a Cloudflare account.",
        ),
        (
            Cloudflare,
            "Temporary",
            "No account. Pair again after each restart.",
        ),
        (Lan, "Same Wi-Fi only", "No account. Works only at home."),
    ] {
        theme::choice(ui, t, this, label, hint);
    }
    if r.transport == RemoteTransport::CloudflareNamed {
        theme::loose(ui, |ui| {
            ui.label(
                RichText::new(format!(
                    "In Cloudflare: Networking > Tunnels > Create Tunnel. Paste the install command it shows below, then add a published application for your address with the service http://localhost:{}.",
                    r.port
                ))
                .weak(),
            );
            ui.hyperlink_to(
                "Open Cloudflare",
                assistant_remote::permanent::CLOUDFLARE_DASHBOARD,
            );
            theme::field(ui, "Address");
            theme::typed(
                ui,
                theme::text_box(&mut r.hostname).hint_text("pc.example.com"),
            );
            theme::field(ui, "Tunnel token");
            let saved = crate::remote::tunnel_token().is_some();
            theme::typed(
                ui,
                theme::text_box(token).password(true).hint_text(if saved {
                    "Saved (paste to replace)"
                } else {
                    "Paste the command or token"
                }),
            );
        });
    }
}

/// Check and store what was typed for the phone address. Called on save.
pub fn save_phone_address(r: &mut RemoteSettings, token: &mut String) -> Result<(), String> {
    if r.transport != RemoteTransport::CloudflareNamed {
        return Ok(());
    }
    r.hostname = assistant_remote::permanent::clean_hostname(&r.hostname)?;
    if !token.trim().is_empty() {
        crate::remote::save_tunnel_token(token)?;
        token.clear();
    }
    Ok(())
}

pub fn phone_status(ui: &mut egui::Ui, state: &TunnelState, phones: usize) {
    let p = theme::pal(ui);
    match state {
        TunnelState::Stopped => theme::note(ui, "Off."),
        TunnelState::Starting(s) => {
            theme::message(ui, p.accent, &format!("Starting: {s}…"));
        }
        TunnelState::Online(u) => {
            let n = match phones {
                0 => "no phone connected".to_string(),
                1 => "1 phone connected".into(),
                n => format!("{n} phones connected"),
            };
            theme::message(ui, p.ok, &format!("Online, {n}"));
            theme::note(ui, u);
        }
        TunnelState::Failed(e) => theme::message(ui, p.danger, &format!("Problem: {e}")),
        TunnelState::NeedsAction { text, url } => {
            theme::message(ui, p.warn, text);
            if let Some(u) = url {
                ui.hyperlink_to("Open the page", u);
            }
        }
    }
}

pub fn updates(ui: &mut egui::Ui, u: &Updater, s: &mut UpdateSettings) {
    let state = u.state();
    theme::switch(
        ui,
        &mut s.automatic,
        "Download new versions",
        "Installing always waits for your click.",
    );
    theme::loose(ui, |ui| {
        theme::note(ui, format!("This is WinAssist {VERSION}."));
        let busy = matches!(state, State::Checking | State::Downloading(_) | State::Off);
        ui.add_enabled_ui(!busy, |ui| {
            if theme::button(ui, "Check for updates", Kind::Secondary).clicked() {
                u.check_now();
            }
        });
        match state {
            State::Idle => {}
            State::Off => {
                ui.label("Updates are not set up in this build.");
            }
            State::Checking => {
                ui.label("Checking…");
            }
            State::UpToDate => {
                ui.label("You have the newest version.");
            }
            State::NothingPublished => {
                ui.label("No release has been published yet.");
            }
            State::Downloading(v) => {
                ui.label(format!("Downloading {v}…"));
            }
            State::Ready(m, _) => {
                ui.label(format!("Version {} is ready to install.", m.version));
            }
            State::Portable(v) => {
                ui.horizontal(|ui| {
                    ui.label(format!("Version {v} is available."));
                    ui.hyperlink_to("Download it", RELEASES);
                });
            }
            State::Failed(e) => {
                ui.label(format!("Could not update: {e}"));
            }
        }
    });
}

/// The bar above the chat when an update is waiting. True when the app should
/// quit so the installer can continue.
pub fn update_bar(ui: &mut egui::Ui, u: &Updater, busy: bool, error: &mut Option<String>) -> bool {
    let State::Ready(m, _) = u.state() else {
        return false;
    };
    let press = theme::column(ui, |ui| {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let button = theme::button_width(ui, "Restart to update") + 8.0;
            let w = ui.available_width() - button;
            ui.allocate_ui_with_layout(
                egui::vec2(w, 38.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_width(w);
                    let text = format!("WinAssist {} is ready", m.version);
                    ui.add(egui::Label::new(text).truncate())
                        .on_hover_text(&m.notes);
                },
            );
            ui.add_enabled_ui(!busy, |ui| {
                theme::button(ui, "Restart to update", Kind::Primary)
                    .on_disabled_hover_text("Waiting for the current task to finish")
                    .clicked()
            })
            .inner
        })
        .inner
    });
    ui.add_space(8.0);
    theme::floor(ui, ui.min_rect());
    if !press {
        return false;
    }
    match u.install() {
        Ok(()) => true,
        Err(e) => {
            *error = Some(e);
            false
        }
    }
}
