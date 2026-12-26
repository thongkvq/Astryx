//! Do CPU tung khau cua luong `TurzxRunner` o che do `frames` (10 vong/giay)
//! voi cau hinh that (~195 KB), man gia, khong can phan cung.
//!
//! Chay:
//!   ASTRYX_PERF_TURZX=../.delegate/task-71-turzx.json \
//!     sh rust/cargo.sh test --release --offline -p astryx --test perf_turzx_phases \
//!     -- --ignored --nocapture
//!
//! Thieu `ASTRYX_PERF_TURZX` thi tu sinh cau hinh cung co (tu mau turzx).
//! `feed` goi dung `backend::turzx::feed_build` tren `Controller` that; `render`
//! va `render_key` goi `Renderer` that; `jpeg` goi bo nen JPEG that trong man gia.
//! So do la ms CPU cua luong runner tren moi giay mo phong (10 vong = 1 giay).

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use astryx::backend::sensor_merge::SensorConfig;
use astryx::backend::source::LiveSource;
use astryx::backend::{Controller, ControllerOptions};
use astryx_device::io::Clock;
use astryx_device::turzx::ScreenError;
use astryx_device::turzx_runner::{
    PhaseTimes, RunnerHost, StopSignal, TurzxRunner, TurzxScreen,
};
use astryx_render::pil::Image;
use astryx_render::turzx::Renderer;
use serde_json::{json, Map, Value};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match m.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

// ------------------------------------------------------------ nguon gia -----

struct PerfSource {
    reads: AtomicUsize,
    now: Mutex<f64>,
    mono: Mutex<f64>,
}

impl PerfSource {
    fn new() -> Self {
        PerfSource {
            reads: AtomicUsize::new(0),
            now: Mutex::new(1_766_500_000.0),
            mono: Mutex::new(0.0),
        }
    }
}

impl LiveSource for PerfSource {
    fn read_sensors(&self, _cfg: &SensorConfig) -> Value {
        let n = self.reads.fetch_add(1, Ordering::SeqCst) as f64;
        let d = (n % 10.0) * 0.1;
        // Tap cam bien gon nhung du nhom (CPU/GPU/RAM/quat/o cung) nhu may that.
        let mut m = Map::new();
        let rows: [(&str, f64, &str); 28] = [
            ("[Tự đọc] CPU / Package (Tctl/Tdie)", 62.5 + d, "°C"),
            ("[Tự đọc] CPU / Usage", 35.0 + d, "%"),
            ("[Tự đọc] CPU / Package", 118.4 + d, "W"),
            ("[Tự đọc] CPU / Clock", 5200.0 + d * 10.0, "MHz"),
            ("[Tự đọc] CPU / Clock Max", 5450.0, "MHz"),
            ("[Tự đọc] CPU / Core #1", 58.0 + d, "°C"),
            ("[Tự đọc] CPU / Core #2", 59.0 + d, "°C"),
            ("[Tự đọc] CPU / Core #3", 60.0 + d, "°C"),
            ("[Tự đọc] CPU / Core #4", 61.0 + d, "°C"),
            ("[Tự đọc] CPU / Core #5", 62.0 + d, "°C"),
            ("[Tự đọc] CPU / Core #6", 63.0 + d, "°C"),
            ("[Tự đọc] CPU / Core #7", 64.0 + d, "°C"),
            ("[Tự đọc] CPU / Core #8", 65.0 + d, "°C"),
            ("[Tự đọc] GPU / Core", 66.0 + d, "°C"),
            ("[Tự đọc] GPU / Usage", 48.0 + d, "%"),
            ("[Tự đọc] GPU / Power", 301.5 + d, "W"),
            ("[Tự đọc] GPU / Clock", 2850.0 + d * 5.0, "MHz"),
            ("[Tự đọc] GPU / Mem Clock", 1250.0, "MHz"),
            ("[Tự đọc] GPU / Memory Usage", 42.0 + d, "%"),
            ("[Tự đọc] GPU / Fan", 1500.0 + d * 10.0, "RPM"),
            ("[Tự đọc] RAM / Usage", 55.0 + d, "%"),
            ("[Tự đọc] RAM / Temp", 44.0 + d, "°C"),
            ("[Tự đọc] SSD / Temp", 41.0 + d, "°C"),
            ("[Tự đọc] SSD / Temp 2", 43.0 + d, "°C"),
            ("[Tự đọc] SSD / Temp 3", 44.0 + d, "°C"),
            ("[Tự đọc] SSD / Temp 4", 45.0 + d, "°C"),
            ("[Tự đọc] Nước / Nhiệt độ", 34.5 + d * 0.5, "°C"),
            ("[Tự đọc] Nước / Lưu lượng", 98.0 + d, "L/h"),
        ];
        for (k, v, u) in rows {
            m.insert(k.to_string(), json!([v, u]));
        }
        Value::Object(m)
    }

    fn gpu_sample(&self) -> Value {
        json!({
            "temp": 66.0, "clk": 2850.0, "pw": 301.5, "use": 48.0,
            "mu": 42.0, "fan": 1500.0, "mclk": 1250.0
        })
    }

    fn fan_snap(&self) -> Value {
        let mut v = Vec::new();
        for i in 0..7 {
            v.push(json!({
                "id": i, "idx": i, "rpm": 900.0 + i as f64 * 40.0,
                "pwm": 40.0 + i as f64 * 2.0, "hw_name": format!("Fan {}", i)
            }));
        }
        Value::Array(v)
    }

    fn storage_snapshot(&self, _with_hist: bool) -> Value {
        json!({
            "drives": [
                {"name": "WD_BLACK SN850X", "temp": 41.0},
                {"name": "Samsung SSD 990 PRO", "temp": 43.0},
                {"name": "Crucial T705", "temp": 44.0},
                {"name": "Intel Optane", "temp": 45.0}
            ],
            "age": 0.2, "on": true
        })
    }

    fn psutil_snapshot(&self) -> Option<Value> {
        Some(json!({
            "vm": {"total": 68_719_476_736u64, "available": 30_000_000_000u64, "percent": 56.3},
            "net": {"rx": 1_234_567.0, "tx": 234_567.0},
            "disk": {"read": 12_345_678.0, "write": 345_678.0}
        }))
    }

    fn quota_block(&self, _override_path: Option<&str>, _now: f64) -> Option<Value> {
        Some(json!({
            "stale": false,
            "pools": [
                {"id": "claude", "name": "Claude", "buckets": [
                    {"label": "5h", "left": 72.0}, {"label": "tuần", "left": 61.0}
                ]},
                {"id": "gemini", "name": "Gemini", "buckets": [
                    {"label": "5h", "left": 58.0}, {"label": "tuần", "left": 77.0}
                ]},
                {"id": "opencode", "name": "OpenCode", "buckets": [
                    {"label": "5h", "left": 88.0}, {"label": "tuần", "left": 90.0}
                ]}
            ]
        }))
    }

    fn fps_current(&self) -> Option<f64> {
        Some(144.0)
    }

    fn now(&self) -> f64 {
        *lock(&self.now)
    }

    fn mono(&self) -> f64 {
        *lock(&self.mono)
    }

    fn tz_offset_secs(&self) -> i64 {
        0
    }
}

// ------------------------------------------------------------ man gia -------

struct FakeScreen {
    frames: Arc<AtomicUsize>,
    bytes: Arc<AtomicUsize>,
}

impl FakeScreen {
    fn new(frames: Arc<AtomicUsize>, bytes: Arc<AtomicUsize>) -> Self {
        FakeScreen { frames, bytes }
    }
}

impl TurzxScreen for FakeScreen {
    fn open(&mut self) -> Result<String, ScreenError> {
        Ok("perf".to_string())
    }

    fn close(&mut self) {}

    fn brightness(&mut self, _level: i64) -> Result<Vec<u8>, ScreenError> {
        Ok(Vec::new())
    }

    fn show_landscape(
        &mut self,
        img: &Image,
        fmt: &str,
        quality: i64,
    ) -> Result<Vec<u8>, ScreenError> {
        // Giong Screen::show_pil_landscape: ban that xoay + nen JPEG roi moi gui.
        let blob = match fmt {
            "jpeg" => {
                let q = quality.clamp(1, 100) as u8;
                astryx_device::jpeg::encode_rotated90_rgb(
                    img.data(),
                    img.width() as u32,
                    img.height() as u32,
                    q,
                )
                .map_err(|e| ScreenError::DeviceError(format!("jpeg: {e}")))?
            }
            _ => Vec::new(),
        };
        self.frames.fetch_add(1, Ordering::SeqCst);
        self.bytes.fetch_add(blob.len(), Ordering::SeqCst);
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
        Ok(())
    }
}

/// Dong ho gia theo buoc 1/10 giay (dung dinh, khong troi f64 nhu cong 0.1
/// lien tiep) de dong ho va so do doi cung mot nhip ~1 lan/giay nhu may that.
struct PerfClock {
    wall0: f64,
    ticks: Mutex<u64>,
}

impl PerfClock {
    fn at(wall0: f64) -> PerfClock {
        PerfClock {
            wall0,
            ticks: Mutex::new(0),
        }
    }
}

impl Clock for PerfClock {
    fn monotonic(&self) -> f64 {
        *lock(&self.ticks) as f64 / 10.0
    }

    fn wall(&self) -> f64 {
        self.wall0 + self.monotonic()
    }

    fn sleep(&self, seconds: f64) {
        if seconds > 0.0 {
            let mut t = lock(&self.ticks);
            *t += (seconds * 10.0).round().max(0.0) as u64;
        }
    }
}

struct FakeStop {
    clock: Arc<PerfClock>,
}

impl StopSignal for FakeStop {
    fn is_set(&self) -> bool {
        false
    }

    fn wait(&self, seconds: f64) {
        if seconds > 0.0 {
            self.clock.sleep(seconds);
        }
    }
}

// ------------------------------------------------------------ cau hinh ------

/// Doc phan `turzx` tu `ASTRYX_PERF_TURZX` (hoac tu sinh tu mau) roi ghep vao
/// config co kich thuong ~195 KB nhu config.json that.
fn build_config() -> (Value, usize, usize) {
    let (section, src_file_bytes) = match std::env::var("ASTRYX_PERF_TURZX") {
        Ok(path) if !path.is_empty() => {
            let text = fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("khong doc duoc ASTRYX_PERF_TURZX={path}: {e}"));
            let file_bytes = text.len();
            let v: Value = serde_json::from_str(&text)
                .unwrap_or_else(|e| panic!("ASTRYX_PERF_TURZX khong phai JSON: {e}"));
            let section = match v.get("turzx") {
                Some(t) if v.get("layouts").is_none() && t.is_object() => t.clone(),
                _ => v,
            };
            (section, file_bytes)
        }
        _ => {
            let tpls = astryx_core::turzx_cfg::templates();
            let mut layouts = Map::new();
            for tpl in tpls.as_array().cloned().unwrap_or_default() {
                let id = tpl
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("tpl")
                    .to_string();
                let layout = match tpl.get("layout") {
                    Some(v) if v.is_object() => v.clone(),
                    _ => tpl.clone(),
                };
                layouts.insert(id, layout);
            }
            let first = layouts.keys().next().cloned().unwrap_or_default();
            (
                json!({
                    "enabled": true, "brightness": 100, "rotate": 0, "fps": 10,
                    "quota_state": "", "active": first, "layouts": layouts
                }),
                0,
            )
        }
    };
    let section_json = serde_json::to_string(&section).map(|s| s.len()).unwrap_or(0);
    // config.json that ~195 KB (dinh dang tho). Value trong bo nho la compact:
    // uoc luong phan con lai theo ty le compact/file cua phan turzx.
    let target = if src_file_bytes > 0 {
        let ratio = section_json as f64 / src_file_bytes as f64;
        ((195.0 * 1024.0) * ratio).ceil() as usize
    } else {
        145_000
    };
    let mut cfg = Map::new();
    cfg.insert("turzx".to_string(), section);
    // Cac nhom khac cua config that (chi de dung kich thuong khi chup/clone).
    cfg.insert(
        "mb_led".to_string(),
        json!({
            "devices": [
                {"id": "mb", "channels": [
                    {"id": "ch1", "colors": [[255,0,0],[0,255,0],[0,0,255]], "mode": "static"}
                ]}
            ]
        }),
    );
    cfg.insert("mb_fan".to_string(), json!({"sel": "0", "channels": {}}));
    cfg.insert("gpu".to_string(), json!({"lcd_mode": "dash", "text": "Astryx", "fit": "contain"}));
    cfg.insert("ssd".to_string(), json!({"watch": [], "interval": 10}));
    cfg.insert("water".to_string(), json!({"source": "auto"}));
    cfg.insert("live".to_string(), json!({"source": "lhm", "cpu_interval": 1.0}));
    cfg.insert("ui_theme".to_string(), Value::String("dark".to_string()));
    let mut cfg = Value::Object(cfg);
    let mut i = 0usize;
    while serde_json::to_string(&cfg).map(|s| s.len()).unwrap_or(0) < target {
        let pad = format!(
            "{{\"name\":\"bo nho gia {i}\",\"items\":[{}]}}",
            (0..16)
                .map(|j| format!("\"cam bien {j} / nhiet do / gia tri {}\"", "x".repeat(24)))
                .collect::<Vec<_>>()
                .join(",")
        );
        if let Some(m) = cfg.as_object_mut() {
            m.insert(format!("extra_{i}"), serde_json::from_str(&pad).unwrap());
        }
        i += 1;
    }
    let compact = serde_json::to_string(&cfg).map(|s| s.len()).unwrap_or(0);
    (cfg, compact, src_file_bytes)
}

// ------------------------------------------------------------ test ----------

#[test]
#[ignore]
fn perf_turzx_phases() {
    let root = repo_root();
    let tmp = root
        .join("rust")
        .join("target")
        .join(format!("perf-turzx-phases-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let _ = fs::create_dir_all(&tmp);

    let (cfg, compact_bytes, src_file_bytes) = build_config();
    let src = Arc::new(PerfSource::new());
    let mut opts = ControllerOptions::new(&root, &tmp);
    opts.legacy_config = None;
    opts.log_file = None;
    opts.version = "1.2.3".to_string();
    let ctrl = Controller::with_parts(opts, src.clone(), cfg.clone(), cfg.clone())
        .expect("controller");

    let frames = Arc::new(AtomicUsize::new(0));
    let bytes = Arc::new(AtomicUsize::new(0));
    let feed_ctrl = Arc::clone(&ctrl);
    let host = RunnerHost {
        cfg_applied: {
            let ctrl = Arc::clone(&ctrl);
            Box::new(move || ctrl.applied_snapshot())
        },
        cfg_draft: {
            let ctrl = Arc::clone(&ctrl);
            Box::new(move || {
                let _ = &ctrl;
                Value::Object(Map::new())
            })
        },
        cfg_version: {
            let ctrl = Arc::clone(&ctrl);
            Some(Box::new(move || ctrl.turzx_config_revision()))
        },
        feed: Box::new(move |_now| feed_ctrl.turzx_feed_build()),
        screen_factory: {
            let frames = Arc::clone(&frames);
            let bytes = Arc::clone(&bytes);
            Box::new(move || Ok(Box::new(FakeScreen::new(frames.clone(), bytes.clone())) as Box<dyn TurzxScreen>))
        },
        log: Box::new(|_| {}),
    };
    let font_dir = root.join("turzx").join("fonts");
    let renderer = Renderer::new(&root, &font_dir);
    let clock = Arc::new(PerfClock::at(1_766_500_000.0));
    let runner = TurzxRunner::new(host, renderer, clock.clone());
    let stop = FakeStop {
        clock: Arc::clone(&clock),
    };

    // Lam am: 1 giay mo phong (10 vong) cho man mo + cache hinh.
    for _ in 0..10 {
        let _ = runner.profile_step(&stop);
    }

    let seconds = 20usize;
    let iters = seconds * 10;
    let frames0 = frames.load(Ordering::SeqCst);
    let bytes0 = bytes.load(Ordering::SeqCst);
    let reads0 = src.reads.load(Ordering::SeqCst);
    let mut sum = PhaseTimes::default();
    let wall0 = Instant::now();
    for _ in 0..iters {
        let p = runner.profile_step(&stop);
        sum.snapshot_cfg += p.snapshot_cfg;
        sum.layout_sig += p.layout_sig;
        sum.feed += p.feed;
        sum.data_now += p.data_now;
        sum.render_key += p.render_key;
        sum.render += p.render;
        sum.transport += p.transport;
        sum.jpeg += p.jpeg;
        sum.total += p.total;
    }
    let wall = wall0.elapsed();

    let clamp0 = |x: f64| if x > 0.0 { x } else { 0.0 };
    let n = seconds as f64;
    let snap = sum.snapshot_cfg / n * 1000.0;
    let layout_sig = sum.layout_sig / n * 1000.0;
    let feed = sum.feed / n * 1000.0;
    let data_now = sum.data_now / n * 1000.0;
    let render_key = sum.render_key / n * 1000.0;
    let render = sum.render / n * 1000.0;
    let transport = sum.transport / n * 1000.0;
    let jpeg = sum.jpeg / n * 1000.0;
    let total = sum.total / n * 1000.0;
    let rest = clamp0(total - (snap + layout_sig + feed + data_now + render_key + render + transport + jpeg));

    println!(
        "perf_turzx_phases: turzx file {src_file_bytes} B, config compact {compact_bytes} B; \
         {iters} vong ({seconds} s mo phong), thuc {:.2} s; man nhan {} khung / {} byte; feed {} lan",
        wall.as_secs_f64(),
        frames.load(Ordering::SeqCst) - frames0,
        bytes.load(Ordering::SeqCst) - bytes0,
        src.reads.load(Ordering::SeqCst) - reads0
    );
    println!("khau                        ms CPU / giay");
    println!("snapshot_cfg                {snap:.2}");
    println!("select_layout + config_sig  {layout_sig:.2}");
    println!("feed                        {feed:.2}");
    println!("data_now (khong ke feed)    {data_now:.2}");
    println!("render_key                  {render_key:.2}");
    println!("render                      {render:.2}");
    println!("transport / so sanh         {transport:.2}");
    println!("JPEG                        {jpeg:.2}");
    println!("con lai                     {rest:.2}");
    println!("TONG                        {total:.2}");

    assert!(total > 0.0, "khong do duoc CPU");
    assert!(frames.load(Ordering::SeqCst) >= 5, "khong ve khung nao");
    let _ = fs::remove_dir_all(&tmp);
}
