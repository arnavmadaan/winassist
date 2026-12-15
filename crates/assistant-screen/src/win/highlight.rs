//! A click-through colored border around an element, shown briefly before an
//! action (trust, and it makes demos readable). Four thin topmost,
//! non-activating, transparent-to-input bars; no painting code needed.

use assistant_core::screen::Rect;
use std::sync::Once;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::CreateSolidBrush;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

const CLASS: windows::core::PCWSTR = w!("WinAssistHighlight");
const THICK: i32 = 3;

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}

fn register() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: inst.into(),
            lpszClassName: CLASS,
            // Accent orange (COLORREF is 0x00BBGGRR).
            hbrBackground: CreateSolidBrush(COLORREF(0x0016_73F9)),
            ..Default::default()
        };
        RegisterClassW(&wc);
    });
}

/// Blocks for `ms` milliseconds (call from a blocking thread).
pub fn show(r: Rect, ms: u32) {
    if r.is_empty() {
        return;
    }
    register();
    let bars = [
        (r.x - THICK, r.y - THICK, r.w + 2 * THICK, THICK),
        (r.x - THICK, r.bottom(), r.w + 2 * THICK, THICK),
        (r.x - THICK, r.y, THICK, r.h),
        (r.right(), r.y, THICK, r.h),
    ];
    let ex =
        WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
    let mut wins = vec![];
    unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        for (x, y, w, h) in bars {
            if let Ok(hw) = CreateWindowExW(
                ex,
                CLASS,
                w!(""),
                WS_POPUP,
                x,
                y,
                w,
                h,
                None,
                None,
                Some(inst.into()),
                None,
            ) {
                let _ = SetLayeredWindowAttributes(hw, COLORREF(0), 230, LWA_ALPHA);
                let _ = ShowWindow(hw, SW_SHOWNOACTIVATE);
                wins.push(hw);
            }
        }
        let end = Instant::now() + Duration::from_millis(ms as u64);
        let mut msg = MSG::default();
        while Instant::now() < end {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        for hw in wins {
            let _ = DestroyWindow(hw);
        }
    }
}
