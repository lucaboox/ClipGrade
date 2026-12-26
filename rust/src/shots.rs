//! Developer tool: draws every screen to PNG files without opening a window.

use crate::app::{App, Which};
use crate::dialog::*;
use crate::img;
use crate::menu::{self, Cmd, Level};
use crate::model::*;
use crate::pages::*;
use crate::ui::*;
use std::path::PathBuf;

const TAGS: [(&str, &str); 3] = [("work", "#46A758"), ("links", "#4F5BD5"), ("recipes", "#F5D90A")];

fn seed(dir: &PathBuf) {
    if dir.join("entries.json").exists() {
        return;
    }
    let disk = Disk::at(dir.clone());
    let mut set = Settings::default();
    for (n, c) in TAGS {
        set.upsert_tag(n, c);
    }
    set.custom_themes.push(NamedTheme {
        name: "Red".into(),
        colors: ThemeColors { background: "#050505".into(), accent: "#FF0000".into(), ..ThemeColors::dark() },
    });
    disk.save_settings(&set);
    let mut st = Store::open(disk, 30, crate::sys::new_id, crate::sys::now_iso);
    let texts = [
        "https://github.com/lucaboox/ClipGrade/releases",
        "2 cups flour, 1 tsp salt, 3/4 cup warm water, 2 tbsp olive oil",
        "Remember to renew the domain before the end of the month",
        "short",
        "It is a long established fact that a reader will be distracted by the readable content of a page when looking at its layout. The point of using Lorem Ipsum is that it has a more-or-less normal distribution of letters, as opposed to using 'Content here, content here', making it look like readable English.",
        "fn main() {\n    println!(\"hello\");\n}",
        "Thanks, see you Friday at 6 👋🎉",
    ];
    for t in texts {
        st.add_text(t.into());
    }
    // A small landscape: sky, sun and three ridges.
    let mut art = |w: u32, h: u32, seed: u32| {
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let (u, v, s) = (x as f32 / w as f32, y as f32 / h as f32, seed as f32);
                let mix = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t);
                let mut c = mix([52.0, 38.0, 92.0], [244.0, 150.0, 108.0], (v * 1.7).min(1.0));
                let d = ((x as f32 - 0.68 * w as f32).powi(2) + (y as f32 - 0.36 * h as f32).powi(2)).sqrt() / w.min(h) as f32;
                if d < 0.1 {
                    c = [255.0, 226.0, 170.0];
                }
                for (i, col) in [[112.0, 74.0, 120.0], [66.0, 50.0, 96.0], [28.0, 26.0, 52.0]].into_iter().enumerate() {
                    let k = i as f32;
                    let ridge = 0.52 + 0.15 * k + 0.07 * ((u * (5.0 + 2.0 * k) + k * 2.0 + s).sin() + 0.4 * (u * 17.0 + k + s).sin());
                    if v > ridge {
                        c = col;
                    }
                }
                px.extend([c[2] as u8, c[1] as u8, c[0] as u8, 255]);
            }
        }
        let (png, hash) = img::to_png(&img::Source::Encoded(img::encode_bgra(w, h, &px))).unwrap();
        st.add_png(&png, hash);
    };
    art(1920, 1080, 1);
    art(1280, 800, 4);
    let ids: Vec<String> = st.entries.iter().map(|e| e.id.clone()).collect();
    for (i, t) in [(2, 0), (8, 1), (7, 2)] {
        st.set_tag(&ids[i], Some(&TagDef { name: TAGS[t].0.into(), color: TAGS[t].1.into() }));
    }
    st.toggle_pin(&ids[8]);
    st.toggle_pin(&ids[2]);
    // Spread the times out so the list looks like a real one.
    let now = crate::sys::unix_now();
    for (i, e) in st.entries.iter_mut().enumerate() {
        e.created_utc = crate::sys::iso_at(now - [20, 400, 2000, 9000, 30000, 100000, 300000, 700000, 900000][i.min(8)]);
    }
    st.save();
}

pub fn run(data: PathBuf, out: PathBuf) -> windows::core::Result<()> {
    seed(&data);
    std::fs::create_dir_all(&out).unwrap();
    let mut a = App::new(Disk::at(data))?;
    a.pics.wait = true;
    let save = |n: &str, png: Vec<u8>| std::fs::write(out.join(format!("{n}.png")), png).unwrap();
    let theme = |a: &mut App, n: &str| {
        a.settings.selected_theme = n.into();
        a.apply_theme();
    };
    let popup = (380.0, 480.0);

    a.hist.reset(&a.store);
    save("popup", a.shot(Which::Popup, popup, 1.25, Some((200.0, 330.0))));
    a.hist.field.set("the");
    a.hist.select_first(&a.store);
    save("popup-search", a.shot(Which::Popup, popup, 1.25, None));
    a.hist.field.set("zzz");
    save("popup-nothing", a.shot(Which::Popup, popup, 1.0, None));
    a.hist.reset(&a.store);
    a.popup_dialog = Some(Dialog::tag(Some("x".into()), 3));
    save("popup-newtag", a.shot(Which::Popup, popup, 1.25, None));
    a.popup_dialog = None;

    let e = a.store.entries[0].clone();
    let items = menu::for_entry(&e, &a.settings.tags, true);
    a.levels = vec![Level::new(items.clone()), Level::new(items[3].sub.clone())];
    a.levels[0].sel = Some(3);
    let (m, n) = (a.menu_size(0), a.menu_size(1));
    save("menu", a.shot(Which::Menu(0), m, 1.25, None));
    save("menu-tags", a.shot(Which::Menu(1), n, 1.25, None));
    a.levels = vec![Level::new(menu::for_tray(true, Some("2.1.0")))];
    let m = a.menu_size(0);
    save("menu-tray", a.shot(Which::Menu(0), m, 1.25, None));
    a.levels.clear();

    let win = (744.0, 541.0);
    for (page, name) in [(Page::Shortcut, "shortcut"), (Page::Theme, "theme"), (Page::Clipboard, "clipboard"), (Page::Tags, "tags"), (Page::About, "about")] {
        a.pages.go(page);
        a.pages.hist.reset(&a.store);
        save(name, a.shot(Which::Settings, win, 1.25, None));
        save(&format!("{name}-small"), a.shot(Which::Settings, (444.0, 381.0), 1.0, None));
    }
    a.pages.go(Page::Theme);
    theme(&mut a, "Red");
    a.dialog = Some(Dialog::color(ColorOf::Theme(3), "#FF0000"));
    save("picker", a.shot(Which::Settings, win, 1.25, None));
    a.dialog = Some(Dialog::Confirm { title: "Delete theme?".into(), text: "Red will be gone for good. Export it first if you might want it back.".into(), ok: "Delete", what: Confirm::DeleteTheme });
    save("confirm", a.shot(Which::Settings, win, 1.0, None));
    a.dialog = None;
    save("theme-red", a.shot(Which::Settings, win, 1.25, None));
    save("popup-red", a.shot(Which::Popup, popup, 1.5, None));
    theme(&mut a, "Light");
    save("popup-light", a.shot(Which::Popup, popup, 1.25, None));
    save("theme-light", a.shot(Which::Settings, win, 1.25, None));
    a.pages.go(Page::About);
    a.pages.update = UpdateState::Available(crate::update::Release { version: "2.1.0".into(), url: String::new(), sha256: Some(String::new()) });
    save("about-update", a.shot(Which::Settings, win, 1.0, None));
    let _ = Cmd::None;
    Ok(())
}
