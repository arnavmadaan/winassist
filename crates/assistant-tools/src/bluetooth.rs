//! Bluetooth devices through WinRT `Windows.Devices.Enumeration`: list paired
//! (and optionally nearby) devices, pair and unpair. Paired headphones and
//! speakers are connected through their audio driver. Turning the radio on/off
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
        .register(BluetoothConnect)
        .register(BluetoothDisconnect)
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

fn device_summary(a: &DeviceArgs, verb: &str) -> Result<Assessment, ToolError> {
    if a.device.trim().is_empty() {
        return Err(ToolError::InvalidArgs("device is empty".into()));
    }
    Ok(Assessment {
        risk: Risk::Normal,
        summary: format!("{verb} Bluetooth device '{}'", a.device),
    })
}

/// A switched-off radio is the most likely reason nothing connects.
async fn require_radio_on() -> Result<(), ToolError> {
    match crate::radios::state(crate::radios::RadioKind::Bluetooth).await {
        Ok(s) if s != "on" => Err(ToolError::Failed(anyhow::anyhow!(
            "Bluetooth is {s}; turn it on first (radio_set)"
        ))),
        _ => Ok(()),
    }
}

pub struct BluetoothConnect;
#[async_trait]
impl TypedTool for BluetoothConnect {
    type Args = DeviceArgs;
    const NAME: &'static str = "bluetooth_connect";
    const DESCRIPTION: &'static str = "Connect already paired Bluetooth headphones or speakers. The device must be switched on and in range. To switch from one to another, disconnect the first.";
    fn assess(&self, a: &DeviceArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        device_summary(a, "Connect")
    }
    async fn run(&self, a: DeviceArgs, _: &ToolContext) -> Result<Value, ToolError> {
        require_radio_on().await?;
        platform::set_connected(&a.device, true).await
    }
}

pub struct BluetoothDisconnect;
#[async_trait]
impl TypedTool for BluetoothDisconnect {
    type Args = DeviceArgs;
    const NAME: &'static str = "bluetooth_disconnect";
    const DESCRIPTION: &'static str =
        "Disconnect Bluetooth headphones or speakers. They stay paired.";
    fn assess(&self, a: &DeviceArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        device_summary(a, "Disconnect")
    }
    async fn run(&self, a: DeviceArgs, _: &ToolContext) -> Result<Value, ToolError> {
        platform::set_connected(&a.device, false).await
    }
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
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_ContainerId;
    use windows::Win32::Media::Audio::{
        DEVICE_STATE, DEVICE_STATE_ACTIVE, DEVICE_STATE_NOTPRESENT, DEVICE_STATE_UNPLUGGED,
        IDeviceTopology, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eAll,
    };
    use windows::Win32::Media::KernelStreaming::{
        IKsControl, KSIDENTIFIER, KSIDENTIFIER_0, KSIDENTIFIER_0_0, KSPROPERTY_ONESHOT_DISCONNECT,
        KSPROPERTY_ONESHOT_RECONNECT, KSPROPERTY_TYPE_GET, KSPROPSETID_BtAudio,
    };
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ};
    use windows::Win32::System::Variant::VT_CLSID;
    use windows::core::{GUID, HSTRING, Interface};
    use windows_collections::IIterable;

    const IS_CONNECTED: &str = "System.Devices.Aep.IsConnected";
    const IS_PAIRED: &str = "System.Devices.Aep.IsPaired";
    /// Identifies the physical device; its audio endpoints carry the same id.
    const CONTAINER: &str = "System.Devices.Aep.ContainerId";

    fn props() -> IIterable<HSTRING> {
        IIterable::from(vec![
            HSTRING::from(IS_CONNECTED),
            HSTRING::from(IS_PAIRED),
            HSTRING::from(CONTAINER),
        ])
    }

    fn container_of(d: &DeviceInformation) -> windows::core::Result<GUID> {
        let v = d.Properties()?.Lookup(&HSTRING::from(CONTAINER))?;
        v.cast::<IPropertyValue>()?.GetGuid()
    }

    fn endpoint_container(dev: &IMMDevice) -> Option<GUID> {
        unsafe {
            let store = dev.OpenPropertyStore(STGM_READ).ok()?;
            let v = store.GetValue(&PKEY_Device_ContainerId).ok()?;
            let inner = &v.Anonymous.Anonymous;
            let p = inner.Anonymous.puuid;
            (inner.vt == VT_CLSID && !p.is_null()).then(|| *p)
        }
    }

    /// The playback and microphone endpoints of one physical device.
    fn endpoints(
        en: &IMMDeviceEnumerator,
        container: GUID,
    ) -> windows::core::Result<Vec<IMMDevice>> {
        // Disconnected Bluetooth endpoints are "unplugged" or "not present".
        let any = DEVICE_STATE(
            DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0 | DEVICE_STATE_NOTPRESENT.0,
        );
        unsafe {
            let all = en.EnumAudioEndpoints(eAll, any)?;
            Ok((0..all.GetCount()?)
                .filter_map(|i| all.Item(i).ok())
                .filter(|d| endpoint_container(d) == Some(container))
                .collect())
        }
    }

    fn is_active(d: &IMMDevice) -> bool {
        unsafe { d.GetState() }.is_ok_and(|s| s == DEVICE_STATE_ACTIVE)
    }

    /// Ask the Bluetooth audio driver behind an endpoint to connect or
    /// disconnect. Success only means that it will try.
    fn request(
        en: &IMMDeviceEnumerator,
        dev: &IMMDevice,
        connect: bool,
    ) -> windows::core::Result<()> {
        unsafe {
            let topology: IDeviceTopology = dev.Activate(CLSCTX_ALL, None)?;
            let id = topology.GetConnector(0)?.GetDeviceIdConnectedTo()?;
            let filter = en.GetDevice(id);
            CoTaskMemFree(Some(id.0 as *const _));
            let control: IKsControl = filter?.Activate(CLSCTX_ALL, None)?;
            let what = if connect {
                KSPROPERTY_ONESHOT_RECONNECT
            } else {
                KSPROPERTY_ONESHOT_DISCONNECT
            };
            let property = KSIDENTIFIER {
                Anonymous: KSIDENTIFIER_0 {
                    Anonymous: KSIDENTIFIER_0_0 {
                        Set: KSPROPSETID_BtAudio,
                        Id: what.0 as u32,
                        Flags: KSPROPERTY_TYPE_GET,
                    },
                },
            };
            let mut returned = 0u32;
            control.KsProperty(
                &property,
                std::mem::size_of::<KSIDENTIFIER>() as u32,
                std::ptr::null_mut(),
                0,
                &mut returned,
            )
        }
    }

    pub async fn set_connected(query: &str, connect: bool) -> Result<Value, ToolError> {
        let q = query.to_string();
        blocking(move || {
            let d = resolve(&q, true)?;
            let name = d.Name().map(|n| n.to_string_lossy()).unwrap_or_default();
            let audio = |e: windows::core::Error| failed("audio devices unavailable", e.message());
            let en: IMMDeviceEnumerator =
                unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(audio)?;
            let container = container_of(&d).map_err(|e| failed("device details", e.message()))?;
            let find = || endpoints(&en, container).map_err(audio);
            let eps = find()?;
            if eps.is_empty() {
                return Err(ToolError::Unsupported(format!(
                    "'{name}' is not a headphone or speaker. Mice, keyboards and controllers connect by themselves when they are switched on"
                )));
            }
            if eps.iter().any(is_active) == connect {
                return Ok(json!({ "device": name, "connected": connect, "note": "nothing to change" }));
            }
            // Music and calls are separate connections; ask for each of them.
            let results: Vec<_> = eps.iter().map(|e| request(&en, e, connect)).collect();
            if results.iter().all(|r| r.is_err()) {
                let e = results.into_iter().find_map(Result::err);
                return Err(failed(
                    &format!("the driver of '{name}' refused"),
                    e.map(|e| e.message()).unwrap_or_default(),
                ));
            }
            // The driver answers before the connection is made, so watch for it.
            for _ in 0..30 {
                std::thread::sleep(std::time::Duration::from_millis(500));
                if find()?.iter().any(is_active) == connect {
                    return Ok(json!({ "device": name, "connected": connect }));
                }
            }
            Err(ToolError::Failed(if connect {
                anyhow::anyhow!(
                    "'{name}' did not connect within 15 s. Check that it is switched on, close by, and not connected to a phone or another PC"
                )
            } else {
                anyhow::anyhow!("'{name}' is still connected")
            }))
        })
        .await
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
    pub async fn set_connected(_: &str, _: bool) -> Result<Value, ToolError> {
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
        let c = BluetoothConnect.assess(&a, &ctx).unwrap();
        assert_eq!(c.risk, Risk::Normal);
        assert_eq!(c.summary, "Connect Bluetooth device 'x'");
        let blank = DeviceArgs { device: " ".into() };
        assert!(BluetoothDisconnect.assess(&blank, &ctx).is_err());
        assert_eq!(
            BluetoothUnpair.assess(&a, &ctx).unwrap().risk,
            Risk::Dangerous
        );
    }
}
