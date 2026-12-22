//! Ghostpane: tmux-style panes for the windows on your desktop.
//!
//! Windows are only ever moved and resized from outside. Nothing is injected
//! into, reparented under, or owned by Ghostpane, so quitting (or crashing)
//! leaves every program running exactly where it is.

#![windows_subsystem = "windows"]

mod app;
mod arranger;
mod config;
mod crash;
mod desktop;
mod help;
mod hooks;
mod icon;
mod ipc;
mod overlay;
mod pattern;
mod popup;
mod splitter;
mod tabs;
mod tray;
mod tree;
mod update;
mod win;

use app::{saved, App};
use config::ACTIONS;
use update::State;
use std::cell::{Cell, RefCell};
use std::mem::zeroed;
use std::ptr::{null, null_mut};
use win::wide;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const MSG_TRAY: u32 = WM_APP + 1;
pub const MSG_ACTION: u32 = WM_APP + 2;
pub const MSG_EVENT: u32 = WM_APP + 3;
pub const MSG_HOOK_FAILED: u32 = WM_APP + 4;
pub const MSG_SHORTCUTS: u32 = WM_APP + 5;
pub const MSG_UPDATE: u32 = WM_APP + 6;
pub const MSG_DESKTOP: u32 = WM_APP + 7;
pub const MSG_TAB: u32 = WM_APP + 8;
pub const MSG_ARRANGER: u32 = WM_APP + 9;
pub const MSG_ARRANGE: u32 = WM_APP + 10;
pub const MSG_HOLD: u32 = WM_APP + 11;
pub const MSG_SPLIT: u32 = WM_APP + 12;

pub const TIMER_SETTLE: usize = 1;
pub const TIMER_HIDE: usize = 2;
pub const TIMER_DRAG: usize = 3;
/// Passed by the installer when it starts Ghostpane after an update.
const UPDATED: &str = "--updated";

const FIRST_CHECK_MS: u32 = 10_000;
const DAY_MS: u32 = 24 * 60 * 60 * 1000;

/// Marks the copy that does the work; see `detach`.
pub const BACKGROUND: &str = "--background";

const TIMER_DISPLAY: usize = 4;
const TIMER_UPDATE: usize = 5;
pub const TIMER_DESKTOP: usize = 6;
pub const TIMER_TABS: usize = 7;
pub const TIMER_SAVE: usize = 8;
pub const TIMER_HOLD: usize = 9;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static KEYS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// The new version the user has been told about, to say it only once.
    static ANNOUNCED: RefCell<String> = const { RefCell::new(String::new()) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

/// Runs `f` on the app, or returns None if another call is still inside. That
/// cannot happen for posted messages, only for sent ones (WM_COPYDATA).
fn try_app<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

fn with_app(f: impl FnOnce(&mut App)) {
    try_app(f);
}

/// Reloads the settings. Returns what is wrong with them, if anything.
fn reload(hwnd: HWND) -> Vec<String> {
    let (gap, modifiers, errors) = load_config(hwnd);
    with_app(|a| {
        a.set_modifiers(modifiers);
        a.set_gap(gap);
        a.flash();
    });
    errors
}

/// Installs the newest version, or shows where to get it when this copy did not
/// come from the installer.
fn install_update(hwnd: HWND) {
    if update::installed() {
        update::start(hwnd, true, true);
    } else {
        open(hwnd, update::RELEASES, null());
    }
}

fn update_news(hwnd: HWND, asked: bool) {
    let say = |text: &str| tray::notify(hwnd, "Ghostpane", text);
    match update::state() {
        State::Available(v) => {
            if ANNOUNCED.replace(v.clone()) != v || asked {
                say(&format!("Version {v} is available. Right-click the ghost to update."));
            }
        }
        State::Installing(v) => say(&format!("Updating to {v}. Ghostpane restarts by itself.")),
        State::UpToDate if asked => say(&format!("{} is the newest version.", update::VERSION)),
        State::Failed(e) if asked => tray::notify(hwnd, "Ghostpane could not update", &e),
        _ => {}
    }
}

/// Handles a request from ghostctl.
unsafe fn command(hwnd: HWND, from: HWND, l: LPARAM) -> LRESULT {
    let Some(text) = ipc::receive(l) else { return 0 };
    let args: Vec<&str> = text.split('\n').collect();
    let result = match args[..] {
        ["quit"] => {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
            Ok(String::new())
        }
        ["version"] => Ok(format!("{}\n{}", update::VERSION, update::describe())),
        ["update"] if !update::installed() => Err(format!(
            "This copy was not set up by the installer. Get the newest version at {}",
            update::RELEASES
        )),
        ["update"] if update::start(hwnd, true, true) => {
            Ok("Looking for a new version. If there is one, Ghostpane installs it and restarts.".into())
        }
        ["update"] => Err("Already checking for updates, try again in a moment.".into()),
        ["reload"] => match reload(hwnd) {
            errors if errors.is_empty() => Ok(String::new()),
            errors => Err(errors.join("\n")),
        },
        _ => match try_app(|a| a.command(&args)) {
            Some(result) => result,
            None => return 0, // Busy: ghostctl tries again.
        },
    };
    let (code, answer) = match result {
        Ok(text) => (ipc::OK, text),
        Err(text) => (ipc::FAILED, text),
    };
    if !answer.is_empty() {
        ipc::send(from, hwnd, &answer);
    }
    code
}

/// Keeps track of the last steps for the crash log.
fn note(msg: u32, w: WPARAM, l: LPARAM) {
    let (what, number) = match msg {
        MSG_ACTION => (ACTIONS.get(w).map_or("shortcut", |a| a.0), 0),
        MSG_EVENT => match w as u32 {
            EVENT_SYSTEM_FOREGROUND => ("focus went to window", l),
            EVENT_SYSTEM_MOVESIZESTART => ("drag started, window", l),
            EVENT_SYSTEM_MOVESIZEEND => ("drag ended, window", l),
            _ => return,
        },
        MSG_TAB => ("tab clicked, window", l),
        MSG_ARRANGER => ("arranger", 0),
        MSG_SPLIT => ("pane button clicked, pane", l),
        MSG_SHORTCUTS => ("shortcut list", 0),
        MSG_TRAY if matches!(l as u32, WM_LBUTTONUP | WM_RBUTTONUP) => ("tray icon", l),
        WM_COPYDATA => ("ghostctl", 0),
        WM_DISPLAYCHANGE => ("display change", 0),
        WM_CLOSE => ("close", 0),
        _ => return,
    };
    crash::note(what, number);
}

/// Applies the settings. Returns what the app needs, the gap and the modifiers that
/// show tabs and split buttons, and what is wrong with the file.
fn load_config(hwnd: HWND) -> (i32, [u8; 3], Vec<String>) {
    let (mut config, first_run) = config::load();
    let modifiers = [config.tab_modifiers(), config.split_modifiers(), config.select_modifiers()];
    if config.start_with_windows.is_some_and(|on| !(on && tray::autostart()) && !tray::set_autostart(on)) {
        config.errors.push("could not change the Windows startup entry".into());
    }
    hooks::set_bindings(config.bindings);
    unsafe {
        if config.update_check {
            SetTimer(hwnd, TIMER_UPDATE, FIRST_CHECK_MS, None);
        } else {
            KillTimer(hwnd, TIMER_UPDATE);
        }
    }
    if !config.errors.is_empty() {
        tray::notify(hwnd, "Check your Ghostpane settings", &config.errors.join("\n"));
    } else if first_run {
        let text = format!(
            "Focus a window and press {} to split the screen. Right-click the ghost to see all shortcuts.",
            config.keys[0]
        );
        tray::notify(hwnd, "Ghostpane is running", &text);
    }
    KEYS.set(config.keys);
    (config.gap, modifiers, config.errors)
}

fn show_shortcuts() {
    let mut rows: Vec<(String, String)> = KEYS.with_borrow(|keys| {
        let bound = ACTIONS.iter().zip(keys).filter(|(_, keys)| !keys.is_empty());
        bound.map(|(action, keys)| (keys.clone(), action.3.to_string())).collect()
    });
    rows.push(("ctrl+drag".into(), "Drop a window into a pane".into()));
    help::toggle(rows);
}

/// Opens a program, file or web page.
fn open(hwnd: HWND, what: &str, arguments: *const u16) {
    let (verb, what) = (wide("open"), wide(what));
    unsafe {
        ShellExecuteW(hwnd, verb.as_ptr(), what.as_ptr(), arguments, null(), SW_SHOWNORMAL);
    }
}

fn open_arranger(hwnd: HWND) {
    if let Some(windows) = try_app(|a| a.arrangeable("").len()) {
        arranger::toggle(hwnd, windows);
    }
}

fn open_menu(hwnd: HWND) {
    match tray::menu(hwnd) {
        tray::CMD_SHOW => with_app(App::flash),
        tray::CMD_ARRANGE => open_arranger(hwnd),
        tray::CMD_KEYS => show_shortcuts(),
        tray::CMD_RESET => with_app(App::reset),
        tray::CMD_SETTINGS => {
            // Notepad by name: .conf files usually have no program assigned.
            let file = wide(&format!("\"{}\"", config::path().display()));
            open(hwnd, "notepad.exe", file.as_ptr());
        }
        tray::CMD_RELOAD => {
            reload(hwnd);
        }
        tray::CMD_AUTOSTART => {
            // Through the settings file, so that the two never disagree.
            match config::save_start_with_windows(!tray::autostart()) {
                Ok(()) => drop(reload(hwnd)),
                Err(e) => tray::notify(hwnd, "Cannot save the settings", &e.to_string()),
            }
        }
        tray::CMD_CHECK => {
            update::start(hwnd, true, false);
        }
        tray::CMD_UPDATE => install_update(hwnd),
        tray::CMD_EXIT => unsafe {
            DestroyWindow(hwnd);
        },
        _ => {}
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    note(msg, w, l);
    match msg {
        MSG_ACTION => with_app(|a| a.act(ACTIONS[w].1)),
        MSG_EVENT => with_app(|a| a.on_event(w as u32, l as HWND)),
        MSG_DESKTOP => with_app(App::desktop_done),
        MSG_TAB => win::focus(l as HWND),
        MSG_HOLD => with_app(App::hold_start),
        MSG_SPLIT => with_app(|a| a.button_clicked(w, l as u32)),
        MSG_ARRANGER => open_arranger(hwnd),
        MSG_ARRANGE => {
            if let Some((mode, pattern)) = arranger::choice() {
                with_app(|a| drop(a.arrange(mode, pattern, "")));
            }
        }
        MSG_UPDATE => update_news(hwnd, w != 0),
        MSG_SHORTCUTS => show_shortcuts(),
        MSG_TRAY => match l as u32 {
            WM_LBUTTONUP => with_app(App::flash),
            WM_RBUTTONUP => open_menu(hwnd),
            _ => {}
        },
        WM_COPYDATA => return command(hwnd, w as HWND, l),
        MSG_HOOK_FAILED => {
            tray::notify(hwnd, "Ghostpane", "Windows refused the keyboard hook. Shortcuts are off.")
        }
        WM_TIMER if w == TIMER_DISPLAY => {
            KillTimer(hwnd, TIMER_DISPLAY);
            tray::update(hwnd);
            with_app(App::refresh_monitors);
        }
        WM_TIMER if w == TIMER_UPDATE => {
            SetTimer(hwnd, TIMER_UPDATE, DAY_MS, None);
            update::start(hwnd, false, false);
        }
        WM_TIMER => with_app(|a| a.on_timer(w)),
        // These come in bursts, and are sent rather than posted: wait for quiet.
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
            SetTimer(hwnd, TIMER_DISPLAY, 500, None);
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
        }
        // Signing out or shutting down. The process may end right after this.
        WM_ENDSESSION if w != 0 => {
            saved::clear();
            crash::closed("Windows is signing out");
        }
        WM_DESTROY => {
            tray::remove(hwnd);
            PostQuitMessage(0);
        }
        // Explorer restarted, so the icon has to be added again.
        _ if msg == TASKBAR_CREATED.get() && msg != 0 => tray::update(hwnd),
        _ => return DefWindowProcW(hwnd, msg, w, l),
    }
    0
}

/// Starts a second copy that shares nothing with the shell and returns. Shells
/// such as Git Bash, and scripts, otherwise wait until Ghostpane exits.
fn detach() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let mut line = wide(&format!("\"{}\" {BACKGROUND}", exe.display()));
    unsafe {
        let mut startup: STARTUPINFOW = zeroed();
        startup.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        let mut process: PROCESS_INFORMATION = zeroed();
        let started = CreateProcessW(
            null(),
            line.as_mut_ptr(),
            null(),
            null(),
            0, // Inherit nothing: an inherited pipe would keep the shell waiting.
            0,
            null(),
            null(),
            &startup,
            &mut process,
        ) != 0;
        if started {
            CloseHandle(process.hProcess);
            CloseHandle(process.hThread);
        }
        started
    }
}

fn main() {
    if let Some(kind) = std::env::args().skip_while(|a| a != "--crash-test").nth(1) {
        crash::start();
        return crash::test(&kind);
    }
    if !std::env::args().any(|a| a == BACKGROUND) && detach() {
        return;
    }
    unsafe {
        CreateMutexW(null(), 0, wide("Local\\Ghostpane.SingleInstance").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        crash::start();
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let instance = GetModuleHandleW(null());
        let class = wide("Ghostpane");
        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = instance;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        TASKBAR_CREATED.set(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()));
        // Never shown, but a normal window: message-only ones miss broadcasts.
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.as_ptr(),
            class.as_ptr(),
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
        if hwnd.is_null() {
            return;
        }
        tray::update(hwnd);
        let (gap, modifiers, _) = load_config(hwnd);
        let mut app = App::new(hwnd, overlay::Overlay::new(instance), gap);
        app.set_modifiers(modifiers);
        APP.set(Some(app));
        let recovered = saved::take().is_some_and(|old| {
            try_app(|a| a.recover(&old)) == Some(true)
        });
        if recovered {
            crash::note("panes restored", 0);
        }
        hooks::start(hwnd);
        let updated = std::env::args().any(|a| a == UPDATED);
        let mut news = Vec::new();
        if updated {
            news.push(format!("Updated to {}.", update::VERSION));
        }
        if recovered {
            news.push("Your panes are back, with the windows that are still open.".into());
        }
        if !news.is_empty() {
            tray::notify(hwnd, "Ghostpane", &news.join(" "));
        }
        if updated {
            update::clean_up();
        }

        let mut msg = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        saved::clear();
        crash::closed("as asked");
    }
}
