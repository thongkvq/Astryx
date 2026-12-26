//! Test cho mode, cli va autostart (task-55). Khong dung Windows, khong mo cong.

use std::path::{Path, PathBuf};

use astryx::autostart;
use astryx::cli;
use astryx::mode::{self, AppMode};
use astryx_device::io::DeviceKind;

fn parse(list: &[&str]) -> Result<cli::CliArgs, String> {
    cli::parse_args(list.iter().map(|s| s.to_string()))
}

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "astryx-task55-{}-{}",
        std::process::id(),
        label
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

// ------------------------------------------------------------------ mode --

#[test]
fn decide_mode_exhaustive() {
    assert_eq!(mode::decide_mode(None, false, false), AppMode::Trial);
    assert_eq!(mode::decide_mode(Some(""), false, false), AppMode::Trial);
    assert_eq!(mode::decide_mode(Some("full"), false, false), AppMode::Full);
    assert_eq!(
        mode::decide_mode(Some("  full\n"), false, false),
        AppMode::Full
    );
    assert_eq!(mode::decide_mode(Some("Full"), false, false), AppMode::Trial);
    assert_eq!(
        mode::decide_mode(Some("full2"), false, false),
        AppMode::Trial
    );
    assert_eq!(
        mode::decide_mode(Some("full "), false, false),
        AppMode::Full
    );
    // Fixture hoac --serve luon bat lai ban thu.
    assert_eq!(mode::decide_mode(Some("full"), true, false), AppMode::Trial);
    assert_eq!(mode::decide_mode(Some("full"), false, true), AppMode::Trial);
    assert_eq!(mode::decide_mode(Some("full"), true, true), AppMode::Trial);
}

#[test]
fn mode_file_path_and_read() {
    let dir = temp_dir("modefile");
    assert_eq!(mode::mode_file_path(&dir), dir.join("astryx.mode"));
    // Chua co thu muc/file -> None (khong panic).
    assert_eq!(mode::read_mode_file(&dir), None);
    assert!(std::fs::create_dir_all(&dir).is_ok());
    assert_eq!(mode::read_mode_file(&dir), None);
    assert!(std::fs::write(mode::mode_file_path(&dir), b"  full\n").is_ok());
    assert_eq!(mode::read_mode_file(&dir).as_deref(), Some("  full\n"));
    // Byte khong phai UTF-8 -> None.
    assert!(std::fs::write(mode::mode_file_path(&dir), [0xff, 0xfe, 0x00]).is_ok());
    assert_eq!(mode::read_mode_file(&dir), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn data_dir_with_fallback_chains() {
    let appdata = Path::new("/appdata");
    let home = Path::new("/home/u");
    let temp = Path::new("/tmp");

    assert_eq!(
        mode::data_dir_with(AppMode::Trial, Some(appdata), Some(home), temp),
        PathBuf::from("/appdata/Astryx-rs")
    );
    assert_eq!(
        mode::data_dir_with(AppMode::Full, Some(appdata), Some(home), temp),
        PathBuf::from("/appdata/Astryx")
    );
    assert_eq!(
        mode::data_dir_with(AppMode::Trial, None, Some(home), temp),
        PathBuf::from("/home/u/.config/astryx-rs")
    );
    assert_eq!(
        mode::data_dir_with(AppMode::Full, None, Some(home), temp),
        PathBuf::from("/home/u/.config/astryx")
    );
    assert_eq!(
        mode::data_dir_with(AppMode::Trial, None, None, temp),
        PathBuf::from("/tmp/astryx-rs")
    );
    assert_eq!(
        mode::data_dir_with(AppMode::Full, None, None, temp),
        PathBuf::from("/tmp/astryx")
    );
    // Ung vien rong coi nhu khong co.
    assert_eq!(
        mode::data_dir_with(
            AppMode::Trial,
            Some(Path::new("")),
            Some(Path::new("")),
            temp
        ),
        PathBuf::from("/tmp/astryx-rs")
    );
    assert_eq!(
        mode::data_dir_with(AppMode::Full, Some(Path::new("")), Some(home), temp),
        PathBuf::from("/home/u/.config/astryx")
    );
}

#[test]
fn data_dir_from_env_respects_env() {
    let trial = mode::data_dir_from_env(AppMode::Trial);
    let full = mode::data_dir_from_env(AppMode::Full);
    match std::env::var_os("APPDATA") {
        Some(v) if !v.is_empty() => {
            assert_eq!(trial, PathBuf::from(v).join("Astryx-rs"));
        }
        _ => match std::env::var_os("HOME") {
            Some(v) if !v.is_empty() => {
                assert_eq!(trial, PathBuf::from(v).join(".config").join("astryx-rs"));
            }
            _ => {
                assert_eq!(trial, std::env::temp_dir().join("astryx-rs"));
            }
        },
    }
    match std::env::var_os("APPDATA") {
        Some(v) if !v.is_empty() => {
            assert_eq!(full, PathBuf::from(v).join("Astryx"));
        }
        _ => match std::env::var_os("HOME") {
            Some(v) if !v.is_empty() => {
                assert_eq!(full, PathBuf::from(v).join(".config").join("astryx"));
            }
            _ => {
                assert_eq!(full, std::env::temp_dir().join("astryx"));
            }
        },
    }
}

#[test]
fn legacy_config_with_cases() {
    assert_eq!(
        mode::legacy_config_with(Some(Path::new("/appdata"))),
        Some(PathBuf::from("/appdata/RogLcdStudio/config.json"))
    );
    assert_eq!(mode::legacy_config_with(None), None);
    assert_eq!(mode::legacy_config_with(Some(Path::new(""))), None);
}

#[test]
fn process_check_and_elevation_rules() {
    assert!(!mode::needs_process_check(AppMode::Trial, false));
    assert!(mode::needs_process_check(AppMode::Trial, true));
    assert!(mode::needs_process_check(AppMode::Full, false));
    assert!(mode::needs_process_check(AppMode::Full, true));

    assert!(mode::needs_elevation(AppMode::Full, false, false, false));
    assert!(!mode::needs_elevation(AppMode::Full, true, false, false));
    assert!(!mode::needs_elevation(AppMode::Full, false, true, false));
    assert!(!mode::needs_elevation(AppMode::Full, false, false, true));
    assert!(!mode::needs_elevation(AppMode::Trial, false, false, false));
}

// ------------------------------------------------------------------- cli --

#[test]
fn cli_defaults_and_flags() {
    match parse(&[]) {
        Ok(v) => {
            assert_eq!(v.root, None);
            assert_eq!(v.fixture, None);
            assert!(!v.serve && !v.debug && !v.live && !v.apply_saved);
            assert!(!v.tray && !v.quit && !v.help);
            assert!(v.allow_write.is_empty());
            assert_eq!(v.autostart, None);
        }
        Err(e) => panic!("parse rong loi: {e}"),
    }
    match parse(&[
        "--root", "/r", "--fixture", "/f.json", "--serve", "--debug", "--live",
        "--allow-write", "mb-lcd", "--apply-saved", "--tray", "--quit", "--autostart", "on",
    ]) {
        Ok(v) => {
            assert_eq!(v.root, Some(PathBuf::from("/r")));
            assert_eq!(v.fixture, Some(PathBuf::from("/f.json")));
            assert!(v.serve && v.debug && v.live && v.apply_saved && v.tray && v.quit);
            assert_eq!(v.allow_write, vec![DeviceKind::MbLcd]);
            assert_eq!(v.autostart, Some(true));
            assert!(!v.help);
        }
        Err(e) => panic!("parse day du loi: {e}"),
    }
}

#[test]
fn cli_equals_forms() {
    match parse(&[
        "--root=/r",
        "--fixture=/f.json",
        "--allow-write=fan",
        "--autostart=off",
    ]) {
        Ok(v) => {
            assert_eq!(v.root, Some(PathBuf::from("/r")));
            assert_eq!(v.fixture, Some(PathBuf::from("/f.json")));
            assert_eq!(v.allow_write, vec![DeviceKind::Fan]);
            assert_eq!(v.autostart, Some(false));
        }
        Err(e) => panic!("parse dang = loi: {e}"),
    }
    // Khop giua hai dang.
    match (parse(&["--root", "/x", "--autostart", "on"]), parse(&["--root=/x", "--autostart=on"])) {
        (Ok(a), Ok(b)) => assert_eq!(a, b),
        _ => panic!("hai dang khong khop"),
    }
}

#[test]
fn cli_autostart_values() {
    assert_eq!(parse(&["--autostart", "off"]).ok().and_then(|v| v.autostart), Some(false));
    assert_eq!(parse(&["--autostart=on"]).ok().and_then(|v| v.autostart), Some(true));
    assert!(parse(&["--autostart"]).is_err());
    assert!(parse(&["--autostart="]).is_err());
    assert!(parse(&["--autostart", "maybe"]).is_err());
    assert!(parse(&["--autostart=on=off"]).is_err());
    assert!(parse(&["--autostart", "on", "--autostart"]).is_err());
}

#[test]
fn cli_missing_values_and_invalid() {
    assert!(parse(&["--root"]).is_err());
    assert!(parse(&["--root="]).is_err());
    assert!(parse(&["--fixture"]).is_err());
    assert!(parse(&["--fixture="]).is_err());
    assert!(parse(&["--allow-write"]).is_err());
    assert!(parse(&["--allow-write", "all"]).is_err());
    assert!(parse(&["--allow-write=all"]).is_err());
    assert!(parse(&["--root", "/x", "--fixture"]).is_err());
    // Co la va tham so vi tri -> Err.
    assert!(parse(&["--bogus"]).is_err());
    assert!(parse(&["something"]).is_err());
    match parse(&["--bogus"]) {
        Err(e) => assert!(e.contains("--bogus")),
        Ok(_) => panic!("co la khong bi tu choi"),
    }
}

#[test]
fn cli_repeated_allow_write() {
    match parse(&["--allow-write", "fan", "--allow-write=mb-led", "--allow-write", "fan"]) {
        Ok(v) => assert_eq!(
            v.allow_write,
            vec![DeviceKind::Fan, DeviceKind::MbLed, DeviceKind::Fan]
        ),
        Err(e) => panic!("allow-write lap lai loi: {e}"),
    }
}

#[test]
fn cli_help_stops_immediately() {
    match parse(&["--root", "/r", "--help", "--khong-ton-tai", "--root"]) {
        Ok(v) => {
            assert!(v.help);
            assert_eq!(v.root, Some(PathBuf::from("/r")));
        }
        Err(e) => panic!("--help phai tra ve ngay: {e}"),
    }
    match parse(&["-h", "--bogus"]) {
        Ok(v) => assert!(v.help),
        Err(e) => panic!("-h phai tra ve ngay: {e}"),
    }
    // Loi truoc --help van bao loi.
    assert!(parse(&["--bogus", "--help"]).is_err());
}

#[test]
fn cli_help_text_content() {
    let h = cli::help_text();
    assert!(h.ends_with('\n'));
    assert!(h.contains("--root <dir>"));
    assert!(h.contains("--fixture <file>"));
    assert!(h.contains("--serve"));
    assert!(h.contains("--debug"));
    assert!(h.contains("--live"));
    assert!(h.contains("--allow-write <tên>"));
    assert!(h.contains("--apply-saved"));
    assert!(h.contains("--tray"));
    assert!(h.contains("--quit"));
    assert!(h.contains("--autostart on|off"));
    assert!(h.contains("-h, --help"));
}

#[test]
fn cli_quote_windows_arg_matches_python() {
    // Mau lay truc tiep tu `subprocess.list2cmdline([arg])` cua Python.
    let cases: &[(&str, &str)] = &[
        (
            "C:\\Tool AI\\Agent PC\\Astryx.exe",
            "\"C:\\Tool AI\\Agent PC\\Astryx.exe\"",
        ),
        ("a b", "\"a b\""),
        ("a'b", "a'b"),
        ("a\"b", "a\\\"b"),
        ("a\\", "a\\"),
        ("a\\\\", "a\\\\"),
        ("a\\\"b", "a\\\\\\\"b"),
        ("", "\"\""),
        ("--tray", "--tray"),
        ("--root", "--root"),
        ("x y", "\"x y\""),
        (
            "C:\\Tool AI\\Astryx's App\\Astryx.exe",
            "\"C:\\Tool AI\\Astryx's App\\Astryx.exe\"",
        ),
        ("a b\\", "\"a b\\\\\""),
        ("a\\b", "a\\b"),
        ("a\"b c", "\"a\\\"b c\""),
        ("a\tb", "\"a\tb\""),
        ("a\\\"b c\\", "\"a\\\\\\\"b c\\\\\""),
        ("C:\\Tool AI\\Agent PC\\", "\"C:\\Tool AI\\Agent PC\\\\\""),
    ];
    for (input, want) in cases {
        assert_eq!(
            &cli::quote_windows_arg(input),
            want,
            "quote_windows_arg({input:?})"
        );
    }
}

#[test]
fn cli_command_line_matches_python() {
    let got = cli::command_line(
        "C:\\Tool AI\\Agent PC\\Astryx.exe",
        &[
            "--tray".to_string(),
            "C:\\Tool AI\\Astryx's App".to_string(),
        ],
    );
    assert_eq!(
        got,
        "\"C:\\Tool AI\\Agent PC\\Astryx.exe\" --tray \"C:\\Tool AI\\Astryx's App\""
    );
    // Khong co tham so -> chi exe.
    assert_eq!(
        cli::command_line("C:\\Astryx.exe", &[]),
        "C:\\Astryx.exe"
    );
    assert_eq!(cli::command_line("", &[]), "\"\"");
    // Tham so rong van duoc quote.
    assert_eq!(
        cli::command_line("a", &[String::new()]),
        "a \"\""
    );
}

// ------------------------------------------------------------- autostart --

#[test]
fn autostart_ps_quote() {
    assert_eq!(autostart::ps_quote("Astryx"), "'Astryx'");
    assert_eq!(autostart::ps_quote("a'b"), "'a''b'");
    assert_eq!(
        autostart::ps_quote("C:\\Tool AI\\Astryx's App"),
        "'C:\\Tool AI\\Astryx''s App'"
    );
}

#[test]
fn autostart_script_enable_matches_python() {
    // Mau lay tu Python (tray.set_autostart(True) voi launch_command gia).
    let exe = "C:\\Tool AI\\Astryx's App\\Astryx.exe";
    let wd = "C:\\Tool AI\\Astryx's App";
    let want = r#"
$ErrorActionPreference = 'Stop'
$user = [System.Security.Principal.WindowsIdentity]::GetCurrent().Name
$a = New-ScheduledTaskAction -Execute 'C:\Tool AI\Astryx''s App\Astryx.exe' -Argument '--tray' -WorkingDirectory 'C:\Tool AI\Astryx''s App'
$t = New-ScheduledTaskTrigger -AtLogOn -User $user
$t.Delay = 'PT20S'
$p = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Highest
$s = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew
Register-ScheduledTask -TaskName 'Astryx' -Action $a -Trigger $t -Principal $p -Settings $s -Description 'Astryx - ROG hardware control' -Force | Out-Null
"#;
    assert_eq!(autostart::script_enable(exe, "--tray", wd), want);

    // Mau thu hai: chi co dau cach, khong co nhay don.
    let exe2 = "C:\\Tool AI\\Agent PC\\Astryx.exe";
    let wd2 = "C:\\Tool AI\\Agent PC";
    let want2 = r#"
$ErrorActionPreference = 'Stop'
$user = [System.Security.Principal.WindowsIdentity]::GetCurrent().Name
$a = New-ScheduledTaskAction -Execute 'C:\Tool AI\Agent PC\Astryx.exe' -Argument '--tray' -WorkingDirectory 'C:\Tool AI\Agent PC'
$t = New-ScheduledTaskTrigger -AtLogOn -User $user
$t.Delay = 'PT20S'
$p = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Highest
$s = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew
Register-ScheduledTask -TaskName 'Astryx' -Action $a -Trigger $t -Principal $p -Settings $s -Description 'Astryx - ROG hardware control' -Force | Out-Null
"#;
    assert_eq!(autostart::script_enable(exe2, "--tray", wd2), want2);

    // Bat dau va ket thuc bang newline, dung nhu chuoi ba nhay Python.
    let s = autostart::script_enable(exe2, "--tray", wd2);
    assert!(s.starts_with('\n'));
    assert!(s.ends_with('\n'));
    assert!(!s.ends_with("\n\n"));
    assert_eq!(s.matches('\n').count(), 9);
}

#[test]
fn autostart_script_disable_matches_python() {
    assert_eq!(
        autostart::script_disable(),
        "Unregister-ScheduledTask -TaskName 'Astryx' -Confirm:$false -ErrorAction Stop"
    );
}

#[test]
fn autostart_base64_utf16le_matches_python() {
    // Mau tu `base64.b64encode(s.encode("utf-16-le"))`.
    let cases: &[(&str, &str)] = &[
        ("", ""),
        ("abc", "YQBiAGMA"),
        ("Astryx", "QQBzAHQAcgB5AHgA"),
        ("xin chào", "eABpAG4AIABjAGgA4ABvAA=="),
        ("a'b", "YQAnAGIA"),
        ("😀", "PdgA3g=="),
    ];
    for (input, want) in cases {
        assert_eq!(
            &autostart::base64_utf16le(input),
            want,
            "base64_utf16le({input:?})"
        );
    }
}

#[test]
fn autostart_powershell_and_schtasks_commands() {
    assert_eq!(
        autostart::powershell_command("abc"),
        vec![
            "powershell".to_string(),
            "-NoProfile".to_string(),
            "-NonInteractive".to_string(),
            "-EncodedCommand".to_string(),
            "YQBiAGMA".to_string(),
        ]
    );
    assert_eq!(
        autostart::schtasks_query_args(),
        vec![
            "schtasks".to_string(),
            "/Query".to_string(),
            "/TN".to_string(),
            "Astryx".to_string(),
        ]
    );
    assert_eq!(autostart::launch_command_args().0, "--tray");
    assert_eq!(autostart::TASK_NAME, "Astryx");
}

#[test]
fn autostart_linux_behaviour() {
    // Trial bi chan tren moi he dieu hanh, khong dung toi task.
    for on in [true, false] {
        assert_eq!(
            autostart::set_autostart(AppMode::Trial, on),
            Err("Bản thử không đổi mục tự chạy".to_string())
        );
    }
    #[cfg(not(windows))]
    {
        assert!(!autostart::autostart_enabled());
        for on in [true, false] {
            assert_eq!(
                autostart::set_autostart(AppMode::Full, on),
                Err("Chỉ hỗ trợ Windows.".to_string())
            );
        }
    }
}
