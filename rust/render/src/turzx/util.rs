//! Tien ich ep kieu Python cho bo ve TURZX.

use astryx_core::turzx_cfg as cfg;
use serde_json::{Map, Number, Value};

use crate::pil::{self, Image, Mode};

pub type Res<T> = Result<T, pil::Error>;

pub fn err(msg: &'static str) -> pil::Error {
    pil::Error::Invalid(msg)
}

pub fn get<'a>(obj: &'a Value, key: &str) -> Option<&'a Value> {
    obj.as_object().and_then(|o| o.get(key))
}

pub fn props_of<'a>(wd: &'a Value) -> Option<&'a Map<String, Value>> {
    match get(wd, "props") {
        Some(Value::Object(o)) => Some(o),
        _ => None,
    }
}

pub fn prop<'a>(props: Option<&'a Map<String, Value>>, key: &str) -> Option<&'a Value> {
    props.and_then(|o| o.get(key))
}

pub fn str_prop(props: Option<&Map<String, Value>>, key: &str, default: &str) -> String {
    match prop(props, key) {
        Some(v) if truthy(v) => py_str(v),
        _ => default.to_string(),
    }
}

pub fn strip(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}'))
}

pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|x| x != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

pub fn truthy_opt(v: Option<&Value>) -> bool {
    match v {
        Some(x) => truthy(x),
        None => false,
    }
}

/// `int(x)` cua Python (so, bool, chuoi nguyen).
pub fn py_int(v: &Value) -> Res<i64> {
    match v {
        Value::Bool(b) => Ok(if *b { 1 } else { 0 }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                return Ok(i);
            }
            if let Some(u) = n.as_u64() {
                return i64::try_from(u).map_err(|_| err("int qua lon"));
            }
            let f = n.as_f64().ok_or_else(|| err("int khong hop le"))?;
            if !f.is_finite() {
                return Err(err("int khong hop le"));
            }
            let t = f.trunc();
            if t < i64::MIN as f64 || t >= 9223372036854775808.0 {
                return Err(err("int qua lon"));
            }
            Ok(t as i64)
        }
        Value::String(s) => {
            let t = strip(s);
            if t.is_empty() {
                return Err(err("int chuoi rong"));
            }
            let b = t.as_bytes();
            let (neg, digits) = match b[0] {
                b'-' => (true, &t[1..]),
                b'+' => (false, &t[1..]),
                _ => (false, t),
            };
            if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
                return Err(err("int chuoi khong hop le"));
            }
            let mut acc: i128 = 0;
            for c in digits.bytes() {
                acc = acc * 10 + (c - b'0') as i128;
                if acc > (i64::MAX as i128) + 1 {
                    return Err(err("int qua lon"));
                }
            }
            let val = if neg { -acc } else { acc };
            i64::try_from(val).map_err(|_| err("int qua lon"))
        }
        _ => Err(err("int kieu khong hop le")),
    }
}

/// `int(props.get(key, default))`.
pub fn int_default(props: Option<&Map<String, Value>>, key: &str, default: i64) -> Res<i64> {
    match prop(props, key) {
        Some(v) => py_int(v),
        None => Ok(default),
    }
}

/// `int(props.get(key) or default)`.
pub fn int_falsy(props: Option<&Map<String, Value>>, key: &str, default: i64) -> Res<i64> {
    match prop(props, key) {
        Some(v) if truthy(v) => py_int(v),
        _ => Ok(default),
    }
}

/// `int(x or default)` voi x da co san.
pub fn int_or(v: Option<&Value>, default: i64) -> Res<i64> {
    match v {
        Some(x) if truthy(x) => py_int(x),
        _ => Ok(default),
    }
}

/// `int(wd.get(key, default))`.
pub fn wd_int(wd: &Value, key: &str, default: i64) -> Res<i64> {
    match get(wd, key) {
        Some(v) => py_int(v),
        None => Ok(default),
    }
}

/// `float(x)` cua Python.
pub fn py_float(v: &Value) -> Res<f64> {
    match v {
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n.as_f64().ok_or_else(|| err("float khong hop le")),
        Value::String(s) => {
            let t = strip(s);
            if t.is_empty() {
                return Err(err("float chuoi rong"));
            }
            t.parse::<f64>().map_err(|_| err("float chuoi khong hop le"))
        }
        _ => Err(err("float kieu khong hop le")),
    }
}

/// `float(props.get(key) or 0)` co try/except -> 0.0.
pub fn float_prop_catch(props: Option<&Map<String, Value>>, key: &str, default: f64) -> f64 {
    let v = match prop(props, key) {
        Some(x) if truthy(x) => x.clone(),
        _ => return default,
    };
    match py_float(&v) {
        Ok(f) => f,
        Err(_) => default,
    }
}

/// `float(props.get(key, default))` co try/except -> default.
pub fn float_default_catch(props: Option<&Map<String, Value>>, key: &str, default: f64) -> f64 {
    let v = match prop(props, key) {
        Some(x) => x.clone(),
        None => return default,
    };
    match py_float(&v) {
        Ok(f) => f,
        Err(_) => default,
    }
}

/// `float(x)` khong bat loi; tham so la `props.get(key) or default` da chon.
pub fn float_or(v: Option<&Value>, default: f64) -> Res<f64> {
    match v {
        Some(x) if truthy(x) => py_float(x),
        _ => Ok(default),
    }
}

pub fn py_float_str(x: f64) -> String {
    if x.is_nan() {
        return "nan".to_string();
    }
    if x.is_infinite() {
        return if x < 0.0 { "-inf".to_string() } else { "inf".to_string() };
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0.0".to_string() } else { "0.0".to_string() };
    }
    let abs = x.abs();
    if !(1e-4..1e16).contains(&abs) {
        let s = format!("{:e}", x);
        // Rust: 1.5e20 -> "1.5e20"; Python: "1.5e+20".
        if let Some((m, e)) = s.split_once('e') {
            let exp: i32 = e.parse().unwrap_or(0);
            let sign = if exp < 0 { "-" } else { "+" };
            return format!("{}e{}{:02}", m, sign, exp.abs());
        }
        return s;
    }
    let s = format!("{}", x);
    if s.contains('.') || s.contains('e') || s.contains('E') {
        s
    } else {
        format!("{}.0", s)
    }
}

/// `str(x)` cua Python (du kien chu yeu la chuoi/so).
pub fn py_str(v: &Value) -> String {
    match v {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else {
                py_float_str(n.as_f64().unwrap_or(0.0))
            }
        }
        Value::String(s) => s.clone(),
        Value::Array(a) => {
            let parts: Vec<String> = a
                .iter()
                .map(|x| match x {
                    Value::String(s) => format!("'{}'", s),
                    _ => py_str(x),
                })
                .collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(o) => {
            let parts: Vec<String> = o
                .iter()
                .map(|(k, v)| format!("'{}': {}", k, py_str(v)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

/// `round(x)` cua Python (tie ve so chan), tra i64.
pub fn py_round_int(x: f64) -> Res<i64> {
    if !x.is_finite() {
        return Err(err("round khong hop le"));
    }
    let r = x.round_ties_even();
    if r < i64::MIN as f64 || r > i64::MAX as f64 {
        return Err(err("round qua lon"));
    }
    Ok(r as i64)
}

/// `round(x, ndigits)` cua Python (lam tron thap phan dung nhu Rust format).
pub fn py_round_digits(x: f64, ndigits: usize) -> f64 {
    if !x.is_finite() {
        return x;
    }
    match format!("{:.*}", ndigits, x).parse::<f64>() {
        Ok(v) => v,
        Err(_) => x,
    }
}

// ---------------------------------------------------------------- mau / prism --

pub fn from_i64(v: [i64; 4]) -> [u8; 4] {
    [
        v[0].clamp(0, 255) as u8,
        v[1].clamp(0, 255) as u8,
        v[2].clamp(0, 255) as u8,
        v[3].clamp(0, 255) as u8,
    ]
}

pub fn color_rgba(value: Option<&Value>, default_hex: &str) -> Res<[u8; 4]> {
    let def = Value::String(default_hex.to_string());
    let def_rgba = cfg::parse_color(&def, [244, 247, 252, 255]);
    let v = value.cloned().unwrap_or(Value::Null);
    Ok(from_i64(cfg::parse_color(&v, def_rgba)))
}

pub fn is_prism_str(value: Option<&Value>) -> bool {
    match value {
        Some(v) => cfg::is_prism_str(v),
        None => false,
    }
}

pub fn is_prism(props: Option<&Map<String, Value>>) -> Res<bool> {
    let obj = match props {
        Some(o) => Value::Object(o.clone()),
        None => Value::Object(Map::new()),
    };
    cfg::is_prism(&obj, &Value::String("color".to_string())).map_err(|_| err("is_prism"))
}

pub fn prism_color_at(t: f64, alpha: u8) -> Res<[u8; 4]> {
    let tv = Value::Number(Number::from_f64(t).ok_or_else(|| err("prism t"))?);
    let av = Value::Number(Number::from(alpha));
    let c = cfg::prism_color_at(&tv, Some(&av)).map_err(|_| err("prism color"))?;
    Ok(from_i64(c))
}

pub fn threshold_triggered(val: Option<f64>, props: Option<&Map<String, Value>>) -> Res<bool> {
    let v = match val {
        Some(v) => v,
        None => return Ok(false),
    };
    let hot = float_prop_catch(props, "hot", 0.0);
    let warn = float_prop_catch(props, "warn", 0.0);
    let invert = truthy_opt(prop(props, "invert_threshold"));
    if invert {
        Ok((hot > 0.0 && v < hot) || (warn > 0.0 && v <= warn))
    } else {
        Ok((hot > 0.0 && v >= hot) || (warn > 0.0 && v >= warn))
    }
}

pub fn threshold_color(
    val: Option<f64>,
    props: Option<&Map<String, Value>>,
    fallback_hex: &str,
) -> Res<[u8; 4]> {
    let base = color_rgba(prop(props, "color"), fallback_hex)?;
    let v = match val {
        Some(v) => v,
        None => return Ok(base),
    };
    let hot = float_prop_catch(props, "hot", 0.0);
    let warn = float_prop_catch(props, "warn", 0.0);
    let invert = truthy_opt(prop(props, "invert_threshold"));
    if invert {
        if hot > 0.0 && v < hot {
            return color_rgba(prop(props, "hot_color"), "#ff2a5c");
        }
        if warn > 0.0 && v <= warn {
            return color_rgba(prop(props, "warn_color"), "#ffb826");
        }
    } else {
        if hot > 0.0 && v >= hot {
            return color_rgba(prop(props, "hot_color"), "#ff2a5c");
        }
        if warn > 0.0 && v >= warn {
            return color_rgba(prop(props, "warn_color"), "#ffb826");
        }
    }
    Ok(base)
}

/// `_to_float` cua turzx_screen (goi ban trong turzx_cfg cho dong nhat).
pub fn to_float(value: Option<&Value>) -> Option<f64> {
    match value {
        Some(v) => cfg::to_float(v),
        None => None,
    }
}

pub fn source_meta(key: &str) -> Res<(String, String)> {
    let v = cfg::source_meta(&Value::String(key.to_string())).map_err(|_| err("source_meta"))?;
    let a = v.as_array().ok_or_else(|| err("source_meta"))?;
    let label = a.get(0).and_then(Value::as_str).unwrap_or("").to_string();
    let unit = a.get(1).and_then(Value::as_str).unwrap_or("").to_string();
    Ok((label, unit))
}

/// `_format_number`. `val` la ket qua `_to_float(raw)`.
pub fn format_number(val: Option<f64>, decimals: Option<&Value>, unit: &str) -> String {
    let v = match val {
        Some(v) => v,
        None => return "--".to_string(),
    };
    let d = match decimals {
        Some(dv) => py_int(dv).unwrap_or(1).clamp(0, 4) as usize,
        None => 1,
    };
    let num = format!("{:.*}", d, v);
    if unit.is_empty() {
        return num;
    }
    if unit == "°C" || unit == "%" {
        return format!("{}{}", num, unit);
    }
    format!("{} {}", num, unit)
}

pub fn widget_label(
    props: Option<&Map<String, Value>>,
    source: &str,
    labels: Option<&Value>,
) -> Res<String> {
    if let Some(label) = prop(props, "label") {
        if !label.is_null() {
            let s = py_str(label);
            if !strip(&s).is_empty() {
                return Ok(s);
            }
        }
    }
    if let Some(lv) = labels {
        if truthy(lv) && !source.is_empty() {
            let l = lv
                .as_object()
                .ok_or_else(|| err("labels khong phai dict"))?;
            if let Some(value) = l.get(source) {
                if truthy(value) {
                    let s = py_str(value);
                    let t = strip(&s);
                    if !t.is_empty() {
                        return Ok(t.to_string());
                    }
                }
            }
        }
    }
    if !source.is_empty() {
        return Ok(source_meta(source)?.0);
    }
    Ok(String::new())
}

pub fn widget_unit(
    props: Option<&Map<String, Value>>,
    raw: Option<&Value>,
    source: &str,
) -> Res<String> {
    if let Some(unit) = prop(props, "unit") {
        if !unit.is_null() {
            let s = py_str(unit);
            if !strip(&s).is_empty() {
                return Ok(s);
            }
        }
    }
    let u = match raw {
        Some(v) => cfg::unit_from(v),
        None => String::new(),
    };
    if !u.is_empty() {
        return Ok(u);
    }
    if !source.is_empty() {
        return Ok(source_meta(source)?.1);
    }
    Ok(String::new())
}

pub fn image_new_rgba(w: i32, h: i32, c: [u8; 4]) -> Res<Image> {
    Image::new(Mode::Rgba, w, h, pil::Color::rgba(c[0], c[1], c[2], c[3]))
}

pub fn image_new_l(w: i32, h: i32, v: u8) -> Res<Image> {
    Image::new(Mode::L, w, h, pil::Color::gray(v))
}

pub fn rgba_color(c: [u8; 4]) -> pil::Color {
    pil::Color::rgba(c[0], c[1], c[2], c[3])
}

pub fn floor_div(a: i64, b: i64) -> i64 {
    a.div_euclid(b)
}
