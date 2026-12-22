//! Helpers for looking at and moving other programs' windows.
//!
//! Nothing here waits for another program: moves are queued to the owning
//! thread, so a hung window cannot hang Ghostpane.

use crate::tree::Rect;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Copies text into a fixed, NUL-terminated buffer, cutting it if needed.
pub fn copy_wide(dst: &mut [u16], s: &str) {
    let max = dst.len() - 1;
    let mut n = 0;
    for u in s.encode_utf16().take(max) {
        dst[n] = u;
        n += 1;
    }
    dst[n] = 0;
}

fn from_win(r: RECT) -> Rect {
    Rect::new(r.left, r.top, r.right, r.bottom)
}

/// The rectangle the user sees, without the invisible resize borders.
pub fn frame(hwnd: HWND) -> Option<Rect> {
    let mut r: RECT = unsafe { zeroed() };
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as _,
            &mut r as *mut _ as _,
            size_of::<RECT>() as u32,
        )
    };
    (hr >= 0).then(|| from_win(r))
}

pub fn is_minimized(hwnd: HWND) -> bool {
    unsafe { IsIconic(hwnd) != 0 }
}

/// Moves a window so its visible frame fills `to`. False if Windows refuses,
/// which happens for programs running as administrator.
pub fn place(hwnd: HWND, to: Rect) -> bool {
    unsafe {
        if IsIconic(hwnd) != 0 {
            return true; // Placed when it is restored.
        }
        let zoomed = IsZoomed(hwnd) != 0;
        let mut outer: RECT = zeroed();
        if GetWindowRect(hwnd, &mut outer) == 0 {
            return false;
        }
        let outer = from_win(outer);
        let seen = frame(hwnd).unwrap_or(outer);
        if zoomed {
            ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE);
        } else if seen == to {
            return true;
        }
        let l = to.l - (seen.l - outer.l);
        let t = to.t - (seen.t - outer.t);
        let r = to.r + (outer.r - seen.r);
        let b = to.b + (outer.b - seen.b);
        SetWindowPos(
            hwnd,
            null_mut(),
            l,
            t,
            r - l,
            b - t,
            SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        ) != 0
    }
}

pub fn placement(hwnd: HWND) -> WINDOWPLACEMENT {
    unsafe {
        let mut p: WINDOWPLACEMENT = zeroed();
        p.length = size_of::<WINDOWPLACEMENT>() as u32;
        GetWindowPlacement(hwnd, &mut p);
        p
    }
}

/// Puts a window back where it was before it was docked.
pub fn restore(hwnd: HWND, saved: &WINDOWPLACEMENT) {
    let mut p = *saved;
    p.flags |= WPF_ASYNCWINDOWPLACEMENT;
    p.showCmd = if is_minimized(hwnd) {
        SW_SHOWMINNOACTIVE as _
    } else if saved.showCmd == SW_SHOWMAXIMIZED as u32 {
        SW_SHOWMAXIMIZED as _
    } else {
        SW_SHOWNOACTIVATE as _
    };
    unsafe { SetWindowPlacement(hwnd, &p) };
}

fn cloaked(hwnd: HWND) -> u32 {
    let mut value = 0u32;
    unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as _, &mut value as *mut _ as _, 4) };
    value
}

/// Whether Explorer hides this window because it is on another virtual desktop.
/// Not known for minimized windows, which some programs cloak anyway.
pub fn on_other_desktop(hwnd: HWND) -> bool {
    !is_minimized(hwnd) && cloaked(hwnd) & DWM_CLOAKED_SHELL != 0
}

/// Whether this is an ordinary top-level program window, on any desktop.
pub fn ordinary(hwnd: HWND) -> bool {
    unsafe {
        if hwnd.is_null()
            || IsWindowVisible(hwnd) == 0
            || GetAncestor(hwnd, GA_ROOT) != hwnd
            || !GetWindow(hwnd, GW_OWNER).is_null()
            || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0
        {
            return false;
        }
        let mut buf = [0u16; 128];
        let n = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        !matches!(
            class.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Windows.UI.Core.CoreWindow"
                | "XamlExplorerHostIslandWindow"
        )
    }
}

/// Whether this window can be docked: an ordinary one on the current desktop.
pub fn dockable(hwnd: HWND) -> bool {
    ordinary(hwnd) && cloaked(hwnd) == 0
}

/// Whether arranging everything should include this window. Leaves out minimized
/// windows, fixed-size ones, and those Windows won't let us move.
pub fn arrangeable(hwnd: HWND) -> bool {
    let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
    let nothing = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    !is_minimized(hwnd)
        && style & (WS_THICKFRAME | WS_MAXIMIZEBOX) != 0
        && unsafe { SetWindowPos(hwnd, null_mut(), 0, 0, 0, 0, nothing) } != 0
}

/// Puts a window above the others without giving it the focus, or right behind `under`.
pub fn raise(hwnd: HWND, under: Option<HWND>) {
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    unsafe { SetWindowPos(hwnd, under.unwrap_or(HWND_TOP), 0, 0, 0, 0, flags) };
}

/// The ID of the process a window belongs to.
pub fn process(hwnd: HWND) -> u32 {
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut id) };
    id
}

/// The top-level window at a point on the screen.
pub fn at(point: (i32, i32)) -> HWND {
    unsafe { GetAncestor(WindowFromPoint(POINT { x: point.0, y: point.1 }), GA_ROOT) }
}

pub fn title(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// Whether a window has this text in its title. Upper and lower case are the same.
pub fn matches(hwnd: HWND, text: &str) -> bool {
    title(hwnd).to_lowercase().contains(&text.to_lowercase())
}

/// Every ordinary window on every desktop, frontmost first.
fn all() -> Vec<HWND> {
    unsafe extern "system" fn each(hwnd: HWND, out: LPARAM) -> i32 {
        if ordinary(hwnd) {
            (*(out as *mut Vec<HWND>)).push(hwnd);
        }
        1
    }
    let mut out = Vec::new();
    unsafe { EnumWindows(Some(each), &mut out as *mut _ as LPARAM) };
    out
}

/// Every window that can be docked, frontmost first.
pub fn all_dockable() -> Vec<HWND> {
    all().into_iter().filter(|&h| cloaked(h) == 0).collect()
}

/// Windows that may be on another desktop. Explorer also hides store apps it has
/// suspended this way, so the desktop they claim to be on still has to be checked.
pub fn all_elsewhere() -> Vec<HWND> {
    all().into_iter().filter(|&h| on_other_desktop(h)).collect()
}

/// The focused window, if it is one that can be docked.
pub fn focused() -> Option<HWND> {
    let hwnd = unsafe { GetForegroundWindow() };
    dockable(hwnd).then_some(hwnd)
}

pub fn focus(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindowAsync(hwnd, SW_RESTORE);
        }
        // Windows only lets the process behind the latest input change the focus.
        // An empty mouse event makes that us, without any visible effect.
        let mut input: INPUT = zeroed();
        input.r#type = INPUT_MOUSE;
        SendInput(1, &input, size_of::<INPUT>() as i32);
        SetForegroundWindow(hwnd);
    }
}

pub fn cursor() -> (i32, i32) {
    let mut p: POINT = unsafe { zeroed() };
    unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

pub fn key_down(vk: u16) -> bool {
    unsafe { GetAsyncKeyState(vk as i32) < 0 }
}

/// Device name and work area (the screen minus the taskbar) of every monitor.
pub fn monitors() -> Vec<(String, Rect)> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> i32 {
        let out = &mut *(out as *mut Vec<(String, Rect)>);
        let mut info: MONITORINFOEXW = zeroed();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(m, &mut info as *mut _ as _) != 0 {
            let len = info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len());
            out.push((
                String::from_utf16_lossy(&info.szDevice[..len]),
                from_win(info.monitorInfo.rcWork),
            ));
        }
        1
    }
    let mut out = Vec::new();
    unsafe { EnumDisplayMonitors(null_mut(), null(), Some(each), &mut out as *mut _ as LPARAM) };
    out
}
