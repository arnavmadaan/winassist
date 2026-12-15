//! Screen brightness.
//!
//! Laptop panels expose brightness through WMI (`root\wmi`
//! `WmiMonitorBrightnessMethods`); external monitors through DDC/CI
//! (`dxva2.dll` `SetMonitorBrightness`). Both are tried; desktops with monitors
//! that have DDC/CI switched off, and virtual machines, have no software
//! brightness control at all, and the tool says so.

use crate::audio::LevelChange;
use assistant_core::policy::Risk;
use assistant_core::tools::{Assessment, ToolContext, ToolError, ToolRegistry, TypedTool};
use async_trait::async_trait;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub fn register(r: &mut ToolRegistry) {
    r.register(BrightnessGet).register(BrightnessSet);
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Screen {
    pub name: String,
    /// "internal" (WMI) or "external" (DDC/CI).
    pub kind: &'static str,
    pub brightness: u8,
}

/// Scale a raw DDC/CI value in [min, max] to 0–100 and back.
pub fn to_percent(v: u32, min: u32, max: u32) -> u8 {
    if max <= min {
        return 0;
    }
    (((v.clamp(min, max) - min) as f64 * 100.0 / (max - min) as f64).round()) as u8
}
pub fn from_percent(p: u8, min: u32, max: u32) -> u32 {
    if max <= min {
        return min;
    }
    min + ((max - min) as f64 * p.min(100) as f64 / 100.0).round() as u32
}

/// Parse the output of the WMI query: one integer per line.
pub fn parse_wmi_levels(out: &str) -> Vec<u8> {
    out.lines()
        .filter_map(|l| l.trim().parse::<u32>().ok())
        .map(|v| v.min(100) as u8)
        .collect()
}

#[derive(Deserialize, JsonSchema)]
pub struct NoArgs {}

pub struct BrightnessGet;
#[async_trait]
impl TypedTool for BrightnessGet {
    type Args = NoArgs;
    const NAME: &'static str = "brightness_get";
    const DESCRIPTION: &'static str =
        "Get the brightness (0-100) of each screen that supports software brightness control.";
    fn assess(&self, _: &NoArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        Ok(Assessment {
            risk: Risk::Safe,
            summary: "Read screen brightness".into(),
        })
    }
    async fn run(&self, _: NoArgs, _: &ToolContext) -> Result<Value, ToolError> {
        let screens = platform::screens().await?;
        Ok(json!({ "screens": screens }))
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct BrightnessArgs {
    /// Absolute brightness, 0-100.
    pub level: Option<u8>,
    /// Relative change, e.g. 10 or -20.
    pub change: Option<i16>,
}

pub struct BrightnessSet;
#[async_trait]
impl TypedTool for BrightnessSet {
    type Args = BrightnessArgs;
    const NAME: &'static str = "brightness_set";
    const DESCRIPTION: &'static str = "Set screen brightness on every screen that supports it (laptop panel and DDC/CI monitors).";
    fn assess(&self, a: &BrightnessArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        let c = LevelChange::from_args(a.level, a.change)?
            .ok_or_else(|| ToolError::InvalidArgs("give level or change".into()))?;
        Ok(Assessment {
            risk: Risk::Normal,
            summary: format!("Set brightness {}", c.describe()),
        })
    }
    async fn run(&self, a: BrightnessArgs, _: &ToolContext) -> Result<Value, ToolError> {
        let c = LevelChange::from_args(a.level, a.change)?
            .ok_or_else(|| ToolError::InvalidArgs("give level or change".into()))?;
        let before = platform::screens().await?;
        platform::set(c, &before).await?;
        let after = platform::screens().await.unwrap_or_default();
        Ok(json!({ "screens": after, "previous": before }))
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use crate::winutil::{failed, from_wide, run_hidden};
    use windows::Win32::Devices::Display::{
        DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
        GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR, SetMonitorBrightness,
    };
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
    use windows::core::BOOL;

    const PS: &str = "powershell.exe";

    async fn wmi_levels() -> Vec<u8> {
        let out = run_hidden(
            PS,
            &[
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Get-CimInstance -Namespace root/wmi -ClassName WmiMonitorBrightness -ErrorAction Stop | ForEach-Object { $_.CurrentBrightness }",
            ],
        )
        .await;
        out.map(|s| parse_wmi_levels(&s)).unwrap_or_default()
    }

    async fn wmi_set(level: u8) -> Result<(), ToolError> {
        // `level` is a validated integer; nothing from the model is interpolated as text.
        let cmd = format!(
            "Get-CimInstance -Namespace root/wmi -ClassName WmiMonitorBrightnessMethods -ErrorAction Stop | Invoke-CimMethod -MethodName WmiSetBrightness -Arguments @{{Timeout=[uint32]0; Brightness=[byte]{level}}} | Out-Null"
        );
        run_hidden(PS, &["-NoProfile", "-NonInteractive", "-Command", &cmd]).await?;
        Ok(())
    }

    unsafe extern "system" fn collect(h: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        let v = unsafe { &mut *(data.0 as *mut Vec<HMONITOR>) };
        v.push(h);
        BOOL(1)
    }

    /// Run `f` on each DDC/CI-capable physical monitor.
    fn with_ddc<T>(mut f: impl FnMut(&PHYSICAL_MONITOR, u32, u32, u32) -> Option<T>) -> Vec<T> {
        let mut hmons: Vec<HMONITOR> = vec![];
        unsafe {
            let _ = EnumDisplayMonitors(
                None,
                None,
                Some(collect),
                LPARAM(&mut hmons as *mut _ as isize),
            );
        }
        let mut out = vec![];
        for h in hmons {
            let mut n = 0u32;
            if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(h, &mut n) }.is_err() || n == 0 {
                continue;
            }
            let mut phys = vec![PHYSICAL_MONITOR::default(); n as usize];
            if unsafe { GetPhysicalMonitorsFromHMONITOR(h, &mut phys) }.is_err() {
                continue;
            }
            for p in &phys {
                let (mut min, mut cur, mut max) = (0u32, 0u32, 0u32);
                if unsafe { GetMonitorBrightness(p.hPhysicalMonitor, &mut min, &mut cur, &mut max) }
                    != 0
                    && let Some(t) = f(p, min, cur, max)
                {
                    out.push(t);
                }
            }
            let _ = unsafe { DestroyPhysicalMonitors(&phys) };
        }
        out
    }

    fn ddc_screens() -> Vec<Screen> {
        with_ddc(|p, min, cur, max| {
            let desc = p.szPhysicalMonitorDescription;
            let name = from_wide(&desc);
            Some(Screen {
                name: if name.is_empty() {
                    "External monitor".into()
                } else {
                    name
                },
                kind: "external",
                brightness: to_percent(cur, min, max),
            })
        })
    }

    pub async fn screens() -> Result<Vec<Screen>, ToolError> {
        let mut v: Vec<Screen> = wmi_levels()
            .await
            .into_iter()
            .enumerate()
            .map(|(i, b)| Screen {
                name: if i == 0 {
                    "Built-in display".into()
                } else {
                    format!("Built-in display {}", i + 1)
                },
                kind: "internal",
                brightness: b,
            })
            .collect();
        v.extend(
            tokio::task::spawn_blocking(ddc_screens)
                .await
                .map_err(|e| ToolError::Failed(e.into()))?,
        );
        if v.is_empty() {
            return Err(ToolError::Unsupported(
                "no screen here supports software brightness control (desktop monitors need DDC/CI switched on in their own menu; virtual machines have none)".into(),
            ));
        }
        Ok(v)
    }

    pub async fn set(c: LevelChange, before: &[Screen]) -> Result<(), ToolError> {
        if let Some(int) = before.iter().find(|s| s.kind == "internal") {
            wmi_set(c.apply(int.brightness)).await?;
        }
        let changed = tokio::task::spawn_blocking(move || {
            with_ddc(|p, min, cur, max| {
                let to = c.apply(to_percent(cur, min, max));
                Some(
                    unsafe { SetMonitorBrightness(p.hPhysicalMonitor, from_percent(to, min, max)) }
                        != 0,
                )
            })
        })
        .await
        .map_err(|e| ToolError::Failed(e.into()))?;
        if changed.iter().any(|ok| !ok) {
            return Err(failed(
                "brightness",
                "an external monitor refused the change",
            ));
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;
    fn no() -> ToolError {
        ToolError::Unsupported("brightness control is only available on Windows".into())
    }
    pub async fn screens() -> Result<Vec<Screen>, ToolError> {
        Err(no())
    }
    pub async fn set(_: LevelChange, _: &[Screen]) -> Result<(), ToolError> {
        Err(no())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ddc_scaling() {
        assert_eq!(to_percent(50, 0, 100), 50);
        assert_eq!(to_percent(10, 10, 20), 0);
        assert_eq!(to_percent(15, 10, 20), 50);
        assert_eq!(to_percent(99, 0, 0), 0);
        assert_eq!(from_percent(50, 10, 20), 15);
        assert_eq!(from_percent(100, 0, 255), 255);
        for p in [0u8, 33, 70, 100] {
            assert_eq!(to_percent(from_percent(p, 0, 100), 0, 100), p);
        }
    }
    #[test]
    fn wmi_parse() {
        assert_eq!(parse_wmi_levels("70\r\n\r\n100\n"), vec![70, 100]);
        assert!(parse_wmi_levels("").is_empty());
    }
    #[test]
    fn needs_a_level() {
        let t = BrightnessSet;
        let ctx = ToolContext::default();
        assert!(
            t.assess(
                &BrightnessArgs {
                    level: None,
                    change: None
                },
                &ctx
            )
            .is_err()
        );
        let a = t
            .assess(
                &BrightnessArgs {
                    level: None,
                    change: Some(-20),
                },
                &ctx,
            )
            .unwrap();
        assert_eq!(a.summary, "Set brightness down by 20");
    }
}
