//! Quyen quan tri va tu mo lai voi `runas` (ban day du).
//! Moi `unsafe` co comment `SAFETY:`.

use crate::cli;
use std::mem::size_of;
use std::ptr;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Dang chay voi quyen da nang (Administrator)?
pub fn is_admin() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let mut token: HANDLE = ptr::null_mut();
    // SAFETY: lay token cua tien trinh hien tai (pseudo handle), token duoc dong sau khi hoi.
    let ok = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
    if ok == 0 || token.is_null() {
        return false;
    }
    let mut elev = TOKEN_ELEVATION {
        TokenIsElevated: 0,
    };
    let mut ret: u32 = 0;
    // SAFETY: elev dung kich thuoc va kieu TokenElevation; token hop le va duoc dong ngay sau.
    let got = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            (&mut elev as *mut TOKEN_ELEVATION).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret,
        )
    };
    // SAFETY: token da mo boi OpenProcessToken o tren.
    unsafe {
        CloseHandle(token);
    }
    got != 0 && elev.TokenIsElevated != 0
}

/// Mo lai chinh exe nay voi cung tham so, dong "runas" (UAC).
/// Tra `Ok(())` neu da mo duoc tien trinh moi (goi lien thoat); `Err` neu loi
/// hoac nguoi dung tu choi.
pub fn relaunch_elevated(args: &[String]) -> Result<(), String> {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED};
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let exe = std::env::current_exe().map_err(|e| format!("Không lấy được đường dẫn exe: {e}"))?;
    let exe_s = exe.to_string_lossy().to_string();
    let full = cli::command_line(&exe_s, args);
    let exe_q = cli::quote_windows_arg(&exe_s);
    let params = full
        .strip_prefix(&exe_q)
        .map(|s| s.trim_start().to_string())
        .unwrap_or_default();

    let verb = wide("runas");
    let file = wide(&exe_s);
    let params_w = wide(&params);

    let mut info = SHELLEXECUTEINFOW::default();
    info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = if params.is_empty() {
        ptr::null()
    } else {
        params_w.as_ptr()
    };
    info.nShow = SW_SHOWNORMAL;

    // SAFETY: info day du truong, cac chuoi wide song den het loi goi.
    let ok = unsafe { ShellExecuteExW(&mut info) };
    if ok == 0 {
        // SAFETY: GetLastError chi doc ma loi cua luong hien tai.
        let code = unsafe { GetLastError() };
        if code == ERROR_CANCELLED {
            return Err("Bạn đã từ chối quyền Quản trị.".to_string());
        }
        return Err(format!("Không mở lại được với quyền Quản trị (mã {code})."));
    }
    if !info.hProcess.is_null() {
        // SAFETY: hProcess la handle hop le do ShellExecuteExW tra ve; chi can dong.
        unsafe {
            CloseHandle(info.hProcess);
        }
    }
    Ok(())
}

/// Hop bao ngan (loi mo lai voi quyen Quan tri).
pub fn show_message(text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK, MB_TOPMOST};
    let body = wide(text);
    let caption = wide("Astryx");
    // SAFETY: hai chuoi wide con song trong loi goi; hwnd null la hop bao khong cha.
    unsafe {
        MessageBoxW(
            ptr::null_mut(),
            body.as_ptr(),
            caption.as_ptr(),
            MB_OK | MB_ICONERROR | MB_TOPMOST,
        );
    }
}
