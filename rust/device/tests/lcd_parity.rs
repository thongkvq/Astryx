//! Test parity man LCD 5" tren main: chay cung kich ban tren `FakeHidBus` +
//! `FakeBulkBus` + `FakeClock` va so voi `parity/dev_lcd.jsonl` (ghi tu ban Python).
//!
//! - `lcd.device`: so tung byte/thu tu write/read/open/close, timeout, ket qua
//!   tung call, thoi gian ngu (ke ca thoi gian doc rong) va log.
//! - `lcd.live` / `lcd.slideshow`: cung vay voi runner.
//! - `lcd.prepare_image`: so diem anh tuyet doi voi PNG Python.
//! - `lcd.encode_jpeg`: so DQT/SOF0/SOS (4:2:0, ID 1,2,3) va diem anh giai ma
//!   co dung sai (hai bo ma hoa khac nhau: libjpeg-turbo vs jpeg-encoder).
//! - `lcd.patch_component_ids`: so tung byte.

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use astryx_device::clock::FakeClock;
use astryx_device::fake::{
    FakeBulkBus, FakeBulkDevice, FakeErr, FakeHidBus, FakeHidDevice, FakeOp, FakeReply,
    FakeScript, FakeTarget,
};
use astryx_device::io::{DeviceKind, HidInfo, IoError, WriteGate};
use astryx_device::jpeg;
use astryx_device::mb_lcd::{
    self, LcdDevice, LcdError, LiveRunner, LiveSource, SlideshowRunner, ASUS_VID,
};
use astryx_render::pil;
use image::GenericImageView;
use serde_json::{json, Value};

fn hex_encode(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        let _ = write!(s, "{x:02x}");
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

fn hex_decode(s: &str) -> Result<Vec<u8>, String> {
    let b = s.as_bytes();
    if b.len() % 2 != 0 {
        return Err("hex le".to_string());
    }
    let mut out = Vec::with_capacity(b.len() / 2);
    let mut i = 0usize;
    while i < b.len() {
        let hi = hex_nibble(b[i]).ok_or_else(|| "hex sai".to_string())?;
        let lo = hex_nibble(b[i + 1]).ok_or_else(|| "hex sai".to_string())?;
        out.push((hi << 4) | lo);
        i += 2;
    }
    Ok(out)
}

fn decode_bytes_value(v: &Value) -> Result<Vec<u8>, String> {
    let s = v
        .get("$b")
        .and_then(Value::as_str)
        .ok_or_else(|| "thieu $b".to_string())?;
    hex_decode(s)
}

fn bytes_value(b: &[u8]) -> Value {
    json!({"$b": hex_encode(b)})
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

fn parse_fake_err(kind: &str, msg: &str) -> Result<FakeErr, String> {
    match kind {
        "timeout" => Ok(FakeErr::Timeout),
        "not_found" => Ok(FakeErr::not_found(msg)),
        "busy" => Ok(FakeErr::busy(msg)),
        "gone" => Ok(FakeErr::gone(msg)),
        "other" => Ok(FakeErr::other(msg)),
        other => Err(format!("err la: {other}")),
    }
}

fn parse_write_reply(entry: &Value) -> Result<FakeReply, String> {
    if let Some(err) = entry.get("err").and_then(Value::as_str) {
        let msg = entry.get("msg").and_then(Value::as_str).unwrap_or("");
        return Ok(FakeReply::err(parse_fake_err(err, msg)?));
    }
    let ok = entry.get("ok").ok_or_else(|| "script thieu ok".to_string())?;
    if ok.as_bool() == Some(true) {
        Ok(FakeReply::full())
    } else if let Some(n) = ok.get("n").and_then(Value::as_u64) {
        Ok(FakeReply::partial(n as usize))
    } else {
        Err(format!("write ok khong hop le: {ok}"))
    }
}

fn parse_read_reply(entry: &Value) -> Result<FakeReply, String> {
    if let Some(err) = entry.get("err").and_then(Value::as_str) {
        let msg = entry.get("msg").and_then(Value::as_str).unwrap_or("");
        return Ok(FakeReply::err(parse_fake_err(err, msg)?));
    }
    let ok = entry.get("ok").ok_or_else(|| "read thieu ok".to_string())?;
    Ok(FakeReply::Ok(decode_bytes_value(ok)?))
}

fn parse_hid_script(v: Option<&Value>) -> Result<FakeScript, String> {
    let mut s = FakeScript::new();
    let Some(arr) = v.and_then(Value::as_array) else {
        return Ok(s);
    };
    for e in arr {
        match e.get("op").and_then(Value::as_str).unwrap_or("") {
            "write" => {
                s.push_write(parse_write_reply(e)?);
            }
            "read" => {
                s.push_read(parse_read_reply(e)?);
            }
            other => return Err(format!("script op la: {other}")),
        };
    }
    Ok(s)
}

fn parse_bulk_script(v: Option<&Value>) -> Result<FakeScript, String> {
    let mut s = FakeScript::new();
    let Some(arr) = v.and_then(Value::as_array) else {
        return Ok(s);
    };
    for e in arr {
        match e.get("op").and_then(Value::as_str).unwrap_or("") {
            "write" => {
                s.push_write(parse_write_reply(e)?);
            }
            other => return Err(format!("script bulk op la: {other}")),
        }
    }
    Ok(s)
}

fn build_hid_bus(
    scenario: &Value,
    gate: &WriteGate,
    clock: &FakeClock,
) -> Result<FakeHidBus, String> {
    let devs = scenario
        .get("hid")
        .and_then(|h| h.get("devices"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for d in &devs {
        let get_u = |k: &str| d.get(k).and_then(Value::as_u64).unwrap_or(0);
        let info = HidInfo {
            path: d.get("path").and_then(Value::as_str).unwrap_or("").to_string(),
            vid: get_u("vid") as u16,
            pid: get_u("pid") as u16,
            interface_number: d
                .get("interface_number")
                .and_then(Value::as_i64)
                .unwrap_or(-1) as i32,
            usage_page: get_u("usage_page") as u16,
            usage: get_u("usage") as u16,
            product: d.get("product").and_then(Value::as_str).unwrap_or("").to_string(),
            serial: d.get("serial").and_then(Value::as_str).unwrap_or("").to_string(),
        };
        let mut spec = FakeHidDevice::new(info);
        if let Some(oe) = d.get("open_err").filter(|v| !v.is_null()) {
            let kind = oe.get("err").and_then(Value::as_str).unwrap_or("");
            let msg = oe.get("msg").and_then(Value::as_str).unwrap_or("");
            spec = spec.with_open_error(parse_fake_err(kind, msg)?);
        }
        spec = spec.with_script(parse_hid_script(d.get("script"))?);
        out.push(spec);
    }
    Ok(FakeHidBus::with_devices(gate.clone(), out).with_clock(clock.clone()))
}

fn expected_pid(scenario: &Value) -> u16 {
    if let Some(calls) = scenario.get("calls").and_then(Value::as_array) {
        for c in calls {
            if c.get("m").and_then(Value::as_str) == Some("open") {
                if let Some(pid) = c.get("pid").and_then(Value::as_u64) {
                    if pid != 0 {
                        return pid as u16;
                    }
                }
                break;
            }
        }
    }
    if let Some(devs) = scenario
        .get("hid")
        .and_then(|h| h.get("devices"))
        .and_then(Value::as_array)
    {
        for d in devs {
            let pid = d.get("pid").and_then(Value::as_u64).unwrap_or(0) as u16;
            if mb_lcd::BOARDS.iter().any(|(p, _)| *p == pid) {
                return pid;
            }
        }
    }
    0
}

fn build_bulk_bus(scenario: &Value, gate: &WriteGate) -> Result<FakeBulkBus, String> {
    let spec = scenario.get("bulk").cloned().unwrap_or(Value::Null);
    let find = spec.get("find").and_then(Value::as_str).unwrap_or("ok");
    if find == "none" {
        return Ok(FakeBulkBus::with_devices(gate.clone(), Vec::new()));
    }
    let pid = expected_pid(scenario);
    let mut dev = FakeBulkDevice::new(ASUS_VID, pid, 0)
        .with_script(parse_bulk_script(spec.get("script"))?);
    if find == "claim_err" {
        let msg = spec.get("claim_msg").and_then(Value::as_str).unwrap_or("");
        dev = dev.with_open_error(FakeErr::other(msg));
    }
    Ok(FakeBulkBus::with_devices(gate.clone(), vec![dev]))
}

fn io_err_json(e: &IoError) -> Value {
    match e {
        IoError::Timeout => json!({"err": "timeout"}),
        IoError::NotFound(s) => json!({"err": "not_found", "msg": s}),
        IoError::Busy(s) => json!({"err": "busy", "msg": s}),
        IoError::Gone(s) => json!({"err": "gone", "msg": s}),
        IoError::Other(s) => json!({"err": "other", "msg": s}),
        IoError::WriteLocked(k) => json!({"err": "write_locked", "msg": k.key()}),
    }
}

fn target_json(t: &FakeTarget) -> Value {
    match t {
        FakeTarget::Hid(path) => Value::String(format!("hid:{path}")),
        FakeTarget::Bulk { vid, pid, interface } => {
            Value::String(format!("bulk:{vid}:{pid}:{interface}"))
        }
    }
}

fn op_json(op: &FakeOp) -> Value {
    match op {
        FakeOp::Open { target, kind, result } => json!({
            "op": "open",
            "target": target_json(target),
            "kind": kind.key(),
            "result": match result {
                Ok(()) => json!({"ok": true}),
                Err(e) => io_err_json(e),
            },
        }),
        FakeOp::Write {
            target,
            ep,
            data,
            timeout_ms,
            result,
        } => {
            let mut o = serde_json::Map::new();
            o.insert("op".into(), json!("write"));
            o.insert("target".into(), target_json(target));
            if let Some(ep) = ep {
                o.insert("ep".into(), json!(ep));
            }
            o.insert("data".into(), bytes_value(data));
            o.insert("timeout".into(), json!(timeout_ms));
            o.insert(
                "result".into(),
                match result {
                    Ok(n) => json!({"ok": n}),
                    Err(e) => io_err_json(e),
                },
            );
            Value::Object(o)
        }
        FakeOp::Read {
            target,
            ep,
            max_len,
            timeout_ms,
            result,
        } => {
            let mut o = serde_json::Map::new();
            o.insert("op".into(), json!("read"));
            o.insert("target".into(), target_json(target));
            if let Some(ep) = ep {
                o.insert("ep".into(), json!(ep));
            }
            o.insert("size".into(), json!(max_len));
            o.insert("timeout".into(), json!(timeout_ms));
            o.insert(
                "result".into(),
                match result {
                    Ok(v) => json!({"bytes": bytes_value(v)}),
                    Err(e) => io_err_json(e),
                },
            );
            Value::Object(o)
        }
        FakeOp::Close { target } => json!({"op": "close", "target": target_json(target)}),
        FakeOp::GetFeature { .. } | FakeOp::SendFeature { .. } => json!({"op": "khac"}),
    }
}

fn ops_json(ops: &[FakeOp]) -> Value {
    Value::Array(ops.iter().map(op_json).collect())
}

fn gen_bytes(spec: &Value, root: &Path) -> Result<Vec<u8>, String> {
    if let Some(f) = spec.get("file").and_then(Value::as_str) {
        return fs::read(root.join(f)).map_err(|e| format!("doc {f}: {e}"));
    }
    let g = spec.get("gen").ok_or_else(|| "jpeg thieu file/gen".to_string())?;
    let len = g.get("len").and_then(Value::as_u64).unwrap_or(0) as usize;
    let seed = g.get("seed").and_then(Value::as_u64).unwrap_or(0);
    Ok((0..len)
        .map(|i| ((i as u64).wrapping_mul(7).wrapping_add(seed) & 0xFF) as u8)
        .collect())
}

fn lcd_err_result_call(m: &str, e: &LcdError, progress: Option<&Value>) -> Value {
    let mut o = serde_json::Map::new();
    o.insert("m".into(), json!(m));
    o.insert("err".into(), json!(e.kind()));
    o.insert("msg".into(), json!(e.message()));
    if let Some(p) = progress {
        o.insert("progress".into(), p.clone());
    }
    Value::Object(o)
}

fn ok_call(m: &str, ok: Value, progress: Option<Value>) -> Value {
    let mut o = serde_json::Map::new();
    o.insert("m".into(), json!(m));
    o.insert("ok".into(), ok);
    if let Some(p) = progress {
        o.insert("progress".into(), p);
    }
    Value::Object(o)
}

fn jpeg_from_call(call: &Value, root: &Path) -> Result<Vec<u8>, String> {
    gen_bytes(call.get("jpeg").unwrap_or(&Value::Null), root)
}

fn run_calls(
    dev: &mut LcdDevice,
    calls: &[Value],
    root: &Path,
) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    for call in calls {
        let m = call.get("m").and_then(Value::as_str).unwrap_or("");
        let want_progress = call.get("progress").and_then(Value::as_bool).unwrap_or(false);
        match m {
            "detect" => match dev.detect() {
                Ok(v) => out.push(ok_call(m, json!(v), None)),
                Err(e) => out.push(lcd_err_result_call(m, &e, None)),
            },
            "open" => {
                let pid = call.get("pid").and_then(Value::as_u64).map(|p| p as u16);
                let need_bulk = call.get("need_bulk").and_then(Value::as_bool).unwrap_or(true);
                match dev.open(pid, need_bulk) {
                    Ok(p) => out.push(ok_call(m, json!(p), None)),
                    Err(e) => out.push(lcd_err_result_call(m, &e, None)),
                }
            }
            "close" => {
                dev.close();
                out.push(ok_call(m, Value::Null, None));
            }
            "is_open" => out.push(ok_call(m, json!(dev.is_open()), None)),
            "pid" => match dev.pid() {
                Some(p) => out.push(ok_call(m, json!(p), None)),
                None => out.push(ok_call(m, Value::Null, None)),
            },
            "set_mode" => {
                let mode = call.get("mode").and_then(Value::as_i64).unwrap_or(0);
                let index = call.get("index").and_then(Value::as_i64).unwrap_or(0);
                match dev.set_mode(mode, index) {
                    Ok(()) => out.push(ok_call(m, Value::Null, None)),
                    Err(e) => out.push(lcd_err_result_call(m, &e, None)),
                }
            }
            "set_brightness" => {
                let level = call.get("level").and_then(Value::as_i64).unwrap_or(0);
                let standby = call.get("standby").and_then(Value::as_bool).unwrap_or(false);
                match dev.set_brightness(level, standby) {
                    Ok(()) => out.push(ok_call(m, Value::Null, None)),
                    Err(e) => out.push(lcd_err_result_call(m, &e, None)),
                }
            }
            "init_hw_monitor" => {
                let layout = call.get("layout").and_then(Value::as_i64).unwrap_or(0);
                let theme = call.get("theme").and_then(Value::as_i64).unwrap_or(0);
                match dev.init_hw_monitor(layout, theme) {
                    Ok(()) => out.push(ok_call(m, Value::Null, None)),
                    Err(e) => out.push(lcd_err_result_call(m, &e, None)),
                }
            }
            "update_telemetry" => {
                let slot = call.get("slot").and_then(Value::as_i64).unwrap_or(0);
                let label = call.get("label").and_then(Value::as_str).unwrap_or("");
                let value = call.get("value").and_then(Value::as_str).unwrap_or("");
                match dev.update_telemetry(slot, label, value) {
                    Ok(()) => out.push(ok_call(m, Value::Null, None)),
                    Err(e) => out.push(lcd_err_result_call(m, &e, None)),
                }
            }
            "delete_slot" => {
                let slot = call.get("slot").and_then(Value::as_i64).unwrap_or(0);
                let reset = call.get("reset_mode").and_then(Value::as_bool).unwrap_or(true);
                match dev.delete_slot(slot, reset) {
                    Ok(b) => out.push(ok_call(m, json!(b), None)),
                    Err(e) => out.push(lcd_err_result_call(m, &e, None)),
                }
            }
            "delete_slots" => {
                let slots: Vec<i64> = call
                    .get("slots")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_i64).collect())
                    .unwrap_or_default();
                let mut prog: Vec<Value> = Vec::new();
                let res = {
                    let mut cb = |k: usize, n: usize, s: i64| {
                        if want_progress {
                            prog.push(json!([k as i64, n as i64, s]));
                        }
                    };
                    dev.delete_slots(&slots, if want_progress { Some(&mut cb) } else { None })
                };
                let prog_val = if want_progress { Some(json!(prog)) } else { None };
                match res {
                    Ok(f) => out.push(ok_call(m, json!(f), prog_val)),
                    Err(e) => out.push(lcd_err_result_call(m, &e, prog_val.as_ref())),
                }
            }
            "exit_flash" => {
                dev.exit_flash();
                out.push(ok_call(m, Value::Null, None));
            }
            "upload_jpeg" => {
                let data = match jpeg_from_call(call, root) {
                    Ok(d) => d,
                    Err(e) => {
                        out.push(json!({"m": m, "err": "AssertionError", "msg": e}));
                        continue;
                    }
                };
                let slot = call.get("slot").and_then(Value::as_i64).unwrap_or(0);
                let show = call.get("show").and_then(Value::as_bool).unwrap_or(true);
                let mut prog: Vec<Value> = Vec::new();
                let res = {
                    let mut cb = |p: f64| {
                        if want_progress {
                            prog.push(json!(p));
                        }
                    };
                    dev.upload_jpeg(
                        &data,
                        slot,
                        show,
                        if want_progress { Some(&mut cb) } else { None },
                    )
                };
                let prog_val = if want_progress { Some(json!(prog)) } else { None };
                match res {
                    Ok(()) => out.push(ok_call(m, Value::Null, prog_val)),
                    Err(e) => out.push(lcd_err_result_call(m, &e, prog_val.as_ref())),
                }
            }
            other => return Err(format!("call la: {other}")),
        }
    }
    Ok(out)
}

type LogSink = Arc<Mutex<Vec<String>>>;

fn make_log(sink: &LogSink) -> Box<dyn FnMut(&str) + Send> {
    let sink = Arc::clone(sink);
    let f = move |s: &str| {
        if let Ok(mut g) = sink.lock() {
            g.push(s.to_string());
        }
    };
    Box::new(f)
}

fn build_device(
    scenario: &Value,
    logs: &LogSink,
) -> Result<(LcdDevice, FakeHidBus, FakeBulkBus, Arc<FakeClock>), String> {
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::MbLcd);
    let clock = Arc::new(FakeClock::at(
        scenario.get("now").and_then(Value::as_f64).unwrap_or(0.0),
    ));
    let hid_bus = build_hid_bus(scenario, &gate, &clock)?;
    let bulk_bus = build_bulk_bus(scenario, &gate)?;
    let hid_view = hid_bus.clone();
    let bulk_view = bulk_bus.clone();
    let dev = LcdDevice::new(
        Arc::new(hid_bus),
        Arc::new(bulk_bus),
        clock.clone(),
        Some(make_log(logs)),
    );
    Ok((dev, hid_view, bulk_view, clock))
}

fn expect_json(label: &str, got: &Value, want: &Value) -> Result<(), String> {
    if json_eq(got, want) {
        Ok(())
    } else {
        Err(format!(
            "{label} khac:\n  Python: {}\n  Rust:   {}",
            truncate_json(want),
            truncate_json(got)
        ))
    }
}

fn truncate_json(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 600 {
        format!("{} ... ({} byte)", &s[..600], s.len())
    } else {
        s
    }
}

fn compare_ops(
    label: &str,
    hid: &FakeHidBus,
    bulk: &FakeBulkBus,
    out: &Value,
) -> Result<(), String> {
    let rec = out
        .get("ops")
        .ok_or_else(|| "out thieu ops".to_string())?;
    expect_json(
        &format!("{label} hid ops"),
        &ops_json(&hid.ops()),
        rec.get("hid").unwrap_or(&Value::Null),
    )?;
    expect_json(
        &format!("{label} bulk ops"),
        &ops_json(&bulk.ops()),
        rec.get("bulk").unwrap_or(&Value::Null),
    )?;
    Ok(())
}

fn floats_json(v: &[f64]) -> Value {
    Value::Array(v.iter().map(|x| json!(x)).collect())
}

fn run_device_case(scenario: &Value, out: &Value, root: &Path) -> Result<(), String> {
    let logs: LogSink = Arc::new(Mutex::new(Vec::new()));
    let (mut dev, hid_bus, bulk_bus, clock) = build_device(scenario, &logs)?;
    let calls = scenario
        .get("calls")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let calls_out = run_calls(&mut dev, &calls, root)?;
    // Chup ops truoc khi dev drop (giong ban Python khong dong thiet bi cuoi kich ban).
    compare_ops("device", &hid_bus, &bulk_bus, out)?;
    expect_json(
        "calls",
        &Value::Array(calls_out),
        out.get("calls").unwrap_or(&Value::Null),
    )?;
    expect_json(
        "sleeps",
        &floats_json(&clock.sleeps()),
        out.get("sleeps").unwrap_or(&Value::Null),
    )?;
    let logs_v = json!(logs.lock().map(|g| g.clone()).unwrap_or_default());
    expect_json("logs", &logs_v, out.get("logs").unwrap_or(&Value::Null))?;
    Ok(())
}

fn scenario_sensor_steps(scenario: &Value) -> Vec<Value> {
    scenario
        .get("sensor_steps")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

struct ScriptSensors {
    steps: Vec<Value>,
    pos: usize,
}

impl LiveSource for ScriptSensors {
    fn read(&mut self) -> Result<Value, String> {
        if self.pos >= self.steps.len() {
            return Err("hết kịch bản cảm biến".to_string());
        }
        let st = self.steps[self.pos].clone();
        self.pos += 1;
        if let Some(msg) = st.get("err").and_then(Value::as_str) {
            return Err(msg.to_string());
        }
        Ok(st.get("data").cloned().unwrap_or(Value::Null))
    }
}

fn run_live_case(scenario: &Value, out: &Value, root: &Path) -> Result<(), String> {
    let logs: LogSink = Arc::new(Mutex::new(Vec::new()));
    let (mut dev, hid_bus, bulk_bus, clock) = build_device(scenario, &logs)?;
    let pre_calls = scenario
        .get("pre_calls")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let calls_out = run_calls(&mut dev, &pre_calls, root)?;
    let updates: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let mut runner = LiveRunner::new(
        scenario.get("cfg").cloned().unwrap_or(Value::Null),
        clock.clone(),
    );
    runner.set_log({
        let logs = Arc::clone(&logs);
        move |s: &str| {
            if let Ok(mut g) = logs.lock() {
                g.push(s.to_string());
            }
        }
    });
    runner.set_on_update({
        let updates = Arc::clone(&updates);
        move |shown: &[(String, String)]| {
            let arr: Vec<Value> = shown
                .iter()
                .map(|(l, t)| json!([l, t]))
                .collect();
            if let Ok(mut g) = updates.lock() {
                g.push(Value::Array(arr));
            }
        }
    });
    runner
        .begin(&mut dev)
        .map_err(|e| format!("begin: {e}"))?;
    let steps = scenario_sensor_steps(scenario);
    let nsteps = steps.len();
    let mut sensors = ScriptSensors { steps, pos: 0 };
    for _ in 0..nsteps {
        runner.step(&mut dev, &mut sensors);
    }
    compare_ops("live", &hid_bus, &bulk_bus, out)?;
    expect_json(
        "calls",
        &Value::Array(calls_out),
        out.get("calls").unwrap_or(&Value::Null),
    )?;
    expect_json(
        "sleeps",
        &floats_json(&clock.sleeps()),
        out.get("sleeps").unwrap_or(&Value::Null),
    )?;
    let logs_v = json!(logs.lock().map(|g| g.clone()).unwrap_or_default());
    expect_json("logs", &logs_v, out.get("logs").unwrap_or(&Value::Null))?;
    let upd_v = updates.lock().map(|g| g.clone()).unwrap_or_default();
    expect_json(
        "updates",
        &Value::Array(upd_v),
        out.get("updates").unwrap_or(&Value::Null),
    )?;
    Ok(())
}

fn run_slideshow_case(scenario: &Value, out: &Value, root: &Path) -> Result<(), String> {
    let logs: LogSink = Arc::new(Mutex::new(Vec::new()));
    let (mut dev, hid_bus, bulk_bus, clock) = build_device(scenario, &logs)?;
    let pre_calls = scenario
        .get("pre_calls")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let calls_out = run_calls(&mut dev, &pre_calls, root)?;
    let mut runner = SlideshowRunner::new(clock.clone());
    runner.set_log({
        let logs = Arc::clone(&logs);
        move |s: &str| {
            if let Ok(mut g) = logs.lock() {
                g.push(s.to_string());
            }
        }
    });
    runner.start(
        scenario.get("base").and_then(Value::as_i64).unwrap_or(0),
        scenario.get("count").and_then(Value::as_i64).unwrap_or(0),
        scenario.get("fps").and_then(Value::as_f64).unwrap_or(0.0),
    );
    let steps = scenario.get("steps").and_then(Value::as_u64).unwrap_or(0);
    for _ in 0..steps {
        if !runner.step(&mut dev) {
            break;
        }
    }
    compare_ops("slideshow", &hid_bus, &bulk_bus, out)?;
    expect_json(
        "calls",
        &Value::Array(calls_out),
        out.get("calls").unwrap_or(&Value::Null),
    )?;
    expect_json(
        "sleeps",
        &floats_json(&clock.sleeps()),
        out.get("sleeps").unwrap_or(&Value::Null),
    )?;
    let logs_v = json!(logs.lock().map(|g| g.clone()).unwrap_or_default());
    expect_json("logs", &logs_v, out.get("logs").unwrap_or(&Value::Null))?;
    Ok(())
}

fn run_prepare_case(scenario: &Value, out: &Value, root: &Path) -> Result<(), String> {
    let src = scenario.get("src").and_then(Value::as_str).unwrap_or("");
    let data = fs::read(root.join(src)).map_err(|e| format!("doc {src}: {e}"))?;
    let dec = pil::io::decode_exif(&data)
        .map_err(|e| format!("decode_exif {src}: {e}"))?;
    let fit = scenario.get("fit").and_then(Value::as_str).unwrap_or("cover");
    let rotate = scenario.get("rotate").and_then(Value::as_i64).unwrap_or(0) as i32;
    let w = scenario.get("w").and_then(Value::as_u64).unwrap_or(0) as u32;
    let h = scenario.get("h").and_then(Value::as_u64).unwrap_or(0) as u32;
    let got = mb_lcd::prepare_image(&dec.image, dec.orientation, fit, rotate, w, h)
        .map_err(|e| format!("prepare_image: {e}"))?;
    let want_file = out.get("file").and_then(Value::as_str).unwrap_or("");
    let want_data = fs::read(root.join(want_file)).map_err(|e| format!("doc {want_file}: {e}"))?;
    let want = pil::io::decode(&want_data).map_err(|e| format!("decode {want_file}: {e}"))?;
    if got.size() != want.size() {
        return Err(format!(
            "kich thuoc khac: Rust {:?}, Python {:?}",
            got.size(),
            want.size()
        ));
    }
    let want_mode = out.get("mode").and_then(Value::as_str).unwrap_or("");
    if got.mode().name() != want_mode {
        return Err(format!(
            "mode khac: Rust {}, Python {want_mode}",
            got.mode().name()
        ));
    }
    if got.data() != want.data() {
        let mut diff = 0usize;
        let mut maxd = 0u32;
        for (a, b) in got.data().iter().zip(want.data().iter()) {
            if a != b {
                diff += 1;
                let d = (*a as i32 - *b as i32).unsigned_abs();
                if d > maxd {
                    maxd = d;
                }
            }
        }
        return Err(format!(
            "diem anh khac {diff} byte, lech lon nhat {maxd} ({}x{})",
            got.width(),
            got.height()
        ));
    }
    Ok(())
}

fn jpeg_meta(data: &[u8]) -> Value {
    let n = data.len();
    let mut dqt = serde_json::Map::new();
    let mut sof0 = Value::Null;
    let mut sos_ids: Vec<u64> = Vec::new();
    let mut progressive = false;
    let mut i = 0usize;
    while i + 1 < n {
        if data[i] != 0xFF {
            i += 1;
            continue;
        }
        while i + 1 < n && data[i + 1] == 0xFF {
            i += 1;
        }
        if i + 1 >= n {
            break;
        }
        let m = data[i + 1];
        if m == 0x00 || m == 0x01 || m == 0xD8 || m == 0xD9 || (0xD0..=0xD7).contains(&m) {
            i += 2;
            continue;
        }
        if i + 3 >= n {
            break;
        }
        let seg = ((data[i + 2] as usize) << 8) | data[i + 3] as usize;
        if m == 0xDB {
            let mut p = i + 4;
            let end = (i + 2 + seg).min(n);
            while p < end {
                let pq_tq = data[p];
                let pq = pq_tq >> 4;
                let tq = pq_tq & 15;
                p += 1;
                let size = if pq != 0 { 2 } else { 1 };
                let mut vals: Vec<u64> = Vec::new();
                for _ in 0..64 {
                    if p + size > n {
                        break;
                    }
                    let v = if pq != 0 {
                        ((data[p] as u64) << 8) | data[p + 1] as u64
                    } else {
                        data[p] as u64
                    };
                    vals.push(v);
                    p += size;
                }
                if vals.len() == 64 {
                    dqt.insert(tq.to_string(), json!(vals));
                }
            }
        } else if m == 0xC0 && i + 9 < n {
            let prec = data[i + 4];
            let h = ((data[i + 5] as u64) << 8) | data[i + 6] as u64;
            let w = ((data[i + 7] as u64) << 8) | data[i + 8] as u64;
            let nc = data[i + 9] as usize;
            let mut comps = Vec::new();
            for c in 0..nc {
                let o = i + 10 + c * 3;
                if o + 3 <= n {
                    comps.push(json!({
                        "id": data[o],
                        "hv": data[o + 1],
                        "tq": data[o + 2],
                    }));
                }
            }
            sof0 = json!({
                "precision": prec,
                "width": w,
                "height": h,
                "components": comps,
            });
        } else if m == 0xC2 {
            progressive = true;
        } else if m == 0xDA && i + 4 < n {
            let nc = data[i + 4] as usize;
            for c in 0..nc {
                let o = i + 5 + c * 2;
                if o < n {
                    sos_ids.push(data[o] as u64);
                }
            }
        }
        i += 2 + seg;
    }
    json!({
        "dqt": Value::Object(dqt),
        "sof0": sof0,
        "sos_ids": sos_ids,
        "progressive": progressive,
    })
}

/// So diem anh giai ma giua JPEG Python (libjpeg-turbo) va Rust (jpeg-encoder):
/// cung DQT/subsampling nen khac do lam tron YCbCr + FDCT; dung sai tinh tren
/// trung binh/khoi 8x8 + do sang (luma).
fn compare_jpeg_pixels(py_path: &Path, rust_blob: &[u8]) -> Result<(), String> {
    let py_blob = fs::read(py_path).map_err(|e| format!("doc {}: {e}", py_path.display()))?;
    let py_img = image::load_from_memory(&py_blob).map_err(|e| format!("decode Python: {e}"))?;
    let rs_img = image::load_from_memory(rust_blob).map_err(|e| format!("decode Rust: {e}"))?;
    if py_img.dimensions() != rs_img.dimensions() {
        return Err(format!(
            "kich thuoc anh khac: Python {:?}, Rust {:?}",
            py_img.dimensions(),
            rs_img.dimensions()
        ));
    }
    let a = py_img.to_rgb8();
    let b = rs_img.to_rgb8();
    let (w, h) = a.dimensions();
    let mut sum: u64 = 0;
    let mut maxd: u32 = 0;
    let mut lsum: f64 = 0.0;
    let mut lmax: f64 = 0.0;
    for (pa, pb) in a.pixels().zip(b.pixels()) {
        for c in 0..3 {
            let d = (pa[c] as i32 - pb[c] as i32).unsigned_abs();
            sum += d as u64;
            if d > maxd {
                maxd = d;
            }
        }
        let ya = 0.299 * pa[0] as f64 + 0.587 * pa[1] as f64 + 0.114 * pa[2] as f64;
        let yb = 0.299 * pb[0] as f64 + 0.587 * pb[1] as f64 + 0.114 * pb[2] as f64;
        let d = (ya - yb).abs();
        lsum += d;
        if d > lmax {
            lmax = d;
        }
    }
    let npix = (w as u64) * (h as u64);
    let mean = sum as f64 / (npix * 3).max(1) as f64;
    let lmean = lsum / npix.max(1) as f64;
    // Trung binh tung khoi 8x8 (bo phan tan do subsampling/FDCT).
    let bw = w / 8;
    let bh = h / 8;
    let mut bsum: f64 = 0.0;
    let mut bmax: f64 = 0.0;
    for by in 0..bh {
        for bx in 0..bw {
            let mut sa = [0u64; 3];
            let mut sb = [0u64; 3];
            for yy in 0..8 {
                for xx in 0..8 {
                    let pa = a.get_pixel(bx * 8 + xx, by * 8 + yy);
                    let pb = b.get_pixel(bx * 8 + xx, by * 8 + yy);
                    for c in 0..3 {
                        sa[c] += pa[c] as u64;
                        sb[c] += pb[c] as u64;
                    }
                }
            }
            for c in 0..3 {
                let d = ((sa[c] as f64 - sb[c] as f64) / 64.0).abs();
                bsum += d;
                if d > bmax {
                    bmax = d;
                }
            }
        }
    }
    let bmean = bsum / ((bw as f64) * (bh as f64) * 3.0).max(1.0);
    // Cung DQT va 4:2:0 (chroma da trung binh khoi 2x2); con lai do lam tron
    // YCbCr/FDCT khac nhau giua jpeg-encoder va libjpeg-turbo, va bias lam tron
    // mau tai muc chat luong rat thap (q=10).
    if mean > 8.0 || maxd > 110 || lmean > 4.0 || lmax > 60.0 || bmean > 6.0 || bmax > 45.0 {
        return Err(format!(
            "anh khac qua nguong: raw_mean={mean:.2} raw_max={maxd} luma_mean={lmean:.2} luma_max={lmax:.1} blur8_mean={bmean:.2} blur8_max={bmax:.1} ({w}x{h})"
        ));
    }
    Ok(())
}

fn run_encode_case(scenario: &Value, out: &Value, root: &Path) -> Result<(), String> {
    let src = scenario.get("src").and_then(Value::as_str).unwrap_or("");
    let data = fs::read(root.join(src)).map_err(|e| format!("doc {src}: {e}"))?;
    let img = pil::io::decode(&data).map_err(|e| format!("decode {src}: {e}"))?;
    let q = scenario.get("quality").and_then(Value::as_i64).unwrap_or(90);
    let jpg = mb_lcd::encode_jpeg(&img, q).map_err(|e| format!("encode_jpeg: {e}"))?;
    let meta = jpeg_meta(&jpg);
    let want_meta = out.get("meta").ok_or_else(|| "out thieu meta".to_string())?;
    expect_json("jpeg meta (dqt/sof0/sos)", &meta, want_meta)?;
    // Kiem lai cac dieu kien bat buoc cua man main: baseline 4:2:0, ID 1,2,3.
    if meta["progressive"].as_bool() == Some(true) {
        return Err("JPEG Rust la progressive".to_string());
    }
    let comps = meta["sof0"]["components"]
        .as_array()
        .ok_or_else(|| "Rust khong co SOF0".to_string())?;
    if comps.len() != 3 {
        return Err(format!("Rust SOF0 co {} component", comps.len()));
    }
    let hvs: Vec<u64> = comps.iter().filter_map(|c| c["hv"].as_u64()).collect();
    let ids: Vec<u64> = comps.iter().filter_map(|c| c["id"].as_u64()).collect();
    if hvs != vec![0x22, 0x11, 0x11] {
        return Err(format!("Rust khong phai 4:2:0: hv={hvs:?}"));
    }
    if ids != vec![1, 2, 3] {
        return Err(format!("SOF0 component ID sai: {ids:?}"));
    }
    let py_file = out.get("file").and_then(Value::as_str).unwrap_or("");
    compare_jpeg_pixels(&root.join(py_file), &jpg)
}

fn run_patch_case(scenario: &Value, out: &Value) -> Result<(), String> {
    let data = decode_bytes_value(scenario.get("data").unwrap_or(&Value::Null))?;
    let want = decode_bytes_value(out)?;
    let mut got = data;
    jpeg::patch_jfif_component_ids(&mut got);
    if got != want {
        return Err(format!(
            "patch khac:\n  Python: {}\n  Rust:   {}",
            hex_encode(&want),
            hex_encode(&got)
        ));
    }
    Ok(())
}

fn run_case(fn_name: &str, scenario: &Value, out: &Value, root: &Path) -> Result<(), String> {
    match fn_name {
        "lcd.device" => run_device_case(scenario, out, root),
        "lcd.live" => run_live_case(scenario, out, root),
        "lcd.slideshow" => run_slideshow_case(scenario, out, root),
        "lcd.prepare_image" => run_prepare_case(scenario, out, root),
        "lcd.encode_jpeg" => run_encode_case(scenario, out, root),
        "lcd.patch_component_ids" => run_patch_case(scenario, out),
        other => Err(format!("fn la: {other}")),
    }
}

#[test]
fn lcd_parity() {
    let path = env::var("ASTRYX_PARITY_DEV_LCD").unwrap_or_else(|_| {
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../parity/dev_lcd.jsonl").to_string()
    });
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("doc {path}: {e}"));
    let mut total = 0usize;
    let mut counts = std::collections::BTreeMap::<String, usize>::new();
    for (lineno, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let case: Value = serde_json::from_str(line)
            .unwrap_or_else(|e| panic!("dong {}: json loi: {e}", lineno + 1));
        let fn_name = case
            .get("fn")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !fn_name.starts_with("lcd.") {
            continue;
        }
        let scenario = case
            .get("args")
            .and_then(|a| a.get(0))
            .unwrap_or(&Value::Null);
        let name = scenario
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("?")
            .to_string();
        let out = case
            .get("out")
            .cloned()
            .unwrap_or_else(|| panic!("dong {} ({name}): thieu out", lineno + 1));
        run_case(fn_name, scenario, &out, &root)
            .unwrap_or_else(|e| panic!("dong {} ({name}): {e}", lineno + 1));
        total += 1;
        *counts.entry(fn_name.to_string()).or_insert(0) += 1;
    }
    assert!(total >= 80, "chi co {total} ca");
    println!("lcd parity: {total} ca");
    for (k, v) in counts {
        println!("  {k}: {v}");
    }
}
