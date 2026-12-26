//! Test so sanh hanh vi Rust voi mau Python trong parity/hub.jsonl.
//! Moi dong: {"fn": "<module>.<ham>", "args": [...], "out": ...} hoac "err".
//! Ham sua tham so tai cho co them "args_after".

use std::env;
use std::fs;

use astryx_core::{fps, history, hub, hwinfo, sysinfo};
use serde_json::Value;

fn strict_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            if x.is_f64() != y.is_f64() {
                return false;
            }
            if x.is_f64() {
                x.as_f64().unwrap().to_bits() == y.as_f64().unwrap().to_bits()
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

fn call(module: &str, name: &str, args: &mut [Value]) -> Result<Value, &'static str> {
    match module {
        "sysinfo" => sysinfo::eval(name, args).map_err(|e| e.kind),
        "hwinfo" => hwinfo::eval(name, args).map_err(|e| e.kind),
        "hub" => hub::eval(name, args).map_err(|e| e.kind),
        "fps" => fps::eval(name, args).map_err(|e| e.kind),
        "history" => history::eval(name, args).map_err(|e| e.kind),
        _ => Err("UnknownModule"),
    }
}

#[test]
fn parity_hub() {
    let path = env::var("ASTRYX_PARITY_HUB").unwrap_or_else(|_| {
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../parity/hub.jsonl").to_string()
    });
    let filter = env::var("ASTRYX_PARITY_FN").ok();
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
        let full = case["fn"]
            .as_str()
            .unwrap_or_else(|| panic!("dong {}: thieu fn", lineno + 1));
        if let Some(f) = &filter {
            if !full.starts_with(f.as_str()) {
                continue;
            }
        }
        total += 1;
        let (module, name) = full.split_once('.').unwrap_or_else(|| panic!("fn la {full}"));
        let mut args: Vec<Value> = case["args"].as_array().cloned().unwrap_or_default();
        let want_err = case.get("err").and_then(|v| v.as_str());
        let res = call(module, name, &mut args);
        let mut bad: Option<String> = None;
        match (&res, want_err) {
            (Err(kind), Some(want)) => {
                if *kind != want {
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
        if bad.is_none() {
            if let Some(want_after) = case.get("args_after") {
                let got = Value::Array(args.clone());
                if !strict_eq(&got, want_after) {
                    bad = Some(format!(
                        "args_after {} != mong doi {}",
                        short(&got),
                        short(want_after)
                    ));
                }
            }
        }
        if let Some(msg) = bad {
            failed += 1;
            if details.len() < 40 {
                details.push(format!(
                    "dong {} {full}: {msg}\n  args={}",
                    lineno + 1,
                    short(&Value::Array(case["args"].as_array().cloned().unwrap_or_default()))
                ));
            }
        }
    }
    if failed > 0 {
        panic!(
            "parity_hub: {failed}/{total} ca sai (file {path})\n{}",
            details.join("\n")
        );
    }
    assert!(total > 0, "khong co ca nao trong {path}");
}
