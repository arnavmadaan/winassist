//! Element refs (`e12`) for the model.
//!
//! Refs keep counting up across snapshots in a session: snapshot 1 hands out
//! e1–e40, snapshot 2 e41–e95, and so on. A ref from an older snapshot is then
//! unambiguously *stale* (never silently pointing at a different element),
//! and the model is told to take a new snapshot.

use assistant_core::screen::{ControlKind, NodeRef, Rect, ScreenError, UiNode};

#[derive(Debug, Clone)]
pub struct RefEntry {
    /// The element as it was when the ref was assigned (no children).
    pub node: UiNode,
    pub hwnd: u64,
    pub generation: u32,
}

#[derive(Debug, Default)]
pub struct RefTable {
    generation: u32,
    /// First ref number of the current generation.
    base: usize,
    next: usize,
    /// Entries of the current generation, index = ref number - base.
    entries: Vec<RefEntry>,
}

impl RefTable {
    pub fn new() -> Self {
        Self {
            generation: 0,
            base: 1,
            next: 1,
            entries: vec![],
        }
    }

    pub fn generation(&self) -> u32 {
        self.generation
    }

    /// Start a new snapshot: older refs become stale.
    pub fn begin(&mut self) -> u32 {
        self.generation += 1;
        self.base = self.next;
        self.entries.clear();
        self.generation
    }

    /// Give `node` a ref in the current generation (starting one if needed).
    pub fn assign(&mut self, node: &mut UiNode, hwnd: u64) -> NodeRef {
        if self.generation == 0 {
            self.begin();
        }
        let r = NodeRef::new(self.next);
        self.next += 1;
        node.node_ref = Some(r.clone());
        self.entries.push(RefEntry {
            node: node.shallow(),
            hwnd,
            generation: self.generation,
        });
        r
    }

    pub fn resolve(&self, r: &NodeRef) -> Result<&RefEntry, ScreenError> {
        let n = r
            .index()
            .ok_or_else(|| ScreenError::UnknownRef(r.0.clone()))?;
        if n < self.base {
            return Err(ScreenError::StaleRef(r.0.clone()));
        }
        self.entries
            .get(n - self.base)
            .ok_or_else(|| ScreenError::UnknownRef(r.0.clone()))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Should this node get a ref in an outline? Everything except unnamed or
/// purely structural containers.
pub fn wants_ref(n: &UiNode) -> bool {
    !n.kind.is_container() || n.patterns.invoke || n.patterns.toggle || n.patterns.value
}

/// A big empty area you point at instead of reading: a drawing canvas, a map, a
/// game. It has no children and often no name, so nothing else gives it away.
pub fn is_surface(n: &UiNode, window: Rect) -> bool {
    let area = |r: Rect| r.w.max(0) as i64 * r.h.max(0) as i64;
    (n.kind.is_container() || matches!(n.kind, ControlKind::Image | ControlKind::Document))
        && n.children.is_empty()
        && !n.offscreen
        && !window.is_empty()
        && area(n.rect.intersect(&window)) * 100 >= area(window) * 15
}

/// Assign refs to every node of a fresh snapshot tree in document order.
pub fn assign_tree(table: &mut RefTable, root: &mut UiNode, hwnd: u64) {
    fn go(t: &mut RefTable, n: &mut UiNode, hwnd: u64, window: Rect) {
        if wants_ref(n) || is_surface(n, window) {
            t.assign(n, hwnd);
        }
        for c in &mut n.children {
            go(t, c, hwnd, window);
        }
    }
    let window = root.rect;
    go(table, root, hwnd, window)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_canvas_gets_a_ref() {
        let mut root = UiNode::new(ControlKind::Window, "Untitled - Paint");
        root.rect = Rect::new(0, 0, 1000, 800);
        let mut canvas = UiNode::new(ControlKind::Pane, "");
        canvas.rect = Rect::new(10, 150, 900, 600);
        let mut small = canvas.clone();
        small.rect = Rect::new(0, 0, 200, 100);
        root.children = vec![canvas, small];
        let mut t = RefTable::new();
        t.begin();
        assign_tree(&mut t, &mut root, 1);
        assert_eq!(root.children[0].node_ref, Some(NodeRef::new(1)));
        assert_eq!(root.children[1].node_ref, None);
    }

    #[test]
    fn generations_make_old_refs_stale() {
        let mut t = RefTable::new();
        t.begin();
        let mut a = UiNode::new(ControlKind::Button, "OK");
        let mut b = UiNode::new(ControlKind::Button, "Cancel");
        let ra = t.assign(&mut a, 1);
        let rb = t.assign(&mut b, 1);
        assert_eq!((ra.0.as_str(), rb.0.as_str()), ("e1", "e2"));
        assert_eq!(t.resolve(&rb).unwrap().node.name, "Cancel");

        t.begin();
        let mut c = UiNode::new(ControlKind::Edit, "Search");
        let rc = t.assign(&mut c, 1);
        assert_eq!(rc.0, "e3");
        assert!(matches!(t.resolve(&ra), Err(ScreenError::StaleRef(_))));
        assert!(matches!(
            t.resolve(&NodeRef("e9".into())),
            Err(ScreenError::UnknownRef(_))
        ));
        assert!(matches!(
            t.resolve(&NodeRef("button".into())),
            Err(ScreenError::UnknownRef(_))
        ));
        assert_eq!(t.generation(), 2);
    }

    #[test]
    fn assign_tree_skips_plain_containers() {
        let mut root = UiNode::new(ControlKind::Window, "App");
        let mut pane = UiNode::new(ControlKind::Pane, "");
        pane.children.push(UiNode::new(ControlKind::Button, "Go"));
        root.children.push(pane);
        let mut t = RefTable::new();
        t.begin();
        assign_tree(&mut t, &mut root, 7);
        assert_eq!(t.len(), 1);
        assert!(root.node_ref.is_none());
        assert_eq!(root.children[0].children[0].node_ref, Some(NodeRef::new(1)));
        assert_eq!(t.resolve(&NodeRef::new(1)).unwrap().hwnd, 7);
    }
}
