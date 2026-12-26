//! Kiem thu ghi qua sidecar: `SensorHandle::request`, `SidecarFan`, `SidecarEne`
//! voi tien trinh phu gia (script Python) tren Linux.
#![cfg(unix)]

use astryx::sensors::{SensorClient, SensorHandle, SidecarEne, SidecarFan};
use astryx_device::fan::{FanChannel, FanError, FanHardware};
use astryx_device::io::{DeviceKind, WriteGate};
use astryx_device::ram_led::{EneBus, EneDevice, RamLedError};
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static SERIAL: AtomicU64 = AtomicU64::new(0);

struct WorkDir {
    path: PathBuf,
}

impl WorkDir {
    fn new(tag: &str) -> Self {
        let id = SERIAL.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "astryx_sensors_write_{}_{}_{}",
            tag,
            process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("tao thu muc tam");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    let content = format!("#!/usr/bin/env python3\n{body}\n");
    fs::write(&path, content).expect("ghi script gia");
    let mut perms = fs::metadata(&path).expect("metadata script").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&path, perms).expect("chmod script");
    path
}

fn wait_for<F: FnMut() -> bool>(timeout: Duration, mut cond: F) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if cond() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn read_lines(path: &Path) -> Vec<String> {
    fs::read_to_string(path)
        .map(|s| s.lines().map(|l| l.to_string()).collect())
        .unwrap_or_default()
}

/// Cho helper gia ready; giam sat tu khoi dong lai neu co loi tam thoi.
fn assert_ready(client: &SensorClient) {
    assert!(
        wait_for(Duration::from_secs(10), || client.ready()),
        "helper gia phai ready; error={:?}",
        client.error()
    );
}

/// Cac lenh da den helper, bo lenh `set` tu dong cua `SensorClient` va `quit`.
fn logged_cmds(dir: &Path) -> Vec<Value> {
    read_lines(&dir.join("cmds.log"))
        .iter()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| {
            !matches!(
                v.get("cmd").and_then(Value::as_str),
                Some("set") | Some("quit")
            )
        })
        .collect()
}

fn count_cmd(dir: &Path, name: &str) -> usize {
    logged_cmds(dir)
        .iter()
        .filter(|v| v.get("cmd").and_then(Value::as_str) == Some(name))
        .count()
}

fn strip_id(v: &Value) -> Value {
    let mut out = v.clone();
    if let Some(obj) = out.as_object_mut() {
        obj.remove("id");
    }
    out
}

/// Script ghi lai argv moi lan chay roi thoat ngay (de kiem tra tham so allow-write
/// o lan dau va sau khi khoi dong lai).
const ARGV_SCRIPT: &str = r#"
import sys, os, json

d = ""
for i, a in enumerate(sys.argv):
    if a == "--lhm" and i + 1 < len(sys.argv):
        d = sys.argv[i + 1]
if d:
    with open(os.path.join(d, "runs.log"), "a") as f:
        f.write(json.dumps(sys.argv) + "\n")
sys.exit(0)
"#;

/// Helper gia: log moi lenh vao `cmds.log`, tra loi theo giao thuc; cac tep
/// marker trong thu muc tam bat che do loi / fan_list open:false.
const SERVER_SCRIPT: &str = r#"
import sys, os, json

def arg_value(name):
    try:
        i = sys.argv.index(name)
    except ValueError:
        return ""
    if i + 1 < len(sys.argv):
        return sys.argv[i + 1]
    return ""

D = arg_value("--lhm")
LOG = os.path.join(D, "cmds.log")
RUNS = os.path.join(D, "runs.log")

with open(RUNS, "a") as f:
    f.write(json.dumps(sys.argv) + "\n")
with open(os.path.join(D, "pid"), "w") as f:
    f.write(str(os.getpid()))

def marker(name):
    return os.path.exists(os.path.join(D, name))

def emit(obj):
    sys.stdout.buffer.write((json.dumps(obj, ensure_ascii=False) + "\n").encode("utf-8"))
    sys.stdout.buffer.flush()

state = {"open": False, "touched": [], "last_hang": None}
CHANNELS = [
    {"id": "fan0", "idx": 0, "hw_name": "SuperIO", "rpm": 1200.5, "pwm": 40.0, "ctrl_mode": "software", "has_ctrl": True},
    {"id": "fan1", "idx": 1, "hw_name": "SuperIO", "rpm": 800.0, "pwm": 30.0, "ctrl_mode": "software", "has_ctrl": True},
    {"id": "fan2", "idx": 2, "hw_name": "SuperIO", "rpm": 0.0, "pwm": 0.0, "ctrl_mode": "none", "has_ctrl": False},
]

emit({"event": "ready", "ok": True})
emit({"event": "state", "state": {
    "ready": True, "error": None, "values": {},
    "ram": {"ago": None, "ms": 0.0, "interval": 10.0, "active": False},
    "storage": {"drives": [], "age": None, "read_ms": 0.0, "on": False},
    "superio": {"mb": None, "channels": []},
    "seq": {"cpu": 0, "ram": 0, "storage": 0},
}})

for line in sys.stdin:
    try:
        cmd = json.loads(line)
    except Exception:
        continue
    if not isinstance(cmd, dict):
        continue
    with open(LOG, "a") as f:
        f.write(json.dumps(cmd, ensure_ascii=False) + "\n")
    name = cmd.get("cmd")
    cid = cmd.get("id")
    if name == "set":
        emit({"id": cid, "ok": True})
    elif name == "quit":
        emit({"id": cid, "ok": True})
        break
    elif name == "ping":
        if state["last_hang"] is not None:
            emit({"id": state["last_hang"], "ok": False, "error": "Phản hồi muộn cho lệnh treo"})
            state["last_hang"] = None
        emit({"id": cid, "ok": True, "pong": True})
    elif name == "hang":
        state["last_hang"] = cid
    elif name == "exit_now":
        os._exit(3)
    elif name == "error":
        emit({"id": cid, "ok": False, "error": "Lỗi giả từ tiến trình phụ"})
    elif name == "fan_open":
        if marker("fail_fan_open"):
            emit({"id": cid, "ok": False, "error": "Lỗi giả mở quạt"})
        else:
            state["open"] = True
            state["touched"] = []
            emit({"id": cid, "ok": True, "name": "FakeFan", "count": 3})
    elif name == "fan_list":
        opened = bool(state["open"]) and not marker("fan_list_closed")
        emit({"id": cid, "ok": True, "open": opened, "channels": CHANNELS if opened else []})
    elif name == "fan_set_pwm":
        if cmd.get("idx") == 99:
            emit({"id": cid, "ok": False, "error": "Lỗi giả điều khiển quạt"})
        else:
            idx = cmd.get("idx")
            written = bool(state["open"]) and idx in (0, 1)
            if written:
                state["touched"].append(idx)
            emit({"id": cid, "ok": True, "written": written})
    elif name == "fan_bios":
        idx = cmd.get("idx")
        written = bool(state["open"]) and idx in (0, 1)
        if written:
            state["touched"].append(idx)
        emit({"id": cid, "ok": True, "written": written})
    elif name == "fan_restore":
        only = bool(cmd.get("only_touched"))
        restored = len(state["touched"]) if only else len(CHANNELS)
        state["touched"] = []
        emit({"id": cid, "ok": True, "restored": restored})
    elif name == "ene_detect":
        if marker("fail_ene_detect"):
            emit({"id": cid, "ok": False, "error": "Lỗi giả ene_detect"})
        else:
            emit({"id": cid, "ok": True, "devices": [
                {"bus_port": 0, "addr": 113, "name": "AUDA", "leds": 8},
                {"bus_port": 0, "addr": 115, "name": "AUMA", "leds": 4},
            ]})
    elif name == "ene_read":
        if marker("fail_ene_read"):
            emit({"id": cid, "ok": False, "error": "Lỗi giả ene_read"})
        else:
            regs = cmd.get("regs") or []
            vals = [(10 + i) % 256 for i in range(len(regs))]
            emit({"id": cid, "ok": True, "values": vals})
    elif name == "ene_write":
        if marker("fail_ene_write"):
            emit({"id": cid, "ok": False, "error": "Lỗi giả ene_write"})
        elif cmd.get("bus_port") == 9:
            emit({"id": cid, "ok": True, "count": 999})
        else:
            writes = cmd.get("writes") or []
            emit({"id": cid, "ok": True, "count": len(writes)})
    else:
        emit({"id": cid, "ok": False, "error": "Lệnh không hỗ trợ: " + str(name)})
"#;

fn allow_values(argv: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for pair in argv.windows(2) {
        if pair[0] == "--allow-write" {
            out.push(pair[1].clone());
        }
    }
    out
}

fn lhm_value(argv: &[String]) -> Option<String> {
    argv.windows(2)
        .find(|pair| pair[0] == "--lhm")
        .map(|pair| pair[1].clone())
}

#[test]
fn tham_so_allow_write_o_lan_dau_va_sau_khoi_dong_lai() {
    let dir = WorkDir::new("allow");
    let script = write_script(dir.path(), "fake.py", ARGV_SCRIPT);
    let mut client = SensorClient::spawn_with_allow(
        &script,
        Some(dir.path()),
        &[DeviceKind::Fan, DeviceKind::RamLed],
    )
    .expect("spawn");
    let runs = dir.path().join("runs.log");
    assert!(
        wait_for(Duration::from_secs(6), || read_lines(&runs).len() >= 2),
        "phai chay it nhat 2 lan (lan dau + khoi dong lai)"
    );
    let lines = read_lines(&runs);
    for line in lines.iter().take(2) {
        let argv: Vec<String> = serde_json::from_str(line).expect("argv json");
        assert_eq!(
            lhm_value(&argv).as_deref(),
            Some(dir.path().to_string_lossy().as_ref())
        );
        assert_eq!(
            allow_values(&argv),
            vec!["fan".to_string(), "ram-led".to_string()],
            "tham so allow-write phai giu nguyen moi lan chay: {argv:?}"
        );
    }

    // `spawn` thuong khong truyen --allow-write.
    let dir2 = WorkDir::new("allow_default");
    let script2 = write_script(dir2.path(), "fake.py", ARGV_SCRIPT);
    let mut client2 = SensorClient::spawn(&script2, Some(dir2.path())).expect("spawn2");
    let runs2 = dir2.path().join("runs.log");
    assert!(wait_for(Duration::from_secs(5), || {
        !read_lines(&runs2).is_empty()
    }));
    let argv: Vec<String> =
        serde_json::from_str(&read_lines(&runs2)[0]).expect("argv json");
    assert!(
        allow_values(&argv).is_empty(),
        "spawn khong duoc truyen --allow-write: {argv:?}"
    );

    client.stop();
    client2.stop();
}

#[test]
fn request_tra_ve_du_truong_loi_va_timeout() {
    let dir = WorkDir::new("request");
    let script = write_script(dir.path(), "fake.py", SERVER_SCRIPT);
    let mut client = SensorClient::spawn(&script, Some(dir.path())).expect("spawn");
    assert_ready(&client);
    let handle: SensorHandle = client.handle();
    assert!(wait_for(Duration::from_secs(3), || {
        read_lines(&dir.path().join("cmds.log"))
            .iter()
            .any(|l| l.contains("\"cmd\": \"set\""))
    }));

    let resp = handle
        .request(json!({"cmd": "ping"}), Duration::from_secs(3))
        .expect("ping");
    assert_eq!(resp.get("ok").and_then(Value::as_bool), Some(true));
    assert_eq!(resp.get("pong").and_then(Value::as_bool), Some(true));
    assert!(
        resp.get("id").and_then(Value::as_u64).is_some(),
        "phai tra ve id so day du: {resp}"
    );

    // id trong lenh gui di bi thay bang id so cua client.
    let resp = handle
        .request(json!({"cmd": "ping", "id": 999}), Duration::from_secs(3))
        .expect("ping id");
    assert_ne!(resp.get("id").and_then(Value::as_u64), Some(999));

    let err = handle
        .request(json!({"cmd": "error"}), Duration::from_secs(3))
        .unwrap_err();
    assert_eq!(err, "Lỗi giả từ tiến trình phụ");

    let t0 = Instant::now();
    let err = handle
        .request(json!({"cmd": "hang"}), Duration::from_millis(150))
        .unwrap_err();
    assert!(
        t0.elapsed() < Duration::from_secs(2),
        "timeout phai tra ve nhanh: {:?}",
        t0.elapsed()
    );
    assert!(err.contains("Hết thời gian"), "err={err}");

    // Phan hoi muon cho lenh treo (khong con pending) khong duoc lam hong lenh sau.
    let resp = handle
        .request(json!({"cmd": "ping"}), Duration::from_secs(3))
        .expect("ping sau timeout");
    assert_eq!(resp.get("pong").and_then(Value::as_bool), Some(true));

    let err = handle
        .request(json!("khong-phai-doi-tuong"), Duration::from_secs(1))
        .unwrap_err();
    assert!(err.contains("đối tượng"), "err={err}");
    client.stop();
}

#[test]
fn helper_chet_lam_hong_pending_va_khoi_dong_lai() {
    let dir = WorkDir::new("death");
    let script = write_script(dir.path(), "fake.py", SERVER_SCRIPT);
    let mut client = SensorClient::spawn(&script, Some(dir.path())).expect("spawn");
    assert_ready(&client);
    let handle = client.handle();

    let t0 = Instant::now();
    let err = handle
        .request(json!({"cmd": "exit_now"}), Duration::from_secs(5))
        .unwrap_err();
    assert!(
        t0.elapsed() < Duration::from_secs(2),
        "pending phai hong ngay khi helper chet: {:?}",
        t0.elapsed()
    );
    assert!(err.contains("Tiến trình phụ cảm biến"), "err={err}");

    assert!(
        wait_for(Duration::from_secs(6), || handle.restarts() >= 1),
        "phai ghi nhan khoi dong lai"
    );
    let resp = handle
        .request(json!({"cmd": "ping"}), Duration::from_secs(4))
        .expect("ping sau khoi dong lai");
    assert_eq!(resp.get("pong").and_then(Value::as_bool), Some(true));
    client.stop();
}

#[test]
fn cua_khoa_dong_khong_gui_lenh_nao() {
    let dir = WorkDir::new("closed");
    let script = write_script(dir.path(), "fake.py", SERVER_SCRIPT);
    let mut client = SensorClient::spawn_with_allow(
        &script,
        Some(dir.path()),
        &[DeviceKind::Fan, DeviceKind::RamLed],
    )
    .expect("spawn");
    assert_ready(&client);
    assert!(wait_for(Duration::from_secs(3), || {
        read_lines(&dir.path().join("cmds.log"))
            .iter()
            .any(|l| l.contains("\"cmd\": \"set\""))
    }));

    let gate = WriteGate::closed();
    let handle = client.handle();
    let fan = SidecarFan::new(handle.clone(), gate.clone()).with_timeout(Duration::from_millis(400));
    let ene = SidecarEne::new(handle.clone(), gate.clone()).with_timeout(Duration::from_millis(400));

    assert_eq!(
        fan.open(false).unwrap_err(),
        FanError::WriteLocked(DeviceKind::Fan)
    );
    assert_eq!(
        fan.snapshot().expect("chua mo thi snapshot rong"),
        Vec::<FanChannel>::new()
    );
    assert_eq!(
        fan.set_pwm(0, 50.0).unwrap_err(),
        FanError::WriteLocked(DeviceKind::Fan)
    );
    assert_eq!(
        fan.set_pwm(0, f64::NAN).unwrap_err(),
        FanError::WriteLocked(DeviceKind::Fan)
    );
    assert_eq!(
        fan.set_bios(0).unwrap_err(),
        FanError::WriteLocked(DeviceKind::Fan)
    );
    assert_eq!(
        fan.restore_all_bios(false).unwrap_err(),
        FanError::WriteLocked(DeviceKind::Fan)
    );
    assert_eq!(
        fan.restore_all_bios(true).unwrap_err(),
        FanError::WriteLocked(DeviceKind::Fan)
    );
    // close(false) khong gui lenh nao; close(true) luon muon gui fan_restore.
    assert!(fan.close(false).is_ok());
    assert_eq!(
        fan.close(true).unwrap_err(),
        FanError::WriteLocked(DeviceKind::Fan)
    );
    assert!(!fan.is_open());

    let dev = EneDevice {
        bus_port: 0,
        addr: 0x71,
        name: "AUDA".to_string(),
        leds: 8,
    };
    assert_eq!(
        ene.detect().unwrap_err(),
        RamLedError::WriteLocked(DeviceKind::RamLed)
    );
    assert_eq!(
        ene.read_regs(&dev, &[0x1000]).unwrap_err(),
        RamLedError::WriteLocked(DeviceKind::RamLed)
    );
    assert_eq!(
        ene.read_regs(&dev, &[]).unwrap_err(),
        RamLedError::WriteLocked(DeviceKind::RamLed)
    );
    assert_eq!(
        ene.write_regs(&dev, &[(0x1000, 1)]).unwrap_err(),
        RamLedError::WriteLocked(DeviceKind::RamLed)
    );
    assert_eq!(
        ene.write_regs(&dev, &[(0x80A0, 0xAA)]).unwrap_err(),
        RamLedError::WriteLocked(DeviceKind::RamLed)
    );

    std::thread::sleep(Duration::from_millis(200));
    assert!(
        logged_cmds(dir.path()).is_empty(),
        "khoa dong khong duoc gui lenh nao: {:?}",
        logged_cmds(dir.path())
    );
    client.stop();
}

#[test]
fn fan_gui_dung_lenh_va_parse_phan_hoi() {
    let dir = WorkDir::new("fan");
    let script = write_script(dir.path(), "fake.py", SERVER_SCRIPT);
    let mut client =
        SensorClient::spawn_with_allow(&script, Some(dir.path()), &[DeviceKind::Fan])
            .expect("spawn");
    assert_ready(&client);
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::Fan);
    let fan = SidecarFan::new(client.handle(), gate.clone()).with_timeout(Duration::from_secs(3));

    let (name, count) = fan.open(true).expect("fan_open");
    assert_eq!(name, "FakeFan");
    assert_eq!(count, 3);
    assert!(fan.is_open());
    assert_eq!(fan.chip_name(), "FakeFan");

    let channels = fan.snapshot().expect("fan_list");
    assert_eq!(channels.len(), 3);
    assert_eq!(
        channels[0],
        FanChannel {
            id: "fan0".to_string(),
            idx: 0,
            hw_name: "SuperIO".to_string(),
            rpm: 1200.5,
            pwm: 40.0,
            ctrl_mode: "software".to_string(),
            has_ctrl: true,
        }
    );
    assert_eq!(channels[1].idx, 1);
    assert_eq!(channels[1].rpm, 800.0);
    assert!(!channels[2].has_ctrl);
    assert_eq!(channels[2].rpm, 0.0);

    assert!(fan.set_pwm(0, 42.5).expect("set_pwm"));
    assert!(fan.set_pwm(0, 150.0).expect("clamp cao"));
    assert!(fan.set_pwm(0, -7.0).expect("clamp thap"));
    assert!(!fan.set_pwm(2, 50.0).expect("kenh khong co ctrl"));
    assert!(fan.set_bios(1).expect("fan_bios"));
    assert!(fan.restore_all_bios(true).is_ok());
    assert!(fan.restore_all_bios(false).is_ok());
    fan.close(true).expect("close restore");
    assert!(!fan.is_open());
    assert_eq!(fan.chip_name(), "");
    assert!(fan.close(false).is_ok());
    assert_eq!(fan.snapshot().expect("snapshot sau close"), Vec::new());

    // Gia tri khong huu han bi tu choi truoc khi gui lenh.
    let before = logged_cmds(dir.path()).len();
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let err = fan.set_pwm(0, bad).unwrap_err();
        assert!(matches!(err, FanError::Message(_)), "err={err:?}");
    }
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(logged_cmds(dir.path()).len(), before);

    let cmds: Vec<Value> = logged_cmds(dir.path()).iter().map(strip_id).collect();
    assert_eq!(
        cmds,
        vec![
            json!({"cmd": "fan_open", "reprobe": true}),
            json!({"cmd": "fan_list"}),
            json!({"cmd": "fan_set_pwm", "idx": 0, "pct": 42.5}),
            json!({"cmd": "fan_set_pwm", "idx": 0, "pct": 100.0}),
            json!({"cmd": "fan_set_pwm", "idx": 0, "pct": 0.0}),
            json!({"cmd": "fan_set_pwm", "idx": 2, "pct": 50.0}),
            json!({"cmd": "fan_bios", "idx": 1}),
            json!({"cmd": "fan_restore", "only_touched": true}),
            json!({"cmd": "fan_restore", "only_touched": false}),
            json!({"cmd": "fan_restore", "only_touched": true}),
        ]
    );
    client.stop();
}

#[test]
fn fan_list_open_false_va_khoa_dong_sau_khi_mo() {
    let dir = WorkDir::new("fan_closed");
    let script = write_script(dir.path(), "fake.py", SERVER_SCRIPT);
    let mut client =
        SensorClient::spawn_with_allow(&script, Some(dir.path()), &[DeviceKind::Fan])
            .expect("spawn");
    assert_ready(&client);
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::Fan);
    let fan = SidecarFan::new(client.handle(), gate.clone()).with_timeout(Duration::from_secs(3));
    assert!(fan.open(false).is_ok());
    assert!(fan.is_open());

    // Helper bao open:false -> coi nhu da dong, tra rong va xoa trang thai mo.
    fs::write(dir.path().join("fan_list_closed"), "").expect("marker");
    assert_eq!(fan.snapshot().expect("fan_list open false"), Vec::new());
    assert!(!fan.is_open());
    let _ = fs::remove_file(dir.path().join("fan_list_closed"));
    let list_before = count_cmd(dir.path(), "fan_list");
    assert_eq!(fan.snapshot().expect("khong mo thi khong gui"), Vec::new());
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(count_cmd(dir.path(), "fan_list"), list_before);

    // Mo lai roi khoa ghi: cac lenh co lenh gui deu bi WriteLocked, khong gui gi;
    // close(true) bao WriteLocked nhung van xoa trang thai mo cuc bo.
    assert!(fan.open(false).is_ok());
    gate.revoke(DeviceKind::Fan);
    assert_eq!(
        fan.snapshot().unwrap_err(),
        FanError::WriteLocked(DeviceKind::Fan)
    );
    assert_eq!(
        fan.set_pwm(0, 10.0).unwrap_err(),
        FanError::WriteLocked(DeviceKind::Fan)
    );
    assert_eq!(
        fan.set_bios(0).unwrap_err(),
        FanError::WriteLocked(DeviceKind::Fan)
    );
    assert_eq!(
        fan.restore_all_bios(true).unwrap_err(),
        FanError::WriteLocked(DeviceKind::Fan)
    );
    let restores_before = count_cmd(dir.path(), "fan_restore");
    assert_eq!(
        fan.close(true).unwrap_err(),
        FanError::WriteLocked(DeviceKind::Fan)
    );
    assert!(!fan.is_open());
    assert!(fan.close(false).is_ok(), "close(false) khong gui lenh nao");
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(count_cmd(dir.path(), "fan_restore"), restores_before);
    assert_eq!(count_cmd(dir.path(), "fan_open"), 2);
    assert_eq!(count_cmd(dir.path(), "fan_list"), 1);
    client.stop();
}

#[test]
fn ene_gui_dung_lenh_va_parse_phan_hoi() {
    let dir = WorkDir::new("ene");
    let script = write_script(dir.path(), "fake.py", SERVER_SCRIPT);
    let mut client =
        SensorClient::spawn_with_allow(&script, Some(dir.path()), &[DeviceKind::RamLed])
            .expect("spawn");
    assert_ready(&client);
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::RamLed);
    let ene = SidecarEne::new(client.handle(), gate.clone()).with_timeout(Duration::from_secs(3));

    let devices = ene.detect().expect("ene_detect");
    assert_eq!(
        devices,
        vec![
            EneDevice {
                bus_port: 0,
                addr: 0x71,
                name: "AUDA".to_string(),
                leds: 8,
            },
            EneDevice {
                bus_port: 0,
                addr: 0x73,
                name: "AUMA".to_string(),
                leds: 4,
            },
        ]
    );
    let d0 = &devices[0];
    let d1 = &devices[1];
    let values = ene.read_regs(d0, &[0x1000, 0x1001]).expect("ene_read");
    assert_eq!(values, vec![10, 11]);
    ene.write_regs(d0, &[(0x1000, 0x01), (0x1001, 0xFF)])
        .expect("ene_write");
    ene.write_regs(d1, &[(0x80A0, 0x55)])
        .expect("0x80A0 voi gia tri khac 0xAA duoc phep");

    // Helper tra count lech -> loi ro rang.
    let bad = EneDevice {
        bus_port: 9,
        addr: 0x71,
        name: "AUDA".to_string(),
        leds: 8,
    };
    let err = ene.write_regs(&bad, &[(0x1000, 1)]).unwrap_err();
    assert!(
        matches!(&err, RamLedError::Message(m) if m.contains("không khớp")),
        "err={err:?}"
    );

    let cmds: Vec<Value> = logged_cmds(dir.path()).iter().map(strip_id).collect();
    assert_eq!(
        cmds,
        vec![
            json!({"cmd": "ene_detect"}),
            json!({"cmd": "ene_read", "bus_port": 0, "addr": 113, "regs": [4096, 4097]}),
            json!({
                "cmd": "ene_write", "bus_port": 0, "addr": 113,
                "writes": [[4096, 1], [4097, 255]]
            }),
            json!({"cmd": "ene_write", "bus_port": 0, "addr": 115, "writes": [[32928, 85]]}),
            json!({"cmd": "ene_write", "bus_port": 9, "addr": 113, "writes": [[4096, 1]]}),
        ]
    );
    client.stop();
}

#[test]
fn ene_kiem_tra_du_lieu_truoc_khi_gui() {
    let dir = WorkDir::new("ene_validate");
    let script = write_script(dir.path(), "fake.py", SERVER_SCRIPT);
    let mut client =
        SensorClient::spawn_with_allow(&script, Some(dir.path()), &[DeviceKind::RamLed])
            .expect("spawn");
    assert_ready(&client);
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::RamLed);
    let ene = SidecarEne::new(client.handle(), gate).with_timeout(Duration::from_millis(500));
    let good = EneDevice {
        bus_port: 0,
        addr: 0x71,
        name: "AUDA".to_string(),
        leds: 8,
    };
    let bad_addr = EneDevice {
        bus_port: 0,
        addr: 0x72,
        name: "AUDA".to_string(),
        leds: 8,
    };
    let before = logged_cmds(dir.path()).len();
    let errors: Vec<RamLedError> = vec![
        ene.read_regs(&bad_addr, &[0x1000]).unwrap_err(),
        ene.write_regs(&bad_addr, &[(0x1000, 1)]).unwrap_err(),
        ene.read_regs(&good, &[]).unwrap_err(),
        ene.write_regs(&good, &[]).unwrap_err(),
        ene.read_regs(&good, &vec![0x1000u16; 257]).unwrap_err(),
        ene.write_regs(&good, &vec![(0x1000u16, 1u8); 1025]).unwrap_err(),
        ene.write_regs(&good, &[(0x80A0, 0xAA)]).unwrap_err(),
        ene.write_regs(&good, &[(0x1000, 1), (0x80A0, 0xAA), (0x1001, 2)]).unwrap_err(),
    ];
    for err in &errors {
        assert!(matches!(err, RamLedError::Message(_)), "err={err:?}");
    }
    assert!(
        matches!(&errors[0], RamLedError::Message(m) if m.contains("0x71") || m.contains("0x73")),
        "loi dia chi phai ro rang: {:?}",
        errors[0]
    );
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(
        logged_cmds(dir.path()).len(),
        before,
        "du lieu sai khong duoc gui lenh nao"
    );
    client.stop();
}

#[test]
fn loi_tu_helper_duoc_anh_xa_thanh_message() {
    let dir = WorkDir::new("errors");
    let script = write_script(dir.path(), "fake.py", SERVER_SCRIPT);
    let mut client = SensorClient::spawn_with_allow(
        &script,
        Some(dir.path()),
        &[DeviceKind::Fan, DeviceKind::RamLed],
    )
    .expect("spawn");
    assert_ready(&client);
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::Fan);
    gate.allow(DeviceKind::RamLed);
    let handle = client.handle();
    let fan = SidecarFan::new(handle.clone(), gate.clone()).with_timeout(Duration::from_millis(600));
    let ene = SidecarEne::new(handle.clone(), gate.clone()).with_timeout(Duration::from_millis(600));

    fs::write(dir.path().join("fail_fan_open"), "").expect("marker");
    let err = fan.open(false).unwrap_err();
    assert!(
        matches!(&err, FanError::Message(m) if m == "Lỗi giả mở quạt"),
        "err={err:?}"
    );
    assert!(!fan.is_open());
    let _ = fs::remove_file(dir.path().join("fail_fan_open"));
    assert!(fan.open(false).is_ok());

    let err = fan.set_pwm(99, 10.0).unwrap_err();
    assert!(
        matches!(&err, FanError::Message(m) if m.contains("Lỗi giả điều khiển quạt")),
        "err={err:?}"
    );

    let dev = EneDevice {
        bus_port: 0,
        addr: 0x71,
        name: "AUDA".to_string(),
        leds: 8,
    };
    fs::write(dir.path().join("fail_ene_detect"), "").expect("marker");
    let err = ene.detect().unwrap_err();
    assert!(
        matches!(&err, RamLedError::Message(m) if m.contains("Lỗi giả ene_detect")),
        "err={err:?}"
    );
    let _ = fs::remove_file(dir.path().join("fail_ene_detect"));
    fs::write(dir.path().join("fail_ene_read"), "").expect("marker");
    let err = ene.read_regs(&dev, &[0x1000]).unwrap_err();
    assert!(
        matches!(&err, RamLedError::Message(m) if m.contains("Lỗi giả ene_read")),
        "err={err:?}"
    );
    let _ = fs::remove_file(dir.path().join("fail_ene_read"));
    fs::write(dir.path().join("fail_ene_write"), "").expect("marker");
    let err = ene.write_regs(&dev, &[(0x1000, 1)]).unwrap_err();
    assert!(
        matches!(&err, RamLedError::Message(m) if m.contains("Lỗi giả ene_write")),
        "err={err:?}"
    );
    let _ = fs::remove_file(dir.path().join("fail_ene_write"));
    assert!(ene.write_regs(&dev, &[(0x1000, 1)]).is_ok());

    // Timeout cung duoc anh xa ro rang.
    let t0 = Instant::now();
    let err = handle
        .request(json!({"cmd": "hang"}), Duration::from_millis(120))
        .unwrap_err();
    assert!(t0.elapsed() < Duration::from_secs(2));
    assert!(err.contains("Hết thời gian"), "err={err}");
    client.stop();
}

#[test]
fn helper_khoi_dong_lai_lam_fan_is_open_false() {
    let dir = WorkDir::new("fan_restart");
    let script = write_script(dir.path(), "fake.py", SERVER_SCRIPT);
    let mut client =
        SensorClient::spawn_with_allow(&script, Some(dir.path()), &[DeviceKind::Fan])
            .expect("spawn");
    assert_ready(&client);
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::Fan);
    let fan = SidecarFan::new(client.handle(), gate.clone()).with_timeout(Duration::from_secs(4));
    assert!(fan.open(false).is_ok());
    assert!(fan.is_open());

    let err = client
        .handle()
        .request(json!({"cmd": "exit_now"}), Duration::from_secs(3))
        .unwrap_err();
    assert!(err.contains("Tiến trình phụ cảm biến"), "err={err}");
    assert!(wait_for(Duration::from_secs(6), || {
        client.handle().restarts() >= 1
    }));
    assert!(!fan.is_open(), "helper khoi dong lai thi is_open phai false");
    assert_eq!(fan.chip_name(), "");

    let list_before = count_cmd(dir.path(), "fan_list");
    assert_eq!(fan.snapshot().expect("snapshot sau restart"), Vec::new());
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(
        count_cmd(dir.path(), "fan_list"),
        list_before,
        "is_open false thi snapshot khong gui fan_list"
    );

    assert!(fan.open(false).is_ok(), "phai mo lai duoc sau restart");
    assert!(fan.is_open());
    let opens: Vec<Value> = logged_cmds(dir.path())
        .iter()
        .filter(|v| v.get("cmd").and_then(Value::as_str) == Some("fan_open"))
        .map(strip_id)
        .collect();
    assert_eq!(
        opens,
        vec![
            json!({"cmd": "fan_open", "reprobe": false}),
            json!({"cmd": "fan_open", "reprobe": false}),
        ]
    );
    assert_eq!(client.handle().restarts(), 1);
    client.stop();
}
