//! Backend that cua ban Rust: `Controller` thuc hien trait `Backend` cua `api.rs`.
//! Phan 1: khoi tao, cau hinh, nhat ky, vong lap doc so lieu, bootstrap/telemetry,
//! thiet lap giao dien, nuoc, RAM/SSD chi doc, kiem xung dot, FPS.
//! Cau hinh Rust nam rieng voi `%APPDATA%/RogLcdStudio` cua ban Python.

pub mod aquasuite;
pub mod aqua_autostop;
pub mod drafts;
pub mod devices;
pub mod files;
pub mod fps;
pub mod led_fan;
pub mod previews;
pub mod psutil;
pub mod sensor_merge;
pub mod source;
pub mod system;
pub mod telemetry;
pub mod turzx;
pub mod ui;
pub(crate) mod vga_ctl;

#[cfg(windows)]
pub mod win_source;

use crate::api::{ApiError, Backend};
use crate::mode::AppMode;
use crate::window_state::UiCfg;
use astryx_core::config::{self, Store};
use astryx_core::{hub, sysinfo};
use serde_json::{json, Map, Value};
use source::LiveSource;
use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// So dong nhat ky giu trong RAM.
pub const MAX_LOGS: usize = 160;
/// Thoi gian cache nhiet CPU/RAM con hop le (giay), giong `TEMP_CACHE_TTL`.
pub const TEMP_CACHE_TTL: f64 = 15.0;
/// Cac phong cach giao dien hop le.
pub const UI_SKINS: [&str; 4] = ["rog", "glacial", "astral", "classic"];
/// Che do man hinh chinh "Thong so truc tiep".
pub const MODE_HWMON: i64 = 4;
/// Che do man hinh chinh "Anh cua ban".
pub const MODE_SLOT: i64 = 2;

pub const VIRTUAL_CPU: &str = "[Tổng hợp] CPU Package (Tctl/Tdie)";
pub const VIRTUAL_RAM: &str = "[Tổng hợp] RAM nóng nhất (SPD Hub)";
pub const VIRTUAL_WATER: &str = "[Tổng hợp] Nhiệt nước làm mát";
pub const VIRTUAL_FPS: &str = "[Tổng hợp] FPS (game đang chạy)";

/// Ten cac phuong thuc API chua lam (tra loi `ApiError` "Bản Rust chưa làm phần này").
/// Task sau se lay ten ra khoi bang nay va viet that.
pub const NOT_YET: &[&str] = &[];

/// Cac ham giao dien goi nguoc vao cua so/khay (Python: on_show_cb, on_hide_cb,
/// on_quit_cb, on_notify_cb, on_theme_cb). Khong co hook thi Controller tu xu ly
/// (giu hanh vi cho `--serve` va test).
pub trait UiHooks: Send + Sync {
    fn on_show(&self) {}
    fn on_hide(&self) {}
    fn on_quit(&self) {}
    fn on_close(&self) {}
    fn on_notify(&self, _msg: &str) {}
    fn on_theme(&self, _eff: &str) {}
    /// Doi "Co giao dien" (100/125/150) de cua so doi khung + phong.
    fn on_ui_scale(&self, _pct: i32) {}
}

/// Ten cac phuong thuc API da lam that.
pub const IMPLEMENTED: &[&str] = &[
    "bootstrap",
    "rig_info",
    "poll",
    "win_begin_drag",
    "win_close",
    "hide_to_tray",
    "quit_app",
    "set_ui_theme",
    "set_ui_skin",
    "set_ui_scale",
    "set_autostart",
    "notify_theme",
    "set_close_to_tray",
    "get_logs",
    "led_temp_defaults",
    "led_presets",
    "led_apply_preset",
    "mb_led_save",
    "mb_led_apply",
    "mb_led_all_off",
    "mb_led_identify",
    "mb_led_detect",
    "ram_led_info",
    "ram_led_save",
    "water_info",
    "water_save",
    "water_default_curve",
    "ssd_watch",
    "ui_state",
    "ssd_save",
    "ssd_apply",
    "mb_lcd_set_draft",
    "mb_lcd_pick_image",
    "mb_fan_apply_preset",
    "mb_fan_restore_all",
    "mb_fan_save",
    "mb_fan_apply_all",
    "mb_fan_identify",
    "mb_fan_redetect",
    "rescan_all",
    "mb_lcd_apply",
    "mb_lcd_scan_sensors",
    "mb_lcd_upload_image",
    "mb_lcd_delete_slot",
    "mb_lcd_clear_slots",
    "aqua_info",
    "aqua_set_channel",
    "aqua_set_light",
    "aqua_set_rgb",
    "aqua_restore",
    "aqua_stop_suite",
    "vga_lcd_save",
    "vga_lcd_set_mode",
    "vga_lcd_power",
    "vga_lcd_apply_dash",
    "vga_lcd_set_feed",
    "vga_lcd_apply_carousel",
    "vga_lcd_pick_file",
    "vga_lcd_upload",
    "vga_lcd_save_flash",
    "vga_lcd_recover",
    "vga_led_save",
    "vga_led_apply",
    "vga_led_all_off",
    "vga_led_identify",
    "vga_ctl_info",
    "vga_ctl_save",
    "turzx_info",
    "turzx_save",
    "turzx_preview",
    "turzx_sources",
    "turzx_widget_types",
    "turzx_templates",
    "turzx_add_layout",
    "turzx_delete_layout",
    "turzx_duplicate_layout",
    "turzx_pick_file",
    "update_info",
    "update_check",
    "update_download",
    "update_cancel",
    "update_install",
    "update_set_auto",
    "update_skip",
    "turzx_apply",
];

/// Tuy chon tiem cho OTA (test): None = mac dinh Python (WinHTTP, CreateProcessW,
/// `app::request_quit`, dong ho he thong, thu muc `updates_dir`).
#[derive(Clone, Default)]
pub struct OtaOverrides {
    pub http: Option<Arc<dyn crate::ota::HttpClient>>,
    pub launcher: Option<Arc<crate::ota::updater::LauncherFn>>,
    pub quit: Option<Arc<crate::ota::updater::QuitFn>>,
    pub clock: Option<Arc<crate::ota::updater::ClockFn>>,
    pub dir_fn: Option<Arc<crate::ota::updater::DirFn>>,
    pub auto_delay: Option<Duration>,
    pub check_interval: Option<Duration>,
    pub quit_delay: Option<f64>,
}

impl std::fmt::Debug for OtaOverrides {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OtaOverrides")
            .field("http", &self.http.as_ref().map(|_| "<HttpClient>"))
            .field("launcher", &self.launcher.as_ref().map(|_| "<launcher>"))
            .field("quit", &self.quit.as_ref().map(|_| "<quit>"))
            .field("clock", &self.clock.as_ref().map(|_| "<clock>"))
            .field("dir_fn", &self.dir_fn.as_ref().map(|_| "<dir_fn>"))
            .field("auto_delay", &self.auto_delay)
            .field("check_interval", &self.check_interval)
            .field("quit_delay", &self.quit_delay)
            .finish()
    }
}

/// Tuy chon khoi tao Controller (duong dan deu truyen vao duoc de test).
#[derive(Clone, Debug)]
pub struct ControllerOptions {
    /// Thu muc chua `web/`, `assets/`, `VERSION`, `turzx/`.
    pub root: PathBuf,
    /// Thu muc du lieu rieng (`%APPDATA%/Astryx-rs`).
    pub data_dir: PathBuf,
    /// Cau hinh Python cu, chi doc mot lan neu chua co cau hinh rieng.
    pub legacy_config: Option<PathBuf>,
    /// File nhat ky (None = chi giu trong RAM).
    pub log_file: Option<PathBuf>,
    /// So phien ban; rong thi doc tu `<root>/VERSION`.
    pub version: String,
    /// Ten ung dung trong bootstrap.
    pub app_name: String,
    /// Ban thu / ban day du (ho tro `set_autostart`, ...).
    pub mode: AppMode,
    /// Tiem HTTP/launcher/quit/dong ho/thu muc tai cho OTA (test).
    pub ota: OtaOverrides,
}

impl ControllerOptions {
    pub fn new(root: impl Into<PathBuf>, data_dir: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let data_dir = data_dir.into();
        let log_file = Some(data_dir.join("astryx.log"));
        Self {
            root,
            data_dir,
            legacy_config: system::default_legacy_config(),
            log_file,
            version: String::new(),
            app_name: "Astryx".to_string(),
            mode: AppMode::Trial,
            ota: OtaOverrides::default(),
        }
    }

    pub fn with_mode(mut self, mode: AppMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn with_data_dir(mut self, data_dir: impl Into<PathBuf>) -> Self {
        self.data_dir = data_dir.into();
        self.log_file = Some(self.data_dir.join("astryx.log"));
        self
    }

    pub fn with_legacy_config(mut self, legacy: Option<PathBuf>) -> Self {
        self.legacy_config = legacy;
        self
    }

    pub fn with_ota(mut self, ota: OtaOverrides) -> Self {
        self.ota = ota;
        self
    }

    pub fn version_or_read(&self) -> String {
        if self.version.is_empty() {
            system::read_version(&self.root)
        } else {
            self.version.clone()
        }
    }
}

/// Boc `Store` de biet cau hinh da bi sua chua: moi truy cap `&mut Store`
/// (moi duong ghi cfg/applied) tang `revision`; doc (`&Store`) khong doi.
pub(crate) struct VersionedStore {
    inner: Store,
    rev: u64,
}

impl VersionedStore {
    pub(crate) fn new(inner: Store) -> VersionedStore {
        VersionedStore { inner, rev: 0 }
    }

    /// So hieu phien ban cau hinh, tang moi lan `Store` bi muon lam &mut.
    pub(crate) fn revision(&self) -> u64 {
        self.rev
    }
}

impl std::ops::Deref for VersionedStore {
    type Target = Store;
    fn deref(&self) -> &Store {
        &self.inner
    }
}

impl std::ops::DerefMut for VersionedStore {
    fn deref_mut(&mut self) -> &mut Store {
        self.rev = self.rev.wrapping_add(1);
        &mut self.inner
    }
}

/// Trang thai noi bo cua Controller (sau mot Mutex).
pub(crate) struct Inner {
    pub store: VersionedStore,
    /// Trang thai cho cac ham logic trong `astryx_core::hub` (cung dang voi parity).
    pub hub: Value,
    pub rig: Value,
    pub rig_manual: Value,
    pub board_meta: Value,
    pub logs: VecDeque<String>,
    pub log_file: Option<PathBuf>,
    pub data_dir: PathBuf,
    pub app_name: String,
    pub version: String,
    pub ui_view: (String, String),
    pub hidden: bool,
    pub ssd_watch: bool,
    pub ssd_on: Option<bool>,
    pub ssd_alerted: BTreeMap<String, bool>,
    pub ram_on: Option<bool>,
    pub ram_procs: Vec<Value>,
    pub ram_procs_ts: f64,
    pub mb_draft: Value,
    pub lcd_open: bool,
    pub aura_open: bool,
    pub fan_open: bool,
    pub dl_warned: bool,
    pub diag_done: bool,
    pub t_start: f64,
    pub quitting: bool,
    /// Gia tri `_vga_draft_override` cua ban goc (chi la trang thai UI).
    pub vga_override: Value,
    /// Lich su cho do thi TURZX (giong `TurzxRunner.history`, cap nhat moi vong doc).
    pub history: astryx_core::history::History,
    /// Trang thai rieng cua DataFeed (`prev_net`, `prev_disk`, `applied`).
    pub feed_state: Value,
    /// Cac ham goi nguoc cua cua so/khay (None = chua co giao dien).
    pub hooks: Option<Arc<dyn UiHooks>>,
}

/// Cua cho cac vong lap nen: dong ngay khi shutdown.
struct Gate {
    stopped: Mutex<bool>,
    cv: Condvar,
}

impl Gate {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            stopped: Mutex::new(false),
            cv: Condvar::new(),
        })
    }

    fn stop(&self) {
        let mut g = lock_mutex(&self.stopped);
        *g = true;
        self.cv.notify_all();
    }

    fn is_stopped(&self) -> bool {
        *lock_mutex(&self.stopped)
    }

    /// Cho toi `dur` giay; tra `true` neu da bi dung.
    fn wait(&self, dur: Duration) -> bool {
        let deadline = Instant::now() + dur;
        let mut g = lock_mutex(&self.stopped);
        while !*g {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let (next, _) = match self.cv.wait_timeout(g, deadline - now) {
                Ok(v) => v,
                Err(p) => p.into_inner(),
            };
            g = next;
        }
        *g
    }
}

fn lock_mutex<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    match m.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

/// Backend that: doc cam bien/NVML/he thong qua `LiveSource`, giu cau hinh va telemetry.
pub struct Controller {
    pub(crate) opts: Arc<ControllerOptions>,
    pub(crate) inner: Arc<Mutex<Inner>>,
    pub(crate) source: Arc<dyn LiveSource>,
    /// Thiet bi that (chi co khi Controller duoc tao voi `DeviceSet` da gan).
    pub(crate) devices: Option<Arc<devices::Devices>>,
    /// Tham chieu yeu toi chinh Controller (cho luong nen mo lai).
    pub(crate) this: OnceLock<Weak<Controller>>,
    gate: Arc<Gate>,
    threads: Mutex<Vec<JoinHandle<()>>>,
    started: AtomicBool,
    shutdown_done: AtomicBool,
    /// Bo chon tep (Windows: GetOpenFileNameW; test: gia).
    pub(crate) picker: Mutex<Arc<dyn files::FilePicker>>,
    /// Mot Renderer TURZX dung lai (co bo dem), khong giu khoa `inner` khi ve.
    pub(crate) renderer: Mutex<Option<astryx_render::turzx::Renderer>>,
    /// May cap nhat OTA (duoc tao ngay sau Controller de callback giu Weak).
    updater: OnceLock<Arc<crate::ota::Updater>>,
    vga: Arc<Mutex<vga_ctl::Control>>,
    config_save: Mutex<()>,
    /// Khoa chung cho nut "Tắt aquasuite" va luong tu tat aquasuite.
    aqua_stop_lock: Mutex<()>,
}

impl Controller {
    /// Tao controller that voi nguon so lieu mac dinh (`%APPDATA%/Astryx-rs`).
    pub fn new(root: impl Into<PathBuf>, source: Arc<dyn LiveSource>) -> Result<Arc<Self>, ApiError> {
        let opts = ControllerOptions::new(root, system::default_data_dir());
        Self::with_source(opts, source)
    }

    /// Tao controller voi nguon so lieu va tuy chon truyen vao (de test).
    pub fn with_source(
        opts: ControllerOptions,
        source: Arc<dyn LiveSource>,
    ) -> Result<Arc<Self>, ApiError> {
        Self::with_devices_inner(opts, source, devices::DeviceSet::none())
    }

    /// Tao controller voi tap thiet bi (bus HID, bus bulk, dong ho, khoa ghi).
    pub fn with_devices(
        opts: ControllerOptions,
        source: Arc<dyn LiveSource>,
        devices: devices::DeviceSet,
    ) -> Result<Arc<Self>, ApiError> {
        Self::with_devices_inner(opts, source, devices)
    }

    fn with_devices_inner(
        opts: ControllerOptions,
        source: Arc<dyn LiveSource>,
        device_set: devices::DeviceSet,
    ) -> Result<Arc<Self>, ApiError> {
        let version = opts.version_or_read();
        let mut store = system::load_store(&opts.data_dir, opts.legacy_config.as_deref())
            .map_err(|e| ApiError::new("OSError", e))?;
        let vga_cfg = vga_ctl::merge_config(&store.cfg["vga"], None);
        store.cfg["vga"] = vga_cfg.clone();
        if let Some(applied) = store.applied.as_object_mut() {
            applied.insert("vga".to_string(), vga_cfg);
        }
        let vga = vga_ctl::Control::new(device_set.gate.clone(), device_set.attached);
        let _ = fs::create_dir_all(&opts.data_dir);
        let assets = opts.root.join("assets");
        let rig_manual = config::load_rig(&assets);
        let board_meta = config::load_board_meta(&assets);
        let rig_auto = store
            .cfg
            .get("rig_auto")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let mut rig = rig_manual.clone();
        if rig_auto {
            if let Some(cached) = system::load_sysinfo_cache(&opts.data_dir) {
                let built = sysinfo::build_rig(&rig_manual, &cached);
                if built.is_object() {
                    rig = built;
                }
            }
        }
        let mb_draft = initial_mb_draft(&store.cfg);
        let history = astryx_core::history::History::new(600.0, 1.0)
            .map_err(|e| ApiError::new(e.kind, e.msg))?;

        let mono = source.mono();
        let mut hub = initial_hub();
        hub["applied"] = store.applied.clone();
        hub["cfg"] = store.cfg.clone();
        hub["leak_snap"] = source.leak_snapshot();
        hub["d5_snap"] = source.d5_snapshot();
        hub["turzx"] = source.turzx_info();
        hub["turzx_info"] = source.turzx_info();
        hub["sys_theme"] = Value::String(source.system_theme());

        let inner = Arc::new(Mutex::new(Inner {
            store: VersionedStore::new(store),
            hub,
            rig,
            rig_manual,
            board_meta,
            logs: VecDeque::new(),
            log_file: opts.log_file.clone(),
            data_dir: opts.data_dir.clone(),
            app_name: opts.app_name.clone(),
            version,
            ui_view: ("home".to_string(), String::new()),
            hidden: false,
            ssd_watch: false,
            ssd_on: None,
            ssd_alerted: BTreeMap::new(),
            ram_on: None,
            ram_procs: Vec::new(),
            ram_procs_ts: 0.0,
            mb_draft,
            lcd_open: false,
            aura_open: false,
            fan_open: false,
            dl_warned: false,
            diag_done: false,
            t_start: mono,
            quitting: false,
            vga_override: Value::Null,
            history,
            feed_state: json!({"prev_net": null, "prev_disk": null, "applied": null}),
            hooks: None,
        }));

        let mut devices_opt: Option<Arc<devices::Devices>> = None;
        let source_final: Arc<dyn LiveSource> = if device_set.attached {
            let tz = source.tz_offset_secs();
            let devs = devices::Devices::new(
                device_set,
                Arc::clone(&inner),
                opts.root.clone(),
                opts.data_dir.clone(),
                tz,
            );
            let wrapped = Arc::new(devices::DeviceSource::new(
                Arc::clone(&source),
                Arc::downgrade(&devs),
            )) as Arc<dyn LiveSource>;
            devs.ensure_turzx(Arc::clone(&wrapped));
            devs.attach_source(Arc::clone(&wrapped));
            devices_opt = Some(devs);
            wrapped
        } else {
            source
        };
        if devices_opt.is_none() {
            let mut g = lock_mutex(&inner);
            if g.quitting {
                return Err(ApiError::new("RuntimeError", "Controller đã dừng"));
            }
            let ti = source_final.turzx_info();
            g.hub["turzx"] = ti.clone();
            g.hub["turzx_info"] = ti;
            g.hub["leak_snap"] = source_final.leak_snapshot();
            g.hub["d5_snap"] = source_final.d5_snapshot();
        }
        let ctrl = Arc::new(Self {
            opts: Arc::new(opts),
            inner,
            source: source_final,
            devices: devices_opt,
            this: OnceLock::new(),
            gate: Gate::new(),
            threads: Mutex::new(Vec::new()),
            started: AtomicBool::new(false),
            shutdown_done: AtomicBool::new(false),
            picker: Mutex::new(files::default_picker()),
            renderer: Mutex::new(None),
            updater: OnceLock::new(),
            vga: Arc::new(Mutex::new(vga)),
            config_save: Mutex::new(()),
            aqua_stop_lock: Mutex::new(()),
        });
        let _ = ctrl.this.set(Arc::downgrade(&ctrl));
        Self::init_updater(&ctrl);
        Ok(ctrl)
    }

    /// Tao `Updater` cua Controller: cau hinh rieng cua updater la ban sao cfg,
    /// moi lan doi thi chep nguoc `cfg["update"]` vao store (giu nguyen khoa khac)
    /// roi moi ghi file, KHONG giu khoa `inner` khi ghi/thong bao/thoat.
    fn init_updater(ctrl: &Arc<Self>) {
        let (cfg, version) = {
            let g = ctrl.lock();
            (g.store.cfg.clone(), g.version.clone())
        };
        let weak = Arc::downgrade(ctrl);
        let ota = ctrl.opts.ota.clone();
        let mut opts = crate::ota::UpdaterOptions::default();
        if let Some(d) = ota.quit_delay {
            opts.quit_delay = d;
        }
        if let Some(d) = ota.auto_delay {
            opts.auto_delay = d;
        }
        if let Some(d) = ota.check_interval {
            opts.check_interval = d;
        }
        opts.launcher = ota.launcher.clone();
        opts.http = ota.http.clone();
        opts.dir_fn = ota.dir_fn.clone();
        opts.clock = ota.clock.clone();

        let weak_save = weak.clone();
        opts.save_cfg = Some(Arc::new(
            move |new_cfg: &Value| -> Result<(), String> {
                let c = weak_save
                    .upgrade()
                    .ok_or_else(|| "Controller đã dừng".to_string())?;
                // Updater tuan tu hoa tu luc chup cfg. O day lay config_save
                // truoc inner, cung thu tu voi cac duong luu cfg khac.
                let _save = lock_mutex(&c.config_save);
                let (store, data_dir) = {
                    let mut g = c.lock();
                    if let Some(u) = new_cfg.get("update") {
                        if let Some(m) = g.store.cfg.as_object_mut() {
                            m.insert("update".to_string(), u.clone());
                        } else {
                            g.store.cfg = json!({"update": u.clone()});
                        }
                    }
                    (
                        astryx_core::config::Store::from_parts(
                            g.store.cfg.clone(),
                            g.store.applied.clone(),
                        ),
                        g.data_dir.clone(),
                    )
                };
                system::save_store(&store, &data_dir)
            },
        ) as Arc<crate::ota::updater::SaveCfgFn>);

        let weak_log = weak.clone();
        opts.log = Some(Arc::new(move |msg: &str| {
            if let Some(c) = weak_log.upgrade() {
                c.log_message(msg);
            }
        }) as Arc<crate::ota::updater::LogFn>);

        let weak_notify = weak.clone();
        opts.notify = Some(Arc::new(move |msg: &str| -> Result<(), String> {
            if let Some(c) = weak_notify.upgrade() {
                c.notify(msg);
            }
            Ok(())
        }) as Arc<crate::ota::updater::NotifyFn>);

        opts.quit_cb = Some(ota.quit.clone().unwrap_or_else(|| {
            Arc::new(|| {
                crate::app::request_quit();
                Ok(())
            }) as Arc<crate::ota::updater::QuitFn>
        }));

        let updater = Arc::new(crate::ota::Updater::new(&version, cfg, opts));
        let _ = ctrl.updater.set(updater);
    }

    /// `Updater` cua Controller (luon co sau khi tao Controller).
    pub fn updater(&self) -> Arc<crate::ota::Updater> {
        Arc::clone(
            self.updater
                .get()
                .expect("Updater chưa được khởi tạo"),
        )
    }

    /// Tao controller voi trang thai cfg/applied chi dinh (dung cho test parity).
    /// Khong goi lai `init_cfg`; giu nguyen du lieu truyen vao.
    pub fn with_parts(
        opts: ControllerOptions,
        source: Arc<dyn LiveSource>,
        cfg: Value,
        applied: Value,
    ) -> Result<Arc<Self>, ApiError> {
        let ctrl = Self::with_source(opts, source)?;
        let mb_draft = initial_mb_draft(&cfg);
        {
            let mut g = ctrl.lock();
            g.store.cfg = cfg;
            g.store.applied = applied;
            g.mb_draft = mb_draft;
            Controller::sync_hub_config(&mut g);
        }
        Ok(ctrl)
    }

    /// Dat bo chon tep (test dung bo gia).
    pub fn set_picker(&self, picker: Arc<dyn files::FilePicker>) {
        let mut g = lock_mutex(&self.picker);
        *g = picker;
    }

    /// Dat ham goi nguoc cua cua so/khay.
    pub fn set_ui_hooks(&self, hooks: Arc<dyn UiHooks>) {
        let mut g = self.lock();
        g.hooks = Some(hooks);
    }

    pub fn ui_hooks(&self) -> Option<Arc<dyn UiHooks>> {
        let g = self.lock();
        g.hooks.clone()
    }

    /// Cau hinh cua so hien tai (`close_to_tray`, `tray_release_ui`).
    pub fn ui_cfg(&self) -> UiCfg {
        let g = self.lock();
        let close_to_tray = as_bool(g.store.cfg.get("close_to_tray"), true);
        let tray_release_ui = as_bool(g.store.cfg.get("tray_release_ui"), true);
        UiCfg {
            close_to_tray,
            tray_release_ui,
        }
    }

    /// `win_geom` da nho [x, y, w, h] neu co.
    pub fn window_geom(&self) -> Option<[i32; 4]> {
        let g = self.lock();
        let arr = g.store.cfg.get("win_geom")?.as_array()?;
        if arr.len() != 4 {
            return None;
        }
        let mut out = [0i32; 4];
        for (i, v) in arr.iter().enumerate() {
            out[i] = as_int(Some(v), 0) as i32;
        }
        Some(out)
    }

    /// `ui_scale` hien tai da chuan hoa (100/125/150; rac -> 100).
    pub fn ui_scale(&self) -> i32 {
        let g = self.lock();
        let raw = as_int(g.store.cfg.get("ui_scale"), 100);
        let raw = raw.clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        crate::window_scale::norm_scale(raw)
    }

    /// `AstryxController.remember_window`: luu toa do cua so vao cfg.
    pub fn remember_window(&self, rect: [i32; 4]) {
        if rect[2] <= 200 || rect[3] <= 200 {
            return;
        }
        {
            let mut g = self.lock();
            if let Some(m) = g.store.cfg.as_object_mut() {
                m.insert(
                    "win_geom".to_string(),
                    json!([rect[0], rect[1], rect[2], rect[3]]),
                );
            }
        }
        self.save_cfg();
    }

    /// `AstryxController.set_hidden`: danh dau dang an xuong khay.
    pub fn set_hidden(&self, hidden: bool) {
        let mut g = self.lock();
        g.hidden = hidden;
    }

    /// Dang an xuong khay?
    pub fn is_hidden(&self) -> bool {
        let g = self.lock();
        g.hidden
    }

    /// Thong bao ra khay (neu co hook); khong co thi ghi nhat ky.
    pub fn notify(&self, msg: &str) {
        let hooks = self.ui_hooks();
        match hooks {
            Some(h) => h.on_notify(msg),
            None => {
                let now = self.source.now();
                let mut g = self.lock();
                system::push_log(&mut g, msg, now);
            }
        }
    }

    /// Ghi mot dong nhat ky (khong co hook giao dien thi chi vao nhat ky).
    pub fn log_message(&self, msg: &str) {
        let now = self.source.now();
        let mut g = self.lock();
        system::push_log(&mut g, msg, now);
    }

    /// LED VGA theo nhiet do co dang chay khong (ban Python da vo hieu toggle
    /// nen luon false; giu cho khop menu khay).
    pub fn temp_led_running(&self) -> bool {
        let g = self.lock();
        as_bool(g.hub.get("vga_temp_led_running"), false)
    }

    /// `AstryxJsApi.vga_toggle_temp_led`: ban Python tra ngay `None` (vo hieu).
    pub fn vga_toggle_temp_led(&self) -> Value {
        Value::Null
    }

    // ------------------------------------------------------------- cap nhat --

    pub fn update_info(&self) -> Value {
        self.updater().info()
    }

    pub fn update_check(&self, force: bool) -> Value {
        self.updater().check(force)
    }

    pub fn update_download(&self) -> Value {
        self.updater().download()
    }

    pub fn update_cancel(&self) -> Value {
        self.updater().cancel()
    }

    /// Ban thu khong tu cai de khoi cai de len ban dang chay.
    pub fn update_install(&self) -> Value {
        if self.opts.mode != AppMode::Full {
            self.updater()
                .refuse_install("Bản thử không tự cài bản mới")
        } else {
            self.updater().install()
        }
    }

    pub fn update_set_auto(&self, on: bool) -> Value {
        self.updater().set_auto(on)
    }

    pub fn update_skip(&self, version: &str) -> Value {
        self.updater().skip(version)
    }

    /// `tray_update_check` cua `astryx.py`: kiem tra ngay roi cho ket qua (toi
    /// da 60 x 0,5 s) va bao bang thong bao khay; khong hien cua so.
    /// Duoc goi tren luong rieng cua khay (khong phai luong giao dien).
    pub fn tray_update_check(&self) {
        let mut cur = self.update_check(true);
        for _ in 0..60 {
            if cur.get("state").and_then(Value::as_str) != Some("checking") {
                break;
            }
            thread::sleep(Duration::from_millis(500));
            cur = self.update_info();
        }
        if let Some(msg) = crate::tray::update_check_message(&cur) {
            self.notify(&msg);
        }
    }

    /// `AstryxJsApi.set_autostart` / `AstryxController.set_autostart`.
    pub fn set_autostart(&self, on: Option<&Value>) -> Value {
        let on = as_bool(on, false);
        match crate::autostart::set_autostart(self.opts.mode, on) {
            Ok(()) => json!({"ok": true, "autostart": crate::autostart::autostart_enabled()}),
            Err(e) => json!({
                "ok": false,
                "error": e,
                "autostart": crate::autostart::autostart_enabled(),
            }),
        }
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Inner> {
        lock_mutex(&self.inner)
    }

    /// Anh chup `applied` (chi doc; test parity dung).
    pub fn applied_snapshot(&self) -> Value {
        self.lock().store.applied.clone()
    }

    /// Cap (ui_skin, ui_theme, sys_theme) cho cua so luc mo.
    pub fn initial_theme_hint(&self) -> (String, String, String) {
        let g = self.lock();
        let skin = g
            .store
            .cfg
            .get("ui_skin")
            .and_then(Value::as_str)
            .unwrap_or("rog")
            .to_string();
        let theme = g
            .store
            .cfg
            .get("ui_theme")
            .and_then(Value::as_str)
            .unwrap_or("system")
            .to_string();
        let sys_theme = self.source.system_theme();
        (skin, theme, sys_theme)
    }

    /// Danh sach phan mem xung dot con cai (chi doc, giu cho chan doan/bo cai).
    pub fn conflicting_software(&self) -> Vec<String> {
        self.source.conflicting_software()
    }

    /// FPS game dang choi (chi doc; PresentMon phien ASTRYX_RS_FPS).
    pub fn current_fps(&self) -> Option<f64> {
        self.source.fps_current()
    }

    // ------------------------------------------------------------ vong lap --

    /// Bat cac vong lap nen (giong `AstryxController.start`).
    pub fn start(&self) {
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        let now = self.source.now();
        let diag = self.source.diag_startup();
        {
            let mut g = self.lock();
            for line in diag {
                system::push_log(&mut g, &line, now);
            }
        }
        // Chan doan phan mem hang con sot (chi doc), chay luong rieng
        {
            let inner = Arc::clone(&self.inner);
            let source = Arc::clone(&self.source);
            self.spawn_thread("DiagVendor", move || {
                let lines = source.diag_vendor_leftovers();
                if lines.is_empty() {
                    return;
                }
                let now = source.now();
                let mut g = lock_mutex(&inner);
                for line in lines {
                    if g.quitting {
                        break;
                    }
                    system::push_log(&mut g, &line, now);
                }
            });
        }
        // Tu nhan cau hinh may
        let rig_auto = self
            .lock()
            .store
            .cfg
            .get("rig_auto")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        if rig_auto {
            let inner = Arc::clone(&self.inner);
            let source = Arc::clone(&self.source);
            self.spawn_thread("RigDetect", move || rig_tick(&inner, &source));
        }
        // Vong doc GPU (~1 Hz)
        {
            let inner = Arc::clone(&self.inner);
            let source = Arc::clone(&self.source);
            let gate = Arc::clone(&self.gate);
            self.spawn_thread("GpuSampler", move || loop {
                if gate.is_stopped() {
                    break;
                }
                gpu_tick(&inner, &source);
                if gate.wait(Duration::from_secs(1)) {
                    break;
                }
            });
        }
        // Vong doc cam bien (2,5 s, giong `_start_idle_sensor_loop`)
        {
            let inner = Arc::clone(&self.inner);
            let source = Arc::clone(&self.source);
            let gate = Arc::clone(&self.gate);
            self.spawn_thread("IdleSensor", move || loop {
                if gate.is_stopped() {
                    break;
                }
                let hidden = {
                    let g = lock_mutex(&inner);
                    g.hidden || g.quitting
                };
                if !hidden {
                    sensor_tick(&inner, &source);
                }
                if gate.wait(Duration::from_millis(2500)) {
                    break;
                }
            });
        }
        // Vong bao ve cam bien/SSD/RAM (2 s, giong `_sensor_guard_loop`)
        {
            let inner = Arc::clone(&self.inner);
            let source = Arc::clone(&self.source);
            let gate = Arc::clone(&self.gate);
            self.spawn_thread("SensorGuard", move || loop {
                if gate.is_stopped() {
                    break;
                }
                guard_tick(&inner, &source);
                if gate.wait(Duration::from_secs(2)) {
                    break;
                }
            });
        }
        // Bo doc Aqua (chi doc) va khoi dong lai cau hinh neu co --apply-saved
        self.start_devices();
        self.start_saved_async();
        self.start_aqua_autostop();
        self.start_ota();
        self.start_vga_ctl();
    }

    /// `_start_ota_auto` cua Python: don thu muc tai + hen gio tu kiem tra.
    /// Ban thu khong tu kiem tra mang (chi don dep); ban day du moi bat `start_auto`.
    fn start_ota(&self) {
        let version = {
            let g = self.lock();
            g.version.clone()
        };
        let dir = match &self.opts.ota.dir_fn {
            Some(f) => f(),
            None => crate::ota::updates_dir(),
        };
        match dir {
            Ok(d) => {
                let removed = crate::ota::cleanup(&d, &version);
                if !removed.is_empty() {
                    let names: Vec<String> = removed
                        .iter()
                        .map(|p| {
                            p.file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default()
                        })
                        .collect();
                    self.log_message(&format!("Cập nhật: đã dọn {}.", names.join(", ")));
                }
            }
            Err(e) => {
                self.log_message(&format!("Cập nhật: dọn thư mục tải lỗi: {e}"));
            }
        }
        if self.opts.mode == AppMode::Full {
            self.updater().start_auto();
        }
    }

    fn spawn_thread(&self, name: &str, f: impl FnOnce() + Send + 'static) {
        let handle = thread::Builder::new()
            .name(name.to_string())
            .spawn(f);
        if let Ok(h) = handle {
            let mut g = lock_mutex(&self.threads);
            g.push(h);
        }
    }

    /// Dung sach cac vong lap va luu cau hinh (khong qua 3 giay voi nguon gia).
    pub fn shutdown(&self) {
        if self.shutdown_done.swap(true, Ordering::SeqCst) {
            return;
        }
        self.updater().begin_stop();
        self.gate.stop();
        {
            let mut g = self.lock();
            g.quitting = true;
        }
        // Dung runner + dong man LCD (thu tu nhu astryx_api.py:1582-1640)
        lock_mutex(&self.vga).shutdown(&|msg| self.log_message(msg));
        self.shutdown_devices();
        // Dung luong/hen gio OTA sau khi da tra quat ve BIOS (khong chan fan).
        self.updater().stop();
        self.source.fps_stop();
        self.source.shutdown();
        // Dung luong doc D5 NEXT / LEAKSHIELD sau khi da dung bo cam bien
        self.stop_device_readers();
        // Cho cac luong ket thuc, toi da ~2,5 giay
        let deadline = Instant::now() + Duration::from_millis(2500);
        let handles: Vec<JoinHandle<()>> = {
            let mut g = lock_mutex(&self.threads);
            g.drain(..).collect()
        };
        let mut pending = handles;
        while !pending.is_empty() && Instant::now() < deadline {
            pending.retain(|h| !h.is_finished());
            if !pending.is_empty() {
                thread::sleep(Duration::from_millis(5));
            }
        }
        self.save_cfg();
    }

    /// Mot vong doc cam bien (de test).
    pub fn tick_sensors(&self) {
        sensor_tick(&self.inner, &self.source);
    }

    /// Mot vong gpu (de test).
    pub fn tick_gpu(&self) {
        gpu_tick(&self.inner, &self.source);
    }

    /// Mot vong bao ve cam bien/SSD/RAM (de test).
    pub fn tick_guard(&self) {
        guard_tick(&self.inner, &self.source);
    }

    // ------------------------------------------------------------ cau hinh --

    pub(crate) fn save_cfg(&self) {
        let _save = lock_mutex(&self.config_save);
        // Chep nhanh duoi khoa, ghi file ngoai khoa (khong giu Mutex trang thai
        // khi goi ra ngoai).
        let (store, data_dir) = {
            let g = self.lock();
            (
                astryx_core::config::Store::from_parts(
                    g.store.cfg.clone(),
                    g.store.applied.clone(),
                ),
                g.data_dir.clone(),
            )
        };
        if let Err(e) = system::save_store(&store, &data_dir) {
            let now = self.source.now();
            let mut g = self.lock();
            system::push_log(&mut g, &format!("Lưu cấu hình lỗi: {e}"), now);
        }
    }

    /// Dong bo cfg/applied vao trang thai hub truoc khi goi logic core.
    pub(crate) fn sync_hub_config(g: &mut Inner) {
        let cfg = g.store.cfg.clone();
        let applied = g.store.applied.clone();
        if let Some(m) = g.hub.as_object_mut() {
            m.insert("cfg".to_string(), cfg);
            m.insert("applied".to_string(), applied);
            if !m.get("logs").map(Value::is_array).unwrap_or(false) {
                m.insert("logs".to_string(), Value::Array(Vec::new()));
            }
        }
    }
}

/// Tao controller that voi nguon theo nen tang (`--live`).
pub fn live_controller(root: impl Into<PathBuf>) -> Result<Arc<Controller>, ApiError> {
    live_controller_with_devices(root, None)
}

/// Tao controller that voi nguon theo nen tang va DeviceSet (None = ban khong gan thiet bi).
pub fn live_controller_with_devices(
    root: impl Into<PathBuf>,
    devices: Option<devices::DeviceSet>,
) -> Result<Arc<Controller>, ApiError> {
    let root = root.into();
    let opts = ControllerOptions::new(root, system::default_data_dir());
    live_controller_with_options(opts, devices)
}

/// Tao controller that voi tuy chon day du (che do, thu muc du lieu...) va DeviceSet.
pub fn live_controller_with_options(
    opts: ControllerOptions,
    devices: Option<devices::DeviceSet>,
) -> Result<Arc<Controller>, ApiError> {
    #[cfg(windows)]
    let source: Arc<dyn LiveSource> = Arc::new(win_source::WinSource::new(&opts.root));
    #[cfg(not(windows))]
    let source: Arc<dyn LiveSource> = Arc::new(source::EmptySource);
    match devices {
        Some(d) => Controller::with_devices(opts, source, d),
        None => Controller::with_source(opts, source),
    }
}

// ------------------------------------------------------------ vong lap nen --

pub(crate) fn num(v: f64) -> Value {
    match serde_json::Number::from_f64(v) {
        Some(n) => Value::Number(n),
        None => Value::Null,
    }
}

/// Tham so cam bien lay tu cau hinh dang chay va cau hinh da ap dung.
pub(crate) fn sensor_config(g: &Inner) -> sensor_merge::SensorConfig {
    sensor_merge::config_from_cfg(&g.store.cfg, &g.store.applied)
}

/// Doc cam bien mot lan, hap thu xung nhip/cong suat, cap nhat nhiet + nuoc.
fn sensor_tick(inner: &Arc<Mutex<Inner>>, source: &Arc<dyn LiveSource>) {
    let now = source.now();
    let cfg = {
        let g = lock_mutex(inner);
        sensor_config(&g)
    };
    let data = source.read_sensors(&cfg);
    let mut data = if data.is_object() {
        data
    } else {
        Value::Object(Map::new())
    };
    // Giong SensorHub.read: them khoa ao FPS (PresentMon) vao ban do cam bien
    if let Some(m) = data.as_object_mut() {
        if !m.contains_key(VIRTUAL_FPS) {
            let fps = match source.fps_current() {
                Some(f) => num(f),
                None => Value::Null,
            };
            m.insert(
                VIRTUAL_FPS.to_string(),
                Value::Array(vec![fps, Value::String(String::new())]),
            );
        }
    }
    let mut g = lock_mutex(inner);
    if g.quitting {
        return;
    }
    Controller::sync_hub_config(&mut g);
    g.hub["hub_data"] = data.clone();
    g.hub["leak_snap"] = source.leak_snapshot();
    g.hub["d5_snap"] = source.d5_snapshot();

    telemetry::absorb_hub(&mut g, &data, now);

    // Cap nhat lich su/canh bao nuoc (ban goc cap nhat lien tuc trong FanRunner;
    // ban Rust chua chay FanRunner nen cap nhat o vong doc cam bien).
    let mut args = vec![g.hub.clone(), data, num(now)];
    let _ = hub::eval("_update_water", &mut args);
    if let Some(state) = args.first() {
        if let Some(m) = state.as_object() {
            for k in ["water_hist", "water_alarm", "logs", "prev_net", "prev_disk"] {
                if let Some(v) = m.get(k) {
                    g.hub[k] = v.clone();
                }
            }
        }
    }
    let temps = telemetry::fan_temps_tick(&mut g, source.as_ref(), now);
    g.hub["fan_temps"] = temps;
    drain_core_logs(&mut g, now);
    let hub_for_feed = g.hub.get("hub_data").cloned();
    drop(g);
    // Cap nhat lich su do thi TURZX (giong TurzxRunner._data_now; khong giu khoa inner khi doc nguon).
    let _ = now;
    turzx::feed_tick(inner, source, hub_for_feed);
}

/// Dong bo nhiet CPU/RAM tu hub va doc GPU mot mau.
fn gpu_tick(inner: &Arc<Mutex<Inner>>, source: &Arc<dyn LiveSource>) {
    let sample = source.gpu_sample();
    let sample = if sample.is_object() {
        sample
    } else {
        Value::Object(Map::new())
    };
    let mut g = lock_mutex(inner);
    if g.quitting {
        return;
    }
    g.hub["gpu_sample"] = sample;
}

/// Chuyen cac dong logic core chen vao `hub.logs` thanh nhat ky co thoi gian.
pub(crate) fn drain_core_logs(g: &mut Inner, now: f64) {
    let msgs: Vec<String> = match g.hub.get_mut("logs").and_then(Value::as_array_mut) {
        Some(a) => a
            .drain(..)
            .filter_map(|v| v.as_str().map(ToString::to_string))
            .collect(),
        None => Vec::new(),
    };
    for m in msgs {
        system::push_log(g, &m, now);
    }
}

/// Tu nhan cau hinh may va cap nhat `rig`.
fn rig_tick(inner: &Arc<Mutex<Inner>>, source: &Arc<dyn LiveSource>) {
    let now = source.now();
    let info = source.detect_system(now);
    if !info.is_object() {
        return;
    }
    let any = ["cpu", "board", "ram", "gpu", "displays"]
        .iter()
        .any(|k| info.get(*k).is_some());
    if !any {
        return;
    }
    let (data_dir, rig_manual, rig_auto) = {
        let g = lock_mutex(inner);
        (
            g.data_dir.clone(),
            g.rig_manual.clone(),
            g.store
                .cfg
                .get("rig_auto")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        )
    };
    system::save_sysinfo_cache(&data_dir, &info);
    let rig = sysinfo::build_rig(&rig_manual, &info);
    {
        let mut g = lock_mutex(inner);
        if !g.quitting && rig_auto && rig.is_object() {
            g.rig = rig;
        }
    }
    let summary = sysinfo::rig_summary(&info);
    if let Some(s) = summary.as_str() {
        let msg = format!("Cấu hình máy: {s}");
        let mut g = lock_mutex(inner);
        if !g.quitting {
            system::push_log(&mut g, &msg, now);
        }
    }
}

/// Mot vong `_sensor_guard_loop`: danh sach app an RAM, bat/tat doc RAM/SSD, canh bao SSD.
fn guard_tick(inner: &Arc<Mutex<Inner>>, source: &Arc<dyn LiveSource>) {
    let now = source.now();
    let mono = source.mono();
    let (need_diag, hidden, tab_ram, need_procs) = {
        let g = lock_mutex(inner);
        if g.quitting {
            return;
        }
        let tab_ram = g.ui_view == ("mb".to_string(), "ram".to_string());
        let need_procs =
            tab_ram && !g.hidden && mono - g.ram_procs_ts > 6.0;
        let need_diag = !g.diag_done && mono - g.t_start > 20.0;
        (need_diag, g.hidden, tab_ram, need_procs)
    };
    let _ = hidden;
    if need_diag {
        let lines = source.diag_sensors(now);
        let mut g = lock_mutex(inner);
        g.diag_done = true;
        for line in lines {
            system::push_log(&mut g, &line, now);
        }
    }
    if need_procs {
        let procs = source.top_memory_processes(5);
        let mut g = lock_mutex(inner);
        if !g.quitting && tab_ram && !g.hidden {
            g.ram_procs = procs;
            g.ram_procs_ts = mono;
        }
    }
    // RAM: chi doc SMBus khi co viec can
    if ram_guard_tick(inner, source) {
        // SSD: bat/tat doc o cung khi can
        let need_ssd = {
            let mut g = lock_mutex(inner);
            Controller::sync_hub_config(&mut g);
            telemetry::ssd_need(&g)
        };
        source.set_storage(if need_ssd {
            source::SSD_READ_INTERVAL
        } else {
            0.0
        });
        {
            let mut g = lock_mutex(inner);
            let changed = g.ssd_on != Some(need_ssd);
            if changed {
                g.ssd_on = Some(need_ssd);
                if need_ssd {
                    let msg = format!(
                        "SSD: bắt đầu đọc ổ cứng (mỗi {}s).",
                        source::SSD_READ_INTERVAL
                    );
                    system::push_log(&mut g, &msg, now);
                } else {
                    system::push_log(
                        &mut g,
                        "SSD: ngừng đọc ổ cứng (không còn mục nào cần).",
                        now,
                    );
                }
            }
        }
        if need_ssd {
            let ok = {
                let g = lock_mutex(inner);
                g.store
                    .applied
                    .get("ssd")
                    .and_then(|s| s.get("alert_on"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
            };
            if ok {
                let thr = {
                    let g = lock_mutex(inner);
                    g.store
                        .applied
                        .get("ssd")
                        .and_then(|s| s.get("alert_c"))
                        .and_then(|v| v.as_f64())
                        .unwrap_or(70.0)
                };
                let snap = source.storage_snapshot(false);
                let mut alerts: Vec<String> = Vec::new();
                let drives = snap
                    .get("drives")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let mut g = lock_mutex(inner);
                for d in &drives {
                    let t = d.get("temp").and_then(Value::as_f64);
                    let id = d
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let name = d
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("SSD")
                        .to_string();
                    let Some(t) = t else { continue };
                    if t >= thr && !g.ssd_alerted.get(&id).copied().unwrap_or(false) {
                        g.ssd_alerted.insert(id.clone(), true);
                        alerts.push(format!(
                            "SSD nóng: {name} đang {:.0}°C (ngưỡng {:.0}°C).",
                            t, thr
                        ));
                    } else if t <= thr - 3.0 {
                        g.ssd_alerted.remove(&id);
                    }
                }
                let hooks = g.hooks.clone();
                for msg in &alerts {
                    system::push_log(&mut g, msg, now);
                }
                drop(g);
                if let Some(h) = hooks {
                    for msg in &alerts {
                        h.on_notify(msg);
                    }
                }
            }
        }
    }
    let _ = hidden;
}

/// Dat `set_ram_active` theo nhu cau va ghi nhat ky khi doi trang thai.
/// Tra `true` neu bo doc cam bien san sang.
pub(crate) fn ram_guard_tick(inner: &Arc<Mutex<Inner>>, source: &Arc<dyn LiveSource>) -> bool {
    if !source.sensors_ready() {
        return false;
    }
    let now = source.now();
    let (reasons, need_ram) = {
        let mut g = lock_mutex(inner);
        if g.quitting {
            return false;
        }
        Controller::sync_hub_config(&mut g);
        let reasons = telemetry::ram_reasons(&g);
        let need = reasons
            .iter()
            .any(|r| r.get("on").and_then(Value::as_bool).unwrap_or(false));
        (reasons, need)
    };
    source.set_ram_active(need_ram);
    let mut g = lock_mutex(inner);
    let prev = g.ram_on;
    if prev != Some(need_ram) {
        g.ram_on = Some(need_ram);
        let names = |k: &str| match k {
            "lcd" => "màn 5\"",
            "live" => "Live Telemetry",
            "tab" => "tab RAM",
            "fan" => "quạt",
            "turzx" => "màn TURZX 5.2\"",
            _ => "khác",
        };
        if need_ram {
            let why: Vec<&str> = reasons
                .iter()
                .filter(|r| r.get("on").and_then(Value::as_bool).unwrap_or(false))
                .filter_map(|r| r.get("key").and_then(Value::as_str))
                .map(names)
                .collect();
            let msg = format!("SMBus: bắt đầu đọc nhiệt RAM (vì {}).", why.join(", "));
            system::push_log(&mut g, &msg, now);
        } else if prev.is_some() {
            system::push_log(
                &mut g,
                "SMBus: ngừng đọc nhiệt RAM (không còn tác vụ nào cần).",
                now,
            );
        }
    }
    true
}

// ------------------------------------------------------- trang thai ban dau --

fn initial_hub() -> Value {
    let mut m = Map::new();
    m.insert("gpu_sample".to_string(), json!({}));
    m.insert("cpu_temp".to_string(), Value::Null);
    m.insert("ram_temp".to_string(), Value::Null);
    m.insert("temp_ts".to_string(), json!(0.0));
    m.insert("cpu_clock".to_string(), Value::Null);
    m.insert("cpu_clock_ts".to_string(), json!(0.0));
    m.insert("cpu_power".to_string(), Value::Null);
    m.insert("cpu_power_ts".to_string(), json!(0.0));
    m.insert("mb_rows".to_string(), json!([]));
    m.insert("fan_snap".to_string(), json!([]));
    m.insert("fan_temps".to_string(), json!({}));
    m.insert("fan_targets".to_string(), json!({}));
    m.insert("live_running".to_string(), Value::Bool(false));
    m.insert("gpu_feed_running".to_string(), Value::Bool(false));
    m.insert("vga_lcd_on".to_string(), Value::Bool(true));
    m.insert("mb_temp_led_running".to_string(), Value::Bool(false));
    m.insert("vga_temp_led_running".to_string(), Value::Bool(false));
    m.insert("mb_temp_sample".to_string(), Value::Null);
    m.insert("vga_temp_sample".to_string(), Value::Null);
    m.insert(
        "upload_progress".to_string(),
        json!({"target": "", "pct": 0.0, "active": false, "msg": ""}),
    );
    m.insert("turzx".to_string(), Value::Null);
    m.insert("turzx_info".to_string(), Value::Null);
    m.insert("turzx_raise".to_string(), Value::Bool(false));
    m.insert("water_hist".to_string(), json!([]));
    m.insert("water_alarm".to_string(), Value::Null);
    m.insert("leak_snap".to_string(), json!({"connected": false}));
    m.insert("d5_snap".to_string(), json!({"connected": false}));
    m.insert("ssd_tel".to_string(), Value::Null);
    m.insert("ram_tel".to_string(), Value::Null);
    m.insert("aqua_tel".to_string(), json!({}));
    m.insert("sys_theme".to_string(), Value::String("dark".to_string()));
    m.insert("ssd".to_string(), Value::Null);
    m.insert("hub_data".to_string(), json!({}));
    m.insert("lcd_open".to_string(), Value::Bool(false));
    m.insert("aura_open".to_string(), Value::Bool(false));
    m.insert("fan_open".to_string(), Value::Bool(false));
    m.insert(
        "update".to_string(),
        json!({"state": "idle", "latest": "", "progress": 0.0}),
    );
    m.insert("logs".to_string(), json!([]));
    m.insert("prev_net".to_string(), Value::Null);
    m.insert("prev_disk".to_string(), Value::Null);
    m.insert("applied".to_string(), Value::Null);
    m.insert("cfg".to_string(), Value::Null);
    Value::Object(m)
}

/// `int(...)` kieu Python cho gia tri JSON (khong panic).
pub(crate) fn as_int(v: Option<&Value>, default: i64) -> i64 {
    match v {
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i
            } else if let Some(u) = n.as_u64() {
                i64::try_from(u).unwrap_or(i64::MAX)
            } else {
                n.as_f64()
                    .map(|f| {
                        if f.is_finite() {
                            f.trunc() as i64
                        } else {
                            default
                        }
                    })
                    .unwrap_or(default)
            }
        }
        Some(Value::String(s)) => s.trim().parse::<i64>().unwrap_or(default),
        Some(Value::Bool(b)) => {
            if *b {
                1
            } else {
                0
            }
        }
        _ => default,
    }
}

/// `bool(...)` kieu Python (khong panic).
pub(crate) fn as_bool(v: Option<&Value>, default: bool) -> bool {
    match v {
        None | Some(Value::Null) => default,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0).unwrap_or(false),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(m)) => !m.is_empty(),
    }
}

/// `str(x or "")` kieu Python (khong panic).
pub(crate) fn as_text(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => {
            if *b {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => String::new(),
    }
}

/// Kiem tra so tham so vi tri cua 7 phuong thuc OTA nhu Python (`AstryxJsApi.*`):
/// thieu tham so bat buoc / thua tham so -> TypeError giong CPython.
fn check_update_args(
    method: &str,
    args: &[Value],
    required: usize,
    max: usize,
) -> Result<(), ApiError> {
    let n = args.len();
    if n < required {
        let names: &[&str] = match method {
            "update_set_auto" => &["on"],
            "update_skip" => &["version"],
            _ => &["arg"],
        };
        let missing: Vec<String> = (n..required)
            .map(|i| format!("'{}'", names.get(i).copied().unwrap_or("arg")))
            .collect();
        let count = required - n;
        return Err(ApiError::new(
            "TypeError",
            format!(
                "AstryxJsApi.{method}() missing {count} required positional argument{}: {}",
                if count == 1 { "" } else { "s" },
                missing.join(", ")
            ),
        ));
    }
    if n > max {
        let given = n + 1; // self
        let msg = if required == max {
            let want = max + 1;
            format!(
                "AstryxJsApi.{method}() takes {want} positional argument{} but {given} were given",
                if want == 1 { "" } else { "s" }
            )
        } else {
            format!(
                "AstryxJsApi.{method}() takes from {} to {} positional arguments but {given} were given",
                required + 1,
                max + 1
            )
        };
        return Err(ApiError::new("TypeError", msg));
    }
    Ok(())
}

/// `_mb_draft` ban dau tu cfg.
fn initial_mb_draft(cfg: &Value) -> Value {
    let mode = as_int(cfg.get("mode"), MODE_HWMON);
    let mode_index = as_int(cfg.get("mode_index"), 0);
    let theme = as_int(
        cfg.get("live").and_then(|l| l.get("theme")),
        0,
    );
    let image = cfg.get("image");
    let image_path = image
        .and_then(|i| i.get("path"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let image_fit = image
        .and_then(|i| i.get("fit"))
        .and_then(Value::as_str)
        .unwrap_or("cover")
        .to_string();
    let image_rotate = as_int(image.and_then(|i| i.get("rotate")), 0);
    let mut m = Map::new();
    m.insert("mode".to_string(), json!(mode));
    m.insert("mode_index".to_string(), json!(mode_index));
    m.insert("theme".to_string(), json!(theme));
    m.insert("image_path".to_string(), json!(image_path));
    m.insert("image_fit".to_string(), json!(image_fit));
    m.insert("image_rotate".to_string(), json!(image_rotate));
    Value::Object(m)
}

// --------------------------------------------------------------- Backend ----

impl Backend for Controller {
    fn ui_cfg(&self) -> UiCfg {
        Controller::ui_cfg(self)
    }

    fn call(&self, method: &str, args: &[Value]) -> Result<Value, ApiError> {
        match method {
            // Bootstrap & Polling
            "bootstrap" => self.get_bootstrap(),
            "rig_info" => Ok(self.rig_info()),
            "poll" => self.get_telemetry(),
            // Settings
            "set_ui_theme" => Ok(self.set_ui_theme(args.get(0))),
            "set_ui_skin" => Ok(self.set_ui_skin(args.get(0))),
            "set_ui_scale" => Ok(self.set_ui_scale(args.get(0))),
            "set_autostart" => Ok(self.set_autostart(args.get(0))),
            "set_close_to_tray" => Ok(self.set_close_to_tray(args.get(0))),
            "notify_theme" => {
                let eff = as_text(args.get(0));
                if let Some(h) = self.ui_hooks() {
                    let eff = if eff == "light" { "light" } else { "dark" };
                    h.on_theme(eff);
                }
                Ok(json!({"ok": true}))
            }
            "get_logs" => Ok(self.get_logs()),
            // LED (chi doc/mau tinh)
            "led_temp_defaults" => Ok(self.led_temp_defaults(args.get(0))),
            "led_presets" => Ok(self.led_presets()),
            // Water
            "water_info" => self.water_info(),
            "water_save" => Ok(self.water_save(args.get(0), args.get(1))),
            "water_default_curve" => Ok(self.water_default_curve()),
            // SSD / UI state (chi doc + cau hinh)
            "ssd_watch" => Ok(self.ssd_watch(args.get(0))),
            "ui_state" => Ok(self.ui_state(args.get(0), args.get(1))),
            "ssd_save" => Ok(self.ssd_save(args.get(0))),
            "ssd_apply" => Ok(self.ssd_apply()),
            "turzx_info" => Ok(self.turzx_info()),
            "rescan_all" => Ok(self.rescan_all()),
            // Cua so
            "win_begin_drag" => Ok(self.win_begin_drag()),
            "win_close" => Ok(self.win_close()),
            "hide_to_tray" => Ok(self.hide_to_tray()),
            "quit_app" => Ok(self.quit_app()),
            // Nhap khong cham thiet bi
            "mb_lcd_set_draft" => Ok(self.mb_lcd_set_draft(args.get(0))),
            "mb_lcd_apply" => Ok(self.mb_lcd_apply(args.get(0))),
            "mb_lcd_scan_sensors" => Ok(self.mb_lcd_scan_sensors()),
            "mb_lcd_upload_image" => Ok(self.mb_lcd_upload_image(args.get(0))),
            "mb_lcd_delete_slot" => Ok(self.mb_lcd_delete_slot(args.get(0))),
            "mb_lcd_clear_slots" => Ok(self.mb_lcd_clear_slots()),
            "mb_lcd_pick_image" => self.mb_lcd_pick_image(),
            "mb_led_save" => self.mb_led_save(args.get(0)),
            "mb_led_apply" => Ok(self.mb_led_apply(args.get(0))),
            "mb_led_all_off" => Ok(self.mb_led_all_off()),
            "mb_led_identify" => Ok(self.mb_led_identify(args.get(0))),
            "mb_led_detect" => Ok(self.mb_led_detect()),
            "ram_led_info" => Ok(self.ram_led_info()),
            "led_apply_preset" => Ok(self.led_apply_preset(args.get(0))),
            "ram_led_save" => Ok(self.ram_led_save(args.get(0))),
            "mb_fan_apply_preset" => self.mb_fan_apply_preset(args.get(0), args.get(1)),
            "mb_fan_restore_all" => self.mb_fan_restore_all(),
            "mb_fan_save" => self.mb_fan_save(args.get(0), args.get(1)),
            "mb_fan_apply_all" => Ok(self.mb_fan_apply_all()),
            "mb_fan_identify" => Ok(self.mb_fan_identify(args.get(0))),
            "mb_fan_redetect" => Ok(self.mb_fan_redetect()),
            "vga_lcd_save" => self.vga_lcd_save(args.get(0)),
            "vga_lcd_set_mode" => Ok(self.vga_lcd_set_mode(args.get(0))),
            "vga_lcd_power" => Ok(self.vga_lcd_power(args.get(0))),
            "vga_lcd_apply_dash" => Ok(self.vga_lcd_apply_dash(args.get(0), args.get(1))),
            "vga_lcd_set_feed" => Ok(self.vga_lcd_set_feed(args.get(0))),
            "vga_lcd_apply_carousel" => {
                Ok(self.vga_lcd_apply_carousel(args.get(0), args.get(1)))
            }
            "vga_lcd_pick_file" => self.vga_lcd_pick_file(args.get(0)),
            "vga_lcd_upload" => Ok(self.vga_lcd_upload(args.get(0), args.get(1))),
            "vga_lcd_save_flash" => Ok(self.vga_lcd_save_flash()),
            "vga_lcd_recover" => Ok(self.vga_lcd_recover()),
            "vga_led_save" => self.vga_led_save(args.get(0)),
            "vga_led_apply" => Ok(self.vga_led_apply()),
            "vga_led_all_off" => Ok(self.vga_led_all_off()),
            "vga_led_identify" => Ok(self.vga_led_identify(args.get(0))),
            "vga_ctl_info" => Ok(self.vga_ctl_info()),
            "vga_ctl_save" => Ok(self.vga_ctl_save(args.first())),
            // Aqua Computer (D5 NEXT + LEAKSHIELD)
            "aqua_info" => Ok(self.aqua_info(args.get(0))),
            "aqua_set_channel" => Ok(self.aqua_set_channel(args.get(0), args.get(1))),
            "aqua_set_light" => Ok(self.aqua_set_light(args.get(0), args.get(1))),
            "aqua_set_rgb" => Ok(self.aqua_set_rgb(args.get(0), args.get(1), args.get(2))),
            "aqua_restore" => Ok(self.aqua_restore(args.get(0))),
            "aqua_stop_suite" => Ok(self.aqua_stop_suite()),
            // TURZX
            "turzx_save" => Ok(self.turzx_save(args.get(0))),
            "turzx_apply" => Ok(self.turzx_apply()),
            "turzx_preview" => Ok(self.turzx_preview(args.get(0))),
            "turzx_sources" => Ok(self.turzx_sources()),
            "turzx_widget_types" => Ok(astryx_core::turzx_cfg::widget_types()),
            "turzx_templates" => Ok(self.turzx_templates()),
            "turzx_add_layout" => Ok(self.turzx_add_layout(args.get(0), args.get(1))),
            "turzx_delete_layout" => Ok(self.turzx_delete_layout(args.get(0))),
            "turzx_duplicate_layout" => Ok(self.turzx_duplicate_layout(args.get(0))),
            "turzx_pick_file" => self.turzx_pick_file(args.get(0)),
            // Cap nhat OTA (giong `AstryxJsApi.update_*`)
            "update_info" => {
                check_update_args("update_info", args, 0, 0)?;
                Ok(self.update_info())
            }
            "update_check" => {
                check_update_args("update_check", args, 0, 1)?;
                let force = args
                    .get(0)
                    .map(crate::ota::py_truthy)
                    .unwrap_or(false);
                Ok(self.update_check(force))
            }
            "update_download" => {
                check_update_args("update_download", args, 0, 0)?;
                Ok(self.update_download())
            }
            "update_cancel" => {
                check_update_args("update_cancel", args, 0, 0)?;
                Ok(self.update_cancel())
            }
            "update_install" => {
                check_update_args("update_install", args, 0, 0)?;
                Ok(self.update_install())
            }
            "update_set_auto" => {
                check_update_args("update_set_auto", args, 1, 1)?;
                let on = crate::ota::py_truthy(&args[0]);
                Ok(self.update_set_auto(on))
            }
            "update_skip" => {
                check_update_args("update_skip", args, 1, 1)?;
                let v = crate::ota::norm_ver(&crate::ota::str_or_empty(args.get(0)));
                Ok(self.update_skip(&v))
            }
            other if NOT_YET.contains(&other) => Err(ApiError::new(
                "NotImplementedError",
                "Bản Rust chưa làm phần này",
            )),
            other => Err(ApiError::new(
                "AttributeError",
                format!("Không có phương thức API: {other}"),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_yet_and_implemented_cover_api_methods() {
        // Test day du nam trong backend_tests.rs; day chi kiem khong trung ten.
        for name in NOT_YET {
            assert!(!IMPLEMENTED.contains(name), "trung ten: {name}");
        }
    }
}
