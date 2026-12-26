//! Tim font theo dung thu tu cua ban Python va ve chu kieu Pillow.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::pil::Image;
use crate::text::{Fill, Font};

use super::{PreviewError, PreviewPaths};

pub(crate) type FontBytes = HashMap<PathBuf, Arc<Vec<u8>>>;

/// Thu tu ten font giong `ui_extras._font` / `aorus_gpu.render_text`.
pub(crate) const FONT_BOLD: [&str; 3] = ["segoeuib.ttf", "arialbd.ttf", "DejaVuSans-Bold.ttf"];
pub(crate) const FONT_REGULAR: [&str; 3] = ["segoeui.ttf", "arial.ttf", "DejaVuSans.ttf"];
pub(crate) const FONT_TEXT: [&str; 4] = [
    "segoeuib.ttf",
    "arialbd.ttf",
    "DejaVuSans-Bold.ttf",
    "DejaVuSans.ttf",
];
pub(crate) const FONT_COND: [&str; 3] = [
    "bahnschrift.ttf",
    "DejaVuSansCondensed-Bold.ttf",
    "arialbd.ttf",
];

fn font_file(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    let p = Path::new(name);
    if p.is_absolute() {
        return p.is_file().then(|| p.to_path_buf());
    }
    for d in dirs {
        let cand = d.join(name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    // Giong Pillow: ten duong dan tuong doi cung duoc thu truc tiep.
    if p.is_file() {
        return Some(p.to_path_buf());
    }
    None
}

fn read_font_bytes(path: &Path, cache: &mut FontBytes) -> Result<Arc<Vec<u8>>, PreviewError> {
    if let Some(b) = cache.get(path) {
        return Ok(Arc::clone(b));
    }
    let data = fs::read(path).map_err(|e| PreviewError::Io(format!("{}: {e}", path.display())))?;
    let arc = Arc::new(data);
    cache.insert(path.to_path_buf(), Arc::clone(&arc));
    Ok(arc)
}

fn font_size(size: f64) -> f32 {
    // Pillow nhan so nguyen/float; ban Python truyen int (hoac float cho
    // ham _hw_font? int(ft*k) -> int). Kich thuoc <= 0 thi Pillow loi va
    // roi ve load_default (Aileron 10). Ta dung 10 cho truong hop do.
    if size.is_finite() && size > 0.0 {
        size as f32
    } else {
        10.0
    }
}

fn load_plain_from(
    font_dirs: &[PathBuf],
    cache: &mut FontBytes,
    names: &[&str],
    size: f64,
) -> Result<Font, PreviewError> {
    let sz = font_size(size);
    for name in names {
        if let Some(p) = font_file(font_dirs, name) {
            let bytes = read_font_bytes(&p, cache)?;
            match Font::load(&bytes, sz) {
                Ok(f) => return Ok(f),
                Err(_) => continue,
            }
        }
    }
    Err(PreviewError::Font(
        "khong tim thay font nao trong danh sach".into(),
    ))
}

pub(crate) fn load_ui_font(
    paths: &PreviewPaths,
    cache: &mut FontBytes,
    size: f64,
    bold: bool,
) -> Result<Font, PreviewError> {
    let names: &[&str] = if bold { &FONT_BOLD } else { &FONT_REGULAR };
    load_plain_from(&paths.font_dirs, cache, names, size)
}

pub(crate) fn load_text_font(
    paths: &PreviewPaths,
    cache: &mut FontBytes,
    size: f64,
) -> Result<Font, PreviewError> {
    load_plain_from(&paths.font_dirs, cache, &FONT_TEXT, size)
}

/// `ui_extras._hw_font`: thu tung bien the cua bahnschrift, neu khong duoc
/// thi quay ve `_font(size, True)`.
pub(crate) fn load_hw_font(
    paths: &PreviewPaths,
    cache: &mut FontBytes,
    size: f64,
) -> Result<Font, PreviewError> {
    let sz = font_size(size);
    for var in ["Bold Condensed", "Bold SemiCondensed"] {
        if let Some(p) = font_file(&paths.font_dirs, "bahnschrift.ttf") {
            let bytes = read_font_bytes(&p, cache)?;
            if let Ok(f) = Font::load_variation(&bytes, sz, var) {
                return Ok(f);
            }
        }
    }
    load_ui_font(paths, cache, size, true)
}

/// `vga_demo._cond_font`: nap bahnschrift, thu bien the "Bold Condensed"
/// nhung neu thu that bai van tra font goc (khong bo file).
pub(crate) fn load_cond_font(
    paths: &PreviewPaths,
    cache: &mut FontBytes,
    size: f64,
) -> Result<Font, PreviewError> {
    let sz = font_size(size);
    for name in FONT_COND {
        if let Some(p) = font_file(&paths.font_dirs, name) {
            let bytes = read_font_bytes(&p, cache)?;
            let base = match Font::load(&bytes, sz) {
                Ok(f) => f,
                Err(_) => continue,
            };
            if name == "bahnschrift.ttf" {
                if let Ok(f) = Font::load_variation(&bytes, sz, "Bold Condensed") {
                    return Ok(f);
                }
            }
            return Ok(base);
        }
    }
    load_ui_font(paths, cache, size, true)
}

/// Font cho `render_text` cua VGA (co them DejaVuSans.ttf so voi `_font`).
pub(crate) fn load_vga_text_font(
    paths: &PreviewPaths,
    cache: &mut FontBytes,
    size: f64,
) -> Result<Font, PreviewError> {
    load_text_font(paths, cache, size)
}

/// Lay bitmap mask theo dung `ImageDraw.text` (anchor/start nhu Pillow).
pub(crate) fn draw_text_plain(
    image: &mut Image,
    font: &Font,
    x: f64,
    y: f64,
    text: &str,
    fill: Fill,
    anchor: Option<&str>,
) -> Result<(), PreviewError> {
    let mode = image.mode();
    let (w, h) = image.size();
    let ch = image.channels();
    let mut data = image.clone().into_data();
    font.draw_text(
        &mut data,
        w as usize,
        h as usize,
        ch,
        x,
        y,
        text,
        fill,
        anchor,
    )
    .map_err(|e| PreviewError::Invalid(e.to_string()))?;
    *image =
        Image::from_raw(mode, w, h, data).map_err(|e| PreviewError::Invalid(e.to_string()))?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_text_stroke_plain(
    image: &mut Image,
    font: &Font,
    x: f64,
    y: f64,
    text: &str,
    fill: Fill,
    anchor: Option<&str>,
    stroke_width: f64,
    stroke_fill: Option<Fill>,
) -> Result<(), PreviewError> {
    let mode = image.mode();
    let (w, h) = image.size();
    let ch = image.channels();
    let mut data = image.clone().into_data();
    font.draw_text_stroke(
        &mut data,
        w as usize,
        h as usize,
        ch,
        x,
        y,
        text,
        fill,
        anchor,
        stroke_width,
        stroke_fill,
    )
    .map_err(|e| PreviewError::Invalid(e.to_string()))?;
    *image =
        Image::from_raw(mode, w, h, data).map_err(|e| PreviewError::Invalid(e.to_string()))?;
    Ok(())
}

/// `font.getbbox(text, anchor)` tra (x0, y0, x1, y1).
pub(crate) fn text_bbox(
    font: &Font,
    text: &str,
    anchor: Option<&str>,
) -> Result<(i32, i32, i32, i32), PreviewError> {
    font.getbbox(text, anchor)
        .map_err(|e| PreviewError::Invalid(e.to_string()))
}

/// Do rong chuoi (26.6 / 64.0 nhu Pillow).
pub(crate) fn text_length(font: &Font, text: &str) -> Result<f64, PreviewError> {
    font.getlength(text)
        .map_err(|e| PreviewError::Invalid(e.to_string()))
}

/// `ImageDraw.multiline_textbbox` voi anchor None ("la"), align cho truoc.
pub(crate) fn multiline_textbbox(
    font: &Font,
    text: &str,
    align: &str,
    spacing: f64,
) -> Result<(f64, f64, f64, f64), PreviewError> {
    let lines: Vec<&str> = text.split('\n').collect();
    let line_spacing = text_bbox(font, "A", None)?.3 as f64 + spacing;
    let mut widths: Vec<f64> = Vec::with_capacity(lines.len());
    let mut max_width = 0.0_f64;
    for line in &lines {
        let w = text_length(font, line)?;
        widths.push(w);
        if w > max_width {
            max_width = w;
        }
    }
    let mut top = 0.0_f64;
    let mut out: Option<(f64, f64, f64, f64)> = None;
    for (i, line) in lines.iter().enumerate() {
        let diff = max_width - widths[i];
        let mut left = 0.0_f64;
        match align {
            "left" => {}
            "center" => left += diff / 2.0,
            "right" => left += diff,
            _ => {
                return Err(PreviewError::Invalid(
                    "align phai la left, center hoac right".into(),
                ))
            }
        }
        let bb = text_bbox(font, line, Some("la"))?;
        let line_bb = (
            left + bb.0 as f64,
            top + bb.1 as f64,
            left + bb.2 as f64,
            top + bb.3 as f64,
        );
        out = Some(match out {
            None => line_bb,
            Some(o) => (
                o.0.min(line_bb.0),
                o.1.min(line_bb.1),
                o.2.max(line_bb.2),
                o.3.max(line_bb.3),
            ),
        });
        top += line_spacing;
    }
    Ok(out.unwrap_or((0.0, 0.0, 0.0, 0.0)))
}

/// `ImageDraw.multiline_text` voi anchor "la", align cho truoc.
#[allow(clippy::too_many_arguments)]
pub(crate) fn multiline_text_draw(
    image: &mut Image,
    font: &Font,
    text: &str,
    x: f64,
    y: f64,
    align: &str,
    spacing: f64,
    fill: Fill,
) -> Result<(), PreviewError> {
    let lines: Vec<&str> = text.split('\n').collect();
    let line_spacing = text_bbox(font, "A", None)?.3 as f64 + spacing;
    let mut widths: Vec<f64> = Vec::with_capacity(lines.len());
    let mut max_width = 0.0_f64;
    for line in &lines {
        let w = text_length(font, line)?;
        widths.push(w);
        if w > max_width {
            max_width = w;
        }
    }
    let mut top = y;
    for (i, line) in lines.iter().enumerate() {
        let diff = max_width - widths[i];
        let mut left = x;
        match align {
            "left" => {}
            "center" => left += diff / 2.0,
            "right" => left += diff,
            _ => {
                return Err(PreviewError::Invalid(
                    "align phai la left, center hoac right".into(),
                ))
            }
        }
        draw_text_plain(image, font, left, top, line, fill, Some("la"))?;
        top += line_spacing;
    }
    Ok(())
}

