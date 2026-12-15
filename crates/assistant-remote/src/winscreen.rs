//! Windows screen capture (GDI) and remote input (SendInput) for the phone viewer.
//!
//! v1 captures the primary monitor with `BitBlt` (cursor drawn in), downsizes
//! and JPEG-encodes it. Remote input moves the real mouse/keyboard, so it is
//! only used when the user switched on "Allow control from paired phones".

use crate::protocol::InputEvent;
use crate::server::{InputSink, ScreenSource};

use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct GdiScreen;

fn primary_size() -> (i32, i32) {
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}

impl ScreenSource for GdiScreen {
    fn capture(&self, max_width: u32) -> Result<(Vec<u8>, u32, u32), String> {
        let (w, h) = primary_size();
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
            let r = BitBlt(mem, 0, 0, w, h, Some(screen), 0, 0, SRCCOPY | CAPTUREBLT);
            // Draw the mouse pointer, which BitBlt leaves out.
            let mut ci = CURSORINFO {
                cbSize: std::mem::size_of::<CURSORINFO>() as u32,
                ..Default::default()
            };
            if GetCursorInfo(&mut ci).is_ok() && ci.flags == CURSOR_SHOWING {
                let mut ii = ICONINFO::default();
                if GetIconInfo(ci.hCursor.into(), &mut ii).is_ok() {
                    let (x, y) = (
                        ci.ptScreenPos.x - ii.xHotspot as i32,
                        ci.ptScreenPos.y - ii.yHotspot as i32,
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

fn abs(x: f32, y: f32) -> (i32, i32) {
    (
        (x.clamp(0.0, 1.0) * 65535.0) as i32,
        (y.clamp(0.0, 1.0) * 65535.0) as i32,
    )
}

fn mouse(dx: i32, dy: i32, flags: MOUSE_EVENT_FLAGS, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn key(vk: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn send(inputs: &[INPUT]) -> Result<(), String> {
    let n = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    if n as usize == inputs.len() {
        Ok(())
    } else {
        Err("Windows blocked the input (an elevated window or the lock screen is in front)".into())
    }
}

fn vk_for(name: &str) -> Option<VIRTUAL_KEY> {
    Some(match name.to_ascii_lowercase().as_str() {
        "enter" => VK_RETURN,
        "backspace" => VK_BACK,
        "escape" | "esc" => VK_ESCAPE,
        "tab" => VK_TAB,
        "delete" => VK_DELETE,
        "up" => VK_UP,
        "down" => VK_DOWN,
        "left" => VK_LEFT,
        "right" => VK_RIGHT,
        "home" => VK_HOME,
        "end" => VK_END,
        "pageup" => VK_PRIOR,
        "pagedown" => VK_NEXT,
        "space" => VK_SPACE,
        "win" => VK_LWIN,
        _ => return None,
    })
}

impl InputSink for SendInputSink {
    fn apply(&self, ev: &InputEvent) -> Result<(), String> {
        let move_to = |x: f32, y: f32| {
            let (ax, ay) = abs(x, y);
            mouse(ax, ay, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, 0)
        };
        match ev {
            InputEvent::Tap { x, y, right } => {
                let (d, u) = if *right {
                    (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)
                } else {
                    (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)
                };
                send(&[move_to(*x, *y), mouse(0, 0, d, 0), mouse(0, 0, u, 0)])
            }
            InputEvent::DoubleTap { x, y } => send(&[
                move_to(*x, *y),
                mouse(0, 0, MOUSEEVENTF_LEFTDOWN, 0),
                mouse(0, 0, MOUSEEVENTF_LEFTUP, 0),
                mouse(0, 0, MOUSEEVENTF_LEFTDOWN, 0),
                mouse(0, 0, MOUSEEVENTF_LEFTUP, 0),
            ]),
            InputEvent::Drag { x0, y0, x1, y1 } => {
                let mut v = vec![move_to(*x0, *y0), mouse(0, 0, MOUSEEVENTF_LEFTDOWN, 0)];
                for i in 1..=10 {
                    let t = i as f32 / 10.0;
                    v.push(move_to(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t));
                }
                v.push(mouse(0, 0, MOUSEEVENTF_LEFTUP, 0));
                send(&v)
            }
            InputEvent::Scroll { x, y, dy } => send(&[
                move_to(*x, *y),
                mouse(0, 0, MOUSEEVENTF_WHEEL, dy.clamp(&-20, &20) * 120),
            ]),
            InputEvent::Text { text } => {
                let mut v = vec![];
                for u in text.chars().take(500).collect::<String>().encode_utf16() {
                    v.push(key(VIRTUAL_KEY(0), u, KEYEVENTF_UNICODE));
                    v.push(key(VIRTUAL_KEY(0), u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
                }
                send(&v)
            }
            InputEvent::Key { key: k } => {
                let vk = vk_for(k).ok_or_else(|| format!("unknown key '{k}'"))?;
                send(&[
                    key(vk, 0, KEYBD_EVENT_FLAGS(0)),
                    key(vk, 0, KEYEVENTF_KEYUP),
                ])
            }
        }
    }
}
