//! Cua so WebView2 tren Windows dung `tao` + `wry` (`cfg(windows)`).
//! Vong doi cua so: an xuong khay (huy WebView2 neu `tray_release_ui`), mo lai
//! tao cua so moi o vi tri/co da nho, thoat theo dung thu tu nhu ban Python.
//! Phan quyet dinh nam trong `window_state` (thuan); file nay chi thuc thi.

#![cfg(windows)]

use crate::api::Backend;
use crate::app::{self, UpdateCheckFn};
use crate::backend::Controller;
use crate::bridge::{self, RpcId, Transport};
use crate::http::HttpServer;
use crate::mode::AppMode;
use crate::single;
use crate::tray::{theme_from_str, TrayTheme};
use crate::win::endsession::EndSessionHook;
use crate::win::system as win_system;
use crate::win::tray::{self as win_tray, TrayCallbacks, TrayHandle, TrayOptions};
use crate::win::window_geom;
use crate::window_scale;
use crate::window_state::{DoneLatch, Phase, UiCommand, WindowExit, WindowMachine};
use crate::{initial_bg_rgba, is_allowed_local_url};
use serde_json::json;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use tao::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::platform::windows::{IconExtWindows, WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Icon, Window, WindowBuilder, WindowId};
use wry::{
    MemoryUsageLevel, NewWindowResponse, PageLoadEvent, WebContext, WebView, WebViewBuilder,
    WebViewBuilderExtWindows, WebViewExtWindows,
};

pub struct WindowOptions {
    pub url: String,
    pub port: u16,
    pub asset_dir: PathBuf,
    pub skin: String,
    pub theme: String,
    pub sys_theme: String,
    pub debug: bool,
    /// `--tray`: khong tao WebView2 luc khoi dong (neu `tray_release_ui`).
    pub start_hidden: bool,
    /// Ban thu / ban day du (chon cong IPC).
    pub mode: AppMode,
    /// Ham "Kiểm tra cập nhật" (task 58 noi vao; None = khong lam gi).
    pub on_update_check: Option<UpdateCheckFn>,
}

#[derive(Clone)]
enum UiMsg {
    Show,
    Hide,
    Close,
    Quit,
    Notify(String),
    Theme(String),
    Scale(i32),
}

enum WindowAction {
    BeginDrag,
    Close,
    Hide,
    QuitApp,
}

enum UserEvent {
    EvalJs(String),
    WindowCmd { id: RpcId, action: WindowAction },
    Ui(UiMsg),
    WindowLoaded,
    /// Cap nhat gioi han min/max theo DPI/vung lam viec moi sau `WM_DPICHANGED`.
    ApplyLimits,
}

#[derive(Clone)]
struct UiControl {
    proxy: Arc<Mutex<EventLoopProxy<UserEvent>>>,
    exit: Arc<WindowExit>,
}

impl UiControl {
    fn new(proxy: EventLoopProxy<UserEvent>, exit: Arc<WindowExit>) -> Self {
        Self {
            proxy: Arc::new(Mutex::new(proxy)),
            exit,
        }
    }

    fn send(&self, msg: UiMsg) {
        let is_quit = matches!(msg, UiMsg::Quit);
        let post = || {
            let _ = self.clone_proxy().send_event(UserEvent::Ui(msg));
        };
        if is_quit {
            self.exit.request(post);
        } else {
            post();
        }
    }

    fn clone_proxy(&self) -> EventLoopProxy<UserEvent> {
        let g = match self.proxy.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        g.clone()
    }
}

/// Cac ham goi nguoc tu Controller/API vao cua so.
struct WindowHooks {
    ui: UiControl,
}

impl crate::backend::UiHooks for WindowHooks {
    fn on_show(&self) {
        self.ui.send(UiMsg::Show);
    }
    fn on_hide(&self) {
        self.ui.send(UiMsg::Hide);
    }
    fn on_quit(&self) {
        self.ui.send(UiMsg::Quit);
    }
    fn on_close(&self) {
        self.ui.send(UiMsg::Close);
    }
    fn on_notify(&self, msg: &str) {
        self.ui.send(UiMsg::Notify(msg.to_string()));
    }
    fn on_theme(&self, eff: &str) {
        self.ui.send(UiMsg::Theme(eff.to_string()));
    }
    fn on_ui_scale(&self, pct: i32) {
        self.ui.send(UiMsg::Scale(pct));
    }
}

struct WindowSession {
    webview: WebView,
    _context: WebContext,
    window: Window,
    hwnd: isize,
    /// Muc phong hien tai (100/125/150).
    scale: i32,
}

impl WindowSession {
    fn eval(&self, script: &str) {
        let _ = self.webview.evaluate_script(script);
    }

    fn resolve(&self, id: &RpcId, value: &serde_json::Value) {
        self.eval(&bridge::format_resolve_js(id, value));
    }

    fn id(&self) -> WindowId {
        self.window.id()
    }
}

struct AppState {
    opts: WindowOptions,
    backend: Arc<dyn Backend>,
    controller: Arc<Controller>,
    shutdown_backend: bool,
    session: Option<WindowSession>,
    machine: WindowMachine,
    tray: Option<TrayHandle>,
    single: Option<single::SingleInstance>,
    /// Chi tao luong RPC khi co cua so; nha khi huy WebView2 de khong giu 4 luong duoi khay.
    rpc_tx: Option<mpsc::Sender<bridge::RpcRequest>>,
    http: Option<HttpServer>,
    ui: UiControl,
}

impl AppState {
    fn sync_cfg(&mut self) {
        let cfg = self.backend.ui_cfg();
        self.machine.set_cfg(cfg);
    }

    fn ensure_rpc_tx(&mut self) -> mpsc::Sender<bridge::RpcRequest> {
        if let Some(tx) = &self.rpc_tx {
            return tx.clone();
        }
        let tx = spawn_backend_workers(Arc::clone(&self.backend), self.ui.clone_proxy(), 4);
        self.rpc_tx = Some(tx.clone());
        tx
    }

    fn release_rpc_workers(&mut self) {
        self.rpc_tx = None;
    }

    fn quit(&mut self, target: &EventLoopWindowTarget<UserEvent>) {
        let cmds = self.machine.quit(now_secs());
        apply_commands(self, target, cmds);
    }
}

fn now_secs() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

fn webview_data_dir() -> PathBuf {
    let base = env::var_os("LOCALAPPDATA")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("Astryx-rs").join("WebView2");
    let _ = fs::create_dir_all(&dir);
    dir
}

fn load_window_icon(asset_dir: &Path, light: bool) -> Option<Icon> {
    let primary = asset_dir.join(if light {
        "app_icon_light.ico"
    } else {
        "app_icon.ico"
    });
    if let Ok(icon) = Icon::from_path(&primary, None) {
        return Some(icon);
    }
    let fallback = asset_dir.join("app_icon.ico");
    Icon::from_path(&fallback, None).ok()
}

fn spawn_backend_workers(
    backend: Arc<dyn Backend>,
    proxy: EventLoopProxy<UserEvent>,
    n_workers: usize,
) -> mpsc::Sender<bridge::RpcRequest> {
    let (tx, rx) = mpsc::channel::<bridge::RpcRequest>();
    let rx = Arc::new(Mutex::new(rx));
    for i in 0..n_workers.max(2) {
        let rx_c = Arc::clone(&rx);
        let be = Arc::clone(&backend);
        let px = proxy.clone();
        let _ = thread::Builder::new()
            .name(format!("astryx-rpc-{i}"))
            .spawn(move || loop {
                let req = {
                    let Ok(guard) = rx_c.lock() else { break };
                    match guard.recv() {
                        Ok(r) => r,
                        Err(_) => break,
                    }
                };
                let script = match be.call(&req.method, &req.args) {
                    Ok(val) => bridge::format_resolve_js(&req.id, &val),
                    Err(err) => bridge::format_reject_js(&req.id, &err.name, &err.message),
                };
                if px.send_event(UserEvent::EvalJs(script)).is_err() {
                    break;
                }
            });
    }
    tx
}

/// Tao cua so + WebView2 moi.
fn make_session(
    target: &EventLoopWindowTarget<UserEvent>,
    opts: &WindowOptions,
    rpc_tx: &mpsc::Sender<bridge::RpcRequest>,
    proxy: &EventLoopProxy<UserEvent>,
    hidden: bool,
    geom: Option<[i32; 4]>,
    scale: i32,
) -> Result<WindowSession, String> {
    let eff = if opts.theme == "system" {
        opts.sys_theme.as_str()
    } else {
        opts.theme.as_str()
    };
    let is_light = eff == "light";
    let bg = initial_bg_rgba(&opts.skin, &opts.theme, &opts.sys_theme);
    let icon = load_window_icon(&opts.asset_dir, is_light);
    let scale = window_scale::norm_scale(scale);
    let geom_ok = matches!(geom, Some(g) if g[2] > 0 && g[3] > 0);
    // DPI + vung lam viec cua man chua `geom` da nho (man dich).
    let target_mon = if geom_ok {
        geom.and_then(window_geom::monitor_info_for_rect)
    } else {
        None
    };

    let mut builder = WindowBuilder::new()
        .with_title("Astryx")
        .with_inner_size(LogicalSize::new(1360.0_f64, 880.0_f64))
        .with_min_inner_size(LogicalSize::new(1060.0_f64, 700.0_f64))
        .with_decorations(false)
        .with_resizable(true)
        .with_maximizable(false)
        .with_undecorated_shadow(true)
        .with_background_color(bg)
        .with_window_icon(icon.clone())
        .with_taskbar_icon(icon)
        .with_visible(false);
    // Tao cua so ngay tren man dich de DPI cua cua so dung man dich tu dau,
    // khong bi WM_DPICHANGED cua tao ghi de khung da nho sau do.
    if let Some((_, work)) = target_mon {
        if work[2] > 0 && work[3] > 0 {
            builder = builder.with_position(PhysicalPosition::new(work[0], work[1]));
        }
    }
    let window = builder
        .build(target)
        .map_err(|e| format!("Khong tao duoc cua so: {e}"))?;

    let hwnd = window.hwnd();
    crate::backend::files::set_parent_hwnd(hwnd);
    // Khoi phuc/to tinh khung ban dau theo "Co giao dien" + DPI + vung lam viec
    // cua man dich (thay `win_guard.lock` cua ban Python).
    let cur_dpi = window_geom::dpi(hwnd);
    let cur_work = window_geom::work_area(hwnd).unwrap_or([0, 0, 0, 0]);
    let plan = window_scale::plan_open(scale, geom, cur_dpi, cur_work, target_mon);
    let frame = plan.frame;
    let frame_rect = frame.rect;
    set_size_limits(&window, frame.min, frame.max);
    window_geom::set_rect(hwnd, frame_rect);
    // `SetWindowPos` tren man dich co the kich `WM_DPICHANGED` ghi de khung;
    // doc lai mot lan, khac thi dat lai mot lan nua (khong lap vo han).
    if window_scale::needs_reapply(
        frame_rect,
        plan.dpi,
        window_geom::get_rect(hwnd),
        window_geom::dpi(hwnd),
        false,
    ) {
        set_size_limits(&window, frame.min, frame.max);
        window_geom::set_rect(hwnd, frame_rect);
    }

    let mut web_context = WebContext::new(Some(webview_data_dir()));
    let allowed_port = opts.port;
    let ipc_proxy = proxy.clone();
    let ipc_tx = rpc_tx.clone();
    let page_proxy = proxy.clone();

    let webview = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_url(&opts.url)
        .with_background_color(bg)
        .with_initialization_script(bridge::init_script(Transport::WebViewIpc))
        .with_initialization_script("window.__astryxNativeZoom = true;")
        .with_devtools(opts.debug)
        .with_default_context_menus(opts.debug)
        .with_browser_accelerator_keys(opts.debug)
        .with_hotkeys_zoom(false)
        .with_back_forward_navigation_gestures(false)
        .with_navigation_handler(move |target| is_allowed_local_url(&target, allowed_port))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_ipc_handler(move |req| {
            let body = req.into_body();
            let parsed = match bridge::parse_rpc_request(&body) {
                Ok(r) => r,
                Err(_) => return,
            };
            match parsed.method.as_str() {
                "win_begin_drag" => {
                    let _ = ipc_proxy.send_event(UserEvent::WindowCmd {
                        id: parsed.id,
                        action: WindowAction::BeginDrag,
                    });
                }
                "win_close" => {
                    let _ = ipc_proxy.send_event(UserEvent::WindowCmd {
                        id: parsed.id,
                        action: WindowAction::Close,
                    });
                }
                "hide_to_tray" => {
                    let _ = ipc_proxy.send_event(UserEvent::WindowCmd {
                        id: parsed.id,
                        action: WindowAction::Hide,
                    });
                }
                "quit_app" => {
                    let _ = ipc_proxy.send_event(UserEvent::WindowCmd {
                        id: parsed.id,
                        action: WindowAction::QuitApp,
                    });
                }
                _ => {
                    let _ = ipc_tx.send(parsed);
                }
            }
        })
        .with_on_page_load_handler(move |ev, _url| {
            if matches!(ev, PageLoadEvent::Finished) {
                let _ = page_proxy.send_event(UserEvent::WindowLoaded);
            }
        })
        .build(&window)
        .map_err(|e| format!("Khong khoi tao duoc WebView2: {e}"))?;
    // Phong goc bang zoom WebView2 (trang khong phong CSS khi co co).
    let _ = webview.zoom(scale as f64 / 100.0);

    if hidden {
        let _ = webview.evaluate_script("window.__astryxSetHidden && window.__astryxSetHidden(true)");
        let _ = webview.set_visible(false);
        let _ = webview.set_memory_usage_level(MemoryUsageLevel::Low);
    } else {
        let _ = webview.set_memory_usage_level(MemoryUsageLevel::Normal);
        let _ = webview.set_visible(true);
        window.set_visible(true);
        window_geom::bring_to_front(hwnd);
        window.set_focus();
        let _ = webview.evaluate_script("window.__astryxSetHidden && window.__astryxSetHidden(false)");
    }

    Ok(WindowSession {
        webview,
        _context: web_context,
        window,
        hwnd,
        scale,
    })
}

/// Cap nhat min/max inner size (pixel vat ly) de keo tay khong nho hon muc can thiet.
fn set_size_limits(window: &Window, min: [i32; 2], max: [i32; 2]) {
    let wmin = min[0].max(1) as u32;
    let hmin = min[1].max(1) as u32;
    let wmax = max[0].max(min[0]).max(1) as u32;
    let hmax = max[1].max(min[1]).max(1) as u32;
    window.set_min_inner_size(Some(PhysicalSize::new(wmin, hmin)));
    window.set_max_inner_size(Some(PhysicalSize::new(wmax, hmax)));
}

/// Cap nhat gioi han min/max theo DPI/vung lam viec hien tai; chi doi co khi
/// kich thuoc hien tai vuot gioi han moi (khong doi vi tri, khong ep ve vung lam viec).
fn refresh_limits(session: &mut WindowSession) {
    let dpi = window_geom::dpi(session.hwnd);
    let work = window_geom::work_area(session.hwnd).unwrap_or([0, 0, 0, 0]);
    let cur = session.window.inner_size();
    let res = window_scale::on_scale_factor_changed(
        session.scale,
        dpi,
        [cur.width, cur.height],
        work,
    );
    set_size_limits(&session.window, res.min, res.max);
    if res.inner != [cur.width, cur.height] {
        session
            .window
            .set_inner_size(PhysicalSize::new(res.inner[0], res.inner[1]));
    }
}

/// Xu ly yeu cau cap nhat gioi han dang cho: chi ap dung khi cua so binh thuong
/// (khong phong to / thu nho). Tra true neu van con cho.
fn poll_pending_limits(state: &mut AppState) -> bool {
    if !state.machine.limits_pending() {
        return false;
    }
    let normal = match state.session.as_ref() {
        Some(s) => window_geom::is_normal(s.hwnd),
        None => {
            state.machine.clear_limits();
            return false;
        }
    };
    if state.machine.take_limits_if_normal(normal) {
        if let Some(s) = state.session.as_mut() {
            refresh_limits(s);
        }
    }
    state.machine.limits_pending()
}

/// Doi "Co giao dien" khi cua so dang hien: doi khung + min/max + zoom WebView2.
/// Loi Win32 deu bi bo qua, khong lam sap app.
fn apply_scale(session: &mut WindowSession, pct: i32) {
    let pct = window_scale::norm_scale(pct);
    if pct == session.scale {
        return;
    }
    let dpi = window_geom::dpi(session.hwnd);
    let work = window_geom::work_area(session.hwnd).unwrap_or([0, 0, 0, 0]);
    if let Some(rect) = window_geom::get_rect(session.hwnd) {
        let res = window_scale::resize_for_scale(session.scale, pct, dpi, rect, work);
        set_size_limits(&session.window, res.min, res.max);
        window_geom::set_rect(session.hwnd, res.rect);
    }
    let _ = session.webview.zoom(pct as f64 / 100.0);
    session.scale = pct;
}

/// Hien lai cua so binh thuong: doi co neu can va luon kep vi tri/kich thuoc vao
/// gioi han + vung lam viec hien tai (nhu `apply_window_guard` cua Python).
fn show_session_rect(session: &mut WindowSession, pct: i32) {
    let pct = window_scale::norm_scale(pct);
    let dpi = window_geom::dpi(session.hwnd);
    let work = window_geom::work_area(session.hwnd).unwrap_or([0, 0, 0, 0]);
    if let Some(rect) = window_geom::get_rect(session.hwnd) {
        let res = window_scale::on_show(session.scale, pct, dpi, rect, work);
        set_size_limits(&session.window, res.min, res.max);
        if res.rect != rect {
            window_geom::set_rect(session.hwnd, res.rect);
        }
    }
    if pct != session.scale {
        let _ = session.webview.zoom(pct as f64 / 100.0);
        session.scale = pct;
    }
}

/// Thuc thi cac lenh cua may trang thai (theo thu tu).
fn apply_commands(
    state: &mut AppState,
    target: &EventLoopWindowTarget<UserEvent>,
    cmds: Vec<UiCommand>,
) {
    if cmds.is_empty() {
        return;
    }
    if state.machine.is_quitting() {
        let exit = Arc::clone(&state.ui.exit);
        exit.run(|| execute_commands(state, target, cmds));
    } else {
        execute_commands(state, target, cmds);
    }
}

fn execute_commands(
    state: &mut AppState,
    target: &EventLoopWindowTarget<UserEvent>,
    cmds: Vec<UiCommand>,
) {
    for cmd in cmds {
        match cmd {
            UiCommand::CreateWindow => {
                if state.session.is_none() {
                    let proxy = state.ui.clone_proxy();
                    let geom = state.controller.window_geom();
                    let scale = state.controller.ui_scale();
                    let rpc_tx = state.ensure_rpc_tx();
                    match make_session(
                        target,
                        &state.opts,
                        &rpc_tx,
                        &proxy,
                        false,
                        geom,
                        scale,
                    ) {
                        Ok(s) => {
                            state.session = Some(s);
                            state.controller.set_hidden(false);
                        }
                        Err(e) => {
                            state.release_rpc_workers();
                            state
                                .controller
                                .log_message(&format!("Giao diện: tạo cửa sổ lỗi: {e}"));
                            let next = state.machine.window_destroyed(now_secs());
                            apply_commands(state, target, next);
                        }
                    }
                }
            }
            UiCommand::ShowWindow => {
                let desired = state.controller.ui_scale();
                let normal = state
                    .session
                    .as_ref()
                    // Dang hien san thi giu nguyen khung, khong keo ve vung lam viec.
                    .map(|s| !s.window.is_visible() && window_geom::is_normal(s.hwnd))
                    .unwrap_or(false);
                if let Some(s) = &mut state.session {
                    let _ = s.webview.set_memory_usage_level(MemoryUsageLevel::Normal);
                    // Ap dung muc phong da luu neu no doi trong luc cua so an.
                    // Cua so binh thuong: luon kep lai theo vung lam viec hien tai.
                    // Cua so dang phong to/thu nho: giu hanh vi cu.
                    if normal {
                        show_session_rect(s, desired);
                    } else {
                        apply_scale(s, desired);
                    }
                    let _ = s.webview.set_visible(true);
                    s.window.set_visible(true);
                    window_geom::bring_to_front(s.hwnd);
                    s.window.set_focus();
                    s.eval("window.__astryxSetHidden && window.__astryxSetHidden(false)");
                }
                if normal {
                    state.machine.clear_limits();
                }
                state.controller.set_hidden(false);
            }
            UiCommand::HideWindow => {
                if let Some(s) = &state.session {
                    s.eval("window.__astryxSetHidden && window.__astryxSetHidden(true)");
                    let _ = s.webview.set_visible(false);
                    let _ = s.webview.set_memory_usage_level(MemoryUsageLevel::Low);
                    s.window.set_visible(false);
                }
                state.controller.set_hidden(true);
            }
            UiCommand::SendHidden => {
                if let Some(s) = &state.session {
                    s.eval("window.__astryxSetHidden && window.__astryxSetHidden(true)");
                }
            }
            UiCommand::DestroyWindow => {
                if let Some(s) = state.session.take() {
                    drop(s);
                }
                crate::backend::files::set_parent_hwnd(0);
                state.release_rpc_workers();
                state.controller.set_hidden(true);
                let next = state.machine.window_destroyed(now_secs());
                apply_commands(state, target, next);
            }
            UiCommand::ReloadWindow => {
                state
                    .controller
                    .log_message("Giao diện: trang chưa nạp sau 12 s — nạp lại.");
                if let Some(s) = &state.session {
                    let _ = s.webview.load_url(&state.opts.url);
                }
            }
            UiCommand::RememberWindow => {
                if let Some(s) = &state.session {
                    if let Some(r) = window_geom::get_rect(s.hwnd) {
                        state.controller.remember_window(r);
                    }
                }
            }
            UiCommand::NotifyHidden => {
                if let Some(t) = &state.tray {
                    t.notify_hidden();
                }
            }
            UiCommand::StopTray => {
                if let Some(t) = &state.tray {
                    // Khong cho luong khay: WM_ENDSESSION co the dang cho chinh
                    // duong thoat nay; icon se duoc go khi luong khay xu ly Stop.
                    t.stop_async();
                }
            }
            UiCommand::ReleasePort => {
                if let Some(s) = &state.single {
                    s.release();
                }
            }
            UiCommand::ShutdownBackend => {
                if state.shutdown_backend {
                    state.controller.shutdown();
                }
            }
            UiCommand::StopServer => {
                if let Some(mut h) = state.http.take() {
                    h.stop();
                }
            }
            UiCommand::TrimMemory => {
                // Don bo nho mot lan sau khi an/huy UI hoac boot khay da on dinh.
                let _ = win_system::trim_working_set();
            }
        }
    }
}

fn spawn_tray(
    opts: &WindowOptions,
    controller: &Arc<Controller>,
    ui: &UiControl,
    shutdown_done: Arc<DoneLatch>,
) -> Result<TrayHandle, String> {
    let ui_show = ui.clone();
    let ui_quit = ui.clone();
    let temp_ctrl = controller.clone();
    let temp_state = controller.clone();
    let update: UpdateCheckFn = match &opts.on_update_check {
        Some(f) => f.clone(),
        None => Arc::new(|| {}),
    };

    let callbacks = TrayCallbacks {
        on_show: Arc::new(move || ui_show.send(UiMsg::Show)),
        on_quit: Arc::new(move || ui_quit.send(UiMsg::Quit)),
        on_toggle_temp: Some(Arc::new(move || {
            let c = temp_ctrl.clone();
            let _ = thread::Builder::new()
                .name("TrayTemp".to_string())
                .spawn(move || {
                    let _ = c.vga_toggle_temp_led();
                });
        })),
        temp_running: Some(Arc::new(move || temp_state.temp_led_running())),
        on_update_check: Some(Arc::new(move || {
            let f = update.clone();
            let _ = thread::Builder::new()
                .name("TrayUpdate".to_string())
                .spawn(move || f());
        })),
    };

    let eff = if opts.theme == "system" {
        opts.sys_theme.as_str()
    } else {
        opts.theme.as_str()
    };
    let theme = match eff {
        "light" => TrayTheme::Light,
        _ => TrayTheme::Dark,
    };
    win_tray::spawn(TrayOptions {
        app_name: "Astryx".to_string(),
        asset_dir: opts.asset_dir.clone(),
        theme,
        callbacks,
        shutdown_done,
    })
}

/// Chay giao dien cua so + khay + mot phien ban cho den khi thoat.
/// `start_backend`: goi `controller.start()` sau khi chiem duoc cong IPC.
/// `shutdown_backend`: goi `controller.shutdown()` trong duong thoat.
pub fn run(
    opts: WindowOptions,
    backend: Arc<dyn Backend>,
    controller: Arc<Controller>,
    start_backend: bool,
    shutdown_backend: bool,
    http: HttpServer,
    single: single::SingleInstance,
) -> Result<(), String> {
    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let exit = Arc::new(WindowExit::default());
    let hook = EndSessionHook::install(Arc::clone(&exit), {
        let proxy = proxy.clone();
        move || {
            let _ = proxy.send_event(UserEvent::Ui(UiMsg::Quit));
        }
    });
    // Tao chua co handler trong luc khoi tao khay/backend/WebView2.
    let starting = hook.as_ref().map(EndSessionHook::enter);
    if hook.is_none() {
        controller.log_message("Không cài được xử lý đăng xuất cho cửa sổ sự kiện tao.");
    }
    let ui = UiControl::new(proxy, Arc::clone(&exit));

    // Hai cho noi: tin show/quit tu instance khac va request_quit noi bo.
    {
        let ui_show = ui.clone();
        app::install_show_trigger(Arc::new(move || ui_show.send(UiMsg::Show)));
        let ui_quit = ui.clone();
        app::install_quit_trigger(Arc::new(move || ui_quit.send(UiMsg::Quit)));
    }

    controller.set_ui_hooks(Arc::new(WindowHooks { ui: ui.clone() }));
    controller.set_hidden(opts.start_hidden);

    let tray = match spawn_tray(&opts, &controller, &ui, exit.latch()) {
        Ok(t) => Some(t),
        Err(e) => {
            controller.log_message(&format!("Khay hệ thống lỗi: {e}"));
            None
        }
    };

    if start_backend {
        controller.start();
    }

    let ui_cfg = backend.ui_cfg();
    let mut state = AppState {
        opts,
        backend,
        controller: controller.clone(),
        shutdown_backend,
        session: None,
        machine: WindowMachine::new(ui_cfg),
        tray,
        single: Some(single),
        rpc_tx: None,
        http: Some(http),
        ui,
    };

    // Cua so ban dau (--tray + tray_release_ui thi khong tao).
    let initial_cmds = state
        .machine
        .initial_at(state.opts.start_hidden, now_secs());
    if initial_cmds.iter().any(|c| *c == UiCommand::CreateWindow) {
        let hidden = state.opts.start_hidden;
        let geom = state.controller.window_geom();
        let scale = state.controller.ui_scale();
        let proxy = state.ui.clone_proxy();
        let rpc_tx = state.ensure_rpc_tx();
        match make_session(
            &event_loop,
            &state.opts,
            &rpc_tx,
            &proxy,
            hidden,
            geom,
            scale,
        ) {
            Ok(s) => {
                state.session = Some(s);
            }
            Err(e) => {
                state.release_rpc_workers();
                state
                    .controller
                    .log_message(&format!("Giao diện: tạo cửa sổ lỗi: {e}"));
                state.quit(&event_loop);
                app::clear_show_trigger();
                app::clear_quit_trigger();
                return Err(e);
            }
        }
    }

    drop(starting);
    let exit_code = event_loop.run_return(|event, target, control_flow| {
        let _busy = hook.as_ref().map(EndSessionHook::enter);
        match event {
            Event::LoopDestroyed => {
                if !state.machine.is_quitting() {
                    state.quit(target);
                }
                return;
            }
            Event::NewEvents(_) => {
                let cmds = state.machine.tick(now_secs());
                if !cmds.is_empty() {
                    apply_commands(&mut state, target, cmds);
                }
                poll_pending_limits(&mut state);
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                window_id,
                ..
            } => {
                let current = state.session.as_ref().map(|s| s.id());
                if current == Some(window_id) {
                    state.sync_cfg();
                    let cmds = state.machine.close(now_secs());
                    apply_commands(&mut state, target, cmds);
                }
            }
            Event::WindowEvent {
                event: WindowEvent::ScaleFactorChanged { .. },
                window_id,
                ..
            } => {
                let current = state.session.as_ref().map(|s| s.id());
                if current == Some(window_id) {
                    // Khong sua gioi han/co trong callback WM_DPICHANGED (Win11 bo qua
                    // thay doi co, tao con xoa co MAXIMIZED); lam o user event sau do,
                    // va chi khi cua so binh thuong.
                    state.machine.request_limits();
                    let _ = state.ui.clone_proxy().send_event(UserEvent::ApplyLimits);
                }
            }
            Event::UserEvent(ev) => match ev {
                UserEvent::WindowLoaded => {
                    let cmds = state.machine.window_loaded();
                    apply_commands(&mut state, target, cmds);
                }
                UserEvent::ApplyLimits => {
                    poll_pending_limits(&mut state);
                }
                UserEvent::EvalJs(script) => {
                    if let Some(s) = &state.session {
                        s.eval(&script);
                    }
                }
                UserEvent::WindowCmd { id, action } => {
                    match action {
                        WindowAction::BeginDrag => {
                            let ok = state
                                .session
                                .as_ref()
                                .map(|s| window_geom::begin_drag(s.hwnd))
                                .unwrap_or(false);
                            if let Some(s) = &state.session {
                                s.resolve(&id, &json!({"ok": ok}));
                            }
                        }
                        WindowAction::Close => {
                            state.sync_cfg();
                            if let Some(s) = &state.session {
                                s.resolve(&id, &json!({"ok": true}));
                            }
                            let cmds = state.machine.close(now_secs());
                            apply_commands(&mut state, target, cmds);
                        }
                        WindowAction::Hide => {
                            state.sync_cfg();
                            if let Some(s) = &state.session {
                                s.resolve(&id, &json!({"ok": true}));
                            }
                            let cmds = state.machine.hide(now_secs());
                            apply_commands(&mut state, target, cmds);
                        }
                        WindowAction::QuitApp => {
                            if let Some(s) = &state.session {
                                s.resolve(&id, &json!({"ok": true}));
                            }
                            state.quit(target);
                        }
                    }
                }
                UserEvent::Ui(msg) => {
                    match msg {
                        UiMsg::Show => {
                            state.sync_cfg();
                            let cmds = state.machine.show(now_secs());
                            apply_commands(&mut state, target, cmds);
                        }
                        UiMsg::Hide => {
                            state.sync_cfg();
                            let cmds = state.machine.hide(now_secs());
                            apply_commands(&mut state, target, cmds);
                        }
                        UiMsg::Close => {
                            state.sync_cfg();
                            let cmds = state.machine.close(now_secs());
                            apply_commands(&mut state, target, cmds);
                        }
                        UiMsg::Quit => {
                            state.quit(target);
                        }
                        UiMsg::Notify(msg) => {
                            if let Some(t) = &state.tray {
                                t.notify(&msg);
                            }
                        }
                        UiMsg::Theme(eff) => {
                            if let Some(t) = &state.tray {
                                t.set_theme(theme_from_str(&eff));
                            }
                        }
                        UiMsg::Scale(pct) => {
                            // Cua so dang an/da huy: chi luu o backend, lan mo sau ap dung.
                            if state.machine.phase() == Phase::Visible {
                                if let Some(s) = state.session.as_mut() {
                                    apply_scale(s, pct);
                                }
                            }
                        }
                    }
                }
            },
            _ => {}
        }
        let now = now_secs();
        let retry_deadline = if state.machine.limits_pending() {
            Some(now + 0.1)
        } else {
            None
        };
        let deadline = match (state.machine.next_deadline(), retry_deadline) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        if state.machine.is_quitting() {
            *control_flow = ControlFlow::Exit;
        } else if let Some(deadline) = deadline {
            let rem = (deadline - now).max(0.01);
            *control_flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_secs_f64(rem));
        } else {
            *control_flow = ControlFlow::Wait;
        }
    });

    app::clear_show_trigger();
    app::clear_quit_trigger();
    if exit_code == 0 {
        Ok(())
    } else {
        Err(format!("Vong su kien ket thuc voi ma {exit_code}"))
    }
}
