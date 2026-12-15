//! Master volume and mute of the default playback device (Core Audio
//! `IAudioEndpointVolume`).

use assistant_core::policy::Risk;
use assistant_core::tools::{Assessment, ToolContext, ToolError, ToolRegistry, TypedTool};
use async_trait::async_trait;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

pub fn register(r: &mut ToolRegistry) {
    r.register(VolumeGet).register(VolumeSet);
}

/// A 0–100 level change: absolute, or relative to the current value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LevelChange {
    To(u8),
    By(i16),
}

impl LevelChange {
    pub fn from_args(level: Option<u8>, change: Option<i16>) -> Result<Option<Self>, ToolError> {
        match (level, change) {
            (Some(_), Some(_)) => Err(ToolError::InvalidArgs(
                "give either level or change, not both".into(),
            )),
            (Some(l), None) if l > 100 => Err(ToolError::InvalidArgs(
                "level must be between 0 and 100".into(),
            )),
            (Some(l), None) => Ok(Some(Self::To(l))),
            (None, Some(c)) if !(-100..=100).contains(&c) => Err(ToolError::InvalidArgs(
                "change must be between -100 and 100".into(),
            )),
            (None, Some(c)) => Ok(Some(Self::By(c))),
            (None, None) => Ok(None),
        }
    }
    pub fn apply(self, current: u8) -> u8 {
        match self {
            Self::To(l) => l.min(100),
            Self::By(d) => (current as i16 + d).clamp(0, 100) as u8,
        }
    }
    pub fn describe(self) -> String {
        match self {
            Self::To(l) => format!("to {l}%"),
            Self::By(d) if d >= 0 => format!("up by {d}"),
            Self::By(d) => format!("down by {}", -d),
        }
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct NoArgs {}

pub struct VolumeGet;
#[async_trait]
impl TypedTool for VolumeGet {
    type Args = NoArgs;
    const NAME: &'static str = "volume_get";
    const DESCRIPTION: &'static str =
        "Get the speaker volume (0-100), mute state and the name of the playback device.";
    fn assess(&self, _: &NoArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        Ok(Assessment {
            risk: Risk::Safe,
            summary: "Read volume".into(),
        })
    }
    async fn run(&self, _: NoArgs, _: &ToolContext) -> Result<Value, ToolError> {
        tokio::task::spawn_blocking(|| platform::apply(None, None))
            .await
            .map_err(|e| ToolError::Failed(e.into()))?
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct VolumeArgs {
    /// Absolute volume, 0-100.
    pub level: Option<u8>,
    /// Relative change, e.g. 10 or -20.
    pub change: Option<i16>,
    /// true to mute, false to unmute.
    pub mute: Option<bool>,
}

fn describe(a: &VolumeArgs) -> Result<String, ToolError> {
    let lc = LevelChange::from_args(a.level, a.change)?;
    let mut parts = vec![];
    if let Some(c) = lc {
        parts.push(format!("Set volume {}", c.describe()));
    }
    match a.mute {
        Some(true) => parts.push("mute".into()),
        Some(false) => parts.push("unmute".into()),
        None => {}
    }
    if parts.is_empty() {
        return Err(ToolError::InvalidArgs("give level, change or mute".into()));
    }
    Ok(parts.join(", "))
}

pub struct VolumeSet;
#[async_trait]
impl TypedTool for VolumeSet {
    type Args = VolumeArgs;
    const NAME: &'static str = "volume_set";
    const DESCRIPTION: &'static str =
        "Set the speaker volume (absolute level or relative change) and/or mute/unmute.";
    fn assess(&self, a: &VolumeArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        Ok(Assessment {
            risk: Risk::Normal,
            summary: describe(a)?,
        })
    }
    async fn run(&self, a: VolumeArgs, _: &ToolContext) -> Result<Value, ToolError> {
        let lc = LevelChange::from_args(a.level, a.change)?;
        let mute = a.mute;
        tokio::task::spawn_blocking(move || platform::apply(lc, mute))
            .await
            .map_err(|e| ToolError::Failed(e.into()))?
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use crate::winutil::{ComGuard, failed};
    use serde_json::json;
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
    };
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};

    fn pct(f: f32) -> u8 {
        (f * 100.0).round().clamp(0.0, 100.0) as u8
    }

    pub fn apply(change: Option<LevelChange>, mute: Option<bool>) -> Result<Value, ToolError> {
        let _com = ComGuard::new();
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| failed("audio unavailable", e.message()))?;
            let dev = en
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .map_err(|e| failed("no playback device", e.message()))?;
            let vol: IAudioEndpointVolume = dev
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| failed("cannot control volume", e.message()))?;
            let before = pct(vol
                .GetMasterVolumeLevelScalar()
                .map_err(|e| failed("volume", e.message()))?);
            let muted_before = vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            if let Some(c) = change {
                let to = c.apply(before);
                vol.SetMasterVolumeLevelScalar(to as f32 / 100.0, std::ptr::null())
                    .map_err(|e| failed("could not set volume", e.message()))?;
                // Raising the volume of a muted device: unmute, like the volume flyout does.
                if mute.is_none() && to > before && muted_before {
                    let _ = vol.SetMute(false, std::ptr::null());
                }
            }
            if let Some(m) = mute {
                vol.SetMute(m, std::ptr::null())
                    .map_err(|e| failed("could not change mute", e.message()))?;
            }
            let level = pct(vol.GetMasterVolumeLevelScalar().unwrap_or(0.0));
            let muted = vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            let mut out = json!({ "level": level, "muted": muted, "device": device_name(&dev) });
            if change.is_some() || mute.is_some() {
                out["previous"] = json!({ "level": before, "muted": muted_before });
            }
            Ok(out)
        }
    }

    fn device_name(dev: &windows::Win32::Media::Audio::IMMDevice) -> Option<String> {
        use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
        use windows::Win32::System::Com::STGM_READ;
        unsafe {
            let store = dev.OpenPropertyStore(STGM_READ).ok()?;
            let v = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
            let s = v.to_string();
            (!s.is_empty()).then_some(s)
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;
    pub fn apply(_: Option<LevelChange>, _: Option<bool>) -> Result<Value, ToolError> {
        Err(ToolError::Unsupported(
            "volume control is only available on Windows".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn level_changes() {
        assert_eq!(
            LevelChange::from_args(Some(40), None).unwrap(),
            Some(LevelChange::To(40))
        );
        assert!(LevelChange::from_args(Some(101), None).is_err());
        assert!(LevelChange::from_args(Some(1), Some(1)).is_err());
        assert!(LevelChange::from_args(None, Some(-101)).is_err());
        assert_eq!(LevelChange::By(-30).apply(20), 0);
        assert_eq!(LevelChange::By(15).apply(90), 100);
        assert_eq!(LevelChange::By(10).apply(50), 60);
        assert_eq!(LevelChange::To(5).apply(50), 5);
    }
    #[test]
    fn summaries() {
        let a = VolumeArgs {
            level: None,
            change: Some(-10),
            mute: None,
        };
        assert_eq!(describe(&a).unwrap(), "Set volume down by 10");
        let a = VolumeArgs {
            level: None,
            change: None,
            mute: Some(true),
        };
        assert_eq!(describe(&a).unwrap(), "mute");
        let a = VolumeArgs {
            level: None,
            change: None,
            mute: None,
        };
        assert!(describe(&a).is_err());
    }
}
