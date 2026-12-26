//! `Image.resize`: hai luot (ngang/doc) voi he so nguyen nhu Pillow Resample.c.
//!
//! Cac chi tiet bam theo Pillow 11.1.0:
//! - he so co dinh 22 bit (`PRECISION_BITS = 32 - 8 - 2`), lam tron
//!   `(int)(v*2^22 + 0.5)` (am thi `-0.5`, cat ve 0);
//! - tich luy int32/64 bat dau tu `1 << 21`, clip ve [0, 255] sau khi >> 22;
//! - box la float32 (C `float box[4]`) nen phai cat f64 -> f32 truoc khi tinh;
//! - RGBA (tru NEAREST) duoc nhan alpha truoc (`MULDIV255`), chia alpha sau
//!   (`CLIP8(255*c/a)`), giong `Image.resize` chuyen RGBA -> RGBa -> RGBA.
use super::{Error, Image, Mode, Result};

/// Bo loc lay mau (giong `Image.Resampling`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resample {
    Nearest,
    Box,
    Bilinear,
    Bicubic,
    Lanczos,
}

/// So bit phan so cua he so (32 - 8 - 2).
const PRECISION_BITS: u32 = 22;
/// 1 << PRECISION_BITS.
const PRECISION_SCALE: f64 = (1u32 << PRECISION_BITS) as f64;

impl Image {
    /// `Image.resize((width, height), resample)` khong co box/reducing_gap.
    pub fn resize(&self, width: u32, height: u32, resample: Resample) -> Result<Image> {
        let w = self.width() as f64;
        let h = self.height() as f64;
        resize_box(self, width, height, resample, 0.0, 0.0, w, h)
    }
}

/// Nhu `Image.resize(size, resample, box=(left, top, right, bottom))`.
pub fn resize_box(
    image: &Image,
    width: u32,
    height: u32,
    resample: Resample,
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
) -> Result<Image> {
    // check_size: > MAX_PIXELS -> loi (parity da check truoc, van check lai).
    let (w, h) = Image::check_size(width as i64, height as i64)?;
    // _resize.c: xsize < 1 || ysize < 1 -> ValueError.
    if w == 0 || h == 0 {
        return Err(Error::Size);
    }
    // C nhan box qua "(ffff)": cat ve float32.
    let b = [left as f32, top as f32, right as f32, bottom as f32];
    // _resize.c: box[0] < 0 || box[1] < 0.
    if b[0] < 0.0 || b[1] < 0.0 {
        return Err(Error::Invalid("box offset am"));
    }
    // _resize.c: box[2] > xsize || box[3] > ysize.
    if b[2] > image.width() as f32 || b[3] > image.height() as f32 {
        return Err(Error::Invalid("box vuot anh"));
    }
    // _resize.c: box[2] - box[0] < 0 || box[3] - box[1] < 0.
    if b[2] - b[0] < 0.0 || b[3] - b[1] < 0.0 {
        return Err(Error::Invalid("box rong"));
    }
    // Image.py: self.size == size and box == (0, 0) + self.size -> copy.
    // So sanh tren box goc (double) nhu Python, truoc khi cat float32.
    if image.width() == w
        && image.height() == h
        && left == 0.0
        && top == 0.0
        && right == image.width() as f64
        && bottom == image.height() as f64
    {
        return Ok(image.clone());
    }
    // Image.py: mode RGBA va resample != NEAREST -> chuyen RGBa (nhan alpha),
    // resize, roi chuyen lai RGBA (chia alpha).
    if image.mode() == Mode::Rgba && resample != Resample::Nearest {
        let mut pre = image.data().to_vec();
        premultiply_rgba(&mut pre);
        let premul = Image::from_raw(Mode::Rgba, image.width(), image.height(), pre)?;
        let out = resample_core(&premul, w, h, resample, b)?;
        let mut data = out.into_data();
        unpremultiply_rgba(&mut data);
        return Image::from_raw(Mode::Rgba, w, h, data);
    }
    resample_core(image, w, h, resample, b)
}

/// `rgbA2rgba` cua Pillow: c = MULDIV255(c, a) = round(c*a/255) theo macro.
fn muldiv255(a: u32, b: u32) -> u32 {
    let tmp = a * b + 128;
    ((tmp >> 8) + tmp) >> 8
}

fn premultiply_rgba(data: &mut [u8]) {
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as u32;
        px[0] = muldiv255(px[0] as u32, a) as u8;
        px[1] = muldiv255(px[1] as u32, a) as u8;
        px[2] = muldiv255(px[2] as u32, a) as u8;
    }
}

/// `rgba2rgbA` cua Pillow: a == 255 hoac a == 0 thi giu nguyen, nguoc lai
/// CLIP8(255 * c / a) voi phep chia nguyen.
fn unpremultiply_rgba(data: &mut [u8]) {
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a != 255 && a != 0 {
            for c in 0..3 {
                let v = (255 * px[c] as u32) / a;
                px[c] = if v > 255 { 255 } else { v as u8 };
            }
        }
    }
}

/// Ham loc cua Pillow (Resample.c).
fn filter_value(f: Resample, x: f64) -> f64 {
    match f {
        Resample::Nearest => 0.0,
        // box_filter: -0.5 < x <= 0.5 (bat doi xung).
        Resample::Box => {
            if x > -0.5 && x <= 0.5 {
                1.0
            } else {
                0.0
            }
        }
        // bilinear_filter: abs(x), |x| < 1.
        Resample::Bilinear => {
            let x = x.abs();
            if x < 1.0 {
                1.0 - x
            } else {
                0.0
            }
        }
        // bicubic_filter: abs(x), a = -0.5.
        Resample::Bicubic => {
            let x = x.abs();
            let a = -0.5f64;
            if x < 1.0 {
                ((a + 2.0) * x - (a + 3.0)) * x * x + 1.0
            } else if x < 2.0 {
                (((x - 5.0) * x + 8.0) * x - 4.0) * a
            } else {
                0.0
            }
        }
        // lanczos_filter: -3 <= x < 3, sinc(x) * sinc(x / 3).
        Resample::Lanczos => {
            if x >= -3.0 && x < 3.0 {
                sinc(x) * sinc(x / 3.0)
            } else {
                0.0
            }
        }
    }
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        return 1.0;
    }
    let x = x * std::f64::consts::PI;
    x.sin() / x
}

fn support_of(f: Resample) -> f64 {
    match f {
        Resample::Nearest => 0.0,
        Resample::Box => 0.5,
        Resample::Bilinear => 1.0,
        Resample::Bicubic => 2.0,
        Resample::Lanczos => 3.0,
    }
}

/// He so da luong tu hoa + cua so nguon cho tung diem ra.
struct Coeffs {
    k: Vec<i32>,
    bounds: Vec<(i32, i32)>,
    ksize: usize,
}

/// Giong `precompute_coeffs` + `normalize_coeffs_8bpc` cua Resample.c.
/// `in0`/`in1` la float32 (nhu tham so C).
fn precompute_coeffs(
    in_size: usize,
    in0: f32,
    in1: f32,
    out_size: usize,
    filter: Resample,
) -> Coeffs {
    // C: scale = (double)(in1 - in0) / outSize; phep tru la float32.
    let scale = ((in1 - in0) as f64) / out_size as f64;
    let filterscale = if scale < 1.0 { 1.0 } else { scale };
    let support = support_of(filter) * filterscale;
    // ksize = (int)ceil(support) * 2 + 1
    let ksize = ((support.ceil() as i64) * 2 + 1).max(1) as usize;
    let mut kk = vec![0i32; out_size * ksize];
    let mut bounds = Vec::with_capacity(out_size);
    let ss = 1.0 / filterscale;
    let mut pre = vec![0.0f64; ksize];
    for xx in 0..out_size {
        // center = in0 + (xx + 0.5) * scale (double).
        let center = in0 as f64 + (xx as f64 + 0.5) * scale;
        // (int) cat ve 0; xmin clamp duoi 0, xmax clamp tren inSize.
        let mut xmin = (center - support + 0.5) as i32;
        if xmin < 0 {
            xmin = 0;
        }
        let mut xmax = (center + support + 0.5) as i32;
        if xmax > in_size as i32 {
            xmax = in_size as i32;
        }
        let count = xmax - xmin;
        pre.fill(0.0);
        let mut ww = 0.0f64;
        if count > 0 {
            for t in 0..count as usize {
                let w =
                    filter_value(filter, (((t as i32 + xmin) as f64) - center + 0.5) * ss);
                pre[t] = w;
                ww += w;
            }
            if ww != 0.0 {
                for t in 0..count as usize {
                    pre[t] /= ww;
                }
            }
        }
        let base = xx * ksize;
        for t in 0..ksize {
            let v = pre[t] * PRECISION_SCALE;
            // normalize_coeffs_8bpc: am thi (int)(-0.5 + v), khac thi (int)(0.5 + v).
            kk[base + t] = if pre[t] < 0.0 {
                (-0.5 + v) as i32
            } else {
                (0.5 + v) as i32
            };
        }
        bounds.push((xmin, count));
    }
    Coeffs {
        k: kk,
        bounds,
        ksize,
    }
}

/// clip8: in >> 22, clip [0, 255] (bang lookup cua Pillow).
#[inline]
fn clip8(acc: i64) -> u8 {
    let v = acc >> PRECISION_BITS;
    if v <= 0 {
        0
    } else if v >= 255 {
        255
    } else {
        v as u8
    }
}

/// Luot ngang 8bpc: src (sw x sh) -> out (ow x sh).
fn pass_horizontal(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    channels: usize,
    out_w: usize,
    c: &Coeffs,
) -> Vec<u8> {
    let mut out = vec![0u8; out_w * src_h * channels];
    for yy in 0..src_h {
        let srow = yy * src_w * channels;
        let orow = yy * out_w * channels;
        for xx in 0..out_w {
            let (xmin, count) = c.bounds[xx];
            let count = if count > 0 { count as usize } else { 0 };
            let xmin = xmin.max(0) as usize;
            let kb = &c.k[xx * c.ksize..xx * c.ksize + count];
            for ch in 0..channels {
                let mut acc: i64 = 1i64 << (PRECISION_BITS - 1);
                for t in 0..count {
                    let px = src[srow + (xmin + t) * channels + ch] as i64;
                    acc += px * kb[t] as i64;
                }
                out[orow + xx * channels + ch] = clip8(acc);
            }
        }
    }
    out
}

/// Luot doc 8bpc: src (w x sh) -> out (w x oh).
fn pass_vertical(
    src: &[u8],
    width: usize,
    channels: usize,
    out_h: usize,
    c: &Coeffs,
) -> Vec<u8> {
    let mut out = vec![0u8; width * out_h * channels];
    for yy in 0..out_h {
        let (ymin, count) = c.bounds[yy];
        let count = if count > 0 { count as usize } else { 0 };
        let ymin = ymin.max(0) as usize;
        let kb = &c.k[yy * c.ksize..yy * c.ksize + count];
        for xx in 0..width {
            for ch in 0..channels {
                let mut acc: i64 = 1i64 << (PRECISION_BITS - 1);
                for t in 0..count {
                    let px = src[((ymin + t) * width + xx) * channels + ch] as i64;
                    acc += px * kb[t] as i64;
                }
                out[(yy * width + xx) * channels + ch] = clip8(acc);
            }
        }
    }
    out
}

/// COORD trong Geometry.c: v < 0 -> -1, nguoc lai cat ve int.
fn coord(v: f64) -> i32 {
    if v < 0.0 {
        -1
    } else {
        v as i32
    }
}

/// NEAREST: ImagingScaleAffine voi DDA cong don double.
fn nearest_impl(
    src: &[u8],
    sw: usize,
    sh: usize,
    ch: usize,
    ow: usize,
    oh: usize,
    b: [f32; 4],
) -> Vec<u8> {
    // a[0] = (double)(box[2] - box[0]) / xsize (tru float32).
    let scale_x = ((b[2] - b[0]) as f64) / ow as f64;
    let scale_y = ((b[3] - b[1]) as f64) / oh as f64;
    let mut xo = b[0] as f64 + scale_x * 0.5;
    let mut xintab = vec![-1i32; ow];
    let mut xmin = ow;
    let mut xmax = 0usize;
    for x in 0..ow {
        let xin = coord(xo);
        if xin >= 0 && (xin as usize) < sw {
            xmax = x + 1;
            if x < xmin {
                xmin = x;
            }
            xintab[x] = xin;
        }
        xo += scale_x;
    }
    let mut out = vec![0u8; ow * oh * ch];
    let mut yo = b[1] as f64 + scale_y * 0.5;
    for y in 0..oh {
        let yi = coord(yo);
        if yi >= 0 && (yi as usize) < sh && xmin < xmax {
            let srow = (yi as usize) * sw * ch;
            let orow = y * ow * ch;
            for x in xmin..xmax {
                let xi = xintab[x];
                if xi < 0 || xi as usize >= sw {
                    continue;
                }
                let so = srow + xi as usize * ch;
                let oo = orow + x * ch;
                out[oo..oo + ch].copy_from_slice(&src[so..so + ch]);
            }
        }
        yo += scale_y;
    }
    out
}

/// Cat anh giong ImagingCrop (chi goi khi box la so nguyen va khop kich thuoc).
fn crop_img(image: &Image, x0: i32, y0: i32, x1: i32, y1: i32) -> Result<Image> {
    let sw = image.width() as i64;
    let sh = image.height() as i64;
    let ch = image.channels();
    if x0 < 0 || y0 < 0 || x1 > sw as i32 || y1 > sh as i32 || x1 < x0 || y1 < y0 {
        return Err(Error::Invalid("crop"));
    }
    let cw = (x1 - x0) as usize;
    let chh = (y1 - y0) as usize;
    let mut out = Vec::with_capacity(cw * chh * ch);
    for y in y0..y1 {
        let start = ((y as usize) * (sw as usize) + x0 as usize) * ch;
        out.extend_from_slice(&image.data()[start..start + cw * ch]);
    }
    Image::from_raw(image.mode(), cw as u32, chh as u32, out)
}

/// Loi core: crop / NEAREST / hai luot loc + thu tu `_resize` -> `ImagingResample`.
fn resample_core(
    image: &Image,
    out_w: u32,
    out_h: u32,
    resample: Resample,
    b: [f32; 4],
) -> Result<Image> {
    let src_w = image.width() as usize;
    let src_h = image.height() as usize;
    let ow = out_w as usize;
    let oh = out_h as usize;
    let ch = image.channels();
    let mode = image.mode();

    // _resize.c: neu box nguyen va kich thuoc box == kich thuoc ra -> ImagingCrop.
    if b[0] - (b[0] as i32 as f32) == 0.0
        && b[1] - (b[1] as i32 as f32) == 0.0
        && (b[2] - b[0]) == ow as f32
        && (b[3] - b[1]) == oh as f32
    {
        return crop_img(image, b[0] as i32, b[1] as i32, b[2] as i32, b[3] as i32);
    }

    if resample == Resample::Nearest {
        let data = nearest_impl(image.data(), src_w, src_h, ch, ow, oh, b);
        return Image::from_raw(mode, out_w, out_h, data);
    }

    // ImagingResampleInner: co can luot ngang/doc khong.
    let need_h = ow != src_w || b[0] != 0.0 || b[2] != src_w as f32;
    let need_v = oh != src_h || b[1] != 0.0 || b[3] != src_h as f32;
    if !need_h && !need_v {
        return Ok(image.clone());
    }

    let (tmp_w, temp): (usize, Vec<u8>) = if need_h {
        let c = precompute_coeffs(src_w, b[0], b[2], ow, resample);
        (ow, pass_horizontal(image.data(), src_w, src_h, ch, ow, &c))
    } else {
        (src_w, image.data().to_vec())
    };

    if need_v {
        let c = precompute_coeffs(src_h, b[1], b[3], oh, resample);
        let data = pass_vertical(&temp, tmp_w, ch, oh, &c);
        Image::from_raw(mode, out_w, out_h, data)
    } else {
        // need_v false => oh == src_h, chieu cao temp khop.
        Image::from_raw(mode, tmp_w as u32, oh as u32, temp)
    }
}
