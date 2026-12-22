//! The strip of tabs at the top of a pane that holds several windows. It never takes
//! the focus; clicking a tab posts MSG_TAB with that window.

use crate::popup::{self, Align, Font};
use crate::tree::{PaneId, Rect};
use crate::MSG_TAB;
use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Default, PartialEq)]
struct View {
    /// Window handles and titles.
    items: Vec<(isize, String)>,
    front: usize,
    hover: Option<usize>,
    /// Width of one tab, height, and pixels per 96.
    tab: i32,
    height: i32,
    dpi: i32,
}

thread_local!(static VIEW: RefCell<View> = RefCell::new(View::default()));

pub struct Strip {
    hwnd: HWND,
    shown: Option<(PaneId, Rect)>,
}

impl Strip {
    pub fn new(main: HWND) -> Self {
        let hwnd = popup::window("GhostpaneTabs", "Ghostpane tabs", WS_EX_NOACTIVATE, wndproc);
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, main as isize) };
        Self { hwnd, shown: None }
    }

    /// The pane it is showing for, and where it is.
    pub fn shown(&self) -> Option<(PaneId, Rect)> {
        self.shown
    }

    pub fn hide(&mut self) {
        if self.shown.take().is_some() {
            unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        }
    }

    /// Shows the tabs of a pane whose windows fill `pane`. Cheap if nothing changed.
    pub fn show(&mut self, id: PaneId, pane: Rect, items: Vec<(isize, String)>, front: usize) {
        unsafe {
            if self.shown.is_none() {
                // Being on the right monitor decides the DPI.
                let keep = SWP_NOACTIVATE | SWP_NOSIZE;
                SetWindowPos(self.hwnd, HWND_TOPMOST, pane.l, pane.t, 0, 0, keep);
            }
            let dpi = GetDpiForWindow(self.hwnd) as i32;
            let scale = |v: i32| v * dpi / 96;
            // Leave the window's own buttons on the right alone.
            let room = (pane.w() - scale(160)).max(pane.w() / 2);
            let tab = scale(200).min(room / items.len() as i32);
            let height = scale(32);
            let place = Rect::new(pane.l, pane.t, pane.l + tab * items.len() as i32, pane.t + height);
            let changed = VIEW.with_borrow_mut(|v| {
                let hover = v.hover.filter(|_| self.shown.is_some());
                let new = View { items, front, hover, tab, height, dpi };
                let changed = *v != new;
                *v = new;
                changed
            });
            if self.shown != Some((id, place)) {
                let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
                let (w, h) = (place.w(), place.h());
                SetWindowPos(self.hwnd, HWND_TOPMOST, place.l, place.t, w, h, flags);
                self.shown = Some((id, place));
            }
            if changed {
                popup::redraw(self.hwnd);
            }
        }
    }
}

fn paint(hwnd: HWND) {
    popup::paint(hwnd, |c| {
        VIEW.with_borrow(|v| {
            let scale = |n: i32| n * v.dpi / 96;
            let (bold, plain) = (Font::new(scale(13), true), Font::new(scale(13), false));
            for (i, (_, title)) in v.items.iter().enumerate() {
                let r = Rect::new(v.tab * i as i32, 0, v.tab * (i as i32 + 1), v.height);
                let front = i == v.front;
                if v.hover == Some(i) || front {
                    let back = if front { popup::RAISED } else { popup::HOVER };
                    c.fill(r, back);
                }
                if front {
                    c.fill(Rect { t: r.b - scale(3), ..r }, popup::ACCENT);
                }
                let (font, color) =
                    if front { (&bold, popup::TITLE) } else { (&plain, popup::TEXT) };
                let label = Rect { l: r.l + scale(12), r: r.r - scale(8), ..r };
                c.text(title, font, color, label, Align::Left);
            }
        });
    });
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let at = || {
        VIEW.with_borrow(|v| {
            let i = popup::point(l).0 / v.tab.max(1);
            (0..v.items.len() as i32).contains(&i).then_some(i as usize)
        })
    };
    let hover = |now| {
        if VIEW.with_borrow_mut(|v| std::mem::replace(&mut v.hover, now) != now) {
            popup::redraw(hwnd);
        }
    };
    match msg {
        WM_PAINT => paint(hwnd),
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_MOUSEMOVE => {
            hover(at());
            let mut track: TRACKMOUSEEVENT = zeroed();
            track.cbSize = size_of::<TRACKMOUSEEVENT>() as u32;
            track.dwFlags = TME_LEAVE;
            track.hwndTrack = hwnd;
            TrackMouseEvent(&mut track);
        }
        WM_MOUSELEAVE => hover(None),
        WM_LBUTTONUP => {
            if let Some(window) = at().map(|i| VIEW.with_borrow(|v| v.items[i].0)) {
                let main = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as HWND;
                PostMessageW(main, MSG_TAB, 0, window);
            }
        }
        _ => return DefWindowProcW(hwnd, msg, w, l),
    }
    0
}
