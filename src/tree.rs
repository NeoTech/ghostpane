//! The pane tree: pure geometry, no Win32. Each monitor owns one tree.

use serde_json::{json, Value};

pub type PaneId = u32;

/// No split or resize may leave a pane narrower or shorter than this.
pub const MIN_PANE: i32 = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl Rect {
    pub const fn new(l: i32, t: i32, r: i32, b: i32) -> Self {
        Self { l, t, r, b }
    }
    pub fn w(&self) -> i32 {
        self.r - self.l
    }
    pub fn h(&self) -> i32 {
        self.b - self.t
    }
    pub fn center(&self) -> (i32, i32) {
        (self.l + self.w() / 2, self.t + self.h() / 2)
    }
    pub fn contains(&self, (x, y): (i32, i32)) -> bool {
        x >= self.l && x < self.r && y >= self.t && y < self.b
    }
    pub fn inset(&self, by: i32) -> Self {
        Self::new(self.l + by, self.t + by, self.r - by, self.b - by)
    }
    fn edge(&self, dir: Dir) -> i32 {
        match dir {
            Dir::Left => self.l,
            Dir::Right => self.r,
            Dir::Up => self.t,
            Dir::Down => self.b,
        }
    }
}

/// `Columns` puts panes side by side (a vertical divider), `Rows` stacks them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Columns,
    Rows,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

impl Dir {
    fn axis(self) -> Axis {
        match self {
            Dir::Left | Dir::Right => Axis::Columns,
            Dir::Up | Dir::Down => Axis::Rows,
        }
    }
    fn forward(self) -> bool {
        matches!(self, Dir::Right | Dir::Down)
    }
}

enum Node {
    Leaf(PaneId),
    Split { axis: Axis, ratio: f64, a: Box<Node>, b: Box<Node> },
}

fn cut(area: Rect, axis: Axis, ratio: f64) -> (Rect, Rect) {
    match axis {
        Axis::Columns => {
            let x = area.l + (area.w() as f64 * ratio).round() as i32;
            (Rect { r: x, ..area }, Rect { l: x, ..area })
        }
        Axis::Rows => {
            let y = area.t + (area.h() as f64 * ratio).round() as i32;
            (Rect { b: y, ..area }, Rect { t: y, ..area })
        }
    }
}

impl Node {
    fn contains(&self, id: PaneId) -> bool {
        match self {
            Node::Leaf(x) => *x == id,
            Node::Split { a, b, .. } => a.contains(id) || b.contains(id),
        }
    }

    fn first(&self) -> PaneId {
        match self {
            Node::Leaf(x) => *x,
            Node::Split { a, .. } => a.first(),
        }
    }

    fn layout(&self, area: Rect, out: &mut Vec<(PaneId, Rect)>) {
        match self {
            Node::Leaf(id) => out.push((*id, area)),
            Node::Split { axis, ratio, a, b } => {
                let (ra, rb) = cut(area, *axis, *ratio);
                a.layout(ra, out);
                b.layout(rb, out);
            }
        }
    }

    fn to_json(&self) -> Value {
        match self {
            Node::Leaf(id) => json!(id),
            Node::Split { axis, ratio, a, b } => {
                let name = if *axis == Axis::Columns { "columns" } else { "rows" };
                json!({ "split": name, "at": ratio, "panes": [a.to_json(), b.to_json()] })
            }
        }
    }

    fn from_json(v: &Value) -> Option<Self> {
        if let Some(id) = v.as_u64() {
            return Some(Node::Leaf(id.try_into().ok().filter(|&id| id < PaneId::MAX)?));
        }
        let axis = match v["split"].as_str()? {
            "columns" => Axis::Columns,
            "rows" => Axis::Rows,
            _ => return None,
        };
        Some(Node::Split {
            axis,
            ratio: v["at"].as_f64().filter(|r| (0.0..=1.0).contains(r))?,
            a: Box::new(Self::from_json(&v["panes"][0])?),
            b: Box::new(Self::from_json(&v["panes"][1])?),
        })
    }

    fn split(&mut self, id: PaneId, axis: Axis, new: PaneId) -> bool {
        match self {
            Node::Leaf(x) if *x == id => {
                *self = Node::Split {
                    axis,
                    ratio: 0.5,
                    a: Box::new(Node::Leaf(id)),
                    b: Box::new(Node::Leaf(new)),
                };
                true
            }
            Node::Leaf(_) => false,
            Node::Split { a, b, .. } => a.split(id, axis, new) || b.split(id, axis, new),
        }
    }

    fn remove(&mut self, id: PaneId) -> Option<PaneId> {
        let Node::Split { a, b, .. } = self else { return None };
        let survivor = if matches!(**a, Node::Leaf(x) if x == id) {
            b
        } else if matches!(**b, Node::Leaf(x) if x == id) {
            a
        } else {
            return a.remove(id).or_else(|| b.remove(id));
        };
        let survivor = std::mem::replace(&mut **survivor, Node::Leaf(id));
        *self = survivor;
        Some(self.first())
    }

    fn set_edge(&mut self, id: PaneId, dir: Dir, pos: i32, area: Rect) -> bool {
        let Node::Split { axis, ratio, a, b } = self else { return false };
        let (ra, rb) = cut(area, *axis, *ratio);
        let in_a = a.contains(id);
        if !in_a && !b.contains(id) {
            return false;
        }
        // The divider nearest the pane wins, so look in the child first.
        let done = if in_a { a.set_edge(id, dir, pos, ra) } else { b.set_edge(id, dir, pos, rb) };
        if done {
            return true;
        }
        if *axis != dir.axis() || in_a != dir.forward() {
            return false;
        }
        let (start, len) = match axis {
            Axis::Columns => (area.l, area.w()),
            Axis::Rows => (area.t, area.h()),
        };
        if len > 2 * MIN_PANE {
            let at = (pos - start).clamp(MIN_PANE, len - MIN_PANE);
            *ratio = at as f64 / len as f64;
        }
        true
    }
}

pub struct Tree {
    root: Node,
}

impl Tree {
    pub fn new(id: PaneId) -> Self {
        Self { root: Node::Leaf(id) }
    }

    pub fn to_json(&self) -> Value {
        self.root.to_json()
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        Some(Self { root: Node::from_json(v)? })
    }

    /// Puts trees next to or below each other, sized by their weights.
    pub fn join(axis: Axis, parts: Vec<(u32, Tree)>) -> Self {
        let mut total: u32 = parts.iter().map(|p| p.0).sum();
        let mut parts = parts.into_iter();
        let mut done = Vec::new();
        let last = loop {
            let (weight, tree) = parts.next().expect("join needs at least one tree");
            if parts.len() == 0 {
                break tree.root;
            }
            done.push((weight as f64 / total as f64, tree.root));
            total -= weight;
        };
        let root = done.into_iter().rev().fold(last, |rest, (ratio, first)| Node::Split {
            axis,
            ratio,
            a: Box::new(first),
            b: Box::new(rest),
        });
        Self { root }
    }

    pub fn contains(&self, id: PaneId) -> bool {
        self.root.contains(id)
    }

    pub fn layout(&self, area: Rect) -> Vec<(PaneId, Rect)> {
        let mut out = Vec::new();
        self.root.layout(area, &mut out);
        out
    }

    /// Halves pane `id`; it keeps the left/top half and `new` gets the other.
    pub fn split(&mut self, id: PaneId, axis: Axis, new: PaneId) -> bool {
        self.root.split(id, axis, new)
    }

    /// Removes a pane, giving its space to its sibling. Returns a pane from that
    /// sibling, or None when `id` is the only pane (which is never removed).
    pub fn remove(&mut self, id: PaneId) -> Option<PaneId> {
        self.root.remove(id)
    }

    /// Moves one edge of a pane to `pos`. False if that edge is the screen edge.
    pub fn set_edge(&mut self, id: PaneId, dir: Dir, pos: i32, area: Rect) -> bool {
        self.root.set_edge(id, dir, pos, area)
    }

    /// tmux's resize-pane: push the pane's right/bottom divider in `dir`, or its
    /// left/top one if the pane touches the right/bottom of the screen.
    pub fn nudge(&mut self, id: PaneId, dir: Dir, step: i32, area: Rect) -> bool {
        let Some((_, rect)) = self.layout(area).into_iter().find(|(p, _)| *p == id) else {
            return false;
        };
        let delta = if dir.forward() { step } else { -step };
        let (far, near) = match dir.axis() {
            Axis::Columns => (Dir::Right, Dir::Left),
            Axis::Rows => (Dir::Down, Dir::Up),
        };
        self.set_edge(id, far, rect.edge(far) + delta, area)
            || self.set_edge(id, near, rect.edge(near) + delta, area)
    }
}

/// The closest pane in a direction, preferring the longest shared edge.
pub fn neighbor(panes: &[(PaneId, Rect)], from: PaneId, dir: Dir) -> Option<PaneId> {
    let f = panes.iter().find(|(id, _)| *id == from)?.1;
    panes
        .iter()
        .filter(|(id, _)| *id != from)
        .filter_map(|(id, c)| {
            let distance = match dir {
                Dir::Left => f.l - c.r,
                Dir::Right => c.l - f.r,
                Dir::Up => f.t - c.b,
                Dir::Down => c.t - f.b,
            };
            let overlap = match dir.axis() {
                Axis::Columns => f.b.min(c.b) - f.t.max(c.t),
                Axis::Rows => f.r.min(c.r) - f.l.max(c.l),
            };
            (distance >= 0 && overlap > 0).then_some((distance, -overlap, *id))
        })
        .min()
        .map(|(_, _, id)| id)
}

#[cfg(test)]
mod tests {
    use super::*;
    const AREA: Rect = Rect::new(0, 0, 1000, 800);

    /// 1 | 2
    ///   | 3
    fn three() -> Tree {
        let mut t = Tree::new(1);
        assert!(t.split(1, Axis::Columns, 2));
        assert!(t.split(2, Axis::Rows, 3));
        t
    }
    fn rect(t: &Tree, id: PaneId) -> Rect {
        t.layout(AREA).into_iter().find(|p| p.0 == id).unwrap().1
    }

    #[test]
    fn splits_tile_the_area() {
        let t = three();
        assert_eq!(rect(&t, 1), Rect::new(0, 0, 500, 800));
        assert_eq!(rect(&t, 2), Rect::new(500, 0, 1000, 400));
        assert_eq!(rect(&t, 3), Rect::new(500, 400, 1000, 800));
        assert!(!three().split(99, Axis::Rows, 4));
    }

    #[test]
    fn remove_gives_space_to_sibling() {
        let mut t = three();
        assert_eq!(t.remove(1), Some(2));
        assert_eq!(rect(&t, 2), Rect::new(0, 0, 1000, 400));
        assert_eq!(t.remove(2), Some(3));
        assert_eq!(rect(&t, 3), AREA);
        assert_eq!(t.remove(3), None);
        assert!(t.contains(3));
    }

    #[test]
    fn neighbors() {
        let p = three().layout(AREA);
        assert_eq!(neighbor(&p, 2, Dir::Left), Some(1));
        assert_eq!(neighbor(&p, 3, Dir::Left), Some(1));
        assert_eq!(neighbor(&p, 2, Dir::Down), Some(3));
        assert_eq!(neighbor(&p, 1, Dir::Up), None);
        assert!(neighbor(&p, 1, Dir::Right).is_some());
        // Another monitor, across a gap.
        let two = [(1, AREA), (2, Rect::new(1010, 100, 2000, 900))];
        assert_eq!(neighbor(&two, 1, Dir::Right), Some(2));
    }

    #[test]
    fn edges_move_the_nearest_divider() {
        let mut t = three();
        assert!(t.set_edge(3, Dir::Up, 200, AREA));
        assert!(t.set_edge(3, Dir::Left, 300, AREA));
        assert_eq!(rect(&t, 3), Rect::new(300, 200, 1000, 800));
        assert_eq!(rect(&t, 1), Rect::new(0, 0, 300, 800));
        assert!(!t.set_edge(3, Dir::Right, 900, AREA));
        assert!(t.set_edge(1, Dir::Right, 5, AREA));
        assert_eq!(rect(&t, 1).w(), MIN_PANE);
    }

    #[test]
    fn nudge_works_from_both_sides() {
        let mut t = three();
        assert!(t.nudge(1, Dir::Right, 50, AREA));
        assert_eq!(rect(&t, 1).r, 550);
        assert!(t.nudge(3, Dir::Left, 100, AREA));
        assert_eq!(rect(&t, 1).r, 450);
        assert!(!Tree::new(1).nudge(1, Dir::Left, 10, AREA));
    }

    #[test]
    fn survives_saving() {
        let mut t = Tree::new(1);
        t.split(1, Axis::Columns, 2);
        t.split(2, Axis::Rows, 3);
        t.nudge(1, Dir::Right, 77, AREA);
        let back = Tree::from_json(&t.to_json()).unwrap();
        assert_eq!(back.layout(AREA), t.layout(AREA));
        for bad in ["null", "-1", "{}", r#"{"split":"rows","at":7,"panes":[1,2]}"#] {
            assert!(Tree::from_json(&serde_json::from_str(bad).unwrap()).is_none(), "{bad}");
        }
    }
}
