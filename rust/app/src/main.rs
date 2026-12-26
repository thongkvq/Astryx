//! Diem vao ban Rust cua Astryx:
//! - Mac dinh: mo may chu HTTP noi bo + cua so WebView2 dung nguyen `web/` va `assets/` (`--live` de dung backend that).
//! - `--serve`: chi chay may chu HTTP + `POST /__rpc` va in URL (chay duoc tren Linux/Windows).
//! - `--root <dir>`: chi dinh thu muc chua `web/` va `assets/` (mac dinh: canh exe, khong co thi thu muc hien tai).
//! - `--tray`: khoi dong an duoi khay.
//! - Hai che do: ban thu (mac dinh) va ban day du (file `astryx.mode` canh exe ghi `full`).

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use astryx::api::{Backend, MockBackend};
use astryx::backend::previews::{new_sample_controller, BackendPreviews};
use astryx::backend::{Controller, ControllerOptions};
use astryx::http::{HttpConfig, HttpServer};
use astryx::mode::{self, AppMode};
use astryx::{autostart, cli, single};
use std::env;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// Backend + may chu da dung xong (sau khi da chiem cong IPC neu can).
struct Built {
    backend: Arc<dyn Backend>,
    live_ctrl: Option<Arc<Controller>>,
    preview_ctrl: Arc<Controller>,
    skin: String,
    theme: String,
    sys_theme: String,
    http: HttpServer,
    asset_dir: PathBuf,
}

fn has_web_and_assets(dir: &Path) -> bool {
    dir.join("web").join("index.html").is_file() && dir.join("assets").is_dir()
}

fn resolve_root(explicit: Option<PathBuf>) -> Result<PathBuf, String> {
    if let Some(dir) = explicit {
        if has_web_and_assets(&dir) {
            return Ok(dir);
        }
        return Err(format!(
            "Thư mục --root không có web/index.html và assets/: {}",
            dir.display()
        ));
    }

    // Mac dinh: canh file exe, khong co thi thu muc hien tai
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            if has_web_and_assets(dir) {
                return Ok(dir.to_path_buf());
            }
        }
    }
    if let Ok(cwd) = env::current_dir() {
        if has_web_and_assets(&cwd) {
            return Ok(cwd);
        }
    }
    Err("Không tìm thấy thư mục chứa web/ và assets/ (dùng --root <dir>).".to_string())
}

fn resolve_fixture(explicit: Option<PathBuf>, root: &Path) -> Result<PathBuf, String> {
    if let Some(p) = explicit {
        if p.is_file() {
            return Ok(p);
        }
        return Err(format!("Không tìm thấy file fixture: {}", p.display()));
    }

    let mut candidates = vec![
        root.join("rust").join("app").join("fixtures").join("ui.json"),
        root.join("fixtures").join("ui.json"),
    ];
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("fixtures").join("ui.json"));
            candidates.push(dir.join("ui.json"));
        }
    }
    if let Ok(cwd) = env::current_dir() {
        candidates.push(cwd.join("rust").join("app").join("fixtures").join("ui.json"));
    }
    candidates.push(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("ui.json"),
    );

    for p in candidates {
        if p.is_file() {
            return Ok(p);
        }
    }
    Err("Không tìm thấy rust/app/fixtures/ui.json (chạy parity/record_ui.py trước).".to_string())
}

/// Quyet dinh che do tu file `astryx.mode` canh exe va co --fixture/--serve.
fn decide_mode(args: &cli::CliArgs) -> AppMode {
    let exe_dir = env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));
    let content = exe_dir.as_deref().and_then(mode::read_mode_file);
    mode::decide_mode(content.as_deref(), args.fixture.is_some(), args.serve)
}

fn run_main(args: cli::CliArgs, raw: Vec<String>) -> Result<i32, String> {
    let mode = decide_mode(&args);

    // Ban day du can quyen Quan tri; tru --quit (--help da xu ly truoc).
    #[cfg(windows)]
    {
        let admin = astryx::win::elevate::is_admin();
        if mode::needs_elevation(mode, admin, args.quit, args.help) {
            match astryx::win::elevate::relaunch_elevated(&raw) {
                Ok(()) => return Ok(0),
                Err(e) => {
                    astryx::win::elevate::show_message(&format!(
                        "Astryx cần quyền Quản trị để chạy bản đầy đủ.\n{e}"
                    ));
                    return Ok(1);
                }
            }
        }
    }
    #[cfg(not(windows))]
    let _ = &raw;

    // --quit / --autostart khong khoi dong backend.
    if args.quit || args.autostart.is_some() {
        let mut code = 0i32;
        if args.quit {
            let port = single::ipc_port(mode);
            if !single::request_quit(port, Duration::from_secs(20)) {
                eprintln!("Không xác nhận được Astryx đã thoát.");
                code = 1;
            }
        }
        if let Some(on) = args.autostart {
            if let Err(e) = autostart::set_autostart(mode, on) {
                eprintln!("Autostart lỗi: {e}");
                code = 1;
            }
        }
        return Ok(code);
    }

    // Kiem tra Astryx.exe o thu muc khac truoc khi mo thiet bi nao.
    if mode::needs_process_check(mode, !args.allow_write.is_empty()) {
        astryx::backend::devices::check_other_astryx_process()?;
    }

    let root = resolve_root(args.root.clone())?;
    let data_dir = mode::data_dir_from_env(mode);
    let appdata = env::var_os("APPDATA").map(PathBuf::from);
    let legacy = mode::legacy_config_with(appdata.as_deref());
    let apply_saved = mode == AppMode::Full || args.apply_saved;

    // Dung backend + controller + may chu HTTP. Chi duoc goi sau khi da chiem
    // cong IPC (tru --serve), de ban mo sau khong bat them sidecar.
    let build = || -> Result<Built, String> {
        let (backend, live_ctrl, preview_ctrl, skin, theme, sys_theme): (
            Arc<dyn Backend>,
            Option<Arc<Controller>>,
            Arc<Controller>,
            String,
            String,
            String,
        ) = if mode::use_live_backend(mode, args.live) {
            #[cfg(windows)]
            let devices = {
                // Cung mot khoa ma WinHidBus/WinUsbBus hoi truoc moi lenh ghi.
                let gate = astryx_device::win::hid::write_gate().clone();
                for k in &args.allow_write {
                    gate.allow(*k);
                }
                if mode == AppMode::Full {
                    for kind in astryx_device::io::DeviceKind::ALL {
                        gate.allow(kind);
                    }
                }
                Some(astryx::backend::devices::DeviceSet::attached(
                    Arc::new(astryx_device::win::hid::WinHidBus::new()),
                    Arc::new(astryx_device::win::usb::WinUsbBus::new()),
                    Arc::new(astryx::backend::devices::SystemClock),
                    gate,
                    apply_saved,
                ))
            };
            #[cfg(not(windows))]
            let devices = {
                let _ = (&args.allow_write, apply_saved);
                None
            };
            let opts = ControllerOptions::new(root.clone(), data_dir.clone())
                .with_mode(mode)
                .with_legacy_config(legacy.clone());
            let ctrl = astryx::backend::live_controller_with_options(opts, devices)
                .map_err(|e| e.to_string())?;
            let (skin, theme, sys_theme) = ctrl.initial_theme_hint();
            // Chua start: cho chiem cong IPC hoac --serve.
            (
                ctrl.clone(),
                Some(ctrl.clone()),
                ctrl,
                skin,
                theme,
                sys_theme,
            )
        } else {
            let fixture = resolve_fixture(args.fixture.clone(), &root)?;
            let mock = Arc::new(MockBackend::from_file(&fixture).map_err(|e| e.to_string())?);
            let (skin, theme, sys_theme) = mock.initial_theme_hint();
            // Che do du lieu gia cung dung bo ve that voi so lieu mau co dinh.
            let mut opts = ControllerOptions::new(root.clone(), data_dir.clone())
                .with_mode(mode)
                .with_legacy_config(legacy.clone());
            opts.log_file = None;
            let preview_ctrl = new_sample_controller(opts)
                .map_err(|e| format!("Không tạo được bộ xem trước: {}", e.message))?;
            (mock.clone(), None, preview_ctrl, skin, theme, sys_theme)
        };

        let previews = Arc::new(BackendPreviews::new(preview_ctrl.clone()));
        let asset_dir = root.join("assets");
        let http = HttpServer::start(HttpConfig {
            web_dir: root.join("web"),
            asset_dir: asset_dir.clone(),
            previews,
            serve_rpc: if args.serve {
                Some(Arc::clone(&backend))
            } else {
                None
            },
            workers: 8,
        })?;
        Ok(Built {
            backend,
            live_ctrl,
            preview_ctrl,
            skin,
            theme,
            sys_theme,
            http,
            asset_dir,
        })
    };

    // Ban cua so: chiem cong IPC truoc khi dung DeviceSet/controller/HTTP.
    // --serve khong chiem cong.
    let mut single_slot: Option<single::SingleInstance> = None;
    let built = if args.serve {
        build()?
    } else {
        match single::acquire_and_build(
            mode,
            single::ipc_port(mode),
            || {
                astryx::app::request_show();
            },
            || {
                astryx::app::request_quit();
            },
            build,
        )? {
            Some((inst, built)) => {
                single_slot = Some(inst);
                built
            }
            None => {
                println!("Astryx đang chạy — đã đưa cửa sổ lên.");
                return Ok(0);
            }
        }
    };

    if args.serve {
        if let Some(ctrl) = &built.live_ctrl {
            ctrl.start();
        }
        println!("{}", built.http.url());
        loop {
            thread::sleep(Duration::from_secs(3600));
        }
    }

    let Built {
        backend,
        live_ctrl,
        preview_ctrl,
        skin,
        theme,
        sys_theme,
        http,
        asset_dir,
    } = built;

    #[cfg(windows)]
    {
        let _ = (&skin, &theme, &sys_theme);
        let single = match single_slot {
            Some(s) => s,
            None => return Err("Không giữ được cổng IPC.".to_string()),
        };
        let is_live = live_ctrl.is_some();
        let on_update_check: Option<astryx::app::UpdateCheckFn> =
            live_ctrl.as_ref().map(|c| {
                let c = Arc::clone(c);
                Arc::new(move || c.tray_update_check()) as astryx::app::UpdateCheckFn
            });
        let url = http.url();
        let port = http.port();
        astryx::window::run(
            astryx::window::WindowOptions {
                url,
                port,
                asset_dir,
                skin,
                theme,
                sys_theme,
                debug: args.debug,
                start_hidden: args.tray,
                mode,
                on_update_check,
            },
            backend,
            preview_ctrl,
            is_live,
            is_live,
            http,
            single,
        )
        .map(|()| 0)
    }

    #[cfg(not(windows))]
    {
        let mut http = http;
        let _ = (
            args.debug,
            &skin,
            &theme,
            &sys_theme,
            &asset_dir,
            live_ctrl,
            preview_ctrl,
            backend,
        );
        http.stop();
        if let Some(s) = &single_slot {
            s.release();
        }
        Err(
            "Cửa sổ WebView2 chỉ hỗ trợ trên Windows; trên Linux hãy chạy với --serve."
                .to_string(),
        )
    }
}

fn main() {
    let raw: Vec<String> = env::args().skip(1).collect();
    let args = match cli::parse_args(raw.clone()) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            process::exit(2);
        }
    };
    if args.help {
        print!("{}", cli::help_text());
        process::exit(0);
    }
    match run_main(args, raw) {
        Ok(code) => process::exit(code),
        Err(err) => {
            eprintln!("Astryx lỗi: {err}");
            process::exit(1);
        }
    }
}
