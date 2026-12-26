//! Quat/bom mainboard - port logic thuan cua fan_mb.py.
//! Giu nguyen cach ma hoa loi/so thuc dac biet nhu parity_led.rs mo ta.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Number, Value};

use crate::py::round as py_round;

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

// ---------------------------------------------------------------- hang so

pub const PUMP_MIN_DEFAULT: i64 = 30;
pub const DEFAULT_POINTS: [(i64, i64); 4] = [(35, 30), (50, 45), (70, 72), (85, 100)];

const QUIET_PTS: [(i64, i64); 4] = [(35, 25), (55, 35), (75, 55), (88, 85)];
const BALANCED_PTS: [(i64, i64); 4] = [(35, 30), (50, 45), (70, 72), (85, 100)];
const PERF_PTS: [(i64, i64); 4] = [(30, 45), (50, 65), (68, 85), (80, 100)];

pub static PRESETS: &[(&str, &str, Option<&[(i64, i64)]>)] = &[
    ("bios", "BIOS", None),
    ("quiet", "Im lặng", Some(&QUIET_PTS)),
    ("balanced", "Cân bằng", Some(&BALANCED_PTS)),
    ("perf", "Hiệu năng", Some(&PERF_PTS)),
];

pub static SOURCES: &[(&str, &str)] = &[
    ("cpu", "CPU Package"),
    ("gpu", "GPU Temp"),
    ("ram", "RAM"),
    ("max", "Max CPU / GPU"),
    ("ssd", "SSD"),
    ("water", "Nước làm mát (T_Sensor)"),
];

#[derive(Clone, Copy)]
pub struct HeaderSpot {
    pub id: &'static str,
    pub header: &'static str,
    pub title: &'static str,
    pub r#where: &'static str,
    pub pos: (i64, i64),
    pub side: &'static str,
    pub dx: i64,
}

pub const HEADER_SPOTS: [HeaderSpot; 7] = [
    HeaderSpot { id: "cpu_fan", header: "CPU_FAN", title: "Quạt CPU", r#where: "Cạnh trên · giữa", pos: (456, 22), side: "top", dx: -118 },
    HeaderSpot { id: "cha_fan1", header: "CHA_FAN1", title: "Quạt thùng 1", r#where: "Cạnh phải · dưới", pos: (616, 515), side: "right", dx: 0 },
    HeaderSpot { id: "cha_fan2", header: "CHA_FAN2", title: "Quạt thùng 2", r#where: "Cạnh dưới · giữa", pos: (356, 688), side: "bottom", dx: 0 },
    HeaderSpot { id: "rad_fan1", header: "RAD_FAN1", title: "Quạt két 1", r#where: "Cạnh trên · phải", pos: (536, 22), side: "top", dx: 90 },
    HeaderSpot { id: "rad_fan2", header: "RAD_FAN2", title: "Quạt két 2", r#where: "Cạnh trên · phải", pos: (536, 22), side: "top", dx: 90 },
    HeaderSpot { id: "w_pump1", header: "W_PUMP+1", title: "Bơm nước 1", r#where: "Cạnh phải · trên", pos: (616, 218), side: "right", dx: 0 },
    HeaderSpot { id: "w_pump2", header: "W_PUMP+2", title: "Bơm nước 2", r#where: "Cạnh phải · trên", pos: (616, 218), side: "right", dx: 0 },
];

/// Tuong duong SPOT_BY_ID: id -> chi so trong HEADER_SPOTS.
pub const SPOT_BY_ID: [(&str, usize); 7] = [
    ("cpu_fan", 0),
    ("cha_fan1", 1),
    ("cha_fan2", 2),
    ("rad_fan1", 3),
    ("rad_fan2", 4),
    ("w_pump1", 5),
    ("w_pump2", 6),
];

pub fn spot_index(id: &str) -> Option<usize> {
    SPOT_BY_ID.iter().find(|(k, _)| *k == id).map(|(_, i)| *i)
}

// ---------------------------------------------------------------- mo hinh Python

#[derive(Clone, Debug)]
enum PVal {
    None,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    List(Vec<PVal>),
    Dict(Vec<(String, PVal)>),
}

fn decode(v: &Value) -> PVal {
    match v {
        Value::Null => PVal::None,
        Value::Bool(b) => PVal::Bool(*b),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                PVal::Int(i)
            } else if let Some(u) = n.as_u64() {
                if u <= i64::MAX as u64 {
                    PVal::Int(u as i64)
                } else {
                    PVal::Float(u as f64)
                }
            } else {
                PVal::Float(n.as_f64().unwrap_or(0.0))
            }
        }
        Value::String(s) => PVal::Str(s.clone()),
        Value::Array(a) => PVal::List(a.iter().map(decode).collect()),
        Value::Object(m) => {
            if m.len() == 1 {
                if let Some(Value::String(s)) = m.get("$f") {
                    match s.as_str() {
                        "nan" => return PVal::Float(f64::NAN),
                        "inf" => return PVal::Float(f64::INFINITY),
                        "-inf" => return PVal::Float(f64::NEG_INFINITY),
                        "-0.0" => return PVal::Float(-0.0),
                        _ => {}
                    }
                }
            }
            PVal::Dict(m.iter().map(|(k, v)| (k.clone(), decode(v))).collect())
        }
    }
}

fn marker_f(s: &str) -> Value {
    let mut m = Map::new();
    m.insert("$f".to_string(), Value::String(s.to_string()));
    Value::Object(m)
}

fn encode(v: &PVal) -> Value {
    match v {
        PVal::None => Value::Null,
        PVal::Bool(b) => Value::Bool(*b),
        PVal::Int(i) => Value::Number(Number::from(*i)),
        PVal::Float(f) => {
            if f.is_nan() {
                marker_f("nan")
            } else if f.is_infinite() {
                if *f > 0.0 {
                    marker_f("inf")
                } else {
                    marker_f("-inf")
                }
            } else if *f == 0.0 && f.is_sign_negative() {
                marker_f("-0.0")
            } else {
                match Number::from_f64(*f) {
                    Some(n) => Value::Number(n),
                    None => Value::Null,
                }
            }
        }
        PVal::Str(s) => Value::String(s.clone()),
        PVal::List(l) => Value::Array(l.iter().map(encode).collect()),
        PVal::Dict(d) => {
            let mut m = Map::new();
            for (k, val) in d {
                m.insert(k.clone(), encode(val));
            }
            Value::Object(m)
        }
    }
}

fn ty(msg: &str) -> Error {
    Error::new("TypeError", msg)
}

fn value_err(msg: &str) -> Error {
    Error::new("ValueError", msg)
}

fn attr_err(msg: &str) -> Error {
    Error::new("AttributeError", msg)
}

fn overflow_err(msg: &str) -> Error {
    Error::new("OverflowError", msg)
}

fn dget<'a>(d: &'a [(String, PVal)], k: &str) -> Option<&'a PVal> {
    d.iter().find(|(kk, _)| kk == k).map(|(_, v)| v)
}

fn didx(d: &[(String, PVal)], k: &str) -> Option<usize> {
    d.iter().position(|(kk, _)| kk == k)
}

fn dset(d: &mut Vec<(String, PVal)>, k: &str, v: PVal) {
    if let Some(i) = didx(d, k) {
        d[i].1 = v;
    } else {
        d.push((k.to_string(), v));
    }
}

fn dsetdefault(d: &mut Vec<(String, PVal)>, k: &str, v: PVal) {
    if didx(d, k).is_none() {
        d.push((k.to_string(), v));
    }
}

fn expect_dict(v: &PVal) -> Result<&Vec<(String, PVal)>, Error> {
    match v {
        PVal::Dict(d) => Ok(d),
        _ => Err(attr_err("object has no attribute 'get'")),
    }
}

fn truthy(v: &PVal) -> bool {
    match v {
        PVal::None => false,
        PVal::Bool(b) => *b,
        PVal::Int(i) => *i != 0,
        PVal::Float(f) => *f != 0.0,
        PVal::Str(s) => !s.is_empty(),
        PVal::List(l) => !l.is_empty(),
        PVal::Dict(d) => !d.is_empty(),
    }
}

// ---------------------------------------------------------------- chuyen doi kieu Python

fn float_to_int(f: f64) -> Result<i64, Error> {
    if f.is_nan() {
        return Err(value_err("cannot convert float NaN to integer"));
    }
    if f.is_infinite() {
        return Err(overflow_err("cannot convert float infinity to integer"));
    }
    let t = f.trunc();
    if t >= 9223372036854775808.0 || t < -9223372036854775808.0 {
        return Err(overflow_err("int too large to convert to integer"));
    }
    Ok(t as i64)
}

enum ParsedInt {
    Fin(i64),
    PosBig,
    NegBig,
}

fn parse_int_str_big(s: &str) -> Result<ParsedInt, Error> {
    let t = s.trim();
    if t.is_empty() {
        return Err(value_err("invalid literal for int()"));
    }
    let mut chars = t.chars().peekable();
    let mut neg = false;
    if let Some(&c) = chars.peek() {
        if c == '+' || c == '-' {
            neg = c == '-';
            chars.next();
        }
    }
    let rest: String = chars.collect();
    if rest.is_empty() {
        return Err(value_err("invalid literal for int()"));
    }
    let mut digits = String::new();
    let mut prev_digit = false;
    for ch in rest.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
            prev_digit = true;
        } else if ch == '_' {
            if !prev_digit {
                return Err(value_err("invalid literal for int()"));
            }
            prev_digit = false;
        } else {
            return Err(value_err("invalid literal for int()"));
        }
    }
    if !prev_digit {
        return Err(value_err("invalid literal for int()"));
    }
    let text = if neg { format!("-{digits}") } else { digits };
    match text.parse::<i64>() {
        Ok(n) => Ok(ParsedInt::Fin(n)),
        Err(e) => match e.kind() {
            std::num::IntErrorKind::PosOverflow => Ok(ParsedInt::PosBig),
            std::num::IntErrorKind::NegOverflow => Ok(ParsedInt::NegBig),
            _ => Err(value_err("invalid literal for int()")),
        },
    }
}

fn parse_int_str(s: &str) -> Result<i64, Error> {
    match parse_int_str_big(s)? {
        ParsedInt::Fin(n) => Ok(n),
        ParsedInt::PosBig | ParsedInt::NegBig => Err(overflow_err("int too large")),
    }
}

fn parse_float_str(s: &str) -> Result<f64, Error> {
    let t = s.trim();
    if t.is_empty() {
        return Err(value_err("could not convert string to float"));
    }
    let lower = t.to_ascii_lowercase();
    let cleaned = lower.replace('_', "");
    match cleaned.as_str() {
        "nan" | "+nan" | "-nan" => return Ok(f64::NAN),
        "inf" | "+inf" | "infinity" | "+infinity" => return Ok(f64::INFINITY),
        "-inf" | "-infinity" => return Ok(f64::NEG_INFINITY),
        _ => {}
    }
    cleaned
        .parse::<f64>()
        .map_err(|_| value_err("could not convert string to float"))
}

fn to_int(v: &PVal) -> Result<i64, Error> {
    match v {
        PVal::Bool(b) => Ok(if *b { 1 } else { 0 }),
        PVal::Int(i) => Ok(*i),
        PVal::Float(f) => float_to_int(*f),
        PVal::Str(s) => parse_int_str(s),
        _ => Err(ty("int() argument must be a string or a number")),
    }
}

fn to_float(v: &PVal) -> Result<f64, Error> {
    match v {
        PVal::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        PVal::Int(i) => Ok(*i as f64),
        PVal::Float(f) => Ok(*f),
        PVal::Str(s) => parse_float_str(s),
        _ => Err(ty("float() argument must be a string or a number")),
    }
}

fn clamp_int(n: i64, lo: i64, hi: i64) -> i64 {
    if lo > hi {
        lo
    } else {
        n.max(lo).min(hi)
    }
}

fn clamp_parsed(p: ParsedInt, lo: i64, hi: i64) -> i64 {
    match p {
        ParsedInt::Fin(n) => clamp_int(n, lo, hi),
        ParsedInt::PosBig => {
            if lo > hi {
                lo
            } else {
                hi
            }
        }
        ParsedInt::NegBig => {
            if lo > hi {
                lo
            } else {
                lo
            }
        }
    }
}

/// max(lo, min(hi, int(v)))
fn py_clamped_int_trunc(v: &PVal, lo: i64, hi: i64) -> Result<i64, Error> {
    match v {
        PVal::Bool(b) => Ok(clamp_int(if *b { 1 } else { 0 }, lo, hi)),
        PVal::Int(i) => Ok(clamp_int(*i, lo, hi)),
        PVal::Float(f) => {
            if f.is_nan() {
                return Err(value_err("cannot convert float NaN to integer"));
            }
            if f.is_infinite() {
                return Err(overflow_err("cannot convert float infinity to integer"));
            }
            if lo > hi {
                return Ok(lo);
            }
            let x = f.trunc();
            if x >= hi as f64 {
                return Ok(hi);
            }
            if x <= lo as f64 {
                return Ok(lo);
            }
            Ok((x as i64).max(lo).min(hi))
        }
        PVal::Str(s) => {
            let p = parse_int_str_big(s)?;
            Ok(clamp_parsed(p, lo, hi))
        }
        _ => Err(ty("int() argument must be a string or a number")),
    }
}

/// max(lo, min(hi, int(round(float(v)))))
fn py_clamped_int_round(v: &PVal, lo: i64, hi: i64) -> Result<i64, Error> {
    let f = match v {
        PVal::Bool(b) => if *b { 1.0 } else { 0.0 },
        PVal::Int(i) => *i as f64,
        PVal::Float(f) => *f,
        PVal::Str(s) => parse_float_str(s)?,
        _ => return Err(ty("float() argument must be a string or a number")),
    };
    clamp_round_f64(f, lo, hi)
}

fn clamp_round_f64(x: f64, lo: i64, hi: i64) -> Result<i64, Error> {
    if x.is_nan() {
        return Err(value_err("cannot convert float NaN to integer"));
    }
    if x.is_infinite() {
        return Err(overflow_err("cannot convert float infinity to integer"));
    }
    if lo > hi {
        return Ok(lo);
    }
    let r = py_round(x);
    if r >= hi as f64 {
        Ok(hi)
    } else if r <= lo as f64 {
        Ok(lo)
    } else {
        Ok(r as i64)
    }
}

enum Num {
    Int(i64),
    Float(f64),
}

fn num_of(v: &PVal) -> Result<Num, Error> {
    match v {
        PVal::Bool(b) => Ok(Num::Int(if *b { 1 } else { 0 })),
        PVal::Int(i) => Ok(Num::Int(*i)),
        PVal::Float(f) => Ok(Num::Float(*f)),
        _ => Err(ty("not supported between instances")),
    }
}

fn py_gt(a: &PVal, b: &PVal) -> Result<bool, Error> {
    let x = num_of(a)?;
    let y = num_of(b)?;
    Ok(match (x, y) {
        (Num::Int(i), Num::Int(j)) => i > j,
        (Num::Int(i), Num::Float(j)) => (i as f64) > j,
        (Num::Float(i), Num::Int(j)) => i > (j as f64),
        (Num::Float(i), Num::Float(j)) => i > j,
    })
}

fn len_py(v: &PVal) -> Result<i64, Error> {
    match v {
        PVal::Str(s) => Ok(s.chars().count() as i64),
        PVal::List(l) => Ok(l.len() as i64),
        PVal::Dict(d) => Ok(d.len() as i64),
        _ => Err(ty("object has no len()")),
    }
}

fn py_float_str(f: f64) -> String {
    if f.is_nan() {
        return "nan".to_string();
    }
    if f.is_infinite() {
        return if f > 0.0 { "inf".to_string() } else { "-inf".to_string() };
    }
    if f == 0.0 {
        return if f.is_sign_negative() { "-0.0".to_string() } else { "0.0".to_string() };
    }
    let mut s = format!("{:?}", f);
    if let Some(pos) = s.find('e') {
        let after = &s[pos + 1..];
        if !after.starts_with('+') && !after.starts_with('-') {
            s.insert(pos + 1, '+');
        }
    }
    s
}

fn py_repr_str(s: &str) -> String {
    let mut out = String::new();
    out.push('\'');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out.push('\'');
    out
}

fn py_repr(v: &PVal) -> String {
    match v {
        PVal::Str(s) => py_repr_str(s),
        PVal::List(l) => {
            let parts: Vec<String> = l.iter().map(py_repr).collect();
            format!("[{}]", parts.join(", "))
        }
        PVal::Dict(d) => {
            let parts: Vec<String> = d
                .iter()
                .map(|(k, val)| format!("{}: {}", py_repr_str(k), py_repr(val)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
        _ => py_str(v),
    }
}

fn py_str(v: &PVal) -> String {
    match v {
        PVal::None => "None".to_string(),
        PVal::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        PVal::Int(i) => i.to_string(),
        PVal::Float(f) => py_float_str(*f),
        PVal::Str(s) => s.clone(),
        PVal::List(_) | PVal::Dict(_) => py_repr(v),
    }
}

// ---------------------------------------------------------------- cac ham Python

fn default_points_p() -> PVal {
    PVal::List(
        DEFAULT_POINTS
            .iter()
            .map(|(t, p)| PVal::List(vec![PVal::Int(*t), PVal::Int(*p)]))
            .collect(),
    )
}

fn default_channel_p(idx: &PVal) -> Result<PVal, Error> {
    let sid: &str = match idx {
        PVal::Bool(b) => HEADER_SPOTS[if *b { 1 } else { 0 }].id,
        PVal::Int(i) => {
            if *i >= 0 && *i < HEADER_SPOTS.len() as i64 {
                HEADER_SPOTS[*i as usize].id
            } else {
                "cha_fan2"
            }
        }
        PVal::Float(f) => {
            if *f >= 0.0 && *f < HEADER_SPOTS.len() as f64 {
                return Err(ty("list indices must be integers or slices, not float"));
            }
            "cha_fan2"
        }
        _ => return Err(ty("'<=' not supported between instances")),
    };
    Ok(PVal::Dict(vec![
        ("label".to_string(), PVal::Str(String::new())),
        ("spot".to_string(), PVal::Str(sid.to_string())),
        ("mode".to_string(), PVal::Str("bios".to_string())),
        ("fixed".to_string(), PVal::Int(50)),
        ("pump".to_string(), PVal::Bool(false)),
        ("min_pct".to_string(), PVal::Int(PUMP_MIN_DEFAULT)),
        ("source".to_string(), PVal::Str("cpu".to_string())),
        ("points".to_string(), default_points_p()),
        ("hyst".to_string(), PVal::Float(3.0)),
    ]))
}

fn norm_points_p(pts: &PVal, min_pct: &PVal) -> Result<PVal, Error> {
    let mut out: Vec<(i64, i64)> = Vec::new();
    if let PVal::List(items) = pts {
        for it in items {
            if let PVal::List(pair) = it {
                if pair.len() >= 2 {
                    let res = (|| -> Result<(i64, i64), Error> {
                        let t = py_clamped_int_round(&pair[0], 20, 98)?;
                        let mpi = to_int(min_pct)?;
                        let p = py_clamped_int_round(&pair[1], mpi, 100)?;
                        Ok((t, p))
                    })();
                    if let Ok(tp) = res {
                        out.push(tp);
                    }
                }
            }
        }
    }
    if out.len() < 2 {
        out = DEFAULT_POINTS.to_vec();
    }
    out.sort_by_key(|x| x.0);
    for i in 1..out.len() {
        if out[i].0 < out[i - 1].0 + 2 {
            out[i].0 = std::cmp::min(98, out[i - 1].0 + 2);
        }
    }
    Ok(PVal::List(
        out.into_iter()
            .map(|(t, p)| PVal::List(vec![PVal::Int(t), PVal::Int(p)]))
            .collect(),
    ))
}

fn fill_cfg_p(cfg: &mut PVal, count: &PVal) -> Result<PVal, Error> {
    let cfgd = match cfg {
        PVal::Dict(d) => d,
        _ => return Err(attr_err("object has no attribute 'setdefault'")),
    };
    if didx(cfgd, "mb_fan").is_none() {
        cfgd.push(("mb_fan".to_string(), PVal::Dict(Vec::new())));
    }
    let fi = didx(cfgd, "mb_fan").unwrap();
    if !matches!(&cfgd[fi].1, PVal::Dict(_)) {
        return Err(attr_err("object has no attribute 'setdefault'"));
    }
    let fdict = match &mut cfgd[fi].1 {
        PVal::Dict(d) => d,
        _ => unreachable!(),
    };
    for (k, v) in [
        ("sel", PVal::Str("0".to_string())),
        ("hide_zero", PVal::Bool(true)),
        ("restore_on_exit", PVal::Bool(true)),
        ("preset", PVal::Str(String::new())),
    ] {
        dsetdefault(fdict, k, v);
    }
    dsetdefault(fdict, "channels", PVal::Dict(Vec::new()));
    let ci = didx(fdict, "channels").unwrap();
    let len_chs = len_py(&fdict[ci].1)?;
    let mut n = count.clone();
    let len_v = PVal::Int(len_chs);
    if py_gt(&len_v, &n)? {
        n = len_v;
    }
    let seven = PVal::Int(7);
    if py_gt(&seven, &n)? {
        n = seven;
    }
    let n_i = match n {
        PVal::Int(i) => i,
        PVal::Bool(b) => if b { 1 } else { 0 },
        PVal::Float(_) => {
            return Err(ty("'float' object cannot be interpreted as an integer"));
        }
        _ => return Err(ty("object cannot be interpreted as an integer")),
    };
    if !matches!(&fdict[ci].1, PVal::Dict(_)) {
        return Err(attr_err("object has no attribute 'setdefault'"));
    }
    {
        let chs_vec = match &mut fdict[ci].1 {
            PVal::Dict(v) => v,
            _ => unreachable!(),
        };
        for i in 0..n_i {
            let k = i.to_string();
            let d0 = default_channel_p(&PVal::Int(i))?;
            let cidx = match didx(chs_vec, &k) {
                Some(j) => j,
                None => {
                    chs_vec.push((k.clone(), d0.clone()));
                    chs_vec.len() - 1
                }
            };
            if !matches!(&chs_vec[cidx].1, PVal::Dict(_)) {
                return Err(attr_err("object has no attribute 'setdefault'"));
            }
            let d = default_channel_p(&PVal::Int(i))?;
            let d_dict = match &d {
                PVal::Dict(dd) => dd,
                _ => unreachable!(),
            };
            {
                let cd = match &mut chs_vec[cidx].1 {
                    PVal::Dict(dd) => dd,
                    _ => unreachable!(),
                };
                for (dk, dv) in d_dict.iter() {
                    if didx(cd, dk).is_none() {
                        cd.push((dk.clone(), dv.clone()));
                    }
                }
                let spot_ok = match dget(cd, "spot") {
                    Some(PVal::Str(s)) => spot_index(s).is_some(),
                    Some(PVal::List(_)) | Some(PVal::Dict(_)) => {
                        return Err(ty("unhashable type"));
                    }
                    _ => false,
                };
                if !spot_ok {
                    let dv = d_dict
                        .iter()
                        .find(|(kk, _)| kk == "spot")
                        .map(|(_, v)| v.clone())
                        .unwrap_or(PVal::Str("cha_fan2".to_string()));
                    dset(cd, "spot", dv);
                }
                let mode_ok = matches!(dget(cd, "mode"), Some(PVal::Str(s)) if s == "bios" || s == "fixed" || s == "curve");
                if !mode_ok {
                    dset(cd, "mode", PVal::Str("bios".to_string()));
                }
                let src_ok = matches!(dget(cd, "source"), Some(PVal::Str(s)) if s == "cpu" || s == "gpu" || s == "ram" || s == "max" || s == "ssd" || s == "water");
                if !src_ok {
                    dset(cd, "source", PVal::Str("cpu".to_string()));
                }
                let pump = truthy(dget(cd, "pump").unwrap_or(&PVal::None));
                dset(cd, "pump", PVal::Bool(pump));
                let mpv = dget(cd, "min_pct")
                    .cloned()
                    .unwrap_or(PVal::Int(PUMP_MIN_DEFAULT));
                let mp = py_clamped_int_trunc(&mpv, 10, 60)?;
                dset(cd, "min_pct", PVal::Int(mp));
                let floor = if pump { mp } else { 0 };
                let fv = dget(cd, "fixed").cloned().unwrap_or(PVal::Int(50));
                let fixed = py_clamped_int_round(&fv, floor, 100)?;
                dset(cd, "fixed", PVal::Int(fixed));
                let hv = dget(cd, "hyst").cloned().unwrap_or(PVal::Float(3.0));
                let hf = to_float(&hv)?;
                let h = py_max_f(1.0, py_min_f(10.0, hf));
                dset(cd, "hyst", PVal::Float(h));
                let pv = dget(cd, "points").cloned().unwrap_or(PVal::None);
                let pts = norm_points_p(&pv, &PVal::Int(floor))?;
                dset(cd, "points", pts);
            }
        }
    }
    let sel_s = {
        let sel_val = dget(fdict, "sel").cloned().unwrap_or(PVal::None);
        py_str(&sel_val)
    };
    let contains = match &fdict[ci].1 {
        PVal::Dict(v) => didx(v, &sel_s).is_some(),
        _ => false,
    };
    if !contains {
        dset(fdict, "sel", PVal::Str("0".to_string()));
    }
    Ok(PVal::Dict(fdict.clone()))
}

fn py_min_f(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

fn py_max_f(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

fn max_pair_raw(a: &PVal, b: &PVal) -> Result<PVal, Error> {
    // max(a, b): tra b neu b > a, nguoc lai a.
    if py_gt(b, a)? {
        Ok(b.clone())
    } else {
        Ok(a.clone())
    }
}

fn extract_points(v: &PVal) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    if let PVal::List(l) = v {
        for it in l {
            if let PVal::List(p) = it {
                if p.len() >= 2 {
                    if let (PVal::Int(t), PVal::Int(pv)) = (&p[0], &p[1]) {
                        out.push((*t, *pv));
                    }
                }
            }
        }
    }
    out
}

fn eval_curve_p(points: &PVal, temp: &PVal, pump_floor: &PVal) -> Result<PVal, Error> {
    let pts_v = norm_points_p(points, pump_floor)?;
    if matches!(temp, PVal::None) {
        return max_pair_raw(pump_floor, &PVal::Int(50));
    }
    let t = to_float(temp)?;
    let pts = extract_points(&pts_v);
    let mut val: f64;
    if t <= pts[0].0 as f64 {
        val = pts[0].1 as f64;
    } else if t >= pts[pts.len() - 1].0 as f64 {
        val = pts[pts.len() - 1].1 as f64;
    } else {
        val = pts[pts.len() - 1].1 as f64;
        for w in pts.windows(2) {
            let (t0, p0) = (w[0].0 as f64, w[0].1 as f64);
            let (t1, p1) = (w[1].0 as f64, w[1].1 as f64);
            if t <= t1 {
                let k = (t - t0) / (t1 - t0).max(0.1);
                val = p0 + k * (p1 - p0);
                break;
            }
        }
    }
    let pf = to_int(pump_floor)?;
    let res = clamp_round_f64(val, pf, 100)?;
    Ok(PVal::Int(res))
}

fn pick_temp_f64(source: &PVal, temps: &PVal) -> Result<Option<f64>, Error> {
    if !truthy(temps) {
        return Ok(None);
    }
    let d = match temps {
        PVal::Dict(d) => d,
        _ => return Err(attr_err("object has no attribute 'get'")),
    };
    if matches!(source, PVal::Str(s) if s == "max") {
        let mut vals: Vec<f64> = Vec::new();
        for key in ["cpu", "gpu"] {
            if let Some(v) = dget(d, key) {
                if !matches!(v, PVal::None) {
                    vals.push(to_float(v)?);
                }
            }
        }
        if vals.is_empty() {
            return Ok(None);
        }
        let mut m = vals[0];
        for x in &vals[1..] {
            if *x > m {
                m = *x;
            }
        }
        return Ok(Some(m));
    }
    if matches!(source, PVal::List(_) | PVal::Dict(_)) {
        return Err(ty("unhashable type"));
    }
    let v = match source {
        PVal::Str(s) => dget(d, s),
        _ => None,
    };
    match v {
        None | Some(PVal::None) => Ok(None),
        Some(x) => Ok(Some(to_float(x)?)),
    }
}

fn channel_name_p(cid: &PVal, ch_cfg: &PVal) -> Result<PVal, Error> {
    let d = expect_dict(ch_cfg)?;
    let lbl_raw = dget(d, "label").unwrap_or(&PVal::None);
    if truthy(lbl_raw) {
        match lbl_raw {
            PVal::Str(s) => {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    return Ok(PVal::Str(trimmed.to_string()));
                }
            }
            _ => return Err(attr_err("'...' object has no attribute 'strip'")),
        }
    }
    match to_int(cid) {
        Ok(n) => Ok(PVal::Str(format!("Fan #{}", n as i128 + 1))),
        Err(_) => Ok(PVal::Str(py_str(cid))),
    }
}

fn active_controlled_p(fcfg: &PVal) -> Result<PVal, Error> {
    let d = expect_dict(fcfg)?;
    let ch = match dget(d, "channels") {
        None => return Ok(PVal::Bool(false)),
        Some(v) => v,
    };
    let cd = match ch {
        PVal::Dict(v) => v,
        _ => return Err(attr_err("object has no attribute 'values'")),
    };
    for (_, c) in cd {
        let cdict = expect_dict(c)?;
        if let Some(PVal::Str(m)) = dget(cdict, "mode") {
            if m == "fixed" || m == "curve" {
                return Ok(PVal::Bool(true));
            }
        }
    }
    Ok(PVal::Bool(false))
}

// ---------------------------------------------------------------- step

fn channels_slice<'a>(fc: &'a PVal) -> Result<Option<&'a Vec<(String, PVal)>>, Error> {
    let d = match fc {
        PVal::Dict(d) => d,
        _ => return Err(attr_err("object has no attribute 'get'")),
    };
    match dget(d, "channels") {
        None => Ok(None),
        Some(v) => match v {
            PVal::Dict(cd) => Ok(Some(cd)),
            _ => Err(attr_err("object has no attribute 'values'")),
        },
    }
}

fn targets_set(
    targets: &mut Vec<(String, (i64, Option<f64>))>,
    k: &str,
    v: (i64, Option<f64>),
) {
    if let Some(slot) = targets.iter_mut().find(|(kk, _)| kk == k) {
        slot.1 = v;
    } else {
        targets.push((k.to_string(), v));
    }
}

fn step_p(
    cfg: &PVal,
    snap: &PVal,
    temps_arg: &PVal,
    water_alarm_arg: &PVal,
    now: &PVal,
    state: &PVal,
) -> Result<PVal, Error> {
    let t0 = to_float(now)?;
    let st = expect_dict(state)?;
    let mut last_sent: BTreeMap<i64, i64> = BTreeMap::new();
    if let Some(PVal::Dict(d)) = dget(st, "last_sent") {
        for (k, v) in d {
            let ki = to_int(&PVal::Str(k.clone()))?;
            let vi = to_int(v)?;
            last_sent.insert(ki, vi);
        }
    }
    let mut eff_temp: BTreeMap<i64, f64> = BTreeMap::new();
    if let Some(PVal::Dict(d)) = dget(st, "eff_temp") {
        for (k, v) in d {
            let ki = to_int(&PVal::Str(k.clone()))?;
            let vi = to_float(v)?;
            eff_temp.insert(ki, vi);
        }
    }
    let mut last_write = match dget(st, "last_write") {
        Some(v) => to_float(v)?,
        None => 0.0,
    };
    let mut water_seen: Option<bool> = match dget(st, "water_seen") {
        None | Some(PVal::None) => None,
        Some(PVal::Bool(b)) => Some(*b),
        Some(v) => Some(truthy(v)),
    };
    let mut force_state = match dget(st, "force") {
        Some(v) => truthy(v),
        None => false,
    };
    let mut identifying: BTreeSet<i64> = BTreeSet::new();
    if let Some(PVal::List(l)) = dget(st, "identifying") {
        for v in l {
            identifying.insert(to_int(v)?);
        }
    }
    let mut touched: BTreeSet<i64> = BTreeSet::new();
    if let Some(PVal::List(l)) = dget(st, "touched") {
        for v in l {
            touched.insert(to_int(v)?);
        }
    }

    let fc = cfg;
    let channels = channels_slice(fc)?;

    let mut need_temps = false;
    if let Some(chs) = channels {
        for (_, c) in chs {
            let cdict = expect_dict(c)?;
            if let Some(PVal::Str(m)) = dget(cdict, "mode") {
                if m == "curve" {
                    need_temps = true;
                    break;
                }
            }
        }
    }
    let _ = need_temps;

    let temps: PVal = if truthy(temps_arg) {
        temps_arg.clone()
    } else {
        PVal::Dict(Vec::new())
    };

    let water_alarm = truthy(water_alarm_arg);
    let mut water_used = false;
    if let Some(chs) = channels {
        for (_, c) in chs {
            let cdict = expect_dict(c)?;
            let is_curve = matches!(dget(cdict, "mode"), Some(PVal::Str(m)) if m == "curve");
            let is_water = matches!(dget(cdict, "source"), Some(PVal::Str(m)) if m == "water");
            if is_curve && is_water {
                water_used = true;
                break;
            }
        }
    }

    let mut logs: Vec<String> = Vec::new();
    if water_used {
        let td = match &temps {
            PVal::Dict(d) => d,
            _ => return Err(attr_err("object has no attribute 'get'")),
        };
        let present = !matches!(dget(td, "water"), None | Some(PVal::None));
        if water_seen.is_none() {
            water_seen = Some(present);
            if !present {
                logs.push("Fan main: chưa có nhiệt độ nước – dùng mức an toàn cho quạt theo nước.".to_string());
            }
        } else if Some(present) != water_seen {
            water_seen = Some(present);
            if present {
                logs.push("Fan main: đã có lại nhiệt độ nước.".to_string());
            } else {
                logs.push("Fan main: mất nhiệt độ nước – giữ mức cũ / 50%.".to_string());
            }
        }
    } else {
        water_seen = None;
    }

    let force = force_state;
    force_state = false;
    let periodic = (t0 - last_write) > 30.0;
    let mut targets: Vec<(String, (i64, Option<f64>))> = Vec::new();
    let mut cmds: Vec<PVal> = Vec::new();
    let mut wrote_any = false;

    if let PVal::List(snap_list) = snap {
        for item in snap_list {
            let idict = expect_dict(item)?;
            let idx = to_int(dget(idict, "idx").unwrap_or(&PVal::None))?;
            let cid_val = dget(idict, "id").cloned().unwrap_or(PVal::None);
            let cid = py_str(&cid_val);
            let has_ctrl = truthy(dget(idict, "has_ctrl").unwrap_or(&PVal::Bool(false)));
            if !has_ctrl || identifying.contains(&idx) {
                continue;
            }
            let c_opt: Option<&PVal> = match channels {
                None => None,
                Some(chs) => match &cid_val {
                    PVal::Str(key) => dget(chs, key),
                    _ => None,
                },
            };
            let c = match c_opt {
                Some(cv) if truthy(cv) => cv,
                _ => continue,
            };
            let cd = expect_dict(c)?;
            let mode = dget(cd, "mode")
                .cloned()
                .unwrap_or(PVal::Str("bios".to_string()));
            let is_bios = matches!(&mode, PVal::Str(s) if s == "bios");
            let is_fixed = matches!(&mode, PVal::Str(s) if s == "fixed");
            let pump = truthy(dget(cd, "pump").unwrap_or(&PVal::None));
            let floor = if pump {
                let mv = dget(cd, "min_pct")
                    .cloned()
                    .unwrap_or(PVal::Int(PUMP_MIN_DEFAULT));
                to_int(&mv)?
            } else {
                0
            };

            if is_bios {
                if last_sent.contains_key(&idx) || touched.contains(&idx) {
                    cmds.push(PVal::List(vec![
                        PVal::Str("set_bios".to_string()),
                        PVal::Int(idx),
                    ]));
                    touched.remove(&idx);
                    last_sent.remove(&idx);
                    eff_temp.remove(&idx);
                }
                continue;
            }

            let target: i64;
            if is_fixed {
                let fv = dget(cd, "fixed").cloned().unwrap_or(PVal::Int(50));
                target = py_clamped_int_round(&fv, floor, 100)?;
                targets_set(&mut targets, &cid, (target, None));
            } else {
                let src = dget(cd, "source")
                    .cloned()
                    .unwrap_or(PVal::Str("cpu".to_string()));
                let raw_t = pick_temp_f64(&src, &temps)?;
                let pts = dget(cd, "points")
                    .cloned()
                    .unwrap_or_else(default_points_p);
                let hyst = {
                    let hv = dget(cd, "hyst").cloned().unwrap_or(PVal::Float(3.0));
                    let v = to_float(&hv)?;
                    if v > 0.5 { v } else { 0.5 }
                };
                if raw_t.is_none() {
                    target = last_sent.get(&idx).copied().unwrap_or(floor.max(50));
                    targets_set(&mut targets, &cid, (target, None));
                } else if matches!(&src, PVal::Str(s) if s == "water") && water_alarm {
                    let raw = raw_t.unwrap();
                    eff_temp.insert(idx, raw);
                    target = 100;
                    targets_set(&mut targets, &cid, (target, Some(raw)));
                } else {
                    let raw = raw_t.unwrap();
                    let prev_t = eff_temp.get(&idx).copied();
                    let max_t: f64 = if truthy(&pts) {
                        match &pts {
                            PVal::List(l) if !l.is_empty() => {
                                let lastp = &l[l.len() - 1];
                                match lastp {
                                    PVal::List(p) if !p.is_empty() => to_float(&p[0])?,
                                    _ => return Err(ty("bad max_t")),
                                }
                            }
                            _ => return Err(ty("bad max_t")),
                        }
                    } else {
                        85.0
                    };
                    let eff_t: f64 = if prev_t.is_none() || force || raw >= max_t {
                        raw
                    } else {
                        let pt = prev_t.unwrap();
                        if raw > pt + hyst * 0.5 {
                            raw
                        } else if raw < pt - hyst {
                            raw
                        } else {
                            pt
                        }
                    };
                    eff_temp.insert(idx, eff_t);
                    let r = eval_curve_p(&pts, &PVal::Float(eff_t), &PVal::Int(floor))?;
                    target = match r {
                        PVal::Int(v) => v,
                        _ => return Err(ty("eval_curve result")),
                    };
                    targets_set(&mut targets, &cid, (target, Some(raw)));
                }
            }

            let last = last_sent.get(&idx).copied();
            let pwm_v = dget(idict, "pwm")
                .cloned()
                .unwrap_or(PVal::Int(target));
            let pwm_f = to_float(&pwm_v)?;
            let hw_drift = ((target as f64) - pwm_f).abs() >= 3.0;
            let need_write = last.is_none()
                || (target - last.unwrap()).abs() >= 1
                || hw_drift
                || force
                || periodic;
            if need_write {
                cmds.push(PVal::List(vec![
                    PVal::Str("set_pwm".to_string()),
                    PVal::Int(idx),
                    PVal::Int(target),
                ]));
                touched.insert(idx);
                last_sent.insert(idx, target);
                wrote_any = true;
            }
        }
    }

    if wrote_any {
        last_write = t0;
    }

    let ls_out: Vec<(String, PVal)> = last_sent
        .iter()
        .map(|(k, v)| (k.to_string(), PVal::Int(*v)))
        .collect();
    let et_out: Vec<(String, PVal)> = eff_temp
        .iter()
        .map(|(k, v)| (k.to_string(), PVal::Float(*v)))
        .collect();
    let ident_out: Vec<PVal> = identifying.iter().map(|i| PVal::Int(*i)).collect();
    let touch_out: Vec<PVal> = touched.iter().map(|i| PVal::Int(*i)).collect();
    let water_out = match water_seen {
        Some(b) => PVal::Bool(b),
        None => PVal::None,
    };
    let state_out = PVal::Dict(vec![
        ("last_sent".to_string(), PVal::Dict(ls_out)),
        ("eff_temp".to_string(), PVal::Dict(et_out)),
        ("last_write".to_string(), PVal::Float(last_write)),
        ("water_seen".to_string(), water_out),
        ("force".to_string(), PVal::Bool(force_state)),
        ("identifying".to_string(), PVal::List(ident_out)),
        ("touched".to_string(), PVal::List(touch_out)),
    ]);
    let tgt_out: Vec<(String, PVal)> = targets
        .into_iter()
        .map(|(k, (t, raw))| {
            let raw_v = match raw {
                Some(f) => PVal::Float(f),
                None => PVal::None,
            };
            (k, PVal::List(vec![PVal::Int(t), raw_v]))
        })
        .collect();
    let logs_out: Vec<PVal> = logs.into_iter().map(PVal::Str).collect();
    Ok(PVal::Dict(vec![
        ("cmds".to_string(), PVal::List(cmds)),
        ("targets".to_string(), PVal::Dict(tgt_out)),
        ("state".to_string(), state_out),
        ("logs".to_string(), PVal::List(logs_out)),
    ]))
}

// ---------------------------------------------------------------- API public

pub fn default_channel(idx: &Value) -> Result<Value, Error> {
    let v = decode(idx);
    Ok(encode(&default_channel_p(&v)?))
}

pub fn _norm_points(pts: &Value, min_pct: &Value) -> Result<Value, Error> {
    let p = decode(pts);
    let m = decode(min_pct);
    Ok(encode(&norm_points_p(&p, &m)?))
}

pub fn fill_cfg(cfg: &mut Value, count: &Value) -> Result<Value, Error> {
    let mut cfg_p = decode(cfg);
    let count_p = decode(count);
    let out = fill_cfg_p(&mut cfg_p, &count_p)?;
    *cfg = encode(&cfg_p);
    Ok(encode(&out))
}

pub fn channel_name(cid: &Value, ch_cfg: &Value) -> Result<Value, Error> {
    let c = decode(cid);
    let cfg = decode(ch_cfg);
    Ok(encode(&channel_name_p(&c, &cfg)?))
}

pub fn eval_curve(points: &Value, temp: &Value, pump_floor: &Value) -> Result<Value, Error> {
    let p = decode(points);
    let t = decode(temp);
    let f = decode(pump_floor);
    Ok(encode(&eval_curve_p(&p, &t, &f)?))
}

pub fn pick_temp(source: &Value, temps: &Value) -> Result<Value, Error> {
    let s = decode(source);
    let t = decode(temps);
    let r = pick_temp_f64(&s, &t)?;
    Ok(match r {
        Some(f) => encode(&PVal::Float(f)),
        None => Value::Null,
    })
}

pub fn active_controlled(fcfg: &Value) -> Result<Value, Error> {
    let f = decode(fcfg);
    Ok(encode(&active_controlled_p(&f)?))
}

pub fn step(
    cfg: &Value,
    snap: &Value,
    temps: &Value,
    water_alarm: &Value,
    now: &Value,
    state: &Value,
) -> Result<Value, Error> {
    let c = decode(cfg);
    let sn = decode(snap);
    let tp = decode(temps);
    let wa = decode(water_alarm);
    let nw = decode(now);
    let st = decode(state);
    Ok(encode(&step_p(&c, &sn, &tp, &wa, &nw, &st)?))
}

fn check_len(args: &[Value], min: usize, max: usize) -> Result<(), Error> {
    if args.len() < min {
        return Err(ty("missing required positional argument"));
    }
    if args.len() > max {
        return Err(ty("too many positional arguments"));
    }
    Ok(())
}

pub fn eval(name: &str, args: &mut [Value]) -> Result<Value, Error> {
    match name {
        "default_channel" => {
            check_len(args, 1, 1)?;
            default_channel(&args[0])
        }
        "_norm_points" => {
            check_len(args, 1, 2)?;
            let mp = args.get(1).cloned().unwrap_or(Value::from(0));
            _norm_points(&args[0], &mp)
        }
        "fill_cfg" => {
            check_len(args, 1, 2)?;
            let count = args.get(1).cloned().unwrap_or(Value::from(7));
            fill_cfg(&mut args[0], &count)
        }
        "channel_name" => {
            check_len(args, 2, 2)?;
            channel_name(&args[0], &args[1])
        }
        "eval_curve" => {
            check_len(args, 2, 3)?;
            let pump = args.get(2).cloned().unwrap_or(Value::from(0));
            eval_curve(&args[0], &args[1], &pump)
        }
        "pick_temp" => {
            check_len(args, 2, 2)?;
            pick_temp(&args[0], &args[1])
        }
        "active_controlled" => {
            check_len(args, 1, 1)?;
            active_controlled(&args[0])
        }
        "step" => {
            check_len(args, 6, 6)?;
            let a0 = args[0].clone();
            let a1 = args[1].clone();
            let a2 = args[2].clone();
            let a3 = args[3].clone();
            let a4 = args[4].clone();
            let a5 = args[5].clone();
            step(&a0, &a1, &a2, &a3, &a4, &a5)
        }
        _ => Err(Error::new(
            "AttributeError",
            format!("module 'fan' has no attribute '{name}'"),
        )),
    }
}
