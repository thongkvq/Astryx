//! Ban Windows cua trinh tu tat aquasuite: Win32 API cho cua so, tien trinh va SCM.
//! Trinh tu (a)(b)(c) nam o `backend::aquasuite::stop_suite` de test tren Linux.

use core::ffi::c_void;
use std::mem::size_of;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, TRUE,
};
use windows_sys::core::BOOL;
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
    TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, TerminateProcess, PROCESS_TERMINATE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
};

use crate::backend::aquasuite::{self, ServiceStatus, SuiteOps};

type ScHandle = *mut c_void;

const SC_MANAGER_CONNECT: u32 = 0x0001;
const SERVICE_STOP: u32 = 0x0020;
const SERVICE_QUERY_STATUS: u32 = 0x0004;
const SERVICE_CONTROL_STOP: u32 = 0x0000_0001;

const ERROR_SERVICE_CANNOT_ACCEPT_CTRL: u32 = 1061;
const ERROR_SERVICE_NOT_ACTIVE: u32 = 1062;
const ERROR_SERVICE_DOES_NOT_EXIST: u32 = 1060;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_ACCESS_DENIED: u32 = 5;

const SERVICE_STOPPED: u32 = 1;
const SERVICE_START_PENDING: u32 = 2;
const SERVICE_STOP_PENDING: u32 = 3;
const SERVICE_RUNNING: u32 = 4;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct ServiceStatusRaw {
    service_type: u32,
    current_state: u32,
    controls_accepted: u32,
    win32_exit_code: u32,
    service_specific_exit_code: u32,
    check_point: u32,
    wait_hint: u32,
}

const _: () = assert!(size_of::<ServiceStatusRaw>() == 28);

#[link(name = "advapi32")]
extern "system" {
    fn OpenSCManagerW(
        lp_machine_name: *const u16,
        lp_database_name: *const u16,
        dw_desired_access: u32,
    ) -> ScHandle;
    fn OpenServiceW(
        h_sc_manager: ScHandle,
        lp_service_name: *const u16,
        dw_desired_access: u32,
    ) -> ScHandle;
    fn QueryServiceStatus(h_service: ScHandle, lp_status: *mut ServiceStatusRaw) -> i32;
    fn ControlService(
        h_service: ScHandle,
        dw_control: u32,
        lp_status: *mut ServiceStatusRaw,
    ) -> i32;
    fn CloseServiceHandle(h_sc_object: ScHandle) -> i32;
}

fn wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_from_utf16(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

fn last_error() -> u32 {
    // An toan: GetLastError chi doc ma loi cua luong hien tai.
    unsafe { GetLastError() }
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // An toan: handle do Windows cap va chua dong.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Snapshot (pid, ten exe) cua tat ca tien trinh dang chay.
fn process_entries() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    // An toan: snapshot chi doc danh sach tien trinh; handle duoc dong khi roi ham.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap.is_null() || snap == INVALID_HANDLE_VALUE {
        return out;
    }
    let _guard = OwnedHandle(snap);
    let mut entry = PROCESSENTRY32W::default();
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    // An toan: handle snapshot hop le; entry da dat dwSize.
    if unsafe { Process32FirstW(snap, &mut entry) } == 0 {
        return out;
    }
    loop {
        out.push((entry.th32ProcessID, wide_from_utf16(&entry.szExeFile)));
        // An toan: snapshot handle hop le, entry la struct da cap phat.
        if unsafe { Process32NextW(snap, &mut entry) } == 0 {
            break;
        }
    }
    out
}

fn matching_pids(name: &str) -> Vec<u32> {
    process_entries()
        .into_iter()
        .filter(|(_, exe)| aquasuite::same_process_name(exe, name))
        .map(|(pid, _)| pid)
        .collect()
}

fn process_running_impl(name: &str) -> bool {
    !matching_pids(name).is_empty()
}

struct EnumCtx<'a> {
    pids: &'a [u32],
    sent: usize,
}

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // An toan: lparam la con tro EnumCtx song trong suot lenh EnumWindows.
    let ctx = &mut *(lparam as *mut EnumCtx);
    let mut pid: u32 = 0;
    // An toan: hwnd do EnumWindows cung cap; pid la bien cuc bo hop le.
    GetWindowThreadProcessId(hwnd, &mut pid as *mut u32);
    if pid != 0 && ctx.pids.contains(&pid) {
        // An toan: hwnd hop le; chi gui thong diep WM_CLOSE khong dong bo.
        if PostMessageW(hwnd, WM_CLOSE, 0, 0) != 0 {
            ctx.sent += 1;
        }
    }
    TRUE
}

fn request_close_impl(name: &str) -> Result<(), String> {
    let pids = matching_pids(name);
    if pids.is_empty() {
        return Ok(());
    }
    let mut ctx = EnumCtx {
        pids: &pids,
        sent: 0,
    };
    // An toan: ctx song trong suot lenh EnumWindows; callback chi doc/ghi ctx.
    unsafe {
        EnumWindows(Some(enum_windows_proc), &mut ctx as *mut EnumCtx as LPARAM);
    }
    Ok(())
}

fn kill_processes_impl(name: &str) -> Result<(), String> {
    for pid in matching_pids(name) {
        // An toan: OpenProcess chi mo handle voi quyen ket thuc tien trinh dich.
        let handle = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            let code = last_error();
            // Tien trinh co the da thoat giua snapshot va OpenProcess.
            if code == ERROR_INVALID_PARAMETER || !process_running_impl(name) {
                continue;
            }
            return Err(format!(
                "Không mở được tiến trình {name} (PID {pid}, mã lỗi {code})."
            ));
        }
        let _guard = OwnedHandle(handle);
        // An toan: handle la handle PROCESS_TERMINATE hop le vua mo.
        let ok = unsafe { TerminateProcess(handle, 1) };
        if ok == 0 {
            let code = last_error();
            if code == ERROR_ACCESS_DENIED {
                return Err(format!(
                    "Không có quyền kết thúc tiến trình {name} (PID {pid})."
                ));
            }
            if code != ERROR_INVALID_PARAMETER {
                return Err(format!(
                    "Không kết thúc được tiến trình {name} (PID {pid}, mã lỗi {code})."
                ));
            }
        }
    }
    Ok(())
}

fn raw_status_to_enum(state: u32) -> ServiceStatus {
    match state {
        SERVICE_STOPPED => ServiceStatus::Stopped,
        SERVICE_STOP_PENDING => ServiceStatus::Stopping,
        SERVICE_RUNNING => ServiceStatus::Running,
        SERVICE_START_PENDING => ServiceStatus::Other,
        _ => ServiceStatus::Other,
    }
}

fn query_service_impl(name: &str) -> Result<ServiceStatus, String> {
    // An toan: OpenSCManagerW mo SCM cuc bo; null la mac dinh.
    let scm = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT) };
    if scm.is_null() {
        return Err(format!(
            "Không mở được SCM để kiểm tra dịch vụ {name} (mã lỗi {}).",
            last_error()
        ));
    }
    let scm = ScmHandle(scm);
    let wide = wide_z(name);
    // An toan: scm hop le; ten dich vu ket thuc bang 0.
    let svc = unsafe {
        OpenServiceW(
            scm.0,
            wide.as_ptr(),
            SERVICE_STOP | SERVICE_QUERY_STATUS,
        )
    };
    if svc.is_null() {
        let code = last_error();
        if code == ERROR_SERVICE_DOES_NOT_EXIST {
            return Ok(ServiceStatus::Missing);
        }
        return Err(format!(
            "Không mở được dịch vụ {name} (mã lỗi {code})."
        ));
    }
    let svc = ScmHandle(svc);
    let mut raw = ServiceStatusRaw::default();
    // An toan: svc hop le; raw la struct dung kich thuoc.
    let ok = unsafe { QueryServiceStatus(svc.0, &mut raw) };
    if ok == 0 {
        return Err(format!(
            "Không đọc được trạng thái dịch vụ {name} (mã lỗi {}).",
            last_error()
        ));
    }
    Ok(raw_status_to_enum(raw.current_state))
}

fn stop_service_impl(name: &str) -> Result<(), String> {
    // An toan: OpenSCManagerW mo SCM cuc bo; null la mac dinh.
    let scm = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT) };
    if scm.is_null() {
        return Err(format!(
            "Không mở được SCM để dừng dịch vụ {name} (mã lỗi {}).",
            last_error()
        ));
    }
    let scm = ScmHandle(scm);
    let wide = wide_z(name);
    // An toan: scm hop le; ten dich vu ket thuc bang 0.
    let svc = unsafe {
        OpenServiceW(
            scm.0,
            wide.as_ptr(),
            SERVICE_STOP | SERVICE_QUERY_STATUS,
        )
    };
    if svc.is_null() {
        let code = last_error();
        if code == ERROR_SERVICE_DOES_NOT_EXIST {
            return Ok(());
        }
        return Err(format!(
            "Không mở được dịch vụ {name} để dừng (mã lỗi {code})."
        ));
    }
    let svc = ScmHandle(svc);
    let mut raw = ServiceStatusRaw::default();
    // An toan: svc hop le; raw la struct dung kich thuoc.
    let ok = unsafe { ControlService(svc.0, SERVICE_CONTROL_STOP, &mut raw) };
    if ok == 0 {
        let code = last_error();
        if code == ERROR_SERVICE_NOT_ACTIVE || code == ERROR_SERVICE_CANNOT_ACCEPT_CTRL {
            return Ok(());
        }
        return Err(format!(
            "Không gửi được lệnh dừng dịch vụ {name} (mã lỗi {code})."
        ));
    }
    Ok(())
}

struct ScmHandle(ScHandle);

impl Drop for ScmHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // An toan: handle SCM / dich vu do OpenSCManagerW/OpenServiceW cap.
            unsafe {
                CloseServiceHandle(self.0);
            }
        }
    }
}

struct WinSuiteOps;

impl SuiteOps for WinSuiteOps {
    fn process_running(&mut self, name: &str) -> bool {
        process_running_impl(name)
    }

    fn request_close(&mut self, name: &str) -> Result<(), String> {
        request_close_impl(name)
    }

    fn kill_processes(&mut self, name: &str) -> Result<(), String> {
        kill_processes_impl(name)
    }

    fn query_service(&mut self, name: &str) -> Result<ServiceStatus, String> {
        query_service_impl(name)
    }

    fn stop_service(&mut self, name: &str) -> Result<(), String> {
        stop_service_impl(name)
    }

    fn sleep(&mut self, secs: f64) {
        if secs.is_finite() && secs > 0.0 {
            thread::sleep(Duration::from_secs_f64(secs));
        }
    }
}

/// Tat aquasuite dang chay ngam bang Win32 API (khong mo/ghi thiet bi Aqua).
pub fn stop_aquasuite() -> Result<(), String> {
    let mut ops = WinSuiteOps;
    aquasuite::stop_suite(&mut ops)
}

/// Dich vu `Aqua Computer Service` dang chay (hoac chua dung). Loi doc coi nhu khong chay.
pub fn service_running() -> bool {
    match query_service_impl(aquasuite::AQUA_SERVICE_NAME) {
        Ok(st) => !st.is_stopped(),
        Err(_) => false,
    }
}

/// Tien trinh co ten day du `name` (khong phan biet hoa thuong) con chay khong.
pub fn process_running(name: &str) -> bool {
    process_running_impl(name)
}
