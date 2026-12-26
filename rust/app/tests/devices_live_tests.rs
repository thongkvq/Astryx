//! Test tich hop noi thiet bi: khoa ghi, khong gui byte luc khoi dong,
//! runner that, poll nhanh khi upload cham, shutdown co han cho.

use astryx::api::Backend;
use astryx::backend::devices::{parse_write_kind, DeviceSet};
use astryx::backend::files::NoPicker;
use astryx::backend::sensor_merge::SensorConfig;
use astryx::backend::source::LiveSource;
use astryx::backend::{Controller, ControllerOptions};
use astryx_device::fake::{
    FakeBulkBus, FakeCall, FakeHidBus, FakeHidDevice, FakeOp, FakeReply, FakeScript,
};
use astryx_device::io::{
    BulkBus, BulkDev, Clock, DeviceKind, HidBus, HidDev, HidInfo, IoError, IoResult, WriteGate,
};
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const LCD_VID: u16 = 0x0B05;
const LCD_PID: u16 = 0x1D93;
const AQUA_VID: u16 = 0x0C70;
const D5_PID: u16 = 0xF00E;
const LEAK_PID: u16 = 0xF014;

static SEQ: AtomicUsize = AtomicUsize::new(1);

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn temp_dir(tag: &str) -> PathBuf {
    let base = repo_root()
        .join("rust")
        .join("target")
        .join("devices-live-tests");
    let _ = fs::create_dir_all(&base);
    let p = base.join(format!(
        "{}_{}_{}",
        tag,
        std::process::id(),
        SEQ.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&p);
    let _ = fs::create_dir_all(&p);
    p
}

/// Dong ho test cho luong that: ngu that ngan nhat 1 ms, khong ghi danh sach.
#[derive(Clone)]
struct TestClock {
    wall: Arc<Mutex<f64>>,
    mono: Arc<Mutex<f64>>,
}

impl TestClock {
    fn new(wall: f64) -> TestClock {
        TestClock {
            wall: Arc::new(Mutex::new(wall)),
            mono: Arc::new(Mutex::new(0.0)),
        }
    }
}

impl Clock for TestClock {
    fn monotonic(&self) -> f64 {
        *self.mono.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn wall(&self) -> f64 {
        *self.wall.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn sleep(&self, seconds: f64) {
        thread::sleep(Duration::from_millis(1));
        let s = if seconds.is_finite() && seconds > 0.0 {
            seconds
        } else {
            0.0
        };
        *self.mono.lock().unwrap_or_else(|e| e.into_inner()) += s;
        *self.wall.lock().unwrap_or_else(|e| e.into_inner()) += s;
    }
}

struct StaticSource {
    now: f64,
    mono: f64,
}

impl LiveSource for StaticSource {
    fn read_sensor_parts(&self, _cfg: &SensorConfig) -> Value {
        Value::Object(Map::new())
    }
    fn now(&self) -> f64 {
        self.now
    }
    fn mono(&self) -> f64 {
        self.mono
    }
    fn tz_offset_secs(&self) -> i64 {
        0
    }
    fn aquasuite_running(&self) -> bool {
        false
    }
}

fn ctrl_opts(dir: &Path) -> ControllerOptions {
    let mut opts = ControllerOptions::new(repo_root(), dir);
    opts.legacy_config = None;
    opts.log_file = None;
    opts.version = "1.2.3".to_string();
    opts
}

fn open_gate() -> WriteGate {
    let gate = WriteGate::closed();
    for k in DeviceKind::ALL {
        gate.allow(k);
    }
    gate
}

fn hid_info(path: &str, vid: u16, pid: u16, interface: i32) -> HidInfo {
    HidInfo {
        path: path.to_string(),
        vid,
        pid,
        interface_number: interface,
        usage_page: 0,
        usage: 0,
        product: format!("FAKE-{pid:04X}"),
        serial: format!("SER-{pid:04X}"),
    }
}

fn lcd_device(script: FakeScript) -> FakeHidDevice {
    FakeHidDevice::new(hid_info("fake-lcd", LCD_VID, LCD_PID, 1)).with_script(script)
}

fn d5_device(script: FakeScript) -> FakeHidDevice {
    FakeHidDevice::new(hid_info("fake-d5", AQUA_VID, D5_PID, 1)).with_script(script)
}

fn leak_device(script: FakeScript) -> FakeHidDevice {
    FakeHidDevice::new(hid_info("fake-leak", AQUA_VID, LEAK_PID, 1)).with_script(script)
}

fn hid_write_count(bus: &FakeHidBus) -> usize {
    bus.ops()
        .iter()
        .filter(|op| matches!(op, FakeOp::Write { .. } | FakeOp::SendFeature { .. }))
        .count()
}

fn bulk_write_count(bus: &FakeBulkBus) -> usize {
    bus.ops()
        .iter()
        .filter(|op| matches!(op, FakeOp::Write { .. }))
        .count()
}

fn wait_until(timeout: Duration, mut f: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if f() {
            return true;
        }
        thread::sleep(Duration::from_millis(5));
    }
    f()
}

fn make_ctrl(
    dir: &Path,
    set: DeviceSet,
) -> Result<Arc<Controller>, astryx::api::ApiError> {
    let source = Arc::new(StaticSource {
        now: 1_766_000_000.0,
        mono: 0.0,
    });
    let ctrl = Controller::with_devices(ctrl_opts(dir), source, set)?;
    ctrl.set_picker(Arc::new(NoPicker));
    Ok(ctrl)
}

fn fake_direct_devices(
    gate: &WriteGate,
    clock: Arc<TestClock>,
    hid_devs: Vec<FakeHidDevice>,
) -> (Arc<FakeHidBus>, Arc<FakeBulkBus>, DeviceSet) {
    let hid = Arc::new(FakeHidBus::with_devices(gate.clone(), hid_devs));
    let bulk = Arc::new(FakeBulkBus::new(gate.clone()));
    let set = DeviceSet::attached(
        hid.clone(),
        bulk.clone(),
        clock,
        gate.clone(),
        false,
    );
    (hid, bulk, set)
}

#[test]
fn khong_co_co_thi_khong_gui_byte_nao_trong_moi_kich_ban() {
    let dir = temp_dir("no-flag");
    let gate = WriteGate::closed();
    let clock = Arc::new(TestClock::new(1_766_000_000.0));
    let (hid, bulk, set) = fake_direct_devices(
        &gate,
        clock,
        vec![
            lcd_device(FakeScript::new()),
            d5_device(FakeScript::new()),
            leak_device(FakeScript::new()),
        ],
    );
    let ctrl = match make_ctrl(&dir, set) {
        Ok(c) => c,
        Err(e) => panic!("tao controller: {} {}", e.name, e.message),
    };
    ctrl.start();
    thread::sleep(Duration::from_millis(30));
    let calls: Vec<(&str, Value)> = vec![
        ("mb_lcd_apply", json!([{"mode": 4, "brightness": 80}])),
        ("mb_lcd_scan_sensors", json!([])),
        ("mb_lcd_upload_image", json!([{"path": "missing.png"}])),
        ("mb_lcd_delete_slot", json!([1])),
        ("mb_lcd_clear_slots", json!([])),
        ("turzx_apply", json!([])),
        ("aqua_info", json!([false])),
        ("aqua_info", json!([true])),
        ("aqua_set_channel", json!(["pump", {"mode": "manual", "pct": 50}])),
        ("aqua_set_light", json!(["d5", {"brightness": 50}])),
        (
            "aqua_set_rgb",
            json!(["leak", "ring", {"effect": "rainbow", "colors": []}]),
        ),
        ("aqua_restore", json!(["d5"])),
        ("rescan_all", json!([])),
        ("poll", json!([])),
        ("bootstrap", json!([])),
        ("ui_state", json!(["home", ""])),
    ];
    for (name, args) in &calls {
        let a = args.as_array().cloned().unwrap_or_default();
        let _ = ctrl.call(name, &a);
    }
    thread::sleep(Duration::from_millis(30));
    ctrl.shutdown();
    assert_eq!(hid_write_count(&hid), 0, "hid co lenh ghi");
    assert_eq!(bulk_write_count(&bulk), 0, "bulk co lenh ghi");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn co_co_nhung_khong_apply_saved_thi_khong_ghi_luc_khoi_dong_va_tat() {
    let dir = temp_dir("no-apply-saved");
    let gate = open_gate();
    let clock = Arc::new(TestClock::new(1_766_000_000.0));
    let (hid, bulk, set) = fake_direct_devices(
        &gate,
        clock,
        vec![
            lcd_device(FakeScript::new()),
            d5_device(FakeScript::new()),
            leak_device(FakeScript::new()),
        ],
    );
    let ctrl = match make_ctrl(&dir, set) {
        Ok(c) => c,
        Err(e) => panic!("tao controller: {} {}", e.name, e.message),
    };
    let before = ctrl.applied_snapshot();
    ctrl.start();
    thread::sleep(Duration::from_millis(30));
    let t0 = Instant::now();
    ctrl.shutdown();
    assert!(
        t0.elapsed() < Duration::from_secs(5),
        "shutdown qua 5 giay: {:?}",
        t0.elapsed()
    );
    assert_eq!(hid_write_count(&hid), 0, "hid co lenh ghi");
    assert_eq!(bulk_write_count(&bulk), 0, "bulk co lenh ghi");
    assert_eq!(before, ctrl.applied_snapshot());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mo_turzx_khong_mo_khoa_man_lcd_5_inch() {
    let dir = temp_dir("turxz-only");
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::Turzx);
    let clock = Arc::new(TestClock::new(1_766_000_000.0));
    let (hid, bulk, set) = fake_direct_devices(
        &gate,
        clock,
        vec![lcd_device(FakeScript::new())],
    );
    let set = set.with_manual_runners();
    let ctrl = match make_ctrl(&dir, set) {
        Ok(c) => c,
        Err(e) => panic!("tao controller: {} {}", e.name, e.message),
    };
    for (name, args) in [
        ("mb_lcd_apply", json!([{"mode": 2, "brightness": 70}])),
        ("mb_lcd_delete_slot", json!([1])),
        ("mb_lcd_clear_slots", json!([])),
        ("mb_lcd_upload_image", json!([{"path": "missing.png"}])),
    ] {
        let res = match ctrl.call(name, args.as_array().map(|v| v.as_slice()).unwrap_or(&[])) {
            Ok(v) => v,
            Err(e) => panic!("{name} loi: {} {}", e.name, e.message),
        };
        let err = res.get("error").and_then(Value::as_str).unwrap_or("");
        assert!(
            err.contains("Bản thử đang khoá ghi") && err.contains("màn LCD 5") && err.contains("mb-lcd"),
            "{name} thong bao sai: {err}"
        );
    }
    assert_eq!(hid_write_count(&hid), 0, "LCD khong duoc ghi");
    assert_eq!(bulk_write_count(&bulk), 0, "LCD bulk khong duoc ghi");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ten_co_allow_write_la_bi_tu_choi() {
    for k in DeviceKind::ALL {
        assert_eq!(parse_write_kind(k.key()), Ok(k));
    }
    for bad in [
        "all", "ALL", "", "mb_lcd", "MB-LCD", "d5", "d5next ", " mb-lcd", "turzx,mb-lcd",
        "leak", "fan/all", "ramled",
    ] {
        let r = parse_write_kind(bad);
        assert!(r.is_err(), "ten la {bad:?} phai bi tu choi");
        let msg = match r {
            Err(m) => m,
            Ok(_) => String::new(),
        };
        assert!(
            msg.contains("không hợp lệ") && msg.contains(bad),
            "thong bao thieu ten: {msg}"
        );
    }
}

#[test]
fn khoa_dong_tra_loi_tieng_viet_ghi_log_va_giu_applied() {
    let dir = temp_dir("lock-msg");
    let gate = WriteGate::closed();
    let clock = Arc::new(TestClock::new(1_766_000_000.0));
    let (hid, bulk, set) = fake_direct_devices(
        &gate,
        clock,
        vec![
            lcd_device(FakeScript::new()),
            d5_device(FakeScript::new()),
            leak_device(FakeScript::new()),
        ],
    );
    let set = set.with_manual_runners();
    let ctrl = match make_ctrl(&dir, set) {
        Ok(c) => c,
        Err(e) => panic!("tao controller: {} {}", e.name, e.message),
    };
    let before = ctrl.applied_snapshot();
    let cases: Vec<(&str, Value, &str, &str)> = vec![
        (
            "mb_lcd_apply",
            json!([{"mode": 2, "brightness": 60}]),
            "màn LCD 5",
            "mb-lcd",
        ),
        ("mb_lcd_delete_slot", json!([2]), "màn LCD 5", "mb-lcd"),
        ("mb_lcd_clear_slots", json!([]), "màn LCD 5", "mb-lcd"),
        (
            "mb_lcd_upload_image",
            json!([{"path": "missing.png"}]),
            "màn LCD 5",
            "mb-lcd",
        ),
        ("turzx_apply", json!([]), "màn TURZX", "turzx"),
        (
            "aqua_set_channel",
            json!(["pump", {"mode": "manual", "pct": 50}]),
            "D5 NEXT",
            "d5next",
        ),
        (
            "aqua_set_light",
            json!(["d5", {"brightness": 40}]),
            "D5 NEXT",
            "d5next",
        ),
        (
            "aqua_set_rgb",
            json!(["leak", "ring", {"effect": "rainbow", "colors": []}]),
            "LEAKSHIELD",
            "leakshield",
        ),
        ("aqua_restore", json!(["d5"]), "D5 NEXT", "d5next"),
    ];
    for (name, args, device_name, key) in &cases {
        let a = args.as_array().cloned().unwrap_or_default();
        let res = match ctrl.call(name, &a) {
            Ok(v) => v,
            Err(e) => panic!("{name} loi: {} {}", e.name, e.message),
        };
        assert_eq!(res.get("ok").and_then(Value::as_bool), Some(false), "{name}");
        let err = res.get("error").and_then(Value::as_str).unwrap_or("");
        assert!(
            err.contains("Bản thử đang khoá ghi")
                && err.contains(device_name)
                && err.contains(&format!("--allow-write {key}")),
            "{name} thong bao sai: {err}"
        );
        let logs = ctrl.get_logs();
        let text = logs.to_string();
        assert!(text.contains("Bản thử đang khoá ghi"), "{name} khong ghi log");
    }
    let logs = ctrl.get_logs().to_string();
    assert!(logs.contains("Bản thử đang khoá ghi"));
    assert_eq!(before, ctrl.applied_snapshot());
    assert_eq!(hid_write_count(&hid), 0);
    assert_eq!(bulk_write_count(&bulk), 0);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn live_runner_dung_va_khoi_dong_lai_va_poll_nhanh() {
    let dir = temp_dir("live-runner");
    let gate = open_gate();
    let clock = Arc::new(TestClock::new(1_766_000_000.0));
    let (hid, _bulk, set) = fake_direct_devices(
        &gate,
        clock,
        vec![lcd_device(FakeScript::new())],
    );
    let ctrl = match make_ctrl(&dir, set) {
        Ok(c) => c,
        Err(e) => panic!("tao controller: {} {}", e.name, e.message),
    };
    let apply = |mode: i64| {
        let args = [json!({"mode": mode, "mode_index": 0, "brightness": 70})];
        let res = match ctrl.call("mb_lcd_apply", &args) {
            Ok(v) => v,
            Err(e) => panic!("mb_lcd_apply: {} {}", e.name, e.message),
        };
        assert_eq!(res.get("ok").and_then(Value::as_bool), Some(true), "{res}");
    };
    let live_running = || -> bool {
        let t = match ctrl.call("poll", &[]) {
            Ok(v) => v,
            Err(_) => return false,
        };
        t.get("mb_live_running").and_then(Value::as_bool).unwrap_or(false)
    };
    apply(4);
    assert!(
        wait_until(Duration::from_secs(2), || live_running()),
        "live runner khong bat"
    );
    assert!(
        wait_until(Duration::from_secs(2), || hid_write_count(&hid) > 0),
        "live runner khong day du lieu"
    );
    let t0 = Instant::now();
    let _ = ctrl.call("poll", &[]);
    assert!(t0.elapsed() < Duration::from_millis(50), "poll khi live cham");
    apply(1);
    assert!(
        wait_until(Duration::from_secs(2), || !live_running()),
        "live runner khong dung khi doi che do"
    );
    let stopped_count = hid_write_count(&hid);
    thread::sleep(Duration::from_millis(250));
    assert_eq!(
        stopped_count,
        hid_write_count(&hid),
        "live runner van ghi sau khi dung"
    );
    apply(4);
    assert!(
        wait_until(Duration::from_secs(2), || live_running()),
        "live runner khong khoi dong lai"
    );
    apply(0);
    assert!(
        wait_until(Duration::from_secs(2), || !live_running()),
        "live runner khong dung khi tat man"
    );
    let t0 = Instant::now();
    ctrl.shutdown();
    assert!(t0.elapsed() < Duration::from_secs(4), "shutdown qua lau");
    let _ = fs::remove_dir_all(&dir);
}

// ---- HID gia cho upload cham: tra ACK theo hang doi, doc rong ngu qua TestClock.

struct QueueHidBus {
    gate: WriteGate,
    clock: Arc<TestClock>,
    info: HidInfo,
    replies: Arc<Mutex<VecDeque<Option<Vec<u8>>>>>,
    writes: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl HidBus for QueueHidBus {
    fn enumerate(&self, _vid: u16, _pid: u16) -> IoResult<Vec<HidInfo>> {
        Ok(vec![self.info.clone()])
    }
    fn open(&self, path: &str, _kind: DeviceKind) -> IoResult<Box<dyn HidDev>> {
        if path != self.info.path {
            return Err(IoError::NotFound(format!("không thấy thiết bị HID {path}")));
        }
        Ok(Box::new(QueueHidDev {
            gate: self.gate.clone(),
            clock: Arc::clone(&self.clock),
            replies: Arc::clone(&self.replies),
            writes: Arc::clone(&self.writes),
        }))
    }
}

struct QueueHidDev {
    gate: WriteGate,
    clock: Arc<TestClock>,
    replies: Arc<Mutex<VecDeque<Option<Vec<u8>>>>>,
    writes: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl HidDev for QueueHidDev {
    fn write(&mut self, data: &[u8]) -> IoResult<usize> {
        self.gate.check(DeviceKind::MbLcd)?;
        self.writes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(data.to_vec());
        Ok(data.len())
    }
    fn read(&mut self, max_len: usize, timeout_ms: u32) -> IoResult<Vec<u8>> {
        let next = self
            .replies
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front();
        match next {
            Some(Some(bytes)) => Ok(bytes.into_iter().take(max_len).collect()),
            _ => {
                self.clock.sleep(timeout_ms as f64 / 1000.0);
                Ok(Vec::new())
            }
        }
    }
    fn get_feature(&mut self, _report_id: u8, len: usize) -> IoResult<Vec<u8>> {
        Ok(vec![0; len])
    }
    fn send_feature(&mut self, data: &[u8]) -> IoResult<usize> {
        self.gate.check(DeviceKind::MbLcd)?;
        self.writes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(data.to_vec());
        Ok(data.len())
    }
}

struct SlowBulkBus {
    gate: WriteGate,
    started: Mutex<Option<mpsc::Sender<()>>>,
}

struct SlowBulkDev {
    gate: WriteGate,
    started: Option<mpsc::Sender<()>>,
}

impl BulkBus for SlowBulkBus {
    fn open(
        &self,
        _vid: u16,
        _pid: u16,
        _interface: u8,
        _kind: DeviceKind,
    ) -> IoResult<Box<dyn BulkDev>> {
        let started = self
            .started
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        Ok(Box::new(SlowBulkDev {
            gate: self.gate.clone(),
            started,
        }))
    }
}

impl BulkDev for SlowBulkDev {
    fn endpoints(&self) -> (Option<u8>, Option<u8>) {
        (Some(0x02), Some(0x81))
    }
    fn write(&mut self, _ep: u8, data: &[u8], _timeout_ms: u32) -> IoResult<usize> {
        self.gate.check(DeviceKind::MbLcd)?;
        if let Some(tx) = self.started.take() {
            let _ = tx.send(());
        }
        thread::sleep(Duration::from_millis(250));
        Ok(data.len())
    }
    fn read(&mut self, _ep: u8, _max_len: usize, _timeout_ms: u32) -> IoResult<Vec<u8>> {
        Err(IoError::Timeout)
    }
}

fn ack(bytes: &[u8]) -> Option<Vec<u8>> {
    Some(bytes.to_vec())
}

#[test]
fn poll_duoi_50ms_khi_dang_tai_anh_voi_thiet_bi_cham() {
    let dir = temp_dir("slow-upload");
    let gate = open_gate();
    let clock = Arc::new(TestClock::new(1_766_000_000.0));
    let replies = vec![
        None,
        ack(&[0xEE, 0x12]),
        None,
        None,
        ack(&[0xEE, 0x13, 0x00, 0x01]),
        None,
        ack(&[0xEE, 0x14]),
        ack(&[0xEE, 0x13, 0x00, 0xFF]),
    ];
    let queue = Arc::new(Mutex::new(replies.into_iter().collect::<VecDeque<_>>()));
    let writes = Arc::new(Mutex::new(Vec::new()));
    let hid = Arc::new(QueueHidBus {
        gate: gate.clone(),
        clock: Arc::clone(&clock),
        info: hid_info("fake-lcd", LCD_VID, LCD_PID, 1),
        replies: queue,
        writes,
    });
    let (tx, rx) = mpsc::channel();
    let bulk = Arc::new(SlowBulkBus {
        gate: gate.clone(),
        started: Mutex::new(Some(tx)),
    });
    let set = DeviceSet::attached(hid, bulk, clock, gate, false);
    let ctrl = match make_ctrl(&dir, set) {
        Ok(c) => c,
        Err(e) => panic!("tao controller: {} {}", e.name, e.message),
    };
    let rgb = vec![120u8; 8 * 8 * 3];
    let jpg = match astryx_device::jpeg::encode(&rgb, 8, 8, 90) {
        Ok(v) => v,
        Err(e) => panic!("encode jpeg: {e}"),
    };
    let img_path = dir.join("pic.jpg");
    let _ = fs::write(&img_path, &jpg);
    let args = [json!({"path": img_path.to_string_lossy(), "slot": 3})];
    let res = match ctrl.call("mb_lcd_upload_image", &args) {
        Ok(v) => v,
        Err(e) => panic!("upload: {} {}", e.name, e.message),
    };
    assert_eq!(res.get("ok").and_then(Value::as_bool), Some(true), "{res}");
    match rx.recv_timeout(Duration::from_secs(3)) {
        Ok(()) => {}
        Err(e) => panic!("upload khong toi luot ghi bulk: {e}"),
    }
    let t0 = Instant::now();
    let poll = ctrl.call("poll", &[]);
    let elapsed = t0.elapsed();
    assert!(poll.is_ok(), "poll loi: {:?}", poll.err());
    assert!(
        elapsed < Duration::from_millis(50),
        "poll mat {:?} khi upload dang ghi cham",
        elapsed
    );
    let done = wait_until(Duration::from_secs(3), || {
        let t = match ctrl.call("poll", &[]) {
            Ok(v) => v,
            Err(_) => return false,
        };
        t.pointer("/upload/active")
            .and_then(Value::as_bool)
            .map(|a| !a)
            .unwrap_or(false)
    });
    assert!(done, "upload khong ket thuc");
    let t0 = Instant::now();
    ctrl.shutdown();
    assert!(t0.elapsed() < Duration::from_secs(4), "shutdown qua lau");
    let _ = fs::remove_dir_all(&dir);
}

// ---- HID treo de thu shutdown co han cho.

struct HangGate {
    open: Mutex<bool>,
    cv: Condvar,
}

impl HangGate {
    fn release(&self) {
        let mut g = self.open.lock().unwrap_or_else(|e| e.into_inner());
        *g = true;
        self.cv.notify_all();
    }
}

struct HangHidBus {
    gate: WriteGate,
    hang: Arc<HangGate>,
    reads: Arc<AtomicUsize>,
}

struct HangHidDev {
    gate: WriteGate,
    hang: Arc<HangGate>,
    reads: Arc<AtomicUsize>,
}

impl HidBus for HangHidBus {
    fn enumerate(&self, _vid: u16, _pid: u16) -> IoResult<Vec<HidInfo>> {
        Ok(vec![
            hid_info("hang-d5", AQUA_VID, D5_PID, 1),
            hid_info("hang-leak", AQUA_VID, LEAK_PID, 1),
        ])
    }
    fn open(&self, path: &str, _kind: DeviceKind) -> IoResult<Box<dyn HidDev>> {
        if path != "hang-d5" && path != "hang-leak" {
            return Err(IoError::NotFound(format!("không thấy thiết bị HID {path}")));
        }
        Ok(Box::new(HangHidDev {
            gate: self.gate.clone(),
            hang: Arc::clone(&self.hang),
            reads: Arc::clone(&self.reads),
        }))
    }
}

impl HidDev for HangHidDev {
    fn write(&mut self, data: &[u8]) -> IoResult<usize> {
        self.gate.check(DeviceKind::D5Next)?;
        Ok(data.len())
    }
    fn read(&mut self, _max_len: usize, _timeout_ms: u32) -> IoResult<Vec<u8>> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        let mut g = self.hang.open.lock().unwrap_or_else(|e| e.into_inner());
        while !*g {
            g = match self.hang.cv.wait_timeout(g, Duration::from_millis(50)) {
                Ok((g, _)) => g,
                Err(p) => p.into_inner().0,
            };
            if *g {
                break;
            }
        }
        Ok(Vec::new())
    }
    fn get_feature(&mut self, _report_id: u8, len: usize) -> IoResult<Vec<u8>> {
        Ok(vec![0; len])
    }
    fn send_feature(&mut self, data: &[u8]) -> IoResult<usize> {
        self.gate.check(DeviceKind::D5Next)?;
        Ok(data.len())
    }
}

#[test]
fn shutdown_co_han_cho_khi_thiet_bi_khong_tra_loi_va_goi_hai_lan() {
    let dir = temp_dir("shutdown-hang");
    let gate = open_gate();
    let clock = Arc::new(TestClock::new(1_766_000_000.0));
    let hang = Arc::new(HangGate {
        open: Mutex::new(false),
        cv: Condvar::new(),
    });
    let reads = Arc::new(AtomicUsize::new(0));
    let hid = Arc::new(HangHidBus {
        gate: gate.clone(),
        hang: Arc::clone(&hang),
        reads: Arc::clone(&reads),
    });
    let bulk = Arc::new(FakeBulkBus::new(gate.clone()));
    let set = DeviceSet::attached(hid, bulk, clock, gate, false);
    let ctrl = match make_ctrl(&dir, set) {
        Ok(c) => c,
        Err(e) => panic!("tao controller: {} {}", e.name, e.message),
    };
    ctrl.start();
    assert!(
        wait_until(Duration::from_secs(2), || reads.load(Ordering::SeqCst) > 0),
        "bo doc khong bat dau doc"
    );
    let t0 = Instant::now();
    ctrl.shutdown();
    let first = t0.elapsed();
    assert!(
        first < Duration::from_secs(5),
        "shutdown treo qua 5 giay: {first:?}"
    );
    let t1 = Instant::now();
    ctrl.shutdown();
    assert!(
        t1.elapsed() < Duration::from_millis(500),
        "shutdown lan hai cham: {:?}",
        t1.elapsed()
    );
    hang.release();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn bo_doc_d5_va_leak_tra_snapshot_that() {
    let dir = temp_dir("readers");
    let gate = open_gate();
    let clock = Arc::new(TestClock::new(1_766_000_000.0));
    let mut d5_rep = vec![0u8; 162];
    d5_rep[0] = 1;
    d5_rep[0x57..0x59].copy_from_slice(&2550u16.to_be_bytes());
    let mut leak_rep = vec![0u8; 512];
    leak_rep[0] = 1;
    leak_rep[285..287].copy_from_slice(&2500u16.to_be_bytes());
    let mut d5_script = FakeScript::new();
    let mut leak_script = FakeScript::new();
    for _ in 0..24 {
        d5_script.push(FakeCall::Read, FakeReply::Ok(d5_rep.clone()));
        leak_script.push(FakeCall::Read, FakeReply::Ok(leak_rep.clone()));
    }
    let hid = Arc::new(FakeHidBus::with_devices(
        gate.clone(),
        vec![d5_device(d5_script), leak_device(leak_script)],
    ));
    let bulk = Arc::new(FakeBulkBus::new(gate.clone()));
    let set = DeviceSet::attached(hid, bulk, clock, gate, false);
    let ctrl = match make_ctrl(&dir, set) {
        Ok(c) => c,
        Err(e) => panic!("tao controller: {} {}", e.name, e.message),
    };
    ctrl.start();
    let ok = wait_until(Duration::from_secs(3), || {
        let t = match ctrl.call("poll", &[]) {
            Ok(v) => v,
            Err(_) => return false,
        };
        let d5_ok = t
            .pointer("/aqua/d5/connected")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let leak_ok = t
            .pointer("/aqua/leak/connected")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        d5_ok && leak_ok
    });
    assert!(ok, "bo doc khong cap nhat snapshot");
    let t = match ctrl.call("poll", &[]) {
        Ok(v) => v,
        Err(e) => panic!("poll: {} {}", e.name, e.message),
    };
    assert_eq!(
        t.pointer("/aqua/d5/coolant").and_then(Value::as_f64),
        Some(25.5)
    );
    assert_eq!(
        t.pointer("/aqua/leak/pressure_mbar").and_then(Value::as_f64),
        Some(250.0)
    );
    let t0 = Instant::now();
    ctrl.shutdown();
    assert!(t0.elapsed() < Duration::from_secs(4), "shutdown qua lau");
    let _ = fs::remove_dir_all(&dir);
}
