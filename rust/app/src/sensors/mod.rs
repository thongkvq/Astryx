//! Cau noi voi tien trinh phu C# `AstryxSensors` (doc cam bien; ghi quat/LED RAM
//! chi qua cac lenh co `--allow-write` va khoa ghi cua tung thiet bi).
//!
//! - `SensorClient` chay tien trinh phu, giao tiep JSON tung dong qua stdin/stdout
//!   (giao thuc: `rust/helper/PROTOCOL.md`).
//! - Vong doc stdout chay tren luong rieng; anh chup moi nhat nam sau `Mutex`, co
//!   kem tuoi. Lenh dieu khien cu (set/storage_once/reprobe) khong cho tra loi;
//!   lenh request/response (quat, LED RAM) cho theo `id` va co timeout.
//! - Tien trinh phu chet: tu khoi dong lai, cho 1, 2, 4... giay (toi da 30 giay).
//!   Cho nay khong chan giao dien.
//! - Lich su va muc lon nhat (RAM 60 mau, o dia 150 mau) giu o day, giong
//!   `sensor_lhm.LhmReader`; tien trinh phu chi phat so lieu tho va `seq`.
//! - Khong `unwrap`/`expect`/`panic!` ngoai test.

mod protocol;
mod sidecar;

use astryx_core::py::round_nd;
use astryx_device::io::{DeviceKind, WriteGate};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use protocol::{Incoming, WireState};

pub use protocol::PROTOCOL_VERSION;
pub use sidecar::{SidecarEne, SidecarFan};

/// Cac loai helper duoc phep ghi theo khoa `WriteGate`: chi `fan` va `ram-led`,
/// dung thu tu co dinh de tham so `--allow-write` on dinh giua cac lan chay.
pub fn write_allowed_kinds(gate: &WriteGate) -> Vec<DeviceKind> {
    let mut out = Vec::new();
    if gate.is_open(DeviceKind::Fan) {
        out.push(DeviceKind::Fan);
    }
    if gate.is_open(DeviceKind::RamLed) {
        out.push(DeviceKind::RamLed);
    }
    out
}

/// So mau lich su nhiet tung thanh RAM (`sensor_lhm.LhmReader._ram_hist`).
pub const RAM_HISTORY_LEN: usize = 60;
/// So mau lich su nhiet tung o dia (`sensor_lhm.LhmReader._st_hist`).
pub const STORAGE_HISTORY_LEN: usize = 150;
/// Chu ky doc o dia khi bat (`SSD_READ_INTERVAL` cua `astryx_api.py`).
pub const SSD_READ_INTERVAL: f64 = 4.0;
/// Thoi han toi da de dung han (dung theo yeu cau: 2 giay).
pub const STOP_TIMEOUT: Duration = Duration::from_secs(2);

const UNIT_CELSIUS: &str = "\u{00B0}C";

// ---------------------------------------------------------------- kieu cong khai

/// Mot cam bien: gia tri va don vi, nhu `(float, unit)` trong `sensor_lhm.py`.
#[derive(Clone, Debug, PartialEq)]
pub struct SensorValue {
    pub value: f64,
    pub unit: String,
}

/// Mot thanh RAM trong `ram_snapshot`: nhiet hien tai, cao nhat, lich su (da lam tron 1 chu so).
#[derive(Clone, Debug, PartialEq)]
pub struct RamStick {
    pub name: String,
    pub temp: f64,
    pub max: f64,
    pub hist: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RamSnapshot {
    pub sticks: Vec<RamStick>,
    /// `RAM / Load` (neu co).
    pub load: Option<f64>,
    /// Giay ke tu lan doc RAM co cham SMBus gan nhat; `None` neu chua lan nao.
    pub ago: Option<f64>,
    /// Thoi gian lan doc RAM gan nhat (ms).
    pub ms: f64,
    pub interval: f64,
    pub active: bool,
}

/// Ban ghi mot o dia, giong dict cua `sensor_lhm._read_storage` cong `max`/`hist`
/// (hai truong sau do `SensorClient` tinh, giong `storage_snapshot`).
#[derive(Clone, Debug, PartialEq)]
pub struct DriveRecord {
    pub id: String,
    pub name: String,
    pub idx: u32,
    pub kind: String,
    pub temp: Option<f64>,
    pub health: Option<f64>,
    pub spare: Option<f64>,
    pub used_pct: Option<f64>,
    pub written_gb: Option<f64>,
    pub read_gb: Option<f64>,
    pub r_bps: Option<f64>,
    pub w_bps: Option<f64>,
    pub activity: Option<f64>,
    pub max: Option<f64>,
    /// `None` khi `storage_snapshot(with_hist = false)`, nguoc lai la lich su da lam tron 1 chu so.
    pub hist: Option<Vec<f64>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StorageSnapshot {
    pub drives: Vec<DriveRecord>,
    pub age: Option<f64>,
    pub read_ms: f64,
    pub on: bool,
}

/// Kenh quat SuperIO (chi doc): ten, vong/phut, phan tram hien tai.
#[derive(Clone, Debug, PartialEq)]
pub struct FanChannel {
    pub idx: u32,
    pub name: String,
    pub rpm: f64,
    pub pct: f64,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct SuperioSnapshot {
    pub mb: Option<String>,
    pub channels: Vec<FanChannel>,
}

/// Anh chup day du moi nhat, kem tuoi (giay ke tu lan nhan `state` gan nhat).
#[derive(Clone, Debug)]
pub struct SensorSnapshot {
    pub ready: bool,
    pub error: Option<String>,
    pub values: BTreeMap<String, SensorValue>,
    pub ram: RamSnapshot,
    pub storage: StorageSnapshot,
    pub superio: SuperioSnapshot,
    pub state_age: Option<f64>,
    pub bad_lines: u64,
    pub restarts: u64,
}

/// Hai cam bien tong hop cho man main, giong `sensor_lhm.virtual`.
#[derive(Clone, Debug, PartialEq)]
pub struct VirtualSensors {
    pub cpu: Option<SensorValue>,
    pub ram: Option<SensorValue>,
}

// ---------------------------------------------------------------- trang thai noi bo

#[derive(Clone, Debug)]
struct State {
    ready: bool,
    error: Option<String>,
    values: BTreeMap<String, SensorValue>,
    ram_ago: Option<f64>,
    ram_ms: f64,
    ram_interval: f64,
    ram_active: bool,
    storage_drives: Vec<DriveRecord>,
    storage_age: Option<f64>,
    storage_read_ms: f64,
    storage_on: bool,
    superio: SuperioSnapshot,
    last_state_at: Option<Instant>,
    last_cpu_seq: u64,
    last_ram_seq: Option<u64>,
    last_storage_seq: Option<u64>,
    ram_hist: BTreeMap<String, VecDeque<f64>>,
    ram_max: BTreeMap<String, f64>,
    storage_hist: BTreeMap<String, VecDeque<(Instant, f64)>>,
    storage_max: BTreeMap<String, f64>,
    bad_lines: u64,
    restarts: u64,
}

impl State {
    fn new() -> Self {
        Self {
            ready: false,
            error: None,
            values: BTreeMap::new(),
            ram_ago: None,
            ram_ms: 0.0,
            ram_interval: 10.0,
            ram_active: false,
            storage_drives: Vec::new(),
            storage_age: None,
            storage_read_ms: 0.0,
            storage_on: false,
            superio: SuperioSnapshot::default(),
            last_state_at: None,
            last_cpu_seq: 0,
            last_ram_seq: None,
            last_storage_seq: None,
            ram_hist: BTreeMap::new(),
            ram_max: BTreeMap::new(),
            storage_hist: BTreeMap::new(),
            storage_max: BTreeMap::new(),
            bad_lines: 0,
            restarts: 0,
        }
    }

    fn state_age(&self) -> Option<f64> {
        self.last_state_at.map(|t| t.elapsed().as_secs_f64())
    }

    fn ram_snapshot(&self) -> RamSnapshot {
        let elapsed = self.state_age().unwrap_or(0.0);
        let mut sticks = Vec::new();
        for (key, value) in &self.values {
            if let Some(name) = key.strip_prefix("RAM / ") {
                if value.unit == UNIT_CELSIUS {
                    sticks.push(RamStick {
                        name: name.to_string(),
                        temp: value.value,
                        max: self.ram_max.get(name).copied().unwrap_or(value.value),
                        hist: self
                            .ram_hist
                            .get(name)
                            .map(|h| h.iter().copied().collect())
                            .unwrap_or_default(),
                    });
                }
            }
        }
        let load = self.values.get("RAM / Load").map(|v| v.value);
        RamSnapshot {
            sticks,
            load,
            ago: self.ram_ago.map(|a| a + elapsed),
            ms: self.ram_ms,
            interval: self.ram_interval,
            active: self.ram_active,
        }
    }

    fn storage_snapshot(&self, with_hist: bool) -> StorageSnapshot {
        let elapsed = self.state_age().unwrap_or(0.0);
        let drives = self
            .storage_drives
            .iter()
            .map(|d| {
                let mut out = d.clone();
                out.max = self.storage_max.get(&d.id).copied();
                out.hist = if with_hist {
                    Some(
                        self.storage_hist
                            .get(&d.id)
                            .map(|h| h.iter().map(|(_, t)| round_nd(*t, 1)).collect())
                            .unwrap_or_default(),
                    )
                } else {
                    None
                };
                out
            })
            .collect();
        StorageSnapshot {
            drives,
            age: self.storage_age.map(|a| a + elapsed),
            read_ms: self.storage_read_ms,
            on: self.storage_on,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Requested {
    ram_active: bool,
    storage_interval: f64,
    cpu_interval: f64,
    ram_interval: f64,
}

impl Requested {
    fn new() -> Self {
        Self {
            ram_active: false,
            storage_interval: 0.0,
            cpu_interval: 1.0,
            ram_interval: 10.0,
        }
    }
}

/// Mot yeu cau dang cho phan hoi cua helper (theo `id` so).
struct Pending {
    tx: Sender<Result<Value, String>>,
    cmd: String,
}

struct Inner {
    exe: PathBuf,
    lhm_dir: Option<PathBuf>,
    /// Cac loai thiet bi duoc phep ghi: truyen `--allow-write <khoa>` moi lan chay.
    allow_write: Vec<DeviceKind>,
    state: Mutex<State>,
    requested: Mutex<Requested>,
    cmd_tx: Sender<String>,
    cmd_rx: Mutex<Receiver<String>>,
    /// Lenh request/response rieng: chi gui khi id con trong `pending`.
    req_tx: Sender<(u64, String)>,
    req_rx: Mutex<Receiver<(u64, String)>>,
    /// Yeu cau request/response dang cho; reader go theo `id` so.
    pending: Mutex<HashMap<u64, Pending>>,
    stop: AtomicBool,
    child: Mutex<Option<Child>>,
    supervisor_done: AtomicBool,
    reader_done: AtomicBool,
    was_ready: AtomicBool,
    next_id: AtomicU64,
    pid: AtomicU64,
}

/// Tay cam giu hop den helper, dung de gui lenh co cho phan hoi (`request`).
///
/// Khong giu khoa trang thai trong luc cho; cac thao tac doc khac cua
/// `SensorClient` khong bi anh huong.
#[derive(Clone)]
pub struct SensorHandle {
    inner: Arc<Inner>,
}

impl SensorHandle {
    /// Gui mot lenh JSON (`cmd` phai la doi tuong) kem `id` so va cho phan hoi
    /// cung `id` toi da `timeout`. Tra ve toan bo dong phan hoi khi `ok:true`.
    pub fn request(&self, cmd: Value, timeout: Duration) -> Result<Value, String> {
        request_on(&self.inner, cmd, timeout)
    }

    /// So lan tien trinh phu da chet bat thuong (moi lan se duoc khoi dong lai).
    pub fn restarts(&self) -> u64 {
        lock(&self.inner.state).restarts
    }
}

/// Tien trinh phu doc cam bien.
///
/// Moi phuong thuc cong khai deu nhanh: khong cho tien trinh phu tra loi, khong
/// cho khoa cua vong doc. `stop` (va `Drop`) dung trong toi da `STOP_TIMEOUT`.
pub struct SensorClient {
    inner: Arc<Inner>,
    supervisor: Option<JoinHandle<()>>,
}

impl SensorClient {
    /// Chay `exe` (them `--lhm <lhm_dir>` neu co). Ham chi tao luong giam sat; loi
    /// chay tien trinh duoc bao qua `error()`/`snapshot()` va tu thu lai.
    pub fn spawn(exe: &Path, lhm_dir: Option<&Path>) -> Result<Self, String> {
        Self::spawn_inner(exe, lhm_dir, Vec::new())
    }

    /// Nhu `spawn` nhung them `--allow-write fan` / `--allow-write ram-led` cho
    /// cac loai trong `allow` (moi lan khoi dong lai deu dung cung tham so).
    /// Cac loai khac bi bo qua vi helper chi ho tro `fan` va `ram-led`.
    pub fn spawn_with_allow(
        exe: &Path,
        lhm_dir: Option<&Path>,
        allow: &[DeviceKind],
    ) -> Result<Self, String> {
        let mut allow_write: Vec<DeviceKind> = Vec::new();
        for kind in allow {
            if matches!(kind, DeviceKind::Fan | DeviceKind::RamLed)
                && !allow_write.contains(kind)
            {
                allow_write.push(*kind);
            }
        }
        Self::spawn_inner(exe, lhm_dir, allow_write)
    }

    fn spawn_inner(
        exe: &Path,
        lhm_dir: Option<&Path>,
        allow_write: Vec<DeviceKind>,
    ) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel();
        let (req_tx, req_rx) = mpsc::channel();
        let inner = Arc::new(Inner {
            exe: exe.to_path_buf(),
            lhm_dir: lhm_dir.map(|p| p.to_path_buf()),
            allow_write,
            state: Mutex::new(State::new()),
            requested: Mutex::new(Requested::new()),
            cmd_tx: tx,
            cmd_rx: Mutex::new(rx),
            req_tx,
            req_rx: Mutex::new(req_rx),
            pending: Mutex::new(HashMap::new()),
            stop: AtomicBool::new(false),
            child: Mutex::new(None),
            supervisor_done: AtomicBool::new(false),
            reader_done: AtomicBool::new(true),
            was_ready: AtomicBool::new(false),
            next_id: AtomicU64::new(1),
            pid: AtomicU64::new(0),
        });
        let inner2 = Arc::clone(&inner);
        let supervisor = thread::Builder::new()
            .name("sensors-supervisor".to_string())
            .spawn(move || supervisor_loop(inner2))
            .map_err(|e| format!("Không tạo được luồng giám sát cảm biến: {e}"))?;
        Ok(Self {
            inner,
            supervisor: Some(supervisor),
        })
    }

    /// Tay cam giu hop den helper cho cac lenh request/response (vd. quat, LED RAM).
    pub fn handle(&self) -> SensorHandle {
        SensorHandle {
            inner: Arc::clone(&self.inner),
        }
    }

    // ------------------------------------------------------------ dieu khien

    /// Dat `ram_active` (doc nhiet tung thanh RAM qua SMBus). Mac dinh tat.
    pub fn set_ram_active(&self, on: bool) {
        {
            let mut req = lock(&self.inner.requested);
            req.ram_active = on;
        }
        let id = self.inner.next_id.fetch_add(1, Ordering::SeqCst);
        let _ = self
            .inner
            .cmd_tx
            .send(protocol::cmd_set_ram_active(id, on));
    }

    /// Dat chu ky doc o dia (giay); `<= 0` hoac khong huu han = tat.
    /// Giong `sensor_lhm.LhmReader.set_storage`.
    pub fn set_storage(&self, interval: f64) {
        let interval = if interval.is_finite() && interval > 0.0 {
            interval
        } else {
            0.0
        };
        {
            let mut req = lock(&self.inner.requested);
            req.storage_interval = interval;
        }
        let id = self.inner.next_id.fetch_add(1, Ordering::SeqCst);
        let _ = self
            .inner
            .cmd_tx
            .send(protocol::cmd_set_storage(id, interval));
    }

    /// Bat/tat doc o dia voi chu ky mac dinh `SSD_READ_INTERVAL` (4 giay).
    pub fn set_storage_enabled(&self, on: bool) {
        self.set_storage(if on { SSD_READ_INTERVAL } else { 0.0 });
    }

    /// Dat chu ky doc CPU/RAM (giay), kep nhu `sensor_lhm.LhmReader`:
    /// CPU >= 0.5, RAM >= 2.0.
    pub fn set_intervals(&self, cpu_interval: f64, ram_interval: f64) {
        let cpu = if cpu_interval.is_finite() {
            cpu_interval.max(0.5)
        } else {
            1.0
        };
        let ram = if ram_interval.is_finite() {
            ram_interval.max(2.0)
        } else {
            10.0
        };
        {
            let mut req = lock(&self.inner.requested);
            req.cpu_interval = cpu;
            req.ram_interval = ram;
        }
        let id = self.inner.next_id.fetch_add(1, Ordering::SeqCst);
        let _ = self
            .inner
            .cmd_tx
            .send(protocol::cmd_set_intervals(id, cpu, ram));
    }

    /// Chu ky doc CPU da yeu cau (giay).
    pub fn cpu_interval(&self) -> f64 {
        lock(&self.inner.requested).cpu_interval
    }

    /// Chu ky doc RAM da yeu cau (giay).
    pub fn ram_interval(&self) -> f64 {
        lock(&self.inner.requested).ram_interval
    }

    /// Hoi doc o dia mot lan ngay (khong chan; ket qua den qua `state` ke tiep).
    pub fn read_storage_once(&self) {
        let id = self.inner.next_id.fetch_add(1, Ordering::SeqCst);
        let _ = self
            .inner
            .cmd_tx
            .send(protocol::cmd_storage_once(id, 3.0));
    }

    /// Quet lai SuperIO (nhu `reprobe_superio`); ket qua den qua `state` ke tiep.
    pub fn reprobe_superio(&self) {
        let id = self.inner.next_id.fetch_add(1, Ordering::SeqCst);
        let _ = self.inner.cmd_tx.send(protocol::cmd_reprobe(id));
    }

    /// Gia tri `ram_active` da yeu cau.
    pub fn ram_active(&self) -> bool {
        lock(&self.inner.requested).ram_active
    }

    /// Chu ky doc o dia da yeu cau (0 = tat).
    pub fn storage_interval(&self) -> f64 {
        lock(&self.inner.requested).storage_interval
    }

    /// Cho tien trinh phu san sang, toi da `timeout`. Tra `false` neu co loi hoac het gio.
    pub fn wait_ready(&self, timeout: Duration) -> bool {
        let start = Instant::now();
        loop {
            {
                let st = lock(&self.inner.state);
                if st.ready {
                    return true;
                }
                if st.error.is_some() {
                    return false;
                }
            }
            if start.elapsed() >= timeout {
                return false;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Dung tien trinh phu va luong giam sat trong toi da 2 giay.
    pub fn stop(&mut self) {
        self.inner.stop.store(true, Ordering::SeqCst);
        let _ = self.inner.cmd_tx.send(protocol::cmd_quit());
        fail_pending(
            &self.inner,
            "Đã dừng tiến trình phụ cảm biến; yêu cầu đang chờ bị huỷ",
        );
        let deadline = Instant::now() + STOP_TIMEOUT;
        let mut kill_at = Some(Instant::now() + Duration::from_millis(1200));
        loop {
            if self.inner.supervisor_done.load(Ordering::SeqCst) {
                break;
            }
            let now = Instant::now();
            if let Some(at) = kill_at {
                if now >= at {
                    // Tien trinh phu do, hoac luong giam sat ket o duong ong input.
                    kill_child(&self.inner);
                    kill_at = None;
                }
            }
            if now >= deadline {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        if self.inner.supervisor_done.load(Ordering::SeqCst) {
            if let Some(handle) = self.supervisor.take() {
                let _ = handle.join();
            }
        }
    }

    // ------------------------------------------------------------ doc du lieu

    /// Ban do gia tri cam bien hien tai (giong `LhmReader.read`).
    pub fn read(&self) -> BTreeMap<String, SensorValue> {
        lock(&self.inner.state).values.clone()
    }

    /// Anh chup RAM: cac thanh co trong `values` hien tai, kem `max`/`hist`.
    pub fn ram_snapshot(&self) -> RamSnapshot {
        lock(&self.inner.state).ram_snapshot()
    }

    /// Anh chup o dia; `with_hist = false` thi `DriveRecord.hist = None`.
    pub fn storage_snapshot(&self, with_hist: bool) -> StorageSnapshot {
        lock(&self.inner.state).storage_snapshot(with_hist)
    }

    /// SuperIO moi nhat (ten mainboard, kenh quat chi doc).
    pub fn superio(&self) -> SuperioSnapshot {
        lock(&self.inner.state).superio.clone()
    }

    pub fn ready(&self) -> bool {
        lock(&self.inner.state).ready
    }

    pub fn error(&self) -> Option<String> {
        lock(&self.inner.state).error.clone()
    }

    /// Tuoi cua anh chup (giay ke tu lan nhan `state` gan nhat).
    pub fn state_age(&self) -> Option<f64> {
        lock(&self.inner.state).state_age()
    }

    /// So dong stdout hong da bo qua (JSON loi, sai dinh dang, UTF-8 loi).
    pub fn bad_lines(&self) -> u64 {
        lock(&self.inner.state).bad_lines
    }

    /// So lan tien trinh phu chet bat thuong (moi lan se duoc khoi dong lai).
    pub fn restarts(&self) -> u64 {
        lock(&self.inner.state).restarts
    }

    /// Anh chup day du moi nhat.
    pub fn snapshot(&self) -> SensorSnapshot {
        let st = lock(&self.inner.state);
        SensorSnapshot {
            ready: st.ready,
            error: st.error.clone(),
            values: st.values.clone(),
            ram: st.ram_snapshot(),
            storage: st.storage_snapshot(true),
            superio: st.superio.clone(),
            state_age: st.state_age(),
            bad_lines: st.bad_lines,
            restarts: st.restarts,
        }
    }
}

impl Drop for SensorClient {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Hai cam bien tong hop cho man main, giong `sensor_lhm.virtual`.
pub fn virtual_sensors(values: &BTreeMap<String, SensorValue>) -> VirtualSensors {
    let mut cpu = None;
    for want in [
        "CPU / Core (Tctl/Tdie)",
        "CPU / Core (Tctl)",
        "CPU / CCDs Max (Tdie)",
    ] {
        if let Some(v) = values.get(want) {
            cpu = Some(v.clone());
            break;
        }
    }
    let mut ram: Option<&SensorValue> = None;
    for (key, value) in values {
        if key.starts_with("RAM / ")
            && value.unit == UNIT_CELSIUS
            && value.value > 0.0
            && value.value < 150.0
        {
            match ram {
                Some(best) if best.value >= value.value => {}
                _ => ram = Some(value),
            }
        }
    }
    VirtualSensors {
        cpu,
        ram: ram.cloned(),
    }
}

// ---------------------------------------------------------------- vong giam sat

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Danh thuc moi yeu cau dang cho bang cung mot loi (khong giu khoa khi gui).
fn fail_pending(inner: &Inner, message: &str) {
    let drained: Vec<Pending> = {
        let mut map = lock(&inner.pending);
        std::mem::take(&mut *map).into_values().collect()
    };
    for pending in drained {
        let _ = pending.tx.send(Err(message.to_string()));
    }
}

/// Gui mot lenh co `id` so va cho phan hoi cung `id`; khong giu khoa khi cho.
fn request_on(inner: &Inner, cmd: Value, timeout: Duration) -> Result<Value, String> {
    let name = cmd
        .get("cmd")
        .and_then(Value::as_str)
        .unwrap_or("không rõ")
        .to_string();
    if inner.stop.load(Ordering::SeqCst) {
        return Err("Đã dừng tiến trình phụ cảm biến".to_string());
    }
    let id = inner.next_id.fetch_add(1, Ordering::SeqCst);
    let line = protocol::cmd_request(cmd, id)?;
    let (tx, rx) = mpsc::channel();
    {
        let mut map = lock(&inner.pending);
        map.insert(
            id,
            Pending {
                tx,
                cmd: name.clone(),
            },
        );
    }
    if inner.req_tx.send((id, line)).is_err() {
        lock(&inner.pending).remove(&id);
        return Err("Không gửi được lệnh cảm biến tới tiến trình phụ".to_string());
    }
    match rx.recv_timeout(timeout) {
        Ok(result) => result,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            lock(&inner.pending).remove(&id);
            Err(format!(
                "Hết thời gian chờ phản hồi lệnh cảm biến '{name}' sau {} ms",
                timeout.as_millis()
            ))
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            lock(&inner.pending).remove(&id);
            Err("Tiến trình phụ cảm biến đã dừng trước khi trả lời yêu cầu".to_string())
        }
    }
}

fn set_error(inner: &Inner, message: String) {
    let mut st = lock(&inner.state);
    st.ready = false;
    st.error = Some(message);
}

fn kill_child(inner: &Inner) {
    let mut slot = lock(&inner.child);
    if let Some(child) = slot.as_mut() {
        let _ = child.kill();
    }
}

fn next_backoff(backoff: u64) -> u64 {
    backoff.saturating_mul(2).min(30)
}

fn wait_backoff(inner: &Inner, secs: u64) -> bool {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        if inner.stop.load(Ordering::SeqCst) {
            return false;
        }
        if Instant::now() >= deadline {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

struct Spawned {
    child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
}

fn spawn_child(inner: &Inner) -> Result<Spawned, String> {
    let mut cmd = Command::new(&inner.exe);
    if let Some(dir) = &inner.lhm_dir {
        cmd.arg("--lhm").arg(dir);
    }
    for kind in &inner.allow_write {
        cmd.arg("--allow-write").arg(kind.key());
    }
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        // CREATE_NO_WINDOW: khong hien cua so console cua tien trinh phu.
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Không chạy được tiến trình phụ cảm biến: {e}"))?;
    let stdin = match child.stdin.take() {
        Some(v) => v,
        None => {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Không lấy được stdin của tiến trình phụ cảm biến".to_string());
        }
    };
    let stdout = match child.stdout.take() {
        Some(v) => v,
        None => {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Không lấy được stdout của tiến trình phụ cảm biến".to_string());
        }
    };
    Ok(Spawned {
        child,
        stdin,
        stdout,
    })
}

fn write_line(stdin: &mut Option<ChildStdin>, line: &str) -> bool {
    match stdin.as_mut() {
        Some(pipe) => {
            let ok = pipe
                .write_all(line.as_bytes())
                .and_then(|_| pipe.write_all(b"\n"))
                .and_then(|_| pipe.flush())
                .is_ok();
            ok
        }
        None => false,
    }
}

fn supervisor_loop(inner: Arc<Inner>) {
    let mut backoff = 1u64;
    loop {
        if inner.stop.load(Ordering::SeqCst) {
            break;
        }
        let spawned = match spawn_child(&inner) {
            Ok(v) => v,
            Err(message) => {
                set_error(&inner, message);
                if !wait_backoff(&inner, backoff) {
                    break;
                }
                backoff = next_backoff(backoff);
                continue;
            }
        };
        let Spawned {
            child,
            stdin,
            stdout,
        } = spawned;
        let pid = child.id();
        *lock(&inner.child) = Some(child);
        inner.pid.store(pid as u64, Ordering::SeqCst);
        {
            let mut st = lock(&inner.state);
            st.ready = false;
            st.error = None;
        }
        inner.was_ready.store(false, Ordering::SeqCst);
        inner.reader_done.store(false, Ordering::SeqCst);

        let reader_inner = Arc::clone(&inner);
        let reader_handle = thread::Builder::new()
            .name("sensors-reader".to_string())
            .spawn(move || reader_loop(reader_inner, stdout))
            .ok();

        let spawn_time = Instant::now();
        let mut stdin = Some(stdin);
        {
            let req = lock(&inner.requested);
            let line = protocol::cmd_set(
                req.ram_active,
                req.storage_interval,
                req.cpu_interval,
                req.ram_interval,
            );
            let _ = write_line(&mut stdin, &line);
        }

        let stopped = child_loop(&inner, &mut stdin);

        if stopped {
            // Dong stdin (sau khi gui quit) de tien trinh phu tu thoat, cho toi 400 ms.
            if let Some(mut pipe) = stdin.take() {
                let line = protocol::cmd_quit();
                let _ = pipe.write_all(line.as_bytes());
                let _ = pipe.write_all(b"\n");
                let _ = pipe.flush();
            }
            let deadline = Instant::now() + Duration::from_millis(400);
            loop {
                let exited = {
                    let mut slot = lock(&inner.child);
                    match slot.as_mut() {
                        Some(child) => matches!(child.try_wait(), Ok(Some(_))),
                        None => true,
                    }
                };
                if exited || Instant::now() >= deadline {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
        ensure_dead(&inner);
        let status = reap_child(&inner);
        inner.pid.store(0, Ordering::SeqCst);
        finish_reader(&inner, reader_handle);
        let reason = exit_message(status.as_ref());
        fail_pending(&inner, &format!("{reason}; yêu cầu đang chờ bị huỷ"));

        if stopped || inner.stop.load(Ordering::SeqCst) {
            break;
        }

        {
            let mut st = lock(&inner.state);
            st.ready = false;
            st.restarts += 1;
            st.error = Some(exit_message(status.as_ref()));
        }
        // Moi lan chet deu tang thoi gian cho; chi ha ve 1 khi da chay on dinh >= 10 giay.
        if inner.was_ready.load(Ordering::SeqCst)
            && spawn_time.elapsed() >= Duration::from_secs(10)
        {
            backoff = 1;
        }
        if !wait_backoff(&inner, backoff) {
            break;
        }
        backoff = next_backoff(backoff);
    }
    inner.pid.store(0, Ordering::SeqCst);
    inner.supervisor_done.store(true, Ordering::SeqCst);
}

/// Vong theo doi tien trinh con trong luc dang chay. Tra `true` neu duoc yeu cau dung.
fn child_loop(inner: &Inner, stdin: &mut Option<ChildStdin>) -> bool {
    loop {
        if inner.stop.load(Ordering::SeqCst) {
            return true;
        }
        loop {
            // Lenh request chi duoc ghi neu khach van dang cho id do; loi
            // timeout/restart da bo pending thi bo luon dong da xep hang.
            loop {
                let next_req = {
                    let rx = lock(&inner.req_rx);
                    rx.try_recv()
                };
                match next_req {
                    Ok((id, line)) => {
                        let alive = lock(&inner.pending).contains_key(&id);
                        if alive && !write_line(stdin, &line) {
                            return false;
                        }
                    }
                    Err(_) => break,
                }
            }
            let next = {
                let rx = lock(&inner.cmd_rx);
                rx.try_recv()
            };
            match next {
                Ok(line) => {
                    if !write_line(stdin, &line) {
                        return false;
                    }
                }
                Err(_) => break,
            }
        }
        let exited = {
            let mut slot = lock(&inner.child);
            match slot.as_mut() {
                Some(child) => matches!(child.try_wait(), Ok(Some(_))),
                None => true,
            }
        };
        if exited {
            return false;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Giet tien trinh con neu no con song (sau khi may thoi gian/uong da het).
fn ensure_dead(inner: &Inner) {
    let mut slot = lock(&inner.child);
    if let Some(child) = slot.as_mut() {
        let exited = matches!(child.try_wait(), Ok(Some(_)));
        if !exited {
            let _ = child.kill();
        }
    }
}

/// Thu hoi tien trinh con (tranh zombie). Tra ma thoat neu co.
fn reap_child(inner: &Inner) -> Option<ExitStatus> {
    let mut child = lock(&inner.child).take();
    match child.as_mut() {
        Some(c) => c.wait().ok(),
        None => None,
    }
}

/// Cho luong doc stdout ket thuc; qua han thi bo mac (luong tu ket thuc khi pipe dong).
fn finish_reader(inner: &Inner, handle: Option<JoinHandle<()>>) {
    let deadline = Instant::now() + Duration::from_millis(800);
    while !inner.reader_done.load(Ordering::SeqCst) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    if inner.reader_done.load(Ordering::SeqCst) {
        if let Some(h) = handle {
            let _ = h.join();
        }
    }
}

fn exit_message(status: Option<&ExitStatus>) -> String {
    match status {
        Some(st) => match st.code() {
            Some(code) => format!("Tiến trình phụ cảm biến đã thoát (mã {code})"),
            None => "Tiến trình phụ cảm biến đã thoát (bị tín hiệu dừng)".to_string(),
        },
        None => "Tiến trình phụ cảm biến đã thoát".to_string(),
    }
}

fn reader_loop(inner: Arc<Inner>, stdout: ChildStdout) {
    let mut reader = BufReader::new(stdout);
    let mut buf: Vec<u8> = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => break,
        }
        while matches!(buf.last(), Some(b'\n') | Some(b'\r')) {
            buf.pop();
        }
        if buf.is_empty() {
            continue;
        }
        let line = match std::str::from_utf8(&buf) {
            Ok(s) => s,
            Err(_) => {
                lock(&inner.state).bad_lines += 1;
                continue;
            }
        };
        if line.trim().is_empty() {
            continue;
        }
        match protocol::parse_line(line.trim()) {
            Ok(Incoming::Ready { ok, error }) => {
                let mut st = lock(&inner.state);
                st.ready = ok;
                if ok {
                    st.error = None;
                    inner.was_ready.store(true, Ordering::SeqCst);
                } else {
                    st.error = Some(
                        error.unwrap_or_else(|| {
                            "Tiến trình phụ cảm biến không mở được LHM".to_string()
                        }),
                    );
                }
            }
            Ok(Incoming::State(wire)) => {
                let now = Instant::now();
                let mut st = lock(&inner.state);
                apply_state(&mut st, wire, now);
            }
            Ok(Incoming::Response {
                id,
                ok,
                error,
                value,
            }) => {
                if let Some(id) = id {
                    if let Some(pending) = lock(&inner.pending).remove(&id) {
                        let result = if ok {
                            Ok(value)
                        } else {
                            Err(error.unwrap_or_else(|| {
                                format!(
                                    "Tiến trình phụ cảm biến báo lỗi không rõ cho lệnh '{}'",
                                    pending.cmd
                                )
                            }))
                        };
                        let _ = pending.tx.send(result);
                        continue;
                    }
                }
                if !ok {
                    if let Some(message) = error {
                        eprintln!("AstryxSensors: {message}");
                    }
                }
            }
            Ok(Incoming::Ignored) => {}
            Err(_) => {
                lock(&inner.state).bad_lines += 1;
            }
        }
    }
    fail_pending(
        &inner,
        "Tiến trình phụ cảm biến đã đóng kết nối; yêu cầu đang chờ bị huỷ",
    );
    inner.reader_done.store(true, Ordering::SeqCst);
}

/// Ap mot `state` moi: thay so lieu, ghi lich su khi `seq` doi (giong ban Python).
fn apply_state(st: &mut State, wire: WireState, now: Instant) {
    st.ready = wire.ready;
    st.error = wire.error;
    st.values = wire.values;
    st.ram_ago = wire.ram.ago;
    st.ram_ms = wire.ram.ms;
    st.ram_interval = wire.ram.interval;
    st.ram_active = wire.ram.active;
    st.storage_drives = wire.storage.drives;
    st.storage_age = wire.storage.age;
    st.storage_read_ms = wire.storage.read_ms;
    st.storage_on = wire.storage.on;
    st.superio = wire.superio;

    // Tien trinh phu khoi dong lai: bo dem bat dau lai tu 0.
    if wire.seq.cpu < st.last_cpu_seq {
        st.last_ram_seq = None;
        st.last_storage_seq = None;
    }
    st.last_cpu_seq = wire.seq.cpu;

    if wire.seq.ram > 0 && st.last_ram_seq != Some(wire.seq.ram) {
        for (key, value) in &st.values {
            if let Some(name) = key.strip_prefix("RAM / ") {
                if value.unit == UNIT_CELSIUS && value.value.is_finite() {
                    let hist = st.ram_hist.entry(name.to_string()).or_default();
                    while hist.len() >= RAM_HISTORY_LEN {
                        hist.pop_front();
                    }
                    hist.push_back(round_nd(value.value, 1));
                    let top = st.ram_max.entry(name.to_string()).or_insert(value.value);
                    if value.value > *top {
                        *top = value.value;
                    }
                }
            }
        }
        st.last_ram_seq = Some(wire.seq.ram);
    }

    if wire.seq.storage > 0 && st.last_storage_seq != Some(wire.seq.storage) {
        for drive in &st.storage_drives {
            if let Some(temp) = drive.temp {
                if temp.is_finite() {
                    let hist = st.storage_hist.entry(drive.id.clone()).or_default();
                    while hist.len() >= STORAGE_HISTORY_LEN {
                        hist.pop_front();
                    }
                    hist.push_back((now, temp));
                    let top = st.storage_max.entry(drive.id.clone()).or_insert(temp);
                    if temp > *top {
                        *top = temp;
                    }
                }
            }
        }
        st.last_storage_seq = Some(wire.seq.storage);
    }

    st.last_state_at = Some(now);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(v: f64, u: &str) -> SensorValue {
        SensorValue {
            value: v,
            unit: u.to_string(),
        }
    }

    #[test]
    fn virtual_giong_python() {
        let mut values = BTreeMap::new();
        values.insert("CPU / Core (Tctl/Tdie)".to_string(), value(62.5, UNIT_CELSIUS));
        values.insert("RAM / DIMM 0".to_string(), value(41.0, UNIT_CELSIUS));
        values.insert("RAM / DIMM 1".to_string(), value(45.5, UNIT_CELSIUS));
        values.insert("RAM / Load".to_string(), value(99.0, "%"));
        let v = virtual_sensors(&values);
        assert_eq!(v.cpu.as_ref().map(|x| x.value), Some(62.5));
        assert_eq!(v.ram.as_ref().map(|x| x.value), Some(45.5));
        values.insert("RAM / DIMM 1".to_string(), value(160.0, UNIT_CELSIUS));
        assert_eq!(virtual_sensors(&values).ram.as_ref().map(|x| x.value), Some(41.0));
    }

    #[test]
    fn lich_su_ram_va_o_dia() {
        let mut st = State::new();
        for i in 1..=65u64 {
            let temp = 30.0 + i as f64 * 0.05;
            let mut values = BTreeMap::new();
            values.insert("RAM / DIMM 0".to_string(), value(temp, UNIT_CELSIUS));
            let wire = WireState {
                ready: true,
                error: None,
                values,
                ram: protocol::WireRam {
                    ago: Some(0.0),
                    ms: 1.0,
                    interval: 10.0,
                    active: true,
                },
                storage: protocol::WireStorage::default(),
                superio: SuperioSnapshot::default(),
                seq: protocol::WireSeq {
                    cpu: i,
                    ram: i,
                    storage: 0,
                },
            };
            apply_state(&mut st, wire, Instant::now());
        }
        let ram = st.ram_snapshot();
        assert_eq!(ram.sticks.len(), 1);
        let stick = &ram.sticks[0];
        assert_eq!(stick.hist.len(), RAM_HISTORY_LEN);
        assert_eq!(stick.hist[0], round_nd(30.0 + 6.0 * 0.05, 1));
        assert_eq!(*stick.hist.last().unwrap_or(&0.0), round_nd(30.0 + 65.0 * 0.05, 1));
        assert_eq!(stick.max, 30.0 + 65.0 * 0.05);

        let mut drive = DriveRecord {
            id: "d0".to_string(),
            name: "NVMe".to_string(),
            idx: 0,
            kind: "NVMe".to_string(),
            temp: None,
            health: None,
            spare: None,
            used_pct: None,
            written_gb: None,
            read_gb: None,
            r_bps: None,
            w_bps: None,
            activity: None,
            max: None,
            hist: None,
        };
        for i in 1..=155u64 {
            drive.temp = Some(40.0 + i as f64 * 0.1);
            let mut values = BTreeMap::new();
            values.insert("RAM / DIMM 0".to_string(), value(33.25, UNIT_CELSIUS));
            let wire = WireState {
                ready: true,
                error: None,
                values,
                ram: protocol::WireRam {
                    ago: Some(0.0),
                    ms: 1.0,
                    interval: 10.0,
                    active: true,
                },
                storage: protocol::WireStorage {
                    drives: vec![drive.clone()],
                    age: Some(0.0),
                    read_ms: 1.0,
                    on: true,
                },
                superio: SuperioSnapshot::default(),
                seq: protocol::WireSeq {
                    cpu: 100 + i,
                    ram: 65,
                    storage: i,
                },
            };
            apply_state(&mut st, wire, Instant::now());
        }
        let storage = st.storage_snapshot(true);
        assert_eq!(storage.drives.len(), 1);
        let d = &storage.drives[0];
        let hist = d.hist.clone().unwrap_or_default();
        assert_eq!(hist.len(), STORAGE_HISTORY_LEN);
        assert_eq!(hist[0], round_nd(40.0 + 6.0 * 0.1, 1));
        assert_eq!(d.max, Some(40.0 + 155.0 * 0.1));
        let no_hist = st.storage_snapshot(false);
        assert!(no_hist.drives[0].hist.is_none());
    }
}
