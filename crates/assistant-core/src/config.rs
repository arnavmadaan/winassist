//! User settings, stored as JSON in `%APPDATA%\WinAssist\config.json`.
//! API keys are NOT stored here; they live in Windows Credential Manager.

use crate::llm::{ProviderKind, Reasoning};
use crate::policy::Policy;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderProfile {
    pub kind: ProviderKind,
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub reasoning: Reasoning,
}

impl ProviderProfile {
    pub fn defaults(kind: ProviderKind) -> Self {
        Self {
            kind,
            base_url: kind.default_base_url().into(),
            model: kind.default_model().into(),
            reasoning: Reasoning::Off,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub provider: ProviderProfile,
    #[serde(default)]
    pub policy: Policy,
    /// Folders file tools may access. Defaults to the user's profile folder.
    #[serde(default = "default_roots")]
    pub allowed_roots: Vec<PathBuf>,
    /// Hide to tray instead of quitting when the window is closed.
    #[serde(default = "yes")]
    pub close_to_tray: bool,
    /// Phone access (week 3).
    #[serde(default)]
    pub remote: RemoteSettings,
}

/// How the phone reaches this PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RemoteTransport {
    /// Cloudflare quick tunnel: works from anywhere, no account.
    #[default]
    Cloudflare,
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

impl Default for Config {
    fn default() -> Self {
        Self {
            provider: ProviderProfile::defaults(ProviderKind::DeepSeek),
            policy: Policy::default(),
            allowed_roots: default_roots(),
            close_to_tray: true,
            remote: RemoteSettings::default(),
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
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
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
    }
}
