//! How ghostctl talks to the running app. Arguments go over as one WM_COPYDATA,
//! joined by newlines; the text answer comes back the same way before the call
//! returns. The return value says how it went.

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const MAGIC: usize = 0x6768_6f73;
pub const OK: isize = 1;
pub const FAILED: isize = 2;

/// Sends text to a window. Returns 0 if it was busy, gone, or did not understand.
pub fn send(to: HWND, from: HWND, text: &str) -> isize {
    let data = COPYDATASTRUCT {
        dwData: MAGIC,
        cbData: text.len() as u32,
        lpData: text.as_ptr() as _,
    };
    let mut result = 0usize;
    unsafe {
        SendMessageTimeoutW(
            to,
            WM_COPYDATA,
            from as WPARAM,
            &data as *const _ as LPARAM,
            SMTO_ABORTIFHUNG,
            3000,
            &mut result,
        );
    }
    result as isize
}

/// The text in a WM_COPYDATA message, if it is one of ours.
///
/// # Safety
/// `l` must be the lParam of a WM_COPYDATA message being handled.
pub unsafe fn receive(l: LPARAM) -> Option<String> {
    let data = (l as *const COPYDATASTRUCT).as_ref()?;
    if data.dwData != MAGIC || (data.lpData.is_null() && data.cbData > 0) {
        return None;
    }
    if data.cbData == 0 {
        return Some(String::new());
    }
    let bytes = std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize);
    String::from_utf8(bytes.to_vec()).ok()
}
