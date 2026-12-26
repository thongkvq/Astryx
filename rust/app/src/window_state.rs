//! May trang thai cua so (thuan, test duoc tren Linux): quyet dinh tao/hien/an/huy cua so,
//! thu tu thoat, va mot lan nap lai neu trang chua xong sau 12 giay.
//! Giong `astryx.py` run_app (show_window, hide_to_tray, quit_app, _reload_if_stuck, on_closing).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Cau hinh cua so doc tu `cfg` (close_to_tray / tray_release_ui).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiCfg {
    pub close_to_tray: bool,
    pub tray_release_ui: bool,
}

impl Default for UiCfg {
    fn default() -> Self {
        Self {
            close_to_tray: true,
            tray_release_ui: true,
        }
    }
}

/// Pha hien tai cua cua so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Khong co cua so/WebView2 nao (da an xuong khay va da huy, hoac chua tao).
    Empty,
    /// Cua so dang hien.
    Visible,
    /// Cua so con nhung dang an (tray_release_ui = false).
    Hidden,
    /// Dang huy cua so/WebView2 (tray_release_ui = true); neu co yeu cau hien thi thi tao lai sau.
    Releasing,
    /// Dang thoat.
    Quitting,
}

/// Viec can lam tren luong giao dien, theo thu tu tra ve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiCommand {
    /// Tao cua so + WebView2 moi (o vi tri/co nho trong cfg).
    CreateWindow,
    /// Hien cua so dang co.
    ShowWindow,
    /// An cua so dang co (khong huy WebView2).
    HideWindow,
    /// Trang vua nap xong khi cua so dang an: gui lai `__astryxSetHidden(true)`.
    SendHidden,
    /// Huy cua so + WebView2.
    DestroyWindow,
    /// Nap lai trang dang hien (`_reload_if_stuck`).
    ReloadWindow,
    /// Doc toa do cua so va luu `win_geom`.
    RememberWindow,
    /// Thong bao khay lan dau.
    NotifyHidden,
    /// Go icon khay va dung luong khay.
    StopTray,
    /// Nha cong IPC va dung luong nghe.
    ReleasePort,
    /// `ctrl.shutdown` (tra quat ve BIOS...).
    ShutdownBackend,
    /// Dung may chu HTTP.
    StopServer,
    /// Don bo nho mot lan (HeapCompact + trim working set) sau khi an/huy UI hoac boot khay on dinh.
    TrimMemory,
}

/// Thoi gian cho trang nap xong truoc khi nap lai (giay), giong `_reload_if_stuck`.
pub const RELOAD_AFTER_SECS: f64 = 12.0;
/// Thoi gian cho sau khi an/huy cua so truoc khi don bo nho mot lan (giay).
pub const TRIM_AFTER_HIDE_SECS: f64 = 1.5;
/// Thoi gian cho sau boot an (`--tray`) truoc khi don bo nho mot lan (giay).
/// Lon hon `RELOAD_AFTER_SECS` (12 s) de chuoi khoi dong nen da on dinh.
pub const TRIM_AFTER_BOOT_TRAY_SECS: f64 = 15.0;

/// Trang thai cua so thuan.
#[derive(Clone, Debug)]
pub struct WindowMachine {
    pub cfg: UiCfg,
    phase: Phase,
    active_window: bool,
    loaded: bool,
    /// Da nap lai lan nao chua (ca doi, giong `state["reloaded"]` Python).
    reloaded: bool,
    /// Moc thoi gian bat dau theo doi nap trang (giay).
    shown_at: Option<f64>,
    /// Moc thoi gian don bo nho mot lan (giay); None = khong hen (khong bao gio dinh ky).
    trim_at: Option<f64>,
    pending_show: bool,
    hidden_notified: bool,
    /// Gioi han min/max can cap nhat lai theo DPI moi sau `WM_DPICHANGED`.
    limits_pending: bool,
}

impl WindowMachine {
    pub fn new(cfg: UiCfg) -> Self {
        Self {
            cfg,
            phase: Phase::Empty,
            active_window: false,
            loaded: false,
            reloaded: false,
            shown_at: None,
            trim_at: None,
            pending_show: false,
            hidden_notified: false,
            limits_pending: false,
        }
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn active_window(&self) -> bool {
        self.active_window
    }

    pub fn is_quitting(&self) -> bool {
        self.phase == Phase::Quitting
    }

    pub fn loaded(&self) -> bool {
        self.loaded
    }

    pub fn reloaded(&self) -> bool {
        self.reloaded
    }

    pub fn pending_show(&self) -> bool {
        self.pending_show
    }

    pub fn hidden_notified(&self) -> bool {
        self.hidden_notified
    }

    /// Trang vua nap xong: co phai gui lai `__astryxSetHidden(true)` khong
    /// (cua so dang an, ca sau khi an truoc luc trang nap xong).
    pub fn loaded_hidden(&self) -> bool {
        self.phase == Phase::Hidden
    }

    /// Danh dau gioi han min/max can duoc cap nhat lai theo DPI/vung lam viec moi
    /// (xu ly o user event sau khi `WM_DPICHANGED` ket thuc, khong trong callback).
    pub fn request_limits(&mut self) {
        self.limits_pending = true;
    }

    pub fn limits_pending(&self) -> bool {
        self.limits_pending
    }

    pub fn clear_limits(&mut self) {
        self.limits_pending = false;
    }

    /// Chi nha co "can cap nhat gioi han" khi cua so o trang thai binh thuong
    /// (khong phong to / thu nho); con lai thi hoan tiep.
    pub fn take_limits_if_normal(&mut self, normal: bool) -> bool {
        if self.limits_pending && normal {
            self.limits_pending = false;
            true
        } else {
            false
        }
    }

    pub fn trim_scheduled(&self) -> bool {
        self.trim_at.is_some()
    }

    /// Moc thoi gian som nhat can danh thuc `tick(now)` (giay), hoac `None` neu
    /// khong co hen gio nao (vong su kien co the ngu han bang `ControlFlow::Wait`).
    pub fn next_deadline(&self) -> Option<f64> {
        let reload = if self.phase == Phase::Visible && !self.loaded && !self.reloaded {
            self.shown_at.map(|t| t + RELOAD_AFTER_SECS)
        } else {
            None
        };
        let trim = if matches!(self.phase, Phase::Empty | Phase::Hidden) {
            self.trim_at
        } else {
            None
        };
        match (reload, trim) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }

    /// So "bo xử lý" theo dõi nạp trang đang hoạt động (0 hoặc 1).
    pub fn watchers(&self) -> usize {
        if self.phase == Phase::Visible && !self.loaded && self.shown_at.is_some() {
            1
        } else {
            0
        }
    }

    pub fn set_cfg(&mut self, cfg: UiCfg) {
        self.cfg = cfg;
    }

    /// Tao cua so ban dau: `--tray` + `tray_release_ui` thi khong tao WebView2.
    /// Tra ve [CreateWindow] neu can tao cua so; khi do cua so hien hay an
    /// phu thuoc `start_hidden` (window.rs biet). Tra [] neu chua tao.
    pub fn initial(&mut self, start_hidden: bool) -> Vec<UiCommand> {
        self.initial_at(start_hidden, 0.0)
    }

    /// Nhu `initial` nhung ghi moc `now` (giay) khi cua so hien ngay: giong
    /// `show_window` cua Python goi `_reload_if_stuck` bat dau dem 12 giay cho
    /// ca cua so dau tien (start_hidden = false).
    pub fn initial_at(&mut self, start_hidden: bool, now: f64) -> Vec<UiCommand> {
        if self.phase != Phase::Empty {
            return Vec::new();
        }
        if start_hidden && self.cfg.tray_release_ui {
            self.trim_at = Some(now + TRIM_AFTER_BOOT_TRAY_SECS);
            return Vec::new();
        }
        self.active_window = true;
        self.phase = if start_hidden {
            Phase::Hidden
        } else {
            Phase::Visible
        };
        self.loaded = false;
        self.shown_at = if start_hidden { None } else { Some(now) };
        self.trim_at = if start_hidden {
            Some(now + TRIM_AFTER_BOOT_TRAY_SECS)
        } else {
            None
        };
        vec![UiCommand::CreateWindow]
    }

    /// Yeu cau hien cua so (khay, tin `show`, nut mo).
    pub fn show(&mut self, now: f64) -> Vec<UiCommand> {
        if self.phase == Phase::Quitting {
            return Vec::new();
        }
        // Dang mo/hien giao dien: huy moi hen trim con cho.
        self.trim_at = None;
        match self.phase {
            Phase::Empty => {
                self.phase = Phase::Visible;
                self.active_window = true;
                self.loaded = false;
                self.shown_at = Some(now);
                vec![UiCommand::CreateWindow]
            }
            Phase::Hidden => {
                self.phase = Phase::Visible;
                if !self.loaded {
                    self.shown_at = Some(now);
                }
                vec![UiCommand::ShowWindow]
            }
            Phase::Visible => vec![UiCommand::ShowWindow],
            Phase::Releasing => {
                self.pending_show = true;
                Vec::new()
            }
            Phase::Quitting => Vec::new(),
        }
    }

    /// An xuong khay (`hide_to_tray`, dong cua so khi `close_to_tray`).
    pub fn hide(&mut self, now: f64) -> Vec<UiCommand> {
        if self.phase == Phase::Quitting {
            return Vec::new();
        }
        let had_window = matches!(self.phase, Phase::Visible | Phase::Hidden);
        if !had_window {
            return Vec::new();
        }
        let mut out = vec![UiCommand::RememberWindow];
        self.shown_at = None;
        if self.cfg.tray_release_ui {
            self.phase = Phase::Releasing;
            self.trim_at = None;
            out.push(UiCommand::DestroyWindow);
        } else {
            self.phase = Phase::Hidden;
            self.trim_at = Some(now + TRIM_AFTER_HIDE_SECS);
            out.push(UiCommand::HideWindow);
        }
        if !self.hidden_notified {
            self.hidden_notified = true;
            out.push(UiCommand::NotifyHidden);
        }
        out
    }

    /// Bam nut dong cua so (`win_close`, X cua he thong).
    pub fn close(&mut self, now: f64) -> Vec<UiCommand> {
        if self.phase == Phase::Quitting {
            return Vec::new();
        }
        if self.phase == Phase::Releasing {
            return Vec::new();
        }
        if self.phase == Phase::Empty {
            return Vec::new();
        }
        if self.cfg.close_to_tray {
            self.hide(now)
        } else {
            self.quit(now)
        }
    }

    /// Yeu cau thoat (khay "Thoát", tin `quit`, `quit_app`, WM_ENDSESSION...).
    /// Thu tu giong `quit_app` Python: nho cua so -> go khay -> nha cong ->
    /// `ctrl.shutdown` -> dung may chu -> day vong chinh -> huy cua so.
    pub fn quit(&mut self, _now: f64) -> Vec<UiCommand> {
        if self.phase == Phase::Quitting {
            return Vec::new();
        }
        self.phase = Phase::Quitting;
        self.pending_show = false;
        self.limits_pending = false;
        self.shown_at = None;
        self.trim_at = None;
        vec![
            UiCommand::RememberWindow,
            UiCommand::StopTray,
            UiCommand::ReleasePort,
            UiCommand::ShutdownBackend,
            UiCommand::StopServer,
            UiCommand::DestroyWindow,
        ]
    }

    /// Cua so da bi huy (sau DestroyWindow). Neu dang `Releasing` va co yeu cau
    /// hien thi thi tao lai cua so moi.
    pub fn window_destroyed(&mut self, now: f64) -> Vec<UiCommand> {
        self.limits_pending = false;
        match self.phase {
            Phase::Releasing => {
                self.active_window = false;
                self.loaded = false;
                if self.pending_show {
                    self.pending_show = false;
                    self.phase = Phase::Visible;
                    self.active_window = true;
                    self.shown_at = Some(now);
                    self.trim_at = None;
                    vec![UiCommand::CreateWindow]
                } else {
                    self.phase = Phase::Empty;
                    self.trim_at = Some(now + TRIM_AFTER_HIDE_SECS);
                    Vec::new()
                }
            }
            Phase::Quitting => {
                self.active_window = false;
                self.loaded = false;
                self.trim_at = None;
                Vec::new()
            }
            Phase::Visible | Phase::Hidden => {
                self.active_window = false;
                self.loaded = false;
                self.shown_at = None;
                self.phase = Phase::Empty;
                self.trim_at = Some(now + TRIM_AFTER_HIDE_SECS);
                Vec::new()
            }
            Phase::Empty => Vec::new(),
        }
    }

    /// Trang da nap xong (`loaded`). Cua so dang an thi tra `SendHidden` de gui
    /// lai `__astryxSetHidden(true)` (giong `on_loaded` cua Python).
    pub fn window_loaded(&mut self) -> Vec<UiCommand> {
        self.loaded = true;
        self.shown_at = None;
        if self.loaded_hidden() {
            vec![UiCommand::SendHidden]
        } else {
            Vec::new()
        }
    }

    /// Moi vong:
    /// - Qua 12 s ma trang chua nap xong thi yeu cau nap lai 1 lan (`ReloadWindow`).
    /// - Den moc don bo nho mot lan khi dang o khay (`Empty`/`Hidden`) thi phat `TrimMemory`
    ///   dung 1 lan (khong bao gio chay dinh ky va khong bao gio chay khi `Visible`).
    pub fn tick(&mut self, now: f64) -> Vec<UiCommand> {
        let mut out = Vec::new();
        if self.phase == Phase::Visible && !self.loaded && !self.reloaded {
            if let Some(t) = self.shown_at {
                if now - t >= RELOAD_AFTER_SECS {
                    self.reloaded = true;
                    self.shown_at = None;
                    out.push(UiCommand::ReloadWindow);
                }
            }
        }
        if matches!(self.phase, Phase::Empty | Phase::Hidden) {
            if let Some(t) = self.trim_at {
                if now >= t {
                    self.trim_at = None;
                    out.push(UiCommand::TrimMemory);
                }
            }
        }
        out
    }
}

/// Cờ "đã dọn xong" + Condvar, chờ có hạn (thuần, test Linux).
/// Dùng cho `WM_ENDSESSION`: luồng khay chạy đường thoát rồi chờ tới khi
/// luồng giao diện dọn xong (gọi `signal`), tối đa một hạn.
pub struct DoneLatch {
    done: Mutex<bool>,
    cv: Condvar,
}

impl Default for DoneLatch {
    fn default() -> Self {
        Self::new()
    }
}

impl DoneLatch {
    pub fn new() -> Self {
        Self {
            done: Mutex::new(false),
            cv: Condvar::new(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, bool> {
        match self.done.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        }
    }

    /// Danh dau da xong; gọi nhiều lần an toàn.
    pub fn signal(&self) {
        let mut g = self.lock();
        *g = true;
        self.cv.notify_all();
    }

    pub fn is_done(&self) -> bool {
        *self.lock()
    }

    /// Cho tới khi da xong hoac het `timeout`; tra true neu da xong.
    /// Da xong tu truoc -> tra ngay. Goi nhieu lan khong treo.
    pub fn wait(&self, timeout: Duration) -> bool {
        let mut g = self.lock();
        if *g {
            return true;
        }
        if timeout.is_zero() {
            return false;
        }
        let deadline = match Instant::now().checked_add(timeout) {
            Some(d) => d,
            None => return *g,
        };
        loop {
            let now = Instant::now();
            if now >= deadline {
                return *g;
            }
            let (next, _) = match self.cv.wait_timeout(g, deadline - now) {
                Ok(v) => v,
                Err(p) => p.into_inner(),
            };
            g = next;
            if *g {
                return true;
            }
        }
    }
}

/// Duong `WM_ENDSESSION`: chay `quit` (khong duoc chan vo han) roi cho co
/// `done` toi da `timeout`; tra true neu da don xong trong han.
pub fn run_quit_and_wait<F: FnOnce()>(quit: F, done: &DoneLatch, timeout: Duration) -> bool {
    quit();
    done.wait(timeout)
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndSessionAction {
    Forward,
    RequestQuit,
    Ignore,
}

#[doc(hidden)]
pub fn endsession_action(busy: bool, quitting: bool, requested: bool) -> EndSessionAction {
    if quitting {
        EndSessionAction::Ignore
    } else if !busy {
        EndSessionAction::Forward
    } else if requested {
        EndSessionAction::Ignore
    } else {
        EndSessionAction::RequestQuit
    }
}

/// Chia se yeu cau thoat voi khay va bao hoan tat sau khi luong giao dien don xong.
#[doc(hidden)]
#[derive(Default)]
pub struct WindowExit {
    requested: AtomicBool,
    started: AtomicBool,
    done: Arc<DoneLatch>,
}

impl WindowExit {
    pub fn endsession_action(&self, busy: bool) -> EndSessionAction {
        endsession_action(
            busy,
            self.started.load(Ordering::Relaxed),
            self.requested.load(Ordering::Relaxed),
        )
    }

    pub fn request(&self, post_quit: impl FnOnce()) {
        if !self.started.load(Ordering::Relaxed) && !self.requested.swap(true, Ordering::Relaxed)
        {
            post_quit();
        }
    }

    pub fn latch(&self) -> Arc<DoneLatch> {
        Arc::clone(&self.done)
    }

    pub fn run(&self, cleanup: impl FnOnce()) {
        if !self.started.swap(true, Ordering::Relaxed) {
            cleanup();
            self.done.signal();
        }
    }
}

#[cfg(test)]
mod reload_and_latch_tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    fn cfg() -> UiCfg {
        UiCfg {
            close_to_tray: true,
            tray_release_ui: true,
        }
    }

    #[test]
    fn initial_hien_bat_dau_dem_12_giay() {
        let mut m = WindowMachine::new(cfg());
        assert_eq!(m.initial(false), vec![UiCommand::CreateWindow]);
        assert_eq!(m.phase(), Phase::Visible);
        assert_eq!(m.watchers(), 1);
        assert!(m.tick(RELOAD_AFTER_SECS - 0.01).is_empty());
        assert_eq!(m.tick(RELOAD_AFTER_SECS), vec![UiCommand::ReloadWindow]);
        assert!(m.reloaded());
    }

    #[test]
    fn initial_hien_da_bao_san_sang_khong_tai_lai() {
        let mut m = WindowMachine::new(cfg());
        m.initial(false);
        m.window_loaded();
        assert_eq!(m.watchers(), 0);
        assert!(m.tick(RELOAD_AFTER_SECS).is_empty());
        assert!(!m.reloaded());
    }

    #[test]
    fn initial_an_van_chua_dem() {
        let mut m = WindowMachine::new(cfg());
        m.initial(true);
        assert_eq!(m.watchers(), 0);
        assert!(m.tick(RELOAD_AFTER_SECS).is_empty());
    }

    #[test]
    fn initial_at_dung_moc_now() {
        let mut m = WindowMachine::new(cfg());
        m.initial_at(false, 100.0);
        assert!(m.tick(111.99).is_empty());
        assert_eq!(m.tick(112.0), vec![UiCommand::ReloadWindow]);
    }

    #[test]
    fn done_latch_xong_som_tra_ngay() {
        let latch = Arc::new(DoneLatch::new());
        let l2 = Arc::clone(&latch);
        let h = thread::spawn(move || {
            thread::sleep(Duration::from_millis(40));
            l2.signal();
        });
        let start = Instant::now();
        assert!(latch.wait(Duration::from_secs(2)));
        assert!(start.elapsed() < Duration::from_millis(1000));
        h.join().unwrap();
        assert!(latch.is_done());
        // Da xong thi lan sau tra ngay ca voi han 0.
        assert!(latch.wait(Duration::ZERO));
    }

    #[test]
    fn done_latch_khong_xong_tra_sau_han() {
        let latch = DoneLatch::new();
        let start = Instant::now();
        assert!(!latch.wait(Duration::from_millis(80)));
        let elapsed = start.elapsed();
        assert!(elapsed >= Duration::from_millis(70), "{elapsed:?}");
        assert!(elapsed < Duration::from_secs(1), "{elapsed:?}");
        assert!(!latch.is_done());
    }

    #[test]
    fn run_quit_va_cho_hai_lan_khong_treo() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let quit_count = Arc::new(AtomicUsize::new(0));
        let latch = Arc::new(DoneLatch::new());
        let qc = Arc::clone(&quit_count);
        let l2 = Arc::clone(&latch);
        assert!(!run_quit_and_wait(
            || {
                qc.fetch_add(1, Ordering::SeqCst);
            },
            &latch,
            Duration::from_millis(30)
        ));
        assert_eq!(quit_count.load(Ordering::SeqCst), 1);
        assert!(!latch.is_done());
        // Goi lan 2 tu luong khac: khong treo, khong lam gi them khi da xong.
        let l3 = Arc::clone(&l2);
        let t = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            l3.signal();
        });
        assert!(latch.wait(Duration::from_secs(1)));
        t.join().unwrap();
        assert!(run_quit_and_wait(
            || {
                quit_count.fetch_add(1, Ordering::SeqCst);
            },
            &latch,
            Duration::from_secs(1)
        ));
        assert_eq!(quit_count.load(Ordering::SeqCst), 2);
    }
}
