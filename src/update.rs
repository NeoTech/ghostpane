//! Updates from GitHub releases. Checking only reads; nothing is downloaded or
//! installed until the user asks. The installer runs only if its SHA-256 matches
//! the one published with the release.
//!
//! Each release carries a latest.json, written by the release workflow in the form
//! of GitHub's API. The API itself allows only 60 requests an hour per address, which
//! an office or a busy machine uses up; release downloads have no such limit.

use crate::win::wide;
use crate::MSG_UPDATE;
use serde_json::Value;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::Win32::Security::Cryptography::*;
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const RELEASES: &str = "https://github.com/NeoTech/ghostpane/releases/latest";
const LATEST: &str = "https://github.com/NeoTech/ghostpane/releases/latest/download/latest.json";
const DOWNLOADS: &str = "https://github.com/NeoTech/ghostpane/releases/download/";
const MAX_INSTALLER: usize = 64 << 20;

// tests/update.ps1 builds copies that ask a local server and claim another version.
// Both are fixed when compiling, so a released build cannot be pointed elsewhere.
const TEST_API: Option<&str> = option_env!("GHOSTPANE_TEST_API");
pub const VERSION: &str = match option_env!("GHOSTPANE_TEST_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Unknown,
    UpToDate,
    Available(String),
    Installing(String),
    Failed(String),
}

static STATE: Mutex<State> = Mutex::new(State::Unknown);
static BUSY: AtomicBool = AtomicBool::new(false);

pub fn state() -> State {
    STATE.lock().unwrap().clone()
}

/// The state in words, for `ghostctl version`.
pub fn describe() -> String {
    match state() {
        State::Unknown => "not checked for updates yet".into(),
        State::UpToDate => "up to date".into(),
        State::Available(v) => format!("{v} is available"),
        State::Installing(v) => format!("installing {v}"),
        State::Failed(e) => format!("update failed: {e}"),
    }
}

#[derive(Debug, PartialEq)]
struct Release {
    version: String,
    url: String,
    sha256: Option<String>,
}

fn number(version: &str) -> Option<[u32; 3]> {
    let parts: Option<Vec<u32>> = version.split('.').map(|p| p.parse().ok()).collect();
    parts?.try_into().ok()
}

/// Reads latest.json. None when it holds nothing newer than `current`.
fn newer(json: &[u8], current: &str) -> Result<Option<Release>, String> {
    let json: Value = serde_json::from_slice(json).map_err(|_| "unreadable answer from GitHub")?;
    let tag = json["tag_name"].as_str().ok_or("unreadable answer from GitHub")?;
    let version = tag.strip_prefix('v').unwrap_or(tag);
    let found = number(version).ok_or(format!("unexpected version {tag}"))?;
    if Some(found) <= number(current) {
        return Ok(None);
    }
    let name = format!("ghostpane-{version}-setup.exe");
    let assets = json["assets"].as_array().map_or(&[][..], |a| a);
    let asset = assets.iter().find(|a| a["name"] == name.as_str());
    let asset = asset.ok_or(format!("version {version} has no installer"))?;
    let sha256 = asset["digest"].as_str().and_then(|d| d.strip_prefix("sha256:"));
    Ok(Some(Release {
        version: version.into(),
        url: asset["browser_download_url"].as_str().unwrap_or_default().into(),
        sha256: sha256.map(str::to_lowercase),
    }))
}

struct Handle(*mut std::ffi::c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

/// Fetches a URL through Windows' own HTTP stack (its proxy settings and
/// certificates). Redirects from https to http are refused by default.
fn get(url: &str, limit: usize) -> Result<(u32, Vec<u8>), String> {
    let failed = || format!("cannot reach GitHub ({})", std::io::Error::last_os_error());
    let (secure, rest) = match url.split_once("://") {
        Some(("https", rest)) => (true, rest),
        Some(("http", rest)) if TEST_API.is_some() => (false, rest),
        _ => return Err("not an https address".into()),
    };
    let (host, path) = rest.split_once('/').ok_or("incomplete address")?;
    let (host, port) = match host.split_once(':') {
        Some((host, port)) => (host, port.parse().map_err(|_| "bad port")?),
        None => (host, if secure { 443 } else { 80 }),
    };
    unsafe {
        let agent = wide("ghostpane");
        let access = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
        let session = Handle(WinHttpOpen(agent.as_ptr(), access, null(), null(), 0));
        if session.0.is_null() {
            return Err(failed());
        }
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 30_000);
        let connection = Handle(WinHttpConnect(session.0, wide(host).as_ptr(), port, 0));
        if connection.0.is_null() {
            return Err(failed());
        }
        let request = Handle(WinHttpOpenRequest(
            connection.0,
            wide("GET").as_ptr(),
            wide(&format!("/{path}")).as_ptr(),
            null(),
            null(),
            null(),
            if secure { WINHTTP_FLAG_SECURE } else { 0 },
        ));
        if request.0.is_null()
            || WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, null_mut()) == 0
        {
            return Err(failed());
        }
        let (mut status, mut size) = (0u32, 4u32);
        let query = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        let out = &mut status as *mut _ as _;
        if WinHttpQueryHeaders(request.0, query, null(), out, &mut size, null_mut()) == 0 {
            return Err(failed());
        }
        let mut body = Vec::new();
        let mut chunk = vec![0u8; 64 << 10];
        loop {
            let mut read = 0;
            let buffer = chunk.as_mut_ptr() as _;
            if WinHttpReadData(request.0, buffer, chunk.len() as u32, &mut read) == 0 {
                return Err(failed());
            }
            if read == 0 {
                return Ok((status, body));
            }
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > limit {
                return Err("the download is larger than expected".into());
            }
        }
    }
}

fn sha256(data: &[u8]) -> Option<String> {
    let mut hash = [0u8; 32];
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            null_mut(),
            0,
            data.as_ptr() as _,
            data.len() as u32,
            hash.as_mut_ptr(),
            32,
        )
    };
    (status == 0).then(|| hash.iter().map(|b| format!("{b:02x}")).collect())
}

fn latest() -> Result<Option<Release>, String> {
    match get(TEST_API.unwrap_or(LATEST), 1 << 20)? {
        (200, body) => newer(&body, VERSION),
        (404, _) => Ok(None), // Nothing has been released yet.
        (status, _) => Err(format!("GitHub answered with status {status}")),
    }
}

fn installer_path(version: &str) -> PathBuf {
    std::env::temp_dir().join(format!("ghostpane-{version}-setup.exe"))
}

/// Returns only if something went wrong.
fn download_and_run(release: &Release) -> Result<(), String> {
    if TEST_API.is_none() && !release.url.starts_with(DOWNLOADS) {
        return Err("the installer is not on the Ghostpane releases page".into());
    }
    let expected = release.sha256.as_ref().ok_or("the installer has no checksum")?;
    let (status, installer) = get(&release.url, MAX_INSTALLER)?;
    if status != 200 {
        return Err(format!("the download answered with status {status}"));
    }
    if sha256(&installer).as_ref() != Some(expected) {
        return Err("the checksum of the download does not match, so it was not installed".into());
    }
    let path = installer_path(&release.version);
    std::fs::write(&path, installer).map_err(|e| format!("cannot save the installer: {e}"))?;
    // It closes this copy, replaces the files and starts the new one.
    let mut installer = std::process::Command::new(&path)
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CURRENTUSER", "/RELAUNCH=1"])
        .spawn()
        .map_err(|e| format!("cannot start the installer: {e}"))?;
    // When all goes well this copy is closed long before the installer ends.
    let _ = installer.wait();
    Err("the installer stopped before it was done".into())
}

/// Whether the installer put this copy here, and so can replace it.
pub fn installed() -> bool {
    std::env::current_exe().is_ok_and(|exe| exe.with_file_name("unins000.exe").exists())
}

/// Checks in the background, and installs what it finds if `install` is set. Posts
/// MSG_UPDATE when done; `asked` tells whether the user is waiting for an answer.
/// False if a check is already going on.
pub fn start(main: HWND, asked: bool, install: bool) -> bool {
    if BUSY.swap(true, Ordering::SeqCst) {
        return false;
    }
    let main = main as isize;
    std::thread::spawn(move || {
        let set = |state| {
            *STATE.lock().unwrap() = state;
            unsafe { PostMessageW(main as HWND, MSG_UPDATE, asked as usize, 0) };
        };
        match latest() {
            Err(e) => set(State::Failed(e)),
            Ok(None) => set(State::UpToDate),
            Ok(Some(release)) if !install => set(State::Available(release.version)),
            Ok(Some(release)) => {
                set(State::Installing(release.version.clone()));
                if let Err(e) = download_and_run(&release) {
                    set(State::Failed(e));
                }
            }
        }
        BUSY.store(false, Ordering::SeqCst);
    });
    true
}

/// Deletes the installer that brought this version, once it has finished.
pub fn clean_up() {
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(20));
        let _ = std::fs::remove_file(installer_path(VERSION));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(tag: &str) -> Vec<u8> {
        format!(
            r#"{{"tag_name":"{tag}","assets":[{{"name":"other.zip"}},{{"name":"ghostpane-1.10.0-setup.exe",
            "digest":"sha256:ABCD","browser_download_url":"https://x/y"}}]}}"#
        )
        .into_bytes()
    }

    #[test]
    fn finds_only_newer_versions() {
        let r = newer(&answer("v1.10.0"), "1.9.3").unwrap().unwrap();
        assert_eq!((r.version.as_str(), r.url.as_str()), ("1.10.0", "https://x/y"));
        assert_eq!(r.sha256.as_deref(), Some("abcd"));
        assert_eq!(newer(&answer("v1.10.0"), "1.10.0"), Ok(None));
        assert_eq!(newer(&answer("v1.10.0"), "2.0.0"), Ok(None));
    }

    #[test]
    fn refuses_odd_answers() {
        assert!(newer(b"<html>", "0.1.0").is_err());
        assert!(newer(b"{}", "0.1.0").is_err());
        assert!(newer(&answer("nightly"), "0.1.0").is_err());
        assert!(newer(&answer("v3.0.0"), "0.1.0").is_err()); // No installer for it.
        assert!(get("http://example.com/", 1).is_err());
    }

    /// A published file of another project, fetched the way installers are.
    #[test]
    #[ignore = "uses the network"]
    fn downloads_from_github() {
        let url = "https://github.com/cli/cli/releases/download/v2.108.0/gh_2.108.0_checksums.txt";
        let (status, body) = get(url, 1 << 20).unwrap();
        assert_eq!(status, 200);
        let expected = "4fd0bf8b248d6a2c9f8a2701af24241e577d0995c5bba6cdcc2e4cf81ed13cac";
        assert_eq!(sha256(&body).as_deref(), Some(expected));
        assert!(get(url, 10).is_err()); // Over the size limit.
    }

    #[test]
    fn hashes() {
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256(b"abc").as_deref(), Some(abc));
    }
}
