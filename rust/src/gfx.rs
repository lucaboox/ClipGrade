//! Drawing: Direct2D's software renderer into a plain bitmap, text by DirectWrite.
//! Software mode on purpose - it avoids loading the graphics driver into the process.

use std::cell::RefCell;
use std::collections::HashMap;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Gdi::*;
use windows_numerics::Vector2;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}
impl Color {
    pub const WHITE: Color = Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
    pub const BLACK: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
    /// `#RGB`, `#RRGGBB` or `#AARRGGBB` (alpha is ignored).
    pub fn parse(s: &str) -> Option<Color> {
        let h = s.trim().strip_prefix('#')?;
        if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let h = match h.len() {
            3 => h.chars().flat_map(|c| [c, c]).collect(),
            6 => h.to_string(),
            8 => h[2..].to_string(),
            _ => return None,
        };
        let n = u32::from_str_radix(&h, 16).ok()?;
        let c = |s: u32| ((n >> s) & 255) as f32 / 255.0;
        Some(Color { r: c(16), g: c(8), b: c(0), a: 1.0 })
    }
    pub fn hex(self) -> String {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{:02X}{:02X}{:02X}", c(self.r), c(self.g), c(self.b))
    }
    pub fn mix(self, o: Color, t: f32) -> Color {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Color { r: m(self.r, o.r), g: m(self.g, o.g), b: m(self.b, o.b), a: m(self.a, o.a) }
    }
    pub fn alpha(self, a: f32) -> Color {
        Color { a, ..self }
    }
    fn luminance(self) -> f32 {
        let l = |c: f32| if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        0.2126 * l(self.r) + 0.7152 * l(self.g) + 0.0722 * l(self.b)
    }
    pub fn contrast(self, o: Color) -> f32 {
        let (a, b) = (self.luminance(), o.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
    /// White or near-black, whichever reads better on this colour.
    pub fn ink(self) -> Color {
        let dark = Color { r: 0.05, g: 0.05, b: 0.07, a: 1.0 };
        if self.contrast(Color::WHITE) >= 3.0 { Color::WHITE } else { dark }
    }
    pub fn from_hsv(h: f32, s: f32, v: f32) -> Color {
        let f = |n: f32| {
            let k = (n + h * 6.0) % 6.0;
            v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
        };
        Color { r: f(5.0), g: f(3.0), b: f(1.0), a: 1.0 }
    }
    pub fn to_hsv(self) -> (f32, f32, f32) {
        let (mx, mn) = (self.r.max(self.g).max(self.b), self.r.min(self.g).min(self.b));
        let d = mx - mn;
        let h = if d == 0.0 {
            0.0
        } else if mx == self.r {
            ((self.g - self.b) / d).rem_euclid(6.0)
        } else if mx == self.g {
            (self.b - self.r) / d + 2.0
        } else {
            (self.r - self.g) / d + 4.0
        };
        (h / 6.0, if mx == 0.0 { 0.0 } else { d / mx }, mx)
    }
    fn d2d(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F { r: self.r, g: self.g, b: self.b, a: self.a }
    }
}

/// Rectangle in device-independent units.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}
impl Rect {
    pub fn right(self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }
    pub fn has(self, p: (f32, f32)) -> bool {
        p.0 >= self.x && p.0 < self.right() && p.1 >= self.y && p.1 < self.bottom()
    }
    pub fn inset(self, x: f32, y: f32) -> Rect {
        rect(self.x + x, self.y + y, (self.w - 2.0 * x).max(0.0), (self.h - 2.0 * y).max(0.0))
    }
    pub fn intersect(self, o: Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        rect(x, y, (self.right().min(o.right()) - x).max(0.0), (self.bottom().min(o.bottom()) - y).max(0.0))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Font {
    Title,
    Head,
    Strong,
    Body,
    Small,
    SmallStrong,
    Icon,
    IconSmall,
}
impl Font {
    fn spec(self) -> (PCWSTR, f32, DWRITE_FONT_WEIGHT) {
        let (ui, ic) = (w!("Segoe UI"), w!("Segoe MDL2 Assets"));
        let (n, s) = (DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD);
        match self {
            Font::Title => (ui, 20.0, s),
            Font::Head => (ui, 14.5, s),
            Font::Strong => (ui, 13.0, s),
            Font::Body => (ui, 13.0, n),
            Font::Small => (ui, 11.5, n),
            Font::SmallStrong => (ui, 11.0, s),
            Font::Icon => (ic, 14.0, n),
            Font::IconSmall => (ic, 10.0, n),
        }
    }
}

pub struct Gfx {
    d2d: ID2D1Factory,
    dw: IDWriteFactory,
    fonts: RefCell<HashMap<Font, IDWriteTextFormat>>,
}

impl Gfx {
    pub fn new() -> Result<Self> {
        unsafe {
            Ok(Self {
                d2d: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
                dw: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                fonts: Default::default(),
            })
        }
    }
    fn format(&self, f: Font) -> IDWriteTextFormat {
        self.fonts
            .borrow_mut()
            .entry(f)
            .or_insert_with(|| unsafe {
                let (name, size, weight) = f.spec();
                self.dw
                    .CreateTextFormat(name, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"))
                    .expect("text format")
            })
            .clone()
    }
    /// Text on one line, cut with an ellipsis if wider than `w`.
    pub fn line(&self, s: &str, f: Font, w: f32) -> Text {
        self.make(s, f, w, false)
    }
    /// Text wrapped to `w`.
    pub fn para(&self, s: &str, f: Font, w: f32) -> Text {
        self.make(s, f, w, true)
    }
    /// Wrapped text limited to `max` lines, ending in an ellipsis when cut.
    pub fn para_lines(&self, s: &str, f: Font, w: f32, max: usize) -> Text {
        let t = self.make(s, f, w, true);
        let lines = t.lines();
        if lines.len() <= max {
            return t;
        }
        let keep: u32 = lines[..max].iter().map(|l| l.length).sum();
        let u: Vec<u16> = s.encode_utf16().take(keep as usize).collect();
        let mut cut = String::from_utf16_lossy(&u).trim_end().to_string();
        loop {
            let t = self.make(&format!("{}…", cut.trim_end()), f, w, true);
            if t.lines().len() <= max || cut.is_empty() {
                return t;
            }
            cut.pop();
        }
    }
    fn make(&self, s: &str, f: Font, w: f32, wrap: bool) -> Text {
        let u: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let l = self.dw.CreateTextLayout(&u, &self.format(f), w.max(1.0), 1.0e5).expect("text layout");
            if wrap {
                let _ = l.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK);
            } else {
                let _ = l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                if let Ok(sign) = self.dw.CreateEllipsisTrimmingSign(&self.format(f)) {
                    let t = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
                    let _ = l.SetTrimming(&t, &sign);
                }
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            let _ = l.GetMetrics(&mut m);
            Text { l, w: m.widthIncludingTrailingWhitespace, h: m.height }
        }
    }
    pub fn width(&self, s: &str, f: Font) -> f32 {
        self.line(s, f, 1.0e4).w
    }
}

pub struct Text {
    l: IDWriteTextLayout,
    pub w: f32,
    pub h: f32,
}
impl Text {
    fn lines(&self) -> Vec<DWRITE_LINE_METRICS> {
        unsafe {
            let mut n = 0;
            let _ = self.l.GetLineMetrics(None, &mut n);
            let mut v = vec![DWRITE_LINE_METRICS::default(); n as usize];
            let _ = self.l.GetLineMetrics(Some(&mut v), &mut n);
            v
        }
    }
    /// X offset of a UTF-16 position.
    pub fn x_of(&self, pos: u32) -> f32 {
        unsafe {
            let (mut x, mut y, mut m) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
            let _ = self.l.HitTestTextPosition(pos, false, &mut x, &mut y, &mut m);
            x
        }
    }
    /// UTF-16 position nearest to an x offset.
    pub fn pos_at(&self, x: f32) -> u32 {
        unsafe {
            let (mut trail, mut inside, mut m) = (BOOL(0), BOOL(0), DWRITE_HIT_TEST_METRICS::default());
            let _ = self.l.HitTestPoint(x, 1.0, &mut trail, &mut inside, &mut m);
            m.textPosition + if trail.as_bool() { m.length } else { 0 }
        }
    }
}

/// A bitmap the size of a window, and the Direct2D target drawing into it.
pub struct Surface {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    #[cfg_attr(not(any(test, feature = "dev")), allow(dead_code))]
    bits: *mut u8,
    pub pw: i32,
    pub ph: i32,
    pub scale: f32,
    rt: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
}

impl Surface {
    pub fn new(g: &Gfx, pw: i32, ph: i32, scale: f32) -> Result<Self> {
        let (pw, ph) = (pw.max(1), ph.max(1));
        unsafe {
            let dc = CreateCompatibleDC(None);
            let bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: pw,
                    biHeight: -ph,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let old = SelectObject(dc, bmp.into());
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
                dpiX: 96.0 * scale,
                dpiY: 96.0 * scale,
                ..Default::default()
            };
            let rt = g.d2d.CreateDCRenderTarget(&props)?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
            let brush = rt.CreateSolidColorBrush(&Color::WHITE.d2d(), None)?;
            Ok(Self { dc, bmp, old, bits: bits.cast(), pw, ph, scale, rt, brush })
        }
    }
    pub fn size(&self) -> (f32, f32) {
        (self.pw as f32 / self.scale, self.ph as f32 / self.scale)
    }
    pub fn begin(&self, bg: Color) {
        unsafe {
            let _ = self.rt.BindDC(self.dc, &RECT { left: 0, top: 0, right: self.pw, bottom: self.ph });
            self.rt.BeginDraw();
            self.rt.Clear(Some(&bg.d2d()));
        }
    }
    pub fn end(&self) {
        unsafe {
            let _ = self.rt.EndDraw(None, None);
        }
    }
    pub fn present(&self, hwnd: HWND) {
        unsafe {
            let dc = GetDC(Some(hwnd));
            let _ = BitBlt(dc, 0, 0, self.pw, self.ph, Some(self.dc), 0, 0, SRCCOPY);
            ReleaseDC(Some(hwnd), dc);
        }
    }
    /// Copy of the pixels (BGRX), for the developer screenshots.
    #[cfg(any(test, feature = "dev"))]
    pub fn pixels(&self) -> Vec<u8> {
        unsafe {
            let _ = GdiFlush();
            let mut v = std::slice::from_raw_parts(self.bits, (self.pw * self.ph * 4) as usize).to_vec();
            v.chunks_exact_mut(4).for_each(|p| p[3] = 255);
            v
        }
    }
    /// Aligns to whole pixels so edges stay crisp at 125% and 150%.
    pub fn snap(&self, v: f32) -> f32 {
        (v * self.scale).round() / self.scale
    }
    fn r(&self, r: Rect) -> D2D_RECT_F {
        D2D_RECT_F { left: self.snap(r.x), top: self.snap(r.y), right: self.snap(r.right()), bottom: self.snap(r.bottom()) }
    }
    pub fn fill(&self, r: Rect, c: Color) {
        unsafe {
            self.brush.SetColor(&c.d2d());
            self.rt.FillRectangle(&self.r(r), &self.brush);
        }
    }
    /// One-pixel outline drawn just inside the rectangle.
    pub fn frame(&self, r: Rect, c: Color) {
        let px = (self.scale.round().max(1.0)) / self.scale;
        let q = self.r(r);
        let r = rect(q.left, q.top, q.right - q.left, q.bottom - q.top);
        self.fill(rect(r.x, r.y, r.w, px), c);
        self.fill(rect(r.x, r.bottom() - px, r.w, px), c);
        self.fill(rect(r.x, r.y, px, r.h), c);
        self.fill(rect(r.right() - px, r.y, px, r.h), c);
    }
    pub fn circle(&self, x: f32, y: f32, radius: f32, c: Color) {
        unsafe {
            self.brush.SetColor(&c.d2d());
            self.rt.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: x, Y: y }, radiusX: radius, radiusY: radius }, &self.brush);
        }
    }
    pub fn ring(&self, x: f32, y: f32, radius: f32, c: Color, width: f32) {
        unsafe {
            self.brush.SetColor(&c.d2d());
            self.rt.DrawEllipse(&D2D1_ELLIPSE { point: Vector2 { X: x, Y: y }, radiusX: radius, radiusY: radius }, &self.brush, width, None);
        }
    }
    pub fn text(&self, t: &Text, x: f32, y: f32, c: Color) {
        unsafe {
            self.brush.SetColor(&c.d2d());
            let at = Vector2 { X: self.snap(x), Y: self.snap(y) };
            self.rt.DrawTextLayout(at, &t.l, &self.brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
        }
    }
    pub fn gradient(&self, r: Rect, stops: &[Color], vertical: bool) {
        unsafe {
            let n = (stops.len() - 1) as f32;
            let s: Vec<_> = stops.iter().enumerate().map(|(i, c)| D2D1_GRADIENT_STOP { position: i as f32 / n, color: c.d2d() }).collect();
            let Ok(col) = self.rt.CreateGradientStopCollection(&s, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) else { return };
            let end = if vertical { Vector2 { X: r.x, Y: r.bottom() } } else { Vector2 { X: r.right(), Y: r.y } };
            let p = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: r.x, Y: r.y }, endPoint: end };
            if let Ok(b) = self.rt.CreateLinearGradientBrush(&p, None, &col) {
                self.rt.FillRectangle(&self.r(r), &b);
            }
        }
    }
    pub fn push_clip(&self, r: Rect) {
        unsafe { self.rt.PushAxisAlignedClip(&self.r(r), D2D1_ANTIALIAS_MODE_ALIASED) }
    }
    pub fn pop_clip(&self) {
        unsafe { self.rt.PopAxisAlignedClip() }
    }
    /// Makes a drawable picture from premultiplied BGRA pixels.
    pub fn picture(&self, w: u32, h: u32, bgra: &[u8]) -> Option<ID2D1Bitmap> {
        unsafe {
            let p = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            self.rt.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(bgra.as_ptr().cast()), w * 4, &p).ok()
        }
    }
    pub fn image(&self, b: &ID2D1Bitmap, r: Rect) {
        unsafe { self.rt.DrawBitmap(b, Some(&self.r(r)), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None) }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_parse_and_round_trip() {
        assert_eq!(Color::parse("#4F5BD5").unwrap().hex(), "#4F5BD5");
        assert_eq!(Color::parse(" #abc ").unwrap().hex(), "#AABBCC");
        assert_eq!(Color::parse("#FF112233").unwrap().hex(), "#112233");
        for bad in ["", "#", "red", "#12345", "#GGGGGG", "#ééé"] {
            assert!(Color::parse(bad).is_none(), "{bad}");
        }
        for h in ["#4F5BD5", "#E5484D", "#F5D90A", "#12A594", "#000000", "#FFFFFF", "#8E4EC6"] {
            let (a, b, c) = Color::parse(h).unwrap().to_hsv();
            assert_eq!(Color::from_hsv(a, b, c).hex(), h);
        }
    }

    #[test]
    fn ink_stays_readable() {
        assert_eq!(Color::parse("#4F5BD5").unwrap().ink(), Color::WHITE);
        assert_ne!(Color::parse("#F5D90A").unwrap().ink(), Color::WHITE);
    }

    #[test]
    fn long_text_is_cut_to_the_line_limit() {
        let g = Gfx::new().unwrap();
        let long = "The quick brown fox jumps over the lazy dog. ".repeat(20);
        let one = g.para("x", Font::Body, 200.0).h;
        let t = g.para_lines(&long, Font::Body, 200.0, 3);
        assert!((t.h - one * 3.0).abs() < 1.0);
        assert!(g.para_lines(&"W".repeat(500), Font::Body, 200.0, 3).h < one * 3.5);
    }
}
