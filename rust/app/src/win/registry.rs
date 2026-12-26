//! Doc registry Windows (chi doc).
//!
//! Dac ta: `sysinfo.py` (`_reg_value`, `_read_registry_gpus`), `hwinfo_vsb.py`
//! (`read_registry`) va `astryx_api.py` (`get_system_theme`).

use std::ptr;

use windows_sys::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, HKEY, KEY_READ, REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_QWORD, REG_SZ,
    REG_VALUE_TYPE,
};

/// Gioi han kich thuoc mot gia tri registry (byte) de khong cap phat vo han.
const MAX_VALUE_BYTES: u32 = 1024 * 1024;

/// Thu muc goc cua khoa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegRoot {
    LocalMachine,
    CurrentUser,
}

impl RegRoot {
    fn hkey(self) -> HKEY {
        match self {
            RegRoot::LocalMachine => HKEY_LOCAL_MACHINE,
            RegRoot::CurrentUser => HKEY_CURRENT_USER,
        }
    }
}

/// Du lieu tho cua mot gia tri registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegData {
    String(String),
    Dword(u32),
    Qword(u64),
    Binary(Vec<u8>),
    Other(u32, Vec<u8>),
}

#[repr(transparent)]
struct RegKey {
    handle: HKEY,
}

const _: () = assert!(core::mem::size_of::<RegKey>() == core::mem::size_of::<HKEY>());

fn close_reg_key(handle: HKEY) {
    // An toan: handle lay tu RegOpenKeyExW thanh cong va chi dong mot lan trong Drop.
    unsafe {
        RegCloseKey(handle);
    }
}

impl Drop for RegKey {
    fn drop(&mut self) {
        close_reg_key(self.handle);
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Mo khoa con duoi mot handle da co. Handle cha phai con song trong suot lenh goi.
fn open_subkey_handle(parent: HKEY, subkey: &str) -> Option<RegKey> {
    let wide = to_wide(subkey);
    let mut handle: HKEY = ptr::null_mut();
    // An toan: parent la handle dang mo (hoac root hang so), wide ket thuc NUL, handle la bien cuc bo.
    let rc = unsafe { RegOpenKeyExW(parent, wide.as_ptr(), 0, KEY_READ, &mut handle) };
    if rc == ERROR_SUCCESS {
        Some(RegKey { handle })
    } else {
        None
    }
}

fn reg_open_key(root: RegRoot, subkey: &str) -> Option<RegKey> {
    open_subkey_handle(root.hkey(), subkey)
}

fn reg_open_subkey(parent: &RegKey, subkey: &str) -> Option<RegKey> {
    open_subkey_handle(parent.handle, subkey)
}

/// Doc mot gia tri registry, tra du lieu da giai ma theo loai.
fn query_raw(key: &RegKey, value_name: &str) -> Option<RegData> {
    let wide = to_wide(value_name);
    let mut value_type: REG_VALUE_TYPE = 0;
    let mut size: u32 = 0;
    // An toan: key.handle dang mo; wide ket thuc NUL; con tro rong lay kich thuoc/type la hop le.
    let rc = unsafe {
        RegQueryValueExW(
            key.handle,
            wide.as_ptr(),
            ptr::null(),
            &mut value_type,
            ptr::null_mut(),
            &mut size,
        )
    };
    if rc != ERROR_SUCCESS {
        return None;
    }
    if size > MAX_VALUE_BYTES {
        return None;
    }

    let mut data: Vec<u8> = vec![0u8; size as usize];
    let mut size2: u32 = size;
    let data_ptr = if data.is_empty() {
        ptr::null_mut()
    } else {
        data.as_mut_ptr()
    };
    let mut value_type2: REG_VALUE_TYPE = value_type;
    // An toan: data co dung size2 byte; API chi ghi trong gioi han size2; key.handle dang mo.
    let rc = unsafe {
        RegQueryValueExW(
            key.handle,
            wide.as_ptr(),
            ptr::null(),
            &mut value_type2,
            data_ptr,
            &mut size2,
        )
    };
    if rc != ERROR_SUCCESS {
        return None;
    }
    // Kiem do dai truoc khi doc/cat buf.
    if size2 as usize > data.len() {
        return None;
    }
    data.truncate(size2 as usize);

    match value_type2 {
        REG_SZ | REG_EXPAND_SZ => Some(RegData::String(decode_utf16(&data))),
        REG_DWORD => {
            if data.len() < 4 {
                return None;
            }
            let mut b = [0u8; 4];
            b.copy_from_slice(&data[..4]);
            Some(RegData::Dword(u32::from_le_bytes(b)))
        }
        REG_QWORD => {
            if data.len() < 8 {
                return None;
            }
            let mut b = [0u8; 8];
            b.copy_from_slice(&data[..8]);
            Some(RegData::Qword(u64::from_le_bytes(b)))
        }
        REG_BINARY => Some(RegData::Binary(data)),
        other => Some(RegData::Other(other, data)),
    }
}

/// UTF-16LE, cat tai NUL dau, giai ma lossy. Khong expand bien moi truong.
fn decode_utf16(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

/// Doc mot gia tri registry bat ky.
pub fn query_value(root: RegRoot, subkey: &str, value_name: &str) -> Option<RegData> {
    let key = reg_open_key(root, subkey)?;
    query_raw(&key, value_name)
}

/// Chi tra khi gia tri la chuoi (REG_SZ/REG_EXPAND_SZ).
pub fn query_string(root: RegRoot, subkey: &str, value_name: &str) -> Option<String> {
    match query_value(root, subkey, value_name)? {
        RegData::String(s) => Some(s),
        _ => None,
    }
}

/// Chi tra DWORD, hoac BINARY du 4 byte (doc little endian).
pub fn query_u32(root: RegRoot, subkey: &str, value_name: &str) -> Option<u32> {
    match query_value(root, subkey, value_name)? {
        RegData::Dword(v) => Some(v),
        RegData::Binary(b) if b.len() >= 4 => {
            let mut a = [0u8; 4];
            a.copy_from_slice(&b[..4]);
            Some(u32::from_le_bytes(a))
        }
        _ => None,
    }
}

/// Chi tra QWORD, hoac BINARY du 8 byte (doc little endian).
pub fn query_u64(root: RegRoot, subkey: &str, value_name: &str) -> Option<u64> {
    match query_value(root, subkey, value_name)? {
        RegData::Qword(v) => Some(v),
        RegData::Binary(b) if b.len() >= 8 => {
            let mut a = [0u8; 8];
            a.copy_from_slice(&b[..8]);
            Some(u64::from_le_bytes(a))
        }
        _ => None,
    }
}

/// Khoa ton tai (mo duoc bang KEY_READ) hay khong.
pub fn key_exists(root: RegRoot, subkey: &str) -> bool {
    reg_open_key(root, subkey).is_some()
}

/// Khoa VSB cua HWiNFO64.
pub const VSB_KEY: &str = r"Software\HWiNFO64\VSB";

/// So index lien tiep khong co Sensor thi coi nhu het.
pub const MAX_GAP: u32 = 64;

/// Mot dong cam bien HWiNFO doc tu registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HwinfoRow {
    pub index: u32,
    pub sensor: String,
    pub label: Option<String>,
    pub value: Option<String>,
    pub value_raw: Option<String>,
}

impl HwinfoRow {
    /// Giong thu tu khoa dict Python: index, sensor, label, value, value_raw.
    pub fn to_json(&self) -> serde_json::Value {
        let mut m = serde_json::Map::new();
        m.insert("index".to_string(), serde_json::Value::from(self.index));
        m.insert(
            "sensor".to_string(),
            serde_json::Value::String(self.sensor.clone()),
        );
        m.insert("label".to_string(), opt_string_json(&self.label));
        m.insert("value".to_string(), opt_string_json(&self.value));
        m.insert("value_raw".to_string(), opt_string_json(&self.value_raw));
        serde_json::Value::Object(m)
    }
}

fn opt_string_json(v: &Option<String>) -> serde_json::Value {
    match v {
        Some(s) => serde_json::Value::String(s.clone()),
        None => serde_json::Value::Null,
    }
}

/// Chuyen gia tri registry thanh chuoi kieu `str(value)` Python cho kieu so.
/// Binary/Other tra None (khac Python: Python se giu bytes; o day bo qua).
fn reg_data_to_str(data: &RegData) -> Option<String> {
    match data {
        RegData::String(s) => Some(s.clone()),
        RegData::Dword(v) => Some(v.to_string()),
        RegData::Qword(v) => Some(v.to_string()),
        RegData::Binary(_) | RegData::Other(_, _) => None,
    }
}

fn hwinfo_string(key: &RegKey, name: &str) -> Option<String> {
    query_raw(key, name).and_then(|d| reg_data_to_str(&d))
}

/// Doc toan bo dong VSB tu HKCU\Software\HWiNFO64\VSB.
pub fn read_hwinfo_vsb() -> Vec<HwinfoRow> {
    read_hwinfo_vsb_key(VSB_KEY)
}

/// Doc toan bo dong VSB tu HKCU\<key_path>. Loi mo khoa -> vec rong.
pub fn read_hwinfo_vsb_key(key_path: &str) -> Vec<HwinfoRow> {
    let Some(key) = reg_open_key(RegRoot::CurrentUser, key_path) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    let mut index: u32 = 0;
    let mut gap: u32 = 0;
    while gap < MAX_GAP {
        let sensor_key = format!("Sensor{index}");
        let sensor = hwinfo_string(&key, &sensor_key);
        let Some(sensor) = sensor else {
            gap += 1;
            let Some(next) = index.checked_add(1) else {
                break;
            };
            index = next;
            continue;
        };
        gap = 0;
        let label = hwinfo_string(&key, &format!("Label{index}"));
        let value = hwinfo_string(&key, &format!("Value{index}"));
        let value_raw = hwinfo_string(&key, &format!("ValueRaw{index}"));
        rows.push(HwinfoRow {
            index,
            sensor,
            label,
            value,
            value_raw,
        });
        let Some(next) = index.checked_add(1) else {
            break;
        };
        index = next;
    }
    rows
}

/// Mot GPU doc tu registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuRegEntry {
    pub name: String,
    pub bytes: Option<u64>,
}

impl GpuRegEntry {
    pub fn to_json(&self) -> serde_json::Value {
        let mut m = serde_json::Map::new();
        m.insert(
            "name".to_string(),
            serde_json::Value::String(self.name.clone()),
        );
        m.insert(
            "bytes".to_string(),
            match self.bytes {
                Some(v) => serde_json::Value::from(v),
                None => serde_json::Value::Null,
            },
        );
        serde_json::Value::Object(m)
    }
}

fn clean_text(v: &str) -> Option<String> {
    let mut out = String::new();
    let mut pending_space = false;
    for ch in v.chars() {
        let ch = if ch == '\u{a0}' { ' ' } else { ch };
        if ch.is_whitespace() {
            pending_space = !out.is_empty();
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(ch);
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Subkey ten dung 4 chu so ASCII (giong `re.fullmatch(r"\d{4}")`).
fn is_four_digits(name: &str) -> bool {
    name.len() == 4 && name.bytes().all(|b| b.is_ascii_digit())
}

enum SubkeyResult {
    Name(String),
    NoMore,
    Error,
}

fn enum_subkey(parent: &RegKey, index: u32) -> SubkeyResult {
    let mut buf = vec![0u16; 256];
    let mut len = buf.len() as u32;
    // An toan: buf co 256 phan tu; lpcchname la kich thuoc buf; handle cha dang mo.
    let rc = unsafe {
        RegEnumKeyExW(
            parent.handle,
            index,
            buf.as_mut_ptr(),
            &mut len,
            ptr::null(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    if rc == ERROR_NO_MORE_ITEMS {
        return SubkeyResult::NoMore;
    }
    if rc != ERROR_SUCCESS {
        return SubkeyResult::Error;
    }
    // Kiem do dai truoc khi doc buf.
    if len as usize > buf.len() {
        return SubkeyResult::Error;
    }
    SubkeyResult::Name(String::from_utf16_lossy(&buf[..len as usize]))
}

/// Logic `_reg_value` cua ban Python: Binary >=8 byte -> u64 LE, >=4 -> u32 LE;
/// so > 0; String parseInt > 0.
fn reg_value_memory(data: &RegData) -> Option<u64> {
    match data {
        RegData::Binary(b) => {
            if b.len() >= 8 {
                let mut a = [0u8; 8];
                a.copy_from_slice(&b[..8]);
                let v = u64::from_le_bytes(a);
                if v > 0 {
                    Some(v)
                } else {
                    None
                }
            } else if b.len() >= 4 {
                let mut a = [0u8; 4];
                a.copy_from_slice(&b[..4]);
                let v = u32::from_le_bytes(a) as u64;
                if v > 0 {
                    Some(v)
                } else {
                    None
                }
            } else {
                None
            }
        }
        RegData::Dword(v) => {
            if *v > 0 {
                Some(*v as u64)
            } else {
                None
            }
        }
        RegData::Qword(v) => {
            if *v > 0 {
                Some(*v)
            } else {
                None
            }
        }
        RegData::String(s) => match s.trim().parse::<u64>() {
            Ok(v) if v > 0 => Some(v),
            _ => None,
        },
        RegData::Other(_, _) => None,
    }
}

const GPU_CLASS_KEY: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";

/// Cac GPU trong registry (DriverDesc + VRAM), theo thu tu duyet subkey.
pub fn read_registry_gpus() -> Vec<GpuRegEntry> {
    let Some(root_key) = reg_open_key(RegRoot::LocalMachine, GPU_CLASS_KEY) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut index: u32 = 0;
    loop {
        let name = match enum_subkey(&root_key, index) {
            SubkeyResult::Name(n) => n,
            SubkeyResult::NoMore => break,
            SubkeyResult::Error => {
                // Giong Python: loi mot index thi bo qua index do va tiep.
                let Some(next) = index.checked_add(1) else {
                    break;
                };
                index = next;
                continue;
            }
        };
        let Some(next) = index.checked_add(1) else {
            break;
        };
        index = next;

        if !is_four_digits(&name) {
            continue;
        }
        let Some(sub) = reg_open_subkey(&root_key, &name) else {
            continue;
        };
        let Some(desc_raw) = query_raw(&sub, "DriverDesc").and_then(|d| reg_data_to_str(&d)) else {
            continue;
        };
        let Some(desc) = clean_text(&desc_raw) else {
            continue;
        };
        if desc.to_lowercase().contains("microsoft basic") {
            continue;
        }
        let vram = match query_raw(&sub, "HardwareInformation.qwMemorySize")
            .and_then(|d| reg_value_memory(&d))
        {
            Some(v) => Some(v),
            None => query_raw(&sub, "HardwareInformation.MemorySize")
                .and_then(|d| reg_value_memory(&d)),
        };
        out.push(GpuRegEntry {
            name: desc,
            bytes: vram,
        });
    }
    out
}

/// AppsUseLightTheme (DWORD) == 1. Thieu/loi -> None.
pub fn apps_use_light_theme() -> Option<bool> {
    let v = query_u32(
        RegRoot::CurrentUser,
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "AppsUseLightTheme",
    )?;
    Some(v == 1)
}

/// "light" hoac "dark"; thieu/loi -> "dark" nhu `get_system_theme`.
pub fn system_theme() -> &'static str {
    if apps_use_light_theme() == Some(true) {
        "light"
    } else {
        "dark"
    }
}
