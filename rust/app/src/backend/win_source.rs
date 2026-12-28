//! Nguon so lieu Windows cho Controller: cam bien (tien trinh phu C#), NVML, registry,
//! man hinh, FPS (PresentMon cua ban Rust) va chan doan.
//!
//! Chi doc: khong ghi file/registry/thiet bi, khong tat service/process khac. Chi
//! PresentMon cua chinh ban Rust (`ASTRYX_RS_FPS`) duoc start/stop.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use astryx_core::py::round_nd;
use astryx_core::quota::{self, MergedCache};
use astryx_device::fan::FanHardware;
use astryx_device::io::WriteGate;
use astryx_device::ram_led::EneBus;

use crate::backend::fps::{find_exe, FpsSession};
use crate::backend::psutil;
use crate::backend::sensor_merge::SensorConfig;
use crate::backend::source::{empty_d5_snapshot, empty_leak_snapshot, LiveSource};
use crate::sensors::{
    write_allowed_kinds, DriveRecord, SensorClient, SensorHandle, SidecarEne, SidecarFan,
};
use crate::win::display::{self, MonitorRecord};
use crate::win::{cim, foreground, hwinfo_shm, registry, system};

const SENSOR_RETRY: Duration = Duration::from_secs(5);
const UNIT_CELSIUS: &str = "\u{00B0}C";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    match m.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

fn num(v: f64) -> Value {
    match serde_json::Number::from_f64(v) {
        Some(n) => Value::Number(n),
        None => Value::Null,
    }
}

fn opt_num(v: Option<f64>) -> Value {
    match v {
        Some(x) => num(x),
        None => Value::Null,
    }
}

/// Trang thai NVML: chi nap mot lan (`Nvml::load`), khong co thi thoi.
#[derive(Default)]
struct NvmlSlot {
    tried: bool,
    nvml: Option<system::Nvml>,
}

struct QuotaSlot {
    cache: Option<MergedCache>,
    last: Option<(Option<String>, Option<Value>)>,
}

/// Nguon so lieu Windows cho trait `LiveSource`.
pub struct WinSource {
    root: PathBuf,
    /// Khoa ghi cua `DeviceSet`; quyet dinh co truyen `--allow-write` cho helper.
    write_gate: Mutex<WriteGate>,
    sensors: Mutex<Option<SensorClient>>,
    /// Moc thu spawn gan nhat (ke ca khi khong tim thay exe), de thu lai cach >= 5 giay.
    sensor_retry_at: Mutex<Option<Instant>>,
    nvml: Mutex<NvmlSlot>,
    fps: Mutex<Option<FpsSession>>,
    quota: Mutex<QuotaSlot>,
    /// Bo do % CPU (psutil.cpu_percent(None)); tao lan dau nhu BasicSensors.__init__.
    cpu_meter: Mutex<Option<system::SystemMeter>>,
    /// Chu ky CPU/RAM da gui cho sidecar (tranh gui lai moi lan doc).
    intervals: Mutex<Option<(f64, f64)>>,
}

impl WinSource {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            write_gate: Mutex::new(WriteGate::closed()),
            sensors: Mutex::new(None),
            sensor_retry_at: Mutex::new(None),
            nvml: Mutex::new(NvmlSlot::default()),
            fps: Mutex::new(None),
            quota: Mutex::new(QuotaSlot {
                cache: Some(MergedCache::default()),
                last: None,
            }),
            cpu_meter: Mutex::new(None),
            intervals: Mutex::new(None),
        }
    }

    /// Tao client cam bien neu chua co; loi/khong thay exe thi thu lai sau 5 giay.
    fn ensure_client(&self) {
        let mut slot = lock(&self.sensors);
        if slot.is_some() {
            return;
        }
        {
            let last = lock(&self.sensor_retry_at);
            if let Some(at) = *last {
                if at.elapsed() < SENSOR_RETRY {
                    return;
                }
            }
        }
        *lock(&self.sensor_retry_at) = Some(Instant::now());
        let Some(exe) = find_sensors_exe(&self.root) else {
            return;
        };
        let lhm_dir = find_lhm_dir(&self.root);
        let allow = write_allowed_kinds(&lock(&self.write_gate));
        let spawned = if allow.is_empty() {
            SensorClient::spawn(&exe, lhm_dir.as_deref())
        } else {
            SensorClient::spawn_with_allow(&exe, lhm_dir.as_deref(), &allow)
        };
        match spawned {
            Ok(client) => *slot = Some(client),
            Err(_) => {
                // Giu moc thu de khong spawn lien tuc; lan sau thu lai sau 5 giay.
            }
        }
    }

    /// Lay client (lazy spawn) roi chay ham doc.
    fn with_sensor<T>(&self, f: impl FnOnce(&SensorClient) -> T) -> Option<T> {
        self.ensure_client();
        let guard = lock(&self.sensors);
        guard.as_ref().map(f)
    }

    /// Chi dung client da co (khong spawn).
    fn with_existing_sensor<T>(&self, f: impl FnOnce(&SensorClient) -> T) -> Option<T> {
        let guard = lock(&self.sensors);
        guard.as_ref().map(f)
    }

    fn nvml_sample(&self) -> Option<system::GpuSample> {
        let mut slot = lock(&self.nvml);
        if !slot.tried {
            slot.tried = true;
            slot.nvml = system::Nvml::load();
        }
        slot.nvml.as_ref()?.sample(0)
    }

    fn nvml_gpu_count(&self) -> Option<u32> {
        let mut slot = lock(&self.nvml);
        if !slot.tried {
            slot.tried = true;
            slot.nvml = system::Nvml::load();
        }
        slot.nvml.as_ref()?.gpu_count()
    }

    fn sensor_handle(&self) -> Option<SensorHandle> {
        self.ensure_client();
        let guard = lock(&self.sensors);
        guard.as_ref().map(|c| c.handle())
    }

    /// Du lieu psutil cho `BasicSensors.read`: cpu_percent, cpu_freq, virtual_memory.
    fn basic_ps(&self) -> Option<Value> {
        let mem = system::memory_status()?;
        let mut slot = lock(&self.cpu_meter);
        if slot.is_none() {
            *slot = Some(system::SystemMeter::new());
        }
        let cpu_percent = slot.as_mut()?.cpu_percent();
        let freq = system::cpu_frequency().map(|f| json!({"current": f.current_mhz}));
        let mut vm = Map::new();
        vm.insert("total".to_string(), Value::from(mem.total));
        vm.insert("available".to_string(), Value::from(mem.available));
        vm.insert("used".to_string(), Value::from(mem.used));
        vm.insert("percent".to_string(), num(mem.percent));
        let mut ps = Map::new();
        ps.insert("cpu_percent".to_string(), num(cpu_percent));
        ps.insert("cpu_freq".to_string(), freq.unwrap_or(Value::Null));
        ps.insert("vm".to_string(), Value::Object(vm));
        Some(Value::Object(ps))
    }

    /// Du lieu NVML cho `BasicSensors.read` (power tinh bang mW nhu nvmlDeviceGetPowerUsage).
    fn basic_nv(&self) -> Option<Value> {
        let s = self.nvml_sample()?;
        let mut m = Map::new();
        m.insert("temp".to_string(), Value::from(s.temp_c));
        m.insert("load".to_string(), Value::from(s.usage_pct));
        m.insert(
            "power".to_string(),
            match s.power_mw {
                Some(v) => Value::from(v),
                None => Value::Null,
            },
        );
        m.insert("clock".to_string(), Value::from(s.clock_mhz));
        m.insert("vram_used".to_string(), Value::from(s.vram_used_bytes));
        Some(Value::Object(m))
    }

    /// Gui chu ky CPU/RAM cho sidecar neu doi (kep nhu sensor_lhm.LhmReader).
    fn sync_intervals(&self, client: &SensorClient, cfg: &SensorConfig) {
        let cpu = if cfg.cpu_interval.is_finite() {
            cfg.cpu_interval.max(0.5)
        } else {
            1.0
        };
        let ram = if cfg.ram_interval.is_finite() {
            cfg.ram_interval.max(2.0)
        } else {
            10.0
        };
        let mut last = lock(&self.intervals);
        let changed = match *last {
            Some((c, r)) => c != cpu || r != ram,
            None => true,
        };
        if changed {
            client.set_intervals(cpu, ram);
            *last = Some((cpu, ram));
        }
    }
}

// ---------------------------------------------------------------- psutil

fn wide_from_str(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Tong bo dem mang moi card (`psutil.net_io_counters()`).
///
/// Giong psutil: duyet `GetAdaptersAddresses` (AF_UNSPEC), voi moi adapter goi
/// `GetIfEntry2` de lay `InOctets`/`OutOctets`; adapter/loi thi bo qua.
fn net_io_counters() -> Option<Value> {
    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GetIfEntry2, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
        GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2,
    };
    use windows_sys::Win32::Networking::WinSock::AF_UNSPEC;

    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size: u32 = 15_000;
    let mut buf: Vec<u64> = Vec::new();
    let mut got = false;
    // Thu lai vai lan khi buffer nho (ERROR_BUFFER_OVERFLOW).
    for _ in 0..8 {
        let words = ((size as usize).saturating_add(7) / 8).max(1);
        buf = vec![0u64; words];
        let mut len = (buf.len() * 8) as u32;
        // An toan: GetAdaptersAddresses ghi danh sach adapter vao buffer du cap phat.
        let rc = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC as u32,
                flags,
                std::ptr::null(),
                buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                &mut len,
            )
        };
        if rc == ERROR_SUCCESS {
            got = true;
            break;
        }
        if rc == ERROR_BUFFER_OVERFLOW {
            size = len
                .max(size.saturating_add(1024))
                .min(16 * 1024 * 1024);
            continue;
        }
        return None;
    }
    if !got {
        return None;
    }

    let mut rows: Vec<(u64, u64)> = Vec::new();
    let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    let mut guard = 0usize;
    while !cur.is_null() && guard < 4096 {
        guard += 1;
        // An toan: con tro nam trong buffer da GetAdaptersAddresses lap day.
        let adapter = unsafe { &*cur };
        // An toan: doc union IfIndex ma Windows da dien.
        let if_index = unsafe { adapter.Anonymous1.Anonymous.IfIndex };
        let mut row = MIB_IF_ROW2::default();
        row.InterfaceIndex = if_index;
        // NET_LUID_LH la Copy; Windows da dien Luid cung adapter.
        row.InterfaceLuid = adapter.Luid;
        // An toan: row da khoi tao; GetIfEntry2 chi ghi thong ke cua card.
        let rc = unsafe { GetIfEntry2(&mut row) };
        if rc == ERROR_SUCCESS {
            rows.push((row.InOctets, row.OutOctets));
        }
        cur = adapter.Next;
    }
    if rows.is_empty() {
        None
    } else {
        Some(psutil::net_json_from_rows(rows))
    }
}

/// Tong bo dem doc/ghi cac o cua (`psutil.disk_io_counters()`).
///
/// Mo `\\.\PhysicalDrive{i}` chi doc (access 0), doc `IOCTL_DISK_PERFORMANCE`,
/// dong handle; o mo/ioctl loi thi bo qua.
fn disk_io_counters() -> Option<Value> {
    use core::ffi::c_void;
    use core::mem::size_of;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Ioctl::{DISK_PERFORMANCE, IOCTL_DISK_PERFORMANCE};
    use windows_sys::Win32::System::IO::DeviceIoControl;

    struct OwnedHandle(HANDLE);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            // An toan: handle do CreateFileW cap va chua dong.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    let mut rows: Vec<(u64, u64)> = Vec::new();
    for i in 0..32u32 {
        let path = wide_from_str(&format!("\\\\.\\PhysicalDrive{i}"));
        // An toan: mo thiet bi voi access 0, chia se doc/ghi, chi query; khong ghi.
        let h = unsafe {
            CreateFileW(
                path.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            continue;
        }
        let handle = OwnedHandle(h);
        let mut perf = DISK_PERFORMANCE::default();
        let mut returned: u32 = 0;
        // An toan: DeviceIoControl ghi DISK_PERFORMANCE vao struct da cap phat.
        let ok = unsafe {
            DeviceIoControl(
                handle.0,
                IOCTL_DISK_PERFORMANCE,
                std::ptr::null(),
                0,
                &mut perf as *mut DISK_PERFORMANCE as *mut c_void,
                size_of::<DISK_PERFORMANCE>() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        if ok != 0 && (returned as usize) >= size_of::<DISK_PERFORMANCE>() {
            let read = if perf.BytesRead > 0 {
                perf.BytesRead as u64
            } else {
                0
            };
            let write = if perf.BytesWritten > 0 {
                perf.BytesWritten as u64
            } else {
                0
            };
            rows.push((read, write));
        }
    }
    if rows.is_empty() {
        None
    } else {
        Some(psutil::disk_json_from_rows(rows))
    }
}

impl LiveSource for WinSource {
    fn set_write_gate(&self, gate: WriteGate) {
        *lock(&self.write_gate) = gate;
    }

    fn fan_hardware(&self, gate: WriteGate) -> Option<Arc<dyn FanHardware>> {
        self.sensor_handle()
            .map(|h| Arc::new(SidecarFan::new(h, gate)) as Arc<dyn FanHardware>)
    }

    fn ene_bus(&self, gate: WriteGate) -> Option<Arc<dyn EneBus>> {
        self.sensor_handle()
            .map(|h| Arc::new(SidecarEne::new(h, gate)) as Arc<dyn EneBus>)
    }

    // ------------------------------------------------------------ cam bien

    fn read_sensor_parts(&self, cfg: &SensorConfig) -> Value {
        let src = cfg.source.as_str().unwrap_or("");
        let use_basic = matches!(src, "auto" | "basic");
        let use_hw = matches!(src, "auto" | "hwinfo");
        let use_lhm = matches!(src, "auto" | "lhm");
        let mut m = Map::new();

        // BasicSensors: psutil + NVML.
        if use_basic {
            let ps = self.basic_ps().unwrap_or(Value::Null);
            let nv = self.basic_nv().unwrap_or(Value::Null);
            m.insert("ps".to_string(), ps);
            m.insert("nv".to_string(), nv);
        } else {
            m.insert("ps".to_string(), Value::Null);
            m.insert("nv".to_string(), Value::Null);
        }

        // HWiNFO shared memory (chi doc; khong co -> map rong).
        let hw = if use_hw {
            hwinfo_shm::read()
        } else {
            Value::Object(Map::new())
        };
        let hw_empty = hw.as_object().map(|o| o.is_empty()).unwrap_or(true);
        m.insert("hw".to_string(), hw);

        // Registry VSB HWiNFO (T_Sensor...): chi doc khi shared memory rong
        // (giong Python `if not hw:`).
        let rows: Vec<Value> = if hw_empty {
            registry::read_hwinfo_vsb()
                .iter()
                .map(|r| r.to_json())
                .collect()
        } else {
            Vec::new()
        };
        m.insert("reg".to_string(), Value::Array(rows));

        // Sidecar LHM (chi doc) + chu ky CPU/RAM.
        if use_lhm {
            let lhm = self.with_sensor(|client| {
                self.sync_intervals(client, cfg);
                let mut lm = Map::new();
                for (key, sv) in client.read() {
                    lm.insert(
                        key,
                        Value::Array(vec![num(sv.value), Value::String(sv.unit)]),
                    );
                }
                Value::Object(lm)
            });
            m.insert("lhm".to_string(), lhm.unwrap_or(Value::Null));
        } else {
            m.insert("lhm".to_string(), Value::Null);
        }

        m.insert("leak".to_string(), self.leak_snapshot());
        m.insert("d5".to_string(), self.d5_snapshot());
        m.insert(
            "fps".to_string(),
            match self.fps_current() {
                Some(f) => num(f),
                None => Value::Null,
            },
        );
        Value::Object(m)
    }

    fn gpu_sample(&self) -> Value {
        let Some(s) = self.nvml_sample() else {
            return Value::Object(Map::new());
        };
        // Thu tu khoa giong `GpuFeedRunner._run` cua ban Python.
        let mut m = Map::new();
        m.insert("temp".to_string(), Value::from(s.temp_c));
        m.insert("clk".to_string(), Value::from(s.clock_mhz));
        m.insert("use".to_string(), Value::from(s.usage_pct));
        m.insert("fan".to_string(), Value::from(s.fan()));
        m.insert("mclk".to_string(), Value::from(s.mem_clock_mhz));
        m.insert("mu".to_string(), num(s.vram_used_pct()));
        m.insert("pw".to_string(), Value::from(s.power_w));
        Value::Object(m)
    }

    fn ram_snapshot(&self) -> Value {
        let ram = self.with_sensor(|client| client.ram_snapshot());
        let Some(ram) = ram else {
            return json!({"sticks": [], "ago": null, "ms": 0.0, "interval": 10.0, "active": false});
        };
        let sticks: Vec<Value> = ram
            .sticks
            .iter()
            .map(|st| {
                let mut m = Map::new();
                m.insert("name".to_string(), Value::String(st.name.clone()));
                m.insert("temp".to_string(), num(st.temp));
                m.insert("max".to_string(), num(st.max));
                m.insert(
                    "hist".to_string(),
                    Value::Array(st.hist.iter().map(|&v| num(v)).collect()),
                );
                Value::Object(m)
            })
            .collect();
        let mut m = Map::new();
        m.insert("sticks".to_string(), Value::Array(sticks));
        m.insert("ago".to_string(), opt_num(ram.ago));
        m.insert("ms".to_string(), num(round_nd(ram.ms, 1)));
        m.insert("interval".to_string(), num(ram.interval));
        m.insert("active".to_string(), Value::Bool(ram.active));
        Value::Object(m)
    }

    fn storage_snapshot(&self, with_hist: bool) -> Value {
        let st = self.with_sensor(|client| client.storage_snapshot(with_hist));
        let Some(st) = st else {
            return json!({"drives": [], "age": null, "read_ms": 0.0, "on": false});
        };
        let drives: Vec<Value> = st
            .drives
            .iter()
            .map(|d| drive_json(d, with_hist))
            .collect();
        let mut m = Map::new();
        m.insert("drives".to_string(), Value::Array(drives));
        m.insert("age".to_string(), opt_num(st.age));
        m.insert("read_ms".to_string(), num(round_nd(st.read_ms, 1)));
        m.insert("on".to_string(), Value::Bool(st.on));
        Value::Object(m)
    }

    fn sensors_ready(&self) -> bool {
        self.with_sensor(|client| client.ready()).unwrap_or(false)
    }

    fn set_ram_active(&self, on: bool) {
        let _ = self.with_existing_sensor(|client| client.set_ram_active(on));
    }

    fn set_storage(&self, interval: f64) {
        let _ = self.with_existing_sensor(|client| client.set_storage(interval));
    }

    fn read_storage_once(&self) {
        let _ = self.with_existing_sensor(|client| client.read_storage_once());
    }

    fn diag_sensors(&self, _now: f64) -> Vec<String> {
        let mut out = Vec::new();
        let snap = self.with_sensor(|client| client.snapshot());
        let Some(snap) = snap else {
            out.push("Chẩn đoán: chưa có bộ đọc LHM nào được tạo.".to_string());
            return out;
        };
        let cpu = snap.values.keys().filter(|k| k.starts_with("CPU / ")).count();
        let ram = snap
            .values
            .iter()
            .filter(|(k, v)| k.starts_with("RAM / ") && v.unit == UNIT_CELSIUS)
            .count();
        let err = match &snap.error {
            Some(e) => e.clone(),
            None => "-".to_string(),
        };
        out.push(format!(
            "Chẩn đoán: LHM ok={} lỗi={} · CPU {} giá trị · nhiệt RAM {} thanh (SMBus {}) · SuperIO quạt: {}",
            if snap.ready { "có" } else { "không" },
            err,
            cpu,
            ram,
            if snap.ram.active { "bật" } else { "tắt" },
            if snap.superio.channels.is_empty() {
                "không"
            } else {
                "có"
            }
        ));
        let gpu_has = self
            .gpu_sample()
            .get("temp")
            .map(|v| !v.is_null())
            .unwrap_or(false);
        out.push(format!(
            "Chẩn đoán: quạt đọc được {} kênh · GPU NVML: {}",
            snap.superio.channels.len(),
            if gpu_has { "có số" } else { "chưa có số" }
        ));
        out
    }

    // ------------------------------------------------------------ he thong

    fn system_theme(&self) -> String {
        registry::system_theme().to_string()
    }

    fn autostart_enabled(&self) -> bool {
        // Phien ban Rust chi hoi task, khong tao/xoa task.
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new("schtasks");
        cmd.args(["/Query", "/TN", "Astryx"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(_) => return false,
        };
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return status.success(),
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return false;
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
            }
        }
    }

    fn detect_system(&self, now: f64) -> Value {
        let cim_value = cim::query_cim().unwrap_or(Value::Null);
        let reg_gpus = registry::read_registry_gpus();
        let reg_json = Value::Array(reg_gpus.iter().map(|g| g.to_json()).collect());

        let raw = display::query_display_config().unwrap_or_default();
        let raw_empty = raw.is_empty();
        let monitors = ci_get(&cim_value, &["monitors", "Monitors"])
            .cloned()
            .unwrap_or(Value::Null);
        let params = ci_get(&cim_value, &["monitor_params", "monitorParams"])
            .cloned()
            .unwrap_or(Value::Null);
        let recs = monitor_records(&monitors, &params);
        let raw_display = if raw_empty {
            // De core tu dung fallback (detect_displays).
            Value::Null
        } else {
            Value::Array(raw.iter().map(|r| r.to_json()).collect())
        };
        let fallback = if raw_empty {
            let fb = display::fallback_display(&recs);
            Value::Array(fb.iter().map(|r| r.to_json()).collect())
        } else {
            Value::Array(Vec::new())
        };

        astryx_core::sysinfo::detect(&cim_value, &reg_json, &raw_display, &fallback, now)
    }

    fn top_memory_processes(&self, limit: usize) -> Vec<Value> {
        system::top_memory_processes(limit)
            .into_iter()
            .map(|p| json!({"name": p.name, "bytes": p.bytes}))
            .collect()
    }

    fn conflicting_software(&self) -> Vec<String> {
        system::conflicting_software()
            .into_iter()
            .map(|s| s.to_string())
            .collect()
    }

    fn memory_status(&self) -> Option<Value> {
        let m = system::memory_status()?;
        Some(json!({
            "total": m.total,
            "used": m.used,
            "avail": m.available,
        }))
    }

    fn psutil_snapshot(&self) -> Option<Value> {
        let m = system::memory_status()?;
        let vm = psutil::VmStats {
            total: m.total,
            available: m.available,
        };
        let net = net_io_counters();
        let disk = disk_io_counters();
        psutil::psutil_snapshot_json(Some(vm), net, disk)
    }

    fn quota_block(&self, override_path: Option<&str>, now: f64) -> Option<Value> {
        self.quota_block_with_logs(override_path, now).0
    }

    fn quota_block_with_logs(
        &self,
        override_path: Option<&str>,
        now: f64,
    ) -> (Option<Value>, Vec<String>) {
        let mut cache = {
            let mut slot = lock(&self.quota);
            let Some(cache) = slot.cache.take() else {
                // Luong dang doc giu cache; tra khoi gan nhat neu cung cau hinh.
                let block = slot
                    .last
                    .as_ref()
                    .filter(|(path, _)| path.as_deref() == override_path)
                    .and_then(|(_, block)| block.clone());
                return (block, Vec::new());
            };
            cache
        };
        let secs = now.floor() as i64;
        let micros = ((now - now.floor()) * 1_000_000.0).max(0.0) as u32;
        let dt = quota::DateTime {
            secs,
            micros: micros.min(999_999),
        };
        let computer = std::env::var("COMPUTERNAME").ok();
        let root_env = std::env::var(quota::STATE_ROOT_ENV).ok();
        let (block, logs) = quota::load_merged(
            override_path,
            &dt,
            computer.as_deref(),
            root_env.as_deref(),
            &mut cache,
            || self.mono(),
            &quota::RealFs,
        );
        let mut slot = lock(&self.quota);
        slot.last = Some((override_path.map(str::to_string), block.clone()));
        slot.cache = Some(cache);
        (block, logs)
    }

    fn diag_startup(&self) -> Vec<String> {
        let mut out = Vec::new();
        let lhm = find_lhm_dir(&self.root);
        let lhm_show = match &lhm {
            Some(p) => p.clone(),
            None => self.root.join("lhm"),
        };
        out.push(format!(
            "Chẩn đoán: thư mục LHM: {} ({})",
            if lhm.is_some() { "có" } else { "THIẾU" },
            lhm_show.display()
        ));
        match system::pawnio_image_path() {
            Some(img) => out.push(format!("Chẩn đoán: driver PawnIO đã cài ({img}).")),
            None => out.push(
                "Chẩn đoán: KHÔNG thấy driver PawnIO (LHM cần nó để đọc CPU/RAM/quạt). Cài lại bằng setup_sensors.ps1 / run.bat."
                    .to_string(),
            ),
        }
        if system::nvapi_available() {
            out.push("Chẩn đoán: nvapi64.dll OK (driver NVIDIA).".to_string());
        } else {
            out.push("Chẩn đoán: KHÔNG load được nvapi64.dll.".to_string());
        }
        match self.nvml_gpu_count() {
            Some(n) => out.push(format!("Chẩn đoán: NVML OK ({n} GPU).")),
            None => out.push("Chẩn đoán: NVML lỗi: không khởi tạo được nvml.dll.".to_string()),
        }
        self.ensure_client();
        let info = {
            let slot = lock(&self.sensors);
            slot.as_ref().map(|c| (c.ready(), c.error()))
        };
        match info {
            None => out.push(
                "Chẩn đoán: cảm biến: chưa có tiến trình phụ AstryxSensors (thiếu exe hoặc chưa chạy được)."
                    .to_string(),
            ),
            Some((ready, err)) => out.push(format!(
                "Chẩn đoán: cảm biến: LHM reader {} · ready={} · lỗi={}",
                if ready { "có" } else { "không" },
                if ready { "có" } else { "không" },
                match err {
                    Some(e) => e,
                    None => "-".to_string(),
                }
            )),
        }
        out
    }

    fn diag_vendor_leftovers(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut services: Vec<String> = Vec::new();
        let mut drivers: Vec<String> = Vec::new();
        for s in system::vendor_leftover_services() {
            let line = format!("{} ({}, {})", s.name, s.display_name, s.state_label());
            if s.is_driver() {
                drivers.push(line);
            } else {
                services.push(line);
            }
        }
        out.push(format!(
            "Chẩn đoán sót: Service: {}",
            if services.is_empty() {
                "không còn".to_string()
            } else {
                services.join("; ")
            }
        ));
        out.push(format!(
            "Chẩn đoán sót: Driver: {}",
            if drivers.is_empty() {
                "không còn".to_string()
            } else {
                drivers.join("; ")
            }
        ));
        let procs = system::vendor_leftover_process_names();
        out.push(format!(
            "Chẩn đoán sót: Tiến trình: {}",
            if procs.is_empty() {
                "không còn".to_string()
            } else {
                procs.join(", ")
            }
        ));
        out
    }

    // ------------------------------------------------------------ Aqua

    fn d5_snapshot(&self) -> Value {
        // Chua doc HID; khong ghi thiet bi.
        empty_d5_snapshot(self.now())
    }

    fn leak_snapshot(&self) -> Value {
        empty_leak_snapshot(self.now())
    }

    fn aquasuite_running(&self) -> bool {
        system::is_any_process_running(&[
            "aquasuite.exe",
            "aquacomputerservice.exe",
            "aquacomputerservicehelper.exe",
        ])
    }

    fn aquasuite_window_running(&self) -> bool {
        crate::win::aquasuite::process_running(crate::backend::aquasuite::AQUASUITE_EXE)
    }

    fn aqua_service_running(&self) -> bool {
        crate::win::aquasuite::service_running()
    }

    fn aqua_helper_running(&self) -> bool {
        crate::win::aquasuite::process_running(crate::backend::aquasuite::AQUA_HELPER_EXE)
    }

    fn system_uptime_secs(&self) -> f64 {
        system::system_uptime_secs()
    }

    fn aqua_stop_suite(&self) -> Result<(), String> {
        crate::win::aquasuite::stop_aquasuite()
    }

    // ------------------------------------------------------------ FPS

    fn fps_current(&self) -> Option<f64> {
        let (pid, full) = foreground::foreground();
        let guard = lock(&self.fps);
        guard.as_ref()?.current(pid, full, true)
    }

    fn fps_start(&self) -> Result<(), String> {
        let mut guard = lock(&self.fps);
        if guard.is_none() {
            let exe = find_exe(&self.root);
            *guard = Some(FpsSession::new(exe));
        }
        let Some(session) = guard.as_ref() else {
            return Ok(());
        };
        if session.is_running() {
            Ok(())
        } else {
            session.start()
        }
    }

    fn fps_stop(&self) {
        let guard = lock(&self.fps);
        if let Some(session) = guard.as_ref() {
            session.stop();
        }
    }

    // ------------------------------------------------------------ dung

    fn shutdown(&self) {
        self.fps_stop();
        let taken = {
            let mut guard = lock(&self.sensors);
            guard.take()
        };
        if let Some(mut client) = taken {
            client.stop();
        }
    }
}

fn drive_json(d: &DriveRecord, with_hist: bool) -> Value {
    let mut m = Map::new();
    m.insert("id".to_string(), Value::String(d.id.clone()));
    m.insert("name".to_string(), Value::String(d.name.clone()));
    m.insert("idx".to_string(), Value::from(d.idx));
    m.insert("kind".to_string(), Value::String(d.kind.clone()));
    m.insert("temp".to_string(), opt_num(d.temp));
    m.insert("health".to_string(), opt_num(d.health));
    m.insert("spare".to_string(), opt_num(d.spare));
    m.insert("used_pct".to_string(), opt_num(d.used_pct));
    m.insert("written_gb".to_string(), opt_num(d.written_gb));
    m.insert("read_gb".to_string(), opt_num(d.read_gb));
    m.insert("r_bps".to_string(), opt_num(d.r_bps));
    m.insert("w_bps".to_string(), opt_num(d.w_bps));
    m.insert("activity".to_string(), opt_num(d.activity));
    m.insert("max".to_string(), opt_num(d.max));
    if with_hist {
        let hist: Vec<Value> = match &d.hist {
            Some(h) => h.iter().map(|&v| num(v)).collect(),
            None => Vec::new(),
        };
        m.insert("hist".to_string(), Value::Array(hist));
    }
    Value::Object(m)
}

// ---------------------------------------------------------------- tim file

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
}

fn find_sensors_exe(root: &Path) -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = Vec::new();
    cands.push(root.join("helper").join("AstryxSensors.exe"));
    cands.push(root.join("AstryxSensors.exe"));
    if let Some(dir) = exe_dir() {
        cands.push(dir.join("AstryxSensors.exe"));
        cands.push(dir.join("helper").join("AstryxSensors.exe"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        cands.push(cwd.join("AstryxSensors.exe"));
        cands.push(cwd.join("helper").join("AstryxSensors.exe"));
    }
    cands.into_iter().find(|p| p.is_file())
}

fn find_lhm_dir(root: &Path) -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = Vec::new();
    cands.push(root.join("lhm"));
    if let Some(dir) = exe_dir() {
        cands.push(dir.join("lhm"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        cands.push(cwd.join("lhm"));
    }
    cands
        .into_iter()
        .find(|d| d.join("LibreHardwareMonitorLib.dll").is_file())
}

// ---------------------------------------------------------------- monitor WMI

fn clean_text(v: &str) -> Option<String> {
    let mut out = String::new();
    let mut pending_space = false;
    for ch in v.chars() {
        let ch = if ch == '\u{a0}' { ' ' } else { ch };
        if ch.is_whitespace() {
            pending_space = !out.is_empty();
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(ch);
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn ci_get<'a>(obj: &'a Value, names: &[&str]) -> Option<&'a Value> {
    let map = obj.as_object()?;
    for n in names {
        if let Some(v) = map.get(*n) {
            return Some(v);
        }
    }
    for n in names {
        if let Some((_, v)) = map.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)) {
            return Some(v);
        }
    }
    None
}

fn as_list(v: &Value) -> Vec<&Value> {
    match v {
        Value::Null => Vec::new(),
        Value::Array(items) => items.iter().collect(),
        other => vec![other],
    }
}

fn float_to_int(f: f64) -> Option<i64> {
    if !f.is_finite() {
        return None;
    }
    let t = f.trunc();
    if t >= -9223372036854775808.0 && t < 9223372036854775808.0 {
        Some(t as i64)
    } else {
        None
    }
}

fn to_int(v: &Value) -> Option<i64> {
    match v {
        Value::Bool(b) => Some(if *b { 1 } else { 0 }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Some(i)
            } else if let Some(u) = n.as_u64() {
                i64::try_from(u).ok()
            } else if let Some(f) = n.as_f64() {
                float_to_int(f)
            } else {
                None
            }
        }
        Value::String(s) => {
            if s.is_empty() {
                None
            } else {
                s.trim().parse::<f64>().ok().and_then(float_to_int)
            }
        }
        _ => None,
    }
}

fn to_float(v: &Value) -> Option<f64> {
    match v {
        Value::Null => None,
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            if s.is_empty() {
                None
            } else {
                s.trim().parse::<f64>().ok()
            }
        }
        _ => None,
    }
}

fn value_to_instance(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.clone()),
        Value::Bool(b) => Some(if *b {
            "True".to_string()
        } else {
            "False".to_string()
        }),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Giong `_decode_monitor_name`: UserFriendlyName co the la chuoi hoac mang ma ky tu.
fn decode_monitor_name(v: Option<&Value>) -> Option<String> {
    let v = v?;
    match v {
        Value::Null => None,
        Value::String(s) => clean_text(&s.replace('\0', "")),
        Value::Number(_) | Value::Bool(_) => {
            let n = to_int(v)?;
            if n >= 0 && n <= 0x10FFFF {
                let ch = char::from_u32(n as u32)?;
                clean_text(&ch.to_string())
            } else {
                None
            }
        }
        Value::Array(items) => {
            let mut out = String::new();
            for x in items {
                let Some(n) = to_int(x) else {
                    continue;
                };
                if n == 0 {
                    break;
                }
                if n >= 0 && n <= 0x10FFFF {
                    if let Some(ch) = char::from_u32(n as u32) {
                        out.push(ch);
                    }
                }
            }
            clean_text(&out)
        }
        Value::Object(_) => None,
    }
}

/// Giong `_norm_inst`: chuan hoa InstanceName de ghep monitor voi params.
fn norm_inst(inst: Option<&str>) -> String {
    let s = match inst {
        Some(s) if !s.is_empty() => s,
        _ => return String::new(),
    };
    let mut t = s.trim().trim_matches('"').to_uppercase();
    if let Some(rest) = t.strip_prefix("\\\\?\\") {
        t = rest.to_string();
    }
    if let Some(pos) = t.find("#{") {
        t.truncate(pos);
    }
    t = t.replace('#', "\\");
    t.trim_matches('\\').to_string()
}

fn rec_index(recs: &mut Vec<(String, MonitorRecord)>, key: String, inst: Option<String>) -> usize {
    if let Some(pos) = recs.iter().position(|(k, _)| *k == key) {
        return pos;
    }
    recs.push((
        key,
        MonitorRecord {
            instance: inst,
            name: None,
            inch: None,
        },
    ));
    recs.len().saturating_sub(1)
}

/// Giong `sysinfo._monitor_records`: ghep WmiMonitorID (ten) voi
/// WmiMonitorBasicDisplayParams (inch) theo InstanceName.
fn monitor_records(monitors: &Value, params: &Value) -> Vec<MonitorRecord> {
    let mut recs: Vec<(String, MonitorRecord)> = Vec::new();
    for m in as_list(monitors) {
        if !m.is_object() {
            continue;
        }
        let inst_v = ci_get(m, &["InstanceName", "instanceName"])
            .cloned()
            .unwrap_or(Value::Null);
        let inst = value_to_instance(&inst_v);
        let key = norm_inst(inst.as_deref());
        let pos = rec_index(&mut recs, key, inst);
        let nm = decode_monitor_name(ci_get(
            m,
            &["UserFriendlyName", "userFriendlyName"],
        ));
        if let Some(nm) = nm {
            if recs[pos].1.name.is_none() {
                recs[pos].1.name = Some(nm);
            }
        }
    }
    for p in as_list(params) {
        if !p.is_object() {
            continue;
        }
        let h = ci_get(p, &["MaxHorizontalImageSize", "maxHorizontalImageSize"])
            .and_then(to_float);
        let v = ci_get(p, &["MaxVerticalImageSize", "maxVerticalImageSize"])
            .and_then(to_float);
        let (h, v) = match (h, v) {
            (Some(h), Some(v)) => (h, v),
            _ => continue,
        };
        if h <= 0.0 || v <= 0.0 {
            continue;
        }
        let inch_f = h.hypot(v) / 2.54;
        if !inch_f.is_finite() {
            continue;
        }
        let rounded = inch_f.round_ties_even();
        if rounded <= 0.0 || rounded >= 9223372036854775808.0 {
            continue;
        }
        let inch = rounded as i64;
        let inst_v = ci_get(p, &["InstanceName", "instanceName"])
            .cloned()
            .unwrap_or(Value::Null);
        let inst = value_to_instance(&inst_v);
        let key = norm_inst(inst.as_deref());
        let pos = rec_index(&mut recs, key, inst);
        recs[pos].1.inch = Some(inch);
    }
    recs.into_iter().map(|(_, r)| r).collect()
}
