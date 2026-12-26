//! Nen JPEG 4:2:0 giong Pillow / libjpeg cho man LCD (5" main va TURZX).
//!
//! Dung crate `jpeg-encoder`:
//! - baseline (khong progressive), bang Huffman chuan (khong toi uu);
//! - bang luong tu Annex K chuan (giong libjpeg voi moi muc chat luong 1..100);
//! - ha mau 4:2:0 (Y 2x2, Cb/Cr 1x1) o moi muc chat luong (crate mac dinh
//!   4:4:4 khi quality >= 90 nen phai dat tay `SamplingFactor::F_2_2`).
//!
//! Crate ghi component ID 0,1,2; firmware STM32H7 cua man main chi nhan 1,2,3
//! nen `patch_jfif_component_ids` doi ID trong SOF0 va SOS (nhu `rog_lcd.py`).

use std::fmt;

use jpeg_encoder::{ColorType, Encoder, ImageBuffer, JpegColorType, SamplingFactor};

/// Loi khi ma hoa JPEG.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JpegError {
    /// Kich thuoc 0 / qua 65535, hoac do dai pixel khong khop.
    BadInput(String),
    /// Bo ma hoa bao loi.
    Encode(String),
}

impl fmt::Display for JpegError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JpegError::BadInput(s) | JpegError::Encode(s) => f.write_str(s),
        }
    }
}

impl std::error::Error for JpegError {}

fn check_size(width: u32, height: u32, len: usize, channels: usize) -> Result<(u16, u16), JpegError> {
    if width == 0 || height == 0 {
        return Err(JpegError::BadInput("anh rong".to_string()));
    }
    // libjpeg: kich thuoc toi da 65500; jpeg-encoder nhan u16.
    if width > 65500 || height > 65500 {
        return Err(JpegError::BadInput(format!(
            "kich thuoc qua lon: {width}x{height}"
        )));
    }
    let need = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(channels))
        .ok_or_else(|| JpegError::BadInput("kich thuoc tran".to_string()))?;
    if len != need {
        return Err(JpegError::BadInput(format!(
            "do dai pixel {len} khac {need}"
        )));
    }
    Ok((width as u16, height as u16))
}

fn make_encoder<'a>(out: &'a mut Vec<u8>, quality: u8, jpeg_color: JpegColorType) -> Encoder<&'a mut Vec<u8>> {
    let mut enc = Encoder::new(out, quality);
    // Moi muc chat luong deu 4:2:0 (tru grayscale chi 1 component).
    if jpeg_color != JpegColorType::Luma {
        enc.set_sampling_factor(SamplingFactor::F_2_2);
    }
    enc.set_progressive(false);
    enc.set_optimized_huffman_tables(false);
    enc
}

/// Anh YCbCr 4:2:0 dang mat phang: Y day du, Cb/Cr trung binh khoi 2x2 ghi o
/// diem chan (x, y chan) giong libjpeg `h2v2_downsample` (bias 2). Crate lay mau
/// thua moi 2 pixel nen chi o chan duoc doc.
struct Ycbcr420 {
    y: Vec<u8>,
    cb: Vec<u8>,
    cr: Vec<u8>,
    width: u16,
    height: u16,
}

impl ImageBuffer for Ycbcr420 {
    fn get_jpeg_color_type(&self) -> JpegColorType {
        JpegColorType::Ycbcr
    }

    fn width(&self) -> u16 {
        self.width
    }

    fn height(&self) -> u16 {
        self.height
    }

    fn fill_buffers(&self, y: u16, buffers: &mut [Vec<u8>; 4]) {
        let w = self.width as usize;
        let y = y as usize;
        let start = match y.checked_mul(w) {
            Some(s) => s,
            None => return,
        };
        let end = match start.checked_add(w) {
            Some(e) if e <= self.y.len() => e,
            _ => return,
        };
        buffers[0].extend_from_slice(&self.y[start..end]);
        if y % 2 == 0 {
            buffers[1].extend_from_slice(&self.cb[start..end]);
            buffers[2].extend_from_slice(&self.cr[start..end]);
        } else {
            // Hang le cua kenh mau khong bao gio duoc doc (buoc nhay 2); van phai
            // giu dung so dong trong bo dem 16 dong cua crate.
            let n = buffers[1].len() + w;
            buffers[1].resize(n, 0);
            buffers[2].resize(n, 0);
        }
    }
}

/// Doc mot diem RGB cua anh nguon; `rot=true` xoay 90 do thuan chieu (anh
/// ngang `src_w`x`src_h` -> doc `src_h`x`src_w`).
#[inline(always)]
fn src_px(
    rgb: &[u8],
    src_w: usize,
    src_h: usize,
    rot: bool,
    dx: usize,
    dy: usize,
) -> (u8, u8, u8) {
    let (sx, sy) = if rot {
        (dy, src_h - 1 - dx)
    } else {
        (dx, dy)
    };
    let o = (sy * src_w + sx) * 3;
    (rgb[o], rgb[o + 1], rgb[o + 2])
}

/// RGB -> YCbCr mot luot, ghi Y day du; Cb/Cr trung binh 4 diem mau cua khoi
/// 2x2 vao o chan (x, y chan). Gia tri tung diem dung dung `rgb_to_ycbcr` cua
/// crate nen dung pixel/byte JPEG giu nguyen nhu ban ghi 3 kenh.
fn ycbcr_planar(rgb: &[u8], src_w: usize, src_h: usize, rot: bool) -> Ycbcr420 {
    let (w, h) = if rot {
        (src_h, src_w)
    } else {
        (src_w, src_h)
    };
    let n = w * h;
    let mut yp = vec![0u8; n];
    let mut cb = vec![0u8; n];
    let mut cr = vec![0u8; n];
    // Bang tra theo kenh giu dung so hoc cua `jpeg_encoder::rgb_to_ycbcr`
    // (cung he so, cung +0x7FFF truoc khi dich) de byte JPEG khong doi.
    let mut ty_r = [0i32; 256];
    let mut ty_g = [0i32; 256];
    let mut ty_b = [0i32; 256];
    let mut tcb_r = [0i32; 256];
    let mut tcb_g = [0i32; 256];
    let mut tcb_b = [0i32; 256];
    let mut tcr_r = [0i32; 256];
    let mut tcr_g = [0i32; 256];
    let mut tcr_b = [0i32; 256];
    for i in 0..256i32 {
        ty_r[i as usize] = 19595 * i;
        ty_g[i as usize] = 38470 * i;
        ty_b[i as usize] = 7471 * i;
        tcb_r[i as usize] = -11059 * i;
        tcb_g[i as usize] = -21709 * i;
        tcb_b[i as usize] = 32768 * i;
        tcr_r[i as usize] = 32768 * i;
        tcr_g[i as usize] = -27439 * i;
        tcr_b[i as usize] = -5329 * i;
    }
    let conv = |r: u8, g: u8, b: u8| -> (u8, u8, u8) {
        let (ri, gi, bi) = (r as usize, g as usize, b as usize);
        let y = (ty_r[ri] + ty_g[gi] + ty_b[bi] + 0x7FFF) >> 16;
        let bb = (tcb_r[ri] + tcb_g[gi] + tcb_b[bi] + (128 << 16) + 0x7FFF) >> 16;
        let rr = (tcr_r[ri] + tcr_g[gi] + tcr_b[bi] + (128 << 16) + 0x7FFF) >> 16;
        (y as u8, bb as u8, rr as u8)
    };
    let mut y = 0usize;
    while y < h {
        let y1 = (y + 1).min(h - 1);
        let mut x = 0usize;
        while x < w {
            let x1 = (x + 1).min(w - 1);
            let i00 = y * w + x;
            let i10 = y * w + x1;
            let i01 = y1 * w + x;
            let i11 = y1 * w + x1;
            let (r, g, b) = src_px(rgb, src_w, src_h, rot, x, y);
            let (y00, b00, r00) = conv(r, g, b);
            let (r, g, b) = src_px(rgb, src_w, src_h, rot, x1, y);
            let (y10, b10, r10) = conv(r, g, b);
            let (r, g, b) = src_px(rgb, src_w, src_h, rot, x, y1);
            let (y01, b01, r01) = conv(r, g, b);
            let (r, g, b) = src_px(rgb, src_w, src_h, rot, x1, y1);
            let (y11, b11, r11) = conv(r, g, b);
            yp[i00] = y00;
            yp[i10] = y10;
            yp[i01] = y01;
            yp[i11] = y11;
            let sb = b00 as u32 + b10 as u32 + b01 as u32 + b11 as u32;
            let sr = r00 as u32 + r10 as u32 + r01 as u32 + r11 as u32;
            cb[i00] = ((sb + 2) >> 2) as u8;
            cr[i00] = ((sr + 2) >> 2) as u8;
            x += 2;
        }
        y += 2;
    }
    Ycbcr420 {
        y: yp,
        cb,
        cr,
        width: w as u16,
        height: h as u16,
    }
}

/// Ma hoa anh RGB (`rgb.len() == w*h*3`) thanh JPEG baseline 4:2:0, chat luong 1..100.
/// Tra ve byte JPEG da doi component ID thanh 1,2,3.
pub fn encode(rgb: &[u8], width: u32, height: u32, quality: u8) -> Result<Vec<u8>, JpegError> {
    let (w, h) = check_size(width, height, rgb.len(), 3)?;
    let quality = quality.clamp(1, 100);
    let buf = ycbcr_planar(rgb, w as usize, h as usize, false);
    encode_ycbcr(buf, quality)
}

/// Ma hoa anh RGB ngang `width`x`height` nhung xoay 90 do thuan chieu ngay
/// trong luot RGB -> YCbCr (ra JPEG doc `height`x`width`), khong tao anh RGB
/// trung gian. Cung byte voi `encode` tren anh da xoay.
pub fn encode_rotated90_rgb(
    rgb: &[u8],
    width: u32,
    height: u32,
    quality: u8,
) -> Result<Vec<u8>, JpegError> {
    let (w, h) = check_size(width, height, rgb.len(), 3)?;
    let quality = quality.clamp(1, 100);
    let buf = ycbcr_planar(rgb, w as usize, h as usize, true);
    encode_ycbcr(buf, quality)
}

fn encode_ycbcr(buf: Ycbcr420, quality: u8) -> Result<Vec<u8>, JpegError> {
    let mut out: Vec<u8> = Vec::new();
    {
        let enc = make_encoder(&mut out, quality, JpegColorType::Ycbcr);
        enc.encode_image(buf)
            .map_err(|e| JpegError::Encode(format!("loi ma hoa JPEG: {e}")))?;
    }
    patch_jfif_component_ids(&mut out);
    Ok(out)
}

/// Ma hoa anh xam (`gray.len() == w*h`) thanh JPEG baseline 1 component.
pub fn encode_luma(gray: &[u8], width: u32, height: u32, quality: u8) -> Result<Vec<u8>, JpegError> {
    let (w, h) = check_size(width, height, gray.len(), 1)?;
    let quality = quality.clamp(1, 100);
    let mut out: Vec<u8> = Vec::new();
    {
        let enc = make_encoder(&mut out, quality, JpegColorType::Luma);
        enc.encode(gray, w, h, ColorType::Luma)
            .map_err(|e| JpegError::Encode(format!("loi ma hoa JPEG: {e}")))?;
    }
    patch_jfif_component_ids(&mut out);
    Ok(out)
}

/// Doi component ID trong SOF0 va SOS: 0,1,2 -> 1,2,3 (giong `rog_lcd.py`).
///
/// Giai ma phan cung STM32H7 can ID 1,2,3. Ham chiu duoc du lieu hong/ngan:
/// khong panic, gap marker sai thi dung nhu ban Python.
pub fn patch_jfif_component_ids(jpeg: &mut [u8]) {
    let n = jpeg.len();
    let mut i: usize = 0;
    while i + 1 < n {
        if jpeg[i] != 0xFF {
            i += 1;
            continue;
        }
        while i + 1 < n && jpeg[i + 1] == 0xFF {
            i += 1;
        }
        if i + 1 >= n {
            break;
        }
        let m = jpeg[i + 1];
        if m == 0x00 || m == 0x01 || m == 0xD8 || m == 0xD9 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        if i + 3 >= n {
            break;
        }
        let seg = ((jpeg[i + 2] as usize) << 8) | jpeg[i + 3] as usize;
        if m == 0xC0 && i + 9 < n {
            let count = jpeg[i + 9] as usize;
            for c in 0..count {
                let off = i + 10 + c * 3;
                if off < n && jpeg[off] == c as u8 {
                    jpeg[off] = c as u8 + 1;
                }
            }
        } else if m == 0xDA && i + 4 < n {
            let count = jpeg[i + 4] as usize;
            for c in 0..count {
                let off = i + 5 + c * 2;
                if off < n && jpeg[off] == c as u8 {
                    jpeg[off] = c as u8 + 1;
                }
            }
            break;
        }
        i += 2 + seg;
    }
}
