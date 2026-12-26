//! D5 NEXT va LEAKSHIELD (Aqua Computer HID 0C70:F00E / 0C70:F014).
//!
//! Chuyen lop ghi `AquaManager` (aqua_ctl.py 718-1138) va hai bo doc input
//! report `D5NextReader` / `LeakshieldReader` (aqua_d5next.py 116-268,
//! aqua_leakshield.py 110-262) sang Rust. Phan kiem tra/ma hoa/giai ma dung
//! `astryx_core::aqua`.
//!
//! Ghi thiet bi:
//! - moi thao tac ghi mo handle rieng, doc cau hinh (dung co + CRC) truoc;
//! - chua co ban sao luu thi tao mot lan, khong bao gio ghi de; loi khi tao
//!   ban sao luu thi dung, khong gui byte nao ra thiet bi;
//! - LEAKSHIELD chi duoc ghi vung den/RGB (+ CRC), lop chan cuoi ngay truoc
//!   `send_feature` tu choi neu co byte ngoai vung do bi doi.
//! - khoa ghi theo tung thiet bi (`DeviceKind::D5Next`, `DeviceKind::Leakshield`)
//!   do `HidDev` kiem tra; `WriteLocked` duoc tra thang ra ngoai.

use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, UNIX_EPOCH};

use astryx_core::aqua as core_aqua;
use serde_json::{Map, Value};

use crate::io::{Clock, DeviceKind, HidBus, HidDev, HidInfo, IoError};

// ---------------------------------------------------------------- hang so --

const VID: u16 = 0x0C70;
const D5_PID: u16 = 0xF00E;
const LEAK_PID: u16 = 0xF014;
const BACKUP_SUBDIR: &str = "aqua_backup";

const READ_DELAYS: [f64; 4] = [0.1, 0.2, 0.3, 0.4];
const SETTLE: f64 = 0.2;

const READ_TIMEOUT_MS: u32 = 1100;
const READ_WAIT_SECS: f64 = 1.0;
const RETRY_WAIT_SECS: f64 = 5.0;

// ---------------------------------------------------------------- tien ich --

fn error_dict(msg: &str) -> Value {
    let mut m = Map::new();
    m.insert("ok".to_string(), Value::Bool(false));
    m.insert("error".to_string(), Value::String(msg.to_string()));
    Value::Object(m)
}

fn non_null_str(v: &Value) -> Option<&str> {
    match v {
        Value::String(s) => Some(s.as_str()),
        _ => None,
    }
}

/// "d5" / "leak" tu tham so nguoi dung; gia tri khac (ke ca khong phai chuoi)
/// tra None.
fn dev_id(device: &Value) -> Option<&'static str> {
    match non_null_str(device) {
        Some("d5") => Some("d5"),
        Some("leak") => Some("leak"),
        _ => None,
    }
}

fn dev_name(dev: &str) -> &'static str {
    core_aqua::ctl::dev_name(dev).unwrap_or("")
}

fn dev_pid(dev: &str) -> u16 {
    if dev == "d5" {
        D5_PID
    } else {
        LEAK_PID
    }
}

fn dev_kind(dev: &str) -> DeviceKind {
    if dev == "d5" {
        DeviceKind::D5Next
    } else {
        DeviceKind::Leakshield
    }
}

fn dev_len(dev: &str) -> Option<usize> {
    core_aqua::ctl::cfg_len(dev)
}

fn dev_backup_name(dev: &str) -> Option<&'static str> {
    core_aqua::ctl::backup_name(dev)
}

fn hid_rank(d: &HidInfo) -> u8 {
    let iface = d.interface_number == core_aqua::ctl::INTERFACE as i32;
    let page = d.usage_page == core_aqua::ctl::USAGE_PAGE;
    if iface && page {
        0
    } else if iface {
        1
    } else if page {
        2
    } else {
        3
    }
}

fn lock_or_recover<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Dinh dang loi OS giong `str(e)` cua Python OSError tren Linux/Windows.
fn py_os_error(e: &std::io::Error, filename: Option<String>, filename2: Option<String>) -> String {
    match e.raw_os_error() {
        Some(code) => {
            let full = e.to_string();
            let suffix = format!(" (os error {code})");
            let msg = full.strip_suffix(&suffix).unwrap_or(&full).to_string();
            #[cfg(windows)]
            let mut s = format!("[WinError {code}] {msg}");
            #[cfg(not(windows))]
            let mut s = format!("[Errno {code}] {msg}");
            if let Some(f) = filename {
                s.push_str(&format!(": '{f}'"));
                if let Some(f2) = filename2 {
                    s.push_str(&format!(" -> '{f2}'"));
                }
            }
            s
        }
        None => e.to_string(),
    }
}

fn path_text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Ngay/thang/nam tu so ngay ke tu 1970-01-01 (thuat toan Howard Hinnant).
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (y + if m <= 2 { 1 } else { 0 }, m, d)
}

/// `time.strftime("%Y-%m-%d %H:%M", time.localtime(ts))` voi lech gio co dinh.
fn format_backup_time(ts: f64, tz_offset_secs: i64) -> Option<String> {
    if !ts.is_finite() {
        return None;
    }
    let local = (ts + tz_offset_secs as f64).floor();
    if !local.is_finite() || local < -6.0e13 || local > 6.0e13 {
        return None;
    }
    let local = local as i64;
    let days = local.div_euclid(86_400);
    let sod = local.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    Some(format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        y,
        m,
        d,
        sod / 3600,
        (sod % 3600) / 60
    ))
}

// ---------------------------------------------------------------- lop ghi --

#[derive(Default)]
struct DevState {
    /// Ban cau hinh doc tu thiet bi gan nhat (cache nhu ban Python).
    cache: Option<Vec<u8>>,
    /// `time.monotonic()` cua lan ghi thanh cong gan nhat.
    last_ctrl: Option<f64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CtrlKind {
    Feature,
    Write,
}

enum CtrlErr {
    Locked(IoError),
    Msg(String),
}

/// Quan ly doc/ghi cau hinh D5 NEXT va LEAKSHIELD.
pub struct AquaManager {
    bus: Box<dyn HidBus>,
    clock: Arc<dyn Clock>,
    backup_dir: PathBuf,
    tz_offset_secs: i64,
    d5: Mutex<DevState>,
    leak: Mutex<DevState>,
}

impl AquaManager {
    /// `backup_dir`: thu muc du lieu (ban sao luu nam trong `<backup_dir>/aqua_backup/`).
    pub fn new(
        bus: Box<dyn HidBus>,
        clock: Arc<dyn Clock>,
        backup_dir: impl Into<PathBuf>,
    ) -> AquaManager {
        AquaManager {
            bus,
            clock,
            backup_dir: backup_dir.into(),
            tz_offset_secs: 0,
            d5: Mutex::new(DevState::default()),
            leak: Mutex::new(DevState::default()),
        }
    }

    /// Lech gio dia phuong so voi UTC (giay), dung de dinh dang `backup` trong `info`.
    pub fn with_tz_offset(mut self, secs: i64) -> Self {
        self.tz_offset_secs = secs;
        self
    }

    pub fn config_dir(&self) -> &Path {
        &self.backup_dir
    }

    fn state(&self, dev: &str) -> &Mutex<DevState> {
        if dev == "d5" {
            &self.d5
        } else {
            &self.leak
        }
    }

    fn backup_path(&self, dev: &str) -> Option<PathBuf> {
        let name = dev_backup_name(dev)?;
        Some(
            self.backup_dir
                .join(BACKUP_SUBDIR)
                .join(name),
        )
    }

    /// Thoi diem sua file sao luu dang `YYYY-MM-DD HH:MM`, hoac None.
    pub fn backup_time(&self, dev: &str) -> Option<String> {
        let path = self.backup_path(dev)?;
        if !path.is_file() {
            return None;
        }
        let modified = fs::metadata(&path).ok()?.modified().ok()?;
        let dur = modified.duration_since(UNIX_EPOCH).ok()?;
        format_backup_time(dur.as_secs_f64(), self.tz_offset_secs)
    }

    // ---------- ha tang thiet bi ----------

    /// Mo handle: liet ke VID:PID, sap xep uu tien interface 1 / usage page
    /// 0xFF00 (on dinh), thu lan luot tung duong dan.
    fn open_device(&self, dev: &str) -> Result<Box<dyn HidDev>, String> {
        let name = dev_name(dev);
        let pid = dev_pid(dev);
        let mut devs = match self.bus.enumerate(VID, pid) {
            Ok(v) => v,
            Err(e) => {
                return Err(format!(
                    "Không dò được {name} ({VID:04X}:{pid:04X}): {e}"
                ))
            }
        };
        if devs.is_empty() {
            return Err(format!("Không tìm thấy {name} ({VID:04X}:{pid:04X})"));
        }
        devs.sort_by_key(hid_rank);
        let kind = dev_kind(dev);
        let mut last: Option<String> = None;
        for d in devs {
            match self.bus.open(&d.path, kind) {
                Ok(h) => return Ok(h),
                Err(e) => last = Some(e.to_string()),
            }
        }
        Err(format!(
            "Không mở được {name} ({VID:04X}:{pid:04X}): {}",
            last.unwrap_or_default()
        ))
    }

    fn read_retry(&self, dev: &str, h: &mut dyn HidDev) -> Result<Vec<u8>, String> {
        let name = dev_name(dev);
        let length = match dev_len(dev) {
            Some(n) => n,
            None => return Err("Thiết bị không hợp lệ".to_string()),
        };
        let mut last = String::new();
        for i in 0..=READ_DELAYS.len() {
            let attempt: Result<Vec<u8>, String> = (|| {
                let raw = match h.get_feature(core_aqua::ctl::CFG_REPORT_ID, length) {
                    Ok(v) => v,
                    Err(e) => return Err(e.to_string()),
                };
                if raw.len() != length {
                    return Err(format!("sai độ dài ({}/{})", raw.len(), length));
                }
                if raw[0] != core_aqua::ctl::CFG_REPORT_ID {
                    return Err("sai report ID".to_string());
                }
                if !core_aqua::ctl::report_crc_ok(&raw) {
                    return Err("CRC sai".to_string());
                }
                Ok(raw)
            })();
            match attempt {
                Ok(v) => return Ok(v),
                Err(e) => {
                    last = e;
                    if i < READ_DELAYS.len() {
                        self.clock.sleep(READ_DELAYS[i]);
                    }
                }
            }
        }
        Err(format!("Không đọc được cấu hình {name}: {last}"))
    }

    /// Luu ban goc mot lan duy nhat; khong bao gio ghi de file da co.
    fn ensure_backup(&self, dev: &str, report: &[u8]) -> Result<(), String> {
        let name = dev_name(dev);
        let path = match self.backup_path(dev) {
            Some(p) => p,
            None => return Err("Thiết bị không hợp lệ".to_string()),
        };
        if path.exists() {
            return Ok(());
        }
        let fail = |e: &std::io::Error, f1: Option<String>, f2: Option<String>| -> String {
            format!(
                "Không lưu được bản sao lưu cấu hình {name}: {}",
                py_os_error(e, f1, f2)
            )
        };
        let cleanup = |tmp: &Path| {
            if tmp.exists() {
                let _ = fs::remove_file(tmp);
            }
        };
        let parent = match path.parent() {
            Some(p) => p.to_path_buf(),
            None => PathBuf::new(),
        };
        if let Err(e) = fs::create_dir_all(&parent) {
            return Err(fail(&e, Some(path_text(&parent)), None));
        }
        let mut tmp_os = path.clone().into_os_string();
        tmp_os.push(".tmp");
        let tmp = PathBuf::from(tmp_os);
        let mut f = match File::create(&tmp) {
            Ok(f) => f,
            Err(e) => {
                cleanup(&tmp);
                return Err(fail(&e, Some(path_text(&tmp)), None));
            }
        };
        if let Err(e) = f.write_all(report) {
            drop(f);
            cleanup(&tmp);
            return Err(fail(&e, None, None));
        }
        let _ = f.sync_all();
        drop(f);
        if let Err(e) = fs::rename(&tmp, &path) {
            cleanup(&tmp);
            return Err(fail(
                &e,
                Some(path_text(&tmp)),
                Some(path_text(&path)),
            ));
        }
        // Ghi lai mtime theo dong ho (ban Python lay gio OS luc tao file;
        // test dung dong ho gia nen dat theo Clock de tat dinh).
        let wall = self.clock.wall();
        if wall.is_finite() && wall >= 0.0 && wall < 1.0e15 {
            if let Ok(f) = OpenOptions::new().write(true).open(&path) {
                let _ = f.set_modified(UNIX_EPOCH + Duration::from_secs_f64(wall));
            }
        }
        Ok(())
    }

    fn gap(&self, st: &mut DevState) {
        if let Some(last) = st.last_ctrl {
            let remaining = SETTLE - (self.clock.monotonic() - last);
            if remaining > 0.0 {
                self.clock.sleep(remaining);
            }
        }
    }

    fn ctrl(
        &self,
        dev: &str,
        h: &mut dyn HidDev,
        data: &[u8],
        kind: CtrlKind,
        st: &mut DevState,
    ) -> Result<(), CtrlErr> {
        let res = if kind == CtrlKind::Write {
            h.write(data)
        } else {
            h.send_feature(data)
        };
        match res {
            Ok(_) => {
                st.last_ctrl = Some(self.clock.monotonic());
                Ok(())
            }
            Err(IoError::WriteLocked(k)) => Err(CtrlErr::Locked(IoError::WriteLocked(k))),
            Err(e) => Err(CtrlErr::Msg(format!(
                "Không ghi được cấu hình {}: {e}",
                dev_name(dev)
            ))),
        }
    }

    /// Doc -> kiem tra/va -> luu ban goc -> ghi -> luu -> doc lai.
    ///
    /// `build` tra `Ok(None)` khi cau hinh khong doi; `Err` la thong diep loi.
    /// Loi `WriteLocked` cua khoa ghi duoc tra thang ra ngoai (`Err`).
    fn locked_apply<F>(
        &self,
        dev: &str,
        build: F,
    ) -> Result<(Option<Vec<u8>>, Option<String>), IoError>
    where
        F: FnOnce(&[u8]) -> Result<Option<Vec<u8>>, String>,
    {
        let mut st = lock_or_recover(self.state(dev));
        let mut h = match self.open_device(dev) {
            Ok(h) => h,
            Err(e) => return Ok((None, Some(e))),
        };
        let old = match self.read_retry(dev, h.as_mut()) {
            Ok(v) => v,
            Err(e) => return Ok((None, Some(e))),
        };
        let new_opt = match build(&old) {
            Ok(v) => v,
            Err(e) => return Ok((None, Some(e))),
        };
        let mut new = new_opt.unwrap_or_else(|| old.clone());
        if new.len() != old.len() {
            return Ok((
                None,
                Some("Cấu hình không hợp lệ (sai độ dài)".to_string()),
            ));
        }
        core_aqua::ctl::set_report_crc(&mut new);
        if let Err(e) = self.ensure_backup(dev, &old) {
            return Ok((None, Some(e)));
        }
        let mut changed: Vec<usize> = Vec::new();
        for i in 0..old.len() {
            if new[i] != old[i] {
                changed.push(i);
            }
        }
        if changed.is_empty() {
            return Ok((Some(old), None));
        }
        st.cache = None;
        self.gap(&mut st);
        if dev == "leak" {
            if let Err(e) = leak_writable_check(&old, &new) {
                return Ok((None, Some(e)));
            }
        }
        match self.ctrl(dev, h.as_mut(), &new, CtrlKind::Feature, &mut st) {
            Ok(()) => {}
            Err(CtrlErr::Locked(e)) => return Err(e),
            Err(CtrlErr::Msg(m)) => return Ok((None, Some(m))),
        }
        self.clock.sleep(SETTLE);
        let save_kind = if dev == "d5" {
            CtrlKind::Feature
        } else {
            CtrlKind::Write
        };
        match self.ctrl(
            dev,
            h.as_mut(),
            &core_aqua::ctl::SAVE_REPORT,
            save_kind,
            &mut st,
        ) {
            Ok(()) => {}
            Err(CtrlErr::Locked(e)) => return Err(e),
            Err(CtrlErr::Msg(m)) => return Ok((None, Some(m))),
        }
        self.clock.sleep(SETTLE);
        let rb = match self.read_retry(dev, h.as_mut()) {
            Ok(v) => v,
            Err(e) => return Ok((None, Some(e))),
        };
        for &i in &changed {
            if rb.get(i).copied() != Some(new[i]) {
                return Ok((
                    None,
                    Some(
                        "Thiết bị không nhận cấu hình (aquasuite có thể đang ghi đè)"
                            .to_string(),
                    ),
                ));
            }
        }
        st.cache = Some(rb.clone());
        Ok((Some(rb), None))
    }

    // ---------- doc ----------

    fn cached(&self, dev: &str, refresh: bool) -> (Option<Vec<u8>>, Option<String>) {
        let mut st = lock_or_recover(self.state(dev));
        if !refresh {
            if let Some(rep) = &st.cache {
                return (Some(rep.clone()), None);
            }
        }
        let res: Result<Vec<u8>, String> = (|| {
            let mut h = self.open_device(dev)?;
            self.gap(&mut st);
            self.read_retry(dev, h.as_mut())
        })();
        match res {
            Ok(rep) => {
                st.cache = Some(rep.clone());
                (Some(rep), None)
            }
            Err(e) => (None, Some(e)),
        }
    }

    fn device_block(&self, dev: &str, report: Option<&[u8]>, error: Option<String>) -> Value {
        let mut m = Map::new();
        m.insert("ok".to_string(), Value::Bool(report.is_some()));
        m.insert(
            "error".to_string(),
            match error {
                Some(e) => Value::String(e),
                None => Value::Null,
            },
        );
        m.insert(
            "backup".to_string(),
            match self.backup_time(dev) {
                Some(s) => Value::String(s),
                None => Value::Null,
            },
        );
        if let Some(rep) = report {
            let dv = Value::String(dev.to_string());
            if let Ok(Value::Object(dec)) = core_aqua::ctl::decode_config(&dv, rep) {
                for (k, v) in dec {
                    m.insert(k, v);
                }
            }
        }
        Value::Object(m)
    }

    fn default_live(&self) -> Value {
        let wall = self.clock.wall();
        let mut m = Map::new();
        m.insert(
            "d5".to_string(),
            core_aqua::d5next::empty_snapshot(false, wall),
        );
        m.insert(
            "leak".to_string(),
            core_aqua::leakshield::empty_snapshot(false, wall),
        );
        m.insert("aquasuite".to_string(), Value::Bool(false));
        Value::Object(m)
    }

    /// Doc cau hinh ca hai thiet bi (co cache, `refresh` doc lai tu thiet bi).
    /// `live` la phan telemetry do bo doc cung cap; `None` tra snapshot rong.
    pub fn info(&self, refresh: bool, live: Option<Value>) -> Value {
        let (d5_rep, d5_err) = self.cached("d5", refresh);
        let (leak_rep, leak_err) = self.cached("leak", refresh);
        let live_val = match live {
            Some(v) => v,
            None => self.default_live(),
        };
        let mut m = Map::new();
        m.insert("ok".to_string(), Value::Bool(true));
        m.insert("live".to_string(), live_val);
        m.insert(
            "d5".to_string(),
            self.device_block("d5", d5_rep.as_deref(), d5_err),
        );
        m.insert(
            "leak".to_string(),
            self.device_block("leak", leak_rep.as_deref(), leak_err),
        );
        m.insert("limits".to_string(), core_aqua::ctl::limits());
        m.insert("effects".to_string(), core_aqua::ctl::effects());
        Value::Object(m)
    }

    // ---------- ghi kenh ----------

    pub fn set_channel(&self, channel: &Value, patch: &Value) -> Result<Value, IoError> {
        if let Err(e) = core_aqua::ctl::validate_channel_patch(channel, patch) {
            return Ok(error_dict(e.msg()));
        }
        let out = self.locked_apply("d5", |old| {
            let o = core_aqua::ctl::set_channel(old, channel, patch);
            if o.ok {
                Ok(o.report)
            } else {
                Err(o.error.unwrap_or_default())
            }
        })?;
        Ok(self.outcome_value("d5", out))
    }

    // ---------- ghi den ----------

    pub fn set_light(&self, device: &Value, patch: &Value) -> Result<Value, IoError> {
        let dev = match dev_id(device) {
            Some(d) => d,
            None => return Ok(error_dict("Thiết bị không hợp lệ")),
        };
        if let Err(e) = core_aqua::ctl::_validate_light_patch(patch) {
            return Ok(error_dict(e.msg()));
        }
        let out = self.locked_apply(dev, |old| {
            let o = core_aqua::ctl::set_light(device, patch, old);
            if o.ok {
                Ok(o.report)
            } else {
                Err(o.error.unwrap_or_default())
            }
        })?;
        Ok(self.outcome_value(dev, out))
    }

    pub fn set_rgb(
        &self,
        device: &Value,
        zone: &Value,
        rgb: &Value,
    ) -> Result<Value, IoError> {
        let dev = match dev_id(device) {
            Some(d) => d,
            None => return Ok(error_dict("Thiết bị không hợp lệ")),
        };
        let z = match non_null_str(zone) {
            Some("ring") => "ring",
            Some("header") => "header",
            _ => return Ok(error_dict("Vùng đèn không hợp lệ")),
        };
        if !matches!((dev, z), ("d5", "ring") | ("d5", "header") | ("leak", "ring")) {
            return Ok(error_dict(&format!(
                "{} không có vùng đèn '{}'",
                dev_name(dev),
                z
            )));
        }
        if let Err(e) = core_aqua::ctl::_validate_rgb(device, rgb) {
            return Ok(error_dict(e.msg()));
        }
        let zone_v = Value::String(z.to_string());
        let out = self.locked_apply(dev, |old| {
            let o = core_aqua::ctl::set_rgb(device, &zone_v, rgb, old);
            if o.ok {
                Ok(o.report)
            } else {
                Err(o.error.unwrap_or_default())
            }
        })?;
        Ok(self.outcome_value(dev, out))
    }

    // ---------- phuc hoi ban goc ----------

    pub fn restore(&self, device: &Value) -> Result<Value, IoError> {
        let dev = match dev_id(device) {
            Some(d) => d,
            None => return Ok(error_dict("Thiết bị không hợp lệ")),
        };
        let name = dev_name(dev);
        let path = match self.backup_path(dev) {
            Some(p) => p,
            None => return Ok(error_dict("Thiết bị không hợp lệ")),
        };
        if !path.is_file() {
            return Ok(error_dict(&format!(
                "Chưa có bản sao lưu cấu hình {name}"
            )));
        }
        let backup = match fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                return Ok(error_dict(&format!(
                    "Không đọc được bản sao lưu: {}",
                    py_os_error(&e, Some(path_text(&path)), None)
                )))
            }
        };
        let want = match dev_len(dev) {
            Some(n) => n,
            None => return Ok(error_dict("Thiết bị không hợp lệ")),
        };
        if backup.len() != want {
            return Ok(error_dict("Bản sao lưu sai độ dài"));
        }
        if backup[0] != core_aqua::ctl::CFG_REPORT_ID {
            return Ok(error_dict("Bản sao lưu sai report ID"));
        }
        if !core_aqua::ctl::report_crc_ok(&backup) {
            return Ok(error_dict("Bản sao lưu sai CRC"));
        }
        let out = self.locked_apply(dev, |old| {
            let o = core_aqua::ctl::restore(device, old, Some(&backup));
            if o.ok {
                Ok(o.report)
            } else {
                Err(o.error.unwrap_or_default())
            }
        })?;
        Ok(self.outcome_value(dev, out))
    }

    fn outcome_value(
        &self,
        dev: &str,
        out: (Option<Vec<u8>>, Option<String>),
    ) -> Value {
        match out {
            (_, Some(err)) => error_dict(&err),
            (Some(rep), None) => {
                let mut m = Map::new();
                m.insert("ok".to_string(), Value::Bool(true));
                m.insert("saved".to_string(), Value::Bool(true));
                m.insert(
                    dev.to_string(),
                    self.device_block(dev, Some(&rep), None),
                );
                Value::Object(m)
            }
            (None, None) => error_dict("Thiết bị không trả về cấu hình"),
        }
    }
}

/// Lop chan cuoi cho LEAKSHIELD: chi cho phep khac o byte sang (571), bit
/// 0x02 cua byte bat/tat (573), khoi RGB ring (577..643) va 2 byte CRC cuoi.
/// Byte khac bi bat ky -> loi, khong gui.
pub fn leak_writable_check(old: &[u8], new: &[u8]) -> Result<(), String> {
    if old.len() != new.len() {
        return Err("Cấu hình LEAKSHIELD thay đổi ngoài vùng đèn/RGB (sai độ dài)".to_string());
    }
    let len = old.len();
    for i in 0..len {
        if old[i] == new[i] {
            continue;
        }
        let allowed = match i {
            571 => true,
            573 => (old[i] ^ new[i]) & !0x02 == 0,
            577..=643 => true,
            _ if i + 2 >= len => true,
            _ => false,
        };
        if !allowed {
            return Err(format!(
                "Cấu hình LEAKSHIELD thay đổi ngoài vùng đèn/RGB (byte {i})"
            ));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- API chung --

static SHARED: OnceLock<Arc<AquaManager>> = OnceLock::new();

/// Manager dung chung (nhu `shared()` cua ban Python). Lan dau tao bang
/// `init`, cac lan sau tra lai cung mot manager.
pub fn shared(init: impl FnOnce() -> AquaManager) -> Arc<AquaManager> {
    SHARED.get_or_init(|| Arc::new(init())).clone()
}

/// Manager dung chung neu da khoi tao.
pub fn shared_manager() -> Option<Arc<AquaManager>> {
    SHARED.get().cloned()
}

fn no_shared() -> Value {
    error_dict("AquaManager dùng chung chưa được khởi tạo")
}

pub fn aqua_info(refresh: bool) -> Value {
    match shared_manager() {
        Some(m) => m.info(refresh, None),
        None => no_shared(),
    }
}

pub fn aqua_set_channel(channel: &Value, patch: &Value) -> Result<Value, IoError> {
    match shared_manager() {
        Some(m) => m.set_channel(channel, patch),
        None => Ok(no_shared()),
    }
}

pub fn aqua_set_light(device: &Value, patch: &Value) -> Result<Value, IoError> {
    match shared_manager() {
        Some(m) => m.set_light(device, patch),
        None => Ok(no_shared()),
    }
}

pub fn aqua_set_rgb(device: &Value, zone: &Value, rgb: &Value) -> Result<Value, IoError> {
    match shared_manager() {
        Some(m) => m.set_rgb(device, zone, rgb),
        None => Ok(no_shared()),
    }
}

pub fn aqua_restore(device: &Value) -> Result<Value, IoError> {
    match shared_manager() {
        Some(m) => m.restore(device),
        None => Ok(no_shared()),
    }
}

// ---------------------------------------------------------------- bo doc --

#[derive(Clone, Copy)]
struct ReaderCfg {
    name: &'static str,
    port: &'static str,
    pid: u16,
    kind: DeviceKind,
    report_len: usize,
    is_d5: bool,
    empty_err: &'static str,
}

const D5_CFG: ReaderCfg = ReaderCfg {
    name: "D5 NEXT",
    port: "0C70:F00E",
    pid: D5_PID,
    kind: DeviceKind::D5Next,
    report_len: core_aqua::d5next::REPORT_LEN,
    is_d5: true,
    empty_err: "report rỗng hoặc không hợp lệ",
};

const LEAK_CFG: ReaderCfg = ReaderCfg {
    name: "LEAKSHIELD",
    port: "0C70:F014",
    pid: LEAK_PID,
    kind: DeviceKind::Leakshield,
    report_len: core_aqua::leakshield::REPORT_LEN,
    is_d5: false,
    empty_err: "read rỗng",
};

struct ReaderState {
    dev: Option<Box<dyn HidDev>>,
    connected: bool,
    first_missing_logged: bool,
}

type LogFn = Box<dyn Fn(&str) + Send + Sync>;

struct InputReader {
    cfg: ReaderCfg,
    bus: Box<dyn HidBus>,
    clock: Arc<dyn Clock>,
    log: Mutex<Option<LogFn>>,
    state: Mutex<ReaderState>,
    snap: Mutex<Value>,
    stop: AtomicBool,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl InputReader {
    fn new(cfg: ReaderCfg, bus: Box<dyn HidBus>, clock: Arc<dyn Clock>) -> InputReader {
        let wall = clock.wall();
        let snap = if cfg.is_d5 {
            core_aqua::d5next::empty_snapshot(false, wall)
        } else {
            core_aqua::leakshield::empty_snapshot(false, wall)
        };
        InputReader {
            cfg,
            bus,
            clock,
            log: Mutex::new(None),
            state: Mutex::new(ReaderState {
                dev: None,
                connected: false,
                first_missing_logged: false,
            }),
            snap: Mutex::new(snap),
            stop: AtomicBool::new(false),
            thread: Mutex::new(None),
        }
    }

    fn set_log(&self, log: impl Fn(&str) + Send + Sync + 'static) {
        *lock_or_recover(&self.log) = Some(Box::new(log));
    }

    fn safe_log(&self, msg: String) {
        let guard = lock_or_recover(&self.log);
        if let Some(log) = guard.as_ref() {
            log(&msg);
        }
    }

    fn snapshot(&self) -> Value {
        lock_or_recover(&self.snap).clone()
    }

    fn set_snapshot(&self, connected: bool, values: Option<&Value>) {
        let wall = self.clock.wall();
        let mut snap = if self.cfg.is_d5 {
            core_aqua::d5next::empty_snapshot(connected, wall)
        } else {
            core_aqua::leakshield::empty_snapshot(connected, wall)
        };
        if let (Some(vals), Value::Object(sm)) = (values, &mut snap) {
            if let Value::Object(vm) = vals {
                for (k, v) in vm {
                    if sm.contains_key(k) {
                        sm.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        *lock_or_recover(&self.snap) = snap;
    }

    fn open_dev(&self) -> Result<Box<dyn HidDev>, String> {
        let mut devs = match self.bus.enumerate(VID, self.cfg.pid) {
            Ok(v) => v,
            Err(e) => return Err(e.to_string()),
        };
        if devs.is_empty() {
            return Err(format!("không thấy thiết bị {}", self.cfg.port));
        }
        devs.sort_by_key(hid_rank);
        for d in devs {
            if let Ok(h) = self.bus.open(&d.path, self.cfg.kind) {
                return Ok(h);
            }
        }
        Err(format!("không thấy thiết bị {}", self.cfg.port))
    }

    fn wait(&self, seconds: f64) {
        let mut left = seconds;
        while left > 0.0 && !self.stop.load(Ordering::SeqCst) {
            let chunk = if left > 0.05 { 0.05 } else { left };
            self.clock.sleep(chunk);
            left -= chunk;
        }
    }

    fn read_error(&self, st: &mut ReaderState, msg: &str) {
        st.dev = None;
        let was = st.connected;
        st.connected = false;
        self.set_snapshot(false, None);
        if was {
            self.safe_log(format!(
                "{}: đã mất kết nối ({msg}) – thử lại sau 5 giây.",
                self.cfg.name
            ));
        }
    }

    /// Mot vong cua `_run`: mo (neu chua co handle) + doc mot report + cho
    /// (1 giay neu doc ok, 5 giay neu khong mo/doc duoc). Goi duoc rieng
    /// trong test; khong bao gio gui byte nao ra thiet bi.
    fn step(&self) {
        if self.stop.load(Ordering::SeqCst) {
            self.close_dev();
            return;
        }
        let mut st = lock_or_recover(&self.state);
        if st.dev.is_none() {
            match self.open_dev() {
                Ok(dev) => st.dev = Some(dev),
                Err(e) => {
                    if !st.first_missing_logged {
                        st.first_missing_logged = true;
                        self.safe_log(format!(
                            "{}: chưa kết nối ({e}) – thử lại mỗi 5 giây.",
                            self.cfg.name
                        ));
                    }
                    if st.connected {
                        st.connected = false;
                        drop(st);
                        self.set_snapshot(false, None);
                        self.safe_log(format!(
                            "{}: đã mất kết nối – thử lại sau 5 giây.",
                            self.cfg.name
                        ));
                    } else {
                        drop(st);
                        self.set_snapshot(false, None);
                    }
                    self.wait(RETRY_WAIT_SECS);
                    return;
                }
            }
        }
        let read = match st.dev.as_mut() {
            Some(dev) => dev.read(self.cfg.report_len, READ_TIMEOUT_MS),
            None => Err(IoError::Other("không có thiết bị".to_string())),
        };
        match read {
            Ok(buf) => {
                if self.cfg.is_d5 && !core_aqua::d5next::valid_report(&buf) {
                    self.read_error(&mut st, self.cfg.empty_err);
                    drop(st);
                    self.wait(RETRY_WAIT_SECS);
                    return;
                }
                if !self.cfg.is_d5 && buf.is_empty() {
                    self.read_error(&mut st, self.cfg.empty_err);
                    drop(st);
                    self.wait(RETRY_WAIT_SECS);
                    return;
                }
                let vals = if self.cfg.is_d5 {
                    core_aqua::d5next::decode_report(&buf)
                } else {
                    core_aqua::leakshield::decode_report(&buf)
                };
                if !st.connected {
                    st.connected = true;
                    self.safe_log(format!(
                        "{}: đã kết nối ({}).",
                        self.cfg.name, self.cfg.port
                    ));
                }
                self.set_snapshot(true, Some(&vals));
                drop(st);
                self.wait(READ_WAIT_SECS);
            }
            Err(e) => {
                let msg = e.to_string();
                self.read_error(&mut st, &msg);
                drop(st);
                self.wait(RETRY_WAIT_SECS);
            }
        }
    }

    fn close_dev(&self) {
        let mut st = lock_or_recover(&self.state);
        st.dev = None;
    }

    fn start(self: &Arc<Self>) -> bool {
        let mut th = lock_or_recover(&self.thread);
        if let Some(h) = th.as_ref() {
            if !h.is_finished() {
                return false;
            }
        }
        if let Some(h) = th.take() {
            let _ = h.join();
        }
        {
            let mut st = lock_or_recover(&self.state);
            st.dev = None;
            st.connected = false;
            st.first_missing_logged = false;
        }
        self.stop.store(false, Ordering::SeqCst);
        let me = Arc::clone(self);
        let name = self.cfg.name.to_string();
        match thread::Builder::new().name(name).spawn(move || {
            while !me.stop.load(Ordering::SeqCst) {
                me.step();
            }
            me.close_dev();
        }) {
            Ok(h) => {
                *th = Some(h);
                true
            }
            Err(_) => false,
        }
    }

    fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        let handle = lock_or_recover(&self.thread).take();
        if let Some(h) = handle {
            if h.thread().id() != thread::current().id() {
                let _ = h.join();
            }
        }
    }

    fn is_running(&self) -> bool {
        match lock_or_recover(&self.thread).as_ref() {
            Some(h) => !h.is_finished(),
            None => false,
        }
    }
}

/// Doc input report 1 D5 NEXT (162 byte), chi doc.
pub struct D5NextReader {
    inner: Arc<InputReader>,
}

impl D5NextReader {
    pub fn new(bus: Box<dyn HidBus>, clock: Arc<dyn Clock>) -> D5NextReader {
        D5NextReader {
            inner: Arc::new(InputReader::new(D5_CFG, bus, clock)),
        }
    }

    pub fn with_log(self, log: impl Fn(&str) + Send + Sync + 'static) -> D5NextReader {
        self.inner.set_log(log);
        self
    }

    pub fn snapshot(&self) -> Value {
        self.inner.snapshot()
    }

    /// Mot vong doc (mo neu can, doc report, cho theo clock). Test goi truc tiep.
    pub fn step(&self) {
        self.inner.step();
    }

    /// Chay luong nen; true neu da tao luong moi.
    pub fn start(self: &Arc<Self>) -> bool {
        self.inner.start()
    }

    /// Dat co dung va cho luong ket thuc (khong join chinh no).
    pub fn stop(&self) {
        self.inner.stop();
    }

    pub fn is_running(&self) -> bool {
        self.inner.is_running()
    }
}

/// Doc input report 1 LEAKSHIELD (512 byte), chi doc.
pub struct LeakshieldReader {
    inner: Arc<InputReader>,
}

impl LeakshieldReader {
    pub fn new(bus: Box<dyn HidBus>, clock: Arc<dyn Clock>) -> LeakshieldReader {
        LeakshieldReader {
            inner: Arc::new(InputReader::new(LEAK_CFG, bus, clock)),
        }
    }

    pub fn with_log(self, log: impl Fn(&str) + Send + Sync + 'static) -> LeakshieldReader {
        self.inner.set_log(log);
        self
    }

    pub fn snapshot(&self) -> Value {
        self.inner.snapshot()
    }

    pub fn step(&self) {
        self.inner.step();
    }

    pub fn start(self: &Arc<Self>) -> bool {
        self.inner.start()
    }

    pub fn stop(&self) {
        self.inner.stop();
    }

    pub fn is_running(&self) -> bool {
        self.inner.is_running()
    }
}

// ---------------------------------------------------------------- test noi bo --

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FakeClock;
    use crate::fake::{FakeHidBus, FakeHidDevice, FakeOp, FakeReply, FakeScript};
    use crate::io::WriteGate;
    use serde_json::json;

    fn valid_report(len: usize) -> Vec<u8> {
        let mut rep = vec![0u8; len];
        rep[0] = core_aqua::ctl::CFG_REPORT_ID;
        core_aqua::ctl::set_report_crc(&mut rep);
        rep
    }

    fn test_dir(name: &str) -> PathBuf {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
        let dir = root.join("rust").join("target").join("aqua-unit").join(name);
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(&dir);
        dir
    }

    fn hid_info(path: &str, pid: u16) -> HidInfo {
        HidInfo {
            path: path.to_string(),
            vid: VID,
            pid,
            interface_number: 1,
            usage_page: 0xFF00,
            usage: 0,
            product: String::new(),
            serial: String::new(),
        }
    }

    #[test]
    fn chop_leak_chan_byte_ngoai_vung_den() {
        let rep = valid_report(core_aqua::ctl::LEAK_CFG_LEN);
        let mut bad = rep.clone();
        bad[10] ^= 0x01;
        core_aqua::ctl::set_report_crc(&mut bad);
        let err = leak_writable_check(&rep, &bad);
        assert!(err.is_err(), "byte 10 phai bi chan");
        let msg = err.err().unwrap_or_default();
        assert!(msg.contains("LEAKSHIELD"));

        // Vung den/RGB va CRC duoc phep.
        let mut ok = rep.clone();
        ok[571] = 100;
        ok[573] = 0x02;
        ok[577] = 0xAA;
        ok[643] = 0xBB;
        core_aqua::ctl::set_report_crc(&mut ok);
        assert_eq!(leak_writable_check(&rep, &ok), Ok(()));

        // Bit khac cua byte bat/tat khong duoc phep.
        let mut bad_bit = rep.clone();
        bad_bit[573] = 0x01;
        core_aqua::ctl::set_report_crc(&mut bad_bit);
        assert!(leak_writable_check(&rep, &bad_bit).is_err());

        // Thay doi kich thuoc bi chan.
        assert!(leak_writable_check(&rep, &rep[..749]).is_err());
    }

    #[test]
    fn lop_chan_leak_khong_gui_khi_bi_chan() {
        let dir = test_dir("guard_ops");
        let gate = WriteGate::closed();
        gate.allow(DeviceKind::Leakshield);
        let old = valid_report(core_aqua::ctl::LEAK_CFG_LEN);
        let mut script = FakeScript::new();
        script.push_get_feature(FakeReply::ok(old));
        // Neu gui feature report thi script khong co buoc send_feature nen
        // FakeHidDev van tra Ok mac dinh, nhung ket qua se khac (sai). Ta kiem
        // qua nhan path: tao bus clone de doc ops.
        let dev = FakeHidDevice::new(hid_info("fake-leak", LEAK_PID)).with_script(script);
        let bus = FakeHidBus::with_devices(gate, vec![dev]);
        let bus_ops = bus.clone();
        let clock = Arc::new(FakeClock::at(1_766_000_040.0));
        let mgr = AquaManager::new(Box::new(bus), clock, &dir);
        let res = mgr.locked_apply("leak", |old| {
            let mut new = old.to_vec();
            new[700] ^= 0x01;
            Ok(Some(new))
        });
        let ok = matches!(res, Ok((None, Some(_))));
        assert!(ok, "phai tra loi chan");
        let ops = bus_ops.ops();
        let sent = ops
            .iter()
            .any(|op| matches!(op, FakeOp::SendFeature { .. } | FakeOp::Write { .. }));
        assert!(!sent, "khong duoc gui byte nao: {ops:?}");
        let gets = ops
            .iter()
            .filter(|op| matches!(op, FakeOp::GetFeature { .. }))
            .count();
        assert_eq!(gets, 1);
    }

    #[test]
    fn restore_leak_chi_cham_vung_den_va_qua_lop_chan() {
        // Backup khac old o vung ngoai (ap suat): _restore_writable khong chep;
        // lop chan cuoi van cho qua.
        let old = valid_report(core_aqua::ctl::LEAK_CFG_LEN);
        let mut backup = old.clone();
        backup[571] = 128;
        backup[577] = 7;
        backup[10] = 0x55; // vung khong duoc chep
        core_aqua::ctl::set_report_crc(&mut backup);
        let out = core_aqua::ctl::restore(&json!("leak"), &old, Some(&backup));
        assert!(out.ok, "{:?}", out.error);
        let new = out.report.unwrap_or_default();
        assert_eq!(new[571], 128);
        assert_eq!(new[577], 7);
        assert_eq!(new[10], old[10]);
        assert_eq!(leak_writable_check(&old, &new), Ok(()));
    }

    #[test]
    fn dinh_dang_gio_sao_luu() {
        // Giong time.strftime("%Y-%m-%d %H:%M", time.localtime(1766000040)) UTC.
        let s = format_backup_time(1_766_000_040.0, 0);
        assert_eq!(s, Some("2025-12-17 19:34".to_string()));
    }
}
