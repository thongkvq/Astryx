//! Vong dem gia tri cho graph - port class History cua turzx_screen.py.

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

fn err(kind: &'static str) -> Error {
    Error::new(kind, "")
}

// ------------------------------------------------------ ma hoa JSON kieu ---

fn float_marker(s: &str) -> Value {
    let mut m = Map::new();
    m.insert("$f".to_string(), Value::String(s.to_string()));
    Value::Object(m)
}

fn special_float(v: &Value) -> Option<f64> {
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

fn encode_f64(x: f64) -> Value {
    if x.is_nan() {
        return float_marker("nan");
    }
    if x == f64::INFINITY {
        return float_marker("inf");
    }
    if x == f64::NEG_INFINITY {
        return float_marker("-inf");
    }
    if x == 0.0 && x.is_sign_negative() {
        return float_marker("-0.0");
    }
    match Number::from_f64(x) {
        Some(n) => Value::Number(n),
        None => Value::Null,
    }
}

// ------------------------------------------------------ chuoi / so Python ---

fn py_isspace(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}')
}

fn py_strip(s: &str) -> &str {
    s.trim_matches(py_isspace)
}

fn py_truthy(value: &Value) -> bool {
    if let Some(f) = special_float(value) {
        return f != 0.0;
    }
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|x| x != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn py_float_repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".to_string();
    }
    if x.is_infinite() {
        return if x < 0.0 { "-inf".to_string() } else { "inf".to_string() };
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0.0".to_string() } else { "0.0".to_string() };
    }
    let sci = format!("{:e}", x);
    let (mant, exp) = match sci.split_once('e') {
        Some(v) => v,
        None => return sci,
    };
    let exp: i32 = exp.parse().unwrap_or(0);
    let neg = mant.starts_with('-');
    let mant = mant.trim_start_matches('-');
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    if digits.is_empty() {
        return if neg { "-0.0".to_string() } else { "0.0".to_string() };
    }
    let decpt = exp + 1;
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if decpt <= -4 || decpt > 16 {
        out.push(digits.as_bytes()[0] as char);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        if exp < 0 {
            out.push('-');
        } else {
            out.push('+');
        }
        let ae = exp.abs();
        if ae < 10 {
            out.push('0');
        }
        out.push_str(&ae.to_string());
    } else if decpt <= 0 {
        out.push_str("0.");
        for _ in 0..(-decpt) {
            out.push('0');
        }
        out.push_str(&digits);
    } else {
        let dlen = digits.len() as i32;
        if decpt >= dlen {
            out.push_str(&digits);
            for _ in 0..(decpt - dlen) {
                out.push('0');
            }
            out.push_str(".0");
        } else {
            let k = decpt as usize;
            out.push_str(&digits[..k]);
            out.push('.');
            out.push_str(&digits[k..]);
        }
    }
    out
}

fn py_str_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::new();
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn py_repr(value: &Value) -> String {
    if let Some(f) = special_float(value) {
        return py_float_repr(f);
    }
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else if let Some(f) = n.as_f64() {
                py_float_repr(f)
            } else {
                String::new()
            }
        }
        Value::String(s) => py_str_repr(s),
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().map(py_repr).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(o) => {
            let parts: Vec<String> = o
                .iter()
                .map(|(k, v)| format!("{}: {}", py_str_repr(k), py_repr(v)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

fn py_str(value: &Value) -> String {
    if let Some(f) = special_float(value) {
        return py_float_repr(f);
    }
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Null => "None".to_string(),
        _ => py_repr(value),
    }
}

// -- float() cua Python -----------------------------------------------------

const ND_STARTS: [u32; 64] = [
    0x30, 0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66,
    0xDE6, 0xE50, 0xED0, 0xF20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90,
    0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0,
    0xFF10, 0x104A0, 0x10D30, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0,
    0x11650, 0x116C0, 0x11730, 0x118E0, 0x11950, 0x11C50, 0x11D50, 0x11DA0, 0x11F50, 0x16A60,
    0x16AC0, 0x16B50, 0x1D7CE, 0x1E140, 0x1E2F0, 0x1E4F0, 0x1E950, 0x1FBF0,
];

fn py_decimal_digit(c: char) -> Option<u32> {
    let u = c as u32;
    for &start in ND_STARTS.iter() {
        if u >= start && u < start + 10 {
            return Some(u - start);
        }
    }
    None
}

fn py_float_transform(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if py_isspace(c) {
            out.push(' ');
        } else if let Some(d) = py_decimal_digit(c) {
            out.push((b'0' + d as u8) as char);
        } else if c.is_ascii() {
            out.push(c);
        } else {
            return None;
        }
    }
    Some(out)
}

fn py_float_parse(s: &str) -> Option<f64> {
    let ascii = py_float_transform(s)?;
    let body = ascii.trim_matches(|c: char| c.is_ascii_whitespace());
    if body.is_empty() {
        return None;
    }
    let bytes = body.as_bytes();
    let mut cleaned = String::with_capacity(bytes.len());
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'_' {
            let prev = if i == 0 { 0 } else { bytes[i - 1] };
            let next = if i + 1 >= bytes.len() { 0 } else { bytes[i + 1] };
            if !prev.is_ascii_digit() || !next.is_ascii_digit() {
                return None;
            }
        } else {
            cleaned.push(b as char);
        }
    }
    let cb = cleaned.as_bytes();
    let mut i = 0usize;
    if i < cb.len() && (cb[i] == b'+' || cb[i] == b'-') {
        i += 1;
    }
    let rest = &cleaned[i..];
    let lower = rest.to_ascii_lowercase();
    if lower == "inf" || lower == "infinity" || lower == "nan" {
        let neg = cleaned.starts_with('-');
        return Some(match lower.as_str() {
            "inf" | "infinity" => {
                if neg {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                }
            }
            _ => {
                if neg {
                    -f64::NAN
                } else {
                    f64::NAN
                }
            }
        });
    }
    let cb2 = rest.as_bytes();
    let mut j = 0usize;
    let mut digits_before = 0usize;
    while j < cb2.len() && cb2[j].is_ascii_digit() {
        j += 1;
        digits_before += 1;
    }
    let mut digits_after = 0usize;
    if j < cb2.len() && cb2[j] == b'.' {
        j += 1;
        while j < cb2.len() && cb2[j].is_ascii_digit() {
            j += 1;
            digits_after += 1;
        }
    }
    if digits_before == 0 && digits_after == 0 {
        return None;
    }
    if j < cb2.len() && (cb2[j] == b'e' || cb2[j] == b'E') {
        j += 1;
        if j < cb2.len() && (cb2[j] == b'+' || cb2[j] == b'-') {
            j += 1;
        }
        let mut exp_digits = 0usize;
        while j < cb2.len() && cb2[j].is_ascii_digit() {
            j += 1;
            exp_digits += 1;
        }
        if exp_digits == 0 {
            return None;
        }
    }
    if j != cb2.len() {
        return None;
    }
    cleaned.parse::<f64>().ok()
}

/// float(value) cua Python: TypeError / ValueError giong Python.
fn python_float(v: &Value) -> Result<f64, Error> {
    if let Some(f) = special_float(v) {
        return Ok(f);
    }
    match v {
        Value::Null => Err(err("TypeError")),
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n.as_f64().ok_or_else(|| err("TypeError")),
        Value::String(s) => py_float_parse(s).ok_or_else(|| err("ValueError")),
        Value::Array(_) | Value::Object(_) => Err(err("TypeError")),
    }
}

// -- _to_float cua turzx_screen.py ------------------------------------------

fn to_float_leaf(v: &Value) -> Value {
    if let Some(f) = special_float(v) {
        return if f.is_finite() { encode_f64(f) } else { Value::Null };
    }
    match v {
        Value::Null | Value::Bool(_) => Value::Null,
        Value::Number(n) => {
            let f = if let Some(i) = n.as_i64() {
                i as f64
            } else if let Some(u) = n.as_u64() {
                u as f64
            } else {
                match n.as_f64() {
                    Some(f) => f,
                    None => return Value::Null,
                }
            };
            if f.is_finite() {
                encode_f64(f)
            } else {
                Value::Null
            }
        }
        Value::String(s) => {
            let cleaned = py_strip(s)
                .replace('%', "")
                .replace('\u{a0}', "")
                .replace(',', ".");
            match py_float_parse(&cleaned) {
                Some(f) if f.is_finite() => encode_f64(f),
                _ => Value::Null,
            }
        }
        Value::Array(_) | Value::Object(_) => Value::Null,
    }
}

fn to_float(v: &Value) -> Value {
    if special_float(v).is_some() {
        return to_float_leaf(v);
    }
    match v {
        Value::Object(o) => {
            let inner = o.get("value").unwrap_or(&Value::Null);
            to_float_leaf(inner)
        }
        Value::Array(a) if a.len() >= 2 && matches!(a[1], Value::String(_)) => {
            to_float_leaf(&a[0])
        }
        _ => to_float_leaf(v),
    }
}

// -- khoa dict kieu Python --------------------------------------------------

fn is_hashable(v: &Value) -> bool {
    matches!(
        v,
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_)
    )
}

fn as_num(v: &Value) -> Option<f64> {
    if let Some(f) = special_float(v) {
        return Some(f);
    }
    match v {
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

fn is_num_value(v: &Value) -> bool {
    if special_float(v).is_some() {
        return true;
    }
    matches!(v, Value::Bool(_) | Value::Number(_))
}

fn py_eq(a: &Value, b: &Value) -> bool {
    if is_num_value(a) && is_num_value(b) {
        let x = as_num(a).unwrap_or(f64::NAN);
        let y = as_num(b).unwrap_or(f64::NAN);
        return x == y;
    }
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| py_eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).map(|w| py_eq(v, w)).unwrap_or(false))
        }
        (Value::Bool(x), Value::Bool(y)) => x == y,
        _ => false,
    }
}

fn py_iter_values(v: &Value) -> Result<Vec<Value>, Error> {
    match v {
        Value::Array(a) => Ok(a.clone()),
        Value::String(s) => Ok(s.chars().map(|c| Value::String(c.to_string())).collect()),
        Value::Object(o) => Ok(o.keys().map(|k| Value::String(k.clone())).collect()),
        _ => Err(err("TypeError")),
    }
}

// -- state cua History ------------------------------------------------------

pub struct History {
    maxlen_value: Value,
    maxlen: u64,
    data: Vec<(Value, Vec<Value>)>,
}

fn parse_maxlen(v: &Value) -> Result<u64, Error> {
    match v {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                if i < 0 {
                    return Err(err("ValueError"));
                }
                Ok(i as u64)
            } else if let Some(u) = n.as_u64() {
                Ok(u)
            } else {
                Err(err("TypeError"))
            }
        }
        Value::Bool(b) => Ok(if *b { 1 } else { 0 }),
        _ => Err(err("TypeError")),
    }
}

fn trim_tail(mut vals: Vec<Value>, maxlen: u64) -> Vec<Value> {
    if vals.len() as u128 > maxlen as u128 {
        let drop = (vals.len() as u128 - maxlen as u128) as usize;
        vals.drain(0..drop);
    }
    vals
}

fn load_hist(st: &Value) -> Result<History, Error> {
    let obj = match st {
        Value::Object(o) => o,
        _ => return Err(err("TypeError")),
    };
    let maxlen_value = match obj.get("maxlen") {
        Some(v) => v.clone(),
        None => return Err(err("KeyError")),
    };
    let maxlen = parse_maxlen(&maxlen_value)?;
    let data_v = obj.get("data").cloned().unwrap_or(Value::Null);
    let mut data: Vec<(Value, Vec<Value>)> = Vec::new();
    if py_truthy(&data_v) {
        for entry in py_iter_values(&data_v)? {
            let arr = match entry {
                Value::Array(a) if a.len() == 2 => a,
                _ => return Err(err("ValueError")),
            };
            let key = arr[0].clone();
            if !is_hashable(&key) {
                return Err(err("TypeError"));
            }
            let vals = py_iter_values(&arr[1])?;
            let vals = trim_tail(vals, maxlen);
            if let Some(pos) = data.iter().position(|(k, _)| py_eq(k, &key)) {
                data[pos].1 = vals;
            } else {
                data.push((key, vals));
            }
        }
    }
    Ok(History { maxlen_value, maxlen, data })
}

fn save_hist(h: &History) -> Value {
    let mut m = Map::new();
    m.insert("maxlen".to_string(), h.maxlen_value.clone());
    let data: Vec<Value> = h
        .data
        .iter()
        .map(|(k, vals)| Value::Array(vec![k.clone(), Value::Array(vals.clone())]))
        .collect();
    m.insert("data".to_string(), Value::Array(data));
    Value::Object(m)
}

fn append_value(h: &mut History, key: Value, val: Value) -> Result<(), Error> {
    if !is_hashable(&key) {
        return Err(err("TypeError"));
    }
    if let Some(pos) = h.data.iter().position(|(k, _)| py_eq(k, &key)) {
        h.data[pos].1.push(val);
        if h.data[pos].1.len() as u128 > h.maxlen as u128 {
            let drop = (h.data[pos].1.len() as u128 - h.maxlen as u128) as usize;
            h.data[pos].1.drain(0..drop);
        }
        Ok(())
    } else {
        let mut vals = vec![val];
        vals = trim_tail(vals, h.maxlen);
        h.data.push((key, vals));
        Ok(())
    }
}

fn maxlen_from_product(product: f64) -> Result<u64, Error> {
    if product.is_nan() {
        return Err(err("ValueError"));
    }
    if product.is_infinite() {
        return Err(err("OverflowError"));
    }
    let r = crate::py::round(product);
    if !(r >= 1.0) {
        Ok(1)
    } else if r >= 18446744073709551616.0 {
        Err(err("OverflowError"))
    } else {
        Ok(r as u64)
    }
}

// ------------------------------------------------------ API cong khai ------

impl History {
    /// `History(seconds, rate)` cua turzx_screen: maxlen = max(1, int(round(seconds * rate))).
    /// NaN -> ValueError, vo cung -> OverflowError (giong Python).
    pub fn new(seconds: f64, rate: f64) -> Result<History, Error> {
        let maxlen = maxlen_from_product(seconds * rate)?;
        Ok(History {
            maxlen_value: Value::Number(Number::from(maxlen)),
            maxlen,
            data: Vec::new(),
        })
    }

    /// `History.append(key, value)`: key la chuoi; value duoc ep bang `_to_float`.
    pub fn append(&mut self, key: &str, value: &Value) {
        let val = to_float(value);
        let _ = append_value(self, Value::String(key.to_string()), val);
    }

    /// `History.extend(data, keys=None)`: data la dict JSON; keys (neu co) la danh sach
    /// khoa chuoi. Loi kieu Python (data khong phai dict -> AttributeError) tra Err.
    pub fn extend(&mut self, data: &Value, keys: Option<&[String]>) -> Result<(), Error> {
        let keys_v = match keys {
            Some(ks) => Value::Array(ks.iter().map(|s| Value::String(s.clone())).collect()),
            None => Value::Null,
        };
        extend_impl(self, data, &keys_v)
    }

    /// `History.values(key)`: ban sao danh sach gia tri cua key (rong neu khong co).
    pub fn values(&self, key: &str) -> Vec<Value> {
        let k = Value::String(key.to_string());
        self.data
            .iter()
            .find(|(dk, _)| py_eq(dk, &k))
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    }

    /// `History.snapshot(keys=None)`: keys None -> toan bo data; co keys -> theo thu tu keys.
    /// Tra JSON object {"<key>": [gia tri...]}.
    pub fn snapshot(&self, keys: Option<&[String]>) -> Value {
        let keys_v = match keys {
            Some(ks) => Value::Array(ks.iter().map(|s| Value::String(s.clone())).collect()),
            None => Value::Null,
        };
        match snapshot_impl(self, &keys_v) {
            Ok(v) => v,
            Err(_) => Value::Object(Map::new()),
        }
    }

    /// `History.clear()`: xoa toan bo du lieu.
    pub fn clear(&mut self) {
        self.data.clear();
    }
}

fn history_init(args: &[Value]) -> Result<Value, Error> {
    if args.len() > 2 {
        return Err(err("TypeError"));
    }
    let sec_v = args
        .get(0)
        .cloned()
        .unwrap_or_else(|| Value::Number(Number::from(600u64)));
    let rate_v = args
        .get(1)
        .cloned()
        .unwrap_or_else(|| Value::Number(Number::from_f64(1.0).unwrap_or_else(|| Number::from(0))));
    let sec = python_float(&sec_v)?;
    let rate = python_float(&rate_v)?;
    let maxlen = maxlen_from_product(sec * rate)?;
    let mut m = Map::new();
    m.insert("maxlen".to_string(), Value::Number(Number::from(maxlen)));
    m.insert("data".to_string(), Value::Array(Vec::new()));
    Ok(Value::Object(m))
}

fn history_append(args: &mut [Value]) -> Result<Value, Error> {
    if args.len() < 3 {
        return Err(err("TypeError"));
    }
    let mut h = load_hist(&args[0])?;
    let key = args[1].clone();
    let val = to_float(&args[2]);
    append_value(&mut h, key, val)?;
    args[0] = save_hist(&h);
    Ok(Value::Null)
}

fn extend_impl(h: &mut History, data_v: &Value, keys_v: &Value) -> Result<(), Error> {
    let key_list: Vec<Value> = if keys_v.is_null() {
        match data_v {
            Value::Object(o) => o.keys().map(|k| Value::String(k.clone())).collect(),
            _ => return Err(err("AttributeError")),
        }
    } else {
        py_iter_values(keys_v)?
    };
    for key in key_list {
        let obj = match data_v {
            Value::Object(o) => o,
            _ => return Err(err("AttributeError")),
        };
        if !is_hashable(&key) {
            return Err(err("TypeError"));
        }
        let val = match &key {
            Value::String(s) => obj.get(s).cloned().unwrap_or(Value::Null),
            _ => Value::Null,
        };
        let f = to_float(&val);
        append_value(h, key, f)?;
    }
    Ok(())
}

fn history_extend(args: &mut [Value]) -> Result<Value, Error> {
    if args.len() < 2 {
        return Err(err("TypeError"));
    }
    let data_v = args[1].clone();
    let keys_v = args.get(2).cloned().unwrap_or(Value::Null);
    let mut h = load_hist(&args[0])?;
    extend_impl(&mut h, &data_v, &keys_v)?;
    args[0] = save_hist(&h);
    Ok(Value::Null)
}

fn history_values(args: &[Value]) -> Result<Value, Error> {
    if args.len() < 2 {
        return Err(err("TypeError"));
    }
    let h = load_hist(&args[0])?;
    let key = &args[1];
    if !is_hashable(key) {
        return Err(err("TypeError"));
    }
    let vals = match h.data.iter().find(|(k, _)| py_eq(k, key)) {
        Some((_, v)) => v.clone(),
        None => Vec::new(),
    };
    Ok(Value::Array(vals))
}

fn snapshot_impl(h: &History, keys_v: &Value) -> Result<Value, Error> {
    let mut result: Vec<(Value, Vec<Value>)> = Vec::new();
    if keys_v.is_null() {
        for (k, v) in h.data.iter() {
            if let Some(pos) = result.iter().position(|(rk, _)| py_eq(rk, k)) {
                result[pos].1 = v.clone();
            } else {
                result.push((k.clone(), v.clone()));
            }
        }
    } else {
        let keys = py_iter_values(keys_v)?;
        for key in keys {
            if !is_hashable(&key) {
                return Err(err("TypeError"));
            }
            let vals = match h.data.iter().find(|(k, _)| py_eq(k, &key)) {
                Some((_, v)) => v.clone(),
                None => Vec::new(),
            };
            if let Some(pos) = result.iter().position(|(rk, _)| py_eq(rk, &key)) {
                result[pos].1 = vals;
            } else {
                result.push((key, vals));
            }
        }
    }
    let mut out = Map::new();
    for (k, vals) in result {
        out.insert(py_str(&k), Value::Array(vals));
    }
    Ok(Value::Object(out))
}

fn history_snapshot(args: &[Value]) -> Result<Value, Error> {
    if args.is_empty() {
        return Err(err("TypeError"));
    }
    let h = load_hist(&args[0])?;
    let keys_v = args.get(1).cloned().unwrap_or(Value::Null);
    snapshot_impl(&h, &keys_v)
}

fn history_clear(args: &mut [Value]) -> Result<Value, Error> {
    if args.is_empty() {
        return Err(err("TypeError"));
    }
    let mut h = load_hist(&args[0])?;
    h.data.clear();
    args[0] = save_hist(&h);
    Ok(Value::Null)
}

pub fn eval(name: &str, args: &mut [Value]) -> Result<Value, Error> {
    match name {
        "History.__init__" => history_init(args),
        "History.append" => history_append(args),
        "History.extend" => history_extend(args),
        "History.values" => history_values(args),
        "History.snapshot" => history_snapshot(args),
        "History.clear" => history_clear(args),
        _ => Err(Error::new("AttributeError", format!("history khong co {name}"))),
    }
}
