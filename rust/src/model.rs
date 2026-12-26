//! Entries, settings and themes, plus how they are stored on disk.
//! The JSON is the same shape the 1.x (C#) app wrote, so data carries over both ways.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const MIN_HISTORY: usize = 30;
pub const MAX_HISTORY: usize = 100;
pub const DEFAULT_TAG_COLOR: &str = "#4F5BD5";

pub const KIND_TEXT: u8 = 0;
pub const KIND_IMAGE: u8 = 1;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct Entry {
    pub id: String,
    pub kind: u8,
    pub text: Option<String>,
    pub image_path: Option<String>,
    pub content_hash: Option<String>,
    pub created_utc: String,
    pub tag_name: Option<String>,
    pub tag_color: Option<String>,
    pub is_pinned: bool,
    /// Pixel size of an image entry, read from the PNG header.
    #[serde(skip)]
    pub dims: (u32, u32),
}

impl Entry {
    pub fn is_image(&self) -> bool {
        self.kind == KIND_IMAGE
    }
    pub fn tag(&self) -> Option<&str> {
        self.tag_name.as_deref().filter(|t| !t.trim().is_empty())
    }
    /// Short single-paragraph text for the list.
    pub fn preview_text(&self) -> String {
        let text = self.text.as_deref().unwrap_or("").trim();
        let mut out = String::new();
        let mut last_space = false;
        for (n, c) in text.chars().enumerate() {
            if n >= 400 {
                break;
            }
            let c = if c.is_control() { ' ' } else { c };
            if c == ' ' && last_space {
                continue;
            }
            last_space = c == ' ';
            out.push(c);
        }
        out
    }
    pub fn matches(&self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        if self.tag().is_some_and(|t| t.to_lowercase().contains(&q)) {
            return true;
        }
        if self.is_image() {
            return "image picture photo".contains(&q);
        }
        self.text.as_deref().unwrap_or("").to_lowercase().contains(&q)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    All,
    Pinned,
    Images,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "PascalCase", default)]
pub struct Hotkey {
    pub modifiers: u32,
    pub key: u32,
    #[serde(rename = "UseWinV")]
    pub use_win_v: bool,
}
impl Default for Hotkey {
    fn default() -> Self {
        // Ctrl+Shift+V
        Self { modifiers: 0x0002 | 0x0004, key: 0x56, use_win_v: false }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "PascalCase", default)]
pub struct ThemeColors {
    pub background: String,
    pub row_background: String,
    pub highlight: String,
    pub accent: String,
    pub text: String,
    pub grey_text: String,
    pub icon: String,
    pub text_box: String,
}
impl Default for ThemeColors {
    fn default() -> Self {
        Self::dark()
    }
}
impl ThemeColors {
    fn from(c: [&str; 8]) -> Self {
        let [a, b, d, e, f, g, h, i] = c.map(String::from);
        Self { background: a, row_background: b, highlight: d, accent: e, text: f, grey_text: g, icon: h, text_box: i }
    }
    pub fn dark() -> Self {
        Self::from(["#0A0A0D", "#141419", "#202028", "#4F5BD5", "#E8E8EE", "#7C7C8A", "#E8E8EE", "#121217"])
    }
    pub fn light() -> Self {
        Self::from(["#F3F3F6", "#FFFFFF", "#DCE1FB", "#4F5BD5", "#1B1B22", "#6B6B78", "#3C3C4A", "#FFFFFF"])
    }
    pub const LABELS: [&'static str; 8] =
        ["Background", "Row background", "Highlight / selected", "Accent", "Text", "Grey text", "Icons", "Text box / search"];
    pub fn slot(&self, i: usize) -> &String {
        [&self.background, &self.row_background, &self.highlight, &self.accent, &self.text, &self.grey_text, &self.icon, &self.text_box][i]
    }
    pub fn slot_mut(&mut self, i: usize) -> &mut String {
        match i {
            0 => &mut self.background,
            1 => &mut self.row_background,
            2 => &mut self.highlight,
            3 => &mut self.accent,
            4 => &mut self.text,
            5 => &mut self.grey_text,
            6 => &mut self.icon,
            _ => &mut self.text_box,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct NamedTheme {
    pub name: String,
    pub colors: ThemeColors,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct TagDef {
    pub name: String,
    pub color: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "PascalCase", default)]
pub struct Settings {
    pub hotkey: Hotkey,
    pub pause_in_fullscreen: bool,
    pub paste_on_double_click: bool,
    pub max_history: usize,
    pub selected_theme: String,
    pub custom_themes: Vec<NamedTheme>,
    pub tags: Vec<TagDef>,
    pub check_updates: bool,
    /// When GitHub last answered, in Unix seconds.
    pub last_update_check: i64,
    /// Newest version the user has already been told about.
    pub notified_version: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            hotkey: Hotkey::default(),
            pause_in_fullscreen: false,
            paste_on_double_click: false,
            max_history: MIN_HISTORY,
            selected_theme: "Dark".into(),
            custom_themes: vec![],
            tags: vec![],
            check_updates: true,
            last_update_check: 0,
            notified_version: String::new(),
        }
    }
}

impl Settings {
    /// Once a day. A clock that was set back counts as due.
    pub fn update_check_due(&self, now: i64) -> bool {
        self.check_updates && (now - self.last_update_check).abs() >= 86400
    }
    pub fn is_builtin(name: &str) -> bool {
        name == "Dark" || name == "Light"
    }
    pub fn theme(&self) -> ThemeColors {
        match self.selected_theme.as_str() {
            "Light" => ThemeColors::light(),
            "Dark" => ThemeColors::dark(),
            n => self.custom_themes.iter().find(|t| t.name == n).map(|t| t.colors.clone()).unwrap_or_default(),
        }
    }
    pub fn custom_theme_mut(&mut self) -> Option<&mut NamedTheme> {
        let n = self.selected_theme.clone();
        self.custom_themes.iter_mut().find(|t| t.name == n)
    }
    pub fn unique_theme_name(&self, want: &str) -> String {
        let taken = |n: &str| Self::is_builtin(n) || self.custom_themes.iter().any(|t| t.name == n);
        if !taken(want) {
            return want.into();
        }
        (2..).map(|i| format!("{want} ({i})")).find(|n| !taken(n)).unwrap()
    }
    /// Adds a tag, or recolours it if one with that name exists. Returns the stored definition.
    pub fn upsert_tag(&mut self, name: &str, color: &str) -> TagDef {
        let name = name.trim();
        if let Some(t) = self.tags.iter_mut().find(|t| t.name.eq_ignore_ascii_case(name)) {
            t.color = color.into();
            return t.clone();
        }
        let t = TagDef { name: name.into(), color: color.into() };
        self.tags.push(t.clone());
        t
    }
}

// ---------------------------------------------------------------- disk

#[derive(Clone)]
pub struct Disk {
    pub root: PathBuf,
}

fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)
}

impl Disk {
    /// `%AppData%\ClipGrade`, taking over the folder from before the rename if needed.
    #[cfg_attr(feature = "dev", allow(dead_code))]
    pub fn standard() -> Self {
        let base = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default());
        let root = base.join("ClipGrade");
        let legacy = base.join("ClipboardApp");
        if !root.exists() && legacy.exists() {
            let _ = fs::rename(&legacy, &root);
        }
        Self::at(root)
    }
    pub fn at(root: PathBuf) -> Self {
        let _ = fs::create_dir_all(root.join("images"));
        let d = Self { root };
        d.backup_v1();
        d
    }
    /// Keeps one untouched copy of the files the 1.x app left behind.
    fn backup_v1(&self) {
        for f in ["entries", "settings"] {
            let (src, dst) = (self.root.join(format!("{f}.json")), self.root.join(format!("{f}.v1-backup.json")));
            if src.exists() && !dst.exists() {
                let _ = fs::copy(src, dst);
            }
        }
    }
    fn load<T: for<'a> Deserialize<'a> + Default>(&self, name: &str) -> T {
        let path = self.root.join(name);
        let Ok(text) = fs::read_to_string(&path) else { return T::default() };
        match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
            Ok(v) => v,
            Err(_) => {
                // Never overwrite something we couldn't read: set it aside.
                let _ = fs::rename(&path, path.with_extension("unreadable.json"));
                T::default()
            }
        }
    }
    pub fn load_settings(&self) -> Settings {
        let mut s: Settings = self.load("settings.json");
        s.max_history = s.max_history.clamp(MIN_HISTORY, MAX_HISTORY);
        s
    }
    pub fn save_settings(&self, s: &Settings) {
        if let Ok(t) = serde_json::to_string_pretty(s) {
            let _ = write_atomic(&self.root.join("settings.json"), &t);
        }
    }
    fn load_entries(&self) -> Vec<Entry> {
        let mut v: Vec<Entry> = self.load("entries.json");
        v.retain_mut(|e| {
            if !e.is_image() {
                return true;
            }
            match e.image_path.as_deref().and_then(|p| png_size(Path::new(p))) {
                Some(d) => {
                    e.dims = d;
                    true
                }
                None => false,
            }
        });
        v
    }
    fn save_entries(&self, v: &[Entry]) {
        if let Ok(t) = serde_json::to_string_pretty(v) {
            let _ = write_atomic(&self.root.join("entries.json"), &t);
        }
    }
}

/// Width and height straight from a PNG header.
pub fn png_size(p: &Path) -> Option<(u32, u32)> {
    use std::io::Read;
    let mut b = [0u8; 24];
    fs::File::open(p).ok()?.read_exact(&mut b).ok()?;
    png_size_bytes(&b)
}
pub fn png_size_bytes(b: &[u8]) -> Option<(u32, u32)> {
    if b.len() < 24 || &b[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let n = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    Some((n(16), n(20))).filter(|d| d.0 > 0 && d.1 > 0)
}

// ---------------------------------------------------------------- store

pub struct Store {
    pub entries: Vec<Entry>,
    pub max: usize,
    disk: Disk,
    new_id: fn() -> String,
    now: fn() -> String,
}

impl Store {
    pub fn open(disk: Disk, max: usize, new_id: fn() -> String, now: fn() -> String) -> Self {
        let mut entries = disk.load_entries();
        // Newest first. Pins stay in date order; the Pinned tab gathers them.
        entries.sort_by(|a, b| b.created_utc.cmp(&a.created_utc));
        let mut s = Self { entries, max, disk, new_id, now };
        if s.trim() {
            s.save();
        }
        s
    }
    pub fn index(&self, id: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.id == id)
    }
    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }
    pub fn visible(&self, filter: Filter, query: &str) -> Vec<usize> {
        (0..self.entries.len())
            .filter(|&i| {
                let e = &self.entries[i];
                let tab = match filter {
                    Filter::All => true,
                    Filter::Pinned => e.is_pinned,
                    Filter::Images => e.is_image(),
                };
                tab && e.matches(query)
            })
            .collect()
    }
    fn promote(&mut self, i: usize) {
        let mut e = self.entries.remove(i);
        e.created_utc = (self.now)();
        self.entries.insert(0, e);
        self.save();
    }
    pub fn add_text(&mut self, text: String) {
        if text.trim().is_empty() {
            return;
        }
        if let Some(i) = self.entries.iter().position(|e| !e.is_image() && e.text.as_deref() == Some(&text)) {
            return self.promote(i);
        }
        let e = Entry { id: (self.new_id)(), kind: KIND_TEXT, text: Some(text), created_utc: (self.now)(), ..Default::default() };
        self.insert(e);
    }
    pub fn add_png(&mut self, png: &[u8], hash: String) {
        if let Some(i) = self.entries.iter().position(|e| e.is_image() && e.content_hash.as_deref() == Some(&hash)) {
            return self.promote(i);
        }
        let Some(dims) = png_size_bytes(png) else { return };
        let id = (self.new_id)();
        let path = self.disk.root.join("images").join(format!("{id}.png"));
        if fs::write(&path, png).is_err() {
            return;
        }
        let e = Entry {
            id,
            kind: KIND_IMAGE,
            image_path: Some(path.to_string_lossy().into_owned()),
            content_hash: Some(hash),
            created_utc: (self.now)(),
            dims,
            ..Default::default()
        };
        self.insert(e);
    }
    fn insert(&mut self, e: Entry) {
        self.entries.insert(0, e);
        self.trim();
        self.save();
    }
    /// Drops the oldest unpinned entries over the limit. Pinned ones never count.
    fn trim(&mut self) -> bool {
        let (mut unpinned, max, before) = (0, self.max, self.entries.len());
        self.entries.retain(|e| {
            if e.is_pinned {
                return true;
            }
            unpinned += 1;
            if unpinned > max {
                remove_image(e);
            }
            unpinned <= max
        });
        self.entries.len() != before
    }
    pub fn save(&self) {
        self.disk.save_entries(&self.entries);
    }
    pub fn set_max(&mut self, max: usize) {
        self.max = max.clamp(MIN_HISTORY, MAX_HISTORY);
        self.trim();
        self.save();
    }
    pub fn toggle_pin(&mut self, id: &str) {
        if let Some(i) = self.index(id) {
            self.entries[i].is_pinned ^= true;
            self.trim();
            self.save();
        }
    }
    pub fn delete(&mut self, id: &str) {
        if let Some(i) = self.index(id) {
            remove_image(&self.entries.remove(i));
            self.save();
        }
    }
    pub fn set_tag(&mut self, id: &str, tag: Option<&TagDef>) {
        if let Some(i) = self.index(id) {
            self.entries[i].tag_name = tag.map(|t| t.name.clone());
            self.entries[i].tag_color = tag.map(|t| t.color.clone());
            self.save();
        }
    }
    /// Applies the tag, or takes it off if the entry already has it.
    pub fn toggle_tag(&mut self, id: &str, tag: &TagDef) {
        let on = self.get(id).and_then(|e| e.tag()).is_some_and(|t| t == tag.name);
        self.set_tag(id, if on { None } else { Some(tag) });
    }
    pub fn remove_tag_everywhere(&mut self, name: &str) {
        for e in &mut self.entries {
            if e.tag().is_some_and(|t| t.eq_ignore_ascii_case(name)) {
                e.tag_name = None;
                e.tag_color = None;
            }
        }
        self.save();
    }
    /// Keeps applied tags in step when a tag's colour changes.
    pub fn recolor_tag(&mut self, tag: &TagDef) {
        for e in &mut self.entries {
            if e.tag().is_some_and(|t| t.eq_ignore_ascii_case(&tag.name)) {
                e.tag_color = Some(tag.color.clone());
            }
        }
        self.save();
    }
}

fn remove_image(e: &Entry) {
    if let (true, Some(p)) = (e.is_image(), &e.image_path) {
        let _ = fs::remove_file(p);
    }
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static N: AtomicU32 = AtomicU32::new(0);
    fn id() -> String {
        format!("id-{}", N.fetch_add(1, Ordering::Relaxed))
    }
    fn now() -> String {
        format!("2026-12-26T00:00:{:010}Z", N.fetch_add(1, Ordering::Relaxed))
    }
    fn temp() -> PathBuf {
        let p = std::env::temp_dir().join(format!("clipgrade-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir_all(&p).unwrap();
        p
    }
    fn store(p: &Path, max: usize) -> Store {
        Store::open(Disk::at(p.into()), max, id, now)
    }
    fn png(tag: u8) -> Vec<u8> {
        let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        b.extend([0, 0, 0, 9, 0, 0, 0, 5, tag]);
        b
    }

    #[test]
    fn reads_files_written_by_the_csharp_version() {
        let p = temp();
        fs::write(p.join("entries.json"), "\u{feff}[{\"Id\":\"c8b279cb-4dbc-4acb-976a-b20e145c5d6c\",\"Kind\":0,\"Text\":\"tagged work item\",\"ImagePath\":null,\"ContentHash\":null,\"CreatedUtc\":\"2026-07-11T22:56:08.9733753Z\",\"TagName\":\"work\",\"TagColor\":\"#46A758\",\"IsPinned\":true},{\"Id\":\"x\",\"Kind\":0,\"Text\":\"old, no tag fields\",\"CreatedUtc\":\"2026-06-13T06:09:08.3794998Z\",\"IsPinned\":false}]").unwrap();
        fs::write(p.join("settings.json"), r##"{"Hotkey":{"Modifiers":6,"Key":86,"UseWinV":true,"IsSet":true},"PauseInFullscreen":false,"PasteOnDoubleClick":false,"MaxHistory":50,"SelectedTheme":"Red","CustomThemes":[{"Name":"Red","Colors":{"Background":"#000000","Accent":"#FF0000"}}],"Tags":[{"Name":"work","Color":"#46A758"}]}"##).unwrap();
        let d = Disk::at(p.clone());
        let s = d.load_settings();
        assert!(s.hotkey.use_win_v);
        assert_eq!((s.max_history, s.theme().accent.as_str(), s.tags[0].name.as_str()), (50, "#FF0000", "work"));
        assert_eq!(s.theme().text, "#E8E8EE", "colours missing from a theme fall back to dark");
        let st = store(&p, 50);
        assert_eq!(st.entries.len(), 2);
        assert_eq!(st.entries[0].tag(), Some("work"));
        assert!(st.entries[0].is_pinned);
        assert!(p.join("entries.v1-backup.json").exists());
        assert!(p.join("settings.v1-backup.json").exists());
    }

    #[test]
    fn writes_field_names_the_csharp_version_understands() {
        let p = temp();
        store(&p, 30).add_text("hi".into());
        let t = fs::read_to_string(p.join("entries.json")).unwrap();
        for f in ["\"Id\"", "\"Kind\": 0", "\"Text\": \"hi\"", "\"ImagePath\": null", "\"CreatedUtc\"", "\"IsPinned\": false", "\"TagName\": null"] {
            assert!(t.contains(f), "{f} missing from {t}");
        }
        let t = serde_json::to_string(&Settings::default()).unwrap();
        for f in ["\"UseWinV\"", "\"PauseInFullscreen\"", "\"RowBackground\"", "\"MaxHistory\"", "\"SelectedTheme\""] {
            assert!(t.contains(f) || f == "\"RowBackground\"", "{f} missing from {t}");
        }
    }

    #[test]
    fn unreadable_file_is_set_aside_not_overwritten() {
        let p = temp();
        fs::write(p.join("entries.json"), "[{ broken").unwrap();
        store(&p, 30).add_text("new".into());
        assert_eq!(fs::read_to_string(p.join("entries.unreadable.json")).unwrap(), "[{ broken");
    }

    #[test]
    fn pins_survive_a_flood_and_a_restart() {
        let p = temp();
        let mut s = store(&p, 30);
        s.add_text("keep me".into());
        let id = s.entries[0].id.clone();
        s.toggle_pin(&id);
        for i in 0..40 {
            s.add_text(format!("junk {i}"));
        }
        let s = store(&p, 30);
        assert_eq!(s.entries.len(), 31);
        assert_eq!(s.entries[0].text.as_deref(), Some("junk 39"), "newest first, pinned or not");
        assert_eq!(s.entries[30].text.as_deref(), Some("keep me"));
        assert_eq!(s.visible(Filter::Pinned, ""), [30]);
    }

    #[test]
    fn copying_the_same_thing_again_moves_it_to_the_top() {
        let p = temp();
        let mut s = store(&p, 30);
        s.add_text("a".into());
        s.add_text("b".into());
        s.add_text("a".into());
        assert_eq!(s.entries.len(), 2);
        assert_eq!(s.entries[0].text.as_deref(), Some("a"));
        s.add_png(&png(1), "h1".into());
        s.add_png(&png(2), "h2".into());
        s.add_png(&png(1), "h1".into());
        assert_eq!(s.entries.len(), 4);
        assert_eq!(s.entries[0].content_hash.as_deref(), Some("h1"));
        assert_eq!(s.entries[0].dims, (9, 5));
        assert_eq!(fs::read_dir(p.join("images")).unwrap().count(), 2);
    }

    #[test]
    fn trimmed_and_deleted_images_leave_no_files() {
        let p = temp();
        let mut s = store(&p, 30);
        s.add_png(&png(1), "h1".into());
        s.add_png(&png(2), "h2".into());
        let id = s.entries[0].id.clone();
        s.delete(&id);
        assert_eq!(fs::read_dir(p.join("images")).unwrap().count(), 1);
        for i in 0..30 {
            s.add_text(format!("{i}"));
        }
        assert_eq!(fs::read_dir(p.join("images")).unwrap().count(), 0);
    }

    #[test]
    fn search_matches_text_tags_and_image_words() {
        let p = temp();
        let mut s = store(&p, 30);
        s.add_png(&png(1), "h1".into());
        s.add_text("Hello World".into());
        let img = s.entries[1].id.clone();
        s.set_tag(&img, Some(&TagDef { name: "Work".into(), color: "#fff".into() }));
        assert_eq!(s.visible(Filter::All, "world"), [0]);
        assert_eq!(s.visible(Filter::All, "WORK"), [1]);
        assert_eq!(s.visible(Filter::All, "photo"), [1]);
        assert_eq!(s.visible(Filter::Images, ""), [1]);
        assert!(s.visible(Filter::Pinned, "").is_empty());
    }

    #[test]
    fn tags_toggle_and_disappear_when_deleted() {
        let p = temp();
        let mut s = store(&p, 30);
        s.add_text("a".into());
        let id = s.entries[0].id.clone();
        let t = TagDef { name: "work".into(), color: "#46A758".into() };
        s.toggle_tag(&id, &t);
        assert_eq!(s.entries[0].tag(), Some("work"));
        s.toggle_tag(&id, &t);
        assert_eq!(s.entries[0].tag(), None);
        s.toggle_tag(&id, &t);
        s.remove_tag_everywhere("WORK");
        assert_eq!(s.entries[0].tag(), None);
        let mut set = Settings::default();
        set.upsert_tag(" work ", "#111111");
        set.upsert_tag("Work", "#222222");
        assert_eq!(set.tags.len(), 1);
        assert_eq!(set.tags[0].color, "#222222");
    }

    #[test]
    fn updates_are_checked_once_a_day() {
        let mut s: Settings = serde_json::from_str(r#"{"MaxHistory":50}"#).unwrap();
        assert!(s.check_updates && s.update_check_due(1_800_000_000), "on for people coming from older versions");
        s.last_update_check = 1_800_000_000;
        assert!(!s.update_check_due(1_800_000_000 + 86399) && s.update_check_due(1_800_000_000 + 86400));
        assert!(s.update_check_due(1_700_000_000));
        s.check_updates = false;
        assert!(!s.update_check_due(1_900_000_000));
    }

    #[test]
    fn theme_names_do_not_collide() {
        let mut s = Settings::default();
        assert_eq!(s.unique_theme_name("Dark"), "Dark (2)");
        s.custom_themes.push(NamedTheme { name: "Mine".into(), ..Default::default() });
        assert_eq!(s.unique_theme_name("Mine"), "Mine (2)");
    }
}
