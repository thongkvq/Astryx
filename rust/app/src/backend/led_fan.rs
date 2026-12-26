//! Runner LED RAM theo mau LED main (`RamLedFollower` cua ban Python).
//! Hang doi 1 o (chi giu mau moi nhat), luong tu mau 6, toi da 2 lan/giay.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use astryx_device::io::Clock;

const QUANT: u8 = 6;
const MIN_INTERVAL: f64 = 0.5;
const STOP_TIMEOUT: Duration = Duration::from_secs(2);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn quantize(rgb: [u8; 3]) -> [u8; 3] {
    [
        (rgb[0] / QUANT) * QUANT,
        (rgb[1] / QUANT) * QUANT,
        (rgb[2] / QUANT) * QUANT,
    ]
}

struct State {
    pending: Option<[u8; 3]>,
    last: Option<[u8; 3]>,
    last_t: Option<f64>,
    error: bool,
}

struct Control {
    stop: Option<Arc<AtomicBool>>,
    thread: Option<JoinHandle<()>>,
}

pub struct RamLedFollower {
    inner: Arc<FollowerInner>,
}

struct FollowerInner {
    clock: Arc<dyn Clock>,
    write_fn: Box<dyn Fn([u8; 3]) -> Result<(), String> + Send + Sync>,
    log: Box<dyn Fn(&str) + Send + Sync>,
    manual: bool,
    stopped: AtomicBool,
    alive: AtomicBool,
    state: Mutex<State>,
    cv: Condvar,
    control: Mutex<Control>,
}

impl RamLedFollower {
    pub fn new(
        clock: Arc<dyn Clock>,
        write_fn: Box<dyn Fn([u8; 3]) -> Result<(), String> + Send + Sync>,
        log: Box<dyn Fn(&str) + Send + Sync>,
        manual: bool,
    ) -> Arc<RamLedFollower> {
        Arc::new(RamLedFollower {
            inner: Arc::new(FollowerInner {
                clock,
                write_fn,
                log,
                manual,
                stopped: AtomicBool::new(false),
                alive: AtomicBool::new(false),
                state: Mutex::new(State {
                    pending: None,
                    last: None,
                    last_t: None,
                    error: false,
                }),
                cv: Condvar::new(),
                control: Mutex::new(Control {
                    stop: None,
                    thread: None,
                }),
            }),
        })
    }

    /// Dua mau (da luong tu 6) vao o cho; chi giu mau moi nhat.
    pub fn submit(&self, rgb: [u8; 3]) {
        if self.inner.stopped.load(Ordering::SeqCst) {
            return;
        }
        let q = quantize(rgb);
        let mut need_thread = false;
        {
            let mut st = lock(&self.inner.state);
            if st.last == Some(q) {
                st.pending = None;
                return;
            }
            if st.pending == Some(q) {
                return;
            }
            st.pending = Some(q);
            if !self.inner.manual && !self.inner.alive.load(Ordering::SeqCst) {
                need_thread = true;
            }
        }
        if need_thread {
            self.spawn_thread();
        }
        self.inner.cv.notify_all();
    }

    fn spawn_thread(&self) {
        if self.inner.alive.swap(true, Ordering::SeqCst) {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut ctl = lock(&self.inner.control);
            ctl.stop = Some(Arc::clone(&stop));
        }
        let inner = Arc::clone(&self.inner);
        let spawned = thread::Builder::new()
            .name("RamLedFollower".to_string())
            .spawn(move || {
                inner.run(stop);
                inner.alive.store(false, Ordering::SeqCst);
            });
        if spawned.is_err() {
            self.inner.alive.store(false, Ordering::SeqCst);
            let mut ctl = lock(&self.inner.control);
            ctl.stop = None;
            ctl.thread = None;
        } else if let Ok(h) = spawned {
            let mut ctl = lock(&self.inner.control);
            ctl.thread = Some(h);
        }
    }

    /// Mot vong trong che do test (khong mo luong nen voi dong ho gia).
    pub fn step(&self) -> bool {
        if !self.inner.manual || self.inner.stopped.load(Ordering::SeqCst) {
            return false;
        }
        let item = {
            let mut st = lock(&self.inner.state);
            let Some(item) = st.pending.take() else {
                return false;
            };
            if st.last == Some(item) {
                return false;
            }
            let now = self.inner.clock.monotonic();
            if let Some(t) = st.last_t {
                if now - t < MIN_INTERVAL {
                    if st.pending.is_none() {
                        st.pending = Some(item);
                    }
                    return false;
                }
            }
            item
        };
        let res = (self.inner.write_fn)(item);
        let now = self.inner.clock.monotonic();
        let mut st = lock(&self.inner.state);
        match res {
            Ok(()) => {
                st.last = Some(item);
                st.error = false;
            }
            Err(e) => {
                if !st.error {
                    st.error = true;
                    (self.inner.log)(&format!("LED RAM theo main lỗi: {e}"));
                }
            }
        }
        st.last_t = Some(now);
        true
    }

    /// Dung luong (co han cho) va khong nhan mau moi nua.
    pub fn stop(&self) {
        self.inner.stopped.store(true, Ordering::SeqCst);
        let (stop, handle, is_current) = {
            let mut ctl = lock(&self.inner.control);
            if let Some(s) = &ctl.stop {
                s.store(true, Ordering::SeqCst);
            }
            let current = ctl
                .thread
                .as_ref()
                .map(|h| h.thread().id() == thread::current().id())
                .unwrap_or(false);
            (ctl.stop.clone(), ctl.thread.take(), current)
        };
        self.inner.cv.notify_all();
        if let (Some(s), Some(h), false) = (stop, handle, is_current) {
            let _ = s;
            let deadline = Instant::now() + STOP_TIMEOUT;
            while !h.is_finished() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(5));
            }
            if h.is_finished() {
                let _ = h.join();
            }
        }
    }
}

impl FollowerInner {
    fn run(&self, stop: Arc<AtomicBool>) {
        while !stop.load(Ordering::SeqCst) {
            let item = {
                let mut st = lock(&self.state);
                loop {
                    if stop.load(Ordering::SeqCst) {
                        break None;
                    }
                    if let Some(it) = st.pending.take() {
                        break Some(it);
                    }
                    let (g, _) = self
                        .cv
                        .wait_timeout(st, Duration::from_millis(200))
                        .unwrap_or_else(|e| e.into_inner());
                    st = g;
                }
            };
            let Some(item) = item else {
                continue;
            };
            let wait = {
                let mut st = lock(&self.state);
                if st.last == Some(item) {
                    continue;
                }
                let now = self.clock.monotonic();
                match st.last_t {
                    Some(t) if now - t < MIN_INTERVAL => {
                        if st.pending.is_none() {
                            st.pending = Some(item);
                        }
                        Some(MIN_INTERVAL - (now - t))
                    }
                    _ => None,
                }
            };
            if let Some(w) = wait {
                let deadline = Instant::now() + Duration::from_secs_f64(w.max(0.0));
                let mut st = lock(&self.state);
                loop {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let now = Instant::now();
                    if now >= deadline {
                        break;
                    }
                    let rem = deadline.saturating_duration_since(now);
                    let (g, _) = self
                        .cv
                        .wait_timeout(st, rem)
                        .unwrap_or_else(|e| e.into_inner());
                    st = g;
                }
                continue;
            }
            let res = (self.write_fn)(item);
            let now = self.clock.monotonic();
            let mut st = lock(&self.state);
            match res {
                Ok(()) => {
                    st.last = Some(item);
                    st.error = false;
                }
                Err(e) => {
                    if !st.error {
                        st.error = true;
                        (self.log)(&format!("LED RAM theo main lỗi: {e}"));
                    }
                }
            }
            st.last_t = Some(now);
        }
    }
}
