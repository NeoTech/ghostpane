//! The strip of tabs at the bottom of a pane that holds several windows. It never takes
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

// At 96 DPI.
const HEIGHT: i32 = 44;
/// Around all tabs together, and beside the text of each.
const PAD: i32 = 6;
const TEXT_PAD: i32 = 18;
/// Free on both sides of a tab.
const GAP: i32 = 2;
/// Of a tab. Windows itself rounds the corners of the strip.
const RADIUS: i32 = 6;
/// How wide a tab may get.
const TAB: (i32, i32) = (110, 260);
/// To the edges of the pane.
const MARGIN: i32 = 28;
/// What the split buttons take above and below the middle of a pane, and a little air.
const MIDDLE: i32 = 30;

/// Where the strip goes, and how wide one tab is: centered at the bottom of the pane, with
/// a margin. In a low pane the margin shrinks, to stay clear of the split buttons.
fn layout(pane: Rect, count: i32, text: i32, dpi: i32) -> (Rect, i32) {
    let scale = |v: i32| v * dpi / 96;
    let (pad, height) = (scale(PAD), scale(HEIGHT));
    let room = (pane.w() - 2 * scale(MARGIN) - 2 * pad) / count.max(1);
    let tab = (text + 2 * (scale(TEXT_PAD) + scale(GAP))).clamp(scale(TAB.0), scale(TAB.1)).min(room).max(1);
    let w = tab * count + 2 * pad;
    let margin = scale(MARGIN).min((pane.h() / 2 - scale(MIDDLE) - height).max(0));
    let (l, b) = (pane.l + (pane.w() - w) / 2, pane.b - margin);
    (Rect::new(l, b - height, l + w, b), tab)
}

#[derive(Default, PartialEq)]
struct View {
    /// Window handles and titles.
    items: Vec<(isize, String)>,
    front: usize,
    hover: Option<usize>,
    /// Width of one tab, and pixels per 96.
    tab: i32,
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
            let bold = Font::new(13 * dpi / 96, true);
            let widths = items.iter().map(|(_, title)| popup::text_width(self.hwnd, title, &bold));
            let (place, tab) = layout(pane, items.len() as i32, widths.max().unwrap_or(0), dpi);
            let changed = VIEW.with_borrow_mut(|v| {
                let hover = v.hover.filter(|_| self.shown.is_some());
                let new = View { items, front, hover, tab, dpi };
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
                let l = scale(PAD) + v.tab * i as i32;
                let r = Rect::new(l + scale(GAP), scale(PAD), l + v.tab - scale(GAP), scale(HEIGHT - PAD));
                let front = i == v.front;
                if v.hover == Some(i) || front {
                    let back = if front { popup::RAISED } else { popup::HOVER };
                    c.round(r, scale(RADIUS), back, popup::BACK);
                }
                if front {
                    // A line with round ends under the title.
                    let line = Rect::new(r.l + scale(TEXT_PAD), r.b - scale(6), r.r - scale(TEXT_PAD), r.b - scale(3));
                    c.round(line, scale(3) / 2, popup::ACCENT, popup::RAISED);
                }
                let (font, color) =
                    if front { (&bold, popup::TITLE) } else { (&plain, popup::TEXT) };
                let label = Rect { l: r.l + scale(TEXT_PAD), r: r.r - scale(TEXT_PAD), ..r };
                c.text(title, font, color, label, Align::Center);
            }
        });
    });
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let at = || {
        VIEW.with_borrow(|v| {
            let i = (popup::point(l).0 - PAD * v.dpi / 96).div_euclid(v.tab.max(1));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centered_at_the_bottom_with_a_margin() {
        for dpi in [96, 144, 192] {
            let pane = Rect::new(100, 50, 2100, 1250);
            let text = 110 * dpi / 96;
            let (r, tab) = layout(pane, 3, text, dpi);
            // Half a pixel off when the width is odd.
            assert!((r.center().0 - pane.center().0).abs() <= 1);
            assert_eq!(pane.b - r.b, MARGIN * dpi / 96);
            // What paint() leaves for the title.
            assert!(tab - 2 * (GAP * dpi / 96) - 2 * (TEXT_PAD * dpi / 96) >= text, "the title is cut off");
        }
    }

    #[test]
    fn stays_in_the_pane_and_off_the_split_buttons() {
        for (w, h, count) in [(1900, 1000, 2), (300, 900, 6), (900, 210, 3), (160, 150, 4)] {
            let pane = Rect::new(-500, 30, -500 + w, 30 + h);
            let (r, _) = layout(pane, count, 400, 96);
            assert!(r.l >= pane.l && r.r <= pane.r && r.b <= pane.b, "{w}x{h}");
            assert!(r.t >= pane.center().1 + 22 || h < 160, "{w}x{h}");
        }
    }
}
