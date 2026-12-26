//! Test parity backend TURZX / nhap cau hinh / chon tep / cua so voi
//! `parity/backend_turzx.jsonl` (ghi bang `parity/record_backend_turzx.py`).

use astryx::api::{ApiError, Backend};
use astryx::backend::devices::DeviceSet;
use astryx::backend::files::FilePicker;
use astryx::backend::sensor_merge::SensorConfig;
use astryx::backend::source::LiveSource;
use astryx::backend::{Controller, ControllerOptions};
use astryx_device::fake::{FakeBulkBus, FakeHidBus};
use astryx_device::io::{Clock, DeviceKind, WriteGate};
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Barrier, Mutex};
use std::thread;
use std::time::Duration;

const PNG_PREFIX: &str = "data:image/png;base64,";
const ID_FNS: [&str; 2] = ["turzx_add_layout", "turzx_duplicate_layout"];
const FEED_FNS: [&str; 3] = ["turzx_preview", "turzx_sources", "turzx_templates"];

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

static DIR_SEQ: AtomicUsize = AtomicUsize::new(1);

fn temp_dir(name: &str) -> PathBuf {
    let base = repo_root().join("rust").join("target").join("parity-backend-turzx-tmp");
    let _ = fs::create_dir_all(&base);
    let p = base.join(format!("{name}_{}_{}", std::process::id(), DIR_SEQ.fetch_add(1, Ordering::SeqCst)));
    let _ = fs::remove_dir_all(&p);
    let _ = fs::create_dir_all(&p);
    p
}

// ------------------------------------------------------------ nguon gia ----
struct FakeSource {
    sensors: Mutex<Value>,
    fps: Mutex<Option<f64>>,
    gpu: Mutex<Value>,
    storage: Mutex<Value>,
    fan_snap: Mutex<Value>,
    psutil: Mutex<Option<Value>>,
    quota: Mutex<Value>,
    now: Mutex<f64>,
    mono: Mutex<f64>,
    fps_stopped: AtomicBool,
    shutdown_count: AtomicUsize,
}

impl FakeSource {
    fn new(st: &Value) -> Self {
        let opt = |k: &str| st.get(k).cloned();
        let psutil = match opt("psutil") {
            Some(Value::Null) | None => None,
            Some(v) => Some(v),
        };
        Self {
            sensors: Mutex::new(opt("sensors").unwrap_or_else(|| json!({}))),
            fps: Mutex::new(opt("fps").and_then(|v| v.as_f64())),
            gpu: Mutex::new(opt("gpu").unwrap_or_else(|| json!({}))),
            storage: Mutex::new(
                opt("storage").unwrap_or_else(|| json!({"drives": [], "age": null, "on": false})),
            ),
            fan_snap: Mutex::new(opt("fan_snap").unwrap_or_else(|| json!([]))),
            psutil: Mutex::new(psutil),
            quota: Mutex::new(opt("quota").unwrap_or_else(|| json!({}))),
            now: Mutex::new(opt("now").and_then(|v| v.as_f64()).unwrap_or(1_766_000_000.0)),
            mono: Mutex::new(opt("mono").and_then(|v| v.as_f64()).unwrap_or(1_000.0)),
            fps_stopped: AtomicBool::new(false),
            shutdown_count: AtomicUsize::new(0),
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match m.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

impl LiveSource for FakeSource {
    fn read_sensors(&self, _cfg: &SensorConfig) -> Value {
        lock(&self.sensors).clone()
    }
    fn gpu_sample(&self) -> Value {
        lock(&self.gpu).clone()
    }
    fn storage_snapshot(&self, _with_hist: bool) -> Value {
        lock(&self.storage).clone()
    }
    fn fan_snap(&self) -> Value {
        lock(&self.fan_snap).clone()
    }
    fn psutil_snapshot(&self) -> Option<Value> {
        lock(&self.psutil).clone()
    }
    fn quota_block(&self, override_path: Option<&str>, _now: f64) -> Option<Value> {
        let key = override_path.unwrap_or("");
        let q = lock(&self.quota);
        let obj = match q.as_object() {
            Some(m) => m,
            None => return None,
        };
        match obj.get(key) {
            Some(v) => Some(v.clone()),
            None => None,
        }
    }
    fn fps_current(&self) -> Option<f64> {
        *lock(&self.fps)
    }
    fn now(&self) -> f64 {
        *lock(&self.now)
    }
    // File mau duoc ghi voi TZ UTC.
    fn tz_offset_secs(&self) -> i64 {
        0
    }
    fn mono(&self) -> f64 {
        *lock(&self.mono)
    }
    fn fps_stop(&self) {
        self.fps_stopped.store(true, Ordering::SeqCst);
    }
    fn shutdown(&self) {
        self.shutdown_count.fetch_add(1, Ordering::SeqCst);
    }
}

struct FakePicker {
    path: Option<String>,
}

impl FilePicker for FakePicker {
    fn pick(&self, _title: &str, _file_types: &[String]) -> Option<String> {
        self.path.clone()
    }
}

fn build_controller(
    st: &Value,
    tag: &str,
) -> Result<(Arc<Controller>, Arc<FakeSource>, PathBuf), String> {
    let dir = temp_dir(tag);
    let cfg = st.get("cfg").cloned().unwrap_or_else(|| json!({}));
    let applied = match st.get("applied") {
        Some(v) => v.clone(),
        None => cfg.clone(),
    };
    let source = Arc::new(FakeSource::new(st));
    let mut opts = ControllerOptions::new(repo_root(), &dir);
    opts.legacy_config = None;
    opts.log_file = None;
    opts.version = "1.2.3".to_string();
    let ctrl = Controller::with_parts(opts, source.clone(), cfg, applied)
        .map_err(|e| format!("tao controller: {} {}", e.name, e.message))?;
    let picker_path = match st.get("picker") {
        Some(Value::String(s)) => Some(s.clone()),
        _ => None,
    };
    ctrl.set_picker(Arc::new(FakePicker { path: picker_path }));
    Ok((ctrl, source, dir))
}

// ------------------------------------------------------- so sanh JSON ----
fn strict_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            if x.is_f64() != y.is_f64() {
                return false;
            }
            if x.is_f64() {
                match (x.as_f64(), y.as_f64()) {
                    (Some(fx), Some(fy)) => fx.to_bits() == fy.to_bits(),
                    _ => false,
                }
            } else {
                x == y
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| strict_eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y.iter())
                    .all(|((ka, va), (kb, vb))| ka == kb && strict_eq(va, vb))
        }
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Null, Value::Null) => true,
        _ => false,
    }
}

fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.chars().count() > 200 {
        let t: String = s.chars().take(200).collect();
        format!("{t}...")
    } else {
        s
    }
}

fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let clean: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    let val = |c: u8| -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            b'=' => Some(0),
            _ => None,
        }
    };
    let mut i = 0;
    while i + 3 < clean.len() {
        let a = val(clean[i])?;
        let b = val(clean[i + 1])?;
        let c = val(clean[i + 2])?;
        let d = val(clean[i + 3])?;
        let n = (a << 18) | (b << 12) | (c << 6) | d;
        out.push(((n >> 16) & 0xFF) as u8);
        if clean[i + 2] != b'=' {
            out.push(((n >> 8) & 0xFF) as u8);
        }
        if clean[i + 3] != b'=' {
            out.push((n & 0xFF) as u8);
        }
        i += 4;
    }
    Some(out)
}

fn compare_png(expected: &Value, actual_url: &str) -> Result<(), String> {
    let desc = expected
        .get("$png")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("expected khong phai $png: {}", short(expected)))?;
    if !actual_url.starts_with(PNG_PREFIX) {
        return Err(format!("actual khong phai PNG data URL: {}", short(&json!(actual_url))));
    }
    let raw = b64_decode(&actual_url[PNG_PREFIX.len()..])
        .ok_or_else(|| "base64 PNG khong hop le".to_string())?;
    let actual = astryx_render::pil::io::decode(&raw)
        .map_err(|e| format!("giai PNG Rust: {e}"))?;
    let png_rel = desc
        .get("png")
        .and_then(Value::as_str)
        .ok_or_else(|| "thieu truong png".to_string())?;
    let png_path = repo_root().join(png_rel);
    if !png_path.is_file() {
        return Err(format!(
            "chua co anh {}: phai chay parity/record_backend_turzx.py truoc",
            png_path.display()
        ));
    }
    let ref_bytes = fs::read(&png_path).map_err(|e| format!("doc {}: {e}", png_path.display()))?;
    let exp = astryx_render::pil::io::decode(&ref_bytes)
        .map_err(|e| format!("giai PNG Python {}: {e}", png_path.display()))?;
    let ew = desc.get("w").and_then(Value::as_i64).unwrap_or(-1);
    let eh = desc.get("h").and_then(Value::as_i64).unwrap_or(-1);
    if exp.width() as i64 != ew || exp.height() as i64 != eh {
        return Err("desc w/h khong khop anh Python".to_string());
    }
    let emode = desc.get("mode").and_then(Value::as_str).unwrap_or("");
    if exp.mode().name() != emode {
        return Err(format!("mode anh Python {} != desc {emode}", exp.mode().name()));
    }
    if actual.mode() != exp.mode() {
        return Err(format!(
            "mode khac: python {} != rust {}",
            exp.mode().name(),
            actual.mode().name()
        ));
    }
    if actual.size() != exp.size() {
        return Err(format!(
            "kich thuoc khac: python {:?} != rust {:?}",
            exp.size(),
            actual.size()
        ));
    }
    let ch = exp.channels();
    let (w, h) = exp.size();
    let area = (w as usize) * (h as usize);
    let ed = exp.data();
    let ad = actual.data();
    let mut maxd = 0i32;
    let mut over2 = 0usize;
    for p in 0..area {
        let mut worst = 0i32;
        for c in 0..ch {
            let d = (ed[p * ch + c] as i32 - ad[p * ch + c] as i32).abs();
            if d > worst {
                worst = d;
            }
        }
        if worst > 2 {
            over2 += 1;
        }
        if worst > maxd {
            maxd = worst;
        }
    }
    if maxd > 32 {
        return Err(format!(
            "diem anh lech max {maxd} > 32 ({over2} / {area} diem lech >2)"
        ));
    }
    if area > 0 && over2 * 100 > area {
        return Err(format!(
            "{over2} / {area} diem ({:.2}%) lech qua 2 muc > 1% (max {maxd})",
            (over2 as f64) * 100.0 / area as f64
        ));
    }
    Ok(())
}

/// So sanh out; ho tro marker {"$png": ...} va kieu int/float/bit.
fn compare_value(expected: &Value, actual: &Value, path: &str) -> Result<(), String> {
    if let Value::Object(m) = expected {
        if m.len() == 1 && m.contains_key("$png") {
            let url = actual
                .as_str()
                .ok_or_else(|| format!("{path}: expected $png nhung actual khong phai chuoi"))?;
            return compare_png(expected, url);
        }
    }
    match (expected, actual) {
        (Value::Array(e), Value::Array(a)) => {
            if e.len() != a.len() {
                return Err(format!("{path}: do dai khac {} != {}", e.len(), a.len()));
            }
            for (i, (ev, av)) in e.iter().zip(a.iter()).enumerate() {
                compare_value(ev, av, &format!("{path}[{i}]"))?;
            }
            Ok(())
        }
        (Value::Object(e), Value::Object(a)) => {
            if e.len() != a.len() {
                return Err(format!(
                    "{path}: so khoa khac {} != {} (actual {})",
                    e.len(),
                    a.len(),
                    short(actual)
                ));
            }
            for ((ek, ev), (ak, av)) in e.iter().zip(a.iter()) {
                if ek != ak {
                    return Err(format!("{path}: thu tu khoa khac: {ek} != {ak}"));
                }
                compare_value(ev, av, &format!("{path}.{ek}"))?;
            }
            Ok(())
        }
        _ => {
            if strict_eq(expected, actual) {
                Ok(())
            } else {
                Err(format!(
                    "{path}: khac: python {} != rust {}",
                    short(expected),
                    short(actual)
                ))
            }
        }
    }
}

fn replace_id(v: &Value, old: &str, new: &str) -> Value {
    match v {
        Value::String(s) => {
            if s == old {
                Value::String(new.to_string())
            } else {
                v.clone()
            }
        }
        Value::Array(a) => Value::Array(a.iter().map(|x| replace_id(x, old, new)).collect()),
        Value::Object(m) => {
            let mut out = Map::new();
            for (k, x) in m {
                let nk = if k == old { new.to_string() } else { k.clone() };
                out.insert(nk, replace_id(x, old, new));
            }
            Value::Object(out)
        }
        _ => v.clone(),
    }
}

fn run_case(case: &Value) -> Result<(), String> {
    let name = case
        .get("fn")
        .and_then(Value::as_str)
        .ok_or_else(|| "thieu fn".to_string())?;
    let args = case
        .get("args")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let st = case.get("state").cloned().unwrap_or_else(|| json!({}));
    let (ctrl, source, dir) = build_controller(&st, "case")?;
    let result = (|| -> Result<(), String> {
        if FEED_FNS.contains(&name) {
            ctrl.tick_gpu();
        }
        let ticks = st.get("history_ticks").and_then(Value::as_u64).unwrap_or(0);
        if ticks > 0 {
            ctrl.tick_gpu();
            for _ in 0..ticks {
                ctrl.tick_sensors();
            }
        }
        let res = ctrl.call(name, &args);
        match (case.get("err"), res) {
            (Some(expected_err), Err(e)) => {
                let en = expected_err.as_str().unwrap_or("");
                if e.name != en {
                    return Err(format!("ten loi khac: python {en} != rust {}", e.name));
                }
                if let Some(msg) = case.get("err_msg").and_then(Value::as_str) {
                    if e.message != msg {
                        return Err(format!(
                            "cau loi khac: python {msg:?} != rust {:?}",
                            e.message
                        ));
                    }
                }
                Ok(())
            }
            (Some(expected_err), Ok(v)) => Err(format!(
                "python loi {} nhung rust tra {}",
                expected_err,
                short(&v)
            )),
            (None, Err(e)) => Err(format!(
                "python ok nhung rust loi {}: {}",
                e.name, e.message
            )),
            (None, Ok(v)) => {
                let mut actual = v;
                let mut new_id: Option<String> = None;
                if ID_FNS.contains(&name) {
                    let id = actual
                        .get("id")
                        .and_then(Value::as_str)
                        .map(|s| s.to_string());
                    let ok = actual.get("ok").and_then(Value::as_bool).unwrap_or(false);
                    if ok {
                        if let Some(id) = id {
                            actual = replace_id(&actual, &id, "$NEW_ID");
                            new_id = Some(id);
                        }
                    }
                }
                let expected = case.get("out").cloned().unwrap_or(Value::Null);
                compare_value(&expected, &actual, "out")?;
                if let Some(saved_exp) = case.get("saved") {
                    let cfg_path = dir.join("config.json");
                    let mut saved_actual = match fs::read_to_string(&cfg_path) {
                        Ok(text) => serde_json::from_str::<Value>(&text)
                            .map_err(|e| format!("config.json khong hop le: {e}"))?,
                        Err(_) => Value::Null,
                    };
                    if let Some(id) = new_id.as_deref() {
                        saved_actual = replace_id(&saved_actual, id, "$NEW_ID");
                    }
                    compare_value(saved_exp, &saved_actual, "saved")?;
                }
                // win_close / quit_app phai goi shutdown (dung PresentMon + tien trinh cam bien).
                if name == "win_close" || name == "quit_app" {
                    if source.shutdown_count.load(Ordering::SeqCst) == 0 {
                        return Err(format!("{name} khong goi Controller::shutdown"));
                    }
                }
                Ok(())
            }
        }
    })();
    // don file tam
    let _ = fs::remove_dir_all(&dir);
    result
}

fn load_parity() -> VecDeque<Value> {
    let path = std::env::var("ASTRYX_PARITY_BACKEND_TURZX").unwrap_or_else(|_| {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../parity/backend_turzx.jsonl"
        )
        .to_string()
    });
    let data = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("doc {path}: {e} (chay parity/record_backend_turzx.py truoc)"));
    let mut out = VecDeque::new();
    for (i, line) in data.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let case: Value =
            serde_json::from_str(line).unwrap_or_else(|e| panic!("dong {}: {e}", i + 1));
        out.push_back(case);
    }
    out
}

#[test]
fn parity_backend_turzx_all_cases() {
    let cases = load_parity();
    assert!(cases.len() >= 60, "it qua: {}", cases.len());
    let mut failed = Vec::new();
    let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
    let total = cases.len();
    for case in cases {
        let name = case
            .get("fn")
            .and_then(Value::as_str)
            .unwrap_or("?")
            .to_string();
        *counts.entry(name.clone()).or_insert(0) += 1;
        if let Err(e) = run_case(&case) {
            failed.push(format!("{name}: {e}"));
        }
    }
    assert!(
        failed.is_empty(),
        "{} / {} ca lech:\n{}",
        failed.len(),
        total,
        failed.join("\n")
    );
}

#[test]
fn parity_has_required_functions() {
    let cases = load_parity();
    let mut fns = std::collections::BTreeSet::new();
    for c in cases.iter() {
        if let Some(n) = c.get("fn").and_then(Value::as_str) {
            fns.insert(n.to_string());
        }
    }
    for need in [
        "turzx_save",
        "turzx_preview",
        "turzx_sources",
        "turzx_widget_types",
        "turzx_templates",
        "turzx_add_layout",
        "turzx_delete_layout",
        "turzx_duplicate_layout",
        "turzx_pick_file",
        "mb_lcd_pick_image",
        "vga_lcd_pick_file",
        "mb_lcd_set_draft",
        "vga_lcd_save",
        "vga_led_save",
        "win_begin_drag",
        "win_close",
        "hide_to_tray",
        "quit_app",
    ] {
        assert!(fns.contains(need), "thieu ca cho {need}");
    }
}

#[test]
fn turzx_preview_from_four_threads_does_not_block() {
    let cases = load_parity();
    let case = cases
        .iter()
        .find(|c| c.get("fn").and_then(Value::as_str) == Some("turzx_preview"))
        .cloned()
        .unwrap_or_else(|| panic!("khong co ca turzx_preview"));
    let st = case.get("state").cloned().unwrap_or_else(|| json!({}));
    let (ctrl, _source, dir) = build_controller(&st, "threads").expect("tao controller");
    ctrl.tick_gpu();
    let barrier = Arc::new(Barrier::new(4));
    let (tx, rx) = mpsc::channel::<Result<Value, ApiError>>();
    let mut handles = Vec::new();
    for _ in 0..4 {
        let c = Arc::clone(&ctrl);
        let b = Arc::clone(&barrier);
        let tx = tx.clone();
        handles.push(thread::spawn(move || {
            b.wait();
            let r = c.call("turzx_preview", &[Value::Null]);
            let _ = tx.send(r);
        }));
    }
    drop(tx);
    let mut ok = 0usize;
    for _ in 0..4 {
        match rx.recv_timeout(Duration::from_secs(60)) {
            Ok(Ok(v)) => {
                assert_eq!(v.get("ok").and_then(Value::as_bool), Some(true), "preview: {}", short(&v));
                assert!(v.get("png").and_then(Value::as_str).map(|s| s.starts_with(PNG_PREFIX)).unwrap_or(false));
                ok += 1;
            }
            Ok(Err(e)) => panic!("preview loi: {} {}", e.name, e.message),
            Err(_) => panic!("preview treo qua 60s"),
        }
    }
    assert_eq!(ok, 4);
    for h in handles {
        let _ = h.join();
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn invalid_inputs_return_errors_without_panic() {
    let st = json!({
        "cfg": {
            "turzx": {"layouts": {"l1": {"name": "A", "orient": "landscape", "widgets": []}}, "active": "l1"},
            "gpu": {}
        },
        "now": 1_766_000_000.0,
        "mono": 1000.0,
        "sensors": {},
        "storage": {"drives": []},
        "psutil": null,
        "quota": {}
    });
    let (ctrl, _source, dir) = build_controller(&st, "invalid").expect("tao controller");
    ctrl.set_picker(Arc::new(FakePicker { path: None }));

    // patch sai kieu -> khong panic
    let r = ctrl.call("turzx_save", &[json!([1, 2, 3])]).expect("turzx_save list");
    assert_eq!(r.get("ok").and_then(Value::as_bool), Some(true));

    let r = ctrl
        .call("turzx_add_layout", &[json!(123), json!(null)])
        .expect("add layout so");
    assert_eq!(r.get("ok").and_then(Value::as_bool), Some(false));

    let r = ctrl
        .call("turzx_delete_layout", &[json!({"a": 1})])
        .expect("delete dict");
    assert_eq!(r.get("ok").and_then(Value::as_bool), Some(false));

    let r = ctrl
        .call("turzx_preview", &[json!({"a": 1})])
        .expect("preview dict id");
    assert_eq!(r.get("ok").and_then(Value::as_bool), Some(false));
    assert_eq!(r.get("png").and_then(Value::as_str), Some(""));

    let r = ctrl
        .call("turzx_pick_file", &[json!({"x": 1})])
        .expect("pick kind dict");
    assert_eq!(r.get("ok").and_then(Value::as_bool), Some(false));

    // vga_lcd_save voi chuoi chua "override" -> TypeError nhu Python
    let err = ctrl
        .call("vga_lcd_save", &[json!("co override day")])
        .expect_err("phai loi TypeError");
    assert_eq!(err.name, "TypeError");

    // mb_lcd_set_draft voi patch sai kieu -> bo qua, khong panic
    let r = ctrl
        .call("mb_lcd_set_draft", &[json!(123)])
        .expect("set draft");
    assert_eq!(r.get("ok").and_then(Value::as_bool), Some(true));
    assert!(r.get("draft").map(Value::is_object).unwrap_or(false));

    // picker huy -> cancelled
    let r = ctrl.call("mb_lcd_pick_image", &[]).expect("pick image");
    assert_eq!(r.get("cancelled").and_then(Value::as_bool), Some(true));

    let _ = fs::remove_dir_all(&dir);
}

fn snapshot_tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        if let Ok(rd) = fs::read_dir(&d) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.is_file() {
                    let rel = p
                        .strip_prefix(dir)
                        .unwrap_or(&p)
                        .to_string_lossy()
                        .to_string();
                    out.push((rel, fs::read(&p).unwrap_or_default()));
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// `--live`: chi doc cau hinh Python mot lan khi chua co cau hinh rieng; khong bao gio ghi
/// vao thu muc `RogLcdStudio` (mo phong bang legacy_config truyen vao nhu live_controller).
#[test]
fn live_reads_legacy_once_and_never_writes_roglcdstudio() {
    let base = temp_dir("live_legacy");
    let legacy_dir = base.join("RogLcdStudio");
    let _ = fs::create_dir_all(&legacy_dir);
    let legacy_cfg = legacy_dir.join("config.json");
    let _ = fs::write(
        &legacy_cfg,
        serde_json::to_string_pretty(&json!({
            "mode": 4, "brightness": 66, "ui_theme": "system", "ui_skin": "astral", "ui_scale": 100
        }))
        .unwrap_or_default(),
    );
    let _ = fs::write(legacy_dir.join("state.json"), "{\"x\":1}");
    let before = snapshot_tree(&legacy_dir);

    let data_dir = base.join("Astryx-rs");
    let source = Arc::new(FakeSource::new(&json!({})));
    let mut opts = ControllerOptions::new(repo_root(), &data_dir);
    opts.legacy_config = Some(legacy_cfg.clone());
    opts.log_file = None;
    opts.version = "1.2.3".to_string();
    let ctrl = Controller::with_source(opts.clone(), source.clone()).expect("controller live");
    let boot = ctrl.call("bootstrap", &[]).expect("bootstrap");
    assert_eq!(boot["cfg"]["brightness"], json!(66));
    // Goi cac ham co luu: chi duoc ghi data_dir rieng
    let _ = ctrl.call("set_ui_theme", &[json!("light")]);
    let _ = ctrl.call("turzx_save", &[json!({"brightness": 40})]);
    let _ = ctrl.call("vga_led_save", &[json!({"rgb_brightness": 5})]);
    let _ = ctrl.call("mb_led_save", &[json!({"all": {"mode": "Static"}})]);
    let _ = ctrl.call("win_close", &[]);
    ctrl.shutdown();
    drop(ctrl);

    let after = snapshot_tree(&legacy_dir);
    assert_eq!(before, after, "khong duoc ghi/doi file trong RogLcdStudio");
    let own = data_dir.join("config.json");
    assert!(own.is_file(), "phai co config.json rieng trong data_dir");

    // Doi file legacy sau lan doc dau: lan sau chi doc cau hinh rieng, khong doc lai legacy.
    let _ = fs::write(&legacy_cfg, "{\"brightness\": 11}");
    let ctrl2 = Controller::with_source(opts, source.clone()).expect("controller live 2");
    let boot2 = ctrl2.call("bootstrap", &[]).expect("bootstrap 2");
    assert_eq!(
        boot2["cfg"]["brightness"],
        json!(66),
        "lan sau khong duoc doc lai file legacy"
    );
    assert_eq!(boot2["cfg"]["ui_theme"], json!("light"));
    let after2 = snapshot_tree(&legacy_dir);
    let mut expected_after2 = after.clone();
    for item in expected_after2.iter_mut() {
        if item.0 == "config.json" {
            item.1 = fs::read(&legacy_cfg).unwrap_or_default();
        }
    }
    assert_eq!(expected_after2, after2);
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn sua_cau_hinh_tai_cho_tang_so_hieu_phien_ban() {
    let st = json!({"cfg": {}, "applied": {}});
    let (ctrl, _source, dir) = build_controller(&st, "cfg-rev").expect("controller");
    let r0 = ctrl.turzx_config_revision();

    // `turzx_save` sua thang `store.cfg` tai cho (fill_cfg + save_patch).
    let res = ctrl.turzx_save(Some(&json!({"fps": 5})));
    assert_eq!(res.get("ok"), Some(&json!(true)), "{res}");
    let r1 = ctrl.turzx_config_revision();
    assert!(r1 > r0, "sua cfg tai cho phai tang phien ban: {r0} -> {r1}");

    // Sua tiep lan nua (khong doi noi dung) van la mot lan ghi -> so hieu tang.
    let res2 = ctrl.turzx_save(Some(&json!({"fps": 5})));
    assert_eq!(res2.get("ok"), Some(&json!(true)), "{res2}");
    let r2 = ctrl.turzx_config_revision();
    assert!(r2 > r1, "lan ghi sau phai tang phien ban: {r1} -> {r2}");

    let _ = fs::remove_dir_all(&dir);
}

struct RevClock;

impl Clock for RevClock {
    fn monotonic(&self) -> f64 {
        0.0
    }
    fn wall(&self) -> f64 {
        1_766_000_000.0
    }
    fn sleep(&self, _seconds: f64) {}
}

#[test]
fn ap_dung_cau_hinh_tang_so_hieu_phien_ban() {
    let dir = temp_dir("cfg-rev-apply");
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::Turzx);
    let hid = Arc::new(FakeHidBus::with_devices(gate.clone(), vec![]));
    let bulk = Arc::new(FakeBulkBus::new(gate.clone()));
    let set = DeviceSet::attached(hid, bulk, Arc::new(RevClock), gate, false)
        .with_manual_runners();
    let source = Arc::new(FakeSource::new(&json!({})));
    let mut opts = ControllerOptions::new(repo_root(), &dir);
    opts.legacy_config = None;
    opts.log_file = None;
    opts.version = "1.2.3".to_string();
    let ctrl = Controller::with_devices(opts, source, set).expect("controller");
    ctrl.set_picker(Arc::new(FakePicker { path: None }));

    let r0 = ctrl.turzx_config_revision();
    let res = ctrl.turzx_apply();
    assert_eq!(res.get("ok"), Some(&json!(true)), "{res}");
    let r1 = ctrl.turzx_config_revision();
    assert!(
        r1 > r0,
        "commit applied (turzx_apply) phai tang phien ban: {r0} -> {r1}"
    );
    ctrl.shutdown();
    let _ = fs::remove_dir_all(&dir);
}
