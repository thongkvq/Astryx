//! Ban that bulk USB tren Windows bang WinUSB, thay cho libusb/pyusb.
//!
//! - Tim interface qua GUID chung cua WinUSB `WINUSB_GUID`, loc duong dan
//!   bang `path_matches_id`; khong co thi doc `DeviceInterfaceGUIDs` /
//!   `DeviceInterfaceGUID` trong `Device Parameters` cua thiet bi.
//! - Mo handle voi `FILE_FLAG_OVERLAPPED` (WinUSB bat buoc), `WinUsb_Initialize`, doc setting 0 roi
//!   tim pipe bulk OUT/IN dau tien bang `WinUsb_QueryPipe`.
//! - `PIPE_TRANSFER_TIMEOUT` duoc dat lai truoc moi lan doc/ghi.
//! - Khong doi cau hinh thiet bi, khong gui control transfer.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};

use windows_sys::core::GUID;
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiEnumDeviceInterfaces,
    SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW, SetupDiOpenDevRegKey, DIGCF_ALLCLASSES,
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, DICS_FLAG_GLOBAL, DIREG_DEV, HDEVINFO,
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA,
};
use windows_sys::Win32::Devices::Usb::{
    UsbdPipeTypeBulk, WinUsb_Free, WinUsb_Initialize, WinUsb_QueryInterfaceSettings,
    WinUsb_QueryPipe, WinUsb_ReadPipe, WinUsb_SetPipePolicy, WinUsb_WritePipe,
    PIPE_TRANSFER_TIMEOUT, USB_ENDPOINT_DIRECTION_MASK, USB_INTERFACE_DESCRIPTOR,
    WINUSB_INTERFACE_HANDLE, WINUSB_PIPE_INFORMATION,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS,
    ERROR_SEM_TIMEOUT, ERROR_SUCCESS, GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE,
    WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegQueryValueExW, HKEY, KEY_READ,
};

use crate::io::{BulkBus, BulkDev, DeviceKind, IoError, IoResult, WriteGate};
use crate::win::hid::write_gate;
use crate::win::{map_win_error, parse_guid, path_matches_id, usb_interface_number, WINUSB_GUID};

/// Bus bulk USB that tren Windows.
#[derive(Clone, Copy, Debug, Default)]
pub struct WinUsbBus;

impl WinUsbBus {
    pub fn new() -> Self {
        WinUsbBus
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

struct WinUsbDev {
    handle: HANDLE,
    winusb: WINUSB_INTERFACE_HANDLE,
    kind: DeviceKind,
    gate: WriteGate,
    out_ep: Option<u8>,
    in_ep: Option<u8>,
}

// An toan: handle va winusb chi dung qua &mut self, khong chia se dong thoi
unsafe impl Send for WinUsbDev {}

impl Drop for WinUsbDev {
    fn drop(&mut self) {
        if !self.winusb.is_null() {
            // An toan: giai phong WinUSB truoc khi dong handle thiet bi
            unsafe {
                WinUsb_Free(self.winusb);
            }
        }
        close_handle(self.handle);
    }
}

impl BulkBus for WinUsbBus {
    fn open(
        &self,
        vid: u16,
        pid: u16,
        interface: u8,
        kind: DeviceKind,
    ) -> IoResult<Box<dyn BulkDev>> {
        let paths = device_paths(vid, pid)?;
        let mut selected: Option<String> = None;
        for path in paths {
            if usb_interface_number(&path) == interface {
                selected = Some(path);
                break;
            }
        }
        let path = match selected {
            Some(p) => p,
            None => {
                return Err(IoError::NotFound(format!(
                    "Không tìm thấy thiết bị WinUSB {:04x}:{:04x} interface {}",
                    vid, pid, interface
                )));
            }
        };
        let wide = to_wide(&path);
        // WinUsb_Initialize bat buoc handle mo voi FILE_FLAG_OVERLAPPED, du doc/ghi van dong bo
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
        let mut winusb: WINUSB_INTERFACE_HANDLE = null_mut();
        // An toan: khoi tao WinUSB tu handle thiet bi hop le
        if unsafe { WinUsb_Initialize(handle, &mut winusb) } == 0 {
            let code = last_error();
            close_handle(handle);
            return Err(map_win_error(code));
        }
        match query_endpoints(winusb) {
            Ok((out_ep, in_ep)) => Ok(Box::new(WinUsbDev {
                handle,
                winusb,
                kind,
                gate: write_gate().clone(),
                out_ep,
                in_ep,
            })),
            Err(e) => {
                // An toan: giai phong WinUSB khi mo that bai
                unsafe {
                    WinUsb_Free(winusb);
                }
                close_handle(handle);
                Err(e)
            }
        }
    }
}

impl BulkDev for WinUsbDev {
    fn endpoints(&self) -> (Option<u8>, Option<u8>) {
        (self.out_ep, self.in_ep)
    }

    fn write(&mut self, ep: u8, data: &[u8], timeout_ms: u32) -> IoResult<usize> {
        // Kiem tra khoa ghi truoc moi WinAPI
        self.gate.check(self.kind)?;
        set_pipe_timeout(self.winusb, ep, timeout_ms)?;
        let len = data.len().min(u32::MAX as usize) as u32;
        let mut transferred: u32 = 0;
        // An toan: ghi du lieu ra pipe WinUSB voi bo dem hop le
        let ok = unsafe {
            WinUsb_WritePipe(
                self.winusb,
                ep,
                data.as_ptr(),
                len,
                &mut transferred,
                null(),
            )
        };
        if ok == 0 {
            let code = last_error();
            if code == ERROR_SEM_TIMEOUT || code == WAIT_TIMEOUT {
                return Err(IoError::Timeout);
            }
            return Err(map_win_error(code));
        }
        Ok(transferred as usize)
    }

    fn read(&mut self, ep: u8, max_len: usize, timeout_ms: u32) -> IoResult<Vec<u8>> {
        if max_len == 0 {
            return Ok(Vec::new());
        }
        set_pipe_timeout(self.winusb, ep, timeout_ms)?;
        let cap = max_len.min(u32::MAX as usize);
        let mut buf = vec![0u8; cap];
        let mut transferred: u32 = 0;
        // An toan: doc tu pipe WinUSB vao bo dem da cap
        let ok = unsafe {
            WinUsb_ReadPipe(
                self.winusb,
                ep,
                buf.as_mut_ptr(),
                cap as u32,
                &mut transferred,
                null(),
            )
        };
        if ok == 0 {
            let code = last_error();
            if code == ERROR_SEM_TIMEOUT || code == WAIT_TIMEOUT {
                return Err(IoError::Timeout);
            }
            return Err(map_win_error(code));
        }
        let n = (transferred as usize).min(cap);
        buf.truncate(n);
        Ok(buf)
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

fn set_pipe_timeout(winusb: WINUSB_INTERFACE_HANDLE, ep: u8, timeout_ms: u32) -> IoResult<()> {
    let value: u32 = timeout_ms;
    // An toan: dat han cho pipe truoc moi lan doc/ghi
    let ok = unsafe {
        WinUsb_SetPipePolicy(
            winusb,
            ep,
            PIPE_TRANSFER_TIMEOUT,
            size_of::<u32>() as u32,
            &value as *const u32 as *const c_void,
        )
    };
    if ok == 0 {
        return Err(map_win_error(last_error()));
    }
    Ok(())
}

fn query_endpoints(winusb: WINUSB_INTERFACE_HANDLE) -> IoResult<(Option<u8>, Option<u8>)> {
    let mut desc = USB_INTERFACE_DESCRIPTOR::default();
    // An toan: doc mo ta interface 0 cua thiet bi WinUSB
    if unsafe { WinUsb_QueryInterfaceSettings(winusb, 0, &mut desc) } == 0 {
        return Err(map_win_error(last_error()));
    }
    let mut out_ep: Option<u8> = None;
    let mut in_ep: Option<u8> = None;
    for i in 0..desc.bNumEndpoints {
        let mut pipe = WINUSB_PIPE_INFORMATION::default();
        // An toan: doc thong tin pipe thu i cua interface
        if unsafe { WinUsb_QueryPipe(winusb, 0, i, &mut pipe) } == 0 {
            return Err(map_win_error(last_error()));
        }
        if pipe.PipeType == UsbdPipeTypeBulk {
            let is_in = (pipe.PipeId as u32) & USB_ENDPOINT_DIRECTION_MASK != 0;
            if is_in {
                if in_ep.is_none() {
                    in_ep = Some(pipe.PipeId);
                }
            } else if out_ep.is_none() {
                out_ep = Some(pipe.PipeId);
            }
        }
    }
    Ok((out_ep, in_ep))
}

fn device_paths(vid: u16, pid: u16) -> IoResult<Vec<String>> {
    let mut paths: Vec<String> = Vec::new();
    let mut used: Vec<u128> = Vec::new();
    if let Some(u) = parse_guid(WINUSB_GUID) {
        used.push(u);
        for p in interface_paths(&GUID::from_u128(u))? {
            if path_matches_id(&p, vid, pid) && !paths.contains(&p) {
                paths.push(p);
            }
        }
    }
    if paths.is_empty() {
        for u in custom_guids()? {
            if used.contains(&u) {
                continue;
            }
            used.push(u);
            let list = match interface_paths(&GUID::from_u128(u)) {
                Ok(list) => list,
                Err(_) => continue,
            };
            for p in list {
                if path_matches_id(&p, vid, pid) && !paths.contains(&p) {
                    paths.push(p);
                }
            }
        }
    }
    Ok(paths)
}

fn custom_guids() -> IoResult<Vec<u128>> {
    // An toan: liet ke moi thiet bi hien co cua moi lop
    let set = unsafe {
        SetupDiGetClassDevsW(null(), null(), null_mut(), DIGCF_ALLCLASSES | DIGCF_PRESENT)
    };
    if set == 0 || set == INVALID_HANDLE_VALUE as HDEVINFO {
        return Err(map_win_error(last_error()));
    }
    let set = DevInfoSet(set);
    let mut out: Vec<u128> = Vec::new();
    let mut idx: u32 = 0;
    loop {
        let mut info = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        // An toan: lay thong tin thiet bi thu idx trong danh sach
        let ok = unsafe { SetupDiEnumDeviceInfo(set.0, idx, &mut info) };
        if ok == 0 {
            if last_error() == ERROR_NO_MORE_ITEMS {
                break;
            }
            break;
        }
        idx = match idx.checked_add(1) {
            Some(v) => v,
            None => break,
        };
        // An toan: DIREG_DEV mo thang khoa Device Parameters cua thiet bi, chi de doc
        let hkey = unsafe {
            SetupDiOpenDevRegKey(set.0, &info, DICS_FLAG_GLOBAL, 0, DIREG_DEV, KEY_READ)
        };
        if hkey.is_null() || hkey == INVALID_HANDLE_VALUE {
            continue;
        }
        for name in ["DeviceInterfaceGUIDs", "DeviceInterfaceGUID"] {
            if let Some(bytes) = read_reg_bytes(hkey, name) {
                for u in parse_guid_list(&bytes) {
                    if !out.contains(&u) {
                        out.push(u);
                    }
                }
            }
        }
        // An toan: dong khoa thiet bi sau khi doc xong
        unsafe {
            RegCloseKey(hkey);
        }
    }
    Ok(out)
}

fn read_reg_bytes(key: HKEY, name: &str) -> Option<Vec<u8>> {
    let value = to_wide(name);
    let mut ty: u32 = 0;
    let mut size: u32 = 0;
    // An toan: doc kich thuoc gia tri registry tu khoa hop le
    let rc = unsafe {
        RegQueryValueExW(
            key,
            value.as_ptr(),
            null(),
            &mut ty,
            null_mut(),
            &mut size,
        )
    };
    if rc != ERROR_SUCCESS && rc != ERROR_MORE_DATA {
        return None;
    }
    if size == 0 {
        return None;
    }
    let mut data: Vec<u8> = vec![0u8; size as usize];
    // An toan: doc du lieu gia tri vao bo dem da cap
    let rc = unsafe {
        RegQueryValueExW(
            key,
            value.as_ptr(),
            null(),
            &mut ty,
            data.as_mut_ptr(),
            &mut size,
        )
    };
    if rc != ERROR_SUCCESS {
        return None;
    }
    let n = (size as usize).min(data.len());
    data.truncate(n);
    Some(data)
}

fn parse_guid_list(bytes: &[u8]) -> Vec<u128> {
    let mut out: Vec<u128> = Vec::new();
    let mut current: Vec<u16> = Vec::new();
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        let unit = u16::from_le_bytes([bytes[i], bytes[i + 1]]);
        i += 2;
        if unit == 0 {
            if !current.is_empty() {
                let s = String::from_utf16_lossy(&current);
                if let Some(u) = parse_guid(&s) {
                    if !out.contains(&u) {
                        out.push(u);
                    }
                }
                current.clear();
            }
        } else {
            current.push(unit);
        }
    }
    if !current.is_empty() {
        let s = String::from_utf16_lossy(&current);
        if let Some(u) = parse_guid(&s) {
            if !out.contains(&u) {
                out.push(u);
            }
        }
    }
    out
}

fn interface_paths(guid: &GUID) -> IoResult<Vec<String>> {
    // An toan: goi SetupAPI voi GUID device interface hop le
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

#[cfg(test)]
mod may_that {
    use super::{custom_guids, device_paths, parse_guid};

    // Chi liet ke tren may co gan man hinh, khong mo thiet bi: cargo test -- --ignored --nocapture
    #[test]
    #[ignore]
    fn liet_ke_winusb() {
        for (vid, pid) in [(0x1CBEu16, 0x0050u16), (0x0B05, 0x1D93)] {
            println!("{vid:04x}:{pid:04x} -> {:?}", device_paths(vid, pid));
        }
        let guids = custom_guids().unwrap_or_default();
        let turzx = parse_guid("{88bae032-5a81-49f0-bc3d-a4ff138216d6}");
        println!("guid rieng: {} cai, co TURZX: {}", guids.len(), turzx.is_some_and(|g| guids.contains(&g)));
    }
}
