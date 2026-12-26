//! Windows plumbing: hooks, pasting, caret and monitor lookup, start-up entry, updates.

use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering::Relaxed};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::System::Com::CoCreateGuid;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const RELEASES: &str = "https://github.com/lucaboox/ClipGrade/releases";

// Messages posted to the hub window.
pub const WM_TRAY: u32 = WM_APP + 1;
pub const WM_HOOK_KEY: u32 = WM_APP + 2;
pub const WM_HOOK_CHAR: u32 = WM_APP + 3;
pub const WM_HOOK_CLICK: u32 = WM_APP + 4;
pub const WM_WINV: u32 = WM_APP + 5;
pub const WM_CAPTURED: u32 = WM_APP + 6;
pub const WM_PICTURE: u32 = WM_APP + 7;
pub const WM_UPDATE: u32 = WM_APP + 8;
pub const WM_SECOND_START: u32 = WM_APP + 9;

// ---------------------------------------------------------------- time and ids

pub fn new_id() -> String {
    let g = unsafe { CoCreateGuid() }.unwrap_or_default();
    format!("{g:?}").to_lowercase()
}

pub fn unix_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// UTC time in the format .NET writes, e.g. `2026-07-11T22:56:08.9733753Z`.
pub fn now_iso() -> String {
    let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    iso(d.as_secs() as i64, d.subsec_nanos() / 100)
}
#[cfg(feature = "dev")]
pub fn iso_at(secs: i64) -> String {
    iso(secs, 0)
}
fn iso(secs: i64, ticks: u32) -> String {
    let (days, s) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // Days to civil date (Howard Hinnant's algorithm).
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + (m <= 2) as i64;
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{ticks:07}Z", s / 3600, s / 60 % 60, s % 60)
}
pub fn parse_iso(t: &str) -> Option<i64> {
    let n = |a: usize, b: usize| t.get(a..b)?.parse::<i64>().ok();
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    let y = y - (m <= 2) as i64;
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((era * 146097 + doe - 719468) * 86400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?)
}
/// "just now", "5 min ago", "3 h ago", "yesterday", "12 days ago".
pub fn ago(created: &str, now: i64) -> String {
    let Some(t) = parse_iso(created) else { return String::new() };
    match (now - t).max(0) {
        0..=59 => "just now".into(),
        s @ 60..=3599 => format!("{} min ago", s / 60),
        s @ 3600..=86399 => format!("{} h ago", s / 3600),
        s @ 86400..=172799 => { let _ = s; "yesterday".into() }
        s => format!("{} days ago", s / 86400),
    }
}

// ---------------------------------------------------------------- hooks

pub const WANT_POPUP: u32 = 1;
pub const WANT_MENU: u32 = 2;
pub const WANT_WINV: u32 = 4;

static HUB: AtomicIsize = AtomicIsize::new(0);
static WANT: AtomicU32 = AtomicU32::new(0);
static HOOK_THREAD: AtomicU32 = AtomicU32::new(0);
/// When V last went down in Win+V, to tell a held key from a new press. 0 once released.
static V_DOWN: AtomicU32 = AtomicU32::new(0);
/// Marks key presses we send ourselves.
const OURS: usize = 0xC11B_64AD;

pub fn hub() -> HWND {
    HWND(HUB.load(Relaxed) as _)
}
pub fn post(msg: u32, w: usize, l: isize) -> bool {
    unsafe { PostMessageW(Some(hub()), msg, WPARAM(w), LPARAM(l)).is_ok() }
}

/// The hooks live on their own thread so drawing never delays anyone's typing.
pub fn start_hooks(hub: HWND) {
    HUB.store(hub.0 as isize, Relaxed);
    std::thread::Builder::new()
        .name("hooks".into())
        .stack_size(128 * 1024)
        .spawn(|| unsafe {
            let mut m = MSG::default();
            let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE); // creates the message queue
            HOOK_THREAD.store(GetCurrentThreadId(), Relaxed);
            let (mut kb, mut mouse): (Option<HHOOK>, Option<HHOOK>) = (None, None);
            loop {
                let want = WANT.load(Relaxed);
                GetKeyState(VK_CAPITAL.0 as i32); // asks Windows to bring this thread's Caps Lock state up to date
                sync_hook(&mut kb, want != 0, WH_KEYBOARD_LL, on_key);
                sync_hook(&mut mouse, want & (WANT_POPUP | WANT_MENU) != 0, WH_MOUSE_LL, on_mouse);
                if !GetMessageW(&mut m, None, 0, 0).as_bool() {
                    break;
                }
            }
        })
        .expect("hook thread");
}
unsafe fn sync_hook(h: &mut Option<HHOOK>, on: bool, id: WINDOWS_HOOK_ID, f: unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT) {
    if on && h.is_none() {
        let module = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default();
        *h = SetWindowsHookExW(id, Some(f), Some(module.into()), 0).ok();
    } else if !on {
        if let Some(h) = h.take() {
            let _ = UnhookWindowsHookEx(h);
        }
    }
}
pub fn want_hooks(flag: u32, on: bool) {
    let old = if on { WANT.fetch_or(flag, Relaxed) } else { WANT.fetch_and(!flag, Relaxed) };
    if (old & flag != 0) != on {
        unsafe {
            let _ = PostThreadMessageW(HOOK_THREAD.load(Relaxed), WM_NULL, WPARAM(0), LPARAM(0));
        }
    }
}

fn down(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(vk.0 as i32) < 0 }
}

unsafe extern "system" fn on_mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 && matches!(w.0 as u32, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
        let p = (*(l.0 as *const MSLLHOOKSTRUCT)).pt;
        post(WM_HOOK_CLICK, p.x as u32 as usize, p.y as isize);
    }
    CallNextHookEx(None, code, w, l)
}

unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
    if code >= 0 && k.dwExtraInfo != OURS {
        let vk = VIRTUAL_KEY(k.vkCode as u16);
        match w.0 as u32 {
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let held = Held { ctrl: down(VK_CONTROL), alt: down(VK_MENU), shift: down(VK_SHIFT), win: down(VK_LWIN) || down(VK_RWIN) };
                if key_down(vk, k.scanCode, held, k.time) {
                    return LRESULT(1);
                }
            }
            WM_KEYUP | WM_SYSKEYUP if vk == VK_V => V_DOWN.store(0, Relaxed),
            _ => {}
        }
    }
    CallNextHookEx(None, code, w, l)
}

/// False while V is just being held down. Going by time as well means a release
/// Windows never told us about can't block the next press.
fn new_v_press(time: u32) -> bool {
    let last = V_DOWN.swap(time.max(1), Relaxed);
    last == 0 || time.wrapping_sub(last) > 1200
}

#[derive(Clone, Copy, Default)]
struct Held {
    ctrl: bool,
    alt: bool,
    shift: bool,
    win: bool,
}

/// Handles a key press. True keeps it from reaching the focused app.
unsafe fn key_down(vk: VIRTUAL_KEY, scan: u32, held: Held, time: u32) -> bool {
    let want = WANT.load(Relaxed);
    let Held { ctrl, alt, shift, win } = held;

    if want & WANT_WINV != 0 && vk == VK_V && win && !ctrl && !alt && !shift {
        if new_v_press(time) {
            // A Ctrl tap keeps Windows from opening Start when Win is released.
            send(&[(VK_CONTROL, false), (VK_CONTROL, true)]);
            post(WM_WINV, 0, 0);
        }
        return true;
    }

    let menu = want & WANT_MENU != 0;
    if menu && matches!(vk, VK_ESCAPE | VK_RETURN | VK_UP | VK_DOWN | VK_LEFT | VK_RIGHT)
        || !menu && want & WANT_POPUP != 0 && matches!(vk, VK_ESCAPE | VK_RETURN | VK_UP | VK_DOWN | VK_BACK)
    {
        return post(WM_HOOK_KEY, vk.0 as usize, 0);
    }
    if menu || want & WANT_POPUP == 0 || win || (ctrl != alt) {
        return false;
    }

    // Typing goes to the search box, using the keyboard layout of the app in front.
    let mut keys = [0u8; 256];
    for (k, on) in [(VK_SHIFT, shift), (VK_CONTROL, ctrl), (VK_MENU, alt)] {
        keys[k.0 as usize] = if on { 0x80 } else { 0 };
    }
    keys[VK_CAPITAL.0 as usize] = (GetKeyState(VK_CAPITAL.0 as i32) & 1) as u8;
    let layout = GetKeyboardLayout(GetWindowThreadProcessId(GetForegroundWindow(), None));
    let mut buf = [0u16; 8];
    // Flag 4: don't disturb accents being composed.
    let n = ToUnicodeEx(vk.0 as u32, scan, &keys, &mut buf, 4, Some(layout));
    if n <= 0 || buf[0] < 32 || buf[0] == 127 {
        return false;
    }
    buf[..n as usize].iter().for_each(|&c| {
        post(WM_HOOK_CHAR, c as usize, 0);
    });
    true
}

fn send(keys: &[(VIRTUAL_KEY, bool)]) {
    unsafe {
        let v: Vec<INPUT> = keys
            .iter()
            .map(|&(vk, up)| INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: vk,
                        wScan: MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) as u16,
                        dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                        time: 0,
                        dwExtraInfo: OURS,
                    },
                },
            })
            .collect();
        SendInput(&v, size_of::<INPUT>() as i32);
    }
}

/// Sends Ctrl+V to `target`, giving it focus first if something else took it.
pub fn paste_into(target: HWND) {
    unsafe {
        if !target.is_invalid() && GetForegroundWindow() != target {
            let (me, other) = (GetCurrentThreadId(), GetWindowThreadProcessId(target, None));
            let joined = me != other && AttachThreadInput(me, other, true).as_bool();
            let _ = SetForegroundWindow(target);
            if joined {
                let _ = AttachThreadInput(me, other, false);
            }
        }
        // Let go of anything still held from the shortcut, or it would change what Ctrl+V means.
        let mut keys: Vec<_> =
            [VK_LSHIFT, VK_RSHIFT, VK_LMENU, VK_RMENU, VK_LWIN, VK_RWIN].into_iter().filter(|&k| down(k)).map(|k| (k, true)).collect();
        keys.extend([(VK_CONTROL, false), (VK_V, false), (VK_V, true), (VK_CONTROL, true)]);
        send(&keys);
    }
}

// ---------------------------------------------------------------- where things are

/// Screen rectangle of the text caret in the window in front.
pub fn caret_rect(fg: HWND) -> Option<RECT> {
    unsafe {
        let thread = GetWindowThreadProcessId(fg, None);
        let mut g = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        if thread == 0 || GetGUIThreadInfo(thread, &mut g).is_err() || g.hwndCaret.is_invalid() {
            return None;
        }
        let r = g.rcCaret;
        if r.bottom <= r.top && r.right <= r.left {
            return None;
        }
        let (mut a, mut b) = (POINT { x: r.left, y: r.top }, POINT { x: r.right, y: r.bottom });
        let _ = ClientToScreen(g.hwndCaret, &mut a);
        let _ = ClientToScreen(g.hwndCaret, &mut b);
        Some(RECT { left: a.x, top: a.y, right: b.x.max(a.x + 1), bottom: b.y.max(a.y + 1) })
    }
}
pub fn cursor() -> POINT {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    p
}
/// Work area and scale of the monitor containing a point.
pub fn monitor_at(p: POINT) -> (RECT, f32) {
    unsafe {
        let m = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(m, &mut i);
        let (mut x, mut y) = (96, 96);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        (i.rcWork, x as f32 / 96.0)
    }
}
/// Above the anchor, or below it when there is no room, kept on the work area.
pub fn place(anchor: RECT, w: i32, h: i32, gap: i32, work: RECT) -> (i32, i32) {
    let mut y = anchor.top - h - gap;
    if y < work.top {
        y = anchor.bottom + gap;
    }
    let clamp = |v: i32, lo: i32, hi: i32| v.min(hi).max(lo);
    (clamp(anchor.left, work.left, work.right - w), clamp(y, work.top, work.bottom - h))
}

/// A borderless window covering its whole monitor: a game or full-screen video.
pub fn fullscreen_in_front() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() || fg == GetShellWindow() || fg == GetDesktopWindow() {
            return false;
        }
        let mut class = [0u16; 16];
        let n = GetClassNameW(fg, &mut class) as usize;
        if String::from_utf16_lossy(&class[..n]) == "WorkerW" {
            return false; // the desktop
        }
        let mut r = RECT::default();
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetWindowRect(fg, &mut r).is_err() || !GetMonitorInfoW(MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST), &mut i).as_bool() {
            return false;
        }
        let m = i.rcMonitor;
        let covers = r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom;
        covers && GetWindowLongPtrW(fg, GWL_STYLE) as u32 & WS_CAPTION.0 != WS_CAPTION.0
    }
}

// ---------------------------------------------------------------- shortcut names

pub fn hotkey_name(mods: u32, key: u32) -> String {
    if key == 0 {
        return "None".into();
    }
    let mut s = String::new();
    for (bit, name) in [(2, "Ctrl"), (1, "Alt"), (4, "Shift"), (8, "Win")] {
        if mods & bit != 0 {
            s += name;
            s += " + ";
        }
    }
    s + &key_name(key)
}
fn key_name(vk: u32) -> String {
    match vk {
        0x30..=0x39 | 0x41..=0x5A => return (vk as u8 as char).to_string(),
        0x70..=0x87 => return format!("F{}", vk - 0x6F),
        _ => {}
    }
    unsafe {
        let scan = MapVirtualKeyW(vk, MAPVK_VK_TO_VSC_EX);
        // Arrows, Insert, Home and friends share scan codes with the number pad.
        let ext = scan & 0xE000 != 0 || matches!(vk, 0x21..=0x28 | 0x2D | 0x2E);
        let mut b = [0u16; 48];
        let n = GetKeyNameTextW((((scan & 0xFF) << 16) | (ext as u32) << 24) as i32, &mut b);
        if n > 0 { String::from_utf16_lossy(&b[..n as usize]) } else { format!("Key {vk}") }
    }
}

// ---------------------------------------------------------------- start with Windows

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_NAME: PCWSTR = w!("ClipGrade");

pub fn starts_on_boot() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, RUN_NAME, RRF_RT_REG_SZ, None, None, None).is_ok() }
}
pub fn set_start_on_boot(on: bool) {
    unsafe {
        if on {
            let Ok(exe) = std::env::current_exe() else { return };
            let v: Vec<u16> = format!("\"{}\"", exe.display()).encode_utf16().chain([0]).collect();
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN, RUN_NAME, REG_SZ.0, Some(v.as_ptr().cast()), v.len() as u32 * 2);
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, RUN_NAME);
        }
    }
}

pub fn open(target: &str) {
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(target), None, None, SW_SHOWNORMAL);
    }
}

// ---------------------------------------------------------------- updates

pub struct Release {
    pub version: String,
    pub url: String,
}

/// Newer release on GitHub, `None` when up to date.
pub fn check_updates() -> std::result::Result<Option<Release>, String> {
    let body = https_get(w!("api.github.com"), w!("/repos/lucaboox/ClipGrade/releases/latest"))?;
    parse_release(&body, VERSION)
}
fn parse_release(body: &[u8], current: &str) -> std::result::Result<Option<Release>, String> {
    let j: serde_json::Value = serde_json::from_slice(body).map_err(|_| "GitHub sent an unexpected answer.".to_string())?;
    let tag = j["tag_name"].as_str().ok_or("The latest release has no version number.")?;
    if version(tag) <= version(current) {
        return Ok(None);
    }
    let page = j["html_url"].as_str().unwrap_or(RELEASES);
    let assets = j["assets"].as_array().cloned().unwrap_or_default();
    let installer = assets.iter().find(|a| a["name"].as_str().is_some_and(|n| n.to_lowercase().ends_with(".exe")));
    let url = installer.and_then(|a| a["browser_download_url"].as_str()).unwrap_or(page);
    // Only ever open this project's own GitHub pages.
    let url = if url.starts_with("https://github.com/lucaboox/") { url } else { RELEASES };
    Ok(Some(Release { version: tag.trim_start_matches(['v', 'V']).into(), url: url.into() }))
}
fn version(s: &str) -> Vec<u32> {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let mut v: Vec<u32> = s.split(['-', '+']).next().unwrap_or("").split('.').map(|p| p.parse().unwrap_or(0)).collect();
    v.resize(4, 0);
    v
}

struct Net(*mut core::ffi::c_void);
impl Drop for Net {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}
fn https_get(host: PCWSTR, path: PCWSTR) -> std::result::Result<Vec<u8>, String> {
    let offline = |_| "No answer from GitHub. Check your internet connection.".to_string();
    unsafe {
        let ok = |h: *mut core::ffi::c_void| if h.is_null() { Err(offline(())) } else { Ok(Net(h)) };
        let s = ok(WinHttpOpen(w!("ClipGrade-update-checker"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0))?;
        let _ = WinHttpSetTimeouts(s.0, 12000, 12000, 12000, 12000);
        let c = ok(WinHttpConnect(s.0, host, 443, 0))?;
        let r = ok(WinHttpOpenRequest(c.0, w!("GET"), path, None, None, std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        WinHttpSendRequest(r.0, None, None, 0, 0, 0).map_err(|_| offline(()))?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut()).map_err(|_| offline(()))?;
        let (mut code, mut n) = (0u32, 4u32);
        let _ = WinHttpQueryHeaders(
            r.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            None,
            Some((&mut code as *mut u32).cast()),
            &mut n,
            std::ptr::null_mut(),
        );
        if code != 200 {
            return Err(format!("GitHub answered with error {code}."));
        }
        let mut out = vec![];
        let mut buf = [0u8; 8192];
        loop {
            let mut n = 0;
            WinHttpReadData(r.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n).map_err(|_| offline(()))?;
            if n == 0 || out.len() > 4 << 20 {
                return Ok(out);
            }
            out.extend(&buf[..n as usize]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_round_trip_and_read_well() {
        assert_eq!(iso(0, 0), "1970-01-01T00:00:00.0000000Z");
        assert_eq!(parse_iso("2026-07-11T22:56:08.9733753Z"), Some(1783810568));
        assert_eq!(iso(1783810568, 9733753), "2026-07-11T22:56:08.9733753Z");
        for s in [951782400, 1709164800, 1735689599, 4102444800] {
            assert_eq!(parse_iso(&iso(s, 1)), Some(s));
        }
        let t = iso(1_000_000, 0);
        for (s, want) in [(5, "just now"), (60, "1 min ago"), (7200, "2 h ago"), (90000, "yesterday"), (400000, "4 days ago"), (-50, "just now")] {
            assert_eq!(ago(&t, 1_000_000 + s), want);
        }
        assert_eq!(ago("garbage", 0), "");
        assert_eq!(new_id().len(), 36);
    }

    #[test]
    fn popup_goes_above_then_below_and_stays_on_screen() {
        let work = RECT { left: -1920, top: 0, right: 0, bottom: 1040 };
        let at = |x: i32, y: i32| RECT { left: x, top: y, right: x + 1, bottom: y + 20 };
        assert_eq!(place(at(-1000, 800), 400, 500, 8, work), (-1000, 292));
        assert_eq!(place(at(-1000, 100), 400, 500, 8, work), (-1000, 128));
        assert_eq!(place(at(-50, 800), 400, 500, 8, work).0, -400);
        assert_eq!(place(at(-1000, 400), 400, 700, 8, work).1, 340);
    }

    #[test]
    fn updates_compare_versions_and_pick_the_installer() {
        let j = br#"{"tag_name":"v2.10.0","html_url":"https://github.com/lucaboox/ClipGrade/releases/tag/v2.10.0","assets":[{"name":"notes.txt","browser_download_url":"https://github.com/lucaboox/ClipGrade/releases/download/v2.10.0/notes.txt"},{"name":"ClipGrade-Setup.exe","browser_download_url":"https://github.com/lucaboox/ClipGrade/releases/download/v2.10.0/ClipGrade-Setup.exe"}]}"#;
        let r = parse_release(j, "2.9.3").unwrap().unwrap();
        assert_eq!(r.version, "2.10.0");
        assert!(r.url.ends_with("ClipGrade-Setup.exe"));
        assert!(parse_release(j, "2.10.0").unwrap().is_none());
        assert!(parse_release(j, "3.0.0").unwrap().is_none());
        assert!(parse_release(b"<html>", "1.0.0").is_err());
        let evil = br#"{"tag_name":"v9.0.0","assets":[{"name":"a.exe","browser_download_url":"https://evil.example/a.exe"}]}"#;
        assert_eq!(parse_release(evil, "1.0.0").unwrap().unwrap().url, RELEASES);
    }

    /// The decisions behind Win+V and typing, without pressing any real keys.
    #[test]
    fn keys_go_where_they_should() {
        unsafe {
            let w = CreateWindowExW(Default::default(), w!("STATIC"), None, Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).unwrap();
            HUB.store(w.0 as isize, Relaxed);
            let got = || {
                let (mut v, mut m) = (vec![], MSG::default());
                while PeekMessageW(&mut m, Some(w), WM_APP, WM_APP + 20, PM_REMOVE).as_bool() {
                    v.push((m.message, m.wParam.0));
                }
                v
            };
            let none = Held::default();
            let win = Held { win: true, ..none };
            let ctrl = Held { ctrl: true, ..none };

            WANT.store(0, Relaxed);
            assert!(!key_down(VK_A, 30, none, 1) && !key_down(VK_V, 47, win, 1) && got().is_empty(), "idle: nothing is touched");

            WANT.store(WANT_POPUP, Relaxed);
            assert!(key_down(VK_RETURN, 28, none, 1) && got() == [(WM_HOOK_KEY, VK_RETURN.0 as usize)]);
            assert!(key_down(VK_A, 30, none, 1));
            let typed = got();
            assert!(typed.len() == 1 && typed[0].0 == WM_HOOK_CHAR);
            assert!(key_down(VK_A, 30, Held { shift: true, ..none }, 1) && got()[0].1 != typed[0].1, "Shift changes the letter");
            assert!(!key_down(VK_C, 46, ctrl, 1) && !key_down(VK_V, 47, win, 1) && !key_down(VK_F5, 63, none, 1) && got().is_empty(), "shortcuts pass through");

            WANT.store(WANT_POPUP | WANT_MENU, Relaxed);
            assert!(key_down(VK_LEFT, 75, none, 1) && got().len() == 1);
            assert!(!key_down(VK_A, 30, none, 1) && got().is_empty(), "menus only take their own keys");
            WANT.store(0, Relaxed);
        }
        // Held, released and lost-release presses of Win+V.
        V_DOWN.store(0, Relaxed);
        assert!(new_v_press(1000) && !new_v_press(1500) && !new_v_press(1530), "holding it down counts once");
        assert!(new_v_press(9000), "a lost release doesn't block the next press");
    }

    /// Touches the real system for a moment (sends no input). Run with `--ignored`.
    #[test]
    #[ignore]
    fn real_hotkey_hooks_and_update_check() {
        unsafe {
            RegisterHotKey(None, 1, MOD_CONTROL | MOD_ALT | MOD_SHIFT, VK_F23.0 as u32).expect("register");
            assert!(RegisterHotKey(None, 2, MOD_CONTROL | MOD_ALT | MOD_SHIFT, VK_F23.0 as u32).is_err(), "taken shortcuts are refused");
            UnregisterHotKey(None, 1).unwrap();
            let (mut kb, mut mouse) = (None, None);
            sync_hook(&mut kb, true, WH_KEYBOARD_LL, on_key);
            sync_hook(&mut mouse, true, WH_MOUSE_LL, on_mouse);
            let ok = kb.is_some() && mouse.is_some();
            sync_hook(&mut kb, false, WH_KEYBOARD_LL, on_key);
            sync_hook(&mut mouse, false, WH_MOUSE_LL, on_mouse);
            assert!(ok && kb.is_none() && mouse.is_none());
        }
        let r = check_updates().expect("GitHub answers");
        println!("newer release: {:?}", r.map(|r| r.version));
    }

    #[test]
    fn hotkeys_are_named() {
        assert_eq!(hotkey_name(6, 0x56), "Ctrl + Shift + V");
        assert_eq!(hotkey_name(1, 0x70), "Alt + F1");
        assert_eq!(hotkey_name(0, 0), "None");
    }
}
