//! Vung nho chung HWiNFO64 (chi doc): `OpenFileMappingW` + `MapViewOfFile` +
//! `VirtualQuery` de khong doc qua vung da map; giai ma bang
//! `astryx_core::hwinfo::decode_shared` (giong `rog_lcd.HwinfoSensors.read`).
//! Khong co HWiNFO / vung hong -> rong, khong bao loi (khong log lap lai).

use core::ffi::c_void;
use core::mem::size_of;

use astryx_core::hwinfo;
use serde_json::{Map, Value};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};

const FILE_MAP_READ: u32 = 0x0000_0004;
const HWINFO_SHARED_HEADER_LEN: usize = 44;
const MAX_SHARED_VIEW: u64 = 64 * 1024 * 1024;
const NAMES: [&str; 2] = ["Global\\HWiNFO_SENS_SM2", "HWiNFO_SENS_SM2"];

#[link(name = "kernel32")]
extern "system" {
    fn OpenFileMappingW(
        dw_desired_access: u32,
        b_inherit_handle: i32,
        lp_name: *const u16,
    ) -> HANDLE;
    fn MapViewOfFile(
        h_file_mapping_object: HANDLE,
        dw_desired_access: u32,
        dw_file_offset_high: u32,
        dw_file_offset_low: u32,
        dw_number_of_bytes_to_map: usize,
    ) -> *mut c_void;
    fn UnmapViewOfFile(lp_base_address: *const c_void) -> i32;
    fn VirtualQuery(
        lp_address: *const c_void,
        lp_buffer: *mut MemoryBasicInformation,
        dw_length: usize,
    ) -> usize;
}

#[repr(C)]
struct MemoryBasicInformation {
    base_address: *mut c_void,
    allocation_base: *mut c_void,
    allocation_protect: u32,
    partition_id: u16,
    region_size: usize,
    state: u32,
    protect: u32,
    type_: u32,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<MemoryBasicInformation>() == 48);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<MemoryBasicInformation>() == 28);

fn wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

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
        // An toan: handle do OpenFileMappingW cap va chua dong.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

struct MappedView(*const u8);

impl Drop for MappedView {
    fn drop(&mut self) {
        // An toan: con tro do MapViewOfFile tra ve va chua UnmapViewOfFile.
        unsafe {
            UnmapViewOfFile(self.0 as *const c_void);
        }
    }
}

/// Mo vung nho chung cua HWiNFO64 (chi doc) va tra nguyen bytes tu dau vung
/// (gom 44 byte header) du de giai ma sensor va reading. `None` neu khong co.
/// Handle va view duoc dong khi ra khoi ham (ke ca khi loi).
pub fn read_shared_raw() -> Option<Vec<u8>> {
    let mut handle = None;
    for name in NAMES {
        let wide = wide_z(name);
        // An toan: OpenFileMappingW chi mo vung nho chung da ton tai, khong tao moi.
        let h = unsafe { OpenFileMappingW(FILE_MAP_READ, 0, wide.as_ptr()) };
        if !h.is_null() {
            handle = OwnedHandle::new(h);
            if handle.is_some() {
                break;
            }
        }
    }
    let handle = handle?;
    // An toan: handle la mapping vua mo voi FILE_MAP_READ; view duoc MappedView unmap khi xong.
    let addr = unsafe { MapViewOfFile(handle.0, FILE_MAP_READ, 0, 0, 0) };
    if addr.is_null() {
        return None;
    }
    let view = MappedView(addr as *const u8);
    let mut mbi = MemoryBasicInformation {
        base_address: std::ptr::null_mut(),
        allocation_base: std::ptr::null_mut(),
        allocation_protect: 0,
        partition_id: 0,
        region_size: 0,
        state: 0,
        protect: 0,
        type_: 0,
    };
    // An toan: VirtualQuery chi doc thong tin vung nho tai dia chi view da map.
    let got = unsafe {
        VirtualQuery(
            view.0 as *const c_void,
            &mut mbi,
            size_of::<MemoryBasicInformation>(),
        )
    };
    if got == 0 || mbi.region_size < HWINFO_SHARED_HEADER_LEN {
        return None;
    }
    let region = mbi.region_size as u64;
    // An toan: view hop le it nhat `region` bytes (VirtualQuery da tra ve), region >= 44.
    let header = unsafe { std::slice::from_raw_parts(view.0, HWINFO_SHARED_HEADER_LEN) };
    let read_u32 = |off: usize| -> u64 {
        u32::from_le_bytes([header[off], header[off + 1], header[off + 2], header[off + 3]]) as u64
    };
    let s_off = read_u32(20);
    let s_size = read_u32(24);
    let s_num = read_u32(28);
    let r_off = read_u32(32);
    let r_size = read_u32(36);
    let r_num = read_u32(40);
    let s_end = s_off.checked_add(s_size.checked_mul(s_num)?)?;
    let r_end = r_off.checked_add(r_size.checked_mul(r_num)?)?;
    let needed = (HWINFO_SHARED_HEADER_LEN as u64).max(s_end).max(r_end);
    if needed > region || needed > MAX_SHARED_VIEW {
        return None;
    }
    let needed = needed as usize;
    // An toan: needed <= region (so byte view hop le); copy ra Vec truoc khi unmap.
    Some(unsafe { std::slice::from_raw_parts(view.0, needed).to_vec() })
}

/// Doc va giai ma vung nho chung HWiNFO; khong co/hong -> map rong.
pub fn read() -> Value {
    let bytes = match read_shared_raw() {
        Some(b) => b,
        None => return Value::Object(Map::new()),
    };
    let mut ok = false;
    hwinfo::decode_shared(&bytes, &mut ok)
}
