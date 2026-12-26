//! `ImageOps.fit`, `contain`, `exif_transpose`, `autocontrast`.
//!
//! Mo phong dung hanh vi Python cua Pillow 11.1 (ke ca lam tron banker's
//! cua `round()`, phep chia float, va loi mode khong ho tro).
use super::core::Transpose;
use super::resample::{self, Resample};
use super::{Error, Image, Mode, Result};

/// Lam tron kieu Python `round(x)` cho so khong am: tie ve so chan.
fn py_round(x: f64) -> f64 {
    x.round_ties_even()
}

/// `int(n * cutoff // 100)` trong Python: n*cutoff la float, `// 100` lay san
/// (floor division), roi `int(...)`.
fn py_cut(n: i64, cutoff: f64) -> Result<i64> {
    let a = n as f64 * cutoff;
    if !a.is_finite() {
        // Python: int(nan/inf) -> ValueError/OverflowError.
        return Err(Error::Invalid("cutoff khong hop le"));
    }
    let v = (a / 100.0).floor();
    if v < i64::MIN as f64 || v > i64::MAX as f64 {
        return Err(Error::Invalid("cutoff khong hop le"));
    }
    Ok(v as i64)
}

/// `ImageOps.fit(image, (width, height), method, bleed, centering)`.
pub fn fit(
    image: &Image,
    width: u32,
    height: u32,
    method: Resample,
    bleed: f64,
    centering: (f64, f64),
) -> Result<Image> {
    // Pillow resize: "height and width must be > 0" -> ValueError.
    if width == 0 || height == 0 {
        return Err(Error::Invalid("fit: kich thuoc dich phai > 0"));
    }
    Image::check_size(width as i64, height as i64)?;

    let mut centering_x = centering.0;
    let mut centering_y = centering.1;
    if !(0.0..=1.0).contains(&centering_x) {
        centering_x = 0.5;
    }
    if !(0.0..=1.0).contains(&centering_y) {
        centering_y = 0.5;
    }
    let mut bleed = bleed;
    if !(0.0..0.5).contains(&bleed) {
        bleed = 0.0;
    }

    // Anh nguon rong chieu ngang: Pillow resize voi box tra anh den kich
    // thuoc dich. Chieu doc 0 => ZeroDivisionError trong fit (tra Err).
    if image.width() == 0 {
        if image.height() == 0 {
            return Err(Error::Invalid("fit: anh nguon rong"));
        }
        return Ok(Image::blank(image.mode(), width, height));
    }
    if image.height() == 0 {
        return Err(Error::Invalid("fit: anh nguon cao 0"));
    }

    let bleed_pixels = (bleed * image.width() as f64, bleed * image.height() as f64);
    // live_size tinh tu kich thuoc ANH NGUON (khong phai kich thuoc dich).
    let live_size = (
        image.width() as f64 - bleed_pixels.0 * 2.0,
        image.height() as f64 - bleed_pixels.1 * 2.0,
    );
    let live_size_ratio = live_size.0 / live_size.1;
    let output_ratio = width as f64 / height as f64;
    let (crop_width, crop_height) = if live_size_ratio == output_ratio {
        (live_size.0, live_size.1)
    } else if live_size_ratio >= output_ratio {
        (output_ratio * live_size.1, live_size.1)
    } else {
        (live_size.0, live_size.0 / output_ratio)
    };
    let crop_left = bleed_pixels.0 + (live_size.0 - crop_width) * centering_x;
    let crop_top = bleed_pixels.1 + (live_size.1 - crop_height) * centering_y;
    resample::resize_box(
        image,
        width,
        height,
        method,
        crop_left,
        crop_top,
        crop_left + crop_width,
        crop_top + crop_height,
    )
}

/// `ImageOps.contain(image, (width, height), method)`.
pub fn contain(image: &Image, width: u32, height: u32, method: Resample) -> Result<Image> {
    // dest_ratio = width / height -> ZeroDivisionError neu height 0.
    if height == 0 {
        return Err(Error::Invalid("contain: chieu cao dich phai > 0"));
    }
    // im_ratio = image.width / image.height -> ZeroDivisionError neu height 0.
    if image.height() == 0 {
        return Err(Error::Invalid("contain: anh nguon cao 0"));
    }
    // Anh nguon rong ngang: im_ratio = 0, new_width = 0 => size = (0, height).
    // Pillow resize chi thanh cong khi size == kich thuoc nguon (short-circuit
    // copy); neu khac thi bao "height and width must be > 0" (ValueError).
    if image.width() == 0 {
        if height == image.height() {
            return Ok(image.clone());
        }
        return Err(Error::Invalid("contain: kich thuoc moi bang 0"));
    }
    // Nguon co ca hai chieu > 0; dich phai > 0.
    if width == 0 {
        return Err(Error::Invalid("contain: chieu rong dich phai > 0"));
    }
    Image::check_size(width as i64, height as i64)?;

    let im_ratio = image.width() as f64 / image.height() as f64;
    let dest_ratio = width as f64 / height as f64;
    let mut new_width = width;
    let mut new_height = height;
    if im_ratio != dest_ratio {
        if im_ratio > dest_ratio {
            let nh = py_round(image.height() as f64 / image.width() as f64 * width as f64);
            if nh != height as f64 {
                if nh <= 0.0 || nh > u32::MAX as f64 {
                    return Err(Error::Invalid("contain: kich thuoc moi khong hop le"));
                }
                new_height = nh as u32;
            }
        } else {
            let nw = py_round(image.width() as f64 / image.height() as f64 * height as f64);
            if nw != width as f64 {
                if nw <= 0.0 || nw > u32::MAX as f64 {
                    return Err(Error::Invalid("contain: kich thuoc moi khong hop le"));
                }
                new_width = nw as u32;
            }
        }
    }
    if new_width == 0 || new_height == 0 {
        return Err(Error::Invalid("contain: kich thuoc moi bang 0"));
    }
    Image::check_size(new_width as i64, new_height as i64)?;
    image.resize(new_width, new_height, method)
}

/// `ImageOps.exif_transpose`: chi 2..8 la bien doi, con lai la copy.
pub fn exif_transpose(image: &Image, orientation: u16) -> Image {
    let op = match orientation {
        2 => Transpose::FlipLeftRight,
        3 => Transpose::Rotate180,
        4 => Transpose::FlipTopBottom,
        5 => Transpose::Transpose,
        6 => Transpose::Rotate270,
        7 => Transpose::Transverse,
        8 => Transpose::Rotate90,
        _ => return image.clone(),
    };
    image.transpose(op)
}

/// `ImageOps.autocontrast(image, cutoff)`: cutoff ap ca hai dau.
pub fn autocontrast(image: &Image, cutoff: f64) -> Result<Image> {
    // Pillow 11.1: ImageOps._lut khong ho tro RGBA -> OSError.
    if image.mode() == Mode::Rgba {
        return Err(Error::Encode("autocontrast khong ho tro mode RGBA"));
    }
    if !cutoff.is_finite() {
        // Python: int(n * nan/inf ...) loi -> ValueError/OverflowError.
        return Err(Error::Invalid("cutoff khong hop le"));
    }
    if image.is_empty() {
        // Histogram rong => lo=255, hi=0 => LUT dong nhat; point tra ban sao.
        return Ok(image.clone());
    }

    let channels = image.channels();
    let data = image.data();
    let mut lut: Vec<u8> = Vec::with_capacity(channels * 256);
    for band in 0..channels {
        // Histogram kenh `band` (cac kenh xen ke).
        let mut h = [0i64; 256];
        let mut i = band;
        while i < data.len() {
            h[data[i] as usize] += 1;
            i += channels;
        }
        if cutoff != 0.0 {
            let n: i64 = h.iter().sum();
            let cut0 = py_cut(n, cutoff)?;
            let mut cut = cut0;
            for lo in 0..256 {
                if cut > h[lo] {
                    cut -= h[lo];
                    h[lo] = 0;
                } else {
                    h[lo] -= cut;
                    cut = 0;
                }
                if cut <= 0 {
                    break;
                }
            }
            let mut cut = cut0;
            for hi in (0..256).rev() {
                if cut > h[hi] {
                    cut -= h[hi];
                    h[hi] = 0;
                } else {
                    h[hi] -= cut;
                    cut = 0;
                }
                if cut <= 0 {
                    break;
                }
            }
        }
        // Tim lo/hi; neu toan bo histogram rong thi lo=255, hi=0 (kieu Python).
        let mut lo = 255usize;
        for i in 0..256 {
            if h[i] != 0 {
                lo = i;
                break;
            }
        }
        let mut hi = 0usize;
        for i in (0..256).rev() {
            if h[i] != 0 {
                hi = i;
                break;
            }
        }
        if hi <= lo {
            for v in 0..256 {
                lut.push(v as u8);
            }
        } else {
            let scale = 255.0 / (hi as f64 - lo as f64);
            let offset = -(lo as f64) * scale;
            for ix in 0..256 {
                // Python int(): cat ve 0 (truncate); sau do kep 0..255.
                let v = (ix as f64 * scale + offset) as i64;
                let v = v.clamp(0, 255);
                lut.push(v as u8);
            }
        }
    }
    image.point(&lut)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn unhex(s: &str) -> Vec<u8> {
        let b = s.as_bytes();
        let mut out = Vec::with_capacity(b.len() / 2);
        let mut i = 0;
        while i + 1 < b.len() {
            let hi = (b[i] as char).to_digit(16).unwrap_or(0) as u8;
            let lo = (b[i + 1] as char).to_digit(16).unwrap_or(0) as u8;
            out.push((hi << 4) | lo);
            i += 2;
        }
        out
    }

    fn parse_mode(s: &str) -> Mode {
        match s {
            "RGB" => Mode::Rgb,
            "RGBA" => Mode::Rgba,
            _ => Mode::L,
        }
    }

    fn parse_resample(s: &str) -> Resample {
        match s {
            "Box" => Resample::Box,
            "Bilinear" => Resample::Bilinear,
            "Bicubic" => Resample::Bicubic,
            "Lanczos" => Resample::Lanczos,
            _ => Resample::Nearest,
        }
    }

    /// Chay ca mau /tmp (hoac OPS_CASES) do Pillow 11.1 sinh; mac dinh skip.
    #[test]
    fn ops_pillow_cases() {
        let path = match std::env::var("OPS_CASES") {
            Ok(p) => p,
            Err(_) => return,
        };
        let text = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => panic!("khong doc duoc {path}: {e}"),
        };
        let mut total = 0usize;
        let mut per_fn = std::collections::BTreeMap::<String, usize>::new();
        let mut bad = Vec::new();
        let mut zero_div = 0usize;
        for line in text.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let v: serde_json::Value = match serde_json::from_str(line) {
                Ok(v) => v,
                Err(e) => panic!("json hong: {e}"),
            };
            let fname = v["fn"].as_str().unwrap_or("");
            let mode = parse_mode(v["mode"].as_str().unwrap_or("L"));
            let w = v["w"].as_u64().unwrap_or(0) as u32;
            let h = v["h"].as_u64().unwrap_or(0) as u32;
            let data = unhex(v["in"].as_str().unwrap_or(""));
            let img = match Image::from_raw(mode, w, h, data) {
                Ok(i) => i,
                Err(e) => panic!("anh vao hong: {e}"),
            };
            let args = &v["args"];
            let out: Result<Image> = match fname {
                "fit" => fit(
                    &img,
                    args["width"].as_u64().unwrap_or(0) as u32,
                    args["height"].as_u64().unwrap_or(0) as u32,
                    parse_resample(args["method"].as_str().unwrap_or("Nearest")),
                    args["bleed"].as_f64().unwrap_or(0.0),
                    (
                        args["centering"][0].as_f64().unwrap_or(0.5),
                        args["centering"][1].as_f64().unwrap_or(0.5),
                    ),
                ),
                "contain" => contain(
                    &img,
                    args["width"].as_u64().unwrap_or(0) as u32,
                    args["height"].as_u64().unwrap_or(0) as u32,
                    parse_resample(args["method"].as_str().unwrap_or("Nearest")),
                ),
                "exif_transpose" => Ok(exif_transpose(
                    &img,
                    args["orientation"].as_u64().unwrap_or(0) as u16,
                )),
                "autocontrast" => autocontrast(&img, args["cutoff"].as_f64().unwrap_or(0.0)),
                _ => continue,
            };
            total += 1;
            *per_fn.entry(fname.to_string()).or_insert(0) += 1;
            if let Some(exp_err) = v.get("err").and_then(|x| x.as_str()) {
                match &out {
                    Ok(got) => bad.push(format!(
                        "#{total} {fname} {mode:?} {w}x{h} {args}: mong {exp_err}, duoc Ok {:?}",
                        got.size()
                    )),
                    Err(e) => {
                        let kind = e.kind();
                        if kind != exp_err {
                            if exp_err == "ZeroDivisionError" && kind == "ValueError" {
                                zero_div += 1;
                            } else {
                                bad.push(format!(
                                    "#{total} {fname} {mode:?} {w}x{h} {args}: mong {exp_err}, duoc {kind} ({e})"
                                ));
                            }
                        }
                    }
                }
            } else {
                let exp = &v["out"];
                match &out {
                    Err(e) => bad.push(format!(
                        "#{total} {fname} {mode:?} {w}x{h} {args}: mong Ok, duoc Err {e}"
                    )),
                    Ok(got) => {
                        let emode = parse_mode(exp["mode"].as_str().unwrap_or("L"));
                        let ew = exp["w"].as_u64().unwrap_or(0) as u32;
                        let eh = exp["h"].as_u64().unwrap_or(0) as u32;
                        let epix = unhex(exp["pixels"].as_str().unwrap_or(""));
                        if got.mode() != emode || got.size() != (ew, eh) || got.data() != epix.as_slice() {
                            bad.push(format!(
                                "#{total} {fname} {mode:?} {w}x{h} {args}: khac (mode {:?} size {:?}) vs ({:?} {:?})",
                                got.mode(),
                                got.size(),
                                emode,
                                (ew, eh)
                            ));
                        }
                    }
                }
            }
        }
        let mut summary = String::new();
        for (k, n) in &per_fn {
            summary.push_str(&format!("{k}={n} "));
        }
        eprintln!("ops cases: tong={total} {summary} zero_div_khong_bieu_dien={zero_div} lech={}", bad.len());
        for b in bad.iter().take(20) {
            eprintln!("LECH {b}");
        }
        assert!(bad.is_empty(), "{} ca lech (xem stderr)", bad.len());
    }
}
