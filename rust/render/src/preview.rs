//! Anh xem truoc cua giao dien (task-41).
//!
//! Port cac ham ve anh xem truoc cua ban Python: man main 5", man
//! LCD VGA, thumbnail, anh thu nho/nen, mat na Faith, chu VGA. Moi ham
//! nhan du lieu can dung (cau hinh, so lieu, thoi gian, thu muc anh)
//! thay vi doc bien toan cuc. Bo dem nam trong [`Previews`].

mod fonts;
mod imageops;
mod render;
mod ui;
mod vga;

use std::fmt;
use std::path::PathBuf;

use crate::pil;

pub use imageops::*;
pub use render::*;
pub use ui::*;
pub use vga::*;

/// Loi khi doc/ghi anh hoac tham so xem truoc khong hop le.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewError {
    /// Khong mo/doc duoc tep (khong tim thay, quyen...).
    Io(String),
    /// Tep ton tai nhung khong phai anh doc duoc.
    Decode(String),
    /// Khong ma hoa duoc anh.
    Encode(String),
    /// Khong tim thay/khong nap duoc font.
    Font(String),
    /// Tham so hoac du lieu vao khong hop le.
    Invalid(String),
    /// Tep khong ton tai.
    NotFound(String),
}

impl PreviewError {
    /// Ten loi gan voi ngoai le cua ban Python (dung cho parity).
    pub fn kind(&self) -> &'static str {
        match self {
            PreviewError::Io(_) => "OSError",
            PreviewError::Decode(_) => "UnidentifiedImageError",
            PreviewError::Encode(_) => "OSError",
            PreviewError::Font(_) => "OSError",
            PreviewError::Invalid(_) => "ValueError",
            PreviewError::NotFound(_) => "FileNotFoundError",
        }
    }
}

impl fmt::Display for PreviewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PreviewError::Io(s) => write!(f, "loi vao ra: {s}"),
            PreviewError::Decode(s) => write!(f, "khong doc duoc anh: {s}"),
            PreviewError::Encode(s) => write!(f, "khong ghi duoc anh: {s}"),
            PreviewError::Font(s) => write!(f, "loi font: {s}"),
            PreviewError::Invalid(s) => write!(f, "tham so khong hop le: {s}"),
            PreviewError::NotFound(s) => write!(f, "khong tim thay tep: {s}"),
        }
    }
}

impl std::error::Error for PreviewError {}

/// Duong dan tai nguyen can cho phan ve xem truoc.
#[derive(Clone, Debug)]
pub struct PreviewPaths {
    /// Thu muc `assets` cua app (builtin/, vga_lcd/, gpu/, gpu_side_hd.png).
    pub assets_dir: PathBuf,
    /// Thu muc anh nguoi dung (tuong duong `ui_extras._appdir()`).
    pub thumbs_dir: PathBuf,
    /// Cac thu muc font, tim theo thu tu.
    pub font_dirs: Vec<PathBuf>,
}

impl PreviewPaths {
    pub fn new(
        assets_dir: impl Into<PathBuf>,
        thumbs_dir: impl Into<PathBuf>,
        font_dirs: Vec<PathBuf>,
    ) -> PreviewPaths {
        PreviewPaths {
            assets_dir: assets_dir.into(),
            thumbs_dir: thumbs_dir.into(),
            font_dirs,
        }
    }

    pub(crate) fn builtin_dir(&self) -> PathBuf {
        self.assets_dir.join("builtin")
    }

    pub(crate) fn vga_assets_dir(&self) -> PathBuf {
        self.assets_dir.join("vga_lcd")
    }

    pub(crate) fn gpu_dir(&self) -> PathBuf {
        self.assets_dir.join("gpu")
    }

    pub(crate) fn side_image(&self) -> PathBuf {
        self.assets_dir.join("gpu_side_hd.png")
    }
}

/// Dinh dang ma hoa cua anh tra ve (giong `_encode_img` cua ban Python).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewFormat {
    Jpeg(u8),
    Png,
}

impl PreviewFormat {
    pub fn mime(self) -> &'static str {
        match self {
            PreviewFormat::Jpeg(_) => "image/jpeg",
            PreviewFormat::Png => "image/png",
        }
    }

    pub fn encode(self, image: &pil::Image) -> Result<Vec<u8>, PreviewError> {
        match self {
            PreviewFormat::Jpeg(q) => {
                let rgb = image.convert(pil::Mode::Rgb);
                pil::io::encode_jpeg(&rgb, q).map_err(|e| PreviewError::Encode(e.to_string()))
            }
            PreviewFormat::Png => {
                pil::io::encode_png(image).map_err(|e| PreviewError::Encode(e.to_string()))
            }
        }
    }
}

/// Anh truoc khi ma hoa + dinh dang ma hoa cua ban goc.
#[derive(Clone, Debug)]
pub struct Rendered {
    pub image: pil::Image,
    pub format: PreviewFormat,
}

impl Rendered {
    pub fn new(image: pil::Image, format: PreviewFormat) -> Rendered {
        Rendered { image, format }
    }

    /// Ma hoa ra bytes + MIME (tuong duong `(bytes, mime)` cua `_encode_img`).
    pub fn encode(&self) -> Result<(Vec<u8>, &'static str), PreviewError> {
        let bytes = self.format.encode(&self.image)?;
        Ok((bytes, self.format.mime()))
    }
}

/// Ghep `PreviewError` tu loi anh cua `astryx_render::pil`.
pub(crate) fn pil_err(e: pil::Error) -> PreviewError {
    match e {
        pil::Error::Decode(s) => PreviewError::Decode(s.to_string()),
        pil::Error::Encode(s) => PreviewError::Encode(s.to_string()),
        other => PreviewError::Invalid(other.to_string()),
    }
}

/// Lam tron nhu Python `round(x)` (tie ve so chan).
pub(crate) fn py_round_i64(x: f64) -> i64 {
    if !x.is_finite() {
        return 0;
    }
    let r = x.round_ties_even();
    if r >= i64::MAX as f64 {
        i64::MAX
    } else if r <= i64::MIN as f64 {
        i64::MIN
    } else {
        r as i64
    }
}
