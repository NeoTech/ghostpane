//! The arranger popup: pick a pattern, then what to arrange in it.

use crate::pattern::{Pattern, MAX_COLUMNS, MAX_ROWS, PRESETS};
use crate::popup::{self, Align, Font};
use crate::tree::Rect;
use crate::MSG_ARRANGE;
use std::cell::{Cell, RefCell};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// Everything on this desktop, stacked in tabs where needed.
    Here,
    /// One window per pane, going on to new desktops.
    Spread,
    /// Everything from every desktop, brought here.
    Collect,
}

const BUTTONS: [(Mode, &str, &str); 3] = [
    (Mode::Here, "This desktop", "Arranges this desktop's windows. Extra ones become tabs."),
    (Mode::Spread, "Spread out", "One window per pane. The rest go to new desktops."),
    (Mode::Collect, "Collect all", "Brings the windows of every desktop here."),
];

#[derive(Clone, Copy, PartialEq)]
enum Spot {
    Cell(u32, u32),
    Preset(usize),
    Button(usize),
}

struct State {
    main: isize,
    /// How many windows this desktop has to arrange.
    windows: usize,
    pattern: Pattern,
    hover: Option<Spot>,
    pressed: Option<Spot>,
    dpi: i32,
}

thread_local! {
    static STATE: RefCell<State> = const { RefCell::new(State {
        main: 0, windows: 0, pattern: Pattern::Grid(2, 2), hover: None, pressed: None, dpi: 96,
    }) };
    static CHOICE: Cell<Option<(Mode, Pattern)>> = const { Cell::new(None) };
}

// Positions at 96 DPI. tests/desktops.ps1 clicks by these too.
const SIZE: (i32, i32) = (600, 392);
const TOP: i32 = 76;

fn cell(c: u32, r: u32) -> Rect {
    let (x, y) = (24 + 50 * c as i32, TOP + 50 * r as i32);
    Rect::new(x, y, x + 44, y + 44)
}

fn preset(i: usize) -> Rect {
    let (x, y) = (350 + 116 * (i as i32 % 2), TOP + 67 * (i as i32 / 2));
    Rect::new(x, y, x + 110, y + 60)
}

fn button(i: usize) -> Rect {
    let x = 24 + 187 * i as i32;
    Rect::new(x, 308, x + 178, 348)
}

fn spots() -> impl Iterator<Item = (Spot, Rect)> {
    let cells = (0..MAX_ROWS).flat_map(|r| (0..MAX_COLUMNS).map(move |c| (Spot::Cell(c, r), cell(c, r))));
    cells
        .chain((0..PRESETS.len()).map(|i| (Spot::Preset(i), preset(i))))
        .chain((0..BUTTONS.len()).map(|i| (Spot::Button(i), button(i))))
}

fn spot_at(l: LPARAM, dpi: i32) -> Option<Spot> {
    let (x, y) = popup::point(l);
    let point = (x * 96 / dpi, y * 96 / dpi);
    spots().find(|(_, r)| r.contains(point)).map(|(spot, _)| spot)
}

pub fn toggle(main: HWND, windows: usize) {
    popup::toggle("GhostpaneArranger", "Ghostpane arranger", wndproc, |dpi, _| {
        STATE.with_borrow_mut(|s| {
            *s = State {
                main: main as isize,
                windows,
                pattern: s.pattern,
                hover: None,
                pressed: None,
                dpi,
            }
        });
        (SIZE.0 * dpi / 96, SIZE.1 * dpi / 96)
    });
}

/// What the user picked, once, after MSG_ARRANGE.
pub fn choice() -> Option<(Mode, Pattern)> {
    CHOICE.take()
}

fn plural(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

fn summary(s: &State) -> String {
    let name = match s.pattern {
        Pattern::Grid(c, r) => format!("{c} \u{d7} {r}"),
        Pattern::Preset(i) => PRESETS[i].0.replace('-', " "),
    };
    let (panes, windows) = (plural(s.pattern.panes(), "pane"), plural(s.windows, "window"));
    format!("{name}:  {panes},  {windows} on this desktop")
}

fn paint(hwnd: HWND) {
    STATE.with_borrow(|s| {
        let px = |v: i32| v * s.dpi / 96;
        let scaled = |r: Rect| Rect::new(px(r.l), px(r.t), px(r.r), px(r.b));
        let line = |x: i32, y: i32, h: i32| scaled(Rect::new(x, y, SIZE.0 - 24, y + h));
        popup::paint(hwnd, |c| {
            let (big, bold) = (Font::new(px(20), true), Font::new(px(15), true));
            let plain = Font::new(px(14), false);
            c.text("Arrange windows", &big, popup::TITLE, line(24, 12, 36), Align::Left);
            c.text("Drag to size a grid", &plain, popup::FAINT, line(24, 46, 24), Align::Left);
            c.text("Or pick a layout", &plain, popup::FAINT, line(350, 46, 24), Align::Left);
            for (spot, r) in spots() {
                let r = scaled(r);
                let idle = if s.hover == Some(spot) { popup::HOVER } else { popup::RAISED };
                match spot {
                    Spot::Cell(x, y) => {
                        let on = matches!(s.pattern, Pattern::Grid(c, r) if x < c && y < r);
                        c.fill(r, if on { popup::ACCENT } else { idle });
                    }
                    Spot::Preset(i) => {
                        let on = s.pattern == Pattern::Preset(i);
                        for pane in Pattern::Preset(i).layout(r) {
                            c.fill(pane.inset(px(2)), if on { popup::ACCENT } else { idle });
                        }
                    }
                    Spot::Button(i) => {
                        c.fill(r, if s.hover == Some(spot) { popup::ACCENT } else { popup::HOVER });
                        c.text(BUTTONS[i].1, &bold, popup::TITLE, r, Align::Center);
                    }
                }
            }
            c.text(&summary(s), &plain, popup::TEXT, line(24, 276, 24), Align::Left);
            let hint = match s.hover {
                Some(Spot::Button(i)) => BUTTONS[i].2,
                _ => "Minimized windows are left alone. Esc closes this.",
            };
            c.text(hint, &plain, popup::FAINT, line(24, 356, 24), Align::Left);
        });
    });
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => paint(hwnd),
        WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP => {
            let chosen = STATE.with_borrow_mut(|s| {
                let spot = spot_at(l, s.dpi);
                s.hover = spot;
                if msg == WM_LBUTTONDOWN {
                    s.pressed = spot;
                }
                match (s.pressed, spot) {
                    // The grid follows the mouse while the button is down.
                    (Some(Spot::Cell(..)), Some(Spot::Cell(x, y))) => {
                        s.pattern = Pattern::Grid(x + 1, y + 1);
                    }
                    (Some(Spot::Preset(a)), Some(Spot::Preset(b))) if a == b => {
                        s.pattern = Pattern::Preset(a);
                    }
                    _ => {}
                }
                if msg != WM_LBUTTONUP {
                    return None;
                }
                match (s.pressed.take(), spot) {
                    (Some(Spot::Button(a)), Some(Spot::Button(b))) if a == b => {
                        Some((BUTTONS[a].0, s.pattern, s.main as HWND))
                    }
                    _ => None,
                }
            });
            popup::redraw(hwnd);
            match msg {
                WM_LBUTTONDOWN => {
                    SetCapture(hwnd);
                },
                WM_LBUTTONUP => {
                    ReleaseCapture();
                },
                _ => {}
            }
            if let Some((mode, pattern, main)) = chosen {
                CHOICE.set(Some((mode, pattern)));
                popup::close(hwnd, true);
                PostMessageW(main, MSG_ARRANGE, 0, 0);
            }
        }
        _ => return popup::default(hwnd, msg, w, l),
    }
    0
}
