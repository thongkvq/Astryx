//! Runner TURZX voi so hieu phien ban cau hinh: cau hinh khong doi thi khong
//! doc/chep lai; doi cau hinh (ke ca sua tai cho) duoc nhan o vong ke tiep.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use astryx_device::clock::FakeClock;
use astryx_device::io::Clock;
use astryx_device::turzx::ScreenError;
use astryx_device::turzx_runner::{RunnerHost, StopSignal, TurzxRunner, TurzxScreen};
use astryx_render::pil::Image;
use astryx_render::turzx::Renderer;
use serde_json::{json, Value};

struct FakeStop {
    clock: Arc<FakeClock>,
}

impl StopSignal for FakeStop {
    fn is_set(&self) -> bool {
        false
    }
    fn wait(&self, seconds: f64) {
        self.clock.sleep(seconds);
    }
}

struct LogScreen {
    id: usize,
    log: Arc<Mutex<Vec<String>>>,
}

impl LogScreen {
    fn push(&self, what: &str) {
        self.log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(format!("{}:{what}", self.id));
    }
}

impl TurzxScreen for LogScreen {
    fn open(&mut self) -> Result<String, ScreenError> {
        self.push("open");
        Ok("fw".to_string())
    }
    fn close(&mut self) {
        self.push("close");
    }
    fn brightness(&mut self, level: i64) -> Result<Vec<u8>, ScreenError> {
        self.push(&format!("brightness:{level}"));
        Ok(Vec::new())
    }
    fn show_landscape(
        &mut self,
        img: &Image,
        fmt: &str,
        quality: i64,
    ) -> Result<Vec<u8>, ScreenError> {
        self.push(&format!("show:{fmt}:{quality}:{}x{}", img.width(), img.height()));
        Ok(Vec::new())
    }
    fn start_stream(
        &mut self,
        _fps: i64,
        _brightness: Option<i64>,
    ) -> Result<i64, ScreenError> {
        Ok(4096)
    }
    fn feed(&mut self, _chunk: &[u8], _last: bool) -> Result<i64, ScreenError> {
        Ok(0)
    }
    fn stream_status(&mut self) -> Result<i64, ScreenError> {
        Ok(0)
    }
    fn clear_overlay(&mut self) -> Result<(), ScreenError> {
        self.push("clear_overlay");
        Ok(())
    }
}

fn project_root() -> std::path::PathBuf {
    let mut p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn layout(name: &str, color: &str) -> Value {
    json!({
        "name": name,
        "orient": "landscape",
        "background": {"type": "color", "value": color},
        "widgets": []
    })
}

fn cfg(active: &str) -> Value {
    json!({
        "turzx": {
            "enabled": true,
            "brightness": 80,
            "rotate": 0,
            "fps": 10,
            "quota_state": "",
            "active": active,
            "layouts": {
                "a": layout("A", "#101010"),
                "b": layout("B", "#202020")
            }
        }
    })
}

fn setup() -> (
    TurzxRunner,
    Arc<FakeStop>,
    Arc<Mutex<Value>>,
    Arc<AtomicU64>,
    Arc<AtomicUsize>,
    Arc<AtomicUsize>,
    Arc<Mutex<Vec<String>>>,
) {
    let config = Arc::new(Mutex::new(cfg("a")));
    let version = Arc::new(AtomicU64::new(1));
    let calls = Arc::new(AtomicUsize::new(0));
    let screen_count = Arc::new(AtomicUsize::new(0));
    let screen_log = Arc::new(Mutex::new(Vec::<String>::new()));
    let clock = Arc::new(FakeClock::at(0.0));

    let host = RunnerHost {
        cfg_applied: {
            let config = Arc::clone(&config);
            let calls = Arc::clone(&calls);
            Box::new(move || {
                calls.fetch_add(1, Ordering::SeqCst);
                config.lock().unwrap_or_else(|e| e.into_inner()).clone()
            })
        },
        cfg_draft: Box::new(|| json!({})),
        cfg_version: {
            let version = Arc::clone(&version);
            Some(Box::new(move || version.load(Ordering::SeqCst)))
        },
        feed: Box::new(|_| {
            Ok((
                json!({"cpu_temp": 50.0, "cpu_load": 30.0}),
                json!({"cpu_temp": {"label": "CPU Temp", "unit": "°C"}}),
            ))
        }),
        screen_factory: {
            let screen_count = Arc::clone(&screen_count);
            let screen_log = Arc::clone(&screen_log);
            Box::new(move || {
                let id = screen_count.fetch_add(1, Ordering::SeqCst);
                Ok(Box::new(LogScreen {
                    id,
                    log: Arc::clone(&screen_log),
                }) as Box<dyn TurzxScreen>)
            })
        },
        log: Box::new(|_| {}),
    };
    let root = project_root();
    let renderer = Renderer::new(&root, root.join("turzx").join("fonts"));
    let runner = TurzxRunner::new(host, renderer, clock.clone());
    let stop = Arc::new(FakeStop { clock });
    (
        runner,
        stop,
        config,
        version,
        calls,
        screen_count,
        screen_log,
    )
}

#[test]
fn cau_hinh_khong_doi_thi_khong_doc_lai() {
    let (runner, stop, _config, _version, calls, screens, _log) = setup();
    for _ in 0..6 {
        runner.step(stop.as_ref());
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1, "chi doc cau hinh mot lan");
    assert_eq!(screens.load(Ordering::SeqCst), 1, "khong mo lai man");
    assert_eq!(runner.info()["active"], "a");
    assert_eq!(runner.info()["mode"], "frames");
}

#[test]
fn doi_cau_hinh_duoc_nhan_o_vong_ke_tiep_ke_ca_sua_tai_cho() {
    let (runner, stop, config, version, calls, screens, log) = setup();
    runner.step(stop.as_ref());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(screens.load(Ordering::SeqCst), 1);

    // Sua tai cho: doi mau nen cua bo cuc dang chon, tang so hieu.
    {
        let mut g = config.lock().unwrap_or_else(|e| e.into_inner());
        g["turzx"]["layouts"]["a"]["background"]["value"] = Value::String("#334455".to_string());
    }
    version.fetch_add(1, Ordering::SeqCst);
    runner.step(stop.as_ref());
    assert_eq!(calls.load(Ordering::SeqCst), 2, "doc lai ngay vong ke tiep");
    assert_eq!(screens.load(Ordering::SeqCst), 2, "mo lai man voi hinh moi");
    let lines = log.lock().unwrap_or_else(|e| e.into_inner()).clone();
    assert!(lines.contains(&"0:close".to_string()), "{lines:?}");
    assert!(lines.contains(&"1:open".to_string()), "{lines:?}");
    assert!(lines.iter().any(|l| l.starts_with("1:show:jpeg")), "{lines:?}");

    // Doi giao dien dang chon (sua tai cho o khoa `active`).
    {
        let mut g = config.lock().unwrap_or_else(|e| e.into_inner());
        g["turzx"]["active"] = Value::String("b".to_string());
    }
    version.fetch_add(1, Ordering::SeqCst);
    runner.step(stop.as_ref());
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert_eq!(screens.load(Ordering::SeqCst), 3);
    assert_eq!(runner.info()["active"], "b");

    // Khong doi so hieu thi khong doc lai nua.
    runner.step(stop.as_ref());
    runner.step(stop.as_ref());
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert_eq!(screens.load(Ordering::SeqCst), 3);
}
