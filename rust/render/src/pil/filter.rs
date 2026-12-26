//! `ImageFilter.GaussianBlur` va `ImageFilter.MaxFilter`.
//!
//! Mo phong dung Pillow 11.1: GaussianBlur la 3 luot box blur mo rong
//! (`ImagingGaussianBlur` -> `ImagingBoxBlur` voi `passes = 3`), dung so
//! nguyen 24 bit (ww/fw) va lam tron `(bulk + (1 << 23)) >> 24`.
use super::{Error, Image, Result};

/// Ban kinh box blur ma Pillow tinh tu sigma Gaussian (`_gaussian_blur_radius`).
/// Tinh bang f32 giong C de khop tung buoc lam tron.
fn gaussian_radius(radius: f32) -> f32 {
    let passes = 3.0f32;
    let sigma2 = radius * radius / passes;
    // sqrt lam o double (hang so 12.0/1.0 la double trong C) roi ep ve float.
    let box_len = (12.0f64 * sigma2 as f64 + 1.0f64).sqrt() as f32;
    // floor cung tinh o double nhu C.
    let l = ((box_len as f64 - 1.0f64) / 2.0f64).floor() as f32;
    let num = (2.0f32 * l + 1.0f32) * (l * (l + 1.0f32) - 3.0f32 * sigma2);
    let den = 6.0f32 * (sigma2 - (l + 1.0f32) * (l + 1.0f32));
    let a = num / den;
    l + a
}

/// Mot luot box blur tren mot hang/giong cua mot kenh (giong
/// `ImagingLineBoxBlur8`). So hoc u32 co tran dung kieu unsigned cua C.
fn box_blur_line(vals: &[u8], r: f32) -> Vec<u8> {
    let n = vals.len();
    if n == 0 {
        return Vec::new();
    }
    // C: int radius = (int)floatRadius; (cat ve 0).
    let radius = r as i64;
    // ww = (UINT32)(1 << 24) / (floatRadius * 2 + 1), chia float roi cat.
    let ww = ((1u32 << 24) as f32 / (r * 2.0f32 + 1.0f32)) as u32;
    // fw = ((1 << 24) - (radius * 2 + 1) * ww) / 2 (u32, tran theo C).
    let width_odd = (radius as u32).wrapping_mul(2).wrapping_add(1);
    let fw = (1u32 << 24)
        .wrapping_sub(width_odd.wrapping_mul(ww))
        / 2;

    let radius_plus_one = radius.saturating_add(1);
    let edge_a = if radius_plus_one < n as i64 {
        radius_plus_one as usize
    } else {
        n
    };
    let edge_b = if (n as i64) - radius - 1 > 0 {
        ((n as i64) - radius - 1) as usize
    } else {
        0
    };
    let lastx = n - 1;

    let save = |acc: u32, left: usize, right: usize| -> u8 {
        let bulk = acc
            .wrapping_mul(ww)
            .wrapping_add((vals[left] as u32 + vals[right] as u32).wrapping_mul(fw));
        ((bulk.wrapping_add(1u32 << 23)) >> 24) as u8
    };

    let mut acc = (vals[0] as u32).wrapping_mul(radius_plus_one as u32);
    for x in 0..edge_a.saturating_sub(1) {
        acc = acc.wrapping_add(vals[x] as u32);
    }
    // C: acc += lineIn[lastx] * (radius - edgeA + 1); co the am -> tran u32.
    let tail_factor = radius.wrapping_sub(edge_a as i64).wrapping_add(1);
    let tail = (vals[lastx] as i64).wrapping_mul(tail_factor);
    acc = acc.wrapping_add(tail as u32);

    let mut out = vec![0u8; n];
    if edge_a <= edge_b {
        for x in 0..edge_a {
            let add = (x as i64 + radius) as usize;
            acc = acc
                .wrapping_add(vals[add] as u32)
                .wrapping_sub(vals[0] as u32);
            out[x] = save(acc, 0, add + 1);
        }
        for x in edge_a..edge_b {
            let sub = (x as i64 - radius - 1) as usize;
            let add = (x as i64 + radius) as usize;
            acc = acc
                .wrapping_add(vals[add] as u32)
                .wrapping_sub(vals[sub] as u32);
            out[x] = save(acc, sub, add + 1);
        }
        for x in edge_b..=lastx {
            let sub = (x as i64 - radius - 1) as usize;
            acc = acc
                .wrapping_add(vals[lastx] as u32)
                .wrapping_sub(vals[sub] as u32);
            out[x] = save(acc, sub, lastx);
        }
    } else {
        for x in 0..edge_b {
            let add = (x as i64 + radius) as usize;
            acc = acc
                .wrapping_add(vals[add] as u32)
                .wrapping_sub(vals[0] as u32);
            out[x] = save(acc, 0, add + 1);
        }
        for x in edge_b..edge_a {
            acc = acc
                .wrapping_add(vals[lastx] as u32)
                .wrapping_sub(vals[0] as u32);
            out[x] = save(acc, 0, lastx);
        }
        for x in edge_a..=lastx {
            let sub = (x as i64 - radius - 1) as usize;
            acc = acc
                .wrapping_add(vals[lastx] as u32)
                .wrapping_sub(vals[sub] as u32);
            out[x] = save(acc, sub, lastx);
        }
    }
    out
}

/// Ap box blur theo mot truc cho toan anh (moi kenh doc lap).
fn box_blur_axis(data: &[u8], w: usize, h: usize, ch: usize, r: f32, horizontal: bool) -> Vec<u8> {
    let mut out = vec![0u8; data.len()];
    if horizontal {
        for y in 0..h {
            for c in 0..ch {
                let mut line = Vec::with_capacity(w);
                for x in 0..w {
                    line.push(data[(y * w + x) * ch + c]);
                }
                let res = box_blur_line(&line, r);
                for x in 0..w {
                    out[(y * w + x) * ch + c] = res[x];
                }
            }
        }
    } else {
        for x in 0..w {
            for c in 0..ch {
                let mut line = Vec::with_capacity(h);
                for y in 0..h {
                    line.push(data[(y * w + x) * ch + c]);
                }
                let res = box_blur_line(&line, r);
                for y in 0..h {
                    out[(y * w + x) * ch + c] = res[y];
                }
            }
        }
    }
    out
}

/// `ImageFilter.GaussianBlur(radius)`: ba luot box blur mo rong theo Pillow.
pub fn gaussian_blur(image: &Image, radius_x: f64, radius_y: f64) -> Result<Image> {
    if !radius_x.is_finite() || !radius_y.is_finite() {
        return Err(Error::Invalid("gaussian_blur: ban kinh khong hop le"));
    }
    if image.is_empty() {
        return Ok(image.clone());
    }
    let rx = radius_x as f32;
    let ry = radius_y as f32;
    if !rx.is_finite() || !ry.is_finite() {
        return Err(Error::Invalid("gaussian_blur: ban kinh khong hop le"));
    }
    // ImageFilter.GaussianBlur: xy == (0, 0) tra ban sao.
    if rx == 0.0 && ry == 0.0 {
        return Ok(image.clone());
    }
    let rx = gaussian_radius(rx);
    let ry = gaussian_radius(ry);
    if !rx.is_finite() || !ry.is_finite() {
        return Err(Error::Invalid("gaussian_blur: ban kinh qua lon"));
    }
    let mode = image.mode();
    let w = image.width() as usize;
    let h = image.height() as usize;
    let ch = image.channels();
    let mut cur = image.data().to_vec();
    if rx != 0.0 {
        for _ in 0..3 {
            cur = box_blur_axis(&cur, w, h, ch, rx, true);
        }
    }
    if ry != 0.0 {
        for _ in 0..3 {
            cur = box_blur_axis(&cur, w, h, ch, ry, false);
        }
    }
    Image::from_raw(mode, w as u32, h as u32, cur)
}

/// `ImageFilter.MaxFilter(size)`: lay max trong cua so `size` x `size`.
///
/// Pillow: RankFilter.filter -> expand(size // 2) (lap canh) roi rankfilter
/// voi rank = size * size - 1. Size chan bi C tu choi ("bad filter size").
pub fn max_filter(image: &Image, size: u32) -> Result<Image> {
    if size % 2 == 0 {
        return Err(Error::Invalid("max_filter: size phai la so le"));
    }
    // C ImagingRankFilter: size > INT_MAX / (size * sizeof(FLOAT32)) -> ValueError.
    let sq = (size as u64).saturating_mul(size as u64);
    if sq > (i32::MAX as u64) / 4 {
        return Err(Error::Invalid("max_filter: size qua lon"));
    }
    if image.is_empty() {
        return Ok(image.clone());
    }
    let mode = image.mode();
    let w = image.width() as usize;
    let h = image.height() as usize;
    let ch = image.channels();
    let m = (size / 2) as i64;
    // Offset vuot qua bien bi lap lai; gioi han lai cho chi phi khong phu thuoc size.
    let mx = m.min(w as i64 - 1);
    let my = m.min(h as i64 - 1);
    let src = image.data();

    // Loc max tach 2 truc (ket qua giong cua so vuong quet canh lap).
    let mut tmp = vec![0u8; src.len()];
    for y in 0..h {
        for x in 0..w {
            for c in 0..ch {
                let mut best = 0u8;
                for d in -mx..=mx {
                    let xx = (x as i64 + d).clamp(0, w as i64 - 1) as usize;
                    let v = src[(y * w + xx) * ch + c];
                    if v > best {
                        best = v;
                    }
                }
                tmp[(y * w + x) * ch + c] = best;
            }
        }
    }
    let mut out = vec![0u8; src.len()];
    for y in 0..h {
        for x in 0..w {
            for c in 0..ch {
                let mut best = 0u8;
                for d in -my..=my {
                    let yy = (y as i64 + d).clamp(0, h as i64 - 1) as usize;
                    let v = tmp[(yy * w + x) * ch + c];
                    if v > best {
                        best = v;
                    }
                }
                out[(y * w + x) * ch + c] = best;
            }
        }
    }
    Image::from_raw(mode, w as u32, h as u32, out)
}
