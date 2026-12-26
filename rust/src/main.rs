//! ClipGrade: a small clipboard manager for Windows.
#![windows_subsystem = "windows"]

mod app;
mod clip;
mod dialog;
mod gfx;
mod history;
mod img;
mod menu;
mod model;
mod pages;
#[cfg(feature = "dev")]
mod shots;
mod sys;
mod ui;
mod update;

use app::{App, Later};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn main() -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }
    #[cfg(feature = "dev")]
    let (disk, mutex) = {
        let arg = |n: &str| std::env::args().skip_while(|a| a != n).nth(1);
        let dir = arg("--data").expect("dev builds need --data <folder>");
        if let Some(out) = arg("--shots") {
            return shots::run(dir.into(), out.into());
        }
        let name = dir.rsplit(['/', '\\']).next().unwrap_or("").to_string();
        (move || model::Disk::at(dir.into()), HSTRING::from(format!("Local\\ClipGrade_Dev_{name}")))
    };
    #[cfg(not(feature = "dev"))]
    let (disk, mutex) = (model::Disk::standard, h!("Local\\ClipGrade_SingleInstance").clone());

    // One copy at a time: they would fight over the history file. Same name as 1.x used.
    let _mutex = unsafe {
        let m = CreateMutexW(None, true, &mutex)?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(h) = FindWindowW(app::HUB_CLASS, None) {
                let _ = PostMessageW(Some(h), sys::WM_SECOND_START, WPARAM(0), LPARAM(0));
            }
            return Ok(());
        }
        m
    };

    let mut a = App::new(disk())?;
    a.start()?;
    app::install(a);
    run();
    app::with(|a| a.stop());
    Ok(())
}

fn run() {
    let mut m = MSG::default();
    unsafe {
        loop {
            if app::with(|a| a.animating()).unwrap_or(false) {
                // While scrolling, draw once per screen refresh.
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    if m.message == WM_QUIT {
                        return;
                    }
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
                app::with(|a| a.animate());
                let _ = DwmFlush();
            } else {
                if GetMessageW(&mut m, None, 0, 0).0 <= 0 {
                    return;
                }
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
    }
}

/// Runs what has to happen outside the app's own message handling.
fn run_later(l: Later) {
    match l {
        Later::Quit => unsafe { PostQuitMessage(0) },
        Later::ImportTheme => {
            if let Some(p) = file_dialog(None) {
                app::with(|a| a.import_theme(&p));
            }
        }
        Later::ExportTheme(name, json) => {
            if let Some(p) = file_dialog(Some(&name)) {
                let ok = std::fs::write(&p, json).is_ok();
                app::with(|a| {
                    if ok {
                        a.message("Theme exported", &format!("Saved to {p}"));
                    } else {
                        a.message("Export failed", "The file couldn't be saved there. Try another folder.");
                    }
                });
            }
        }
    }
}

/// Asks for a theme file: to save when `save_as` has a name, otherwise to open.
fn file_dialog(save_as: Option<&str>) -> Option<String> {
    unsafe {
        let owner = app::with(|a| a.window.hwnd)?;
        let d: IFileDialog = match save_as {
            Some(_) => CoCreateInstance::<_, IFileSaveDialog>(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?.into(),
            None => CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?.into(),
        };
        d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Theme file"), pszSpec: w!("*.json") }]).ok()?;
        d.SetDefaultExtension(w!("json")).ok()?;
        if let Some(n) = save_as {
            let safe: String = n.chars().map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
            d.SetFileName(&HSTRING::from(format!("{safe}.json"))).ok()?;
        }
        d.Show(Some(owner)).ok()?;
        let p = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}
