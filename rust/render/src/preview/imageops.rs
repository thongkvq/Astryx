//! Phep xu ly anh kiểu Pillow can cho anh xem truoc:
//! `prepare_image`, `fit_image`, xoay, thu nho (thumbnail/reduce),
//! autocontrast cutoff tuple, RGB565.

use std::fs;
use std::path::Path;

use crate::pil::core::{Box as PBox, PasteSrc, Transpose};
use crate::pil::resample::{self, Resample};
use crate::pil::{self, Color, Image, Mode};

use super::{pil_err, PreviewError};

pub(crate) fn decode_file(path: &Path) -> Result<(Image, Option<u16>), PreviewError> {
    let data = fs::read(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            PreviewError::NotFound(format!("{}", path.display()))
        } else {
            PreviewError::Io(format!("{}: {e}", path.display()))
        }
    })?;
    let dec = pil::io::decode_exif(&data).map_err(pil_err)?;
    Ok((dec.image, dec.orientation))
}

pub(crate) fn decode_file_plain(path: &Path) -> Result<Image, PreviewError> {
    let data = fs::read(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            PreviewError::NotFound(format!("{}", path.display()))
        } else {
            PreviewError::Io(format!("{}: {e}", path.display()))
        }
    })?;
    pil::io::decode(&data).map_err(pil_err)
}


/// `ImageOps.exif_transpose` + chuyen ve RGB (nen den cho alpha) nhu
/// `rog_lcd.prepare_image` / `aorus_gpu.fit_image`.
fn flatten_to_rgb(img: &Image, orientation: Option<u16>, bg: [u8; 3]) -> Image {
    let img = pil::ops::exif_transpose(img, orientation.unwrap_or(1));
    if img.mode() == Mode::Rgba {
        let (w, h) = img.size();
        let mut out = match Image::new(
            Mode::Rgb,
            w as i32,
            h as i32,
            Color::rgb(bg[0], bg[1], bg[2]),
        ) {
            Ok(v) => v,
            Err(_) => return img,
        };
        let alpha = match img.getchannel(3) {
            Ok(a) => a,
            Err(_) => return img,
        };
        let dest = PBox::xy(0, 0, w, h);
        if out
            .paste(PasteSrc::Image(&img), dest, Some(&alpha))
            .is_ok()
        {
            out
        } else {
            img
        }
    } else {
        img.convert(Mode::Rgb)
    }
}

/// `rog_lcd.prepare_image(img, fit, rotate, w, h)`.
pub fn prepare_image(
    img: &Image,
    orientation: Option<u16>,
    fit: &str,
    rotate: i32,
    w: u32,
    h: u32,
) -> Result<Image, PreviewError> {
    let mut out = flatten_to_rgb(img, orientation, [0, 0, 0]);
    // rotate = goc xoay theo chieu kim dong ho khi nhin man that.
    if rotate != 0 {
        out = rotate_image(&out, -(rotate as f64))?;
    }
    if fit == "stretch" {
        return out.resize(w, h, Resample::Lanczos).map_err(pil_err);
    }
    if fit == "fit" {
        let (tw, th) = Image::check_size(w as i64, h as i64).map_err(pil_err)?;
        let mut base = Image::new(
            Mode::Rgb,
            tw as i32,
            th as i32,
            Color::rgb(0, 0, 0),
        )
        .map_err(pil_err)?;
        let tmp = pil::ops::contain(&out, tw, th, Resample::Lanczos).map_err(pil_err)?;
        let (iw, ih) = tmp.size();
        let dest = PBox::xy(
            ((tw as i64 - iw as i64) / 2) as i32,
            ((th as i64 - ih as i64) / 2) as i32,
            iw,
            ih,
        );
        base.paste(PasteSrc::Image(&tmp), dest, None)
            .map_err(pil_err)?;
        return Ok(base);
    }
    pil::ops::fit(&out, w, h, Resample::Lanczos, 0.0, (0.5, 0.5)).map_err(pil_err)
}

/// Nap tep roi goi `prepare_image`.
pub fn prepare_image_file(
    path: &Path,
    fit: &str,
    rotate: i32,
    w: u32,
    h: u32,
) -> Result<Image, PreviewError> {
    let (img, orientation) = decode_file(path)?;
    prepare_image(&img, orientation, fit, rotate, w, h)
}

/// `aorus_gpu.fit_image(img, fit, bg)` (anh dich 320x170).
pub fn fit_image(
    img: &Image,
    orientation: Option<u16>,
    fit: &str,
    bg: [u8; 3],
) -> Result<Image, PreviewError> {
    let out = flatten_to_rgb(img, orientation, bg);
    let (w, h) = (320u32, 170u32);
    if fit == "stretch" {
        return out.resize(w, h, Resample::Lanczos).map_err(pil_err);
    }
    if fit == "fit" {
        let mut base = Image::new(Mode::Rgb, w as i32, h as i32, Color::rgb(bg[0], bg[1], bg[2]))
            .map_err(pil_err)?;
        let tmp = pil::ops::contain(&out, w, h, Resample::Lanczos).map_err(pil_err)?;
        let (iw, ih) = tmp.size();
        let dest = PBox::xy(
            ((w as i64 - iw as i64) / 2) as i32,
            ((h as i64 - ih as i64) / 2) as i32,
            iw,
            ih,
        );
        base.paste(PasteSrc::Image(&tmp), dest, None)
            .map_err(pil_err)?;
        return Ok(base);
    }
    pil::ops::fit(&out, w, h, Resample::Lanczos, 0.0, (0.5, 0.5)).map_err(pil_err)
}

pub fn fit_image_file(path: &Path, fit: &str, bg: [u8; 3]) -> Result<Image, PreviewError> {
    let (img, orientation) = decode_file(path)?;
    fit_image(&img, orientation, fit, bg)
}

/// `aorus_gpu.image_to_le565`: RGB -> RGB565 little-endian.
pub fn image_to_le565(image: &Image) -> Vec<u8> {
    let rgb = image.convert(Mode::Rgb);
    let data = rgb.data();
    let mut out = Vec::with_capacity(data.len() / 3 * 2);
    for px in data.chunks_exact(3) {
        let r = px[0] as u16;
        let g = px[1] as u16;
        let b = px[2] as u16;
        let v = ((r & 0xF8) << 8) | ((g & 0xFC) << 3) | (b >> 3);
        out.push((v & 0xFF) as u8);
        out.push((v >> 8) as u8);
    }
    out
}

// ---------------------------------------------------------------------------
// Xoay anh (Image.rotate NEAREST, expand=True)
// ---------------------------------------------------------------------------

fn round15(v: f64) -> f64 {
    // Giong Python round(v, 15): lam tron thap phan 15 chu so.
    match format!("{:.15}", v).parse::<f64>() {
        Ok(x) => x,
        Err(_) => v,
    }
}

fn affine_transform(m: (f64, f64), mat: &[f64; 6]) -> (f64, f64) {
    (
        mat[0] * m.0 + mat[1] * m.1 + mat[2],
        mat[3] * m.0 + mat[4] * m.1 + mat[5],
    )
}

fn cf_floor(v: f64) -> f64 {
    if v < 0.0 {
        v.floor()
    } else {
        v
    }
}

fn cf_fix(v: f64) -> i64 {
    cf_floor(v * 65536.0 + 0.5) as i64
}

fn cf_coord(v: f64) -> i64 {
    if v < 0.0 {
        -1
    } else {
        v as i64
    }
}

fn blit_pixel(src: &Image, dst: &mut [u8], dst_w: usize, sx: i64, sy: i64, dx: i64, dy: i64) {
    let ch = src.channels();
    let sw = src.width() as usize;
    let so = ((sy as usize) * sw + (sx as usize)) * ch;
    let doff = ((dy as usize) * dst_w + (dx as usize)) * ch;
    if so + ch <= src.data().len() && doff + ch <= dst.len() {
        dst[doff..doff + ch].copy_from_slice(&src.data()[so..so + ch]);
    }
}

/// `Image.rotate(angle, resample=NEAREST, expand=True)`.
pub fn rotate_image(image: &Image, angle_deg: f64) -> Result<Image, PreviewError> {
    if !angle_deg.is_finite() {
        return Err(PreviewError::Invalid("goc xoay khong hop le".into()));
    }
    let mut angle = angle_deg.rem_euclid(360.0);
    if angle == 360.0 {
        angle = 0.0;
    }
    if angle == 0.0 {
        return Ok(image.clone());
    }
    if angle == 180.0 {
        return Ok(image.transpose(Transpose::Rotate180));
    }
    if angle == 90.0 {
        return Ok(image.transpose(Transpose::Rotate90));
    }
    if angle == 270.0 {
        return Ok(image.transpose(Transpose::Rotate270));
    }

    let w_in = image.width() as f64;
    let h_in = image.height() as f64;
    let center = (w_in / 2.0, h_in / 2.0);
    let a = -angle.to_radians();
    let mut mat = [
        round15(a.cos()),
        round15(a.sin()),
        0.0,
        round15(-a.sin()),
        round15(a.cos()),
        0.0,
    ];
    let (tx, ty) = affine_transform((-center.0, -center.1), &mat);
    mat[2] = tx + center.0;
    mat[5] = ty + center.1;

    // expand = True
    let mut xs = [0.0_f64; 4];
    let mut ys = [0.0_f64; 4];
    let corners = [(0.0, 0.0), (w_in, 0.0), (w_in, h_in), (0.0, h_in)];
    let mut max_x = f64::NEG_INFINITY;
    let mut min_x = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    for (i, c) in corners.iter().enumerate() {
        let t = affine_transform(*c, &mat);
        xs[i] = t.0;
        ys[i] = t.1;
        max_x = max_x.max(t.0);
        min_x = min_x.min(t.0);
        max_y = max_y.max(t.1);
        min_y = min_y.min(t.1);
    }
    let nw = (max_x.ceil() - min_x.floor()) as i64;
    let nh = (max_y.ceil() - min_y.floor()) as i64;
    let (ttx, tty) = affine_transform((-(nw as f64 - w_in) / 2.0, -(nh as f64 - h_in) / 2.0), &mat);
    mat[2] = ttx;
    mat[5] = tty;
    if nw <= 0 || nh <= 0 {
        return Err(PreviewError::Invalid("kich thuoc xoay bang 0".into()));
    }
    let out_w = nw as u32;
    let out_h = nh as u32;
    let out = Image::new(
        image.mode(),
        out_w as i32,
        out_h as i32,
        Color::rgba(0, 0, 0, 0),
    )
    .map_err(pil_err)?;
    let mut dst = out.clone().into_data();

    // check_fixed giong Geometry.c
    let wf = out_w as f64;
    let hf = out_h as f64;
    let fixed_ok = [(0.0, 0.0), (wf, hf), (0.0, hf), (wf, 0.0)]
        .iter()
        .all(|&(x, y)| {
            (x * mat[0] + y * mat[1] + mat[2]).abs() < 32768.0
                && (x * mat[3] + y * mat[4] + mat[5]).abs() < 32768.0
        });

    if fixed_ok {
        let a0 = cf_fix(mat[0]);
        let a1 = cf_fix(mat[1]);
        let a3 = cf_fix(mat[3]);
        let a4 = cf_fix(mat[4]);
        let a2 = cf_fix(mat[2] + mat[0] * 0.5 + mat[1] * 0.5);
        let a5 = cf_fix(mat[5] + mat[3] * 0.5 + mat[4] * 0.5);
        let iw = image.width() as i64;
        let ih = image.height() as i64;
        let dw = out_w as usize;
        let mut row_x = a2;
        let mut row_y = a5;
        for y in 0..out_h as i64 {
            let mut xx = row_x;
            let mut yy = row_y;
            for x in 0..out_w as i64 {
                let xin = xx >> 16;
                let yin = yy >> 16;
                if xin >= 0 && xin < iw && yin >= 0 && yin < ih {
                    blit_pixel(image, &mut dst, dw, xin, yin, x, y);
                }
                xx = xx.wrapping_add(a0);
                yy = yy.wrapping_add(a3);
            }
            row_x = row_x.wrapping_add(a1);
            row_y = row_y.wrapping_add(a4);
        }
    } else {
        let xo = mat[2] + mat[1] * 0.5 + mat[0] * 0.5;
        let yo = mat[5] + mat[4] * 0.5 + mat[3] * 0.5;
        let iw = image.width() as i64;
        let ih = image.height() as i64;
        let dw = out_w as usize;
        let mut row_x = xo;
        let mut row_y = yo;
        for y in 0..out_h as i64 {
            let mut xx = row_x;
            let mut yy = row_y;
            for x in 0..out_w as i64 {
                let xin = cf_coord(xx);
                let yin = cf_coord(yy);
                if xin >= 0 && xin < iw && yin >= 0 && yin < ih {
                    blit_pixel(image, &mut dst, dw, xin, yin, x, y);
                }
                xx += mat[0];
                yy += mat[3];
            }
            row_x += mat[1];
            row_y += mat[4];
        }
    }
    Image::from_raw(image.mode(), out_w, out_h, dst).map_err(pil_err)
}

// ---------------------------------------------------------------------------
// Reduce / thumbnail / resize co reducing_gap
// ---------------------------------------------------------------------------

fn reduce_multiplier(scale: u64) -> u32 {
    if scale == 0 {
        return 0;
    }
    let v = 4294967296.0_f64 / (256.0 * scale as f64);
    if v >= u32::MAX as f64 {
        u32::MAX
    } else if v <= 0.0 {
        0
    } else {
        v as u32
    }
}

/// `Image.reduce((fx, fy))` cho L/RGB/RGBA (dung nguyen ban Reduce.c).
pub fn reduce_image(image: &Image, fx: u32, fy: u32) -> Result<Image, PreviewError> {
    if fx == 0 || fy == 0 {
        return Err(PreviewError::Invalid("he so reduce phai > 0".into()));
    }
    let (w, h) = image.size();
    if w == 0 || h == 0 {
        return Err(PreviewError::Invalid("anh rong".into()));
    }
    if fx == 1 && fy == 1 {
        return Ok(image.clone());
    }
    let ch = image.channels();
    let ow = (w + fx - 1) / fx;
    let oh = (h + fy - 1) / fy;
    let src = image.data();
    let sw = w as usize;
    let mut dst = vec![0u8; ow as usize * oh as usize * ch];
    let fx64 = fx as u64;
    let fy64 = fy as u64;
    let full_cols = (w / fx) as usize;
    let full_rows = (h / fy) as usize;
    for oy in 0..oh as usize {
        for ox in 0..ow as usize {
            let x_from = ox * fx as usize;
            let y_from = oy * fy as usize;
            let x_to = (x_from + fx as usize).min(sw);
            let y_to = (y_from + fy as usize).min(h as usize);
            let count_w = (x_to - x_from) as u64;
            let count_h = (y_to - y_from) as u64;
            let scale = count_w * count_h;
            if scale == 0 {
                continue;
            }
            // C chi dung khoi day du + corners; cong thuc gom chung nhu
            // vay cho moi o khi ca hai chieu con du (count = fx/fy).
            let _ = (full_cols, full_rows);
            let mult = reduce_multiplier(scale) as u128;
            let amend = scale / 2;
            let mut sums = vec![0u64; ch];
            for y in y_from..y_to {
                let row = y * sw;
                for x in x_from..x_to {
                    let off = (row + x) * ch;
                    for c in 0..ch {
                        sums[c] += src[off + c] as u64;
                    }
                }
            }
            let _ = (fx64, fy64);
            let out_off = (oy * ow as usize + ox) * ch;
            for c in 0..ch {
                let v = (((sums[c] + amend) as u128 * mult) >> 24) as u64;
                dst[out_off + c] = v.min(255) as u8;
            }
        }
    }
    Image::from_raw(image.mode(), ow, oh, dst).map_err(pil_err)
}

fn filter_support(r: Resample) -> f64 {
    match r {
        Resample::Nearest => 0.0,
        Resample::Box => 0.5,
        Resample::Bilinear => 1.0,
        Resample::Bicubic => 2.0,
        Resample::Lanczos => 3.0,
    }
}

/// `Image.resize(size, resample, reducing_gap=...)` (box day du).
pub fn resize_reducing_gap(
    image: &Image,
    width: u32,
    height: u32,
    method: Resample,
    reducing_gap: Option<f64>,
) -> Result<Image, PreviewError> {
    if image.size() == (width, height) {
        return Ok(image.clone());
    }
    if let Some(gap) = reducing_gap {
        if gap.is_finite() && gap >= 1.0 && method != Resample::Nearest && width > 0 && height > 0 {
            let bw = image.width() as f64;
            let bh = image.height() as f64;
            let fx = ((bw / width as f64) / gap).floor() as i64;
            let fy = ((bh / height as f64) / gap).floor() as i64;
            let fx = fx.max(1) as u32;
            let fy = fy.max(1) as u32;
            if fx > 1 || fy > 1 {
                // box day du: _get_safe_box mo rong ra toan anh.
                let reduced = reduce_image(image, fx, fy)?;
                let rw = reduced.width() as f64;
                let rh = reduced.height() as f64;
                let right = bw / fx as f64;
                let bottom = bh / fy as f64;
                let _ = (filter_support(method), rw, rh);
                return resample::resize_box(
                    &reduced,
                    width,
                    height,
                    method,
                    0.0,
                    0.0,
                    right,
                    bottom,
                )
                .map_err(pil_err);
            }
        }
    }
    image.resize(width, height, method).map_err(pil_err)
}

fn preserve_aspect(
    w: i64,
    h: i64,
    tw: i64,
    th: i64,
) -> Result<Option<(i64, i64)>, PreviewError> {
    if w <= 0 || h <= 0 {
        return Err(PreviewError::Invalid("anh nguon rong".into()));
    }
    let mut x = tw;
    let mut y = th;
    if x >= w && y >= h {
        return Ok(None);
    }
    if y <= 0 {
        return Err(PreviewError::Invalid("kich thuoc thumbnail bang 0".into()));
    }
    let aspect = w as f64 / h as f64;
    if x as f64 / y as f64 >= aspect {
        let number = y as f64 * aspect;
        let fl = number.floor();
        let ce = number.ceil();
        let kf = (aspect - fl / y as f64).abs();
        let kc = (aspect - ce / y as f64).abs();
        let n = if kf <= kc { fl } else { ce };
        x = (n as i64).max(1);
    } else {
        let number = x as f64 / aspect;
        let fl = number.floor();
        let ce = number.ceil();
        let key = |n: f64| -> f64 {
            if n == 0.0 {
                0.0
            } else {
                (aspect - x as f64 / n).abs()
            }
        };
        let n = if key(fl) <= key(ce) { fl } else { ce };
        y = (n as i64).max(1);
    }
    Ok(Some((x, y)))
}

/// `Image.thumbnail(size)` (resample BICUBIC, reducing_gap=2.0) cho anh
/// da nap trong bo nho.
pub fn thumbnail_image(image: &Image, max_w: i64, max_h: i64) -> Result<Image, PreviewError> {
    let (w, h) = image.size();
    let (w, h) = (w as i64, h as i64);
    match preserve_aspect(w, h, max_w, max_h)? {
        None => Ok(image.clone()),
        Some((fw, fh)) => {
            if fw <= 0 || fh <= 0 {
                return Err(PreviewError::Invalid("thumbnail bang 0".into()));
            }
            resize_reducing_gap(image, fw as u32, fh as u32, Resample::Bicubic, Some(2.0))
        }
    }
}

// ---------------------------------------------------------------------------
// ImageOps.autocontrast voi cutoff tuple (Pillow chi co 1 cutoff o pil.rs)
// ---------------------------------------------------------------------------

/// `ImageOps.autocontrast(image, cutoff=(low, high))` (khong preserve_tone).
pub fn autocontrast_cutoffs(
    image: &Image,
    cutoff_low: f64,
    cutoff_high: f64,
) -> Result<Image, PreviewError> {
    if image.mode() == Mode::Rgba {
        return Err(PreviewError::Encode("autocontrast khong ho tro mode RGBA".into()));
    }
    if !cutoff_low.is_finite() || !cutoff_high.is_finite() {
        return Err(PreviewError::Invalid("cutoff khong hop le".into()));
    }
    let ch = image.channels();
    let data = image.data();
    let mut lut = Vec::with_capacity(256 * ch);
    for band in 0..ch {
        let mut hist = [0i64; 256];
        let mut i = band;
        while i < data.len() {
            hist[data[i] as usize] += 1;
            i += ch;
        }
        let n: i64 = hist.iter().sum();
        let mut cut = ((n as f64 * cutoff_low) / 100.0).floor() as i64;
        for lo in 0..256 {
            if cut > hist[lo] {
                cut -= hist[lo];
                hist[lo] = 0;
            } else {
                hist[lo] -= cut;
                cut = 0;
            }
            if cut <= 0 {
                break;
            }
        }
        let mut cut = ((n as f64 * cutoff_high) / 100.0).floor() as i64;
        for hi in (0..256).rev() {
            if cut > hist[hi] {
                cut -= hist[hi];
                hist[hi] = 0;
            } else {
                hist[hi] -= cut;
                cut = 0;
            }
            if cut <= 0 {
                break;
            }
        }
        let mut lo: usize = 0;
        for (i, &v) in hist.iter().enumerate() {
            if v != 0 {
                lo = i;
                break;
            }
        }
        let mut hi: usize = 0;
        for i in (0..256).rev() {
            if hist[i] != 0 {
                hi = i;
                break;
            }
        }
        if hi <= lo {
            for v in 0..256u32 {
                lut.push(v as u8);
            }
        } else {
            let scale = 255.0 / (hi as f64 - lo as f64);
            let offset = -(lo as f64) * scale;
            for ix in 0..256 {
                let v = ((ix as f64) * scale + offset) as i32;
                let v = v.clamp(0, 255);
                lut.push(v as u8);
            }
        }
    }
    image.point(&lut).map_err(pil_err)
}

pub(crate) fn py_int_trunc(x: f64) -> i64 {
    if !x.is_finite() {
        return 0;
    }
    x.trunc() as i64
}

