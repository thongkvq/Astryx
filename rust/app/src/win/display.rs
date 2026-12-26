//! Thong tin man hinh Windows (chi doc).
//!
//! Dac ta: `sysinfo.py` (`_query_display_config`, `_fallback_display`, `_clean_text`).

use std::ptr;

use windows_sys::Win32::Devices::Display::{
    DisplayConfigGetDeviceInfo, QueryDisplayConfig, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SOURCE_MODE, DISPLAYCONFIG_TARGET_DEVICE_NAME, QDC_ONLY_ACTIVE_PATHS,
};
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplaySettingsW, DEVMODEW, ENUM_CURRENT_SETTINGS,
};

/// Gioi han so path/mode de tranh cap phat khong lo.
const MAX_PATHS: u32 = 1024;
const MAX_MODES: u32 = 8192;

// Kiem kich thuoc cua cac cau truc Windows dang dung (layout Windows, khong phai
// layout sai cua ban Python; xem chu thich o source_mode).
const _: () = assert!(core::mem::size_of::<DISPLAYCONFIG_SOURCE_MODE>() == 20);
const _: () = assert!(core::mem::size_of::<DISPLAYCONFIG_MODE_INFO>() == 64);
const _: () = assert!(core::mem::size_of::<DISPLAYCONFIG_PATH_INFO>() == 72);
const _: () = assert!(core::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() == 420);
const _: () = assert!(core::mem::size_of::<DEVMODEW>() == 220);

/// Mot man hinh tra ve cho API/JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayRecord {
    pub name: Option<String>,
    pub w: Option<u32>,
    pub h: Option<u32>,
    pub hz: Option<u32>,
    pub inch: Option<i64>,
    pub primary: bool,
    /// query: Some (co the rong ""); fallback: None.
    pub device_path: Option<String>,
}

impl DisplayRecord {
    /// Thu tu khoa: name, w, h, hz, inch, primary, device_path (chi khi Some).
    pub fn to_json(&self) -> serde_json::Value {
        let mut m = serde_json::Map::new();
        m.insert("name".to_string(), opt_string_json(&self.name));
        m.insert(
            "w".to_string(),
            match self.w {
                Some(v) => serde_json::Value::from(v),
                None => serde_json::Value::Null,
            },
        );
        m.insert(
            "h".to_string(),
            match self.h {
                Some(v) => serde_json::Value::from(v),
                None => serde_json::Value::Null,
            },
        );
        m.insert(
            "hz".to_string(),
            match self.hz {
                Some(v) => serde_json::Value::from(v),
                None => serde_json::Value::Null,
            },
        );
        m.insert(
            "inch".to_string(),
            match self.inch {
                Some(v) => serde_json::Value::from(v),
                None => serde_json::Value::Null,
            },
        );
        m.insert("primary".to_string(), serde_json::Value::Bool(self.primary));
        if let Some(p) = &self.device_path {
            m.insert(
                "device_path".to_string(),
                serde_json::Value::String(p.clone()),
            );
        }
        serde_json::Value::Object(m)
    }
}

fn opt_string_json(v: &Option<String>) -> serde_json::Value {
    match v {
        Some(s) => serde_json::Value::String(s.clone()),
        None => serde_json::Value::Null,
    }
}

/// Ban ghi monitor tu WMI (dung cho fallback).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorRecord {
    pub instance: Option<String>,
    pub name: Option<String>,
    pub inch: Option<i64>,
}

/// Giong `_clean_text`: NBSP thanh space, gom khoang trang, trim; rong -> None.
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

/// UTF-16 NUL-terminated -> String (cat tai NUL dau, giai ma lossy).
fn utf16_cstr(buf: &[u16]) -> String {
    let end = buf.iter().position(|&u| u == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Chi so mode source trong `sourceInfo.modeInfoIdx`.
fn source_mode_index(path: &DISPLAYCONFIG_PATH_INFO) -> u32 {
    // An toan: union DISPLAYCONFIG_PATH_SOURCE_INFO_0 luon co modeInfoIdx; path lay tu API.
    unsafe { path.sourceInfo.Anonymous.modeInfoIdx }
}

/// Lay source mode neu mode info dung la SOURCE_MODE.
fn source_mode(mode: &DISPLAYCONFIG_MODE_INFO) -> Option<DISPLAYCONFIG_SOURCE_MODE> {
    if mode.infoType != DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE {
        return None;
    }
    // An toan: infoType == SOURCE_MODE nghia la union dang chua sourceMode.
    Some(unsafe { mode.Anonymous.sourceMode })
}

/// Lam tron nua ve chan giong `int(round(num / den))` cua Python, tinh tren so huu ty.
fn round_half_even(num: u32, den: u32) -> u32 {
    if den == 0 {
        return 0;
    }
    let n = num as u64;
    let d = den as u64;
    let q = n / d;
    let r = n % d;
    let twice = r * 2;
    let result = if twice < d {
        q
    } else if twice > d {
        q + 1
    } else if q % 2 == 0 {
        q
    } else {
        q + 1
    };
    result as u32
}

/// Lay ten thanh lich va device path cua target.
fn target_name_and_path(path: &DISPLAYCONFIG_PATH_INFO) -> (Option<String>, String) {
    let mut dn = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
    dn.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
    dn.header.size = core::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
    dn.header.adapterId = path.targetInfo.adapterId;
    dn.header.id = path.targetInfo.id;
    // An toan: dn la DISPLAYCONFIG_TARGET_DEVICE_NAME day du, header type/size/adapterId/id da dat.
    let rc = unsafe { DisplayConfigGetDeviceInfo(&mut dn.header) };
    if rc != 0 {
        return (None, String::new());
    }
    let name = clean_text(&utf16_cstr(&dn.monitorFriendlyDeviceName));
    let devpath = utf16_cstr(&dn.monitorDevicePath);
    (name, devpath)
}

/// Giong `_query_display_config`: QueryDisplayConfig + DisplayConfigGetDeviceInfo.
pub fn query_display_config() -> Option<Vec<DisplayRecord>> {
    let mut npath: u32 = 0;
    let mut nmode: u32 = 0;
    // An toan: lan goi lay kich thuoc voi mang rong; npath/nmode la bien cuc bo.
    unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut npath,
            ptr::null_mut(),
            &mut nmode,
            ptr::null_mut(),
            ptr::null_mut(),
        );
    }
    if npath == 0 {
        return Some(Vec::new());
    }
    if npath > MAX_PATHS || nmode > MAX_MODES {
        return None;
    }

    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); npath as usize];
    let mode_cap = nmode.max(1) as usize;
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_cap];
    let mut npath2: u32 = npath;
    let mut nmode2: u32 = nmode;
    // An toan: paths/modes co dung kich thuoc npath/nmode2; API chi ghi trong gioi han nay.
    let rc = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut npath2,
            paths.as_mut_ptr(),
            &mut nmode2,
            modes.as_mut_ptr(),
            ptr::null_mut(),
        )
    };
    if rc != ERROR_SUCCESS {
        return None;
    }

    let path_count = (npath2 as usize).min(paths.len());
    let mode_count = (nmode2 as usize).min(modes.len());
    let mut out = Vec::with_capacity(path_count);
    for path in &paths[..path_count] {
        let src_idx = source_mode_index(path);
        let mut x: Option<i32> = None;
        let mut y: Option<i32> = None;
        let mut w: Option<u32> = None;
        let mut h: Option<u32> = None;
        if src_idx != u32::MAX && (src_idx as usize) < mode_count {
            // Ghi chu: ban Python khai bao _SOURCE_MODE sai thu tu field
            // (position truoc width/height/pixelFormat) so voi layout that cua Windows
            // (width, height, pixelFormat, position). O day dung struct Windows qua
            // DISPLAYCONFIG_SOURCE_MODE va doc field width/height/position dung.
            if let Some(sm) = source_mode(&modes[src_idx as usize]) {
                x = Some(sm.position.x);
                y = Some(sm.position.y);
                w = Some(sm.width);
                h = Some(sm.height);
            }
        }
        let num = path.targetInfo.refreshRate.Numerator;
        let den = path.targetInfo.refreshRate.Denominator;
        let hz = if den > 0 && num > 0 {
            Some(round_half_even(num, den))
        } else {
            None
        };
        let (name, devpath) = target_name_and_path(path);
        let primary = x == Some(0) && y == Some(0);
        out.push(DisplayRecord {
            name,
            w: w.filter(|&v| v != 0),
            h: h.filter(|&v| v != 0),
            hz,
            inch: None,
            primary,
            device_path: Some(devpath),
        });
    }
    if !out.is_empty() && !out.iter().any(|r| r.primary) {
        if let Some(first) = out.first_mut() {
            first.primary = true;
        }
    }
    Some(out)
}

/// Giong `_fallback_display`: EnumDisplaySettingsW + ten/inch tu monitor WMI.
pub fn fallback_display(records: &[MonitorRecord]) -> Vec<DisplayRecord> {
    let mut dm = DEVMODEW::default();
    dm.dmSize = core::mem::size_of::<DEVMODEW>() as u16;
    // An toan: dm la DEVMODEW hop le, dmSize da dat; API chi ghi vao dm.
    let ok = unsafe { EnumDisplaySettingsW(ptr::null(), ENUM_CURRENT_SETTINGS, &mut dm) };
    let (w, h, hz) = if ok != 0 {
        let w = if dm.dmPelsWidth != 0 {
            Some(dm.dmPelsWidth)
        } else {
            None
        };
        let h = if dm.dmPelsHeight != 0 {
            Some(dm.dmPelsHeight)
        } else {
            None
        };
        let hz = if dm.dmDisplayFrequency != 0 {
            Some(dm.dmDisplayFrequency)
        } else {
            None
        };
        (w, h, hz)
    } else {
        (None, None, None)
    };
    let name = records.first().and_then(|r| r.name.clone());
    let inch = records.first().and_then(|r| r.inch);
    if name.is_none() && w.is_none() && h.is_none() && hz.is_none() {
        return Vec::new();
    }
    vec![DisplayRecord {
        name,
        w,
        h,
        hz,
        inch,
        primary: true,
        device_path: None,
    }]
}
