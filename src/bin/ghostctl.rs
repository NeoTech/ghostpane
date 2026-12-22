//! ghostctl: drives a running Ghostpane from the command line.

#[path = "../ipc.rs"]
mod ipc;

use std::cell::RefCell;
use std::process::exit;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

thread_local!(static ANSWER: RefCell<String> = const { RefCell::new(String::new()) });

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_COPYDATA {
        if let Some(text) = ipc::receive(l) {
            ANSWER.set(text);
            return ipc::OK;
        }
    }
    DefWindowProcW(hwnd, msg, w, l)
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        args.push("help".into());
    }
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    unsafe {
        let app = FindWindowW(wide("Ghostpane").as_ptr(), null());
        if app.is_null() {
            eprintln!("Ghostpane is not running. Start ghostpane.exe first.");
            exit(1);
        }
        let class = wide("GhostctlReply");
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let me = CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            null_mut(),
            null(),
        );
        // 0 means it was in the middle of something; that passes quickly.
        let mut result = 0;
        for _ in 0..10 {
            result = ipc::send(app, me, &args.join("\n"));
            if result != 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let answer = ANSWER.take();
        match result {
            ipc::OK => {
                if !answer.is_empty() {
                    println!("{answer}");
                }
            }
            0 => {
                eprintln!("Ghostpane did not answer. If it runs as administrator, so must ghostctl.");
                exit(1);
            }
            ipc::FAILED => {
                eprintln!("{answer}");
                exit(1);
            }
            other => unreachable!("unknown answer {other}"),
        }
    }
}
