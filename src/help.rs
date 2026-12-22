//! The shortcut help popup. Esc, a click, the shortcut again or clicking away
//! closes it.

use crate::popup::{self, Align, Font};
use crate::tree::Rect;
use std::cell::{Cell, RefCell};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Sizes in pixels, already scaled for the monitor.
#[derive(Clone, Copy)]
struct Metrics {
    pad: i32,
    title: i32,
    row: i32,
    keys: i32,
    width: i32,
}

thread_local! {
    static ROWS: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
    static METRICS: Cell<Option<Metrics>> = const { Cell::new(None) };
}

/// "win+shift+<" becomes "Win + Shift + <".
pub fn pretty(keys: &str) -> String {
    let word = |w: &str| match w.trim() {
        "pageup" => "PageUp".to_string(),
        "pagedown" => "PageDown".to_string(),
        w => {
            let mut c = w.chars();
            c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
        }
    };
    keys.split('+').map(word).collect::<Vec<_>>().join(" + ")
}

/// Opens the popup, or closes it when it is open.
pub fn toggle(rows: Vec<(String, String)>) {
    let count = rows.len() as i32 + 1; // One more for the closing hint.
    ROWS.set(rows.into_iter().map(|(k, d)| (pretty(&k), d)).collect());
    popup::toggle("GhostpaneHelp", "Ghostpane shortcuts", wndproc, |dpi, room| {
        let scale = |v: i32| v * dpi / 96;
        let (pad, title, width) = (scale(24), scale(48), scale(620).min(room.0));
        // Tighten the rows if the screen is too short for them.
        let row = scale(28).min((room.1 * 9 / 10 - 2 * pad - title) / count);
        METRICS.set(Some(Metrics { pad, title, row, keys: scale(240), width }));
        (width, 2 * pad + title + row * count)
    });
}

fn paint(hwnd: HWND) {
    let Some(m) = METRICS.get() else { return };
    popup::paint(hwnd, |c| {
        let big = Font::new(m.title * 5 / 12, true);
        let bold = Font::new(m.row * 15 / 28, true);
        let plain = Font::new(m.row * 15 / 28, false);
        let line = |x: i32, y: i32, height: i32| Rect::new(x, y, m.width - m.pad, y + height);
        let title = line(m.pad, m.pad / 2, m.title);
        c.text("Ghostpane shortcuts", &big, popup::TITLE, title, Align::Left);
        let mut y = m.pad + m.title;
        ROWS.with_borrow(|rows| {
            for (keys, about) in rows {
                c.text(keys, &bold, popup::KEYS, line(m.pad, y, m.row), Align::Left);
                c.text(about, &plain, popup::TEXT, line(m.pad + m.keys, y, m.row), Align::Left);
                y += m.row;
            }
        });
        let hint = line(m.pad, y + m.pad / 2, m.row);
        c.text("Esc or click to close", &plain, popup::FAINT, hint, Align::Left);
    });
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => paint(hwnd),
        WM_LBUTTONUP => popup::close(hwnd, true),
        _ => return popup::default(hwnd, msg, w, l),
    }
    0
}

#[cfg(test)]
mod tests {
    #[test]
    fn keys_read_well() {
        assert_eq!(super::pretty("win+shift+<"), "Win + Shift + <");
        assert_eq!(super::pretty("ctrl+alt+f11"), "Ctrl + Alt + F11");
        assert_eq!(super::pretty("win+pageup"), "Win + PageUp");
    }
}
