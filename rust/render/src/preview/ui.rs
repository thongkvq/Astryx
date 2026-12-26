//! `ui_extras.py`: thumbnail, nen, placeholder, trang thong so man 5".

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::pil::draw::Ink;
use crate::pil::resample::Resample;
use crate::pil::{self, Color, Image, Mode};
use crate::text::{Fill, Font};

use super::fonts::{draw_text_stroke_plain, load_hw_font, load_ui_font};
use super::imageops::{decode_file_plain, resize_reducing_gap, thumbnail_image};
use super::render::Previews;
use super::{pil_err, py_round_i64, PreviewError, PreviewPaths};

pub const THUMB_W: i32 = 72;
pub const THUMB_H: i32 = 128;
pub const HW_THEMES: i32 = 4;

pub fn kind_label(kind: &str) -> Option<&'static str> {
    match kind {
        "wall" => Some("Hình nền"),
        "anim" => Some("Anim"),
        "slot" => Some("Slot"),
        _ => None,
    }
}

const PALETTES: [([u8; 3], [u8; 3]); 6] = [
    ([8, 30, 60], [90, 190, 255]),
    ([40, 10, 60], [220, 80, 255]),
    ([60, 10, 10], [255, 70, 60]),
    ([5, 40, 35], [60, 230, 190]),
    ([50, 35, 5], [255, 190, 60]),
    ([20, 20, 26], [200, 210, 230]),
];

pub fn thumb_file(paths: &PreviewPaths, kind: &str, idx: i64) -> PathBuf {
    paths.thumbs_dir.join(format!("{kind}_{idx}.png"))
}

/// `ui_extras.builtin_file(kind, idx)`.
pub fn builtin_file(paths: &PreviewPaths, kind: &str, idx: i64) -> Option<PathBuf> {
    let name = match kind {
        "wall" => format!("wall_{idx}.jpg"),
        "anim" => format!("anim_{idx}.gif"),
        "hw" => format!("hw_{idx}.gif"),
        _ => return None,
    };
    let f = paths.builtin_dir().join(name);
    if f.exists() {
        Some(f)
    } else {
        None
    }
}

pub fn slot_order(theme: i32, n: usize) -> Vec<usize> {
    let t = theme.rem_euclid(HW_THEMES);
    if t == 3 {
        let n = n.clamp(1, LAYOUT_T3.len());
        let mut idx: Vec<usize> = (0..n).collect();
        idx.sort_by_key(|&s| {
            let l = LAYOUT_T3[s];
            (l.1.min(l.2) / 100, l.0)
        });
        idx
    } else if n == 3 {
        vec![1, 0, 2]
    } else {
        (0..n).collect()
    }
}

// (x, y tieu de, y so, anchor, co tieu de, co so)
const LAYOUT_T3: [(i32, i32, i32, &str, i32, i32); 5] = [
    (360, 586, 671, "m", 54, 104),
    (40, 282, 160, "l", 44, 70),
    (680, 282, 152, "r", 44, 70),
    (40, 990, 1066, "l", 44, 70),
    (670, 1043, 1126, "r", 44, 70),
];
const T012_X: i32 = 22;
const LAYOUT_T012: [(i32, i32); 3] = [(253, 372), (588, 707), (927, 1042)];
const T012_CAP: (i32, i32) = (58, 88);

fn hw_max(theme: i32) -> usize {
    match theme.rem_euclid(HW_THEMES) {
        3 => 5,
        _ => 3,
    }
}

impl Previews {
    /// `ui_extras._font(size, bold)` (co fallback ve font mac dinh o ban goc;
    /// o day can co font trong thu muc font duoc truyen).
    pub(crate) fn ui_font(
        &mut self,
        paths: &PreviewPaths,
        size: f64,
        bold: bool,
    ) -> Result<Font, PreviewError> {
        load_ui_font(paths, &mut self.font_bytes, size, bold)
    }

    /// `ui_extras._cap_font(cap, wide)` + cache `_cap_cache`.
    pub(crate) fn cap_font(
        &mut self,
        paths: &PreviewPaths,
        cap: f64,
        wide: bool,
    ) -> Result<Arc<Font>, PreviewError> {
        let key = (py_round_i64(cap), wide);
        if let Some(f) = self.cap_cache.get(&key) {
            return Ok(Arc::clone(f));
        }
        let vars: [&str; 2] = if wide {
            ["Bold", "Bold SemiCondensed"]
        } else {
            ["Bold Condensed", "Bold SemiCondensed"]
        };
        let mut size = ((cap / 0.7) as i64).max(6) as f64;
        let mut font: Option<Font> = None;
        for _ in 0..3 {
            let mut got: Option<Font> = None;
            let bahn = paths.font_dirs.iter().map(|d| d.join("bahnschrift.ttf")).find(|p| p.is_file());
            if let Some(bp) = bahn {
                if let Ok(bytes) = fs::read(&bp) {
                    for v in vars {
                        if let Ok(f) = Font::load_variation(&bytes, font_size_val(size), v) {
                            got = Some(f);
                            break;
                        }
                    }
                }
            }
            if got.is_none() {
                got = Some(load_ui_font(paths, &mut self.font_bytes, size, true)?);
            }
            let f = match got {
                Some(v) => v,
                None => load_ui_font(paths, &mut self.font_bytes, size, true)?,
            };
            let b = f
                .getbbox("H", None)
                .map_err(|e| PreviewError::Invalid(e.to_string()))?;
            let h = (b.3 - b.1).max(1) as f64;
            font = Some(f);
            size = (py_round_i64(size * cap / h) as f64).max(6.0);
        }
        let f = match font {
            Some(v) => v,
            None => load_ui_font(paths, &mut self.font_bytes, size, true)?,
        };
        let arc = Arc::new(f);
        self.cap_cache.insert(key, Arc::clone(&arc));
        Ok(arc)
    }

    /// `ui_extras.load_frames(path, max_frames)`: GIF -> (list RGB, ms).
    pub fn load_frames(
        &mut self,
        path: &Path,
        max_frames: usize,
    ) -> Result<(Vec<Image>, Vec<u32>), PreviewError> {
        if max_frames == 0 {
            return Err(PreviewError::Invalid("max_frames phai > 0".into()));
        }
        let data = fs::read(path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                PreviewError::NotFound(format!("{}", path.display()))
            } else {
                PreviewError::Io(format!("{}: {e}", path.display()))
            }
        })?;
        let (all, durations): (Vec<Image>, Vec<u32>) = if data.starts_with(b"GIF8") {
            let frames = pil::io::decode_gif(&data).map_err(pil_err)?;
            let mut imgs = Vec::with_capacity(frames.len());
            let mut durs = Vec::with_capacity(frames.len());
            for f in frames {
                imgs.push(f.image.convert(Mode::Rgb));
                durs.push(f.duration_ms);
            }
            (imgs, durs)
        } else {
            let im = pil::io::decode(&data).map_err(pil_err)?;
            (vec![im.convert(Mode::Rgb)], vec![80])
        };
        let n = all.len();
        let step = ((n + max_frames - 1) / max_frames).max(1);
        let mut frames = Vec::new();
        let mut durs: Vec<u32> = Vec::new();
        let mut i = 0;
        while i < n {
            frames.push(all[i].clone());
            let dur = durations.get(i).copied().unwrap_or(80);
            durs.push((dur as u32 * step as u32).max(30));
            i += step;
        }
        Ok((frames, durs))
    }

    /// `ui_extras._key_frame(path)`: frame sang nhat cua GIF.
    fn key_frame(&mut self, path: &Path) -> Result<Image, PreviewError> {
        let (frames, _) = self.load_frames(path, 25)?;
        let mut best: Option<Image> = None;
        let mut best_sum: u64 = 0;
        let mut first = true;
        for f in frames {
            let l = f.convert(Mode::L);
            let sum: u64 = l.data().iter().map(|&v| v as u64).sum();
            if first || sum > best_sum {
                first = false;
                best_sum = sum;
                best = Some(f);
            }
        }
        best.ok_or_else(|| PreviewError::Invalid("khong co frame".into()))
    }

    /// `ui_extras.hw_background_hd(theme)`.
    pub fn hw_background_hd(
        &mut self,
        paths: &PreviewPaths,
        theme: i32,
    ) -> Result<Image, PreviewError> {
        let t = theme.rem_euclid(HW_THEMES);
        let f = paths.builtin_dir().join(format!("hw_{t}_hd.jpg"));
        if f.exists() {
            let im = decode_file_plain(&f)?;
            return Ok(im.convert(Mode::Rgb));
        }
        if let Some(b) = builtin_file(paths, "hw", t as i64) {
            let kf = self.key_frame(&b)?;
            return kf.resize(720, 1280, Resample::Lanczos).map_err(pil_err);
        }
        Image::new(Mode::Rgb, 720, 1280, Color::rgb(6, 10, 16)).map_err(pil_err)
    }

    /// `ui_extras.hw_theme_thumb(theme, w, h)`.
    pub fn hw_theme_thumb(
        &mut self,
        paths: &PreviewPaths,
        theme: i32,
        w: u32,
        h: u32,
    ) -> Result<Image, PreviewError> {
        let t = theme.rem_euclid(HW_THEMES);
        if let Some(f) = builtin_file(paths, "hw", t as i64) {
            let kf = self.key_frame(&f)?;
            return pil::ops::fit(&kf, w, h, Resample::Lanczos, 0.0, (0.5, 0.5))
                .map_err(pil_err);
        }
        self.placeholder(paths, "anim", theme as i64, w, h)
    }

    /// `ui_extras.placeholder(kind, idx, w, h)`.
    pub fn placeholder(
        &mut self,
        paths: &PreviewPaths,
        kind: &str,
        idx: i64,
        w: u32,
        h: u32,
    ) -> Result<Image, PreviewError> {
        let label = kind_label(kind)
            .ok_or_else(|| PreviewError::Invalid("kind anh thu nho khong hop le".into()))?;
        let s: i64 = 3;
        let ww = w as i64 * s;
        let hh = h as i64 * s;
        let pal_idx = {
            let off = if kind == "anim" { 3 } else { 0 };
            (idx + off).rem_euclid(PALETTES.len() as i64) as usize
        };
        let (a, b) = PALETTES[pal_idx];
        let mut im = Image::new(Mode::Rgb, ww as i32, hh as i32, Color::rgb(0, 0, 0))
            .map_err(pil_err)?;
        {
            let mut data = im.clone().into_data();
            for y in 0..hh as usize {
                let t = y as f64 / hh as f64;
                for x in 0..ww as usize {
                    let u = t * 0.8 + (x as f64 / ww as f64) * 0.2;
                    let p = u.powf(1.6);
                    let off = (y * ww as usize + x) * 3;
                    for i in 0..3 {
                        let v = a[i] as f64 + (b[i] as f64 - a[i] as f64) * p;
                        data[off + i] = (v as i64).clamp(0, 255) as u8;
                    }
                }
            }
            im = Image::from_raw(Mode::Rgb, ww as u32, hh as u32, data).map_err(pil_err)?;
        }
        let step = (34 * s) / 3;
        let line_col = Color::rgb(
            (a[0] as i32 + 25).min(255) as u8,
            (a[1] as i32 + 25).min(255) as u8,
            (a[2] as i32 + 25).min(255) as u8,
        );
        {
            let mut d = im.draw(Ink::Plain);
            let mut k = -hh;
            while k < ww {
                d.line(
                    &[(k as f64, hh as f64), (k as f64 + hh as f64 * 0.6, 0.0)],
                    line_col,
                    s as u32,
                    None,
                )
                .map_err(pil_err)?;
                k += step;
            }
            if kind == "anim" {
                let cx = ww / 2;
                let cy = hh / 2;
                let r = ww / 5;
                d.polygon(
                    &[
                        ((cx - r / 2) as f64, (cy - r) as f64),
                        ((cx - r / 2) as f64, (cy + r) as f64),
                        ((cx + r) as f64, cy as f64),
                    ],
                    Some(Color::rgb(255, 255, 255)),
                    None,
                    0,
                )
                .map_err(pil_err)?;
            }
        }
        let font = self.ui_font(paths, (11 * s) as f64, true)?;
        let text = format!("{label} {idx}");
        let (tw, th) = im.size();
        draw_text_stroke_plain(
            &mut im,
            &font,
            (tw / 2) as f64,
            (th as i64 - 14 * s) as f64,
            &text,
            Fill::Rgb([255, 255, 255]),
            Some("mm"),
            0.0,
            None,
        )?;
        im.resize(w, h, Resample::Lanczos).map_err(pil_err)
    }

    /// `ui_extras.get_thumb(kind, idx, w, h)`.
    pub fn get_thumb(
        &mut self,
        paths: &PreviewPaths,
        kind: &str,
        idx: i64,
        w: u32,
        h: u32,
    ) -> Result<Image, PreviewError> {
        let f = thumb_file(paths, kind, idx);
        if f.exists() {
            if let Ok(im) = decode_file_plain(&f) {
                let rgb = im.convert(Mode::Rgb);
                if let Ok(out) =
                    pil::ops::fit(&rgb, w, h, Resample::Lanczos, 0.0, (0.5, 0.5))
                {
                    return Ok(out);
                }
            }
        }
        if let Some(b) = builtin_file(paths, kind, idx) {
            let src = if b.extension().and_then(|s| s.to_str()) == Some("gif") {
                self.key_frame(&b).ok()
            } else {
                decode_file_plain(&b).ok().map(|im| im.convert(Mode::Rgb))
            };
            if let Some(src) = src {
                if let Ok(mut t) =
                    pil::ops::fit(&src, w, h, Resample::Lanczos, 0.0, (0.5, 0.5))
                {
                    if kind == "anim" {
                        let r = (w / 8).max(6) as f64;
                        let wf = w as f64;
                        let hf = h as f64;
                        let mut d = t.draw(Ink::Plain);
                        let _ = d.ellipse(
                            (wf - 2.0 * r - 4.0, hf - 2.0 * r - 4.0, wf - 4.0, hf - 4.0),
                            Some(Color::rgb(0, 0, 0)),
                            None,
                            0,
                        );
                        let _ = d.polygon(
                            &[
                                (wf - 2.0 * r + 2.0, hf - 2.0 * r),
                                (wf - 2.0 * r + 2.0, hf - 8.0),
                                (wf - 7.0, hf - r - 4.0),
                            ],
                            Some(Color::rgb(255, 255, 255)),
                            None,
                            0,
                        );
                    }
                    return Ok(t);
                }
            }
        }
        self.placeholder(paths, kind, idx, w, h)
    }

    /// `ui_extras.has_custom(kind, idx)`.
    pub fn has_custom(&self, paths: &PreviewPaths, kind: &str, idx: i64) -> bool {
        thumb_file(paths, kind, idx).exists()
    }

    /// `ui_extras.used_slots()`.
    pub fn used_slots(&self, paths: &PreviewPaths) -> Result<Vec<i64>, PreviewError> {
        let _ = fs::create_dir_all(&paths.thumbs_dir);
        let rd = match fs::read_dir(&paths.thumbs_dir) {
            Ok(r) => r,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(PreviewError::Io(e.to_string())),
        };
        let mut out: Vec<i64> = Vec::new();
        for ent in rd.flatten() {
            let name = match ent.file_name().into_string() {
                Ok(s) => s,
                Err(_) => continue,
            };
            if name.starts_with("slot_") && name.ends_with(".png") && name.len() >= 10 {
                let mid = &name[5..name.len() - 4];
                if let Ok(v) = mid.parse::<i64>() {
                    out.push(v);
                }
            }
        }
        out.sort_unstable();
        Ok(out)
    }

    /// `ui_extras.save_thumb(kind, idx, pil)`.
    pub fn save_thumb(
        &mut self,
        paths: &PreviewPaths,
        kind: &str,
        idx: i64,
        image: &Image,
    ) -> Result<(), PreviewError> {
        let rgb = image.convert(Mode::Rgb);
        let th = thumbnail_image(&rgb, (THUMB_W * 3) as i64, (THUMB_H * 3) as i64)?;
        let png = pil::io::encode_png(&th).map_err(pil_err)?;
        let f = thumb_file(paths, kind, idx);
        if let Some(parent) = f.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(&f, png).map_err(|e| PreviewError::Io(format!("{}: {e}", f.display())))
    }

    /// `ui_extras.draw_stats(img, rows, theme)`.
    pub fn draw_stats(
        &mut self,
        paths: &PreviewPaths,
        img: &Image,
        rows: &[(String, String)],
        theme: i32,
    ) -> Result<Image, PreviewError> {
        let mut im = img.clone().convert(Mode::Rgb);
        let (w, h) = im.size();
        let k = w as f64 / 720.0;
        let mut filtered: Vec<(String, String)> = rows
            .iter()
            .filter(|r| !r.0.is_empty() || !r.1.is_empty())
            .cloned()
            .collect();
        if filtered.is_empty() {
            filtered.push(("".into(), "--".into()));
        }
        let maxn = hw_max(theme);
        if filtered.len() > maxn {
            filtered.truncate(maxn);
        }
        let sw = py_round_i64(2.0 * k).max(1) as f64;
        let theme_m = theme.rem_euclid(HW_THEMES);
        if theme_m == 3 {
            let order = slot_order(3, filtered.len());
            for (row, slot) in filtered.iter().zip(order.iter()) {
                let (x, yt, yv, an, ft, fv) = LAYOUT_T3[*slot];
                let label = if row.0.is_empty() { "" } else { row.0.as_str() };
                let value = if row.1.is_empty() { "--" } else { row.1.as_str() };
                let f1 = load_hw_font(paths, &mut self.font_bytes, (ft as f64 * k).trunc())?;
                draw_text_stroke_plain(
                    &mut im,
                    &f1,
                    x as f64 * k,
                    yt as f64 * k,
                    label,
                    Fill::Rgb([255, 0, 80]),
                    Some(&format!("{an}m")),
                    sw,
                    Some(Fill::Rgb([0, 0, 0])),
                )?;
                let f2 = load_hw_font(paths, &mut self.font_bytes, (fv as f64 * k).trunc())?;
                draw_text_stroke_plain(
                    &mut im,
                    &f2,
                    x as f64 * k,
                    yv as f64 * k,
                    value,
                    Fill::Rgb([255, 255, 255]),
                    Some(&format!("{an}m")),
                    sw,
                    Some(Fill::Rgb([0, 0, 0])),
                )?;
            }
            return Ok(im);
        }
        let x = (T012_X as f64 * k).trunc();
        for (row, (yt, yv)) in filtered.iter().zip(LAYOUT_T012.iter()) {
            let label = if row.0.is_empty() { "" } else { row.0.as_str() };
            let value = if row.1.is_empty() { "--" } else { row.1.as_str() };
            let f1 = self.cap_font(paths, T012_CAP.0 as f64 * k, false)?;
            draw_text_stroke_plain(
                &mut im,
                &f1,
                x,
                *yt as f64 * k,
                label,
                Fill::Rgb([255, 0, 80]),
                Some("ls"),
                sw,
                Some(Fill::Rgb([0, 0, 0])),
            )?;
            let f2 = self.cap_font(paths, T012_CAP.1 as f64 * k, true)?;
            draw_text_stroke_plain(
                &mut im,
                &f2,
                x,
                *yv as f64 * k,
                value,
                Fill::Rgb([255, 255, 255]),
                Some("ls"),
                sw,
                Some(Fill::Rgb([0, 0, 0])),
            )?;
        }
        let _ = h;
        Ok(im)
    }

    /// `ui_extras.render_demo(theme, rows, size)`.
    pub fn render_demo(
        &mut self,
        paths: &PreviewPaths,
        theme: i32,
        rows: &[(String, String)],
        w: u32,
        h: u32,
    ) -> Result<Image, PreviewError> {
        let bg = self.hw_background_hd(paths, theme)?;
        let full = self.draw_stats(paths, &bg, rows, theme)?;
        resize_reducing_gap(&full, w, h, Resample::Lanczos, Some(3.0))
    }
}

fn font_size_val(size: f64) -> f32 {
    if size.is_finite() && size > 0.0 {
        size as f32
    } else {
        10.0
    }
}

