//! Dialogs drawn inside the window that opened them.

use crate::gfx::*;
use crate::ui::*;

pub const TAG_COLORS: [&str; 8] = ["#E5484D", "#F76808", "#F5D90A", "#46A758", "#12A594", "#4F5BD5", "#8E4EC6", "#E93D82"];

#[derive(Clone, PartialEq, Debug)]
pub enum Confirm {
    DeleteTheme,
    DeleteTag(String),
}
#[derive(Clone, PartialEq, Debug)]
pub enum ColorOf {
    Theme(usize),
    Tag(String),
}

pub enum Dialog {
    /// New tag; put on this entry when there is one.
    Tag { name: TextField, color: usize, entry: Option<String> },
    ThemeName { name: TextField },
    Color { of: ColorOf, before: String, hsv: (f32, f32, f32), hex: TextField, sv: Rect, hue: Rect },
    Confirm { title: String, text: String, ok: &'static str, what: Confirm },
    Message { title: String, text: String },
}

impl Dialog {
    pub fn tag(entry: Option<String>, used: usize) -> Self {
        Dialog::Tag { name: TextField::default(), color: used % TAG_COLORS.len(), entry }
    }
    pub fn color(of: ColorOf, hex: &str) -> Self {
        let c = Color::parse(hex).unwrap_or(Color::BLACK);
        Dialog::Color { of, before: hex.into(), hsv: c.to_hsv(), hex: TextField::with(&c.hex()), sv: Rect::default(), hue: Rect::default() }
    }
    pub fn field(&mut self) -> Option<&mut TextField> {
        match self {
            Dialog::Tag { name, .. } | Dialog::ThemeName { name } => Some(name),
            Dialog::Color { hex, .. } => Some(hex),
            _ => None,
        }
    }
    /// Takes over a typed colour. Call after the field changed.
    pub fn typed(&mut self) {
        if let Dialog::Color { hsv, hex, .. } = self {
            if let Some(c) = Color::parse(&hex.text) {
                *hsv = c.to_hsv();
            }
        }
    }
    pub fn drag(&mut self, act: &Act, p: (f32, f32)) {
        if let Dialog::Color { hsv, hex, sv, hue, .. } = self {
            let part = |v: f32, a: f32, len: f32| ((v - a) / len.max(1.0)).clamp(0.0, 1.0);
            match act {
                Act::PickSv => (hsv.1, hsv.2) = (part(p.0, sv.x, sv.w), 1.0 - part(p.1, sv.y, sv.h)),
                Act::PickHue => hsv.0 = part(p.0, hue.x, hue.w).min(0.9999),
                _ => return,
            }
            hex.set(&Color::from_hsv(hsv.0, hsv.1, hsv.2).hex());
        }
    }
    pub fn can_ok(&self) -> bool {
        match self {
            Dialog::Tag { name, .. } | Dialog::ThemeName { name } => !name.text.trim().is_empty(),
            Dialog::Color { hex, .. } => Color::parse(&hex.text).is_some(),
            _ => true,
        }
    }

    pub fn draw(&mut self, f: &mut Frame) {
        let p = f.p;
        let (ww, wh) = f.s.size();
        let all = rect(0.0, 0.0, ww, wh);
        f.s.fill(all, p.bg.alpha(0.72));
        f.hit(all, Act::Block);

        let w = (ww - 32.0).min(332.0);
        let inner = w - 40.0;
        let (title, ok, kind, cancel) = match self {
            Dialog::Tag { .. } => ("New tag".to_string(), "Save", Kind::Primary, true),
            Dialog::ThemeName { .. } => ("New theme".to_string(), "Create", Kind::Primary, true),
            Dialog::Color { .. } => ("Pick a color".to_string(), "Use color", Kind::Primary, true),
            Dialog::Confirm { title, ok, .. } => (title.clone(), *ok, Kind::Danger, true),
            Dialog::Message { title, .. } => (title.clone(), "OK", Kind::Primary, false),
        };
        let text = match self {
            Dialog::Confirm { text, .. } | Dialog::Message { text, .. } => text.clone(),
            Dialog::ThemeName { .. } => "Starts as a copy of the current theme.".into(),
            _ => String::new(),
        };
        let text_h = if text.is_empty() { 0.0 } else { f.g.para(&text, Font::Body, inner).h + 16.0 };
        let sw = (inner - 7.0 * 6.0) / 8.0;
        let body = match self {
            Dialog::Tag { .. } => 34.0 + 14.0 + sw + 20.0,
            Dialog::ThemeName { .. } => 34.0 + 20.0,
            Dialog::Color { .. } => 150.0 + 12.0 + 16.0 + 14.0 + 34.0 + 20.0,
            _ => 4.0,
        };
        let h = 20.0 + 32.0 + text_h + body + 32.0 + 20.0;
        let r = rect(((ww - w) / 2.0).round(), ((wh - h) / 2.0).max(8.0).round(), w, h);
        f.s.fill(r, p.row);
        f.s.frame(r, p.line);
        let x = r.x + 20.0;
        let mut y = r.y + 20.0;
        f.label(&title, Font::Head, rect(x, y, inner, 20.0), p.text);
        y += 32.0;
        if !text.is_empty() {
            y += f.para(&text, Font::Body, x, y, inner, p.dim) + 16.0;
        }
        match self {
            Dialog::Tag { name, color, .. } => {
                f.field(rect(x, y, inner, 34.0), name, "Tag name", None, true);
                y += 48.0;
                for (i, hex) in TAG_COLORS.iter().enumerate() {
                    let s = rect(x + i as f32 * (sw + 6.0), y, sw, sw);
                    swatch(f, s, Color::parse(hex).unwrap(), i == *color, Act::Swatch(i));
                }
            }
            Dialog::ThemeName { name } => f.field(rect(x, y, inner, 34.0), name, "Theme name", None, true),
            Dialog::Color { hsv, hex, sv, hue, .. } => {
                *sv = rect(x, y, inner, 150.0);
                let pure = Color::from_hsv(hsv.0, 1.0, 1.0);
                f.s.gradient(*sv, &[Color::WHITE, pure], false);
                f.s.gradient(*sv, &[Color::BLACK.alpha(0.0), Color::BLACK], true);
                f.hit(*sv, Act::PickSv);
                let (cx, cy) = (sv.x + hsv.1 * sv.w, sv.y + (1.0 - hsv.2) * sv.h);
                let now = Color::from_hsv(hsv.0, hsv.1, hsv.2);
                f.clipped(*sv, |f| {
                    f.s.circle(cx, cy, 6.0, now);
                    f.s.ring(cx, cy, 6.5, now.ink(), 1.5);
                });
                y += 162.0;
                *hue = rect(x, y, inner, 16.0);
                let rainbow: Vec<Color> = (0..=6).map(|i| Color::from_hsv(i as f32 / 6.0, 1.0, 1.0)).collect();
                f.s.gradient(*hue, &rainbow, false);
                f.hit(*hue, Act::PickHue);
                let hx = hue.x + hsv.0 * (hue.w - 4.0);
                f.s.fill(rect(hx - 1.0, y - 2.0, 6.0, 20.0), Color::BLACK);
                f.s.fill(rect(hx, y - 1.0, 4.0, 18.0), Color::WHITE);
                y += 30.0;
                f.s.fill(rect(x, y, 34.0, 34.0), now);
                f.s.frame(rect(x, y, 34.0, 34.0), p.line);
                f.field(rect(x + 42.0, y, inner - 42.0, 34.0), hex, "#RRGGBB", None, true);
            }
            _ => {}
        }
        let by = r.bottom() - 52.0;
        let ow = f.button_width(ok).max(76.0);
        let mut bx = r.right() - 20.0 - ow;
        let enabled = self.can_ok();
        f.button(rect(bx, by, ow, 32.0), ok, kind, enabled, Act::Ok);
        if cancel {
            bx -= 84.0;
            f.button(rect(bx, by, 76.0, 32.0), "Cancel", Kind::Normal, true, Act::Cancel);
        }
    }
}

pub fn swatch(f: &mut Frame, r: Rect, c: Color, on: bool, act: Act) {
    let hot = f.is_hot(&act);
    f.s.fill(r, c);
    if on || hot {
        f.s.frame(r.inset(-3.0, -3.0), if on { f.p.text } else { f.p.dim });
    } else {
        f.s.frame(r, f.p.line);
    }
    f.hit(r, act);
}
