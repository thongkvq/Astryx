//! `ImageChops`: multiply, lighter, darker, subtract, add, screen.
//!
//! Khop Pillow 11.1 (`src/libImaging/Chops.c`):
//! - multiply = `(a * b) / 255` (chia nguyen, cat);
//! - screen = `255 - ((255 - a) * (255 - b)) / 255`;
//! - lighter = max, darker = min;
//! - add = `(a + b) / scale + offset`, subtract = `(a - b) / scale + offset`,
//!   tinh float (f32) roi cat ve int (truncate ve 0), kep 0..255.
//! Khac kieu -> ValueError ("images do not match"); khac kich thuoc khong
//! loi, ket qua lay vung giao (min rong, min cao) giong `create()` cua C.
use super::{Error, Image, Result};

/// Kiem tra 2 anh: cung mode, tra (w, h, kenh) cua vung giao.
fn pair_size(a: &Image, b: &Image) -> Result<(usize, usize, usize)> {
    if a.mode() != b.mode() {
        return Err(Error::Mismatch);
    }
    let w = a.width().min(b.width()) as usize;
    let h = a.height().min(b.height()) as usize;
    Ok((w, h, a.channels()))
}

/// Ap ham `f(a, b) -> u8` tren tung kenh cua vung giao.
fn map2<F>(a: &Image, b: &Image, f: F) -> Result<Image>
where
    F: Fn(u8, u8) -> u8,
{
    let (w, h, ch) = pair_size(a, b)?;
    let aw = a.width() as usize;
    let bw = b.width() as usize;
    let ad = a.data();
    let bd = b.data();
    let mut data = vec![0u8; w * h * ch];
    for y in 0..h {
        for x in 0..w {
            let ai = (y * aw + x) * ch;
            let bi = (y * bw + x) * ch;
            let oi = (y * w + x) * ch;
            for c in 0..ch {
                data[oi + c] = f(ad[ai + c], bd[bi + c]);
            }
        }
    }
    Image::from_raw(a.mode(), w as u32, h as u32, data)
}

pub fn multiply(a: &Image, b: &Image) -> Result<Image> {
    map2(a, b, |x, y| ((x as u32 * y as u32) / 255) as u8)
}

pub fn lighter(a: &Image, b: &Image) -> Result<Image> {
    map2(a, b, |x, y| x.max(y))
}

pub fn darker(a: &Image, b: &Image) -> Result<Image> {
    map2(a, b, |x, y| x.min(y))
}

pub fn screen(a: &Image, b: &Image) -> Result<Image> {
    map2(a, b, |x, y| {
        let inv = (255u32 - x as u32) * (255u32 - y as u32) / 255;
        (255u32 - inv) as u8
    })
}

/// Cat ve int (truncate ve 0) roi kep 0..255 nhu macro CHOP cua Pillow.
fn clip_chop(v: f32) -> u8 {
    if v <= 0.0 {
        return 0;
    }
    if v >= 255.0 {
        return 255;
    }
    // v trong (0, 255): C ep float -> int cat ve 0.
    v as i32 as u8
}

pub fn add(a: &Image, b: &Image, scale: f64, offset: f64) -> Result<Image> {
    let scale = scale as f32;
    let offset = offset as f32;
    map2(a, b, move |x, y| {
        clip_chop((x as f32 + y as f32) / scale + offset)
    })
}

pub fn subtract(a: &Image, b: &Image, scale: f64, offset: f64) -> Result<Image> {
    let scale = scale as f32;
    let offset = offset as f32;
    map2(a, b, move |x, y| {
        clip_chop((x as f32 - y as f32) / scale + offset)
    })
}
