//! Kiem thu tu tat aquasuite khi mo Astryx: phan quyet dinh thuan voi dong ho
//! gia, va canh noi Controller (nguon gia, khong cham dich vu/tien trinh that).

use astryx::api::Backend;
use astryx::backend::aqua_autostop::{
    Action, AutoStop, SuiteState, LOG_AUTO_FAIL, LOG_AUTO_STOPPED, LOG_USER_REOPENED,
    MAX_STOP_ATTEMPTS, POLL_INTERVAL_SECS, UPTIME_GRACE_SECS,
};
use astryx::backend::devices::{DeviceSet, SystemClock};
use astryx::backend::files::NoPicker;
use astryx::backend::source::LiveSource;
use astryx::backend::{Controller, ControllerOptions};
use astryx_device::fake::{FakeBulkBus, FakeHidBus};
use astryx_device::io::{DeviceKind, WriteGate};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// ---------------------------------------------------------------- phan thuan

#[test]
fn aqua_autostop_long_running_running_stops_once_then_reopen_ignored() {
    let mut e = AutoStop::new(200.0);
    assert!(!e.is_watch(), "uptime >= 180 la may chay lau");
    let state = SuiteState::new(false, true, false);
    assert_eq!(e.next(200.0, state), Action::Stop);
    assert_eq!(e.attempts(), 0, "chua goi tat thi chua tinh");
    assert_eq!(e.note_stop(true, 200.1), Action::Done);
    assert!(e.is_finished());
    assert_eq!(e.attempts(), 1);

    // Nguoi dung bat lai sau do: da thoi han, khong tat lai.
    let reopened = SuiteState::new(true, true, true);
    assert_eq!(e.next(205.0, reopened), Action::Done);
    assert_eq!(e.attempts(), 1);
}

#[test]
fn aqua_autostop_long_running_not_running_no_stop() {
    let mut e = AutoStop::new(200.0);
    assert_eq!(e.next(200.0, SuiteState::default()), Action::Done);
    assert_eq!(e.attempts(), 0);
    assert!(e.is_finished());
}

#[test]
fn aqua_autostop_boot_service_then_helper_both_stopped() {
    // Dong ho gia: bat dau 10 s, dich vu xuat hien 13..25 s, helper xuat hien tu 31 s.
    let mut e = AutoStop::new(10.0);
    let mut t = 10.0_f64;
    let mut stops = 0_u32;
    let mut service_stopped = false;
    let mut helper_stopped = false;
    let mut guard = 0;
    loop {
        guard += 1;
        assert!(guard < 200, "vong lap vo han");
        let service = (13.0..25.0).contains(&t) && !service_stopped;
        let helper = t >= 31.0 && !helper_stopped;
        let state = SuiteState::new(false, service, helper);
        match e.next(t, state) {
            Action::Stop => {
                stops += 1;
                if state.service {
                    service_stopped = true;
                }
                if state.helper {
                    helper_stopped = true;
                }
                match e.note_stop(true, t + 0.05) {
                    Action::Wait(secs) => t += 0.05 + secs,
                    Action::Done => break,
                    other => panic!("khong mong doi: {other:?}"),
                }
            }
            Action::Wait(secs) => t += secs,
            Action::Done => break,
            Action::UserReopened => panic!("khong co user mo lai"),
        }
    }
    assert_eq!(stops, 2, "dich vu va helper moi cai bi tat mot lan");
    assert!(service_stopped && helper_stopped);
    assert!(t >= UPTIME_GRACE_SECS, "het khoang canh moi thoi: t={t}");
}

#[test]
fn aqua_autostop_boot_user_reopen_stops_watching() {
    let mut e = AutoStop::new(10.0);
    assert!(e.is_watch());
    assert_eq!(e.next(10.0, SuiteState::default()), Action::Wait(3.0));
    assert_eq!(e.next(13.0, SuiteState::default()), Action::Wait(3.0));
    // Sau lan kiem dau, aquasuite.exe xuat hien (truoc do khong co) -> user mo.
    assert_eq!(
        e.next(16.0, SuiteState::new(true, false, false)),
        Action::UserReopened
    );
    assert!(e.is_finished());
    assert_eq!(e.attempts(), 0, "khong duoc tat khi user mo lai");
    assert_eq!(
        e.next(19.0, SuiteState::new(true, false, false)),
        Action::Done
    );
}

#[test]
fn aqua_autostop_boot_window_ends_at_180s() {
    let mut e = AutoStop::new(179.0);
    assert_eq!(
        e.next(179.0, SuiteState::default()),
        Action::Wait(1.0),
        "cho den moc 180 s moi thoi"
    );
    // Het khoang canh: dich vu co chay cung khong tat nua.
    assert_eq!(
        e.next(180.0, SuiteState::new(false, true, false)),
        Action::Done
    );
    assert_eq!(e.attempts(), 0);
    assert!(e.is_finished());
}

#[test]
fn aqua_autostop_first_check_aquasuite_open_still_stops() {
    let mut e = AutoStop::new(10.0);
    let state = SuiteState::new(true, false, false);
    assert_eq!(e.next(10.0, state), Action::Stop);
    assert_eq!(
        e.note_stop(true, 10.1),
        Action::Wait((UPTIME_GRACE_SECS - 10.1).min(POLL_INTERVAL_SECS))
    );
    // Da tat sach; neu aquasuite.exe xuat hien lai thi do user mo -> thoi.
    assert_eq!(e.next(13.1, state), Action::UserReopened);
}

#[test]
fn aqua_autostop_errors_retry_max_three_total() {
    let mut e = AutoStop::new(0.0);
    let state = SuiteState::new(false, true, false);
    let mut t = 0.0_f64;
    let mut stops = 0_u32;
    let mut guard = 0;
    loop {
        guard += 1;
        assert!(guard < 200, "vong lap vo han");
        match e.next(t, state) {
            Action::Stop => {
                stops += 1;
                match e.note_stop(false, t + 0.1) {
                    Action::Wait(secs) => t += 0.1 + secs,
                    Action::Done => break,
                    other => panic!("khong mong doi: {other:?}"),
                }
            }
            Action::Wait(secs) => t += secs,
            Action::Done => break,
            Action::UserReopened => panic!("khong co user mo lai"),
        }
    }
    assert_eq!(stops, 3, "thu toi da 3 lan tong cong");
    assert_eq!(stops, MAX_STOP_ATTEMPTS);
    assert_eq!(e.attempts(), 3);
    assert!(t >= UPTIME_GRACE_SECS, "van canh den het khoang");
}

#[test]
fn aqua_autostop_error_outside_window_no_retry() {
    let mut e = AutoStop::new(200.0);
    let state = SuiteState::new(false, true, false);
    assert_eq!(e.next(200.0, state), Action::Stop);
    assert_eq!(e.note_stop(false, 200.1), Action::Done);
    assert_eq!(e.next(203.0, state), Action::Done);
    assert_eq!(e.attempts(), 1, "ngoai khoang canh khong thu lai");
}

// ---------------------------------------------------------------- Controller

#[derive(Clone, Copy, Default)]
struct FakeInner {
    uptime: f64,
    aquasuite: bool,
    service: bool,
    helper: bool,
}

struct FakeSource {
    inner: Mutex<FakeInner>,
    stop_calls: AtomicUsize,
    fail: AtomicBool,
}

impl FakeSource {
    fn new(uptime: f64, aquasuite: bool, service: bool, helper: bool) -> Arc<FakeSource> {
        Arc::new(FakeSource {
            inner: Mutex::new(FakeInner {
                uptime,
                aquasuite,
                service,
                helper,
            }),
            stop_calls: AtomicUsize::new(0),
            fail: AtomicBool::new(false),
        })
    }

    fn lock(&self) -> MutexGuard<'_, FakeInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set_running(&self, aquasuite: bool, service: bool, helper: bool) {
        let mut g = self.lock();
        g.aquasuite = aquasuite;
        g.service = service;
        g.helper = helper;
    }
}

impl LiveSource for FakeSource {
    fn now(&self) -> f64 {
        1_766_000_000.0
    }
    fn mono(&self) -> f64 {
        0.0
    }
    fn tz_offset_secs(&self) -> i64 {
        0
    }
    fn system_uptime_secs(&self) -> f64 {
        self.lock().uptime
    }
    fn aquasuite_window_running(&self) -> bool {
        self.lock().aquasuite
    }
    fn aqua_service_running(&self) -> bool {
        self.lock().service
    }
    fn aqua_helper_running(&self) -> bool {
        self.lock().helper
    }
    fn aquasuite_running(&self) -> bool {
        let g = self.lock();
        g.aquasuite || g.service || g.helper
    }
    fn aqua_stop_suite(&self) -> Result<(), String> {
        self.stop_calls.fetch_add(1, Ordering::SeqCst);
        if self.fail.load(Ordering::SeqCst) {
            return Err("lỗi giả".to_string());
        }
        let mut g = self.lock();
        g.aquasuite = false;
        g.service = false;
        g.helper = false;
        Ok(())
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
    let base = repo_root()
        .join("rust")
        .join("target")
        .join("aqua-autostop-tests");
    let _ = fs::create_dir_all(&base);
    let uniq = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let p = base.join(format!("{tag}_{}_{uniq}", std::process::id()));
    let _ = fs::create_dir_all(&p);
    p
}

fn make_opts(dir: &std::path::Path) -> ControllerOptions {
    let mut opts = ControllerOptions::new(repo_root(), dir);
    opts.legacy_config = None;
    opts.log_file = None;
    opts.version = "1.2.3".to_string();
    opts
}

fn make_ctrl(
    tag: &str,
    gate: WriteGate,
    apply_saved: bool,
    source: Arc<FakeSource>,
) -> (Arc<Controller>, PathBuf) {
    let dir = temp_dir(tag);
    let set = DeviceSet::attached(
        Arc::new(FakeHidBus::new(gate.clone())),
        Arc::new(FakeBulkBus::new(gate.clone())),
        Arc::new(SystemClock),
        gate,
        apply_saved,
    )
    .with_manual_runners();
    let ctrl = Controller::with_devices(make_opts(&dir), source, set)
        .expect("tao controller");
    ctrl.set_picker(Arc::new(NoPicker));
    (ctrl, dir)
}

fn wait_until<F: Fn() -> bool>(f: F, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if f() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn aqua_autostop_locked_gate_never_stops() {
    let gate = WriteGate::closed();
    let source = FakeSource::new(200.0, true, true, true);
    let (ctrl, dir) = make_ctrl("locked", gate, true, source.clone());
    ctrl.start();
    thread::sleep(Duration::from_millis(120));
    ctrl.shutdown();
    assert_eq!(source.stop_calls.load(Ordering::SeqCst), 0);
    let logs = ctrl.get_logs().to_string();
    assert!(!logs.contains(LOG_AUTO_STOPPED), "khong duoc ghi log tu tat: {logs}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn aqua_autostop_apply_saved_off_never_stops() {
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::D5Next);
    gate.allow(DeviceKind::Leakshield);
    let source = FakeSource::new(200.0, true, true, true);
    let (ctrl, dir) = make_ctrl("no-apply-saved", gate, false, source.clone());
    ctrl.start();
    thread::sleep(Duration::from_millis(120));
    ctrl.shutdown();
    assert_eq!(source.stop_calls.load(Ordering::SeqCst), 0);
    let logs = ctrl.get_logs().to_string();
    assert!(!logs.contains(LOG_AUTO_STOPPED), "khong duoc ghi log tu tat: {logs}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn aqua_autostop_no_devices_never_stops() {
    // Nhu --fixture / --serve: khong co DeviceSet.
    let dir = temp_dir("no-devices");
    let source = FakeSource::new(200.0, true, true, true);
    let ctrl = Controller::with_source(make_opts(&dir), source.clone())
        .expect("tao controller");
    ctrl.set_picker(Arc::new(NoPicker));
    ctrl.start();
    thread::sleep(Duration::from_millis(120));
    ctrl.shutdown();
    assert_eq!(source.stop_calls.load(Ordering::SeqCst), 0);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn aqua_autostop_long_running_stops_once_via_controller() {
    for kind in [DeviceKind::D5Next, DeviceKind::Leakshield] {
        let gate = WriteGate::closed();
        gate.allow(kind);
        let source = FakeSource::new(200.0, true, true, true);
        let (ctrl, dir) = make_ctrl("once", gate, true, source.clone());
        ctrl.start();
        assert!(
            wait_until(
                || source.stop_calls.load(Ordering::SeqCst) >= 1,
                Duration::from_secs(2)
            ),
            "luong tu tat phai goi tat voi khoa {kind:?}"
        );
        thread::sleep(Duration::from_millis(120));
        assert_eq!(source.stop_calls.load(Ordering::SeqCst), 1);
        // Log ghi sau khi lay khoa trang thai chung: cho log, khong canh gio.
        wait_until(
            || ctrl.get_logs().to_string().contains(LOG_AUTO_STOPPED),
            Duration::from_secs(2),
        );
        let logs = ctrl.get_logs().to_string();
        assert!(logs.contains(LOG_AUTO_STOPPED), "log tu tat: {logs}");

        // Co "aquasuite dang chay" trong telemetry duoc lam moi la false.
        let poll = ctrl.call("poll", &[]).expect("poll");
        assert_eq!(
            poll.get("aqua").and_then(|a| a.get("aquasuite")).and_then(Value::as_bool),
            Some(false),
            "telemetry phai thay aquasuite da tat: {poll}"
        );

        // User bat lai sau do: may chay lau da kiem mot lan xong, khong tat nua.
        source.set_running(true, true, true);
        thread::sleep(Duration::from_millis(150));
        assert_eq!(
            source.stop_calls.load(Ordering::SeqCst),
            1,
            "da thoi han thi khong tu tat lai"
        );
        ctrl.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }
}

#[test]
fn aqua_autostop_shutdown_wakes_watcher_fast() {
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::D5Next);
    // May moi khoi dong, khong co gi dang chay -> luong dang canh (cho 3 s).
    let source = FakeSource::new(30.0, false, false, false);
    let (ctrl, dir) = make_ctrl("fast-exit", gate, true, source.clone());
    ctrl.start();
    thread::sleep(Duration::from_millis(80));
    let t0 = Instant::now();
    ctrl.shutdown();
    let elapsed = t0.elapsed();
    assert!(
        elapsed < Duration::from_secs(1),
        "thoat phai danh thuc luong canh ngay, khong cho het 3 s: {elapsed:?}"
    );
    assert_eq!(source.stop_calls.load(Ordering::SeqCst), 0);
    let logs = ctrl.get_logs().to_string();
    assert!(!logs.contains(LOG_AUTO_STOPPED), "khong co gi thi khong ghi log: {logs}");
    assert!(!logs.contains(LOG_USER_REOPENED), "khong co user mo lai: {logs}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn aqua_autostop_error_logged_and_no_retry_outside_window() {
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::Leakshield);
    let source = FakeSource::new(200.0, false, true, false);
    source.fail.store(true, Ordering::SeqCst);
    let (ctrl, dir) = make_ctrl("error-once", gate, true, source.clone());
    ctrl.start();
    assert!(
        wait_until(
            || source.stop_calls.load(Ordering::SeqCst) >= 1,
            Duration::from_secs(2)
        ),
        "phai thu tat"
    );
    thread::sleep(Duration::from_millis(150));
    assert_eq!(
        source.stop_calls.load(Ordering::SeqCst),
        1,
        "ngoai khoang canh khong thu lai"
    );
    // Log ghi sau khi lay khoa trang thai chung: cho log, khong canh gio.
    wait_until(
        || ctrl.get_logs().to_string().contains(LOG_AUTO_FAIL),
        Duration::from_secs(2),
    );
    let logs = ctrl.get_logs().to_string();
    assert!(logs.contains(LOG_AUTO_FAIL), "phai ghi log loi tu tat: {logs}");
    assert!(logs.contains("lỗi giả"), "log phai co loi goc: {logs}");
    let poll = ctrl.call("poll", &[]).expect("poll");
    assert_eq!(
        poll.get("aqua").and_then(|a| a.get("aquasuite")).and_then(Value::as_bool),
        Some(true),
        "tat loi thi co 'dang chay' van true: {poll}"
    );
    ctrl.shutdown();
    let _ = fs::remove_dir_all(&dir);
}
