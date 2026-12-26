//! Kiem thu backend that (phan 1): Controller, nguon gia, hinh dang JSON khop fixture,
//! mat/co lai so lieu, nhap khong lot vao file, thu muc cu khong bi sua, dung < 3 giay.

use astryx::api::{ApiError, Backend};
use astryx::backend::devices::DeviceSet;
use astryx::backend::files::NoPicker;
use astryx::backend::sensor_merge::SensorConfig;
use astryx::backend::source::{empty_d5_snapshot, empty_leak_snapshot, LiveSource};
use astryx::backend::{Controller, ControllerOptions, IMPLEMENTED, NOT_YET};
use astryx::bridge::API_METHODS;
use astryx_device::clock::FakeClock;
use astryx_device::fake::{FakeBulkBus, FakeHidBus, FakeHidDevice, FakeScript};
use astryx_device::io::{Clock, DeviceKind, HidInfo, WriteGate};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn temp_dir(name: &str) -> PathBuf {
    let uniq = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let p = std::env::temp_dir().join(format!(
        "astryx_backend_{name}_{}_{}",
        std::process::id(),
        uniq
    ));
    let _ = fs::create_dir_all(&p);
    p
}

/// Nguon so lieu gia dieu khien duoc.
struct FakeSource {
    sensors: Mutex<Value>,
    gpu: Mutex<Value>,
    ram: Mutex<Value>,
    storage: Mutex<Value>,
    leak: Mutex<Value>,
    d5: Mutex<Value>,
    turzx: Mutex<Value>,
    theme: Mutex<String>,
    autostart: AtomicBool,
    ready: AtomicBool,
    now: Mutex<f64>,
    mono: Mutex<f64>,
    reads: AtomicUsize,
    first_read: Mutex<Option<Sender<()>>>,
    fps_started: AtomicBool,
    fps_stopped: AtomicBool,
    fps_start_ok: AtomicUsize,
    fps_start_failed: AtomicUsize,
    fps_stops: AtomicUsize,
    fps_error: Mutex<Option<String>>,
    ram_active: AtomicBool,
    conflicts: Mutex<Vec<String>>,
    fps: Mutex<Option<f64>>,
}

impl FakeSource {
    fn new() -> Self {
        Self {
            sensors: Mutex::new(json!({})),
            gpu: Mutex::new(json!({})),
            ram: Mutex::new(json!({"sticks": [], "ago": null, "ms": 0.0, "interval": 10.0, "active": false})),
            storage: Mutex::new(json!({"drives": [], "age": null, "read_ms": 0.0, "on": false})),
            leak: Mutex::new(empty_leak_snapshot(0.0)),
            d5: Mutex::new(empty_d5_snapshot(0.0)),
            turzx: Mutex::new(json!({
                "connected": false, "error": "", "firmware": "", "mode": "", "active": "",
                "state": "idle"
            })),
            theme: Mutex::new("dark".to_string()),
            autostart: AtomicBool::new(false),
            ready: AtomicBool::new(true),
            now: Mutex::new(1_000.0),
            mono: Mutex::new(1_000.0),
            reads: AtomicUsize::new(0),
            first_read: Mutex::new(None),
            fps_started: AtomicBool::new(false),
            fps_stopped: AtomicBool::new(false),
            fps_start_ok: AtomicUsize::new(0),
            fps_start_failed: AtomicUsize::new(0),
            fps_stops: AtomicUsize::new(0),
            fps_error: Mutex::new(None),
            ram_active: AtomicBool::new(false),
            conflicts: Mutex::new(Vec::new()),
            fps: Mutex::new(None),
        }
    }

    fn set_sensors(&self, v: Value) {
        *self.sensors.lock().unwrap_or_else(|p| p.into_inner()) = v;
    }
    fn set_gpu(&self, v: Value) {
        *self.gpu.lock().unwrap_or_else(|p| p.into_inner()) = v;
    }
    fn set_leak(&self, v: Value) {
        *self.leak.lock().unwrap_or_else(|p| p.into_inner()) = v;
    }
    fn set_d5(&self, v: Value) {
        *self.d5.lock().unwrap_or_else(|p| p.into_inner()) = v;
    }
    fn set_turzx(&self, v: Value) {
        *self.turzx.lock().unwrap_or_else(|p| p.into_inner()) = v;
    }
    fn set_storage(&self, v: Value) {
        *self.storage.lock().unwrap_or_else(|p| p.into_inner()) = v;
    }
    fn set_ram(&self, v: Value) {
        *self.ram.lock().unwrap_or_else(|p| p.into_inner()) = v;
    }
    fn set_now(&self, t: f64) {
        *self.now.lock().unwrap_or_else(|p| p.into_inner()) = t;
    }
    fn set_mono(&self, t: f64) {
        *self.mono.lock().unwrap_or_else(|p| p.into_inner()) = t;
    }
    fn set_conflicts(&self, v: Vec<String>) {
        *self.conflicts.lock().unwrap_or_else(|p| p.into_inner()) = v;
    }
    fn set_fps(&self, v: Option<f64>) {
        *self.fps.lock().unwrap_or_else(|p| p.into_inner()) = v;
    }
    fn set_fps_error(&self, err: Option<&str>) {
        *self.fps_error.lock().unwrap_or_else(|p| p.into_inner()) =
            err.map(|s| s.to_string());
    }
    fn fps_start_ok_count(&self) -> usize {
        self.fps_start_ok.load(Ordering::SeqCst)
    }
    fn fps_start_failed_count(&self) -> usize {
        self.fps_start_failed.load(Ordering::SeqCst)
    }
    fn fps_stop_count(&self) -> usize {
        self.fps_stops.load(Ordering::SeqCst)
    }
}

impl LiveSource for FakeSource {
    fn read_sensors(&self, _cfg: &SensorConfig) -> Value {
        self.reads.fetch_add(1, Ordering::SeqCst);
        if let Some(first_read) = self.first_read.lock().unwrap().take() {
            let _ = first_read.send(());
        }
        self.sensors
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
    fn gpu_sample(&self) -> Value {
        self.gpu
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
    fn ram_snapshot(&self) -> Value {
        self.ram
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
    fn storage_snapshot(&self, _with_hist: bool) -> Value {
        self.storage
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
    fn sensors_ready(&self) -> bool {
        self.ready.load(Ordering::SeqCst)
    }
    fn set_ram_active(&self, on: bool) {
        self.ram_active.store(on, Ordering::SeqCst);
    }
    fn system_theme(&self) -> String {
        self.theme
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
    fn autostart_enabled(&self) -> bool {
        self.autostart.load(Ordering::SeqCst)
    }
    fn conflicting_software(&self) -> Vec<String> {
        self.conflicts
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
    fn d5_snapshot(&self) -> Value {
        self.d5.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
    fn leak_snapshot(&self) -> Value {
        self.leak
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
    fn turzx_info(&self) -> Value {
        self.turzx
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }
    fn fps_current(&self) -> Option<f64> {
        *self.fps.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn top_memory_processes(&self, limit: usize) -> Vec<Value> {
        if limit == 0 {
            return Vec::new();
        }
        vec![json!({"name": "astryx.exe", "bytes": 155189248u64})]
    }
    fn memory_status(&self) -> Option<Value> {
        Some(json!({
            "total": 34359738368u64,
            "used": 16859738368u64,
            "avail": 17500000000u64
        }))
    }
    fn fps_start(&self) -> Result<(), String> {
        let err = self
            .fps_error
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        if let Some(err) = err {
            self.fps_start_failed.fetch_add(1, Ordering::SeqCst);
            return Err(err);
        }
        self.fps_start_ok.fetch_add(1, Ordering::SeqCst);
        self.fps_started.store(true, Ordering::SeqCst);
        Ok(())
    }
    fn fps_stop(&self) {
        self.fps_stops.fetch_add(1, Ordering::SeqCst);
        self.fps_stopped.store(true, Ordering::SeqCst);
    }
    fn now(&self) -> f64 {
        *self.now.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn mono(&self) -> f64 {
        *self.mono.lock().unwrap_or_else(|p| p.into_inner())
    }
}

fn make_controller(
    name: &str,
    source: &std::sync::Arc<FakeSource>,
    legacy: Option<PathBuf>,
    log_file: Option<PathBuf>,
) -> (std::sync::Arc<Controller>, PathBuf) {
    let data_dir = temp_dir(name);
    let mut opts = ControllerOptions::new(repo_root(), &data_dir);
    opts.legacy_config = legacy;
    opts.log_file = log_file;
    opts.version = "1.2.3".to_string();
    let ctrl = Controller::with_source(opts, source.clone())
        .unwrap_or_else(|e| panic!("khong tao duoc controller: {e}"));
    // Windows: bo chon mac dinh mo hop thoai that va lam test treo.
    ctrl.set_picker(std::sync::Arc::new(NoPicker));
    (ctrl, data_dir)
}

const LCD_VID: u16 = 0x0B05;
const LCD_PID: u16 = 0x1D93;
const CPU_SENSOR: &str = "[Tổng hợp] CPU Package (Tctl/Tdie)";
const FPS_SENSOR: &str = "[Tổng hợp] FPS (game đang chạy)";

fn fake_lcd_device() -> FakeHidDevice {
    FakeHidDevice::new(HidInfo {
        path: "fake-lcd".to_string(),
        vid: LCD_VID,
        pid: LCD_PID,
        interface_number: 1,
        usage_page: 0,
        usage: 0,
        product: "FAKE-LCD".to_string(),
        serial: "SER-LCD".to_string(),
    })
    .with_script(FakeScript::new())
}

fn open_mb_lcd_gate() -> WriteGate {
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::MbLcd);
    gate
}

/// Controller co man LCD 5" gia va runner chay tay (dong bo trong test).
fn make_device_controller(
    name: &str,
    source: &std::sync::Arc<FakeSource>,
) -> (std::sync::Arc<Controller>, PathBuf) {
    let data_dir = temp_dir(name);
    let gate = open_mb_lcd_gate();
    let clock: std::sync::Arc<dyn Clock> =
        std::sync::Arc::new(FakeClock::at(1_766_000_000.0));
    let hid = std::sync::Arc::new(FakeHidBus::with_devices(
        gate.clone(),
        vec![fake_lcd_device()],
    ));
    let bulk = std::sync::Arc::new(FakeBulkBus::new(gate.clone()));
    let set = DeviceSet::attached(hid, bulk, clock, gate, false).with_manual_runners();
    let mut opts = ControllerOptions::new(repo_root(), &data_dir);
    opts.legacy_config = None;
    opts.log_file = None;
    opts.version = "1.2.3".to_string();
    let ctrl = Controller::with_devices(opts, source.clone(), set)
        .unwrap_or_else(|e| panic!("khong tao duoc controller thiet bi: {e}"));
    ctrl.set_picker(std::sync::Arc::new(NoPicker));
    (ctrl, data_dir)
}

fn live_row(sensor: &str) -> Value {
    json!({"sensor": sensor, "label": "X"})
}

/// Ap dung mode 4 (Hardware Monitor) voi theme va danh sach cam bien.
fn apply_hwmon(ctrl: &Controller, theme: i64, sensors: &[&str]) {
    let rows: Vec<Value> = sensors.iter().map(|s| live_row(*s)).collect();
    let res = call(
        ctrl,
        "mb_lcd_apply",
        &[json!({
            "mode": 4,
            "brightness": 70,
            "live": {"theme": theme, "rows": rows}
        })],
    )
    .expect("mb_lcd_apply");
    assert_eq!(res["ok"], json!(true), "mb_lcd_apply that bai: {res}");
}

fn mb_live_running(ctrl: &Controller) -> bool {
    let poll = call(ctrl, "poll", &[]).expect("poll");
    poll.get("mb_live_running")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn logs_text(ctrl: &Controller) -> String {
    ctrl.get_logs()
        .get("logs")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn load_fixture() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("ui.json");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("doc fixture: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("fixture JSON: {e}"))
}

fn type_of(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_f64() => "float",
        Value::Number(_) => "int",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// Kiem cung khoa va kieu voi fixture; null duoc coi la thieu gia tri (khop moi kieu).
fn assert_shape(actual: &Value, expected: &Value, path: &str) {
    if actual.is_null() || expected.is_null() {
        return;
    }
    match (actual, expected) {
        (Value::Object(a), Value::Object(e)) => {
            if a.is_empty() {
                // map du lieu dong (vd fan_targets khi chua chay FanRunner) duoc rong
                return;
            }
            for (k, ev) in e.iter() {
                assert!(
                    a.contains_key(k),
                    "thieu khoa `{path}.{k}` so voi fixture"
                );
                match a.get(k) {
                    Some(av) => assert_shape(av, ev, &format!("{path}.{k}")),
                    None => {}
                }
            }
            for k in a.keys() {
                assert!(
                    e.contains_key(k),
                    "thua khoa `{path}.{k}` so voi fixture"
                );
            }
        }
        (Value::Array(a), Value::Array(e)) => {
            if a.is_empty() || e.is_empty() {
                return;
            }
            for (i, av) in a.iter().enumerate() {
                let ev = &e[i % e.len()];
                assert_shape(av, ev, &format!("{path}[{i}]"));
            }
            for (i, ev) in e.iter().enumerate() {
                let av = &a[i % a.len()];
                assert_shape(av, ev, &format!("{path}[fixture {i}]"));
            }
        }
        _ => {
            let at = type_of(actual);
            let et = type_of(expected);
            if at != et {
                // so nguyen/so thuc: chap nhan neu cung la so va gia tri bang nhau ve kieu JSON
                panic!(
                    "sai kieu tai {path}: actual={} ({at}) expected={} ({et})",
                    actual, expected
                );
            }
        }
    }
}

fn call(ctrl: &Controller, name: &str, args: &[Value]) -> Result<Value, ApiError> {
    ctrl.call(name, args)
}

#[test]
fn bootstrap_telemetry_poll_match_fixture_shape() {
    let fixture = load_fixture();
    let source = std::sync::Arc::new(FakeSource::new());
    source.set_now(1_798_113_600.0);
    source.set_mono(1_000.0);
    source.set_sensors(json!({
        "[Tổng hợp] CPU Package (Tctl/Tdie)": [54.5, "°C"],
        "[Tổng hợp] RAM nóng nhất (SPD Hub)": [41.2, "°C"],
        "[Tự đọc] CPU / Clock": [5450.0, "MHz"],
        "[Tự đọc] CPU / Package Power": [78.4, "W"],
        "[Tổng hợp] Nhiệt nước làm mát": [31.2, "°C"],
    }));
    source.set_gpu(json!({
        "temp": 44.0, "pw": 115.0, "clk": 2760.0, "use": 28.0,
        "mu": 42.0, "fan": 0.0, "mclk": 15001.0
    }));
    source.set_leak(fixture["poll"]["aqua"]["leak"].clone());
    source.set_d5(fixture["poll"]["aqua"]["d5"].clone());
    source.set_turzx(fixture["poll"]["turzx"].clone());

    // Dung cau hinh giong fixture de so hinh dang `cfg`.
    let (ctrl, data_dir) = make_controller("shape", &source, None, None);
    fs::write(
        data_dir.join("config.json"),
        serde_json::to_string(&fixture["bootstrap"]["cfg"]).unwrap(),
    )
    .unwrap();
    drop(ctrl);
    let source2 = std::sync::Arc::new(FakeSource::new());
    source2.set_now(1_798_113_600.0);
    source2.set_mono(1_000.0);
    source2.set_sensors(json!({
        "[Tổng hợp] CPU Package (Tctl/Tdie)": [54.5, "°C"],
        "[Tổng hợp] RAM nóng nhất (SPD Hub)": [41.2, "°C"],
        "[Tự đọc] CPU / Clock": [5450.0, "MHz"],
        "[Tự đọc] CPU / Package Power": [78.4, "W"],
        "[Tổng hợp] Nhiệt nước làm mát": [31.2, "°C"],
    }));
    source2.set_gpu(json!({
        "temp": 44.0, "pw": 115.0, "clk": 2760.0, "use": 28.0,
        "mu": 42.0, "fan": 0.0, "mclk": 15001.0
    }));
    source2.set_leak(fixture["poll"]["aqua"]["leak"].clone());
    source2.set_d5(fixture["poll"]["aqua"]["d5"].clone());
    source2.set_turzx(fixture["poll"]["turzx"].clone());
    source2.set_storage(fixture["poll_ssd"].clone());
    let mut opts = ControllerOptions::new(repo_root(), &data_dir);
    opts.legacy_config = None;
    opts.log_file = None;
    opts.version = "1.2.3".to_string();
    let ctrl = Controller::with_source(opts, source2.clone())
        .unwrap_or_else(|e| panic!("tao controller shape: {e}"));

    ctrl.tick_gpu();
    ctrl.tick_sensors();
    let boot = call(&ctrl, "bootstrap", &[]).expect("bootstrap");
    let poll = call(&ctrl, "poll", &[]).expect("poll");

    assert_shape(&boot, &fixture["bootstrap"], "bootstrap");
    assert_shape(&poll, &fixture["poll"], "poll");
    assert_shape(
        &boot["telemetry"],
        &fixture["bootstrap"]["telemetry"],
        "bootstrap.telemetry",
    );

    // Gia tri so lieu that tu nguon gia
    assert_eq!(poll["cpu_temp"], json!(54.5));
    assert_eq!(poll["ram_temp"], json!(41.2));
    assert_eq!(poll["cpu_clock"], json!(5450));
    assert_eq!(poll["cpu_power"], json!(78));
    assert_eq!(poll["gpu_temp"], json!(44));
    assert_eq!(poll["gpu_power"], json!(115));
    assert_eq!(poll["gpu_clock"], json!(2760));
    assert_eq!(poll["gpu_usage"], json!(28));
    assert_eq!(poll["gpu_vram"], json!(42));
    assert_eq!(poll["gpu_mclock"], json!(15001));
    assert_eq!(poll["status"]["vga_sensor"]["ok"], json!(true));
    assert_eq!(poll["turzx"]["connected"], json!(true));
    assert_eq!(poll["water"]["temp"], json!(31.2));
    assert_eq!(boot["app"]["name"], json!("Astryx"));
    assert_eq!(boot["app"]["version"], json!("1.2.3"));
    let _ = fs::remove_dir_all(&data_dir);
}

#[test]
fn sensor_value_lost_then_comes_back() {
    let source = std::sync::Arc::new(FakeSource::new());
    source.set_now(1_000.0);
    source.set_mono(1_000.0);
    source.set_sensors(json!({
        "[Tổng hợp] CPU Package (Tctl/Tdie)": [50.0, "°C"],
        "[Tự đọc] CPU / Clock": [5000.0, "MHz"],
    }));
    let (ctrl, data_dir) = make_controller("lost", &source, None, None);

    ctrl.tick_sensors();
    let p1 = call(&ctrl, "poll", &[]).expect("poll 1");
    assert_eq!(p1["cpu_temp"], json!(50.0));
    assert_eq!(p1["cpu_clock"], json!(5000));

    // Cam bien mat: khong co du lieu moi, dong ho qua TTL 15 s
    source.set_sensors(json!({}));
    source.set_now(1_030.0);
    source.set_mono(1_030.0);
    ctrl.tick_sensors();
    let p2 = call(&ctrl, "poll", &[]).expect("poll 2");
    assert!(p2["cpu_clock"].is_null(), "xung nhip cu phai het han: {p2}");
    // nhiet cu van giu nhu ban goc (chi _read_cpu_temp/_read_fan_temps dung TTL)
    assert_eq!(p2["cpu_temp"], json!(50.0));

    // Cam bien co lai
    source.set_sensors(json!({
        "[Tổng hợp] CPU Package (Tctl/Tdie)": [55.0, "°C"],
        "[Tự đọc] CPU / Clock": [5200.0, "MHz"],
    }));
    source.set_now(1_035.0);
    source.set_mono(1_035.0);
    ctrl.tick_sensors();
    let p3 = call(&ctrl, "poll", &[]).expect("poll 3");
    assert_eq!(p3["cpu_temp"], json!(55.0));
    assert_eq!(p3["cpu_clock"], json!(5200));
    let _ = fs::remove_dir_all(&data_dir);
}

#[test]
fn draft_not_written_to_config_file() {
    let source = std::sync::Arc::new(FakeSource::new());
    let (ctrl, data_dir) = make_controller("draft", &source, None, None);
    let cfg_path = data_dir.join("config.json");

    // Sua nhap nuoc, chua ap dung
    let r = call(
        &ctrl,
        "water_save",
        &[json!({"source": "TMP_SOURCE", "alarm_temp": 45.0}), json!(false)],
    )
    .expect("water_save draft");
    assert_eq!(r["ok"], json!(true));
    assert_eq!(r["water"]["source"], json!("TMP_SOURCE"));

    let saved: Value =
        serde_json::from_str(&fs::read_to_string(&cfg_path).expect("config.json")).expect("json");
    assert_ne!(
        saved["water"]["source"],
        json!("TMP_SOURCE"),
        "nhap chua ap dung khong duoc vao file"
    );
    assert_eq!(saved["water"]["source"], json!("auto"));

    // Nhom giao dien khong phai nhap thi luu ngay
    let r = call(&ctrl, "set_ui_theme", &[json!("light")]).expect("set_ui_theme");
    assert_eq!(r["ok"], json!(true));
    let saved: Value =
        serde_json::from_str(&fs::read_to_string(&cfg_path).expect("config.json")).expect("json");
    assert_eq!(saved["ui_theme"], json!("light"));

    // Ap dung thi moi vao file
    let r = call(
        &ctrl,
        "water_save",
        &[json!({"source": "TMP_SOURCE", "alarm_temp": 45.0}), json!(true)],
    )
    .expect("water_save applied");
    assert_eq!(r["ok"], json!(true));
    let saved: Value =
        serde_json::from_str(&fs::read_to_string(&cfg_path).expect("config.json")).expect("json");
    assert_eq!(saved["water"]["source"], json!("TMP_SOURCE"));
    assert_eq!(saved["water"]["alarm_temp"], json!(45.0));
    let _ = fs::remove_dir_all(&data_dir);
}

fn snapshot_tree(dir: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        if let Ok(rd) = fs::read_dir(&d) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.is_file() {
                    let rel = p.strip_prefix(dir).unwrap_or(&p).to_string_lossy().to_string();
                    out.push((rel, fs::read(&p).unwrap_or_default()));
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[test]
fn legacy_roglcdstudio_dir_is_never_modified() {
    let base = temp_dir("legacy");
    let legacy = base.join("RogLcdStudio");
    fs::create_dir_all(legacy.join("thumbs")).unwrap();
    let legacy_cfg = legacy.join("config.json");
    fs::write(
        &legacy_cfg,
        serde_json::to_string_pretty(&json!({
            "mode": 4, "brightness": 77, "ui_theme": "system", "ui_skin": "astral",
            "ui_scale": 100
        }))
        .unwrap(),
    )
    .unwrap();
    fs::write(legacy.join("sysinfo.json"), "{\"cpu\": {\"name\": \"X\"}}").unwrap();
    fs::write(legacy.join("thumbs").join("slot_0.png"), b"PNG_DATA").unwrap();
    let before = snapshot_tree(&legacy);
    assert!(!before.is_empty());

    let source = std::sync::Arc::new(FakeSource::new());
    let data_dir = base.join("Astryx-rs");
    let mut opts = ControllerOptions::new(repo_root(), &data_dir);
    opts.legacy_config = Some(legacy_cfg.clone());
    opts.log_file = Some(data_dir.join("astryx.log"));
    opts.version = "1.2.3".to_string();
    let ctrl = Controller::with_source(opts.clone(), source.clone())
        .unwrap_or_else(|e| panic!("tao controller legacy: {e}"));
    // Doc cau hinh cu dung mot lan de nhap
    let boot = call(&ctrl, "bootstrap", &[]).expect("bootstrap");
    assert_eq!(boot["cfg"]["brightness"], json!(77));
    assert_eq!(boot["cfg"]["ui_skin"], json!("astral"));
    // Goi cac ham luu/cau hinh
    call(&ctrl, "set_ui_theme", &[json!("light")]).expect("theme");
    call(&ctrl, "water_save", &[json!({"source": "auto"}), json!(true)]).expect("water");
    call(&ctrl, "ssd_save", &[json!({"alert_on": true})]).expect("ssd save");
    call(&ctrl, "ssd_apply", &[]).expect("ssd apply");
    call(&ctrl, "ui_state", &[json!("mb"), json!("ram")]).expect("ui_state");
    call(&ctrl, "ssd_watch", &[json!(true)]).expect("ssd_watch");
    ctrl.shutdown();
    drop(ctrl);

    let after = snapshot_tree(&legacy);
    assert_eq!(
        before, after,
        "thu muc %APPDATA%/RogLcdStudio khong duoc doi mot byte nao"
    );

    // Cau hinh rieng da duoc ghi trong thu muc Astryx-rs
    let own = data_dir.join("config.json");
    assert!(own.is_file(), "phai co config.json rieng");
    let own_cfg: Value = serde_json::from_str(&fs::read_to_string(&own).unwrap()).unwrap();
    assert_eq!(own_cfg["ui_theme"], json!("light"));

    // Lan sau khong con can file cu (da xoa) van doc duoc cau hinh rieng
    let _ = fs::remove_file(&legacy_cfg);
    let ctrl2 = Controller::with_source(opts, source.clone())
        .unwrap_or_else(|e| panic!("tao controller lan 2: {e}"));
    let boot2 = call(&ctrl2, "bootstrap", &[]).expect("bootstrap 2");
    assert_eq!(boot2["cfg"]["ui_theme"], json!("light"));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn shutdown_while_loops_running_stops_under_3s() {
    let source = std::sync::Arc::new(FakeSource::new());
    source.set_sensors(json!({
        "[Tổng hợp] CPU Package (Tctl/Tdie)": [48.0, "°C"],
        "[Tổng hợp] Nhiệt nước làm mát": [30.0, "°C"],
    }));
    let (first_read, observed_read) = mpsc::channel();
    *source.first_read.lock().unwrap() = Some(first_read);
    let (ctrl, data_dir) = make_controller("shutdown", &source, None, None);
    ctrl.start();
    assert!(
        !source.fps_started.load(Ordering::SeqCst) && source.fps_start_ok_count() == 0,
        "khong co thiet bi/LiveRunner thi start khong duoc bat FPS"
    );
    assert_eq!(source.fps_start_failed_count(), 0, "khong duoc thu fps_start");
    observed_read
        .recv_timeout(Duration::from_secs(5))
        .expect("vòng đọc cảm biến phải chạy");
    let t0 = Instant::now();
    ctrl.shutdown();
    let elapsed = t0.elapsed();
    assert!(
        elapsed < Duration::from_secs(3),
        "dung phai duoi 3 giay, thuc te {:?}",
        elapsed
    );
    assert!(source.fps_stopped.load(Ordering::SeqCst));
    let reads_after = source.reads.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(
        reads_after,
        source.reads.load(Ordering::SeqCst),
        "vong lap phai dung han sau shutdown"
    );
    // Goi shutdown lan nua khong panic
    ctrl.shutdown();
    let _ = fs::remove_dir_all(&data_dir);
}

#[test]
fn water_info_and_save_shapes() {
    let source = std::sync::Arc::new(FakeSource::new());
    source.set_now(1_000.0);
    source.set_sensors(json!({
        "[Tổng hợp] CPU Package (Tctl/Tdie)": [55.0, "°C"],
        "[Tổng hợp] Nhiệt nước làm mát": [31.2, "°C"],
    }));
    source.set_leak(json!({
        "connected": true, "pressure_mbar": -120.0, "pressure_min": -130.0,
        "pressure_target": -120.0, "pressure_max": -100.0, "temp1": 30.0, "temp2": null,
        "pump_rpm": 3000.0, "flow_lh": 120.0, "reservoir_ml": 1000.0, "filled_ml": 900.0,
        "ts": 1_000.0
    }));
    let (ctrl, data_dir) = make_controller("water", &source, None, None);
    let info = call(&ctrl, "water_info", &[]).expect("water_info");
    assert_eq!(info["ok"], json!(true));
    assert_eq!(info["temp"], json!(31.2));
    assert_eq!(info["source"], json!("auto"));
    assert_eq!(info["leakshield"]["connected"], json!(true));
    assert!(info["history"].is_array());
    let curve = call(&ctrl, "water_default_curve", &[]).expect("curve");
    assert_eq!(curve["ok"], json!(true));
    assert!(curve["points"].is_array());
    let _ = fs::remove_dir_all(&data_dir);
}

fn extract_astryx_js_api_methods() -> Vec<String> {
    let src = fs::read_to_string(repo_root().join("astryx_api.py")).expect("doc astryx_api.py");
    let mut in_class = false;
    let mut methods = Vec::new();
    for line in src.lines() {
        let trimmed_end = line.trim_end();
        if !in_class {
            if trimmed_end.starts_with("class AstryxJsApi") {
                in_class = true;
            }
            continue;
        }
        if !trimmed_end.is_empty()
            && !trimmed_end.starts_with(' ')
            && !trimmed_end.starts_with('\t')
            && !trimmed_end.starts_with('#')
        {
            break;
        }
        if let Some(rest) = trimmed_end.strip_prefix("    def ") {
            if let Some(name) = rest.split('(').next() {
                let name = name.trim();
                if !name.is_empty() && !name.starts_with('_') {
                    methods.push(name.to_string());
                }
            }
        }
    }
    methods
}

#[test]
fn every_js_api_method_is_implemented_or_in_not_yet() {
    let py_methods = extract_astryx_js_api_methods();
    assert!(py_methods.len() >= 70, "it qua: {}", py_methods.len());
    let py_set: BTreeSet<String> = py_methods.iter().cloned().collect();
    let api_set: BTreeSet<String> = API_METHODS.iter().map(|s| s.to_string()).collect();
    assert_eq!(py_set, api_set, "API_METHODS phai khop AstryxJsApi");

    let not_yet: BTreeSet<String> = NOT_YET.iter().map(|s| s.to_string()).collect();
    let implemented: BTreeSet<String> = IMPLEMENTED.iter().map(|s| s.to_string()).collect();
    for name in &not_yet {
        assert!(
            implemented.contains(name) == false,
            "`{name}` vua co that vua trong NOT_YET"
        );
    }
    let covered: BTreeSet<String> = not_yet.union(&implemented).cloned().collect();
    assert_eq!(
        covered, py_set,
        "moi phuong thuc AstryxJsApi phai co that hoac trong NOT_YET"
    );

    let source = std::sync::Arc::new(FakeSource::new());
    let (ctrl, data_dir) = make_controller("tables", &source, None, None);

    for name in &not_yet {
        let res = call(&ctrl, name, &[]);
        match res {
            Err(e) => {
                assert_eq!(e.name, "NotImplementedError", "phuong thuc {name}");
                assert_eq!(e.message, "Bản Rust chưa làm phần này", "phuong thuc {name}");
            }
            Ok(v) => panic!("`{name}` trong NOT_YET nhung lai chay duoc: {v}"),
        }
    }

    let args_for = |name: &str| -> Vec<Value> {
        match name {
            "set_ui_theme" => vec![json!("dark")],
            "set_ui_skin" => vec![json!("rog")],
            "set_ui_scale" => vec![json!(100)],
            "notify_theme" => vec![json!("dark")],
            "set_close_to_tray" => vec![json!(true)],
            "led_temp_defaults" => vec![json!("cpu")],
            "water_save" => vec![json!({}), json!(false)],
            "ssd_watch" => vec![json!(false)],
            "ui_state" => vec![json!("home"), json!("")],
            "ssd_save" => vec![json!({})],
            _ => Vec::new(),
        }
    };
    for name in &implemented {
        let res = call(&ctrl, name, &args_for(name));
        match res {
            Ok(_) => {}
            Err(e) => {
                assert_ne!(
                    e.name, "NotImplementedError",
                    "`{name}` trong IMPLEMENTED nhung tra NOT_YET"
                );
                assert_ne!(
                    e.message, "Bản Rust chưa làm phần này",
                    "`{name}` trong IMPLEMENTED nhung tra NOT_YET"
                );
            }
        }
    }

    // Phuong thuc la -> AttributeError
    let unknown = call(&ctrl, "khong_ton_tai_xyz", &[]).unwrap_err();
    assert_eq!(unknown.name, "AttributeError");
    let _ = fs::remove_dir_all(&data_dir);
}

#[test]
fn conflict_fps_ram_tab_and_process_list() {
    let fixture = load_fixture();
    let source = std::sync::Arc::new(FakeSource::new());
    source.set_now(1_000.0);
    source.set_conflicts(vec!["Armoury Crate".to_string(), "Corsair iCUE".to_string()]);
    source.set_fps(Some(144.0));
    source.set_sensors(json!({
        "[Tổng hợp] CPU Package (Tctl/Tdie)": [50.0, "°C"],
    }));
    source.set_ram(fixture["poll_ram"].clone());
    source.set_storage(fixture["poll_ssd"].clone());
    let (ctrl, data_dir) = make_controller("tab", &source, None, None);

    assert_eq!(
        ctrl.conflicting_software(),
        vec!["Armoury Crate".to_string(), "Corsair iCUE".to_string()]
    );
    assert_eq!(ctrl.current_fps(), Some(144.0));
    ctrl.tick_sensors();

    // Tab RAM: doc RAM + danh sach tien trinh an RAM (chi doc)
    let r = call(&ctrl, "ui_state", &[json!("mb"), json!("ram")]).expect("ui_state");
    assert_eq!(r["ok"], json!(true));
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut ram = Value::Null;
    while Instant::now() < deadline {
        let poll = call(&ctrl, "poll", &[]).expect("poll");
        ram = poll["ram"].clone();
        let procs_ok = ram
            .get("procs")
            .and_then(Value::as_array)
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        if procs_ok {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(ram.is_object(), "poll.ram phai co du lieu khi mo tab RAM");
    assert_eq!(
        ram["sticks"].as_array().map(|a| a.len()),
        Some(2),
        "phai co 2 thanh RAM tu nguon gia"
    );
    assert_eq!(ram["mem"]["total"], json!(34359738368u64));
    assert!(
        ram["procs"]
            .as_array()
            .map(|a| !a.is_empty())
            .unwrap_or(false),
        "phai co danh sach tien trinh"
    );
    assert!(ram["reasons"].is_array());

    // SSD watch: tra du lieu o cung
    let r = call(&ctrl, "ssd_watch", &[json!(true)]).expect("ssd_watch");
    assert_eq!(r["ok"], json!(true));
    let poll = call(&ctrl, "poll", &[]).expect("poll ssd");
    assert_eq!(
        poll["ssd"]["drives"].as_array().map(|a| a.len()),
        Some(2)
    );
    let _ = fs::remove_dir_all(&data_dir);
}

#[test]
fn fps_session_name_is_distinct_from_python() {
    use astryx::backend::fps;
    assert_eq!(fps::SESSION_NAME, "ASTRYX_RS_FPS");
    let start = fps::start_args();
    assert!(start.iter().any(|a| a == "--session_name"));
    assert!(start.iter().any(|a| a == "ASTRYX_RS_FPS"));
    assert!(
        !start.iter().any(|a| a == "ASTRYX_FPS"),
        "khong duoc trung phien ETW voi ban Python"
    );
    assert_eq!(
        start.iter().filter(|a| *a == "--exclude").count(),
        5,
        "phai loai 5 tien trinh nhu fps_pm.EXCLUDE"
    );
    let stop = fps::stop_args();
    assert!(stop.iter().any(|a| a == "--terminate_existing_session"));
    assert!(stop
        .windows(2)
        .any(|w| w[0] == "--session_name" && w[1] == "ASTRYX_RS_FPS"));
    assert!(!stop.iter().any(|a| a == "ASTRYX_FPS"));
}

#[test]
fn khong_co_dong_fps_trong_live_thi_khong_bat_fps() {
    let source = std::sync::Arc::new(FakeSource::new());
    let (ctrl, data_dir) = make_device_controller("fps-none", &source);
    apply_hwmon(&ctrl, 0, &[CPU_SENSOR, CPU_SENSOR]);
    assert!(mb_live_running(&ctrl), "live runner phai chay voi dong thuong");
    assert_eq!(source.fps_start_ok_count(), 0, "khong duoc goi fps_start");
    assert_eq!(source.fps_start_failed_count(), 0, "khong duoc thu fps_start");
    assert_eq!(source.fps_stop_count(), 0, "khong duoc goi fps_stop");
    ctrl.step_runners(1);
    assert!(!mb_live_running(&ctrl), "runner ket thuc sau step_runners");
    assert_eq!(source.fps_stop_count(), 0, "khong giu FPS thi khong nha");
    ctrl.shutdown();
    let _ = fs::remove_dir_all(&data_dir);
}

#[test]
fn dong_fps_trong_n_rows_dau_bat_va_nha_dung_mot_lan() {
    let source = std::sync::Arc::new(FakeSource::new());
    let (ctrl, data_dir) = make_device_controller("fps-in-rows", &source);
    apply_hwmon(&ctrl, 0, &[CPU_SENSOR, FPS_SENSOR]);
    assert!(mb_live_running(&ctrl), "live runner phai chay voi dong FPS");
    assert_eq!(source.fps_start_ok_count(), 1, "FPS phai bat dung mot lan");
    assert_eq!(source.fps_start_failed_count(), 0);
    assert_eq!(source.fps_stop_count(), 0);
    ctrl.step_runners(1);
    assert!(!mb_live_running(&ctrl), "runner ket thuc sau step_runners");
    assert_eq!(source.fps_start_ok_count(), 1, "khong bat lai");
    assert_eq!(source.fps_stop_count(), 1, "nha FPS dung mot lan");
    ctrl.shutdown();
    let _ = fs::remove_dir_all(&data_dir);
}

#[test]
fn dong_fps_ngoai_n_rows_dau_khong_bat() {
    let source = std::sync::Arc::new(FakeSource::new());
    let (ctrl, data_dir) = make_device_controller("fps-out-rows", &source);
    // Theme 0 toi da 3 dong; FPS o dong hop le thu 4 => ngoai n_rows.
    apply_hwmon(
        &ctrl,
        0,
        &[CPU_SENSOR, CPU_SENSOR, CPU_SENSOR, FPS_SENSOR],
    );
    assert!(mb_live_running(&ctrl), "live runner phai chay");
    assert_eq!(source.fps_start_ok_count(), 0, "FPS ngoai n_rows khong duoc bat");
    assert_eq!(source.fps_start_failed_count(), 0);
    assert_eq!(source.fps_stop_count(), 0);
    ctrl.step_runners(1);
    assert_eq!(source.fps_stop_count(), 0);
    // Theme 3 toi da 5 dong; FPS o dong thu 4 nam trong n_rows => bat.
    apply_hwmon(
        &ctrl,
        3,
        &[CPU_SENSOR, CPU_SENSOR, CPU_SENSOR, FPS_SENSOR],
    );
    assert!(mb_live_running(&ctrl), "live runner phai chay lai");
    assert_eq!(source.fps_start_ok_count(), 1, "theme 3 n_rows=5 phai bat FPS");
    assert_eq!(source.fps_stop_count(), 0);
    ctrl.step_runners(1);
    assert!(!mb_live_running(&ctrl));
    assert_eq!(source.fps_stop_count(), 1, "nha FPS sau khi runner ket thuc");
    ctrl.shutdown();
    let _ = fs::remove_dir_all(&data_dir);
}

#[test]
fn doi_cau_hinh_fps_khong_fps_fps() {
    let source = std::sync::Arc::new(FakeSource::new());
    let (ctrl, data_dir) = make_device_controller("fps-toggle", &source);
    apply_hwmon(&ctrl, 0, &[CPU_SENSOR, FPS_SENSOR]);
    assert!(mb_live_running(&ctrl));
    assert_eq!(source.fps_start_ok_count(), 1, "lan dau bat FPS");
    assert_eq!(source.fps_stop_count(), 0);

    // Doi sang cau hinh khong co dong FPS: runner cu bi stop -> nha FPS.
    apply_hwmon(&ctrl, 0, &[CPU_SENSOR]);
    assert!(mb_live_running(&ctrl), "runner moi khong FPS van chay");
    assert_eq!(source.fps_start_ok_count(), 1, "khong bat lai khi bo dong FPS");
    assert_eq!(source.fps_stop_count(), 1, "runner cu nha FPS mot lan");

    // Quay lai cau hinh co dong FPS: bat lai.
    apply_hwmon(&ctrl, 0, &[CPU_SENSOR, FPS_SENSOR]);
    assert!(mb_live_running(&ctrl));
    assert_eq!(source.fps_start_ok_count(), 2, "bat FPS lan hai");
    assert_eq!(source.fps_stop_count(), 1, "runner khong giu FPS khong nha them");

    ctrl.step_runners(1);
    assert!(!mb_live_running(&ctrl));
    assert_eq!(source.fps_stop_count(), 2, "ket thuc runner nha FPS");
    ctrl.shutdown();
    let _ = fs::remove_dir_all(&data_dir);
}

#[test]
fn fps_start_loi_runner_van_chay_va_khong_nha() {
    let source = std::sync::Arc::new(FakeSource::new());
    let source_err = "PresentMon giả lập lỗi";
    source.set_fps_error(Some(source_err));
    let (ctrl, data_dir) = make_device_controller("fps-err", &source);
    apply_hwmon(&ctrl, 0, &[CPU_SENSOR, FPS_SENSOR]);
    assert!(mb_live_running(&ctrl), "runner van chay khi fps_start loi");
    let logs = logs_text(&ctrl);
    assert!(
        logs.contains("FPS: không bật được ("),
        "thieu log loi FPS: {logs}"
    );
    assert!(logs.contains(source_err), "log thieu thong bao loi: {logs}");
    assert_eq!(source.fps_start_failed_count(), 1, "fps_start duoc thu mot lan");
    assert_eq!(source.fps_start_ok_count(), 0, "khong co lan bat thanh cong");
    assert_eq!(
        source.fps_stop_count(),
        0,
        "khong nha FPS khi acquire that bai"
    );
    ctrl.step_runners(1);
    assert!(!mb_live_running(&ctrl), "runner ket thuc sach");
    assert_eq!(source.fps_start_failed_count(), 1);
    assert_eq!(
        source.fps_stop_count(),
        0,
        "acquire that bai thi khong co release"
    );
    ctrl.shutdown();
    let _ = fs::remove_dir_all(&data_dir);
}
