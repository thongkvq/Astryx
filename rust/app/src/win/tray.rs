#![cfg(windows)]
//! Khay he thong Win32 (Shell_NotifyIconW), thay cho pystray cua ban Python.
//!
//! Mot luong rieng "AstryxTray" tao cua so an, nhan message cua icon khay va hien menu
//! ngu canh. Cac phuong thuc cua `TrayHandle` chi dua job vao hang doi + PostMessageW,
//! khong goi Win32 API nao khac tu luong ngoai.

use std::collections::VecDeque;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle, ThreadId};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics,
    GetWindowLongPtrW, LoadIconW, LoadImageW, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetWindowLongPtrW, TrackPopupMenu,
    TranslateMessage, UnregisterClassW, GWLP_USERDATA, HICON, HMENU, IDI_APPLICATION, IMAGE_ICON,
    LR_LOADFROMFILE, MF_CHECKED, MF_DEFAULT, MF_SEPARATOR, MF_STRING, MSG, SM_CXSMICON,
    SM_CYSMICON, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CLOSE, WM_CONTEXTMENU,
    WM_DESTROY, WM_ENDSESSION, WM_LBUTTONDBLCLK, WM_NCDESTROY, WM_NULL, WM_QUERYENDSESSION,
    WM_RBUTTONUP, WNDCLASSW, WS_OVERLAPPED,
};

use crate::tray::{
    action_for_command, icon_filename_for, menu_items, TrayAction, TrayItem, TrayItemKind,
    TrayState, TrayTheme,
};
use crate::window_state::{run_quit_and_wait, DoneLatch};

/// Message icon khay gui ve cua so an (lParam low word la su kien chuot).
const WM_TRAY: u32 = WM_APP + 1;
/// Message danh thuc luong khay de xu ly hang doi job.
const WM_TRAY_JOB: u32 = WM_APP + 2;
/// uID cua icon trong NOTIFYICONDATAW.
const TRAY_ICON_ID: u32 = 1;
/// Thong bao lan dau an xuong khay (nguyen van tray.py).
const HIDDEN_NOTIFY_TEXT: &str = "Vẫn chạy nền ở khay hệ thống. Bấm đôi icon để mở lại.";
/// Thoi gian toi da cho khoi tao / dung luong khay.
const START_TIMEOUT: Duration = Duration::from_secs(5);
const STOP_TIMEOUT: Duration = Duration::from_secs(3);
/// Thoi gian toi da cho luong giao dien don xong khi Windows ket thuc phien.
const ENDSESSION_WAIT: Duration = Duration::from_secs(4);

static NEXT_CLASS: AtomicUsize = AtomicUsize::new(0);

/// Callback do phia ung dung cung cap. Cac callback duoc goi tren luong rieng
/// (tru `temp_running` doc trang thai menu, duoc bat panic) de khong chan vong lap khay.
pub struct TrayCallbacks {
    pub on_show: Arc<dyn Fn() + Send + Sync>,
    pub on_quit: Arc<dyn Fn() + Send + Sync>,
    pub on_toggle_temp: Option<Arc<dyn Fn() + Send + Sync>>,
    pub temp_running: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    pub on_update_check: Option<Arc<dyn Fn() + Send + Sync>>,
}

/// Tham so cho `spawn`.
pub struct TrayOptions {
    /// Tooltip cua icon (vd "Astryx").
    pub app_name: String,
    /// Thu muc assets chua app_icon.ico / app_icon_light.ico.
    pub asset_dir: PathBuf,
    pub theme: crate::tray::TrayTheme,
    pub callbacks: TrayCallbacks,
    /// Duoc luong giao dien bao khi da don xong (WM_ENDSESSION cho toi da 4 giay).
    pub shutdown_done: Arc<DoneLatch>,
}

#[derive(Debug)]
enum Job {
    Notify(String),
    NotifyHidden,
    SetTheme(TrayTheme),
    Refresh,
    Stop,
}

/// Trang thai chia se giua luong khay va cac luong goi `TrayHandle`.
struct Shared {
    hwnd: AtomicIsize,
    queue: Mutex<VecDeque<Job>>,
    stopping: AtomicBool,
    done: Mutex<bool>,
    done_cv: Condvar,
    tray_thread: Mutex<Option<ThreadId>>,
}

impl Shared {
    fn new() -> Self {
        Self {
            hwnd: AtomicIsize::new(0),
            queue: Mutex::new(VecDeque::new()),
            stopping: AtomicBool::new(false),
            done: Mutex::new(false),
            done_cv: Condvar::new(),
            tray_thread: Mutex::new(None),
        }
    }

    fn set_tray_thread(&self) {
        *lock(&self.tray_thread) = Some(thread::current().id());
    }

    fn is_tray_thread(&self) -> bool {
        match lock(&self.tray_thread).as_ref() {
            Some(id) => id == &thread::current().id(),
            None => false,
        }
    }

    fn is_done(&self) -> bool {
        *lock(&self.done)
    }

    /// Dua job vao hang doi va danh thuc luong khay. Khong giu khoa khi PostMessageW.
    fn post(&self, job: Job) {
        let is_stop = matches!(job, Job::Stop);
        if self.stopping.load(Ordering::SeqCst) && !is_stop {
            return;
        }
        if self.is_done() {
            return;
        }
        {
            let mut queue = lock(&self.queue);
            queue.push_back(job);
        }
        let hwnd = self.hwnd.load(Ordering::SeqCst) as HWND;
        if !hwnd.is_null() {
            // SAFETY: hwnd duoc cong bo sau khi cua so tao xong va duoc xoa truoc khi huy cua so;
            // PostMessageW chi gui message (khong goi WndProc dong bo) nen khong the reentrant.
            unsafe {
                PostMessageW(hwnd, WM_TRAY_JOB, 0, 0);
            }
        }
    }

    /// Cong bo hwnd cho cac luong khac; neu da co yeu cau dung tu truoc thi danh thuc luon
    /// (tranh job Stop bi ket trong hang doi khi PostMessageW luc truoc khong co hwnd).
    fn publish_hwnd(&self, hwnd: HWND) {
        self.hwnd.store(hwnd as isize, Ordering::SeqCst);
        if self.stopping.load(Ordering::SeqCst) {
            // SAFETY: hwnd vua duoc cong bo va con song; PostMessageW chi gui message,
            // khong goi WndProc dong bo nen khong reentrant.
            unsafe {
                PostMessageW(hwnd, WM_TRAY_JOB, 0, 0);
            }
        }
    }

    fn request_stop(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        self.post(Job::Stop);
    }

    fn finish(&self) {
        let mut done = lock(&self.done);
        *done = true;
        self.done_cv.notify_all();
    }

    /// Cho toi khi luong khay bao hoan tat, toi da `timeout`.
    fn wait_done(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut done = lock(&self.done);
        loop {
            if *done {
                return true;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            let (guard, wait) = match self.done_cv.wait_timeout(done, remaining) {
                Ok(pair) => pair,
                Err(poisoned) => poisoned.into_inner(),
            };
            done = guard;
            if *done {
                return true;
            }
            if wait.timed_out() {
                return false;
            }
        }
    }
}

/// Lay khoa, chiu duoc poison (khong panic).
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// Handle dieu khien khay. Goi tu bat ky luong nao; `Drop` se tu go icon va join.
pub struct TrayHandle {
    shared: Arc<Shared>,
    join: Mutex<Option<JoinHandle<()>>>,
}

impl TrayHandle {
    /// Hien bong bong thong bao (NIM_MODIFY + NIF_INFO).
    pub fn notify(&self, text: &str) {
        self.shared.post(Job::Notify(text.to_string()));
    }

    /// Chi bao lan dau: "Van chay nen o khay he thong...".
    pub fn notify_hidden(&self) {
        self.shared.post(Job::NotifyHidden);
    }

    /// Doi theme icon khay (bang / do garnet).
    pub fn set_theme(&self, theme: crate::tray::TrayTheme) {
        self.shared.post(Job::SetTheme(theme));
    }

    /// Yeu cau lam moi. Menu duoc doc lai trang thai moi lan mo nen day la no-op.
    pub fn refresh(&self) {
        self.shared.post(Job::Refresh);
    }

    /// Go icon, dung luong va join co han (toi da 3 s). Goi nhieu lan an toan;
    /// goi tu chinh luong khay (vd trong on_quit) chi dat co dung roi tra ve ngay.
    pub fn stop(&self) {
        let self_call = self.shared.is_tray_thread();
        self.shared.request_stop();
        if self_call {
            return;
        }
        if self.shared.wait_done(STOP_TIMEOUT) {
            self.join_thread();
        }
    }

    /// Chi xin dung, KHONG cho luong khay: dung tren duong thoat khi luong khay
    /// co the dang cho chinh viec don dep (WM_ENDSESSION) -> tranh khoa chet.
    pub fn stop_async(&self) {
        self.shared.request_stop();
    }

    fn join_thread(&self) {
        let handle = {
            let mut guard = lock(&self.join);
            guard.take()
        };
        if let Some(handle) = handle {
            let _ = handle.join();
        }
    }
}

impl Drop for TrayHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Ctx rieng cua luong khay; con tro nam o GWLP_USERDATA va chi luong khay so huu/drop.
struct Ctx {
    hwnd: HWND,
    app_name: String,
    asset_dir: PathBuf,
    state: TrayState,
    icon: HICON,
    icon_owned: bool,
    callbacks: TrayCallbacks,
    taskbar_msg: u32,
    shared: Arc<Shared>,
    shutdown_done: Arc<DoneLatch>,
}

// --------------------------------------------------------------------------
// Truy van Ctx bang con tro (chi tao borrow ngan, khong giu qua FFI/callback)
// --------------------------------------------------------------------------

fn ctx_ptr(hwnd: HWND) -> *mut Ctx {
    // SAFETY: hwnd la cua so cua luong khay; GWLP_USERDATA do chinh thread dat va go,
    // chua con tro Box<Ctx> con song hoac 0.
    unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Ctx }
}

fn ctx_hwnd(ptr: *mut Ctx) -> HWND {
    // SAFETY: ptr la con tro Ctx con song tren luong khay; chi doc truong Copy.
    unsafe { (*ptr).hwnd }
}

fn ctx_app_name(ptr: *mut Ctx) -> String {
    // SAFETY: ptr la con tro Ctx con song; clone String de nha borrow truoc khi goi Win32.
    unsafe { (*ptr).app_name.clone() }
}

fn ctx_asset_dir(ptr: *mut Ctx) -> PathBuf {
    // SAFETY: ptr la con tro Ctx con song; clone PathBuf de nha borrow truoc khi goi Win32.
    unsafe { (*ptr).asset_dir.clone() }
}

fn ctx_theme(ptr: *mut Ctx) -> TrayTheme {
    // SAFETY: ptr la con tro Ctx con song; theme la Copy.
    unsafe { (*ptr).state.theme }
}

fn ctx_icon(ptr: *mut Ctx) -> HICON {
    // SAFETY: ptr la con tro Ctx con song; icon la con tro Copy.
    unsafe { (*ptr).icon }
}

fn ctx_taskbar_msg(ptr: *mut Ctx) -> u32 {
    // SAFETY: ptr la con tro Ctx con song; taskbar_msg la u32 Copy.
    unsafe { (*ptr).taskbar_msg }
}

fn ctx_shared(ptr: *mut Ctx) -> Arc<Shared> {
    // SAFETY: ptr la con tro Ctx con song; Arc::clone chi tang refcount.
    unsafe { Arc::clone(&(*ptr).shared) }
}

fn ctx_shutdown_done(ptr: *mut Ctx) -> Arc<DoneLatch> {
    // SAFETY: ptr la con tro Ctx con song; clone Arc de nha borrow truoc khi cho.
    unsafe { Arc::clone(&(*ptr).shutdown_done) }
}

fn clone_on_show(ptr: *mut Ctx) -> Arc<dyn Fn() + Send + Sync> {
    // SAFETY: ptr la con tro Ctx con song; clone Arc de goi ngoai borrow.
    unsafe { Arc::clone(&(*ptr).callbacks.on_show) }
}

fn clone_on_quit(ptr: *mut Ctx) -> Arc<dyn Fn() + Send + Sync> {
    // SAFETY: ptr la con tro Ctx con song; clone Arc de goi ngoai borrow.
    unsafe { Arc::clone(&(*ptr).callbacks.on_quit) }
}

fn clone_on_toggle(ptr: *mut Ctx) -> Option<Arc<dyn Fn() + Send + Sync>> {
    // SAFETY: ptr la con tro Ctx con song; Option<Arc> clone tra ve gia tri so huu.
    unsafe { (*ptr).callbacks.on_toggle_temp.clone() }
}

fn clone_on_update(ptr: *mut Ctx) -> Option<Arc<dyn Fn() + Send + Sync>> {
    // SAFETY: ptr la con tro Ctx con song; Option<Arc> clone tra ve gia tri so huu.
    unsafe { (*ptr).callbacks.on_update_check.clone() }
}

fn clone_temp_running(ptr: *mut Ctx) -> Option<Arc<dyn Fn() -> bool + Send + Sync>> {
    // SAFETY: ptr la con tro Ctx con song; Option<Arc> clone tra ve gia tri so huu.
    unsafe { (*ptr).callbacks.temp_running.clone() }
}

fn take_hidden_first(ptr: *mut Ctx) -> bool {
    // SAFETY: ptr la con tro Ctx con song; borrow ngan, khong goi FFI/callback ben trong.
    unsafe { (*ptr).state.notify_hidden() }
}

fn set_theme_state(ptr: *mut Ctx, theme: TrayTheme) -> bool {
    // SAFETY: ptr la con tro Ctx con song; borrow ngan, khong goi FFI/callback ben trong.
    unsafe { (*ptr).state.set_theme(theme) }
}

fn mark_icon_added(ptr: *mut Ctx, added: bool) {
    // SAFETY: ptr la con tro Ctx con song; borrow ngan.
    unsafe { (*ptr).state.mark_icon_added(added) }
}

fn taskbar_reset(ptr: *mut Ctx) {
    // SAFETY: ptr la con tro Ctx con song; borrow ngan.
    unsafe { (*ptr).state.taskbar_created() }
}

fn has_toggle_callback(ptr: *mut Ctx) -> bool {
    // SAFETY: ptr la con tro Ctx con song; Option::is_some khong giu borrow.
    unsafe { (*ptr).callbacks.on_toggle_temp.is_some() }
}

fn has_update_callback(ptr: *mut Ctx) -> bool {
    // SAFETY: ptr la con tro Ctx con song; Option::is_some khong giu borrow.
    unsafe { (*ptr).callbacks.on_update_check.is_some() }
}

fn swap_icon(ptr: *mut Ctx, new_icon: HICON, owned: bool) -> (HICON, bool) {
    // SAFETY: ptr la con tro Ctx con song; chi doi truong con tro, khong goi FFI.
    unsafe {
        let ctx = &mut *ptr;
        let old_icon = ctx.icon;
        let old_owned = ctx.icon_owned;
        ctx.icon = new_icon;
        ctx.icon_owned = owned;
        (old_icon, old_owned)
    }
}

// --------------------------------------------------------------------------
// Win32 helpers
// --------------------------------------------------------------------------

fn wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn path_wide_z(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

/// Chep chuoi vao buffer UTF-16 co ket thuc 0, cat bot neu qua dai.
fn copy_wide_z(buf: &mut [u16], s: &str) {
    buf.fill(0);
    if buf.is_empty() {
        return;
    }
    let max = buf.len() - 1;
    let mut i = 0;
    for unit in s.encode_utf16() {
        if i >= max {
            break;
        }
        buf[i] = unit;
        i += 1;
    }
    buf[i] = 0;
}

/// Bat panic cua callback de khong co unwinding qua FFI.
fn quiet_call<F: FnOnce()>(f: F) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
}

/// Nhu `quiet_call` nhung tra ve bool; panic thi coi nhu false.
fn quiet_bool<F: FnOnce() -> bool>(f: F) -> bool {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(value) => value,
        Err(_) => false,
    }
}

/// Chay callback trong luong rieng (khong chan vong lap khay). Neu khong tao duoc
/// luong thi chay tai cho, van bat panic.
fn run_in_thread(name: &str, cb: Arc<dyn Fn() + Send + Sync>) {
    let for_thread = Arc::clone(&cb);
    let spawned = thread::Builder::new()
        .name(name.to_string())
        .spawn(move || quiet_call(|| for_thread()));
    if spawned.is_err() {
        quiet_call(|| cb());
    }
}

/// Tai icon tu asset_dir; theme Light uu tien app_icon_light.ico neu co.
/// Tra (icon, owned): owned=true neu icon do LoadImageW tao (phai DestroyIcon).
fn load_icon(asset_dir: &Path, theme: TrayTheme) -> (HICON, bool) {
    let light_exists = asset_dir.join("app_icon_light.ico").exists();
    let filename = icon_filename_for(theme, light_exists);
    let path = asset_dir.join(filename);
    let wide = path_wide_z(&path);
    // SAFETY: GetSystemMetrics khong tham so, tra kich thuoc icon nho cua he thong.
    let cx = unsafe { GetSystemMetrics(SM_CXSMICON) };
    // SAFETY: GetSystemMetrics khong tham so, tra kich thuoc icon nho cua he thong.
    let cy = unsafe { GetSystemMetrics(SM_CYSMICON) };
    // SAFETY: wide co ket thuc 0 va song trong suot cuoc goi; LoadImageW doc file theo ten,
    // chuoi khong bi giu lai sau khi ham tra ve.
    let loaded = unsafe {
        LoadImageW(
            std::ptr::null_mut(),
            wide.as_ptr(),
            IMAGE_ICON,
            cx,
            cy,
            LR_LOADFROMFILE,
        )
    };
    if !loaded.is_null() {
        return (loaded as HICON, true);
    }
    // SAFETY: IDI_APPLICATION la icon he thong chia se; hInstance null theo tai lieu.
    // Khong duoc DestroyIcon icon chia se nay.
    let fallback = unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) };
    (fallback, false)
}

fn destroy_icon(icon: HICON) {
    if !icon.is_null() {
        // SAFETY: chi goi voi icon do LoadImageW tao, chua bi huy.
        let _ = unsafe { DestroyIcon(icon) };
    }
}

fn build_tray_data(hwnd: HWND, u_flags: u32, icon: HICON, callback_msg: u32) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        uFlags: u_flags,
        uCallbackMessage: callback_msg,
        hIcon: icon,
        ..Default::default()
    }
}

fn add_icon(hwnd: HWND, app_name: &str, icon: HICON) -> bool {
    let mut data = build_tray_data(
        hwnd,
        NIF_MESSAGE | NIF_ICON | NIF_TIP,
        icon,
        WM_TRAY,
    );
    copy_wide_z(&mut data.szTip, app_name);
    // SAFETY: data la ban sao cuc bo da dien cbSize/hWnd; Shell_NotifyIconW doc dong bo
    // va khong giu con tro sau khi tra ve.
    unsafe { Shell_NotifyIconW(NIM_ADD, &data) != 0 }
}

fn modify_icon(hwnd: HWND, app_name: &str, icon: HICON) -> bool {
    let mut data = build_tray_data(hwnd, NIF_ICON | NIF_TIP, icon, 0);
    copy_wide_z(&mut data.szTip, app_name);
    // SAFETY: data hop le; hwnd la cua so cua luong khay; Shell_NotifyIconW doc dong bo.
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) != 0 }
}

fn delete_icon(hwnd: HWND) {
    let data = build_tray_data(hwnd, 0, std::ptr::null_mut(), 0);
    // SAFETY: hwnd con song; data hop le; NIM_DELETE chi go icon khoi khay.
    let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
}

fn send_balloon(hwnd: HWND, app_name: &str, text: &str) {
    let mut data = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        uFlags: NIF_INFO,
        ..Default::default()
    };
    copy_wide_z(&mut data.szInfo, text);
    copy_wide_z(&mut data.szInfoTitle, app_name);
    data.dwInfoFlags = NIIF_INFO;
    // SAFETY: data hop le; hwnd con song; Shell_NotifyIconW doc dong bo.
    let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
}

fn build_menu(items: &[TrayItem]) -> Option<HMENU> {
    // SAFETY: CreatePopupMenu khong tham so, tra HMENU moi hoac null.
    let menu = unsafe { CreatePopupMenu() };
    if menu.is_null() {
        return None;
    }
    for item in items {
        let ok = match &item.kind {
            TrayItemKind::Separator => {
                // SAFETY: menu hop le; MF_SEPARATOR khong dung uidnewitem/lpnewitem.
                unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null()) != 0 }
            }
            TrayItemKind::Action(action) => {
                let mut flags = MF_STRING;
                if item.checked {
                    flags |= MF_CHECKED;
                }
                if item.default {
                    flags |= MF_DEFAULT;
                }
                let label = wide_z(item.label);
                // SAFETY: menu hop le; label co ket thuc 0 va song trong suot cuoc goi;
                // AppendMenuW sao chep chuoi truoc khi tra ve.
                unsafe { AppendMenuW(menu, flags, action.command_id(), label.as_ptr()) != 0 }
            }
        };
        if !ok {
            // SAFETY: menu do CreatePopupMenu tao va chua bi huy.
            let _ = unsafe { DestroyMenu(menu) };
            return None;
        }
    }
    Some(menu)
}

/// Mo menu ngu canh tai con tro; chay callback tren luong rieng.
fn open_menu(ptr: *mut Ctx) {
    let hwnd = ctx_hwnd(ptr);
    let has_toggle = has_toggle_callback(ptr);
    let has_update = has_update_callback(ptr);
    let temp_running = clone_temp_running(ptr);
    let running = match &temp_running {
        Some(check) => quiet_bool(|| check()),
        None => false,
    };
    let items = menu_items(has_toggle, running, has_update);
    let Some(menu) = build_menu(&items) else {
        return;
    };
    // SAFETY: hwnd la cua so cua luong khay, con song.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    let mut pt = POINT { x: 0, y: 0 };
    // SAFETY: pt la bien cuc bo hop le; GetCursorPos ghi toa do con tro hien tai.
    let got_pos = unsafe { GetCursorPos(&mut pt) };
    let (x, y) = if got_pos != 0 { (pt.x, pt.y) } else { (0, 0) };
    let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
    // SAFETY: menu hop le; hwnd con song; prcrect null theo tai lieu; TrackPopupMenu
    // tra ve id muc duoc chon (TPM_RETURNCMD) hoac 0 neu huy.
    let selected = unsafe { TrackPopupMenu(menu, flags, x, y, 0, hwnd, std::ptr::null()) };
    // SAFETY: hwnd con song; menu chua bi huy. PostMessageW/ DestroyMenu an toan sau khi menu dong.
    unsafe {
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
    }
    if selected == 0 {
        return;
    }
    let Some(action) = action_for_command(selected as usize) else {
        return;
    };
    dispatch_action(ptr, action);
}

fn dispatch_action(ptr: *mut Ctx, action: TrayAction) {
    match action {
        TrayAction::Open => {
            let cb = clone_on_show(ptr);
            run_in_thread("AstryxTrayShow", cb);
        }
        TrayAction::ToggleTempLed => {
            if let Some(cb) = clone_on_toggle(ptr) {
                run_in_thread("AstryxTrayTemp", cb);
            }
        }
        TrayAction::CheckUpdate => {
            if let Some(cb) = clone_on_update(ptr) {
                run_in_thread("AstryxTrayUpdate", cb);
            }
        }
        TrayAction::Quit => {
            let cb = clone_on_quit(ptr);
            run_in_thread("AstryxTrayQuit", cb);
        }
    }
}

fn handle_tray_callback(ptr: *mut Ctx, lparam: LPARAM) {
    let event = (lparam as usize & 0xFFFF) as u32;
    if event == WM_LBUTTONDBLCLK {
        let cb = clone_on_show(ptr);
        run_in_thread("AstryxTrayShow", cb);
    } else if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
        open_menu(ptr);
    }
}

fn handle_taskbar_created(ptr: *mut Ctx) {
    let hwnd = ctx_hwnd(ptr);
    let app_name = ctx_app_name(ptr);
    let icon = ctx_icon(ptr);
    if icon.is_null() {
        return;
    }
    taskbar_reset(ptr);
    let added = add_icon(hwnd, &app_name, icon);
    mark_icon_added(ptr, added);
}

fn apply_theme(ptr: *mut Ctx, theme: TrayTheme) {
    if ctx_theme(ptr) == theme {
        return;
    }
    let asset_dir = ctx_asset_dir(ptr);
    let hwnd = ctx_hwnd(ptr);
    let app_name = ctx_app_name(ptr);
    let (new_icon, owned) = load_icon(&asset_dir, theme);
    if new_icon.is_null() {
        return;
    }
    if !modify_icon(hwnd, &app_name, new_icon) {
        if owned {
            destroy_icon(new_icon);
        }
        return;
    }
    let _ = set_theme_state(ptr, theme);
    let (old_icon, old_owned) = swap_icon(ptr, new_icon, owned);
    if old_owned {
        destroy_icon(old_icon);
    }
}

fn handle_job(ptr: *mut Ctx, job: Job) {
    match job {
        Job::Notify(text) => {
            let hwnd = ctx_hwnd(ptr);
            let app_name = ctx_app_name(ptr);
            send_balloon(hwnd, &app_name, &text);
        }
        Job::NotifyHidden => {
            if take_hidden_first(ptr) {
                let hwnd = ctx_hwnd(ptr);
                let app_name = ctx_app_name(ptr);
                send_balloon(hwnd, &app_name, HIDDEN_NOTIFY_TEXT);
            }
        }
        Job::SetTheme(theme) => apply_theme(ptr, theme),
        Job::Refresh => {
            // Menu duoc dung lai tu trang thai moi moi lan mo; khong can lam gi.
        }
        Job::Stop => {
            // SAFETY: PostQuitMessage chi dat WM_QUIT cho vong lap GetMessage cua luong hien tai.
            unsafe { PostQuitMessage(0) };
        }
    }
}

fn handle_jobs(ptr: *mut Ctx) {
    loop {
        let job = {
            let shared = ctx_shared(ptr);
            let mut queue = lock(&shared.queue);
            queue.pop_front()
        };
        let Some(job) = job else {
            break;
        };
        let is_stop = matches!(job, Job::Stop);
        handle_job(ptr, job);
        if is_stop {
            break;
        }
    }
}

/// WndProc cua cua so an. Khong duoc panic (unwinding qua FFI la abort).
/// Khong giu &Ctx/&mut Ctx qua cac cuoc goi Win32 hay callback; moi truy cap Ctx
/// deu qua con tro va borrow ngan (xem cac ham `ctx_*` / `clone_*`).
// SAFETY: chu ky WNDPROC do Windows quy dinh; chi duoc Windows goi tren luong tao cua so.
// Moi con tro Ctx doc qua GWLP_USERDATA deu con song tren luong nay.
unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = ctx_ptr(hwnd);
    if msg == WM_NCDESTROY {
        // Cua so bi huy (ke ca ngoai duong thong thuong): go userdata de khong con dung Ctx.
        // SAFETY: hwnd hop le trong WM_NCDESTROY; dat ve 0 an toan.
        let _ = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
        // SAFETY: DefWindowProcW xu ly not message cuoi cung.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    if !ptr.is_null() {
        match msg {
            WM_TRAY => {
                handle_tray_callback(ptr, lparam);
                return 0;
            }
            WM_TRAY_JOB => {
                handle_jobs(ptr);
                return 0;
            }
            WM_QUERYENDSESSION => return 1,
            WM_ENDSESSION => {
                if wparam != 0 {
                    let cb = clone_on_quit(ptr);
                    let done = ctx_shutdown_done(ptr);
                    // Chay duong thoat (gui tin cho vong giao dien) roi cho den khi
                    // cua so/thiet bi/server don xong, toi da 4 giay, truoc khi
                    // tra ve de Windows khong giet tien trinh som.
                    run_quit_and_wait(
                        || quiet_call(|| cb()),
                        &done,
                        ENDSESSION_WAIT,
                    );
                }
                return 0;
            }
            WM_DESTROY => {
                // SAFETY: chi ket thuc vong lap message cua luong khay hien tai.
                unsafe { PostQuitMessage(0) };
                return 0;
            }
            WM_CLOSE => return 0,
            _ => {
                let taskbar = ctx_taskbar_msg(ptr);
                if taskbar != 0 && msg == taskbar {
                    handle_taskbar_created(ptr);
                    return 0;
                }
            }
        }
    }
    // SAFETY: message khong do khay xu ly (hoac con tro Ctx chua san sang) -> mac dinh Windows.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

// --------------------------------------------------------------------------
// Luong khay
// --------------------------------------------------------------------------

/// Bao dam `Shared::finish` luon duoc goi khi luong khay ket thuc (ke ca khi unwind).
struct FinishGuard<'a>(&'a Shared);

impl Drop for FinishGuard<'_> {
    fn drop(&mut self) {
        self.0.finish();
    }
}

fn tray_thread(opts: TrayOptions, shared: Arc<Shared>, ready: mpsc::Sender<Result<(), String>>) {
    let _guard = FinishGuard(&shared);
    shared.set_tray_thread();
    let result = run_tray(opts, &shared, &ready);
    if let Err(msg) = result {
        // Chi gui Err khi chua gui Ok (run_tray chi tra Err truoc khi vao vong lap).
        let _ = ready.send(Err(msg));
    }
}

fn run_tray(
    opts: TrayOptions,
    shared: &Arc<Shared>,
    ready: &mpsc::Sender<Result<(), String>>,
) -> Result<(), String> {
    let TrayOptions {
        app_name,
        asset_dir,
        theme,
        callbacks,
        shutdown_done,
    } = opts;

    // SAFETY: GetModuleHandleW(null) lay module cua tien trinh hien tai; null neu loi.
    let hinstance = unsafe { GetModuleHandleW(std::ptr::null()) };
    if hinstance.is_null() {
        return Err("Khong lay duoc module handle".to_string());
    }

    let class_name = format!(
        "AstryxTrayWnd_{}_{}",
        std::process::id(),
        NEXT_CLASS.fetch_add(1, Ordering::Relaxed)
    );
    let class_wide = wide_z(&class_name);
    let window_title = wide_z("AstryxTray");
    let wc = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(tray_wnd_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinstance,
        hIcon: std::ptr::null_mut(),
        hCursor: std::ptr::null_mut(),
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: class_wide.as_ptr(),
    };
    // SAFETY: wc hop le trong suot cuoc goi; class_wide co ket thuc 0; RegisterClassW
    // sao chep ten lop truoc khi tra ve.
    let atom = unsafe { RegisterClassW(&wc) };
    if atom == 0 {
        return Err("RegisterClassW that bai".to_string());
    }

    // SAFETY: lop vua dang ky; class_wide/window_title song trong suot cuoc goi; khong co
    // lpParam nen WndProc chi nhan con tro Ctx sau khi ta dat GWLP_USERDATA.
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_wide.as_ptr(),
            window_title.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        // SAFETY: lop vua dang ky voi hinstance hop le.
        let _ = unsafe { UnregisterClassW(class_wide.as_ptr(), hinstance) };
        return Err("CreateWindowExW that bai".to_string());
    }

    let (icon, icon_owned) = load_icon(&asset_dir, theme);
    if icon.is_null() {
        // SAFETY: hwnd vua tao tren luong nay, chua co userdata.
        let _ = unsafe { DestroyWindow(hwnd) };
        // SAFETY: lop vua dang ky.
        let _ = unsafe { UnregisterClassW(class_wide.as_ptr(), hinstance) };
        return Err("Khong tai duoc icon khay".to_string());
    }

    let taskbar_name = wide_z("TaskbarCreated");
    // SAFETY: taskbar_name co ket thuc 0 va song trong suot cuoc goi; RegisterWindowMessageW
    // khong giu con tro sau khi tra ve.
    let taskbar_msg = unsafe { RegisterWindowMessageW(taskbar_name.as_ptr()) };

    // Them icon truoc khi gan userdata: neu Shell_NotifyIconW co gui message dong bo thi
    // WndProc thay con tro null va chi goi DefWindowProcW. Explorer chua san sang luc
    // dang nhap thi NIM_ADD co the that bai; van tiep tuc chay va them lai khi nhan
    // TaskbarCreated.
    let icon_added = add_icon(hwnd, &app_name, icon);
    let mut state = TrayState::new(theme);
    state.mark_icon_added(icon_added);
    let ctx = Box::new(Ctx {
        hwnd,
        app_name,
        asset_dir,
        state,
        icon,
        icon_owned,
        callbacks,
        taskbar_msg,
        shared: Arc::clone(shared),
        shutdown_done,
    });
    let ctx_raw: *mut Ctx = Box::as_ref(&ctx) as *const Ctx as *mut Ctx;
    // SAFETY: ctx song het vong lap; tu day chi WndProc tren luong nay doc con tro,
    // va chua co message nao duoc dispatch giua lenh nay va vong GetMessage.
    let _ = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, ctx_raw as isize) };
    shared.publish_hwnd(hwnd);
    let _ = ready.send(Ok(()));

    let mut msg = MSG::default();
    loop {
        // SAFETY: msg la bien cuc bo hop le; hwnd null = lay message cua luong hien tai.
        // GetMessageW tra 0 khi gap WM_QUIT, -1 khi loi.
        let got = unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) };
        if got <= 0 {
            break;
        }
        // SAFETY: msg da duoc GetMessageW dien; TranslateMessage/DispatchMessageW
        // xu ly message do (WndProc co the chay tren luong nay).
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    // Ket thuc: khong cho luong ngoai gui them message vao cua so sap huy.
    shared.hwnd.store(0, Ordering::SeqCst);
    // Go userdata truoc khi xoa icon/huy cua so de WndProc khong con cham Ctx.
    // SAFETY: hwnd con song truoc DestroyWindow; go userdata an toan.
    let _ = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
    delete_icon(hwnd);
    if ctx.icon_owned {
        destroy_icon(ctx.icon);
    }
    // SAFETY: hwnd la cua so cua luong nay, da go userdata; DestroyWindow gui WM_DESTROY/
    // WM_NCDESTROY nhung WndProc se khong dung Ctx (ptr null).
    let _ = unsafe { DestroyWindow(hwnd) };
    drop(ctx);
    // SAFETY: lop do chinh ta dang ky voi hinstance hop le.
    let _ = unsafe { UnregisterClassW(class_wide.as_ptr(), hinstance) };
    Ok(())
}

/// Khoi dong luong khay va tao cua so an. Tra ve khi icon da nam tren khay
/// (hoac tra Err neu khoi tao that bai).
pub fn spawn(opts: TrayOptions) -> Result<TrayHandle, String> {
    let shared = Arc::new(Shared::new());
    let thread_shared = Arc::clone(&shared);
    let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
    let builder = thread::Builder::new().name("AstryxTray".to_string());
    let handle = match builder.spawn(move || tray_thread(opts, thread_shared, ready_tx)) {
        Ok(handle) => handle,
        Err(err) => return Err(format!("Khong tao duoc luong khay: {err}")),
    };
    match ready_rx.recv_timeout(START_TIMEOUT) {
        Ok(Ok(())) => Ok(TrayHandle {
            shared,
            join: Mutex::new(Some(handle)),
        }),
        Ok(Err(msg)) => {
            let _ = handle.join();
            Err(msg)
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            shared.request_stop();
            let _ = shared.wait_done(STOP_TIMEOUT);
            Err("Het thoi gian khoi tao khay".to_string())
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            let _ = handle.join();
            Err("Luong khoi tao khay ket thuc bat thuong".to_string())
        }
    }
}
