//! Port phan thuan cua aqua_d5next.py, aqua_leakshield.py, aqua_ctl.py.
//! Khong goi Windows/HID; nhan/ tra du lieu qua serde_json::Value.

use serde_json::{Map, Value};

// ---------------------------------------------------------------- AquaError --

/// Loi kiem tra du lieu / thiet bi (thong diep tieng Viet co dau).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AquaError(pub String);

impl AquaError {
    pub fn new(msg: impl Into<String>) -> Self {
        AquaError(msg.into())
    }
    pub fn msg(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for AquaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for AquaError {}

// ---------------------------------------------------------------- tien ich chung --

/// Doc marker {"$f": "nan"|"inf"|"-inf"|"-0.0"} thanh f64.
fn as_marker(v: &Value) -> Option<f64> {
    let o = v.as_object()?;
    let s = o.get("$f")?.as_str()?;
    match s {
        "nan" => Some(f64::NAN),
        "inf" => Some(f64::INFINITY),
        "-inf" => Some(f64::NEG_INFINITY),
        "-0.0" => Some(-0.0),
        _ => None,
    }
}

/// Dict Python: object nhung khong phai marker so.
fn is_dict(v: &Value) -> bool {
    v.is_object() && as_marker(v).is_none()
}

fn dict(v: &Value) -> Option<&Map<String, Value>> {
    if as_marker(v).is_some() {
        None
    } else {
        v.as_object()
    }
}

/// Kieu khong hash duoc trong Python (list/dict); marker so thi hash duoc.
fn py_is_unhashable(v: &Value) -> bool {
    if as_marker(v).is_some() {
        return false;
    }
    matches!(v, Value::Array(_) | Value::Object(_))
}

fn fnum(x: f64) -> Value {
    match serde_json::Number::from_f64(x) {
        Some(n) => Value::Number(n),
        None => Value::Null,
    }
}

fn inum(x: i64) -> Value {
    Value::Number(serde_json::Number::from(x))
}

fn unum(x: u64) -> Value {
    Value::Number(serde_json::Number::from(x))
}

fn opt_fnum(x: Option<f64>) -> Value {
    match x {
        Some(v) => fnum(v),
        None => Value::Null,
    }
}

fn opt_unum(x: Option<u64>) -> Value {
    match x {
        Some(v) => unum(v),
        None => Value::Null,
    }
}

/// bool(v) cua Python.
fn truthy(v: &Value) -> bool {
    if let Some(f) = as_marker(v) {
        return f != 0.0;
    }
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => !n.as_f64().map_or(false, |f| f == 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// a / b nhu Python (chia 0.0 -> ZeroDivisionError).
fn py_div(a: f64, b: f64) -> Result<f64, String> {
    if b == 0.0 {
        Err("ZeroDivisionError".to_string())
    } else {
        Ok(a / b)
    }
}

/// max(r, g, b) cua Python: giu phan tu dau khi bang nhau, bo qua NaN.
fn py_max3(a: f64, b: f64, c: f64) -> f64 {
    let mut m = a;
    if b > m {
        m = b;
    }
    if c > m {
        m = c;
    }
    m
}

/// min(r, g, b) cua Python.
fn py_min3(a: f64, b: f64, c: f64) -> f64 {
    let mut m = a;
    if b < m {
        m = b;
    }
    if c < m {
        m = c;
    }
    m
}

/// int(round(x)) cua Python; round(nan) ValueError, round(inf) OverflowError.
fn py_round_to_i64(x: f64) -> Result<i64, String> {
    if x.is_nan() {
        return Err("ValueError".to_string());
    }
    if x.is_infinite() {
        return Err("OverflowError".to_string());
    }
    let r = crate::py::round(x);
    // 2^63: i64::MAX as f64 = 2^63 (lam tron len), nen phai so sanh chat.
    const LIM: f64 = 9223372036854775808.0;
    if !(r >= -LIM && r < LIM) {
        return Err("OverflowError".to_string());
    }
    Ok(r as i64)
}

/// int(s) cua Python (co so 10, chap nhan '_' giua hai chu so), tra ve int(s) % m.
fn int_str_mod(s: &str, m: i64) -> Result<i64, String> {
    let norm = normalize_py_number(s);
    let t = norm.trim_matches(|c: char| c == ' ');
    if t.is_empty() {
        return Err("ValueError".to_string());
    }
    let bytes = t.as_bytes();
    let mut i = 0usize;
    let mut neg = false;
    if bytes[0] == b'+' {
        i = 1;
    } else if bytes[0] == b'-' {
        neg = true;
        i = 1;
    }
    let body = &bytes[i..];
    if body.is_empty() {
        return Err("ValueError".to_string());
    }
    let mut modv: i64 = 0;
    let mut prev_digit = false;
    let mut saw_digit = false;
    for (j, &c) in body.iter().enumerate() {
        if c == b'_' {
            if !prev_digit {
                return Err("ValueError".to_string());
            }
            let next_ok = body.get(j + 1).map_or(false, |d| d.is_ascii_digit());
            if !next_ok {
                return Err("ValueError".to_string());
            }
            prev_digit = false;
        } else if c.is_ascii_digit() {
            let d = (c - b'0') as i64;
            modv = (modv * 10 + d) % m;
            prev_digit = true;
            saw_digit = true;
        } else {
            return Err("ValueError".to_string());
        }
    }
    if !saw_digit {
        return Err("ValueError".to_string());
    }
    let r = if neg {
        if modv == 0 {
            0
        } else {
            m - modv
        }
    } else {
        modv
    };
    Ok(r % m)
}

/// int(v) cua Python, tra ve int(v) % m (m > 0).
/// Loi: ValueError (nan/chuoi sai), OverflowError (inf), TypeError (kieu khac).
fn py_int_mod(v: &Value, m: i64) -> Result<i64, String> {
    if let Some(f) = as_marker(v) {
        if f.is_nan() {
            return Err("ValueError".to_string());
        }
        if f.is_infinite() {
            return Err("OverflowError".to_string());
        }
        let r = crate::py::fmod(f.trunc(), m as f64);
        return Ok(r as i64 % m);
    }
    match v {
        Value::Bool(b) => Ok(if *b { 1 % m } else { 0 }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                let mm = m as i128;
                let r = ((i as i128 % mm) + mm) % mm;
                Ok(r as i64)
            } else if let Some(u) = n.as_u64() {
                Ok((u % (m as u64)) as i64)
            } else if let Some(f) = n.as_f64() {
                if f.is_nan() {
                    return Err("ValueError".to_string());
                }
                if f.is_infinite() {
                    return Err("OverflowError".to_string());
                }
                let r = crate::py::fmod(f.trunc(), m as f64);
                Ok(r as i64 % m)
            } else {
                Err("TypeError".to_string())
            }
        }
        Value::String(s) => int_str_mod(s, m),
        _ => Err("TypeError".to_string()),
    }
}

/// strip() cua Python: khoang trang Unicode va \x1c-\x1f.
fn py_strip(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

/// Chu so thap phan Unicode (Nd) -> ASCII. Du cho cac khoi Nd thong dung.
fn unicode_digit(c: char) -> Option<char> {
    const ZEROS: [u32; 63] = [
        0x30, 0x660, 0x6F0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6,
        0xD66, 0xDE6, 0xE50, 0xED0, 0xF20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946,
        0x19D0, 0x1A80, 0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0,
        0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0, 0xFF10, 0x104A0, 0x10D30, 0x11066,
        0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0, 0x11650, 0x116C0,
        0x11730, 0x118E0, 0x11950, 0x11C50, 0x11D50, 0x11DA0, 0x16A60, 0x16B50,
        0x1D7CE, 0x1D7D8, 0x1D7E2, 0x1D7EC, 0x1D7F6, 0x1E140, 0x1E2F0, 0x1E950,
    ];
    let u = c as u32;
    for z in ZEROS {
        if u >= z && u <= z + 9 {
            return char::from_digit(u - z, 10);
        }
    }
    None
}

/// Chuan hoa chuoi so nhu Python: chu so Unicode -> ASCII, khoang trang -> ' '.
fn normalize_py_number(s: &str) -> String {
    s.chars()
        .map(|c| {
            if let Some(d) = unicode_digit(c) {
                d
            } else if c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c) {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// float(s) cua Python (da strip, khac rong). None neu sai.
fn parse_py_float(s: &str) -> Option<f64> {
    if s.is_empty() {
        return None;
    }
    let norm = normalize_py_number(s);
    let norm = norm.trim_matches(|c: char| c == ' ');
    if norm.is_empty() {
        return None;
    }
    let bytes = norm.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'_' {
            let prev = i > 0 && bytes[i - 1].is_ascii_digit();
            let next = i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit();
            if !(prev && next) {
                return None;
            }
        }
    }
    let cleaned: String = norm.chars().filter(|c| *c != '_').collect();
    let lower = cleaned.to_ascii_lowercase();
    match lower.as_str() {
        "inf" | "+inf" | "infinity" | "+infinity" => return Some(f64::INFINITY),
        "-inf" | "-infinity" => return Some(f64::NEG_INFINITY),
        "nan" | "+nan" | "-nan" => return Some(f64::NAN),
        _ => {}
    }
    // Chuan hoa dang ".5" / "5." / ".5e3" -> "0.5" / "5.0" / "0.5e3".
    let sign_len = if cleaned.starts_with('+') || cleaned.starts_with('-') {
        1
    } else {
        0
    };
    let rest = &cleaned[sign_len..];
    let exp_pos = rest.find(|c| c == 'e' || c == 'E');
    let (mant, exp) = match exp_pos {
        Some(p) => (&rest[..p], &rest[p..]),
        None => (rest, ""),
    };
    if mant.is_empty() || mant == "." {
        return None;
    }
    let mut mant_n = mant.to_string();
    if mant_n.starts_with('.') {
        mant_n.insert(0, '0');
    }
    if mant_n.ends_with('.') {
        mant_n.push('0');
    }
    let rebuilt = format!("{}{}{}", &cleaned[..sign_len], mant_n, exp);
    rebuilt.parse::<f64>().ok()
}

/// So kieu int/float/bool cua Python (marker tinh la float); kieu khac TypeError.
fn py_numeric_f64(v: &Value) -> Result<f64, String> {
    if let Some(f) = as_marker(v) {
        return Ok(f);
    }
    match v {
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n.as_f64().ok_or_else(|| "TypeError".to_string()),
        _ => Err("TypeError".to_string()),
    }
}

/// So nguyen chat (int/bool, khong nhan float) cho chi so/bit.
fn py_strict_int(v: &Value) -> Result<i64, String> {
    match v {
        Value::Bool(b) => Ok(if *b { 1 } else { 0 }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(i)
            } else if let Some(u) = n.as_u64() {
                if u > i64::MAX as u64 {
                    Ok(i64::MAX)
                } else {
                    Ok(u as i64)
                }
            } else {
                Err("TypeError".to_string())
            }
        }
        _ => Err("TypeError".to_string()),
    }
}

/// Gia tri gan vao bytearray[i] = v: int 0..255 (ValueError), float/khac TypeError.
fn py_byte_value(v: &Value) -> Result<u8, String> {
    let i = match v {
        Value::Bool(b) => {
            if *b {
                1
            } else {
                0
            }
        }
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i
            } else if let Some(u) = n.as_u64() {
                if u > 255 {
                    return Err("ValueError".to_string());
                }
                u as i64
            } else {
                return Err("TypeError".to_string());
            }
        }
        _ => return Err("TypeError".to_string()),
    };
    if !(0..=255).contains(&i) {
        return Err("ValueError".to_string());
    }
    Ok(i as u8)
}

/// struct.pack(">H", v): int 0..65535; loi nao cung struct.error ("error").
fn struct_u16(v: &Value) -> Result<u16, String> {
    match v {
        Value::Bool(b) => Ok(if *b { 1 } else { 0 }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                if (0..=65535).contains(&i) {
                    Ok(i as u16)
                } else {
                    Err("error".to_string())
                }
            } else if let Some(u) = n.as_u64() {
                if u <= 65535 {
                    Ok(u as u16)
                } else {
                    Err("error".to_string())
                }
            } else {
                Err("error".to_string())
            }
        }
        _ => Err("error".to_string()),
    }
}

/// slice(start, stop).indices(len) voi step = 1.
fn py_slice_indices(len: usize, start: i64, end: i64) -> (usize, usize) {
    let l = len as i64;
    let mut s = if start < 0 {
        (l + start).max(0)
    } else {
        start.min(l)
    };
    let mut e = if end < 0 {
        (l + end).max(0)
    } else {
        end.min(l)
    };
    if e < s {
        e = s;
    }
    if s < 0 {
        s = 0;
    }
    (s as usize, e as usize)
}

/// bytearray[start:end] = data cua Python.
fn py_slice_assign(buf: &mut Vec<u8>, start: i64, end: i64, data: &[u8]) {
    let (s, e) = py_slice_indices(buf.len(), start, end);
    buf.splice(s..e, data.iter().copied());
}

/// bytearray[start:end] cua Python.
fn py_slice_read(buf: &[u8], start: i64, end: i64) -> Vec<u8> {
    let (s, e) = py_slice_indices(buf.len(), start, end);
    buf[s..e].to_vec()
}

// ---------------------------------------------------------------- D5 NEXT --

pub mod d5next {
    use super::*;
    use crate::py;
    use serde_json::{Map, Value};

    pub const VID: u16 = 0x0C70;
    pub const PID: u16 = 0xF00E;
    pub const INTERFACE: u32 = 1;
    pub const USAGE_PAGE: u16 = 0xFF00;
    pub const REPORT_LEN: usize = 162;
    pub const NO_DATA: u16 = 0x7FFF;

    pub const FIRMWARE_OFF: usize = 0x0D;
    pub const POWER_CYCLES_OFF: usize = 0x18;
    pub const V12_OFF: usize = 0x37;
    pub const V5_OFF: usize = 0x39;
    pub const COOLANT_OFF: usize = 0x57;
    pub const FLOW_OFF: usize = 0x59;
    pub const PUMP_BASE: usize = 0x6C;
    pub const FAN_BASE: usize = 0x5F;

    const CHANNEL_FIELDS: [&str; 5] = ["pct", "rpm", "watt", "ma", "volt"];
    const VALUE_FIELDS: [&str; 8] = [
        "coolant", "flow_lh", "v12", "v5", "firmware", "power_cycles", "pump", "fan",
    ];

    fn u16_at(buf: &[u8], off: usize) -> Option<u16> {
        let end = off.checked_add(2)?;
        if end > buf.len() {
            return None;
        }
        Some(u16::from_be_bytes([buf[off], buf[off + 1]]))
    }

    fn u32_at(buf: &[u8], off: usize) -> Option<u32> {
        let end = off.checked_add(4)?;
        if end > buf.len() {
            return None;
        }
        Some(u32::from_be_bytes([
            buf[off],
            buf[off + 1],
            buf[off + 2],
            buf[off + 3],
        ]))
    }

    fn scale_at(buf: &[u8], off: usize, div: f64, zero_none: bool) -> Option<f64> {
        let raw = u16_at(buf, off)?;
        if raw == NO_DATA {
            return None;
        }
        if zero_none && raw == 0 {
            return None;
        }
        let value = raw as f64 / div;
        if !value.is_finite() {
            return None;
        }
        Some(py::round_nd(value, 2))
    }

    fn empty_channel() -> Value {
        let mut m = Map::new();
        for name in CHANNEL_FIELDS {
            m.insert(name.to_string(), Value::Null);
        }
        Value::Object(m)
    }

    fn set_key(out: &mut Value, key: &str, value: Value) {
        if let Value::Object(m) = out {
            m.insert(key.to_string(), value);
        }
    }

    /// Dict rong dung thu tu key nhu Python.
    pub fn empty_values() -> Value {
        let mut m = Map::new();
        for name in ["coolant", "flow_lh", "v12", "v5", "firmware", "power_cycles"] {
            m.insert(name.to_string(), Value::Null);
        }
        m.insert("pump".to_string(), empty_channel());
        m.insert("fan".to_string(), empty_channel());
        Value::Object(m)
    }

    pub fn empty_snapshot(connected: bool, ts: f64) -> Value {
        let mut m = Map::new();
        m.insert("connected".to_string(), Value::Bool(connected));
        for name in ["coolant", "flow_lh", "v12", "v5", "firmware", "power_cycles"] {
            m.insert(name.to_string(), Value::Null);
        }
        m.insert("pump".to_string(), empty_channel());
        m.insert("fan".to_string(), empty_channel());
        m.insert("ts".to_string(), fnum(ts));
        Value::Object(m)
    }

    /// Chi nhan report bat dau bang ID 1 va du 162 byte.
    pub fn valid_report(buf: &[u8]) -> bool {
        if buf.is_empty() {
            return false;
        }
        buf.len() >= REPORT_LEN && buf[0] == 1
    }

    fn decode_channel(buf: &[u8], base: usize) -> Value {
        let mut m = Map::new();
        m.insert(
            "pct".to_string(),
            opt_fnum(scale_at(buf, base, 100.0, false)),
        );
        m.insert(
            "rpm".to_string(),
            opt_unum(u16_at(buf, base + 8).filter(|r| *r != NO_DATA).map(|r| r as u64)),
        );
        m.insert(
            "watt".to_string(),
            opt_fnum(scale_at(buf, base + 6, 100.0, false)),
        );
        m.insert(
            "ma".to_string(),
            opt_unum(u16_at(buf, base + 4).filter(|r| *r != NO_DATA).map(|r| r as u64)),
        );
        m.insert(
            "volt".to_string(),
            opt_fnum(scale_at(buf, base + 2, 100.0, false)),
        );
        Value::Object(m)
    }

    /// Giai ma report 162 byte thanh cac truong do (khong gom connected/ts).
    pub fn decode_report(buf: &[u8]) -> Value {
        let mut out = empty_values();
        if !valid_report(buf) {
            return out;
        }
        set_key(
            &mut out,
            "firmware",
            opt_unum(u16_at(buf, FIRMWARE_OFF).filter(|r| *r != NO_DATA).map(|r| r as u64)),
        );
        set_key(
            &mut out,
            "power_cycles",
            opt_unum(u32_at(buf, POWER_CYCLES_OFF).map(|r| r as u64)),
        );
        set_key(
            &mut out,
            "v12",
            opt_fnum(scale_at(buf, V12_OFF, 100.0, false)),
        );
        set_key(
            &mut out,
            "v5",
            opt_fnum(scale_at(buf, V5_OFF, 100.0, false)),
        );
        set_key(
            &mut out,
            "coolant",
            opt_fnum(scale_at(buf, COOLANT_OFF, 100.0, false)),
        );
        set_key(
            &mut out,
            "flow_lh",
            opt_fnum(scale_at(buf, FLOW_OFF, 10.0, true)),
        );
        set_key(&mut out, "pump", decode_channel(buf, PUMP_BASE));
        set_key(&mut out, "fan", decode_channel(buf, FAN_BASE));
        // Giu thu tu key goc cua empty_values: doi lai theo VALUE_FIELDS.
        let mut m = Map::new();
        if let Value::Object(old) = out {
            for name in VALUE_FIELDS {
                if let Some(v) = old.get(name) {
                    m.insert(name.to_string(), v.clone());
                }
            }
        }
        Value::Object(m)
    }
}

// ---------------------------------------------------------------- LEAKSHIELD --

pub mod leakshield {
    use super::*;
    use crate::py;
    use serde_json::{Map, Value};

    pub const VID: u16 = 0x0C70;
    pub const PID: u16 = 0xF014;
    pub const INTERFACE: u32 = 1;
    pub const USAGE_PAGE: u16 = 0xFF00;
    pub const REPORT_LEN: usize = 512;
    pub const NO_DATA: u16 = 0x7FFF;

    pub const TEMP1_OFF: usize = 265;
    pub const PRESSURE_OFF: usize = 285;
    pub const TEMP2_OFF: usize = 287;
    pub const P_MIN_OFF: usize = 291;
    pub const P_TARGET_OFF: usize = 293;
    pub const P_MAX_OFF: usize = 295;
    pub const PUMP_OFF: usize = 101;
    pub const FLOW_OFF: usize = 111;
    pub const RESERVOIR_OFF: usize = 313;
    pub const FILLED_OFF: usize = 311;

    const VALUE_FIELDS: [&str; 10] = [
        "pressure_mbar",
        "pressure_min",
        "pressure_target",
        "pressure_max",
        "temp1",
        "temp2",
        "pump_rpm",
        "flow_lh",
        "reservoir_ml",
        "filled_ml",
    ];

    fn u16_at(buf: &[u8], off: usize) -> Option<u16> {
        let end = off.checked_add(2)?;
        if end > buf.len() {
            return None;
        }
        Some(u16::from_be_bytes([buf[off], buf[off + 1]]))
    }

    fn s16_at(buf: &[u8], off: usize) -> Option<i16> {
        u16_at(buf, off).map(|r| r as i16)
    }

    fn scale_at(
        buf: &[u8],
        off: usize,
        div: f64,
        signed: bool,
        zero_none: bool,
    ) -> Option<f64> {
        let raw_u = u16_at(buf, off)?;
        if raw_u == NO_DATA {
            return None;
        }
        if zero_none && raw_u == 0 {
            return None;
        }
        let raw = if signed {
            s16_at(buf, off)? as f64
        } else {
            raw_u as f64
        };
        let value = raw / div;
        if !value.is_finite() {
            return None;
        }
        Some(py::round_nd(value, 2))
    }

    pub fn empty_values() -> Value {
        let mut m = Map::new();
        for name in VALUE_FIELDS {
            m.insert(name.to_string(), Value::Null);
        }
        Value::Object(m)
    }

    pub fn empty_snapshot(connected: bool, ts: f64) -> Value {
        let mut m = Map::new();
        m.insert("connected".to_string(), Value::Bool(connected));
        for name in VALUE_FIELDS {
            m.insert(name.to_string(), Value::Null);
        }
        m.insert("ts".to_string(), fnum(ts));
        Value::Object(m)
    }

    fn set_key(out: &mut Value, key: &str, value: Value) {
        if let Value::Object(m) = out {
            m.insert(key.to_string(), value);
        }
    }

    /// Giai ma report 512 byte thanh cac truong do (khong gom connected/ts).
    pub fn decode_report(buf: &[u8]) -> Value {
        let mut out = empty_values();
        if buf.is_empty() {
            return out;
        }
        let data: Vec<u8> = if buf.len() == REPORT_LEN - 1 {
            let mut v = Vec::with_capacity(buf.len() + 1);
            v.push(0x01);
            v.extend_from_slice(buf);
            v
        } else {
            buf.to_vec()
        };
        if data.len() < 315 {
            return out;
        }

        set_key(
            &mut out,
            "pressure_mbar",
            opt_fnum(scale_at(&data, PRESSURE_OFF, 10.0, true, false)),
        );
        set_key(
            &mut out,
            "pressure_min",
            opt_fnum(scale_at(&data, P_MIN_OFF, 10.0, false, false)),
        );
        set_key(
            &mut out,
            "pressure_target",
            opt_fnum(scale_at(&data, P_TARGET_OFF, 10.0, false, false)),
        );
        set_key(
            &mut out,
            "pressure_max",
            opt_fnum(scale_at(&data, P_MAX_OFF, 10.0, false, false)),
        );
        set_key(
            &mut out,
            "temp1",
            opt_fnum(scale_at(&data, TEMP1_OFF, 100.0, false, true)),
        );
        set_key(
            &mut out,
            "temp2",
            opt_fnum(scale_at(&data, TEMP2_OFF, 100.0, false, true)),
        );
        set_key(
            &mut out,
            "pump_rpm",
            opt_fnum(scale_at(&data, PUMP_OFF, 1.0, false, true)),
        );
        set_key(
            &mut out,
            "flow_lh",
            opt_fnum(scale_at(&data, FLOW_OFF, 10.0, false, false)),
        );
        set_key(
            &mut out,
            "reservoir_ml",
            opt_fnum(scale_at(&data, RESERVOIR_OFF, 1.0, false, false)),
        );
        set_key(
            &mut out,
            "filled_ml",
            opt_fnum(scale_at(&data, FILLED_OFF, 1.0, false, false)),
        );
        out
    }
}

// ---------------------------------------------------------------- AQUA CTL --

pub mod ctl {
    use super::*;
    use crate::py;
    use serde_json::{Map, Value};
    pub use super::AquaError;

    pub const VID: u16 = 0x0C70;
    pub const D5_PID: u16 = 0xF00E;
    pub const LEAK_PID: u16 = 0xF014;
    pub const INTERFACE: u32 = 1;
    pub const USAGE_PAGE: u16 = 0xFF00;
    pub const CFG_REPORT_ID: u8 = 3;
    pub const RGB_LEN: usize = 67;
    pub const BLOCK_EFFECT: usize = 0;
    pub const BLOCK_SRC_FLAGS: usize = 1;
    pub const BLOCK_FLAGS: usize = 2;
    pub const BLOCK_SOURCE: usize = 3;
    pub const COLOR_BASE: usize = 43;
    pub const COLOR_SLOTS: usize = 6;
    pub const PARAM_COUNT_OFF: usize = 19;
    pub const COLOR_MAX: usize = 6;
    pub const NO_SOURCE: u16 = 0xFFFF;
    pub const WATER_SOURCE: u16 = 0x0000;
    pub const D5_CFG_LEN: usize = 809;
    pub const LEAK_CFG_LEN: usize = 750;

    /// Report luu cau hinh (khong phai feature report co CRC), giong bytes.fromhex(...).
    pub const SAVE_REPORT: [u8; 11] = [
        0x02, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x34, 0xc6,
    ];

    pub fn cfg_len(device: &str) -> Option<usize> {
        match device {
            "d5" => Some(D5_CFG_LEN),
            "leak" => Some(LEAK_CFG_LEN),
            _ => None,
        }
    }

    pub fn dev_name(device: &str) -> Option<&'static str> {
        match device {
            "d5" => Some("D5 NEXT"),
            "leak" => Some("LEAKSHIELD"),
            _ => None,
        }
    }

    pub fn backup_name(device: &str) -> Option<&'static str> {
        match device {
            "d5" => Some("d5next_original.bin"),
            "leak" => Some("leakshield_original.bin"),
            _ => None,
        }
    }

    pub fn limits() -> Value {
        let mut m = Map::new();
        m.insert("pump_min".to_string(), fnum(20.0));
        m.insert("curve_points".to_string(), inum(16));
        m.insert("curve_temp_min".to_string(), fnum(10.0));
        m.insert("curve_temp_max".to_string(), fnum(60.0));
        Value::Object(m)
    }

    // ---------------- bang hieu ung ----------------

    #[derive(Clone, Copy)]
    struct ParamSpec {
        key: &'static str,
        label: &'static str,
        default: i64,
        offset: i64,
        min: i64,
        max: i64,
    }

    #[derive(Clone, Copy)]
    struct FlagSpec {
        key: &'static str,
        label: &'static str,
        bit: i64,
        default: bool,
    }

    #[derive(Clone, Copy)]
    struct CountSpec {
        offset: i64,
        subtract: i64,
    }

    #[derive(Clone, Copy)]
    struct EffectSpec {
        id: &'static str,
        code: u8,
        name: &'static str,
        devices: &'static [&'static str],
        params: &'static [ParamSpec],
        flags: &'static [FlagSpec],
        cmin: i64,
        cmax: i64,
        labels: &'static [&'static str],
        defaults: &'static [&'static str],
        count: Option<CountSpec>,
        extra: &'static [(i64, i64)],
        fixed_source: Option<u16>,
        special: Option<&'static str>,
    }

    const LIMIT_PARAMS: [ParamSpec; 5] = [
        ParamSpec { key: "limit1", label: "Ngưỡng 1", default: 25, offset: 23, min: 10, max: 60 },
        ParamSpec { key: "limit2", label: "Ngưỡng 2", default: 30, offset: 25, min: 10, max: 60 },
        ParamSpec { key: "limit3", label: "Ngưỡng 3", default: 35, offset: 27, min: 10, max: 60 },
        ParamSpec { key: "limit4", label: "Ngưỡng 4", default: 40, offset: 29, min: 10, max: 60 },
        ParamSpec { key: "limit5", label: "Ngưỡng 5", default: 45, offset: 31, min: 10, max: 60 },
    ];

    const P_SPEED_25: ParamSpec = ParamSpec { key: "speed", label: "Tốc độ", default: 25, offset: 19, min: 0, max: 100 };
    const P_SPEED_30: ParamSpec = ParamSpec { key: "speed", label: "Tốc độ", default: 30, offset: 19, min: 0, max: 100 };
    const P_SPEED_35: ParamSpec = ParamSpec { key: "speed", label: "Tốc độ", default: 35, offset: 19, min: 0, max: 100 };
    const P_SPEED_40: ParamSpec = ParamSpec { key: "speed", label: "Tốc độ", default: 40, offset: 19, min: 0, max: 100 };
    const P_SPEED_50: ParamSpec = ParamSpec { key: "speed", label: "Tốc độ", default: 50, offset: 19, min: 0, max: 100 };

    const F_REVERSE_02: FlagSpec = FlagSpec { key: "reverse", label: "Đảo chiều", bit: 0x02, default: false };
    const F_REVERSE_01: FlagSpec = FlagSpec { key: "reverse", label: "Đảo chiều", bit: 0x01, default: false };

    const LABELS_BG5: &[&str] = &["Nền", "Màu 1", "Màu 2", "Màu 3", "Màu 4", "Màu 5"];
    const LABELS_C1_6: &[&str] = &["Màu 1", "Màu 2", "Màu 3", "Màu 4", "Màu 5", "Màu 6"];
    const LABELS_BG2: &[&str] = &["Nền", "Màu 1", "Màu 2"];
    const LABELS_C1_3: &[&str] = &["Màu 1", "Màu 2", "Màu 3"];

    static EFFECTS: &[EffectSpec] = &[
        EffectSpec {
            id: "single", code: 0x01, name: "Một màu",
            devices: &["d5", "leak"], params: &[], flags: &[],
            cmin: 1, cmax: 1, labels: &["Màu"], defaults: &["#ffffff"],
            count: None, extra: &[], fixed_source: None, special: None,
        },
        EffectSpec {
            id: "breathing", code: 0x02, name: "Thở",
            devices: &["d5", "leak"],
            params: &[
                ParamSpec { key: "speed", label: "Tốc độ", default: 60, offset: 19, min: 0, max: 100 },
                ParamSpec { key: "intensity", label: "Cường độ", default: 80, offset: 21, min: 0, max: 100 },
                ParamSpec { key: "delay_max", label: "Trễ tối đa", default: 5, offset: 23, min: 0, max: 100 },
                ParamSpec { key: "delay_min", label: "Trễ tối thiểu", default: 20, offset: 25, min: 0, max: 100 },
            ],
            flags: &[], cmin: 1, cmax: 1, labels: &["Màu"], defaults: &["#ffffff"],
            count: None, extra: &[], fixed_source: None, special: None,
        },
        EffectSpec {
            id: "rainbow", code: 0x03, name: "Cầu vồng xoay",
            devices: &["d5", "leak"],
            params: &[
                P_SPEED_50,
                ParamSpec { key: "range", label: "Phạm vi", default: 100, offset: 21, min: 0, max: 100 },
            ],
            flags: &[F_REVERSE_02],
            cmin: 0, cmax: 0, labels: &[], defaults: &[],
            count: None, extra: &[], fixed_source: None, special: None,
        },
        EffectSpec {
            id: "blinking", code: 0x04, name: "Nháy",
            devices: &["d5", "leak"],
            params: &[P_SPEED_40],
            flags: &[
                FlagSpec { key: "fade_in", label: "Mờ dần vào", bit: 0x02, default: true },
                FlagSpec { key: "fade_out", label: "Mờ dần ra", bit: 0x04, default: true },
            ],
            cmin: 2, cmax: 6, labels: LABELS_BG5, defaults: &["#000000", "#ffffff"],
            count: Some(CountSpec { offset: 21, subtract: 1 }), extra: &[],
            fixed_source: None, special: None,
        },
        EffectSpec {
            id: "colorchange", code: 0x05, name: "Đổi màu",
            devices: &["d5", "leak"],
            params: &[P_SPEED_40],
            flags: &[
                FlagSpec { key: "fade", label: "Chuyển mờ", bit: 0x04, default: false },
                FlagSpec { key: "random", label: "Ngẫu nhiên", bit: 0x08, default: false },
                FlagSpec { key: "slide", label: "Trượt", bit: 0x10, default: false },
            ],
            cmin: 2, cmax: 6, labels: LABELS_C1_6, defaults: &["#ff0000", "#00ff00"],
            count: Some(CountSpec { offset: 21, subtract: 0 }), extra: &[],
            fixed_source: None, special: None,
        },
        EffectSpec {
            id: "sequence", code: 0x07, name: "Trình tự",
            devices: &["d5", "leak"],
            params: &[
                P_SPEED_25,
                ParamSpec { key: "smooth", label: "Mượt", default: 30, offset: 21, min: 0, max: 100 },
                ParamSpec { key: "delay_after", label: "Trễ sau", default: 10, offset: 25, min: 0, max: 100 },
                ParamSpec { key: "delay_before", label: "Trễ trước", default: 5, offset: 27, min: 0, max: 100 },
            ],
            flags: &[], cmin: 2, cmax: 6, labels: LABELS_BG5, defaults: &["#000000", "#ff0000"],
            count: Some(CountSpec { offset: 23, subtract: 1 }), extra: &[],
            fixed_source: None, special: None,
        },
        EffectSpec {
            id: "scanner", code: 0x08, name: "Quét",
            devices: &["d5", "leak"],
            params: &[
                P_SPEED_25,
                ParamSpec { key: "smooth", label: "Mượt", default: 40, offset: 21, min: 0, max: 100 },
                ParamSpec { key: "width", label: "Độ rộng", default: 20, offset: 23, min: 0, max: 100 },
            ],
            flags: &[], cmin: 3, cmax: 3, labels: LABELS_BG2,
            defaults: &["#000000", "#ff0000", "#00ff00"],
            count: None, extra: &[], fixed_source: None, special: None,
        },
        EffectSpec {
            id: "laser", code: 0x09, name: "Laser",
            devices: &["d5", "leak"],
            params: &[
                P_SPEED_25,
                ParamSpec { key: "smooth", label: "Mượt", default: 40, offset: 21, min: 0, max: 100 },
                ParamSpec { key: "width", label: "Độ rộng", default: 20, offset: 23, min: 0, max: 100 },
            ],
            flags: &[], cmin: 3, cmax: 3, labels: LABELS_BG2,
            defaults: &["#000000", "#ff0000", "#00ff00"],
            count: None, extra: &[], fixed_source: None, special: None,
        },
        EffectSpec {
            id: "wave", code: 0x0A, name: "Sóng",
            devices: &["d5", "leak"],
            params: &[
                P_SPEED_25,
                ParamSpec { key: "smooth", label: "Mượt", default: 40, offset: 21, min: 0, max: 100 },
                ParamSpec { key: "width", label: "Độ rộng", default: 20, offset: 23, min: 0, max: 100 },
            ],
            flags: &[], cmin: 2, cmax: 6, labels: LABELS_BG5,
            defaults: &["#000000", "#ffffff"],
            count: Some(CountSpec { offset: 25, subtract: 1 }), extra: &[],
            fixed_source: None, special: None,
        },
        EffectSpec {
            id: "colorsequence", code: 0x0B, name: "Trình tự màu",
            devices: &["d5", "leak"],
            params: &[
                P_SPEED_30,
                ParamSpec { key: "smooth", label: "Mượt", default: 40, offset: 21, min: 0, max: 100 },
                ParamSpec { key: "change_speed", label: "Tốc độ chuyển", default: 80, offset: 27, min: 0, max: 100 },
            ],
            flags: &[], cmin: 2, cmax: 6, labels: LABELS_C1_6,
            defaults: &["#ff0000", "#00ff00"],
            count: Some(CountSpec { offset: 25, subtract: 0 }), extra: &[(23, 1)],
            fixed_source: None, special: None,
        },
        EffectSpec {
            id: "colorshift", code: 0x0C, name: "Dịch màu",
            devices: &["d5", "leak"],
            params: &[
                P_SPEED_30,
                ParamSpec { key: "range", label: "Phạm vi", default: 50, offset: 21, min: 0, max: 100 },
                ParamSpec { key: "area", label: "Diện tích", default: 25, offset: 23, min: 0, max: 100 },
            ],
            flags: &[F_REVERSE_02],
            cmin: 1, cmax: 1, labels: &["Màu"], defaults: &["#ffffff"],
            count: None, extra: &[], fixed_source: None, special: None,
        },
        EffectSpec {
            id: "flame", code: 0x0E, name: "Ngọn lửa",
            devices: &["d5", "leak"],
            params: &[ParamSpec { key: "intensity", label: "Cường độ", default: 50, offset: 19, min: 0, max: 100 }],
            flags: &[], cmin: 3, cmax: 3, labels: LABELS_C1_3,
            defaults: &["#ff0000", "#ff8000", "#ffff00"],
            count: None, extra: &[], fixed_source: None, special: None,
        },
        EffectSpec {
            id: "swiping", code: 0x13, name: "Vuốt",
            devices: &["d5", "leak"],
            params: &[
                P_SPEED_35,
                ParamSpec { key: "smooth", label: "Mượt", default: 10, offset: 21, min: 0, max: 100 },
                ParamSpec { key: "size", label: "Kích thước", default: 5, offset: 23, min: 0, max: 100 },
                ParamSpec { key: "change_speed", label: "Tốc độ chuyển", default: 90, offset: 25, min: 0, max: 100 },
                ParamSpec { key: "range", label: "Phạm vi", default: 25, offset: 27, min: 0, max: 100 },
            ],
            flags: &[F_REVERSE_01],
            cmin: 2, cmax: 2, labels: &["Điểm", "Dải"],
            defaults: &["#ffffff", "#000000"],
            count: None, extra: &[], fixed_source: None, special: None,
        },
        EffectSpec {
            id: "colorswitch", code: 0x12, name: "Đổi màu theo nhiệt nước",
            devices: &["d5"],
            params: &LIMIT_PARAMS,
            flags: &[
                FlagSpec { key: "fade", label: "Mờ dần", bit: 0x01, default: false },
                FlagSpec { key: "blink", label: "Nháy", bit: 0x40, default: false },
            ],
            cmin: 2, cmax: 6, labels: LABELS_C1_6, defaults: &["#00ff00", "#ff0000"],
            count: Some(CountSpec { offset: 19, subtract: 1 }), extra: &[(21, 0), (33, 100)],
            fixed_source: Some(WATER_SOURCE), special: Some("colorswitch"),
        },
    ];

    fn find_effect(eid: &str) -> Option<&'static EffectSpec> {
        EFFECTS.iter().find(|e| e.id == eid)
    }

    fn find_effect_code(code: u8) -> Option<&'static EffectSpec> {
        EFFECTS.iter().find(|e| e.code == code)
    }

    /// Ban JSON cua _EFFECTS[eid] (dung cho _encode_rgb_validated).
    fn spec_value(spec: &EffectSpec) -> Value {
        let mut m = Map::new();
        m.insert("code".to_string(), inum(spec.code as i64));
        m.insert("name".to_string(), Value::String(spec.name.to_string()));
        m.insert(
            "devices".to_string(),
            Value::Array(spec.devices.iter().map(|d| Value::String((*d).to_string())).collect()),
        );
        let mut params = Vec::new();
        for p in spec.params {
            let mut pm = Map::new();
            pm.insert("key".to_string(), Value::String(p.key.to_string()));
            pm.insert("label".to_string(), Value::String(p.label.to_string()));
            pm.insert("default".to_string(), inum(p.default));
            pm.insert("offset".to_string(), inum(p.offset));
            pm.insert("min".to_string(), inum(p.min));
            pm.insert("max".to_string(), inum(p.max));
            params.push(Value::Object(pm));
        }
        m.insert("params".to_string(), Value::Array(params));
        let mut flags = Vec::new();
        for f in spec.flags {
            let mut fm = Map::new();
            fm.insert("key".to_string(), Value::String(f.key.to_string()));
            fm.insert("label".to_string(), Value::String(f.label.to_string()));
            fm.insert("bit".to_string(), inum(f.bit));
            fm.insert("default".to_string(), Value::Bool(f.default));
            flags.push(Value::Object(fm));
        }
        m.insert("flags".to_string(), Value::Array(flags));
        m.insert("cmin".to_string(), inum(spec.cmin));
        m.insert("cmax".to_string(), inum(spec.cmax));
        m.insert(
            "labels".to_string(),
            Value::Array(spec.labels.iter().map(|s| Value::String((*s).to_string())).collect()),
        );
        m.insert(
            "defaults".to_string(),
            Value::Array(spec.defaults.iter().map(|s| Value::String((*s).to_string())).collect()),
        );
        m.insert(
            "count".to_string(),
            match spec.count {
                Some(c) => {
                    let mut cm = Map::new();
                    cm.insert("offset".to_string(), inum(c.offset));
                    cm.insert("subtract".to_string(), inum(c.subtract));
                    Value::Object(cm)
                }
                None => Value::Null,
            },
        );
        let mut extra = Map::new();
        for (off, val) in spec.extra {
            extra.insert(off.to_string(), inum(*val));
        }
        m.insert("extra".to_string(), Value::Object(extra));
        m.insert(
            "fixed_source".to_string(),
            match spec.fixed_source {
                Some(v) => inum(v as i64),
                None => Value::Null,
            },
        );
        m.insert(
            "special".to_string(),
            match spec.special {
                Some(s) => Value::String(s.to_string()),
                None => Value::Null,
            },
        );
        Value::Object(m)
    }

    // ---------------- CRC-16/USB ----------------

    pub fn crc16_usb(data: &[u8]) -> u16 {
        let mut crc: u16 = 0xFFFF;
        for &b in data {
            crc ^= b as u16;
            for _ in 0..8 {
                if crc & 1 != 0 {
                    crc = (crc >> 1) ^ 0xA001;
                } else {
                    crc >>= 1;
                }
            }
        }
        crc ^ 0xFFFF
    }

    pub fn report_crc_ok(report: &[u8]) -> bool {
        if report.is_empty() || report.len() < 3 {
            return false;
        }
        let n = report.len();
        let want = u16::from_be_bytes([report[n - 2], report[n - 1]]);
        crc16_usb(&report[1..n - 2]) == want
    }

    pub fn set_report_crc(buf: &mut Vec<u8>) {
        if buf.len() < 3 {
            return;
        }
        let n = buf.len();
        let crc = crc16_usb(&buf[1..n - 2]);
        let bytes = crc.to_be_bytes();
        buf[n - 2] = bytes[0];
        buf[n - 1] = bytes[1];
    }

    // ---------------- so lieu ----------------

    /// Doi Value thanh so thuc nhu _to_float cua Python.
    pub fn _to_float(v: &Value) -> Option<f64> {
        if let Some(f) = as_marker(v) {
            return if f.is_finite() { Some(f) } else { None };
        }
        match v {
            Value::Bool(_) => None,
            Value::Number(n) => {
                let f = n.as_f64()?;
                if f.is_finite() {
                    Some(f)
                } else {
                    None
                }
            }
            Value::String(s) => {
                let st = py_strip(s);
                if st.is_empty() {
                    return None;
                }
                let f = parse_py_float(st)?;
                if f.is_finite() {
                    Some(f)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    pub fn _num(v: &Value, label: &str) -> Result<f64, AquaError> {
        match _to_float(v) {
            Some(f) => Ok(f),
            None => Err(AquaError::new(format!("{} không phải số hợp lệ", label))),
        }
    }

    pub fn _raw_u16(buf: &[u8], off: i64) -> Option<u16> {
        if off < 0 {
            return None;
        }
        let o = off as usize;
        let end = o.checked_add(2)?;
        if end > buf.len() {
            return None;
        }
        Some(u16::from_be_bytes([buf[o], buf[o + 1]]))
    }

    pub fn _put_u16(buf: &mut Vec<u8>, off: i64, val: i64) -> Result<(), String> {
        let len = buf.len() as i64;
        let idx = if off < 0 {
            if off < -len {
                return Err("error".to_string());
            }
            len + off
        } else {
            off
        };
        if idx < 0 || idx.saturating_add(2) > len {
            return Err("error".to_string());
        }
        let bytes = ((val & 0xFFFF) as u16).to_be_bytes();
        let i = idx as usize;
        buf[i] = bytes[0];
        buf[i + 1] = bytes[1];
        Ok(())
    }

    pub fn _scaled(buf: &[u8], off: i64, div: f64) -> Result<Option<f64>, String> {
        let raw = match _raw_u16(buf, off) {
            Some(r) if r != 0x7FFF => r,
            _ => return Ok(None),
        };
        if div == 0.0 {
            return Err("ZeroDivisionError".to_string());
        }
        let value = raw as f64 / div;
        Ok(Some(py::round_nd(value, 2)))
    }

    fn scaled_opt(buf: &[u8], off: i64, div: f64) -> Option<f64> {
        let raw = match _raw_u16(buf, off) {
            Some(r) if r != 0x7FFF => r,
            _ => return None,
        };
        if div == 0.0 {
            return None;
        }
        Some(py::round_nd(raw as f64 / div, 2))
    }

    // ---------------- mo ta hieu ung cho UI ----------------

    pub fn effects() -> Value {
        let mut out = Vec::new();
        for spec in EFFECTS {
            let mut colors = Map::new();
            colors.insert("min".to_string(), inum(spec.cmin));
            colors.insert("max".to_string(), inum(spec.cmax));
            colors.insert(
                "labels".to_string(),
                Value::Array(spec.labels.iter().map(|s| Value::String((*s).to_string())).collect()),
            );
            if !spec.defaults.is_empty() {
                colors.insert(
                    "default".to_string(),
                    Value::Array(spec.defaults.iter().map(|s| Value::String((*s).to_string())).collect()),
                );
            }
            let mut params = Vec::new();
            for p in spec.params {
                let mut pm = Map::new();
                pm.insert("key".to_string(), Value::String(p.key.to_string()));
                pm.insert("label".to_string(), Value::String(p.label.to_string()));
                pm.insert("min".to_string(), inum(p.min));
                pm.insert("max".to_string(), inum(p.max));
                pm.insert("default".to_string(), inum(p.default));
                params.push(Value::Object(pm));
            }
            let mut flags = Vec::new();
            for f in spec.flags {
                let mut fm = Map::new();
                fm.insert("key".to_string(), Value::String(f.key.to_string()));
                fm.insert("label".to_string(), Value::String(f.label.to_string()));
                fm.insert("default".to_string(), Value::Bool(f.default));
                flags.push(Value::Object(fm));
            }
            let mut item = Map::new();
            item.insert("id".to_string(), Value::String(spec.id.to_string()));
            item.insert("name".to_string(), Value::String(spec.name.to_string()));
            item.insert(
                "devices".to_string(),
                Value::Array(spec.devices.iter().map(|d| Value::String((*d).to_string())).collect()),
            );
            item.insert("colors".to_string(), Value::Object(colors));
            item.insert("params".to_string(), Value::Array(params));
            item.insert("flags".to_string(), Value::Array(flags));
            out.push(Value::Object(item));
        }
        Value::Array(out)
    }

    // ---------------- mau sac ----------------

    fn is_ascii_hex(c: u8) -> bool {
        c.is_ascii_hexdigit()
    }

    fn hex_val(c: u8) -> u8 {
        match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            b'A'..=b'F' => c - b'A' + 10,
            _ => 0,
        }
    }

    pub fn _parse_color(v: &Value, idx: usize) -> Result<(u8, u8, u8), AquaError> {
        let idx_display = (idx as i64).wrapping_add(1);
        let bad = || {
            AquaError::new(format!(
                "Màu thứ {} không hợp lệ (cần #rrggbb)",
                idx_display
            ))
        };
        let s = match v.as_str() {
            Some(s) => py_strip(s),
            None => return Err(bad()),
        };
        let b = s.as_bytes();
        if b.len() != 7 || b[0] != b'#' || !b[1..].iter().all(|c| is_ascii_hex(*c)) {
            return Err(bad());
        }
        let r = hex_val(b[1]) * 16 + hex_val(b[2]);
        let g = hex_val(b[3]) * 16 + hex_val(b[4]);
        let bl = hex_val(b[5]) * 16 + hex_val(b[6]);
        Ok((r, g, bl))
    }

    /// colorsys.rgb_to_hsv cua Python (bit-identical theo thu tu phep tinh).
    fn colorsys_rgb_to_hsv(r: f64, g: f64, b: f64) -> Result<(f64, f64, f64), String> {
        let maxc = py_max3(r, g, b);
        let minc = py_min3(r, g, b);
        let rangec = maxc - minc;
        let v = maxc;
        if minc == maxc {
            return Ok((0.0, 0.0, v));
        }
        let s = py_div(rangec, maxc)?;
        let rc = py_div(maxc - r, rangec)?;
        let gc = py_div(maxc - g, rangec)?;
        let bc = py_div(maxc - b, rangec)?;
        let h = if r == maxc {
            bc - gc
        } else if g == maxc {
            2.0 + rc - bc
        } else {
            4.0 + gc - rc
        };
        let h = py::fmod(py_div(h, 6.0)?, 1.0);
        Ok((h, s, v))
    }

    /// colorsys.hsv_to_rgb cua Python.
    fn colorsys_hsv_to_rgb(h: f64, s: f64, v: f64) -> Result<(f64, f64, f64), String> {
        if s == 0.0 {
            return Ok((v, v, v));
        }
        let h6 = h * 6.0;
        let i_int = py_round_to_i64(h6.trunc())?;
        let f = h6 - i_int as f64;
        let p = v * (1.0 - s);
        let q = v * (1.0 - s * f);
        let t = v * (1.0 - s * (1.0 - f));
        let i = i_int.rem_euclid(6);
        match i {
            0 => Ok((v, t, p)),
            1 => Ok((q, v, p)),
            2 => Ok((p, v, t)),
            3 => Ok((p, q, v)),
            4 => Ok((t, p, v)),
            5 => Ok((v, p, q)),
            _ => Err("TypeError".to_string()),
        }
    }

    pub fn rgb_to_hsv_units(
        r: &Value,
        g: &Value,
        b: &Value,
    ) -> Result<(i64, i64, i64), String> {
        let rf = py_numeric_f64(r)? / 255.0;
        let gf = py_numeric_f64(g)? / 255.0;
        let bf = py_numeric_f64(b)? / 255.0;
        let (h, s, v) = colorsys_rgb_to_hsv(rf, gf, bf)?;
        let hx = h * 1536.0;
        if hx.is_nan() {
            return Err("ValueError".to_string());
        }
        if hx.is_infinite() {
            return Err("OverflowError".to_string());
        }
        let hr = py::round(hx);
        let hue = py::fmod(hr, 1536.0) as i64;
        let sat = py_round_to_i64(s * 255.0)?;
        let val = py_round_to_i64(v * 255.0)?;
        Ok((hue, sat, val))
    }

    fn clamp_unit(v: f64) -> f64 {
        // max(0, min(255, v)) / 255.0 cua Python
        let m = if v < 255.0 { v } else { 255.0 };
        let c = if m > 0.0 { m } else { 0.0 };
        c / 255.0
    }

    fn hsv_units_to_hex_i64(hue: i64, sat: f64, val: f64) -> String {
        let h = (hue % 1536) as f64 / 1536.0;
        let (r, g, b) = match colorsys_hsv_to_rgb(h, clamp_unit(sat), clamp_unit(val)) {
            Ok(v) => v,
            Err(_) => (0.0, 0.0, 0.0),
        };
        let ri = py::round(r * 255.0) as i64;
        let gi = py::round(g * 255.0) as i64;
        let bi = py::round(b * 255.0) as i64;
        format!("#{:02x}{:02x}{:02x}", ri, gi, bi)
    }

    pub fn hsv_units_to_hex(
        hue: &Value,
        sat: &Value,
        val: &Value,
    ) -> Result<String, String> {
        let h_mod = py_int_mod(hue, 1536)?;
        let sf = py_numeric_f64(sat)?;
        let vf = py_numeric_f64(val)?;
        Ok(hsv_units_to_hex_i64(h_mod, sf, vf))
    }

    // ---------------- kiem tra mau ----------------

    fn device_name_or_empty(device: &str) -> &'static str {
        match device {
            "d5" => "D5 NEXT",
            "leak" => "LEAKSHIELD",
            _ => "",
        }
    }

    pub fn _validate_rgb(device: &Value, rgb: &Value) -> Result<Value, AquaError> {
        let dev = match device.as_str() {
            Some(d) if d == "d5" || d == "leak" => d,
            _ => return Err(AquaError::new("Thiết bị không hợp lệ")),
        };
        if !is_dict(rgb) {
            return Err(AquaError::new("Dữ liệu màu không hợp lệ"));
        }
        let robj = match dict(rgb) {
            Some(m) => m,
            None => return Err(AquaError::new("Dữ liệu màu không hợp lệ")),
        };
        let eid = match robj.get("effect").and_then(|v| v.as_str()) {
            Some(e) if find_effect(e).is_some() => e.to_string(),
            _ => return Err(AquaError::new("Hiệu ứng đèn không hợp lệ")),
        };
        let spec = match find_effect(&eid) {
            Some(s) => s,
            None => return Err(AquaError::new("Hiệu ứng đèn không hợp lệ")),
        };
        if !spec.devices.contains(&dev) {
            return Err(AquaError::new(format!(
                "Hiệu ứng '{}' không hỗ trợ trên {}",
                spec.name,
                device_name_or_empty(dev)
            )));
        }

        let raw_colors = match robj.get("colors") {
            None | Some(Value::Null) => &[][..],
            Some(Value::Array(a)) => &a[..],
            Some(_) => return Err(AquaError::new("Danh sách màu không hợp lệ")),
        };
        let mut colors: Vec<(u8, u8, u8)> = Vec::new();
        for (i, c) in raw_colors.iter().enumerate() {
            colors.push(_parse_color(c, i)?);
        }
        let n = colors.len() as i64;
        if n < spec.cmin || n > spec.cmax {
            if spec.cmin == spec.cmax {
                return Err(AquaError::new(format!(
                    "Hiệu ứng '{}' cần đúng {} màu",
                    spec.name, spec.cmin
                )));
            }
            return Err(AquaError::new(format!(
                "Hiệu ứng '{}' cần {}–{} màu (đang có {})",
                spec.name, spec.cmin, spec.cmax, n
            )));
        }

        let empty_map: Map<String, Value> = Map::new();
        let params_in = match robj.get("params") {
            None | Some(Value::Null) => &empty_map,
            Some(v) if is_dict(v) => match dict(v) {
                Some(m) => m,
                None => return Err(AquaError::new("Tham số hiệu ứng không hợp lệ")),
            },
            Some(_) => return Err(AquaError::new("Tham số hiệu ứng không hợp lệ")),
        };

        let mut params = Map::new();
        if spec.special == Some("colorswitch") {
            let need = (n - 1).max(0);
            let mut need_vals: Vec<i64> = Vec::new();
            for i in 0..need {
                let key = format!("limit{}", i + 1);
                let p = match spec.params.iter().find(|p| p.key == key) {
                    Some(p) => p,
                    None => return Err(AquaError::new("KeyError")),
                };
                let pv = match params_in.get(&key) {
                    Some(v) => v,
                    None => {
                        return Err(AquaError::new(format!(
                            "Thiếu ngưỡng nhiệt {} cho số màu đã chọn",
                            p.label.to_lowercase()
                        )));
                    }
                };
                let val = _num(pv, p.label)?;
                if val < p.min as f64 || val > p.max as f64 {
                    return Err(AquaError::new(format!(
                        "{} phải trong khoảng {}–{} °C",
                        p.label, p.min, p.max
                    )));
                }
                let iv = py::round(val) as i64;
                params.insert(key, inum(iv));
                need_vals.push(iv);
            }
            for k in params_in.keys() {
                if !spec.params.iter().any(|p| p.key == k.as_str()) {
                    return Err(AquaError::new(format!("Tham số không hợp lệ: {}", k)));
                }
            }
            for i in 1..need_vals.len() {
                if need_vals[i] <= need_vals[i - 1] {
                    return Err(AquaError::new("Các ngưỡng nhiệt phải tăng dần"));
                }
            }
        } else {
            for k in params_in.keys() {
                if !spec.params.iter().any(|p| p.key == k.as_str()) {
                    return Err(AquaError::new(format!("Tham số không hợp lệ: {}", k)));
                }
            }
            for p in spec.params {
                let val = match params_in.get(p.key) {
                    Some(v) => _num(v, p.label)?,
                    None => p.default as f64,
                };
                if val < p.min as f64 || val > p.max as f64 {
                    return Err(AquaError::new(format!(
                        "{} phải trong khoảng {}–{}",
                        p.label, p.min, p.max
                    )));
                }
                params.insert(p.key.to_string(), inum(py::round(val) as i64));
            }
        }

        let empty_flags: Map<String, Value> = Map::new();
        let flags_in = match robj.get("flags") {
            None | Some(Value::Null) => &empty_flags,
            Some(v) if is_dict(v) => match dict(v) {
                Some(m) => m,
                None => return Err(AquaError::new("Cờ hiệu ứng không hợp lệ")),
            },
            Some(_) => return Err(AquaError::new("Cờ hiệu ứng không hợp lệ")),
        };
        for k in flags_in.keys() {
            if !spec.flags.iter().any(|f| f.key == k.as_str()) {
                return Err(AquaError::new(format!("Cờ hiệu ứng không hợp lệ: {}", k)));
            }
        }
        let mut flags = Map::new();
        for f in spec.flags {
            match flags_in.get(f.key) {
                Some(Value::Bool(b)) => {
                    flags.insert(f.key.to_string(), Value::Bool(*b));
                }
                Some(_) => {
                    return Err(AquaError::new(format!("Cờ {} không hợp lệ", f.label)));
                }
                None => {
                    flags.insert(f.key.to_string(), Value::Bool(f.default));
                }
            }
        }

        let mut out = Map::new();
        out.insert("effect".to_string(), Value::String(eid));
        out.insert(
            "colors".to_string(),
            Value::Array(
                colors
                    .iter()
                    .map(|(r, g, b)| {
                        Value::Array(vec![
                            inum(*r as i64),
                            inum(*g as i64),
                            inum(*b as i64),
                        ])
                    })
                    .collect(),
            ),
        );
        out.insert("params".to_string(), Value::Object(params));
        out.insert("flags".to_string(), Value::Object(flags));
        Ok(Value::Object(out))
    }

    fn need<'a>(m: &'a Map<String, Value>, key: &str) -> Result<&'a Value, String> {
        m.get(key).ok_or_else(|| "KeyError".to_string())
    }

    /// Ghi khoi RGB 67 byte tu spec/v da validate.
    pub fn _encode_rgb_validated(
        block: &mut Vec<u8>,
        spec: &Value,
        v: &Value,
    ) -> Result<(), String> {
        let spec_obj = dict(spec).ok_or_else(|| "TypeError".to_string())?;
        let v_obj = dict(v).ok_or_else(|| "TypeError".to_string())?;

        // block[BLOCK_EFFECT] = spec["code"]: kiem gia tri truoc, roi chi so.
        let code = py_byte_value(need(spec_obj, "code")?)?;
        if block.len() <= BLOCK_EFFECT {
            return Err("IndexError".to_string());
        }
        block[BLOCK_EFFECT] = code;
        if block.len() <= BLOCK_SRC_FLAGS {
            return Err("IndexError".to_string());
        }
        block[BLOCK_SRC_FLAGS] = 0;

        let source = match need(spec_obj, "fixed_source")? {
            Value::Null => NO_SOURCE,
            other => struct_u16(other)?,
        };
        let sb = source.to_be_bytes();
        py_slice_assign(block, BLOCK_SOURCE as i64, (BLOCK_SOURCE + 2) as i64, &sb);

        // flags_byte
        let spec_flags = need(spec_obj, "flags")?
            .as_array()
            .ok_or_else(|| "TypeError".to_string())?;
        let v_flags = match v_obj.get("flags") {
            Some(Value::Null) | None => {
                // Python v["flags"] phai la dict; None se loi TypeError khi .get.
                if v_obj.get("flags").is_none() {
                    return Err("KeyError".to_string());
                }
                return Err("TypeError".to_string());
            }
            Some(fv) => dict(fv).ok_or_else(|| "TypeError".to_string())?,
        };
        let mut flags_byte: i64 = 0;
        for f in spec_flags {
            let fobj = dict(f).ok_or_else(|| "TypeError".to_string())?;
            let key = need(fobj, "key")?
                .as_str()
                .ok_or_else(|| "TypeError".to_string())?;
            let bit = py_strict_int(need(fobj, "bit")?)?;
            if v_flags.get(key).map_or(false, truthy) {
                flags_byte |= bit;
            }
        }
        let fb = byte_from_int(flags_byte)?;
        if block.len() <= BLOCK_FLAGS {
            return Err("IndexError".to_string());
        }
        block[BLOCK_FLAGS] = fb;

        let colors = need(v_obj, "colors")?
            .as_array()
            .ok_or_else(|| "TypeError".to_string())?;
        let n = colors.len() as i64;
        let special = match need(spec_obj, "special")? {
            Value::String(s) => Some(s.as_str()),
            _ => None,
        };
        if special == Some("colorswitch") {
            let v_params = dict(need(v_obj, "params")?)
                .ok_or_else(|| "TypeError".to_string())?;
            let count = if n >= 1 { n - 1 } else { 0 };
            for i in 0..count {
                let key = format!("limit{}", i + 1);
                let val = v_params.get(&key).ok_or_else(|| "KeyError".to_string())?;
                let low = py_int_mod(val, 65536)?;
                _put_u16(block, 23 + 2 * i, low)?;
            }
            _put_u16(block, 19, n - 1)?;
            _put_u16(block, 21, 0)?;
            _put_u16(block, 33, 100)?;
        } else {
            let v_params = dict(need(v_obj, "params")?)
                .ok_or_else(|| "TypeError".to_string())?;
            let spec_params = need(spec_obj, "params")?
                .as_array()
                .ok_or_else(|| "TypeError".to_string())?;
            for p in spec_params {
                let pobj = dict(p).ok_or_else(|| "TypeError".to_string())?;
                let key = need(pobj, "key")?
                    .as_str()
                    .ok_or_else(|| "TypeError".to_string())?;
                let off = py_strict_int(need(pobj, "offset")?)?;
                let val = v_params.get(key).ok_or_else(|| "KeyError".to_string())?;
                let low = py_int_mod(val, 65536)?;
                _put_u16(block, off, low)?;
            }
            let extra = dict(need(spec_obj, "extra")?)
                .ok_or_else(|| "TypeError".to_string())?;
            for (k, val) in extra.iter() {
                let off = k.parse::<i64>().map_err(|_| "ValueError".to_string())?;
                let low = py_int_mod(val, 65536)?;
                _put_u16(block, off, low)?;
            }
            let cnt = need(spec_obj, "count")?;
            if !cnt.is_null() {
                let cobj = dict(cnt).ok_or_else(|| "TypeError".to_string())?;
                let off = py_strict_int(need(cobj, "offset")?)?;
                let subtract = py_strict_int(need(cobj, "subtract")?)?;
                _put_u16(block, off, n - subtract)?;
            }
        }

        let max_slots = colors.len().min(COLOR_SLOTS);
        for i in 0..max_slots {
            let c = &colors[i];
            let c_arr = c.as_array().ok_or_else(|| "ValueError".to_string())?;
            if c_arr.len() != 3 {
                return Err("ValueError".to_string());
            }
            let (hue, sat, val) =
                rgb_to_hsv_units(&c_arr[0], &c_arr[1], &c_arr[2])?;
            let off = COLOR_BASE as i64 + (i as i64) * 4;
            _put_u16(block, off, hue)?;
            let sat_b = byte_from_int(sat)?;
            let i2 = off + 2;
            if i2 < 0 || i2 as usize >= block.len() {
                return Err("IndexError".to_string());
            }
            block[i2 as usize] = sat_b;
            let val_b = byte_from_int(val)?;
            let i3 = off + 3;
            if i3 < 0 || i3 as usize >= block.len() {
                return Err("IndexError".to_string());
            }
            block[i3 as usize] = val_b;
        }
        Ok(())
    }

    fn byte_from_int(v: i64) -> Result<u8, String> {
        if (0..=255).contains(&v) {
            Ok(v as u8)
        } else {
            Err("ValueError".to_string())
        }
    }

    /// Vá khoi RGB 67 byte tu dict rgb; giu nguyen byte khac.
    pub fn encode_rgb_block(
        block: &[u8],
        device: &Value,
        rgb: &Value,
    ) -> Result<Vec<u8>, String> {
        if block.len() != RGB_LEN {
            return Err("AquaError".to_string());
        }
        let mut buf = block.to_vec();
        let v = _validate_rgb(device, rgb).map_err(|_| "AquaError".to_string())?;
        let eid = match v.get("effect").and_then(|x| x.as_str()) {
            Some(s) => s.to_string(),
            None => return Err("AquaError".to_string()),
        };
        let spec = match find_effect(&eid) {
            Some(s) => s,
            None => return Err("AquaError".to_string()),
        };
        let sv = spec_value(spec);
        _encode_rgb_validated(&mut buf, &sv, &v)?;
        Ok(buf)
    }

    fn decode_rgb_block_inner(block: &[u8], device: Option<&Value>) -> Value {
        let mut out = Map::new();
        out.insert("effect".to_string(), Value::Null);
        out.insert("effect_raw".to_string(), Value::Null);
        out.insert("colors".to_string(), Value::Array(Vec::new()));
        out.insert("params".to_string(), Value::Object(Map::new()));
        out.insert("flags".to_string(), Value::Object(Map::new()));
        if block.len() < RGB_LEN {
            return Value::Object(out);
        }
        let data = &block[..RGB_LEN];
        let code = data[BLOCK_EFFECT];
        out.insert("effect_raw".to_string(), inum(code as i64));
        let spec = match find_effect_code(code) {
            Some(s) => s,
            None => return Value::Object(out),
        };
        if let Some(dev) = device {
            if !dev.is_null() {
                let ok = dev
                    .as_str()
                    .map_or(false, |d| spec.devices.contains(&d));
                if !ok {
                    return Value::Object(out);
                }
            }
        }
        out.insert("effect".to_string(), Value::String(spec.id.to_string()));

        let mut flags = Map::new();
        for f in spec.flags {
            let b = (data[BLOCK_FLAGS] as i64 & f.bit) != 0;
            flags.insert(f.key.to_string(), Value::Bool(b));
        }
        out.insert("flags".to_string(), Value::Object(flags));

        let count: i64;
        let mut params = Map::new();
        if spec.special == Some("colorswitch") {
            let raw_n = _raw_u16(data, 19);
            let mut n = match raw_n {
                Some(r) => r as i64 + 1,
                None => 1,
            };
            n = n.min(spec.cmax).max(2);
            for i in 0..(n - 1) {
                let raw = _raw_u16(data, 23 + 2 * i);
                let key = format!("limit{}", i + 1);
                match raw {
                    Some(r) => params.insert(key, inum(r as i64)),
                    None => params.insert(key, Value::Null),
                };
            }
            count = n;
        } else {
            for p in spec.params {
                let raw = _raw_u16(data, p.offset);
                let val = match raw {
                    Some(r) => inum(r as i64),
                    None => Value::Null,
                };
                params.insert(p.key.to_string(), val);
            }
            let cnt = match spec.count {
                Some(c) => {
                    let raw_n = _raw_u16(data, c.offset);
                    match raw_n {
                        Some(r) => r as i64 + c.subtract,
                        None => 0,
                    }
                }
                None => spec.cmin,
            };
            count = cnt.max(0).min(COLOR_MAX as i64);
        }
        out.insert("params".to_string(), Value::Object(params));

        let mut colors: Vec<Value> = Vec::new();
        for i in 0..count {
            let off = COLOR_BASE as i64 + i * 4;
            let hue = match _raw_u16(data, off) {
                Some(h) => h as i64,
                None => break,
            };
            let sat = data.get((off as usize) + 2).copied().unwrap_or(0) as f64;
            let val = data.get((off as usize) + 3).copied().unwrap_or(0) as f64;
            colors.push(Value::String(hsv_units_to_hex_i64(hue, sat, val)));
        }
        out.insert("colors".to_string(), Value::Array(colors));
        Value::Object(out)
    }

    /// Giai ma khoi RGB 67 byte -> {effect, effect_raw, colors, params, flags}.
    pub fn decode_rgb_block(block: &[u8], device: &Value) -> Value {
        decode_rgb_block_inner(block, Some(device))
    }

    /// Ghi de 1 vung RGB trong buf (mo phong bytearray slice assignment).
    fn write_rgb_block_at(
        buf: &mut Vec<u8>,
        off: i64,
        spec: &EffectSpec,
        v: &Value,
    ) -> Result<(), String> {
        let mut blk = py_slice_read(buf, off, off + RGB_LEN as i64);
        let sv = spec_value(spec);
        _encode_rgb_validated(&mut blk, &sv, v)?;
        py_slice_assign(buf, off, off + RGB_LEN as i64, &blk);
        Ok(())
    }

    pub fn _update_rgb_block(
        buf: &mut Vec<u8>,
        device: &Value,
        zone: &Value,
        rgb: &Value,
    ) -> Result<(), String> {
        let dev = match device.as_str() {
            Some(d) if d == "d5" || d == "leak" => d,
            _ => return Err("AquaError".to_string()),
        };
        let z = match zone.as_str() {
            Some(z) if z == "ring" || z == "header" => z,
            _ => return Err("AquaError".to_string()),
        };
        let off = match (dev, z) {
            ("d5", "ring") => 663i64,
            ("d5", "header") => 243i64,
            ("leak", "ring") => 577i64,
            _ => return Err("AquaError".to_string()),
        };
        let v = _validate_rgb(device, rgb).map_err(|_| "AquaError".to_string())?;
        let eid = match v.get("effect").and_then(|x| x.as_str()) {
            Some(s) => s.to_string(),
            None => return Err("AquaError".to_string()),
        };
        let spec = match find_effect(&eid) {
            Some(s) => s,
            None => return Err("AquaError".to_string()),
        };
        write_rgb_block_at(buf, off, spec, &v)
    }

    pub fn _restore_writable(
        old: &[u8],
        backup: &[u8],
        device: &Value,
    ) -> Result<Vec<u8>, String> {
        let dev = match device.as_str() {
            Some(d) if d == "d5" || d == "leak" => d,
            Some(_) => return Err("KeyError".to_string()),
            None => {
                if py_is_unhashable(device) {
                    return Err("TypeError".to_string());
                }
                return Err("KeyError".to_string());
            }
        };
        let mut new = old.to_vec();
        let mut spans: Vec<(i64, i64)> = Vec::new();
        spans.push((if dev == "d5" { 237 } else { 571 }, 1));
        if dev == "d5" {
            spans.push((663, RGB_LEN as i64));
            spans.push((243, RGB_LEN as i64));
            spans.push((239, 1));
            spans.push((150, 3));
            spans.push((171, 64));
            spans.push((65, 3));
            spans.push((86, 64));
        } else {
            spans.push((577, RGB_LEN as i64));
            let i = 573usize;
            if i >= new.len() || i >= backup.len() {
                return Err("IndexError".to_string());
            }
            new[i] = (new[i] & 0xFD) | (backup[i] & 0x02);
        }
        for (off, n) in spans {
            let src = py_slice_read(backup, off, off + n);
            py_slice_assign(&mut new, off, off + n, &src);
        }
        Ok(new)
    }

    // ---------------- giai ma cau hinh ----------------

    fn limits_values(report: &[u8], channel: &str) -> (Option<f64>, Option<f64>, Option<f64>) {
        let (a, b, c) = match channel {
            "pump" => (0x39i64, 0x3Bi64, 0x3Di64),
            _ => (0x30i64, 0x32i64, 0x34i64),
        };
        (
            scaled_opt(report, a, 100.0),
            scaled_opt(report, b, 100.0),
            scaled_opt(report, c, 100.0),
        )
    }

    pub fn _decode_limits(report: &[u8], channel: &Value) -> Result<Value, String> {
        let name = match channel.as_str() {
            Some("pump") => "pump",
            Some("fan") => "fan",
            Some(_) => return Err("KeyError".to_string()),
            None => {
                if py_is_unhashable(channel) {
                    return Err("TypeError".to_string());
                }
                return Err("KeyError".to_string());
            }
        };
        let (mn, mx, fb) = limits_values(report, name);
        let mut m = Map::new();
        m.insert("min".to_string(), opt_fnum(mn));
        m.insert("max".to_string(), opt_fnum(mx));
        m.insert("fallback".to_string(), opt_fnum(fb));
        Ok(Value::Object(m))
    }

    fn decode_channel_named(report: &[u8], channel: &str) -> Value {
        let base: usize = if channel == "pump" { 0x96 } else { 0x41 };
        let mode_raw: Option<u8> = report.get(base).copied();
        let mode = match mode_raw {
            Some(0) => "manual",
            Some(1) => "pid",
            Some(2) => "curve",
            _ => "other",
        };
        let (mn, mx, fb) = limits_values(report, channel);
        let mut temps: Vec<Option<f64>> = Vec::new();
        let mut pcts: Vec<Option<f64>> = Vec::new();
        for i in 0..16usize {
            let off_t = base as i64 + 0x15 + 2 * i as i64;
            let off_p = base as i64 + 0x35 + 2 * i as i64;
            temps.push(scaled_opt(report, off_t, 100.0));
            pcts.push(scaled_opt(report, off_p, 100.0));
        }
        let mut temp_source = _raw_u16(report, base as i64 + 3);
        if temp_source == Some(0x7FFF) {
            temp_source = None;
        }
        let mut curve = Vec::new();
        for (t, p) in temps.iter().zip(pcts.iter()) {
            curve.push(Value::Array(vec![opt_fnum(*t), opt_fnum(*p)]));
        }
        let mut m = Map::new();
        m.insert("mode".to_string(), Value::String(mode.to_string()));
        m.insert(
            "mode_raw".to_string(),
            match mode_raw {
                Some(v) => inum(v as i64),
                None => Value::Null,
            },
        );
        m.insert(
            "pct".to_string(),
            opt_fnum(scaled_opt(report, base as i64 + 1, 100.0)),
        );
        m.insert("min".to_string(), opt_fnum(mn));
        m.insert("max".to_string(), opt_fnum(mx));
        m.insert("fallback".to_string(), opt_fnum(fb));
        m.insert(
            "temp_source".to_string(),
            match temp_source {
                Some(v) => inum(v as i64),
                None => Value::Null,
            },
        );
        m.insert("curve".to_string(), Value::Array(curve));
        Value::Object(m)
    }

    pub fn decode_channel(report: &[u8], channel: &Value) -> Result<Value, String> {
        match channel.as_str() {
            Some("pump") => Ok(decode_channel_named(report, "pump")),
            Some("fan") => Ok(decode_channel_named(report, "fan")),
            Some(_) => Err("AquaError".to_string()),
            None => {
                if py_is_unhashable(channel) {
                    Err("TypeError".to_string())
                } else {
                    Err("AquaError".to_string())
                }
            }
        }
    }

    fn decode_light_named(report: &[u8], device: &str) -> Value {
        let (boff, ooff) = if device == "d5" { (237usize, 239usize) } else { (571usize, 573usize) };
        let bright = report.get(boff).copied().unwrap_or(0);
        let on_byte = report.get(ooff).copied().unwrap_or(0);
        let b = (bright as f64 * 100.0) / 255.0;
        let brightness = py::round(b) as i64;
        let on = (on_byte & 0x02) == 0;
        let mut m = Map::new();
        m.insert("brightness".to_string(), inum(brightness));
        m.insert("on".to_string(), Value::Bool(on));
        Value::Object(m)
    }

    pub fn decode_light(report: &[u8], device: &Value) -> Result<Value, String> {
        match device.as_str() {
            Some("d5") => Ok(decode_light_named(report, "d5")),
            Some("leak") => Ok(decode_light_named(report, "leak")),
            _ => Err("AquaError".to_string()),
        }
    }

    fn decode_rgb_block_dev(block: &[u8], dev: &str) -> Value {
        let dv = Value::String(dev.to_string());
        decode_rgb_block_inner(block, Some(&dv))
    }

    pub fn decode_d5_config(report: &[u8]) -> Value {
        let mut m = Map::new();
        m.insert(
            "pump".to_string(),
            decode_channel_named(report, "pump"),
        );
        m.insert("fan".to_string(), decode_channel_named(report, "fan"));
        m.insert("light".to_string(), decode_light_named(report, "d5"));
        let mut rgb = Map::new();
        let ring = py_slice_read(report, 663, 663 + RGB_LEN as i64);
        let header = py_slice_read(report, 243, 243 + RGB_LEN as i64);
        rgb.insert("ring".to_string(), decode_rgb_block_dev(&ring, "d5"));
        rgb.insert("header".to_string(), decode_rgb_block_dev(&header, "d5"));
        m.insert("rgb".to_string(), Value::Object(rgb));
        Value::Object(m)
    }

    pub fn decode_leak_config(report: &[u8]) -> Value {
        let mut m = Map::new();
        m.insert("light".to_string(), decode_light_named(report, "leak"));
        let mut rgb = Map::new();
        let ring = py_slice_read(report, 577, 577 + RGB_LEN as i64);
        rgb.insert("ring".to_string(), decode_rgb_block_dev(&ring, "leak"));
        m.insert("rgb".to_string(), Value::Object(rgb));
        Value::Object(m)
    }

    pub fn decode_config(device: &Value, report: &[u8]) -> Result<Value, String> {
        match device.as_str() {
            Some("d5") => Ok(decode_d5_config(report)),
            Some("leak") => Ok(decode_leak_config(report)),
            _ => Err("AquaError".to_string()),
        }
    }

    // ---------------- kiem tra tham so ----------------

    pub fn _parse_curve(
        channel: &Value,
        curve: &Value,
    ) -> Result<Vec<(f64, f64)>, AquaError> {
        let arr = match curve.as_array() {
            Some(a) if a.len() == 16 => a,
            _ => return Err(AquaError::new("Đường cong phải có đúng 16 điểm")),
        };
        let is_pump = channel.as_str() == Some("pump");
        let mut out: Vec<(f64, f64)> = Vec::new();
        let mut prev_t: Option<f64> = None;
        let mut prev_p: Option<f64> = None;
        for (i, pt) in arr.iter().enumerate() {
            let pair = match pt.as_array() {
                Some(p) if p.len() == 2 => p,
                _ => {
                    return Err(AquaError::new(format!(
                        "Điểm {} của đường cong không hợp lệ",
                        i + 1
                    )));
                }
            };
            let t = _num(&pair[0], &format!("Nhiệt độ điểm {}", i + 1))?;
            let p = _num(&pair[1], &format!("Phần trăm điểm {}", i + 1))?;
            if t < 10.0 || t > 60.0 {
                return Err(AquaError::new(format!(
                    "Nhiệt độ điểm {} phải trong khoảng 10–60 °C",
                    i + 1
                )));
            }
            if let Some(prev) = prev_t {
                if t - prev < 0.1 - 1e-9 {
                    return Err(AquaError::new(
                        "Nhiệt độ đường cong phải tăng dần (cách nhau ít nhất 0,1 °C)",
                    ));
                }
            }
            if p < 0.0 || p > 100.0 {
                return Err(AquaError::new(format!(
                    "Phần trăm điểm {} phải trong khoảng 0–100%",
                    i + 1
                )));
            }
            if let Some(prev) = prev_p {
                if p < prev {
                    return Err(AquaError::new(
                        "Phần trăm đường cong không được giảm",
                    ));
                }
            }
            if is_pump && p < 20.0 {
                return Err(AquaError::new(
                    "Bơm phải đạt tối thiểu 20% ở mọi điểm đường cong",
                ));
            }
            out.push((t, p));
            prev_t = Some(t);
            prev_p = Some(p);
        }
        if is_pump {
            if let Some(last) = out.last() {
                if last.1 < 60.0 {
                    return Err(AquaError::new(
                        "Điểm cuối đường cong bơm phải đạt tối thiểu 60%",
                    ));
                }
            }
        }
        Ok(out)
    }

    pub fn validate_channel_patch(
        channel: &Value,
        patch: &Value,
    ) -> Result<Value, AquaError> {
        let ch = match channel.as_str() {
            Some(c) if c == "pump" || c == "fan" => c,
            _ => {
                return Err(AquaError::new(
                    "Kênh không hợp lệ (chỉ 'pump' hoặc 'fan')",
                ))
            }
        };
        let pobj = match dict(patch) {
            Some(m) => m,
            None => return Err(AquaError::new("Dữ liệu không hợp lệ")),
        };
        let mode = pobj.get("mode").and_then(|v| v.as_str());
        let mode = match mode {
            Some(m) if m == "manual" || m == "curve" => m,
            _ => {
                return Err(AquaError::new(
                    "Chỉ ghi được chế độ tay (manual) hoặc đường cong (curve)",
                ))
            }
        };
        if mode == "manual" {
            let null = Value::Null;
            let pct_val = pobj.get("pct").unwrap_or(&null);
            let pct = _num(pct_val, "Phần trăm")?;
            if ch == "pump" {
                if pct < 20.0 || pct > 100.0 {
                    return Err(AquaError::new("Tốc độ bơm phải trong khoảng 20–100%"));
                }
            } else if pct < 0.0 || pct > 100.0 {
                return Err(AquaError::new("Tốc độ quạt phải trong khoảng 0–100%"));
            }
            let mut out = Map::new();
            out.insert("mode".to_string(), Value::String(mode.to_string()));
            out.insert("pct".to_string(), fnum(pct));
            Ok(Value::Object(out))
        } else {
            let null = Value::Null;
            let curve_val = pobj.get("curve").unwrap_or(&null);
            let curve = _parse_curve(channel, curve_val)?;
            let mut out = Map::new();
            out.insert("mode".to_string(), Value::String(mode.to_string()));
            out.insert(
                "curve".to_string(),
                Value::Array(
                    curve
                        .iter()
                        .map(|(t, p)| Value::Array(vec![fnum(*t), fnum(*p)]))
                        .collect(),
                ),
            );
            Ok(Value::Object(out))
        }
    }

    pub fn _validate_light_patch(patch: &Value) -> Result<Value, AquaError> {
        let pobj = match dict(patch) {
            Some(m) => m,
            None => return Err(AquaError::new("Dữ liệu không hợp lệ")),
        };
        let mut out = Map::new();
        if let Some(bv) = pobj.get("brightness") {
            let val = _num(bv, "Độ sáng")?;
            if val < 0.0 || val > 100.0 {
                return Err(AquaError::new("Độ sáng phải trong khoảng 0–100%"));
            }
            out.insert(
                "brightness".to_string(),
                inum(py::round(val) as i64),
            );
        }
        if let Some(ov) = pobj.get("on") {
            match ov {
                Value::Bool(b) => {
                    out.insert("on".to_string(), Value::Bool(*b));
                }
                _ => {
                    return Err(AquaError::new("Trạng thái bật/tắt không hợp lệ"));
                }
            }
        }
        if out.is_empty() {
            return Err(AquaError::new("Thiếu tham số đèn (brightness/on)"));
        }
        Ok(Value::Object(out))
    }

    // ---------------- lop thao tac thuan ----------------

    #[derive(Debug, Clone, PartialEq)]
    pub struct PatchOutcome {
        pub ok: bool,
        pub error: Option<String>,
        pub report: Option<Vec<u8>>,
    }

    impl PatchOutcome {
        fn fail(err: impl Into<String>) -> Self {
            PatchOutcome {
                ok: false,
                error: Some(err.into()),
                report: None,
            }
        }
    }

    fn finalize_patch(old: &[u8], mut new: Vec<u8>) -> PatchOutcome {
        if new.len() != old.len() {
            return PatchOutcome::fail("Cấu hình không hợp lệ (sai độ dài)");
        }
        set_report_crc(&mut new);
        if new.as_slice() == old {
            PatchOutcome {
                ok: true,
                error: None,
                report: None,
            }
        } else {
            PatchOutcome {
                ok: true,
                error: None,
                report: Some(new),
            }
        }
    }

    fn build_channel(
        old: &[u8],
        channel: &str,
        info: &Value,
    ) -> Result<Vec<u8>, String> {
        let mut new = old.to_vec();
        let base: usize = if channel == "pump" { 0x96 } else { 0x41 };
        let mode = info.get("mode").and_then(|v| v.as_str()).unwrap_or("");
        if mode == "manual" {
            let pct = match info.get("pct").and_then(|v| v.as_f64()) {
                Some(v) => v,
                None => return Err("TypeError".to_string()),
            };
            if channel == "pump" {
                let (lim_min, lim_max, _) = limits_values(old, "pump");
                let low = match lim_min {
                    Some(v) => {
                        if 20.0 > v {
                            20.0
                        } else {
                            v
                        }
                    }
                    None => 20.0,
                };
                let high = lim_max.unwrap_or(100.0);
                if pct < low || pct > high {
                    return Err(format!(
                        "Tốc độ bơm thủ công phải trong khoảng {}–{}%",
                        low, high
                    ));
                }
            }
            if base >= new.len() {
                return Err("IndexError".to_string());
            }
            new[base] = 0;
            let val = py::round(pct * 100.0) as i64;
            _put_u16(&mut new, base as i64 + 1, val)?;
        } else {
            if base >= new.len() {
                return Err("IndexError".to_string());
            }
            new[base] = 2;
            let curve = info
                .get("curve")
                .and_then(|v| v.as_array())
                .ok_or_else(|| "TypeError".to_string())?;
            for (i, pt) in curve.iter().enumerate() {
                let pair = pt
                    .as_array()
                    .ok_or_else(|| "TypeError".to_string())?;
                if pair.len() != 2 {
                    return Err("ValueError".to_string());
                }
                let t = pair[0].as_f64().ok_or_else(|| "TypeError".to_string())?;
                let p = pair[1].as_f64().ok_or_else(|| "TypeError".to_string())?;
                let tv = py::round(t * 100.0) as i64;
                let pv = py::round(p * 100.0) as i64;
                _put_u16(&mut new, base as i64 + 0x15 + 2 * i as i64, tv)?;
                _put_u16(&mut new, base as i64 + 0x35 + 2 * i as i64, pv)?;
            }
        }
        Ok(new)
    }

    pub fn set_channel(old: &[u8], channel: &Value, patch: &Value) -> PatchOutcome {
        let info = match validate_channel_patch(channel, patch) {
            Ok(v) => v,
            Err(e) => return PatchOutcome::fail(e.0),
        };
        let ch = match channel.as_str() {
            Some(c) => c,
            None => return PatchOutcome::fail("AquaError"),
        };
        match build_channel(old, ch, &info) {
            Ok(new) => finalize_patch(old, new),
            Err(e) => PatchOutcome::fail(e),
        }
    }

    pub fn set_light(device: &Value, patch: &Value, old: &[u8]) -> PatchOutcome {
        let dev = match device.as_str() {
            Some(d) if d == "d5" || d == "leak" => d,
            _ => return PatchOutcome::fail("Thiết bị không hợp lệ"),
        };
        let p = match _validate_light_patch(patch) {
            Ok(v) => v,
            Err(e) => return PatchOutcome::fail(e.0),
        };
        let built = (|| -> Result<Vec<u8>, String> {
            let mut new = old.to_vec();
            let pobj = dict(&p).ok_or_else(|| "TypeError".to_string())?;
            if let Some(bv) = pobj.get("brightness") {
                let brightness = bv.as_i64().ok_or_else(|| "TypeError".to_string())?;
                let idx = if dev == "d5" { 237usize } else { 571usize };
                let byte = py::round((brightness as f64 * 255.0) / 100.0) as i64;
                if !(0..=255).contains(&byte) {
                    return Err("ValueError".to_string());
                }
                if idx >= new.len() {
                    return Err("IndexError".to_string());
                }
                new[idx] = byte as u8;
            }
            if let Some(ov) = pobj.get("on") {
                let on = ov.as_bool().ok_or_else(|| "TypeError".to_string())?;
                if dev == "d5" {
                    let idx = 239usize;
                    if idx >= new.len() {
                        return Err("IndexError".to_string());
                    }
                    new[idx] = if on { 0x00 } else { 0x02 };
                } else {
                    let idx = 573usize;
                    if idx >= new.len() {
                        return Err("IndexError".to_string());
                    }
                    let mut b = new[idx] & 0xFD;
                    if !on {
                        b |= 0x02;
                    }
                    new[idx] = b;
                }
            }
            Ok(new)
        })();
        match built {
            Ok(new) => finalize_patch(old, new),
            Err(e) => PatchOutcome::fail(e),
        }
    }

    pub fn set_rgb(
        device: &Value,
        zone: &Value,
        rgb: &Value,
        old: &[u8],
    ) -> PatchOutcome {
        let dev = match device.as_str() {
            Some(d) if d == "d5" || d == "leak" => d,
            _ => return PatchOutcome::fail("Thiết bị không hợp lệ"),
        };
        let z = match zone.as_str() {
            Some(z) if z == "ring" || z == "header" => z,
            _ => return PatchOutcome::fail("Vùng đèn không hợp lệ"),
        };
        let off = match (dev, z) {
            ("d5", "ring") => 663i64,
            ("d5", "header") => 243i64,
            ("leak", "ring") => 577i64,
            _ => {
                return PatchOutcome::fail(format!(
                    "{} không có vùng đèn '{}'",
                    device_name_or_empty(dev),
                    z
                ))
            }
        };
        let v = match _validate_rgb(device, rgb) {
            Ok(v) => v,
            Err(e) => return PatchOutcome::fail(e.0),
        };
        let eid = match v.get("effect").and_then(|x| x.as_str()) {
            Some(s) => s.to_string(),
            None => return PatchOutcome::fail("AquaError"),
        };
        let spec = match find_effect(&eid) {
            Some(s) => s,
            None => return PatchOutcome::fail("AquaError"),
        };
        let built = (|| -> Result<Vec<u8>, String> {
            let mut new = old.to_vec();
            write_rgb_block_at(&mut new, off, spec, &v)?;
            Ok(new)
        })();
        match built {
            Ok(new) => finalize_patch(old, new),
            Err(e) => PatchOutcome::fail(e),
        }
    }

    pub fn restore(device: &Value, old: &[u8], backup: Option<&[u8]>) -> PatchOutcome {
        let dev = match device.as_str() {
            Some(d) if d == "d5" || d == "leak" => d,
            _ => return PatchOutcome::fail("Thiết bị không hợp lệ"),
        };
        let backup = match backup {
            Some(b) => b,
            None => {
                return PatchOutcome::fail(format!(
                    "Chưa có bản sao lưu cấu hình {}",
                    device_name_or_empty(dev)
                ))
            }
        };
        let want_len = match cfg_len(dev) {
            Some(v) => v,
            None => return PatchOutcome::fail("Thiết bị không hợp lệ"),
        };
        if backup.len() != want_len {
            return PatchOutcome::fail("Bản sao lưu sai độ dài");
        }
        if backup[0] != CFG_REPORT_ID {
            return PatchOutcome::fail("Bản sao lưu sai report ID");
        }
        if !report_crc_ok(backup) {
            return PatchOutcome::fail("Bản sao lưu sai CRC");
        }
        let built = _restore_writable(old, backup, device);
        match built {
            Ok(new) => finalize_patch(old, new),
            Err(e) => PatchOutcome::fail(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn crc_va_save_report() {
        assert_eq!(ctl::crc16_usb(b"123456789"), 0xB4C8);
        assert_eq!(
            ctl::SAVE_REPORT.to_vec(),
            hex("02000000020000000034c6")
        );
        let mut buf = vec![3u8, 1, 2, 3, 0, 0];
        ctl::set_report_crc(&mut buf);
        assert!(ctl::report_crc_ok(&buf));
    }

    fn hex(s: &str) -> Vec<u8> {
        let b = s.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i + 1 < b.len() {
            let hi = (b[i] as char).to_digit(16).unwrap_or(0) as u8;
            let lo = (b[i + 1] as char).to_digit(16).unwrap_or(0) as u8;
            out.push(hi * 16 + lo);
            i += 2;
        }
        out
    }

    #[test]
    fn d5_va_leak_report() {
        let mut buf = vec![0u8; 162];
        buf[0] = 1;
        buf[d5next::COOLANT_OFF..d5next::COOLANT_OFF + 2].copy_from_slice(&(2550u16).to_be_bytes());
        buf[d5next::FLOW_OFF..d5next::FLOW_OFF + 2].copy_from_slice(&(0u16).to_be_bytes());
        let v = d5next::decode_report(&buf);
        assert_eq!(v["coolant"], json!(25.5));
        assert_eq!(v["flow_lh"], Value::Null);
        assert_eq!(v["pump"]["pct"], json!(0.0));
        assert!(!d5next::valid_report(&buf[..161]));

        let mut lb = vec![0u8; 511];
        lb[0] = 0xAA; // sau khi prepend, byte nay thanh offset 1
        let data_off = leakshield::PRESSURE_OFF - 1;
        lb[data_off..data_off + 2].copy_from_slice(&((-123i16).to_be_bytes()));
        let lv = leakshield::decode_report(&lb);
        assert_eq!(lv["pressure_mbar"], json!(-12.3));
        assert_eq!(lv["temp1"], Value::Null);
    }

    #[test]
    fn mau_hsv_roundtrip() {
        for (rgb, want) in [
            ((255, 0, 0), (0, 255, 255)),
            ((0, 255, 0), (512, 255, 255)),
            ((0, 0, 255), (1024, 255, 255)),
            ((255, 255, 255), (0, 0, 255)),
            ((0, 0, 0), (0, 0, 0)),
            ((128, 64, 192), (1152, 170, 192)),
            ((1, 2, 3), (896, 170, 3)),
        ] {
            let got = ctl::rgb_to_hsv_units(
                &json!(rgb.0),
                &json!(rgb.1),
                &json!(rgb.2),
            )
            .unwrap_or((0, 0, 0));
            assert_eq!(got, want, "{rgb:?}");
        }
        let h = ctl::hsv_units_to_hex(&json!(0), &json!(255), &json!(255)).unwrap_or_default();
        assert_eq!(h, "#ff0000");
        let h = ctl::hsv_units_to_hex(&json!(512), &json!(255), &json!(255)).unwrap_or_default();
        assert_eq!(h, "#00ff00");
        let h = ctl::hsv_units_to_hex(&json!(1536), &json!(255), &json!(255)).unwrap_or_default();
        assert_eq!(h, "#ff0000");
    }

    #[test]
    fn rgb_block_va_validate() {
        let rgb = json!({"effect":"single","colors":["#ff0000"]});
        let mut buf = vec![0xAAu8; 809];
        ctl::_update_rgb_block(&mut buf, &json!("d5"), &json!("ring"), &rgb).unwrap();
        let blk = &buf[663..730];
        let v = ctl::decode_rgb_block(blk, &json!("d5"));
        assert_eq!(v["effect"], json!("single"));
        assert_eq!(v["colors"], json!(["#ff0000"]));
        assert_eq!(v["params"], json!({}));
        assert_eq!(blk[0], 1);
        assert_eq!(blk[1], 0);
        assert_eq!(&blk[3..5], &[0xFF, 0xFF]);

        let err = ctl::_validate_rgb(&json!("leak"), &json!({"effect":"colorswitch","colors":["#ff0000","#00ff00"]}));
        assert!(err.is_err());
        let ok = ctl::_validate_rgb(
            &json!("d5"),
            &json!({"effect":"colorswitch","colors":["#ff0000","#00ff00","#0000ff"],
                    "params":{"limit1":25.4,"limit2":30},"flags":{"fade":true}}),
        )
        .unwrap_or(Value::Null);
        assert_eq!(ok["params"], json!({"limit1":25,"limit2":30}));
        assert_eq!(ok["flags"], json!({"fade":true,"blink":false}));
    }

    #[test]
    fn to_float_va_patch() {
        assert_eq!(ctl::_to_float(&json!(true)), None);
        assert_eq!(ctl::_to_float(&json!(" 1_0 ")), Some(10.0));
        assert_eq!(ctl::_to_float(&json!("1__0")), None);
        assert_eq!(ctl::_to_float(&json!("nan")), None);
        assert_eq!(ctl::_to_float(&json!({"$f":"-0.0"})).map(|x| x.to_bits()), Some((-0.0f64).to_bits()));
        assert_eq!(ctl::_to_float(&json!("2.5e1")), Some(25.0));

        let p = ctl::validate_channel_patch(&json!("fan"), &json!({"mode":"manual","pct":45.5}));
        assert_eq!(p.unwrap_or(Value::Null), json!({"mode":"manual","pct":45.5}));
        let err = ctl::validate_channel_patch(&json!("x"), &json!({}));
        assert_eq!(err.err().map(|e| e.0), Some("Kênh không hợp lệ (chỉ 'pump' hoặc 'fan')".to_string()));

        let lp = ctl::_validate_light_patch(&json!({"brightness":50.4,"on":true}));
        assert_eq!(lp.unwrap_or(Value::Null), json!({"brightness":50,"on":true}));
    }

    #[test]
    fn set_light_va_restore() {
        let mut old = vec![0u8; 809];
        old[0] = 3;
        let res = ctl::set_light(&json!("d5"), &json!({"brightness":50,"on":false}), &old);
        assert!(res.ok);
        let rep = res.report.unwrap_or_default();
        assert_eq!(rep[237], 128); // round(127.5) half-even = 128
        assert_eq!(rep[239], 2);
        assert_eq!(rep[0], 3);
        assert!(ctl::report_crc_ok(&rep));

        // backup hop le
        let mut backup = vec![0u8; 809];
        backup[0] = 3;
        backup[237] = 10;
        ctl::set_report_crc(&mut backup);
        let r = ctl::restore(&json!("d5"), &old, Some(&backup));
        assert!(r.ok, "{:?}", r.error);
        let rr = r.report.unwrap_or_default();
        assert_eq!(rr[237], 10);
        assert_eq!(rr[0], 3);
    }

    #[test]
    fn restore_writable_leak_bit() {
        let old = vec![0u8; 750];
        let mut backup = vec![0u8; 750];
        backup[573] = 0x03;
        let new = ctl::_restore_writable(&old, &backup, &json!("leak")).unwrap_or_default();
        assert_eq!(new[573], 0x02);
    }
}
