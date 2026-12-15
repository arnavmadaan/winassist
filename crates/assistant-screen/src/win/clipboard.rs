//! Clipboard snapshot/restore (all formats), text get/set.
//!
//! Text we put on the clipboard temporarily is marked so clipboard history
//! (Win+V) and cloud clipboard skip it.

use assistant_core::screen::{ScreenError, ScreenResult};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::core::w;

const CF_UNICODETEXT: u32 = 13;
/// Formats whose handles are not HGLOBALs (bitmaps, palettes, metafiles, owner display).
const NON_HGLOBAL: &[u32] = &[2, 3, 9, 14, 0x0080, 0x0081, 0x0082, 0x0083, 0x008E];
const MAX_FORMAT_BYTES: usize = 32 * 1024 * 1024;

struct Open;
impl Open {
    fn new() -> ScreenResult<Self> {
        let start = Instant::now();
        loop {
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Ok(Open);
            }
            if start.elapsed() > Duration::from_millis(500) {
                return Err(ScreenError::Failed(
                    "the clipboard is busy (another app has it open)".into(),
                ));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

/// Everything that was on the clipboard.
pub struct Saved(Vec<(u32, Vec<u8>)>);

pub fn sequence() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

pub fn save() -> ScreenResult<Saved> {
    let _o = Open::new()?;
    let mut out = vec![];
    let mut fmt = 0u32;
    loop {
        fmt = unsafe { EnumClipboardFormats(fmt) };
        if fmt == 0 {
            break;
        }
        if NON_HGLOBAL.contains(&fmt) {
            continue;
        }
        let Ok(h) = (unsafe { GetClipboardData(fmt) }) else {
            continue;
        };
        let g = HGLOBAL(h.0);
        unsafe {
            let size = GlobalSize(g);
            if size == 0 || size > MAX_FORMAT_BYTES {
                continue;
            }
            let p = GlobalLock(g) as *const u8;
            if p.is_null() {
                continue;
            }
            out.push((fmt, std::slice::from_raw_parts(p, size).to_vec()));
            let _ = GlobalUnlock(g);
        }
    }
    Ok(Saved(out))
}

fn put(fmt: u32, bytes: &[u8]) -> ScreenResult<()> {
    unsafe {
        let g = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1))
            .map_err(|e| ScreenError::Failed(e.to_string()))?;
        let p = GlobalLock(g) as *mut u8;
        if p.is_null() {
            let _ = GlobalFree(Some(g));
            return Err(ScreenError::Failed("GlobalLock failed".into()));
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        let _ = GlobalUnlock(g);
        if SetClipboardData(fmt, Some(HANDLE(g.0))).is_err() {
            let _ = GlobalFree(Some(g));
            return Err(ScreenError::Failed("SetClipboardData failed".into()));
        }
    }
    Ok(())
}

pub fn restore(s: &Saved) -> ScreenResult<()> {
    let _o = Open::new()?;
    unsafe { EmptyClipboard() }.map_err(|e| ScreenError::Failed(e.to_string()))?;
    for (fmt, bytes) in &s.0 {
        let _ = put(*fmt, bytes);
    }
    Ok(())
}

fn utf16z(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(|u| u.to_le_bytes())
        .collect()
}

/// Replace the clipboard with `text`. `transient` marks it as not for history.
pub fn set_text(text: &str, transient: bool) -> ScreenResult<()> {
    let _o = Open::new()?;
    unsafe { EmptyClipboard() }.map_err(|e| ScreenError::Failed(e.to_string()))?;
    put(CF_UNICODETEXT, &utf16z(text))?;
    if transient {
        unsafe {
            let excl = RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
            let hist = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
            let cloud = RegisterClipboardFormatW(w!("CanUploadToCloudClipboard"));
            let _ = put(excl, &[0]);
            let _ = put(hist, &0u32.to_le_bytes());
            let _ = put(cloud, &0u32.to_le_bytes());
        }
    }
    Ok(())
}

pub fn get_text() -> ScreenResult<Option<String>> {
    let _o = Open::new()?;
    unsafe {
        let Ok(h) = GetClipboardData(CF_UNICODETEXT) else {
            return Ok(None);
        };
        let g = HGLOBAL(h.0);
        let p = GlobalLock(g) as *const u16;
        if p.is_null() {
            return Ok(None);
        }
        let max = GlobalSize(g) / 2;
        let mut n = 0;
        while n < max && *p.add(n) != 0 {
            n += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
        let _ = GlobalUnlock(g);
        Ok(Some(s))
    }
}

/// Wait until the clipboard sequence number moves past `before`.
pub fn wait_change(before: u32, max: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < max {
        if sequence() != before {
            return true;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    false
}
