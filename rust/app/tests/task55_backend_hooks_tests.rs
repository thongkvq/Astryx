//! Test cac cho noi cua Controller cho task-55 (chay tren Linux, khong can Windows):
//! set_autostart theo che do, ui_cfg, win_geom, hooks on_notify/on_theme.

use astryx::api::{Backend, ApiError};
use astryx::backend::source::EmptySource;
use astryx::backend::{Controller, ControllerOptions, UiHooks};
use astryx::mode::AppMode;
use astryx::window_state::UiCfg;
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(name: &str) -> PathBuf {
    let uniq = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let p = std::env::temp_dir().join(format!(
        "astryx_t55_{name}_{}_{}",
        std::process::id(),
        uniq
    ));
    let _ = std::fs::create_dir_all(&p);
    // Co san config rong de ban thu khong nap cau hinh that cua may.
    let _ = std::fs::write(p.join("config.json"), "{}");
    p
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn make(mode: AppMode, dir: &PathBuf) -> Result<Arc<Controller>, ApiError> {
    let opts = ControllerOptions::new(root(), dir).with_mode(mode);
    Controller::with_source(opts, Arc::new(EmptySource))
}

#[test]
fn set_autostart_ban_thu_tra_loi_khong_dung_task() {
    let dir = temp_dir("trial");
    let ctrl = make(AppMode::Trial, &dir).unwrap_or_else(|e| panic!("{e}"));
    let v = ctrl.set_autostart(Some(&json!(true)));
    assert_eq!(v["ok"], json!(false));
    assert_eq!(v["error"], json!("Bản thử không đổi mục tự chạy"));
    // May that co the dang bat tu chay (ban Python): chi can bao dung hien trang.
    assert_eq!(v["autostart"], json!(astryx::autostart::autostart_enabled()));

    // Qua Backend::call cung vay.
    let v = ctrl
        .call("set_autostart", &[json!(true)])
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(v["ok"], json!(false));
    assert_eq!(v["error"], json!("Bản thử không đổi mục tự chạy"));
    // Khong co file nao bi tao trong data dir (khong dung task/cau hinh).
    let _ = std::fs::remove_dir_all(&dir);
}

// Tren Windows goi that se dang ky/doi task tu chay cua may: khong bao gio chay.
#[cfg(not(windows))]
#[test]
fn set_autostart_ban_day_du_tren_linux_bao_chi_ho_tro_windows() {
    let dir = temp_dir("full");
    let ctrl = make(AppMode::Full, &dir).unwrap_or_else(|e| panic!("{e}"));
    let v = ctrl.set_autostart(Some(&json!(true)));
    assert_eq!(v["ok"], json!(false));
    assert_eq!(v["error"], json!("Chỉ hỗ trợ Windows."));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ui_cfg_doc_dung_cau_hinh_cua_so() {
    let dir = temp_dir("uicfg");
    let ctrl = make(AppMode::Trial, &dir).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        ctrl.ui_cfg(),
        UiCfg {
            close_to_tray: true,
            tray_release_ui: true
        }
    );
    let _ = ctrl.set_close_to_tray(Some(&json!(false)));
    assert_eq!(
        ctrl.ui_cfg(),
        UiCfg {
            close_to_tray: false,
            tray_release_ui: true
        }
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remember_window_luu_va_doc_lai_toa_do() {
    let dir = temp_dir("geom");
    let ctrl = make(AppMode::Trial, &dir).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(ctrl.window_geom(), None);
    // Cua so qua nho -> bo qua.
    ctrl.remember_window([10, 20, 200, 500]);
    assert_eq!(ctrl.window_geom(), None);
    ctrl.remember_window([10, 20, 1360, 880]);
    assert_eq!(ctrl.window_geom(), Some([10, 20, 1360, 880]));
    let _ = std::fs::remove_dir_all(&dir);
}

struct RecHooks {
    notes: Arc<Mutex<Vec<String>>>,
    themes: Arc<Mutex<Vec<String>>>,
}

impl UiHooks for RecHooks {
    fn on_notify(&self, msg: &str) {
        if let Ok(mut g) = self.notes.lock() {
            g.push(msg.to_string());
        }
    }
    fn on_theme(&self, eff: &str) {
        if let Ok(mut g) = self.themes.lock() {
            g.push(eff.to_string());
        }
    }
}

#[test]
fn hooks_nhan_thong_bao_va_doi_theme() {
    let dir = temp_dir("hooks");
    let ctrl = make(AppMode::Trial, &dir).unwrap_or_else(|e| panic!("{e}"));
    let notes = Arc::new(Mutex::new(Vec::new()));
    let themes = Arc::new(Mutex::new(Vec::new()));
    ctrl.set_ui_hooks(Arc::new(RecHooks {
        notes: Arc::clone(&notes),
        themes: Arc::clone(&themes),
    }));
    ctrl.notify("SSD nóng: thử nghiệm");
    let _ = ctrl
        .call("notify_theme", &[json!("light")])
        .unwrap_or_else(|e| panic!("{e}"));
    let _ = ctrl
        .call("notify_theme", &[json!("dark")])
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        notes.lock().map(|g| g.clone()).unwrap_or_default(),
        vec!["SSD nóng: thử nghiệm".to_string()]
    );
    assert_eq!(
        themes.lock().map(|g| g.clone()).unwrap_or_default(),
        vec!["light".to_string(), "dark".to_string()]
    );
    // set_hidden cap nhat trang thai trong.
    ctrl.set_hidden(true);
    assert!(ctrl.is_hidden());
    ctrl.set_hidden(false);
    assert!(!ctrl.is_hidden());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cho_noi_ota_va_request_quit() {
    // Chua cai trigger -> false.
    astryx::app::clear_quit_trigger();
    astryx::app::clear_show_trigger();
    assert!(!astryx::app::request_quit());
    assert!(!astryx::app::request_show());

    let quit_hits = Arc::new(Mutex::new(0usize));
    let q = Arc::clone(&quit_hits);
    astryx::app::install_quit_trigger(Arc::new(move || {
        if let Ok(mut g) = q.lock() {
            *g += 1;
        }
    }));
    let show_hits = Arc::new(Mutex::new(0usize));
    let s = Arc::clone(&show_hits);
    astryx::app::install_show_trigger(Arc::new(move || {
        if let Ok(mut g) = s.lock() {
            *g += 1;
        }
    }));
    // Goi tu luong khac.
    let j = std::thread::spawn(|| {
        assert!(astryx::app::request_quit());
        assert!(astryx::app::request_show());
    });
    assert!(j.join().is_ok());
    assert_eq!(quit_hits.lock().map(|g| *g).unwrap_or(0), 1);
    assert_eq!(show_hits.lock().map(|g| *g).unwrap_or(0), 1);
    astryx::app::clear_quit_trigger();
    astryx::app::clear_show_trigger();
    assert!(!astryx::app::request_quit());
}
