//! Vong lap trong thread: `start`/`stop` dung nhanh ke ca khi man dang bao hang
//! doi day (stream).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use astryx_device::io::Clock;
use astryx_device::turzx::ScreenError;
use astryx_device::turzx_runner::{RunnerHost, TurzxRunner, TurzxScreen};
use astryx_render::pil::Image;
use astryx_render::turzx::Renderer;
use serde_json::json;

struct RealClock {
    start: Instant,
    wall0: f64,
}

impl RealClock {
    fn new() -> RealClock {
        RealClock {
            start: Instant::now(),
            wall0: 1_766_000_000.0,
        }
    }
}

impl Clock for RealClock {
    fn monotonic(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    fn wall(&self) -> f64 {
        self.wall0 + self.monotonic()
    }

    fn sleep(&self, seconds: f64) {
        if seconds > 0.0 {
            std::thread::sleep(Duration::from_secs_f64(seconds));
        }
    }
}

struct FakeStreamScreen {
    start_calls: Arc<AtomicUsize>,
    feed_calls: Arc<AtomicUsize>,
    closed: Arc<AtomicUsize>,
}

impl TurzxScreen for FakeStreamScreen {
    fn open(&mut self) -> Result<String, ScreenError> {
        Ok("turzx_thread".to_string())
    }

    fn close(&mut self) {
        self.closed.fetch_add(1, Ordering::SeqCst);
    }

    fn brightness(&mut self, _level: i64) -> Result<Vec<u8>, ScreenError> {
        Ok(Vec::new())
    }

    fn show_landscape(
        &mut self,
        _img: &Image,
        _fmt: &str,
        _quality: i64,
    ) -> Result<Vec<u8>, ScreenError> {
        Ok(Vec::new())
    }

    fn start_stream(
        &mut self,
        _fps: i64,
        _brightness: Option<i64>,
    ) -> Result<i64, ScreenError> {
        self.start_calls.fetch_add(1, Ordering::SeqCst);
        Ok(4096)
    }

    fn feed(&mut self, _chunk: &[u8], _last: bool) -> Result<i64, ScreenError> {
        self.feed_calls.fetch_add(1, Ordering::SeqCst);
        // Hang doi man luon day: vong lap phai cho man nha bot (0.05s/lan).
        Ok(5)
    }

    fn stream_status(&mut self) -> Result<i64, ScreenError> {
        Ok(5)
    }

    fn clear_overlay(&mut self) -> Result<(), ScreenError> {
        Ok(())
    }
}

fn project_root() -> std::path::PathBuf {
    let mut p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn host_for(
    applied: serde_json::Value,
    feed: Box<dyn FnMut(f64) -> Result<(serde_json::Value, serde_json::Value), String> + Send>,
    factory: Box<dyn FnMut() -> Result<Box<dyn TurzxScreen>, ScreenError> + Send>,
    logs: Arc<Mutex<Vec<String>>>,
) -> RunnerHost {
    let applied_lock = Arc::new(Mutex::new(applied));
    let draft_lock = Arc::clone(&applied_lock);
    RunnerHost {
        cfg_applied: Box::new(move || {
            applied_lock
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
        }),
        cfg_draft: Box::new(move || {
            draft_lock
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
        }),
        cfg_version: None,
        feed,
        screen_factory: factory,
        log: Box::new(move |m: &str| {
            logs.lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(m.to_string())
        }),
    }
}

struct StuckScreen {
    sleep_feed: bool,
    sleep_show: bool,
    feed_calls: Arc<AtomicUsize>,
    show_calls: Arc<AtomicUsize>,
    closed: Arc<AtomicUsize>,
}

impl TurzxScreen for StuckScreen {
    fn open(&mut self) -> Result<String, ScreenError> {
        Ok("turzx_thread".to_string())
    }

    fn close(&mut self) {
        self.closed.fetch_add(1, Ordering::SeqCst);
    }

    fn brightness(&mut self, _level: i64) -> Result<Vec<u8>, ScreenError> {
        Ok(Vec::new())
    }

    fn show_landscape(
        &mut self,
        _img: &Image,
        _fmt: &str,
        _quality: i64,
    ) -> Result<Vec<u8>, ScreenError> {
        self.show_calls.fetch_add(1, Ordering::SeqCst);
        if self.sleep_show {
            std::thread::sleep(Duration::from_secs(1));
        }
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
        self.feed_calls.fetch_add(1, Ordering::SeqCst);
        if self.sleep_feed {
            std::thread::sleep(Duration::from_secs(1));
        }
        Ok(0)
    }

    fn stream_status(&mut self) -> Result<i64, ScreenError> {
        Ok(0)
    }

    fn clear_overlay(&mut self) -> Result<(), ScreenError> {
        Ok(())
    }
}

fn wait_until(cond: impl Fn() -> bool, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(4);
    while !cond() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(cond(), "cho qua lau: {what}");
}

/// Bon ham doc trang thai phai tra ve nhanh ca khi vong lap dang ke/tren man.
fn assert_reads_fast(runner: &TurzxRunner, nhan: &str) {
    let limit = Duration::from_millis(100);

    let t = Instant::now();
    let _ = runner.info();
    let d = t.elapsed();
    assert!(d < limit, "{nhan}: info() cho {d:?}");

    let t = Instant::now();
    let _ = runner.connected();
    let d = t.elapsed();
    assert!(d < limit, "{nhan}: connected() cho {d:?}");

    let t = Instant::now();
    let _ = runner.history_snapshot();
    let d = t.elapsed();
    assert!(d < limit, "{nhan}: history_snapshot() cho {d:?}");

    let t = Instant::now();
    let _ = runner.history_values("cpu_temp");
    let d = t.elapsed();
    assert!(d < limit, "{nhan}: history_values() cho {d:?}");
}

#[test]
fn stop_nhanh_khi_man_dang_bao_hang_doi_stream() {
    let root = project_root();
    let target = root.join("rust").join("target");
    let _ = std::fs::create_dir_all(&target);
    let video = target.join(format!(
        "parity-dev-runner-thread-{}.h264",
        std::process::id()
    ));
    let bytes: Vec<u8> = (0..5000u32).map(|i| (i * 37 % 251) as u8).collect();
    std::fs::write(&video, &bytes).expect("tao video gia");

    let start_calls = Arc::new(AtomicUsize::new(0));
    let feed_calls = Arc::new(AtomicUsize::new(0));
    let closed = Arc::new(AtomicUsize::new(0));

    let applied = json!({
        "turzx": {
            "enabled": true,
            "brightness": 80,
            "rotate": 0,
            "fps": 2,
            "quota_state": "",
            "active": "v",
            "layouts": {
                "v": {
                    "name": "Video",
                    "orient": "landscape",
                    "background": {
                        "type": "video",
                        "value": video.to_string_lossy(),
                        "fit": "cover"
                    },
                    "widgets": []
                }
            }
        }
    });
    let applied_lock = Arc::new(std::sync::Mutex::new(applied));
    let feed_calls_factory = Arc::clone(&feed_calls);
    let start_factory = Arc::clone(&start_calls);
    let closed_factory = Arc::clone(&closed);
    let host = RunnerHost {
        cfg_applied: {
            let applied_lock = Arc::clone(&applied_lock);
            Box::new(move || {
                applied_lock
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone()
            })
        },
        cfg_draft: {
            let applied_lock = Arc::clone(&applied_lock);
            Box::new(move || {
                applied_lock
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone()
            })
        },
        cfg_version: None,
        feed: Box::new(|_| Ok((json!({}), json!({})))),
        screen_factory: Box::new(move || {
            Ok(Box::new(FakeStreamScreen {
                start_calls: Arc::clone(&start_factory),
                feed_calls: Arc::clone(&feed_calls_factory),
                closed: Arc::clone(&closed_factory),
            }) as Box<dyn TurzxScreen>)
        }),
        log: Box::new(|_| {}),
    };
    let renderer = Renderer::new(&root, root.join("turzx").join("fonts"));
    let clock = Arc::new(RealClock::new());
    let runner = TurzxRunner::new(host, renderer, clock);
    runner.set_stop_timeout(1.0);
    runner.start();

    let deadline = Instant::now() + Duration::from_secs(3);
    while feed_calls.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        feed_calls.load(Ordering::SeqCst) > 0,
        "vong lap chua day duoc chunk nao"
    );
    assert!(start_calls.load(Ordering::SeqCst) >= 1);
    assert!(runner.running());

    let t0 = Instant::now();
    runner.stop();
    let elapsed = t0.elapsed();
    assert!(
        elapsed < Duration::from_millis(1500),
        "stop qua lau: {elapsed:?}"
    );
    assert!(!runner.running());
    assert!(closed.load(Ordering::SeqCst) >= 1);
    let info = runner.info();
    assert_eq!(info["connected"], false);
    assert_eq!(info["mode"], "stream");
    let _ = std::fs::remove_file(&video);
}

#[test]
fn doc_trang_thai_khong_cho_khi_feed_ket() {
    let root = project_root();
    let target = root.join("rust").join("target");
    let _ = std::fs::create_dir_all(&target);
    let video = target.join(format!(
        "parity-dev-runner-thread-stuck-feed-{}.h264",
        std::process::id()
    ));
    let bytes: Vec<u8> = (0..5000u32).map(|i| (i * 37 % 251) as u8).collect();
    std::fs::write(&video, &bytes).expect("tao video gia");

    let feed_calls = Arc::new(AtomicUsize::new(0));
    let show_calls = Arc::new(AtomicUsize::new(0));
    let closed = Arc::new(AtomicUsize::new(0));
    let applied = json!({
        "turzx": {
            "enabled": true,
            "brightness": 80,
            "rotate": 0,
            "fps": 2,
            "quota_state": "",
            "active": "v",
            "layouts": {
                "v": {
                    "name": "Video",
                    "orient": "landscape",
                    "background": {
                        "type": "video",
                        "value": video.to_string_lossy(),
                        "fit": "cover"
                    },
                    "widgets": []
                }
            }
        }
    });
    let feed_factory = Arc::clone(&feed_calls);
    let show_factory = Arc::clone(&show_calls);
    let closed_factory = Arc::clone(&closed);
    let host = host_for(
        applied,
        Box::new(|_| Ok((json!({"cpu_temp": 50.0}), json!({})))),
        Box::new(move || {
            Ok(Box::new(StuckScreen {
                sleep_feed: true,
                sleep_show: false,
                feed_calls: Arc::clone(&feed_factory),
                show_calls: Arc::clone(&show_factory),
                closed: Arc::clone(&closed_factory),
            }) as Box<dyn TurzxScreen>)
        }),
        Arc::new(Mutex::new(Vec::new())),
    );
    let renderer = Renderer::new(&root, root.join("turzx").join("fonts"));
    let runner = TurzxRunner::new(host, renderer, Arc::new(RealClock::new()));
    runner.set_stop_timeout(3.0);
    runner.start();

    wait_until(|| feed_calls.load(Ordering::SeqCst) > 0, "feed dau tien");
    std::thread::sleep(Duration::from_millis(30));
    assert_reads_fast(&runner, "feed ket");
    assert!(runner.info()["connected"].as_bool().unwrap_or(false));

    let t0 = Instant::now();
    runner.stop();
    let elapsed = t0.elapsed();
    assert!(
        elapsed < Duration::from_secs(2),
        "stop qua lau khi feed ket: {elapsed:?}"
    );
    assert!(!runner.running());
    assert!(closed.load(Ordering::SeqCst) >= 1);
    let info = runner.info();
    assert_eq!(info["connected"], false);
    assert_eq!(info["mode"], "stream");
    let _ = std::fs::remove_file(&video);
}

#[test]
fn doc_trang_thai_khong_cho_khi_show_ket() {
    let root = project_root();
    let feed_calls = Arc::new(AtomicUsize::new(0));
    let show_calls = Arc::new(AtomicUsize::new(0));
    let closed = Arc::new(AtomicUsize::new(0));
    let applied = json!({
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
                    "widgets": []
                }
            }
        }
    });
    let feed_factory = Arc::clone(&feed_calls);
    let show_factory = Arc::clone(&show_calls);
    let closed_factory = Arc::clone(&closed);
    let host = host_for(
        applied,
        Box::new(|_| Ok((json!({"cpu_temp": 50.0}), json!({})))),
        Box::new(move || {
            Ok(Box::new(StuckScreen {
                sleep_feed: false,
                sleep_show: true,
                feed_calls: Arc::clone(&feed_factory),
                show_calls: Arc::clone(&show_factory),
                closed: Arc::clone(&closed_factory),
            }) as Box<dyn TurzxScreen>)
        }),
        Arc::new(Mutex::new(Vec::new())),
    );
    let renderer = Renderer::new(&root, root.join("turzx").join("fonts"));
    let runner = TurzxRunner::new(host, renderer, Arc::new(RealClock::new()));
    runner.set_stop_timeout(3.0);
    runner.start();

    wait_until(|| show_calls.load(Ordering::SeqCst) > 0, "show dau tien");
    std::thread::sleep(Duration::from_millis(30));
    assert_reads_fast(&runner, "show ket");
    assert!(runner.info()["connected"].as_bool().unwrap_or(false));

    let t0 = Instant::now();
    runner.stop();
    let elapsed = t0.elapsed();
    assert!(
        elapsed < Duration::from_secs(2),
        "stop qua lau khi show ket: {elapsed:?}"
    );
    assert!(!runner.running());
    assert!(closed.load(Ordering::SeqCst) >= 1);
    assert_eq!(runner.info()["connected"], false);
}

#[test]
fn doc_trang_thai_khong_cho_khi_cho_thu_lai() {
    let root = project_root();
    let attempts = Arc::new(AtomicUsize::new(0));
    let logs = Arc::new(Mutex::new(Vec::new()));
    let applied = json!({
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
                    "widgets": []
                }
            }
        }
    });
    let attempts_factory = Arc::clone(&attempts);
    let host = host_for(
        applied,
        Box::new(|_| Ok((json!({}), json!({})))),
        Box::new(move || {
            attempts_factory.fetch_add(1, Ordering::SeqCst);
            Err(ScreenError::DeviceNotFound("khong co man".to_string()))
        }),
        Arc::clone(&logs),
    );
    let renderer = Renderer::new(&root, root.join("turzx").join("fonts"));
    let runner = TurzxRunner::new(host, renderer, Arc::new(RealClock::new()));
    runner.set_stop_timeout(2.0);
    runner.start();

    wait_until(
        || {
            logs.lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .any(|m| m.contains("Không thấy màn"))
        },
        "log thieu man",
    );
    std::thread::sleep(Duration::from_millis(30));
    assert_reads_fast(&runner, "cho thu lai");
    let info = runner.info();
    assert_eq!(info["state"], "missing", "info: {info}");
    assert_eq!(info["connected"], false);
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
    // Dang cho 5 giay: khong duoc thu lai don dap khi chua toi hen.
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(attempts.load(Ordering::SeqCst), 1);

    let t0 = Instant::now();
    runner.stop();
    let elapsed = t0.elapsed();
    assert!(
        elapsed < Duration::from_secs(1),
        "stop qua lau khi cho thu lai: {elapsed:?}"
    );
    assert!(!runner.running());
}
