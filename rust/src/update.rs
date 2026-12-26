//! Finding, downloading, checking and installing new versions from GitHub Releases.

use crate::history::post_box;
use crate::sys::*;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub const RELEASES: &str = "https://github.com/lucaboox/ClipGrade/releases";
const LATEST: &str = "https://api.github.com/repos/lucaboox/ClipGrade/releases/latest";
const DOWNLOADS: &str = "https://github.com/lucaboox/ClipGrade/releases/download/";
const FOLDER: &str = "ClipGrade-Update-";
const MAX_INSTALLER: usize = 100 << 20;

type Res<T> = std::result::Result<T, String>;

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    /// The installer, or the release page when there is none.
    pub url: String,
    /// SHA-256 GitHub lists for the installer. Without it we don't install by ourselves.
    pub sha256: Option<String>,
}

/// Newer release on GitHub, `None` when up to date.
pub fn check() -> Res<Option<Release>> {
    parse_release(&fetch(LATEST, 4 << 20, |_| {})?, VERSION)
}

fn parse_release(body: &[u8], current: &str) -> Res<Option<Release>> {
    let j: serde_json::Value = serde_json::from_slice(body).map_err(|_| "GitHub sent an unexpected answer.".to_string())?;
    let tag = j["tag_name"].as_str().ok_or("The latest release has no version number.")?;
    if version(tag) <= version(current) {
        return Ok(None);
    }
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    let assets = j["assets"].as_array().cloned().unwrap_or_default();
    let installer = assets.iter().find(|a| a["name"].as_str().is_some_and(|n| n.to_lowercase().ends_with(".exe")));
    // Only this project's own files count.
    let url = installer.and_then(|a| a["browser_download_url"].as_str()).filter(|u| u.starts_with(DOWNLOADS));
    let Some(url) = url else { return Ok(Some(Release { version, url: RELEASES.into(), sha256: None })) };
    let sha256 = installer
        .and_then(|a| a["digest"].as_str())
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_lowercase);
    Ok(Some(Release { version, url: url.into(), sha256 }))
}
fn version(s: &str) -> Vec<u32> {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let mut v: Vec<u32> = s.split(['-', '+']).next().unwrap_or("").split('.').map(|p| p.parse().unwrap_or(0)).collect();
    v.resize(4, 0);
    v
}

/// Downloads and runs the installer on its own thread. Progress and the outcome
/// arrive as messages; on success the installer closes this app before that.
pub fn start(r: Release) {
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        post_box(WM_UPDATED, install(&r));
    });
}

fn install(r: &Release) -> Res<()> {
    let want = r.sha256.as_deref().ok_or("This release can't be checked, so it has to be installed by hand.")?;
    let mut last = usize::MAX;
    let bytes = fetch(&r.url, MAX_INSTALLER, |percent| {
        if percent != last {
            last = percent;
            post(WM_PROGRESS, percent, 0);
        }
    })?;
    let (path, _lock) = store(&bytes, want)?;
    drop(bytes);
    post(WM_PROGRESS, INSTALLING, 0);
    run(&path)
}

/// Saves the installer if it is the file GitHub describes. The returned handle
/// keeps anything else from changing it until it has been started.
fn store(bytes: &[u8], want: &str) -> Res<(PathBuf, fs::File)> {
    let fail = |_| "The download couldn't be saved. Check that there is free disk space.".to_string();
    let dir = std::env::temp_dir().join(format!("{FOLDER}{}", new_id()));
    let path = dir.join("ClipGrade-Setup.exe");
    if hash(bytes) != want {
        return Err("The download doesn't match the file on GitHub, so it wasn't installed.".into());
    }
    fs::create_dir_all(&dir).map_err(fail)?;
    let mut f = fs::File::create(&path).map_err(fail)?;
    f.write_all(bytes).and_then(|_| f.sync_all()).map_err(fail)?;
    drop(f);
    // Reopen so that others may read but not write, and check what is really on disk.
    const SHARE_READ: u32 = 1;
    let lock = fs::OpenOptions::new().read(true).share_mode(SHARE_READ).open(&path).map_err(fail)?;
    let mut saved = vec![];
    std::io::Read::read_to_end(&mut &lock, &mut saved).map_err(fail)?;
    if hash(&saved) != want {
        return Err("The download changed after it was saved, so it wasn't installed.".into());
    }
    Ok((path, lock))
}
fn hash(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect()
}

/// Starts the installer and waits. It ends this process when it gets going, so
/// coming back here means it was cancelled or failed.
fn run(path: &Path) -> Res<()> {
    let file = HSTRING::from(path.as_os_str());
    let mut i = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: w!("/SILENT /NORESTART /relaunch=1"),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut i).map_err(|_| NOT_INSTALLED.to_string())?;
        if !i.hProcess.is_invalid() {
            WaitForSingleObject(i.hProcess, INFINITE);
            let _ = CloseHandle(i.hProcess);
        }
    }
    Err(NOT_INSTALLED.into())
}
const NOT_INSTALLED: &str = "The installer was cancelled or didn't finish.";

/// Removes installers left from earlier updates.
pub fn clean_up() {
    let Ok(dir) = fs::read_dir(std::env::temp_dir()) else { return };
    for e in dir.flatten() {
        if e.file_name().to_string_lossy().starts_with(FOLDER) {
            let _ = fs::remove_file(e.path().join("ClipGrade-Setup.exe"));
            let _ = fs::remove_dir(e.path()); // only goes if nothing else is in it
        }
    }
}

// ---------------------------------------------------------------- network

struct Net(*mut core::ffi::c_void);
impl Drop for Net {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

/// Downloads an https address into memory, reporting percent done.
fn fetch(url: &str, limit: usize, mut progress: impl FnMut(usize)) -> Res<Vec<u8>> {
    // Tests read "GitHub" from a folder instead of the network.
    #[cfg(feature = "dev")]
    if let Some(dir) = std::env::var_os("CLIPGRADE_FEED") {
        progress(50);
        let name = if url == LATEST { "latest.json" } else { "setup.exe" };
        return fs::read(PathBuf::from(dir).join(name)).map_err(|e| e.to_string());
    }
    let offline = || "No answer from GitHub. Check your internet connection.".to_string();
    let (host, path) = url.strip_prefix("https://").and_then(|u| u.split_once('/')).ok_or_else(offline)?;
    unsafe {
        let ok = |h: *mut core::ffi::c_void| if h.is_null() { Err(offline()) } else { Ok(Net(h)) };
        let s = ok(WinHttpOpen(w!("ClipGrade-update-checker"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0))?;
        let _ = WinHttpSetTimeouts(s.0, 12000, 12000, 12000, 12000);
        let c = ok(WinHttpConnect(s.0, &HSTRING::from(host), 443, 0))?;
        let r = ok(WinHttpOpenRequest(c.0, w!("GET"), &HSTRING::from(format!("/{path}")), None, None, std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        WinHttpSendRequest(r.0, None, None, 0, 0, 0).map_err(|_| offline())?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut()).map_err(|_| offline())?;
        let number = |what: u32| {
            let (mut v, mut n) = (0u32, 4u32);
            let got = WinHttpQueryHeaders(r.0, what | WINHTTP_QUERY_FLAG_NUMBER, None, Some((&mut v as *mut u32).cast()), &mut n, std::ptr::null_mut());
            got.is_ok().then_some(v)
        };
        match number(WINHTTP_QUERY_STATUS_CODE) {
            Some(200) => {}
            code => return Err(format!("GitHub answered with error {}.", code.unwrap_or(0))),
        }
        let total = number(WINHTTP_QUERY_CONTENT_LENGTH).unwrap_or(0) as usize;
        let mut out = vec![];
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut n = 0;
            WinHttpReadData(r.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n).map_err(|_| offline())?;
            if n == 0 {
                return if total > 0 && out.len() < total { Err(offline()) } else { Ok(out) };
            }
            out.extend(&buf[..n as usize]);
            if out.len() > limit {
                return Err("The download was much larger than expected.".into());
            }
            if total > 0 {
                progress((out.len() * 100 / total).min(100));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(url: &str, digest: &str) -> Vec<u8> {
        format!(r#"{{"tag_name":"v2.10.0","assets":[{{"name":"notes.txt","browser_download_url":"x"}},{{"name":"ClipGrade-Setup.exe","browser_download_url":"{url}","digest":"{digest}"}}]}}"#).into_bytes()
    }

    #[test]
    fn versions_and_installers_are_recognised() {
        let (url, sha) = (format!("{DOWNLOADS}v2.10.0/ClipGrade-Setup.exe"), "AB".repeat(32));
        let j = feed(&url, &format!("sha256:{sha}"));
        let r = parse_release(&j, "2.9.3").unwrap().unwrap();
        assert_eq!(r, Release { version: "2.10.0".into(), url: url.clone(), sha256: Some(sha.to_lowercase()) });
        assert!(parse_release(&j, "2.10.0").unwrap().is_none());
        assert!(parse_release(&j, "3.0.0").unwrap().is_none());
        assert!(parse_release(b"<html>", "1.0.0").is_err());
        for bad in ["", "md5:abc", "sha256:123", &format!("sha256:{}", "zz".repeat(32))] {
            assert_eq!(parse_release(&feed(&url, bad), "1.0.0").unwrap().unwrap().sha256, None, "{bad}");
        }
        for evil in ["https://evil.example/a.exe", "https://github.com/lucaboox/ClipGrade-evil/releases/download/a.exe", "http://github.com/lucaboox/ClipGrade/releases/download/a.exe"] {
            let r = parse_release(&feed(evil, &format!("sha256:{sha}")), "1.0.0").unwrap().unwrap();
            assert_eq!((r.url.as_str(), r.sha256), (RELEASES, None));
        }
    }

    #[test]
    fn only_the_right_file_is_saved_and_it_cannot_be_swapped() {
        let good = hash(b"installer");
        assert!(store(b"tampered", &good).is_err());
        let (path, lock) = store(b"installer", &good).unwrap();
        assert!(fs::write(&path, "swapped").is_err() && fs::remove_file(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"installer");
        drop(lock);
        clean_up();
        assert!(!path.exists() && !path.parent().unwrap().exists());
    }

    /// Downloads the published installer and checks it, without running it.
    #[test]
    #[ignore]
    fn real_download_matches_github() {
        let r = parse_release(&fetch(LATEST, 4 << 20, |_| {}).unwrap(), "0.0.1").unwrap().unwrap();
        let mut seen = 0;
        let b = fetch(&r.url, MAX_INSTALLER, |p| seen = p).unwrap();
        println!("{} is {} bytes", r.version, b.len());
        assert_eq!((hash(&b), seen), (r.sha256.expect("GitHub lists a digest"), 100));
        assert!(fetch(&r.url, 1000, |_| {}).is_err());
    }
}
