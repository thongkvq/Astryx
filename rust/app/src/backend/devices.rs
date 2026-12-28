//! Noi thiet bi that vao Controller: man LCD 5", man TURZX 5.2", Aqua Computer
//! (D5 NEXT + LEAKSHIELD) va cac bo doc nen.
//!
//! Nguyen tac:
//! - Moi thao tac thiet bi di qua `DeviceSet` (bus HID, bus bulk, dong ho, khoa ghi).
//! - Khong giu khoa `Inner` khi dang gui/nhan voi thiet bi.
//! - Khoa ghi mac dinh dong; chi `--allow-write <ten>` mo dung tung thiet bi.
//! - Khong tu dong ghi luc khoi dong; `--apply-saved` moi nap lai cau hinh da ap dung.

use super::source::LiveSource;
use super::sensor_merge::{self, SensorConfig};
use super::{
    as_bool, as_int, as_text, num, sensor_config, system, Controller, Inner, VIRTUAL_CPU,
    VIRTUAL_RAM, VIRTUAL_WATER,
};
use crate::api::ApiError;
use astryx_core::{aura as core_aura, fan as core_fan, ram_led as core_ram_led, turzx_cfg};
use astryx_device::aqua::{AquaManager, D5NextReader, LeakshieldReader};
use astryx_device::fan::{FanChannel, FanController, FanError, FanRunner};
use astryx_device::io::{
    BulkBus, BulkDev, Clock, DeviceKind, HidBus, HidDev, HidInfo, IoError, IoResult, WriteGate,
};
use astryx_device::mb_lcd::{self, LcdDevice, LiveRunner};
use astryx_device::mb_led::{AuraError, AuraMainboard, MbTempRunner, TempSample};
use astryx_device::ram_led::{EneDram, RamLedError};
use astryx_device::turzx_runner::{self, RunnerHost, TurzxRunner};
use astryx_render::pil;
use astryx_render::preview::{PreviewPaths, Previews};
use astryx_render::turzx::Renderer;
use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::led_fan::RamLedFollower;

// ------------------------------------------------------------ dong ho that --

/// Dong ho that cho ban Windows/app. Test truyen `FakeClock`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn monotonic(&self) -> f64 {
        static START: OnceLock<Instant> = OnceLock::new();
        START.get_or_init(Instant::now).elapsed().as_secs_f64()
    }

    fn wall(&self) -> f64 {
        super::source::wall_now()
    }

    fn sleep(&self, seconds: f64) {
        if seconds.is_finite() && seconds > 0.0 {
            thread::sleep(Duration::from_secs_f64(seconds));
        }
    }
}

// ------------------------------------------------------------ bus rong ------

struct NullHidBus;
impl HidBus for NullHidBus {
    fn enumerate(&self, _vid: u16, _pid: u16) -> IoResult<Vec<HidInfo>> {
        Ok(Vec::new())
    }
    fn open(&self, path: &str, _kind: DeviceKind) -> IoResult<Box<dyn HidDev>> {
        Err(IoError::NotFound(format!(
            "không thấy thiết bị HID {path}"
        )))
    }
}

struct NullBulkBus;
impl BulkBus for NullBulkBus {
    fn open(
        &self,
        vid: u16,
        pid: u16,
        interface: u8,
        _kind: DeviceKind,
    ) -> IoResult<Box<dyn BulkDev>> {
        Err(IoError::NotFound(format!(
            "không thấy thiết bị USB {:04x}:{:04x} (interface {})",
            vid, pid, interface
        )))
    }
}

/// `Arc<dyn HidBus>` thanh `Box<dyn HidBus>` (AquaManager/bo doc nhan Box).
struct SharedHidBus(Arc<dyn HidBus>);
impl HidBus for SharedHidBus {
    fn enumerate(&self, vid: u16, pid: u16) -> IoResult<Vec<HidInfo>> {
        self.0.enumerate(vid, pid)
    }
    fn open(&self, path: &str, kind: DeviceKind) -> IoResult<Box<dyn HidDev>> {
        self.0.open(path, kind)
    }
}

struct SharedBulkBus(Arc<dyn BulkBus>);
impl BulkBus for SharedBulkBus {
    fn open(
        &self,
        vid: u16,
        pid: u16,
        interface: u8,
        kind: DeviceKind,
    ) -> IoResult<Box<dyn BulkDev>> {
        self.0.open(vid, pid, interface, kind)
    }
}

// ------------------------------------------------------------ DeviceSet ----

/// Tap thiet bi Controller duoc dat vao.
#[derive(Clone)]
pub struct DeviceSet {
    pub hid: Arc<dyn HidBus>,
    pub bulk: Arc<dyn BulkBus>,
    pub clock: Arc<dyn Clock>,
    pub gate: WriteGate,
    /// false = khong co phan cung (ban chay thu/old test).
    pub attached: bool,
    /// Khoi dong lai cau hinh da ap dung (nhu ban Python). Chi bat khi `--apply-saved`.
    pub apply_saved: bool,
    /// Che do test parity: khong mo luong nen, test tu goi `Controller::step_runners`.
    pub manual_runners: bool,
}

impl DeviceSet {
    pub fn none() -> DeviceSet {
        DeviceSet {
            hid: Arc::new(NullHidBus),
            bulk: Arc::new(NullBulkBus),
            clock: Arc::new(SystemClock),
            gate: WriteGate::closed(),
            attached: false,
            apply_saved: false,
            manual_runners: false,
        }
    }

    pub fn attached(
        hid: Arc<dyn HidBus>,
        bulk: Arc<dyn BulkBus>,
        clock: Arc<dyn Clock>,
        gate: WriteGate,
        apply_saved: bool,
    ) -> DeviceSet {
        DeviceSet {
            hid,
            bulk,
            clock,
            gate,
            attached: true,
            apply_saved,
            manual_runners: false,
        }
    }

    /// Bat che do test: runner khong mo luong nen; test goi `Controller::step_runners`.
    pub fn with_manual_runners(mut self) -> DeviceSet {
        self.manual_runners = true;
        self
    }

    pub fn allows(&self, kind: DeviceKind) -> bool {
        self.attached && self.gate.is_open(kind)
    }
}

/// Ten hop le cho co `--allow-write`; ten la (ke ca `all`) -> loi.
pub fn parse_write_kind(name: &str) -> Result<DeviceKind, String> {
    match DeviceKind::from_key(name) {
        Some(k) => Ok(k),
        None => Err(format!(
            "Tên thiết bị trong --allow-write không hợp lệ: {name} \
             (chỉ nhận: turzx, mb-lcd, mb-led, ram-led, d5next, leakshield, fan, vga)."
        )),
    }
}

/// Ten tieng Viet de thong bao, kem ten khoa CLI.
fn kind_label(kind: DeviceKind) -> (&'static str, &'static str) {
    match kind {
        DeviceKind::Turzx => ("màn TURZX 5.2\"", "turzx"),
        DeviceKind::MbLcd => ("màn LCD 5\" trên main", "mb-lcd"),
        DeviceKind::MbLed => ("LED Aura trên main", "mb-led"),
        DeviceKind::RamLed => ("LED RAM", "ram-led"),
        DeviceKind::D5Next => ("D5 NEXT", "d5next"),
        DeviceKind::Leakshield => ("LEAKSHIELD", "leakshield"),
        DeviceKind::Fan => ("quạt/bơm", "fan"),
        DeviceKind::Vga => ("LED và quạt VGA", "vga"),
    }
}

/// Thong diep khi khoa ghi dong: neu ten thiet bi va rang ban thu dang khoa ghi.
pub fn lock_message(kind: DeviceKind) -> String {
    let (name, key) = kind_label(kind);
    format!(
        "Bản thử đang khoá ghi thiết bị {name}; mở bằng --allow-write {key}."
    )
}

/// Kiem tra co tien trinh `Astryx.exe` khac (cung ten, tu thu muc khac) khong.
/// Chi Windows moi co; ban Linux tra Ok. Chi doc, khong mo thiet bi nao.
pub fn check_other_astryx_process() -> Result<(), String> {
    #[cfg(not(windows))]
    {
        Ok(())
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        };
        use windows_sys::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION,
        };

        fn norm_dir(p: &Path) -> String {
            let s = p.to_string_lossy().replace('/', "\\");
            let s = s.trim_end_matches('\\').to_string();
            s.to_lowercase()
        }
        fn proc_path(pid: u32) -> Option<String> {
            // An toan: handle chi mo voi quyen doc thong tin tien trinh va duoc dong.
            let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
            if h.is_null() || h == INVALID_HANDLE_VALUE {
                return None;
            }
            let mut buf = vec![0u16; 32768];
            let mut size = buf.len() as u32;
            // An toan: buf du kich thuoc, size truyen dung so phan tu.
            let ok = unsafe {
                QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut size)
            };
            unsafe {
                CloseHandle(h);
            }
            if ok == 0 || size == 0 {
                return None;
            }
            Some(String::from_utf16_lossy(&buf[..size as usize]))
        }

        let own = std::env::current_exe().ok();
        let own_dir = own
            .as_ref()
            .and_then(|p| p.parent())
            .map(norm_dir);
        let own_pid = std::process::id();
        // An toan: snapshot chi doc danh sach tien trinh, handle duoc dong.
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snap.is_null() || snap == INVALID_HANDLE_VALUE {
            return Ok(());
        }
        let mut entry = PROCESSENTRY32W::default();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        // An toan: handle snapshot hop le, entry da dat dwSize.
        let first = unsafe { Process32FirstW(snap, &mut entry) };
        let mut answer: Result<(), String> = Ok(());
        if first != 0 {
            loop {
                if entry.th32ProcessID != own_pid {
                    let end = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
                    if name.eq_ignore_ascii_case("astryx.exe") {
                        if let Some(path) = proc_path(entry.th32ProcessID) {
                            let dir = Path::new(&path).parent().map(norm_dir);
                            if dir.is_some() && dir != own_dir {
                                answer = Err(format!(
                                    "Đang có Astryx.exe khác chạy từ thư mục khác ({}). \
                                     Hãy đóng chương trình đó trước khi dùng --allow-write \
                                     để tránh hai app tranh thiết bị.",
                                    Path::new(&path)
                                        .parent()
                                        .map(|p| p.display().to_string())
                                        .unwrap_or_else(|| path.clone())
                                ));
                                break;
                            }
                        }
                    }
                }
                // An toan: snapshot handle hop le, entry la struct da cap phat.
                if unsafe { Process32NextW(snap, &mut entry) } == 0 {
                    break;
                }
            }
        }
        unsafe {
            CloseHandle(snap);
        }
        answer
    }
}

// ------------------------------------------------------------ thread ctl ----

#[derive(Default)]
struct RunnerSlot {
    stop: Option<Arc<AtomicBool>>,
    handle: Option<JoinHandle<()>>,
}

impl RunnerSlot {
    fn take_stop(&mut self) -> Option<Arc<AtomicBool>> {
        if let Some(s) = &self.stop {
            s.store(true, Ordering::SeqCst);
        }
        self.stop.take()
    }
}

fn wait_handle(handle: Option<JoinHandle<()>>, timeout: Duration) {
    let Some(h) = handle else { return };
    let deadline = Instant::now() + timeout;
    while !h.is_finished() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    if h.is_finished() {
        let _ = h.join();
    }
    // Neu van chua xong: bo handle (detach), khong giu may cho vo han.
}

fn stop_slot(slot: &Mutex<RunnerSlot>, timeout: Duration) {
    let (stop, handle) = {
        let mut g = lock(slot);
        let stop = g.take_stop();
        let handle = g.handle.take();
        (stop, handle)
    };
    drop(stop);
    wait_handle(handle, timeout);
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    match m.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

/// Ngu trong luc van nghe co dung som (chia 50 ms).
fn sleep_stop(stop: &AtomicBool, seconds: f64) {
    if !seconds.is_finite() || seconds <= 0.0 {
        return;
    }
    let deadline = Instant::now() + Duration::from_secs_f64(seconds.min(86_400.0));
    while !stop.load(Ordering::SeqCst) {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        thread::sleep((deadline - now).min(Duration::from_millis(50)));
    }
}

// ------------------------------------------------------------ bo doc --------

struct Readers {
    d5: Arc<D5NextReader>,
    leak: Arc<LeakshieldReader>,
}

/// Runner live chay tay trong test parity (khong mo luong nen).
struct ManualLive {
    runner: LiveRunner,
    clock: Arc<RunnerClock>,
    source: Arc<dyn LiveSource>,
    _fps_lease: Option<FpsLease>,
}

/// Dem nguoi dung PresentMon cho LiveRunner, giong `fps_pm.acquire/release`.
struct FpsUsers {
    users: Mutex<usize>,
}

impl FpsUsers {
    fn new() -> FpsUsers {
        FpsUsers {
            users: Mutex::new(0),
        }
    }

    /// Nguoi dau tien bat PresentMon; loi thi khong tang so nguoi dung.
    fn acquire(self: &Arc<Self>, source: &Arc<dyn LiveSource>) -> Result<FpsLease, String> {
        let mut users = lock(&self.users);
        if *users == 0 {
            source.fps_start()?;
        }
        *users += 1;
        drop(users);
        Ok(FpsLease {
            users: Arc::clone(self),
            source: Arc::clone(source),
            held: true,
        })
    }
}

/// Giu PresentMon cho mot LiveRunner; drop thi giam so nguoi dung, nguoi cuoi tat.
struct FpsLease {
    users: Arc<FpsUsers>,
    source: Arc<dyn LiveSource>,
    held: bool,
}

impl Drop for FpsLease {
    fn drop(&mut self) {
        if !self.held {
            return;
        }
        self.held = false;
        let mut users = lock(&self.users.users);
        if *users == 0 {
            return;
        }
        *users -= 1;
        if *users == 0 {
            self.source.fps_stop();
        }
    }
}

struct NeverStop;
impl astryx_device::turzx_runner::StopSignal for NeverStop {
    fn is_set(&self) -> bool {
        false
    }
    fn wait(&self, _seconds: f64) {}
}

pub(crate) struct Devices {
    set: DeviceSet,
    inner: Arc<Mutex<Inner>>,
    root: PathBuf,
    data_dir: PathBuf,
    tz_offset_secs: i64,
    /// Man LCD main; tao khi can. Giu `Arc` de luong runner dung chung.
    lcd: Arc<Mutex<Option<LcdDevice>>>,
    lcd_open: AtomicBool,
    live: Mutex<RunnerSlot>,
    live_running: Arc<AtomicBool>,
    fps_users: Arc<FpsUsers>,
    slideshow: Mutex<RunnerSlot>,
    turzx: Mutex<Option<Arc<TurzxRunner>>>,
    aqua: Mutex<Option<Arc<AquaManager>>>,
    readers: Mutex<Option<Readers>>,
    readers_started: AtomicBool,
    manual: bool,
    manual_live: Mutex<Option<ManualLive>>,
    manual_readers_active: AtomicBool,
    manual_turzx_active: AtomicBool,
    /// LED Aura main (mo/dong theo nhu cau, moi byte qua WriteGate::MbLed).
    aura: Arc<AuraMainboard>,
    /// Runner LED main (Tao lai khi start o che do test de vong state moi).
    mb_temp: Mutex<Option<Arc<MbTempRunner>>>,
    mb_temp_active: AtomicBool,
    /// Khoa thao tac LED main (giong `_led_guard`); khong giu `inner` khi goi thiet bi.
    led_guard: Mutex<()>,
    /// `_identify_guard`: dang nhay thu thi tu choi luot khac.
    identify_busy: AtomicBool,
    /// Quat/bom (chi co khi `--allow-write fan` va co phan cung).
    fan_ctrl: OnceLock<Arc<FanController>>,
    fan_runner: Mutex<Option<Arc<FanRunner>>>,
    fan_manual_active: AtomicBool,
    /// Chi ap dung cau hinh quat da luu sau khi nguoi dung bam ap dung/--apply-saved.
    fan_apply_allowed: AtomicBool,
    /// LED RAM ENE (chi co khi `--allow-write ram-led` va co bus).
    ram_led: OnceLock<Arc<EneDram>>,
    ram_follower: OnceLock<Arc<RamLedFollower>>,
    /// Nguon co thanh phan thiet bi (DeviceSource) de lay phan cung qua sidecar.
    source: Mutex<Option<Arc<dyn LiveSource>>>,
}

impl Devices {
    pub(crate) fn new(
        set: DeviceSet,
        inner: Arc<Mutex<Inner>>,
        root: PathBuf,
        data_dir: PathBuf,
        tz_offset_secs: i64,
    ) -> Arc<Devices> {
        let manual = set.manual_runners;
        let aura_log_inner = Arc::clone(&inner);
        let aura_log = Box::new(move |msg: &str| {
            let now = super::source::wall_now();
            let mut gi = lock(&aura_log_inner);
            system::push_log(&mut gi, msg, now);
        });
        let aura = Arc::new(AuraMainboard::new(
            Box::new(SharedHidBus(Arc::clone(&set.hid))),
            set.gate.clone(),
            Arc::clone(&set.clock),
            aura_log,
        ));
        let devs = Arc::new(Devices {
            set,
            inner,
            root,
            data_dir,
            tz_offset_secs,
            lcd: Arc::new(Mutex::new(None)),
            lcd_open: AtomicBool::new(false),
            live: Mutex::new(RunnerSlot::default()),
            live_running: Arc::new(AtomicBool::new(false)),
            fps_users: Arc::new(FpsUsers::new()),
            slideshow: Mutex::new(RunnerSlot::default()),
            turzx: Mutex::new(None),
            aqua: Mutex::new(None),
            readers: Mutex::new(None),
            readers_started: AtomicBool::new(false),
            manual,
            manual_live: Mutex::new(None),
            manual_readers_active: AtomicBool::new(false),
            manual_turzx_active: AtomicBool::new(false),
            aura,
            mb_temp: Mutex::new(None),
            mb_temp_active: AtomicBool::new(false),
            led_guard: Mutex::new(()),
            identify_busy: AtomicBool::new(false),
            fan_ctrl: OnceLock::new(),
            fan_runner: Mutex::new(None),
            fan_manual_active: AtomicBool::new(false),
            fan_apply_allowed: AtomicBool::new(false),
            ram_led: OnceLock::new(),
            ram_follower: OnceLock::new(),
            source: Mutex::new(None),
        });
        devs.init_mb_temp();
        devs
    }

    fn write_allowed(&self, kind: DeviceKind) -> bool {
        self.set.allows(kind)
    }

    /// Tu tat aquasuite khi mo Astryx: can `apply_saved` va khoa Aqua mo.
    pub(crate) fn aqua_autostop_allowed(&self) -> bool {
        self.set.apply_saved
            && (self.write_allowed(DeviceKind::D5Next)
                || self.write_allowed(DeviceKind::Leakshield))
    }

    /// Gan nguon co thanh phan cam bien de lay phan cung sidecar (fan/LED RAM).
    pub(crate) fn attach_source(self: &Arc<Self>, source: Arc<dyn LiveSource>) {
        source.set_write_gate(self.set.gate.clone());
        *lock(&self.source) = Some(Arc::clone(&source));
        self.fan_apply_allowed
            .store(self.set.apply_saved, Ordering::SeqCst);
        self.init_fan(&source);
        self.init_ram(&source);
    }

    pub(crate) fn lcd_is_open(&self) -> bool {
        self.lcd_open.load(Ordering::SeqCst)
    }

    pub(crate) fn live_is_running(&self) -> bool {
        self.live_running.load(Ordering::SeqCst)
    }

    fn ensure_lcd_device(&self) -> MutexGuard<'_, Option<LcdDevice>> {
        let mut g = lock(&self.lcd);
        if g.is_none() {
            let inner_log = Arc::clone(&self.inner);
            let log = Box::new(move |msg: &str| {
                let now = super::source::wall_now();
                let mut gi = lock(&inner_log);
                system::push_log(&mut gi, msg, now);
            });
            *g = Some(LcdDevice::new(
                Arc::clone(&self.set.hid),
                Arc::clone(&self.set.bulk),
                Arc::clone(&self.set.clock),
                Some(log),
            ));
        }
        g
    }

    fn open_lcd_if_needed(&self, pid: Option<u16>, need_bulk: bool) -> Result<(), mb_lcd::LcdError> {
        let mut g = self.ensure_lcd_device();
        let Some(dev) = g.as_mut() else {
            return Err(mb_lcd::LcdError::Lcd("Chưa kết nối thiết bị.".to_string()));
        };
        if !dev.is_open() || (need_bulk && !self.has_bulk_handle()) {
            dev.open(pid, need_bulk)?;
        }
        self.lcd_open.store(dev.is_open(), Ordering::SeqCst);
        Ok(())
    }

    /// `LcdDevice` khong co ham cho biet da mo bulk; `open` moi mo bulk neu can.
    /// Goi `open` khi da mo HID se dong/roi mo lai, giu hanh vi Python
    /// (`if not is_open: open`), con bulk thi `upload_jpeg` tu mo.
    fn has_bulk_handle(&self) -> bool {
        false
    }

    fn close_lcd(&self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        loop {
            match self.lcd.try_lock() {
                Ok(mut g) => {
                    if let Some(mut dev) = g.take() {
                        dev.close();
                    }
                    self.lcd_open.store(false, Ordering::SeqCst);
                    return;
                }
                Err(std::sync::TryLockError::Poisoned(p)) => {
                    let mut g = p.into_inner();
                    if let Some(mut dev) = g.take() {
                        dev.close();
                    }
                    self.lcd_open.store(false, Ordering::SeqCst);
                    return;
                }
                Err(std::sync::TryLockError::WouldBlock) => {
                    if Instant::now() >= deadline {
                        self.lcd_open.store(false, Ordering::SeqCst);
                        return;
                    }
                    thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }

    fn stop_live(&self, timeout: Duration) {
        self.live_running.store(false, Ordering::SeqCst);
        if self.manual {
            let live = lock(&self.manual_live).take();
            drop(live);
            return;
        }
        stop_slot(&self.live, timeout);
    }

    fn stop_slideshow(&self, timeout: Duration) {
        stop_slot(&self.slideshow, timeout);
    }

    fn stop_turzx(&self, timeout: Duration) {
        if self.manual {
            self.manual_turzx_active.store(false, Ordering::SeqCst);
            return;
        }
        let runner = {
            let g = self.turzx.lock().unwrap_or_else(|e| e.into_inner());
            g.clone()
        };
        let Some(r) = runner else { return };
        // TurzxRunner.stop tu co han cho; dat nho de shutdown khong treo lau.
        r.set_stop_timeout(timeout.as_secs_f64());
        r.stop();
    }

    /// Tao manager Aqua (lazy, nhu `_get_aqua_mgr`). Khong cham `Inner`.
    fn aqua_manager(&self) -> Arc<AquaManager> {
        let mut g = lock(&self.aqua);
        if let Some(m) = g.as_ref() {
            return Arc::clone(m);
        }
        let mgr = AquaManager::new(
            Box::new(SharedHidBus(Arc::clone(&self.set.hid))),
            Arc::clone(&self.set.clock),
            self.data_dir.clone(),
        );
        let mgr = mgr.with_tz_offset(self.tz_offset_secs);
        let arc = Arc::new(mgr);
        *g = Some(Arc::clone(&arc));
        arc
    }

    fn ensure_readers(&self) -> (Arc<D5NextReader>, Arc<LeakshieldReader>) {
        let mut g = lock(&self.readers);
        if let Some(r) = g.as_ref() {
            return (Arc::clone(&r.d5), Arc::clone(&r.leak));
        }
        let inner_log = Arc::clone(&self.inner);
        let mk_log = |inner_log: Arc<Mutex<Inner>>| {
            move |msg: &str| {
                let now = super::source::wall_now();
                let mut gi = lock(&inner_log);
                system::push_log(&mut gi, msg, now);
            }
        };
        let d5 = Arc::new(
            D5NextReader::new(
                Box::new(SharedHidBus(Arc::clone(&self.set.hid))),
                Arc::clone(&self.set.clock),
            )
            .with_log(mk_log(Arc::clone(&inner_log))),
        );
        let leak = Arc::new(
            LeakshieldReader::new(
                Box::new(SharedHidBus(Arc::clone(&self.set.hid))),
                Arc::clone(&self.set.clock),
            )
            .with_log(mk_log(inner_log)),
        );
        *g = Some(Readers {
            d5: Arc::clone(&d5),
            leak: Arc::clone(&leak),
        });
        (d5, leak)
    }

    fn start_readers(&self) {
        if self.readers_started.swap(true, Ordering::SeqCst) {
            return;
        }
        if self.manual {
            let _ = self.ensure_readers();
            self.manual_readers_active.store(true, Ordering::SeqCst);
            return;
        }
        let (d5, leak) = self.ensure_readers();
        let _ = d5.start();
        let _ = leak.start();
    }

    fn stop_readers(&self, timeout: Duration) {
        if self.manual {
            self.manual_readers_active.store(false, Ordering::SeqCst);
            return;
        }
        let pair = {
            let g = lock(&self.readers);
            g.as_ref().map(|r| (Arc::clone(&r.d5), Arc::clone(&r.leak)))
        };
        let Some((d5, leak)) = pair else { return };
        let deadline = Instant::now() + timeout;
        // Aqua reader threads can hang in a blocking HID read; run stop on a
        // helper thread and wait bounded, giong ban Python (join timeout).
        let h1 = thread::Builder::new()
            .name("StopD5".to_string())
            .spawn(move || d5.stop())
            .ok();
        let h2 = thread::Builder::new()
            .name("StopLeak".to_string())
            .spawn(move || leak.stop())
            .ok();
        let wait_one = |h: Option<JoinHandle<()>>| {
            if let Some(h) = h {
                while !h.is_finished() && Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(5));
                }
                if h.is_finished() {
                    let _ = h.join();
                }
            }
        };
        wait_one(h1);
        wait_one(h2);
    }

    pub(crate) fn ensure_turzx(&self, source: Arc<dyn LiveSource>) {
        let mut g = lock(&self.turzx);
        if g.is_some() {
            return;
        }
        let inner_applied = Arc::clone(&self.inner);
        let inner_draft = Arc::clone(&self.inner);
        let inner_rev = Arc::clone(&self.inner);
        let log_inner = Arc::clone(&self.inner);
        let log_source = Arc::clone(&source);
        let feed_inner = Arc::clone(&self.inner);
        let feed_source = Arc::clone(&source);
        let screen_source = Arc::clone(&source);
        let bus = Arc::clone(&self.set.bulk);
        let clock = Arc::clone(&self.set.clock);
        let host = RunnerHost {
            cfg_applied: Box::new(move || {
                let gi = lock(&inner_applied);
                gi.store.applied.clone()
            }),
            cfg_draft: Box::new(move || {
                let gi = lock(&inner_draft);
                gi.store.cfg.clone()
            }),
            cfg_version: Some(Box::new(move || {
                let gi = lock(&inner_rev);
                gi.store.revision()
            })),
            feed: Box::new(move |_now| {
                crate::backend::turzx::feed_build(&feed_inner, &feed_source)
            }),
            screen_factory: Box::new(move || {
                let tz = screen_source.tz_offset_secs();
                Ok(turzx_runner::screen_box(
                    Box::new(SharedBulkBus(Arc::clone(&bus))),
                    Arc::clone(&clock),
                    tz,
                ))
            }),
            log: Box::new(move |msg: &str| {
                let now = log_source.now();
                let mut gi = lock(&log_inner);
                system::push_log(&mut gi, msg, now);
            }),
        };
        let font_dir = self.root.join("turzx").join("fonts");
        let renderer = Renderer::new(&self.root, &font_dir).with_tz(self.tz_offset_secs);
        let runner = TurzxRunner::new(host, renderer, Arc::clone(&self.set.clock));
        runner.set_stop_timeout(1.5);
        *g = Some(Arc::new(runner));
    }

    fn build_live_runner(&self, cfg_snapshot: Value) -> (LiveRunner, Arc<RunnerClock>) {
        let clock = Arc::new(RunnerClock::new());
        let mut runner = LiveRunner::new(cfg_snapshot, clock.clone());
        let log_inner = Arc::clone(&self.inner);
        let cb_inner = Arc::clone(&self.inner);
        runner.set_log(move |msg| {
            let now = super::source::wall_now();
            let mut gi = lock(&log_inner);
            system::push_log(&mut gi, msg, now);
        });
        runner.set_on_update(move |rows| {
            let mut gi = lock(&cb_inner);
            if gi.quitting {
                return;
            }
            let arr: Vec<Value> = rows
                .iter()
                .map(|(a, b)| json!([a.clone(), b.clone()]))
                .collect();
            gi.hub["mb_rows"] = Value::Array(arr);
        });
        (runner, clock)
    }

    /// Mo LiveRunner: manual (test parity, khong luong) hoac luong nen that.
    pub(crate) fn start_live(self: &Arc<Self>, source: Arc<dyn LiveSource>) {
        let cfg_snapshot = {
            let g = lock(&self.inner);
            g.store.cfg.clone()
        };
        let (mut runner, mclock) = self.build_live_runner(cfg_snapshot);
        if self.manual {
            let began = {
                let mut gl = lock(&self.lcd);
                match gl.as_mut() {
                    Some(dev) => match runner.begin(dev) {
                        Ok(()) => true,
                        Err(e) => {
                            let now = super::source::wall_now();
                            let mut gi = lock(&self.inner);
                            system::push_log(
                                &mut gi,
                                &format!("Lỗi live: {}", e.message()),
                                now,
                            );
                            false
                        }
                    },
                    None => false,
                }
            };
            if began {
                let fps_lease = if runner.uses_fps() {
                    match self.fps_users.acquire(&source) {
                        Ok(lease) => Some(lease),
                        Err(e) => {
                            self.log_msg(&format!("FPS: không bật được ({e})"));
                            None
                        }
                    }
                } else {
                    None
                };
                *lock(&self.manual_live) = Some(ManualLive {
                    runner,
                    clock: mclock,
                    source,
                    _fps_lease: fps_lease,
                });
                self.live_running.store(true, Ordering::SeqCst);
            }
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let slot_running = Arc::clone(&self.live_running);
        // flag true ngay khi spawn thanh cong de telemetry thay dung.
        self.live_running.store(true, Ordering::SeqCst);
        let lcd = Arc::clone(&self.lcd);
        let inner = Arc::clone(&self.inner);
        let log_inner_err = Arc::clone(&self.inner);
        let this = Arc::clone(self);
        let spawned = thread::Builder::new()
            .name("LiveRunner".to_string())
            .spawn(move || {
                struct Clear(Arc<AtomicBool>);
                impl Drop for Clear {
                    fn drop(&mut self) {
                        self.0.store(false, Ordering::SeqCst);
                    }
                }
                let _clear = Clear(slot_running);
                let runner = &mut runner;
                let clock = mclock;
                // begin trong luong (giong LiveRunner._run)
                let began = {
                    let mut gl = lock(&lcd);
                    match gl.as_mut() {
                        Some(dev) => match runner.begin(dev) {
                            Ok(()) => true,
                            Err(e) => {
                                let now = super::source::wall_now();
                                let mut gi = lock(&log_inner_err);
                                system::push_log(
                                    &mut gi,
                                    &format!("Lỗi live: {}", e.message()),
                                    now,
                                );
                                false
                            }
                        },
                        None => false,
                    }
                };
                if !began {
                    return;
                }
                let _fps_lease = if runner.uses_fps() {
                    match this.fps_users.acquire(&source) {
                        Ok(lease) => Some(lease),
                        Err(e) => {
                            this.log_msg(&format!("FPS: không bật được ({e})"));
                            None
                        }
                    }
                } else {
                    None
                };
                let mut fixed = FixedSensor(Value::Object(Map::new()));
                while !stop_thread.load(Ordering::SeqCst) {
                    let cfg = {
                        let gi = lock(&inner);
                        sensor_config(&gi)
                    };
                    let data = source.read_sensors(&cfg);
                    fixed.0 = if data.is_object() {
                        data
                    } else {
                        Value::Object(Map::new())
                    };
                    {
                        let mut gl = match lcd.try_lock() {
                            Ok(g) => g,
                            Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
                            Err(std::sync::TryLockError::WouldBlock) => {
                                sleep_stop(&stop_thread, 0.05);
                                continue;
                            }
                        };
                        let Some(dev) = gl.as_mut() else { break };
                        let _ = runner.step(dev, &mut fixed);
                    }
                    let wait = clock.take_sleep().unwrap_or(0.2).max(0.2);
                    sleep_stop(&stop_thread, wait);
                }
            });
        match spawned {
            Ok(h) => {
                let mut g = lock(&self.live);
                g.stop = Some(stop);
                g.handle = Some(h);
            }
            Err(_) => {
                self.live_running.store(false, Ordering::SeqCst);
            }
        }
    }

    /// Mot loat vong runner trong che do test parity (khong mo luong nen).
    /// Chay xong thi ket thuc LiveRunner nhu luong Python ket thuc sau N vong.
    pub(crate) fn step_manual(&self, rounds: usize) {
        if !self.manual {
            return;
        }
        let live = lock(&self.manual_live).take();
        if let Some(mut ml) = live {
            let mut fixed = FixedSensor(Value::Object(Map::new()));
            for _ in 0..rounds {
                let cfg = {
                    let gi = lock(&self.inner);
                    sensor_config(&gi)
                };
                let data = ml.source.read_sensors(&cfg);
                fixed.0 = if data.is_object() {
                    data
                } else {
                    Value::Object(Map::new())
                };
                let mut gl = lock(&self.lcd);
                if let Some(dev) = gl.as_mut() {
                    let _ = ml.runner.step(dev, &mut fixed);
                    let _ = ml.clock.take_sleep();
                }
            }
            self.live_running.store(false, Ordering::SeqCst);
        }
        if rounds > 0 && self.manual_readers_active.load(Ordering::SeqCst) {
            let (d5, leak) = self.ensure_readers();
            for _ in 0..rounds {
                d5.step();
                leak.step();
            }
        }
        self.step_manual_led_fan(rounds);
        if rounds > 0 && self.manual_turzx_active.load(Ordering::SeqCst) {
            let runner = { lock(&self.turzx).clone() };
            if let Some(r) = runner {
                for _ in 0..rounds {
                    r.step(&NeverStop);
                }
            }
        }
    }

    fn turzx_info(&self) -> Value {
        let g = lock(&self.turzx);
        match g.as_ref() {
            Some(r) => r.info(),
            None => json!({"connected": false, "firmware": "", "mode": "", "active": "", "state": "idle", "error": ""}),
        }
    }

    fn d5_snapshot(&self) -> Value {
        let (d5, _) = self.ensure_readers();
        d5.snapshot()
    }

    fn leak_snapshot(&self) -> Value {
        let (_, leak) = self.ensure_readers();
        leak.snapshot()
    }

    // ------------------------------------------------------------ LED main --

    fn init_mb_temp(self: &Arc<Self>) {
        let runner = self.new_mb_temp();
        *lock(&self.mb_temp) = Some(runner);
    }

    fn new_mb_temp(self: &Arc<Self>) -> Arc<MbTempRunner> {
        let inner_cfg = Arc::clone(&self.inner);
        let cfg_get = Box::new(move || -> Value {
            let mut g = lock(&inner_cfg);
            let mut applied = g.store.applied.clone();
            match fill_aura_cfg(&mut applied) {
                Ok(v) => {
                    g.store.applied = applied;
                    v
                }
                Err(_) => Value::Object(Map::new()),
            }
        });
        let weak_rd = Arc::downgrade(self);
        let read_temp = Box::new(move |source: &str| -> Option<f64> {
            weak_rd.upgrade().and_then(|d| d.read_led_temp(source))
        });
        let inner_log = Arc::clone(&self.inner);
        let log = Box::new(move |msg: &str| {
            let now = super::source::wall_now();
            let mut g = lock(&inner_log);
            system::push_log(&mut g, msg, now);
        });
        let inner_alarm = Arc::clone(&self.inner);
        let water_alarm = Box::new(move || -> bool {
            let g = lock(&inner_alarm);
            g.hub
                .get("water_alarm")
                .map(|v| v.as_object().map(|o| !o.is_empty()).unwrap_or(false))
                .unwrap_or(false)
        });
        let weak_sample = Arc::downgrade(self);
        let on_sample = Box::new(move |sample: &TempSample| {
            if let Some(d) = weak_sample.upgrade() {
                d.on_mb_temp_sample(sample);
            }
        });
        Arc::new(MbTempRunner::new(
            Arc::clone(&self.aura),
            cfg_get,
            read_temp,
            log,
            Arc::clone(&self.set.clock),
            Some(water_alarm),
            Some(on_sample),
        ))
    }

    fn on_mb_temp_sample(&self, sample: &TempSample) {
        let hexc = format!(
            "#{:02x}{:02x}{:02x}",
            sample.rgb.0, sample.rgb.1, sample.rgb.2
        );
        let t_val = match sample.t {
            Some(v) => num(astryx_core::py::round_nd(v, 1)),
            None => Value::Null,
        };
        let ema_val = match sample.ema {
            Some(v) => num(astryx_core::py::round_nd(v, 1)),
            None => Value::Null,
        };
        let mut rgb = [sample.rgb.0, sample.rgb.1, sample.rgb.2];
        {
            let mut g = lock(&self.inner);
            g.hub["mb_temp_sample"] = json!({
                "temp": t_val,
                "ema": ema_val,
                "color": hexc,
                "source": sample.source,
                "alarm": sample.alarm,
            });
            let mut applied = g.store.applied.clone();
            let mut use_sync = false;
            let mut alarm_flash = true;
            if let Ok(rl) = core_ram_led::fill_cfg(&mut applied) {
                let enabled = rl.get("enabled").and_then(Value::as_bool).unwrap_or(false);
                let sync = rl.get("sync_mb").and_then(Value::as_bool).unwrap_or(false);
                use_sync = enabled && sync;
            }
            if let Ok(m) = fill_aura_cfg(&mut applied) {
                alarm_flash = as_bool(
                    m.get("temp").and_then(|t| t.get("alarm_flash")),
                    true,
                );
            }
            g.store.applied = applied;
            if !use_sync {
                return;
            }
            if sample.alarm && sample.source == "water" && alarm_flash {
                rgb = [255, 0, 0];
            }
        }
        if let Some(f) = self.ram_follower() {
            f.submit(rgb);
        }
    }

    fn ram_follower(&self) -> Option<Arc<RamLedFollower>> {
        self.ram_follower.get().cloned()
    }

    pub(crate) fn mb_temp_running(&self) -> bool {
        if self.manual {
            self.mb_temp_active.load(Ordering::SeqCst)
        } else {
            lock(&self.mb_temp)
                .as_ref()
                .map(|r| r.running())
                .unwrap_or(false)
        }
    }

    pub(crate) fn start_mb_temp(self: &Arc<Self>) {
        if self.manual {
            let fresh = self.new_mb_temp();
            *lock(&self.mb_temp) = Some(fresh);
            self.mb_temp_active.store(true, Ordering::SeqCst);
            return;
        }
        let runner = {
            let mut g = lock(&self.mb_temp);
            if g.is_none() {
                *g = Some(self.new_mb_temp());
            }
            g.as_ref().cloned()
        };
        if let Some(r) = runner {
            r.set_stop_timeout(1.0);
            r.start();
        }
    }

    pub(crate) fn stop_mb_temp(&self) {
        if self.manual {
            self.mb_temp_active.store(false, Ordering::SeqCst);
            *lock(&self.mb_temp) = None;
            return;
        }
        let runner = lock(&self.mb_temp).as_ref().cloned();
        if let Some(r) = runner {
            r.set_stop_timeout(1.0);
            r.stop();
        }
    }

    pub(crate) fn aura_is_open(&self) -> bool {
        self.aura.is_open()
    }

    pub(crate) fn fan_is_open(&self) -> bool {
        self.fan_ctrl
            .get()
            .map(|c| c.is_open())
            .unwrap_or(false)
    }

    pub(crate) fn fan_snapshot_json(&self) -> Value {
        let snap = lock(&self.fan_runner)
            .as_ref()
            .map(|r| r.last_snapshot())
            .unwrap_or_default();
        channels_json(&snap)
    }

    pub(crate) fn mb_temp_sample_value(&self) -> Value {
        lock(&self.inner)
            .hub
            .get("mb_temp_sample")
            .cloned()
            .unwrap_or(Value::Null)
    }

    // ------------------------------------------------------------ cam bien --

    fn merged_sensor_data(&self) -> Value {
        let source = lock(&self.source).clone();
        let Some(source) = source else {
            return Value::Object(Map::new());
        };
        let cfg = {
            let g = lock(&self.inner);
            sensor_config(&g)
        };
        let data = source.read_sensors(&cfg);
        if data.is_object() {
            data
        } else {
            Value::Object(Map::new())
        }
    }

    fn gpu_temp(&self) -> Option<f64> {
        let hub = {
            let g = lock(&self.inner);
            g.hub.get("gpu_sample").cloned().unwrap_or(Value::Null)
        };
        if let Some(v) = pair_num(hub.get("temp")) {
            return Some(v);
        }
        let source = lock(&self.source).clone()?;
        let smp = source.gpu_sample();
        pair_num(smp.get("temp"))
    }

    fn read_led_temp(&self, source: &str) -> Option<f64> {
        let src = source.trim().to_lowercase();
        match src.as_str() {
            "water" => {
                let now = self.set.clock.wall();
                let hist = {
                    let g = lock(&self.inner);
                    g.hub.get("water_hist").cloned().unwrap_or_else(|| json!([]))
                };
                let mut args = vec![hist, num(now), num(10.0)];
                match core_aura::eval("fresh_water_temp", &mut args) {
                    Ok(Value::Number(n)) => n.as_f64().filter(|v| v.is_finite()),
                    _ => None,
                }
            }
            "gpu" => self.gpu_temp(),
            "max" => {
                let cpu = self.read_cpu_temp();
                let gpu = self.gpu_temp();
                match (cpu, gpu) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (Some(a), None) => Some(a),
                    (None, Some(b)) => Some(b),
                    (None, None) => None,
                }
            }
            _ => self.read_cpu_temp(),
        }
    }

    fn read_cpu_temp(&self) -> Option<f64> {
        let data = self.merged_sensor_data();
        let val = pair_num(data.get(VIRTUAL_CPU));
        if let Some(v) = val {
            let now = self.set.clock.wall();
            let mut g = lock(&self.inner);
            g.hub["cpu_temp"] = num(v);
            g.hub["temp_ts"] = num(now);
            return Some(v);
        }
        let now = self.set.clock.wall();
        let g = lock(&self.inner);
        let cached = pair_num(g.hub.get("cpu_temp"));
        let ts = pair_num(g.hub.get("temp_ts")).unwrap_or(0.0);
        if let Some(v) = cached {
            if now - ts < super::TEMP_CACHE_TTL {
                return Some(v);
            }
        }
        None
    }

    fn read_fan_temps(&self) -> Value {
        let data = self.merged_sensor_data();
        let gpu = self.gpu_temp();
        let ssd = {
            let snap = lock(&self.source)
                .clone()
                .map(|source| source.storage_snapshot(false))
                .unwrap_or(Value::Null);
            let age = snap.get("age").and_then(Value::as_f64);
            if age.map(|a| a < 20.0).unwrap_or(false) {
                snap.get("drives")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|d| pair_num(d.get("temp")))
                            .fold(None, |acc: Option<f64>, v| {
                                Some(acc.map(|a| a.max(v)).unwrap_or(v))
                            })
                    })
                    .flatten()
            } else {
                None
            }
        };
        let now = self.set.clock.wall();
        let mut out = Map::new();
        {
            let mut g = lock(&self.inner);
            let cpu = pair_num(data.get(VIRTUAL_CPU));
            let ram = pair_num(data.get(VIRTUAL_RAM));
            let water = pair_num(data.get(VIRTUAL_WATER));
            if let Some(v) = cpu {
                out.insert("cpu".to_string(), num(v));
            }
            if let Some(v) = ram {
                out.insert("ram".to_string(), num(v));
            }
            if let Some(v) = water {
                out.insert("water".to_string(), num(v));
            }
            if let Some(v) = cpu {
                g.hub["cpu_temp"] = num(v);
            }
            if let Some(v) = ram {
                g.hub["ram_temp"] = num(v);
            }
            if cpu.is_some() || ram.is_some() {
                g.hub["temp_ts"] = num(now);
            }
            let _ = update_water_state(&mut g, &data, now);
            if !out.contains_key("cpu") {
                let cached = pair_num(g.hub.get("cpu_temp"));
                let ts = pair_num(g.hub.get("temp_ts")).unwrap_or(0.0);
                if let Some(v) = cached {
                    if now - ts < super::TEMP_CACHE_TTL {
                        out.insert("cpu".to_string(), num(v));
                    }
                }
            }
            if !out.contains_key("ram") {
                let cached = pair_num(g.hub.get("ram_temp"));
                let ts = pair_num(g.hub.get("temp_ts")).unwrap_or(0.0);
                if let Some(v) = cached {
                    if now - ts < super::TEMP_CACHE_TTL {
                        out.insert("ram".to_string(), num(v));
                    }
                }
            }
        }
        if let Some(v) = gpu {
            out.insert("gpu".to_string(), num(v));
        }
        if let Some(v) = ssd {
            out.insert("ssd".to_string(), num(v));
        }
        Value::Object(out)
    }

    fn on_fan_sample(&self, snap: &[FanChannel], temps: &Value, targets: &Value) {
        let snap_json = channels_json(snap);
        let mut g = lock(&self.inner);
        g.hub["fan_snap"] = snap_json;
        g.hub["fan_temps"] = temps.clone();
        g.hub["fan_targets"] = targets.clone();
        if let Some(obj) = temps.as_object() {
            let now = self.set.clock.wall();
            if let Some(cpu) = pair_num(obj.get("cpu")) {
                g.hub["cpu_temp"] = num(cpu);
                g.hub["temp_ts"] = num(now);
            }
            if let Some(ram) = pair_num(obj.get("ram")) {
                g.hub["ram_temp"] = num(ram);
                g.hub["temp_ts"] = num(now);
            }
        }
    }

    // ------------------------------------------------------------ fan/ram ----

    fn init_fan(self: &Arc<Self>, source: &Arc<dyn LiveSource>) {
        if !self.set.gate.is_open(DeviceKind::Fan) {
            return;
        }
        let Some(hw) = source.fan_hardware(self.set.gate.clone()) else {
            return;
        };
        let inner_log = Arc::clone(&self.inner);
        let log = Box::new(move |msg: &str| {
            let now = super::source::wall_now();
            let mut g = lock(&inner_log);
            system::push_log(&mut g, msg, now);
        });
        let ctrl = Arc::new(FanController::new(hw, log));
        if self.fan_ctrl.set(Arc::clone(&ctrl)).is_err() {
            return;
        }
        let runner = self.build_fan_runner(Arc::clone(&ctrl));
        *lock(&self.fan_runner) = Some(runner);
    }

    fn build_fan_runner(self: &Arc<Self>, ctrl: Arc<FanController>) -> Arc<FanRunner> {
        let weak_cfg = Arc::downgrade(self);
        let inner_cfg = Arc::clone(&self.inner);
        let cfg_get = Box::new(move || -> Value {
            let mut g = lock(&inner_cfg);
            let mut applied = g.store.applied.clone();
            let filled = match core_fan::fill_cfg(&mut applied, &json!(7)) {
                Ok(v) => v,
                Err(_) => Value::Object(Map::new()),
            };
            g.store.applied = applied;
            let allow = weak_cfg
                .upgrade()
                .map(|d| d.fan_apply_allowed.load(Ordering::SeqCst))
                .unwrap_or(false);
            if allow {
                filled
            } else {
                bios_only_cfg(filled)
            }
        });
        let weak_temps = Arc::downgrade(self);
        let read_temps = Box::new(move || -> Value {
            weak_temps
                .upgrade()
                .map(|d| d.read_fan_temps())
                .unwrap_or_else(|| json!({}))
        });
        let inner_log = Arc::clone(&self.inner);
        let log = Box::new(move |msg: &str| {
            let now = super::source::wall_now();
            let mut g = lock(&inner_log);
            system::push_log(&mut g, msg, now);
        });
        let weak_sample = Arc::downgrade(self);
        let on_sample = Box::new(
            move |snap: &[FanChannel], temps: &Value, targets: &Value| {
                if let Some(d) = weak_sample.upgrade() {
                    d.on_fan_sample(snap, temps, targets);
                }
            },
        );
        let inner_alarm = Arc::clone(&self.inner);
        let water_alarm = Box::new(move || -> bool {
            let g = lock(&inner_alarm);
            g.hub
                .get("water_alarm")
                .and_then(|v| v.get("type"))
                .and_then(Value::as_str)
                == Some("temp")
        });
        Arc::new(FanRunner::new(
            ctrl,
            cfg_get,
            read_temps,
            log,
            Arc::clone(&self.set.clock),
            Some(on_sample),
            Some(water_alarm),
        ))
    }

    fn init_ram(self: &Arc<Self>, source: &Arc<dyn LiveSource>) {
        if !self.set.gate.is_open(DeviceKind::RamLed) {
            return;
        }
        let Some(bus) = source.ene_bus(self.set.gate.clone()) else {
            return;
        };
        let inner_log = Arc::clone(&self.inner);
        let log = Box::new(move |msg: &str| {
            let now = super::source::wall_now();
            let mut g = lock(&inner_log);
            system::push_log(&mut g, msg, now);
        });
        let ene = Arc::new(EneDram::new(bus, Arc::clone(&self.set.clock), log));
        if self.ram_led.set(ene).is_err() {
            return;
        }
        let weak_write = Arc::downgrade(self);
        let write_fn = Box::new(move |rgb: [u8; 3]| -> Result<(), String> {
            match weak_write.upgrade() {
                Some(d) => d.ram_follow_write(rgb),
                None => Ok(()),
            }
        });
        let inner_log = Arc::clone(&self.inner);
        let log = Box::new(move |msg: &str| {
            let now = super::source::wall_now();
            let mut g = lock(&inner_log);
            system::push_log(&mut g, msg, now);
        });
        let follower = RamLedFollower::new(
            Arc::clone(&self.set.clock),
            write_fn,
            log,
            self.manual,
        );
        let _ = self.ram_follower.set(follower);
    }

    fn ram_follow_write(&self, rgb: [u8; 3]) -> Result<(), String> {
        let hex = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
        let applied = {
            let add = lock(&self.inner);
            add.store.applied.clone()
        };
        let res = core_ram_led::resolve(&applied, &Value::String(hex))
            .map_err(|e| e.msg)?;
        if !res.get("enabled").and_then(Value::as_bool).unwrap_or(false) {
            return Ok(());
        }
        let effect = res
            .get("effect")
            .and_then(Value::as_str)
            .unwrap_or("static")
            .to_string();
        let colors = Value::Array(vec![
            res.get("color").cloned().unwrap_or_else(|| json!([255, 255, 255]))
        ]);
        let speed = as_int(res.get("speed"), 2);
        let brightness = as_int(res.get("brightness"), 100);
        let Some(ene) = self.ram_led.get() else {
            return Err(self.missing_ram_msg());
        };
        if effect == "off" {
            ene.off().map_err(|e| ram_error_text(&e))
        } else {
            ene.apply(&effect, &colors, speed, brightness)
                .map_err(|e| ram_error_text(&e))
        }
    }

    fn ram_apply_hw(&self, applied: Option<&Value>) -> Option<String> {
        let cfg = match applied {
            Some(v) => v.clone(),
            None => lock(&self.inner).store.applied.clone(),
        };
        let temp_color = {
            let g = lock(&self.inner);
            g.hub
                .get("mb_temp_sample")
                .and_then(|s| s.get("color"))
                .cloned()
                .unwrap_or(Value::Null)
        };
        let res = match core_ram_led::resolve(&cfg, &temp_color) {
            Ok(v) => v,
            Err(e) => {
                let msg = e.msg;
                self.log_msg(&format!("LED RAM lỗi: {msg}"));
                return Some(msg);
            }
        };
        if !res.get("enabled").and_then(Value::as_bool).unwrap_or(false) {
            return None;
        }
        let Some(ene) = self.ram_led.get() else {
            let msg = self.missing_ram_msg();
            self.log_msg(&format!("LED RAM lỗi: {msg}"));
            return Some(msg);
        };
        let effect = res
            .get("effect")
            .and_then(Value::as_str)
            .unwrap_or("off");
        let colors = Value::Array(vec![
            res.get("color").cloned().unwrap_or(Value::Null)
        ]);
        let speed = as_int(res.get("speed"), 2);
        let brightness = as_int(res.get("brightness"), 100);
        let out = if effect == "off" {
            ene.off().map_err(|e| ram_error_text(&e))
        } else {
            ene.apply(effect, &colors, speed, brightness)
                .map_err(|e| ram_error_text(&e))
        };
        match out {
            Ok(()) => None,
            Err(msg) => {
                self.log_msg(&format!("LED RAM lỗi: {msg}"));
                Some(msg)
            }
        }
    }

    fn ram_hw_off(&self) -> Result<(), String> {
        let Some(ene) = self.ram_led.get() else {
            return Err(self.missing_ram_msg());
        };
        ene.off().map_err(|e| ram_error_text(&e))
    }

    fn missing_ram_msg(&self) -> String {
        if self.set.allows(DeviceKind::RamLed) {
            "Chưa nối thiết bị LED RAM.".to_string()
        } else {
            lock_message(DeviceKind::RamLed)
        }
    }

    fn log_msg(&self, msg: &str) {
        let now = super::source::wall_now();
        let mut g = lock(&self.inner);
        system::push_log(&mut g, msg, now);
    }

    fn read_ram_detect(&self) -> Result<Vec<astryx_device::ram_led::EneDevice>, String> {
        let Some(ene) = self.ram_led.get() else {
            return Err(self.missing_ram_msg());
        };
        ene.detect().map_err(|e| ram_error_text(&e))
    }

    fn step_manual_led_fan(&self, rounds: usize) {
        if !self.manual || rounds == 0 {
            return;
        }
        if self.mb_temp_active.load(Ordering::SeqCst) {
            let runner = lock(&self.mb_temp).as_ref().cloned();
            if let Some(r) = runner {
                for _ in 0..rounds {
                    let stop = AtomicBool::new(false);
                    match r.step(&stop) {
                        Ok(Some(_)) => {}
                        _ => {
                            self.mb_temp_active.store(false, Ordering::SeqCst);
                            break;
                        }
                    }
                    if let Some(f) = self.ram_follower() {
                        let _ = f.step();
                    }
                }
            }
        } else if let Some(f) = self.ram_follower() {
            for _ in 0..rounds {
                let _ = f.step();
            }
        }
        if self.fan_manual_active.load(Ordering::SeqCst) {
            let runner = lock(&self.fan_runner).as_ref().cloned();
            if let Some(r) = runner {
                for _ in 0..rounds {
                    let stop = AtomicBool::new(false);
                    let _ = r.step(&stop);
                }
            }
        }
    }

    fn fan_touched(&self) -> bool {
        self.fan_ctrl
            .get()
            .map(|c| !c.touched().is_empty())
            .unwrap_or(false)
    }

    fn stop_fan(&self, restore_on_exit: bool) {
        let restore = restore_on_exit && self.fan_touched();
        self.fan_manual_active.store(false, Ordering::SeqCst);
        let runner = lock(&self.fan_runner).as_ref().cloned();
        if let Some(r) = runner {
            r.set_stop_timeout(1.0);
            r.stop(restore);
        }
    }

    fn ensure_fan_runner(self: &Arc<Self>) -> Option<Arc<FanRunner>> {
        let ctrl = self.fan_ctrl.get()?.clone();
        let mut slot = lock(&self.fan_runner);
        if slot.is_none() {
            *slot = Some(self.build_fan_runner(ctrl));
        }
        slot.as_ref().cloned()
    }

    pub(crate) fn start_fan_readonly(self: &Arc<Self>) {
        if self.fan_ctrl.get().is_none() {
            return;
        }
        let Some(runner) = self.ensure_fan_runner() else {
            return;
        };
        if self.manual {
            self.fan_manual_active.store(true, Ordering::SeqCst);
            return;
        }
        if !runner.running() {
            runner.set_stop_timeout(1.0);
            runner.start();
        }
    }

    /// Nguoi dung bam ap dung quat: bat runner (neu chua) va yeu cau ap ngay.
    pub(crate) fn fan_apply_now(self: &Arc<Self>) {
        if self.fan_ctrl.get().is_none() {
            return;
        }
        let Some(runner) = self.ensure_fan_runner() else {
            return;
        };
        if self.manual {
            self.fan_manual_active.store(true, Ordering::SeqCst);
            runner.apply_now();
        } else if !runner.running() {
            runner.set_stop_timeout(1.0);
            runner.start();
        } else {
            runner.apply_now();
        }
    }

    pub(crate) fn fan_identify_manual(&self, idx: i64) {
        let Some(runner) = lock(&self.fan_runner).as_ref().cloned() else {
            return;
        };
        runner.identify(idx, 75, 3.0);
    }

    pub(crate) fn fan_redetect(self: &Arc<Self>) {
        let Some(ctrl) = self.fan_ctrl.get().cloned() else {
            return;
        };
        if !self.manual {
            let Some(runner) = self.ensure_fan_runner() else {
                return;
            };
            runner.set_stop_timeout(1.0);
            let _ = runner.redetect();
            return;
        }
        let active = self.fan_manual_active.load(Ordering::SeqCst);
        match ctrl.open(true) {
            Ok((name, cnt)) => {
                self.log_msg(&format!(
                    "Fan main: phát hiện {name} ({cnt} kênh PWM)."
                ));
                let fresh = self.build_fan_runner(ctrl);
                if active {
                    fresh.apply_now();
                    self.fan_manual_active.store(true, Ordering::SeqCst);
                } else {
                    // Giong Python: redetect xong thi bat runner (che do doc
                    // truoc khi ap dung chi tra snapshot, khong ghi PWM).
                    fresh.apply_now();
                    self.fan_manual_active.store(true, Ordering::SeqCst);
                }
                *lock(&self.fan_runner) = Some(fresh);
            }
            Err(e) => {
                self.log_msg(&format!(
                    "Fan main: lỗi dò phần cứng: {}",
                    fan_error_text(&e)
                ));
            }
        }
    }
}

fn ram_error_text(e: &RamLedError) -> String {
    match e {
        RamLedError::WriteLocked(k) => lock_message(*k),
        _ => e.message(),
    }
}

fn fan_error_text(e: &FanError) -> String {
    match e {
        FanError::WriteLocked(k) => lock_message(*k),
        _ => e.message(),
    }
}

fn aura_error_text(e: &AuraError) -> String {
    match e {
        AuraError::WriteLocked(k) => lock_message(*k),
        _ => e.message(),
    }
}

fn pair_num(v: Option<&Value>) -> Option<f64> {
    let v = v?;
    let raw = match v {
        Value::Array(a) => a.first()?,
        other => other,
    };
    match raw {
        Value::Number(n) => n.as_f64().filter(|f| f.is_finite()),
        Value::String(s) => s.trim().parse::<f64>().ok().filter(|f| f.is_finite()),
        _ => None,
    }
}

fn channels_json(channels: &[FanChannel]) -> Value {
    Value::Array(
        channels
            .iter()
            .map(|c| {
                json!({
                    "id": c.id,
                    "idx": c.idx,
                    "hw_name": c.hw_name,
                    "rpm": c.rpm,
                    "pwm": c.pwm,
                    "ctrl_mode": c.ctrl_mode,
                    "has_ctrl": c.has_ctrl,
                })
            })
            .collect(),
    )
}

fn bios_only_cfg(mut cfg: Value) -> Value {
    if let Some(chs) = cfg.get_mut("channels").and_then(Value::as_object_mut) {
        for ch in chs.values_mut() {
            if let Some(cm) = ch.as_object_mut() {
                cm.insert("mode".to_string(), Value::String("bios".to_string()));
            }
        }
    }
    cfg
}

fn update_water_state(g: &mut Inner, data: &Value, now: f64) -> Value {
    Controller::sync_hub_config(g);
    let mut args = vec![g.hub.clone(), data.clone(), num(now)];
    let _ = astryx_core::hub::eval("_update_water", &mut args);
    if let Some(state) = args.first() {
        if let Some(m) = state.as_object() {
            for k in ["water_hist", "water_alarm", "logs", "prev_net", "prev_disk"] {
                if let Some(v) = m.get(k) {
                    g.hub[k] = v.clone();
                }
            }
        }
    }
    super::drain_core_logs(g, now);
    g.hub.get("water_alarm").cloned().unwrap_or(Value::Null)
}

fn mb_led_need_run(d: &Arc<Devices>, m: &Value) -> bool {
    let fw = d.aura.fw();
    let fw_val = if !fw.is_empty() {
        Value::String(fw)
    } else {
        m.get("fw").cloned().unwrap_or_else(|| json!(""))
    };
    let mut args = vec![m.clone(), fw_val];
    core_aura::eval("needs_runner", &mut args)
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

fn fill_aura_cfg(cfg: &mut Value) -> Result<Value, astryx_core::aura::Error> {
    let mut args = vec![cfg.clone()];
    let out = core_aura::eval("fill_cfg", &mut args)?;
    if let Some(v) = args.first() {
        *cfg = v.clone();
    }
    Ok(out)
}

fn py_opt_only_id(v: Option<&Value>) -> Option<String> {
    match v {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                None
            } else {
                Some(t.to_string())
            }
        }
        Some(Value::Bool(b)) => Some(if *b { "True" } else { "False" }.to_string()),
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(other) => {
            let s = py_str_value(other).trim().to_string();
            if s.is_empty() {
                None
            } else {
                Some(s)
            }
        }
    }
}

fn py_repr_quote(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::new();
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn py_int_arg(v: Option<&Value>) -> Result<i64, String> {
    match v {
        Some(Value::Bool(b)) => Ok(if *b { 1 } else { 0 }),
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                Ok(i)
            } else if let Some(u) = n.as_u64() {
                i64::try_from(u).map_err(|_| "OverflowError: int too large".to_string())
            } else if let Some(f) = n.as_f64() {
                if f.is_nan() {
                    Err("cannot convert float NaN to integer".to_string())
                } else if f.is_infinite() {
                    Err("cannot convert float infinity to integer".to_string())
                } else {
                    Ok(f.trunc() as i64)
                }
            } else {
                Err("invalid number".to_string())
            }
        }
        Some(Value::String(s)) => s
            .trim()
            .parse::<i64>()
            .map_err(|_| format!("invalid literal for int() with base 10: {}", py_repr_quote(s))),
        Some(other) => Err(format!(
            "int() argument must be a string, a bytes-like object or a real number, not '{}'",
            match other {
                Value::Null => "NoneType",
                Value::Bool(_) => "bool",
                Value::Number(n) => {
                    if n.is_f64() {
                        "float"
                    } else {
                        "int"
                    }
                }
                Value::String(_) => "str",
                Value::Array(_) => "list",
                Value::Object(_) => "dict",
            }
        )),
        None => Err(
            "int() argument must be a string, a bytes-like object or a real number, not 'NoneType'"
                .to_string(),
        ),
    }
}

// ------------------------------------------------------------ DeviceSource --

/// Boc `LiveSource` goc de d5/leak/turzx lay so tu thiet bi; cac phuong thuc
/// khac chuyen thang xuong nguon goc. Giu `Weak<Devices>` de tranh vong tham chieu.
pub(crate) struct DeviceSource {
    inner: Arc<dyn LiveSource>,
    devices: Weak<Devices>,
}

impl DeviceSource {
    pub(crate) fn new(
        inner: Arc<dyn LiveSource>,
        devices: Weak<Devices>,
    ) -> DeviceSource {
        DeviceSource { inner, devices }
    }

    fn devices(&self) -> Option<Arc<Devices>> {
        self.devices.upgrade()
    }
}

impl LiveSource for DeviceSource {
    fn set_write_gate(&self, gate: WriteGate) {
        self.inner.set_write_gate(gate);
    }

    fn fan_hardware(&self, gate: WriteGate) -> Option<Arc<dyn astryx_device::fan::FanHardware>> {
        self.inner.fan_hardware(gate)
    }

    fn ene_bus(&self, gate: WriteGate) -> Option<Arc<dyn astryx_device::ram_led::EneBus>> {
        self.inner.ene_bus(gate)
    }

    fn read_sensor_parts(&self, cfg: &SensorConfig) -> Value {
        let mut parts = self.inner.read_sensor_parts(cfg);
        if let Some(d) = self.devices() {
            if !parts.is_object() {
                parts = sensor_merge::empty_parts();
            }
            let (d5, leak) = d.ensure_readers();
            if let Some(m) = parts.as_object_mut() {
                m.insert("d5".to_string(), d5.snapshot());
                m.insert("leak".to_string(), leak.snapshot());
            }
        }
        parts
    }

    fn read_sensors(&self, cfg: &SensorConfig) -> Value {
        let parts = self.read_sensor_parts(cfg);
        match sensor_merge::merge(&parts, cfg) {
            Ok(v) => v,
            Err(_) => Value::Object(Map::new()),
        }
    }

    fn gpu_sample(&self) -> Value {
        self.inner.gpu_sample()
    }
    fn ram_snapshot(&self) -> Value {
        self.inner.ram_snapshot()
    }
    fn storage_snapshot(&self, with_hist: bool) -> Value {
        self.inner.storage_snapshot(with_hist)
    }
    fn sensors_ready(&self) -> bool {
        self.inner.sensors_ready()
    }
    fn set_ram_active(&self, on: bool) {
        self.inner.set_ram_active(on)
    }
    fn set_storage(&self, interval: f64) {
        self.inner.set_storage(interval)
    }
    fn read_storage_once(&self) {
        self.inner.read_storage_once()
    }
    fn diag_sensors(&self, now: f64) -> Vec<String> {
        self.inner.diag_sensors(now)
    }
    fn system_theme(&self) -> String {
        self.inner.system_theme()
    }
    fn autostart_enabled(&self) -> bool {
        self.inner.autostart_enabled()
    }
    fn detect_system(&self, now: f64) -> Value {
        self.inner.detect_system(now)
    }
    fn top_memory_processes(&self, limit: usize) -> Vec<Value> {
        self.inner.top_memory_processes(limit)
    }
    fn conflicting_software(&self) -> Vec<String> {
        self.inner.conflicting_software()
    }
    fn memory_status(&self) -> Option<Value> {
        self.inner.memory_status()
    }
    fn diag_startup(&self) -> Vec<String> {
        self.inner.diag_startup()
    }
    fn diag_vendor_leftovers(&self) -> Vec<String> {
        self.inner.diag_vendor_leftovers()
    }
    fn fan_snap(&self) -> Value {
        match self.devices() {
            Some(d) => d.fan_snapshot_json(),
            None => self.inner.fan_snap(),
        }
    }
    fn psutil_snapshot(&self) -> Option<Value> {
        self.inner.psutil_snapshot()
    }
    fn quota_block(&self, override_path: Option<&str>, now: f64) -> Option<Value> {
        self.inner.quota_block(override_path, now)
    }
    fn quota_block_with_logs(
        &self,
        override_path: Option<&str>,
        now: f64,
    ) -> (Option<Value>, Vec<String>) {
        self.inner.quota_block_with_logs(override_path, now)
    }
    fn d5_snapshot(&self) -> Value {
        match self.devices() {
            Some(d) => d.d5_snapshot(),
            None => self.inner.d5_snapshot(),
        }
    }
    fn leak_snapshot(&self) -> Value {
        match self.devices() {
            Some(d) => d.leak_snapshot(),
            None => self.inner.leak_snapshot(),
        }
    }
    fn aquasuite_running(&self) -> bool {
        self.inner.aquasuite_running()
    }
    fn aquasuite_window_running(&self) -> bool {
        self.inner.aquasuite_window_running()
    }
    fn aqua_service_running(&self) -> bool {
        self.inner.aqua_service_running()
    }
    fn aqua_helper_running(&self) -> bool {
        self.inner.aqua_helper_running()
    }
    fn system_uptime_secs(&self) -> f64 {
        self.inner.system_uptime_secs()
    }
    fn aqua_stop_suite(&self) -> Result<(), String> {
        self.inner.aqua_stop_suite()
    }
    fn turzx_info(&self) -> Value {
        match self.devices() {
            Some(d) => d.turzx_info(),
            None => self.inner.turzx_info(),
        }
    }
    fn fps_current(&self) -> Option<f64> {
        self.inner.fps_current()
    }
    fn fps_start(&self) -> Result<(), String> {
        self.inner.fps_start()
    }
    fn fps_stop(&self) {
        self.inner.fps_stop()
    }
    fn now(&self) -> f64 {
        self.inner.now()
    }
    fn mono(&self) -> f64 {
        self.inner.mono()
    }
    fn tz_offset_secs(&self) -> i64 {
        self.inner.tz_offset_secs()
    }
    fn shutdown(&self) {
        self.inner.shutdown()
    }
}

// ------------------------------------------------------------ RunnerClock ---

/// Dong ho cho LiveRunner/SlideshowRunner: `sleep` chi ghi lai yeu cau ngu,
/// vong ngoai moi ngu that va co the ngung som khi co stop.
struct RunnerClock {
    mono: Mutex<f64>,
    last: Mutex<Option<f64>>,
}

impl RunnerClock {
    fn new() -> RunnerClock {
        RunnerClock {
            mono: Mutex::new(0.0),
            last: Mutex::new(None),
        }
    }
    fn take_sleep(&self) -> Option<f64> {
        lock(&self.last).take()
    }
}

impl Clock for RunnerClock {
    fn monotonic(&self) -> f64 {
        *lock(&self.mono)
    }
    fn wall(&self) -> f64 {
        super::source::wall_now()
    }
    fn sleep(&self, seconds: f64) {
        let s = if seconds.is_finite() && seconds > 0.0 {
            seconds
        } else {
            0.0
        };
        *lock(&self.mono) += s;
        *lock(&self.last) = Some(s);
    }
}

/// Nguon cam bien da doc san cho mot vong LiveRunner (khong mo bo doc moi).
struct FixedSensor(Value);

impl astryx_device::mb_lcd::LiveSource for FixedSensor {
    fn read(&mut self) -> Result<Value, String> {
        Ok(self.0.clone())
    }
}

// ------------------------------------------------------------ Controller ops

fn parse_pid(v: Option<&Value>, default: Option<u16>) -> Option<u16> {
    match v {
        Some(Value::Number(n)) => {
            let i = n.as_i64().or_else(|| n.as_u64().and_then(|u| i64::try_from(u).ok()))?;
            if i > 0 && i <= u16::MAX as i64 {
                Some(i as u16)
            } else {
                default
            }
        }
        Some(Value::String(s)) => s.trim().parse::<u16>().ok(),
        _ => default,
    }
}

fn cfg_image_str(g: &Inner, key: &str) -> String {
    g.store
        .cfg
        .get("image")
        .and_then(|i| i.get(key))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn cfg_image_int(g: &Inner, key: &str, default: i64) -> i64 {
    as_int(g.store.cfg.get("image").and_then(|i| i.get(key)), default)
}

fn used_slots_in(dir: &Path) -> Vec<i64> {
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(dir) {
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().to_string();
            if let Some(rest) = name.strip_prefix("slot_") {
                if let Some(num_s) = rest.strip_suffix(".png") {
                    if let Ok(n) = num_s.parse::<i64>() {
                        out.push(n);
                    }
                }
            }
        }
    }
    out.sort_unstable();
    out
}

/// `str(x)` kieu Python cho du lieu JSON thuong (khong panic).
fn py_str_value(v: &Value) -> String {
    match v {
        Value::Null => "None".to_string(),
        Value::Bool(b) => {
            if *b {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().map(py_repr_value).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(o) => {
            let parts: Vec<String> = o
                .iter()
                .map(|(k, x)| format!("'{}': {}", k, py_repr_value(x)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

fn py_repr_value(v: &Value) -> String {
    match v {
        Value::String(s) => format!("'{}'", s.replace('\'', "\\'")),
        other => py_str_value(other),
    }
}

impl Controller {
    fn devices_ref(&self) -> Option<&Arc<Devices>> {
        self.devices.as_ref()
    }

    fn write_locked(&self, kind: DeviceKind) -> Option<Value> {
        let allowed = self
            .devices
            .as_ref()
            .map(|d| d.write_allowed(kind))
            .unwrap_or(false);
        if allowed {
            return None;
        }
        let msg = lock_message(kind);
        let now = self.source.now();
        let mut g = self.lock();
        system::push_log(&mut g, &msg, now);
        Some(json!({"ok": false, "error": msg}))
    }

    fn log_msg(&self, msg: &str) {
        let now = self.source.now();
        let mut g = self.lock();
        system::push_log(&mut g, msg, now);
    }

    pub(crate) fn lcd_open_hint(&self) -> bool {
        self.devices
            .as_ref()
            .map(|d| d.lcd_is_open())
            .unwrap_or(self.lock().lcd_open)
    }

    pub(crate) fn live_running_hint(&self) -> bool {
        self.devices
            .as_ref()
            .map(|d| d.live_is_running())
            .unwrap_or(false)
    }

    /// Mo man LCD neu chua mo (nhu `if not lcd_dev.is_open: open`).
    fn lcd_ensure_open(&self, need_bulk: bool) -> Result<(), mb_lcd::LcdError> {
        let Some(d) = self.devices_ref() else {
            return Err(mb_lcd::LcdError::Lcd(
                "Bản thử đang khoá ghi thiết bị màn LCD 5\" trên main (mb-lcd).".to_string(),
            ));
        };
        let pid = {
            let g = self.lock();
            parse_pid(g.store.cfg.get("pid"), None)
        };
        let mut g = d.ensure_lcd_device();
        let Some(dev) = g.as_mut() else {
            return Err(mb_lcd::LcdError::Lcd("Chưa kết nối thiết bị.".to_string()));
        };
        if !dev.is_open() {
            dev.open(pid, need_bulk)?;
        }
        d.lcd_open.store(dev.is_open(), Ordering::SeqCst);
        let mut gi = self.lock();
        gi.lcd_open = dev.is_open();
        Ok(())
    }

    fn lcd_stop_live(&self) {
        if let Some(d) = self.devices_ref() {
            d.stop_live(Duration::from_millis(800));
        }
    }

    fn lcd_stop_slideshow(&self) {
        if let Some(d) = self.devices_ref() {
            d.stop_slideshow(Duration::from_millis(500));
        }
    }

    fn lcd_start_live(&self) {
        let Some(d) = self.devices_ref() else { return };
        d.stop_live(Duration::from_millis(800));
        d.start_live(Arc::clone(&self.source));
    }

    /// Khoi dong lai man TURZX (nhu `_start_turzx_runner`).
    fn start_turzx_runner(&self) {
        let Some(d) = self.devices_ref() else { return };
        if !d.write_allowed(DeviceKind::Turzx) {
            return;
        }
        let runner = {
            let g = lock(&d.turzx);
            g.clone()
        };
        if let Some(r) = runner {
            if d.manual {
                d.manual_turzx_active.store(true, Ordering::SeqCst);
            } else if r.running() {
                r.restart();
            } else {
                r.start();
            }
        }
    }

    /// Ap dung cau hinh da luu khi co `--apply-saved` (nhu `_startup_sequence`).
    pub fn apply_saved_startup(&self) {
        if self
            .devices
            .as_ref()
            .map(|d| d.set.apply_saved)
            .unwrap_or(false)
        {
            // man LCD: mo, dat do sang, mode (hoac bat LiveRunner)
            if self
                .devices
                .as_ref()
                .map(|d| d.write_allowed(DeviceKind::MbLcd))
                .unwrap_or(false)
            {
                let (br, standby, mode, idx) = {
                    let g = self.lock();
                    (
                        as_int(g.store.cfg.get("brightness"), 80),
                        as_bool(g.store.cfg.get("standby_wallpaper"), false),
                        as_int(g.store.cfg.get("mode"), mb_lcd::MODE_HWMON),
                        as_int(g.store.cfg.get("mode_index"), 0),
                    )
                };
                let res = (|| -> Result<(), mb_lcd::LcdError> {
                    self.lcd_ensure_open(false)?;
                    self.lcd_stop_slideshow();
                    let Some(d) = self.devices_ref() else { return Ok(()) };
                    let mut gl = d.ensure_lcd_device();
                    let dev = gl
                        .as_mut()
                        .ok_or_else(|| mb_lcd::LcdError::Lcd("Chưa kết nối thiết bị.".to_string()))?;
                    dev.set_brightness(br, standby)?;
                    if mode != mb_lcd::MODE_HWMON {
                        dev.set_mode(mode, idx)?;
                    }
                    Ok(())
                })();
                match res {
                    Ok(()) => {
                        if mode == mb_lcd::MODE_HWMON {
                            self.lcd_start_live();
                        }
                    }
                    Err(e) => {
                        self.log_msg(&format!("Màn hình chính chưa sẵn sàng: {}", e.message()));
                        if mode == mb_lcd::MODE_HWMON {
                            self.lcd_start_live();
                        }
                    }
                }
            }
            // 3. LED main, 3b. LED RAM, 4. TURZX, 5. quat/bom (thu tu Python).
            self.connect_and_restore_aura(true);
            self.connect_and_restore_ram_led();
            self.start_turzx_runner();
            if let Some(d) = self.devices_ref() {
                if d.write_allowed(DeviceKind::Fan) {
                    d.fan_apply_allowed.store(true, Ordering::SeqCst);
                    d.fan_apply_now();
                }
            }
        }
    }

    /// `_connect_and_restore_aura(commit)` cua ban Python.
    fn connect_and_restore_aura(&self, commit: bool) {
        let Some(d) = self.devices_ref() else { return };
        if !d.write_allowed(DeviceKind::MbLed) {
            return;
        }
        let _led = lock(&d.led_guard);
        let mut m = {
            let mut g = self.lock();
            let mut applied = g.store.applied.clone();
            match fill_aura_cfg(&mut applied) {
                Ok(v) => {
                    g.store.applied = applied;
                    v
                }
                Err(e) => {
                    drop(g);
                    self.log_msg(&format!("Đèn ARGB main chưa sẵn sàng: {}", e.msg));
                    return;
                }
            }
        };
        if d.mb_temp_running() {
            d.stop_mb_temp();
        }
        let mut err: Option<String> = None;
        if let Err(e) = d.aura.open() {
            err = Some(aura_error_text(&e));
        }
        if err.is_none() {
            if let Err(e) = d.aura.sync_cfg(&mut m) {
                err = Some(aura_error_text(&e));
            } else {
                let has_any = as_bool(m.get("sync"), false)
                    || m.get("ports")
                        .and_then(Value::as_object)
                        .map(|ports| {
                            ports.values().any(|p| {
                                p.get("plug").and_then(Value::as_str) != Some("none")
                            })
                        })
                        .unwrap_or(false);
                if has_any {
                    if let Err(e) = d.aura.apply_cfg(&mut m, None, commit) {
                        err = Some(aura_error_text(&e));
                    }
                }
            }
        }
        if let Some(msg) = &err {
            self.log_msg(&format!("Đèn ARGB main chưa sẵn sàng: {msg}"));
        }
        {
            let mut g = self.lock();
            if !g.store.applied.is_object() {
                g.store.applied = json!({});
            }
            if let Some(o) = g.store.applied.as_object_mut() {
                o.insert("mb_led".to_string(), m.clone());
            }
        }
        let quitting = self.lock().quitting;
        if mb_led_need_run(&d, &m) && !quitting {
            d.start_mb_temp();
        }
    }

    /// `_connect_and_restore_ram_led` cua ban Python.
    fn connect_and_restore_ram_led(&self) {
        let Some(d) = self.devices_ref() else { return };
        if !d.write_allowed(DeviceKind::RamLed) {
            return;
        }
        let enabled = {
            let mut g = self.lock();
            let mut applied = g.store.applied.clone();
            let rl = match core_ram_led::fill_cfg(&mut applied) {
                Ok(v) => v,
                Err(e) => {
                    drop(g);
                    self.log_msg(&format!("LED RAM chưa sẵn sàng: {}", e.msg));
                    return;
                }
            };
            g.store.applied = applied;
            rl.get("enabled").and_then(Value::as_bool).unwrap_or(false)
        };
        if !enabled {
            return;
        }
        if d.ram_apply_hw(None).is_none() {
            self.log_msg("Đã khôi phục LED RAM.");
        }
    }

    fn rescan_job(&self) {
        self.log_msg("Đang quét lại toàn bộ kết nối phần cứng...");
        if self
            .devices
            .as_ref()
            .map(|d| d.write_allowed(DeviceKind::MbLcd))
            .unwrap_or(false)
        {
            if let Err(e) = self.lcd_ensure_open(false) {
                self.log_msg(&format!("Màn hình chính chưa sẵn sàng: {}", e.message()));
            }
        }
        self.connect_and_restore_aura(false);
        // turzx_runner.restart() (chi khi khoa ghi TURZX dang mo)
        if let Some(d) = self.devices_ref() {
            if d.write_allowed(DeviceKind::Turzx) {
                if d.manual {
                    d.manual_turzx_active.store(true, Ordering::SeqCst);
                } else if let Some(r) = lock(&d.turzx).clone() {
                    r.restart();
                }
            }
        }
        if let Some(d) = self.devices_ref() {
            d.fan_redetect();
        }
    }

    /// Mot phien quet dong bo cho test (khong mo luong nen).
    pub fn rescan_all_now(&self) {
        self.rescan_job();
    }

    /// Test parity: goi mot loat vong runner (khong co luong nen voi DeviceSet manual).
    pub fn step_runners(&self, rounds: usize) {
        if let Some(d) = self.devices_ref() {
            d.step_manual(rounds);
        }
    }

    // ------------------------------------------------------------ public API --

    /// `AstryxJsApi.rescan_all`: mo luong nen, tra ok ngay.
    pub fn rescan_all(&self) -> Value {
        let weak = self.this.get().cloned();
        let _ = thread::Builder::new()
            .name("RescanAll".to_string())
            .spawn(move || {
                if let Some(w) = weak {
                    if let Some(ctrl) = w.upgrade() {
                        ctrl.rescan_job();
                    }
                }
            });
        json!({"ok": true})
    }

    // ------------------------------------------------------------ Man LCD main --

    /// `AstryxJsApi.mb_lcd_apply`.
    pub fn mb_lcd_apply(&self, payload: Option<&Value>) -> Value {
        if let Some(err) = self.write_locked(DeviceKind::MbLcd) {
            return err;
        }
        let Some(p) = payload.and_then(Value::as_object) else {
            let msg = "'NoneType' object has no attribute 'get'".to_string();
            self.log_msg(&format!("Lỗi áp dụng màn hình chính: {msg}"));
            return json!({"ok": false, "error": msg});
        };
        let (br, mode, idx) = {
            let mut g = self.lock();
            let mut cfg = g.store.cfg.clone();
            let cm = match cfg.as_object_mut() {
                Some(m) => m,
                None => {
                    return json!({"ok": false, "error": "Cấu hình không hợp lệ."});
                }
            };
            let cur_mode = as_int(cm.get("mode"), mb_lcd::MODE_HWMON);
            let cur_idx = as_int(cm.get("mode_index"), 0);
            let cur_br = as_int(cm.get("brightness"), 80);
            let cur_sb = as_bool(cm.get("standby_wallpaper"), false);
            let mode = as_int(p.get("mode"), cur_mode);
            let idx = as_int(p.get("mode_index"), cur_idx);
            let br = as_int(p.get("brightness"), cur_br).clamp(0, 100);
            let standby = as_bool(p.get("standby_wallpaper"), cur_sb);
            cm.insert("mode".to_string(), json!(mode));
            cm.insert("mode_index".to_string(), json!(idx));
            cm.insert("brightness".to_string(), json!(br));
            cm.insert("standby_wallpaper".to_string(), Value::Bool(standby));
            if let Some(live_patch) = p.get("live").and_then(Value::as_object) {
                if !cm.get("live").map(Value::is_object).unwrap_or(false) {
                    cm.insert("live".to_string(), json!({}));
                }
                let Some(live) = cm.get_mut("live").and_then(Value::as_object_mut) else {
                    return json!({"ok": false, "error": "Cấu hình live không hợp lệ."});
                };
                let old_src = live.get("source").cloned();
                let new_src = live_patch
                    .get("source")
                    .cloned()
                    .unwrap_or_else(|| old_src.clone().unwrap_or(Value::Null));
                let src_changed = new_src != old_src.clone().unwrap_or(Value::Null);
                for (k, v) in live_patch {
                    live.insert(k.clone(), v.clone());
                }
                if src_changed {
                    // _reset_hub: bo du lieu cam bien cu; vong doc lai se tu lay.
                    g.hub["hub_data"] = json!({});
                    g.hub["cpu_temp"] = Value::Null;
                    g.hub["ram_temp"] = Value::Null;
                    g.hub["temp_ts"] = json!(0.0);
                }
            }
            let theme = as_int(
                cm.get("live").and_then(|l| l.get("theme")),
                0,
            );
            if let Some(d) = g.mb_draft.as_object_mut() {
                d.insert("mode".to_string(), json!(mode));
                d.insert("mode_index".to_string(), json!(idx));
                d.insert("theme".to_string(), json!(theme));
            }
            g.store.cfg = cfg;
            (br, mode, idx)
        };
        self.save_cfg();
        let res: Result<(), mb_lcd::LcdError> = (|| {
            self.lcd_ensure_open(false)?;
            self.lcd_stop_slideshow();
            {
                let d = self.devices_ref().ok_or_else(|| {
                    mb_lcd::LcdError::Lcd("Chưa kết nối thiết bị.".to_string())
                })?;
                let mut gl = d.ensure_lcd_device();
                let dev = gl.as_mut().ok_or_else(|| {
                    mb_lcd::LcdError::Lcd("Chưa kết nối thiết bị.".to_string())
                })?;
                let standby = {
                    let g = self.lock();
                    as_bool(g.store.cfg.get("standby_wallpaper"), false)
                };
                dev.set_brightness(br, standby)?;
            }
            if mode == mb_lcd::MODE_HWMON {
                self.lcd_start_live();
            } else {
                self.lcd_stop_live();
                let d = self.devices_ref().ok_or_else(|| {
                    mb_lcd::LcdError::Lcd("Chưa kết nối thiết bị.".to_string())
                })?;
                let mut gl = d.ensure_lcd_device();
                let dev = gl.as_mut().ok_or_else(|| {
                    mb_lcd::LcdError::Lcd("Chưa kết nối thiết bị.".to_string())
                })?;
                dev.set_mode(mode, idx)?;
            }
            Ok(())
        })();
        match res {
            Ok(()) => {
                self.log_msg(&format!(
                    "Đã áp dụng màn hình chính (độ sáng {}%).",
                    br
                ));
                json!({"ok": true})
            }
            Err(e) => {
                self.log_msg(&format!("Lỗi áp dụng màn hình chính: {}", e.message()));
                json!({"ok": false, "error": e.message()})
            }
        }
    }

    /// `AstryxJsApi.mb_lcd_scan_sensors`.
    pub fn mb_lcd_scan_sensors(&self) -> Value {
        let cfg = {
            let g = self.lock();
            sensor_config(&g)
        };
        let data = self.source.read_sensors(&cfg);
        let Some(obj) = data.as_object() else {
            return json!({"ok": true, "sensors": []});
        };
        let mut keys: Vec<&String> = obj.keys().collect();
        keys.sort();
        let mut items: Vec<Value> = Vec::new();
        for k in keys {
            let Some(pair) = obj.get(k).and_then(Value::as_array) else {
                return json!({"ok": false, "error": "cannot unpack non-iterable object", "sensors": []});
            };
            if pair.len() != 2 {
                return json!({"ok": false, "error": "not enough values to unpack", "sensors": []});
            }
            let val = &pair[0];
            let unit = &pair[1];
            let mut u_args = [unit.clone(), Value::String(k.clone())];
            let u = match astryx_core::hub::eval("norm_unit", &mut u_args) {
                Ok(Value::String(s)) => s,
                _ => String::new(),
            };
            let txt: String = if val.is_null() {
                "--".to_string()
            } else if val.is_number() || val.is_boolean() {
                let fmt = if k == super::VIRTUAL_FPS {
                    "{:.0f}"
                } else {
                    "{:.1f}"
                };
                let mut fargs = vec![
                    val.clone(),
                    if k == super::VIRTUAL_FPS {
                        Value::Null
                    } else {
                        Value::String(u.clone())
                    },
                    Value::String(fmt.to_string()),
                    Value::String(k.clone()),
                ];
                match astryx_core::hub::eval("format_value", &mut fargs) {
                    Ok(Value::String(s)) => s,
                    Ok(other) => py_str_value(&other),
                    Err(_) => "--".to_string(),
                }
            } else {
                match val {
                    Value::String(s) => s.clone(),
                    other => {
                        // str(val) kieu Python (du lieu thuong it gap o day).
                        other.to_string()
                    }
                }
            };
            items.push(json!({"key": k, "value": txt}));
        }
        json!({"ok": true, "sensors": items})
    }

    fn set_upload_progress(&self, pct: f64, active: bool, msg: &str) {
        let mut g = self.lock();
        g.hub["upload_progress"] = json!({
            "target": "mb",
            "pct": pct,
            "active": active,
            "msg": msg,
        });
    }

    /// `AstryxJsApi.mb_lcd_upload_image`.
    pub fn mb_lcd_upload_image(&self, opts: Option<&Value>) -> Value {
        if let Some(err) = self.write_locked(DeviceKind::MbLcd) {
            return err;
        }
        let empty = Map::new();
        let o = match opts {
            Some(Value::Object(m)) => m,
            Some(v) if !v.is_null() => {
                if !as_text(Some(v)).is_empty() {
                    // opts khong phai dict: Python nem AttributeError.get
                    return json!({"ok": false, "error": "Dữ liệu không hợp lệ"});
                }
                &empty
            }
            _ => &empty,
        };
        let (path, fit, rotate, quality, slot) = {
            let g = self.lock();
            let path = o
                .get("path")
                .and_then(Value::as_str)
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| cfg_image_str(&g, "path"));
            let fit = o
                .get("fit")
                .and_then(Value::as_str)
                .map(|s| s.to_string())
                .unwrap_or_else(|| {
                    let v = cfg_image_str(&g, "fit");
                    if v.is_empty() { "cover".to_string() } else { v }
                });
            let rotate = o
                .get("rotate")
                .map(|v| as_int(Some(v), cfg_image_int(&g, "rotate", 0)))
                .unwrap_or_else(|| cfg_image_int(&g, "rotate", 0));
            let quality = o
                .get("quality")
                .map(|v| as_int(Some(v), cfg_image_int(&g, "quality", 90)))
                .unwrap_or_else(|| cfg_image_int(&g, "quality", 90));
            let slot = o
                .get("slot")
                .map(|v| as_int(Some(v), cfg_image_int(&g, "slot", 0)))
                .unwrap_or_else(|| cfg_image_int(&g, "slot", 0))
                .clamp(0, 255);
            (path, fit, rotate, quality, slot)
        };
        if path.is_empty() || !Path::new(&path).exists() {
            return json!({"ok": false, "error": "Chưa chọn tệp ảnh hợp lệ."});
        }
        {
            let mut g = self.lock();
            let mut cfg = g.store.cfg.clone();
            let Some(root) = cfg.as_object_mut() else {
                return json!({"ok": false, "error": "Cấu hình không hợp lệ."});
            };
            if !root.get("image").map(Value::is_object).unwrap_or(false) {
                return json!({"ok": false, "error": "Dữ liệu ảnh không hợp lệ."});
            }
            if let Some(img) = root.get_mut("image").and_then(Value::as_object_mut) {
                img.insert("path".to_string(), Value::String(path.clone()));
                img.insert("fit".to_string(), Value::String(fit.clone()));
                img.insert("rotate".to_string(), json!(rotate));
                img.insert("quality".to_string(), json!(quality));
                img.insert("slot".to_string(), json!(slot));
            }
            root.insert("mode".to_string(), json!(mb_lcd::MODE_SLOT));
            root.insert("mode_index".to_string(), json!(slot));
            if let Some(d) = g.mb_draft.as_object_mut() {
                d.insert("mode".to_string(), json!(mb_lcd::MODE_SLOT));
                d.insert("mode_index".to_string(), json!(slot));
                d.insert("image_path".to_string(), Value::String(path.clone()));
                d.insert("image_fit".to_string(), Value::String(fit.clone()));
                d.insert("image_rotate".to_string(), json!(rotate));
            }
            g.store.cfg = cfg;
        }
        self.save_cfg();

        let devices = self.devices.clone();
        let inner = Arc::clone(&self.inner);
        let root = self.opts.root.clone();
        let data_dir = self.opts.data_dir.clone();
        let path_job = path.clone();
        let fit_job = fit.clone();
        let _ = thread::Builder::new()
            .name("MbUpload".to_string())
            .spawn(move || {
                let log = |inner: &Arc<Mutex<Inner>>, msg: &str| {
                    let now = super::source::wall_now();
                    let mut g = lock(inner);
                    system::push_log(&mut g, msg, now);
                };
                let set_progress = |inner: &Arc<Mutex<Inner>>, pct: f64, active: bool, msg: &str| {
                    let mut g = lock(inner);
                    g.hub["upload_progress"] = json!({
                        "target": "mb", "pct": pct, "active": active, "msg": msg,
                    });
                };
                set_progress(
                    &inner,
                    0.05,
                    true,
                    &format!("Đang nạp ảnh vào ô {}...", slot),
                );
                let job = (|| -> Result<(), String> {
                    if let Some(d) = &devices {
                        d.stop_live(Duration::from_millis(800));
                        d.stop_slideshow(Duration::from_millis(500));
                    }
                    let Some(d) = &devices else {
                        return Err("Bản thử chưa nối thiết bị màn LCD.".to_string());
                    };
                    // mo LCD (need_bulk nhu Python)
                    let pid = {
                        let g = lock(&inner);
                        parse_pid(g.store.cfg.get("pid"), None)
                    };
                    {
                        let mut gl = d.ensure_lcd_device();
                        let dev = gl
                            .as_mut()
                            .ok_or_else(|| "Chưa kết nối thiết bị.".to_string())?;
                        if !dev.is_open() {
                            dev.open(pid, true).map_err(|e| e.message())?;
                        }
                        d.lcd_open.store(dev.is_open(), Ordering::SeqCst);
                    }
                    let bytes = fs::read(&path_job)
                        .map_err(|e| format!("Không đọc được ảnh: {e}"))?;
                    let decoded = pil::io::decode_exif(&bytes)
                        .map_err(|e| format!("Không mở được ảnh: {e}"))?;
                    let prepped = mb_lcd::prepare_image(
                        &decoded.image,
                        decoded.orientation,
                        &fit_job,
                        rotate as i32,
                        720,
                        1280,
                    )
                    .map_err(|e| e.message())?;
                    let jpg = mb_lcd::encode_jpeg(&prepped, quality)
                        .map_err(|e| e.message())?;
                    {
                        let mut prev = Previews::new();
                        let paths = PreviewPaths::new(
                            root.join("assets"),
                            data_dir.join("thumbs"),
                            Vec::new(),
                        );
                        prev.save_thumb(&paths, "slot", slot, &prepped)
                            .map_err(|e| format!("Không lưu được ảnh thu nhỏ: {e}"))?;
                    }
                    {
                        let mut gl = d.ensure_lcd_device();
                        let dev = gl
                            .as_mut()
                            .ok_or_else(|| "Chưa kết nối thiết bị.".to_string())?;
                        let mut prog = |p: f64| {
                            let mut g = lock(&inner);
                            if let Some(m) = g.hub.get_mut("upload_progress").and_then(Value::as_object_mut) {
                                m.insert("pct".to_string(), num(p));
                            }
                        };
                        dev.upload_jpeg(&jpg, slot, true, Some(&mut prog))
                            .map_err(|e| e.message())?;
                    }
                    Ok(())
                })();
                match job {
                    Ok(()) => {
                        set_progress(
                            &inner,
                            1.0,
                            false,
                            &format!("Đã nạp vào ô ảnh {}.", slot),
                        );
                        log(&inner, &format!("Đã nạp ảnh vào ô {}.", slot));
                    }
                    Err(e) => {
                        set_progress(&inner, 0.0, false, &format!("Lỗi: {e}"));
                        log(&inner, &format!("Nạp ảnh màn chính lỗi: {e}"));
                    }
                }
            });
        json!({"ok": true})
    }

    /// `AstryxJsApi.mb_lcd_delete_slot`.
    pub fn mb_lcd_delete_slot(&self, slot: Option<&Value>) -> Value {
        if let Some(err) = self.write_locked(DeviceKind::MbLcd) {
            return err;
        }
        let slot = as_int(slot, 0).clamp(0, 255);
        let res: Result<(), mb_lcd::LcdError> = (|| {
            self.lcd_ensure_open(false)?;
            self.lcd_stop_live();
            let d = self
                .devices_ref()
                .ok_or_else(|| mb_lcd::LcdError::Lcd("Chưa kết nối thiết bị.".to_string()))?;
            {
                let mut gl = d.ensure_lcd_device();
                let dev = gl
                    .as_mut()
                    .ok_or_else(|| mb_lcd::LcdError::Lcd("Chưa kết nối thiết bị.".to_string()))?;
                dev.delete_slot(slot as i64, true)?;
            }
            Ok(())
        })();
        match res {
            Ok(()) => {
                let tf = self.opts.data_dir.join("thumbs").join(format!("slot_{slot}.png"));
                let _ = fs::remove_file(&tf);
                let used = used_slots_in(&self.opts.data_dir.join("thumbs"));
                json!({"ok": true, "used_slots": used})
            }
            Err(e) => json!({"ok": false, "error": e.message()}),
        }
    }

    /// `AstryxJsApi.mb_lcd_clear_slots`.
    pub fn mb_lcd_clear_slots(&self) -> Value {
        if let Some(err) = self.write_locked(DeviceKind::MbLcd) {
            return err;
        }
        let thumbs = self.opts.data_dir.join("thumbs");
        let slots = used_slots_in(&thumbs);
        if slots.is_empty() {
            return json!({"ok": true, "used_slots": []});
        }
        let res: Result<(), mb_lcd::LcdError> = (|| {
            self.lcd_ensure_open(false)?;
            self.lcd_stop_live();
            let d = self
                .devices_ref()
                .ok_or_else(|| mb_lcd::LcdError::Lcd("Chưa kết nối thiết bị.".to_string()))?;
            {
                let mut gl = d.ensure_lcd_device();
                let dev = gl
                    .as_mut()
                    .ok_or_else(|| mb_lcd::LcdError::Lcd("Chưa kết nối thiết bị.".to_string()))?;
                dev.delete_slots(&slots, None)?;
            }
            Ok(())
        })();
        match res {
            Ok(()) => {
                for s in &slots {
                    let tf = thumbs.join(format!("slot_{s}.png"));
                    let _ = fs::remove_file(&tf);
                }
                let used = used_slots_in(&thumbs);
                json!({"ok": true, "used_slots": used})
            }
            Err(e) => json!({"ok": false, "error": e.message()}),
        }
    }

    // ------------------------------------------------------------ TURZX -------

    /// `AstryxJsApi.turzx_apply`.
    pub fn turzx_apply(&self) -> Value {
        if let Some(err) = self.write_locked(DeviceKind::Turzx) {
            return err;
        }
        // 1) Doc cfg nhap, kiem tra bo cuc dang chon va video .mp4 (ngoai khoa Inner).
        let snapshot = {
            let g = self.lock();
            g.store.cfg.clone()
        };
        let mut filled = snapshot;
        let t = match turzx_cfg::fill_cfg(&mut filled) {
            Ok(v) => v,
            Err(e) => {
                let msg = e.msg;
                self.log_msg(&format!("Áp dụng màn TURZX 5.2\" lỗi: {msg}"));
                return json!({"ok": false, "error": msg});
            }
        };
        let active = as_text(t.get("active"));
        let layout = match t.get("layouts").and_then(|l| l.get(&active)).cloned() {
            Some(v) if v.is_object() => v,
            _ => return json!({"ok": false, "error": "Chưa có bố cục nào được chọn."}),
        };
        let mut converted: Option<String> = None;
        let bg = layout.get("background");
        let is_video = bg
            .and_then(|b| b.get("type"))
            .and_then(Value::as_str)
            .unwrap_or("")
            == "video";
        if is_video {
            let val = bg
                .and_then(|b| b.get("value"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if val.to_lowercase().ends_with(".mp4") {
                if astryx_render::turzx::media::find_ffmpeg().is_none() {
                    return json!({
                        "ok": false,
                        "error": "Chưa tìm thấy ffmpeg trong PATH để chuyển video .mp4."
                    });
                }
                let mut msgs: Vec<String> = Vec::new();
                let mut logcb = |m: String| msgs.push(m);
                let out = turzx_runner::layout_video_path(
                    &self.opts.root,
                    &layout,
                    &mut logcb,
                );
                for m in msgs {
                    self.log_msg(&m);
                }
                match out {
                    Some(p) => converted = Some(p),
                    None => {
                        return json!({
                            "ok": false,
                            "error": "Không chuyển được video .mp4 sang .h264."
                        });
                    }
                }
            }
        }
        // 2) Ap gia tri vao cfg that, commit applied, luu file.
        let commit_res: Result<(), String> = (|| {
            let mut g = self.lock();
            let mut cfg = g.store.cfg.clone();
            let t = turzx_cfg::fill_cfg(&mut cfg).map_err(|e| e.msg)?;
            if let Some(h264) = &converted {
                let active_now = as_text(t.get("active"));
                if let Some(layout_now) = cfg
                    .get_mut("turzx")
                    .and_then(|v| v.get_mut("layouts"))
                    .and_then(Value::as_object_mut)
                    .and_then(|m| m.get_mut(&active_now))
                    .and_then(Value::as_object_mut)
                {
                    if let Some(bgo) = layout_now
                        .get_mut("background")
                        .and_then(Value::as_object_mut)
                    {
                        bgo.insert("value".to_string(), Value::String(h264.clone()));
                    }
                }
            }
            g.store.cfg = cfg;
            g.store.commit("turzx").map_err(|e| e.msg)?;
            Ok(())
        })();
        if let Err(msg) = commit_res {
            self.log_msg(&format!("Áp dụng màn TURZX 5.2\" lỗi: {msg}"));
            return json!({"ok": false, "error": msg});
        }
        self.save_cfg();
        // 3) Bat/danh thuc runner.
        if self.devices_ref().is_some() {
            self.start_turzx_runner();
        }
        self.log_msg("Đã áp dụng cấu hình màn TURZX 5.2\".");
        json!({"ok": true})
    }

    // ------------------------------------------------------------ Aqua -------

    fn aqua_live(&self) -> Value {
        json!({
            "d5": self.source.d5_snapshot(),
            "leak": self.source.leak_snapshot(),
            "aquasuite": self.source.aquasuite_running(),
        })
    }

    /// `AstryxJsApi.aqua_info`.
    pub fn aqua_info(&self, refresh: Option<&Value>) -> Value {
        let refresh = as_bool(refresh, false);
        let live = self.aqua_live();
        let Some(d) = self.devices_ref() else {
            return json!({"ok": false, "error": "Bản thử chưa nối thiết bị Aqua."});
        };
        let mgr = d.aqua_manager();
        mgr.info(refresh, Some(live))
    }

    fn aqua_result(res: Result<Value, IoError>) -> Value {
        match res {
            Ok(v) => v,
            Err(IoError::WriteLocked(k)) => {
                json!({"ok": false, "error": lock_message(k)})
            }
            Err(e) => json!({"ok": false, "error": e.to_string()}),
        }
    }

    fn aqua_gate_or_result(
        &self,
        kind: Option<DeviceKind>,
        run: impl FnOnce(&Arc<AquaManager>) -> Result<Value, IoError>,
    ) -> Value {
        if let Some(k) = kind {
            if let Some(err) = self.write_locked(k) {
                return err;
            }
        }
        let Some(d) = self.devices_ref() else {
            return json!({"ok": false, "error": "Bản thử chưa nối thiết bị Aqua."});
        };
        let mgr = d.aqua_manager();
        Self::aqua_result(run(&mgr))
    }

    fn aqua_kind(device: Option<&Value>) -> Option<DeviceKind> {
        match device {
            Some(Value::String(s)) if s == "d5" => Some(DeviceKind::D5Next),
            Some(Value::String(s)) if s == "leak" => Some(DeviceKind::Leakshield),
            _ => None,
        }
    }

    /// `AstryxJsApi.aqua_set_channel`.
    pub fn aqua_set_channel(&self, channel: Option<&Value>, patch: Option<&Value>) -> Value {
        let ch = channel.cloned().unwrap_or(Value::Null);
        let pt = patch.cloned().unwrap_or(Value::Null);
        // Khi channel hop le (pump/fan) -> thiet bi D5; nguoc lai de manager bao loi.
        let kind = match ch.as_str() {
            Some("pump") | Some("fan") => Some(DeviceKind::D5Next),
            _ => None,
        };
        self.aqua_gate_or_result(kind, |m| m.set_channel(&ch, &pt))
    }

    /// `AstryxJsApi.aqua_set_light`.
    pub fn aqua_set_light(&self, device: Option<&Value>, patch: Option<&Value>) -> Value {
        let dev = device.cloned().unwrap_or(Value::Null);
        let pt = patch.cloned().unwrap_or(Value::Null);
        let kind = Self::aqua_kind(Some(&dev));
        self.aqua_gate_or_result(kind, |m| m.set_light(&dev, &pt))
    }

    /// `AstryxJsApi.aqua_set_rgb`.
    pub fn aqua_set_rgb(
        &self,
        device: Option<&Value>,
        zone: Option<&Value>,
        rgb: Option<&Value>,
    ) -> Value {
        let dev = device.cloned().unwrap_or(Value::Null);
        let z = zone.cloned().unwrap_or(Value::Null);
        let c = rgb.cloned().unwrap_or(Value::Null);
        let kind = Self::aqua_kind(Some(&dev));
        self.aqua_gate_or_result(kind, |m| m.set_rgb(&dev, &z, &c))
    }

    /// `AstryxJsApi.aqua_restore`.
    pub fn aqua_restore(&self, device: Option<&Value>) -> Value {
        let dev = device.cloned().unwrap_or(Value::Null);
        let kind = Self::aqua_kind(Some(&dev));
        self.aqua_gate_or_result(kind, |m| m.restore(&dev))
    }

    /// `AstryxJsApi.aqua_stop_suite`: tắt aquasuite đang chạy ngầm.
    pub fn aqua_stop_suite(&self) -> Value {
        let allowed = self
            .devices
            .as_ref()
            .map(|d| {
                d.write_allowed(DeviceKind::D5Next)
                    || d.write_allowed(DeviceKind::Leakshield)
            })
            .unwrap_or(false);
        if !allowed {
            if let Some(err) = self.write_locked(DeviceKind::D5Next) {
                return err;
            }
        }
        match self.aqua_stop_shared(false) {
            Ok(()) => {
                json!({"ok": true, "running": false})
            }
            Err(e) => {
                let running = self.source.aquasuite_running();
                json!({"ok": false, "error": format!("Không tắt được aquasuite: {e}"), "running": running})
            }
        }
    }

    // ------------------------------------------------------------ LED main --

    /// `AstryxJsApi.mb_led_apply`.
    pub fn mb_led_apply(&self, only_id: Option<&Value>) -> Value {
        if let Some(err) = self.write_locked(DeviceKind::MbLed) {
            return err;
        }
        let only = py_opt_only_id(only_id);
        let Some(d) = self.devices_ref() else {
            return json!({"ok": false, "error": "Bản thử chưa nối thiết bị LED main."});
        };
        let _led = lock(&d.led_guard);
        let (prev_mb, cand, cand_ram, sync_changed) = {
            let mut g = self.lock();
            let mut cfg = g.store.cfg.clone();
            let draft = match fill_aura_cfg(&mut cfg) {
                Ok(v) => v,
                Err(e) => {
                    drop(g);
                    return json!({"ok": false, "error": e.msg});
                }
            };
            if let Some(pid) = &only {
                if !draft
                    .get("ports")
                    .and_then(Value::as_object)
                    .map(|p| p.contains_key(pid))
                    .unwrap_or(false)
                {
                    drop(g);
                    return json!({"ok": false, "error": "Cổng không hợp lệ."});
                }
            }
            let mut applied = g.store.applied.clone();
            let prev_mb = match fill_aura_cfg(&mut applied) {
                Ok(v) => v,
                Err(e) => {
                    drop(g);
                    return json!({"ok": false, "error": e.msg});
                }
            };
            let cand_ram = cfg.get("ram_led").cloned().unwrap_or_else(|| json!({}));
            let cand = if let Some(pid) = &only {
                if !as_bool(draft.get("sync"), false) {
                    let mut cand = prev_mb.clone();
                    if !cand.is_object() {
                        cand = json!({});
                    }
                    if let Some(cm) = cand.as_object_mut() {
                        let sel = draft
                            .get("sel")
                            .cloned()
                            .unwrap_or_else(|| cm.get("sel").cloned().unwrap_or(Value::Null));
                        cm.insert("sel".to_string(), sel);
                        let new_port = draft
                            .get("ports")
                            .and_then(|p| p.get(pid))
                            .cloned()
                            .unwrap_or(Value::Null);
                        if !cm.get("ports").map(Value::is_object).unwrap_or(false) {
                            cm.insert("ports".to_string(), json!({}));
                        }
                        if let Some(ports) = cm.get_mut("ports").and_then(Value::as_object_mut) {
                            ports.insert(pid.clone(), new_port.clone());
                        }
                        let mode = new_port.get("mode").and_then(Value::as_str).unwrap_or("");
                        if mode == core_aura::TEMP_MODE || mode == core_aura::PRISM_MODE {
                            let temp = draft
                                .get("temp")
                                .cloned()
                                .filter(|v| {
                                    v.as_object().map(|o| !o.is_empty()).unwrap_or(false)
                                })
                                .or_else(|| cm.get("temp").cloned())
                                .unwrap_or(Value::Null);
                            cm.insert("temp".to_string(), temp);
                        }
                        cm.insert("sync".to_string(), Value::Bool(false));
                    }
                    cand
                } else {
                    draft.clone()
                }
            } else {
                draft.clone()
            };
            let mut root = json!({"mb_led": cand});
            let cand = match fill_aura_cfg(&mut root) {
                Ok(v) => v,
                Err(e) => {
                    drop(g);
                    return json!({"ok": false, "error": e.msg});
                }
            };
            let sync_changed =
                as_bool(prev_mb.get("sync"), false) != as_bool(cand.get("sync"), false);
            g.store.cfg = cfg;
            g.store.applied = applied;
            (prev_mb, cand, cand_ram, sync_changed)
        };
        if d.mb_temp_running() {
            d.stop_mb_temp();
        }
        let only_group: Option<Vec<String>> = match &only {
            Some(pid) if !as_bool(cand.get("sync"), false) && !sync_changed => {
                Some(vec![pid.clone()])
            }
            _ => None,
        };
        let only_refs: Option<Vec<&str>> = only_group
            .as_ref()
            .map(|v| v.iter().map(String::as_str).collect());
        let mut cand_final = cand;
        let main_res = d.aura.apply_cfg(&mut cand_final, only_refs.as_deref(), true);
        let main_ok = main_res.is_ok();
        let mut err: Option<String> = None;
        if let Err(e) = main_res {
            let msg = aura_error_text(&e);
            self.log_msg(&format!("Áp dụng đèn ARGB main lỗi: {msg}"));
            err = Some(msg);
        }
        let mut ram_err: Option<String> = None;
        if main_ok {
            {
                let mut g = self.lock();
                if !g.store.applied.is_object() {
                    g.store.applied = json!({});
                }
                if let Some(o) = g.store.applied.as_object_mut() {
                    o.insert("mb_led".to_string(), cand_final.clone());
                }
            }
            let cand_applied = {
                let g = self.lock();
                let mut a = g.store.applied.clone();
                if !a.is_object() {
                    a = json!({});
                }
                if let Some(o) = a.as_object_mut() {
                    o.insert("ram_led".to_string(), cand_ram.clone());
                }
                a
            };
            ram_err = d.ram_apply_hw(Some(&cand_applied));
            if ram_err.is_none() {
                {
                    let mut g = self.lock();
                    if let Some(o) = g.store.applied.as_object_mut() {
                        o.insert("ram_led".to_string(), cand_ram.clone());
                    }
                }
                self.log_msg("Đã áp dụng đèn ARGB main.");
            }
        }
        let m_run = if main_ok { &cand_final } else { &prev_mb };
        let quitting = self.lock().quitting;
        if mb_led_need_run(d, m_run) && !quitting {
            d.start_mb_temp();
        }
        if main_ok {
            self.save_cfg();
        }
        if let Some(e) = err {
            let mut res = json!({"ok": false, "error": e});
            if let Some(re) = ram_err {
                if let Some(o) = res.as_object_mut() {
                    o.insert("ram_error".to_string(), Value::String(re));
                }
            }
            return res;
        }
        if !main_ok {
            return json!({
                "ok": false,
                "error": "Không áp dụng được đèn ARGB main."
            });
        }
        let mut res = Map::new();
        res.insert("ok".to_string(), Value::Bool(true));
        if let Some(re) = ram_err {
            res.insert("error".to_string(), Value::String(re));
        }
        let dl = astryx_device::mb_led::windows_dynamic_lighting();
        res.insert("dynamic_lighting".to_string(), Value::Bool(dl));
        if dl {
            let warn = {
                let mut g = self.lock();
                let w = !g.dl_warned;
                g.dl_warned = true;
                w
            };
            if warn {
                self.log_msg(
                    "Windows Dynamic Lighting đang bật cho bộ Aura, có thể giành quyền điều khiển LED main với Astryx.",
                );
            }
        }
        Value::Object(res)
    }

    /// `AstryxJsApi.mb_led_all_off`.
    pub fn mb_led_all_off(&self) -> Value {
        let prep: Result<(Value, Value, bool), String> = (|| {
            let mut g = self.lock();
            let mut cfg = g.store.cfg.clone();
            let mut m = fill_aura_cfg(&mut cfg).map_err(|e| e.msg)?;
            if let Some(ports) = m.get_mut("ports").and_then(Value::as_object_mut) {
                for p in ports.values_mut() {
                    if let Some(pm) = p.as_object_mut() {
                        pm.insert("off".to_string(), Value::Bool(true));
                    }
                }
            }
            let rl = core_ram_led::fill_cfg(&mut cfg).map_err(|e| e.msg)?;
            if let Some(rlm) = cfg.get_mut("ram_led").and_then(Value::as_object_mut) {
                rlm.insert("effect".to_string(), Value::String("off".to_string()));
            }
            if let Some(root) = cfg.as_object_mut() {
                root.insert("mb_led".to_string(), m);
            }
            let mb_out = fill_aura_cfg(&mut cfg).map_err(|e| e.msg)?;
            let rl_out = core_ram_led::fill_cfg(&mut cfg).map_err(|e| e.msg)?;
            let enabled = as_bool(rl.get("enabled"), false);
            g.store.cfg = cfg;
            Ok((mb_out, rl_out, enabled))
        })();
        let (mb_out, rl_out, enabled) = match prep {
            Ok(v) => v,
            Err(e) => return json!({"ok": false, "error": e}),
        };
        self.save_cfg();
        let mut ram_err: Option<String> = None;
        if enabled {
            let out = match self.devices_ref() {
                Some(d) => d.ram_hw_off(),
                None => Err(lock_message(DeviceKind::RamLed)),
            };
            if let Err(e) = out {
                self.log_msg(&format!("Tắt LED RAM lỗi: {e}"));
                ram_err = Some(e);
            }
        }
        let mut res = Map::new();
        res.insert("ok".to_string(), Value::Bool(true));
        res.insert("mb_led".to_string(), mb_out);
        res.insert("ram_led".to_string(), rl_out);
        if let Some(e) = ram_err {
            res.insert("error".to_string(), Value::String(e));
        }
        Value::Object(res)
    }

    /// `AstryxJsApi.mb_led_identify`.
    pub fn mb_led_identify(&self, pid: Option<&Value>) -> Value {
        if let Some(err) = self.write_locked(DeviceKind::MbLed) {
            return err;
        }
        let pid_s = match pid {
            Some(Value::String(s)) => s.clone(),
            _ => return json!({"ok": false, "error": "Cổng không hợp lệ."}),
        };
        let Some(d) = self.devices_ref() else {
            return json!({"ok": false, "error": "Bản thử chưa nối thiết bị LED main."});
        };
        let ch = {
            let mut g = self.lock();
            let mut cfg = g.store.cfg.clone();
            let m = match fill_aura_cfg(&mut cfg) {
                Ok(v) => v,
                Err(e) => return json!({"ok": false, "error": e.msg}),
            };
            g.store.cfg = cfg;
            let Some(port) = m.get("ports").and_then(|p| p.get(&pid_s)) else {
                return json!({"ok": false, "error": "Cổng không hợp lệ."});
            };
            let default_ch = core_aura::PORTS
                .iter()
                .find(|p| p.id == pid_s)
                .map(|p| p.ch)
                .unwrap_or(0);
            as_int(port.get("ch"), default_ch)
        };
        if d
            .identify_busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return json!({"ok": false, "error": "Đang nháy thử, chờ xong rồi thử lại."});
        }
        if d.manual {
            self.mb_led_identify_job(ch);
            return json!({"ok": true});
        }
        let weak = self.this.get().cloned();
        let spawned = thread::Builder::new()
            .name("AuraIdentify".to_string())
            .spawn(move || {
                if let Some(w) = weak {
                    if let Some(ctrl) = w.upgrade() {
                        ctrl.mb_led_identify_job(ch);
                        return;
                    }
                }
            });
        if spawned.is_err() {
            d.identify_busy.store(false, Ordering::SeqCst);
            return json!({"ok": false, "error": "Không tạo được luồng nháy thử."});
        }
        json!({"ok": true})
    }

    fn mb_led_identify_job(&self, ch: i64) {
        let Some(d) = self.devices_ref() else {
            return;
        };
        let _led = lock(&d.led_guard);
        let applied_m = {
            let mut g = self.lock();
            let mut applied = g.store.applied.clone();
            let m = fill_aura_cfg(&mut applied).unwrap_or_else(|_| json!({}));
            g.store.applied = applied;
            m
        };
        let mut err: Option<String> = None;
        if d.mb_temp_running() {
            d.stop_mb_temp();
        }
        if let Err(e) = d.aura.identify(ch, 60) {
            err = Some(aura_error_text(&e));
        }
        let mut m_restore = applied_m.clone();
        if let Err(e) = d.aura.apply_cfg(&mut m_restore, None, false) {
            if err.is_none() {
                err = Some(aura_error_text(&e));
            }
        }
        let quitting = self.lock().quitting;
        if mb_led_need_run(d, &applied_m) && !quitting {
            d.start_mb_temp();
        }
        if let Some(msg) = err {
            self.log_msg(&format!("Nháy thử lỗi: {msg}"));
        }
        d.identify_busy.store(false, Ordering::SeqCst);
    }

    /// `AstryxJsApi.mb_led_detect`.
    pub fn mb_led_detect(&self) -> Value {
        if let Some(err) = self.write_locked(DeviceKind::MbLed) {
            return err;
        }
        let Some(d) = self.devices_ref() else {
            return json!({"ok": false, "error": "Bản thử chưa nối thiết bị LED main."});
        };
        let _led = lock(&d.led_guard);
        let mut m = {
            let mut g = self.lock();
            let mut applied = g.store.applied.clone();
            let m = match fill_aura_cfg(&mut applied) {
                Ok(v) => v,
                Err(e) => return json!({"ok": false, "error": e.msg}),
            };
            g.store.applied = applied;
            m
        };
        if d.mb_temp_running() {
            d.stop_mb_temp();
        }
        let mut err: Option<String> = None;
        let res: Result<(), AuraError> = (|| {
            d.aura.close();
            d.aura.open()?;
            d.aura.sync_cfg(&mut m)?;
            let need_run = mb_led_need_run(d, &m);
            let has_any = as_bool(m.get("sync"), false)
                || m.get("ports")
                    .and_then(Value::as_object)
                    .map(|ports| {
                        ports
                            .values()
                            .any(|p| p.get("plug").and_then(Value::as_str) != Some("none"))
                    })
                    .unwrap_or(false);
            if has_any || need_run {
                d.aura.apply_cfg(&mut m, None, false)?;
            }
            Ok(())
        })();
        if let Err(e) = &res {
            err = Some(aura_error_text(e));
        }
        if res.is_ok() {
            let mut g = self.lock();
            if !g.store.applied.is_object() {
                g.store.applied = json!({});
            }
            if let Some(o) = g.store.applied.as_object_mut() {
                o.insert("mb_led".to_string(), m.clone());
            }
        }
        let quitting = self.lock().quitting;
        if mb_led_need_run(d, &m) && !quitting {
            d.start_mb_temp();
        }
        if let Some(e) = err {
            return json!({"ok": false, "error": e});
        }
        self.save_cfg();
        json!({"ok": true, "n_argb": d.aura.n_argb()})
    }

    // ------------------------------------------------------------ RAM LED ----

    /// `AstryxJsApi.ram_led_info`.
    pub fn ram_led_info(&self) -> Value {
        let Some(d) = self.devices_ref() else {
            let msg = lock_message(DeviceKind::RamLed);
            self.log_msg(&format!("Quét LED RAM lỗi: {msg}"));
            return json!({"ok": false, "sticks": [], "error": msg});
        };
        if !d.write_allowed(DeviceKind::RamLed) {
            let msg = lock_message(DeviceKind::RamLed);
            self.log_msg(&format!("Quét LED RAM lỗi: {msg}"));
            return json!({"ok": false, "sticks": [], "error": msg});
        }
        match d.read_ram_detect() {
            Ok(found) => {
                if found.is_empty() {
                    return json!({
                        "ok": false,
                        "sticks": [],
                        "error": "Không tìm thấy LED RAM ENE (AUDA/AUMA) trên SMBus."
                    });
                }
                let sticks: Vec<Value> = found
                    .iter()
                    .map(|s| {
                        json!({
                            "addr": s.addr,
                            "name": s.name,
                            "leds": s.leds,
                        })
                    })
                    .collect();
                json!({"ok": true, "sticks": sticks, "error": ""})
            }
            Err(e) => {
                self.log_msg(&format!("Quét LED RAM lỗi: {e}"));
                json!({"ok": false, "sticks": [], "error": e})
            }
        }
    }

    // ------------------------------------------------------------ Fan --------

    /// `AstryxJsApi.mb_fan_save`.
    pub fn mb_fan_save(
        &self,
        patch: Option<&Value>,
        apply_now: Option<&Value>,
    ) -> Result<Value, ApiError> {
        let do_apply = as_bool(apply_now, false);
        if do_apply {
            if let Some(err) = self.write_locked(DeviceKind::Fan) {
                return Ok(err);
            }
        }
        {
            let mut g = self.lock();
            let mut cfg = g.store.cfg.clone();
            let mut fc = core_fan::fill_cfg(&mut cfg, &json!(7))
                .map_err(|e| ApiError::new(e.kind, e.msg))?;
            if let Some(p) = patch.and_then(Value::as_object) {
                if let Some(fm) = fc.as_object_mut() {
                    for (k, v) in p {
                        if k == "channels" {
                            if let Some(cm) = v.as_object() {
                                if let Some(chs) =
                                    fm.get_mut("channels").and_then(Value::as_object_mut)
                                {
                                    for (cid, cv) in cm {
                                        if let (Some(ch), Some(cvo)) =
                                            (chs.get_mut(cid), cv.as_object())
                                        {
                                            if let Some(chm) = ch.as_object_mut() {
                                                for (ck, ckv) in cvo {
                                                    chm.insert(ck.clone(), ckv.clone());
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        } else {
                            fm.insert(k.clone(), v.clone());
                        }
                    }
                }
                if let Some(root) = cfg.as_object_mut() {
                    root.insert("mb_fan".to_string(), fc);
                }
                // fill lai nhu fan_mb.fill_cfg(self.cfg)
                let _ = core_fan::fill_cfg(&mut cfg, &json!(7))
                    .map_err(|e| ApiError::new(e.kind, e.msg))?;
                let mut applied = g.store.applied.clone();
                let mut af = core_fan::fill_cfg(&mut applied, &json!(7))
                    .map_err(|e| ApiError::new(e.kind, e.msg))?;
                if let Some(afm) = af.as_object_mut() {
                    for k in ["sel", "hide_zero", "restore_on_exit"] {
                        if let Some(v) = p.get(k) {
                            afm.insert(k.to_string(), v.clone());
                        }
                    }
                    if let Some(pcm) = p.get("channels").and_then(Value::as_object) {
                        if let Some(achs) =
                            afm.get_mut("channels").and_then(Value::as_object_mut)
                        {
                            for (cid, cv) in pcm {
                                if let (Some(ch), Some(cvo)) =
                                    (achs.get_mut(cid), cv.as_object())
                                {
                                    if let Some(chm) = ch.as_object_mut() {
                                        for k in ["label", "spot"] {
                                            if let Some(v) = cvo.get(k) {
                                                chm.insert(k.to_string(), v.clone());
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if !applied.is_object() {
                    applied = json!({});
                }
                if let Some(o) = applied.as_object_mut() {
                    o.insert("mb_fan".to_string(), af);
                }
                g.store.applied = applied;
            } else {
                if let Some(root) = cfg.as_object_mut() {
                    root.insert("mb_fan".to_string(), fc);
                }
                let _ = core_fan::fill_cfg(&mut cfg, &json!(7))
                    .map_err(|e| ApiError::new(e.kind, e.msg))?;
            }
            g.store.cfg = cfg;
        }
        if do_apply {
            {
                let mut g = self.lock();
                let cfg = g.store.cfg.clone();
                if !g.store.applied.is_object() {
                    g.store.applied = json!({});
                }
                if let Some(ao) = g.store.applied.as_object_mut() {
                    for k in ["mb_fan", "water"] {
                        ao.insert(
                            k.to_string(),
                            cfg.get(k).cloned().unwrap_or_else(|| json!({})),
                        );
                    }
                }
            }
            if let Some(d) = self.devices_ref() {
                d.fan_apply_allowed.store(true, Ordering::SeqCst);
                d.fan_apply_now();
            }
        }
        self.save_cfg();
        let out = {
            let mut g = self.lock();
            let mut cfg = g.store.cfg.clone();
            let fc = core_fan::fill_cfg(&mut cfg, &json!(7))
                .map_err(|e| ApiError::new(e.kind, e.msg))?;
            g.store.cfg = cfg;
            fc
        };
        Ok(json!({"ok": true, "mb_fan": out}))
    }

    /// `AstryxJsApi.mb_fan_apply_all`.
    pub fn mb_fan_apply_all(&self) -> Value {
        if let Some(err) = self.write_locked(DeviceKind::Fan) {
            return err;
        }
        {
            let mut g = self.lock();
            let cfg = g.store.cfg.clone();
            if !g.store.applied.is_object() {
                g.store.applied = json!({});
            }
            if let Some(ao) = g.store.applied.as_object_mut() {
                for k in ["mb_fan", "water"] {
                    ao.insert(
                        k.to_string(),
                        cfg.get(k).cloned().unwrap_or_else(|| json!({})),
                    );
                }
            }
        }
        if let Some(d) = self.devices_ref() {
            d.fan_apply_allowed.store(true, Ordering::SeqCst);
            d.fan_apply_now();
        }
        self.save_cfg();
        json!({"ok": true})
    }

    /// `AstryxJsApi.mb_fan_identify`.
    pub fn mb_fan_identify(&self, cid: Option<&Value>) -> Value {
        if let Some(err) = self.write_locked(DeviceKind::Fan) {
            return err;
        }
        let idx = match py_int_arg(cid) {
            Ok(v) => v,
            Err(e) => return json!({"ok": false, "error": e}),
        };
        let Some(d) = self.devices_ref() else {
            return json!({"ok": true});
        };
        if d.manual {
            d.fan_identify_manual(idx);
            return json!({"ok": true});
        }
        let runner = {
            let mut slot = lock(&d.fan_runner);
            if slot.is_none() {
                if let Some(ctrl) = d.fan_ctrl.get().cloned() {
                    *slot = Some(d.build_fan_runner(ctrl));
                }
            }
            slot.as_ref().cloned()
        };
        if let Some(r) = runner {
            let _ = thread::Builder::new()
                .name("FanIdentify".to_string())
                .spawn(move || {
                    r.identify(idx, 75, 3.0);
                });
        }
        json!({"ok": true})
    }

    /// `AstryxJsApi.mb_fan_redetect`.
    pub fn mb_fan_redetect(&self) -> Value {
        if let Some(d) = self.devices_ref() {
            d.fan_redetect();
        }
        json!({"ok": true})
    }
}

impl Controller {
    /// Bat cac bo doc nen (chi doc) khi co `--live`.
    pub(crate) fn start_devices(&self) {
        if let Some(d) = &self.devices {
            d.start_readers();
            // Chua co --apply-saved: runner quat chi doc (cau hinh tam BIOS),
            // khong ghi PWM nao cho toi khi nguoi dung bam ap dung.
            if !d.set.apply_saved {
                d.start_fan_readonly();
            }
        }
    }

    /// Khoi dong lai cau hinh da ap dung neu co `--apply-saved` (luong nen).
    pub(crate) fn start_saved_async(&self) {
        let apply = self
            .devices
            .as_ref()
            .map(|d| d.set.apply_saved)
            .unwrap_or(false);
        if !apply {
            return;
        }
        let weak = self.this.get().cloned();
        let _ = thread::Builder::new()
            .name("AstryxSavedStartup".to_string())
            .spawn(move || {
                if let Some(w) = weak {
                    if let Some(ctrl) = w.upgrade() {
                        ctrl.apply_saved_startup();
                    }
                }
            });
    }

    /// Dung runner + dong man LCD (theo thu tu shutdown cua Python).
    pub(crate) fn shutdown_devices(&self) {
        let Some(d) = &self.devices else { return };
        let restore_fan = {
            let g = self.lock();
            as_bool(
                g.store
                    .applied
                    .get("mb_fan")
                    .and_then(|f| f.get("restore_on_exit")),
                true,
            )
        };
        d.stop_live(Duration::from_millis(800));
        d.stop_slideshow(Duration::from_millis(500));
        // Thu tu Python: runner man hinh/LED main, roi TURZX, follower RAM, quat.
        d.stop_mb_temp();
        d.stop_turzx(Duration::from_millis(1500));
        if let Some(f) = d.ram_follower() {
            f.stop();
        }
        d.stop_fan(restore_fan);
        d.close_lcd(Duration::from_millis(500));
        d.aura.close();
        {
            let mut g = self.lock();
            g.lcd_open = false;
            g.hub["live_running"] = Value::Bool(false);
        }
    }

    /// Dung cac bo doc Aqua sau khi da dung bo cam bien/FPS.
    pub(crate) fn stop_device_readers(&self) {
        if let Some(d) = &self.devices {
            d.stop_readers(Duration::from_millis(500));
        }
    }
}
