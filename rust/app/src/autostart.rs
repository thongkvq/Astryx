//! Tu chay cung Windows (Task Scheduler), tuong thich `tray.py` cua ban Python.

use crate::mode::AppMode;

/// Ten task trong Task Scheduler.
pub const TASK_NAME: &str = "Astryx";

/// Tham so chay app an duoi khay.
pub const LAUNCH_ARGS: &str = "--tray";

/// Trich dan chuoi cho PowerShell trong nhay don.
pub fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Script PowerShell tao task `Astryx` (giong `set_autostart(True)` cua Python).
/// Bat dau va ket thuc bang newline, giong chuoi ba nhay cua Python.
pub fn script_enable(exe: &str, args: &str, wd: &str) -> String {
    format!(
        "\n$ErrorActionPreference = 'Stop'\n\
         $user = [System.Security.Principal.WindowsIdentity]::GetCurrent().Name\n\
         $a = New-ScheduledTaskAction -Execute {} -Argument {} -WorkingDirectory {}\n\
         $t = New-ScheduledTaskTrigger -AtLogOn -User $user\n\
         $t.Delay = 'PT20S'\n\
         $p = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Highest\n\
         $s = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew\n\
         Register-ScheduledTask -TaskName {} -Action $a -Trigger $t -Principal $p -Settings $s -Description 'Astryx - ROG hardware control' -Force | Out-Null\n",
        ps_quote(exe),
        ps_quote(args),
        ps_quote(wd),
        ps_quote(TASK_NAME),
    )
}

/// Script PowerShell xoa task `Astryx`.
pub fn script_disable() -> String {
    format!(
        "Unregister-ScheduledTask -TaskName {} -Confirm:$false -ErrorAction Stop",
        ps_quote(TASK_NAME)
    )
}

/// Ma hoa base64 chuan RFC 4648 (co padding `=`) cua chuoi UTF-16LE.
pub fn base64_utf16le(s: &str) -> String {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bytes = Vec::with_capacity(s.len() * 2);
    for u in s.encode_utf16() {
        bytes.push((u & 0xff) as u8);
        bytes.push((u >> 8) as u8);
    }
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[((n >> 18) & 63) as usize] as char);
        out.push(ALPHABET[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Lenh PowerShell chay script bang `-EncodedCommand`.
pub fn powershell_command(script: &str) -> Vec<String> {
    vec![
        "powershell".to_string(),
        "-NoProfile".to_string(),
        "-NonInteractive".to_string(),
        "-EncodedCommand".to_string(),
        base64_utf16le(script),
    ]
}

/// Boc script de loi ra stdout dang chu thuong: voi `-EncodedCommand`, stderr
/// cua PowerShell la XML (`#< CLIXML`), khong dua cho nguoi dung doc duoc.
pub fn script_with_plain_error(script: &str) -> String {
    format!(
        "$ProgressPreference = 'SilentlyContinue'\n\
         [Console]::OutputEncoding = [Text.Encoding]::UTF8\n\
         try {{\n{script}\n}} catch {{ [Console]::Out.Write($_.Exception.Message); exit 1 }}\n"
    )
}

/// Cau loi cho nguoi dung: uu tien stdout, bo qua stderr dang CLIXML.
pub fn error_text(stdout: &str, stderr: &str, fallback: &str) -> String {
    let (out, err) = (stdout.trim(), stderr.trim());
    if !out.is_empty() {
        out.to_string()
    } else if !err.is_empty() && !err.starts_with("#< CLIXML") {
        err.to_string()
    } else {
        fallback.to_string()
    }
}

/// Tham so hoi task `Astryx` trong Task Scheduler.
pub fn schtasks_query_args() -> Vec<String> {
    vec![
        "schtasks".to_string(),
        "/Query".to_string(),
        "/TN".to_string(),
        TASK_NAME.to_string(),
    ]
}

/// Tham so chay app an duoi khay (giong `tray.launch_command` ban frozen:
/// exe, `--tray`, thu muc exe). Phan thu hai khong dung; giu chu ky cu.
pub fn launch_command_args() -> (&'static str, &'static str) {
    (LAUNCH_ARGS, "")
}

/// Kiem tra task `Astryx` co trong Task Scheduler khong.
/// Khong phai Windows -> false. Windows: chay `schtasks` toi da 15 giay.
pub fn autostart_enabled() -> bool {
    imp::autostart_enabled()
}

/// Bat/tat tu chay cung Windows. Ban thu khong duoc doi; chi Windows moi chay.
pub fn set_autostart(mode: AppMode, on: bool) -> Result<(), String> {
    if mode == AppMode::Trial {
        return Err("Bản thử không đổi mục tự chạy".to_string());
    }
    imp::set_autostart_win(on)
}

#[cfg(not(windows))]
mod imp {
    pub fn autostart_enabled() -> bool {
        false
    }

    pub fn set_autostart_win(_on: bool) -> Result<(), String> {
        Err("Chỉ hỗ trợ Windows.".to_string())
    }
}

#[cfg(windows)]
mod imp {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Output, Stdio};
    use std::time::{Duration, Instant};

    use super::{
        error_text, powershell_command, schtasks_query_args, script_disable, script_enable,
        script_with_plain_error,
    };

    // CREATE_NO_WINDOW: khong nhay cua so console khi chay schtasks/powershell.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// Chay lenh voi han gio (ms). `capture` = true thi giu stdout/stderr.
    fn run_command(cmd: &mut Command, timeout_ms: u64, capture: bool) -> Result<Output, String> {
        cmd.stdin(Stdio::null());
        if capture {
            cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        } else {
            cmd.stdout(Stdio::null()).stderr(Stdio::null());
        }
        cmd.creation_flags(CREATE_NO_WINDOW);
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        loop {
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err("Hết thời gian chờ lệnh Windows.".to_string());
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
                Err(e) => {
                    let _ = child.kill();
                    return Err(e.to_string());
                }
            }
        }
        child.wait_with_output().map_err(|e| e.to_string())
    }

    fn run_args(argv: &[String], timeout_ms: u64, capture: bool) -> Result<Output, String> {
        let Some((program, rest)) = argv.split_first() else {
            return Err("Lệnh rỗng.".to_string());
        };
        let mut cmd = Command::new(program);
        cmd.args(rest);
        run_command(&mut cmd, timeout_ms, capture)
    }

    pub fn autostart_enabled() -> bool {
        match run_args(&schtasks_query_args(), 15_000, false) {
            Ok(out) => out.status.success(),
            Err(_) => false,
        }
    }

    pub fn set_autostart_win(on: bool) -> Result<(), String> {
        if !on {
            let argv = powershell_command(&script_with_plain_error(&script_disable()));
            let out = run_args(&argv, 30_000, true)?;
            if !out.status.success() && autostart_enabled() {
                return Err(error_text(
                    &String::from_utf8_lossy(&out.stdout),
                    &String::from_utf8_lossy(&out.stderr),
                    "Không xoá được task.",
                ));
            }
            return Ok(());
        }
        let exe = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .into_owned();
        let wd = std::path::Path::new(&exe)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let script = script_enable(&exe, super::LAUNCH_ARGS, &wd);
        let argv = powershell_command(&script_with_plain_error(&script));
        let out = run_args(&argv, 30_000, true)?;
        if !out.status.success() {
            return Err(error_text(
                &String::from_utf8_lossy(&out.stdout),
                &String::from_utf8_lossy(&out.stderr),
                "Không tạo được task (cần quyền Admin).",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ps_quote_doubles_single_quotes() {
        assert_eq!(ps_quote("Astryx"), "'Astryx'");
        assert_eq!(ps_quote("a'b"), "'a''b'");
    }

    #[test]
    fn script_disable_exact() {
        assert_eq!(
            script_disable(),
            "Unregister-ScheduledTask -TaskName 'Astryx' -Confirm:$false -ErrorAction Stop"
        );
    }

    #[test]
    fn base64_samples() {
        assert_eq!(base64_utf16le(""), "");
        assert_eq!(base64_utf16le("abc"), "YQBiAGMA");
        assert_eq!(base64_utf16le("Astryx"), "QQBzAHQAcgB5AHgA");
        assert_eq!(base64_utf16le("xin chào"), "eABpAG4AIABjAGgA4ABvAA==");
        assert_eq!(base64_utf16le("a'b"), "YQAnAGIA");
        assert_eq!(base64_utf16le("😀"), "PdgA3g==");
    }

    #[test]
    fn error_text_bo_qua_clixml() {
        assert_eq!(error_text(" Access is denied. ", "#< CLIXML x", "f"), "Access is denied.");
        assert_eq!(error_text("", "#< CLIXML x", "f"), "f");
        assert_eq!(error_text("", " loi ", "f"), "loi");
    }

    #[cfg(windows)]
    #[test]
    fn powershell_that_tra_loi_chu_thuong() {
        let argv = powershell_command(&script_with_plain_error("throw 'lỗi thử'"));
        let out = std::process::Command::new(&argv[0]).args(&argv[1..]).output().unwrap();
        assert!(!out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "lỗi thử");
    }

    #[test]
    fn powershell_and_schtasks_args() {
        assert_eq!(
            powershell_command("abc"),
            vec![
                "powershell".to_string(),
                "-NoProfile".to_string(),
                "-NonInteractive".to_string(),
                "-EncodedCommand".to_string(),
                "YQBiAGMA".to_string(),
            ]
        );
        assert_eq!(
            schtasks_query_args(),
            vec![
                "schtasks".to_string(),
                "/Query".to_string(),
                "/TN".to_string(),
                "Astryx".to_string(),
            ]
        );
        assert_eq!(launch_command_args().0, "--tray");
    }

    #[test]
    fn trial_never_changes_autostart() {
        assert_eq!(
            set_autostart(AppMode::Trial, true),
            Err("Bản thử không đổi mục tự chạy".to_string())
        );
        assert_eq!(
            set_autostart(AppMode::Trial, false),
            Err("Bản thử không đổi mục tự chạy".to_string())
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn non_windows_errors_and_query_false() {
        assert!(!autostart_enabled());
        assert_eq!(
            set_autostart(AppMode::Full, true),
            Err("Chỉ hỗ trợ Windows.".to_string())
        );
        assert_eq!(
            set_autostart(AppMode::Full, false),
            Err("Chỉ hỗ trợ Windows.".to_string())
        );
    }
}
