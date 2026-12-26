//! Dung du lieu vao va goi `SensorHub.read` cua core (giong `rog_lcd.SensorHub.read`).
//!
//! Phan thuan, test duoc tren Linux: nhan "so lieu tho" cua cac nguon (sidecar, HWiNFO
//! shared memory, registry VSB, psutil/NVML, Aqua, FPS) roi:
//! - giai ma HWiNFO shared memory bang `astryx_core::hwinfo::decode_shared`;
//! - gop dong registry bang `astryx_core::hwinfo::rows_to_dict`;
//! - tinh BasicSensors.read bang `hub::eval("BasicSensors.read", ...)`;
//! - tinh `lhm_virtual` theo `sensor_lhm.virtual`;
//! - goi `hub::eval("SensorHub.read", ...)`.
//! Phan Windows chi can doc so lieu tho (`read_sensor_parts`).

use astryx_core::{hwinfo, hub};
use serde_json::{Map, Value};

/// Tham so doc cam bien lay tu cau hinh (giong `SensorHub(...)` cua Python).
#[derive(Clone, Debug)]
pub struct SensorConfig {
    /// `live.source` tho: "lhm" (mac dinh), "auto", "basic", "hwinfo" hoac gia tri khac.
    pub source: Value,
    pub cpu_interval: f64,
    pub ram_interval: f64,
    /// `water.source` tu cau hinh DA AP DUNG; mac dinh "auto".
    pub water_source: Value,
}

impl Default for SensorConfig {
    fn default() -> Self {
        Self {
            source: Value::String("auto".to_string()),
            cpu_interval: 1.0,
            ram_interval: 10.0,
            water_source: Value::String("auto".to_string()),
        }
    }
}

/// Giong `((applied.get("water") or {}).get("source")) or "auto"` (astryx_api._get_hub).
pub fn water_source_of(applied: &Value) -> Value {
    let v = applied
        .get("water")
        .and_then(|w| w.get("source"))
        .cloned()
        .unwrap_or(Value::Null);
    if truthy(&v) {
        v
    } else {
        Value::String("auto".to_string())
    }
}

/// Lay `SensorConfig` tu cau hinh dang chay (`cfg`) va da ap dung (`applied`).
pub fn config_from_cfg(cfg: &Value, applied: &Value) -> SensorConfig {
    let lv = cfg.get("live");
    let source = match lv.and_then(|l| l.get("source")) {
        Some(v) => v.clone(),
        None => Value::String("lhm".to_string()),
    };
    let cpu_interval = lv
        .and_then(|l| l.get("cpu_interval"))
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .unwrap_or(1.0);
    let ram_interval = lv
        .and_then(|l| l.get("ram_interval"))
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .unwrap_or(10.0);
    SensorConfig {
        source,
        cpu_interval,
        ram_interval,
        water_source: water_source_of(applied),
    }
}

fn truthy(v: &Value) -> bool {
    if let Some(f) = marker(v) {
        return f != 0.0;
    }
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|x| x != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn marker(v: &Value) -> Option<f64> {
    if let Value::Object(m) = v {
        if m.len() == 1 {
            if let Some(Value::String(t)) = m.get("$f") {
                return match t.as_str() {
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

fn decode_hex(s: &str) -> Vec<u8> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let digit = |b: u8| -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    };
    let mut i = 0usize;
    while i + 1 < bytes.len() {
        match (digit(bytes[i]), digit(bytes[i + 1])) {
            (Some(hi), Some(lo)) => out.push((hi << 4) | lo),
            _ => break,
        }
        i += 2;
    }
    out
}

fn bytes_from_raw(v: &Value) -> Option<Vec<u8>> {
    if let Value::Object(m) = v {
        if let Some(Value::String(h)) = m.get("$b") {
            return Some(decode_hex(h));
        }
    }
    None
}

/// Bo phan tho rong (nguon khong co cam bien).
pub fn empty_parts() -> Value {
    let mut m = Map::new();
    m.insert("ps".to_string(), Value::Null);
    m.insert("nv".to_string(), Value::Null);
    m.insert("hw".to_string(), Value::Null);
    m.insert("reg".to_string(), Value::Null);
    m.insert("lhm".to_string(), Value::Null);
    m.insert("leak".to_string(), Value::Null);
    m.insert("d5".to_string(), Value::Null);
    m.insert("fps".to_string(), Value::Null);
    Value::Object(m)
}

/// Giong dieu kien `0 < v[0] < 150` cua `sensor_lhm.virtual` (kem loi Python).
fn py_temp_in_range(first: &Value) -> Result<Option<f64>, String> {
    let x = match first {
        Value::Bool(b) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        Value::Number(n) => match n.as_f64() {
            Some(f) => f,
            None => return Err("TypeError".to_string()),
        },
        Value::Object(_) => match marker(first) {
            Some(f) => f,
            None => return Err("TypeError".to_string()),
        },
        _ => return Err("TypeError".to_string()),
    };
    if 0.0 < x && x < 150.0 {
        Ok(Some(x))
    } else {
        Ok(None)
    }
}

/// Giong `sensor_lhm.virtual`: tra `(gia tri[0], co trong khoang)`, hoac loi Python
/// khi `v[1]`/`v[0]` khong truy cap duoc.
fn py_ram_temp(v: &Value) -> Result<Option<f64>, String> {
    match v {
        Value::Array(a) => {
            if a.len() < 2 {
                return Err("IndexError".to_string());
            }
            if a[1].as_str() != Some("\u{00B0}C") {
                return Ok(None);
            }
            py_temp_in_range(&a[0])
        }
        Value::String(s) => {
            if s.chars().count() < 2 {
                return Err("IndexError".to_string());
            }
            Ok(None)
        }
        Value::Object(o) => {
            if marker(v).is_some() {
                return Err("TypeError".to_string());
            }
            let second = match o.get("1") {
                Some(v) => v,
                None => return Err("KeyError".to_string()),
            };
            if second.as_str() != Some("\u{00B0}C") {
                return Ok(None);
            }
            let first = match o.get("0") {
                Some(v) => v,
                None => return Err("KeyError".to_string()),
            };
            py_temp_in_range(first)
        }
        _ => Err("TypeError".to_string()),
    }
}

/// Dung `lhm_virtual` y nhu `sensor_lhm.virtual(vals)`.
fn lhm_virtual(raw_lhm: &Value) -> Result<Value, String> {
    let obj = raw_lhm
        .as_object()
        .ok_or_else(|| "AttributeError".to_string())?;
    let mut out = Map::new();
    for want in [
        "CPU / Core (Tctl/Tdie)",
        "CPU / Core (Tctl)",
        "CPU / CCDs Max (Tdie)",
    ] {
        if let Some(v) = obj.get(want) {
            out.insert("cpu".to_string(), v.clone());
            break;
        }
    }
    let mut best: Option<(f64, Value)> = None;
    for (k, v) in obj {
        if !k.starts_with("RAM / ") {
            continue;
        }
        if let Some(x) = py_ram_temp(v)? {
            let better = match &best {
                Some((b, _)) => x > *b,
                None => true,
            };
            if better {
                best = Some((x, v.clone()));
            }
        }
    }
    if let Some((_, v)) = best {
        out.insert("ram".to_string(), v);
    }
    Ok(Value::Object(out))
}

fn basic_read(raw: &Value) -> Result<Value, String> {
    let mut arg = Map::new();
    arg.insert(
        "ps".to_string(),
        raw.get("ps").cloned().unwrap_or(Value::Null),
    );
    arg.insert(
        "nv".to_string(),
        raw.get("nv").cloned().unwrap_or(Value::Null),
    );
    let mut args = vec![Value::Object(arg)];
    hub::eval("BasicSensors.read", &mut args).map_err(|e| e.kind.to_string())
}

fn hw_read(raw_hw: &Value) -> Result<Value, String> {
    if raw_hw.is_null() {
        return Ok(Value::Object(Map::new()));
    }
    if let Some(bytes) = bytes_from_raw(raw_hw) {
        let mut ok = false;
        return Ok(hwinfo::decode_shared(&bytes, &mut ok));
    }
    if raw_hw.is_object() {
        // Cho phep truyen thang dict da giai ma (tien cho test).
        return Ok(raw_hw.clone());
    }
    Err("AttributeError".to_string())
}

fn reg_read(raw_reg: &Value) -> Value {
    match raw_reg {
        Value::Array(_) => hwinfo::rows_to_dict(raw_reg),
        Value::Object(_) => raw_reg.clone(),
        _ => Value::Object(Map::new()),
    }
}

/// Dung object dau vao cho `hub::eval("SensorHub.read", ...)` (giong `SensorHub.read`).
pub fn build_input(raw: &Value, cfg: &SensorConfig) -> Result<Value, String> {
    let src = cfg.source.as_str().unwrap_or("");
    let use_basic = matches!(src, "auto" | "basic");
    let use_hw = matches!(src, "auto" | "hwinfo");
    let use_lhm = matches!(src, "auto" | "lhm");

    let mut input = Map::new();

    if use_basic {
        input.insert("basic".to_string(), basic_read(raw)?);
    }

    let hw_map = if use_hw {
        let raw_hw = raw.get("hw").cloned().unwrap_or(Value::Null);
        let map = hw_read(&raw_hw)?;
        input.insert("hw".to_string(), map.clone());
        map
    } else {
        Value::Object(Map::new())
    };

    // Python: `if not hw:` -> doc registry VSB.
    let hw_empty = hw_map.as_object().map(|m| m.is_empty()).unwrap_or(true);
    if hw_empty {
        let raw_reg = raw.get("reg").cloned().unwrap_or(Value::Null);
        let reg = reg_read(&raw_reg);
        let non_empty = reg.as_object().map(|m| !m.is_empty()).unwrap_or(false);
        if non_empty {
            input.insert("reg".to_string(), reg);
        }
    }

    if use_lhm {
        let raw_lhm = raw.get("lhm").cloned().unwrap_or(Value::Null);
        if !raw_lhm.is_null() {
            if !raw_lhm.is_object() {
                return Err("AttributeError".to_string());
            }
            let vm = lhm_virtual(&raw_lhm)?;
            input.insert("lhm".to_string(), raw_lhm);
            input.insert("lhm_virtual".to_string(), vm);
        }
    }

    for key in ["leak", "d5"] {
        let v = raw.get(key).cloned().unwrap_or(Value::Null);
        if !v.is_null() {
            input.insert(key.to_string(), v);
        }
    }
    input.insert("water_source".to_string(), cfg.water_source.clone());
    input.insert(
        "fps".to_string(),
        raw.get("fps").cloned().unwrap_or(Value::Null),
    );
    Ok(Value::Object(input))
}

/// Gop cam bien: dung dau vao roi goi `SensorHub.read` cua core.
/// Tra ve `Err(kieu loi Python)` neu du lieu vao lam core nem loi.
pub fn merge(raw: &Value, cfg: &SensorConfig) -> Result<Value, String> {
    let input = build_input(raw, cfg)?;
    let mut args = vec![input];
    hub::eval("SensorHub.read", &mut args).map_err(|e| e.kind.to_string())
}
