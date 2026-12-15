//! Small Windows helpers shared by the settings tools: per-user registry values,
//! setting-change broadcasts, COM initialisation and hidden helper processes.

use assistant_core::tools::ToolError;
use std::os::windows::ffi::OsStrExt;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
    RegSetKeyValueW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};
use windows::core::PCWSTR;

pub fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(Some(0))
        .collect()
}

/// UTF-16 buffer (possibly NUL-terminated) to String.
pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Human-readable text for a Win32 error code.
pub fn win32_msg(code: u32) -> String {
    let hr = windows::core::HRESULT(((code & 0xFFFF) | 0x8007_0000) as i32);
    let m = windows::core::Error::from_hresult(hr).message();
    if m.is_empty() {
        format!("error {code}")
    } else {
        m
    }
}

pub fn failed(what: &str, e: impl std::fmt::Display) -> ToolError {
    ToolError::Failed(anyhow::anyhow!("{what}: {e}"))
}

/// Read a DWORD under HKEY_CURRENT_USER. `None` if the value does not exist.
pub fn get_dword(key: &str, name: &str) -> Result<Option<u32>, ToolError> {
    let (k, n) = (wide(key), wide(name));
    let mut v: u32 = 0;
    let mut size = 4u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(k.as_ptr()),
            PCWSTR(n.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut u32 as *mut _),
            Some(&mut size),
        )
    };
    match r {
        ERROR_SUCCESS => Ok(Some(v)),
        ERROR_FILE_NOT_FOUND => Ok(None),
        e => Err(failed(&format!("read HKCU\\{key}\\{name}"), win32_msg(e.0))),
    }
}

pub fn set_dword(key: &str, name: &str, value: u32) -> Result<(), ToolError> {
    let (k, n) = (wide(key), wide(name));
    let r = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(k.as_ptr()),
            PCWSTR(n.as_ptr()),
            REG_DWORD.0,
            Some(&value as *const u32 as *const _),
            4,
        )
    };
    if r == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(failed(
            &format!("write HKCU\\{key}\\{name}"),
            win32_msg(r.0),
        ))
    }
}

pub fn get_string(key: &str, name: &str) -> Result<Option<String>, ToolError> {
    let (k, n) = (wide(key), wide(name));
    let mut buf = vec![0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(k.as_ptr()),
            PCWSTR(n.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
    };
    match r {
        ERROR_SUCCESS => Ok(Some(from_wide(&buf))),
        ERROR_FILE_NOT_FOUND => Ok(None),
        e => Err(failed(&format!("read HKCU\\{key}\\{name}"), win32_msg(e.0))),
    }
}

pub fn set_string(key: &str, name: &str, value: &str) -> Result<(), ToolError> {
    let (k, n, v) = (wide(key), wide(name), wide(value));
    let r = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(k.as_ptr()),
            PCWSTR(n.as_ptr()),
            REG_SZ.0,
            Some(v.as_ptr() as *const _),
            (v.len() * 2) as u32,
        )
    };
    if r == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(failed(
            &format!("write HKCU\\{key}\\{name}"),
            win32_msg(r.0),
        ))
    }
}

pub fn set_binary(key: &str, name: &str, value: &[u8]) -> Result<(), ToolError> {
    use windows::Win32::System::Registry::REG_BINARY;
    let (k, n) = (wide(key), wide(name));
    let r = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(k.as_ptr()),
            PCWSTR(n.as_ptr()),
            REG_BINARY.0,
            Some(value.as_ptr() as *const _),
            value.len() as u32,
        )
    };
    if r == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(failed(
            &format!("write HKCU\\{key}\\{name}"),
            win32_msg(r.0),
        ))
    }
}

/// Tell running apps (Explorer, UWP frame, Win32 apps) that a setting changed.
/// `area` is the lParam string, e.g. "ImmersiveColorSet" or "TraySettings".
pub fn broadcast_setting_change(area: &str) {
    let a = wide(area);
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(a.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            2000,
            None,
        );
    }
}

/// Initialises COM (multithreaded) on the current thread for its lifetime.
/// Use inside `spawn_blocking` closures.
pub struct ComGuard(bool);
impl Default for ComGuard {
    fn default() -> Self {
        Self::new()
    }
}
impl ComGuard {
    pub fn new() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // S_FALSE (already initialised) also needs a matching uninit; RPC_E_CHANGED_MODE does not.
        ComGuard(hr.is_ok())
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// Run a hidden helper process and return trimmed stdout. Arguments are fixed
/// strings built by WinAssist, never model text.
pub async fn run_hidden(program: &str, args: &[&str]) -> Result<String, ToolError> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = tokio::process::Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .await
        .map_err(|e| failed(&format!("could not run {program}"), e))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(failed(
            &format!("{program} failed"),
            err.lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .trim(),
        ));
    }
    Ok(stdout)
}
