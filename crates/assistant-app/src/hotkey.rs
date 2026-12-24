//! Global hotkeys (Windows): summon the overlay (default Ctrl+Alt+W), stop
//! a running overlay task (default Ctrl+Alt+Esc) and talk (default Ctrl+Alt+V).
//!
//! `global-hotkey` registers with `RegisterHotKey` on the thread that runs the
//! winit event loop, so this must be created on the UI thread. The event
//! handler runs inside WM_HOTKEY dispatch, i.e. *before* our overlay exists, so
//! that is where we read the foreground window (the target).

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::str::FromStr;
use std::sync::mpsc;

#[derive(Debug, Clone, Copy)]
pub enum Hit {
    /// Summon pressed; the foreground window at that moment and when.
    Summon {
        hwnd: u64,
        at: std::time::Instant,
    },
    Stop,
    /// Talk pressed; same details as `Summon`.
    Voice {
        hwnd: u64,
        at: std::time::Instant,
    },
}

pub struct Hotkeys {
    mgr: GlobalHotKeyManager,
    summon: Option<HotKey>,
    stop: Option<HotKey>,
    voice: Option<HotKey>,
    pub rx: mpsc::Receiver<(u32, u64, std::time::Instant)>,
    /// Shown in Settings when registration failed.
    pub error: Option<String>,
}

/// Parse our config format ("Ctrl+Alt+W") for global-hotkey.
pub fn parse(s: &str) -> Result<HotKey, String> {
    HotKey::from_str(&s.replace(' ', "")).map_err(|e| format!("'{s}': {e}"))
}

fn taken(combo: &str, e: global_hotkey::Error) -> String {
    tracing::warn!("registering {combo}: {e}");
    format!("{combo} doesn't work: another app already uses it.")
}

impl Hotkeys {
    /// Does the shortcut for the pop-up work?
    pub fn summons(&self) -> bool {
        self.summon.is_some()
    }

    /// `voice` may be empty (no talk hotkey).
    pub fn new(
        ctx: eframe::egui::Context,
        summon: &str,
        stop: &str,
        voice: &str,
    ) -> Result<Self, String> {
        let mgr = GlobalHotKeyManager::new().map_err(|e| e.to_string())?;
        let (tx, rx) = mpsc::channel();
        GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
            if e.state() == HotKeyState::Pressed {
                let fg = assistant_screen::win::foreground::foreground_hwnd();
                let _ = tx.send((
                    e.id(),
                    assistant_screen::win::foreground::raw(fg),
                    std::time::Instant::now(),
                ));
                ctx.request_repaint();
            }
        }));
        let mut h = Self {
            mgr,
            summon: None,
            stop: None,
            voice: None,
            rx,
            error: None,
        };
        h.set(summon, stop, voice);
        Ok(h)
    }

    /// (Re-)register the hotkeys. Errors (e.g. another app owns the combo)
    /// are kept in `error`.
    pub fn set(&mut self, summon: &str, stop: &str, voice: &str) {
        for k in [self.summon.take(), self.stop.take(), self.voice.take()]
            .into_iter()
            .flatten()
        {
            let _ = self.mgr.unregister(k);
        }
        let mut errors = vec![];
        match parse(summon) {
            Ok(k) => match self.mgr.register(k) {
                Ok(()) => self.summon = Some(k),
                Err(e) => errors.push(taken(summon, e)),
            },
            Err(e) => errors.push(e),
        }
        match parse(stop) {
            Ok(k) => match self.mgr.register(k) {
                Ok(()) => self.stop = Some(k),
                Err(e) => errors.push(taken(stop, e)),
            },
            Err(e) => errors.push(e),
        }
        if !voice.trim().is_empty() {
            match parse(voice) {
                Ok(k) => match self.mgr.register(k) {
                    Ok(()) => self.voice = Some(k),
                    Err(e) => errors.push(taken(voice, e)),
                },
                Err(e) => errors.push(e),
            }
        }
        // Nothing else tells people why a shortcut does nothing.
        self.error = (!errors.is_empty()).then(|| errors.join(" "));
        if let Some(e) = &self.error {
            tracing::warn!("hotkeys: {e}");
        }
    }

    pub fn poll(&self) -> Vec<Hit> {
        let mut out = vec![];
        while let Ok((id, hwnd, at)) = self.rx.try_recv() {
            if self.summon.is_some_and(|k| k.id() == id) {
                out.push(Hit::Summon { hwnd, at });
            } else if self.stop.is_some_and(|k| k.id() == id) {
                out.push(Hit::Stop);
            } else if self.voice.is_some_and(|k| k.id() == id) {
                out.push(Hit::Voice { hwnd, at });
            }
        }
        out
    }
}
