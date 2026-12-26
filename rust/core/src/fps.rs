//! FPS game dang chay (PresentMon) - port phan doc CSV va tinh FPS cua fps_pm.py.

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

// -- float() / int() cua Python ---------------------------------------------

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

fn py_int_value(s: &str) -> Option<Value> {
    let t = py_strip(s);
    let ascii = py_float_transform(t)?;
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
    let mut i = 0usize;
    let cb = cleaned.as_bytes();
    let neg = if i < cb.len() && (cb[i] == b'+' || cb[i] == b'-') {
        let n = cb[i] == b'-';
        i += 1;
        n
    } else {
        false
    };
    if i >= cb.len() {
        return None;
    }
    for &b in &cb[i..] {
        if !b.is_ascii_digit() {
            return None;
        }
    }
    if neg {
        let v = cleaned.parse::<i64>().ok()?;
        Some(Value::Number(Number::from(v)))
    } else {
        if let Ok(v) = cleaned.parse::<i64>() {
            Some(Value::Number(Number::from(v)))
        } else if let Ok(v) = cleaned.parse::<u64>() {
            Some(Value::Number(Number::from(v)))
        } else {
            None
        }
    }
}

// -- so sanh / so hoc kieu Python -------------------------------------------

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

fn py_num(v: &Value) -> Result<f64, Error> {
    as_num(v).ok_or_else(|| err("TypeError"))
}

fn py_iter_values(v: &Value) -> Result<Vec<Value>, Error> {
    match v {
        Value::Array(a) => Ok(a.clone()),
        Value::String(s) => Ok(s.chars().map(|c| Value::String(c.to_string())).collect()),
        Value::Object(o) => Ok(o.keys().map(|k| Value::String(k.clone())).collect()),
        _ => Err(err("TypeError")),
    }
}

// -- state cua FpsMonitor ---------------------------------------------------

#[derive(Clone)]
struct FrameItem {
    a: Value,
    t: Value,
    ms: Value,
}

#[derive(Clone)]
struct FrameEntry {
    pid: Value,
    sc: Value,
    items: Vec<FrameItem>,
}

struct Mon {
    frames: Vec<FrameEntry>,
    apps: Vec<(Value, Value)>,
    last_state: Option<Vec<Value>>,
    error: Value,
    logs: Vec<Value>,
}

fn find_app(apps: &[(Value, Value)], pid: &Value) -> Option<usize> {
    apps.iter().position(|(k, _)| py_eq(k, pid))
}

fn append_item(entry: &mut FrameEntry, item: FrameItem) {
    entry.items.push(item);
    if entry.items.len() > 2000 {
        let drop = entry.items.len() - 2000;
        entry.items.drain(0..drop);
    }
}

fn ensure_logs(st: &mut Value) {
    if let Value::Object(obj) = st {
        if !obj.contains_key("logs") {
            obj.insert("logs".to_string(), Value::Array(Vec::new()));
        }
    }
}

fn load_state(st: &Value) -> Result<Mon, Error> {
    let obj = match st {
        Value::Object(o) => o,
        _ => return Err(err("TypeError")),
    };
    let mut frames: Vec<FrameEntry> = Vec::new();
    let frames_v = obj.get("frames").cloned().unwrap_or(Value::Null);
    if py_truthy(&frames_v) {
        for entry in py_iter_values(&frames_v)? {
            let arr = match entry {
                Value::Array(a) if a.len() == 3 => a,
                _ => return Err(err("ValueError")),
            };
            let pid = arr[0].clone();
            let sc = arr[1].clone();
            let mut items: Vec<FrameItem> = Vec::new();
            for item in py_iter_values(&arr[2])? {
                let it = match item {
                    Value::Array(a) if a.len() == 3 => a,
                    _ => return Err(err("ValueError")),
                };
                items.push(FrameItem {
                    a: it[0].clone(),
                    t: it[1].clone(),
                    ms: it[2].clone(),
                });
            }
            if items.len() > 2000 {
                let drop = items.len() - 2000;
                items.drain(0..drop);
            }
            if let Some(existing) = frames
                .iter_mut()
                .find(|e| py_eq(&e.pid, &pid) && py_eq(&e.sc, &sc))
            {
                existing.items = items;
            } else {
                frames.push(FrameEntry { pid, sc, items });
            }
        }
    }
    let mut apps: Vec<(Value, Value)> = Vec::new();
    let apps_v = obj.get("apps").cloned().unwrap_or(Value::Null);
    if py_truthy(&apps_v) {
        for entry in py_iter_values(&apps_v)? {
            let arr = match entry {
                Value::Array(a) if a.len() == 2 => a,
                _ => return Err(err("ValueError")),
            };
            let pid = arr[0].clone();
            let app = arr[1].clone();
            if let Some(existing) = apps.iter_mut().find(|(k, _)| py_eq(k, &pid)) {
                existing.1 = app;
            } else {
                apps.push((pid, app));
            }
        }
    }
    let ls_v = obj.get("last_state").cloned().unwrap_or(Value::Null);
    let last_state = if ls_v.is_null() {
        None
    } else {
        Some(py_iter_values(&ls_v)?)
    };
    let error = obj.get("error").cloned().unwrap_or(Value::Null);
    let logs = match obj.get("logs") {
        Some(Value::Array(a)) => a.clone(),
        Some(v) if !v.is_null() => return Err(err("AttributeError")),
        _ => Vec::new(),
    };
    Ok(Mon { frames, apps, last_state, error, logs })
}

fn save_state(st: &mut Value, mon: &Mon) -> Result<(), Error> {
    let obj = match st {
        Value::Object(o) => o,
        _ => return Err(err("TypeError")),
    };
    let frames_v: Vec<Value> = mon
        .frames
        .iter()
        .map(|e| {
            let items: Vec<Value> = e
                .items
                .iter()
                .map(|it| Value::Array(vec![it.a.clone(), it.t.clone(), it.ms.clone()]))
                .collect();
            Value::Array(vec![e.pid.clone(), e.sc.clone(), Value::Array(items)])
        })
        .collect();
    let apps_v: Vec<Value> = mon
        .apps
        .iter()
        .map(|(p, a)| Value::Array(vec![p.clone(), a.clone()]))
        .collect();
    let last_v = match &mon.last_state {
        Some(ls) => Value::Array(ls.clone()),
        None => Value::Null,
    };
    obj.insert("frames".to_string(), Value::Array(frames_v));
    obj.insert("apps".to_string(), Value::Array(apps_v));
    obj.insert("last_state".to_string(), last_v);
    obj.insert("error".to_string(), mon.error.clone());
    obj.insert("logs".to_string(), Value::Array(mon.logs.clone()));
    Ok(())
}

// -- _reader ----------------------------------------------------------------

fn reader_impl(state: &mut Value, lines_v: &Value, now_v: &Value) -> Result<Value, Error> {
    ensure_logs(state);
    let mut mon = load_state(state)?;
    let lines = py_iter_values(lines_v)?;
    let mut cols: Option<Vec<String>> = None;
    let mut i_app: Option<usize> = None;
    let mut i_pid: Option<usize> = None;
    let mut i_sc: Option<usize> = None;
    let mut i_ft: Option<usize> = None;
    let mut i_t: Option<usize> = None;
    let mut n_lines: u64 = 0;
    for line_v in lines {
        let raw_line = match line_v {
            Value::String(s) => s,
            _ => return Err(err("AttributeError")),
        };
        let line = py_strip(&raw_line).to_string();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<String> = line.split(',').map(|s| s.to_string()).collect();
        let first = parts.first().map(|s| s.as_str()).unwrap_or("");
        if cols.is_none() || first == "Application" {
            if first != "Application" {
                continue;
            }
            let c = parts;
            let col = |names: &[&str]| -> Option<usize> {
                for nm in names {
                    if let Some(p) = c.iter().position(|x| x == nm) {
                        return Some(p);
                    }
                }
                None
            };
            i_app = col(&["Application"]);
            i_pid = col(&["ProcessID"]);
            i_sc = col(&["SwapChainAddress"]);
            i_ft = col(&["FrameTime"]).or_else(|| col(&["MsBetweenPresents"]));
            i_t = col(&["CPUStartTime"]).or_else(|| col(&["TimeInSeconds"]));
            let ncols = c.len();
            let joined = c.iter().take(12).cloned().collect::<Vec<_>>().join(",");
            cols = Some(c);
            if i_pid.is_none() || i_ft.is_none() {
                mon.logs.push(Value::String(format!(
                    "FPS: định dạng PresentMon lạ, bỏ qua: {}",
                    joined
                )));
                break;
            }
            mon.logs.push(Value::String(format!(
                "FPS: PresentMon đang gửi số ({} cột).",
                ncols
            )));
            continue;
        }
        let (pid_i, ft_i) = match (i_pid, i_ft) {
            (Some(a), Some(b)) => (a, b),
            _ => continue,
        };
        if parts.len() <= pid_i.max(ft_i) {
            continue;
        }
        let pid_val = match py_int_value(&parts[pid_i]) {
            Some(v) => v,
            None => continue,
        };
        let ms = match py_float_parse(&parts[ft_i]) {
            Some(v) => v,
            None => continue,
        };
        if !(0.05 < ms && ms < 1000.0) {
            continue;
        }
        let t_val = match i_t {
            Some(idx) => match parts.get(idx) {
                Some(s) => match py_float_parse(s) {
                    Some(v) => encode_f64(v),
                    None => Value::Null,
                },
                None => Value::Null,
            },
            None => Value::Null,
        };
        let sc_val = match i_sc {
            Some(idx) if idx < parts.len() => Value::String(parts[idx].clone()),
            _ => Value::String(String::new()),
        };
        n_lines += 1;
        let item = FrameItem {
            a: now_v.clone(),
            t: t_val,
            ms: encode_f64(ms),
        };
        if let Some(existing) = mon
            .frames
            .iter_mut()
            .find(|e| py_eq(&e.pid, &pid_val) && py_eq(&e.sc, &sc_val))
        {
            append_item(existing, item);
        } else {
            mon.frames.push(FrameEntry {
                pid: pid_val.clone(),
                sc: sc_val,
                items: vec![item],
            });
        }
        if let Some(ia) = i_app {
            if ia < parts.len() && find_app(&mon.apps, &pid_val).is_none() {
                mon.apps.push((pid_val, Value::String(parts[ia].clone())));
            }
        }
    }
    mon.error = Value::String("PresentMon đã dừng".to_string());
    mon.logs.push(Value::String(format!(
        "FPS: PresentMon dừng bất ngờ (mã 0, đã nhận {} khung).",
        n_lines
    )));
    save_state(state, &mon)?;
    Ok(state.clone())
}

// -- fps --------------------------------------------------------------------

fn fps_impl(
    state: &mut Value,
    pid_v: &Value,
    full_v: &Value,
    now_v: &Value,
    need_v: &Value,
) -> Result<Value, Error> {
    ensure_logs(state);
    let mut mon = load_state(state)?;
    let now = py_num(now_v)?;
    let full = py_truthy(full_v);
    let need_fs = py_truthy(need_v);
    let mut best: Option<(usize, f64)> = None;
    let mut has_frames = false;
    for entry in mon.frames.iter_mut() {
        loop {
            if entry.items.is_empty() {
                break;
            }
            let a = py_num(&entry.items[0].a)?;
            if now - a > 6.0 {
                entry.items.remove(0);
            } else {
                break;
            }
        }
        if !py_eq(&entry.pid, pid_v) || entry.items.is_empty() {
            continue;
        }
        let last_a = match entry.items.last() {
            Some(last) => py_num(&last.a)?,
            None => continue,
        };
        if now - last_a > 3.0 {
            continue;
        }
        has_frames = true;
        let last_t = match entry.items.last() {
            Some(last) => last.t.clone(),
            None => continue,
        };
        let mut recent: Vec<f64> = Vec::new();
        if !last_t.is_null() {
            let lt = py_num(&last_t)?;
            for it in entry.items.iter() {
                if !it.t.is_null() {
                    let t = py_num(&it.t)?;
                    if lt - t < 1.0 {
                        recent.push(py_num(&it.ms)?);
                    }
                }
            }
        } else {
            for it in entry.items.iter() {
                let a = py_num(&it.a)?;
                if now - a <= 2.0 {
                    recent.push(py_num(&it.ms)?);
                }
            }
        }
        let better = match &best {
            None => true,
            Some((n, _)) => recent.len() > *n,
        };
        if recent.len() >= 2 && better {
            let mut sum = 0.0_f64;
            for m in recent.iter() {
                sum += *m;
            }
            best = Some((recent.len(), sum));
        }
    }
    mon.frames.retain(|e| !e.items.is_empty());
    let app = match find_app(&mon.apps, pid_v) {
        Some(i) => mon.apps[i].1.clone(),
        None => Value::String(String::new()),
    };
    let gaming = best.is_some() && (full || !need_fs);
    let state_tuple = vec![
        pid_v.clone(),
        Value::Bool(gaming),
        Value::Bool(full),
        Value::Bool(has_frames),
    ];
    let same = match &mon.last_state {
        Some(ls) => {
            ls.len() == state_tuple.len()
                && ls.iter().zip(state_tuple.iter()).all(|(a, b)| py_eq(a, b))
        }
        None => false,
    };
    if !same {
        mon.last_state = Some(state_tuple.clone());
        if gaming {
            let app_or = if py_truthy(&app) { py_str(&app) } else { "?".to_string() };
            mon.logs.push(Value::String(format!(
                "FPS: đang chơi game {} (pid {}).",
                app_or,
                py_str(pid_v)
            )));
        } else {
            let full_s = if full { "có" } else { "không" };
            let hf_s = if has_frames { "có" } else { "không" };
            mon.logs.push(Value::String(format!(
                "FPS: không tính là game · cửa sổ trước pid {} {} · phủ kín màn: {} · có khung hình: {}",
                py_str(pid_v),
                py_str(&app),
                full_s,
                hf_s
            )));
        }
    }
    let result: Option<f64> = if !gaming {
        None
    } else {
        let (count, sum) = match best {
            Some(v) => v,
            None => return Ok(Value::Null),
        };
        if sum == 0.0 {
            return Err(err("ZeroDivisionError"));
        }
        Some(1000.0 * (count as f64) / sum)
    };
    save_state(state, &mon)?;
    Ok(match result {
        Some(v) => encode_f64(v),
        None => Value::Null,
    })
}

// ------------------------------------------------------ API cong khai ------

/// `FpsMonitor._reader`: nhan cac dong CSV (moi phan tu 1 dong, co the kem newline),
/// doc voi moc dong ho `now`, sua `state` tai cho (frames, apps, error, logs).
pub fn reader(state: &mut Value, lines: &[String], now: f64) -> Result<(), Error> {
    let lines_v = Value::Array(lines.iter().map(|s| Value::String(s.clone())).collect());
    let now_v = encode_f64(now);
    reader_impl(state, &lines_v, &now_v)?;
    Ok(())
}

/// `FpsMonitor.fps`: tinh FPS cua cua so phia truoc; `pid` giu kieu Python (int/str/null...),
/// `full` = cua so phu kin man, `need_fullscreen` = co yeu cau phu kin man de tinh la game.
/// Sua `state` tai cho va tra ve float (hoac Null khi khong tinh la game).
pub fn fps(
    state: &mut Value,
    pid: &Value,
    full: bool,
    now: f64,
    need_fullscreen: bool,
) -> Result<Value, Error> {
    fps_impl(
        state,
        pid,
        &Value::Bool(full),
        &encode_f64(now),
        &Value::Bool(need_fullscreen),
    )
}

fn reader_eval(args: &mut [Value]) -> Result<Value, Error> {
    if args.is_empty() {
        return Err(err("TypeError"));
    }
    let lines_v = args.get(1).cloned().unwrap_or(Value::Null);
    let now_v = args.get(2).cloned().unwrap_or(Value::Null);
    reader_impl(&mut args[0], &lines_v, &now_v)
}

fn compute_fps(args: &mut [Value]) -> Result<Value, Error> {
    if args.len() < 4 {
        return Err(err("TypeError"));
    }
    let pid_v = args[1].clone();
    let full_v = args[2].clone();
    let now_v = args[3].clone();
    let need_v = args.get(4).cloned().unwrap_or(Value::Bool(true));
    fps_impl(&mut args[0], &pid_v, &full_v, &now_v, &need_v)
}

pub fn eval(name: &str, args: &mut [Value]) -> Result<Value, Error> {
    match name {
        "_reader" => reader_eval(args),
        "fps" => compute_fps(args),
        _ => Err(Error::new("AttributeError", format!("fps khong co {name}"))),
    }
}
