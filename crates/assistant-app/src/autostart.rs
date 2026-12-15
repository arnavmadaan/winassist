//! Start WinAssist when the user signs in: a value under
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`. The registry is the
//! source of truth (the installer can set it too); `Config::start_at_login`
//! only mirrors it for the settings screens.

/// Command-line flag: start hidden in the tray.
pub const BACKGROUND_FLAG: &str = "--background";

#[cfg(windows)]
mod imp {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW,
        RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    };
    use windows::core::{PCWSTR, w};

    const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    const NAME: PCWSTR = w!("WinAssist");

    fn open(access: windows::Win32::System::Registry::REG_SAM_FLAGS) -> Option<HKEY> {
        let mut k = HKEY::default();
        (unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, RUN, None, access, &mut k) } == ERROR_SUCCESS)
            .then_some(k)
    }

    pub fn is_enabled() -> bool {
        let Some(k) = open(KEY_READ) else {
            return false;
        };
        let r = unsafe { RegQueryValueExW(k, NAME, None, None, None, None) };
        unsafe {
            let _ = RegCloseKey(k);
        }
        r == ERROR_SUCCESS
    }

    pub fn set(on: bool) -> Result<(), String> {
        let k = open(KEY_SET_VALUE).ok_or("could not open the Run key")?;
        let r = if on {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let cmd = format!("\"{}\" {}", exe.display(), super::BACKGROUND_FLAG);
            let wide: Vec<u16> = cmd.encode_utf16().chain([0]).collect();
            let bytes =
                unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
            unsafe { RegSetValueExW(k, NAME, None, REG_SZ, Some(bytes)) }
        } else {
            match unsafe { RegDeleteValueW(k, NAME) } {
                r if r == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND => ERROR_SUCCESS,
                r => r,
            }
        };
        unsafe {
            let _ = RegCloseKey(k);
        }
        if r == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("registry error {}", r.0))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn is_enabled() -> bool {
        false
    }
    pub fn set(on: bool) -> Result<(), String> {
        if on {
            Err("start at login is only available on Windows".into())
        } else {
            Ok(())
        }
    }
}

pub use imp::{is_enabled, set};

/// Make the registry match `want`, if it doesn't already.
pub fn sync(want: bool) -> Result<(), String> {
    if is_enabled() == want {
        // Re-write when on, so a moved or updated exe path is picked up.
        if want {
            return set(true);
        }
        return Ok(());
    }
    set(want)
}
