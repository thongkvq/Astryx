//! Ve chu giong Pillow (ImageFont/ImageDraw) + FreeType basic layout.
//!
//! Font doc bang skrifa (hinting TrueType/autohint nhu FreeType), raster hoa
//! bang ban port ftgrays (do phu chinh xac, 8 bit). Layout BASIC chi dung
//! bang `kern`, khong dung GPOS/GSUB, khong ghep dau.

mod nfc;
mod raster;
mod stroke;

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use raster::{rasterize, PathOp};
use skrifa::instance::NormalizedCoord;
use skrifa::raw::{FontRef, TableProvider as _};
use skrifa::raw::types::Fixed;
use skrifa::font::Font as SkFont;
use skrifa::{
    DrawMemory, GlyphId, HintOptions, PathSink, ScalerFont,
};

/// Cac ten font trong turzx/fonts (thu tu giong FONT_IDS cua ban Python).
pub const FONT_IDS: [&str; 5] = [
    "BeVietnamPro-Regular",
    "BeVietnamPro-SemiBold",
    "BeVietnamPro-Bold",
    "ChakraPetch-SemiBold",
    "ChakraPetch-Bold",
];
pub const DEFAULT_FONT: &str = "BeVietnamPro-Regular";
pub const DEFAULT_NUM_FONT: &str = "ChakraPetch-Bold";
const FONT_FILES: [(&str, &str); 5] = [
    ("BeVietnamPro-Regular", "BeVietnamPro-Regular.ttf"),
    ("BeVietnamPro-SemiBold", "BeVietnamPro-SemiBold.ttf"),
    ("BeVietnamPro-Bold", "BeVietnamPro-Bold.ttf"),
    ("ChakraPetch-SemiBold", "ChakraPetch-SemiBold.ttf"),
    ("ChakraPetch-Bold", "ChakraPetch-Bold.ttf"),
];

const MAX_SIZE: f32 = 2048.0;
const MAX_DIM: i64 = 16384;
const MAX_PIXELS: i64 = 8_000_000;
const MAX_COORD_26: f64 = 100_000_000.0;
const MAX_OPS: usize = 200_000;
const GLYPH_CACHE_MAX: usize = 512;
const FONT_CACHE_MAX: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextError {
    InvalidSize,
    InvalidFont,
    InvalidAnchor,
    InvalidStart,
    TooLarge,
    Hint,
    MissingFont,
    InvalidBuffer,
    InvalidStroke,
    InvalidVariation,
}

impl fmt::Display for TextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            TextError::InvalidSize => "co dai khong hop le",
            TextError::InvalidFont => "khong doc duoc font",
            TextError::InvalidAnchor => "anchor khong hop le",
            TextError::InvalidStart => "start khong hop le",
            TextError::TooLarge => "qua lon",
            TextError::Hint => "loi hinting",
            TextError::MissingFont => "khong tim thay font",
            TextError::InvalidBuffer => "bo dem khong hop le",
            TextError::InvalidStroke => "do day vien khong hop le",
            TextError::InvalidVariation => "bien the font khong hop le",
        };
        f.write_str(s)
    }
}

impl std::error::Error for TextError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mask {
    pub width: usize,
    pub height: usize,
    /// Do lech goc (x_offset, y_offset) nhu Pillow getmask2.
    pub x: i32,
    pub y: i32,
    /// Anh L, hang tu tren xuong, dai width * height.
    pub pixels: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    Gray(u8),
    Rgb([u8; 3]),
    Rgba([u8; 4]),
}

#[derive(Clone, Debug)]
pub struct FitFont {
    pub font: Arc<Font>,
    pub size: i32,
    pub lines: Vec<String>,
    pub line_height: i32,
}

#[derive(Clone, Copy, Debug)]
struct CellBox {
    x_min: i32,
    y_min: i32,
    x_max: i32,
    y_max: i32,
}

struct Glyph {
    advance: i32,
    cbox: CellBox,
    width: usize,
    rows: usize,
    bitmap_left: i32,
    bitmap_top: i32,
    pixels: Vec<u8>,
}

struct GlyphCache {
    map: HashMap<(u32, u32), Arc<Glyph>>,
    order: VecDeque<(u32, u32)>,
}

impl GlyphCache {
    fn new() -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
        }
    }
    fn get(&self, gid: u32, stroke: u32) -> Option<Arc<Glyph>> {
        self.map.get(&(gid, stroke)).cloned()
    }
    fn insert(&mut self, gid: u32, stroke: u32, glyph: Arc<Glyph>) {
        if self.map.contains_key(&(gid, stroke)) {
            return;
        }
        while self.order.len() >= GLYPH_CACHE_MAX {
            if let Some(old) = self.order.pop_front() {
                self.map.remove(&old);
            } else {
                break;
            }
        }
        self.order.push_back((gid, stroke));
        self.map.insert((gid, stroke), glyph);
    }
}

/// Thong so net vien: do lech khung, be rong them, ban kinh 26.6 va khoa cache.
#[derive(Clone, Copy, Debug)]
struct StrokeSpec {
    shift: i32,
    size_add: i32,
    radius: f64,
    key: u32,
}

fn stroke_spec(stroke_width: f64) -> Result<Option<StrokeSpec>, TextError> {
    if !stroke_width.is_finite() || stroke_width < 0.0 {
        return Err(TextError::InvalidStroke);
    }
    if stroke_width == 0.0 {
        return Ok(None);
    }
    if stroke_width > 1024.0 {
        return Err(TextError::TooLarge);
    }
    let radius = stroke_width * 64.0;
    if !radius.is_finite() || radius > MAX_COORD_26 {
        return Err(TextError::TooLarge);
    }
    // Giong Pillow: do lech lam tron nua lech xa 0, kich thuoc them ceil(2w).
    let shift = (stroke_width + 0.5).floor();
    let size_add = (stroke_width * 2.0).ceil();
    if shift > (i32::MAX as f64) * 0.5 || size_add > i32::MAX as f64 {
        return Err(TextError::TooLarge);
    }
    let key = radius.round().max(1.0);
    if key > u32::MAX as f64 {
        return Err(TextError::TooLarge);
    }
    Ok(Some(StrokeSpec {
        shift: shift as i32,
        size_add: size_add as i32,
        radius,
        key: key as u32,
    }))
}

#[derive(Clone, Copy, Debug)]
struct KernPair {
    left: u16,
    right: u16,
    value: i16,
}

#[derive(Clone)]
struct Run {
    gid: u32,
    advance: i32,
    glyph: Arc<Glyph>,
}

struct Bounds {
    width: i32,
    height: i32,
    x_offset: i32,
    y_offset: i32,
    x_min: i32,
    y_max: i32,
}

pub struct Font {
    size: f32,
    scaler: ScalerFont,
    model: SkFont,
    ascent_px: i32,
    descent_px: i32,
    asc_26: i32,
    desc_26: i32,
    units_per_em: u16,
    kern: Vec<KernPair>,
    cache: Mutex<GlyphCache>,
}

impl fmt::Debug for Font {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Font")
            .field("size", &self.size)
            .field("metrics", &(self.ascent_px, self.descent_px))
            .finish()
    }
}

fn lock_cache<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match m.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

#[inline]
fn pixel(x: i64) -> i64 {
    ((x.wrapping_add(32)) & !63) >> 6
}

#[inline]
fn floor_div64(x: i32) -> i32 {
    ((x as i64) >> 6) as i32
}

#[inline]
fn ceil_div64(x: i32) -> i32 {
    ((x as i64 + 63) >> 6) as i32
}

#[inline]
fn f26_to_px(x: f32) -> Option<i32> {
    if !x.is_finite() {
        return None;
    }
    let v = (x as f64) * 64.0;
    if !v.is_finite() || v.abs() > MAX_COORD_26 {
        return None;
    }
    Some(v.round() as i32)
}

impl Font {
    /// Nap font tu bytes, co chu `size` px (giong ImageFont.truetype(path, size)).
    pub fn load(bytes: &[u8], size: f32) -> Result<Font, TextError> {
        Font::load_inner(bytes, size, None)
    }

    /// Nap font bien the theo ten named instance (giong truetype +
    /// set_variation_by_name). Ten khong co tra loi.
    pub fn load_variation(bytes: &[u8], size: f32, name: &str) -> Result<Font, TextError> {
        let idx = named_instance_index(bytes, name)?;
        Font::load_inner(bytes, size, Some(idx))
    }

    fn load_inner(
        bytes: &[u8],
        size: f32,
        instance: Option<u32>,
    ) -> Result<Font, TextError> {
        if !size.is_finite() || size <= 0.0 || size > MAX_SIZE {
            return Err(TextError::InvalidSize);
        }
        let kern = parse_kern(bytes);
        let make = |data: Vec<u8>| -> Result<SkFont, TextError> {
            let m = SkFont::new(data, 0).ok_or(TextError::InvalidFont)?;
            Ok(match instance {
                Some(i) => m.instance_builder().named_instance(i).build(),
                None => m,
            })
        };
        let first = make(bytes.to_vec())?;
        let axis_count = first.axes().len();
        let coords: Vec<NormalizedCoord> = first.normalized_coords().to_vec();
        let model = match patch_cvt_prep(bytes, size, axis_count, &coords) {
            Some(data) => make(data)?,
            None => first,
        };
        let scaler = ScalerFont::hinted(
            model.clone(),
            size,
            HintOptions::auto_fallback(),
        );
        let upem = model.metrics().units_per_em.max(1);
        let scaled = model.metrics().scaled_26dot6(size);
        let line = scaled.h_line().or_else(|| scaled.hhea_line());
        let (asc_26, desc_26) = match line {
            Some(l) => {
                let a = f26_to_px(l.ascender.to_f32()).ok_or(TextError::TooLarge)?;
                let d = f26_to_px(l.descender.to_f32()).ok_or(TextError::TooLarge)?;
                (a, d)
            }
            None => (0, 0),
        };
        // FreeType base size metrics: ascender ceil, descender floor.
        let ascent_px = ceil_div64(asc_26);
        let descent_px = -floor_div64(desc_26);
        let asc_26 = ascent_px.saturating_mul(64);
        let desc_26 = (-descent_px).saturating_mul(64);
        Ok(Font {
            size,
            scaler,
            model,
            ascent_px,
            descent_px,
            asc_26,
            desc_26,
            units_per_em: upem,
            kern,
            cache: Mutex::new(GlyphCache::new()),
        })
    }

    pub fn size(&self) -> f32 {
        self.size
    }

    /// (ascent, descent duong) nhu FreeTypeFont.getmetrics.
    pub fn getmetrics(&self) -> (i32, i32) {
        (self.ascent_px, self.descent_px)
    }

    fn map_char(&self, ch: char) -> u32 {
        self.model
            .charmap()
            .map_unicode(ch as u32)
            .map(|g| g.to_u32())
            .unwrap_or(0)
    }

    fn kern_value(&self, left: u32, right: u32) -> Option<i32> {
        if self.kern.is_empty() {
            return None;
        }
        let l = u16::try_from(left).ok()?;
        let r = u16::try_from(right).ok()?;
        let idx = self
            .kern
            .binary_search_by_key(&(l, r), |k| (k.left, k.right))
            .ok()?;
        let v = self.kern[idx].value as f64;
        let un = self.units_per_em as f64;
        let d26 = (v * self.size as f64 * 64.0 / un).round();
        if !d26.is_finite() || d26.abs() > MAX_COORD_26 {
            return None;
        }
        Some(d26 as i32)
    }

    fn glyph(
        &self,
        gid: u32,
        stroke_key: u32,
        radius: f64,
    ) -> Result<Arc<Glyph>, TextError> {
        {
            let cache = lock_cache(&self.cache);
            if let Some(g) = cache.get(gid, stroke_key) {
                return Ok(g);
            }
        }
        let g = Arc::new(self.compute_glyph(gid, stroke_key, radius)?);
        {
            let mut cache = lock_cache(&self.cache);
            cache.insert(gid, stroke_key, g.clone());
        }
        Ok(g)
    }

    fn linear_advance(&self, gid: u32) -> i32 {
        let gm = self.model.glyph_metrics();
        let scaled = gm.scaled_26dot6(self.size);
        let id = GlyphId::new(gid);
        let v = scaled.h_advance(id).to_f32();
        f26_to_px(v).unwrap_or(0)
    }

    fn compute_glyph(
        &self,
        gid: u32,
        stroke_key: u32,
        radius: f64,
    ) -> Result<Glyph, TextError> {
        let id = GlyphId::new(gid);
        let Some(outline) = self.scaler.outline(id) else {
            let advance = self.linear_advance(gid);
            return Ok(Glyph {
                advance,
                cbox: CellBox { x_min: 0, y_min: 0, x_max: 0, y_max: 0 },
                width: 0,
                rows: 0,
                bitmap_left: 0,
                bitmap_top: 0,
                pixels: Vec::new(),
            });
        };
        let mut sink = OutlineSink::new();
        let drawn = outline
            .draw(DrawMemory::Scratch, &mut sink)
            .map_err(|_| TextError::Hint)?;
        if sink.bad {
            return Err(TextError::TooLarge);
        }
        let advance = match drawn.h_advance {
            Some(a) => f26_to_px(a).ok_or(TextError::TooLarge)?,
            None => self.linear_advance(gid),
        };
        if stroke_key != 0 {
            let mut ops: Vec<PathOp> = Vec::with_capacity(sink.ops.len() * 2);
            if !stroke::stroke_outline(&sink.ops, radius, &mut ops) {
                return Err(TextError::TooLarge);
            }
            let (left, right, bottom, top) = ops_bounds(&ops)?;
            let width = (right as i64) - (left as i64);
            let rows = (top as i64) - (bottom as i64);
            if width < 0 || rows < 0 || width > MAX_DIM || rows > MAX_DIM {
                return Err(TextError::TooLarge);
            }
            if left.abs() > 100_000 || top.abs() > 100_000 {
                return Err(TextError::TooLarge);
            }
            if width.saturating_mul(rows) > MAX_PIXELS {
                return Err(TextError::TooLarge);
            }
            let width_u = width as usize;
            let rows_u = rows as usize;
            let pixels = if width_u == 0 || rows_u == 0 {
                Vec::new()
            } else {
                rasterize(&ops, left, top, width_u, rows_u)
            };
            return Ok(Glyph {
                advance,
                cbox: CellBox {
                    x_min: left,
                    y_min: bottom,
                    x_max: right,
                    y_max: top,
                },
                width: width_u,
                rows: rows_u,
                bitmap_left: left,
                bitmap_top: top,
                pixels,
            });
        }
        let (left, right, bottom, top) = if sink.has {
            (
                floor_div64(sink.min_x),
                ceil_div64(sink.max_x),
                floor_div64(sink.min_y),
                ceil_div64(sink.max_y),
            )
        } else {
            (0, 0, 0, 0)
        };
        let width = (right as i64) - (left as i64);
        let rows = (top as i64) - (bottom as i64);
        if width < 0 || rows < 0 || width > MAX_DIM || rows > MAX_DIM {
            return Err(TextError::TooLarge);
        }
        if left.abs() > 100_000 || top.abs() > 100_000 {
            return Err(TextError::TooLarge);
        }
        if width.saturating_mul(rows) > MAX_PIXELS {
            return Err(TextError::TooLarge);
        }
        let width_u = width as usize;
        let rows_u = rows as usize;
        let pixels = if width_u == 0 || rows_u == 0 {
            Vec::new()
        } else {
            rasterize(&sink.ops, left, top, width_u, rows_u)
        };
        Ok(Glyph {
            advance,
            cbox: CellBox {
                x_min: left,
                y_min: bottom,
                x_max: right,
                y_max: top,
            },
            width: width_u,
            rows: rows_u,
            bitmap_left: left,
            bitmap_top: top,
            pixels,
        })
    }

    fn layout_runs(&self, text: &str) -> Result<Vec<Run>, TextError> {
        let mut runs: Vec<Run> = Vec::with_capacity(text.len());
        for ch in text.chars() {
            let gid = self.map_char(ch);
            let glyph = self.glyph(gid, 0, 0.0)?;
            let advance = glyph.advance;
            if let Some(prev) = runs.last_mut() {
                if prev.gid != 0 && gid != 0 {
                    if let Some(k) = self.kern_value(prev.gid, gid) {
                        prev.advance = prev.advance.wrapping_add(pixel(k as i64) as i32);
                    }
                }
            }
            runs.push(Run { gid, advance, glyph });
        }
        Ok(runs)
    }

    fn layout_bounds(
        &self,
        runs: &[Run],
        anchor: Option<&str>,
        stroke: Option<&StrokeSpec>,
    ) -> Result<Bounds, TextError> {
        let anchor = anchor.unwrap_or("la");
        if anchor.len() != 2 {
            return Err(TextError::InvalidAnchor);
        }
        let ab = anchor.as_bytes();
        let mut position: i64 = 0;
        let mut x_min: i64 = 0;
        let mut x_max: i64 = 0;
        let mut y_min: i64 = 0;
        let mut y_max: i64 = 0;
        for run in runs {
            let px = pixel(position);
            position = position.wrapping_add(run.advance as i64);
            let advanced = pixel(position);
            if advanced > x_max {
                x_max = advanced;
            }
            let g = &run.glyph;
            let c = g.cbox;
            let cxmax = c.x_max as i64 + px;
            if cxmax > x_max {
                x_max = cxmax;
            }
            let cxmin = c.x_min as i64 + px;
            if cxmin < x_min {
                x_min = cxmin;
            }
            let cymax = c.y_max as i64;
            if cymax > y_max {
                y_max = cymax;
            }
            let cymin = c.y_min as i64;
            if cymin < y_min {
                y_min = cymin;
            }
        }
        let mut x_anchor: i64 = 0;
        let mut y_anchor: i64 = 0;
        if !runs.is_empty() {
            x_anchor = match ab[0] {
                b'l' => 0,
                b'm' => pixel(position / 2),
                b'r' => pixel(position),
                _ => return Err(TextError::InvalidAnchor),
            };
            y_anchor = match ab[1] {
                b'a' => pixel(self.asc_26 as i64),
                b't' => y_max,
                b'm' => pixel((self.asc_26 as i64 + self.desc_26 as i64) / 2),
                b's' => 0,
                b'b' => y_min,
                b'd' => pixel(self.desc_26 as i64),
                _ => return Err(TextError::InvalidAnchor),
            };
        }
        let mut width = x_max - x_min;
        let mut height = y_max - y_min;
        let mut x_offset = -x_anchor + x_min;
        let mut y_offset = y_anchor - y_max;
        let mut x_min_out = x_min;
        let mut y_max_out = y_max;
        if let Some(s) = stroke {
            let shift = s.shift as i64;
            let grow = (s.size_add - s.shift) as i64;
            width += s.size_add as i64;
            height += s.size_add as i64;
            x_offset -= shift;
            y_offset -= shift;
            x_min_out -= shift;
            y_max_out += grow;
        }
        let to_i32 = |v: i64| -> Result<i32, TextError> {
            i32::try_from(v).map_err(|_| TextError::TooLarge)
        };
        Ok(Bounds {
            width: to_i32(width)?,
            height: to_i32(height)?,
            x_offset: to_i32(x_offset)?,
            y_offset: to_i32(y_offset)?,
            x_min: to_i32(x_min_out)?,
            y_max: to_i32(y_max_out)?,
        })
    }

    /// getlength giong FreeTypeFont.getlength (o day tra 26.6 / 64.0).
    pub fn getlength(&self, text: &str) -> Result<f64, TextError> {
        let runs = self.layout_runs(text)?;
        let mut length: i64 = 0;
        for run in &runs {
            length = length.wrapping_add(run.advance as i64);
        }
        Ok(length as f64 / 64.0)
    }

    /// getbbox giong FreeTypeFont.getbbox (stroke_width = 0).
    pub fn getbbox(
        &self,
        text: &str,
        anchor: Option<&str>,
    ) -> Result<(i32, i32, i32, i32), TextError> {
        self.getbbox_stroke(text, anchor, 0.0)
    }

    /// getbbox voi stroke_width nhu FreeTypeFont.getbbox(stroke_width=w).
    pub fn getbbox_stroke(
        &self,
        text: &str,
        anchor: Option<&str>,
        stroke_width: f64,
    ) -> Result<(i32, i32, i32, i32), TextError> {
        let spec = stroke_spec(stroke_width)?;
        let runs = self.layout_runs(text)?;
        let b = self.layout_bounds(&runs, anchor, spec.as_ref())?;
        Ok((
            b.x_offset,
            b.y_offset,
            b.x_offset.saturating_add(b.width),
            b.y_offset.saturating_add(b.height),
        ))
    }

    /// getmask giong FreeTypeFont.getmask2 (mode L), tra anh + do lech goc.
    pub fn getmask(
        &self,
        text: &str,
        anchor: Option<&str>,
        start: Option<(f64, f64)>,
    ) -> Result<Mask, TextError> {
        self.getmask_stroke(text, anchor, start, 0.0)
    }

    /// getmask voi stroke_width nhu FreeTypeFont.getmask2(stroke_width=w).
    pub fn getmask_stroke(
        &self,
        text: &str,
        anchor: Option<&str>,
        start: Option<(f64, f64)>,
        stroke_width: f64,
    ) -> Result<Mask, TextError> {
        let spec = stroke_spec(stroke_width)?;
        self.getmask_inner(text, anchor, start, spec.as_ref())
    }

    fn getmask_inner(
        &self,
        text: &str,
        anchor: Option<&str>,
        start: Option<(f64, f64)>,
        spec: Option<&StrokeSpec>,
    ) -> Result<Mask, TextError> {
        let (sx, sy) = start.unwrap_or((0.0, 0.0));
        if !sx.is_finite() || !sy.is_finite() {
            return Err(TextError::InvalidStart);
        }
        // C nhan float (32 bit) cho x_start/y_start.
        let sx32 = sx as f32;
        let sy32 = sy as f32;
        let runs = self.layout_runs(text)?;
        let bounds = self.layout_bounds(&runs, anchor, spec)?;
        let add_w = (sx32 as f64).ceil();
        let add_h = (sy32 as f64).ceil();
        if !add_w.is_finite() || !add_h.is_finite() {
            return Err(TextError::InvalidStart);
        }
        if add_w < -1_000_000.0 || add_h < -1_000_000.0 || add_w > 1_000_000.0 || add_h > 1_000_000.0 {
            return Err(TextError::TooLarge);
        }
        let width = (bounds.width as i64) + (add_w as i64);
        let height = (bounds.height as i64) + (add_h as i64);
        if width < 0 || height < 0 || width > MAX_DIM || height > MAX_DIM {
            return Err(TextError::TooLarge);
        }
        if width.saturating_mul(height) > MAX_PIXELS {
            return Err(TextError::TooLarge);
        }
        let width_u = width as usize;
        let height_u = height as usize;
        let mut pixels = vec![0u8; width_u.saturating_mul(height_u)];
        if runs.is_empty() || width_u == 0 || height_u == 0 {
            return Ok(Mask {
                width: width_u,
                height: height_u,
                x: bounds.x_offset,
                y: bounds.y_offset,
                pixels,
            });
        }
        let mut x = round_half_away((-bounds.x_min as f64 + sx32 as f64) * 64.0)? as i64;
        let y = round_half_away((-bounds.y_max as f64 - sy32 as f64) * 64.0)? as i64;
        // Vong 2: dan tung glyph bitmap vao mask.
        for run in &runs {
            let stroked;
            let g: &Glyph = match spec {
                Some(s) => {
                    stroked = self.glyph(run.gid, s.key, s.radius)?;
                    &stroked
                }
                None => &run.glyph,
            };
            let px = pixel(x) as i32;
            let py = pixel(y) as i32;
            x = x.wrapping_add(run.advance as i64);
            if g.width == 0 || g.rows == 0 {
                continue;
            }
            let xx = px.saturating_add(g.bitmap_left) as i64;
            let yy = -(py as i64 + g.bitmap_top as i64);
            // clip x
            let mut x0: i64 = 0;
            let mut x1: i64 = g.width as i64;
            if xx < 0 {
                x0 = -xx;
            }
            if xx + x1 > width as i64 {
                x1 = width as i64 - xx;
            }
            if x0 >= x1 {
                continue;
            }
            for row in 0..g.rows {
                let ty = yy + row as i64;
                if ty < 0 || ty >= height as i64 {
                    continue;
                }
                let base = (ty as usize) * width_u;
                let src_base = row * g.width;
                for k in x0..x1 {
                    let tk = xx + k;
                    if tk < 0 || tk >= width as i64 {
                        continue;
                    }
                    let sa = g.pixels[src_base + k as usize];
                    if sa == 0 {
                        continue;
                    }
                    let idx = base + tk as usize;
                    let cur = pixels[idx];
                    pixels[idx] = if cur > 0 {
                        clip8(sa as i32 + muldiv255(cur as i32, 255 - sa as i32))
                    } else {
                        sa
                    };
                }
            }
        }
        Ok(Mask {
            width: width_u,
            height: height_u,
            x: bounds.x_offset,
            y: bounds.y_offset,
            pixels,
        })
    }

    /// Ve text vao bo dem tho giong ImageDraw.text (L / RGB / RGBA).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_text(
        &self,
        pixels: &mut [u8],
        width: usize,
        height: usize,
        channels: usize,
        x: f64,
        y: f64,
        text: &str,
        fill: Fill,
        anchor: Option<&str>,
    ) -> Result<(), TextError> {
        self.draw_text_inner(
            pixels, width, height, channels, x, y, text, fill, anchor, 0.0, None,
        )
    }

    /// Ve text co vien giong ImageDraw.text(stroke_width=w, stroke_fill=...):
    /// ve net vien bang stroke_fill truoc, roi ve chu bang fill.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_stroke(
        &self,
        pixels: &mut [u8],
        width: usize,
        height: usize,
        channels: usize,
        x: f64,
        y: f64,
        text: &str,
        fill: Fill,
        anchor: Option<&str>,
        stroke_width: f64,
        stroke_fill: Option<Fill>,
    ) -> Result<(), TextError> {
        self.draw_text_inner(
            pixels,
            width,
            height,
            channels,
            x,
            y,
            text,
            fill,
            anchor,
            stroke_width,
            stroke_fill,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text_inner(
        &self,
        pixels: &mut [u8],
        width: usize,
        height: usize,
        channels: usize,
        x: f64,
        y: f64,
        text: &str,
        fill: Fill,
        anchor: Option<&str>,
        stroke_width: f64,
        stroke_fill: Option<Fill>,
    ) -> Result<(), TextError> {
        if channels != 1 && channels != 3 && channels != 4 {
            return Err(TextError::InvalidBuffer);
        }
        let need = width
            .checked_mul(height)
            .and_then(|v| v.checked_mul(channels))
            .ok_or(TextError::InvalidBuffer)?;
        if pixels.len() < need {
            return Err(TextError::InvalidBuffer);
        }
        if !x.is_finite() || !y.is_finite() {
            return Err(TextError::InvalidStart);
        }
        let tx = x.trunc();
        let ty = y.trunc();
        if tx.abs() > 4_000_000.0 || ty.abs() > 4_000_000.0 {
            return Err(TextError::TooLarge);
        }
        let start = (x - tx, y - ty);
        let spec = stroke_spec(stroke_width)?;
        let ink = make_ink(channels, fill)?;
        let stroke_ink = match spec {
            Some(_) => Some(make_ink(channels, stroke_fill.unwrap_or(fill))?),
            None => None,
        };
        if let (Some(spec), Some(ink_s)) = (spec.as_ref(), stroke_ink) {
            let mask = self.getmask_inner(text, anchor, Some(start), Some(spec))?;
            blit_mask(pixels, width, height, channels, tx, ty, &mask, ink_s);
        }
        let mask = self.getmask(text, anchor, Some(start))?;
        if mask.width == 0 || mask.height == 0 {
            return Ok(());
        }
        blit_mask(pixels, width, height, channels, tx, ty, &mask, ink);
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_mask(
    pixels: &mut [u8],
    width: usize,
    height: usize,
    channels: usize,
    tx: f64,
    ty: f64,
    mask: &Mask,
    ink: [u8; 4],
) {
    if mask.width == 0 || mask.height == 0 {
        return;
    }
    let cx = tx as i64 + mask.x as i64;
    let cy = ty as i64 + mask.y as i64;
    let mw = mask.width;
    let mh = mask.height;
    for my in 0..mh {
        let dy = cy + my as i64;
        if dy < 0 || dy >= height as i64 {
            continue;
        }
        for mx in 0..mw {
            let dx = cx + mx as i64;
            if dx < 0 || dx >= width as i64 {
                continue;
            }
            let m = mask.pixels[my * mw + mx];
            if m == 0 {
                continue;
            }
            let base = ((dy as usize) * width + dx as usize) * channels;
            for c in 0..channels {
                let mut cm = m;
                if channels == 4 && c != 3 {
                    let a = pixels[base + 3] as i32;
                    if a == 0 {
                        cm = 255;
                    }
                }
                let old = pixels[base + c];
                pixels[base + c] = blend_u8(cm, old, ink[c]);
            }
        }
    }
}

#[inline]
fn clip8(v: i32) -> u8 {
    if v <= 0 {
        0
    } else if v < 256 {
        v as u8
    } else {
        255
    }
}

#[inline]
fn muldiv255(a: i32, b: i32) -> i32 {
    let t = a * b + 128;
    (t + (t >> 8)) >> 8
}

#[inline]
fn blend_u8(mask: u8, old: u8, new: u8) -> u8 {
    let m = mask as u32;
    let v = (old as u32) * (255 - m) + (new as u32) * m;
    let t = v + 128;
    (((t >> 8) + t) >> 8) as u8
}

fn make_ink(channels: usize, fill: Fill) -> Result<[u8; 4], TextError> {
    match (channels, fill) {
        (1, Fill::Gray(g)) => Ok([g, 0, 0, 0]),
        (1, Fill::Rgb(c)) => Ok([c[0], 0, 0, 0]),
        (3, Fill::Rgb(c)) => Ok([c[0], c[1], c[2], 0]),
        (3, Fill::Rgba(c)) => Ok([c[0], c[1], c[2], 0]),
        (4, Fill::Rgba(c)) => Ok([c[0], c[1], c[2], c[3]]),
        (4, Fill::Rgb(c)) => Ok([c[0], c[1], c[2], 255]),
        _ => Err(TextError::InvalidBuffer),
    }
}

fn round_half_away(v: f64) -> Result<i32, TextError> {
    if !v.is_finite() {
        return Err(TextError::InvalidStart);
    }
    let r = v.round();
    if r < i32::MIN as f64 || r > i32::MAX as f64 {
        return Err(TextError::TooLarge);
    }
    Ok(r as i32)
}

struct OutlineSink {
    ops: Vec<PathOp>,
    min_x: i32,
    min_y: i32,
    max_x: i32,
    max_y: i32,
    has: bool,
    bad: bool,
}

impl OutlineSink {
    fn new() -> Self {
        Self {
            ops: Vec::new(),
            min_x: 0,
            min_y: 0,
            max_x: 0,
            max_y: 0,
            has: false,
            bad: false,
        }
    }
    fn conv(v: f32) -> Option<i32> {
        if !v.is_finite() {
            return None;
        }
        let x = (v as f64) * 64.0;
        if !x.is_finite() || x.abs() > MAX_COORD_26 {
            return None;
        }
        Some(x.round() as i32)
    }
    fn push_op(&mut self, op: PathOp) {
        if self.ops.len() >= MAX_OPS {
            self.bad = true;
            return;
        }
        self.ops.push(op);
    }
    fn add_point(&mut self, x: i32, y: i32) {
        if !self.has {
            self.min_x = x;
            self.max_x = x;
            self.min_y = y;
            self.max_y = y;
            self.has = true;
        } else {
            if x < self.min_x {
                self.min_x = x;
            }
            if x > self.max_x {
                self.max_x = x;
            }
            if y < self.min_y {
                self.min_y = y;
            }
            if y > self.max_y {
                self.max_y = y;
            }
        }
    }
}

impl PathSink for OutlineSink {
    fn move_to(&mut self, x: f32, y: f32) {
        let (Some(x), Some(y)) = (Self::conv(x), Self::conv(y)) else {
            self.bad = true;
            return;
        };
        self.add_point(x, y);
        self.push_op(PathOp::Move(x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let (Some(x), Some(y)) = (Self::conv(x), Self::conv(y)) else {
            self.bad = true;
            return;
        };
        self.add_point(x, y);
        self.push_op(PathOp::Line(x, y));
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let (Some(cx), Some(cy), Some(x), Some(y)) = (
            Self::conv(cx0),
            Self::conv(cy0),
            Self::conv(x),
            Self::conv(y),
        ) else {
            self.bad = true;
            return;
        };
        self.add_point(cx, cy);
        self.add_point(x, y);
        self.push_op(PathOp::Quad(cx, cy, x, y));
    }
    fn curve_to(
        &mut self,
        cx0: f32,
        cy0: f32,
        cx1: f32,
        cy1: f32,
        x: f32,
        y: f32,
    ) {
        let (Some(a), Some(b), Some(c), Some(d), Some(x), Some(y)) = (
            Self::conv(cx0),
            Self::conv(cy0),
            Self::conv(cx1),
            Self::conv(cy1),
            Self::conv(x),
            Self::conv(y),
        ) else {
            self.bad = true;
            return;
        };
        self.add_point(a, b);
        self.add_point(c, d);
        self.add_point(x, y);
        self.push_op(PathOp::Cubic(a, b, c, d, x, y));
    }
    fn close(&mut self) {
        self.push_op(PathOp::Close);
    }
}

fn ops_bounds(ops: &[PathOp]) -> Result<(i32, i32, i32, i32), TextError> {
    let mut min_x = i64::MAX;
    let mut min_y = i64::MAX;
    let mut max_x = i64::MIN;
    let mut max_y = i64::MIN;
    let mut add = |x: i32, y: i32| {
        let (x, y) = (x as i64, y as i64);
        if x < min_x {
            min_x = x;
        }
        if x > max_x {
            max_x = x;
        }
        if y < min_y {
            min_y = y;
        }
        if y > max_y {
            max_y = y;
        }
    };
    for op in ops {
        match *op {
            PathOp::Move(x, y) | PathOp::Line(x, y) => add(x, y),
            PathOp::Quad(cx, cy, x, y) => {
                add(cx, cy);
                add(x, y);
            }
            PathOp::Cubic(c1x, c1y, c2x, c2y, x, y) => {
                add(c1x, c1y);
                add(c2x, c2y);
                add(x, y);
            }
            PathOp::Close => {}
        }
    }
    if min_x > max_x {
        return Ok((0, 0, 0, 0));
    }
    let left = floor_div64_i64(min_x);
    let right = ceil_div64_i64(max_x);
    let bottom = floor_div64_i64(min_y);
    let top = ceil_div64_i64(max_y);
    let conv = |v: i64| i32::try_from(v).map_err(|_| TextError::TooLarge);
    Ok((conv(left)?, conv(right)?, conv(bottom)?, conv(top)?))
}

#[inline]
fn floor_div64_i64(v: i64) -> i64 {
    v >> 6
}

#[inline]
fn ceil_div64_i64(v: i64) -> i64 {
    (v + 63) >> 6
}

fn parse_kern(data: &[u8]) -> Vec<KernPair> {
    let mut out = Vec::new();
    let u16_at = |off: usize| -> Option<u16> {
        let b = data.get(off..off + 2)?;
        Some(u16::from_be_bytes([b[0], b[1]]))
    };
    let u32_at = |off: usize| -> Option<u32> {
        let b = data.get(off..off + 4)?;
        Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    let Some(num_tables) = u16_at(4) else {
        return out;
    };
    let mut kern_off = None;
    for i in 0..num_tables as usize {
        let off = 12 + i * 16;
        if data.get(off..off + 4) == Some(b"kern") {
            if let (Some(o), Some(_l)) = (u32_at(off + 8), u32_at(off + 12)) {
                kern_off = Some(o as usize);
                break;
            }
        }
    }
    let Some(base) = kern_off else {
        return out;
    };
    let Some(version) = u16_at(base) else {
        return out;
    };
    if version != 0 {
        return out;
    }
    let Some(n_tables) = u16_at(base + 2) else {
        return out;
    };
    let mut pos = base + 4;
    for _ in 0..n_tables {
        let Some(_start) = u16_at(pos) else { break };
        let Some(len) = u16_at(pos + 2) else { break };
        let Some(coverage) = u16_at(pos + 4) else { break };
        let format = (coverage >> 8) & 0xff;
        let horizontal = coverage & 1 != 0;
        let minimum = coverage & 2 != 0;
        let cross = coverage & 4 != 0;
        if format == 0 && horizontal && !minimum && !cross {
            if let Some(n_pairs) = u16_at(pos + 6) {
                for i in 0..n_pairs as usize {
                    let p = pos + 14 + i * 6;
                    let Some(l) = u16_at(p) else { break };
                    let Some(r) = u16_at(p + 2) else { break };
                    let Some(vb) = data.get(p + 4..p + 6) else { break };
                    let v = i16::from_be_bytes([vb[0], vb[1]]);
                    out.push(KernPair { left: l, right: r, value: v });
                }
            }
        }
        let step = len as usize;
        if step < 6 {
            break;
        }
        pos = pos.saturating_add(step);
    }
    out.sort_by_key(|k| (k.left, k.right));
    out.dedup_by_key(|k| (k.left, k.right));
    out
}

// ------------------------------------------------- cvt ban dau giong FreeType
//
// skrifa scale CVT ban dau bang Fixed(scale >> 6) nen mat 6 bit le, lech
// toi da 1/64 px so voi FT_MulFix cua FreeType. Lech nay co the lam cac
// lenh FLOOR trong prep/glyph doi ket qua nua pixel. Ta chen lenh WCVTP
// vao dau bang prep de dat lai cac CVT bi lech cho khop FreeType.
// Khong dung font nao khac: chi sua ban sao trong bo nho cua Font::load.

#[inline]
fn ft_mulfix(a: i64, b: i64) -> i64 {
    let ab = a.wrapping_mul(b);
    (ab.wrapping_add(0x8000).wrapping_sub(if ab < 0 { 1 } else { 0 })) >> 16
}

fn read_u16(data: &[u8], off: usize) -> Option<u16> {
    let b = data.get(off..off.checked_add(2)?)?;
    Some(u16::from_be_bytes([b[0], b[1]]))
}

fn read_u32(data: &[u8], off: usize) -> Option<u32> {
    let b = data.get(off..off.checked_add(4)?)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn sfnt_tables(data: &[u8]) -> Option<Vec<([u8; 4], Vec<u8>)>> {
    if data.len() < 12 || data.get(0..4) == Some(b"ttcf") {
        return None;
    }
    let n = read_u16(data, 4)? as usize;
    if n == 0 || n > 1024 {
        return None;
    }
    let dir_end = 12usize.checked_add(n.checked_mul(16)?)?;
    if dir_end > data.len() {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let off = 12 + i * 16;
        let tag_b = data.get(off..off + 4)?;
        let tag = [tag_b[0], tag_b[1], tag_b[2], tag_b[3]];
        let toff = read_u32(data, off + 8)? as usize;
        let tlen = read_u32(data, off + 12)? as usize;
        let end = toff.checked_add(tlen)?;
        if end > data.len() {
            return None;
        }
        out.push((tag, data.get(toff..end)?.to_vec()));
    }
    Some(out)
}

/// Tao ban sao font co prep duoc chen WCVTP sua CVT ban dau cho khop FreeType.
/// Tra None neu khong can sua hoac font khong theo duong TrueType bytecode.
fn patch_cvt_prep(
    bytes: &[u8],
    size: f32,
    axis_count: u32,
    coords: &[NormalizedCoord],
) -> Option<Vec<u8>> {
    if !size.is_finite() || size <= 0.0 || size > MAX_SIZE {
        return None;
    }
    let mut tables = sfnt_tables(bytes)?;
    if !tables.iter().any(|(t, _)| t == b"glyf") {
        return None;
    }
    let head = tables.iter().position(|(t, _)| t == b"head")?;
    let cvt_pos = tables.iter().position(|(t, _)| t == b"cvt ")?;
    let prep_pos = tables.iter().position(|(t, _)| t == b"prep")?;
    if tables[head].1.len() < 54 {
        return None;
    }
    let upem = read_u16(&tables[head].1, 18)? as u64;
    if upem == 0 {
        return None;
    }
    let flags = read_u16(&tables[head].1, 16)?;
    let force_integer = flags & 0x0008 != 0;

    // skrifa: Fixed::from_bits((ppem*64) as i32) / Fixed::from_bits(upem)
    let ppem = if force_integer {
        ((size as f64) * 64.0).round() / 64.0
    } else {
        size as f64
    };
    let au_f = ppem * 64.0;
    if !au_f.is_finite() || au_f <= 0.0 || au_f > i32::MAX as f64 {
        return None;
    }
    let au = au_f as u64;
    let scale_bits = ((au << 16) + (upem >> 1)) / upem;
    if scale_bits > i32::MAX as u64 {
        return None;
    }
    let scale_bits = scale_bits as i64;
    let xbits = scale_bits >> 6;
    // FreeType: cvt 26.6 nhan FT_DivFix(ppem, upem) = round(au * 1024 / upem).
    let x_scale = ((au << 10) + (upem >> 1)) / upem;
    if x_scale > i32::MAX as u64 {
        return None;
    }
    let x_scale = x_scale as i64;

    let cvt_raw = &tables[cvt_pos].1;
    let cvt_len = cvt_raw.len() / 2;
    if cvt_len == 0 {
        return None;
    }
    // Font bien the: ap cvar truoc khi so sanh (giong FreeType: base*64 +
    // delta 16.16 doi sang 26.6, giong HintInstance::setup cua skrifa).
    let mut deltas: Vec<i32> = Vec::new();
    if axis_count > 0 && tables.iter().any(|(t, _)| t == b"fvar") {
        let fr = FontRef::new(bytes).ok()?;
        if let Ok(cvar) = fr.cvar() {
            let mut d = vec![0i32; cvt_len];
            let zeros: Vec<NormalizedCoord>;
            let c: &[NormalizedCoord] = if coords.len() == axis_count as usize {
                coords
            } else {
                zeros = vec![NormalizedCoord::ZERO; axis_count as usize];
                &zeros
            };
            let axis_u16 = u16::try_from(axis_count).ok()?;
            cvar.deltas(axis_u16, c, &mut d)?;
            deltas = d;
        }
    }
    let use_cvar = !deltas.is_empty();
    let mut prefix: Vec<u8> = Vec::new();
    for i in 0..cvt_len {
        let v = i16::from_be_bytes([cvt_raw[i * 2], cvt_raw[i * 2 + 1]]) as i64;
        let mut pre = v.wrapping_mul(64);
        if use_cvar {
            let d = deltas.get(i).copied().unwrap_or(0);
            pre = pre.wrapping_add(Fixed::from_bits(d).to_f26dot6().to_bits() as i64);
        }
        let ft = if use_cvar {
            ft_mulfix(pre, x_scale)
        } else {
            ft_mulfix(v, scale_bits)
        };
        let sk = ft_mulfix(pre, xbits);
        if ft == sk {
            continue;
        }
        // ft la gia tri 26.6; chi chen duoc khi vua mot word co dau.
        if !(-32768..=32767).contains(&ft) {
            continue;
        }
        if i <= 255 {
            prefix.push(0xB0); // PUSHB[1]
            prefix.push(i as u8);
        } else if i <= 65535 {
            prefix.push(0xB8); // PUSHW[1]
            prefix.extend_from_slice(&(i as u16).to_be_bytes());
        } else {
            continue;
        }
        let ft16 = ft as i16;
        prefix.push(0xB8); // PUSHW[1]
        prefix.extend_from_slice(&ft16.to_be_bytes());
        prefix.push(0x44); // WCVTP
    }
    if prefix.is_empty() {
        return None;
    }
    let mut new_prep = prefix;
    new_prep.extend_from_slice(&tables[prep_pos].1);
    tables[prep_pos].1 = new_prep;

    // head.checkSumAdjustment = 0 truoc khi tinh checksum.
    if tables[head].1.len() >= 12 {
        for b in tables[head].1.get_mut(8..12)? {
            *b = 0;
        }
    }
    tables.sort_by(|a, b| a.0.cmp(&b.0));
    let n = tables.len();
    let mut search_range = 1usize;
    let mut entry_selector = 0u16;
    while search_range * 2 <= n {
        search_range *= 2;
        entry_selector += 1;
    }
    let range_shift = n * 16 - search_range * 16;
    let size_total: usize = tables.iter().map(|(_, d)| (d.len() + 3) & !3).sum();
    let data_start = 12usize.checked_add(n.checked_mul(16)?)?;
    let mut out: Vec<u8> =
        Vec::with_capacity(data_start.checked_add(size_total)?);
    out.extend_from_slice(bytes.get(0..4)?);
    out.extend_from_slice(&(n as u16).to_be_bytes());
    out.extend_from_slice(&((search_range * 16) as u16).to_be_bytes());
    out.extend_from_slice(&entry_selector.to_be_bytes());
    out.extend_from_slice(&(range_shift as u16).to_be_bytes());
    let mut data: Vec<u8> = Vec::with_capacity(size_total);
    let mut head_off: Option<usize> = None;
    for (tag, body) in &tables {
        let off = data_start + data.len();
        if tag == b"head" {
            head_off = Some(off);
        }
        let padded_len = (body.len() + 3) & !3;
        let mut sum: u32 = 0;
        let mut k = 0usize;
        while k < padded_len {
            let b0 = body.get(k).copied().unwrap_or(0);
            let b1 = body.get(k + 1).copied().unwrap_or(0);
            let b2 = body.get(k + 2).copied().unwrap_or(0);
            let b3 = body.get(k + 3).copied().unwrap_or(0);
            sum = sum.wrapping_add(u32::from_be_bytes([b0, b1, b2, b3]));
            k += 4;
        }
        out.extend_from_slice(tag);
        out.extend_from_slice(&sum.to_be_bytes());
        out.extend_from_slice(&(off as u32).to_be_bytes());
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        data.extend_from_slice(body);
        for _ in body.len()..padded_len {
            data.push(0);
        }
    }
    out.extend_from_slice(&data);
    let head_off = head_off?;
    let mut total: u32 = 0;
    let mut k = 0usize;
    while k + 4 <= out.len() {
        total = total.wrapping_add(u32::from_be_bytes([
            out[k],
            out[k + 1],
            out[k + 2],
            out[k + 3],
        ]));
        k += 4;
    }
    let adj = 0xB1B0AFBAu32.wrapping_sub(total);
    let a = out.get_mut(head_off + 8..head_off + 12)?;
    a.copy_from_slice(&adj.to_be_bytes());
    Some(out)
}

// ------------------------------------------------------- helper turzx_screen

fn latin1_string(bytes: &[u8]) -> String {
    bytes.iter().map(|b| *b as char).collect()
}

/// Doc fvar: tra ve danh sach subfamilyNameID theo thu tu named instance.
fn parse_fvar_instances(fvar: &[u8]) -> Option<Vec<u16>> {
    if fvar.len() < 16 {
        return None;
    }
    let axes_off = read_u16(fvar, 4)? as usize;
    let axis_count = read_u16(fvar, 8)? as usize;
    let axis_size = read_u16(fvar, 10)? as usize;
    let inst_count = read_u16(fvar, 12)? as usize;
    let inst_size = read_u16(fvar, 14)? as usize;
    let stride = inst_size.max(4);
    let base = axes_off.checked_add(axis_count.checked_mul(axis_size)?)?;
    let end = base.checked_add(inst_count.checked_mul(stride)?)?;
    if end > fvar.len() {
        return None;
    }
    let mut out = Vec::with_capacity(inst_count);
    for i in 0..inst_count {
        out.push(read_u16(fvar, base + i * stride)?);
    }
    Some(out)
}

/// Doc bang name: (nameID, chuoi da bo byte 0) theo thu tu record.
fn parse_name_records(name: &[u8]) -> Vec<(u16, Vec<u8>)> {
    let mut out = Vec::new();
    let Some(count) = read_u16(name, 2) else {
        return out;
    };
    let Some(str_off) = read_u16(name, 4) else {
        return out;
    };
    let str_off = str_off as usize;
    for i in 0..count as usize {
        let rec = 6 + i * 12;
        let Some(name_id) = read_u16(name, rec + 6) else {
            break;
        };
        let Some(len) = read_u16(name, rec + 8) else {
            break;
        };
        let Some(off) = read_u16(name, rec + 10) else {
            break;
        };
        let Some(start) = str_off.checked_add(off as usize) else {
            break;
        };
        let Some(end) = start.checked_add(len as usize) else {
            break;
        };
        let Some(raw) = name.get(start..end) else {
            continue;
        };
        let cleaned: Vec<u8> = raw.iter().copied().filter(|b| *b != 0).collect();
        out.push((name_id, cleaned));
    }
    out
}

fn variation_tables(bytes: &[u8]) -> Result<(Vec<u16>, Vec<(u16, Vec<u8>)>), TextError> {
    let tables = sfnt_tables(bytes).ok_or(TextError::InvalidVariation)?;
    let fvar = tables
        .iter()
        .find(|(t, _)| t == b"fvar")
        .map(|(_, d)| d.as_slice())
        .ok_or(TextError::InvalidVariation)?;
    let ids = parse_fvar_instances(fvar).ok_or(TextError::InvalidVariation)?;
    let records = tables
        .iter()
        .find(|(t, _)| t == b"name")
        .map(|(_, d)| parse_name_records(d))
        .unwrap_or_default();
    Ok((ids, records))
}

/// Danh sach ten bien the giong FreeTypeFont.get_variation_names (moi
/// instance, moi name record trung nameID; byte 0 bi bo nhu Pillow).
pub fn variation_names(bytes: &[u8]) -> Result<Vec<String>, TextError> {
    let (ids, records) = variation_tables(bytes)?;
    let mut out = Vec::new();
    for id in ids {
        for (nid, raw) in &records {
            if *nid == id {
                out.push(latin1_string(raw));
            }
        }
    }
    Ok(out)
}

fn named_instance_index(bytes: &[u8], name: &str) -> Result<u32, TextError> {
    let (ids, records) = variation_tables(bytes)?;
    for (i, id) in ids.iter().enumerate() {
        for (nid, raw) in &records {
            if nid == id && latin1_string(raw) == name {
                return Ok(i as u32);
            }
        }
    }
    Err(TextError::InvalidVariation)
}

/// fonts() cua turzx_screen.
pub fn fonts() -> Vec<String> {
    FONT_IDS.iter().map(|s| s.to_string()).collect()
}

/// _font_path cua turzx_screen, tim trong mot thu muc font.
pub fn font_path(name: &str, font_dir: &Path) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    let mut filename = FONT_FILES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, f)| f.to_string())
        .unwrap_or_else(|| name.to_string());
    let low = filename.to_lowercase();
    if !(low.ends_with(".ttf") || low.ends_with(".otf")) {
        filename.push_str(".ttf");
    }
    let direct = font_dir.join(&filename);
    if direct.is_file() {
        return Some(direct);
    }
    let low = filename.to_lowercase();
    if let Ok(rd) = fs::read_dir(font_dir) {
        for entry in rd.flatten() {
            let fnm = entry.file_name();
            let fnm = fnm.to_string_lossy();
            let l = fnm.to_lowercase();
            if l == low && (l.ends_with(".ttf") || l.ends_with(".otf")) {
                return Some(entry.path());
            }
        }
    }
    None
}

struct FontCacheEntry {
    key: (String, String, i32),
    font: Arc<Font>,
}

static FONT_CACHE: OnceLock<Mutex<VecDeque<FontCacheEntry>>> = OnceLock::new();

fn font_cache() -> &'static Mutex<VecDeque<FontCacheEntry>> {
    FONT_CACHE.get_or_init(|| Mutex::new(VecDeque::new()))
}

/// get_font cua turzx_screen (co cache 256 muc).
pub fn get_font(
    name: Option<&str>,
    size: i32,
    font_dir: &Path,
) -> Result<Arc<Font>, TextError> {
    let size = size.max(1);
    let key_name = name.unwrap_or("").to_string();
    let dir_key = font_dir.to_string_lossy().into_owned();
    {
        let cache = lock_cache(font_cache());
        for e in cache.iter() {
            if e.key.0 == dir_key && e.key.1 == key_name && e.key.2 == size {
                return Ok(e.font.clone());
            }
        }
    }
    let path = font_path(&key_name, font_dir)
        .or_else(|| font_path(DEFAULT_FONT, font_dir));
    let mut font_opt = None;
    if let Some(p) = path {
        if let Ok(bytes) = fs::read(&p) {
            if let Ok(f) = Font::load(&bytes, size as f32) {
                font_opt = Some(f);
            }
        }
    }
    if font_opt.is_none() {
        for fallback in ["BeVietnamPro-Regular", "DejaVuSans"] {
            if let Some(p) = font_path(fallback, font_dir) {
                if let Ok(bytes) = fs::read(&p) {
                    if let Ok(f) = Font::load(&bytes, size as f32) {
                        font_opt = Some(f);
                        break;
                    }
                }
            }
        }
    }
    let font = Arc::new(font_opt.ok_or(TextError::MissingFont)?);
    {
        let mut cache = lock_cache(font_cache());
        while cache.len() >= FONT_CACHE_MAX {
            cache.pop_front();
        }
        cache.push_back(FontCacheEntry {
            key: (dir_key, key_name, size),
            font: font.clone(),
        });
    }
    Ok(font)
}

/// _text_bbox cua turzx_screen (co fallback neu font bao loi).
pub fn text_bbox(font: &Font, text: &str) -> (i32, i32, i32, i32) {
    match font.getbbox(text, None) {
        Ok(b) => b,
        Err(_) => (0, 0, text.chars().count() as i32 * 8, 12),
    }
}

/// _line_height cua turzx_screen.
pub fn line_height(font: &Font) -> i32 {
    let b = text_bbox(font, "Ágỹ");
    let h = b.3.saturating_sub(b.1);
    if h < 1 {
        1
    } else {
        h
    }
}

/// _measure_line cua turzx_screen.
pub fn measure_line(font: &Font, line: &str, letter_spacing: f64) -> f64 {
    if letter_spacing == 0.0 {
        return font.getlength(line).unwrap_or(0.0);
    }
    let s = nfc::nfc(line);
    if s.is_empty() {
        return 0.0;
    }
    let mut total = 0.0f64;
    let count = s.chars().count();
    for ch in s.chars() {
        let ch_s = ch.to_string();
        total += font.getlength(&ch_s).unwrap_or(0.0);
    }
    total += letter_spacing * (count.saturating_sub(1) as f64);
    total
}

/// _fit_font cua turzx_screen.
#[allow(clippy::too_many_arguments)]
pub fn fit_font(
    name: &str,
    size: i32,
    text: &str,
    max_w: f64,
    max_h: f64,
    min_size: i32,
    letter_spacing: f64,
    font_dir: &Path,
) -> Result<FitFont, TextError> {
    let lines: Vec<String> = text.split('\n').map(|s| s.to_string()).collect();
    let mut sz = size.max(min_size);
    loop {
        let font = get_font(Some(name), sz, font_dir)?;
        let w = lines
            .iter()
            .map(|line| measure_line(&font, line, letter_spacing))
            .fold(0.0f64, f64::max);
        let lh = line_height(&font);
        let gap = ((sz as f64 * 0.18) as i32).max(1);
        let total_h = (lh as i64) * (lines.len() as i64)
            + ((lines.len().saturating_sub(1)) as i64) * (gap as i64);
        if (max_w <= 0.0 || w <= max_w)
            && (max_h <= 0.0 || (total_h as f64) <= max_h)
        {
            return Ok(FitFont { font, size: sz, lines, line_height: lh });
        }
        if sz <= min_size {
            return Ok(FitFont { font, size: sz, lines, line_height: lh });
        }
        let next = (sz as f64 * 0.92) as i32;
        sz = if next < sz { next.max(min_size) } else { (sz - 1).max(min_size) };
    }
}
