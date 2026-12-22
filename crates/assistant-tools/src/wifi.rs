//! Wi-Fi through the Native Wifi API (`wlanapi.dll`): list networks, connect
//! (saved profile, or a new WPA2/WPA3/open profile when given a password) and
//! disconnect.
//!
//! The password is only used to build the profile XML handed to
//! `WlanSetProfile`; it is never put in a summary, result or log line.

use assistant_core::policy::Risk;
use assistant_core::tools::{Assessment, ToolContext, ToolError, ToolRegistry, TypedTool};
use async_trait::async_trait;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub fn register(r: &mut ToolRegistry) {
    r.register(WifiList)
        .register(WifiConnect)
        .register(WifiDisconnect);
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Network {
    pub ssid: String,
    /// 0-100.
    pub signal: u32,
    pub security: &'static str,
    pub saved: bool,
    pub connected: bool,
    #[serde(skip)]
    pub profile: String,
    #[serde(skip)]
    pub auth: u32,
    #[serde(skip)]
    pub cipher: u32,
}

/// Profile `authentication` element for a `DOT11_AUTH_ALGORITHM` value.
/// `None` for enterprise (802.1X) networks, which need certificates/credentials
/// WinAssist does not handle.
pub fn auth_name(auth: u32) -> Option<&'static str> {
    Some(match auth {
        1 => "open",
        2 => "shared",
        4 => "WPAPSK",
        7 => "WPA2PSK",
        9 => "WPA3SAE",
        10 => "OWE",
        _ => return None,
    })
}

/// Friendly security label for listings.
pub fn security_label(auth: u32) -> &'static str {
    match auth {
        1 => "open",
        2 => "WEP",
        3 | 6 | 8 | 11 => "enterprise",
        4 => "WPA",
        7 => "WPA2",
        9 => "WPA3",
        10 => "enhanced open",
        _ => "other",
    }
}

pub fn cipher_name(cipher: u32) -> &'static str {
    match cipher {
        0 => "none",
        1 | 5 | 0x101 => "WEP",
        2 => "TKIP",
        8 | 9 => "GCMP256",
        _ => "AES",
    }
}

pub fn ssid_from_bytes(b: &[u8]) -> String {
    String::from_utf8(b.to_vec()).unwrap_or_else(|_| String::from_utf8_lossy(b).into_owned())
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Check a WPA passphrase: 8–63 printable ASCII characters, or a 64-digit hex key.
pub fn validate_passphrase(p: &str) -> Result<bool, ToolError> {
    if p.len() == 64 && p.chars().all(|c| c.is_ascii_hexdigit()) {
        return Ok(true);
    }
    if (8..=63).contains(&p.len()) && p.chars().all(|c| (' '..='~').contains(&c)) {
        return Ok(false);
    }
    Err(ToolError::InvalidArgs(
        "Wi-Fi passwords are 8-63 characters (or a 64-digit hex key)".into(),
    ))
}

/// Build a WLAN profile for a personal (non-enterprise) network.
pub fn profile_xml(
    ssid: &str,
    auth: u32,
    cipher: u32,
    password: Option<&str>,
) -> Result<String, ToolError> {
    let a = auth_name(auth).ok_or_else(|| {
        ToolError::Unsupported(format!(
            "'{ssid}' is a {} network; connect to it once from Windows Settings, then WinAssist can reconnect using the saved profile",
            security_label(auth)
        ))
    })?;
    let open = matches!(a, "open" | "OWE");
    let enc = if a == "OWE" {
        "AES"
    } else if open {
        "none"
    } else {
        cipher_name(cipher)
    };
    let key = if open {
        String::new()
    } else {
        let p =
            password.ok_or_else(|| ToolError::InvalidArgs(format!("'{ssid}' needs a password")))?;
        let hex = validate_passphrase(p)?;
        format!(
            "<sharedKey><keyType>{}</keyType><protected>false</protected><keyMaterial>{}</keyMaterial></sharedKey>",
            if hex { "networkKey" } else { "passPhrase" },
            xml_escape(p)
        )
    };
    let hex_ssid: String = ssid.as_bytes().iter().map(|b| format!("{b:02X}")).collect();
    let name = xml_escape(ssid);
    Ok(format!(
        r#"<?xml version="1.0"?>
<WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1">
<name>{name}</name>
<SSIDConfig><SSID><hex>{hex_ssid}</hex><name>{name}</name></SSID></SSIDConfig>
<connectionType>ESS</connectionType>
<connectionMode>auto</connectionMode>
<MSM><security><authEncryption><authentication>{a}</authentication><encryption>{enc}</encryption><useOneX>false</useOneX></authEncryption>{key}</security></MSM>
</WLANProfile>"#
    ))
}

/// Merge duplicate SSIDs (one entry per band/profile), keeping the strongest
/// signal and any saved/connected flags; strongest first.
pub fn dedupe(mut v: Vec<Network>) -> Vec<Network> {
    v.retain(|n| !n.ssid.is_empty());
    v.sort_by(|a, b| a.ssid.cmp(&b.ssid).then(b.signal.cmp(&a.signal)));
    let mut out: Vec<Network> = vec![];
    for n in v {
        match out.last_mut() {
            Some(last) if last.ssid == n.ssid => {
                last.saved |= n.saved;
                last.connected |= n.connected;
                if last.profile.is_empty() {
                    last.profile = n.profile;
                }
            }
            _ => out.push(n),
        }
    }
    out.sort_by(|a, b| b.connected.cmp(&a.connected).then(b.signal.cmp(&a.signal)));
    out
}

pub fn find<'a>(nets: &'a [Network], ssid: &str) -> Option<&'a Network> {
    nets.iter()
        .find(|n| n.ssid == ssid)
        .or_else(|| nets.iter().find(|n| n.ssid.eq_ignore_ascii_case(ssid)))
}

#[derive(Deserialize, JsonSchema)]
pub struct ListArgs {
    /// Ask the adapter for a fresh scan first (takes ~4 s). Default true.
    pub scan: Option<bool>,
}

pub struct WifiList;
#[async_trait]
impl TypedTool for WifiList {
    type Args = ListArgs;
    const NAME: &'static str = "wifi_list";
    const DESCRIPTION: &'static str = "List Wi-Fi networks in range (name, signal, security, saved, connected) and the current connection.";
    fn assess(&self, _: &ListArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        Ok(Assessment {
            risk: Risk::Safe,
            summary: "List Wi-Fi networks".into(),
        })
    }
    async fn run(&self, a: ListArgs, _: &ToolContext) -> Result<Value, ToolError> {
        let nets = platform::list(a.scan.unwrap_or(true)).await?;
        let current = nets.iter().find(|n| n.connected).map(|n| n.ssid.clone());
        Ok(
            json!({ "connected_to": current, "networks": nets.into_iter().take(25).collect::<Vec<_>>() }),
        )
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct ConnectArgs {
    /// Network name (SSID).
    pub ssid: String,
    /// Only for a network that isn't saved yet. Ask the user; never guess.
    pub password: Option<String>,
}

pub struct WifiConnect;
#[async_trait]
impl TypedTool for WifiConnect {
    type Args = ConnectArgs;
    const NAME: &'static str = "wifi_connect";
    const DESCRIPTION: &'static str = "Connect to a Wi-Fi network by name. Saved networks need no password; for a new WPA2/WPA3 network pass the password the user gave.";
    fn assess(&self, a: &ConnectArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        if a.ssid.trim().is_empty() || a.ssid.len() > 32 {
            return Err(ToolError::InvalidArgs("SSID must be 1-32 bytes".into()));
        }
        if let Some(p) = &a.password {
            validate_passphrase(p)?;
        }
        Ok(Assessment {
            risk: Risk::Normal,
            summary: format!(
                "Connect to Wi-Fi '{}'{}",
                a.ssid,
                if a.password.is_some() {
                    " with the given password (saved as a new profile)"
                } else {
                    ""
                }
            ),
        })
    }
    async fn run(&self, a: ConnectArgs, _: &ToolContext) -> Result<Value, ToolError> {
        platform::connect(&a.ssid, a.password.as_deref()).await
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct NoArgs {}

pub struct WifiDisconnect;
#[async_trait]
impl TypedTool for WifiDisconnect {
    type Args = NoArgs;
    const NAME: &'static str = "wifi_disconnect";
    const DESCRIPTION: &'static str = "Disconnect from the current Wi-Fi network. This can cut WinAssist's own internet connection.";
    fn assess(&self, _: &NoArgs, _: &ToolContext) -> Result<Assessment, ToolError> {
        Ok(Assessment {
            // Dangerous: it can take the PC (and WinAssist, and remote access) offline.
            risk: Risk::Dangerous,
            summary: "Disconnect from Wi-Fi (this PC may go offline)".into(),
        })
    }
    async fn run(&self, _: NoArgs, _: &ToolContext) -> Result<Value, ToolError> {
        platform::disconnect().await
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use crate::winutil::{failed, from_wide, wide};
    use std::time::Duration;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::NetworkManagement::WiFi::*;
    use windows::core::{GUID, PCWSTR};

    struct Client(HANDLE);
    impl Drop for Client {
        fn drop(&mut self) {
            unsafe { WlanCloseHandle(self.0, None) };
        }
    }
    // The WLAN client handle may be used from any thread.
    unsafe impl Send for Client {}
    unsafe impl Sync for Client {}

    /// Since Windows 11 24H2, seeing networks needs Location to be on.
    const DENIED: u32 = 5;

    fn err(what: &str, code: u32) -> ToolError {
        if code == DENIED {
            return ToolError::Failed(anyhow::anyhow!(
                "{what}: Windows only shows Wi-Fi networks to apps when Location is on. Turn on \"Location services\" and \"Let desktop apps access your location\" in Settings > Privacy & security > Location. Saved networks can still be connected by their exact name."
            ));
        }
        let msg = crate::winutil::win32_msg(code);
        failed(what, msg)
    }

    fn open() -> Result<(Client, GUID), ToolError> {
        let mut ver = 0u32;
        let mut h = HANDLE::default();
        let r = unsafe { WlanOpenHandle(2, None, &mut ver, &mut h) };
        if r != 0 {
            return Err(ToolError::Unsupported(format!(
                "Wi-Fi is not available (WLAN service not running or no adapter): {}",
                crate::winutil::win32_msg(r)
            )));
        }
        let c = Client(h);
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        let r = unsafe { WlanEnumInterfaces(c.0, None, &mut list) };
        if r != 0 {
            return Err(err("could not list Wi-Fi adapters", r));
        }
        let guid = unsafe {
            let l = &*list;
            let g = (l.dwNumberOfItems > 0).then(|| l.InterfaceInfo[0].InterfaceGuid);
            WlanFreeMemory(list as *const _);
            g
        };
        let g =
            guid.ok_or_else(|| ToolError::Unsupported("this PC has no Wi-Fi adapter".into()))?;
        Ok((c, g))
    }

    fn networks(c: &Client, g: &GUID) -> Result<Vec<Network>, ToolError> {
        try_networks(c, g).map_err(|r| err("could not list Wi-Fi networks", r))
    }

    /// Name of the saved profile called `ssid`.
    fn saved_profile(c: &Client, g: &GUID, ssid: &str) -> Option<String> {
        let mut list: *mut WLAN_PROFILE_INFO_LIST = std::ptr::null_mut();
        if unsafe { WlanGetProfileList(c.0, g, None, &mut list) } != 0 {
            return None;
        }
        unsafe {
            let l = &*list;
            let items =
                std::slice::from_raw_parts(l.ProfileInfo.as_ptr(), l.dwNumberOfItems as usize);
            let names: Vec<String> = items.iter().map(|p| from_wide(&p.strProfileName)).collect();
            WlanFreeMemory(list as *const _);
            names
                .iter()
                .find(|n| *n == ssid)
                .or_else(|| names.iter().find(|n| n.eq_ignore_ascii_case(ssid)))
                .cloned()
        }
    }

    /// The saved profile as XML, its key still encrypted by Windows.
    fn profile_backup(c: &Client, g: &GUID, name: &str) -> Option<Vec<u16>> {
        let n = wide(name);
        let mut xml = windows::core::PWSTR::null();
        let r = unsafe { WlanGetProfile(c.0, g, PCWSTR(n.as_ptr()), None, &mut xml, None, None) };
        if r != 0 || xml.is_null() {
            return None;
        }
        unsafe {
            let mut v = xml.as_wide().to_vec();
            v.push(0);
            WlanFreeMemory(xml.0 as *const _);
            Some(v)
        }
    }

    fn set_profile(c: &Client, g: &GUID, xml: &[u16]) -> Result<(), ToolError> {
        let mut reason = 0u32;
        let r = unsafe {
            WlanSetProfile(
                c.0,
                g,
                0,
                PCWSTR(xml.as_ptr()),
                PCWSTR::null(),
                true,
                None,
                &mut reason,
            )
        };
        if r != 0 {
            return Err(failed(
                &format!("Windows rejected the profile (reason {reason})"),
                crate::winutil::win32_msg(r),
            ));
        }
        Ok(())
    }

    fn start_connecting(c: &Client, g: &GUID, profile: &str) -> Result<(), ToolError> {
        let pw = wide(profile);
        let params = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: PCWSTR(pw.as_ptr()),
            pDot11Ssid: std::ptr::null_mut(),
            pDesiredBssidList: std::ptr::null_mut(),
            dot11BssType: dot11_BSS_type_any,
            dwFlags: 0,
        };
        match unsafe { WlanConnect(c.0, g, &params, None) } {
            0 => Ok(()),
            r => Err(failed(
                "could not start connecting",
                crate::winutil::win32_msg(r),
            )),
        }
    }

    /// Whether the adapter is connected to anything (works without Location).
    fn is_connected(c: &Client, g: &GUID) -> bool {
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if unsafe { WlanEnumInterfaces(c.0, None, &mut list) } != 0 {
            return false;
        }
        unsafe {
            let l = &*list;
            let items =
                std::slice::from_raw_parts(l.InterfaceInfo.as_ptr(), l.dwNumberOfItems as usize);
            let on = items
                .iter()
                .any(|i| i.InterfaceGuid == *g && i.isState == wlan_interface_state_connected);
            WlanFreeMemory(list as *const _);
            on
        }
    }

    /// Location is off, so Windows hides the networks: use the saved profile.
    async fn connect_blind(c: &Client, g: &GUID, ssid: &str) -> Result<Value, ToolError> {
        let Some(profile) = saved_profile(c, g, ssid) else {
            return Err(err(&format!("'{ssid}' is not a saved network"), DENIED));
        };
        start_connecting(c, g, &profile)?;
        // The old connection can look connected for a moment.
        tokio::time::sleep(Duration::from_secs(3)).await;
        for _ in 0..24 {
            if is_connected(c, g) {
                return Ok(json!({
                    "connected_to": profile,
                    "note": "Windows hides the current network's name while Location is off, so this was not double-checked"
                }));
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        Err(ToolError::Failed(anyhow::anyhow!(
            "could not connect to '{profile}' within 15 s"
        )))
    }

    fn try_networks(c: &Client, g: &GUID) -> Result<Vec<Network>, u32> {
        let mut list: *mut WLAN_AVAILABLE_NETWORK_LIST = std::ptr::null_mut();
        let r = unsafe { WlanGetAvailableNetworkList(c.0, g, 0, None, &mut list) };
        if r != 0 {
            return Err(r);
        }
        let mut out = vec![];
        unsafe {
            let l = &*list;
            let items = std::slice::from_raw_parts(l.Network.as_ptr(), l.dwNumberOfItems as usize);
            for n in items {
                let len = (n.dot11Ssid.uSSIDLength as usize).min(32);
                out.push(Network {
                    ssid: ssid_from_bytes(&n.dot11Ssid.ucSSID[..len]),
                    signal: n.wlanSignalQuality,
                    security: security_label(n.dot11DefaultAuthAlgorithm.0 as u32),
                    saved: n.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0,
                    connected: n.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
                    profile: from_wide(&n.strProfileName),
                    auth: n.dot11DefaultAuthAlgorithm.0 as u32,
                    cipher: n.dot11DefaultCipherAlgorithm.0 as u32,
                });
            }
            WlanFreeMemory(list as *const _);
        }
        Ok(dedupe(out))
    }

    fn current_ssid(c: &Client, g: &GUID) -> Option<String> {
        let mut size = 0u32;
        let mut data: *mut core::ffi::c_void = std::ptr::null_mut();
        let r = unsafe {
            WlanQueryInterface(
                c.0,
                g,
                wlan_intf_opcode_current_connection,
                None,
                &mut size,
                &mut data,
                None,
            )
        };
        if r != 0 || data.is_null() {
            return None;
        }
        unsafe {
            let a = &*(data as *const WLAN_CONNECTION_ATTRIBUTES);
            let s = (a.isState == wlan_interface_state_connected).then(|| {
                let ss = &a.wlanAssociationAttributes.dot11Ssid;
                ssid_from_bytes(&ss.ucSSID[..(ss.uSSIDLength as usize).min(32)])
            });
            WlanFreeMemory(data as *const _);
            s
        }
    }

    pub async fn list(scan: bool) -> Result<Vec<Network>, ToolError> {
        let (c, g) = open()?;
        if scan {
            unsafe { WlanScan(c.0, &g, None, None, None) };
            tokio::time::sleep(Duration::from_secs(4)).await;
        }
        networks(&c, &g)
    }

    pub async fn connect(ssid: &str, password: Option<&str>) -> Result<Value, ToolError> {
        let (c, g) = open()?;
        let mut nets = match try_networks(&c, &g) {
            Err(DENIED) => return connect_blind(&c, &g, ssid).await,
            r => r.map_err(|r| err("could not list Wi-Fi networks", r))?,
        };
        if find(&nets, ssid).is_none() {
            unsafe { WlanScan(c.0, &g, None, None, None) };
            tokio::time::sleep(Duration::from_secs(4)).await;
            nets = networks(&c, &g)?;
        }
        let n = find(&nets, ssid).cloned().ok_or_else(|| {
            ToolError::Failed(anyhow::anyhow!(
                "no Wi-Fi network named '{ssid}' is in range"
            ))
        })?;
        let previous = current_ssid(&c, &g);
        let mut created = false;
        let mut backup = None;
        let profile = if n.saved && !n.profile.is_empty() && password.is_none() {
            n.profile.clone()
        } else {
            let xml = profile_xml(&n.ssid, n.auth, n.cipher, password)?;
            // A new password replaces the saved profile; keep the old one in
            // case the new password is wrong.
            backup = saved_profile(&c, &g, &n.ssid).and_then(|p| profile_backup(&c, &g, &p));
            set_profile(&c, &g, &wide(&xml))?;
            created = true;
            n.ssid.clone()
        };
        start_connecting(&c, &g, &profile)?;
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if current_ssid(&c, &g).as_deref() == Some(n.ssid.as_str()) {
                return Ok(
                    json!({ "connected_to": n.ssid, "new_profile": created, "previous": previous }),
                );
            }
        }
        if created {
            // Don't leave a profile with a wrong password behind.
            let pw = wide(&profile);
            unsafe { WlanDeleteProfile(c.0, &g, PCWSTR(pw.as_ptr()), None) };
            if let Some(old) = &backup {
                let _ = set_profile(&c, &g, old);
            }
        }
        Err(ToolError::Failed(anyhow::anyhow!(
            "could not connect to '{}' within 15 s{}",
            n.ssid,
            if created { " (wrong password?)" } else { "" }
        )))
    }

    pub async fn disconnect() -> Result<Value, ToolError> {
        let (c, g) = open()?;
        let prev = current_ssid(&c, &g);
        let r = unsafe { WlanDisconnect(c.0, &g, None) };
        if r != 0 {
            return Err(err("could not disconnect", r));
        }
        Ok(json!({ "disconnected_from": prev }))
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;
    fn no() -> ToolError {
        ToolError::Unsupported("Wi-Fi control is only available on Windows".into())
    }
    pub async fn list(_: bool) -> Result<Vec<Network>, ToolError> {
        Err(no())
    }
    pub async fn connect(_: &str, _: Option<&str>) -> Result<Value, ToolError> {
        Err(no())
    }
    pub async fn disconnect() -> Result<Value, ToolError> {
        Err(no())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(ssid: &str, signal: u32, saved: bool, connected: bool) -> Network {
        Network {
            ssid: ssid.into(),
            signal,
            security: "WPA2",
            saved,
            connected,
            profile: if saved { ssid.into() } else { String::new() },
            auth: 7,
            cipher: 4,
        }
    }

    #[test]
    fn profile_for_wpa2() {
        let x = profile_xml("Home & Co", 7, 4, Some("pa<ss>word")).unwrap();
        assert!(x.contains("<name>Home &amp; Co</name>"));
        assert!(x.contains("<hex>486F6D65202620436F</hex>"));
        assert!(x.contains("<authentication>WPA2PSK</authentication><encryption>AES</encryption>"));
        assert!(x.contains("<keyType>passPhrase</keyType>"));
        assert!(x.contains("<keyMaterial>pa&lt;ss&gt;word</keyMaterial>"));
    }

    #[test]
    fn profile_for_open_and_wpa3() {
        let x = profile_xml("Cafe", 1, 0, None).unwrap();
        assert!(x.contains("<authentication>open</authentication><encryption>none</encryption>"));
        assert!(!x.contains("sharedKey"));
        let x = profile_xml("New", 9, 4, Some("12345678")).unwrap();
        assert!(x.contains("WPA3SAE"));
    }

    #[test]
    fn profile_errors() {
        assert!(matches!(
            profile_xml("Corp", 6, 4, Some("x")),
            Err(ToolError::Unsupported(_))
        ));
        assert!(profile_xml("Home", 7, 4, None).is_err());
        assert!(profile_xml("Home", 7, 4, Some("short")).is_err());
        let hex = "a".repeat(64);
        assert!(
            profile_xml("Home", 7, 4, Some(&hex))
                .unwrap()
                .contains("networkKey")
        );
    }

    #[test]
    fn dedupe_and_find() {
        let v = dedupe(vec![
            net("Home", 40, false, false),
            net("Home", 80, true, false),
            net("Cafe", 90, false, false),
            net("", 99, false, false),
            net("Office", 30, true, true),
        ]);
        let names: Vec<_> = v.iter().map(|n| n.ssid.as_str()).collect();
        assert_eq!(names, ["Office", "Cafe", "Home"]);
        let home = find(&v, "home").unwrap();
        assert_eq!(home.signal, 80);
        assert!(home.saved);
        assert_eq!(home.profile, "Home");
    }

    #[test]
    fn assess_never_shows_password() {
        let a = ConnectArgs {
            ssid: "Home".into(),
            password: Some("hunter2hunter2".into()),
        };
        let s = WifiConnect.assess(&a, &ToolContext::default()).unwrap();
        assert!(!s.summary.contains("hunter2"));
        assert_eq!(
            WifiDisconnect
                .assess(&NoArgs {}, &ToolContext::default())
                .unwrap()
                .risk,
            Risk::Dangerous
        );
    }
}
