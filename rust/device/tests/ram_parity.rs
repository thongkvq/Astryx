//! Parity LED RAM ENE voi `ene_dram.py`.
//!
//! Doc tung dong JSONL trong `parity/dev_ene.jsonl` (doi bang env
//! `ASTRYX_PARITY_DEV_ENE`), chay lai `EneDram` tren fake EneBus + FakeClock
//! va so:
//! - ket qua tung lenh (devices / state / loi),
//! - thu tu doc/ghi thanh ghi logic (ke ca lan loi),
//! - cac lan sleep.
//!
//! Cac dong co `rust_expect_reject` la ca Python ghi duoc 0x70..0x77 nhung
//! Rust/core chi cho 0x71/0x73: chi kiem tra Rust tu choi, khong gui lenh ghi
//! nao, va doc/sleep van khop Python.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use astryx_device::clock::FakeClock;
use astryx_device::ram_led::{EneBus, EneDevice, EneDram, RamLedError};
use serde_json::{json, Map, Value};

fn default_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("parity")
        .join("dev_ene.jsonl")
}

fn parity_path() -> PathBuf {
    match env::var("ASTRYX_PARITY_DEV_ENE") {
        Ok(p) if !p.trim().is_empty() => PathBuf::from(p),
        _ => default_path(),
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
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
                    .zip(y.iter())
                    .all(|((kx, vx), (ky, vy))| kx == ky && json_eq(vx, vy))
        }
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Null, Value::Null) => true,
        _ => false,
    }
}

// ------------------------------------------------------------------ fake bus --

#[derive(Debug, Clone)]
struct Fault {
    op: String,
    bus_port: i64,
    addr: i64,
    reg: u16,
    skip: u64,
    rc: i64,
    seen: u64,
    done: bool,
}

#[derive(Debug, Clone)]
struct ReadRec {
    order: usize,
    bus_port: i64,
    addr: i64,
    reg: u16,
    ok: bool,
}

#[derive(Debug, Clone)]
struct WriteRec {
    order: usize,
    bus_port: i64,
    addr: i64,
    reg: u16,
    val: u8,
    ok: bool,
}

struct BusData {
    port: i64,
    devs: BTreeMap<i64, BTreeMap<u16, u8>>,
}

struct FakeState {
    buses: Vec<BusData>,
    reads: Vec<ReadRec>,
    writes: Vec<WriteRec>,
    faults: Vec<Fault>,
}

impl FakeState {
    fn fault(&mut self, op: &str, port: i64, addr: i64, reg: u16) -> Option<i64> {
        for f in self.faults.iter_mut() {
            if f.op == op && f.bus_port == port && f.addr == addr && f.reg == reg {
                if f.seen < f.skip {
                    f.seen += 1;
                    continue;
                }
                if !f.done {
                    f.done = true;
                    return Some(f.rc);
                }
            }
        }
        None
    }

    fn log_read(&mut self, port: i64, addr: i64, reg: u16, ok: bool) {
        let order = self.reads.len();
        self.reads.push(ReadRec {
            order,
            bus_port: port,
            addr,
            reg,
            ok,
        });
    }

    fn log_write(&mut self, port: i64, addr: i64, reg: u16, val: u8, ok: bool) {
        let order = self.writes.len();
        self.writes.push(WriteRec {
            order,
            bus_port: port,
            addr,
            reg,
            val,
            ok,
        });
    }

    fn has_device(&self, port: i64, addr: i64) -> bool {
        self.buses
            .iter()
            .find(|b| b.port == port)
            .map(|b| b.devs.contains_key(&addr))
            .unwrap_or(false)
    }

    fn read_one(&mut self, port: i64, addr: i64, reg: u16) -> Result<u8, i64> {
        if let Some(rc) = self.fault("read", port, addr, reg) {
            self.log_read(port, addr, reg, false);
            return Err(rc);
        }
        self.log_read(port, addr, reg, true);
        let val = self
            .buses
            .iter()
            .find(|b| b.port == port)
            .and_then(|b| b.devs.get(&addr))
            .and_then(|regs| regs.get(&reg).copied())
            .unwrap_or(0);
        Ok(val)
    }

    fn write_one(&mut self, port: i64, addr: i64, reg: u16, val: u8) -> Result<(), i64> {
        if let Some(rc) = self.fault("write", port, addr, reg) {
            self.log_write(port, addr, reg, val, false);
            return Err(rc);
        }
        self.log_write(port, addr, reg, val, true);
        if let Some(bus) = self.buses.iter_mut().find(|b| b.port == port) {
            if let Some(regs) = bus.devs.get_mut(&addr) {
                regs.insert(reg, val);
            }
        }
        Ok(())
    }
}

fn decode_name(raw: &[u8]) -> String {
    let mut bytes = raw;
    if let Some(pos) = bytes.iter().position(|&b| b == 0) {
        bytes = &bytes[..pos];
    }
    if let Some(pos) = bytes.iter().position(|&b| b == 0xFF) {
        bytes = &bytes[..pos];
    }
    let mut s = String::new();
    for &b in bytes {
        if b < 0x80 {
            s.push(b as char);
        } else {
            s.push('\u{FFFD}');
        }
    }
    s.trim().to_string()
}

fn detect_devices(state: &mut FakeState) -> Vec<EneDevice> {
    let ports: Vec<i64> = state.buses.iter().map(|b| b.port).collect();
    let mut out: Vec<EneDevice> = Vec::new();
    for port in ports {
        for addr in 0x70i64..=0x77i64 {
            if !state.has_device(port, addr) {
                continue;
            }
            let mut raw: Vec<u8> = Vec::with_capacity(16);
            let mut failed = false;
            for i in 0..16u16 {
                match state.read_one(port, addr, 0x1000 + i) {
                    Ok(v) => raw.push(v),
                    Err(_) => {
                        failed = true;
                        break;
                    }
                }
            }
            if failed {
                continue;
            }
            let name = decode_name(&raw);
            if !(name.starts_with("AUDA") || name.starts_with("AUMA")) {
                continue;
            }
            let leds = match state.read_one(port, addr, 0x1C02) {
                Ok(v) => v as i64,
                Err(_) => continue,
            };
            out.push(EneDevice {
                bus_port: port,
                addr,
                name,
                leds: leds.clamp(1, 16),
            });
        }
    }
    out
}

struct FakeEneBus {
    state: Arc<Mutex<FakeState>>,
}

impl EneBus for FakeEneBus {
    fn detect(&self) -> Result<Vec<EneDevice>, RamLedError> {
        let mut s = lock(&self.state);
        Ok(detect_devices(&mut s))
    }

    fn read_regs(&self, dev: &EneDevice, regs: &[u16]) -> Result<Vec<u8>, RamLedError> {
        let mut s = lock(&self.state);
        let mut out = Vec::with_capacity(regs.len());
        for &reg in regs {
            match s.read_one(dev.bus_port, dev.addr, reg) {
                Ok(v) => out.push(v),
                Err(rc) => {
                    return Err(RamLedError::Message(format!(
                        "Đọc thanh ghi 0x{:04X} của 0x{:02X} lỗi ({}).",
                        reg, dev.addr, rc
                    )))
                }
            }
        }
        Ok(out)
    }

    fn write_regs(&self, dev: &EneDevice, writes: &[(u16, u8)]) -> Result<(), RamLedError> {
        let mut s = lock(&self.state);
        for &(reg, val) in writes {
            if let Err(rc) = s.write_one(dev.bus_port, dev.addr, reg, val) {
                return Err(RamLedError::Message(format!(
                    "Ghi thanh ghi 0x{:04X} tới 0x{:02X} lỗi ({}).",
                    reg, dev.addr, rc
                )));
            }
        }
        Ok(())
    }
}

// -------------------------------------------------------------- build state --

fn field_i64(d: &Value, key: &str, default: i64) -> i64 {
    d.get(key).and_then(Value::as_i64).unwrap_or(default)
}

fn build_state(sc: &Value) -> FakeState {
    let mut by_port: BTreeMap<i64, BTreeMap<i64, BTreeMap<u16, u8>>> = BTreeMap::new();
    if let Some(arr) = sc.get("devices").and_then(Value::as_array) {
        for d in arr {
            let port = field_i64(d, "bus_port", 0);
            let addr = field_i64(d, "addr", -1);
            let name = d.get("name").and_then(Value::as_str).unwrap_or("");
            let mut regs: BTreeMap<u16, u8> = BTreeMap::new();
            let mut bytes: Vec<u8> = Vec::new();
            for ch in name.chars() {
                if ch.is_ascii() {
                    bytes.push(ch as u8);
                } else {
                    bytes.push(b'?');
                }
            }
            for i in 0..16usize {
                let b = bytes.get(i).copied().unwrap_or(0);
                regs.insert(0x1000 + i as u16, b);
            }
            regs.insert(0x1C02, (field_i64(d, "leds", 8) & 0xFF) as u8);
            regs.insert(0x8021, (field_i64(d, "mode", 5) & 0xFF) as u8);
            regs.insert(0x8022, (field_i64(d, "speed", 2) & 0xFF) as u8);
            regs.insert(0x8020, (field_i64(d, "direct", 0) & 0xFF) as u8);
            regs.insert(0x8023, (field_i64(d, "direction", 0) & 0xFF) as u8);
            regs.insert(0x80A0, 1);
            if let Some(cols) = d.get("colors").and_then(Value::as_array) {
                for (i, v) in cols.iter().enumerate() {
                    let x = (v.as_i64().unwrap_or(0) & 0xFF) as u8;
                    if let Some(reg) = 0x8160usize.checked_add(i) {
                        if let Ok(reg) = u16::try_from(reg) {
                            regs.insert(reg, x);
                        }
                    }
                }
            }
            if let Some(cols) = d.get("direct_colors").and_then(Value::as_array) {
                for (i, v) in cols.iter().enumerate() {
                    let x = (v.as_i64().unwrap_or(0) & 0xFF) as u8;
                    if let Some(reg) = 0x8100usize.checked_add(i) {
                        if let Ok(reg) = u16::try_from(reg) {
                            regs.insert(reg, x);
                        }
                    }
                }
            }
            by_port.entry(port).or_default().insert(addr, regs);
        }
    }
    let buses: Vec<BusData> = by_port
        .into_iter()
        .map(|(port, devs)| BusData { port, devs })
        .collect();

    let mut faults: Vec<Fault> = Vec::new();
    if let Some(arr) = sc.get("faults").and_then(Value::as_array) {
        for f in arr {
            let op = f
                .get("op")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            faults.push(Fault {
                op,
                bus_port: field_i64(f, "bus_port", 0),
                addr: field_i64(f, "addr", -1),
                reg: field_i64(f, "reg", -1) as u16,
                skip: f.get("skip").and_then(Value::as_u64).unwrap_or(0),
                rc: field_i64(f, "rc", -5),
                seen: 0,
                done: false,
            });
        }
    }
    FakeState {
        buses,
        reads: Vec::new(),
        writes: Vec::new(),
        faults,
    }
}

fn parse_seconds(v: &Value) -> f64 {
    if let Some(n) = v.as_f64() {
        return n;
    }
    if let Some(m) = v.as_object() {
        if m.len() == 1 {
            if let Some(Value::String(s)) = m.get("$f") {
                return match s.as_str() {
                    "nan" => f64::NAN,
                    "inf" => f64::INFINITY,
                    "-inf" => f64::NEG_INFINITY,
                    "-0.0" => -0.0,
                    other => other.parse::<f64>().unwrap_or(0.0),
                };
            }
        }
    }
    0.0
}

fn devices_json(devs: &[EneDevice]) -> Value {
    Value::Array(
        devs.iter()
            .map(|d| {
                json!({
                    "bus_port": d.bus_port,
                    "addr": d.addr,
                    "name": d.name,
                    "leds": d.leds,
                })
            })
            .collect(),
    )
}

fn error_json(e: &RamLedError) -> Value {
    let mut m = Map::new();
    m.insert("ok".to_string(), Value::Bool(false));
    m.insert("kind".to_string(), Value::String(e.kind().to_string()));
    m.insert("msg".to_string(), Value::String(e.message()));
    Value::Object(m)
}

fn ok_only() -> Value {
    let mut m = Map::new();
    m.insert("ok".to_string(), Value::Bool(true));
    Value::Object(m)
}

fn ok_with_devices(devs: &[EneDevice]) -> Value {
    let mut m = Map::new();
    m.insert("ok".to_string(), Value::Bool(true));
    m.insert("devices".to_string(), devices_json(devs));
    Value::Object(m)
}

fn ok_with_state(state: &Value) -> Value {
    let mut m = Map::new();
    m.insert("ok".to_string(), Value::Bool(true));
    m.insert("state".to_string(), state.clone());
    Value::Object(m)
}

enum OpOut {
    Nothing,
    Devices(Vec<EneDevice>),
    State(Value),
}

fn run_op(driver: &EneDram, fn_name: &str, sc: &Value) -> Result<OpOut, RamLedError> {
    match fn_name {
        "ene.detect" => driver.detect().map(OpOut::Devices),
        "ene.apply" => {
            let effect = sc.get("effect").and_then(Value::as_str).unwrap_or("");
            let colors = sc.get("colors").cloned().unwrap_or(Value::Null);
            let speed = field_i64(sc, "speed", 2);
            let brightness = field_i64(sc, "brightness", 100);
            driver.apply(effect, &colors, speed, brightness).map(|_| OpOut::Nothing)
        }
        "ene.off" => driver.off().map(|_| OpOut::Nothing),
        "ene.read_state" => driver.read_state().map(OpOut::State),
        "ene.restore" => {
            let states = sc.get("states").cloned().unwrap_or(Value::Null);
            driver.restore(&states).map(|_| OpOut::Nothing)
        }
        "ene.test_pattern" => {
            let seconds = sc.get("seconds").map(parse_seconds).unwrap_or(3.0);
            driver.test_pattern(seconds).map(OpOut::State)
        }
        other => Err(RamLedError::Message(format!("parity: fn la: {}", other))),
    }
}

fn result_json(res: Result<OpOut, RamLedError>) -> Value {
    match res {
        Ok(OpOut::Nothing) => ok_only(),
        Ok(OpOut::Devices(devs)) => ok_with_devices(&devs),
        Ok(OpOut::State(st)) => ok_with_state(&st),
        Err(e) => error_json(&e),
    }
}

fn actual_records(state: &FakeState) -> (Value, Value) {
    let reads: Vec<Value> = state
        .reads
        .iter()
        .map(|r| {
            json!({
                "order": r.order,
                "bus_port": r.bus_port,
                "addr": r.addr,
                "reg": r.reg,
                "ok": r.ok,
            })
        })
        .collect();
    let writes: Vec<Value> = state
        .writes
        .iter()
        .map(|w| {
            json!({
                "order": w.order,
                "bus_port": w.bus_port,
                "addr": w.addr,
                "reg": w.reg,
                "val": w.val,
                "ok": w.ok,
            })
        })
        .collect();
    (Value::Array(reads), Value::Array(writes))
}

fn sleeps_json(clock: &FakeClock) -> Value {
    Value::Array(clock.sleeps().into_iter().map(Value::from).collect())
}

fn fail(idx: usize, fn_name: &str, name: &str, what: &str, expected: &Value, actual: &Value) -> ! {
    panic!(
        "parity dong {} ({} / {}): {} khac.\n  mong doi: {}\n  thuc te : {}",
        idx, fn_name, name, what, expected, actual
    );
}

#[test]
fn parity_dev_ene_theo_file() {
    let path = parity_path();
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("khong doc duoc {}: {}", path.display(), e));
    let mut n = 0usize;
    for (idx, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let record: Value = serde_json::from_str(line)
            .unwrap_or_else(|e| panic!("dong {} khong phai JSON: {}", idx, e));
        let fn_name = record
            .get("fn")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let sc = record
            .get("args")
            .and_then(Value::as_array)
            .and_then(|a| a.get(0))
            .cloned()
            .unwrap_or(Value::Null);
        let name = sc.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        let out = record.get("out").cloned().unwrap_or(Value::Null);
        let expect_reject = sc
            .get("rust_expect_reject")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let state = Arc::new(Mutex::new(build_state(&sc)));
        let bus = FakeEneBus {
            state: Arc::clone(&state),
        };
        let clock = Arc::new(FakeClock::at(0.0));
        let driver = EneDram::new(
            Arc::new(bus),
            Arc::clone(&clock) as Arc<dyn astryx_device::io::Clock>,
            Box::new(|_| {}),
        );

        if fn_name == "ene.forbidden_aa" {
            // Python goi thang _write_reg(0x80A0, 0xAA) va bi chan. Rust
            // khong co duong ghi tho; chay apply binh thuong (0x80A0=1) va
            // kiem tra: (1) Python chan truoc bus, (2) moi lenh Rust sinh ra
            // deu khong phai (0x80A0, 0xAA).
            assert!(
                driver.detect().is_ok(),
                "parity dong {} ({} / {}): detect loi",
                idx,
                fn_name,
                name
            );
            let effect = sc.get("effect").and_then(Value::as_str).unwrap_or("static");
            let colors = sc.get("colors").cloned().unwrap_or(Value::Null);
            let speed = field_i64(&sc, "speed", 2);
            let brightness = field_i64(&sc, "brightness", 100);
            assert!(
                driver.apply(effect, &colors, speed, brightness).is_ok(),
                "parity dong {} ({} / {}): apply an toan phai thanh cong",
                idx,
                fn_name,
                name
            );
            let (actual_reads, actual_writes) = {
                let s = lock(&state);
                actual_records(&s)
            };
            let expected_reads = out.get("reads").cloned().unwrap_or(Value::Null);
            let expected_result = out.get("result").cloned().unwrap_or(Value::Null);
            assert_eq!(
                expected_result.get("ok").and_then(Value::as_bool),
                Some(false),
                "parity dong {}: Python phai chan 0xAA tai 0x80A0",
                idx
            );
            let py_msg = expected_result
                .get("msg")
                .and_then(Value::as_str)
                .unwrap_or("");
            assert!(
                py_msg.contains("0x80A0") && py_msg.contains("0xAA"),
                "parity dong {}: thong bao Python la: {}",
                idx,
                py_msg
            );
            assert_eq!(
                out.get("writes").cloned().unwrap_or(Value::Null),
                Value::Array(Vec::new()),
                "parity dong {}: Python khong duoc gui 0xAA ra bus",
                idx
            );
            if !json_eq(&expected_reads, &actual_reads) {
                fail(idx, &fn_name, &name, "reads (forbidden_aa)", &expected_reads, &actual_reads);
            }
            let mut saw_apply = false;
            if let Some(arr) = actual_writes.as_array() {
                for w in arr {
                    let reg = w.get("reg").and_then(Value::as_u64).unwrap_or(0);
                    let val = w.get("val").and_then(Value::as_u64).unwrap_or(0);
                    assert!(
                        !(reg == 0x80A0 && val == 0xAA),
                        "parity dong {}: Rust sinh lenh cam 0x80A0=0xAA",
                        idx
                    );
                    if reg == 0x80A0 && val == 1 {
                        saw_apply = true;
                    }
                }
            }
            assert!(saw_apply, "parity dong {}: apply phai ghi 0x80A0=1", idx);
            n += 1;
            continue;
        }

        let res = run_op(&driver, &fn_name, &sc);
        let (actual_reads, actual_writes) = {
            let s = lock(&state);
            actual_records(&s)
        };
        let actual_sleeps = sleeps_json(&clock);
        let expected_reads = out.get("reads").cloned().unwrap_or(Value::Null);
        let expected_writes = out.get("writes").cloned().unwrap_or(Value::Null);
        let expected_sleeps = out.get("sleeps").cloned().unwrap_or(Value::Null);

        if expect_reject {
            let err = match res {
                Ok(_) => panic!(
                    "parity dong {} ({} / {}): Rust phai tu choi dia chi ngoai 0x71/0x73",
                    idx, fn_name, name
                ),
                Err(e) => e,
            };
            assert_eq!(err.kind(), "EneError", "dong {}: kind", idx);
            let empty: Vec<Value> = Vec::new();
            assert_eq!(
                actual_writes,
                Value::Array(empty),
                "parity dong {} ({} / {}): Rust khong duoc ghi lenh nao",
                idx,
                fn_name,
                name
            );
            if !json_eq(&expected_reads, &actual_reads) {
                fail(
                    idx,
                    &fn_name,
                    &name,
                    "reads (ca divergence)",
                    &expected_reads,
                    &actual_reads,
                );
            }
            if fn_name == "ene.test_pattern" {
                // Python apply/restore duoc 0x70..0x77 nen co sleep; Rust tu
                // choi apply truoc khi ghi va khong sleep.
                assert_eq!(
                    actual_sleeps,
                    Value::Array(Vec::new()),
                    "parity dong {} ({} / {}): divergence test_pattern khong duoc sleep",
                    idx,
                    fn_name,
                    name
                );
            } else if !json_eq(&expected_sleeps, &actual_sleeps) {
                fail(
                    idx,
                    &fn_name,
                    &name,
                    "sleeps (ca divergence)",
                    &expected_sleeps,
                    &actual_sleeps,
                );
            }
            let mut addr_txt = Vec::new();
            if let Some(devs) = sc.get("devices").and_then(Value::as_array) {
                for d in devs {
                    if let Some(a) = d.get("addr").and_then(Value::as_i64) {
                        addr_txt.push(format!("0x{:02X}", a));
                    }
                }
            }
            let msg = err.message();
            assert!(
                addr_txt.iter().any(|a| msg.contains(a)),
                "parity dong {} ({} / {}): thong bao tu choi phai neu dia chi ({:?}), thuc te: {}",
                idx,
                fn_name,
                name,
                addr_txt,
                msg
            );
            n += 1;
            continue;
        }

        let expected_result_v = out.get("result").cloned().unwrap_or(Value::Null);
        let actual_result_v = result_json(res);
        if !json_eq(&expected_result_v, &actual_result_v) {
            fail(
                idx,
                &fn_name,
                &name,
                "result",
                &expected_result_v,
                &actual_result_v,
            );
        }
        if !json_eq(&expected_reads, &actual_reads) {
            fail(
                idx,
                &fn_name,
                &name,
                "reads",
                &expected_reads,
                &actual_reads,
            );
        }
        if !json_eq(&expected_writes, &actual_writes) {
            fail(
                idx,
                &fn_name,
                &name,
                "writes",
                &expected_writes,
                &actual_writes,
            );
        }
        if !json_eq(&expected_sleeps, &actual_sleeps) {
            fail(
                idx,
                &fn_name,
                &name,
                "sleeps",
                &expected_sleeps,
                &actual_sleeps,
            );
        }
        n += 1;
    }
    assert!(n >= 80, "file parity chi co {} dong", n);
}
