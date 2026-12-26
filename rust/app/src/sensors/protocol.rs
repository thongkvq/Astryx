//! Doc/ghi tung dong JSON cua giao thuc `AstryxSensors` (xem `rust/helper/PROTOCOL.md`).
//! Phien ban giao thuc hien tai: 1.

use serde_json::{json, Value};
use std::collections::BTreeMap;

use super::{DriveRecord, FanChannel, SensorValue, SuperioSnapshot};

pub const PROTOCOL_VERSION: u32 = 1;

/// Mot su kien hoac cau tra loi doc duoc tu mot dong stdout.
#[derive(Debug)]
pub enum Incoming {
    Ready {
        ok: bool,
        error: Option<String>,
    },
    State(WireState),
    Response {
        /// Id so (neu co) de ghep voi `SensorHandle::request` dang cho.
        id: Option<u64>,
        ok: bool,
        error: Option<String>,
        /// Toan bo dong JSON phan hoi (gom `id`, `ok`, cac truong du lieu).
        value: Value,
    },
    /// Su kien la (phien ban moi) hoac dong khong co `event`/`id`: bo qua, khong tinh la dong hong.
    Ignored,
}

#[derive(Clone, Debug, Default)]
pub struct WireRam {
    pub ago: Option<f64>,
    pub ms: f64,
    pub interval: f64,
    pub active: bool,
}

#[derive(Clone, Debug, Default)]
pub struct WireStorage {
    pub drives: Vec<DriveRecord>,
    pub age: Option<f64>,
    pub read_ms: f64,
    pub on: bool,
}

#[derive(Clone, Debug, Default)]
pub struct WireSeq {
    pub cpu: u64,
    pub ram: u64,
    pub storage: u64,
}

#[derive(Clone, Debug)]
pub struct WireState {
    pub ready: bool,
    pub error: Option<String>,
    pub values: BTreeMap<String, SensorValue>,
    pub ram: WireRam,
    pub storage: WireStorage,
    pub superio: SuperioSnapshot,
    pub seq: WireSeq,
}

// ---------------------------------------------------------------- lenh gui di

/// Gui `set` voi `ram_active`, `storage_interval` va chu ky doc hien tai (sau khoi dong lai).
pub fn cmd_set(
    ram_active: bool,
    storage_interval: f64,
    cpu_interval: f64,
    ram_interval: f64,
) -> String {
    json!({
        "cmd": "set",
        "ram_active": ram_active,
        "storage_interval": storage_interval,
        "cpu_interval": cpu_interval,
        "ram_interval": ram_interval,
    })
    .to_string()
}

pub fn cmd_set_ram_active(id: u64, on: bool) -> String {
    json!({"id": id, "cmd": "set", "ram_active": on}).to_string()
}

pub fn cmd_set_storage(id: u64, interval: f64) -> String {
    json!({"id": id, "cmd": "set", "storage_interval": interval}).to_string()
}

pub fn cmd_set_intervals(id: u64, cpu_interval: f64, ram_interval: f64) -> String {
    json!({
        "id": id,
        "cmd": "set",
        "cpu_interval": cpu_interval,
        "ram_interval": ram_interval,
    })
    .to_string()
}

pub fn cmd_storage_once(id: u64, timeout: f64) -> String {
    json!({"id": id, "cmd": "storage_once", "timeout": timeout}).to_string()
}

pub fn cmd_reprobe(id: u64) -> String {
    json!({"id": id, "cmd": "reprobe"}).to_string()
}

pub fn cmd_quit() -> String {
    json!({"cmd": "quit"}).to_string()
}

/// Dong lenh yeu cau co `id` so; `cmd` phai la doi tuong JSON.
pub fn cmd_request(mut cmd: Value, id: u64) -> Result<String, String> {
    let obj = cmd
        .as_object_mut()
        .ok_or_else(|| "Lệnh cảm biến phải là một đối tượng JSON".to_string())?;
    obj.insert("id".to_string(), Value::from(id));
    serde_json::to_string(&cmd).map_err(|e| format!("Không mã hoá được lệnh cảm biến: {e}"))
}

// ---------------------------------------------------------------- doc dong

/// Doc mot dong stdout. `Err` = dong hong (phai dem).
pub fn parse_line(line: &str) -> Result<Incoming, String> {
    let value: Value = serde_json::from_str(line).map_err(|e| format!("JSON không hợp lệ: {e}"))?;
    let obj = value
        .as_object()
        .ok_or_else(|| "Dòng không phải đối tượng JSON".to_string())?;

    if let Some(event) = obj.get("event") {
        let name = event
            .as_str()
            .ok_or_else(|| "Trường event không phải chuỗi".to_string())?;
        return match name {
            "ready" => Ok(Incoming::Ready {
                ok: optional_bool(obj, "ok")?.unwrap_or(false),
                error: optional_string(obj, "error")?,
            }),
            "state" => {
                let state = obj
                    .get("state")
                    .ok_or_else(|| "Thiếu trường state".to_string())?;
                Ok(Incoming::State(parse_state(state)?))
            }
            _ => Ok(Incoming::Ignored),
        };
    }

    if obj.contains_key("id") {
        let id = obj.get("id").and_then(Value::as_u64);
        let ok = optional_bool(obj, "ok")?.unwrap_or(false);
        let error = optional_string(obj, "error")?;
        return Ok(Incoming::Response {
            id,
            ok,
            error,
            value,
        });
    }

    Ok(Incoming::Ignored)
}

fn parse_state(value: &Value) -> Result<WireState, String> {
    let obj = value
        .as_object()
        .ok_or_else(|| "state không phải đối tượng".to_string())?;
    let ready = optional_bool(obj, "ready")?.unwrap_or(false);
    let error = optional_string(obj, "error")?;
    let values = parse_values(
        obj.get("values")
            .ok_or_else(|| "Thiếu trường values".to_string())?,
    )?;
    let ram = parse_ram(obj.get("ram"))?;
    let storage = parse_storage(obj.get("storage"))?;
    let superio = parse_superio(obj.get("superio"))?;
    let seq = parse_seq(obj.get("seq"))?;
    Ok(WireState {
        ready,
        error,
        values,
        ram,
        storage,
        superio,
        seq,
    })
}

fn parse_values(value: &Value) -> Result<BTreeMap<String, SensorValue>, String> {
    let obj = value
        .as_object()
        .ok_or_else(|| "values không phải đối tượng".to_string())?;
    let mut out = BTreeMap::new();
    for (key, item) in obj {
        let pair = item
            .as_array()
            .ok_or_else(|| format!("Giá trị của '{key}' không phải mảng"))?;
        if pair.len() != 2 {
            return Err(format!("Giá trị của '{key}' không có đúng 2 phần tử"));
        }
        let unit = pair[1]
            .as_str()
            .ok_or_else(|| format!("Đơn vị của '{key}' không phải chuỗi"))?
            .to_string();
        let number = match &pair[0] {
            Value::Null => continue,
            Value::Number(n) => n
                .as_f64()
                .ok_or_else(|| format!("Số của '{key}' không đọc được"))?,
            _ => return Err(format!("Giá trị của '{key}' không phải số")),
        };
        out.insert(
            key.clone(),
            SensorValue {
                value: number,
                unit,
            },
        );
    }
    Ok(out)
}

fn parse_ram(value: Option<&Value>) -> Result<WireRam, String> {
    let mut out = WireRam {
        interval: 10.0,
        ..WireRam::default()
    };
    let obj = match value {
        None | Some(Value::Null) => return Ok(out),
        Some(Value::Object(obj)) => obj,
        Some(_) => return Err("ram không phải đối tượng".to_string()),
    };
    out.ago = optional_f64(obj, "ago")?;
    out.ms = optional_f64(obj, "ms")?.unwrap_or(0.0);
    out.interval = optional_f64(obj, "interval")?.unwrap_or(10.0);
    out.active = optional_bool(obj, "active")?.unwrap_or(false);
    Ok(out)
}

fn parse_storage(value: Option<&Value>) -> Result<WireStorage, String> {
    let mut out = WireStorage::default();
    let obj = match value {
        None | Some(Value::Null) => return Ok(out),
        Some(Value::Object(obj)) => obj,
        Some(_) => return Err("storage không phải đối tượng".to_string()),
    };
    out.age = optional_f64(obj, "age")?;
    out.read_ms = optional_f64(obj, "read_ms")?.unwrap_or(0.0);
    out.on = optional_bool(obj, "on")?.unwrap_or(false);
    if let Some(drives) = obj.get("drives") {
        let arr = drives
            .as_array()
            .ok_or_else(|| "storage.drives không phải mảng".to_string())?;
        for item in arr {
            out.drives.push(parse_drive(item)?);
        }
    }
    Ok(out)
}

fn parse_drive(value: &Value) -> Result<DriveRecord, String> {
    let obj = value
        .as_object()
        .ok_or_else(|| "phần tử drives không phải đối tượng".to_string())?;
    let idx = optional_f64(obj, "idx")?.unwrap_or(0.0);
    let idx = if idx.is_finite() && idx > 0.0 {
        if idx > u32::MAX as f64 {
            u32::MAX
        } else {
            idx as u32
        }
    } else {
        0
    };
    Ok(DriveRecord {
        id: optional_string(obj, "id")?.unwrap_or_default(),
        name: optional_string(obj, "name")?.unwrap_or_default(),
        idx,
        kind: optional_string(obj, "kind")?.unwrap_or_else(|| "SATA".to_string()),
        temp: optional_f64(obj, "temp")?,
        health: optional_f64(obj, "health")?,
        spare: optional_f64(obj, "spare")?,
        used_pct: optional_f64(obj, "used_pct")?,
        written_gb: optional_f64(obj, "written_gb")?,
        read_gb: optional_f64(obj, "read_gb")?,
        r_bps: optional_f64(obj, "r_bps")?,
        w_bps: optional_f64(obj, "w_bps")?,
        activity: optional_f64(obj, "activity")?,
        max: None,
        hist: None,
    })
}

fn parse_superio(value: Option<&Value>) -> Result<SuperioSnapshot, String> {
    let mut out = SuperioSnapshot::default();
    let obj = match value {
        None | Some(Value::Null) => return Ok(out),
        Some(Value::Object(obj)) => obj,
        Some(_) => return Err("superio không phải đối tượng".to_string()),
    };
    out.mb = optional_string(obj, "mb")?;
    if let Some(channels) = obj.get("channels") {
        let arr = channels
            .as_array()
            .ok_or_else(|| "superio.channels không phải mảng".to_string())?;
        for item in arr {
            out.channels.push(parse_channel(item)?);
        }
    }
    Ok(out)
}

fn parse_channel(value: &Value) -> Result<FanChannel, String> {
    let obj = value
        .as_object()
        .ok_or_else(|| "phần tử channels không phải đối tượng".to_string())?;
    let idx = optional_f64(obj, "idx")?.unwrap_or(0.0);
    let idx = if idx.is_finite() && idx > 0.0 {
        if idx > u32::MAX as f64 {
            u32::MAX
        } else {
            idx as u32
        }
    } else {
        0
    };
    Ok(FanChannel {
        idx,
        name: optional_string(obj, "name")?.unwrap_or_default(),
        rpm: optional_f64(obj, "rpm")?.unwrap_or(0.0),
        pct: optional_f64(obj, "pct")?.unwrap_or(0.0),
    })
}

fn parse_seq(value: Option<&Value>) -> Result<WireSeq, String> {
    let obj = match value {
        None | Some(Value::Null) => return Ok(WireSeq::default()),
        Some(Value::Object(obj)) => obj,
        Some(_) => return Err("seq không phải đối tượng".to_string()),
    };
    Ok(WireSeq {
        cpu: optional_u64(obj, "cpu")?.unwrap_or(0),
        ram: optional_u64(obj, "ram")?.unwrap_or(0),
        storage: optional_u64(obj, "storage")?.unwrap_or(0),
    })
}

fn optional_bool(
    obj: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<Option<bool>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("Trường '{key}' không phải bool")),
    }
}

fn optional_string(
    obj: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<Option<String>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("Trường '{key}' không phải chuỗi")),
    }
}

fn optional_f64(
    obj: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<Option<f64>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => n
            .as_f64()
            .map(Some)
            .ok_or_else(|| format!("Trường '{key}' không đọc được thành số")),
        Some(_) => Err(format!("Trường '{key}' không phải số")),
    }
}

fn optional_u64(
    obj: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<Option<u64>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => match n.as_u64() {
            Some(v) => Ok(Some(v)),
            None => match n.as_f64() {
                Some(v) if v.is_finite() && v >= 0.0 => Ok(Some(v as u64)),
                _ => Err(format!("Trường '{key}' không phải số nguyên không âm")),
            },
        },
        Some(_) => Err(format!("Trường '{key}' không phải số")),
    }
}
