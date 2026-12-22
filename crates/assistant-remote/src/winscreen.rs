//! Windows screen capture (GDI) and remote input (SendInput) for the phone viewer.
//!
//! Captures one monitor with `BitBlt` (cursor drawn in), downsizes and
//! JPEG-encodes it. Remote input moves the real mouse/keyboard, so it is only
//! used when the user switched on "Allow control from paired phones".

use crate::protocol::{InputEvent, MonitorInfo};
use crate::server::{InputSink, ScreenSource};

use assistant_screen::MouseButton;
use assistant_screen::keys::{KeyCombo, KeyVerdict, check};
use assistant_screen::win::{KeepAwake, foreground, input};
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::BOOL;

pub struct GdiScreen;

/// Monitor rectangles on the virtual desktop: primary first, then left to right.
fn monitor_rects() -> Vec<RECT> {
    unsafe extern "system" fn cb(_: HMONITOR, _: HDC, r: *mut RECT, l: LPARAM) -> BOOL {
        unsafe { (*(l.0 as *mut Vec<RECT>)).push(*r) };
        BOOL(1)
    }
    let mut v: Vec<RECT> = vec![];
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(cb),
            LPARAM(&mut v as *mut Vec<RECT> as isize),
        )
    };
    // The primary monitor's top-left corner is always (0, 0).
    v.sort_by_key(|r| ((r.left, r.top) != (0, 0), r.left, r.top));
    v
}

fn monitor_rect(i: usize) -> Result<RECT, String> {
    let v = monitor_rects();
    // A monitor may have been unplugged since the phone picked it.
    v.get(i)
        .or(v.first())
        .copied()
        .ok_or_else(|| "no screen is connected".into())
}

impl ScreenSource for GdiScreen {
    fn monitors(&self) -> Vec<MonitorInfo> {
        monitor_rects()
            .iter()
            .map(|r| MonitorInfo {
                w: (r.right - r.left) as u32,
                h: (r.bottom - r.top) as u32,
                primary: (r.left, r.top) == (0, 0),
            })
            .collect()
    }

    fn keep_awake(&self) -> Option<Box<dyn Send>> {
        Some(Box::new(KeepAwake::start()))
    }

    fn capture(&self, monitor: usize, max_width: u32) -> Result<(Vec<u8>, u32, u32), String> {
        let r = monitor_rect(monitor)?;
        let (left, top) = (r.left, r.top);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w <= 0 || h <= 0 {
            return Err("no screen".into());
        }
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        unsafe {
            let screen = GetDC(None);
            if screen.is_invalid() {
                return Err("cannot open the screen (is the PC locked?)".into());
            }
            let mem = CreateCompatibleDC(Some(screen));
            let bmp = CreateCompatibleBitmap(screen, w, h);
            let old = SelectObject(mem, bmp.into());
            let r = BitBlt(
                mem,
                0,
                0,
                w,
                h,
                Some(screen),
                left,
                top,
                SRCCOPY | CAPTUREBLT,
            );
            // Draw the mouse pointer, which BitBlt leaves out.
            let mut ci = CURSORINFO {
                cbSize: std::mem::size_of::<CURSORINFO>() as u32,
                ..Default::default()
            };
            if GetCursorInfo(&mut ci).is_ok() && ci.flags == CURSOR_SHOWING {
                let mut ii = ICONINFO::default();
                if GetIconInfo(ci.hCursor.into(), &mut ii).is_ok() {
                    let (x, y) = (
                        ci.ptScreenPos.x - left - ii.xHotspot as i32,
                        ci.ptScreenPos.y - top - ii.yHotspot as i32,
                    );
                    let _ = DrawIconEx(mem, x, y, ci.hCursor.into(), 0, 0, 0, None, DI_NORMAL);
                    if !ii.hbmMask.is_invalid() {
                        let _ = DeleteObject(ii.hbmMask.into());
                    }
                    if !ii.hbmColor.is_invalid() {
                        let _ = DeleteObject(ii.hbmColor.into());
                    }
                }
            }
            let mut bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let lines = GetDIBits(
                mem,
                bmp,
                0,
                h as u32,
                Some(bgra.as_mut_ptr() as *mut _),
                &mut bi,
                DIB_RGB_COLORS,
            );
            SelectObject(mem, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
            if r.is_err() || lines == 0 {
                return Err(
                    "screen capture failed (the PC may be locked or on the secure desktop)".into(),
                );
            }
        }
        let rgb: Vec<u8> = bgra
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0]])
            .collect();
        let img = image::RgbImage::from_raw(w as u32, h as u32, rgb).ok_or("bad frame")?;
        let img = if w as u32 > max_width {
            let nh = (h as u64 * max_width as u64 / w as u64) as u32;
            image::imageops::resize(&img, max_width, nh, image::imageops::FilterType::Triangle)
        } else {
            img
        };
        let (fw, fh) = img.dimensions();
        crate::testpattern::encode_jpeg(&img, 60).map(|j| (j, fw, fh))
    }
}

pub struct SendInputSink;

/// A point given as a fraction of a monitor, in virtual-desktop pixels.
fn point(r: RECT, x: f32, y: f32) -> (i32, i32) {
    let at = |lo: i32, hi: i32, f: f32| {
        let f = if f.is_finite() {
            f.clamp(0.0, 1.0)
        } else {
            0.0
        };
        (lo + ((hi - lo) as f32 * f) as i32).min(hi - 1)
    };
    (at(r.left, r.right, x), at(r.top, r.bottom, y))
}

impl InputSink for SendInputSink {
    fn apply(&self, ev: &InputEvent, monitor: usize) -> Result<(), String> {
        let r = monitor_rect(monitor)?;
        let at = |x: f32, y: f32| point(r, x, y);
        let done = match ev {
            InputEvent::Tap { x, y, right } => {
                let (x, y) = at(*x, *y);
                let button = if *right {
                    MouseButton::Right
                } else {
                    MouseButton::Left
                };
                input::click(x, y, button, false)
            }
            InputEvent::DoubleTap { x, y } => {
                let (x, y) = at(*x, *y);
                input::click(x, y, MouseButton::Left, true)
            }
            InputEvent::Drag { x0, y0, x1, y1 } => input::drag(at(*x0, *y0), at(*x1, *y1)),
            InputEvent::Scroll { x, y, dy } => {
                let (x, y) = at(*x, *y);
                input::wheel(x, y, (*dy).clamp(-20, 20))
            }
            InputEvent::Text { text } => {
                input::type_text(&text.chars().take(2000).collect::<String>(), None)
            }
            InputEvent::Key { key } if key.eq_ignore_ascii_case("win") => input::win_key(),
            InputEvent::Key { key } => {
                let c = KeyCombo::parse(key)?;
                // The person pressed it, so only what Windows can't take from
                // an app is refused.
                if let KeyVerdict::Refused(why) = check(&c) {
                    return Err(why);
                }
                input::chord(&c)
            }
        };
        done.map_err(|e| e.to_string())?;
        // Windows silently drops input aimed at windows with more rights.
        if foreground::window_info(foreground::foreground_hwnd()).is_ok_and(|w| w.elevated) {
            return Err(
                "a window running as administrator is in front; Windows blocks remote input to it"
                    .into(),
            );
        }
        Ok(())
    }
}
