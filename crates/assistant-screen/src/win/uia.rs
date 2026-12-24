//! Everything that talks to UI Automation. Runs only on the UIA worker thread
//! (see `thread.rs`): elements are COM objects that stay on this thread.

use super::foreground::{caret_rect, hwnd, pid_of};
use super::{clipboard, input};
use crate::refs::{RefTable, assign_tree};
use assistant_core::screen::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use uiautomation::patterns::*;
use uiautomation::types::{
    ControlType, ExpandCollapseState, Handle, ScrollAmount, ToggleState, TreeScope, UIProperty,
};
use uiautomation::variants::Variant;
use uiautomation::{UIAutomation, UIElement};

pub struct UiaState {
    pub auto: UIAutomation,
    cache: uiautomation::core::UICacheRequest,
    /// Live elements for refs in the current generation (index = ref number).
    elements: HashMap<usize, UIElement>,
    pub refs: Arc<Mutex<RefTable>>,
    pub own_pid: u32,
}

fn fail(e: impl std::fmt::Display) -> ScreenError {
    ScreenError::Failed(format!("UI Automation: {e}"))
}

const PROPS: &[UIProperty] = &[
    UIProperty::Name,
    UIProperty::ControlType,
    UIProperty::AutomationId,
    UIProperty::BoundingRectangle,
    UIProperty::IsEnabled,
    UIProperty::IsOffscreen,
    UIProperty::HasKeyboardFocus,
    UIProperty::IsPassword,
    UIProperty::ProcessId,
    UIProperty::ValueValue,
    UIProperty::ValueIsReadOnly,
    UIProperty::ToggleToggleState,
    UIProperty::ExpandCollapseExpandCollapseState,
    UIProperty::SelectionItemIsSelected,
    UIProperty::IsInvokePatternAvailable,
    UIProperty::IsValuePatternAvailable,
    UIProperty::IsTogglePatternAvailable,
    UIProperty::IsSelectionItemPatternAvailable,
    UIProperty::IsExpandCollapsePatternAvailable,
    UIProperty::IsScrollPatternAvailable,
    UIProperty::IsScrollItemPatternAvailable,
    UIProperty::IsTextPatternAvailable,
    UIProperty::IsLegacyIAccessiblePatternAvailable,
];

impl UiaState {
    pub fn new(refs: Arc<Mutex<RefTable>>, own_pid: u32) -> Result<Self, String> {
        // COM: multithreaded apartment, once for this thread.
        let auto = UIAutomation::new().map_err(|e| e.to_string())?;
        let cache = auto.create_cache_request().map_err(|e| e.to_string())?;
        for p in PROPS {
            cache.add_property(*p).map_err(|e| e.to_string())?;
        }
        Ok(Self {
            auto,
            cache,
            elements: HashMap::new(),
            refs,
            own_pid,
        })
    }

    fn root(&self, h: u64) -> ScreenResult<UIElement> {
        self.auto
            .element_from_handle_build_cache(Handle::from(h as isize), &self.cache)
            .map_err(fail)
    }

    // -------------------------------------------------------------- reading

    /// Convert a cached element to a node (no children).
    fn node(&self, e: &UIElement) -> UiNode {
        let b = |p: UIProperty| -> Option<bool> {
            e.get_cached_property_value(p)
                .ok()
                .and_then(|v: Variant| v.try_into().ok())
        };
        let i = |p: UIProperty| -> Option<i32> {
            e.get_cached_property_value(p)
                .ok()
                .and_then(|v: Variant| v.try_into().ok())
        };
        let s = |p: UIProperty| -> Option<String> {
            e.get_cached_property_value(p)
                .ok()
                .and_then(|v: Variant| v.try_into().ok())
        };
        let kind = e.get_cached_control_type().map(kind_of).unwrap_or_default();
        let rect = e
            .get_cached_bounding_rectangle()
            .map(|r| {
                Rect::new(
                    r.get_left(),
                    r.get_top(),
                    r.get_right() - r.get_left(),
                    r.get_bottom() - r.get_top(),
                )
            })
            .unwrap_or_default();
        let is_password = b(UIProperty::IsPassword).unwrap_or(false);
        let patterns = PatternSet {
            invoke: b(UIProperty::IsInvokePatternAvailable).unwrap_or(false),
            value: b(UIProperty::IsValuePatternAvailable).unwrap_or(false),
            toggle: b(UIProperty::IsTogglePatternAvailable).unwrap_or(false),
            selection_item: b(UIProperty::IsSelectionItemPatternAvailable).unwrap_or(false),
            expand_collapse: b(UIProperty::IsExpandCollapsePatternAvailable).unwrap_or(false),
            scroll: b(UIProperty::IsScrollPatternAvailable).unwrap_or(false),
            scroll_item: b(UIProperty::IsScrollItemPatternAvailable).unwrap_or(false),
            text: b(UIProperty::IsTextPatternAvailable).unwrap_or(false),
            legacy: b(UIProperty::IsLegacyIAccessiblePatternAvailable).unwrap_or(false),
        };
        UiNode {
            node_ref: None,
            kind,
            name: e.get_cached_name().unwrap_or_default(),
            // Never read a password field's value.
            value: if patterns.value && !is_password {
                s(UIProperty::ValueValue)
            } else {
                None
            },
            automation_id: e.get_cached_automation_id().ok().filter(|a| !a.is_empty()),
            rect,
            enabled: b(UIProperty::IsEnabled).unwrap_or(true),
            focused: b(UIProperty::HasKeyboardFocus).unwrap_or(false),
            offscreen: b(UIProperty::IsOffscreen).unwrap_or(false),
            is_password,
            read_only: b(UIProperty::ValueIsReadOnly).unwrap_or(false),
            patterns,
            toggled: if patterns.toggle {
                i(UIProperty::ToggleToggleState).and_then(|t| match t {
                    0 => Some(false),
                    1 => Some(true),
                    _ => None,
                })
            } else {
                None
            },
            expanded: if patterns.expand_collapse {
                i(UIProperty::ExpandCollapseExpandCollapseState).and_then(|t| match t {
                    0 => Some(false),
                    1 | 2 => Some(true),
                    _ => None,
                })
            } else {
                None
            },
            selected: if patterns.selection_item {
                b(UIProperty::SelectionItemIsSelected)
            } else {
                None
            },
            children: vec![],
            key: vec![],
        }
    }

    /// Walk the control view under `root` with cached properties.
    fn walk(
        &self,
        root: &UIElement,
        opts: SnapshotOpts,
    ) -> ScreenResult<(UiNode, Vec<UIElement>, bool, usize)> {
        let walker = self.auto.get_control_view_walker().map_err(fail)?;
        let mut elems: Vec<UIElement> = vec![];
        let mut truncated = false;
        let mut total = 0usize;
        #[allow(clippy::too_many_arguments)]
        fn go(
            st: &UiaState,
            w: &uiautomation::UITreeWalker,
            e: &UIElement,
            depth: usize,
            opts: SnapshotOpts,
            elems: &mut Vec<UIElement>,
            truncated: &mut bool,
            total: &mut usize,
        ) -> UiNode {
            let mut n = st.node(e);
            n.key = vec![elems.len() as i32];
            elems.push(e.clone());
            *total += 1;
            if depth >= opts.max_depth || (n.offscreen && depth > 0) || n.is_password {
                return n;
            }
            let mut child = w.get_first_child_build_cache(e, &st.cache).ok();
            while let Some(c) = child {
                if *total >= opts.max_nodes {
                    *truncated = true;
                    break;
                }
                // Skip anything from our own process (overlay over the target).
                let pid: Option<i32> = c
                    .get_cached_property_value(UIProperty::ProcessId)
                    .ok()
                    .and_then(|v| v.try_into().ok());
                if pid != Some(st.own_pid as i32) {
                    n.children
                        .push(go(st, w, &c, depth + 1, opts, elems, truncated, total));
                }
                child = w.get_next_sibling_build_cache(&c, &st.cache).ok();
            }
            n
        }
        let tree = go(
            self,
            &walker,
            root,
            0,
            opts,
            &mut elems,
            &mut truncated,
            &mut total,
        );
        Ok((tree, elems, truncated, total))
    }

    pub fn snapshot(&mut self, window: TargetWindow, opts: SnapshotOpts) -> ScreenResult<Snapshot> {
        let root = self.root(window.hwnd)?;
        let (mut tree, mut elems, mut truncated, mut total) = self.walk(&root, opts)?;
        // Chromium/Electron build their accessibility tree lazily on first query.
        if total < 6 && matches!(window.app_kind, AppKind::Browser { .. } | AppKind::Electron) {
            std::thread::sleep(Duration::from_millis(300));
            let root = self.root(window.hwnd)?;
            (tree, elems, truncated, total) = self.walk(&root, opts)?;
        }
        let mut refs = self.refs.lock().unwrap();
        let generation = refs.begin();
        self.elements.clear();
        assign_tree(&mut refs, &mut tree, window.hwnd);
        drop(refs);
        self.index_elements(&mut tree, &elems);
        Ok(Snapshot {
            generation,
            window,
            root: tree,
            truncated,
            node_count: total,
        })
    }

    /// Move live elements into the ref map; replace temp keys.
    fn index_elements(&mut self, n: &mut UiNode, elems: &[UIElement]) {
        if let (Some(r), Some(&k)) = (&n.node_ref, n.key.first())
            && let (Some(idx), Some(e)) = (r.index(), elems.get(k as usize))
        {
            self.elements.insert(idx, e.clone());
        }
        n.key.clear();
        for c in &mut n.children {
            self.index_elements(c, elems);
        }
    }

    pub fn find(&mut self, window: &TargetWindow, q: FindQuery) -> ScreenResult<Vec<UiNode>> {
        let root = self.root(window.hwnd)?;
        let (tree, elems, _, _) = self.walk(
            &root,
            SnapshotOpts {
                max_nodes: 4000,
                max_depth: 40,
            },
        )?;
        let mut hits: Vec<(UiNode, usize)> = vec![];
        tree.walk(&mut |n, _| {
            if hits.len() < q.limit.max(1) && !n.offscreen && q.matches(n) {
                hits.push((n.shallow(), n.key[0] as usize));
            }
        });
        let mut refs = self.refs.lock().unwrap();
        let mut out = vec![];
        for (mut n, k) in hits {
            let r = refs.assign(&mut n, window.hwnd);
            if let (Some(i), Some(e)) = (r.index(), elems.get(k)) {
                self.elements.insert(i, e.clone());
            }
            n.key.clear();
            out.push(n);
        }
        Ok(out)
    }

    /// The control at a screen point. Icons and labels inside a button answer
    /// for the button.
    pub fn element_at(&self, x: i32, y: i32) -> Option<UiNode> {
        let p = uiautomation::types::Point::new(x, y);
        let mut e = self
            .auto
            .element_from_point_build_cache(p, &self.cache)
            .ok()?;
        let walker = self.auto.get_control_view_walker().ok()?;
        for _ in 0..5 {
            let n = self.node(&e);
            if n.kind.is_interactive() {
                return Some(n);
            }
            e = walker.get_parent_build_cache(&e, &self.cache).ok()?;
        }
        None
    }

    fn element(&self, r: &NodeRef) -> ScreenResult<(UIElement, UiNode)> {
        let entry = self.refs.lock().unwrap().resolve(r)?.clone();
        let e = r
            .index()
            .and_then(|i| self.elements.get(&i))
            .cloned()
            .ok_or_else(|| ScreenError::StaleRef(r.0.clone()))?;
        // Still alive?
        if e.get_control_type().is_err() {
            return Err(ScreenError::StaleRef(r.0.clone()));
        }
        Ok((e, entry.node))
    }

    pub fn read_text(&self, r: &NodeRef, max: usize) -> ScreenResult<String> {
        let (e, node) = self.element(r)?;
        if node.is_password || e.is_password().unwrap_or(false) {
            return Err(ScreenError::Failed("password fields are never read".into()));
        }
        if let Ok(tp) = e.get_pattern::<UITextPattern>()
            && let Ok(range) = tp.get_document_range()
            && let Ok(t) = range.get_text(max as i32)
            && !t.is_empty()
        {
            return Ok(t);
        }
        if let Ok(vp) = e.get_pattern::<UIValuePattern>()
            && let Ok(v) = vp.get_value()
            && !v.is_empty()
        {
            return Ok(v.chars().take(max).collect());
        }
        // Concatenate descendant text.
        let mut out = e.get_name().unwrap_or_default();
        if let Ok(cond) = self.auto.create_true_condition()
            && let Ok(all) = e.find_all(TreeScope::Descendants, &cond)
        {
            for c in all.iter().take(2000) {
                if out.len() >= max {
                    break;
                }
                if let Ok(n) = c.get_name()
                    && !n.is_empty()
                {
                    out.push('\n');
                    out.push_str(&n);
                }
            }
        }
        Ok(out.chars().take(max).collect())
    }

    /// Focused element, selection and browser URL for the overlay.
    pub fn context(
        &mut self,
        mut window: TargetWindow,
        opts: CaptureOpts,
    ) -> ScreenResult<ContextBundle> {
        if let AppKind::Browser { url } = &mut window.app_kind {
            *url = self.browser_url(window.hwnd);
        }
        let mut b = ContextBundle::new(window.clone());
        let Ok(f) = self.auto.get_focused_element() else {
            return Ok(b);
        };
        let fpid = f.get_process_id().unwrap_or(0);
        if fpid != window.pid && fpid != pid_of(hwnd(window.hwnd)).0 {
            return Ok(b);
        }
        let mut node = UiNode::new(
            f.get_control_type().map(kind_of).unwrap_or_default(),
            f.get_name().unwrap_or_default(),
        );
        node.focused = true;
        node.is_password = f.is_password().unwrap_or(false);
        node.automation_id = f.get_automation_id().ok().filter(|a| !a.is_empty());
        if let Ok(r) = f.get_bounding_rectangle() {
            node.rect = Rect::new(
                r.get_left(),
                r.get_top(),
                r.get_right() - r.get_left(),
                r.get_bottom() - r.get_top(),
            );
        }
        b.focused = Some(node.clone());
        if node.is_password {
            b.notes
                .push("The focused field is a password field; nothing was read.".into());
            return Ok(b);
        }
        if !opts.selection {
            return Ok(b);
        }
        let value = f.get_pattern::<UIValuePattern>().ok();
        let read_only = value.as_ref().map(|v| v.is_readonly().unwrap_or(true));
        let editable_kind = matches!(
            node.kind,
            ControlKind::Edit | ControlKind::Document | ControlKind::ComboBox
        );
        let editable = editable_kind && read_only != Some(true);
        if let Ok(tp) = f.get_pattern::<UITextPattern>()
            && let Ok(ranges) = tp.get_selection()
        {
            let mut text = String::new();
            for r in ranges {
                if let Ok(t) = r.get_text((opts.max_selection_chars + 1) as i32) {
                    if !text.is_empty() && !t.is_empty() {
                        text.push('\n');
                    }
                    text.push_str(&t);
                }
            }
            if !text.is_empty() {
                let truncated = text.chars().count() > opts.max_selection_chars;
                let text: String = text.chars().take(opts.max_selection_chars).collect();
                let whole = value
                    .as_ref()
                    .and_then(|v| v.get_value().ok())
                    .is_some_and(|v| v == text);
                b.selection = Some(Selection {
                    text,
                    source: SelectionSource::UiaTextPattern,
                    editable,
                    whole_value: whole,
                    truncated,
                    caret_rect: caret_rect(hwnd(window.hwnd)).or(Some(node.rect)),
                });
            }
        }
        if b.selection.is_none()
            && let Some((text, whole)) = super::foreground::edit_selection(hwnd(window.hwnd))
        {
            // Classic Edit/RichEdit control whose TextPattern selection came back empty.
            let truncated = text.chars().count() > opts.max_selection_chars;
            b.selection = Some(Selection {
                text: text.chars().take(opts.max_selection_chars).collect(),
                source: SelectionSource::EditControl,
                editable: editable_kind && !node.read_only,
                whole_value: whole,
                truncated,
                caret_rect: caret_rect(hwnd(window.hwnd)).or(Some(node.rect)),
            });
        }
        tracing::debug!(
            text_pattern = f.get_pattern::<UITextPattern>().is_ok(),
            value_pattern = value.is_some(),
            source = ?b.selection.as_ref().map(|s| s.source),
            "sky.selection"
        );
        if b.selection.is_none() {
            // Record editability so the clipboard fallback can use it.
            b.focused.as_mut().unwrap().read_only = !editable;
        }
        Ok(b)
    }

    fn browser_url(&self, h: u64) -> Option<String> {
        let root = self.root(h).ok()?;
        let a = &self.auto;
        let edit = a
            .create_property_condition(
                UIProperty::ControlType,
                Variant::from(ControlType::Edit as i32),
                None,
            )
            .ok()?;
        let names = [
            ("Address and search bar", UIProperty::Name),
            ("Address bar", UIProperty::Name),
            ("urlbar-input", UIProperty::AutomationId),
            ("Search or enter address", UIProperty::Name),
        ];
        let mut any: Option<uiautomation::core::UICondition> = None;
        for (v, p) in names {
            let c = a
                .create_property_condition(p, Variant::from(v), None)
                .ok()?;
            any = Some(match any {
                None => c,
                Some(prev) => a.create_or_condition(prev, c).ok()?,
            });
        }
        let cond = a.create_and_condition(edit, any?).ok()?;
        let bar = root.find_first(TreeScope::Descendants, &cond).ok()?;
        let v = bar.get_pattern::<UIValuePattern>().ok()?.get_value().ok()?;
        let v = v.trim().to_string();
        (!v.is_empty()).then_some(v)
    }

    // -------------------------------------------------------------- acting

    pub fn rect_of(&self, r: &NodeRef) -> Option<Rect> {
        let (e, _) = self.element(r).ok()?;
        let b = e.get_bounding_rectangle().ok()?;
        Some(Rect::new(
            b.get_left(),
            b.get_top(),
            b.get_right() - b.get_left(),
            b.get_bottom() - b.get_top(),
        ))
    }

    pub fn act(
        &self,
        window: &TargetWindow,
        r: &NodeRef,
        action: UiAction,
    ) -> ScreenResult<ActionOutcome> {
        let (e, node) = self.element(r)?;
        if !e.is_enabled().unwrap_or(true) {
            return Err(ScreenError::Failed(format!("{r} is disabled")));
        }
        let method: String = match action {
            UiAction::Click => self.click(&e)?,
            UiAction::SetText { text, mode } => {
                if node.is_password || e.is_password().unwrap_or(false) {
                    return Err(ScreenError::Failed(
                        "WinAssist never types into password fields".into(),
                    ));
                }
                self.set_text(window, &e, &text, mode)?
            }
            UiAction::Toggle { on } => {
                let t = e
                    .get_pattern::<UITogglePattern>()
                    .map_err(|_| ScreenError::Failed(format!("{r} can't be toggled")))?;
                for _ in 0..3 {
                    let state = t.get_toggle_state().map_err(fail)?;
                    if (state == ToggleState::On) == on {
                        break;
                    }
                    t.toggle().map_err(fail)?;
                }
                "toggle".into()
            }
            UiAction::Select { option } => self.select(window, &e, &option)?,
            UiAction::Expand => {
                e.get_pattern::<UIExpandCollapsePattern>()
                    .map_err(fail)?
                    .expand()
                    .map_err(fail)?;
                "expand_collapse".into()
            }
            UiAction::Collapse => {
                e.get_pattern::<UIExpandCollapsePattern>()
                    .map_err(fail)?
                    .collapse()
                    .map_err(fail)?;
                "expand_collapse".into()
            }
            UiAction::Scroll { direction, amount } => self.scroll(&e, direction, amount)?,
            UiAction::Focus => {
                e.set_focus().map_err(fail)?;
                "focus".into()
            }
        };
        std::thread::sleep(Duration::from_millis(120));
        let focused_after = self.auto.get_focused_element().ok().map(|f| {
            let mut n = UiNode::new(
                f.get_control_type().map(kind_of).unwrap_or_default(),
                f.get_name().unwrap_or_default(),
            );
            n.focused = true;
            crate::outline::line(&n)
        });
        let title = super::foreground::window_info(hwnd(window.hwnd))
            .ok()
            .map(|w| w.title);
        let fg = super::foreground::foreground_hwnd();
        let new_windows = if super::foreground::raw(fg) != window.hwnd && pid_of(fg).0 == window.pid
        {
            super::foreground::window_info(fg)
                .ok()
                .map(|w| vec![w.title])
                .unwrap_or_default()
        } else {
            vec![]
        };
        Ok(ActionOutcome {
            ok: true,
            method,
            focused_after,
            window_title_after: title,
            new_windows,
            note: None,
        })
    }

    fn click(&self, e: &UIElement) -> ScreenResult<String> {
        if let Ok(p) = e.get_pattern::<UIInvokePattern>()
            && p.invoke().is_ok()
        {
            return Ok("invoke".into());
        }
        if let Ok(p) = e.get_pattern::<UITogglePattern>()
            && p.toggle().is_ok()
        {
            return Ok("toggle".into());
        }
        if let Ok(p) = e.get_pattern::<UISelectionItemPattern>()
            && p.select().is_ok()
        {
            return Ok("selection_item".into());
        }
        if let Ok(p) = e.get_pattern::<UIExpandCollapsePattern>() {
            let st = p.get_state().unwrap_or(ExpandCollapseState::LeafNode);
            let r = if st == ExpandCollapseState::Expanded {
                p.collapse()
            } else {
                p.expand()
            };
            if r.is_ok() {
                return Ok("expand_collapse".into());
            }
        }
        if let Ok(p) = e.get_pattern::<UILegacyIAccessiblePattern>()
            && p.do_default_action().is_ok()
        {
            return Ok("legacy_default_action".into());
        }
        // Last resort: a real click at the element's center (the element was
        // already classified and, if risky, approved).
        let b = e.get_bounding_rectangle().map_err(fail)?;
        let (x, y) = (
            (b.get_left() + b.get_right()) / 2,
            (b.get_top() + b.get_bottom()) / 2,
        );
        let _aside = super::foreground::StepAside::start();
        input::click(x, y, MouseButton::Left, false)?;
        Ok("mouse_click_center".into())
    }

    fn set_text(
        &self,
        window: &TargetWindow,
        e: &UIElement,
        text: &str,
        mode: SetTextMode,
    ) -> ScreenResult<String> {
        if let Ok(v) = e.get_pattern::<UIValuePattern>()
            && !v.is_readonly().unwrap_or(true)
        {
            let new = match mode {
                SetTextMode::Replace => text.to_string(),
                SetTextMode::Append => format!("{}{}", v.get_value().unwrap_or_default(), text),
            };
            if v.set_value(&new).is_ok() {
                return Ok("value".into());
            }
        }
        // Keyboard fallback: focus, select all (or go to end), paste.
        super::foreground::focus(hwnd(window.hwnd))?;
        super::foreground::verify_foreground(window)?;
        e.set_focus().map_err(fail)?;
        match mode {
            SetTextMode::Replace => input::ctrl('A')?,
            SetTextMode::Append => {
                input::chord(&crate::keys::KeyCombo::parse("Ctrl+End").expect("valid"))?
            }
        }
        paste(text)?;
        Ok("paste".into())
    }

    fn select(&self, window: &TargetWindow, e: &UIElement, option: &str) -> ScreenResult<String> {
        if let Ok(p) = e.get_pattern::<UISelectionItemPattern>()
            && e.get_name().is_ok_and(|n| n.eq_ignore_ascii_case(option))
        {
            p.select().map_err(fail)?;
            return Ok("selection_item".into());
        }
        let ec = e.get_pattern::<UIExpandCollapsePattern>().ok();
        if let Some(ec) = &ec {
            let _ = ec.expand();
            std::thread::sleep(Duration::from_millis(200));
        }
        let cond = self
            .auto
            .create_property_condition(
                UIProperty::Name,
                Variant::from(option),
                Some(uiautomation::types::PropertyConditionFlags::IgnoreCase),
            )
            .map_err(fail)?;
        // The drop-down list may be a child of the combobox or a separate popup.
        let item = e.find_first(TreeScope::Descendants, &cond).or_else(|_| {
            self.root(window.hwnd)
                .and_then(|r| r.find_first(TreeScope::Descendants, &cond).map_err(fail))
        });
        if let Ok(item) = item {
            let done = item
                .get_pattern::<UISelectionItemPattern>()
                .and_then(|p| p.select())
                .or_else(|_| {
                    item.get_pattern::<UIInvokePattern>()
                        .and_then(|p| p.invoke())
                });
            if done.is_ok() {
                if let Some(ec) = &ec {
                    let _ = ec.collapse();
                }
                return Ok("selection_item".into());
            }
        }
        if let Ok(v) = e.get_pattern::<UIValuePattern>()
            && !v.is_readonly().unwrap_or(true)
            && v.set_value(option).is_ok()
        {
            return Ok("value".into());
        }
        if let Some(ec) = &ec {
            let _ = ec.collapse();
        }
        Err(ScreenError::Failed(format!(
            "no option named \"{option}\" found; take a snapshot after expanding the list"
        )))
    }

    fn scroll(&self, e: &UIElement, dir: ScrollDirection, amount: u32) -> ScreenResult<String> {
        if let Ok(p) = e.get_pattern::<UIScrollPattern>() {
            let (h, v) = match dir {
                ScrollDirection::Up => (ScrollAmount::NoAmount, ScrollAmount::LargeDecrement),
                ScrollDirection::Down => (ScrollAmount::NoAmount, ScrollAmount::LargeIncrement),
                ScrollDirection::Left => (ScrollAmount::LargeDecrement, ScrollAmount::NoAmount),
                ScrollDirection::Right => (ScrollAmount::LargeIncrement, ScrollAmount::NoAmount),
            };
            for _ in 0..amount {
                p.scroll(h, v).map_err(fail)?;
            }
            return Ok("scroll".into());
        }
        if let Ok(p) = e.get_pattern::<UIScrollItemPattern>()
            && p.scroll_into_view().is_ok()
        {
            return Ok("scroll_into_view".into());
        }
        let b = e.get_bounding_rectangle().map_err(fail)?;
        let (x, y) = (
            (b.get_left() + b.get_right()) / 2,
            (b.get_top() + b.get_bottom()) / 2,
        );
        let notches = 3
            * amount as i32
            * if matches!(dir, ScrollDirection::Up | ScrollDirection::Left) {
                -1
            } else {
                1
            };
        let _aside = super::foreground::StepAside::start();
        input::wheel(x, y, notches)?;
        Ok("wheel".into())
    }

    /// Re-read the focused element's text to verify a replace.
    pub fn focused_text(&self, max: usize) -> Option<String> {
        let f = self.auto.get_focused_element().ok()?;
        if f.is_password().unwrap_or(true) {
            return None;
        }
        if let Ok(tp) = f.get_pattern::<UITextPattern>()
            && let Ok(r) = tp.get_document_range()
            && let Ok(t) = r.get_text(max as i32)
        {
            return Some(t);
        }
        f.get_pattern::<UIValuePattern>().ok()?.get_value().ok()
    }

    /// Set the focused element's whole value (full-field replace).
    pub fn set_focused_value(&self, text: &str) -> bool {
        let Ok(f) = self.auto.get_focused_element() else {
            return false;
        };
        if f.is_password().unwrap_or(true) {
            return false;
        }
        f.get_pattern::<UIValuePattern>()
            .is_ok_and(|v| !v.is_readonly().unwrap_or(true) && v.set_value(text).is_ok())
    }
}

/// Put `text` on the clipboard (transiently), Ctrl+V, restore the clipboard.
pub fn paste(text: &str) -> ScreenResult<()> {
    let saved = clipboard::save().ok();
    clipboard::set_text(text, true)?;
    input::release_modifiers(Duration::from_millis(500));
    input::ctrl('V')?;
    // Some apps read the clipboard lazily after the keystroke.
    std::thread::sleep(Duration::from_millis(400));
    if let Some(s) = saved {
        let _ = clipboard::restore(&s);
    }
    Ok(())
}

pub fn kind_of(c: ControlType) -> ControlKind {
    use ControlKind as K;
    match c {
        ControlType::Button => K::Button,
        ControlType::Calendar => K::Calendar,
        ControlType::CheckBox => K::CheckBox,
        ControlType::ComboBox => K::ComboBox,
        ControlType::Edit => K::Edit,
        ControlType::Hyperlink => K::Hyperlink,
        ControlType::Image => K::Image,
        ControlType::ListItem => K::ListItem,
        ControlType::List => K::List,
        ControlType::Menu => K::Menu,
        ControlType::MenuBar => K::MenuBar,
        ControlType::MenuItem => K::MenuItem,
        ControlType::ProgressBar => K::ProgressBar,
        ControlType::RadioButton => K::RadioButton,
        ControlType::ScrollBar => K::ScrollBar,
        ControlType::Slider => K::Slider,
        ControlType::Spinner => K::Spinner,
        ControlType::StatusBar => K::StatusBar,
        ControlType::Tab => K::Tab,
        ControlType::TabItem => K::TabItem,
        ControlType::Text => K::Text,
        ControlType::ToolBar => K::ToolBar,
        ControlType::ToolTip => K::ToolTip,
        ControlType::Tree => K::Tree,
        ControlType::TreeItem => K::TreeItem,
        ControlType::Custom => K::Custom,
        ControlType::Group => K::Group,
        ControlType::Thumb => K::Thumb,
        ControlType::DataGrid => K::DataGrid,
        ControlType::DataItem => K::DataItem,
        ControlType::Document => K::Document,
        ControlType::SplitButton => K::SplitButton,
        ControlType::Window => K::Window,
        ControlType::Pane => K::Pane,
        ControlType::Header => K::Header,
        ControlType::HeaderItem => K::HeaderItem,
        ControlType::Table => K::Table,
        ControlType::TitleBar => K::TitleBar,
        ControlType::Separator => K::Separator,
        ControlType::AppBar => K::AppBar,
        _ => K::Unknown,
    }
}
