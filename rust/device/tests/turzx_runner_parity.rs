//! Test parity `TurzxRunner`: chay lai cung kich ban (cau hinh, nguon du lieu gia,
//! man gia, dong ho gia) nhu `parity/record_dev_runner.py` va so chuoi lenh toi
//! man, log, thoi gian ngu, lan doc nguon, lich su va `info`.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use astryx_device::clock::FakeClock;
use astryx_device::io::Clock;
use astryx_device::turzx::ScreenError;
use astryx_device::turzx_runner::{
    RunnerHost, StopSignal, TurzxRunner, TurzxScreen, WakeHandle,
};
use astryx_render::pil::Image;
use astryx_render::turzx::Renderer;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

fn project_root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let d = Sha256::digest(bytes);
    let mut s = String::with_capacity(d.len() * 2);
    for b in d.iter() {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn py_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => (if *b { "True" } else { "False" }).to_string(),
        Value::Null => "None".to_string(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

fn py_truthy_str(v: Option<&Value>) -> String {
    match v {
        Some(x) if truthy(x) => py_str(x),
        _ => String::new(),
    }
}

fn select_layout(cfg: &Value, active: &str) -> Value {
    let layouts = cfg.get("layouts").and_then(Value::as_object);
    if let Some(m) = layouts {
        if let Some(l) = m.get(active) {
            return l.clone();
        }
        if let Some(l) = m.values().next() {
            return l.clone();
        }
    }
    astryx_core::turzx_cfg::blank_layout(
        &Value::String("Bố cục mới".to_string()),
        &Value::String("landscape".to_string()),
    )
}

fn current_layout(cfg: &Value) -> Value {
    let active = py_truthy_str(cfg.get("active"));
    select_layout(cfg, &active)
}

#[derive(Default)]
struct StopState {
    limit: Option<usize>,
    external: bool,
}

#[derive(Clone)]
struct StopAdapter {
    state: Arc<Mutex<StopState>>,
    iter_count: Arc<AtomicUsize>,
    clock: Arc<FakeClock>,
}

impl StopSignal for StopAdapter {
    fn is_set(&self) -> bool {
        let s = lock(&self.state);
        s.external
            || s.limit
                .map(|l| self.iter_count.load(Ordering::SeqCst) >= l)
                .unwrap_or(false)
    }

    fn wait(&self, seconds: f64) {
        self.clock.sleep(seconds);
    }
}

struct Shared {
    applied: Value,
    draft: Value,
    feed_entries: Vec<Value>,
    feed_idx: usize,
    feed_calls: Vec<f64>,
    attempts: Vec<Value>,
    attempt_idx: usize,
    mutations: HashMap<usize, Vec<Value>>,
    commands: Vec<Value>,
    logs: Vec<String>,
    chunks: Vec<Value>,
}

struct FakeScreen {
    spec: Value,
    cursors: HashMap<String, usize>,
    clock: Arc<FakeClock>,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<Mutex<StopState>>,
}

fn screen_err(kind: &str, msg: &str) -> ScreenError {
    match kind {
        "DeviceBusy" => ScreenError::DeviceBusy(msg.to_string()),
        "DeviceNotFound" => ScreenError::DeviceNotFound(msg.to_string()),
        "DeviceLost" => ScreenError::DeviceLost(msg.to_string()),
        "DeviceError" | "USBError" => ScreenError::DeviceError(msg.to_string()),
        _ => ScreenError::ValueError(msg.to_string()),
    }
}

impl FakeScreen {
    fn next(&mut self, name: &str) -> Option<Value> {
        let arr = self.spec.get(name).and_then(Value::as_array)?.clone();
        let idx = *self.cursors.get(name).unwrap_or(&0);
        if idx >= arr.len() {
            return None;
        }
        self.cursors.insert(name.to_string(), idx + 1);
        arr.get(idx).cloned()
    }

    fn base(&self, name: &str) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("name".to_string(), Value::String(name.to_string()));
        m.insert("t".to_string(), json!(self.clock.monotonic()));
        m.insert("wall".to_string(), json!(self.clock.wall()));
        m
    }

    fn finish(
        &self,
        mut cmd: Map<String, Value>,
        resp: Option<&Value>,
        raise_on_error: bool,
    ) -> Result<(), ScreenError> {
        let err = resp.and_then(|r| r.get("err")).map(|e| {
            let kind = e.as_str().unwrap_or("None").to_string();
            let msg = resp
                .and_then(|r| r.get("msg"))
                .map(|m| match m {
                    Value::String(s) => s.clone(),
                    Value::Null => "None".to_string(),
                    other => other.to_string(),
                })
                .unwrap_or_default();
            (kind, msg)
        });
        match &err {
            Some((kind, msg)) => {
                cmd.insert("ok".to_string(), Value::Bool(false));
                cmd.insert("err".to_string(), Value::String(kind.clone()));
                cmd.insert("msg".to_string(), Value::String(msg.clone()));
            }
            None => {
                cmd.insert("ok".to_string(), Value::Bool(true));
            }
        }
        lock(&self.shared)
            .commands
            .push(Value::Object(cmd));
        if resp
            .and_then(|r| r.get("stop"))
            .map(truthy)
            .unwrap_or(false)
        {
            lock(&self.stop).external = true;
        }
        if raise_on_error {
            if let Some((kind, msg)) = err {
                return Err(screen_err(&kind, &msg));
            }
        }
        Ok(())
    }
}

impl TurzxScreen for FakeScreen {
    fn open(&mut self) -> Result<String, ScreenError> {
        let resp = match self.spec.get("open") {
            Some(v) if v.is_object() => v.clone(),
            _ => json!({"ok": "turzx_test"}),
        };
        let mut cmd = self.base("open");
        let has_err = resp.get("err").is_some();
        let mut fw = String::new();
        if !has_err {
            fw = match resp.get("ok") {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Bool(true)) => String::new(),
                Some(other) => other.to_string(),
                None => String::new(),
            };
            cmd.insert("firmware".to_string(), Value::String(fw.clone()));
        }
        self.finish(cmd, Some(&resp), true)?;
        Ok(fw)
    }

    fn close(&mut self) {
        let resp = self
            .next("close")
            .unwrap_or_else(|| json!({"ok": true}));
        let cmd = self.base("close");
        let _ = self.finish(cmd, Some(&resp), false);
    }

    fn brightness(&mut self, level: i64) -> Result<Vec<u8>, ScreenError> {
        let resp = self
            .next("brightness")
            .unwrap_or_else(|| json!({"ok": true}));
        let mut cmd = self.base("brightness");
        cmd.insert("level".to_string(), json!(level));
        self.finish(cmd, Some(&resp), true)?;
        Ok(Vec::new())
    }

    fn show_landscape(
        &mut self,
        img: &Image,
        fmt: &str,
        quality: i64,
    ) -> Result<Vec<u8>, ScreenError> {
        let resp = self.next("show").unwrap_or_else(|| json!({"ok": true}));
        let mut cmd = self.base("show");
        cmd.insert("w".to_string(), json!(img.width()));
        cmd.insert("h".to_string(), json!(img.height()));
        cmd.insert("fmt".to_string(), Value::String(fmt.to_string()));
        cmd.insert("quality".to_string(), json!(quality));
        self.finish(cmd, Some(&resp), true)?;
        Ok(Vec::new())
    }

    fn start_stream(
        &mut self,
        fps: i64,
        brightness: Option<i64>,
    ) -> Result<i64, ScreenError> {
        let resp = self
            .next("start_stream")
            .unwrap_or_else(|| json!({"ok": 202752}));
        let mut cmd = self.base("start_stream");
        cmd.insert("fps".to_string(), json!(fps));
        cmd.insert(
            "brightness".to_string(),
            match brightness {
                Some(b) => json!(b),
                None => Value::Null,
            },
        );
        let has_err = resp.get("err").is_some();
        let mut chunk = 0i64;
        if !has_err {
            chunk = match resp.get("ok") {
                Some(v) => v.as_i64().unwrap_or(202752),
                None => 202752,
            };
            cmd.insert("chunk_size".to_string(), json!(chunk));
        }
        self.finish(cmd, Some(&resp), true)?;
        Ok(chunk)
    }

    fn feed(&mut self, chunk: &[u8], last: bool) -> Result<i64, ScreenError> {
        let resp = self.next("feed").unwrap_or_else(|| json!({"ok": 0}));
        let mut cmd = self.base("feed");
        cmd.insert("len".to_string(), json!(chunk.len()));
        cmd.insert("last".to_string(), Value::Bool(last));
        cmd.insert("sha256".to_string(), Value::String(sha256_hex(chunk)));
        let has_err = resp.get("err").is_some();
        let mut depth = 0i64;
        if !has_err {
            depth = match resp.get("ok") {
                Some(v) => v.as_i64().unwrap_or(0),
                None => 0,
            };
            cmd.insert("depth".to_string(), json!(depth));
        }
        self.finish(cmd, Some(&resp), true)?;
        Ok(depth)
    }

    fn stream_status(&mut self) -> Result<i64, ScreenError> {
        let resp = self
            .next("stream_status")
            .unwrap_or_else(|| json!({"ok": 0}));
        let mut cmd = self.base("stream_status");
        let has_err = resp.get("err").is_some();
        let mut depth = 0i64;
        if !has_err {
            depth = match resp.get("ok") {
                Some(v) => v.as_i64().unwrap_or(0),
                None => 0,
            };
            cmd.insert("depth".to_string(), json!(depth));
        }
        self.finish(cmd, Some(&resp), true)?;
        Ok(depth)
    }

    fn clear_overlay(&mut self) -> Result<(), ScreenError> {
        let resp = self
            .next("clear_overlay")
            .unwrap_or_else(|| json!({"ok": true}));
        let cmd = self.base("clear_overlay");
        self.finish(cmd, Some(&resp), true)?;
        Ok(())
    }
}

fn initial_section(scen: &Value, key: &str) -> Value {
    match scen.get("initial").and_then(|i| i.get(key)) {
        Some(v) if v.is_null() => json!({}),
        Some(v) => json!({"turzx": v.clone()}),
        None => json!({}),
    }
}

fn run_scenario(scen: &Value, base: &Path, font_dir: &Path) -> Result<Value, String> {
    let mono = scen
        .get("clock")
        .and_then(|c| c.get("mono"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let wall = scen
        .get("clock")
        .and_then(|c| c.get("wall"))
        .and_then(Value::as_f64)
        .unwrap_or(1_766_000_000.0);
    let clock = Arc::new(FakeClock::new(wall, mono));
    let iter_count = Arc::new(AtomicUsize::new(0));
    let loop_mode = Arc::new(AtomicBool::new(false));
    let stop_state = Arc::new(Mutex::new(StopState::default()));
    let wake = WakeHandle::new();

    let mut mutations: HashMap<usize, Vec<Value>> = HashMap::new();
    if let Some(ms) = scen.get("mutations").and_then(Value::as_array) {
        for m in ms {
            let at = m.get("at").and_then(Value::as_u64).unwrap_or(0) as usize;
            mutations.entry(at).or_default().push(m.clone());
        }
    }
    let feed_entries = scen
        .get("initial")
        .and_then(|i| i.get("feed"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_else(|| vec![json!({"data": {}, "reg": {}})]);
    let attempts = scen
        .get("screen")
        .and_then(|s| s.get("attempts"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_else(|| vec![json!({"open": {"ok": "turzx_test"}})]);

    let shared = Arc::new(Mutex::new(Shared {
        applied: initial_section(scen, "applied"),
        draft: initial_section(scen, "draft"),
        feed_entries,
        feed_idx: 0,
        feed_calls: Vec::new(),
        attempts,
        attempt_idx: 0,
        mutations,
        commands: Vec::new(),
        logs: Vec::new(),
        chunks: Vec::new(),
    }));

    let apply_mutations = {
        let wake = wake.clone();
        move |shared: &mut Shared, n: usize| {
            if let Some(ms) = shared.mutations.get(&n).cloned() {
                for m in ms {
                    if let Some(v) = m.get("applied") {
                        shared.applied = if v.is_null() {
                            json!({})
                        } else {
                            json!({"turzx": v.clone()})
                        };
                    }
                    if let Some(v) = m.get("draft") {
                        shared.draft = if v.is_null() {
                            json!({})
                        } else {
                            json!({"turzx": v.clone()})
                        };
                    }
                    if m.get("restart").map(truthy).unwrap_or(false) {
                        wake.set();
                    }
                }
            }
        }
    };
    let apply_mutations = Arc::new(Mutex::new(apply_mutations));

    let host = RunnerHost {
        cfg_applied: {
            let shared = Arc::clone(&shared);
            let iter_count = Arc::clone(&iter_count);
            let loop_mode = Arc::clone(&loop_mode);
            let apply = Arc::clone(&apply_mutations);
            Box::new(move || {
                let mut s = lock(&shared);
                if loop_mode.load(Ordering::SeqCst) {
                    let n = iter_count.fetch_add(1, Ordering::SeqCst) + 1;
                    if let Ok(f) = apply.lock() {
                        f(&mut s, n);
                    }
                }
                s.applied.clone()
            })
        },
        cfg_draft: {
            let shared = Arc::clone(&shared);
            Box::new(move || lock(&shared).draft.clone())
        },
        cfg_version: None,
        feed: {
            let shared = Arc::clone(&shared);
            Box::new(move |now: f64| {
                let mut s = lock(&shared);
                s.feed_calls.push(now);
                if s.feed_entries.is_empty() {
                    return Ok((json!({}), json!({})));
                }
                let idx = s.feed_idx.min(s.feed_entries.len() - 1);
                s.feed_idx += 1;
                let entry = s.feed_entries[idx].clone();
                if let Some(e) = entry.get("err") {
                    let msg = match e {
                        Value::String(x) => x.clone(),
                        other => other.to_string(),
                    };
                    return Err(msg);
                }
                let data = entry.get("data").cloned().unwrap_or_else(|| json!({}));
                let reg = entry.get("reg").cloned().unwrap_or_else(|| json!({}));
                Ok((data, reg))
            })
        },
        screen_factory: {
            let shared = Arc::clone(&shared);
            let clock = Arc::clone(&clock);
            let stop = Arc::clone(&stop_state);
            Box::new(move || {
                let mut s = lock(&shared);
                let idx = if s.attempts.is_empty() {
                    0
                } else {
                    s.attempt_idx.min(s.attempts.len() - 1)
                };
                s.attempt_idx += 1;
                let spec = s.attempts.get(idx).cloned().unwrap_or_else(|| json!({}));
                drop(s);
                Ok(Box::new(FakeScreen {
                    spec,
                    cursors: HashMap::new(),
                    clock: Arc::clone(&clock),
                    shared: Arc::clone(&shared),
                    stop: Arc::clone(&stop),
                }))
            })
        },
        log: {
            let shared = Arc::clone(&shared);
            Box::new(move |msg: &str| {
                lock(&shared).logs.push(msg.to_string());
            })
        },
    };

    let renderer = Renderer::new(base, font_dir);
    let runner = TurzxRunner::with_wake(host, renderer, clock.clone(), wake);
    let stop = StopAdapter {
        state: Arc::clone(&stop_state),
        iter_count: Arc::clone(&iter_count),
        clock: Arc::clone(&clock),
    };

    let mut infos: Vec<Value> = Vec::new();
    for op in scen.get("ops").and_then(Value::as_array).cloned().unwrap_or_default() {
        lock(&stop_state).external = false;
        let kind = op.get("op").and_then(Value::as_str).unwrap_or("");
        let now = op
            .get("now")
            .and_then(Value::as_f64)
            .unwrap_or_else(|| clock.monotonic());
        match kind {
            "run" => {
                let n = op.get("iters").and_then(Value::as_u64).unwrap_or(1) as usize;
                let target = iter_count.load(Ordering::SeqCst) + n;
                {
                    let mut s = lock(&stop_state);
                    s.limit = Some(target);
                    s.external = false;
                }
                loop_mode.store(true, Ordering::SeqCst);
                runner.run(&stop);
                loop_mode.store(false, Ordering::SeqCst);
                {
                    let mut s = lock(&stop_state);
                    s.limit = None;
                    s.external = false;
                }
            }
            "restart" => runner.restart(),
            "stop" => {
                runner.stop();
                lock(&stop_state).external = true;
            }
            "open" => {
                let cfg = runner.snapshot_cfg()?;
                runner.open_screen(&cfg, now);
            }
            "setup" => {
                let cfg = runner.snapshot_cfg()?;
                let layout = current_layout(&cfg);
                let _ = runner.setup_screen(&cfg, &layout, now);
            }
            "stream_tick" => {
                let cfg = runner.snapshot_cfg()?;
                let layout = current_layout(&cfg);
                let _ = runner.stream_tick(&layout, &cfg, now, &stop);
            }
            "frames_tick" => {
                let cfg = runner.snapshot_cfg()?;
                let layout = current_layout(&cfg);
                let _ = runner.frames_tick(&layout, &cfg, now);
            }
            "send_overlay" => {
                let cfg = runner.snapshot_cfg()?;
                let layout = current_layout(&cfg);
                let data = runner.data_now(now, &layout);
                let _ = runner.send_overlay(&layout, &cfg, &data, now, false);
            }
            "data_now" => {
                let cfg = runner.snapshot_cfg()?;
                let layout = current_layout(&cfg);
                let _ = runner.data_now(now, &layout);
            }
            "next_chunk" => {
                let n = op.get("n").and_then(Value::as_u64).unwrap_or(1);
                for _ in 0..n {
                    let (chunk, last) = runner.next_chunk();
                    lock(&shared).chunks.push(json!({
                        "len": chunk.len(),
                        "last": last,
                        "sha256": sha256_hex(&chunk),
                    }));
                }
            }
            "close" => runner.close_screen(),
            other => return Err(format!("op la: {other}")),
        }
        infos.push(runner.info());
    }

    let s = lock(&shared);
    Ok(json!({
        "commands": s.commands.clone(),
        "logs": s.logs.clone(),
        "sleeps": clock.sleeps(),
        "feed_calls": s.feed_calls.clone(),
        "chunks": s.chunks.clone(),
        "infos": infos,
        "history": runner.history_snapshot(),
    }))
}

fn json_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            if x.is_f64() != y.is_f64() {
                return false;
            }
            if x.is_f64() {
                match (x.as_f64(), y.as_f64()) {
                    (Some(p), Some(q)) => p.to_bits() == q.to_bits(),
                    _ => false,
                }
            } else {
                x == y
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| json_eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).map(|w| json_eq(v, w)).unwrap_or(false))
        }
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Null, Value::Null) => true,
        _ => false,
    }
}

#[test]
fn turzx_runner_parity() {
    let path = env::var("ASTRYX_PARITY_DEV_RUNNER").unwrap_or_else(|_| {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../parity/dev_runner.jsonl"
        )
        .to_string()
    });
    let base = project_root();
    let mut path_buf = PathBuf::from(&path);
    if !path_buf.is_absolute() && !path_buf.exists() {
        let cand = base.join(&path_buf);
        if cand.exists() {
            path_buf = cand;
        }
    }
    let path = path_buf.to_string_lossy().into_owned();
    let font_dir = base.join("turzx").join("fonts");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!("doc {path}: {e} (chay parity/record_dev_runner.py truoc)")
    });
    let mut total = 0usize;
    for (lineno, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let case: Value = serde_json::from_str(line)
            .unwrap_or_else(|e| panic!("dong {}: json loi: {e}", lineno + 1));
        if case.get("fn").and_then(Value::as_str) != Some("turzx.runner") {
            continue;
        }
        let scen = case
            .get("args")
            .and_then(|a| a.get(0))
            .cloned()
            .unwrap_or_else(|| panic!("dong {}: thieu args[0]", lineno + 1));
        let name = scen
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("?")
            .to_string();
        let expected = case
            .get("out")
            .cloned()
            .unwrap_or_else(|| panic!("dong {} ({name}): thieu out", lineno + 1));
        let got = run_scenario(&scen, &base, &font_dir)
            .unwrap_or_else(|e| panic!("dong {} ({name}): {e}", lineno + 1));
        if !json_eq(&expected, &got) {
            let exp_s = serde_json::to_string(&expected).unwrap_or_default();
            let got_s = serde_json::to_string(&got).unwrap_or_default();
            panic!(
                "dong {} ({name}) khac:\n  Python: {}\n  Rust:   {}",
                lineno + 1,
                &exp_s[..exp_s.len().min(4000)],
                &got_s[..got_s.len().min(4000)]
            );
        }
        total += 1;
    }
    assert!(total >= 60, "chi co {total} ca");
    println!("turzx runner parity: {total} ca");
}
