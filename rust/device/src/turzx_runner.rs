//! Vong lap day man TURZX 5.2" theo cau hinh da ap dung (port `TurzxRunner`
//! trong `turzx_screen.py`).
//!
//! - Cau hinh da ap dung, nguon du lieu (`DataFeed.build`), bo mo man va noi ghi
//!   log nhan qua `RunnerHost` (closure).
//! - Dong ho qua `Clock`; moi cho cho deu qua `StopSignal` de test goi tung vong
//!   bang dong ho gia va dung nhanh.
//! - Ve bang `astryx_render::turzx::Renderer` (`render_key`, `render`,
//!   `transport_image`); moi byte ra man di qua `TurzxScreen` (ban that la
//!   `turzx::Screen`, khoa ghi cua `WriteGate` van kiem o do).

use std::collections::{HashMap, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, OnceLock, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use astryx_core::history::History;
use astryx_core::turzx_cfg;
use astryx_core::turzx_proto;
use astryx_render::pil::Image;
use astryx_render::turzx::{media, transport_image, transport_image_cow, Renderer};
use serde_json::{Map, Value};

use crate::io::Clock;
use crate::turzx::{Screen, ScreenError};

pub const RETRY_SECONDS: f64 = 5.0;
pub const OVERLAY_SECONDS: f64 = 1.0;
pub const STREAM_VIDEO_FPS: i64 = 25;
pub const STREAM_QUALITY: i64 = 90;
pub const FLOW_HIGH_WATER: i64 = turzx_proto::FLOW_HIGH_WATER as i64;
pub const FLOW_POLL_SECONDS: f64 = turzx_proto::FLOW_POLL_SECONDS;
pub const FPS_MAX: i64 = 10;
pub const HISTORY_SECONDS: f64 = 600.0;
pub const HISTORY_RATE: f64 = 1.0;
const VIDEO_CONVERSION_TIMEOUT: Duration = Duration::from_secs(300);
const VIDEO_CONVERSION_POLL: Duration = Duration::from_millis(20);

/// Dieu khien dung vong lap: `is_set` nhu `threading.Event.is_set`,
/// `wait` nhu `Event.wait(timeout)` nhung khong tra gia tri.
pub trait StopSignal: Send + Sync {
    fn is_set(&self) -> bool;
    fn wait(&self, seconds: f64);
}

impl StopSignal for AtomicBool {
    fn is_set(&self) -> bool {
        self.load(Ordering::SeqCst)
    }

    fn wait(&self, seconds: f64) {
        if seconds > 0.0 && !self.is_set() {
            thread::sleep(Duration::from_secs_f64(seconds));
        }
    }
}

/// Mot man TURZX ma vong lap dieu khien (ban that `turzx::Screen`, ban gia cho test).
pub trait TurzxScreen: Send {
    fn open(&mut self) -> Result<String, ScreenError>;
    fn close(&mut self);
    fn brightness(&mut self, level: i64) -> Result<Vec<u8>, ScreenError>;
    fn show_landscape(
        &mut self,
        img: &Image,
        fmt: &str,
        quality: i64,
    ) -> Result<Vec<u8>, ScreenError>;
    fn start_stream(
        &mut self,
        fps: i64,
        brightness: Option<i64>,
    ) -> Result<i64, ScreenError>;
    fn feed(&mut self, chunk: &[u8], last: bool) -> Result<i64, ScreenError>;
    fn stream_status(&mut self) -> Result<i64, ScreenError>;
    fn clear_overlay(&mut self) -> Result<(), ScreenError>;
}

impl TurzxScreen for Screen {
    fn open(&mut self) -> Result<String, ScreenError> {
        Screen::open(self)
    }

    fn close(&mut self) {
        Screen::close(self);
    }

    fn brightness(&mut self, level: i64) -> Result<Vec<u8>, ScreenError> {
        Screen::brightness(self, level)
    }

    fn show_landscape(
        &mut self,
        img: &Image,
        fmt: &str,
        quality: i64,
    ) -> Result<Vec<u8>, ScreenError> {
        Screen::show_pil_landscape(self, img, fmt, quality)
    }

    fn start_stream(&mut self, fps: i64, brightness: Option<i64>) -> Result<i64, ScreenError> {
        Screen::start_stream(self, fps, brightness).map(|n| n as i64)
    }

    fn feed(&mut self, chunk: &[u8], last: bool) -> Result<i64, ScreenError> {
        Screen::feed(self, chunk, last).map(|n| n as i64)
    }

    fn stream_status(&mut self) -> Result<i64, ScreenError> {
        Screen::stream_status(self).map(|n| n as i64)
    }

    fn clear_overlay(&mut self) -> Result<(), ScreenError> {
        Screen::clear_overlay(self)
    }
}

/// Cac nguon ngoai cua runner: cau hinh da ap dung / ban nhap, nguon du lieu
/// (`DataFeed.build` tra ve `(data, reg)`), bo mo man va noi ghi log.
pub struct RunnerHost {
    /// `ctrl.applied` (toan bo dict, co khoa `turzx`); `null`/thieu = khong co.
    pub cfg_applied: Box<dyn FnMut() -> Value + Send>,
    /// `ctrl.cfg` (ban nhap, chi dung khi khong co `applied["turzx"]`).
    pub cfg_draft: Box<dyn FnMut() -> Value + Send>,
    /// So hieu phien ban cau hinh (tang moi lan ghi cfg/applied). `None` = khong
    /// biet, moi vong phai doc lai cau hinh. Co so hieu thi vong nao so khong
    /// doi se khong goi `cfg_applied`/`cfg_draft`, khong chep va khong tinh lai
    /// chu ky.
    pub cfg_version: Option<Box<dyn FnMut() -> u64 + Send>>,
    /// `DataFeed.build(now_monotonic)`: `(data, reg)` hoac thong bao loi.
    pub feed: Box<dyn FnMut(f64) -> Result<(Value, Value), String> + Send>,
    /// Bo tao man (ban that: `Screen::new(...)`); moi lan can mo man goi mot lan.
    pub screen_factory: Box<dyn FnMut() -> Result<Box<dyn TurzxScreen>, ScreenError> + Send>,
    /// Noi ghi log (tieng Viet co dau).
    pub log: Box<dyn FnMut(&str) + Send>,
}

/// Co bao hieu `restart()` tu ben ngoai (vd hook test).
#[derive(Clone, Debug, Default)]
pub struct WakeHandle {
    flag: Arc<AtomicBool>,
}

impl WakeHandle {
    pub fn new() -> WakeHandle {
        WakeHandle {
            flag: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn set(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    pub fn clear(&self) {
        self.flag.store(false, Ordering::SeqCst);
    }

    pub fn is_set(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }

    fn take(&self) -> bool {
        self.flag.swap(false, Ordering::SeqCst)
    }
}

/// Thoi gian CPU (giay) tung khau cua mot nhip, dung cho test do toc do
/// (`TurzxRunner::profile_step`). Binh thuong `prof` = None, khong do.
#[derive(Clone, Copy, Debug, Default)]
pub struct PhaseTimes {
    pub snapshot_cfg: f64,
    /// `select_layout` + `config_sig` (gop chung mot khau).
    pub layout_sig: f64,
    /// Rieng loi goi `host.feed` (dung data + registry).
    pub feed: f64,
    /// Thoi gian con lai cua `data_now` (khong ke `feed`).
    pub data_now: f64,
    pub render_key: f64,
    pub render: f64,
    /// `transport_image_cow` + so sanh voi khung da gui.
    pub transport: f64,
    /// Loi goi `screen.show_landscape` (ban that: xoay + nen JPEG).
    pub jpeg: f64,
    /// Ca nhip (gom moi thu).
    pub total: f64,
}

/// Thoi gian CPU cua luong hien tai (giay). Linux: `clock_gettime`; Windows:
/// `GetThreadTimes`; nen tang khac: `Instant` (test chi chay tren Linux/Windows).
fn cpu_seconds() -> f64 {
    #[cfg(target_os = "linux")]
    {
        #[repr(C)]
        struct Timespec {
            tv_sec: i64,
            tv_nsec: i64,
        }
        extern "C" {
            fn clock_gettime(clk_id: i32, tp: *mut Timespec) -> i32;
        }
        const CLOCK_THREAD_CPUTIME_ID: i32 = 3;
        let mut ts = Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        let rc = unsafe { clock_gettime(CLOCK_THREAD_CPUTIME_ID, &mut ts) };
        if rc == 0 {
            return ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9;
        }
        return 0.0;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
        let ft = |f: FILETIME| -> f64 {
            (((f.dwHighDateTime as u64) << 32) | (f.dwLowDateTime as u64)) as f64 * 1e-7
        };
        let mut creation = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut exit = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut kernel = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let mut user = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let ok = unsafe {
            GetThreadTimes(
                GetCurrentThread(),
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        };
        if ok != 0 {
            return ft(kernel) + ft(user);
        }
        return 0.0;
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        use std::sync::OnceLock;
        static START: OnceLock<Instant> = OnceLock::new();
        START.get_or_init(Instant::now).elapsed().as_secs_f64()
    }
}

fn prof_elapsed(t0: Option<f64>) -> Option<f64> {
    t0.map(|t| (cpu_seconds() - t).max(0.0))
}

/// Cau hinh da lam san cho mot vong (cache theo so hieu phien ban cau hinh).
#[derive(Clone)]
struct Prepared {
    version: Option<u64>,
    cfg: Arc<Value>,
    layout: Arc<Value>,
    active: String,
    enabled: bool,
    sig: Arc<str>,
}

struct RunnerState {
    host: RunnerHost,
    renderer: Renderer,
    clock: Arc<dyn Clock>,
    history: History,
    published: Arc<Mutex<Published>>,
    screen: Option<Box<dyn TurzxScreen>>,
    firmware: String,
    mode: String,
    active: String,
    connected: bool,
    state: String,
    error: String,
    sig: Option<String>,
    setup_done: bool,
    next_try: f64,
    video_bytes: Vec<u8>,
    video_path: String,
    chunk_size: i64,
    offset: i64,
    overlay_at: f64,
    data: Option<Value>,
    labels: Value,
    data_at: f64,
    last_overlay: Option<Image>,
    last_overlay_key: Option<Value>,
    last_frame_key: Option<Value>,
    last_tx: Option<Vec<u8>>,
    log_state: String,
    log_token: String,
    snap_src: Option<Value>,
    snap_cfg: Option<Arc<Value>>,
    prep: Option<Prepared>,
    reg_cache: Option<Value>,
    wake: WakeHandle,
    prof: Option<PhaseTimes>,
}

/// Trang thai cong bo cho luong khac doc (khoa ngan, khong bao gio cho vong lap).
struct Published {
    connected: bool,
    firmware: String,
    mode: String,
    active: String,
    state: String,
    error: String,
    history: History,
}

impl Published {
    fn new() -> Published {
        Published {
            connected: false,
            firmware: String::new(),
            mode: String::new(),
            active: String::new(),
            state: "idle".to_string(),
            error: String::new(),
            history: new_history(),
        }
    }

    fn info(&self, running: bool) -> Value {
        let mut m = Map::new();
        m.insert("connected".to_string(), Value::Bool(self.connected));
        m.insert(
            "firmware".to_string(),
            Value::String(self.firmware.clone()),
        );
        m.insert("mode".to_string(), Value::String(self.mode.clone()));
        m.insert("active".to_string(), Value::String(self.active.clone()));
        m.insert("state".to_string(), Value::String(self.state.clone()));
        m.insert("error".to_string(), Value::String(self.error.clone()));
        m.insert("running".to_string(), Value::Bool(running));
        Value::Object(m)
    }
}

struct Control {
    thread: Option<JoinHandle<()>>,
    stop: Option<Arc<AtomicBool>>,
}

struct Inner {
    state: Mutex<RunnerState>,
    published: Arc<Mutex<Published>>,
    wake: WakeHandle,
    ctl: Mutex<Control>,
    cv: Condvar,
    stop_timeout_bits: AtomicU64,
}

/// Vong lap day hinh len man TURZX 5.2".
#[derive(Clone)]
pub struct TurzxRunner {
    inner: Arc<Inner>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn empty_obj() -> Value {
    Value::Object(Map::new())
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn py_repr(v: &Value) -> String {
    match v {
        Value::Null => "None".to_string(),
        Value::Bool(b) => (if *b { "True" } else { "False" }).to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => {
            let quote = if s.contains('\'') && !s.contains('"') {
                '"'
            } else {
                '\''
            };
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
                    c => out.push(c),
                }
            }
            out.push(quote);
            out
        }
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().map(py_repr).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(o) => {
            let parts: Vec<String> = o
                .iter()
                .map(|(k, v)| format!("{}: {}", py_repr(&Value::String(k.clone())), py_repr(v)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

fn py_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => py_repr(other),
    }
}

fn py_truthy_str(v: Option<&Value>) -> String {
    match v {
        Some(x) if truthy(x) => py_str(x),
        _ => String::new(),
    }
}

fn py_int(v: &Value) -> Option<i64> {
    match v {
        Value::Bool(b) => Some(if *b { 1 } else { 0 }),
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f.trunc() as i64)),
        Value::String(s) => {
            let t = s.trim().replace('_', "");
            t.parse::<i64>()
                .ok()
                .or_else(|| t.parse::<f64>().ok().map(|f| f.trunc() as i64))
        }
        _ => None,
    }
}

fn core_err_text(e: &turzx_cfg::Error) -> String {
    if e.msg.is_empty() {
        e.kind.to_string()
    } else {
        e.msg.clone()
    }
}

fn is_device_error(e: &ScreenError) -> bool {
    matches!(
        e,
        ScreenError::DeviceLost(_)
            | ScreenError::DeviceBusy(_)
            | ScreenError::DeviceNotFound(_)
            | ScreenError::DeviceError(_)
    )
}

fn render_err(e: astryx_render::pil::Error) -> ScreenError {
    ScreenError::ValueError(format!("{e}"))
}

fn new_history() -> History {
    match History::new(HISTORY_SECONDS, HISTORY_RATE) {
        Ok(h) => h,
        Err(_) => loop {
            if let Ok(h) = History::new(1.0, 1.0) {
                break h;
            }
        },
    }
}

fn canvas_size(layout: &Value) -> (i64, i64) {
    match layout.get("orient").and_then(Value::as_str) {
        Some("portrait") => (720, 1280),
        _ => (1280, 720),
    }
}

fn select_layout_arc(cfg: &Value, active: &str) -> Arc<Value> {
    let layouts = cfg.get("layouts").and_then(Value::as_object);
    if let Some(m) = layouts {
        if let Some(l) = m.get(active) {
            return Arc::new(l.clone());
        }
        if let Some(l) = m.values().next() {
            return Arc::new(l.clone());
        }
    }
    Arc::new(turzx_cfg::blank_layout(
        &Value::String("Bố cục mới".to_string()),
        &Value::String("landscape".to_string()),
    ))
}

fn canonical_json(v: &Value, out: &mut String) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => out.push_str(&serde_json::to_string(s).unwrap_or_default()),
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical_json(x, out);
            }
            out.push(']');
        }
        Value::Object(o) => {
            let mut keys: Vec<&String> = o.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(k).unwrap_or_default());
                out.push(':');
                if let Some(x) = o.get(*k) {
                    canonical_json(x, out);
                }
            }
            out.push('}');
        }
    }
}

fn config_sig(cfg: &Value, active: &str, layout: &Value) -> String {
    let mut m = Map::new();
    m.insert(
        "active".to_string(),
        Value::String(active.to_string()),
    );
    m.insert(
        "brightness".to_string(),
        cfg.get("brightness").cloned().unwrap_or(Value::Null),
    );
    m.insert("fps".to_string(), cfg.get("fps").cloned().unwrap_or(Value::Null));
    m.insert("layout".to_string(), layout.clone());
    m.insert("rotate".to_string(), cfg.get("rotate").cloned().unwrap_or(Value::Null));
    let mut out = String::new();
    canonical_json(&Value::Object(m), &mut out);
    out
}

fn allowed_stem_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-'
}

fn fnv10(data: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}").chars().take(10).collect()
}

fn turzx_data_dir() -> Option<PathBuf> {
    let base = std::env::var("APPDATA")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("HOME").ok().filter(|s| !s.is_empty()))
        .or_else(|| std::env::var("USERPROFILE").ok().filter(|s| !s.is_empty()))?;
    Some(PathBuf::from(base).join("RogLcdStudio").join("turzx"))
}

/// `.mp4` -> `.h264` 1280x720 baseline 25 fps (nhu `ensure_h264`).
fn ensure_h264(
    src: &str,
    log: &mut dyn FnMut(String),
    cancelled: &dyn Fn() -> bool,
) -> Option<String> {
    let ff = match media::find_ffmpeg() {
        Some(f) => f,
        None => {
            log("TURZX: không tìm thấy ffmpeg trong PATH để chuyển video .mp4.".to_string());
            return None;
        }
    };
    let out_dir = match turzx_data_dir() {
        Some(d) => d.join("videos"),
        None => return None,
    };
    if std::fs::create_dir_all(&out_dir).is_err() {
        return None;
    }
    let p = Path::new(src);
    let raw_stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut stem = String::new();
    for c in raw_stem.chars() {
        if allowed_stem_char(c) {
            stem.push(c);
        } else if !stem.ends_with('_') {
            stem.push('_');
        }
        if stem.len() >= 40 {
            break;
        }
    }
    if stem.is_empty() {
        stem = "video".to_string();
    }
    let abs = std::fs::canonicalize(src).unwrap_or_else(|_| PathBuf::from(src));
    let hash = fnv10(abs.to_string_lossy().as_bytes());
    let out = out_dir.join(format!("{stem}_{hash}.h264"));
    convert_h264(Path::new(&ff), src, &out, VIDEO_CONVERSION_TIMEOUT, cancelled, log)
        .then(|| out.to_string_lossy().into_owned())
}

fn video_cache_is_current(src: &str, out: &Path) -> bool {
    if let (Ok(ost), Ok(sst)) = (fs::metadata(out), fs::metadata(src)) {
        if ost.is_file() && ost.len() > 0 {
            if let (Ok(om), Ok(sm)) = (ost.modified(), sst.modified()) {
                return om >= sm;
            }
        }
    }
    false
}

struct VideoTempFile(PathBuf);

impl VideoTempFile {
    fn create(out: &Path, extension: &str) -> io::Result<(Self, File)> {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        loop {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path = out.with_extension(format!("{}.{id}.{extension}", std::process::id()));
            match OpenOptions::new().read(true).write(true).create_new(true).open(&path) {
                Ok(file) => return Ok((Self(path), file)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
    }
}

impl Drop for VideoTempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Diem tiem chuong trinh va thoi han ffmpeg cho test.
#[doc(hidden)]
pub fn convert_h264(
    ffmpeg: &Path,
    src: &str,
    out: &Path,
    timeout: Duration,
    cancelled: &dyn Fn() -> bool,
    log: &mut dyn FnMut(String),
) -> bool {
    type Conversion = OnceLock<bool>;
    static CONVERSIONS: LazyLock<Mutex<HashMap<PathBuf, Weak<Conversion>>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));
    if cancelled() {
        return false;
    }
    let start = Instant::now();
    let key = match (out.parent().and_then(|p| fs::canonicalize(p).ok()), out.file_name()) {
        (Some(dir), Some(name)) => dir.join(name),
        _ => out.to_path_buf(),
    };
    let (conversion, owner) = {
        let mut conversions = lock(&CONVERSIONS);
        conversions.retain(|_, entry| entry.strong_count() > 0);
        match conversions.get(&key).and_then(Weak::upgrade) {
            Some(active) if active.get().is_none() => (active, false),
            _ => {
                let active = Arc::new(Conversion::new());
                conversions.insert(key, Arc::downgrade(&active));
                (active, true)
            }
        }
    };
    if !owner {
        loop {
            if cancelled() {
                return false;
            }
            if let Some(ok) = conversion.get() {
                return *ok;
            }
            let remaining = timeout.saturating_sub(start.elapsed());
            if remaining.is_zero() {
                return false;
            }
            thread::sleep(VIDEO_CONVERSION_POLL.min(remaining));
        }
    }

    // Kiem tra cache sau khi nhan quyen chuyen de tranh spawn lai khi vua rename.
    let result = if video_cache_is_current(src, out) {
        Ok(())
    } else {
        run_ffmpeg(ffmpeg, src, out, timeout.saturating_sub(start.elapsed()), cancelled)
    };
    let _ = conversion.set(result.is_ok());
    if let Err(e) = &result {
        if e.kind() != io::ErrorKind::Interrupted {
            log(format!("TURZX: chuyển video lỗi ({e})."));
        }
    }
    result.is_ok()
}

fn run_ffmpeg(
    ffmpeg: &Path,
    src: &str,
    out: &Path,
    timeout: Duration,
    cancelled: &dyn Fn() -> bool,
) -> io::Result<()> {
    if cancelled() {
        return Err(io::Error::from(io::ErrorKind::Interrupted));
    }
    let (temp, output_file) = VideoTempFile::create(out, "tmp")?;
    drop(output_file);
    // Ghi stderr ra tep de ong khong day khi cho; chi doc phan cuoi neu loi.
    let (_stderr_temp, mut stderr) = VideoTempFile::create(out, "stderr")?;
    let start = Instant::now();
    let mut child = Command::new(ffmpeg)
        .args([
            "-y",
            "-loglevel",
            "error",
            "-i",
            src,
            "-an",
            "-c:v",
            "libx264",
            "-profile:v",
            "baseline",
            "-level",
            "3.1",
            "-pix_fmt",
            "yuv420p",
            "-vf",
            "scale=1280:720:force_original_aspect_ratio=decrease,pad=1280:720:(ow-iw)/2:(oh-ih)/2:black,fps=25",
            "-preset",
            "veryfast",
            "-crf",
            "23",
            "-f",
            "h264",
        ])
        .arg(&temp.0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(stderr.try_clone()?))
        .spawn()?;
    let status = loop {
        let remaining = timeout.saturating_sub(start.elapsed());
        let error = if cancelled() {
            io::Error::from(io::ErrorKind::Interrupted)
        } else if remaining.is_zero() {
            io::Error::new(io::ErrorKind::TimedOut, "ffmpeg quá thời hạn chuyển video")
        } else {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    thread::sleep(VIDEO_CONVERSION_POLL.min(remaining));
                    continue;
                }
                Err(e) => e,
            }
        };
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    };
    if !status.success() {
        let mut tail = Vec::new();
        if let Ok(meta) = stderr.metadata() {
            const TAIL_BYTES: u64 = 8192;
            if stderr.seek(SeekFrom::Start(meta.len().saturating_sub(TAIL_BYTES))).is_ok() {
                let _ = stderr.take(TAIL_BYTES).read_to_end(&mut tail);
            }
        }
        let text = String::from_utf8_lossy(&tail);
        let detail = text.trim().lines().last().unwrap_or("");
        let message = if detail.is_empty() {
            format!("ffmpeg chuyển video lỗi ({status})")
        } else {
            format!("ffmpeg chuyển video lỗi: {detail}")
        };
        return Err(io::Error::other(message));
    }
    if fs::metadata(&temp.0)?.len() == 0 {
        return Err(io::Error::other("ffmpeg tạo tệp video rỗng"));
    }
    if cancelled() {
        return Err(io::Error::from(io::ErrorKind::Interrupted));
    }
    fs::rename(&temp.0, out)
}

/// `layout_video_path`: duong dan video H.264 cua bo cuc (None neu khong phai video).
pub fn layout_video_path(
    base_dir: &Path,
    layout: &Value,
    log: &mut dyn FnMut(String),
) -> Option<String> {
    layout_video_path_inner(base_dir, layout, log, &|| false)
}

fn layout_video_path_inner(
    base_dir: &Path,
    layout: &Value,
    log: &mut dyn FnMut(String),
    cancelled: &dyn Fn() -> bool,
) -> Option<String> {
    let bg = layout.get("background")?.as_object()?;
    if bg.get("type").and_then(Value::as_str).unwrap_or("") != "video" {
        return None;
    }
    let val = match bg.get("value") {
        Some(v) if truthy(v) => v.clone(),
        _ => Value::String(media::DEFAULT_VIDEO_NAME.to_string()),
    };
    let src = media::resolve_path(base_dir, Some(&val))?;
    let low = src.to_lowercase();
    if low.ends_with(".h264") {
        return Some(src);
    }
    if low.ends_with(".mp4") {
        return ensure_h264(&src, log, cancelled);
    }
    None
}

impl RunnerState {
    fn new(
        host: RunnerHost,
        renderer: Renderer,
        clock: Arc<dyn Clock>,
        wake: WakeHandle,
        published: Arc<Mutex<Published>>,
    ) -> RunnerState {
        RunnerState {
            host,
            renderer,
            clock,
            history: new_history(),
            published,
            screen: None,
            firmware: String::new(),
            mode: String::new(),
            active: String::new(),
            connected: false,
            state: "idle".to_string(),
            error: String::new(),
            sig: None,
            setup_done: false,
            next_try: 0.0,
            video_bytes: Vec::new(),
            video_path: String::new(),
            chunk_size: 0,
            offset: 0,
            overlay_at: 0.0,
            data: None,
            labels: empty_obj(),
            data_at: f64::NEG_INFINITY,
            last_overlay: None,
            last_overlay_key: None,
            last_frame_key: None,
            last_tx: None,
            log_state: "start".to_string(),
            log_token: String::new(),
            snap_src: None,
            snap_cfg: None,
            prep: None,
            reg_cache: None,
            wake,
            prof: None,
        }
    }

    fn log(&mut self, msg: &str) {
        (self.host.log)(msg);
    }

    fn log_state_change(&mut self, state: &str, message: &str) {
        if state == self.log_state {
            return;
        }
        self.log_state = state.to_string();
        self.log(message);
    }

    fn log_token_change(&mut self, token: &str, message: &str) {
        if token == self.log_token {
            return;
        }
        self.log_token = token.to_string();
        self.log(message);
    }

    fn prof_begin(&self) -> Option<f64> {
        if self.prof.is_some() {
            Some(cpu_seconds())
        } else {
            None
        }
    }

    fn prof_add(&mut self, t0: Option<f64>, slot: fn(&mut PhaseTimes) -> &mut f64) {
        self.prof_add_dur(prof_elapsed(t0), slot);
    }

    fn prof_add_dur(&mut self, d: Option<f64>, slot: fn(&mut PhaseTimes) -> &mut f64) {
        if let Some(d) = d {
            if let Some(p) = self.prof.as_mut() {
                *slot(p) += d;
            }
        }
    }

    /// Cong bo thong tin doc duoc (khoa rieng, giu rat ngan; khong cho vong lap).
    fn publish(&self) {
        let mut p = lock(&self.published);
        p.connected = self.connected && self.screen.is_some();
        p.firmware = self.firmware.clone();
        p.mode = self.mode.clone();
        p.active = self.active.clone();
        p.state = self.state.clone();
        p.error = self.error.clone();
    }

    /// Doc cau hinh (da fill) tu `applied["turzx"]` (cache theo noi dung) hoac
    /// ban nhap; tra `Arc` de khong chep lai khi cau hinh khong doi.
    fn refresh_snapshot(&mut self) -> Result<Arc<Value>, String> {
        let applied = (self.host.cfg_applied)();
        if let Some(t) = applied.get("turzx") {
            if t.is_object() {
                let t = t.clone();
                if self.snap_src.as_ref() == Some(&t) {
                    if let Some(c) = &self.snap_cfg {
                        return Ok(Arc::clone(c));
                    }
                }
                let mut wrapper = Value::Object(Map::from_iter([(
                    "turzx".to_string(),
                    t.clone(),
                )]));
                let out = turzx_cfg::fill_cfg(&mut wrapper).map_err(|e| core_err_text(&e))?;
                let arc = Arc::new(out);
                self.snap_src = Some(t);
                self.snap_cfg = Some(Arc::clone(&arc));
                return Ok(arc);
            }
        }
        let draft = (self.host.cfg_draft)();
        let t = match draft.get("turzx") {
            Some(v) if v.is_object() => v.clone(),
            _ => empty_obj(),
        };
        let mut wrapper = Value::Object(Map::from_iter([("turzx".to_string(), t)]));
        let out = turzx_cfg::fill_cfg(&mut wrapper).map_err(|e| core_err_text(&e))?;
        Ok(Arc::new(out))
    }

    /// `_snapshot_cfg`: cau hinh da fill (ban sao cho noi goi ngoai).
    pub fn snapshot_cfg(&mut self) -> Result<Value, String> {
        let arc = self.refresh_snapshot()?;
        Ok((*arc).clone())
    }

    /// Lay cau hinh + layout + chu ky cho vong nay. Co so hieu phien ban thi
    /// vong sau chi so sanh so hieu (khong chep cau hinh, khong tinh chu ky).
    fn prepare_cfg(&mut self) -> Result<Prepared, String> {
        let t_snap = self.prof_begin();
        let ver = match self.host.cfg_version.as_mut() {
            Some(f) => Some(f()),
            None => None,
        };
        if let Some(v) = ver {
            let hit = self
                .prep
                .as_ref()
                .map(|p| p.version == Some(v))
                .unwrap_or(false);
            if hit {
                self.prof_add(t_snap, |p| &mut p.snapshot_cfg);
                if let Some(p) = &self.prep {
                    return Ok(p.clone());
                }
            }
        }
        let cfg = self.refresh_snapshot()?;
        self.prof_add(t_snap, |p| &mut p.snapshot_cfg);
        let t_layout = self.prof_begin();
        let enabled = match cfg.get("enabled") {
            Some(v) => truthy(v),
            None => true,
        };
        let active = py_truthy_str(cfg.get("active"));
        let layout = select_layout_arc(&cfg, &active);
        let sig: Arc<str> = if enabled {
            Arc::from(config_sig(&cfg, &active, &layout).as_str())
        } else {
            Arc::from("")
        };
        let p = Prepared {
            version: ver,
            cfg,
            layout,
            active,
            enabled,
            sig,
        };
        self.prof_add(t_layout, |p| &mut p.layout_sig);
        self.prep = Some(p.clone());
        Ok(p)
    }

    /// `_data_now`: doc nguon toi da 1 lan/giay, lich su chi luu nguon graph dang dung.
    fn ensure_data(&mut self, now: f64, layout: &Value) {
        if self.data.is_none() || (now - self.data_at) >= 1.0 {
            let t_feed = self.prof_begin();
            let res = (self.host.feed)(now);
            self.prof_add(t_feed, |p| &mut p.feed);
            match res {
                Ok((data, reg)) => {
                    if let Some(obj) = reg.as_object() {
                        if self.reg_cache.as_ref() != Some(&reg) {
                            let mut labels = Map::new();
                            for (k, m) in obj {
                                if let Some(mo) = m.as_object() {
                                    let lab = match mo.get("label") {
                                        Some(v) if truthy(v) => py_str(v),
                                        _ => String::new(),
                                    };
                                    labels.insert(k.clone(), Value::String(lab));
                                }
                            }
                            self.labels = Value::Object(labels);
                            self.reg_cache = Some(reg);
                        }
                        self.data = Some(data);
                    } else {
                        let msg = format!(
                            "'{}' object has no attribute 'items'",
                            reg.as_str().unwrap_or("object")
                        );
                        self.log_token_change(
                            "dataerr",
                            &format!("TURZX: lỗi đọc nguồn dữ liệu ({msg})"),
                        );
                        if self.data.is_none() {
                            self.data = Some(empty_obj());
                        }
                    }
                }
                Err(msg) => {
                    self.log_token_change(
                        "dataerr",
                        &format!("TURZX: lỗi đọc nguồn dữ liệu ({msg})"),
                    );
                    if self.data.is_none() {
                        self.data = Some(empty_obj());
                    }
                }
            }
            self.data_at = now;
            let keys = astryx_render::turzx::graph_sources(layout);
            if let Some(d) = self.data.as_ref() {
                let _ = self.history.extend(d, Some(&keys));
                let mut p = lock(&self.published);
                let _ = p.history.extend(d, Some(&keys));
            }
        }
    }

    pub fn data_now(&mut self, now: f64, layout: &Value) -> Value {
        self.ensure_data(now, layout);
        match &self.data {
            Some(v) if v.is_object() => v.clone(),
            _ => empty_obj(),
        }
    }

    fn close_screen(&mut self) {
        let scr = self.screen.take();
        if let Some(mut s) = scr {
            s.close();
        }
        self.connected = false;
        self.setup_done = false;
        self.video_bytes.clear();
        self.last_overlay = None;
        self.last_overlay_key = None;
        self.last_frame_key = None;
        self.last_tx = None;
        self.publish();
    }

    fn classify_open_error(&mut self, e: &ScreenError, now: f64) {
        let (state, msg) = match e {
            ScreenError::DeviceBusy(m) => (
                "busy",
                format!(
                    "Màn đang bị chương trình khác giữ ({m}); thử lại sau 5s."
                ),
            ),
            ScreenError::DeviceNotFound(m) => (
                "missing",
                format!(
                    "Không thấy màn TURZX 5.2\" (1CBE:0050) ({m}); thử lại sau 5s."
                ),
            ),
            ScreenError::DeviceLost(m) => (
                "lost",
                format!("Mất kết nối màn TURZX ({m}); thử lại sau 5s."),
            ),
            ScreenError::WriteLocked(_) => (
                "locked",
                format!(
                    "Màn TURZX đang bị khoá ghi ({}); thử lại sau 5s.",
                    e.message()
                ),
            ),
            _ => ("error", format!("Lỗi mở màn TURZX: {}", e.message())),
        };
        self.state = state.to_string();
        self.error = msg.clone();
        self.log_state_change(state, &msg);
        let _ = now;
    }

    /// `_open_screen`: mo man; loi -> doi trang thai + hen `next_try`.
    pub fn open_screen(&mut self, _cfg: &Value, now: f64) -> bool {
        let mut screen_opt: Option<Box<dyn TurzxScreen>> = None;
        let res: Result<String, ScreenError> = match (self.host.screen_factory)() {
            Ok(mut s) => {
                let r = s.open();
                screen_opt = Some(s);
                r
            }
            Err(e) => Err(e),
        };
        match res {
            Ok(fw) => {
                self.screen = screen_opt;
                self.connected = true;
                self.firmware = fw;
                self.error.clear();
                self.state = "ok".to_string();
                let disp = if self.firmware.is_empty() {
                    "?".to_string()
                } else {
                    self.firmware.clone()
                };
                self.log_state_change("ok", &format!("TURZX: đã mở màn (firmware {disp})."));
                self.publish();
                true
            }
            Err(e) => {
                self.classify_open_error(&e, now);
                if let Some(mut s) = screen_opt {
                    s.close();
                }
                self.connected = false;
                self.next_try = now + RETRY_SECONDS;
                self.publish();
                false
            }
        }
    }

    /// `_lose`: mat ket noi -> log, dong man, hen thu lai.
    pub fn lose(&mut self, e: &ScreenError, now: f64) {
        let msg = format!(
            "Mất kết nối màn TURZX ({}); thử lại sau 5s.",
            e.message()
        );
        self.state = "lost".to_string();
        self.error = msg.clone();
        self.log_state_change("lost", &msg);
        self.close_screen();
        self.next_try = now + RETRY_SECONDS;
    }

    fn lose_locked(&mut self, e: &ScreenError, now: f64) {
        let msg = format!(
            "Màn TURZX đang bị khoá ghi ({}); thử lại sau 5s.",
            e.message()
        );
        self.state = "locked".to_string();
        self.error = msg.clone();
        self.log_state_change("locked", &msg);
        self.close_screen();
        self.next_try = now + RETRY_SECONDS;
    }

    fn setup_screen(
        &mut self,
        cfg: &Value,
        layout: &Value,
        now: f64,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<bool, ScreenError> {
        let Some(mut screen) = self.screen.take() else {
            return Ok(false);
        };
        let res = self.setup_screen_inner(&mut *screen, cfg, layout, now, cancelled);
        self.screen = Some(screen);
        self.publish();
        res
    }

    fn setup_screen_inner(
        &mut self,
        screen: &mut dyn TurzxScreen,
        cfg: &Value,
        layout: &Value,
        now: f64,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<bool, ScreenError> {
        let brightness = match cfg.get("brightness") {
            Some(v) => py_int(v).unwrap_or(80),
            None => 80,
        };
        let mut use_stream = false;
        let mut video_path = String::new();
        let orient = layout.get("orient").and_then(Value::as_str).unwrap_or("");
        let bg_type = layout
            .get("background")
            .and_then(|b| b.get("type"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if orient == "landscape" && bg_type == "video" {
            let base = self.renderer.base_dir.clone();
            let mut log_lines: VecDeque<String> = VecDeque::new();
            video_path = {
                let mut log_cb = |m: String| log_lines.push_back(m);
                layout_video_path_inner(&base, layout, &mut log_cb, cancelled).unwrap_or_default()
            };
            while let Some(m) = log_lines.pop_front() {
                self.log(&m);
            }
            if cancelled() {
                return Ok(false);
            }
            if !video_path.is_empty() {
                match std::fs::read(&video_path) {
                    Ok(data) if !data.is_empty() => {
                        self.video_bytes = data;
                        use_stream = true;
                    }
                    Ok(_) => {}
                    Err(e) => {
                        let msg = format!(
                            "TURZX: không đọc được video {video_path} ({e}); dùng chế độ frames."
                        );
                        self.log_token_change("videoerr", &msg);
                    }
                }
            }
        }
        if use_stream {
            let size = screen.start_stream(STREAM_VIDEO_FPS, Some(brightness))?;
            self.chunk_size = size;
            self.offset = 0;
            self.video_path = video_path.clone();
            self.overlay_at = now;
            self.last_overlay = None;
            self.last_overlay_key = None;
            self.mode = "stream".to_string();
            let base_name = Path::new(&video_path)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let msg = format!(
                "TURZX: stream video ({base_name}, chunk {size} byte)."
            );
            self.log_token_change(&format!("stream:{video_path}"), &msg);
        } else {
            self.mode = "frames".to_string();
            self.video_bytes.clear();
            self.video_path.clear();
            self.last_frame_key = None;
            self.last_tx = None;
            screen.clear_overlay()?;
            screen.brightness(brightness)?;
            self.log_token_change("frames", "TURZX: chế độ frames.");
        }
        self.setup_done = true;
        Ok(true)
    }

    /// `_next_chunk`: mot khung video; het thi quay lai dau va `last=true`.
    pub fn next_chunk(&mut self) -> (Vec<u8>, bool) {
        let total = self.video_bytes.len() as i64;
        if total <= 0 {
            return (Vec::new(), true);
        }
        let mut size = if self.chunk_size != 0 {
            self.chunk_size
        } else {
            turzx_proto::DEFAULT_CHUNK_SIZE as i64
        };
        if size < 1 {
            size = 1;
        }
        let start = if self.offset >= 0 && self.offset < total {
            self.offset
        } else {
            0
        };
        let end = start.saturating_add(size).min(total);
        let last = end >= total;
        let chunk = self.video_bytes[start as usize..end as usize].to_vec();
        self.offset = if last { 0 } else { end };
        (chunk, last)
    }

    fn send_overlay_inner(
        &mut self,
        screen: &mut dyn TurzxScreen,
        layout: &Value,
        cfg: &Value,
        data: &Value,
        _now: f64,
        force_render: bool,
    ) -> Result<(), ScreenError> {
        let wall = self.clock.wall();
        let key = self
            .renderer
            .render_key(layout, data, Some(&self.history), wall)
            .map_err(render_err)?;
        let need = force_render
            || self.last_overlay.is_none()
            || self.last_overlay_key.as_ref() != Some(&key);
        if need {
            let (w, h) = canvas_size(layout);
            let img = self
                .renderer
                .render(
                    layout,
                    data,
                    Some(&self.history),
                    Some((w, h)),
                    true,
                    wall,
                    Some(&self.labels),
                )
                .map_err(render_err)?;
            let rotate = match cfg.get("rotate") {
                Some(v) => py_int(v).unwrap_or(0),
                None => 0,
            };
            let send_img = transport_image(&img, rotate).map_err(render_err)?;
            self.last_overlay = Some(send_img);
            self.last_overlay_key = Some(key);
        }
        let Some(img) = self.last_overlay.as_ref() else {
            return Ok(());
        };
        screen.show_landscape(img, "png", STREAM_QUALITY)?;
        Ok(())
    }

    /// `_send_overlay`: ve lop phu (cache theo key) roi gui PNG.
    pub fn send_overlay(
        &mut self,
        layout: &Value,
        cfg: &Value,
        data: &Value,
        now: f64,
        force_render: bool,
    ) -> Result<(), ScreenError> {
        let Some(mut screen) = self.screen.take() else {
            return Ok(());
        };
        let res = self.send_overlay_inner(&mut *screen, layout, cfg, data, now, force_render);
        self.screen = Some(screen);
        res
    }

    fn stream_tick_inner(
        &mut self,
        screen: &mut dyn TurzxScreen,
        layout: &Value,
        cfg: &Value,
        now: f64,
        stop: &dyn StopSignal,
    ) -> Result<(), ScreenError> {
        let mut current = now;
        if current >= self.overlay_at || self.last_overlay.is_none() {
            let data = self.data_now(current, layout);
            self.send_overlay_inner(screen, layout, cfg, &data, current, false)?;
            self.overlay_at = current + OVERLAY_SECONDS;
        }
        let (chunk, last) = self.next_chunk();
        let mut depth = screen.feed(&chunk, last)?;
        while depth > FLOW_HIGH_WATER && !stop.is_set() {
            current = self.clock.monotonic();
            if current >= self.overlay_at {
                let data = self.data_now(current, layout);
                self.send_overlay_inner(screen, layout, cfg, &data, current, false)?;
                self.overlay_at = current + OVERLAY_SECONDS;
            }
            stop.wait(FLOW_POLL_SECONDS);
            depth = screen.stream_status()?;
        }
        Ok(())
    }

    /// `_stream_tick`: lop phu theo chu ky + chunk video; cho hang doi man nha bot.
    pub fn stream_tick(
        &mut self,
        layout: &Value,
        cfg: &Value,
        now: f64,
        stop: &dyn StopSignal,
    ) -> Result<(), ScreenError> {
        let Some(mut screen) = self.screen.take() else {
            return Ok(());
        };
        let res = self.stream_tick_inner(&mut *screen, layout, cfg, now, stop);
        self.screen = Some(screen);
        res
    }

    fn frames_tick_inner(
        &mut self,
        screen: &mut dyn TurzxScreen,
        layout: &Value,
        cfg: &Value,
        now: f64,
    ) -> Result<(), ScreenError> {
        let t_data = self.prof_begin();
        self.ensure_data(now, layout);
        self.prof_add(t_data, |p| &mut p.data_now);
        let wall = self.clock.wall();
        // Muon `data` (trong `self.data`) thay vi chep; chi giu borrow trong
        // khoi nay de sau do con sua duoc cac truong khac cua self.
        let (key, img_opt, d_key, d_render) = {
            let empty = empty_obj();
            let data: &Value = match &self.data {
                Some(v) if v.is_object() => v,
                _ => &empty,
            };
            let t_key = self.prof_begin();
            let key = self
                .renderer
                .render_key(layout, data, Some(&self.history), wall)
                .map_err(render_err)?;
            let d_key = prof_elapsed(t_key);
            let same_key =
                self.last_frame_key.as_ref() == Some(&key) && self.last_tx.is_some();
            let mut img = None;
            let mut d_render = None;
            if !same_key {
                let (w, h) = canvas_size(layout);
                let t_render = self.prof_begin();
                img = Some(
                    self.renderer
                        .render(
                            layout,
                            data,
                            Some(&self.history),
                            Some((w, h)),
                            false,
                            wall,
                            Some(&self.labels),
                        )
                        .map_err(render_err)?,
                );
                d_render = prof_elapsed(t_render);
            }
            (key, img, d_key, d_render)
        };
        self.prof_add_dur(d_key, |p| &mut p.render_key);
        self.prof_add_dur(d_render, |p| &mut p.render);
        let Some(img) = img_opt else {
            return Ok(());
        };
        let rotate = match cfg.get("rotate") {
            Some(v) => py_int(v).unwrap_or(0),
            None => 0,
        };
        let t_tr = self.prof_begin();
        let send_img = transport_image_cow(&img, rotate).map_err(render_err)?;
        // So voi khung da gui truoc khi chep; chi chep khi that su gui.
        let same = self
            .last_tx
            .as_ref()
            .map(|tx| tx.as_slice() == send_img.data())
            .unwrap_or(false);
        self.last_frame_key = Some(key);
        let d_tr = prof_elapsed(t_tr);
        self.prof_add_dur(d_tr, |p| &mut p.transport);
        if same {
            return Ok(());
        }
        let t_jpeg = self.prof_begin();
        screen.show_landscape(&send_img, "jpeg", STREAM_QUALITY)?;
        let d_jpeg = prof_elapsed(t_jpeg);
        self.prof_add_dur(d_jpeg, |p| &mut p.jpeg);
        self.last_tx = Some(send_img.data().to_vec());
        Ok(())
    }

    /// `_frames_tick`: ve khung tinh va chi gui khi du lieu/khung doi.
    pub fn frames_tick(
        &mut self,
        layout: &Value,
        cfg: &Value,
        now: f64,
    ) -> Result<(), ScreenError> {
        let Some(mut screen) = self.screen.take() else {
            return Ok(());
        };
        let res = self.frames_tick_inner(&mut *screen, layout, cfg, now);
        self.screen = Some(screen);
        res
    }

    fn iteration(&mut self, stop: &dyn StopSignal) {
        if let Err(msg) = self.iteration_inner(stop) {
            let token = format!("loop:{msg}");
            let text = format!("TURZX: lỗi vòng lặp ({msg}); thử lại.");
            self.log_token_change(&token, &text);
            stop.wait(0.5);
        }
    }

    fn iteration_inner(&mut self, stop: &dyn StopSignal) -> Result<(), String> {
        let woke = self.wake.take();
        let prep = self.prepare_cfg()?;
        let Prepared {
            cfg,
            layout,
            active,
            enabled,
            sig,
            ..
        } = prep;
        if !enabled {
            self.close_screen();
            self.mode.clear();
            self.active.clear();
            self.sig = None;
            self.log_state_change("disabled", "TURZX: đã tắt.");
            self.publish();
            stop.wait(0.5);
            return Ok(());
        }
        let now = self.clock.monotonic();
        if self.sig.as_deref() != Some(sig.as_ref()) {
            self.sig = Some(sig.to_string());
            self.active = active.clone();
            self.close_screen();
            self.next_try = 0.0;
            self.log_state_change("reload", "TURZX: cấu hình thay đổi, thiết lập lại màn.");
        }
        if self.screen.is_none() {
            if woke {
                self.next_try = 0.0;
            }
            if now < self.next_try {
                let wait = (self.next_try - now).min(0.5).max(0.02);
                stop.wait(wait);
                return Ok(());
            }
            if !self.open_screen(&cfg, now) {
                let after = self.clock.monotonic();
                let wait = (self.next_try - after).min(0.5).max(0.02);
                stop.wait(wait);
                return Ok(());
            }
            self.setup_done = false;
        }
        if !self.setup_done {
            let wake = self.wake.clone();
            let cancelled = || stop.is_set() || wake.is_set();
            match self.setup_screen(&cfg, &layout, now, &cancelled) {
                Ok(true) => {}
                Ok(false) => return Ok(()),
                Err(e) => {
                    if let ScreenError::WriteLocked(_) = &e {
                        self.lose_locked(&e, self.clock.monotonic());
                        return Ok(());
                    }
                    if is_device_error(&e) {
                        self.lose(&e, self.clock.monotonic());
                        return Ok(());
                    }
                    let msg = e.message();
                    let token = format!("setuperr:{msg}");
                    let text = format!("TURZX: lỗi thiết lập màn ({msg}); thử lại.");
                    self.log_token_change(&token, &text);
                    self.next_try = self.clock.monotonic() + RETRY_SECONDS;
                    self.close_screen();
                    return Ok(());
                }
            }
        }
        if self.mode == "stream" {
            if self.wake.is_set() {
                self.wake.clear();
            }
            match self.stream_tick(&layout, &cfg, now, stop) {
                Ok(()) => {}
                Err(e) => {
                    if let ScreenError::WriteLocked(_) = &e {
                        self.lose_locked(&e, self.clock.monotonic());
                    } else if is_device_error(&e) {
                        self.lose(&e, self.clock.monotonic());
                    } else {
                        let msg = e.message();
                        let token = format!("tickerr:{msg}");
                        let text = format!("TURZX: lỗi một nhịp stream ({msg}); bỏ qua.");
                        self.log_token_change(&token, &text);
                        stop.wait(0.1);
                    }
                }
            }
        } else {
            if self.wake.is_set() {
                self.wake.clear();
            }
            match self.frames_tick(&layout, &cfg, now) {
                Ok(()) => {}
                Err(e) => {
                    if let ScreenError::WriteLocked(_) = &e {
                        self.lose_locked(&e, self.clock.monotonic());
                    } else if is_device_error(&e) {
                        self.lose(&e, self.clock.monotonic());
                    } else {
                        let msg = e.message();
                        let token = format!("tickerr:{msg}");
                        let text = format!("TURZX: lỗi một nhịp vẽ ({msg}); bỏ qua.");
                        self.log_token_change(&token, &text);
                        stop.wait(0.2);
                    }
                }
            }
            let fps = cfg
                .get("fps")
                .and_then(py_int)
                .unwrap_or(2)
                .clamp(1, FPS_MAX);
            let period = 1.0 / (fps as f64);
            let spent = self.clock.monotonic() - now;
            let wait = (period - spent).max(0.01);
            stop.wait(wait);
        }
        Ok(())
    }
}

struct ThreadStop {
    inner: Arc<Inner>,
    flag: Arc<AtomicBool>,
}

impl StopSignal for ThreadStop {
    fn is_set(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }

    fn wait(&self, seconds: f64) {
        if seconds <= 0.0 {
            return;
        }
        let deadline = Instant::now() + Duration::from_secs_f64(seconds);
        let mut ctl = lock(&self.inner.ctl);
        loop {
            if self.flag.load(Ordering::SeqCst) {
                return;
            }
            let now = Instant::now();
            if now >= deadline {
                return;
            }
            let rem = deadline.saturating_duration_since(now);
            let (g, _) = self
                .inner
                .cv
                .wait_timeout(ctl, rem)
                .unwrap_or_else(|e| e.into_inner());
            ctl = g;
        }
    }
}

impl Inner {
    fn run_thread(&self, stop: &dyn StopSignal) {
        while !stop.is_set() {
        {
            let mut st = lock(&self.state);
            st.iteration(stop);
            st.publish();
        }
            if !stop.is_set() {
                let st = lock(&self.state);
                if st.mode == "stream" && !stop.is_set() {
                    // Che do stream khong ngu cuoi vong (nhu ban Python); nha khoa
                    // de `stop()`/`info()` khong bi chan giua cac vong.
                    drop(st);
                    thread::yield_now();
                }
            }
        }
        {
            let mut st = lock(&self.state);
            st.close_screen();
        }
        let mut ctl = lock(&self.ctl);
        ctl.thread = None;
        ctl.stop = None;
        self.cv.notify_all();
    }
}

impl TurzxRunner {
    /// Tao runner voi co `wake` moi.
    pub fn new(host: RunnerHost, renderer: Renderer, clock: Arc<dyn Clock>) -> TurzxRunner {
        TurzxRunner::with_wake(host, renderer, clock, WakeHandle::new())
    }

    /// Nhu `new` nhung dung `WakeHandle` co san (cho hook test goi `restart`).
    pub fn with_wake(
        host: RunnerHost,
        renderer: Renderer,
        clock: Arc<dyn Clock>,
        wake: WakeHandle,
    ) -> TurzxRunner {
        let published = Arc::new(Mutex::new(Published::new()));
        let state = RunnerState::new(
            host,
            renderer,
            clock.clone(),
            wake.clone(),
            Arc::clone(&published),
        );
        TurzxRunner {
            inner: Arc::new(Inner {
                state: Mutex::new(state),
                published,
                wake,
                ctl: Mutex::new(Control {
                    thread: None,
                    stop: None,
                }),
                cv: Condvar::new(),
                stop_timeout_bits: AtomicU64::new(4.0f64.to_bits()),
            }),
        }
    }

    pub fn set_stop_timeout(&self, secs: f64) {
        self.inner
            .stop_timeout_bits
            .store(secs.to_bits(), Ordering::SeqCst);
    }

    fn stop_timeout(&self) -> f64 {
        f64::from_bits(self.inner.stop_timeout_bits.load(Ordering::SeqCst))
    }

    pub fn wake_handle(&self) -> WakeHandle {
        self.inner.wake.clone()
    }

    pub fn running(&self) -> bool {
        let ctl = lock(&self.inner.ctl);
        match &ctl.thread {
            Some(h) => !h.is_finished(),
            None => false,
        }
    }

    pub fn connected(&self) -> bool {
        lock(&self.inner.published).connected
    }

    pub fn info(&self) -> Value {
        let running = self.running();
        let p = lock(&self.inner.published);
        p.info(running)
    }

    pub fn history_snapshot(&self) -> Value {
        let p = lock(&self.inner.published);
        p.history.snapshot(None)
    }

    pub fn history_values(&self, key: &str) -> Vec<Value> {
        let p = lock(&self.inner.published);
        p.history.values(key)
    }

    /// Mot vong co do thoi gian CPU tung khau (test do toc do; khong dung trong
    /// ban chay). Tra ve giay CPU cua tung khau trong vong nay.
    pub fn profile_step(&self, stop: &dyn StopSignal) -> PhaseTimes {
        if stop.is_set() {
            return PhaseTimes::default();
        }
        let mut st = lock(&self.inner.state);
        st.prof = Some(PhaseTimes::default());
        let t0 = cpu_seconds();
        st.iteration(stop);
        let total = (cpu_seconds() - t0).max(0.0);
        st.publish();
        let mut p = st.prof.take().unwrap_or_default();
        p.total = total;
        p.data_now = (p.data_now - p.feed).max(0.0);
        p
    }

    pub fn snapshot_cfg(&self) -> Result<Value, String> {
        let mut st = lock(&self.inner.state);
        st.snapshot_cfg()
    }

    pub fn data_now(&self, now: f64, layout: &Value) -> Value {
        let mut st = lock(&self.inner.state);
        st.data_now(now, layout)
    }

    pub fn open_screen(&self, cfg: &Value, now: f64) -> bool {
        let mut st = lock(&self.inner.state);
        st.open_screen(cfg, now)
    }

    pub fn lose(&self, e: &ScreenError, now: f64) {
        let mut st = lock(&self.inner.state);
        st.lose(e, now);
    }

    pub fn setup_screen(
        &self,
        cfg: &Value,
        layout: &Value,
        now: f64,
    ) -> Result<bool, ScreenError> {
        let mut st = lock(&self.inner.state);
        st.setup_screen(cfg, layout, now, &|| false)
    }

    pub fn next_chunk(&self) -> (Vec<u8>, bool) {
        let mut st = lock(&self.inner.state);
        st.next_chunk()
    }

    pub fn send_overlay(
        &self,
        layout: &Value,
        cfg: &Value,
        data: &Value,
        now: f64,
        force_render: bool,
    ) -> Result<(), ScreenError> {
        let mut st = lock(&self.inner.state);
        st.send_overlay(layout, cfg, data, now, force_render)
    }

    pub fn stream_tick(
        &self,
        layout: &Value,
        cfg: &Value,
        now: f64,
        stop: &dyn StopSignal,
    ) -> Result<(), ScreenError> {
        let mut st = lock(&self.inner.state);
        st.stream_tick(layout, cfg, now, stop)
    }

    pub fn frames_tick(
        &self,
        layout: &Value,
        cfg: &Value,
        now: f64,
    ) -> Result<(), ScreenError> {
        let mut st = lock(&self.inner.state);
        st.frames_tick(layout, cfg, now)
    }

    pub fn close_screen(&self) {
        let mut st = lock(&self.inner.state);
        st.close_screen();
    }

    /// Mot vong `_run` (khong dong man khi het vong).
    pub fn step(&self, stop: &dyn StopSignal) {
        if stop.is_set() {
            return;
        }
        let mut st = lock(&self.inner.state);
        st.iteration(stop);
        st.publish();
    }

    /// Chay den khi `stop.is_set()`, roi dong man (nhu cuoi `_run`).
    pub fn run(&self, stop: &dyn StopSignal) {
        while !stop.is_set() {
            self.step(stop);
        }
        self.close_screen();
    }

    /// Bat dau luong nen (`_run` trong thread rieng); neu da chay thi `restart`.
    pub fn start(&self) {
        let mut ctl = lock(&self.inner.ctl);
        if let Some(h) = &ctl.thread {
            if !h.is_finished() {
                drop(ctl);
                self.restart();
                return;
            }
        }
        ctl.thread = None;
        ctl.stop = None;
        self.inner.wake.clear();
        let flag = Arc::new(AtomicBool::new(false));
        ctl.stop = Some(flag.clone());
        let inner = Arc::clone(&self.inner);
        let spawned = thread::Builder::new()
            .name("TurzxRunner".to_string())
            .spawn(move || {
                let stop = ThreadStop {
                    inner: Arc::clone(&inner),
                    flag,
                };
                inner.run_thread(&stop);
            });
        match spawned {
            Ok(h) => ctl.thread = Some(h),
            Err(_) => {
                ctl.thread = None;
                ctl.stop = None;
            }
        }
    }

    /// Danh dau cau hinh/mau da doi -> danh thuc vong lap (nhu ban Python).
    pub fn restart(&self) {
        self.inner.wake.set();
    }

    /// Dung luong nen (cho toi da `stop_timeout` giay), roi dong man.
    pub fn stop(&self) {
        let mut ctl = lock(&self.inner.ctl);
        if let Some(s) = &ctl.stop {
            s.store(true, Ordering::SeqCst);
        }
        self.inner.wake.set();
        self.inner.cv.notify_all();
        let timeout = self.stop_timeout();
        let deadline = Instant::now() + Duration::from_secs_f64(timeout.max(0.0));
        loop {
            let finished = ctl.thread.as_ref().map(|h| h.is_finished()).unwrap_or(true);
            if finished {
                break;
            }
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let rem = deadline.saturating_duration_since(now);
            let (g, _) = self
                .inner
                .cv
                .wait_timeout(ctl, rem)
                .unwrap_or_else(|e| e.into_inner());
            ctl = g;
        }
        let finished = ctl.thread.as_ref().map(|h| h.is_finished()).unwrap_or(true);
        if finished {
            ctl.thread = None;
            ctl.stop = None;
        }
        drop(ctl);
        if let Ok(mut st) = self.inner.state.try_lock() {
            st.close_screen();
        }
    }
}

/// Tien ich cho test: mo `TurzxScreen` tu `Screen` that voi bus + dong ho cho truoc.
pub fn screen_box(
    bus: Box<dyn crate::io::BulkBus>,
    clock: Arc<dyn Clock>,
    tz_offset_secs: i64,
) -> Box<dyn TurzxScreen> {
    Box::new(Screen::new(bus, clock, tz_offset_secs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_chunk_loops_va_mac_dinh() {
        let clock = Arc::new(crate::clock::FakeClock::at(0.0));
        let host = RunnerHost {
            cfg_applied: Box::new(|| empty_obj()),
            cfg_draft: Box::new(|| empty_obj()),
            cfg_version: None,
            feed: Box::new(|_| Ok((empty_obj(), empty_obj()))),
            screen_factory: Box::new(|| Err(ScreenError::DeviceNotFound("x".to_string()))),
            log: Box::new(|_| {}),
        };
        let renderer = Renderer::new(".", ".");
        let runner = TurzxRunner::new(host, renderer, clock);
        {
            let mut st = lock(&runner.inner.state);
            assert_eq!(st.next_chunk(), (Vec::new(), true));
            st.video_bytes = vec![1, 2, 3, 4, 5, 6, 7];
            st.chunk_size = 3;
            assert_eq!(st.next_chunk(), (vec![1, 2, 3], false));
            assert_eq!(st.next_chunk(), (vec![4, 5, 6], false));
            assert_eq!(st.next_chunk(), (vec![7], true));
            assert_eq!(st.next_chunk(), (vec![1, 2, 3], false));
            st.chunk_size = 0;
            st.offset = 0;
            let (c, last) = st.next_chunk();
            assert_eq!(c.len(), std::cmp::min(7, turzx_proto::DEFAULT_CHUNK_SIZE));
            assert!(last);
            st.chunk_size = -5;
            let (c, last) = st.next_chunk();
            assert_eq!(c, vec![1]);
            assert!(!last);
        }
    }
}
