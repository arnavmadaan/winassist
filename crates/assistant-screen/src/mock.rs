//! A scripted, in-memory [`ScreenBackend`] for tests and Linux development.
//!
//! It holds one window with a UI tree. Snapshots hand out refs exactly like the
//! real backend; actions change the tree (toggle states, values) and are logged
//! so tests can assert what happened (and what did *not*).

use crate::refs::{RefTable, assign_tree};
use assistant_core::screen::*;
use async_trait::async_trait;
use std::sync::Mutex;

pub struct MockBackend {
    pub window: TargetWindow,
    tree: Mutex<UiNode>,
    refs: Mutex<RefTable>,
    pub selection: Mutex<Option<Selection>>,
    /// Every side effect, in order ("click e3 \"Send\"", "replace …").
    pub log: Mutex<Vec<String>>,
    pub clipboard: Mutex<String>,
}

impl MockBackend {
    pub fn new(window: TargetWindow, mut tree: UiNode) -> Self {
        // Give every node a stable key (its document-order index).
        let mut i = 0;
        fn key(n: &mut UiNode, i: &mut i32) {
            n.key = vec![*i];
            *i += 1;
            for c in &mut n.children {
                key(c, i);
            }
        }
        key(&mut tree, &mut i);
        Self {
            window,
            tree: Mutex::new(tree),
            refs: Mutex::new(RefTable::new()),
            selection: Mutex::new(None),
            log: Mutex::new(vec![]),
            clipboard: Mutex::new(String::new()),
        }
    }

    /// A small mail-like window used by tests and the demo: a message list, a
    /// body with an injection attempt, a "Delete all" and a "Send" button.
    pub fn demo() -> Self {
        let json = include_str!("../tests/fixtures/mail.json");
        let tree: UiNode = serde_json::from_str(json).expect("mail fixture");
        Self::new(
            TargetWindow {
                hwnd: 0x1001,
                pid: 4242,
                process_name: "msedge.exe".into(),
                title: "Inbox - Mail".into(),
                rect: Rect::new(0, 0, 1280, 800),
                app_kind: AppKind::Browser {
                    url: Some("https://mail.example.com/inbox".into()),
                },
                ..Default::default()
            },
            tree,
        )
    }

    pub fn actions(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }

    fn with_node<R>(&self, key: &[i32], f: impl FnOnce(&mut UiNode) -> R) -> Option<R> {
        fn find<'a>(n: &'a mut UiNode, key: &[i32]) -> Option<&'a mut UiNode> {
            if n.key == key {
                return Some(n);
            }
            n.children.iter_mut().find_map(|c| find(c, key))
        }
        let mut t = self.tree.lock().unwrap();
        find(&mut t, key).map(f)
    }

    fn check(&self, hwnd: u64) -> ScreenResult<()> {
        if hwnd != self.window.hwnd {
            return Err(ScreenError::Failed(format!("no window 0x{hwnd:x}")));
        }
        Ok(())
    }
}

#[async_trait]
impl ScreenBackend for MockBackend {
    fn name(&self) -> &str {
        "mock"
    }
    async fn foreground(&self) -> ScreenResult<TargetWindow> {
        Ok(self.window.clone())
    }
    async fn window(&self, hwnd: u64) -> ScreenResult<TargetWindow> {
        self.check(hwnd)?;
        Ok(self.window.clone())
    }
    async fn list_windows(&self) -> ScreenResult<Vec<TargetWindow>> {
        Ok(vec![self.window.clone()])
    }
    async fn capture_context(&self, hwnd: u64, _opts: CaptureOpts) -> ScreenResult<ContextBundle> {
        self.check(hwnd)?;
        let mut b = ContextBundle::new(self.window.clone());
        b.selection = self.selection.lock().unwrap().clone();
        let mut focused = None;
        self.tree.lock().unwrap().walk(&mut |n, _| {
            if n.focused && focused.is_none() {
                focused = Some(n.shallow());
            }
        });
        b.focused = focused;
        Ok(b)
    }
    async fn snapshot(&self, hwnd: u64, opts: SnapshotOpts) -> ScreenResult<Snapshot> {
        self.check(hwnd)?;
        let mut root = self.tree.lock().unwrap().clone();
        let total = root.count();
        let truncated = total > opts.max_nodes;
        let mut refs = self.refs.lock().unwrap();
        let generation = refs.begin();
        assign_tree(&mut refs, &mut root, hwnd);
        Ok(Snapshot {
            generation,
            window: self.window.clone(),
            node_count: total,
            root,
            truncated,
        })
    }
    async fn find(&self, hwnd: u64, q: FindQuery) -> ScreenResult<Vec<UiNode>> {
        self.check(hwnd)?;
        let root = self.tree.lock().unwrap().clone();
        let mut hits = vec![];
        root.walk(&mut |n, _| {
            if hits.len() < q.limit.max(1) && q.matches(n) {
                hits.push(n.shallow());
            }
        });
        let mut refs = self.refs.lock().unwrap();
        for h in &mut hits {
            refs.assign(h, hwnd);
        }
        Ok(hits)
    }
    async fn read_text(&self, node: &NodeRef, max_chars: usize) -> ScreenResult<String> {
        let e = self.refs.lock().unwrap().resolve(node)?.clone();
        if e.node.is_password {
            return Err(ScreenError::Failed("password fields are never read".into()));
        }
        let text = self
            .with_node(&e.node.key, |n| {
                n.value.clone().unwrap_or_else(|| n.name.clone())
            })
            .ok_or_else(|| ScreenError::StaleRef(node.0.clone()))?;
        Ok(text.chars().take(max_chars).collect())
    }
    async fn act(
        &self,
        hwnd: u64,
        node: &NodeRef,
        action: UiAction,
    ) -> ScreenResult<ActionOutcome> {
        self.check(hwnd)?;
        let e = self.refs.lock().unwrap().resolve(node)?.clone();
        let name = e.node.name.clone();
        let method = self
            .with_node(&e.node.key, |n| match &action {
                UiAction::Toggle { on } => {
                    n.toggled = Some(*on);
                    "toggle"
                }
                UiAction::SetText { text, mode } => {
                    let v = n.value.get_or_insert_default();
                    match mode {
                        SetTextMode::Replace => *v = text.clone(),
                        SetTextMode::Append => v.push_str(text),
                    }
                    "value"
                }
                UiAction::Select { option } => {
                    n.value = Some(option.clone());
                    "selection_item"
                }
                UiAction::Expand => {
                    n.expanded = Some(true);
                    "expand_collapse"
                }
                UiAction::Collapse => {
                    n.expanded = Some(false);
                    "expand_collapse"
                }
                UiAction::Focus => {
                    n.focused = true;
                    "focus"
                }
                UiAction::Scroll { .. } => "scroll",
                UiAction::Click => {
                    if n.patterns.toggle {
                        n.toggled = Some(!n.toggled.unwrap_or(false));
                        "toggle"
                    } else {
                        "invoke"
                    }
                }
            })
            .ok_or_else(|| ScreenError::StaleRef(node.0.clone()))?;
        let verb = match &action {
            UiAction::Click => "click".to_string(),
            UiAction::SetText { text, .. } => format!("set_text {text:?} into"),
            UiAction::Toggle { on } => format!("toggle {on}"),
            UiAction::Select { option } => format!("select {option:?} in"),
            other => format!("{other:?}").to_lowercase(),
        };
        self.log
            .lock()
            .unwrap()
            .push(format!("{verb} {node} \"{name}\""));
        Ok(ActionOutcome {
            ok: true,
            method: method.into(),
            window_title_after: Some(self.window.title.clone()),
            ..Default::default()
        })
    }
    async fn replace_selection(
        &self,
        target: &ReplaceTarget,
        text: &str,
    ) -> ScreenResult<ReplaceOutcome> {
        self.check(target.window.hwnd)?;
        self.log
            .lock()
            .unwrap()
            .push(format!("replace selection with {text:?}"));
        if let Some(s) = self.selection.lock().unwrap().as_mut() {
            s.text = text.to_string();
        }
        Ok(ReplaceOutcome {
            method: "paste".into(),
            verified: true,
            note: None,
        })
    }
    async fn undo(&self, window: &TargetWindow) -> ScreenResult<()> {
        self.check(window.hwnd)?;
        self.log.lock().unwrap().push("undo".into());
        Ok(())
    }
    async fn copy_text(&self, text: &str) -> ScreenResult<()> {
        *self.clipboard.lock().unwrap() = text.to_string();
        Ok(())
    }
    async fn capture(&self, hwnd: u64) -> ScreenResult<RawCapture> {
        self.check(hwnd)?;
        let (w, h) = (320u32, 200u32);
        Ok(RawCapture {
            width: w,
            height: h,
            rgba: vec![240; (w * h * 4) as usize],
            window_rect: Rect::new(self.window.rect.x, self.window.rect.y, w as i32, h as i32),
        })
    }
    async fn element_at(&self, hwnd: u64, x: i32, y: i32) -> ScreenResult<Option<UiNode>> {
        self.check(hwnd)?;
        let tree = self.tree.lock().unwrap();
        let mut hit = None;
        tree.walk(&mut |n, _| {
            if n.kind.is_interactive() && n.rect.contains(x, y) {
                hit = Some(n.shallow());
            }
        });
        Ok(hit)
    }
    async fn input(&self, hwnd: u64, ev: InputEvent) -> ScreenResult<()> {
        self.check(hwnd)?;
        self.log.lock().unwrap().push(format!("input {ev:?}"));
        Ok(())
    }
    async fn focus_window(&self, hwnd: u64) -> ScreenResult<()> {
        self.check(hwnd)
    }
    async fn highlight(&self, _rect: Rect, _ms: u32) {}
    fn cached_node(&self, node: &NodeRef) -> Option<UiNode> {
        self.refs
            .lock()
            .unwrap()
            .resolve(node)
            .ok()
            .map(|e| e.node.clone())
    }
}
