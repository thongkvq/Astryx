//! Bo ve man TURZX 5.2" (task-40): port tu `turzx_screen.py` (dung PIL) sang
//! `astryx_render::pil` + `astryx_render::text`.
//!
//! Moi bo dem (vong gauge, khung chu nhat, anh/GIF, nen, khung video) nam
//! trong struct `Renderer` do nguoi goi giu; khong co bien toan cuc.

pub mod clock;
pub mod media;
pub mod rect;
pub mod textdraw;
pub mod util;
pub mod widgets;

pub use media::{transport_image, transport_image_cow};
pub use media::video_first_frame;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use astryx_core::history::History;
use astryx_core::turzx_cfg as cfg;
use serde_json::{Map, Number, Value};

use crate::pil::{Color, Image, Mode};
use media::Media;
use rect::RectKey;
use util::*;

struct MediaEntry {
    path: String,
    mtime: SystemTime,
    size: u64,
    media: Media,
}

struct VideoEntry {
    path: String,
    mtime: SystemTime,
    size: u64,
    image: Image,
}

#[derive(Clone, PartialEq, Eq)]
struct BgKey {
    kind: u8,
    path: String,
    mtime: Option<SystemTime>,
    size: Option<u64>,
    idx: usize,
    w: i32,
    h: i32,
    fit: String,
}

const HISTORY_SECONDS: i64 = 600;

/// Bo ve TURZX: giu cac bo dem co gioi han giong ban Python.
pub struct Renderer {
    pub base_dir: PathBuf,
    pub font_dir: PathBuf,
    /// Do lech gio dia phuong so voi UTC (giay), vd +25200 cho UTC+7.
    pub tz_offset_secs: i64,
    image_cache: VecDeque<MediaEntry>,
    video_cache: VecDeque<VideoEntry>,
    bg_cache: VecDeque<(BgKey, Image)>,
    rect_cache: VecDeque<(RectKey, (Image, i32))>,
    gauge_cache: VecDeque<(String, Image)>,
    gauge_bytes: usize,
}

impl Renderer {
    /// `base_dir`: goc project (tim asset, `turzx/assets`, ...).
    /// `font_dir`: thu muc font (thuong la `<base>/turzx/fonts`).
    pub fn new(base_dir: impl AsRef<Path>, font_dir: impl AsRef<Path>) -> Renderer {
        let raw = base_dir.as_ref();
        let abs = if raw.is_absolute() {
            raw.to_path_buf()
        } else {
            match std::env::current_dir() {
                Ok(cwd) => cwd.join(raw),
                Err(_) => raw.to_path_buf(),
            }
        };
        let base = media::normalize_lexical(&abs);
        let font = font_dir.as_ref().to_path_buf();
        Renderer {
            base_dir: base,
            font_dir: font,
            tz_offset_secs: 0,
            image_cache: VecDeque::new(),
            video_cache: VecDeque::new(),
            bg_cache: VecDeque::new(),
            rect_cache: VecDeque::new(),
            gauge_cache: VecDeque::new(),
            gauge_bytes: 0,
        }
    }

    pub fn with_tz(mut self, tz_offset_secs: i64) -> Renderer {
        self.tz_offset_secs = tz_offset_secs;
        self
    }

    pub fn set_tz_offset(&mut self, tz_offset_secs: i64) {
        self.tz_offset_secs = tz_offset_secs;
    }

    pub fn clear_gauge_cache(&mut self) {
        self.gauge_cache.clear();
        self.gauge_bytes = 0;
    }

    pub fn clear_rect_cache(&mut self) {
        self.rect_cache.clear();
    }

    /// Xoa toan bo bo dem (tien cho test do toc do).
    pub fn clear_caches(&mut self) {
        self.clear_gauge_cache();
        self.clear_rect_cache();
        self.image_cache.clear();
        self.video_cache.clear();
        self.bg_cache.clear();
    }

    fn gauge_get(&mut self, key: &str) -> Option<Image> {
        let pos = self.gauge_cache.iter().position(|(k, _)| k == key)?;
        let v = self.gauge_cache.remove(pos)?;
        let img = v.1.clone();
        self.gauge_cache.push_back(v);
        Some(img)
    }

    fn gauge_put(&mut self, key: String, img: Image) {
        let nb = (img.width() as usize) * (img.height() as usize) * 4;
        if nb > 8 * 1024 * 1024 {
            return;
        }
        if let Some(pos) = self.gauge_cache.iter().position(|(k, _)| *k == key) {
            if let Some(old) = self.gauge_cache.remove(pos) {
                let ob = (old.1.width() as usize) * (old.1.height() as usize) * 4;
                self.gauge_bytes = self.gauge_bytes.saturating_sub(ob);
            }
        }
        self.gauge_cache.push_back((key, img));
        self.gauge_bytes += nb;
        while !self.gauge_cache.is_empty()
            && (self.gauge_cache.len() > 24 || self.gauge_bytes > 8 * 1024 * 1024)
        {
            if let Some(old) = self.gauge_cache.pop_front() {
                let ob = (old.1.width() as usize) * (old.1.height() as usize) * 4;
                self.gauge_bytes = self.gauge_bytes.saturating_sub(ob);
            }
        }
    }

    /// `_load_media` co cache LRU 12 muc (kiem mtime/size).
    fn load_media(&mut self, path: &str) -> Option<&Media> {
        let md = std::fs::metadata(path).ok()?;
        let mtime = md.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let size = md.len();
        if let Some(pos) = self
            .image_cache
            .iter()
            .position(|e| e.path == path && e.mtime == mtime && e.size == size)
        {
            let e = self.image_cache.remove(pos)?;
            self.image_cache.push_back(e);
            return self.image_cache.back().map(|e| &e.media);
        }
        let media = media::load_media_data(path)?;
        if let Some(pos) = self.image_cache.iter().position(|e| e.path == path) {
            self.image_cache.remove(pos);
        }
        self.image_cache.push_back(MediaEntry {
            path: path.to_string(),
            mtime,
            size,
            media,
        });
        while self.image_cache.len() > 12 {
            self.image_cache.pop_front();
        }
        self.image_cache.back().map(|e| &e.media)
    }

    /// `video_first_frame` co cache LRU 4 muc.
    fn video_frame_cached(&mut self, path: &str) -> Option<Image> {
        let md = std::fs::metadata(path).ok()?;
        let mtime = md.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let size = md.len();
        if let Some(pos) = self
            .video_cache
            .iter()
            .position(|e| e.path == path && e.mtime == mtime && e.size == size)
        {
            let e = self.video_cache.remove(pos)?;
            let img = e.image.clone();
            self.video_cache.push_back(e);
            return Some(img);
        }
        let frame = media::video_first_frame(path)?;
        let img = frame.clone();
        self.video_cache.push_back(VideoEntry {
            path: path.to_string(),
            mtime,
            size,
            image: img,
        });
        while self.video_cache.len() > 4 {
            self.video_cache.pop_front();
        }
        Some(frame)
    }

    /// `_make_background`.
    fn make_background(
        &mut self,
        norm: &Value,
        w: i32,
        h: i32,
        t: f64,
    ) -> Res<Image> {
        let bg = match get(norm, "background") {
            Some(v) if truthy(v) => v.clone(),
            _ => Value::Object(Map::new()),
        };
        let btype = match get(&bg, "type") {
            Some(v) if truthy(v) => py_str(v),
            _ => "color".to_string(),
        };
        if btype == "color" {
            let def = cfg::parse_color(
                &Value::String("#05070c".to_string()),
                [5, 7, 12, 255],
            );
            let val = get(&bg, "value").cloned().unwrap_or(Value::Null);
            let c = cfg::parse_color(&val, def);
            return Image::new(
                Mode::Rgba,
                w,
                h,
                Color::rgba(
                    c[0].clamp(0, 255) as u8,
                    c[1].clamp(0, 255) as u8,
                    c[2].clamp(0, 255) as u8,
                    c[3].clamp(0, 255) as u8,
                ),
            );
        }
        if btype == "image" || btype == "gif" {
            let path = media::resolve_path(&self.base_dir, get(&bg, "value"));
            let path = match path {
                Some(p) => p,
                None => {
                    return Image::new(Mode::Rgba, w, h, Color::rgba(5, 7, 12, 255));
                }
            };
            let md = match std::fs::metadata(&path) {
                Ok(m) => m,
                Err(_) => {
                    return Image::new(Mode::Rgba, w, h, Color::rgba(5, 7, 12, 255));
                }
            };
            let mtime = md.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let size = md.len();
            let fit = match get(&bg, "fit") {
                Some(v) if truthy(v) => py_str(v),
                _ => "cover".to_string(),
            };
            let idx_opt: Option<usize> = {
                let media = match self.load_media(&path) {
                    Some(m) => m,
                    None => return Image::new(Mode::Rgba, w, h, Color::rgba(5, 7, 12, 255)),
                };
                if media.frames.is_empty() {
                    None
                } else if btype == "gif" && media.frames.len() > 1 {
                    Some(media::gif_frame_index(media, t)?)
                } else {
                    Some(0)
                }
            };
            let idx = match idx_opt {
                Some(i) => i,
                None => return Image::new(Mode::Rgba, w, h, Color::rgba(5, 7, 12, 255)),
            };
            let key = BgKey {
                kind: 0,
                path: path.clone(),
                mtime: Some(mtime),
                size: Some(size),
                idx,
                w,
                h,
                fit: fit.clone(),
            };
            if let Some(pos) = self.bg_cache.iter().position(|(k, _)| *k == key) {
                if let Some(v) = self.bg_cache.remove(pos) {
                    let img = v.1.clone();
                    self.bg_cache.push_back(v);
                    return Ok(img);
                }
            }
            let frame = {
                let media = match self.load_media(&path) {
                    Some(m) => m,
                    None => return Image::new(Mode::Rgba, w, h, Color::rgba(5, 7, 12, 255)),
                };
                media.frames[idx].clone()
            };
            let fitted = media::fit_rgba(&frame, w, h, &fit)?;
            let mut base = Image::new(Mode::Rgba, w, h, Color::rgba(5, 7, 12, 255))?;
            base.alpha_composite(&fitted, (0, 0))?;
            self.bg_cache.push_back((key, base.clone()));
            while self.bg_cache.len() > 8 {
                self.bg_cache.pop_front();
            }
            return Ok(base);
        }
        let mut canvas = Image::new(Mode::Rgba, w, h, Color::rgba(5, 7, 12, 255))?;
        if btype == "video" {
            let default_name = Value::String(media::DEFAULT_VIDEO_NAME.to_string());
            let val = match get(&bg, "value") {
                Some(v) if truthy(v) => v,
                _ => &default_name,
            };
            let path = media::resolve_path(&self.base_dir, Some(val));
            let fit = match get(&bg, "fit") {
                Some(v) if truthy(v) => py_str(v),
                _ => "cover".to_string(),
            };
            let st = path
                .as_ref()
                .and_then(|p| std::fs::metadata(p).ok());
            let mtime = st.as_ref().map(|m| m.modified().unwrap_or(SystemTime::UNIX_EPOCH));
            let size = st.as_ref().map(|m| m.len());
            let ckey = BgKey {
                kind: 1,
                path: path.clone().unwrap_or_default(),
                mtime,
                size,
                idx: 0,
                w,
                h,
                fit: fit.clone(),
            };
            if st.is_some() {
                if let Some(pos) = self.bg_cache.iter().position(|(k, _)| *k == ckey) {
                    if let Some(v) = self.bg_cache.remove(pos) {
                        let img = v.1.clone();
                        self.bg_cache.push_back(v);
                        return Ok(img);
                    }
                }
            }
            let frame = match &path {
                Some(p) if st.is_some() => self.video_frame_cached(p),
                _ => None,
            };
            if let Some(frame) = frame {
                let fitted = media::fit_rgba(&frame, w, h, &fit)?;
                canvas.alpha_composite(&fitted, (0, 0))?;
                if st.is_some() {
                    self.bg_cache.push_back((ckey, canvas.clone()));
                    while self.bg_cache.len() > 8 {
                        self.bg_cache.pop_front();
                    }
                }
                return Ok(canvas);
            }
        }
        Ok(canvas)
    }

    /// Ve bo cuc thanh anh (RGB; overlay=true thi RGBA nen trong suot).
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        layout: &Value,
        data: &Value,
        history: Option<&History>,
        size: Option<(i64, i64)>,
        overlay: bool,
        t: f64,
        labels: Option<&Value>,
    ) -> Res<Image> {
        let norm = cfg::normalize_layout(&Value::String("render".to_string()), layout)
            .map_err(|_| err("normalize_layout"))?;
        let orient = norm
            .get("orient")
            .and_then(Value::as_str)
            .unwrap_or("landscape")
            .to_string();
        let (w, h) = size_or_default(size, &orient)?;
        let mut canvas = if overlay {
            Image::new(Mode::Rgba, w, h, Color::rgba(0, 0, 0, 0))?
        } else {
            // make_background luon tra RGBA; khong clone them mot lan convert.
            self.make_background(&norm, w, h, t)?
        };
        let empty = Value::Object(Map::new());
        let data_obj: &Value = if data.is_object() { data } else { &empty };
        let widgets: &[Value] = norm
            .get("widgets")
            .and_then(Value::as_array)
            .map(|a| a.as_slice())
            .unwrap_or(&[]);
        let mut order: Vec<(usize, i64)> = Vec::with_capacity(widgets.len());
        for (i, wd) in widgets.iter().enumerate() {
            let z = match get(wd, "z") {
                Some(v) => py_int(v)?,
                None => 0,
            };
            order.push((i, z));
        }
        order.sort_by_key(|&(i, z)| (z, i));
        for (i, _) in order {
            let wd = &widgets[i];
            let _ = self.draw_widget(&mut canvas, wd, data_obj, history, t, overlay, labels);
        }
        if overlay {
            Ok(canvas)
        } else {
            Ok(canvas.convert(Mode::Rgb))
        }
    }

    /// `_media_frame_key` cua turzx_screen.
    pub fn media_frame_key(&mut self, layout: &Value, t: f64) -> Res<Value> {
        let mut key: Vec<Value> = Vec::new();
        let bg = match get(layout, "background") {
            Some(v) if truthy(v) => v.clone(),
            _ => Value::Object(Map::new()),
        };
        if get(&bg, "type").and_then(Value::as_str) == Some("gif") {
            if let Some(path) = media::resolve_path(&self.base_dir, get(&bg, "value")) {
                let idx = match self.load_media(&path) {
                    Some(m) => Some(media::gif_frame_index(m, t)?),
                    None => None,
                };
                if let Some(idx) = idx {
                    key.push(Value::Array(vec![
                        Value::String("bg_gif".to_string()),
                        Value::String(path),
                        number_i64(idx as i64),
                    ]));
                }
            }
        }
        if let Some(ws) = layout.get("widgets").and_then(Value::as_array) {
            for wd in ws {
                let id_v = get(wd, "id");
                let has_id = id_v.map(|v| !v.is_null()).unwrap_or(false);
                let wtype = get(wd, "type").and_then(Value::as_str);
                if has_id && wtype == Some("image") {
                    let props = props_of(wd);
                    let path_val = prop(props, "path")
                        .filter(|v| truthy(v))
                        .or_else(|| prop(props, "file").filter(|v| truthy(v)))
                        .or_else(|| prop(props, "value").filter(|v| truthy(v)));
                    if let Some(path) = media::resolve_path(&self.base_dir, path_val) {
                        let idx = match self.load_media(&path) {
                            Some(m) if m.frames.len() > 1 => {
                                Some(media::gif_frame_index(m, t)?)
                            }
                            _ => None,
                        };
                        if let Some(idx) = idx {
                            key.push(Value::Array(vec![
                                Value::String("img_gif".to_string()),
                                id_v.cloned().unwrap_or(Value::Null),
                                Value::String(path),
                                number_i64(idx as i64),
                            ]));
                        }
                    }
                } else if has_id && wtype == Some("clock") {
                    key.push(Value::Array(vec![
                        Value::String("clock".to_string()),
                        id_v.cloned().unwrap_or(Value::Null),
                        Value::String(self.clock_text(wd, t)),
                    ]));
                }
            }
        }
        Ok(Value::Array(key))
    }

    /// `_resolve_media_frames`: khung anh/GIF cua nen (khong fit).
    pub fn resolve_media_frames(&mut self, bg: &Value, t: f64) -> Option<Image> {
        let btype = get(bg, "type").and_then(Value::as_str)?;
        if btype != "image" && btype != "gif" {
            return None;
        }
        let path = media::resolve_path(&self.base_dir, get(bg, "value"))?;
        let idx = {
            let media = self.load_media(&path)?;
            if media.frames.is_empty() {
                return None;
            }
            if btype == "gif" && media.frames.len() > 1 {
                media::gif_frame_index(media, t).ok()?
            } else {
                0
            }
        };
        let media = self.load_media(&path)?;
        media.frames.get(idx).cloned()
    }

    /// `render_key` cua turzx_screen (layout tho, khong normalize).
    pub fn render_key(
        &mut self,
        layout: &Value,
        data: &Value,
        history: Option<&History>,
        t: f64,
    ) -> Res<Value> {
        let empty = Value::Object(Map::new());
        let data_obj: &Value = if data.is_object() { data } else { &empty };
        let mut vals: Vec<Value> = Vec::new();
        for src in layout_sources(layout) {
            let raw = data_obj.as_object().and_then(|o| o.get(&src));
            let rv = match to_float(raw) {
                Some(v) => number_f64(py_round_digits(v, 3))?,
                None => Value::Null,
            };
            vals.push(Value::Array(vec![Value::String(src), rv]));
        }
        let span = graph_span(layout) as usize;
        let mut graphs: Vec<Value> = Vec::new();
        for src in graph_sources(layout) {
            let hv: Vec<Value> = match history {
                Some(h) => h.values(&src),
                None => Vec::new(),
            };
            let start = hv.len().saturating_sub(span);
            let mut arr: Vec<Value> = Vec::new();
            for v in &hv[start..] {
                let rv = match to_float(Some(v)) {
                    Some(f) => number_f64(py_round_digits(f, 3))?,
                    None => Value::Null,
                };
                arr.push(rv);
            }
            graphs.push(Value::Array(vec![
                Value::String(src),
                Value::Array(arr),
            ]));
        }
        let media_key = self.media_frame_key(layout, t)?;
        let stale = match layout.get("widgets").and_then(Value::as_array) {
            Some(ws) => ws.iter().any(|wd| widgets::is_stale_quota(wd, data_obj)),
            None => false,
        };
        Ok(Value::Array(vec![
            get(layout, "name").cloned().unwrap_or(Value::Null),
            get(layout, "orient").cloned().unwrap_or(Value::Null),
            Value::Array(vals),
            Value::Array(graphs),
            media_key,
            Value::Bool(stale),
        ]))
    }
}

fn number_i64(v: i64) -> Value {
    Value::Number(Number::from(v))
}

fn number_f64(v: f64) -> Res<Value> {
    Number::from_f64(v)
        .map(Value::Number)
        .ok_or_else(|| err("so khong hop le"))
}

fn size_or_default(size: Option<(i64, i64)>, orient: &str) -> Res<(i32, i32)> {
    if let Some((w, h)) = size {
        if w > 0 && h > 0 {
            let wi = i32::try_from(w).map_err(|_| err("size qua lon"))?;
            let hi = i32::try_from(h).map_err(|_| err("size qua lon"))?;
            return Ok((wi, hi));
        }
    }
    match orient {
        "portrait" => Ok((720, 1280)),
        _ => Ok((1280, 720)),
    }
}

/// `layout_sources`.
pub fn layout_sources(layout: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Some(ws) = layout.get("widgets").and_then(Value::as_array) {
        for wd in ws {
            let t = get(wd, "type").and_then(Value::as_str);
            if !matches!(t, Some("value") | Some("gauge") | Some("bar") | Some("graph")) {
                continue;
            }
            let props = props_of(wd);
            let src = str_prop(props, "source", "");
            if !src.is_empty() && !out.contains(&src) {
                out.push(src);
            }
        }
    }
    out
}

/// `graph_sources`.
pub fn graph_sources(layout: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Some(ws) = layout.get("widgets").and_then(Value::as_array) {
        for wd in ws {
            if get(wd, "type").and_then(Value::as_str) != Some("graph") {
                continue;
            }
            let props = props_of(wd);
            let src = str_prop(props, "source", "");
            if !src.is_empty() && !out.contains(&src) {
                out.push(src);
            }
        }
    }
    out
}

fn graph_span(layout: &Value) -> i64 {
    let mut span: i64 = 60;
    if let Some(ws) = layout.get("widgets").and_then(Value::as_array) {
        for wd in ws {
            if get(wd, "type").and_then(Value::as_str) != Some("graph") {
                continue;
            }
            let props = props_of(wd);
            let n = match prop(props, "seconds") {
                Some(v) if truthy(v) => py_int(v),
                _ => Ok(60),
            };
            if let Ok(n) = n {
                span = span.max(n);
            }
        }
    }
    span.max(2).min(HISTORY_SECONDS)
}
