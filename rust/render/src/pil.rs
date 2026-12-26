//! Anh 8 bit kieu Pillow: L, RGB, RGBA.
//!
//! Cac phep toan so khop tung diem anh voi Pillow (ban Python). Toa do
//! (x, y) goc tren ben trai; anh luu theo hang, moi kenh mot byte.

pub mod chops;
pub mod core;
pub mod draw;
pub mod filter;
pub mod io;
pub mod ops;
pub mod parity;
pub mod resample;

use std::fmt;

/// So diem anh toi da cho mot anh (64 trieu).
pub const MAX_PIXELS: u64 = 64_000_000;

/// Kieu kenh mau.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    L,
    Rgb,
    Rgba,
}

impl Mode {
    pub fn channels(self) -> usize {
        match self {
            Mode::L => 1,
            Mode::Rgb => 3,
            Mode::Rgba => 4,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::L => "L",
            Mode::Rgb => "RGB",
            Mode::Rgba => "RGBA",
        }
    }

    pub fn from_name(name: &str) -> Option<Mode> {
        match name {
            "L" => Some(Mode::L),
            "RGB" => Some(Mode::Rgb),
            "RGBA" => Some(Mode::Rgba),
            _ => None,
        }
    }
}

/// Mau nhap cho cac phep ve/ghi deu goi chung mot kieu.
/// Mode L chi dung `r` (xam), RGB dung r,g,b, RGBA dung ca bon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
        Color { r, g, b, a }
    }
    pub const fn gray(v: u8) -> Color {
        Color { r: v, g: v, b: v, a: 255 }
    }
    pub const fn black() -> Color {
        Color { r: 0, g: 0, b: 0, a: 255 }
    }
}

/// Loi khi tham so/du lieu vao khong hop le.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Kich thuoc am, 0 khi khong cho phep, hoac qua gioi han.
    Size,
    /// So kenh/do dai du lieu khong khop.
    BadData,
    /// Hai anh khac kich thuoc hoac khac kieu.
    Mismatch,
    /// Phep toan khong ho tro hoac tham so sai.
    Invalid(&'static str),
    /// Khong giai ma duoc anh.
    Decode(&'static str),
    /// Khong ma hoa duoc anh.
    Encode(&'static str),
}

impl Error {
    /// Ten loi de so khop voi Pillow (mau parity ghi "err").
    pub fn kind(&self) -> &'static str {
        match self {
            Error::Size | Error::BadData | Error::Mismatch | Error::Invalid(_) => "ValueError",
            Error::Decode(_) => "UnidentifiedImageError",
            Error::Encode(_) => "OSError",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Size => write!(f, "kich thuoc anh khong hop le"),
            Error::BadData => write!(f, "du lieu anh khong hop le"),
            Error::Mismatch => write!(f, "hai anh khong khop kich thuoc/kieu"),
            Error::Invalid(s) => write!(f, "tham so khong hop le: {s}"),
            Error::Decode(s) => write!(f, "khong doc duoc anh: {s}"),
            Error::Encode(s) => write!(f, "khong ghi duoc anh: {s}"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// Anh 8 bit, cac kenh xen ke theo tung diem anh.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    mode: Mode,
    width: u32,
    height: u32,
    data: Vec<u8>,
}

impl Image {
    /// Kiem kich thuoc giong Pillow: am -> loi, 0 hop le, > MAX_PIXELS -> loi.
    pub fn check_size(width: i64, height: i64) -> Result<(u32, u32)> {
        if width < 0 || height < 0 {
            return Err(Error::Size);
        }
        let w = width as u64;
        let h = height as u64;
        if w.saturating_mul(h) > MAX_PIXELS {
            return Err(Error::Size);
        }
        Ok((w as u32, h as u32))
    }

    /// Anh moi to mau `color` (giong `Image.new`).
    pub fn new(mode: Mode, width: i32, height: i32, color: Color) -> Result<Image> {
        let (w, h) = Image::check_size(width as i64, height as i64)?;
        let channels = mode.channels();
        let len = (w as usize) * (h as usize) * channels;
        let mut img = Image {
            mode,
            width: w,
            height: h,
            data: vec![0u8; len],
        };
        match mode {
            Mode::L => {
                for p in img.data.iter_mut() {
                    *p = color.r;
                }
            }
            Mode::Rgb => {
                for c in img.data.chunks_exact_mut(3) {
                    c[0] = color.r;
                    c[1] = color.g;
                    c[2] = color.b;
                }
            }
            Mode::Rgba => {
                for c in img.data.chunks_exact_mut(4) {
                    c[0] = color.r;
                    c[1] = color.g;
                    c[2] = color.b;
                    c[3] = color.a;
                }
            }
        }
        Ok(img)
    }

    /// Dung anh tu vung diem anh co san.
    pub fn from_raw(mode: Mode, width: u32, height: u32, data: Vec<u8>) -> Result<Image> {
        Image::check_size(width as i64, height as i64)?;
        let want = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(mode.channels()))
            .ok_or(Error::BadData)?;
        if data.len() != want {
            return Err(Error::BadData);
        }
        Ok(Image {
            mode,
            width,
            height,
            data,
        })
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }
    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn height(&self) -> u32 {
        self.height
    }
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    pub fn channels(&self) -> usize {
        self.mode.channels()
    }
    pub fn data(&self) -> &[u8] {
        &self.data
    }
    pub fn into_data(self) -> Vec<u8> {
        self.data
    }
    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// Offset cua diem anh (x, y) trong `data`; None neu ngoai anh.
    pub(crate) fn offset(&self, x: i64, y: i64) -> Option<usize> {
        if x < 0 || y < 0 || x >= self.width as i64 || y >= self.height as i64 {
            return None;
        }
        Some(((y as usize) * (self.width as usize) + (x as usize)) * self.channels())
    }

    /// Doc diem anh theo dang RGBA. Mode L lap xam ra 3 kenh, alpha 255.
    pub fn get_pixel_rgba(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        let off = self.offset(x as i64, y as i64)?;
        let d = &self.data;
        Some(match self.mode {
            Mode::L => [d[off], d[off], d[off], 255],
            Mode::Rgb => [d[off], d[off + 1], d[off + 2], 255],
            Mode::Rgba => [d[off], d[off + 1], d[off + 2], d[off + 3]],
        })
    }

    /// Dung anh rong cung kich thuoc/kieu (dien 0).
    pub(crate) fn blank(mode: Mode, width: u32, height: u32) -> Image {
        let len = (width as usize) * (height as usize) * mode.channels();
        Image {
            mode,
            width,
            height,
            data: vec![0u8; len],
        }
    }
}
