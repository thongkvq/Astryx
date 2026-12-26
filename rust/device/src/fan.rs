//! Quat va bom cua main qua sidecar (task 49).
//!
//! - `FanChannel`, `FanError`, trait `FanHardware`: lop phan cung (sidecar hoac
//!   thiet bi gia).
//! - `FanController`: mo/dong, snapshot, set_pwm/set_bios/restore, giong
//!   `fan_mb.FanController` nhung co kiem tra pct huu han truoc khi cham phan cung.
//! - `FanRunner`: vong lap nen dung `astryx_core::fan::step` cho quyet dinh,
//!   ngu bang `Clock` + `Condvar`; mo lai khi mat ket noi, tu tra BIOS khi dung.
//!
//! Ngoai tru `FanError::Message`, moi loi phan cung di qua `FanError`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle, ThreadId};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use crate::io::{Clock, DeviceKind, IoError};

const DEFAULT_STOP_TIMEOUT: f64 = 3.0;
const REOPEN_WAIT: f64 = 4.0;
const STEP_WAIT: f64 = 1.5;
const MIN_WAIT: f64 = 0.2;
const PWM_ERR: &str = "Giá trị PWM không hợp lệ.";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn json_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn fmt_g(x: f64) -> String {
    if x.is_nan() {
        return "nan".to_string();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    if x == 0.0 {
        return "0".to_string();
    }
    let a = x.abs();
    let e = a.log10().floor() as i32;
    if e < -4 || e >= 6 {
        let raw = format!("{:.5e}", x);
        let mut parts = raw.split('e');
        let mant = parts.next().unwrap_or("");
        let exp_s = parts.next().unwrap_or("0");
        let exp = exp_s.parse::<i32>().unwrap_or(0);
        let mut mant = mant.to_string();
        while mant.ends_with('0') {
            mant.pop();
        }
        if mant.ends_with('.') {
            mant.pop();
        }
        if exp >= 0 {
            format!("{mant}e+{exp:02}")
        } else {
            format!("{mant}e-{:02}", -exp)
        }
    } else {
        let decimals = (5 - e).max(0) as usize;
        let mut s = format!("{:.*}", decimals, x);
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
        s
    }
}

// ============================================================ kieu du lieu ===

#[derive(Clone, Debug, PartialEq)]
pub struct FanChannel {
    pub id: String,
    pub idx: i64,
    pub hw_name: String,
    pub rpm: f64,
    pub pwm: f64,
    pub ctrl_mode: String,
    pub has_ctrl: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FanError {
    Message(String),
    WriteLocked(DeviceKind),
    Io(IoError),
}

impl FanError {
    pub fn message(&self) -> String {
        match self {
            FanError::Message(s) => s.clone(),
            FanError::WriteLocked(k) => IoError::WriteLocked(*k).to_string(),
            FanError::Io(e) => e.to_string(),
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            FanError::Message(_) => "FanError",
            FanError::WriteLocked(_) => "WriteLocked",
            FanError::Io(_) => "OSError",
        }
    }
}

impl fmt::Display for FanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for FanError {}

impl From<IoError> for FanError {
    fn from(e: IoError) -> FanError {
        match e {
            IoError::WriteLocked(k) => FanError::WriteLocked(k),
            other => FanError::Io(other),
        }
    }
}

pub trait FanHardware: Send + Sync {
    fn open(&self, reprobe: bool) -> Result<(String, usize), FanError>;
    fn snapshot(&self) -> Result<Vec<FanChannel>, FanError>;
    fn set_pwm(&self, idx: i64, pct: f64) -> Result<bool, FanError>;
    fn set_bios(&self, idx: i64) -> Result<bool, FanError>;
    fn restore_all_bios(&self, only_touched: bool) -> Result<(), FanError>;
    fn close(&self, restore_bios: bool) -> Result<(), FanError>;
    fn is_open(&self) -> bool;
}

// ============================================================ controller ====

struct CtlState {
    open: bool,
    chip: String,
    error: Option<String>,
    touched: BTreeSet<i64>,
    hw_lock_seen: bool,
}

/// `FanController` cua `fan_mb.py`: giu trang thai mo/chip/loi/touched cuc bo,
/// chuyen thao tac xuong `FanHardware`.
pub struct FanController {
    hardware: Arc<dyn FanHardware>,
    _log: Box<dyn Fn(&str) + Send + Sync>,
    state: Mutex<CtlState>,
}

impl FanController {
    pub fn new(
        hardware: Arc<dyn FanHardware>,
        log: Box<dyn Fn(&str) + Send + Sync>,
    ) -> FanController {
        FanController {
            hardware,
            _log: log,
            state: Mutex::new(CtlState {
                open: false,
                chip: String::new(),
                error: None,
                touched: BTreeSet::new(),
                hw_lock_seen: false,
            }),
        }
    }

    pub fn is_open(&self) -> bool {
        let open = lock(&self.state).open;
        open && self.hardware.is_open()
    }

    pub fn chip_name(&self) -> String {
        lock(&self.state).chip.clone()
    }

    pub fn error(&self) -> Option<String> {
        lock(&self.state).error.clone()
    }

    pub fn touched(&self) -> Vec<i64> {
        lock(&self.state).touched.iter().copied().collect()
    }

    pub fn open(&self, reprobe: bool) -> Result<(String, usize), FanError> {
        let mut st = lock(&self.state);
        match self.hardware.open(reprobe) {
            Ok((name, cnt)) => {
                st.open = true;
                st.chip = name.clone();
                st.error = None;
                st.hw_lock_seen = true;
                Ok((name, cnt))
            }
            Err(e) => {
                st.error = Some(e.message());
                st.open = self.hardware.is_open();
                Err(e)
            }
        }
    }

    pub fn snapshot(&self) -> Result<Vec<FanChannel>, FanError> {
        if !self.is_open() {
            return Ok(Vec::new());
        }
        let mut out = self.hardware.snapshot()?;
        out.sort_by_key(|c| c.idx);
        Ok(out)
    }

    pub fn set_pwm(&self, idx: i64, pct: f64) -> Result<bool, FanError> {
        if !pct.is_finite() {
            return Err(FanError::Message(PWM_ERR.to_string()));
        }
        let val = if pct <= 0.0 {
            0.0
        } else if pct >= 100.0 {
            100.0
        } else {
            pct
        };
        let mut st = lock(&self.state);
        if !st.open || !self.hardware.is_open() {
            return Ok(false);
        }
        let res = self.hardware.set_pwm(idx, val)?;
        if res {
            st.touched.insert(idx);
        }
        Ok(res)
    }

    pub fn set_bios(&self, idx: i64) -> Result<bool, FanError> {
        let mut st = lock(&self.state);
        if !st.open || !self.hardware.is_open() {
            return Ok(false);
        }
        let res = self.hardware.set_bios(idx)?;
        if res {
            st.touched.remove(&idx);
        }
        Ok(res)
    }

    pub fn restore_all_bios(&self, only_touched: bool) -> Result<(), FanError> {
        let mut st = lock(&self.state);
        let hw_open = self.hardware.is_open();
        if !st.open || !hw_open {
            if st.hw_lock_seen {
                st.touched.clear();
            }
            return Ok(());
        }
        let res = self.hardware.restore_all_bios(only_touched);
        if res.is_ok() {
            st.touched.clear();
        }
        res
    }

    pub fn close(&self, restore_bios: bool) -> Result<(), FanError> {
        let mut st = lock(&self.state);
        let hw_open = self.hardware.is_open();
        if !st.open && !hw_open {
            return Ok(());
        }
        let had_touched = !st.touched.is_empty();
        let res = if hw_open {
            self.hardware.close(restore_bios)
        } else {
            Ok(())
        };
        if res.is_ok() {
            st.open = false;
            if restore_bios && had_touched {
                st.touched.clear();
            }
        }
        res
    }
}

// ============================================================ runner =======

struct Control {
    thread: Option<JoinHandle<()>>,
    stop: Option<Arc<AtomicBool>>,
    generation: u64,
    worker_id: Option<ThreadId>,
    finished: bool,
}

struct RunnerInner {
    ctrl: Arc<FanController>,
    cfg_get: Box<dyn Fn() -> Value + Send + Sync>,
    read_temps: Box<dyn Fn() -> Value + Send + Sync>,
    log: Box<dyn Fn(&str) + Send + Sync>,
    clock: Arc<dyn Clock>,
    on_sample: Option<Box<dyn Fn(&[FanChannel], &Value, &Value) + Send + Sync>>,
    water_alarm: Option<Box<dyn Fn() -> bool + Send + Sync>>,
    force: AtomicBool,
    wake_seq: AtomicU64,
    internal_stop: AtomicBool,
    ctl: Mutex<Control>,
    cv: Condvar,
    stop_timeout_bits: AtomicU64,
    state: Mutex<Value>,
    identifying: Mutex<BTreeMap<i64, f64>>,
    last_snap: Mutex<Vec<FanChannel>>,
    errs: Mutex<u32>,
    open_tries: Mutex<u32>,
}

#[derive(Clone)]
pub struct FanRunner {
    inner: Arc<RunnerInner>,
}

fn initial_state() -> Value {
    json!({
        "last_sent": {},
        "eff_temp": {},
        "last_write": 0.0,
        "water_seen": Value::Null,
        "force": false,
        "identifying": [],
        "touched": [],
    })
}

fn clear_last_sent_eff(state: &mut Value) {
    if let Some(obj) = state.as_object_mut() {
        obj.insert("last_sent".to_string(), Value::Object(Map::new()));
        obj.insert("eff_temp".to_string(), Value::Object(Map::new()));
    }
}

fn remove_last_sent(state: &Mutex<Value>, idx: i64) {
    let mut st = lock(state);
    if let Some(obj) = st.as_object_mut() {
        if let Some(Value::Object(ls)) = obj.get_mut("last_sent") {
            ls.remove(&idx.to_string());
        }
    }
}

impl FanRunner {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        ctrl: Arc<FanController>,
        cfg_get: Box<dyn Fn() -> Value + Send + Sync>,
        read_temps: Box<dyn Fn() -> Value + Send + Sync>,
        log: Box<dyn Fn(&str) + Send + Sync>,
        clock: Arc<dyn Clock>,
        on_sample: Option<Box<dyn Fn(&[FanChannel], &Value, &Value) + Send + Sync>>,
        water_alarm: Option<Box<dyn Fn() -> bool + Send + Sync>>,
    ) -> FanRunner {
        FanRunner {
            inner: Arc::new(RunnerInner {
                ctrl,
                cfg_get,
                read_temps,
                log,
                clock,
                on_sample,
                water_alarm,
                force: AtomicBool::new(false),
                wake_seq: AtomicU64::new(0),
                internal_stop: AtomicBool::new(false),
                ctl: Mutex::new(Control {
                    thread: None,
                    stop: None,
                    generation: 0,
                    worker_id: None,
                    finished: true,
                }),
                cv: Condvar::new(),
                stop_timeout_bits: AtomicU64::new(DEFAULT_STOP_TIMEOUT.to_bits()),
                state: Mutex::new(initial_state()),
                identifying: Mutex::new(BTreeMap::new()),
                last_snap: Mutex::new(Vec::new()),
                errs: Mutex::new(0),
                open_tries: Mutex::new(0),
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

    pub fn running(&self) -> bool {
        let ctl = lock(&self.inner.ctl);
        ctl.thread
            .as_ref()
            .map(|h| !h.is_finished())
            .unwrap_or(false)
    }

    fn spawn_locked(&self, ctl: &mut Control) {
        ctl.generation = ctl.generation.wrapping_add(1);
        let gen = ctl.generation;
        let stop = Arc::new(AtomicBool::new(false));
        ctl.stop = Some(stop.clone());
        ctl.worker_id = None;
        ctl.thread = None;
        ctl.finished = false;
        self.inner.internal_stop.store(false, Ordering::SeqCst);
        self.inner.force.store(true, Ordering::SeqCst);
        *lock(&self.inner.errs) = 0;
        *lock(&self.inner.open_tries) = 0;
        let me = self.clone();
        let stop2 = stop;
        match thread::Builder::new()
            .name("FanRunner".to_string())
            .spawn(move || {
                me.run_thread(stop2, gen);
            }) {
            Ok(h) => {
                ctl.worker_id = Some(h.thread().id());
                ctl.thread = Some(h);
            }
            Err(_) => {
                ctl.thread = None;
                ctl.stop = None;
                ctl.worker_id = None;
                ctl.finished = true;
            }
        }
    }

    pub fn start(&self) {
        let mut ctl = lock(&self.inner.ctl);
        let alive = ctl
            .thread
            .as_ref()
            .map(|h| !h.is_finished())
            .unwrap_or(false);
        if alive {
            self.inner.force.store(true, Ordering::SeqCst);
            self.inner.wake_seq.fetch_add(1, Ordering::SeqCst);
            self.inner.cv.notify_all();
            return;
        }
        ctl.thread = None;
        ctl.stop = None;
        ctl.worker_id = None;
        ctl.finished = true;
        self.spawn_locked(&mut ctl);
    }

    fn run_thread(&self, stop: Arc<AtomicBool>, gen: u64) {
        while !stop.load(Ordering::SeqCst) {
            let seen = self.inner.wake_seq.load(Ordering::SeqCst);
            match self.step(stop.as_ref()) {
                Some(wait) => {
                    if self.wait_interruptible(wait, &stop, seen) {
                        break;
                    }
                }
                None => break,
            }
        }
        // Danh dau duoi khoa truoc khi thong bao de stop() khong cho het timeout.
        let mut ctl = lock(&self.inner.ctl);
        if ctl.generation == gen {
            ctl.finished = true;
            ctl.thread = None;
            ctl.stop = None;
            ctl.worker_id = None;
            self.inner.cv.notify_all();
        }
    }

    fn wait_interruptible(&self, seconds: f64, stop: &AtomicBool, seen: u64) -> bool {
        if stop.load(Ordering::SeqCst) {
            return true;
        }
        if !seconds.is_finite() || seconds <= 0.0 {
            return false;
        }
        let deadline = Instant::now() + Duration::from_secs_f64(seconds);
        let mut ctl = lock(&self.inner.ctl);
        loop {
            if stop.load(Ordering::SeqCst) {
                return true;
            }
            if self.inner.wake_seq.load(Ordering::SeqCst) != seen {
                return false;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let rem = deadline.saturating_duration_since(now);
            let (g, _r) = self
                .inner
                .cv
                .wait_timeout(ctl, rem)
                .unwrap_or_else(|e| e.into_inner());
            ctl = g;
        }
    }

    pub fn stop(&self, restore_bios: bool) {
        self.inner.internal_stop.store(true, Ordering::SeqCst);
        self.inner.wake_seq.fetch_add(1, Ordering::SeqCst);
        let (gen, worker_id, had_thread) = {
            let ctl = lock(&self.inner.ctl);
            if let Some(s) = &ctl.stop {
                s.store(true, Ordering::SeqCst);
            }
            let gen = ctl.generation;
            let worker_id = ctl.worker_id;
            let had_thread = ctl
                .thread
                .as_ref()
                .map(|h| !h.is_finished())
                .unwrap_or(false);
            (gen, worker_id, had_thread)
        };
        self.inner.cv.notify_all();
        if had_thread && worker_id != Some(thread::current().id()) {
            let raw = self.stop_timeout();
            let timeout = if raw.is_nan() || raw < 0.0 {
                0.0
            } else if raw > 3.0 {
                3.0
            } else {
                raw
            };
            let deadline = Instant::now() + Duration::from_secs_f64(timeout);
            let mut ctl = lock(&self.inner.ctl);
            loop {
                if ctl.generation != gen || ctl.finished {
                    break;
                }
                let now = Instant::now();
                if now >= deadline {
                    break;
                }
                let rem = deadline.saturating_duration_since(now);
                let (g, _r) = self
                    .inner
                    .cv
                    .wait_timeout(ctl, rem)
                    .unwrap_or_else(|e| e.into_inner());
                ctl = g;
            }
        }
        {
            let mut ctl = lock(&self.inner.ctl);
            if ctl.generation == gen {
                ctl.thread = None;
                ctl.stop = None;
                ctl.worker_id = None;
                ctl.finished = true;
            }
        }
        let _ = self.inner.ctrl.close(restore_bios);
    }

    pub fn apply_now(&self) {
        self.inner.force.store(true, Ordering::SeqCst);
        self.inner.wake_seq.fetch_add(1, Ordering::SeqCst);
        self.inner.cv.notify_all();
    }

    pub fn redetect(&self) -> Result<(String, usize), FanError> {
        {
            let mut st = lock(&self.inner.state);
            clear_last_sent_eff(&mut st);
        }
        match self.inner.ctrl.open(true) {
            Ok((name, cnt)) => {
                (self.inner.log)(&format!(
                    "Fan main: phát hiện {name} ({cnt} kênh PWM)."
                ));
                if !self.running() {
                    self.start();
                } else {
                    self.apply_now();
                }
                Ok((name, cnt))
            }
            Err(e) => {
                (self.inner.log)(&format!(
                    "Fan main: lỗi dò phần cứng: {}",
                    e.message()
                ));
                Err(e)
            }
        }
    }

    pub fn identify(&self, idx: i64, pct: i64, secs: f64) {
        if !self.inner.ctrl.is_open() {
            if let Err(e) = self.inner.ctrl.open(false) {
                (self.inner.log)(&format!(
                    "Fan main: không mở được SuperIO: {}",
                    e.message()
                ));
                return;
            }
        }
        let cur_pwm = {
            let snap = lock(&self.inner.last_snap);
            snap.iter()
                .find(|c| c.idx == idx)
                .map(|c| c.pwm)
                .unwrap_or(0.0)
        };
        let rounded_up = astryx_core::py::round(cur_pwm + 25.0) as i64;
        let mut test_pct = pct.max(rounded_up.min(95));
        if cur_pwm >= 85.0 {
            test_pct = 40.max(astryx_core::py::round(cur_pwm - 35.0) as i64);
        }
        let until = self.inner.clock.monotonic() + secs;
        {
            let mut ids = lock(&self.inner.identifying);
            ids.insert(idx, until);
        }
        // Giong Python: phan tra che do nam trong finally, ke ca khi SetSoftware
        // loi giua chung. Khong duoc return som bo qua viec tra BIOS/ap lai.
        let set_ok = self.inner.ctrl.set_pwm(idx, test_pct as f64).is_ok();
        if set_ok {
            (self.inner.log)(&format!(
                "Fan main: chạy thử Fan #{} ở {}% trong {}s...",
                idx + 1,
                test_pct,
                fmt_g(secs)
            ));
            self.inner.wake_seq.fetch_add(1, Ordering::SeqCst);
            self.inner.cv.notify_all();
            while !self.inner.internal_stop.load(Ordering::SeqCst)
                && self.inner.clock.monotonic() < until
            {
                self.inner.clock.sleep(0.15);
            }
        }
        {
            let mut ids = lock(&self.inner.identifying);
            if ids.get(&idx) == Some(&until) {
                ids.remove(&idx);
            }
        }
        let cfg = (self.inner.cfg_get)();
        let mode = cfg
            .get("channels")
            .and_then(|c| c.get(idx.to_string()))
            .and_then(|c| c.get("mode"))
            .and_then(Value::as_str)
            .unwrap_or("bios");
        if mode == "bios" {
            if self.inner.ctrl.set_bios(idx).is_ok() {
                remove_last_sent(&self.inner.state, idx);
            }
        } else {
            remove_last_sent(&self.inner.state, idx);
            self.apply_now();
        }
    }

    pub fn restore_all_bios(&self) {
        {
            let mut st = lock(&self.inner.state);
            clear_last_sent_eff(&mut st);
        }
        if self.inner.ctrl.is_open() {
            match self.inner.ctrl.restore_all_bios(false) {
                Ok(()) => (self.inner.log)("Fan main: đã trả tất cả kênh về mặc định BIOS."),
                Err(e) => (self.inner.log)(&format!(
                    "Fan main: lỗi trả về BIOS: {}",
                    e.message()
                )),
            }
        }
        self.inner.wake_seq.fetch_add(1, Ordering::SeqCst);
        self.inner.cv.notify_all();
    }

    pub fn last_snapshot(&self) -> Vec<FanChannel> {
        lock(&self.inner.last_snap).clone()
    }

    fn note_error(&self, msg: &str) {
        let n = {
            let mut errs = lock(&self.inner.errs);
            *errs = errs.saturating_add(1);
            *errs
        };
        if n == 1 || n == 10 {
            (self.inner.log)(&format!("Fan main lỗi vòng lặp: {msg}"));
        }
    }

    fn wait_after(&self, t0: f64) -> f64 {
        let elapsed = self.inner.clock.monotonic() - t0;
        let w = STEP_WAIT - elapsed;
        if w > MIN_WAIT {
            w
        } else {
            MIN_WAIT
        }
    }

    pub fn step(&self, stop: &AtomicBool) -> Option<f64> {
        if stop.load(Ordering::SeqCst) {
            return None;
        }
        let t0 = self.inner.clock.monotonic();
        if !self.inner.ctrl.is_open() {
            let tries = {
                let mut t = lock(&self.inner.open_tries);
                *t = t.saturating_add(1);
                *t
            };
            match self.inner.ctrl.open(tries > 1) {
                Ok((name, cnt)) => {
                    (self.inner.log)(&format!(
                        "Fan main OK: {name} ({cnt} kênh PWM)."
                    ));
                    *lock(&self.inner.open_tries) = 0;
                    self.inner.force.store(true, Ordering::SeqCst);
                }
                Err(e) => {
                    if tries == 1 || tries == 5 {
                        (self.inner.log)(&format!(
                            "Fan main chưa sẵn sàng (tự thử lại): {}",
                            e.message()
                        ));
                    }
                    let msg = e.message();
                    if msg.contains("Administrator") || msg.contains("Chưa có thư viện LHM") {
                        return None;
                    }
                    return Some(REOPEN_WAIT);
                }
            }
        }
        let cfg = (self.inner.cfg_get)();
        let snap = match self.inner.ctrl.snapshot() {
            Ok(s) => s,
            Err(e) => {
                self.note_error(&e.message());
                return Some(self.wait_after(t0));
            }
        };
        let temps_raw = (self.inner.read_temps)();
        let temps = if json_truthy(&temps_raw) {
            temps_raw
        } else {
            json!({})
        };
        let alarm = match &self.inner.water_alarm {
            Some(f) => f(),
            None => false,
        };
        let force_now = self.inner.force.swap(false, Ordering::SeqCst);
        let touched = self.inner.ctrl.touched();
        let ids: Vec<i64> = {
            let m = lock(&self.inner.identifying);
            m.keys().copied().collect()
        };
        let snap_arr: Vec<Value> = snap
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
            .collect();
        let snap_json = Value::Array(snap_arr);
        let out = {
            let mut st = lock(&self.inner.state);
            if let Some(obj) = st.as_object_mut() {
                obj.insert("force".to_string(), Value::Bool(force_now));
                obj.insert("touched".to_string(), json!(touched));
                obj.insert("identifying".to_string(), json!(ids));
            }
            let state_in = st.clone();
            let res = astryx_core::fan::step(
                &cfg,
                &snap_json,
                &temps,
                &Value::Bool(alarm),
                &json!(t0),
                &state_in,
            );
            let out = match res {
                Ok(v) => v,
                Err(e) => {
                    if let Some(obj) = st.as_object_mut() {
                        obj.insert("force".to_string(), Value::Bool(false));
                    }
                    drop(st);
                    self.note_error(&e.msg);
                    return Some(self.wait_after(t0));
                }
            };
            let pre_last_sent = state_in
                .get("last_sent")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let pre_last_write = state_in
                .get("last_write")
                .cloned()
                .unwrap_or_else(|| json!(0.0));
            if let Some(logs) = out.get("logs").and_then(Value::as_array) {
                for l in logs {
                    if let Some(s) = l.as_str() {
                        (self.inner.log)(s);
                    }
                }
            }
            let cmds: Vec<Value> = out
                .get("cmds")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut saw_pwm = false;
            let mut exec_err: Option<String> = None;
            for c in &cmds {
                let arr = match c.as_array() {
                    Some(a) => a,
                    None => {
                        exec_err = Some("lệnh không hợp lệ".to_string());
                        break;
                    }
                };
                let name = arr.first().and_then(Value::as_str).unwrap_or("");
                let idx = arr.get(1).and_then(Value::as_i64).unwrap_or(0);
                match name {
                    "set_bios" => {
                        if let Err(e) = self.inner.ctrl.set_bios(idx) {
                            exec_err = Some(e.message());
                            break;
                        }
                    }
                    "set_pwm" => {
                        saw_pwm = true;
                        let target = arr.get(2).and_then(Value::as_f64).unwrap_or(0.0);
                        if let Err(e) = self.inner.ctrl.set_pwm(idx, target) {
                            exec_err = Some(e.message());
                            break;
                        }
                    }
                    _ => {
                        exec_err = Some("lệnh không hợp lệ".to_string());
                        break;
                    }
                }
            }
            if let Some(msg) = exec_err {
                // Giu lai eff_temp/water_seen nhu Python; tra last_sent/last_write
                // ve truoc de ky sau tu ghi lai (an toan hon ban Python).
                let mut new_state = out
                    .get("state")
                    .cloned()
                    .unwrap_or_else(initial_state);
                if let Some(obj) = new_state.as_object_mut() {
                    obj.insert("last_sent".to_string(), pre_last_sent);
                    obj.insert("last_write".to_string(), pre_last_write);
                    obj.insert("touched".to_string(), json!(self.inner.ctrl.touched()));
                }
                *st = new_state;
                drop(st);
                self.note_error(&msg);
                return Some(self.wait_after(t0));
            }
            let mut new_state = out.get("state").cloned().unwrap_or_else(initial_state);
            if let Some(obj) = new_state.as_object_mut() {
                obj.insert("touched".to_string(), json!(self.inner.ctrl.touched()));
            }
            *st = new_state;
            (saw_pwm, out.get("targets").cloned().unwrap_or_else(|| json!({})))
        };
        let (saw_pwm, targets) = out;
        let mut final_snap = snap;
        if saw_pwm {
            match self.inner.ctrl.snapshot() {
                Ok(s) => final_snap = s,
                Err(e) => {
                    self.note_error(&e.message());
                    return Some(self.wait_after(t0));
                }
            }
        }
        {
            let mut ls = lock(&self.inner.last_snap);
            *ls = final_snap.clone();
        }
        *lock(&self.inner.errs) = 0;
        if let Some(f) = &self.inner.on_sample {
            f(&final_snap, &temps, &targets);
        }
        Some(self.wait_after(t0))
    }
}
