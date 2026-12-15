//! Messages inside the encrypted channel (JSON, tagged by `t`).

use assistant_core::AgentEvent;
use assistant_core::policy::Risk;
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
    },
    /// Remote input (only honoured when "allow control" is on).
    Input(InputEvent),
    Ping,
}

/// Coordinates are normalised to 0..1 of the primary screen.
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
    Scroll {
        x: f32,
        y: f32,
        dy: i32,
    },
    Text {
        text: String,
    },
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
    Pong,
}

/// Longest tool output forwarded to phones (the desktop shows it all).
pub const MAX_PHONE_OUTPUT: usize = 4000;

impl PcMsg {
    /// `None` for events phones don't need (token usage).
    pub fn from_agent(e: &AgentEvent) -> Option<Self> {
        Some(match e {
            AgentEvent::Thinking => Self::Thinking,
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
                | Self::Frame { .. }
                | Self::ScreenError { .. }
                | Self::Pong
                | Self::Hello { .. }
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
                max_width: None
            }
        );
        assert!(serde_json::from_value::<PhoneMsg>(json!({"t": "rm_rf"})).is_err());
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
