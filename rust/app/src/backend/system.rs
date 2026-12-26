//! Tien ich he thong cho Controller: duong dan, doc/ghi cau hinh, nhat ky, cache sysinfo.
//! Khong bao gio ghi vao `%APPDATA%/RogLcdStudio`.

use super::{Inner, MAX_LOGS};
use astryx_core::config::{self, Store};
use serde_json::Value;
use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Thoi diem hien tai (giay ke tu 1970) theo dong ho he thong.
pub fn wall_now() -> f64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs_f64(),
        Err(_) => 0.0,
    }
}

/// Gio:phut:giay va ngay thang de ghi nhat ky.
/// Tren Windows lay gio dia phuong (giong `time.strftime`); noi khac lay UTC.
pub fn time_parts(now: f64) -> (String, String) {
    #[cfg(windows)]
    {
        let _ = now;
        use windows_sys::Win32::System::SystemInformation::GetLocalTime;
        let mut st = windows_sys::Win32::Foundation::SYSTEMTIME::default();
        // An toan: st la struct da cap phat; GetLocalTime chi ghi vao do.
        unsafe {
            GetLocalTime(&mut st);
        }
        let hms = format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond);
        let date = format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay);
        return (hms, date);
    }
    #[cfg(not(windows))]
    {
        let secs = if now.is_finite() && now >= 0.0 {
            now as i64
        } else {
            0
        };
        let day = secs.div_euclid(86_400);
        let sod = secs.rem_euclid(86_400);
        let (y, m, d) = civil_from_days(day);
        let hms = format!(
            "{:02}:{:02}:{:02}",
            sod / 3600,
            (sod % 3600) / 60,
            sod % 60
        );
        let date = format!("{y:04}-{m:02}-{d:02}");
        (hms, date)
    }
}

/// Ngay tu so ngay ke tu 1970-01-01 (thuat toan civil_from_days cua Howard Hinnant).
#[cfg(not(windows))]
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

/// Doc `VERSION` canh app (bo BOM, cat khoang trang); thieu thi `0.0.0`.
pub fn read_version(root: &Path) -> String {
    let text = match fs::read_to_string(root.join("VERSION")) {
        Ok(t) => t,
        Err(_) => return "0.0.0".to_string(),
    };
    let text = text.trim_start_matches('\u{feff}').trim();
    if text.is_empty() {
        "0.0.0".to_string()
    } else {
        text.to_string()
    }
}

/// Thu muc du lieu rieng cua ban Rust (`%APPDATA%/Astryx-rs`).
pub fn default_data_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.is_empty() {
            return PathBuf::from(appdata).join("Astryx-rs");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home).join(".config").join("astryx-rs");
        }
    }
    std::env::temp_dir().join("astryx-rs")
}

/// Duong dan cau hinh cu cua ban Python (`%APPDATA%/RogLcdStudio/config.json`).
/// Chi doc mot lan khi chua co cau hinh rieng; khong bao gio ghi.
pub fn default_legacy_config() -> Option<PathBuf> {
    let appdata = std::env::var("APPDATA").ok()?;
    if appdata.is_empty() {
        return None;
    }
    Some(
        PathBuf::from(appdata)
            .join("RogLcdStudio")
            .join("config.json"),
    )
}

/// Nap cau hinh: uu tien `data_dir/config.json`; chua co thi doc cau hinh Python dung mot lan.
/// Tra ve `Store` (cfg + applied) da goi `init_cfg`.
pub fn load_store(data_dir: &Path, legacy: Option<&Path>) -> Result<Store, String> {
    let own = data_dir.join("config.json");
    let chosen = if own.is_file() {
        own
    } else if let Some(p) = legacy {
        if p.is_file() {
            p.to_path_buf()
        } else {
            own
        }
    } else {
        own
    };
    let cfg = config::load_config(&chosen).map_err(|e| format!("{}: {}", e.kind, e.msg))?;
    Store::new(cfg).map_err(|e| format!("{}: {}", e.kind, e.msg))
}

/// Ghi cau hinh (chi ban da ap dung cho cac nhom nhap) vao `data_dir/config.json`.
pub fn save_store(store: &Store, data_dir: &Path) -> Result<(), String> {
    if let Err(e) = fs::create_dir_all(data_dir) {
        return Err(format!("Không tạo được thư mục dữ liệu: {e}"));
    }
    let persisted = store
        .persisted()
        .map_err(|e| format!("{}: {}", e.kind, e.msg))?;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let temp = data_dir.join(format!(
        "config-{}-{}.tmp",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    let result = config::save_config(&persisted, &temp)
        .map_err(|e| format!("{}: {}", e.kind, e.msg))
        .and_then(|()| {
            fs::rename(&temp, data_dir.join("config.json"))
                .map_err(|e| format!("Không thay được tệp cấu hình: {e}"))
        });
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

/// Cache `sysinfo.json` trong thu muc du lieu rieng (khong doc/ghi thu muc Python).
pub fn load_sysinfo_cache(data_dir: &Path) -> Option<Value> {
    let text = fs::read_to_string(data_dir.join("sysinfo.json")).ok()?;
    let data: Value = serde_json::from_str(&text).ok()?;
    let obj = data.as_object()?;
    let any = ["cpu", "board", "ram", "gpu", "displays", "ts"]
        .iter()
        .any(|k| obj.contains_key(*k));
    if any {
        Some(data)
    } else {
        None
    }
}

/// Ghi cache sysinfo (tmp roi doi ten); loi bi nuot nhu ban Python.
pub fn save_sysinfo_cache(data_dir: &Path, info: &Value) -> bool {
    if !info.is_object() {
        return false;
    }
    if fs::create_dir_all(data_dir).is_err() {
        return false;
    }
    let path = data_dir.join("sysinfo.json");
    let tmp = data_dir.join("sysinfo.json.tmp");
    if config::save_config(info, &tmp).is_err() {
        let _ = fs::remove_file(&tmp);
        return false;
    }
    match fs::rename(&tmp, &path) {
        Ok(()) => true,
        Err(_) => {
            let _ = fs::remove_file(&tmp);
            false
        }
    }
}

/// Them mot dong nhat ky: giu 160 dong trong RAM va ghi file (cat con nua sau khi > 1 MB).
pub(crate) fn push_log(inner: &mut Inner, msg: &str, now: f64) {
    let (hms, date) = time_parts(now);
    let line = format!("[{hms}] {msg}");
    while inner.logs.len() >= MAX_LOGS {
        inner.logs.pop_front();
    }
    inner.logs.push_back(line.clone());
    let Some(path) = inner.log_file.clone() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    if size > 1_000_000 {
        // Giu nua sau cua file (giong ban goc: doc chuoi utf-8 errors=replace, lay 400000 ky tu cuoi)
        if let Ok(raw) = fs::read(&path) {
            let text = String::from_utf8_lossy(&raw);
            let total = text.chars().count();
            let tail: String = if total > 400_000 {
                text.chars().skip(total - 400_000).collect()
            } else {
                text.to_string()
            };
            if let Ok(mut f) = OpenOptions::new().write(true).truncate(true).create(true).open(&path) {
                let _ = f.write_all(tail.as_bytes());
            }
        }
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{date} {line}");
    }
}

/// Bo sung `logs` rong cho `VecDeque` (dung lúc khởi tạo).
pub fn empty_logs() -> VecDeque<String> {
    VecDeque::new()
}

/// Do lech gio dia phuong so voi UTC (giay) tai thoi diem goi.
/// Tren Windows so GetLocalTime/GetSystemTime; noi khac tra 0 (UTC, giong test).
#[cfg(windows)]
pub fn local_tz_offset_secs() -> i64 {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
    fn to_secs(st: &SYSTEMTIME) -> i64 {
        let y = st.wYear as i64;
        let m = st.wMonth as i64;
        let d = st.wDay as i64;
        // days_from_civil (Howard Hinnant)
        let y2 = if m <= 2 { y - 1 } else { y };
        let era = if y2 >= 0 { y2 } else { y2 - 399 } / 400;
        let yoe = y2 - era * 400;
        let mp = if m > 2 { m - 3 } else { m + 9 };
        let doy = (153 * mp + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        let days = era * 146_097 + doe - 719_468;
        days * 86_400
            + st.wHour as i64 * 3600
            + st.wMinute as i64 * 60
            + st.wSecond as i64
    }
    let mut utc = SYSTEMTIME::default();
    let mut loc = SYSTEMTIME::default();
    // An toan: hai struct da cap phat; hai ham chi ghi vao con tro.
    unsafe {
        GetSystemTime(&mut utc);
        GetLocalTime(&mut loc);
    }
    to_secs(&loc) - to_secs(&utc)
}

#[cfg(not(windows))]
pub fn local_tz_offset_secs() -> i64 {
    0
}
