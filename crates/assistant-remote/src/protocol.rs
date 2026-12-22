//! Messages inside the encrypted channel (JSON, tagged by `t`).

use assistant_core::AgentEvent;
use assistant_core::config::{ProviderProfile, RemoteSettings};
use assistant_core::policy::{Policy, Risk};
use assistant_core::speech::SpeechService;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Phone → PC.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum PhoneMsg {
    /// A chat message from the phone.
    Send {
        text: String,
    },
    /// Stop the running turn.
    Stop,
    NewChat,
    /// Answer an approval request.
    Approve {
        id: u64,
        allow: bool,
    },
    /// Start/stop the screen stream.
    Screen {
        on: bool,
        #[serde(default)]
        fps: Option<u32>,
        #[serde(default)]
        max_width: Option<u32>,
        /// Index into the list sent as [`PcMsg::Monitors`]; 0 is the primary.
        #[serde(default)]
        monitor: usize,
    },
    /// The phone has drawn this frame. Once a phone acknowledges frames, the
    /// PC stops sending while two are still on their way, so a slow link shows
    /// the present instead of a growing backlog.
    FrameAck {
        seq: u64,
    },
    /// Remote input (only honoured when "allow control" is on).
    Input(InputEvent),
    /// Sky from the phone: read the app in front on the PC and its selected
    /// text. Answered with [`PcMsg::SkyContext`]. This and the messages below
    /// need "allow control".
    SkyContext,
    /// Run a quick action on the selection read last.
    SkyQuick {
        action: SkyAction,
    },
    /// Put `text` in place of that selection.
    SkyReplace {
        text: String,
    },
    /// Undo the last replace.
    SkyUndo,
    /// Bring a window to the front, then answer like `SkyContext`.
    FocusWindow {
        hwnd: u64,
    },
    /// Run one settings tool directly, without the model (phone Settings
    /// screen). Only tools in [`PHONE_TOOLS`] are accepted; the normal risk
    /// assessment and approval rules still apply.
    Tool {
        req: u64,
        name: String,
        #[serde(default)]
        args: Value,
    },
    /// A picture from the phone to use as the wallpaper (base64 JPEG/PNG).
    Wallpaper {
        req: u64,
        data: String,
        #[serde(default)]
        style: Option<String>,
    },
    /// Something said into the phone: a 16-bit PCM WAV (base64). Answered with
    /// [`PcMsg::Transcript`]; the audio is not kept.
    Voice {
        req: u64,
        data: String,
    },
    /// Ask for the WinAssist settings.
    GetConfig,
    /// Change the WinAssist settings (phone access settings excluded).
    SetConfig {
        config: ConfigUpdate,
    },
    Ping,
}

/// What a phone can ask Sky to do with the selected text.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SkyAction {
    Rewrite,
    Shorter,
    FixGrammar,
    Formal,
    Casual,
    Explain,
    Translate {
        to: String,
    },
    /// The user's own words about the selection.
    Custom {
        prompt: String,
    },
}

/// An open window on the PC.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WindowEntry {
    pub hwnd: u64,
    pub app: String,
    pub title: String,
}

/// A monitor of the PC, in pixels.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MonitorInfo {
    pub w: u32,
    pub h: u32,
    pub primary: bool,
}

/// Tools the phone Settings screen may call directly.
pub const PHONE_TOOLS: &[&str] = &[
    "personalization_get",
    "wallpaper_list",
    "wallpaper_set",
    "theme_set",
    "accent_color_set",
    "taskbar_set",
    "volume_get",
    "volume_set",
    "brightness_get",
    "brightness_set",
    "wifi_list",
    "wifi_connect",
    "wifi_disconnect",
    "bluetooth_list",
    "bluetooth_connect",
    "bluetooth_disconnect",
    "bluetooth_pair",
    "bluetooth_unpair",
    "radio_set",
    "settings_open",
];

/// Largest wallpaper a phone may send (decoded bytes).
pub const MAX_WALLPAPER_BYTES: usize = 6 * 1024 * 1024;

/// WinAssist settings as shown on the phone. API keys are never sent; only
/// whether one is saved.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConfigView {
    pub provider: ProviderProfile,
    pub has_key: bool,
    pub providers: Vec<ProviderInfo>,
    pub policy: Policy,
    pub allowed_roots: Vec<String>,
    pub close_to_tray: bool,
    #[serde(default)]
    pub start_at_login: bool,
    /// Read-only on the phone: these can only be changed on the PC.
    pub remote: RemoteSettings,
    pub voice: VoiceView,
    pub tools: Vec<ToolInfo>,
}

/// Voice settings a phone can see and change. Service addresses, models and
/// keys stay on the PC.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VoiceView {
    pub service: SpeechService,
    pub auto_send: bool,
    /// (id, label) of every service.
    pub services: Vec<(SpeechService, String)>,
    /// Which service is ready, or what is missing.
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VoiceUpdate {
    pub service: SpeechService,
    pub auto_send: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProviderInfo {
    pub kind: assistant_core::llm::ProviderKind,
    pub label: String,
    pub base_url: String,
    pub models: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ToolInfo {
    pub name: String,
    pub description: String,
}

/// What a phone may change. Phone-access settings are deliberately absent.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConfigUpdate {
    pub provider: ProviderProfile,
    pub policy: Policy,
    pub allowed_roots: Vec<String>,
    pub close_to_tray: bool,
    /// Start in the tray at sign-in (Windows). Absent = keep as is.
    #[serde(default)]
    pub start_at_login: Option<bool>,
    /// Absent = keep as is.
    #[serde(default)]
    pub voice: Option<VoiceUpdate>,
    /// A new API key for `provider.kind` (write-only).
    #[serde(default)]
    pub api_key: Option<String>,
}

/// Coordinates are normalised to 0..1 of the monitor being shown.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InputEvent {
    Tap {
        x: f32,
        y: f32,
        #[serde(default)]
        right: bool,
    },
    DoubleTap {
        x: f32,
        y: f32,
    },
    Drag {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
    },
    /// Wheel notches; positive scrolls down.
    Scroll {
        x: f32,
        y: f32,
        dy: i32,
    },
    Text {
        text: String,
    },
    /// A key or chord such as "enter", "Ctrl+C", "Alt+Tab" or "win".
    Key {
        key: String,
    },
}

/// PC → phone.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum PcMsg {
    /// Sent once after the handshake.
    Hello {
        pc_name: String,
        version: String,
        model: String,
        allow_control: bool,
    },
    /// A user message, from the desktop or a phone.
    User {
        text: String,
        from: String,
    },
    Thinking,
    /// Part of a reply being written (not kept in history; `Assistant`
    /// carries the final text).
    AssistantDelta {
        text: String,
    },
    Assistant {
        text: String,
    },
    ToolStarted {
        id: String,
        name: String,
        summary: String,
        risk: Risk,
        args: Value,
    },
    ToolFinished {
        id: String,
        ok: bool,
        output: String,
    },
    ToolDenied {
        id: String,
    },
    Error {
        text: String,
    },
    TurnDone,
    Confirm {
        id: u64,
        tool: String,
        summary: String,
        risk: Risk,
        args: Value,
    },
    ConfirmResolved {
        id: u64,
        allow: bool,
        by: String,
    },
    Alarm {
        label: String,
        at: String,
    },
    ChatCleared,
    Frame {
        seq: u64,
        w: u32,
        h: u32,
        jpeg: String,
    },
    ScreenError {
        text: String,
    },
    /// The PC's monitors, sent when the screen stream starts.
    Monitors {
        list: Vec<MonitorInfo>,
        current: usize,
    },
    /// What is in front on the PC (after `SkyContext` or `FocusWindow`).
    SkyContext {
        app: String,
        title: String,
        /// The selected text, shortened for display.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selection: Option<String>,
        /// Can the selection be replaced in place?
        editable: bool,
        /// Why nothing could be read, if so.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        windows: Vec<WindowEntry>,
    },
    /// Result of a quick action.
    SkyResult {
        label: String,
        text: String,
        /// The text is meant to replace the selection (otherwise an answer).
        replace: bool,
    },
    /// Outcome of a replace, undo or failed Sky request.
    SkyNote {
        ok: bool,
        text: String,
    },
    /// Result of a [`PhoneMsg::Tool`] or [`PhoneMsg::Wallpaper`] request.
    ToolResult {
        req: u64,
        name: String,
        ok: bool,
        /// The tool's JSON output, or `{"error": "..."}`.
        output: Value,
    },
    /// Answer to [`PhoneMsg::Voice`]: the words, or what went wrong.
    Transcript {
        req: u64,
        ok: bool,
        text: String,
        /// Send it straight away (the "send as soon as I stop talking" setting).
        send: bool,
    },
    /// Current WinAssist settings (after a GetConfig or any change).
    Config {
        config: Box<ConfigView>,
        /// Who changed it ("PC" or a phone name); absent for a plain read.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        changed_by: Option<String>,
    },
    /// A SetConfig was rejected.
    ConfigError {
        text: String,
    },
    Pong,
}

/// Longest tool output forwarded to phones (the desktop shows it all).
pub const MAX_PHONE_OUTPUT: usize = 4000;

impl PcMsg {
    /// `None` for events phones don't need (token usage).
    pub fn from_agent(e: &AgentEvent) -> Option<Self> {
        Some(match e {
            AgentEvent::Thinking => Self::Thinking,
            AgentEvent::AssistantDelta(t) => Self::AssistantDelta { text: t.clone() },
            AgentEvent::AssistantText(t) => Self::Assistant { text: t.clone() },
            AgentEvent::ToolStarted {
                id,
                name,
                summary,
                risk,
                args,
            } => Self::ToolStarted {
                id: id.clone(),
                name: name.clone(),
                summary: summary.clone(),
                risk: *risk,
                // Already redacted by the agent; redact again in case an
                // event was built elsewhere.
                args: assistant_core::tools::redact_secrets(args),
            },
            AgentEvent::ToolFinished { id, ok, output } => Self::ToolFinished {
                id: id.clone(),
                ok: *ok,
                output: clip(output, MAX_PHONE_OUTPUT),
            },
            AgentEvent::ToolDenied { id } => Self::ToolDenied { id: id.clone() },
            AgentEvent::Error(t) => Self::Error { text: t.clone() },
            AgentEvent::TurnDone => Self::TurnDone,
            AgentEvent::Usage(_) => return None,
        })
    }

    /// Transient messages are not kept in the replay history.
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            Self::Thinking
                | Self::AssistantDelta { .. }
                | Self::Frame { .. }
                | Self::ScreenError { .. }
                | Self::Monitors { .. }
                | Self::SkyContext { .. }
                | Self::SkyResult { .. }
                | Self::SkyNote { .. }
                | Self::Pong
                | Self::Hello { .. }
                | Self::ToolResult { .. }
                | Self::Transcript { .. }
                | Self::Config { .. }
                | Self::ConfigError { .. }
        )
    }
}

pub fn clip(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}… ({} more bytes)", &s[..end], s.len() - end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn wire_format() {
        let m: PhoneMsg = serde_json::from_value(json!({"t": "send", "text": "hi"})).unwrap();
        assert_eq!(m, PhoneMsg::Send { text: "hi".into() });
        let m: PhoneMsg =
            serde_json::from_value(json!({"t": "approve", "id": 3, "allow": true})).unwrap();
        assert_eq!(m, PhoneMsg::Approve { id: 3, allow: true });
        let m: PhoneMsg =
            serde_json::from_value(json!({"t": "input", "kind": "tap", "x": 0.5, "y": 0.25}))
                .unwrap();
        assert_eq!(
            m,
            PhoneMsg::Input(InputEvent::Tap {
                x: 0.5,
                y: 0.25,
                right: false
            })
        );
        let m: PhoneMsg = serde_json::from_value(json!({"t": "screen", "on": true})).unwrap();
        assert_eq!(
            m,
            PhoneMsg::Screen {
                on: true,
                fps: None,
                max_width: None,
                monitor: 0
            }
        );
        let m: PhoneMsg = serde_json::from_value(
            json!({"t": "sky_quick", "action": {"kind": "translate", "to": "Hindi"}}),
        )
        .unwrap();
        assert_eq!(
            m,
            PhoneMsg::SkyQuick {
                action: SkyAction::Translate { to: "Hindi".into() }
            }
        );
        let m: PhoneMsg = serde_json::from_value(json!({"t": "sky_context"})).unwrap();
        assert_eq!(m, PhoneMsg::SkyContext);
        assert!(serde_json::from_value::<PhoneMsg>(json!({"t": "rm_rf"})).is_err());
        let m: PhoneMsg = serde_json::from_value(
            json!({"t": "tool", "req": 7, "name": "theme_set", "args": {"mode": "dark"}}),
        )
        .unwrap();
        assert_eq!(
            m,
            PhoneMsg::Tool {
                req: 7,
                name: "theme_set".into(),
                args: json!({"mode": "dark"})
            }
        );
        let m: PhoneMsg = serde_json::from_value(json!({"t": "get_config"})).unwrap();
        assert_eq!(m, PhoneMsg::GetConfig);
        // A phone can't smuggle phone-access settings into a config update:
        // unknown fields are ignored and ConfigUpdate has no `remote`.
        let m: PhoneMsg = serde_json::from_value(json!({"t": "set_config", "config": {
            "provider": {"kind": "deepseek", "base_url": "https://api.deepseek.com", "model": "deepseek-flash"},
            "policy": {}, "allowed_roots": [], "close_to_tray": true,
            "remote": {"allow_control": true}
        }}))
        .unwrap();
        let PhoneMsg::SetConfig { config } = m else {
            panic!()
        };
        assert!(config.api_key.is_none());
        assert!(
            !serde_json::to_string(&config)
                .unwrap()
                .contains("allow_control")
        );
        for t in PHONE_TOOLS {
            assert!(!t.starts_with("files_") && !t.starts_with("process"));
        }
        let out = serde_json::to_value(PcMsg::Confirm {
            id: 1,
            tool: "files_delete".into(),
            summary: "Delete x".into(),
            risk: Risk::Dangerous,
            args: json!({}),
        })
        .unwrap();
        assert_eq!(out["t"], "confirm");
        assert_eq!(out["risk"], "dangerous");
    }

    #[test]
    fn agent_events_map_and_redact() {
        let e = AgentEvent::ToolStarted {
            id: "1".into(),
            name: "wifi_connect".into(),
            summary: "Connect".into(),
            risk: Risk::Normal,
            args: json!({"ssid": "Home", "password": "hunter2hunter2"}),
        };
        let m = PcMsg::from_agent(&e).unwrap();
        assert!(!serde_json::to_string(&m).unwrap().contains("hunter2"));
        let long = "x".repeat(10_000);
        let PcMsg::ToolFinished { output, .. } = PcMsg::from_agent(&AgentEvent::ToolFinished {
            id: "1".into(),
            ok: true,
            output: long,
        })
        .unwrap() else {
            panic!()
        };
        assert!(output.len() < 4100);
        assert!(PcMsg::from_agent(&AgentEvent::Usage(Default::default())).is_none());
    }

    #[test]
    fn clip_respects_utf8() {
        assert_eq!(clip("héllo", 2), "h… (5 more bytes)");
        assert_eq!(clip("abc", 5), "abc");
    }
}
