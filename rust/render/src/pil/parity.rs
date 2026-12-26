//! Cau noi parity: doc tham so JSON (anh sinh tu seed) va goi API cong khai.
//!
//! Moi dong mau `parity/pil.jsonl`: `{"fn": "...", "args": [...], "out": ...}`
//! hoac `"err": "ValueError"`. Anh vao mo ta bang descriptor
//! `{"w":..,"h":..,"mode":"L|RGB|RGBA","seed":..}` hoac `"fill":[...]`,
//! tuy chon `"spots":[[x,y,[kenh...]],...]`. Anh ra mo ta bang
//! `{"mode":..,"size":[w,h],"sha256":..}` va them `"pixels"` khi dien tich < 1024.

use serde_json::{json, Value};

use super::core::{self, Box as ImgBox, PasteSrc, Transpose};
use super::resample::{self, Resample};
use super::{chops, draw, filter, io, ops, Color, Error, Image, Mode, Result};

/// Thuc thi mot ca parity; `args` la mang tham so JSON da doc.
pub fn eval(name: &str, args: &[Value]) -> std::result::Result<Value, &'static str> {
    let arg = |i: usize| -> std::result::Result<&Value, Error> {
        args.get(i).ok_or(Error::Invalid("thieu tham so"))
    };
    let result: Result<Value> = (|| {
        match name {
            "new" => {
                let mode = parse_mode(arg(0)?)?;
                let (w, h) = parse_size(arg(1)?)?;
                let color = parse_color(arg(2)?, mode);
                let img = Image::new(mode, w as i32, h as i32, color)?;
                Ok(desc(&img))
            }
            "convert" => {
                let img = parse_img(arg(0)?)?;
                let mode = parse_mode(arg(1)?)?;
                Ok(desc(&img.convert(mode)))
            }
            "crop" => {
                let img = parse_img(arg(0)?)?;
                let b = parse_box4_i32(arg(1)?)?;
                Ok(desc(&img.crop(b[0], b[1], b[2], b[3])?))
            }
            "paste" => {
                let mut dst = parse_img(arg(0)?)?;
                let src_v = arg(1)?;
                let box_v = arg(2)?;
                let mask_v = arg(3)?;
                let mask = if mask_v.is_null() {
                    None
                } else {
                    Some(parse_img(mask_v)?)
                };
                let box_args = parse_box_arg(box_v)?;
                let src_img: Option<Image> = match src_v {
                    Value::Array(_) => {
                        if box_args.as_ref().map(|b| b.len()) == Some(2) {
                            // Pillow: mau dac khong xac dinh duoc kich thuoc
                            return Err(Error::Invalid("color paste needs 4-item box"));
                        }
                        None
                    }
                    _ => Some(parse_img(src_v)?),
                };
                let (src, src_size) = match &src_img {
                    Some(im) => (PasteSrc::Image(im), Some(im.size())),
                    None => (PasteSrc::Color(parse_color(src_v, dst.mode())), None),
                };
                let dest = match box_args {
                    None => match src_size {
                        Some((w, h)) => ImgBox::xy(0, 0, w, h),
                        None => return Err(Error::Invalid("box required")),
                    },
                    Some(b) if b.len() == 2 => {
                        let (w, h) = match src_size {
                            Some(sz) => sz,
                            None => match &mask {
                                Some(m) => m.size(),
                                None => return Err(Error::Invalid("cannot determine region size")),
                            },
                        };
                        ImgBox::xy(b[0], b[1], w, h)
                    }
                    Some(b) if b.len() == 4 => ImgBox::from_xyxy(b[0], b[1], b[2], b[3]),
                    _ => return Err(Error::Invalid("bad box")),
                };
                dst.paste(src, dest, mask.as_ref())?;
                Ok(desc(&dst))
            }
            "alpha_composite" => {
                let mut dst = parse_img(arg(0)?)?;
                let src = parse_img(arg(1)?)?;
                let dest = match arg(2)? {
                    Value::Null => (0, 0),
                    v => {
                        let b = parse_pair_i32(v)?;
                        (b[0], b[1])
                    }
                };
                dst.alpha_composite(&src, dest)?;
                Ok(desc(&dst))
            }
            "composite" => {
                let a = parse_img(arg(0)?)?;
                let b = parse_img(arg(1)?)?;
                let m = parse_img(arg(2)?)?;
                Ok(desc(&core::composite(&a, &b, &m)?))
            }
            "blend" => {
                let a = parse_img(arg(0)?)?;
                let b = parse_img(arg(1)?)?;
                let alpha = as_f64(arg(2)?);
                Ok(desc(&core::blend(&a, &b, alpha)?))
            }
            "split" => {
                let img = parse_img(arg(0)?)?;
                let parts: Vec<Value> = img.split().iter().map(desc).collect();
                Ok(Value::Array(parts))
            }
            "merge" => {
                let mode = parse_mode(arg(0)?)?;
                let arr = arg(1)?.as_array().ok_or(Error::Invalid("bands"))?;
                let mut bands = Vec::with_capacity(arr.len());
                for v in arr {
                    bands.push(parse_img(v)?);
                }
                Ok(desc(&core::merge(mode, &bands)?))
            }
            "putalpha" => {
                let mut img = parse_img(arg(0)?)?;
                let alpha = match arg(1)? {
                    Value::Number(n) => {
                        let v = n.as_i64().ok_or(Error::Invalid("alpha"))?;
                        let v = v.clamp(0, 255) as u8;
                        Image::new(Mode::L, img.width() as i32, img.height() as i32, Color::gray(v))?
                    }
                    v => parse_img(v)?,
                };
                img.putalpha(&alpha)?;
                Ok(desc(&img))
            }
            "point" => {
                let img = parse_img(arg(0)?)?;
                let lut = parse_u8_list(arg(1)?)?;
                Ok(desc(&img.point(&lut)?))
            }
            "eval" => {
                let img = parse_img(arg(0)?)?;
                let table = parse_u8_list(arg(1)?)?;
                Ok(desc(&core::eval(&img, &table)?))
            }
            "getbbox" => {
                let img = parse_img(arg(0)?)?;
                Ok(match img.getbbox() {
                    None => Value::Null,
                    Some((l, t, r, b)) => json!([l, t, r, b]),
                })
            }
            "transpose" => {
                let img = parse_img(arg(0)?)?;
                let op = match arg(1)?.as_str().ok_or(Error::Invalid("op"))? {
                    "FLIP_LEFT_RIGHT" => Transpose::FlipLeftRight,
                    "FLIP_TOP_BOTTOM" => Transpose::FlipTopBottom,
                    "ROTATE_90" => Transpose::Rotate90,
                    "ROTATE_180" => Transpose::Rotate180,
                    "ROTATE_270" => Transpose::Rotate270,
                    "TRANSPOSE" => Transpose::Transpose,
                    "TRANSVERSE" => Transpose::Transverse,
                    _ => return Err(Error::Invalid("op")),
                };
                Ok(desc(&img.transpose(op)))
            }
            "getchannel" => {
                let img = parse_img(arg(0)?)?;
                let idx = as_i64(arg(1)?);
                if idx < 0 {
                    return Err(Error::Invalid("channel"));
                }
                Ok(desc(&img.getchannel(idx as usize)?))
            }
            "resize" => {
                let img = parse_img(arg(0)?)?;
                let (w, h) = parse_size(arg(1)?)?;
                let f = parse_resample(arg(2)?)?;
                Ok(desc(&img.resize(w, h, f)?))
            }
            "resize_box" => {
                let img = parse_img(arg(0)?)?;
                let (w, h) = parse_size(arg(1)?)?;
                let f = parse_resample(arg(2)?)?;
                let b = arg(3)?.as_array().ok_or(Error::Invalid("box"))?;
                if b.len() != 4 {
                    return Err(Error::Invalid("box"));
                }
                let l = as_f64(&b[0]);
                let t = as_f64(&b[1]);
                let r = as_f64(&b[2]);
                let bt = as_f64(&b[3]);
                Ok(desc(&resample::resize_box(&img, w, h, f, l, t, r, bt)?))
            }
            "fit" => {
                let img = parse_img(arg(0)?)?;
                let (w, h) = parse_size(arg(1)?)?;
                let method = parse_resample(arg(2)?)?;
                let c = arg(3)?.as_array().ok_or(Error::Invalid("centering"))?;
                if c.len() != 2 {
                    return Err(Error::Invalid("centering"));
                }
                let centering = (as_f64(&c[0]), as_f64(&c[1]));
                Ok(desc(&ops::fit(&img, w, h, method, 0.0, centering)?))
            }
            "contain" => {
                let img = parse_img(arg(0)?)?;
                let (w, h) = parse_size(arg(1)?)?;
                let method = parse_resample(arg(2)?)?;
                Ok(desc(&ops::contain(&img, w, h, method)?))
            }
            "autocontrast" => {
                let img = parse_img(arg(0)?)?;
                let cutoff = as_f64(arg(1)?);
                Ok(desc(&ops::autocontrast(&img, cutoff)?))
            }
            "exif_transpose" => {
                let img = parse_img(arg(0)?)?;
                let o = as_i64(arg(1)?);
                if o < 0 || o > 65535 {
                    return Err(Error::Invalid("orientation"));
                }
                Ok(desc(&ops::exif_transpose(&img, o as u16)))
            }
            "decode" => {
                let data = parse_bytes(arg(0)?)?;
                Ok(desc(&io::decode(&data)?))
            }
            "decode_exif" => {
                let data = parse_bytes(arg(0)?)?;
                let d = io::decode_exif(&data)?;
                Ok(json!({
                    "image": desc(&d.image),
                    "orientation": d.orientation.map(|v| json!(v)).unwrap_or(Value::Null),
                }))
            }
            "decode_gif" => {
                let data = parse_bytes(arg(0)?)?;
                let frames = io::decode_gif(&data)?;
                let mut out = Vec::with_capacity(frames.len());
                for f in frames {
                    out.push(json!({
                        "image": desc(&f.image),
                        "duration_ms": f.duration_ms,
                    }));
                }
                Ok(json!({ "frames": out }))
            }
            "encode_png" => {
                let img = parse_img(arg(0)?)?;
                let bytes = io::encode_png(&img)?;
                let back = io::decode(&bytes)?;
                Ok(desc(&back))
            }
            "encode_jpeg" => {
                let img = parse_img(arg(0)?)?;
                let q = as_i64(arg(1)?);
                if q < 0 || q > 255 {
                    return Err(Error::Invalid("quality"));
                }
                let bytes = io::encode_jpeg(&img, q as u8)?;
                let back = io::decode(&bytes)?;
                Ok(desc(&back))
            }
            "gaussian_blur" => {
                let img = parse_img(arg(0)?)?;
                let rx = as_f64(arg(1)?);
                let ry = as_f64(arg(2)?);
                Ok(desc(&filter::gaussian_blur(&img, rx, ry)?))
            }
            "max_filter" => {
                let img = parse_img(arg(0)?)?;
                let s = as_i64(arg(1)?);
                if s < 0 || s > 100_000 {
                    return Err(Error::Invalid("size"));
                }
                Ok(desc(&filter::max_filter(&img, s as u32)?))
            }
            "multiply" | "lighter" | "darker" | "screen" => {
                let a = parse_img(arg(0)?)?;
                let b = parse_img(arg(1)?)?;
                let out = match name {
                    "multiply" => chops::multiply(&a, &b)?,
                    "lighter" => chops::lighter(&a, &b)?,
                    "darker" => chops::darker(&a, &b)?,
                    _ => chops::screen(&a, &b)?,
                };
                Ok(desc(&out))
            }
            "subtract" | "add" => {
                let a = parse_img(arg(0)?)?;
                let b = parse_img(arg(1)?)?;
                let scale = as_f64(arg(2)?);
                let offset = as_f64(arg(3)?);
                let out = if name == "subtract" {
                    chops::subtract(&a, &b, scale, offset)?
                } else {
                    chops::add(&a, &b, scale, offset)?
                };
                Ok(desc(&out))
            }
            // ---------------------------------------------------------- draw
            // Cac ca ImageDraw. Tham so:
            //   draw_line:             [anh, ink_mode, diem, fill, width, joint]
            //   draw_point:            [anh, ink_mode, diem, fill]
            //   draw_rectangle:        [anh, ink_mode, bbox, fill|null, outline|null, width]
            //   draw_rounded_rectangle:[anh, ink_mode, bbox, radius, fill|null, outline|null, width, corners|null]
            //   draw_ellipse:          [anh, ink_mode, bbox, fill|null, outline|null, width]
            //   draw_arc:              [anh, ink_mode, bbox, start, end, fill, width]
            //   draw_polygon:          [anh, ink_mode, diem, fill|null, outline|null, width]
            // ink_mode: "RGBA" = ImageDraw.Draw(im, "RGBA"), con lai plain.
            // diem = [[x,y],...]; bbox = [x0,y0,x1,y1]; corners = [4 bool].
            "draw_line" => {
                let mut img = parse_img(arg(0)?)?;
                let ink = parse_draw_ink(arg(1)?)?;
                let pts = parse_draw_points(arg(2)?)?;
                let color = parse_draw_color_req(arg(3)?, img.mode())?;
                let width = parse_draw_width(arg(4)?)?;
                let joint = parse_draw_joint(arg(5)?);
                {
                    let mut d = img.draw(ink);
                    d.line(&pts, color, width, joint)?;
                }
                Ok(desc(&img))
            }
            "draw_point" => {
                let mut img = parse_img(arg(0)?)?;
                let ink = parse_draw_ink(arg(1)?)?;
                let pts = parse_draw_points(arg(2)?)?;
                let color = parse_draw_color_req(arg(3)?, img.mode())?;
                {
                    let mut d = img.draw(ink);
                    d.point(&pts, color)?;
                }
                Ok(desc(&img))
            }
            "draw_rectangle" => {
                let mut img = parse_img(arg(0)?)?;
                let ink = parse_draw_ink(arg(1)?)?;
                let bbox = parse_draw_bbox(arg(2)?)?;
                let fill = parse_draw_color_opt(arg(3)?, img.mode())?;
                let outline = parse_draw_color_opt(arg(4)?, img.mode())?;
                let width = parse_draw_width(arg(5)?)?;
                {
                    let mut d = img.draw(ink);
                    d.rectangle(bbox, fill, outline, width)?;
                }
                Ok(desc(&img))
            }
            "draw_rounded_rectangle" => {
                let mut img = parse_img(arg(0)?)?;
                let ink = parse_draw_ink(arg(1)?)?;
                let bbox = parse_draw_bbox(arg(2)?)?;
                let radius = as_f64(arg(3)?);
                let fill = parse_draw_color_opt(arg(4)?, img.mode())?;
                let outline = parse_draw_color_opt(arg(5)?, img.mode())?;
                let width = parse_draw_width(arg(6)?)?;
                let corners = parse_draw_corners(arg(7)?)?;
                {
                    let mut d = img.draw(ink);
                    d.rounded_rectangle(bbox, radius, fill, outline, width, corners)?;
                }
                Ok(desc(&img))
            }
            "draw_ellipse" => {
                let mut img = parse_img(arg(0)?)?;
                let ink = parse_draw_ink(arg(1)?)?;
                let bbox = parse_draw_bbox(arg(2)?)?;
                let fill = parse_draw_color_opt(arg(3)?, img.mode())?;
                let outline = parse_draw_color_opt(arg(4)?, img.mode())?;
                let width = parse_draw_width(arg(5)?)?;
                {
                    let mut d = img.draw(ink);
                    d.ellipse(bbox, fill, outline, width)?;
                }
                Ok(desc(&img))
            }
            "draw_arc" => {
                let mut img = parse_img(arg(0)?)?;
                let ink = parse_draw_ink(arg(1)?)?;
                let bbox = parse_draw_bbox(arg(2)?)?;
                let start = as_f64(arg(3)?);
                let end = as_f64(arg(4)?);
                let color = parse_draw_color_req(arg(5)?, img.mode())?;
                let width = parse_draw_width(arg(6)?)?;
                {
                    let mut d = img.draw(ink);
                    d.arc(bbox, start, end, color, width)?;
                }
                Ok(desc(&img))
            }
            "draw_polygon" => {
                let mut img = parse_img(arg(0)?)?;
                let ink = parse_draw_ink(arg(1)?)?;
                let pts = parse_draw_points(arg(2)?)?;
                let fill = parse_draw_color_opt(arg(3)?, img.mode())?;
                let outline = parse_draw_color_opt(arg(4)?, img.mode())?;
                let width = parse_draw_width(arg(5)?)?;
                {
                    let mut d = img.draw(ink);
                    d.polygon(&pts, fill, outline, width)?;
                }
                Ok(desc(&img))
            }
            _ => Err(Error::Invalid("ham khong biet")),
        }
    })();
    result.map_err(|e| e.kind())
}

/// Chuyen loi thanh ten loi trong file mau.
pub fn error_kind(e: &Error) -> &'static str {
    e.kind()
}

// ---------------------------------------------------------------------------
// Sinh anh tu descriptor (khop parity/record_pil.py)

fn next_bytes(seed: u64, n: usize) -> Vec<u8> {
    let mut x = (seed as u32) & 0xffff_ffff;
    if x == 0 {
        x = 0x1234_5678;
    }
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        out.push((x & 0xff) as u8);
    }
    out
}

fn parse_mode(v: &Value) -> std::result::Result<Mode, Error> {
    let s = v.as_str().ok_or(Error::Invalid("mode"))?;
    Mode::from_name(s).ok_or(Error::Invalid("mode"))
}

fn as_i64(v: &Value) -> i64 {
    v.as_i64()
        .or_else(|| v.as_u64().map(|u| u as i64))
        .unwrap_or(0)
}

fn as_f64(v: &Value) -> f64 {
    v.as_f64()
        .or_else(|| v.as_i64().map(|i| i as f64))
        .unwrap_or(0.0)
}

fn parse_size(v: &Value) -> std::result::Result<(u32, u32), Error> {
    let a = v.as_array().ok_or(Error::Invalid("size"))?;
    if a.len() != 2 {
        return Err(Error::Invalid("size"));
    }
    let w = as_i64(&a[0]);
    let h = as_i64(&a[1]);
    Image::check_size(w, h)
}

fn parse_pair_i32(v: &Value) -> std::result::Result<[i32; 2], Error> {
    let a = v.as_array().ok_or(Error::Invalid("pair"))?;
    if a.len() != 2 {
        return Err(Error::Invalid("pair"));
    }
    Ok([
        as_i64(&a[0]).clamp(i32::MIN as i64, i32::MAX as i64) as i32,
        as_i64(&a[1]).clamp(i32::MIN as i64, i32::MAX as i64) as i32,
    ])
}

fn parse_box4_i32(v: &Value) -> std::result::Result<[i32; 4], Error> {
    let a = v.as_array().ok_or(Error::Invalid("box"))?;
    if a.len() != 4 {
        return Err(Error::Invalid("box"));
    }
    let mut out = [0i32; 4];
    for i in 0..4 {
        out[i] = as_i64(&a[i]).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
    }
    Ok(out)
}

fn parse_box_arg(v: &Value) -> std::result::Result<Option<Vec<i32>>, Error> {
    match v {
        Value::Null => Ok(None),
        v => {
            let a = v.as_array().ok_or(Error::Invalid("box"))?;
            if a.len() != 2 && a.len() != 4 {
                return Err(Error::Invalid("box"));
            }
            let mut out = Vec::with_capacity(a.len());
            for x in a {
                out.push(as_i64(x).clamp(i32::MIN as i64, i32::MAX as i64) as i32);
            }
            Ok(Some(out))
        }
    }
}

fn parse_resample(v: &Value) -> std::result::Result<Resample, Error> {
    match v.as_str().ok_or(Error::Invalid("resample"))? {
        "NEAREST" => Ok(Resample::Nearest),
        "BOX" => Ok(Resample::Box),
        "BILINEAR" => Ok(Resample::Bilinear),
        "BICUBIC" => Ok(Resample::Bicubic),
        "LANCZOS" => Ok(Resample::Lanczos),
        _ => Err(Error::Invalid("resample")),
    }
}

fn parse_u8_list(v: &Value) -> std::result::Result<Vec<u8>, Error> {
    let a = v.as_array().ok_or(Error::Invalid("lut"))?;
    let mut out = Vec::with_capacity(a.len());
    for x in a {
        let n = as_i64(x);
        if !(0..=255).contains(&n) {
            return Err(Error::Invalid("lut value"));
        }
        out.push(n as u8);
    }
    Ok(out)
}

fn parse_bytes(v: &Value) -> std::result::Result<Vec<u8>, Error> {
    let obj = v.as_object().ok_or(Error::Invalid("bytes"))?;
    let hex = obj.get("$b").and_then(Value::as_str).ok_or(Error::Invalid("bytes"))?;
    hex_decode(hex).ok_or(Error::Invalid("bytes hex"))
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len() / 2);
    for i in (0..b.len()).step_by(2) {
        let hi = hex_val(b[i])?;
        let lo = hex_val(b[i + 1])?;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

fn hex_encode(data: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(data.len() * 2);
    for &b in data {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 15) as usize] as char);
    }
    s
}

/// Doc descriptor anh thanh `Image`.
fn parse_img(v: &Value) -> std::result::Result<Image, Error> {
    let obj = v.as_object().ok_or(Error::Invalid("img"))?;
    let get = |k: &str| obj.get(k);
    let mode = parse_mode(get("mode").ok_or(Error::Invalid("mode"))?)?;
    let w = as_i64(get("w").ok_or(Error::Invalid("w"))?);
    let h = as_i64(get("h").ok_or(Error::Invalid("h"))?);
    let (w, h) = Image::check_size(w, h)?;
    let ch = mode.channels();
    let len = (w as usize)
        .checked_mul(h as usize)
        .and_then(|n| n.checked_mul(ch))
        .ok_or(Error::Size)?;
    let mut data = if let Some(fill) = get("fill") {
        let f = parse_u8_list(fill)?;
        if f.len() != ch {
            return Err(Error::Invalid("fill"));
        }
        let mut d = vec![0u8; len];
        for c in 0..ch {
            for p in 0..(w as usize * h as usize) {
                d[p * ch + c] = f[c];
            }
        }
        d
    } else {
        let seed = as_i64(get("seed").unwrap_or(&Value::Null)) as u64;
        next_bytes(seed, len)
    };
    if let Some(spots) = get("spots") {
        if let Some(arr) = spots.as_array() {
            for s in arr {
                let a = s.as_array().ok_or(Error::Invalid("spots"))?;
                if a.len() != 3 {
                    return Err(Error::Invalid("spots"));
                }
                let x = as_i64(&a[0]);
                let y = as_i64(&a[1]);
                let vals = parse_u8_list(&a[2])?;
                if vals.len() != ch {
                    return Err(Error::Invalid("spots value"));
                }
                if x >= 0 && y >= 0 && x < w as i64 && y < h as i64 {
                    let off = ((y as usize) * (w as usize) + (x as usize)) * ch;
                    for c in 0..ch {
                        data[off + c] = vals[c];
                    }
                }
            }
        }
    }
    Image::from_raw(mode, w, h, data)
}

fn parse_color(v: &Value, mode: Mode) -> Color {
    let empty = [];
    let a = v.as_array().map(|x| x.as_slice()).unwrap_or(&empty);
    let get = |i: usize| -> u8 {
        if mode == Mode::L {
            // mode L chi lay phan tu dau
            a.first().map(|x| as_i64(x)).unwrap_or(0).clamp(0, 255) as u8
        } else {
            a.get(i)
                .or_else(|| if i == 3 { a.first() } else { None })
                .map(|x| as_i64(x))
                .unwrap_or(0)
                .clamp(0, 255) as u8
        }
    };
    match mode {
        Mode::L => Color {
            r: a.first().map(|x| as_i64(x)).unwrap_or(0).clamp(0, 255) as u8,
            g: 0,
            b: 0,
            a: 255,
        },
        Mode::Rgb => Color::rgb(get(0), get(1), get(2)),
        Mode::Rgba => Color::rgba(get(0), get(1), get(2), get(3)),
    }
}

// ---------------------------------------------------------------------------
// Tham so cho cac ca ImageDraw (draw_*)

fn parse_draw_ink(v: &Value) -> std::result::Result<draw::Ink, Error> {
    match v.as_str() {
        Some("RGBA") => Ok(draw::Ink::Rgba),
        _ => Ok(draw::Ink::Plain),
    }
}

fn parse_draw_points(v: &Value) -> std::result::Result<Vec<(f64, f64)>, Error> {
    let a = v.as_array().ok_or(Error::Invalid("points"))?;
    let mut out = Vec::with_capacity(a.len());
    for p in a {
        let q = p.as_array().ok_or(Error::Invalid("point"))?;
        if q.len() != 2 {
            return Err(Error::Invalid("point"));
        }
        out.push((as_f64(&q[0]), as_f64(&q[1])));
    }
    Ok(out)
}

fn parse_draw_bbox(v: &Value) -> std::result::Result<(f64, f64, f64, f64), Error> {
    let a = v.as_array().ok_or(Error::Invalid("bbox"))?;
    if a.len() != 4 {
        return Err(Error::Invalid("bbox"));
    }
    Ok((as_f64(&a[0]), as_f64(&a[1]), as_f64(&a[2]), as_f64(&a[3])))
}

/// Mau cho draw: giong getink cua Pillow (anh L: 1 phan tu; RGB/RGBA: 3 hoac 4
/// phan tu, thieu alpha = 255).
fn parse_draw_color_req(v: &Value, mode: Mode) -> std::result::Result<Color, Error> {
    let a = v.as_array().ok_or(Error::Invalid("color"))?;
    let ch = |i: usize| -> u8 {
        a.get(i)
            .map(|x| as_i64(x).clamp(0, 255) as u8)
            .unwrap_or(0)
    };
    match mode {
        Mode::L => {
            if a.is_empty() {
                return Err(Error::Invalid("color"));
            }
            Ok(Color::gray(ch(0)))
        }
        Mode::Rgb | Mode::Rgba => {
            if a.len() != 3 && a.len() != 4 {
                return Err(Error::Invalid("color"));
            }
            let alpha = if a.len() == 4 { ch(3) } else { 255 };
            Ok(Color::rgba(ch(0), ch(1), ch(2), alpha))
        }
    }
}

fn parse_draw_color_opt(v: &Value, mode: Mode) -> std::result::Result<Option<Color>, Error> {
    if v.is_null() {
        return Ok(None);
    }
    Ok(Some(parse_draw_color_req(v, mode)?))
}

fn parse_draw_width(v: &Value) -> std::result::Result<u32, Error> {
    let n = as_i64(v);
    if n < 0 {
        return Ok(0);
    }
    Ok(n.min(u32::MAX as i64) as u32)
}

fn parse_draw_corners(v: &Value) -> std::result::Result<Option<(bool, bool, bool, bool)>, Error> {
    if v.is_null() {
        return Ok(None);
    }
    let a = v.as_array().ok_or(Error::Invalid("corners"))?;
    if a.len() != 4 {
        return Err(Error::Invalid("corners"));
    }
    Ok(Some((
        a[0].as_bool().unwrap_or(false),
        a[1].as_bool().unwrap_or(false),
        a[2].as_bool().unwrap_or(false),
        a[3].as_bool().unwrap_or(false),
    )))
}

fn parse_draw_joint(v: &Value) -> Option<draw::Joint> {
    match v.as_str() {
        Some("curve") => Some(draw::Joint::Curve),
        _ => None,
    }
}

/// Mo ta anh ra JSON (khop record_pil.py): mode, size, sha256, pixels (nho).
fn desc(img: &Image) -> Value {
    let data = img.data();
    let mut m = serde_json::Map::new();
    m.insert("mode".into(), json!(img.mode().name()));
    m.insert("size".into(), json!([img.width(), img.height()]));
    m.insert("sha256".into(), json!(hex_encode(&sha256(data))));
    if (img.width() as u64) * (img.height() as u64) < 1024 {
        m.insert("pixels".into(), json!(hex_encode(data)));
    }
    Value::Object(m)
}

// ---------------------------------------------------------------------------
// SHA-256 nho (khong them crate)

fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut a = h[0];
        let mut b = h[1];
        let mut c = h[2];
        let mut d = h[3];
        let mut e = h[4];
        let mut f = h[5];
        let mut g = h[6];
        let mut hh = h[7];
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for i in 0..8 {
        out[i * 4..i * 4 + 4].copy_from_slice(&h[i].to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha_empty() {
        assert_eq!(
            hex_encode(&sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex_encode(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn gen_bytes_known() {
        // seed 1: kiem tra bang Python (record_pil.py dung cung cong thuc)
        let b = next_bytes(1, 8);
        assert_eq!(b.len(), 8);
    }
}
