//! Buttons in the middle of every pane, to split or remove it with a click. They show while
//! the modifiers of the split shortcut are held. A click posts MSG_SPLIT with the button and
//! the pane.

use crate::popup::{self, Canvas};
use crate::tree::{Axis, PaneId, Rect};
use crate::MSG_SPLIT;
use std::cell::{Cell, RefCell};
use std::mem::{size_of, zeroed};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// What the first buttons do. The last one is REMOVE.
pub const AXES: [Axis; 2] = [Axis::Columns, Axis::Rows];
pub const REMOVE: usize = 2;

// At 96 DPI. tests/smoke.ps1 clicks by these too.
const BUTTON: i32 = 52;
const HEIGHT: i32 = 44;

/// A pane, where it is, and which of its buttons work.
#[derive(Clone, Copy, PartialEq)]
pub struct Target {
    pub pane: PaneId,
    pub rect: Rect,
    pub can: [bool; 3],
}

impl Target {
    /// The buttons to show, left to right: all of them, or in a narrow pane those that
    /// work, or in a very narrow one just the last.
    fn buttons(&self, dpi: i32) -> Vec<usize> {
        let room = (self.rect.w() / (BUTTON * dpi / 96).max(1)).max(1) as usize;
        let mut buttons: Vec<usize> = (0..self.can.len()).collect();
        if buttons.len() > room {
            buttons.retain(|&i| self.can[i]);
        }
        if buttons.len() > room || buttons.is_empty() {
            buttons = vec![REMOVE];
        }
        buttons
    }
}

#[derive(Clone, Copy)]
struct View {
    hwnd: HWND,
    target: Target,
    dpi: i32,
}

thread_local! {
    static VIEWS: RefCell<Vec<View>> = const { RefCell::new(Vec::new()) };
    /// The button under the mouse.
    static HOVER: Cell<Option<(HWND, usize)>> = const { Cell::new(None) };
}

pub struct Splitter {
    main: HWND,
    /// One per pane, kept for the next time.
    windows: Vec<HWND>,
    shown: Vec<Target>,
}

impl Splitter {
    pub fn new(main: HWND) -> Self {
        Self { main, windows: Vec::new(), shown: Vec::new() }
    }

    pub fn owns(&self, hwnd: HWND) -> bool {
        self.windows.contains(&hwnd)
    }

    pub fn visible(&self) -> bool {
        !self.shown.is_empty()
    }

    pub fn hide(&mut self) {
        self.show(Vec::new());
    }

    /// Shows buttons for exactly these panes. Cheap if nothing changed.
    pub fn show(&mut self, targets: Vec<Target>) {
        if targets == self.shown {
            return;
        }
        while self.windows.len() < targets.len() {
            let (class, style) = ("GhostpaneSplit", WS_EX_NOACTIVATE);
            let hwnd = popup::window(class, "Ghostpane split", style, wndproc);
            if hwnd.is_null() {
                return;
            }
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, self.main as isize) };
            self.windows.push(hwnd);
        }
        HOVER.set(None);
        let mut views = Vec::new();
        for (&hwnd, &target) in self.windows.iter().zip(&targets) {
            let (x, y) = target.rect.center();
            // Being on the right monitor decides the DPI.
            unsafe { SetWindowPos(hwnd, HWND_TOPMOST, x, y, 0, 0, SWP_NOACTIVATE | SWP_NOSIZE) };
            views.push(View { hwnd, target, dpi: unsafe { GetDpiForWindow(hwnd) } as i32 });
        }
        VIEWS.set(views.clone());
        for v in views {
            let (x, y) = v.target.rect.center();
            let (w, h) = (v.target.buttons(v.dpi).len() as i32 * (BUTTON * v.dpi / 96), HEIGHT * v.dpi / 96);
            let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
            unsafe { SetWindowPos(v.hwnd, HWND_TOPMOST, x - w / 2, y - h / 2, w, h, flags) };
            popup::redraw(v.hwnd);
        }
        for &hwnd in &self.windows[targets.len()..] {
            unsafe { ShowWindow(hwnd, SW_HIDE) };
        }
        self.shown = targets;
    }
}

fn view(hwnd: HWND) -> Option<View> {
    VIEWS.with_borrow(|v| v.iter().find(|v| v.hwnd == hwnd).copied())
}

/// A diagonal cross.
fn cross(c: &Canvas, button: Rect, px: impl Fn(i32) -> i32, color: COLORREF) {
    let ((x, y), line, size) = (button.center(), px(2).max(1), px(8));
    for i in -size..size {
        for l in [x + i, x - i - line] {
            c.fill(Rect::new(l, y + i, l + line, y + i + 1), color);
        }
    }
}

/// The outline of a pane with a divider through it.
fn icon(c: &Canvas, axis: Axis, button: Rect, px: impl Fn(i32) -> i32, color: COLORREF, back: COLORREF) {
    let ((x, y), line) = (button.center(), px(2).max(1));
    let (w, h) = (px(13), px(10));
    let r = Rect::new(x - w, y - h, x + w, y + h);
    c.fill(r, color);
    let inner = r.inset(line);
    c.fill(inner, back);
    c.fill(
        match axis {
            Axis::Columns => Rect { l: x - line / 2, r: x - line / 2 + line, ..inner },
            Axis::Rows => Rect { t: y - line / 2, b: y - line / 2 + line, ..inner },
        },
        color,
    );
}

fn paint(hwnd: HWND) {
    let v = view(hwnd);
    popup::paint(hwnd, |c| {
        let Some(v) = v else { return };
        let px = |n: i32| n * v.dpi / 96;
        for (place, i) in v.target.buttons(v.dpi).into_iter().enumerate() {
            let l = px(BUTTON) * place as i32;
            let button = Rect::new(l, 0, l + px(BUTTON), px(HEIGHT));
            let hover = v.target.can[i] && HOVER.get() == Some((hwnd, i));
            let bright = if i == REMOVE { popup::DANGER } else { popup::ACCENT };
            let back = if hover { bright } else { popup::BACK };
            let color = if v.target.can[i] { popup::TITLE } else { popup::HOVER };
            if hover {
                c.round(button.inset(px(4)), px(6), back, popup::BACK);
            }
            match AXES.get(i) {
                Some(&axis) => icon(c, axis, button, px, color, back),
                None => cross(c, button, px, color),
            }
        }
    });
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let at = || {
        let v = view(hwnd)?;
        let place = popup::point(l).0.max(0) / (BUTTON * v.dpi / 96).max(1);
        let i = *v.target.buttons(v.dpi).get(place as usize)?;
        v.target.can[i].then_some((i, v.target.pane))
    };
    let hover = |now| {
        if HOVER.replace(now) != now {
            popup::redraw(hwnd);
        }
    };
    match msg {
        WM_PAINT => paint(hwnd),
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_MOUSEMOVE => {
            hover(at().map(|(i, _)| (hwnd, i)));
            let mut track: TRACKMOUSEEVENT = zeroed();
            track.cbSize = size_of::<TRACKMOUSEEVENT>() as u32;
            track.dwFlags = TME_LEAVE;
            track.hwndTrack = hwnd;
            TrackMouseEvent(&mut track);
        }
        WM_MOUSELEAVE => hover(None),
        WM_LBUTTONUP => {
            if let Some((i, pane)) = at() {
                let main = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as HWND;
                PostMessageW(main, MSG_SPLIT, i, pane as LPARAM);
            }
        }
        _ => return DefWindowProcW(hwnd, msg, w, l),
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_fit_the_pane() {
        let buttons = |w, can, dpi| Target { pane: 1, rect: Rect::new(0, 0, w, 300), can }.buttons(dpi);
        assert_eq!(buttons(400, [true; 3], 96), [0, 1, 2]);
        assert_eq!(buttons(400, [false, false, true], 96), [0, 1, 2]);
        assert_eq!(buttons(120, [false, true, true], 96), [1, 2]);
        assert_eq!(buttons(120, [false, true, true], 192), [2]);
        assert_eq!(buttons(20, [false; 3], 96), [2]);
    }
}
