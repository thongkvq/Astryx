//! Kiem thu buoc gop cam bien (`sensor_merge`):
//! - parity voi `parity/sensor_merge.jsonl` (ghi bang `parity/record_sensor_merge.py`);
//! - hoi quy qua `Controller` voi nguon gia tra du lieu tho nhu may that.

use astryx::api::Backend;
use astryx::backend::sensor_merge::{self, SensorConfig};
use astryx::backend::source::LiveSource;
use astryx::backend::{Controller, ControllerOptions};
use serde_json::{json, Value};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

fn strict_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            if x.is_f64() != y.is_f64() {
                return false;
            }
            if x.is_f64() {
                x.as_f64().unwrap_or(0.0).to_bits() == y.as_f64().unwrap_or(0.0).to_bits()
            } else {
                x == y
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| strict_eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y.iter())
                    .all(|((ka, va), (kb, vb))| ka == kb && strict_eq(va, vb))
        }
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Null, Value::Null) => true,
        _ => false,
    }
}

fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 300 {
        format!("{}...", &s[..300])
    } else {
        s
    }
}

fn cfg_from_raw(raw: &Value) -> SensorConfig {
    let mut cfg = SensorConfig::default();
    cfg.source = raw.get("source").cloned().unwrap_or(Value::Null);
    cfg.water_source = raw.get("water_source").cloned().unwrap_or(Value::Null);
    cfg
}

#[test]
fn parity_sensor_merge() {
    let path = env::var("ASTRYX_PARITY_SENSOR_MERGE").unwrap_or_else(|_| {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../parity/sensor_merge.jsonl"
        )
        .to_string()
    });
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("doc {path}: {e}"));
    let mut total = 0usize;
    let mut failed = 0usize;
    let mut details = Vec::new();
    for (lineno, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let case: Value =
            serde_json::from_str(line).unwrap_or_else(|e| panic!("dong {}: {e}", lineno + 1));
        total += 1;
        let raw = case["args"]
            .as_array()
            .and_then(|a| a.first())
            .cloned()
            .unwrap_or(Value::Null);
        let cfg = cfg_from_raw(&raw);
        let res = sensor_merge::merge(&raw, &cfg);
        let want_err = case.get("err").and_then(Value::as_str);
        let mut bad: Option<String> = None;
        match (&res, want_err) {
            (Err(kind), Some(want)) => {
                if kind != want {
                    bad = Some(format!("loai loi {kind} != {want}"));
                }
            }
            (Err(kind), None) => {
                bad = Some(format!("loi {kind} nhung mong doi {}", short(&case["out"])));
            }
            (Ok(actual), Some(want)) => {
                bad = Some(format!("ra {} nhung mong doi loi {want}", short(actual)));
            }
            (Ok(actual), None) => {
                if !strict_eq(actual, &case["out"]) {
                    bad = Some(format!(
                        "ra {} != mong doi {}",
                        short(actual),
                        short(&case["out"])
                    ));
                }
            }
        }
        if let Some(msg) = bad {
            failed += 1;
            if details.len() < 20 {
                details.push(format!(
                    "dong {}: {msg}\n  args={}",
                    lineno + 1,
                    short(&raw)
                ));
            }
        }
    }
    if failed > 0 {
        panic!(
            "parity_sensor_merge: {failed}/{total} ca sai (file {path})\n{}",
            details.join("\n")
        );
    }
    assert!(total >= 60, "can it nhat 60 ca, co {total} trong {path}");
}

#[test]
fn water_source_lay_tu_cau_hinh_da_ap_dung() {
    let cfg = json!({
        "live": {"source": "lhm", "cpu_interval": 2.0, "ram_interval": 20.0},
        "water": {"source": "nhap-chua-ap-dung"}
    });
    let applied = json!({"water": {"source": "[Tự đọc] T_Sensor"}});
    let c = sensor_merge::config_from_cfg(&cfg, &applied);
    assert_eq!(c.source, json!("lhm"));
    assert_eq!(c.cpu_interval, 2.0);
    assert_eq!(c.ram_interval, 20.0);
    assert_eq!(c.water_source, json!("[Tự đọc] T_Sensor"));

    // Thieu/ap dung rong -> "auto".
    let c2 = sensor_merge::config_from_cfg(&cfg, &json!({"water": {}}));
    assert_eq!(c2.water_source, json!("auto"));
    // Thieu live.source -> "lhm" nhu _get_hub cua Python.
    let c3 = sensor_merge::config_from_cfg(&json!({}), &json!({}));
    assert_eq!(c3.source, json!("lhm"));
    assert_eq!(c3.water_source, json!("auto"));
}

// ------------------------------------------------------- hoi quy Controller

fn temp_dir(name: &str) -> PathBuf {
    let uniq = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let p = env::temp_dir().join(format!(
        "astryx_sensor_merge_{name}_{}_{}",
        std::process::id(),
        uniq
    ));
    let _ = fs::create_dir_all(&p);
    p
}

/// Nguon gia tra du lieu THO (dong sidecar + dong registry), nhu WinSource tren may that.
struct RawFake {
    parts: Value,
    now: Mutex<f64>,
    mono: Mutex<f64>,
    fps: Mutex<Option<f64>>,
    ready: AtomicBool,
}

impl RawFake {
    fn new(parts: Value) -> Self {
        Self {
            parts,
            now: Mutex::new(1_000.0),
            mono: Mutex::new(1_000.0),
            fps: Mutex::new(None),
            ready: AtomicBool::new(true),
        }
    }
}

impl LiveSource for RawFake {
    fn read_sensor_parts(&self, _cfg: &SensorConfig) -> Value {
        self.parts.clone()
    }
    fn sensors_ready(&self) -> bool {
        self.ready.load(Ordering::SeqCst)
    }
    fn now(&self) -> f64 {
        *self.now.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn mono(&self) -> f64 {
        *self.mono.lock().unwrap_or_else(|p| p.into_inner())
    }
    fn fps_current(&self) -> Option<f64> {
        *self.fps.lock().unwrap_or_else(|p| p.into_inner())
    }
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

#[test]
fn controller_poll_ui_state_water_info_co_nhiet_cpu_ram_nuoc() {
    // Nhu may that: sidecar chi tra dong tho CPU Tctl 45,1 va hai thanh RAM 40,75;
    // T_Sensor (nhiet nuoc) nam o registry HWiNFO VSB.
    let parts = json!({
        "ps": null,
        "nv": null,
        "hw": null,
        "reg": [
            {"index": 0, "sensor": "Nuvoton", "label": "T_Sensor", "value": "35.0 °C", "value_raw": null},
            {"index": 1, "sensor": "ASUS", "label": "CPU Fan", "value": "900 RPM", "value_raw": null}
        ],
        "lhm": {
            "CPU / Core (Tctl/Tdie)": [45.1, "°C"],
            "CPU / Load": [20.0, "%"],
            "CPU / Clock": [4500.0, "MHz"],
            "CPU / Package Power": [80.0, "W"],
            "RAM / DIMM 0": [40.75, "°C"],
            "RAM / DIMM 1": [40.75, "°C"]
        },
        "leak": null,
        "d5": null,
        "fps": null
    });
    let source = Arc::new(RawFake::new(parts));
    let data_dir = temp_dir("ctrl");
    let mut opts = ControllerOptions::new(repo_root(), &data_dir);
    opts.legacy_config = None;
    opts.log_file = None;
    opts.version = "1.2.3".to_string();
    let ctrl = Controller::with_source(opts, source.clone())
        .unwrap_or_else(|e| panic!("khong tao duoc controller: {e}"));

    // Vong doc cam bien nen; live.source mac dinh la "lhm".
    ctrl.tick_sensors();
    let poll = ctrl.call("poll", &[]).expect("poll");
    assert_eq!(poll["cpu_temp"], json!(45.1), "poll phai co nhiet CPU: {poll}");
    assert_eq!(poll["ram_temp"], json!(40.8), "poll phai co nhiet RAM: {poll}");
    assert_eq!(
        poll["water"]["temp"],
        json!(35.0),
        "poll phai co nhiet nuoc tu T_Sensor registry: {poll}"
    );
    assert_eq!(poll["cpu_clock"], json!(4500));
    assert_eq!(poll["cpu_power"], json!(80));

    // Mo tab RAM (ui_state) khong duoc lam mat so lieu da gop.
    let st = ctrl.call("ui_state", &[json!("mb"), json!("ram")]).expect("ui_state");
    assert_eq!(st["ok"], json!(true));
    let poll2 = ctrl.call("poll", &[]).expect("poll 2");
    assert_eq!(poll2["cpu_temp"], json!(45.1));
    assert_eq!(poll2["ram_temp"], json!(40.8));
    assert_eq!(poll2["water"]["temp"], json!(35.0));

    // water_info dung cung ket qua gop: nhiet T_Sensor trong registry.
    let info = ctrl.call("water_info", &[]).expect("water_info");
    assert_eq!(info["ok"], json!(true));
    assert_eq!(info["temp"], json!(35.0));
    assert_eq!(info["source"], json!("auto"));
    assert_eq!(info["temp_key"], json!("[HWiNFO-REG] Nuvoton / T_Sensor"));
    assert_eq!(info["hwinfo"], json!(true));
    let sources = info["temp_sources"].as_array().cloned().unwrap_or_default();
    assert!(
        sources
            .iter()
            .any(|s| s["key"] == json!("[HWiNFO-REG] Nuvoton / T_Sensor")),
        "temp_sources phai co T_Sensor: {sources:?}"
    );

    // turzx_sources cung lay tu ban do cam bien da gop.
    let ts = ctrl.call("turzx_sources", &[]).expect("turzx_sources");
    let arr = ts.as_array().cloned().unwrap_or_default();
    let value_of = |key: &str| -> Option<Value> {
        arr.iter()
            .find(|s| s.get("key") == Some(&json!(key)))
            .and_then(|s| s.get("value"))
            .cloned()
    };
    assert_eq!(value_of("cpu_temp"), Some(json!(45.1)), "turzx_sources: {arr:?}");
    assert_eq!(value_of("ram_temp"), Some(json!(40.75)), "turzx_sources: {arr:?}");
    assert_eq!(value_of("water_temp"), Some(json!(35.0)), "turzx_sources: {arr:?}");

    let _ = fs::remove_dir_all(&data_dir);
}
