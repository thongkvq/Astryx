//! Cau noi thiet bi qua sidecar cam bien: quat (`FanHardware`) va LED RAM (`EneBus`).
//!
//! Moi lenh deu qua `SensorHandle::request` (co `id`, cho phan hoi, co timeout).
//! Khoa ghi `WriteGate` duoc kiem tra truoc moi lenh se gui di; khoa dong thi
//! tra `WriteLocked` va khong gui dong nao cho helper.

use astryx_device::fan::{FanChannel, FanError, FanHardware};
use astryx_device::io::{DeviceKind, IoError, WriteGate};
use astryx_device::ram_led::{EneBus, EneDevice, RamLedError};
use serde_json::{json, Value};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use super::SensorHandle;

/// Thoi gian cho mac dinh cua cac lenh quat (`fan_*`).
pub const FAN_TIMEOUT: Duration = Duration::from_secs(3);
/// Thoi gian cho mac dinh cua `ene_read` / `ene_write`.
pub const ENE_TIMEOUT: Duration = Duration::from_secs(5);
/// Thoi gian cho mac dinh cua `ene_detect` (quet nhieu dia chi nen lau hon).
pub const ENE_DETECT_TIMEOUT: Duration = Duration::from_secs(8);
/// So thanh ghi toi da trong mot lenh `ene_read`.
pub const ENE_MAX_READ_REGS: usize = 256;
/// So cap (thanh ghi, gia tri) toi da trong mot lenh `ene_write`.
pub const ENE_MAX_WRITES: usize = 1024;

const ENE_ADDRS: [i64; 2] = [0x71, 0x73];
const ENE_SENTINEL_REG: u16 = 0x80A0;
const ENE_SENTINEL_VALUE: u8 = 0xAA;

#[derive(Default)]
struct FanLocal {
    open: bool,
    /// So lan helper khoi dong lai tai thoi diem `open` thanh cong.
    opened_restarts: u64,
    name: String,
}

/// `FanHardware` goi helper cam bien qua `fan_open` / `fan_list` / `fan_set_pwm`
/// / `fan_bios` / `fan_restore`.
pub struct SidecarFan {
    handle: SensorHandle,
    gate: WriteGate,
    timeout: Duration,
    local: Mutex<FanLocal>,
}

impl SidecarFan {
    pub fn new(handle: SensorHandle, gate: WriteGate) -> Self {
        Self {
            handle,
            gate,
            timeout: FAN_TIMEOUT,
            local: Mutex::new(FanLocal::default()),
        }
    }

    /// Dat thoi gian cho cho moi lenh quat (mac dinh `FAN_TIMEOUT`).
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Dong bo trang thai mo cuc bo voi so lan helper khoi dong lai.
    fn sync_open(&self) -> bool {
        let restarts = self.handle.restarts();
        let mut local = lock(&self.local);
        if local.open && local.opened_restarts != restarts {
            local.open = false;
            local.name.clear();
        }
        local.open
    }

    fn clear_open(&self) {
        let mut local = lock(&self.local);
        local.open = false;
        local.name.clear();
    }

    /// Ten chip quat da mo (rong neu chua mo hoac helper da khoi dong lai).
    pub fn chip_name(&self) -> String {
        let _ = self.sync_open();
        let local = lock(&self.local);
        local.name.clone()
    }

    fn request(&self, cmd: Value) -> Result<Value, FanError> {
        self.handle
            .request(cmd, self.timeout)
            .map_err(FanError::Message)
    }
}

impl FanHardware for SidecarFan {
    fn open(&self, reprobe: bool) -> Result<(String, usize), FanError> {
        check_fan_gate(&self.gate)?;
        let restarts_before = self.handle.restarts();
        let response = self.request(json!({"cmd": "fan_open", "reprobe": reprobe}))?;
        let name = field_str(&response, "name", "Phản hồi fan_open")
            .map_err(FanError::Message)?
            .to_string();
        let count =
            field_u64(&response, "count", "Phản hồi fan_open").map_err(FanError::Message)?;
        let count = usize::try_from(count)
            .map_err(|_| FanError::Message("Phản hồi fan_open: số kênh quá lớn".to_string()))?;
        let restarts_after = self.handle.restarts();
        if restarts_after != restarts_before {
            self.clear_open();
            return Err(FanError::Message(
                "Tiến trình phụ cảm biến đã khởi động lại trong khi mở quạt".to_string(),
            ));
        }
        {
            let mut local = lock(&self.local);
            local.open = true;
            local.opened_restarts = restarts_after;
            local.name = name.clone();
        }
        Ok((name, count))
    }

    fn snapshot(&self) -> Result<Vec<FanChannel>, FanError> {
        // Chua mo cuc bo (hoac helper da khoi dong lai) thi khong gui lenh nao.
        if !self.sync_open() {
            return Ok(Vec::new());
        }
        check_fan_gate(&self.gate)?;
        let restarts_before = self.handle.restarts();
        let response = self.request(json!({"cmd": "fan_list"}))?;
        if self.handle.restarts() != restarts_before {
            self.clear_open();
            return Ok(Vec::new());
        }
        let open =
            field_bool(&response, "open", "Phản hồi fan_list").map_err(FanError::Message)?;
        if !open {
            self.clear_open();
            return Ok(Vec::new());
        }
        let channels = parse_fan_channels(&response)?;
        Ok(channels)
    }

    fn set_pwm(&self, idx: i64, pct: f64) -> Result<bool, FanError> {
        check_fan_gate(&self.gate)?;
        if !pct.is_finite() {
            return Err(FanError::Message(
                "Phần trăm điều khiển quạt không hợp lệ (không phải số hữu hạn)".to_string(),
            ));
        }
        let pct = clamp_pct(pct);
        let response = self.request(json!({
            "cmd": "fan_set_pwm",
            "idx": idx,
            "pct": pct,
        }))?;
        field_bool(&response, "written", "Phản hồi fan_set_pwm").map_err(FanError::Message)
    }

    fn set_bios(&self, idx: i64) -> Result<bool, FanError> {
        check_fan_gate(&self.gate)?;
        let response = self.request(json!({"cmd": "fan_bios", "idx": idx}))?;
        field_bool(&response, "written", "Phản hồi fan_bios").map_err(FanError::Message)
    }

    fn restore_all_bios(&self, only_touched: bool) -> Result<(), FanError> {
        check_fan_gate(&self.gate)?;
        let response = self.request(json!({
            "cmd": "fan_restore",
            "only_touched": only_touched,
        }))?;
        let _ = field_u64(&response, "restored", "Phản hồi fan_restore")
            .map_err(FanError::Message)?;
        Ok(())
    }

    fn close(&self, restore_bios: bool) -> Result<(), FanError> {
        let mut result = Ok(());
        // restore_bios=true thi luon gui fan_restore (neu khoa dong thi bao
        // WriteLocked); restore_bios=false thi khong gui lenh nao. Du ket qua ra
        // sao, trang thai mo cuc bo van duoc xoa.
        if restore_bios {
            result = check_fan_gate(&self.gate).and_then(|()| {
                let response = self.request(json!({
                    "cmd": "fan_restore",
                    "only_touched": true,
                }))?;
                let _ = field_u64(&response, "restored", "Phản hồi fan_restore")
                    .map_err(FanError::Message)?;
                Ok(())
            });
        }
        self.clear_open();
        result
    }

    fn is_open(&self) -> bool {
        self.sync_open()
    }
}

/// `EneBus` goi helper cam bien qua `ene_detect` / `ene_read` / `ene_write`.
///
/// Ca ba lenh (ke ca doc/quet) deu can quyen ghi `ram-led` vi doc thanh ghi ENE
/// co ghi chi so thanh ghi.
pub struct SidecarEne {
    handle: SensorHandle,
    gate: WriteGate,
    timeout: Duration,
    detect_timeout: Duration,
}

impl SidecarEne {
    pub fn new(handle: SensorHandle, gate: WriteGate) -> Self {
        Self {
            handle,
            gate,
            timeout: ENE_TIMEOUT,
            detect_timeout: ENE_DETECT_TIMEOUT,
        }
    }

    /// Dat thoi gian cho cho moi lenh LED RAM (ca `ene_detect`).
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self.detect_timeout = timeout;
        self
    }

    fn request(&self, cmd: Value, timeout: Duration) -> Result<Value, RamLedError> {
        self.handle
            .request(cmd, timeout)
            .map_err(RamLedError::Message)
    }
}

impl EneBus for SidecarEne {
    fn detect(&self) -> Result<Vec<EneDevice>, RamLedError> {
        check_ene_gate(&self.gate)?;
        let response = self.request(json!({"cmd": "ene_detect"}), self.detect_timeout)?;
        let devices = match response.get("devices") {
            Some(Value::Array(items)) => items,
            Some(_) => {
                return Err(RamLedError::Message(
                    "Phản hồi ene_detect: trường 'devices' không phải mảng".to_string(),
                ))
            }
            None => {
                return Err(RamLedError::Message(
                    "Phản hồi ene_detect: thiếu trường 'devices'".to_string(),
                ))
            }
        };
        let mut out = Vec::with_capacity(devices.len());
        for (i, item) in devices.iter().enumerate() {
            let ctx = format!("Thiết bị LED RAM thứ {}", i + 1);
            if !item.is_object() {
                return Err(RamLedError::Message(format!(
                    "{ctx}: phần tử không phải đối tượng"
                )));
            }
            out.push(EneDevice {
                bus_port: field_i64(item, "bus_port", &ctx).map_err(RamLedError::Message)?,
                addr: field_i64(item, "addr", &ctx).map_err(RamLedError::Message)?,
                name: field_str(item, "name", &ctx)
                    .map_err(RamLedError::Message)?
                    .to_string(),
                leds: field_i64(item, "leds", &ctx).map_err(RamLedError::Message)?,
            });
        }
        Ok(out)
    }

    fn read_regs(&self, dev: &EneDevice, regs: &[u16]) -> Result<Vec<u8>, RamLedError> {
        check_ene_gate(&self.gate)?;
        validate_ene_addr(dev.addr)?;
        if regs.is_empty() {
            return Err(RamLedError::Message(
                "Danh sách thanh ghi cần đọc của LED RAM rỗng".to_string(),
            ));
        }
        if regs.len() > ENE_MAX_READ_REGS {
            return Err(RamLedError::Message(format!(
                "Quá nhiều thanh ghi LED RAM trong một lệnh đọc ({} > {ENE_MAX_READ_REGS})",
                regs.len()
            )));
        }
        let reg_wire: Vec<u16> = regs.to_vec();
        let response = self.request(
            json!({
                "cmd": "ene_read",
                "bus_port": dev.bus_port,
                "addr": dev.addr,
                "regs": reg_wire,
            }),
            self.timeout,
        )?;
        let values = match response.get("values") {
            Some(Value::Array(items)) => items,
            Some(_) => {
                return Err(RamLedError::Message(
                    "Phản hồi ene_read: trường 'values' không phải mảng".to_string(),
                ))
            }
            None => {
                return Err(RamLedError::Message(
                    "Phản hồi ene_read: thiếu trường 'values'".to_string(),
                ))
            }
        };
        if values.len() != regs.len() {
            return Err(RamLedError::Message(format!(
                "Số giá trị LED RAM trả về không khớp (yêu cầu {}, nhận {})",
                regs.len(),
                values.len()
            )));
        }
        let mut out = Vec::with_capacity(values.len());
        for (i, item) in values.iter().enumerate() {
            let ctx = format!("Phản hồi ene_read: giá trị thứ {}", i + 1);
            out.push(parse_u8(item, &ctx).map_err(RamLedError::Message)?);
        }
        Ok(out)
    }

    fn write_regs(&self, dev: &EneDevice, writes: &[(u16, u8)]) -> Result<(), RamLedError> {
        check_ene_gate(&self.gate)?;
        validate_ene_addr(dev.addr)?;
        if writes.is_empty() {
            return Err(RamLedError::Message(
                "Danh sách lệnh ghi LED RAM rỗng".to_string(),
            ));
        }
        if writes.len() > ENE_MAX_WRITES {
            return Err(RamLedError::Message(format!(
                "Quá nhiều lệnh ghi LED RAM trong một yêu cầu ({} > {ENE_MAX_WRITES})",
                writes.len()
            )));
        }
        // Kieu u16/u8 da bao dam thanh ghi 0..65535 va gia tri 0..255.
        let mut wire: Vec<Value> = Vec::with_capacity(writes.len());
        for (i, (reg, value)) in writes.iter().enumerate() {
            if *reg == ENE_SENTINEL_REG && *value == ENE_SENTINEL_VALUE {
                return Err(RamLedError::Message(format!(
                    "Từ chối ghi giá trị 0xAA vào thanh ghi 0x80A0 của LED RAM (lượt ghi thứ {})",
                    i + 1
                )));
            }
            wire.push(json!([*reg, *value]));
        }
        let response = self.request(
            json!({
                "cmd": "ene_write",
                "bus_port": dev.bus_port,
                "addr": dev.addr,
                "writes": wire,
            }),
            self.timeout,
        )?;
        let count = field_u64(&response, "count", "Phản hồi ene_write")
            .map_err(RamLedError::Message)?;
        if count != writes.len() as u64 {
            return Err(RamLedError::Message(format!(
                "Số lệnh ghi LED RAM được thực hiện không khớp (gửi {}, nhận {count})",
                writes.len()
            )));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- kiem tra / parse

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn check_fan_gate(gate: &WriteGate) -> Result<(), FanError> {
    match gate.check(DeviceKind::Fan) {
        Ok(()) => Ok(()),
        Err(IoError::WriteLocked(_)) => Err(FanError::WriteLocked(DeviceKind::Fan)),
        Err(other) => Err(FanError::Io(other)),
    }
}

fn check_ene_gate(gate: &WriteGate) -> Result<(), RamLedError> {
    match gate.check(DeviceKind::RamLed) {
        Ok(()) => Ok(()),
        Err(IoError::WriteLocked(_)) => Err(RamLedError::WriteLocked(DeviceKind::RamLed)),
        Err(other) => Err(RamLedError::Io(other)),
    }
}

fn validate_ene_addr(addr: i64) -> Result<(), RamLedError> {
    if ENE_ADDRS.contains(&addr) {
        Ok(())
    } else {
        Err(RamLedError::Message(format!(
            "Địa chỉ thiết bị LED RAM không hợp lệ ({addr:#x}); chỉ cho phép 0x71 hoặc 0x73"
        )))
    }
}

/// Clamp 0..100 va chuan hoa -0.0 thanh 0.0 truoc khi gui.
fn clamp_pct(pct: f64) -> f64 {
    let clamped = pct.clamp(0.0, 100.0);
    if clamped <= 0.0 {
        0.0
    } else if clamped >= 100.0 {
        100.0
    } else {
        clamped
    }
}

fn parse_fan_channels(response: &Value) -> Result<Vec<FanChannel>, FanError> {
    let channels = match response.get("channels") {
        Some(Value::Array(items)) => items,
        Some(_) => {
            return Err(FanError::Message(
                "Phản hồi fan_list: trường 'channels' không phải mảng".to_string(),
            ))
        }
        None => {
            return Err(FanError::Message(
                "Phản hồi fan_list: thiếu trường 'channels'".to_string(),
            ))
        }
    };
    let mut out = Vec::with_capacity(channels.len());
    for (i, item) in channels.iter().enumerate() {
        let ctx = format!("Kênh quạt thứ {}", i + 1);
        if !item.is_object() {
            return Err(FanError::Message(format!(
                "{ctx}: phần tử không phải đối tượng"
            )));
        }
        let channel = FanChannel {
            id: field_str(item, "id", &ctx)
                .map_err(FanError::Message)?
                .to_string(),
            idx: field_i64(item, "idx", &ctx).map_err(FanError::Message)?,
            hw_name: field_str(item, "hw_name", &ctx)
                .map_err(FanError::Message)?
                .to_string(),
            rpm: field_f64(item, "rpm", &ctx).map_err(FanError::Message)?,
            pwm: field_f64(item, "pwm", &ctx).map_err(FanError::Message)?,
            ctrl_mode: field_str(item, "ctrl_mode", &ctx)
                .map_err(FanError::Message)?
                .to_string(),
            has_ctrl: field_bool(item, "has_ctrl", &ctx).map_err(FanError::Message)?,
        };
        out.push(channel);
    }
    Ok(out)
}

fn field_str<'a>(value: &'a Value, key: &str, ctx: &str) -> Result<&'a str, String> {
    match value.get(key) {
        Some(Value::String(s)) => Ok(s.as_str()),
        Some(_) => Err(format!("{ctx}: trường '{key}' không phải chuỗi")),
        None => Err(format!("{ctx}: thiếu trường '{key}'")),
    }
}

fn field_bool(value: &Value, key: &str, ctx: &str) -> Result<bool, String> {
    match value.get(key) {
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("{ctx}: trường '{key}' không phải bool")),
        None => Err(format!("{ctx}: thiếu trường '{key}'")),
    }
}

fn field_i64(value: &Value, key: &str, ctx: &str) -> Result<i64, String> {
    match value.get(key) {
        Some(Value::Number(n)) => {
            if let Some(v) = n.as_i64() {
                Ok(v)
            } else if let Some(v) = n.as_u64() {
                i64::try_from(v).map_err(|_| format!("{ctx}: trường '{key}' vượt quá giới hạn"))
            } else {
                Err(format!("{ctx}: trường '{key}' không phải số nguyên"))
            }
        }
        Some(_) => Err(format!("{ctx}: trường '{key}' không phải số nguyên")),
        None => Err(format!("{ctx}: thiếu trường '{key}'")),
    }
}

fn field_u64(value: &Value, key: &str, ctx: &str) -> Result<u64, String> {
    match value.get(key) {
        Some(Value::Number(n)) => n
            .as_u64()
            .ok_or_else(|| format!("{ctx}: trường '{key}' không phải số nguyên không âm")),
        Some(_) => Err(format!("{ctx}: trường '{key}' không phải số nguyên")),
        None => Err(format!("{ctx}: thiếu trường '{key}'")),
    }
}

fn field_f64(value: &Value, key: &str, ctx: &str) -> Result<f64, String> {
    match value.get(key) {
        Some(Value::Number(n)) => match n.as_f64() {
            Some(v) if v.is_finite() => Ok(v),
            _ => Err(format!("{ctx}: trường '{key}' không đọc được thành số")),
        },
        Some(_) => Err(format!("{ctx}: trường '{key}' không phải số")),
        None => Err(format!("{ctx}: thiếu trường '{key}'")),
    }
}

fn parse_u8(value: &Value, ctx: &str) -> Result<u8, String> {
    match value {
        Value::Number(n) => {
            if let Some(v) = n.as_u64() {
                if v <= 255 {
                    Ok(v as u8)
                } else {
                    Err(format!("{ctx}: giá trị {v} vượt quá 255"))
                }
            } else if let Some(v) = n.as_i64() {
                if (0..=255).contains(&v) {
                    Ok(v as u8)
                } else {
                    Err(format!("{ctx}: giá trị {v} ngoài khoảng 0..255"))
                }
            } else {
                Err(format!("{ctx}: không phải số nguyên"))
            }
        }
        _ => Err(format!("{ctx}: không phải số")),
    }
}
