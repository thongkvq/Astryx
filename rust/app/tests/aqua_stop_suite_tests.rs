//! Kiem thu tat aquasuite: trinh tu (a)(b)(c), dich vu khong co/khong dung,
//! ten gan giong, khoa ghi dong va ket qua API (gia lap, khong cham he thong that).

use astryx::api::{Backend, MockBackend};
use astryx::backend::aquasuite::{
    self, same_process_name, ServiceStatus, SuiteOps,
};
use astryx::backend::files::NoPicker;
use astryx::backend::source::{EmptySource, LiveSource};
use astryx::backend::{Controller, ControllerOptions};
use astryx::backend::devices::{DeviceSet, SystemClock};
use astryx_device::fake::{FakeBulkBus, FakeHidBus};
use astryx_device::io::{DeviceKind, WriteGate};
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const AQUA_SERVICE: &str = "Aqua Computer Service";
const AQUASUITE: &str = "aquasuite.exe";
const HELPER: &str = "AquaComputerServiceHelper.exe";

struct FakeOps {
    processes: Vec<String>,
    events: Vec<String>,
    sleeps: Vec<f64>,
    service: ServiceStatus,
    query_calls: usize,
    stop_calls: usize,
    gui_stop_after_sleeps: Option<usize>,
    service_stop_after_sleeps: Option<usize>,
    gui_close_sleeps: usize,
    service_sleeps: usize,
    close_requested: bool,
    stop_requested: bool,
    kill_removes: bool,
}

impl FakeOps {
    fn new() -> FakeOps {
        FakeOps {
            processes: Vec::new(),
            events: Vec::new(),
            sleeps: Vec::new(),
            service: ServiceStatus::Missing,
            query_calls: 0,
            stop_calls: 0,
            gui_stop_after_sleeps: None,
            service_stop_after_sleeps: None,
            gui_close_sleeps: 0,
            service_sleeps: 0,
            close_requested: false,
            stop_requested: false,
            kill_removes: true,
        }
    }

    fn has_process(&self, name: &str) -> bool {
        self.processes
            .iter()
            .any(|p| same_process_name(p, name))
    }

    fn remove_process(&mut self, name: &str) {
        self.processes.retain(|p| !same_process_name(p, name));
    }
}

impl SuiteOps for FakeOps {
    fn process_running(&mut self, name: &str) -> bool {
        self.has_process(name)
    }

    fn request_close(&mut self, name: &str) -> Result<(), String> {
        self.close_requested = true;
        self.events.push(format!("close:{name}"));
        if self.gui_stop_after_sleeps == Some(0) {
            self.remove_process(name);
        }
        Ok(())
    }

    fn kill_processes(&mut self, name: &str) -> Result<(), String> {
        self.events.push(format!("kill:{name}"));
        if self.kill_removes {
            self.remove_process(name);
        }
        Ok(())
    }

    fn query_service(&mut self, name: &str) -> Result<ServiceStatus, String> {
        self.query_calls += 1;
        if name == AQUA_SERVICE {
            Ok(self.service)
        } else {
            Ok(ServiceStatus::Missing)
        }
    }

    fn stop_service(&mut self, name: &str) -> Result<(), String> {
        self.stop_calls += 1;
        self.stop_requested = true;
        self.events.push(format!("stop:{name}"));
        if name == AQUA_SERVICE {
            if let Some(n) = self.service_stop_after_sleeps {
                self.service = if n == 0 {
                    ServiceStatus::Stopped
                } else {
                    ServiceStatus::Stopping
                };
            } else {
                self.service = ServiceStatus::Stopping;
            }
        }
        Ok(())
    }

    fn sleep(&mut self, secs: f64) {
        self.sleeps.push(secs);
        if self.close_requested && self.has_process(AQUASUITE) {
            self.gui_close_sleeps += 1;
            if let Some(n) = self.gui_stop_after_sleeps {
                if self.gui_close_sleeps >= n {
                    self.remove_process(AQUASUITE);
                }
            }
        }
        if self.stop_requested && !self.service.is_stopped() {
            self.service_sleeps += 1;
            if let Some(n) = self.service_stop_after_sleeps {
                if n > 0 && self.service_sleeps >= n {
                    self.service = ServiceStatus::Stopped;
                }
            }
        }
    }
}

fn sleep_sum(ops: &FakeOps) -> f64 {
    ops.sleeps.iter().sum()
}

#[test]
fn aqua_stop_suite_orders_gui_service_helper() {
    let mut ops = FakeOps::new();
    ops.processes = vec![AQUASUITE.to_string(), HELPER.to_string()];
    ops.service = ServiceStatus::Running;
    ops.gui_stop_after_sleeps = Some(2);
    ops.service_stop_after_sleeps = Some(2);

    let res = aquasuite::stop_suite(&mut ops);
    assert!(res.is_ok(), "phai thanh cong: {res:?}");
    assert_eq!(
        ops.events,
        vec![
            format!("close:{AQUASUITE}"),
            format!("stop:{AQUA_SERVICE}"),
            format!("kill:{HELPER}"),
        ],
        "thu tu phai la (a) dong mem -> (b) dung dich vu -> (c) helper"
    );
    assert!(ops.events.iter().all(|e| e != &format!("kill:{AQUASUITE}")));
    assert!((sleep_sum(&ops) - 0.4).abs() < 1e-6, "tong sleep {}", sleep_sum(&ops));
    assert!(ops.stop_calls == 1, "goi ControlService STOP dung 1 lan");
    assert!(ops.processes.is_empty(), "khong con tien trinh nao");
}

#[test]
fn aqua_stop_suite_service_missing_is_ok_without_stop() {
    let mut ops = FakeOps::new();
    ops.service = ServiceStatus::Missing;
    let res = aquasuite::stop_suite(&mut ops);
    assert!(res.is_ok(), "dich vu khong co coi la dat: {res:?}");
    assert_eq!(ops.stop_calls, 0, "khong goi ControlService STOP");
    assert!(ops.events.is_empty(), "khong dong cham process nao: {:?}", ops.events);
    assert!(ops.query_calls >= 1, "phai kiem tra dich vu");
    assert!(ops.sleeps.is_empty(), "khong cho khi khong co gi");
}

#[test]
fn aqua_stop_suite_service_wont_stop_fails_after_15s() {
    let mut ops = FakeOps::new();
    ops.service = ServiceStatus::Running;
    ops.service_stop_after_sleeps = None;
    let res = aquasuite::stop_suite(&mut ops);
    let err = res.expect_err("dich vu khong dung phai loi");
    assert!(
        err.contains("Aqua Computer Service") && err.contains("15"),
        "loi phai ro rang: {err}"
    );
    assert_eq!(ops.stop_calls, 1);
    assert!((sleep_sum(&ops) - 15.0).abs() < 1e-6, "tong sleep {}", sleep_sum(&ops));
    assert_eq!(ops.events, vec![format!("stop:{AQUA_SERVICE}")]);
}

#[test]
fn aqua_stop_suite_gui_close_timeout_then_kill() {
    let mut ops = FakeOps::new();
    ops.processes = vec![AQUASUITE.to_string()];
    ops.service = ServiceStatus::Stopped;
    ops.gui_stop_after_sleeps = None;
    let res = aquasuite::stop_suite(&mut ops);
    assert!(res.is_ok(), "{res:?}");
    assert_eq!(
        ops.events,
        vec![format!("close:{AQUASUITE}"), format!("kill:{AQUASUITE}")]
    );
    assert!((sleep_sum(&ops) - 5.0).abs() < 1e-6, "tong sleep {}", sleep_sum(&ops));
    assert!(ops.events.iter().all(|e| !e.starts_with("stop:")));
}

#[test]
fn aqua_stop_suite_similar_names_untouched() {
    assert!(same_process_name("AquaComputerServiceHelper.exe", "aquacomputerservicehelper.exe"));
    assert!(same_process_name("AQUASUITE.EXE", "aquasuite.exe"));
    assert!(!same_process_name("myaquasuite.exe", "aquasuite.exe"));
    assert!(!same_process_name("aquasuite.exe.bak", "aquasuite.exe"));
    assert!(!same_process_name("AquaComputerServiceHelperX.exe", "AquaComputerServiceHelper.exe"));

    let mut ops = FakeOps::new();
    ops.processes = vec![
        "myaquasuite.exe".to_string(),
        "aquasuite.exe.bak".to_string(),
        "AquaComputerServiceHelperX.exe".to_string(),
        "Aqua Computer Service X".to_string(),
    ];
    ops.service = ServiceStatus::Missing;
    let res = aquasuite::stop_suite(&mut ops);
    assert!(res.is_ok(), "{res:?}");
    assert!(ops.events.is_empty(), "ten gan giong khong bi dung: {:?}", ops.events);
    assert_eq!(ops.processes.len(), 4);
}

#[test]
fn aqua_stop_suite_default_trait_reports_not_supported() {
    let source = EmptySource;
    let err = source.aqua_stop_suite().expect_err("mac dinh phai bao khong ho tro");
    assert!(err.contains("không hỗ trợ"), "loi mac dinh: {err}");
}

// ---------------------------------------------------------------- Controller --

struct StopSource {
    running: Mutex<bool>,
    result: Mutex<Result<(), String>>,
    stop_calls: AtomicUsize,
}

impl StopSource {
    fn new(result: Result<(), String>, running: bool) -> Arc<StopSource> {
        Arc::new(StopSource {
            running: Mutex::new(running),
            result: Mutex::new(result),
            stop_calls: AtomicUsize::new(0),
        })
    }
}

impl LiveSource for StopSource {
    fn now(&self) -> f64 {
        1_766_000_000.0
    }
    fn mono(&self) -> f64 {
        0.0
    }
    fn tz_offset_secs(&self) -> i64 {
        0
    }
    fn aquasuite_running(&self) -> bool {
        *self.running.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn aqua_stop_suite(&self) -> Result<(), String> {
        self.stop_calls.fetch_add(1, Ordering::SeqCst);
        let res = self
            .result
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if res.is_ok() {
            *self.running.lock().unwrap_or_else(|e| e.into_inner()) = false;
        }
        res
    }
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn temp_dir(tag: &str) -> PathBuf {
    let base = repo_root().join("rust").join("target").join("aqua-stop-tests");
    let _ = fs::create_dir_all(&base);
    let uniq = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let p = base.join(format!("{tag}_{}_{uniq}", std::process::id()));
    let _ = fs::create_dir_all(&p);
    p
}

fn make_ctrl(
    tag: &str,
    gate: WriteGate,
    source: Arc<dyn LiveSource>,
) -> (Arc<Controller>, PathBuf) {
    let dir = temp_dir(tag);
    let mut opts = ControllerOptions::new(repo_root(), &dir);
    opts.legacy_config = None;
    opts.log_file = None;
    opts.version = "1.2.3".to_string();
    let set = DeviceSet::attached(
        Arc::new(FakeHidBus::new(gate.clone())),
        Arc::new(FakeBulkBus::new(gate.clone())),
        Arc::new(SystemClock),
        gate,
        false,
    )
    .with_manual_runners();
    let ctrl = Controller::with_devices(opts, source, set).expect("tao controller");
    ctrl.set_picker(Arc::new(NoPicker));
    (ctrl, dir)
}

fn closed_gate() -> WriteGate {
    WriteGate::closed()
}

#[test]
fn aqua_stop_suite_locked_gate_calls_nothing() {
    let source = StopSource::new(Ok(()), true);
    let (ctrl, dir) = make_ctrl("locked", closed_gate(), source.clone());
    let res = ctrl.call("aqua_stop_suite", &[]).expect("goi API");
    assert_eq!(res.get("ok").and_then(Value::as_bool), Some(false), "{res}");
    let err = res.get("error").and_then(Value::as_str).unwrap_or("");
    assert!(
        err.contains("Bản thử đang khoá ghi")
            && err.contains("D5 NEXT")
            && err.contains("--allow-write d5next"),
        "thong bao khoa giong nut Aqua khac: {err}"
    );
    assert_eq!(source.stop_calls.load(Ordering::SeqCst), 0, "khong goi buoc nao");
    let logs = ctrl.get_logs().to_string();
    assert!(logs.contains("Bản thử đang khoá ghi"), "phai ghi log khoa: {logs}");
    ctrl.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn aqua_stop_suite_open_gate_success_and_failure_shapes() {
    // D5 NEXT mo duoc phep.
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::D5Next);
    let ok_src = StopSource::new(Ok(()), true);
    let (ctrl, dir) = make_ctrl("ok-d5", gate, ok_src.clone());
    let res = ctrl.call("aqua_stop_suite", &[]).expect("goi API");
    assert_eq!(res, json!({"ok": true, "running": false}));
    assert_eq!(ok_src.stop_calls.load(Ordering::SeqCst), 1);
    assert!(!ok_src.aquasuite_running());
    let logs = ctrl.get_logs().to_string();
    assert!(logs.contains("Đã tắt aquasuite chạy ngầm."), "log ket qua: {logs}");
    ctrl.shutdown();
    let _ = fs::remove_dir_all(&dir);

    // Chi LEAKSHIELD mo cung duoc.
    let gate2 = WriteGate::closed();
    gate2.allow(DeviceKind::Leakshield);
    let leak_src = StopSource::new(Ok(()), true);
    let (ctrl2, dir2) = make_ctrl("ok-leak", gate2, leak_src.clone());
    let res2 = ctrl2.call("aqua_stop_suite", &[]).expect("goi API");
    assert_eq!(res2, json!({"ok": true, "running": false}));
    assert_eq!(leak_src.stop_calls.load(Ordering::SeqCst), 1);
    ctrl2.shutdown();
    let _ = fs::remove_dir_all(&dir2);

    // That bai: ok=false, co error, running=true (theo nguon).
    let gate3 = WriteGate::closed();
    gate3.allow(DeviceKind::D5Next);
    let fail_src = StopSource::new(Err("Dịch vụ Aqua Computer Service không dừng.".to_string()), true);
    let (ctrl3, dir3) = make_ctrl("fail", gate3, fail_src.clone());
    let res3 = ctrl3.call("aqua_stop_suite", &[]).expect("goi API");
    assert_eq!(res3.get("ok").and_then(Value::as_bool), Some(false), "{res3}");
    assert_eq!(res3.get("running").and_then(Value::as_bool), Some(true), "{res3}");
    let err3 = res3.get("error").and_then(Value::as_str).unwrap_or("");
    assert!(err3.contains("Không tắt được aquasuite") && err3.contains("không dừng"), "{err3}");
    let logs3 = ctrl3.get_logs().to_string();
    assert!(logs3.contains("Tắt aquasuite thất bại"), "log loi: {logs3}");
    ctrl3.shutdown();
    let _ = fs::remove_dir_all(&dir3);
}

#[test]
fn aqua_stop_suite_fixture_mock_clears_aquasuite() {
    let mock = MockBackend::from_value(json!({
        "bootstrap": {"cfg": {}},
        "aqua_info": {
            "ok": true,
            "live": {"d5": {"connected": true}, "leak": {"connected": true}, "aquasuite": true}
        },
        "poll": {"aqua": {"d5": {"connected": true}, "leak": {"connected": true}, "aquasuite": true}}
    }))
    .expect("mock");
    let before = mock.call("aqua_info", &[json!(false)]).unwrap();
    assert_eq!(before["live"]["aquasuite"], true);
    let res = mock.call("aqua_stop_suite", &[]).unwrap();
    assert_eq!(res, json!({"ok": true, "running": false}));
    let after = mock.call("aqua_info", &[json!(false)]).unwrap();
    assert_eq!(after["live"]["aquasuite"], false);
    let poll = mock.call("poll", &[]).unwrap();
    assert_eq!(poll["aqua"]["aquasuite"], false);
}

/// Helper dang tu thoat theo dich vu: ket thuc bao "khong co quyen", con song them
/// `exit_after` lan ngu (None = khong bao gio thoat).
struct ExitingHelper {
    alive: bool,
    exit_after: Option<usize>,
    sleeps: usize,
}

impl SuiteOps for ExitingHelper {
    fn process_running(&mut self, name: &str) -> bool {
        self.alive && same_process_name(name, HELPER)
    }
    fn request_close(&mut self, _name: &str) -> Result<(), String> {
        Ok(())
    }
    fn kill_processes(&mut self, _name: &str) -> Result<(), String> {
        Err("Không có quyền kết thúc tiến trình.".to_string())
    }
    fn query_service(&mut self, _name: &str) -> Result<ServiceStatus, String> {
        Ok(ServiceStatus::Stopped)
    }
    fn stop_service(&mut self, _name: &str) -> Result<(), String> {
        Ok(())
    }
    fn sleep(&mut self, _secs: f64) {
        self.sleeps += 1;
        if self.exit_after.is_some_and(|n| self.sleeps >= n) {
            self.alive = false;
        }
    }
}

#[test]
fn aqua_stop_suite_helper_exiting_by_itself_is_ok() {
    let mut ops = ExitingHelper { alive: true, exit_after: Some(3), sleeps: 0 };
    assert_eq!(aquasuite::stop_suite(&mut ops), Ok(()));
}

#[test]
fn aqua_stop_suite_helper_still_alive_keeps_kill_error() {
    let mut ops = ExitingHelper { alive: true, exit_after: None, sleeps: 0 };
    let err = aquasuite::stop_suite(&mut ops).unwrap_err();
    assert!(err.contains("Không có quyền"), "{err}");
}
