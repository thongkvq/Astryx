//! Doc dong lenh cua ban Rust, tuong thich cac co cua ban Python.

use std::path::PathBuf;

use astryx_device::io::DeviceKind;

/// Cac co da doc tu dong lenh (khong gom ten chuong trinh).
#[derive(Debug, Clone, PartialEq)]
pub struct CliArgs {
    pub root: Option<PathBuf>,
    pub fixture: Option<PathBuf>,
    pub serve: bool,
    pub debug: bool,
    pub live: bool,
    pub allow_write: Vec<DeviceKind>,
    pub apply_saved: bool,
    pub tray: bool,
    pub quit: bool,
    pub autostart: Option<bool>,
    pub help: bool,
}

/// Doc danh sach tham so sau ten chuong trinh (`env::args().skip(1)`).
/// Gap `-h`/`--help` thi tra ve ngay voi `help = true`, bo qua phan con lai.
pub fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<CliArgs, String> {
    let mut out = CliArgs {
        root: None,
        fixture: None,
        serve: false,
        debug: false,
        live: false,
        allow_write: Vec::new(),
        apply_saved: false,
        tray: false,
        quit: false,
        autostart: None,
        help: false,
    };
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--serve" => out.serve = true,
            "--debug" => out.debug = true,
            "--live" => out.live = true,
            "--apply-saved" => out.apply_saved = true,
            "--tray" => out.tray = true,
            "--quit" => out.quit = true,
            "-h" | "--help" => {
                out.help = true;
                return Ok(out);
            }
            "--root" => {
                let v = next_value(&mut it, "--root")?;
                out.root = Some(PathBuf::from(v));
            }
            "--fixture" => {
                let v = next_value(&mut it, "--fixture")?;
                out.fixture = Some(PathBuf::from(v));
            }
            "--allow-write" => {
                let v = next_value(&mut it, "--allow-write")?;
                out.allow_write.push(parse_write_kind(&v)?);
            }
            "--autostart" => {
                let v = next_value(&mut it, "--autostart")?;
                out.autostart = Some(parse_autostart(&v)?);
            }
            other => {
                if let Some((flag, value)) = other.split_once('=') {
                    match flag {
                        "--root" => {
                            if value.is_empty() {
                                return Err("Thiếu giá trị sau --root".to_string());
                            }
                            out.root = Some(PathBuf::from(value));
                            continue;
                        }
                        "--fixture" => {
                            if value.is_empty() {
                                return Err("Thiếu giá trị sau --fixture".to_string());
                            }
                            out.fixture = Some(PathBuf::from(value));
                            continue;
                        }
                        "--allow-write" => {
                            out.allow_write.push(parse_write_kind(value)?);
                            continue;
                        }
                        "--autostart" => {
                            out.autostart = Some(parse_autostart(value)?);
                            continue;
                        }
                        _ => {}
                    }
                }
                return Err(format!("Tham số không hợp lệ: {other}"));
            }
        }
    }
    Ok(out)
}

/// Lay gia tri theo sau mot co nhan gia tri; thieu hoac gia tri trong nhu co
/// khac (bat dau bang '-') thi bao loi.
fn next_value<I: Iterator<Item = String>>(it: &mut I, flag: &str) -> Result<String, String> {
    match it.next() {
        Some(v) if !v.is_empty() && !v.starts_with('-') => Ok(v),
        _ => Err(format!("Thiếu giá trị sau {flag}")),
    }
}

fn parse_write_kind(name: &str) -> Result<DeviceKind, String> {
    crate::backend::devices::parse_write_kind(name)
}

fn parse_autostart(value: &str) -> Result<bool, String> {
    match value {
        "on" => Ok(true),
        "off" => Ok(false),
        other => Err(format!(
            "Giá trị --autostart không hợp lệ: {other} (chỉ nhận on hoặc off)."
        )),
    }
}

/// Noi dung tro giup ngan gon; ket thuc bang newline.
pub fn help_text() -> String {
    let mut s = String::new();
    s.push_str("Astryx (Rust)\n");
    s.push_str("  --root <dir>            Thư mục chứa web/ và assets/\n");
    s.push_str("  --fixture <file>        File JSON dữ liệu giả\n");
    s.push_str("  --serve                 Chỉ chạy HTTP + /__rpc và in URL\n");
    s.push_str("  --debug                 Bật DevTools (Windows)\n");
    s.push_str("  --live                  Dùng backend thật thay dữ liệu giả\n");
    s.push_str("  --allow-write <tên>     Mở khoá ghi thiết bị (turzx, mb-lcd, mb-led, ram-led, d5next, leakshield, fan, vga)\n");
    s.push_str("  --apply-saved           Nạp lại cấu hình đã áp dụng khi khởi động\n");
    s.push_str("  --tray                  Khởi động ẩn dưới khay hệ thống\n");
    s.push_str("  --quit                  Đóng Astryx đang chạy rồi thoát\n");
    s.push_str("  --autostart on|off      Bật/tắt khởi động cùng Windows\n");
    s.push_str("  -h, --help              In trợ giúp này\n");
    s
}

/// Trich dan mot tham so theo dung quy tac `subprocess.list2cmdline` cua Python.
/// Chi quote khi rong hoac co space/tab; nhan doi `\` truoc `"` va cuoi chuoi
/// khi da quote.
pub fn quote_windows_arg(arg: &str) -> String {
    let need_quote = arg.is_empty() || arg.contains(' ') || arg.contains('\t');
    let mut result = String::new();
    if need_quote {
        result.push('"');
    }
    let mut bs_count = 0usize;
    for c in arg.chars() {
        match c {
            '\\' => bs_count += 1,
            '"' => {
                for _ in 0..bs_count * 2 {
                    result.push('\\');
                }
                bs_count = 0;
                result.push_str("\\\"");
            }
            _ => {
                for _ in 0..bs_count {
                    result.push('\\');
                }
                bs_count = 0;
                result.push(c);
            }
        }
    }
    for _ in 0..bs_count {
        result.push('\\');
    }
    if need_quote {
        for _ in 0..bs_count {
            result.push('\\');
        }
        result.push('"');
    }
    result
}

/// Tao dong lenh Windows tu exe va cac tham so, giong
/// `subprocess.list2cmdline([exe] + args)`.
pub fn command_line(exe: &str, args: &[String]) -> String {
    let mut out = quote_windows_arg(exe);
    for a in args {
        out.push(' ');
        out.push_str(&quote_windows_arg(a));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(list: &[&str]) -> Result<CliArgs, String> {
        parse_args(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parse_all_flags() {
        let a = parse(&[
            "--root",
            "/r",
            "--fixture",
            "/f.json",
            "--serve",
            "--debug",
            "--live",
            "--allow-write",
            "fan",
            "--apply-saved",
            "--tray",
            "--quit",
            "--autostart",
            "on",
        ]);
        match a {
            Ok(v) => {
                assert_eq!(v.root, Some(PathBuf::from("/r")));
                assert_eq!(v.fixture, Some(PathBuf::from("/f.json")));
                assert!(v.serve && v.debug && v.live && v.apply_saved && v.tray && v.quit);
                assert_eq!(v.allow_write, vec![DeviceKind::Fan]);
                assert_eq!(v.autostart, Some(true));
                assert!(!v.help);
            }
            Err(e) => panic!("parse failed: {e}"),
        }
    }

    #[test]
    fn parse_equals_forms() {
        let a = parse(&[
            "--root=/r",
            "--fixture=/f.json",
            "--allow-write=fan",
            "--autostart=off",
        ]);
        match a {
            Ok(v) => {
                assert_eq!(v.root, Some(PathBuf::from("/r")));
                assert_eq!(v.fixture, Some(PathBuf::from("/f.json")));
                assert_eq!(v.allow_write, vec![DeviceKind::Fan]);
                assert_eq!(v.autostart, Some(false));
            }
            Err(e) => panic!("parse failed: {e}"),
        }
    }

    #[test]
    fn parse_missing_values() {
        assert!(parse(&["--root"]).is_err());
        assert!(parse(&["--fixture"]).is_err());
        assert!(parse(&["--allow-write"]).is_err());
        assert!(parse(&["--autostart"]).is_err());
        assert!(parse(&["--autostart=maybe"]).is_err());
        assert!(parse(&["--autostart", "on", "--root"]).is_err());
    }

    #[test]
    fn parse_invalid_kind_and_flag() {
        assert!(parse(&["--allow-write", "all"]).is_err());
        assert!(parse(&["--bogus"]).is_err());
        assert!(parse(&["file.txt"]).is_err());
    }

    #[test]
    fn parse_repeated_allow_write() {
        match parse(&["--allow-write", "fan", "--allow-write=turzx"]) {
            Ok(v) => assert_eq!(v.allow_write, vec![DeviceKind::Fan, DeviceKind::Turzx]),
            Err(e) => panic!("parse failed: {e}"),
        }
    }

    #[test]
    fn parse_help_stops_immediately() {
        match parse(&["--root", "/r", "--help", "--bogus"]) {
            Ok(v) => {
                assert!(v.help);
                assert_eq!(v.root, Some(PathBuf::from("/r")));
            }
            Err(e) => panic!("parse failed: {e}"),
        }
        match parse(&["-h", "junk"]) {
            Ok(v) => assert!(v.help),
            Err(e) => panic!("parse failed: {e}"),
        }
    }

    #[test]
    fn help_mentions_new_flags() {
        let h = help_text();
        assert!(h.ends_with('\n'));
        assert!(h.contains("--tray"));
        assert!(h.contains("--quit"));
        assert!(h.contains("--autostart on|off"));
    }

    #[test]
    fn quote_samples_match_python() {
        let cases: &[(&str, &str)] = &[
            ("C:\\Tool AI\\Agent PC\\Astryx.exe", "\"C:\\Tool AI\\Agent PC\\Astryx.exe\""),
            ("a b", "\"a b\""),
            ("a'b", "a'b"),
            ("a\"b", "a\\\"b"),
            ("a\\", "a\\"),
            ("a\\\"b", "a\\\\\\\"b"),
            ("", "\"\""),
            ("--tray", "--tray"),
            ("--root", "--root"),
            ("a\\\\", "a\\\\"),
            ("x y", "\"x y\""),
            ("C:\\Tool AI\\Astryx's App\\Astryx.exe", "\"C:\\Tool AI\\Astryx's App\\Astryx.exe\""),
        ];
        for (input, want) in cases {
            assert_eq!(&quote_windows_arg(input), want, "input={input:?}");
        }
    }

    #[test]
    fn command_line_sample_matches_python() {
        let got = command_line(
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
    }
}
