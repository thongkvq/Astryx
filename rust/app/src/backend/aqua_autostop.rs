//! Tu tat aquasuite khi mo Astryx: phan quyet dinh thuan (khong phu thuoc
//! Windows) de test tren Linux bang dong ho gia, va luong nen noi vao Controller.
//!
//! Quy tac:
//! - May da chay >= 180 s: kiem mot lan, dang chay thi tat, roi thoi.
//! - May moi khoi dong (< 180 s): kiem moi 3 s cho toi khi du 180 s; dich vu
//!   hoac helper xuat hien (co the lan luot) thi tat.
//! - Sau lan kiem dau, `aquasuite.exe` xuat hien tro lai (truoc do khong co) coi
//!   la nguoi dung mo lai -> thoi canh, khong tat gi.
//! - Loi khi tat: ghi log; trong khoang canh thu toi da 3 lan tong cong.

use std::sync::{Arc, Weak};
use std::time::Duration;

use serde_json::Value;

use super::source::LiveSource;
use super::Controller;

/// Moc uptime (giay) Windows phai chay truoc khi thoi canh.
pub const UPTIME_GRACE_SECS: f64 = 180.0;
/// Chu ky kiem trong khoang canh (giay).
pub const POLL_INTERVAL_SECS: f64 = 3.0;
/// So lan thu tat toi da (ke ca lan dau) trong khoang canh.
pub const MAX_STOP_ATTEMPTS: u32 = 3;

/// Log khi tu tat thanh cong.
pub const LOG_AUTO_STOPPED: &str = "Đã tự tắt aquasuite khi mở Astryx.";
/// Log khi nguoi dung mo lai aquasuite.exe.
pub const LOG_USER_REOPENED: &str = "aquasuite được mở lại, Astryx để yên.";
/// Tien to log khi tu tat loi.
pub const LOG_AUTO_FAIL: &str = "Tự tắt aquasuite thất bại: ";

/// Trang thai tung thanh phan cua aquasuite tai mot lan kiem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SuiteState {
    /// `aquasuite.exe` (cua so chinh) dang chay.
    pub aquasuite: bool,
    /// Dich vu `Aqua Computer Service` dang chay (hoac chua dung).
    pub service: bool,
    /// `AquaComputerServiceHelper.exe` dang chay.
    pub helper: bool,
}

impl SuiteState {
    pub fn new(aquasuite: bool, service: bool, helper: bool) -> SuiteState {
        SuiteState {
            aquasuite,
            service,
            helper,
        }
    }

    pub fn any_running(self) -> bool {
        self.aquasuite || self.service || self.helper
    }
}

/// Buoc tiep theo can lam sau mot lan kiem.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    /// Cho `secs` giay roi kiem lai.
    Wait(f64),
    /// Chay trinh tu tat roi bao ket qua bang `AutoStop::note_stop`.
    Stop,
    /// Nguoi dung mo lai `aquasuite.exe`: thoi canh, khong tat gi.
    UserReopened,
    /// Xong, khong kiem nua.
    Done,
}

/// Trang thai thuan cua luong tu tat aquasuite.
#[derive(Debug)]
pub struct AutoStop {
    watch: bool,
    first_done: bool,
    prev_ui: bool,
    observed_ui: bool,
    attempts: u32,
    finished: bool,
}

impl AutoStop {
    /// Tao tu uptime (giay) luc Astryx bat dau: < 180 thi canh toi moc 180.
    pub fn new(start_uptime: f64) -> AutoStop {
        let watch = start_uptime.is_finite() && start_uptime < UPTIME_GRACE_SECS;
        AutoStop {
            watch,
            first_done: false,
            prev_ui: false,
            observed_ui: false,
            attempts: 0,
            finished: false,
        }
    }

    pub fn is_watch(&self) -> bool {
        self.watch
    }

    pub fn attempts(&self) -> u32 {
        self.attempts
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    fn wait_secs(&self, uptime: f64) -> f64 {
        if self.watch {
            let rem = UPTIME_GRACE_SECS - uptime;
            if rem.is_finite() && rem > 0.0 {
                return rem.min(POLL_INTERVAL_SECS);
            }
        }
        POLL_INTERVAL_SECS
    }

    /// Kiem mot lan tai `uptime` voi `state` hien tai.
    pub fn next(&mut self, uptime: f64, state: SuiteState) -> Action {
        if self.finished {
            return Action::Done;
        }
        if self.watch && uptime >= UPTIME_GRACE_SECS {
            self.finished = true;
            return Action::Done;
        }
        // Sau lan kiem dau: aquasuite.exe xuat hien tro lai -> user tu mo.
        if self.first_done && state.aquasuite && !self.prev_ui {
            self.finished = true;
            return Action::UserReopened;
        }
        self.first_done = true;
        self.observed_ui = state.aquasuite;
        if !state.any_running() {
            self.prev_ui = state.aquasuite;
            if self.watch {
                return Action::Wait(self.wait_secs(uptime));
            }
            self.finished = true;
            return Action::Done;
        }
        if self.attempts >= MAX_STOP_ATTEMPTS {
            self.prev_ui = state.aquasuite;
            if self.watch {
                return Action::Wait(self.wait_secs(uptime));
            }
            self.finished = true;
            return Action::Done;
        }
        self.prev_ui = state.aquasuite;
        Action::Stop
    }

    /// Bao ket qua lan tat vua chay; `uptime` la uptime sau khi tat xong.
    pub fn note_stop(&mut self, ok: bool, uptime: f64) -> Action {
        self.attempts = self.attempts.saturating_add(1);
        if ok {
            // Da tat sach (ke ca aquasuite.exe neu truoc do co).
            self.prev_ui = false;
        } else {
            self.prev_ui = self.observed_ui;
        }
        if self.finished {
            return Action::Done;
        }
        if !self.watch {
            self.finished = true;
            return Action::Done;
        }
        if uptime >= UPTIME_GRACE_SECS {
            self.finished = true;
            return Action::Done;
        }
        Action::Wait(self.wait_secs(uptime))
    }
}

// ------------------------------------------------------------ Controller ---

impl Controller {
    /// Bat luong nen tu tat aquasuite. Chi chay khi khoa ghi Aqua (D5 NEXT
    /// hoac LEAKSHIELD) dang mo va `apply_saved` dang bat.
    pub(crate) fn start_aqua_autostop(&self) {
        let Some(d) = self.devices.as_ref() else {
            return;
        };
        if !d.aqua_autostop_allowed() {
            return;
        }
        let Some(weak) = self.this.get().cloned() else {
            return;
        };
        let gate = Arc::clone(&self.gate);
        let source = Arc::clone(&self.source);
        // Chot uptime luc mo app (khong doi luong nen chay moi doc).
        let start_uptime = source.system_uptime_secs();
        self.spawn_thread("AquaAutoStop", move || {
            run_autostop(weak, gate, source, start_uptime);
        });
    }

    /// Trinh tu tat aquasuite dung chung cho nut bam va luong tu tat.
    /// Khoa `aqua_stop_lock` suot ca trinh tu de hai ben khong chay cung luc.
    pub(crate) fn aqua_stop_shared(&self, auto: bool) -> Result<(), String> {
        let _guard = super::lock_mutex(&self.aqua_stop_lock);
        let res = self.source.aqua_stop_suite();
        let running_after = match &res {
            Ok(()) => false,
            Err(_) => self.source.aquasuite_running(),
        };
        let msg = match &res {
            Ok(()) => {
                if auto {
                    LOG_AUTO_STOPPED.to_string()
                } else {
                    "Đã tắt aquasuite chạy ngầm.".to_string()
                }
            }
            Err(e) => {
                if auto {
                    format!("{LOG_AUTO_FAIL}{e}")
                } else {
                    format!("Tắt aquasuite thất bại: {e}")
                }
            }
        };
        let now = self.source.now();
        {
            let mut g = self.lock();
            if let Some(hub) = g.hub.as_object_mut() {
                // Lam moi co "aquasuite dang chay" nho dem, giong nut bam.
                let mut tel = hub
                    .get("aqua_tel")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                tel.insert("aquasuite".to_string(), Value::Bool(running_after));
                hub.insert("aqua_tel".to_string(), Value::Object(tel));
            }
            super::system::push_log(&mut g, &msg, now);
        }
        res
    }
}

fn run_autostop(
    weak: Weak<Controller>,
    gate: Arc<super::Gate>,
    source: Arc<dyn LiveSource>,
    start_uptime: f64,
) {
    let mut engine = AutoStop::new(start_uptime);
    loop {
        if gate.is_stopped() {
            break;
        }
        let uptime = source.system_uptime_secs();
        let state = SuiteState {
            aquasuite: source.aquasuite_window_running(),
            service: source.aqua_service_running(),
            helper: source.aqua_helper_running(),
        };
        let wait = match engine.next(uptime, state) {
            Action::Stop => {
                let Some(ctrl) = weak.upgrade() else {
                    break;
                };
                let res = ctrl.aqua_stop_shared(true);
                let after = source.system_uptime_secs();
                match engine.note_stop(res.is_ok(), after) {
                    Action::Wait(secs) => secs,
                    _ => break,
                }
            }
            Action::Wait(secs) => secs,
            Action::UserReopened => {
                if let Some(ctrl) = weak.upgrade() {
                    ctrl.log_message(LOG_USER_REOPENED);
                }
                break;
            }
            Action::Done => break,
        };
        if gate.is_stopped() {
            break;
        }
        let secs = if wait.is_finite() && wait > 0.0 {
            wait
        } else {
            POLL_INTERVAL_SECS
        };
        if gate.wait(Duration::from_secs_f64(secs)) {
            break;
        }
    }
}
