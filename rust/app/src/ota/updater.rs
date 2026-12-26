//! May trang thai OTA (`Updater` trong `ota.py`) + luong nen.
//! Moi thu ra ngoai (dong ho, HTTP, chay bo cai, thong bao, luu cau hinh,
//! thoat app) deu nhan tu `UpdaterOptions`; test dung ban gia.

use super::http::{CancelToken, HttpClient};
use super::{
    download, fetch_latest_cancel, fill_cfg, hash_open_file, install_command, installer_log_path,
    norm_ver, open_installer_hold, path_basename, py_int_or_zero, summarize_release, updates_dir,
    ReleaseSummary,
};
use super::launcher::launch_installer;
use super::OtaError;
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    match m.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

pub type SaveCfgFn = dyn Fn(&Value) -> Result<(), String> + Send + Sync;
pub type LogFn = dyn Fn(&str) + Send + Sync;
pub type NotifyFn = dyn Fn(&str) -> Result<(), String> + Send + Sync;
pub type QuitFn = dyn Fn() -> Result<(), String> + Send + Sync;
pub type LauncherFn = dyn Fn(&[String]) -> Result<(), OtaError> + Send + Sync;
pub type DirFn = dyn Fn() -> std::io::Result<PathBuf> + Send + Sync;
pub type ClockFn = dyn Fn() -> f64 + Send + Sync;

/// Callback/tham so ngoai cho `Updater`. Moi truong Option = mac dinh Python.
pub struct UpdaterOptions {
    /// Luu cau hinh (cac lan goi duoc tuan tu hoa; khong goi lai lenh luu OTA).
    pub save_cfg: Option<Arc<SaveCfgFn>>,
    /// Ghi nhat ky.
    pub log: Option<Arc<LogFn>>,
    /// Thong bao khay; Err -> ghi log loi thong bao khay.
    pub notify: Option<Arc<NotifyFn>>,
    /// Thoat app sau khi chay bo cai; Err -> ghi log loi thoat.
    pub quit_cb: Option<Arc<QuitFn>>,
    /// Chay bo cai (mac dinh `launch_installer`).
    pub launcher: Option<Arc<LauncherFn>>,
    /// HTTP client (mac dinh WinHTTP Windows / khong co mang tren nen tang khac).
    pub http: Option<Arc<dyn HttpClient>>,
    /// Thu muc tai bo cai (mac dinh `updates_dir`).
    pub dir_fn: Option<Arc<DirFn>>,
    /// Dong ho (giay, mac dinh `time.time()`).
    pub clock: Option<Arc<ClockFn>>,
    /// Giay truoc khi goi quit_cb sau khi chay bo cai (mac dinh 1.5).
    pub quit_delay: f64,
    /// Cho truoc lan tu kiem tra dau (mac dinh 90 giay; test co the giam).
    pub auto_delay: Duration,
    /// Chu ky tu kiem tra (mac dinh 12 gio; test co the giam).
    pub check_interval: Duration,
}

impl Default for UpdaterOptions {
    fn default() -> Self {
        Self {
            save_cfg: None,
            log: None,
            notify: None,
            quit_cb: None,
            launcher: None,
            http: None,
            dir_fn: None,
            clock: None,
            quit_delay: 1.5,
            auto_delay: Duration::from_secs(90),
            check_interval: Duration::from_secs(12 * 3600),
        }
    }
}

/// Trang thai ma `UpdateState` tra ve (giong dict `info()` cua Python).
#[derive(Clone, Debug, PartialEq)]
pub struct UpdateState {
    pub ok: bool,
    pub state: String,
    pub current: String,
    pub latest: String,
    pub tag: String,
    pub name: String,
    pub notes: String,
    pub published_at: String,
    pub url: String,
    pub size: i64,
    pub progress: f64,
    pub error: String,
    pub checked_at: i64,
    pub auto_check: bool,
    pub skip_version: String,
}

impl UpdateState {
    fn blank(current: &str) -> Self {
        Self {
            ok: true,
            state: "idle".to_string(),
            current: current.to_string(),
            latest: String::new(),
            tag: String::new(),
            name: String::new(),
            notes: String::new(),
            published_at: String::new(),
            url: String::new(),
            size: 0,
            progress: 0.0,
            error: String::new(),
            checked_at: 0,
            auto_check: true,
            skip_version: String::new(),
        }
    }

    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("ok".to_string(), Value::Bool(self.ok));
        m.insert("state".to_string(), Value::String(self.state.clone()));
        m.insert("current".to_string(), Value::String(self.current.clone()));
        m.insert("latest".to_string(), Value::String(self.latest.clone()));
        m.insert("tag".to_string(), Value::String(self.tag.clone()));
        m.insert("name".to_string(), Value::String(self.name.clone()));
        m.insert("notes".to_string(), Value::String(self.notes.clone()));
        m.insert(
            "published_at".to_string(),
            Value::String(self.published_at.clone()),
        );
        m.insert("url".to_string(), Value::String(self.url.clone()));
        m.insert("size".to_string(), json!(self.size));
        m.insert("progress".to_string(), json!(self.progress));
        m.insert("error".to_string(), Value::String(self.error.clone()));
        m.insert("checked_at".to_string(), json!(self.checked_at));
        m.insert("auto_check".to_string(), Value::Bool(self.auto_check));
        m.insert(
            "skip_version".to_string(),
            Value::String(self.skip_version.clone()),
        );
        Value::Object(m)
    }

    pub fn telemetry(&self) -> Value {
        let mut m = Map::new();
        m.insert("state".to_string(), Value::String(self.state.clone()));
        m.insert("latest".to_string(), Value::String(self.latest.clone()));
        m.insert("progress".to_string(), json!(self.progress));
        Value::Object(m)
    }
}

struct Callbacks {
    save_cfg: Option<Arc<SaveCfgFn>>,
    log: Arc<LogFn>,
    notify: Option<Arc<NotifyFn>>,
    quit_cb: Option<Arc<QuitFn>>,
    launcher: Arc<LauncherFn>,
    http: Arc<dyn HttpClient>,
    dir_fn: Arc<DirFn>,
    clock: Arc<ClockFn>,
    quit_delay: Duration,
    auto_delay: Duration,
    check_interval: Duration,
}

fn default_clock() -> f64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs_f64(),
        Err(_) => 0.0,
    }
}

fn secs_duration(secs: f64) -> Duration {
    if !secs.is_finite() || secs <= 0.0 {
        Duration::ZERO
    } else {
        match Duration::try_from_secs_f64(secs) {
            Ok(d) => d,
            Err(_) => Duration::MAX,
        }
    }
}

fn round4(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    let s = format!("{:.4}", v);
    match s.parse::<f64>() {
        Ok(x) => x,
        Err(_) => 0.0,
    }
}

fn clock_int(clock: &Arc<ClockFn>) -> i64 {
    let t = clock();
    if t.is_finite() {
        t.trunc() as i64
    } else {
        0
    }
}

/// Co dong (giong `threading.Event`) de dung luong nen trong 1 giay.
struct StopSignal {
    stopped: Mutex<bool>,
    cv: Condvar,
}

impl StopSignal {
    fn new() -> Self {
        Self {
            stopped: Mutex::new(false),
            cv: Condvar::new(),
        }
    }

    fn stop(&self) {
        let mut g = lock(&self.stopped);
        *g = true;
        self.cv.notify_all();
    }

    fn is_stopped(&self) -> bool {
        *lock(&self.stopped)
    }

    /// Giong `Event.wait`: true neu da dung truoc/trong khi cho.
    fn wait(&self, dur: Duration) -> bool {
        let mut g = lock(&self.stopped);
        if *g {
            return true;
        }
        if dur.is_zero() {
            return false;
        }
        let now = Instant::now();
        let deadline = match now.checked_add(dur) {
            Some(d) => d,
            None => match now.checked_add(Duration::from_secs(10 * 365 * 24 * 3600)) {
                Some(d) => d,
                None => now,
            },
        };
        loop {
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let wait_for = deadline - now;
            let (ng, _res) = match self.cv.wait_timeout(g, wait_for) {
                Ok(v) => v,
                Err(p) => p.into_inner(),
            };
            g = ng;
            if *g {
                return true;
            }
        }
    }
}

struct Jobs {
    queue: Mutex<VecDeque<Job>>,
    cv: Condvar,
}

enum Job {
    Check,
    Download {
        url: String,
        dest: PathBuf,
        sha256: String,
        size: i64,
        tag: String,
        cancel: CancelToken,
    },
}

impl Jobs {
    fn push(&self, job: Job) {
        let mut g = lock(&self.queue);
        g.push_back(job);
        self.cv.notify_one();
    }

    fn notify_all(&self) {
        self.cv.notify_all();
    }
}

struct Shared {
    state: UpdateState,
    asset_url: String,
    sha256: String,
    asset_name: String,
    file: PathBuf,
    cancel: Option<CancelToken>,
}

struct Inner {
    current: String,
    cfg: Mutex<Value>,
    save: Mutex<()>,
    shared: Mutex<Shared>,
    cb: Callbacks,
    stop: StopSignal,
    jobs: Jobs,
    processing: AtomicBool,
    check_cancel: Mutex<Option<CancelToken>>,
    launch: Mutex<()>,
}

struct DownloadMeta {
    url: String,
    sha256: String,
    name: String,
    tag: String,
    size: i64,
}

fn download_meta(sh: &Shared) -> Result<DownloadMeta, String> {
    if sh.asset_url.is_empty() || sh.sha256.is_empty() || sh.state.size <= 0 {
        return Err("Thiếu thông tin bộ cài cập nhật.".to_string());
    }
    let name = if sh.asset_name.is_empty() {
        format!("{}{}.exe", super::ASSET_PREFIX, sh.state.latest)
    } else {
        sh.asset_name.clone()
    };
    let tag = if sh.state.tag.is_empty() {
        sh.state.latest.clone()
    } else {
        sh.state.tag.clone()
    };
    Ok(DownloadMeta {
        url: sh.asset_url.clone(),
        sha256: sh.sha256.clone(),
        name,
        tag,
        size: sh.state.size,
    })
}

impl Inner {
    fn log(&self, msg: &str) {
        (self.cb.log)(msg);
    }

    fn safe_save(&self) {
        let save = match &self.cb.save_cfg {
            Some(s) => Arc::clone(s),
            None => return,
        };
        let result = {
            // Khoa save OTA truoc khi doc cfg, nha cfg truoc khi callback lay
            // Controller.config_save -> Controller.inner. Khong goi nguoc lenh
            // luu OTA khi dang giu khoa cua Controller.
            let _save = lock(&self.save);
            let cfg = lock(&self.cfg).clone();
            save(&cfg)
        };
        if let Err(e) = result {
            self.log(&format!("Lưu cấu hình cập nhật lỗi: {}", e));
        }
    }

    fn cfg_update(&self) -> Value {
        let mut g = lock(&self.cfg);
        fill_cfg(&mut g)
    }

    fn update_cfg<F: FnOnce(&mut Map<String, Value>)>(&self, f: F) {
        let mut g = lock(&self.cfg);
        let _ = fill_cfg(&mut g);
        if !g.is_object() {
            *g = json!({});
            let _ = fill_cfg(&mut g);
        }
        if let Some(u) = g.get_mut("update").and_then(Value::as_object_mut) {
            f(u);
        }
    }

    fn state_value(&self) -> Value {
        lock(&self.shared).state.to_value()
    }

    fn set_progress(&self, done: u64, total: u64) {
        let p = if total > 0 {
            done as f64 / total as f64
        } else {
            0.0
        };
        let p = round4(p.clamp(0.0, 1.0));
        let mut sh = lock(&self.shared);
        if sh.state.state == "downloading" {
            sh.state.progress = p;
        }
    }

    // -- check --
    fn check_start(&self, force: bool) -> Value {
        {
            let sh = lock(&self.shared);
            if is_busy(&sh.state.state) {
                return sh.state.to_value();
            }
        }
        if self.stop.is_stopped() {
            return self.state_value();
        }
        if !force {
            let u = self.cfg_update();
            let last = py_int_or_zero(u.get("last_check"));
            if last > 0 {
                let now = (self.cb.clock)();
                if now - (last as f64) < super::CHECK_INTERVAL {
                    return self.state_value();
                }
            }
        }
        let out = {
            let mut sh = lock(&self.shared);
            if is_busy(&sh.state.state) {
                return sh.state.to_value();
            }
            sh.state.state = "checking".to_string();
            sh.state.error.clear();
            sh.state.progress = 0.0;
            sh.state.to_value()
        };
        self.jobs.push(Job::Check);
        out
    }

    fn notify_once(&self) {
        let u = self.cfg_update();
        let auto = u.get("auto_check").and_then(Value::as_bool).unwrap_or(true);
        let skip_cfg = u
            .get("skip_version")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let (latest_raw, tag_raw) = {
            let mut sh = lock(&self.shared);
            sh.state.auto_check = auto;
            sh.state.skip_version = skip_cfg;
            (sh.state.latest.clone(), sh.state.tag.clone())
        };
        let latest = norm_ver(&latest_raw);
        let tag = norm_ver(&tag_raw);
        let skip = norm_ver(u.get("skip_version").and_then(Value::as_str).unwrap_or(""));
        let notified = norm_ver(
            u.get("notified_version")
                .and_then(Value::as_str)
                .unwrap_or(""),
        );
        if !skip.is_empty() && (skip == latest || skip == tag) {
            return;
        }
        if !notified.is_empty() && (notified == latest || notified == tag) {
            return;
        }
        let notify = match &self.cb.notify {
            Some(n) => Arc::clone(n),
            None => return,
        };
        let msg = format!("Astryx {} đã có. Mở Cài đặt để cập nhật.", latest);
        if let Err(e) = notify(&msg) {
            self.log(&format!("Thông báo khay cập nhật lỗi: {}", e));
            return;
        }
        let val = if latest.is_empty() { tag } else { latest };
        self.update_cfg(|u| {
            u.insert("notified_version".to_string(), Value::String(val));
        });
        self.safe_save();
    }

    // -- download --
    fn download_start(&self) -> Value {
        {
            let sh = lock(&self.shared);
            if sh.state.state != "available" {
                return sh.state.to_value();
            }
            let bad = download_meta(&sh).err();
            if let Some(msg) = bad {
                drop(sh);
                let mut sh = lock(&self.shared);
                if sh.state.state == "available" {
                    sh.state.state = "error".to_string();
                    sh.state.error = msg;
                }
                return sh.state.to_value();
            }
        }
        let folder = match (self.cb.dir_fn)() {
            Ok(f) => f,
            Err(e) => {
                let msg = format!("Không tạo được thư mục tải cập nhật: {}", e);
                let mut sh = lock(&self.shared);
                if sh.state.state == "available" {
                    sh.state.state = "error".to_string();
                    sh.state.error = msg;
                }
                return sh.state.to_value();
            }
        };
        let token = CancelToken::new();
        let (out, job, log_name, log_size) = {
            let mut sh = lock(&self.shared);
            if sh.state.state != "available" {
                return sh.state.to_value();
            }
            let meta = match download_meta(&sh) {
                Ok(m) => m,
                Err(msg) => {
                    sh.state.state = "error".to_string();
                    sh.state.error = msg;
                    return sh.state.to_value();
                }
            };
            let dest = folder.join(path_basename(&meta.name));
            sh.file = dest.clone();
            sh.cancel = Some(token.clone());
            sh.state.state = "downloading".to_string();
            sh.state.progress = 0.0;
            sh.state.error.clear();
            let out = sh.state.to_value();
            let job = Job::Download {
                url: meta.url.clone(),
                dest,
                sha256: meta.sha256.clone(),
                size: meta.size,
                tag: meta.tag.clone(),
                cancel: token.clone(),
            };
            (out, job, meta.name, meta.size)
        };
        self.jobs.push(job);
        self.log(&format!(
            "Bắt đầu tải bộ cài cập nhật {} ({} byte)...",
            log_name, log_size
        ));
        out
    }

    fn cancel_download(&self) -> Value {
        let (out, tok) = {
            let sh = lock(&self.shared);
            let out = sh.state.to_value();
            let tok = if sh.state.state == "downloading" {
                sh.cancel.clone()
            } else {
                None
            };
            (out, tok)
        };
        if let Some(t) = tok {
            t.cancel();
        }
        out
    }

    fn stop_cancel_all(&self) {
        let down = {
            let mut sh = lock(&self.shared);
            sh.cancel.take()
        };
        let chk = {
            let mut g = lock(&self.check_cancel);
            g.take()
        };
        if let Some(t) = down {
            t.cancel();
        }
        if let Some(t) = chk {
            t.cancel();
        }
    }

    fn is_idle(&self) -> bool {
        if self.processing.load(Ordering::SeqCst) {
            return false;
        }
        let empty = match self.jobs.queue.lock() {
            Ok(g) => g.is_empty(),
            Err(p) => p.into_inner().is_empty(),
        };
        empty
    }
}

fn is_busy(s: &str) -> bool {
    matches!(s, "checking" | "downloading" | "installing")
}

struct Threads {
    worker: Option<JoinHandle<()>>,
    auto: Option<JoinHandle<()>>,
    quits: Vec<JoinHandle<()>>,
}

/// May trang thai cap nhat OTA; moi thao tac tra ve ban sao `UpdateState` (JSON).
pub struct Updater {
    inner: Arc<Inner>,
    threads: Mutex<Threads>,
}

impl Updater {
    pub fn new(current: &str, cfg: Value, opts: UpdaterOptions) -> Self {
        let mut cfg = cfg;
        if !cfg.is_object() {
            cfg = json!({});
        }
        let u = fill_cfg(&mut cfg);
        let auto = u
            .get("auto_check")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let skip = u
            .get("skip_version")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut state = UpdateState::blank(current);
        state.auto_check = auto;
        state.skip_version = skip;
        let cb = Callbacks {
            save_cfg: opts.save_cfg,
            log: match opts.log {
                Some(l) => l,
                None => Arc::new(|_: &str| {}),
            },
            notify: opts.notify,
            quit_cb: opts.quit_cb,
            launcher: match opts.launcher {
                Some(l) => l,
                None => Arc::new(|cmd: &[String]| launch_installer(cmd)),
            },
            http: match opts.http {
                Some(h) => h,
                None => super::default_http_client(),
            },
            dir_fn: match opts.dir_fn {
                Some(d) => d,
                None => Arc::new(|| updates_dir()),
            },
            clock: match opts.clock {
                Some(c) => c,
                None => Arc::new(default_clock),
            },
            quit_delay: secs_duration(opts.quit_delay),
            auto_delay: opts.auto_delay,
            check_interval: opts.check_interval,
        };
        let inner = Arc::new(Inner {
            current: current.to_string(),
            cfg: Mutex::new(cfg),
            save: Mutex::new(()),
            shared: Mutex::new(Shared {
                state,
                asset_url: String::new(),
                sha256: String::new(),
                asset_name: String::new(),
                file: PathBuf::new(),
                cancel: None,
            }),
            cb,
            stop: StopSignal::new(),
            jobs: Jobs {
                queue: Mutex::new(VecDeque::new()),
                cv: Condvar::new(),
            },
            processing: AtomicBool::new(false),
            check_cancel: Mutex::new(None),
            launch: Mutex::new(()),
        });
        Self {
            inner,
            threads: Mutex::new(Threads {
                worker: None,
                auto: None,
                quits: Vec::new(),
            }),
        }
    }

    fn ensure_worker(&self) -> bool {
        let mut t = lock(&self.threads);
        if let Some(h) = &t.worker {
            if !h.is_finished() {
                return true;
            }
        }
        if self.inner.stop.is_stopped() {
            return false;
        }
        t.worker = None;
        match spawn_worker(&self.inner) {
            Ok(h) => {
                t.worker = Some(h);
                true
            }
            Err(_) => false,
        }
    }

    /// `info()`: dong bo auto_check/skip_version tu cfg roi tra ban sao state.
    pub fn info(&self) -> Value {
        let u = self.inner.cfg_update();
        let auto = u.get("auto_check").and_then(Value::as_bool).unwrap_or(true);
        let skip = u
            .get("skip_version")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut sh = lock(&self.inner.shared);
        sh.state.auto_check = auto;
        sh.state.skip_version = skip;
        sh.state.to_value()
    }

    pub fn telemetry(&self) -> Value {
        lock(&self.inner.shared).state.telemetry()
    }

    /// Trang thai hien tai (khong dong bo cfg).
    pub fn state(&self) -> UpdateState {
        lock(&self.inner.shared).state.clone()
    }

    /// Ban sao cfg hien tai (da chuan hoa `update`).
    pub fn cfg_snapshot(&self) -> Value {
        lock(&self.inner.cfg).clone()
    }

    /// Kiem tra cap nhat o luong nen; bat tin hieu trong 1 giay thi thoi.
    pub fn check(&self, force: bool) -> Value {
        if self.inner.stop.is_stopped() {
            return self.inner.state_value();
        }
        if !self.ensure_worker() {
            return self.inner.fail_worker("Không tạo được luồng kiểm tra cập nhật.");
        }
        self.inner.check_start(force)
    }

    /// Bat dau tai bo cai o luong nen (chi khi state == "available").
    pub fn download(&self) -> Value {
        if self.inner.stop.is_stopped() {
            return self.inner.state_value();
        }
        if !self.ensure_worker() {
            return self.inner.fail_worker("Không tạo được luồng tải cập nhật.");
        }
        self.inner.download_start()
    }

    /// Huy tai dang chay (khong doi state ngay).
    pub fn cancel(&self) -> Value {
        self.inner.cancel_download()
    }

    /// Kiem lai SHA-256 roi chay bo cai (chi khi state == "ready").
    pub fn install(&self) -> Value {
        const APP_STOPPING: &str = "Ứng dụng đang thoát, không thể chạy bộ cài.";
        if self.inner.stop.is_stopped() {
            // Khong doi trang thai cua lan cai khac co the dang chay.
            let mut out = self.state();
            out.error = APP_STOPPING.to_string();
            return out.to_value();
        }
        let (path, sha, size) = {
            let mut sh = lock(&self.inner.shared);
            if sh.state.state != "ready" {
                return sh.state.to_value();
            }
            let p = sh.file.clone();
            let sha = sh.sha256.clone();
            let size = sh.state.size;
            sh.state.state = "installing".to_string();
            sh.state.error.clear();
            (p, sha, size)
        };
        if path.as_os_str().is_empty() || !path.is_file() {
            {
                let mut sh = lock(&self.inner.shared);
                sh.state.state = "error".to_string();
                sh.state.error = "Bộ cài không còn trên đĩa, hãy tải lại.".to_string();
                sh.state.progress = 0.0;
            }
            self.inner
                .log("Bộ cài cập nhật không còn trên đĩa, hãy tải lại.");
            return self.info();
        }
        let mut file = match open_installer_hold(&path) {
            Ok(f) => f,
            Err(e) => {
                {
                    let mut sh = lock(&self.inner.shared);
                    sh.state.state = "error".to_string();
                    sh.state.error = format!("Không đọc được bộ cài: {}", e);
                    sh.state.progress = 0.0;
                }
                self.inner
                    .log(&format!("Không đọc được bộ cài cập nhật: {}", e));
                return self.info();
            }
        };
        let hashed = hash_open_file(&mut file, || self.inner.stop.is_stopped());
        if self.inner.stop.is_stopped() {
            return self.refuse_install(APP_STOPPING);
        }
        let (got, n) = match hashed {
            Ok(v) => v,
            Err(e) => {
                drop(file);
                {
                    let mut sh = lock(&self.inner.shared);
                    sh.state.state = "error".to_string();
                    sh.state.error = format!("Không đọc được bộ cài: {}", e.message);
                    sh.state.progress = 0.0;
                }
                self.inner
                    .log(&format!("Không đọc được bộ cài cập nhật: {}", e.message));
                return self.info();
            }
        };
        if got != sha || (size > 0 && n != size as u64) {
            // Nha handle truoc khi xoa (Windows: handle khong cho xoa).
            drop(file);
            // Theo yeu cau task: tu choi VA xoa file da bi doi (khac ban Python).
            let _ = fs::remove_file(&path);
            {
                let mut sh = lock(&self.inner.shared);
                sh.state.state = "error".to_string();
                sh.state.error =
                    "Bộ cài không khớp SHA-256, không chạy để an toàn.".to_string();
                sh.state.progress = 0.0;
            }
            self.inner.log(
                "Bộ cài cập nhật không khớp SHA-256, không chạy để an toàn.",
            );
            return self.info();
        }
        let log_path = installer_log_path(&path);
        let cmd = install_command(
            &path.to_string_lossy(),
            &log_path.to_string_lossy(),
        );
        let launched = {
            // stop dat co truoc khi doi khoa nay. Chi giu khoa qua CreateProcess,
            // nen stop khong doi bam tep va khong the tra ve truoc mot lan goi
            // launcher da qua lan kiem tra co cuoi cung.
            let _launch = lock(&self.inner.launch);
            if self.inner.stop.is_stopped() {
                return self.refuse_install(APP_STOPPING);
            }
            (self.inner.cb.launcher)(&cmd)
        };
        // Giu handle toi khi launcher da tra ve (ca khi loi), roi moi nha.
        drop(file);
        if let Err(e) = launched {
            let msg = format!("Không chạy được bộ cài: {}", e.message);
            {
                let mut sh = lock(&self.inner.shared);
                sh.state.state = "error".to_string();
                sh.state.error = msg.clone();
                sh.state.progress = 0.0;
            }
            self.inner.log(&msg);
            return self.info();
        }
        self.inner.log(&format!(
            "Đang chạy bộ cài cập nhật {}...",
            path_basename(&path.to_string_lossy())
        ));
        self.spawn_quit_thread();
        self.info()
    }

    /// Task 58: chan cai o ban thu (dat state error, KHONG goi launcher).
    /// Khac Python (ban Python khong co che do thu) va khong dung state cu.
    pub fn refuse_install(&self, message: &str) -> Value {
        let mut sh = lock(&self.inner.shared);
        sh.state.state = "error".to_string();
        sh.state.error = message.to_string();
        sh.state.progress = 0.0;
        sh.state.to_value()
    }

    fn spawn_quit_thread(&self) {
        let inner = Arc::clone(&self.inner);
        let res = thread::Builder::new()
            .name("OtaQuit".to_string())
            .spawn(move || {
                if inner.stop.wait(inner.cb.quit_delay) {
                    return;
                }
                let cb = match &inner.cb.quit_cb {
                    Some(c) => Arc::clone(c),
                    None => return,
                };
                if let Err(e) = cb() {
                    inner.log(&format!("Thoát để cài cập nhật lỗi: {}", e));
                }
            });
        match res {
            Ok(h) => {
                lock(&self.threads).quits.push(h);
            }
            Err(e) => {
                self.inner
                    .log(&format!("Thoát để cài cập nhật lỗi: {}", e));
            }
        }
    }

    pub fn set_auto(&self, on: bool) -> Value {
        self.inner.update_cfg(|u| {
            u.insert("auto_check".to_string(), Value::Bool(on));
        });
        let out = {
            let mut sh = lock(&self.inner.shared);
            sh.state.auto_check = on;
            sh.state.to_value()
        };
        self.inner.safe_save();
        out
    }

    pub fn skip(&self, version: &str) -> Value {
        let v = norm_ver(version);
        self.inner.update_cfg(|u| {
            u.insert("skip_version".to_string(), Value::String(v.clone()));
        });
        let out = {
            let mut sh = lock(&self.inner.shared);
            sh.state.skip_version = v;
            sh.state.to_value()
        };
        self.inner.safe_save();
        out
    }

    /// Client HTTP dang dung (de test/task khac truy cap neu can).
    pub fn http(&self) -> Arc<dyn HttpClient> {
        Arc::clone(&self.inner.cb.http)
    }

    /// Khoi dong lich tu kiem tra: sau `auto_delay` (90s) kiem tra, roi moi
    /// `check_interval` (12h); chi khi `cfg.update.auto_check` bat.
    pub fn start_auto(&self) {
        if self.inner.stop.is_stopped() {
            return;
        }
        if !self.ensure_worker() {
            self.inner
                .log("Tự kiểm tra cập nhật lỗi: không tạo được luồng nền.");
            return;
        }
        let mut t = lock(&self.threads);
        if let Some(h) = &t.auto {
            if !h.is_finished() {
                return;
            }
        }
        let inner = Arc::clone(&self.inner);
        let res = thread::Builder::new()
            .name("OtaAuto".to_string())
            .spawn(move || auto_loop(inner));
        match res {
            Ok(h) => t.auto = Some(h),
            Err(e) => {
                drop(t);
                self.inner
                    .log(&format!("Tự kiểm tra cập nhật lỗi: {}", e));
            }
        }
    }

    /// true khi worker khong con viec (dung cho test/cho dong bo).
    pub fn is_idle(&self) -> bool {
        self.inner.is_idle()
    }

    /// Bao bat dau thoat truoc khi Controller tra thiet bi ve BIOS.
    pub(crate) fn begin_stop(&self) {
        self.inner.stop.stop();
    }

    /// Dung hen gio/luong nen; cho toi da 1 giay voi cac luong nen.
    pub fn stop(&self) {
        self.begin_stop();
        self.inner.stop_cancel_all();
        self.inner.jobs.notify_all();
        let handles = {
            let mut t = lock(&self.threads);
            let mut v = Vec::new();
            if let Some(h) = t.worker.take() {
                v.push(h);
            }
            if let Some(h) = t.auto.take() {
                v.push(h);
            }
            v.extend(t.quits.drain(..));
            v
        };
        join_handles(handles, Duration::from_secs(1));
        drop(lock(&self.inner.launch));
    }
}

impl Inner {
    fn fail_worker(&self, msg: &str) -> Value {
        let out = {
            let mut sh = lock(&self.shared);
            if is_busy(&sh.state.state) {
                return sh.state.to_value();
            }
            sh.state.state = "error".to_string();
            sh.state.error = msg.to_string();
            sh.state.progress = 0.0;
            sh.state.to_value()
        };
        out
    }
}

impl Drop for Updater {
    fn drop(&mut self) {
        self.stop();
    }
}

fn join_handles(handles: Vec<JoinHandle<()>>, limit: Duration) {
    let start = Instant::now();
    let deadline = match start.checked_add(limit) {
        Some(d) => d,
        None => start,
    };
    for h in handles {
        loop {
            if h.is_finished() {
                let _ = h.join();
                break;
            }
            if Instant::now() >= deadline {
                drop(h);
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
    }
}

fn spawn_worker(inner: &Arc<Inner>) -> std::io::Result<JoinHandle<()>> {
    let inner = Arc::clone(inner);
    thread::Builder::new()
        .name("OtaWorker".to_string())
        .spawn(move || worker_loop(inner))
}

fn worker_loop(inner: Arc<Inner>) {
    loop {
        let job = {
            let mut q = lock(&inner.jobs.queue);
            loop {
                if let Some(j) = q.pop_front() {
                    inner.processing.store(true, Ordering::SeqCst);
                    break Some(j);
                }
                if inner.stop.is_stopped() {
                    break None;
                }
                q = match inner.jobs.cv.wait(q) {
                    Ok(g) => g,
                    Err(p) => p.into_inner(),
                };
            }
        };
        let job = match job {
            Some(j) => j,
            None => break,
        };
        match job {
            Job::Check => run_check(&inner),
            Job::Download {
                url,
                dest,
                sha256,
                size,
                tag,
                cancel,
            } => run_download(&inner, url, dest, sha256, size, tag, cancel),
        }
        inner.processing.store(false, Ordering::SeqCst);
    }
}

fn fail_check(inner: &Arc<Inner>, msg: String, now: i64) {
    {
        let mut sh = lock(&inner.shared);
        sh.state.state = "error".to_string();
        sh.state.error = msg.clone();
        sh.state.progress = 0.0;
        sh.state.checked_at = now;
    }
    inner.safe_save();
    inner.log(&format!("Kiểm tra cập nhật lỗi: {}", msg));
}

fn run_check(inner: &Arc<Inner>) {
    let cancel = CancelToken::new();
    {
        let mut g = lock(&inner.check_cancel);
        *g = Some(cancel.clone());
    }
    let result = if inner.stop.is_stopped() {
        Err(OtaError::cancelled("Đã huỷ."))
    } else {
        fetch_latest_cancel(
            &*inner.cb.http,
            Duration::from_secs(15),
            Some(cancel.clone()),
        )
    };
    lock(&inner.check_cancel).take();
    let cancelled = matches!(&result, Err(e) if e.cancelled);
    let (summary, err): (Option<ReleaseSummary>, String) = match result {
        Ok(release) => (
            Some(summarize_release(&release, &inner.current)),
            String::new(),
        ),
        Err(e) => (None, e.message),
    };
    let now = clock_int(&inner.cb.clock);
    {
        // Dong bo moc hoan tat voi stop. Nha khoa truoc khi luu cau hinh.
        let stopped = lock(&inner.stop.stopped);
        if *stopped || cancelled || cancel.is_cancelled() {
            lock(&inner.shared).state.state = "idle".to_string();
            return;
        }
        inner.update_cfg(|u| {
            u.insert("last_check".to_string(), json!(now));
        });
    }
    let s = match summary {
        Some(s) if s.error.is_empty() => s,
        Some(s) => {
            let msg = if !err.is_empty() {
                err
            } else if !s.error.is_empty() {
                s.error
            } else {
                "Kiểm tra cập nhật lỗi.".to_string()
            };
            fail_check(inner, msg, now);
            return;
        }
        None => {
            let msg = if !err.is_empty() {
                err
            } else {
                "Kiểm tra cập nhật lỗi.".to_string()
            };
            fail_check(inner, msg, now);
            return;
        }
    };
    let newer = s.newer;
    let asset_name = if newer {
        super::basename_url_path(&s.asset_url)
    } else {
        String::new()
    };
    {
        let mut sh = lock(&inner.shared);
        sh.state.state = if newer { "available" } else { "none" }.to_string();
        sh.state.latest = s.latest.clone();
        sh.state.tag = s.tag.clone();
        sh.state.name = s.name.clone();
        sh.state.notes = s.notes.clone();
        sh.state.url = s.url.clone();
        sh.state.published_at = s.published_at.clone();
        sh.state.size = s.size;
        sh.state.error.clear();
        sh.state.progress = 0.0;
        sh.state.checked_at = now;
        if newer {
            sh.asset_url = s.asset_url.clone();
            sh.sha256 = s.sha256.clone();
            sh.asset_name = asset_name;
        } else {
            sh.asset_url.clear();
            sh.sha256.clear();
            sh.asset_name.clear();
        }
    }
    inner.safe_save();
    if newer {
        inner.log(&format!(
            "Có bản cập nhật {} (v{}); đang dùng v{}.",
            s.tag, s.latest, inner.current
        ));
        inner.notify_once();
    } else {
        inner.log(&format!(
            "Kiểm tra cập nhật: đang dùng bản mới nhất (v{}).",
            inner.current
        ));
    }
}

fn run_download(
    inner: &Arc<Inner>,
    url: String,
    dest: PathBuf,
    sha: String,
    size: i64,
    tag: String,
    cancel: CancelToken,
) {
    let mut progress = |done: u64, total: u64| {
        inner.set_progress(done, total);
    };
    let res = download(
        &*inner.cb.http,
        &url,
        &dest,
        &sha,
        size,
        Some(&mut progress),
        Some(&cancel),
    );
    match res {
        Ok(_) => {
            {
                let mut sh = lock(&inner.shared);
                sh.state.state = "ready".to_string();
                sh.state.progress = 1.0;
                sh.state.error.clear();
            }
            inner.log(&format!(
                "Đã tải xong bộ cài {}: {} (SHA-256 {}).",
                tag,
                path_basename(&dest.to_string_lossy()),
                sha
            ));
        }
        Err(e) if e.cancelled => {
            {
                let mut sh = lock(&inner.shared);
                sh.state.state = "available".to_string();
                sh.state.progress = 0.0;
                sh.state.error.clear();
            }
            inner.log("Đã huỷ tải bộ cài cập nhật.");
        }
        Err(e) => {
            let msg = if e.transport {
                format!("Không kết nối được GitHub: {}", e.message)
            } else {
                e.message
            };
            {
                let mut sh = lock(&inner.shared);
                sh.state.state = "error".to_string();
                sh.state.progress = 0.0;
                sh.state.error = msg.clone();
            }
            inner.log(&format!("Tải bộ cài lỗi: {}", msg));
        }
    }
}

fn auto_loop(inner: Arc<Inner>) {
    if inner.stop.wait(inner.cb.auto_delay) {
        return;
    }
    loop {
        if inner.stop.is_stopped() {
            return;
        }
        let auto = inner
            .cfg_update()
            .get("auto_check")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        if auto {
            let _ = inner.check_start(false);
        }
        if inner.stop.wait(inner.cb.check_interval) {
            return;
        }
    }
}
