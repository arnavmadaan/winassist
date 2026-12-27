//! # assistant-screen
//!
//! WinAssist's screen awareness ("Sky", see `docs/features/sky.md`): a floating
//! overlay that knows which app you're in and what you selected, and can act
//! in that app.
//!
//! * Portable, unit-tested logic: [`outline`] (UI tree → compact text),
//!   [`refs`] (element refs `e12`), [`risk`] (click/typing risk classifier),
//!   [`redact`] (secrets and card numbers), [`marks`] (screenshot encoding and
//!   set-of-marks), [`keys`] (key chords), [`quick`] (quick actions),
//!   [`prompt`] (overlay prompt and `<screen>` context block), [`tools`] (the
//!   model-facing tools) and [`mock::MockBackend`].
//! * [`win`] (Windows only): the UI Automation backend. All UIA calls run on a
//!   dedicated COM thread with timeouts; clipboard, `SendInput`, `PrintWindow`
//!   and the highlight window are raw Win32.
//!
//! The [`ScreenBackend`] trait and the model types live in
//! `assistant_core::screen` so tools get the backend through `ToolContext`.

pub mod keys;
pub mod marks;
pub mod mock;
pub mod outline;
pub mod prompt;
pub mod quick;
pub mod redact;
pub mod refs;
pub mod risk;
pub mod tools;
#[cfg(windows)]
pub mod win;

pub use assistant_core::screen::*;
pub use tools::{SCREEN_TOOLS, is_screen_tool, register};

use std::sync::Arc;

/// The real backend for this platform, if there is one (Windows: UI Automation).
pub fn platform_backend(
    stop: Arc<std::sync::atomic::AtomicBool>,
) -> Option<Arc<dyn ScreenBackend>> {
    #[cfg(windows)]
    {
        match win::WinBackend::with_stop(stop) {
            Ok(b) => Some(Arc::new(b)),
            Err(e) => {
                tracing::error!("screen backend failed to start: {e}");
                None
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = stop;
        None
    }
}
