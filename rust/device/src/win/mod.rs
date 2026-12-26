//! Phan thuan dung chung cho lop Windows + ban that Windows.
//!
//! Cac ham thuan (`mi_from_path`, `path_matches_id`, `pad_report`,
//! `strip_zero_report_id`, `map_win_error`, `parse_guid`) bien dich va test duoc
//! tren moi he dieu hanh. Phan goi Win32 nam sau `cfg(windows)`.

use crate::io::IoError;

/// GUID giao dien WinUSB chung (khong phan biet hoa thuong).
pub const WINUSB_GUID: &str = "dee824ef-729b-4a0e-9c14-b7117d33a817";

#[cfg(windows)]
pub mod hid;
#[cfg(windows)]
pub mod usb;

/// Khoa ghi dung chung cho cac bus that tren Windows (mac dinh dong).
#[cfg(windows)]
pub use hid::write_gate;

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn starts_with_ignore_case(hay: &[u8], at: usize, needle: &[u8]) -> bool {
    if at + needle.len() > hay.len() {
        return false;
    }
    hay[at..at + needle.len()]
        .iter()
        .zip(needle.iter())
        .all(|(a, b)| a.to_ascii_lowercase() == *b)
}

/// Tim `mi_XX` (2 chu so hex) trong duong dan thiet bi; khong co tra `None`.
pub fn mi_from_path(path: &str) -> Option<u8> {
    let bytes = path.as_bytes();
    let mut i = 0usize;
    while i + 5 <= bytes.len() {
        if starts_with_ignore_case(bytes, i, b"mi_") {
            let hi = hex_val(bytes[i + 3]);
            let lo = hex_val(bytes[i + 4]);
            let next_is_hex = bytes.get(i + 5).and_then(|b| hex_val(*b)).is_some();
            if let (Some(hi), Some(lo)) = (hi, lo) {
                if !next_is_hex {
                    return Some((hi << 4) | lo);
                }
            }
        }
        i += 1;
    }
    None
}

/// `HidInfo.interface_number`: so tu `mi_XX`, khong co thi -1 (nhu hidapi).
pub fn hid_interface_number(path: &str) -> i32 {
    match mi_from_path(path) {
        Some(n) => n as i32,
        None => -1,
    }
}

/// Interface USB tu duong dan; khong co `mi_XX` thi coi la interface 0
/// (TURZX 1CBE:0050 khong ghep, duong dan khong co `mi_XX`).
pub fn usb_interface_number(path: &str) -> u8 {
    mi_from_path(path).unwrap_or(0)
}

/// Tim `vid_XXXX` / `pid_YYYY` (khong phan biet hoa thuong) trong duong dan.
fn contains_hex_id(path: &str, key: &[u8; 4], value: u16) -> bool {
    let bytes = path.as_bytes();
    let mut i = 0usize;
    while i + 8 <= bytes.len() {
        if starts_with_ignore_case(bytes, i, key) {
            let next_is_hex = bytes.get(i + 8).and_then(|b| hex_val(*b)).is_some();
            let mut acc: u32 = 0;
            let mut ok = true;
            for k in 0..4 {
                match hex_val(bytes[i + 4 + k]) {
                    Some(v) => acc = (acc << 4) | v as u32,
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok && !next_is_hex && acc == value as u32 {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// Duong dan thiet bi co ca `vid_XXXX` va `pid_YYYY` khong.
pub fn path_matches_id(path: &str, vid: u16, pid: u16) -> bool {
    contains_hex_id(path, b"vid_", vid) && contains_hex_id(path, b"pid_", pid)
}

/// Doi ma loi Win32 (`GetLastError`) sang `IoError`.
///
/// - ACCESS_DENIED (5), SHARING_VIOLATION (32) -> Busy.
/// - DEVICE_NOT_CONNECTED (1167) va cac ma "mat thiet bi" -> Gone.
/// - SEM_TIMEOUT (121), WAIT_TIMEOUT (258) -> Timeout.
pub fn map_win_error(code: u32) -> IoError {
    let msg = format!("Lỗi Windows {code}");
    match code {
        5 | 32 => IoError::Busy(msg),
        2 | 3 | 6 | 31 | 433 | 995 | 1167 | 1617 => IoError::Gone(msg),
        121 | 258 => IoError::Timeout,
        _ => IoError::Other(msg),
    }
}

/// Dem 0 cho du `len` byte; du lieu dai hon thi cat bot (nhu hidapi voi report).
pub fn pad_report(data: &[u8], len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    let n = data.len().min(len);
    out[..n].copy_from_slice(&data[..n]);
    out
}

/// Bo byte report ID 0 o dau (nhu hidapi: report ID 0 thi khong co byte ID).
pub fn strip_zero_report_id(data: &[u8]) -> Vec<u8> {
    match data.first() {
        Some(0) => data[1..].to_vec(),
        _ => data.to_vec(),
    }
}

/// Parse GUID dang `{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}` (dau ngoac tuy chon).
/// Tra ve 128 bit theo thu tu chuoi (dung cho `GUID::from_u128`).
pub fn parse_guid(s: &str) -> Option<u128> {
    let t = s.trim();
    let t = t.strip_prefix('{').unwrap_or(t);
    let t = t.strip_suffix('}').unwrap_or(t);
    let b = t.as_bytes();
    if b.len() != 36 {
        return None;
    }
    let dash_positions = [8usize, 13, 18, 23];
    let mut hex = String::with_capacity(32);
    for (i, ch) in b.iter().enumerate() {
        if dash_positions.contains(&i) {
            if *ch != b'-' {
                return None;
            }
        } else if hex_val(*ch).is_some() {
            hex.push(*ch as char);
        } else {
            return None;
        }
    }
    if hex.len() != 32 {
        return None;
    }
    u128::from_str_radix(&hex, 16).ok()
}
