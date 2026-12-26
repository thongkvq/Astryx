//! Parity noi thiet bi voi ban Python (`parity/record_dev_api.py`).
//!
//! Moi dong JSONL la mot kich ban: cau hinh ban dau, thiet bi gia (HID),
//! chuoi loi goi API, ket qua, `applied`, file config da luu va trinh tu
//! thao tac ra thiet bi. Test dung lai dung cac phan hoi thiet bi ma Python
//! da thay (tu `ops`) de thiet bi gia Rust di theo cung kich ban.

use astryx::api::Backend;
use astryx::backend::devices::DeviceSet;
use astryx::backend::files::NoPicker;
use astryx::backend::sensor_merge::SensorConfig;
use astryx::backend::source::LiveSource;
use astryx::backend::{Controller, ControllerOptions};
use astryx_device::clock::FakeClock;
use astryx_device::io::{
    BulkBus, BulkDev, Clock, DeviceKind, HidBus, HidDev, HidInfo, IoError, IoResult, WriteGate,
};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

static SEQ: AtomicUsize = AtomicUsize::new(1);

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn temp_dir() -> PathBuf {
    let base = repo_root().join("rust").join("target").join("parity-dev-api-rust");
    let _ = fs::create_dir_all(&base);
    let p = base.join(format!("{}_{}", std::process::id(), SEQ.fetch_add(1, Ordering::SeqCst)));
    let _ = fs::remove_dir_all(&p);
    let _ = fs::create_dir_all(&p);
    p
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if b.len() % 2 != 0 {
        return None;
    }
    let v = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(b.len() / 2);
    let mut i = 0;
    while i < b.len() {
        out.push((v(b[i])? << 4) | v(b[i + 1])?);
        i += 2;
    }
    Some(out)
}

fn as_bytes_marker(v: &Value) -> Option<Vec<u8>> {
    let m = v.as_object()?;
    let h = m.get("$b")?.as_str()?;
    hex_decode(h)
}

fn as_marker(v: &Value) -> Option<&str> {
    let m = v.as_object()?;
    if m.len() == 1 {
        m.get("$f").and_then(Value::as_str)
    } else {
        None
    }
}

fn strict_eq(a: &Value, b: &Value) -> bool {
    if let (Some(x), Some(y)) = (as_marker(a), as_marker(b)) {
        return x == y;
    }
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
                    .all(|(k, v)| y.get(k).map(|w| strict_eq(v, w)).unwrap_or(false))
        }
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Null, Value::Null) => true,
        _ => false,
    }
}

fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.chars().count() > 300 {
        format!("{}...", s.chars().take(300).collect::<String>())
    } else {
        s
    }
}

fn compare(exp: &Value, act: &Value, path: &str, errs: &mut Vec<String>) {
    if strict_eq(exp, act) {
        return;
    }
    match (exp, act) {
        (Value::Object(e), Value::Object(a)) => {
            if e.len() != a.len() {
                errs.push(format!(
                    "{path}: so khoa khac {} != {} exp={} act={}",
                    e.len(),
                    a.len(),
                    short(exp),
                    short(act)
                ));
            }
            for (k, ev) in e {
                match a.get(k) {
                    Some(av) => compare(ev, av, &format!("{path}.{k}"), errs),
                    None => errs.push(format!("{path}.{k}: thieu")),
                }
            }
            for k in a.keys() {
                if !e.contains_key(k) {
                    errs.push(format!("{path}.{k}: thua"));
                }
            }
        }
        (Value::Array(e), Value::Array(a)) => {
            if e.len() != a.len() {
                errs.push(format!("{path}: do dai khac {} != {}", e.len(), a.len()));
            }
            for (i, (ev, av)) in e.iter().zip(a.iter()).enumerate() {
                compare(ev, av, &format!("{path}[{i}]"), errs);
            }
        }
        _ => errs.push(format!(
            "{path}: khac exp={} act={}",
            short(exp),
            short(act)
        )),
    }
}

struct FakeSource {
    now: f64,
    mono: f64,
}

impl LiveSource for FakeSource {
    fn read_sensor_parts(&self, _cfg: &SensorConfig) -> Value {
        Value::Object(Map::new())
    }
    fn now(&self) -> f64 {
        self.now
    }
    fn mono(&self) -> f64 {
        self.mono
    }
    fn tz_offset_secs(&self) -> i64 {
        0
    }
    fn aquasuite_running(&self) -> bool {
        false
    }
}

fn io_err_json(e: &IoError) -> Value {
    match e {
        IoError::Timeout => json!({"err": "timeout", "msg": "Hết thời gian chờ thiết bị"}),
        IoError::NotFound(m) => json!({"err": "not_found", "msg": m}),
        IoError::Busy(m) => json!({"err": "busy", "msg": m}),
        IoError::Gone(m) => json!({"err": "gone", "msg": m}),
        IoError::Other(m) => json!({"err": "other", "msg": m}),
        IoError::WriteLocked(k) => json!({"err": "locked", "msg": k.key()}),
    }
}

fn io_err_from_json(v: &Value) -> Option<IoError> {
    let o = v.as_object()?;
    let kind = o.get("err")?.as_str()?;
    let msg = o
        .get("msg")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Some(match kind {
        "timeout" => IoError::Timeout,
        "not_found" => IoError::NotFound(msg),
        "busy" => IoError::Busy(msg),
        "gone" => IoError::Gone(msg),
        "locked" => match DeviceKind::from_key(&msg) {
            Some(k) => IoError::WriteLocked(k),
            None => IoError::Other(msg),
        },
        _ => IoError::Other(msg),
    })
}

fn bytes_json(b: &[u8]) -> Value {
    json!({"$b": hex_encode(b)})
}

fn bytes_from_json(v: &Value) -> Option<Vec<u8>> {
    v.as_object()?.get("$b")?.as_str().and_then(hex_decode)
}

type OpQueues = Mutex<BTreeMap<String, VecDeque<Value>>>;

fn pop_expected(q: &OpQueues, target: &str, op: &str) -> Option<Value> {
    let mut g = q.lock().unwrap_or_else(|e| e.into_inner());
    let queue = g.get_mut(target)?;
    let matches = queue
        .front()
        .and_then(|v| v.get("op"))
        .and_then(Value::as_str)
        == Some(op);
    if matches {
        queue.pop_front()
    } else {
        None
    }
}

fn build_op_queues(expected_ops: &Value) -> BTreeMap<String, VecDeque<Value>> {
    let mut out: BTreeMap<String, VecDeque<Value>> = BTreeMap::new();
    if let Some(arr) = expected_ops.as_array() {
        for op in arr {
            if let Some(t) = op.get("target").and_then(Value::as_str) {
                out.entry(t.to_string()).or_default().push_back(op.clone());
            }
        }
    }
    out
}

#[derive(Clone)]
struct HidSpec {
    info: HidInfo,
    open_err: Option<IoError>,
}

fn parse_hid_specs(scenario: &Value) -> Vec<HidSpec> {
    let mut out = Vec::new();
    let devices = scenario
        .get("devices")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for d in devices {
        if d.get("bus").and_then(Value::as_str) == Some("bulk") {
            continue;
        }
        let info = HidInfo {
            path: d.get("path").and_then(Value::as_str).unwrap_or("").to_string(),
            vid: d.get("vid").and_then(Value::as_u64).unwrap_or(0) as u16,
            pid: d.get("pid").and_then(Value::as_u64).unwrap_or(0) as u16,
            interface_number: d.get("interface_number").and_then(Value::as_i64).unwrap_or(-1)
                as i32,
            usage_page: d.get("usage_page").and_then(Value::as_u64).unwrap_or(0) as u16,
            usage: d.get("usage").and_then(Value::as_u64).unwrap_or(0) as u16,
            product: d.get("product").and_then(Value::as_str).unwrap_or("").to_string(),
            serial: d.get("serial").and_then(Value::as_str).unwrap_or("").to_string(),
        };
        let open_err = d.get("open_err").and_then(io_err_from_json);
        out.push(HidSpec { info, open_err });
    }
    out
}

struct ReplayState {
    hid_devs: Vec<HidSpec>,
    bulk_devs: Vec<Value>,
    gate: WriteGate,
    clock: FakeClock,
    expected_hid: OpQueues,
    expected_bulk: OpQueues,
    actual_hid: Mutex<Vec<Value>>,
    actual_bulk: Mutex<Vec<Value>>,
}

impl ReplayState {
    fn record_hid(&self, v: Value) {
        self.actual_hid
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(v);
    }
    fn record_bulk(&self, v: Value) {
        self.actual_bulk
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(v);
    }
}

#[derive(Clone)]
struct ReplayHidBus {
    state: Arc<ReplayState>,
}

impl ReplayHidBus {
    fn new(
        scenario: &Value,
        expected_ops: &Value,
        bulk_expected: &Value,
        gate: WriteGate,
        clock: FakeClock,
    ) -> ReplayHidBus {
        let bulk_devs = scenario
            .get("devices")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|d| d.get("bus").and_then(Value::as_str) == Some("bulk"))
            .collect();
        ReplayHidBus {
            state: Arc::new(ReplayState {
                hid_devs: parse_hid_specs(scenario),
                bulk_devs,
                gate,
                clock,
                expected_hid: Mutex::new(build_op_queues(expected_ops)),
                expected_bulk: Mutex::new(build_op_queues(bulk_expected)),
                actual_hid: Mutex::new(Vec::new()),
                actual_bulk: Mutex::new(Vec::new()),
            }),
        }
    }

    fn hid_ops(&self) -> Value {
        Value::Array(
            self.state
                .actual_hid
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
        )
    }

    fn bulk_ops(&self) -> Value {
        Value::Array(
            self.state
                .actual_bulk
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
        )
    }
}

impl HidBus for ReplayHidBus {
    fn enumerate(&self, vid: u16, pid: u16) -> IoResult<Vec<HidInfo>> {
        Ok(self
            .state
            .hid_devs
            .iter()
            .filter(|d| {
                (vid == 0 || d.info.vid == vid) && (pid == 0 || d.info.pid == pid)
            })
            .map(|d| d.info.clone())
            .collect())
    }

    fn open(&self, path: &str, kind: DeviceKind) -> IoResult<Box<dyn HidDev>> {
        let target = format!("hid:{path}");
        let spec = self
            .state
            .hid_devs
            .iter()
            .find(|d| d.info.path == path)
            .cloned();
        let exp = pop_expected(&self.state.expected_hid, &target, "open");
        let exp_err = exp
            .as_ref()
            .and_then(|v| v.get("result"))
            .and_then(io_err_from_json);
        let failure = match (exp_err, &spec) {
            (Some(e), _) => Some(e),
            (None, Some(s)) if s.open_err.is_some() => s.open_err.clone(),
            (None, None) => Some(IoError::NotFound(format!(
                "không thấy thiết bị HID {path}"
            ))),
            _ => None,
        };
        if let Some(e) = failure {
            self.state.record_hid(json!({
                "op": "open", "target": target, "kind": kind.key(),
                "result": io_err_json(&e)
            }));
            return Err(e);
        }
        let Some(spec) = spec else {
            return Err(IoError::NotFound(format!("không thấy thiết bị HID {path}")));
        };
        self.state.record_hid(json!({
            "op": "open", "target": target, "kind": kind.key(), "result": {"ok": true}
        }));
        Ok(Box::new(ReplayHidDev {
            state: Arc::clone(&self.state),
            spec,
            target,
            kind,
        }))
    }
}

struct ReplayHidDev {
    state: Arc<ReplayState>,
    spec: HidSpec,
    target: String,
    kind: DeviceKind,
}

impl Drop for ReplayHidDev {
    fn drop(&mut self) {
        let _ = pop_expected(&self.state.expected_hid, &self.target, "close");
        self.state.record_hid(json!({"op": "close", "target": self.target}));
    }
}

impl HidDev for ReplayHidDev {
    fn write(&mut self, data: &[u8]) -> IoResult<usize> {
        if let Err(e) = self.state.gate.check(self.kind) {
            self.state.record_hid(json!({
                "op": "write", "target": self.target, "ep": Value::Null,
                "data": bytes_json(data), "timeout": 0, "result": io_err_json(&e)
            }));
            return Err(e);
        }
        let exp = pop_expected(&self.state.expected_hid, &self.target, "write");
        let result = exp.as_ref().and_then(|v| v.get("result"));
        if let Some(e) = result.and_then(io_err_from_json) {
            self.state.record_hid(json!({
                "op": "write", "target": self.target, "ep": Value::Null,
                "data": bytes_json(data), "timeout": 0, "result": io_err_json(&e)
            }));
            return Err(e);
        }
        let n = result
            .and_then(|r| r.get("ok"))
            .and_then(Value::as_u64)
            .map(|v| v as usize)
            .unwrap_or(data.len());
        self.state.record_hid(json!({
            "op": "write", "target": self.target, "ep": Value::Null,
            "data": bytes_json(data), "timeout": 0, "result": {"ok": n}
        }));
        Ok(n)
    }

    fn read(&mut self, max_len: usize, timeout_ms: u32) -> IoResult<Vec<u8>> {
        let exp = pop_expected(&self.state.expected_hid, &self.target, "read");
        let result = exp.as_ref().and_then(|v| v.get("result"));
        if let Some(e) = result.and_then(io_err_from_json) {
            self.state.record_hid(json!({
                "op": "read", "target": self.target, "ep": Value::Null,
                "max": max_len, "timeout": timeout_ms, "result": io_err_json(&e)
            }));
            return Err(e);
        }
        let mut bytes = result
            .and_then(|r| r.get("ok"))
            .and_then(bytes_from_json)
            .unwrap_or_default();
        if bytes.len() > max_len {
            bytes.truncate(max_len);
        }
        self.state.record_hid(json!({
            "op": "read", "target": self.target, "ep": Value::Null,
            "max": max_len, "timeout": timeout_ms, "result": {"ok": bytes_json(&bytes)}
        }));
        if bytes.is_empty() {
            let clock = &self.state.clock;
            clock.sleep(timeout_ms as f64 / 1000.0);
        }
        Ok(bytes)
    }

    fn get_feature(&mut self, report_id: u8, len: usize) -> IoResult<Vec<u8>> {
        let exp = pop_expected(&self.state.expected_hid, &self.target, "get_feature");
        let result = exp.as_ref().and_then(|v| v.get("result"));
        if let Some(e) = result.and_then(io_err_from_json) {
            self.state.record_hid(json!({
                "op": "get_feature", "target": self.target, "report": report_id,
                "len": len, "result": io_err_json(&e)
            }));
            return Err(e);
        }
        let mut bytes = result
            .and_then(|r| r.get("ok"))
            .and_then(bytes_from_json)
            .unwrap_or_else(|| vec![0; len]);
        if bytes.len() > len {
            bytes.truncate(len);
        }
        self.state.record_hid(json!({
            "op": "get_feature", "target": self.target, "report": report_id,
            "len": len, "result": {"ok": bytes_json(&bytes)}
        }));
        let _ = &self.spec;
        Ok(bytes)
    }

    fn send_feature(&mut self, data: &[u8]) -> IoResult<usize> {
        if let Err(e) = self.state.gate.check(self.kind) {
            self.state.record_hid(json!({
                "op": "send_feature", "target": self.target,
                "data": bytes_json(data), "result": io_err_json(&e)
            }));
            return Err(e);
        }
        let exp = pop_expected(&self.state.expected_hid, &self.target, "send_feature");
        let result = exp.as_ref().and_then(|v| v.get("result"));
        if let Some(e) = result.and_then(io_err_from_json) {
            self.state.record_hid(json!({
                "op": "send_feature", "target": self.target,
                "data": bytes_json(data), "result": io_err_json(&e)
            }));
            return Err(e);
        }
        let n = result
            .and_then(|r| r.get("ok"))
            .and_then(Value::as_u64)
            .map(|v| v as usize)
            .unwrap_or(data.len());
        self.state.record_hid(json!({
            "op": "send_feature", "target": self.target,
            "data": bytes_json(data), "result": {"ok": n}
        }));
        Ok(n)
    }
}

fn bulk_target(vid: u16, pid: u16, interface: u8) -> String {
    format!("bulk:{:04x}:{:04x}:{}", vid, pid, interface)
}

#[derive(Clone)]
struct ReplayBulkBus {
    state: Arc<ReplayState>,
}

impl ReplayBulkBus {
    fn from_hid(bus: &ReplayHidBus) -> ReplayBulkBus {
        ReplayBulkBus {
            state: Arc::clone(&bus.state),
        }
    }
}

impl BulkBus for ReplayBulkBus {
    fn open(
        &self,
        vid: u16,
        pid: u16,
        interface: u8,
        kind: DeviceKind,
    ) -> IoResult<Box<dyn BulkDev>> {
        let target = bulk_target(vid, pid, interface);
        let exp = pop_expected(&self.state.expected_bulk, &target, "open");
        let spec = self.state.bulk_devs.iter().find(|d| {
            d.get("vid").and_then(Value::as_u64).unwrap_or(0) as u16 == vid
                && d.get("pid").and_then(Value::as_u64).unwrap_or(0) as u16 == pid
        });
        let exp_err = exp
            .as_ref()
            .and_then(|v| v.get("result"))
            .and_then(io_err_from_json);
        let failure = match (exp_err, spec) {
            (Some(e), _) => Some(e),
            (None, Some(d)) => d
                .get("open_err")
                .and_then(io_err_from_json)
                .filter(|_| d.get("open_err").is_some()),
            (None, None) => Some(IoError::NotFound(format!(
                "không thấy thiết bị USB {:04x}:{:04x} (interface {})",
                vid, pid, interface
            ))),
        };
        if let Some(e) = failure {
            self.state.record_bulk(json!({
                "op": "open", "target": target, "kind": kind.key(),
                "result": io_err_json(&e)
            }));
            return Err(e);
        }
        self.state.record_bulk(json!({
            "op": "open", "target": target, "kind": kind.key(), "result": {"ok": true}
        }));
        Ok(Box::new(ReplayBulkDev {
            state: Arc::clone(&self.state),
            target,
            kind,
        }))
    }
}

struct ReplayBulkDev {
    state: Arc<ReplayState>,
    target: String,
    kind: DeviceKind,
}

impl Drop for ReplayBulkDev {
    fn drop(&mut self) {
        let _ = pop_expected(&self.state.expected_bulk, &self.target, "close");
        self.state.record_bulk(json!({"op": "close", "target": self.target}));
    }
}

impl BulkDev for ReplayBulkDev {
    fn endpoints(&self) -> (Option<u8>, Option<u8>) {
        (Some(0x02), Some(0x81))
    }

    fn write(&mut self, ep: u8, data: &[u8], timeout_ms: u32) -> IoResult<usize> {
        if let Err(e) = self.state.gate.check(self.kind) {
            self.state.record_bulk(json!({
                "op": "write", "target": self.target, "ep": ep,
                "data": bytes_json(data), "timeout": timeout_ms,
                "result": io_err_json(&e)
            }));
            return Err(e);
        }
        let exp = pop_expected(&self.state.expected_bulk, &self.target, "write");
        let result = exp.as_ref().and_then(|v| v.get("result"));
        if let Some(e) = result.and_then(io_err_from_json) {
            self.state.record_bulk(json!({
                "op": "write", "target": self.target, "ep": ep,
                "data": bytes_json(data), "timeout": timeout_ms,
                "result": io_err_json(&e)
            }));
            return Err(e);
        }
        let n = result
            .and_then(|r| r.get("ok"))
            .and_then(Value::as_u64)
            .map(|v| v as usize)
            .unwrap_or(data.len());
        self.state.record_bulk(json!({
            "op": "write", "target": self.target, "ep": ep,
            "data": bytes_json(data), "timeout": timeout_ms,
            "result": {"ok": n}
        }));
        Ok(n)
    }

    fn read(&mut self, ep: u8, max_len: usize, timeout_ms: u32) -> IoResult<Vec<u8>> {
        let exp = pop_expected(&self.state.expected_bulk, &self.target, "read");
        let result = exp.as_ref().and_then(|v| v.get("result"));
        if let Some(e) = result.and_then(io_err_from_json) {
            self.state.record_bulk(json!({
                "op": "read", "target": self.target, "ep": ep,
                "max": max_len, "timeout": timeout_ms,
                "result": io_err_json(&e)
            }));
            return Err(e);
        }
        let bytes = result
            .and_then(|r| r.get("ok"))
            .and_then(bytes_from_json)
            .unwrap_or_default();
        self.state.record_bulk(json!({
            "op": "read", "target": self.target, "ep": ep,
            "max": max_len, "timeout": timeout_ms,
            "result": {"ok": bytes_json(&bytes)}
        }));
        Ok(bytes)
    }
}

fn hex_encode(data: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(data.len() * 2);
    for b in data {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0xF) as usize] as char);
    }
    s
}

fn set_mtime(path: &std::path::Path, secs: f64) {
    if let Ok(f) = fs::OpenOptions::new().write(true).open(path) {
        let t = UNIX_EPOCH + Duration::from_secs_f64(secs.max(0.0));
        let _ = f.set_modified(t);
    }
}

fn run_case(line: &Value) -> Vec<String> {
    let mut errs = Vec::new();
    let args = line.get("args").cloned().unwrap_or_else(|| json!({}));
    let dir = temp_dir();
    let cfg = args.get("cfg").cloned().unwrap_or_else(|| json!({}));
    let _ = fs::write(
        dir.join("config.json"),
        serde_json::to_string(&cfg).unwrap_or_else(|_| "{}".to_string()),
    );
    let thumbs = dir.join("thumbs");
    let _ = fs::create_dir_all(&thumbs);
    if let Some(arr) = args.get("thumbs").and_then(Value::as_array) {
        for v in arr {
            if let Some(n) = v.as_i64() {
                let _ = fs::write(thumbs.join(format!("slot_{n}.png")), format!("PNG-SLOT-{n}"));
            }
        }
    }
    let backups = dir.join("aqua_backup");
    let _ = fs::create_dir_all(&backups);
    if let Some(obj) = args.get("aqua_backups").and_then(Value::as_object) {
        for (name, info) in obj {
            let fname = match name.as_str() {
                "d5" => "d5next_original.bin",
                "leak" => "leakshield_original.bin",
                _ => continue,
            };
            let data = info
                .get("data")
                .and_then(Value::as_str)
                .and_then(hex_decode)
                .unwrap_or_default();
            let path = backups.join(fname);
            let _ = fs::write(&path, data);
            let mtime = info
                .get("mtime")
                .and_then(Value::as_f64)
                .unwrap_or_else(|| args.pointer("/clock/wall").and_then(Value::as_f64).unwrap_or(0.0));
            set_mtime(&path, mtime);
        }
    }
    let wall = args.pointer("/clock/wall").and_then(Value::as_f64).unwrap_or(0.0);
    let mono = args.pointer("/clock/mono").and_then(Value::as_f64).unwrap_or(0.0);
    let expected_ops = line.get("ops").cloned().unwrap_or_else(|| json!([]));
    let expected_bulk = line.get("bulk_ops").cloned().unwrap_or_else(|| json!([]));
    let gate = WriteGate::closed();
    for k in DeviceKind::ALL {
        gate.allow(k);
    }
    let clock = Arc::new(FakeClock::new(wall, mono));
    let hid_bus = Arc::new(ReplayHidBus::new(
        &args,
        &expected_ops,
        &expected_bulk,
        gate.clone(),
        (*clock).clone(),
    ));
    let bulk_bus = Arc::new(ReplayBulkBus::from_hid(&hid_bus));
    let set = DeviceSet::attached(hid_bus.clone(), bulk_bus, clock, gate, false)
        .with_manual_runners();
    let rounds = line
        .get("rounds")
        .and_then(Value::as_u64)
        .unwrap_or(0) as usize;
    let mut opts = ControllerOptions::new(repo_root(), &dir);
    opts.legacy_config = None;
    opts.log_file = None;
    opts.version = "1.2.3".to_string();
    let source = Arc::new(FakeSource { now: wall, mono });
    let ctrl = match Controller::with_devices(opts, source, set) {
        Ok(c) => c,
        Err(e) => {
            errs.push(format!("tao controller: {} {}", e.name, e.message));
            let _ = fs::remove_dir_all(&dir);
            return errs;
        }
    };
    ctrl.set_picker(Arc::new(NoPicker));
    let calls = args
        .get("calls")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let expected_outs = line.get("out").and_then(Value::as_array).cloned().unwrap_or_default();
    for (i, call) in calls.iter().enumerate() {
        let name = call.get("fn").and_then(Value::as_str).unwrap_or("");
        let cargs = call.get("args").and_then(Value::as_array).cloned().unwrap_or_default();
        let res = ctrl.call(name, &cargs);
        ctrl.step_runners(rounds);
        let exp = expected_outs.get(i).cloned().unwrap_or(Value::Null);
        if let Some(en) = exp.get("err").and_then(Value::as_str) {
            match res {
                Ok(v) => errs.push(format!("call[{i}] {name}: python err {en} nhung rust tra {}", short(&v))),
                Err(e) => {
                    if e.name != en {
                        errs.push(format!("call[{i}] {name}: ten loi {} != {en}", e.name));
                    }
                    if let Some(msg) = exp.get("msg").and_then(Value::as_str) {
                        if e.message != msg {
                            errs.push(format!(
                                "call[{i}] {name}: cau loi {:?} != {:?}", e.message, msg
                            ));
                        }
                    }
                }
            }
        } else {
            match res {
                Ok(v) => {
                    let expv = exp.get("out").cloned().unwrap_or(Value::Null);
                    let mut ce = Vec::new();
                    compare(&expv, &v, &format!("call[{i}].out"), &mut ce);
                    if !ce.is_empty() {
                        errs.push(format!("call[{i}] {name}: {}", ce.join("; ")));
                    }
                }
                Err(e) => errs.push(format!(
                    "call[{i}] {name}: rust loi {}: {}",
                    e.name, e.message
                )),
            }
        }
    }
    if let Some(exp_applied) = line.get("applied") {
        let actual = ctrl.applied_snapshot();
        let mut ce = Vec::new();
        compare(exp_applied, &actual, "applied", &mut ce);
        if !ce.is_empty() {
            errs.push(ce.join("; "));
        }
    }
    if let Some(exp_saved) = line.get("saved") {
        let actual = fs::read_to_string(dir.join("config.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .unwrap_or(Value::Null);
        let mut ce = Vec::new();
        compare(exp_saved, &actual, "saved", &mut ce);
        if !ce.is_empty() {
            errs.push(ce.join("; "));
        }
    }
    let actual_ops = hid_bus.hid_ops();
    let mut ce = Vec::new();
    compare(&expected_ops, &actual_ops, "ops", &mut ce);
    if !ce.is_empty() {
        errs.push(ce.join("; "));
    }
    let actual_bulk = hid_bus.bulk_ops();
    let mut ce = Vec::new();
    compare(&expected_bulk, &actual_bulk, "bulk_ops", &mut ce);
    if !ce.is_empty() {
        errs.push(ce.join("; "));
    }
    // Khong goi shutdown: cac ca khong bat runner nen khong co luong nen.
    drop(ctrl);
    let _ = fs::remove_dir_all(&dir);
    errs
}

#[test]
fn parity_dev_api_all_cases() {
    let path = std::env::var("ASTRYX_PARITY_DEV_API").unwrap_or_else(|_| {
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../parity/dev_api.jsonl").to_string()
    });
    let text = fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!("doc {path}: {e} (chay parity/record_dev_api.py --seed 1 --out parity/dev_api.jsonl)")
    });
    let mut cases = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(line).unwrap_or_else(|e| panic!("dong {}: {e}", i + 1));
        cases.push(v);
    }
    assert!(cases.len() >= 60, "it qua: {}", cases.len());
    let mut failed = Vec::new();
    for (i, c) in cases.iter().enumerate() {
        let name = c.get("name").and_then(Value::as_str).unwrap_or("?");
        let errs = run_case(c);
        if !errs.is_empty() {
            failed.push(format!("[{i}] {name}: {}", errs.join("; ")));
        }
    }
    assert!(
        failed.is_empty(),
        "{} / {} ca lech:\n{}",
        failed.len(),
        cases.len(),
        failed.join("\n")
    );
}
