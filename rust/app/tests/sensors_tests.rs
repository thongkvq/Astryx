//! Kiem thu `SensorClient` voi tien trinh phu gia (script Python) tren Linux.
#![cfg(unix)]

use astryx::sensors::{SensorClient, RAM_HISTORY_LEN, STORAGE_HISTORY_LEN};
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
            "astryx_sensors_{}_{}_{}",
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

fn read_pid(path: &Path) -> i32 {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or(0)
}

fn pid_alive(pid: i32) -> bool {
    pid > 0 && Path::new(&format!("/proc/{pid}")).exists()
}

const NORMAL_SCRIPT: &str = r#"
import sys, os, json
D = sys.argv[2]
LOG = os.path.join(D, "cmds.log")
with open(os.path.join(D, "pid"), "w") as f:
    f.write(str(os.getpid()))

def emit(obj):
    data = json.dumps(obj, ensure_ascii=False) + "\n"
    sys.stdout.buffer.write(data.encode("utf-8"))
    sys.stdout.buffer.flush()

def state(ram_active=False, ram_ago=0.5):
    return {
        "ready": True,
        "error": None,
        "values": {
            "CPU / Package Power": [95.5, "W"],
            "CPU / Clock": [4200.0, "MHz"],
            "CPU / Core (Tctl/Tdie)": [62.5, "\u00b0C"],
            "RAM / DIMM 0": [41.25, "\u00b0C"],
            "RAM / Load": [33.0, "%"],
            "SSD / NVMe 1": [45.0, "\u00b0C"],
        },
        "ram": {"ago": ram_ago, "ms": 12.5, "interval": 10.0, "active": ram_active},
        "storage": {
            "drives": [{
                "id": "nvme0", "name": "NVMe 1", "idx": 0, "kind": "NVMe",
                "temp": 45.0, "health": 99.0, "spare": 100.0, "used_pct": 10.0,
                "written_gb": 1.5, "read_gb": 2.5, "r_bps": 0.0, "w_bps": 0.0,
                "activity": 1.0,
            }],
            "age": 0.0, "read_ms": 5.5, "on": True,
        },
        "superio": {
            "mb": "ASUS X870E",
            "channels": [{"idx": 0, "name": "CPU Fan", "rpm": 900.0, "pct": 40.0}],
        },
        "seq": {"cpu": 1, "ram": 1, "storage": 1},
    }

emit({"event": "ready", "ok": True, "cpus": 1, "mems": 1, "superio": True})
emit({"event": "state", "state": state()})

for line in sys.stdin:
    try:
        cmd = json.loads(line)
    except Exception:
        continue
    with open(LOG, "a") as f:
        f.write(json.dumps(cmd, sort_keys=True) + "\n")
    if cmd.get("cmd") == "set":
        emit({"id": cmd.get("id"), "ok": True})
        if cmd.get("ram_active") is True:
            emit({"event": "state", "state": state(ram_active=True, ram_ago=0.0)})
    elif cmd.get("cmd") == "storage_once":
        emit({"id": cmd.get("id"), "ok": True, "done": True})
        s = state()
        s["storage"]["read_ms"] = 6.0
        s["seq"]["storage"] = 2
        s["storage"]["drives"][0]["temp"] = 46.5
        s["values"]["SSD / NVMe 1"] = [46.5, "\u00b0C"]
        emit({"event": "state", "state": s})
    elif cmd.get("cmd") == "reprobe":
        s = state()
        s["superio"]["mb"] = "ASUS X870E Rev 2"
        emit({"id": cmd.get("id"), "ok": True})
        emit({"event": "state", "state": s})
    elif cmd.get("cmd") == "quit":
        emit({"id": cmd.get("id"), "ok": True})
        break
"#;

#[test]
fn du_lieu_thuong_lenh_va_dung() {
    let dir = WorkDir::new("normal");
    let script = write_script(dir.path(), "fake.py", NORMAL_SCRIPT);
    let mut client = SensorClient::spawn(&script, Some(dir.path())).expect("spawn");
    assert!(client.wait_ready(Duration::from_secs(5)), "tien trinh phu phai ready");
    assert!(
        wait_for(Duration::from_secs(5), || !client.read().is_empty()),
        "phai nhan duoc values"
    );

    let values = client.read();
    assert_eq!(
        values.get("CPU / Package Power").map(|v| v.value),
        Some(95.5)
    );
    assert_eq!(
        values.get("RAM / DIMM 0").map(|v| v.unit.as_str()),
        Some("\u{00B0}C")
    );
    assert_eq!(values.get("RAM / Load").map(|v| v.value), Some(33.0));

    let ram = client.ram_snapshot();
    assert_eq!(ram.sticks.len(), 1);
    let stick = &ram.sticks[0];
    assert_eq!(stick.name, "DIMM 0");
    assert_eq!(stick.temp, 41.25);
    assert_eq!(stick.max, 41.25);
    assert_eq!(stick.hist, vec![41.2]);
    assert_eq!(ram.load, Some(33.0));
    assert_eq!(ram.ms, 12.5);
    assert_eq!(ram.interval, 10.0);
    assert!(!ram.active);
    assert!(ram.ago.map(|a| a >= 0.5).unwrap_or(false));

    let storage = client.storage_snapshot(true);
    assert_eq!(storage.drives.len(), 1);
    let drive = &storage.drives[0];
    assert_eq!(drive.id, "nvme0");
    assert_eq!(drive.kind, "NVMe");
    assert_eq!(drive.temp, Some(45.0));
    assert_eq!(drive.health, Some(99.0));
    assert_eq!(drive.max, Some(45.0));
    assert_eq!(drive.hist.as_deref(), Some(&[45.0][..]));
    assert!(storage.on);
    assert!(client.storage_snapshot(false).drives[0].hist.is_none());

    let sio = client.superio();
    assert_eq!(sio.mb.as_deref(), Some("ASUS X870E"));
    assert_eq!(sio.channels.len(), 1);
    assert_eq!(sio.channels[0].idx, 0);
    assert_eq!(sio.channels[0].rpm, 900.0);
    assert_eq!(sio.channels[0].pct, 40.0);

    let age1 = client.state_age().unwrap_or(0.0);
    std::thread::sleep(Duration::from_millis(120));
    assert!(
        client.state_age().unwrap_or(0.0) > age1,
        "tuoi anh chup phai tang"
    );

    client.set_ram_active(true);
    assert!(client.ram_active());
    assert!(wait_for(Duration::from_secs(3), || {
        client.ram_snapshot().active
    }));
    client.set_storage(4.0);
    assert_eq!(client.storage_interval(), 4.0);
    client.read_storage_once();
    assert!(wait_for(Duration::from_secs(3), || {
        client.storage_snapshot(false).read_ms == 6.0
    }));
    client.reprobe_superio();
    assert!(wait_for(Duration::from_secs(3), || {
        client.superio().mb.as_deref() == Some("ASUS X870E Rev 2")
    }));

    let log = dir.path().join("cmds.log");
    assert!(wait_for(Duration::from_secs(3), || {
        read_lines(&log)
            .iter()
            .any(|l| l.contains("\"ram_active\": true"))
    }));
    assert!(read_lines(&log)
        .iter()
        .any(|l| l.contains("\"storage_interval\": 4.0")));
    assert!(read_lines(&log)
        .iter()
        .any(|l| l.contains("\"cmd\": \"storage_once\"")));
    assert!(read_lines(&log)
        .iter()
        .any(|l| l.contains("\"cmd\": \"reprobe\"")));

    let pid = read_pid(&dir.path().join("pid"));
    let t0 = Instant::now();
    client.stop();
    assert!(
        t0.elapsed() <= Duration::from_secs(2),
        "stop qua 2 giay: {:?}",
        t0.elapsed()
    );
    assert!(
        wait_for(Duration::from_secs(2), || !pid_alive(pid)),
        "tien trinh phu phai da thoat"
    );
}

const BAD_LINES_SCRIPT: &str = r#"
import sys, json

def emit(obj):
    sys.stdout.buffer.write((json.dumps(obj, ensure_ascii=False) + "\n").encode("utf-8"))
    sys.stdout.buffer.flush()

emit({"event": "ready", "ok": True})
sys.stdout.buffer.write(b"not json\n\n")
sys.stdout.buffer.write(b'{"event": "state", "state": {"ready": true}}\n')
sys.stdout.buffer.write(b'{"event": "state", "state": {"values": {"CPU / X": [1.0, "\xff"]}}}\n')
sys.stdout.buffer.flush()
emit({"event": "unknown", "x": 1})
emit({"event": "state", "state": {
    "ready": True, "error": None,
    "values": {"CPU / Load": [17.0, "%"]},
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
    if cmd.get("cmd") == "quit":
        emit({"id": cmd.get("id"), "ok": True})
        break
"#;

#[test]
fn dong_hong_bi_bo_qua_va_dem() {
    let dir = WorkDir::new("bad");
    let script = write_script(dir.path(), "fake.py", BAD_LINES_SCRIPT);
    let mut client = SensorClient::spawn(&script, Some(dir.path())).expect("spawn");
    assert!(client.wait_ready(Duration::from_secs(5)));
    assert!(wait_for(Duration::from_secs(5), || {
        client.read().get("CPU / Load").map(|v| v.value) == Some(17.0)
    }));
    assert!(wait_for(Duration::from_secs(5), || client.bad_lines() == 3));
    assert_eq!(client.bad_lines(), 3);
    assert_eq!(client.restarts(), 0);
    client.stop();
}

const DIE_SCRIPT: &str = r#"
import sys, os, json, time
D = sys.argv[2]
with open(os.path.join(D, "runs"), "a") as f:
    f.write(str(time.monotonic()) + "\n")
with open(os.path.join(D, "pids"), "a") as f:
    f.write(str(os.getpid()) + "\n")

def emit(obj):
    sys.stdout.buffer.write((json.dumps(obj) + "\n").encode("utf-8"))
    sys.stdout.buffer.flush()

emit({"event": "ready", "ok": True})
emit({"event": "state", "state": {
    "ready": True, "error": None,
    "values": {"CPU / Load": [5.0, "%"]},
    "ram": {"ago": None, "ms": 0.0, "interval": 10.0, "active": False},
    "storage": {"drives": [], "age": None, "read_ms": 0.0, "on": False},
    "superio": {"mb": None, "channels": []},
    "seq": {"cpu": 1, "ram": 0, "storage": 0},
}})
sys.exit(0)
"#;

#[test]
fn tien_trinh_chet_duoc_khoi_dong_lai() {
    let dir = WorkDir::new("die");
    let script = write_script(dir.path(), "fake.py", DIE_SCRIPT);
    let mut client = SensorClient::spawn(&script, Some(dir.path())).expect("spawn");
    let runs = dir.path().join("runs");
    assert!(
        wait_for(Duration::from_secs(8), || read_lines(&runs).len() >= 2),
        "phai khoi dong lai sau khi chet"
    );
    assert!(wait_for(Duration::from_secs(3), || client.restarts() >= 1));
    assert!(client
        .read()
        .get("CPU / Load")
        .map(|v| v.value == 5.0)
        .unwrap_or(false));

    let t0 = Instant::now();
    client.stop();
    assert!(
        t0.elapsed() <= Duration::from_secs(2),
        "stop qua 2 giay: {:?}",
        t0.elapsed()
    );
    let pids: Vec<i32> = read_lines(&dir.path().join("pids"))
        .iter()
        .filter_map(|s| s.trim().parse::<i32>().ok())
        .collect();
    assert!(!pids.is_empty());
    assert!(
        wait_for(Duration::from_secs(2), || {
            pids.iter().all(|pid| !pid_alive(*pid))
        }),
        "khong duoc de lai tien trinh con"
    );
}

const EXIT_SCRIPT: &str = r#"
import sys, os, time
D = sys.argv[2]
with open(os.path.join(D, "runs"), "a") as f:
    f.write(str(time.monotonic()) + "\n")
sys.exit(0)
"#;

#[test]
fn thoi_gian_cho_tang_dan() {
    let dir = WorkDir::new("backoff");
    let script = write_script(dir.path(), "fake.py", EXIT_SCRIPT);
    let mut client = SensorClient::spawn(&script, Some(dir.path())).expect("spawn");
    let runs = dir.path().join("runs");
    assert!(
        wait_for(Duration::from_secs(9), || read_lines(&runs).len() >= 3),
        "phai chay lai vai lan"
    );
    let times: Vec<f64> = read_lines(&runs)
        .iter()
        .filter_map(|s| s.trim().parse::<f64>().ok())
        .collect();
    assert!(times.len() >= 3, "can it nhat 3 lan chay");
    let gap1 = times[1] - times[0];
    let gap2 = times[2] - times[1];
    assert!(gap1 >= 0.7, "cho lan 1 phai ~1s, gap1={gap1}");
    assert!(gap2 >= 1.6, "cho lan 2 phai ~2s, gap2={gap2}");
    assert!(client.restarts() >= 2);

    let t0 = Instant::now();
    client.stop();
    assert!(
        t0.elapsed() <= Duration::from_secs(2),
        "stop khi dang cho phai duoi 2 giay: {:?}",
        t0.elapsed()
    );
    assert!(wait_for(Duration::from_secs(2), || {
        read_lines(&dir.path().join("runs"))
            .iter()
            .filter_map(|s| s.trim().parse::<f64>().ok())
            .count()
            <= 4
    }));
}

const HUNG_SCRIPT: &str = r#"
import sys, os, json, time
D = sys.argv[2]
with open(os.path.join(D, "pid"), "w") as f:
    f.write(str(os.getpid()))

def emit(obj):
    sys.stdout.buffer.write((json.dumps(obj) + "\n").encode("utf-8"))
    sys.stdout.buffer.flush()

emit({"event": "ready", "ok": True})
emit({"event": "state", "state": {
    "ready": True, "error": None,
    "values": {"CPU / Load": [9.0, "%"]},
    "ram": {"ago": None, "ms": 0.0, "interval": 10.0, "active": False},
    "storage": {"drives": [], "age": None, "read_ms": 0.0, "on": False},
    "superio": {"mb": None, "channels": []},
    "seq": {"cpu": 1, "ram": 0, "storage": 0},
}})
while True:
    time.sleep(1)
"#;

#[test]
fn tien_trinh_do_khong_treo_va_dung_dung_han() {
    let dir = WorkDir::new("hung");
    let script = write_script(dir.path(), "fake.py", HUNG_SCRIPT);
    let mut client = SensorClient::spawn(&script, Some(dir.path())).expect("spawn");
    assert!(client.wait_ready(Duration::from_secs(5)));
    assert!(wait_for(Duration::from_secs(5), || {
        client.read().get("CPU / Load").map(|v| v.value) == Some(9.0)
    }));
    let pid = read_pid(&dir.path().join("pid"));
    assert!(pid_alive(pid), "tien trinh gia phai dang song");

    // Tien trinh phu do (khong doc stdin): cac loi goi phai tra ve ngay.
    let t0 = Instant::now();
    for _ in 0..50 {
        client.set_ram_active(true);
        client.set_storage_enabled(true);
        client.read_storage_once();
        let snapshot = client.snapshot();
        assert_eq!(snapshot.values.get("CPU / Load").map(|v| v.value), Some(9.0));
        assert_eq!(snapshot.ram.sticks.len(), 0);
    }
    assert!(
        t0.elapsed() < Duration::from_millis(500),
        "goi API bi treo: {:?}",
        t0.elapsed()
    );

    let t0 = Instant::now();
    client.stop();
    assert!(
        t0.elapsed() <= Duration::from_secs(2),
        "stop phai duoi 2 giay: {:?}",
        t0.elapsed()
    );
    assert!(
        wait_for(Duration::from_secs(2), || !pid_alive(pid)),
        "tien trinh phu phai bi diệt, khong con tien trinh con"
    );
}

const HISTORY_SCRIPT: &str = r#"
import sys, json

def emit(obj):
    sys.stdout.buffer.write((json.dumps(obj) + "\n").encode("utf-8"))
    sys.stdout.buffer.flush()

def state(values, ram_seq, sto_seq, drive_temp=None):
    st = {
        "ready": True, "error": None, "values": values,
        "ram": {"ago": 0.0, "ms": 1.0, "interval": 10.0, "active": True},
        "storage": {"drives": [], "age": None, "read_ms": 0.0, "on": False},
        "superio": {"mb": None, "channels": []},
        "seq": {"cpu": ram_seq + sto_seq, "ram": ram_seq, "storage": sto_seq},
    }
    if drive_temp is not None:
        st["storage"]["drives"] = [{
            "id": "d0", "name": "NVMe", "idx": 0, "kind": "NVMe",
            "temp": drive_temp, "health": None, "spare": None, "used_pct": None,
            "written_gb": None, "read_gb": None, "r_bps": None, "w_bps": None,
            "activity": None,
        }]
        st["storage"]["age"] = 0.0
        st["storage"]["read_ms"] = 1.0
        st["storage"]["on"] = True
        st["values"]["SSD / NVMe"] = [drive_temp, "\u00b0C"]
    return st

emit({"event": "ready", "ok": True})
emit({"event": "state", "state": state({}, 0, 0)})
for i in range(1, 66):
    t = 30.0 + i * 0.05
    emit({"event": "state", "state": state({"RAM / DIMM 0": [t, "\u00b0C"]}, i, 0)})
last = 30.0 + 65 * 0.05
for i in range(1, 156):
    t = 40.0 + i * 0.1
    emit({"event": "state", "state": state({"RAM / DIMM 0": [last, "\u00b0C"]}, 65, i, t)})
for line in sys.stdin:
    try:
        cmd = json.loads(line)
    except Exception:
        continue
    if cmd.get("cmd") == "quit":
        emit({"id": cmd.get("id"), "ok": True})
        break
"#;

#[test]
fn lich_su_ram_60_va_o_dia_150_mau() {
    let dir = WorkDir::new("history");
    let script = write_script(dir.path(), "fake.py", HISTORY_SCRIPT);
    let mut client = SensorClient::spawn(&script, Some(dir.path())).expect("spawn");
    assert!(
        wait_for(Duration::from_secs(8), || {
            let ram = client.ram_snapshot();
            let storage = client.storage_snapshot(true);
            ram.sticks
                .first()
                .map(|s| s.hist.len())
                .unwrap_or(0)
                == RAM_HISTORY_LEN
                && storage
                    .drives
                    .first()
                    .and_then(|d| d.hist.as_ref())
                    .map(|h| h.len())
                    .unwrap_or(0)
                    == STORAGE_HISTORY_LEN
        }),
        "phai du 60 mau RAM va 150 mau o dia"
    );

    let ram = client.ram_snapshot();
    let stick = &ram.sticks[0];
    assert_eq!(stick.hist.len(), 60);
    let expect_first = round_half_even_1(30.0 + 6.0 * 0.05);
    assert_eq!(stick.hist[0], expect_first);
    let expect_last = round_half_even_1(30.0 + 65.0 * 0.05);
    assert_eq!(*stick.hist.last().unwrap_or(&0.0), expect_last);
    assert_eq!(stick.max, 30.0 + 65.0 * 0.05);

    let storage = client.storage_snapshot(true);
    let drive = &storage.drives[0];
    let hist = drive.hist.clone().unwrap_or_default();
    assert_eq!(hist.len(), 150);
    assert_eq!(hist[0], round_half_even_1(40.0 + 6.0 * 0.1));
    assert_eq!(*hist.last().unwrap_or(&0.0), round_half_even_1(40.0 + 155.0 * 0.1));
    assert_eq!(drive.max, Some(40.0 + 155.0 * 0.1));
    assert_eq!(drive.temp, Some(40.0 + 155.0 * 0.1));

    client.stop();
}

/// Lam tron kieu Python `round(x, 1)` (dung cach cua `astryx_core::py::round_nd`).
fn round_half_even_1(v: f64) -> f64 {
    format!("{v:.1}").parse::<f64>().unwrap_or(v)
}

#[test]
fn exe_khong_ton_tai_bao_loi_khong_treo() {
    let dir = WorkDir::new("missing");
    let missing = dir.path().join("khong-co.exe");
    let mut client = SensorClient::spawn(&missing, None).expect("spawn");
    assert!(!client.wait_ready(Duration::from_secs(2)));
    assert!(client.error().is_some(), "phai co thong bao loi");
    let t0 = Instant::now();
    client.stop();
    assert!(t0.elapsed() <= Duration::from_secs(2));
}
