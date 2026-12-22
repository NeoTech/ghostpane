//! The ghost in the tray, and the registry bits that go with it.

use crate::win::{copy_wide, wide};
use crate::update::{self, State};
use crate::{icon, MSG_TRAY};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const CMD_SHOW: usize = 1;
pub const CMD_KEYS: usize = 2;
pub const CMD_RESET: usize = 3;
pub const CMD_SETTINGS: usize = 4;
pub const CMD_RELOAD: usize = 5;
pub const CMD_AUTOSTART: usize = 6;
pub const CMD_EXIT: usize = 7;
pub const CMD_CHECK: usize = 8;
pub const CMD_UPDATE: usize = 9;
pub const CMD_ARRANGE: usize = 10;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const THEME_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut d: NOTIFYICONDATAW = unsafe { zeroed() };
    d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    d.hWnd = hwnd;
    d.uID = 1;
    d
}

fn light_taskbar() -> bool {
    let (mut value, mut size) = (0u32, 4u32);
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(THEME_KEY).as_ptr(),
            wide("SystemUsesLightTheme").as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            &mut value as *mut _ as _,
            &mut size,
        )
    };
    status == 0 && value != 0
}

/// Adds the icon, or redraws it when it is already there (after a theme change).
pub fn update(hwnd: HWND) {
    let rgb = if light_taskbar() { [0x2b, 0x2b, 0x2b] } else { [0xff, 0xff, 0xff] };
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON);
        let image = icon::image(size as u32, rgb);
        let handle = CreateIconFromResourceEx(
            image.as_ptr(),
            image.len() as u32,
            1,
            0x0003_0000,
            size,
            size,
            LR_DEFAULTCOLOR,
        );
        let mut d = data(hwnd);
        d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        d.uCallbackMessage = MSG_TRAY;
        d.hIcon = handle;
        copy_wide(&mut d.szTip, "Ghostpane");
        if Shell_NotifyIconW(NIM_MODIFY, &d) == 0 {
            Shell_NotifyIconW(NIM_ADD, &d);
        }
        DestroyIcon(handle); // The shell keeps its own copy.
    }
}

pub fn remove(hwnd: HWND) {
    unsafe { Shell_NotifyIconW(NIM_DELETE, &data(hwnd)) };
}

pub fn notify(hwnd: HWND, title: &str, text: &str) {
    let mut d = data(hwnd);
    d.uFlags = NIF_INFO;
    copy_wide(&mut d.szInfoTitle, title);
    copy_wide(&mut d.szInfo, text);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
}

/// Opens the menu and returns the chosen command, or 0.
pub fn menu(hwnd: HWND) -> usize {
    unsafe {
        let menu = CreatePopupMenu();
        let add = |id: usize, text: &str, flags: u32| {
            AppendMenuW(menu, MF_STRING | flags, id, wide(text).as_ptr());
        };
        let line = || AppendMenuW(menu, MF_SEPARATOR, 0, null());
        add(CMD_SHOW, "Show panes", 0);
        add(CMD_ARRANGE, "Arrange windows...", 0);
        add(CMD_KEYS, "Keyboard shortcuts", 0);
        line();
        add(CMD_RESET, "Release all windows and clear panes", 0);
        line();
        add(CMD_SETTINGS, "Edit settings", 0);
        add(CMD_RELOAD, "Reload settings", 0);
        match update::state() {
            State::Available(v) => add(CMD_UPDATE, &format!("Update to {v}"), 0),
            State::Installing(v) => add(0, &format!("Updating to {v}..."), MF_GRAYED),
            _ => add(CMD_CHECK, "Check for updates", 0),
        }
        add(CMD_AUTOSTART, "Start with Windows", if autostart() { MF_CHECKED } else { 0 });
        line();
        add(CMD_EXIT, "Exit (windows stay where they are)", 0);
        let (x, y) = crate::win::cursor();
        SetForegroundWindow(hwnd); // Otherwise a click elsewhere won't close it.
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let chosen = TrackPopupMenu(menu, flags, x, y, 0, hwnd, null());
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        chosen as usize
    }
}

fn run_command() -> Vec<u16> {
    let exe = std::env::current_exe().unwrap_or_default();
    wide(&format!("\"{}\" {}", exe.display(), crate::BACKGROUND))
}

/// Whether Windows starts this very copy of the program at sign-in.
pub fn autostart() -> bool {
    let mut buf = [0u16; 1024];
    let mut size = size_of_val(&buf) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(RUN_KEY).as_ptr(),
            wide("Ghostpane").as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr() as _,
            &mut size,
        )
    };
    status == 0 && buf.starts_with(&run_command())
}

/// Adds or removes the startup entry. Removing one that is not there is fine.
pub fn set_autostart(on: bool) -> bool {
    let (key, name, value) = (wide(RUN_KEY), wide("Ghostpane"), run_command());
    let status = unsafe {
        if on {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                value.as_ptr() as _,
                (value.len() * 2) as u32,
            )
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr())
        }
    };
    status == 0 || (!on && status == ERROR_FILE_NOT_FOUND)
}
