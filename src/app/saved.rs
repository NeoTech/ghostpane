//! Keeps the panes in a file while Ghostpane runs, to bring them back after a crash.
//! Closing normally removes the file, so finding one means Ghostpane did not, or that the
//! installer put it back after closing the old version for an update.
//!
//! Windows are remembered by handle and process, never by title.

use super::*;
use crate::crash::folder;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::PathBuf;

const SAVE_MS: u32 = 1000;

fn path() -> PathBuf {
    folder().join("layout.json")
}

/// Forgets the saved panes.
pub fn clear() {
    let _ = std::fs::remove_file(path());
}

/// Takes the panes a crash left behind. The file goes first: should they be what
/// caused the crash, the next start is a clean one.
pub fn take() -> Option<Value> {
    let text = std::fs::read(path()).ok()?;
    clear();
    serde_json::from_slice(&text).ok()
}

impl App {
    /// Saves shortly, together with whatever else changes until then.
    pub(super) fn save_soon(&mut self) {
        if !self.save_due {
            self.save_due = true;
            self.timer(TIMER_SAVE, SAVE_MS);
        }
    }

    pub(super) fn save(&mut self) {
        self.save_due = false;
        let mut desktops = vec![desktop_json(
            self.desktop,
            &self.monitors,
            &self.docked,
            self.active,
            self.zoomed,
        )];
        for (id, a) in &self.away {
            desktops.push(desktop_json(Some(*id), &a.monitors, &a.docked, a.active, a.zoomed));
        }
        let text = json!({ "version": 1, "desktops": desktops }).to_string();
        if text != self.saved {
            // By way of another file, so that a crash can't leave half of one.
            let temporary = path().with_extension("tmp");
            let _ = std::fs::create_dir_all(folder());
            if std::fs::write(&temporary, &text).is_ok()
                && std::fs::rename(&temporary, path()).is_ok()
            {
                self.saved = text;
            }
        }
    }

    /// Brings back saved panes, and the windows in them that are still open. False if
    /// there was nothing worth it.
    pub fn recover(&mut self, saved: &Value) -> bool {
        let known = desktop::all();
        let mut seen = HashSet::new();
        let mut found = false;
        for value in saved["desktops"].as_array().into_iter().flatten() {
            let id = match value["id"].as_str() {
                Some(text) => match known.iter().find(|k| hex(k) == text) {
                    Some(id) => Some(*id),
                    None => continue, // Closed since.
                },
                // There was one desktop then. If there are more now, it is the leftmost.
                None => self.desktop.and(known.first().copied()),
            };
            let Some(old) = read_desktop(value, &mut seen) else { continue };
            let panes = old.monitors.iter().flat_map(|m| m.tree.layout(m.area));
            let ids: Vec<PaneId> = panes.map(|p| p.0).collect();
            self.next_id = self.next_id.max(ids.iter().max().map_or(0, |id| id + 1));
            found |= ids.len() > old.monitors.len() || !old.docked.is_empty();
            if id == self.desktop {
                self.monitors = old.monitors;
                self.docked = old.docked;
                self.active = old.active;
                self.zoomed = old.zoomed;
            } else if let Some(id) = id {
                self.away.insert(id, old);
            }
        }
        self.refresh_monitors();
        // Lets go of windows that are on another desktop by now.
        self.timer(TIMER_DESKTOP, DESKTOP_MS);
        found
    }
}

fn hex(id: &Id) -> String {
    id.iter().map(|b| format!("{b:02x}")).collect()
}

fn desktop_json(
    id: Option<Id>,
    monitors: &[Monitor],
    docked: &Stacks,
    active: PaneId,
    zoomed: Option<PaneId>,
) -> Value {
    let monitor = |m: &Monitor| {
        let a = m.area;
        json!({ "name": m.name, "area": [a.l, a.t, a.r, a.b], "panes": m.tree.to_json() })
    };
    let window = |d: &Docked| {
        let (p, r) = (&d.before, d.before.rcNormalPosition);
        json!({
            "window": d.hwnd as isize,
            "process": win::process(d.hwnd),
            "before": [p.flags, p.showCmd, r.left, r.top, r.right, r.bottom],
        })
    };
    let mut stacks: Vec<_> = docked.iter().collect();
    stacks.sort_by_key(|s| s.0); // So that the same panes give the same text.
    let stack = |(pane, s): (&PaneId, &Stack)| {
        let windows: Vec<_> = s.tabs.iter().map(window).collect();
        json!({ "pane": pane, "front": s.front, "windows": windows })
    };
    json!({
        "id": id.map(|id| hex(&id)),
        "monitors": monitors.iter().map(monitor).collect::<Vec<_>>(),
        "docked": stacks.into_iter().map(stack).collect::<Vec<_>>(),
        "active": active,
        "zoomed": zoomed,
    })
}

fn number<T: TryFrom<i64>>(v: &Value) -> Option<T> {
    v.as_i64()?.try_into().ok()
}

fn read_desktop(v: &Value, seen: &mut HashSet<isize>) -> Option<Away> {
    let mut monitors = Vec::new();
    let mut ids = HashSet::new();
    for m in v["monitors"].as_array()? {
        let a = |i: usize| number(&m["area"][i]);
        let area = Rect::new(a(0)?, a(1)?, a(2)?, a(3)?);
        let tree = Tree::from_json(&m["panes"])?;
        if !tree.layout(area).iter().all(|p| ids.insert(p.0)) {
            return None; // The same pane twice.
        }
        monitors.push(Monitor { name: m["name"].as_str()?.into(), area, present: false, tree });
    }
    let mut docked = Stacks::new();
    for s in v["docked"].as_array()? {
        let pane = number(&s["pane"]).filter(|p| ids.contains(p))?;
        let windows = s["windows"].as_array()?;
        let front = number::<usize>(&s["front"]).and_then(|i| number(&windows.get(i)?["window"]));
        let open = windows.iter().filter_map(read_window);
        let tabs: Vec<Docked> = open.filter(|d| seen.insert(d.hwnd as isize)).collect();
        if !tabs.is_empty() {
            let front = tabs.iter().position(|d| Some(d.hwnd as isize) == front).unwrap_or(0);
            docked.insert(pane, Stack { tabs, front });
        }
    }
    let zoomed = number(&v["zoomed"]).filter(|z| docked.contains_key(z));
    Some(Away { monitors, docked, active: number(&v["active"])?, zoomed })
}

/// None if the window is gone. Windows reuses handles, hence the process check.
fn read_window(v: &Value) -> Option<Docked> {
    let hwnd = number::<isize>(&v["window"])? as HWND;
    if !win::ordinary(hwnd) || Some(win::process(hwnd)) != number(&v["process"]) {
        return None;
    }
    let b = |i: usize| number::<i32>(&v["before"][i]);
    let mut before = win::placement(hwnd);
    before.flags = b(0)? as u32;
    before.showCmd = b(1)? as u32;
    let r = &mut before.rcNormalPosition;
    (r.left, r.top, r.right, r.bottom) = (b(2)?, b(3)?, b(4)?, b(5)?);
    Some(Docked { hwnd, before })
}
