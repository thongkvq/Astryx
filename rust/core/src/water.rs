//! Cau hinh nuoc + LED VGA theo nhiet do - port cua water_cfg.py, temp_led.py.

use serde_json::{Map, Number, Value};

use crate::py;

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

// ------------------------------------------------------------- hang so ------

#[derive(Debug, Clone, Copy)]
pub struct WaterDefault {
    pub source: &'static str,
    pub alarm_temp: f64,
    pub alarm_pressure_mbar: Option<f64>,
}

#[allow(dead_code)]
pub const DEFAULT_WATER: WaterDefault = WaterDefault {
    source: "auto",
    alarm_temp: 40.0,
    alarm_pressure_mbar: None,
};

pub const DEFAULT_CURVE_POINTS: [[i64; 2]; 5] = [[28, 30], [31, 40], [34, 55], [37, 75], [40, 100]];
pub const DEFAULT_CURVE_HYST: f64 = 1.0;
pub const ALARM_TEMP_MIN: f64 = 25.0;
pub const ALARM_TEMP_MAX: f64 = 70.0;
pub const ALARM_PRESSURE_MIN: f64 = -600.0;
pub const ALARM_PRESSURE_MAX: f64 = 600.0;
pub const TEMP_MODE: &str = "Theo nhiệt độ";

#[derive(Debug, Clone, Copy)]
pub struct TempLedDefault {
    pub source: &'static str,
    pub t_low: f64,
    pub t_high: f64,
    pub interval: f64,
    pub smooth: f64,
}

#[allow(dead_code)]
pub const TEMP_LED_DEFAULT: TempLedDefault = TempLedDefault {
    source: "gpu",
    t_low: 35.0,
    t_high: 60.0,
    interval: 2.0,
    smooth: 0.35,
};

#[allow(dead_code)]
pub const GPU_SOURCE: &str = "gpu";

/// RGB_UI_ZONES cua aorus_gpu.py: [("Quạt trái",[1]),("Quạt giữa",[2]),("Quạt phải",[0]),("LED cạnh",[3]),("Backplate",[5])].
const RGB_UI_ZONES_DEFAULT: [[i64; 1]; 5] = [[1], [2], [0], [3], [5]];

// ------------------------------------------------------ ma hoa JSON kieu ---

fn float_marker(s: &str) -> Value {
    let mut m = Map::new();
    m.insert("$f".to_string(), Value::String(s.to_string()));
    Value::Object(m)
}

/// Giai ma marker {"$f": ...} cua file mau thanh so thuc Python.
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

/// Ma hoa so thuc giong enc() cua record_led.py.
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

/// float(x) cua Python cho gia tri JSON; None khi TypeError/ValueError.
fn py_float_opt(v: &Value) -> Option<f64> {
    match v {
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n.as_f64(),
        Value::String(s) => parse_py_float(s),
        Value::Object(_) => special_float(v),
        _ => None,
    }
}

/// parse so thuc kieu float() cua Python (inf/infinity/nan, gach duoi giua so).
fn parse_py_float(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    let chars: Vec<char> = t.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if *c == '_' {
            let prev_ok = i > 0 && chars[i - 1].is_ascii_digit();
            let next_ok = i + 1 < chars.len() && chars[i + 1].is_ascii_digit();
            if !prev_ok || !next_ok {
                return None;
            }
        }
    }
    let clean: String = chars.iter().filter(|c| **c != '_').collect();
    let lower = clean.to_ascii_lowercase();
    let body = lower
        .strip_prefix('+')
        .or_else(|| lower.strip_prefix('-'))
        .unwrap_or(lower.as_str());
    let neg = lower.starts_with('-');
    if body == "inf" || body == "infinity" {
        return Some(if neg { f64::NEG_INFINITY } else { f64::INFINITY });
    }
    if body == "nan" {
        return Some(f64::NAN);
    }
    // Kiem tra cu phap so thap phan giong Python truoc khi parse.
    let bytes = clean.as_bytes();
    let mut i = 0usize;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let mut mantissa_digits = 0usize;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
        mantissa_digits += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
            mantissa_digits += 1;
        }
    }
    if mantissa_digits == 0 {
        return None;
    }
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        let mut exp_digits = 0usize;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
            exp_digits += 1;
        }
        if exp_digits == 0 {
            return None;
        }
    }
    if i != bytes.len() {
        return None;
    }
    // Chuan hoa ".5" va "5." cho parse::<f64>.
    let (mant, exp) = match clean.find(|c| c == 'e' || c == 'E') {
        Some(pos) => (&clean[..pos], &clean[pos..]),
        None => (clean.as_str(), ""),
    };
    let mut norm = String::new();
    if mant.starts_with('.') || mant.starts_with("+.") || mant.starts_with("-.") {
        if let Some(rest) = mant.strip_prefix('.') {
            norm.push_str("0.");
            norm.push_str(rest);
        } else {
            let (sign, rest) = mant.split_at(1);
            norm.push_str(sign);
            norm.push_str("0.");
            norm.push_str(&rest[1..]);
        }
    } else {
        norm.push_str(mant);
    }
    if norm.ends_with('.') {
        norm.push('0');
    }
    norm.push_str(exp);
    norm.parse::<f64>().ok()
}

/// Truthiness cua Python (so NaN la truthy, -0.0/0/rong/None la falsy).
fn truthy(v: &Value) -> bool {
    if let Some(f) = special_float(v) {
        return f != 0.0;
    }
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => {
            if n.is_f64() {
                n.as_f64().map(|x| x != 0.0).unwrap_or(false)
            } else if let Some(i) = n.as_i64() {
                i != 0
            } else {
                n.as_u64().map(|u| u != 0).unwrap_or(false)
            }
        }
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
    }
}

/// So kieu Python: int (bool tinh la int) hoac float.
#[derive(Debug, Clone, Copy)]
enum Num {
    Int(i128),
    Float(f64),
}

fn py_num(v: &Value) -> Option<Num> {
    match v {
        Value::Bool(b) => Some(Num::Int(if *b { 1 } else { 0 })),
        Value::Number(n) => {
            if n.is_f64() {
                n.as_f64().map(Num::Float)
            } else if let Some(i) = n.as_i64() {
                Some(Num::Int(i as i128))
            } else {
                n.as_u64().map(|u| Num::Int(u as i128))
            }
        }
        Value::Object(_) => special_float(v).map(Num::Float),
        _ => None,
    }
}

fn num_to_f64(n: Num) -> f64 {
    match n {
        Num::Int(i) => i as f64,
        Num::Float(f) => f,
    }
}

/// a - b cua Python (int-int giu int, con lai float).
fn num_sub(a: Num, b: Num) -> Num {
    match (a, b) {
        (Num::Int(x), Num::Int(y)) => match x.checked_sub(y) {
            Some(v) => Num::Int(v),
            None => Num::Float(x as f64 - y as f64),
        },
        _ => Num::Float(num_to_f64(a) - num_to_f64(b)),
    }
}

/// a + 1 cua Python.
fn num_add_one(a: Num) -> Num {
    match a {
        Num::Int(x) => match x.checked_add(1) {
            Some(v) => Num::Int(v),
            None => Num::Float(x as f64 + 1.0),
        },
        Num::Float(f) => Num::Float(f + 1.0),
    }
}

fn int_le_float(x: i128, y: f64) -> bool {
    if y.is_nan() {
        return false;
    }
    if y == f64::INFINITY {
        return true;
    }
    if y == f64::NEG_INFINITY {
        return false;
    }
    let fl = y.floor();
    if fl < i128::MIN as f64 {
        return false;
    }
    if fl >= i128::MAX as f64 {
        return true;
    }
    x <= fl as i128
}

fn float_le_int(x: f64, y: i128) -> bool {
    if x.is_nan() {
        return false;
    }
    if x == f64::NEG_INFINITY {
        return true;
    }
    if x == f64::INFINITY {
        return false;
    }
    let ce = x.ceil();
    if ce > i128::MAX as f64 {
        return false;
    }
    if ce < i128::MIN as f64 {
        return true;
    }
    ce as i128 <= y
}

/// a <= b cua Python cho so.
fn num_le(a: Num, b: Num) -> bool {
    match (a, b) {
        (Num::Int(x), Num::Int(y)) => x <= y,
        (Num::Int(x), Num::Float(y)) => int_le_float(x, y),
        (Num::Float(x), Num::Int(y)) => float_le_int(x, y),
        (Num::Float(x), Num::Float(y)) => x <= y,
    }
}

/// Thu tu theo kieu Python: min(a, b) tra b neu b < a, nguoc lai a.
fn py_min_f64(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

/// max(a, b) cua Python: tra b neu b > a, nguoc lai a.
fn py_max_f64(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

fn int_to_value(n: i128) -> Value {
    if n >= i64::MIN as i128 && n <= i64::MAX as i128 {
        Value::from(n as i64)
    } else if n >= 0 && n <= u64::MAX as i128 {
        Value::from(n as u64)
    } else {
        encode_f64(n as f64)
    }
}

// ----------------------------------------------------------- fill_cfg -------

/// fill_cfg(cfg) cua water_cfg.py. Sua truc tiep cfg (args[0]), tra ve cfg["water"].
pub fn fill_cfg(cfg: &mut Value) -> Result<Value, Error> {
    let cfg_is_marker = special_float(cfg).is_some();
    let cfg_map = match cfg {
        Value::Object(m) if !cfg_is_marker => m,
        _ => return Err(err("AttributeError")),
    };
    let reset = match cfg_map.get("water") {
        None => {
            cfg_map.insert("water".to_string(), Value::Object(Map::new()));
            false
        }
        Some(Value::Object(_)) => special_float(cfg_map.get("water").unwrap()).is_some(),
        Some(_) => true,
    };
    if reset {
        cfg_map.insert("water".to_string(), Value::Object(Map::new()));
    }
    let w = match cfg_map.get_mut("water") {
        Some(Value::Object(m)) => m,
        _ => return Err(err("AttributeError")),
    };

    let src = match w.get("source") {
        Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_string(),
        _ => "auto".to_string(),
    };
    w.insert("source".to_string(), Value::String(src));

    let is_explicit_null = matches!(w.get("alarm_temp"), Some(Value::Null));
    let new_temp = if is_explicit_null {
        Value::Null
    } else {
        let mut t = match w.get("alarm_temp") {
            Some(v) => py_float_opt(v).unwrap_or(DEFAULT_WATER.alarm_temp),
            None => DEFAULT_WATER.alarm_temp,
        };
        if !t.is_finite() {
            t = DEFAULT_WATER.alarm_temp;
        }
        let r = py::round_nd(t, 1);
        let m = if r < ALARM_TEMP_MAX { r } else { ALARM_TEMP_MAX };
        let res = if m > ALARM_TEMP_MIN { m } else { ALARM_TEMP_MIN };
        encode_f64(res)
    };
    w.insert("alarm_temp".to_string(), new_temp);

    let new_ap = match w.get("alarm_pressure_mbar") {
        None | Some(Value::Null) => Value::Null,
        Some(raw) => match py_float_opt(raw) {
            Some(p) if p.is_finite() => {
                let r = py::round_nd(p, 1);
                let m = if r < ALARM_PRESSURE_MAX { r } else { ALARM_PRESSURE_MAX };
                let res = if m > ALARM_PRESSURE_MIN { m } else { ALARM_PRESSURE_MIN };
                encode_f64(res)
            }
            _ => Value::Null,
        },
    };
    w.insert("alarm_pressure_mbar".to_string(), new_ap);

    Ok(Value::Object(w.clone()))
}

// -------------------------------------------------------- default_curve -----

pub fn default_curve() -> Value {
    let points = Value::Array(
        DEFAULT_CURVE_POINTS
            .iter()
            .map(|p| Value::Array(vec![Value::from(p[0]), Value::from(p[1])]))
            .collect(),
    );
    let mut m = Map::new();
    m.insert("ok".to_string(), Value::Bool(true));
    m.insert("points".to_string(), points);
    m.insert("hyst".to_string(), encode_f64(DEFAULT_CURVE_HYST));
    Value::Object(m)
}

// ------------------------------------------------------- evaluate_alarm -----

fn alarm_object(kind: &str, message: String) -> Value {
    let mut m = Map::new();
    m.insert("type".to_string(), Value::String(kind.to_string()));
    m.insert("message".to_string(), Value::String(message));
    Value::Object(m)
}

pub fn evaluate_alarm(temp: &Value, pressure_mbar: &Value, w: &Value) -> Result<Value, Error> {
    let empty = Map::new();
    let wmap: &Map<String, Value> = if truthy(w) {
        match w {
            Value::Object(m) if special_float(w).is_none() => m,
            _ => return Err(err("AttributeError")),
        }
    } else {
        &empty
    };

    let mut alarm: Option<Value> = None;
    if !temp.is_null() {
        if let Some(at) = wmap.get("alarm_temp") {
            if !at.is_null() {
                if let (Some(t), Some(thr)) = (py_float_opt(temp), py_float_opt(at)) {
                    if t.is_finite() && thr.is_finite() && t > thr {
                        let msg = format!(
                            "Cảnh báo nhiệt nước: {:.1}°C (ngưỡng {:.1}°C).",
                            t, thr
                        );
                        alarm = Some(alarm_object("temp", msg));
                    }
                }
            }
        }
    }
    if alarm.is_none() && !pressure_mbar.is_null() {
        if let Some(ap) = wmap.get("alarm_pressure_mbar") {
            if !ap.is_null() {
                if let (Some(p), Some(thr)) = (py_float_opt(pressure_mbar), py_float_opt(ap)) {
                    if p.is_finite() && thr.is_finite() && p < thr {
                        let msg = format!(
                            "Cảnh báo áp suất LEAKSHIELD: {:.1} mbar (ngưỡng {:.1} mbar).",
                            p, thr
                        );
                        alarm = Some(alarm_object("pressure", msg));
                    }
                }
            }
        }
    }
    Ok(match alarm {
        Some(v) => v,
        None => Value::Null,
    })
}

// --------------------------------------------------------- temp_targets -----

fn is_temp_mode(v: &Value) -> bool {
    matches!(v, Value::String(s) if s == TEMP_MODE)
}

fn default_zone_map() -> Value {
    Value::Array(
        RGB_UI_ZONES_DEFAULT
            .iter()
            .map(|ids| Value::Array(ids.iter().map(|&i| Value::from(i)).collect()))
            .collect(),
    )
}

/// enumerate(zmap) cua Python: list, str (ky tu), dict (khoa).
fn iterate_zmap(v: &Value) -> Result<Vec<Value>, Error> {
    if special_float(v).is_some() {
        return Err(err("TypeError"));
    }
    match v {
        Value::Array(a) => Ok(a.clone()),
        Value::String(s) => Ok(s
            .chars()
            .map(|c| Value::String(c.to_string()))
            .collect()),
        Value::Object(m) => Ok(m.keys().map(|k| Value::String(k.clone())).collect()),
        _ => Err(err("TypeError")),
    }
}

/// len(x) cua Python.
fn py_len(v: &Value) -> Result<usize, Error> {
    if special_float(v).is_some() {
        return Err(err("TypeError"));
    }
    match v {
        Value::Array(a) => Ok(a.len()),
        Value::String(s) => Ok(s.chars().count()),
        Value::Object(m) => Ok(m.len()),
        _ => Err(err("TypeError")),
    }
}

/// zs[zi] cua Python: list, str; dict key int -> KeyError.
fn index_zone_list(zs: &Value, zi: usize) -> Result<Value, Error> {
    if special_float(zs).is_some() {
        return Err(err("TypeError"));
    }
    match zs {
        Value::Array(a) => a.get(zi).cloned().ok_or_else(|| err("IndexError")),
        Value::String(s) => s
            .chars()
            .nth(zi)
            .map(|c| Value::String(c.to_string()))
            .ok_or_else(|| err("IndexError")),
        Value::Object(_) => Err(err("KeyError")),
        _ => Err(err("TypeError")),
    }
}

pub fn temp_targets(gc: &Value) -> Result<Value, Error> {
    let gc_map = match gc {
        Value::Object(m) if special_float(gc).is_none() => m,
        _ => return Err(err("AttributeError")),
    };

    let zmap = match gc_map.get("rgb_zone_map") {
        Some(v) if truthy(v) => v.clone(),
        _ => default_zone_map(),
    };
    let sync = match gc_map.get("rgb_sync") {
        Some(v) => truthy(v),
        None => true,
    };
    let mut out: Vec<Value> = Vec::new();

    if sync {
        let mode_ok = gc_map.get("rgb_mode").map(is_temp_mode).unwrap_or(false);
        if mode_ok {
            let items = iterate_zmap(&zmap)?;
            for (zi, hws) in items.into_iter().enumerate() {
                let colors = gc_map
                    .get("rgb_colors")
                    .cloned()
                    .ok_or_else(|| err("KeyError"))?;
                let brightness = gc_map
                    .get("rgb_brightness")
                    .cloned()
                    .ok_or_else(|| err("KeyError"))?;
                out.push(Value::Array(vec![
                    Value::from(zi as i64),
                    hws,
                    colors,
                    brightness,
                ]));
            }
        }
        return Ok(Value::Array(out));
    }

    let zs = gc_map
        .get("rgb_zones")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let items = iterate_zmap(&zmap)?;
    for (zi, hws) in items.into_iter().enumerate() {
        let n = py_len(&zs)?;
        if zi < n {
            let zone = index_zone_list(&zs, zi)?;
            let zone_map = match &zone {
                Value::Object(m) if special_float(&zone).is_none() => m,
                _ => return Err(err("AttributeError")),
            };
            let mode_ok = zone_map.get("mode").map(is_temp_mode).unwrap_or(false);
            if mode_ok {
                let off = zone_map.get("off").map(truthy).unwrap_or(false);
                if !off {
                    let colors = zone_map
                        .get("colors")
                        .cloned()
                        .ok_or_else(|| err("KeyError"))?;
                    let brightness = zone_map
                        .get("brightness")
                        .cloned()
                        .ok_or_else(|| err("KeyError"))?;
                    out.push(Value::Array(vec![
                        Value::from(zi as i64),
                        hws,
                        colors,
                        brightness,
                    ]));
                }
            }
        }
    }
    Ok(Value::Array(out))
}

// -------------------------------------------------------------- _hex --------

/// int(s, 16) cua Python.
fn parse_int_hex(s: &str) -> Option<i64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    let chars: Vec<char> = t.chars().collect();
    let mut i = 0usize;
    let mut neg = false;
    if i < chars.len() && (chars[i] == '+' || chars[i] == '-') {
        neg = chars[i] == '-';
        i += 1;
    }
    if i >= chars.len() {
        return None;
    }
    let mut allow_leading_underscore = false;
    if i + 1 < chars.len() && chars[i] == '0' && (chars[i + 1] == 'x' || chars[i + 1] == 'X') {
        i += 2;
        allow_leading_underscore = true;
    }
    let digit_start = i;
    let mut any_digit = false;
    let mut value: u128 = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '_' {
            let prev_ok = if i == digit_start {
                allow_leading_underscore
            } else {
                chars[i - 1].is_ascii_hexdigit()
            };
            let next_ok = i + 1 < chars.len() && chars[i + 1].is_ascii_hexdigit();
            if !prev_ok || !next_ok {
                return None;
            }
            i += 1;
            continue;
        }
        let d = c.to_digit(16)?;
        any_digit = true;
        value = value.checked_mul(16)?.checked_add(d as u128)?;
        i += 1;
    }
    if !any_digit {
        return None;
    }
    let v = value as i128;
    let n = if neg { -v } else { v };
    if n < i64::MIN as i128 || n > i64::MAX as i128 {
        return None;
    }
    Some(n as i64)
}

/// Tra tuple (r, g, b) tu chuoi mau.
fn hex_tuple(h: &Value) -> Result<[i64; 3], Error> {
    let s = match h {
        Value::String(s) => s,
        _ => return Err(err("AttributeError")),
    };
    let stripped = s.trim_start_matches('#');
    let chars: Vec<char> = stripped.chars().collect();
    let mut out = [0i64; 3];
    for (k, start) in [0usize, 2, 4].iter().enumerate() {
        let part: String = if *start < chars.len() {
            chars[*start..(*start + 2).min(chars.len())].iter().collect()
        } else {
            String::new()
        };
        match parse_int_hex(&part) {
            Some(v) => out[k] = v,
            None => return Err(err("ValueError")),
        }
    }
    Ok(out)
}

pub fn _hex(h: &Value) -> Result<Value, Error> {
    let rgb = hex_tuple(h)?;
    Ok(Value::Array(vec![
        Value::from(rgb[0]),
        Value::from(rgb[1]),
        Value::from(rgb[2]),
    ]))
}

// ----------------------------------------------------------- gradient -------

pub fn gradient(
    t: &Value,
    t_low: &Value,
    t_high: &Value,
    colors: &Value,
) -> Result<Value, Error> {
    let sliced: Vec<Value> = if special_float(colors).is_some() {
        return Err(err("TypeError"));
    } else {
        match colors {
            Value::Array(a) => a.iter().take(3).cloned().collect(),
            Value::String(s) => s
                .chars()
                .take(3)
                .map(|c| Value::String(c.to_string()))
                .collect(),
            _ => return Err(err("TypeError")),
        }
    };
    let mut c: Vec<[i64; 3]> = Vec::with_capacity(3);
    for col in &sliced {
        c.push(hex_tuple(col)?);
    }
    while c.len() < 3 {
        c.push([255, 0, 0]);
    }

    let tn = py_num(t).ok_or_else(|| err("TypeError"))?;
    let low = py_num(t_low).ok_or_else(|| err("TypeError"))?;
    let mut high = py_num(t_high).ok_or_else(|| err("TypeError"))?;
    if num_le(high, low) {
        high = num_add_one(low);
    }
    let base = num_to_f64(num_sub(tn, low));
    let span = num_to_f64(num_sub(high, low));
    let x = base / span;
    let m = py_min_f64(1.0, x);
    let f = py_max_f64(0.0, m);
    let (a, b, k) = if f <= 0.5 {
        (c[0], c[1], f * 2.0)
    } else {
        (c[1], c[2], (f - 0.5) * 2.0)
    };
    let mut out = Vec::with_capacity(3);
    for i in 0..3 {
        let v = a[i] as f64 + (b[i] - a[i]) as f64 * k;
        let r = py::round(v);
        out.push(Value::from(r as i64));
    }
    Ok(Value::Array(out))
}

// ------------------------------------------------------------- _quant -------

/// Cac phan tu rgb duyet duoc cua Python: list, str (ky tu), dict (khoa).
fn iter_rgb(v: &Value) -> Result<Vec<Value>, Error> {
    if special_float(v).is_some() {
        return Err(err("TypeError"));
    }
    match v {
        Value::Array(a) => Ok(a.clone()),
        Value::String(s) => Ok(s.chars().map(|c| Value::String(c.to_string())).collect()),
        Value::Object(m) => Ok(m.keys().map(|k| Value::String(k.clone())).collect()),
        _ => Err(err("TypeError")),
    }
}

/// // cua Python cho hai so nguyen.
fn int_floordiv(a: i128, b: i128) -> Result<i128, Error> {
    if b == 0 {
        return Err(err("ZeroDivisionError"));
    }
    let q = a / b;
    let r = a % b;
    if r != 0 && ((r < 0) != (b < 0)) {
        Ok(q - 1)
    } else {
        Ok(q)
    }
}

/// // cua Python cho so thuc (theo _float_div_mod cua CPython).
fn float_floordiv(vx: f64, wx: f64) -> Result<f64, Error> {
    if wx == 0.0 {
        return Err(err("ZeroDivisionError"));
    }
    let mod_ = vx % wx;
    let mut div = (vx - mod_) / wx;
    if mod_ != 0.0 {
        if (wx < 0.0) != (mod_ < 0.0) {
            div -= 1.0;
        }
    }
    if div != 0.0 {
        let mut floordiv = div.floor();
        if div - floordiv > 0.5 {
            floordiv += 1.0;
        }
        Ok(floordiv)
    } else {
        Ok(0.0_f64.copysign(vx / wx))
    }
}

pub fn _quant(rgb: &Value, step: &Value) -> Result<Value, Error> {
    let items = iter_rgb(rgb)?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let vn = py_num(&item).ok_or_else(|| err("TypeError"))?;
        let sn = py_num(step).ok_or_else(|| err("TypeError"))?;
        match (vn, sn) {
            (Num::Int(v), Num::Int(st)) => {
                let q = int_floordiv(v, st)?;
                let prod = match q.checked_mul(st) {
                    Some(p) => p,
                    None => return Err(err("OverflowError")),
                };
                // min(255, prod): 255 la int, prod la int.
                let res = if prod < 255 { prod } else { 255 };
                out.push(int_to_value(res));
            }
            _ => {
                let vf = num_to_f64(vn);
                let sf = num_to_f64(sn);
                let q = float_floordiv(vf, sf)?;
                let prod = q * sf;
                // min(255, prod): neu prod < 255 tra float, nguoc lai tra int 255.
                if prod < 255.0 {
                    out.push(encode_f64(prod));
                } else {
                    out.push(Value::from(255i64));
                }
            }
        }
    }
    Ok(Value::Array(out))
}

// --------------------------------------------------------------- eval -------

pub fn eval(name: &str, args: &mut [Value]) -> Result<Value, Error> {
    match name {
        "fill_cfg" => {
            let cfg = args.get_mut(0).ok_or_else(|| err("TypeError"))?;
            fill_cfg(cfg)
        }
        "default_curve" => Ok(default_curve()),
        "evaluate_alarm" => {
            let temp = args.get(0).ok_or_else(|| err("TypeError"))?;
            let pressure = args.get(1).ok_or_else(|| err("TypeError"))?;
            let w = args.get(2).ok_or_else(|| err("TypeError"))?;
            evaluate_alarm(temp, pressure, w)
        }
        "temp_targets" => {
            let gc = args.get(0).ok_or_else(|| err("TypeError"))?;
            temp_targets(gc)
        }
        "_hex" => {
            let h = args.get(0).ok_or_else(|| err("TypeError"))?;
            _hex(h)
        }
        "gradient" => {
            let t = args.get(0).ok_or_else(|| err("TypeError"))?;
            let t_low = args.get(1).ok_or_else(|| err("TypeError"))?;
            let t_high = args.get(2).ok_or_else(|| err("TypeError"))?;
            let colors = args.get(3).ok_or_else(|| err("TypeError"))?;
            gradient(t, t_low, t_high, colors)
        }
        "_quant" => {
            let rgb = args.get(0).ok_or_else(|| err("TypeError"))?;
            let default_step = Value::from(8i64);
            let step = args.get(1).unwrap_or(&default_step);
            _quant(rgb, step)
        }
        _ => Err(Error::new("AttributeError", format!("water khong co {name}"))),
    }
}
