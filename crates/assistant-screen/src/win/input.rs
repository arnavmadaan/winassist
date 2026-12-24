//! Synthetic keyboard and mouse input (`SendInput`).

use crate::keys::{Key, KeyCombo};
use assistant_core::screen::{HoldKey, MouseButton, ScreenError, ScreenResult};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

fn send(inputs: &[INPUT]) -> ScreenResult<()> {
    if inputs.is_empty() {
        return Ok(());
    }
    let n = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    if n as usize != inputs.len() {
        return Err(ScreenError::Failed(
            "Windows blocked the synthetic input (the target may be elevated or the desktop locked)".into(),
        ));
    }
    Ok(())
}

fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    if is_extended(vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn is_extended(vk: VIRTUAL_KEY) -> bool {
    matches!(
        vk,
        VK_INSERT
            | VK_DELETE
            | VK_HOME
            | VK_END
            | VK_PRIOR
            | VK_NEXT
            | VK_LEFT
            | VK_RIGHT
            | VK_UP
            | VK_DOWN
            | VK_RCONTROL
            | VK_RMENU
    )
}

fn unicode(unit: u16, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: unit,
                dwFlags: if up {
                    KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
                } else {
                    KEYEVENTF_UNICODE
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn vk_of(k: Key) -> VIRTUAL_KEY {
    match k {
        Key::Char(c) if c.is_ascii_alphanumeric() => VIRTUAL_KEY(c.to_ascii_uppercase() as u16),
        Key::Char(c) => match c {
            ',' => VK_OEM_COMMA,
            '.' => VK_OEM_PERIOD,
            '-' => VK_OEM_MINUS,
            '=' => VK_OEM_PLUS,
            ';' => VK_OEM_1,
            '/' => VK_OEM_2,
            '`' => VK_OEM_3,
            '[' => VK_OEM_4,
            '\\' => VK_OEM_5,
            ']' => VK_OEM_6,
            '\'' => VK_OEM_7,
            _ => VK_SPACE,
        },
        Key::F(n) => VIRTUAL_KEY(VK_F1.0 + (n as u16 - 1)),
        Key::Enter => VK_RETURN,
        Key::Tab => VK_TAB,
        Key::Escape => VK_ESCAPE,
        Key::Space => VK_SPACE,
        Key::Backspace => VK_BACK,
        Key::Delete => VK_DELETE,
        Key::Insert => VK_INSERT,
        Key::Home => VK_HOME,
        Key::End => VK_END,
        Key::PageUp => VK_PRIOR,
        Key::PageDown => VK_NEXT,
        Key::Up => VK_UP,
        Key::Down => VK_DOWN,
        Key::Left => VK_LEFT,
        Key::Right => VK_RIGHT,
    }
}

/// Press and release a chord.
pub fn chord(c: &KeyCombo) -> ScreenResult<()> {
    let mut mods = vec![];
    if c.mods.ctrl {
        mods.push(VK_CONTROL);
    }
    if c.mods.alt {
        mods.push(VK_MENU);
    }
    if c.mods.shift {
        mods.push(VK_SHIFT);
    }
    if c.mods.win {
        mods.push(VK_LWIN);
    }
    let vk = vk_of(c.key);
    let mut seq: Vec<INPUT> = mods.iter().map(|m| key(*m, false)).collect();
    seq.push(key(vk, false));
    seq.push(key(vk, true));
    seq.extend(mods.iter().rev().map(|m| key(*m, true)));
    send(&seq)
}

/// Ctrl+<letter> shortcut (copy, paste, undo, select all).
pub fn ctrl(letter: char) -> ScreenResult<()> {
    chord(&KeyCombo {
        mods: crate::keys::Mods {
            ctrl: true,
            ..Default::default()
        },
        key: Key::Char(letter),
    })
}

/// The user may still be holding Ctrl+Alt from the hotkey. Wait up to
/// `max` for them to let go, then send key-ups for anything still down.
pub fn release_modifiers(max: Duration) {
    let mods = [
        VK_CONTROL,
        VK_LCONTROL,
        VK_RCONTROL,
        VK_MENU,
        VK_LMENU,
        VK_RMENU,
        VK_SHIFT,
        VK_LSHIFT,
        VK_RSHIFT,
        VK_LWIN,
        VK_RWIN,
    ];
    let held = || {
        mods.iter()
            .filter(|m| unsafe { GetAsyncKeyState(m.0 as i32) } as u16 & 0x8000 != 0)
            .copied()
            .collect::<Vec<_>>()
    };
    let start = Instant::now();
    while !held().is_empty() && start.elapsed() < max {
        std::thread::sleep(Duration::from_millis(15));
    }
    let still: Vec<INPUT> = held().into_iter().map(|m| key(m, true)).collect();
    if !still.is_empty() {
        let _ = send(&still);
    }
}

/// Type text as Unicode key events, checking `stop` between characters.
pub fn type_text(text: &str, stop: Option<&AtomicBool>) -> ScreenResult<()> {
    for ch in text.chars() {
        if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
            return Err(ScreenError::Stopped);
        }
        if ch == '\n' {
            send(&[key(VK_RETURN, false), key(VK_RETURN, true)])?;
        } else if ch == '\r' {
            continue;
        } else {
            let mut buf = [0u16; 2];
            let units = ch.encode_utf16(&mut buf);
            let mut seq = vec![];
            for u in units.iter() {
                seq.push(unicode(*u, false));
            }
            for u in units.iter() {
                seq.push(unicode(*u, true));
            }
            send(&seq)?;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

/// Absolute coordinates on the virtual desktop, normalized to 0..65535.
fn abs(x: i32, y: i32) -> (i32, i32) {
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);
        (
            (((x - vx) as i64 * 65535) / (vw - 1).max(1) as i64) as i32,
            (((y - vy) as i64 * 65535) / (vh - 1).max(1) as i64) as i32,
        )
    }
}

fn mouse(flags: MOUSE_EVENT_FLAGS, x: i32, y: i32, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: x,
                dy: y,
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn at(x: i32, y: i32) -> INPUT {
    let (ax, ay) = abs(x, y);
    let flags = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
    mouse(flags, ax, ay, 0)
}

fn button_flags(button: MouseButton) -> (MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS) {
    match button {
        MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
    }
}

/// Run `f` with keys held down, and always let go of them.
pub fn holding(keys: &[HoldKey], f: impl FnOnce() -> ScreenResult<()>) -> ScreenResult<()> {
    let vk = |k: &HoldKey| match k {
        HoldKey::Ctrl => VK_CONTROL,
        HoldKey::Shift => VK_SHIFT,
        HoldKey::Alt => VK_MENU,
    };
    let down: Vec<INPUT> = keys.iter().map(|k| key(vk(k), false)).collect();
    let up: Vec<INPUT> = keys.iter().rev().map(|k| key(vk(k), true)).collect();
    let done = send(&down).and_then(|()| f());
    send(&up).and(done)
}

/// Move the pointer without pressing.
pub fn hover(x: i32, y: i32) -> ScreenResult<()> {
    send(&[at(x, y)])
}

pub fn click(x: i32, y: i32, button: MouseButton, double: bool) -> ScreenResult<()> {
    let (down, up) = button_flags(button);
    send(&[at(x, y)])?;
    std::thread::sleep(Duration::from_millis(30));
    let times = if double { 2 } else { 1 };
    for _ in 0..times {
        send(&[mouse(down, 0, 0, 0), mouse(up, 0, 0, 0)])?;
        std::thread::sleep(Duration::from_millis(40));
    }
    Ok(())
}

/// Press at one point, move to another in steps and release.
pub fn drag(from: (i32, i32), to: (i32, i32)) -> ScreenResult<()> {
    drag_path(&[from, to], MouseButton::Left, None)
}

/// Press at the first point, move through the others and release at the last.
/// The steps are spaced out because apps ignore a drag that happens within one
/// frame, and drawing apps join far-apart points with straight lines.
pub fn drag_path(
    points: &[(i32, i32)],
    button: MouseButton,
    stop: Option<&AtomicBool>,
) -> ScreenResult<()> {
    let (down, up) = button_flags(button);
    let Some(&start) = points.first() else {
        return Ok(());
    };
    send(&[at(start.0, start.1)])?;
    std::thread::sleep(Duration::from_millis(40));
    send(&[mouse(down, 0, 0, 0)])?;
    std::thread::sleep(Duration::from_millis(30));
    let straight = points.len() == 2;
    let moved = points.windows(2).try_for_each(|p| {
        let (a, b) = (p[0], p[1]);
        let far = (b.0 - a.0).abs().max((b.1 - a.1).abs());
        let steps = if straight {
            16
        } else {
            (far / 12).clamp(1, 16)
        };
        (1..=steps).try_for_each(|i| {
            if stop.is_some_and(|s| s.load(Ordering::SeqCst)) {
                return Err(ScreenError::Stopped);
            }
            std::thread::sleep(Duration::from_millis(12));
            send(&[at(
                a.0 + (b.0 - a.0) * i / steps,
                a.1 + (b.1 - a.1) * i / steps,
            )])
        })
    });
    std::thread::sleep(Duration::from_millis(40));
    // Always let go of the button, even if a move failed.
    send(&[mouse(up, 0, 0, 0)]).and(moved)
}

/// Tap the Windows key (opens Start).
pub fn win_key() -> ScreenResult<()> {
    send(&[key(VK_LWIN, false), key(VK_LWIN, true)])
}

/// Mouse wheel at a point; positive `notches` scroll down.
pub fn wheel(x: i32, y: i32, notches: i32) -> ScreenResult<()> {
    send(&[at(x, y), mouse(MOUSEEVENTF_WHEEL, 0, 0, -notches * 120)])
}
