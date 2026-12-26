//! `Previews`: bo dem + cac ham `render_*` tach khoi `AstryxController`.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::sync::Arc;

use crate::pil::resample::Resample;
use crate::pil::{self, Color, Image, Mode};
use crate::text::Font;

use super::fonts::FontBytes;
use super::imageops::{decode_file_plain, fit_image_file, prepare_image_file, py_int_trunc};
use super::ui::builtin_file;
use super::vga::{
    blocks, paint, rainbow_text, render_lcd_text, status_search, STAT, DEFAULT_STYLE,
};
use super::{pil_err, py_round_i64, PreviewError, PreviewFormat, PreviewPaths, Rendered};

/// Cau hinh nhap man main (tuong duong `_mb_draft`).
#[derive(Clone, Debug)]
pub struct MbDraft {
    pub mode: i32,
    pub mode_index: i32,
    pub theme: i32,
    pub image_path: String,
    pub image_fit: String,
    pub image_rotate: i32,
}

impl Default for MbDraft {
    fn default() -> Self {
        MbDraft {
            mode: 4,
            mode_index: 0,
            theme: 0,
            image_path: String::new(),
            image_fit: "cover".into(),
            image_rotate: 0,
        }
    }
}

/// Cau hinh phan VGA can cho anh xem truoc (sau `_ensure_gpu_cfg`).
#[derive(Clone, Debug)]
pub struct GpuCfg {
    pub lcd_mode: i32,
    pub image: String,
    pub fit: String,
    pub text: String,
    pub text_size: i32,
    pub rainbow: bool,
    pub gif: String,
    pub dash_mask: i64,
    pub dash_interval: i32,
    pub carousel: Vec<i32>,
    pub carousel_interval: i32,
}

impl Default for GpuCfg {
    fn default() -> Self {
        GpuCfg {
            lcd_mode: 0,
            image: String::new(),
            fit: "cover".into(),
            text: "ROG|5090".into(),
            text_size: 40,
            rainbow: true,
            gif: String::new(),
            dash_mask: 0x81,
            dash_interval: 3,
            carousel: vec![0, 3, 5],
            carousel_interval: 5,
        }
    }
}

fn json_i64(v: &serde_json::Value, default: i64) -> i64 {
    match v {
        serde_json::Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().filter(|x| x.is_finite()).map(|x| x as i64))
            .unwrap_or(default),
        serde_json::Value::Bool(b) => {
            if *b {
                1
            } else {
                0
            }
        }
        _ => default,
    }
}

impl GpuCfg {
    /// Doc cau hinh `gpu` tho (bo qua khoa la) va dien mac dinh nhu
    /// `_ensure_gpu_cfg` / `GPU_DEFAULT`.
    pub fn from_json(v: &serde_json::Value) -> GpuCfg {
        let base = GpuCfg::default();
        let obj = match v.as_object() {
            Some(o) => o,
            None => return base,
        };
        let get = |k: &str| obj.get(k);
        let lcd_mode = get("lcd_mode").map(|v| json_i64(v, base.lcd_mode as i64) as i32).unwrap_or(base.lcd_mode);
        let image = get("image")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or(base.image);
        let fit = get("fit")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or(base.fit);
        let text = get("text")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or(base.text);
        let text_size = get("text_size")
            .map(|v| json_i64(v, base.text_size as i64) as i32)
            .unwrap_or(base.text_size);
        let rainbow = get("rainbow")
            .map(|v| match v {
                serde_json::Value::Bool(b) => *b,
                serde_json::Value::Number(n) => n.as_f64().unwrap_or(0.0) != 0.0,
                serde_json::Value::String(s) => !s.is_empty(),
                _ => false,
            })
            .unwrap_or(base.rainbow);
        let gif = get("gif")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or(base.gif);
        let dash_mask = get("dash_mask")
            .map(|v| json_i64(v, base.dash_mask))
            .unwrap_or(base.dash_mask);
        let dash_interval = get("dash_interval")
            .map(|v| json_i64(v, base.dash_interval as i64) as i32)
            .unwrap_or(base.dash_interval);
        let carousel = get("carousel")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().map(|x| json_i64(x, 0) as i32).collect())
            .unwrap_or(base.carousel);
        let carousel_interval = get("carousel_interval")
            .map(|v| json_i64(v, base.carousel_interval as i64) as i32)
            .unwrap_or(base.carousel_interval);
        GpuCfg {
            lcd_mode,
            image,
            fit,
            text,
            text_size,
            rainbow,
            gif,
            dash_mask,
            dash_interval,
            carousel,
            carousel_interval,
        }
    }
}

/// Du lieu cho `render_mb_lcd` (cau hinh nhap, so lieu, thoi gian).
pub struct MbLcdInput<'a> {
    pub draft: &'a MbDraft,
    pub rows: &'a [(String, String)],
    pub cpu_temp: Option<f64>,
    pub ram_temp: Option<f64>,
    pub elapsed: f64,
    pub mode: Option<i32>,
    pub idx: Option<i32>,
    pub theme: Option<i32>,
}

/// Du lieu cho `render_vga_lcd` / `_render_vga_lcd_pil`.
pub struct VgaLcdInput<'a> {
    pub gpu: &'a GpuCfg,
    pub gpu_sample: &'a BTreeMap<String, f64>,
    pub vga_lcd_on: bool,
    pub draft_override: Option<&'a str>,
    pub elapsed: f64,
    pub mode: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum GifKey {
    MbAnim(i64),
    VgaGif(String, String),
    VgaPet,
    Custom(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum ThumbKey {
    Mb(String, i64),
    Vga(i32),
}

pub(crate) struct FaithMasks {
    pub(crate) full: Image,
    pub(crate) simple: Image,
    pub(crate) top: Option<(i64, i64, i64, i64)>,
    pub(crate) bot: Option<(i64, i64, i64, i64)>,
}

/// Bo dem anh xem truoc, giong cac cache cua `AstryxController`.
pub struct Previews {
    pub(crate) font_bytes: FontBytes,
    pub(crate) cap_cache: HashMap<(i64, bool), Arc<Font>>,
    thumb_cache: HashMap<ThumbKey, Rendered>,
    gif_cache: HashMap<GifKey, Vec<Image>>,
    faith_cache: HashMap<i32, Option<Arc<FaithMasks>>>,
    side_base_rgba: Option<Image>,
    view_bases: HashMap<String, Image>,
    view_meta_checked: bool,
}

impl Default for Previews {
    fn default() -> Self {
        Previews {
            font_bytes: HashMap::new(),
            cap_cache: HashMap::new(),
            thumb_cache: HashMap::new(),
            gif_cache: HashMap::new(),
            faith_cache: HashMap::new(),
            side_base_rgba: None,
            view_bases: HashMap::new(),
            view_meta_checked: false,
        }
    }
}

impl Previews {
    pub fn new() -> Previews {
        Previews::default()
    }

    /// Xoa cache thumbnail (giong `_thumb_cache`).
    pub fn clear_thumb_cache(&mut self) {
        self.thumb_cache.clear();
    }

    /// Xoa dung mot muc thumbnail (vd `("mb", "slot", idx)` cua ban goc).
    pub fn invalidate_thumb(&mut self, kind: &str, idx: i64) {
        self.thumb_cache.remove(&ThumbKey::Mb(kind.to_string(), idx));
    }

    pub fn clear_gif_cache(&mut self) {
        self.gif_cache.clear();
    }

    pub fn clear_faith_cache(&mut self) {
        self.faith_cache.clear();
    }

    pub fn clear_view_cache(&mut self) {
        self.side_base_rgba = None;
        self.view_bases.clear();
        self.view_meta_checked = false;
    }

    pub fn clear_all(&mut self) {
        self.clear_thumb_cache();
        self.clear_gif_cache();
        self.clear_faith_cache();
        self.clear_view_cache();
        self.cap_cache.clear();
    }

    fn encode_image(
        &mut self,
        paths: &PreviewPaths,
        key: Option<ThumbKey>,
        img: Image,
        fmt: PreviewFormat,
        clear_when_over: Option<usize>,
    ) -> Rendered {
        let _ = paths;
        if let Some(k) = key {
            let r = Rendered::new(img, fmt);
            if let Some(limit) = clear_when_over {
                if self.thumb_cache.len() > limit {
                    self.thumb_cache.clear();
                }
            }
            self.thumb_cache.insert(k, r.clone());
            r
        } else {
            Rendered::new(img, fmt)
        }
    }

    /// `render_mb_thumb(kind, idx)`.
    pub fn render_mb_thumb(
        &mut self,
        paths: &PreviewPaths,
        kind: &str,
        idx: i64,
    ) -> Result<Rendered, PreviewError> {
        let key = ThumbKey::Mb(kind.to_string(), idx);
        if let Some(r) = self.thumb_cache.get(&key) {
            return Ok(r.clone());
        }
        let im = if kind == "hw" {
            self.hw_theme_thumb(paths, idx as i32, 144, 256)?
        } else {
            self.get_thumb(paths, kind, idx, 144, 256)?
        };
        Ok(self.encode_image(
            paths,
            Some(key),
            im,
            PreviewFormat::Jpeg(88),
            Some(48),
        ))
    }

    /// `_get_gif_frames(key, path, size, fit, max_f)`.
    pub fn gif_frames(
        &mut self,
        _paths: &PreviewPaths,
        key: GifKey,
        path: &str,
        size: Option<(u32, u32)>,
        fit: &str,
        max_f: usize,
    ) -> Result<Vec<Image>, PreviewError> {
        if let Some(f) = self.gif_cache.get(&key) {
            return Ok(f.clone());
        }
        let mut frames: Vec<Image> = Vec::new();
        if max_f > 0 {
            let data = match fs::read(Path::new(path)) {
                Ok(d) => Some(d),
                Err(_) => None,
            };
            if let Some(data) = data {
                let (all_imgs, durs): (Vec<Image>, Vec<u32>) = if data.starts_with(b"GIF8") {
                    match pil::io::decode_gif(&data) {
                        Ok(fs) => {
                            let mut imgs = Vec::with_capacity(fs.len());
                            let mut dd = Vec::with_capacity(fs.len());
                            for fr in fs {
                                imgs.push(fr.image);
                                dd.push(fr.duration_ms);
                            }
                            (imgs, dd)
                        }
                        Err(_) => (Vec::new(), Vec::new()),
                    }
                } else {
                    match pil::io::decode(&data) {
                        Ok(im) => (vec![im.convert(Mode::Rgba)], vec![80]),
                        Err(_) => (Vec::new(), Vec::new()),
                    }
                };
                let _ = durs;
                let n = all_imgs.len();
                if n > 0 {
                    let step = ((n + max_f - 1) / max_f).max(1);
                    let mut i = 0;
                    while i < n {
                        let fr_rgba = all_imgs[i].clone();
                        let converted = match size {
                            Some((320, 170)) => {
                                super::imageops::fit_image(&fr_rgba, None, fit, [0, 0, 0])
                                    .map(Some)
                                    .unwrap_or(None)
                            }
                            Some((w, h)) => {
                                let fr = fr_rgba.convert(Mode::Rgb);
                                pil::ops::fit(&fr, w, h, Resample::Lanczos, 0.0, (0.5, 0.5))
                                    .map_err(pil_err)
                                    .ok()
                            }
                            None => Some(fr_rgba.convert(Mode::Rgb)),
                        };
                        if let Some(c) = converted {
                            frames.push(c);
                        }
                        i += step;
                    }
                }
            }
        }
        if self.gif_cache.len() >= 4 {
            self.gif_cache.clear();
        }
        self.gif_cache.insert(key, frames.clone());
        Ok(frames)
    }

    // ---------------------------------------------------------- man main 5"
    /// `render_mb_lcd(mode=None, idx=None, theme=None)`.
    pub fn render_mb_lcd(
        &mut self,
        paths: &PreviewPaths,
        input: &MbLcdInput,
    ) -> Result<Rendered, PreviewError> {
        let mode = input.mode.unwrap_or(input.draft.mode);
        let idx = input.idx.unwrap_or(input.draft.mode_index);
        let theme = input.theme.unwrap_or(input.draft.theme);
        let (w, h) = (288u32, 512u32);

        if mode == 0 {
            // RL.MODE_OFF
            let im = Image::new(Mode::Rgb, w as i32, h as i32, Color::rgb(6, 8, 12))
                .map_err(pil_err)?;
            return Ok(Rendered::new(im, PreviewFormat::Jpeg(86)));
        }
        if mode == 4 {
            // RL.MODE_HWMON
            let rows: Vec<(String, String)> = if input.rows.is_empty() {
                let cpu = match input.cpu_temp {
                    Some(v) => format!("{:.0}C", v),
                    None => "54C".to_string(),
                };
                let ram = match input.ram_temp {
                    Some(v) => format!("{:.1}C", v),
                    None => "42.0C".to_string(),
                };
                vec![("CPU".into(), cpu), ("RAM".into(), ram)]
            } else {
                input.rows.to_vec()
            };
            let im = self.render_demo(paths, theme, &rows, w, h)?;
            return Ok(Rendered::new(im, PreviewFormat::Jpeg(88)));
        }
        if mode == 1 {
            // RL.MODE_WALLPAPER
            if let Some(bf) = builtin_file(paths, "wall", idx as i64) {
                if bf.exists() {
                    let src = decode_file_plain(&bf)?.convert(Mode::Rgb);
                    let im = pil::ops::fit(&src, w, h, Resample::Lanczos, 0.0, (0.5, 0.5))
                        .map_err(pil_err)?;
                    return Ok(Rendered::new(im, PreviewFormat::Jpeg(88)));
                }
            }
            let im = self.get_thumb(paths, "wall", idx as i64, w, h)?;
            return Ok(Rendered::new(im, PreviewFormat::Jpeg(88)));
        }
        if mode == 3 {
            // RL.MODE_ANIM
            if let Some(bf) = builtin_file(paths, "anim", idx as i64) {
                if bf.exists() {
                    let frames = self.gif_frames(
                        paths,
                        GifKey::MbAnim(idx as i64),
                        &bf.to_string_lossy(),
                        Some((w, h)),
                        "cover",
                        24,
                    )?;
                    if !frames.is_empty() {
                        let fi = py_int_trunc(input.elapsed * 8.0).rem_euclid(frames.len() as i64);
                        let fr = frames[fi as usize].clone();
                        return Ok(Rendered::new(fr, PreviewFormat::Jpeg(85)));
                    }
                }
            }
            let im = self.get_thumb(paths, "anim", idx as i64, w, h)?;
            return Ok(Rendered::new(im, PreviewFormat::Jpeg(86)));
        }
        if mode == 2 {
            // RL.MODE_SLOT
            let ip = input.draft.image_path.as_str();
            if !ip.is_empty()
                && Path::new(ip).exists()
                && !self.has_custom(paths, "slot", idx as i64)
            {
                if let Ok(im) = prepare_image_file(
                    Path::new(ip),
                    &input.draft.image_fit,
                    input.draft.image_rotate,
                    w,
                    h,
                ) {
                    return Ok(Rendered::new(im, PreviewFormat::Jpeg(88)));
                }
            }
            let im = self.get_thumb(paths, "slot", idx as i64, w, h)?;
            return Ok(Rendered::new(im, PreviewFormat::Jpeg(88)));
        }
        let im = Image::new(Mode::Rgb, w as i32, h as i32, Color::rgb(10, 12, 16))
            .map_err(pil_err)?;
        Ok(Rendered::new(im, PreviewFormat::Jpeg(85)))
    }

    /// `render_mb_image_preview(path, fit, rotate)`.
    pub fn render_mb_image_preview(
        &mut self,
        paths: &PreviewPaths,
        path: &str,
        fit: &str,
        rotate: i32,
    ) -> Result<Rendered, PreviewError> {
        let _ = paths;
        if !path.is_empty() && Path::new(path).exists() {
            if let Ok(im) = prepare_image_file(Path::new(path), fit, rotate, 288, 512) {
                return Ok(Rendered::new(im, PreviewFormat::Jpeg(88)));
            }
        }
        let im = Image::new(Mode::Rgb, 288, 512, Color::rgb(10, 12, 16)).map_err(pil_err)?;
        Ok(Rendered::new(im, PreviewFormat::Jpeg(85)))
    }

    // ---------------------------------------------------------- man VGA
    fn faith_masks(
        &mut self,
        paths: &PreviewPaths,
        n: i32,
    ) -> Option<Arc<FaithMasks>> {
        if let Some(v) = self.faith_cache.get(&n) {
            return v.clone();
        }
        let mut out: Option<Arc<FaithMasks>> = None;
        if let Some(rect) = status_search(n) {
            let dir = paths.vga_assets_dir();
            let load = || -> Result<(Image, Image), PreviewError> {
                let p1 = dir.join(format!("faith{n}.png"));
                let p2 = dir.join(format!("faith{n}_simple.png"));
                let inv = |im: Image| -> Result<Image, PreviewError> {
                    let g = im.convert(Mode::L);
                    let mut d = g.clone().into_data();
                    for v in d.iter_mut() {
                        *v = 255 - *v;
                    }
                    Image::from_raw(Mode::L, g.width(), g.height(), d).map_err(pil_err)
                };
                let full = inv(decode_file_plain(&p1)?)?;
                let simple = inv(decode_file_plain(&p2)?)?;
                Ok((full, simple))
            };
            if let Ok((full, simple)) = load() {
                if let Ok((top, bot)) = blocks(&full, rect) {
                    out = Some(Arc::new(FaithMasks {
                        full,
                        simple,
                        top,
                        bot,
                    }));
                }
            }
        }
        self.faith_cache.insert(n, out.clone());
        out
    }

    /// `_render_vga_lcd_pil(mode=None)`.
    pub fn vga_lcd_image(
        &mut self,
        paths: &PreviewPaths,
        input: &VgaLcdInput,
        forced_mode: Option<i32>,
    ) -> Result<Image, PreviewError> {
        let (w, h) = (320u32, 170u32);
        if !input.vga_lcd_on {
            return Image::new(Mode::Rgb, w as i32, h as i32, Color::rgb(8, 10, 14))
                .map_err(pil_err);
        }
        let mode = match forced_mode.or(input.mode) {
            Some(m) => m,
            None => {
                if let Some(ov) = input.draft_override {
                    match ov {
                        "image" => 3,
                        "text" => 4,
                        "gif" => 5,
                        _ => input.gpu.lcd_mode,
                    }
                } else {
                    input.gpu.lcd_mode
                }
            }
        };
        if (0..=2).contains(&mode) {
            let m = self.faith_masks(paths, mode + 1);
            if let Some(m) = m {
                let mask_bits = input.gpu.dash_mask;
                let els: Vec<(&str, Option<&str>)> = (0..8)
                    .filter(|i| mask_bits & (1i64 << i) != 0)
                    .map(|i| STAT[i as usize])
                    .collect();
                let mut mask = if !els.is_empty() {
                    m.full.clone()
                } else {
                    m.simple.clone()
                };
                if !els.is_empty() && m.top.is_some() && m.bot.is_some() {
                    let top = match m.top {
                        Some(v) => v,
                        None => (0, 0, 0, 0),
                    };
                    let bot = match m.bot {
                        Some(v) => v,
                        None => (0, 0, 0, 0),
                    };
                    {
                        let mut d = mask.draw(crate::pil::draw::Ink::Plain);
                        d.rectangle(
                            (
                                (top.0 - 6) as f64,
                                (top.1 - 6) as f64,
                                (top.2 + 6) as f64,
                                (top.3 + 6) as f64,
                            ),
                            Some(Color::gray(0)),
                            None,
                            0,
                        )
                        .map_err(pil_err)?;
                        d.rectangle(
                            (
                                (bot.0 - 6) as f64,
                                (bot.1 - 6) as f64,
                                (bot.2 + 6) as f64,
                                (bot.3 + 6) as f64,
                            ),
                            Some(Color::gray(0)),
                            None,
                            0,
                        )
                        .map_err(pil_err)?;
                    }
                    let iv = input.gpu.dash_interval.max(1) as f64;
                    let index = ((input.elapsed / iv).floor() as i64)
                        .rem_euclid(els.len() as i64);
                    let (lab, key) = els[index as usize];
                    let value_opt = match key {
                        Some(k) => input.gpu_sample.get(k).copied(),
                        None => Some(0.0),
                    };
                    let val = match (key, value_opt) {
                        (Some(_), None) => "---".to_string(),
                        (_, Some(v)) => {
                            if v == 0.0 {
                                // Python: v or 0 -> 0 (ke ca -0.0)
                                format!("{:.0}", 0.0)
                            } else {
                                format!("{:.0}", v)
                            }
                        }
                        (None, None) => "0".to_string(),
                    };
                    self.vga_fit_text(paths, &mut mask, top, lab, "label")?;
                    self.vga_fit_text(paths, &mut mask, bot, &val, "value")?;
                }
                let painted = paint(&mask, None)?;
                return painted.resize(w, h, Resample::Lanczos).map_err(pil_err);
            }
            return self.vga_mode_thumb(paths, mode, Some(DEFAULT_STYLE));
        }
        if mode == 3 {
            let p = input.gpu.image.as_str();
            if !p.is_empty() && Path::new(p).exists() {
                if let Ok(im) = fit_image_file(Path::new(p), &input.gpu.fit, [0, 0, 0]) {
                    return Ok(im);
                }
            }
            return self.vga_mode_thumb(paths, 3, Some(DEFAULT_STYLE));
        }
        if mode == 4 {
            let txt = if input.gpu.text.is_empty() {
                "AORUS"
            } else {
                input.gpu.text.as_str()
            };
            let ts = input.gpu.text_size as f64;
            let rgb = render_lcd_text(self, paths, txt, ts, [255, 255, 255], [0, 0, 0])?;
            let m = rgb.convert(Mode::L);
            if input.gpu.rainbow {
                return rainbow_text(&m, (input.elapsed * 0.25).rem_euclid(1.0));
            }
            let mut out = Image::new(Mode::Rgb, w as i32, h as i32, Color::rgb(255, 255, 255))
                .map_err(pil_err)?;
            let dest = crate::pil::core::Box::xy(0, 0, w, h);
            out.paste(
                crate::pil::core::PasteSrc::Color(Color::rgb(20, 22, 26)),
                dest,
                Some(&m),
            )
            .map_err(pil_err)?;
            return Ok(out);
        }
        if mode == 5 {
            let p = input.gpu.gif.as_str();
            if !p.is_empty() && Path::new(p).exists() {
                let frames = self.gif_frames(
                    paths,
                    GifKey::VgaGif(p.to_string(), input.gpu.fit.clone()),
                    p,
                    Some((320, 170)),
                    &input.gpu.fit,
                    32,
                )?;
                if !frames.is_empty() {
                    let i =
                        py_int_trunc(input.elapsed * 10.0).rem_euclid(frames.len() as i64) as usize;
                    return Ok(frames[i].clone());
                }
            }
            return self.vga_mode_thumb(paths, 5, Some(DEFAULT_STYLE));
        }
        if mode == 6 {
            let pet = paths.vga_assets_dir().join("pet_ice.gif");
            if pet.exists() {
                let frames = self.gif_frames(
                    paths,
                    GifKey::VgaPet,
                    &pet.to_string_lossy(),
                    Some((320, 170)),
                    "cover",
                    24,
                )?;
                if !frames.is_empty() {
                    let i =
                        py_int_trunc(input.elapsed * 8.0).rem_euclid(frames.len() as i64) as usize;
                    return Ok(frames[i].clone());
                }
            }
            return self.vga_mode_thumb(paths, 6, Some(DEFAULT_STYLE));
        }
        if mode == 7 {
            let mut ms: Vec<i32> = input
                .gpu
                .carousel
                .iter()
                .copied()
                .filter(|&x| (0..=6).contains(&x))
                .collect();
            if ms.is_empty() {
                ms.push(0);
            }
            let iv = input.gpu.carousel_interval.max(1) as f64;
            let typeof_ = (input.elapsed / iv).floor() as i64;
            let cur = ms[typeof_.rem_euclid(ms.len() as i64) as usize];
            return self.vga_lcd_image(paths, input, Some(cur));
        }
        self.vga_mode_thumb(paths, 0, Some(DEFAULT_STYLE))
    }

    /// `render_vga_lcd(mode=None)`.
    pub fn render_vga_lcd(
        &mut self,
        paths: &PreviewPaths,
        input: &VgaLcdInput,
    ) -> Result<Rendered, PreviewError> {
        let im = self.vga_lcd_image(paths, input, None)?;
        Ok(Rendered::new(im, PreviewFormat::Png))
    }

    /// `render_vga_thumb(mode)`.
    pub fn render_vga_thumb(
        &mut self,
        paths: &PreviewPaths,
        mode: i32,
    ) -> Result<Rendered, PreviewError> {
        let m = mode.clamp(0, 7);
        let key = ThumbKey::Vga(m);
        if let Some(r) = self.thumb_cache.get(&key) {
            return Ok(r.clone());
        }
        let im = self.vga_mode_thumb(paths, m, Some(DEFAULT_STYLE))?;
        let r = Rendered::new(im, PreviewFormat::Png);
        self.thumb_cache.insert(key, r.clone());
        Ok(r)
    }

    fn ensure_view_meta(&mut self, paths: &PreviewPaths) -> Result<(), PreviewError> {
        if self.view_meta_checked {
            return Ok(());
        }
        let p = paths.gpu_dir().join("views.json");
        let data = fs::read(&p).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                PreviewError::NotFound(format!("{}", p.display()))
            } else {
                PreviewError::Io(format!("{}: {e}", p.display()))
            }
        })?;
        let _: serde_json::Value = serde_json::from_slice(&data)
            .map_err(|e| PreviewError::Decode(format!("views.json: {e}")))?;
        self.view_meta_checked = true;
        Ok(())
    }

    fn view_base(&mut self, paths: &PreviewPaths, view: &str) -> Result<Image, PreviewError> {
        if let Some(im) = self.view_bases.get(view) {
            return Ok(im.clone());
        }
        let p = paths.gpu_dir().join(format!("view_{view}.png"));
        let im = decode_file_plain(&p)?.convert(Mode::Rgba);
        self.view_bases.insert(view.to_string(), im.clone());
        Ok(im)
    }

    /// `render_vga_hero(view, sel, width)` voi `GPU_PLAIN = True`: chi
    /// doi co anh card goc (cac nhanh LED/khung LCD la ma chet, khong port).
    pub fn render_vga_hero(
        &mut self,
        paths: &PreviewPaths,
        view: &str,
        sel: &str,
        width: i32,
    ) -> Result<Rendered, PreviewError> {
        let _ = sel;
        let width = width.clamp(320, 1400) as u32;
        let base = if view == "side" {
            if self.side_base_rgba.is_none() {
                let im = decode_file_plain(&paths.side_image())?;
                self.side_base_rgba = Some(im.convert(Mode::Rgba));
            }
            match &self.side_base_rgba {
                Some(im) => im.clone(),
                None => return Err(PreviewError::Invalid("khong co anh canh".into())),
            }
        } else {
            self.ensure_view_meta(paths)?;
            let v = if view == "back" { "back" } else { "front" };
            self.view_base(paths, v)?
        };
        let k = width as f64 / base.width() as f64;
        let th = py_round_i64(base.height() as f64 * k);
        if th <= 0 {
            return Err(PreviewError::Invalid("chieu cao anh hero bang 0".into()));
        }
        let out = base
            .resize(width, th as u32, Resample::Lanczos)
            .map_err(pil_err)?;
        Ok(Rendered::new(out, PreviewFormat::Png))
    }
}

