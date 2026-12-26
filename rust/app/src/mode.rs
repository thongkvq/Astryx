//! Cac che do chay (ban thu / ban day du).

use std::path::{Path, PathBuf};

/// Hai che do phan phoi: ban thu (mac dinh) va ban day du.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppMode {
    Trial,
    Full,
}

/// Quyet dinh che do: chi co file `astryx.mode` ghi dung `full` (sau khi bo
/// khoang trang hai dau) moi la Full; co fixture hoac `--serve` luon la Trial.
pub fn decide_mode(
    mode_file_content: Option<&str>,
    has_fixture: bool,
    has_serve: bool,
) -> AppMode {
    if has_fixture || has_serve {
        return AppMode::Trial;
    }
    match mode_file_content {
        Some(s) if s.trim() == "full" => AppMode::Full,
        _ => AppMode::Trial,
    }
}

/// Chon backend that hay du lieu mau: `--live` luon that; ban day du (Full) luon
/// that ke ca mo thang/--tray/tu chay; ban thu khong co `--live` van du lieu mau.
pub fn use_live_backend(mode: AppMode, live: bool) -> bool {
    live || mode == AppMode::Full
}

/// File danh dau che do nam canh exe: `<exe_dir>/astryx.mode`.
pub fn mode_file_path(exe_dir: &Path) -> PathBuf {
    exe_dir.join("astryx.mode")
}

/// Doc noi dung file danh dau che do (UTF-8). Thieu file hoac doc loi -> None.
pub fn read_mode_file(exe_dir: &Path) -> Option<String> {
    std::fs::read_to_string(mode_file_path(exe_dir)).ok()
}

/// Thu muc du lieu theo che do, tu cac ung vien cho san:
/// - Trial: `<appdata>/Astryx-rs`, `<home>/.config/astryx-rs`, `<temp>/astryx-rs`
/// - Full:  `<appdata>/Astryx`,    `<home>/.config/astryx`,    `<temp>/astryx`
/// Ung vien rong/khong co bi bo qua, giong `backend::system::default_data_dir`.
pub fn data_dir_with(
    mode: AppMode,
    appdata: Option<&Path>,
    home: Option<&Path>,
    temp: &Path,
) -> PathBuf {
    let (app_leaf, home_leaf) = match mode {
        AppMode::Trial => ("Astryx-rs", "astryx-rs"),
        AppMode::Full => ("Astryx", "astryx"),
    };
    if let Some(p) = appdata {
        if !p.as_os_str().is_empty() {
            return p.join(app_leaf);
        }
    }
    if let Some(p) = home {
        if !p.as_os_str().is_empty() {
            return p.join(".config").join(home_leaf);
        }
    }
    temp.join(home_leaf)
}

/// Thu muc du lieu theo che do, lay cac ung vien tu bien moi truong.
pub fn data_dir_from_env(mode: AppMode) -> PathBuf {
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let temp = std::env::temp_dir();
    data_dir_with(mode, appdata.as_deref(), home.as_deref(), &temp)
}

/// Duong dan cau hinh cu cua ban Python (`%APPDATA%/RogLcdStudio/config.json`).
/// Chi doc, khong bao gio ghi; appdata rong/khong co -> None.
pub fn legacy_config_with(appdata: Option<&Path>) -> Option<PathBuf> {
    let a = appdata?;
    if a.as_os_str().is_empty() {
        return None;
    }
    Some(a.join("RogLcdStudio").join("config.json"))
}

/// Full phai kiem tra tien trinh `Astryx.exe` thu muc khac, ke ca khong co
/// `--allow-write`; Trial chi kiem tra khi nguoi dung mo khoa ghi.
pub fn needs_process_check(mode: AppMode, allow_write_nonempty: bool) -> bool {
    mode == AppMode::Full || allow_write_nonempty
}

/// Full can quyen cao nhat (tru khi da admin, dang thoat, hoac dang hoi tro giup).
pub fn needs_elevation(mode: AppMode, is_admin: bool, quit: bool, help: bool) -> bool {
    mode == AppMode::Full && !is_admin && !quit && !help
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decide_mode_cases() {
        assert_eq!(decide_mode(None, false, false), AppMode::Trial);
        assert_eq!(decide_mode(Some(""), false, false), AppMode::Trial);
        assert_eq!(decide_mode(Some("full"), false, false), AppMode::Full);
        assert_eq!(decide_mode(Some("  full\n"), false, false), AppMode::Full);
        assert_eq!(decide_mode(Some("Full"), false, false), AppMode::Trial);
        assert_eq!(decide_mode(Some("full2"), false, false), AppMode::Trial);
        assert_eq!(decide_mode(Some("full "), false, false), AppMode::Full);
        assert_eq!(decide_mode(Some("full"), true, false), AppMode::Trial);
        assert_eq!(decide_mode(Some("full"), false, true), AppMode::Trial);
    }

    #[test]
    fn use_live_backend_du_to_hop_va_fixture_serve() {
        assert!(!use_live_backend(AppMode::Trial, false));
        assert!(use_live_backend(AppMode::Trial, true));
        assert!(use_live_backend(AppMode::Full, false));
        assert!(use_live_backend(AppMode::Full, true));

        // astryx.mode = full nhung co --fixture / --serve -> Trial -> du lieu mau.
        let fixture = decide_mode(Some("full"), true, false);
        assert_eq!(fixture, AppMode::Trial);
        assert!(!use_live_backend(fixture, false));
        let serve = decide_mode(Some("full"), false, true);
        assert_eq!(serve, AppMode::Trial);
        assert!(!use_live_backend(serve, false));
        // --serve --live van la Trial (nhung --live ep backend that).
        assert!(use_live_backend(serve, true));

        // Khong co --fixture/--serve: full thuc su.
        let full = decide_mode(Some("full"), false, false);
        assert_eq!(full, AppMode::Full);
        assert!(use_live_backend(full, false));
        let trial = decide_mode(None, false, false);
        assert_eq!(trial, AppMode::Trial);
        assert!(!use_live_backend(trial, false));
    }

    #[test]
    fn data_dir_cases() {
        let appdata = Path::new("/appdata");
        let home = Path::new("/home/u");
        let temp = Path::new("/tmp");
        assert_eq!(
            data_dir_with(AppMode::Trial, Some(appdata), Some(home), temp),
            PathBuf::from("/appdata/Astryx-rs")
        );
        assert_eq!(
            data_dir_with(AppMode::Full, Some(appdata), Some(home), temp),
            PathBuf::from("/appdata/Astryx")
        );
        assert_eq!(
            data_dir_with(AppMode::Trial, None, Some(home), temp),
            PathBuf::from("/home/u/.config/astryx-rs")
        );
        assert_eq!(
            data_dir_with(AppMode::Full, None, Some(home), temp),
            PathBuf::from("/home/u/.config/astryx")
        );
        assert_eq!(
            data_dir_with(AppMode::Trial, None, None, temp),
            PathBuf::from("/tmp/astryx-rs")
        );
        assert_eq!(
            data_dir_with(AppMode::Full, None, None, temp),
            PathBuf::from("/tmp/astryx")
        );
        assert_eq!(
            data_dir_with(AppMode::Full, Some(Path::new("")), Some(Path::new("")), temp),
            PathBuf::from("/tmp/astryx")
        );
    }

    #[test]
    fn legacy_config_cases() {
        assert_eq!(
            legacy_config_with(Some(Path::new("/appdata"))),
            Some(PathBuf::from("/appdata/RogLcdStudio/config.json"))
        );
        assert_eq!(legacy_config_with(None), None);
        assert_eq!(legacy_config_with(Some(Path::new(""))), None);
    }

    #[test]
    fn process_check_and_elevation_cases() {
        assert!(!needs_process_check(AppMode::Trial, false));
        assert!(needs_process_check(AppMode::Trial, true));
        assert!(needs_process_check(AppMode::Full, false));
        assert!(needs_process_check(AppMode::Full, true));

        assert!(needs_elevation(AppMode::Full, false, false, false));
        assert!(!needs_elevation(AppMode::Full, true, false, false));
        assert!(!needs_elevation(AppMode::Full, false, true, false));
        assert!(!needs_elevation(AppMode::Full, false, false, true));
        assert!(!needs_elevation(AppMode::Trial, false, false, false));
    }

    #[test]
    fn mode_file_roundtrip_and_missing() {
        let dir = std::env::temp_dir().join(format!("astryx-mode-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(read_mode_file(&dir), None);
        assert!(std::fs::create_dir_all(&dir).is_ok());
        assert_eq!(mode_file_path(&dir), dir.join("astryx.mode"));
        assert!(std::fs::write(mode_file_path(&dir), b"full\n").is_ok());
        assert_eq!(read_mode_file(&dir).as_deref(), Some("full\n"));
        // Byte khong phai UTF-8 -> None.
        assert!(std::fs::write(mode_file_path(&dir), [0xff, 0xfe]).is_ok());
        assert_eq!(read_mode_file(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn data_dir_from_env_uses_env_fallbacks() {
        let trial = data_dir_from_env(AppMode::Trial);
        let full = data_dir_from_env(AppMode::Full);
        match std::env::var_os("APPDATA") {
            Some(v) if !v.is_empty() => {
                let base = PathBuf::from(v);
                assert_eq!(trial, base.join("Astryx-rs"));
                assert_eq!(full, base.join("Astryx"));
            }
            _ => match std::env::var_os("HOME") {
                Some(v) if !v.is_empty() => {
                    let base = PathBuf::from(v).join(".config");
                    assert_eq!(trial, base.join("astryx-rs"));
                    assert_eq!(full, base.join("astryx"));
                }
                _ => {
                    let temp = std::env::temp_dir();
                    assert_eq!(trial, temp.join("astryx-rs"));
                    assert_eq!(full, temp.join("astryx"));
                }
            },
        }
    }
}
