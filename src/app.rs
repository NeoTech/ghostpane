//! What the shortcuts and drags do: ties the pane trees to real windows.

use crate::arranger::Mode;
use crate::config::{Action, ACTIONS};
use crate::desktop::{self, Id, Task};
use crate::overlay::{Overlay, Shape};
use crate::pattern::{self, Pattern, MAX_COLUMNS, MAX_ROWS, PRESETS};
use crate::splitter::{Splitter, Target, AXES, REMOVE};
use crate::tabs::Strip;
use crate::tree::{neighbor, Axis, Dir, PaneId, Rect, Tree, MIN_PANE};
use crate::{crash, hooks, tray, win};
use crate::{TIMER_DESKTOP, TIMER_DRAG, TIMER_HIDE, TIMER_HOLD, TIMER_SAVE, TIMER_SETTLE, TIMER_TABS};
use std::collections::HashMap;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_LBUTTON};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const FLASH_MS: u32 = 1800;
/// The same when a pane was selected, to leave time to do something with it.
const SELECT_MS: u32 = 4000;
const SELECT_HOLD_MS: u32 = 300;
const RESIZE_STEP: i32 = 40;
/// Longer than the animation between desktops.
const DESKTOP_MS: u32 = 700;

pub mod saved;

const TAB_TICK_MS: u32 = 100;
const TAB_REST_TICKS: i32 = 3;
/// The same while holding the keys: long enough not to flash with every shortcut.
const TAB_HOLD_TICKS: i32 = 2;
const TAB_LEAVE_TICKS: i32 = 3;
const HOLD_TICK_MS: u32 = 50;
/// How long to hold the keys for the split buttons, longer than for any shortcut.
const SPLIT_HOLD_TICKS: i32 = 6;
/// How long the strip stays after switching tabs with the keyboard.
const TAB_SHOW_TICKS: i32 = 12;
/// How far below a pane's top edge the mouse may be, in pixels.
const TAB_EDGE: i32 = 6;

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

/// The windows in one pane, on top of each other. Never empty.
struct Stack {
    tabs: Vec<Docked>,
    /// The one on top.
    front: usize,
}

impl Stack {
    fn new(window: Docked) -> Self {
        Self { tabs: vec![window], front: 0 }
    }

    fn front(&self) -> HWND {
        self.tabs[self.front].hwnd
    }

    fn position(&self, hwnd: HWND) -> Option<usize> {
        self.tabs.iter().position(|d| d.hwnd == hwnd)
    }

    fn add(&mut self, window: Docked) {
        self.tabs.push(window);
        self.front = self.tabs.len() - 1;
    }
}

type Stacks = HashMap<PaneId, Stack>;

/// Takes a window out of its pane, and says which pane that was.
fn take(stacks: &mut Stacks, hwnd: HWND) -> Option<(PaneId, Docked)> {
    let (&pane, stack) = stacks.iter_mut().find(|(_, s)| s.position(hwnd).is_some())?;
    let at = stack.position(hwnd)?;
    let window = stack.tabs.remove(at);
    if stack.tabs.is_empty() {
        stacks.remove(&pane);
    } else if at < stack.front {
        stack.front -= 1;
    } else if at == stack.front {
        // Whichever was right below it is what the user sees now.
        let top = win::all_dockable().into_iter().find_map(|h| stack.position(h));
        stack.front = top.unwrap_or(0);
    }
    Some((pane, window))
}

/// What to do when Explorer has finished.
enum Job {
    Cross(HWND, Dir),
    Spread(Pattern, Vec<Docked>),
    Collect(Pattern, String),
}

/// The panes of a desktop that is not showing.
struct Away {
    monitors: Vec<Monitor>,
    docked: Stacks,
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
    let presets: Vec<&str> = PRESETS.iter().map(|p| p.0).collect();
    for (name, _, _, about) in ACTIONS {
        s += &format!("  {name:<18}{about}\n");
    }
    s += "\n  arrange           Arrange this desktop's windows; extra ones become tabs\n  \
          spread            One window per pane; the rest go to new desktops\n  \
          collect           Bring the windows of every desktop here\n";
    s += &format!(
        "      --pattern     1x1 to {MAX_COLUMNS}x{MAX_ROWS}, or {}\n      \
         --window      Only windows with this in their title\n\n",
        presets.join(", ")
    );
    s + "  list              List panes: id, flags (* active, Z zoomed, + behind), rectangle,\n                    \
         window\n  \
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
    job: Option<Job>,
    monitors: Vec<Monitor>,
    next_id: PaneId,
    docked: Stacks,
    active: PaneId,
    zoomed: Option<PaneId>,
    drag: Option<Drag>,
    /// The window a ghostctl command names, standing in for the focused one.
    named: Option<HWND>,
    overlay: Overlay,
    strip: Strip,
    /// Ticks that the mouse has been resting at the top of a pane, or away from the strip.
    hover: i32,
    watching_tabs: bool,
    /// Holding these shows the tabs of the pane under the mouse. 0 for never.
    tab_modifiers: u8,
    /// Holding these shows the split buttons. 0 for never.
    split_modifiers: u8,
    /// Holding these keeps the panes showing. 0 for never.
    select_modifiers: u8,
    /// Whether the panes are showing because one was selected.
    selected: bool,
    splitter: Splitter,
    /// Ticks that they have been held.
    hold: i32,
    /// Whether changes are waiting to be saved, and what was saved last.
    save_due: bool,
    saved: String,
}

impl App {
    pub fn new(hwnd: HWND, overlay: Overlay, gap: i32) -> Self {
        let mut app = Self {
            hwnd,
            gap,
            desktop: desktop::current(),
            away: HashMap::new(),
            job: None,
            monitors: Vec::new(),
            next_id: 1,
            docked: HashMap::new(),
            active: 0,
            zoomed: None,
            drag: None,
            named: None,
            overlay,
            strip: Strip::new(hwnd),
            hover: 0,
            watching_tabs: false,
            tab_modifiers: 0,
            split_modifiers: 0,
            select_modifiers: 0,
            selected: false,
            splitter: Splitter::new(hwnd),
            hold: 0,
            save_due: false,
            saved: String::new(),
        };
        app.refresh_monitors();
        app
    }

    pub fn set_modifiers(&mut self, [tab, split, select]: [u8; 3]) {
        self.tab_modifiers = tab;
        self.split_modifiers = split;
        self.select_modifiers = select;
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
        crash::note("desktop changed, of", known.len() as isize);
        // The first ID appears with the second desktop. What we had until then
        // belongs to the original one, which is the leftmost.
        let was = self.desktop.or(known.first().copied()).unwrap_or(now);
        self.desktop = Some(now);
        if was == now {
            return;
        }
        self.stop_drag();
        self.strip.hide();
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

    /// Lets go of windows that were moved to another desktop.
    fn drop_moved(&mut self) {
        let docked = self.docked.values().flat_map(|s| &s.tabs).map(|d| d.hwnd);
        let gone: Vec<HWND> = docked.filter(|&h| win::on_other_desktop(h)).collect();
        for hwnd in gone {
            self.undock(hwnd);
        }
    }

    /// Takes a window out of whatever pane it is in, on any desktop.
    fn undock(&mut self, hwnd: HWND) -> Option<Docked> {
        if let Some((pane, window)) = take(&mut self.docked, hwnd) {
            self.save_soon();
            self.zoomed = self.zoomed.filter(|z| *z != pane);
            return Some(window);
        }
        self.away.values_mut().find_map(|a| {
            let (pane, window) = take(&mut a.docked, hwnd)?;
            a.zoomed = a.zoomed.filter(|z| *z != pane);
            Some(window)
        })
    }

    /// Undocks a window, or prepares a floating one, to be docked somewhere.
    fn pick_up(&mut self, hwnd: HWND) -> Docked {
        self.undock(hwnd).unwrap_or_else(|| Docked { hwnd, before: win::placement(hwnd) })
    }

    /// Goes on after desktop::start.
    pub fn desktop_done(&mut self) {
        crash::note("desktop work done", 0);
        let (Some(job), Some(outcome)) = (self.job.take(), desktop::outcome()) else { return };
        self.sync_desktop();
        if let Some(e) = &outcome.error {
            let text = format!(
                "{e}. This version of Windows may work differently. Panes keep working, \
                 and Task View (Win+Tab) can still move windows."
            );
            tray::notify(self.hwnd, "Could not move windows between desktops", &text);
        }
        match job {
            Job::Cross(hwnd, dir) if outcome.crossed => self.arrive(hwnd, dir),
            Job::Cross(..) => {}
            Job::Spread(pattern, mut rest) => {
                for (id, windows) in outcome.spread {
                    let here = |d: &mut Docked| windows.contains(&(d.hwnd as isize));
                    let group: Vec<Docked> = rest.extract_if(.., here).collect();
                    if self.desktop == Some(id) {
                        self.lay_out(pattern, group, true);
                    } else {
                        self.lay_out_away(id, pattern, group);
                    }
                }
                self.flash();
            }
            Job::Collect(pattern, filter) => {
                let mut windows = self.arrangeable(&filter);
                // Those that just came may still count as hidden for a moment.
                for hwnd in outcome.collected.into_iter().map(|h| h as HWND) {
                    if !windows.contains(&hwnd) {
                        windows.push(hwnd);
                    }
                }
                let windows = windows.into_iter().map(|h| self.pick_up(h)).collect();
                self.lay_out(pattern, windows, false);
                self.flash();
            }
        }
    }

    /// Docks a window that was taken along to this desktop.
    fn arrive(&mut self, hwnd: HWND, dir: Dir) {
        if let Some(moved) = self.undock(hwnd) {
            // The empty pane nearest to the side it came in from.
            let empty = self.panes().into_iter().filter(|(id, _)| !self.docked.contains_key(id));
            let entry = empty.min_by_key(|(_, r)| (if dir == Dir::Left { -r.r } else { r.l }, r.t));
            if let Some((pane, _)) = entry {
                self.docked.insert(pane, Stack::new(moved));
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

    /// The windows on this desktop that arranging works on, frontmost first: all, or
    /// those with `filter` in their title.
    pub fn arrangeable(&self, filter: &str) -> Vec<HWND> {
        let mut windows = win::all_dockable();
        windows.retain(|&h| win::matches(h, filter) && win::arrangeable(h));
        windows
    }

    /// Arranges many windows at once; see `Mode`.
    pub fn arrange(&mut self, mode: Mode, pattern: Pattern, filter: &str) -> Result<(), String> {
        self.sync_desktop();
        if self.job.is_some() || self.drag.is_some() {
            return Err("Ghostpane is still moving windows, try again in a moment".into());
        }
        if !self.monitors.iter().any(|m| m.present) {
            return Err("there is no monitor".into());
        }
        crash::note("arrange", mode as isize);
        if mode == Mode::Collect {
            self.job = Some(Job::Collect(pattern, filter.into()));
            desktop::start(self.hwnd, Task::Collect(filter.into()));
            return Ok(());
        }
        let windows = self.arrangeable(filter);
        let mut windows: Vec<Docked> = windows.into_iter().map(|h| self.pick_up(h)).collect();
        if mode == Mode::Spread {
            let room = pattern.panes() * self.monitors.iter().filter(|m| m.present).count();
            let rest = windows.split_off(room.min(windows.len()));
            if !rest.is_empty() {
                let group = |g: &[Docked]| g.iter().map(|d| d.hwnd as isize).collect();
                desktop::start(self.hwnd, Task::Spread(rest.chunks(room).map(group).collect()));
                self.job = Some(Job::Spread(pattern, rest));
            }
        }
        self.lay_out(pattern, windows, mode == Mode::Spread);
        self.flash();
        Ok(())
    }

    /// Replaces the panes of this desktop and docks these windows, frontmost first.
    /// Unless `anywhere`, each stays on its monitor.
    fn lay_out(&mut self, pattern: Pattern, windows: Vec<Docked>, anywhere: bool) {
        if !self.monitors.iter().any(|m| m.present) {
            return; // Nothing to put them on.
        }
        let next = &mut self.next_id;
        for m in self.monitors.iter_mut().filter(|m| m.present) {
            m.tree = pattern.tree(&mut || {
                *next += 1;
                *next - 1
            });
        }
        self.zoomed = None;
        let first = windows.first().map(|d| d.hwnd);
        self.docked = fill(&self.monitors, windows, anywhere);
        self.active = first.and_then(|h| self.pane_of(h)).unwrap_or(self.panes()[0].0);
        self.apply();
    }

    /// The same for a desktop that is not showing.
    fn lay_out_away(&mut self, id: Id, pattern: Pattern, windows: Vec<Docked>) {
        let present = self.monitors.iter().filter(|m| m.present);
        let monitors: Vec<_> = present.map(|m| (m.name.clone(), m.area)).collect();
        if monitors.is_empty() {
            return;
        }
        let next = &mut self.next_id;
        let monitors: Vec<_> = monitors
            .into_iter()
            .map(|(name, area)| {
                let tree = pattern.tree(&mut || {
                    *next += 1;
                    *next - 1
                });
                Monitor { name, area, present: true, tree }
            })
            .collect();
        let docked = fill(&monitors, windows, true);
        let by = self.gap - self.gap / 2;
        for (pane, rect) in monitors.iter().flat_map(|m| m.tree.layout(m.area)) {
            for d in docked.get(&pane).iter().flat_map(|s| &s.tabs) {
                win::place(d.hwnd, rect.inset(by));
            }
        }
        // `active` is corrected when the desktop comes up.
        self.away.insert(id, Away { monitors, docked, active: 0, zoomed: None });
        self.save_soon();
    }

    /// Starts or keeps watching for the mouse if any pane has several windows.
    fn watch_tabs(&mut self) {
        if !self.watching_tabs && self.docked.values().any(|s| s.tabs.len() > 1) {
            self.watching_tabs = true;
            self.timer(TIMER_TABS, TAB_TICK_MS);
        }
    }

    fn show_tabs(&mut self, pane: PaneId) {
        let (Some(stack), Some(rect)) = (self.docked.get(&pane), self.target(pane)) else { return };
        let item = |d: &Docked| (d.hwnd as isize, win::title(d.hwnd));
        let items = stack.tabs.iter().map(item).collect();
        self.strip.show(pane, rect, items, stack.front);
    }

    /// Shows the tab strip when the mouse rests at the top edge of a pane with several
    /// windows, or anywhere on it with the right keys held, and hides it afterwards.
    fn tab_tick(&mut self) {
        if !self.docked.values().any(|s| s.tabs.len() > 1) {
            self.strip.hide();
            self.watching_tabs = false;
            unsafe { KillTimer(self.hwnd, TIMER_TABS) };
            return;
        }
        if self.drag.is_some() {
            return self.strip.hide();
        }
        let mouse = win::cursor();
        // Holding the keys that switch tabs shows them from anywhere in the pane.
        let held = self.tab_modifiers != 0 && hooks::modifiers() == self.tab_modifiers;
        // The gap above the pane counts too: at the top of the screen that is where
        // the mouse stops.
        let edge = |r: Rect| Rect::new(r.l, r.t - self.gap.max(1), r.r, r.t + TAB_EDGE);
        let over = self.docked.iter().find_map(|(&pane, stack)| {
            let r = self.target(pane).filter(|_| stack.tabs.len() > 1)?;
            let look = if held && r.contains(mouse) {
                mouse
            } else if edge(r).contains(mouse) {
                (mouse.0, r.t + TAB_EDGE)
            } else {
                return None;
            };
            // Not when something else covers the pane.
            let window = win::at(look);
            (stack.position(window).is_some() || self.splitter.owns(window)).then_some(pane)
        });
        if let Some((pane, strip)) = self.strip.shown() {
            if let Some(other) = over.filter(|&o| held && o != pane) {
                self.hover = 0;
                self.strip.hide();
                return self.show_tabs(other);
            }
            let several = self.docked.get(&pane).is_some_and(|s| s.tabs.len() > 1);
            let near = over == Some(pane) || strip.inset(-TAB_EDGE).contains(mouse);
            self.hover = if near { self.hover.min(0) } else { self.hover + 1 };
            if !several || self.hover >= TAB_LEAVE_TICKS {
                self.strip.hide();
                self.hover = 0;
            } else {
                self.show_tabs(pane);
            }
            return;
        }
        self.hover = if over.is_some() && !win::key_down(VK_LBUTTON) { self.hover + 1 } else { 0 };
        let rest = if held { TAB_HOLD_TICKS } else { TAB_REST_TICKS };
        if let Some(pane) = over.filter(|_| self.hover >= rest) {
            self.hover = 0;
            if held {
                // Letting go of Win should not open the Start menu now.
                hooks::mask_start_menu();
            }
            self.show_tabs(pane);
        }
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
        self.docked.iter().find(|(_, s)| s.position(hwnd).is_some()).map(|(&id, _)| id)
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
        for (&pane, stack) in &self.docked {
            if let Some(rect) = self.target(pane) {
                for d in &stack.tabs {
                    win::place(d.hwnd, rect);
                }
            }
        }
    }

    /// Puts every docked window in its pane, then once more shortly after:
    /// leaving a maximized or snapped state, or crossing to a monitor with other
    /// scaling, changes a window's borders only after the first move.
    fn apply(&mut self) {
        self.place_all();
        self.watch_tabs();
        self.save_soon();
        self.timer(TIMER_SETTLE, 150);
    }

    fn timer(&self, id: usize, ms: u32) {
        unsafe { SetTimer(self.hwnd, id, ms, None) };
    }

    pub fn on_timer(&mut self, id: usize) {
        if !matches!(id, TIMER_DRAG | TIMER_TABS | TIMER_HOLD) {
            unsafe { KillTimer(self.hwnd, id) };
        }
        match id {
            TIMER_SETTLE if self.drag.is_none() => self.place_all(),
            TIMER_HIDE if self.drag.is_none() => {
                // The next key may be for the selected pane, so it must not change now.
                let held = hooks::modifiers();
                if self.selected && held != 0 && held == self.select_modifiers {
                    self.timer(TIMER_HIDE, SELECT_HOLD_MS);
                } else {
                    self.overlay.hide();
                }
            }
            TIMER_DESKTOP if self.drag.is_none() => {
                self.sync_desktop();
                self.drop_moved();
            }
            TIMER_DRAG => self.drag_tick(),
            TIMER_TABS => self.tab_tick(),
            TIMER_SAVE => self.save(),
            TIMER_HOLD => self.hold_tick(),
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
        self.selected &= self.overlay.visible();
        self.show(Some(self.active));
        self.timer(TIMER_HIDE, FLASH_MS);
    }

    /// Docks a window on top of its new pane. One coming from another pane trades
    /// places with the front window there; a floating one joins as a new tab.
    fn dock(&mut self, hwnd: HWND, pane: PaneId) -> bool {
        self.zoomed = None;
        match self.pane_of(hwnd) {
            Some(from) if from == pane => {}
            Some(from) if self.docked.contains_key(&pane) => {
                let mut source = self.docked.remove(&from).unwrap();
                let there = self.docked.get_mut(&pane).unwrap();
                source.front = source.position(hwnd).unwrap();
                std::mem::swap(&mut source.tabs[source.front], &mut there.tabs[there.front]);
                // Above the other tabs there, but never over the window being moved.
                win::raise(source.front(), Some(hwnd));
                self.docked.insert(from, source);
            }
            Some(_) => {
                let window = self.pick_up(hwnd);
                self.docked.insert(pane, Stack::new(window));
            }
            None => {
                let window = self.pick_up(hwnd); // Before moving it.
                if !self.target(pane).is_some_and(|r| win::place(hwnd, r)) {
                    tray::notify(
                        self.hwnd,
                        "That window can't be docked",
                        "Windows blocked moving it. If the program runs as administrator, \
                         run Ghostpane as administrator too.",
                    );
                    return false;
                }
                match self.docked.get_mut(&pane) {
                    Some(stack) => stack.add(window),
                    None => drop(self.docked.insert(pane, Stack::new(window))),
                }
            }
        }
        if let Some(stack) = self.docked.get_mut(&pane) {
            stack.front = stack.position(hwnd).unwrap_or(stack.front);
        }
        win::raise(hwnd, None);
        self.active = pane;
        self.apply();
        true
    }

    /// Undocks a window and puts it back where it was.
    fn release(&mut self, hwnd: HWND) {
        if let Some(d) = self.undock(hwnd) {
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

    /// The window that window commands work on: the focused one, if docked.
    fn current_window(&self) -> Option<HWND> {
        match self.focused() {
            Some(h) => self.pane_of(h).map(|_| h),
            None => self.docked.get(&self.active).map(Stack::front),
        }
    }

    /// Runs `arrange`, `spread` or `collect` from ghostctl.
    fn arrange_command(&mut self, mode: Mode, options: &[&str]) -> Result<String, String> {
        let (mut filter, mut pattern) = ("", None);
        for option in options.chunks(2) {
            match *option {
                ["--window", text] => filter = text,
                ["--pattern", text] => {
                    pattern = Some(Pattern::parse(text).ok_or(format!("unknown pattern {text}"))?);
                }
                _ => return Err(format!("unknown option or missing value: {}", option[0])),
            }
        }
        let pattern = pattern.ok_or("needs --pattern, such as 3x2 or main-left")?;
        self.arrange(mode, pattern, filter).map(|()| String::new())
    }

    /// Runs one ghostctl command and returns its output or an error.
    pub fn command(&mut self, args: &[&str]) -> Result<String, String> {
        self.sync_desktop();
        let mode = match args[0] {
            "arrange" => Some(Mode::Here),
            "spread" => Some(Mode::Spread),
            "collect" => Some(Mode::Collect),
            _ => None,
        };
        if let Some(mode) = mode {
            return self.arrange_command(mode, &args[1..]);
        }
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

    /// One line per window or empty pane: pane id, flags, rectangle, window handle,
    /// title. A window behind another in its pane has the flag +.
    fn list(&self) -> String {
        let mut lines = Vec::new();
        for (id, _) in self.panes() {
            let r = self.target(id).unwrap_or_default();
            let mut flags = String::new();
            if id == self.active {
                flags.push('*');
            }
            if self.zoomed == Some(id) {
                flags.push('Z');
            }
            let mut line = |more: &str, window: String| {
                let (l, t, r, b) = (r.l, r.t, r.r, r.b);
                lines.push(format!("{id}\t{flags}{more}\t{l},{t},{r},{b}\t{window}"));
            };
            let Some(stack) = self.docked.get(&id) else {
                line("", "-\t".into());
                continue;
            };
            for (i, d) in stack.tabs.iter().enumerate() {
                let behind = if i == stack.front { "" } else { "+" };
                line(behind, format!("{:#x}\t{}", d.hwnd as usize, win::title(d.hwnd)));
            }
        }
        lines.join("\n")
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
                Some(hwnd) => {
                    let from = self.pane_of(hwnd).unwrap_or(self.active);
                    if let Some(to) = neighbor(&self.panes(), from, dir) {
                        self.dock(hwnd, to);
                    } else if matches!(dir, Dir::Left | Dir::Right) && self.job.is_none() {
                        self.job = Some(Job::Cross(hwnd, dir));
                        desktop::start(self.hwnd, Task::Cross(hwnd as isize, dir));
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
                if let Some(stack) = self.docked.get(&self.active) {
                    win::focus(stack.front());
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
                if let Some(hwnd) = self.current_window() {
                    self.active = self.pane_of(hwnd).unwrap_or(self.active);
                    self.release(hwnd);
                    self.apply();
                }
            }
            Action::ClosePane => {
                let pane = self.current();
                self.close_pane(pane);
            }
            Action::Zoom => {
                if let Some(pane) = self.current_window().and_then(|h| self.pane_of(h)) {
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
            Action::Tab(forward) => {
                let pane = self.current();
                if let Some(stack) = self.docked.get_mut(&pane).filter(|s| s.tabs.len() > 1) {
                    let n = stack.tabs.len();
                    stack.front = (stack.front + if forward { 1 } else { n - 1 }) % n;
                    win::focus(stack.front());
                    self.active = pane;
                    self.save_soon();
                    self.strip.hide();
                    self.show_tabs(pane);
                    self.hover = -TAB_SHOW_TICKS;
                    self.overlay.hide();
                }
                return;
            }
            Action::Show => {
                self.select_empty();
                self.selected = true;
                self.show(Some(self.active));
                return self.timer(TIMER_HIDE, SELECT_MS);
            }
            Action::Arranger => {
                unsafe { PostMessageW(self.hwnd, crate::MSG_ARRANGER, 0, 0) };
                return;
            }
            Action::Shortcuts => {
                // Opened from the message loop, once we are out of here.
                unsafe { PostMessageW(self.hwnd, crate::MSG_SHORTCUTS, 0, 0) };
                return;
            }
        }
        self.flash();
    }

    /// Selects an empty pane, and the next one when the panes are showing already.
    fn select_empty(&mut self) {
        let panes = self.panes();
        let empty = |id: &PaneId| !self.docked.contains_key(id);
        if !self.overlay.visible() && empty(&self.active) {
            return;
        }
        let after = panes.iter().position(|p| p.0 == self.active).map_or(0, |i| i + 1);
        let mut order = panes.iter().cycle().skip(after).take(panes.len()).map(|p| p.0);
        self.active = order.find(empty).unwrap_or(self.active);
    }

    /// Removes a pane and puts its windows back where they were. Its neighbor gets the
    /// space. The last pane of a monitor stays.
    fn close_pane(&mut self, pane: PaneId) {
        if self.monitor_of(pane).is_none() {
            return;
        }
        if let Some(stack) = self.docked.remove(&pane) {
            for d in stack.tabs {
                win::restore(d.hwnd, &d.before);
            }
        }
        self.zoomed = None;
        self.active = pane;
        if let Some(next) = self.monitor_of(pane).and_then(|m| m.tree.remove(pane)) {
            self.active = next;
        }
        self.apply();
    }

    fn split(&mut self, axis: Axis) {
        // A focused window that is not docked yet joins the grid with this split.
        let floating = self.focused().filter(|&h| self.pane_of(h).is_none());
        let pane = match floating {
            Some(h) if !self.selecting() => self.pane_under(h),
            _ => self.current(),
        };
        let was_empty = !self.docked.contains_key(&pane);
        let Some(new) = self.split_pane(pane, axis) else { return };
        if let Some(h) = floating {
            if self.dock(h, if was_empty { pane } else { new }) {
                self.active = new;
            }
        }
        self.apply();
    }

    /// Halves a pane and selects the new, empty half. None if it is too small.
    fn split_pane(&mut self, pane: PaneId, axis: Axis) -> Option<PaneId> {
        let (_, r) = self.panes().into_iter().find(|p| p.0 == pane)?;
        if !splittable(r, axis) {
            return None;
        }
        let new = self.next_id;
        self.next_id += 1;
        self.zoomed = None;
        self.monitor_of(pane)?.tree.split(pane, axis, new);
        self.active = new;
        Some(new)
    }

    /// One of the buttons on a pane was clicked.
    pub fn button_clicked(&mut self, button: usize, pane: PaneId) {
        if self.drag.is_some() {
            return;
        }
        if button == REMOVE {
            self.close_pane(pane);
        } else if self.split_pane(pane, AXES[button.min(1)]).is_some() {
            self.apply();
        } else {
            return;
        }
        self.flash();
        if self.splitter.visible() {
            self.show_splitter(); // For the changed panes, and above what flashes.
        }
    }

    /// A modifier key went down.
    pub fn hold_start(&mut self) {
        self.hold = 0;
        self.timer(TIMER_HOLD, HOLD_TICK_MS);
    }

    /// Shows the buttons on the panes while their keys are held, and stops once all are up.
    fn hold_tick(&mut self) {
        if self.drag.is_none() && hooks::only_held(self.split_modifiers) {
            self.hold += 1;
            if self.hold == SPLIT_HOLD_TICKS {
                self.sync_desktop();
                // Letting go of Win should not open the Start menu now.
                hooks::mask_start_menu();
            }
            if self.hold >= SPLIT_HOLD_TICKS {
                self.show_splitter();
            }
            return;
        }
        self.hold = 0;
        self.splitter.hide();
        if hooks::modifiers() == 0 {
            unsafe { KillTimer(self.hwnd, TIMER_HOLD) };
            hooks::rearm();
        }
    }

    fn show_splitter(&mut self) {
        let mut panes = self.panes();
        panes.retain(|p| self.zoomed.is_none_or(|z| z == p.0));
        let target = |(pane, r): (PaneId, Rect)| {
            let [columns, rows] = AXES.map(|axis| splittable(r, axis));
            // The only pane of a monitor stays, but its windows can be released.
            let m = self.monitors.iter().find(|m| m.present && m.tree.contains(pane))?;
            let several = m.tree.layout(m.area).len() > 1;
            let can = [columns, rows, several || self.docked.contains_key(&pane)];
            Some(Target { pane, rect: self.target(pane)?, can })
        };
        let targets = panes.into_iter().filter_map(target).collect();
        self.splitter.show(targets);
    }

    /// Docks the focused window: in the selected pane if that is empty, else in
    /// the pane it is over if that is empty, else in the first empty pane, else
    /// as a tab in the pane it is over.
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
        for d in self.docked.drain().chain(away).flat_map(|(_, s)| s.tabs) {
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
                    self.save_soon();
                    if let Some(stack) = self.docked.get_mut(&pane) {
                        stack.front = stack.position(hwnd).unwrap_or(stack.front);
                    }
                    if self.active != pane {
                        self.active = pane;
                        self.overlay.hide();
                    }
                }
            }
            EVENT_SYSTEM_MOVESIZESTART => {
                if let Some(start) = win::frame(hwnd).filter(|_| win::dockable(hwnd)) {
                    self.overlay.hide();
                    self.strip.hide();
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

/// Whether both halves of a pane would be large enough.
fn splittable(r: Rect, axis: Axis) -> bool {
    (if axis == Axis::Columns { r.w() } else { r.h() }) >= 2 * MIN_PANE
}

/// Divides windows over the panes of the monitors that are present.
fn fill(monitors: &[Monitor], windows: Vec<Docked>, anywhere: bool) -> Stacks {
    let present = || monitors.iter().enumerate().filter(|(_, m)| m.present);
    let layout = |(i, m): (usize, &Monitor)| {
        m.tree.layout(m.area).into_iter().map(move |(id, r)| (id, r, i)).collect::<Vec<_>>()
    };
    let panes: Vec<_> = present().flat_map(layout).collect();
    let spot = |d: &Docked| {
        let center = win::frame(d.hwnd).unwrap_or_default().center();
        let own = present().find(|(_, m)| m.area.contains(center)).map(|(i, _)| i);
        (center, own.filter(|_| !anywhere))
    };
    let spots: Vec<_> = windows.iter().map(spot).collect();
    let mut stacks = Stacks::new();
    for (window, pane) in windows.into_iter().zip(pattern::assign(&panes, &spots)) {
        match stacks.get_mut(&pane) {
            Some(stack) => stack.tabs.push(window),
            None => drop(stacks.insert(pane, Stack::new(window))),
        }
    }
    stacks
}
