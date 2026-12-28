//! Nguon so lieu cho Controller: trait `LiveSource` de test tren Linux bang nguon gia,
//! va nguon rong mac dinh (khong doc gi).

use serde_json::{json, Map, Value};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use astryx_device::fan::FanHardware;
use astryx_device::io::WriteGate;
use astryx_device::ram_led::EneBus;

use super::sensor_merge::{self, SensorConfig};

/// Chu ky doc o dia khi bat (`SSD_READ_INTERVAL` cua astryx_api.py).
pub const SSD_READ_INTERVAL: f64 = 4.0;

/// Nguon so lieu chi doc. Ban that tren Windows doc cam bien/NVML/registry/he thong;
/// test tren Linux thay bang nguon gia.
///
/// Moi phuong thuc chi doc: khong mo thiet bi de ghi, khong ghi SMBus, khong ghi file.
/// Cac phuong thuc co mac dinh tra rong de nguon gia chi can khai bao phan dung.
pub trait LiveSource: Send + Sync {
    /// Khoa ghi cua `DeviceSet` (de tien trinh phu chi nhan co ghi khi duoc mo).
    fn set_write_gate(&self, _gate: WriteGate) {}

    /// Phan cung quat qua sidecar (chi co khi thiet bi Fan duoc mo).
    fn fan_hardware(&self, _gate: WriteGate) -> Option<Arc<dyn FanHardware>> {
        None
    }

    /// Bus LED RAM qua sidecar (chi co khi thiet bi RamLed duoc mo).
    fn ene_bus(&self, _gate: WriteGate) -> Option<Arc<dyn EneBus>> {
        None
    }

    // ------------------------------------------------------------ cam bien
    /// Du lieu THO cua tung nguon (chua tiền tố, chua gop): `ps`, `nv`, `hw` (bytes
    /// shared memory), `reg` (dong registry), `lhm` (ban do sidecar), `leak`, `d5`, `fps`.
    /// Nguon gia co the bo qua, tra rong.
    fn read_sensor_parts(&self, _cfg: &SensorConfig) -> Value {
        sensor_merge::empty_parts()
    }
    /// Ban do cam bien `key -> [gia tri, don vi]` (giong `SensorHub.read()`).
    /// Mac dinh: dung `read_sensor_parts` + `sensor_merge::merge` (giong Python).
    fn read_sensors(&self, cfg: &SensorConfig) -> Value {
        match sensor_merge::merge(&self.read_sensor_parts(cfg), cfg) {
            Ok(v) => v,
            Err(_) => Value::Object(Map::new()),
        }
    }
    /// Mau GPU giang `GpuFeedRunner.on_sample`: `{temp, clk, pw, use, mu, fan, mclk}`.
    fn gpu_sample(&self) -> Value {
        Value::Object(Map::new())
    }
    /// Anh chup RAM giong `LhmReader.ram_snapshot()`.
    fn ram_snapshot(&self) -> Value {
        json!({"sticks": [], "ago": null, "ms": 0.0, "interval": 10.0, "active": false})
    }
    /// Anh chup o cua giong `LhmReader.storage_snapshot(with_hist)`.
    fn storage_snapshot(&self, _with_hist: bool) -> Value {
        json!({"drives": [], "age": null, "read_ms": 0.0, "on": false})
    }
    /// Co bo doc cam bien that (giong `_ssd_reader() is not None`).
    fn sensors_ready(&self) -> bool {
        true
    }
    fn set_ram_active(&self, _on: bool) {}
    fn set_storage(&self, _interval: f64) {}
    fn read_storage_once(&self) {}
    /// Bang chan doan doc noi bo (`_diag_after_start`).
    fn diag_sensors(&self, _now: f64) -> Vec<String> {
        Vec::new()
    }

    // ------------------------------------------------------------ he thong
    fn system_theme(&self) -> String {
        "dark".to_string()
    }
    fn autostart_enabled(&self) -> bool {
        false
    }
    /// `sysinfo.detect()`.
    fn detect_system(&self, _now: f64) -> Value {
        Value::Object(Map::new())
    }
    /// Top tien trinh theo bo nho: `[{"name": ..., "bytes": ...}]`.
    fn top_memory_processes(&self, _limit: usize) -> Vec<Value> {
        Vec::new()
    }
    /// `ConflictList` cua Astryx.iss.
    fn conflicting_software(&self) -> Vec<String> {
        Vec::new()
    }
    /// Bo nho he thong `{total, used, avail}`.
    fn memory_status(&self) -> Option<Value> {
        None
    }
    /// Cac dong chan doan khi khoi dong (`_diag_sensors`).
    fn diag_startup(&self) -> Vec<String> {
        Vec::new()
    }
    /// Cac dong chan doan hang con sot (`_diag_vendor_leftovers`).
    fn diag_vendor_leftovers(&self) -> Vec<String> {
        Vec::new()
    }

    // ------------------------------------------------------------ TURZX feed
    /// Danh sach fan/ bom dang chay (`_fan_snap` cua ban goc).
    fn fan_snap(&self) -> Value {
        Value::Array(Vec::new())
    }
    /// Du lieu kieu psutil cho DataFeed: `{vm, net, disk}`; None = khong co psutil.
    fn psutil_snapshot(&self) -> Option<Value> {
        let m = self.memory_status()?;
        let total = m.get("total")?.clone();
        let avail = m.get("avail")?.clone();
        let tf = total.as_f64()?;
        let af = avail.as_f64()?;
        let percent = if tf > 0.0 {
            astryx_core::py::round_nd((tf - af) / tf * 100.0, 1)
        } else {
            0.0
        };
        Some(json!({
            "vm": {
                "total": total,
                "available": avail,
                "percent": percent,
            },
            "net": Value::Null,
            "disk": Value::Null,
        }))
    }
    /// Khoi quota AI; None neu khong co so lieu.
    fn quota_block(&self, _override_path: Option<&str>, _now: f64) -> Option<Value> {
        None
    }
    fn quota_block_with_logs(
        &self,
        override_path: Option<&str>,
        now: f64,
    ) -> (Option<Value>, Vec<String>) {
        (self.quota_block(override_path, now), Vec::new())
    }

    // ------------------------------------------------------------ Aqua
    /// Snapshot D5 NEXT (rong, connected=false neu khong doc duoc).
    fn d5_snapshot(&self) -> Value {
        empty_d5_snapshot(wall_now())
    }
    /// Snapshot LEAKSHIELD.
    fn leak_snapshot(&self) -> Value {
        empty_leak_snapshot(wall_now())
    }
    fn aquasuite_running(&self) -> bool {
        false
    }
    /// `aquasuite.exe` (cua so chinh) dang chay khong.
    fn aquasuite_window_running(&self) -> bool {
        false
    }
    /// Dich vu `Aqua Computer Service` dang chay (hoac chua dung) khong.
    fn aqua_service_running(&self) -> bool {
        false
    }
    /// `AquaComputerServiceHelper.exe` dang chay khong.
    fn aqua_helper_running(&self) -> bool {
        false
    }
    /// Uptime cua Windows (giay, `GetTickCount64`). Mac dinh 0 (khong biet).
    fn system_uptime_secs(&self) -> f64 {
        0.0
    }
    /// Tắt aquasuite đang chạy ngầm (aquasuite.exe / Aqua Computer Service / helper).
    /// Mặc định: nguồn này không hỗ trợ (nguồn giả trong test khỏi phải sửa).
    fn aqua_stop_suite(&self) -> Result<(), String> {
        Err("Nguồn dữ liệu không hỗ trợ tắt aquasuite.".to_string())
    }

    // ------------------------------------------------------------ TURZX
    /// Thong tin runner TURZX giong `TurzxRunner.info()`.
    fn turzx_info(&self) -> Value {
        json!({
            "connected": false,
            "error": "Bản Rust chưa đọc màn TURZX 5.2\"",
            "firmware": "",
            "mode": "",
            "active": "",
            "state": "idle",
        })
    }

    // ------------------------------------------------------------ FPS
    fn fps_current(&self) -> Option<f64> {
        None
    }
    fn fps_start(&self) -> Result<(), String> {
        Ok(())
    }
    fn fps_stop(&self) {}

    // ------------------------------------------------------------ dong ho
    /// Gio thuc (giay ke tu 1970).
    fn now(&self) -> f64 {
        wall_now()
    }
    /// Dong ho don dieu (giay).
    fn mono(&self) -> f64 {
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        START.get_or_init(Instant::now).elapsed().as_secs_f64()
    }
    /// Do lech gio dia phuong so voi UTC (giay). Nguon gia dong bang gio thi
    /// phai dong bang ca mui gio, khong thi anh dong ho khac nhau tuy may.
    fn tz_offset_secs(&self) -> i64 {
        super::system::local_tz_offset_secs()
    }

    // ------------------------------------------------------------ dung
    fn shutdown(&self) {}
}

/// Gio thuc theo he thong, giay ke tu 1970.
pub fn wall_now() -> f64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs_f64(),
        Err(_) => 0.0,
    }
}

/// Snapshot D5 NEXT rong (`aqua_d5next.empty_snapshot(False)`).
pub fn empty_d5_snapshot(now: f64) -> Value {
    let channel = json!({"pct": null, "rpm": null, "watt": null, "ma": null, "volt": null});
    let mut m = Map::new();
    m.insert("connected".to_string(), Value::Bool(false));
    for k in [
        "coolant",
        "flow_lh",
        "v12",
        "v5",
        "firmware",
        "power_cycles",
    ] {
        m.insert(k.to_string(), Value::Null);
    }
    m.insert("pump".to_string(), channel.clone());
    m.insert("fan".to_string(), channel);
    m.insert("ts".to_string(), num(now));
    Value::Object(m)
}

/// Snapshot LEAKSHIELD rong (`aqua_leakshield.empty_snapshot(False)`).
pub fn empty_leak_snapshot(now: f64) -> Value {
    let mut m = Map::new();
    m.insert("connected".to_string(), Value::Bool(false));
    for k in [
        "pressure_mbar",
        "pressure_min",
        "pressure_target",
        "pressure_max",
        "temp1",
        "temp2",
        "pump_rpm",
        "flow_lh",
        "reservoir_ml",
        "filled_ml",
    ] {
        m.insert(k.to_string(), Value::Null);
    }
    m.insert("ts".to_string(), num(now));
    Value::Object(m)
}

fn num(v: f64) -> Value {
    match serde_json::Number::from_f64(v) {
        Some(n) => Value::Number(n),
        None => Value::Null,
    }
}

/// Nguon rong: khong doc gi (dung tren Linux khi chay `--live --serve` chi de xem giao dien).
pub struct EmptySource;

impl LiveSource for EmptySource {}
