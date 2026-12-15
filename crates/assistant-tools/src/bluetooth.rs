//! Bluetooth devices through WinRT `Windows.Devices.Enumeration`: list paired
//! (and optionally nearby) devices, pair and unpair. Turning the radio on/off
//! lives in [`crate::radios`].
//!
//! Pairing accepts only "confirm only" and "just works" pairing. Devices that
//! need a PIN typed or compared (keyboards, some phones) must be paired in
//! Settings, because auto-accepting a PIN comparison would defeat its purpose.

use assistant_core::policy::Risk;
use assistant_core::tools::{Assessment, ToolContext, ToolError, ToolRegistry, TypedTool};
use async_trait::async_trait;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub fn register(r: &mut ToolRegistry) {
    r.register(BluetoothList)
        .register(BluetoothPair)
        .register(BluetoothUnpair);
}

pub const CLASSIC: &str = "{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}";
pub const LE: &str = "{bb7bb05e-5972-42b5-94fc-76eaa7084d49}";

/// AQS selecting Bluetooth (classic and LE) association endpoints.
pub fn aqs(paired: bool) -> String {
    let b = if paired { "True" } else { "False" };
    format!(
        "(System.Devices.Aep.ProtocolId:=\"{CLASSIC}\" OR System.Devices.Aep.ProtocolId:=\"{LE}\") AND System.Devices.Aep.IsPaired:=System.StructuredQueryType.Boolean#{b}"
    )
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Device {
    pub name: String,
    /// Pass this to bluetooth_pair / bluetooth_unpair.
    pub id: String,
    pub paired: bool,
    pub connected: bool,
    pub kind: &'static str,
}

pub fn kind_of(id: &str) -> &'static str {
    // AEP ids look like "Bluetooth#Bluetooth00:11:..-aa:bb:.." or "BluetoothLE#BluetoothLE00:..".
    if id.starts_with("BluetoothLE#") {
        "bluetooth le"
    } else {
        "bluetooth"
    }
}

/// Match a device by exact id, then exact name, then a unique case-insensitive
/// name substring.
pub fn pick<'a>(devices: &'a [Device], query: &str) -> Result<&'a Device, ToolError> {
    if let Some(d) = devices.iter().find(|d| d.id == query) {
        return Ok(d);
    }
    if let Some(d) = devices.iter().find(|d| d.name.eq_ignore_ascii_case(query)) {
        return Ok(d);
    }
    let q = query.to_lowercase();
    let hits: Vec<_> = devices
        .iter()
        .filter(|d| d.name.to_lowercase().contains(&q))
        .collect();
    match hits.as_slice() {
        [d] => Ok(d),
        [] => Err(ToolError::InvalidArgs(format!(
            "no Bluetooth device matches '{query}'"
        ))),
        many => Err(ToolError::InvalidArgs(format!(
            "'{query}' matches several devices: {}",
            many.iter()
                .map(|d| d.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct ListArgs {
    /// Also look for nearby unpaired devices in pairing mode (takes `scan_seconds`).
    pub include_nearby: Option<bool>,
    /// How long to scan for nearby devices, 3-30 s. Default 10.
    pub scan_seconds: Option<u64>,
}

pub struct BluetoothList;
#[async_trait]
impl TypedTool for BluetoothList {
    type Args = ListArgs;
    const NAME: &'static str = "bluetooth_list";
    const DESCRIPTION: &'static str = "List paired Bluetooth devices (and whether each is connected), plus the radio state. With include_nearby, also scan for unpaired devices in pairing mode.";
    fn assess(&self, _: &ListArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        Ok(Assessment {
            risk: Risk::Safe,
            summary: "List Bluetooth devices".into(),
        })
    }
    async fn run(&self, a: ListArgs, _: &ToolContext) -> Result<Value, ToolError> {
        let radio = crate::radios::state(crate::radios::RadioKind::Bluetooth)
            .await
            .ok();
        let paired = platform::list(true, 0).await?;
        let mut out = json!({ "radio": radio, "paired": paired });
        if a.include_nearby.unwrap_or(false) {
            let secs = a.scan_seconds.unwrap_or(10).clamp(3, 30);
            out["nearby"] = json!(platform::list(false, secs).await?);
        }
        Ok(out)
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct DeviceArgs {
    /// Device id from bluetooth_list, or its name.
    pub device: String,
}

pub struct BluetoothPair;
#[async_trait]
impl TypedTool for BluetoothPair {
    type Args = DeviceArgs;
    const NAME: &'static str = "bluetooth_pair";
    const DESCRIPTION: &'static str = "Pair a nearby Bluetooth device that is in pairing mode (headphones, speakers, mice). Devices that need a PIN must be paired in Settings (settings_open page 'bluetooth').";
    fn assess(&self, a: &DeviceArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        if a.device.trim().is_empty() {
            return Err(ToolError::InvalidArgs("device is empty".into()));
        }
        Ok(Assessment {
            risk: Risk::Normal,
            summary: format!("Pair Bluetooth device '{}'", a.device),
        })
    }
    async fn run(&self, a: DeviceArgs, _: &ToolContext) -> Result<Value, ToolError> {
        platform::pair(&a.device).await
    }
}

pub struct BluetoothUnpair;
#[async_trait]
impl TypedTool for BluetoothUnpair {
    type Args = DeviceArgs;
    const NAME: &'static str = "bluetooth_unpair";
    const DESCRIPTION: &'static str =
        "Remove (unpair) a paired Bluetooth device. It must be put in pairing mode to pair again.";
    fn assess(&self, a: &DeviceArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        if a.device.trim().is_empty() {
            return Err(ToolError::InvalidArgs("device is empty".into()));
        }
        Ok(Assessment {
            risk: Risk::Dangerous,
            summary: format!(
                "Remove Bluetooth device '{}' (re-pairing needs the device in pairing mode)",
                a.device
            ),
        })
    }
    async fn run(&self, a: DeviceArgs, _: &ToolContext) -> Result<Value, ToolError> {
        platform::unpair(&a.device).await
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use crate::winutil::failed;
    use std::sync::{Arc, Mutex};
    use windows::Devices::Enumeration::*;
    use windows::Foundation::{IPropertyValue, TypedEventHandler};
    use windows::core::{HSTRING, Interface};
    use windows_collections::IIterable;

    const IS_CONNECTED: &str = "System.Devices.Aep.IsConnected";
    const IS_PAIRED: &str = "System.Devices.Aep.IsPaired";

    fn props() -> IIterable<HSTRING> {
        IIterable::from(vec![HSTRING::from(IS_CONNECTED), HSTRING::from(IS_PAIRED)])
    }

    fn get_bool(d: &DeviceInformation, key: &str) -> bool {
        (|| -> windows::core::Result<bool> {
            let v = d.Properties()?.Lookup(&HSTRING::from(key))?;
            v.cast::<IPropertyValue>()?.GetBoolean()
        })()
        .unwrap_or(false)
    }

    fn to_device(d: &DeviceInformation) -> Option<Device> {
        let id = d.Id().ok()?.to_string_lossy();
        let name = d.Name().map(|n| n.to_string_lossy()).unwrap_or_default();
        if name.trim().is_empty() {
            return None; // anonymous LE beacons
        }
        Some(Device {
            kind: kind_of(&id),
            paired: get_bool(d, IS_PAIRED),
            connected: get_bool(d, IS_CONNECTED),
            name,
            id,
        })
    }

    fn find_all(paired: bool) -> windows::core::Result<Vec<DeviceInformation>> {
        let col = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
            &HSTRING::from(aqs(paired)),
            &props(),
            DeviceInformationKind::AssociationEndpoint,
        )?
        .join()?;
        Ok(col.into_iter().collect())
    }

    fn scan(secs: u64) -> windows::core::Result<Vec<DeviceInformation>> {
        let w = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
            &HSTRING::from(aqs(false)),
            &props(),
            DeviceInformationKind::AssociationEndpoint,
        )?;
        let found: Arc<Mutex<Vec<DeviceInformation>>> = Arc::default();
        let f = found.clone();
        w.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(
            move |_, d| {
                if let Some(d) = d.as_ref() {
                    f.lock().unwrap().push(d.clone());
                }
                Ok(())
            },
        ))?;
        w.Start()?;
        std::thread::sleep(std::time::Duration::from_secs(secs));
        let _ = w.Stop();
        Ok(std::mem::take(&mut *found.lock().unwrap()))
    }

    async fn blocking<T: Send + 'static>(
        f: impl FnOnce() -> Result<T, ToolError> + Send + 'static,
    ) -> Result<T, ToolError> {
        tokio::task::spawn_blocking(move || {
            let _com = crate::winutil::ComGuard::new();
            f()
        })
        .await
        .map_err(|e| ToolError::Failed(e.into()))?
    }

    fn bt_err(e: windows::core::Error) -> ToolError {
        ToolError::Unsupported(format!("Bluetooth is not available: {}", e.message()))
    }

    pub async fn list(paired: bool, secs: u64) -> Result<Vec<Device>, ToolError> {
        blocking(move || {
            let raw = if paired { find_all(true) } else { scan(secs) }.map_err(bt_err)?;
            let mut v: Vec<Device> = raw.iter().filter_map(to_device).collect();
            v.sort_by(|a, b| b.connected.cmp(&a.connected).then(a.name.cmp(&b.name)));
            v.dedup_by(|a, b| a.id == b.id);
            Ok(v)
        })
        .await
    }

    fn resolve(query: &str, paired: bool) -> Result<DeviceInformation, ToolError> {
        let raw = if paired { find_all(true) } else { scan(10) }.map_err(bt_err)?;
        let list: Vec<Device> = raw.iter().filter_map(to_device).collect();
        let id = pick(&list, query)?.id.clone();
        raw.into_iter()
            .find(|d| d.Id().map(|i| i.to_string_lossy() == id).unwrap_or(false))
            .ok_or_else(|| ToolError::Failed(anyhow::anyhow!("device disappeared")))
    }

    pub async fn pair(query: &str) -> Result<Value, ToolError> {
        let q = query.to_string();
        blocking(move || {
            // An id may already be paired; check the paired list first.
            if let Ok(d) = resolve(&q, true) {
                return Ok(json!({ "device": to_device(&d), "result": "already paired" }));
            }
            let d = resolve(&q, false)?;
            let pairing = d.Pairing().map_err(|e| failed("pairing", e.message()))?;
            if !pairing.CanPair().unwrap_or(false) {
                return Err(ToolError::Failed(anyhow::anyhow!(
                    "this device can't be paired right now; put it in pairing mode and try again"
                )));
            }
            let custom = pairing.Custom().map_err(|e| failed("pairing", e.message()))?;
            let needs_pin = Arc::new(Mutex::new(None::<i32>));
            let np = needs_pin.clone();
            let token = custom
                .PairingRequested(&TypedEventHandler::<DeviceInformationCustomPairing, DevicePairingRequestedEventArgs>::new(
                    move |_, args| {
                        if let Some(a) = args.as_ref() {
                            let k = a.PairingKind()?;
                            if k == DevicePairingKinds::ConfirmOnly {
                                a.Accept()?;
                            } else {
                                *np.lock().unwrap() = Some(k.0 as i32);
                            }
                        }
                        Ok(())
                    },
                ))
                .map_err(|e| failed("pairing", e.message()))?;
            let res = custom
                .PairAsync(DevicePairingKinds::ConfirmOnly | DevicePairingKinds::None)
                .and_then(|op| op.join());
            let _ = custom.RemovePairingRequested(token);
            let status = res.and_then(|r| r.Status()).map_err(|e| failed("pairing failed", e.message()))?;
            if status == DevicePairingResultStatus::Paired || status == DevicePairingResultStatus::AlreadyPaired {
                let name = d.Name().map(|n| n.to_string_lossy()).unwrap_or_default();
                return Ok(json!({ "paired": name, "id": d.Id().map(|i| i.to_string_lossy()).unwrap_or_default() }));
            }
            if needs_pin.lock().unwrap().is_some() || status == DevicePairingResultStatus::PairingCanceled {
                return Err(ToolError::Unsupported(
                    "this device needs a PIN, so pair it in Settings > Bluetooth (settings_open page 'bluetooth')".into(),
                ));
            }
            Err(ToolError::Failed(anyhow::anyhow!("pairing failed (status {})", status.0)))
        })
        .await
    }

    pub async fn unpair(query: &str) -> Result<Value, ToolError> {
        let q = query.to_string();
        blocking(move || {
            let d = resolve(&q, true)?;
            let name = d.Name().map(|n| n.to_string_lossy()).unwrap_or_default();
            let r = d
                .Pairing()
                .and_then(|p| p.UnpairAsync())
                .and_then(|op| op.join())
                .and_then(|r| r.Status())
                .map_err(|e| failed("unpair failed", e.message()))?;
            if r == DeviceUnpairingResultStatus::Unpaired
                || r == DeviceUnpairingResultStatus::AlreadyUnpaired
            {
                Ok(json!({ "removed": name }))
            } else {
                Err(ToolError::Failed(anyhow::anyhow!(
                    "unpair failed (status {})",
                    r.0
                )))
            }
        })
        .await
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;
    fn no() -> ToolError {
        ToolError::Unsupported("Bluetooth control is only available on Windows".into())
    }
    pub async fn list(_: bool, _: u64) -> Result<Vec<Device>, ToolError> {
        Err(no())
    }
    pub async fn pair(_: &str) -> Result<Value, ToolError> {
        Err(no())
    }
    pub async fn unpair(_: &str) -> Result<Value, ToolError> {
        Err(no())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(name: &str, id: &str) -> Device {
        Device {
            name: name.into(),
            id: id.into(),
            paired: true,
            connected: false,
            kind: kind_of(id),
        }
    }

    #[test]
    fn picking() {
        let v = vec![
            dev("WH-1000XM5", "Bluetooth#Bluetooth00:11-aa:bb"),
            dev("MX Master 3", "BluetoothLE#BluetoothLE00:11-cc:dd"),
            dev("MX Keys", "BluetoothLE#BluetoothLE00:11-ee:ff"),
        ];
        assert_eq!(pick(&v, "wh-1000xm5").unwrap().name, "WH-1000XM5");
        assert_eq!(pick(&v, "master").unwrap().name, "MX Master 3");
        assert_eq!(
            pick(&v, "BluetoothLE#BluetoothLE00:11-ee:ff").unwrap().name,
            "MX Keys"
        );
        assert!(pick(&v, "mx").is_err());
        assert!(pick(&v, "airpods").is_err());
        assert_eq!(v[1].kind, "bluetooth le");
        assert_eq!(v[0].kind, "bluetooth");
    }

    #[test]
    fn aqs_filters() {
        assert!(aqs(true).contains("Boolean#True"));
        assert!(aqs(false).contains("Boolean#False"));
        assert!(aqs(true).contains(CLASSIC) && aqs(true).contains(LE));
    }

    #[test]
    fn risks() {
        let ctx = ToolContext::default();
        let a = DeviceArgs { device: "x".into() };
        assert_eq!(BluetoothPair.assess(&a, &ctx).unwrap().risk, Risk::Normal);
        assert_eq!(
            BluetoothUnpair.assess(&a, &ctx).unwrap().risk,
            Risk::Dangerous
        );
    }
}
