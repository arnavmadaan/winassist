//! Phone access: owns the hub, pairing store, local server and tunnel, and
//! bridges phone messages into the chat worker.

use crate::phone_sky::Request;
use crate::worker::{Command, UiEvent, UiSink};
use assistant_core::ToolRegistry;
use assistant_core::config::{Config, RemoteSettings, RemoteTransport};
use assistant_remote::crypto::{KeyPair, b64, unb64};
use assistant_remote::hub::{Hub, Inbound};
use assistant_remote::pairing::{Device, Pairing};
use assistant_remote::protocol::{ConfigView, PcMsg, PhoneMsg, ToolInfo};
use assistant_remote::server::{ServerState, serve};
use assistant_remote::tunnel::{Tunnel, TunnelState};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

struct Running {
    settings: RemoteSettings,
    /// Cloudflare tunnel token in use, to notice when it is replaced.
    token: Option<String>,
    server: tokio::task::JoinHandle<()>,
    tunnel: Tunnel,
}

pub struct Remote {
    pub hub: Arc<Hub>,
    pairing: Arc<Pairing>,
    allow_control: Arc<AtomicBool>,
    running: Mutex<Option<Running>>,
    server_error: Arc<Mutex<Option<String>>>,
    handle: tokio::runtime::Handle,
    data_dir: PathBuf,
    /// The saved settings, for the phone Settings screen.
    config: Mutex<Config>,
    tools: Mutex<Vec<ToolInfo>>,
}

const TUNNEL_TOKEN_TARGET: &str = "WinAssist/cloudflare-tunnel-token";

/// The saved Cloudflare tunnel token (Credential Manager on Windows).
pub fn tunnel_token() -> Option<String> {
    crate::secrets::read_named(TUNNEL_TOKEN_TARGET)
}

pub fn save_tunnel_token(pasted: &str) -> Result<(), String> {
    let t = assistant_remote::permanent::clean_token(pasted)?;
    crate::secrets::write_named(TUNNEL_TOKEN_TARGET, &t).map_err(|e| e.to_string())
}

const KEY_TARGET: &str = "WinAssist/phone-pairing-key";

/// The PC's long-term key: Credential Manager on Windows, a private file elsewhere.
fn load_or_create_key(data_dir: &std::path::Path) -> KeyPair {
    let parse = |s: &str| -> Option<KeyPair> {
        let b: [u8; 32] = unb64(s).ok()?.try_into().ok()?;
        Some(KeyPair::from_secret_bytes(b))
    };
    #[cfg(windows)]
    {
        let _ = data_dir;
        if let Some(k) = crate::secrets::read_named(KEY_TARGET)
            .as_deref()
            .and_then(parse)
        {
            return k;
        }
        let k = KeyPair::generate();
        if let Err(e) = crate::secrets::write_named(KEY_TARGET, &b64(&k.secret_bytes())) {
            tracing::error!("could not store the pairing key: {e}");
        }
        k
    }
    #[cfg(not(windows))]
    {
        let _ = KEY_TARGET;
        let path = data_dir.join("phone-pairing-key");
        if let Some(k) = std::fs::read_to_string(&path)
            .ok()
            .as_deref()
            .and_then(parse)
        {
            return k;
        }
        let k = KeyPair::generate();
        let _ = std::fs::create_dir_all(data_dir);
        let _ = std::fs::write(&path, b64(&k.secret_bytes()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        k
    }
}

fn pc_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "My PC".into())
}

impl Remote {
    pub fn new(
        handle: tokio::runtime::Handle,
        data_dir: PathBuf,
    ) -> (Arc<Self>, mpsc::UnboundedReceiver<Inbound>) {
        let (hub, inbox) = Hub::new();
        let key = load_or_create_key(&data_dir);
        let pairing = Arc::new(Pairing::open(data_dir.join("paired-phones.json"), key));
        let r = Arc::new(Self {
            hub,
            pairing,
            allow_control: Arc::new(AtomicBool::new(false)),
            running: Mutex::new(None),
            server_error: Arc::new(Mutex::new(None)),
            handle,
            data_dir,
            config: Mutex::new(Config::default()),
            tools: Mutex::new(vec![]),
        });
        (r, inbox)
    }

    pub fn set_tools(&self, registry: &ToolRegistry) {
        let mut tools: Vec<ToolInfo> = registry
            .names()
            .filter_map(|n| registry.get(n))
            .map(|t| {
                let s = t.spec();
                ToolInfo {
                    name: s.name,
                    description: s.description,
                }
            })
            .collect();
        tools.sort_by(|a, b| a.name.cmp(&b.name));
        *self.tools.lock().unwrap() = tools;
    }

    pub fn config(&self) -> Config {
        self.config.lock().unwrap().clone()
    }

    pub fn config_view(&self) -> ConfigView {
        let cfg = self.config();
        let has_key = crate::secrets::get(cfg.provider.kind).is_some();
        let voice = match cfg
            .voice
            .resolve(cfg.provider.kind, crate::secrets::get_speech)
        {
            Ok(t) => format!("Ready: recordings go to {}.", t.service.label()),
            Err(e) => e,
        };
        assistant_remote::settings::view(&cfg, has_key, voice, &self.tools.lock().unwrap())
    }

    /// Remember the saved settings and, when `changed_by` is set, tell the phones.
    pub fn set_config(&self, cfg: &Config, changed_by: Option<&str>) {
        *self.config.lock().unwrap() = cfg.clone();
        if let Some(by) = changed_by {
            self.hub.publish(PcMsg::Config {
                config: Box::new(self.config_view()),
                changed_by: Some(by.into()),
            });
        }
    }

    /// Start, restart or stop to match the settings.
    pub fn apply(&self, s: &RemoteSettings, model: &str) {
        self.allow_control.store(s.allow_control, Ordering::SeqCst);
        *self.hub.hello.lock().unwrap() = PcMsg::Hello {
            pc_name: pc_name(),
            version: crate::updater::VERSION.into(),
            model: model.into(),
            allow_control: s.allow_control,
        };
        // Phones that are already connected learn about changes too.
        self.hub.publish(self.hub.hello.lock().unwrap().clone());
        let token = (s.transport == RemoteTransport::CloudflareNamed)
            .then(tunnel_token)
            .flatten();
        let mut running = self.running.lock().unwrap();
        let same = running.as_ref().is_some_and(|r| {
            r.settings.transport == s.transport
                && r.settings.port == s.port
                && r.settings.hostname == s.hostname
                && r.token == token
                && !r.server.is_finished()
        });
        if s.enabled && same {
            return;
        }
        if let Some(r) = running.take() {
            r.server.abort();
            drop(r.tunnel);
        }
        self.pairing.cancel_pairing();
        if !s.enabled {
            return;
        }
        *self.server_error.lock().unwrap() = None;
        let mut st = ServerState::new(self.pairing.clone(), self.hub.clone());
        st.allow_control = self.allow_control.clone();
        #[cfg(windows)]
        {
            st.screen = Some(Arc::new(assistant_remote::winscreen::GdiScreen));
            st.input = Some(Arc::new(assistant_remote::winscreen::SendInputSink));
        }
        #[cfg(not(windows))]
        {
            st.screen = Some(Arc::new(
                assistant_remote::testpattern::TestPattern::default(),
            ));
        }
        let st = Arc::new(st);
        let bind = match s.transport {
            RemoteTransport::Lan => std::net::Ipv4Addr::UNSPECIFIED,
            _ => std::net::Ipv4Addr::LOCALHOST,
        };
        let (port, err) = (s.port, self.server_error.clone());
        let _guard = self.handle.enter();
        let server = self.handle.spawn(async move {
            match tokio::net::TcpListener::bind((bind, port)).await {
                Ok(l) => {
                    tracing::info!("phone server on {bind}:{port}");
                    if let Err(e) = serve(l, st).await {
                        *err.lock().unwrap() = Some(format!("server stopped: {e}"));
                    }
                }
                Err(e) => {
                    *err.lock().unwrap() =
                        Some(format!("port {port} is busy ({e}); pick another port"))
                }
            }
        });
        let tunnel = match s.transport {
            RemoteTransport::Lan => Tunnel::lan(port),
            RemoteTransport::Cloudflare => Tunnel::cloudflare(self.data_dir.join("bin"), port),
            RemoteTransport::Tailscale => Tunnel::tailscale(port),
            RemoteTransport::CloudflareNamed => Tunnel::cloudflare_named(
                self.data_dir.join("bin"),
                port,
                &s.hostname,
                token.clone(),
            ),
        };
        *running = Some(Running {
            settings: s.clone(),
            token,
            server,
            tunnel,
        });
    }

    pub fn state(&self) -> TunnelState {
        if let Some(e) = self.server_error.lock().unwrap().clone() {
            return TunnelState::Failed(e);
        }
        self.running
            .lock()
            .unwrap()
            .as_ref()
            .map(|r| r.tunnel.state.borrow().clone())
            .unwrap_or(TunnelState::Stopped)
    }

    /// A one-time pairing link for the QR code.
    pub fn pair_link(&self) -> Result<String, String> {
        match self.state() {
            TunnelState::Online(url) => Ok(format!(
                "{url}/#{}",
                self.pairing.new_pairing_fragment(chrono::Utc::now())
            )),
            TunnelState::Starting(s) => Err(format!("Still starting: {s}…")),
            TunnelState::Failed(e) => Err(e),
            TunnelState::NeedsAction { text, .. } => Err(text),
            TunnelState::Stopped => Err("Turn on phone access and save first.".into()),
        }
    }

    pub fn pairing_open(&self) -> bool {
        self.pairing.pairing_open(chrono::Utc::now())
    }
    pub fn devices(&self) -> Vec<Device> {
        self.pairing.devices()
    }
    pub fn revoke(&self, id: &str) {
        self.pairing.revoke(id);
    }
    pub fn phones_connected(&self) -> usize {
        self.hub.phones_connected()
    }
}

fn sky(cmd: &mpsc::UnboundedSender<Command>, r: Request) {
    let _ = cmd.send(Command::PhoneSky(r));
}

/// Act on what phones send.
pub async fn bridge(
    remote: Arc<Remote>,
    mut inbox: mpsc::UnboundedReceiver<Inbound>,
    sink: UiSink,
    cmd: mpsc::UnboundedSender<Command>,
) {
    let hub = remote.hub.clone();
    while let Some(Inbound { device, msg }) = inbox.recv().await {
        match msg {
            PhoneMsg::Send { text } => {
                let text: String = text.chars().take(8000).collect();
                if text.trim().is_empty() {
                    continue;
                }
                hub.publish(PcMsg::User {
                    text: text.clone(),
                    from: device.clone(),
                });
                sink.send(UiEvent::RemoteUser {
                    text: text.clone(),
                    device,
                });
                let _ = cmd.send(Command::SendFromPhone(text));
            }
            PhoneMsg::Approve { id, allow } => {
                if let Some(r) = hub.approvals.resolve(id, allow, &device) {
                    hub.publish(r);
                    sink.send(UiEvent::Refresh);
                }
            }
            PhoneMsg::Stop => {
                for r in hub.approvals.deny_all(&device) {
                    hub.publish(r);
                }
                let _ = cmd.send(Command::Stop);
                sink.send(UiEvent::Refresh);
            }
            PhoneMsg::NewChat => {
                for r in hub.approvals.deny_all(&device) {
                    hub.publish(r);
                }
                let _ = cmd.send(Command::NewChat);
                hub.publish(PcMsg::ChatCleared);
                sink.send(UiEvent::ChatCleared);
            }
            PhoneMsg::GetConfig => hub.publish(PcMsg::Config {
                config: Box::new(remote.config_view()),
                changed_by: None,
            }),
            PhoneMsg::SetConfig { config } => {
                let current = remote.config();
                let known: Vec<String> = remote
                    .tools
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|t| t.name.clone())
                    .collect();
                let result = config.apply_to(&current, &known).and_then(|new| {
                    if new.start_at_login != current.start_at_login {
                        crate::autostart::set(new.start_at_login)
                            .map_err(|e| format!("Could not change start at login: {e}"))?;
                    }
                    if let Some(k) = &config.api_key {
                        crate::secrets::set(new.provider.kind, k.trim())
                            .map_err(|e| format!("Could not save the key: {e}"))?;
                    }
                    new.save()
                        .map_err(|e| format!("Could not save settings: {e}"))?;
                    Ok(new)
                });
                match result {
                    Ok(new) => {
                        tracing::info!(device = %device, "settings changed from a phone");
                        remote.apply(&new.remote, &new.provider.model);
                        remote.set_config(&new, Some(&device));
                        let _ = cmd.send(Command::UpdateConfig(Box::new(new.clone())));
                        sink.send(UiEvent::ConfigChanged {
                            cfg: Box::new(new),
                            device,
                        });
                    }
                    Err(text) => hub.publish(PcMsg::ConfigError { text }),
                }
            }
            PhoneMsg::Tool { req, name, args } => {
                let _ = cmd.send(Command::PhoneTool {
                    req,
                    name,
                    args,
                    device,
                });
            }
            PhoneMsg::Voice { req, data } => {
                match assistant_remote::settings::decode_phone_audio(&data) {
                    Ok(audio) => {
                        let _ = cmd.send(Command::Transcribe {
                            audio,
                            reply: crate::voice::TranscriptTo::Phone { req },
                        });
                    }
                    Err(text) => hub.publish(PcMsg::Transcript {
                        req,
                        ok: false,
                        text,
                        send: false,
                    }),
                }
            }
            PhoneMsg::Wallpaper { req, data, style } => {
                let dir = remote.data_dir.join("wallpapers");
                let saved = tokio::task::spawn_blocking(move || {
                    assistant_remote::settings::save_phone_wallpaper(&dir, &data)
                })
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
                match saved {
                    Ok(path) => {
                        let mut args = serde_json::json!({ "path": path });
                        if let Some(s) = style {
                            args["style"] = s.into();
                        }
                        let _ = cmd.send(Command::PhoneTool {
                            req,
                            name: "wallpaper_set".into(),
                            args,
                            device,
                        });
                    }
                    Err(e) => hub.publish(PcMsg::ToolResult {
                        req,
                        name: "wallpaper_set".into(),
                        ok: false,
                        output: serde_json::json!({ "error": e }),
                    }),
                }
            }
            PhoneMsg::SkyContext => sky(&cmd, Request::Context),
            PhoneMsg::SkyQuick { action } => sky(&cmd, Request::Quick(action)),
            PhoneMsg::SkyReplace { text } => sky(&cmd, Request::Replace(text)),
            PhoneMsg::SkyUndo => sky(&cmd, Request::Undo),
            PhoneMsg::FocusWindow { hwnd } => sky(&cmd, Request::Focus(hwnd)),
            // Ping, screen and input are handled per connection in the server.
            PhoneMsg::Ping
            | PhoneMsg::Screen { .. }
            | PhoneMsg::FrameAck { .. }
            | PhoneMsg::Input(_) => {}
        }
    }
}
