//! Test parity Aqua Computer (D5 NEXT + LEAKSHIELD):
//! - `aqua.manager`: replay tung thao tac HID ghi trong `parity/dev_aqua.jsonl`
//!   (cung thu tu, cung byte, cung ket qua), chay lai `AquaManager` tren
//!   ReplayHidBus + FakeClock + thu muc tam; so ket qua tung lenh, danh sach
//!   file sao luu sau moi lenh, cac lan sleep, va toan bo thao tac HID.
//! - `aqua.d5_decode` / `aqua.d5_valid` / `aqua.leak_decode`: so truc tiep voi
//!   `astryx_core::aqua`.
//!
//! File mau lay tu `parity/dev_aqua.jsonl`, doi bang env `ASTRYX_PARITY_DEV_AQUA`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, UNIX_EPOCH};

use astryx_core::aqua as core_aqua;
use astryx_device::aqua::AquaManager;
use astryx_device::clock::FakeClock;
use astryx_device::io::{DeviceKind, HidBus, HidDev, HidInfo, IoError, IoResult, WriteGate};
use serde_json::{json, Map, Value};

const TS: f64 = 1_766_000_040.0;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn hex_encode(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        s.push_str(&format!("{x:02x}"));
    }
    s
}

fn hex_nibble(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if b.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(b.len() / 2);
    let mut i = 0usize;
    while i < b.len() {
        let hi = hex_nibble(b[i])?;
        let lo = hex_nibble(b[i + 1])?;
        out.push((hi << 4) | lo);
        i += 2;
    }
    Some(out)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// So JSON chat: so nguyen khac so thuc, so thuc tung bit, thu tu khoa phai giong.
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
                    .zip(y.iter())
                    .all(|((kx, vx), (ky, vy))| kx == ky && json_eq(vx, vy))
        }
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Null, Value::Null) => true,
        _ => false,
    }
}

fn io_from_result(result: &Value) -> IoError {
    let kind = result.get("err").and_then(Value::as_str).unwrap_or("other");
    let msg = result
        .get("msg")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match kind {
        "timeout" => IoError::Timeout,
        "not_found" => IoError::NotFound(msg),
        "busy" => IoError::Busy(msg),
        "gone" => IoError::Gone(msg),
        _ => IoError::Other(msg),
    }
}

// ---------------------------------------------------------------- replay HID --

struct ReplayInner {
    expected: Vec<Value>,
    idx: usize,
    actual: Vec<Value>,
    mismatch: Option<String>,
}

impl ReplayInner {
    fn next_op(&mut self, want: &str) -> Option<Value> {
        let got = self.expected.get(self.idx);
        let ok = got.and_then(|v| v.get("op")).and_then(Value::as_str) == Some(want);
        if ok {
            let v = self.expected[self.idx].clone();
            self.idx += 1;
            Some(v)
        } else {
            self.mismatch = Some(format!(
                "buoc {}: can '{}', file ghi {:?}",
                self.idx,
                want,
                got.and_then(|v| v.get("op"))
            ));
            None
        }
    }
}

struct ReplayBus {
    inner: Arc<Mutex<ReplayInner>>,
    gate: WriteGate,
}

impl HidBus for ReplayBus {
    fn enumerate(&self, vid: u16, pid: u16) -> IoResult<Vec<HidInfo>> {
        let mut g = lock(&self.inner);
        let Some(exp) = g.next_op("enumerate") else {
            return Err(IoError::Other("replay mismatch".to_string()));
        };
        let result = exp.get("result").cloned().unwrap_or(Value::Null);
        let mut op = Map::new();
        op.insert("op".to_string(), json!("enumerate"));
        op.insert("vid".to_string(), json!(vid));
        op.insert("pid".to_string(), json!(pid));
        op.insert("result".to_string(), result.clone());
        g.actual.push(Value::Object(op));
        if result.get("ok").is_some() {
            let mut out = Vec::new();
            if let Some(arr) = result
                .get("ok")
                .and_then(|o| o.get("devices"))
                .and_then(Value::as_array)
            {
                for d in arr {
                    out.push(HidInfo {
                        path: d.get("path").and_then(Value::as_str).unwrap_or("").to_string(),
                        vid: d.get("vid").and_then(Value::as_u64).unwrap_or(0) as u16,
                        pid: d.get("pid").and_then(Value::as_u64).unwrap_or(0) as u16,
                        interface_number: d
                            .get("interface_number")
                            .and_then(Value::as_i64)
                            .unwrap_or(-1) as i32,
                        usage_page: d.get("usage_page").and_then(Value::as_u64).unwrap_or(0)
                            as u16,
                        usage: d.get("usage").and_then(Value::as_u64).unwrap_or(0) as u16,
                        product: d.get("product").and_then(Value::as_str).unwrap_or("").to_string(),
                        serial: d.get("serial").and_then(Value::as_str).unwrap_or("").to_string(),
                    });
                }
            }
            Ok(out)
        } else {
            Err(io_from_result(&result))
        }
    }

    fn open(&self, path: &str, kind: DeviceKind) -> IoResult<Box<dyn HidDev>> {
        let mut g = lock(&self.inner);
        let Some(exp) = g.next_op("open") else {
            return Err(IoError::Other("replay mismatch".to_string()));
        };
        let result = exp.get("result").cloned().unwrap_or(Value::Null);
        let mut op = Map::new();
        op.insert("op".to_string(), json!("open"));
        op.insert("path".to_string(), json!(path));
        op.insert("kind".to_string(), json!(kind.key()));
        op.insert("result".to_string(), result.clone());
        g.actual.push(Value::Object(op));
        if result.get("ok").is_some() {
            Ok(Box::new(ReplayHidDev {
                inner: Arc::clone(&self.inner),
                path: path.to_string(),
                gate: self.gate.clone(),
                kind,
            }))
        } else {
            Err(io_from_result(&result))
        }
    }
}

struct ReplayHidDev {
    inner: Arc<Mutex<ReplayInner>>,
    path: String,
    gate: WriteGate,
    kind: DeviceKind,
}

impl Drop for ReplayHidDev {
    fn drop(&mut self) {
        let mut g = lock(&self.inner);
        let exp = g.next_op("close");
        if let Some(e) = exp {
            if e.get("path").and_then(Value::as_str) != Some(self.path.as_str()) {
                g.mismatch = Some(format!(
                    "close path {} khac file {:?}",
                    self.path,
                    e.get("path")
                ));
            }
        }
        let mut op = Map::new();
        op.insert("op".to_string(), json!("close"));
        op.insert("path".to_string(), json!(self.path));
        g.actual.push(Value::Object(op));
    }
}

impl ReplayHidDev {
    fn log_result_op(&self, g: &mut ReplayInner, kind: &str, params: &[(&str, Value)], result: Value) -> Value {
        let mut op = Map::new();
        op.insert("op".to_string(), json!(kind));
        for (k, v) in params {
            op.insert((*k).to_string(), v.clone());
        }
        op.insert("result".to_string(), result.clone());
        g.actual.push(Value::Object(op));
        result
    }
}

fn data_hex(data: &[u8]) -> Value {
    json!({"$b": hex_encode(data)})
}

impl HidDev for ReplayHidDev {
    fn write(&mut self, data: &[u8]) -> IoResult<usize> {
        let _ = self.gate.check(self.kind);
        let mut g = lock(&self.inner);
        let Some(exp) = g.next_op("write") else {
            return Err(IoError::Other("replay mismatch".to_string()));
        };
        let result = exp.get("result").cloned().unwrap_or(Value::Null);
        let result = self.log_result_op(
            &mut g,
            "write",
            &[("data", data_hex(data))],
            result,
        );
        match result.get("ok").and_then(Value::as_u64) {
            Some(n) => Ok(n as usize),
            None => Err(io_from_result(&result)),
        }
    }

    fn read(&mut self, _max_len: usize, _timeout_ms: u32) -> IoResult<Vec<u8>> {
        Err(IoError::Other("replay: khong co read".to_string()))
    }

    fn get_feature(&mut self, report_id: u8, len: usize) -> IoResult<Vec<u8>> {
        let mut g = lock(&self.inner);
        let Some(exp) = g.next_op("get") else {
            return Err(IoError::Other("replay mismatch".to_string()));
        };
        let result = exp.get("result").cloned().unwrap_or(Value::Null);
        let result = self.log_result_op(
            &mut g,
            "get",
            &[("rid", json!(report_id)), ("len", json!(len))],
            result,
        );
        if let Some(hex) = result.get("ok").and_then(|o| o.get("$b")).and_then(Value::as_str) {
            return hex_decode(hex).ok_or_else(|| IoError::Other("hex sai".to_string()));
        }
        Err(io_from_result(&result))
    }

    fn send_feature(&mut self, data: &[u8]) -> IoResult<usize> {
        if let Err(e) = self.gate.check(self.kind) {
            return Err(e);
        }
        let mut g = lock(&self.inner);
        let Some(exp) = g.next_op("send") else {
            return Err(IoError::Other("replay mismatch".to_string()));
        };
        let result = exp.get("result").cloned().unwrap_or(Value::Null);
        let result = self.log_result_op(
            &mut g,
            "send",
            &[("data", data_hex(data))],
            result,
        );
        match result.get("ok").and_then(Value::as_u64) {
            Some(n) => Ok(n as usize),
            None => Err(io_from_result(&result)),
        }
    }
}

// ---------------------------------------------------------------- file/tam --

fn scan_files(dir: &Path) -> Value {
    fn walk(dir: &Path, base: &Path, out: &mut Vec<(String, String)>) {
        let rd = match fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(_) => return,
        };
        for ent in rd.flatten() {
            let p = ent.path();
            let ft = match ent.file_type() {
                Ok(ft) => ft,
                Err(_) => continue,
            };
            if ft.is_dir() {
                walk(&p, base, out);
            } else if ft.is_file() {
                if let (Ok(bytes), Ok(rel)) = (fs::read(&p), p.strip_prefix(base)) {
                    let key = rel.to_string_lossy().replace('\\', "/");
                    out.push((key, hex_encode(&bytes)));
                }
            }
        }
    }
    let mut files: Vec<(String, String)> = Vec::new();
    walk(dir, dir, &mut files);
    files.sort();
    let mut m = Map::new();
    for (k, v) in files {
        m.insert(k, Value::String(v));
    }
    Value::Object(m)
}

fn normalize_value(v: &Value, cfg_text: &str) -> Value {
    match v {
        Value::String(s) => Value::String(s.replace(cfg_text, "<CFG>")),
        Value::Array(a) => Value::Array(a.iter().map(|x| normalize_value(x, cfg_text)).collect()),
        Value::Object(o) => {
            let mut m = Map::new();
            for (k, x) in o {
                m.insert(k.clone(), normalize_value(x, cfg_text));
            }
            Value::Object(m)
        }
        other => other.clone(),
    }
}

/// Chuan hoa loi OS do tao thu muc/file: ma loi + loi + dau phan cach duong
/// dan khac nhau giua Linux/Windows (`[Errno 17] File exists: 'a/b'` voi
/// `[WinError 183] ...: 'a\\b'`). Chi ap dung cho thong diep loi sao luu;
/// chuoi khac giu nguyen van.
fn normalize_os_error_text(s: &str) -> String {
    const PREFIXES: [&str; 3] = [
        "Không lưu được bản sao lưu cấu hình D5 NEXT: ",
        "Không lưu được bản sao lưu cấu hình LEAKSHIELD: ",
        "Không đọc được bản sao lưu: ",
    ];
    for prefix in PREFIXES {
        if let Some(rest) = s.strip_prefix(prefix) {
            if rest.starts_with("[Errno ") || rest.starts_with("[WinError ") {
                if let Some(pos) = rest.rfind(": '") {
                    let path = &rest[pos + 3..];
                    if let Some(p) = path.strip_suffix('\'') {
                        let norm_path = p.replace('\\', "/");
                        return format!("{prefix}[OSError] '{norm_path}'");
                    }
                }
            }
            break;
        }
    }
    s.to_string()
}

fn normalize_os_errors(v: &Value) -> Value {
    match v {
        Value::String(s) => Value::String(normalize_os_error_text(s)),
        Value::Array(a) => Value::Array(a.iter().map(normalize_os_errors).collect()),
        Value::Object(o) => {
            let mut m = Map::new();
            for (k, x) in o {
                m.insert(k.clone(), normalize_os_errors(x));
            }
            Value::Object(m)
        }
        other => other.clone(),
    }
}

fn prepare_case_dir(cfg_dir: &Path, files: &Value) {
    let _ = fs::remove_dir_all(cfg_dir);
    let _ = fs::create_dir_all(cfg_dir);
    let Some(obj) = files.as_object() else {
        return;
    };
    for (rel, hx) in obj {
        let Some(bytes) = hx.as_str().and_then(hex_decode) else {
            continue;
        };
        let mut p = cfg_dir.to_path_buf();
        for part in rel.split('/') {
            p.push(part);
        }
        if let Some(parent) = p.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(&p, &bytes);
        if let Ok(f) = fs::OpenOptions::new().write(true).open(&p) {
            let _ = f.set_modified(UNIX_EPOCH + Duration::from_secs_f64(TS));
        }
    }
}

fn sleep_values(clk: &FakeClock, from: usize) -> Vec<Value> {
    let sleeps = clk.sleeps();
    if from >= sleeps.len() {
        return Vec::new();
    }
    sleeps[from..]
        .iter()
        .map(|s| match serde_json::Number::from_f64(*s) {
            Some(n) => Value::Number(n),
            None => Value::Null,
        })
        .collect()
}

fn run_manager_case(rec: &Value, base_dir: &Path) -> Result<(), String> {
    let sc = rec
        .get("args")
        .and_then(|a| a.get(0))
        .ok_or_else(|| "thieu args[0]".to_string())?;
    let out = rec.get("out").ok_or_else(|| "thieu out".to_string())?;
    let name = sc.get("name").and_then(Value::as_str).unwrap_or("case");
    let cfg_dir = base_dir.join(name);
    prepare_case_dir(&cfg_dir, sc.get("files").unwrap_or(&Value::Null));
    let cfg_text = cfg_dir.to_string_lossy().into_owned();

    let expected_ops = out
        .get("ops")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let shared = Arc::new(Mutex::new(ReplayInner {
        expected: expected_ops.clone(),
        idx: 0,
        actual: Vec::new(),
        mismatch: None,
    }));
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::D5Next);
    gate.allow(DeviceKind::Leakshield);
    let bus = ReplayBus {
        inner: Arc::clone(&shared),
        gate,
    };
    let clock_start = sc.get("clock").and_then(Value::as_f64).unwrap_or(TS);
    let tz = sc.get("tz_offset").and_then(Value::as_i64).unwrap_or(0);
    let clk = Arc::new(FakeClock::new(clock_start, 0.0));
    let mgr = AquaManager::new(Box::new(bus), clk.clone(), &cfg_dir)
        .with_tz_offset(tz);

    let calls = sc
        .get("calls")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let expected_results = out
        .get("results")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for (i, call) in calls.iter().enumerate() {
        let m = call.get("m").and_then(Value::as_str).unwrap_or("");
        let sleep_mark = clk.sleeps().len();
        let raw: Result<Value, IoError> = match m {
            "info" => {
                let refresh = call.get("refresh").and_then(Value::as_bool).unwrap_or(false);
                let live = call.get("live").cloned();
                Ok(mgr.info(refresh, live))
            }
            "set_channel" => mgr.set_channel(
                call.get("channel").unwrap_or(&Value::Null),
                call.get("patch").unwrap_or(&Value::Null),
            ),
            "set_light" => mgr.set_light(
                call.get("device").unwrap_or(&Value::Null),
                call.get("patch").unwrap_or(&Value::Null),
            ),
            "set_rgb" => mgr.set_rgb(
                call.get("device").unwrap_or(&Value::Null),
                call.get("zone").unwrap_or(&Value::Null),
                call.get("rgb").unwrap_or(&Value::Null),
            ),
            "restore" => mgr.restore(call.get("device").unwrap_or(&Value::Null)),
            other => Err(IoError::Other(format!("lenh la: {other}"))),
        };
        let actual = match raw {
            Ok(v) => v,
            Err(e) => {
                return Err(format!("{name} call {i} ({m}): WriteLocked/loi {e}"));
            }
        };
        let actual = normalize_os_errors(&normalize_value(&actual, &cfg_text));
        let exp_rec = expected_results
            .get(i)
            .ok_or_else(|| format!("{name} thieu ket qua {i}"))?;
        let exp_out = normalize_os_errors(
            &exp_rec.get("out").cloned().unwrap_or(Value::Null),
        );
        if !json_eq(&actual, &exp_out) {
            return Err(format!(
                "{name} call {i} ({m}) ket qua khac:\n  thuc: {}\n  mau : {}",
                serde_json::to_string(&actual).unwrap_or_default(),
                serde_json::to_string(&exp_out).unwrap_or_default()
            ));
        }
        let files = scan_files(&cfg_dir);
        let exp_files = exp_rec.get("files").cloned().unwrap_or(Value::Null);
        if !json_eq(&files, &exp_files) {
            return Err(format!(
                "{name} call {i} ({m}) file sao luu khac:\n  thuc: {}\n  mau : {}",
                serde_json::to_string(&files).unwrap_or_default(),
                serde_json::to_string(&exp_files).unwrap_or_default()
            ));
        }
        let sleeps = Value::Array(sleep_values(&clk, sleep_mark));
        let exp_sleeps = exp_rec.get("sleeps").cloned().unwrap_or(Value::Null);
        if !json_eq(&sleeps, &exp_sleeps) {
            return Err(format!(
                "{name} call {i} ({m}) sleeps khac: {} vs {}",
                serde_json::to_string(&sleeps).unwrap_or_default(),
                serde_json::to_string(&exp_sleeps).unwrap_or_default()
            ));
        }
    }

    let actual_ops = {
        let g = lock(&shared);
        Value::Array(g.actual.clone())
    };
    let exp_ops = Value::Array(expected_ops);
    if !json_eq(&actual_ops, &exp_ops) {
        return Err(format!(
            "{name} danh sach thao tac HID khac:\n  thuc: {}\n  mau : {}",
            serde_json::to_string(&actual_ops).unwrap_or_default(),
            serde_json::to_string(&exp_ops).unwrap_or_default()
        ));
    }
    let mismatch = lock(&shared).mismatch.clone();
    if let Some(msg) = mismatch {
        return Err(format!("{name}: replay mismatch: {msg}"));
    }
    if sc.get("random").and_then(Value::as_bool) == Some(true) {
        let ops_slice = actual_ops.as_array().map(Vec::as_slice).unwrap_or(&[]);
        check_random_leak_sends(ops_slice)?;
    }
    let _ = fs::remove_dir_all(&cfg_dir);
    Ok(())
}

/// Byte gui ra LEAKSHIELD (feature report) chi duoc khac ban doc o byte 571,
/// bit 0x02 cua 573, khoi RGB 577..=643 va 2 byte CRC cuoi.
fn leak_send_violation(old: &[u8], new: &[u8]) -> Option<String> {
    if old.len() != new.len() {
        return Some(format!("sai do dai {} != {}", new.len(), old.len()));
    }
    let len = old.len();
    for i in 0..len {
        if old[i] == new[i] {
            continue;
        }
        let allowed = match i {
            571 => true,
            573 => (old[i] ^ new[i]) & !0x02 == 0,
            577..=643 => true,
            _ if i + 2 >= len => true,
            _ => false,
        };
        if !allowed {
            return Some(format!(
                "byte {i} khac ngoai vung den/RGB ({:02x} -> {:02x})",
                old[i], new[i]
            ));
        }
    }
    None
}

fn check_random_leak_sends(ops: &[Value]) -> Result<(), String> {
    let mut kind: Option<String> = None;
    let mut last_read: Option<Vec<u8>> = None;
    for op in ops {
        match op.get("op").and_then(Value::as_str) {
            Some("open") => {
                kind = op.get("kind").and_then(Value::as_str).map(str::to_string);
                last_read = None;
            }
            Some("close") => {
                kind = None;
                last_read = None;
            }
            Some("get") => {
                if kind.as_deref() == Some("leakshield") {
                    if let Some(hex) = op
                        .get("result")
                        .and_then(|r| r.get("ok"))
                        .and_then(|o| o.get("$b"))
                        .and_then(Value::as_str)
                    {
                        if let Some(bytes) = hex_decode(hex) {
                            last_read = Some(bytes);
                        }
                    }
                }
            }
            Some("send") => {
                if kind.as_deref() == Some("leakshield") {
                    let old = last_read
                        .as_ref()
                        .ok_or_else(|| "LEAKSHIELD gui khi chua doc duoc cau hinh".to_string())?;
                    let data = op
                        .get("data")
                        .and_then(|d| d.get("$b"))
                        .and_then(Value::as_str)
                        .and_then(hex_decode)
                        .ok_or_else(|| "send thieu data".to_string())?;
                    if let Some(v) = leak_send_violation(old, &data) {
                        return Err(format!("LEAKSHIELD gui khac ban doc: {v}"));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn run_decode(rec: &Value, fn_name: &str) -> Result<(), String> {
    let hex = rec
        .get("args")
        .and_then(|a| a.get(0))
        .and_then(|v| v.get("$b"))
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{fn_name}: thieu $b"))?;
    let data = hex_decode(hex).ok_or_else(|| format!("{fn_name}: hex sai"))?;
    let actual = match fn_name {
        "aqua.d5_decode" => core_aqua::d5next::decode_report(&data),
        "aqua.d5_valid" => Value::Bool(core_aqua::d5next::valid_report(&data)),
        "aqua.leak_decode" => core_aqua::leakshield::decode_report(&data),
        other => return Err(format!("fn la: {other}")),
    };
    let expected = rec.get("out").cloned().unwrap_or(Value::Null);
    if !json_eq(&actual, &expected) {
        return Err(format!(
            "{fn_name} ({data:?}) khac:\n  thuc: {}\n  mau : {}",
            serde_json::to_string(&actual).unwrap_or_default(),
            serde_json::to_string(&expected).unwrap_or_default()
        ));
    }
    Ok(())
}

#[test]
fn parity_dev_aqua() {
    let path = match env::var("ASTRYX_PARITY_DEV_AQUA") {
        Ok(s) => {
            let p = PathBuf::from(&s);
            if p.exists() {
                p
            } else {
                // Cargo test chay voi cwd = rust/device; duong dan tuong doi
                // tinh tu goc project.
                root().join(s)
            }
        }
        Err(_) => root().join("parity").join("dev_aqua.jsonl"),
    };
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => {
            assert!(false, "khong doc duoc {}: {e}", path.display());
            return;
        }
    };
    let base_dir = root().join("rust").join("target").join("parity-aqua-tests");
    if let Err(e) = fs::create_dir_all(&base_dir) {
        assert!(false, "khong tao duoc {}: {e}", base_dir.display());
        return;
    }
    let mut total = 0usize;
    let mut mgr_count = 0usize;
    let mut dec_count = 0usize;
    let mut errors: Vec<String> = Vec::new();
    for (ln, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let rec: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                errors.push(format!("dong {} khong phai JSON: {e}", ln + 1));
                continue;
            }
        };
        let fn_name = rec.get("fn").and_then(Value::as_str).unwrap_or("");
        total += 1;
        let res = match fn_name {
            "aqua.manager" => {
                mgr_count += 1;
                run_manager_case(&rec, &base_dir)
            }
            "aqua.d5_decode" | "aqua.d5_valid" | "aqua.leak_decode" => {
                dec_count += 1;
                run_decode(&rec, fn_name)
            }
            other => Err(format!("fn la: {other}")),
        };
        if let Err(e) = res {
            errors.push(format!("dong {}: {e}", ln + 1));
        }
    }
    assert!(total >= 100, "chi co {total} ca");
    assert!(mgr_count > 0 && dec_count > 0, "thieu loai ca");
    assert!(
        errors.is_empty(),
        "{} ca lech:\n{}",
        errors.len(),
        errors.join("\n")
    );
}

#[test]
fn chuan_hoa_loi_he_dieu_hanh() {
    let linux = "Không lưu được bản sao lưu cấu hình D5 NEXT: [Errno 17] File exists: '<CFG>/aqua_backup'";
    let win = "Không lưu được bản sao lưu cấu hình D5 NEXT: [WinError 183] Cannot create a file when that file already exists.: '<CFG>\\aqua_backup'";
    assert_eq!(normalize_os_error_text(linux), normalize_os_error_text(win));
    assert_eq!(
        normalize_os_error_text(linux),
        "Không lưu được bản sao lưu cấu hình D5 NEXT: [OSError] '<CFG>/aqua_backup'"
    );
    let leak_linux = "Không lưu được bản sao lưu cấu hình LEAKSHIELD: [Errno 17] File exists: 'C:/x/aqua_backup'";
    let leak_win = "Không lưu được bản sao lưu cấu hình LEAKSHIELD: [WinError 183] x: 'C:\\x\\aqua_backup'";
    assert_eq!(
        normalize_os_error_text(leak_linux),
        normalize_os_error_text(leak_win)
    );
    // Loi khac giu nguyen van.
    for other in [
        "Không ghi được cấu hình D5 NEXT: [Errno 5] Input/output error: '<CFG>/x'",
        "Bản sao lưu sai CRC",
        "Không đọc được bản sao lưu: lỗi khác",
    ] {
        assert_eq!(normalize_os_error_text(other), other);
    }
}
