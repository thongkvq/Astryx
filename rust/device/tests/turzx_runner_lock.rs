//! Khoa ghi dong: runner khong gui byte nao ra man, trang thai bao ro dang khoa,
//! khong thu lai don dap.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use astryx_device::clock::FakeClock;
use astryx_device::fake::{FakeBulkBus, FakeBulkDevice, FakeOp, FakeReply, FakeScript};
use astryx_device::io::{Clock, DeviceKind, IoError, WriteGate};
use astryx_device::turzx::Screen;
use astryx_device::turzx_runner::{RunnerHost, StopSignal, TurzxRunner, TurzxScreen};
use astryx_render::turzx::Renderer;
use serde_json::{json, Value};

#[derive(Default)]
struct StopState {
    limit: Option<usize>,
    external: bool,
}

#[derive(Clone)]
struct StopAdapter {
    state: Arc<Mutex<StopState>>,
    iter: Arc<AtomicUsize>,
    clock: Arc<FakeClock>,
}

impl StopSignal for StopAdapter {
    fn is_set(&self) -> bool {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.external
            || s.limit
                .map(|l| self.iter.load(Ordering::SeqCst) >= l)
                .unwrap_or(false)
    }

    fn wait(&self, seconds: f64) {
        self.clock.sleep(seconds);
    }
}

fn project_root() -> std::path::PathBuf {
    let mut p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn cfg() -> Value {
    json!({
        "turzx": {
            "enabled": true,
            "brightness": 80,
            "rotate": 0,
            "fps": 2,
            "quota_state": "",
            "active": "a",
            "layouts": {
                "a": {
                    "name": "A",
                    "orient": "landscape",
                    "background": {"type": "color", "value": "#102030"},
                    "widgets": [
                        {"id": "b0", "type": "bar", "x": 20, "y": 20, "w": 300, "h": 40,
                         "z": 0, "props": {"source": "cpu_temp", "min": 0, "max": 100}}
                    ]
                }
            }
        }
    })
}

fn cmd_reply(cmd: u8) -> Vec<u8> {
    let mut r = vec![0u8; 512];
    r[0] = cmd;
    r[1] = 0xC8;
    r
}

fn sync_reply() -> Vec<u8> {
    let mut r = cmd_reply(10);
    r[8..8 + 15].copy_from_slice(b"turzx_0001_0015");
    r
}

fn bus(gate: WriteGate, script: FakeScript) -> FakeBulkBus {
    FakeBulkBus::with_devices(
        gate,
        vec![FakeBulkDevice::new(0x1CBE, 0x0050, 0)
            .with_endpoints(Some(1), Some(0x81))
            .with_script(script)],
    )
}

fn host_with_bus(
    bus: FakeBulkBus,
    clock: Arc<FakeClock>,
    iter: Arc<AtomicUsize>,
    loop_mode: Arc<AtomicBool>,
    logs: Arc<Mutex<Vec<String>>>,
) -> RunnerHost {
    let applied = cfg();
    let applied_lock = Arc::new(Mutex::new(applied));
    let bus_factory = Arc::new(Mutex::new(bus));
    let clock_factory = Arc::clone(&clock);
    RunnerHost {
        cfg_applied: {
            let applied_lock = Arc::clone(&applied_lock);
            Box::new(move || {
                let s = applied_lock.lock().unwrap_or_else(|e| e.into_inner());
                let v = s.clone();
                drop(s);
                if loop_mode.load(Ordering::SeqCst) {
                    iter.fetch_add(1, Ordering::SeqCst);
                }
                v
            })
        },
        cfg_draft: {
            let applied_lock = Arc::clone(&applied_lock);
            Box::new(move || applied_lock.lock().unwrap_or_else(|e| e.into_inner()).clone())
        },
        cfg_version: None,
        feed: Box::new(|_| Ok((json!({"cpu_temp": 50.0}), json!({})))),
        screen_factory: {
            let bus_factory = Arc::clone(&bus_factory);
            let clock_factory = Arc::clone(&clock_factory);
            Box::new(move || {
                let b = {
                    let g = bus_factory.lock().unwrap_or_else(|e| e.into_inner());
                    g.clone()
                };
                Ok(Box::new(Screen::new(
                    Box::new(b),
                    clock_factory.clone(),
                    0,
                )) as Box<dyn TurzxScreen>)
            })
        },
        log: Box::new(move |m: &str| {
            logs.lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(m.to_string())
        }),
    }
}

fn write_results(bus: &FakeBulkBus) -> Vec<Result<usize, IoError>> {
    bus.ops()
        .into_iter()
        .filter_map(|o| match o {
            FakeOp::Write { result, .. } => Some(result),
            _ => None,
        })
        .collect()
}

#[test]
fn khoa_ghi_dong_khong_gui_byte_khong_thu_lai_don_dap() {
    let gate = WriteGate::closed();
    let bus = bus(gate, FakeScript::new());
    let view = bus.clone();
    let clock = Arc::new(FakeClock::at(0.0));
    let iter = Arc::new(AtomicUsize::new(0));
    let loop_mode = Arc::new(AtomicBool::new(false));
    let logs = Arc::new(Mutex::new(Vec::new()));
    let host = host_with_bus(bus, clock.clone(), iter.clone(), loop_mode.clone(), logs.clone());
    let renderer = Renderer::new(project_root(), project_root().join("turzx/fonts"));
    let runner = TurzxRunner::new(host, renderer, clock.clone());
    let state = Arc::new(Mutex::new(StopState {
        limit: Some(3),
        external: false,
    }));
    let stop = StopAdapter {
        state,
        iter: iter.clone(),
        clock: clock.clone(),
    };
    loop_mode.store(true, Ordering::SeqCst);
    runner.run(&stop);
    loop_mode.store(false, Ordering::SeqCst);

    let info = runner.info();
    assert_eq!(info["state"], "locked", "info: {info}");
    let err = info["error"].as_str().unwrap_or("");
    assert!(err.contains("khoá ghi"), "loi phai bao ro dang khoa: {err}");
    assert_eq!(info["connected"], false);
    assert!(!runner.connected());

    let writes = write_results(&view);
    assert!(!writes.is_empty(), "phai co lan thu sync");
    for w in &writes {
        assert_eq!(
            *w,
            Err(IoError::WriteLocked(DeviceKind::Turzx)),
            "khong byte nao duoc ghi khi khoa dong"
        );
    }
    // 3 vong ngung: chi 1 lan mo man (lan sync), sau do cho 5 giay theo nhip 0.5s.
    assert_eq!(writes.len(), 1, "khong thu lai don dap: {writes:?}");
    assert_eq!(clock.sleeps(), vec![0.5, 0.5, 0.5]);
    let logs = logs.lock().unwrap_or_else(|e| e.into_inner()).clone();
    assert!(logs.iter().any(|m| m.contains("khoá ghi")), "logs: {logs:?}");
}

#[test]
fn thu_hoi_khoa_giua_chung_bao_ro_va_dong_man() {
    // Ca script USB cho 1 vong frames thanh cong (open, clear_overlay, brightness,
    // show JPEG). Sau do thu hoi khoa: lan show ke tiep phai thao tac that bai
    // WriteLocked, runner bao `locked` va dong man, khong ghi tiep byte nao.
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::Turzx);
    let mut script = FakeScript::new();
    script.push_read(FakeReply::timeout()); // drain luc open
    script.push_read(FakeReply::ok(sync_reply())); // sync
    script.push_read(FakeReply::timeout()); // drain sau sync
    script.push_read(FakeReply::ok(cmd_reply(123))); // clear_overlay
    script.push_read(FakeReply::timeout());
    script.push_read(FakeReply::ok(cmd_reply(102))); // anh trong suot
    script.push_read(FakeReply::timeout());
    script.push_read(FakeReply::ok(cmd_reply(14))); // brightness
    script.push_read(FakeReply::timeout());
    script.push_read(FakeReply::ok(cmd_reply(101))); // frames show
    script.push_read(FakeReply::timeout());
    let bus = bus(gate.clone(), script);
    let view = bus.clone();
    let clock = Arc::new(FakeClock::at(0.0));
    let iter = Arc::new(AtomicUsize::new(0));
    let loop_mode = Arc::new(AtomicBool::new(false));
    let logs = Arc::new(Mutex::new(Vec::new()));
    let host = host_with_bus(bus, clock.clone(), iter.clone(), loop_mode.clone(), logs.clone());
    let renderer = Renderer::new(project_root(), project_root().join("turzx/fonts"));
    let runner = TurzxRunner::new(host, renderer, clock.clone());
    let stop = StopAdapter {
        state: Arc::new(Mutex::new(StopState {
            limit: None,
            external: false,
        })),
        iter,
        clock: clock.clone(),
    };
    runner.step(&stop);
    let info1 = runner.info();
    assert_eq!(info1["state"], "ok", "info: {info1}");
    assert_eq!(info1["connected"], true);
    let writes_before = write_results(&view).len();

    gate.revoke(DeviceKind::Turzx);
    runner.close_screen();
    runner.step(&stop);
    let info2 = runner.info();
    assert_eq!(info2["state"], "locked", "info: {info2}");
    let err = info2["error"].as_str().unwrap_or("");
    assert!(err.contains("khoá ghi"), "loi: {err}");
    assert_eq!(info2["connected"], false);

    let writes = write_results(&view);
    assert!(writes.len() > writes_before);
    // Cac lan ghi sau khi thu hoi khoa deu bi tu choi; khong co byte nao di.
    for w in writes.iter().skip(writes_before) {
        assert_eq!(*w, Err(IoError::WriteLocked(DeviceKind::Turzx)));
    }
}
