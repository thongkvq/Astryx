//! Doc PNG/JPEG/BMP/GIF/WebP va ghi PNG/JPEG (anh 8 bit: L/RGB/RGBA).
//!
//! - PNG/JPEG/BMP/WebP: dung decoder cua crate `image`, doi sang kieu L/RGB/RGBA.
//! - GIF: tu doc khoi GIF va tu ghep khung theo dung quy tac Pillow 11.1.0
//!   (nen trong suot, disposal 0..3, bang mau toan cuc/cuc bo, thoi luong).
//! - EXIF Orientation (0x0112): tu doc TIFF header trong APP1 (JPEG), eXIf (PNG)
//!   va chunk EXIF (WebP).
//! - Ghi PNG: dung encoder cua crate `image`.
//! - Ghi JPEG: tu viet encoder baseline giong libjpeg (Pillow dung libjpeg-turbo):
//!   bang luong/Huffman chuan, RGB->YCbCr kieu jccolor, ha mau 4:2:0, DCT
//!   nguyen ISLOW va luong tu theo dung cac bang trong libjpeg.

use std::io::Cursor;

use image::codecs::png::PngEncoder;
use image::{DynamicImage, ExtendedColorType, ImageEncoder, ImageFormat, ImageReader};

use super::{Error, Image, Mode, Result, MAX_PIXELS};

mod animation;
pub(crate) use animation::{
    decode_apng_limited, decode_webp_animated_limited, is_animated_webp, is_apng,
};

/// Gioi han bo nho decoder cua crate `image` (giong mac dinh 512 MiB).
const MAX_ALLOC: u64 = 512 * 1024 * 1024;

/// Tong so byte RGBA toi da giu lai khi doc anh dong (tranh OOM).
const MAX_ANIMATION_BYTES: usize = 1024 * 1024 * 1024;

/// Mot khung GIF da ghep (dung disposal cua Pillow), kenh RGBA.
#[derive(Clone, Debug)]
pub struct GifFrame {
    pub image: Image,
    /// Thoi luong hien khung (ms), theo quy uoc Pillow.
    pub duration_ms: u32,
}

/// Anh doc duoc kem Orientation trong EXIF (neu co, 1..8).
#[derive(Clone, Debug)]
pub struct Decoded {
    pub image: Image,
    pub orientation: Option<u16>,
}

/// Doc khung dau cua PNG/JPEG/BMP/GIF/WebP.
pub fn decode(data: &[u8]) -> Result<Image> {
    if is_gif(data) {
        let mut frames = read_gif_frames(data, 1, false)?;
        return match frames.pop() {
            Some(f) => Ok(f.image),
            None => Err(Error::Decode("gif khong co khung")),
        };
    }
    decode_other(data)
}

/// Nhu `decode` nhung tra ca Orientation EXIF.
pub fn decode_exif(data: &[u8]) -> Result<Decoded> {
    let image = decode(data)?;
    let orientation = extract_orientation(data);
    Ok(Decoded { image, orientation })
}

/// Doc moi khung GIF (da ghep, RGBA) kem thoi luong.
pub fn decode_gif(data: &[u8]) -> Result<Vec<GifFrame>> {
    if !is_gif(data) {
        return Err(Error::Decode("khong phai gif"));
    }
    read_gif_frames(data, usize::MAX, false)
}

/// Doc toi da `max_frames` khung GIF; giu cac khung da doc neu phan sau hong.
pub fn decode_gif_limited(data: &[u8], max_frames: usize) -> Result<Vec<GifFrame>> {
    read_gif_frames(data, max_frames, true)
}

/// Ghi anh PNG (L/RGB/RGBA).
pub fn encode_png(image: &Image) -> Result<Vec<u8>> {
    let (w, h) = image.size();
    if w == 0 || h == 0 {
        // Pillow: SystemError("tile cannot extend outside image"); khong co ma loi
        // tuong ung trong enum nen tra Encode (OSError) theo yeu cau.
        return Err(Error::Encode("khong ghi duoc anh rong ra PNG"));
    }
    if (w as u64).saturating_mul(h as u64) > MAX_PIXELS {
        return Err(Error::Encode("anh qua lon de ghi PNG"));
    }
    let mut out: Vec<u8> = Vec::new();
    {
        let enc = PngEncoder::new(&mut out);
        let color = match image.mode() {
            Mode::L => ExtendedColorType::L8,
            Mode::Rgb => ExtendedColorType::Rgb8,
            Mode::Rgba => ExtendedColorType::Rgba8,
        };
        enc.write_image(image.data(), w, h, color)
            .map_err(|_| Error::Encode("khong ghi duoc PNG"))?;
    }
    Ok(out)
}

/// Ghi anh JPEG chat luong 1..100 (RGB; L ghi xam).
pub fn encode_jpeg(image: &Image, quality: u8) -> Result<Vec<u8>> {
    if image.mode() == Mode::Rgba {
        // Pillow: OSError("cannot write mode RGBA as JPEG").
        return Err(Error::Encode("cannot write mode RGBA as JPEG"));
    }
    let (w, h) = image.size();
    if w == 0 || h == 0 {
        // Pillow: ValueError("cannot write empty image as JPEG").
        // Kind cua Error::Invalid la ValueError -> khop ten loi Pillow.
        return Err(Error::Invalid("cannot write empty image as JPEG"));
    }
    if (w as u64).saturating_mul(h as u64) > MAX_PIXELS {
        return Err(Error::Encode("anh qua lon de ghi JPEG"));
    }
    // libjpeg: Maximum supported image dimension is 65500 pixels.
    if w > 65500 || h > 65500 {
        return Err(Error::Encode("anh qua lon de ghi JPEG"));
    }
    // jpeg_set_quality: quality <= 0 -> 1, quality > 100 -> 100.
    let q = quality.clamp(1, 100);
    Ok(jpeg_encode(image, q))
}

// ---------------------------------------------------------------------------
// JPEG encoder baseline giong libjpeg / libjpeg-turbo mac dinh
// ---------------------------------------------------------------------------

// Thu tu zigzag: ZIGZAG[k] la vi tri (thu tu tu nhien) cua he so thu k.
const JPEG_ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5,
    12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51,
    58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

// Bang luong co so Annex K (thu tu tu nhien, giong jcparam.c).
const BASE_L_QUANT: [u8; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61,
    12, 12, 14, 19, 26, 58, 60, 55,
    14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62,
    18, 22, 37, 56, 68, 109, 103, 77,
    24, 35, 55, 64, 81, 104, 113, 92,
    49, 64, 78, 87, 103, 121, 120, 101,
    72, 92, 95, 98, 112, 100, 103, 99,
];
const BASE_C_QUANT: [u8; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99,
    18, 21, 26, 66, 99, 99, 99, 99,
    24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
];

// Bang Huffman chuan Annex K (jpeg_std_huff_tables).
const STD_DC_L_BITS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const STD_DC_L_VALS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const STD_DC_C_BITS: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
const STD_DC_C_VALS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const STD_AC_L_BITS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 125];
const STD_AC_L_VALS: [u8; 162] = [
    1, 2, 3, 0, 4, 17, 5, 18, 33, 49, 65, 6,
    19, 81, 97, 7, 34, 113, 20, 50, 129, 145, 161, 8,
    35, 66, 177, 193, 21, 82, 209, 240, 36, 51, 98, 114,
    130, 9, 10, 22, 23, 24, 25, 26, 37, 38, 39, 40,
    41, 42, 52, 53, 54, 55, 56, 57, 58, 67, 68, 69,
    70, 71, 72, 73, 74, 83, 84, 85, 86, 87, 88, 89,
    90, 99, 100, 101, 102, 103, 104, 105, 106, 115, 116, 117,
    118, 119, 120, 121, 122, 131, 132, 133, 134, 135, 136, 137,
    138, 146, 147, 148, 149, 150, 151, 152, 153, 154, 162, 163,
    164, 165, 166, 167, 168, 169, 170, 178, 179, 180, 181, 182,
    183, 184, 185, 186, 194, 195, 196, 197, 198, 199, 200, 201,
    202, 210, 211, 212, 213, 214, 215, 216, 217, 218, 225, 226,
    227, 228, 229, 230, 231, 232, 233, 234, 241, 242, 243, 244,
    245, 246, 247, 248, 249, 250,
];
const STD_AC_C_BITS: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 119];
const STD_AC_C_VALS: [u8; 162] = [
    0, 1, 2, 3, 17, 4, 5, 33, 49, 6, 18, 65,
    81, 7, 97, 113, 19, 34, 50, 129, 8, 20, 66, 145,
    161, 177, 193, 9, 35, 51, 82, 240, 21, 98, 114, 209,
    10, 22, 36, 52, 225, 37, 241, 23, 24, 25, 26, 38,
    39, 40, 41, 42, 53, 54, 55, 56, 57, 58, 67, 68,
    69, 70, 71, 72, 73, 74, 83, 84, 85, 86, 87, 88,
    89, 90, 99, 100, 101, 102, 103, 104, 105, 106, 115, 116,
    117, 118, 119, 120, 121, 122, 130, 131, 132, 133, 134, 135,
    136, 137, 138, 146, 147, 148, 149, 150, 151, 152, 153, 154,
    162, 163, 164, 165, 166, 167, 168, 169, 170, 178, 179, 180,
    181, 182, 183, 184, 185, 186, 194, 195, 196, 197, 198, 199,
    200, 201, 202, 210, 211, 212, 213, 214, 215, 216, 217, 218,
    226, 227, 228, 229, 230, 231, 232, 233, 234, 242, 243, 244,
    245, 246, 247, 248, 249, 250,
];

/// Bang luong chuan nhan he so chat luong giong jpeg_set_quality (q 1..=100).
fn jpeg_quality_table(base: &[u8; 64], q: u8) -> [u8; 64] {
    let q = i64::from(q);
    let scale = if q < 50 { 5000 / q } else { 200 - 2 * q };
    let mut t = [0u8; 64];
    for i in 0..64 {
        let v = (i64::from(base[i]) * scale + 50) / 100;
        t[i] = v.clamp(1, 255) as u8;
    }
    t
}

/// Dung bang ma Huffman (ma, do dai) tu `bits`/`vals` chuan Annex K.
fn jpeg_huff_codes(bits: &[u8; 16], vals: &[u8]) -> [(u16, u8); 256] {
    let mut codes = [(0u16, 0u8); 256];
    let mut code: u32 = 0;
    let mut k = 0usize;
    for len in 0..16usize {
        for _ in 0..bits[len] {
            if let Some(sym) = vals.get(k) {
                if let Some(slot) = codes.get_mut(*sym as usize) {
                    *slot = (code as u16, (len + 1) as u8);
                }
            }
            k += 1;
            code += 1;
        }
        code <<= 1;
    }
    codes
}

/// Bo ghi bit MSB-first cua JPEG: chen 0x00 sau moi byte 0xFF, dem bit cuoi bang 1.
struct JpegBits {
    out: Vec<u8>,
    buf: u32,
    n: u32,
}

impl JpegBits {
    fn new() -> JpegBits {
        JpegBits {
            out: Vec::new(),
            buf: 0,
            n: 0,
        }
    }

    fn put(&mut self, code: u32, size: u32) {
        if size == 0 || size > 16 {
            return;
        }
        let mask = (1u32 << size) - 1;
        self.buf = (self.buf << size) | (code & mask);
        self.n += size;
        while self.n >= 8 {
            self.n -= 8;
            let byte = ((self.buf >> self.n) & 0xFF) as u8;
            self.out.push(byte);
            if byte == 0xFF {
                self.out.push(0);
            }
        }
    }

    fn flush(&mut self) {
        if self.n > 0 {
            let pad = 8 - self.n;
            let byte = (((self.buf << pad) & 0xFF) | ((1u32 << pad) - 1)) as u8;
            self.out.push(byte);
            if byte == 0xFF {
                self.out.push(0);
            }
            self.buf = 0;
            self.n = 0;
        }
    }
}

/// DESCALE cua libjpeg: lam tron nua len (cong 2^(n-1) roi dich phai so hoc).
fn jpeg_descale(x: i64, n: u32) -> i64 {
    (x + (1i64 << (n - 1))) >> n
}

/// DCT thuan nguyen ISLOW (jfdctint.c, CONST_BITS=13, PASS1_BITS=2).
fn jpeg_fdct_islow(data: &mut [i64; 64]) {
    // Pass 1: xu ly tung hang.
    for r in 0..8usize {
        let o = r * 8;
        let x0 = data[o];
        let x1 = data[o + 1];
        let x2 = data[o + 2];
        let x3 = data[o + 3];
        let x4 = data[o + 4];
        let x5 = data[o + 5];
        let x6 = data[o + 6];
        let x7 = data[o + 7];
        let tmp0 = x0 + x7;
        let tmp7 = x0 - x7;
        let tmp1 = x1 + x6;
        let tmp6 = x1 - x6;
        let tmp2 = x2 + x5;
        let tmp5 = x2 - x5;
        let tmp3 = x3 + x4;
        let tmp4 = x3 - x4;
        let tmp10 = tmp0 + tmp3;
        let tmp13 = tmp0 - tmp3;
        let tmp11 = tmp1 + tmp2;
        let tmp12 = tmp1 - tmp2;
        data[o] = (tmp10 + tmp11) << 2;
        data[o + 4] = (tmp10 - tmp11) << 2;
        let z = (tmp12 + tmp13) * 4433;
        data[o + 2] = jpeg_descale(z + tmp13 * 6270, 11);
        data[o + 6] = jpeg_descale(z - tmp12 * 15137, 11);
        let z1 = tmp4 + tmp7;
        let z2 = tmp5 + tmp6;
        let z3 = tmp4 + tmp6;
        let z4 = tmp5 + tmp7;
        let z5 = (z3 + z4) * 9633;
        let t4 = tmp4 * 2446;
        let t5 = tmp5 * 16819;
        let t6 = tmp6 * 25172;
        let t7 = tmp7 * 12299;
        let nz1 = -z1 * 7373;
        let nz2 = -z2 * 20995;
        let mut nz3 = -z3 * 16069;
        let mut nz4 = -z4 * 3196;
        nz3 += z5;
        nz4 += z5;
        data[o + 7] = jpeg_descale(t4 + nz1 + nz3, 11);
        data[o + 5] = jpeg_descale(t5 + nz2 + nz4, 11);
        data[o + 3] = jpeg_descale(t6 + nz2 + nz3, 11);
        data[o + 1] = jpeg_descale(t7 + nz1 + nz4, 11);
    }
    // Pass 2: xu ly tung cot, bo scale PASS1_BITS, giu he so 8.
    for c in 0..8usize {
        let x0 = data[c];
        let x1 = data[c + 8];
        let x2 = data[c + 16];
        let x3 = data[c + 24];
        let x4 = data[c + 32];
        let x5 = data[c + 40];
        let x6 = data[c + 48];
        let x7 = data[c + 56];
        let tmp0 = x0 + x7;
        let tmp7 = x0 - x7;
        let tmp1 = x1 + x6;
        let tmp6 = x1 - x6;
        let tmp2 = x2 + x5;
        let tmp5 = x2 - x5;
        let tmp3 = x3 + x4;
        let tmp4 = x3 - x4;
        let tmp10 = tmp0 + tmp3;
        let tmp13 = tmp0 - tmp3;
        let tmp11 = tmp1 + tmp2;
        let tmp12 = tmp1 - tmp2;
        data[c] = jpeg_descale(tmp10 + tmp11, 2);
        data[c + 32] = jpeg_descale(tmp10 - tmp11, 2);
        let z = (tmp12 + tmp13) * 4433;
        data[c + 16] = jpeg_descale(z + tmp13 * 6270, 15);
        data[c + 48] = jpeg_descale(z - tmp12 * 15137, 15);
        let z1 = tmp4 + tmp7;
        let z2 = tmp5 + tmp6;
        let z3 = tmp4 + tmp6;
        let z4 = tmp5 + tmp7;
        let z5 = (z3 + z4) * 9633;
        let t4 = tmp4 * 2446;
        let t5 = tmp5 * 16819;
        let t6 = tmp6 * 25172;
        let t7 = tmp7 * 12299;
        let nz1 = -z1 * 7373;
        let nz2 = -z2 * 20995;
        let mut nz3 = -z3 * 16069;
        let mut nz4 = -z4 * 3196;
        nz3 += z5;
        nz4 += z5;
        data[c + 56] = jpeg_descale(t4 + nz1 + nz3, 15);
        data[c + 40] = jpeg_descale(t5 + nz2 + nz4, 15);
        data[c + 24] = jpeg_descale(t6 + nz2 + nz3, 15);
        data[c + 8] = jpeg_descale(t7 + nz1 + nz4, 15);
    }
}

/// Luong tu/descale he so DCT: divisor = quantval << 3, lam tron nua ra xa 0.
fn jpeg_quantize(block: &mut [i64; 64], qt: &[u8; 64]) {
    for i in 0..64 {
        let qval = i64::from(qt[i]) << 3;
        let t = block[i];
        block[i] = if t < 0 {
            -(((-t) + (qval >> 1)) / qval)
        } else {
            (t + (qval >> 1)) / qval
        };
    }
}

/// So bit can thiet de ma hoa do lon (category cua JPEG).
fn jpeg_bitlen(v: i64) -> u32 {
    if v == 0 {
        0
    } else {
        64 - v.unsigned_abs().leading_zeros()
    }
}

fn jpeg_put_symbol(bits: &mut JpegBits, codes: &[(u16, u8); 256], sym: usize) {
    if let Some(&(code, size)) = codes.get(sym) {
        bits.put(u32::from(code), u32::from(size));
    }
}

/// Ma hoa mot khoi he so (da luong tu, thu tu tu nhien) kieu jchuff.c.
fn jpeg_encode_block(
    bits: &mut JpegBits,
    block: &[i64; 64],
    prev_dc: &mut i32,
    dc: &[(u16, u8); 256],
    ac: &[(u16, u8); 256],
) {
    let diff = block[0] - i64::from(*prev_dc);
    let cat = jpeg_bitlen(diff);
    jpeg_put_symbol(bits, dc, cat as usize);
    if cat > 0 {
        let v = if diff > 0 {
            diff
        } else {
            diff + (1i64 << cat) - 1
        };
        bits.put(v as u32, cat);
    }
    *prev_dc = block[0] as i32;

    let mut run = 0usize;
    for k in 1..64 {
        let c = block[JPEG_ZIGZAG[k]];
        if c == 0 {
            run += 1;
            continue;
        }
        while run >= 16 {
            jpeg_put_symbol(bits, ac, 0xF0);
            run -= 16;
        }
        let cat = jpeg_bitlen(c);
        jpeg_put_symbol(bits, ac, (run << 4) | cat as usize);
        let v = if c > 0 { c } else { c + (1i64 << cat) - 1 };
        bits.put(v as u32, cat);
        run = 0;
    }
    if run > 0 {
        jpeg_put_symbol(bits, ac, 0x00);
    }
}

fn jpeg_push_segment(out: &mut Vec<u8>, marker: u8, payload: &[u8]) {
    out.push(0xFF);
    out.push(marker);
    let len = (payload.len() + 2) as u16;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(payload);
}

/// RGB -> Cb/Cr kieu jccolor (bang FIX 16 bit, CACR_OFFSET = 128<<16).
fn jpeg_cb(r: i64, g: i64, b: i64) -> i64 {
    (-11059 * r - 21709 * g + 32768 * b + 8388608 + 32767) >> 16
}

fn jpeg_cr(r: i64, g: i64, b: i64) -> i64 {
    (32768 * r - 27439 * g - 5329 * b + 8388608 + 32767) >> 16
}

fn jpeg_encode(image: &Image, q: u8) -> Vec<u8> {
    let (w, h) = image.size();
    let wu = w as usize;
    let hu = h as usize;
    let gray = image.mode() == Mode::L;
    let src = image.data();
    let ncomp = if gray { 1usize } else { 3usize };
    let hs = if gray {
        [1usize, 1, 1]
    } else {
        [2usize, 1, 1]
    };
    let vs = if gray {
        [1usize, 1, 1]
    } else {
        [2usize, 1, 1]
    };
    let maxh = if gray { 1usize } else { 2usize };
    let maxv = if gray { 1usize } else { 2usize };
    let qt = [jpeg_quality_table(&BASE_L_QUANT, q), jpeg_quality_table(&BASE_C_QUANT, q)];

    // Mat phang Y: mode L dung truc tiep du lieu nguon, RGB thi chuyen theo jccolor.
    let ybuf = if gray {
        Vec::new()
    } else {
        let mut y = vec![0u8; wu.saturating_mul(hu)];
        for i in 0..wu.saturating_mul(hu) {
            let off = i * 3;
            let r = i64::from(src[off]);
            let g = i64::from(src[off + 1]);
            let b = i64::from(src[off + 2]);
            y[i] = (((19595 * r + 38470 * g + 7471 * b + 32768) >> 16) & 0xFF) as u8;
        }
        y
    };
    let yplane: &[u8] = if gray { src } else { &ybuf };

    let dc_l = jpeg_huff_codes(&STD_DC_L_BITS, &STD_DC_L_VALS);
    let ac_l = jpeg_huff_codes(&STD_AC_L_BITS, &STD_AC_L_VALS);
    let dc_c = jpeg_huff_codes(&STD_DC_C_BITS, &STD_DC_C_VALS);
    let ac_c = jpeg_huff_codes(&STD_AC_C_BITS, &STD_AC_C_VALS);

    let mcux = (wu + 8 * maxh - 1) / (8 * maxh);
    let mcuy = (hu + 8 * maxv - 1) / (8 * maxv);
    let mut bw_blocks = [0usize; 3];
    let mut bh_blocks = [0usize; 3];
    for ci in 0..ncomp {
        bw_blocks[ci] = (wu * hs[ci] + 8 * maxh - 1) / (8 * maxh);
        bh_blocks[ci] = (hu * vs[ci] + 8 * maxv - 1) / (8 * maxv);
    }
    let ch_half = (hu + 1) / 2;
    let clampx = |v: usize| -> usize { if v >= wu { wu - 1 } else { v } };
    let clampy = |v: usize| -> usize { if v >= hu { hu - 1 } else { v } };

    let mut bits = JpegBits::new();
    let mut prev_dc = [0i32; 3];
    let mut last_block_dc = [0i32; 3];
    for my in 0..mcuy {
        for mx in 0..mcux {
            for ci in 0..ncomp {
                let (dc_tbl, ac_tbl) = if ci == 0 {
                    (&dc_l, &ac_l)
                } else {
                    (&dc_c, &ac_c)
                };
                for vy in 0..vs[ci] {
                    for hx in 0..hs[ci] {
                        let by = my * vs[ci] + vy;
                        let bx = mx * hs[ci] + hx;
                        let mut block = [0i64; 64];
                        if by < bh_blocks[ci] && bx < bw_blocks[ci] {
                            if ci == 0 {
                                for yy in 0..8usize {
                                    let sy = clampy(by * 8 + yy);
                                    for xx in 0..8usize {
                                        let sx = clampx(bx * 8 + xx);
                                        block[yy * 8 + xx] =
                                            i64::from(yplane[sy * wu + sx]) - 128;
                                    }
                                }
                            } else {
                                for yy in 0..8usize {
                                    let cyy = if by * 8 + yy >= ch_half {
                                        ch_half - 1
                                    } else {
                                        by * 8 + yy
                                    };
                                    let y0 = clampy(2 * cyy);
                                    let y1 = clampy(2 * cyy + 1);
                                    for xx in 0..8usize {
                                        let cx = bx * 8 + xx;
                                        let x0 = clampx(2 * cx);
                                        let x1 = clampx(2 * cx + 1);
                                        let bias: i64 = if cx % 2 == 0 { 1 } else { 2 };
                                        let mut sum = 0i64;
                                        for &(sx, sy) in
                                            &[(x0, y0), (x1, y0), (x0, y1), (x1, y1)]
                                        {
                                            let off = (sy * wu + sx) * 3;
                                            let r = i64::from(src[off]);
                                            let g = i64::from(src[off + 1]);
                                            let b = i64::from(src[off + 2]);
                                            sum += if ci == 1 {
                                                jpeg_cb(r, g, b)
                                            } else {
                                                jpeg_cr(r, g, b)
                                            };
                                        }
                                        block[yy * 8 + xx] = ((sum + bias) >> 2) - 128;
                                    }
                                }
                            }
                            jpeg_fdct_islow(&mut block);
                            jpeg_quantize(&mut block, &qt[if ci == 0 { 0 } else { 1 }]);
                        } else {
                            // Khoi gia o mep phai/duoi: AC = 0, DC = DC khoi truoc.
                            block[0] = i64::from(last_block_dc[ci]);
                        }
                        last_block_dc[ci] = block[0] as i32;
                        jpeg_encode_block(
                            &mut bits,
                            &block,
                            &mut prev_dc[ci],
                            dc_tbl,
                            ac_tbl,
                        );
                    }
                }
            }
        }
    }
    bits.flush();

    // --- Header giong Pillow/libjpeg (APP0 JFIF 1.01, DQT, SOF0, DHT, SOS, EOI)
    let mut out: Vec<u8> = Vec::with_capacity(bits.out.len() + 1024);
    out.extend_from_slice(&[0xFF, 0xD8]);
    let app0: &[u8] = b"JFIF\x00\x01\x01\x00\x00\x01\x00\x01\x00\x00";
    jpeg_push_segment(&mut out, 0xE0, app0);
    for t in 0..if gray { 1 } else { 2 } {
        let mut seg = Vec::with_capacity(65);
        seg.push(t as u8);
        for k in 0..64 {
            seg.push(qt[t][JPEG_ZIGZAG[k]]);
        }
        jpeg_push_segment(&mut out, 0xDB, &seg);
    }
    let mut sof = Vec::with_capacity(6 + 3 * ncomp);
    sof.push(8u8);
    sof.extend_from_slice(&(h as u16).to_be_bytes());
    sof.extend_from_slice(&(w as u16).to_be_bytes());
    sof.push(ncomp as u8);
    for ci in 0..ncomp {
        sof.push((ci + 1) as u8);
        sof.push(((hs[ci] as u8) << 4) | (vs[ci] as u8));
        sof.push(if ci == 0 { 0 } else { 1 });
    }
    jpeg_push_segment(&mut out, 0xC0, &sof);
    let mut dht = Vec::with_capacity(1 + 16 + 162);
    let tables: &[(u8, &[u8; 16], &[u8])] = if gray {
        &[
            (0x00, &STD_DC_L_BITS, &STD_DC_L_VALS),
            (0x10, &STD_AC_L_BITS, &STD_AC_L_VALS),
        ]
    } else {
        &[
            (0x00, &STD_DC_L_BITS, &STD_DC_L_VALS),
            (0x10, &STD_AC_L_BITS, &STD_AC_L_VALS),
            (0x01, &STD_DC_C_BITS, &STD_DC_C_VALS),
            (0x11, &STD_AC_C_BITS, &STD_AC_C_VALS),
        ]
    };
    for &(tc_th, tbits, tvals) in tables {
        dht.clear();
        dht.push(tc_th);
        dht.extend_from_slice(tbits);
        dht.extend_from_slice(tvals);
        jpeg_push_segment(&mut out, 0xC4, &dht);
    }
    let mut sos = Vec::with_capacity(4 + 2 * ncomp);
    sos.push(ncomp as u8);
    for ci in 0..ncomp {
        sos.push((ci + 1) as u8);
        sos.push(if ci == 0 { 0x00 } else { 0x11 });
    }
    sos.extend_from_slice(&[0u8, 63u8, 0u8]);
    jpeg_push_segment(&mut out, 0xDA, &sos);
    out.extend_from_slice(&bits.out);
    out.extend_from_slice(&[0xFF, 0xD9]);
    out
}

// ---------------------------------------------------------------------------
// Giai ma thuong (PNG/JPEG/BMP/WebP)
// ---------------------------------------------------------------------------

fn is_gif(data: &[u8]) -> bool {
    data.len() >= 6 && (&data[..6] == b"GIF87a" || &data[..6] == b"GIF89a")
}

fn decode_err(_e: image::ImageError) -> Error {
    Error::Decode("du lieu anh khong hop le")
}

fn check_pixels(w: u32, h: u32) -> Result<()> {
    if w == 0 || h == 0 {
        return Err(Error::Decode("anh co kich thuoc 0"));
    }
    let n = (w as u64).saturating_mul(h as u64);
    if n > MAX_PIXELS {
        return Err(Error::Size);
    }
    Ok(())
}

fn guess_other_format(data: &[u8]) -> Result<ImageFormat> {
    let fmt = image::guess_format(data)
        .map_err(|_| Error::Decode("khong nhan dang duoc dinh dang anh"))?;
    if !matches!(
        fmt,
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Bmp | ImageFormat::WebP
    ) {
        return Err(Error::Decode("dinh dang anh khong duoc ho tro"));
    }
    Ok(fmt)
}

pub(crate) fn is_supported_image(data: &[u8]) -> bool {
    is_gif(data) || guess_other_format(data).is_ok()
}

fn decode_other(data: &[u8]) -> Result<Image> {
    let fmt = guess_other_format(data)?;

    // Doc kich thuoc truoc de chan anh qua lon truoc khi cap phat bo nho lon.
    let reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(|_| Error::Decode("khong doc duoc dau anh"))?;
    let (w, h) = reader.into_dimensions().map_err(decode_err)?;
    check_pixels(w, h)?;

    let mut reader = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(|_| Error::Decode("khong doc duoc dau anh"))?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_ALLOC);
    limits.max_image_width = Some(MAX_PIXELS.min(u32::MAX as u64) as u32);
    limits.max_image_height = Some(MAX_PIXELS.min(u32::MAX as u64) as u32);
    reader.limits(limits);

    let dynimg = reader.decode().map_err(decode_err)?;
    let (dw, dh) = (dynimg.width(), dynimg.height());
    check_pixels(dw, dh)?;
    let img = dynamic_to_image(dynimg)?;
    match fmt {
        ImageFormat::Bmp => {
            // Pillow: BMP co bang mau xam hop le duoc mo o mode "L" (hoac "1"
            // voi 2 mau den/trang) thay vi "P"/RGB; crate `image` luon tra RGB.
            if img.mode() == Mode::Rgb && bmp_palette_is_gray(data) {
                rgb_to_gray_image(&img)
            } else {
                Ok(img)
            }
        }
        // Pillow luon mo WebP o RGB/RGBA (ca anh xam), khong co mode L.
        ImageFormat::WebP if img.mode() == Mode::L => luma_to_rgb_image(&img),
        _ => Ok(img),
    }
}

/// BMP co bang mau xam giong Pillow khong:
/// - mode "L": palette[i] == (i,i,i) voi moi i trong 0..colors;
/// - mode "1": colors == 2 va palette[0] == (0,0,0), palette[1] == (255,255,255).
fn bmp_palette_is_gray(data: &[u8]) -> bool {
    if data.len() < 18 || &data[0..2] != b"BM" {
        return false;
    }
    let hdr = u32::from_le_bytes([data[14], data[15], data[16], data[17]]) as usize;
    let (bits, compression, mut colors, palette_off, pad) = match hdr {
        12 => {
            if data.len() < 26 {
                return false;
            }
            let bits = u16::from_le_bytes([data[24], data[25]]) as usize;
            (bits, 0u32, 0usize, 14usize + 12, 3usize)
        }
        40 | 52 | 56 | 64 | 108 | 124 => {
            if data.len() < 54 {
                return false;
            }
            let bits = u16::from_le_bytes([data[28], data[29]]) as usize;
            let comp = u32::from_le_bytes([data[30], data[31], data[32], data[33]]);
            let clr = u32::from_le_bytes([data[46], data[47], data[48], data[49]]) as usize;
            (bits, comp, clr, 14usize + hdr, 4usize)
        }
        _ => return false,
    };
    if !matches!(bits, 1 | 4 | 8) || compression != 0 {
        return false;
    }
    if colors == 0 {
        colors = 1usize << bits;
    }
    if colors > 65536 {
        return false;
    }
    let check = |idx: usize, val: usize| -> bool {
        let off = palette_off.saturating_add(idx.saturating_mul(pad));
        match data.get(off..off.saturating_add(3)) {
            Some(e) => e[0] == val as u8 && e[1] == val as u8 && e[2] == val as u8,
            None => false,
        }
    };
    if colors == 2 {
        check(0, 0) && check(1, 255)
    } else {
        for i in 0..colors {
            if !check(i, i) {
                return false;
            }
        }
        true
    }
}

/// RGB (mau xam) -> L: lay kenh do (palette xam co R=G=B).
fn rgb_to_gray_image(img: &Image) -> Result<Image> {
    let (w, h) = img.size();
    let n = (w as usize)
        .checked_mul(h as usize)
        .ok_or(Error::Size)?;
    let src = img.data();
    if src.len() < n.saturating_mul(3) {
        return Err(Error::BadData);
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        out.push(src[i * 3]);
    }
    Image::from_raw(Mode::L, w, h, out)
}

/// L -> RGB (nhan ban kenh xam).
fn luma_to_rgb_image(img: &Image) -> Result<Image> {
    let (w, h) = img.size();
    let n = (w as usize)
        .checked_mul(h as usize)
        .ok_or(Error::Size)?;
    let src = img.data();
    if src.len() != n {
        return Err(Error::BadData);
    }
    let mut out = Vec::with_capacity(n.saturating_mul(3));
    for &v in src {
        out.extend_from_slice(&[v, v, v]);
    }
    Image::from_raw(Mode::Rgb, w, h, out)
}

fn dynamic_to_image(img: DynamicImage) -> Result<Image> {
    match img {
        DynamicImage::ImageLuma8(buf) => {
            let (w, h) = buf.dimensions();
            Image::from_raw(Mode::L, w, h, buf.into_raw())
        }
        DynamicImage::ImageLumaA8(buf) => {
            let (w, h) = buf.dimensions();
            let raw = buf.into_raw();
            expand_gray_alpha(w, h, &raw)
        }
        DynamicImage::ImageRgb8(buf) => {
            let (w, h) = buf.dimensions();
            Image::from_raw(Mode::Rgb, w, h, buf.into_raw())
        }
        DynamicImage::ImageRgba8(buf) => {
            let (w, h) = buf.dimensions();
            Image::from_raw(Mode::Rgba, w, h, buf.into_raw())
        }
        other => match other.color() {
            image::ColorType::L8 | image::ColorType::L16 => {
                let buf = other.to_luma8();
                let (w, h) = buf.dimensions();
                Image::from_raw(Mode::L, w, h, buf.into_raw())
            }
            image::ColorType::La8 | image::ColorType::La16 => {
                let buf = other.to_rgba8();
                let (w, h) = buf.dimensions();
                Image::from_raw(Mode::Rgba, w, h, buf.into_raw())
            }
            image::ColorType::Rgb8 | image::ColorType::Rgb16 => {
                let buf = other.to_rgb8();
                let (w, h) = buf.dimensions();
                Image::from_raw(Mode::Rgb, w, h, buf.into_raw())
            }
            image::ColorType::Rgba8 | image::ColorType::Rgba16 => {
                let buf = other.to_rgba8();
                let (w, h) = buf.dimensions();
                Image::from_raw(Mode::Rgba, w, h, buf.into_raw())
            }
            _ => Err(Error::Decode("kieu mau anh khong ho tro")),
        },
    }
}

fn expand_gray_alpha(w: u32, h: u32, raw: &[u8]) -> Result<Image> {
    let n = (w as usize)
        .checked_mul(h as usize)
        .ok_or(Error::BadData)?;
    if raw.len() != n.checked_mul(2).ok_or(Error::BadData)? {
        return Err(Error::BadData);
    }
    let mut out = Vec::with_capacity(n.saturating_mul(4));
    for px in raw.chunks_exact(2) {
        out.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
    }
    Image::from_raw(Mode::Rgba, w, h, out)
}

// ---------------------------------------------------------------------------
// GIF: doc khoi + ghep khung theo Pillow
// ---------------------------------------------------------------------------

fn read_palette(data: &[u8], pos: &mut usize, entries: usize) -> Result<Vec<[u8; 3]>> {
    let bytes = entries.checked_mul(3).ok_or(Error::Size)?;
    let end = (*pos).checked_add(bytes).ok_or(Error::Size)?;
    if end > data.len() {
        return Err(Error::Decode("gif thieu bang mau"));
    }
    let mut pal = Vec::with_capacity(entries);
    for c in data[*pos..end].chunks_exact(3) {
        pal.push([c[0], c[1], c[2]]);
    }
    *pos = end;
    Ok(pal)
}

fn read_sub_blocks(data: &[u8], pos: &mut usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let len = *data.get(*pos).ok_or(Error::Decode("gif thieu du lieu"))? as usize;
        *pos += 1;
        if len == 0 {
            return Ok(out);
        }
        let end = (*pos)
            .checked_add(len)
            .ok_or(Error::Decode("gif du lieu qua dai"))?;
        if end > data.len() {
            return Err(Error::Decode("gif thieu du lieu"));
        }
        out.extend_from_slice(&data[*pos..end]);
        *pos = end;
    }
}

fn skip_sub_blocks(data: &[u8], pos: &mut usize) -> Result<()> {
    loop {
        let len = *data.get(*pos).ok_or(Error::Decode("gif thieu du lieu"))? as usize;
        *pos += 1;
        if len == 0 {
            return Ok(());
        }
        let end = (*pos)
            .checked_add(len)
            .ok_or(Error::Decode("gif du lieu qua dai"))?;
        if end > data.len() {
            return Err(Error::Decode("gif thieu du lieu"));
        }
        *pos = end;
    }
}

/// Doc ma LZW cua GIF (LSB-first, ma 2..12 bit) thanh chi so pixel.
fn lzw_decode(min_code: u8, data: &[u8], expected: usize) -> Result<Vec<u8>> {
    if !(2..=11).contains(&min_code) {
        return Err(Error::Decode("gif ma nen sai"));
    }
    let clear = 1u16 << min_code;
    let end_code = clear + 1;
    let mut code_size = u32::from(min_code) + 1;
    let mut next_code = end_code + 1;
    let mut table: Vec<Vec<u8>> = vec![Vec::new(); 4096];
    let reset = |table: &mut Vec<Vec<u8>>, next: &mut u16, size: &mut u32| {
        for (i, slot) in table.iter_mut().enumerate().take(clear as usize) {
            slot.clear();
            slot.push(i as u8);
        }
        for slot in table.iter_mut().skip(clear as usize) {
            slot.clear();
        }
        *next = end_code + 1;
        *size = u32::from(min_code) + 1;
    };
    reset(&mut table, &mut next_code, &mut code_size);

    let mut bits = LsbBits::new(data);
    let mut out: Vec<u8> = Vec::with_capacity(expected.min(1 << 20));
    let mut prev: Option<u16> = None;

    loop {
        if out.len() >= expected {
            break;
        }
        let code = match bits.read(code_size) {
            Some(c) => c,
            None => break,
        };
        if code == clear {
            reset(&mut table, &mut next_code, &mut code_size);
            prev = None;
            continue;
        }
        if code == end_code {
            break;
        }
        let in_table = code < clear || (code >= clear + 2 && code < next_code);
        let entry: Vec<u8> = if in_table {
            table[code as usize].clone()
        } else if code == next_code && next_code < 4096 {
            match prev {
                Some(p) if (p < next_code) && !table[p as usize].is_empty() => {
                    let mut e = table[p as usize].clone();
                    let first = table[p as usize][0];
                    e.push(first);
                    e
                }
                _ => return Err(Error::Decode("gif ma nen hong")),
            }
        } else {
            return Err(Error::Decode("gif ma nen hong"));
        };
        if entry.is_empty() {
            return Err(Error::Decode("gif ma nen hong"));
        }
        let remain = expected - out.len();
        if entry.len() <= remain {
            out.extend_from_slice(&entry);
        } else {
            out.extend_from_slice(&entry[..remain]);
        }
        if let Some(p) = prev {
            if next_code < 4096 {
                let base = &table[p as usize];
                if base.is_empty() {
                    return Err(Error::Decode("gif ma nen hong"));
                }
                let mut e = base.clone();
                e.push(entry[0]);
                table[next_code as usize] = e;
                next_code += 1;
                if code_size < 12 && next_code == (1u16 << code_size) {
                    code_size += 1;
                }
            }
        }
        prev = Some(code);
    }

    if out.len() < expected {
        return Err(Error::Decode("gif du lieu nen thieu"));
    }
    Ok(out)
}

struct LsbBits<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u32,
    n: u32,
}

impl<'a> LsbBits<'a> {
    fn new(data: &'a [u8]) -> LsbBits<'a> {
        LsbBits {
            data,
            pos: 0,
            buf: 0,
            n: 0,
        }
    }

    fn read(&mut self, size: u32) -> Option<u16> {
        if size == 0 || size > 16 {
            return None;
        }
        while self.n < size {
            let b = *self.data.get(self.pos)?;
            self.pos += 1;
            self.buf |= u32::from(b) << self.n;
            self.n += 8;
        }
        let mask = (1u32 << size) - 1;
        let code = self.buf & mask;
        self.buf >>= size;
        self.n -= size;
        Some(code as u16)
    }
}

fn deinterlace(pixels: &[u8], w: usize, h: usize) -> Result<Vec<u8>> {
    let mut rows: Vec<usize> = Vec::with_capacity(h);
    for &(start, step) in &[(0usize, 8usize), (4, 8), (2, 4), (1, 2)] {
        let mut y = start;
        while y < h {
            rows.push(y);
            y += step;
        }
    }
    if rows.len() != h {
        return Err(Error::Decode("gif kieu xen ke sai"));
    }
    let mut out = vec![0u8; w.checked_mul(h).ok_or(Error::Size)?];
    for (si, &dy) in rows.iter().enumerate() {
        let s = si.checked_mul(w).ok_or(Error::Size)?;
        let d = dy.checked_mul(w).ok_or(Error::Size)?;
        let src = pixels
            .get(s..s.checked_add(w).ok_or(Error::Size)?)
            .ok_or(Error::Decode("gif kieu xen ke sai"))?;
        let dst = out
            .get_mut(d..d.checked_add(w).ok_or(Error::Size)?)
            .ok_or(Error::Decode("gif kieu xen ke sai"))?;
        dst.copy_from_slice(src);
    }
    Ok(out)
}

fn pal_color(pal: &[[u8; 3]], idx: usize) -> [u8; 3] {
    pal.get(idx).copied().unwrap_or([0, 0, 0])
}

fn read_gif_frames(data: &[u8], max_frames: usize, keep_prefix: bool) -> Result<Vec<GifFrame>> {
    let mut frames = Vec::new();
    let result = decode_gif_inner(data, max_frames, &mut frames);
    if !keep_prefix || frames.is_empty() {
        result?;
    }
    Ok(frames)
}

fn decode_gif_inner(data: &[u8], max_frames: usize, frames: &mut Vec<GifFrame>) -> Result<()> {
    let n = data.len();
    if n < 13 || !is_gif(data) {
        return Err(Error::Decode("gif khong hop le"));
    }
    let width = u16::from_le_bytes([data[6], data[7]]) as u32;
    let height = u16::from_le_bytes([data[8], data[9]]) as u32;
    if width == 0 || height == 0 {
        return Err(Error::Decode("gif kich thuoc 0"));
    }
    if (width as u64).saturating_mul(height as u64) > MAX_PIXELS {
        return Err(Error::Size);
    }
    let packed = data[10];
    let bg = data[11] as usize;
    let mut pos = 13usize;
    let global = if packed & 0x80 != 0 {
        let entries = 2usize << (packed & 7);
        Some(read_palette(data, &mut pos, entries)?)
    } else {
        None
    };

    let sw = width as usize;
    let sh = height as usize;
    // Nen RGBA cua Pillow:
    // - khung 0: to mau trong suot (neu khung 0 co balang trong suot) hoac chi so 0.
    // - cac khung sau: giu nguyen (disposal 0/1), xoa ve nen (2), khoi phuc truoc (3).
    let mut canvas: Option<Vec<u8>> = None;
    // Pillow chuyen sang che do RGBA khi khung dau co chi so trong suot.
    let mut rgba_mode = false;
    let mut total_bytes: usize = 0;

    let mut gce_transparency: Option<u8> = None;
    let mut gce_disposal: u8 = 0;
    let mut gce_delay_ms: u32 = 0;

    while pos < n && frames.len() < max_frames {
        let marker = data[pos];
        pos += 1;
        match marker {
            0x21 => {
                let label = *data.get(pos).ok_or(Error::Decode("gif thieu mo rong"))?;
                pos += 1;
                if label == 0xF9 {
                    let block = read_sub_blocks(data, &mut pos)?;
                    if block.len() >= 4 {
                        let flags = block[0];
                        gce_disposal = (flags >> 2) & 0x07;
                        gce_transparency = if flags & 0x01 != 0 {
                            Some(block[3])
                        } else {
                            None
                        };
                        let delay = u16::from_le_bytes([block[1], block[2]]);
                        // Pillow: duration (ms) = delay (centisecond) * 10.
                        gce_delay_ms = u32::from(delay) * 10;
                    }
                } else {
                    skip_sub_blocks(data, &mut pos)?;
                }
            }
            0x2C => {
                if pos + 9 > n {
                    return Err(Error::Decode("gif thieu mo ta khung"));
                }
                let fx = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
                let fy = u16::from_le_bytes([data[pos + 2], data[pos + 3]]) as usize;
                let fw = u16::from_le_bytes([data[pos + 4], data[pos + 5]]) as usize;
                let fh = u16::from_le_bytes([data[pos + 6], data[pos + 7]]) as usize;
                let f_packed = data[pos + 8];
                pos += 9;
                let local = if f_packed & 0x80 != 0 {
                    let entries = 2usize << (f_packed & 7);
                    Some(read_palette(data, &mut pos, entries)?)
                } else {
                    None
                };
                let interlace = f_packed & 0x40 != 0;
                let min_code = *data.get(pos).ok_or(Error::Decode("gif thieu ma nen"))?;
                pos += 1;
                let lzw = read_sub_blocks(data, &mut pos)?;

                let palette = match local.as_ref().or(global.as_ref()) {
                    Some(p) => p,
                    None => return Err(Error::Decode("gif thieu bang mau")),
                };
                if fw == 0 || fh == 0 {
                    return Err(Error::Decode("gif khung co kich thuoc 0"));
                }
                let expected_u64 = (fw as u64)
                    .checked_mul(fh as u64)
                    .ok_or(Error::Size)?;
                if expected_u64 > MAX_PIXELS {
                    return Err(Error::Size);
                }
                let expected = expected_u64 as usize;
                let mut pixels = lzw_decode(min_code, &lzw, expected)?;
                if interlace {
                    pixels = deinterlace(&pixels, fw, fh)?;
                }

                // Khoi tao nen cho khung dau.
                if canvas.is_none() {
                    rgba_mode = gce_transparency.is_some();
                    let fill_idx = gce_transparency.unwrap_or(0) as usize;
                    let rgb = pal_color(palette, fill_idx);
                    let alpha = if rgba_mode { 0u8 } else { 255u8 };
                    let mut c = vec![0u8; sw.checked_mul(sh).ok_or(Error::Size)?.checked_mul(4).ok_or(Error::Size)?];
                    for px in c.chunks_exact_mut(4) {
                        px.copy_from_slice(&[rgb[0], rgb[1], rgb[2], alpha]);
                    }
                    canvas = Some(c);
                }

                let before = if gce_disposal == 3 {
                    canvas.as_ref().map(|c| c.clone())
                } else {
                    None
                };

                // Ve khung len nen (bo qua pixel trong suot, cat theo khung hinh).
                if let Some(c) = canvas.as_mut() {
                    for row in 0..fh {
                        let ty = fy.saturating_add(row);
                        if ty >= sh {
                            break;
                        }
                        let src_row = row.checked_mul(fw).ok_or(Error::Size)?;
                        for col in 0..fw {
                            let tx = fx.saturating_add(col);
                            if tx >= sw {
                                break;
                            }
                            let idx = pixels[src_row + col];
                            if let Some(t) = gce_transparency {
                                if idx == t {
                                    continue;
                                }
                            }
                            let rgb = pal_color(palette, idx as usize);
                            let off = (ty * sw + tx) * 4;
                            if off + 4 <= c.len() {
                                c[off] = rgb[0];
                                c[off + 1] = rgb[1];
                                c[off + 2] = rgb[2];
                                c[off + 3] = 255;
                            }
                        }
                    }
                }

                let frame_img = {
                    let c = canvas.as_ref().ok_or(Error::Decode("gif thieu nen"))?;
                    total_bytes = total_bytes.checked_add(c.len()).ok_or(Error::Size)?;
                    if total_bytes > MAX_ANIMATION_BYTES {
                        return Err(Error::Size);
                    }
                    Image::from_raw(Mode::Rgba, width, height, c.clone())?
                };
                frames.push(GifFrame {
                    image: frame_img,
                    duration_ms: gce_delay_ms,
                });
                if frames.len() == max_frames {
                    break;
                }

                // Ap dung disposal de chuan bi nen cho khung sau.
                match gce_disposal {
                    2 => {
                        // Pillow xoa ve mau "trong suot" neu khung co transparency
                        // (va dang o che do RGBA), nguoc lai ve mau nen bg.
                        let fill_idx = gce_transparency.map(|t| t as usize).unwrap_or(bg);
                        let rgb = pal_color(palette, fill_idx);
                        let fill_a = if rgba_mode && gce_transparency.is_some() {
                            0u8
                        } else {
                            255u8
                        };
                        if let Some(c) = canvas.as_mut() {
                            for row in 0..fh {
                                let ty = fy.saturating_add(row);
                                if ty >= sh {
                                    break;
                                }
                                for col in 0..fw {
                                    let tx = fx.saturating_add(col);
                                    if tx >= sw {
                                        break;
                                    }
                                    let off = (ty * sw + tx) * 4;
                                    if off + 4 <= c.len() {
                                        c[off] = rgb[0];
                                        c[off + 1] = rgb[1];
                                        c[off + 2] = rgb[2];
                                        c[off + 3] = fill_a;
                                    }
                                }
                            }
                        }
                    }
                    3 => {
                        if let Some(b) = before {
                            canvas = Some(b);
                        }
                    }
                    _ => {}
                }

                // GCE chi ap dung cho mot khung.
                gce_transparency = None;
                gce_disposal = 0;
                gce_delay_ms = 0;
            }
            0x3B => break,
            _ => return Err(Error::Decode("gif gap khoi la")),
        }
    }

    if frames.is_empty() {
        return Err(Error::Decode("gif khong co khung"));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// EXIF Orientation
// ---------------------------------------------------------------------------

fn extract_orientation(data: &[u8]) -> Option<u16> {
    let tiff = if data.starts_with(&[0xFF, 0xD8]) {
        jpeg_exif(data)?
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        png_exif(data)?
    } else if data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        webp_exif(data)?
    } else {
        return None;
    };
    parse_tiff_orientation(tiff)
}

fn strip_exif_header(payload: &[u8]) -> &[u8] {
    if payload.len() >= 6 && &payload[..6] == b"Exif\0\0" {
        &payload[6..]
    } else {
        payload
    }
}

fn jpeg_exif(data: &[u8]) -> Option<&[u8]> {
    let n = data.len();
    let mut i = 2usize;
    while i + 1 < n {
        if data[i] != 0xFF {
            i += 1;
            continue;
        }
        while i < n && data[i] == 0xFF {
            i += 1;
        }
        if i >= n {
            return None;
        }
        let marker = data[i];
        i += 1;
        match marker {
            0xD8 | 0x01 | 0xD0..=0xD7 => continue,
            // SOS: du lieu nen bat dau, EXIF phai nam truoc do.
            0xD9 | 0xDA => return None,
            _ => {}
        }
        let hi = *data.get(i)?;
        let lo = *data.get(i + 1)?;
        let seg_len = u16::from_be_bytes([hi, lo]) as usize;
        if seg_len < 2 {
            return None;
        }
        let seg_start = i.checked_add(2)?;
        let seg_end = seg_start.checked_add(seg_len - 2)?;
        if seg_end > n {
            return None;
        }
        if marker == 0xE1 {
            let payload = &data[seg_start..seg_end];
            if payload.len() >= 6 && &payload[..6] == b"Exif\0\0" {
                return Some(&payload[6..]);
            }
        }
        i = seg_end;
    }
    None
}

fn png_exif(data: &[u8]) -> Option<&[u8]> {
    let n = data.len();
    let mut i = 8usize;
    while i + 8 <= n {
        let len = u32::from_be_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
        let typ = &data[i + 4..i + 8];
        let start = i.checked_add(8)?;
        let end = start.checked_add(len)?;
        let end_crc = end.checked_add(4)?;
        if end_crc > n {
            return None;
        }
        if typ == b"eXIf" {
            return Some(strip_exif_header(&data[start..end]));
        }
        if typ == b"IEND" {
            return None;
        }
        i = end_crc;
    }
    None
}

fn webp_exif(data: &[u8]) -> Option<&[u8]> {
    let n = data.len();
    let mut i = 12usize;
    while i + 8 <= n {
        let fourcc = &data[i..i + 4];
        let len =
            u32::from_le_bytes([data[i + 4], data[i + 5], data[i + 6], data[i + 7]]) as usize;
        let start = i.checked_add(8)?;
        let end = start.checked_add(len)?;
        if end > n {
            return None;
        }
        if fourcc == b"EXIF" {
            return Some(strip_exif_header(&data[start..end]));
        }
        // Chunk duoc can cho vao boi so chan.
        i = end.checked_add(len & 1)?;
    }
    None
}

fn parse_tiff_orientation(tiff: &[u8]) -> Option<u16> {
    if tiff.len() < 8 {
        return None;
    }
    let little = match (tiff[0], tiff[1]) {
        (b'I', b'I') => true,
        (b'M', b'M') => false,
        _ => return None,
    };
    let rd16 = |off: usize| -> Option<u16> {
        let b = tiff.get(off..off.checked_add(2)?)?;
        Some(if little {
            u16::from_le_bytes([b[0], b[1]])
        } else {
            u16::from_be_bytes([b[0], b[1]])
        })
    };
    let rd32 = |off: usize| -> Option<u32> {
        let b = tiff.get(off..off.checked_add(4)?)?;
        Some(if little {
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        } else {
            u32::from_be_bytes([b[0], b[1], b[2], b[3]])
        })
    };
    if rd16(2)? != 42 {
        return None;
    }
    let ifd_off = rd32(4)? as usize;
    let count = rd16(ifd_off)? as usize;
    for i in 0..count {
        let eoff = ifd_off.checked_add(2)?.checked_add(i.checked_mul(12)?)?;
        // Khong doc qua cuoi du lieu.
        if eoff.checked_add(12)? > tiff.len() {
            break;
        }
        let tag = rd16(eoff)?;
        if tag != 0x0112 {
            continue;
        }
        let typ = rd16(eoff + 2)?;
        let cnt = rd32(eoff + 4)?;
        if cnt == 0 {
            return None;
        }
        let val = match typ {
            3 => {
                if cnt == 1 {
                    rd16(eoff + 8)?
                } else {
                    let off = rd32(eoff + 8)? as usize;
                    rd16(off)?
                }
            }
            4 => {
                let v = if cnt == 1 {
                    rd32(eoff + 8)?
                } else {
                    let off = rd32(eoff + 8)? as usize;
                    rd32(off)?
                };
                v.min(u32::from(u16::MAX)) as u16
            }
            1 => {
                if cnt == 1 {
                    u16::from(*tiff.get(eoff + 8)?)
                } else {
                    let off = rd32(eoff + 8)? as usize;
                    u16::from(*tiff.get(off)?)
                }
            }
            _ => return None,
        };
        return Some(val);
    }
    None
}

// ---------------------------------------------------------------------------
// Test co cong (chi chay khi dat PIL_IO_CASES=<thu muc fixture>)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::fs;
    use std::path::Path;

    #[test]
    fn smoke_png_jpeg_roundtrip() {
        let img = Image::new(Mode::Rgb, 5, 3, super::super::Color::rgb(10, 20, 30));
        let img = match img {
            Ok(v) => v,
            Err(_) => panic!("tao anh"),
        };
        let png = match encode_png(&img) {
            Ok(v) => v,
            Err(_) => panic!("ghi png"),
        };
        let back = match decode(&png) {
            Ok(v) => v,
            Err(_) => panic!("doc png"),
        };
        assert_eq!(back, img);
        let jpg = match encode_jpeg(&img, 85) {
            Ok(v) => v,
            Err(_) => panic!("ghi jpeg"),
        };
        assert!(jpg.starts_with(&[0xFF, 0xD8]));
        assert_eq!(decode(&[]).err(), Some(Error::Decode("khong nhan dang duoc dinh dang anh")));
    }

    fn image_from_json(dir: &Path, v: &Value) -> std::result::Result<Image, String> {
        let mode_s = v
            .get("mode")
            .and_then(Value::as_str)
            .ok_or_else(|| "thieu mode".to_string())?;
        let mode = Mode::from_name(mode_s).ok_or_else(|| format!("mode la: {mode_s}"))?;
        let w = v
            .get("w")
            .and_then(Value::as_u64)
            .ok_or_else(|| "thieu w".to_string())? as u32;
        let h = v
            .get("h")
            .and_then(Value::as_u64)
            .ok_or_else(|| "thieu h".to_string())? as u32;
        let raw_name = v
            .get("raw")
            .and_then(Value::as_str)
            .ok_or_else(|| "thieu raw".to_string())?;
        let raw = fs::read(dir.join(raw_name)).map_err(|e| format!("doc {raw_name}: {e}"))?;
        Image::from_raw(mode, w, h, raw).map_err(|e| format!("anh vao: {e}"))
    }

    fn check_image(actual: &Image, exp: &Image, lossy: bool, max_tol: i32, mean_tol: f64) -> std::result::Result<(), String> {
        if actual.mode() != exp.mode() {
            return Err(format!("mode {} != {}", actual.mode().name(), exp.mode().name()));
        }
        if actual.size() != exp.size() {
            return Err(format!("size {:?} != {:?}", actual.size(), exp.size()));
        }
        let a = actual.data();
        let e = exp.data();
        if a.len() != e.len() {
            return Err(format!("do dai {} != {}", a.len(), e.len()));
        }
        if !lossy {
            if a != e {
                let mut first = None;
                let mut maxd = 0i32;
                for (i, (x, y)) in a.iter().zip(e.iter()).enumerate() {
                    let d = (*x as i32 - *y as i32).abs();
                    if d > maxd {
                        maxd = d;
                    }
                    if d != 0 && first.is_none() {
                        first = Some((i, *y, *x));
                    }
                }
                return Err(format!(
                    "pixel khac: max {maxd}, dau tien tai {:?} (cho, duoc)",
                    first
                ));
            }
            return Ok(());
        }
        let mut maxd = 0i32;
        let mut sum = 0u64;
        for (x, y) in a.iter().zip(e.iter()) {
            let d = (*x as i32 - *y as i32).abs();
            if d > maxd {
                maxd = d;
            }
            sum += d as u64;
        }
        let mean = sum as f64 / a.len().max(1) as f64;
        if maxd > max_tol || mean >= mean_tol {
            return Err(format!(
                "lech max {maxd} (cho {max_tol}), trung binh {mean:.4} (cho < {mean_tol})"
            ));
        }
        Ok(())
    }

    fn run_case(dir: &Path, c: &Value) -> std::result::Result<String, String> {
        let name = c.get("name").and_then(Value::as_str).unwrap_or("?");
        let op = c
            .get("op")
            .and_then(Value::as_str)
            .ok_or_else(|| "thieu op".to_string())?;
        let lossy = c.get("lossy").and_then(Value::as_bool).unwrap_or(false);
        let max_tol = c
            .get("max_diff")
            .and_then(Value::as_i64)
            .unwrap_or(4) as i32;
        let mean_tol = c
            .get("mean_diff")
            .and_then(Value::as_f64)
            .unwrap_or(1.0);
        let expected_err = c.get("expect_err").and_then(Value::as_str);

        let got_err: Option<Error>;
        let result: std::result::Result<(), String> = match op {
            "decode" | "decode_exif" => {
                let file = c
                    .get("file")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "thieu file".to_string())?;
                let data = fs::read(dir.join(file)).map_err(|e| format!("doc {file}: {e}"))?;
                let res = if op == "decode" {
                    decode(&data).map(|img| (img, None))
                } else {
                    decode_exif(&data).map(|d| (d.image, Some(d.orientation)))
                };
                match res {
                    Err(e) => {
                        got_err = Some(e);
                        Ok(())
                    }
                    Ok((img, orient)) => {
                        got_err = None;
                        let exp = c
                            .get("out")
                            .ok_or_else(|| "thieu out".to_string())
                            .and_then(|v| image_from_json(dir, v))?;
                        check_image(&img, &exp, lossy, max_tol, mean_tol)?;
                        if let Some(ov) = c.get("orientation") {
                            let want = if ov.is_null() {
                                None
                            } else {
                                Some(ov.as_u64().ok_or_else(|| "orientation sai".to_string())? as u16)
                            };
                            let got = orient.flatten();
                            if got != want {
                                return Err(format!("orientation {got:?} != {want:?}"));
                            }
                        }
                        let _ = got_err;
                        Ok(())
                    }
                }
            }
            "decode_gif" => {
                let file = c
                    .get("file")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "thieu file".to_string())?;
                let data = fs::read(dir.join(file)).map_err(|e| format!("doc {file}: {e}"))?;
                match decode_gif(&data) {
                    Err(e) => {
                        got_err = Some(e);
                        Ok(())
                    }
                    Ok(frames) => {
                        got_err = None;
                        let exp = c
                            .get("frames")
                            .and_then(Value::as_array)
                            .ok_or_else(|| "thieu frames".to_string())?;
                        if frames.len() != exp.len() {
                            return Err(format!("so khung {} != {}", frames.len(), exp.len()));
                        }
                        for (i, (f, e)) in frames.iter().zip(exp.iter()).enumerate() {
                            let ms = e
                                .get("ms")
                                .and_then(Value::as_u64)
                                .ok_or_else(|| "thieu ms".to_string())? as u32;
                            if f.duration_ms != ms {
                                return Err(format!("khung {i}: ms {} != {ms}", f.duration_ms));
                            }
                            let img = e
                                .get("image")
                                .ok_or_else(|| "thieu image".to_string())
                                .and_then(|v| image_from_json(dir, v))?;
                            check_image(&f.image, &img, false, 0, 0.0)
                                .map_err(|e2| format!("khung {i}: {e2}"))?;
                        }
                        let _ = got_err;
                        Ok(())
                    }
                }
            }
            "encode_png" | "encode_jpeg" => {
                let input = c
                    .get("input")
                    .ok_or_else(|| "thieu input".to_string())
                    .and_then(|v| image_from_json(dir, v))?;
                let res = if op == "encode_png" {
                    encode_png(&input)
                } else {
                    let q = c
                        .get("quality")
                        .and_then(Value::as_u64)
                        .ok_or_else(|| "thieu quality".to_string())? as u8;
                    encode_jpeg(&input, q)
                };
                match res {
                    Err(e) => {
                        got_err = Some(e);
                        Ok(())
                    }
                    Ok(bytes) => {
                        got_err = None;
                        let back = decode(&bytes).map_err(|e| format!("doc lai: {e}"))?;
                        let exp = c
                            .get("out")
                            .ok_or_else(|| "thieu out".to_string())
                            .and_then(|v| image_from_json(dir, v))?;
                        check_image(&back, &exp, lossy, max_tol, mean_tol)?;
                        let _ = got_err;
                        Ok(())
                    }
                }
            }
            other => return Err(format!("op la: {other}")),
        };

        let err = match result {
            Ok(()) => return Ok(name.to_string()),
            Err(msg) => msg,
        };
        match (&got_err, expected_err) {
            (Some(e), Some(kind)) => {
                if e.kind() != kind {
                    Err(format!("loi: cho {kind}, duoc {} ({e})", e.kind()))
                } else {
                    Ok(name.to_string())
                }
            }
            (Some(e), None) => Err(format!("loi khong mong doi: {e}")),
            (None, Some(kind)) => Err(format!("cho loi {kind}, nhung thanh cong")),
            (None, None) => Err(err),
        }
    }

    #[test]
    fn pix_io_cases() {
        let dir = match std::env::var("PIL_IO_CASES") {
            Ok(v) if !v.trim().is_empty() => v,
            _ => return,
        };
        let dir = Path::new(&dir);
        let manifest = match fs::read_to_string(dir.join("cases.json")) {
            Ok(v) => v,
            Err(e) => panic!("doc cases.json: {e}"),
        };
        let cases: Vec<Value> = match serde_json::from_str(&manifest) {
            Ok(v) => v,
            Err(e) => panic!("parse cases.json: {e}"),
        };
        let mut failed = 0usize;
        let mut total = 0usize;
        let mut by_op: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
        for c in &cases {
            total += 1;
            let op = c.get("op").and_then(Value::as_str).unwrap_or("?").to_string();
            let entry = by_op.entry(op).or_insert((0, 0));
            entry.0 += 1;
            if let Err(e) = run_case(dir, c) {
                failed += 1;
                entry.1 += 1;
                eprintln!(
                    "FAIL {}: {}",
                    c.get("name").and_then(Value::as_str).unwrap_or("?"),
                    e
                );
            }
        }
        for (k, (n, f)) in &by_op {
            eprintln!("  {k}: {n} ca, {f} hong");
        }
        eprintln!("pil_io_cases: {total} ca, {failed} hong");
        assert_eq!(failed, 0, "pil_io_cases co {failed}/{total} ca lech");
    }
}
