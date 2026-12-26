//! LED RAM (ENE) qua sidecar (task 49).
//!
//! Ban Rust cua `ene_dram.py`: khong mo SMBus truc tiep; moi thao tac di qua
//! `EneBus` (sidecar C# `ene_detect`/`ene_read`/`ene_write`). Phan tinh lenh
//! ghi nam o `astryx_core::ram_led`; o day kiem tra lai tung lenh truoc khi
//! gui ra bus.
//!
//! Khac biet co y so voi Python: chi cho ghi 0x71/0x73. Python cho ghi
//! 0x70..0x77; core/ban Rust tu choi cac dia chi khac truoc khi gui bus.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};

use astryx_core::ram_led as core_ram;
use astryx_core::ram_led::{
    EFFECT_CODES, HW_WRITE_ADDRS, REG_DIRECT, REG_DIRECT_COLORS, REG_DIRECTION, REG_EFFECT_COLORS,
    REG_MODE, REG_SPEED,
};
use serde_json::{Map, Value};

use crate::io::{Clock, DeviceKind, IoError};

const PROBE_MIN: i64 = 0x70;
const PROBE_MAX: i64 = 0x77;
const REG_APPLY: u16 = 0x80A0;

/// Mot thanh LED RAM da duoc sidecar xac minh.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EneDevice {
    pub bus_port: i64,
    pub addr: i64,
    pub name: String,
    pub leds: i64,
}

/// Loi khi dieu khien LED RAM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RamLedError {
    /// Loi giao thuc / kiem tra (`EneError` cua Python).
    Message(String),
    /// Khoa ghi cua `DeviceKind::RamLed` dang dong; khong co lenh nao ra bus.
    WriteLocked(DeviceKind),
    /// Loi vao/ra cua bus hoac sidecar.
    Io(IoError),
}

impl RamLedError {
    /// Ten loai loi, trung ten lop ngoai le Python (tru WriteLocked/Io).
    pub fn kind(&self) -> &'static str {
        match self {
            RamLedError::Message(_) => "EneError",
            RamLedError::WriteLocked(_) => "WriteLocked",
            RamLedError::Io(_) => "IoError",
        }
    }

    pub fn message(&self) -> String {
        match self {
            RamLedError::Message(s) => s.clone(),
            RamLedError::WriteLocked(k) => IoError::WriteLocked(*k).to_string(),
            RamLedError::Io(e) => e.to_string(),
        }
    }
}

impl fmt::Display for RamLedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for RamLedError {}

impl From<IoError> for RamLedError {
    fn from(e: IoError) -> RamLedError {
        match e {
            IoError::WriteLocked(k) => RamLedError::WriteLocked(k),
            other => RamLedError::Io(other),
        }
    }
}

/// Kenh SMBus ma sidecar cung cap cho LED RAM.
pub trait EneBus: Send + Sync {
    /// Quet cac thanh da xac minh (ten AUDA/AUMA, da clamp LED).
    fn detect(&self) -> Result<Vec<EneDevice>, RamLedError>;
    /// Doc cac thanh ghi theo dung thu tu `regs`.
    fn read_regs(&self, dev: &EneDevice, regs: &[u16]) -> Result<Vec<u8>, RamLedError>;
    /// Ghi mot lo cac cap (reg, value) theo dung thu tu.
    fn write_regs(&self, dev: &EneDevice, writes: &[(u16, u8)]) -> Result<(), RamLedError>;
}

/// Driver LED RAM ENE DDR5.
pub struct EneDram {
    bus: Arc<dyn EneBus>,
    clock: Arc<dyn Clock>,
    log: Box<dyn Fn(&str) + Send + Sync>,
    devices: Mutex<Vec<EneDevice>>,
}

impl EneDram {
    pub fn new(
        bus: Arc<dyn EneBus>,
        clock: Arc<dyn Clock>,
        log: Box<dyn Fn(&str) + Send + Sync>,
    ) -> EneDram {
        EneDram {
            bus,
            clock,
            log,
            devices: Mutex::new(Vec::new()),
        }
    }

    fn lock_devices(&self) -> MutexGuard<'_, Vec<EneDevice>> {
        self.devices.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn devices(&self) -> Vec<EneDevice> {
        self.lock_devices().clone()
    }

    /// Quet bus, loc lai tung thiet bi truoc khi luu.
    pub fn detect(&self) -> Result<Vec<EneDevice>, RamLedError> {
        let raw = self.bus.detect()?;
        let mut out: Vec<EneDevice> = Vec::new();
        for d in raw {
            if !(PROBE_MIN..=PROBE_MAX).contains(&d.addr) {
                (self.log)(&format!(
                    "LED RAM: bỏ qua 0x{} (địa chỉ lạ).",
                    hex_num(d.addr as i128)
                ));
                continue;
            }
            if !is_ene_name(&d.name) {
                (self.log)(&format!(
                    "LED RAM: bỏ qua 0x{} (tên lạ '{}').",
                    hex_num(d.addr as i128),
                    d.name
                ));
                continue;
            }
            let leds = d.leds.clamp(1, 16);
            let dev = EneDevice {
                bus_port: d.bus_port,
                addr: d.addr,
                name: d.name,
                leds,
            };
            (self.log)(&format!(
                "LED RAM: thấy {} tại 0x{} (bus {}, {} LED).",
                dev.name,
                hex_num(dev.addr as i128),
                dev.bus_port,
                leds
            ));
            out.push(dev);
        }
        *self.lock_devices() = out.clone();
        Ok(out)
    }

    fn ensure_detected(&self) -> Result<Vec<EneDevice>, RamLedError> {
        let mut devs = self.devices();
        if devs.is_empty() {
            let _ = self.detect()?;
            devs = self.devices();
        }
        if devs.is_empty() {
            return Err(RamLedError::Message(
                "Không tìm thấy LED RAM ENE (AUDA/AUMA) trên SMBus.".to_string(),
            ));
        }
        Ok(devs)
    }

    fn send_writes(&self, dev: &EneDevice, raw: &Value) -> Result<(), RamLedError> {
        let writes = checked_writes(raw)?;
        if writes.is_empty() {
            return Ok(());
        }
        self.bus.write_regs(dev, &writes)
    }

    /// Dat hieu ung + mau cho moi thanh da xac minh.
    pub fn apply(
        &self,
        effect: &str,
        colors: &Value,
        speed: i64,
        brightness: i64,
    ) -> Result<(), RamLedError> {
        let devices = self.ensure_detected()?;
        let key = effect.trim().to_lowercase();
        if !EFFECT_CODES.iter().any(|(k, _)| *k == key) {
            return Err(RamLedError::Message(format!(
                "Hiệu ứng LED RAM không hợp lệ: {}",
                py_repr(effect)
            )));
        }
        let speed_v = speed.clamp(0, 4);
        let bright_v = brightness.clamp(0, 100);
        let effect_v = Value::String(effect.to_string());
        let speed_json = Value::from(speed_v);
        let bright_json = Value::from(bright_v);
        for dev in &devices {
            check_write_addr(dev)?;
            let devs_json = core_devices_json(dev);
            let raw = core_ram::apply(
                &devs_json,
                &effect_v,
                colors,
                &speed_json,
                &bright_json,
            )
            .map_err(map_core_err)?;
            self.send_writes(dev, &raw)?;
        }
        Ok(())
    }

    /// Tat LED RAM (mode 0) khong dong vao mau.
    pub fn off(&self) -> Result<(), RamLedError> {
        let devices = self.ensure_detected()?;
        for dev in &devices {
            check_write_addr(dev)?;
            let raw = core_ram::off(&core_devices_json(dev)).map_err(map_core_err)?;
            self.send_writes(dev, &raw)?;
        }
        Ok(())
    }

    /// Doc trang thai hien tai tung thanh de khoi phuc.
    pub fn read_state(&self) -> Result<Value, RamLedError> {
        let devices = self.ensure_detected()?;
        let mut out: Vec<Value> = Vec::new();
        for dev in &devices {
            out.push(self.read_one_state(dev)?);
        }
        Ok(Value::Array(out))
    }

    fn read_one_state(&self, dev: &EneDevice) -> Result<Value, RamLedError> {
        let leds = dev.leds.clamp(1, 16) as usize;
        let mut regs: Vec<u16> = vec![REG_DIRECT, REG_MODE, REG_SPEED, REG_DIRECTION];
        for i in 0..leds {
            let off = REG_EFFECT_COLORS
                .checked_add((3 * i) as u16)
                .ok_or_else(|| RamLedError::Message("Thanh ghi mau LED RAM vượt giới hạn.".into()))?;
            regs.push(off);
            regs.push(off + 1);
            regs.push(off + 2);
        }
        let base = self.bus.read_regs(dev, &regs)?;
        if base.len() != regs.len() {
            return Err(RamLedError::Message(format!(
                "Đọc LED RAM 0x{}: nhận {} giá trị, cần {}.",
                hex_num(dev.addr as i128),
                base.len(),
                regs.len()
            )));
        }
        let direct = base[0];
        let mode = base[1];
        let speed = base[2];
        let direction = base[3];
        let mut colors: Vec<Value> = Vec::with_capacity(leds);
        for i in 0..leds {
            let off = 4 + 3 * i;
            colors.push(rgb_json(base[off], base[off + 2], base[off + 1]));
        }

        let mut direct_colors: Option<Vec<Value>> = None;
        if direct != 0 {
            let mut dregs: Vec<u16> = Vec::with_capacity(3 * leds);
            for i in 0..leds {
                let off = REG_DIRECT_COLORS
                    .checked_add((3 * i) as u16)
                    .ok_or_else(|| {
                        RamLedError::Message("Thanh ghi mau trực tiếp LED RAM vượt giới hạn.".into())
                    })?;
                dregs.push(off);
                dregs.push(off + 1);
                dregs.push(off + 2);
            }
            let dc = self.bus.read_regs(dev, &dregs)?;
            if dc.len() != dregs.len() {
                return Err(RamLedError::Message(format!(
                    "Đọc màu trực tiếp LED RAM 0x{}: nhận {} giá trị, cần {}.",
                    hex_num(dev.addr as i128),
                    dc.len(),
                    dregs.len()
                )));
            }
            let mut arr: Vec<Value> = Vec::with_capacity(leds);
            for i in 0..leds {
                let off = 3 * i;
                arr.push(rgb_json(dc[off], dc[off + 2], dc[off + 1]));
            }
            direct_colors = Some(arr);
        }

        let mut m = Map::new();
        m.insert("bus_port".to_string(), Value::from(dev.bus_port));
        m.insert("addr".to_string(), Value::from(dev.addr));
        m.insert("name".to_string(), Value::String(dev.name.clone()));
        m.insert("leds".to_string(), Value::from(dev.leds));
        m.insert("direct".to_string(), Value::from(direct));
        m.insert("mode".to_string(), Value::from(mode));
        m.insert("speed".to_string(), Value::from(speed));
        m.insert("direction".to_string(), Value::from(direction));
        m.insert("colors".to_string(), Value::Array(colors));
        if let Some(dc) = direct_colors {
            m.insert("direct_colors".to_string(), Value::Array(dc));
        }
        Ok(Value::Object(m))
    }

    /// Ghi lai dung trang thai do `read_state()` tra ve.
    pub fn restore(&self, states: &Value) -> Result<(), RamLedError> {
        if !py_truthy(states) {
            return Ok(());
        }
        let devices = self.ensure_detected()?;
        let items = state_items(states)?;
        for st in &items {
            self.restore_one(st, &devices)?;
        }
        Ok(())
    }

    fn restore_one(&self, st: &Value, devices: &[EneDevice]) -> Result<(), RamLedError> {
        let m = match st {
            Value::Object(m) if !is_special_map(m) => m,
            other => {
                return Err(RamLedError::Message(format!(
                    "'{}' object has no attribute 'get'",
                    py_type_name(other)
                )))
            }
        };
        let bp_val = m.get("bus_port").cloned().unwrap_or(Value::from(0));
        let addr_val = m.get("addr").cloned().unwrap_or(Value::from(-1));
        let bp = py_int_value(&bp_val)?;
        let addr = py_int_value(&addr_val)?;

        let mut exact: Option<usize> = None;
        for (i, d) in devices.iter().enumerate() {
            if d.bus_port as i128 == bp && d.addr as i128 == addr {
                exact = Some(i);
            }
        }
        let idx = match exact {
            Some(i) => i,
            None => {
                let matches: Vec<usize> = devices
                    .iter()
                    .enumerate()
                    .filter(|(_, d)| d.addr as i128 == addr)
                    .map(|(i, _)| i)
                    .collect();
                if matches.len() != 1 {
                    return Err(RamLedError::Message(format!(
                        "Không tìm thấy LED RAM 0x{} để khôi phục.",
                        hex_num(addr)
                    )));
                }
                matches[0]
            }
        };
        let dev = &devices[idx];
        check_write_addr(dev)?;
        let states_one = Value::Array(vec![st.clone()]);
        let raw = core_ram::restore(&core_devices_json(dev), &states_one)
            .map_err(map_core_err)?;
        self.send_writes(dev, &raw)
    }

    /// Do tinh `seconds` giay roi khoi phuc dung mode/mau/speed doc duoc luc dau.
    pub fn test_pattern(&self, seconds: f64) -> Result<Value, RamLedError> {
        let sticks = self.detect()?;
        if sticks.is_empty() {
            return Err(RamLedError::Message(
                "Không tìm thấy LED RAM ENE (AUDA/AUMA) trên SMBus.".to_string(),
            ));
        }
        let old = self.read_state()?;
        let red = Value::Array(vec![Value::Array(vec![
            Value::from(255),
            Value::from(0),
            Value::from(0),
        ])]);
        let apply_res = self.apply("static", &red, 2, 100);
        if apply_res.is_ok() {
            let secs = if seconds.is_nan() {
                0.0
            } else {
                seconds.max(0.0)
            };
            self.clock.sleep(secs);
        }
        let restore_res = self.restore(&old);
        match (apply_res, restore_res) {
            (_, Err(e)) => Err(e),
            (Err(e), Ok(())) => Err(e),
            (Ok(()), Ok(())) => Ok(old),
        }
    }
}

fn is_ene_name(name: &str) -> bool {
    name.starts_with("AUDA") || name.starts_with("AUMA")
}

fn core_devices_json(dev: &EneDevice) -> Value {
    let mut m = Map::new();
    m.insert("bus_port".to_string(), Value::from(dev.bus_port));
    m.insert("addr".to_string(), Value::from(dev.addr));
    m.insert("name".to_string(), Value::String(dev.name.clone()));
    m.insert("leds".to_string(), Value::from(dev.leds));
    m.insert("verified".to_string(), Value::Bool(true));
    Value::Array(vec![Value::Object(m)])
}

fn check_write_addr(dev: &EneDevice) -> Result<(), RamLedError> {
    if HW_WRITE_ADDRS.contains(&(dev.addr as i128)) {
        Ok(())
    } else {
        Err(RamLedError::Message(format!(
            "Từ chối ghi LED RAM tại địa chỉ 0x{}: chỉ cho phép 0x71/0x73.",
            hex_num(dev.addr as i128)
        )))
    }
}

fn map_core_err(e: core_ram::Error) -> RamLedError {
    let msg = if e.msg.is_empty() {
        e.kind.to_string()
    } else {
        e.msg
    };
    RamLedError::Message(msg)
}

fn int_field(v: &Value) -> Option<i64> {
    v.as_i64()
}

/// Kiem tra lai tung lenh `[addr, reg, value]` do core dung ra.
fn checked_writes(raw: &Value) -> Result<Vec<(u16, u8)>, RamLedError> {
    let arr = raw.as_array().ok_or_else(|| {
        RamLedError::Message("Kết quả dựng lệnh ghi LED RAM không hợp lệ.".to_string())
    })?;
    let mut out: Vec<(u16, u8)> = Vec::with_capacity(arr.len());
    for item in arr {
        let triple = match item {
            Value::Array(a) if a.len() == 3 => a,
            _ => {
                return Err(RamLedError::Message(
                    "Lệnh ghi LED RAM không hợp lệ.".to_string(),
                ))
            }
        };
        let addr = int_field(&triple[0]).ok_or_else(|| {
            RamLedError::Message("Địa chỉ ghi LED RAM phải là số nguyên.".to_string())
        })?;
        let reg = int_field(&triple[1]).ok_or_else(|| {
            RamLedError::Message("Thanh ghi ghi LED RAM phải là số nguyên.".to_string())
        })?;
        let val = int_field(&triple[2]).ok_or_else(|| {
            RamLedError::Message("Giá trị ghi LED RAM phải là số nguyên.".to_string())
        })?;
        if !HW_WRITE_ADDRS.contains(&(addr as i128)) {
            return Err(RamLedError::Message(format!(
                "Từ chối ghi LED RAM tới địa chỉ 0x{}: chỉ cho phép 0x71/0x73.",
                hex_num(addr as i128)
            )));
        }
        if !(0..=0xFFFF).contains(&reg) {
            return Err(RamLedError::Message(format!(
                "Thanh ghi LED RAM không hợp lệ: 0x{:X}.",
                reg
            )));
        }
        if !(0..=0xFF).contains(&val) {
            return Err(RamLedError::Message(format!(
                "Giá trị ghi LED RAM không hợp lệ: {}.",
                val
            )));
        }
        if (reg & 0xFFFF) == REG_APPLY as i64 && val == 0xAA {
            return Err(RamLedError::Message(
                "Từ chối ghi 0xAA vào 0x80A0 (lệnh ghi flash).".to_string(),
            ));
        }
        out.push((reg as u16, val as u8));
    }
    Ok(out)
}

fn rgb_json(r: u8, g: u8, b: u8) -> Value {
    Value::Array(vec![Value::from(r), Value::from(g), Value::from(b)])
}

fn hex_num(v: i128) -> String {
    if v < 0 {
        format!("-{:02X}", v.unsigned_abs())
    } else {
        format!("{:02X}", v)
    }
}

fn is_special_map(m: &Map<String, Value>) -> bool {
    m.len() == 1 && (m.contains_key("$f") || m.contains_key("$b"))
}

fn py_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::new();
    out.push(quote);
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || (c as u32) == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn py_type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) => {
            if n.is_f64() {
                "float"
            } else {
                "int"
            }
        }
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(m) => {
            if m.len() == 1 && m.contains_key("$f") {
                "float"
            } else if m.len() == 1 && m.contains_key("$b") {
                "bytes"
            } else {
                "dict"
            }
        }
    }
}

fn py_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i != 0
            } else if let Some(u) = n.as_u64() {
                u != 0
            } else if let Some(f) = n.as_f64() {
                f != 0.0
            } else {
                false
            }
        }
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => {
            if m.len() == 1 {
                if let Some(Value::String(t)) = m.get("$f") {
                    return match t.as_str() {
                        "nan" | "inf" | "-inf" => true,
                        "-0.0" => false,
                        other => other.parse::<f64>().map(|x| x != 0.0).unwrap_or(true),
                    };
                }
                if let Some(Value::String(h)) = m.get("$b") {
                    return !h.is_empty();
                }
            }
            !m.is_empty()
        }
    }
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if b.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(b.len() / 2);
    let mut i = 0usize;
    while i < b.len() {
        let hi = match b[i] {
            b'0'..=b'9' => b[i] - b'0',
            b'a'..=b'f' => b[i] - b'a' + 10,
            b'A'..=b'F' => b[i] - b'A' + 10,
            _ => return None,
        };
        let lo = match b[i + 1] {
            b'0'..=b'9' => b[i + 1] - b'0',
            b'a'..=b'f' => b[i + 1] - b'a' + 10,
            b'A'..=b'F' => b[i + 1] - b'A' + 10,
            _ => return None,
        };
        out.push((hi << 4) | lo);
        i += 2;
    }
    Some(out)
}

fn state_items(states: &Value) -> Result<Vec<Value>, RamLedError> {
    match states {
        Value::Null => Ok(Vec::new()),
        Value::Array(a) => Ok(a.clone()),
        Value::String(s) => Ok(s
            .chars()
            .map(|c| Value::String(c.to_string()))
            .collect()),
        Value::Object(m) => {
            if m.len() == 1 && m.contains_key("$f") {
                return Err(RamLedError::Message(
                    "'float' object is not iterable".to_string(),
                ));
            }
            if m.len() == 1 && m.contains_key("$b") {
                let bytes = match m.get("$b") {
                    Some(Value::String(h)) => hex_decode(h).unwrap_or_default(),
                    _ => Vec::new(),
                };
                return Ok(bytes.into_iter().map(Value::from).collect());
            }
            Ok(m.keys().map(|k| Value::String(k.clone())).collect())
        }
        Value::Number(n) => Err(RamLedError::Message(format!(
            "'{}' object is not iterable",
            if n.is_f64() { "float" } else { "int" }
        ))),
        Value::Bool(_) => Err(RamLedError::Message(
            "'bool' object is not iterable".to_string(),
        )),
    }
}

fn parse_int_str(s: &str) -> Result<i128, RamLedError> {
    let t = s.trim();
    if t.is_empty() {
        return Err(RamLedError::Message(format!(
            "invalid literal for int() with base 10: {}",
            py_repr(s)
        )));
    }
    let chars: Vec<char> = t.chars().collect();
    let mut i = 0usize;
    let mut neg = false;
    if chars[i] == '+' || chars[i] == '-' {
        neg = chars[i] == '-';
        i += 1;
    }
    let mut any = false;
    let mut prev_digit = false;
    let mut value: i128 = 0;
    while i < chars.len() {
        let c = chars[i];
        if let Some(d) = c.to_digit(10) {
            any = true;
            prev_digit = true;
            value = value
                .checked_mul(10)
                .and_then(|v| v.checked_add(d as i128))
                .ok_or_else(|| RamLedError::Message("Số quá lớn để chuyển thành int.".into()))?;
        } else if c == '_' {
            if !prev_digit || i + 1 >= chars.len() || chars[i + 1].to_digit(10).is_none() {
                return Err(RamLedError::Message(format!(
                    "invalid literal for int() with base 10: {}",
                    py_repr(s)
                )));
            }
            prev_digit = false;
        } else {
            return Err(RamLedError::Message(format!(
                "invalid literal for int() with base 10: {}",
                py_repr(s)
            )));
        }
        i += 1;
    }
    if !any || !prev_digit {
        return Err(RamLedError::Message(format!(
            "invalid literal for int() with base 10: {}",
            py_repr(s)
        )));
    }
    Ok(if neg { -value } else { value })
}

fn py_int_value(v: &Value) -> Result<i128, RamLedError> {
    match v {
        Value::Bool(b) => Ok(if *b { 1 } else { 0 }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(i as i128)
            } else if let Some(u) = n.as_u64() {
                Ok(u as i128)
            } else if let Some(f) = n.as_f64() {
                int_from_float(f)
            } else {
                Err(RamLedError::Message(
                    "int() argument must be a string, a bytes-like object or a real number, not 'object'"
                        .to_string(),
                ))
            }
        }
        Value::String(s) => parse_int_str(s),
        Value::Null => Err(RamLedError::Message(
            "int() argument must be a string, a bytes-like object or a real number, not 'NoneType'"
                .to_string(),
        )),
        Value::Array(_) => Err(RamLedError::Message(
            "int() argument must be a string, a bytes-like object or a real number, not 'list'"
                .to_string(),
        )),
        Value::Object(m) => {
            if m.len() == 1 {
                if let Some(Value::String(t)) = m.get("$f") {
                    return match t.as_str() {
                        "nan" => Err(RamLedError::Message(
                            "cannot convert float NaN to integer".to_string(),
                        )),
                        "inf" | "-inf" => Err(RamLedError::Message(
                            "cannot convert float infinity to integer".to_string(),
                        )),
                        "-0.0" => Ok(0),
                        other => match other.parse::<f64>() {
                            Ok(f) => int_from_float(f),
                            Err(_) => Err(RamLedError::Message(
                                "int() argument must be a string, a bytes-like object or a real number, not 'dict'"
                                    .to_string(),
                            )),
                        },
                    };
                }
                if let Some(Value::String(h)) = m.get("$b") {
                    let bytes = hex_decode(h).unwrap_or_default();
                    let s: String = bytes.iter().map(|&b| b as char).collect();
                    return parse_int_str(&s);
                }
            }
            Err(RamLedError::Message(
                "int() argument must be a string, a bytes-like object or a real number, not 'dict'"
                    .to_string(),
            ))
        }
    }
}

fn int_from_float(f: f64) -> Result<i128, RamLedError> {
    if f.is_nan() {
        return Err(RamLedError::Message(
            "cannot convert float NaN to integer".to_string(),
        ));
    }
    if f.is_infinite() {
        return Err(RamLedError::Message(
            "cannot convert float infinity to integer".to_string(),
        ));
    }
    Ok(f.trunc() as i128)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tu_choi_ghi_0xaa_vao_0x80a0() {
        let e = checked_writes(&json!([[0x71, 0x80A0, 0xAA]])).unwrap_err();
        assert_eq!(e.kind(), "EneError");
        assert!(e.message().contains("0xAA"));
        assert!(checked_writes(&json!([[0x71, 0x80A0, 0x01]])).is_ok());
    }

    #[test]
    fn kiem_tra_lai_moi_lenh_ghi_cua_core() {
        assert!(checked_writes(&json!([[0x70, 0x8160, 1]])).is_err());
        assert!(checked_writes(&json!([[0x72, 0x8160, 1]])).is_err());
        assert!(checked_writes(&json!([[0x74, 0x8160, 1]])).is_err());
        assert!(checked_writes(&json!([[0x71, 0x10000, 1]])).is_err());
        assert!(checked_writes(&json!([[0x71, 0x8160, 256]])).is_err());
        assert!(checked_writes(&json!([[0x71, 0x8160, -1]])).is_err());
        assert!(checked_writes(&json!([[0x71, 0x8160, 1.5]])).is_err());
        assert!(checked_writes(&json!([[0x71, 0x8160, "1"]])).is_err());
        assert!(checked_writes(&json!("x")).is_err());
        assert!(checked_writes(&json!([[0x73, 0xFFFF, 0xFF]])).is_ok());
    }

    #[test]
    fn py_truthy_theo_python() {
        assert!(!py_truthy(&Value::Null));
        assert!(!py_truthy(&json!(0)));
        assert!(!py_truthy(&json!("")));
        assert!(!py_truthy(&json!([])));
        assert!(!py_truthy(&json!({})));
        assert!(!py_truthy(&json!({"$f": "-0.0"})));
        assert!(py_truthy(&json!({"$f": "nan"})));
        assert!(py_truthy(&json!({"$b": "00"})));
        assert!(!py_truthy(&json!({"$b": ""})));
        assert!(py_truthy(&json!({"a": 1})));
    }
}
