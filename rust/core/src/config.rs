//! Cau hinh Astryx: port rog_lcd.py (config_path, load_config, save_config,
//! _migrate), astryx_api.py (_ensure_gpu_cfg, _ensure_ssd_cfg, _fill_rig_cfg,
//! _load_rig, _load_board_meta, AstryxController._commit, _persisted_cfg,
//! _save_cfg, init) va ota.fill_cfg / _norm_ver.
//!
//! Marker cua file mau: {"$f": "nan"|"inf"|"-inf"|"-0.0"} la so thuc Python,
//! {"$b": "<hex>"} la bytes Python. Cac helper semantic (truthy, dict, len,
//! iter, int, str) giai ma marker truoc khi dung; rieng khi ghi JSON thi
//! marker "$f" thanh NaN/Infinity/-Infinity/-0.0 con "$b" bao TypeError.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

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

fn attr() -> Error {
    Error::new("AttributeError", "doi tuong khong co thuoc tinh")
}

fn ty(msg: &str) -> Error {
    Error::new("TypeError", msg)
}

fn val_err(msg: &str) -> Error {
    Error::new("ValueError", msg)
}

fn io_err(e: &std::io::Error) -> Error {
    let kind = match e.kind() {
        std::io::ErrorKind::NotFound => "FileNotFoundError",
        std::io::ErrorKind::PermissionDenied => "PermissionError",
        std::io::ErrorKind::AlreadyExists => "FileExistsError",
        std::io::ErrorKind::IsADirectory => "IsADirectoryError",
        std::io::ErrorKind::NotADirectory => "NotADirectoryError",
        _ => "OSError",
    };
    Error::new(kind, e.to_string())
}

// ------------------------------------------------------------ marker --------

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if b.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(b.len() / 2);
    let mut i = 0;
    while i < b.len() {
        let hi = hex_val(b[i])?;
        let lo = hex_val(b[i + 1])?;
        out.push(hi * 16 + lo);
        i += 2;
    }
    Some(out)
}

/// Giai ma marker so thuc dac biet cua file mau.
pub fn special_float(v: &Value) -> Option<f64> {
    if let Value::Object(m) = v {
        if m.len() == 1 {
            if let Some(Value::String(s)) = m.get("$f") {
                return match s.as_str() {
                    "nan" => Some(f64::NAN),
                    "inf" => Some(f64::INFINITY),
                    "-inf" => Some(f64::NEG_INFINITY),
                    "-0.0" => Some(-0.0),
                    _ => None,
                };
            }
        }
    }
    None
}

/// Giai ma marker bytes cua file mau.
pub fn special_bytes(v: &Value) -> Option<Vec<u8>> {
    if let Value::Object(m) = v {
        if m.len() == 1 {
            if let Some(Value::String(s)) = m.get("$b") {
                return hex_decode(s);
            }
        }
    }
    None
}

fn is_special(v: &Value) -> bool {
    special_float(v).is_some() || special_bytes(v).is_some()
}

fn float_marker(s: &str) -> Value {
    let mut m = Map::new();
    m.insert("$f".to_string(), Value::String(s.to_string()));
    Value::Object(m)
}

/// Sau khi serde_json parse file: -0.0 tro thanh marker de giong enc() cua
/// file mau (Python tra float -0.0, ban ghi ma hoa thanh {"$f":"-0.0"}).
fn normalize_parsed(v: &mut Value) {
    match v {
        Value::Number(n) => {
            if n.is_f64() {
                if let Some(x) = n.as_f64() {
                    if x == 0.0 && x.is_sign_negative() {
                        *v = float_marker("-0.0");
                    }
                }
            }
        }
        Value::Array(a) => {
            for x in a.iter_mut() {
                normalize_parsed(x);
            }
        }
        Value::Object(m) => {
            for x in m.values_mut() {
                normalize_parsed(x);
            }
        }
        _ => {}
    }
}

fn is_sem_dict(v: &Value) -> bool {
    matches!(v, Value::Object(_)) && !is_special(v)
}

fn sem_dict_ref(v: &Value) -> Option<&Map<String, Value>> {
    if is_special(v) {
        return None;
    }
    match v {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

fn sem_dict_mut(v: &mut Value) -> Option<&mut Map<String, Value>> {
    if is_special(v) {
        return None;
    }
    match v {
        Value::Object(m) => Some(m),
        _ => None,
    }
}

// ----------------------------------------------------- helper kieu Python ---

fn py_strip(s: &str) -> &str {
    s.trim_matches(|c: char| {
        c.is_whitespace() || matches!(c, '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{1f}')
    })
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => {
            if n.is_f64() {
                match n.as_f64() {
                    Some(x) => x != 0.0,
                    None => false,
                }
            } else if let Some(i) = n.as_i64() {
                i != 0
            } else if let Some(u) = n.as_u64() {
                u != 0
            } else {
                false
            }
        }
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => {
            if let Some(x) = special_float(v) {
                return x != 0.0;
            }
            if let Some(b) = special_bytes(v) {
                return !b.is_empty();
            }
            !m.is_empty()
        }
    }
}

fn is_ascii_digit(c: char) -> Option<u32> {
    if c.is_ascii_digit() {
        Some(c as u32 - '0' as u32)
    } else {
        None
    }
}

/// int(s) cua Python cho chuoi (khong tinh chu so Unicode khac ASCII).
fn parse_int_str(s: &str) -> Result<i128, Error> {
    let t = py_strip(s);
    let chars: Vec<char> = t.chars().collect();
    if chars.is_empty() {
        return Err(val_err("invalid literal for int()"));
    }
    let mut i = 0usize;
    let mut neg = false;
    if chars[0] == '+' || chars[0] == '-' {
        neg = chars[0] == '-';
        i = 1;
    }
    if i >= chars.len() {
        return Err(val_err("invalid literal for int()"));
    }
    let mut val: i128 = 0;
    let mut prev_digit = false;
    while i < chars.len() {
        let c = chars[i];
        if c == '_' {
            if !prev_digit || i + 1 >= chars.len() || is_ascii_digit(chars[i + 1]).is_none() {
                return Err(val_err("invalid literal for int()"));
            }
            prev_digit = false;
            i += 1;
            continue;
        }
        if let Some(d) = is_ascii_digit(c) {
            val = val.saturating_mul(10).saturating_add(d as i128);
            prev_digit = true;
            i += 1;
        } else {
            return Err(val_err("invalid literal for int()"));
        }
    }
    if !prev_digit {
        return Err(val_err("invalid literal for int()"));
    }
    if neg {
        Ok(-val)
    } else {
        Ok(val)
    }
}

fn parse_int_bytes(b: &[u8]) -> Result<i128, Error> {
    if b.iter().any(|x| *x >= 0x80) {
        return Err(val_err("invalid literal for int()"));
    }
    let s: String = b.iter().map(|x| *x as char).collect();
    parse_int_str(&s)
}

fn int_from_f64(x: f64) -> Result<i128, Error> {
    if x.is_nan() {
        return Err(val_err("cannot convert float NaN to integer"));
    }
    if x.is_infinite() {
        return Err(Error::new("OverflowError", "cannot convert float infinity to integer"));
    }
    let t = x.trunc();
    let max = i128::MAX as f64;
    let min = i128::MIN as f64;
    if t >= max {
        Ok(i128::MAX)
    } else if t <= min {
        Ok(i128::MIN)
    } else {
        Ok(t as i128)
    }
}

/// int(x) cua Python (bool, int, float, str; None/list/dict -> TypeError).
pub fn py_int(v: &Value) -> Result<i128, Error> {
    match v {
        Value::Null => Err(ty("int() argument must be a string, a bytes-like object or a real number, not 'NoneType'")),
        Value::Bool(b) => Ok(if *b { 1 } else { 0 }),
        Value::Number(n) => {
            if n.is_f64() {
                match n.as_f64() {
                    Some(x) => int_from_f64(x),
                    None => Err(ty("int() argument must be a number")),
                }
            } else if let Some(i) = n.as_i64() {
                Ok(i as i128)
            } else if let Some(u) = n.as_u64() {
                Ok(u as i128)
            } else {
                Err(ty("int() argument must be a number"))
            }
        }
        Value::String(s) => parse_int_str(s),
        Value::Array(_) => Err(ty("int() argument must be a string, a bytes-like object or a real number, not 'list'")),
        Value::Object(_) => {
            if let Some(x) = special_float(v) {
                return int_from_f64(x);
            }
            if let Some(b) = special_bytes(v) {
                return parse_int_bytes(&b);
            }
            Err(ty("int() argument must be a string, a bytes-like object or a real number, not 'dict'"))
        }
    }
}

/// Dung Value so nguyen tu i128.
fn int_to_value(i: i128) -> Value {
    if i >= i128::from(i64::MIN) && i <= i128::from(i64::MAX) {
        Value::Number(Number::from(i as i64))
    } else if i >= 0 && i <= u64::MAX as i128 {
        Value::Number(Number::from(i as u64))
    } else {
        match Number::from_f64(i as f64) {
            Some(n) => Value::Number(n),
            None => Value::Null,
        }
    }
}

fn is_py_printable(c: char) -> bool {
    if c == ' ' {
        return true;
    }
    if c.is_control() {
        return false;
    }
    let cp = c as u32;
    // Cac khoang Zs/Zl/Zp va Cf thong dung (gan dung isprintable cua Python).
    matches!(cp, 0x00AD | 0x1680 | 0x2000..=0x200F | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x2060..=0x2064 | 0x2066..=0x206F | 0x3000 | 0xFEFF | 0xFFF9..=0xFFFB)
        .then_some(false)
        .unwrap_or(true)
}

/// repr(str) cua Python.
pub fn py_repr_str(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::new();
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ if c == quote => {
                out.push('\\');
                out.push(c);
            }
            _ if !is_py_printable(c) => {
                let cp = c as u32;
                if cp <= 0xFF {
                    out.push_str(&format!("\\x{:02x}", cp));
                } else if cp <= 0xFFFF {
                    out.push_str(&format!("\\u{:04x}", cp));
                } else {
                    out.push_str(&format!("\\U{:08x}", cp));
                }
            }
            _ => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// repr(bytes) cua Python.
pub fn py_repr_bytes(b: &[u8]) -> String {
    let quote = if b.contains(&b'\'') && !b.contains(&b'"') { b'"' } else { b'\'' };
    let mut out = String::new();
    out.push('b');
    out.push(quote as char);
    for &x in b {
        match x {
            b'\\' => out.push_str("\\\\"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b'\t' => out.push_str("\\t"),
            _ if x == quote => {
                out.push('\\');
                out.push(x as char);
            }
            _ if (0x20..=0x7E).contains(&x) => out.push(x as char),
            _ => out.push_str(&format!("\\x{:02x}", x)),
        }
    }
    out.push(quote as char);
    out
}

/// repr(float) / str(float) cua Python.
pub fn py_float_repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".to_string();
    }
    if x.is_infinite() {
        return if x.is_sign_positive() { "inf" } else { "-inf" }.to_string();
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0.0" } else { "0.0" }.to_string();
    }
    let neg = x.is_sign_negative();
    let ax = x.abs();
    // Tim so chu so co nghia nho nhat ma van round-trip dung; Rust {:.*e}
    // lam tron half-even, tieu chi giong repr() Python (khac {:e} o cho tie).
    let mut picked: Option<(String, i32)> = None;
    for p in 1..=17usize {
        let s = format!("{:.*e}", p - 1, ax);
        let ok = s
            .parse::<f64>()
            .map(|y| y.to_bits() == ax.to_bits())
            .unwrap_or(false);
        if ok {
            if let Some((mant, exp_s)) = s.split_once('e') {
                let exp: i32 = exp_s.parse().unwrap_or(0);
                let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
                if !digits.is_empty() {
                    picked = Some((digits, exp));
                    break;
                }
            }
        }
    }
    let (mut digits, exp) = match picked {
        Some(v) => v,
        None => {
            // 17 chu so luon du; phong khi parse la.
            let s = format!("{:.16e}", ax);
            let (mant, exp_s) = match s.split_once('e') {
                Some(t) => t,
                None => return s,
            };
            let exp: i32 = exp_s.parse().unwrap_or(0);
            let digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
            (digits, exp)
        }
    };
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    if digits.is_empty() {
        return if neg { "-0.0".to_string() } else { "0.0".to_string() };
    }
    let sign = if neg { "-" } else { "" };
    if (-4..16).contains(&exp) {
        if exp >= 0 {
            let int_len = exp as usize + 1;
            if digits.len() <= int_len {
                let mut out = digits;
                for _ in out.len()..int_len {
                    out.push('0');
                }
                out.push_str(".0");
                format!("{}{}", sign, out)
            } else {
                let (a, b) = digits.split_at(int_len);
                format!("{}{}.{}", sign, a, b)
            }
        } else {
            let zeros = (-exp - 1) as usize;
            format!("{}0.{}{}", sign, "0".repeat(zeros), digits)
        }
    } else {
        let (first, rest) = digits.split_at(1);
        let mant = if rest.is_empty() {
            first.to_string()
        } else {
            format!("{}.{}", first, rest)
        };
        let esign = if exp < 0 { '-' } else { '+' };
        let ea = exp.abs();
        format!("{}{}e{}{:02}", sign, mant, esign, ea)
    }
}

/// str(x) cua Python.
pub fn py_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        _ => py_repr(v),
    }
}

/// repr(x) cua Python (str/list/dict/bytes/float/None/bool/int).
pub fn py_repr(v: &Value) -> String {
    match v {
        Value::Null => "None".to_string(),
        Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        Value::Number(n) => {
            if n.is_f64() {
                match n.as_f64() {
                    Some(x) => py_float_repr(x),
                    None => n.to_string(),
                }
            } else {
                n.to_string()
            }
        }
        Value::String(s) => py_repr_str(s),
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().map(py_repr).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(m) => {
            if let Some(x) = special_float(v) {
                return py_float_repr(x);
            }
            if let Some(b) = special_bytes(v) {
                return py_repr_bytes(&b);
            }
            let parts: Vec<String> = m
                .iter()
                .map(|(k, val)| format!("{}: {}", py_repr_str(k), py_repr(val)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

/// len(x) cua Python cho str/list/dict/bytes; con lai TypeError.
fn py_len(v: &Value) -> Result<i128, Error> {
    match v {
        Value::String(s) => Ok(s.chars().count() as i128),
        Value::Array(a) => Ok(a.len() as i128),
        Value::Object(m) => {
            if special_float(v).is_some() {
                Err(ty("object of type 'float' has no len()"))
            } else if let Some(b) = special_bytes(v) {
                Ok(b.len() as i128)
            } else {
                Ok(m.len() as i128)
            }
        }
        _ => Err(ty("object has no len()")),
    }
}

/// list(v) / vong lap for x in v cua Python.
fn py_iter_elems(v: &Value) -> Result<Vec<Value>, Error> {
    match v {
        Value::Array(a) => Ok(a.clone()),
        Value::String(s) => Ok(s.chars().map(|c| Value::String(c.to_string())).collect()),
        Value::Object(m) => {
            if special_float(v).is_some() {
                return Err(ty("'float' object is not iterable"));
            }
            if let Some(b) = special_bytes(v) {
                return Ok(b
                    .iter()
                    .map(|x| Value::Number(Number::from(*x as i64)))
                    .collect());
            }
            Ok(m.keys().map(|k| Value::String(k.clone())).collect())
        }
        _ => Err(ty("object is not iterable")),
    }
}

// ------------------------------------------------------------- JSON writer --

fn write_json_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn push_indent(out: &mut String, level: usize) {
    for _ in 0..level {
        out.push_str("  ");
    }
}

/// Ghi json.dump(..., indent=2, ensure_ascii=False). Loi giua chung (bytes)
/// de lai phan da ghi trong `out` giong Python.
fn write_json(v: &Value, level: usize, out: &mut String) -> Result<(), Error> {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => {
            if n.is_f64() {
                match n.as_f64() {
                    Some(x) => out.push_str(&py_float_repr(x)),
                    None => out.push_str(&n.to_string()),
                }
            } else {
                out.push_str(&n.to_string());
            }
        }
        Value::String(s) => write_json_string(s, out),
        Value::Array(a) => {
            if a.is_empty() {
                out.push_str("[]");
            } else {
                out.push('[');
                for (i, item) in a.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push('\n');
                    push_indent(out, level + 1);
                    write_json(item, level + 1, out)?;
                }
                out.push('\n');
                push_indent(out, level);
                out.push(']');
            }
        }
        Value::Object(m) => {
            if let Some(x) = special_float(v) {
                if x.is_nan() {
                    out.push_str("NaN");
                } else if x == f64::INFINITY {
                    out.push_str("Infinity");
                } else if x == f64::NEG_INFINITY {
                    out.push_str("-Infinity");
                } else if x == 0.0 && x.is_sign_negative() {
                    out.push_str("-0.0");
                } else {
                    out.push_str(&py_float_repr(x));
                }
            } else if special_bytes(v).is_some() {
                return Err(ty("Object of type bytes is not JSON serializable"));
            } else if m.is_empty() {
                out.push_str("{}");
            } else {
                out.push('{');
                for (i, (k, val)) in m.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push('\n');
                    push_indent(out, level + 1);
                    write_json_string(k, out);
                    out.push_str(": ");
                    write_json(val, level + 1, out)?;
                }
                out.push('\n');
                push_indent(out, level);
                out.push('}');
            }
        }
    }
    Ok(())
}

// -------------------------------------------------------- duong dan ---------

fn posix_join(a: &str, b: &str) -> String {
    if b.starts_with('/') {
        b.to_string()
    } else if a.is_empty() || a.ends_with('/') {
        format!("{}{}", a, b)
    } else {
        format!("{}/{}", a, b)
    }
}

#[cfg(unix)]
fn pwd_home() -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let uid = fs::metadata("/proc/self").ok()?.uid();
    let data = fs::read_to_string("/etc/passwd").ok()?;
    for line in data.lines() {
        let parts: Vec<&str> = line.split(':').collect();
        if parts.len() >= 6 {
            if let Ok(u) = parts[2].parse::<u32>() {
                if u == uid {
                    return Some(parts[5].to_string());
                }
            }
        }
    }
    None
}

#[cfg(not(unix))]
fn pwd_home() -> Option<String> {
    std::env::var("USERPROFILE").ok()
}

/// os.path.expanduser("~") theo kieu posixpath.
fn expanduser_tilde(env: &Map<String, Value>) -> Result<String, Error> {
    let home: Option<String> = if let Some(v) = env.get("HOME") {
        match v {
            Value::String(s) => Some(s.clone()),
            _ => return Err(attr()),
        }
    } else if let Some(h) = pwd_home() {
        Some(h)
    } else if let Ok(h) = std::env::var("HOME") {
        Some(h)
    } else {
        None
    };
    let h = match home {
        Some(x) => x,
        None => return Ok("~".to_string()),
    };
    let stripped = h.trim_end_matches('/');
    if stripped.is_empty() {
        Ok("/".to_string())
    } else {
        Ok(stripped.to_string())
    }
}

/// config_path cua rog_lcd.py voi env gia (dict APPDATA/HOME).
pub fn config_path(env: &Value) -> Result<String, Error> {
    let em = sem_dict_ref(env).ok_or_else(attr)?;
    let base: String = match em.get("APPDATA") {
        Some(v) if truthy(v) => match v {
            Value::String(s) => s.clone(),
            _ => return Err(ty("expected str, bytes or os.PathLike object")),
        },
        _ => expanduser_tilde(em)?,
    };
    let d = posix_join(&base, "RogLcdStudio");
    fs::create_dir_all(&d).map_err(|e| io_err(&e))?;
    Ok(posix_join(&d, "config.json"))
}

// ------------------------------------------------------------ cau hinh ------

fn jstr(s: &str) -> Value {
    Value::String(s.to_string())
}

fn jint(i: i64) -> Value {
    Value::Number(Number::from(i))
}

fn jfloat(x: f64) -> Value {
    match Number::from_f64(x) {
        Some(n) => Value::Number(n),
        None => Value::Null,
    }
}

fn jbool(b: bool) -> Value {
    Value::Bool(b)
}

fn jarr(vals: Vec<Value>) -> Value {
    Value::Array(vals)
}

fn default_rows() -> Value {
    let empty_row = || {
        let mut m = Map::new();
        m.insert("label".to_string(), jstr(""));
        m.insert("sensor".to_string(), jstr(""));
        m.insert("fmt".to_string(), jstr("{:.0f}"));
        Value::Object(m)
    };
    let mut r1 = Map::new();
    r1.insert("label".to_string(), jstr("CPU"));
    r1.insert(
        "sensor".to_string(),
        jstr("[Tổng hợp] CPU Package (Tctl/Tdie)"),
    );
    r1.insert("fmt".to_string(), jstr("{:.0f}"));
    let mut r2 = Map::new();
    r2.insert("label".to_string(), jstr("RAM"));
    r2.insert(
        "sensor".to_string(),
        jstr("[Tổng hợp] RAM nóng nhất (SPD Hub)"),
    );
    r2.insert("fmt".to_string(), jstr("{:.1f}"));
    jarr(vec![
        Value::Object(r1),
        Value::Object(r2),
        empty_row(),
        empty_row(),
        empty_row(),
        empty_row(),
    ])
}

/// DEFAULT_CONFIG cua rog_lcd.py.
pub fn default_config() -> Value {
    let mut cfg = Map::new();
    cfg.insert("pid".to_string(), jint(0x1D93));
    cfg.insert("mode".to_string(), jint(2));
    cfg.insert("mode_index".to_string(), jint(0));
    cfg.insert("brightness".to_string(), jint(80));
    cfg.insert("standby_wallpaper".to_string(), jbool(false));
    cfg.insert("close_to_tray".to_string(), jbool(true));

    let mut image = Map::new();
    image.insert("path".to_string(), jstr(""));
    image.insert("fit".to_string(), jstr("cover"));
    image.insert("rotate".to_string(), jint(0));
    image.insert("quality".to_string(), jint(90));
    image.insert("slot".to_string(), jint(0));
    cfg.insert("image".to_string(), Value::Object(image));

    let mut slideshow = Map::new();
    slideshow.insert("paths".to_string(), jarr(Vec::new()));
    slideshow.insert("base_slot".to_string(), jint(100));
    slideshow.insert("max_frames".to_string(), jint(30));
    slideshow.insert("fps".to_string(), jint(5));
    cfg.insert("slideshow".to_string(), Value::Object(slideshow));

    let mut live = Map::new();
    live.insert("source".to_string(), jstr("lhm"));
    live.insert("cpu_interval".to_string(), jfloat(1.0));
    live.insert("ram_interval".to_string(), jfloat(10.0));
    live.insert("layout".to_string(), jstr("2 dòng"));
    live.insert("theme".to_string(), jint(0));
    live.insert("interval".to_string(), jfloat(1.0));
    live.insert("rows".to_string(), default_rows());
    cfg.insert("live".to_string(), Value::Object(live));

    Value::Object(cfg)
}

const LEGACY: [(&str, &str); 4] = [
    (
        "[Tong hop] CPU Package (Tctl/Tdie)",
        "[Tổng hợp] CPU Package (Tctl/Tdie)",
    ),
    (
        "[Tong hop] RAM nong nhat (SPD Hub)",
        "[Tổng hợp] RAM nóng nhất (SPD Hub)",
    ),
    ("[Tu doc] ", "[Tự đọc] "),
    ("[Co ban] ", "[Cơ bản] "),
];

const LEGACY_MODE_OLD: &str = "Theo nhiet do";
const LEGACY_MODE_NEW: &str = "Theo nhiệt độ";

fn fix_sensor(k: &Value) -> Value {
    if let Value::String(s) = k {
        for (old, new) in LEGACY.iter() {
            if let Some(rest) = s.strip_prefix(old) {
                let mut out = String::from(*new);
                out.push_str(rest);
                return Value::String(out);
            }
        }
        return k.clone();
    }
    k.clone()
}

/// Kiem tra x in _LEGACY_MODE; loi unhashable khi x la list/dict thuong.
fn legacy_mode_lookup(v: &Value) -> Result<Option<&'static str>, Error> {
    match v {
        Value::String(s) => Ok(if s == LEGACY_MODE_OLD {
            Some(LEGACY_MODE_NEW)
        } else {
            None
        }),
        Value::Array(_) => Err(ty("unhashable type: 'list'")),
        Value::Object(_) => {
            if special_float(v).is_some() || special_bytes(v).is_some() {
                Ok(None)
            } else {
                Err(ty("unhashable type: 'dict'"))
            }
        }
        _ => Ok(None),
    }
}

/// _migrate cua rog_lcd.py: sua cfg tai cho va tra lai chinh cfg do.
pub fn migrate(cfg: &mut Value) -> Result<Value, Error> {
    let root = sem_dict_mut(cfg).ok_or_else(attr)?;

    // for r in cfg.get("live", {}).get("rows", [])
    if let Some(live) = root.get_mut("live") {
        let lm = sem_dict_mut(live).ok_or_else(attr)?;
        if let Some(rows) = lm.get_mut("rows") {
            match rows {
                Value::Array(arr) => {
                    for r in arr.iter_mut() {
                        let rm = sem_dict_mut(r).ok_or_else(attr)?;
                        let old = rm
                            .get("sensor")
                            .cloned()
                            .unwrap_or_else(|| Value::String(String::new()));
                        let new = fix_sensor(&old);
                        rm.insert("sensor".to_string(), new);
                    }
                }
                other => {
                    // for r in rows: float/so -> TypeError; chuoi/dict/bytes
                    // rong thi khong lap lan nao; khac rong thi phan tu dau
                    // khong phai dict -> AttributeError.
                    if special_float(other).is_some() {
                        return Err(ty("'float' object is not iterable"));
                    } else if let Some(b) = special_bytes(other) {
                        if !b.is_empty() {
                            return Err(attr());
                        }
                    } else if let Value::Object(m) = other {
                        if !m.is_empty() {
                            return Err(attr());
                        }
                    } else if let Value::String(s) = other {
                        if !s.is_empty() {
                            return Err(attr());
                        }
                    } else {
                        return Err(ty("object is not iterable"));
                    }
                }
            }
        }
    }

    // g = cfg.get("gpu") or {}
    if let Some(gv) = root.get_mut("gpu") {
        if truthy(gv) {
            let gm = sem_dict_mut(gv).ok_or_else(attr)?;
            // temp_led.source
            if let Some(tl) = gm.get_mut("temp_led") {
                if is_sem_dict(tl) {
                    let tm = sem_dict_mut(tl).ok_or_else(attr)?;
                    let old = tm.get("source").cloned().unwrap_or(Value::Null);
                    let new = fix_sensor(&old);
                    tm.insert("source".to_string(), new);
                }
            }
            // rgb_mode
            let rgb = gm.get("rgb_mode").cloned().unwrap_or(Value::Null);
            if let Some(newm) = legacy_mode_lookup(&rgb)? {
                gm.insert("rgb_mode".to_string(), Value::String(newm.to_string()));
            }
            // rgb_zones
            if let Some(zones) = gm.get_mut("rgb_zones") {
                if truthy(zones) {
                    match zones {
                        Value::Array(arr) => {
                            for z in arr.iter_mut() {
                                let zm = sem_dict_mut(z).ok_or_else(attr)?;
                                let old = zm.get("mode").cloned().unwrap_or(Value::Null);
                                if let Some(newm) = legacy_mode_lookup(&old)? {
                                    zm.insert(
                                        "mode".to_string(),
                                        Value::String(newm.to_string()),
                                    );
                                }
                            }
                        }
                        other => {
                            if special_float(other).is_some() {
                                return Err(ty("'float' object is not iterable"));
                            }
                            if special_bytes(other).is_some()
                                || matches!(other, Value::String(_))
                                || matches!(other, Value::Object(_))
                            {
                                return Err(attr());
                            }
                            return Err(ty("object is not iterable"));
                        }
                    }
                }
            }
        }
    }

    // lv = cfg.get("live", {})
    if let Some(lv) = root.get_mut("live") {
        let lm = sem_dict_mut(lv).ok_or_else(attr)?;
        if let Some(layout) = lm.get_mut("layout") {
            if let Value::String(s) = layout {
                let new = s.replace(" dong", " dòng").replace("Nhieu", "Nhiều");
                *layout = Value::String(new);
            }
        }
    }

    Ok(cfg.clone())
}

// --------------------------------------------------------- load / save ------

/// load_config cua rog_lcd.py: doc path, tron nong cap 1 vao mac dinh.
/// Moi loi doc/parse bi nuot; loi _migrate thi tra Err.
pub fn load_config(path: &Path) -> Result<Value, Error> {
    let mut cfg = default_config();
    if let Ok(bytes) = fs::read(path) {
        if let Ok(text) = String::from_utf8(bytes) {
            if let Ok(mut user) = serde_json::from_str::<Value>(&text) {
                normalize_parsed(&mut user);
                if let Some(um) = sem_dict_ref(&user) {
                    let root = match sem_dict_mut(&mut cfg) {
                        Some(m) => m,
                        None => return migrate(&mut cfg),
                    };
                    for (k, v) in um.iter() {
                        let merge = match (is_sem_dict(v), root.get(k).map(is_sem_dict)) {
                            (true, Some(true)) => true,
                            _ => false,
                        };
                        if merge {
                            if let Some(Value::Object(target)) = root.get_mut(k) {
                                if let Value::Object(vm) = v {
                                    for (vk, vv) in vm.iter() {
                                        target.insert(vk.clone(), vv.clone());
                                    }
                                }
                            }
                        } else {
                            root.insert(k.clone(), v.clone());
                        }
                    }
                }
            }
        }
    }
    migrate(&mut cfg)
}

/// save_config cua rog_lcd.py: json.dump(indent=2, ensure_ascii=False).
pub fn save_config(cfg: &Value, path: &Path) -> Result<(), Error> {
    let mut file = fs::File::create(path).map_err(|e| io_err(&e))?;
    let mut buf = String::new();
    let res = write_json(cfg, 0, &mut buf);
    if cfg!(windows) {
        buf = buf.replace('\n', "\r\n");
    }
    if let Err(e) = file.write_all(buf.as_bytes()).and_then(|_| file.flush()) {
        return Err(io_err(&e));
    }
    res?;
    Ok(())
}

// -------------------------------------------------------------- trong so -----

fn gpu_default_items() -> Vec<(&'static str, Value)> {
    vec![
        ("lcd_mode", jint(0)),
        ("image", jstr("")),
        ("fit", jstr("cover")),
        ("text", jstr("ROG|5090")),
        ("text_size", jint(40)),
        ("rainbow", jbool(true)),
        ("gif", jstr("")),
        ("gif_max_frames", jint(120)),
        ("dash_mask", jint(0x01 | 0x80)),
        ("dash_interval", jint(3)),
        ("feed", jbool(true)),
        ("carousel", jarr(vec![jint(0), jint(3), jint(5)])),
        ("carousel_interval", jint(5)),
        ("rgb_mode", jstr("Static")),
        (
            "rgb_colors",
            jarr(vec![jstr("#ff4000"), jstr("#00a0ff"), jstr("#ffffff")]),
        ),
        ("rgb_speed", jint(3)),
        ("rgb_brightness", jint(10)),
    ]
}

fn temp_led_default_items() -> Vec<(&'static str, Value)> {
    vec![
        ("source", jstr("gpu")),
        ("t_low", jfloat(35.0)),
        ("t_high", jfloat(60.0)),
        ("interval", jfloat(2.0)),
        ("smooth", jfloat(0.35)),
    ]
}

fn default_zone_map() -> Value {
    jarr(vec![
        jarr(vec![jint(1)]),
        jarr(vec![jint(2)]),
        jarr(vec![jint(0)]),
        jarr(vec![jint(3)]),
        jarr(vec![jint(5)]),
    ])
}

fn make_zone(
    mode: &Value,
    colors: Vec<Value>,
    speed: &Value,
    brightness: &Value,
) -> Value {
    let mut z = Map::new();
    z.insert("mode".to_string(), mode.clone());
    z.insert("colors".to_string(), jarr(colors));
    z.insert("speed".to_string(), speed.clone());
    z.insert("brightness".to_string(), brightness.clone());
    z.insert("off".to_string(), jbool(false));
    Value::Object(z)
}

/// _ensure_gpu_cfg cua astryx_api.py; tra cfg["gpu"].
pub fn ensure_gpu_cfg(cfg: &mut Value) -> Result<Value, Error> {
    let root_is_ok = sem_dict_mut(cfg).is_some();
    if !root_is_ok {
        return Err(attr());
    }
    {
        let root = match sem_dict_mut(cfg) {
            Some(m) => m,
            None => return Err(attr()),
        };
        if !root.contains_key("gpu") {
            root.insert("gpu".to_string(), Value::Object(Map::new()));
        }
    }
    let root = match sem_dict_mut(cfg) {
        Some(m) => m,
        None => return Err(attr()),
    };
    let gv = root.get_mut("gpu").ok_or_else(attr)?;
    let gm = sem_dict_mut(gv).ok_or_else(attr)?;
    for (k, v) in gpu_default_items() {
        if !gm.contains_key(k) {
            gm.insert(k.to_string(), v);
        }
    }
    if !gm.contains_key("temp_led") {
        gm.insert("temp_led".to_string(), Value::Object(Map::new()));
    }
    {
        let tlv = gm.get_mut("temp_led").ok_or_else(attr)?;
        let tm = sem_dict_mut(tlv).ok_or_else(attr)?;
        for (k, v) in temp_led_default_items() {
            if !tm.contains_key(k) {
                tm.insert(k.to_string(), v);
            }
        }
    }

    // rgb_zones
    let zones_wrong: bool = match gm.get("rgb_zones") {
        None => true,
        Some(z) => py_len(z)? != 5,
    };
    let rgb_mode = gm
        .get("rgb_mode")
        .cloned()
        .ok_or_else(|| Error::new("KeyError", "rgb_mode"))?;
    let rgb_colors = gm
        .get("rgb_colors")
        .cloned()
        .ok_or_else(|| Error::new("KeyError", "rgb_colors"))?;
    let rgb_speed = gm
        .get("rgb_speed")
        .cloned()
        .ok_or_else(|| Error::new("KeyError", "rgb_speed"))?;
    let rgb_brightness = gm
        .get("rgb_brightness")
        .cloned()
        .ok_or_else(|| Error::new("KeyError", "rgb_brightness"))?;
    if zones_wrong {
        let mut zones: Vec<Value> = Vec::with_capacity(5);
        for _ in 0..5 {
            let colors = py_iter_elems(&rgb_colors)?;
            zones.push(make_zone(
                &rgb_mode,
                colors,
                &rgb_speed,
                &rgb_brightness,
            ));
        }
        gm.insert("rgb_zones".to_string(), Value::Array(zones));
    } else {
        let zv = gm.get_mut("rgb_zones").ok_or_else(attr)?;
        match zv {
            Value::Array(arr) => {
                for z in arr.iter_mut() {
                    let zm = sem_dict_mut(z).ok_or_else(attr)?;
                    if !zm.contains_key("mode") {
                        zm.insert("mode".to_string(), rgb_mode.clone());
                    }
                    let colors = py_iter_elems(&rgb_colors)?;
                    if !zm.contains_key("colors") {
                        zm.insert("colors".to_string(), Value::Array(colors));
                    }
                    if !zm.contains_key("speed") {
                        zm.insert("speed".to_string(), rgb_speed.clone());
                    }
                    if !zm.contains_key("brightness") {
                        zm.insert("brightness".to_string(), rgb_brightness.clone());
                    }
                    if !zm.contains_key("off") {
                        zm.insert("off".to_string(), jbool(false));
                    }
                }
            }
            _ => return Err(attr()),
        }
    }

    if !gm.contains_key("rgb_sync") {
        gm.insert("rgb_sync".to_string(), jbool(true));
    }
    if !gm.contains_key("rgb_zone_map") {
        gm.insert("rgb_zone_map".to_string(), default_zone_map());
    }
    let map_len = match gm.get("rgb_zone_map") {
        Some(v) => py_len(v)?,
        None => 0,
    };
    if map_len != 5 {
        gm.insert("rgb_zone_map".to_string(), default_zone_map());
    }

    Ok(root.get("gpu").cloned().unwrap_or(Value::Null))
}

/// _ensure_ssd_cfg cua astryx_api.py; tra cfg["ssd"].
pub fn ensure_ssd_cfg(cfg: &mut Value) -> Result<Value, Error> {
    let root = sem_dict_mut(cfg).ok_or_else(attr)?;
    if !root.contains_key("ssd") {
        root.insert("ssd".to_string(), Value::Object(Map::new()));
    }
    let sv = root.get_mut("ssd").ok_or_else(attr)?;
    let sm = sem_dict_mut(sv).ok_or_else(attr)?;

    let alert_on_val = sm.get("alert_on").cloned().unwrap_or(Value::Bool(false));
    let alert_on = truthy(&alert_on_val);
    sm.insert("alert_on".to_string(), jbool(alert_on));

    let alert_c_val = sm
        .get("alert_c")
        .cloned()
        .unwrap_or_else(|| jint(70));
    let alert_c = match py_int(&alert_c_val) {
        Ok(v) => v.clamp(40, 95),
        Err(e) if e.kind == "TypeError" || e.kind == "ValueError" => 70,
        Err(e) => return Err(e),
    };
    sm.insert("alert_c".to_string(), int_to_value(alert_c));

    let sel_val = sm
        .get("sel")
        .cloned()
        .unwrap_or_else(|| Value::String(String::new()));
    let sel = if truthy(&sel_val) {
        py_str(&sel_val)
    } else {
        String::new()
    };
    sm.insert("sel".to_string(), Value::String(sel));

    Ok(root.get("ssd").cloned().unwrap_or(Value::Null))
}

fn rig_default() -> Value {
    let mut m = Map::new();
    m.insert("title".to_string(), jstr("BATTLESTATION"));
    m.insert(
        "subtitle".to_string(),
        jstr("Custom water loop  |  QHD 280 Hz"),
    );
    let items = vec![
        vec![
            jstr("CPU"),
            jstr("AMD Ryzen 9 9950X3D"),
            jstr("16C / 32T"),
        ],
        vec![
            jstr("MAINBOARD"),
            jstr("ROG Crosshair X870E Glacial"),
            jstr("ASUS | AM5 | 5\" LCD"),
        ],
        vec![
            jstr("GPU"),
            jstr("ROG Astral RTX 5080"),
            jstr("16 GB GDDR7 | Tản nước"),
        ],
        vec![
            jstr("MEMORY"),
            jstr("Colorful 32 GB (2 x 16 GB)"),
            jstr("DDR5-6000"),
        ],
        vec![
            jstr("DISPLAY"),
            jstr("27\" QHD 280 Hz"),
            jstr("2560 x 1440"),
        ],
    ]
    .into_iter()
    .map(jarr)
    .collect();
    m.insert("items".to_string(), jarr(items));
    m.insert(
        "badges".to_string(),
        jarr(vec![
            jstr("9950X3D"),
            jstr("32 GB DDR5-6000"),
            jstr("RTX 5080"),
            jstr("Custom loop"),
        ]),
    );
    Value::Object(m)
}

fn board_meta_default() -> Value {
    let mut m = Map::new();
    m.insert(
        "quad".to_string(),
        jarr(vec![
            jarr(vec![jfloat(19.53), jfloat(74.0)]),
            jarr(vec![jfloat(167.47), jfloat(74.0)]),
            jarr(vec![jfloat(167.47), jfloat(337.0)]),
            jarr(vec![jfloat(19.53), jfloat(337.0)]),
        ]),
    );
    m.insert("size".to_string(), jarr(vec![jint(637), jint(707)]));
    Value::Object(m)
}

fn read_json_or(root: &Path, name: &str, default: fn() -> Value) -> Value {
    let p = root.join(name);
    let parsed = match fs::read(&p) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => serde_json::from_str::<Value>(&text).ok().map(|mut v| {
                normalize_parsed(&mut v);
                v
            }),
            Err(_) => None,
        },
        Err(_) => None,
    };
    parsed.unwrap_or_else(default)
}

/// Doc root/rig.json; moi loi -> dict mac dinh.
pub fn load_rig(root: &Path) -> Value {
    read_json_or(root, "rig.json", rig_default)
}

/// Doc root/board_glacial.json; moi loi -> dict mac dinh.
pub fn load_board_meta(root: &Path) -> Value {
    read_json_or(root, "board_glacial.json", board_meta_default)
}

/// _fill_rig_cfg cua astryx_api.py.
pub fn fill_rig_cfg(cfg: &mut Value) -> Result<Value, Error> {
    let root = sem_dict_mut(cfg).ok_or_else(attr)?;
    let val = root.get("rig_auto").cloned().unwrap_or(Value::Bool(true));
    let out = match val {
        Value::Bool(b) => Value::Bool(b),
        other => jbool(truthy(&other)),
    };
    root.insert("rig_auto".to_string(), out);
    Ok(cfg.clone())
}

/// _norm_ver cua ota.py.
fn norm_ver(s: &str) -> String {
    let t = py_strip(s);
    if t.starts_with('v') || t.starts_with('V') {
        t[1..].to_string()
    } else {
        t.to_string()
    }
}

/// ota.fill_cfg: dam bao cfg["update"] hop le; tra cfg["update"].
pub fn ota_fill_cfg(cfg: &mut Value) -> Result<Value, Error> {
    let root = sem_dict_mut(cfg).ok_or_else(attr)?;
    if !root.contains_key("update") {
        root.insert("update".to_string(), Value::Object(Map::new()));
    }
    let need_reset = match root.get("update") {
        Some(v) => !is_sem_dict(v),
        None => false,
    };
    if need_reset {
        root.insert("update".to_string(), Value::Object(Map::new()));
    }
    let uv = match root.get_mut("update") {
        Some(v) => v,
        None => return Err(attr()),
    };
    let um = sem_dict_mut(uv).ok_or_else(attr)?;

    let ac = um.get("auto_check").cloned();
    if !matches!(ac, Some(Value::Bool(_))) {
        um.insert("auto_check".to_string(), jbool(true));
    }

    let sv = um.get("skip_version").cloned().unwrap_or(Value::Null);
    let sv_out = match &sv {
        Value::String(s) => norm_ver(s),
        _ => String::new(),
    };
    um.insert("skip_version".to_string(), Value::String(sv_out));

    let lc_val = um.get("last_check").cloned().unwrap_or(Value::Null);
    let lc_raw: i128 = if truthy(&lc_val) {
        match py_int(&lc_val) {
            Ok(v) => v,
            Err(e) if e.kind == "TypeError" || e.kind == "ValueError" => 0,
            Err(e) => return Err(e),
        }
    } else {
        0
    };
    let lc = if lc_raw < 0 { 0 } else { lc_raw };
    um.insert("last_check".to_string(), int_to_value(lc));

    let nv = um.get("notified_version").cloned().unwrap_or(Value::Null);
    let nv_out = match &nv {
        Value::String(s) => norm_ver(s),
        _ => String::new(),
    };
    um.insert("notified_version".to_string(), Value::String(nv_out));

    Ok(Value::Object(um.clone()))
}

const UI_SKINS: [&str; 4] = ["rog", "glacial", "astral", "classic"];

/// init cua AstryxController.__init__ (phan cau hinh).
pub fn init_cfg(cfg: &mut Value) -> Result<Value, Error> {
    {
        let root = sem_dict_mut(cfg).ok_or_else(attr)?;
        if !root.contains_key("ui_theme") {
            root.insert("ui_theme".to_string(), jstr("system"));
        }
        let skin = root.get("ui_skin").cloned().unwrap_or(Value::Null);
        let valid = match &skin {
            Value::String(s) => UI_SKINS.iter().any(|x| *x == s.as_str()),
            _ => false,
        };
        if !valid {
            root.insert("ui_skin".to_string(), jstr("rog"));
        }
    }
    fill_rig_cfg(cfg)?;
    // aura::fill_cfg nhan Val noi bo; eval "fill_cfg" la cua cong Value
    // nhung van goi lai dung aura::fill_cfg ben trong aura.rs.
    {
        let mut tmp = vec![cfg.clone()];
        crate::aura::eval("fill_cfg", &mut tmp).map_err(|e| Error::new(e.kind, e.msg))?;
        if let Some(v) = tmp.into_iter().next() {
            *cfg = v;
        }
    }
    let count = jint(7);
    crate::fan::fill_cfg(cfg, &count).map_err(|e| Error::new(e.kind, e.msg))?;
    crate::ram_led::fill_cfg(cfg).map_err(|e| Error::new(e.kind, e.msg))?;
    ensure_gpu_cfg(cfg)?;
    ensure_ssd_cfg(cfg)?;
    crate::water::fill_cfg(cfg).map_err(|e| Error::new(e.kind, e.msg))?;
    crate::turzx_cfg::fill_cfg(cfg).map_err(|e| Error::new(e.kind, e.msg))?;
    ota_fill_cfg(cfg)?;
    Ok(cfg.clone())
}

// ------------------------------------------------------------ Store ---------

pub struct Store {
    pub cfg: Value,
    pub applied: Value,
}

impl Store {
    /// Goi init_cfg(cfg), roi applied = deepcopy(cfg).
    pub fn new(cfg: Value) -> Result<Store, Error> {
        let mut cfg = cfg;
        init_cfg(&mut cfg)?;
        let applied = cfg.clone();
        Ok(Store { cfg, applied })
    }

    pub fn from_parts(cfg: Value, applied: Value) -> Store {
        Store { cfg, applied }
    }

    /// AstryxController._commit.
    pub fn commit(&mut self, what: &str) -> Result<(), Error> {
        if matches!(what, "mb_led" | "mb_fan" | "ssd" | "ram_led" | "turzx" | "water") {
            let val = {
                let cm = sem_dict_ref(&self.cfg).ok_or_else(attr)?;
                cm.get(what)
                    .cloned()
                    .unwrap_or_else(|| Value::Object(Map::new()))
            };
            let am = sem_dict_mut(&mut self.applied)
                .ok_or_else(|| ty("doi tuong khong ho tro gan khoa"))?;
            am.insert(what.to_string(), val);
            return Ok(());
        }
        let src = ensure_gpu_cfg(&mut self.cfg)?;
        let src_map = sem_dict_ref(&src).ok_or_else(attr)?;
        let want_led = what == "gpu_led";
        let is_led = |k: &str| k.starts_with("rgb_") || k.starts_with("temp_led");
        let am = sem_dict_mut(&mut self.applied).ok_or_else(attr)?;
        if !am.contains_key("gpu") {
            am.insert("gpu".to_string(), Value::Object(Map::new()));
        }
        let dv = am.get_mut("gpu").ok_or_else(attr)?;
        for (k, v) in src_map.iter() {
            if is_led(k) == want_led {
                let dm = sem_dict_mut(dv).ok_or_else(|| ty("doi tuong khong ho tro gan khoa"))?;
                dm.insert(k.clone(), v.clone());
            }
        }
        Ok(())
    }

    /// AstryxController._persisted_cfg.
    pub fn persisted(&self) -> Result<Value, Error> {
        let mut out = self.cfg.clone();
        for k in ["mb_led", "mb_fan", "ram_led", "gpu", "ssd", "turzx", "water"] {
            if membership_in(&self.applied, k)? {
                let val = match sem_dict_ref(&self.applied) {
                    Some(m) => m
                        .get(k)
                        .cloned()
                        .ok_or_else(|| Error::new("KeyError", k))?,
                    None => return Err(ty("chi so chuoi khong hop le")),
                };
                let om = sem_dict_mut(&mut out)
                    .ok_or_else(|| ty("doi tuong khong ho tro gan khoa"))?;
                om.insert(k.to_string(), val);
            }
        }
        Ok(out)
    }

    /// AstryxController._save_cfg: tu bat moi loi, khong tra Result.
    pub fn save(&self, path: &Path) {
        if let Ok(cfg) = self.persisted() {
            let _ = save_config(&cfg, path);
        }
    }
}

/// k in applied cua Python.
fn membership_in(applied: &Value, k: &str) -> Result<bool, Error> {
    match applied {
        Value::Array(a) => Ok(a
            .iter()
            .any(|e| matches!(e, Value::String(s) if s == k))),
        Value::String(s) => Ok(s.contains(k)),
        Value::Object(m) => {
            if special_float(applied).is_some() {
                Err(ty("argument of type 'float' is not iterable"))
            } else if special_bytes(applied).is_some() {
                Err(ty("a bytes-like object is required, not 'str'"))
            } else {
                Ok(m.contains_key(k))
            }
        }
        _ => Err(ty("argument is not iterable")),
    }
}

// --------------------------------------------------------------- eval -------

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_temp_file() -> PathBuf {
    loop {
        let n = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
        let p = std::env::temp_dir().join(format!(
            "astryx_cfg_{}_{}.json",
            std::process::id(),
            n
        ));
        if !p.exists() {
            return p;
        }
    }
}

fn unique_temp_dir() -> Result<PathBuf, Error> {
    loop {
        let n = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
        let p = std::env::temp_dir().join(format!(
            "astryx_cfg_dir_{}_{}",
            std::process::id(),
            n
        ));
        match fs::create_dir(&p) {
            Ok(()) => return Ok(p),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(io_err(&e)),
        }
    }
}

fn arg<'a>(args: &'a [Value], i: usize) -> Result<&'a Value, Error> {
    args.get(i).ok_or_else(|| ty("thieu tham so"))
}

fn arg_mut<'a>(args: &'a mut [Value], i: usize) -> Result<&'a mut Value, Error> {
    args.get_mut(i).ok_or_else(|| ty("thieu tham so"))
}

/// Goi ham cau hinh theo ten (cho test parity).
pub fn eval(name: &str, args: &mut [Value]) -> Result<Value, Error> {
    match name {
        "config_path" => {
            let env = arg(args, 0)?;
            let p = config_path(env)?;
            Ok(Value::String(p))
        }
        "migrate" => {
            let cfg = arg_mut(args, 0)?;
            migrate(cfg)
        }
        "load_config_text" => {
            let a = arg(args, 0)?.clone();
            match a {
                Value::Null => {
                    let p = unique_temp_file();
                    load_config(&p)
                }
                Value::String(text) => {
                    let p = unique_temp_file();
                    if let Err(e) = fs::write(&p, text.as_bytes()) {
                        return Err(io_err(&e));
                    }
                    let res = load_config(&p);
                    let _ = fs::remove_file(&p);
                    res
                }
                _ => Err(ty("text phai la chuoi hoac null")),
            }
        }
        "save_config_text" => {
            let a = arg(args, 0)?.clone();
            let p = unique_temp_file();
            let res = save_config(&a, &p);
            if let Err(e) = res {
                let _ = fs::remove_file(&p);
                return Err(e);
            }
            let text = match fs::read_to_string(&p) {
                Ok(t) => t,
                Err(e) => {
                    let _ = fs::remove_file(&p);
                    return Err(io_err(&e));
                }
            };
            let _ = fs::remove_file(&p);
            Ok(Value::String(text))
        }
        "load_save_text" => {
            let a = arg(args, 0)?.clone();
            let p = unique_temp_file();
            match &a {
                Value::Null => {}
                Value::String(text) => {
                    if let Err(e) = fs::write(&p, text.as_bytes()) {
                        return Err(io_err(&e));
                    }
                }
                _ => return Err(ty("text phai la chuoi hoac null")),
            }
            let loaded = match load_config(&p) {
                Ok(v) => v,
                Err(e) => {
                    let _ = fs::remove_file(&p);
                    return Err(e);
                }
            };
            if let Err(e) = save_config(&loaded, &p) {
                let _ = fs::remove_file(&p);
                return Err(e);
            }
            let text = match fs::read_to_string(&p) {
                Ok(t) => t,
                Err(e) => {
                    let _ = fs::remove_file(&p);
                    return Err(io_err(&e));
                }
            };
            let _ = fs::remove_file(&p);
            Ok(Value::String(text))
        }
        "ensure_gpu_cfg" => {
            let cfg = arg_mut(args, 0)?;
            ensure_gpu_cfg(cfg)
        }
        "ensure_ssd_cfg" => {
            let cfg = arg_mut(args, 0)?;
            ensure_ssd_cfg(cfg)
        }
        "load_rig_text" => {
            let a = arg(args, 0)?.clone();
            let dir = unique_temp_dir()?;
            let res = match &a {
                Value::Null => load_rig(&dir),
                Value::String(text) => match fs::write(dir.join("rig.json"), text.as_bytes()) {
                    Ok(()) => load_rig(&dir),
                    Err(e) => {
                        let _ = fs::remove_dir_all(&dir);
                        return Err(io_err(&e));
                    }
                },
                _ => {
                    let _ = fs::remove_dir_all(&dir);
                    return Err(ty("text phai la chuoi hoac null"));
                }
            };
            let _ = fs::remove_dir_all(&dir);
            Ok(res)
        }
        "load_board_meta_text" => {
            let a = arg(args, 0)?.clone();
            let dir = unique_temp_dir()?;
            let res = match &a {
                Value::Null => load_board_meta(&dir),
                Value::String(text) => {
                    match fs::write(dir.join("board_glacial.json"), text.as_bytes()) {
                        Ok(()) => load_board_meta(&dir),
                        Err(e) => {
                            let _ = fs::remove_dir_all(&dir);
                            return Err(io_err(&e));
                        }
                    }
                }
                _ => {
                    let _ = fs::remove_dir_all(&dir);
                    return Err(ty("text phai la chuoi hoac null"));
                }
            };
            let _ = fs::remove_dir_all(&dir);
            Ok(res)
        }
        "fill_rig_cfg" => {
            let cfg = arg_mut(args, 0)?;
            fill_rig_cfg(cfg)
        }
        "ota_fill_cfg" => {
            let cfg = arg_mut(args, 0)?;
            ota_fill_cfg(cfg)
        }
        "init_cfg" => {
            let cfg = arg_mut(args, 0)?;
            init_cfg(cfg)
        }
        "store_commit" => {
            let cfg = arg(args, 0)?.clone();
            let applied = arg(args, 1)?.clone();
            let what_v = arg(args, 2)?.clone();
            let what = match what_v {
                Value::String(s) => s,
                other => py_str(&other),
            };
            let mut store = Store::from_parts(cfg, applied);
            store.commit(&what)?;
            let mut out = Map::new();
            out.insert("cfg".to_string(), store.cfg);
            out.insert("applied".to_string(), store.applied);
            Ok(Value::Object(out))
        }
        "store_persisted" => {
            let cfg = arg(args, 0)?.clone();
            let applied = arg(args, 1)?.clone();
            let store = Store::from_parts(cfg, applied);
            store.persisted()
        }
        "store_flow" => {
            let cfg = arg(args, 0)?.clone();
            let applied = arg(args, 1)?.clone();
            let what_list = arg(args, 2)?.clone();
            let elems = py_iter_elems(&what_list)?;
            let mut store = Store::from_parts(cfg, applied);
            for e in elems {
                let what = match e {
                    Value::String(s) => s,
                    other => py_str(&other),
                };
                store.commit(&what)?;
            }
            let p = unique_temp_file();
            store.save(&p);
            let file_val = match fs::read(&p) {
                Ok(bytes) => match String::from_utf8(bytes) {
                    Ok(s) => Value::String(s),
                    Err(_) => Value::Null,
                },
                Err(_) => Value::Null,
            };
            let _ = fs::remove_file(&p);
            let mut out = Map::new();
            out.insert("cfg".to_string(), store.cfg);
            out.insert("applied".to_string(), store.applied);
            out.insert("file".to_string(), file_val);
            Ok(Value::Object(out))
        }
        other => Err(Error::new(
            "AttributeError",
            format!("module 'config' has no attribute '{}'", other),
        )),
    }
}
