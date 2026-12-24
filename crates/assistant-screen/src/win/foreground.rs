//! Window and process information: foreground window, title, rect, process
//! name, elevation, app kind, UWP frame resolution, window list, focus.

use assistant_core::screen::{AppKind, Rect, ScreenError, ScreenResult, TargetWindow};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, OpenProcess,
    OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PWSTR};

pub fn hwnd(h: u64) -> HWND {
    HWND(h as usize as *mut core::ffi::c_void)
}

pub fn raw(h: HWND) -> u64 {
    h.0 as usize as u64
}

pub fn own_pid() -> u32 {
    unsafe { GetCurrentProcessId() }
}

pub fn pid_of(h: HWND) -> (u32, u32) {
    let mut pid = 0u32;
    let tid = unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    (pid, tid)
}

fn text_of(h: HWND) -> String {
    let mut buf = [0u16; 512];
    let n = unsafe { GetWindowTextW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn class_of(h: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetClassNameW(h, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// Window rect without the invisible resize borders (DWM extended frame bounds).
pub fn rect_of(h: HWND) -> Rect {
    let mut r = RECT::default();
    let ok = unsafe {
        DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut RECT as *mut _,
            std::mem::size_of::<RECT>() as u32,
        )
    }
    .is_ok();
    if !ok {
        let _ = unsafe { GetWindowRect(h, &mut r) };
    }
    Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
}

fn exe_path(pid: u32) -> Option<String> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let r =
            QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(p);
        r.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

fn token_elevated(process: HANDLE) -> Option<bool> {
    unsafe {
        let mut tok = HANDLE::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut tok).ok()?;
        let mut e = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let r = GetTokenInformation(
            tok,
            TokenElevation,
            Some(&mut e as *mut TOKEN_ELEVATION as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        let _ = CloseHandle(tok);
        r.ok()?;
        Some(e.TokenIsElevated != 0)
    }
}

/// Is WinAssist itself elevated? (Then elevated targets are fine.)
pub fn self_elevated() -> bool {
    token_elevated(unsafe { GetCurrentProcess() }).unwrap_or(false)
}

/// Does `pid` run elevated while we don't? If we can't even open it, assume yes.
fn elevated_vs_us(pid: u32) -> bool {
    if self_elevated() {
        return false;
    }
    unsafe {
        match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(p) => {
                let e = token_elevated(p).unwrap_or(true);
                let _ = CloseHandle(p);
                e
            }
            Err(_) => true,
        }
    }
}

const BROWSERS: &[&str] = &[
    "msedge.exe",
    "chrome.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "vivaldi.exe",
    "arc.exe",
    "iexplore.exe",
    "zen.exe",
    "librewolf.exe",
    "chromium.exe",
];
const OFFICE: &[&str] = &[
    "winword.exe",
    "excel.exe",
    "powerpnt.exe",
    "outlook.exe",
    "onenote.exe",
    "msaccess.exe",
    "mspub.exe",
    "visio.exe",
    "olk.exe",
];
const ELECTRON: &[&str] = &[
    "code.exe",
    "slack.exe",
    "discord.exe",
    "teams.exe",
    "ms-teams.exe",
    "notion.exe",
    "obsidian.exe",
    "spotify.exe",
    "whatsapp.exe",
    "figma.exe",
    "postman.exe",
    "cursor.exe",
];

pub fn app_kind(exe: &str, class: &str) -> AppKind {
    let e = exe.to_ascii_lowercase();
    if BROWSERS.contains(&e.as_str()) {
        AppKind::Browser { url: None }
    } else if OFFICE.contains(&e.as_str()) {
        AppKind::Office
    } else if ELECTRON.contains(&e.as_str()) || class == "Chrome_WidgetWin_1" {
        AppKind::Electron
    } else if e == "applicationframehost.exe"
        || class == "ApplicationFrameWindow"
        || class == "Windows.UI.Core.CoreWindow"
    {
        AppKind::Uwp
    } else if e.is_empty() {
        AppKind::Unknown
    } else {
        AppKind::Win32
    }
}

/// UWP apps are hosted in ApplicationFrameHost.exe; the real process owns a
/// child `Windows.UI.Core.CoreWindow`.
fn uwp_child(h: HWND) -> Option<HWND> {
    struct Found {
        host_pid: u32,
        hit: Option<HWND>,
    }
    unsafe extern "system" fn cb(child: HWND, l: LPARAM) -> BOOL {
        let f = unsafe { &mut *(l.0 as *mut Found) };
        let (pid, _) = pid_of(child);
        if pid != f.host_pid && class_of(child) == "Windows.UI.Core.CoreWindow" {
            f.hit = Some(child);
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut f = Found {
        host_pid: pid_of(h).0,
        hit: None,
    };
    unsafe {
        let _ = EnumChildWindows(Some(h), Some(cb), LPARAM(&mut f as *mut Found as isize));
    }
    f.hit
}

/// Full info about a top-level window.
pub fn window_info(h: HWND) -> ScreenResult<TargetWindow> {
    if h.0.is_null() || !unsafe { IsWindow(Some(h)) }.as_bool() {
        return Err(ScreenError::Failed("that window no longer exists".into()));
    }
    let (mut pid, _) = pid_of(h);
    let class = class_of(h);
    let mut exe = exe_path(pid);
    let mut name = exe
        .as_deref()
        .and_then(|p| p.rsplit(['\\', '/']).next())
        .unwrap_or_default()
        .to_string();
    if name.eq_ignore_ascii_case("ApplicationFrameHost.exe")
        && let Some(c) = uwp_child(h)
    {
        pid = pid_of(c).0;
        exe = exe_path(pid);
        name = exe
            .as_deref()
            .and_then(|p| p.rsplit(['\\', '/']).next())
            .unwrap_or_default()
            .to_string();
    }
    let kind = app_kind(&name, &class);
    let kind = if name.eq_ignore_ascii_case("SystemSettings.exe") {
        AppKind::Uwp
    } else {
        kind
    };
    Ok(TargetWindow {
        hwnd: raw(h),
        pid,
        process_name: name,
        exe_path: exe,
        title: text_of(h),
        rect: rect_of(h),
        elevated: elevated_vs_us(pid),
        app_kind: kind,
    })
}

/// The foreground window's top-level owner.
pub fn foreground_hwnd() -> HWND {
    let h = unsafe { GetForegroundWindow() };
    if h.0.is_null() {
        return h;
    }
    let root = unsafe { GetAncestor(h, GA_ROOTOWNER) };
    if root.0.is_null() { h } else { root }
}

pub fn is_own(h: HWND) -> bool {
    pid_of(h).0 == own_pid()
}

fn is_cloaked(h: HWND) -> bool {
    let mut cloaked = 0u32;
    unsafe {
        DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4).is_ok()
            && cloaked != 0
    }
}

/// Visible, uncloaked, titled top-level windows of other processes, front to back.
pub fn list_windows() -> Vec<HWND> {
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> BOOL {
        let v = unsafe { &mut *(l.0 as *mut Vec<HWND>) };
        unsafe {
            let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
            if IsWindowVisible(h).as_bool()
                && GetWindow(h, GW_OWNER)
                    .map(|o| o.0.is_null())
                    .unwrap_or(true)
                && ex & WS_EX_TOOLWINDOW.0 == 0
                && !is_cloaked(h)
                && !is_own(h)
                && GetWindowTextLengthW(h) > 0
            {
                v.push(h);
            }
        }
        BOOL(1)
    }
    let mut v: Vec<HWND> = vec![];
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut v as *mut Vec<HWND> as isize));
    }
    v
}

/// The frontmost app window that isn't ours, minimized or the desktop itself.
pub fn next_app_window() -> Option<HWND> {
    list_windows()
        .into_iter()
        .find(|h| !unsafe { IsIconic(*h) }.as_bool() && class_of(*h) != "Progman")
}

/// Bring `h` to the front. Uses the AttachThreadInput trick when the plain call
/// is refused (we usually have foreground rights right after the hotkey).
pub fn focus(h: HWND) -> ScreenResult<()> {
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        if SetForegroundWindow(h).as_bool() && foreground_hwnd() == h {
            return Ok(());
        }
        let fg = GetForegroundWindow();
        let (_, fg_tid) = pid_of(fg);
        let me = GetCurrentThreadId();
        let attached = fg_tid != 0 && fg_tid != me && AttachThreadInput(me, fg_tid, true).as_bool();
        let _ = BringWindowToTop(h);
        let _ = SetForegroundWindow(h);
        let _ = SetFocus(Some(h));
        if attached {
            let _ = AttachThreadInput(me, fg_tid, false);
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(60));
    let now = foreground_hwnd();
    if now == h || pid_of(now).0 == pid_of(h).0 {
        Ok(())
    } else {
        Err(ScreenError::Failed(
            "Windows refused to bring the window to the front; click it once and try again".into(),
        ))
    }
}

/// Before acting: the foreground window must belong to the target's process
/// (or be one of its dialogs).
pub fn verify_foreground(target: &TargetWindow) -> ScreenResult<()> {
    let fg = foreground_hwnd();
    let (pid, _) = pid_of(fg);
    if raw(fg) == target.hwnd || pid == target.pid {
        return Ok(());
    }
    let name = window_info(fg)
        .map(|w| w.process_name)
        .unwrap_or_else(|_| "another app".into());
    Err(ScreenError::WrongWindow(name))
}

/// WinAssist's own always-on-top windows (the pop-up) lie over the app they are
/// about. While this guard lives, the mouse goes through them.
pub struct StepAside(Vec<(HWND, i32)>);

impl StepAside {
    pub fn start() -> Self {
        unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> BOOL {
            let v = unsafe { &mut *(l.0 as *mut Vec<(HWND, i32)>) };
            unsafe {
                let ex = GetWindowLongW(h, GWL_EXSTYLE);
                let bits = ex as u32;
                if is_own(h)
                    && IsWindowVisible(h).as_bool()
                    && bits & WS_EX_TOPMOST.0 != 0
                    && bits & WS_EX_TRANSPARENT.0 == 0
                {
                    v.push((h, ex));
                }
            }
            BOOL(1)
        }
        let mut v: Vec<(HWND, i32)> = vec![];
        unsafe {
            let _ = EnumWindows(Some(cb), LPARAM(&raw mut v as isize));
            for (h, ex) in &v {
                let through = (WS_EX_LAYERED | WS_EX_TRANSPARENT).0 as i32;
                SetWindowLongW(*h, GWL_EXSTYLE, ex | through);
                let _ = SetLayeredWindowAttributes(
                    *h,
                    windows::Win32::Foundation::COLORREF(0),
                    255,
                    LWA_ALPHA,
                );
            }
        }
        Self(v)
    }
}

impl Drop for StepAside {
    fn drop(&mut self) {
        for (h, ex) in &self.0 {
            unsafe { SetWindowLongW(*h, GWL_EXSTYLE, *ex) };
        }
    }
}

/// A click at this point must land in the target, not in a window lying over it.
pub fn verify_point(target: &TargetWindow, x: i32, y: i32) -> ScreenResult<()> {
    let hit = unsafe {
        let h = WindowFromPoint(windows::Win32::Foundation::POINT { x, y });
        GetAncestor(h, GA_ROOT)
    };
    let pid = pid_of(hit).0;
    if raw(hit) == target.hwnd || pid == target.pid || pid == pid_of(hwnd(target.hwnd)).0 {
        return Ok(());
    }
    let name = window_info(hit)
        .map(|w| w.process_name)
        .unwrap_or_else(|_| "something else".into());
    Err(ScreenError::Failed(format!(
        "a window of {name} covers that point; move or close it, or choose another point"
    )))
}

/// Caret rectangle of the foreground thread, in screen coordinates.
pub fn caret_rect(h: HWND) -> Option<Rect> {
    let (_, tid) = pid_of(h);
    let mut gi = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetGUIThreadInfo(tid, &mut gi).ok()?;
        if gi.hwndCaret.0.is_null() {
            return None;
        }
        let mut pts = [
            windows::Win32::Foundation::POINT {
                x: gi.rcCaret.left,
                y: gi.rcCaret.top,
            },
            windows::Win32::Foundation::POINT {
                x: gi.rcCaret.right,
                y: gi.rcCaret.bottom,
            },
        ];
        windows::Win32::Graphics::Gdi::MapWindowPoints(Some(gi.hwndCaret), None, &mut pts);
        Some(Rect::new(
            pts[0].x,
            pts[0].y,
            (pts[1].x - pts[0].x).max(1),
            (pts[1].y - pts[0].y).max(1),
        ))
    }
}

/// The work area (screen minus taskbar) of the monitor containing a point.
pub fn work_area_at(x: i32, y: i32) -> Rect {
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    };
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let m = MonitorFromPoint(
            windows::Win32::Foundation::POINT { x, y },
            MONITOR_DEFAULTTONEAREST,
        );
        let _ = GetMonitorInfoW(m, &mut mi);
    }
    let r = mi.rcWork;
    Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
}

pub fn cursor_pos() -> (i32, i32) {
    let mut p = windows::Win32::Foundation::POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

/// Selection of a classic Win32 Edit/RichEdit control that has keyboard focus
/// in `h`'s thread, read with `EM_GETSEL` + `WM_GETTEXT` (both marshalled
/// across processes by Windows). Used when UI Automation's TextPattern gives
/// nothing. Returns `(selected text, selection is the whole text)`.
pub fn edit_selection(h: HWND) -> Option<(String, bool)> {
    const EM_GETSEL: u32 = 0x00B0;
    let (_, tid) = pid_of(h);
    let mut gi = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetGUIThreadInfo(tid, &mut gi).ok()?;
        let f = gi.hwndFocus;
        if f.0.is_null() {
            return None;
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(f, &mut class);
        let class = String::from_utf16_lossy(&class[..n.max(0) as usize]).to_ascii_lowercase();
        if !(class.starts_with("edit") || class.contains("richedit")) {
            return None;
        }
        let send = |msg: u32, w: usize, l: isize| -> Option<usize> {
            let mut out = 0usize;
            let r = SendMessageTimeoutW(
                f,
                msg,
                windows::Win32::Foundation::WPARAM(w),
                LPARAM(l),
                SMTO_ABORTIFHUNG | SMTO_BLOCK,
                500,
                Some(&mut out),
            );
            (r.0 != 0).then_some(out)
        };
        let sel = send(EM_GETSEL, 0, 0)?;
        let (start, end) = ((sel & 0xFFFF), ((sel >> 16) & 0xFFFF));
        if end <= start {
            return None;
        }
        let len = send(WM_GETTEXTLENGTH, 0, 0)?;
        // Texts over 64k characters can't be addressed by the packed EM_GETSEL result.
        if len == 0 || len > 0xFFFF {
            return None;
        }
        let mut buf = vec![0u16; len + 1];
        let got = send(WM_GETTEXT, buf.len(), buf.as_mut_ptr() as isize)?;
        let all = &buf[..got.min(len)];
        let text = String::from_utf16_lossy(all.get(start..end.min(all.len()))?);
        let whole = start == 0 && end >= all.len();
        Some((text, whole))
    }
}
