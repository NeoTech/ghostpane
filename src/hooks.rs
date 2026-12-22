//! Global input. Shortcuts use a low-level keyboard hook rather than
//! RegisterHotKey because Windows already owns several of the combinations
//! (Win+Shift+arrows, Win+minus). Only exact matches are taken; every other key
//! passes straight through and nothing is stored.

use crate::config::{Action, Binding, ACTIONS, ALT, CTRL, SHIFT, WIN};
use crate::{MSG_ACTION, MSG_EVENT, MSG_HOLD};
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Accessibility::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

static MAIN: AtomicIsize = AtomicIsize::new(0);
static KEYS: Mutex<Keys> = Mutex::new(Keys { bindings: Vec::new(), held: Vec::new() });

struct Keys {
    bindings: Vec<Binding>,
    /// Keys whose press we took, so that repeats and the release are taken too.
    held: Vec<u16>,
}

pub fn set_bindings(bindings: Vec<Binding>) {
    KEYS.lock().unwrap().bindings = bindings;
}

fn post(msg: u32, w: usize, l: isize) {
    unsafe { PostMessageW(MAIN.load(Ordering::Relaxed) as HWND, msg, w, l) };
}

/// The modifier keys that are down now.
pub fn modifiers() -> u8 {
    let down = |vk: u16| unsafe { GetAsyncKeyState(vk as i32) < 0 };
    let mut mods = 0;
    if down(VK_LWIN) || down(VK_RWIN) {
        mods |= WIN;
    }
    if down(VK_SHIFT) {
        mods |= SHIFT;
    }
    if down(VK_CONTROL) {
        mods |= CTRL;
    }
    if down(VK_MENU) {
        mods |= ALT;
    }
    mods
}

/// A key code that Windows assigns to nothing.
const MASK_KEY: u16 = 0xE8;

/// Windows opens the Start menu when Win goes down and up with nothing between.
/// We hide the key that was between, so send an unassigned one in its place.
pub fn mask_start_menu() {
    unsafe {
        let mut inputs: [INPUT; 2] = zeroed();
        for (i, flags) in [0, KEYEVENTF_KEYUP].into_iter().enumerate() {
            inputs[i].r#type = INPUT_KEYBOARD;
            inputs[i].Anonymous.ki.wVk = MASK_KEY;
            inputs[i].Anonymous.ki.dwFlags = flags;
        }
        SendInput(2, inputs.as_ptr(), size_of::<INPUT>() as i32);
    }
}

/// Set while the main window watches the modifiers, see `rearm`.
static WATCHED: AtomicBool = AtomicBool::new(false);
/// Whether another key went down since the first modifier did.
static OTHER_KEY: AtomicBool = AtomicBool::new(false);

/// Whether exactly these modifiers are held, and nothing was pressed along with them.
pub fn only_held(mods: u8) -> bool {
    mods != 0 && modifiers() == mods && !OTHER_KEY.load(Ordering::Relaxed)
}

/// Asks for a new MSG_HOLD when a modifier goes down again.
pub fn rearm() {
    WATCHED.store(false, Ordering::Relaxed);
}

/// Tells the main window when a modifier goes down, so that it need not keep looking.
fn watch_modifiers(vk: u16) {
    let is_modifier = matches!(
        vk,
        VK_LWIN | VK_RWIN | VK_SHIFT | VK_LSHIFT | VK_RSHIFT | VK_CONTROL | VK_LCONTROL
            | VK_RCONTROL | VK_MENU | VK_LMENU | VK_RMENU
    );
    if !is_modifier {
        if vk != MASK_KEY {
            OTHER_KEY.store(true, Ordering::Relaxed);
        }
        return;
    }
    if modifiers() == 0 {
        OTHER_KEY.store(false, Ordering::Relaxed);
    }
    if !WATCHED.swap(true, Ordering::Relaxed) {
        post(MSG_HOLD, 0, 0);
    }
}

/// Returns true when the key belongs to us and must not reach anyone else.
fn on_key(vk: u16, down: bool) -> bool {
    let mut keys = KEYS.lock().unwrap();
    let held = keys.held.iter().position(|&k| k == vk);
    if !down {
        if let Some(i) = held {
            keys.held.swap_remove(i);
        }
        return held.is_some();
    }
    if !keys.bindings.iter().any(|b| b.vk == vk) {
        return false;
    }
    let mods = modifiers();
    let Some(hit) = keys.bindings.iter().find(|b| b.vk == vk && b.mods == mods).copied() else {
        return held.is_some();
    };
    if held.is_none() {
        keys.held.push(vk);
    }
    drop(keys);
    // Holding a key repeats resizing only; repeated splitting would be a mess.
    if held.is_none() || matches!(ACTIONS[hit.action].1, Action::Resize(_)) {
        mask_start_menu();
        post(MSG_ACTION, hit.action, 0);
    }
    true
}

unsafe extern "system" fn keyboard(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let info = &*(l as *const KBDLLHOOKSTRUCT);
        let down = matches!(w as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        if down {
            watch_modifiers(info.vkCode as u16);
        }
        if on_key(info.vkCode as u16, down) {
            return 1;
        }
    }
    CallNextHookEx(null_mut(), code, w, l)
}

unsafe extern "system" fn event(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object == OBJID_WINDOW && child == 0 && !hwnd.is_null() {
        post(MSG_EVENT, event as usize, hwnd as isize);
    }
}

/// Starts both hooks on their own thread, so that slow work in the main thread
/// never delays typing. Windows removes the hooks when the process ends.
pub fn start(main: HWND) {
    MAIN.store(main as isize, Ordering::Relaxed);
    std::thread::spawn(|| unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        if SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), module, 0).is_null() {
            post(crate::MSG_HOOK_FAILED, 0, 0);
        }
        for (first, last) in [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_DESTROY, EVENT_OBJECT_DESTROY),
            (EVENT_OBJECT_HIDE, EVENT_OBJECT_HIDE),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_CLOAKED),
        ] {
            let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
            SetWinEventHook(first, last, null_mut(), Some(event), 0, 0, flags);
        }
        let mut msg = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&msg);
        }
    });
}
