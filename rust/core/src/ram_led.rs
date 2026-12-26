//! LED RAM ENE (DDR5) - port logic thuan cua ene_dram.py.
//!
//! Phan nay chi tinh toan/dung danh sach ghi thanh ghi [addr, reg16, value].
//! Khong mo thiet bi that, khong ghi SMBus.
//!
//! Chot chan giu nhu ban Python: chi thiet bi da xac minh, dia chi trong
//! 0x70..0x77, gia tri 0..0xFF, cam ghi 0xAA vao 0x80A0. Rieng Rust chan
//! chat hon ban Python (khac biet co y): chi cho ghi 0x71/0x73.

use std::cmp::{max, min};

use serde_json::{Map, Number, Value};

use crate::py::round;

pub const PROBE_MIN: i128 = 0x70;
pub const PROBE_MAX: i128 = 0x77;

pub const REG_INDEX: u16 = 0x00;
pub const REG_DATA_RW: u16 = 0x01;
pub const REG_DATA_RD: u16 = 0x81;

pub const NAME_ADDR: u16 = 0x1000;
pub const NAME_LEN: usize = 16;
pub const CFG_ADDR: u16 = 0x1C00;
pub const CFG_LED_COUNT: u16 = CFG_ADDR + 0x02;

pub const REG_DIRECT: u16 = 0x8020;
pub const REG_MODE: u16 = 0x8021;
pub const REG_SPEED: u16 = 0x8022;
pub const REG_DIRECTION: u16 = 0x8023;
pub const REG_APPLY: u16 = 0x80A0;
pub const REG_EFFECT_COLORS: u16 = 0x8160;
pub const REG_DIRECT_COLORS: u16 = 0x8100;

pub const APPLY_VALUE: u8 = 0x01;

/// Chi hai dia chi duoc phep ghi tren duong phan cung that.
pub const HW_WRITE_ADDRS: [i128; 2] = [0x71, 0x73];

pub const DEFAULT_RAM_LED_EFFECT: &str = "static";
pub const DEFAULT_RAM_LED_COLOR: &str = "#ff0050";

pub const EFFECT_CODES: [(&str, i128); 6] = [
    ("off", 0),
    ("static", 1),
    ("breathing", 2),
    ("flash", 3),
    ("spectrum", 4),
    ("rainbow", 5),
];

pub const MAIN_TO_ENE: [(&str, &str); 9] = [
    ("Static", "static"),
    ("Breathing", "breathing"),
    ("Flash", "flash"),
    ("Color Cycle", "spectrum"),
    ("Rainbow", "rainbow"),
    ("Wave", "rainbow"),
    ("Chase", "flash"),
    ("Chase Fade", "breathing"),
    ("Nhấp nháy", "flash"),
];

const TEMP_MODE: &str = "Theo nhiệt độ";
const PRISM_MODE: &str = "Lăng kính (Astral)";
const PORT_ORDER: [(&str, i64); 4] = [("g1", 0), ("g2", 1), ("g3", 2), ("g4", 3)];

#[derive(Debug, Clone)]
pub struct Error {
    pub kind: &'static str,
    pub msg: String,
}

impl Error {
    pub fn new(kind: &'static str, msg: impl Into<String>) -> Self {
        Error {
            kind,
            msg: msg.into(),
        }
    }
}

fn e(kind: &'static str) -> Error {
    Error::new(kind, kind)
}

/// Gia tri Python da giai ma tu JSON (kem ma hoa $f / $b).
#[derive(Debug, Clone)]
enum Pv {
    None,
    Bool(bool),
    Int(i128),
    Float(f64),
    Str(String),
    Bytes(Vec<u8>),
    List(Vec<Pv>),
    Dict(Vec<(String, Pv)>),
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn hex_decode(s: &str) -> Result<Vec<u8>, Error> {
    let b = s.as_bytes();
    if b.len() % 2 != 0 {
        return Err(e("ValueError"));
    }
    let mut out = Vec::with_capacity(b.len() / 2);
    let mut i = 0;
    while i < b.len() {
        let hi = hex_val(b[i]).ok_or_else(|| e("ValueError"))?;
        let lo = hex_val(b[i + 1]).ok_or_else(|| e("ValueError"))?;
        out.push(hi * 16 + lo);
        i += 2;
    }
    Ok(out)
}

fn is_special_obj(m: &Map<String, Value>) -> bool {
    m.len() == 1 && (m.contains_key("$f") || m.contains_key("$b"))
}

fn is_special(v: &Value) -> bool {
    matches!(v, Value::Object(m) if is_special_obj(m))
}

fn semantic_dict_ref(v: &Value) -> Option<&Map<String, Value>> {
    match v {
        Value::Object(m) if !is_special_obj(m) => Some(m),
        _ => None,
    }
}

fn semantic_dict_mut(v: &mut Value) -> Option<&mut Map<String, Value>> {
    if is_special(v) {
        return None;
    }
    match v {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

fn decode(v: &Value) -> Pv {
    match v {
        Value::Null => Pv::None,
        Value::Bool(b) => Pv::Bool(*b),
        Value::Number(n) => {
            if n.is_f64() {
                Pv::Float(n.as_f64().unwrap_or(0.0))
            } else if let Some(i) = n.as_i64() {
                Pv::Int(i as i128)
            } else if let Some(u) = n.as_u64() {
                Pv::Int(u as i128)
            } else {
                Pv::Float(n.as_f64().unwrap_or(0.0))
            }
        }
        Value::String(s) => Pv::Str(s.clone()),
        Value::Array(a) => Pv::List(a.iter().map(decode).collect()),
        Value::Object(o) => {
            if o.len() == 1 {
                if let Some(Value::String(t)) = o.get("$f") {
                    match t.as_str() {
                        "nan" => return Pv::Float(f64::NAN),
                        "inf" => return Pv::Float(f64::INFINITY),
                        "-inf" => return Pv::Float(f64::NEG_INFINITY),
                        "-0.0" => return Pv::Float(-0.0),
                        _ => {}
                    }
                }
                if let Some(Value::String(h)) = o.get("$b") {
                    if let Ok(bytes) = hex_decode(h) {
                        return Pv::Bytes(bytes);
                    }
                }
            }
            Pv::Dict(o.iter().map(|(k, v)| (k.clone(), decode(v))).collect())
        }
    }
}

fn truthy(p: &Pv) -> bool {
    match p {
        Pv::None => false,
        Pv::Bool(b) => *b,
        Pv::Int(i) => *i != 0,
        Pv::Float(x) => !(*x == 0.0),
        Pv::Str(s) => !s.is_empty(),
        Pv::Bytes(b) => !b.is_empty(),
        Pv::List(l) => !l.is_empty(),
        Pv::Dict(d) => !d.is_empty(),
    }
}

fn truthy_val(v: &Value) -> bool {
    truthy(&decode(v))
}

fn py_strip(s: &str) -> &str {
    s.trim_matches(|c: char| {
        c.is_whitespace() || matches!(c, '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{1f}')
    })
}

fn py_float_str(x: f64) -> String {
    if x.is_nan() {
        return "nan".to_string();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    let s = format!("{}", x);
    if s.contains('e') || s.contains('E') {
        let (mant, exp_s) = if let Some((a, b)) = s.split_once('e') {
            (a, b)
        } else if let Some((a, b)) = s.split_once('E') {
            (a, b)
        } else {
            (s.as_str(), "0")
        };
        let exp: i32 = exp_s.parse().unwrap_or(0);
        let sign = if exp < 0 { '-' } else { '+' };
        format!("{}e{}{:02}", mant, sign, exp.abs())
    } else if !s.contains('.') {
        format!("{}.0", s)
    } else {
        s
    }
}

fn py_repr_str(s: &str) -> String {
    let mut out = String::from("'");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out.push('\'');
    out
}

fn py_repr_bytes(b: &[u8]) -> String {
    let mut out = String::from("b'");
    for &x in b {
        match x {
            b'\\' => out.push_str("\\\\"),
            b'\'' => out.push_str("\\'"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            0x20..=0x7e => out.push(x as char),
            _ => out.push_str(&format!("\\x{:02x}", x)),
        }
    }
    out.push('\'');
    out
}

fn py_repr(p: &Pv) -> String {
    match p {
        Pv::Str(s) => py_repr_str(s),
        Pv::Bytes(b) => py_repr_bytes(b),
        Pv::List(l) => {
            let items: Vec<String> = l.iter().map(py_repr).collect();
            format!("[{}]", items.join(", "))
        }
        Pv::Dict(d) => {
            let items: Vec<String> = d
                .iter()
                .map(|(k, v)| format!("{}: {}", py_repr_str(k), py_repr(v)))
                .collect();
            format!("{{{}}}", items.join(", "))
        }
        Pv::Float(x) => py_float_str(*x),
        Pv::None => "None".to_string(),
        Pv::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        Pv::Int(i) => i.to_string(),
    }
}

fn py_str(p: &Pv) -> String {
    match p {
        Pv::Str(s) => s.clone(),
        Pv::List(l) => {
            let items: Vec<String> = l.iter().map(py_repr).collect();
            format!("[{}]", items.join(", "))
        }
        Pv::Dict(d) => {
            let items: Vec<String> = d
                .iter()
                .map(|(k, v)| format!("{}: {}", py_repr_str(k), py_repr(v)))
                .collect();
            format!("{{{}}}", items.join(", "))
        }
        Pv::Bytes(b) => py_repr_bytes(b),
        Pv::Float(x) => py_float_str(*x),
        Pv::None => "None".to_string(),
        Pv::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        Pv::Int(i) => i.to_string(),
    }
}

fn py_int_parse(s: &str) -> Result<i128, Error> {
    let t = py_strip(s);
    if t.is_empty() {
        return Err(e("ValueError"));
    }
    let chars: Vec<char> = t.chars().collect();
    let mut idx = 0usize;
    let mut neg = false;
    if chars[idx] == '+' || chars[idx] == '-' {
        neg = chars[idx] == '-';
        idx += 1;
    }
    let mut value: i128 = 0;
    let mut any = false;
    let mut prev_digit = false;
    let mut overflow = false;
    let mut i = idx;
    while i < chars.len() {
        let c = chars[i];
        if let Some(d) = c.to_digit(10) {
            any = true;
            prev_digit = true;
            if !overflow {
                match value.checked_mul(10).and_then(|v| v.checked_add(d as i128)) {
                    Some(v) => value = v,
                    None => overflow = true,
                }
            }
        } else if c == '_' {
            if !prev_digit || i + 1 >= chars.len() || chars[i + 1].to_digit(10).is_none() {
                return Err(e("ValueError"));
            }
            prev_digit = false;
        } else {
            return Err(e("ValueError"));
        }
        i += 1;
    }
    if !any || !prev_digit {
        return Err(e("ValueError"));
    }
    if overflow {
        return Ok(if neg { i128::MIN } else { i128::MAX });
    }
    Ok(if neg { -value } else { value })
}

fn py_float_parse(s: &str) -> Result<f64, Error> {
    let t = py_strip(s);
    if t.is_empty() {
        return Err(e("ValueError"));
    }
    let low = t.to_lowercase();
    let (neg, rest) = if let Some(r) = low.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = low.strip_prefix('+') {
        (false, r)
    } else {
        (false, low.as_str())
    };
    if rest == "inf" || rest == "infinity" {
        return Ok(if neg {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        });
    }
    if rest == "nan" {
        return Ok(f64::NAN);
    }
    let clean: String = t.chars().filter(|&c| c != '_').collect();
    let parse_s = if let Some(stripped) = clean.strip_prefix('+') {
        stripped
    } else {
        clean.as_str()
    };
    match parse_s.parse::<f64>() {
        Ok(v) => Ok(v),
        Err(_) => Err(e("ValueError")),
    }
}

fn py_float(p: &Pv) -> Result<f64, Error> {
    match p {
        Pv::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Pv::Int(i) => Ok(*i as f64),
        Pv::Float(x) => Ok(*x),
        Pv::Str(s) => py_float_parse(s),
        _ => Err(e("TypeError")),
    }
}

fn py_int_bytes(b: &[u8]) -> Result<i128, Error> {
    let s: String = b.iter().map(|&x| x as char).collect();
    py_int_parse(&s)
}

fn py_int(p: &Pv) -> Result<i128, Error> {
    match p {
        Pv::Bool(b) => Ok(if *b { 1 } else { 0 }),
        Pv::Int(i) => Ok(*i),
        Pv::Float(x) => {
            if x.is_nan() {
                Err(e("ValueError"))
            } else if x.is_infinite() {
                Err(e("OverflowError"))
            } else {
                Ok(x.trunc() as i128)
            }
        }
        Pv::Str(s) => py_int_parse(s),
        Pv::Bytes(b) => py_int_bytes(b),
        _ => Err(e("TypeError")),
    }
}

#[allow(dead_code)]
fn pv_to_value(p: &Pv) -> Value {
    match p {
        Pv::None => Value::Null,
        Pv::Bool(b) => Value::Bool(*b),
        Pv::Int(i) => numa(*i),
        Pv::Float(x) => {
            if x.is_nan() {
                Value::Object(Map::from_iter([("$f".to_string(), Value::String("nan".into()))]))
            } else if x.is_infinite() {
                let s = if *x > 0.0 { "inf" } else { "-inf" };
                Value::Object(Map::from_iter([("$f".to_string(), Value::String(s.into()))]))
            } else if *x == 0.0 && x.is_sign_negative() {
                Value::Object(Map::from_iter([(
                    "$f".to_string(),
                    Value::String("-0.0".into()),
                )]))
            } else {
                Number::from_f64(*x).map(Value::Number).unwrap_or(Value::Null)
            }
        }
        Pv::Str(s) => Value::String(s.clone()),
        Pv::Bytes(b) => {
            let mut hex = String::new();
            for x in b {
                hex.push_str(&format!("{:02x}", x));
            }
            Value::Object(Map::from_iter([("$b".to_string(), Value::String(hex))]))
        }
        Pv::List(l) => Value::Array(l.iter().map(pv_to_value).collect()),
        Pv::Dict(d) => {
            let mut m = Map::new();
            for (k, v) in d {
                m.insert(k.clone(), pv_to_value(v));
            }
            Value::Object(m)
        }
    }
}

fn numa(v: i128) -> Value {
    if let Ok(i) = i64::try_from(v) {
        Value::Number(Number::from(i))
    } else if let Ok(u) = u64::try_from(v) {
        Value::Number(Number::from(u))
    } else {
        Value::String(v.to_string())
    }
}

fn num_i64(v: i64) -> Value {
    Value::Number(Number::from(v))
}

fn dict_get<'a>(d: &'a [(String, Pv)], key: &str) -> Option<&'a Pv> {
    d.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// `int(s, 16)` cua Python cho cac doan 2 ky tu trong hex2rgb.
fn int_base16(s: &str) -> Result<i128, Error> {
    let t = py_strip(s);
    if t.is_empty() {
        return Err(e("ValueError"));
    }
    let chars: Vec<char> = t.chars().collect();
    let mut idx = 0usize;
    let mut neg = false;
    if chars[idx] == '+' || chars[idx] == '-' {
        neg = chars[idx] == '-';
        idx += 1;
    }
    if idx + 1 < chars.len() && chars[idx] == '0' && (chars[idx + 1] == 'x' || chars[idx + 1] == 'X')
    {
        idx += 2;
    }
    let mut value: i128 = 0;
    let mut any = false;
    let mut prev_digit = false;
    let mut i = idx;
    while i < chars.len() {
        let c = chars[i];
        if let Some(d) = c.to_digit(16) {
            any = true;
            prev_digit = true;
            value = value.wrapping_mul(16).wrapping_add(d as i128);
        } else if c == '_' {
            if !prev_digit || i + 1 >= chars.len() || chars[i + 1].to_digit(16).is_none() {
                return Err(e("ValueError"));
            }
            prev_digit = false;
        } else {
            return Err(e("ValueError"));
        }
        i += 1;
    }
    if !any || !prev_digit {
        return Err(e("ValueError"));
    }
    Ok(if neg { -value } else { value })
}

fn hex2rgb_pv(p: &Pv) -> (i64, i64, i64) {
    let raw = if truthy(p) {
        py_str(p)
    } else {
        String::new()
    };
    let stripped = py_strip(&raw);
    let h = stripped.trim_start_matches('#');
    let chars: Vec<char> = h.chars().collect();
    let expanded: Vec<char> = if chars.len() == 3 {
        chars.iter().flat_map(|c| [*c, *c]).collect()
    } else {
        chars
    };
    if expanded.len() == 6 {
        let a: String = expanded[0..2].iter().collect();
        let b: String = expanded[2..4].iter().collect();
        let c: String = expanded[4..6].iter().collect();
        if let (Ok(r), Ok(g), Ok(bb)) = (int_base16(&a), int_base16(&b), int_base16(&c)) {
            return (r as i64, g as i64, bb as i64);
        }
    }
    (255, 255, 255)
}

fn num_to_f64(p: &Pv) -> f64 {
    match p {
        Pv::Bool(b) => if *b { 1.0 } else { 0.0 },
        Pv::Int(i) => *i as f64,
        Pv::Float(x) => *x,
        _ => 0.0,
    }
}

fn is_num(p: &Pv) -> bool {
    matches!(p, Pv::Bool(_) | Pv::Int(_) | Pv::Float(_))
}

fn clamp_int_pv(p: &Pv, lo: i128, hi: i128, default: i128) -> Result<i128, Error> {
    let f = match py_float(p) {
        Ok(x) => x,
        Err(err) => {
            if err.kind == "TypeError" || err.kind == "ValueError" {
                return Ok(default);
            }
            return Err(err);
        }
    };
    let r = round(f);
    if r.is_nan() {
        return Ok(default);
    }
    if r.is_infinite() {
        return Err(Error::new(
            "OverflowError",
            "cannot convert float infinity to integer",
        ));
    }
    let v = r as i128;
    Ok(max(lo, min(hi, v)))
}

fn norm_ram_led_fields(map: &mut Map<String, Value>) -> Result<(), Error> {
    let enabled = map.get("enabled").map(truthy_val).unwrap_or(true);
    let sync_mb = map.get("sync_mb").map(truthy_val).unwrap_or(true);

    let eff_src = match map.get("effect") {
        None => DEFAULT_RAM_LED_EFFECT.to_string(),
        Some(v) => {
            let pv = decode(v);
            if truthy(&pv) {
                py_str(&pv)
            } else {
                String::new()
            }
        }
    };
    let eff = py_strip(&eff_src).to_lowercase();
    let effect = if EFFECT_CODES.iter().any(|(k, _)| *k == eff) {
        eff
    } else {
        DEFAULT_RAM_LED_EFFECT.to_string()
    };

    let c_src = match map.get("color") {
        None => DEFAULT_RAM_LED_COLOR.to_string(),
        Some(v) => {
            let pv = decode(v);
            if truthy(&pv) {
                py_str(&pv)
            } else {
                String::new()
            }
        }
    };
    let c = py_strip(&c_src);
    let h = c.trim_start_matches('#');
    let hc: Vec<char> = h.chars().collect();
    let mut ok = hc.len() == 6 && hc.iter().all(|ch| ch.is_ascii_hexdigit());
    let mut hh: String = hc.iter().collect();
    if !ok && hc.len() == 3 && hc.iter().all(|ch| ch.is_ascii_hexdigit()) {
        hh = hc.iter().flat_map(|ch| [*ch, *ch]).collect();
        ok = true;
    }
    let color = if ok {
        format!("#{}", hh.to_lowercase())
    } else {
        DEFAULT_RAM_LED_COLOR.to_string()
    };

    let brightness = match map.get("brightness") {
        None => 100,
        Some(v) => clamp_int_pv(&decode(v), 0, 100, 100)?,
    };
    let speed = match map.get("speed") {
        None => 2,
        Some(v) => clamp_int_pv(&decode(v), 0, 4, 2)?,
    };

    map.insert("enabled".to_string(), Value::Bool(enabled));
    map.insert("sync_mb".to_string(), Value::Bool(sync_mb));
    map.insert("effect".to_string(), Value::String(effect));
    map.insert("color".to_string(), Value::String(color));
    map.insert("brightness".to_string(), numa(brightness));
    map.insert("speed".to_string(), numa(speed));
    Ok(())
}

fn norm_ram_led_value(v: &Value) -> Result<Value, Error> {
    if let Some(m) = semantic_dict_ref(v) {
        let mut mm = m.clone();
        norm_ram_led_fields(&mut mm)?;
        Ok(Value::Object(mm))
    } else {
        let mut mm = Map::new();
        norm_ram_led_fields(&mut mm)?;
        Ok(Value::Object(mm))
    }
}

pub fn _norm_ram_led(m: &mut Value) -> Result<Value, Error> {
    if let Some(map) = semantic_dict_mut(m) {
        norm_ram_led_fields(map)?;
        return Ok(Value::Object(map.clone()));
    }
    let mut map = Map::new();
    norm_ram_led_fields(&mut map)?;
    Ok(Value::Object(map))
}

pub fn fill_cfg(cfg: &mut Value) -> Result<Value, Error> {
    let map = match cfg {
        Value::Object(m) if !is_special_obj(m) => m,
        _ => return Err(Error::new("TypeError", "cfg phai la dict")),
    };
    if !map.contains_key("ram_led") {
        map.insert("ram_led".to_string(), Value::Object(Map::new()));
    }
    let mut out: Option<Value> = None;
    if let Some(inner) = map.get_mut("ram_led") {
        if let Some(im) = semantic_dict_mut(inner) {
            norm_ram_led_fields(im)?;
            out = Some(Value::Object(im.clone()));
        }
    }
    if let Some(v) = out {
        return Ok(v);
    }
    let mut mm = Map::new();
    norm_ram_led_fields(&mut mm)?;
    Ok(Value::Object(mm))
}

fn default_aura_port(ch: i64) -> Value {
    let mut m = Map::new();
    m.insert("label".to_string(), Value::String(String::new()));
    m.insert("plug".to_string(), Value::String("none".to_string()));
    m.insert("leds".to_string(), Value::Number(Number::from(0)));
    m.insert("ch".to_string(), Value::Number(Number::from(ch)));
    m.insert("mode".to_string(), Value::String("Static".to_string()));
    m.insert("color".to_string(), Value::String("#ff0050".to_string()));
    m.insert("brightness".to_string(), Value::Number(Number::from(100)));
    m.insert("off".to_string(), Value::Bool(false));
    Value::Object(m)
}

fn default_aura_ports() -> Value {
    let mut m = Map::new();
    for (pid, ch) in PORT_ORDER {
        m.insert(pid.to_string(), default_aura_port(ch));
    }
    Value::Object(m)
}

fn default_aura_all() -> Value {
    let mut m = Map::new();
    m.insert("mode".to_string(), Value::String("Static".to_string()));
    m.insert("color".to_string(), Value::String("#ff0050".to_string()));
    m.insert("brightness".to_string(), Value::Number(Number::from(100)));
    Value::Object(m)
}

fn default_aura_temp() -> Value {
    let mut m = Map::new();
    m.insert(
        "colors".to_string(),
        Value::Array(vec![
            Value::String("#00a0ff".to_string()),
            Value::String("#00ff60".to_string()),
            Value::String("#ff0030".to_string()),
        ]),
    );
    m.insert(
        "t_low".to_string(),
        Value::Number(Number::from_f64(45.0).unwrap()),
    );
    m.insert(
        "t_high".to_string(),
        Value::Number(Number::from_f64(80.0).unwrap()),
    );
    m.insert(
        "interval".to_string(),
        Value::Number(Number::from_f64(1.0).unwrap()),
    );
    m.insert(
        "smooth".to_string(),
        Value::Number(Number::from_f64(0.35).unwrap()),
    );
    m.insert("source".to_string(), Value::String("cpu".to_string()));
    m.insert("alarm_flash".to_string(), Value::Bool(true));
    Value::Object(m)
}

/// `aura_mb.fill_cfg` tren map m (mb_led) - chi phan ma ene_dram can.
fn aura_fill(m: &mut Map<String, Value>) -> Result<(), Error> {
    if !m.contains_key("panel") {
        m.insert("panel".to_string(), Value::String("lcd".to_string()));
    }
    if !m.contains_key("sync") {
        m.insert("sync".to_string(), Value::Bool(false));
    }
    if !m.contains_key("hide_empty") {
        m.insert("hide_empty".to_string(), Value::Bool(false));
    }
    if !m.contains_key("sel") {
        m.insert("sel".to_string(), Value::String("g1".to_string()));
    }
    if !m.contains_key("all") {
        m.insert("all".to_string(), default_aura_all());
    }
    if !m.contains_key("ports") {
        m.insert("ports".to_string(), default_aura_ports());
    }
    if !m.contains_key("temp") {
        m.insert("temp".to_string(), default_aura_temp());
    }

    // all
    {
        let all_val = m.get_mut("all").ok_or_else(|| e("AttributeError"))?;
        let all_map = match all_val {
            Value::Object(mm) if !is_special_obj(mm) => mm,
            _ => return Err(e("AttributeError")),
        };
        if let Value::Object(def) = default_aura_all() {
            for (k, v) in def {
                if !all_map.contains_key(&k) {
                    all_map.insert(k, v);
                }
            }
        }
    }

    // ports
    {
        let ports_val = m.get_mut("ports").ok_or_else(|| e("AttributeError"))?;
        let ports_map = match ports_val {
            Value::Object(mm) if !is_special_obj(mm) => mm,
            _ => return Err(e("AttributeError")),
        };
        for (pid, ch) in PORT_ORDER {
            if !ports_map.contains_key(pid) {
                ports_map.insert(pid.to_string(), default_aura_port(ch));
            }
            let p = ports_map.get_mut(pid).ok_or_else(|| e("KeyError"))?;
            let pm = match p {
                Value::Object(mm) if !is_special_obj(mm) => mm,
                _ => return Err(e("AttributeError")),
            };
            if let Value::Object(def) = default_aura_port(ch) {
                for (k, v) in def {
                    if !pm.contains_key(&k) {
                        pm.insert(k, v);
                    }
                }
            }
        }
    }

    // temp
    {
        let temp_val = m.get_mut("temp").ok_or_else(|| e("AttributeError"))?;
        let temp_map = match temp_val {
            Value::Object(mm) if !is_special_obj(mm) => mm,
            _ => return Err(e("AttributeError")),
        };
        if let Value::Object(def) = default_aura_temp() {
            for (k, v) in def {
                if !temp_map.contains_key(&k) {
                    temp_map.insert(k, v);
                }
            }
        }
        let src_str = match temp_map.get("source") {
            None => "cpu".to_string(),
            Some(v) => {
                let pv = decode(v);
                if truthy(&pv) {
                    py_str(&pv)
                } else {
                    "cpu".to_string()
                }
            }
        };
        let src = py_strip(&src_str).to_lowercase();
        let src = if matches!(src.as_str(), "cpu" | "gpu" | "water" | "max") {
            src
        } else {
            "cpu".to_string()
        };
        temp_map.insert("source".to_string(), Value::String(src));
        let alarm = temp_map
            .get("alarm_flash")
            .map(truthy_val)
            .unwrap_or(true);
        temp_map.insert("alarm_flash".to_string(), Value::Bool(alarm));
    }

    let sel_ok = match m.get("sel") {
        Some(v) => match decode(v) {
            Pv::Str(s) => matches!(s.as_str(), "g1" | "g2" | "g3" | "g4"),
            Pv::List(_) | Pv::Dict(_) => return Err(e("TypeError")),
            _ => false,
        },
        None => false,
    };
    if !sel_ok {
        m.insert("sel".to_string(), Value::String("g1".to_string()));
    }
    Ok(())
}

struct Eff {
    mode: Value,
    color: Value,
    brightness: Value,
    off: bool,
}

fn aura_effective(m: &Map<String, Value>, pid: &str) -> Result<Eff, Error> {
    let ports = m
        .get("ports")
        .and_then(semantic_dict_ref)
        .ok_or_else(|| e("TypeError"))?;
    let p = ports
        .get(pid)
        .and_then(semantic_dict_ref)
        .ok_or_else(|| e("TypeError"))?;
    let sync = m.get("sync").map(truthy_val).unwrap_or(false);
    let src = if sync {
        m.get("all")
            .and_then(semantic_dict_ref)
            .ok_or_else(|| e("TypeError"))?
    } else {
        p
    };
    let mode = src.get("mode").cloned().ok_or_else(|| e("KeyError"))?;
    let color = src.get("color").cloned().ok_or_else(|| e("KeyError"))?;
    let brightness = src
        .get("brightness")
        .cloned()
        .ok_or_else(|| e("KeyError"))?;
    let off = p.get("off").map(truthy_val).unwrap_or(false);
    // Python: int(p.get("ch", PORT_BY_ID[pid]["ch"])) - default duoc tinh truoc.
    let ch_default = PORT_ORDER
        .iter()
        .find(|(id, _)| *id == pid)
        .map(|(_, c)| *c)
        .ok_or_else(|| e("KeyError"))?;
    let ch_pv = match p.get("ch") {
        Some(v) => decode(v),
        None => Pv::Int(ch_default as i128),
    };
    let _ch = py_int(&ch_pv)?;
    let leds_pv = match p.get("leds") {
        Some(v) => {
            let pv = decode(v);
            if truthy(&pv) {
                pv
            } else {
                Pv::Int(0)
            }
        }
        None => Pv::Int(0),
    };
    let _leds = py_int(&leds_pv)?;
    Ok(Eff {
        mode,
        color,
        brightness,
        off,
    })
}

fn make_state(effect: &str, rgb: (i64, i64, i64), brightness: i128) -> Value {
    let mut out = Map::new();
    out.insert("effect".to_string(), Value::String(effect.to_string()));
    out.insert(
        "color".to_string(),
        Value::Array(vec![num_i64(rgb.0), num_i64(rgb.1), num_i64(rgb.2)]),
    );
    out.insert("brightness".to_string(), numa(brightness));
    Value::Object(out)
}

pub fn main_led_state(mb_led: &Value, temp_color: &Value) -> Result<Value, Error> {
    let mut m: Map<String, Value> = match semantic_dict_ref(mb_led) {
        Some(mm) => mm.clone(),
        None => Map::new(),
    };
    aura_fill(&mut m)?;

    let sel = m
        .get("sel")
        .cloned()
        .unwrap_or_else(|| Value::String("g1".to_string()));
    let sel_str = match decode(&sel) {
        Pv::Str(s) => Some(s),
        _ => None,
    };
    let port_keys: Vec<String> = m
        .get("ports")
        .and_then(semantic_dict_ref)
        .map(|pm| pm.keys().cloned().collect())
        .unwrap_or_default();
    let mut order: Vec<String> = Vec::new();
    if let Some(s) = &sel_str {
        if port_keys.iter().any(|k| k == s) {
            order.push(s.clone());
        }
    }
    for k in &port_keys {
        let is_sel = sel_str.as_deref() == Some(k.as_str());
        if !is_sel {
            order.push(k.clone());
        }
    }

    let mut chosen: Option<Eff> = None;
    for pid in &order {
        let eff = aura_effective(&m, pid)?;
        if !eff.off {
            chosen = Some(eff);
            break;
        }
    }

    let chosen = match chosen {
        Some(c) => c,
        None => {
            let fallback = if !order.is_empty() {
                Some(aura_effective(&m, &order[0])?)
            } else {
                None
            };
            let color_val = match &fallback {
                Some(f) => f.color.clone(),
                None => Value::String("#ffffff".to_string()),
            };
            let brightness_val = match &fallback {
                Some(f) => f.brightness.clone(),
                None => Value::Number(Number::from(100)),
            };
            let br = clamp_int_pv(&decode(&brightness_val), 0, 100, 100)?;
            let rgb = hex2rgb_pv(&decode(&color_val));
            return Ok(make_state("off", rgb, br));
        }
    };

    let mode_pv = {
        let pv = decode(&chosen.mode);
        if truthy(&pv) {
            pv
        } else {
            Pv::Str(String::new())
        }
    };
    let mode = py_str(&mode_pv);
    let color_pv = decode(&chosen.color);
    let brightness = clamp_int_pv(&decode(&chosen.brightness), 0, 100, 100)?;

    if mode == TEMP_MODE || mode == PRISM_MODE {
        let tc_pv = decode(temp_color);
        let c_pv = if truthy(&tc_pv) {
            tc_pv
        } else {
            let cols_val = m
                .get("temp")
                .and_then(semantic_dict_ref)
                .and_then(|tm| tm.get("colors"))
                .cloned();
            let cols_pv = match cols_val {
                Some(v) => decode(&v),
                None => Pv::None,
            };
            if truthy(&cols_pv) {
                match cols_pv {
                    Pv::List(l) => {
                        if l.is_empty() {
                            Pv::Str("#ffffff".to_string())
                        } else {
                            l[0].clone()
                        }
                    }
                    Pv::Str(s) => match s.chars().next() {
                        Some(ch) => Pv::Str(ch.to_string()),
                        None => Pv::Str("#ffffff".to_string()),
                    },
                    Pv::Bytes(b) => match b.first() {
                        Some(x) => Pv::Int(*x as i128),
                        None => Pv::Str("#ffffff".to_string()),
                    },
                    Pv::Dict(d) => match d.first() {
                        Some((k, _)) => Pv::Str(k.clone()),
                        None => Pv::Str("#ffffff".to_string()),
                    },
                    _ => return Err(e("TypeError")),
                }
            } else {
                Pv::Str("#ffffff".to_string())
            }
        };
        let rgb = hex2rgb_pv(&c_pv);
        return Ok(make_state("static", rgb, brightness));
    }

    if matches!(mode.as_str(), "off" | "Off" | "OFF" | "Tắt" | "TAT") {
        let rgb = hex2rgb_pv(&color_pv);
        return Ok(make_state("off", rgb, brightness));
    }

    let eff = MAIN_TO_ENE
        .iter()
        .find(|(k, _)| *k == mode)
        .map(|(_, v)| *v)
        .unwrap_or("static");
    let rgb = hex2rgb_pv(&color_pv);
    Ok(make_state(eff, rgb, brightness))
}

pub fn resolve(cfg: &Value, temp_color: &Value) -> Result<Value, Error> {
    let cfg_pv = decode(cfg);
    let cfg_map: Option<&Map<String, Value>> = if !truthy(&cfg_pv) {
        None
    } else {
        match cfg_pv {
            Pv::Dict(_) => semantic_dict_ref(cfg),
            _ => {
                return Err(Error::new(
                    "AttributeError",
                    "object has no attribute 'get'",
                ))
            }
        }
    };

    let rl_raw = cfg_map
        .and_then(|m| m.get("ram_led"))
        .cloned()
        .unwrap_or(Value::Null);
    let rl = norm_ram_led_value(&rl_raw)?;
    let rl_map = rl.as_object().ok_or_else(|| e("AttributeError"))?;
    let enabled = rl_map
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let sync_mb = rl_map
        .get("sync_mb")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let effect = rl_map
        .get("effect")
        .cloned()
        .unwrap_or_else(|| Value::String("static".to_string()));
    let color_s = rl_map
        .get("color")
        .and_then(Value::as_str)
        .unwrap_or("#ff0050");
    let rgb = hex2rgb_pv(&Pv::Str(color_s.to_string()));
    let brightness = rl_map
        .get("brightness")
        .cloned()
        .unwrap_or_else(|| Value::Number(Number::from(100)));
    let speed = rl_map
        .get("speed")
        .cloned()
        .unwrap_or_else(|| Value::Number(Number::from(2)));

    let mut out = Map::new();
    out.insert("enabled".to_string(), Value::Bool(enabled));
    out.insert("effect".to_string(), effect);
    out.insert(
        "color".to_string(),
        Value::Array(vec![num_i64(rgb.0), num_i64(rgb.1), num_i64(rgb.2)]),
    );
    out.insert("brightness".to_string(), brightness);
    out.insert("speed".to_string(), speed);

    if enabled && sync_mb {
        let mb_raw = cfg_map
            .and_then(|m| m.get("mb_led"))
            .cloned()
            .unwrap_or(Value::Null);
        let st = main_led_state(&mb_raw, temp_color)?;
        if let Some(stm) = st.as_object() {
            if let Some(v) = stm.get("effect") {
                out.insert("effect".to_string(), v.clone());
            }
            if let Some(v) = stm.get("color") {
                out.insert("color".to_string(), v.clone());
            }
            if let Some(v) = stm.get("brightness") {
                out.insert("brightness".to_string(), v.clone());
            }
        }
    }
    Ok(Value::Object(out))
}

fn norm_colors_triples(
    colors_pv: &Pv,
    brightness_pv: &Pv,
) -> Result<Vec<(i64, i64, i64)>, Error> {
    let mut src: Vec<Vec<f64>> = Vec::new();

    match colors_pv {
        Pv::None => src.push(vec![255.0, 255.0, 255.0]),
        Pv::Str(s) => {
            let rgb = hex2rgb_pv(&Pv::Str(s.clone()));
            src.push(vec![rgb.0 as f64, rgb.1 as f64, rgb.2 as f64]);
        }
        Pv::List(l) if l.len() == 3 && l.iter().all(is_num) => {
            src.push(l.iter().map(num_to_f64).collect());
        }
        other => {
            let items: Vec<Pv> = match other {
                Pv::List(l) => l.clone(),
                Pv::Dict(d) => d.iter().map(|(k, _)| Pv::Str(k.clone())).collect(),
                Pv::Bytes(b) => b.iter().map(|x| Pv::Int(*x as i128)).collect(),
                _ => return Err(e("TypeError")),
            };
            for c in items {
                if let Pv::Str(s) = &c {
                    let rgb = hex2rgb_pv(&Pv::Str(s.clone()));
                    src.push(vec![rgb.0 as f64, rgb.1 as f64, rgb.2 as f64]);
                    continue;
                }
                let seq: Option<Vec<Pv>> = match &c {
                    Pv::List(l) => Some(l.iter().take(3).cloned().collect()),
                    Pv::Bytes(b) => Some(
                        b.iter()
                            .take(3)
                            .map(|x| Pv::Int(*x as i128))
                            .collect(),
                    ),
                    Pv::Str(_) => Some(
                        c_str_chars_3(match &c {
                            Pv::Str(s) => s,
                            _ => "",
                        }),
                    ),
                    _ => None,
                };
                let seq = match seq {
                    Some(s) => s,
                    None => continue,
                };
                let mut triple: Vec<f64> = Vec::new();
                let mut ok = true;
                for comp in seq {
                    match py_int(&comp) {
                        Ok(iv) => triple.push(iv as f64),
                        Err(_) => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok {
                    src.push(triple);
                }
            }
            if src.is_empty() {
                src.push(vec![255.0, 255.0, 255.0]);
            }
        }
    }

    let b = py_int(brightness_pv)?;
    let clamped = max(0i128, min(100i128, b));
    let k = clamped as f64 / 100.0;

    let mut out = Vec::new();
    for triple in src {
        if triple.len() != 3 {
            return Err(Error::new("ValueError", "not enough values to unpack"));
        }
        let mut rgb = [0i64; 3];
        for idx in 0..3 {
            let prod = triple[idx] * k;
            let r = round(prod);
            if r.is_nan() {
                return Err(Error::new(
                    "ValueError",
                    "cannot convert float NaN to integer",
                ));
            }
            if r.is_infinite() {
                return Err(Error::new(
                    "OverflowError",
                    "cannot convert float infinity to integer",
                ));
            }
            let c = max(0i128, min(255i128, r as i128));
            rgb[idx] = c as i64;
        }
        out.push((rgb[0], rgb[1], rgb[2]));
    }
    Ok(out)
}

fn c_str_chars_3(s: &str) -> Vec<Pv> {
    s.chars().take(3).map(|c| Pv::Str(c.to_string())).collect()
}

pub fn _norm_colors(colors: &Value, brightness: &Value) -> Result<Value, Error> {
    let triples = norm_colors_triples(&decode(colors), &decode(brightness))?;
    Ok(Value::Array(
        triples
            .into_iter()
            .map(|(r, g, b)| Value::Array(vec![num_i64(r), num_i64(g), num_i64(b)]))
            .collect(),
    ))
}

pub fn hex2rgb(h: &Value) -> Value {
    let rgb = hex2rgb_pv(&decode(h));
    Value::Array(vec![num_i64(rgb.0), num_i64(rgb.1), num_i64(rgb.2)])
}

pub fn rgb2hex(rgb: &Value) -> Result<Value, Error> {
    let p = decode(rgb);
    let items: Vec<Pv> = match p {
        Pv::List(l) => l.into_iter().take(3).collect(),
        Pv::Str(s) => s
            .chars()
            .take(3)
            .map(|c| Pv::Str(c.to_string()))
            .collect(),
        Pv::Bytes(b) => b
            .into_iter()
            .take(3)
            .map(|x| Pv::Int(x as i128))
            .collect(),
        Pv::Dict(_) => {
            return Err(Error::new(
                "KeyError",
                "slice(None, 3, None)",
            ))
        }
        _ => return Err(e("TypeError")),
    };
    let mut vals: Vec<i128> = Vec::new();
    for it in &items {
        vals.push(py_int(it)?);
    }
    if vals.len() < 3 {
        return Err(Error::new(
            "IndexError",
            "Replacement index out of range",
        ));
    }
    let mut s = String::from("#");
    for v in vals.iter().take(3) {
        let c = max(0i128, min(255i128, *v));
        s.push_str(&format!("{:02x}", c));
    }
    Ok(Value::String(s))
}

pub fn _clamp_int(v: &Value, lo: &Value, hi: &Value, default: &Value) -> Result<Value, Error> {
    let result = (|| -> Result<i128, Error> {
        let lo_i = py_int(&decode(lo))?;
        let hi_i = py_int(&decode(hi))?;
        let p = decode(v);
        let f = py_float(&p)?;
        let r = round(f);
        if r.is_nan() {
            return Err(e("ValueError"));
        }
        if r.is_infinite() {
            return Err(Error::new(
                "OverflowError",
                "cannot convert float infinity to integer",
            ));
        }
        let vi = r as i128;
        Ok(max(lo_i, min(hi_i, vi)))
    })();
    match result {
        Ok(x) => Ok(numa(x)),
        Err(err) => {
            if err.kind == "TypeError" || err.kind == "ValueError" {
                Ok(default.clone())
            } else {
                Err(err)
            }
        }
    }
}

fn int_mod_65536(p: &Pv) -> Result<i128, Error> {
    match p {
        Pv::Bool(b) => Ok(if *b { 1 } else { 0 }),
        Pv::Int(i) => Ok(((i % 65536) + 65536) % 65536),
        Pv::Float(x) => {
            if x.is_nan() {
                return Err(e("ValueError"));
            }
            if x.is_infinite() {
                return Err(Error::new(
                    "OverflowError",
                    "cannot convert float infinity to integer",
                ));
            }
            let t = x.trunc();
            let r = t % 65536.0;
            let r = if r < 0.0 { r + 65536.0 } else { r };
            Ok(r as i128)
        }
        Pv::Str(s) => {
            let v = py_int_parse(s)?;
            Ok(((v % 65536) + 65536) % 65536)
        }
        Pv::Bytes(b) => {
            let v = py_int_bytes(b)?;
            Ok(((v % 65536) + 65536) % 65536)
        }
        _ => Err(e("TypeError")),
    }
}

fn swap16(reg: i128) -> i64 {
    let r = (reg & 0xFFFF) as i64;
    ((r << 8) & 0xFF00) | ((r >> 8) & 0xFF)
}

pub fn _swap_reg(reg: &Value) -> Result<i64, Error> {
    let p = decode(reg);
    let v = int_mod_65536(&p)?;
    Ok(swap16(v))
}

fn bytes_from_pv(p: &Pv) -> Result<Vec<u8>, Error> {
    match p {
        Pv::Bytes(b) => Ok(b.clone()),
        Pv::Bool(b) => Ok(if *b { vec![0] } else { vec![] }),
        Pv::Int(n) => {
            if *n < 0 {
                Err(e("ValueError"))
            } else if *n > 1_000_000 {
                Err(e("MemoryError"))
            } else {
                Ok(vec![0u8; *n as usize])
            }
        }
        Pv::List(l) => {
            let mut out = Vec::new();
            for it in l {
                match it {
                    Pv::Bool(b) => out.push(if *b { 1 } else { 0 }),
                    Pv::Int(n) => {
                        if *n < 0 || *n > 255 {
                            return Err(e("ValueError"));
                        }
                        out.push(*n as u8);
                    }
                    _ => return Err(e("TypeError")),
                }
            }
            Ok(out)
        }
        Pv::Dict(d) => {
            if d.is_empty() {
                Ok(vec![])
            } else {
                Err(e("TypeError"))
            }
        }
        _ => Err(e("TypeError")),
    }
}

pub fn _decode_name(raw: &Value) -> Result<String, Error> {
    let p = decode(raw);
    let mut bytes = bytes_from_pv(&p)?;
    if let Some(pos) = bytes.iter().position(|&b| b == 0) {
        bytes.truncate(pos);
    }
    if let Some(pos) = bytes.iter().position(|&b| b == 0xFF) {
        bytes.truncate(pos);
    }
    let mut s = String::new();
    for b in bytes {
        if b < 0x80 {
            s.push(b as char);
        } else {
            s.push('\u{FFFD}');
        }
    }
    Ok(py_strip(&s).to_string())
}

#[derive(Debug, Clone)]
struct Dev {
    addr: i128,
    leds: i128,
    bus_port: i128,
    verified: bool,
}

fn parse_devices(v: &Value) -> Result<Vec<Dev>, Error> {
    let pv = decode(v);
    let items = match pv {
        Pv::List(l) => l,
        Pv::Dict(d) => d.into_iter().map(|(k, _)| Pv::Str(k)).collect(),
        Pv::Str(s) => s.chars().map(|c| Pv::Str(c.to_string())).collect(),
        _ => return Err(e("TypeError")),
    };
    let mut out = Vec::new();
    for item in items {
        let d = match item {
            Pv::Dict(d) => d,
            _ => return Err(e("AttributeError")),
        };
        let bp_pv = dict_get(&d, "bus_port").cloned().unwrap_or(Pv::Int(0));
        let bus_port = py_int(&bp_pv)?;
        let addr_pv = dict_get(&d, "addr")
            .cloned()
            .ok_or_else(|| e("KeyError"))?;
        let addr = py_int(&addr_pv)?;
        let leds_pv = dict_get(&d, "leds").cloned().unwrap_or(Pv::Int(8));
        let leds = py_int(&leds_pv)?;
        let verified_pv = dict_get(&d, "verified").cloned().unwrap_or(Pv::Bool(true));
        let verified = truthy(&verified_pv);
        out.push(Dev {
            addr,
            leds,
            bus_port,
            verified,
        });
    }
    Ok(out)
}

fn write_reg(
    out: &mut Vec<Value>,
    dev: &Dev,
    reg: i128,
    value: &Pv,
) -> Result<(), Error> {
    if !(PROBE_MIN <= dev.addr && dev.addr <= PROBE_MAX) {
        return Err(e("EneError"));
    }
    if !HW_WRITE_ADDRS.contains(&dev.addr) {
        return Err(e("EneError"));
    }
    if !dev.verified {
        return Err(e("EneError"));
    }
    let val = py_int(value)?;
    if !(0 <= val && val <= 0xFF) {
        return Err(e("EneError"));
    }
    if (reg & 0xFFFF) == REG_APPLY as i128 && val == 0xAA {
        return Err(Error::new(
            "EneError",
            "Tu choi ghi 0xAA vao 0x80A0 (lenh ghi flash).",
        ));
    }
    out.push(Value::Array(vec![
        numa(dev.addr),
        numa(reg & 0xFFFF),
        numa(val),
    ]));
    Ok(())
}

fn unpack3(item: &Pv) -> Result<(Pv, Pv, Pv), Error> {
    match item {
        Pv::List(l) => {
            if l.len() != 3 {
                return Err(e("ValueError"));
            }
            Ok((l[0].clone(), l[1].clone(), l[2].clone()))
        }
        Pv::Str(s) => {
            let chars: Vec<char> = s.chars().collect();
            if chars.len() != 3 {
                return Err(e("ValueError"));
            }
            Ok((
                Pv::Str(chars[0].to_string()),
                Pv::Str(chars[1].to_string()),
                Pv::Str(chars[2].to_string()),
            ))
        }
        Pv::Bytes(b) => {
            if b.len() != 3 {
                return Err(e("ValueError"));
            }
            Ok((
                Pv::Int(b[0] as i128),
                Pv::Int(b[1] as i128),
                Pv::Int(b[2] as i128),
            ))
        }
        Pv::Dict(d) => {
            if d.len() != 3 {
                return Err(e("ValueError"));
            }
            Ok((
                Pv::Str(d[0].0.clone()),
                Pv::Str(d[1].0.clone()),
                Pv::Str(d[2].0.clone()),
            ))
        }
        _ => Err(e("TypeError")),
    }
}

fn write_rgb(
    out: &mut Vec<Value>,
    dev: &Dev,
    base: i128,
    colors: &[Pv],
    leds: i128,
) -> Result<(), Error> {
    if colors.is_empty() {
        return Ok(());
    }
    let mut i = 0i128;
    while i < leds {
        let item = &colors[(i % colors.len() as i128) as usize];
        let (r, g, b) = unpack3(item)?;
        let off = base + 3 * i;
        write_reg(out, dev, off, &r)?;
        write_reg(out, dev, off + 1, &b)?;
        write_reg(out, dev, off + 2, &g)?;
        i += 1;
    }
    Ok(())
}

fn effect_code(p: &Pv) -> Result<i128, Error> {
    let key = py_strip(&py_str(p)).to_lowercase();
    EFFECT_CODES
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, c)| *c)
        .ok_or_else(|| e("EneError"))
}

pub fn apply(
    devices: &Value,
    effect: &Value,
    colors: &Value,
    speed: &Value,
    brightness: &Value,
) -> Result<Value, Error> {
    let devs = parse_devices(devices)?;
    if devs.is_empty() {
        return Err(e("EneError"));
    }
    let code = effect_code(&decode(effect))?;
    let speed_v = clamp_int_pv(&decode(speed), 0, 4, 2)?;
    let bright_v = clamp_int_pv(&decode(brightness), 0, 100, 100)?;
    let triples = norm_colors_triples(&decode(colors), &Pv::Int(bright_v))?;
    let rgb: Vec<Pv> = triples
        .into_iter()
        .map(|(r, g, b)| {
            Pv::List(vec![
                Pv::Int(r as i128),
                Pv::Int(g as i128),
                Pv::Int(b as i128),
            ])
        })
        .collect();

    let mut out: Vec<Value> = Vec::new();
    for dev in &devs {
        write_rgb(&mut out, dev, REG_EFFECT_COLORS as i128, &rgb, dev.leds)?;
        write_reg(&mut out, dev, REG_DIRECT as i128, &Pv::Int(0))?;
        write_reg(&mut out, dev, REG_MODE as i128, &Pv::Int(code))?;
        write_reg(&mut out, dev, REG_SPEED as i128, &Pv::Int(speed_v))?;
        write_reg(
            &mut out,
            dev,
            REG_APPLY as i128,
            &Pv::Int(APPLY_VALUE as i128),
        )?;
    }
    Ok(Value::Array(out))
}

pub fn off(devices: &Value) -> Result<Value, Error> {
    let devs = parse_devices(devices)?;
    if devs.is_empty() {
        return Err(e("EneError"));
    }
    let mut out: Vec<Value> = Vec::new();
    for dev in &devs {
        write_reg(&mut out, dev, REG_DIRECT as i128, &Pv::Int(0))?;
        write_reg(&mut out, dev, REG_MODE as i128, &Pv::Int(0))?;
        write_reg(
            &mut out,
            dev,
            REG_APPLY as i128,
            &Pv::Int(APPLY_VALUE as i128),
        )?;
    }
    Ok(Value::Array(out))
}

fn list_from_pv(p: &Pv) -> Result<Vec<Pv>, Error> {
    match p {
        Pv::List(l) => Ok(l.clone()),
        Pv::Str(s) => Ok(s.chars().map(|c| Pv::Str(c.to_string())).collect()),
        Pv::Dict(d) => Ok(d.iter().map(|(k, _)| Pv::Str(k.clone())).collect()),
        Pv::Bytes(b) => Ok(b.iter().map(|x| Pv::Int(*x as i128)).collect()),
        _ => Err(e("TypeError")),
    }
}

pub fn restore(devices: &Value, states: &Value) -> Result<Value, Error> {
    let states_pv = decode(states);
    if !truthy(&states_pv) {
        return Ok(Value::Array(Vec::new()));
    }
    let devs = parse_devices(devices)?;
    if devs.is_empty() {
        return Err(e("EneError"));
    }
    let state_items: Vec<Pv> = match states_pv {
        Pv::List(l) => l,
        Pv::Dict(d) => d.into_iter().map(|(k, _)| Pv::Str(k)).collect(),
        Pv::Str(s) => s.chars().map(|c| Pv::Str(c.to_string())).collect(),
        Pv::Bytes(b) => b.into_iter().map(|x| Pv::Int(x as i128)).collect(),
        _ => return Err(e("TypeError")),
    };

    let mut out: Vec<Value> = Vec::new();
    for st in state_items {
        let d = match st {
            Pv::Dict(d) => d,
            _ => return Err(e("AttributeError")),
        };
        let bp_pv = dict_get(&d, "bus_port").cloned().unwrap_or(Pv::Int(0));
        let bus_port = py_int(&bp_pv)?;
        let addr_pv = dict_get(&d, "addr").cloned().unwrap_or(Pv::Int(-1));
        let addr = py_int(&addr_pv)?;
        let mut dev_idx: Option<usize> = None;
        for (i, dev) in devs.iter().enumerate() {
            if dev.bus_port == bus_port && dev.addr == addr {
                dev_idx = Some(i);
            }
        }
        let idx = match dev_idx {
            Some(i) => i,
            None => {
                let matches: Vec<usize> = devs
                    .iter()
                    .enumerate()
                    .filter(|(_, dev)| dev.addr == addr)
                    .map(|(i, _)| i)
                    .collect();
                if matches.len() != 1 {
                    return Err(e("EneError"));
                }
                matches[0]
            }
        };
        let dev = &devs[idx];
        let leds = dev.leds;

        let colors_raw = dict_get(&d, "colors").cloned().unwrap_or(Pv::None);
        let mut colors = if truthy(&colors_raw) {
            list_from_pv(&colors_raw)?
        } else {
            Vec::new()
        };
        if colors.is_empty() {
            colors.push(Pv::List(vec![Pv::Int(0), Pv::Int(0), Pv::Int(0)]));
        }
        write_rgb(&mut out, dev, REG_EFFECT_COLORS as i128, &colors, leds)?;

        if dict_get(&d, "direct_colors").is_some() {
            let dc_raw = dict_get(&d, "direct_colors").cloned().unwrap_or(Pv::None);
            let mut dc = if truthy(&dc_raw) {
                list_from_pv(&dc_raw)?
            } else {
                Vec::new()
            };
            if dc.is_empty() {
                dc.push(Pv::List(vec![Pv::Int(0), Pv::Int(0), Pv::Int(0)]));
            }
            write_rgb(&mut out, dev, REG_DIRECT_COLORS as i128, &dc, leds)?;
        }

        let direct_pv = dict_get(&d, "direct").cloned().unwrap_or(Pv::Int(0));
        write_reg(&mut out, dev, REG_DIRECT as i128, &direct_pv)?;
        let mode_pv = dict_get(&d, "mode")
            .cloned()
            .ok_or_else(|| e("KeyError"))?;
        write_reg(&mut out, dev, REG_MODE as i128, &mode_pv)?;
        let speed_pv = dict_get(&d, "speed")
            .cloned()
            .ok_or_else(|| e("KeyError"))?;
        write_reg(&mut out, dev, REG_SPEED as i128, &speed_pv)?;
        let dir_pv = dict_get(&d, "direction").cloned().unwrap_or(Pv::Int(0));
        write_reg(&mut out, dev, REG_DIRECTION as i128, &dir_pv)?;
        write_reg(
            &mut out,
            dev,
            REG_APPLY as i128,
            &Pv::Int(APPLY_VALUE as i128),
        )?;
    }
    Ok(Value::Array(out))
}

/// Chot chan dia chi ghi: chi 0x71 va 0x73 (khac biet co y so voi Python
/// 0x70..0x77). Ban than cac builder da ap dung chot nay trong `write_reg`.
pub fn check_hw_write_addr(addr: i64) -> Result<(), Error> {
    if HW_WRITE_ADDRS.contains(&(addr as i128)) {
        Ok(())
    } else {
        Err(Error::new(
            "EneError",
            format!("Tu choi ghi dia chi ngoai 0x71/0x73: 0x{:02X}", addr),
        ))
    }
}

fn arg(args: &[Value], i: usize) -> Result<&Value, Error> {
    args.get(i)
        .ok_or_else(|| Error::new("TypeError", format!("thieu tham so {i}")))
}

pub fn eval(name: &str, args: &mut [Value]) -> Result<Value, Error> {
    match name {
        "hex2rgb" => Ok(hex2rgb(arg(args, 0)?)),
        "rgb2hex" => rgb2hex(arg(args, 0)?),
        "_clamp_int" => _clamp_int(
            arg(args, 0)?,
            arg(args, 1)?,
            arg(args, 2)?,
            arg(args, 3)?,
        ),
        "_norm_ram_led" => {
            let m = args
                .get_mut(0)
                .ok_or_else(|| Error::new("TypeError", "thieu tham so 0"))?;
            _norm_ram_led(m)
        }
        "fill_cfg" => {
            let cfg = args
                .get_mut(0)
                .ok_or_else(|| Error::new("TypeError", "thieu tham so 0"))?;
            fill_cfg(cfg)
        }
        "main_led_state" => {
            let mb = arg(args, 0)?;
            let null = Value::Null;
            let tc = args.get(1).unwrap_or(&null);
            main_led_state(mb, tc)
        }
        "resolve" => {
            let cfg = arg(args, 0)?;
            let null = Value::Null;
            let tc = args.get(1).unwrap_or(&null);
            resolve(cfg, tc)
        }
        "_swap_reg" => {
            let r = _swap_reg(arg(args, 0)?)?;
            Ok(num_i64(r))
        }
        "_decode_name" => Ok(Value::String(_decode_name(arg(args, 0)?)?)),
        "_norm_colors" => _norm_colors(arg(args, 0)?, arg(args, 1)?),
        "apply" => {
            let devices = arg(args, 0)?;
            let effect = arg(args, 1)?;
            let colors = arg(args, 2)?;
            let speed_owned = args.get(3).cloned().unwrap_or_else(|| Value::from(2));
            let bright_owned = args.get(4).cloned().unwrap_or_else(|| Value::from(100));
            apply(devices, effect, colors, &speed_owned, &bright_owned)
        }
        "off" => off(arg(args, 0)?),
        "restore" => restore(arg(args, 0)?, arg(args, 1)?),
        _ => Err(Error::new(
            "AttributeError",
            format!("khong co ham ram_led.{name}"),
        )),
    }
}
