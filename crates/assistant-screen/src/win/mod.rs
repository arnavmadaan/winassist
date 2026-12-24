//! The Windows backend: UI Automation on a dedicated thread, plus raw Win32
//! for windows, clipboard, input, capture and the highlight border.

mod awake;
mod capture;
pub mod clipboard;
pub mod foreground;
mod highlight;
pub mod input;
mod thread;
mod uia;

pub use awake::KeepAwake;

use crate::refs::RefTable;
use assistant_core::screen::*;
use async_trait::async_trait;
use foreground::{hwnd, window_info};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use thread::UiaThread;

const T_FAST: u64 = 2_000;
const T_SNAPSHOT: u64 = 4_000;
const T_ACT: u64 = 6_000;

pub struct WinBackend {
    uia: UiaThread,
    refs: Arc<Mutex<RefTable>>,
    /// Shared with the app's stop hotkey / Esc: checked between input events.
    stop: Arc<AtomicBool>,
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> ScreenResult<T> + Send + 'static,
) -> ScreenResult<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| ScreenError::Failed(format!("worker failed: {e}")))?
}

impl WinBackend {
    pub fn start() -> Result<Self, String> {
        Self::with_stop(Arc::new(AtomicBool::new(false)))
    }

    pub fn with_stop(stop: Arc<AtomicBool>) -> Result<Self, String> {
        log_dpi_awareness();
        let refs = Arc::new(Mutex::new(RefTable::new()));
        let uia = UiaThread::start(refs.clone(), foreground::own_pid())?;
        Ok(Self { uia, refs, stop })
    }

    pub fn stop_flag(&self) -> Arc<AtomicBool> {
        self.stop.clone()
    }

    async fn info(&self, h: u64) -> ScreenResult<TargetWindow> {
        blocking(move || window_info(hwnd(h))).await
    }

    async fn checked(&self, h: u64) -> ScreenResult<TargetWindow> {
        let w = self.info(h).await?;
        if w.elevated {
            return Err(ScreenError::Elevated);
        }
        Ok(w)
    }

    /// Bring the target forward and make sure it really is in front.
    async fn front(&self, w: &TargetWindow) -> ScreenResult<()> {
        let w = w.clone();
        blocking(move || {
            foreground::focus(hwnd(w.hwnd))?;
            foreground::verify_foreground(&w)
        })
        .await
    }

    /// Ctrl+C fallback when UIA can't see the selection: save the clipboard,
    /// copy, read, restore. The target must be in front (we run this before
    /// the overlay is shown).
    async fn clipboard_selection(
        &self,
        w: &TargetWindow,
        max: usize,
    ) -> ScreenResult<Option<String>> {
        let w = w.clone();
        blocking(move || {
            foreground::verify_foreground(&w)?;
            input::release_modifiers(Duration::from_millis(500));
            let saved = clipboard::save().ok();
            let before = clipboard::sequence();
            input::ctrl('C')?;
            let changed = clipboard::wait_change(before, Duration::from_millis(300));
            let text = if changed {
                clipboard::get_text().ok().flatten()
            } else {
                None
            };
            if changed && let Some(s) = &saved {
                let _ = clipboard::restore(s);
            }
            Ok(text
                .filter(|t| !t.trim().is_empty())
                .map(|t| t.chars().take(max + 1).collect()))
        })
        .await
    }
}

/// Log the process DPI awareness: UIA rects, PrintWindow pixels and SendInput
/// coordinates only agree in physical pixels when we're Per-Monitor (V2) aware.
fn log_dpi_awareness() {
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetAwarenessFromDpiAwarenessContext,
        GetThreadDpiAwarenessContext, SetProcessDpiAwarenessContext,
    };
    // Fails harmlessly if a manifest or winit already chose an awareness.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let a = unsafe { GetAwarenessFromDpiAwarenessContext(GetThreadDpiAwarenessContext()) };
    // 0 unaware, 1 system aware, 2 per-monitor aware.
    if a.0 == 2 {
        tracing::info!("DPI awareness: per-monitor");
    } else {
        tracing::warn!(
            awareness = a.0,
            "DPI awareness is not per-monitor; screen coordinates may be scaled"
        );
    }
}

#[async_trait]
impl ScreenBackend for WinBackend {
    fn name(&self) -> &str {
        "uia"
    }

    async fn foreground(&self) -> ScreenResult<TargetWindow> {
        blocking(|| {
            let h = foreground::foreground_hwnd();
            if !h.0.is_null() && !foreground::is_own(h) {
                return window_info(h);
            }
            // WinAssist itself (or nothing) is in front: use the app behind it.
            match foreground::next_app_window() {
                Some(h) => window_info(h),
                None => Err(ScreenError::Failed(
                    "no app window is open; open the app first".into(),
                )),
            }
        })
        .await
    }

    async fn window(&self, h: u64) -> ScreenResult<TargetWindow> {
        self.info(h).await
    }

    async fn list_windows(&self) -> ScreenResult<Vec<TargetWindow>> {
        blocking(|| {
            Ok(foreground::list_windows()
                .into_iter()
                .filter_map(|h| window_info(h).ok())
                .collect())
        })
        .await
    }

    async fn capture_context(&self, h: u64, opts: CaptureOpts) -> ScreenResult<ContextBundle> {
        let started = Instant::now();
        let w = self.info(h).await?;
        if w.elevated {
            let mut b = ContextBundle::new(w);
            b.notes
                .push("Admin window: WinAssist can't read or act in it.".into());
            return Ok(b);
        }
        let mut b = self.uia.call(T_FAST, move |st| st.context(w, opts)).await?;
        let focused_password = b.focused.as_ref().is_some_and(|f| f.is_password);
        if b.selection.is_none() && opts.selection && opts.clipboard_fallback && !focused_password {
            match self
                .clipboard_selection(&b.window, opts.max_selection_chars)
                .await
            {
                Ok(Some(text)) => {
                    let truncated = text.chars().count() > opts.max_selection_chars;
                    let editable = b.focused.as_ref().is_none_or(|f| {
                        !f.read_only
                            && matches!(
                                f.kind,
                                ControlKind::Edit
                                    | ControlKind::Document
                                    | ControlKind::Custom
                                    | ControlKind::Unknown
                                    | ControlKind::Pane
                            )
                    });
                    b.selection = Some(Selection {
                        text: text.chars().take(opts.max_selection_chars).collect(),
                        source: SelectionSource::Clipboard,
                        editable,
                        whole_value: false,
                        truncated,
                        caret_rect: b.focused.as_ref().map(|f| f.rect),
                    });
                }
                Ok(None) => {}
                Err(e) => tracing::debug!("clipboard fallback: {e}"),
            }
        }
        tracing::info!(
            ms = started.elapsed().as_millis() as u64,
            app = %b.window.process_name,
            selection = b.selection.as_ref().map(|s| crate::redact::fingerprint(&s.text)).unwrap_or_default(),
            "sky.capture"
        );
        Ok(b)
    }

    async fn snapshot(&self, h: u64, opts: SnapshotOpts) -> ScreenResult<Snapshot> {
        let started = Instant::now();
        let w = self.checked(h).await?;
        let s = self
            .uia
            .call(T_SNAPSHOT, move |st| st.snapshot(w, opts))
            .await?;
        tracing::info!(
            ms = started.elapsed().as_millis() as u64,
            nodes = s.node_count,
            "sky.snapshot"
        );
        Ok(s)
    }

    async fn find(&self, h: u64, q: FindQuery) -> ScreenResult<Vec<UiNode>> {
        let w = self.checked(h).await?;
        self.uia.call(T_SNAPSHOT, move |st| st.find(&w, q)).await
    }

    async fn read_text(&self, node: &NodeRef, max: usize) -> ScreenResult<String> {
        let r = node.clone();
        self.uia
            .call(T_SNAPSHOT, move |st| st.read_text(&r, max))
            .await
    }

    async fn act(&self, h: u64, node: &NodeRef, action: UiAction) -> ScreenResult<ActionOutcome> {
        if self.stop.load(Ordering::SeqCst) {
            return Err(ScreenError::Stopped);
        }
        let w = self.checked(h).await?;
        let r = node.clone();
        if let Ok(Some(rect)) = self.uia.call(T_FAST, move |st| Ok(st.rect_of(&r))).await {
            self.highlight(rect, 350).await;
        }
        let r = node.clone();
        let started = Instant::now();
        let out = self.uia.call(T_ACT, move |st| st.act(&w, &r, action)).await;
        tracing::info!(
            ms = started.elapsed().as_millis() as u64,
            ok = out.is_ok(),
            "sky.act"
        );
        out
    }

    async fn replace_selection(
        &self,
        target: &ReplaceTarget,
        text: &str,
    ) -> ScreenResult<ReplaceOutcome> {
        let w = target.window.clone();
        if w.elevated {
            return Err(ScreenError::Elevated);
        }
        self.front(&w).await?;
        let whole = target.selection.as_ref().is_some_and(|s| s.whole_value);
        let t = text.to_string();
        let mut method = "paste";
        if whole
            && self
                .uia
                .call(T_FAST, move |st| Ok(st.set_focused_value(&t)))
                .await
                .unwrap_or(false)
        {
            method = "set_value";
        } else {
            let t = text.to_string();
            let w2 = w.clone();
            blocking(move || {
                foreground::verify_foreground(&w2)?;
                uia::paste(&t)
            })
            .await?;
        }
        // Verify by re-reading the focused element.
        let probe: String = text.trim().chars().take(200).collect();
        let verified = self
            .uia
            .call(T_FAST, |st| Ok(st.focused_text(400_000)))
            .await
            .ok()
            .flatten()
            .is_some_and(|t| {
                probe.is_empty()
                    || t.replace("\r\n", "\n")
                        .contains(&probe.replace("\r\n", "\n"))
            });
        Ok(ReplaceOutcome {
            method: method.into(),
            verified,
            note: (!verified).then(|| "Couldn't confirm the change by reading the app back; it may still have worked. Check the app (Undo is available).".into()),
        })
    }

    async fn undo(&self, window: &TargetWindow) -> ScreenResult<()> {
        self.front(window).await?;
        blocking(|| {
            input::release_modifiers(Duration::from_millis(300));
            input::ctrl('Z')
        })
        .await
    }

    async fn copy_text(&self, text: &str) -> ScreenResult<()> {
        let t = text.to_string();
        blocking(move || clipboard::set_text(&t, false)).await
    }

    async fn capture(&self, h: u64) -> ScreenResult<RawCapture> {
        let started = Instant::now();
        self.checked(h).await?;
        let c = blocking(move || capture::capture(h)).await?;
        tracing::info!(
            ms = started.elapsed().as_millis() as u64,
            w = c.width,
            h = c.height,
            "sky.capture_pixels"
        );
        Ok(c)
    }

    async fn input(&self, h: u64, ev: InputEvent) -> ScreenResult<()> {
        if self.stop.load(Ordering::SeqCst) {
            return Err(ScreenError::Stopped);
        }
        let w = self.checked(h).await?;
        let points: Vec<(i32, i32)> = match &ev {
            InputEvent::Click { x, y, .. }
            | InputEvent::Move { x, y }
            | InputEvent::Scroll { x, y, .. } => vec![(*x, *y)],
            InputEvent::Drag { points, .. } => points.clone(),
            InputEvent::Type { .. } | InputEvent::Keys { .. } => vec![],
        };
        if points.iter().any(|(x, y)| !w.rect.contains(*x, *y)) {
            return Err(ScreenError::Failed(
                "that point is outside the target window".into(),
            ));
        }
        self.front(&w).await?;
        let stop = self.stop.clone();
        blocking(move || {
            foreground::verify_foreground(&w)?;
            input::release_modifiers(Duration::from_millis(300));
            let _aside = (!points.is_empty()).then(foreground::StepAside::start);
            if let Some((x, y)) = points.first() {
                foreground::verify_point(&w, *x, *y)?;
            }
            match ev {
                InputEvent::Click {
                    x,
                    y,
                    button,
                    double,
                    hold,
                } => input::holding(&hold, || input::click(x, y, button, double)),
                InputEvent::Move { x, y } => input::hover(x, y),
                InputEvent::Drag {
                    points,
                    button,
                    hold,
                } => input::holding(&hold, || input::drag_path(&points, button, Some(&stop))),
                InputEvent::Type { text } => input::type_text(&text, Some(&stop)),
                InputEvent::Keys { combo } => {
                    let c = crate::keys::KeyCombo::parse(&combo).map_err(ScreenError::Failed)?;
                    input::chord(&c)
                }
                InputEvent::Scroll { x, y, dy } => input::wheel(x, y, dy),
            }
        })
        .await
    }

    async fn element_at(&self, h: u64, x: i32, y: i32) -> ScreenResult<Option<UiNode>> {
        let w = self.checked(h).await?;
        self.front(&w).await?;
        self.uia
            .call(T_FAST, move |st| {
                let _aside = foreground::StepAside::start();
                Ok(st.element_at(x, y))
            })
            .await
    }

    async fn focus_window(&self, h: u64) -> ScreenResult<()> {
        let w = self.checked(h).await?;
        self.front(&w).await
    }

    async fn highlight(&self, rect: Rect, ms: u32) {
        let _ = blocking(move || {
            highlight::show(rect, ms);
            Ok(())
        })
        .await;
    }

    fn cached_node(&self, node: &NodeRef) -> Option<UiNode> {
        self.refs
            .lock()
            .unwrap()
            .resolve(node)
            .ok()
            .map(|e| e.node.clone())
    }
}
