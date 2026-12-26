//! Ve chu cho bo ve TURZX (tren bo `text::Font` + `pil::Image`).

use std::path::Path;
use std::sync::Arc;

use super::rect::make_prism_image;
use super::util::*;
use crate::pil::core::{Box as PBox, PasteSrc};
use crate::pil::filter::gaussian_blur;
use crate::pil::{Color, Image, Mode};
use crate::text::{self, Font};

#[derive(Clone, Copy)]
pub enum TextFill {
    Gray(u8),
    Rgba([u8; 4]),
}

impl TextFill {
    fn color(self) -> Color {
        match self {
            TextFill::Gray(g) => Color::gray(g),
            TextFill::Rgba(c) => Color::rgba(c[0], c[1], c[2], c[3]),
        }
    }
}

/// `draw.text((x,y), text, font=font, fill=fill, anchor=anchor)`.
pub fn draw_text_into(
    layer: &mut Image,
    x: f64,
    y: f64,
    text_str: &str,
    font: &Font,
    fill: TextFill,
    anchor: Option<&str>,
) -> Res<()> {
    if !x.is_finite() || !y.is_finite() {
        return Err(err("toa do chu khong hop le"));
    }
    let tx = x.trunc();
    let ty = y.trunc();
    if tx.abs() > 4_000_000.0 || ty.abs() > 4_000_000.0 {
        return Err(err("toa do chu qua lon"));
    }
    let start = (x - tx, y - ty);
    let mask = font
        .getmask(text_str, anchor, Some(start))
        .map_err(|_| err("text"))?;
    if mask.width == 0 || mask.height == 0 {
        return Ok(());
    }
    let cx = tx as i64 + mask.x as i64;
    let cy = ty as i64 + mask.y as i64;
    let right = cx + mask.width as i64;
    let bottom = cy + mask.height as i64;
    if cx < i32::MIN as i64
        || cy < i32::MIN as i64
        || right > i32::MAX as i64
        || bottom > i32::MAX as i64
    {
        return Err(err("toa do chu qua lon"));
    }
    let mask_img = Image::from_raw(
        Mode::L,
        mask.width as u32,
        mask.height as u32,
        mask.pixels,
    )?;
    let pbox = PBox {
        left: cx as i32,
        top: cy as i32,
        right: right as i32,
        bottom: bottom as i32,
    };
    layer.paste(PasteSrc::Color(fill.color()), pbox, Some(&mask_img))
}

struct FitResult {
    font: Arc<Font>,
    size: i32,
    lines: Vec<String>,
    lh: i32,
}

/// `_fit_font` cua turzx_screen.
fn fit_font_local(
    font_dir: &Path,
    name: &str,
    size: i32,
    text_str: &str,
    max_w: f64,
    max_h: f64,
    min_size: i32,
    ls: f64,
) -> Res<FitResult> {
    let mut size = size.max(min_size);
    let lines: Vec<String> = text_str.split('\n').map(|s| s.to_string()).collect();
    loop {
        let font = text::get_font(Some(name), size, font_dir).map_err(|_| err("font"))?;
        let w = lines
            .iter()
            .map(|l| text::measure_line(&font, l, ls))
            .fold(0.0f64, f64::max);
        let lh = text::line_height(&font);
        let gap = (((size as f64) * 0.18) as i32).max(1);
        let total_h = lh as i64 * lines.len() as i64
            + (lines.len() as i64 - 1).max(0) * gap as i64;
        if (max_w <= 0.0 || w <= max_w) && (max_h <= 0.0 || total_h as f64 <= max_h) {
            return Ok(FitResult {
                font,
                size,
                lines,
                lh,
            });
        }
        if size <= min_size {
            return Ok(FitResult {
                font,
                size,
                lines,
                lh,
            });
        }
        let next = ((size as f64) * 0.92) as i32;
        size = if next < size {
            next.max(min_size)
        } else {
            (size - 1).max(min_size)
        };
    }
}

/// `_draw_text_block` cua turzx_screen.
#[allow(clippy::too_many_arguments)]
pub fn draw_text_block(
    layer: &mut Image,
    bbox: (i32, i32, i32, i32),
    text_str: &str,
    font_dir: &Path,
    font_name: &str,
    size: i32,
    fill: TextFill,
    align: &str,
    valign: &str,
    fit: bool,
    min_size: i32,
    letter_spacing: f64,
) -> Res<()> {
    let (x, y, w, h) = bbox;
    if text_str.is_empty() || w <= 0 || h <= 0 {
        return Ok(());
    }
    let ls = letter_spacing;
    let (font, fsize, lines, lh);
    if fit {
        let r = fit_font_local(font_dir, font_name, size, text_str, w as f64, h as f64, min_size, ls)?;
        font = r.font;
        fsize = r.size;
        lines = r.lines;
        lh = r.lh;
    } else {
        fsize = size.max(min_size);
        font = text::get_font(Some(font_name), fsize, font_dir).map_err(|_| err("font"))?;
        lines = text_str.split('\n').map(|s| s.to_string()).collect();
        lh = text::line_height(&font);
    }
    let gap = (((fsize as f64) * 0.18) as i32).max(1);
    let total_h = lh as i64 * lines.len() as i64
        + (lines.len() as i64 - 1).max(0) * gap as i64;
    let mut cy: f64 = if valign == "top" {
        y as f64
    } else if valign == "bottom" {
        let extra = (((fsize as f64) * 0.16) as i32).max(2) as i64;
        (y as i64 + h as i64 - total_h - extra) as f64
    } else {
        y as f64 + (h as f64 - total_h as f64) / 2.0
    };
    if ls == 0.0 {
        let (ax, anchor_h) = if align == "center" {
            (x as f64 + w as f64 / 2.0, "m")
        } else if align == "right" {
            (x as f64 + w as f64, "r")
        } else {
            (x as f64, "l")
        };
        let anchor = format!("{}t", anchor_h);
        for line in &lines {
            draw_text_into(layer, ax, cy, line, &font, fill, Some(&anchor))?;
            cy += (lh + gap) as f64;
        }
        return Ok(());
    }
    // Co gian chu: ve tung ky tu NFC
    for line in &lines {
        let s: &str = line;
        let lw = text::measure_line(&font, s, ls);
        let mut cx = if align == "center" {
            x as f64 + (w as f64 - lw) / 2.0
        } else if align == "right" {
            x as f64 + w as f64 - lw
        } else {
            x as f64
        };
        let base = cy + font.getmetrics().0 as f64;
        for ch in s.chars() {
            let cs = ch.to_string();
            draw_text_into(layer, cx, base, &cs, &font, fill, Some("ls"))?;
            let adv = font.getlength(&cs).map_err(|_| err("text"))?;
            cx += adv + ls;
        }
        cy += (lh + gap) as f64;
    }
    Ok(())
}

/// `_draw_text_styled` cua turzx_screen.
#[allow(clippy::too_many_arguments)]
pub fn draw_text_styled(
    layer: &mut Image,
    bbox: (i32, i32, i32, i32),
    text_str: &str,
    font_dir: &Path,
    font_name: &str,
    size: i32,
    color: [u8; 4],
    align: &str,
    valign: &str,
    fit: bool,
    min_size: i32,
    letter_spacing: f64,
    glow: f64,
    glow_color: Option<[u8; 4]>,
    prism: bool,
) -> Res<()> {
    if text_str.is_empty() {
        return Ok(());
    }
    let gl = if glow > 0.0 { glow } else { 0.0 };
    if gl <= 0.0 && !prism {
        return draw_text_block(
            layer,
            bbox,
            text_str,
            font_dir,
            font_name,
            size,
            TextFill::Rgba(color),
            align,
            valign,
            fit,
            min_size,
            letter_spacing,
        );
    }
    let w = layer.width() as i32;
    let h = layer.height() as i32;
    if prism {
        let mut mask = Image::new(Mode::L, w, h, Color::gray(0))?;
        draw_text_block(
            &mut mask,
            bbox,
            text_str,
            font_dir,
            font_name,
            size,
            TextFill::Gray(255),
            align,
            valign,
            fit,
            min_size,
            letter_spacing,
        )?;
        let mut fg = Image::new(Mode::Rgba, w, h, Color::rgba(0, 0, 0, 0))?;
        let (bx, by, bw, bh) = bbox;
        let pgrad = make_prism_image(bw.max(1), bh.max(1), "horizontal", 255)?;
        fg.paste(
            PasteSrc::Image(&pgrad),
            PBox::xy(bx.max(0), by.max(0), pgrad.width(), pgrad.height()),
            None,
        )?;
        fg.putalpha(&mask)?;
        if gl > 0.0 {
            let rad = (gl * 0.8).max(1.0);
            let glayer = gaussian_blur(&fg, rad, rad)?;
            layer.alpha_composite(&glayer, (0, 0))?;
        }
        layer.alpha_composite(&fg, (0, 0))?;
        return Ok(());
    }
    let gc = glow_color.unwrap_or(color);
    let gcol = [gc[0], gc[1], gc[2], gc[3].min(220)];
    let mut glayer = Image::new(Mode::Rgba, w, h, Color::rgba(0, 0, 0, 0))?;
    draw_text_block(
        &mut glayer,
        bbox,
        text_str,
        font_dir,
        font_name,
        size,
        TextFill::Rgba(gcol),
        align,
        valign,
        fit,
        min_size,
        letter_spacing,
    )?;
    let rad = (gl * 0.8).max(1.0);
    glayer = gaussian_blur(&glayer, rad, rad)?;
    layer.alpha_composite(&glayer, (0, 0))?;
    draw_text_block(
        layer,
        bbox,
        text_str,
        font_dir,
        font_name,
        size,
        TextFill::Rgba(color),
        align,
        valign,
        fit,
        min_size,
        letter_spacing,
    )?;
    Ok(())
}
