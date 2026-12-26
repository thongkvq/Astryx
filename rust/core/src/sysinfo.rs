//! Port sysinfo.py + phan cache/rig_summary cua astryx_api.py.
//! Chi doc du lieu, khong goi Windows; cac ham goi he thong duoc truyen tham so.

use std::cmp::Ordering;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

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

const RIG_KEYS: [&str; 5] = ["CPU", "MAINBOARD", "GPU", "MEMORY", "DISPLAY"];

// ------------------------------------------------------------ marker JSON ----

fn float_marker(s: &str) -> Value {
    let mut m = Map::new();
    m.insert("$f".to_string(), Value::String(s.to_string()));
    Value::Object(m)
}

fn f_marker(v: &Value) -> Option<f64> {
    if let Value::Object(m) = v {
        if m.len() == 1 {
            if let Some(Value::String(s)) = m.get("$f") {
                return match s.as_str() {
                    "nan" => Some(f64::NAN),
                    "inf" => Some(f64::INFINITY),
                    "-inf" => Some(f64::NEG_INFINITY),
                    "-0.0" => Some(-0.0_f64),
                    _ => None,
                };
            }
        }
    }
    None
}

fn b_marker(v: &Value) -> Option<&str> {
    if let Value::Object(m) = v {
        if m.len() == 1 {
            if let Some(Value::String(s)) = m.get("$b") {
                return Some(s.as_str());
            }
        }
    }
    None
}

/// La dict that cua Python (khong tinh marker $f/$b).
fn is_py_dict(v: &Value) -> bool {
    matches!(v, Value::Object(m) if !(m.len() == 1 && (m.contains_key("$f") || m.contains_key("$b"))))
}

fn as_py_dict(v: &Value) -> Result<&Map<String, Value>, Error> {
    if is_py_dict(v) {
        if let Value::Object(m) = v {
            return Ok(m);
        }
    }
    Err(err("AttributeError"))
}

/// encode_f64 giong enc() cua record_hub.py.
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

fn py_isspace(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}')
}

fn py_trim(s: &str) -> &str {
    s.trim_matches(|c: char| py_isspace(c))
}

fn py_split_ws(s: &str) -> Vec<String> {
    s.split(|c: char| py_isspace(c))
        .filter(|t| !t.is_empty())
        .map(|t| t.to_string())
        .collect()
}

#[derive(Debug, Clone, Copy)]
enum Num {
    Int(i128),
    Float(f64),
}

fn num_of(v: &Value) -> Option<Num> {
    if let Some(f) = f_marker(v) {
        return Some(Num::Float(f));
    }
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
        _ => None,
    }
}

fn num_partial_cmp(a: Num, b: Num) -> Option<Ordering> {
    match (a, b) {
        (Num::Int(x), Num::Int(y)) => Some(x.cmp(&y)),
        (Num::Float(x), Num::Float(y)) => x.partial_cmp(&y),
        (Num::Int(x), Num::Float(y)) => (x as f64).partial_cmp(&y),
        (Num::Float(x), Num::Int(y)) => x.partial_cmp(&(y as f64)),
    }
}

fn py_eq(a: &Value, b: &Value) -> bool {
    if f_marker(a).is_some() || f_marker(b).is_some() {
        return match (num_of(a), num_of(b)) {
            (Some(x), Some(y)) => matches!(num_partial_cmp(x, y), Some(Ordering::Equal)),
            _ => false,
        };
    }
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Bool(_), _) | (Value::Number(_), _) | (_, Value::Bool(_)) | (_, Value::Number(_)) => {
            match (num_of(a), num_of(b)) {
                (Some(x), Some(y)) => matches!(num_partial_cmp(x, y), Some(Ordering::Equal)),
                _ => false,
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| py_eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter().all(|(k, v)| match y.get(k) {
                    Some(w) => py_eq(v, w),
                    None => false,
                })
        }
        _ => false,
    }
}

fn py_eq_int(v: &Value, k: i128) -> bool {
    match num_of(v) {
        Some(Num::Int(i)) => i == k,
        Some(Num::Float(f)) => f == k as f64,
        None => false,
    }
}

fn py_truthy(v: &Value) -> bool {
    if let Some(f) = f_marker(v) {
        return f != 0.0;
    }
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|x| x != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
    }
}

// ------------------------------------------------------ str()/repr() kieu ----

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
    if let Some(f) = f_marker(value) {
        return py_float_repr(f);
    }
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => {
            if n.is_f64() {
                n.as_f64().map(py_float_repr).unwrap_or_else(|| "nan".to_string())
            } else if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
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
    if let Some(f) = f_marker(value) {
        return py_float_repr(f);
    }
    match value {
        Value::String(s) => s.clone(),
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        _ => py_repr(value),
    }
}

// ------------------------------------------------------- float()/int() ------

fn parse_py_float(s: &str) -> Option<f64> {
    let t = py_trim(s);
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

fn py_float_value(v: &Value) -> Result<f64, Error> {
    if let Some(f) = f_marker(v) {
        return Ok(f);
    }
    match v {
        Value::Null => Err(err("TypeError")),
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n.as_f64().ok_or_else(|| err("TypeError")),
        Value::String(s) => parse_py_float(s).ok_or_else(|| err("ValueError")),
        Value::Object(_) => Err(err("TypeError")),
        Value::Array(_) => Err(err("TypeError")),
    }
}

fn encode_i128(n: i128) -> Value {
    if n >= i64::MIN as i128 && n <= i64::MAX as i128 {
        Value::from(n as i64)
    } else if n >= 0 && n <= u64::MAX as i128 {
        Value::from(n as u64)
    } else {
        encode_f64(n as f64)
    }
}

#[derive(Debug, Clone, Copy)]
enum PyInt {
    I(i128),
    F(f64),
}

fn int_from_f64(f: f64) -> Result<PyInt, Error> {
    if f.is_nan() {
        return Err(err("ValueError"));
    }
    if f.is_infinite() {
        return Err(err("OverflowError"));
    }
    let t = f.trunc();
    let lim = 170141183460469231731687303715884105728.0_f64;
    if t >= -lim && t < lim {
        Ok(PyInt::I(t as i128))
    } else {
        Ok(PyInt::F(t))
    }
}

fn encode_pyint(p: PyInt) -> Value {
    match p {
        PyInt::I(n) => encode_i128(n),
        PyInt::F(f) => encode_f64(f),
    }
}

fn to_int_value(v: &Value) -> Value {
    if let Value::Bool(b) = v {
        return Value::from(if *b { 1i64 } else { 0i64 });
    }
    if v.is_null() {
        return Value::Null;
    }
    if let Value::String(s) = v {
        if s.is_empty() {
            return Value::Null;
        }
    }
    match py_float_value(v) {
        Ok(f) => match int_from_f64(f) {
            Ok(p) => encode_pyint(p),
            Err(_) => Value::Null,
        },
        Err(_) => Value::Null,
    }
}

fn to_float_value(v: &Value) -> Value {
    if v.is_null() {
        return Value::Null;
    }
    if let Value::String(s) = v {
        if s.is_empty() {
            return Value::Null;
        }
    }
    match py_float_value(v) {
        Ok(f) => encode_f64(f),
        Err(_) => Value::Null,
    }
}

fn fmt_num_str(v: &Value) -> Result<String, Error> {
    let f = match py_float_value(v) {
        Ok(f) => f,
        Err(_) => return Ok(py_str(v)),
    };
    if f.is_nan() {
        return Err(err("ValueError"));
    }
    if f.is_infinite() {
        return Err(err("OverflowError"));
    }
    let r = f.round_ties_even();
    if (f - r).abs() < 1e-6 {
        let s = if r == 0.0 { "0".to_string() } else { format!("{:.0}", r) };
        Ok(s)
    } else {
        let s = format!("{:.2}", f);
        let s = s.trim_end_matches('0').trim_end_matches('.');
        Ok(s.to_string())
    }
}

fn gb_from_bytes(v: &Value) -> Result<Value, Error> {
    let f = match py_float_value(v) {
        Ok(f) => f,
        Err(_) => return Ok(Value::Null),
    };
    let g = f / 1073741824.0;
    if g <= 0.0 {
        return Ok(Value::Null);
    }
    if g >= 1.0 {
        if !g.is_finite() {
            return Err(err("OverflowError"));
        }
        let r = g.round_ties_even();
        let p = int_from_f64(r)?;
        Ok(encode_pyint(p))
    } else {
        Ok(encode_f64(py::round_nd(g, 2)))
    }
}

// ----------------------------------------------------------- dict/list ------

fn py_get(d: &Value, key: &str) -> Result<Value, Error> {
    let m = as_py_dict(d)?;
    Ok(m.get(key).cloned().unwrap_or(Value::Null))
}

fn as_list(v: &Value) -> Vec<Value> {
    if v.is_null() {
        return vec![];
    }
    match v {
        Value::Array(a) => a.clone(),
        _ => vec![v.clone()],
    }
}

fn py_iter(v: &Value) -> Result<Vec<Value>, Error> {
    if f_marker(v).is_some() {
        return Err(err("TypeError"));
    }
    match v {
        Value::Array(a) => Ok(a.clone()),
        Value::String(s) => Ok(s.chars().map(|c| Value::String(c.to_string())).collect()),
        Value::Object(m) => Ok(m.keys().map(|k| Value::String(k.clone())).collect()),
        _ => Err(err("TypeError")),
    }
}

fn py_iter_or_empty(v: &Value) -> Result<Vec<Value>, Error> {
    if !py_truthy(v) {
        return Ok(vec![]);
    }
    py_iter(v)
}

fn py_list_of(v: &Value) -> Result<Vec<Value>, Error> {
    if f_marker(v).is_some() {
        return Err(err("TypeError"));
    }
    match v {
        Value::Array(a) => Ok(a.clone()),
        Value::String(s) => Ok(s.chars().map(|c| Value::String(c.to_string())).collect()),
        Value::Object(m) => Ok(m.keys().map(|k| Value::String(k.clone())).collect()),
        _ => Err(err("TypeError")),
    }
}

fn ci_get(d: &Value, names: &[&str]) -> Result<Value, Error> {
    if !is_py_dict(d) {
        return Ok(Value::Null);
    }
    let m = as_py_dict(d)?;
    for n in names {
        if let Some(v) = m.get(*n) {
            return Ok(v.clone());
        }
    }
    let mut low = Map::new();
    for (k, v) in m.iter() {
        low.insert(k.to_lowercase(), v.clone());
    }
    for n in names {
        if let Some(v) = low.get(&n.to_lowercase()) {
            return Ok(v.clone());
        }
    }
    Ok(Value::Null)
}

fn first_dict(v: &Value) -> Option<Value> {
    for x in as_list(v) {
        if is_py_dict(&x) {
            return Some(x);
        }
    }
    None
}

// ---------------------------------------------------------- text helpers -----

fn collapse_ws(s: &str) -> String {
    let mut out = String::new();
    let mut in_ws = false;
    for c in s.chars() {
        if py_isspace(c) {
            if !in_ws {
                out.push(' ');
                in_ws = true;
            }
        } else {
            out.push(c);
            in_ws = false;
        }
    }
    out
}

fn clean_text_str(s: &str) -> Option<String> {
    let s = s.replace('\u{a0}', " ");
    let t = collapse_ws(&s);
    let t = py_trim(&t);
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

fn clean_text(v: &Value) -> Option<String> {
    if v.is_null() {
        return None;
    }
    let raw = py_str(v);
    clean_text_str(&raw)
}

fn clean_text_value(v: &Value) -> Value {
    match clean_text(v) {
        Some(s) => Value::String(s),
        None => Value::Null,
    }
}

fn clean_cpu_name(v: &Value) -> Option<String> {
    if v.is_null() {
        return None;
    }
    let raw = py_str(v).replace('\u{a0}', " ");
    let s0 = collapse_ws(&raw);
    let s0 = py_trim(&s0).to_string();
    let low = s0.to_lowercase();
    let mut s: String;
    if low.starts_with("amd ") {
        s = s0.chars().skip(4).collect::<String>();
        s = py_trim(&s).to_string();
    } else if low.starts_with("intel(r) ") {
        s = s0.chars().skip(9).collect::<String>();
        s = py_trim(&s).to_string();
    } else if low.starts_with("intel ") {
        s = s0.chars().skip(6).collect::<String>();
        s = py_trim(&s).to_string();
    } else {
        s = s0;
    }
    s = s.replace("(TM)", "").replace("(tm)", "").replace("(R)", "").replace("(r)", "");
    s = strip_cpu_suffix(&s);
    let s = collapse_ws(&s);
    let s = py_trim(&s);
    if s.is_empty() {
        None
    } else {
        Some(s.to_string())
    }
}

fn strip_cpu_suffix(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let n = chars.len();
    let lit: Vec<char> = "-Core Processor".chars().collect();
    for i in 0..n {
        let mut j = i;
        while j < n && py_isspace(chars[j]) {
            j += 1;
        }
        if j == i {
            continue;
        }
        let d0 = j;
        while j < n && chars[j].is_ascii_digit() {
            j += 1;
        }
        if j == d0 {
            continue;
        }
        if j + lit.len() > n {
            continue;
        }
        let mut ok = true;
        for (k, c) in lit.iter().enumerate() {
            if !chars[j + k].eq_ignore_ascii_case(c) {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        j += lit.len();
        while j < n && py_isspace(chars[j]) {
            j += 1;
        }
        if j == n {
            return chars[..i].iter().collect();
        }
    }
    s.to_string()
}

// --------------------------------------------------------------- regex ------

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_boundary(chars: &[char], pos: usize) -> bool {
    let left = pos > 0 && word_char(chars[pos - 1]);
    let right = pos < chars.len() && word_char(chars[pos]);
    left != right
}

fn model_tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            cur.push(c);
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn search_gddr(s: &str) -> Option<(usize, usize)> {
    let chars: Vec<char> = s.chars().collect();
    let n = chars.len();
    let pat: Vec<char> = "GDDR".chars().collect();
    for i in 0..n {
        if !is_boundary(&chars, i) {
            continue;
        }
        if i + 4 > n {
            continue;
        }
        let mut ok = true;
        for (k, c) in pat.iter().enumerate() {
            if !chars[i + k].eq_ignore_ascii_case(c) {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        let mut j = i + 4;
        let d0 = j;
        while j < n && chars[j].is_ascii_digit() {
            j += 1;
        }
        if j == d0 {
            continue;
        }
        while j < n && chars[j].is_ascii_alphabetic() {
            j += 1;
        }
        if is_boundary(&chars, j) {
            return Some((i, j));
        }
    }
    None
}

fn gddr_search_str(s: &str) -> Option<String> {
    let chars: Vec<char> = s.chars().collect();
    search_gddr(s).map(|(a, b)| chars[a..b].iter().collect())
}

fn gddr_fullmatch_str(s: &str) -> Option<String> {
    let chars: Vec<char> = s.chars().collect();
    match search_gddr(s) {
        Some((a, b)) if a == 0 && b == chars.len() => Some(chars[a..b].iter().collect()),
        _ => None,
    }
}

fn vram_seg_match(seg: &str) -> bool {
    let chars: Vec<char> = seg.chars().collect();
    let n = chars.len();
    let mut i = 0usize;
    while i < n && py_isspace(chars[i]) {
        i += 1;
    }
    let d0 = i;
    while i < n && chars[i].is_ascii_digit() {
        i += 1;
    }
    if i == d0 {
        return false;
    }
    if i < n && chars[i] == '.' {
        i += 1;
        let d1 = i;
        while i < n && chars[i].is_ascii_digit() {
            i += 1;
        }
        if i == d1 {
            return false;
        }
    }
    while i < n && py_isspace(chars[i]) {
        i += 1;
    }
    if i + 2 > n {
        return false;
    }
    if !chars[i].eq_ignore_ascii_case(&'G') || !chars[i + 1].eq_ignore_ascii_case(&'B') {
        return false;
    }
    i += 2;
    let ws_start = i;
    let mut j = i;
    while j < n && py_isspace(chars[j]) {
        j += 1;
    }
    if j == n {
        return true;
    }
    if j == ws_start {
        return false;
    }
    if j + 4 > n {
        return false;
    }
    let pat: Vec<char> = "GDDR".chars().collect();
    for (k, c) in pat.iter().enumerate() {
        if !chars[j + k].eq_ignore_ascii_case(c) {
            return false;
        }
    }
    let mut k = j + 4;
    let dd = k;
    while k < n && chars[k].is_ascii_digit() {
        k += 1;
    }
    if k == dd {
        return false;
    }
    while k < n && chars[k].is_ascii_alphabetic() {
        k += 1;
    }
    while k < n && py_isspace(chars[k]) {
        k += 1;
    }
    k == n
}

/// Tim _GPU_MODEL_RE.search; tra (brand, num, suffix).
fn search_gpu_model(s: &str) -> Option<(String, String, Option<String>)> {
    let chars: Vec<char> = s.chars().collect();
    let n = chars.len();
    let brands = ["RTX", "GTX", "RX", "ARC"];
    for i in 0..n {
        if !is_boundary(&chars, i) {
            continue;
        }
        for brand in brands.iter() {
            let bchars: Vec<char> = brand.chars().collect();
            if i + bchars.len() > n {
                continue;
            }
            let mut ok = true;
            for (k, c) in bchars.iter().enumerate() {
                if !chars[i + k].eq_ignore_ascii_case(c) {
                    ok = false;
                    break;
                }
            }
            if !ok {
                continue;
            }
            let mut j = i + bchars.len();
            while j < n && py_isspace(chars[j]) {
                j += 1;
            }
            let d0 = j;
            while j < n && chars[j].is_ascii_digit() {
                j += 1;
            }
            let run = j - d0;
            if run < 3 {
                continue;
            }
            let maxd = run.min(4);
            let suffixes = ["Ti", "SUPER", "XT", "XTX"];
            for len in (3..=maxd).rev() {
                let digits_end = d0 + len;
                let num: String = chars[d0..digits_end].iter().collect();
                let mut ws_end = digits_end;
                while ws_end < n && py_isspace(chars[ws_end]) {
                    ws_end += 1;
                }
                let mut found: Option<(Option<String>, usize)> = None;
                for suf in suffixes.iter() {
                    let schars: Vec<char> = suf.chars().collect();
                    if ws_end + schars.len() > n {
                        continue;
                    }
                    let mut sok = true;
                    for (k, c) in schars.iter().enumerate() {
                        if !chars[ws_end + k].eq_ignore_ascii_case(c) {
                            sok = false;
                            break;
                        }
                    }
                    if !sok {
                        continue;
                    }
                    let end = ws_end + schars.len();
                    if is_boundary(&chars, end) {
                        found = Some((Some(chars[ws_end..end].iter().collect()), end));
                        break;
                    }
                }
                if found.is_none() && is_boundary(&chars, digits_end) {
                    found = Some((None, digits_end));
                }
                if let Some((suf, _end)) = found {
                    return Some((brand.to_string(), num, suf));
                }
            }
        }
    }
    None
}

// ------------------------------------------------------------- helpers ------

fn prefer_manual(_key: &Value, manual_value: &Value, detected_value: &Value) -> Result<bool, Error> {
    let man = clean_text(manual_value);
    let det = clean_text(detected_value);
    let det = match det {
        Some(d) => d,
        None => return Ok(man.is_some()),
    };
    let man = match man {
        Some(m) => m,
        None => return Ok(false),
    };
    let ml = man.to_lowercase();
    let tokens = model_tokens(&det);
    let digits: Vec<String> = tokens
        .into_iter()
        .filter(|t| t.chars().any(|c| c.is_numeric()))
        .collect();
    if digits.is_empty() {
        return Ok(true);
    }
    Ok(digits.iter().all(|t| ml.contains(&t.to_lowercase())))
}

fn title_case_hw(text: &Value) -> Value {
    let s = match clean_text(text) {
        Some(s) => s,
        None => return Value::Null,
    };
    let toks = py_split_ws(&s);
    let mut out: Vec<String> = Vec::new();
    for tok in toks {
        if tok.to_uppercase() == "ROG" || tok.chars().any(|c| c.is_numeric()) {
            out.push(tok);
        } else {
            let mut cs = tok.chars();
            if let Some(first) = cs.next() {
                let mut t = first.to_uppercase().to_string();
                t.push_str(&cs.as_str().to_lowercase());
                out.push(t);
            }
        }
    }
    Value::String(out.join(" "))
}

fn cpu_display_name(raw: &Value) -> Value {
    let clean = match clean_cpu_name(raw) {
        Some(c) => c,
        None => return Value::Null,
    };
    if clean.starts_with("AMD ") || clean.starts_with("Intel ") {
        return Value::String(clean);
    }
    let raw_l = if py_truthy(raw) { py_str(raw).to_lowercase() } else { String::new() };
    let low = clean.to_lowercase();
    let amd = raw_l.starts_with("amd")
        || low.starts_with("ryzen")
        || low.starts_with("athlon")
        || low.starts_with("epyc")
        || low.starts_with("threadripper");
    if amd {
        return Value::String(format!("AMD {}", clean));
    }
    let intel = raw_l.starts_with("intel")
        || low.starts_with("core")
        || low.starts_with("xeon")
        || low.starts_with("pentium")
        || low.starts_with("celeron")
        || low.starts_with("ultra");
    if intel {
        return Value::String(format!("Intel {}", clean));
    }
    Value::String(clean)
}

fn cpu_detail(cpu: &Value) -> Result<Value, Error> {
    let cores = py_get(cpu, "cores")?;
    let threads = py_get(cpu, "threads")?;
    if !cores.is_null() && !threads.is_null() {
        Ok(Value::String(format!("{}C / {}T", py_str(&cores), py_str(&threads))))
    } else if !cores.is_null() {
        Ok(Value::String(format!("{}C", py_str(&cores))))
    } else if !threads.is_null() {
        Ok(Value::String(format!("{}T", py_str(&threads))))
    } else {
        Ok(Value::Null)
    }
}

fn detail_segments(detail: &Value) -> Vec<String> {
    if !py_truthy(detail) {
        return vec![];
    }
    let s = py_str(detail);
    s.split('|')
        .map(|seg| py_trim(seg).to_string())
        .filter(|seg| !seg.is_empty())
        .collect()
}

fn gpu_detail(manual_detail: &Value, vram_gb: &Value) -> Result<Value, Error> {
    if vram_gb.is_null() {
        return Ok(if manual_detail.is_null() { Value::String(String::new()) } else { manual_detail.clone() });
    }
    let gb = fmt_num_str(vram_gb)?;
    let gb_str = format!("{} GB", gb);
    let mut gddr: Option<String> = None;
    let mut extras: Vec<String> = Vec::new();
    for seg in detail_segments(manual_detail) {
        if vram_seg_match(&seg) {
            if let Some(g) = gddr_search_str(&seg) {
                if gddr.is_none() {
                    gddr = Some(g);
                }
            }
            continue;
        }
        if let Some(g) = gddr_fullmatch_str(&seg) {
            if gddr.is_none() {
                gddr = Some(g);
            }
            continue;
        }
        extras.push(seg);
    }
    let base = match gddr {
        Some(g) => format!("{} {}", gb_str, g),
        None => gb_str,
    };
    let mut parts = vec![base];
    parts.extend(extras);
    Ok(Value::String(parts.join("  |  ")))
}

fn py_add(a: &Value, b: &Value) -> Result<Value, Error> {
    let x = num_of(a).ok_or_else(|| err("TypeError"))?;
    let y = num_of(b).ok_or_else(|| err("TypeError"))?;
    match (x, y) {
        (Num::Int(i), Num::Int(j)) => Ok(encode_i128(i + j)),
        _ => {
            let fx = match x {
                Num::Int(i) => i as f64,
                Num::Float(f) => f,
            };
            let fy = match y {
                Num::Int(i) => i as f64,
                Num::Float(f) => f,
            };
            Ok(encode_f64(fx + fy))
        }
    }
}

fn py_hashable(v: &Value) -> bool {
    if f_marker(v).is_some() {
        return true;
    }
    !matches!(v, Value::Array(_) | Value::Object(_)) || b_marker(v).is_some()
}

fn set_len(vals: &[Value]) -> Result<usize, Error> {
    let mut uniq: Vec<Value> = Vec::new();
    for v in vals {
        if !py_hashable(v) {
            return Err(err("TypeError"));
        }
        let mut found = false;
        for u in uniq.iter() {
            if py_eq(u, v) {
                found = true;
                break;
            }
        }
        if !found {
            uniq.push(v.clone());
        }
    }
    Ok(uniq.len())
}

fn memory_value(ram: &Value) -> Result<Value, Error> {
    let modules_raw = py_get(ram, "modules")?;
    let mut modules: Vec<Value> = Vec::new();
    for m in py_iter_or_empty(&modules_raw)? {
        if is_py_dict(&m) {
            modules.push(m);
        }
    }
    let mut total = py_get(ram, "total_gb")?;
    if total.is_null() {
        let mut gbs: Vec<Value> = Vec::new();
        for m in &modules {
            let gb = py_get(m, "gb")?;
            if !gb.is_null() {
                gbs.push(gb);
            }
        }
        if !gbs.is_empty() {
            let mut sum = Value::from(0i64);
            for g in &gbs {
                sum = py_add(&sum, g)?;
            }
            total = sum;
        }
    }
    if total.is_null() && modules.is_empty() {
        return Ok(Value::Null);
    }
    let mut maker: Option<String> = None;
    for m in &modules {
        let mv = py_get(m, "maker")?;
        if py_truthy(&mv) {
            maker = clean_text(&mv);
            break;
        }
    }
    let mut parts: Vec<String> = Vec::new();
    if let Some(m) = maker {
        if !m.is_empty() {
            parts.push(m);
        }
    }
    if !total.is_null() {
        parts.push(format!("{} GB", fmt_num_str(&total)?));
    }
    if modules.len() >= 2 {
        let mut gbs: Vec<Value> = Vec::new();
        for m in &modules {
            gbs.push(py_get(m, "gb")?);
        }
        if gbs.iter().all(|g| !g.is_null()) {
            let n = set_len(&gbs)?;
            if n == 1 {
                parts.push(format!("({} x {} GB)", modules.len(), fmt_num_str(&gbs[0])?));
            } else {
                let mut inner: Vec<String> = Vec::new();
                for g in &gbs {
                    inner.push(format!("{} GB", fmt_num_str(g)?));
                }
                parts.push(format!("({})", inner.join(" + ")));
            }
        } else {
            parts.push(format!("({} thanh)", modules.len()));
        }
    }
    if parts.is_empty() {
        Ok(Value::Null)
    } else {
        Ok(Value::String(parts.join(" ")))
    }
}

fn memory_detail(ram: &Value) -> Result<Value, Error> {
    let typ = clean_text(&py_get(ram, "type")?);
    let speed = py_get(ram, "speed_mts")?;
    let mut spec = String::new();
    if typ.is_some() && !speed.is_null() {
        if let Some(t) = &typ {
            spec = format!("{}-{}", t, fmt_num_str(&speed)?);
        }
    } else if let Some(t) = typ {
        spec = t;
    } else if !speed.is_null() {
        spec = fmt_num_str(&speed)?;
    }
    let mut parts: Vec<String> = Vec::new();
    if !spec.is_empty() {
        parts.push(spec);
    }
    let modules_raw = py_get(ram, "modules")?;
    let mut uniq: Vec<String> = Vec::new();
    for m in py_iter_or_empty(&modules_raw)? {
        if is_py_dict(&m) {
            if let Some(p) = clean_text(&py_get(&m, "part")?) {
                if !uniq.contains(&p) {
                    uniq.push(p);
                }
            }
        }
    }
    if !uniq.is_empty() {
        parts.push(uniq.join(" / "));
    }
    if parts.is_empty() {
        Ok(Value::Null)
    } else {
        Ok(Value::String(parts.join("  |  ")))
    }
}

fn pick_display(displays: &Value) -> Value {
    let arr = match displays {
        Value::Array(a) => a,
        _ => return Value::Null,
    };
    let ds: Vec<&Value> = arr.iter().filter(|d| is_py_dict(d)).collect();
    if ds.is_empty() {
        return Value::Null;
    }
    for d in &ds {
        let primary = py_get(d, "primary").unwrap_or(Value::Null);
        if py_truthy(&primary) {
            return (*d).clone();
        }
    }
    ds[0].clone()
}

fn in_none_or_zero(v: &Value) -> bool {
    v.is_null() || py_eq(v, &Value::from(0i64))
}

fn label_resolution(w: &Value, h: &Value) -> String {
    let pairs: [(i128, i128, &str); 5] = [
        (1920, 1080, "FHD"),
        (2560, 1440, "QHD"),
        (3440, 1440, "UWQHD"),
        (3840, 2160, "4K"),
        (5120, 2160, "5K2K"),
    ];
    for (a, b, label) in pairs {
        if py_eq_int(w, a) && py_eq_int(h, b) {
            return label.to_string();
        }
    }
    format!("{} x {}", py_str(w), py_str(h))
}

fn display_value(d: &Value) -> Result<Value, Error> {
    let mut parts: Vec<String> = Vec::new();
    let inch = py_get(d, "inch")?;
    if !in_none_or_zero(&inch) {
        parts.push(format!("{}\"", fmt_num_str(&inch)?));
    }
    let w = py_get(d, "w")?;
    let h = py_get(d, "h")?;
    if py_truthy(&w) && py_truthy(&h) {
        parts.push(label_resolution(&w, &h));
    }
    let hz = py_get(d, "hz")?;
    if !in_none_or_zero(&hz) {
        parts.push(format!("{} Hz", fmt_num_str(&hz)?));
    }
    if parts.is_empty() {
        Ok(Value::Null)
    } else {
        Ok(Value::String(parts.join(" ")))
    }
}

fn display_detail(d: &Value) -> Result<Value, Error> {
    let name = clean_text(&py_get(d, "name")?);
    let w = py_get(d, "w")?;
    let h = py_get(d, "h")?;
    let both = py_truthy(&w) && py_truthy(&h);
    if let Some(nm) = name {
        if both {
            return Ok(Value::String(format!("{}  |  {} x {}", nm, py_str(&w), py_str(&h))));
        }
        return Ok(Value::String(nm));
    }
    if both {
        return Ok(Value::String(format!("{} x {}", py_str(&w), py_str(&h))));
    }
    Ok(Value::Null)
}

fn extract_gpu_model(name: &Value) -> Value {
    let s = match clean_text(name) {
        Some(s) => s,
        None => return Value::Null,
    };
    if let Some((brand, num, suffix)) = search_gpu_model(&s) {
        let mut model = format!("{} {}", brand.to_uppercase(), num);
        if let Some(suf) = suffix {
            let sl = suf.to_lowercase();
            if sl == "ti" {
                model.push_str(" Ti");
            } else if sl == "super" {
                model.push_str(" Super");
            } else {
                model.push(' ');
                model.push_str(&suf.to_uppercase());
            }
        }
        return Value::String(model);
    }
    let toks = py_split_ws(&s);
    let mut digits: Vec<String> = Vec::new();
    for t in toks {
        if t.chars().any(|c| c.is_numeric()) {
            digits.push(t);
        }
    }
    if let Some(last) = digits.last() {
        Value::String(last.clone())
    } else {
        Value::String(s)
    }
}

// ------------------------------------------------------------ displays ------

fn monitor_records(monitors: &Value, params: &Value) -> Result<Value, Error> {
    let mut order: Vec<String> = Vec::new();
    let mut recs: Vec<(String, Value)> = Vec::new();
    let get_rec = |key: String, inst: Value, order: &mut Vec<String>, recs: &mut Vec<(String, Value)>| -> usize {
        if let Some(pos) = recs.iter().position(|(k, _)| *k == key) {
            return pos;
        }
        let mut m = Map::new();
        m.insert("instance".to_string(), inst);
        m.insert("name".to_string(), Value::Null);
        m.insert("inch".to_string(), Value::Null);
        order.push(key.clone());
        recs.push((key, Value::Object(m)));
        recs.len() - 1
    };
    for m in as_list(monitors) {
        if !is_py_dict(&m) {
            continue;
        }
        let inst = ci_get(&m, &["InstanceName", "instanceName"])?;
        let key = match norm_inst(&inst) {
            Value::String(s) => s,
            _ => String::new(),
        };
        let pos = get_rec(key, inst, &mut order, &mut recs);
        let nm = decode_monitor_name(&ci_get(&m, &["UserFriendlyName", "userFriendlyName"])?)?;
        let nm = match nm {
            Value::String(s) => Some(s),
            _ => None,
        };
        if let Some(ns) = nm {
            if let Value::Object(obj) = &mut recs[pos].1 {
                let cur = obj.get("name").cloned().unwrap_or(Value::Null);
                if !py_truthy(&cur) {
                    obj.insert("name".to_string(), Value::String(ns));
                }
            }
        }
    }
    for p in as_list(params) {
        if !is_py_dict(&p) {
            continue;
        }
        let inst = ci_get(&p, &["InstanceName", "instanceName"])?;
        let h = to_float_value(&ci_get(&p, &["MaxHorizontalImageSize", "maxHorizontalImageSize"])?);
        let v = to_float_value(&ci_get(&p, &["MaxVerticalImageSize", "maxVerticalImageSize"])?);
        if !py_truthy(&h) || !py_truthy(&v) {
            continue;
        }
        let hf = match num_of(&h) {
            Some(Num::Float(f)) => f,
            Some(Num::Int(i)) => i as f64,
            None => continue,
        };
        let vf = match num_of(&v) {
            Some(Num::Float(f)) => f,
            Some(Num::Int(i)) => i as f64,
            None => continue,
        };
        if hf <= 0.0 || vf <= 0.0 {
            continue;
        }
        let inch_f = hf.hypot(vf) / 2.54;
        if inch_f.is_nan() {
            return Err(err("ValueError"));
        }
        if inch_f.is_infinite() {
            return Err(err("OverflowError"));
        }
        let inch = inch_f.round_ties_even();
        let inch = if inch >= -lim_i64_f64() && inch < lim_i64_f64() {
            inch as i64
        } else {
            return Err(err("OverflowError"));
        };
        if inch <= 0 {
            continue;
        }
        let key = match norm_inst(&inst) {
            Value::String(s) => s,
            _ => String::new(),
        };
        let pos = get_rec(key, inst, &mut order, &mut recs);
        if let Value::Object(obj) = &mut recs[pos].1 {
            obj.insert("inch".to_string(), Value::from(inch));
        }
    }
    let mut out: Vec<Value> = Vec::new();
    for key in order {
        if let Some(pos) = recs.iter().position(|(k, _)| *k == key) {
            out.push(recs[pos].1.clone());
        }
    }
    Ok(Value::Array(out))
}

fn lim_i64_f64() -> f64 {
    9223372036854775808.0
}

fn norm_inst(v: &Value) -> Value {
    if !py_truthy(v) {
        return Value::String(String::new());
    }
    let mut t = py_trim(&py_str(v)).to_string();
    t = t.trim_matches('"').to_string();
    let mut t = t.to_uppercase();
    if t.starts_with("\\\\?\\") {
        t = t.chars().skip(4).collect();
    }
    if let Some(pos) = t.find("#{") {
        t = t[..pos].to_string();
    }
    t = t.replace('#', "\\");
    t = t.trim_matches('\\').to_string();
    Value::String(t)
}

fn detect_displays(monitors: &Value, params: &Value, raw_display: &Value, fallback_display: &Value) -> Result<Value, Error> {
    let recs = monitor_records(monitors, params)?;
    let recs_arr: Vec<Value> = match &recs {
        Value::Array(a) => a.clone(),
        _ => vec![],
    };
    let mut displays: Vec<Value> = Vec::new();
    if py_truthy(raw_display) {
        for d in py_iter(raw_display)? {
            if !is_py_dict(&d) {
                return Err(err("AttributeError"));
            }
            let mut inch = Value::Null;
            let dev = norm_inst(&py_get(&d, "device_path")?);
            if let Value::String(dev_s) = &dev {
                if !dev_s.is_empty() {
                    for rec in &recs_arr {
                        let inst = norm_inst(&py_get(rec, "instance")?);
                        if let Value::String(inst_s) = &inst {
                            if !inst_s.is_empty()
                                && (inst_s == dev_s || dev_s.contains(inst_s.as_str()) || inst_s.contains(dev_s.as_str()))
                            {
                                inch = py_get(rec, "inch")?;
                                break;
                            }
                        }
                    }
                }
            }
            let mut m = Map::new();
            m.insert("name".to_string(), py_get(&d, "name")?);
            m.insert("w".to_string(), py_get(&d, "w")?);
            m.insert("h".to_string(), py_get(&d, "h")?);
            m.insert("hz".to_string(), py_get(&d, "hz")?);
            m.insert("inch".to_string(), inch);
            let primary = py_get(&d, "primary")?;
            m.insert("primary".to_string(), Value::Bool(py_truthy(&primary)));
            displays.push(Value::Object(m));
        }
    }
    if displays.is_empty() {
        return Ok(fallback_display.clone());
    }
    Ok(Value::Array(displays))
}

// ----------------------------------------------------------- monitor/gpu ----

fn decode_monitor_name(v: &Value) -> Result<Value, Error> {
    if v.is_null() {
        return Ok(Value::Null);
    }
    if let Value::String(s) = v {
        let t = s.replace('\0', "");
        return Ok(match clean_text_str(&t) {
            Some(x) => Value::String(x),
            None => Value::Null,
        });
    }
    if let Some(f) = f_marker(v) {
        let p = int_from_f64(f)?;
        return Ok(single_char_value(p));
    }
    match v {
        Value::Bool(b) => {
            let p = PyInt::I(if *b { 1 } else { 0 });
            Ok(single_char_value(p))
        }
        Value::Number(n) => {
            if n.is_f64() {
                let f = n.as_f64().ok_or_else(|| err("ValueError"))?;
                let p = int_from_f64(f)?;
                Ok(single_char_value(p))
            } else if let Some(i) = n.as_i64() {
                Ok(single_char_value(PyInt::I(i as i128)))
            } else if let Some(u) = n.as_u64() {
                Ok(single_char_value(PyInt::I(u as i128)))
            } else {
                Ok(Value::Null)
            }
        }
        Value::Array(a) => {
            let mut chars: Vec<char> = Vec::new();
            for x in a {
                let nv = to_int_value(x);
                if nv.is_null() {
                    continue;
                }
                let iv = match num_of(&nv) {
                    Some(Num::Int(i)) => i,
                    Some(Num::Float(f)) => {
                        if f == 0.0 {
                            0
                        } else if f >= 0.0 && f <= 1114111.0 {
                            f as i128
                        } else if f < 0.0 {
                            -1
                        } else {
                            1114112
                        }
                    }
                    None => continue,
                };
                if iv == 0 {
                    break;
                }
                if iv >= 0 && iv <= 0x10FFFF {
                    if let Some(c) = char::from_u32(iv as u32) {
                        chars.push(c);
                    }
                }
            }
            let s: String = chars.into_iter().collect();
            Ok(match clean_text_str(&s) {
                Some(x) => Value::String(x),
                None => Value::Null,
            })
        }
        Value::Object(_) => Ok(Value::Null),
        Value::String(_) => Ok(Value::Null),
        Value::Null => Ok(Value::Null),
    }
}

fn single_char_value(p: PyInt) -> Value {
    let iv = match p {
        PyInt::I(n) => n,
        PyInt::F(f) => {
            if f == 0.0 {
                0
            } else if f < 0.0 {
                -1
            } else {
                1114112
            }
        }
    };
    if iv == 0 {
        return Value::Null;
    }
    if iv >= 0 && iv <= 0x10FFFF {
        if let Some(c) = char::from_u32(iv as u32) {
            let s: String = c.to_string();
            return match clean_text_str(&s) {
                Some(x) => Value::String(x),
                None => Value::Null,
            };
        }
    }
    Value::Null
}

// -------------------------------------------------------- select_gpu --------

fn select_gpu(data: &Value, registry_gpus: &Value) -> Result<Value, Error> {
    let mut gpu_name = Value::Null;
    let mut gpu_vram = Value::Null;
    let mut wmi_list: Vec<Value> = Vec::new();
    let gpu_raw = if is_py_dict(data) {
        ci_get(data, &["gpu", "GPU"])?
    } else {
        Value::Null
    };
    for g in as_list(&gpu_raw) {
        if !is_py_dict(&g) {
            continue;
        }
        let name = match clean_text(&ci_get(&g, &["Name", "name"])?) {
            Some(n) => n,
            None => continue,
        };
        if name.to_lowercase().contains("microsoft basic") {
            continue;
        }
        let bytes = to_int_value(&ci_get(&g, &["AdapterRAM", "adapterRAM"])?);
        let mut m = Map::new();
        m.insert("name".to_string(), Value::String(name));
        m.insert("bytes".to_string(), bytes);
        wmi_list.push(Value::Object(m));
    }
    let reg_list = registry_gpus;
    let mut reg_with: Vec<Value> = Vec::new();
    for x in py_iter(reg_list)? {
        let b = py_get(&x, "bytes")?;
        if py_truthy(&b) {
            reg_with.push(x);
        }
    }
    let mut best: Option<Value> = None;
    if !reg_with.is_empty() {
        let mut best_v = reg_with[0].clone();
        let mut best_k = num_of(&py_get(&reg_with[0], "bytes")?).ok_or_else(|| err("TypeError"))?;
        for x in reg_with.iter().skip(1) {
            let k = num_of(&py_get(x, "bytes")?).ok_or_else(|| err("TypeError"))?;
            if matches!(num_partial_cmp(k, best_k), Some(Ordering::Greater)) {
                best_v = x.clone();
                best_k = k;
            }
        }
        best = Some(best_v);
    } else if !wmi_list.is_empty() {
        let key_of = |x: &Value| -> Result<Num, Error> {
            let b = py_get(x, "bytes")?;
            if py_truthy(&b) {
                num_of(&b).ok_or_else(|| err("TypeError"))
            } else {
                Ok(Num::Int(0))
            }
        };
        let mut best_v = wmi_list[0].clone();
        let mut best_k = key_of(&wmi_list[0])?;
        for x in wmi_list.iter().skip(1) {
            let k = key_of(x)?;
            if matches!(num_partial_cmp(k, best_k), Some(Ordering::Greater)) {
                best_v = x.clone();
                best_k = k;
            }
        }
        best = Some(best_v);
    } else if py_truthy(reg_list) {
        let vals = py_iter(reg_list)?;
        if let Some(first) = vals.first() {
            best = Some(first.clone());
        }
    }
    let best = match best {
        Some(b) if py_truthy(&b) => b,
        _ => {
            let mut m = Map::new();
            m.insert("name".to_string(), gpu_name);
            m.insert("vram_gb".to_string(), gpu_vram);
            return Ok(Value::Object(m));
        }
    };
    let name_v = py_get(&best, "name")?;
    gpu_name = clean_text_value(&name_v);
    let bytes_v = py_get(&best, "bytes")?;
    if py_truthy(&bytes_v) {
        gpu_vram = gb_from_bytes(&bytes_v)?;
    }
    let mut m = Map::new();
    m.insert("name".to_string(), gpu_name);
    m.insert("vram_gb".to_string(), gpu_vram);
    Ok(Value::Object(m))
}

// ------------------------------------------------------------- blank --------

fn blank_with_ts(ts: Value) -> Value {
    let mut cpu = Map::new();
    cpu.insert("name".to_string(), Value::Null);
    cpu.insert("cores".to_string(), Value::Null);
    cpu.insert("threads".to_string(), Value::Null);
    let mut board = Map::new();
    board.insert("maker".to_string(), Value::Null);
    board.insert("product".to_string(), Value::Null);
    let mut ram = Map::new();
    ram.insert("total_gb".to_string(), Value::Null);
    ram.insert("speed_mts".to_string(), Value::Null);
    ram.insert("type".to_string(), Value::Null);
    ram.insert("modules".to_string(), Value::Array(Vec::new()));
    let mut gpu = Map::new();
    gpu.insert("name".to_string(), Value::Null);
    gpu.insert("vram_gb".to_string(), Value::Null);
    let mut out = Map::new();
    out.insert("cpu".to_string(), Value::Object(cpu));
    out.insert("board".to_string(), Value::Object(board));
    out.insert("ram".to_string(), Value::Object(ram));
    out.insert("gpu".to_string(), Value::Object(gpu));
    out.insert("displays".to_string(), Value::Array(Vec::new()));
    out.insert("ts".to_string(), ts);
    Value::Object(out)
}

fn ts_from_now(now: &Value) -> Result<Value, Error> {
    let f = py_float_value(now)?;
    Ok(encode_pyint(int_from_f64(f)?))
}

fn ts_from_f64(now: f64) -> Result<Value, Error> {
    Ok(encode_pyint(int_from_f64(now)?))
}

/// parse_cim.py: nhan dict/str/bytes marker, bat moi loi -> blank(ts=now).
fn parse_cim_with_ts(data: &Value, ts: &Value) -> Value {
    let converted: Result<Value, Error> = if let Some(hex) = b_marker(data) {
        match hex_decode(hex) {
            Some(bytes) => {
                let text = String::from_utf8_lossy(&bytes);
                let t = text.trim_start_matches('\u{feff}');
                parse_py_json(t).map_err(|_| err("ValueError"))
            }
            None => Err(err("ValueError")),
        }
    } else if let Value::String(s) = data {
        let t = s.trim_start_matches('\u{feff}');
        parse_py_json(t).map_err(|_| err("ValueError"))
    } else {
        Ok(data.clone())
    };
    match converted {
        Ok(v) => match parse_cim_inner(&v, ts) {
            Ok(out) => out,
            Err(_) => blank_with_ts(ts.clone()),
        },
        Err(_) => blank_with_ts(ts.clone()),
    }
}

pub fn parse_cim(data: &Value, now: f64) -> Value {
    let ts = ts_from_f64(now).unwrap_or(Value::Null);
    parse_cim_with_ts(data, &ts)
}

// --------------------------------------------------------- _parse_cim -------

fn set_obj(obj: &mut Value, key: &str, val: Value) {
    if let Value::Object(m) = obj {
        m.insert(key.to_string(), val);
    }
}

fn parse_cim_inner(data: &Value, ts_fallback: &Value) -> Result<Value, Error> {
    let mut out = blank_with_ts(ts_fallback.clone());
    if !is_py_dict(data) {
        return Ok(out);
    }
    let ts_v = to_int_value(&ci_get(data, &["ts", "TS"])?);
    if py_truthy(&ts_v) {
        set_obj(&mut out, "ts", ts_v);
    } else {
        set_obj(&mut out, "ts", ts_fallback.clone());
    }
    if let Some(cpu) = first_dict(&ci_get(data, &["cpu", "CPU"])?) {
        if py_truthy(&cpu) {
            let name = clean_cpu_name(&ci_get(&cpu, &["Name", "name"])?);
            set_obj(
                &mut out,
                "cpu",
                {
                    let mut m = Map::new();
                    m.insert("name".to_string(), opt_str_value(name));
                    m.insert(
                        "cores".to_string(),
                        to_int_value(&ci_get(&cpu, &["NumberOfCores", "numberOfCores"])?),
                    );
                    m.insert(
                        "threads".to_string(),
                        to_int_value(&ci_get(
                            &cpu,
                            &["NumberOfLogicalProcessors", "numberOfLogicalProcessors"],
                        )?),
                    );
                    Value::Object(m)
                },
            );
        }
    }
    if let Some(board) = first_dict(&ci_get(data, &["board", "Board"])?) {
        if py_truthy(&board) {
            set_obj(
                &mut out,
                "board",
                {
                    let mut m = Map::new();
                    m.insert(
                        "maker".to_string(),
                        clean_text_value(&ci_get(&board, &["Manufacturer", "manufacturer"])?),
                    );
                    m.insert(
                        "product".to_string(),
                        clean_text_value(&ci_get(&board, &["Product", "product"])?),
                    );
                    Value::Object(m)
                },
            );
        }
    }
    let modules_raw = ci_get(data, &["ram", "RAM"])?;
    let mut modules: Vec<Value> = Vec::new();
    let mut total_bytes: Value = Value::from(0i64);
    let mut cfg_speeds: Vec<Value> = Vec::new();
    let mut speeds: Vec<Value> = Vec::new();
    let mut mem_type: Option<&'static str> = None;
    for m in as_list(&modules_raw) {
        if !is_py_dict(&m) {
            continue;
        }
        let maker = clean_text(&ci_get(&m, &["Manufacturer", "manufacturer"])?);
        let part = clean_text(&ci_get(&m, &["PartNumber", "partNumber"])?);
        let cap = to_int_value(&ci_get(&m, &["Capacity", "capacity"])?);
        let mut gb = Value::Null;
        if py_truthy(&cap) && matches!(num_partial_cmp(num_of(&cap).unwrap_or(Num::Int(0)), Num::Int(0)), Some(Ordering::Greater)) {
            total_bytes = py_add(&total_bytes, &cap)?;
            gb = gb_from_bytes(&cap)?;
        }
        if maker.is_some() || part.is_some() || !gb.is_null() {
            let mut mo = Map::new();
            mo.insert("maker".to_string(), opt_str_value(maker));
            mo.insert("part".to_string(), opt_str_value(part));
            mo.insert("gb".to_string(), gb);
            modules.push(Value::Object(mo));
        }
        let sc = to_int_value(&ci_get(&m, &["ConfiguredClockSpeed", "configuredClockSpeed"])?);
        if py_truthy(&sc) && py_gt_zero(&sc) {
            cfg_speeds.push(sc);
        }
        let sp = to_int_value(&ci_get(&m, &["Speed", "speed"])?);
        if py_truthy(&sp) && py_gt_zero(&sp) {
            speeds.push(sp);
        }
        let st = to_int_value(&ci_get(&m, &["SMBIOSMemoryType", "smbiosMemoryType"])?);
        if mem_type.is_none() {
            if let Some(n) = num_of(&st) {
                if let Num::Int(i) = n {
                    mem_type = match i {
                        20 | 21 => Some("DDR2"),
                        24 => Some("DDR3"),
                        26 => Some("DDR4"),
                        34 => Some("DDR5"),
                        _ => None,
                    };
                }
            }
        }
    }
    let mut ram_obj = Map::new();
    let total_gb = if py_gt_zero(&total_bytes) {
        gb_from_bytes(&total_bytes)?
    } else {
        Value::Null
    };
    let speed = if !cfg_speeds.is_empty() {
        Some(max_value(&cfg_speeds)?)
    } else if !speeds.is_empty() {
        Some(max_value(&speeds)?)
    } else {
        None
    };
    ram_obj.insert("total_gb".to_string(), total_gb);
    ram_obj.insert("speed_mts".to_string(), speed.unwrap_or(Value::Null));
    ram_obj.insert(
        "type".to_string(),
        match mem_type {
            Some(t) => Value::String(t.to_string()),
            None => Value::Null,
        },
    );
    ram_obj.insert("modules".to_string(), Value::Array(modules));
    set_obj(&mut out, "ram", Value::Object(ram_obj));

    let gpu_raw = ci_get(data, &["gpu", "GPU"])?;
    let mut gpu_list: Vec<Value> = Vec::new();
    for g in as_list(&gpu_raw) {
        if !is_py_dict(&g) {
            continue;
        }
        let name = match clean_text(&ci_get(&g, &["Name", "name"])?) {
            Some(n) => n,
            None => continue,
        };
        if name.to_lowercase().contains("microsoft basic") {
            continue;
        }
        let ram = to_int_value(&ci_get(&g, &["AdapterRAM", "adapterRAM"])?);
        let mut m = Map::new();
        m.insert("name".to_string(), Value::String(name));
        m.insert("bytes".to_string(), ram);
        gpu_list.push(Value::Object(m));
    }
    if !gpu_list.is_empty() {
        let key_of = |x: &Value| -> Result<Num, Error> {
            let b = py_get(x, "bytes")?;
            if py_truthy(&b) {
                Ok(num_of(&b).ok_or_else(|| err("TypeError"))?)
            } else {
                Ok(Num::Int(0))
            }
        };
        let mut best = gpu_list[0].clone();
        let mut best_k = key_of(&best)?;
        for x in gpu_list.iter().skip(1) {
            let k = key_of(x)?;
            if matches!(num_partial_cmp(k, best_k), Some(Ordering::Greater)) {
                best = x.clone();
                best_k = k;
            }
        }
        let best_name = py_get(&best, "name")?;
        let best_bytes = py_get(&best, "bytes")?;
        let vram = if py_truthy(&best_bytes) {
            gb_from_bytes(&best_bytes)?
        } else {
            Value::Null
        };
        let mut gm = Map::new();
        gm.insert("name".to_string(), best_name);
        gm.insert("vram_gb".to_string(), vram);
        set_obj(&mut out, "gpu", Value::Object(gm));
    }
    Ok(out)
}

fn opt_str_value(s: Option<String>) -> Value {
    match s {
        Some(x) => Value::String(x),
        None => Value::Null,
    }
}

fn py_gt_zero(v: &Value) -> bool {
    match num_of(v) {
        Some(n) => matches!(num_partial_cmp(n, Num::Int(0)), Some(Ordering::Greater)),
        None => false,
    }
}

fn max_value(vals: &[Value]) -> Result<Value, Error> {
    let mut best = vals[0].clone();
    let mut best_k = num_of(&best).ok_or_else(|| err("TypeError"))?;
    for v in vals.iter().skip(1) {
        let k = num_of(v).ok_or_else(|| err("TypeError"))?;
        if matches!(num_partial_cmp(k, best_k), Some(Ordering::Greater)) {
            best = v.clone();
            best_k = k;
        }
    }
    Ok(best)
}

// -------------------------------------------------------- Python JSON -------

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if b.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(b.len() / 2);
    let mut i = 0;
    while i < b.len() {
        let hi = (b[i] as char).to_digit(16)?;
        let lo = (b[i + 1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
        i += 2;
    }
    Some(out)
}

struct PyJson<'a> {
    s: &'a str,
    b: &'a [u8],
    pos: usize,
}

impl<'a> PyJson<'a> {
    fn new(s: &'a str) -> Self {
        PyJson { s, b: s.as_bytes(), pos: 0 }
    }
    fn skip_ws(&mut self) {
        while self.pos < self.b.len() && matches!(self.b[self.pos], b' ' | b'\t' | b'\n' | b'\r') {
            self.pos += 1;
        }
    }
    fn parse_value(&mut self) -> Result<Value, ()> {
        self.skip_ws();
        if self.pos >= self.b.len() {
            return Err(());
        }
        let c = self.b[self.pos];
        match c {
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b'"' => self.parse_string().map(Value::String),
            b't' => {
                if self.s[self.pos..].starts_with("true") {
                    self.pos += 4;
                    Ok(Value::Bool(true))
                } else {
                    Err(())
                }
            }
            b'f' => {
                if self.s[self.pos..].starts_with("false") {
                    self.pos += 5;
                    Ok(Value::Bool(false))
                } else {
                    Err(())
                }
            }
            b'n' => {
                if self.s[self.pos..].starts_with("null") {
                    self.pos += 4;
                    Ok(Value::Null)
                } else {
                    Err(())
                }
            }
            b'N' => {
                if self.s[self.pos..].starts_with("NaN") {
                    self.pos += 3;
                    Ok(float_marker("nan"))
                } else {
                    Err(())
                }
            }
            b'I' => {
                if self.s[self.pos..].starts_with("Infinity") {
                    self.pos += 8;
                    Ok(float_marker("inf"))
                } else {
                    Err(())
                }
            }
            b'-' => {
                if self.s[self.pos..].starts_with("-Infinity") {
                    self.pos += 9;
                    Ok(float_marker("-inf"))
                } else {
                    self.parse_number()
                }
            }
            b'0'..=b'9' => self.parse_number(),
            _ => Err(()),
        }
    }
    fn parse_string(&mut self) -> Result<String, ()> {
        let start = self.pos;
        if self.b.get(start) != Some(&b'"') {
            return Err(());
        }
        let mut i = start + 1;
        while i < self.b.len() {
            match self.b[i] {
                b'\\' => i += 2,
                b'"' => {
                    let end = i + 1;
                    let raw = &self.s[start..end];
                    let out: String = serde_json::from_str(raw).map_err(|_| ())?;
                    self.pos = end;
                    return Ok(out);
                }
                c if c < 0x20 => return Err(()),
                _ => i += 1,
            }
        }
        Err(())
    }
    fn parse_number(&mut self) -> Result<Value, ()> {
        let start = self.pos;
        let mut i = start;
        if i < self.b.len() && self.b[i] == b'-' {
            i += 1;
        }
        if i >= self.b.len() {
            return Err(());
        }
        if self.b[i] == b'0' {
            i += 1;
        } else if self.b[i].is_ascii_digit() {
            while i < self.b.len() && self.b[i].is_ascii_digit() {
                i += 1;
            }
        } else {
            return Err(());
        }
        let mut is_float = false;
        if i < self.b.len() && self.b[i] == b'.' {
            is_float = true;
            i += 1;
            let d0 = i;
            while i < self.b.len() && self.b[i].is_ascii_digit() {
                i += 1;
            }
            if i == d0 {
                return Err(());
            }
        }
        if i < self.b.len() && (self.b[i] == b'e' || self.b[i] == b'E') {
            is_float = true;
            i += 1;
            if i < self.b.len() && (self.b[i] == b'+' || self.b[i] == b'-') {
                i += 1;
            }
            let d0 = i;
            while i < self.b.len() && self.b[i].is_ascii_digit() {
                i += 1;
            }
            if i == d0 {
                return Err(());
            }
        }
        let text = &self.s[start..i];
        self.pos = i;
        if is_float {
            let f: f64 = text.parse().map_err(|_| ())?;
            if f.is_nan() {
                return Ok(float_marker("nan"));
            }
            if f == f64::INFINITY {
                return Ok(float_marker("inf"));
            }
            if f == f64::NEG_INFINITY {
                return Ok(float_marker("-inf"));
            }
            if f == 0.0 && f.is_sign_negative() {
                return Ok(float_marker("-0.0"));
            }
            return Ok(Value::Number(Number::from_f64(f).ok_or(())?));
        }
        if let Ok(v) = text.parse::<i64>() {
            return Ok(Value::from(v));
        }
        if let Ok(v) = text.parse::<u64>() {
            return Ok(Value::from(v));
        }
        let f: f64 = text.parse().map_err(|_| ())?;
        if f == f64::INFINITY {
            return Ok(float_marker("inf"));
        }
        if f == f64::NEG_INFINITY {
            return Ok(float_marker("-inf"));
        }
        if f == 0.0 && f.is_sign_negative() {
            return Ok(float_marker("-0.0"));
        }
        Ok(Value::Number(Number::from_f64(f).ok_or(())?))
    }
    fn parse_array(&mut self) -> Result<Value, ()> {
        self.pos += 1;
        let mut out = Vec::new();
        self.skip_ws();
        if self.pos < self.b.len() && self.b[self.pos] == b']' {
            self.pos += 1;
            return Ok(Value::Array(out));
        }
        loop {
            let v = self.parse_value()?;
            out.push(v);
            self.skip_ws();
            if self.pos >= self.b.len() {
                return Err(());
            }
            match self.b[self.pos] {
                b',' => {
                    self.pos += 1;
                }
                b']' => {
                    self.pos += 1;
                    return Ok(Value::Array(out));
                }
                _ => return Err(()),
            }
        }
    }
    fn parse_object(&mut self) -> Result<Value, ()> {
        self.pos += 1;
        let mut out = Map::new();
        self.skip_ws();
        if self.pos < self.b.len() && self.b[self.pos] == b'}' {
            self.pos += 1;
            return Ok(Value::Object(out));
        }
        loop {
            self.skip_ws();
            let k = self.parse_string()?;
            self.skip_ws();
            if self.pos >= self.b.len() || self.b[self.pos] != b':' {
                return Err(());
            }
            self.pos += 1;
            let v = self.parse_value()?;
            out.insert(k, v);
            self.skip_ws();
            if self.pos >= self.b.len() {
                return Err(());
            }
            match self.b[self.pos] {
                b',' => {
                    self.pos += 1;
                }
                b'}' => {
                    self.pos += 1;
                    return Ok(Value::Object(out));
                }
                _ => return Err(()),
            }
        }
    }
}

fn parse_py_json(text: &str) -> Result<Value, ()> {
    let mut p = PyJson::new(text);
    let v = p.parse_value()?;
    p.skip_ws();
    if p.pos != p.b.len() {
        return Err(());
    }
    Ok(v)
}

// ------------------------------------------------- Python json.dump ---------

fn dump_string(s: &str, out: &mut String) {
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
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn dump_json(v: &Value, level: usize, out: &mut String) -> Result<(), Error> {
    if let Some(f) = f_marker(v) {
        if f.is_nan() {
            out.push_str("NaN");
        } else if f == f64::INFINITY {
            out.push_str("Infinity");
        } else if f == f64::NEG_INFINITY {
            out.push_str("-Infinity");
        } else {
            out.push_str(&py_float_repr(f));
        }
        return Ok(());
    }
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(n) => {
            if n.is_f64() {
                if let Some(f) = n.as_f64() {
                    out.push_str(&py_float_repr(f));
                } else {
                    out.push_str("null");
                }
            } else if let Some(i) = n.as_i64() {
                out.push_str(&i.to_string());
            } else if let Some(u) = n.as_u64() {
                out.push_str(&u.to_string());
            } else {
                out.push_str("null");
            }
        }
        Value::String(s) => dump_string(s, out),
        Value::Array(a) => {
            if a.is_empty() {
                out.push_str("[]");
                return Ok(());
            }
            out.push_str("[\n");
            for (i, x) in a.iter().enumerate() {
                for _ in 0..(level + 1) {
                    out.push_str("  ");
                }
                dump_json(x, level + 1, out)?;
                if i + 1 < a.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            for _ in 0..level {
                out.push_str("  ");
            }
            out.push(']');
        }
        Value::Object(m) => {
            if b_marker(v).is_some() {
                return Err(err("TypeError"));
            }
            if m.is_empty() {
                out.push_str("{}");
                return Ok(());
            }
            out.push_str("{\n");
            let len = m.len();
            for (i, (k, x)) in m.iter().enumerate() {
                for _ in 0..(level + 1) {
                    out.push_str("  ");
                }
                dump_string(k, out);
                out.push_str(": ");
                dump_json(x, level + 1, out)?;
                if i + 1 < len {
                    out.push(',');
                }
                out.push('\n');
            }
            for _ in 0..level {
                out.push_str("  ");
            }
            out.push('}');
        }
    }
    Ok(())
}

// ------------------------------------------------------------ cache ---------

fn project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn resolve_rel(rel: &str) -> PathBuf {
    project_root().join(rel)
}

fn cache_load_impl(rel: &str) -> Value {
    let real = resolve_rel(rel);
    let text = match fs::read_to_string(&real) {
        Ok(t) => t,
        Err(_) => return Value::Null,
    };
    let data = match parse_py_json(&text) {
        Ok(v) => v,
        Err(_) => return Value::Null,
    };
    if !is_py_dict(&data) {
        return Value::Null;
    }
    if let Value::Object(m) = &data {
        let keys = ["cpu", "board", "ram", "gpu", "displays", "ts"];
        if !keys.iter().any(|k| m.contains_key(*k)) {
            return Value::Null;
        }
    }
    data
}

pub fn cache_load(path: &str) -> Value {
    cache_load_impl(path)
}

fn cache_save_impl(rel: &str, info: &Value) -> Value {
    let real = resolve_rel(rel);
    let tmp = PathBuf::from(format!("{}.tmp", real.to_string_lossy()));
    let mut ok = false;
    if is_py_dict(info) && !rel.is_empty() {
        let mut text = String::new();
        if dump_json(info, 0, &mut text).is_ok() {
            if fs::write(&tmp, text.as_bytes()).is_ok() {
                if fs::rename(&tmp, &real).is_ok() {
                    ok = true;
                } else {
                    let _ = fs::remove_file(&tmp);
                }
            } else {
                let _ = fs::remove_file(&tmp);
            }
        } else {
            let _ = fs::remove_file(&tmp);
        }
    }
    let text = match fs::read_to_string(&real) {
        Ok(t) => Value::String(t),
        Err(_) => Value::Null,
    };
    Value::Array(vec![Value::Bool(ok), text])
}

pub fn cache_save(path: &str, info: &Value) -> Value {
    cache_save_impl(path, info)
}

// ----------------------------------------------------------- rig_summary ----

fn rig_summary_impl(info: &Value) -> Result<Value, Error> {
    if !is_py_dict(info) {
        return Ok(Value::String("không đọc được".to_string()));
    }
    let empty = Value::Object(Map::new());
    let cpu = {
        let v = py_get(info, "cpu")?;
        if is_py_dict(&v) { v } else { empty.clone() }
    };
    let ram = {
        let v = py_get(info, "ram")?;
        if is_py_dict(&v) { v } else { empty.clone() }
    };
    let gpu = {
        let v = py_get(info, "gpu")?;
        if is_py_dict(&v) { v } else { empty.clone() }
    };
    let cpu_name = py_get(&cpu, "name")?;
    let cpu_s = if py_truthy(&cpu_name) { cpu_name } else { Value::String("?".to_string()) };
    let mut ram_parts: Vec<Value> = Vec::new();
    let total = py_get(&ram, "total_gb")?;
    if !total.is_null() {
        ram_parts.push(Value::String(format!("{} GB", fmt_num_str(&total)?)));
    }
    let typ = py_get(&ram, "type")?;
    let speed = py_get(&ram, "speed_mts")?;
    if py_truthy(&typ) && !speed.is_null() {
        ram_parts.push(Value::String(format!("{}-{}", py_str(&typ), fmt_num_str(&speed)?)));
    } else if py_truthy(&typ) {
        ram_parts.push(typ.clone());
    } else if !speed.is_null() {
        ram_parts.push(Value::String(fmt_num_str(&speed)?));
    }
    let ram_s = if ram_parts.is_empty() {
        "?".to_string()
    } else {
        let mut parts: Vec<String> = Vec::new();
        for p in &ram_parts {
            match p {
                Value::String(s) => parts.push(s.clone()),
                _ => return Err(err("TypeError")),
            }
        }
        let j = parts.join(" ");
        if j.is_empty() { "?".to_string() } else { j }
    };
    let gpu_name = py_get(&gpu, "name")?;
    let mut gpu_s = if py_truthy(&gpu_name) { gpu_name } else { Value::String("?".to_string()) };
    let vram = py_get(&gpu, "vram_gb")?;
    if !vram.is_null() {
        if let Value::String(s) = &gpu_s {
            let ns = format!("{} {} GB", s, fmt_num_str(&vram)?);
            gpu_s = Value::String(ns);
        } else {
            return Err(err("TypeError"));
        }
    }
    let displays_raw = py_get(info, "displays")?;
    let displays: Vec<Value> = match &displays_raw {
        Value::Array(a) => a.clone(),
        _ => vec![],
    };
    let mut disp: Option<Value> = None;
    for d in &displays {
        if is_py_dict(d) {
            let primary = py_get(d, "primary")?;
            if py_truthy(&primary) {
                disp = Some(d.clone());
                break;
            }
        }
    }
    if disp.is_none() {
        for d in &displays {
            if is_py_dict(d) {
                disp = Some(d.clone());
                break;
            }
        }
    }
    let disp_s = if let Some(d) = disp {
        if py_truthy(&d) {
            let mut dp: Vec<String> = Vec::new();
            let name = py_get(&d, "name")?;
            if py_truthy(&name) {
                dp.push(py_str(&name));
            }
            let w = py_get(&d, "w")?;
            let h = py_get(&d, "h")?;
            if py_truthy(&w) && py_truthy(&h) {
                dp.push(format!("{} x {}", py_str(&w), py_str(&h)));
            }
            let hz = py_get(&d, "hz")?;
            if py_truthy(&hz) {
                dp.push(format!("{} Hz", fmt_num_str(&hz)?));
            }
            let j = dp.join(" ");
            if j.is_empty() { "?".to_string() } else { j }
        } else {
            "?".to_string()
        }
    } else {
        "?".to_string()
    };
    let out = format!("{} | {} | {} | {}", py_str(&cpu_s), ram_s, py_str(&gpu_s), disp_s);
    Ok(Value::String(out))
}

/// Mot dong tom tat: CPU | RAM | GPU | man chinh.
pub fn rig_summary(info: &Value) -> Value {
    rig_summary_impl(info).unwrap_or(Value::Null)
}

// ------------------------------------------------------------- build_rig ----

fn build_rig_impl(manual_raw: &Value, info_raw: &Value) -> Result<Value, Error> {
    let empty = Value::Object(Map::new());
    let manual = if is_py_dict(manual_raw) { manual_raw } else { &empty };
    let info = if is_py_dict(info_raw) { info_raw } else { &empty };
    let cpu_val = py_get(info, "cpu")?;
    let cpu = if is_py_dict(&cpu_val) { Some(cpu_val) } else { None };
    let board_val = py_get(info, "board")?;
    let board = if is_py_dict(&board_val) { Some(board_val) } else { None };
    let ram_val = py_get(info, "ram")?;
    let ram = if is_py_dict(&ram_val) { Some(ram_val) } else { None };
    let gpu_val = py_get(info, "gpu")?;
    let gpu = if is_py_dict(&gpu_val) { Some(gpu_val) } else { None };
    let disp = pick_display(&py_get(info, "displays")?);
    let items_raw = py_get(manual, "items")?;
    let items = py_iter_or_empty(&items_raw)?;
    let mut gpu_value_final: Option<Value> = None;
    let mut out_items: Vec<Value> = Vec::new();
    let mut fields: Vec<Value> = Vec::new();
    for item in items {
        if !matches!(item, Value::Array(_)) {
            out_items.push(item);
            continue;
        }
        let arr = match &item {
            Value::Array(a) => a.clone(),
            _ => Vec::new(),
        };
        if arr.len() < 2 {
            out_items.push(item);
            continue;
        }
        let key_raw = arr[0].clone();
        let manual_val = arr[1].clone();
        let manual_det = if arr.len() > 2 { arr[2].clone() } else { Value::Null };
        let key = py_str(&key_raw).to_uppercase();
        if !RIG_KEYS.contains(&key.as_str()) {
            out_items.push(item);
            continue;
        }
        let mut val = Value::Null;
        let mut det = Value::Null;
        match key.as_str() {
            "CPU" => {
                if let Some(cpu_d) = &cpu {
                    if py_truthy(cpu_d) {
                        let name_v = py_get(cpu_d, "name")?;
                        if clean_text(&name_v).is_some() {
                            let dval = cpu_display_name(&name_v);
                            if !dval.is_null() {
                                let pref = prefer_manual(&key_raw, &manual_val, &dval)?;
                                val = if pref { manual_val.clone() } else { dval.clone() };
                                let cd = cpu_detail(cpu_d)?;
                                det = if py_truthy(&cd) {
                                    cd
                                } else if py_truthy(&manual_det) {
                                    manual_det.clone()
                                } else {
                                    Value::String(String::new())
                                };
                            }
                        }
                    }
                }
            }
            "MAINBOARD" => {
                if let Some(board_d) = &board {
                    if py_truthy(board_d) {
                        let prod = py_get(board_d, "product")?;
                        if clean_text(&prod).is_some() {
                            let dval = title_case_hw(&prod);
                            if !dval.is_null() {
                                let pref = prefer_manual(&key_raw, &manual_val, &dval)?;
                                val = if pref { manual_val.clone() } else { dval.clone() };
                                det = if !manual_det.is_null() {
                                    manual_det.clone()
                                } else {
                                    Value::String(String::new())
                                };
                            }
                        }
                    }
                }
            }
            "GPU" => {
                if let Some(gpu_d) = &gpu {
                    if py_truthy(gpu_d) {
                        let name_v = py_get(gpu_d, "name")?;
                        if clean_text(&name_v).is_some() {
                            let dval = clean_text_value(&name_v);
                            if !dval.is_null() {
                                let pref = prefer_manual(&key_raw, &manual_val, &dval)?;
                                val = if pref { manual_val.clone() } else { dval.clone() };
                                let vram = py_get(gpu_d, "vram_gb")?;
                                det = gpu_detail(&manual_det, &vram)?;
                                gpu_value_final = Some(val.clone());
                            }
                        }
                    }
                }
            }
            "MEMORY" => {
                if let Some(ram_d) = &ram {
                    if py_truthy(ram_d) {
                        let dval = memory_value(ram_d)?;
                        let ddet = memory_detail(ram_d)?;
                        if !dval.is_null() || !ddet.is_null() {
                            if !dval.is_null() {
                                let pref = prefer_manual(&key_raw, &manual_val, &dval)?;
                                val = if pref { manual_val.clone() } else { dval.clone() };
                            } else {
                                val = manual_val.clone();
                            }
                            det = if !ddet.is_null() {
                                ddet
                            } else if py_truthy(&manual_det) {
                                manual_det.clone()
                            } else {
                                Value::String(String::new())
                            };
                        }
                    }
                }
            }
            "DISPLAY" => {
                if py_truthy(&disp) {
                    let dval = display_value(&disp)?;
                    let ddet = display_detail(&disp)?;
                    if !dval.is_null() || !ddet.is_null() {
                        if !dval.is_null() {
                            let pref = prefer_manual(&key_raw, &manual_val, &dval)?;
                            val = if pref { manual_val.clone() } else { dval.clone() };
                        } else {
                            val = manual_val.clone();
                        }
                        det = if !ddet.is_null() {
                            ddet
                        } else if py_truthy(&manual_det) {
                            manual_det.clone()
                        } else {
                            Value::String(String::new())
                        };
                    }
                }
            }
            _ => {}
        }
        if val.is_null() && det.is_null() {
            out_items.push(item);
        } else {
            let mut val2 = val;
            let mut det2 = det;
            if val2.is_null() {
                val2 = manual_val.clone();
            }
            if det2.is_null() {
                det2 = if !manual_det.is_null() {
                    manual_det.clone()
                } else {
                    Value::String(String::new())
                };
            }
            out_items.push(Value::Array(vec![key_raw.clone(), val2, det2]));
            fields.push(key_raw);
        }
    }
    let badges_raw = py_get(manual, "badges")?;
    let old: Vec<Value> = if py_truthy(&badges_raw) { py_list_of(&badges_raw)? } else { vec![] };
    let mut cpu_b = Value::Null;
    if let Some(cpu_d) = &cpu {
        if py_truthy(cpu_d) {
            let name_v = py_get(cpu_d, "name")?;
            if clean_text(&name_v).is_some() {
                if let Some(cname) = clean_cpu_name(&name_v) {
                    let toks = py_split_ws(&cname);
                    if let Some(last) = toks.last() {
                        cpu_b = Value::String(last.clone());
                    }
                }
            }
        }
    }
    let mut ram_b = Value::Null;
    if let Some(ram_d) = &ram {
        if py_truthy(ram_d) {
            let total = py_get(ram_d, "total_gb")?;
            let typ = clean_text(&py_get(ram_d, "type")?);
            let speed = py_get(ram_d, "speed_mts")?;
            let mut bp: Vec<String> = Vec::new();
            if !total.is_null() {
                bp.push(format!("{} GB", fmt_num_str(&total)?));
            }
            if typ.is_some() && !speed.is_null() {
                if let Some(t) = &typ {
                    bp.push(format!("{}-{}", t, fmt_num_str(&speed)?));
                }
            } else if let Some(t) = typ {
                bp.push(t);
            } else if !speed.is_null() {
                bp.push(fmt_num_str(&speed)?);
            }
            if !bp.is_empty() {
                ram_b = Value::String(bp.join(" "));
            }
        }
    }
    let mut gpu_b = Value::Null;
    if let Some(gpu_d) = &gpu {
        if py_truthy(gpu_d) && clean_text(&py_get(gpu_d, "name")?).is_some() {
            let arg = match &gpu_value_final {
                Some(v) if py_truthy(v) => v.clone(),
                _ => py_get(gpu_d, "name")?,
            };
            gpu_b = extract_gpu_model(&arg);
        }
    }
    let mut badges: Vec<Value> = Vec::new();
    let candidates = [cpu_b, ram_b, gpu_b];
    for (i, cand) in candidates.iter().enumerate() {
        let b = if py_truthy(cand) {
            cand.clone()
        } else if i < old.len() {
            old[i].clone()
        } else {
            Value::Null
        };
        if py_truthy(&b) {
            badges.push(b);
        }
    }
    if old.len() > 3 {
        badges.push(old[3].clone());
    }
    let mut auto = Map::new();
    auto.insert("ts".to_string(), py_get(info, "ts")?);
    auto.insert("fields".to_string(), Value::Array(fields));
    let mut out = Map::new();
    out.insert("title".to_string(), py_get(manual, "title")?);
    out.insert("subtitle".to_string(), py_get(manual, "subtitle")?);
    out.insert("items".to_string(), Value::Array(out_items));
    out.insert("badges".to_string(), Value::Array(badges));
    out.insert("auto".to_string(), Value::Object(auto));
    Ok(Value::Object(out))
}

/// build_rig.py: ghep cau hinh tu dong vao rig.json.
pub fn build_rig(manual: &Value, info: &Value) -> Value {
    build_rig_impl(manual, info).unwrap_or(Value::Null)
}

// ------------------------------------------------------ detect + select ----

fn detect_with_ts(
    cim_data: &Value,
    registry_gpus: &Value,
    raw_display: &Value,
    fallback_display: &Value,
    ts: &Value,
) -> Result<Value, Error> {
    let ts = ts.clone();
    let mut out = blank_with_ts(ts.clone());
    let data = cim_data;
    if is_py_dict(data) {
        if let Ok(parsed) = parse_cim_inner(data, &ts) {
            let mut p = parsed;
            set_obj(&mut p, "ts", ts.clone());
            out = p;
        }
    }
    if let Ok(g) = select_gpu(data, registry_gpus) {
        set_obj(&mut out, "gpu", g);
    }
    let monitors = if is_py_dict(data) {
        ci_get(data, &["monitors", "Monitors"]).unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let params = if is_py_dict(data) {
        ci_get(data, &["monitor_params", "monitorParams"]).unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let displays = match detect_displays(&monitors, &params, raw_display, fallback_display) {
        Ok(d) => d,
        Err(_) => Value::Array(Vec::new()),
    };
    set_obj(&mut out, "displays", displays);
    Ok(out)
}

/// detect.py: doc cau hinh may, loi truong nao de None, khong nem ra ngoai.
pub fn detect(
    cim: &Value,
    registry_gpus: &Value,
    raw_display: &Value,
    fallback: &Value,
    now: f64,
) -> Value {
    let ts = ts_from_f64(now).unwrap_or(Value::Null);
    detect_with_ts(cim, registry_gpus, raw_display, fallback, &ts)
        .unwrap_or_else(|_| blank_with_ts(ts.clone()))
}

// --------------------------------------------------------------- eval -------

fn arg<'a>(args: &'a [Value], i: usize) -> Result<&'a Value, Error> {
    args.get(i).ok_or_else(|| err("TypeError"))
}

pub fn eval(name: &str, args: &mut [Value]) -> Result<Value, Error> {
    match name {
        "_blank" => {
            let now = arg(args, 0)?;
            let ts = ts_from_now(now)?;
            Ok(blank_with_ts(ts))
        }
        "_clean_text" => Ok(clean_text_value(arg(args, 0)?)),
        "clean_cpu_name" => Ok(opt_str_value(clean_cpu_name(arg(args, 0)?))),
        "_as_list" => Ok(Value::Array(as_list(arg(args, 0)?))),
        "_first_dict" => Ok(first_dict(arg(args, 0)?).unwrap_or(Value::Null)),
        "_ci_get" => {
            let d = arg(args, 0)?;
            let mut names: Vec<String> = Vec::new();
            for v in args.iter().skip(1) {
                match v {
                    Value::String(s) => names.push(s.clone()),
                    Value::Array(_) | Value::Object(_) => return Err(err("TypeError")),
                    _ => return Err(err("AttributeError")),
                }
            }
            let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
            ci_get(d, &refs)
        }
        "_to_int" => Ok(to_int_value(arg(args, 0)?)),
        "_to_float" => Ok(to_float_value(arg(args, 0)?)),
        "_fmt_num" => Ok(Value::String(fmt_num_str(arg(args, 0)?)?)),
        "_gb_from_bytes" => gb_from_bytes(arg(args, 0)?),
        "_decode_monitor_name" => decode_monitor_name(arg(args, 0)?),
        "_norm_inst" => Ok(norm_inst(arg(args, 0)?)),
        "label_resolution" => Ok(Value::String(label_resolution(arg(args, 0)?, arg(args, 1)?))),
        "_parse_cim" => {
            let data = arg(args, 0)?;
            let now = arg(args, 1)?;
            let ts = ts_from_now(now)?;
            parse_cim_inner(data, &ts)
        }
        "parse_cim" => {
            let data = arg(args, 0)?;
            let now = arg(args, 1)?;
            let ts = ts_from_now(now)?;
            Ok(parse_cim_with_ts(data, &ts))
        }
        "_select_gpu" => select_gpu(arg(args, 0)?, arg(args, 1)?),
        "_monitor_records" => monitor_records(arg(args, 0)?, arg(args, 1)?),
        "_detect_displays" => detect_displays(arg(args, 0)?, arg(args, 1)?, arg(args, 2)?, arg(args, 3)?),
        "_prefer_manual" => Ok(Value::Bool(prefer_manual(arg(args, 0)?, arg(args, 1)?, arg(args, 2)?)?)),
        "_title_case_hw" => Ok(title_case_hw(arg(args, 0)?)),
        "_cpu_display_name" => Ok(cpu_display_name(arg(args, 0)?)),
        "_cpu_detail" => cpu_detail(arg(args, 0)?),
        "_detail_segments" => Ok(Value::Array(
            detail_segments(arg(args, 0)?)
                .into_iter()
                .map(Value::String)
                .collect(),
        )),
        "_gpu_detail" => gpu_detail(arg(args, 0)?, arg(args, 1)?),
        "_memory_value" => memory_value(arg(args, 0)?),
        "_memory_detail" => memory_detail(arg(args, 0)?),
        "_pick_display" => Ok(pick_display(arg(args, 0)?)),
        "_display_value" => display_value(arg(args, 0)?),
        "_display_detail" => display_detail(arg(args, 0)?),
        "_extract_gpu_model" => Ok(extract_gpu_model(arg(args, 0)?)),
        "build_rig" => build_rig_impl(arg(args, 0)?, arg(args, 1)?),
        "detect" => {
            let now = arg(args, 4)?;
            let ts = ts_from_now(now)?;
            detect_with_ts(
                arg(args, 0)?,
                arg(args, 1)?,
                arg(args, 2)?,
                arg(args, 3)?,
                &ts,
            )
        }
        "_rig_summary" => rig_summary_impl(arg(args, 0)?),
        "_sysinfo_cache_load" => {
            let rel = match arg(args, 0)? {
                Value::String(s) => s.clone(),
                _ => return Ok(Value::Null),
            };
            Ok(cache_load_impl(&rel))
        }
        "_sysinfo_cache_save" => {
            let rel = match arg(args, 0)? {
                Value::String(s) => s.clone(),
                _ => String::new(),
            };
            Ok(cache_save_impl(&rel, arg(args, 1)?))
        }
        _ => Err(Error::new("AttributeError", format!("sysinfo khong co {name}"))),
    }
}
