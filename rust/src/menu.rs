//! Right-click, tray and drop-down menus.

use crate::gfx::*;
use crate::model::*;
use crate::ui::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    None,
    Paste(String),
    Copy(String),
    Pin(String),
    Delete(String),
    Tag(String, String),
    NewTag(String),
    Show,
    Open(Page),
    Update,
    Boot,
    Theme(String),
    Exit,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub icon: &'static str,
    pub label: String,
    pub cmd: Cmd,
    pub sub: Vec<Item>,
    pub dot: Option<Color>,
    pub checked: bool,
    pub danger: bool,
}
pub fn item(icon: &'static str, label: &str, cmd: Cmd) -> Item {
    Item { icon, label: label.into(), cmd, sub: vec![], dot: None, checked: false, danger: false }
}
pub fn separator() -> Item {
    item("", "", Cmd::None)
}
impl Item {
    pub fn is_sep(&self) -> bool {
        self.label.is_empty()
    }
    fn height(&self) -> f32 {
        if self.is_sep() { 9.0 } else { 30.0 }
    }
}

const PAD: f32 = 5.0;

#[derive(Default)]
pub struct Level {
    pub items: Vec<Item>,
    pub sel: Option<usize>,
    pub scroll: Scroll,
}
impl Level {
    pub fn new(items: Vec<Item>) -> Self {
        Self { items, ..Default::default() }
    }
    pub fn size(&self, g: &Gfx, min_w: f32) -> (f32, f32) {
        let w = self.items.iter().map(|i| g.width(&i.label, Font::Body)).fold(0.0, f32::max);
        ((w + 84.0).clamp(min_w.max(160.0), 340.0).ceil(), self.items.iter().map(Item::height).sum::<f32>() + 2.0 * PAD)
    }
    pub fn top_of(&self, i: usize) -> f32 {
        PAD + self.items[..i].iter().map(Item::height).sum::<f32>() - self.scroll.pos
    }
    /// Next selectable item in a direction, wrapping around.
    pub fn step(&mut self, by: isize) {
        let n = self.items.len() as isize;
        let mut i = self.sel.map_or(if by > 0 { -1 } else { n }, |s| s as isize);
        for _ in 0..n {
            i = (i + by).rem_euclid(n);
            if !self.items[i as usize].is_sep() {
                self.sel = Some(i as usize);
                let top = self.top_of(i as usize) + self.scroll.pos;
                return self.scroll.reveal(top - PAD, 30.0 + 2.0 * PAD);
            }
        }
    }
    pub fn draw(&mut self, f: &mut Frame, level: usize) {
        let p = f.p;
        let (w, h) = f.s.size();
        let view = rect(0.0, 0.0, w, h);
        let content = self.items.iter().map(Item::height).sum::<f32>() + 2.0 * PAD;
        self.scroll.layout(view, content);
        let mut y = PAD - self.scroll.pos;
        for (i, it) in self.items.iter().enumerate() {
            let r = rect(PAD, y, w - 2.0 * PAD, it.height());
            y += it.height();
            if it.is_sep() {
                f.s.fill(rect(r.x + 4.0, r.y + 4.0, r.w - 8.0, 1.0), p.line);
                continue;
            }
            let on = self.sel == Some(i);
            let mut ink = if it.danger { DANGER.mix(p.text, 0.25) } else { p.text };
            let mut ic = if it.danger { ink } else { p.icon };
            if on {
                f.s.fill(r, if it.danger { DANGER } else { p.sel });
                if it.danger {
                    (ink, ic) = (Color::WHITE, Color::WHITE);
                }
            }
            if let Some(c) = it.dot {
                f.s.fill(rect(r.x + 11.0, r.y + 10.0, 10.0, 10.0), c);
            } else {
                f.label(it.icon, Font::Icon, rect(r.x + 9.0, r.y, 20.0, r.h), ic);
            }
            f.label(&it.label, Font::Body, rect(r.x + 34.0, r.y, r.w - 64.0, r.h), ink);
            let end = rect(r.right() - 24.0, r.y, 16.0, r.h);
            if !it.sub.is_empty() {
                f.label(icon::RIGHT, Font::IconSmall, end, p.dim);
            } else if it.checked {
                f.label(icon::CHECK, Font::Icon, end, if p.accent.contrast(p.row) >= 2.0 { p.accent } else { p.text });
            }
            f.hit(r, Act::Item(level, i));
        }
        f.scrollbar(view, &self.scroll);
        f.s.frame(view, p.line);
    }
}

pub fn for_entry(e: &Entry, tags: &[TagDef], can_paste: bool) -> Vec<Item> {
    let id = || e.id.clone();
    let mut sub: Vec<Item> = tags
        .iter()
        .map(|t| Item { dot: Color::parse(&t.color), checked: e.tag() == Some(&t.name), ..item("", &t.name, Cmd::Tag(id(), t.name.clone())) })
        .collect();
    if !sub.is_empty() {
        sub.push(separator());
    }
    sub.push(item(icon::ADD, "New tag…", Cmd::NewTag(id())));
    sub.push(item(icon::GEAR, "Manage tags…", Cmd::Open(Page::Tags)));
    let mut v = vec![];
    if can_paste {
        v.push(item(icon::PASTE, "Paste", Cmd::Paste(id())));
    }
    v.push(item(icon::COPY, "Copy", Cmd::Copy(id())));
    v.push(if e.is_pinned { item(icon::UNPIN, "Unpin", Cmd::Pin(id())) } else { item(icon::PIN, "Pin", Cmd::Pin(id())) });
    v.push(Item { sub, ..item(icon::TAG, "Tags", Cmd::None) });
    v.push(separator());
    v.push(Item { danger: true, ..item(icon::DELETE, "Delete", Cmd::Delete(id())) });
    v
}

pub fn for_tray(boot: bool, update: Option<&str>) -> Vec<Item> {
    let mut v = vec![
        item(icon::PASTE, "Show clipboard", Cmd::Show),
        separator(),
        item(icon::GEAR, "Settings…", Cmd::Open(Page::Shortcut)),
        item(icon::HISTORY, "Clipboard history…", Cmd::Open(Page::Clipboard)),
        item(icon::SYNC, "Check for updates…", Cmd::Update),
        item(icon::INFO, "About / updates…", Cmd::Open(Page::About)),
        separator(),
        Item { checked: boot, ..item("", "Start on boot", Cmd::Boot) },
        separator(),
        item(icon::EXIT, "Exit", Cmd::Exit),
    ];
    if let Some(version) = update {
        v.splice(0..0, [item(icon::DOWNLOAD, &format!("Update to {version}…"), Cmd::Open(Page::About)), separator()]);
    }
    v
}

pub fn for_themes(s: &Settings) -> Vec<Item> {
    let row = |name: &str, c: &ThemeColors| Item {
        dot: Color::parse(&c.accent),
        checked: s.selected_theme == name,
        ..item("", name, Cmd::Theme(name.into()))
    };
    let mut v = vec![row("Dark", &ThemeColors::dark()), row("Light", &ThemeColors::light())];
    if !s.custom_themes.is_empty() {
        v.push(separator());
        v.extend(s.custom_themes.iter().map(|t| row(&t.name, &t.colors)));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_skip_separators_and_wrap() {
        let mut l = Level::new(for_tray(false, None));
        l.scroll.layout(rect(0.0, 0.0, 200.0, 400.0), 300.0);
        l.step(1);
        assert_eq!(l.sel, Some(0));
        l.step(1);
        assert_eq!(l.items[l.sel.unwrap()].label, "Settings…");
        l.step(-1);
        l.step(-1);
        assert_eq!(l.items[l.sel.unwrap()].label, "Exit");
    }

    #[test]
    fn entry_menu_shows_the_applied_tag() {
        let e = Entry { id: "1".into(), tag_name: Some("work".into()), is_pinned: true, ..Default::default() };
        let tags = [("work", "#46A758"), ("home", "#E5484D")].map(|t| TagDef { name: t.0.into(), color: t.1.into() });
        let m = for_entry(&e, &tags, true);
        assert_eq!(m.iter().map(|i| i.label.as_str()).collect::<Vec<_>>(), ["Paste", "Copy", "Unpin", "Tags", "", "Delete"]);
        let sub: Vec<_> = m[3].sub.iter().map(|i| (i.label.as_str(), i.checked)).collect();
        assert_eq!(sub, [("work", true), ("home", false), ("", false), ("New tag…", false), ("Manage tags…", false)]);
        assert_eq!(for_entry(&e, &[], false)[0].label, "Copy");
    }
}
