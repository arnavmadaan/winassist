//! Snapshot → compact text outline for the model.
//!
//! ```text
//! window "Settings" [win32: SystemSettings.exe]
//!   nav "Navigation"
//!     e3 listitem "System" selected
//!   e10 combobox "Choose your mode" value="Light" expandable
//!   e11 toggle "Transparency effects" on
//!   … 214 more nodes (truncated; use screen_find)
//! ```
//!
//! One line per meaningful node, indentation = depth. Unnamed containers are
//! hoisted away (their children move up). Long static text is cut and points
//! at `screen_read_text`. Long runs of list items are collapsed when the
//! outline is over its token budget.

use crate::redact::redact;
use assistant_core::screen::{ControlKind, Snapshot, TargetWindow, UiNode};

/// Default budget, in estimated tokens (≈ 4 characters each).
pub const DEFAULT_TOKEN_BUDGET: usize = 6_000;
const MAX_TEXT: usize = 200;
const MAX_VALUE: usize = 120;
/// Runs of similar siblings longer than this are collapsed in compact mode.
const COLLAPSE_RUN: usize = 8;

#[derive(Debug, Clone, Copy)]
pub struct OutlineOpts {
    pub token_budget: usize,
}

impl Default for OutlineOpts {
    fn default() -> Self {
        Self {
            token_budget: DEFAULT_TOKEN_BUDGET,
        }
    }
}

pub fn estimate_tokens(s: &str) -> usize {
    s.len().div_ceil(4)
}

/// Header line for a window.
pub fn window_line(w: &TargetWindow) -> String {
    format!(
        "window \"{}\" [{}: {}]",
        clean(&w.title, MAX_TEXT),
        w.app_kind.label(),
        w.process_name
    )
}

/// Render a snapshot within the budget.
pub fn render(s: &Snapshot, opts: OutlineOpts) -> String {
    let mut out = render_with(s, false);
    if estimate_tokens(&out) > opts.token_budget {
        out = render_with(s, true);
    }
    let budget_chars = opts.token_budget * 4;
    if out.len() > budget_chars {
        let mut kept = String::new();
        let mut dropped = 0usize;
        for line in out.lines() {
            if kept.len() + line.len() + 1 > budget_chars.saturating_sub(80) {
                dropped += 1;
            } else {
                kept.push_str(line);
                kept.push('\n');
            }
        }
        kept.push_str(&format!(
            "  … {dropped} more lines (truncated; use screen_find to look for something specific)\n"
        ));
        return kept;
    }
    if s.truncated {
        let shown = s.root.count();
        out.push_str(&format!(
            "  … more nodes not captured ({shown} shown; truncated; use screen_find)\n"
        ));
    }
    out
}

fn render_with(s: &Snapshot, compact: bool) -> String {
    let mut out = window_line(&s.window);
    out.push('\n');
    for c in &s.root.children {
        node(&mut out, c, 1, compact);
    }
    out
}

/// Render a list of nodes (from `screen_find`) one per line.
pub fn render_list(nodes: &[UiNode]) -> String {
    let mut out = String::new();
    for n in nodes {
        out.push_str(&line(n));
        out.push('\n');
    }
    out
}

fn hoisted(n: &UiNode) -> bool {
    n.kind.is_container() && n.name.trim().is_empty() && n.node_ref.is_none()
}

fn node(out: &mut String, n: &UiNode, depth: usize, compact: bool) {
    if n.offscreen {
        return;
    }
    let child_depth = if hoisted(n) {
        depth
    } else {
        // A Text child that only repeats its parent's name adds nothing.
        indent(out, depth);
        out.push_str(&line(n));
        out.push('\n');
        depth + 1
    };
    let kids: Vec<&UiNode> = n
        .children
        .iter()
        .filter(|c| !c.offscreen)
        .filter(|c| {
            !(c.kind == ControlKind::Text
                && c.children.is_empty()
                && c.name == n.name
                && !n.name.is_empty())
        })
        .collect();
    let mut i = 0;
    while i < kids.len() {
        let run = run_len(&kids[i..]);
        if compact && run > COLLAPSE_RUN {
            let first = kids[i];
            let last = kids[i + run - 1];
            node(out, first, child_depth, compact);
            indent(out, child_depth);
            let r = |n: &UiNode| n.node_ref.as_ref().map(|r| r.0.clone()).unwrap_or_default();
            out.push_str(&format!(
                "{}–{} {} ×{}: first \"{}\", last \"{}\" (collapsed; use screen_find)\n",
                r(kids[i + 1]),
                r(last),
                first.kind.label(),
                run - 1,
                clean(&kids[i + 1].name, 40),
                clean(&last.name, 40)
            ));
            i += run;
        } else {
            node(out, kids[i], child_depth, compact);
            i += 1;
        }
    }
}

/// Length of the run of same-kind leaf-ish siblings at the start of `kids`.
fn run_len(kids: &[&UiNode]) -> usize {
    let k = kids[0].kind;
    if !matches!(
        k,
        ControlKind::ListItem
            | ControlKind::TreeItem
            | ControlKind::DataItem
            | ControlKind::MenuItem
            | ControlKind::Hyperlink
            | ControlKind::Text
    ) {
        return 1;
    }
    kids.iter().take_while(|c| c.kind == k).count()
}

fn indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

/// One outline line for a node (no indentation, no newline).
pub fn line(n: &UiNode) -> String {
    let mut s = String::new();
    if let Some(r) = &n.node_ref {
        s.push_str(&r.0);
        s.push(' ');
    }
    let label = if n.kind == ControlKind::Button && n.patterns.toggle {
        "toggle"
    } else {
        n.kind.label()
    };
    s.push_str(label);
    let max = if n.kind == ControlKind::Text {
        MAX_TEXT
    } else {
        100
    };
    let name = clean(&n.name, max);
    if !name.is_empty() {
        s.push_str(&format!(" \"{name}\""));
        if n.kind == ControlKind::Text && n.name.chars().count() > MAX_TEXT {
            s.push_str(&format!(
                " ({} chars; screen_read_text for all)",
                n.name.chars().count()
            ));
        }
    }
    if n.is_password {
        s.push_str(" value=«password field»");
    } else if let Some(v) = &n.value
        && !(v.is_empty() && !matches!(n.kind, ControlKind::Edit | ControlKind::ComboBox))
        && v != &n.name
    {
        let shown = clean(v, MAX_VALUE);
        s.push_str(&format!(" value=\"{shown}\""));
        if v.chars().count() > MAX_VALUE {
            s.push_str(" (truncated; screen_read_text for all)");
        }
    }
    match n.toggled {
        Some(true) => s.push_str(" on"),
        Some(false) => s.push_str(" off"),
        None => {}
    }
    if n.selected == Some(true) {
        s.push_str(" selected");
    }
    match n.expanded {
        Some(true) => s.push_str(" expanded"),
        Some(false) => s.push_str(" expandable"),
        None => {}
    }
    if n.focused {
        s.push_str(" focused");
    }
    if !n.enabled {
        s.push_str(" disabled");
    }
    if n.read_only && matches!(n.kind, ControlKind::Edit | ControlKind::Document) {
        s.push_str(" readonly");
    }
    // Somewhere to draw or point, see `refs::is_surface`. A toolbar's own
    // rectangle is not: Paint's "Brushes" group is an unnamed container too.
    if n.node_ref.is_some()
        && n.kind.is_container()
        && n.children.is_empty()
        && n.rect.w >= 150
        && n.rect.h >= 150
    {
        s.push_str(&format!(" open area {}x{}", n.rect.w, n.rect.h));
    }
    s
}

/// Single-line, redacted, length-capped, quote-safe text.
pub fn clean(s: &str, max: usize) -> String {
    let one_line: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let squeezed = one_line.split_whitespace().collect::<Vec<_>>().join(" ");
    let red = redact(&squeezed).text.replace('"', "'");
    if red.chars().count() > max {
        let cut: String = red.chars().take(max).collect();
        format!("{cut}…")
    } else {
        red
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::refs::{RefTable, assign_tree};
    use assistant_core::screen::{AppKind, NodeRef, Rect};

    fn settings_fixture() -> Snapshot {
        let json = include_str!("../tests/fixtures/settings.json");
        let mut root: UiNode = serde_json::from_str(json).unwrap();
        let mut t = RefTable::new();
        t.begin();
        assign_tree(&mut t, &mut root, 1);
        Snapshot {
            generation: 1,
            window: TargetWindow {
                hwnd: 1,
                pid: 2,
                process_name: "SystemSettings.exe".into(),
                title: "Settings".into(),
                rect: Rect::new(0, 0, 1200, 800),
                app_kind: AppKind::Uwp,
                ..Default::default()
            },
            node_count: root.count(),
            root,
            truncated: false,
        }
    }

    #[test]
    fn a_canvas_is_listed_as_an_open_area_and_a_toolbar_is_not() {
        // As in Paint: the canvas has a name, the "Brushes" group has none.
        let mut canvas = UiNode::new(ControlKind::Pane, "Using Rectangle tool on Canvas");
        canvas.rect = Rect::new(0, 200, 1152, 648);
        canvas.node_ref = Some(NodeRef::new(1));
        assert!(line(&canvas).ends_with("open area 1152x648"));
        let mut group = UiNode::new(ControlKind::ToolBar, "");
        group.rect = Rect::new(0, 0, 357, 189);
        group.node_ref = Some(NodeRef::new(2));
        group.children = vec![UiNode::new(ControlKind::Button, "Brushes")];
        assert!(!line(&group).contains("open area"));
    }

    #[test]
    fn settings_outline_golden() {
        let out = render(&settings_fixture(), OutlineOpts::default());
        // Windows checkouts may turn the fixture's line endings into CRLF.
        let expected = include_str!("../tests/fixtures/settings.outline.txt").replace("\r\n", "\n");
        assert_eq!(out, expected, "\n--- got ---\n{out}");
    }

    #[test]
    fn collapses_long_lists_over_budget() {
        let mut s = settings_fixture();
        let mut list = UiNode::new(ControlKind::List, "Messages");
        for i in 0..300 {
            list.children.push(UiNode::new(
                ControlKind::ListItem,
                format!("Message number {i} from someone"),
            ));
        }
        s.root.children.push(list);
        let mut t = RefTable::new();
        t.begin();
        assign_tree(&mut t, &mut s.root, 1);
        let out = render(&s, OutlineOpts { token_budget: 1500 });
        assert!(estimate_tokens(&out) <= 1500, "{}", estimate_tokens(&out));
        assert!(out.contains("listitem ×299"), "{out}");
        assert!(out.contains("Choose your mode"));
    }

    #[test]
    fn truncates_hard_when_still_over_budget() {
        let mut s = settings_fixture();
        for i in 0..400 {
            s.root
                .children
                .push(UiNode::new(ControlKind::Button, format!("Button {i}")));
        }
        let out = render(&s, OutlineOpts { token_budget: 500 });
        assert!(out.len() <= 2000 + 100);
        assert!(out.contains("more lines (truncated"));
    }

    #[test]
    fn line_details() {
        let mut n = UiNode::new(ControlKind::Edit, "API key");
        n.value = Some("sk-abcdefghijklmnopqrstuvwxyz123456".into());
        assert_eq!(line(&n), "edit \"API key\" value=\"«secret»\"");
        n.is_password = true;
        assert_eq!(line(&n), "edit \"API key\" value=«password field»");
        let mut t = UiNode::new(ControlKind::Text, "x".repeat(500));
        t.enabled = false;
        assert!(line(&t).contains("(500 chars; screen_read_text for all) disabled"));
        assert_eq!(clean("a\n\"b\"\t c", 10), "a 'b' c");
    }
}
