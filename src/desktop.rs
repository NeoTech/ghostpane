//! Windows' virtual desktops.
//!
//! Which desktop is showing comes from the registry. Moving another program's window
//! to a different desktop has no official API, so that goes through the interface
//! Explorer itself uses. Microsoft may change it: every step is checked, and when
//! something is off only moving between desktops stops working.

use crate::tree::Dir;
use crate::win::{self, wide};
use crate::MSG_DESKTOP;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;
use std::sync::Mutex;
use std::time::Duration;
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Com::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

/// A desktop's GUID, as stored in memory and in the registry.
pub type Id = [u8; 16];

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops";

fn read(name: &str) -> Vec<u8> {
    let mut data = vec![0u8; 16 * 256];
    let mut size = data.len() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(KEY).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_BINARY,
            null_mut(),
            data.as_mut_ptr() as _,
            &mut size,
        )
    };
    data.truncate(if status == 0 { size as usize } else { 0 });
    data
}

/// The desktop on screen. None if there has only ever been one.
pub fn current() -> Option<Id> {
    read("CurrentVirtualDesktop").try_into().ok()
}

/// Every desktop, from left to right.
pub fn all() -> Vec<Id> {
    read("VirtualDesktopIDs").as_chunks().0.to_vec()
}

const fn guid(data1: u32, data2: u16, data3: u16, data4: u64) -> GUID {
    GUID { data1, data2, data3, data4: data4.to_be_bytes() }
}
const IMMERSIVE_SHELL: GUID = guid(0xc2f03a33, 0x21f5, 0x47fa, 0xb4bb156362a2f239);
const SERVICE_PROVIDER: GUID = guid(0x6d5140c1, 0x7436, 0x11ce, 0x8034_00aa006009fa);
const MANAGER_SERVICE: GUID = guid(0xc5e0cdca, 0x7b6e, 0x41b2, 0x9fc4_d93975cc467b);
const MANAGER: GUID = guid(0x53f5ca0b, 0x158f, 0x4124, 0x900c_057158060b27);
const DESKTOP: GUID = guid(0x3f07f4be, 0xb107, 0x441a, 0xaf0f_39d82529072c);
const OFFICIAL_CLASS: GUID = guid(0xaa509086, 0x5ca9, 0x4c25, 0x8f95_589d3c07b48a);
const OFFICIAL: GUID = guid(0xa5cd92ff, 0x29be, 0x454c, 0x8d04_d82879fb3f1b);
const VIEWS: GUID = guid(0x1841c6d7, 0x4f9d, 0x42c0, 0xaf41_8747538f10e5);

// Positions in the interfaces' method tables. Later ones differ between Windows
// versions that share an interface ID, so nothing after SWITCH_DESKTOP is safe to use.
const RELEASE: usize = 2;
const QUERY_SERVICE: usize = 3;
const MOVE_VIEW: usize = 4;
const GET_CURRENT: usize = 6;
const GET_DESKTOPS: usize = 7;
const SWITCH_DESKTOP: usize = 9;
const DESKTOP_GET_ID: usize = 4;
const VIEW_FOR_WINDOW: usize = 6;
const ARRAY_GET_AT: usize = 4;
const WINDOW_DESKTOP_ID: usize = 4;

type Raw = *mut c_void;

/// An owned COM reference.
struct Com(Raw);

impl Com {
    unsafe fn method(&self, slot: usize) -> *const c_void {
        *(*(self.0 as *const *const *const c_void)).add(slot)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        unsafe {
            let release: unsafe extern "system" fn(Raw) -> u32 =
                std::mem::transmute(self.method(RELEASE));
            release(self.0);
        }
    }
}

/// Runs a call that hands out a COM reference.
fn obtain(what: &str, call: impl FnOnce(*mut Raw) -> HRESULT) -> Result<Com, String> {
    let mut out = null_mut();
    let hr = call(&mut out);
    if hr < 0 || out.is_null() {
        return Err(format!("{what} failed ({hr:#010x})"));
    }
    Ok(Com(out))
}

/// Balances CoInitializeEx. Declared before any Com, so it is dropped after them.
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

struct Shell {
    provider: Com,
    manager: Com,
    current: Com,
}

impl Shell {
    /// Connects to Explorer, and makes sure we really understand each other: the
    /// desktop it calls current must be the one the registry names.
    unsafe fn connect() -> Result<Self, String> {
        let provider = obtain("Connecting to Explorer", |out| {
            let (class, id) = (&IMMERSIVE_SHELL, &SERVICE_PROVIDER);
            CoCreateInstance(class, null_mut(), CLSCTX_LOCAL_SERVER, id, out)
        })?;
        let manager = Self::service(&provider, &MANAGER_SERVICE, &MANAGER)?;
        let get: unsafe extern "system" fn(Raw, *mut Raw) -> HRESULT =
            std::mem::transmute(manager.method(GET_CURRENT));
        let now = obtain("Finding the current desktop", |out| get(manager.0, out))?;
        let id = Self::id(&now)?;
        if self::current().is_some_and(|known| known != id) {
            return Err("Explorer gave an unexpected answer".into());
        }
        Ok(Self { provider, manager, current: now })
    }

    unsafe fn service(provider: &Com, service: &GUID, interface: &GUID) -> Result<Com, String> {
        let query: unsafe extern "system" fn(Raw, *const GUID, *const GUID, *mut Raw) -> HRESULT =
            std::mem::transmute(provider.method(QUERY_SERVICE));
        obtain("Explorer's desktop interface", |out| query(provider.0, service, interface, out))
    }

    unsafe fn id(desktop: &Com) -> Result<Id, String> {
        let get: unsafe extern "system" fn(Raw, *mut Id) -> HRESULT =
            std::mem::transmute(desktop.method(DESKTOP_GET_ID));
        let mut id = [0; 16];
        match get(desktop.0, &mut id) {
            hr if hr < 0 => Err(format!("Reading a desktop's ID failed ({hr:#010x})")),
            _ => Ok(id),
        }
    }
}

type MoveView = unsafe extern "system" fn(Raw, Raw, Raw) -> HRESULT;
type ForWindow = unsafe extern "system" fn(Raw, HWND, *mut Raw) -> HRESULT;

impl Shell {
    unsafe fn send(&self, window: isize, to: &Com) -> Result<(), String> {
        let views = Self::service(&self.provider, &VIEWS, &VIEWS)?;
        let find: ForWindow = std::mem::transmute(views.method(VIEW_FOR_WINDOW));
        let view = obtain("Finding the window", |out| find(views.0, window as HWND, out))?;
        let send: MoveView = std::mem::transmute(self.manager.method(MOVE_VIEW));
        match send(self.manager.0, view.0, to.0) {
            hr if hr < 0 => Err(format!("Moving the window failed ({hr:#010x})")),
            _ => Ok(()),
        }
    }

    unsafe fn find(&self, id: Id) -> Result<Com, String> {
        let get: unsafe extern "system" fn(Raw, *mut Raw) -> HRESULT =
            std::mem::transmute(self.manager.method(GET_DESKTOPS));
        let list = obtain("Listing the desktops", |out| get(self.manager.0, out))?;
        let at: unsafe extern "system" fn(Raw, u32, *const GUID, *mut Raw) -> HRESULT =
            std::mem::transmute(list.method(ARRAY_GET_AT));
        for i in 0..all().len() as u32 {
            let desktop = obtain("Listing the desktops", |out| at(list.0, i, &DESKTOP, out))?;
            if Self::id(&desktop)? == id {
                return Ok(desktop);
            }
        }
        Err("Explorer gave an unexpected answer".into())
    }

    /// Shows a desktop and waits until the registry agrees, as all else goes by that.
    unsafe fn switch(&self, to: &Com) -> Result<(), String> {
        let target = Self::id(to)?;
        let switch: unsafe extern "system" fn(Raw, Raw) -> HRESULT =
            std::mem::transmute(self.manager.method(SWITCH_DESKTOP));
        let hr = switch(self.manager.0, to.0);
        if hr < 0 {
            return Err(format!("Switching desktops failed ({hr:#010x})"));
        }
        match wait_for(|| current() == Some(target)) {
            true => Ok(()),
            false => Err("Windows did not switch desktops".into()),
        }
    }
}

fn wait_for(test: impl Fn() -> bool) -> bool {
    (0..150).any(|_| {
        std::thread::sleep(Duration::from_millis(20));
        test()
    })
}

/// Adds a desktop at the end and goes there, by pressing Win+Ctrl+D: unlike the
/// interface above, that is official and the same in every version.
fn add() -> Result<Id, String> {
    let before = all();
    unsafe {
        let keys = [VK_LWIN, VK_CONTROL, 0x44];
        let mut inputs: [INPUT; 6] = std::mem::zeroed();
        for (i, input) in inputs.iter_mut().enumerate() {
            input.r#type = INPUT_KEYBOARD;
            input.Anonymous.ki.wVk = keys[if i < 3 { i } else { 5 - i }];
            input.Anonymous.ki.dwFlags = if i < 3 { 0 } else { KEYEVENTF_KEYUP };
        }
        SendInput(6, inputs.as_ptr(), size_of::<INPUT>() as i32);
    }
    let new = || current().filter(|id| !before.contains(id) && all().contains(id));
    // With a single desktop there may have been no list yet, so also ask for two.
    if !wait_for(|| new().is_some() && all().len() >= 2) {
        return Err("Windows did not add a desktop".into());
    }
    std::thread::sleep(Duration::from_millis(400)); // Let the animation finish.
    new().ok_or("Windows did not add a desktop".into())
}

/// Moves a window to the desktop beside the current one and goes there. False if
/// there is none on that side.
unsafe fn cross(window: isize, dir: Dir) -> Result<bool, String> {
    let known = all();
    let here = known.iter().position(|id| Some(*id) == current());
    let target = here.and_then(|i| match dir {
        Dir::Left => known.get(i.checked_sub(1)?),
        Dir::Right => known.get(i + 1),
        _ => None,
    });
    let Some(&target) = target else { return Ok(false) };
    let shell = Shell::connect()?;
    let next = shell.find(target)?;
    shell.send(window, &next)?;
    shell.switch(&next)?;
    Ok(true)
}

/// Moves each group of windows to a desktop of its own, added at the end, and comes
/// back. `moved` gets what succeeded.
unsafe fn spread(groups: &[Vec<isize>], moved: &mut Vec<(Id, Vec<isize>)>) -> Result<(), String> {
    Shell::connect()?; // Before adding desktops that would be of no use.
    let mut home = current();
    let mut added = Vec::new();
    let mut result = Ok(());
    for _ in groups {
        match add() {
            Ok(id) => added.push(id),
            Err(e) => {
                result = Err(e);
                break;
            }
        }
        home = home.or(all().first().copied());
    }
    let shell = Shell::connect()?;
    for (group, id) in groups.iter().zip(added) {
        let desktop = shell.find(id)?;
        // One that refuses stays behind; the others still go.
        let sent = group.iter().copied().filter(|&w| shell.send(w, &desktop).is_ok());
        moved.push((id, sent.collect()));
    }
    if let Some(home) = home.filter(|id| Some(*id) != current()) {
        shell.switch(&shell.find(home)?)?;
    }
    result
}

/// Brings the windows of all other desktops here, or those with `filter` in their
/// title. `moved` gets what succeeded.
unsafe fn collect(filter: &str, moved: &mut Vec<isize>) -> Result<(), String> {
    let (known, here) = (all(), current());
    let windows = win::all_elsewhere().into_iter().filter(|&h| win::matches(h, filter));
    let windows: Vec<HWND> = windows.collect();
    if windows.is_empty() {
        return Ok(());
    }
    let shell = Shell::connect()?;
    // This one is official.
    let official = obtain("The virtual desktop manager", |out| {
        CoCreateInstance(&OFFICIAL_CLASS, null_mut(), CLSCTX_ALL, &OFFICIAL, out)
    })?;
    let desktop_of: unsafe extern "system" fn(Raw, HWND, *mut Id) -> HRESULT =
        std::mem::transmute(official.method(WINDOW_DESKTOP_ID));
    for window in windows {
        let mut id = [0; 16];
        let real = desktop_of(official.0, window, &mut id) >= 0
            && known.contains(&id)
            && Some(id) != here;
        if real && win::arrangeable(window) && shell.send(window as isize, &shell.current).is_ok() {
            moved.push(window as isize);
        }
    }
    Ok(())
}

/// Work that involves Explorer. Windows are plain numbers, to cross threads.
pub enum Task {
    Cross(isize, Dir),
    Spread(Vec<Vec<isize>>),
    Collect(String),
}

/// What was done, even if an error cut it short.
#[derive(Default)]
pub struct Outcome {
    pub crossed: bool,
    pub spread: Vec<(Id, Vec<isize>)>,
    pub collected: Vec<isize>,
    pub error: Option<String>,
}

static OUTCOME: Mutex<Option<Outcome>> = Mutex::new(None);

/// Runs a task on its own thread, as Explorer may be slow, then posts MSG_DESKTOP.
pub fn start(main: HWND, task: Task) {
    let main = main as isize;
    std::thread::spawn(move || unsafe {
        let mut outcome = Outcome::default();
        let result = if CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as _) < 0 {
            Err("COM is not available".into())
        } else {
            let _apartment = Apartment;
            match task {
                Task::Cross(window, dir) => cross(window, dir).map(|yes| outcome.crossed = yes),
                Task::Spread(groups) => spread(&groups, &mut outcome.spread),
                Task::Collect(filter) => collect(&filter, &mut outcome.collected),
            }
        };
        outcome.error = result.err();
        *OUTCOME.lock().unwrap() = Some(outcome);
        PostMessageW(main as HWND, MSG_DESKTOP, 0, 0);
    });
}

pub fn outcome() -> Option<Outcome> {
    OUTCOME.lock().unwrap().take()
}

#[cfg(test)]
mod tests {
    /// Only reads. Tells whether this Windows version still has the interface.
    #[test]
    #[ignore = "needs a desktop session with virtual desktops"]
    fn explorer_and_registry_agree() {
        use super::*;
        unsafe {
            assert!(CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as _) >= 0);
            let _apartment = Apartment;
            let shell = Shell::connect().unwrap();
            assert!(all().contains(&Shell::id(&shell.current).unwrap()));
            Shell::service(&shell.provider, &VIEWS, &VIEWS).unwrap();
        }
    }
}
