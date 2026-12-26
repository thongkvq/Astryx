//! Cam bien HWiNFO64: registry VSB + shared memory - port cua hwinfo_vsb.py,
//! rog_lcd.HwinfoSensors.read.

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

// Python str.isspace() = White_Space + U+001C..U+001F.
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

fn py_len(value: &Value) -> Option<usize> {
    if let Some(_f) = special_float(value) {
        return None;
    }
    match value {
        Value::String(s) => Some(s.chars().count()),
        Value::Array(a) => Some(a.len()),
        Value::Object(o) => Some(o.len()),
        _ => None,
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

// -- iterator kieu Python ---------------------------------------------------

fn py_iter_values(v: &Value) -> Result<Vec<Value>, Error> {
    match v {
        Value::Array(a) => Ok(a.clone()),
        Value::String(s) => Ok(s.chars().map(|c| Value::String(c.to_string())).collect()),
        Value::Object(o) => Ok(o.keys().map(|k| Value::String(k.clone())).collect()),
        _ => Err(err("TypeError")),
    }
}

// -- _locale_float / parse_value / _row_value cua hwinfo_vsb.py -------------

const INT_UNITS: [&str; 11] = [
    "rpm", "mhz", "khz", "hz", "kb", "mb", "gb", "tb", "b", "byte", "bytes",
];

fn is_py_digit(c: char) -> bool {
    c.is_ascii_digit() || py_decimal_digit(c).is_some()
}

fn fullmatch_num(s: &str) -> bool {
    let mut chars = s.chars();
    let first = match chars.next() {
        Some(c) => c,
        None => return false,
    };
    let mut rest = first;
    if first == '+' || first == '-' {
        rest = match chars.next() {
            Some(c) => c,
            None => return false,
        };
    }
    if !is_py_digit(rest) {
        return false;
    }
    for c in chars {
        if !(is_py_digit(c) || c == '.' || c == ',') {
            return false;
        }
    }
    true
}

fn locale_float_res(text: &Value, unit: &Value) -> Result<Option<f64>, Error> {
    let text_s = if py_truthy(text) { py_str(text) } else { String::new() };
    let raw = py_strip(&text_s).replace('\u{a0}', "").replace(' ', "");
    if raw.is_empty() || !fullmatch_num(&raw) {
        return Ok(None);
    }
    let mut sign = 1.0_f64;
    let mut body: &str = &raw;
    if let Some(first) = body.chars().next() {
        if first == '+' || first == '-' {
            if first == '-' {
                sign = -1.0;
            }
            body = &body[first.len_utf8()..];
        }
    }
    if body.is_empty() {
        return Ok(None);
    }
    let unit_l = if py_truthy(unit) {
        match unit {
            Value::String(s) => py_strip(s).to_lowercase(),
            _ => return Err(err("AttributeError")),
        }
    } else {
        String::new()
    };
    let int_unit = INT_UNITS.contains(&unit_l.as_str());
    let has_dot = body.contains('.');
    let has_com = body.contains(',');
    let mut out = body.to_string();
    if has_dot && has_com {
        let last_dot = body.rfind('.');
        let last_com = body.rfind(',');
        match (last_dot, last_com) {
            (Some(d), Some(c)) => {
                if d > c {
                    out = out.replace(',', "");
                } else {
                    out = out.replace('.', "").replace(',', ".");
                }
            }
            _ => {}
        }
    } else if has_dot {
        if body.matches('.').count() > 1 {
            out = out.replace('.', "");
        } else if int_unit {
            if let Some((_, frac)) = body.split_once('.') {
                if frac.chars().count() == 3 {
                    out = out.replace('.', "");
                }
            }
        }
    } else if has_com {
        if body.matches(',').count() > 1 {
            out = out.replace(',', "");
        } else if int_unit
            && body
                .split_once(',')
                .map(|(_, frac)| frac.chars().count() == 3)
                .unwrap_or(false)
        {
            out = out.replace(',', "");
        } else {
            out = out.replace(',', ".");
        }
    }
    let value = match py_float_parse(&out) {
        Some(v) => v * sign,
        None => return Ok(None),
    };
    if value.is_finite() {
        Ok(Some(value))
    } else {
        Ok(None)
    }
}

fn parse_value_inner(text: &Value) -> Result<(Option<f64>, String), Error> {
    let src = if text.is_null() { String::new() } else { py_str(text) };
    let s = py_strip(&src.replace('\u{a0}', " ")).to_string();
    if s.is_empty() {
        return Ok((None, String::new()));
    }
    let chars: Vec<char> = s.chars().collect();
    let mut found: Option<(usize, usize)> = None; // (start char idx, digit end scan idx)
    for (i, c) in chars.iter().enumerate() {
        if is_py_digit(*c) {
            let start = if i > 0 && (chars[i - 1] == '+' || chars[i - 1] == '-') {
                i - 1
            } else {
                i
            };
            let mut j = i + 1;
            while j < chars.len() && (is_py_digit(chars[j]) || chars[j] == '.' || chars[j] == ',') {
                j += 1;
            }
            found = Some((start, j));
            break;
        }
    }
    let (start, end) = match found {
        Some(v) => v,
        None => return Ok((None, String::new())),
    };
    let match_s: String = chars[start..end].iter().collect();
    let unit_s: String = chars[end..].iter().collect();
    let unit = py_strip(&unit_s).to_string();
    let value = locale_float_res(&Value::String(match_s), &Value::String(unit.clone()))?;
    Ok((value, unit))
}

fn tuple2(value: Option<f64>, unit: String) -> Value {
    let v = match value {
        Some(x) => encode_f64(x),
        None => Value::Null,
    };
    Value::Array(vec![v, Value::String(unit)])
}

fn row_value_obj(obj: &Map<String, Value>) -> Result<(Option<f64>, String), Error> {
    let value_text = obj.get("value").cloned().unwrap_or(Value::Null);
    let (value, unit) = if !value_text.is_null() {
        parse_value_inner(&value_text)?
    } else {
        (None, String::new())
    };
    let raw = obj.get("value_raw").cloned().unwrap_or(Value::Null);
    if !raw.is_null() {
        let raw_s = py_str(&raw);
        if !py_strip(&raw_s).is_empty() {
            if let Some(parsed) = locale_float_res(
                &Value::String(raw_s),
                &Value::String(unit.clone()),
            )? {
                return Ok((Some(parsed), unit));
            }
        }
    }
    Ok((value, unit))
}

fn row_value(row: &Value) -> Result<(Option<f64>, String), Error> {
    match row {
        Value::Object(obj) => row_value_obj(obj),
        _ => Err(err("AttributeError")),
    }
}

fn rows_to_dict_map(rows: &Value) -> Result<Map<String, Value>, Error> {
    let items = if py_truthy(rows) {
        py_iter_values(rows)?
    } else {
        Vec::new()
    };
    let mut out = Map::new();
    for row in items {
        let obj = match &row {
            Value::Object(o) => o,
            _ => continue,
        };
        let sensor_v = obj.get("sensor").cloned().unwrap_or(Value::Null);
        let sensor = py_strip(&if py_truthy(&sensor_v) {
            py_str(&sensor_v)
        } else {
            String::new()
        })
        .to_string();
        let label_v = obj.get("label").cloned().unwrap_or(Value::Null);
        let label = py_strip(&if py_truthy(&label_v) {
            py_str(&label_v)
        } else {
            String::new()
        })
        .to_string();
        if sensor.is_empty() || label.is_empty() {
            continue;
        }
        let (value, unit) = row_value_obj(obj)?;
        let v = match value {
            Some(x) => x,
            None => continue,
        };
        let key = format!("{} / {}", sensor, label);
        out.insert(key, tuple2(Some(v), unit));
    }
    Ok(out)
}

// -- shared memory HWiNFO ---------------------------------------------------

fn decode_hex(s: &str) -> Vec<u8> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        let hi = match (bytes[i] as char).to_digit(16) {
            Some(d) => d,
            None => break,
        };
        let lo = match (bytes[i + 1] as char).to_digit(16) {
            Some(d) => d,
            None => break,
        };
        out.push((hi * 16 + lo) as u8);
        i += 2;
    }
    out
}

fn value_bytes(v: &Value) -> Vec<u8> {
    if let Value::Object(m) = v {
        if m.len() == 1 {
            if let Some(Value::String(h)) = m.get("$b") {
                return decode_hex(h);
            }
        }
    }
    Vec::new()
}

fn byte_at(buf: &[u8], off: u128) -> u8 {
    if off < buf.len() as u128 {
        buf[off as usize]
    } else {
        0
    }
}

fn read_bytes(buf: &[u8], off: u128, len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        out.push(byte_at(buf, off.saturating_add(i as u128)));
    }
    out
}

fn read_u32(buf: &[u8], off: u128) -> u32 {
    let b = read_bytes(buf, off, 4);
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

fn latin1_cstr(b: &[u8]) -> String {
    let end = b.iter().position(|x| *x == 0).unwrap_or(b.len());
    b[..end].iter().map(|x| *x as char).collect()
}

fn decode_shared_map(buf: &[u8]) -> (Map<String, Value>, bool) {
    let sig = read_u32(buf, 0);
    if sig != 0x5369_5748 && sig != 0x4441_4544 {
        return (Map::new(), false);
    }
    let s_off = read_u32(buf, 20) as u128;
    let s_size = read_u32(buf, 24) as u128;
    let s_num = read_u32(buf, 28);
    let r_off = read_u32(buf, 32) as u128;
    let r_size = read_u32(buf, 36) as u128;
    let r_num = read_u32(buf, 40);
    let mut sensors: Vec<String> = Vec::new();
    for i in 0..s_num {
        let off = s_off + (i as u128) * s_size;
        let raw = read_bytes(buf, off, 264);
        let user = &raw[136..264];
        sensors.push(latin1_cstr(user));
    }
    let mut out = Map::new();
    for i in 0..r_num {
        let off = r_off + (i as u128) * r_size;
        let raw = read_bytes(buf, off, 316);
        let sidx = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
        let lab = latin1_cstr(&raw[140..268]);
        let un = latin1_cstr(&raw[268..284]);
        let val = f64::from_le_bytes([
            raw[284], raw[285], raw[286], raw[287], raw[288], raw[289], raw[290], raw[291],
        ]);
        let sname = match sensors.get(sidx as usize) {
            Some(s) => s.clone(),
            None => "?".to_string(),
        };
        let key = format!("{} / {}", sname, lab);
        out.insert(key, Value::Array(vec![encode_f64(val), Value::String(un)]));
    }
    (out, true)
}

fn read_registry_rows(values: &Value) -> Vec<Value> {
    let obj = match values {
        Value::Object(o) => o,
        _ => return Vec::new(),
    };
    let mut rows = Vec::new();
    let mut index: u64 = 0;
    let mut gap: u64 = 0;
    while gap < 64 {
        let sensor = obj.get(&format!("Sensor{index}")).cloned().unwrap_or(Value::Null);
        if sensor.is_null() {
            gap += 1;
            index += 1;
            continue;
        }
        gap = 0;
        let label = obj.get(&format!("Label{index}")).cloned().unwrap_or(Value::Null);
        let value = obj.get(&format!("Value{index}")).cloned().unwrap_or(Value::Null);
        let value_raw = obj
            .get(&format!("ValueRaw{index}"))
            .cloned()
            .unwrap_or(Value::Null);
        let mut m = Map::new();
        m.insert("index".to_string(), Value::Number(Number::from(index)));
        m.insert("sensor".to_string(), Value::String(py_str(&sensor)));
        m.insert("label".to_string(), label);
        m.insert("value".to_string(), value);
        m.insert("value_raw".to_string(), value_raw);
        rows.push(Value::Object(m));
        index += 1;
    }
    rows
}


// ------------------------------------------------------ API cong khai ------

/// `_locale_float` (hwinfo_vsb): chuoi so kieu HWiNFO -> float; None neu khong doc duoc.
pub fn locale_float(text: &Value, unit: &Value) -> Option<f64> {
    locale_float_res(text, unit).ok().flatten()
}

/// `rows_to_dict` (hwinfo_vsb): danh sach dong VSB -> {"<Sensor> / <Label>": [value, unit]}.
/// Loi kieu Python (vd rows khong lap duoc) tra ve dict rong (eval moi bao loi).
pub fn rows_to_dict(rows: &Value) -> Value {
    match rows_to_dict_map(rows) {
        Ok(m) => Value::Object(m),
        Err(_) => Value::Object(Map::new()),
    }
}

/// `HwinfoSensors.read` (rog_lcd): doc vung shared memory bytes -> dict
/// {"<Sensor> / <Label>": [value, unit]}; `out_ok` = sig hop le (HWiS/DEAD).
pub fn decode_shared(buf: &[u8], out_ok: &mut bool) -> Value {
    let (out, ok) = decode_shared_map(buf);
    *out_ok = ok;
    Value::Object(out)
}

/// `read_registry` (hwinfo_vsb): values la dict "Sensor{i}"/"Label{i}"/"Value{i}"/"ValueRaw{i}"
/// (hoac null khi khong mo duoc key) -> danh sach dong.
pub fn read_registry(_key_path: &str, values: &Value) -> Value {
    Value::Array(read_registry_rows(values))
}

// --------------------------------------------------------------- eval ------

fn arg(args: &[Value], i: usize) -> Result<&Value, Error> {
    args.get(i)
        .ok_or_else(|| Error::new("TypeError", format!("thieu tham so {i}")))
}

pub fn eval(name: &str, args: &mut [Value]) -> Result<Value, Error> {
    match name {
        "_locale_float" => {
            let text = arg(args, 0)?;
            let default_unit = Value::String(String::new());
            let unit = args.get(1).unwrap_or(&default_unit);
            match locale_float_res(text, unit)? {
                Some(v) => Ok(encode_f64(v)),
                None => Ok(Value::Null),
            }
        }
        "parse_value" => {
            let text = arg(args, 0)?;
            let (value, unit) = parse_value_inner(text)?;
            Ok(tuple2(value, unit))
        }
        "_row_value" => {
            let row = arg(args, 0)?;
            let (value, unit) = row_value(row)?;
            Ok(tuple2(value, unit))
        }
        "rows_to_dict" => {
            let rows = arg(args, 0)?;
            Ok(Value::Object(rows_to_dict_map(rows)?))
        }
        "decode_shared" => {
            let b = arg(args, 0)?;
            let buf = value_bytes(b);
            let (out, ok) = decode_shared_map(&buf);
            Ok(Value::Array(vec![Value::Object(out), Value::Bool(ok)]))
        }
        "read_registry" => {
            let _key_path = arg(args, 0)?;
            let values = arg(args, 1)?;
            Ok(Value::Array(read_registry_rows(values)))
        }
        _ => Err(Error::new("AttributeError", format!("hwinfo khong co {name}"))),
    }
}
