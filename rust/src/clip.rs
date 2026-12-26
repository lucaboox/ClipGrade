//! Reading from and writing to the Windows clipboard.

use crate::img::{self, Source};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::*;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

pub enum Content {
    Text(String),
    Images(Vec<Source>),
    Nothing,
}

struct Open;
impl Open {
    fn new(owner: HWND) -> Option<Open> {
        unsafe { OpenClipboard(Some(owner)).ok().map(|_| Open) }
    }
}
impl Drop for Open {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

fn png_format() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("PNG")) }
}

fn bytes(format: u32) -> Option<Vec<u8>> {
    unsafe {
        let h = HGLOBAL(GetClipboardData(format).ok()?.0);
        let p = GlobalLock(h);
        if p.is_null() {
            return None;
        }
        let v = std::slice::from_raw_parts(p as *const u8, GlobalSize(h)).to_vec();
        let _ = GlobalUnlock(h);
        Some(v)
    }
}

fn is_image_file(p: &str) -> bool {
    let ext = p.rsplit('.').next().unwrap_or("").to_lowercase();
    ["png", "jpg", "jpeg", "jfif", "bmp", "gif", "tif", "tiff", "webp", "ico"].contains(&ext.as_str())
}

/// `None` when another program has the clipboard open - try again shortly.
pub fn read(owner: HWND) -> Option<Content> {
    let _open = Open::new(owner)?;
    unsafe {
        let has = |f: u32| IsClipboardFormatAvailable(f).is_ok();
        let (png, dib) = (png_format(), CF_DIB.0 as u32);
        if has(png) {
            if let Some(b) = bytes(png) {
                return Some(Content::Images(vec![Source::Encoded(b)]));
            }
        }
        if has(dib) {
            if let Some(b) = bytes(dib) {
                return Some(Content::Images(vec![Source::Dib(b)]));
            }
        }
        if has(CF_HDROP.0 as u32) {
            let Ok(h) = GetClipboardData(CF_HDROP.0 as u32) else { return Some(Content::Nothing) };
            let h = HDROP(h.0);
            let mut files = vec![];
            for i in 0..DragQueryFileW(h, u32::MAX, None) {
                let mut buf = vec![0u16; DragQueryFileW(h, i, None) as usize + 1];
                let n = DragQueryFileW(h, i, Some(&mut buf)) as usize;
                let p = String::from_utf16_lossy(&buf[..n]);
                if is_image_file(&p) {
                    files.push(Source::File(p));
                }
            }
            return Some(if files.is_empty() { Content::Nothing } else { Content::Images(files) });
        }
        if has(CF_UNICODETEXT.0 as u32) {
            if let Some(b) = bytes(CF_UNICODETEXT.0 as u32) {
                let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
                return Some(Content::Text(String::from_utf16_lossy(&u)));
            }
        }
        Some(Content::Nothing)
    }
}

fn put(format: u32, data: &[u8]) -> Result<()> {
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1))?;
        let p = GlobalLock(h) as *mut u8;
        std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
        let _ = GlobalUnlock(h);
        // On success the clipboard owns the memory.
        SetClipboardData(format, Some(HANDLE(h.0))).inspect_err(|_| {
            let _ = GlobalFree(Some(h));
        })?;
        Ok(())
    }
}

fn open_retry(owner: HWND) -> Option<Open> {
    for _ in 0..10 {
        if let Some(o) = Open::new(owner) {
            return Some(o);
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    None
}

pub fn write_text(owner: HWND, s: &str) -> bool {
    let u: Vec<u8> = s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    let Some(_o) = open_retry(owner) else { return false };
    unsafe { EmptyClipboard().is_ok() && put(CF_UNICODETEXT.0 as u32, &u).is_ok() }
}

pub fn write_image(owner: HWND, path: &str) -> bool {
    let (Ok(png), Ok(px)) = (std::fs::read(path), img::decode(path)) else { return false };
    let dib = img::to_dib(&px);
    drop(px);
    let Some(_o) = open_retry(owner) else { return false };
    unsafe { EmptyClipboard().is_ok() && put(CF_DIB.0 as u32, &dib).is_ok() && put(png_format(), &png).is_ok() }
}

/// True when the current clipboard content was put there by this window.
pub fn is_own(owner: HWND) -> bool {
    unsafe { GetClipboardOwner().is_ok_and(|h| h == owner) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::StationsAndDesktops::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    /// Every window station has its own clipboard, so this one never touches the user's.
    fn private_clipboard() -> HWND {
        unsafe {
            let ws = CreateWindowStationW(None, 0, 0x37F, None).expect("window station");
            SetProcessWindowStation(ws).expect("switch station");
            let d = CreateDesktopW(w!("t"), None, None, DESKTOP_CONTROL_FLAGS(0), 0x10000000, None).expect("desktop");
            SetThreadDesktop(d).expect("switch desktop");
            CreateWindowExW(Default::default(), w!("STATIC"), None, Default::default(), 0, 0, 0, 0, None, None, None, None).unwrap()
        }
    }

    #[test]
    fn round_trips_on_a_private_clipboard() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let real = unsafe { GetClipboardSequenceNumber() };
        let hwnd = private_clipboard();
        assert!(write_text(hwnd, "héllo 👋\r\nline two"));
        assert!(is_own(hwnd));
        match read(hwnd) {
            Some(Content::Text(t)) => assert_eq!(t, "héllo 👋\r\nline two"),
            _ => panic!("no text"),
        }

        // 3x2 so the 24-bit rows need padding; one half-transparent pixel.
        let mut px = vec![];
        for i in 0..6u8 {
            px.extend([i * 40, 200 - i * 20, 10, if i == 4 { 128 } else { 255 }]);
        }
        let path = std::env::temp_dir().join(format!("clipgrade-clip-{}.png", std::process::id()));
        std::fs::write(&path, img::encode_bgra(3, 2, &px)).unwrap();
        let p = path.to_str().unwrap();
        assert_eq!(img::decode(p).unwrap().data, px);
        assert!(write_image(hwnd, p));

        // Our PNG comes back byte for byte.
        let Some(Content::Images(v)) = read(hwnd) else { panic!("no image") };
        assert!(matches!(&v[0], Source::Encoded(b) if *b == std::fs::read(&path).unwrap()));

        // And the plain bitmap other programs see has the right pixels, on white.
        let dib = {
            let _o = Open::new(hwnd).unwrap();
            bytes(CF_DIB.0 as u32).unwrap()
        };
        let (png, h1) = img::to_png(&Source::Dib(dib)).unwrap();
        let out = path.with_extension("2.png");
        std::fs::write(&out, &png).unwrap();
        let got = img::decode(out.to_str().unwrap()).unwrap();
        assert_eq!((got.w, got.h), (3, 2));
        assert_eq!(&got.data[..16], &px[..16]);
        assert_eq!(&got.data[16..20], &[207, 187, 132, 255]);

        // Same picture, same hash; files are read too.
        assert_eq!(img::to_png(&Source::File(out.to_str().unwrap().into())).unwrap().1, h1);
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(out);
        assert!(is_image_file("C:\\a.b\\Photo.WEBP") && !is_image_file("C:\\png\\notes.txt"));
        let _ = real;
    }
}
