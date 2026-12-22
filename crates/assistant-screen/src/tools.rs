//! The screen tools the model can call (plan §6). They are portable: all
//! platform work goes through `ctx.screen` (a [`ScreenBackend`]).
//!
//! * Read: `screen_context`, `screen_snapshot`, `screen_find`,
//!   `screen_read_text`, `screen_screenshot`, `window_list`.
//! * Act via UI Automation: `ui_click`, `ui_set_text`, `ui_toggle`,
//!   `ui_select`, `ui_scroll`, `ui_keys`, `window_focus`, `replace_selection`.
//! * Pixel fallback: `input_click_at`, `input_type`, `input_keys`,
//!   `input_scroll` (approved per action by default).

use crate::marks::{ShotOpts, encode};
use crate::outline::{self, OutlineOpts, clean};
use crate::redact::redact;
use crate::risk::{ActionKind, Verdict, classify};
use assistant_core::policy::Risk;
use assistant_core::screen::*;
use assistant_core::tools::{Assessment, ToolContext, ToolError, ToolRegistry, TypedTool};
use async_trait::async_trait;
use base64::Engine;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

/// Names of every screen tool (the app offers them only in overlay sessions
/// unless "Screen control in chat" is on).
pub const SCREEN_TOOLS: &[&str] = &[
    "screen_context",
    "screen_snapshot",
    "screen_find",
    "screen_read_text",
    "screen_screenshot",
    "window_list",
    "window_focus",
    "window_wait",
    "ui_click",
    "ui_set_text",
    "ui_toggle",
    "ui_select",
    "ui_scroll",
    "ui_keys",
    "replace_selection",
    "input_click_at",
    "input_type",
    "input_keys",
    "input_scroll",
];

pub fn is_screen_tool(name: &str) -> bool {
    SCREEN_TOOLS.contains(&name)
}

pub fn register(r: &mut ToolRegistry) {
    r.register(ScreenContext)
        .register(ScreenSnapshot)
        .register(ScreenFind)
        .register(ScreenReadText)
        .register(ScreenScreenshot)
        .register(WindowList)
        .register(WindowFocus)
        .register(WindowWait)
        .register(UiClick)
        .register(UiSetText)
        .register(UiToggle)
        .register(UiSelect)
        .register(UiScroll)
        .register(UiKeys)
        .register(ReplaceSelection)
        .register(InputClickAt)
        .register(InputType)
        .register(InputKeys)
        .register(InputScroll);
}

// ------------------------------------------------------------------ helpers

fn backend(ctx: &ToolContext) -> Result<&Arc<dyn ScreenBackend>, ToolError> {
    ctx.screen.as_ref().ok_or_else(|| {
        ToolError::Unsupported(
            "screen tools work in the WinAssist overlay (press the hotkey over an app), or from a paired phone that may control this PC".into(),
        )
    })
}

fn session(ctx: &ToolContext) -> Option<&Arc<ScreenSession>> {
    ctx.session.as_ref()
}

fn err(e: ScreenError) -> ToolError {
    match e {
        ScreenError::Unsupported => ToolError::Unsupported(e.to_string()),
        ScreenError::Elevated | ScreenError::Blocked(_) | ScreenError::Stopped => {
            ToolError::Denied(e.to_string())
        }
        other => ToolError::Failed(anyhow::anyhow!(other.to_string())),
    }
}

fn check_window(ctx: &ToolContext, w: TargetWindow) -> Result<TargetWindow, ToolError> {
    if w.elevated {
        return Err(err(ScreenError::Elevated));
    }
    if session(ctx).is_some_and(|s| s.is_blocked(&w)) {
        return Err(err(ScreenError::Blocked(w.process_name.clone())));
    }
    Ok(w)
}

/// The window actions go to: the session's target (the overlay's window, or
/// the one a chat/phone task read last), else the foreground window.
async fn target(ctx: &ToolContext) -> Result<TargetWindow, ToolError> {
    let b = backend(ctx)?;
    let w = match session(ctx).and_then(|s| s.target()) {
        Some(t) => t,
        None => b.foreground().await.map_err(err)?,
    };
    check_window(ctx, w)
}

/// The window reading tools look at. In a session that follows the foreground
/// this is whatever is in front now, and it becomes the target of the actions
/// that follow.
async fn read_target(ctx: &ToolContext) -> Result<TargetWindow, ToolError> {
    match session(ctx).filter(|s| s.follow_foreground) {
        Some(s) => {
            let w = backend(ctx)?.foreground().await.map_err(err)?;
            let w = check_window(ctx, w)?;
            s.set_target(w.clone());
            Ok(w)
        }
        None => target(ctx).await,
    }
}

fn target_label(ctx: &ToolContext) -> String {
    session(ctx)
        .and_then(|s| s.target())
        .map(|t| t.process_name)
        .unwrap_or_else(|| "the active window".into())
}

fn check_stop(ctx: &ToolContext) -> Result<(), ToolError> {
    if session(ctx).is_some_and(|s| s.stopped()) {
        return Err(err(ScreenError::Stopped));
    }
    Ok(())
}

fn image_json(shot: &Screenshot, detail: &str) -> Value {
    json!({
        "mime": "image/jpeg",
        "data_b64": base64::engine::general_purpose::STANDARD.encode(&shot.jpeg),
        "detail": detail,
    })
}

/// Classify an element action using the cached element (no live UIA call).
fn assess_element(
    ctx: &ToolContext,
    r: &str,
    action: ActionKind<'_>,
    verb: &str,
) -> Result<Assessment, ToolError> {
    let b = backend(ctx)?;
    let node = b.cached_node(&NodeRef(r.to_string())).ok_or_else(|| {
        ToolError::InvalidArgs(format!(
            "{r} is not in the latest snapshot. Call screen_snapshot or screen_find and use a fresh ref."
        ))
    })?;
    let window = session(ctx).and_then(|s| s.target()).unwrap_or_default();
    match classify(&action, Some(&node), None, &window) {
        Verdict::Refuse(why) => Err(ToolError::Denied(why)),
        Verdict::Allow { risk, reason } => Ok(Assessment {
            risk,
            summary: format!(
                "{verb} {} \"{}\" in {}{}",
                node.kind.label(),
                clean(&node.name, 80),
                target_label(ctx),
                if risk == Risk::Dangerous {
                    format!(" ({reason})")
                } else {
                    String::new()
                }
            ),
        }),
    }
}

async fn act(ctx: &ToolContext, r: &str, action: UiAction) -> Result<Value, ToolError> {
    check_stop(ctx)?;
    let w = target(ctx).await?;
    let out = backend(ctx)?
        .act(w.hwnd, &NodeRef(r.to_string()), action)
        .await
        .map_err(err)?;
    Ok(serde_json::to_value(out).unwrap_or_default())
}

// ------------------------------------------------------------------ read tools

#[derive(Deserialize, JsonSchema)]
pub struct NoArgs {}

pub struct ScreenContext;
#[async_trait]
impl TypedTool for ScreenContext {
    type Args = NoArgs;
    const NAME: &'static str = "screen_context";
    const DESCRIPTION: &'static str = "What the user is looking at: the target app and window title, browser URL, the selected text (if any) and the focused element. Cheap; call it first in the overlay when the request refers to 'this' or 'here'.";
    fn assess(&self, _: &NoArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        backend(ctx)?;
        Ok(Assessment {
            risk: Risk::Safe,
            summary: format!("Look at {}", target_label(ctx)),
        })
    }
    async fn run(&self, _: NoArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let w = read_target(ctx).await?;
        let b = backend(ctx)?
            .capture_context(
                w.hwnd,
                CaptureOpts {
                    clipboard_fallback: false,
                    ..Default::default()
                },
            )
            .await
            .map_err(err)?;
        let url = match &w.app_kind {
            AppKind::Browser { url } => url.clone(),
            _ => None,
        };
        // Prefer the selection captured at summon time (the user may have
        // clicked into the overlay since).
        let sel = session(ctx).and_then(|s| s.selection()).or(b.selection);
        Ok(json!({
            "app": w.process_name,
            "title": clean(&w.title, 200),
            "kind": w.app_kind.label(),
            "url": url.map(|u| clean(&u, 300)),
            "selection": sel.map(|s| json!({"text": redact(&s.text).text, "editable": s.editable, "truncated": s.truncated})),
            "focused": b.focused.map(|f| outline::line(&f)),
            "notes": b.notes,
        }))
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct SnapshotArgs {
    /// Max elements to read (default 600).
    pub max_nodes: Option<usize>,
}

pub struct ScreenSnapshot;
#[async_trait]
impl TypedTool for ScreenSnapshot {
    type Args = SnapshotArgs;
    const NAME: &'static str = "screen_snapshot";
    const DESCRIPTION: &'static str = "Read the target window's UI as a compact outline, one element per line, with refs like e12 that ui_* tools accept. Refs are only valid until the next snapshot. Use for 'summarize this window', to find buttons/fields to operate, or to check the result of an action.";
    fn assess(&self, _: &SnapshotArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        backend(ctx)?;
        Ok(Assessment {
            risk: Risk::Safe,
            summary: format!("Read the {} window", target_label(ctx)),
        })
    }
    async fn run(&self, a: SnapshotArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let w = read_target(ctx).await?;
        let opts = SnapshotOpts {
            max_nodes: a.max_nodes.unwrap_or(600).clamp(20, 2000),
            ..Default::default()
        };
        let s = backend(ctx)?.snapshot(w.hwnd, opts).await.map_err(err)?;
        let text = outline::render(&s, OutlineOpts::default());
        Ok(json!({
            "generation": s.generation,
            "node_count": s.node_count,
            "truncated": s.truncated,
            "outline": text,
            "__prunable": format!("[window snapshot #{} removed to save context; its refs are stale]", s.generation),
        }))
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct FindArgs {
    /// Text to look for in element names, values or automation ids (case-insensitive).
    pub text: Option<String>,
    /// Element role, e.g. button, edit, link, checkbox, combobox, listitem, tab, menuitem.
    pub role: Option<String>,
    /// Max results (default 20).
    pub limit: Option<usize>,
}

pub struct ScreenFind;
#[async_trait]
impl TypedTool for ScreenFind {
    type Args = FindArgs;
    const NAME: &'static str = "screen_find";
    const DESCRIPTION: &'static str = "Search the target window for elements by text and/or role. Faster and smaller than a full snapshot for big windows. Results have refs usable with ui_* tools.";
    fn assess(&self, a: &FindArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        backend(ctx)?;
        if a.text.is_none() && a.role.is_none() {
            return Err(ToolError::InvalidArgs("give text and/or role".into()));
        }
        if let Some(r) = &a.role
            && ControlKind::parse(r).is_none()
        {
            return Err(ToolError::InvalidArgs(format!("unknown role '{r}'")));
        }
        Ok(Assessment {
            risk: Risk::Safe,
            summary: format!(
                "Find {} {} in {}",
                a.role.as_deref().unwrap_or("elements"),
                a.text
                    .as_deref()
                    .map(|t| format!("\"{t}\""))
                    .unwrap_or_default(),
                target_label(ctx)
            ),
        })
    }
    async fn run(&self, a: FindArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let w = read_target(ctx).await?;
        let q = FindQuery {
            text: a.text,
            kind: a.role.as_deref().and_then(ControlKind::parse),
            limit: a.limit.unwrap_or(20).clamp(1, 100),
        };
        let hits = backend(ctx)?.find(w.hwnd, q).await.map_err(err)?;
        Ok(json!({"count": hits.len(), "results": outline::render_list(&hits)}))
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct ReadTextArgs {
    /// Element ref from the latest snapshot, e.g. "e12".
    #[serde(rename = "ref")]
    pub node: String,
    /// Max characters (default 20000).
    pub max_chars: Option<usize>,
}

pub struct ScreenReadText;
#[async_trait]
impl TypedTool for ScreenReadText {
    type Args = ReadTextArgs;
    const NAME: &'static str = "screen_read_text";
    const DESCRIPTION: &'static str = "Read the full text of one element (a document, message body, long text) that the outline shows cut short.";
    fn assess(&self, a: &ReadTextArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        let mut x = assess_element(ctx, &a.node, ActionKind::Focus, "Read")?;
        x.risk = Risk::Safe;
        Ok(x)
    }
    async fn run(&self, a: ReadTextArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let max = a.max_chars.unwrap_or(20_000).clamp(100, 100_000);
        let t = backend(ctx)?
            .read_text(&NodeRef(a.node), max)
            .await
            .map_err(err)?;
        let r = redact(&t);
        Ok(json!({"text": r.text, "chars": t.chars().count(), "redactions": r.count}))
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct ScreenshotArgs {
    /// Draw numbered boxes on interactable elements (label N = ref eN). Default true.
    pub marks: Option<bool>,
    /// "low" (cheaper, 512 px) or "auto". Default auto.
    pub detail: Option<String>,
}

pub struct ScreenScreenshot;
#[async_trait]
impl TypedTool for ScreenScreenshot {
    type Args = ScreenshotArgs;
    const NAME: &'static str = "screen_screenshot";
    const DESCRIPTION: &'static str = "Take a screenshot of the target window and look at it. Use only when the outline lacks what you need (images, canvas apps, layout). With marks, box N corresponds to ref eN. Pixel coordinates for input_click_at refer to this image.";
    fn assess(&self, _: &ScreenshotArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        backend(ctx)?;
        let s = session(ctx);
        if s.is_some_and(|s| s.screenshots_disabled) {
            return Err(ToolError::Denied(
                "screenshots are turned off in Settings".into(),
            ));
        }
        let allowed = s.is_none_or(|s| s.screenshot_allowed());
        Ok(Assessment {
            // Not an action, but sending pixels to the model needs consent once per session.
            risk: if allowed { Risk::Safe } else { Risk::Dangerous },
            summary: format!("Send a screenshot of {} to the model", target_label(ctx)),
        })
    }
    async fn run(&self, a: ScreenshotArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        if let Some(s) = session(ctx) {
            s.allow_screenshots();
        }
        let w = read_target(ctx).await?;
        let b = backend(ctx)?;
        let mut legend = vec![];
        let mut marks = vec![];
        if a.marks.unwrap_or(true)
            && let Ok(snap) = b.snapshot(w.hwnd, SnapshotOpts::default()).await
        {
            snap.root.walk(&mut |n, _| {
                if marks.len() < 80
                    && n.kind.is_interactive()
                    && !n.offscreen
                    && !n.rect.is_empty()
                    && let Some(r) = &n.node_ref
                {
                    marks.push((r.clone(), n.rect));
                    legend.push(outline::line(n));
                }
            });
        }
        let cap = b.capture(w.hwnd).await.map_err(err)?;
        let detail = if a.detail.as_deref() == Some("low") {
            "low"
        } else {
            "auto"
        };
        let opts = ShotOpts {
            max_side: if detail == "low" { 768 } else { 1280 },
            ..Default::default()
        };
        let shot = encode(&cap, &marks, opts).map_err(|e| ToolError::Failed(anyhow::anyhow!(e)))?;
        let img = image_json(&shot, detail);
        let (width, height) = (shot.width, shot.height);
        if let Some(s) = session(ctx) {
            s.set_last_screenshot(shot);
        }
        Ok(json!({
            "width": width,
            "height": height,
            "marks": legend,
            "note": "Box label N = ref eN (from a fresh snapshot). input_click_at takes pixel coordinates in this image.",
            "__image": img,
        }))
    }
}

pub struct WindowList;
#[async_trait]
impl TypedTool for WindowList {
    type Args = NoArgs;
    const NAME: &'static str = "window_list";
    const DESCRIPTION: &'static str =
        "List visible app windows (process, title, handle). Use with window_focus to switch apps.";
    fn assess(&self, _: &NoArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        backend(ctx)?;
        Ok(Assessment {
            risk: Risk::Safe,
            summary: "List open windows".into(),
        })
    }
    async fn run(&self, _: NoArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let ws = backend(ctx)?.list_windows().await.map_err(err)?;
        let blocked = |w: &TargetWindow| session(ctx).is_some_and(|s| s.is_blocked(w));
        let list: Vec<Value> = ws
            .iter()
            .map(|w| {
                json!({
                    "hwnd": w.hwnd,
                    "app": w.process_name,
                    "title": if blocked(w) || w.elevated { String::new() } else { clean(&w.title, 120) },
                    "elevated": w.elevated,
                })
            })
            .collect();
        Ok(json!({"windows": list}))
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct WindowFocusArgs {
    /// Window handle from window_list.
    pub hwnd: u64,
}

pub struct WindowFocus;
#[async_trait]
impl TypedTool for WindowFocus {
    type Args = WindowFocusArgs;
    const NAME: &'static str = "window_focus";
    const DESCRIPTION: &'static str =
        "Bring a window to the front and make it the target of screen tools.";
    fn assess(&self, a: &WindowFocusArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        backend(ctx)?;
        Ok(Assessment {
            risk: Risk::Normal,
            summary: format!("Switch to window 0x{:x}", a.hwnd),
        })
    }
    async fn run(&self, a: WindowFocusArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let b = backend(ctx)?;
        let w = b.window(a.hwnd).await.map_err(err)?;
        if w.elevated {
            return Err(err(ScreenError::Elevated));
        }
        if session(ctx).is_some_and(|s| s.is_blocked(&w)) {
            return Err(err(ScreenError::Blocked(w.process_name)));
        }
        b.focus_window(a.hwnd).await.map_err(err)?;
        if let Some(s) = session(ctx) {
            s.set_target(w.clone());
        }
        Ok(json!({"ok": true, "app": w.process_name, "title": clean(&w.title, 120)}))
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct WindowWaitArgs {
    /// Part of the app's process name or window title, e.g. "notepad" or "Invoice".
    pub text: String,
    /// Seconds to wait (default 10, max 30).
    pub timeout_secs: Option<u64>,
}

pub struct WindowWait;
#[async_trait]
impl TypedTool for WindowWait {
    type Args = WindowWaitArgs;
    const NAME: &'static str = "window_wait";
    const DESCRIPTION: &'static str = "Wait until a window whose app or title contains the text is open, bring it to the front and make it the target. Call it right after app_open or after a click that opens another window.";
    fn assess(&self, a: &WindowWaitArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        backend(ctx)?;
        if a.text.trim().is_empty() {
            return Err(ToolError::InvalidArgs("text is empty".into()));
        }
        Ok(Assessment {
            risk: Risk::Normal,
            summary: format!("Wait for the \"{}\" window", clean(&a.text, 80)),
        })
    }
    async fn run(&self, a: WindowWaitArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let b = backend(ctx)?;
        let want = a.text.trim().to_lowercase();
        let secs = a.timeout_secs.unwrap_or(10).clamp(1, 30);
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(secs);
        loop {
            check_stop(ctx)?;
            // Front to back, so the most recently used match wins.
            let hit = b.list_windows().await.map_err(err)?.into_iter().find(|w| {
                w.process_name.to_lowercase().contains(&want)
                    || w.title.to_lowercase().contains(&want)
            });
            if let Some(w) = hit {
                let w = check_window(ctx, w)?;
                b.focus_window(w.hwnd).await.map_err(err)?;
                if let Some(s) = session(ctx) {
                    s.set_target(w.clone());
                }
                return Ok(
                    json!({"ok": true, "app": w.process_name, "title": clean(&w.title, 120)}),
                );
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(ToolError::Failed(anyhow::anyhow!(
                    "no window matching \"{}\" appeared within {secs} s; use window_list to see what is open",
                    clean(&a.text, 80)
                )));
            }
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        }
    }
}

// ------------------------------------------------------------------ UIA actions

#[derive(Deserialize, JsonSchema)]
pub struct RefArgs {
    /// Element ref from the latest snapshot, e.g. "e12".
    #[serde(rename = "ref")]
    pub node: String,
}

pub struct UiClick;
#[async_trait]
impl TypedTool for UiClick {
    type Args = RefArgs;
    const NAME: &'static str = "ui_click";
    const DESCRIPTION: &'static str = "Click (invoke) a button, link, menu item, tab or list item by ref, using UI Automation (no mouse). Consequential buttons (send, delete, pay, …) ask the user first.";
    fn assess(&self, a: &RefArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        assess_element(ctx, &a.node, ActionKind::Click, "Click")
    }
    async fn run(&self, a: RefArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        act(ctx, &a.node, UiAction::Click).await
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct SetTextArgs {
    #[serde(rename = "ref")]
    pub node: String,
    pub text: String,
    /// replace (default) or append.
    pub mode: Option<SetTextMode>,
}

pub struct UiSetText;
#[async_trait]
impl TypedTool for UiSetText {
    type Args = SetTextArgs;
    const NAME: &'static str = "ui_set_text";
    const DESCRIPTION: &'static str = "Type text into a field by ref (replaces its content by default). Never use for passwords or payment details.";
    fn assess(&self, a: &SetTextArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        let mut x = assess_element(
            ctx,
            &a.node,
            ActionKind::SetText { text: &a.text },
            "Type into",
        )?;
        x.summary = format!("{}: \"{}\"", x.summary, clean(&a.text, 300));
        Ok(x)
    }
    async fn run(&self, a: SetTextArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        act(
            ctx,
            &a.node,
            UiAction::SetText {
                text: a.text,
                mode: a.mode.unwrap_or_default(),
            },
        )
        .await
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct ToggleArgs {
    #[serde(rename = "ref")]
    pub node: String,
    /// Desired state.
    pub on: bool,
}

pub struct UiToggle;
#[async_trait]
impl TypedTool for UiToggle {
    type Args = ToggleArgs;
    const NAME: &'static str = "ui_toggle";
    const DESCRIPTION: &'static str =
        "Set a checkbox, switch or toggle button to on or off (does nothing if it already is).";
    fn assess(&self, a: &ToggleArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        assess_element(
            ctx,
            &a.node,
            ActionKind::Toggle { on: a.on },
            if a.on { "Turn on" } else { "Turn off" },
        )
    }
    async fn run(&self, a: ToggleArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        act(ctx, &a.node, UiAction::Toggle { on: a.on }).await
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct SelectArgs {
    #[serde(rename = "ref")]
    pub node: String,
    /// The option's visible text.
    pub option: String,
}

pub struct UiSelect;
#[async_trait]
impl TypedTool for UiSelect {
    type Args = SelectArgs;
    const NAME: &'static str = "ui_select";
    const DESCRIPTION: &'static str =
        "Choose an option in a combobox/dropdown or list by its visible text.";
    fn assess(&self, a: &SelectArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        let mut x = assess_element(
            ctx,
            &a.node,
            ActionKind::Select { option: &a.option },
            "Choose in",
        )?;
        x.summary = format!("{}: \"{}\"", x.summary, clean(&a.option, 80));
        Ok(x)
    }
    async fn run(&self, a: SelectArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        act(ctx, &a.node, UiAction::Select { option: a.option }).await
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct ScrollArgs {
    /// Element to scroll (a list, document or pane). Omit for the focused one.
    #[serde(rename = "ref")]
    pub node: Option<String>,
    pub direction: ScrollDirection,
    /// Pages (default 1).
    pub amount: Option<u32>,
}

pub struct UiScroll;
#[async_trait]
impl TypedTool for UiScroll {
    type Args = ScrollArgs;
    const NAME: &'static str = "ui_scroll";
    const DESCRIPTION: &'static str = "Scroll an element (or the window) up/down/left/right by pages, then take a new snapshot to see what came into view.";
    fn assess(&self, a: &ScrollArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        backend(ctx)?;
        Ok(Assessment {
            risk: Risk::Safe,
            summary: format!("Scroll {:?} in {}", a.direction, target_label(ctx)).to_lowercase(),
        })
    }
    async fn run(&self, a: ScrollArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let action = UiAction::Scroll {
            direction: a.direction,
            amount: a.amount.unwrap_or(1).clamp(1, 20),
        };
        match a.node {
            Some(r) => act(ctx, &r, action).await,
            None => {
                let w = target(ctx).await?;
                let (x, y) = w.rect.center();
                let dy = match a.direction {
                    ScrollDirection::Up => -3,
                    _ => 3,
                } * a.amount.unwrap_or(1).clamp(1, 20) as i32;
                backend(ctx)?
                    .input(w.hwnd, InputEvent::Scroll { x, y, dy })
                    .await
                    .map_err(err)?;
                Ok(json!({"ok": true, "method": "wheel"}))
            }
        }
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct KeysArgs {
    /// Key chord like "Ctrl+S", "Enter", "Alt+Down", "Ctrl+Shift+T".
    pub combo: String,
}

pub struct UiKeys;
#[async_trait]
impl TypedTool for UiKeys {
    type Args = KeysArgs;
    const NAME: &'static str = "ui_keys";
    const DESCRIPTION: &'static str = "Press a keyboard shortcut in the target app (it is brought to the front first). Enter in a chat or mail composer asks the user first.";
    fn assess(&self, a: &KeysArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        backend(ctx)?;
        let w = session(ctx).and_then(|s| s.target()).unwrap_or_default();
        match classify(&ActionKind::Keys { combo: &a.combo }, None, None, &w) {
            Verdict::Refuse(why) => Err(ToolError::Denied(why)),
            Verdict::Allow { risk, reason } => Ok(Assessment {
                risk,
                summary: format!("Press {} in {} ({reason})", a.combo, target_label(ctx)),
            }),
        }
    }
    async fn run(&self, a: KeysArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        check_stop(ctx)?;
        let w = target(ctx).await?;
        let combo = crate::keys::KeyCombo::parse(&a.combo).map_err(ToolError::InvalidArgs)?;
        backend(ctx)?
            .input(
                w.hwnd,
                InputEvent::Keys {
                    combo: combo.to_string(),
                },
            )
            .await
            .map_err(err)?;
        Ok(json!({"ok": true, "pressed": combo.to_string()}))
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct ReplaceArgs {
    /// The complete new text that replaces the user's selection.
    pub text: String,
}

pub struct ReplaceSelection;
#[async_trait]
impl TypedTool for ReplaceSelection {
    type Args = ReplaceArgs;
    const NAME: &'static str = "replace_selection";
    const DESCRIPTION: &'static str = "Replace the text the user had selected when they opened the overlay with new text, in place in the original app. The user can undo it.";
    fn assess(&self, a: &ReplaceArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        backend(ctx)?;
        let sel = session(ctx).and_then(|s| s.selection()).ok_or_else(|| {
            ToolError::InvalidArgs(
                "there is no selected text to replace; use ui_set_text on a field instead".into(),
            )
        })?;
        if !sel.editable {
            return Err(ToolError::InvalidArgs(
                "the selected text is not editable; show the result to the user instead".into(),
            ));
        }
        Ok(Assessment {
            risk: Risk::Normal,
            summary: format!(
                "Replace the selected text in {} ({} → {} chars)",
                target_label(ctx),
                sel.text.chars().count(),
                a.text.chars().count()
            ),
        })
    }
    async fn run(&self, a: ReplaceArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        check_stop(ctx)?;
        let w = target(ctx).await?;
        let sel = session(ctx).and_then(|s| s.selection());
        let original = sel.as_ref().map(|s| s.text.clone()).unwrap_or_default();
        let text = crate::quick::reapply_whitespace(&original, &a.text);
        let out = backend(ctx)?
            .replace_selection(
                &ReplaceTarget {
                    window: w,
                    selection: sel,
                },
                &text,
            )
            .await
            .map_err(err)?;
        Ok(serde_json::to_value(out).unwrap_or_default())
    }
}

// ------------------------------------------------------------------ pixel fallback

fn assess_pixel(ctx: &ToolContext, summary: String) -> Result<Assessment, ToolError> {
    backend(ctx)?;
    let s = session(ctx);
    let policy = s.map(|s| s.pixel_policy).unwrap_or_default();
    let w = s.and_then(|s| s.target()).unwrap_or_default();
    if let Verdict::Refuse(why) = classify(&ActionKind::Pixel, None, None, &w) {
        return Err(ToolError::Denied(why));
    }
    let risk = match policy {
        PixelPolicy::Off => {
            return Err(ToolError::Denied(
                "raw mouse/keyboard actions are turned off in Settings; use ui_* tools".into(),
            ));
        }
        PixelPolicy::AskEach => Risk::Dangerous,
        PixelPolicy::AskOnce if s.is_some_and(|s| s.pixel_approved()) => Risk::Normal,
        PixelPolicy::AskOnce => Risk::Dangerous,
    };
    Ok(Assessment {
        risk,
        summary: format!("{summary} in {} (raw input)", target_label(ctx)),
    })
}

/// Send one raw input event, then take a fresh screenshot so the model sees the result.
async fn pixel(ctx: &ToolContext, ev: InputEvent) -> Result<Value, ToolError> {
    check_stop(ctx)?;
    let w = target(ctx).await?;
    let b = backend(ctx)?;
    b.input(w.hwnd, ev).await.map_err(err)?;
    if let Some(s) = session(ctx) {
        s.approve_pixels();
        s.allow_screenshots();
    }
    tokio::time::sleep(std::time::Duration::from_millis(350)).await;
    let mut out = json!({"ok": true});
    if let Ok(cap) = b.capture(w.hwnd).await
        && let Ok(shot) = encode(&cap, &[], ShotOpts::default())
    {
        out["screenshot"] = json!({"width": shot.width, "height": shot.height, "note": "fresh screenshot after the action"});
        out["__image"] = image_json(&shot, "auto");
        if let Some(s) = session(ctx) {
            s.set_last_screenshot(shot);
        }
    }
    Ok(out)
}

/// Map screenshot pixels to screen coordinates and check they're inside the target.
fn map_point(ctx: &ToolContext, x: i32, y: i32) -> Result<(i32, i32), ToolError> {
    let shot = session(ctx)
        .and_then(|s| s.last_screenshot())
        .ok_or_else(|| {
            ToolError::InvalidArgs("take a screen_screenshot first; coordinates refer to it".into())
        })?;
    if x < 0 || y < 0 || x as u32 >= shot.width || y as u32 >= shot.height {
        return Err(ToolError::InvalidArgs(format!(
            "({x}, {y}) is outside the {}×{} screenshot",
            shot.width, shot.height
        )));
    }
    let (sx, sy) = shot.to_screen(x, y);
    if let Some(t) = session(ctx).and_then(|s| s.target())
        && !t.rect.is_empty()
        && !t.rect.contains(sx, sy)
    {
        return Err(ToolError::Denied(
            "that point is outside the target window".into(),
        ));
    }
    Ok((sx, sy))
}

#[derive(Deserialize, JsonSchema)]
pub struct ClickAtArgs {
    /// X in pixels of the latest screenshot.
    pub x: i32,
    /// Y in pixels of the latest screenshot.
    pub y: i32,
    pub button: Option<MouseButton>,
    pub double: Option<bool>,
}

pub struct InputClickAt;
#[async_trait]
impl TypedTool for InputClickAt {
    type Args = ClickAtArgs;
    const NAME: &'static str = "input_click_at";
    const DESCRIPTION: &'static str = "LAST RESORT: click with the real mouse at a point of the latest screenshot (pixel coordinates in that image). Only for things ui_click can't reach (canvas, custom-drawn UI). Each use asks the user.";
    fn assess(&self, a: &ClickAtArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        map_point(ctx, a.x, a.y)?;
        assess_pixel(
            ctx,
            format!(
                "{} at ({}, {}) of the screenshot",
                if a.double == Some(true) {
                    "Double-click"
                } else {
                    "Click"
                },
                a.x,
                a.y
            ),
        )
    }
    async fn run(&self, a: ClickAtArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let (x, y) = map_point(ctx, a.x, a.y)?;
        pixel(
            ctx,
            InputEvent::Click {
                x,
                y,
                button: a.button.unwrap_or_default(),
                double: a.double.unwrap_or(false),
            },
        )
        .await
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct TypeArgs {
    pub text: String,
}

pub struct InputType;
#[async_trait]
impl TypedTool for InputType {
    type Args = TypeArgs;
    const NAME: &'static str = "input_type";
    const DESCRIPTION: &'static str = "LAST RESORT: type text with the real keyboard into whatever has focus in the target window. Prefer ui_set_text. Asks the user.";
    fn assess(&self, a: &TypeArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        if a.text.chars().count() > 5000 {
            return Err(ToolError::InvalidArgs(
                "text too long (max 5000 chars)".into(),
            ));
        }
        assess_pixel(ctx, format!("Type \"{}\"", clean(&a.text, 200)))
    }
    async fn run(&self, a: TypeArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        pixel(ctx, InputEvent::Type { text: a.text }).await
    }
}

pub struct InputKeys;
#[async_trait]
impl TypedTool for InputKeys {
    type Args = KeysArgs;
    const NAME: &'static str = "input_keys";
    const DESCRIPTION: &'static str = "LAST RESORT: press a key chord with the real keyboard and get a fresh screenshot. Prefer ui_keys. Asks the user.";
    fn assess(&self, a: &KeysArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        let w = session(ctx).and_then(|s| s.target()).unwrap_or_default();
        if let Verdict::Refuse(why) =
            classify(&ActionKind::Keys { combo: &a.combo }, None, None, &w)
        {
            return Err(ToolError::Denied(why));
        }
        assess_pixel(ctx, format!("Press {}", a.combo))
    }
    async fn run(&self, a: KeysArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let combo = crate::keys::KeyCombo::parse(&a.combo).map_err(ToolError::InvalidArgs)?;
        pixel(
            ctx,
            InputEvent::Keys {
                combo: combo.to_string(),
            },
        )
        .await
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct InputScrollArgs {
    pub x: i32,
    pub y: i32,
    /// Wheel notches; positive scrolls down.
    pub dy: i32,
}

pub struct InputScroll;
#[async_trait]
impl TypedTool for InputScroll {
    type Args = InputScrollArgs;
    const NAME: &'static str = "input_scroll";
    const DESCRIPTION: &'static str =
        "LAST RESORT: turn the mouse wheel at a point of the latest screenshot. Prefer ui_scroll.";
    fn assess(&self, a: &InputScrollArgs, ctx: &ToolContext) -> Result<Assessment, ToolError> {
        map_point(ctx, a.x, a.y)?;
        assess_pixel(ctx, format!("Scroll {} at ({}, {})", a.dy, a.x, a.y))
    }
    async fn run(&self, a: InputScrollArgs, ctx: &ToolContext) -> Result<Value, ToolError> {
        let (x, y) = map_point(ctx, a.x, a.y)?;
        pixel(
            ctx,
            InputEvent::Scroll {
                x,
                y,
                dy: a.dy.clamp(-30, 30),
            },
        )
        .await
    }
}
