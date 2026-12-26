//! The searchable list of copied items. The popup and Settings both show this one.

use crate::gfx::*;
use crate::img::{self, Pixels};
use crate::model::*;
use crate::sys;
use crate::ui::*;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};

const PAD: f32 = 12.0;
const GAP: f32 = 4.0;
const LINES: usize = 3;
const THUMB: (f32, f32) = (300.0, 96.0);

pub struct History {
    pub filter: Filter,
    pub field: TextField,
    pub sel: Option<String>,
    pub scroll: Scroll,
    heights: HashMap<String, f32>,
    width: f32,
    tops: Vec<(String, f32, f32)>,
}

impl Default for History {
    fn default() -> Self {
        Self {
            filter: Filter::All,
            field: Default::default(),
            sel: None,
            scroll: Default::default(),
            heights: Default::default(),
            width: 0.0,
            tops: vec![],
        }
    }
}

impl History {
    /// Back to the top of the full list with the newest item selected.
    pub fn reset(&mut self, store: &Store) {
        *self = Self::default();
        self.select_first(store);
    }
    pub fn select_first(&mut self, store: &Store) {
        self.sel = store.visible(self.filter, &self.field.text).first().map(|&i| store.entries[i].id.clone());
        self.scroll.jump(0.0);
    }
    /// Keeps the selection valid after items came or went.
    pub fn revalidate(&mut self, store: &Store) {
        let v = store.visible(self.filter, &self.field.text);
        if !v.iter().any(|&i| Some(&store.entries[i].id) == self.sel.as_ref()) {
            // Fall to whatever now sits where the old selection was.
            let at = self.tops.iter().position(|t| Some(&t.0) == self.sel.as_ref()).unwrap_or(0);
            self.sel = v.get(at.min(v.len().saturating_sub(1))).map(|&i| store.entries[i].id.clone());
        }
    }
    pub fn move_sel(&mut self, store: &Store, by: isize) {
        let v = store.visible(self.filter, &self.field.text);
        if v.is_empty() {
            return;
        }
        let at = v.iter().position(|&i| Some(&store.entries[i].id) == self.sel.as_ref());
        let to = at.map_or(0, |a| (a as isize + by).clamp(0, v.len() as isize - 1) as usize);
        let id = store.entries[v[to]].id.clone();
        if let Some(t) = self.tops.iter().find(|t| t.0 == id) {
            self.scroll.reveal(t.1, t.2);
        }
        self.sel = Some(id);
    }

    pub fn draw(&mut self, f: &mut Frame, area: Rect, store: &Store, pics: &mut Pictures, focused: bool) {
        let mut y = area.y;
        f.field(rect(area.x, y, area.w, 34.0), &mut self.field, "Search", Some(icon::SEARCH), focused);
        y += 42.0;
        let tabs = [("All", Filter::All), ("Pinned", Filter::Pinned), ("Images", Filter::Images)];
        let active = tabs.iter().position(|t| t.1 == self.filter).unwrap();
        f.tabs(rect(area.x, y, area.w, 32.0), &tabs.map(|t| (t.0, Act::Filter(t.1))), active);
        y += 40.0;

        let view = rect(area.x, y, area.w, area.bottom() - y);
        let ids = store.visible(self.filter, &self.field.text);
        if ids.is_empty() {
            let msg = if !self.field.text.trim().is_empty() {
                "Nothing matches your search."
            } else {
                match self.filter {
                    Filter::All => "Copy some text or an image and it shows up here.",
                    Filter::Pinned => "Right-click an item and choose Pin to keep it here.",
                    Filter::Images => "Images you copy show up here.",
                }
            };
            f.centered(msg, Font::Body, rect(view.x, view.y, view.w, view.h.min(120.0)), f.p.dim);
            self.scroll.layout(view, 0.0);
            self.tops.clear();
            return;
        }

        if self.width != view.w {
            self.width = view.w;
            self.heights.clear();
        }
        self.tops.clear();
        let mut top = 0.0;
        for &i in &ids {
            let e = &store.entries[i];
            let h = *self.heights.entry(e.id.clone()).or_insert_with(|| {
                let body = if e.is_image() {
                    let (_, h) = img::fit(e.dims.0, e.dims.1, THUMB.0.min(view.w - 2.0 * PAD), THUMB.1);
                    h.max(16.0)
                } else {
                    f.g.para_lines(&e.preview_text(), Font::Body, view.w - 2.0 * PAD, LINES).h
                };
                (10.0 + body + 6.0 + 18.0 + 8.0).ceil()
            });
            self.tops.push((e.id.clone(), top, h));
            top += h + GAP;
        }
        self.scroll.layout(view, top - GAP);

        let now = sys::unix_now();
        let shift = view.y - self.scroll.pos;
        f.clipped(view, |f| {
            for (&i, (_, top, h)) in ids.iter().zip(&self.tops) {
                let r = rect(view.x, shift + top, view.w, *h);
                if r.bottom() > view.y && r.y < view.bottom() {
                    row(f, r, &store.entries[i], self.sel.as_ref() == Some(&store.entries[i].id), pics, now);
                }
            }
            f.scrollbar(view, &self.scroll);
        });
    }
}

fn row(f: &mut Frame, r: Rect, e: &Entry, selected: bool, pics: &mut Pictures, now: i64) {
    let p = f.p;
    let (whole, content) = (Act::Row(e.id.clone()), Act::RowBody(e.id.clone()));
    let hot = f.is_hot(&whole) || f.is_hot(&content);
    f.s.fill(r, if selected { p.sel } else if hot { p.hot } else { p.row });
    if selected {
        f.s.fill(rect(r.x, r.y, 2.0, r.h), p.accent);
    }
    f.hit(r, whole);

    let (x, y, w) = (r.x + PAD, r.y + 10.0, r.w - 2.0 * PAD);
    let detail = if e.is_image() {
        let (tw, th) = img::fit(e.dims.0, e.dims.1, THUMB.0.min(w), THUMB.1);
        let t = rect(x, y, tw, th);
        let k = f.s.scale;
        match pics.get(e.image_path.as_deref().unwrap_or(""), (THUMB.0.min(w) * k) as u32, (THUMB.1 * k) as u32) {
            Some(px) => {
                if let Some(b) = f.s.picture(px.w, px.h, &px.data) {
                    f.s.image(&b, t);
                }
            }
            None => f.s.fill(t, p.line),
        }
        f.hit(t, content);
        format!("{} × {}", e.dims.0, e.dims.1)
    } else {
        let t = f.g.para_lines(&e.preview_text(), Font::Body, w, LINES);
        f.s.text(&t, x, y, p.text);
        if is_cut(f.g, e, w) {
            f.hit(rect(x, y, t.w, t.h), content);
        }
        match e.text.as_deref().unwrap_or("").chars().count() {
            n if n > 100 => format!("{} characters", thousands(n)),
            _ => String::new(),
        }
    };

    let my = r.bottom() - 26.0;
    let mut mx = x;
    if let Some(tag) = e.tag() {
        let tw = f.tag_width(tag, w * 0.45);
        f.tag(mx, my, tw, tag, e.tag_color.as_deref().unwrap_or(DEFAULT_TAG_COLOR));
        mx += tw + 8.0;
    }
    let mut meta = sys::ago(&e.created_utc, now);
    if !detail.is_empty() {
        meta = if meta.is_empty() { detail } else { format!("{meta}  ·  {detail}") };
    }
    let end = r.right() - PAD;
    f.label(&meta, Font::Small, rect(mx, my, (end - 20.0 - mx).max(0.0), 18.0), p.dim);
    if e.is_pinned {
        // Outline and fill together make a solid thumbtack.
        for g in [icon::PIN, icon::PIN_FILL] {
            f.label(g, Font::Icon, rect(end - 14.0, my, 16.0, 18.0), p.icon);
        }
    }
}

/// Whether the list shows only part of the text, so a preview adds something.
fn is_cut(g: &Gfx, e: &Entry, w: f32) -> bool {
    let full = e.text.as_deref().unwrap_or("").trim();
    full.lines().count() > 1 || full.chars().count() > 400 || {
        let s = e.preview_text();
        g.para(&s, Font::Body, w).h > g.para_lines(&s, Font::Body, w, LINES).h + 1.0
    }
}

fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

// ---------------------------------------------------------------- pictures

type Key = (String, u32, u32);
enum Slot {
    Loading,
    Ready(Pixels, u64),
    Failed,
}

/// Small versions of images, decoded in the background and kept within a budget.
pub struct Pictures {
    map: HashMap<Key, Slot>,
    clock: u64,
    jobs: Option<Sender<Key>>,
    /// Load immediately instead of in the background (developer screenshots).
    pub wait: bool,
}
pub struct Loaded(Key, Option<Pixels>);

impl Pictures {
    const BUDGET: usize = 6 << 20;

    pub fn new() -> Self {
        Self { map: HashMap::new(), clock: 0, jobs: None, wait: false }
    }
    pub fn get(&mut self, path: &str, w: u32, h: u32) -> Option<&Pixels> {
        let key = (path.to_string(), w, h);
        self.clock += 1;
        if !self.map.contains_key(&key) {
            if self.wait {
                let px = img::thumbnail(path, w as f32, h as f32).ok();
                self.loaded(Loaded(key.clone(), px));
            } else {
                self.map.insert(key.clone(), Slot::Loading);
                let jobs = self.jobs.get_or_insert_with(worker);
                let _ = jobs.send(key.clone());
            }
        }
        match self.map.get_mut(&key) {
            Some(Slot::Ready(p, used)) => {
                *used = self.clock;
                Some(p)
            }
            _ => None,
        }
    }
    pub fn loaded(&mut self, l: Loaded) {
        self.map.insert(l.0, l.1.map_or(Slot::Failed, |p| Slot::Ready(p, self.clock)));
        loop {
            let ready = || self.map.iter().filter_map(|(k, s)| if let Slot::Ready(p, u) = s { Some((k, p.data.len(), *u)) } else { None });
            if ready().map(|r| r.1).sum::<usize>() <= Self::BUDGET || ready().count() < 2 {
                break;
            }
            let oldest = ready().min_by_key(|r| r.2).unwrap().0.clone();
            self.map.remove(&oldest);
        }
    }
    pub fn forget(&mut self, path: &str) {
        self.map.retain(|k, _| k.0 != path);
    }
}

fn worker() -> Sender<Key> {
    let (tx, rx) = channel::<Key>();
    let _ = std::thread::Builder::new().name("pictures".into()).stack_size(512 * 1024).spawn(move || {
        com_for_thread();
        for k in rx {
            let px = img::thumbnail(&k.0, k.1 as f32, k.2 as f32).ok();
            post_box(sys::WM_PICTURE, Loaded(k, px));
        }
    });
    tx
}

pub fn com_for_thread() {
    use windows::Win32::System::Com::*;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}
/// Hands a value to the UI thread, which takes it back out of the message.
pub fn post_box<T: Send>(msg: u32, v: T) {
    let p = Box::into_raw(Box::new(v));
    if !sys::post(msg, 0, p as isize) {
        drop(unsafe { Box::from_raw(p) });
    }
}
