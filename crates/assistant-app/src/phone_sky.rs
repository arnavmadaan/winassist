//! The Sky panel on a paired phone: read the app in front on the PC and its
//! selected text, run a quick action on it, put the result back, switch apps.
//! The desktop overlay does the same things with its own state (`worker.rs`).

use crate::worker::{UiSink, Worker, provider};
use assistant_core::llm::Reasoning;
use assistant_core::screen::{
    CaptureOpts, ReplaceTarget, ScreenBackend, ScreenSession, Selection, TargetWindow,
};
use assistant_remote::protocol::{PcMsg, SkyAction, WindowEntry, clip};
use assistant_screen::quick::{self, QuickAction};
use std::sync::{Arc, Mutex};

pub enum Request {
    Context,
    Quick(SkyAction),
    Replace(String),
    Undo,
    /// Bring this window to the front, then read it.
    Focus(u64),
}

/// What was read last. Replacing uses this, not whatever is in front later.
#[derive(Clone)]
struct Seen {
    window: TargetWindow,
    selection: Option<Selection>,
}

#[derive(Default)]
struct State {
    seen: Option<Seen>,
    replaced: Option<TargetWindow>,
}

#[derive(Default)]
pub struct PhoneSky(Arc<Mutex<State>>);

/// Longest selection preview sent to the phone (bytes).
const PREVIEW: usize = 1500;

fn quick_action(a: SkyAction) -> QuickAction {
    match a {
        SkyAction::Rewrite => QuickAction::Rewrite,
        SkyAction::Shorter => QuickAction::Shorter,
        SkyAction::FixGrammar => QuickAction::FixGrammar,
        SkyAction::Formal => QuickAction::Formal,
        SkyAction::Casual => QuickAction::Casual,
        SkyAction::Explain => QuickAction::Explain,
        SkyAction::Translate { to } => QuickAction::Translate(to.chars().take(40).collect()),
        SkyAction::Custom { prompt } => QuickAction::Custom(prompt.chars().take(2000).collect()),
    }
}

fn note(sink: &UiSink, ok: bool, text: impl Into<String>) {
    sink.hub.publish(PcMsg::SkyNote {
        ok,
        text: text.into(),
    });
}

impl PhoneSky {
    /// Handle one request. Slow work runs in its own task; the answer goes to
    /// the phones through the hub.
    pub fn handle(&self, w: &Worker, req: Request) {
        let sink = w.sink.clone();
        if !w.cfg.remote.allow_control {
            return note(
                &sink,
                false,
                "Turn on \"Allow paired phones to control this PC\" in WinAssist Settings > Phone on the PC first.",
            );
        }
        let Some(screen) = w.screen.clone() else {
            return note(&sink, false, "Screen reading is only available on Windows.");
        };
        let state = self.0.clone();
        let rules = w.session(None); // blocked apps
        let clipboard_fallback = w.cfg.overlay.clipboard_fallback;
        match req {
            Request::Context | Request::Focus(_) => {
                tokio::spawn(async move {
                    if let Request::Focus(hwnd) = req
                        && let Err(e) = focus(screen.as_ref(), &rules, hwnd).await
                    {
                        note(&sink, false, e);
                    }
                    let (seen, msg) = read(screen.as_ref(), &rules, clipboard_fallback).await;
                    state.lock().unwrap().seen = seen;
                    sink.hub.publish(msg);
                });
            }
            Request::Quick(action) => {
                let seen = state.lock().unwrap().seen.clone();
                let Some((window, sel)) = seen.and_then(|s| Some((s.window, s.selection?))) else {
                    return note(&sink, false, "Select some text on the PC, then refresh.");
                };
                let p = provider(&w.cfg, Reasoning::Off);
                tokio::spawn(async move {
                    let p = match p {
                        Ok(p) => p,
                        Err(e) => return note(&sink, false, e),
                    };
                    let action = quick_action(action);
                    match quick::run(p.as_ref(), &action, &sel.text, &window.process_name).await {
                        Ok(r) => sink.hub.publish(PcMsg::SkyResult {
                            label: action.label(),
                            text: r.text,
                            replace: r.replace && sel.editable,
                        }),
                        Err(e) => note(&sink, false, e.to_string()),
                    }
                });
            }
            Request::Replace(text) => {
                let Some(seen) = state.lock().unwrap().seen.clone() else {
                    return note(&sink, false, "Refresh first.");
                };
                let Some(sel) = seen.selection.filter(|s| s.editable) else {
                    return note(&sink, false, "There is no editable selection to replace.");
                };
                let text = quick::reapply_whitespace(&sel.text, &text);
                tokio::spawn(async move {
                    let target = ReplaceTarget {
                        window: seen.window.clone(),
                        selection: Some(sel),
                    };
                    match screen.replace_selection(&target, &text).await {
                        Ok(o) => {
                            {
                                let mut st = state.lock().unwrap();
                                st.replaced = Some(seen.window);
                                // The old selection is gone; replacing again
                                // would paste at the cursor.
                                if let Some(s) = st.seen.as_mut() {
                                    s.selection = None;
                                }
                            }
                            note(
                                &sink,
                                true,
                                o.note.unwrap_or_else(|| "Replaced on the PC.".into()),
                            )
                        }
                        Err(e) => note(&sink, false, format!("Couldn't replace the text: {e}")),
                    }
                });
            }
            Request::Undo => {
                let Some(win) = state.lock().unwrap().replaced.take() else {
                    return note(&sink, false, "Nothing to undo.");
                };
                tokio::spawn(async move {
                    match screen.undo(&win).await {
                        Ok(()) => note(&sink, true, "Undone on the PC."),
                        Err(e) => note(&sink, false, format!("Couldn't undo: {e}")),
                    }
                });
            }
        }
    }
}

async fn focus(screen: &dyn ScreenBackend, rules: &ScreenSession, hwnd: u64) -> Result<(), String> {
    let w = screen.window(hwnd).await.map_err(|e| e.to_string())?;
    if rules.is_blocked(&w) {
        return Err(format!("{} is on your blocked-apps list.", w.process_name));
    }
    screen.focus_window(hwnd).await.map_err(|e| e.to_string())
}

async fn read(
    screen: &dyn ScreenBackend,
    rules: &ScreenSession,
    clipboard_fallback: bool,
) -> (Option<Seen>, PcMsg) {
    let windows = screen
        .list_windows()
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|w| !w.elevated && !rules.is_blocked(w) && w.title != "Program Manager")
        .map(|w| WindowEntry {
            hwnd: w.hwnd,
            app: w.process_name,
            title: clip(&w.title, 120),
        })
        .collect();
    let answer =
        |window: &TargetWindow, sel: Option<&Selection>, note: Option<String>| PcMsg::SkyContext {
            app: window.process_name.clone(),
            title: clip(&window.title, 200),
            selection: sel.map(|s| clip(&s.text, PREVIEW)),
            editable: sel.is_some_and(|s| s.editable),
            note,
            windows,
        };
    let win = match screen.foreground().await {
        Ok(w) => w,
        Err(e) => {
            return (
                None,
                answer(&TargetWindow::default(), None, Some(e.to_string())),
            );
        }
    };
    if rules.is_blocked(&win) {
        // Not even the title leaves the PC.
        let shown = TargetWindow {
            process_name: win.process_name.clone(),
            ..Default::default()
        };
        let why = format!("{} is on your blocked-apps list.", win.process_name);
        return (None, answer(&shown, None, Some(why)));
    }
    let opts = CaptureOpts {
        clipboard_fallback,
        ..Default::default()
    };
    match screen.capture_context(win.hwnd, opts).await {
        Ok(b) => {
            let msg = answer(&b.window, b.selection.as_ref(), b.notes.first().cloned());
            let seen = Seen {
                window: b.window,
                selection: b.selection,
            };
            (Some(seen), msg)
        }
        Err(e) => (None, answer(&win, None, Some(e.to_string()))),
    }
}
