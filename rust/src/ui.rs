//! The shared look: colours, controls, scrolling and text fields.
//! Every window draws with these, which is what keeps them consistent.

use crate::gfx::*;
use crate::model::*;

pub const DANGER: Color = Color { r: 0.839, g: 0.271, b: 0.271, a: 1.0 };
pub const DANGER_HOT: Color = Color { r: 0.722, g: 0.227, b: 0.227, a: 1.0 };

/// Segoe MDL2 Assets glyphs.
pub mod icon {
    pub const SEARCH: &str = "\u{E721}";
    pub const CLOSE: &str = "\u{E711}";
    pub const PASTE: &str = "\u{E77F}";
    pub const COPY: &str = "\u{E8C8}";
    pub const PIN: &str = "\u{E840}";
    pub const UNPIN: &str = "\u{E77A}";
    pub const PIN_FILL: &str = "\u{E842}";
    pub const TAG: &str = "\u{E8EC}";
    pub const DELETE: &str = "\u{E74D}";
    pub const RIGHT: &str = "\u{E76C}";
    pub const DOWN: &str = "\u{E70D}";
    pub const CHECK: &str = "\u{E73E}";
    pub const ADD: &str = "\u{E710}";
    pub const KEYBOARD: &str = "\u{E765}";
    pub const THEME: &str = "\u{E790}";
    pub const HISTORY: &str = "\u{E81C}";
    pub const INFO: &str = "\u{E946}";
    pub const GEAR: &str = "\u{E713}";
    pub const SYNC: &str = "\u{E895}";
    pub const DOWNLOAD: &str = "\u{E896}";
    pub const EXIT: &str = "\u{E7E8}";
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color,
    pub row: Color,
    pub hot: Color,
    pub sel: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub text: Color,
    pub dim: Color,
    pub icon: Color,
    pub field: Color,
    pub line: Color,
}
impl Palette {
    pub fn new(t: &ThemeColors) -> Self {
        let d = ThemeColors::dark();
        let c = |i: usize| Color::parse(t.slot(i)).or(Color::parse(d.slot(i))).unwrap_or(Color::BLACK);
        let (bg, row, sel, accent, text) = (c(0), c(1), c(2), c(3), c(4));
        Self {
            bg,
            row,
            hot: row.mix(sel, 0.55),
            sel,
            accent,
            on_accent: accent.ink(),
            text,
            dim: c(5),
            icon: c(6),
            field: c(7),
            line: bg.mix(text, 0.13),
        }
    }
    pub fn is_dark(&self) -> bool {
        self.bg.contrast(Color::WHITE) > self.bg.contrast(Color::BLACK)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Shortcut,
    Theme,
    Clipboard,
    Tags,
    About,
}

/// Something in a window the mouse can act on.
#[derive(Clone, PartialEq, Debug)]
pub enum Act {
    /// Swallows clicks (the backdrop behind a dialog, or a disabled control).
    Block,
    // history list
    Filter(Filter),
    Field,
    ClearField,
    Row(String),
    RowBody(String),
    ScrollBar,
    // menus
    Item(usize, usize),
    // settings
    Nav(Page),
    WinV,
    Record,
    ClearHotkey,
    DoubleClick,
    PauseFullscreen,
    Boot,
    HistorySize,
    ThemeList,
    ThemeNew,
    ThemeDelete,
    ThemeImport,
    ThemeExport,
    ThemeColor(usize),
    TagNew,
    TagColor(usize),
    TagDelete(usize),
    CheckUpdate,
    AutoUpdate,
    Install,
    Download,
    Releases,
    DataFolder,
    // dialogs
    Swatch(usize),
    PickSv,
    PickHue,
    Ok,
    Cancel,
}
impl Act {
    /// These follow the mouse while the button is held.
    pub fn drags(&self) -> bool {
        matches!(self, Act::HistorySize | Act::PickSv | Act::PickHue | Act::ScrollBar | Act::Field)
    }
}

pub struct Hit {
    pub r: Rect,
    pub act: Act,
}
pub fn hit_at(hits: &[Hit], p: Option<(f32, f32)>) -> Option<Act> {
    let p = p?;
    hits.iter().rev().find(|h| h.r.has(p)).map(|h| h.act.clone())
}

/// One drawing pass over a window.
pub struct Frame<'a> {
    pub g: &'a Gfx,
    pub s: &'a Surface,
    pub p: Palette,
    pub hot: Option<Act>,
    pub pressed: Option<Act>,
    pub hits: Vec<Hit>,
    pub clip: Rect,
    /// Whether the caret should be drawn right now.
    pub caret: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Normal,
    Primary,
    Danger,
}

impl<'a> Frame<'a> {
    pub fn new(g: &'a Gfx, s: &'a Surface, p: Palette, hot: Option<Act>, pressed: Option<Act>, caret: bool) -> Self {
        let (w, h) = s.size();
        Self { g, s, p, hot, pressed, hits: vec![], clip: rect(0.0, 0.0, w, h), caret }
    }
    pub fn is_hot(&self, a: &Act) -> bool {
        self.hot.as_ref() == Some(a)
    }
    pub fn hit(&mut self, r: Rect, act: Act) {
        let r = r.intersect(self.clip);
        if r.w > 0.0 && r.h > 0.0 {
            self.hits.push(Hit { r, act });
        }
    }
    pub fn clipped(&mut self, r: Rect, f: impl FnOnce(&mut Self)) {
        let old = self.clip;
        self.clip = old.intersect(r);
        self.s.push_clip(self.clip);
        f(self);
        self.s.pop_clip();
        self.clip = old;
    }
    /// One line, vertically centred in `r`. Returns its width.
    pub fn label(&self, s: &str, f: Font, r: Rect, c: Color) -> f32 {
        let t = self.g.line(s, f, r.w);
        self.s.text(&t, r.x, r.y + (r.h - t.h) / 2.0, c);
        t.w.min(r.w)
    }
    pub fn centered(&self, s: &str, f: Font, r: Rect, c: Color) {
        let t = self.g.line(s, f, r.w);
        self.s.text(&t, r.x + (r.w - t.w).max(0.0) / 2.0, r.y + (r.h - t.h) / 2.0, c);
    }
    /// Wrapped text; returns the height used.
    pub fn para(&self, s: &str, f: Font, x: f32, y: f32, w: f32, c: Color) -> f32 {
        let t = self.g.para(s, f, w);
        self.s.text(&t, x, y, c);
        t.h
    }
    pub fn button_width(&self, s: &str) -> f32 {
        (self.g.width(s, Font::Body) + 28.0).ceil()
    }
    pub fn button(&mut self, r: Rect, s: &str, kind: Kind, enabled: bool, act: Act) {
        let hot = enabled && self.is_hot(&act);
        let down = hot && self.pressed.as_ref() == Some(&act);
        let p = self.p;
        let (mut bg, mut ink) = match kind {
            Kind::Normal => (if hot { p.sel } else { p.row }, p.text),
            Kind::Primary => (if hot { p.accent.mix(p.on_accent, 0.12) } else { p.accent }, p.on_accent),
            Kind::Danger => (if hot { DANGER_HOT } else { DANGER }, Color::WHITE),
        };
        if down {
            bg = bg.mix(p.bg, 0.2);
        }
        if !enabled {
            bg = p.bg.mix(p.row, 0.5);
            ink = bg.mix(p.dim, 0.6);
        }
        self.s.fill(r, bg);
        if kind == Kind::Normal || !enabled {
            self.s.frame(r, p.line);
        }
        self.centered(s, Font::Body, r, ink);
        self.hit(r, if enabled { act } else { Act::Block });
    }
    pub fn toggle(&mut self, r: Rect, on: bool, act: Act) {
        let p = self.p;
        let hot = self.is_hot(&act);
        let t = rect(r.right() - 38.0, r.y + (r.h - 20.0) / 2.0, 38.0, 20.0);
        if on {
            self.s.fill(t, if hot { p.accent.mix(p.on_accent, 0.12) } else { p.accent });
            self.s.fill(rect(t.right() - 17.0, t.y + 3.0, 14.0, 14.0), p.on_accent);
        } else {
            self.s.fill(t, p.bg);
            self.s.frame(t, if hot { p.text } else { p.dim });
            self.s.fill(rect(t.x + 4.0, t.y + 4.0, 12.0, 12.0), if hot { p.text } else { p.dim });
        }
        self.hit(r, act);
    }
    /// Underlined tabs, used in the popup and in Settings.
    pub fn tabs(&mut self, r: Rect, items: &[(&str, Act)], active: usize) {
        self.s.fill(rect(r.x, r.bottom() - 1.0, r.w, 1.0), self.p.line);
        let mut x = r.x;
        for (i, (name, act)) in items.iter().enumerate() {
            let on = i == active;
            let font = if on { Font::Strong } else { Font::Body };
            let w = self.g.width(name, Font::Strong) + 24.0;
            let c = if on || self.is_hot(act) { self.p.text } else { self.p.dim };
            let cell = rect(x, r.y, w, r.h);
            self.centered(name, font, cell, c);
            if on {
                self.s.fill(rect(x, r.bottom() - 2.0, w, 2.0), self.p.accent);
            }
            self.hit(cell, act.clone());
            x += w;
        }
    }
    pub fn tag_width(&self, name: &str, max: f32) -> f32 {
        (self.g.width(name, Font::SmallStrong) + 14.0).min(max).ceil()
    }
    pub fn tag(&self, x: f32, y: f32, w: f32, name: &str, color: &str) {
        let c = Color::parse(color).unwrap_or(self.p.accent);
        let r = rect(x, y, w, 18.0);
        self.s.fill(r, c);
        self.centered(name, Font::SmallStrong, r.inset(7.0, 0.0), c.ink());
    }
    /// A text box. `icon` puts a glyph on the left.
    pub fn field(&mut self, r: Rect, t: &mut TextField, hint: &str, icon: Option<&str>, focused: bool) {
        let p = self.p;
        self.s.fill(r, p.field);
        self.s.frame(r, if focused { p.accent } else { p.line });
        let mut inner = r.inset(10.0, 0.0);
        if let Some(i) = icon {
            self.label(i, Font::Icon, rect(r.x + 10.0, r.y, 18.0, r.h), p.dim);
            inner = rect(r.x + 34.0, r.y, r.w - 44.0, r.h);
        }
        let clear = icon.is_some() && !t.text.is_empty();
        if clear {
            inner.w -= 24.0;
        }
        t.area = inner;
        self.hit(r, Act::Field);
        self.clipped(inner.inset(-1.0, 0.0), |f| {
            let l = f.g.line(&t.text, Font::Body, 1.0e4);
            let cx = l.x_of(t.utf16(t.caret));
            t.scroll = t.scroll.min(cx).max(cx - inner.w + 2.0).max(0.0);
            let (x, y) = (inner.x - t.scroll, r.y + (r.h - 18.0) / 2.0);
            if t.text.is_empty() {
                f.label(hint, Font::Body, inner, p.dim);
            }
            if t.anchor != t.caret && focused {
                let (a, b) = (l.x_of(t.utf16(t.anchor.min(t.caret))), l.x_of(t.utf16(t.anchor.max(t.caret))));
                f.s.fill(rect(x + a, y, b - a, 18.0), p.accent.alpha(0.45));
            }
            f.s.text(&l, x, r.y + (r.h - l.h) / 2.0, p.text);
            if focused && f.caret {
                f.s.fill(rect(x + cx, y, 1.0, 18.0), p.text);
            }
        });
        if clear {
            let b = rect(r.right() - 32.0, r.y, 32.0, r.h);
            let c = if self.is_hot(&Act::ClearField) { p.text } else { p.dim };
            self.centered(icon::CLOSE, Font::IconSmall, b, c);
            self.hit(b, Act::ClearField);
        }
    }
    /// Thin scrollbar on the right edge of `view`.
    pub fn scrollbar(&mut self, view: Rect, s: &Scroll) {
        if s.content <= view.h + 1.0 {
            return;
        }
        let h = (view.h * view.h / s.content).max(28.0);
        let y = view.y + (view.h - h) * (s.pos / (s.content - view.h)).clamp(0.0, 1.0);
        let hot = self.is_hot(&Act::ScrollBar) || self.pressed == Some(Act::ScrollBar);
        let w = if hot { 6.0 } else { 4.0 };
        let c = self.p.bg.mix(self.p.dim, if hot { 0.9 } else { 0.5 });
        self.s.fill(rect(view.right() - w - 2.0, y, w, h), c);
        self.hit(rect(view.right() - 10.0, view.y, 10.0, view.h), Act::ScrollBar);
    }
}

// ---------------------------------------------------------------- scrolling

#[derive(Default, Clone, Debug)]
pub struct Scroll {
    pub pos: f32,
    pub target: f32,
    pub content: f32,
    pub view: Rect,
}
impl Scroll {
    fn max(&self) -> f32 {
        (self.content - self.view.h).max(0.0)
    }
    /// Call while drawing, once the sizes are known.
    pub fn layout(&mut self, view: Rect, content: f32) {
        self.view = view;
        self.content = content;
        self.target = self.target.clamp(0.0, self.max());
        self.pos = self.pos.clamp(0.0, self.max());
    }
    pub fn by(&mut self, d: f32) {
        self.target = (self.target + d).clamp(0.0, self.max());
    }
    pub fn jump(&mut self, to: f32) {
        self.target = to.clamp(0.0, self.max());
        self.pos = self.target;
    }
    /// Moves so that `top..top+h` (in content space) can be seen.
    pub fn reveal(&mut self, top: f32, h: f32) {
        let t = self.target.min(top).max(top + h - self.view.h);
        self.target = t.clamp(0.0, self.max());
    }
    /// Dragging the bar: centre the thumb on `y`.
    pub fn drag(&mut self, y: f32) {
        let h = (self.view.h * self.view.h / self.content.max(1.0)).max(28.0);
        self.jump((y - self.view.y - h / 2.0) / (self.view.h - h).max(1.0) * self.max());
    }
    pub fn moving(&self) -> bool {
        self.pos != self.target
    }
    pub fn step(&mut self, dt: f32) {
        self.pos += (self.target - self.pos) * (1.0 - (-dt * 18.0).exp());
        if (self.target - self.pos).abs() < 0.3 {
            self.pos = self.target;
        }
    }
}

// ---------------------------------------------------------------- text field

/// Editable single line. Positions are byte offsets on character boundaries.
#[derive(Default, Clone, Debug)]
pub struct TextField {
    pub text: String,
    pub caret: usize,
    pub anchor: usize,
    pub scroll: f32,
    pub area: Rect,
    high: Option<u16>,
}
impl TextField {
    pub fn with(s: &str) -> Self {
        Self { text: s.into(), caret: s.len(), anchor: 0, ..Default::default() }
    }
    pub fn set(&mut self, s: &str) {
        *self = Self { area: self.area, ..Self::with(s) };
        self.anchor = self.caret;
    }
    fn utf16(&self, at: usize) -> u32 {
        self.text[..at].encode_utf16().count() as u32
    }
    fn selection(&self) -> std::ops::Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }
    pub fn selected(&self) -> &str {
        &self.text[self.selection()]
    }
    pub fn insert(&mut self, s: &str) {
        let r = self.selection();
        let clean: String = s.chars().filter(|c| !c.is_control()).collect();
        self.caret = r.start + clean.len();
        self.text.replace_range(r, &clean);
        self.anchor = self.caret;
    }
    /// One UTF-16 unit from a WM_CHAR; emoji arrive as two.
    pub fn unit(&mut self, u: u16) {
        let s = match (self.high.take(), u) {
            (_, 0xD800..=0xDBFF) => return self.high = Some(u),
            (Some(h), 0xDC00..=0xDFFF) => String::from_utf16_lossy(&[h, u]),
            (_, u) => String::from_utf16_lossy(&[u]),
        };
        self.insert(&s);
    }
    fn prev(&self) -> usize {
        self.text[..self.caret].char_indices().next_back().map_or(0, |c| c.0)
    }
    fn next(&self) -> usize {
        self.text[self.caret..].chars().next().map_or(self.caret, |c| self.caret + c.len_utf8())
    }
    pub fn backspace(&mut self) {
        if self.selection().is_empty() {
            self.anchor = self.prev();
        }
        self.insert("");
    }
    pub fn delete(&mut self) {
        if self.selection().is_empty() {
            self.anchor = self.next();
        }
        self.insert("");
    }
    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.text.len();
    }
    pub fn go(&mut self, to: usize, extend: bool) {
        self.caret = to;
        if !extend {
            self.anchor = to;
        }
    }
    pub fn left(&mut self, extend: bool) {
        let to = if !extend && !self.selection().is_empty() { self.selection().start } else { self.prev() };
        self.go(to, extend);
    }
    pub fn right(&mut self, extend: bool) {
        let to = if !extend && !self.selection().is_empty() { self.selection().end } else { self.next() };
        self.go(to, extend);
    }
    /// Puts the caret under the mouse.
    pub fn click(&mut self, g: &Gfx, x: f32, extend: bool) {
        let n = g.line(&self.text, Font::Body, 1.0e4).pos_at(x - self.area.x + self.scroll);
        let mut seen = 0;
        let to = self.text.char_indices().find(|(_, c)| { let hit = seen >= n; seen += c.len_utf16() as u32; hit }).map_or(self.text.len(), |c| c.0);
        self.go(to, extend);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_text() {
        let mut t = TextField::with("My theme");
        assert_eq!(t.selected(), "My theme");
        t.insert("é👋x");
        assert_eq!(t.text, "é👋x");
        t.left(false);
        t.backspace();
        assert_eq!(t.text, "éx");
        t.backspace();
        t.backspace();
        assert_eq!((t.text.as_str(), t.caret), ("x", 0));
        t.delete();
        assert_eq!(t.text, "");
        for u in "👋a\r\n".encode_utf16() {
            t.unit(u);
        }
        assert_eq!(t.text, "👋a");
        t.left(true);
        assert_eq!(t.selected(), "a");
        t.select_all();
        t.right(false);
        assert_eq!((t.caret, t.anchor), (t.text.len(), t.text.len()));
    }

    #[test]
    fn clicking_puts_the_caret_between_letters() {
        let g = Gfx::new().unwrap();
        let mut t = TextField::with("a👋b");
        t.click(&g, -5.0, false);
        assert_eq!(t.caret, 0);
        t.click(&g, 500.0, false);
        assert_eq!(t.caret, t.text.len());
        t.click(&g, g.width("a👋", Font::Body), false);
        assert_eq!(t.caret, 5);
    }

    #[test]
    fn scrolling_stays_in_range_and_settles() {
        let mut s = Scroll::default();
        s.layout(rect(0.0, 0.0, 100.0, 200.0), 1000.0);
        s.by(5000.0);
        assert_eq!(s.target, 800.0);
        for _ in 0..200 {
            s.step(0.016);
        }
        assert!(!s.moving() && s.pos == 800.0);
        s.reveal(0.0, 50.0);
        assert_eq!(s.target, 0.0);
        s.reveal(300.0, 50.0);
        assert_eq!(s.target, 150.0);
        s.layout(rect(0.0, 0.0, 100.0, 200.0), 100.0);
        assert_eq!((s.pos, s.target), (0.0, 0.0));
    }
}
