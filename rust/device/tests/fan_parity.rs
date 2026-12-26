//! Parity quat/bom: chay lai `parity/dev_fan.jsonl` (fan_mb.py) tren
//! FanController/FanRunner that voi phan cung gia + dong ho gia.
//!
//! File mau lay tu `parity/dev_fan.jsonl`, doi bang env `ASTRYX_PARITY_DEV_FAN`.

use std::collections::{BTreeSet, VecDeque};
use std::env;
use std::fs;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use astryx_device::clock::FakeClock;
use astryx_device::fan::{
    FanChannel, FanController, FanError, FanHardware, FanRunner,
};
use serde_json::{json, Value};

const WRITE_ERR: &str = "Lỗi ghi quạt giả lập.";
const OPEN_NONE: &str = "__none__";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn diff_json(path: &str, py: &Value, rs: &Value) -> Option<String> {
    match (py, rs) {
        (Value::Number(_), Value::Number(_)) => {
            let a = py.as_f64().unwrap_or(f64::NAN);
            let b = rs.as_f64().unwrap_or(f64::NAN);
            if (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0) {
                None
            } else {
                Some(format!("{path}: Python {py} != Rust {rs}"))
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                return Some(format!(
                    "{path}: do dai Python {} != Rust {}",
                    x.len(),
                    y.len()
                ));
            }
            for (i, (p, q)) in x.iter().zip(y.iter()).enumerate() {
                if let Some(d) = diff_json(&format!("{path}[{i}]"), p, q) {
                    return Some(d);
                }
            }
            None
        }
        (Value::Object(x), Value::Object(y)) => {
            if x.len() != y.len() {
                return Some(format!(
                    "{path}: so khoa Python {} != Rust {} ({:?} vs {:?})",
                    x.len(),
                    y.len(),
                    x.keys().collect::<Vec<_>>(),
                    y.keys().collect::<Vec<_>>()
                ));
            }
            for (k, v) in x {
                match y.get(k) {
                    Some(w) => {
                        if let Some(d) = diff_json(&format!("{path}.{k}"), v, w) {
                            return Some(d);
                        }
                    }
                    None => return Some(format!("{path}: Rust thieu khoa {k}")),
                }
            }
            None
        }
        (Value::String(x), Value::String(y)) if x == y => None,
        (Value::Bool(x), Value::Bool(y)) if x == y => None,
        (Value::Null, Value::Null) => None,
        _ => Some(format!("{path}: Python {py} != Rust {rs}")),
    }
}

#[derive(Clone)]
struct HwChan {
    idx: i64,
    name: String,
    rpm: f64,
    pwm: f64,
    has_ctrl: bool,
    mode: String,
}

struct HwInner {
    name: String,
    open: bool,
    chans: Vec<HwChan>,
    touched: BTreeSet<i64>,
    open_failures: VecDeque<String>,
    attempts: usize,
    fail_writes: BTreeSet<usize>,
}

struct ParityHw {
    inner: Mutex<HwInner>,
    writes: Arc<Mutex<Vec<Value>>>,
}

impl ParityHw {
    fn attempt(g: &mut HwInner) -> usize {
        let i = g.attempts;
        g.attempts += 1;
        i
    }
}

impl FanHardware for ParityHw {
    fn open(&self, _reprobe: bool) -> Result<(String, usize), FanError> {
        let mut g = lock(&self.inner);
        if let Some(item) = g.open_failures.pop_front() {
            if item == OPEN_NONE {
                g.open = false;
                return Err(FanError::Message(
                    "Không tìm thấy bộ điều khiển quạt trên mainboard.".to_string(),
                ));
            }
            return Err(FanError::Message(item));
        }
        g.open = true;
        Ok((g.name.clone(), g.chans.len()))
    }

    fn snapshot(&self) -> Result<Vec<FanChannel>, FanError> {
        let g = lock(&self.inner);
        if !g.open {
            return Ok(Vec::new());
        }
        Ok(g.chans
            .iter()
            .map(|c| FanChannel {
                id: c.idx.to_string(),
                idx: c.idx,
                hw_name: c.name.clone(),
                rpm: c.rpm,
                // Nhu Python: kenh khong co Control thi pwm = 0, che do rong.
                pwm: if c.has_ctrl { c.pwm } else { 0.0 },
                ctrl_mode: if c.has_ctrl { c.mode.clone() } else { String::new() },
                has_ctrl: c.has_ctrl,
            })
            .collect())
    }

    fn set_pwm(&self, idx: i64, pct: f64) -> Result<bool, FanError> {
        let mut g = lock(&self.inner);
        let Some(pos) = g.chans.iter().position(|c| c.idx == idx && c.has_ctrl) else {
            return Ok(false);
        };
        let attempt = Self::attempt(&mut g);
        if g.fail_writes.contains(&attempt) {
            return Err(FanError::Message(WRITE_ERR.to_string()));
        }
        g.chans[pos].pwm = pct;
        g.touched.insert(idx);
        lock(&self.writes).push(json!({"op": "set_pwm", "idx": idx, "pct": pct}));
        Ok(true)
    }

    fn set_bios(&self, idx: i64) -> Result<bool, FanError> {
        let mut g = lock(&self.inner);
        let Some(pos) = g.chans.iter().position(|c| c.idx == idx && c.has_ctrl) else {
            return Ok(false);
        };
        let attempt = Self::attempt(&mut g);
        if g.fail_writes.contains(&attempt) {
            return Err(FanError::Message(WRITE_ERR.to_string()));
        }
        g.chans[pos].mode = "Default".to_string();
        g.touched.remove(&idx);
        lock(&self.writes).push(json!({"op": "set_bios", "idx": idx}));
        Ok(true)
    }

    fn restore_all_bios(&self, only_touched: bool) -> Result<(), FanError> {
        let mut g = lock(&self.inner);
        if !g.open {
            return Ok(());
        }
        let targets: Vec<i64> = if only_touched {
            g.touched.iter().copied().collect()
        } else {
            g.chans
                .iter()
                .filter(|c| c.has_ctrl)
                .map(|c| c.idx)
                .collect()
        };
        for idx in targets {
            let attempt = Self::attempt(&mut g);
            if g.fail_writes.contains(&attempt) {
                continue;
            }
            if let Some(pos) = g.chans.iter().position(|c| c.idx == idx && c.has_ctrl) {
                g.chans[pos].mode = "Default".to_string();
                lock(&self.writes)
                    .push(json!({"op": "set_bios", "idx": idx}));
            }
        }
        g.touched.clear();
        Ok(())
    }

    fn close(&self, restore_bios: bool) -> Result<(), FanError> {
        let mut g = lock(&self.inner);
        if restore_bios && g.open && !g.touched.is_empty() {
            let targets: Vec<i64> = g.touched.iter().copied().collect();
            for idx in targets {
                let attempt = Self::attempt(&mut g);
                if g.fail_writes.contains(&attempt) {
                    continue;
                }
                if let Some(pos) = g.chans.iter().position(|c| c.idx == idx && c.has_ctrl) {
                    g.chans[pos].mode = "Default".to_string();
                    lock(&self.writes)
                        .push(json!({"op": "set_bios", "idx": idx}));
                }
            }
            g.touched.clear();
        }
        g.open = false;
        Ok(())
    }

    fn is_open(&self) -> bool {
        lock(&self.inner).open
    }
}

struct RunState {
    cfg: Value,
    temps: Value,
    alarm: bool,
}

fn as_i64(v: &Value, key: &str) -> Result<i64, String> {
    v.get(key)
        .and_then(Value::as_i64)
        .ok_or_else(|| format!("thieu {key}"))
}

fn run_case(scen: &Value) -> Result<Value, String> {
    let sio_name = scen
        .get("sio_name")
        .and_then(Value::as_str)
        .unwrap_or("NCT6701D")
        .to_string();
    let mut chans: Vec<HwChan> = Vec::new();
    if let Some(arr) = scen.get("channels").and_then(Value::as_array) {
        for ch in arr {
            chans.push(HwChan {
                idx: as_i64(ch, "idx")?,
                name: ch
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("Fan")
                    .to_string(),
                rpm: ch.get("rpm").and_then(Value::as_f64).unwrap_or(0.0),
                pwm: ch.get("pwm").and_then(Value::as_f64).unwrap_or(0.0),
                has_ctrl: ch.get("has_ctrl").and_then(Value::as_bool).unwrap_or(true),
                mode: ch
                    .get("mode")
                    .and_then(Value::as_str)
                    .unwrap_or("Software")
                    .to_string(),
            });
        }
    }
    chans.sort_by_key(|c| c.idx);

    let mut open_failures = VecDeque::new();
    if let Some(arr) = scen.get("open_failures").and_then(Value::as_array) {
        for x in arr {
            open_failures.push_back(x.as_str().unwrap_or("").to_string());
        }
    }
    let mut fail_writes = BTreeSet::new();
    if let Some(arr) = scen.get("fail_writes").and_then(Value::as_array) {
        for x in arr {
            if let Some(i) = x.as_i64() {
                fail_writes.insert(i as usize);
            }
        }
    }
    let writes = Arc::new(Mutex::new(Vec::<Value>::new()));
    let logs = Arc::new(Mutex::new(Vec::<Value>::new()));
    let hw = Arc::new(ParityHw {
        inner: Mutex::new(HwInner {
            name: sio_name,
            open: false,
            chans,
            touched: BTreeSet::new(),
            open_failures,
            attempts: 0,
            fail_writes,
        }),
        writes: writes.clone(),
    });
    let mono = scen
        .get("monotonic")
        .and_then(Value::as_f64)
        .unwrap_or(1000.0);
    let clock = Arc::new(FakeClock::new(0.0, mono));
    let state = Arc::new(Mutex::new(RunState {
        cfg: scen.get("config").cloned().unwrap_or_else(|| json!({})),
        temps: scen.get("temps").cloned().unwrap_or_else(|| json!({})),
        alarm: scen.get("water_alarm").and_then(Value::as_bool).unwrap_or(false),
    }));
    let ctrl = Arc::new(FanController::new(
        hw.clone(),
        Box::new(|_| {}),
    ));
    let st_cfg = state.clone();
    let st_temps = state.clone();
    let st_alarm = state.clone();
    let logs_cb = logs.clone();
    let (tx, rx) = mpsc::channel::<()>();
    let tx = Arc::new(Mutex::new(tx));
    let runner = FanRunner::new(
        ctrl.clone(),
        Box::new(move || lock(&st_cfg).cfg.clone()),
        Box::new(move || lock(&st_temps).temps.clone()),
        Box::new(move |s| {
            lock(&logs_cb).push(Value::String(s.to_string()));
        }),
        clock.clone(),
        Some(Box::new(move |_snap, _temps, _targets| {
            if let Ok(g) = tx.lock() {
                let _ = g.send(());
            }
        })),
        Some(Box::new(move || lock(&st_alarm).alarm)),
    );
    let mut results: Vec<Value> = Vec::new();

    let ops = scen
        .get("ops")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for op in &ops {
        let name = op.get("op").and_then(Value::as_str).unwrap_or("");
        match name {
            "set" => {
                let mut st = lock(&state);
                if let Some(v) = op.get("config") {
                    st.cfg = v.clone();
                }
                if let Some(v) = op.get("temps") {
                    st.temps = v.clone();
                }
                if let Some(v) = op.get("water_alarm").and_then(Value::as_bool) {
                    st.alarm = v;
                }
                results.push(json!({"op": "set", "ok": true}));
            }
            "advance" => {
                let secs = op.get("secs").and_then(Value::as_f64).unwrap_or(0.0);
                clock.advance(secs);
                results.push(json!({"op": "advance", "ok": true}));
            }
            "push_open_failures" => {
                if let Some(arr) = op.get("failures").and_then(Value::as_array) {
                    let mut g = lock(&hw.inner);
                    for x in arr {
                        g.open_failures.push_back(x.as_str().unwrap_or("").to_string());
                    }
                }
                results.push(json!({"op": "push_open_failures", "ok": true}));
            }
            "apply_now" => {
                runner.apply_now();
                results.push(json!({"op": "apply_now", "ok": true}));
            }
            "run" => {
                let n = op.get("n").and_then(Value::as_i64).unwrap_or(1).max(1);
                let stop = AtomicBool::new(false);
                for _ in 0..n {
                    if runner.step(&stop).is_none() {
                        break;
                    }
                }
                results.push(json!({"op": "run", "ok": true}));
            }
            "identify" => {
                let idx = as_i64(op, "idx")?;
                let pct = op.get("pct").and_then(Value::as_i64).unwrap_or(75);
                let secs = op.get("secs").and_then(Value::as_f64).unwrap_or(3.0);
                runner.identify(idx, pct, secs);
                results.push(json!({"op": "identify", "ok": true}));
            }
            "redetect" => {
                let was_running = runner.running();
                while rx.try_recv().is_ok() {}
                let res = runner.redetect();
                let rec = match &res {
                    Ok((nm, cnt)) => {
                        json!({"op": "redetect", "ok": true, "value": [nm, cnt]})
                    }
                    Err(e) => {
                        json!({"op": "redetect", "ok": false, "error": e.message()})
                    }
                };
                results.push(rec);
                if res.is_ok() && !was_running {
                    rx.recv_timeout(Duration::from_secs(30)).map_err(|_| {
                        "redetect tu start nhung khong co on_sample".to_string()
                    })?;
                }
            }
            "restore_all_bios" => {
                runner.restore_all_bios();
                results.push(json!({"op": "restore_all_bios", "ok": true}));
            }
            "stop" => {
                let restore = op.get("restore").and_then(Value::as_bool).unwrap_or(true);
                runner.stop(restore);
                results.push(json!({"op": "stop", "ok": true}));
            }
            "ctrl_open" => {
                let reprobe = op.get("reprobe").and_then(Value::as_bool).unwrap_or(false);
                match ctrl.open(reprobe) {
                    Ok((nm, cnt)) => {
                        results.push(json!({"op": "ctrl_open", "ok": true, "value": [nm, cnt]}));
                    }
                    Err(e) => {
                        results.push(json!({
                            "op": "ctrl_open", "ok": false, "error": e.message(),
                        }));
                    }
                }
            }
            "ctrl_close" => {
                let restore = op.get("restore").and_then(Value::as_bool).unwrap_or(true);
                match ctrl.close(restore) {
                    Ok(()) => results.push(json!({"op": "ctrl_close", "ok": true})),
                    Err(e) => results.push(json!({
                        "op": "ctrl_close", "ok": false, "error": e.message(),
                    })),
                }
            }
            "ctrl_restore" => {
                let only = op
                    .get("only_touched")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                match ctrl.restore_all_bios(only) {
                    Ok(()) => results.push(json!({"op": "ctrl_restore", "ok": true})),
                    Err(e) => results.push(json!({
                        "op": "ctrl_restore", "ok": false, "error": e.message(),
                    })),
                }
            }
            other => return Err(format!("op la: {other}")),
        }
    }
    if runner.running() {
        runner.stop(false);
    }
    let out_writes = lock(&writes).clone();
    let out_logs = lock(&logs).clone();
    Ok(json!({
        "writes": Value::Array(out_writes),
        "logs": Value::Array(out_logs),
        "results": Value::Array(results),
    }))
}

#[test]
fn fan_dev_parity() {
    let path = env::var("ASTRYX_PARITY_DEV_FAN").unwrap_or_else(|_| {
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../parity/dev_fan.jsonl").to_string()
    });
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("doc {path}: {e}"));
    let mut total = 0usize;
    for (lineno, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let case: Value = serde_json::from_str(line)
            .unwrap_or_else(|e| panic!("dong {}: json loi: {e}", lineno + 1));
        let fname = case.get("fn").and_then(Value::as_str).unwrap_or("");
        assert_eq!(fname, "fan.case", "dong {}", lineno + 1);
        let scen = case
            .get("args")
            .and_then(|a| a.get(0))
            .ok_or_else(|| format!("dong {} thieu args[0]", lineno + 1))
            .unwrap();
        let name = scen.get("name").and_then(Value::as_str).unwrap_or("?");
        let expected = case
            .get("out")
            .cloned()
            .unwrap_or_else(|| panic!("dong {} ({name}): thieu out", lineno + 1));
        let got = run_case(scen)
            .unwrap_or_else(|e| panic!("dong {} ({name}): {e}", lineno + 1));
        if let Some(d) = diff_json("out", &expected, &got) {
            panic!("dong {} ({name}): {d}", lineno + 1);
        }
        total += 1;
    }
    assert!(total >= 80, "chi co {total} ca (<80)");
    println!("fan parity: {total} ca");
}
