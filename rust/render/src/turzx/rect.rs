//! Khung chu nhat, hoa tiet va gradient lang kinh cua bo ve TURZX.

use std::collections::VecDeque;

use super::util::*;
use crate::pil::core::{Box as PBox, PasteSrc};
use crate::pil::draw::Ink;
use crate::pil::filter::gaussian_blur;
use crate::pil::{chops, Color, Image, Mode};

const PRISM_STOPS: [[f64; 3]; 3] = [
    [255.0, 10.0, 43.0],
    [138.0, 43.0, 226.0],
    [0.0, 180.0, 255.0],
];

/// Gia tri `np.linspace(0.0, 1.0, n, dtype=np.float32)` (tinh f64 roi ep f32).
fn linspace_f32(i: usize, n: usize) -> f32 {
    if n <= 1 {
        return 0.0;
    }
    if i >= n - 1 {
        return 1.0;
    }
    let step = 1.0f64 / ((n - 1) as f64);
    ((i as f64) * step) as f32
}

fn clamp01(x: f32) -> f32 {
    if x < 0.0 {
        0.0
    } else if x > 1.0 {
        1.0
    } else {
        x
    }
}

fn astype_u8(x: f32) -> u8 {
    let v = if x < 0.0 {
        0.0
    } else if x > 255.0 {
        255.0
    } else {
        x
    };
    v as u8
}

/// Tao anh RGBA gradient lang kinh (giong nhanh numpy cua Python).
pub fn make_prism_image(w: i32, h: i32, direction: &str, alpha: i64) -> Res<Image> {
    let w = w.max(1) as usize;
    let h = h.max(1) as usize;
    let a = alpha.clamp(0, 255) as u8;
    let mut out = vec![0u8; w * h * 4];
    let d = direction;
    let mut t = vec![0.0f32; w * h];
    if d == "vertical" {
        for y in 0..h {
            let v = linspace_f32(y, h);
            for x in 0..w {
                t[y * w + x] = v;
            }
        }
    } else if d == "diagonal" {
        let xs: Vec<f32> = (0..w).map(|x| linspace_f32(x, w)).collect();
        let ys: Vec<f32> = (0..h).map(|y| linspace_f32(y, h)).collect();
        for y in 0..h {
            for x in 0..w {
                t[y * w + x] = (xs[x] + ys[y]) * 0.5f32;
            }
        }
    } else {
        let xs: Vec<f32> = (0..w).map(|x| linspace_f32(x, w)).collect();
        for y in 0..h {
            for x in 0..w {
                t[y * w + x] = xs[x];
            }
        }
    }
    for i in 0..w * h {
        let ti = t[i];
        let u1 = clamp01(ti * 2.0f32);
        let u2 = clamp01((ti - 0.5f32) * 2.0f32);
        let lo = ti <= 0.5f32;
        for ch in 0..3 {
            let c0 = PRISM_STOPS[0][ch];
            let c1 = PRISM_STOPS[1][ch];
            let c2 = PRISM_STOPS[2][ch];
            let v = if lo {
                ((c1 - c0) as f32) * u1 + (c0 as f32)
            } else {
                ((c2 - c1) as f32) * u2 + (c1 as f32)
            };
            out[i * 4 + ch] = astype_u8(v + 0.5f32);
        }
        out[i * 4 + 3] = a;
    }
    Image::from_raw(Mode::Rgba, w as u32, h as u32, out)
}

/// Tao anh RGBA gradient tuyen tinh (nhanh numpy cua Python).
pub fn make_linear_gradient(
    w: i32,
    h: i32,
    c1: [u8; 4],
    c2: [u8; 4],
    direction: &str,
    alpha: i64,
) -> Res<Image> {
    let w = w.max(1) as usize;
    let h = h.max(1) as usize;
    let a = alpha.clamp(0, 255) as u8;
    let mut out = vec![0u8; w * h * 4];
    let mut t = vec![0.0f32; w * h];
    if direction == "vertical" {
        for y in 0..h {
            let v = linspace_f32(y, h);
            for x in 0..w {
                t[y * w + x] = v;
            }
        }
    } else if direction == "diagonal" {
        let xs: Vec<f32> = (0..w).map(|x| linspace_f32(x, w)).collect();
        let ys: Vec<f32> = (0..h).map(|y| linspace_f32(y, h)).collect();
        for y in 0..h {
            for x in 0..w {
                t[y * w + x] = (xs[x] + ys[y]) * 0.5f32;
            }
        }
    } else {
        let xs: Vec<f32> = (0..w).map(|x| linspace_f32(x, w)).collect();
        for y in 0..h {
            for x in 0..w {
                t[y * w + x] = xs[x];
            }
        }
    }
    for i in 0..w * h {
        let ti = t[i];
        for ch in 0..3 {
            let v = ((c2[ch] as i64 - c1[ch] as i64) as f32) * ti + (c1[ch] as f32);
            out[i * 4 + ch] = astype_u8(v + 0.5f32);
        }
        out[i * 4 + 3] = a;
    }
    Image::from_raw(Mode::Rgba, w as u32, h as u32, out)
}

/// `_draw_rect_pattern`: lop hoa tiet RGBA (stripes / grid / brushed / hex).
pub fn draw_rect_pattern(
    w: i32,
    h: i32,
    pattern: &str,
    color: [u8; 4],
    palpha: i64,
    spacing: i64,
) -> Res<Image> {
    let w = w.max(1) as usize;
    let h = h.max(1) as usize;
    let pa = palpha.clamp(0, 255) as u8;
    let sp0 = if spacing == 0 { 14 } else { spacing };
    let sp = sp0.clamp(4, 128) as i64;
    let col = [color[0], color[1], color[2], pa];
    if pa == 0 {
        return Image::from_raw(Mode::Rgba, w as u32, h as u32, vec![0u8; w * h * 4]);
    }
    if pattern == "stripes" {
        let mut out = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                if (((x + y) as i64) % sp) < 2 {
                    let off = (y * w + x) * 4;
                    out[off..off + 4].copy_from_slice(&col);
                }
            }
        }
        return Image::from_raw(Mode::Rgba, w as u32, h as u32, out);
    }
    if pattern == "grid" {
        let mut out = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                if (x as i64) % sp == 0 || (y as i64) % sp == 0 {
                    let off = (y * w + x) * 4;
                    out[off..off + 4].copy_from_slice(&col);
                }
            }
        }
        return Image::from_raw(Mode::Rgba, w as u32, h as u32, out);
    }
    if pattern == "brushed" {
        let mut out = vec![0u8; w * h * 4];
        let scale = (14.0f64 / sp as f64) as f32;
        for y in 0..h {
            let iy = y as f32;
            let s1 = ((iy * 1.9f32) * scale).sin();
            let s2 = ((iy * 5.3f32) * scale + 0.7f32).sin();
            let s3 = ((iy * 12.7f32) * scale + 1.9f32).sin();
            let wave = 0.5f32 + 0.28f32 * s1 + 0.14f32 * s2 + 0.08f32 * s3;
            let a = astype_u8(wave * (pa as f32));
            for x in 0..w {
                let off = (y * w + x) * 4;
                out[off] = col[0];
                out[off + 1] = col[1];
                out[off + 2] = col[2];
                out[off + 3] = a;
            }
        }
        return Image::from_raw(Mode::Rgba, w as u32, h as u32, out);
    }
    if pattern == "hex" {
        let r = 6.0f64.max(sp as f64 * 0.65);
        let dx = r * 1.5;
        let dy = r * 3.0f64.sqrt();
        let tw = 4i64.max(py_round_int(dx * 2.0)?);
        let th = 4i64.max(py_round_int(dy)?);
        let tw = i32::try_from(tw).map_err(|_| err("hex tile"))?;
        let th = i32::try_from(th).map_err(|_| err("hex tile"))?;
        let mut tile = Image::new(Mode::Rgba, tw, th, Color::rgba(0, 0, 0, 0))?;
        let centers = [
            (0.0, 0.0),
            (0.0, dy),
            (dx, dy * 0.5),
            (dx * 2.0, 0.0),
            (dx * 2.0, dy),
        ];
        {
            let mut td = tile.draw(Ink::Rgba);
            for &(hcx, hcy) in centers.iter() {
                let mut hpts: Vec<(f64, f64)> = Vec::with_capacity(6);
                for k in 0..6 {
                    let a = (60 * k) as f64 * std::f64::consts::PI / 180.0;
                    hpts.push((hcx + r * a.cos(), hcy + r * a.sin()));
                }
                td.polygon(&hpts, None, Some(rgba_color(col)), 1)?;
            }
        }
        let mut im = Image::new(Mode::Rgba, w as i32, h as i32, Color::rgba(0, 0, 0, 0))?;
        let mut ty = 0i32;
        while ty < h as i32 {
            let mut tx = 0i32;
            while tx < w as i32 {
                im.paste(
                    PasteSrc::Image(&tile),
                    PBox::xy(tx, ty, tw as u32, th as u32),
                    None,
                )?;
                tx += tw;
            }
            ty += th;
        }
        return Ok(im);
    }
    Image::new(Mode::Rgba, w as i32, h as i32, Color::rgba(0, 0, 0, 0))
}

fn chamfer_active(corners: &str) -> [bool; 4] {
    match corners {
        "all" => [true, true, true, true],
        "tl_br" => [true, false, true, false],
        "tr_bl" => [false, true, false, true],
        "tr" => [false, true, false, false],
        "bl" => [false, false, false, true],
        _ => [true, true, true, true],
    }
}

/// `_rect_polygon_points`.
pub fn rect_polygon_points(
    w: i32,
    h: i32,
    chamfer: i64,
    chamfer_corners: &str,
    skew: i64,
) -> Vec<(f64, f64)> {
    let wf = w as f64;
    let hf = h as f64;
    let max_s = (w / 2 - 1).max(0) as i64;
    let s = skew.clamp(-max_s, max_s);
    let corners: Vec<(f64, f64)> = if s > 0 {
        vec![
            (s as f64, 0.0),
            (wf - 1.0, 0.0),
            (wf - 1.0 - s as f64, hf - 1.0),
            (0.0, hf - 1.0),
        ]
    } else if s < 0 {
        vec![
            (0.0, 0.0),
            (wf - 1.0 + s as f64, 0.0),
            (wf - 1.0, hf - 1.0),
            ((-s) as f64, hf - 1.0),
        ]
    } else {
        vec![
            (0.0, 0.0),
            (wf - 1.0, 0.0),
            (wf - 1.0, hf - 1.0),
            (0.0, hf - 1.0),
        ]
    };
    if chamfer <= 0 {
        return corners;
    }
    let active = chamfer_active(chamfer_corners);
    if s == 0 && active == [true, true, true, true] {
        let c = chamfer.min((w / 2) as i64).min((h / 2) as i64) as f64;
        return vec![
            (c, 0.0),
            (wf - 1.0 - c, 0.0),
            (wf - 1.0, c),
            (wf - 1.0, hf - 1.0 - c),
            (wf - 1.0 - c, hf - 1.0),
            (c, hf - 1.0),
            (0.0, hf - 1.0 - c),
            (0.0, c),
        ];
    }
    let c_base = (chamfer as f64)
        .min((w / 2) as f64)
        .min((h / 2) as f64);
    let mut pts: Vec<(f64, f64)> = Vec::new();
    for i in 0..4 {
        let p = corners[i];
        if !active[i] {
            pts.push(p);
            continue;
        }
        let p_prev = corners[(i + 3) % 4];
        let p_next = corners[(i + 1) % 4];
        let dx1 = p_prev.0 - p.0;
        let dy1 = p_prev.1 - p.1;
        let l1 = dx1.hypot(dy1);
        let dx2 = p_next.0 - p.0;
        let dy2 = p_next.1 - p.1;
        let l2 = dx2.hypot(dy2);
        let c1 = if l1 > 0.0 { c_base.min(l1 * 0.45) } else { 0.0 };
        let c2 = if l2 > 0.0 { c_base.min(l2 * 0.45) } else { 0.0 };
        if l1 > 0.0 {
            pts.push((p.0 + dx1 / l1 * c1, p.1 + dy1 / l1 * c1));
        }
        if l2 > 0.0 {
            pts.push((p.0 + dx2 / l2 * c2, p.1 + dy2 / l2 * c2));
        }
    }
    pts
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RectKey {
    w: i32,
    h: i32,
    fill: String,
    fill2: String,
    gradient: String,
    alpha: i64,
    radius: i64,
    chamfer: i64,
    chamfer_corners: String,
    skew: i64,
    outline: String,
    border_width: i64,
    glow_bits: u64,
    pattern: String,
    pattern_color: String,
    pattern_alpha: i64,
    pattern_spacing: i64,
    accent_line: String,
    accent_color: String,
}

fn str_or_empty(props: Option<&serde_json::Map<String, serde_json::Value>>, key: &str) -> String {
    match prop(props, key) {
        Some(v) if truthy(v) => py_str(v),
        _ => String::new(),
    }
}

fn int_if_number(
    props: Option<&serde_json::Map<String, serde_json::Value>>,
    key: &str,
    default: i64,
) -> Res<i64> {
    let val = match prop(props, key) {
        Some(v) => v.clone(),
        None => serde_json::Value::Number(serde_json::Number::from(default)),
    };
    if to_float(Some(&val)).is_some() {
        py_int(&val)
    } else {
        Ok(default)
    }
}

pub fn rect_cache_key(
    w: i32,
    h: i32,
    props: Option<&serde_json::Map<String, serde_json::Value>>,
) -> Res<RectKey> {
    let fill = str_or_empty(props, "fill");
    let fill = if fill.is_empty() { "#0b0e15".to_string() } else { fill };
    let fill2 = str_or_empty(props, "fill2");
    let gradient_raw = str_or_empty(props, "gradient");
    let gradient = if gradient_raw.is_empty() {
        "none".to_string()
    } else {
        strip(&gradient_raw).to_lowercase()
    };
    let alpha = int_if_number(props, "alpha", 180)?;
    let radius = int_falsy(props, "radius", 0)?.max(0);
    let chamfer = int_falsy(props, "chamfer", 0)?.max(0);
    let cc_raw = str_or_empty(props, "chamfer_corners");
    let chamfer_corners = if cc_raw.is_empty() {
        "all".to_string()
    } else {
        strip(&cc_raw).to_lowercase()
    };
    let skew = {
        let v = prop(props, "skew").cloned();
        match v {
            Some(x) if truthy(&x) => py_int(&x).unwrap_or(0),
            _ => 0,
        }
    };
    let outline = str_or_empty(props, "outline");
    let border_width = int_if_number(props, "border_width", 1)?;
    let glow = {
        let v = prop(props, "glow").cloned().unwrap_or(serde_json::Value::Null);
        let g = if truthy(&v) {
            py_float(&v)?
        } else {
            0.0
        };
        let g = if g > 0.0 { g } else { 0.0 };
        py_round_digits(g, 2)
    };
    let pat_raw = str_or_empty(props, "pattern");
    let pattern = if pat_raw.is_empty() {
        "none".to_string()
    } else {
        strip(&pat_raw).to_lowercase()
    };
    let pattern_color_raw = str_or_empty(props, "pattern_color");
    let pattern_color = if pattern_color_raw.is_empty() {
        "#ffffff".to_string()
    } else {
        pattern_color_raw
    };
    let pattern_alpha = int_if_number(props, "pattern_alpha", 18)?;
    let pattern_spacing = int_if_number(props, "pattern_spacing", 14)?;
    let al_raw = str_or_empty(props, "accent_line");
    let accent_line = if al_raw.is_empty() {
        "none".to_string()
    } else {
        strip(&al_raw).to_lowercase()
    };
    let ac_raw = str_or_empty(props, "accent_color");
    let accent_color = if ac_raw.is_empty() {
        "#ff0a2b".to_string()
    } else {
        ac_raw
    };
    Ok(RectKey {
        w,
        h,
        fill,
        fill2,
        gradient,
        alpha,
        radius,
        chamfer,
        chamfer_corners,
        skew,
        outline,
        border_width,
        glow_bits: glow.to_bits(),
        pattern,
        pattern_color,
        pattern_alpha,
        pattern_spacing,
        accent_line,
        accent_color,
    })
}

fn draw_width(v: i64) -> Res<u32> {
    u32::try_from(v.max(1)).map_err(|_| err("width qua lon"))
}

fn int_catch(
    props: Option<&serde_json::Map<String, serde_json::Value>>,
    key: &str,
    default: i64,
) -> i64 {
    match prop(props, key) {
        Some(v) => py_int(v).unwrap_or(default),
        None => default,
    }
}

/// `_build_rect_layer`.
pub fn build_rect_layer(
    w: i32,
    h: i32,
    props: Option<&serde_json::Map<String, serde_json::Value>>,
) -> Res<(Image, i32)> {
    let fill_raw = prop(props, "fill").cloned();
    let fill = color_rgba(fill_raw.as_ref(), "#0b0e15")?;
    let alpha = int_catch(props, "alpha", 180).clamp(0, 255) as i64;
    let radius = int_falsy(props, "radius", 0)?.max(0);
    let chamfer = int_falsy(props, "chamfer", 0)?.max(0);
    let cc_raw = str_or_empty(props, "chamfer_corners");
    let mut chamfer_corners = if cc_raw.is_empty() {
        "all".to_string()
    } else {
        strip(&cc_raw).to_lowercase()
    };
    if !matches!(
        chamfer_corners.as_str(),
        "all" | "tl_br" | "tr_bl" | "tr" | "bl"
    ) {
        chamfer_corners = "all".to_string();
    }
    let skew = int_catch(props, "skew", 0);
    let fill2_raw = str_or_empty(props, "fill2").trim().to_string();
    let grad_raw = str_or_empty(props, "gradient");
    let mut gradient = if grad_raw.is_empty() {
        "none".to_string()
    } else {
        strip(&grad_raw).to_lowercase()
    };
    if !matches!(gradient.as_str(), "none" | "horizontal" | "vertical" | "diagonal") {
        gradient = "none".to_string();
    }
    let pat_raw = str_or_empty(props, "pattern");
    let mut pattern = if pat_raw.is_empty() {
        "none".to_string()
    } else {
        strip(&pat_raw).to_lowercase()
    };
    if !matches!(pattern.as_str(), "none" | "stripes" | "hex" | "grid" | "brushed") {
        pattern = "none".to_string();
    }
    let outline_raw = prop(props, "outline").cloned();
    let has_outline = match &outline_raw {
        Some(v) if truthy(v) => !strip(&py_str(v)).is_empty(),
        _ => false,
    };
    let bw = int_catch(props, "border_width", 1);
    let glow = {
        let g = float_prop_catch(props, "glow", 0.0);
        if g > 0.0 {
            g
        } else {
            0.0
        }
    };
    let al_raw = str_or_empty(props, "accent_line");
    let mut accent_line = if al_raw.is_empty() {
        "none".to_string()
    } else {
        strip(&al_raw).to_lowercase()
    };
    if !matches!(accent_line.as_str(), "none" | "top" | "bottom" | "left") {
        accent_line = "none".to_string();
    }
    let accent_color_raw = {
        let v = prop(props, "accent_color");
        let s = match v {
            Some(x) if truthy(x) => py_str(x),
            _ => "#ff0a2b".to_string(),
        };
        s.trim().to_string()
    };

    let fill_is_prism = is_prism_str(fill_raw.as_ref());
    let outline_is_prism = is_prism_str(outline_raw.as_ref());

    let plain_legacy = skew == 0
        && gradient == "none"
        && !fill_is_prism
        && pattern == "none"
        && glow <= 0.0
        && accent_line == "none"
        && !outline_is_prism
        && (chamfer == 0 || chamfer_corners == "all");

    if plain_legacy {
        let mut layer = Image::new(Mode::Rgba, w, h, Color::rgba(0, 0, 0, 0))?;
        if chamfer > 0 {
            let c = chamfer.min((w / 2) as i64).min((h / 2) as i64) as f64;
            let wf = w as f64;
            let hf = h as f64;
            let pts = [
                (c, 0.0),
                (wf - 1.0 - c, 0.0),
                (wf - 1.0, c),
                (wf - 1.0, hf - 1.0 - c),
                (wf - 1.0 - c, hf - 1.0),
                (c, hf - 1.0),
                (0.0, hf - 1.0 - c),
                (0.0, c),
            ];
            let mut d = layer.draw(Ink::Rgba);
            if alpha > 0 {
                d.polygon(
                    &pts,
                    Some(Color::rgba(fill[0], fill[1], fill[2], alpha as u8)),
                    None,
                    0,
                )?;
            }
            if has_outline && bw > 0 {
                let oc = color_rgba(outline_raw.as_ref(), "#3e495e")?;
                d.polygon(&pts, None, Some(rgba_color(oc)), draw_width(bw)?)?;
            }
        } else {
            let rr = radius.min((w / 2) as i64).min((h / 2) as i64) as f64;
            let mut d = layer.draw(Ink::Rgba);
            if alpha > 0 {
                d.rounded_rectangle(
                    (0.0, 0.0, (w - 1) as f64, (h - 1) as f64),
                    rr,
                    Some(Color::rgba(fill[0], fill[1], fill[2], alpha as u8)),
                    None,
                    0,
                    None,
                )?;
            }
            if has_outline && bw > 0 {
                let oc = color_rgba(outline_raw.as_ref(), "#3e495e")?;
                d.rounded_rectangle(
                    (0.0, 0.0, (w - 1) as f64, (h - 1) as f64),
                    rr,
                    None,
                    Some(rgba_color(oc)),
                    draw_width(bw)?,
                    None,
                )?;
            }
        }
        return Ok((layer, 0));
    }

    let use_poly = chamfer > 0 || skew != 0;
    let poly_pts = if use_poly {
        rect_polygon_points(w, h, chamfer, &chamfer_corners, skew)
    } else {
        Vec::new()
    };
    let rr = radius.min((w / 2) as i64).min((h / 2) as i64);

    let mut mask = Image::new(Mode::L, w, h, Color::gray(0))?;
    {
        let mut md = mask.draw(Ink::Plain);
        if use_poly {
            md.polygon(&poly_pts, Some(Color::gray(255)), None, 0)?;
        } else {
            md.rounded_rectangle(
                (0.0, 0.0, (w - 1) as f64, (h - 1) as f64),
                rr as f64,
                Some(Color::gray(255)),
                None,
                0,
                None,
            )?;
        }
    }

    let mut shape = Image::new(Mode::Rgba, w, h, Color::rgba(0, 0, 0, 0))?;
    if alpha > 0 {
        if fill_is_prism {
            let gdir = if gradient != "none" {
                gradient.as_str()
            } else {
                "horizontal"
            };
            let mut gimg = make_prism_image(w, h, gdir, alpha)?;
            let ga = gimg.getchannel(3)?;
            let mult = chops::multiply(&ga, &mask)?;
            gimg.putalpha(&mult)?;
            shape.alpha_composite(&gimg, (0, 0))?;
        } else if gradient != "none" && !fill2_raw.is_empty() {
            let c2 = color_rgba(Some(&serde_json::Value::String(fill2_raw.clone())), "#141824")?;
            let mut gimg = make_linear_gradient(w, h, fill, c2, &gradient, alpha)?;
            let ga = gimg.getchannel(3)?;
            let mult = chops::multiply(&ga, &mask)?;
            gimg.putalpha(&mult)?;
            shape.alpha_composite(&gimg, (0, 0))?;
        } else {
            let fcol = Color::rgba(fill[0], fill[1], fill[2], alpha as u8);
            let mut sd = shape.draw(Ink::Rgba);
            if use_poly {
                sd.polygon(&poly_pts, Some(fcol), None, 0)?;
            } else {
                sd.rounded_rectangle(
                    (0.0, 0.0, (w - 1) as f64, (h - 1) as f64),
                    rr as f64,
                    Some(fcol),
                    None,
                    0,
                    None,
                )?;
            }
        }
    }

    if pattern != "none" {
        let pcol = color_rgba(prop(props, "pattern_color"), "#ffffff")?;
        let palpha = int_catch(props, "pattern_alpha", 18);
        let pspacing = int_catch(props, "pattern_spacing", 14);
        let mut pat = draw_rect_pattern(w, h, &pattern, pcol, palpha, pspacing)?;
        let pa = pat.getchannel(3)?;
        let mult = chops::multiply(&pa, &mask)?;
        pat.putalpha(&mult)?;
        shape.alpha_composite(&pat, (0, 0))?;
    }

    if accent_line != "none" && !accent_color_raw.is_empty() {
        let mut ac_layer = Image::new(Mode::Rgba, w, h, Color::rgba(0, 0, 0, 0))?;
        let bar_t = 4i64;
        let box_ac: (i64, i64, i64, i64);
        if accent_line == "top" {
            let ln = 12i64.max(py_round_int(w as f64 * 0.30)?);
            let x0 = (if skew > 0 { skew } else { 0 })
                + if chamfer > 0 && (chamfer_corners == "all" || chamfer_corners == "tl_br") {
                    chamfer
                } else {
                    0
                };
            let x0 = x0.max(0);
            let x1 = ((w - 1) as i64).min(x0 + ln);
            box_ac = (x0, 0, (x0 + 1).max(x1), h.min(bar_t as i32) as i64);
        } else if accent_line == "bottom" {
            let ln = 12i64.max(py_round_int(w as f64 * 0.30)?);
            let right_off = (if skew > 0 { skew } else { 0 }).max(0)
                + if chamfer > 0 && (chamfer_corners == "all" || chamfer_corners == "tl_br") {
                    chamfer
                } else {
                    0
                };
            let x1 = ((w as i64) - right_off).max(1);
            let x0 = (x1 - ln).max(0);
            box_ac = (
                x0,
                ((h as i64) - bar_t).max(0),
                x1,
                h as i64,
            );
        } else {
            let ln = 12i64.max(py_round_int(h as f64 * 0.30)?);
            let y0 = if chamfer > 0 && (chamfer_corners == "all" || chamfer_corners == "tl_br") {
                chamfer
            } else {
                0
            };
            let y1 = (h as i64).min(y0 + ln);
            box_ac = (0, y0, (w as i64).min(bar_t), (y0 + 1).max(y1));
        }
        let ac_val = serde_json::Value::String(accent_color_raw.clone());
        if is_prism_str(Some(&ac_val)) {
            let bw_a = (box_ac.2 - box_ac.0).max(1);
            let bh_a = (box_ac.3 - box_ac.1).max(1);
            let pdir = if accent_line == "left" {
                "vertical"
            } else {
                "horizontal"
            };
            let pimg = make_prism_image(bw_a as i32, bh_a as i32, pdir, 255)?;
            ac_layer.paste(
                PasteSrc::Image(&pimg),
                PBox::xy(
                    box_ac.0 as i32,
                    box_ac.1 as i32,
                    pimg.width(),
                    pimg.height(),
                ),
                None,
            )?;
        } else {
            let ac_col = color_rgba(Some(&ac_val), "#ff0a2b")?;
            let mut d = ac_layer.draw(Ink::Rgba);
            d.rectangle(
                (
                    box_ac.0 as f64,
                    box_ac.1 as f64,
                    box_ac.2 as f64,
                    box_ac.3 as f64,
                ),
                Some(rgba_color(ac_col)),
                None,
                0,
            )?;
        }
        let aa = ac_layer.getchannel(3)?;
        let mult = chops::multiply(&aa, &mask)?;
        ac_layer.putalpha(&mult)?;
        shape.alpha_composite(&ac_layer, (0, 0))?;
    }

    let pad = if glow > 0.0 && has_outline && bw > 0 {
        (glow * 2.2).ceil() as i32
    } else {
        0
    };
    let mut out = Image::new(
        Mode::Rgba,
        w.checked_add(pad.saturating_mul(2)).ok_or_else(|| err("rect qua lon"))?,
        h.checked_add(pad.saturating_mul(2)).ok_or_else(|| err("rect qua lon"))?,
        Color::rgba(0, 0, 0, 0),
    )?;
    let out_w = out.width() as i32;
    let out_h = out.height() as i32;
    let shifted_pts: Vec<(f64, f64)> = if use_poly {
        poly_pts
            .iter()
            .map(|(x, y)| (x + pad as f64, y + pad as f64))
            .collect()
    } else {
        Vec::new()
    };

    if pad > 0 && has_outline && bw > 0 {
        let mut gl;
        if outline_is_prism {
            let mut gmask = Image::new(Mode::L, out_w, out_h, Color::gray(0))?;
            {
                let mut gmd = gmask.draw(Ink::Plain);
                let wdt = draw_width(bw + 2)?;
                if use_poly {
                    gmd.polygon(&shifted_pts, None, Some(Color::gray(255)), wdt)?;
                } else {
                    gmd.rounded_rectangle(
                        (
                            pad as f64,
                            pad as f64,
                            (pad + w - 1) as f64,
                            (pad + h - 1) as f64,
                        ),
                        rr as f64,
                        None,
                        Some(Color::gray(255)),
                        wdt,
                        None,
                    )?;
                }
            }
            let mut pimg = make_prism_image(out_w, out_h, "horizontal", 210)?;
            pimg.putalpha(&gmask)?;
            gl = pimg;
        } else {
            let oc = color_rgba(outline_raw.as_ref(), "#3e495e")?;
            let gcol = Color::rgba(oc[0], oc[1], oc[2], oc[3].min(215));
            gl = Image::new(Mode::Rgba, out_w, out_h, Color::rgba(0, 0, 0, 0))?;
            let mut gd = gl.draw(Ink::Rgba);
            let wdt = draw_width(bw + 2)?;
            if use_poly {
                gd.polygon(&shifted_pts, None, Some(gcol), wdt)?;
            } else {
                gd.rounded_rectangle(
                    (
                        pad as f64,
                        pad as f64,
                        (pad + w - 1) as f64,
                        (pad + h - 1) as f64,
                    ),
                    rr as f64,
                    None,
                    Some(gcol),
                    wdt,
                    None,
                )?;
            }
        }
        let rad = (glow * 0.85).max(1.0);
        gl = gaussian_blur(&gl, rad, rad)?;
        out.alpha_composite(&gl, (0, 0))?;
    }

    out.alpha_composite(&shape, (pad, pad))?;

    if has_outline && bw > 0 {
        if outline_is_prism {
            let mut omask = Image::new(Mode::L, out_w, out_h, Color::gray(0))?;
            {
                let mut omd = omask.draw(Ink::Plain);
                let wdt = draw_width(bw)?;
                if use_poly {
                    omd.polygon(&shifted_pts, None, Some(Color::gray(255)), wdt)?;
                } else {
                    omd.rounded_rectangle(
                        (
                            pad as f64,
                            pad as f64,
                            (pad + w - 1) as f64,
                            (pad + h - 1) as f64,
                        ),
                        rr as f64,
                        None,
                        Some(Color::gray(255)),
                        wdt,
                        None,
                    )?;
                }
            }
            let mut pimg = make_prism_image(out_w, out_h, "horizontal", 255)?;
            pimg.putalpha(&omask)?;
            out.alpha_composite(&pimg, (0, 0))?;
        } else {
            let oc = color_rgba(outline_raw.as_ref(), "#3e495e")?;
            let mut od = out.draw(Ink::Rgba);
            let wdt = draw_width(bw)?;
            if use_poly {
                od.polygon(&shifted_pts, None, Some(rgba_color(oc)), wdt)?;
            } else {
                od.rounded_rectangle(
                    (
                        pad as f64,
                        pad as f64,
                        (pad + w - 1) as f64,
                        (pad + h - 1) as f64,
                    ),
                    rr as f64,
                    None,
                    Some(rgba_color(oc)),
                    wdt,
                    None,
                )?;
            }
        }
    }

    Ok((out, pad))
}

/// Lay lop rect tu cache LRU (toi da 64 muc), tra chi so trong cache.
pub fn get_rect_layer_index(
    cache: &mut VecDeque<(RectKey, (Image, i32))>,
    w: i32,
    h: i32,
    props: Option<&serde_json::Map<String, serde_json::Value>>,
) -> Res<usize> {
    let key = rect_cache_key(w, h, props)?;
    if let Some(pos) = cache.iter().position(|(k, _)| *k == key) {
        if let Some(v) = cache.remove(pos) {
            cache.push_back(v);
            return Ok(cache.len() - 1);
        }
    }
    let built = build_rect_layer(w, h, props)?;
    cache.push_back((key, built));
    while cache.len() > 64 {
        cache.pop_front();
    }
    Ok(cache.len() - 1)
}
