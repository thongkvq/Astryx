//! Test so khop ve chu Rust voi mau Python trong `parity/text.jsonl`.
//! Moi dong: {"fn": ..., "args": [...], "out": ...} hoac "err": "TenLoi".
//! So do/kich thuoc/do lech goc so khop tuyet doi; diem anh cho sai lech
//! nho: toi da 2 % byte lech qua 2, khong byte nao lech qua 24.

use std::env;
use std::fs;
use std::path::PathBuf;

use astryx_render::text::{self, Fill, Font};
use base64::Engine as _;
use serde_json::{json, Value};

fn font_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../turzx/fonts"))
}

fn strict_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            if x.is_f64() != y.is_f64() {
                return false;
            }
            if x.is_f64() {
                x.as_f64().unwrap().to_bits() == y.as_f64().unwrap().to_bits()
            } else {
                x == y
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| strict_eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y.iter())
                    .all(|((ka, va), (kb, vb))| ka == kb && strict_eq(va, vb))
        }
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Null, Value::Null) => true,
        _ => false,
    }
}

fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 200 {
        format!("{}...", &s[..200])
    } else {
        s
    }
}

fn from_b64(s: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD
        .decode(s)
        .map_err(|e| format!("base64: {e}"))
}

/// Giai PNG thanh diem anh tho theo so kenh mong muon.
fn decode_png(s: &str, channels: usize) -> Result<(usize, usize, Vec<u8>), String> {
    if s.is_empty() {
        return Ok((0, 0, Vec::new()));
    }
    let raw = from_b64(s)?;
    let img = image::load_from_memory(&raw).map_err(|e| format!("png: {e}"))?;
    let (w, h) = (img.width() as usize, img.height() as usize);
    let px = match channels {
        1 => img.into_luma8().into_raw(),
        3 => img.into_rgb8().into_raw(),
        4 => img.into_rgba8().into_raw(),
        _ => return Err(format!("kenh {channels} khong ho tro")),
    };
    Ok((w, h, px))
}

struct ImgStat {
    bytes: usize,
    over2: usize,
    maxd: i32,
    sum: u64,
}

/// So diem anh: do dai phai bang; lech > 24 la loi; so byte lech > 2 <= 2 %.
fn compare_pixels(exp: &[u8], act: &[u8]) -> Result<ImgStat, String> {
    if exp.len() != act.len() {
        return Err(format!("diem anh: do dai {} != {}", exp.len(), act.len()));
    }
    let mut st = ImgStat {
        bytes: exp.len(),
        over2: 0,
        maxd: 0,
        sum: 0,
    };
    let mut over24 = 0usize;
    for (a, b) in exp.iter().zip(act.iter()) {
        let d = (*a as i32 - *b as i32).abs();
        if d > 24 {
            over24 += 1;
        }
        if d > 2 {
            st.over2 += 1;
        }
        if d > st.maxd {
            st.maxd = d;
        }
        st.sum += d as u64;
    }
    if over24 > 0 {
        return Err(format!(
            "diem anh: {over24} byte lech qua 24 (max {}), {}/{} byte lech qua 2",
            st.maxd, st.over2, st.bytes
        ));
    }
    if st.bytes > 0 && st.over2 * 100 > st.bytes * 2 {
        return Err(format!(
            "diem anh: {}/{} byte lech qua 2 (> 2 %), max {}",
            st.over2, st.bytes, st.maxd
        ));
    }
    Ok(st)
}

fn arg_u64(v: &Value) -> Result<u64, String> {
    match v {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                if i >= 0 {
                    return Ok(i as u64);
                }
            }
            Err(format!("so khong hop le: {v}"))
        }
        _ => Err(format!("khong phai so: {v}")),
    }
}

fn arg_i32(v: &Value) -> Result<i32, String> {
    match v {
        Value::Number(n) => n
            .as_i64()
            .and_then(|i| i32::try_from(i).ok())
            .ok_or_else(|| format!("so khong hop le: {v}")),
        _ => Err(format!("khong phai so: {v}")),
    }
}

fn arg_f64(v: &Value) -> Result<f64, String> {
    match v {
        Value::Number(n) => n.as_f64().ok_or_else(|| format!("so khong hop le: {v}")),
        _ => Err(format!("khong phai so: {v}")),
    }
}

fn arg_str(v: &Value) -> Result<String, String> {
    match v {
        Value::String(s) => Ok(s.clone()),
        _ => Err(format!("khong phai chuoi: {}", short(v))),
    }
}

fn opt_str(v: &Value) -> Result<Option<String>, String> {
    match v {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s.clone())),
        _ => Err(format!("khong phai chuoi/null: {}", short(v))),
    }
}

fn opt_start(v: &Value) -> Result<Option<(f64, f64)>, String> {
    match v {
        Value::Null => Ok(None),
        Value::Array(a) if a.len() == 2 => Ok(Some((arg_f64(&a[0])?, arg_f64(&a[1])?))),
        _ => Err(format!("start khong hop le: {}", short(v))),
    }
}

fn parse_fill(mode: &str, v: &Value) -> Result<Fill, String> {
    match mode {
        "L" => {
            let g = match v {
                Value::Number(n) => n.as_i64().ok_or("fill L khong hop le")?,
                _ => return Err("fill L khong hop le".into()),
            };
            Ok(Fill::Gray(g.clamp(0, 255) as u8))
        }
        "RGB" => {
            let a = v.as_array().ok_or("fill RGB khong hop le")?;
            if a.len() < 3 {
                return Err("fill RGB thieu kenh".into());
            }
            let mut c = [0u8; 3];
            for i in 0..3 {
                c[i] = arg_u64(&a[i])?.min(255) as u8;
            }
            Ok(Fill::Rgb(c))
        }
        "RGBA" => {
            let a = v.as_array().ok_or("fill RGBA khong hop le")?;
            if a.len() < 4 {
                return Err("fill RGBA thieu kenh".into());
            }
            let mut c = [0u8; 4];
            for i in 0..4 {
                c[i] = arg_u64(&a[i])?.min(255) as u8;
            }
            Ok(Fill::Rgba(c))
        }
        _ => Err(format!("mode {mode} khong ho tro")),
    }
}

fn kind_of(e: &text::TextError) -> &'static str {
    use text::TextError::*;
    match e {
        InvalidSize => "ValueError",
        InvalidStart | InvalidAnchor | InvalidStroke => "ValueError",
        InvalidFont | MissingFont => "OSError",
        InvalidVariation => "OSError",
        TooLarge => "OverflowError",
        Hint => "OSError",
        InvalidBuffer => "ValueError",
    }
}

struct EvalOut {
    val: Value,
    pixels: Option<Vec<u8>>,
    channels: usize,
}

impl EvalOut {
    fn plain(val: Value) -> Self {
        Self {
            val,
            pixels: None,
            channels: 0,
        }
    }
    fn image(val: Value, pixels: Vec<u8>, channels: usize) -> Self {
        Self {
            val,
            pixels: Some(pixels),
            channels,
        }
    }
}

fn eval(fn_name: &str, args: &[Value]) -> Result<EvalOut, String> {
    let dir = font_dir();
    let need = |n: usize| -> Result<(), String> {
        if args.len() < n {
            Err(format!("{fn_name}: thieu tham so ({} < {n})", args.len()))
        } else {
            Ok(())
        }
    };
    match fn_name {
        "text.fonts" => Ok(EvalOut::plain(json!(text::fonts()))),
        "text.font_path" => {
            need(1)?;
            let nm = arg_str(&args[0])?;
            let out = text::font_path(&nm, &dir)
                .and_then(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()));
            match out {
                Some(s) => Ok(EvalOut::plain(Value::String(s))),
                None => Ok(EvalOut::plain(Value::Null)),
            }
        }
        "text.load" => {
            need(2)?;
            let nm = arg_str(&args[0])?;
            let size = arg_i32(&args[1])?;
            let path = text::font_path(&nm, &dir).ok_or_else(|| "OSError".to_string())?;
            let bytes = fs::read(&path).map_err(|_| "OSError".to_string())?;
            match Font::load(&bytes, size as f32) {
                Ok(f) => {
                    let (a, d) = f.getmetrics();
                    Ok(EvalOut::plain(json!({ "metrics": [a, d] })))
                }
                Err(e) => Err(kind_of(&e).to_string()),
            }
        }
        "text.get_font" => {
            need(2)?;
            let nm = opt_str(&args[0])?;
            let size = arg_i32(&args[1])?;
            let f = text::get_font(nm.as_deref(), size, &dir).map_err(|e| kind_of(&e))?;
            let (a, d) = f.getmetrics();
            let len = f.getlength("Ág").map_err(|e| kind_of(&e))?;
            let bbox = f.getbbox("Ág", None).map_err(|e| kind_of(&e))?;
            let bbox_ls = f.getbbox("Ág", Some("ls")).map_err(|e| kind_of(&e))?;
            Ok(EvalOut::plain(json!({
                "size": size.max(1) as i64,
                "metrics": [a, d],
                "len": len,
                "bbox": [bbox.0, bbox.1, bbox.2, bbox.3],
                "bbox_ls": [bbox_ls.0, bbox_ls.1, bbox_ls.2, bbox_ls.3],
            })))
        }
        "text.getmetrics" => {
            need(2)?;
            let nm = arg_str(&args[0])?;
            let size = arg_i32(&args[1])?;
            let f = text::get_font(Some(&nm), size, &dir).map_err(|e| kind_of(&e))?;
            let (a, d) = f.getmetrics();
            Ok(EvalOut::plain(json!([a, d])))
        }
        "text.getlength" => {
            need(3)?;
            let nm = arg_str(&args[0])?;
            let size = arg_i32(&args[1])?;
            let txt = arg_str(&args[2])?;
            let f = text::get_font(Some(&nm), size, &dir).map_err(|e| kind_of(&e))?;
            let v = f.getlength(&txt).map_err(|e| kind_of(&e))?;
            Ok(EvalOut::plain(json!(v)))
        }
        "text.getbbox" => {
            need(4)?;
            let nm = arg_str(&args[0])?;
            let size = arg_i32(&args[1])?;
            let txt = arg_str(&args[2])?;
            let anchor = opt_str(&args[3])?;
            let f = text::get_font(Some(&nm), size, &dir).map_err(|e| kind_of(&e))?;
            let b = f
                .getbbox(&txt, anchor.as_deref())
                .map_err(|e| kind_of(&e))?;
            Ok(EvalOut::plain(json!([b.0, b.1, b.2, b.3])))
        }
        "text.getmask" => {
            need(5)?;
            let nm = arg_str(&args[0])?;
            let size = arg_i32(&args[1])?;
            let txt = arg_str(&args[2])?;
            let anchor = opt_str(&args[3])?;
            let start = opt_start(&args[4])?;
            let f = text::get_font(Some(&nm), size, &dir).map_err(|e| kind_of(&e))?;
            let m = f
                .getmask(&txt, anchor.as_deref(), start)
                .map_err(|e| kind_of(&e))?;
            Ok(EvalOut::image(
                json!({ "w": m.width, "h": m.height, "dx": m.x, "dy": m.y }),
                m.pixels,
                1,
            ))
        }
        "text.line_height" => {
            need(2)?;
            let nm = arg_str(&args[0])?;
            let size = arg_i32(&args[1])?;
            let f = text::get_font(Some(&nm), size, &dir).map_err(|e| kind_of(&e))?;
            Ok(EvalOut::plain(json!(text::line_height(&f))))
        }
        "text.text_bbox" => {
            need(3)?;
            let nm = arg_str(&args[0])?;
            let size = arg_i32(&args[1])?;
            let txt = arg_str(&args[2])?;
            let f = text::get_font(Some(&nm), size, &dir).map_err(|e| kind_of(&e))?;
            let b = text::text_bbox(&f, &txt);
            Ok(EvalOut::plain(json!([b.0, b.1, b.2, b.3])))
        }
        "text.measure_line" => {
            need(4)?;
            let nm = arg_str(&args[0])?;
            let size = arg_i32(&args[1])?;
            let line = arg_str(&args[2])?;
            let ls = arg_f64(&args[3])?;
            let f = text::get_font(Some(&nm), size, &dir).map_err(|e| kind_of(&e))?;
            Ok(EvalOut::plain(json!(text::measure_line(&f, &line, ls))))
        }
        "text.fit_font" => {
            need(7)?;
            let nm = arg_str(&args[0])?;
            let size = arg_i32(&args[1])?;
            let txt = arg_str(&args[2])?;
            let max_w = arg_f64(&args[3])?;
            let max_h = arg_f64(&args[4])?;
            let min_size = arg_i32(&args[5])?;
            let ls = arg_f64(&args[6])?;
            let ff = text::fit_font(&nm, size, &txt, max_w, max_h, min_size, ls, &dir)
                .map_err(|e| kind_of(&e))?;
            let (a, d) = ff.font.getmetrics();
            Ok(EvalOut::plain(json!({
                "size": ff.size,
                "lines": ff.lines,
                "line_h": ff.line_height,
                "metrics": [a, d],
            })))
        }
        "text.draw_text" => {
            need(11)?;
            let nm = arg_str(&args[0])?;
            let size = arg_i32(&args[1])?;
            let txt = arg_str(&args[2])?;
            let anchor = opt_str(&args[3])?;
            let x = arg_f64(&args[4])?;
            let y = arg_f64(&args[5])?;
            let mode = arg_str(&args[6])?;
            let channels = match mode.as_str() {
                "L" => 1usize,
                "RGB" => 3,
                "RGBA" => 4,
                _ => return Err(format!("mode {mode} khong ho tro")),
            };
            let fill = parse_fill(&mode, &args[7])?;
            let w = arg_u64(&args[8])? as usize;
            let h = arg_u64(&args[9])? as usize;
            let bg_b64 = arg_str(&args[10])?;
            let (bw, bh, mut buf) = decode_png(&bg_b64, channels)?;
            if bw != w || bh != h {
                return Err(format!("anh nen {bw}x{bh} != {w}x{h}"));
            }
            let f = text::get_font(Some(&nm), size, &dir).map_err(|e| kind_of(&e))?;
            f.draw_text(
                &mut buf,
                w,
                h,
                channels,
                x,
                y,
                &txt,
                fill,
                anchor.as_deref(),
            )
            .map_err(|e| kind_of(&e))?;
            Ok(EvalOut::image(json!({}), buf, channels))
        }
        "text.getbbox_stroke" => {
            need(5)?;
            let nm = arg_str(&args[0])?;
            let size = arg_i32(&args[1])?;
            let txt = arg_str(&args[2])?;
            let anchor = opt_str(&args[3])?;
            let sw = arg_f64(&args[4])?;
            let f = text::get_font(Some(&nm), size, &dir).map_err(|e| kind_of(&e))?;
            let b = f
                .getbbox_stroke(&txt, anchor.as_deref(), sw)
                .map_err(|e| kind_of(&e))?;
            Ok(EvalOut::plain(json!([b.0, b.1, b.2, b.3])))
        }
        "text.getmask_stroke" => {
            need(6)?;
            let nm = arg_str(&args[0])?;
            let size = arg_i32(&args[1])?;
            let txt = arg_str(&args[2])?;
            let anchor = opt_str(&args[3])?;
            let start = opt_start(&args[4])?;
            let sw = arg_f64(&args[5])?;
            let f = text::get_font(Some(&nm), size, &dir).map_err(|e| kind_of(&e))?;
            let m = f
                .getmask_stroke(&txt, anchor.as_deref(), start, sw)
                .map_err(|e| kind_of(&e))?;
            Ok(EvalOut::image(
                json!({ "w": m.width, "h": m.height, "dx": m.x, "dy": m.y }),
                m.pixels,
                1,
            ))
        }
        "text.draw_text_stroke" => {
            need(13)?;
            let nm = arg_str(&args[0])?;
            let size = arg_i32(&args[1])?;
            let txt = arg_str(&args[2])?;
            let anchor = opt_str(&args[3])?;
            let x = arg_f64(&args[4])?;
            let y = arg_f64(&args[5])?;
            let mode = arg_str(&args[6])?;
            let channels = match mode.as_str() {
                "L" => 1usize,
                "RGB" => 3,
                "RGBA" => 4,
                _ => return Err(format!("mode {mode} khong ho tro")),
            };
            let fill = parse_fill(&mode, &args[7])?;
            let stroke_fill = if args[8].is_null() {
                None
            } else {
                Some(parse_fill(&mode, &args[8])?)
            };
            let sw = arg_f64(&args[9])?;
            let w = arg_u64(&args[10])? as usize;
            let h = arg_u64(&args[11])? as usize;
            let bg_b64 = arg_str(&args[12])?;
            let (bw, bh, mut buf) = decode_png(&bg_b64, channels)?;
            if bw != w || bh != h {
                return Err(format!("anh nen {bw}x{bh} != {w}x{h}"));
            }
            let f = text::get_font(Some(&nm), size, &dir).map_err(|e| kind_of(&e))?;
            f.draw_text_stroke(
                &mut buf,
                w,
                h,
                channels,
                x,
                y,
                &txt,
                fill,
                anchor.as_deref(),
                sw,
                stroke_fill,
            )
            .map_err(|e| kind_of(&e))?;
            Ok(EvalOut::image(json!({}), buf, channels))
        }
        "text.var_names" => {
            need(1)?;
            let path = arg_str(&args[0])?;
            let bytes = fs::read(&path).map_err(|_| "OSError".to_string())?;
            match text::variation_names(&bytes) {
                Ok(names) => Ok(EvalOut::plain(json!(names))),
                Err(e) => Err(kind_of(&e).to_string()),
            }
        }
        "text.var_load" => {
            need(3)?;
            let path = arg_str(&args[0])?;
            let size = arg_i32(&args[1])?;
            let nm = arg_str(&args[2])?;
            let bytes = fs::read(&path).map_err(|_| "OSError".to_string())?;
            match Font::load_variation(&bytes, size as f32, &nm) {
                Ok(f) => {
                    let (a, d) = f.getmetrics();
                    Ok(EvalOut::plain(json!({ "metrics": [a, d] })))
                }
                Err(e) => Err(kind_of(&e).to_string()),
            }
        }
        "text.var_getlength" => {
            need(4)?;
            let path = arg_str(&args[0])?;
            let size = arg_i32(&args[1])?;
            let nm = arg_str(&args[2])?;
            let txt = arg_str(&args[3])?;
            let bytes = fs::read(&path).map_err(|_| "OSError".to_string())?;
            let f = Font::load_variation(&bytes, size as f32, &nm)
                .map_err(|e| kind_of(&e))?;
            let v = f.getlength(&txt).map_err(|e| kind_of(&e))?;
            Ok(EvalOut::plain(json!(v)))
        }
        "text.var_getbbox" => {
            need(6)?;
            let path = arg_str(&args[0])?;
            let size = arg_i32(&args[1])?;
            let nm = arg_str(&args[2])?;
            let txt = arg_str(&args[3])?;
            let anchor = opt_str(&args[4])?;
            let sw = arg_f64(&args[5])?;
            let bytes = fs::read(&path).map_err(|_| "OSError".to_string())?;
            let f = Font::load_variation(&bytes, size as f32, &nm)
                .map_err(|e| kind_of(&e))?;
            let b = f
                .getbbox_stroke(&txt, anchor.as_deref(), sw)
                .map_err(|e| kind_of(&e))?;
            Ok(EvalOut::plain(json!([b.0, b.1, b.2, b.3])))
        }
        "text.var_getmask" => {
            need(7)?;
            let path = arg_str(&args[0])?;
            let size = arg_i32(&args[1])?;
            let nm = arg_str(&args[2])?;
            let txt = arg_str(&args[3])?;
            let anchor = opt_str(&args[4])?;
            let start = opt_start(&args[5])?;
            let sw = arg_f64(&args[6])?;
            let bytes = fs::read(&path).map_err(|_| "OSError".to_string())?;
            let f = Font::load_variation(&bytes, size as f32, &nm)
                .map_err(|e| kind_of(&e))?;
            let m = f
                .getmask_stroke(&txt, anchor.as_deref(), start, sw)
                .map_err(|e| kind_of(&e))?;
            Ok(EvalOut::image(
                json!({ "w": m.width, "h": m.height, "dx": m.x, "dy": m.y }),
                m.pixels,
                1,
            ))
        }
        "text.var_draw_text" => {
            need(14)?;
            let path = arg_str(&args[0])?;
            let size = arg_i32(&args[1])?;
            let nm = arg_str(&args[2])?;
            let txt = arg_str(&args[3])?;
            let anchor = opt_str(&args[4])?;
            let x = arg_f64(&args[5])?;
            let y = arg_f64(&args[6])?;
            let mode = arg_str(&args[7])?;
            let channels = match mode.as_str() {
                "L" => 1usize,
                "RGB" => 3,
                "RGBA" => 4,
                _ => return Err(format!("mode {mode} khong ho tro")),
            };
            let fill = parse_fill(&mode, &args[8])?;
            let stroke_fill = if args[9].is_null() {
                None
            } else {
                Some(parse_fill(&mode, &args[9])?)
            };
            let sw = arg_f64(&args[10])?;
            let w = arg_u64(&args[11])? as usize;
            let h = arg_u64(&args[12])? as usize;
            let bg_b64 = arg_str(&args[13])?;
            let (bw, bh, mut buf) = decode_png(&bg_b64, channels)?;
            if bw != w || bh != h {
                return Err(format!("anh nen {bw}x{bh} != {w}x{h}"));
            }
            let bytes = fs::read(&path).map_err(|_| "OSError".to_string())?;
            let f = Font::load_variation(&bytes, size as f32, &nm)
                .map_err(|e| kind_of(&e))?;
            f.draw_text_stroke(
                &mut buf,
                w,
                h,
                channels,
                x,
                y,
                &txt,
                fill,
                anchor.as_deref(),
                sw,
                stroke_fill,
            )
            .map_err(|e| kind_of(&e))?;
            Ok(EvalOut::image(json!({}), buf, channels))
        }
        _ => Err(format!("fn {fn_name} khong ho tro")),
    }
}

fn is_mask_fn(name: &str) -> bool {
    matches!(name, "text.getmask" | "text.getmask_stroke" | "text.var_getmask")
}

fn is_draw_fn(name: &str) -> bool {
    matches!(name, "text.draw_text" | "text.draw_text_stroke" | "text.var_draw_text")
}

type Dist = std::collections::BTreeMap<(String, String, i64), (usize, usize, i32, u64)>;

#[test]
fn parity_text() {
    let path = env::var("ASTRYX_PARITY_TEXT").unwrap_or_else(|_| {
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../parity/text.jsonl").to_string()
    });
    let filter = env::var("ASTRYX_PARITY_FN").ok();
    let mut sources: Vec<String> = vec![path];
    match env::var("ASTRYX_PARITY_VARFONT") {
        Ok(p) if !p.is_empty() => sources.push(p),
        _ => eprintln!(
            "bo qua mau font bien the: chua dat ASTRYX_PARITY_VARFONT"
        ),
    }
    let mut total = 0usize;
    let mut failed = 0usize;
    let mut by_fn: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
    let mut details = Vec::new();
    let mut dist: Dist = Default::default();
    for src in &sources {
        let text_data =
            fs::read_to_string(src).unwrap_or_else(|e| panic!("doc {src}: {e}"));
        for (lineno, line) in text_data.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let case: Value = match serde_json::from_str(line) {
                Ok(v) => v,
                Err(e) => panic!("{src}:{}: {e}", lineno + 1),
            };
            let name = case.get("fn").and_then(Value::as_str).unwrap_or("");
            if let Some(f) = &filter {
                if !name.contains(f.as_str()) {
                    continue;
                }
            }
            total += 1;
            let args = case
                .get("args")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let got = eval(name, args);
            let entry = by_fn.entry(name.to_string()).or_insert((0, 0));
            entry.0 += 1;
            let mut stat: Option<ImgStat> = None;
            let res: std::result::Result<(), String> = if let Some(err) = case.get("err") {
                let want = err.as_str().unwrap_or("");
                match &got {
                    Err(kind) if kind == want => Ok(()),
                    Err(kind) => Err(format!("loi: cho {want}, duoc {kind}")),
                    Ok(_) => Err(format!("loi: cho {want}, duoc ok")),
                }
            } else {
                let want = case.get("out").unwrap_or(&Value::Null);
                match got {
                    Err(kind) => Err(format!("cho ok, duoc loi {kind}")),
                    Ok(eo) => {
                        if is_mask_fn(name) || is_draw_fn(name) {
                            match compare_image_case(name, want, &eo) {
                                Ok(s) => {
                                    stat = Some(s);
                                    Ok(())
                                }
                                Err(e) => Err(e),
                            }
                        } else if name == "text.font_path" {
                            match compare_font_path(want, &eo.val) {
                                Ok(()) => Ok(()),
                                Err(e) => Err(e),
                            }
                        } else {
                            compare_strict(want, &eo.val, "out")
                        }
                    }
                }
            };
            if let Some(st) = &stat {
                let is_var = name.starts_with("text.var_");
                let (font, size) = if is_var {
                    (
                        args.get(2).and_then(Value::as_str).unwrap_or(""),
                        args.get(1).and_then(Value::as_i64).unwrap_or(-1),
                    )
                } else {
                    (
                        args.first().and_then(Value::as_str).unwrap_or(""),
                        args.get(1).and_then(Value::as_i64).unwrap_or(-1),
                    )
                };
                let kind = if is_draw_fn(name) { "draw" } else { "mask" };
                let e = dist
                    .entry((kind.to_string(), font.to_string(), size))
                    .or_insert((0, 0, 0, 0));
                e.0 += st.bytes;
                e.1 += st.over2;
                e.2 = e.2.max(st.maxd);
                e.3 += st.sum;
            }
            if let Err(msg) = res {
                failed += 1;
                entry.1 += 1;
                if details.len() < 40 {
                    details.push(format!(
                        "{src}:{} fn={} fn_args={} -> {}",
                        lineno + 1,
                        name,
                        short(case.get("args").unwrap_or(&Value::Null)),
                        msg
                    ));
                }
            }
        }
    }
    // Phan bo sai lech diem anh theo font va co (in khi chay voi --nocapture).
    if failed == 0 || !dist.is_empty() {
        eprintln!("--- phan bo lech diem anh (mask/draw: byte, >2, max, tb) ---");
        for ((kind, font, size), (bytes, over2, maxd, sum)) in &dist {
            let mean = if *bytes > 0 {
                *sum as f64 / *bytes as f64
            } else {
                0.0
            };
            eprintln!(
                "  {kind} {font} {size}: bytes={bytes} over2={over2} max={maxd} mean={mean:.4}"
            );
        }
    }
    if failed > 0 {
        for d in &details {
            eprintln!("FAIL {d}");
        }
        eprintln!("--- theo fn (tong, hong) ---");
        for (k, (n, f)) in &by_fn {
            if *f > 0 {
                eprintln!("  {k}: {n} ca, {f} hong");
            }
        }
    }
    eprintln!("parity_text: {total} ca, {failed} hong, {} fn", by_fn.len());
    assert_eq!(failed, 0, "parity_text co {failed}/{total} ca lech");
}

fn compare_image_case(
    name: &str,
    want: &Value,
    eo: &EvalOut,
) -> std::result::Result<ImgStat, String> {
    let eo_obj = want.as_object().ok_or("out khong phai object")?;
    let ao_obj = eo.val.as_object().ok_or("actual khong phai object")?;
    for (k, v) in eo_obj {
        if k == "png" {
            continue;
        }
        match ao_obj.get(k) {
            Some(av) if strict_eq(v, av) => {}
            Some(av) => return Err(format!("{k}: {} != {}", short(v), short(av))),
            None => return Err(format!("thieu khoa {k}")),
        }
    }
    for k in ao_obj.keys() {
        if !eo_obj.contains_key(k) {
            return Err(format!("co khoa thua {k}"));
        }
    }
    let eb64 = eo_obj.get("png").and_then(Value::as_str).ok_or("thieu png")?;
    // Anh rong (mot chieu = 0) luu png = ""; khong the so diem anh.
    if eb64.is_empty() {
        let ap = eo.pixels.as_deref().unwrap_or(&[]);
        if !ap.is_empty() {
            return Err(format!(
                "png rong nhung actual co {} byte",
                ap.len()
            ));
        }
        return Ok(ImgStat {
            bytes: 0,
            over2: 0,
            maxd: 0,
            sum: 0,
        });
    }
    let (ew, eh, ep) = decode_png(eb64, eo.channels)?;
    if is_mask_fn(name) {
        let w = eo_obj.get("w").and_then(Value::as_u64).unwrap_or(0) as usize;
        let h = eo_obj.get("h").and_then(Value::as_u64).unwrap_or(0) as usize;
        if ew != w || eh != h {
            return Err(format!("png {ew}x{eh} != {w}x{h}"));
        }
    }
    let ap = eo.pixels.as_deref().unwrap_or(&[]);
    compare_pixels(&ep, ap)
}

fn compare_font_path(want: &Value, act: &Value) -> std::result::Result<(), String> {
    if strict_eq(want, act) {
        return Ok(());
    }
    // Windows tra ten file theo cach goi, khac hoa thuong voi file ghi tren Linux.
    #[cfg(windows)]
    {
        if let (Value::String(a), Value::String(b)) = (want, act) {
            if a.to_lowercase() == b.to_lowercase() {
                return Ok(());
            }
        }
    }
    Err(format!("out: {} != {}", short(want), short(act)))
}

fn compare_strict(exp: &Value, act: &Value, path: &str) -> std::result::Result<(), String> {
    if strict_eq(exp, act) {
        return Ok(());
    }
    match (exp, act) {
        (Value::Object(eo), Value::Object(ao)) => {
            for (k, v) in eo {
                let av = ao
                    .get(k)
                    .ok_or_else(|| format!("{path}.{k}: actual thieu khoa"))?;
                compare_strict(v, av, &format!("{path}.{k}"))?;
            }
            for k in ao.keys() {
                if !eo.contains_key(k) {
                    return Err(format!("{path}: actual co khoa thua {k}"));
                }
            }
            let ek: Vec<&String> = eo.keys().collect();
            let ak: Vec<&String> = ao.keys().collect();
            if ek == ak {
                Ok(())
            } else {
                Err(format!("{path}: thu tu khoa khac"))
            }
        }
        (Value::Array(ea), Value::Array(aa)) => {
            if ea.len() != aa.len() {
                return Err(format!("{path}: do dai {} != {}", ea.len(), aa.len()));
            }
            for (i, (x, y)) in ea.iter().zip(aa.iter()).enumerate() {
                compare_strict(x, y, &format!("{path}[{i}]"))?;
            }
            Ok(())
        }
        _ => Err(format!("{path}: {} != {}", short(exp), short(act))),
    }
}


