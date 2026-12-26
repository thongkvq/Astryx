//! `vga_demo.py` + `aorus_gpu.render_text`: man LCD VGA 320x170, mat na
//! Faith, chu cau vong va chon font theo thu tu cua ban Python.

use crate::pil::resample::Resample;
use crate::pil::{Color, Image, Mode};
use crate::text::Fill;

use super::fonts::{
    draw_text_plain, load_cond_font, load_ui_font, load_vga_text_font, multiline_text_draw,
    multiline_textbbox, text_bbox,
};
use super::imageops::{autocontrast_cutoffs, decode_file_plain};
use super::render::Previews;
use super::{pil_err, PreviewError, PreviewPaths};

pub const LW: u32 = 320;
pub const LH: u32 = 170;

pub const DEFAULT_STYLE: &str = "Trắng – logo đen";

/// `(nen, mau net tren, mau net duoi)` giong FAITH_STYLES.
pub fn style_colors(style: Option<&str>) -> ([u8; 3], [u8; 3], [u8; 3]) {
    match style.unwrap_or(DEFAULT_STYLE) {
        "ICE – xanh băng" => ([226, 240, 252], [64, 196, 214], [84, 72, 206]),
        "Tối – logo trắng" => ([14, 16, 20], [236, 240, 246], [170, 186, 204]),
        _ => ([255, 255, 255], [20, 22, 26], [20, 22, 26]),
    }
}

pub const STAT: [(&str, Option<&str>); 8] = [
    ("TEMP", Some("temp")),
    ("CLOCK", Some("clk")),
    ("USAGE", Some("use")),
    ("FAN", Some("fan")),
    ("VRAM CLK", Some("mclk")),
    ("VRAM", Some("mu")),
    ("FPS", None),
    ("TGP", Some("pw")),
];

pub const LCD_MODES: [&str; 8] = [
    "Faith 1 (thông số)",
    "Faith 2 (thông số)",
    "Faith 3 (thông số)",
    "Ảnh tĩnh",
    "Chữ (text)",
    "GIF",
    "Chibi clock",
    "Carousel",
];

pub fn status_search(n: i32) -> Option<(i32, i32, i32, i32)> {
    match n {
        1 => Some((470, 60, 896, 420)),
        2 => Some((450, 60, 896, 420)),
        3 => Some((200, 235, 700, 476)),
        _ => None,
    }
}

/// `vga_demo.paint(mask, style)`: to mat na Faith (L, 255 = net).
pub fn paint(mask: &Image, style: Option<&str>) -> Result<Image, PreviewError> {
    let (bg, c1, c2) = style_colors(style);
    let (w, h) = mask.size();
    let mut grad = Image::new(Mode::Rgb, 1, h as i32, Color::rgb(0, 0, 0)).map_err(pil_err)?;
    {
        let mut data = grad.clone().into_data();
        for y in 0..h as usize {
            let k = y as f64 / ((h as i64 - 1).max(1) as f64);
            for i in 0..3 {
                let v = (c1[i] as f64 + (c2[i] as f64 - c1[i] as f64) * k) as i64;
                data[y * 3 + i] = v.clamp(0, 255) as u8;
            }
        }
        grad = Image::from_raw(Mode::Rgb, 1, h, data).map_err(pil_err)?;
    }
    let grad_resized = grad.resize(w, h, Resample::Bicubic).map_err(pil_err)?;
    let mut out = Image::new(
        Mode::Rgb,
        w as i32,
        h as i32,
        Color::rgb(bg[0], bg[1], bg[2]),
    )
    .map_err(pil_err)?;
    let dest = crate::pil::core::Box::xy(0, 0, w, h);
    out.paste(
        crate::pil::core::PasteSrc::Image(&grad_resized),
        dest,
        Some(mask),
    )
    .map_err(pil_err)?;
    Ok(out)
}

fn hsv_to_rgb(h: f64, s: f64, v: f64) -> (f64, f64, f64) {
    if s == 0.0 {
        return (v, v, v);
    }
    let h6 = h * 6.0;
    let mut i = h6 as i64;
    let f = h6 - i as f64;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    i %= 6;
    if i < 0 {
        i += 6;
    }
    match i {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    }
}

/// `vga_demo.rainbow_text(mask, phase)`.
pub fn rainbow_text(mask: &Image, phase: f64) -> Result<Image, PreviewError> {
    let mut grad = Image::new(Mode::Rgb, LW as i32, 1, Color::rgb(0, 0, 0)).map_err(pil_err)?;
    {
        let mut data = grad.clone().into_data();
        for x in 0..LW as usize {
            let h = ((x as f64 / LW as f64) + phase).rem_euclid(1.0);
            let (r, g, b) = hsv_to_rgb(h, 1.0, 1.0);
            data[x * 3] = (r * 255.0) as u8;
            data[x * 3 + 1] = (g * 255.0) as u8;
            data[x * 3 + 2] = (b * 255.0) as u8;
        }
        grad = Image::from_raw(Mode::Rgb, LW, 1, data).map_err(pil_err)?;
    }
    let grad_resized = grad.resize(LW, LH, Resample::Bicubic).map_err(pil_err)?;
    let mut out = Image::new(Mode::Rgb, LW as i32, LH as i32, Color::rgb(0, 0, 0))
        .map_err(pil_err)?;
    let dest = crate::pil::core::Box::xy(0, 0, LW, LH);
    out.paste(
        crate::pil::core::PasteSrc::Image(&grad_resized),
        dest,
        Some(mask),
    )
    .map_err(pil_err)?;
    Ok(out)
}

fn pixel0(img: &Image, x: usize, y: usize) -> u8 {
    let ch = img.channels();
    let off = (y * img.width() as usize + x) * ch;
    img.data().get(off).copied().unwrap_or(0)
}

/// `vga_demo._blocks(shape, rect)`: tim khoi "STATUS" (tren) va "000" (duoi).
pub fn blocks(
    shape: &Image,
    rect: (i32, i32, i32, i32),
) -> Result<(Option<(i64, i64, i64, i64)>, Option<(i64, i64, i64, i64)>), PreviewError> {
    let reg = shape
        .crop(rect.0, rect.1, rect.2, rect.3)
        .map_err(pil_err)?;
    let w = reg.width() as usize;
    let h = reg.height() as usize;
    let mut rows: Vec<bool> = Vec::with_capacity(h);
    for y in 0..h {
        let mut any = false;
        let mut x = 0;
        while x < w {
            if pixel0(&reg, x, y) > 100 {
                any = true;
                break;
            }
            x += 2;
        }
        rows.push(any);
    }
    let mut found: Vec<(usize, usize)> = Vec::new();
    let mut start: Option<usize> = None;
    for y in 0..=h {
        let r = if y < h { rows[y] } else { false };
        if r && start.is_none() {
            start = Some(y);
        } else if !r {
            if let Some(s) = start {
                if y - s > 6 {
                    found.push((s, y));
                }
                start = None;
            }
        }
    }
    if found.len() < 2 {
        return Ok((None, None));
    }
    found.sort_by_key(|b| b.1 - b.0);
    let tail_start = found.len() - 2;
    let mut last: Vec<(usize, usize)> = found[tail_start..].to_vec();
    last.sort();
    let mut out: Vec<(i64, i64, i64, i64)> = Vec::new();
    for (y0, y1) in last {
        let band = reg
            .crop(0, y0 as i32, w as i32, y1 as i32)
            .map_err(pil_err)?;
        let bb = band
            .getbbox()
            .ok_or_else(|| PreviewError::Invalid("khoi khong co diem".into()))?;
        out.push((
            rect.0 as i64 + bb.0 as i64,
            rect.1 as i64 + y0 as i64 + bb.1 as i64,
            rect.0 as i64 + bb.2 as i64,
            rect.1 as i64 + y0 as i64 + bb.3 as i64,
        ));
    }
    Ok((out.first().copied(), out.get(1).copied()))
}

/// `aorus_gpu.render_text(text, size, fg, bg)`.
pub fn render_lcd_text(
    previews: &mut Previews,
    paths: &PreviewPaths,
    text: &str,
    size: f64,
    fg: [u8; 3],
    bg: [u8; 3],
) -> Result<Image, PreviewError> {
    let mut im = Image::new(
        Mode::Rgb,
        LW as i32,
        LH as i32,
        Color::rgb(bg[0], bg[1], bg[2]),
    )
    .map_err(pil_err)?;
    let font = load_vga_text_font(paths, &mut previews.font_bytes, size)?;
    let bb = multiline_textbbox(&font, text, "center", 4.0)?;
    let x = (LW as f64 - (bb.2 - bb.0)) / 2.0 - bb.0;
    let y = (LH as f64 - (bb.3 - bb.1)) / 2.0 - bb.1;
    multiline_text_draw(
        &mut im,
        &font,
        text,
        x,
        y,
        "center",
        4.0,
        Fill::Rgb(fg),
    )?;
    Ok(im)
}

impl Previews {
    fn faith_style_arg(style: Option<&str>) -> Option<&str> {
        style
    }

    /// `vga_demo.mode_thumb(mode, style)`.
    pub fn vga_mode_thumb(
        &mut self,
        paths: &PreviewPaths,
        mode: i32,
        style: Option<&str>,
    ) -> Result<Image, PreviewError> {
        if (0..=2).contains(&mode) {
            let p = paths.vga_assets_dir().join(format!("faith{}.png", mode + 1));
            if let Ok(img) = decode_file_plain(&p) {
                let g = img.convert(Mode::L);
                let mut data = g.clone().into_data();
                for v in data.iter_mut() {
                    *v = 255 - *v;
                }
                if let Ok(full) = Image::from_raw(Mode::L, g.width(), g.height(), data) {
                    let painted = paint(&full, Self::faith_style_arg(style));
                    if let Ok(im) = painted {
                        return im.resize(LW, LH, Resample::Lanczos).map_err(pil_err);
                    }
                }
            }
        }
        let p = paths.vga_assets_dir().join(format!("mode_{mode}.png"));
        if p.exists() {
            let g = decode_file_plain(&p)?.convert(Mode::L);
            let small = g.resize(32, 17, Resample::Bicubic).map_err(pil_err)?;
            let sum: u64 = small.data().iter().map(|&v| v as u64).sum();
            let mean = sum as f64 / (32.0 * 17.0);
            let mut g = if mean < 110.0 {
                let inv = g
                    .point(&{
                        let mut t = [0u8; 256];
                        for (i, e) in t.iter_mut().enumerate() {
                            *e = if i < 28 { 255 } else { (255 - i) as u8 };
                        }
                        t
                    })
                    .map_err(pil_err)?;
                let ac = autocontrast_cutoffs(&inv, 1.0, 2.0)?;
                let mut lut = [0u8; 256];
                for (i, e) in lut.iter_mut().enumerate() {
                    let v = 255.0 * ((i as f64 / 255.0).powf(2.4));
                    *e = (v as i64).clamp(0, 255) as u8;
                }
                ac.point(&lut).map_err(pil_err)?
            } else {
                autocontrast_cutoffs(&g, 1.0, 2.0)?
            };
            let mut lut = [0u8; 256];
            for (i, e) in lut.iter_mut().enumerate() {
                let v = 20.0 + (i as f64) * 235.0 / 255.0;
                *e = (v as i64).clamp(0, 255) as u8;
            }
            g = g.point(&lut).map_err(pil_err)?;
            return Ok(g.convert(Mode::Rgb));
        }
        if !(0..LCD_MODES.len() as i32).contains(&mode) {
            return Err(PreviewError::Invalid("mode LCD VGA khong hop le".into()));
        }
        let mut im = Image::new(Mode::Rgb, LW as i32, LH as i32, Color::rgb(20, 22, 26))
            .map_err(pil_err)?;
        let font = load_ui_font(paths, &mut self.font_bytes, 22.0, true)?;
        draw_text_plain(
            &mut im,
            &font,
            (LW / 2) as f64,
            (LH / 2) as f64,
            LCD_MODES[mode as usize],
            Fill::Rgb([230, 230, 235]),
            Some("mm"),
        )?;
        Ok(im)
    }

    /// `vga_demo._fit_text(d, box, text, kind)`.
    pub(crate) fn vga_fit_text(
        &mut self,
        paths: &PreviewPaths,
        mask: &mut Image,
        bbox: (i64, i64, i64, i64),
        text: &str,
        kind: &str,
    ) -> Result<(), PreviewError> {
        let (x0, y0, x1, y1) = bbox;
        let h = y1 - y0;
        let mut size = (h as f64 * 1.32) as i64;
        if size < 6 {
            size = 6;
        }
        let mut font = load_cond_font(paths, &mut self.font_bytes, size as f64)?;
        for _ in 0..30 {
            let bb = text_bbox(&font, text, None)?;
            let bh = bb.3 as f64 - bb.1 as f64;
            let bw = bb.2 as f64 - bb.0 as f64;
            let max_w = (x1 - x0) as f64 * if kind == "label" { 1.6 } else { 1.25 };
            if bh <= h as f64 * 1.02 && bw <= max_w {
                break;
            }
            size = (size as f64 * 0.94) as i64;
            font = load_cond_font(paths, &mut self.font_bytes, size as f64)?;
        }
        let bb = text_bbox(&font, text, None)?;
        let cx = (x0 + x1) as f64 / 2.0 - (bb.0 as f64 + bb.2 as f64) / 2.0;
        let cy = (y0 + y1) as f64 / 2.0 - (bb.1 as f64 + bb.3 as f64) / 2.0;
        draw_text_plain(mask, &font, cx, cy, text, Fill::Gray(255), None)?;
        Ok(())
    }
}

