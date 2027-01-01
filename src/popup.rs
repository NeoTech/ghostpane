//! What Ghostpane's own windows share: opening and closing a popup, and drawing.

use crate::tree::Rect;
use crate::win::{self, wide};
use std::cell::Cell;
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
pub const BACK: COLORREF = rgb(0x1f, 0x1c, 0x2b);
pub const RAISED: COLORREF = rgb(0x33, 0x2e, 0x47);
pub const HOVER: COLORREF = rgb(0x45, 0x3f, 0x60);
pub const ACCENT: COLORREF = rgb(0x8b, 0x7c, 0xf6);
pub const DANGER: COLORREF = rgb(0xd1, 0x34, 0x38);
pub const TITLE: COLORREF = rgb(0xff, 0xff, 0xff);
pub const KEYS: COLORREF = rgb(0xb9, 0xa5, 0xfc);
pub const TEXT: COLORREF = rgb(0xdd, 0xda, 0xe8);
pub const FAINT: COLORREF = rgb(0x9a, 0x95, 0xad);

pub type Proc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

/// Creates a hidden borderless window with rounded corners.
pub fn window(class: &str, title: &str, extra: WINDOW_EX_STYLE, proc: Proc) -> HWND {
    let class = wide(class);
    unsafe {
        let instance = GetModuleHandleW(null());
        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(proc);
        wc.hInstance = instance;
        wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc); // Fails harmlessly the second time.
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | extra,
            class.as_ptr(),
            wide(title).as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        let round = DWMWCP_ROUND;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as _,
            &round as *const _ as _,
            size_of_val(&round) as u32,
        );
        hwnd
    }
}

struct Popup {
    class: &'static str,
    hwnd: HWND,
    /// Gets the focus back afterwards.
    previous: HWND,
}

thread_local!(static OPEN: Cell<Option<Popup>> = const { Cell::new(None) });

/// Opens a popup in the middle of the monitor in use, replacing any other one. If this
/// very popup is open, closes it instead. `size` gets the DPI and the room there is.
pub fn toggle(
    class: &'static str,
    title: &str,
    proc: Proc,
    size: impl FnOnce(i32, (i32, i32)) -> (i32, i32),
) {
    if let Some(open) = OPEN.take() {
        unsafe { DestroyWindow(open.hwnd) };
        if !open.previous.is_null() {
            win::focus(open.previous);
        }
        if open.class == class {
            return;
        }
    }
    unsafe {
        let previous = GetForegroundWindow();
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromWindow(previous, MONITOR_DEFAULTTOPRIMARY), &mut info);
        let work = info.rcWork;
        let hwnd = window(class, title, 0, proc);
        if hwnd.is_null() {
            return;
        }
        // Put it on its monitor first: that decides the DPI.
        SetWindowPos(hwnd, HWND_TOPMOST, work.left, work.top, 1, 1, SWP_NOACTIVATE);
        let room = (work.right - work.left, work.bottom - work.top);
        let (w, h) = size(GetDpiForWindow(hwnd) as i32, room);
        let (x, y) = (work.left + (room.0 - w) / 2, work.top + (room.1 - h) / 2);
        SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_SHOWWINDOW);
        win::focus(hwnd);
        OPEN.set(Some(Popup { class, hwnd, previous }));
    }
}

pub fn close(hwnd: HWND, give_back_focus: bool) {
    // Empty when already closing: destroying the window deactivates it too.
    if let Some(open) = OPEN.take() {
        unsafe { DestroyWindow(hwnd) };
        if give_back_focus && !open.previous.is_null() {
            win::focus(open.previous);
        }
    }
}

/// Handles what a popup does not handle itself: Esc and clicking elsewhere close it.
pub fn default(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => close(hwnd, true),
        WM_KEYDOWN if w == VK_ESCAPE as usize => close(hwnd, true),
        // The user went elsewhere, so leave the focus there.
        WM_ACTIVATE if w & 0xffff == WA_INACTIVE as usize => close(hwnd, false),
        _ => return unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
    0
}

pub fn redraw(hwnd: HWND) {
    unsafe { InvalidateRect(hwnd, null(), 0) };
}

/// The mouse position in a mouse message.
pub fn point(l: LPARAM) -> (i32, i32) {
    (l as i16 as i32, (l >> 16) as i16 as i32)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
}

pub struct Font(HFONT);

impl Font {
    pub fn new(height: i32, bold: bool) -> Self {
        let weight = if bold { FW_SEMIBOLD } else { FW_NORMAL };
        let face = wide("Segoe UI");
        Self(unsafe {
            CreateFontW(
                -height,
                0,
                0,
                0,
                weight as _,
                0,
                0,
                0,
                DEFAULT_CHARSET as _,
                OUT_DEFAULT_PRECIS as _,
                CLIP_DEFAULT_PRECIS as _,
                CLEARTYPE_QUALITY as _,
                0,
                face.as_ptr(),
            )
        })
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.0 as _) };
    }
}

pub struct Canvas {
    dc: HDC,
}

impl Canvas {
    pub fn fill(&self, r: Rect, color: COLORREF) {
        let r = RECT { left: r.l, top: r.t, right: r.r, bottom: r.b };
        unsafe {
            let brush = CreateSolidBrush(color);
            FillRect(self.dc, &r, brush);
            DeleteObject(brush as _);
        }
    }

    /// A filled rectangle with smooth round corners, on a ground of the color `back`.
    pub fn round(&self, r: Rect, radius: i32, color: COLORREF, back: COLORREF) {
        let radius = radius.min(r.w() / 2).min(r.h() / 2).max(0);
        self.fill(r, color);
        for y in 0..radius {
            for x in 0..radius {
                let c = blend(color, back, corner(x, y, radius));
                for px in [r.l + x, r.r - 1 - x] {
                    for py in [r.t + y, r.b - 1 - y] {
                        unsafe { SetPixelV(self.dc, px, py, c) };
                    }
                }
            }
        }
    }

    pub fn text(&self, text: &str, font: &Font, color: COLORREF, r: Rect, align: Align) {
        let mut r = RECT { left: r.l, top: r.t, right: r.r, bottom: r.b };
        let side = if align == Align::Center { DT_CENTER } else { DT_LEFT };
        let flags = side | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS;
        unsafe {
            let old = SelectObject(self.dc, font.0 as _);
            SetTextColor(self.dc, color);
            DrawTextW(self.dc, wide(text).as_ptr(), -1, &mut r, flags);
            SelectObject(self.dc, old);
        }
    }
}

/// How much of a pixel is inside a round corner, 0 to 16. The pixel (0, 0) is the outermost.
fn corner(x: i32, y: i32, radius: i32) -> u32 {
    // 4 x 4 points in each pixel, in eighths of a pixel.
    let point = |n: i32, i: i32| (radius - n) * 8 - 2 * i - 1;
    let inside = |i: i32| {
        let (dx, dy) = (point(x, i % 4), point(y, i / 4));
        dx * dx + dy * dy <= radius * radius * 64
    };
    (0..16).filter(|&i| inside(i)).count() as u32
}

/// `part` sixteenths of `a`, the rest `b`.
fn blend(a: COLORREF, b: COLORREF, part: u32) -> COLORREF {
    let mix = |shift: u32| ((a >> shift & 0xff) * part + (b >> shift & 0xff) * (16 - part) + 8) / 16;
    rgb(mix(0), mix(8), mix(16))
}

/// How wide a text is in pixels.
pub fn text_width(hwnd: HWND, text: &str, font: &Font) -> i32 {
    unsafe {
        let dc = GetDC(hwnd);
        let old = SelectObject(dc, font.0 as _);
        let text = wide(text);
        let mut size: SIZE = zeroed();
        GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32 - 1, &mut size);
        SelectObject(dc, old);
        ReleaseDC(hwnd, dc);
        size.cx
    }
}

/// Handles WM_PAINT. Draws off screen first, so nothing flickers.
pub fn paint(hwnd: HWND, draw: impl FnOnce(&Canvas)) {
    unsafe {
        let mut ps: PAINTSTRUCT = zeroed();
        let screen = BeginPaint(hwnd, &mut ps);
        let mut r: RECT = zeroed();
        GetClientRect(hwnd, &mut r);
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, r.right, r.bottom);
        let old = SelectObject(dc, bitmap as _);
        SetBkMode(dc, TRANSPARENT as _);
        let canvas = Canvas { dc };
        canvas.fill(Rect::new(0, 0, r.right, r.bottom), BACK);
        draw(&canvas);
        BitBlt(screen, 0, 0, r.right, r.bottom, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old);
        DeleteObject(bitmap as _);
        DeleteDC(dc);
        EndPaint(hwnd, &ps);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_are_round_and_smooth() {
        for radius in [3, 6, 12] {
            assert_eq!(corner(0, 0, radius), 0, "the tip is outside");
            assert_eq!(corner(radius - 1, radius - 1, radius), 16, "the middle is inside");
            let all: Vec<u32> = (0..radius * radius).map(|i| corner(i % radius, i / radius, radius)).collect();
            assert!(all.iter().any(|&c| c > 0 && c < 16), "no smooth edge");
            // As much as a quarter of a circle, within 3 %.
            let area = all.iter().sum::<u32>() as f64 / 16.0;
            let circle = std::f64::consts::PI * (radius * radius) as f64 / 4.0;
            assert!((area - circle).abs() < 0.03 * circle, "{area} {circle}");
        }
    }

    #[test]
    fn colors_blend() {
        assert_eq!(blend(ACCENT, BACK, 16), ACCENT);
        assert_eq!(blend(ACCENT, BACK, 0), BACK);
        assert_eq!(blend(rgb(0, 100, 200), rgb(100, 0, 0), 8), rgb(50, 50, 100));
    }
}
