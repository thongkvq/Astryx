use super::config::{LedConfig, LedMode};
use super::{matches_astral, Log, Result};

pub(super) const ADDRESS: u8 = 0x67;
const COUNT: u16 = 30;
const CONTROL: u16 = 0x8020;
const EFFECT: u16 = 0x8160;
const APPLY: u16 = 0x80A0;

pub(super) trait Bus: Send {
    fn pci(&self) -> (u32, u32);
    fn read(&mut self, address: u8, command: u8) -> Result<u8>;
    fn write(&mut self, transaction: Write) -> Result<()>;
}

// Chi lop thanh ghi ENE duoc tao giao dich ghi. Bus chi duoc lay goi da kiem tra.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(super) struct Write {
    command: u8,
    bytes: [u8; 2],
    len: usize,
}

#[cfg(any(windows, test))]
impl Write {
    pub fn packet(&mut self) -> (u8, u8, &mut [u8]) {
        (ADDRESS, self.command, &mut self.bytes[..self.len])
    }
}

fn set_pointer(bus: &mut dyn Bus, reg: u16) -> Result<()> {
    bus.write(Write {
        command: 0x00,
        bytes: reg.to_be_bytes(),
        len: 2,
    })
}

struct Snapshot {
    colors: [u8; (COUNT * 3) as usize],
    control: [u8; 4],
}

pub(super) struct Led {
    bus: Box<dyn Bus>,
    pub firmware: String,
    snapshot: Option<Snapshot>,
}

fn writable(address: u8, reg: u16, value: u8) -> bool {
    address == ADDRESS
        && (matches!(reg, 0x8020..=0x8023 | 0x8100..=0x8159 | 0x8160..=0x81B9)
            || (reg == APPLY && value == 0x01))
}

fn read_register(bus: &mut dyn Bus, reg: u16) -> Result<u8> {
    set_pointer(bus, reg)?;
    bus.read(ADDRESS, 0x81)
}

// Moi lenh ghi du lieu ENE deu di qua day, kiem tra truoc ca lenh dat con tro.
fn write_register(bus: &mut dyn Bus, address: u8, reg: u16, value: u8) -> Result<()> {
    if !writable(address, reg, value) {
        return Err(format!(
            "LED VGA: từ chối ghi {address:#04X}/{reg:#06X}={value:#04X}."
        ));
    }
    set_pointer(bus, reg)?;
    bus.write(Write {
        command: 0x01,
        bytes: [value, 0],
        len: 1,
    })
}

impl Led {
    pub fn verify(mut bus: Box<dyn Bus>, log: &Log<'_>) -> Result<Self> {
        if !matches_astral(bus.pci()) {
            return Err("Không tìm thấy đúng PCI của ROG Astral RTX 5080.".into());
        }
        for i in 0..16 {
            if bus.read(ADDRESS, 0xA0 + i)? != i {
                return Err("Chữ ký I2C của LED VGA không khớp ENE.".into());
            }
        }
        log("LED VGA: đặt con trỏ để đọc firmware và số LED.");
        let mut name = [0; 16];
        for (i, byte) in name.iter_mut().enumerate() {
            *byte = read_register(bus.as_mut(), 0x1000 + i as u16)?;
        }
        let name = name.split(|b| *b == 0).next().unwrap_or_default();
        let firmware = String::from_utf8_lossy(name);
        if !name.starts_with(b"AUMA0-E6K5") || !name.iter().all(u8::is_ascii_graphic) {
            return Err("Firmware LED VGA không khớp AUMA0-E6K5.".into());
        }
        if u16::from(read_register(bus.as_mut(), 0x1C03)?) != COUNT {
            return Err("Số LED VGA không khớp 30 LED của Astral RTX 5080.".into());
        }
        Ok(Self {
            bus,
            firmware: firmware.into_owned(),
            snapshot: None,
        })
    }

    pub fn apply(&mut self, cfg: &LedConfig, log: &Log<'_>) -> Result<()> {
        if self.snapshot.is_none() {
            // Chi can luu hai vung se sua. Mau Direct duoc giu nguyen.
            log("LED VGA: đặt con trỏ để đọc trạng thái ban đầu.");
            let mut snapshot = Snapshot {
                colors: [0; (COUNT * 3) as usize],
                control: [0; 4],
            };
            for (i, byte) in snapshot.control.iter_mut().enumerate() {
                *byte = read_register(self.bus.as_mut(), CONTROL + i as u16)?;
            }
            for (i, byte) in snapshot.colors.iter_mut().enumerate() {
                *byte = read_register(self.bus.as_mut(), EFFECT + i as u16)?;
            }
            self.snapshot = Some(snapshot);
        }
        let rgb = u32::from_str_radix(&cfg.color[1..], 16)
            .map_err(|_| "Màu LED VGA không hợp lệ.".to_string())?;
        let scale = |v: u32| (((v & 255) * u32::from(cfg.brightness) + 50) / 100) as u8;
        let rbg = [scale(rgb >> 16), scale(rgb), scale(rgb >> 8)];
        let mode = cfg.mode as u8;
        let speed = ((100 - u16::from(cfg.speed)) * 4 + 50) / 100;
        log(match cfg.mode {
            LedMode::Off => "LED VGA: ghi hiệu ứng tắt đèn.",
            LedMode::Static => "LED VGA: ghi hiệu ứng tĩnh.",
            LedMode::Breathing => "LED VGA: ghi hiệu ứng thở.",
            LedMode::Rainbow => "LED VGA: ghi hiệu ứng cầu vồng.",
        });
        if cfg.mode != LedMode::Off {
            for i in 0..COUNT * 3 {
                write_register(self.bus.as_mut(), ADDRESS, EFFECT + i, rbg[i as usize % 3])?;
            }
        }
        Self::write_control(self.bus.as_mut(), [0, mode, speed as u8, 0])
    }

    pub fn restore(&mut self, log: &Log<'_>) -> Result<()> {
        let Some(snapshot) = &self.snapshot else {
            return Ok(());
        };
        log("LED VGA: ghi lại trạng thái ban đầu.");
        for (i, &byte) in snapshot.colors.iter().enumerate() {
            write_register(self.bus.as_mut(), ADDRESS, EFFECT + i as u16, byte)?;
        }
        Self::write_control(self.bus.as_mut(), snapshot.control)?;
        self.snapshot = None;
        Ok(())
    }

    fn write_control(bus: &mut dyn Bus, control: [u8; 4]) -> Result<()> {
        for i in [1, 2, 3, 0] {
            write_register(bus, ADDRESS, CONTROL + i, control[i as usize])?;
        }
        write_register(bus, ADDRESS, APPLY, 0x01)
    }
}

#[cfg(test)]
pub(super) fn try_write(bus: &mut dyn Bus, address: u8, reg: u16, value: u8) -> Result<()> {
    write_register(bus, address, reg, value)
}
