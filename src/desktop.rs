//! Windows' virtual desktops.
//!
//! Which desktop is showing comes from the registry. Moving another program's window
//! to a different desktop has no official API, so that goes through the interface
//! Explorer itself uses. Microsoft may change it: every step is checked, and when
//! something is off only moving between desktops stops working.

use crate::tree::Dir;
use crate::win::wide;
use crate::MSG_CROSSED;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::Mutex;
use std::time::Duration;
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Com::*;
use windows_sys::Win32::System::Registry::*;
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
const VIEWS: GUID = guid(0x1841c6d7, 0x4f9d, 0x42c0, 0xaf41_8747538f10e5);

// Positions in the interfaces' method tables. Later ones differ between Windows
// versions that share an interface ID, so nothing after SWITCH_DESKTOP is safe to use.
const RELEASE: usize = 2;
const QUERY_SERVICE: usize = 3;
const MOVE_VIEW: usize = 4;
const GET_CURRENT: usize = 6;
const GET_ADJACENT: usize = 8;
const SWITCH_DESKTOP: usize = 9;
const DESKTOP_GET_ID: usize = 4;
const VIEW_FOR_WINDOW: usize = 6;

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
        if self::current() != Some(Self::id(&now)?) {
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

/// Moves a window to the desktop beside the current one and switches to it. Returns
/// that desktop, or None if there is none on that side.
fn cross(hwnd: HWND, dir: Dir) -> Result<Option<Id>, String> {
    let known = all();
    let here = known.iter().position(|id| Some(*id) == current());
    let target = here.and_then(|i| match dir {
        Dir::Left => known.get(i.checked_sub(1)?),
        Dir::Right => known.get(i + 1),
        _ => None,
    });
    let Some(&target) = target else { return Ok(None) };
    unsafe {
        if CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as _) < 0 {
            return Err("COM is not available".into());
        }
        let _apartment = Apartment;
        let shell = Shell::connect()?;
        let manager = &shell.manager;
        let adjacent: unsafe extern "system" fn(Raw, Raw, i32, *mut Raw) -> HRESULT =
            std::mem::transmute(manager.method(GET_ADJACENT));
        let side = if dir == Dir::Left { 3 } else { 4 };
        let next = obtain("Finding the next desktop", |out| {
            adjacent(manager.0, shell.current.0, side, out)
        })?;
        if Shell::id(&next)? != target {
            return Err("Explorer gave an unexpected answer".into());
        }
        let views = Shell::service(&shell.provider, &VIEWS, &VIEWS)?;
        let find: unsafe extern "system" fn(Raw, HWND, *mut Raw) -> HRESULT =
            std::mem::transmute(views.method(VIEW_FOR_WINDOW));
        let view = obtain("Finding the window", |out| find(views.0, hwnd, out))?;

        let move_view: unsafe extern "system" fn(Raw, Raw, Raw) -> HRESULT =
            std::mem::transmute(manager.method(MOVE_VIEW));
        let hr = move_view(manager.0, view.0, next.0);
        if hr < 0 {
            return Err(format!("Moving the window failed ({hr:#010x})"));
        }
        let switch: unsafe extern "system" fn(Raw, Raw) -> HRESULT =
            std::mem::transmute(manager.method(SWITCH_DESKTOP));
        let hr = switch(manager.0, next.0);
        if hr < 0 {
            return Err(format!("Switching desktops failed ({hr:#010x})"));
        }
    }
    // Everything else goes by the registry, so wait until it agrees.
    for _ in 0..100 {
        if current() == Some(target) {
            return Ok(Some(target));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Err("Windows did not switch desktops".into())
}

static RESULT: Mutex<Option<Result<Option<Id>, String>>> = Mutex::new(None);

/// Runs `cross` on its own thread, as Explorer may be slow, then posts MSG_CROSSED.
pub fn start_crossing(main: HWND, hwnd: HWND, dir: Dir) {
    let (main, hwnd) = (main as isize, hwnd as isize);
    std::thread::spawn(move || {
        let result = cross(hwnd as HWND, dir);
        *RESULT.lock().unwrap() = Some(result);
        unsafe { PostMessageW(main as HWND, MSG_CROSSED, 0, 0) };
    });
}

pub fn crossing_result() -> Option<Result<Option<Id>, String>> {
    RESULT.lock().unwrap().take()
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
