//! Cac ham he thong Windows: CPU, bo nho, tien trinh, dich vu, NVML va HWiNFO.
//! Dieu khien quat NVML chi duoc goi qua backend VGA.

use core::ffi::c_void;
use std::collections::HashMap;
use std::mem::size_of;

use windows_sys::Win32::Foundation::{
    CloseHandle, FILETIME, FreeLibrary, FARPROC, HANDLE, HMODULE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::SystemInformation::{
    GetSystemInfo, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetSystemTimes, OpenProcess, SetProcessWorkingSetSize,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ,
};

use super::registry::{key_exists, query_string, query_u32, RegRoot};

// ---------------------------------------------------------------------------
// Hang so chung
// ---------------------------------------------------------------------------

const MAX_SERVICE_BUFFER: usize = 16 * 1024 * 1024;

fn round1(v: f64) -> f64 {
    if !v.is_finite() {
        return v;
    }
    (v * 10.0).round_ties_even() / 10.0
}

/// Uptime cua Windows (giay) tu `GetTickCount64`.
pub fn system_uptime_secs() -> f64 {
    // An toan: GetTickCount64 chi doc bo dem mili giay tu luc khoi dong.
    unsafe { GetTickCount64() as f64 / 1000.0 }
}

fn wide_from_utf16(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

fn wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------------------
// Handle / view wrappers (dong bang Drop)
// ---------------------------------------------------------------------------

struct OwnedHandle(HANDLE);

impl OwnedHandle {
    fn new(h: HANDLE) -> Option<Self> {
        if h.is_null() || h == INVALID_HANDLE_VALUE {
            None
        } else {
            Some(Self(h))
        }
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // An toan: handle do Windows cap va chua dong; CloseHandle chi dong handle hop le.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

// ---------------------------------------------------------------------------
// CPU
// ---------------------------------------------------------------------------

fn filetime_to_u64(ft: &FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64
}

fn system_times() -> Option<(u64, u64, u64)> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // An toan: GetSystemTimes chi ghi 3 gia tri thoi gian vao struct da cap phat.
    let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
    if ok == 0 {
        return None;
    }
    Some((
        filetime_to_u64(&idle),
        filetime_to_u64(&kernel),
        filetime_to_u64(&user),
    ))
}

/// Bo do % CPU giong `psutil.cpu_percent(None)`.
///
/// `new()` da chup moc ban dau (giong `BasicSensors.__init__` goi
/// `psutil.cpu_percent(None)` de mo). Moi lan goi `cpu_percent()` tra % nhan
/// trong khoang tu lan goi truoc den nay.
pub struct SystemMeter {
    last: Option<(u64, u64, u64)>,
}

impl SystemMeter {
    pub fn new() -> Self {
        let last = system_times();
        Self { last }
    }

    pub fn cpu_percent(&mut self) -> f64 {
        let cur = match system_times() {
            Some(v) => v,
            None => return 0.0,
        };
        let prev = match self.last {
            Some(v) => v,
            None => {
                self.last = Some(cur);
                return 0.0;
            }
        };
        self.last = Some(cur);
        let d_idle = cur.0.saturating_sub(prev.0);
        let d_kernel = cur.1.saturating_sub(prev.1);
        let d_user = cur.2.saturating_sub(prev.2);
        let total = d_kernel.saturating_add(d_user);
        if total == 0 {
            return 0.0;
        }
        // kernel cua GetSystemTimes da gom idle; busy = (kernel - idle) + user.
        let busy = d_kernel.saturating_sub(d_idle).saturating_add(d_user);
        round1((busy as f64 / total as f64) * 100.0)
    }
}

impl Default for SystemMeter {
    fn default() -> Self {
        Self::new()
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcessorPowerInformation {
    number: u32,
    max_mhz: u32,
    current_mhz: u32,
    mhz_limit: u32,
    max_idle_state: u32,
    current_idle_state: u32,
}

const _: () = assert!(size_of::<ProcessorPowerInformation>() == 24);

#[link(name = "powrprof")]
extern "system" {
    fn CallNtPowerInformation(
        information_class: i32,
        input_buffer: *mut c_void,
        input_buffer_length: u32,
        output_buffer: *mut c_void,
        output_buffer_length: u32,
    ) -> i32;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CpuFrequency {
    pub current_mhz: f64,
    pub max_mhz: f64,
}

/// Tan suat CPU giong `psutil.cpu_freq()` tren Windows (CallNtPowerInformation,
/// lay bo xu ly dau tien nhu psutil).
pub fn cpu_frequency() -> Option<CpuFrequency> {
    let mut si = SYSTEM_INFO::default();
    // An toan: GetSystemInfo chi ghi thong tin he thong vao struct da cap phat.
    unsafe {
        GetSystemInfo(&mut si);
    }
    let ncpus = si.dwNumberOfProcessors;
    if ncpus == 0 {
        return None;
    }
    let count = (ncpus as usize).min(4096);
    let mut info = vec![ProcessorPowerInformation::default(); count];
    let bytes = count.checked_mul(size_of::<ProcessorPowerInformation>())?;
    // An toan: output_buffer tro toi buffer du `bytes` da cap phat; khong co input.
    let status = unsafe {
        CallNtPowerInformation(
            11, // ProcessorInformation
            std::ptr::null_mut(),
            0,
            info.as_mut_ptr() as *mut c_void,
            bytes as u32,
        )
    };
    if status < 0 {
        return None;
    }
    let first = info.first()?;
    Some(CpuFrequency {
        current_mhz: first.current_mhz as f64,
        max_mhz: first.max_mhz as f64,
    })
}

// ---------------------------------------------------------------------------
// Bo nho
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MemoryStatus {
    pub total: u64,
    pub available: u64,
    pub used: u64,
    pub percent: f64,
}

/// `psutil.virtual_memory()`: total/available tu GlobalMemoryStatusEx,
/// used = total - available, percent = round((total - available) / total * 100, 1).
pub fn memory_status() -> Option<MemoryStatus> {
    let mut ms = MEMORYSTATUSEX::default();
    ms.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    // An toan: GlobalMemoryStatusEx chi ghi thong tin bo nho vao struct da cap phat.
    let ok = unsafe { GlobalMemoryStatusEx(&mut ms) };
    if ok == 0 {
        return None;
    }
    let total = ms.ullTotalPhys;
    let available = ms.ullAvailPhys;
    let used = total.saturating_sub(available);
    let percent = if total > 0 {
        round1((used as f64 / total as f64) * 100.0)
    } else {
        0.0
    };
    Some(MemoryStatus {
        total,
        available,
        used,
        percent,
    })
}

/// `trim_memory`: SetProcessWorkingSetSize(GetCurrentProcess(), -1, -1).
pub fn trim_working_set() -> bool {
    // An toan: GetCurrentProcess tra pseudo-handle luon hop le; SetProcessWorkingSetSize
    // chi dieu chinh working set cua chinh tien trinh nay.
    unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) != 0 }
}

// ---------------------------------------------------------------------------
// Tien trinh
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub memory_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessMemory {
    pub name: String,
    pub bytes: u64,
}

fn snapshot_entries() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    // An toan: CreateToolhelp32Snapshot chi doc danh sach tien trinh; handle duoc OwnedHandle dong.
    let snap = match OwnedHandle::new(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) {
        Some(h) => h,
        None => return out,
    };
    let mut entry = PROCESSENTRY32W::default();
    entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    // An toan: snapshot handle hop le; entry da dat dwSize dung kich thuoc struct.
    if unsafe { Process32FirstW(snap.0, &mut entry) } == 0 {
        return out;
    }
    loop {
        out.push((entry.th32ProcessID, wide_from_utf16(&entry.szExeFile)));
        // An toan: snapshot handle hop le, entry la struct da cap phat.
        if unsafe { Process32NextW(snap.0, &mut entry) } == 0 {
            break;
        }
    }
    out
}

fn process_memory_bytes(pid: u32) -> Option<u64> {
    if pid == 0 {
        return None;
    }
    // An toan: OpenProcess chi mo handle doc thong tin tien trinh voi quyen toi thieu.
    let handle = OwnedHandle::new(unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid)
    })?;
    let mut counters = PROCESS_MEMORY_COUNTERS::default();
    counters.cb = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    // An toan: handle mo thanh cong, counters dung kich thuoc va duoc GetProcessMemoryInfo ghi.
    let ok = unsafe { GetProcessMemoryInfo(handle.0, &mut counters, counters.cb) };
    if ok == 0 {
        None
    } else {
        Some(counters.WorkingSetSize as u64)
    }
}

/// Tat ca tien trinh (pid, ten, WorkingSetSize neu doc duoc) nhu
/// `psutil.process_iter(["name", "memory_info"])` voi `ad_value=None`.
pub fn list_processes() -> Vec<ProcessInfo> {
    snapshot_entries()
        .into_iter()
        .map(|(pid, name)| {
            let mem = process_memory_bytes(pid);
            ProcessInfo {
                pid,
                name,
                memory_bytes: mem,
            }
        })
        .collect()
}

/// Chi ten tien trinh (khong mo handle tung tien trinh).
pub fn process_names() -> Vec<String> {
    snapshot_entries().into_iter().map(|(_, name)| name).collect()
}

/// Co tien trinh nao co ten (khong phan biet hoa thuong) trong `names` khong.
pub fn is_any_process_running(names: &[&str]) -> bool {
    process_names().iter().any(|p| {
        names
            .iter()
            .any(|n| p.eq_ignore_ascii_case(n) || p.to_lowercase() == n.to_lowercase())
    })
}

/// `_top_mem_procs(n)`: gop bo nho theo ten, lay n ten lon nhat, bo
/// "System Idle Process" nhu ban Python (lay top n truoc roi moi bo).
pub fn top_memory_processes(limit: usize) -> Vec<ProcessMemory> {
    let mut order: Vec<String> = Vec::new();
    let mut totals: HashMap<String, u64> = HashMap::new();
    for (pid, name) in snapshot_entries() {
        let mem = match process_memory_bytes(pid) {
            Some(v) => v,
            None => continue,
        };
        let nm = if name.is_empty() {
            "?".to_string()
        } else {
            name
        };
        if let Some(total) = totals.get_mut(&nm) {
            *total = total.saturating_add(mem);
        } else {
            order.push(nm.clone());
            totals.insert(nm, mem);
        }
    }
    let mut items: Vec<ProcessMemory> = order
        .into_iter()
        .filter_map(|name| {
            totals
                .get(&name)
                .map(|&bytes| ProcessMemory { name, bytes })
        })
        .collect();
    items.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    items.truncate(limit);
    items.retain(|p| p.name != "System Idle Process");
    items
}

// ---------------------------------------------------------------------------
// Vung nho chung HWiNFO
// ---------------------------------------------------------------------------

/// Mo vung nho chung cua HWiNFO64 nhu `rog_lcd.HwinfoSensors.read` va tra
/// nguyen bytes tu dau vung (gom 44 byte header) du de giai ma sensor va reading.
/// Khong co HWiNFO (hoac header hong) -> `None`.
pub fn read_hwinfo_shared_memory() -> Option<Vec<u8>> {
    super::hwinfo_shm::read_shared_raw()
}

// ---------------------------------------------------------------------------
// Dich vu Windows (SCM) - Win32_System_Services khong bat trong Cargo.toml
// nen khai bao extern "system" tai day.
// ---------------------------------------------------------------------------

type ScHandle = *mut c_void;

const SC_MANAGER_CONNECT: u32 = 0x0001;
const SC_MANAGER_ENUMERATE_SERVICE: u32 = 0x0004;
const SERVICE_QUERY_STATUS: u32 = 0x0004;
const SERVICE_WIN32: u32 = 0x0000_0030;
const SERVICE_DRIVER: u32 = 0x0000_000b;
const SERVICE_STATE_ALL: u32 = 0x0000_0003;
const SC_STATUS_PROCESS_INFO: u32 = 0;
const SC_ENUM_PROCESS_INFO: u32 = 0;
const SERVICE_RUNNING: u32 = 0x0000_0004;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ServiceStatusProcess {
    pub service_type: u32,
    pub current_state: u32,
    pub controls_accepted: u32,
    pub win32_exit_code: u32,
    pub service_specific_exit_code: u32,
    pub check_point: u32,
    pub wait_hint: u32,
    pub process_id: u32,
    pub service_flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct EnumServiceStatusProcessW {
    service_name: *const u16,
    display_name: *const u16,
    status: ServiceStatusProcess,
}

const _: () = assert!(size_of::<ServiceStatusProcess>() == 36);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<EnumServiceStatusProcessW>() == 56);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<EnumServiceStatusProcessW>() == 44);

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
    fn QueryServiceStatusEx(
        h_service: ScHandle,
        info_level: u32,
        lp_buffer: *mut u8,
        cb_buf_size: u32,
        pcb_bytes_needed: *mut u32,
    ) -> i32;
    fn EnumServicesStatusExW(
        h_sc_manager: ScHandle,
        info_level: u32,
        dw_service_type: u32,
        dw_service_state: u32,
        lp_services: *mut u8,
        cb_buf_size: u32,
        pcb_bytes_needed: *mut u32,
        lp_services_returned: *mut u32,
        lp_resume_handle: *mut u32,
        psz_group_name: *const u16,
    ) -> i32;
    fn CloseServiceHandle(h_sc_object: ScHandle) -> i32;
}

struct ScHandleGuard(ScHandle);

impl Drop for ScHandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // An toan: handle SCM / dich vu do OpenSCManagerW hoac OpenServiceW cap, chua dong.
            unsafe {
                CloseServiceHandle(self.0);
            }
        }
    }
}

fn open_scm(access: u32) -> Option<ScHandleGuard> {
    // An toan: mo SCM cuc bo, chi doc; null la mac dinh cua Windows.
    let h = unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), access) };
    if h.is_null() {
        None
    } else {
        Some(ScHandleGuard(h))
    }
}

fn open_service(scm: &ScHandleGuard, name: &str, access: u32) -> Option<ScHandleGuard> {
    let wide = wide_z(name);
    // An toan: scm la handle SCM hop le; ten dich vu da ket thuc bang 0.
    let h = unsafe { OpenServiceW(scm.0, wide.as_ptr(), access) };
    if h.is_null() {
        None
    } else {
        Some(ScHandleGuard(h))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceInfo {
    pub name: String,
    pub display_name: String,
    pub service_type: u32,
    pub state: u32,
    pub running: bool,
    pub pid: u32,
}

impl ServiceInfo {
    /// Giong `sc queryex`: dich vu Win32 co bit 0x30; driver khong co.
    pub fn is_driver(&self) -> bool {
        self.service_type & SERVICE_WIN32 == 0
    }

    /// Nhan trang thai nhu ban Python ("chay" / "dung"); chuoi tra ve giu co dau.
    pub fn state_label(&self) -> &'static str {
        if self.running {
            "chạy"
        } else {
            "dừng"
        }
    }
}

fn read_wide_in_buffer(base: *const u8, len: usize, ptr: *const u16) -> String {
    if ptr.is_null() || len < 2 {
        return String::new();
    }
    let base_addr = base as usize;
    let ptr_addr = ptr as usize;
    let end = match base_addr.checked_add(len) {
        Some(v) => v,
        None => return String::new(),
    };
    if ptr_addr < base_addr || ptr_addr >= end {
        return String::new();
    }
    let max_units = (end - ptr_addr) / 2;
    let mut units = Vec::new();
    for i in 0..max_units {
        // An toan: ptr_addr + 2*i + 2 <= end (trong buffer da cap) va doc unaligned.
        let unit = unsafe { std::ptr::read_unaligned(ptr.add(i)) };
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    String::from_utf16_lossy(&units)
}

/// Duyet toan bo dich vu Win32 + driver nhu `sc queryex type= service|driver state= all`.
pub fn enumerate_services() -> Vec<ServiceInfo> {
    let scm = match open_scm(SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE) {
        Some(h) => h,
        None => return Vec::new(),
    };
    let mut words: usize = 8192; // 64 KiB ban dau
    loop {
        let mut buf: Vec<u64> = vec![0; words];
        let buf_bytes = (buf.len().saturating_mul(8)).min(u32::MAX as usize);
        let mut needed: u32 = 0;
        let mut returned: u32 = 0;
        let mut resume: u32 = 0;
        // An toan: scm hop le; buf du buf_bytes byte; cac con tro out deu hop le.
        let ok = unsafe {
            EnumServicesStatusExW(
                scm.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32 | SERVICE_DRIVER,
                SERVICE_STATE_ALL,
                buf.as_mut_ptr() as *mut u8,
                buf_bytes as u32,
                &mut needed,
                &mut returned,
                &mut resume,
                std::ptr::null(),
            )
        };
        if ok != 0 {
            let max_count = buf_bytes / size_of::<EnumServiceStatusProcessW>();
            let count = (returned as usize).min(max_count);
            let base_ptr = buf.as_ptr() as *const u8;
            let mut out = Vec::with_capacity(count);
            for i in 0..count {
                // An toan: count <= buf_bytes / sizeof(entry) nen phan tu nam trong buffer;
                // buffer can 8 byte (Vec<u64>) cong them read_unaligned.
                let entry = unsafe {
                    (buf.as_ptr() as *const EnumServiceStatusProcessW)
                        .add(i)
                        .read_unaligned()
                };
                let name = read_wide_in_buffer(base_ptr, buf_bytes, entry.service_name);
                let display = read_wide_in_buffer(base_ptr, buf_bytes, entry.display_name);
                let st = entry.status;
                if name.is_empty() {
                    continue;
                }
                out.push(ServiceInfo {
                    name,
                    display_name: display,
                    service_type: st.service_type,
                    state: st.current_state,
                    running: st.current_state == SERVICE_RUNNING,
                    pid: st.process_id,
                });
            }
            return out;
        }
        // `needed` la so byte CON THIEU (ERROR_MORE_DATA), khong phai tong; loi khac thi = 0.
        let need = buf_bytes.saturating_add(needed as usize);
        if needed == 0 || need > MAX_SERVICE_BUFFER {
            return Vec::new();
        }
        let need_words = (need + 7) / 8;
        if need_words <= words {
            return Vec::new();
        }
        words = need_words;
    }
}

/// Trang thai mot dich vu theo ten (moi nhu `sc query`).
pub fn query_service(name: &str) -> Option<ServiceInfo> {
    let scm = open_scm(SC_MANAGER_CONNECT)?;
    let svc = open_service(&scm, name, SERVICE_QUERY_STATUS)?;
    let mut status = ServiceStatusProcess::default();
    let mut needed: u32 = 0;
    // An toan: svc hop le; status dung kich thuoc va duoc QueryServiceStatusEx ghi.
    let ok = unsafe {
        QueryServiceStatusEx(
            svc.0,
            SC_STATUS_PROCESS_INFO,
            &mut status as *mut ServiceStatusProcess as *mut u8,
            size_of::<ServiceStatusProcess>() as u32,
            &mut needed,
        )
    };
    if ok == 0 {
        return None;
    }
    Some(ServiceInfo {
        name: name.to_string(),
        display_name: String::new(),
        service_type: status.service_type,
        state: status.current_state,
        running: status.current_state == SERVICE_RUNNING,
        pid: status.process_id,
    })
}

// ---------------------------------------------------------------------------
// "Phan mem xung dot": quy tac cua Astryx.iss (ServiceExists / ConflictList)
// ---------------------------------------------------------------------------

fn windows_dir() -> String {
    match std::env::var("SystemRoot") {
        Ok(v) if !v.is_empty() => v,
        _ => "C:\\Windows".to_string(),
    }
}

fn extract_image_path(img: &str) -> String {
    let trimmed = img.trim();
    if trimmed.starts_with('"') {
        let rest = &trimmed[1..];
        return match rest.find('"') {
            Some(i) => rest[..i].to_string(),
            None => rest.to_string(),
        };
    }
    let lower = trimmed.to_ascii_lowercase();
    let idx = match (lower.find(".exe"), lower.find(".sys")) {
        (Some(i), _) => Some(i),
        (None, Some(i)) => Some(i),
        _ => None,
    };
    match idx {
        Some(i) if i + 4 <= trimmed.len() => trimmed[..i + 4].to_string(),
        _ => trimmed.to_string(),
    }
}

fn expand_service_path(p: &str) -> String {
    let mut out = p.to_string();
    if out.starts_with("\\??\\") {
        out = out[4..].to_string();
    }
    let win = windows_dir();
    let lower = out.to_ascii_lowercase();
    if lower.starts_with("\\systemroot\\") {
        out = format!("{}{}", win, &out[11..]);
    } else if lower.starts_with("%systemroot%") {
        out = format!("{}{}", win, &out[12..]);
    } else if lower.starts_with("system32\\") {
        out = format!("{}\\{}", win, out);
    }
    out
}

/// Giong `ServiceExists` trong `Astryx.iss`: khoa ton tai, khong co DeleteFlag,
/// ImagePath khong rong, va file thuc thi (neu duong dan tuyet doi) con ton tai.
pub fn service_exists(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let key = format!("SYSTEM\\CurrentControlSet\\Services\\{name}");
    if !key_exists(RegRoot::LocalMachine, &key) {
        return false;
    }
    if let Some(del) = query_u32(RegRoot::LocalMachine, &key, "DeleteFlag") {
        if del != 0 {
            return false;
        }
    }
    let img = match query_string(RegRoot::LocalMachine, &key, "ImagePath") {
        Some(v) => v,
        None => return false,
    };
    let img = img.trim();
    if img.is_empty() {
        return false;
    }
    let path = expand_service_path(&extract_image_path(img));
    if path.chars().count() > 2 && path.as_bytes().get(1) == Some(&b':') {
        std::path::Path::new(&path).is_file()
    } else {
        true
    }
}

/// `ConflictList` cua `Astryx.iss`: ten phan mem xung dot con cai tren may.
pub fn conflicting_software() -> Vec<&'static str> {
    let mut out = Vec::new();
    let any = |names: &[&str]| names.iter().any(|n| service_exists(n));
    if any(&[
        "ArmouryCrateService",
        "LightingService",
        "ROG Live Service",
        "AsusFanControlService",
    ]) {
        out.push("Armoury Crate");
    }
    if any(&["GCCService", "AorusLcdService", "GigabyteUpdateService"]) {
        out.push("Gigabyte GCC");
    }
    if any(&[
        "CorsairDeviceControlService",
        "CorsairService",
        "iCUEDevicePluginHost",
    ]) {
        out.push("Corsair iCUE");
    }
    if any(&["SignalRgbService"]) {
        out.push("SignalRGB");
    }
    out
}

/// Regex `VENDOR_RE` trong `astryx_api._diag_vendor_leftovers` (khong phan biet hoa thuong).
pub fn vendor_match(text: &str) -> bool {
    let lower = text.to_lowercase();
    const PARTS: [&str; 17] = [
        "asus",
        "armoury",
        "aura",
        "roglive",
        "asio",
        "lighting",
        "gamefirst",
        "gigabyte",
        "aorus",
        "gvci",
        "gdrv",
        "rgb fusion",
        "rgbfusion",
        "corsair",
        "icue",
        "openrgb",
        "signalrgb",
    ];
    if PARTS.iter().any(|p| lower.contains(p)) {
        return true;
    }
    lower
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .any(|tok| tok == "rog" || tok == "gcc")
}

/// Dich vu / driver con sot cua hang (doi tuong cua `_diag_vendor_leftovers`).
pub fn vendor_leftover_services() -> Vec<ServiceInfo> {
    enumerate_services()
        .into_iter()
        .filter(|s| vendor_match(&format!("{} {}", s.name, s.display_name)))
        .collect()
}

/// Ten tien trinh con sot cua hang, da sap xep va bo trung (giong Python `sorted(set(...))`).
pub fn vendor_leftover_process_names() -> Vec<String> {
    let mut names: Vec<String> = process_names()
        .into_iter()
        .filter(|n| vendor_match(n))
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Trang thai PawnIO cho chan doan (`_diag_sensors`): ImagePath trong registry.
pub fn pawnio_image_path() -> Option<String> {
    query_string(
        RegRoot::LocalMachine,
        "SYSTEM\\CurrentControlSet\\Services\\PawnIO",
        "ImagePath",
    )
}

/// Kiem tra `nvapi64.dll` nap duoc tu System32 (chan doan `_diag_sensors`, chi doc).
pub fn nvapi_available() -> bool {
    let wide = wide_z("nvapi64.dll");
    // An toan: LoadLibraryExW voi LOAD_LIBRARY_SEARCH_SYSTEM32 chi tim trong System32;
    // chi kiem tra nap duoc roi dong lai ngay, khong goi ham nao.
    let module = unsafe {
        LoadLibraryExW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if module.is_null() {
        return false;
    }
    // An toan: module vua nap thanh cong va chua FreeLibrary.
    unsafe {
        FreeLibrary(module);
    }
    true
}

// ---------------------------------------------------------------------------
// NVML (nvml.dll nap dong, chi tim trong System32)
// ---------------------------------------------------------------------------

type NvmlDevice = *mut c_void;

type NvmlInitFn = unsafe extern "system" fn() -> i32;
type NvmlShutdownFn = unsafe extern "system" fn() -> i32;
type NvmlCountFn = unsafe extern "system" fn(*mut u32) -> i32;
type NvmlHandleFn = unsafe extern "system" fn(u32, *mut NvmlDevice) -> i32;
type NvmlTempFn = unsafe extern "system" fn(NvmlDevice, u32, *mut u32) -> i32;
type NvmlUtilFn = unsafe extern "system" fn(NvmlDevice, *mut NvmlUtilization) -> i32;
type NvmlPowerFn = unsafe extern "system" fn(NvmlDevice, *mut u32) -> i32;
type NvmlClockFn = unsafe extern "system" fn(NvmlDevice, u32, *mut u32) -> i32;
type NvmlMemoryFn = unsafe extern "system" fn(NvmlDevice, *mut NvmlMemory) -> i32;
type NvmlFanPctFn = unsafe extern "system" fn(NvmlDevice, *mut u32) -> i32;
type NvmlFanRpmFn = unsafe extern "system" fn(NvmlDevice, *mut NvmlFanSpeedInfo) -> i32;
type NvmlFieldValuesFn =
    unsafe extern "system" fn(NvmlDevice, i32, *mut NvmlFieldValue) -> i32;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct NvmlFanSpeedInfo {
    version: u32,
    fan: u32,
    speed: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
union NvmlFieldValueUnion {
    ui_val: u32,
    i_val: i32,
    ull_val: u64,
    ll_val: i64,
    flt_val: f32,
    dbl_val: f64,
    b_val: u8,
}

impl Default for NvmlFieldValueUnion {
    fn default() -> Self {
        Self { ull_val: 0 }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct NvmlFieldValue {
    field_id: u32,
    scope_id: u32,
    timestamp: i64,
    latency_usec: i64,
    value_type: u32,
    nvml_return: u32,
    value: NvmlFieldValueUnion,
}

const _: () = assert!(size_of::<NvmlUtilization>() == 8);
const _: () = assert!(size_of::<NvmlMemory>() == 24);
const _: () = assert!(size_of::<NvmlFanSpeedInfo>() == 12);
const _: () = assert!(size_of::<NvmlFieldValue>() == 40);

const NVML_TEMPERATURE_GPU: u32 = 0;
const NVML_CLOCK_GRAPHICS: u32 = 0;
const NVML_CLOCK_MEM: u32 = 2;
const NVML_FI_DEV_POWER_INSTANT: u32 = 186;
// NVML_STRUCT_VERSION(FanSpeed, 1) = sizeof(nvmlFanSpeedInfo_t) | (1 << 24).
const NVML_FAN_SPEED_INFO_V1: u32 = 12 | (1 << 24);

struct NvmlApi {
    init: NvmlInitFn,
    shutdown: Option<NvmlShutdownFn>,
    count: NvmlCountFn,
    handle: NvmlHandleFn,
    temp: NvmlTempFn,
    util: NvmlUtilFn,
    power: NvmlPowerFn,
    clock: NvmlClockFn,
    memory: NvmlMemoryFn,
    fan_pct: Option<NvmlFanPctFn>,
    fan_rpm: Option<NvmlFanRpmFn>,
    field_values: Option<NvmlFieldValuesFn>,
}

pub(crate) fn resolve_fn<T: Copy>(module: HMODULE, name: &str) -> Option<T> {
    let c = std::ffi::CString::new(name).ok()?;
    // An toan: module la HMODULE dang mo; GetProcAddress chi doc ten ham trong module.
    let found: FARPROC = unsafe { GetProcAddress(module, c.as_ptr() as *const u8) };
    let proc = match found {
        Some(p) => p,
        None => return None,
    };
    if size_of::<T>() != size_of::<FARPROC>() {
        return None;
    }
    // An toan: proc la dia chi ham hop le trong module; T la con tro ham cung kich thuoc;
    // tren Windows x64 moi quy uoc goi tuong duong nhau.
    Some(unsafe { std::mem::transmute_copy(&proc) })
}

impl NvmlApi {
    fn resolve(module: HMODULE) -> Option<Self> {
        let init = resolve_fn::<NvmlInitFn>(module, "nvmlInit_v2")
            .or_else(|| resolve_fn::<NvmlInitFn>(module, "nvmlInit"))?;
        let shutdown = resolve_fn::<NvmlShutdownFn>(module, "nvmlShutdown");
        let count = resolve_fn::<NvmlCountFn>(module, "nvmlDeviceGetCount_v2")
            .or_else(|| resolve_fn::<NvmlCountFn>(module, "nvmlDeviceGetCount"))?;
        let handle = resolve_fn::<NvmlHandleFn>(module, "nvmlDeviceGetHandleByIndex_v2")
            .or_else(|| resolve_fn::<NvmlHandleFn>(module, "nvmlDeviceGetHandleByIndex"))?;
        let temp = resolve_fn::<NvmlTempFn>(module, "nvmlDeviceGetTemperature")?;
        let util = resolve_fn::<NvmlUtilFn>(module, "nvmlDeviceGetUtilizationRates")?;
        let power = resolve_fn::<NvmlPowerFn>(module, "nvmlDeviceGetPowerUsage")?;
        let clock = resolve_fn::<NvmlClockFn>(module, "nvmlDeviceGetClockInfo")?;
        let memory = resolve_fn::<NvmlMemoryFn>(module, "nvmlDeviceGetMemoryInfo")?;
        let fan_pct = resolve_fn::<NvmlFanPctFn>(module, "nvmlDeviceGetFanSpeed");
        let fan_rpm = resolve_fn::<NvmlFanRpmFn>(module, "nvmlDeviceGetFanSpeedRPM");
        let field_values = resolve_fn::<NvmlFieldValuesFn>(module, "nvmlDeviceGetFieldValues");
        Some(Self {
            init,
            shutdown,
            count,
            handle,
            temp,
            util,
            power,
            clock,
            memory,
            fan_pct,
            fan_rpm,
            field_values,
        })
    }
}

/// Diem doc thong so GPU qua `nvml.dll` (nap dong, chi tu System32).
/// Khong co nvml.dll / driver -> `load()` tra `None`.
pub struct Nvml {
    module: HMODULE,
    api: NvmlApi,
}

// An toan: NVML API an toan khi goi tu nhieu luong va HMODULE giu nap vinh vien
// trong thoi gian song cua Nvml.
unsafe impl Send for Nvml {}
unsafe impl Sync for Nvml {}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GpuSample {
    pub temp_c: u32,
    pub usage_pct: u32,
    pub power_mw: Option<u32>,
    /// Cong suat da lam tron theo `aorus_gpu._power_w` (FieldValues 186 truoc, roi GetPowerUsage).
    pub power_w: u32,
    pub clock_mhz: u32,
    pub mem_clock_mhz: u32,
    pub vram_used_bytes: u64,
    pub vram_total_bytes: u64,
    pub fan_rpm: Option<u32>,
    pub fan_pct: Option<u32>,
}

impl GpuSample {
    /// `mu` trong `GpuFeedRunner`: used * 100 / max(1, total).
    pub fn vram_used_pct(&self) -> f64 {
        (self.vram_used_bytes as f64) * 100.0 / (self.vram_total_bytes.max(1) as f64)
    }

    /// Gia tri `fan` trong `GpuFeedRunner`: RPM truoc, roi den %, cuoi cung 0.
    pub fn fan(&self) -> u32 {
        self.fan_rpm.or(self.fan_pct).unwrap_or(0)
    }
}

impl Nvml {
    /// Nap `nvml.dll` chi tu System32 va goi nvmlInit. Khong co -> `None`.
    pub fn load() -> Option<Nvml> {
        let wide = wide_z("nvml.dll");
        // An toan: LoadLibraryExW voi LOAD_LIBRARY_SEARCH_SYSTEM32 chi tim trong System32;
        // khong nap DLL tu thu muc app.
        let module = unsafe {
            LoadLibraryExW(
                wide.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if module.is_null() {
            return None;
        }
        let api = match NvmlApi::resolve(module) {
            Some(a) => a,
            None => {
                // An toan: module vua LoadLibraryExW thanh cong; thieu ham thi dong lai.
                unsafe {
                    FreeLibrary(module);
                }
                return None;
            }
        };
        // An toan: init tro toi nvmlInit_v2/nvmlInit cua nvml.dll vua nap.
        if unsafe { (api.init)() } != 0 {
            // An toan: module da nap o tren, chua FreeLibrary.
            unsafe {
                FreeLibrary(module);
            }
            return None;
        }
        Some(Nvml { module, api })
    }

    pub fn gpu_count(&self) -> Option<u32> {
        let mut n: u32 = 0;
        // An toan: count tro toi ham NVML da nap; n la out hop le.
        let rc = unsafe { (self.api.count)(&mut n) };
        if rc == 0 {
            Some(n)
        } else {
            None
        }
    }

    fn device(&self, index: u32) -> Option<NvmlDevice> {
        let mut dev: NvmlDevice = std::ptr::null_mut();
        // An toan: handle tro toi ham NVML da nap; dev la out hop le.
        let rc = unsafe { (self.api.handle)(index, &mut dev) };
        if rc == 0 && !dev.is_null() {
            Some(dev)
        } else {
            None
        }
    }

    fn temp_dev(&self, dev: NvmlDevice) -> Option<u32> {
        let mut v: u32 = 0;
        // An toan: dev la handle NVML hop le; v la out hop le.
        let rc = unsafe { (self.api.temp)(dev, NVML_TEMPERATURE_GPU, &mut v) };
        if rc == 0 {
            Some(v)
        } else {
            None
        }
    }

    fn util_dev(&self, dev: NvmlDevice) -> Option<u32> {
        let mut u = NvmlUtilization::default();
        // An toan: dev hop le; u la struct out hop le.
        let rc = unsafe { (self.api.util)(dev, &mut u) };
        if rc == 0 {
            Some(u.gpu)
        } else {
            None
        }
    }

    fn power_mw_dev(&self, dev: NvmlDevice) -> Option<u32> {
        let mut v: u32 = 0;
        // An toan: dev hop le; v la out hop le.
        let rc = unsafe { (self.api.power)(dev, &mut v) };
        if rc == 0 {
            Some(v)
        } else {
            None
        }
    }

    fn clock_dev(&self, dev: NvmlDevice, clock_type: u32) -> Option<u32> {
        let mut v: u32 = 0;
        // An toan: dev hop le; v la out hop le.
        let rc = unsafe { (self.api.clock)(dev, clock_type, &mut v) };
        if rc == 0 {
            Some(v)
        } else {
            None
        }
    }

    fn memory_dev(&self, dev: NvmlDevice) -> Option<NvmlMemory> {
        let mut m = NvmlMemory::default();
        // An toan: dev hop le; m la struct out hop le.
        let rc = unsafe { (self.api.memory)(dev, &mut m) };
        if rc == 0 {
            Some(m)
        } else {
            None
        }
    }

    fn fan_rpm_dev(&self, dev: NvmlDevice) -> Option<u32> {
        let f = self.api.fan_rpm?;
        let mut info = NvmlFanSpeedInfo {
            version: NVML_FAN_SPEED_INFO_V1,
            fan: 0,
            speed: 0,
        };
        // An toan: dev hop le; info dung kich thuoc struct NVML (da assert) va duoc ghi.
        let rc = unsafe { f(dev, &mut info) };
        if rc == 0 {
            Some(info.speed)
        } else {
            None
        }
    }

    fn fan_pct_dev(&self, dev: NvmlDevice) -> Option<u32> {
        let f = self.api.fan_pct?;
        let mut v: u32 = 0;
        // An toan: dev hop le; v la out hop le.
        let rc = unsafe { f(dev, &mut v) };
        if rc == 0 {
            Some(v)
        } else {
            None
        }
    }

    /// `_power_w`: NVML_FI_DEV_POWER_INSTANT (186) truoc, roi GetPowerUsage; ca hai
    /// hong -> `None`.
    fn power_w_dev(&self, dev: NvmlDevice) -> Option<u32> {
        if let Some(field_values) = self.api.field_values {
            let mut fv = NvmlFieldValue::default();
            fv.field_id = NVML_FI_DEV_POWER_INSTANT;
            // An toan: dev hop le; fv dung kich thuoc struct NVML (da assert) va duoc ghi.
            let rc = unsafe { field_values(dev, 1, &mut fv) };
            if rc == 0 && fv.nvml_return == 0 {
                // An toan: union hop le khi nvmlReturn=0; FieldValues 186 tra uiVal (mW).
                let ui = unsafe { fv.value.ui_val };
                return Some(((ui as u64 + 999) / 1000).min(u32::MAX as u64) as u32);
            }
        }
        let mw = self.power_mw_dev(dev)?;
        Some(((mw as u64 + 999) / 1000).min(u32::MAX as u64) as u32)
    }

    pub fn temperature_c(&self, index: u32) -> Option<u32> {
        let dev = self.device(index)?;
        self.temp_dev(dev)
    }

    pub fn utilization_pct(&self, index: u32) -> Option<u32> {
        let dev = self.device(index)?;
        self.util_dev(dev)
    }

    /// `nvmlDeviceGetPowerUsage` (mW) nhu `BasicSensors` dung.
    pub fn power_mw(&self, index: u32) -> Option<u32> {
        let dev = self.device(index)?;
        self.power_mw_dev(dev)
    }

    pub fn clock_mhz(&self, index: u32) -> Option<u32> {
        let dev = self.device(index)?;
        self.clock_dev(dev, NVML_CLOCK_GRAPHICS)
    }

    pub fn mem_clock_mhz(&self, index: u32) -> Option<u32> {
        let dev = self.device(index)?;
        self.clock_dev(dev, NVML_CLOCK_MEM)
    }

    /// (total, free, used) bytes.
    pub fn memory_info(&self, index: u32) -> Option<(u64, u64, u64)> {
        let dev = self.device(index)?;
        let m = self.memory_dev(dev)?;
        Some((m.total, m.free, m.used))
    }

    pub fn fan_rpm(&self, index: u32) -> Option<u32> {
        let dev = self.device(index)?;
        self.fan_rpm_dev(dev)
    }

    pub fn fan_pct(&self, index: u32) -> Option<u32> {
        let dev = self.device(index)?;
        self.fan_pct_dev(dev)
    }

    /// Mot mau day du nhu `GpuFeedRunner._run` (temp, clock, use, mclk, memory bat buoc;
    /// power/fan khong bat buoc). Loi buoc nao -> `None`.
    pub fn sample(&self, index: u32) -> Option<GpuSample> {
        let dev = self.device(index)?;
        let temp_c = self.temp_dev(dev)?;
        let usage_pct = self.util_dev(dev)?;
        let clock_mhz = self.clock_dev(dev, NVML_CLOCK_GRAPHICS)?;
        let mem_clock_mhz = self.clock_dev(dev, NVML_CLOCK_MEM)?;
        let mem = self.memory_dev(dev)?;
        let power_mw = self.power_mw_dev(dev);
        let power_w = self.power_w_dev(dev).unwrap_or(0);
        let fan_rpm = self.fan_rpm_dev(dev);
        let fan_pct = self.fan_pct_dev(dev);
        Some(GpuSample {
            temp_c,
            usage_pct,
            power_mw,
            power_w,
            clock_mhz,
            mem_clock_mhz,
            vram_used_bytes: mem.used,
            vram_total_bytes: mem.total,
            fan_rpm,
            fan_pct,
        })
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        if let Some(shutdown) = self.api.shutdown {
            // An toan: shutdown tro toi nvmlShutdown cua nvml.dll da nap va da init.
            unsafe {
                shutdown();
            }
        }
        // An toan: module da LoadLibraryExW thanh cong, chua FreeLibrary.
        unsafe {
            FreeLibrary(self.module);
        }
    }
}

// NVML v3 dung pciDeviceId va pciSubSystemId de khong chon nham card cung hang.
#[repr(C)]
#[derive(Default)]
struct NvmlPciInfo {
    bus_id_legacy: [u8; 16],
    domain: u32,
    bus: u32,
    device: u32,
    pci_device_id: u32,
    pci_subsystem_id: u32,
    bus_id: [u8; 32],
}

const _: () = assert!(size_of::<NvmlPciInfo>() == 68);

type NvmlPciFn = unsafe extern "system" fn(NvmlDevice, *mut NvmlPciInfo) -> i32;
type NvmlFanCountFn = unsafe extern "system" fn(NvmlDevice, *mut u32) -> i32;
type NvmlFanLimitsFn = unsafe extern "system" fn(NvmlDevice, *mut u32, *mut u32) -> i32;
type NvmlFanPctV2Fn = unsafe extern "system" fn(NvmlDevice, u32, *mut u32) -> i32;
type NvmlSetFanFn = unsafe extern "system" fn(NvmlDevice, u32, u32) -> i32;
type NvmlDefaultFanFn = unsafe extern "system" fn(NvmlDevice, u32) -> i32;

pub(crate) struct NvmlVgaFans {
    nvml: Nvml,
    device: NvmlDevice,
    limits: (u32, u32, u32),
    pct: Option<NvmlFanPctV2Fn>,
    set: NvmlSetFanFn,
    default: NvmlDefaultFanFn,
}

// NVML an toan giua cac luong. Handle thiet bi ton tai cung phien NVML.
unsafe impl Send for NvmlVgaFans {}

impl Nvml {
    pub(crate) fn vga_fans(
        self,
        matches_pci: impl Fn((u32, u32)) -> bool,
    ) -> Result<NvmlVgaFans, String> {
        let module = self.module;
        let pci_fn: NvmlPciFn = resolve_fn(module, "nvmlDeviceGetPciInfo_v3")
            .ok_or("NVML thiếu hàm đọc PCI của card.")?;
        let fan_count: NvmlFanCountFn =
            resolve_fn(module, "nvmlDeviceGetNumFans").ok_or("NVML thiếu hàm đọc số quạt.")?;
        let fan_limits: NvmlFanLimitsFn = resolve_fn(module, "nvmlDeviceGetMinMaxFanSpeed")
            .ok_or("NVML thiếu hàm đọc giới hạn tốc độ quạt.")?;
        let set = resolve_fn(module, "nvmlDeviceSetFanSpeed_v2")
            .ok_or("NVML thiếu hàm đặt tốc độ quạt.")?;
        let default = resolve_fn(module, "nvmlDeviceSetDefaultFanSpeed_v2")
            .ok_or("NVML thiếu hàm trả quạt về tự động.")?;
        let count = self.gpu_count().ok_or("NVML không đọc được số GPU.")?;
        let mut target = None;
        for index in 0..count {
            let Some(device) = self.device(index) else {
                continue;
            };
            let mut pci = NvmlPciInfo::default();
            if unsafe { pci_fn(device, &mut pci) } == 0
                && matches_pci((pci.pci_device_id, pci.pci_subsystem_id))
            {
                if target.is_some() {
                    return Err("NVML thấy nhiều card khớp PCI Astral RTX 5080.".into());
                }
                target = Some(device);
            }
        }
        let device = target.ok_or("NVML không tìm thấy đúng PCI của ROG Astral RTX 5080.")?;
        let mut fans = 0;
        let rc = unsafe { fan_count(device, &mut fans) };
        if rc != 0 {
            return Err(format!("NVML không đọc được số quạt VGA ({rc})."));
        }
        if fans == 0 {
            return Err("NVML báo card không có quạt điều khiển được.".into());
        }
        let (mut min, mut max) = (0, 0);
        let rc = unsafe { fan_limits(device, &mut min, &mut max) };
        if rc != 0 {
            return Err(format!(
                "NVML không đọc được giới hạn tốc độ quạt VGA ({rc})."
            ));
        }

        Ok(NvmlVgaFans {
            nvml: self,
            device,
            limits: (fans, min, max),
            pct: resolve_fn(module, "nvmlDeviceGetFanSpeed_v2"),
            set,
            default,
        })
    }
}

impl NvmlVgaFans {
    pub(crate) fn limits(&self) -> (u32, u32, u32) {
        self.limits
    }

    pub(crate) fn temperature(&self) -> Option<u32> {
        self.nvml.temp_dev(self.device)
    }

    pub(crate) fn percent(&self, index: u32) -> Option<u32> {
        if let Some(pct) = self.pct {
            let mut value = 0;
            return (unsafe { pct(self.device, index, &mut value) } == 0).then_some(value);
        }
        // API cu chi doc duoc mot gia tri chung.
        if index == 0 {
            return self.nvml.fan_pct_dev(self.device);
        }
        None
    }

    pub(crate) fn rpm(&self, index: u32) -> Option<u32> {
        let read = self.nvml.api.fan_rpm?;
        let mut info = NvmlFanSpeedInfo {
            version: NVML_FAN_SPEED_INFO_V1,
            fan: index,
            speed: 0,
        };
        (unsafe { read(self.device, &mut info) } == 0).then_some(info.speed)
    }

    pub(crate) fn set_speed(&mut self, index: u32, pct: u32) -> Result<(), String> {
        let rc = unsafe { (self.set)(self.device, index, pct) };
        if rc != 0 {
            return Err(format!("Quạt VGA {}: ghi tốc độ lỗi ({rc}).", index + 1));
        }
        Ok(())
    }

    pub(crate) fn set_default(&mut self, index: u32) -> Result<(), String> {
        let rc = unsafe { (self.default)(self.device, index) };
        if rc != 0 {
            return Err(format!(
                "Quạt VGA {}: trả về tự động lỗi ({rc}).",
                index + 1
            ));
        }
        Ok(())
    }
}
