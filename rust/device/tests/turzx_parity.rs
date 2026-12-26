//! Test parity lop `Screen` TURZX: chay cung kich ban tren `FakeBulkBus` + `FakeClock`
//! va so voi `parity/dev_turzx.jsonl` (ghi tu ban Python).
//!
//! So tung byte gui ra va thu tu thao tac; rieng anh JPEG/PNG thi so header 512 byte
//! (tinh theo do dai blob that cua Rust) va giai ma anh de so diem anh.

use std::collections::BTreeSet;
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use astryx_core::turzx_proto;
use astryx_device::clock::FakeClock;
use astryx_device::fake::{
    FakeBulkBus, FakeBulkDevice, FakeErr, FakeOp, FakeReply, FakeScript,
};
use astryx_device::io::{DeviceKind, IoError, WriteGate};
use astryx_device::turzx::Screen;
use image::{GenericImageView, RgbaImage};
use serde_json::{json, Value};

// Khac biet co chu y: Python tiep tuc doc phan hoi sau khi ghi thieu.
const SHORT_WRITE_CASES: [&str; 11] = [
    "open_sync_write_short",
    "brightness_write_short",
    "show_jpeg_write_short",
    "show_png_write_short",
    "start_stream_123_write_short",
    "start_stream_111_write_short",
    "start_stream_image_write_short",
    "feed_121_write_short",
    "feed_122_write_short",
    "clear_overlay_102_write_short",
    "close_streaming_123_write_short",
];

fn hex_encode(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        let _ = write!(s, "{x:02x}");
    }
    s
}

fn hex_nibble(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

fn hex_decode(s: &str) -> Result<Vec<u8>, String> {
    let b = s.as_bytes();
    if b.len() % 2 != 0 {
        return Err("hex le".to_string());
    }
    let mut out = Vec::with_capacity(b.len() / 2);
    let mut i = 0usize;
    while i < b.len() {
        let hi = hex_nibble(b[i]).ok_or_else(|| "hex sai".to_string())?;
        let lo = hex_nibble(b[i + 1]).ok_or_else(|| "hex sai".to_string())?;
        out.push((hi << 4) | lo);
        i += 2;
    }
    Ok(out)
}

fn decode_bytes_value(v: &Value) -> Result<Vec<u8>, String> {
    let s = v
        .get("$b")
        .and_then(Value::as_str)
        .ok_or_else(|| "thieu $b".to_string())?;
    hex_decode(s)
}

fn bytes_value(b: &[u8]) -> Value {
    json!({"$b": hex_encode(b)})
}

fn json_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            if x.is_f64() != y.is_f64() {
                return false;
            }
            if x.is_f64() {
                match (x.as_f64(), y.as_f64()) {
                    (Some(p), Some(q)) => p.to_bits() == q.to_bits(),
                    _ => false,
                }
            } else {
                x == y
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| json_eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).map(|w| json_eq(v, w)).unwrap_or(false))
        }
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Null, Value::Null) => true,
        _ => false,
    }
}

fn parse_script(v: &Value) -> Result<FakeScript, String> {
    let mut s = FakeScript::new();
    let arr = v.as_array().ok_or_else(|| "script khong phai mang".to_string())?;
    for step in arr {
        let op = step
            .get("op")
            .and_then(Value::as_str)
            .ok_or_else(|| "script thieu op".to_string())?;
        let reply = if let Some(err) = step.get("err") {
            let kind = err.as_str().ok_or_else(|| "err khong phai chuoi".to_string())?;
            let msg = step
                .get("msg")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            match kind {
                "timeout" => FakeReply::timeout(),
                "busy" => FakeReply::err(FakeErr::busy(msg)),
                "gone" => FakeReply::err(FakeErr::gone(msg)),
                "other" => FakeReply::err(FakeErr::other(msg)),
                other => return Err(format!("err la: {other}")),
            }
        } else {
            let ok = step
                .get("ok")
                .ok_or_else(|| "script thieu ok".to_string())?;
            match op {
                "write" => {
                    if ok.as_bool() == Some(true) {
                        FakeReply::full()
                    } else if let Some(n) = ok.get("n").and_then(Value::as_u64) {
                        FakeReply::partial(n as usize)
                    } else {
                        return Err(format!("write ok khong hop le: {ok}"));
                    }
                }
                "read" => FakeReply::ok(decode_bytes_value(ok)?),
                other => return Err(format!("op la: {other}")),
            }
        };
        match op {
            "write" => {
                s.push_write(reply);
            }
            "read" => {
                s.push_read(reply);
            }
            other => return Err(format!("op la: {other}")),
        }
    }
    Ok(s)
}

fn parse_endpoints(v: &Value) -> (Option<u8>, Option<u8>) {
    if v.is_null() {
        return (None, None);
    }
    let out = v.get("out").and_then(Value::as_u64).map(|x| x as u8);
    let inn = v.get("in").and_then(Value::as_u64).map(|x| x as u8);
    (out, inn)
}

fn build_bus(scenario: &Value) -> Result<FakeBulkBus, String> {
    let usb = scenario
        .get("usb")
        .ok_or_else(|| "thieu usb".to_string())?;
    let find = usb.get("find").and_then(Value::as_str).unwrap_or("ok");
    let (out, inn) = match usb.get("endpoints") {
        Some(e) => parse_endpoints(e),
        None => (None, None),
    };
    let mut dev = FakeBulkDevice::new(turzx_proto::VID, turzx_proto::PID, 0).with_endpoints(out, inn);
    if find == "ok" {
        // Rust khong goi set_configuration; mo phong loi busy luc cau hinh bang cung
        // thong bao ma ban Python phat ra.
        let setcfg = usb
            .get("set_configuration")
            .and_then(Value::as_str)
            .unwrap_or("ok");
        if setcfg == "busy" {
            let msg = usb
                .get("set_configuration_msg")
                .and_then(Value::as_str)
                .unwrap_or("");
            dev = dev.with_open_error(FakeErr::busy(format!("màn đang bị giữ: {msg}")));
        } else {
            let iface = usb.get("interfaces").and_then(Value::as_str).unwrap_or("ok");
            if iface == "error" {
                let msg = usb
                    .get("interfaces_msg")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                dev = dev.with_open_error(FakeErr::not_found(format!(
                    "không lấy được interface 0 của màn: {msg}"
                )));
            } else {
                let script = match scenario.get("script") {
                    Some(s) => parse_script(s)?,
                    None => FakeScript::new(),
                };
                dev = dev.with_script(script);
            }
        }
    } else {
        match find {
            "none" => {
                dev = dev.with_open_error(FakeErr::not_found(
                    "không thấy màn 1CBE:0050 (chưa cắm, hoặc TURZX.exe đang giữ)",
                ))
            }
            "busy" => {
                let msg = usb.get("find_msg").and_then(Value::as_str).unwrap_or("");
                dev = dev.with_open_error(FakeErr::busy(msg));
            }
            "error" => {
                let msg = usb.get("find_msg").and_then(Value::as_str).unwrap_or("");
                dev = dev.with_open_error(FakeErr::other(msg));
            }
            other => return Err(format!("find la: {other}")),
        }
    }
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::Turzx);
    Ok(FakeBulkBus::with_devices(gate, vec![dev]))
}

fn build_image(spec: &Value) -> Result<RgbaImage, String> {
    let w = spec
        .get("w")
        .and_then(Value::as_u64)
        .ok_or_else(|| "anh thieu w".to_string())? as u32;
    let h = spec
        .get("h")
        .and_then(Value::as_u64)
        .ok_or_else(|| "anh thieu h".to_string())? as u32;
    let pattern = spec
        .get("pattern")
        .and_then(Value::as_str)
        .ok_or_else(|| "anh thieu pattern".to_string())?;
    let alpha = spec.get("alpha").and_then(Value::as_u64).unwrap_or(255) as u8;
    let seed = spec.get("seed").and_then(Value::as_u64).unwrap_or(0) as u32;
    let mut img = RgbaImage::new(w, h);
    match pattern {
        "solid" => {
            let rgba = spec
                .get("rgba")
                .and_then(Value::as_array)
                .ok_or_else(|| "anh solid thieu rgba".to_string())?;
            if rgba.len() != 4 {
                return Err("rgba phai 4 so".to_string());
            }
            let mut px = [0u8; 4];
            for i in 0..4 {
                px[i] = rgba[i]
                    .as_u64()
                    .ok_or_else(|| "rgba khong hop le".to_string())? as u8;
            }
            for p in img.pixels_mut() {
                *p = image::Rgba(px);
            }
        }
        "gradient" => {
            for y in 0..h {
                for x in 0..w {
                    let r = ((x
                        .wrapping_mul(3)
                        .wrapping_add(y.wrapping_mul(5))
                        .wrapping_add(seed))
                        & 255) as u8;
                    let g = ((x
                        .wrapping_mul(7)
                        .wrapping_add(y.wrapping_mul(11))
                        .wrapping_add(seed.wrapping_mul(3)))
                        & 255) as u8;
                    let b = ((x
                        .wrapping_mul(13)
                        .wrapping_add(y.wrapping_mul(17))
                        .wrapping_add(seed.wrapping_mul(5)))
                        & 255) as u8;
                    img.put_pixel(x, y, image::Rgba([r, g, b, alpha]));
                }
            }
        }
        "noise" => {
            let mut state = seed;
            for p in img.pixels_mut() {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                let r = ((state >> 24) & 255) as u8;
                let g = ((state >> 16) & 255) as u8;
                let b = ((state >> 8) & 255) as u8;
                *p = image::Rgba([r, g, b, alpha]);
            }
        }
        other => return Err(format!("pattern la: {other}")),
    }
    Ok(img)
}

fn build_chunk(spec: &Value) -> Result<Vec<u8>, String> {
    if let Some(s) = spec.get("$b").and_then(Value::as_str) {
        return hex_decode(s);
    }
    let len = spec
        .get("len")
        .and_then(Value::as_u64)
        .ok_or_else(|| "chunk thieu len".to_string())? as usize;
    let byte = spec.get("byte").and_then(Value::as_u64).unwrap_or(0) as u8;
    Ok(vec![byte; len])
}

fn run_calls(screen: &mut Screen, calls: &[Value]) -> Result<Vec<Value>, String> {
    let mut out = Vec::with_capacity(calls.len());
    for call in calls {
        let m = call
            .get("m")
            .and_then(Value::as_str)
            .ok_or_else(|| "call thieu m".to_string())?;
        let res: Result<Value, astryx_device::turzx::ScreenError> = match m {
            "open" => screen.open().map(Value::String),
            "brightness" => {
                let level = call
                    .get("level")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| "brightness thieu level".to_string())?;
                screen.brightness(level).map(|v| bytes_value(&v))
            }
            "show_landscape" => {
                let img = build_image(call.get("image").ok_or_else(|| "show thieu image".to_string())?)?;
                let fmt = call.get("fmt").and_then(Value::as_str).unwrap_or("jpeg");
                let quality = call.get("quality").and_then(Value::as_i64).unwrap_or(90);
                screen
                    .show_landscape(&img, fmt, quality)
                    .map(|v| bytes_value(&v))
            }
            "start_stream" => {
                let fps = call
                    .get("fps")
                    .and_then(Value::as_i64)
                    .unwrap_or(turzx_proto::STREAM_FPS as i64);
                let brightness = match call.get("brightness") {
                    None | Some(Value::Null) => None,
                    Some(v) => Some(
                        v.as_i64()
                            .ok_or_else(|| "start_stream brightness khong hop le".to_string())?,
                    ),
                };
                screen.start_stream(fps, brightness).map(|n| json!(n))
            }
            "feed" => {
                let chunk = build_chunk(
                    call.get("chunk")
                        .ok_or_else(|| "feed thieu chunk".to_string())?,
                )?;
                let last = call.get("last").and_then(Value::as_bool).unwrap_or(false);
                screen.feed(&chunk, last).map(|n| json!(n))
            }
            "stream_status" => screen.stream_status().map(|n| json!(n)),
            "clear_overlay" => screen.clear_overlay().map(|_| Value::Null),
            "stop_stream" => {
                screen.stop_stream();
                Ok(Value::Null)
            }
            "close" => {
                screen.close();
                Ok(Value::Null)
            }
            other => return Err(format!("call la: {other}")),
        };
        match res {
            Ok(v) => out.push(json!({"m": m, "ok": v})),
            Err(e) => out.push(json!({"m": m, "err": e.kind(), "msg": e.message()})),
        }
    }
    Ok(out)
}

fn err_result_json(e: &IoError) -> Value {
    match e {
        IoError::Timeout => json!({"err": "timeout"}),
        IoError::NotFound(s) => json!({"err": "not_found", "msg": s}),
        IoError::Busy(s) => json!({"err": "busy", "msg": s}),
        IoError::Gone(s) => json!({"err": "gone", "msg": s}),
        IoError::Other(s) => json!({"err": "other", "msg": s}),
        IoError::WriteLocked(k) => json!({"err": "write_locked", "msg": k.key()}),
    }
}

enum RawOp {
    Write {
        data: Vec<u8>,
        timeout: u32,
        result: Result<usize, IoError>,
    },
    Read {
        max_len: usize,
        timeout: u32,
        result: Result<Vec<u8>, IoError>,
    },
}

impl RawOp {
    fn kind(&self) -> &'static str {
        match self {
            RawOp::Write { .. } => "write",
            RawOp::Read { .. } => "read",
        }
    }

    fn to_json(&self) -> Value {
        match self {
            RawOp::Write {
                data,
                timeout,
                result,
            } => {
                let res = match result {
                    Ok(n) => json!({"ok": n}),
                    Err(e) => err_result_json(e),
                };
                json!({"op": "write", "data": bytes_value(data), "timeout": timeout, "result": res})
            }
            RawOp::Read {
                max_len,
                timeout,
                result,
            } => {
                let res = match result {
                    Ok(v) => json!({"bytes": bytes_value(v)}),
                    Err(e) => err_result_json(e),
                };
                json!({"op": "read", "size": max_len, "timeout": timeout, "result": res})
            }
        }
    }
}

fn raw_ops(bus: &FakeBulkBus) -> Vec<RawOp> {
    let mut out = Vec::new();
    for op in bus.ops() {
        match op {
            FakeOp::Write {
                data,
                timeout_ms,
                result,
                ..
            } => out.push(RawOp::Write {
                data,
                timeout: timeout_ms,
                result,
            }),
            FakeOp::Read {
                max_len,
                timeout_ms,
                result,
                ..
            } => out.push(RawOp::Read {
                max_len,
                timeout: timeout_ms,
                result,
            }),
            _ => {}
        }
    }
    out
}

fn is_png(blob: &[u8]) -> bool {
    blob.starts_with(b"\x89PNG\r\n\x1a\n")
}

fn is_jpeg(blob: &[u8]) -> bool {
    blob.starts_with(&[0xFF, 0xD8, 0xFF])
}

fn compare_image(py_path: &Path, rust_blob: &[u8]) -> Result<(), String> {
    let py_blob = fs::read(py_path).map_err(|e| format!("doc {}: {e}", py_path.display()))?;
    let py_img = image::load_from_memory(&py_blob).map_err(|e| format!("decode Python: {e}"))?;
    let rs_img = image::load_from_memory(rust_blob).map_err(|e| format!("decode Rust: {e}"))?;
    if py_img.dimensions() != rs_img.dimensions() {
        return Err(format!(
            "kich thuoc anh khac: Python {:?}, Rust {:?}",
            py_img.dimensions(),
            rs_img.dimensions()
        ));
    }
    if is_png(&py_blob) && is_png(rust_blob) {
        let a = py_img.to_rgba8();
        let b = rs_img.to_rgba8();
        if a.as_raw() != b.as_raw() {
            let mut diff = 0usize;
            for (pa, pb) in a.pixels().zip(b.pixels()) {
                if pa != pb {
                    diff += 1;
                }
            }
            return Err(format!("PNG khac {diff} diem anh"));
        }
        return Ok(());
    }
    // It nhat mot ben la JPEG: hai bo ma hoa khac nhau (Pillow 4:2:0, image 4:4:4)
    // nen so diem anh co dung sai; kiem ca do sang (luma) de bat hinh khac han.
    let a = py_img.to_rgb8();
    let b = rs_img.to_rgb8();
    let mut sum: u64 = 0;
    let mut maxd: u32 = 0;
    let mut lsum: f64 = 0.0;
    let mut lmax: f64 = 0.0;
    for (pa, pb) in a.pixels().zip(b.pixels()) {
        for c in 0..3 {
            let d = (pa[c] as i32 - pb[c] as i32).unsigned_abs();
            sum += d as u64;
            if d > maxd {
                maxd = d;
            }
        }
        let ya = 0.299 * pa[0] as f64 + 0.587 * pa[1] as f64 + 0.114 * pa[2] as f64;
        let yb = 0.299 * pb[0] as f64 + 0.587 * pb[1] as f64 + 0.114 * pb[2] as f64;
        let d = (ya - yb).abs();
        lsum += d;
        if d > lmax {
            lmax = d;
        }
    }
    let n = (a.width() as u64) * (a.height() as u64) * 3;
    let mean = sum as f64 / n.max(1) as f64;
    let lmean = lsum / ((a.width() as u64) * (a.height() as u64)).max(1) as f64;
    // Trung binh tung khoi 8x8: khu khac biet do subsampling chroma (Pillow 4:2:0,
    // image 4:4:4) va clip mau, con lai phai khop.
    let bw = a.width() / 8;
    let bh = a.height() / 8;
    let mut bsum: f64 = 0.0;
    let mut bmax: f64 = 0.0;
    for by in 0..bh {
        for bx in 0..bw {
            let mut sa = [0u64; 3];
            let mut sb = [0u64; 3];
            for yy in 0..8 {
                for xx in 0..8 {
                    let pa = a.get_pixel(bx * 8 + xx, by * 8 + yy);
                    let pb = b.get_pixel(bx * 8 + xx, by * 8 + yy);
                    for c in 0..3 {
                        sa[c] += pa[c] as u64;
                        sb[c] += pb[c] as u64;
                    }
                }
            }
            for c in 0..3 {
                let d = ((sa[c] as f64 - sb[c] as f64) / 64.0).abs();
                bsum += d;
                if d > bmax {
                    bmax = d;
                }
            }
        }
    }
    let bmean = bsum / ((bw as f64) * (bh as f64) * 3.0).max(1.0);
    if bmean > 6.0 || bmax > 40.0 || lmean > 20.0 || lmax > 140.0 || mean > 80.0 {
        return Err(format!(
            "anh khac qua nguong: raw_mean={mean:.2} raw_max={maxd} luma_mean={lmean:.2} luma_max={lmax:.1} blur8_mean={bmean:.2} blur8_max={bmax:.1} ({}x{})",
            a.width(),
            a.height()
        ));
    }
    Ok(())
}

fn validate_image_write(
    rec_img: &Value,
    rec_result: &Value,
    data: &[u8],
    timeout: u32,
    result: &Result<usize, IoError>,
    ts: i64,
    root: &Path,
) -> Result<(), String> {
    let rec_cmd = rec_img
        .get("cmd")
        .and_then(Value::as_i64)
        .ok_or_else(|| "image thieu cmd".to_string())?;
    let file = rec_img
        .get("file")
        .and_then(Value::as_str)
        .ok_or_else(|| "image thieu file".to_string())?;
    if timeout != turzx_proto::TIMEOUT_MS {
        return Err(format!("image write timeout {timeout} khac {}", turzx_proto::TIMEOUT_MS));
    }
    if rec_result.get("err").is_some() {
        match result {
            Ok(n) => {
                return Err(format!(
                    "Python bao loi {rec_result} nhung Rust ghi duoc {n} byte"
                ))
            }
            Err(e) => {
                let mine = err_result_json(e);
                if !json_eq(rec_result, &mine) {
                    return Err(format!(
                        "ket qua image write khac:\n  Python: {rec_result}\n  Rust:   {mine}"
                    ));
                }
            }
        }
    } else if result.is_err() {
        return Err(format!("image write khong thanh cong: {result:?}"));
    }
    if data.len() <= turzx_proto::REPLY_SIZE {
        return Err(format!("image write chi {} byte", data.len()));
    }
    let blob = &data[turzx_proto::REPLY_SIZE..];
    // Bo ma hoa hai ben khac nhau ve kich thuoc, nen cmd that cua Rust do theo
    // dau blob; header phai tinh dung theo cmd va co anh that cua Rust.
    let cmd = if is_png(blob) {
        turzx_proto::CMD_PNG as i64
    } else if is_jpeg(blob) {
        turzx_proto::CMD_JPEG as i64
    } else {
        return Err("blob anh khong phai PNG/JPEG".to_string());
    };
    // Neu ban Python gui JPEG (hoac PNG lui ve JPEG) thi Rust cung phai la JPEG;
    // PNG cua Rust lon hon co the lui ve JPEG du Python van gui PNG.
    if rec_cmd == turzx_proto::CMD_JPEG as i64 && cmd != turzx_proto::CMD_JPEG as i64 {
        return Err(format!("Python gui JPEG (101) nhung Rust gui {cmd}"));
    }
    let expected = turzx_proto::packet(cmd, &(blob.len() as u32).to_be_bytes(), ts)
        .map_err(|e| format!("packet: {e}"))?;
    if data[..turzx_proto::REPLY_SIZE] != expected[..] {
        return Err(format!(
            "header 512 byte khac (cmd Rust {cmd}, blob {} byte, ts {ts}):\n  Rust:     {}\n  Expected: {}",
            blob.len(),
            hex_encode(&data[..16]),
            hex_encode(&expected[..16])
        ));
    }
    compare_image(&root.join(file), blob)
}

fn compare_results(rec_results: &[Value], our_results: &[Value]) -> Result<(), String> {
    if rec_results.len() != our_results.len() {
        return Err(format!(
            "so ket qua khac: Python {}, Rust {}",
            rec_results.len(),
            our_results.len()
        ));
    }
    for (i, (a, b)) in rec_results.iter().zip(our_results.iter()).enumerate() {
        if !json_eq(a, b) {
            return Err(format!("ket qua call {i} khac:\n  Python: {a}\n  Rust:   {b}"));
        }
    }
    Ok(())
}

fn compare_ops(rec_ops: &[Value], our: &[RawOp], ts: i64, root: &Path) -> Result<(), String> {
    if rec_ops.len() != our.len() {
        return Err(format!(
            "so thao tac khac: Python {}, Rust {}\nPython ops: {}\nRust ops: {}",
            rec_ops.len(),
            our.len(),
            rec_ops
                .iter()
                .take(8)
                .map(Value::to_string)
                .collect::<Vec<_>>()
                .join(" | "),
            our.iter()
                .take(8)
                .map(|o| o.to_json().to_string())
                .collect::<Vec<_>>()
                .join(" | ")
        ));
    }
    for (i, (rec, raw)) in rec_ops.iter().zip(our.iter()).enumerate() {
        let rec_kind = rec
            .get("op")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("op {i} thieu op"))?;
        if rec_kind != raw.kind() {
            return Err(format!(
                "op {i} khac loai: Python {rec_kind}, Rust {}",
                raw.kind()
            ));
        }
        if let Some(img) = rec.get("image") {
            if let RawOp::Write {
                data,
                timeout,
                result,
            } = raw
            {
                let rec_result = rec.get("result").unwrap_or(&Value::Null);
                validate_image_write(img, rec_result, data, *timeout, result, ts, root)
                    .map_err(|e| format!("op {i}: {e}"))?;
            } else {
                return Err(format!("op {i}: Python la anh nhung Rust khong phai write"));
            }
            continue;
        }
        let mine = raw.to_json();
        if !json_eq(rec, &mine) {
            return Err(format!("op {i} khac:\n  Python: {rec}\n  Rust:   {mine}"));
        }
    }
    Ok(())
}

fn run_case(
    scenario: &Value,
    root: &Path,
    short_write: Option<u64>,
    close_probe: bool,
) -> Result<(), String> {
    let now = scenario
        .get("now")
        .and_then(Value::as_f64)
        .ok_or_else(|| "thieu now".to_string())?;
    let tz = scenario.get("tz_offset").and_then(Value::as_i64).unwrap_or(0);
    let ts = turzx_proto::ms_since_midnight(now, tz);
    let bus = build_bus(scenario)?;
    let clock = FakeClock::at(now);
    let mut screen = Screen::new(Box::new(bus.clone()), Arc::new(clock), tz);
    let recorded_results = scenario["_rec_results"]
        .as_array()
        .ok_or("thieu _rec_results")?;
    let recorded_ops = scenario["_rec_ops"].as_array().ok_or("thieu _rec_ops")?;
    let calls = scenario["calls"].as_array().ok_or("thieu calls")?;
    let Some(short_write) = short_write else {
        let results = run_calls(&mut screen, calls)?;
        compare_results(recorded_results, &results)?;
        return compare_ops(recorded_ops, &raw_ops(&bus), ts, root);
    };

    let (last_call, previous_calls) = calls.split_last().ok_or("thieu lenh USB")?;
    let (last_result, previous_results) = recorded_results.split_last().ok_or("thieu ket qua")?;
    compare_results(previous_results, &run_calls(&mut screen, previous_calls)?)?;
    let closing = last_call["m"] == "close";
    // close() chi don dep va khong tra loi. Thu lai cung goi dung stream 123
    // qua clear_overlay() de kiem DeviceLost, ngoai viec replay close that.
    let probe = json!({"m": "clear_overlay"});
    let call = if close_probe { &probe } else { last_call };
    let results = run_calls(&mut screen, std::slice::from_ref(call))?;

    let short_index = recorded_ops
        .iter()
        .position(|op| op["op"] == "write" && op["result"]["ok"] == short_write)
        .ok_or("Python khong ghi nhan goi ghi thieu")?;
    let actual_ops = raw_ops(&bus);
    // Goi thuong so tung byte. Goi anh dung cung cach so header va diem anh
    // voi cac ca parity khac vi hai bo ma hoa co the cho blob khac nhau.
    compare_ops(&recorded_ops[..=short_index], &actual_ops, ts, root)?;
    let Some(RawOp::Write {
        data,
        result: Ok(n),
        ..
    }) = actual_ops.last()
    else {
        return Err("thao tac cuoi phai la goi ghi thieu".into());
    };
    if *n as u64 != short_write || *n >= data.len() {
        return Err(format!("ket qua ghi thieu sai: {n} / {}", data.len()));
    }
    if closing && !close_probe {
        compare_results(std::slice::from_ref(last_result), &results)?;
    } else {
        let expected = json!({
            "m": call["m"],
            "err": "DeviceLost",
            "msg": format!("lỗi USB khi gửi lệnh: ghi USB thiếu byte: {n} / {} byte", data.len()),
        });
        if !json_eq(&expected, &results[0]) {
            return Err(format!(
                "ket qua ghi thieu khac:\n  Mong doi Rust: {expected}\n  Thuc te: {}",
                results[0]
            ));
        }
        // Cung buoc dong man sau DeviceLost ma TurzxRunner thuc hien.
        screen.close();
    }
    let ops = bus.ops();
    if screen.is_open()
        || !matches!(ops.last(), Some(FakeOp::Close { .. }))
        || ops
            .iter()
            .filter(|op| matches!(op, FakeOp::Close { .. }))
            .count()
            != 1
    {
        return Err("man chua dong dung mot lan sau khi ghi thieu".into());
    }
    Ok(())
}

#[test]
fn turzx_parity() {
    let path = env::var("ASTRYX_PARITY_DEV_TURZX").unwrap_or_else(|_| {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../parity/dev_turzx.jsonl"
        )
        .to_string()
    });
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("doc {path}: {e}"));
    let mut total = 0usize;
    let mut pending: BTreeSet<_> = SHORT_WRITE_CASES.into_iter().collect();
    assert_eq!(pending.len(), 11, "danh sach ca ghi thieu bi trung");
    for (lineno, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let mut case: Value = serde_json::from_str(line)
            .unwrap_or_else(|e| panic!("dong {}: json loi: {e}", lineno + 1));
        if case.get("fn").and_then(Value::as_str) != Some("turzx.screen") {
            continue;
        }
        let name = case["args"][0]["name"]
            .as_str()
            .unwrap_or("?")
            .to_string();
        let out = case
            .get("out")
            .cloned()
            .unwrap_or_else(|| panic!("dong {} ({name}): thieu out", lineno + 1));
        if let Some(scenario) = case
            .get_mut("args")
            .and_then(|a| a.get_mut(0))
            .and_then(Value::as_object_mut)
        {
            scenario.insert("_rec_results".to_string(), out["results"].clone());
            scenario.insert("_rec_ops".to_string(), out["ops"].clone());
        } else {
            panic!("dong {} ({name}): args[0] khong phai object", lineno + 1);
        }
        let scenario = &case["args"][0];
        let partial_writes: Vec<_> = scenario["script"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|step| step["op"] == "write")
            .filter_map(|step| step["ok"]["n"].as_u64())
            .collect();
        let short_write = if SHORT_WRITE_CASES.contains(&name.as_str()) {
            assert!(pending.remove(name.as_str()), "trung ca ghi thieu {name}");
            assert_eq!(
                partial_writes.len(),
                1,
                "{name} phai co dung mot lan ghi thieu"
            );
            Some(partial_writes[0])
        } else {
            assert!(
                partial_writes.is_empty(),
                "ca ghi thieu ngoai danh sach: {name}"
            );
            None
        };
        run_case(scenario, &root, short_write, false)
            .unwrap_or_else(|e| panic!("dong {} ({name}): {e}", lineno + 1));
        if name == "close_streaming_123_write_short" {
            run_case(scenario, &root, short_write, true)
                .unwrap_or_else(|e| panic!("dong {} ({name}, DeviceLost): {e}", lineno + 1));
        }
        total += 1;
    }
    assert!(pending.is_empty(), "thieu ca ghi thieu: {pending:?}");
    assert!(total >= 60, "chi co {total} ca");
    println!("turzx parity: {total} ca");
}
