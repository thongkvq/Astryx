//! Kiem thu noi LED main/RAM/quat vao app: khoa ghi, khoi dong khong ghi,
//! ap dung lap lai, runner theo nhiet, quat an toan.

use astryx::api::Backend;
use astryx::backend::devices::DeviceSet;
use astryx::backend::files::NoPicker;
use astryx::backend::sensor_merge::SensorConfig;
use astryx::backend::source::LiveSource;
use astryx::backend::{Controller, ControllerOptions};
use astryx::sensors::write_allowed_kinds;
use astryx_device::clock::FakeClock;
use astryx_device::fake::{
    FakeBulkBus, FakeHidBus, FakeHidDevice, FakeOp, FakeReply, FakeScript,
};
use astryx_device::fan::{FanChannel, FanError, FanHardware};
use astryx_device::io::{DeviceKind, HidInfo, WriteGate};
use astryx_device::ram_led::{EneBus, EneDevice, RamLedError};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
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

fn temp_dir(tag: &str) -> PathBuf {
    let base = repo_root().join("rust").join("target").join("led-fan-tests");
    let _ = fs::create_dir_all(&base);
    let p = base.join(format!(
        "{}_{}_{}",
        tag,
        std::process::id(),
        SEQ.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&p);
    let _ = fs::create_dir_all(&p);
    p
}

fn ctrl_opts(dir: &Path) -> ControllerOptions {
    let mut opts = ControllerOptions::new(repo_root(), dir);
    opts.legacy_config = None;
    opts.log_file = None;
    opts.version = "1.2.3".to_string();
    opts
}

// ---------------------------------------------------------------- Aura gia --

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

fn aura_device(fw: &str, n_argb: u8, mb_leds: u8) -> FakeHidDevice {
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
    FakeHidDevice::new(info).with_script(script)
}

fn hid_writes(bus: &FakeHidBus) -> usize {
    bus.ops()
        .iter()
        .filter(|op| matches!(op, FakeOp::Write { .. } | FakeOp::SendFeature { .. }))
        .count()
}

fn bulk_writes(bus: &FakeBulkBus) -> usize {
    bus.ops()
        .iter()
        .filter(|op| matches!(op, FakeOp::Write { .. }))
        .count()
}

// ---------------------------------------------------------------- fan gia ---

#[derive(Default)]
struct FanState {
    ops: Vec<Value>,
    open: bool,
    fail_set_pwm: bool,
    pwm: BTreeMap<i64, f64>,
}

struct FakeFan {
    state: Mutex<FanState>,
    name: String,
    channels: Vec<FanChannel>,
}

impl FakeFan {
    fn new() -> Arc<FakeFan> {
        Arc::new(FakeFan {
            state: Mutex::new(FanState::default()),
            name: "FakeFan".to_string(),
            channels: vec![FanChannel {
                id: "0".to_string(),
                idx: 0,
                hw_name: "SuperIO".to_string(),
                rpm: 800.0,
                pwm: 0.0,
                ctrl_mode: "software".to_string(),
                has_ctrl: true,
            }],
        })
    }
    fn ops(&self) -> Vec<Value> {
        lock(&self.state).ops.clone()
    }
    fn clear(&self) {
        lock(&self.state).ops.clear();
    }
    fn fail_set_pwm(&self, on: bool) {
        lock(&self.state).fail_set_pwm = on;
    }
    fn pwm(&self, idx: i64) -> Option<f64> {
        lock(&self.state).pwm.get(&idx).copied()
    }
}

impl FanHardware for FakeFan {
    fn open(&self, reprobe: bool) -> Result<(String, usize), FanError> {
        let mut st = lock(&self.state);
        st.ops.push(json!({"op": "fan_open", "reprobe": reprobe}));
        st.open = true;
        st.pwm.clear();
        Ok((self.name.clone(), self.channels.len()))
    }
    fn snapshot(&self) -> Result<Vec<FanChannel>, FanError> {
        let mut st = lock(&self.state);
        st.ops.push(json!({"op": "fan_snapshot"}));
        let mut out = self.channels.clone();
        for c in out.iter_mut() {
            if let Some(p) = st.pwm.get(&c.idx) {
                c.pwm = *p;
            }
        }
        Ok(out)
    }
    fn set_pwm(&self, idx: i64, pct: f64) -> Result<bool, FanError> {
        let mut st = lock(&self.state);
        st.ops
            .push(json!({"op": "fan_set_pwm", "idx": idx, "pct": pct}));
        if st.fail_set_pwm {
            return Err(FanError::Message("lỗi ghi giữa chừng".to_string()));
        }
        if !st.open {
            return Ok(false);
        }
        let has = self.channels.iter().any(|c| c.idx == idx && c.has_ctrl);
        if has {
            st.pwm.insert(idx, pct);
        }
        Ok(has)
    }
    fn set_bios(&self, idx: i64) -> Result<bool, FanError> {
        let mut st = lock(&self.state);
        st.ops.push(json!({"op": "fan_bios", "idx": idx}));
        if !st.open {
            return Ok(false);
        }
        st.pwm.remove(&idx);
        Ok(self.channels.iter().any(|c| c.idx == idx && c.has_ctrl))
    }
    fn restore_all_bios(&self, only_touched: bool) -> Result<(), FanError> {
        let mut st = lock(&self.state);
        st.ops.push(
            json!({"op": "fan_restore_all", "only_touched": only_touched}),
        );
        if only_touched {
            st.pwm.clear();
        } else {
            st.pwm.clear();
        }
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

// ---------------------------------------------------------------- ENE gia ---

#[derive(Default)]
struct EneState {
    ops: Vec<Value>,
    fail: Option<String>,
}

struct FakeEne {
    state: Mutex<EneState>,
    devices: Vec<EneDevice>,
}

impl FakeEne {
    fn new() -> Arc<FakeEne> {
        Arc::new(FakeEne {
            state: Mutex::new(EneState::default()),
            devices: vec![EneDevice {
                bus_port: 0,
                addr: 0x71,
                name: "AUDA".to_string(),
                leds: 8,
            }],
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
        if let Some(m) = st.fail.clone() {
            return Err(RamLedError::Message(m));
        }
        Ok(self.devices.clone())
    }
    fn read_regs(
        &self,
        dev: &EneDevice,
        regs: &[u16],
    ) -> Result<Vec<u8>, RamLedError> {
        let mut st = lock(&self.state);
        st.ops.push(json!({"op": "ene_read", "addr": dev.addr, "count": regs.len()}));
        if let Some(m) = st.fail.clone() {
            return Err(RamLedError::Message(m));
        }
        Ok(vec![0u8; regs.len()])
    }
    fn write_regs(
        &self,
        dev: &EneDevice,
        writes: &[(u16, u8)],
    ) -> Result<(), RamLedError> {
        let mut st = lock(&self.state);
        let wr: Vec<Value> = writes
            .iter()
            .map(|(r, v)| json!([r, v]))
            .collect();
        st.ops.push(json!({"op": "ene_write", "addr": dev.addr, "writes": wr}));
        if let Some(m) = st.fail.clone() {
            return Err(RamLedError::Message(m));
        }
        Ok(())
    }
}

struct TestSource {
    now: f64,
    mono: f64,
    parts: Mutex<Value>,
    fan: Option<Arc<FakeFan>>,
    ene: Option<Arc<FakeEne>>,
}

impl TestSource {
    fn with_hw(
        parts: Value,
        fan: Option<Arc<FakeFan>>,
        ene: Option<Arc<FakeEne>>,
    ) -> Arc<TestSource> {
        Arc::new(TestSource {
            now: 1_766_000_000.0,
            mono: 0.0,
            parts: Mutex::new(parts),
            fan,
            ene,
        })
    }
    fn set_parts(&self, parts: Value) {
        *lock(&self.parts) = parts;
    }
    fn cpu_parts(temp: f64) -> Value {
        json!({"lhm": {"CPU / Core (Tctl/Tdie)": [temp, "\u{00B0}C"]}})
    }
}

impl LiveSource for TestSource {
    fn read_sensor_parts(&self, _cfg: &SensorConfig) -> Value {
        lock(&self.parts).clone()
    }
    fn fan_hardware(&self, _gate: WriteGate) -> Option<Arc<dyn FanHardware>> {
        self.fan.clone().map(|f| f as Arc<dyn FanHardware>)
    }
    fn ene_bus(&self, _gate: WriteGate) -> Option<Arc<dyn EneBus>> {
        self.ene.clone().map(|e| e as Arc<dyn EneBus>)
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
}

struct Harness {
    dir: PathBuf,
    clock: FakeClock,
    hid: Arc<FakeHidBus>,
    bulk: Arc<FakeBulkBus>,
    fan: Option<Arc<FakeFan>>,
    ene: Option<Arc<FakeEne>>,
    source: Arc<TestSource>,
    ctrl: Arc<Controller>,
}

fn make_harness(
    tag: &str,
    allow: &[DeviceKind],
    fw: &str,
    n_argb: u8,
    with_fan: bool,
    with_ene: bool,
    parts: Value,
    apply_saved: bool,
) -> Harness {
    let dir = temp_dir(tag);
    let gate = WriteGate::closed();
    for k in allow {
        gate.allow(*k);
    }
    let clock = FakeClock::new(1_766_000_000.0, 0.0);
    let hid = Arc::new(FakeHidBus::with_devices(
        gate.clone(),
        vec![aura_device(fw, n_argb, 1)],
    ));
    let bulk = Arc::new(FakeBulkBus::new(gate.clone()));
    let fan = if with_fan { Some(FakeFan::new()) } else { None };
    let ene = if with_ene { Some(FakeEne::new()) } else { None };
    let source = TestSource::with_hw(parts, fan.clone(), ene.clone());
    let set = DeviceSet::attached(
        hid.clone(),
        bulk.clone(),
        Arc::new(clock.clone()),
        gate.clone(),
        apply_saved,
    )
    .with_manual_runners();
    let ctrl = match Controller::with_devices(ctrl_opts(&dir), source.clone(), set) {
        Ok(c) => c,
        Err(e) => panic!("tao controller: {} {}", e.name, e.message),
    };
    ctrl.set_picker(Arc::new(NoPicker));
    Harness {
        dir,
        clock,
        hid,
        bulk,
        fan,
        ene,
        source,
        ctrl,
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn call(ctrl: &Controller, name: &str, args: Value) -> Value {
    let a = args.as_array().cloned().unwrap_or_default();
    match ctrl.call(name, &a) {
        Ok(v) => v,
        Err(e) => panic!("{name} loi: {} {}", e.name, e.message),
    }
}

fn fan_ops(fan: &Option<Arc<FakeFan>>) -> Vec<Value> {
    fan.as_ref().map(|f| f.ops()).unwrap_or_default()
}

fn ene_ops(ene: &Option<Arc<FakeEne>>) -> Vec<Value> {
    ene.as_ref().map(|e| e.ops()).unwrap_or_default()
}

// ---------------------------------------------------------------- tests -----

#[test]
fn allow_flags_chi_forward_fan_va_ram_led() {
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::MbLed);
    assert!(write_allowed_kinds(&gate).is_empty(), "mb-led khong duoc chuyen");
    gate.allow(DeviceKind::Fan);
    assert_eq!(write_allowed_kinds(&gate), vec![DeviceKind::Fan]);
    gate.allow(DeviceKind::RamLed);
    assert_eq!(
        write_allowed_kinds(&gate),
        vec![DeviceKind::Fan, DeviceKind::RamLed]
    );
    gate.revoke(DeviceKind::Fan);
    assert_eq!(write_allowed_kinds(&gate), vec![DeviceKind::RamLed]);
}

#[test]
fn khong_co_co_thi_moi_api_moi_deu_khong_ghi_byte_nao() {
    let h = make_harness(
        "no-flags",
        &[],
        "AULA3-AR36-0106",
        5,
        true,
        true,
        TestSource::cpu_parts(55.0),
        false,
    );
    let calls: Vec<(&str, Value)> = vec![
        ("mb_led_apply", json!([])),
        ("mb_led_apply", json!(["g1"])),
        ("mb_led_all_off", json!([])),
        ("mb_led_identify", json!(["g1"])),
        ("mb_led_detect", json!([])),
        ("ram_led_info", json!([])),
        ("mb_fan_save", json!([{"channels": {"0": {"mode": "fixed", "fixed": 60}}}, false])),
        ("mb_fan_save", json!([{"channels": {"0": {"mode": "fixed", "fixed": 60}}}, true])),
        ("mb_fan_apply_all", json!([])),
        ("mb_fan_identify", json!([0])),
        ("mb_fan_redetect", json!([])),
        ("rescan_all", json!([])),
        ("poll", json!([])),
    ];
    for (name, args) in &calls {
        let _ = call(&h.ctrl, name, args.clone());
    }
    assert_eq!(hid_writes(&h.hid), 0, "HID co lenh ghi");
    assert_eq!(bulk_writes(&h.bulk), 0, "bulk co lenh ghi");
    assert_eq!(fan_ops(&h.fan).len(), 0, "fan co lenh");
    assert_eq!(ene_ops(&h.ene).len(), 0, "ene co lenh");
    let _ = fs::remove_dir_all(&h.dir);
}

#[test]
fn mo_mb_led_khong_lam_ram_hay_quat_ghi_duoc() {
    let h = make_harness(
        "mb-led-only",
        &[DeviceKind::MbLed],
        "AULA3-AR36-0106",
        5,
        true,
        true,
        TestSource::cpu_parts(55.0),
        false,
    );
    let _ = call(&h.ctrl, "ram_led_save", json!([{"enabled": true, "sync_mb": true}]));
    let _ = call(
        &h.ctrl,
        "mb_led_save",
        json!([{"sync": true, "all": {"mode": "Static", "color": "#00ff00"}}]),
    );
    let res = call(&h.ctrl, "mb_led_apply", json!([]));
    assert_eq!(res.get("ok").and_then(Value::as_bool), Some(true), "{res}");
    assert!(res.get("error").is_some(), "RAM phai bi khoa: {res}");
    assert!(hid_writes(&h.hid) > 0, "LED main phai ghi duoc");
    let ram = call(&h.ctrl, "ram_led_info", json!([]));
    assert_eq!(ram.get("ok").and_then(Value::as_bool), Some(false), "{ram}");
    let fan = call(&h.ctrl, "mb_fan_apply_all", json!([]));
    assert_eq!(fan.get("ok").and_then(Value::as_bool), Some(false), "{fan}");
    let fan2 = call(&h.ctrl, "mb_fan_identify", json!([0]));
    assert_eq!(fan2.get("ok").and_then(Value::as_bool), Some(false), "{fan2}");
    assert_eq!(fan_ops(&h.fan).len(), 0, "fan khong duoc gui lenh");
    assert_eq!(ene_ops(&h.ene).len(), 0, "RAM khong duoc gui lenh");
    let _ = fs::remove_dir_all(&h.dir);
}

#[test]
fn mb_led_apply_20_lan_lien_tiep_khong_treo() {
    for (tag, fw, should_run) in [
        ("apply20-auma", "AUMA0-E6K5", false),
        ("apply20-aula3", "AULA3-AR36-0106", true),
    ] {
        let h = make_harness(
            tag,
            &[DeviceKind::MbLed],
            fw,
            5,
            false,
            false,
            TestSource::cpu_parts(55.0),
            false,
        );
        let _ = call(&h.ctrl, "ram_led_save", json!([{"enabled": false}]));
        let _ = call(&h.ctrl, "mb_led_save", json!([{"sync": true}]));
        for i in 0..20 {
            let color = format!("#{:02x}00{:02x}", i * 10, 255 - i * 10);
            let _ = call(
                &h.ctrl,
                "mb_led_save",
                json!([{"all": {"mode": "Static", "color": color}}]),
            );
            let before = hid_writes(&h.hid);
            let res = call(&h.ctrl, "mb_led_apply", json!([]));
            assert_eq!(res.get("ok").and_then(Value::as_bool), Some(true), "lan {i}: {res}");
            assert!(
                hid_writes(&h.hid) > before,
                "lan {i}: LED main khong gui lenh moi"
            );
        }
        let t = call(&h.ctrl, "poll", json!([]));
        assert_eq!(
            t.get("mb_temp_led_running").and_then(Value::as_bool),
            Some(should_run),
            "{tag}: runner state"
        );
        assert_eq!(
            t.pointer("/status/mb_led/ok").and_then(Value::as_bool),
            Some(true),
            "{tag}: status LED main"
        );
        let _ = fs::remove_dir_all(&h.dir);
    }
}

#[test]
fn fan_save_chi_nhap_va_apply_moi_ghi() {
    let h = make_harness(
        "fan-save",
        &[DeviceKind::Fan],
        "AUMA0-E6K5",
        5,
        true,
        false,
        Value::Object(Map::new()),
        false,
    );
    let _ = call(
        &h.ctrl,
        "mb_fan_save",
        json!([{"channels": {"0": {"mode": "fixed", "fixed": 42}}}, false]),
    );
    assert_eq!(fan_ops(&h.fan).len(), 0, "luu nhap khong duoc cham quat");
    let applied = h.ctrl.applied_snapshot();
    assert_eq!(
        applied
            .pointer("/mb_fan/channels/0/mode")
            .and_then(Value::as_str),
        Some("bios"),
        "nhap chua duoc commit"
    );
    let _ = call(&h.ctrl, "mb_fan_save", json!([{}, true]));
    assert_eq!(fan_ops(&h.fan).len(), 0, "chua co vong runner thi chua ghi");
    let res = call(&h.ctrl, "mb_fan_apply_all", json!([]));
    assert_eq!(res.get("ok").and_then(Value::as_bool), Some(true));
    h.ctrl.step_runners(1);
    let ops = fan_ops(&h.fan);
    assert!(
        ops.iter().any(|o| {
            o.get("op").and_then(Value::as_str) == Some("fan_set_pwm")
                && o.get("pct").and_then(Value::as_f64) == Some(42.0)
        }),
        "quat phai duoc dat 42%: {ops:?}"
    );
    let t = call(&h.ctrl, "poll", json!([]));
    assert_eq!(
        t.pointer("/status/mb_fan/ok").and_then(Value::as_bool),
        Some(true),
        "status fan phai bao mo"
    );
    assert_eq!(
        t.get("fan_snap").and_then(Value::as_array).map(|a| a.len()),
        Some(1),
        "fan_snap phai co du lieu"
    );
    let _ = fs::remove_dir_all(&h.dir);
}

#[test]
fn fan_restore_on_exit_chi_tra_kenh_da_dung() {
    // restore_on_exit=true, co kenh da cham -> close co restore.
    let a = make_harness(
        "fan-restore-on",
        &[DeviceKind::Fan],
        "AUMA0-E6K5",
        5,
        true,
        false,
        Value::Object(Map::new()),
        false,
    );
    let _ = call(
        &a.ctrl,
        "mb_fan_save",
        json!([{"channels": {"0": {"mode": "fixed", "fixed": 55}}}, true]),
    );
    a.ctrl.step_runners(1);
    let _ = call(&a.ctrl, "mb_fan_apply_all", json!([]));
    a.ctrl.step_runners(1);
    a.fan.as_ref().map(|f| f.clear());
    a.ctrl.shutdown();
    let ops = fan_ops(&a.fan);
    assert!(
        ops.iter().any(|o| {
            o.get("op").and_then(Value::as_str) == Some("fan_close")
                && o.get("restore_bios").and_then(Value::as_bool) == Some(true)
        }),
        "phai tra BIOS kenh da dung: {ops:?}"
    );
    let _ = fs::remove_dir_all(&a.dir);

    // restore_on_exit=false -> khong restore.
    let b = make_harness(
        "fan-restore-off",
        &[DeviceKind::Fan],
        "AUMA0-E6K5",
        5,
        true,
        false,
        Value::Object(Map::new()),
        false,
    );
    let _ = call(
        &b.ctrl,
        "mb_fan_save",
        json!([{"restore_on_exit": false, "channels": {"0": {"mode": "fixed", "fixed": 55}}}, true]),
    );
    b.ctrl.step_runners(1);
    let _ = call(&b.ctrl, "mb_fan_apply_all", json!([]));
    b.ctrl.step_runners(1);
    if let Some(f) = &b.fan {
        f.clear();
    }
    b.ctrl.shutdown();
    let ops = fan_ops(&b.fan);
    assert!(
        !ops.iter().any(|o| {
            o.get("op").and_then(Value::as_str) == Some("fan_close")
                && o.get("restore_bios").and_then(Value::as_bool) == Some(true)
        }),
        "restore_on_exit=false khong duoc restore: {ops:?}"
    );
    let _ = fs::remove_dir_all(&b.dir);

    // Chua dung kenh nao -> khong gui restore.
    let c = make_harness(
        "fan-restore-empty",
        &[DeviceKind::Fan],
        "AUMA0-E6K5",
        5,
        true,
        false,
        Value::Object(Map::new()),
        false,
    );
    let _ = call(
        &c.ctrl,
        "mb_fan_save",
        json!([{"channels": {"0": {"mode": "bios"}}}, true]),
    );
    c.ctrl.shutdown();
    let ops = fan_ops(&c.fan);
    assert!(
        !ops.iter().any(|o| {
            o.get("op").and_then(Value::as_str) == Some("fan_close")
                && o.get("restore_bios").and_then(Value::as_bool) == Some(true)
        }),
        "chua dung kenh nao thi khong restore: {ops:?}"
    );
    let _ = fs::remove_dir_all(&c.dir);
}

#[test]
fn mat_nhiet_do_khong_lam_quat_cham_lai_hay_bom_dung() {
    let h = make_harness(
        "fan-no-temp",
        &[DeviceKind::Fan],
        "AUMA0-E6K5",
        5,
        true,
        false,
        TestSource::cpu_parts(50.0),
        false,
    );
    // Dat fixed 70 truoc.
    let _ = call(
        &h.ctrl,
        "mb_fan_save",
        json!([{"channels": {"0": {"mode": "fixed", "fixed": 70}}}, true]),
    );
    let _ = call(&h.ctrl, "mb_fan_apply_all", json!([]));
    h.ctrl.step_runners(1);
    assert_eq!(h.fan.as_ref().and_then(|f| f.pwm(0)), Some(70.0));
    // Doi sang bom curve, nhung doc nhiet loi/mat -> giu muc cu / san an toan.
    h.clock.advance(20.0);
    h.source.set_parts(json!({"lhm": "broken"}));
    let _ = call(
        &h.ctrl,
        "mb_fan_save",
        json!([{"channels": {"0": {
            "mode": "curve", "pump": true, "source": "cpu",
            "min_pct": 60, "points": [[30, 60], [80, 100]]
        }}}, true]),
    );
    if let Some(f) = &h.fan {
        f.clear();
    }
    h.ctrl.step_runners(1);
    let ops = fan_ops(&h.fan);
    let pwm = ops
        .iter()
        .filter(|o| o.get("op").and_then(Value::as_str) == Some("fan_set_pwm"))
        .filter_map(|o| o.get("pct").and_then(Value::as_f64))
        .next();
    assert!(
        pwm.map(|p| p >= 70.0).unwrap_or(true),
        "mat nhiet khong duoc giam toc/duy tri bơm: ops={ops:?}"
    );
    assert_ne!(h.fan.as_ref().and_then(|f| f.pwm(0)), Some(0.0));
    let _ = fs::remove_dir_all(&h.dir);
}

fn last_ene_color(ops: &[Value]) -> Option<[u8; 3]> {
    let last = ops
        .iter()
        .rev()
        .find(|o| o.get("op").and_then(Value::as_str) == Some("ene_write"))?;
    let writes = last.get("writes")?.as_array()?;
    let mut r = None;
    let mut g = None;
    let mut b = None;
    for w in writes {
        let reg = w.get(0)?.as_u64()?;
        let val = w.get(1)?.as_u64()? as u8;
        match reg {
            0x8160 => r = Some(val),
            0x8161 => b = Some(val),
            0x8162 => g = Some(val),
            _ => {}
        }
    }
    Some([r?, g?, b?])
}

fn last_aura_direct_color(bus: &FakeHidBus) -> Option<[u8; 3]> {
    let ops = bus.ops();
    for op in ops.iter().rev() {
        if let FakeOp::Write { data, .. } = op {
            if data.len() >= 8 && data.len() > 1 && data[1] == 0x40 {
                return Some([data[5], data[6], data[7]]);
            }
        }
    }
    None
}

#[test]
fn led_main_va_led_ram_doi_mau_cung_nhip() {
    let h = make_harness(
        "led-sync",
        &[DeviceKind::MbLed, DeviceKind::RamLed],
        "AULA3-AR36-0106",
        5,
        false,
        true,
        TestSource::cpu_parts(55.0),
        false,
    );
    let _ = call(
        &h.ctrl,
        "mb_led_save",
        json!([{
            "sync": true,
            "all": {"mode": "Theo nhiệt độ", "brightness": 100},
            "temp": {
                "source": "cpu", "t_low": 30.0, "t_high": 80.0,
                "colors": ["#0000ff", "#00ff00", "#ff0000"], "interval": 1.0,
                "smooth": 0.35, "alarm_flash": true
            }
        }]),
    );
    let _ = call(
        &h.ctrl,
        "ram_led_save",
        json!([{"enabled": true, "sync_mb": true, "speed": 1, "brightness": 100}]),
    );
    let res = call(&h.ctrl, "mb_led_apply", json!([]));
    assert_eq!(res.get("ok").and_then(Value::as_bool), Some(true), "{res}");
    let hid_before = hid_writes(&h.hid);
    let ene_before = ene_ops(&h.ene).len();
    h.ctrl.step_runners(1);
    let hid_after1 = hid_writes(&h.hid);
    let ene_after1 = ene_ops(&h.ene).len();
    assert!(hid_after1 > hid_before, "LED main phai doi mau");
    assert!(ene_after1 > ene_before, "LED RAM phai doi mau cung nhip");
    let color_main = last_aura_direct_color(&h.hid).expect("mau Direct");
    let color_ram = last_ene_color(&ene_ops(&h.ene)).expect("mau ENE");
    assert_eq!(color_main, color_ram, "LED RAM phai khop mau LED main");
    h.ctrl.step_runners(1);
    assert_eq!(hid_writes(&h.hid), hid_after1, "khong doi thi khong gui lai");
    assert_eq!(ene_ops(&h.ene).len(), ene_after1, "khong doi thi khong gui lai");
    // Doi nhiet -> ca hai doi cung vong.
    h.source.set_parts(TestSource::cpu_parts(75.0));
    h.clock.advance(1.0);
    h.ctrl.step_runners(1);
    assert!(hid_writes(&h.hid) > hid_after1);
    assert!(ene_ops(&h.ene).len() > ene_after1);
    let _ = fs::remove_dir_all(&h.dir);
}

#[test]
fn fan_identify_loi_ghi_giua_chung_van_tra_bios() {
    // FanRunner::identify (sua finally): set_pwm loi van phai goi set_bios/restore.
    use astryx_device::fan::{FanController, FanRunner};
    let fan = FakeFan::new();
    let ctrl = Arc::new(FanController::new(
        fan.clone() as Arc<dyn FanHardware>,
        Box::new(|_| {}),
    ));
    let clock = Arc::new(FakeClock::new(1_766_000_000.0, 0.0));
    let runner = FanRunner::new(
        ctrl.clone(),
        Box::new(|| json!({"channels": {"0": {"mode": "bios"}}})),
        Box::new(|| json!({})),
        Box::new(|_| {}),
        clock,
        None,
        None,
    );
    // Mo truoc de controller co trang thai mo.
    assert!(ctrl.open(false).is_ok());
    fan.fail_set_pwm(true);
    runner.identify(0, 75, 0.0);
    let ops = fan.ops();
    assert!(
        ops.iter().any(|o| {
            o.get("op").and_then(Value::as_str) == Some("fan_bios")
                && o.get("idx").and_then(Value::as_i64) == Some(0)
        }),
        "set_pwm loi van phai tra BIOS: {ops:?}"
    );
}

