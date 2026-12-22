//! What the shortcuts and drags do: ties the pane trees to real windows.

use crate::config::{Action, ACTIONS};
use crate::desktop::{self, Id};
use crate::overlay::{Overlay, Shape};
use crate::tree::{neighbor, Axis, Dir, PaneId, Rect, Tree, MIN_PANE};
use crate::{tray, win, TIMER_DESKTOP, TIMER_DRAG, TIMER_HIDE, TIMER_SETTLE};
use std::collections::HashMap;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const FLASH_MS: u32 = 1800;
const RESIZE_STEP: i32 = 40;
/// Longer than the animation between desktops.
const DESKTOP_MS: u32 = 700;

struct Monitor {
    name: String,
    /// Work area shrunk by half a gap, so that outer and inner gaps match.
    area: Rect,
    /// A disconnected monitor keeps its panes for when it comes back.
    present: bool,
    tree: Tree,
}

struct Docked {
    hwnd: HWND,
    /// Where the window was before docking.
    before: WINDOWPLACEMENT,
}

/// The panes of a desktop that is not showing.
struct Away {
    monitors: Vec<Monitor>,
    docked: HashMap<PaneId, Docked>,
    active: PaneId,
    zoomed: Option<PaneId>,
}

struct Drag {
    hwnd: HWND,
    start: Rect,
    ctrl: bool,
}

fn help() -> String {
    let mut s = String::from(
        "usage: ghostctl <command> [--window <title or 0xhandle>] [--pane <id>]\n\n\
         Commands use the focused window unless --window names one.\n\
         --pane says where dock should put it.\n\n",
    );
    for (name, _, _, about) in ACTIONS {
        s += &format!("  {name:<18}{about}\n");
    }
    s + "  list              List panes: id, flags (* active, Z zoomed), rectangle, window\n  \
         windows           List the windows that can be docked\n  \
         reset             Release all windows and clear the panes\n  \
         reload            Reload the settings\n  \
         version           Show the version, and whether a newer one is out\n  \
         update            Download and install the newest version\n  \
         quit              Exit, leaving windows where they are"
}

pub struct App {
    hwnd: HWND,
    gap: i32,
    /// The desktop on screen, which `monitors` to `zoomed` belong to. None while
    /// there has only been one.
    desktop: Option<Id>,
    away: HashMap<Id, Away>,
    /// The window on its way to the next desktop, and the direction.
    crossing: Option<(HWND, Dir)>,
    monitors: Vec<Monitor>,
    next_id: PaneId,
    docked: HashMap<PaneId, Docked>,
    active: PaneId,
    zoomed: Option<PaneId>,
    drag: Option<Drag>,
    /// The window a ghostctl command names, standing in for the focused one.
    named: Option<HWND>,
    overlay: Overlay,
}

impl App {
    pub fn new(hwnd: HWND, overlay: Overlay, gap: i32) -> Self {
        let mut app = Self {
            hwnd,
            gap,
            desktop: desktop::current(),
            away: HashMap::new(),
            crossing: None,
            monitors: Vec::new(),
            next_id: 1,
            docked: HashMap::new(),
            active: 0,
            zoomed: None,
            drag: None,
            named: None,
            overlay,
        };
        app.refresh_monitors();
        app
    }

    pub fn set_gap(&mut self, gap: i32) {
        self.gap = gap;
        self.refresh_monitors();
    }

    /// Brings in the panes of the desktop that is showing now. Cheap when nothing
    /// changed, so it runs before anything that depends on it.
    fn sync_desktop(&mut self) {
        let Some(now) = desktop::current() else { return };
        if self.desktop == Some(now) {
            return;
        }
        let known = desktop::all();
        // The first ID appears with the second desktop. What we had until then
        // belongs to the original one, which is the leftmost.
        let was = self.desktop.or(known.first().copied()).unwrap_or(now);
        self.desktop = Some(now);
        if was == now {
            return;
        }
        self.stop_drag();
        let left = Away {
            monitors: std::mem::take(&mut self.monitors),
            docked: std::mem::take(&mut self.docked),
            active: self.active,
            zoomed: self.zoomed.take(),
        };
        self.away.insert(was, left);
        // Windows moves the windows of a closed desktop to its neighbor. They are
        // simply not docked any more.
        self.away.retain(|id, _| known.is_empty() || known.contains(id));
        if let Some(here) = self.away.remove(&now) {
            self.monitors = here.monitors;
            self.docked = here.docked;
            self.active = here.active;
            self.zoomed = here.zoomed;
        }
        self.refresh_monitors();
        self.timer(TIMER_DESKTOP, DESKTOP_MS);
    }

    /// Empties the panes of windows that were moved to another desktop.
    fn drop_moved(&mut self) {
        self.docked.retain(|_, d| !win::on_other_desktop(d.hwnd));
        if self.zoomed.is_some_and(|pane| !self.docked.contains_key(&pane)) {
            self.zoomed = None;
        }
    }

    /// Takes a window out of whatever pane it is in, on any desktop.
    fn undock(&mut self, hwnd: HWND) -> Option<Docked> {
        if let Some(pane) = self.pane_of(hwnd) {
            if self.zoomed == Some(pane) {
                self.zoomed = None;
            }
            return self.docked.remove(&pane);
        }
        self.away.values_mut().find_map(|a| {
            let pane = a.docked.iter().find(|(_, d)| d.hwnd == hwnd).map(|(&id, _)| id)?;
            a.zoomed = a.zoomed.filter(|z| *z != pane);
            a.docked.remove(&pane)
        })
    }

    /// Finishes moving a window to the next desktop.
    pub fn crossed(&mut self) {
        let (Some((hwnd, dir)), Some(result)) = (self.crossing.take(), desktop::crossing_result())
        else {
            return;
        };
        match result {
            Ok(None) => return, // No desktop on that side.
            Err(e) => {
                let text = format!(
                    "{e}. This version of Windows may work differently. Panes keep working, \
                     and Task View (Win+Tab) can still move windows."
                );
                tray::notify(self.hwnd, "Could not move the window to the next desktop", &text);
                return;
            }
            Ok(Some(_)) => {}
        }
        let moved = self.undock(hwnd);
        self.sync_desktop();
        if let Some(moved) = moved {
            // The empty pane nearest to the side it came in from.
            let empty = self.panes().into_iter().filter(|(id, _)| !self.docked.contains_key(id));
            let entry = empty.min_by_key(|(_, r)| (if dir == Dir::Left { -r.r } else { r.l }, r.t));
            if let Some((pane, _)) = entry {
                self.docked.insert(pane, moved);
                self.active = pane;
                self.zoomed = None;
                self.apply();
            } else {
                win::restore(hwnd, &moved.before);
            }
        }
        win::focus(hwnd);
        self.flash();
    }

    /// Picks up monitors that came, went or changed size.
    pub fn refresh_monitors(&mut self) {
        let found = win::monitors();
        if found.is_empty() {
            return; // Happens briefly while displays switch.
        }
        for m in &mut self.monitors {
            m.present = false;
        }
        for (name, work) in found {
            let area = work.inset(self.gap / 2);
            if let Some(m) = self.monitors.iter_mut().find(|m| m.name == name) {
                m.area = area;
                m.present = true;
            } else {
                let tree = Tree::new(self.next_id);
                self.next_id += 1;
                self.monitors.push(Monitor { name, area, present: true, tree });
            }
        }
        let panes = self.panes();
        if !panes.iter().any(|p| p.0 == self.active) {
            self.active = panes[0].0;
        }
        self.apply();
    }

    fn panes(&self) -> Vec<(PaneId, Rect)> {
        let present = self.monitors.iter().filter(|m| m.present);
        present.flat_map(|m| m.tree.layout(m.area)).collect()
    }

    fn monitor_of(&mut self, pane: PaneId) -> Option<&mut Monitor> {
        self.monitors.iter_mut().find(|m| m.present && m.tree.contains(pane))
    }

    fn pane_of(&self, hwnd: HWND) -> Option<PaneId> {
        self.docked.iter().find(|(_, d)| d.hwnd == hwnd).map(|(&id, _)| id)
    }

    fn pane_at(&self, point: (i32, i32)) -> Option<PaneId> {
        self.panes().into_iter().find(|(_, r)| r.contains(point)).map(|(id, _)| id)
    }

    fn pane_under(&self, hwnd: HWND) -> PaneId {
        win::frame(hwnd).and_then(|f| self.pane_at(f.center())).unwrap_or(self.active)
    }

    /// Where a docked window's visible frame belongs.
    fn target(&self, pane: PaneId) -> Option<Rect> {
        let m = self.monitors.iter().find(|m| m.present && m.tree.contains(pane))?;
        let whole = if self.zoomed == Some(pane) {
            m.area
        } else {
            m.tree.layout(m.area).into_iter().find(|p| p.0 == pane)?.1
        };
        Some(whole.inset(self.gap - self.gap / 2))
    }

    fn place_all(&mut self) {
        for (&pane, d) in &self.docked {
            if let Some(rect) = self.target(pane) {
                win::place(d.hwnd, rect);
            }
        }
    }

    /// Puts every docked window in its pane, then once more shortly after:
    /// leaving a maximized or snapped state, or crossing to a monitor with other
    /// scaling, changes a window's borders only after the first move.
    fn apply(&mut self) {
        self.place_all();
        self.timer(TIMER_SETTLE, 150);
    }

    fn timer(&self, id: usize, ms: u32) {
        unsafe { SetTimer(self.hwnd, id, ms, None) };
    }

    pub fn on_timer(&mut self, id: usize) {
        if id != TIMER_DRAG {
            unsafe { KillTimer(self.hwnd, id) };
        }
        match id {
            TIMER_SETTLE if self.drag.is_none() => self.place_all(),
            TIMER_HIDE if self.drag.is_none() => self.overlay.hide(),
            TIMER_DESKTOP if self.drag.is_none() => {
                self.sync_desktop();
                self.drop_moved();
            }
            TIMER_DRAG => self.drag_tick(),
            _ => {}
        }
    }

    fn show(&mut self, highlight: Option<PaneId>) {
        let by = self.gap - self.gap / 2;
        let shapes = self.panes().into_iter().map(|(id, r)| Shape {
            rect: r.inset(by),
            highlight: Some(id) == highlight,
            empty: !self.docked.contains_key(&id),
        });
        self.overlay.show(shapes.collect());
    }

    pub fn flash(&mut self) {
        self.show(Some(self.active));
        self.timer(TIMER_HIDE, FLASH_MS);
    }

    /// Docks a window. A window already in the target pane trades places with one
    /// coming from another pane, and is released when the newcomer was floating.
    fn dock(&mut self, hwnd: HWND, pane: PaneId) -> bool {
        self.zoomed = None;
        let from = self.pane_of(hwnd);
        if from != Some(pane) {
            let occupant = self.docked.remove(&pane);
            if let Some(from) = from {
                let moving = self.docked.remove(&from).unwrap();
                self.docked.insert(pane, moving);
                if let Some(o) = occupant {
                    self.docked.insert(from, o);
                }
            } else {
                // It may still count as docked on the desktop it was moved from.
                let before = self.undock(hwnd).map_or_else(|| win::placement(hwnd), |d| d.before);
                self.docked.insert(pane, Docked { hwnd, before });
                let allowed = self.target(pane).is_some_and(|r| win::place(hwnd, r));
                if !allowed {
                    self.docked.remove(&pane);
                    if let Some(o) = occupant {
                        self.docked.insert(pane, o);
                    }
                    tray::notify(
                        self.hwnd,
                        "That window can't be docked",
                        "Windows blocked moving it. If the program runs as administrator, \
                         run Ghostpane as administrator too.",
                    );
                    return false;
                }
                if let Some(o) = occupant {
                    win::restore(o.hwnd, &o.before);
                }
            }
        }
        self.active = pane;
        self.apply();
        true
    }

    fn release(&mut self, pane: PaneId) {
        if self.zoomed == Some(pane) {
            self.zoomed = None;
        }
        if let Some(d) = self.docked.remove(&pane) {
            win::restore(d.hwnd, &d.before);
        }
    }

    fn focused(&self) -> Option<HWND> {
        self.named.or_else(win::focused)
    }

    /// Whether the user is looking at a highlighted pane and means that one.
    fn selecting(&self) -> bool {
        self.named.is_none() && self.overlay.visible()
    }

    /// The pane that pane-shaping commands work on. While the overlay is up that
    /// is the highlighted pane, which may be empty; otherwise it is the pane of
    /// the focused window.
    fn current(&self) -> PaneId {
        if self.selecting() {
            return self.active;
        }
        self.focused().and_then(|h| self.pane_of(h)).unwrap_or(self.active)
    }

    /// The pane that window commands work on: the focused window's, if docked.
    fn current_window(&self) -> Option<PaneId> {
        match self.focused() {
            Some(h) => self.pane_of(h),
            None => self.docked.contains_key(&self.active).then_some(self.active),
        }
    }

    /// Runs one ghostctl command and returns its output or an error.
    pub fn command(&mut self, args: &[&str]) -> Result<String, String> {
        self.sync_desktop();
        let (mut window, mut pane) = (None, None);
        let mut options = args[1..].iter();
        while let Some(option) = options.next() {
            let value = options.next().ok_or(format!("{option} needs a value"))?;
            match *option {
                "--window" => window = Some(self.find_window(value)?),
                "--pane" => {
                    let id = value.parse().ok();
                    let known = self.panes().into_iter().map(|p| p.0).find(|p| Some(*p) == id);
                    pane = Some(known.ok_or(format!("no pane {value}"))?);
                }
                _ => return Err(format!("unknown option {option}")),
            }
        }
        match args[0] {
            "help" => return Ok(help()),
            "list" => return Ok(self.list()),
            "windows" => {
                let line = |h: HWND| format!("{:#x}\t{}", h as usize, win::title(h));
                return Ok(win::all_dockable().into_iter().map(line).collect::<Vec<_>>().join("\n"));
            }
            "reset" => {
                self.reset();
                return Ok(String::new());
            }
            _ => {}
        }
        let action = ACTIONS.iter().find(|a| a.0 == args[0]).map(|a| a.1);
        let action = action.ok_or(format!("unknown command {}, try: ghostctl help", args[0]))?;
        if self.drag.is_some() {
            return Err("a window is being dragged".into());
        }
        if let (Action::Dock, Some(pane)) = (action, pane) {
            let hwnd = window.or_else(win::focused).ok_or("no window to dock")?;
            let docked = self.dock(hwnd, pane);
            self.flash();
            return docked.then(String::new).ok_or("Windows blocked moving that window".into());
        }
        if pane.is_some() {
            return Err("--pane only works with dock".into());
        }
        self.named = window;
        self.act(action);
        self.named = None;
        Ok(String::new())
    }

    /// Finds a window by handle (0x...) or by part of its title.
    fn find_window(&self, text: &str) -> Result<HWND, String> {
        let handle = text.strip_prefix("0x").and_then(|h| usize::from_str_radix(h, 16).ok());
        let wanted = text.to_lowercase();
        win::all_dockable()
            .into_iter()
            .find(|&h| match handle {
                Some(handle) => h as usize == handle,
                None => win::title(h).to_lowercase().contains(&wanted),
            })
            .ok_or(format!("no window matches {text}"))
    }

    /// One line per pane: id, flags, rectangle, window handle, title.
    fn list(&self) -> String {
        let lines = self.panes().into_iter().map(|(id, _)| {
            let r = self.target(id).unwrap_or_default();
            let mut flags = String::new();
            if id == self.active {
                flags.push('*');
            }
            if self.zoomed == Some(id) {
                flags.push('Z');
            }
            let window = match self.docked.get(&id) {
                Some(d) => format!("{:#x}\t{}", d.hwnd as usize, win::title(d.hwnd)),
                None => "-\t".into(),
            };
            format!("{id}\t{flags}\t{},{},{},{}\t{window}", r.l, r.t, r.r, r.b)
        });
        lines.collect::<Vec<_>>().join("\n")
    }

    pub fn act(&mut self, action: Action) {
        self.sync_desktop();
        if self.drag.is_some() {
            return;
        }
        match action {
            Action::Split(axis) => self.split(axis),
            Action::Dock => self.dock_focused(),
            Action::Move(dir) => match self.current_window() {
                Some(from) => {
                    let hwnd = self.docked[&from].hwnd;
                    if let Some(to) = neighbor(&self.panes(), from, dir) {
                        self.dock(hwnd, to);
                    } else if matches!(dir, Dir::Left | Dir::Right) && self.crossing.is_none() {
                        self.crossing = Some((hwnd, dir));
                        desktop::start_crossing(self.hwnd, hwnd, dir);
                    }
                }
                None => self.dock_focused(),
            },
            Action::Focus(dir) => {
                let from = self.current();
                if self.zoomed.take().is_some() {
                    self.apply();
                }
                self.active = neighbor(&self.panes(), from, dir).unwrap_or(from);
                if let Some(d) = self.docked.get(&self.active) {
                    win::focus(d.hwnd);
                }
            }
            Action::Resize(dir) => {
                let pane = self.current();
                self.active = pane;
                self.zoomed = None;
                if let Some(m) = self.monitor_of(pane) {
                    m.tree.nudge(pane, dir, RESIZE_STEP, m.area);
                    self.apply();
                }
            }
            Action::Release => {
                if let Some(pane) = self.current_window() {
                    self.release(pane);
                    self.active = pane;
                    self.apply();
                }
            }
            Action::ClosePane => {
                let pane = self.current();
                self.release(pane);
                self.zoomed = None;
                self.active = pane;
                if let Some(next) = self.monitor_of(pane).and_then(|m| m.tree.remove(pane)) {
                    self.active = next;
                }
                self.apply();
            }
            Action::Zoom => {
                if let Some(pane) = self.current_window() {
                    let on = self.zoomed != Some(pane);
                    self.zoomed = on.then_some(pane);
                    self.active = pane;
                    self.apply();
                    if on {
                        self.overlay.hide();
                        return;
                    }
                }
            }
            Action::Show => {}
            Action::Shortcuts => {
                // Opened from the message loop, once we are out of here.
                unsafe { PostMessageW(self.hwnd, crate::MSG_SHORTCUTS, 0, 0) };
                return;
            }
        }
        self.flash();
    }

    fn split(&mut self, axis: Axis) {
        // A focused window that is not docked yet joins the grid with this split.
        let floating = self.focused().filter(|&h| self.pane_of(h).is_none());
        let pane = match floating {
            Some(h) if !self.selecting() => self.pane_under(h),
            _ => self.current(),
        };
        let Some((_, r)) = self.panes().into_iter().find(|p| p.0 == pane) else { return };
        let length = if axis == Axis::Columns { r.w() } else { r.h() };
        if length < 2 * MIN_PANE {
            return;
        }
        let was_empty = !self.docked.contains_key(&pane);
        let new = self.next_id;
        self.next_id += 1;
        self.zoomed = None;
        if let Some(m) = self.monitor_of(pane) {
            m.tree.split(pane, axis, new);
        }
        self.active = new;
        if let Some(h) = floating {
            if self.dock(h, if was_empty { pane } else { new }) {
                self.active = new;
            }
        }
        self.apply();
    }

    /// Docks the focused window: in the selected pane if that is empty, else in
    /// the pane it is over if that is empty, else in the first empty pane, else
    /// it replaces the window in the pane it is over.
    fn dock_focused(&mut self) {
        let Some(hwnd) = self.focused().filter(|&h| self.pane_of(h).is_none()) else { return };
        let empty = |id: &PaneId| !self.docked.contains_key(id);
        let under = self.pane_under(hwnd);
        let first_empty = || self.panes().into_iter().map(|p| p.0).find(empty);
        let pane = Some(self.active)
            .filter(empty)
            .or(Some(under).filter(empty))
            .or_else(first_empty)
            .unwrap_or(under);
        self.dock(hwnd, pane);
    }

    /// Releases every window, on every desktop, to its old position and goes back to
    /// one pane.
    pub fn reset(&mut self) {
        self.zoomed = None;
        let away = self.away.drain().flat_map(|(_, a)| a.docked);
        for (_, d) in self.docked.drain().chain(away) {
            win::restore(d.hwnd, &d.before);
        }
        self.monitors.clear();
        self.refresh_monitors();
        self.flash();
    }

    pub fn on_event(&mut self, event: u32, hwnd: HWND) {
        if matches!(event, EVENT_SYSTEM_FOREGROUND | EVENT_SYSTEM_MOVESIZESTART) {
            self.sync_desktop();
        }
        let pane = self.pane_of(hwnd);
        match event {
            EVENT_SYSTEM_FOREGROUND => {
                if let Some(pane) = pane {
                    if self.active != pane {
                        self.active = pane;
                        self.overlay.hide();
                    }
                }
            }
            EVENT_SYSTEM_MOVESIZESTART => {
                if let Some(start) = win::frame(hwnd).filter(|_| win::dockable(hwnd)) {
                    self.overlay.hide();
                    self.drag = Some(Drag { hwnd, start, ctrl: false });
                    self.timer(TIMER_DRAG, 30);
                }
            }
            EVENT_SYSTEM_MOVESIZEEND => self.drag_end(hwnd),
            // Either the desktop changed or the window was moved to another one.
            EVENT_OBJECT_CLOAKED if pane.is_some() => self.timer(TIMER_DESKTOP, DESKTOP_MS),
            EVENT_SYSTEM_MINIMIZEEND if pane.is_some() => self.apply(),
            EVENT_OBJECT_DESTROY | EVENT_OBJECT_HIDE => {
                if self.drag.as_ref().is_some_and(|d| d.hwnd == hwnd) {
                    self.stop_drag();
                }
                // A closed window leaves its pane empty. It may still exist
                // (closed to the tray), but it is not ours to move any more.
                self.undock(hwnd);
            }
            _ => {}
        }
    }

    fn drag_tick(&mut self) {
        let Some(drag) = &mut self.drag else { return };
        drag.ctrl = win::key_down(VK_CONTROL);
        if drag.ctrl {
            let over = self.pane_at(win::cursor());
            self.show(over);
        } else {
            self.overlay.hide();
        }
    }

    fn stop_drag(&mut self) -> Option<Drag> {
        unsafe { KillTimer(self.hwnd, TIMER_DRAG) };
        self.overlay.hide();
        self.drag.take()
    }

    fn drag_end(&mut self, hwnd: HWND) {
        let Some(drag) = self.stop_drag().filter(|d| d.hwnd == hwnd) else { return };
        // The tick's reading counts too: Ctrl and the button often go up together.
        if drag.ctrl || win::key_down(VK_CONTROL) {
            if let Some(pane) = self.pane_at(win::cursor()) {
                self.dock(hwnd, pane);
                return;
            }
        }
        let Some(pane) = self.pane_of(hwnd) else { return };
        // Dragging a docked window's border moves the dividers. Dragging the
        // window itself changes nothing: it is locked and goes back.
        if let (Some(now), None) = (win::frame(hwnd), self.zoomed) {
            let was = drag.start;
            let anchored =
                (now.l == was.l || now.r == was.r) && (now.t == was.t || now.b == was.b);
            let half = self.gap - self.gap / 2;
            if let Some(m) = self.monitor_of(pane).filter(|_| anchored) {
                for (dir, moved, edge) in [
                    (Dir::Left, now.l != was.l, now.l - half),
                    (Dir::Right, now.r != was.r, now.r + half),
                    (Dir::Up, now.t != was.t, now.t - half),
                    (Dir::Down, now.b != was.b, now.b + half),
                ] {
                    if moved {
                        m.tree.set_edge(pane, dir, edge, m.area);
                    }
                }
            }
        }
        self.apply();
    }
}
