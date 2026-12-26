//! The running app: its windows, what each message does, and what each click does.

use crate::clip;
use crate::dialog::*;
use crate::gfx::*;
use crate::history::*;
use crate::img;
use crate::menu::{self, Cmd, Level};
use crate::model::*;
use crate::pages::*;
use crate::sys::*;
use crate::ui::*;
use crate::update::{self, Release, RELEASES};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Instant;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const HUB_CLASS: PCWSTR = w!("ClipGradeHub");
const FLOAT_CLASS: PCWSTR = w!("ClipGradeFloat");
const MAIN_CLASS: PCWSTR = w!("ClipGradeWindow");

const POPUP: (f32, f32) = (380.0, 480.0);
const SETTINGS: (f32, f32) = (760.0, 580.0);
const SETTINGS_MIN: (f32, f32) = (460.0, 420.0);

const T_CAPTURE: usize = 1;
const T_PASTE: usize = 2;
const T_FULLSCREEN: usize = 3;
const T_PREVIEW: usize = 4;
const T_SUBMENU: usize = 5;
const T_BLINK: usize = 6;
const T_UPDATE: usize = 7;
/// First look for updates after starting, then how often to see whether one is due.
const UPDATE_FIRST: u32 = if cfg!(feature = "dev") { 500 } else { 30_000 };
const UPDATE_EVERY: u32 = 3_600_000;

const HOTKEY: i32 = 1;

/// Read by the window procedure for messages that need an answer on the spot.
static RECORDING: AtomicBool = AtomicBool::new(false);
static IBEAM: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Which {
    Popup,
    Settings,
    Preview,
    Menu(usize),
}

/// A window and the state of the mouse in it.
#[derive(Default)]
pub struct Win {
    pub hwnd: HWND,
    pub surface: Option<Surface>,
    hits: Vec<Hit>,
    mouse: Option<(f32, f32)>,
    hot: Option<Act>,
    pressed: Option<Act>,
    double: bool,
    shown: bool,
    scale: f32,
    rect: RECT,
}
impl Win {
    fn invalidate(&self) {
        if self.shown {
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
    }
    fn hide(&mut self) {
        if self.shown {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
        *self = Win { hwnd: self.hwnd, ..Default::default() };
    }
    fn contains(&self, x: i32, y: i32) -> bool {
        let r = self.rect;
        self.shown && x >= r.left && x < r.right && y >= r.top && y < r.bottom
    }
}

enum PreviewOf {
    Text(Text),
    Image(String, (u32, u32), (f32, f32)),
}
#[derive(Clone, Copy, PartialEq)]
enum MenuFrom {
    Popup,
    Settings,
    Tray,
}

/// Things that run their own message loop, so they must wait until we're done here.
pub enum Later {
    ImportTheme,
    ExportTheme(String, String),
    Quit,
}

pub struct App {
    pub gfx: Gfx,
    disk: Disk,
    pub store: Store,
    pub settings: Settings,
    palette: Palette,
    pub pics: Pictures,
    pub popup: Win,
    pub hist: History,
    pub popup_dialog: Option<Dialog>,
    pub window: Win,
    pub pages: Pages,
    pub dialog: Option<Dialog>,
    preview: Win,
    preview_of: Option<PreviewOf>,
    preview_for: Option<(Which, String)>,
    /// The hover delay has passed; only the picture is still loading.
    preview_due: bool,
    menus: [Win; 2],
    pub levels: Vec<Level>,
    menu_from: MenuFrom,
    menu_scale: f32,
    /// Item whose submenu is open.
    sub_of: Option<usize>,
    /// The click that closed a menu should do nothing else.
    eat_click: Option<Instant>,
    before: HWND,
    paused: bool,
    retries: u32,
    caret_on: bool,
    boot: bool,
    tray_msg: u32,
    icon: HICON,
    /// The version being installed, to go back to if that is cancelled.
    installing: Option<Release>,
    last_frame: Instant,
    pub later: Vec<Later>,
}

fn px(v: f32, scale: f32) -> i32 {
    (v * scale).round() as i32
}
fn timer(id: usize, ms: u32) {
    unsafe {
        SetTimer(Some(hub()), id, ms, None);
    }
}
fn stop_timer(id: usize) {
    unsafe {
        let _ = KillTimer(Some(hub()), id);
    }
}

impl App {
    pub fn new(disk: Disk) -> Result<App> {
        let settings = disk.load_settings();
        let store = Store::open(disk.clone(), settings.max_history, new_id, now_iso);
        Ok(App {
            gfx: Gfx::new()?,
            palette: Palette::new(&settings.theme()),
            store,
            settings,
            disk,
            pics: Pictures::new(),
            popup: Win::default(),
            hist: History::default(),
            popup_dialog: None,
            window: Win::default(),
            pages: Pages::default(),
            dialog: None,
            preview: Win::default(),
            preview_of: None,
            preview_for: None,
            preview_due: false,
            menus: Default::default(),
            levels: vec![],
            menu_from: MenuFrom::Tray,
            menu_scale: 1.0,
            sub_of: None,
            eat_click: None,
            before: HWND::default(),
            paused: false,
            retries: 0,
            caret_on: true,
            boot: starts_on_boot(),
            tray_msg: 0,
            icon: HICON::default(),
            installing: None,
            last_frame: Instant::now(),
            later: vec![],
        })
    }

    /// Creates the windows and starts listening. Runs once, on the UI thread.
    pub fn start(&mut self) -> Result<()> {
        unsafe {
            let module = GetModuleHandleW(None)?;
            self.icon = LoadIconW(Some(module.into()), PCWSTR(1 as _))?;
            let class = |name, style| WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style,
                lpfnWndProc: Some(wndproc),
                hInstance: module.into(),
                hIcon: self.icon,
                lpszClassName: name,
                ..Default::default()
            };
            RegisterClassExW(&class(HUB_CLASS, WNDCLASS_STYLES(0)));
            RegisterClassExW(&class(FLOAT_CLASS, CS_DBLCLKS | CS_DROPSHADOW));
            RegisterClassExW(&class(MAIN_CLASS, CS_DBLCLKS));

            let hub = CreateWindowExW(Default::default(), HUB_CLASS, w!("ClipGrade"), WS_POPUP, 0, 0, 0, 0, None, None, Some(module.into()), None)?;
            start_hooks(hub);
            let float = |extra: WINDOW_EX_STYLE| {
                let ex = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | extra;
                CreateWindowExW(ex, FLOAT_CLASS, None, WS_POPUP, 0, 0, 0, 0, None, None, Some(module.into()), None)
            };
            self.popup.hwnd = float(Default::default())?;
            self.preview.hwnd = float(WS_EX_TRANSPARENT)?;
            for m in &mut self.menus {
                m.hwnd = float(Default::default())?;
            }
            AddClipboardFormatListener(hub)?;
            self.tray_msg = RegisterWindowMessageW(w!("TaskbarCreated"));
        }
        self.tray(NIM_ADD);
        self.apply_hotkey();
        self.apply_pause();
        timer(T_UPDATE, UPDATE_FIRST);
        Ok(())
    }

    pub fn stop(&mut self) {
        self.tray(NIM_DELETE);
        unsafe {
            let _ = UnregisterHotKey(Some(hub()), HOTKEY);
            let _ = RemoveClipboardFormatListener(hub());
        }
    }

    fn tray(&self, what: NOTIFY_ICON_MESSAGE) {
        let mut n = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hub(),
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: self.icon,
            ..Default::default()
        };
        "ClipGrade".encode_utf16().zip(&mut n.szTip).for_each(|(c, t)| *t = c);
        unsafe {
            let _ = Shell_NotifyIconW(what, &n);
        }
    }

    /// Tells the user once about each new version, as a Windows notification.
    fn announce(&mut self, version: &str) {
        if self.settings.notified_version == version {
            return;
        }
        self.settings.notified_version = version.into();
        self.save_settings();
        let mut n = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hub(),
            uID: 1,
            uFlags: NIF_INFO,
            dwInfoFlags: NIIF_USER,
            hBalloonIcon: self.icon,
            ..Default::default()
        };
        format!("ClipGrade {version} is available").encode_utf16().take(63).zip(&mut n.szInfoTitle).for_each(|(c, t)| *t = c);
        "Click here to update.".encode_utf16().zip(&mut n.szInfo).for_each(|(c, t)| *t = c);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &n);
        }
    }

    // ------------------------------------------------------------ shortcut

    /// Makes the active shortcut match the settings. False if Windows refused it.
    fn apply_hotkey(&mut self) -> bool {
        let h = &self.settings.hotkey;
        unsafe {
            let _ = UnregisterHotKey(Some(hub()), HOTKEY);
            let on = !self.paused && !self.pages.recording;
            want_hooks(WANT_WINV, on && h.use_win_v);
            if !on || h.use_win_v || h.key == 0 {
                return true;
            }
            RegisterHotKey(Some(hub()), HOTKEY, HOT_KEY_MODIFIERS(h.modifiers) | MOD_NOREPEAT, h.key).is_ok()
        }
    }
    fn apply_pause(&mut self) {
        if self.settings.pause_in_fullscreen {
            timer(T_FULLSCREEN, 1500);
        } else {
            stop_timer(T_FULLSCREEN);
            self.set_paused(false);
        }
    }
    fn set_paused(&mut self, on: bool) {
        if self.paused != on {
            self.paused = on;
            self.apply_hotkey();
            if on {
                self.hide_popup();
            }
        }
    }
    fn record(&mut self, on: bool) {
        self.pages.recording = on;
        RECORDING.store(on, Relaxed);
        self.apply_hotkey();
        self.window.invalidate();
    }
    fn recorded(&mut self, vk: u32) {
        let held = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) < 0 };
        let is_mod = matches!(VIRTUAL_KEY(vk as u16), VK_CONTROL | VK_SHIFT | VK_MENU | VK_LWIN | VK_RWIN);
        if is_mod {
            return;
        }
        let win = held(VK_LWIN) || held(VK_RWIN);
        let mods = held(VK_MENU) as u32 | (held(VK_CONTROL) as u32) << 1 | (held(VK_SHIFT) as u32) << 2 | (win as u32) << 3;
        if vk == VK_ESCAPE.0 as u32 && mods == 0 {
            return self.record(false);
        }
        if mods & !4 == 0 && !(0x70..=0x87).contains(&vk) {
            self.pages.say("Add Ctrl, Alt or Win to the shortcut, or use a function key.");
            return self.window.invalidate();
        }
        (self.settings.hotkey.modifiers, self.settings.hotkey.key) = (mods, vk);
        self.pages.recording = false;
        RECORDING.store(false, Relaxed);
        if self.apply_hotkey() {
            self.pages.say(format!("Shortcut set to {}.", hotkey_name(mods, vk)));
        } else {
            (self.settings.hotkey.modifiers, self.settings.hotkey.key) = (0, 0);
            self.dialog = Some(Dialog::Message {
                title: "Shortcut not available".into(),
                text: format!("{} is already used by Windows or another app, so there is no shortcut set now. Pick a different one.", hotkey_name(mods, vk)),
            });
        }
        self.save_settings();
        self.window.invalidate();
    }

    fn save_settings(&mut self) {
        self.disk.save_settings(&self.settings);
    }
    pub fn apply_theme(&mut self) {
        self.palette = Palette::new(&self.settings.theme());
        self.dark_title();
        self.redraw();
    }
    fn dark_title(&self) {
        if !self.window.hwnd.is_invalid() {
            let on = BOOL::from(self.palette.is_dark());
            unsafe {
                let _ = DwmSetWindowAttribute(self.window.hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, (&on as *const BOOL).cast(), 4);
            }
        }
    }
    fn redraw(&self) {
        self.popup.invalidate();
        self.window.invalidate();
        self.menus.iter().for_each(Win::invalidate);
    }
    /// Call after the history changed.
    fn changed(&mut self) {
        self.hist.revalidate(&self.store);
        self.pages.hist.revalidate(&self.store);
        self.redraw();
    }

    // ------------------------------------------------------------ popup

    fn toggle_popup(&mut self) {
        if self.popup.shown { self.hide_popup() } else { self.show_popup() }
    }
    pub fn show_popup(&mut self) {
        self.close_menu();
        self.before = unsafe { GetForegroundWindow() };
        self.hist.reset(&self.store);
        self.popup_dialog = None;
        let anchor = caret_rect(self.before).unwrap_or_else(|| {
            let p = cursor();
            RECT { left: p.x, top: p.y, right: p.x, bottom: p.y }
        });
        let (work, scale) = monitor_at(POINT { x: anchor.left, y: anchor.top });
        let (w, h) = (px(POPUP.0, scale), px(POPUP.1, scale));
        let (x, y) = place(anchor, w, h, px(8.0, scale), work);
        self.show_float(Which::Popup, x, y, w, h, scale);
        want_hooks(WANT_POPUP, true);
    }
    pub fn hide_popup(&mut self) {
        self.close_menu();
        self.hide_preview();
        want_hooks(WANT_POPUP, false);
        self.popup.hide();
        self.popup_dialog = None;
    }

    /// Draws first, then shows, so a window never appears empty or in the wrong size.
    fn show_float(&mut self, which: Which, x: i32, y: i32, w: i32, h: i32, scale: f32) {
        let gfx = &self.gfx;
        let surface = Surface::new(gfx, w, h, scale).ok();
        let win = self.win(which);
        win.surface = surface;
        win.scale = scale;
        win.rect = RECT { left: x, top: y, right: x + w, bottom: y + h };
        self.draw(which);
        let win = self.win(which);
        win.shown = true;
        unsafe {
            let _ = SetWindowPos(win.hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        if let Some(s) = &win.surface {
            s.present(win.hwnd);
        }
    }

    fn copy(&mut self, id: &str) -> bool {
        let Some(e) = self.store.get(id) else { return false };
        match &e.image_path {
            Some(p) if e.is_image() => clip::write_image(hub(), p),
            _ => clip::write_text(hub(), e.text.as_deref().unwrap_or("")),
        }
    }
    fn paste(&mut self, id: &str) {
        let ok = self.copy(id);
        self.hide_popup();
        if ok {
            timer(T_PASTE, 90);
        }
    }
    fn delete(&mut self, id: &str) {
        if let Some(p) = self.store.get(id).and_then(|e| e.image_path.clone()) {
            self.pics.forget(&p);
        }
        self.store.delete(id);
        self.changed();
    }

    // ------------------------------------------------------------ menus

    fn open_menu(&mut self, from: MenuFrom, items: Vec<menu::Item>, at: RECT, scale: f32, min_w: f32) {
        self.hide_preview();
        self.menu_from = from;
        self.menu_scale = scale;
        self.levels = vec![Level::new(items)];
        self.show_level(0, at, min_w);
        want_hooks(WANT_MENU, true);
    }
    /// `at` is what the menu hangs from: a point, a control or the parent item.
    fn show_level(&mut self, i: usize, at: RECT, min_w: f32) {
        let k = self.menu_scale;
        let (w, h) = self.levels[i].size(&self.gfx, min_w);
        let (work, _) = monitor_at(POINT { x: at.left, y: at.top });
        let (w, h) = (px(w, k), px(h, k).min(work.bottom - work.top));
        let (mut x, mut y) = if i == 0 { (at.left, at.bottom) } else { (at.right, at.top) };
        if x + w > work.right {
            x = if i == 0 { work.right - w } else { at.left - w };
        }
        if y + h > work.bottom {
            y = if i == 0 && at.top - h >= work.top { at.top - h } else { work.bottom - h };
        }
        self.show_float(Which::Menu(i), x.max(work.left), y.max(work.top), w, h, k);
    }
    fn open_submenu(&mut self) {
        let Some(sel) = self.levels.first().and_then(|l| l.sel) else { return };
        if self.sub_of == Some(sel) {
            return;
        }
        self.close_submenu();
        let sub = self.levels[0].items[sel].sub.clone();
        if sub.is_empty() {
            return;
        }
        self.sub_of = Some(sel);
        let (r, k) = (self.menus[0].rect, self.menu_scale);
        let top = r.top + px(self.levels[0].top_of(sel) - 5.0, k);
        self.levels.push(Level::new(sub));
        self.show_level(1, RECT { left: r.left + px(3.0, k), top, right: r.right - px(3.0, k), bottom: top }, 0.0);
    }
    fn close_submenu(&mut self) {
        self.sub_of = None;
        self.levels.truncate(1);
        self.menus[1].hide();
    }
    pub fn close_menu(&mut self) {
        stop_timer(T_SUBMENU);
        if !self.levels.is_empty() {
            want_hooks(WANT_MENU, false);
            self.levels.clear();
            self.sub_of = None;
            self.menus.iter_mut().for_each(Win::hide);
        }
    }
    fn menu_key(&mut self, vk: VIRTUAL_KEY) {
        let last = self.levels.len() - 1;
        match vk {
            VK_ESCAPE => {
                self.close_menu();
                if self.menu_from == MenuFrom::Popup {
                    self.hide_popup();
                }
            }
            VK_UP | VK_DOWN => {
                self.levels[last].step(if vk == VK_UP { -1 } else { 1 });
                self.menus[last].invalidate();
            }
            VK_LEFT if last > 0 => self.close_submenu(),
            VK_RIGHT if last == 0 => {
                self.open_submenu();
                self.first_in_submenu();
            }
            VK_RETURN => {
                if let Some(i) = self.levels[last].sel {
                    self.pick(last, i);
                    self.first_in_submenu();
                }
            }
            _ => {}
        }
    }
    fn first_in_submenu(&mut self) {
        if let Some(l) = self.levels.get_mut(1) {
            l.step(1);
            self.menus[1].invalidate();
        }
    }
    fn pick(&mut self, level: usize, i: usize) {
        let Some(it) = self.levels.get(level).and_then(|l| l.items.get(i)) else { return };
        if !it.sub.is_empty() {
            self.levels[0].sel = Some(i);
            return self.open_submenu();
        }
        let cmd = it.cmd.clone();
        self.close_menu();
        self.run(cmd);
    }
    fn run(&mut self, cmd: Cmd) {
        let in_popup = self.menu_from == MenuFrom::Popup;
        match cmd {
            Cmd::None => {}
            Cmd::Paste(id) => self.paste(&id),
            Cmd::Copy(id) => {
                let ok = self.copy(&id);
                if in_popup { self.hide_popup() } else { self.copied(ok) }
            }
            Cmd::Pin(id) => {
                self.store.toggle_pin(&id);
                self.changed();
            }
            Cmd::Delete(id) => self.delete(&id),
            Cmd::Tag(id, name) => {
                if let Some(t) = self.settings.tags.iter().find(|t| t.name == name) {
                    self.store.toggle_tag(&id, t);
                }
                self.changed();
            }
            Cmd::NewTag(id) => {
                let d = Some(Dialog::tag(Some(id), self.settings.tags.len()));
                if in_popup { self.popup_dialog = d } else { self.dialog = d }
                self.redraw();
            }
            Cmd::Show => self.show_popup(),
            Cmd::Open(page) => {
                self.hide_popup();
                self.show_settings(page);
            }
            Cmd::Update => {
                self.show_settings(Page::About);
                self.check_update();
            }
            Cmd::Boot => self.toggle_boot(),
            Cmd::Theme(name) => {
                self.settings.selected_theme = name;
                self.save_settings();
                self.apply_theme();
            }
            Cmd::Exit => self.later.push(Later::Quit),
        }
    }
    fn copied(&mut self, ok: bool) {
        self.pages.say(if ok { "Copied." } else { "Couldn't copy: another program is using the clipboard. Try again." });
        self.window.invalidate();
    }
    fn toggle_boot(&mut self) {
        set_start_on_boot(!self.boot);
        self.boot = starts_on_boot();
        self.window.invalidate();
    }

    // ------------------------------------------------------------ settings window

    pub fn show_settings(&mut self, page: Page) {
        self.pages.go(page);
        self.boot = starts_on_boot();
        unsafe {
            if self.window.hwnd.is_invalid() {
                let (work, k) = monitor_at(cursor());
                let (w, h) = (px(SETTINGS.0, k).min(work.right - work.left), px(SETTINGS.1, k).min(work.bottom - work.top));
                let (x, y) = ((work.left + work.right - w) / 2, (work.top + work.bottom - h) / 2);
                let module = GetModuleHandleW(None).unwrap_or_default();
                let Ok(hwnd) = CreateWindowExW(Default::default(), MAIN_CLASS, w!("ClipGrade Settings"), WS_OVERLAPPEDWINDOW, x, y, w, h, None, None, Some(module.into()), None) else {
                    return;
                };
                self.window.hwnd = hwnd;
                self.dark_title();
            }
            if !self.window.shown {
                self.pages.hist.reset(&self.store);
                self.window.shown = true;
            }
            let _ = ShowWindow(self.window.hwnd, if IsIconic(self.window.hwnd).as_bool() { SW_RESTORE } else { SW_SHOW });
            let _ = SetForegroundWindow(self.window.hwnd);
        }
        timer(T_BLINK, 530);
        self.window.invalidate();
    }
    fn close_settings(&mut self) {
        if let Some(Dialog::Color { of: ColorOf::Theme(_), .. }) = &self.dialog {
            self.dialog_cancel(Which::Settings);
        }
        self.close_menu();
        self.hide_preview();
        self.record(false);
        stop_timer(T_BLINK);
        let hwnd = self.window.hwnd;
        self.window = Win::default();
        self.dialog = None;
        // An update keeps going, and stays on offer, with the window closed.
        let update = std::mem::replace(&mut self.pages.update, UpdateState::Idle);
        self.pages = Pages { update, ..Default::default() };
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
    fn updating(&self) -> bool {
        matches!(self.pages.update, UpdateState::Checking | UpdateState::Downloading(_) | UpdateState::Installing)
    }
    fn check_update(&mut self) {
        if self.updating() {
            return;
        }
        self.pages.update = UpdateState::Checking;
        self.window.invalidate();
        std::thread::spawn(|| post_box(WM_UPDATE, (false, update::check())));
    }
    /// The daily check. It stays out of sight unless it finds something.
    fn check_update_quietly(&mut self) {
        if !self.updating() && self.settings.update_check_due(unix_now()) {
            std::thread::spawn(|| post_box(WM_UPDATE, (true, update::check())));
        }
    }
    fn update_checked(&mut self, quiet: bool, r: std::result::Result<Option<Release>, String>) {
        if r.is_ok() {
            self.settings.last_update_check = unix_now();
            self.save_settings();
        }
        if quiet && (self.updating() || r.is_err()) {
            return;
        }
        self.pages.update = match r {
            Ok(None) => UpdateState::Current,
            Ok(Some(r)) => {
                if quiet {
                    self.announce(&r.version);
                }
                UpdateState::Available(r)
            }
            Err(e) => UpdateState::Failed(format!("Couldn't check for updates. {e}")),
        };
        self.window.invalidate();
    }
    fn install_update(&mut self) {
        if let UpdateState::Available(r) = &self.pages.update {
            let r = r.clone();
            self.installing = Some(r.clone());
            self.pages.note = None;
            self.pages.update = UpdateState::Downloading(0);
            update::start(r);
        }
    }

    // ------------------------------------------------------------ dialogs

    fn dialog_of(&mut self, w: Which) -> &mut Option<Dialog> {
        if w == Which::Popup { &mut self.popup_dialog } else { &mut self.dialog }
    }
    fn dialog_changed(&mut self, w: Which) {
        if let Some(d) = self.dialog_of(w) {
            d.typed();
        }
        self.live_color();
        self.win(w).invalidate();
    }
    /// Shows a theme colour across the app while it is being picked.
    fn live_color(&mut self) {
        if let Some(Dialog::Color { of: ColorOf::Theme(i), hsv, .. }) = &self.dialog {
            let (i, c) = (*i, Color::from_hsv(hsv.0, hsv.1, hsv.2).hex());
            if let Some(t) = self.settings.custom_theme_mut() {
                *t.colors.slot_mut(i) = c;
            }
            self.apply_theme();
        }
    }
    fn dialog_cancel(&mut self, w: Which) {
        if let Some(Dialog::Color { of: ColorOf::Theme(i), before, .. }) = self.dialog_of(w).take() {
            if let Some(t) = self.settings.custom_theme_mut() {
                *t.colors.slot_mut(i) = before;
            }
            self.apply_theme();
        }
        self.win(w).invalidate();
    }
    fn dialog_ok(&mut self, w: Which) {
        if !self.dialog_of(w).as_ref().is_some_and(Dialog::can_ok) {
            return;
        }
        match self.dialog_of(w).take().unwrap() {
            Dialog::Tag { name, color, entry } => {
                let t = self.settings.upsert_tag(&name.text, TAG_COLORS[color]);
                self.store.recolor_tag(&t);
                if let Some(id) = entry {
                    self.store.set_tag(&id, Some(&t));
                }
                self.save_settings();
            }
            Dialog::ThemeName { name } => {
                let name = self.settings.unique_theme_name(name.text.trim());
                let colors = self.settings.theme();
                self.add_theme(name, colors);
            }
            Dialog::Color { of, hsv, .. } => {
                let hex = Color::from_hsv(hsv.0, hsv.1, hsv.2).hex();
                match of {
                    ColorOf::Theme(i) => {
                        if let Some(t) = self.settings.custom_theme_mut() {
                            *t.colors.slot_mut(i) = hex;
                        }
                    }
                    ColorOf::Tag(name) => {
                        let t = self.settings.upsert_tag(&name, &hex);
                        self.store.recolor_tag(&t);
                    }
                }
                self.save_settings();
                self.apply_theme();
            }
            Dialog::Confirm { what: Confirm::DeleteTag(name), .. } => self.delete_tag(&name),
            Dialog::Confirm { what: Confirm::DeleteTheme, .. } => {
                let name = std::mem::replace(&mut self.settings.selected_theme, "Dark".into());
                self.settings.custom_themes.retain(|t| t.name != name);
                self.save_settings();
                self.apply_theme();
            }
            Dialog::Message { .. } => {}
        }
        self.changed();
    }
    fn delete_tag(&mut self, name: &str) {
        self.settings.tags.retain(|t| !t.name.eq_ignore_ascii_case(name));
        self.save_settings();
        self.store.remove_tag_everywhere(name);
        self.changed();
    }
    fn add_theme(&mut self, name: String, colors: ThemeColors) {
        self.settings.custom_themes.push(NamedTheme { name: name.clone(), colors });
        self.settings.selected_theme = name;
        self.save_settings();
        self.apply_theme();
    }
    pub fn import_theme(&mut self, path: &str) {
        let read = std::fs::read_to_string(path).ok();
        // A theme file must at least have its colours.
        let theme = read.and_then(|t| {
            let v: serde_json::Value = serde_json::from_str(t.trim_start_matches('\u{feff}')).ok()?;
            v.get("Colors")?.as_object()?;
            serde_json::from_value::<NamedTheme>(v).ok()
        });
        match theme {
            Some(mut t) => {
                let dark = ThemeColors::dark();
                for i in 0..8 {
                    if Color::parse(t.colors.slot(i)).is_none() {
                        *t.colors.slot_mut(i) = dark.slot(i).clone();
                    }
                }
                let stem = std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let name = self.settings.unique_theme_name(if t.name.trim().is_empty() { &stem } else { t.name.trim() });
                self.pages.say(format!("Imported {name}."));
                self.add_theme(name, t.colors);
            }
            None => self.message("Import failed", "That file isn't a ClipGrade theme."),
        }
    }
    pub fn message(&mut self, title: &str, text: &str) {
        self.dialog = Some(Dialog::Message { title: title.into(), text: text.into() });
        self.window.invalidate();
    }

    // ------------------------------------------------------------ hover preview

    fn hide_preview(&mut self) {
        stop_timer(T_PREVIEW);
        self.preview_for = None;
        self.preview_due = false;
        self.preview_of = None;
        self.preview.hide();
    }
    /// Called whenever the thing under the mouse changed.
    fn hover_changed(&mut self, w: Which) {
        let on = match (&self.win(w).hot, w) {
            (Some(Act::RowBody(id)), Which::Popup | Which::Settings) => Some((w, id.clone())),
            _ => None,
        };
        if on != self.preview_for {
            self.hide_preview();
            if on.is_some() && self.levels.is_empty() {
                self.preview_for = on;
                timer(T_PREVIEW, 600);
            }
        }
    }
    fn show_preview(&mut self) {
        let Some((w, id)) = self.preview_for.clone() else { return };
        let Some(e) = self.store.get(&id) else { return };
        let owner = if w == Which::Popup { &self.popup } else { &self.window };
        let k = owner.scale;
        let (of, tw, th) = if e.is_image() {
            let path = e.image_path.clone().unwrap_or_default();
            let (iw, ih) = img::fit(e.dims.0, e.dims.1, 520.0 * k, 420.0 * k);
            let max = ((520.0 * k) as u32, (420.0 * k) as u32);
            if self.pics.get(&path, max.0, max.1).is_none() {
                return; // comes back here once it is decoded
            }
            (PreviewOf::Image(path, max, (iw / k, ih / k)), iw / k, ih / k)
        } else {
            let text: String = e.text.as_deref().unwrap_or("").trim().chars().take(4000).collect();
            let t = self.gfx.para_lines(&text.replace('\t', "    "), Font::Body, 440.0, 26);
            let (a, b) = (t.w, t.h);
            (PreviewOf::Text(t), a, b)
        };
        self.preview_of = Some(of);
        let (pw, ph) = (px(tw + 24.0, k), px(th + 20.0, k));
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(owner.hwnd, &mut r);
        }
        let (c, gap) = (cursor(), px(8.0, k));
        let (work, _) = monitor_at(c);
        // Beside the window; next to the mouse only when neither side has room.
        let x = if r.right + gap + pw <= work.right {
            r.right + gap
        } else if r.left - gap - pw >= work.left {
            r.left - gap - pw
        } else {
            (c.x + 2 * gap).min(work.right - pw).max(work.left)
        };
        let beside = x >= r.right || x + pw <= r.left;
        let y = if beside { c.y - px(24.0, k) } else { c.y + 3 * gap };
        let y = if !beside && y + ph > work.bottom { c.y - ph - gap } else { y.min(work.bottom - ph) };
        self.show_float(Which::Preview, x, y.max(work.top), pw, ph, k);
    }

    // ------------------------------------------------------------ drawing

    fn win(&mut self, w: Which) -> &mut Win {
        match w {
            Which::Popup => &mut self.popup,
            Which::Settings => &mut self.window,
            Which::Preview => &mut self.preview,
            Which::Menu(i) => &mut self.menus[i],
        }
    }
    fn which(&self, h: HWND) -> Option<Which> {
        [(self.popup.hwnd, Which::Popup), (self.window.hwnd, Which::Settings), (self.preview.hwnd, Which::Preview), (self.menus[0].hwnd, Which::Menu(0)), (self.menus[1].hwnd, Which::Menu(1))]
            .into_iter()
            .find(|w| w.0 == h && !h.is_invalid())
            .map(|w| w.1)
    }

    /// Draws a window into its surface. Draws again if that moved something under the mouse.
    pub fn draw(&mut self, w: Which) {
        for _ in 0..2 {
            let Some(s) = self.win(w).surface.take() else { return };
            let (hot, pressed) = (self.win(w).hot.clone(), self.win(w).pressed.clone());
            let caret = self.caret_on || w == Which::Popup;
            s.begin(if matches!(w, Which::Menu(_) | Which::Preview) { self.palette.row } else { self.palette.bg });
            let mut f = Frame::new(&self.gfx, &s, self.palette, hot.clone(), pressed, caret);
            match w {
                Which::Popup => {
                    let (fw, fh) = s.size();
                    f.label("Clipboard", Font::Head, rect(16.0, 12.0, fw - 32.0, 22.0), f.p.text);
                    let focus = !self.hist.field.text.is_empty();
                    self.hist.draw(&mut f, rect(16.0, 44.0, fw - 32.0, fh - 56.0), &self.store, &mut self.pics, focus);
                    if let Some(d) = &mut self.popup_dialog {
                        d.draw(&mut f);
                    }
                    f.s.frame(rect(0.0, 0.0, fw, fh), f.p.line);
                }
                Which::Settings => {
                    let folder = self.disk.root.display().to_string();
                    let mut d = Data { settings: &self.settings, store: &self.store, pics: &mut self.pics, boot: self.boot, folder };
                    self.pages.draw(&mut f, &mut d);
                    if let Some(d) = &mut self.dialog {
                        d.draw(&mut f);
                    }
                    if let Some(h) = self.pages.key_focus.as_ref().and_then(|a| f.hits.iter().rev().find(|h| h.act == *a)) {
                        f.s.frame(h.r.inset(-2.0, -2.0), f.p.text);
                    }
                }
                Which::Menu(i) => {
                    if let Some(l) = self.levels.get_mut(i) {
                        l.draw(&mut f, i);
                    }
                }
                Which::Preview => {
                    let (fw, fh) = s.size();
                    match &self.preview_of {
                        Some(PreviewOf::Text(t)) => f.s.text(t, 12.0, 10.0, f.p.text),
                        Some(PreviewOf::Image(path, max, size)) => {
                            if let Some(b) = self.pics.get(path, max.0, max.1).and_then(|p| s.picture(p.w, p.h, &p.data)) {
                                f.s.image(&b, rect(12.0, 10.0, size.0, size.1));
                            }
                        }
                        None => {}
                    }
                    f.s.frame(rect(0.0, 0.0, fw, fh), f.p.line);
                }
            }
            let hits = std::mem::take(&mut f.hits);
            s.end();
            let win = self.win(w);
            win.surface = Some(s);
            win.hits = hits;
            win.hot = hit_at(&win.hits, win.mouse);
            if win.hot == hot {
                break;
            }
        }
    }
    /// Renders a window off screen, for checking the design without showing anything.
    #[cfg(feature = "dev")]
    pub fn shot(&mut self, w: Which, size: (f32, f32), scale: f32, mouse: Option<(f32, f32)>) -> Vec<u8> {
        let (pw, ph) = (px(size.0, scale), px(size.1, scale));
        let s = Surface::new(&self.gfx, pw, ph, scale).unwrap();
        let win = self.win(w);
        win.surface = Some(s);
        win.mouse = mouse;
        self.draw(w); // the first pass learns the layout
        self.draw(w);
        let s = self.win(w).surface.take().unwrap();
        img::encode_bgra(pw as u32, ph as u32, &s.pixels())
    }
    #[cfg(feature = "dev")]
    pub fn menu_size(&self, i: usize) -> (f32, f32) {
        self.levels[i].size(&self.gfx, 0.0)
    }
    fn paint(&mut self, w: Which) {
        if !self.win(w).shown {
            return;
        }
        if w == Which::Settings {
            let mut r = RECT::default();
            let (hwnd, k);
            unsafe {
                hwnd = self.window.hwnd;
                let _ = GetClientRect(hwnd, &mut r);
                k = GetDpiForWindow(hwnd) as f32 / 96.0;
            }
            if r.right == 0 || r.bottom == 0 {
                return; // minimised
            }
            self.window.scale = k;
            if !self.window.surface.as_ref().is_some_and(|s| (s.pw, s.ph, s.scale) == (r.right, r.bottom, k)) {
                self.window.surface = None;
                self.window.surface = Surface::new(&self.gfx, r.right, r.bottom, k).ok();
            }
        }
        self.draw(w);
        let win = self.win(w);
        if let Some(s) = &win.surface {
            s.present(win.hwnd);
        }
    }

    // ------------------------------------------------------------ smooth scrolling

    fn scrolls(&mut self) -> [(Which, &mut Scroll); 3] {
        [(Which::Popup, &mut self.hist.scroll), (Which::Settings, &mut self.pages.hist.scroll), (Which::Settings, &mut self.pages.scroll)]
    }
    pub fn animating(&mut self) -> bool {
        let (a, b) = (self.popup.shown, self.window.shown);
        let any = self.scrolls().iter().any(|(w, s)| s.moving() && if *w == Which::Popup { a } else { b });
        if !any {
            self.last_frame = Instant::now();
        }
        any
    }
    pub fn animate(&mut self) {
        let dt = self.last_frame.elapsed().as_secs_f32().min(0.05);
        self.last_frame = Instant::now();
        let mut dirty = vec![];
        for (w, s) in self.scrolls() {
            if s.moving() {
                s.step(dt.max(0.001));
                dirty.push(w);
            }
        }
        dirty.dedup();
        dirty.into_iter().for_each(|w| self.paint(w));
    }
    fn scroll_of(&mut self, w: Which) -> Option<&mut Scroll> {
        Some(match w {
            Which::Popup => &mut self.hist.scroll,
            Which::Settings if self.pages.page == Page::Clipboard => &mut self.pages.hist.scroll,
            Which::Settings => &mut self.pages.scroll,
            Which::Menu(i) => &mut self.levels.get_mut(i)?.scroll,
            Which::Preview => return None,
        })
    }

    // ------------------------------------------------------------ mouse

    fn mouse_moved(&mut self, w: Which, p: Option<(f32, f32)>) {
        let win = self.win(w);
        win.mouse = p;
        let hot = hit_at(&win.hits, p);
        let drag = win.pressed.clone().filter(Act::drags);
        let changed = hot != win.hot;
        win.hot = hot.clone();
        IBEAM.store(hot == Some(Act::Field), Relaxed);
        if let (Some(a), Some(p)) = (drag, p) {
            self.drag(w, &a, p, false);
        } else if changed {
            if let Which::Menu(l) = w {
                self.menu_hover(l, hot);
            }
            self.win(w).invalidate();
            self.hover_changed(w);
        }
    }
    fn menu_hover(&mut self, level: usize, hot: Option<Act>) {
        let Some(Act::Item(_, i)) = hot else { return };
        let Some(l) = self.levels.get_mut(level) else { return };
        l.sel = Some(i);
        if level == 0 {
            // A short wait lets the mouse cut across other items on its way to the submenu.
            timer(T_SUBMENU, 140);
        } else {
            stop_timer(T_SUBMENU);
            self.levels[0].sel = self.sub_of;
            self.menus[0].invalidate();
        }
    }
    fn submenu_due(&mut self) {
        if self.levels.is_empty() {
            return;
        }
        // In the submenu already: keep the parent item lit.
        if self.menus[1].mouse.is_some() {
            return;
        }
        self.open_submenu();
        self.menus[0].invalidate();
    }

    fn mouse_down(&mut self, w: Which, p: (f32, f32), double: bool) {
        if self.eating() {
            return;
        }
        self.mouse_moved(w, Some(p));
        self.hide_preview();
        let win = self.win(w);
        win.pressed = win.hot.clone();
        win.double = double;
        let (act, hwnd) = (win.hot.clone(), win.hwnd);
        unsafe {
            SetCapture(hwnd);
        }
        if w == Which::Settings {
            self.pages.key_focus = None;
            self.pages.search_focus = act == Some(Act::Field) && self.dialog.is_none();
            if self.pages.recording && act != Some(Act::Record) {
                self.record(false);
            }
        }
        if let Some(a) = act.filter(Act::drags) {
            self.drag(w, &a, p, true);
        }
        self.win(w).invalidate();
    }
    fn drag(&mut self, w: Which, a: &Act, p: (f32, f32), first: bool) {
        match a {
            Act::ScrollBar => {
                if let Some(s) = self.scroll_of(w) {
                    s.drag(p.1);
                }
            }
            Act::HistorySize => self.pages.sizing = Some(self.pages.slider_value(p.0)),
            Act::Field => {
                let field = match w {
                    Which::Popup => self.popup_dialog.as_mut().and_then(Dialog::field),
                    _ if self.dialog.is_some() => self.dialog.as_mut().and_then(Dialog::field),
                    _ => Some(&mut self.pages.hist.field),
                };
                if let Some(t) = field {
                    t.click(&self.gfx, p.0, !first);
                }
            }
            a => {
                if let Some(d) = self.dialog_of(w) {
                    d.drag(a, p);
                }
                self.live_color();
            }
        }
        self.win(w).invalidate();
    }
    fn mouse_up(&mut self, w: Which, p: (f32, f32)) {
        unsafe {
            let _ = ReleaseCapture();
        }
        let win = self.win(w);
        let (pressed, double) = (win.pressed.take(), win.double);
        self.mouse_moved(w, Some(p));
        if let Some(n) = self.pages.sizing.take() {
            self.settings.max_history = n;
            self.save_settings();
            self.store.set_max(n);
            self.changed();
        }
        let win = self.win(w);
        win.invalidate();
        // Text can grow or shrink under the mouse, so a row counts as one target.
        let same = match (&pressed, &win.hot) {
            (Some(Act::Row(a) | Act::RowBody(a)), Some(Act::Row(b) | Act::RowBody(b))) => a == b,
            (a, b) => a == b,
        };
        if let (true, Some(a)) = (same, pressed) {
            self.click(w, a, double);
        }
    }
    fn eating(&self) -> bool {
        self.eat_click.is_some_and(|t| t.elapsed().as_millis() < 1000)
    }
    fn right_click(&mut self, w: Which) {
        let Some(Act::Row(id) | Act::RowBody(id)) = self.win(w).hot.clone() else { return };
        let Some(e) = self.store.get(&id) else { return };
        let popup = w == Which::Popup;
        let items = menu::for_entry(e, &self.settings.tags, popup);
        let hist = if popup { &mut self.hist } else { &mut self.pages.hist };
        hist.sel = Some(id);
        let (c, k) = (cursor(), self.win(w).scale);
        self.win(w).invalidate();
        self.open_menu(if popup { MenuFrom::Popup } else { MenuFrom::Settings }, items, RECT { left: c.x, top: c.y, right: c.x, bottom: c.y }, k, 0.0);
    }
    /// A mouse button went down anywhere on screen while the popup or a menu is open.
    fn clicked_anywhere(&mut self, x: i32, y: i32) {
        self.eat_click = None;
        if !self.levels.is_empty() {
            if self.menus.iter().any(|m| m.contains(x, y)) {
                return;
            }
            self.close_menu();
            let under = unsafe { WindowFromPoint(POINT { x, y }) };
            if self.popup.contains(x, y) || under == self.window.hwnd {
                self.eat_click = Some(Instant::now());
            }
        }
        if self.popup.shown && !self.popup.contains(x, y) {
            self.hide_popup();
        }
    }

    // ------------------------------------------------------------ what clicks do

    fn click(&mut self, w: Which, a: Act, double: bool) {
        let popup = w == Which::Popup;
        match a {
            Act::Row(id) | Act::RowBody(id) if popup => {
                self.hist.sel = Some(id.clone());
                if double || !self.settings.paste_on_double_click {
                    self.paste(&id);
                }
            }
            Act::Row(id) | Act::RowBody(id) => {
                self.pages.hist.sel = Some(id.clone());
                if double {
                    let ok = self.copy(&id);
                    self.copied(ok);
                }
            }
            Act::Filter(t) => {
                let h = if popup { &mut self.hist } else { &mut self.pages.hist };
                h.filter = t;
                h.select_first(&self.store);
            }
            Act::ClearField => {
                let h = if popup { &mut self.hist } else { &mut self.pages.hist };
                h.field.set("");
                h.select_first(&self.store);
            }
            Act::Item(l, i) => self.pick(l, i),
            Act::Nav(p) => self.pages.go(p),
            Act::WinV => {
                self.settings.hotkey.use_win_v ^= true;
                self.save_settings();
                self.apply_hotkey();
            }
            Act::Record => {
                self.pages.note = None;
                let on = !self.pages.recording;
                self.record(on);
            }
            Act::ClearHotkey => {
                (self.settings.hotkey.modifiers, self.settings.hotkey.key) = (0, 0);
                self.save_settings();
                self.apply_hotkey();
                self.pages.say("No shortcut set. Double-click the tray icon to open the clipboard.");
            }
            Act::DoubleClick => {
                self.settings.paste_on_double_click ^= true;
                self.save_settings();
            }
            Act::PauseFullscreen => {
                self.settings.pause_in_fullscreen ^= true;
                self.save_settings();
                self.apply_pause();
            }
            Act::Boot => self.toggle_boot(),
            Act::ThemeList => {
                let (b, k) = (self.pages.theme_box, self.window.scale);
                let mut a = POINT { x: px(b.x, k), y: px(b.y, k) };
                unsafe {
                    let _ = ClientToScreen(self.window.hwnd, &mut a);
                }
                let at = RECT { left: a.x, top: a.y, right: a.x + px(b.w, k), bottom: a.y + px(b.h + 2.0, k) };
                self.open_menu(MenuFrom::Settings, menu::for_themes(&self.settings), at, k, b.w);
            }
            Act::ThemeNew => self.dialog = Some(Dialog::ThemeName { name: TextField::with("My theme") }),
            Act::ThemeImport => self.later.push(Later::ImportTheme),
            Act::ThemeExport => {
                let t = NamedTheme { name: self.settings.selected_theme.clone(), colors: self.settings.theme() };
                let json = serde_json::to_string_pretty(&t).unwrap_or_default();
                self.later.push(Later::ExportTheme(t.name, json));
            }
            Act::ThemeDelete => {
                self.dialog = Some(Dialog::Confirm {
                    title: "Delete theme?".into(),
                    text: format!("{} will be gone for good. Export it first if you might want it back.", self.settings.selected_theme),
                    ok: "Delete",
                    what: Confirm::DeleteTheme,
                })
            }
            Act::ThemeColor(i) => self.dialog = Some(Dialog::color(ColorOf::Theme(i), self.settings.theme().slot(i))),
            Act::TagNew => self.dialog = Some(Dialog::tag(None, self.settings.tags.len())),
            Act::TagColor(i) => {
                if let Some(t) = self.settings.tags.get(i) {
                    self.dialog = Some(Dialog::color(ColorOf::Tag(t.name.clone()), &t.color));
                }
            }
            Act::TagDelete(i) => {
                let Some(name) = self.settings.tags.get(i).map(|t| t.name.clone()) else { return };
                let used = self.store.entries.iter().filter(|e| e.tag().is_some_and(|t| t.eq_ignore_ascii_case(&name))).count();
                if used == 0 {
                    self.delete_tag(&name);
                } else {
                    let items = if used == 1 { "1 item".into() } else { format!("{used} items") };
                    self.dialog = Some(Dialog::Confirm {
                        title: format!("Delete {name}?"),
                        text: format!("The tag comes off {items}. The items themselves stay."),
                        ok: "Delete",
                        what: Confirm::DeleteTag(name),
                    });
                }
            }
            Act::CheckUpdate => self.check_update(),
            Act::Download => {
                if let UpdateState::Available(r) = &self.pages.update {
                    open(&r.url);
                }
            }
            Act::Install => self.install_update(),
            Act::AutoUpdate => {
                self.settings.check_updates ^= true;
                self.save_settings();
            }
            Act::Releases => open(RELEASES),
            Act::DataFolder => open(&self.disk.root.display().to_string()),
            Act::Swatch(i) => {
                if let Some(Dialog::Tag { color, .. }) = self.dialog_of(w) {
                    *color = i;
                }
            }
            Act::Ok => self.dialog_ok(w),
            Act::Cancel => self.dialog_cancel(w),
            Act::Block | Act::Field | Act::ScrollBar | Act::HistorySize | Act::PickSv | Act::PickHue => {}
        }
        self.win(w).invalidate();
    }

    // ------------------------------------------------------------ keyboard

    /// Keys that arrive through the hook while the popup or a menu is open.
    fn hook_key(&mut self, vk: VIRTUAL_KEY) {
        if !self.levels.is_empty() {
            return self.menu_key(vk);
        }
        if !self.popup.shown {
            return;
        }
        self.hide_preview();
        if self.popup_dialog.is_some() {
            match vk {
                VK_ESCAPE => self.dialog_cancel(Which::Popup),
                VK_RETURN => self.dialog_ok(Which::Popup),
                VK_BACK => {
                    if let Some(t) = self.popup_dialog.as_mut().and_then(Dialog::field) {
                        t.backspace();
                    }
                    self.dialog_changed(Which::Popup);
                }
                _ => {}
            }
            return;
        }
        match vk {
            VK_ESCAPE => return self.hide_popup(),
            VK_RETURN => {
                if let Some(id) = self.hist.sel.clone() {
                    return self.paste(&id);
                }
            }
            VK_UP => self.hist.move_sel(&self.store, -1),
            VK_DOWN => self.hist.move_sel(&self.store, 1),
            VK_BACK => {
                self.hist.field.backspace();
                self.hist.select_first(&self.store);
            }
            _ => {}
        }
        self.popup.invalidate();
    }
    fn hook_char(&mut self, u: u16) {
        if !self.popup.shown {
            return;
        }
        self.hide_preview();
        if let Some(d) = &mut self.popup_dialog {
            if let Some(t) = d.field() {
                t.unit(u);
            }
            return self.dialog_changed(Which::Popup);
        }
        self.hist.field.unit(u);
        self.hist.select_first(&self.store);
        self.popup.invalidate();
    }

    fn settings_field(&mut self) -> Option<&mut TextField> {
        match &mut self.dialog {
            Some(d) => d.field(),
            None if self.pages.page == Page::Clipboard && self.pages.search_focus => Some(&mut self.pages.hist.field),
            None => None,
        }
    }
    fn field_changed(&mut self) {
        if self.dialog.is_some() {
            self.dialog_changed(Which::Settings);
        } else {
            self.pages.hist.select_first(&self.store);
        }
    }
    fn settings_char(&mut self, u: u16) {
        if self.pages.recording || u < 32 || u == 127 {
            return;
        }
        // Typing on the Clipboard page goes to its search box.
        if self.dialog.is_none() && self.pages.page == Page::Clipboard && self.pages.key_focus.is_none() {
            self.pages.search_focus = true;
        }
        if let Some(t) = self.settings_field() {
            t.unit(u);
            self.field_changed();
            self.window.invalidate();
        }
    }
    fn settings_key(&mut self, vk: VIRTUAL_KEY) {
        if self.pages.recording {
            return self.recorded(vk.0 as u32);
        }
        let held = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) < 0 };
        let (ctrl, shift) = (held(VK_CONTROL), held(VK_SHIFT));
        self.caret_on = true;
        self.window.invalidate();

        if vk == VK_TAB {
            return self.tab_key(shift);
        }
        if let Some(a) = self.pages.key_focus.clone() {
            match vk {
                VK_SPACE | VK_RETURN if a == Act::Field => {}
                VK_SPACE | VK_RETURN => return self.click(Which::Settings, a, false),
                VK_LEFT | VK_RIGHT if a == Act::HistorySize => {
                    let n = self.settings.max_history as i32 + if vk == VK_LEFT { -5 } else { 5 };
                    self.settings.max_history = (n.max(0) as usize).clamp(MIN_HISTORY, MAX_HISTORY);
                    self.store.set_max(self.settings.max_history);
                    self.save_settings();
                    return self.changed();
                }
                _ => {}
            }
        }
        match vk {
            VK_ESCAPE if self.dialog.is_some() => return self.dialog_cancel(Which::Settings),
            VK_RETURN if self.dialog.is_some() => return self.dialog_ok(Which::Settings),
            VK_UP | VK_DOWN if self.dialog.is_none() && self.pages.page == Page::Clipboard => {
                return self.pages.hist.move_sel(&self.store, if vk == VK_UP { -1 } else { 1 });
            }
            _ => {}
        }
        let owner = hub();
        let Some(t) = self.settings_field() else { return };
        let end = t.text.len();
        match vk {
            VK_LEFT => t.left(shift),
            VK_RIGHT => t.right(shift),
            VK_HOME => t.go(0, shift),
            VK_END => t.go(end, shift),
            VK_A if ctrl => t.select_all(),
            VK_BACK => t.backspace(),
            VK_DELETE => t.delete(),
            VK_C | VK_X if ctrl && !t.selected().is_empty() => {
                if clip::write_text(owner, t.selected()) && vk == VK_X {
                    t.insert("");
                }
            }
            VK_V if ctrl => {
                if let Some(clip::Content::Text(s)) = clip::read(owner) {
                    t.insert(s.trim());
                }
            }
            _ => return,
        }
        if matches!(vk, VK_BACK | VK_DELETE | VK_X | VK_V) {
            self.field_changed();
        }
    }
    fn tab_key(&mut self, back: bool) {
        let stops: Vec<Act> = match self.dialog {
            // The field keeps the keyboard in dialogs; Tab moves over the rest.
            Some(_) => self.window.hits.iter().rev().take_while(|h| h.act != Act::Block).map(|h| h.act.clone()).collect::<Vec<_>>().into_iter().rev().filter(|a| *a != Act::Field).collect(),
            None => self.pages.stops.iter().map(|s| s.1.clone()).collect(),
        };
        if stops.is_empty() {
            return;
        }
        let at = self.pages.key_focus.as_ref().and_then(|a| stops.iter().position(|s| s == a));
        let n = stops.len();
        // Scrolled pages only list what is on screen, so bring the rest in at the ends.
        if self.dialog.is_none() && self.pages.page != Page::Clipboard {
            if !back && at == Some(n - 1) {
                self.pages.scroll.by(200.0);
            } else if back && at == Some(0) {
                self.pages.scroll.by(-200.0);
            }
        }
        let to = match (at, back) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        self.pages.search_focus = stops[to] == Act::Field;
        self.pages.key_focus = Some(stops[to].clone());
    }

    // ------------------------------------------------------------ clipboard

    fn capture(&mut self) {
        if clip::is_own(hub()) {
            return;
        }
        match clip::read(hub()) {
            None if self.retries < 8 => {
                self.retries += 1;
                timer(T_CAPTURE, 60);
            }
            Some(clip::Content::Text(t)) => {
                self.store.add_text(t);
                self.changed();
            }
            Some(clip::Content::Images(v)) => {
                // Compressing a screenshot takes a moment; do it off the UI thread.
                std::thread::spawn(move || {
                    com_for_thread();
                    for s in &v {
                        if let Some(png) = img::to_png(s) {
                            post_box(WM_CAPTURED, png);
                        }
                    }
                });
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ messages

    pub fn handle(&mut self, hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) {
        if hwnd == hub() {
            return self.hub_message(msg, wp, lp);
        }
        let Some(w) = self.which(hwnd) else { return };
        let in_dialog = self.dialog.is_some();
        let k = self.win(w).scale.max(0.5);
        let at = || ((lp.0 as i16) as f32 / k, ((lp.0 >> 16) as i16) as f32 / k);
        match msg {
            WM_PAINT => self.paint(w),
            WM_SIZE => self.window.invalidate(),
            WM_MOUSEMOVE => {
                // Tests run on a hidden desktop, where Windows would say the mouse left at once.
                if self.win(w).mouse.is_none() && !cfg!(feature = "dev") {
                    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                    unsafe {
                        let _ = TrackMouseEvent(&mut t);
                    }
                }
                self.mouse_moved(w, Some(at()));
            }
            WM_MOUSELEAVE => self.mouse_moved(w, None),
            WM_LBUTTONDOWN => self.mouse_down(w, at(), false),
            WM_LBUTTONDBLCLK => self.mouse_down(w, at(), true),
            WM_LBUTTONUP | WM_RBUTTONUP if self.eating() => self.eat_click = None,
            WM_LBUTTONUP => self.mouse_up(w, at()),
            WM_RBUTTONUP => {
                self.mouse_moved(w, Some(at()));
                self.right_click(w);
            }
            WM_MOUSEWHEEL => {
                self.hide_preview();
                let d = -((wp.0 >> 16) as i16 as f32) / 120.0 * 84.0;
                let blocked = if w == Which::Popup { self.popup_dialog.is_some() } else { w == Which::Settings && self.dialog.is_some() };
                if let (false, Some(s)) = (blocked, self.scroll_of(w)) {
                    s.by(d);
                    if matches!(w, Which::Menu(_)) {
                        s.pos = s.target;
                        self.win(w).invalidate();
                    }
                }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN if w == Which::Settings => self.settings_key(VIRTUAL_KEY(wp.0 as u16)),
            WM_CHAR if w == Which::Settings => self.settings_char(wp.0 as u16),
            WM_KILLFOCUS if self.pages.recording => self.record(false),
            WM_CLOSE if w == Which::Settings => self.close_settings(),
            _ => {}
        }
        if in_dialog != self.dialog.is_some() {
            self.pages.key_focus = None; // it pointed at something in the other layer
        }
    }

    fn hub_message(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) {
        match msg {
            WM_CLIPBOARDUPDATE => {
                self.retries = 0;
                timer(T_CAPTURE, 180);
            }
            WM_HOTKEY | WM_WINV => self.toggle_popup(),
            WM_HOOK_KEY => self.hook_key(VIRTUAL_KEY(wp.0 as u16)),
            WM_HOOK_CHAR => self.hook_char(wp.0 as u16),
            WM_HOOK_CLICK => self.clicked_anywhere(wp.0 as u32 as i32, lp.0 as i32),
            WM_CAPTURED => {
                let (png, hash) = *unsafe { Box::from_raw(lp.0 as *mut (Vec<u8>, String)) };
                self.store.add_png(&png, hash);
                self.changed();
            }
            WM_PICTURE => {
                self.pics.loaded(*unsafe { Box::from_raw(lp.0 as *mut Loaded) });
                self.redraw();
                if self.preview_due && !self.preview.shown {
                    self.show_preview();
                }
            }
            WM_UPDATE => {
                let (quiet, r) = *unsafe { Box::from_raw(lp.0 as *mut (bool, std::result::Result<Option<Release>, String>)) };
                self.update_checked(quiet, r);
            }
            WM_PROGRESS => {
                self.pages.update = if wp.0 == INSTALLING { UpdateState::Installing } else { UpdateState::Downloading(wp.0) };
                self.window.invalidate();
            }
            WM_UPDATED => {
                // Still here, so it didn't go through. Offer it again and say why.
                let r = *unsafe { Box::from_raw(lp.0 as *mut std::result::Result<(), String>) };
                if let Some(release) = self.installing.take() {
                    self.pages.update = UpdateState::Available(release);
                }
                if let Err(e) = r {
                    self.pages.note = Some((Page::About, format!("Not updated. {e}")));
                }
                self.window.invalidate();
            }
            WM_SECOND_START => self.show_settings(Page::Shortcut),
            WM_TRAY => match lp.0 as u32 {
                WM_LBUTTONDBLCLK => self.show_popup(),
                NIN_BALLOONUSERCLICK => self.show_settings(Page::About),
                WM_RBUTTONUP => {
                    self.hide_popup();
                    let c = cursor();
                    let (_, k) = monitor_at(c);
                    self.boot = starts_on_boot();
                    let new = if let UpdateState::Available(r) = &self.pages.update { Some(r.version.clone()) } else { None };
                    self.open_menu(MenuFrom::Tray, menu::for_tray(self.boot, new.as_deref()), RECT { left: c.x, top: c.y, right: c.x, bottom: c.y }, k, 0.0);
                }
                _ => {}
            },
            WM_TIMER => self.tick(wp.0),
            WM_CLOSE | WM_ENDSESSION => self.later.push(Later::Quit),
            m if m == self.tray_msg => self.tray(NIM_ADD),
            _ => {}
        }
    }
    fn tick(&mut self, id: usize) {
        match id {
            T_FULLSCREEN => return self.set_paused(fullscreen_in_front()),
            T_BLINK => {
                self.caret_on ^= true;
                if self.settings_field().is_some() {
                    self.window.invalidate();
                }
                return;
            }
            _ => stop_timer(id),
        }
        match id {
            T_CAPTURE => self.capture(),
            T_PASTE => paste_into(self.before),
            T_PREVIEW => {
                self.preview_due = true;
                self.show_preview();
            }
            T_SUBMENU => self.submenu_due(),
            T_UPDATE => {
                timer(T_UPDATE, UPDATE_EVERY);
                if !self.updating() {
                    update::clean_up();
                }
                self.check_update_quietly();
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------- window procedure

type Message = (HWND, u32, WPARAM, LPARAM);
thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static QUEUE: RefCell<VecDeque<Message>> = const { RefCell::new(VecDeque::new()) };
}

pub fn install(app: App) {
    APP.with(|a| *a.borrow_mut() = Some(app));
    pump();
}
pub fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

/// Windows can call back in the middle of our own calls. Messages wait in a queue
/// so the app always finishes one before starting the next.
fn pump() {
    loop {
        let later = APP.with(|a| {
            let Ok(mut a) = a.try_borrow_mut() else { return vec![] };
            let Some(app) = a.as_mut() else { return vec![] };
            while let Some((h, m, w, l)) = QUEUE.with(|q| q.borrow_mut().pop_front()) {
                app.handle(h, m, w, l);
            }
            std::mem::take(&mut app.later)
        });
        if later.is_empty() {
            return;
        }
        later.into_iter().for_each(crate::run_later);
    }
}

unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEACTIVATE if GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE.0 != 0 => {
            return LRESULT(MA_NOACTIVATE as isize);
        }
        WM_SETCURSOR if l.0 as u16 as u32 == HTCLIENT => {
            let c = if IBEAM.load(Relaxed) { IDC_IBEAM } else { IDC_ARROW };
            SetCursor(LoadCursorW(None, c).ok());
            return LRESULT(1);
        }
        WM_GETMINMAXINFO if GetWindowLongPtrW(h, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0 => {
            let k = GetDpiForWindow(h).max(96) as f32 / 96.0;
            (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: px(SETTINGS_MIN.0, k), y: px(SETTINGS_MIN.1, k) };
            return LRESULT(0);
        }
        WM_DPICHANGED if GetWindowLongPtrW(h, GWL_STYLE) as u32 & WS_THICKFRAME.0 != 0 => {
            let r = *(l.0 as *const RECT);
            let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            return LRESULT(0);
        }
        WM_PAINT => {
            let mut p = PAINTSTRUCT::default();
            BeginPaint(h, &mut p);
            let _ = EndPaint(h, &p);
        }
        WM_ENDSESSION if w.0 == 0 => return LRESULT(0),
        _ => {}
    }
    QUEUE.with(|q| q.borrow_mut().push_back((h, m, w, l)));
    pump();
    match m {
        WM_PAINT | WM_CLOSE => LRESULT(0),
        // While recording a shortcut, Alt combinations must not open the window menu.
        WM_SYSKEYDOWN | WM_SYSKEYUP | WM_SYSCHAR if RECORDING.load(Relaxed) => LRESULT(0),
        _ => DefWindowProcW(h, m, w, l),
    }
}
