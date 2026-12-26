//! So khop hanh vi Rust voi file mau `parity/dev.jsonl` (Aqua, TURZX, quota).
//! Boi canh: du lieu vao/ra dung dinh dang PLAN.md: bytes `{"$b":hex}`,
//! so dac biet `{"$f":"nan"|"inf"|"-inf"|"-0.0"}`, ngay gio `{"$dt":iso}`.
use astryx_core::aqua::{ctl, d5next, leakshield};
use astryx_core::quota;
use astryx_core::turzx_proto;
use serde_json::{json, Map, Number, Value};
use std::collections::HashMap;
use std::fs;

// ---------------------------------------------------------------- helpers
fn hex_of(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let val = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let mut i = 0;
    while i < bytes.len() {
        out.push((val(bytes[i])? << 4) | val(bytes[i + 1])?);
        i += 2;
    }
    Some(out)
}

fn bytes_val(b: &[u8]) -> Value {
    let mut m = Map::new();
    m.insert("$b".to_string(), Value::String(hex_of(b)));
    Value::Object(m)
}

fn special(s: &str) -> Value {
    let mut m = Map::new();
    m.insert("$f".to_string(), Value::String(s.to_string()));
    Value::Object(m)
}

fn num_val(x: f64) -> Value {
    if x.is_nan() {
        special("nan")
    } else if x.is_infinite() {
        special(if x > 0.0 { "inf" } else { "-inf" })
    } else if x == 0.0 && x.is_sign_negative() {
        special("-0.0")
    } else {
        Value::from(x)
    }
}

fn opt_num(x: Option<f64>) -> Value {
    match x {
        Some(v) => num_val(v),
        None => Value::Null,
    }
}

fn marker_float(v: &Value) -> Option<f64> {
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

fn decode_b(v: &Value) -> Option<Vec<u8>> {
    if let Value::Object(m) = v {
        if m.len() == 1 {
            if let Some(Value::String(s)) = m.get("$b") {
                return unhex(s);
            }
        }
    }
    None
}

fn arg_b(v: &Value) -> Vec<u8> {
    decode_b(v).unwrap_or_else(|| panic!("tham so khong phai bytes: {v}"))
}

fn arg_f64(v: &Value) -> f64 {
    if let Some(x) = marker_float(v) {
        return x;
    }
    v.as_f64()
        .unwrap_or_else(|| panic!("tham so khong phai so: {v}"))
}

fn arg_i64(v: &Value) -> i64 {
    if let Some(i) = v.as_i64() {
        return i;
    }
    if let Some(u) = v.as_u64() {
        return u as i64;
    }
    panic!("tham so khong phai so nguyen: {v}")
}

fn arg_bool(v: &Value) -> bool {
    v.as_bool().unwrap_or_else(|| panic!("tham so khong phai bool: {v}"))
}

fn arg_str(v: &Value) -> &str {
    v.as_str()
        .unwrap_or_else(|| panic!("tham so khong phai chuoi: {v}"))
}

fn arg_opt_str(v: &Value) -> Option<&str> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s),
        _ => panic!("tham so khong phai chuoi/null: {v}"),
    }
}

fn py_truthy(v: &Value) -> bool {
    if let Some(x) = marker_float(v) {
        return !(x == 0.0);
    }
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|x| x != 0.0).unwrap_or(true),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
    }
}

/// Mo phong `bytes(x)` cua Python tren gia tri JSON (tru bytes `$b`).
fn py_bytes(v: &Value) -> Result<Vec<u8>, &'static str> {
    if let Some(b) = decode_b(v) {
        return Ok(b);
    }
    if marker_float(v).is_some() {
        return Err("TypeError");
    }
    match v {
        Value::Array(a) => {
            let mut out = Vec::with_capacity(a.len());
            for x in a {
                match x {
                    Value::Bool(b) => out.push(*b as u8),
                    Value::Number(n) => {
                        if n.is_f64() {
                            return Err("TypeError");
                        }
                        if let Some(i) = n.as_i64() {
                            if !(0..=255).contains(&i) {
                                return Err("ValueError");
                            }
                            out.push(i as u8);
                        } else if let Some(u) = n.as_u64() {
                            if u > 255 {
                                return Err("ValueError");
                            }
                            out.push(u as u8);
                        } else {
                            return Err("TypeError");
                        }
                    }
                    _ => return Err("TypeError"),
                }
            }
            Ok(out)
        }
        Value::Object(m) => {
            if m.is_empty() {
                Ok(Vec::new())
            } else {
                Err("TypeError")
            }
        }
        Value::String(_) => Err("TypeError"),
        Value::Null => Err("TypeError"),
        Value::Bool(b) => Ok(vec![0u8; if *b { 1 } else { 0 }]),
        Value::Number(n) => {
            if n.is_f64() {
                return Err("TypeError");
            }
            let cnt = if let Some(u) = n.as_u64() {
                u
            } else if let Some(i) = n.as_i64() {
                if i < 0 {
                    return Err("ValueError");
                }
                i as u64
            } else {
                return Err("TypeError");
            };
            if cnt > 1_000_000 {
                return Err("MemoryError");
            }
            Ok(vec![0u8; cnt as usize])
        }
    }
}

/// Doi -0.0 trong Value thanh marker (dau ra so sanh chat).
fn normalize_out(v: Value) -> Value {
    match v {
        Value::Number(n) => {
            if n.is_f64() {
                let x = n.as_f64().unwrap();
                if x == 0.0 && x.is_sign_negative() {
                    return special("-0.0");
                }
            }
            Value::Number(n)
        }
        Value::Array(a) => Value::Array(a.into_iter().map(normalize_out).collect()),
        Value::Object(m) => {
            let mut out = Map::new();
            for (k, x) in m {
                out.insert(k, normalize_out(x));
            }
            Value::Object(out)
        }
        other => other,
    }
}

fn num_eq(a: &Number, b: &Number) -> bool {
    if a.is_f64() != b.is_f64() {
        return false;
    }
    if a.is_f64() {
        return a.as_f64().unwrap().to_bits() == b.as_f64().unwrap().to_bits();
    }
    if let (Some(x), Some(y)) = (a.as_i64(), b.as_i64()) {
        return x == y;
    }
    if let (Some(x), Some(y)) = (a.as_u64(), b.as_u64()) {
        return x == y;
    }
    false
}

fn deep_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Number(x), Value::Number(y)) => num_eq(x, y),
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| deep_eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y.iter())
                    .all(|((kx, vx), (ky, vy))| kx == ky && deep_eq(vx, vy))
        }
        _ => false,
    }
}

fn aqua_err(_: ctl::AquaError) -> String {
    "AquaError".to_string()
}

fn outcome_val(o: ctl::PatchOutcome) -> Value {
    let mut m = Map::new();
    m.insert("ok".to_string(), Value::Bool(o.ok));
    m.insert(
        "error".to_string(),
        match o.error {
            Some(s) => Value::String(s),
            None => Value::Null,
        },
    );
    m.insert(
        "report".to_string(),
        match o.report {
            Some(b) => bytes_val(&b),
            None => Value::Null,
        },
    );
    Value::Object(m)
}

fn dt_arg(v: &Value) -> quota::DateTime {
    let iso = v
        .get("$dt")
        .and_then(|x| x.as_str())
        .unwrap_or_else(|| panic!("tham so khong phai datelike: {v}"));
    match quota::_parse_dt(&Value::String(iso.to_string())) {
        Ok(Some(dt)) => dt,
        other => panic!("khong parse duoc now {iso}: {other:?}"),
    }
}

fn dt_val(dt: &quota::DateTime) -> Value {
    let mut m = Map::new();
    m.insert("$dt".to_string(), Value::String(dt.to_iso()));
    Value::Object(m)
}

struct MapFs {
    files: HashMap<String, (Option<f64>, Option<Vec<u8>>)>,
}

impl quota::QuotaFs for MapFs {
    fn stat_mtime(&self, path: &str) -> Option<f64> {
        self.files.get(path).and_then(|e| e.0)
    }
    fn read_text(&self, path: &str) -> Option<Vec<u8>> {
        self.files.get(path).and_then(|e| e.1.clone())
    }
}

fn build_fs(v: &Value) -> MapFs {
    let mut files = HashMap::new();
    for (path, entry) in v.as_object().unwrap() {
        let mtime = match entry.get("mtime") {
            Some(Value::Null) | None => None,
            Some(x) => Some(arg_f64(x)),
        };
        let text = match entry.get("text") {
            Some(Value::String(s)) => Some(s.clone().into_bytes()),
            _ => None,
        };
        files.insert(path.clone(), (mtime, text));
    }
    MapFs { files }
}

fn decode_cache(v: &Value) -> quota::Cache {
    let mut cache = quota::Cache::new();
    for (k, e) in v.as_object().unwrap() {
        let checked = arg_f64(&e["checked"]);
        let mtime = match &e["mtime"] {
            Value::Null => None,
            x => Some(arg_f64(x)),
        };
        let doc = match &e["doc"] {
            Value::Null => None,
            x => Some(x.clone()),
        };
        cache.entries.push((
            k.clone(),
            quota::CacheEntry {
                checked,
                mtime,
                doc,
            },
        ));
    }
    cache
}

fn cache_val(cache: &quota::Cache) -> Value {
    let mut m = Map::new();
    for (k, e) in &cache.entries {
        let mut em = Map::new();
        em.insert("checked".to_string(), num_val(e.checked));
        em.insert(
            "mtime".to_string(),
            match e.mtime {
                Some(x) => num_val(x),
                None => Value::Null,
            },
        );
        em.insert(
            "doc".to_string(),
            match &e.doc {
                Some(x) => normalize_out(x.clone()),
                None => Value::Null,
            },
        );
        m.insert(k.clone(), Value::Object(em));
    }
    Value::Object(m)
}

// ---------------------------------------------------------------- dispatch
fn dispatch(name: &str, args: &[Value]) -> Result<(Value, Option<Value>), String> {
    let out = |v: Value| Ok((normalize_out(v), None));
    match name {
        // ---- D5 NEXT
        "d5next.empty_values" => out(d5next::empty_values()),
        "d5next.empty_snapshot" => out(d5next::empty_snapshot(
            arg_bool(&args[0]),
            arg_f64(&args[1]),
        )),
        "d5next.valid_report" => {
            let ok = match py_bytes(&args[0]) {
                Ok(b) => d5next::valid_report(&b),
                Err(_) => false,
            };
            out(Value::Bool(ok))
        }
        "d5next.decode_report" => {
            let b = py_bytes(&args[0]).unwrap_or_default();
            out(d5next::decode_report(&b))
        }
        // ---- LEAKSHIELD
        "leakshield.empty_values" => out(leakshield::empty_values()),
        "leakshield.empty_snapshot" => out(leakshield::empty_snapshot(
            arg_bool(&args[0]),
            arg_f64(&args[1]),
        )),
        "leakshield.decode_report" => {
            if !py_truthy(&args[0]) {
                return out(leakshield::decode_report(&[]));
            }
            let b = py_bytes(&args[0])?;
            out(leakshield::decode_report(&b))
        }
        // ---- aqua_ctl: thuan
        "ctl.crc16_usb" => out(Value::from(ctl::crc16_usb(&arg_b(&args[0])))),
        "ctl.report_crc_ok" => out(Value::Bool(ctl::report_crc_ok(&arg_b(&args[0])))),
        "ctl.set_report_crc" => {
            let mut buf = arg_b(&args[0]);
            ctl::set_report_crc(&mut buf);
            let after = json!([bytes_val(&buf)]);
            Ok((Value::Null, Some(after)))
        }
        "ctl._to_float" => out(opt_num(ctl::_to_float(&args[0]))),
        "ctl._num" => out(num_val(ctl::_num(&args[0], arg_str(&args[1])).map_err(aqua_err)?)),
        "ctl._raw_u16" => out(match ctl::_raw_u16(&arg_b(&args[0]), arg_i64(&args[1])) {
            Some(v) => Value::from(v),
            None => Value::Null,
        }),
        "ctl._put_u16" => {
            let mut buf = arg_b(&args[0]);
            let off = arg_i64(&args[1]);
            let val = arg_i64(&args[2]);
            ctl::_put_u16(&mut buf, off, val)?;
            let after = json!([bytes_val(&buf), args[1].clone(), args[2].clone()]);
            Ok((Value::Null, Some(after)))
        }
        "ctl._scaled" => {
            let r = ctl::_scaled(&arg_b(&args[0]), arg_i64(&args[1]), arg_f64(&args[2]))?;
            out(opt_num(r))
        }
        "ctl.effects" => out(ctl::effects()),
        "ctl._parse_color" => {
            let (r, g, b) =
                ctl::_parse_color(&args[0], arg_i64(&args[1]) as usize).map_err(aqua_err)?;
            out(json!([r, g, b]))
        }
        "ctl.rgb_to_hsv_units" => {
            let (h, s, v) = ctl::rgb_to_hsv_units(&args[0], &args[1], &args[2])?;
            out(json!([h, s, v]))
        }
        "ctl.hsv_units_to_hex" => {
            let s = ctl::hsv_units_to_hex(&args[0], &args[1], &args[2])?;
            out(Value::String(s))
        }
        "ctl._validate_rgb" => out(ctl::_validate_rgb(&args[0], &args[1]).map_err(aqua_err)?),
        "ctl._encode_rgb_validated" => {
            let mut block = arg_b(&args[0]);
            let spec = &args[1];
            let v = &args[2];
            ctl::_encode_rgb_validated(&mut block, spec, v)?;
            let after = json!([bytes_val(&block), spec.clone(), v.clone()]);
            Ok((Value::Null, Some(after)))
        }
        "ctl.encode_rgb_block" => {
            let b = ctl::encode_rgb_block(&arg_b(&args[0]), &args[1], &args[2])?;
            out(bytes_val(&b))
        }
        "ctl.decode_rgb_block" => {
            let block = &args[0];
            let device = &args[1];
            let empty = |d: &Value| normalize_out(ctl::decode_rgb_block(&[], d));
            let r = if !py_truthy(block) {
                empty(device)
            } else if let Some(b) = decode_b(block) {
                normalize_out(ctl::decode_rgb_block(&b, device))
            } else if let Value::Array(a) = block {
                if a.len() < ctl::RGB_LEN {
                    empty(device)
                } else {
                    let sliced = Value::Array(a[..ctl::RGB_LEN].to_vec());
                    match py_bytes(&sliced) {
                        Ok(b) => normalize_out(ctl::decode_rgb_block(&b, device)),
                        Err(_) => empty(device),
                    }
                }
            } else if let Value::String(s) = block {
                if s.chars().count() < ctl::RGB_LEN {
                    empty(device)
                } else {
                    // bytes(str[:67]) ném TypeError trong try -> out rong
                    empty(device)
                }
            } else if let Value::Object(m) = block {
                if let Some(b) = decode_b(block) {
                    normalize_out(ctl::decode_rgb_block(&b, device))
                } else if m.is_empty() || m.len() < ctl::RGB_LEN {
                    empty(device)
                } else {
                    // block[:67] tren dict ném TypeError trong try -> out rong
                    empty(device)
                }
            } else {
                // so/bool that: len(...) ném TypeError ngoai try
                return Err("TypeError".to_string());
            };
            Ok((r, None))
        }
        "ctl._update_rgb_block" => {
            let mut buf = arg_b(&args[0]);
            ctl::_update_rgb_block(&mut buf, &args[1], &args[2], &args[3])?;
            let after = json!([
                bytes_val(&buf),
                args[1].clone(),
                args[2].clone(),
                args[3].clone()
            ]);
            Ok((Value::Null, Some(after)))
        }
        "ctl._restore_writable" => {
            let r = ctl::_restore_writable(&arg_b(&args[0]), &arg_b(&args[1]), &args[2])?;
            out(bytes_val(&r))
        }
        "ctl._decode_limits" => out(ctl::_decode_limits(&arg_b(&args[0]), &args[1])?),
        "ctl.decode_channel" => out(ctl::decode_channel(&arg_b(&args[0]), &args[1])?),
        "ctl.decode_light" => out(ctl::decode_light(&arg_b(&args[0]), &args[1])?),
        "ctl.decode_d5_config" => out(ctl::decode_d5_config(&arg_b(&args[0]))),
        "ctl.decode_leak_config" => out(ctl::decode_leak_config(&arg_b(&args[0]))),
        "ctl.decode_config" => out(ctl::decode_config(&args[0], &arg_b(&args[1]))?),
        "ctl._parse_curve" => {
            let curve = ctl::_parse_curve(&args[0], &args[1]).map_err(aqua_err)?;
            let arr: Vec<Value> = curve
                .into_iter()
                .map(|(t, p)| json!([num_val(t), num_val(p)]))
                .collect();
            out(Value::Array(arr))
        }
        "ctl.validate_channel_patch" => {
            out(ctl::validate_channel_patch(&args[0], &args[1]).map_err(aqua_err)?)
        }
        "ctl._validate_light_patch" => {
            out(ctl::_validate_light_patch(&args[0]).map_err(aqua_err)?)
        }
        "ctl.set_channel" => out(outcome_val(ctl::set_channel(
            &arg_b(&args[0]),
            &args[1],
            &args[2],
        ))),
        "ctl.set_light" => out(outcome_val(ctl::set_light(
            &args[0],
            &args[1],
            &arg_b(&args[2]),
        ))),
        "ctl.set_rgb" => out(outcome_val(ctl::set_rgb(
            &args[0],
            &args[1],
            &args[2],
            &arg_b(&args[3]),
        ))),
        "ctl.restore" => {
            let backup = match &args[2] {
                Value::Null => None,
                v => Some(arg_b(v)),
            };
            out(outcome_val(ctl::restore(
                &args[0],
                &arg_b(&args[1]),
                backup.as_deref(),
            )))
        }
        // ---- turzx_proto
        "turzx.ms_since_midnight" => out(Value::from(turzx_proto::ms_since_midnight(
            arg_f64(&args[0]),
            arg_i64(&args[1]),
        ))),
        "turzx.packet" => {
            let pkt =
                turzx_proto::packet(arg_i64(&args[0]), &arg_b(&args[1]), arg_i64(&args[2]))?;
            out(bytes_val(&pkt))
        }
        "turzx._quality_chain" => {
            let chain = turzx_proto::_quality_chain(&args[0])?;
            out(Value::Array(chain.into_iter().map(Value::from).collect()))
        }
        "turzx._decode_firmware" => {
            out(Value::String(turzx_proto::_decode_firmware(&arg_b(&args[0]))))
        }
        "turzx.open" => {
            let replies: Vec<Option<Vec<u8>>> = args[0]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| match x {
                    Value::Null => None,
                    v => Some(arg_b(v)),
                })
                .collect();
            let res = turzx_proto::open(&replies, arg_i64(&args[1]))?;
            let mut m = Map::new();
            m.insert(
                "writes".to_string(),
                Value::Array(res.writes.iter().map(|w| bytes_val(w)).collect()),
            );
            m.insert("firmware".to_string(), Value::String(res.firmware));
            out(Value::Object(m))
        }
        "turzx.brightness" => {
            let b = turzx_proto::brightness(&args[0], arg_i64(&args[1]))?;
            out(bytes_val(&b))
        }
        "turzx.show_landscape" => {
            let b = turzx_proto::show_landscape(
                &arg_b(&args[0]),
                arg_i64(&args[1]),
                arg_i64(&args[2]),
            )?;
            out(bytes_val(&b))
        }
        "turzx.feed" => {
            let writes = turzx_proto::feed(
                &arg_b(&args[0]),
                &args[1],
                arg_i64(&args[2]),
            )?;
            let mut m = Map::new();
            m.insert(
                "writes".to_string(),
                Value::Array(writes.iter().map(|w| bytes_val(w)).collect()),
            );
            out(Value::Object(m))
        }
        "turzx.stream_status" => {
            let p = turzx_proto::stream_status(arg_i64(&args[0]));
            let mut m = Map::new();
            m.insert("writes".to_string(), json!([bytes_val(&p)]));
            out(Value::Object(m))
        }
        "turzx.stop_stream" => {
            let p = turzx_proto::stop_stream(arg_i64(&args[0]));
            let mut m = Map::new();
            m.insert("writes".to_string(), json!([bytes_val(&p)]));
            out(Value::Object(m))
        }
        "turzx.close" => {
            let writes = turzx_proto::close(
                arg_bool(&args[0]),
                arg_bool(&args[1]),
                arg_bool(&args[2]),
                arg_i64(&args[3]),
            );
            let mut m = Map::new();
            m.insert(
                "writes".to_string(),
                Value::Array(writes.iter().map(|w| bytes_val(w)).collect()),
            );
            out(Value::Object(m))
        }
        // ---- quota
        "quota.state_roots" => {
            let roots = quota::state_roots(arg_opt_str(&args[0]));
            out(Value::Array(roots.into_iter().map(Value::String).collect()))
        }
        "quota._candidates" => {
            let r = quota::_candidates(
                arg_bool(&args[0]),
                arg_opt_str(&args[1]),
                arg_opt_str(&args[2]),
            );
            out(Value::Array(r.into_iter().map(Value::String).collect()))
        }
        "quota.default_state_path" => {
            let r = quota::default_state_path(
                arg_bool(&args[0]),
                arg_opt_str(&args[1]),
                arg_opt_str(&args[2]),
            );
            out(match r {
                Some(s) => Value::String(s),
                None => Value::Null,
            })
        }
        "quota.state_paths" => {
            let r = quota::state_paths(
                &args[0],
                arg_bool(&args[1]),
                arg_opt_str(&args[2]),
                arg_opt_str(&args[3]),
            )?;
            out(Value::Array(r.into_iter().map(Value::String).collect()))
        }
        "quota._read_doc" => {
            let path = arg_str(&args[0]);
            let mut cache = decode_cache(&args[1]);
            let now = arg_f64(&args[2]);
            let fs = build_fs(&args[3]);
            let doc = quota::_read_doc(path, &mut cache, now, &fs);
            let mut m = Map::new();
            m.insert(
                "doc".to_string(),
                match doc {
                    Some(v) => normalize_out(v),
                    None => Value::Null,
                },
            );
            m.insert("cache_after".to_string(), cache_val(&cache));
            out(Value::Object(m))
        }
        "quota.load" => {
            let now = dt_arg(&args[1]);
            let mut cache = decode_cache(&args[5]);
            let now_mono = arg_f64(&args[6]);
            let fs = build_fs(&args[7]);
            let r = quota::load(
                &args[0],
                &now,
                arg_bool(&args[2]),
                arg_opt_str(&args[3]),
                arg_opt_str(&args[4]),
                &mut cache,
                now_mono,
                &fs,
            )?;
            let mut m = Map::new();
            m.insert(
                "result".to_string(),
                match r {
                    Some(v) => normalize_out(v),
                    None => Value::Null,
                },
            );
            m.insert("cache_after".to_string(), cache_val(&cache));
            out(Value::Object(m))
        }
        "quota._parse_dt" => {
            let r = quota::_parse_dt(&args[0])?;
            out(match r {
                Some(dt) => dt_val(&dt),
                None => Value::Null,
            })
        }
        "quota._is_stale" => {
            let now = dt_arg(&args[1]);
            let r = quota::_is_stale(&args[0], &now)?;
            out(Value::Bool(r))
        }
        "quota._build" => {
            let now = dt_arg(&args[1]);
            let r = quota::_build(&args[0], &now)?;
            out(r)
        }
        "quota._claude_pool" => out(quota::_claude_pool(&args[0])),
        "quota._meta_pool" => out(quota::_meta_pool(
            &args[0],
            arg_str(&args[1]),
            arg_str(&args[2]),
        )),
        "quota._bucket" => out(quota::_bucket(
            &args[0],
            arg_str(&args[1]),
            arg_bool(&args[2]),
            &args[3],
        )),
        "quota._map_label" => out(Value::String(quota::_map_label(&args[0]))),
        "quota._left" => out(opt_num(quota::_left(&args[0], arg_bool(&args[1])))),
        "quota._to_float" => out(opt_num(quota::_to_float(&args[0]))),
        "quota._clamp" => out(quota::_clamp(&args[0])?),
        other => panic!("ham chua ho tro trong parity_dev: {other}"),
    }
}

// ---------------------------------------------------------------- runner
fn check_file(path: &str) {
    let data = fs::read_to_string(path).unwrap_or_else(|e| panic!("khong doc duoc {path}: {e}"));
    let mut total = 0usize;
    let mut failures: Vec<String> = Vec::new();
    for (idx, line) in data.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        total += 1;
        let fixed = rewrite_floats(line);
        let case: Value = serde_json::from_str(&fixed)
            .unwrap_or_else(|e| panic!("dong {} khong phai JSON: {e}", idx + 1));
        let case = materialize_rawf(case);
        let fn_name = case["fn"].as_str().expect("thieu fn");
        let args = case["args"].as_array().expect("thieu args");
        let expected_err = case.get("err");
        let expected_out = case.get("out");
        let expected_after = case.get("args_after");
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            dispatch(fn_name, args)
        }));
        match res {
            Err(panic) => {
                let msg = if let Some(s) = panic.downcast_ref::<&str>() {
                    s.to_string()
                } else if let Some(s) = panic.downcast_ref::<String>() {
                    s.clone()
                } else {
                    "panic".to_string()
                };
                failures.push(format!(
                    "dong {idx}: {fn_name} PANIC: {msg}; args={}",
                    args_brief(args)
                ));
            }
            Ok(Err(err_name)) => match expected_err {
                Some(Value::String(want)) if want == &err_name => {}
                Some(other) => failures.push(format!(
                    "dong {idx}: {fn_name} err={err_name} != {other}; args={}",
                    args_brief(args)
                )),
                None => failures.push(format!(
                    "dong {idx}: {fn_name} tra Err({err_name}) nhung file mong ket qua; args={}",
                    args_brief(args)
                )),
            },
            Ok(Ok((out, after))) => {
                if let Some(want_err) = expected_err {
                    failures.push(format!(
                        "dong {idx}: {fn_name} tra Ok nhung file mong err={want_err}; args={}",
                        args_brief(args)
                    ));
                } else {
                    let out_n = normalize_out(out);
                    match expected_out {
                        Some(want) if deep_eq(want, &out_n) => {}
                        Some(want) => failures.push(format!(
                            "dong {idx}: {fn_name} out lech: want={} got={}; args={}",
                            brief(want),
                            brief(&out_n),
                            args_brief(args)
                        )),
                        None => failures.push(format!("dong {idx}: {fn_name} file thieu out")),
                    }
                    match (expected_after, after) {
                        (Some(want), Some(got)) => {
                            let got = normalize_out(got);
                            if !deep_eq(want, &got) {
                                failures.push(format!(
                                    "dong {idx}: {fn_name} args_after lech; args={}",
                                    args_brief(args)
                                ));
                            }
                        }
                        (Some(_), None) => failures.push(format!(
                            "dong {idx}: {fn_name} thieu args_after; args={}",
                            args_brief(args)
                        )),
                        (None, Some(_)) => failures.push(format!(
                            "dong {idx}: {fn_name} co args_after khong mong doi; args={}",
                            args_brief(args)
                        )),
                        (None, None) => {}
                    }
                }
            }
        }
    }
    let head: Vec<&str> = failures.iter().take(12).map(|s| s.as_str()).collect();
    assert!(
        failures.is_empty(),
        "parity_dev: {}/{} ca lech:\n{}",
        failures.len(),
        total,
        head.join("\n")
    );
    println!("parity_dev: {total} ca khop ({path})");
}

/// serde_json khong bat `float_roundtrip` nen parse so thuc dai co the lech 1 ulp.
/// Doi moi so thuc (co `.`/`e`) trong dong JSON thanh token tam `{"$rawf":"..."}`,
/// roi parse lai bang `f64::from_str` cua Rust (lam tron dung).
fn rewrite_floats(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len() + 32);
    let mut i = 0usize;
    let mut in_str = false;
    while i < chars.len() {
        let c = chars[i];
        if in_str {
            out.push(c);
            if c == '\\' && i + 1 < chars.len() {
                i += 1;
                out.push(chars[i]);
            } else if c == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_str = true;
            out.push(c);
            i += 1;
            continue;
        }
        if c == '-' || c.is_ascii_digit() {
            let start = i;
            i += 1;
            while i < chars.len() {
                let d = chars[i];
                if d.is_ascii_digit() || matches!(d, '.' | 'e' | 'E' | '+' | '-') {
                    i += 1;
                } else {
                    break;
                }
            }
            let token: String = chars[start..i].iter().collect();
            if token.contains('.') || token.contains('e') || token.contains('E') {
                out.push_str("{\"$rawf\":\"");
                out.push_str(&token);
                out.push_str("\"}");
            } else {
                out.push_str(&token);
            }
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

fn materialize_rawf(v: Value) -> Value {
    match v {
        Value::Object(m) => {
            if m.len() == 1 {
                if let Some(Value::String(tok)) = m.get("$rawf") {
                    if let Ok(f) = tok.parse::<f64>() {
                        return if f.is_finite() {
                            Value::from(f)
                        } else if f.is_nan() {
                            special("nan")
                        } else if f > 0.0 {
                            special("inf")
                        } else {
                            special("-inf")
                        };
                    }
                }
            }
            let mut out = Map::new();
            for (k, x) in m {
                out.insert(k, materialize_rawf(x));
            }
            Value::Object(out)
        }
        Value::Array(a) => Value::Array(a.into_iter().map(materialize_rawf).collect()),
        other => other,
    }
}

fn brief(v: &Value) -> String {
    let s = serde_json::to_string(v).unwrap_or_default();
    if s.len() > 260 {
        format!("{}...({} byte)", &s[..260], s.len())
    } else {
        s
    }
}

fn args_brief(args: &[Value]) -> String {
    let mut parts: Vec<String> = Vec::new();
    for a in args {
        parts.push(brief(a));
    }
    format!("[{}]", parts.join(", "))
}

#[test]
fn parity_dev() {
    let path = match std::env::var("ASTRYX_PARITY_DEV") {
        Ok(p) if !p.is_empty() => p,
        _ => concat!(env!("CARGO_MANIFEST_DIR"), "/../../parity/dev.jsonl").to_string(),
    };
    check_file(&path);
}
