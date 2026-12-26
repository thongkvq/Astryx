//! Ghep cac khung APNG va WebP theo cach Pillow nap anh dong cho TURZX.

use std::io::Cursor;

use image_webp::WebPDecoder;
use png::{BitDepth, BlendOp, ColorType, DisposeOp};

use super::{check_pixels, Error, GifFrame, Image, Mode, Result, MAX_ANIMATION_BYTES};

#[derive(Clone, Copy, Default)]
struct Rect {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

impl Rect {
    fn fits(self, width: usize, height: usize) -> bool {
        self.w != 0
            && self.h != 0
            && self.x.checked_add(self.w).is_some_and(|end| end <= width)
            && self.y.checked_add(self.h).is_some_and(|end| end <= height)
    }

    fn rows(self, stride: usize, channels: usize) -> impl Iterator<Item = std::ops::Range<usize>> {
        (self.y..self.y + self.h).map(move |y| {
            let start = (y * stride + self.x) * channels;
            start..start + self.w * channels
        })
    }
}

pub(crate) fn is_apng(data: &[u8]) -> bool {
    let Some(mut chunks) = data.strip_prefix(b"\x89PNG\r\n\x1a\n") else {
        return false;
    };
    while let Some(header) = chunks.get(..8) {
        match &header[4..8] {
            b"acTL" => return true,
            b"IDAT" | b"IEND" => break,
            _ => {}
        }
        let length = u32::from_be_bytes(header[..4].try_into().unwrap()) as usize;
        let Some(rest) = length.checked_add(12).and_then(|end| chunks.get(end..)) else {
            break;
        };
        chunks = rest;
    }
    false
}

pub(crate) fn is_animated_webp(data: &[u8]) -> bool {
    data.len() >= 30 && &data[..4] == b"RIFF" && &data[8..16] == b"WEBPVP8X" && data[20] & 0x02 != 0
}

fn apng_delay_ms(control: png::FrameControl) -> u32 {
    let den = if control.delay_den == 0 {
        100
    } else {
        control.delay_den
    };
    // 0 dung mac dinh 100 ms; so duong duoi 1 ms van dung san 20 ms.
    let duration = f64::from(control.delay_num) / f64::from(den) * 1000.0;
    if duration > 0.0 {
        (duration as u32).max(1)
    } else {
        0
    }
}

struct PngPixels {
    color: ColorType,
    depth: BitDepth,
    palette: [[u8; 4]; 256],
    transparent_gray: Option<u16>,
    transparent_rgb: Option<[u8; 3]>,
}

impl PngPixels {
    fn new(info: &png::Info<'_>, depth: BitDepth) -> Self {
        let mut palette = std::array::from_fn(|i| [i as u8, i as u8, i as u8, 255]);
        if let Some(colors) = &info.palette {
            for (pixel, rgb) in palette.iter_mut().zip(colors.chunks_exact(3)) {
                pixel[..3].copy_from_slice(rgb);
            }
        }
        let trns = info.trns.as_deref().unwrap_or_default();
        if info.color_type == ColorType::Indexed {
            for (pixel, &alpha) in palette.iter_mut().zip(trns) {
                pixel[3] = alpha;
            }
        }
        let transparent_gray = match (info.color_type, trns) {
            (ColorType::Grayscale, [gray]) => Some(u16::from(*gray)),
            (ColorType::Grayscale, [high, low, ..]) => Some(u16::from_be_bytes([*high, *low])),
            _ => None,
        };
        let transparent_rgb = match (info.color_type, info.bit_depth, trns) {
            (ColorType::Rgb, BitDepth::Sixteen, [0, r, 0, g, 0, b, ..])
            | (ColorType::Rgb, BitDepth::Eight, [r, g, b]) => Some([*r, *g, *b]),
            _ => None,
        };
        Self {
            color: info.color_type,
            depth,
            palette,
            transparent_gray,
            transparent_rgb,
        }
    }

    fn channels(&self) -> usize {
        if self.depth == BitDepth::Sixteen {
            2
        } else {
            self.color.samples()
        }
    }

    fn copy_row(&self, input: &[u8], output: &mut [u8]) {
        let bits = self.depth as usize;
        if bits >= 8 {
            output.copy_from_slice(&input[..output.len()]);
        } else {
            let mask = (1 << bits) - 1;
            for (x, sample) in output.iter_mut().enumerate() {
                let bit = x * bits;
                *sample = (input[bit / 8] >> (8 - bits - bit % 8)) & mask;
            }
        }
    }

    fn blend_row(&self, src: &[u8], dst: &mut [u8]) {
        let channels = self.channels();
        for (src, dst) in src
            .chunks_exact(channels)
            .zip(dst.chunks_exact_mut(channels))
        {
            let alpha = match self.color {
                ColorType::Rgba | ColorType::GrayscaleAlpha => src[channels - 1],
                ColorType::Indexed => self.palette[usize::from(src[0])][3],
                ColorType::Rgb if self.transparent_rgb.as_ref().is_some_and(|key| key == src) => 0,
                _ => 255,
            };
            // OP_OVER cua Pillow dung paste voi mat na alpha, ca tren kenh A.
            let alpha = u32::from(alpha);
            for (&src, dst) in src.iter().zip(dst) {
                *dst =
                    ((u32::from(src) * alpha + u32::from(*dst) * (255 - alpha) + 127) / 255) as u8;
            }
        }
    }

    fn to_rgba(&self, pixel: &[u8]) -> [u8; 4] {
        match self.color {
            ColorType::Indexed => self.palette[usize::from(pixel[0])],
            ColorType::Grayscale => {
                let gray = match self.depth {
                    BitDepth::Sixteen => u16::from_be_bytes([pixel[0], pixel[1]]),
                    BitDepth::Eight => u16::from(pixel[0]),
                    depth => u16::from(pixel[0]) * (255 / ((1 << depth as u8) - 1)),
                };
                let value = gray.min(255) as u8;
                let alpha = if self.transparent_gray == Some(gray) {
                    0
                } else {
                    255
                };
                [value, value, value, alpha]
            }
            ColorType::GrayscaleAlpha => [pixel[0], pixel[0], pixel[0], pixel[1]],
            ColorType::Rgb => {
                let alpha = if self
                    .transparent_rgb
                    .as_ref()
                    .is_some_and(|key| key == pixel)
                {
                    0
                } else {
                    255
                };
                [pixel[0], pixel[1], pixel[2], alpha]
            }
            ColorType::Rgba => pixel.try_into().unwrap(),
        }
    }
}

pub(crate) fn decode_apng_limited(data: &[u8], max_frames: usize) -> Result<Vec<GifFrame>> {
    let decode_error = |_| Error::Decode("khung APNG không hợp lệ");
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    let header = decoder.read_header_info().map_err(decode_error)?;
    let (width, height) = header.size();
    check_pixels(width, height)?;
    if header.color_type != ColorType::Grayscale {
        decoder.set_transformations(png::Transformations::STRIP_16);
    }
    let mut reader = decoder.read_info().map_err(decode_error)?;
    let info = reader.info();
    let animation = info
        .animation_control
        .ok_or(Error::Decode("PNG không có khung động"))?;
    let first_control = info.frame_control;
    let pixels = PngPixels::new(info, reader.output_color_type().1);
    let channels = pixels.channels();
    let (w, h) = (width as usize, height as usize);
    let interlaced = info.interlaced;
    let output_stride = reader.output_line_size(width).ok_or(Error::Size)?;
    let limit = max_frames
        .min(MAX_ANIMATION_BYTES / (w * h * 4))
        // Pillow tinh ca anh IDAT mac dinh neu no nam ngoai animation.
        .min((animation.num_frames as usize).saturating_add(usize::from(first_control.is_none())));

    let mut frames = Vec::new();
    let result = (|| {
        let mut decoded = vec![0; reader.output_buffer_size().ok_or(Error::Size)?];
        let mut canvas = vec![0; w * h * channels];
        let mut scratch_row = Vec::new();
        for i in 0..limit {
            let control = if i == 0 {
                first_control
            } else {
                Some(*reader.next_frame_info().map_err(decode_error)?)
            };
            if interlaced && (pixels.depth as u8) < 8 {
                // Decoder ghep cac pass nho hon 1 byte bang OR.
                decoded.fill(0);
            }
            let output = reader.next_frame(&mut decoded).map_err(decode_error)?;
            let rect = Rect {
                x: control.map_or(0, |c| c.x_offset as usize),
                y: control.map_or(0, |c| c.y_offset as usize),
                w: output.width as usize,
                h: output.height as usize,
            };
            if !rect.fits(w, h) {
                return Err(Error::Decode("khung APNG sai kích thước"));
            }
            let dispose = control.map_or(DisposeOp::None, |c| c.dispose_op);
            let blend = i != 0 && control.is_some_and(|c| c.blend_op == BlendOp::Over);
            // Pillow khong co mat na RGBA cho che do I;16.
            if blend && pixels.depth == BitDepth::Sixteen {
                return Err(Error::Decode("không thể ghép khung APNG xám 16 bit"));
            }
            let restore = (dispose == DisposeOp::Previous).then(|| canvas.clone());
            let stride = if interlaced {
                output_stride
            } else {
                output.line_size
            };
            scratch_row.resize(rect.w * channels, 0);
            for (source, dest) in decoded.chunks_exact(stride).zip(rect.rows(w, channels)) {
                if blend {
                    pixels.copy_row(source, &mut scratch_row);
                    pixels.blend_row(&scratch_row, &mut canvas[dest]);
                } else {
                    pixels.copy_row(source, &mut canvas[dest]);
                }
            }
            let mut rgba = Vec::with_capacity(w * h * 4);
            rgba.extend(
                canvas
                    .chunks_exact(channels)
                    .flat_map(|pixel| pixels.to_rgba(pixel)),
            );
            frames.push(GifFrame {
                image: Image::from_raw(Mode::Rgba, width, height, rgba)?,
                duration_ms: control.map_or(0, apng_delay_ms),
            });
            if let Some(previous) = restore {
                canvas = previous;
            } else if dispose == DisposeOp::Background {
                for row in rect.rows(w, channels) {
                    canvas[row].fill(0);
                }
            }
        }
        Ok(())
    })();
    if frames.is_empty() {
        result?;
        return Err(Error::Decode("APNG không có khung"));
    }
    Ok(frames)
}

fn le24(bytes: &[u8]) -> usize {
    usize::from(bytes[0]) | (usize::from(bytes[1]) << 8) | (usize::from(bytes[2]) << 16)
}

fn webp_chunks(mut data: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let header = data.get(..8)?;
        let size = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        let end = size.checked_add(8)?;
        let payload = data.get(8..end)?;
        data = data.get(end.checked_add(size & 1)?..)?;
        Some((&header[..4], payload))
    })
}

fn decode_webp_frame(payload: &[u8], rect: Rect) -> Result<(Vec<u8>, usize)> {
    // Boc cac chunk anh cua ANMF vao RIFF tinh de decoder doc dung khung con.
    let has_alpha_chunk = webp_chunks(payload).any(|(tag, _)| tag == b"ALPH");
    let size = 4 + payload.len() + if has_alpha_chunk { 18 } else { 0 };
    let mut riff = Vec::with_capacity(size + 8);
    riff.extend_from_slice(b"RIFF");
    riff.extend_from_slice(&(size as u32).to_le_bytes());
    riff.extend_from_slice(b"WEBP");
    if has_alpha_chunk {
        riff.extend_from_slice(b"VP8X\x0a\0\0\0\x10\0\0\0");
        riff.extend_from_slice(&((rect.w - 1) as u32).to_le_bytes()[..3]);
        riff.extend_from_slice(&((rect.h - 1) as u32).to_le_bytes()[..3]);
    }
    riff.extend_from_slice(payload);
    let invalid = |_| Error::Decode("khung WebP không hợp lệ");
    let mut decoder = WebPDecoder::new(Cursor::new(riff)).map_err(invalid)?;
    if decoder.is_animated() || decoder.dimensions() != (rect.w as u32, rect.h as u32) {
        return Err(Error::Decode("khung WebP sai kích thước"));
    }
    decoder.set_memory_limit(MAX_ANIMATION_BYTES);
    let mut pixels = vec![0; decoder.output_buffer_size().ok_or(Error::Size)?];
    decoder.read_image(&mut pixels).map_err(invalid)?;
    Ok((pixels, if decoder.has_alpha() { 4 } else { 3 }))
}

fn webp_blend_pixel(src: [u8; 4], dst: &mut [u8]) {
    let src_alpha = u32::from(src[3]);
    if src_alpha == 0 {
        return;
    }
    if src_alpha == 255 {
        dst.copy_from_slice(&src);
        return;
    }
    // Cung phep tinh so nguyen cua libwebp anim_decode.c.
    let dst_alpha = (u32::from(dst[3]) * (256 - src_alpha)) >> 8;
    let alpha = src_alpha + dst_alpha;
    let scale = (1 << 24) / alpha;
    for i in 0..3 {
        let color = u32::from(src[i]) * src_alpha + u32::from(dst[i]) * dst_alpha;
        dst[i] = ((color * scale) >> 24) as u8;
    }
    dst[3] = alpha as u8;
}

pub(crate) fn decode_webp_animated_limited(
    data: &[u8],
    max_frames: usize,
) -> Result<Vec<GifFrame>> {
    let invalid = Error::Decode("WebP động không hợp lệ");
    if !is_animated_webp(data) {
        return Err(invalid);
    }
    let riff_len = u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize;
    let end = riff_len.saturating_add(8).min(data.len());
    let mut chunks = webp_chunks(data.get(12..end).ok_or_else(|| invalid.clone())?);
    let Some((b"VP8X", header)) = chunks.next() else {
        return Err(invalid);
    };
    if header.len() != 10 {
        return Err(invalid);
    }
    let (w, h) = (le24(&header[4..7]) + 1, le24(&header[7..10]) + 1);
    check_pixels(w as u32, h as u32)?;
    let has_alpha = header[0] & 0x10 != 0;
    // Pillow dung nen trong suot, ke ca khi ANIM chi dinh mau nen khac.
    let canvas_len = w * h * 4;
    let limit = max_frames.min(MAX_ANIMATION_BYTES / canvas_len);
    let mut canvas = vec![0; canvas_len];
    let mut frames = Vec::new();
    let mut previous_duration = 0;
    let mut cleared = Rect::default();
    let mut previous_keyframe = false;
    let result = (|| {
        for (_, payload) in chunks.filter(|(tag, _)| *tag == b"ANMF").take(limit) {
            let frame_header = payload.get(..16).ok_or_else(|| invalid.clone())?;
            let rect = Rect {
                x: le24(&frame_header[..3]) * 2,
                y: le24(&frame_header[3..6]) * 2,
                w: le24(&frame_header[6..9]) + 1,
                h: le24(&frame_header[9..12]) + 1,
            };
            if !rect.fits(w, h) {
                return Err(Error::Decode("khung WebP sai kích thước"));
            }
            let flags = frame_header[15];
            let blend = flags & 2 == 0;
            let (pixels, channels) = decode_webp_frame(&payload[16..], rect)?;
            let keyframe = frames.is_empty()
                || (rect.w == w && rect.h == h && (!blend || channels == 3))
                || (cleared.w != 0 && (previous_keyframe || (cleared.w == w && cleared.h == h)));
            if keyframe {
                canvas.fill(0);
            }
            let rows = pixels.chunks_exact(rect.w * channels).zip(rect.rows(w, 4));
            for (y, (source, dest)) in rows.enumerate() {
                for (x, (src, dst)) in source
                    .chunks_exact(channels)
                    .zip(canvas[dest].chunks_exact_mut(4))
                    .enumerate()
                {
                    let pixel = [src[0], src[1], src[2], src.get(3).copied().unwrap_or(255)];
                    let cleared_pixel = (cleared.x..cleared.x + cleared.w).contains(&(x + rect.x))
                        && (cleared.y..cleared.y + cleared.h).contains(&(y + rect.y));
                    if blend && !keyframe && !cleared_pixel {
                        webp_blend_pixel(pixel, dst);
                    } else {
                        dst.copy_from_slice(&pixel);
                    }
                }
            }
            let mut rgba = canvas.clone();
            if !has_alpha {
                for pixel in rgba.chunks_exact_mut(4) {
                    pixel[3] = 255;
                }
            }
            // Pillow cap nhat duration luc convert, sau khi _load_media da doc no.
            frames.push(GifFrame {
                image: Image::from_raw(Mode::Rgba, w as u32, h as u32, rgba)?,
                duration_ms: previous_duration,
            });
            previous_duration = le24(&frame_header[12..15]) as u32;
            previous_keyframe = keyframe;
            cleared = if flags & 1 != 0 {
                rect
            } else {
                Rect::default()
            };
            for row in cleared.rows(w, 4) {
                canvas[row].fill(0);
            }
        }
        Ok(())
    })();
    if frames.is_empty() {
        result?;
        return Err(Error::Decode("WebP động không có khung"));
    }
    Ok(frames)
}
