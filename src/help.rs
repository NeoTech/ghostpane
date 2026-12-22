//! The shortcut help popup. Esc, a click, the shortcut again or clicking away
//! closes it.

use crate::win::{self, wide};
use std::cell::{Cell, RefCell};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const fn rgb(r: u32, g: u32, b: u32) -> COLORREF {
    r | g << 8 | b << 16
}
const BACK: COLORREF = rgb(0x1f, 0x1c, 0x2b);
const TITLE: COLORREF = rgb(0xff, 0xff, 0xff);
const KEYS: COLORREF = rgb(0xb9, 0xa5, 0xfc);
const TEXT: COLORREF = rgb(0xdd, 0xda, 0xe8);
const FAINT: COLORREF = rgb(0x9a, 0x95, 0xad);

/// Sizes in pixels, already scaled for the monitor.
#[derive(Clone, Copy, Default)]
struct Metrics {
    pad: i32,
    title: i32,
    row: i32,
    keys: i32,
}

struct Popup {
    hwnd: HWND,
    /// Gets the focus back afterwards.
    previous: HWND,
}

thread_local! {
    static OPEN: Cell<Option<Popup>> = const { Cell::new(None) };
    static ROWS: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
    static METRICS: Cell<Metrics> = const { Cell::new(Metrics { pad: 0, title: 0, row: 0, keys: 0 }) };
}

/// "win+shift+<" becomes "Win + Shift + <".
fn pretty(keys: &str) -> String {
    let word = |w: &str| {
        let mut c = w.trim().chars();
        c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
    };
    keys.split('+').map(word).collect::<Vec<_>>().join(" + ")
}

/// Opens the popup, or closes it when it is open.
pub fn toggle(rows: Vec<(String, String)>) {
    if let Some(open) = OPEN.take() {
        unsafe { DestroyWindow(open.hwnd) };
        if !open.previous.is_null() {
            win::focus(open.previous);
        }
        return;
    }
    let count = rows.len() as i32 + 1; // One more for the closing hint.
    ROWS.set(rows.into_iter().map(|(k, d)| (pretty(&k), d)).collect());
    let class = wide("GhostpaneHelp");
    unsafe {
        let previous = GetForegroundWindow();
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromWindow(previous, MONITOR_DEFAULTTOPRIMARY), &mut info);
        let work = info.rcWork;

        let instance = GetModuleHandleW(null());
        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = instance;
        wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc); // Fails harmlessly the second time.
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            wide("Ghostpane shortcuts").as_ptr(),
            WS_POPUP,
            work.left,
            work.top,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            return;
        }
        let scale = |v: i32| v * GetDpiForWindow(hwnd) as i32 / 96;
        let (pad, title) = (scale(24), scale(48));
        // Tighten the rows if the screen is too short for them.
        let room = (work.bottom - work.top) * 9 / 10 - 2 * pad - title;
        let m = Metrics { pad, title, row: scale(28).min(room / count), keys: scale(240) };
        METRICS.set(m);
        let w = scale(620).min(work.right - work.left);
        let h = 2 * pad + title + m.row * count;
        let round = DWMWCP_ROUND;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as _,
            &round as *const _ as _,
            size_of_val(&round) as u32,
        );
        let x = work.left + (work.right - work.left - w) / 2;
        let y = work.top + (work.bottom - work.top - h) / 2;
        SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_SHOWWINDOW);
        win::focus(hwnd);
        OPEN.set(Some(Popup { hwnd, previous }));
    }
}

unsafe fn paint(hwnd: HWND) {
    let m = METRICS.get();
    let mut ps: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(hwnd, &mut ps);
    let mut area: RECT = zeroed();
    GetClientRect(hwnd, &mut area);
    let brush = CreateSolidBrush(BACK);
    FillRect(dc, &area, brush);
    DeleteObject(brush as _);
    SetBkMode(dc, TRANSPARENT as _);

    let face = wide("Segoe UI");
    let font = |height: i32, weight: u32| {
        CreateFontW(
            -height, 0, 0, 0, weight as _, 0, 0, 0, DEFAULT_CHARSET as _, OUT_DEFAULT_PRECIS as _,
            CLIP_DEFAULT_PRECIS as _, CLEARTYPE_QUALITY as _, 0, face.as_ptr(),
        )
    };
    let write = |text: &str, font: HFONT, color: COLORREF, x: i32, y: i32, height: i32| {
        let old = SelectObject(dc, font as _);
        SetTextColor(dc, color);
        let mut r = RECT { left: x, top: y, right: area.right - m.pad, bottom: y + height };
        let flags = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS;
        DrawTextW(dc, wide(text).as_ptr(), -1, &mut r, flags);
        SelectObject(dc, old);
    };
    let (big, bold, plain) = (
        font(m.title * 5 / 12, FW_SEMIBOLD),
        font(m.row * 15 / 28, FW_SEMIBOLD),
        font(m.row * 15 / 28, FW_NORMAL),
    );
    write("Ghostpane shortcuts", big, TITLE, m.pad, m.pad / 2, m.title);
    let mut y = m.pad + m.title;
    ROWS.with_borrow(|rows| {
        for (keys, about) in rows {
            write(keys, bold, KEYS, m.pad, y, m.row);
            write(about, plain, TEXT, m.pad + m.keys, y, m.row);
            y += m.row;
        }
    });
    write("Esc or click to close", plain, FAINT, m.pad, y + m.pad / 2, m.row);
    for f in [big, bold, plain] {
        DeleteObject(f as _);
    }
    EndPaint(hwnd, &ps);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => paint(hwnd),
        WM_LBUTTONUP | WM_CLOSE => close(hwnd, true),
        WM_KEYDOWN if w == VK_ESCAPE as usize => close(hwnd, true),
        // The user went elsewhere, so leave the focus there.
        WM_ACTIVATE if w & 0xffff == WA_INACTIVE as usize => close(hwnd, false),
        _ => return DefWindowProcW(hwnd, msg, w, l),
    }
    0
}

fn close(hwnd: HWND, give_back_focus: bool) {
    // Empty when already closing: destroying the window deactivates it too.
    if let Some(open) = OPEN.take() {
        unsafe { DestroyWindow(hwnd) };
        if give_back_focus && !open.previous.is_null() {
            win::focus(open.previous);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn keys_read_well() {
        assert_eq!(super::pretty("win+shift+<"), "Win + Shift + <");
        assert_eq!(super::pretty("ctrl+alt+f11"), "Ctrl + Alt + F11");
    }
}
