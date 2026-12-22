//! Ready-made pane layouts, and which window goes in which pane.

use crate::tree::{Axis, PaneId, Rect, Tree};

pub const MAX_COLUMNS: u32 = 6;
pub const MAX_ROWS: u32 = 4;

/// Sizes are relative to their neighbors.
pub enum Shape {
    Pane,
    Columns(&'static [(u32, Shape)]),
    Rows(&'static [(u32, Shape)]),
}
use Shape::{Columns, Pane, Rows};

const TWO_ROWS: Shape = Rows(&[(1, Pane), (1, Pane)]);

pub const PRESETS: &[(&str, Shape)] = &[
    ("main-left", Columns(&[(2, Pane), (1, TWO_ROWS)])),
    ("main-right", Columns(&[(1, TWO_ROWS), (2, Pane)])),
    ("main-top", Rows(&[(2, Pane), (1, Columns(&[(1, Pane), (1, Pane)]))])),
    ("center", Columns(&[(1, Pane), (2, Pane), (1, Pane)])),
    ("center-stacks", Columns(&[(1, TWO_ROWS), (2, Pane), (1, TWO_ROWS)])),
    ("main-three", Columns(&[(1, Pane), (1, Rows(&[(1, Pane), (1, Pane), (1, Pane)]))])),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pattern {
    /// Columns and rows of equal panes.
    Grid(u32, u32),
    /// Index into PRESETS.
    Preset(usize),
}

impl Pattern {
    /// Reads "3x2" or the name of a preset.
    pub fn parse(text: &str) -> Option<Self> {
        if let Some(i) = PRESETS.iter().position(|p| p.0 == text) {
            return Some(Self::Preset(i));
        }
        let (c, r) = text.split_once('x')?;
        let (c, r) = (c.parse().ok()?, r.parse().ok()?);
        let fits = (1..=MAX_COLUMNS).contains(&c) && (1..=MAX_ROWS).contains(&r);
        fits.then_some(Self::Grid(c, r))
    }

    pub fn tree(self, new_id: &mut impl FnMut() -> PaneId) -> Tree {
        match self {
            Self::Grid(columns, rows) => {
                let column = |new_id: &mut _| {
                    Tree::join(Axis::Rows, (0..rows).map(|_| (1, leaf(new_id))).collect())
                };
                Tree::join(Axis::Columns, (0..columns).map(|_| (1, column(new_id))).collect())
            }
            Self::Preset(i) => build(&PRESETS[i].1, new_id),
        }
    }

    pub fn panes(self) -> usize {
        self.layout(Rect::new(0, 0, 1000, 1000)).len()
    }

    pub fn layout(self, area: Rect) -> Vec<Rect> {
        self.tree(&mut || 0).layout(area).into_iter().map(|p| p.1).collect()
    }
}

fn leaf(new_id: &mut impl FnMut() -> PaneId) -> Tree {
    Tree::new(new_id())
}

fn build(shape: &Shape, new_id: &mut impl FnMut() -> PaneId) -> Tree {
    let (axis, parts) = match shape {
        Pane => return leaf(new_id),
        Columns(parts) => (Axis::Columns, parts),
        Rows(parts) => (Axis::Rows, parts),
    };
    Tree::join(axis, parts.iter().map(|(size, part)| (*size, build(part, new_id))).collect())
}

/// Gives every window a pane. `panes` come with their monitor; `windows` are the
/// centers of the windows, frontmost first, with the monitor they must stay on, if any.
/// Panes fill evenly, and each window takes the nearest of the emptiest ones, so the
/// frontmost windows end up as the visible tabs.
pub fn assign(
    panes: &[(PaneId, Rect, usize)],
    windows: &[((i32, i32), Option<usize>)],
) -> Vec<PaneId> {
    let mut count = vec![0; panes.len()];
    let choose = |((x, y), monitor): &((i32, i32), Option<usize>)| {
        let bound = monitor.filter(|m| panes.iter().any(|p| p.2 == *m));
        let nearest = (0..panes.len())
            .filter(|&i| bound.is_none_or(|m| panes[i].2 == m))
            .min_by_key(|&i| {
                let (cx, cy) = panes[i].1.center();
                let (dx, dy) = ((cx - x) as i64, (cy - y) as i64);
                (count[i], dx * dx + dy * dy)
            });
        let i = nearest.expect("there is always a pane");
        count[i] += 1;
        panes[i].0
    };
    windows.iter().map(choose).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_patterns() {
        assert_eq!(Pattern::parse("3x2"), Some(Pattern::Grid(3, 2)));
        assert_eq!(Pattern::parse("center"), Some(Pattern::Preset(3)));
        for bad in ["", "x", "0x2", "7x1", "2x5", "wat"] {
            assert_eq!(Pattern::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn patterns_tile_evenly() {
        let area = Rect::new(0, 0, 1200, 800);
        let grid = Pattern::Grid(3, 2).layout(area);
        assert_eq!(grid.len(), 6);
        assert!(grid.iter().all(|r| (r.w(), r.h()) == (400, 400)));
        let center = Pattern::Preset(3).layout(area);
        assert_eq!(center.iter().map(Rect::w).collect::<Vec<_>>(), [300, 600, 300]);
        for i in 0..PRESETS.len() {
            let panes = Pattern::Preset(i).layout(area);
            assert_eq!(panes.iter().map(|r| r.w() * r.h()).sum::<i32>(), 1200 * 800);
            assert_eq!(panes.len(), Pattern::Preset(i).panes());
        }
    }

    #[test]
    fn windows_go_to_the_nearest_free_pane_then_stack() {
        let (l, r) = (Rect::new(0, 0, 500, 500), Rect::new(500, 0, 1000, 500));
        let panes = [(1, l, 0), (2, r, 0)];
        let at = |x| ((x, 250), None);
        assert_eq!(assign(&panes, &[at(900), at(800), at(700), at(600)]), [2, 1, 2, 1]);
        // Bound to a monitor, windows stack there though the other one is free.
        let panes = [(1, l, 0), (2, r, 1)];
        assert_eq!(assign(&panes, &[((9, 9), Some(0)), ((9, 9), Some(0))]), [1, 1]);
        assert_eq!(assign(&panes, &[((9, 9), Some(7))]), [1]);
    }
}
