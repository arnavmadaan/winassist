//! Settings sections for the phone address and updates, and the update bar.

use crate::updater::{State, Updater, VERSION};
use assistant_core::config::{RemoteSettings, RemoteTransport, UpdateSettings};
use assistant_remote::tunnel::TunnelState;
use eframe::egui::{self, Color32, RichText, TextEdit};

const RELEASES: &str = "https://github.com/arnavmadaan/winassist/releases/latest";

/// How the phone reaches this PC. `token` is the paste box for a new
/// Cloudflare tunnel token.
pub fn phone_address(ui: &mut egui::Ui, r: &mut RemoteSettings, token: &mut String) {
    let t = &mut r.transport;
    ui.radio_value(
        t,
        RemoteTransport::Tailscale,
        "Permanent address, free (needs a Tailscale account)",
    );
    ui.radio_value(
        t,
        RemoteTransport::CloudflareNamed,
        "Permanent address on my own domain (Cloudflare)",
    );
    ui.radio_value(
        t,
        RemoteTransport::Cloudflare,
        "Temporary address, no account (pair again after each restart)",
    );
    ui.radio_value(t, RemoteTransport::Lan, "Same Wi-Fi only");
    if r.transport == RemoteTransport::CloudflareNamed {
        ui.indent("named-tunnel", |ui| {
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
            ui.horizontal(|ui| {
                ui.label("Address");
                ui.add(TextEdit::singleline(&mut r.hostname).hint_text("pc.example.com"));
            });
            ui.horizontal(|ui| {
                ui.label("Tunnel token");
                let saved = crate::remote::tunnel_token().is_some();
                ui.add(TextEdit::singleline(token).password(true).hint_text(if saved {
                    "Saved (paste to replace)"
                } else {
                    "Paste the command or token"
                }));
            });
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
    match state {
        TunnelState::Stopped => ui.label("Off."),
        TunnelState::Starting(s) => ui.label(format!("Starting: {s}…")),
        TunnelState::Online(u) => ui.label(format!("Online at {u} · {phones} phone(s) connected")),
        TunnelState::Failed(e) => ui.label(format!("Problem: {e}")),
        TunnelState::NeedsAction { text, url } => {
            ui.colored_label(Color32::from_rgb(217, 119, 6), text);
            match url {
                Some(u) => ui.hyperlink_to("Open the page", u),
                None => ui.label(""),
            }
        }
    };
}

pub fn updates(ui: &mut egui::Ui, u: &Updater, s: &mut UpdateSettings) {
    ui.heading("Updates");
    let state = u.state();
    ui.label(format!("WinAssist {VERSION}"));
    ui.checkbox(
        &mut s.automatic,
        "Download new versions automatically (installing waits for your click)",
    );
    let busy = matches!(state, State::Checking | State::Downloading(_) | State::Off);
    if ui
        .add_enabled(!busy, egui::Button::new("Check for updates"))
        .clicked()
    {
        u.check_now();
    }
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
}

/// The bar above the chat when an update is waiting. True when the app should
/// quit so the installer can continue.
pub fn update_bar(ui: &mut egui::Ui, u: &Updater, busy: bool, error: &mut Option<String>) -> bool {
    let State::Ready(m, _) = u.state() else {
        return false;
    };
    let mut quit = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(format!("WinAssist {} is ready.", m.version))
            .on_hover_text(&m.notes);
        if ui
            .add_enabled(!busy, egui::Button::new("Restart to update"))
            .on_disabled_hover_text("Waiting for the current task to finish")
            .clicked()
        {
            match u.install() {
                Ok(()) => quit = true,
                Err(e) => *error = Some(e),
            }
        }
    });
    quit
}
