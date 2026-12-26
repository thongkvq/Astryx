//! Trait vao/ra chung. Hanh vi theo hidapi va libusb ma ban Python dang dung.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::{Arc, RwLock};

/// Thiet bi co the ghi. Moi thiet bi co khoa ghi rieng, mac dinh dong.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DeviceKind {
    Turzx,
    MbLcd,
    MbLed,
    RamLed,
    D5Next,
    Leakshield,
    Fan,
    Vga,
}

impl DeviceKind {
    pub const ALL: [DeviceKind; 8] = [
        DeviceKind::Turzx,
        DeviceKind::MbLcd,
        DeviceKind::MbLed,
        DeviceKind::RamLed,
        DeviceKind::D5Next,
        DeviceKind::Leakshield,
        DeviceKind::Fan,
        DeviceKind::Vga,
    ];

    /// Ten dung trong tham so `--allow-write`.
    pub fn key(self) -> &'static str {
        match self {
            DeviceKind::Turzx => "turzx",
            DeviceKind::MbLcd => "mb-lcd",
            DeviceKind::MbLed => "mb-led",
            DeviceKind::RamLed => "ram-led",
            DeviceKind::D5Next => "d5next",
            DeviceKind::Leakshield => "leakshield",
            DeviceKind::Fan => "fan",
            DeviceKind::Vga => "vga",
        }
    }

    pub fn from_key(key: &str) -> Option<DeviceKind> {
        DeviceKind::ALL.into_iter().find(|k| k.key() == key)
    }
}

/// Khoa ghi: ban that hoi khoa nay truoc MOI lan gui byte ra thiet bi.
/// Khong co cach mo tat ca cung luc; phai neu ten tung thiet bi.
#[derive(Clone, Default)]
pub struct WriteGate {
    open: Arc<RwLock<BTreeSet<DeviceKind>>>,
}

impl WriteGate {
    pub fn closed() -> WriteGate {
        WriteGate::default()
    }

    pub fn allow(&self, kind: DeviceKind) {
        if let Ok(mut g) = self.open.write() {
            g.insert(kind);
        }
    }

    pub fn revoke(&self, kind: DeviceKind) {
        if let Ok(mut g) = self.open.write() {
            g.remove(&kind);
        }
    }

    /// Loi khoa (poisoned) coi nhu dang dong.
    pub fn is_open(&self, kind: DeviceKind) -> bool {
        self.open.read().map(|g| g.contains(&kind)).unwrap_or(false)
    }

    pub fn check(&self, kind: DeviceKind) -> Result<(), IoError> {
        if self.is_open(kind) {
            Ok(())
        } else {
            Err(IoError::WriteLocked(kind))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IoError {
    /// Khong thay thiet bi / interface.
    NotFound(String),
    /// Chuong trinh khac dang giu (ACCESS_DENIED, SHARING_VIOLATION).
    Busy(String),
    Timeout,
    /// Thiet bi bi rut hoac handle hong.
    Gone(String),
    /// Khoa ghi cua thiet bi nay dang dong.
    WriteLocked(DeviceKind),
    Other(String),
}

impl fmt::Display for IoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IoError::NotFound(s) | IoError::Busy(s) | IoError::Gone(s) | IoError::Other(s) => {
                f.write_str(s)
            }
            IoError::Timeout => f.write_str("Hết thời gian chờ thiết bị"),
            IoError::WriteLocked(k) => write!(f, "Đang khoá ghi thiết bị {}", k.key()),
        }
    }
}

impl std::error::Error for IoError {}

pub type IoResult<T> = Result<T, IoError>;

/// Mot dong cua `hid.enumerate()`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HidInfo {
    pub path: String,
    pub vid: u16,
    pub pid: u16,
    /// -1 neu duong dan khong co `mi_XX` (nhu hidapi).
    pub interface_number: i32,
    pub usage_page: u16,
    pub usage: u16,
    pub product: String,
    pub serial: String,
}

pub trait HidBus: Send + Sync {
    /// `pid = 0` la moi PID, nhu hidapi. Chi doc, khong gui gi ra thiet bi.
    fn enumerate(&self, vid: u16, pid: u16) -> IoResult<Vec<HidInfo>>;
    /// `kind` quyet dinh khoa ghi nao ap dung cho handle nay.
    fn open(&self, path: &str, kind: DeviceKind) -> IoResult<Box<dyn HidDev>>;
}

pub trait HidDev: Send {
    /// Byte dau la report ID; thieu do dai thi dem 0 cho du OutputReportByteLength.
    fn write(&mut self, data: &[u8]) -> IoResult<usize>;
    /// Het gio tra `Vec` rong (nhu hidapi). Report ID 0 thi bo byte dau.
    fn read(&mut self, max_len: usize, timeout_ms: u32) -> IoResult<Vec<u8>>;
    fn get_feature(&mut self, report_id: u8, len: usize) -> IoResult<Vec<u8>>;
    fn send_feature(&mut self, data: &[u8]) -> IoResult<usize>;
}

pub trait BulkBus: Send + Sync {
    fn open(&self, vid: u16, pid: u16, interface: u8, kind: DeviceKind)
        -> IoResult<Box<dyn BulkDev>>;
}

pub trait BulkDev: Send {
    /// Dia chi endpoint bulk dau tien (OUT, IN) cua interface; None neu khong co.
    fn endpoints(&self) -> (Option<u8>, Option<u8>);
    fn write(&mut self, ep: u8, data: &[u8], timeout_ms: u32) -> IoResult<usize>;
    /// Het gio tra `Err(IoError::Timeout)` (nhu pyusb).
    fn read(&mut self, ep: u8, max_len: usize, timeout_ms: u32) -> IoResult<Vec<u8>>;
}

/// Dong ho; test dung ban gia de khong phai cho that.
pub trait Clock: Send + Sync {
    /// Giay, chi tang.
    fn monotonic(&self) -> f64;
    /// Giay Unix.
    fn wall(&self) -> f64;
    fn sleep(&self, seconds: f64);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn khoa_ghi_mac_dinh_dong_va_mo_rieng_tung_thiet_bi() {
        let gate = WriteGate::closed();
        for k in DeviceKind::ALL {
            assert_eq!(gate.check(k), Err(IoError::WriteLocked(k)));
            assert_eq!(DeviceKind::from_key(k.key()), Some(k));
        }
        let copy = gate.clone();
        gate.allow(DeviceKind::Turzx);
        assert!(copy.is_open(DeviceKind::Turzx));
        assert!(!copy.is_open(DeviceKind::Fan));
        gate.revoke(DeviceKind::Turzx);
        assert!(!copy.is_open(DeviceKind::Turzx));
    }
}
