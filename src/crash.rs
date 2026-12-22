//! The crash log: when Ghostpane started and stopped, and for a crash, where it
//! happened and what Ghostpane was doing. It never holds window titles or typed text.
//!
//! A start without a "closed" after it means something else ended the process.
//!
//! While crashing, nothing here may allocate: the heap may be what broke. So the file
//! is opened in advance and all text goes through a fixed buffer.

use std::cell::Cell;
use std::ffi::c_void;
use std::fmt::Write as _;
use std::fs::File;
use std::io::Write as _;
use std::mem::zeroed;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Diagnostics::Debug::*;
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetTickCount64};

const KEEP_BYTES: usize = 64 * 1024;
const STEPS: usize = 30;
const FRAMES: usize = 40;

static FILE: OnceLock<File> = OnceLock::new();
static RECENT: Mutex<Recent> = Mutex::new(Recent { steps: [("", 0, 0); STEPS], next: 0 });
static BUFFER: Mutex<Buffer> = Mutex::new(Buffer { bytes: [0; 8192], len: 0 });

struct Recent {
    /// What, a number to go with it, and when.
    steps: [(&'static str, isize, u64); STEPS],
    next: usize,
}

struct Buffer {
    bytes: [u8; 8192],
    len: usize,
}

impl std::fmt::Write for Buffer {
    /// Drops what does not fit.
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let n = s.len().min(self.bytes.len() - self.len);
        self.bytes[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

/// Where Ghostpane keeps its own files.
pub fn folder() -> PathBuf {
    if let Some(path) = std::env::var_os("GHOSTPANE_DATA") {
        return path.into();
    }
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Ghostpane")
}

/// Opens the log and starts watching for crashes.
pub fn start() {
    let _ = std::fs::create_dir_all(folder());
    let path = folder().join("crash.log");
    if let Ok(old) = std::fs::read(&path) {
        if old.len() > KEEP_BYTES {
            let tail = &old[old.len() - KEEP_BYTES / 2..];
            let line = tail.iter().position(|&b| b == b'\n').map_or(0, |i| i + 1);
            let _ = std::fs::write(&path, &tail[line..]);
        }
    }
    if let Ok(file) = File::options().create(true).append(true).open(&path) {
        let _ = FILE.set(file);
    }
    write(|b| writeln!(b, "started {}", env!("CARGO_PKG_VERSION")));
    std::panic::set_hook(Box::new(|info| {
        report(|b| writeln!(b, "  {info}"), &stack());
    }));
    unsafe {
        AddVectoredExceptionHandler(0, Some(first_chance));
        SetUnhandledExceptionFilter(Some(unhandled));
    }
}

pub fn closed(why: &str) {
    write(|b| writeln!(b, "closed: {why}"));
}

/// Remembers a step, to show in case of a crash. Names only: nothing private.
pub fn note(what: &'static str, number: isize) {
    if let Ok(mut r) = RECENT.try_lock() {
        let at = r.next % STEPS;
        r.steps[at] = (what, number, unsafe { GetTickCount64() });
        r.next += 1;
    }
}

/// Writes one timestamped entry.
fn write(entry: impl FnOnce(&mut Buffer) -> std::fmt::Result) {
    let (Some(mut file), Ok(mut b)) = (FILE.get(), BUFFER.try_lock()) else { return };
    let t = unsafe {
        let mut t: SYSTEMTIME = zeroed();
        GetLocalTime(&mut t);
        t
    };
    b.len = 0;
    let (day, time) = ((t.wYear, t.wMonth, t.wDay), (t.wHour, t.wMinute, t.wSecond));
    let _ = write!(b, "{:04}-{:02}-{:02} ", day.0, day.1, day.2);
    let _ = write!(b, "{:02}:{:02}:{:02}  ", time.0, time.1, time.2);
    let _ = entry(&mut b);
    let _ = file.write_all(&b.bytes[..b.len]);
}

type Stack = [usize; FRAMES];

fn stack() -> Stack {
    let mut frames = [0; FRAMES];
    unsafe { RtlCaptureStackBackTrace(0, FRAMES as u32, frames.as_mut_ptr() as _, null_mut()) };
    frames
}

/// Writes a code address as module+offset, which the .pdb of a release can look up.
fn write_address(b: &mut Buffer, address: usize) -> std::fmt::Result {
    let mut module: HMODULE = null_mut();
    let mut path = [0u16; 512];
    let n = unsafe {
        let how = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
            | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        if GetModuleHandleExW(how, address as _, &mut module) == 0 {
            return write!(b, "{address:#x}");
        }
        GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) as usize
    };
    // Only the file name: the folder may contain the user's name.
    let name = path[..n].rsplit(|&c| c == b'\\' as u16).next().unwrap_or(&[]);
    for c in char::decode_utf16(name.iter().copied()) {
        b.write_char(c.unwrap_or('?'))?;
    }
    write!(b, "+{:#x}", address - module as usize)
}

fn report(what: impl FnOnce(&mut Buffer) -> std::fmt::Result, stack: &Stack) {
    write(|b| {
        writeln!(b, "CRASHED {}", env!("CARGO_PKG_VERSION"))?;
        what(b)?;
        writeln!(b, "  code:")?;
        for &address in stack.iter().take_while(|&&a| a != 0) {
            b.write_str("    ")?;
            write_address(b, address)?;
            b.write_str("\n")?;
        }
        writeln!(b, "  last steps, in seconds before the crash:")?;
        let Ok(recent) = RECENT.try_lock() else { return Ok(()) };
        let now = unsafe { GetTickCount64() };
        for i in 0..STEPS {
            let (what, number, at) = recent.steps[(recent.next + i) % STEPS];
            if !what.is_empty() {
                let ago = now.saturating_sub(at);
                writeln!(b, "    {:>6}.{:03}  {what} {number:#x}", ago / 1000, ago % 1000)?;
            }
        }
        Ok(())
    });
}

/// Windows raises this in place of an error inside a window procedure.
const IN_CALLBACK: NTSTATUS = 0xC000041Du32 as i32;

thread_local!(static FAULT: Cell<Option<(NTSTATUS, usize, Stack)>> = const { Cell::new(None) });

/// Sees every exception, including the harmless ones that Windows components raise and
/// handle themselves, so it only remembers. An error inside a window procedure never
/// gets to `unhandled` as itself.
unsafe extern "system" fn first_chance(info: *mut EXCEPTION_POINTERS) -> i32 {
    let e = &*(*info).ExceptionRecord;
    match e.ExceptionCode {
        IN_CALLBACK => fault(e),
        EXCEPTION_ACCESS_VIOLATION
        | EXCEPTION_ILLEGAL_INSTRUCTION
        | EXCEPTION_INT_DIVIDE_BY_ZERO
        | EXCEPTION_IN_PAGE_ERROR => {
            FAULT.set(Some((e.ExceptionCode, e.ExceptionAddress as usize, stack())));
        }
        _ => {}
    }
    EXCEPTION_CONTINUE_SEARCH
}

unsafe extern "system" fn unhandled(info: *const EXCEPTION_POINTERS) -> i32 {
    fault(&*(*info).ExceptionRecord);
    EXCEPTION_CONTINUE_SEARCH
}

fn fault(e: &EXCEPTION_RECORD) {
    static ONCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if ONCE.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let this = (e.ExceptionCode, e.ExceptionAddress as usize);
    let first = FAULT.get().filter(|f| this.0 == IN_CALLBACK || (f.0, f.1) == this);
    let (code, address, stack) = first.unwrap_or_else(|| (this.0, this.1, stack()));
    report(
        |b| {
            write!(b, "  Windows error {:#010x} at ", code as u32)?;
            write_address(b, address)?;
            b.write_str("\n")
        },
        &stack,
    );
}

/// Crashes on purpose, for tests/crash.ps1.
pub fn test(kind: &str) {
    #[allow(unconditional_recursion)]
    fn forever(n: u64) -> u64 {
        std::hint::black_box(forever(std::hint::black_box(n + 1))) + 1
    }
    fn bad_pointer() {
        unsafe { std::hint::black_box(8 as *mut c_void as *mut u32).write_volatile(1) };
    }
    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        if msg == WM_CREATE {
            bad_pointer();
        }
        DefWindowProcW(hwnd, msg, w, l)
    }
    note("crash test", 1);
    match kind {
        "panic" => panic!("on purpose"),
        "pointer" => bad_pointer(),
        "window" => {
            crate::popup::window("GhostpaneCrash", "", 0, proc);
        }
        "stack" => {
            forever(0);
        }
        "thread" => drop(std::thread::spawn(bad_pointer).join()),
        _ => {}
    }
}
