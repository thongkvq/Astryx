//! Chay bo cai Inno tach roi (detached) dung dong lenh `install_command`.
//! Windows: `CreateProcessW` voi DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP.
//! Nen tang khac: tu choi (khong bao gio chay bo cai trong test).

use super::OtaError;

/// Tuong duong `subprocess.list2cmdline` cua Python (Windows quoting).
pub fn install_command_line(cmd: &[String]) -> String {
    let mut result = String::new();
    for arg in cmd {
        let mut bs_buf = String::new();
        if !result.is_empty() {
            result.push(' ');
        }
        let needquote = arg.contains(' ') || arg.contains('\t') || arg.is_empty();
        if needquote {
            result.push('"');
        }
        for c in arg.chars() {
            if c == '\\' {
                bs_buf.push(c);
            } else if c == '"' {
                for _ in 0..bs_buf.chars().count() * 2 {
                    result.push('\\');
                }
                bs_buf.clear();
                result.push('\\');
                result.push('"');
            } else {
                if !bs_buf.is_empty() {
                    result.push_str(&bs_buf);
                    bs_buf.clear();
                }
                result.push(c);
            }
        }
        if !bs_buf.is_empty() {
            if needquote {
                for _ in 0..bs_buf.chars().count() * 2 {
                    result.push('\\');
                }
            } else {
                result.push_str(&bs_buf);
            }
        }
        if needquote {
            result.push('"');
        }
    }
    result
}

#[cfg(windows)]
mod imp {
    use super::{install_command_line, OtaError};
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
    use windows_sys::Win32::System::Threading::{
        CreateProcessW, CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS, PROCESS_INFORMATION,
        STARTUPINFOW,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Chay bo cai tach roi; tra loi neu CreateProcessW that bai.
    pub fn launch(cmd: &[String]) -> Result<(), OtaError> {
        if cmd.is_empty() {
            return Err(OtaError::new("Thiếu lệnh chạy bộ cài."));
        }
        let app: Vec<u16> = OsStr::new(&cmd[0])
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let line_text = install_command_line(cmd);
        let mut line: Vec<u16> = wide(&line_text);
        // SAFETY: hai struct Windows duoc zeroed hop le (cb duoc dat ngay sau).
        let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
        si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        // SAFETY: PROCESS_INFORMATION la struct thuong, zeroed hop le.
        let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: con tro app/line la chuoi wide co null, song du den het loi goi;
        // cac tham so con lai la NULL/0 hop le cho CreateProcessW.
        let ok = unsafe {
            CreateProcessW(
                app.as_ptr(),
                line.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP,
                std::ptr::null(),
                std::ptr::null(),
                &si,
                &mut pi,
            )
        };
        if ok == 0 {
            // SAFETY: GetLastError khong nhan con tro.
            let err = unsafe { GetLastError() };
            return Err(OtaError::new(format!("lỗi Windows {}", err)));
        }
        // SAFETY: hai handle hop le sau khi CreateProcessW thanh cong va chua dong.
        unsafe {
            if !pi.hThread.is_null() {
                CloseHandle(pi.hThread);
            }
            if !pi.hProcess.is_null() {
                CloseHandle(pi.hProcess);
            }
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod imp {
    use super::OtaError;

    /// Tren he dieu hanh khac: khong chay bo cai (test luon dung launcher gia).
    pub fn launch(_cmd: &[String]) -> Result<(), OtaError> {
        Err(OtaError::new("Chạy bộ cài chỉ hỗ trợ trên Windows."))
    }
}

/// Chay bo cai tach roi (quyen thua ke tu app). Loi tra thong diep ngan;
/// `Updater` boc thanh thong diep "khong chay duoc bo cai".
pub fn launch_installer(cmd: &[String]) -> Result<(), OtaError> {
    imp::launch(cmd)
}
