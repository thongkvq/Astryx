//! LED main (ASUS Aura USB) - port cua aura_mb.py.

use crate::py;
use serde_json::{Map, Number, Value};

#[derive(Debug, Clone)]
pub struct Error {
    pub kind: &'static str,
    pub msg: String,
}

impl Error {
    pub fn new(kind: &'static str, msg: impl Into<String>) -> Self {
        Error { kind, msg: msg.into() }
    }
}

type R<T> = Result<T, Error>;

fn err<T>(kind: &'static str, msg: impl Into<String>) -> R<T> {
    Err(Error::new(kind, msg))
}

/// Gia tri Python rut gon: phan biet int/float/bool/str/bytes/list/dict.
#[derive(Debug, Clone)]
pub enum Val {
    None,
    Bool(bool),
    Int(i128),
    Float(f64),
    Str(String),
    Bytes(Vec<u8>),
    List(Vec<Val>),
    Dict(Vec<(String, Val)>),
}

// ============================================================ hang so =======

pub const LEDS_PER_PACKET: usize = 20;
pub const TEMP_MODE: &str = "Theo nhiệt độ";
pub const PRISM_MODE: &str = "Lăng kính (Astral)";
pub const MODE_OFF: u8 = 0x00;
pub const MODE_DIRECT: u8 = 0xFF;
pub const WATER_TEMP_MAX_AGE: f64 = 10.0;
pub const PRISM_PERIOD: f64 = 4.0;
pub const PRISM_FPS: i64 = 20;
pub const PRISM_LEDS_MIN: i64 = 60;
pub const TEMP_SOURCES: [&str; 4] = ["cpu", "gpu", "water", "max"];

pub static PRISM_COLORS: [&str; 3] = ["#ff0a2b", "#8a2be2", "#00b4ff"];
pub static WATER_COLORS: [&str; 3] = ["#3fb6e8", "#ff9a1f", "#ff0a2b"];

/// (ten hien thi, ma Aura, co dung mau)
pub static EFFECTS: [(&str, Option<u8>, bool); 11] = [
    ("Static", Some(0x01), true),
    ("Breathing", Some(0x02), true),
    ("Flash", Some(0x03), true),
    ("Color Cycle", Some(0x04), false),
    ("Rainbow", Some(0x05), false),
    ("Wave", Some(0x0B), false),
    ("Chase", Some(0x09), true),
    ("Chase Fade", Some(0x07), true),
    ("Nhấp nháy", Some(0x0D), true),
    (TEMP_MODE, None, true),
    (PRISM_MODE, None, false),
];

pub static EFFECT_CODE: [(&str, u8); 9] = [
    ("Static", 0x01),
    ("Breathing", 0x02),
    ("Flash", 0x03),
    ("Color Cycle", 0x04),
    ("Rainbow", 0x05),
    ("Wave", 0x0B),
    ("Chase", 0x09),
    ("Chase Fade", 0x07),
    ("Nhấp nháy", 0x0D),
];

pub static EFFECT_COLOR: [(&str, bool); 11] = [
    ("Static", true),
    ("Breathing", true),
    ("Flash", true),
    ("Color Cycle", false),
    ("Rainbow", false),
    ("Wave", false),
    ("Chase", true),
    ("Chase Fade", true),
    ("Nhấp nháy", true),
    (TEMP_MODE, true),
    (PRISM_MODE, false),
];

pub static AULA3_EFFECT: [(i64, i64); 5] = [(0, 2), (1, 2), (2, 3), (3, 4), (4, 5)];

#[derive(Debug, Clone, Copy)]
pub struct TempDefault {
    pub source: &'static str,
    pub t_low: f64,
    pub t_high: f64,
    pub colors: [&'static str; 3],
}

pub static LED_TEMP_DEFAULTS: [TempDefault; 4] = [
    TempDefault { source: "cpu", t_low: 45.0, t_high: 80.0, colors: ["#00a0ff", "#00ff60", "#ff0030"] },
    TempDefault { source: "gpu", t_low: 40.0, t_high: 80.0, colors: ["#00a0ff", "#00ff60", "#ff0030"] },
    TempDefault { source: "max", t_low: 45.0, t_high: 85.0, colors: ["#00a0ff", "#00ff60", "#ff0030"] },
    TempDefault { source: "water", t_low: 28.0, t_high: 40.0, colors: ["#3fb6e8", "#ff9a1f", "#ff0a2b"] },
];

#[derive(Debug, Clone, Copy)]
pub struct TempCfg {
    pub colors: [&'static str; 3],
    pub t_low: f64,
    pub t_high: f64,
    pub interval: f64,
    pub smooth: f64,
    pub source: &'static str,
    pub alarm_flash: bool,
}

pub static TEMP_DEFAULT: TempCfg = TempCfg {
    colors: ["#00a0ff", "#00ff60", "#ff0030"],
    t_low: 45.0,
    t_high: 80.0,
    interval: 1.0,
    smooth: 0.35,
    source: "cpu",
    alarm_flash: true,
};

#[derive(Debug, Clone, Copy)]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub mode: &'static str,
    pub color: Option<&'static str>,
    pub swatch: &'static [&'static str],
}

const STRIX_SWATCH: [&str; 1] = ["#ff0a2b"];
const STATIC_SWATCH: [&str; 1] = ["#ff0a2b"];
const GLACIAL_SWATCH: [&str; 1] = ["#cfefff"];
const BREATH_SWATCH: [&str; 1] = ["#3fb6e8"];

pub static LED_PRESETS: [Preset; 6] = [
    Preset { id: "rog_strix", name: "ROG Strix", desc: "Đỏ thở", mode: "Breathing", color: Some("#ff0a2b"), swatch: &STRIX_SWATCH },
    Preset { id: "rog_strix_static", name: "ROG Strix tĩnh", desc: "Đỏ tĩnh", mode: "Static", color: Some("#ff0a2b"), swatch: &STATIC_SWATCH },
    Preset { id: "rog_glacial", name: "ROG Glacial", desc: "Trắng băng", mode: "Static", color: Some("#cfefff"), swatch: &GLACIAL_SWATCH },
    Preset { id: "rog_glacial_breath", name: "Glacial thở", desc: "Xanh băng thở", mode: "Breathing", color: Some("#3fb6e8"), swatch: &BREATH_SWATCH },
    Preset { id: "rog_astral", name: "ROG Astral", desc: "Lăng kính chạy dọc dải", mode: PRISM_MODE, color: None, swatch: &PRISM_COLORS },
    Preset { id: "water_temp", name: "Theo nhiệt nước", desc: "Gradient theo nhiệt nước", mode: TEMP_MODE, color: None, swatch: &WATER_COLORS },
];

#[derive(Debug, Clone, Copy)]
pub struct Port {
    pub id: &'static str,
    pub ch: i64,
    pub where_: &'static str,
    pub tech: &'static str,
    pub pos: (i64, i64),
    pub side: &'static str,
    pub dx: Option<i64>,
    pub group: &'static str,
}

pub static PORTS: [Port; 4] = [
    Port { id: "g1", ch: 0, where_: "Cạnh phải · kênh 1", tech: "Cổng ARGB 6-pin · kênh 1", pos: (616, 121), side: "right", dx: None, group: "ADD_GEN2_12" },
    Port { id: "g2", ch: 1, where_: "Cạnh phải · kênh 2", tech: "Cổng ARGB 6-pin · kênh 2", pos: (616, 121), side: "right", dx: None, group: "ADD_GEN2_12" },
    Port { id: "g3", ch: 2, where_: "Cạnh dưới · phải", tech: "Cổng ARGB 3-pin · bên phải", pos: (227, 688), side: "bottom", dx: Some(100), group: "ADD_GEN2_3" },
    Port { id: "g4", ch: 3, where_: "Cạnh dưới · trái", tech: "Cổng ARGB 3-pin · bên trái", pos: (191, 688), side: "bottom", dx: Some(-100), group: "ADD_GEN2_4" },
];

// ============================================================ ma hoa ========

fn from_json(v: &Value) -> R<Val> {
    match v {
        Value::Null => Ok(Val::None),
        Value::Bool(b) => Ok(Val::Bool(*b)),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(Val::Int(i as i128))
            } else if let Some(u) = n.as_u64() {
                Ok(Val::Int(u as i128))
            } else if let Some(f) = n.as_f64() {
                Ok(Val::Float(f))
            } else {
                err("ValueError", "so khong hop le")
            }
        }
        Value::String(s) => Ok(Val::Str(s.clone())),
        Value::Array(a) => {
            let mut out = Vec::with_capacity(a.len());
            for x in a {
                out.push(from_json(x)?);
            }
            Ok(Val::List(out))
        }
        Value::Object(o) => {
            if o.len() == 1 {
                if let Some(Value::String(s)) = o.get("$f") {
                    return match s.as_str() {
                        "nan" => Ok(Val::Float(f64::NAN)),
                        "inf" => Ok(Val::Float(f64::INFINITY)),
                        "-inf" => Ok(Val::Float(f64::NEG_INFINITY)),
                        "-0.0" => Ok(Val::Float(-0.0)),
                        _ => err("ValueError", "marker $f la"),
                    };
                }
                if let Some(Value::String(s)) = o.get("$b") {
                    return Ok(Val::Bytes(hex_decode(s)?));
                }
            }
            let mut out = Vec::with_capacity(o.len());
            for (k, x) in o {
                out.push((k.clone(), from_json(x)?));
            }
            Ok(Val::Dict(out))
        }
    }
}

fn hex_decode(s: &str) -> R<Vec<u8>> {
    let b = s.as_bytes();
    if b.len() % 2 != 0 {
        return err("ValueError", "hex le");
    }
    let mut out = Vec::with_capacity(b.len() / 2);
    let mut i = 0;
    while i < b.len() {
        let hi = (b[i] as char).to_digit(16);
        let lo = (b[i + 1] as char).to_digit(16);
        match (hi, lo) {
            (Some(h), Some(l)) => out.push((h * 16 + l) as u8),
            _ => return err("ValueError", "hex sai"),
        }
        i += 2;
    }
    Ok(out)
}

fn hex_encode(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        s.push_str(&format!("{x:02x}"));
    }
    s
}

fn to_json(v: &Val) -> R<Value> {
    match v {
        Val::None => Ok(Value::Null),
        Val::Bool(b) => Ok(Value::Bool(*b)),
        Val::Int(i) => {
            if *i >= 0 && *i <= u64::MAX as i128 {
                Ok(Value::Number(Number::from(*i as u64)))
            } else if *i >= i64::MIN as i128 && *i < 0 {
                Ok(Value::Number(Number::from(*i as i64)))
            } else {
                Ok(Value::Number(Number::from_f64(*i as f64).ok_or_else(|| Error::new("ValueError", "so"))?))
            }
        }
        Val::Float(f) => {
            if f.is_nan() {
                let mut m = Map::new();
                m.insert("$f".to_string(), Value::String("nan".to_string()));
                Ok(Value::Object(m))
            } else if f.is_infinite() {
                let mut m = Map::new();
                m.insert("$f".to_string(), Value::String(if *f > 0.0 { "inf" } else { "-inf" }.to_string()));
                Ok(Value::Object(m))
            } else if *f == 0.0 && f.is_sign_negative() {
                let mut m = Map::new();
                m.insert("$f".to_string(), Value::String("-0.0".to_string()));
                Ok(Value::Object(m))
            } else {
                Ok(Value::Number(Number::from_f64(*f).ok_or_else(|| Error::new("ValueError", "float"))?))
            }
        }
        Val::Str(s) => Ok(Value::String(s.clone())),
        Val::Bytes(b) => {
            let mut m = Map::new();
            m.insert("$b".to_string(), Value::String(hex_encode(b)));
            Ok(Value::Object(m))
        }
        Val::List(a) => {
            let mut out = Vec::with_capacity(a.len());
            for x in a {
                out.push(to_json(x)?);
            }
            Ok(Value::Array(out))
        }
        Val::Dict(d) => {
            let mut m = Map::new();
            for (k, x) in d {
                m.insert(k.clone(), to_json(x)?);
            }
            Ok(Value::Object(m))
        }
    }
}

// ============================================================ tien ich Python

fn truthy(v: &Val) -> bool {
    match v {
        Val::None => false,
        Val::Bool(b) => *b,
        Val::Int(i) => *i != 0,
        Val::Float(f) => *f != 0.0,
        Val::Str(s) => !s.is_empty(),
        Val::Bytes(b) => !b.is_empty(),
        Val::List(a) => !a.is_empty(),
        Val::Dict(d) => !d.is_empty(),
    }
}

fn intlike(v: &Val) -> Option<i128> {
    match v {
        Val::Bool(b) => Some(if *b { 1 } else { 0 }),
        Val::Int(i) => Some(*i),
        _ => None,
    }
}

fn f64_of(v: &Val) -> Option<f64> {
    match v {
        Val::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Val::Int(i) => Some(*i as f64),
        Val::Float(f) => Some(*f),
        _ => None,
    }
}

fn is_num(v: &Val) -> bool {
    matches!(v, Val::Bool(_) | Val::Int(_) | Val::Float(_))
}

fn py_eq(a: &Val, b: &Val) -> R<bool> {
    if is_num(a) && is_num(b) {
        if let (Some(x), Some(y)) = (intlike(a), intlike(b)) {
            return Ok(x == y);
        }
        let x = f64_of(a).unwrap();
        let y = f64_of(b).unwrap();
        return Ok(x == y);
    }
    match (a, b) {
        (Val::None, Val::None) => Ok(true),
        (Val::Str(x), Val::Str(y)) => Ok(x == y),
        (Val::Bytes(x), Val::Bytes(y)) => Ok(x == y),
        (Val::List(x), Val::List(y)) => {
            if x.len() != y.len() {
                return Ok(false);
            }
            for (p, q) in x.iter().zip(y.iter()) {
                if !py_eq(p, q)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        (Val::Dict(x), Val::Dict(y)) => {
            if x.len() != y.len() {
                return Ok(false);
            }
            for (k, v) in x {
                match y.iter().find(|(ky, _)| ky == k) {
                    Some((_, vy)) => {
                        if !py_eq(v, vy)? {
                            return Ok(false);
                        }
                    }
                    None => return Ok(false),
                }
            }
            Ok(true)
        }
        _ => Ok(false),
    }
}

fn py_lt(a: &Val, b: &Val) -> R<bool> {
    if is_num(a) && is_num(b) {
        if let (Some(x), Some(y)) = (intlike(a), intlike(b)) {
            return Ok(x < y);
        }
        let x = f64_of(a).unwrap();
        let y = f64_of(b).unwrap();
        return Ok(x < y);
    }
    if let (Val::Str(x), Val::Str(y)) = (a, b) {
        return Ok(x < y);
    }
    err("TypeError", "khong so sanh duoc")
}

fn py_le(a: &Val, b: &Val) -> R<bool> {
    if is_num(a) && is_num(b) {
        if let (Some(x), Some(y)) = (intlike(a), intlike(b)) {
            return Ok(x <= y);
        }
        let x = f64_of(a).unwrap();
        let y = f64_of(b).unwrap();
        return Ok(x <= y);
    }
    if let (Val::Str(x), Val::Str(y)) = (a, b) {
        return Ok(x <= y);
    }
    err("TypeError", "khong so sanh duoc")
}

fn py_gt(a: &Val, b: &Val) -> R<bool> {
    if is_num(a) && is_num(b) {
        if let (Some(x), Some(y)) = (intlike(a), intlike(b)) {
            return Ok(x > y);
        }
        let x = f64_of(a).unwrap();
        let y = f64_of(b).unwrap();
        return Ok(x > y);
    }
    if let (Val::Str(x), Val::Str(y)) = (a, b) {
        return Ok(x > y);
    }
    err("TypeError", "khong so sanh duoc")
}

fn parse_py_float(s: &str) -> R<f64> {
    let t = s.trim();
    if t.is_empty() {
        return err("ValueError", "float rong");
    }
    if t.contains('_') {
        let chars: Vec<char> = t.chars().collect();
        for (i, c) in chars.iter().enumerate() {
            if *c == '_' {
                let prev = if i > 0 { Some(chars[i - 1]) } else { None };
                let next = if i + 1 < chars.len() { Some(chars[i + 1]) } else { None };
                match (prev, next) {
                    (Some(p), Some(n)) if p.is_ascii_alphanumeric() && n.is_ascii_alphanumeric() => {}
                    _ => return err("ValueError", "underscore sai"),
                }
            }
        }
    }
    let cleaned: String = t.chars().filter(|c| *c != '_').collect();
    let low = cleaned.to_ascii_lowercase();
    match low.as_str() {
        "nan" | "+nan" | "-nan" => return Ok(f64::NAN),
        "inf" | "+inf" | "infinity" | "+infinity" => return Ok(f64::INFINITY),
        "-inf" | "-infinity" => return Ok(f64::NEG_INFINITY),
        _ => {}
    }
    match cleaned.parse::<f64>() {
        Ok(f) => Ok(f),
        Err(_) => err("ValueError", format!("float sai: {s}")),
    }
}

fn parse_py_int(s: &str, base: u32) -> R<Val> {
    let t = s.trim();
    if t.is_empty() {
        return err("ValueError", "int rong");
    }
    let chars: Vec<char> = t.chars().collect();
    let mut i = 0usize;
    let mut neg = false;
    if chars[i] == '+' || chars[i] == '-' {
        neg = chars[i] == '-';
        i += 1;
    }
    if i >= chars.len() {
        return err("ValueError", "int rong");
    }
    if base == 16 && i + 1 < chars.len() && chars[i] == '0' && (chars[i + 1] == 'x' || chars[i + 1] == 'X') {
        i += 2;
    }
    if i >= chars.len() {
        return err("ValueError", "int rong");
    }
    let mut acc: i128 = 0;
    let mut any = false;
    let mut prev_underscore = false;
    while i < chars.len() {
        let c = chars[i];
        if c == '_' {
            if !any || prev_underscore || i + 1 >= chars.len() {
                return err("ValueError", "underscore sai");
            }
            prev_underscore = true;
            i += 1;
            continue;
        }
        prev_underscore = false;
        let d = c.to_digit(base);
        match d {
            Some(dv) => {
                any = true;
                acc = match acc.checked_mul(base as i128).and_then(|x| x.checked_add(dv as i128)) {
                    Some(x) => x,
                    None => {
                        // so lon hon i128: giu dang float (gia mao int lon)
                        let f = parse_py_float(&cleaned_num(&chars))?;
                        return Ok(Val::Float(if neg { -f } else { f }));
                    }
                };
                i += 1;
            }
            None => return err("ValueError", "int sai"),
        }
    }
    if !any {
        return err("ValueError", "int rong");
    }
    Ok(Val::Int(if neg { -acc } else { acc }))
}

fn cleaned_num(chars: &[char]) -> String {
    chars.iter().filter(|c| **c != '_').collect()
}

fn py_int(v: &Val) -> R<Val> {
    match v {
        Val::Bool(b) => Ok(Val::Int(if *b { 1 } else { 0 })),
        Val::Int(i) => Ok(Val::Int(*i)),
        Val::Float(f) => {
            if f.is_nan() {
                return err("ValueError", "khong the chuyen NaN thanh int");
            }
            if f.is_infinite() {
                return err("OverflowError", "khong the chuyen inf thanh int");
            }
            let t = f.trunc();
            if t >= -170141183460469231731687303715884105728.0
                && t < 170141183460469231731687303715884105728.0
            {
                Ok(Val::Int(t as i128))
            } else {
                Ok(Val::Float(t))
            }
        }
        Val::Str(s) => parse_py_int(s, 10),
        _ => err("TypeError", "int() khong hop le"),
    }
}

fn py_to_f64(v: &Val) -> R<f64> {
    match v {
        Val::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Val::Int(i) => Ok(*i as f64),
        Val::Float(f) => Ok(*f),
        Val::Str(s) => parse_py_float(s),
        _ => err("TypeError", "float() khong hop le"),
    }
}

fn py_round(v: &Val) -> R<Val> {
    match v {
        Val::Bool(b) => Ok(Val::Int(if *b { 1 } else { 0 })),
        Val::Int(i) => Ok(Val::Int(*i)),
        Val::Float(f) => {
            if f.is_nan() {
                return err("ValueError", "khong the lam tron NaN");
            }
            if f.is_infinite() {
                return err("OverflowError", "khong the lam tron inf");
            }
            let r = py::round(*f);
            if r >= -170141183460469231731687303715884105728.0
                && r < 170141183460469231731687303715884105728.0
            {
                Ok(Val::Int(r as i128))
            } else {
                Ok(Val::Float(r))
            }
        }
        _ => err("TypeError", "round() khong hop le"),
    }
}

fn py_add(a: &Val, b: &Val) -> R<Val> {
    if is_num(a) && is_num(b) {
        if let (Some(x), Some(y)) = (intlike(a), intlike(b)) {
            if let Some(z) = x.checked_add(y) {
                return Ok(Val::Int(z));
            }
            return Ok(Val::Float(x as f64 + y as f64));
        }
        let x = f64_of(a).unwrap();
        let y = f64_of(b).unwrap();
        return Ok(Val::Float(x + y));
    }
    err("TypeError", "cong khong hop le")
}

fn py_sub(a: &Val, b: &Val) -> R<Val> {
    if is_num(a) && is_num(b) {
        if let (Some(x), Some(y)) = (intlike(a), intlike(b)) {
            if let Some(z) = x.checked_sub(y) {
                return Ok(Val::Int(z));
            }
            return Ok(Val::Float(x as f64 - y as f64));
        }
        let x = f64_of(a).unwrap();
        let y = f64_of(b).unwrap();
        return Ok(Val::Float(x - y));
    }
    err("TypeError", "tru khong hop le")
}

fn py_mul(a: &Val, b: &Val) -> R<Val> {
    if is_num(a) && is_num(b) {
        if let (Some(x), Some(y)) = (intlike(a), intlike(b)) {
            if let Some(z) = x.checked_mul(y) {
                return Ok(Val::Int(z));
            }
            return Ok(Val::Float(x as f64 * y as f64));
        }
        let x = f64_of(a).unwrap();
        let y = f64_of(b).unwrap();
        return Ok(Val::Float(x * y));
    }
    err("TypeError", "nhan khong hop le")
}

fn py_div(a: &Val, b: &Val) -> R<Val> {
    if is_num(a) && is_num(b) {
        let y = f64_of(b).unwrap();
        if y == 0.0 {
            return err("ZeroDivisionError", "chia cho 0");
        }
        let x = f64_of(a).unwrap();
        return Ok(Val::Float(x / y));
    }
    err("TypeError", "chia khong hop le")
}

fn py_mod_float(a: f64, b: f64) -> R<f64> {
    if b == 0.0 {
        return err("ZeroDivisionError", "modulo 0");
    }
    Ok(py::fmod(a, b))
}

fn py_contains(container: &Val, item: &Val) -> R<bool> {
    match container {
        Val::List(a) => {
            for x in a {
                if py_eq(x, item)? {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        Val::Dict(d) => {
            if matches!(item, Val::List(_) | Val::Dict(_)) {
                return err("TypeError", "unhashable");
            }
            if let Val::Str(s) = item {
                Ok(d.iter().any(|(k, _)| k == s))
            } else {
                Ok(false)
            }
        }
        Val::Str(s) => match item {
            Val::Str(sub) => Ok(s.contains(sub.as_str())),
            _ => err("TypeError", "in tren chuoi can chuoi"),
        },
        Val::Bytes(b) => {
            if let Some(i) = intlike(item) {
                Ok(b.iter().any(|x| *x as i128 == i))
            } else {
                err("TypeError", "in tren bytes can int")
            }
        }
        _ => err("TypeError", "khong iterable"),
    }
}

fn py_len(v: &Val) -> R<i128> {
    match v {
        Val::List(a) => Ok(a.len() as i128),
        Val::Dict(d) => Ok(d.len() as i128),
        Val::Str(s) => Ok(s.chars().count() as i128),
        Val::Bytes(b) => Ok(b.len() as i128),
        _ => err("TypeError", "khong co len"),
    }
}

fn slice_bounds(len: usize, start: Option<i64>, end: Option<i64>) -> (usize, usize) {
    let l = len as i64;
    let mut s = start.unwrap_or(0);
    if s < 0 {
        s += l;
    }
    if s < 0 {
        s = 0;
    }
    if s > l {
        s = l;
    }
    let mut e = end.unwrap_or(l);
    if e < 0 {
        e += l;
    }
    if e < 0 {
        e = 0;
    }
    if e > l {
        e = l;
    }
    if e < s {
        e = s;
    }
    (s as usize, e as usize)
}

fn py_slice(v: &Val, start: Option<i64>, end: Option<i64>) -> R<Val> {
    match v {
        Val::List(a) => {
            let (s, e) = slice_bounds(a.len(), start, end);
            Ok(Val::List(a[s..e].to_vec()))
        }
        Val::Str(st) => {
            let chars: Vec<char> = st.chars().collect();
            let (s, e) = slice_bounds(chars.len(), start, end);
            Ok(Val::Str(chars[s..e].iter().collect()))
        }
        Val::Bytes(b) => {
            let (s, e) = slice_bounds(b.len(), start, end);
            Ok(Val::Bytes(b[s..e].to_vec()))
        }
        Val::Dict(_) => err("KeyError", "slice khong co trong dict"),
        _ => err("TypeError", "khong subscriptable"),
    }
}

fn py_index(v: &Val, idx: i64) -> R<Val> {
    match v {
        Val::List(a) => {
            let l = a.len() as i64;
            let mut i = idx;
            if i < 0 {
                i += l;
            }
            if i < 0 || i >= l {
                return err("IndexError", "index ngoai pham vi");
            }
            Ok(a[i as usize].clone())
        }
        Val::Str(s) => {
            let chars: Vec<char> = s.chars().collect();
            let l = chars.len() as i64;
            let mut i = idx;
            if i < 0 {
                i += l;
            }
            if i < 0 || i >= l {
                return err("IndexError", "index ngoai pham vi");
            }
            Ok(Val::Str(chars[i as usize].to_string()))
        }
        Val::Bytes(b) => {
            let l = b.len() as i64;
            let mut i = idx;
            if i < 0 {
                i += l;
            }
            if i < 0 || i >= l {
                return err("IndexError", "index ngoai pham vi");
            }
            Ok(Val::Int(b[i as usize] as i128))
        }
        Val::Dict(_) => err("KeyError", "key khong co"),
        _ => err("TypeError", "khong subscriptable"),
    }
}

fn py_getitem(container: &Val, key: &Val) -> R<Val> {
    match container {
        Val::Dict(d) => {
            if matches!(key, Val::List(_) | Val::Dict(_)) {
                return err("TypeError", "unhashable");
            }
            if let Val::Str(s) = key {
                if let Some((_, v)) = d.iter().find(|(k, _)| k == s) {
                    return Ok(v.clone());
                }
            }
            err("KeyError", "key khong co")
        }
        Val::List(_) | Val::Str(_) | Val::Bytes(_) => {
            let Some(i) = intlike(key) else {
                return err("TypeError", "index phai la int");
            };
            let i = i as i64;
            py_index(container, i)
        }
        _ => err("TypeError", "khong subscriptable"),
    }
}

fn py_iter(v: &Val) -> R<Vec<Val>> {
    match v {
        Val::List(a) => Ok(a.clone()),
        Val::Str(s) => Ok(s.chars().map(|c| Val::Str(c.to_string())).collect()),
        Val::Dict(d) => Ok(d.iter().map(|(k, _)| Val::Str(k.clone())).collect()),
        Val::Bytes(b) => Ok(b.iter().map(|x| Val::Int(*x as i128)).collect()),
        _ => err("TypeError", "khong iterable"),
    }
}

fn py_to_list(v: &Val) -> R<Vec<Val>> {
    py_iter(v)
}

fn py_str(v: &Val) -> String {
    match v {
        Val::None => "None".to_string(),
        Val::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        Val::Int(i) => i.to_string(),
        Val::Float(f) => float_repr(*f),
        Val::Str(s) => s.clone(),
        Val::Bytes(b) => format!("b'{}'", hex_encode(b)),
        Val::List(a) => {
            let inner: Vec<String> = a.iter().map(|x| repr_val(x)).collect();
            format!("[{}]", inner.join(", "))
        }
        Val::Dict(d) => {
            let inner: Vec<String> = d
                .iter()
                .map(|(k, x)| format!("{}: {}", repr_str(k), repr_val(x)))
                .collect();
            format!("{{{}}}", inner.join(", "))
        }
    }
}

fn float_repr(f: f64) -> String {
    if f.is_nan() {
        return "nan".to_string();
    }
    if f.is_infinite() {
        return if f > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    if f == 0.0 {
        return if f.is_sign_negative() { "-0.0" } else { "0.0" }.to_string();
    }
    let mut s = format!("{f}");
    if !s.contains('.') && !s.contains('e') && !s.contains('E') {
        s.push_str(".0");
    }
    s
}

fn repr_str(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn repr_val(v: &Val) -> String {
    match v {
        Val::Str(s) => repr_str(s),
        _ => py_str(v),
    }
}

fn py_startswith(v: &Val, prefix: &str) -> R<bool> {
    match v {
        Val::Str(s) => Ok(s.starts_with(prefix)),
        _ => err("AttributeError", "khong co startswith"),
    }
}

fn min2(a: Val, b: &Val) -> R<Val> {
    if py_lt(b, &a)? {
        Ok(b.clone())
    } else {
        Ok(a)
    }
}

fn max2(a: Val, b: &Val) -> R<Val> {
    if py_gt(b, &a)? {
        Ok(b.clone())
    } else {
        Ok(a)
    }
}

fn to_intlike_i64(v: &Val) -> R<i64> {
    match v {
        Val::Bool(b) => Ok(if *b { 1 } else { 0 }),
        Val::Int(i) => {
            if *i < i64::MIN as i128 || *i > i64::MAX as i128 {
                err("OverflowError", "int qua lon")
            } else {
                Ok(*i as i64)
            }
        }
        _ => err("TypeError", "phai la int"),
    }
}

// ============================================================ ham thuan =====

fn dict_get<'a>(d: &'a [(String, Val)], key: &str) -> Option<&'a Val> {
    d.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn dict_insert(d: &mut Vec<(String, Val)>, key: &str, val: Val) {
    if let Some((_, v)) = d.iter_mut().find(|(k, _)| k == key) {
        *v = val;
    } else {
        d.push((key.to_string(), val));
    }
}

fn dict_insert_key(v: &mut Val, key: &str, val: Val) -> R<()> {
    match v {
        Val::Dict(d) => {
            dict_insert(d, key, val);
            Ok(())
        }
        _ => err("TypeError", "khong gan duoc item"),
    }
}

fn dict_get_method(v: &Val, key: &str) -> R<Option<Val>> {
    match v {
        Val::Dict(d) => Ok(dict_get(d, key).cloned()),
        _ => err("AttributeError", "khong co get"),
    }
}

fn dict_get_default(v: &Val, key: &str, default: Val) -> R<Val> {
    match v {
        Val::Dict(d) => Ok(dict_get(d, key).cloned().unwrap_or(default)),
        _ => err("AttributeError", "khong co get"),
    }
}

fn dict_getitem(v: &Val, key: &str) -> R<Val> {
    py_getitem(v, &Val::Str(key.to_string()))
}

fn dict_setdefault(v: &mut Val, key: &str, default: Val) -> R<Val> {
    match v {
        Val::Dict(d) => {
            if let Some((_, x)) = d.iter().find(|(k, _)| k == key) {
                Ok(x.clone())
            } else {
                d.push((key.to_string(), default.clone()));
                Ok(default)
            }
        }
        _ => err("AttributeError", "khong co setdefault"),
    }
}

pub fn effect_code_lookup(mode: &Val) -> R<u8> {
    if matches!(mode, Val::List(_) | Val::Dict(_)) {
        return err("TypeError", "unhashable");
    }
    if let Val::Str(s) = mode {
        if let Some((_, c)) = EFFECT_CODE.iter().find(|(k, _)| *k == s.as_str()) {
            return Ok(*c);
        }
    }
    Ok(0x01)
}

pub fn effect_color_lookup(mode: &Val) -> R<bool> {
    if matches!(mode, Val::List(_) | Val::Dict(_)) {
        return err("TypeError", "unhashable");
    }
    if let Val::Str(s) = mode {
        if let Some((_, b)) = EFFECT_COLOR.iter().find(|(k, _)| *k == s.as_str()) {
            return Ok(*b);
        }
    }
    Ok(true)
}

pub fn led_temp_defaults(source: &Val) -> R<Val> {
    let chosen = if truthy(source) { source.clone() } else { Val::Str("cpu".to_string()) };
    let src = py_str(&chosen).trim().to_lowercase();
    let d = LED_TEMP_DEFAULTS
        .iter()
        .find(|d| d.source == src)
        .unwrap_or(&LED_TEMP_DEFAULTS[0]);
    let colors = Val::List(d.colors.iter().map(|c| Val::Str((*c).to_string())).collect());
    Ok(Val::Dict(vec![
        ("ok".to_string(), Val::Bool(true)),
        ("t_low".to_string(), Val::Float(d.t_low)),
        ("t_high".to_string(), Val::Float(d.t_high)),
        ("colors".to_string(), colors),
    ]))
}

pub fn led_presets() -> Val {
    let mut presets = Vec::new();
    for p in LED_PRESETS.iter() {
        let swatch = Val::List(p.swatch.iter().map(|c| Val::Str((*c).to_string())).collect());
        presets.push(Val::Dict(vec![
            ("id".to_string(), Val::Str(p.id.to_string())),
            ("name".to_string(), Val::Str(p.name.to_string())),
            ("desc".to_string(), Val::Str(p.desc.to_string())),
            ("swatch".to_string(), swatch),
        ]));
    }
    Val::Dict(vec![
        ("ok".to_string(), Val::Bool(true)),
        ("presets".to_string(), Val::List(presets)),
    ])
}

pub fn fresh_water_temp(hist: &Val, now: &Val, max_age: &Val) -> R<Val> {
    // try: last = hist[-1] if hist else None; ts, val = float(last[0]), float(last[1])
    let step = || -> R<Option<(f64, f64)>> {
        if !truthy(hist) {
            return Ok(None);
        }
        let last = py_index(hist, -1)?;
        if matches!(last, Val::None) {
            return Ok(None);
        }
        let a = py_index(&last, 0)?;
        let ts = py_to_f64(&a)?;
        let b = py_index(&last, 1)?;
        let val = py_to_f64(&b)?;
        Ok(Some((ts, val)))
    };
    let pair = match step() {
        Ok(x) => x,
        Err(e) => match e.kind {
            "TypeError" | "ValueError" | "IndexError" | "KeyError" => None,
            _ => return Err(e),
        },
    };
    let Some((ts, val)) = pair else {
        return Ok(Val::None);
    };
    let now_f = match now {
        Val::None => {
            use std::time::{SystemTime, UNIX_EPOCH};
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0)
        }
        _ => py_to_f64(now)?,
    };
    if !val.is_finite() {
        return Ok(Val::None);
    }
    let max_f = py_to_f64(max_age)?;
    if (now_f - ts) > max_f {
        return Ok(Val::None);
    }
    Ok(Val::Float(val))
}

pub fn _lerp_rgb(a: &Val, b: &Val, k: &Val) -> R<Val> {
    let mut out = Vec::with_capacity(3);
    for i in 0..3i64 {
        let av = py_index(a, i)?;
        let bv = py_index(b, i)?;
        let av2 = py_index(a, i)?;
        let diff = py_sub(&bv, &av2)?;
        let prod = py_mul(&diff, k)?;
        let sum = py_add(&av, &prod)?;
        let rnd = py_round(&sum)?;
        let iv = py_int(&rnd)?;
        out.push(iv);
    }
    Ok(Val::List(out))
}

pub fn hex2rgb(h: &Val) -> R<Val> {
    let chosen = if truthy(h) { h.clone() } else { Val::Str("#ffffff".to_string()) };
    let hs = match chosen {
        Val::Str(s) => s,
        _ => return err("AttributeError", "khong co lstrip"),
    };
    let h2 = hs.trim_start_matches('#');
    let chars: Vec<char> = h2.chars().collect();
    let mut out = Vec::with_capacity(3);
    for i in [0usize, 2, 4] {
        let end = (i + 2).min(chars.len());
        if i > chars.len() {
            return Ok(Val::List(vec![Val::Int(255), Val::Int(255), Val::Int(255)]));
        }
        let sub: String = chars[i..end].iter().collect();
        match parse_py_int(&sub, 16) {
            Ok(v) => out.push(v),
            Err(_) => return Ok(Val::List(vec![Val::Int(255), Val::Int(255), Val::Int(255)])),
        }
    }
    Ok(Val::List(out))
}

pub fn scale(rgb: &Val, br: &Val) -> R<Val> {
    let bi = py_int(br)?;
    let hi = min2(Val::Int(100), &bi)?;
    let lo = max2(Val::Int(0), &hi)?;
    let kf = py_to_f64(&lo)? / 100.0;
    let mut out = Vec::new();
    for v in py_iter(rgb)? {
        let prod = py_mul(&v, &Val::Float(kf))?;
        let rnd = py_round(&prod)?;
        let iv = py_int(&rnd)?;
        out.push(iv);
    }
    Ok(Val::List(out))
}

pub fn gradient(t: &Val, lo: &Val, hi: &Val, colors: &Val) -> R<Val> {
    let cpart = py_slice(colors, Some(0), Some(3))?;
    let citems = py_iter(&cpart)?;
    let mut c: Vec<Val> = Vec::new();
    for x in &citems {
        c.push(hex2rgb(x)?);
    }
    let n = py_len(&cpart)?;
    while c.len() < 3 {
        c.push(Val::List(vec![Val::Int(255), Val::Int(0), Val::Int(0)]));
    }
    let mut hi2 = hi.clone();
    if py_le(&hi2, lo)? {
        hi2 = py_add(lo, &Val::Int(1))?;
    }
    let mut f = {
        let num = py_sub(t, lo)?;
        let den = py_sub(&hi2, lo)?;
        py_div(&num, &den)?
    };
    f = min2(Val::Float(1.0), &f)?;
    f = max2(Val::Float(0.0), &f)?;
    let (a, b, k) = if py_le(&f, &Val::Float(0.5))? {
        let k = py_mul(&f, &Val::Int(2))?;
        (c[0].clone(), c[1].clone(), k)
    } else {
        let d = py_sub(&f, &Val::Float(0.5))?;
        let k = py_mul(&d, &Val::Int(2))?;
        (c[1].clone(), c[2].clone(), k)
    };
    let mut out = Vec::with_capacity(3);
    for i in 0..3i64 {
        let av = py_index(&a, i)?;
        let bv = py_index(&b, i)?;
        let av2 = py_index(&a, i)?;
        let diff = py_sub(&bv, &av2)?;
        let prod = py_mul(&diff, &k)?;
        let sum = py_add(&av, &prod)?;
        let rnd = py_round(&sum)?;
        let iv = py_int(&rnd)?;
        out.push(iv);
    }
    // n chi de giu cach tinh len(colors[:3]) nhu Python
    let _ = n;
    Ok(Val::List(out))
}

pub fn _rgb_list(colors: &Val, default: &Val) -> R<Val> {
    let chosen = if truthy(colors) { colors.clone() } else { default.clone() };
    let sliced = py_slice(&chosen, Some(0), Some(3))?;
    let items = py_iter(&sliced)?;
    let mut out: Vec<Val> = Vec::new();
    for c in &items {
        if matches!(c, Val::Str(_)) {
            out.push(hex2rgb(c)?);
        } else {
            let attempt = (|| -> R<Val> {
                let tup = Val::List(py_iter(c)?);
                let sl = py_slice(&tup, Some(0), Some(3))?;
                let vals = py_iter(&sl)?;
                let mut row = Vec::new();
                for v in &vals {
                    let iv = py_int(v)?;
                    let hi = min2(Val::Int(255), &iv)?;
                    let lo = max2(Val::Int(0), &hi)?;
                    row.push(lo);
                }
                Ok(Val::List(row))
            })();
            if let Ok(row) = attempt {
                out.push(row);
            }
        }
    }
    while out.len() < 3 {
        let last = out
            .last()
            .cloned()
            .unwrap_or_else(|| Val::List(vec![Val::Int(255), Val::Int(0), Val::Int(0)]));
        out.push(last);
    }
    Ok(Val::List(out))
}

pub fn prism_color(u: &Val, colors: &Val) -> R<Val> {
    let def = Val::List(PRISM_COLORS.iter().map(|c| Val::Str((*c).to_string())).collect());
    let cols = _rgb_list(colors, &def)?;
    let uf = py_to_f64(u)?;
    let f = py_mod_float(uf, 1.0)?;
    let seg = py_mul(&Val::Float(f), &Val::Int(3))?;
    let si = py_int(&seg)?;
    let i = min2(Val::Int(2), &si)?;
    let ii = to_intlike_i64(&i)?;
    let k = py_sub(&seg, &Val::Int(ii as i128))?;
    let cols_list = match &cols {
        Val::List(a) => a,
        _ => return err("TypeError", "cols"),
    };
    let stops = [cols_list[0].clone(), cols_list[1].clone(), cols_list[2].clone(), cols_list[0].clone()];
    _lerp_rgb(&stops[ii as usize], &stops[(ii + 1) as usize], &k)
}

pub fn prism_frame(phase: &Val, n: &Val, colors: &Val, brightness: &Val) -> R<Val> {
    let ni = py_int(n)?;
    let nval = max2(Val::Int(1), &ni)?;
    let n_i = to_intlike_i64(&nval)?;
    let def = Val::List(PRISM_COLORS.iter().map(|c| Val::Str((*c).to_string())).collect());
    let cols = _rgb_list(colors, &def)?;
    let mut out = Vec::new();
    for j in 0..n_i {
        let pf = py_to_f64(phase)?;
        let nf = n_i as f64;
        let div = py_div(&Val::Int(j as i128), &Val::Float(nf))?;
        let diff = py_sub(&Val::Float(pf), &div)?;
        let u = py_mod_float(py_to_f64(&diff)?, 1.0)?;
        let c = prism_color(&Val::Float(u), &cols)?;
        out.push(scale(&c, brightness)?);
    }
    Ok(Val::List(out))
}

pub fn hsv_to_rgb(h: &Val, s: &Val, v: &Val) -> R<Val> {
    let hf = py_to_f64(h)?;
    let h0 = py_mod_float(hf, 1.0)?;
    let sf = {
        let x = py_to_f64(s)?;
        let m = min2(Val::Float(1.0), &Val::Float(x))?;
        let y = max2(Val::Float(0.0), &m)?;
        py_to_f64(&y)?
    };
    let vf = {
        let x = py_to_f64(v)?;
        let m = min2(Val::Float(1.0), &Val::Float(x))?;
        let y = max2(Val::Float(0.0), &m)?;
        py_to_f64(&y)?
    };
    let h6 = h0 * 6.0;
    let ival = py_int(&Val::Float(h6))?;
    let mut i = to_intlike_i64(&ival)?;
    let f = h6 - i as f64;
    let p = vf * (1.0 - sf);
    let q = vf * (1.0 - f * sf);
    let t = vf * (1.0 - (1.0 - f) * sf);
    i %= 6;
    if i < 0 {
        i += 6;
    }
    let (r, g, b) = match i {
        0 => (vf, t, p),
        1 => (q, vf, p),
        2 => (p, vf, t),
        3 => (p, q, vf),
        4 => (t, p, vf),
        _ => (vf, p, q),
    };
    let mut out = Vec::with_capacity(3);
    for x in [r, g, b] {
        let prod = py_mul(&Val::Float(x), &Val::Int(255))?;
        let rnd = py_round(&prod)?;
        let iv = py_int(&rnd)?;
        out.push(iv);
    }
    Ok(Val::List(out))
}

pub fn _anim_scale(rgb: &Val, brightness: &Val, k: &Val) -> R<Val> {
    let bf = py_to_f64(brightness)?;
    let mut f = {
        let m = min2(Val::Float(100.0), &Val::Float(bf))?;
        let y = max2(Val::Float(0.0), &m)?;
        py_to_f64(&y)? / 100.0
    };
    let kf = py_to_f64(k)?;
    let kk = {
        let m = min2(Val::Float(1.0), &Val::Float(kf))?;
        let y = max2(Val::Float(0.0), &m)?;
        py_to_f64(&y)?
    };
    f *= kk;
    let sliced = py_slice(rgb, None, Some(3))?;
    let items = py_iter(&sliced)?;
    let mut out = Vec::new();
    for v in &items {
        let vf = py_to_f64(v)?;
        let prod = py_mul(&Val::Float(vf), &Val::Float(f))?;
        let rnd = py_round(&prod)?;
        let iv = py_int(&rnd)?;
        out.push(iv);
    }
    Ok(Val::List(out))
}

pub fn is_dynamic_mode(mode: &Val) -> R<Val> {
    let chosen = if truthy(mode) { mode.clone() } else { Val::Str(String::new()) };
    let s = py_str(&chosen);
    let ok = matches!(
        s.as_str(),
        "Breathing" | "Flash" | "Color Cycle" | "Rainbow" | "Wave" | "Chase" | "Chase Fade" | "Nhấp nháy"
    );
    Ok(Val::Bool(ok))
}

fn black() -> Val {
    Val::List(vec![Val::Int(0), Val::Int(0), Val::Int(0)])
}

fn repeat_val(v: Val, n: i64) -> Val {
    let count = if n < 0 { 0 } else { n as usize };
    Val::List(std::iter::repeat(v).take(count).collect())
}

pub fn anim_frame(mode: &Val, t: &Val, n: &Val, color: &Val, brightness: &Val) -> R<Val> {
    let ni = py_int(n)?;
    let nval = max2(Val::Int(1), &ni)?;
    let n_i = to_intlike_i64(&nval)?;
    let tval = if truthy(t) { t.clone() } else { Val::Float(0.0) };
    let tf = py_to_f64(&tval)?;
    let bi = py_int(brightness)?;
    let hi = min2(Val::Int(100), &bi)?;
    let br = max2(Val::Int(0), &hi)?;
    let base_chosen = if truthy(color) { color.clone() } else { Val::Str("#ffffff".to_string()) };
    let base = hex2rgb(&base_chosen)?;
    let mode_chosen = if truthy(mode) { mode.clone() } else { Val::Str("Static".to_string()) };
    let mode_s = py_str(&mode_chosen);
    if matches!(mode_s.as_str(), "off" | "Off" | "OFF" | "Tắt" | "TAT") {
        return Ok(Val::List(vec![black(); n_i as usize]));
    }
    if mode_s == "Static" || mode_s == TEMP_MODE {
        let c = scale(&base, &br)?;
        return Ok(Val::List(vec![c; n_i as usize]));
    }
    if mode_s == PRISM_MODE {
        let ph = py_div(&Val::Float(tf), &Val::Float(PRISM_PERIOD))?;
        let phf = py_mod_float(py_to_f64(&ph)?, 1.0)?;
        return prism_frame(&Val::Float(phf), &nval, &Val::None, &br);
    }
    if mode_s == "Breathing" {
        let x = py_mul(&Val::Float(2.0 * std::f64::consts::PI), &Val::Float(tf))?;
        let x = py_div(&x, &Val::Int(3))?;
        let xf = py_to_f64(&x)?;
        if xf.is_infinite() {
            return err("ValueError", "math domain error");
        }
        let k = 0.5 + 0.5 * xf.cos();
        let c = _anim_scale(&base, &br, &Val::Float(k))?;
        return Ok(Val::List(vec![c; n_i as usize]));
    }
    if mode_s == "Flash" {
        let m = py_mod_float(tf, 1.0)?;
        let on = m < 0.5;
        let c = if on { scale(&base, &br)? } else { black() };
        return Ok(Val::List(vec![c; n_i as usize]));
    }
    if mode_s == "Nhấp nháy" {
        let m = py_mod_float(tf, 0.4)?;
        let on = m < 0.2;
        let c = if on { scale(&base, &br)? } else { black() };
        return Ok(Val::List(vec![c; n_i as usize]));
    }
    if mode_s == "Color Cycle" {
        let ph = py_div(&Val::Float(tf), &Val::Int(6))?;
        let phf = py_mod_float(py_to_f64(&ph)?, 1.0)?;
        let c = hsv_to_rgb(&Val::Float(phf), &Val::Float(1.0), &Val::Float(1.0))?;
        let c = _anim_scale(&c, &br, &Val::Float(1.0))?;
        return Ok(Val::List(vec![c; n_i as usize]));
    }
    if mode_s == "Rainbow" {
        let mut out = Vec::new();
        for j in 0..n_i {
            let tf_div = py_div(&Val::Float(tf), &Val::Int(6))?;
            let jdiv = py_div(&Val::Int(j as i128), &Val::Float(n_i as f64))?;
            let sum = py_add(&tf_div, &jdiv)?;
            let hue = py_mod_float(py_to_f64(&sum)?, 1.0)?;
            let c = hsv_to_rgb(&Val::Float(hue), &Val::Float(1.0), &Val::Float(1.0))?;
            out.push(_anim_scale(&c, &br, &Val::Float(1.0))?);
        }
        return Ok(Val::List(out));
    }
    if mode_s == "Wave" {
        let mut out = Vec::new();
        for j in 0..n_i {
            let tf_div = py_div(&Val::Float(tf), &Val::Int(8))?;
            let jf = j as f64;
            let nf = n_i as f64;
            let term = py_div(&Val::Float(0.5 * jf), &Val::Float(nf))?;
            let sum = py_add(&tf_div, &term)?;
            let hue = py_mod_float(py_to_f64(&sum)?, 1.0)?;
        let c = hsv_to_rgb(&Val::Float(hue), &Val::Float(1.0), &Val::Float(1.0))?;
        let jdiv = py_div(&Val::Float(jf), &Val::Float(nf))?;
        let tdiv = py_div(&Val::Float(tf), &Val::Int(2))?;
            let arg = py_sub(&jdiv, &tdiv)?;
            let argf = py_to_f64(&arg)?;
            let sinarg = 2.0 * std::f64::consts::PI * argf;
        if sinarg.is_infinite() {
            return err("ValueError", "math domain error");
        }
        let k = 0.5 + 0.5 * sinarg.sin();
        out.push(_anim_scale(&c, &br, &Val::Float(0.15 + 0.85 * k))?);
        }
        return Ok(Val::List(out));
    }
    if mode_s == "Chase" || mode_s == "Chase Fade" {
        let m = py_mul(&Val::Float(tf), &Val::Int(8))?;
        let pos_raw = py_int(&m)?;
        let pos_i = to_intlike_i64(&pos_raw)?;
        let pos = pos_i.rem_euclid(n_i);
        if mode_s == "Chase" {
            let width = std::cmp::max(1, n_i / 10);
            let lit = scale(&base, &br)?;
            let mut out = Vec::new();
            for j in 0..n_i {
                let d = (j - pos).rem_euclid(n_i);
                out.push(if d < width { lit.clone() } else { black() });
            }
            return Ok(Val::List(out));
        }
        let tail = std::cmp::max(1, n_i / 5);
        let mut out = Vec::new();
        for j in 0..n_i {
            let d = (j - pos).rem_euclid(n_i);
            if d < tail {
                let kf = 1.0 - d as f64 / tail as f64;
                out.push(_anim_scale(&base, &br, &Val::Float(kf))?);
            } else {
                out.push(black());
            }
        }
        return Ok(Val::List(out));
    }
    let c = scale(&base, &br)?;
    Ok(Val::List(vec![c; n_i as usize]))
}

pub fn is_aula3(fw: &Val) -> R<Val> {
    let chosen = if truthy(fw) { fw.clone() } else { Val::Str(String::new()) };
    let s = py_str(&chosen);
    Ok(Val::Bool(s.starts_with("AULA3-")))
}

pub fn effect_of(ch: &Val, fw: &Val, mb_leds: &Val) -> R<Val> {
    let fwv = if truthy(fw) { fw.clone() } else { Val::Str(String::new()) };
    if py_startswith(&fwv, "AULA3-")? {
        let fallback = py_add(ch, &Val::Int(1))?;
        if matches!(ch, Val::List(_) | Val::Dict(_)) {
            return err("TypeError", "unhashable");
        }
        if let Some(i) = intlike(ch) {
            for (k, v) in AULA3_EFFECT.iter() {
                if *k as i128 == i {
                    return Ok(Val::Int(*v as i128));
                }
            }
        }
        return Ok(fallback);
    }
    if py_gt(mb_leds, &Val::Int(0))? {
        py_add(ch, &Val::Int(1))
    } else {
        Ok(ch.clone())
    }
}

pub fn default_cfg() -> Val {
    let mut ports = Vec::new();
    for p in PORTS.iter() {
        ports.push((
            p.id.to_string(),
            Val::Dict(vec![
                ("label".to_string(), Val::Str(String::new())),
                ("plug".to_string(), Val::Str("none".to_string())),
                ("leds".to_string(), Val::Int(0)),
                ("ch".to_string(), Val::Int(p.ch as i128)),
                ("mode".to_string(), Val::Str("Static".to_string())),
                ("color".to_string(), Val::Str("#ff0050".to_string())),
                ("brightness".to_string(), Val::Int(100)),
                ("off".to_string(), Val::Bool(false)),
            ]),
        ));
    }
    val_dict(vec![
        ("panel", Val::Str("lcd".to_string())),
        ("sync", Val::Bool(false)),
        ("hide_empty", Val::Bool(false)),
        ("sel", Val::Str("g1".to_string())),
        ("all", val_dict(vec![
            ("mode", Val::Str("Static".to_string())),
            ("color", Val::Str("#ff0050".to_string())),
            ("brightness", Val::Int(100)),
        ])),
        ("ports", Val::Dict(ports)),
        ("temp", val_dict(vec![
            ("colors", Val::List(TEMP_DEFAULT.colors.iter().map(|c| Val::Str((*c).to_string())).collect())),
            ("t_low", Val::Float(TEMP_DEFAULT.t_low)),
            ("t_high", Val::Float(TEMP_DEFAULT.t_high)),
            ("interval", Val::Float(TEMP_DEFAULT.interval)),
            ("smooth", Val::Float(TEMP_DEFAULT.smooth)),
            ("source", Val::Str(TEMP_DEFAULT.source.to_string())),
            ("alarm_flash", Val::Bool(TEMP_DEFAULT.alarm_flash)),
        ])),
    ])
}

fn val_dict(items: Vec<(&str, Val)>) -> Val {
    Val::Dict(items.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

pub fn fill_cfg(cfg: &mut Val) -> R<Val> {
    let mut m = dict_setdefault(cfg, "mb_led", Val::Dict(Vec::new()))?;
    let d = default_cfg();
    let d_items = match &d {
        Val::Dict(x) => x.clone(),
        _ => unreachable!(),
    };
    for (k, v) in d_items.iter() {
        if !py_contains(&m, &Val::Str(k.clone()))? {
            dict_insert_key(&mut m, k, v.clone())?;
        }
    }
    // m["all"].setdefault
    let mut all_val = dict_getitem(&m, "all")?;
    {
        let all_items = match &d {
            Val::Dict(x) => match dict_get(x, "all") {
                Some(Val::Dict(a)) => a.clone(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        for (k, v) in all_items {
            dict_setdefault(&mut all_val, &k, v)?;
        }
    }
    dict_insert_key(&mut m, "all", all_val)?;
    // m["ports"]
    let mut ports_val = dict_getitem(&m, "ports")?;
    {
        let dports = match &d {
            Val::Dict(x) => match dict_get(x, "ports") {
                Some(Val::Dict(p)) => p.clone(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        for (pid, pv) in dports {
            let pv_items = match &pv {
                Val::Dict(x) => x.clone(),
                _ => Vec::new(),
            };
            // dict(pv)
            let mut p = dict_setdefault(&mut ports_val, &pid, Val::Dict(pv_items.clone()))?;
            for (k, v) in pv_items {
                dict_setdefault(&mut p, &k, v)?;
            }
            dict_insert_key(&mut ports_val, &pid, p)?;
        }
    }
    dict_insert_key(&mut m, "ports", ports_val)?;
    // m["temp"]
    let mut temp_val = dict_getitem(&m, "temp")?;
    {
        let dt = match &d {
            Val::Dict(x) => match dict_get(x, "temp") {
                Some(Val::Dict(t)) => t.clone(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        for (k, v) in dt {
            dict_setdefault(&mut temp_val, &k, v)?;
        }
    }
    // source
    {
        let src_raw = dict_get_method(&temp_val, "source")?;
        let chosen = match src_raw {
            Some(v) if truthy(&v) => v,
            _ => Val::Str("cpu".to_string()),
        };
        let s = py_str(&chosen).trim().to_lowercase();
        let normalized = if TEMP_SOURCES.contains(&s.as_str()) { s } else { "cpu".to_string() };
        dict_insert_key(&mut temp_val, "source", Val::Str(normalized))?;
        let alarm = dict_get_default(&temp_val, "alarm_flash", Val::Bool(true))?;
        dict_insert_key(&mut temp_val, "alarm_flash", Val::Bool(truthy(&alarm)))?;
    }
    dict_insert_key(&mut m, "temp", temp_val)?;
    // sel
    {
        let sel = dict_get_method(&m, "sel")?;
        let valid = match &sel {
            None => false,
            Some(Val::Str(s)) => PORTS.iter().any(|p| p.id == s.as_str()),
            Some(Val::Int(_)) | Some(Val::Bool(_)) | Some(Val::Float(_)) => false,
            Some(Val::List(_)) | Some(Val::Dict(_)) => {
                return err("TypeError", "unhashable");
            }
            Some(Val::None) | Some(Val::Bytes(_)) => false,
        };
        if !valid {
            dict_insert_key(&mut m, "sel", Val::Str("g1".to_string()))?;
        }
    }
    dict_insert_key(cfg, "mb_led", m.clone())?;
    Ok(m)
}

pub fn effective(m: &Val, pid: &Val) -> R<Val> {
    let ports = dict_getitem(m, "ports")?;
    let p = py_getitem(&ports, pid)?;
    let sync = dict_get_method(m, "sync")?;
    let src = if sync.as_ref().map(truthy).unwrap_or(false) {
        dict_getitem(m, "all")?
    } else {
        p.clone()
    };
    let mode = dict_getitem(&src, "mode")?;
    let color = dict_getitem(&src, "color")?;
    let brightness = dict_getitem(&src, "brightness")?;
    let off_raw = dict_get_method(&p, "off")?;
    let off = Val::Bool(off_raw.as_ref().map(truthy).unwrap_or(false));
    // p.get("ch", PORT_BY_ID[pid]["ch"])
    if !matches!(p, Val::Dict(_)) {
        return err("AttributeError", "khong co get");
    }
    if matches!(pid, Val::List(_) | Val::Dict(_)) {
        return err("TypeError", "unhashable");
    }
    let default_ch = {
        // PORT_BY_ID[pid]["ch"]: pid phai co trong bang
        let mut found = None;
        for port in PORTS.iter() {
            if py_eq(pid, &Val::Str(port.id.to_string()))? {
                found = Some(port.ch);
                break;
            }
        }
        match found {
            Some(c) => Val::Int(c as i128),
            None => return err("KeyError", "pid khong co trong PORT_BY_ID"),
        }
    };
    let ch_raw = dict_get_default(&p, "ch", default_ch)?;
    let ch = py_int(&ch_raw)?;
    let leds_raw = dict_get_method(&p, "leds")?;
    let leds_sel = match leds_raw {
        Some(v) if truthy(&v) => v,
        _ => Val::Int(0),
    };
    let leds = py_int(&leds_sel)?;
    Ok(val_dict(vec![
        ("mode", mode),
        ("color", color),
        ("brightness", brightness),
        ("off", off),
        ("ch", ch),
        ("leds", leds),
    ]))
}

pub fn temp_ports(m: &Val) -> R<Val> {
    let mut out = Vec::new();
    for p in PORTS.iter() {
        let e = effective(m, &Val::Str(p.id.to_string()))?;
        let mode = dict_getitem(&e, "mode")?;
        if py_eq(&mode, &Val::Str(TEMP_MODE.to_string()))? {
            let off = dict_getitem(&e, "off")?;
            if !truthy(&off) {
                out.push(Val::Str(p.id.to_string()));
            }
        }
    }
    Ok(Val::List(out))
}

pub fn prism_ports(m: &Val) -> R<Val> {
    let mut out = Vec::new();
    for p in PORTS.iter() {
        let e = effective(m, &Val::Str(p.id.to_string()))?;
        let mode = dict_getitem(&e, "mode")?;
        if py_eq(&mode, &Val::Str(PRISM_MODE.to_string()))? {
            let off = dict_getitem(&e, "off")?;
            if !truthy(&off) {
                out.push(Val::Str(p.id.to_string()));
            }
        }
    }
    Ok(Val::List(out))
}

pub fn sw_ports(m: &Val) -> R<Val> {
    let a = temp_ports(m)?;
    let b = prism_ports(m)?;
    let mut out = match a {
        Val::List(x) => x,
        _ => Vec::new(),
    };
    if let Val::List(x) = b {
        out.extend(x);
    }
    Ok(Val::List(out))
}

pub fn app_ports(m: &Val, fw: &Val) -> R<Val> {
    let a3 = is_aula3(fw)?;
    if matches!(a3, Val::Bool(true)) {
        let mut out = Vec::new();
        for p in PORTS.iter() {
            let e = effective(m, &Val::Str(p.id.to_string()))?;
            let off = dict_getitem(&e, "off")?;
            if !truthy(&off) {
                out.push(Val::Str(p.id.to_string()));
            }
        }
        Ok(Val::List(out))
    } else {
        sw_ports(m)
    }
}

pub fn needs_runner(m: &Val, fw: &Val) -> R<Val> {
    let ports = app_ports(m, fw)?;
    Ok(Val::Bool(match ports {
        Val::List(x) => !x.is_empty(),
        _ => false,
    }))
}

// ============================================================ thiet bi Aura

struct Aura {
    fw: Val,
    n_argb: i64,
    mb_leds: i64,
    effect_base: Option<Val>,
    frames: Vec<Vec<u8>>,
}

impl Aura {
    fn from_dev(dev: &Val) -> R<Self> {
        let fw = py_getitem(dev, &Val::Str("fw".to_string()))?;
        let n_raw = py_getitem(dev, &Val::Str("n_argb".to_string()))?;
        let n_int = py_int(&n_raw)?;
        let n_argb = (to_intlike_i64(&n_int)? & 0xFF) as i64;
        let mb_raw = py_getitem(dev, &Val::Str("mb_leds".to_string()))?;
        let mb_int = py_int(&mb_raw)?;
        let mb_leds = (to_intlike_i64(&mb_int)? & 0xFF) as i64;
        let eb = py_getitem(dev, &Val::Str("effect_base".to_string()))?;
        let effect_base = if matches!(eb, Val::None) { None } else { Some(eb) };
        Ok(Aura { fw, n_argb, mb_leds, effect_base, frames: Vec::new() })
    }

    fn write_body(&mut self, body: Vec<Val>) -> R<()> {
        let mut buf: Vec<Val> = Vec::with_capacity(65);
        buf.push(Val::Int(0xEC));
        buf.extend(body);
        if buf.len() < 65 {
            buf.resize(65, Val::Int(0));
        }
        let mut out = Vec::with_capacity(65);
        for el in buf.iter().take(65) {
            match el {
                Val::Bool(b) => out.push(if *b { 1 } else { 0 }),
                Val::Int(i) => {
                    if *i < 0 || *i > 255 {
                        return err("ValueError", "bytes must be in range(0, 256)");
                    }
                    out.push(*i as u8);
                }
                _ => return err("TypeError", "bytes can int"),
            }
        }
        self.frames.push(out);
        Ok(())
    }

    fn effect_channel(&self, ch: &Val) -> R<Val> {
        if let Some(eb) = &self.effect_base {
            let e = py_int(eb)?;
            py_add(ch, &e)
        } else {
            effect_of(ch, &self.fw, &Val::Int(self.mb_leds as i128))
        }
    }

    fn effect_channels(&self, eff: &Val) -> R<Vec<Val>> {
        if self.effect_base.is_none() && py_startswith(&self.fw, "AULA3-")? && py_eq(eff, &Val::Int(2))? {
            Ok(vec![Val::Int(0), Val::Int(1), Val::Int(2)])
        } else {
            Ok(vec![eff.clone()])
        }
    }

    fn color_slot(&self, ch: &Val) -> R<Val> {
        if py_startswith(&self.fw, "AULA3-")? {
            Ok(ch.clone())
        } else {
            py_add(&Val::Int(self.mb_leds as i128), ch)
        }
    }

    fn set_effect(&mut self, ch: &Val, mode: &Val, rgb: &Val) -> R<()> {
        let eff = self.effect_channel(ch)?;
        let channels = self.effect_channels(&eff)?;
        for e_ in channels {
            self.write_body(vec![
                Val::Int(0x35),
                e_,
                Val::Int(0),
                Val::Int(0),
                mode.clone(),
            ])?;
        }
        if py_eq(mode, &Val::Int(0))? || py_eq(mode, &Val::Int(255))? {
            return Ok(());
        }
        let slot = self.color_slot(ch)?;
        if py_gt(&slot, &Val::Int(19))? {
            return Ok(());
        }
        let slot_i = to_intlike_i64(&slot)?;
        if slot_i < 0 {
            return err("ValueError", "negative shift count");
        }
        let mask: i128 = 1i128 << (slot_i as u32);
        let mut body: Vec<Val> = vec![Val::Int(0x36), Val::Int(mask >> 8), Val::Int(mask & 0xFF), Val::Int(0)];
        body.extend(std::iter::repeat(Val::Int(0)).take(60));
        let start = (4 + 3 * slot_i) as usize;
        let end = start + 3;
        let repl = py_to_list(rgb)?;
        body.splice(start..end, repl);
        self.write_body(body)?;
        Ok(())
    }

    fn commit(&mut self) -> R<()> {
        self.write_body(vec![Val::Int(0x3F), Val::Int(0x55)])
    }

    fn direct(&mut self, ch: &Val, colors: &Val) -> R<()> {
        let n = py_len(colors)? as i64;
        let mut done = 0i64;
        let mut off = 0i64;
        while done < n {
            let k = std::cmp::min(LEDS_PER_PACKET as i64, n - done);
            let ch_i = to_intlike_i64(ch)?;
            let last = done + k >= n;
            let cmd = if last { ch_i | 0x80 } else { ch_i };
            let mut body = vec![Val::Int(0x40), Val::Int(cmd as i128), Val::Int((off & 0xFF) as i128), Val::Int(k as i128)];
            let sl = py_slice(colors, Some(done), Some(done + k))?;
            let elems = py_iter(&sl)?;
            for el in elems {
                let vals = py_iter(&el)?;
                if vals.len() != 3 {
                    return err("ValueError", "unpack can 3");
                }
                for v in vals {
                    body.push(v);
                }
            }
            self.write_body(body)?;
            done += k;
            off += k;
        }
        Ok(())
    }

    fn write_colors(&mut self, slots: &Val) -> R<()> {
        let mut body: Vec<Val> = vec![Val::Int(0x36), Val::Int(0), Val::Int(0), Val::Int(0)];
        body.extend(std::iter::repeat(Val::Int(0)).take(60));
        let mut mask: i128 = 0;
        let elems = py_iter(slots)?;
        for item in elems {
            let pair = py_iter(&item)?;
            if pair.len() != 2 {
                return err("ValueError", "unpack can 2");
            }
            let slot = &pair[0];
            let rgb = &pair[1];
            let ge0 = py_le(&Val::Int(0), slot)?;
            let le19 = py_le(slot, &Val::Int(19))?;
            if ge0 && le19 {
                let slot_i = to_intlike_i64(slot)?;
                mask |= 1i128 << (slot_i as u32);
                let start = (4 + 3 * slot_i) as usize;
                let end = start + 3;
                let repl = py_to_list(rgb)?;
                body.splice(start..end, repl);
            }
        }
        body[1] = Val::Int(mask >> 8);
        body[2] = Val::Int(mask & 0xFF);
        if mask != 0 {
            self.write_body(body)?;
        }
        Ok(())
    }

    fn sync_cfg(&mut self, m: &mut Val) -> R<Val> {
        if self.n_argb != 0 {
            dict_insert_key(m, "n_argb", Val::Int(self.n_argb as i128))?;
        }
        if truthy(&self.fw) {
            dict_insert_key(m, "fw", self.fw.clone())?;
        }
        let eb = dict_get_method(m, "effect_base")?;
        let new_eb = match eb {
            None => Val::None,
            Some(v) => {
                if py_eq(&v, &Val::None)? || py_eq(&v, &Val::Str(String::new()))? {
                    Val::None
                } else {
                    py_int(&v)?
                }
            }
        };
        self.effect_base = if matches!(new_eb, Val::None) {
            None
        } else {
            Some(new_eb.clone())
        };
        Ok(new_eb)
    }

    fn apply_cfg_aula3(&mut self, m: &Val) -> R<Val> {
        let mut out: Vec<Val> = Vec::new();
        let mut entered: Vec<Val> = Vec::new();
        for p in PORTS.iter() {
            let pid = p.id.to_string();
            let e = effective(m, &Val::Str(pid.clone()))?;
            let ch = dict_getitem(&e, "ch")?;
            let mut found = false;
            for en in &entered {
                if py_eq(en, &ch)? {
                    found = true;
                    break;
                }
            }
            if !found {
                self.set_effect(&ch, &Val::Int(MODE_DIRECT as i128), &black())?;
                entered.push(ch.clone());
            }
            let leds = dict_getitem(&e, "leds")?;
            let n = max2(Val::Int(PRISM_LEDS_MIN as i128), &leds)?;
            let n_i = to_intlike_i64(&n)?;
            let off = dict_getitem(&e, "off")?;
            let mode = dict_getitem(&e, "mode")?;
            let frame = if truthy(&off) {
                repeat_val(black(), n_i)
            } else if py_eq(&mode, &Val::Str(TEMP_MODE.to_string()))? {
                let temp = dict_getitem(m, "temp")?;
                let colors = dict_getitem(&temp, "colors")?;
                let c0 = py_getitem(&colors, &Val::Int(0))?;
                let rgb = hex2rgb(&c0)?;
                let brightness = dict_getitem(&e, "brightness")?;
                let rgb = scale(&rgb, &brightness)?;
                repeat_val(rgb, n_i)
            } else if py_eq(&mode, &Val::Str(PRISM_MODE.to_string()))? {
                let brightness = dict_getitem(&e, "brightness")?;
                prism_frame(&Val::Float(0.0), &n, &Val::None, &brightness)?
            } else {
                let color = dict_getitem(&e, "color")?;
                let brightness = dict_getitem(&e, "brightness")?;
                anim_frame(&mode, &Val::Float(0.0), &n, &color, &brightness)?
            };
            self.direct(&ch, &frame)?;
            let suffix = if truthy(&off) {
                "tắt".to_string()
            } else {
                match &mode {
                    Val::Str(s) => s.clone(),
                    _ => return err("TypeError", "khong noi chuoi"),
                }
            };
            out.push(Val::Str(format!("{pid}={suffix}")));
        }
        Ok(Val::List(out))
    }

    fn apply_cfg(&mut self, m: &mut Val, only: &Val, commit: &Val) -> R<Val> {
        self.sync_cfg(m)?;
        if matches!(is_aula3(&self.fw)?, Val::Bool(true)) {
            return self.apply_cfg_aula3(m);
        }
        // groups: eff -> [(pid, e)]
        let mut groups: Vec<(Val, Vec<(String, Val)>)> = Vec::new();
        for p in PORTS.iter() {
            let e = effective(m, &Val::Str(p.id.to_string()))?;
            let ch = dict_getitem(&e, "ch")?;
            let eff = self.effect_channel(&ch)?;
            let mut idx = None;
            for (i, (k, _)) in groups.iter().enumerate() {
                if py_eq(k, &eff)? {
                    idx = Some(i);
                    break;
                }
            }
            let i = match idx {
                Some(i) => i,
                None => {
                    groups.push((eff, Vec::new()));
                    groups.len() - 1
                }
            };
            groups[i].1.push((p.id.to_string(), e));
        }
        let mut out: Vec<Val> = Vec::new();
        let mut slots: Vec<(bool, Val, Val)> = Vec::new();
        let mut any_on = false;
        let sel = dict_get_method(m, "sel")?;
        let sel_val = sel.unwrap_or(Val::None);
        for (eff, items) in groups.iter() {
            let target = if !truthy(only) {
                true
            } else {
                let mut f = false;
                for (pid, _) in items {
                    if py_contains(only, &Val::Str(pid.clone()))? {
                        f = true;
                        break;
                    }
                }
                f
            };
            if target {
                let mut on: Vec<(String, Val)> = Vec::new();
                for (pid, e) in items {
                    let off = dict_getitem(e, "off")?;
                    if !truthy(&off) {
                        on.push((pid.clone(), e.clone()));
                    }
                }
                if on.is_empty() {
                    let channels = self.effect_channels(eff)?;
                    for e_ in channels {
                        self.write_body(vec![
                            Val::Int(0x35),
                            e_,
                            Val::Int(0),
                            Val::Int(0),
                            Val::Int(0),
                        ])?;
                    }
                    for (pid, _) in items {
                        out.push(Val::Str(format!("{pid}=tắt")));
                    }
                } else {
                    let mut soft: Vec<Val> = Vec::new();
                    for (_, e) in on.iter() {
                        let md = dict_getitem(e, "mode")?;
                        if py_eq(&md, &Val::Str(TEMP_MODE.to_string()))?
                            || py_eq(&md, &Val::Str(PRISM_MODE.to_string()))?
                        {
                            soft.push(md);
                        }
                    }
                    let mode = if !soft.is_empty() {
                        let mut chosen = soft[0].clone();
                        for (pid, e) in on.iter() {
                            let md = dict_getitem(e, "mode")?;
                            let is_sel = py_eq(&Val::Str(pid.clone()), &sel_val)?;
                            let is_soft = py_eq(&md, &Val::Str(TEMP_MODE.to_string()))?
                                || py_eq(&md, &Val::Str(PRISM_MODE.to_string()))?;
                            if is_sel && is_soft {
                                chosen = md;
                                break;
                            }
                        }
                        chosen
                    } else {
                        let mut chosen = dict_getitem(&on[0].1, "mode")?;
                        for (pid, e) in on.iter() {
                            let md = dict_getitem(e, "mode")?;
                            if py_eq(&Val::Str(pid.clone()), &sel_val)? {
                                chosen = md;
                                break;
                            }
                        }
                        chosen
                    };
                    let temp = py_eq(&mode, &Val::Str(TEMP_MODE.to_string()))?;
                    let prism = py_eq(&mode, &Val::Str(PRISM_MODE.to_string()))?;
                    let code = if temp || prism {
                        0x01u8
                    } else {
                        effect_code_lookup(&mode)?
                    };
                    let channels = self.effect_channels(eff)?;
                    for e_ in channels {
                        self.write_body(vec![
                            Val::Int(0x35),
                            e_,
                            Val::Int(0),
                            Val::Int(0),
                            Val::Int(code as i128),
                        ])?;
                    }
                    for (pid, e) in items {
                        let off = dict_getitem(e, "off")?;
                        let part = if truthy(&off) {
                            "tắt".to_string()
                        } else {
                            let md = dict_getitem(e, "mode")?;
                            match md {
                                Val::Str(s) => s,
                                _ => return err("TypeError", "khong noi chuoi"),
                            }
                        };
                        out.push(Val::Str(format!("{pid}={part}")));
                    }
                }
            }
            for (pid, e) in items {
                let off = dict_getitem(e, "off")?;
                let mode = dict_getitem(e, "mode")?;
                let rgb = if truthy(&off) {
                    black()
                } else if py_eq(&mode, &Val::Str(TEMP_MODE.to_string()))? {
                    let temp = dict_getitem(m, "temp")?;
                    let colors = dict_getitem(&temp, "colors")?;
                    let c0 = py_getitem(&colors, &Val::Int(0))?;
                    let base = hex2rgb(&c0)?;
                    let brightness = dict_getitem(e, "brightness")?;
                    scale(&base, &brightness)?
                } else if py_eq(&mode, &Val::Str(PRISM_MODE.to_string()))? {
                    let base = hex2rgb(&Val::Str(PRISM_COLORS[0].to_string()))?;
                    let brightness = dict_getitem(e, "brightness")?;
                    scale(&base, &brightness)?
                } else if effect_color_lookup(&mode)? {
                    let color = dict_getitem(e, "color")?;
                    let base = hex2rgb(&color)?;
                    let brightness = dict_getitem(e, "brightness")?;
                    scale(&base, &brightness)?
                } else {
                    black()
                };
                let ports = dict_getitem(m, "ports")?;
                let port = py_getitem(&ports, &Val::Str(pid.clone()))?;
                let plug = dict_get_default(&port, "plug", Val::None)?;
                let flag = !py_eq(&plug, &Val::Str("none".to_string()))?;
                let ch = dict_getitem(e, "ch")?;
                let slot = self.color_slot(&ch)?;
                slots.push((flag, slot, rgb));
                any_on = any_on || !truthy(&off);
            }
        }
        if any_on {
            slots.sort_by_key(|x| x.0);
            let pairs: Vec<Val> = slots
                .iter()
                .map(|(_, slot, rgb)| Val::List(vec![slot.clone(), rgb.clone()]))
                .collect();
            self.write_colors(&Val::List(pairs))?;
        }
        if truthy(commit) {
            self.commit()?;
        }
        Ok(Val::List(out))
    }

    fn darken_pairs(&mut self, m: &Val, ids: &Val) {
        let result = (|| -> R<()> {
            let id_list = py_iter(ids)?;
            let mut active_eff: Vec<Val> = Vec::new();
            for i in &id_list {
                let e = effective(m, i)?;
                let ch = dict_getitem(&e, "ch")?;
                let eff = self.effect_channel(&ch)?;
                let mut found = false;
                for x in &active_eff {
                    if py_eq(x, &eff)? {
                        found = true;
                        break;
                    }
                }
                if !found {
                    active_eff.push(eff);
                }
            }
            for p in PORTS.iter() {
                let pid = Val::Str(p.id.to_string());
                if py_contains(ids, &pid)? {
                    continue;
                }
                let e = effective(m, &pid)?;
                let ch = dict_getitem(&e, "ch")?;
                let eff = self.effect_channel(&ch)?;
                let mut in_active = false;
                for x in &active_eff {
                    if py_eq(x, &eff)? {
                        in_active = true;
                        break;
                    }
                }
                if !in_active {
                    continue;
                }
                let off = dict_getitem(&e, "off")?;
                let mode = dict_getitem(&e, "mode")?;
                let rgb = if truthy(&off) {
                    black()
                } else if py_eq(&mode, &Val::Str(TEMP_MODE.to_string()))? {
                    let temp = dict_getitem(m, "temp")?;
                    let colors = dict_getitem(&temp, "colors")?;
                    let c0 = py_getitem(&colors, &Val::Int(0))?;
                    let base = hex2rgb(&c0)?;
                    let brightness = dict_getitem(&e, "brightness")?;
                    scale(&base, &brightness)?
                } else if effect_color_lookup(&mode)? {
                    let color = dict_getitem(&e, "color")?;
                    let base = hex2rgb(&color)?;
                    let brightness = dict_getitem(&e, "brightness")?;
                    scale(&base, &brightness)?
                } else {
                    black()
                };
                let leds = dict_getitem(&e, "leds")?;
                let n = max2(Val::Int(PRISM_LEDS_MIN as i128), &leds)?;
                let n_i = to_intlike_i64(&n)?;
                let frame = repeat_val(rgb, n_i);
                self.direct(&ch, &frame)?;
            }
            Ok(())
        })();
        let _ = result;
    }
}

// ============================================================ ham HID =======

fn default_dev() -> Val {
    Val::Dict(vec![
        ("fw".to_string(), Val::Str("AUMA0-E6K5".to_string())),
        ("n_argb".to_string(), Val::Int(4)),
        ("mb_leds".to_string(), Val::Int(6)),
        ("effect_base".to_string(), Val::None),
    ])
}

pub fn set_effect(dev: &Val, ch: &Val, mode: &Val, rgb: &Val) -> R<Vec<Vec<u8>>> {
    let mut a = Aura::from_dev(dev)?;
    a.set_effect(ch, mode, rgb)?;
    Ok(a.frames)
}

pub fn commit(dev: &Val) -> R<Vec<Vec<u8>>> {
    let mut a = Aura::from_dev(dev)?;
    a.commit()?;
    Ok(a.frames)
}

pub fn direct(dev: &Val, ch: &Val, colors: &Val) -> R<Vec<Vec<u8>>> {
    let mut a = Aura::from_dev(dev)?;
    a.direct(ch, colors)?;
    Ok(a.frames)
}

pub fn _colors(dev: &Val, slots: &Val) -> R<Vec<Vec<u8>>> {
    let mut a = Aura::from_dev(dev)?;
    a.write_colors(slots)?;
    Ok(a.frames)
}

pub fn apply_cfg(dev: &Val, m: &mut Val, only: &Val, commit: &Val) -> R<(Vec<Vec<u8>>, Val)> {
    let mut a = Aura::from_dev(dev)?;
    let lines = a.apply_cfg(m, only, commit)?;
    Ok((a.frames, lines))
}

pub fn _apply_cfg_aula3(dev: &Val, m: &Val) -> R<(Vec<Vec<u8>>, Val)> {
    let mut a = Aura::from_dev(dev)?;
    let lines = a.apply_cfg_aula3(m)?;
    Ok((a.frames, lines))
}

pub fn sync_cfg(dev: &Val, m: &mut Val) -> R<Val> {
    let mut a = Aura::from_dev(dev)?;
    a.sync_cfg(m)
}

pub fn _darken_pairs(dev: &Val, m: &Val, ids: &Val) -> R<Vec<Vec<u8>>> {
    let mut a = Aura::from_dev(dev)?;
    a.darken_pairs(m, ids);
    Ok(a.frames)
}

// ============================================================ eval ==========

fn arg(args: &[Value], i: usize) -> R<Val> {
    match args.get(i) {
        Some(v) => from_json(v),
        None => err("TypeError", "thieu tham so"),
    }
}

fn opt_or(args: &[Value], i: usize, default: Val) -> R<Val> {
    match args.get(i) {
        Some(v) => from_json(v),
        None => Ok(default),
    }
}

fn frames_val(frames: &[Vec<u8>]) -> Val {
    Val::List(frames.iter().map(|f| Val::Bytes(f.clone())).collect())
}

fn frames_lines_val(frames: &[Vec<u8>], lines: &Val) -> Val {
    Val::Dict(vec![
        ("frames".to_string(), frames_val(frames)),
        ("lines".to_string(), lines.clone()),
    ])
}

pub fn eval(name: &str, args: &mut [Value]) -> Result<Value, Error> {
    let out: R<Val> = match name {
        "led_temp_defaults" => led_temp_defaults(&arg(args, 0)?),
        "led_presets" => Ok(led_presets()),
        "fresh_water_temp" => fresh_water_temp(
            &arg(args, 0)?,
            &opt_or(args, 1, Val::None)?,
            &opt_or(args, 2, Val::Float(WATER_TEMP_MAX_AGE))?,
        ),
        "_lerp_rgb" => _lerp_rgb(&arg(args, 0)?, &arg(args, 1)?, &arg(args, 2)?),
        "_rgb_list" => _rgb_list(&arg(args, 0)?, &arg(args, 1)?),
        "prism_color" => prism_color(&arg(args, 0)?, &opt_or(args, 1, Val::None)?),
        "prism_frame" => prism_frame(
            &arg(args, 0)?,
            &arg(args, 1)?,
            &opt_or(args, 2, Val::None)?,
            &opt_or(args, 3, Val::Int(100))?,
        ),
        "hsv_to_rgb" => hsv_to_rgb(
            &arg(args, 0)?,
            &opt_or(args, 1, Val::Float(1.0))?,
            &opt_or(args, 2, Val::Float(1.0))?,
        ),
        "_anim_scale" => _anim_scale(
            &arg(args, 0)?,
            &arg(args, 1)?,
            &opt_or(args, 2, Val::Float(1.0))?,
        ),
        "is_dynamic_mode" => is_dynamic_mode(&arg(args, 0)?),
        "anim_frame" => anim_frame(
            &arg(args, 0)?,
            &arg(args, 1)?,
            &arg(args, 2)?,
            &opt_or(args, 3, Val::Str("#ffffff".to_string()))?,
            &opt_or(args, 4, Val::Int(100))?,
        ),
        "is_aula3" => is_aula3(&opt_or(args, 0, Val::Str(String::new()))?),
        "default_cfg" => Ok(default_cfg()),
        "fill_cfg" => {
            let mut cfg = arg(args, 0)?;
            let r = fill_cfg(&mut cfg)?;
            args[0] = to_json(&cfg)?;
            Ok(r)
        }
        "effect_of" => effect_of(
            &arg(args, 0)?,
            &opt_or(args, 1, Val::Str(String::new()))?,
            &opt_or(args, 2, Val::Int(1))?,
        ),
        "hex2rgb" => hex2rgb(&arg(args, 0)?),
        "scale" => scale(&arg(args, 0)?, &arg(args, 1)?),
        "gradient" => gradient(&arg(args, 0)?, &arg(args, 1)?, &arg(args, 2)?, &arg(args, 3)?),
        "effective" => effective(&arg(args, 0)?, &arg(args, 1)?),
        "temp_ports" => temp_ports(&arg(args, 0)?),
        "prism_ports" => prism_ports(&arg(args, 0)?),
        "sw_ports" => sw_ports(&arg(args, 0)?),
        "app_ports" => app_ports(&arg(args, 0)?, &opt_or(args, 1, Val::Str(String::new()))?),
        "needs_runner" => needs_runner(&arg(args, 0)?, &opt_or(args, 1, Val::Str(String::new()))?),
        "_darken_pairs" => {
            let dev = arg(args, 0)?;
            let m = arg(args, 1)?;
            let ids = arg(args, 2)?;
            let frames = _darken_pairs(&dev, &m, &ids)?;
            Ok(frames_val(&frames))
        }
        "set_effect" => {
            let dev = arg(args, 0)?;
            let ch = arg(args, 1)?;
            let mode = arg(args, 2)?;
            let rgb = arg(args, 3)?;
            let frames = set_effect(&dev, &ch, &mode, &rgb)?;
            Ok(frames_val(&frames))
        }
        "commit" => {
            let dev = if args.is_empty() { default_dev() } else { arg(args, 0)? };
            let frames = commit(&dev)?;
            Ok(frames_val(&frames))
        }
        "direct" => {
            let dev = arg(args, 0)?;
            let ch = arg(args, 1)?;
            let colors = arg(args, 2)?;
            let frames = direct(&dev, &ch, &colors)?;
            Ok(frames_val(&frames))
        }
        "_colors" => {
            let dev = arg(args, 0)?;
            let slots = arg(args, 1)?;
            let frames = _colors(&dev, &slots)?;
            Ok(frames_val(&frames))
        }
        "apply_cfg" => {
            let dev = arg(args, 0)?;
            let mut m = arg(args, 1)?;
            let only = arg(args, 2)?;
            let cmt = arg(args, 3)?;
            let r = apply_cfg(&dev, &mut m, &only, &cmt)?;
            args[1] = to_json(&m)?;
            Ok(frames_lines_val(&r.0, &r.1))
        }
        "_apply_cfg_aula3" => {
            let dev = arg(args, 0)?;
            let m = arg(args, 1)?;
            let r = _apply_cfg_aula3(&dev, &m)?;
            Ok(frames_lines_val(&r.0, &r.1))
        }
        "sync_cfg" => {
            let dev = arg(args, 0)?;
            let mut m = arg(args, 1)?;
            let r = sync_cfg(&dev, &mut m)?;
            args[1] = to_json(&m)?;
            Ok(r)
        }
        _ => err("NotImplemented", format!("chua port: {name}")),
    };
    match out {
        Ok(v) => to_json(&v),
        Err(e) => Err(e),
    }
}
