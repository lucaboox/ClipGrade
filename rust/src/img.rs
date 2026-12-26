//! Image decoding and encoding with the codecs built into Windows (WIC).

use sha2::{Digest, Sha256};
use windows::core::*;
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::*;
use windows::Win32::System::Com::*;

/// Pixels as BGRA, top row first.
pub struct Pixels {
    pub w: u32,
    pub h: u32,
    pub data: Vec<u8>,
}

fn factory() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

fn frame_from_bytes(f: &IWICImagingFactory, bytes: &[u8]) -> Result<IWICBitmapFrameDecode> {
    unsafe {
        let s = f.CreateStream()?;
        s.InitializeFromMemory(bytes)?;
        f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)
    }
}
fn frame_from_file(f: &IWICImagingFactory, path: &str) -> Result<IWICBitmapFrameDecode> {
    unsafe { f.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?.GetFrame(0) }
}

/// Largest size that fits the box without enlarging.
pub fn fit(w: u32, h: u32, mw: f32, mh: f32) -> (f32, f32) {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let k = (mw / w).min(mh / h).min(1.0);
    ((w * k).max(1.0), (h * k).max(1.0))
}

fn pixels(f: &IWICImagingFactory, src: &IWICBitmapSource, format: &GUID) -> Result<Pixels> {
    unsafe {
        let c = f.CreateFormatConverter()?;
        c.Initialize(src, format, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let (mut w, mut h) = (0, 0);
        c.GetSize(&mut w, &mut h)?;
        let mut data = vec![0u8; w as usize * h as usize * 4];
        c.CopyPixels(std::ptr::null(), w * 4, &mut data)?;
        Ok(Pixels { w, h, data })
    }
}

/// Decodes a file scaled down to fit the box, ready for drawing (premultiplied).
pub fn thumbnail(path: &str, mw: f32, mh: f32) -> Result<Pixels> {
    unsafe {
        let f = factory()?;
        let frame = frame_from_file(&f, path)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        let (tw, th) = fit(w, h, mw, mh);
        let s = f.CreateBitmapScaler()?;
        s.Initialize(&frame, tw.round() as u32, th.round() as u32, WICBitmapInterpolationModeFant)?;
        pixels(&f, &s.cast()?, &GUID_WICPixelFormat32bppPBGRA)
    }
}

/// Decodes a whole file with straight alpha, for putting on the clipboard.
pub fn decode(path: &str) -> Result<Pixels> {
    let f = factory()?;
    pixels(&f, &frame_from_file(&f, path)?.cast()?, &GUID_WICPixelFormat32bppBGRA)
}

pub enum Source {
    /// An encoded image (PNG from the clipboard).
    Encoded(Vec<u8>),
    /// A device-independent bitmap from the clipboard.
    Dib(Vec<u8>),
    File(String),
}

/// Turns any source into PNG bytes plus a hash of the picture for spotting repeats.
pub fn to_png(src: &Source) -> Option<(Vec<u8>, String)> {
    let f = factory().ok()?;
    let file;
    let frame = match src {
        Source::Encoded(b) => frame_from_bytes(&f, b).ok()?,
        Source::Dib(b) => {
            file = dib_to_bmp(b)?;
            frame_from_bytes(&f, &file).ok()?
        }
        Source::File(p) => frame_from_file(&f, p).ok()?,
    };
    let png = match src {
        Source::Encoded(b) if b.starts_with(b"\x89PNG") => b.clone(),
        _ => encode(&f, &frame.cast().ok()?).ok()?,
    };
    let hash = Sha256::digest(&png).iter().map(|b| format!("{b:02X}")).collect();
    Some((png, hash))
}

fn encode(f: &IWICImagingFactory, src: &IWICBitmapSource) -> Result<Vec<u8>> {
    unsafe {
        let s = CreateStreamOnHGlobal(Default::default(), true)?;
        let e = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        e.Initialize(&s, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        e.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.unwrap();
        frame.Initialize(None)?;
        frame.WriteSource(src, std::ptr::null())?;
        frame.Commit()?;
        e.Commit()?;
        read_all(&s)
    }
}
fn read_all(s: &IStream) -> Result<Vec<u8>> {
    unsafe {
        let mut st = STATSTG::default();
        s.Stat(&mut st, STATFLAG_NONAME)?;
        s.Seek(0, STREAM_SEEK_SET, None)?;
        let mut v = vec![0u8; st.cbSize as usize];
        let mut n = 0;
        s.Read(v.as_mut_ptr().cast(), v.len() as u32, Some(&mut n)).ok()?;
        v.truncate(n as usize);
        Ok(v)
    }
}
#[cfg(any(test, feature = "dev"))]
pub fn encode_bgra(w: u32, h: u32, data: &[u8]) -> Vec<u8> {
    unsafe {
        let f = factory().unwrap();
        let b = f.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppBGRA, w * 4, data).unwrap();
        encode(&f, &b.cast().unwrap()).unwrap()
    }
}

/// Puts the missing file header in front of a clipboard DIB so WIC can read it.
fn dib_to_bmp(d: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |i: usize| Some(u32::from_le_bytes(d.get(i..i + 4)?.try_into().ok()?));
    let u16_at = |i: usize| Some(u16::from_le_bytes(d.get(i..i + 2)?.try_into().ok()?));
    let header = u32_at(0)?;
    if header < 40 {
        return None;
    }
    let (bpp, compression, used) = (u16_at(14)?, u32_at(16)?, u32_at(32)?);
    let masks = if header == 40 { [0, 0, 0, 12, 0, 0, 16].get(compression as usize).copied().unwrap_or(0) } else { 0 };
    let palette = if used > 0 { used } else if bpp <= 8 { 1u32 << bpp } else { 0 };
    let offset = 14u32.checked_add(header)?.checked_add(masks)?.checked_add(palette.checked_mul(4)?)?;
    let mut v = Vec::with_capacity(d.len() + 14);
    v.extend(b"BM");
    v.extend((d.len() as u32 + 14).to_le_bytes());
    v.extend([0; 4]);
    v.extend(offset.to_le_bytes());
    v.extend(d);
    Some(v)
}

/// A 24-bit DIB on white, understood by every program that accepts pictures.
pub fn to_dib(p: &Pixels) -> Vec<u8> {
    let row = (p.w as usize * 3 + 3) & !3;
    let mut v = Vec::with_capacity(40 + row * p.h as usize);
    v.extend(40u32.to_le_bytes());
    v.extend(p.w.to_le_bytes());
    v.extend(p.h.to_le_bytes());
    v.extend(1u16.to_le_bytes());
    v.extend(24u16.to_le_bytes());
    v.extend(0u32.to_le_bytes());
    v.extend(((row * p.h as usize) as u32).to_le_bytes());
    v.extend([0; 16]);
    for line in p.data.chunks_exact(p.w as usize * 4).rev() {
        let start = v.len();
        for px in line.chunks_exact(4) {
            let a = px[3] as u32;
            v.extend(px[..3].iter().map(|&c| ((c as u32 * a + 255 * (255 - a) + 127) / 255) as u8));
        }
        v.resize(start + row, 0);
    }
    v
}
