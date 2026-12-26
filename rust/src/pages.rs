//! The Settings window's pages.

use crate::dialog::swatch;
use crate::gfx::*;
use crate::history::*;
use crate::model::*;
use crate::sys;
use crate::ui::*;
use crate::update::Release;

pub enum UpdateState {
    Idle,
    Checking,
    Current,
    Available(Release),
    Downloading(usize),
    Installing,
    Failed(String),
}

pub struct Pages {
    pub page: Page,
    pub hist: History,
    pub scroll: Scroll,
    pub search_focus: bool,
    pub recording: bool,
    /// Short feedback line, shown on the page it belongs to.
    pub note: Option<(Page, String)>,
    /// History size while the slider is being dragged.
    pub sizing: Option<usize>,
    pub slider: Rect,
    pub theme_box: Rect,
    pub update: UpdateState,
    /// Control reached with the Tab key.
    pub key_focus: Option<Act>,
    pub stops: Vec<(Rect, Act)>,
}
impl Default for Pages {
    fn default() -> Self {
        Self {
            page: Page::Shortcut,
            hist: History::default(),
            scroll: Scroll::default(),
            search_focus: false,
            recording: false,
            note: None,
            sizing: None,
            slider: Rect::default(),
            theme_box: Rect::default(),
            update: UpdateState::Idle,
            key_focus: None,
            stops: vec![],
        }
    }
}

const NAV: [(Page, &str, &str); 5] = [
    (Page::Shortcut, icon::KEYBOARD, "Shortcut"),
    (Page::Theme, icon::THEME, "Theme"),
    (Page::Clipboard, icon::HISTORY, "Clipboard"),
    (Page::Tags, icon::TAG, "Tags"),
    (Page::About, icon::INFO, "About"),
];

pub struct Data<'a> {
    pub settings: &'a Settings,
    pub store: &'a Store,
    pub pics: &'a mut Pictures,
    pub boot: bool,
    pub folder: String,
}

/// Runs down the page, remembering where the next thing goes.
struct Pen {
    x: f32,
    y: f32,
    w: f32,
}

impl Pages {
    pub fn go(&mut self, page: Page) {
        if self.page != page {
            self.page = page;
            self.scroll = Scroll::default();
            self.note = None;
            self.search_focus = false;
        }
        self.recording = false;
        self.key_focus = None;
    }
    pub fn say(&mut self, s: impl Into<String>) {
        self.note = Some((self.page, s.into()));
    }

    pub fn draw(&mut self, f: &mut Frame, d: &mut Data) {
        let p = f.p;
        let (w, h) = f.s.size();
        let wide = w >= 600.0;
        let side = if wide { 172.0 } else { 52.0 };
        f.s.fill(rect(0.0, 0.0, side, h), p.bg.mix(p.row, 0.6));
        f.s.fill(rect(side - 1.0, 0.0, 1.0, h), p.line);
        let mut y = 16.0;
        for (page, glyph, name) in NAV {
            let r = rect(0.0, y, side - 1.0, 40.0);
            let (on, hot) = (self.page == page, f.is_hot(&Act::Nav(page)));
            if on || hot {
                f.s.fill(r, if on { p.sel } else { p.hot });
            }
            if on {
                f.s.fill(rect(0.0, y, 3.0, 40.0), p.accent);
            }
            let c = if on || hot { p.text } else { p.dim };
            f.label(glyph, Font::Icon, rect(19.0, y, 20.0, 40.0), if on { p.icon } else { c });
            if wide {
                f.label(name, if on { Font::Strong } else { Font::Body }, rect(46.0, y, side - 54.0, 40.0), c);
            }
            f.hit(r, Act::Nav(page));
            y += 42.0;
        }

        let body = rect(side, 0.0, w - side, h);
        if self.page == Page::Clipboard {
            self.clipboard(f, d, body.inset(24.0, 20.0));
        } else {
            let mut end = 0.0;
            f.clipped(body, |f| {
                let mut pen = Pen { x: body.x + 24.0, y: 20.0 - self.scroll.pos, w: body.w - 48.0 };
                match self.page {
                    Page::Shortcut => self.shortcut(f, d, &mut pen),
                    Page::Theme => self.theme(f, d, &mut pen),
                    Page::Tags => self.tags(f, d, &mut pen),
                    _ => self.about(f, d, &mut pen),
                }
                end = pen.y + self.scroll.pos + 20.0;
                self.scroll.layout(body, end);
                f.scrollbar(body, &self.scroll);
            });
        }
        self.stops = f
            .hits
            .iter()
            .filter(|h| !matches!(h.act, Act::Block | Act::Row(_) | Act::RowBody(_) | Act::ScrollBar | Act::ClearField))
            .map(|h| (h.r, h.act.clone()))
            .collect();
    }

    fn title(&self, f: &Frame, pen: &mut Pen, title: &str, about: &str) {
        f.label(title, Font::Title, rect(pen.x, pen.y, pen.w, 28.0), f.p.text);
        pen.y += 34.0;
        if !about.is_empty() {
            pen.y += f.para(about, Font::Body, pen.x, pen.y, pen.w, f.p.dim);
        }
        pen.y += 16.0;
    }
    fn note(&self, f: &Frame, pen: &mut Pen) {
        if let Some((page, s)) = &self.note {
            if *page == self.page {
                pen.y += 8.0;
                pen.y += f.para(s, Font::Body, pen.x, pen.y, pen.w, f.p.text) + 4.0;
            }
        }
    }
    /// A card with a name, an explanation and room for a control on the right.
    fn card(&self, f: &Frame, pen: &mut Pen, name: &str, about: &str, control: f32, dim: bool) -> Rect {
        let p = f.p;
        let tw = pen.w - control - 44.0;
        let t = f.g.para(about, Font::Small, tw);
        let h = (12.0 + 18.0 + 3.0 + t.h + 12.0).max(56.0).ceil();
        let r = rect(pen.x, pen.y, pen.w, h);
        f.s.fill(r, p.row);
        f.label(name, Font::Body, rect(r.x + 14.0, r.y + 11.0, tw, 18.0), if dim { p.dim } else { p.text });
        f.s.text(&t, r.x + 14.0, r.y + 32.0, p.dim);
        pen.y += h + 6.0;
        rect(r.right() - 14.0 - control, r.y, control, h)
    }
    fn switch(&self, f: &mut Frame, pen: &mut Pen, name: &str, about: &str, on: bool, act: Act) {
        let c = self.card(f, pen, name, about, 38.0, false);
        f.toggle(c, on, act);
    }

    fn shortcut(&mut self, f: &mut Frame, d: &mut Data, pen: &mut Pen) {
        let s = d.settings;
        self.title(f, pen, "Shortcut", "How you open the clipboard and paste from it.");
        self.switch(f, pen, "Use Win + V", "Opens ClipGrade instead of the Windows clipboard. Replaces the shortcut below while it's on.", s.hotkey.use_win_v, Act::WinV);

        let winv = s.hotkey.use_win_v;
        let name = if self.recording {
            "Press keys…".into()
        } else if winv {
            "Win + V (active)".into()
        } else {
            sys::hotkey_name(s.hotkey.modifiers, s.hotkey.key)
        };
        let bw = f.button_width(&name).clamp(110.0, 190.0);
        let c = self.card(f, pen, "Custom shortcut", "Click the shortcut, then press the new keys. Esc cancels.", bw + 74.0, winv);
        let by = c.y + (c.h - 32.0) / 2.0;
        let kind = if self.recording { Kind::Primary } else { Kind::Normal };
        f.button(rect(c.x, by, bw, 32.0), &name, kind, !winv, Act::Record);
        f.button(rect(c.x + bw + 8.0, by, 66.0, 32.0), "Clear", Kind::Normal, !winv && s.hotkey.key != 0, Act::ClearHotkey);

        self.switch(f, pen, "Double-click to paste", "When off, one click on an item pastes it.", s.paste_on_double_click, Act::DoubleClick);
        self.switch(f, pen, "Pause in fullscreen apps", "Turns the shortcut off while a game or fullscreen video is in front.", s.pause_in_fullscreen, Act::PauseFullscreen);
        self.switch(f, pen, "Start on boot", "Starts ClipGrade in the tray when you sign in to Windows.", d.boot, Act::Boot);
        self.note(f, pen);
        pen.y += 8.0;
        let admin = "If a program running as administrator is in front, Windows blocks ClipGrade from seeing the shortcut or pasting. Run ClipGrade as administrator to use it there.";
        pen.y += f.para(admin, Font::Small, pen.x, pen.y, pen.w, f.p.dim);
    }

    fn theme(&mut self, f: &mut Frame, d: &mut Data, pen: &mut Pen) {
        let (s, p) = (d.settings, f.p);
        let custom = !Settings::is_builtin(&s.selected_theme);
        self.title(f, pen, "Theme", "Colors for the popup, menus and this window.");

        self.theme_box = rect(pen.x, pen.y, pen.w.min(280.0), 34.0);
        let r = self.theme_box;
        f.s.fill(r, if f.is_hot(&Act::ThemeList) { p.sel } else { p.field });
        f.s.frame(r, p.line);
        f.s.fill(rect(r.x + 12.0, r.y + 12.0, 10.0, 10.0), p.accent);
        f.label(&s.selected_theme, Font::Body, rect(r.x + 32.0, r.y, r.w - 62.0, r.h), p.text);
        f.label(icon::DOWN, Font::IconSmall, rect(r.right() - 24.0, r.y, 14.0, r.h), p.dim);
        f.hit(r, Act::ThemeList);
        pen.y += 42.0;

        let mut x = pen.x;
        for (name, kind, on, act) in [
            ("New theme", Kind::Normal, true, Act::ThemeNew),
            ("Import…", Kind::Normal, true, Act::ThemeImport),
            ("Export…", Kind::Normal, true, Act::ThemeExport),
            ("Delete", Kind::Danger, custom, Act::ThemeDelete),
        ] {
            let w = f.button_width(name);
            if x > pen.x && x + w > pen.x + pen.w {
                (x, pen.y) = (pen.x, pen.y + 38.0);
            }
            f.button(rect(x, pen.y, w, 32.0), name, kind, on, act);
            x += w + 6.0;
        }
        pen.y += 46.0;
        let hint = if custom { "Click a color to change it. Changes save when you press Use color." } else { "Dark and Light can't be changed. Create a new theme to pick your own colors." };
        pen.y += f.para(hint, Font::Small, pen.x, pen.y, pen.w, p.dim) + 10.0;

        let colors = s.theme();
        let cols = if pen.w >= 440.0 { 2 } else { 1 };
        let cw = (pen.w - 6.0 * (cols - 1) as f32) / cols as f32;
        for i in 0..8 {
            let r = rect(pen.x + (i % cols) as f32 * (cw + 6.0), pen.y + (i / cols) as f32 * 50.0, cw, 44.0);
            let act = Act::ThemeColor(i);
            let hot = custom && f.is_hot(&act);
            f.s.fill(r, if hot { p.sel } else { p.row });
            let sw = rect(r.x + 12.0, r.y + 11.0, 22.0, 22.0);
            f.s.fill(sw, Color::parse(colors.slot(i)).unwrap_or(p.bg));
            f.s.frame(sw, p.dim);
            let hex = colors.slot(i);
            let hw = f.g.width(hex, Font::Small);
            f.label(ThemeColors::LABELS[i], Font::Body, rect(r.x + 46.0, r.y, r.w - hw - 66.0, r.h), if custom { p.text } else { p.dim });
            f.label(hex, Font::Small, rect(r.right() - 12.0 - hw, r.y, hw + 2.0, r.h), p.dim);
            f.hit(r, if custom { act } else { Act::Block });
        }
        pen.y += (8usize.div_ceil(cols)) as f32 * 50.0;
        self.note(f, pen);
    }

    fn clipboard(&mut self, f: &mut Frame, d: &mut Data, area: Rect) {
        let p = f.p;
        let mut pen = Pen { x: area.x, y: area.y, w: area.w };
        let about = match &self.note {
            Some((Page::Clipboard, s)) => s.clone(),
            _ => "Double-click an item to copy it. Right-click for more.".into(),
        };
        self.title(f, &mut pen, "Clipboard", &about);

        let max = self.sizing.unwrap_or(d.settings.max_history);
        let unpinned = d.store.entries.iter().filter(|e| !e.is_pinned).count();
        let about = match self.sizing {
            Some(n) if unpinned > n => format!("Letting go removes the {} oldest items.", unpinned - n),
            _ => "Pinned items don't count and are kept until you delete them.".into(),
        };
        let c = self.card(f, &mut pen, &format!("Keep the last {max} items"), &about, (area.w * 0.36).min(220.0), false);
        self.slider = rect(c.x + 7.0, c.y, c.w - 14.0, c.h);
        let (sl, cy) = (self.slider, c.y + c.h / 2.0);
        let t = (max - MIN_HISTORY) as f32 / (MAX_HISTORY - MIN_HISTORY) as f32;
        f.s.fill(rect(sl.x, cy - 2.0, sl.w, 4.0), p.line);
        f.s.fill(rect(sl.x, cy - 2.0, sl.w * t, 4.0), p.accent);
        let hot = f.is_hot(&Act::HistorySize) || self.sizing.is_some();
        f.s.fill(rect(sl.x + sl.w * t - 5.0, cy - 9.0, 10.0, 18.0), if hot { p.text } else { p.accent });
        f.hit(c, Act::HistorySize);
        pen.y += 6.0;
        self.hist.draw(f, rect(area.x, pen.y, area.w, area.bottom() - pen.y), d.store, d.pics, self.search_focus);
    }
    pub fn slider_value(&self, x: f32) -> usize {
        let t = ((x - self.slider.x) / self.slider.w.max(1.0)).clamp(0.0, 1.0);
        MIN_HISTORY + (t * ((MAX_HISTORY - MIN_HISTORY) / 5) as f32).round() as usize * 5
    }

    fn tags(&mut self, f: &mut Frame, d: &mut Data, pen: &mut Pen) {
        let p = f.p;
        self.title(f, pen, "Tags", "Labels for items you want to find again. Right-click an item to tag it; search finds tags too.");
        let w = f.button_width("New tag");
        f.button(rect(pen.x, pen.y, w, 32.0), "New tag", Kind::Primary, true, Act::TagNew);
        pen.y += 44.0;
        if d.settings.tags.is_empty() {
            pen.y += f.para("No tags yet.", Font::Body, pen.x, pen.y, pen.w, p.dim);
        }
        for (i, t) in d.settings.tags.iter().enumerate() {
            let r = rect(pen.x, pen.y, pen.w, 48.0);
            f.s.fill(r, p.row);
            swatch(f, rect(r.x + 14.0, r.y + 14.0, 20.0, 20.0), Color::parse(&t.color).unwrap_or(p.accent), false, Act::TagColor(i));
            let used = d.store.entries.iter().filter(|e| e.tag().is_some_and(|n| n.eq_ignore_ascii_case(&t.name))).count();
            let dw = f.button_width("Delete");
            let count = match used {
                0 => "Not used".to_string(),
                1 => "1 item".into(),
                n => format!("{n} items"),
            };
            let cw = f.g.width(&count, Font::Small) + 2.0;
            f.label(&t.name, Font::Body, rect(r.x + 48.0, r.y, r.w - dw - cw - 88.0, r.h), p.text);
            f.label(&count, Font::Small, rect(r.right() - dw - 26.0 - cw, r.y, cw, r.h), p.dim);
            f.button(rect(r.right() - dw - 10.0, r.y + 9.0, dw, 30.0), "Delete", Kind::Danger, true, Act::TagDelete(i));
            pen.y += 54.0;
        }
        self.note(f, pen);
    }

    fn about(&mut self, f: &mut Frame, d: &mut Data, pen: &mut Pen) {
        self.title(f, pen, "About", "");
        let (text, button, act, on) = match &self.update {
            UpdateState::Idle => ("Checks GitHub for a newer release.".to_string(), "Check for updates", Act::CheckUpdate, true),
            UpdateState::Checking => ("Checking GitHub…".into(), "Check for updates", Act::CheckUpdate, false),
            UpdateState::Current => ("You're up to date.".into(), "Check again", Act::CheckUpdate, true),
            UpdateState::Available(r) if r.sha256.is_some() => (format!("Version {} is ready. ClipGrade closes for a moment and opens again.", r.version), "Update now", Act::Install, true),
            UpdateState::Available(r) => (format!("Version {} is available. The download opens in your browser.", r.version), "Download", Act::Download, true),
            UpdateState::Downloading(p) => (format!("Downloading… {p}%"), "Update now", Act::Install, false),
            UpdateState::Installing => ("Windows asks for permission before it installs. Choose Yes.".into(), "Update now", Act::Install, false),
            UpdateState::Failed(e) => (e.clone(), "Try again", Act::CheckUpdate, true),
        };
        let w = f.button_width(button);
        let c = self.card(f, pen, &format!("ClipGrade {}", sys::VERSION), &text, w, false);
        let kind = if matches!(act, Act::Download | Act::Install) { Kind::Primary } else { Kind::Normal };
        f.button(rect(c.x, c.y + (c.h - 32.0) / 2.0, w, 32.0), button, kind, on, act);

        self.switch(f, pen, "Look for updates daily", "Asks GitHub once a day and tells you when there is a new version. Nothing installs until you say so.", d.settings.check_updates, Act::AutoUpdate);

        let w = f.button_width("Open releases");
        let c = self.card(f, pen, "All versions", "Every release and what changed, on GitHub.", w, false);
        f.button(rect(c.x, c.y + (c.h - 32.0) / 2.0, w, 32.0), "Open releases", Kind::Normal, true, Act::Releases);

        let w = f.button_width("Open folder");
        let c = self.card(f, pen, "Your data", &format!("Everything stays on this computer, in {}", d.folder), w, false);
        f.button(rect(c.x, c.y + (c.h - 32.0) / 2.0, w, 32.0), "Open folder", Kind::Normal, true, Act::DataFolder);
        self.note(f, pen);
    }
}
