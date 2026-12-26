use super::{fan, led, matches_astral, Hardware, Result};
use crate::win::system::{resolve_fn, Nvml, NvmlVgaFans};
use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::ptr::{null_mut, NonNull};
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

pub(super) struct WindowsHardware;

impl Hardware for WindowsHardware {
    fn led(&mut self) -> Result<Box<dyn led::Bus>> {
        Ok(Box::new(NvapiBus::open()?))
    }

    fn fan(&mut self) -> Result<Box<dyn fan::Driver>> {
        let nvml = Nvml::load().ok_or("Không nạp được NVML để điều khiển quạt VGA.")?;
        Ok(Box::new(nvml.vga_fans(matches_astral)?))
    }
}

impl fan::Driver for NvmlVgaFans {
    fn limits(&self) -> (u32, u32, u32) {
        self.limits()
    }

    fn temp(&self) -> Option<u32> {
        self.temperature()
    }

    fn pct(&self, index: u32) -> Option<u32> {
        self.percent(index)
    }

    fn rpm(&self, index: u32) -> Option<u32> {
        self.rpm(index)
    }

    fn set(&mut self, index: u32, pct: u32) -> Result<()> {
        self.set_speed(index, pct)
    }

    fn auto(&mut self, index: u32) -> Result<()> {
        self.set_default(index)
    }
}

type Gpu = *mut c_void;
type Query = unsafe extern "C" fn(u32) -> *const c_void;
type Init = unsafe extern "C" fn() -> i32;
type Enumerate = unsafe extern "C" fn(*mut Gpu, *mut i32) -> i32;
type Pci = unsafe extern "C" fn(Gpu, *mut u32, *mut u32, *mut u32, *mut u32) -> i32;
type I2c = unsafe extern "C" fn(Gpu, *mut I2cInfoV3, *mut u32) -> i32;

// Layout NV_I2C_INFO_V3 theo astral_probe.py (Windows x64).
#[repr(C)]
struct I2cInfoV3 {
    version: u32,
    display_mask: u32,
    is_ddc_port: u8,
    i2c_dev_address: u8,
    i2c_reg_address: *mut u8,
    reg_addr_size: u32,
    data: *mut u8,
    size: u32,
    i2c_speed: u32,
    i2c_speed_khz: u32,
    port_id: u8,
    is_port_id_set: u32,
}

const _: () = {
    assert!(size_of::<I2cInfoV3>() == 64);
    assert!(offset_of!(I2cInfoV3, i2c_reg_address) == 16);
    assert!(offset_of!(I2cInfoV3, data) == 32);
    assert!(offset_of!(I2cInfoV3, is_port_id_set) == 56);
};

struct Library {
    module: HMODULE,
    unload: Option<Init>,
}

// Thu vien va handle GPU ton tai cung bus. Controller tuan tu hoa moi giao dich.
unsafe impl Send for Library {}

impl Library {
    fn open() -> Result<Self> {
        let name: Vec<u16> = "nvapi64.dll".encode_utf16().chain([0]).collect();
        let module =
            unsafe { LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null() {
            return Err("Không nạp được NVAPI từ System32.".into());
        }
        Ok(Self {
            module,
            unload: None,
        })
    }

    fn proc<T: Copy>(query: Query, id: u32) -> Result<T> {
        assert_eq!(size_of::<T>(), size_of::<*const c_void>());
        let proc = unsafe { query(id) };
        if proc.is_null() {
            return Err(format!("NVAPI thiếu hàm {id:#010X}."));
        }
        // Cac ID co kieu ham C tuong ung trong astral_probe.py.
        Ok(unsafe { std::mem::transmute_copy(&proc) })
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            if let Some(unload) = self.unload {
                unload();
            }
            FreeLibrary(self.module);
        }
    }
}

struct NvapiBus {
    _library: Library,
    gpu: NonNull<c_void>,
    ids: (u32, u32),
    read: I2c,
    write: I2c,
}

// Handle opaque, chi duoc dung qua NVAPI duoi khoa Controller.
unsafe impl Send for NvapiBus {}

impl NvapiBus {
    fn open() -> Result<Self> {
        let mut library = Library::open()?;
        let query: Query = resolve_fn(library.module, "nvapi_QueryInterface")
            .ok_or("NVAPI thiếu hàm truy vấn giao diện.")?;
        let init: Init = Library::proc(query, 0x0150_E828)?;
        let unload: Init = Library::proc(query, 0xD22B_DD7E)?;
        let enumerate: Enumerate = Library::proc(query, 0xE5AC_921F)?;
        let pci: Pci = Library::proc(query, 0x2DDF_B66E)?;
        let read = Library::proc(query, 0x4D7B_0709)?;
        let write = Library::proc(query, 0x283A_C65A)?;
        let rc = unsafe { init() };
        if rc != 0 {
            return Err(format!("Khởi tạo NVAPI lỗi ({rc})."));
        }
        library.unload = Some(unload);

        let mut gpus = [null_mut(); 64];
        let mut count = 0;
        let rc = unsafe { enumerate(gpus.as_mut_ptr(), &mut count) };
        if rc != 0 || !(0..=gpus.len() as i32).contains(&count) {
            return Err(format!("Không đọc được danh sách GPU qua NVAPI ({rc})."));
        }
        let mut selected = None;
        for gpu in gpus[..count as usize]
            .iter()
            .copied()
            .filter_map(NonNull::new)
        {
            let (mut device, mut subsystem, mut revision, mut ext_device) = (0, 0, 0, 0);
            let rc = unsafe {
                pci(
                    gpu.as_ptr(),
                    &mut device,
                    &mut subsystem,
                    &mut revision,
                    &mut ext_device,
                )
            };
            let ids = (device, subsystem);
            if rc == 0 && matches_astral(ids) {
                if selected.is_some() {
                    return Err("Có nhiều card khớp PCI Astral RTX 5080.".into());
                }
                selected = Some((gpu, ids));
            }
        }
        let (gpu, ids) = selected.ok_or("Không tìm thấy đúng PCI của ROG Astral RTX 5080.")?;
        Ok(Self {
            _library: library,
            gpu,
            ids,
            read,
            write,
        })
    }

    fn transfer(&self, call: I2c, address: u8, mut command: u8, data: &mut [u8]) -> Result<()> {
        if address != led::ADDRESS {
            return Err(format!(
                "LED VGA: từ chối truy cập địa chỉ I2C {address:#04X}."
            ));
        }
        let mut info = I2cInfoV3 {
            version: (3 << 16) | size_of::<I2cInfoV3>() as u32,
            display_mask: 0,
            is_ddc_port: 0,
            i2c_dev_address: address << 1,
            i2c_reg_address: &mut command,
            reg_addr_size: 1,
            data: data.as_mut_ptr(),
            size: data.len() as u32,
            i2c_speed: 0xFFFF,
            i2c_speed_khz: 0,
            port_id: 1,
            is_port_id_set: 1,
        };
        let mut extra = 0;
        // Handle da khop PCI, cac bo dem con song trong suot lenh I2C dong bo.
        let rc = unsafe { call(self.gpu.as_ptr(), &mut info, &mut extra) };
        if rc != 0 {
            return Err(format!("LED VGA: giao dịch I2C {command:#04X} lỗi ({rc})."));
        }
        Ok(())
    }
}

impl led::Bus for NvapiBus {
    fn pci(&self) -> (u32, u32) {
        self.ids
    }

    fn read(&mut self, address: u8, command: u8) -> Result<u8> {
        let mut data = [0];
        self.transfer(self.read, address, command, &mut data)?;
        Ok(data[0])
    }

    fn write(&mut self, mut transaction: led::Write) -> Result<()> {
        let (address, command, data) = transaction.packet();
        self.transfer(self.write, address, command, data)
    }
}
