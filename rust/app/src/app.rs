//! Diem noi cho OTA (task 58) va cho thoat tu luong bat ky.
//!
//! - `request_quit`: yeu cau app dang chay thoat qua cung duong voi khay/tin `quit`.
//! - `UpdateCheckFn`: ham "Kiem tra cap nhat" cua khay, nhan tu ngoai (main/task 58).
//!
//! Trigger co the duoc gan sau khi da chiem cong IPC: yeu cau den truoc luc do
//! duoc nho lai va phat lai dung mot lan khi gan. Yeu cau den sau khi go trigger
//! (luc dang thoat) bi bo qua, khong bao gio phat lai.

use std::sync::{Arc, Mutex, OnceLock};

/// Ham kiem tra cap nhat duoc khay goi khi bam "Kiểm tra cập nhật".
pub type UpdateCheckFn = Arc<dyn Fn() + Send + Sync>;

type Trigger = Arc<dyn Fn() + Send + Sync>;

enum TriggerState {
    /// Chua gan trigger (vd da chiem cong IPC nhung event loop chua chay).
    Waiting,
    /// Da gan: goi ngay khi co yeu cau.
    Installed(Trigger),
    /// Da go luc thoat: bo qua yeu cau, khong nho lai.
    Cleared,
}

struct TriggerSlot {
    state: TriggerState,
    pending: bool,
}

impl TriggerSlot {
    fn new() -> Self {
        Self {
            state: TriggerState::Waiting,
            pending: false,
        }
    }
}

static QUIT_TRIGGER: OnceLock<Mutex<TriggerSlot>> = OnceLock::new();
static SHOW_TRIGGER: OnceLock<Mutex<TriggerSlot>> = OnceLock::new();

fn trigger_slot() -> &'static Mutex<TriggerSlot> {
    QUIT_TRIGGER.get_or_init(|| Mutex::new(TriggerSlot::new()))
}

fn show_slot() -> &'static Mutex<TriggerSlot> {
    SHOW_TRIGGER.get_or_init(|| Mutex::new(TriggerSlot::new()))
}

fn lock_slot(slot: &'static Mutex<TriggerSlot>) -> std::sync::MutexGuard<'static, TriggerSlot> {
    match slot.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

fn install(slot: &'static Mutex<TriggerSlot>, f: Trigger) {
    let replay = {
        let mut g = lock_slot(slot);
        let replay = g.pending && matches!(&g.state, TriggerState::Waiting);
        g.pending = false;
        g.state = TriggerState::Installed(Arc::clone(&f));
        replay
    };
    if replay {
        f();
    }
}

fn clear(slot: &'static Mutex<TriggerSlot>) {
    let mut g = lock_slot(slot);
    g.state = TriggerState::Cleared;
    g.pending = false;
}

fn request(slot: &'static Mutex<TriggerSlot>) -> bool {
    let f = {
        let mut g = lock_slot(slot);
        match &mut g.state {
            TriggerState::Installed(f) => Some(Arc::clone(f)),
            TriggerState::Waiting => {
                g.pending = true;
                return true;
            }
            TriggerState::Cleared => return false,
        }
    };
    if let Some(f) = f {
        f();
        true
    } else {
        false
    }
}

/// Dang ky ham thoat (window::run goi khi vao vong lap; task 58 khong can goi).
/// Yeu cau dang cho (neu co) duoc phat lai dung mot lan.
pub fn install_quit_trigger(f: Arc<dyn Fn() + Send + Sync>) {
    install(trigger_slot(), f);
}

/// Go ham thoat (luc vong lap ket thuc).
pub fn clear_quit_trigger() {
    clear(trigger_slot());
}

/// Dang ky ham hien cua so (window::run goi khi vao vong lap).
/// Yeu cau dang cho (neu co) duoc phat lai dung mot lan.
pub fn install_show_trigger(f: Arc<dyn Fn() + Send + Sync>) {
    install(show_slot(), f);
}

/// Go ham hien cua so.
pub fn clear_show_trigger() {
    clear(show_slot());
}

/// Goi duoc tu luong bat ky: yeu cau hien cua so (tin `show` tu instance khac).
/// Chua gan trigger -> nho lai cho lan `install_show_trigger` ke tiep.
pub fn request_show() -> bool {
    request(show_slot())
}

/// Goi duoc tu luong bat ky: yeu cau app dang chay thoat (cung duong quit).
/// Tra `true` neu da goi ngay hoac da nho cho vong giao dien; `false` neu
/// dang thoat (trigger da go) hoac chua co app chay.
pub fn request_quit() -> bool {
    request(trigger_slot())
}
