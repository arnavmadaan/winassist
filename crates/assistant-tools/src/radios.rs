//! Turn the Wi-Fi and Bluetooth radios on or off (WinRT `Windows.Devices.Radios`),
//! and open Settings pages as a fallback for anything not automated.

use assistant_core::policy::Risk;
use assistant_core::tools::{Assessment, ToolContext, ToolError, ToolRegistry, TypedTool};
use async_trait::async_trait;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub fn register(r: &mut ToolRegistry) {
    r.register(RadioSet).register(SettingsOpen);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum RadioKind {
    Wifi,
    Bluetooth,
}

#[derive(Deserialize, JsonSchema)]
pub struct RadioArgs {
    pub radio: RadioKind,
    /// true = on, false = off.
    pub on: bool,
}

pub fn radio_risk(a: &RadioArgs) -> Risk {
    // Turning Wi-Fi off can take the PC (and WinAssist) offline.
    if a.radio == RadioKind::Wifi && !a.on {
        Risk::Dangerous
    } else {
        Risk::Normal
    }
}

pub struct RadioSet;
#[async_trait]
impl TypedTool for RadioSet {
    type Args = RadioArgs;
    const NAME: &'static str = "radio_set";
    const DESCRIPTION: &'static str = "Turn the Wi-Fi or Bluetooth radio on or off.";
    fn assess(&self, a: &RadioArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        let name = match a.radio {
            RadioKind::Wifi => "Wi-Fi",
            RadioKind::Bluetooth => "Bluetooth",
        };
        Ok(Assessment {
            risk: radio_risk(a),
            summary: format!(
                "Turn {name} {}{}",
                if a.on { "on" } else { "off" },
                if radio_risk(a) == Risk::Dangerous {
                    " (this PC may go offline)"
                } else {
                    ""
                }
            ),
        })
    }
    async fn run(&self, a: RadioArgs, _: &ToolContext) -> Result<Value, ToolError> {
        let before = state(a.radio).await?;
        platform::set(a.radio, a.on).await?;
        let after = state(a.radio).await?;
        Ok(json!({ "radio": a.radio, "state": after, "previous": before }))
    }
}

/// "on", "off" or "disabled" (hardware switch / airplane mode policy).
pub async fn state(kind: RadioKind) -> Result<String, ToolError> {
    platform::state(kind).await
}

/// Settings pages the model may open (`ms-settings:` URIs). An allowlist keeps
/// this from becoming a generic URL launcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SettingsPage {
    Home,
    Display,
    NightLight,
    Sound,
    Bluetooth,
    Wifi,
    Network,
    Personalization,
    Background,
    Colors,
    Themes,
    Taskbar,
    StartMenu,
    Notifications,
    Power,
    Battery,
    Storage,
    Apps,
    DefaultApps,
    Startup,
    DateTime,
    Language,
    Mouse,
    Keyboard,
    Printers,
    WindowsUpdate,
    Privacy,
    About,
}

impl SettingsPage {
    pub fn uri(self) -> &'static str {
        match self {
            Self::Home => "ms-settings:",
            Self::Display => "ms-settings:display",
            Self::NightLight => "ms-settings:nightlight",
            Self::Sound => "ms-settings:sound",
            Self::Bluetooth => "ms-settings:bluetooth",
            Self::Wifi => "ms-settings:network-wifi",
            Self::Network => "ms-settings:network-status",
            Self::Personalization => "ms-settings:personalization",
            Self::Background => "ms-settings:personalization-background",
            Self::Colors => "ms-settings:colors",
            Self::Themes => "ms-settings:themes",
            Self::Taskbar => "ms-settings:taskbar",
            Self::StartMenu => "ms-settings:personalization-start",
            Self::Notifications => "ms-settings:notifications",
            Self::Power => "ms-settings:powersleep",
            Self::Battery => "ms-settings:batterysaver",
            Self::Storage => "ms-settings:storagesense",
            Self::Apps => "ms-settings:appsfeatures",
            Self::DefaultApps => "ms-settings:defaultapps",
            Self::Startup => "ms-settings:startupapps",
            Self::DateTime => "ms-settings:dateandtime",
            Self::Language => "ms-settings:regionlanguage",
            Self::Mouse => "ms-settings:mousetouchpad",
            Self::Keyboard => "ms-settings:typing",
            Self::Printers => "ms-settings:printers",
            Self::WindowsUpdate => "ms-settings:windowsupdate",
            Self::Privacy => "ms-settings:privacy",
            Self::About => "ms-settings:about",
        }
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct SettingsArgs {
    pub page: SettingsPage,
}

pub struct SettingsOpen;
#[async_trait]
impl TypedTool for SettingsOpen {
    type Args = SettingsArgs;
    const NAME: &'static str = "settings_open";
    const DESCRIPTION: &'static str = "Open a page of the Windows Settings app, for changes no other tool can make (e.g. PIN pairing, night light, power plans).";
    fn assess(&self, a: &SettingsArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        Ok(Assessment {
            risk: Risk::Normal,
            summary: format!("Open Settings ({})", a.page.uri()),
        })
    }
    async fn run(&self, a: SettingsArgs, _: &ToolContext) -> Result<Value, ToolError> {
        let uri = a.page.uri();
        platform::open_uri(uri).await?;
        Ok(json!({ "opened": uri }))
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use crate::winutil::failed;
    use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind as WinKind, RadioState};

    fn find(kind: RadioKind) -> Result<Radio, ToolError> {
        let want = match kind {
            RadioKind::Wifi => WinKind::WiFi,
            RadioKind::Bluetooth => WinKind::Bluetooth,
        };
        let radios = Radio::GetRadiosAsync()
            .and_then(|op| op.join())
            .map_err(|e| failed("could not list radios", e.message()))?;
        radios
            .into_iter()
            .find(|r| r.Kind().ok() == Some(want))
            .ok_or_else(|| {
                ToolError::Unsupported(format!(
                    "this PC has no {} radio",
                    if kind == RadioKind::Wifi {
                        "Wi-Fi"
                    } else {
                        "Bluetooth"
                    }
                ))
            })
    }

    fn name(s: RadioState) -> String {
        match s {
            RadioState::On => "on",
            RadioState::Off => "off",
            RadioState::Disabled => "disabled",
            _ => "unknown",
        }
        .into()
    }

    pub async fn state(kind: RadioKind) -> Result<String, ToolError> {
        tokio::task::spawn_blocking(move || {
            let _com = crate::winutil::ComGuard::new();
            let r = find(kind)?;
            Ok(name(
                r.State().map_err(|e| failed("radio state", e.message()))?,
            ))
        })
        .await
        .map_err(|e| ToolError::Failed(e.into()))?
    }

    pub async fn set(kind: RadioKind, on: bool) -> Result<(), ToolError> {
        tokio::task::spawn_blocking(move || {
            let _com = crate::winutil::ComGuard::new();
            let access = Radio::RequestAccessAsync()
                .and_then(|op| op.join())
                .map_err(|e| failed("radio access", e.message()))?;
            if access != RadioAccessStatus::Allowed {
                return Err(ToolError::Denied(
                    "Windows did not allow radio control (check Settings > Privacy > Radios)".into(),
                ));
            }
            let r = find(kind)?;
            let want = if on { RadioState::On } else { RadioState::Off };
            let res = r
                .SetStateAsync(want)
                .and_then(|op| op.join())
                .map_err(|e| failed("could not switch the radio", e.message()))?;
            if res != RadioAccessStatus::Allowed {
                return Err(ToolError::Denied(format!(
                    "Windows refused to switch the radio (status {}); airplane mode or a policy may block it",
                    res.0
                )));
            }
            Ok(())
        })
        .await
        .map_err(|e| ToolError::Failed(e.into()))?
    }

    pub async fn open_uri(uri: &'static str) -> Result<(), ToolError> {
        tokio::task::spawn_blocking(move || crate::processes::shell_open(uri))
            .await
            .map_err(|e| ToolError::Failed(e.into()))?
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;
    fn no() -> ToolError {
        ToolError::Unsupported("radios and the Settings app are only available on Windows".into())
    }
    pub async fn state(_: RadioKind) -> Result<String, ToolError> {
        Err(no())
    }
    pub async fn set(_: RadioKind, _: bool) -> Result<(), ToolError> {
        Err(no())
    }
    pub async fn open_uri(_: &'static str) -> Result<(), ToolError> {
        Err(no())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn radio_risks() {
        let ctx = ToolContext::default();
        let off = RadioArgs {
            radio: RadioKind::Wifi,
            on: false,
        };
        assert_eq!(RadioSet.assess(&off, &ctx).unwrap().risk, Risk::Dangerous);
        let bt = RadioArgs {
            radio: RadioKind::Bluetooth,
            on: false,
        };
        assert_eq!(RadioSet.assess(&bt, &ctx).unwrap().risk, Risk::Normal);
        assert_eq!(
            RadioSet.assess(&bt, &ctx).unwrap().summary,
            "Turn Bluetooth off"
        );
    }
    #[test]
    fn settings_uris_are_ms_settings() {
        let a: SettingsArgs = serde_json::from_value(json!({"page": "night_light"})).unwrap();
        assert_eq!(a.page.uri(), "ms-settings:nightlight");
        assert!(serde_json::from_value::<SettingsArgs>(json!({"page": "https://evil"})).is_err());
    }
}
