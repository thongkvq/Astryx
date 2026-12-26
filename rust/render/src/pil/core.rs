//! Cac phep co ban: convert, crop, paste, composite, blend, point, transpose.
use super::{Color, Error, Image, Mode, Result};

/// Huong bien doi cua `transpose` (giong `Image.Transpose`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transpose {
    FlipLeftRight,
    FlipTopBottom,
    Rotate90,
    Rotate180,
    Rotate270,
    Transpose,
    Transverse,
}

/// Hop toa do (left, top, right, bottom); right/bottom la mo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Box {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Box {
    /// Hop tu goc tren trai + kich thuoc anh nguon.
    pub fn xy(x: i32, y: i32, width: u32, height: u32) -> Box {
        Box {
            left: x,
            top: y,
            right: x.saturating_add(width as i32),
            bottom: y.saturating_add(height as i32),
        }
    }
    pub fn from_xyxy(left: i32, top: i32, right: i32, bottom: i32) -> Box {
        Box {
            left,
            top,
            right,
            bottom,
        }
    }
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

/// Nguon cho `paste`: anh hoac mau dac.
#[derive(Clone, Copy)]
pub enum PasteSrc<'a> {
    Image(&'a Image),
    Color(Color),
}

/// Dung `Image` truc tiep (cac truong hop khong the that bai, du lieu da kiem tra).
fn img(mode: Mode, width: u32, height: u32, data: Vec<u8>) -> Image {
    Image {
        mode,
        width,
        height,
        data,
    }
}

/// SHIFTFORDIV255 trong Pillow: (((a >> 8) + a) >> 8).
fn shiftfordiv255(a: u32) -> u32 {
    ((a >> 8) + a) >> 8
}

/// DIV255 trong Pillow: SHIFTFORDIV255(a + 128).
fn div255(a: u32) -> u32 {
    shiftfordiv255(a + 128)
}

/// BLEND(mask, dst, src) trong Pillow.
fn blend_channel(mask: u8, dst: u8, src: u8) -> u8 {
    let m = mask as u32;
    div255(dst as u32 * (255 - m) + src as u32 * m) as u8
}

impl Image {
    pub fn convert(&self, mode: Mode) -> Image {
        let dst = self.mode();
        let data = self.data();
        if dst == mode {
            return self.clone();
        }
        let mut out = Vec::new();
        match (dst, mode) {
            // L -> RGB / RGBA: lap xam, alpha 255.
            (Mode::L, Mode::Rgb) => {
                out.reserve(data.len() * 3);
                for &v in data {
                    out.extend_from_slice(&[v, v, v]);
                }
            }
            (Mode::L, Mode::Rgba) => {
                out.reserve(data.len() * 4);
                for &v in data {
                    out.extend_from_slice(&[v, v, v, 255]);
                }
            }
            // RGB -> L: ITU-R 601-2, cong 32768 roi dich phai 16.
            (Mode::Rgb, Mode::L) => {
                out.reserve(data.len() / 3);
                for c in data.chunks_exact(3) {
                    let l = (c[0] as u32 * 19595
                        + c[1] as u32 * 38470
                        + c[2] as u32 * 7471
                        + 32768)
                        >> 16;
                    out.push(l as u8);
                }
            }
            // RGBA -> L: bo qua alpha.
            (Mode::Rgba, Mode::L) => {
                out.reserve(data.len() / 4);
                for c in data.chunks_exact(4) {
                    let l = (c[0] as u32 * 19595
                        + c[1] as u32 * 38470
                        + c[2] as u32 * 7471
                        + 32768)
                        >> 16;
                    out.push(l as u8);
                }
            }
            // RGB -> RGBA: them alpha 255.
            (Mode::Rgb, Mode::Rgba) => {
                out.reserve(data.len() / 3 * 4);
                for c in data.chunks_exact(3) {
                    out.extend_from_slice(&[c[0], c[1], c[2], 255]);
                }
            }
            // RGBA -> RGB: bo alpha.
            (Mode::Rgba, Mode::Rgb) => {
                out.reserve(data.len() / 4 * 3);
                for c in data.chunks_exact(4) {
                    out.extend_from_slice(&[c[0], c[1], c[2]]);
                }
            }
            _ => return self.clone(),
        }
        img(mode, self.width(), self.height(), out)
    }

    pub fn crop(&self, left: i32, top: i32, right: i32, bottom: i32) -> Result<Image> {
        // giong Pillow: right < left hoac bottom < top -> ValueError.
        if right < left || bottom < top {
            return Err(Error::Invalid("crop"));
        }
        let w = (right as i64 - left as i64) as u64;
        let h = (bottom as i64 - top as i64) as u64;
        let (w, h) = Image::check_size(w as i64, h as i64)?;
        let ch = self.channels();
        let mut out = vec![0u8; (w as usize) * (h as usize) * ch];
        let src = self.data();
        let src_w = self.width() as i64;
        let src_h = self.height() as i64;
        for oy in 0..h as i64 {
            let sy = top as i64 + oy;
            if sy < 0 || sy >= src_h {
                continue;
            }
            for ox in 0..w as i64 {
                let sx = left as i64 + ox;
                if sx < 0 || sx >= src_w {
                    continue;
                }
                let soff = (sy as usize * src_w as usize + sx as usize) * ch;
                let doff = (oy as usize * w as usize + ox as usize) * ch;
                if let (Some(s), Some(d)) = (src.get(soff..soff + ch), out.get_mut(doff..doff + ch)) {
                    d.copy_from_slice(s);
                }
            }
        }
        Ok(img(self.mode(), w, h, out))
    }

    pub fn paste(&mut self, src: PasteSrc, dest: Box, mask: Option<&Image>) -> Result<()> {
        // Mask chi ho tro L / RGBA (RGBA dung kenh alpha).
        if let Some(m) = mask {
            match m.mode() {
                Mode::L | Mode::Rgba => {}
                _ => return Err(Error::Invalid("bad transparency mask")),
            }
        }
        let region_w = dest.right as i64 - dest.left as i64;
        let region_h = dest.bottom as i64 - dest.top as i64;

        // Nguon anh: vung phai khop kich thuoc anh; mode khac thi chuyen
        // (giong Pillow, ket qua hien thi giong nhau voi truong hop RGB/RGBA).
        let converted: Option<Image> = match src {
            PasteSrc::Image(im) => {
                if region_w != im.width() as i64 || region_h != im.height() as i64 {
                    return Err(Error::Invalid("images do not match"));
                }
                if im.mode() != self.mode() {
                    Some(im.convert(self.mode()))
                } else {
                    None
                }
            }
            PasteSrc::Color(_) => None,
        };
        let src_img: Option<&Image> = match src {
            PasteSrc::Image(im) => Some(match &converted {
                Some(c) => c,
                None => im,
            }),
            PasteSrc::Color(_) => None,
        };
        if let Some(m) = mask {
            if m.width() as i64 != region_w || m.height() as i64 != region_h {
                return Err(Error::Invalid("images do not match"));
            }
        }

        // Vung cat ra khoi anh dich (giong ImagingPaste).
        let mut dx0 = dest.left as i64;
        let mut dy0 = dest.top as i64;
        let mut xsize = region_w;
        let mut ysize = region_h;
        let mut sx0 = 0i64;
        let mut sy0 = 0i64;
        if dx0 < 0 {
            xsize += dx0;
            sx0 = -dx0;
            dx0 = 0;
        }
        if dx0 + xsize > self.width() as i64 {
            xsize = self.width() as i64 - dx0;
        }
        if dy0 < 0 {
            ysize += dy0;
            sy0 = -dy0;
            dy0 = 0;
        }
        if dy0 + ysize > self.height() as i64 {
            ysize = self.height() as i64 - dy0;
        }
        if xsize <= 0 || ysize <= 0 {
            return Ok(());
        }

        let dst_mode = self.mode();
        let dst_ch = dst_mode.channels();
        let dst_w = self.width() as usize;

        match src {
            PasteSrc::Color(c) => {
                // ink theo mode dich.
                let ink: [u8; 4] = match dst_mode {
                    Mode::L => [c.r, 0, 0, 0],
                    Mode::Rgb => [c.r, c.g, c.b, 0],
                    Mode::Rgba => [c.r, c.g, c.b, c.a],
                };
                let data = &mut self.data;
                for oy in 0..ysize {
                    let ty = (dy0 + oy) as usize;
                    for ox in 0..xsize {
                        let tx = (dx0 + ox) as usize;
                        let off = (ty * dst_w + tx) * dst_ch;
                        match mask {
                            None => {
                                for ch in 0..dst_ch {
                                    data[off + ch] = ink[ch];
                                }
                            }
                            Some(m) => {
                                let moff = ((sy0 + oy) as usize * m.width() as usize
                                    + (sx0 + ox) as usize)
                                    * m.channels();
                                let md = m.data();
                                let mval = match m.mode() {
                                    Mode::L => md[moff],
                                    _ => md[moff + 3],
                                };
                                for ch in 0..dst_ch {
                                    let mut cm = mval;
                                    // giong fill_mask_L: voi RGBA, kenh mau con theo alpha
                                    // cua dich (neu alpha dich = 0 thi mask = 255).
                                    if dst_mode == Mode::Rgba
                                        && m.mode() == Mode::L
                                        && ch != 3
                                        && mval != 0
                                    {
                                        let da = data[off + 3] as i32;
                                        let cmi = 255
                                            - (255 - mval as i32) * (1 - (255 - da) / 255);
                                        cm = cmi as u8;
                                    }
                                    data[off + ch] = blend_channel(cm, data[off + ch], ink[ch]);
                                }
                            }
                        }
                    }
                }
            }
            PasteSrc::Image(_) => {
                let s = match src_img {
                    Some(s) => s,
                    None => return Ok(()),
                };
                let sdata = s.data();
                let sw = s.width() as usize;
                let sch = s.channels();
                let mw = mask.map(|m| m.width() as usize);
                let mch = mask.map(|m| m.channels());
                let mdata = mask.map(|m| m.data());
                let data = &mut self.data;
                for oy in 0..ysize {
                    let ty = (dy0 + oy) as usize;
                    let sy = (sy0 + oy) as usize;
                    for ox in 0..xsize {
                        let tx = (dx0 + ox) as usize;
                        let sx = (sx0 + ox) as usize;
                        let off = (ty * dst_w + tx) * dst_ch;
                        let soff = (sy * sw + sx) * sch;
                        match (&mdata, &mw, &mch) {
                            (Some(md), Some(mw), Some(mch)) => {
                                let moff = (sy * *mw + sx) * *mch;
                                let mval = match mask {
                                    Some(m) if m.mode() == Mode::Rgba => md[moff + 3],
                                    _ => md[moff],
                                };
                                for ch in 0..dst_ch {
                                    data[off + ch] =
                                        blend_channel(mval, data[off + ch], sdata[soff + ch]);
                                }
                            }
                            _ => {
                                for ch in 0..dst_ch {
                                    data[off + ch] = sdata[soff + ch];
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub fn alpha_composite(&mut self, src: &Image, dest: (i32, i32)) -> Result<()> {
        // Pillow: ca hai phai RGBA.
        if self.mode() != Mode::Rgba || src.mode() != Mode::Rgba {
            return Err(Error::Invalid("images do not match"));
        }
        let sw = src.width() as i64;
        let sh = src.height() as i64;
        let dw = self.width() as i64;
        let dh = self.height() as i64;
        if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
            return Ok(());
        }
        let dx = dest.0 as i64;
        let dy = dest.1 as i64;
        let x_start = if dx < 0 { -dx } else { 0 };
        let x_end = sw.min(dw - dx);
        let y_start = if dy < 0 { -dy } else { 0 };
        let y_end = sh.min(dh - dy);
        if x_start >= x_end || y_start >= y_end {
            return Ok(());
        }
        let dst_w = self.width() as usize;
        let data = &mut self.data;
        let sdata = src.data();
        for sy in y_start..y_end {
            let ty = (dy + sy) as usize;
            for sx in x_start..x_end {
                let tx = (dx + sx) as usize;
                let so = (sy as usize * sw as usize + sx as usize) * 4;
                let doff = (ty * dst_w + tx) * 4;
                let sa = sdata[so + 3] as u32;
                if sa == 0 {
                    continue;
                }
                // giong AlphaComposite.c: coef1/coef2 lay 7 bit chinh xac.
                let da = data[doff + 3] as u32;
                let blend = da * (255 - sa);
                let outa255 = sa * 255 + blend;
                let coef1 = sa * 255 * 255 * 128 / outa255;
                let coef2 = 255 * 128 - coef1;
                for ch in 0..3 {
                    let tmp = sdata[so + ch] as u32 * coef1 + data[doff + ch] as u32 * coef2;
                    let v = shiftfordiv255(tmp + (0x80 << 7)) >> 7;
                    data[doff + ch] = v as u8;
                }
                data[doff + 3] = shiftfordiv255(outa255 + 0x80) as u8;
            }
        }
        Ok(())
    }

    pub fn split(&self) -> Vec<Image> {
        let ch = self.channels();
        if ch == 1 {
            return vec![self.clone()];
        }
        let n = self.width() as usize * self.height() as usize;
        let d = self.data();
        let mut parts = Vec::with_capacity(ch);
        for band in 0..ch {
            let mut out = vec![0u8; n];
            for (i, c) in d.chunks_exact(ch).enumerate() {
                out[i] = c[band];
            }
            parts.push(img(Mode::L, self.width(), self.height(), out));
        }
        parts
    }

    pub fn putalpha(&mut self, alpha: &Image) -> Result<()> {
        // Pillow: mode L se thanh LA (khong ho tro trong thu vien nay).
        if self.mode() == Mode::L {
            return Err(Error::Invalid("illegal image mode"));
        }
        if alpha.mode() != Mode::L {
            return Err(Error::Invalid("illegal image mode"));
        }
        if alpha.width() != self.width() || alpha.height() != self.height() {
            return Err(Error::Invalid("images do not match"));
        }
        let ch = self.channels();
        let d = self.data();
        let ad = alpha.data();
        let mut out = Vec::with_capacity(self.width() as usize * self.height() as usize * 4);
        for (c, &av) in d.chunks_exact(ch).zip(ad.iter()) {
            out.push(c[0]);
            out.push(c[1]);
            out.push(c[2]);
            out.push(av);
        }
        *self = img(Mode::Rgba, self.width(), self.height(), out);
        Ok(())
    }

    pub fn point(&self, table: &[u8]) -> Result<Image> {
        let ch = self.channels();
        if table.len() != 256 * ch {
            return Err(Error::Invalid("wrong number of lut entries"));
        }
        let d = self.data();
        let mut out = Vec::with_capacity(d.len());
        for px in d.chunks_exact(ch) {
            for c in 0..ch {
                out.push(table[c * 256 + px[c] as usize]);
            }
        }
        Ok(img(self.mode(), self.width(), self.height(), out))
    }

    pub fn getbbox(&self) -> Option<(u32, u32, u32, u32)> {
        let ch = self.channels();
        let w = self.width() as usize;
        if w == 0 || self.height() == 0 {
            return None;
        }
        let d = self.data();
        let alpha_only = self.mode() == Mode::Rgba;
        let mut min_x = w;
        let mut min_y = self.height() as usize;
        let mut max_x = 0usize;
        let mut max_y = 0usize;
        let mut found = false;
        for (i, px) in d.chunks_exact(ch).enumerate() {
            let nz = if alpha_only {
                px[3] != 0
            } else {
                px.iter().any(|&v| v != 0)
            };
            if nz {
                let x = i % w;
                let y = i / w;
                found = true;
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
            }
        }
        if found {
            Some((
                min_x as u32,
                min_y as u32,
                (max_x + 1) as u32,
                (max_y + 1) as u32,
            ))
        } else {
            None
        }
    }

    pub fn getchannel(&self, channel: usize) -> Result<Image> {
        let ch = self.channels();
        if channel >= ch {
            return Err(Error::Invalid("illegal channel"));
        }
        let n = self.width() as usize * self.height() as usize;
        let mut out = Vec::with_capacity(n);
        for px in self.data().chunks_exact(ch) {
            out.push(px[channel]);
        }
        Ok(img(Mode::L, self.width(), self.height(), out))
    }

    pub fn transpose(&self, op: Transpose) -> Image {
        let w = self.width() as i64;
        let h = self.height() as i64;
        let swap = matches!(
            op,
            Transpose::Rotate90
                | Transpose::Rotate270
                | Transpose::Transpose
                | Transpose::Transverse
        );
        let (ow, oh) = if swap { (h, w) } else { (w, h) };
        let ch = self.channels();
        let mut out = Vec::with_capacity((ow * oh) as usize * ch);
        let d = self.data();
        for y in 0..oh {
            for x in 0..ow {
                let (sx, sy) = match op {
                    Transpose::FlipLeftRight => (w - 1 - x, y),
                    Transpose::FlipTopBottom => (x, h - 1 - y),
                    Transpose::Rotate90 => (w - 1 - y, x),
                    Transpose::Rotate180 => (w - 1 - x, h - 1 - y),
                    Transpose::Rotate270 => (y, h - 1 - x),
                    Transpose::Transpose => (y, x),
                    Transpose::Transverse => (w - 1 - y, h - 1 - x),
                };
                match self.offset(sx, sy) {
                    Some(off) => match d.get(off..off + ch) {
                        Some(px) => out.extend_from_slice(px),
                        None => out.extend(std::iter::repeat(0u8).take(ch)),
                    },
                    None => out.extend(std::iter::repeat(0u8).take(ch)),
                }
            }
        }
        img(self.mode(), ow as u32, oh as u32, out)
    }
}

/// `Image.merge("RGB"/"RGBA", bands)` tu cac kenh L cung kich thuoc.
pub fn merge(mode: Mode, bands: &[Image]) -> Result<Image> {
    let want = mode.channels();
    if bands.len() != want {
        return Err(Error::Invalid("wrong number of bands"));
    }
    let w = bands[0].width();
    let h = bands[0].height();
    for b in bands {
        if b.mode() != Mode::L {
            return Err(Error::Invalid("image has wrong mode"));
        }
        if b.width() != w || b.height() != h {
            return Err(Error::Invalid("mode mismatch"));
        }
    }
    let n = w as usize * h as usize;
    let mut out = vec![0u8; n * want];
    for (c, band) in bands.iter().enumerate() {
        for (p, &v) in band.data().iter().enumerate() {
            out[p * want + c] = v;
        }
    }
    Ok(img(mode, w, h, out))
}

/// `Image.blend(image1, image2, alpha)`.
pub fn blend(image1: &Image, image2: &Image, alpha: f64) -> Result<Image> {
    if image1.mode() != image2.mode()
        || image1.width() != image2.width()
        || image1.height() != image2.height()
    {
        return Err(Error::Invalid("images do not match"));
    }
    // Pillow nhan alpha kieu float (32 bit) o lop C.
    let a = alpha as f32;
    if a == 0.0 {
        return Ok(image1.clone());
    }
    if a == 1.0 {
        return Ok(image2.clone());
    }
    let mut out = Vec::with_capacity(image1.data().len());
    for (&x, &y) in image1.data().iter().zip(image2.data().iter()) {
        // giong Blend.c: (int)in1 + alpha * ((int)in2 - (int)in1), tinh float.
        let diff = (y as i32 - x as i32) as f32;
        let v = x as f32 + a * diff;
        let o = if (0.0..=1.0).contains(&a) {
            v as u8
        } else if v <= 0.0 {
            0
        } else if v >= 255.0 {
            255
        } else {
            v as u8
        };
        out.push(o);
    }
    Ok(img(image1.mode(), image1.width(), image1.height(), out))
}

/// `Image.composite(image1, image2, mask)`.
pub fn composite(image1: &Image, image2: &Image, mask: &Image) -> Result<Image> {
    // giong Pillow: copy image2 roi paste(image1, None, mask).
    let mut out = image2.clone();
    let dest = Box::xy(0, 0, image1.width(), image1.height());
    out.paste(PasteSrc::Image(image1), dest, Some(mask))?;
    Ok(out)
}

/// `Image.eval(image, fn)`: bang 256 ap cho moi kenh (ke ca alpha).
pub fn eval(image: &Image, table: &[u8]) -> Result<Image> {
    if table.len() != 256 {
        return Err(Error::Invalid("wrong number of lut entries"));
    }
    let d = image.data();
    let mut out = Vec::with_capacity(d.len());
    for &v in d {
        out.push(table[v as usize]);
    }
    Ok(img(image.mode(), image.width(), image.height(), out))
}
