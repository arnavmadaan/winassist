//! User settings, stored as JSON in `%APPDATA%\WinAssist\config.json`.
//! API keys are NOT stored here; they live in Windows Credential Manager.

use crate::llm::{ProviderKind, Reasoning};
use crate::policy::Policy;
use crate::screen::PixelPolicy;
use crate::speech::VoiceConfig;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderProfile {
    pub kind: ProviderKind,
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub reasoning: Reasoning,
    /// Override whether the model accepts images (screenshots). `None` uses the
    /// provider default (yes; if the model refuses one, the agent goes on without).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports_images: Option<bool>,
}

impl ProviderProfile {
    pub fn supports_images(&self) -> bool {
        self.supports_images
            .unwrap_or_else(|| self.kind.default_supports_images())
    }
    pub fn defaults(kind: ProviderKind) -> Self {
        Self {
            kind,
            base_url: kind.default_base_url().into(),
            model: kind.default_model().into(),
            reasoning: Reasoning::Off,
            supports_images: None,
        }
    }
}

/// The on-screen overlay ("Sky"): hotkey, what it captures, how it acts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlayConfig {
    pub enabled: bool,
    /// Global hotkey, e.g. "Ctrl+Alt+W".
    pub hotkey: String,
    /// Global hotkey that stops a running overlay task.
    pub stop_hotkey: String,
    /// Read the selected text when summoned.
    pub auto_attach_selection: bool,
    /// Attach a compact outline of the whole window when summoned (privacy: off).
    pub auto_attach_window: bool,
    /// Allow screenshots at all (each session still asks once unless the
    /// screenshot chip was added).
    pub allow_screenshots: bool,
    /// Try Ctrl+C when UI Automation can't read the selection.
    pub clipboard_fallback: bool,
    /// Executables the overlay never reads or controls (case-insensitive,
    /// `*` wildcard allowed).
    pub blocked_apps: Vec<String>,
    pub pixel_actions: PixelPolicy,
    /// Offer screen tools in the main chat window too.
    pub screen_tools_in_chat: bool,
    /// Turn on model thinking for overlay agent tasks.
    pub think_harder: bool,
    /// Last language used by the Translate quick action.
    pub translate_to: String,
}

impl Default for OverlayConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            hotkey: "Ctrl+Alt+W".into(),
            stop_hotkey: "Ctrl+Alt+Escape".into(),
            auto_attach_selection: true,
            auto_attach_window: false,
            allow_screenshots: true,
            clipboard_fallback: true,
            blocked_apps: vec![
                "1Password.exe".into(),
                "KeePass*.exe".into(),
                "KeePassXC.exe".into(),
                "Bitwarden.exe".into(),
                "Dashlane.exe".into(),
                "LastPass.exe".into(),
            ],
            pixel_actions: PixelPolicy::AskOnce,
            screen_tools_in_chat: true,
            think_harder: false,
            translate_to: "English".into(),
        }
    }
}

impl OverlayConfig {
    /// Is `exe` (a file name like "KeePassXC.exe") on the blocked list?
    pub fn is_blocked(&self, exe: &str) -> bool {
        let exe = exe.to_ascii_lowercase();
        self.blocked_apps
            .iter()
            .any(|p| glob_match(&p.to_ascii_lowercase(), &exe))
    }
}

/// Minimal `*` wildcard match (patterns and text already lowercased).
pub fn glob_match(pattern: &str, s: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == s,
        Some((head, tail)) => {
            s.starts_with(head)
                && (0..=s.len() - head.len())
                    .filter(|i| s.is_char_boundary(head.len() + i))
                    .any(|i| glob_match(tail, &s[head.len() + i..]))
        }
    }
}

/// Keeping WinAssist itself up to date.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateSettings {
    /// Look for a new version now and then and download it. Installing always
    /// waits for a click.
    pub automatic: bool,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self { automatic: true }
    }
}

/// Light or dark windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Appearance {
    /// Whatever Windows is set to.
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Which defaults the file was saved with, see [`Config::upgrade`].
    #[serde(default)]
    pub version: u32,
    pub provider: ProviderProfile,
    #[serde(default)]
    pub policy: Policy,
    /// Folders file tools may access. Defaults to the user's profile folder.
    #[serde(default = "default_roots")]
    pub allowed_roots: Vec<PathBuf>,
    /// Hide to tray instead of quitting when the window is closed.
    #[serde(default = "yes")]
    pub close_to_tray: bool,
    /// Start in the tray when the user signs in. The Windows Run key is the
    /// source of truth; the app refreshes this from it at startup.
    #[serde(default)]
    pub start_at_login: bool,
    #[serde(default)]
    pub overlay: OverlayConfig,
    /// Voice input.
    #[serde(default)]
    pub voice: VoiceConfig,
    /// Phone access (week 3).
    #[serde(default)]
    pub remote: RemoteSettings,
    #[serde(default)]
    pub updates: UpdateSettings,
    #[serde(default)]
    pub appearance: Appearance,
}

/// How the phone reaches this PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RemoteTransport {
    /// Cloudflare quick tunnel: works from anywhere, no account, but the
    /// address changes at every start.
    #[default]
    Cloudflare,
    /// Tailscale Funnel: a permanent address, free account.
    Tailscale,
    /// Cloudflare named tunnel: a permanent address on the user's own domain.
    CloudflareNamed,
    /// Same network only: http://<LAN IP>:port.
    Lan,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub transport: RemoteTransport,
    #[serde(default = "default_port")]
    pub port: u16,
    /// The address for [`RemoteTransport::CloudflareNamed`], e.g.
    /// "pc.example.com". The tunnel token lives in Credential Manager.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hostname: String,
    /// Let paired phones move the mouse and type.
    #[serde(default)]
    pub allow_control: bool,
    /// Ask before every change (not only risky ones) when the request came from a phone.
    #[serde(default)]
    pub confirm_all_from_phone: bool,
}

fn default_port() -> u16 {
    18765
}

impl Default for RemoteSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            transport: RemoteTransport::Cloudflare,
            port: default_port(),
            hostname: String::new(),
            allow_control: false,
            confirm_all_from_phone: false,
        }
    }
}

fn yes() -> bool {
    true
}

fn default_roots() -> Vec<PathBuf> {
    dirs::home_dir().into_iter().collect()
}

/// Raise this when a default changes and existing files should follow it.
const CONFIG_VERSION: u32 = 1;

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            provider: ProviderProfile::defaults(ProviderKind::DeepSeek),
            policy: Policy::default(),
            allowed_roots: default_roots(),
            close_to_tray: true,
            start_at_login: false,
            overlay: OverlayConfig::default(),
            voice: VoiceConfig::default(),
            remote: RemoteSettings::default(),
            updates: UpdateSettings::default(),
            appearance: Appearance::default(),
        }
    }
}

/// `%APPDATA%\WinAssist` on Windows, `~/.config/WinAssist` elsewhere.
pub fn app_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("WinAssist")
}

impl Config {
    pub fn path() -> PathBuf {
        app_dir().join("config.json")
    }

    /// Load, falling back to defaults if the file is missing or unreadable.
    pub fn load() -> Self {
        Self::load_from(&Self::path())
    }

    fn load_from(path: &std::path::Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let read = serde_json::from_str(&text).map(Self::upgrade);
        read.unwrap_or_else(|e| {
            // The next save would overwrite it, so keep a copy to recover from.
            let kept = path.with_extension("json.broken");
            tracing::warn!("settings file is damaged ({e}); using defaults, copy in {kept:?}");
            let _ = std::fs::copy(path, kept);
            Self::default()
        })
    }

    /// Every setting is written to the file, so a file from an older version
    /// also holds the defaults nobody chose. Replace those that changed.
    fn upgrade(mut self) -> Self {
        if self.version < 1 {
            let (o, new) = (&mut self.overlay, OverlayConfig::default());
            // Claude's desktop app takes this one.
            if o.hotkey == "Ctrl+Alt+Space" {
                o.hotkey = new.hotkey;
            }
            o.screen_tools_in_chat = new.screen_tools_in_chat;
            if o.pixel_actions == PixelPolicy::AskEach {
                o.pixel_actions = new.pixel_actions;
            }
        }
        self.version = self.version.max(CONFIG_VERSION);
        self
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::path();
        std::fs::create_dir_all(path.parent().unwrap())?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_files_get_defaults() {
        let c: Config =
            serde_json::from_str(r#"{"provider":{"kind":"deepseek","base_url":"u","model":"m"}}"#)
                .unwrap();
        assert!(c.close_to_tray);
        assert_eq!(c.provider.reasoning, Reasoning::Off);
        assert!(!c.remote.enabled);
        assert_eq!(c.remote.port, 18765);
        assert!(c.updates.automatic);
        assert_eq!(c.overlay.hotkey, "Ctrl+Alt+W");
        assert_eq!(c.voice, VoiceConfig::default());
        assert!(c.provider.supports_images());
    }

    #[test]
    fn old_defaults_follow_new_ones_once() {
        let old = |hotkey: &str, version: &str| -> Config {
            let text = format!(
                r#"{{{version}"provider":{{"kind":"custom","base_url":"u","model":"m"}},
                "overlay":{{"hotkey":"{hotkey}","screen_tools_in_chat":false,"pixel_actions":"ask_each"}}}}"#
            );
            serde_json::from_str::<Config>(&text).unwrap().upgrade()
        };
        let c = old("Ctrl+Alt+Space", "");
        assert_eq!(c.overlay.hotkey, "Ctrl+Alt+W");
        assert!(c.overlay.screen_tools_in_chat);
        assert_eq!(c.overlay.pixel_actions, PixelPolicy::AskOnce);
        // A shortcut someone picked stays, and so does anything saved since.
        assert_eq!(old("Ctrl+Alt+K", "").overlay.hotkey, "Ctrl+Alt+K");
        let c = old("Ctrl+Alt+Space", r#""version":1,"#);
        assert_eq!(c.overlay.hotkey, "Ctrl+Alt+Space");
        assert!(!c.overlay.screen_tools_in_chat);
        assert_eq!(c.overlay.pixel_actions, PixelPolicy::AskEach);
    }

    #[test]
    fn damaged_settings_are_kept_aside() {
        let dir = std::env::temp_dir().join(format!("winassist-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.json");
        std::fs::write(&p, "{\"provider\": oops").unwrap();
        assert!(Config::load_from(&p).close_to_tray);
        let kept = std::fs::read_to_string(dir.join("config.json.broken")).unwrap();
        assert!(kept.contains("oops"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn blocked_apps_match_wildcards() {
        let o = OverlayConfig::default();
        assert!(o.is_blocked("KeePass.exe"));
        assert!(o.is_blocked("keepass2.EXE"));
        assert!(o.is_blocked("1password.exe"));
        assert!(!o.is_blocked("notepad.exe"));
        assert!(glob_match("a*b*c", "axxbyyc"));
        assert!(!glob_match("a*b", "ab_"));
    }
}
