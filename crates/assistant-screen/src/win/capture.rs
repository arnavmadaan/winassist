//! Window pixels: `PrintWindow(PW_RENDERFULLCONTENT)`, falling back to a
//! `BitBlt` of the window's area of the screen.

use super::foreground::{hwnd, rect_of};
use crate::marks::looks_blank;
use assistant_core::screen::{RawCapture, Rect, ScreenError, ScreenResult};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};

const PW_RENDERFULLCONTENT: u32 = 2;

pub fn capture(h: u64) -> ScreenResult<RawCapture> {
    let h = hwnd(h);
    let rect = rect_of(h);
    if rect.is_empty() {
        return Err(ScreenError::Failed(
            "the window is minimized or has no size".into(),
        ));
    }
    // PrintWindow renders the full window including the invisible border, so
    // capture the GetWindowRect area and crop to the visible frame.
    let mut wr = windows::Win32::Foundation::RECT::default();
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowRect(h, &mut wr) };
    let full = Rect::new(wr.left, wr.top, wr.right - wr.left, wr.bottom - wr.top);
    if let Ok(px) = grab(full, Some(h))
        && !looks_blank(&px)
    {
        return Ok(crop(px, full, rect));
    }
    // Fallback: copy from the screen (the window must be visible and on top).
    let px = grab(rect, None)?;
    Ok(RawCapture {
        width: rect.w as u32,
        height: rect.h as u32,
        rgba: px,
        window_rect: rect,
    })
}

/// RGBA pixels of `area`, from `PrintWindow(h)` or from the screen.
fn grab(area: Rect, h: Option<HWND>) -> ScreenResult<Vec<u8>> {
    let (w, ht) = (area.w, area.h);
    unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, ht);
        let old = SelectObject(mem, bmp.into());
        let ok = match h {
            Some(h) => PrintWindow(h, mem, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)).as_bool(),
            None => BitBlt(
                mem,
                0,
                0,
                w,
                ht,
                Some(screen),
                area.x,
                area.y,
                SRCCOPY | CAPTUREBLT,
            )
            .is_ok(),
        };
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -ht, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; (w * ht * 4) as usize];
        let lines = GetDIBits(
            mem,
            bmp,
            0,
            ht as u32,
            Some(buf.as_mut_ptr() as *mut _),
            &mut bi,
            DIB_RGB_COLORS,
        );
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        if !ok || lines == 0 {
            return Err(ScreenError::Failed("could not capture the window".into()));
        }
        // BGRA → RGBA, opaque.
        for p in buf.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            p[3] = 255;
        }
        Ok(buf)
    }
}

fn crop(px: Vec<u8>, full: Rect, visible: Rect) -> RawCapture {
    let v = visible.intersect(&full);
    if v == full || v.is_empty() {
        return RawCapture {
            width: full.w as u32,
            height: full.h as u32,
            rgba: px,
            window_rect: full,
        };
    }
    let (ox, oy) = ((v.x - full.x) as usize, (v.y - full.y) as usize);
    let mut out = Vec::with_capacity((v.w * v.h * 4) as usize);
    for row in 0..v.h as usize {
        let start = ((oy + row) * full.w as usize + ox) * 4;
        out.extend_from_slice(&px[start..start + v.w as usize * 4]);
    }
    RawCapture {
        width: v.w as u32,
        height: v.h as u32,
        rgba: out,
        window_rect: v,
    }
}
