//! Parity task 54: replay `parity/dev_api2.jsonl` (LED main/RAM/quat).

use astryx::api::Backend;
use astryx::backend::devices::DeviceSet;
use astryx::backend::files::NoPicker;
use astryx::backend::sensor_merge::SensorConfig;
use astryx::backend::source::LiveSource;
use astryx::backend::{Controller, ControllerOptions};
use astryx_device::clock::FakeClock;
use astryx_device::fake::{
    FakeBulkBus, FakeErr, FakeHidBus, FakeHidDevice, FakeOp, FakeReply, FakeScript, FakeTarget,
};
use astryx_device::fan::{FanChannel, FanError, FanHardware};
use astryx_device::io::{DeviceKind, HidInfo, IoError, WriteGate};
use astryx_device::ram_led::{EneBus, EneDevice, RamLedError};
use serde_json::{json, Map, Value};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn temp_dir() -> PathBuf {
    let base = repo_root().join("rust").join("target").join("parity-led-fan");
    let _ = fs::create_dir_all(&base);
    let p = base.join(format!(
        "{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&p);
    let _ = fs::create_dir_all(&p);
    p
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn hex(data: &[u8]) -> String {
    const H: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(data.len() * 2);
    for b in data {
        s.push(H[(b >> 4) as usize] as char);
        s.push(H[(b & 15) as usize] as char);
    }
    s
}

fn fw_reply(fw: &str) -> Vec<u8> {
    let mut b = vec![0xEC, 0x02];
    b.extend_from_slice(fw.as_bytes());
    b.resize(65, 0);
    b
}

fn table_reply(n_argb: u8, mb_leds: u8) -> Vec<u8> {
    let mut t = vec![0u8; 60];
    t[0x02] = n_argb;
    t[0x1B] = mb_leds;
    let mut b = vec![0xEC, 0x30, 0x00, 0x00];
    b.extend_from_slice(&t);
    b
}

fn build_aura_bus(scen: &Value, gate: &WriteGate) -> Arc<FakeHidBus> {
    let spec = scen.get("aura").cloned().unwrap_or_else(|| json!({}));
    let present = spec.get("present").and_then(Value::as_bool).unwrap_or(true);
    let mut devs = Vec::new();
    if present {
        let fw = spec
            .get("fw")
            .and_then(Value::as_str)
            .unwrap_or("AULA3-AR36-0106");
        let n_argb = spec.get("n_argb").and_then(Value::as_u64).unwrap_or(5) as u8;
        let mb_leds = spec.get("mb_leds").and_then(Value::as_u64).unwrap_or(1) as u8;
        let mut script = FakeScript::new();
        script.on_write(&[0xEC, 0x82], FakeReply::ok(fw_reply(fw)));
        script.on_write(&[0xEC, 0xB0], FakeReply::ok(table_reply(n_argb, mb_leds)));
        let info = HidInfo {
            path: "fake-aura".to_string(),
            vid: 0x0B05,
            pid: 0x1BED,
            interface_number: 0,
            usage_page: 0xFF72,
            usage: 0x00A1,
            product: "AURA LED Controller".to_string(),
            serial: "FAKE".to_string(),
        };
        let mut dev = FakeHidDevice::new(info).with_script(script);
        if let Some(err) = spec.get("open_error").and_then(Value::as_str) {
            dev.open_error = Some(match err {
                "busy" => FakeErr::Busy("không mở được HID".to_string()),
                other => FakeErr::Other(other.to_string()),
            });
        }
        devs.push(dev);
    }
    Arc::new(FakeHidBus::with_devices(gate.clone(), devs))
}

fn io_err_kind(e: &IoError) -> &'static str {
    match e {
        IoError::Timeout => "timeout",
        IoError::NotFound(_) => "not_found",
        IoError::Busy(_) => "busy",
        IoError::Gone(_) => "gone",
        IoError::WriteLocked(_) => "locked",
        IoError::Other(_) => "other",
    }
}

fn io_err_msg(e: &IoError) -> String {
    match e {
        IoError::Timeout => "Hết thời gian chờ thiết bị".to_string(),
        other => other.to_string(),
    }
}

fn aura_ops(bus: &FakeHidBus) -> Value {
    let mut out = Vec::new();
    for op in bus.ops() {
        let v = match op {
            FakeOp::Open { target, result, .. } => {
                let path = match target {
                    FakeTarget::Hid(p) => p,
                    _ => String::new(),
                };
                let res = match result {
                    Ok(()) => json!({"ok": true}),
                    Err(e) => json!({"err": io_err_kind(&e), "msg": io_err_msg(&e)}),
                };
                json!({"op": "open", "path": path, "result": res})
            }
            FakeOp::Close { target } => {
                let path = match target {
                    FakeTarget::Hid(p) => p,
                    _ => String::new(),
                };
                json!({"op": "close", "path": path})
            }
            FakeOp::Write { data, result, .. } => {
                let res = match result {
                    Ok(n) => json!({"ok": n}),
                    Err(e) => json!({"err": io_err_kind(&e), "msg": io_err_msg(&e)}),
                };
                json!({"op": "write", "data": {"$b": hex(&data)}, "result": res})
            }
            FakeOp::Read {
                max_len,
                timeout_ms,
                target,
                result,
                ..
            } => {
                let path = match target {
                    FakeTarget::Hid(p) => p,
                    _ => String::new(),
                };
                let _ = path;
                let bytes = match result {
                    Ok(b) => b,
                    Err(_) => Vec::new(),
                };
                json!({
                    "op": "read",
                    "size": max_len,
                    "timeout": timeout_ms,
                    "result": {"bytes": {"$b": hex(&bytes)}}
                })
            }
            _ => json!({"op": "other"}),
        };
        out.push(v);
    }
    Value::Array(out)
}

// ---------------------------------------------------------------- fakes -----

#[derive(Default)]
struct FanState {
    ops: Vec<Value>,
    open: bool,
}

struct FakeFan {
    state: Mutex<FanState>,
    channels: Vec<FanChannel>,
    open_error: Option<String>,
}

impl FakeFan {
    fn from_spec(spec: &Value) -> Arc<FakeFan> {
        let mut channels = Vec::new();
        for i in 0..3i64 {
            channels.push(FanChannel {
                id: i.to_string(),
                idx: i,
                hw_name: "SuperIO".to_string(),
                rpm: 800.0,
                pwm: 0.0,
                ctrl_mode: "software".to_string(),
                has_ctrl: true,
            });
        }
        Arc::new(FakeFan {
            state: Mutex::new(FanState::default()),
            channels,
            open_error: spec
                .get("open_error")
                .and_then(Value::as_str)
                .map(ToString::to_string),
        })
    }
    fn ops(&self) -> Vec<Value> {
        lock(&self.state).ops.clone()
    }
}

impl FanHardware for FakeFan {
    fn open(&self, reprobe: bool) -> Result<(String, usize), FanError> {
        let mut st = lock(&self.state);
        st.ops.push(json!({"op": "fan_open", "reprobe": reprobe}));
        if let Some(e) = &self.open_error {
            return Err(FanError::Message(e.clone()));
        }
        st.open = true;
        Ok(("FakeFan".to_string(), self.channels.len()))
    }
    fn snapshot(&self) -> Result<Vec<FanChannel>, FanError> {
        let mut st = lock(&self.state);
        st.ops.push(json!({"op": "fan_snapshot"}));
        if !st.open {
            return Ok(Vec::new());
        }
        Ok(self.channels.clone())
    }
    fn set_pwm(&self, idx: i64, pct: f64) -> Result<bool, FanError> {
        let mut st = lock(&self.state);
        st.ops
            .push(json!({"op": "fan_set_pwm", "idx": idx, "pct": pct}));
        Ok(st.open && self.channels.iter().any(|c| c.idx == idx))
    }
    fn set_bios(&self, idx: i64) -> Result<bool, FanError> {
        let mut st = lock(&self.state);
        st.ops.push(json!({"op": "fan_bios", "idx": idx}));
        Ok(st.open && self.channels.iter().any(|c| c.idx == idx))
    }
    fn restore_all_bios(&self, only_touched: bool) -> Result<(), FanError> {
        let mut st = lock(&self.state);
        st.ops
            .push(json!({"op": "fan_restore_all", "only_touched": only_touched}));
        Ok(())
    }
    fn close(&self, restore_bios: bool) -> Result<(), FanError> {
        let mut st = lock(&self.state);
        st.ops
            .push(json!({"op": "fan_close", "restore_bios": restore_bios}));
        st.open = false;
        Ok(())
    }
    fn is_open(&self) -> bool {
        lock(&self.state).open
    }
}

struct EneState {
    ops: Vec<Value>,
}

struct FakeEne {
    state: Mutex<EneState>,
    devices: Vec<EneDevice>,
    error: Option<String>,
}

impl FakeEne {
    fn from_spec(spec: &Value) -> Arc<FakeEne> {
        let mut devices = Vec::new();
        if let Some(arr) = spec.get("devices").and_then(Value::as_array) {
            for d in arr {
                devices.push(EneDevice {
                    bus_port: d.get("bus_port").and_then(Value::as_i64).unwrap_or(0),
                    addr: d.get("addr").and_then(Value::as_i64).unwrap_or(0x71),
                    name: d
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("AUDA")
                        .to_string(),
                    leds: d.get("leds").and_then(Value::as_i64).unwrap_or(8),
                });
            }
        }
        Arc::new(FakeEne {
            state: Mutex::new(EneState { ops: Vec::new() }),
            devices,
            error: spec
                .get("error")
                .and_then(Value::as_str)
                .map(ToString::to_string),
        })
    }
    fn ops(&self) -> Vec<Value> {
        lock(&self.state).ops.clone()
    }
}

impl EneBus for FakeEne {
    fn detect(&self) -> Result<Vec<EneDevice>, RamLedError> {
        let mut st = lock(&self.state);
        st.ops.push(json!({"op": "ene_detect"}));
        if let Some(e) = &self.error {
            return Err(RamLedError::Message(e.clone()));
        }
        Ok(self.devices.clone())
    }
    fn read_regs(
        &self,
        dev: &EneDevice,
        regs: &[u16],
    ) -> Result<Vec<u8>, RamLedError> {
        let _ = (dev, regs);
        Ok(vec![0u8; regs.len()])
    }
    fn write_regs(
        &self,
        dev: &EneDevice,
        writes: &[(u16, u8)],
    ) -> Result<(), RamLedError> {
        let mut st = lock(&self.state);
        if let Some(e) = &self.error {
            let _ = writes;
            return Err(RamLedError::Message(e.clone()));
        }
        let mut mode: Option<u8> = None;
        let mut speed: Option<u8> = None;
        let mut r = None;
        let mut g = None;
        let mut b = None;
        for (reg, val) in writes {
            match *reg {
                0x8021 => mode = Some(*val),
                0x8022 => speed = Some(*val),
                0x8160 => r = Some(*val),
                0x8161 => b = Some(*val),
                0x8162 => g = Some(*val),
                _ => {}
            }
        }
        let m = mode.unwrap_or(0);
        if m == 0 {
            st.ops.push(json!({"op": "ene_off", "addr": dev.addr}));
        } else {
            let effect = match m {
                1 => "static",
                2 => "breathing",
                3 => "flash",
                4 => "spectrum",
                5 => "rainbow",
                _ => "static",
            };
            st.ops.push(json!({
                "op": "ene_apply",
                "addr": dev.addr,
                "effect": effect,
                "speed": speed.unwrap_or(2),
                "color": [r.unwrap_or(255), g.unwrap_or(255), b.unwrap_or(255)],
            }));
        }
        Ok(())
    }
}

struct ParSource {
    now: f64,
    fan: Arc<FakeFan>,
    ene: Arc<FakeEne>,
}

impl LiveSource for ParSource {
    fn fan_hardware(&self, _gate: WriteGate) -> Option<Arc<dyn FanHardware>> {
        Some(Arc::clone(&self.fan) as Arc<dyn FanHardware>)
    }
    fn ene_bus(&self, _gate: WriteGate) -> Option<Arc<dyn EneBus>> {
        Some(Arc::clone(&self.ene) as Arc<dyn EneBus>)
    }
    fn read_sensor_parts(&self, _cfg: &SensorConfig) -> Value {
        Value::Object(Map::new())
    }
    fn now(&self) -> f64 {
        self.now
    }
    fn mono(&self) -> f64 {
        0.0
    }
    fn tz_offset_secs(&self) -> i64 {
        0
    }
}

fn compare(exp: &Value, act: &Value, path: &str, errs: &mut Vec<String>) {
    if exp == act {
        return;
    }
    match (exp, act) {
        (Value::Object(e), Value::Object(a)) => {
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
                errs.push(format!("{path}: do dai {} != {}", e.len(), a.len()));
            }
            for (i, (ev, av)) in e.iter().zip(a.iter()).enumerate() {
                compare(ev, av, &format!("{path}[{i}]"), errs);
            }
        }
        _ => errs.push(format!(
            "{path}: khac exp={} act={}",
            exp.to_string().chars().take(300).collect::<String>(),
            act.to_string().chars().take(300).collect::<String>()
        )),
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
    let gate = WriteGate::closed();
    for k in DeviceKind::ALL {
        gate.allow(k);
    }
    let clock = FakeClock::new(1_766_000_000.0, 0.0);
    let hid = build_aura_bus(&args, &gate);
    let bulk = Arc::new(FakeBulkBus::new(gate.clone()));
    let fan = FakeFan::from_spec(&args.get("fan").cloned().unwrap_or_else(|| json!({})));
    let ene = FakeEne::from_spec(&args.get("ene").cloned().unwrap_or_else(|| json!({})));
    let source = Arc::new(ParSource {
        now: 1_766_000_000.0,
        fan: Arc::clone(&fan),
        ene: Arc::clone(&ene),
    });
    let set = DeviceSet::attached(
        hid.clone(),
        bulk,
        Arc::new(clock.clone()),
        gate.clone(),
        false,
    )
    .with_manual_runners();
    let mut opts = ControllerOptions::new(repo_root(), &dir);
    opts.legacy_config = None;
    opts.log_file = None;
    opts.version = "1.2.3".to_string();
    let ctrl = match Controller::with_devices(opts, source, set) {
        Ok(c) => c,
        Err(e) => {
            let _ = fs::remove_dir_all(&dir);
            return vec![format!("tao controller: {} {}", e.name, e.message)];
        }
    };
    ctrl.set_picker(Arc::new(NoPicker));
    let calls = args
        .get("calls")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let expected_outs = line
        .get("out")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for (i, call) in calls.iter().enumerate() {
        let name = call.get("fn").and_then(Value::as_str).unwrap_or("");
        let cargs = call
            .get("args")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let res = ctrl.call(name, &cargs);
        ctrl.step_runners(0);
        let exp = expected_outs.get(i).cloned().unwrap_or(Value::Null);
        if let Some(en) = exp.get("err").and_then(Value::as_str) {
            match res {
                Ok(v) => errs.push(format!(
                    "[{i}] {name}: python err {en} nhung rust tra {v}"
                )),
                Err(e) => {
                    if e.name != en {
                        errs.push(format!("[{i}] {name}: ten loi {} != {en}", e.name));
                    }
                    if let Some(msg) = exp.get("msg").and_then(Value::as_str) {
                        if e.message != msg {
                            errs.push(format!(
                                "[{i}] {name}: msg {:?} != {:?}",
                                e.message, msg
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
                    compare(&expv, &v, &format!("out[{i}].{name}"), &mut ce);
                    errs.extend(ce);
                }
                Err(e) => errs.push(format!(
                    "[{i}] {name}: rust loi {}: {}",
                    e.name, e.message
                )),
            }
        }
    }
    if let Some(exp_applied) = line.get("applied") {
        let mut ce = Vec::new();
        compare(exp_applied, &ctrl.applied_snapshot(), "applied", &mut ce);
        errs.extend(ce);
    }
    if let Some(exp_saved) = line.get("saved") {
        let actual = fs::read_to_string(dir.join("config.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .unwrap_or(Value::Null);
        let mut ce = Vec::new();
        compare(exp_saved, &actual, "saved", &mut ce);
        errs.extend(ce);
    }
    for (key, actual) in [
        ("aura_ops", aura_ops(&hid)),
        ("fan_ops", Value::Array(fan.ops())),
        ("ene_ops", Value::Array(ene.ops())),
    ] {
        if let Some(exp) = line.get(key) {
            let mut ce = Vec::new();
            compare(exp, &actual, key, &mut ce);
            errs.extend(ce);
        }
    }
    drop(ctrl);
    let _ = fs::remove_dir_all(&dir);
    errs
}

#[test]
fn parity_dev_api2_all_cases() {
    let path = std::env::var("ASTRYX_PARITY_DEV_API2").unwrap_or_else(|_| {
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../parity/dev_api2.jsonl").to_string()
    });
    let text = fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!("doc {path}: {e} (chay parity/record_dev_api2.py --seed 1 --out parity/dev_api2.jsonl)")
    });
    let mut cases = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let v: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => panic!("dong {}: {e}", i + 1),
        };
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
