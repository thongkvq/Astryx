//! Ban that HID tren Windows, hanh vi theo hidapi.
//!
//! - Liet ke bang SetupAPI voi GUID HID lay tu `HidD_GetHidGuid`; mo tung
//!   interface voi quyen truy cap 0 chi de doc thuoc tinh/chuoi/caps, khong ghi
//!   gi ra thiet bi.
//! - Mo that voi `GENERIC_READ | GENERIC_WRITE`, chia se doc+ghi, overlapped.
//! - Ghi co han cho 1000 ms roi `CancelIoEx`; doc giu mot lenh dang treo qua
//!   cac lan het gio (nhu hidapi) de khong mat goi.
//! - Moi lan gui byte ra thiet bi deu hoi khoa ghi truoc moi WinAPI.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;

use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, HDEVINFO,
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HidD_FreePreparsedData, HidD_GetAttributes, HidD_GetHidGuid, HidD_GetPreparsedData,
    HidD_GetProductString, HidD_GetSerialNumberString, HidD_SetFeature, HidP_GetCaps,
    HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS, PHIDP_PREPARSED_DATA,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_INSUFFICIENT_BUFFER, ERROR_IO_PENDING,
    GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::{CancelIoEx, DeviceIoControl, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use crate::io::{DeviceKind, HidBus, HidDev, HidInfo, IoError, IoResult, WriteGate};
use crate::win::{hid_interface_number, map_win_error, pad_report, strip_zero_report_id};

/// `IOCTL_HID_GET_FEATURE` = CTL_CODE(FILE_DEVICE_KEYBOARD = 0x0b, 100,
/// METHOD_OUT_DIRECT = 2, FILE_ANY_ACCESS = 0). windows-sys 0.61.2 khong xuat
/// hang so nay nen tinh theo cong thuc CTL_CODE.
const IOCTL_HID_GET_FEATURE: u32 = 0x000B_0192;

/// Han cho co dinh cua lan ghi overlapped (ms).
const WRITE_TIMEOUT_MS: u32 = 1000;

/// So don vi UTF-16 toi da khi doc chuoi product/serial (giong hidapi).
const STRING_MAX_UNITS: usize = 128;

/// Khoa ghi dung chung cho moi thiet bi that tren Windows (HID va WinUSB).
/// Mac dinh dong; chi mo tung loai bang `write_gate().allow(kind)`.
static WRITE_GATE: OnceLock<WriteGate> = OnceLock::new();

/// Lay khoa ghi dung chung cua cac bus that tren Windows.
pub fn write_gate() -> &'static WriteGate {
    WRITE_GATE.get_or_init(WriteGate::closed)
}

/// Bus HID that tren Windows.
#[derive(Clone, Copy, Debug, Default)]
pub struct WinHidBus;

impl WinHidBus {
    pub fn new() -> Self {
        WinHidBus
    }
}

impl HidBus for WinHidBus {
    fn enumerate(&self, vid: u16, pid: u16) -> IoResult<Vec<HidInfo>> {
        let paths = enumerate_interface_paths(&hid_guid())?;
        let mut out = Vec::new();
        for path in paths {
            if let Some(info) = probe_device(&path) {
                if (vid == 0 || info.vid == vid) && (pid == 0 || info.pid == pid) {
                    out.push(info);
                }
            }
        }
        Ok(out)
    }

    fn open(&self, path: &str, kind: DeviceKind) -> IoResult<Box<dyn HidDev>> {
        let handle = open_device(path)?;
        let caps = match query_caps(handle) {
            Ok(caps) => caps,
            Err(e) => {
                close_handle(handle);
                return Err(e);
            }
        };
        Ok(Box::new(WinHidDev {
            handle,
            kind,
            gate: write_gate().clone(),
            output_report_len: caps.OutputReportByteLength as usize,
            feature_report_len: caps.FeatureReportByteLength as usize,
            input_report_len: caps.InputReportByteLength as usize,
            pending: None,
        }))
    }
}

struct HandleGuard(HANDLE);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        close_handle(self.0);
    }
}

struct DevInfoSet(HDEVINFO);

impl Drop for DevInfoSet {
    fn drop(&mut self) {
        // An toan: giai phong danh sach thiet bi SetupAPI da tao
        unsafe {
            SetupDiDestroyDeviceInfoList(self.0);
        }
    }
}

struct PendingRead {
    handle: HANDLE,
    ov: Box<OVERLAPPED>,
    event: HANDLE,
    buf: Vec<u8>,
    done: bool,
}

impl Drop for PendingRead {
    fn drop(&mut self) {
        if !self.done {
            // An toan: huy lenh doc dang treo tren handle hop le
            unsafe {
                CancelIoEx(self.handle, self.ov.as_ref());
            }
            let mut transferred: u32 = 0;
            // An toan: cho lenh doc huy xong truoc khi giai phong bo dem
            unsafe {
                GetOverlappedResult(self.handle, self.ov.as_ref(), &mut transferred, 1);
            }
        }
        close_handle(self.event);
    }
}

struct WinHidDev {
    handle: HANDLE,
    kind: DeviceKind,
    gate: WriteGate,
    output_report_len: usize,
    feature_report_len: usize,
    input_report_len: usize,
    pending: Option<PendingRead>,
}

// An toan: handle va bo dem chi dung qua &mut self, khong chia se dong thoi
unsafe impl Send for WinHidDev {}

impl Drop for WinHidDev {
    fn drop(&mut self) {
        // PendingRead tu huy va cho lenh doc treo hoan tat truoc khi giai phong bo dem
        self.pending = None;
        close_handle(self.handle);
    }
}

impl HidDev for WinHidDev {
    fn write(&mut self, data: &[u8]) -> IoResult<usize> {
        // Kiem tra khoa ghi truoc moi WinAPI
        self.gate.check(self.kind)?;
        let buf = pad_report(data, self.output_report_len);
        overlapped_write(self.handle, &buf, WRITE_TIMEOUT_MS)
    }

    fn read(&mut self, max_len: usize, timeout_ms: u32) -> IoResult<Vec<u8>> {
        if max_len == 0 {
            return Ok(Vec::new());
        }
        if self.pending.is_none() {
            // Bo dem doc phai du InputReportByteLength de driver HID nhan bao cao
            let want = if self.input_report_len > 0 {
                self.input_report_len
            } else {
                max_len.min(u16::MAX as usize).max(1)
            };
            let mut buf = vec![0u8; want];
            // An toan: tao event thu cong cho lenh doc overlapped
            let event = unsafe { CreateEventW(null(), 1, 0, null()) };
            if event.is_null() {
                return Err(map_win_error(last_error()));
            }
            let mut ov = Box::new(OVERLAPPED::default());
            ov.hEvent = event;
            // An toan: doc overlapped vao bo dem va OVERLAPPED hop le
            let ret = unsafe {
                ReadFile(
                    self.handle,
                    buf.as_mut_ptr(),
                    want as u32,
                    null_mut(),
                    ov.as_mut(),
                )
            };
            if ret != 0 {
                let mut done_bytes: u32 = 0;
                // An toan: lay so byte da doc khi ReadFile hoan tat ngay
                let ok = unsafe { GetOverlappedResult(self.handle, ov.as_ref(), &mut done_bytes, 0) };
                let pending = PendingRead {
                    handle: self.handle,
                    ov,
                    event,
                    buf,
                    done: true,
                };
                if ok == 0 {
                    return Err(map_win_error(last_error()));
                }
                let n = (done_bytes as usize).min(pending.buf.len());
                return Ok(decode_report(&pending.buf[..n], max_len));
            }
            let code = last_error();
            if code != ERROR_IO_PENDING {
                let _pending = PendingRead {
                    handle: self.handle,
                    ov,
                    event,
                    buf,
                    done: true,
                };
                return Err(map_win_error(code));
            }
            self.pending = Some(PendingRead {
                handle: self.handle,
                ov,
                event,
                buf,
                done: false,
            });
        }

        let event = match self.pending.as_ref() {
            Some(p) => p.event,
            None => return Ok(Vec::new()),
        };
        // An toan: cho lenh doc dang treo tren event hop le
        let wait = unsafe { WaitForSingleObject(event, timeout_ms) };
        if wait == WAIT_TIMEOUT {
            // Het gio nhung van giu lenh doc dang treo cho lan sau
            return Ok(Vec::new());
        }
        let mut pending = match self.pending.take() {
            Some(p) => p,
            None => return Ok(Vec::new()),
        };
        if wait != WAIT_OBJECT_0 {
            let code = last_error();
            // pending drop se huy va cho hoan tat vi done = false
            return Err(map_win_error(code));
        }
        let mut transferred: u32 = 0;
        // An toan: lay ket qua lenh doc da hoan tat tren OVERLAPPED hop le
        let ok = unsafe {
            GetOverlappedResult(self.handle, pending.ov.as_ref(), &mut transferred, 0)
        };
        if ok == 0 {
            let code = last_error();
            pending.done = true;
            return Err(map_win_error(code));
        }
        pending.done = true;
        let n = (transferred as usize).min(pending.buf.len());
        Ok(decode_report(&pending.buf[..n], max_len))
    }

    fn get_feature(&mut self, report_id: u8, len: usize) -> IoResult<Vec<u8>> {
        if len == 0 {
            return Ok(Vec::new());
        }
        let cap = len.min(u32::MAX as usize);
        let mut buf = vec![0u8; cap];
        buf[0] = report_id;
        let returned = device_io_control_sync(self.handle, IOCTL_HID_GET_FEATURE, &mut buf)?;
        let n = (returned as usize).min(cap);
        buf.truncate(n);
        Ok(buf)
    }

    fn send_feature(&mut self, data: &[u8]) -> IoResult<usize> {
        // Kiem tra khoa ghi truoc moi WinAPI
        self.gate.check(self.kind)?;
        let buf = pad_report(data, self.feature_report_len);
        // An toan: HidD_SetFeature gui bao cao feature tu bo dem hop le
        let ok = unsafe {
            HidD_SetFeature(self.handle, buf.as_ptr() as *const c_void, buf.len() as u32)
        };
        if !ok {
            return Err(map_win_error(last_error()));
        }
        Ok(buf.len())
    }
}

fn last_error() -> u32 {
    // An toan: chi doc ma loi cua luong hien tai
    unsafe { GetLastError() }
}

fn close_handle(handle: HANDLE) {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return;
    }
    // An toan: dong handle hop le mot lan
    unsafe {
        CloseHandle(handle);
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0u16)).collect()
}

fn decode_report(raw: &[u8], max_len: usize) -> Vec<u8> {
    let mut out = strip_zero_report_id(raw);
    if out.len() > max_len {
        out.truncate(max_len);
    }
    out
}

fn hid_guid() -> GUID {
    let mut guid = GUID::default();
    // An toan: HidD_GetHidGuid ghi GUID HID vao con tro hop le
    unsafe {
        HidD_GetHidGuid(&mut guid);
    }
    guid
}

fn open_device(path: &str) -> IoResult<HANDLE> {
    let wide = to_wide(path);
    // An toan: mo thiet bi HID voi quyen doc+ghi, overlapped
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED,
            null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return Err(map_win_error(last_error()));
    }
    Ok(handle)
}

fn query_caps(handle: HANDLE) -> IoResult<HIDP_CAPS> {
    let mut preparsed: PHIDP_PREPARSED_DATA = 0;
    // An toan: lay du lieu preparsed cua handle HID hop le
    let got = unsafe { HidD_GetPreparsedData(handle, &mut preparsed) };
    let got_err = last_error();
    if !got || preparsed == 0 {
        return Err(map_win_error(got_err));
    }
    let mut caps = HIDP_CAPS::default();
    // An toan: doc caps tu preparsed data hop le
    let status = unsafe { HidP_GetCaps(preparsed, &mut caps) };
    let status_err = if status == HIDP_STATUS_SUCCESS {
        0
    } else {
        last_error()
    };
    // An toan: giai phong preparsed data da cap
    unsafe {
        HidD_FreePreparsedData(preparsed);
    }
    if status != HIDP_STATUS_SUCCESS {
        if status_err == 0 {
            return Err(IoError::Other("HidP_GetCaps that bai".to_string()));
        }
        return Err(map_win_error(status_err));
    }
    Ok(caps)
}

fn hid_string(handle: HANDLE, product: bool) -> String {
    let mut buf: Vec<u16> = vec![0u16; STRING_MAX_UNITS];
    let ok = if product {
        // An toan: doc chuoi product UTF-16 vao bo dem du lon
        unsafe {
            HidD_GetProductString(
                handle,
                buf.as_mut_ptr() as *mut c_void,
                (buf.len() * size_of::<u16>()) as u32,
            )
        }
    } else {
        // An toan: doc chuoi serial UTF-16 vao bo dem du lon
        unsafe {
            HidD_GetSerialNumberString(
                handle,
                buf.as_mut_ptr() as *mut c_void,
                (buf.len() * size_of::<u16>()) as u32,
            )
        }
    };
    if !ok {
        return String::new();
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

fn probe_device(path: &str) -> Option<HidInfo> {
    let wide = to_wide(path);
    // An toan: mo thiet bi voi quyen truy cap 0 chi de doc thong tin
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return None;
    }
    let guard = HandleGuard(handle);
    let mut attrs = HIDD_ATTRIBUTES {
        Size: size_of::<HIDD_ATTRIBUTES>() as u32,
        ..Default::default()
    };
    // An toan: doc attributes trong handle HID hop le
    if !unsafe { HidD_GetAttributes(guard.0, &mut attrs) } {
        return None;
    }
    let caps = match query_caps(guard.0) {
        Ok(caps) => caps,
        Err(_) => return None,
    };
    let product = hid_string(guard.0, true);
    let serial = hid_string(guard.0, false);
    Some(HidInfo {
        path: path.to_string(),
        vid: attrs.VendorID,
        pid: attrs.ProductID,
        interface_number: hid_interface_number(path),
        usage_page: caps.UsagePage,
        usage: caps.Usage,
        product,
        serial,
    })
}

fn enumerate_interface_paths(guid: &GUID) -> IoResult<Vec<String>> {
    // An toan: goi SetupAPI voi GUID HID hop le
    let set = unsafe {
        SetupDiGetClassDevsW(
            guid,
            null(),
            null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    };
    if set == 0 || set == INVALID_HANDLE_VALUE as HDEVINFO {
        return Err(map_win_error(last_error()));
    }
    let set = DevInfoSet(set);
    let mut out: Vec<String> = Vec::new();
    let mut idx: u32 = 0;
    loop {
        let mut did = SP_DEVICE_INTERFACE_DATA {
            cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        // An toan: liet ke interface thu idx trong danh sach SetupAPI hop le
        let ok = unsafe { SetupDiEnumDeviceInterfaces(set.0, null(), guid, idx, &mut did) };
        if ok == 0 {
            // Het interface hoac loi: giu phan da co, khong lam hong danh sach
            break;
        }
        if let Some(path) = interface_detail_path(set.0, &did) {
            out.push(path);
        }
        idx = match idx.checked_add(1) {
            Some(v) => v,
            None => break,
        };
    }
    Ok(out)
}

fn interface_detail_path(set: HDEVINFO, did: &SP_DEVICE_INTERFACE_DATA) -> Option<String> {
    let mut required: u32 = 0;
    // An toan: goi lan dau de lay kich thuoc can thiet cho duong dan
    let ok = unsafe {
        SetupDiGetDeviceInterfaceDetailW(set, did, null_mut(), 0, &mut required, null_mut())
    };
    if ok != 0 {
        return None;
    }
    let code = last_error();
    if code != ERROR_INSUFFICIENT_BUFFER || required == 0 {
        return None;
    }
    let words = (required as usize + size_of::<u64>() - 1) / size_of::<u64>();
    if words == 0 {
        return None;
    }
    let mut buf: Vec<u64> = vec![0u64; words];
    let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
    // An toan: buf du lon va can chinh, ghi cbSize truoc khi goi
    unsafe {
        (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
    }
    // An toan: lay duong dan interface voi bo dem da cap
    let ok = unsafe {
        SetupDiGetDeviceInterfaceDetailW(set, did, detail, required, &mut required, null_mut())
    };
    if ok == 0 {
        return None;
    }
    let byte_cap = buf.len() * size_of::<u64>();
    if byte_cap <= 4 {
        return None;
    }
    let max_units = (byte_cap - 4) / size_of::<u16>();
    let path_ptr = (buf.as_ptr() as *const u8).wrapping_add(4) as *const u16;
    // An toan: path_ptr nam trong bo dem da cap va du max_units don vi u16
    let units: Vec<u16> = unsafe {
        let mut n = 0usize;
        while n < max_units {
            if *path_ptr.add(n) == 0 {
                break;
            }
            n += 1;
        }
        std::slice::from_raw_parts(path_ptr, n).to_vec()
    };
    Some(String::from_utf16_lossy(&units))
}

fn device_io_control_sync(handle: HANDLE, ioctl: u32, buf: &mut [u8]) -> IoResult<u32> {
    let len = buf.len().min(u32::MAX as usize) as u32;
    let ptr = buf.as_mut_ptr();
    // An toan: tao event thu cong cho DeviceIoControl overlapped
    let event = unsafe { CreateEventW(null(), 1, 0, null()) };
    if event.is_null() {
        return Err(map_win_error(last_error()));
    }
    let mut ov = OVERLAPPED::default();
    ov.hEvent = event;
    // An toan: DeviceIoControl tren handle overlapped voi OVERLAPPED hop le
    let ret = unsafe {
        DeviceIoControl(
            handle,
            ioctl,
            ptr as *const c_void,
            len,
            ptr as *mut c_void,
            len,
            null_mut(),
            &mut ov,
        )
    };
    let result = if ret != 0 {
        let mut n: u32 = 0;
        // An toan: lay so byte da tra khi DeviceIoControl hoan tat ngay
        let ok = unsafe { GetOverlappedResult(handle, &ov, &mut n, 0) };
        if ok == 0 {
            Err(map_win_error(last_error()))
        } else {
            Ok(n)
        }
    } else {
        let code = last_error();
        if code != ERROR_IO_PENDING {
            Err(map_win_error(code))
        } else {
            let mut n: u32 = 0;
            // An toan: cho DeviceIoControl overlapped hoan tat
            let ok = unsafe { GetOverlappedResult(handle, &ov, &mut n, 1) };
            if ok == 0 {
                Err(map_win_error(last_error()))
            } else {
                Ok(n)
            }
        }
    };
    close_handle(event);
    result
}

fn overlapped_write(handle: HANDLE, buf: &[u8], timeout_ms: u32) -> IoResult<usize> {
    // An toan: tao event thu cong cho lenh ghi overlapped
    let event = unsafe { CreateEventW(null(), 1, 0, null()) };
    if event.is_null() {
        return Err(map_win_error(last_error()));
    }
    let mut ov = OVERLAPPED::default();
    ov.hEvent = event;
    let len = buf.len().min(u32::MAX as usize) as u32;
    // An toan: ghi overlapped tu bo dem va OVERLAPPED hop le
    let ret = unsafe { WriteFile(handle, buf.as_ptr(), len, null_mut(), &mut ov) };
    if ret != 0 {
        let mut written: u32 = 0;
        // An toan: lay so byte da ghi khi WriteFile hoan tat ngay
        let ok = unsafe { GetOverlappedResult(handle, &ov, &mut written, 0) };
        let code = if ok == 0 { Some(last_error()) } else { None };
        close_handle(event);
        return match code {
            Some(c) => Err(map_win_error(c)),
            None => Ok(written as usize),
        };
    }
    let err = last_error();
    if err != ERROR_IO_PENDING {
        close_handle(event);
        return Err(map_win_error(err));
    }
    // An toan: cho lenh ghi overlapped hoan tat tren event hop le
    let wait = unsafe { WaitForSingleObject(event, timeout_ms) };
    if wait == WAIT_OBJECT_0 {
        let mut written: u32 = 0;
        // An toan: lay ket qua lenh ghi da hoan tat
        let ok = unsafe { GetOverlappedResult(handle, &ov, &mut written, 0) };
        let code = if ok == 0 { Some(last_error()) } else { None };
        close_handle(event);
        return match code {
            Some(c) => Err(map_win_error(c)),
            None => Ok(written as usize),
        };
    }
    let code = if wait == WAIT_TIMEOUT { 0 } else { last_error() };
    // An toan: huy lenh ghi dang treo tren handle hop le
    unsafe {
        CancelIoEx(handle, &ov);
    }
    let mut transferred: u32 = 0;
    // An toan: cho lenh ghi huy xong truoc khi dong event va giai phong bo dem
    unsafe {
        GetOverlappedResult(handle, &ov, &mut transferred, 1);
    }
    close_handle(event);
    if wait == WAIT_TIMEOUT {
        Err(IoError::Timeout)
    } else {
        Err(map_win_error(code))
    }
}
