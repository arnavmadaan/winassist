//! Screen awareness ("Sky"): the types and the [`ScreenBackend`] trait shared by
//! the agent, the screen tools and the platform backends.
//!
//! This module is portable and has no Windows code. The real backend (UI
//! Automation, clipboard, `SendInput`, `PrintWindow`) lives in the
//! `assistant-screen` crate behind `#[cfg(windows)]`, next to a `MockBackend`
//! used by tests on any OS. See `docs/plans/sky.md` §4.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// A rectangle in physical pixels, screen coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
    pub fn center(&self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    /// The overlapping part of two rectangles (empty if they don't overlap).
    pub fn intersect(&self, o: &Rect) -> Rect {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        let r = self.right().min(o.right());
        let b = self.bottom().min(o.bottom());
        Rect::new(x, y, (r - x).max(0), (b - y).max(0))
    }
}

/// What kind of app a window belongs to. Drives a few heuristics (browser URL,
/// Chromium tree retry, message-composer risk).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AppKind {
    Browser {
        url: Option<String>,
    },
    Office,
    Electron,
    Uwp,
    Win32,
    #[default]
    Unknown,
}

impl AppKind {
    pub fn label(&self) -> &'static str {
        match self {
            AppKind::Browser { .. } => "browser",
            AppKind::Office => "office",
            AppKind::Electron => "electron",
            AppKind::Uwp => "uwp",
            AppKind::Win32 => "win32",
            AppKind::Unknown => "unknown",
        }
    }
    pub fn is_browser(&self) -> bool {
        matches!(self, AppKind::Browser { .. })
    }
}

/// The window the overlay was summoned over (or that a screen tool targets).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TargetWindow {
    pub hwnd: u64,
    pub pid: u32,
    pub process_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exe_path: Option<String>,
    pub title: String,
    pub rect: Rect,
    /// The window runs elevated (admin) and we don't: we can't read or drive it.
    #[serde(default)]
    pub elevated: bool,
    #[serde(default)]
    pub app_kind: AppKind,
}

impl TargetWindow {
    /// Short label for chips and approval cards: "Notepad – notes.txt".
    pub fn label(&self) -> String {
        let app = self
            .process_name
            .trim_end_matches(".exe")
            .trim_end_matches(".EXE");
        if self.title.is_empty() {
            app.to_string()
        } else {
            format!("{app} – {}", self.title)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectionSource {
    UiaTextPattern,
    UiaValue,
    /// Win32 Edit/RichEdit control read with EM_GETSEL/WM_GETTEXT.
    EditControl,
    Clipboard,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection {
    pub text: String,
    pub source: SelectionSource,
    /// The selection is in an editable control, so "Replace" can be offered.
    pub editable: bool,
    /// The selection is the element's whole value (so `SetValue` can replace it).
    #[serde(default)]
    pub whole_value: bool,
    /// The text was cut to the capture limit.
    #[serde(default)]
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caret_rect: Option<Rect>,
}

/// A reference to a UI element, like `e12`. Valid only for one snapshot generation.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NodeRef(pub String);

impl NodeRef {
    pub fn new(n: usize) -> Self {
        Self(format!("e{n}"))
    }
    /// The number in `e12`, if well-formed.
    pub fn index(&self) -> Option<usize> {
        self.0.strip_prefix('e')?.parse().ok()
    }
}

impl std::fmt::Display for NodeRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// UI Automation control types, reduced to what the outline and the risk
/// classifier need.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlKind {
    Window,
    Pane,
    Group,
    Button,
    SplitButton,
    Edit,
    Document,
    Text,
    Hyperlink,
    CheckBox,
    RadioButton,
    ComboBox,
    List,
    ListItem,
    Menu,
    MenuBar,
    MenuItem,
    Tab,
    TabItem,
    Tree,
    TreeItem,
    Table,
    DataGrid,
    DataItem,
    Header,
    HeaderItem,
    Heading,
    Image,
    ToolBar,
    StatusBar,
    ScrollBar,
    Slider,
    Spinner,
    ProgressBar,
    TitleBar,
    ToolTip,
    Calendar,
    Separator,
    Thumb,
    AppBar,
    Custom,
    #[default]
    Unknown,
}

impl ControlKind {
    /// The short word used in outlines.
    pub fn label(self) -> &'static str {
        use ControlKind::*;
        match self {
            Window => "window",
            Pane => "pane",
            Group => "group",
            Button => "button",
            SplitButton => "splitbutton",
            Edit => "edit",
            Document => "document",
            Text => "text",
            Hyperlink => "link",
            CheckBox => "checkbox",
            RadioButton => "radio",
            ComboBox => "combobox",
            List => "list",
            ListItem => "listitem",
            Menu => "menu",
            MenuBar => "menubar",
            MenuItem => "menuitem",
            Tab => "tablist",
            TabItem => "tab",
            Tree => "tree",
            TreeItem => "treeitem",
            Table => "table",
            DataGrid => "grid",
            DataItem => "row",
            Header => "header",
            HeaderItem => "columnheader",
            Heading => "heading",
            Image => "image",
            ToolBar => "toolbar",
            StatusBar => "statusbar",
            ScrollBar => "scrollbar",
            Slider => "slider",
            Spinner => "spinner",
            ProgressBar => "progressbar",
            TitleBar => "titlebar",
            ToolTip => "tooltip",
            Calendar => "calendar",
            Separator => "separator",
            Thumb => "thumb",
            AppBar => "appbar",
            Custom => "custom",
            Unknown => "element",
        }
    }

    /// Parse an outline word (or a UIA-ish name) back into a kind, for `screen_find`.
    pub fn parse(s: &str) -> Option<Self> {
        use ControlKind::*;
        let s = s.trim().to_ascii_lowercase().replace([' ', '_', '-'], "");
        Some(match s.as_str() {
            "window" | "dialog" => Window,
            "pane" => Pane,
            "group" => Group,
            "button" | "toggle" | "togglebutton" => Button,
            "splitbutton" => SplitButton,
            "edit" | "textbox" | "input" | "field" | "textfield" => Edit,
            "document" => Document,
            "text" | "label" | "statictext" => Text,
            "link" | "hyperlink" => Hyperlink,
            "checkbox" => CheckBox,
            "radio" | "radiobutton" => RadioButton,
            "combobox" | "dropdown" | "select" => ComboBox,
            "list" => List,
            "listitem" | "item" | "option" => ListItem,
            "menu" => Menu,
            "menubar" => MenuBar,
            "menuitem" => MenuItem,
            "tablist" => Tab,
            "tab" | "tabitem" => TabItem,
            "tree" => Tree,
            "treeitem" => TreeItem,
            "table" => Table,
            "grid" | "datagrid" => DataGrid,
            "row" | "dataitem" => DataItem,
            "header" => Header,
            "columnheader" | "headeritem" => HeaderItem,
            "heading" => Heading,
            "image" => Image,
            "toolbar" => ToolBar,
            "statusbar" => StatusBar,
            "scrollbar" => ScrollBar,
            "slider" => Slider,
            "spinner" => Spinner,
            "progressbar" => ProgressBar,
            "titlebar" => TitleBar,
            "tooltip" => ToolTip,
            "calendar" => Calendar,
            "separator" => Separator,
            "thumb" => Thumb,
            "appbar" => AppBar,
            "custom" => Custom,
            _ => return None,
        })
    }

    /// Containers whose unnamed instances the outline hoists away.
    pub fn is_container(self) -> bool {
        use ControlKind::*;
        matches!(
            self,
            Pane | Group | Custom | Unknown | Window | ToolBar | Header | Table | DataGrid
        )
    }

    /// Elements a user can operate (get a ref in the outline and a box in set-of-marks).
    pub fn is_interactive(self) -> bool {
        use ControlKind::*;
        matches!(
            self,
            Button
                | SplitButton
                | Edit
                | Document
                | Hyperlink
                | CheckBox
                | RadioButton
                | ComboBox
                | ListItem
                | MenuItem
                | TabItem
                | TreeItem
                | DataItem
                | HeaderItem
                | Slider
                | Spinner
        )
    }
}

/// Which UIA control patterns an element supports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PatternSet {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub invoke: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub value: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub toggle: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub selection_item: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub expand_collapse: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub scroll: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub scroll_item: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub text: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub legacy: bool,
}

/// One element of a window's UI tree.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UiNode {
    #[serde(rename = "ref", default, skip_serializing_if = "Option::is_none")]
    pub node_ref: Option<NodeRef>,
    pub kind: ControlKind,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automation_id: Option<String>,
    #[serde(default)]
    pub rect: Rect,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub focused: bool,
    #[serde(default)]
    pub offscreen: bool,
    #[serde(default)]
    pub is_password: bool,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub patterns: PatternSet,
    /// Toggle state (checkbox, toggle button, switch).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toggled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expanded: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<UiNode>,
    /// Opaque platform id used to find the element again (UIA RuntimeId).
    #[serde(skip)]
    pub key: Vec<i32>,
}

fn yes() -> bool {
    true
}

impl UiNode {
    pub fn new(kind: ControlKind, name: impl Into<String>) -> Self {
        Self {
            kind,
            name: name.into(),
            enabled: true,
            ..Default::default()
        }
    }
    /// Depth-first, document order.
    pub fn walk<'a>(&'a self, f: &mut dyn FnMut(&'a UiNode, usize)) {
        fn go<'a>(n: &'a UiNode, d: usize, f: &mut dyn FnMut(&'a UiNode, usize)) {
            f(n, d);
            for c in &n.children {
                go(c, d + 1, f);
            }
        }
        go(self, 0, f)
    }
    pub fn count(&self) -> usize {
        let mut n = 0;
        self.walk(&mut |_, _| n += 1);
        n
    }
    /// This node without its children (for caches and tool results).
    pub fn shallow(&self) -> UiNode {
        UiNode {
            children: vec![],
            ..self.clone()
        }
    }
    /// One-line description: `edit "Message body" focused`.
    pub fn summary(&self) -> String {
        let mut s = format!("{} \"{}\"", self.kind.label(), self.name);
        if self.focused {
            s.push_str(" focused");
        }
        if self.is_password {
            s.push_str(" password");
        }
        s
    }
}

/// A window's UI tree with refs assigned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub generation: u32,
    pub window: TargetWindow,
    pub root: UiNode,
    pub truncated: bool,
    pub node_count: usize,
}

/// An encoded screenshot ready to send to a vision model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Screenshot {
    #[serde(skip)]
    pub jpeg: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Screenshot pixels per physical pixel (≤ 1 after downscaling).
    pub scale_milli: u32,
    /// Where the captured area is on screen.
    pub window_rect: Rect,
}

impl Screenshot {
    /// Map a point in screenshot pixels back to physical screen coordinates.
    pub fn to_screen(&self, x: i32, y: i32) -> (i32, i32) {
        let s = self.scale_milli.max(1) as f64 / 1000.0;
        (
            self.window_rect.x + (x as f64 / s).round() as i32,
            self.window_rect.y + (y as f64 / s).round() as i32,
        )
    }
}

/// Raw pixels from the backend (RGBA8, row-major, no padding).
#[derive(Clone, PartialEq, Eq)]
pub struct RawCapture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub window_rect: Rect,
}

impl std::fmt::Debug for RawCapture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "RawCapture({}x{} at {:?})",
            self.width, self.height, self.window_rect
        )
    }
}

/// Everything captured when the hotkey is pressed. Each field is a "chip" the
/// user can remove before sending.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextBundle {
    pub window: TargetWindow,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<Selection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focused: Option<UiNode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<String>,
    #[serde(skip)]
    pub screenshot: Option<Screenshot>,
    /// The app is on the blocked list: only its name was captured.
    #[serde(default)]
    pub blocked: bool,
    /// Human-readable notes ("Admin window: can't read or act").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    pub captured_at: chrono::DateTime<chrono::Local>,
}

impl ContextBundle {
    pub fn new(window: TargetWindow) -> Self {
        Self {
            window,
            selection: None,
            focused: None,
            outline: None,
            screenshot: None,
            blocked: false,
            notes: vec![],
            captured_at: chrono::Local::now(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureOpts {
    /// Try Ctrl+C when UIA finds no selection (briefly touches the clipboard,
    /// which is saved and restored).
    pub clipboard_fallback: bool,
    /// Read the selected text at all.
    pub selection: bool,
    pub max_selection_chars: usize,
}

impl Default for CaptureOpts {
    fn default() -> Self {
        Self {
            clipboard_fallback: true,
            selection: true,
            max_selection_chars: 20_000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotOpts {
    pub max_nodes: usize,
    pub max_depth: usize,
}

impl Default for SnapshotOpts {
    fn default() -> Self {
        Self {
            max_nodes: 600,
            max_depth: 25,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindQuery {
    pub text: Option<String>,
    pub kind: Option<ControlKind>,
    pub limit: usize,
}

impl FindQuery {
    /// Does `n` match? Text matches name, value or automation id, case-insensitively.
    pub fn matches(&self, n: &UiNode) -> bool {
        if let Some(k) = self.kind
            && n.kind != k
        {
            return false;
        }
        match &self.text {
            None => true,
            Some(t) => {
                let t = t.to_lowercase();
                n.name.to_lowercase().contains(&t)
                    || n.automation_id
                        .as_deref()
                        .is_some_and(|a| a.to_lowercase().contains(&t))
                    || (!n.is_password
                        && n.value
                            .as_deref()
                            .is_some_and(|v| v.to_lowercase().contains(&t)))
            }
        }
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum SetTextMode {
    #[default]
    Replace,
    Append,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScrollDirection {
    Up,
    Down,
    Left,
    Right,
}

/// What to do to an element. Mapped to UIA patterns by the backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum UiAction {
    Click,
    SetText {
        text: String,
        mode: SetTextMode,
    },
    Toggle {
        on: bool,
    },
    Select {
        option: String,
    },
    Expand,
    Collapse,
    Scroll {
        direction: ScrollDirection,
        amount: u32,
    },
    Focus,
}

/// Cheap feedback after an action, so the model can decide whether to re-snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionOutcome {
    pub ok: bool,
    /// Which mechanism did it: "invoke", "toggle", "value", "paste", "click", …
    pub method: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focused_after: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_title_after: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub new_windows: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplaceTarget {
    pub window: TargetWindow,
    pub selection: Option<Selection>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplaceOutcome {
    /// "set_value" or "paste".
    pub method: String,
    /// We re-read the element and found the new text.
    pub verified: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    #[default]
    Left,
    Right,
    Middle,
}

/// A key held down during a mouse action (Shift+drag, Ctrl+click).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HoldKey {
    Ctrl,
    Shift,
    Alt,
}

/// Raw input, in physical screen coordinates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InputEvent {
    Click {
        x: i32,
        y: i32,
        button: MouseButton,
        double: bool,
        hold: Vec<HoldKey>,
    },
    /// Move the pointer without pressing (hover).
    Move {
        x: i32,
        y: i32,
    },
    /// Press at the first point, move through the others, release at the last.
    Drag {
        points: Vec<(i32, i32)>,
        button: MouseButton,
        hold: Vec<HoldKey>,
    },
    Type {
        text: String,
    },
    /// A key chord like "Ctrl+Shift+T", already validated.
    Keys {
        combo: String,
    },
    Scroll {
        x: i32,
        y: i32,
        /// Wheel notches; positive scrolls down.
        dy: i32,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScreenError {
    #[error("screen control is not available on this platform")]
    Unsupported,
    #[error(
        "{0} is stale: the window changed since the last snapshot. Take a new snapshot (screen_snapshot) and use the new refs."
    )]
    StaleRef(String),
    #[error("unknown element ref {0}. Use a ref from the latest screen_snapshot or screen_find.")]
    UnknownRef(String),
    #[error("the app did not respond within {0} ms")]
    Timeout(u64),
    #[error("that window runs as administrator; WinAssist can't read or control it")]
    Elevated,
    #[error("{0} is on the blocked-apps list; WinAssist won't read or control it")]
    Blocked(String),
    #[error(
        "the target window is no longer in the foreground (focus moved to {0}); stopped to avoid typing into the wrong app"
    )]
    WrongWindow(String),
    #[error("stopped by the user")]
    Stopped,
    #[error("{0}")]
    Failed(String),
}

pub type ScreenResult<T> = Result<T, ScreenError>;

/// Perception and action on other apps' windows. Implemented by the Windows UI
/// Automation backend and by `MockBackend` in tests.
#[async_trait]
pub trait ScreenBackend: Send + Sync {
    /// Short name for logs ("uia", "mock").
    fn name(&self) -> &str;
    /// The current foreground window (never one of WinAssist's own).
    async fn foreground(&self) -> ScreenResult<TargetWindow>;
    /// Info about a specific window.
    async fn window(&self, hwnd: u64) -> ScreenResult<TargetWindow>;
    /// Visible top-level windows of other apps.
    async fn list_windows(&self) -> ScreenResult<Vec<TargetWindow>>;
    /// Fast context for the overlay: window, focused element, selection.
    async fn capture_context(&self, hwnd: u64, opts: CaptureOpts) -> ScreenResult<ContextBundle>;
    /// Walk the window's UI tree and assign fresh refs (bumps the generation).
    async fn snapshot(&self, hwnd: u64, opts: SnapshotOpts) -> ScreenResult<Snapshot>;
    /// Search the window's tree. Matches get refs in the current generation.
    async fn find(&self, hwnd: u64, query: FindQuery) -> ScreenResult<Vec<UiNode>>;
    /// Full text of an element (document, long text), up to `max_chars`.
    async fn read_text(&self, node: &NodeRef, max_chars: usize) -> ScreenResult<String>;
    /// Operate an element through UIA patterns.
    async fn act(&self, hwnd: u64, node: &NodeRef, action: UiAction)
    -> ScreenResult<ActionOutcome>;
    /// Replace the selection captured at summon time with `text`.
    async fn replace_selection(
        &self,
        target: &ReplaceTarget,
        text: &str,
    ) -> ScreenResult<ReplaceOutcome>;
    /// Undo the last replace (Ctrl+Z in the target).
    async fn undo(&self, window: &TargetWindow) -> ScreenResult<()>;
    /// Put text on the clipboard (explicit "Copy" only).
    async fn copy_text(&self, text: &str) -> ScreenResult<()>;
    /// Capture the window's pixels.
    async fn capture(&self, hwnd: u64) -> ScreenResult<RawCapture>;
    /// The control under a screen point of `hwnd` (the button, not the icon in
    /// it), to tell what a raw click would press. `None`: nothing known there.
    async fn element_at(&self, hwnd: u64, x: i32, y: i32) -> ScreenResult<Option<UiNode>>;
    /// Synthetic mouse/keyboard input aimed at `hwnd`.
    async fn input(&self, hwnd: u64, ev: InputEvent) -> ScreenResult<()>;
    async fn focus_window(&self, hwnd: u64) -> ScreenResult<()>;
    /// Draw a click-through border around `rect` for `ms` milliseconds.
    async fn highlight(&self, rect: Rect, ms: u32);
    /// The element a ref pointed to when it was assigned (no live UIA call),
    /// for side-effect-free risk assessment.
    fn cached_node(&self, node: &NodeRef) -> Option<UiNode>;
}

/// How pixel (raw mouse/keyboard) actions are approved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PixelPolicy {
    /// Pixel actions are never offered.
    Off,
    /// Every pixel action asks.
    AskEach,
    /// The first pixel action in each app asks once per task (default). Clicks
    /// on consequential controls still go through `ui_click`, which asks.
    #[default]
    AskOnce,
}

/// Per-session state for screen tools (one per overlay summon or chat).
#[derive(Debug, Default)]
pub struct ScreenSession {
    target: Mutex<Option<TargetWindow>>,
    /// The user attached a screenshot chip or allowed one for this session.
    screenshot_allowed: AtomicBool,
    pub pixel_policy: PixelPolicy,
    /// Apps (process names) where this task may use raw input.
    pixel_approved: Mutex<Vec<String>>,
    /// The model turned out not to accept images; don't send any more.
    pub no_images: Arc<AtomicBool>,
    /// Set by Esc / Ctrl+Alt+Esc; backends check it between input events.
    pub stop: Arc<AtomicBool>,
    last_screenshot: Mutex<Option<Screenshot>>,
    /// Selection captured at summon time (for `replace_selection`).
    selection: Mutex<Option<Selection>>,
    /// Screenshots are switched off in settings.
    pub screenshots_disabled: bool,
    /// Executables never read or controlled (`*` wildcards allowed).
    pub blocked_apps: Vec<String>,
    /// Chat and phone tasks: reading tools look at whatever window is in front
    /// now (apps open and close during a task). Actions still go to the window
    /// that was read last. Overlay sessions stay on the window they were
    /// summoned over.
    pub follow_foreground: bool,
}

impl ScreenSession {
    pub fn new(
        target: Option<TargetWindow>,
        pixel_policy: PixelPolicy,
        stop: Arc<AtomicBool>,
    ) -> Self {
        Self {
            target: Mutex::new(target),
            pixel_policy,
            stop,
            ..Default::default()
        }
    }
    pub fn target(&self) -> Option<TargetWindow> {
        self.target.lock().unwrap().clone()
    }
    pub fn set_target(&self, t: TargetWindow) {
        *self.target.lock().unwrap() = Some(t);
    }
    pub fn screenshot_allowed(&self) -> bool {
        self.screenshot_allowed.load(Ordering::SeqCst)
    }
    pub fn allow_screenshots(&self) {
        self.screenshot_allowed.store(true, Ordering::SeqCst)
    }
    pub fn pixel_approved(&self, app: &str) -> bool {
        self.pixel_approved.lock().unwrap().iter().any(|a| a == app)
    }
    pub fn approve_pixels(&self, app: &str) {
        if !self.pixel_approved(app) {
            self.pixel_approved.lock().unwrap().push(app.into());
        }
    }
    /// A new task starts: an "ask once per task" approval no longer counts.
    pub fn begin_task(&self) {
        self.pixel_approved.lock().unwrap().clear()
    }
    /// Is this window's app on the blocked list?
    pub fn is_blocked(&self, w: &TargetWindow) -> bool {
        let exe = w.process_name.to_ascii_lowercase();
        self.blocked_apps
            .iter()
            .any(|p| crate::config::glob_match(&p.to_ascii_lowercase(), &exe))
    }
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }
    pub fn last_screenshot(&self) -> Option<Screenshot> {
        self.last_screenshot.lock().unwrap().clone()
    }
    pub fn set_last_screenshot(&self, s: Screenshot) {
        *self.last_screenshot.lock().unwrap() = Some(s);
    }
    pub fn selection(&self) -> Option<Selection> {
        self.selection.lock().unwrap().clone()
    }
    pub fn set_selection(&self, s: Option<Selection>) {
        *self.selection.lock().unwrap() = s;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_math() {
        let r = Rect::new(10, 10, 100, 50);
        assert!(r.contains(10, 10) && !r.contains(110, 10));
        assert_eq!(r.center(), (60, 35));
        assert_eq!(
            r.intersect(&Rect::new(100, 0, 50, 20)),
            Rect::new(100, 10, 10, 10)
        );
        assert!(r.intersect(&Rect::new(500, 500, 1, 1)).is_empty());
    }

    #[test]
    fn screenshot_maps_back_to_screen() {
        let s = Screenshot {
            jpeg: vec![],
            width: 1280,
            height: 720,
            scale_milli: 500,
            window_rect: Rect::new(100, 50, 2560, 1440),
        };
        assert_eq!(s.to_screen(0, 0), (100, 50));
        assert_eq!(s.to_screen(640, 360), (1380, 770));
    }

    #[test]
    fn find_query_never_matches_password_values() {
        let mut n = UiNode::new(ControlKind::Edit, "Password");
        n.is_password = true;
        n.value = Some("hunter2".into());
        let q = FindQuery {
            text: Some("hunter".into()),
            ..Default::default()
        };
        assert!(!q.matches(&n));
        assert_eq!(ControlKind::parse("Toggle"), Some(ControlKind::Button));
        assert_eq!(NodeRef::new(12).index(), Some(12));
    }

    #[test]
    fn ui_node_json_uses_ref_key() {
        let mut n = UiNode::new(ControlKind::Button, "Send");
        n.node_ref = Some(NodeRef::new(3));
        let v = serde_json::to_value(&n).unwrap();
        assert_eq!(v["ref"], "e3");
        assert_eq!(v["kind"], "button");
        let back: UiNode = serde_json::from_value(v).unwrap();
        assert_eq!(back, n);
    }
}
