//! Phan giao thuc thuan cua `turzx/device.py`: dong goi lenh DES-CBC, chuoi
//! chat luong JPEG, giai chuoi firmware, mo hinh hoa cac lan ghi USB cua man.
//! Khong goi USB hay Windows; chi tra ve cac goi/lenh ghi du kien.

use des::cipher::{Block, BlockCipherEncrypt, KeyInit};
use des::Des;
use serde_json::Value;

pub const VID: u16 = 0x1CBE;
pub const PID: u16 = 0x0050;

pub const PANEL_W: u32 = 720;
pub const PANEL_H: u32 = 1280;

pub const KEY: &[u8; 8] = b"slv3tuzx";

pub const CMD_SYNC: u8 = 10;
pub const CMD_BRIGHTNESS: u8 = 14;
pub const CMD_BRIGHTNESS_MAX: u8 = 102;
pub const CMD_JPEG: u8 = 101;
pub const CMD_PNG: u8 = 102;

pub const CMD_STREAM_STOP: u8 = 123;
pub const CMD_STREAM_INIT: [u8; 3] = [111, 112, 13];
pub const CMD_STREAM_AFTER_BRIGHTNESS: u8 = 41;
pub const CMD_STREAM_FPS: u8 = 15;
pub const CMD_STREAM_CHUNK_SIZE: u8 = 17;
pub const CMD_STREAM_CHUNK: u8 = 121;
pub const CMD_STREAM_FLOW: u8 = 122;

pub const DEFAULT_CHUNK_SIZE: usize = 202752;
pub const MIN_CHUNK_SIZE: usize = 1;
pub const MAX_CHUNK_SIZE: usize = 1024 * 1024;
pub const STREAM_FPS: u8 = 25;
pub const STREAM_TIMEOUT_MS: u32 = 15000;
pub const FLOW_HIGH_WATER: u8 = 3;
pub const FLOW_POLL_SECONDS: f64 = 0.05;

pub const REPLY_SIZE: usize = 512;
pub const REPLY_OK: u8 = 0xC8;
pub const TIMEOUT_MS: u32 = 2000;
pub const DRAIN_READS: usize = 5;
pub const STREAM_DRAIN: bool = false;

pub const MAX_PAYLOAD: usize = 1024 * 1024;
pub const JPEG_QUALITIES: [i64; 6] = [90, 85, 80, 70, 60, 50];

/// `time.localtime`/`mktime` cua Python voi mui gio co dinh (khong DST).
/// `offset_secs` la gio dia phuong lech UTC (giay), vd +25200 cho UTC-7.
pub fn ms_since_midnight(now: f64, offset_secs: i64) -> i64 {
    let off = offset_secs as f64;
    let local = now + off;
    let day_start_local = (local / 86400.0).floor() * 86400.0;
    let midnight_epoch = day_start_local - off;
    ((now - midnight_epoch) * 1000.0) as i64
}

/// DES-CBC (key = IV = KEY) tren dung 504 byte da zero-pad.
fn des_encrypt_504(plain: &[u8; 504]) -> Result<[u8; 504], String> {
    let cipher = Des::new_from_slice(KEY).map_err(|_| "ValueError".to_string())?;
    let mut out = [0u8; 504];
    let mut prev = *KEY;
    let mut i = 0usize;
    while i < 504 {
        let mut block = Block::<Des>::default();
        let mut j = 0usize;
        while j < 8 {
            block[j] = plain[i + j] ^ prev[j];
            j += 1;
        }
        cipher.encrypt_block(&mut block);
        out[i..i + 8].copy_from_slice(&block);
        prev.copy_from_slice(&block);
        i += 8;
    }
    Ok(out)
}

/// Dong goi mot lenh thanh goi 512 byte da ma hoa. `payload` toi da 492 byte.
pub fn packet(cmd: i64, payload: &[u8], timestamp_ms: i64) -> Result<Vec<u8>, String> {
    if payload.len() > 492 {
        return Err("ValueError".to_string());
    }
    let mut body = [0u8; 504];
    body[0] = (cmd & 0xFF) as u8;
    body[2] = 0x1A;
    body[3] = 0x6D;
    let stamp = (timestamp_ms as u64 & 0xFFFF_FFFF) as u32;
    body[4..8].copy_from_slice(&stamp.to_le_bytes());
    body[8..8 + payload.len()].copy_from_slice(payload);
    let enc = des_encrypt_504(&body)?;
    let mut out = vec![0u8; REPLY_SIZE];
    out[..504].copy_from_slice(&enc);
    out[510] = 0xA1;
    out[511] = 0x1A;
    Ok(out)
}

/// Nhu `packet` nhung chi dung voi payload da biet <= 492 (khong bao gio loi).
fn packet_raw(cmd: i64, payload: &[u8], timestamp_ms: i64) -> Vec<u8> {
    match packet(cmd, payload, timestamp_ms) {
        Ok(v) => v,
        Err(_) => Vec::new(),
    }
}

/// Tap ky tu `str.isspace()` cua Python (Rust thieu U+001C..U+001F).
fn is_py_space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}')
}

/// `str.strip()` cua Python (bo whitespace Unicode hai dau).
fn py_strip(s: &str) -> &str {
    s.trim_matches(is_py_space)
}

/// `{"$f": ...}` cua file mau tuong ung so thuc dac biet.
fn float_marker(v: &Value) -> Option<f64> {
    if let Value::Object(map) = v {
        if map.len() == 1 {
            if let Some(Value::String(s)) = map.get("$f") {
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

/// `int(float)` cua Python: cat ve 0, NaN -> ValueError, vo cung -> OverflowError.
fn trunc_float_to_i128(f: f64) -> Result<i128, &'static str> {
    if f.is_nan() {
        return Err("ValueError");
    }
    if f.is_infinite() {
        return Err("OverflowError");
    }
    // Cast f64 -> i128 trong Rust bao hoa o bien; phan ngoai dai bi clamp ngay sau.
    Ok(f as i128)
}

/// Bat dau cua cac bo chu so thap phan Unicode (category Nd), moi bo 10 chu so.
const ND_STARTS: [u32; 68] = [
    0x0030, 0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6,
    0x0C66, 0x0CE6, 0x0D66, 0x0DE6, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0,
    0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620,
    0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0, 0xFF10, 0x104A0, 0x10D30, 0x11066,
    0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0, 0x11650, 0x116C0, 0x11730,
    0x118E0, 0x11950, 0x11C50, 0x11D50, 0x11DA0, 0x11F50, 0x16A60, 0x16AC0, 0x16B50,
    0x1D7CE, 0x1D7D8, 0x1D7E2, 0x1D7EC, 0x1D7F6, 0x1E140, 0x1E2F0, 0x1E4F0, 0x1E950,
    0x1FBF0,
];

/// Gia tri 0..9 cua chu so thap phan Unicode (Python `int()` nhan moi category Nd).
fn py_decimal_digit(c: char) -> Option<u32> {
    let cp = c as u32;
    let idx = match ND_STARTS.binary_search(&cp) {
        Ok(i) => i,
        Err(0) => return None,
        Err(i) => i - 1,
    };
    let start = ND_STARTS[idx];
    if cp < start + 10 {
        Some(cp - start)
    } else {
        None
    }
}

/// `int(str)` co ban cua Python: whitespace, dau +/-, chu so thap phan, `_` giua hai chu so.
fn parse_py_int_str(s: &str) -> Result<i128, &'static str> {
    let t = py_strip(s);
    let chars: Vec<char> = t.chars().collect();
    if chars.is_empty() {
        return Err("ValueError");
    }
    let mut idx = 0usize;
    let mut neg = false;
    if chars[0] == '+' || chars[0] == '-' {
        neg = chars[0] == '-';
        idx = 1;
    }
    if idx >= chars.len() {
        return Err("ValueError");
    }
    let mut acc: i128 = 0;
    let mut digits = 0usize;
    let mut last_digit = false;
    let mut k = idx;
    while k < chars.len() {
        let c = chars[k];
        if c == '_' {
            if !last_digit {
                return Err("ValueError");
            }
            if k + 1 >= chars.len() || py_decimal_digit(chars[k + 1]).is_none() {
                return Err("ValueError");
            }
            last_digit = false;
        } else if let Some(d) = py_decimal_digit(c) {
            acc = acc.saturating_mul(10).saturating_add(d as i128);
            digits += 1;
            last_digit = true;
        } else {
            return Err("ValueError");
        }
        k += 1;
    }
    if digits == 0 {
        return Err("ValueError");
    }
    Ok(if neg { acc.saturating_neg() } else { acc })
}

/// `int(x)` cua Python tren gia tri JSON (co xu ly marker `$f`).
fn py_int(v: &Value) -> Result<i128, &'static str> {
    match v {
        Value::Null | Value::Array(_) => Err("TypeError"),
        Value::Bool(b) => Ok(if *b { 1 } else { 0 }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(i as i128)
            } else if let Some(u) = n.as_u64() {
                Ok(u as i128)
            } else if let Some(f) = n.as_f64() {
                trunc_float_to_i128(f)
            } else {
                Err("ValueError")
            }
        }
        Value::String(s) => parse_py_int_str(s),
        Value::Object(_) => {
            if let Some(f) = float_marker(v) {
                trunc_float_to_i128(f)
            } else {
                Err("TypeError")
            }
        }
    }
}

/// `bool(x)` cua Python tren gia tri JSON.
fn py_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i != 0
            } else if let Some(u) = n.as_u64() {
                u != 0
            } else if let Some(f) = n.as_f64() {
                f != 0.0
            } else {
                true
            }
        }
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(map) => {
            if let Some(f) = float_marker(v) {
                f != 0.0
            } else {
                !map.is_empty()
            }
        }
    }
}

/// Chuoi chat luong JPEG thu lan luot: `quality` roi ha dan toi 40.
pub fn _quality_chain(quality: &Value) -> Result<Vec<i64>, String> {
    let q = py_int(quality).map_err(|e| e.to_string())?;
    let start = q.clamp(1, 100) as i64;
    let mut chain = vec![start];
    for &jq in JPEG_QUALITIES.iter() {
        if jq < start {
            chain.push(jq);
        }
    }
    if chain.last().copied().unwrap_or(start) > 40 {
        chain.push(40);
    }
    Ok(chain)
}

/// Chuoi firmware o byte 8..64 cua reply sync, ket thuc bang NUL.
pub fn _decode_firmware(reply: &[u8]) -> String {
    let start = 8usize.min(reply.len());
    let end = 64usize.min(reply.len());
    let mut raw: &[u8] = if start <= end {
        &reply[start..end]
    } else {
        &[]
    };
    if let Some(pos) = raw.iter().position(|&b| b == 0) {
        raw = &raw[..pos];
    }
    let mut s = String::with_capacity(raw.len());
    for &b in raw {
        if b < 0x80 {
            s.push(b as char);
        } else {
            // `decode("ascii", "replace")`: moi byte >= 0x80 thanh mot U+FFFD.
            s.push('\u{FFFD}');
        }
    }
    py_strip(&s).to_string()
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpenOutcome {
    pub writes: Vec<Vec<u8>>,
    pub firmware: String,
}

/// Mo hinh hoa phan ghi USB cua `Screen.open()`: toi da 3 lan sync, dung khi
/// reply bat dau bang byte 10; reply cuoi phai co byte1 = 0xC8.
pub fn open(replies: &[Option<Vec<u8>>], timestamp_ms: i64) -> Result<OpenOutcome, String> {
    let mut writes: Vec<Vec<u8>> = Vec::new();
    let mut last: Option<&Vec<u8>> = None;
    let mut i = 0usize;
    while i < 3 {
        let pkt = packet(CMD_SYNC as i64, &[], timestamp_ms)?;
        writes.push(pkt);
        let reply = match replies.get(i).and_then(|r| r.as_ref()) {
            Some(r) => r,
            None => return Err("DeviceLost".to_string()),
        };
        last = Some(reply);
        if reply.first().copied() == Some(CMD_SYNC) {
            break;
        }
        i += 1;
    }
    let reply = match last {
        Some(r) => r,
        None => return Err("DeviceLost".to_string()),
    };
    if reply.len() < 2 || reply[1] != REPLY_OK {
        return Err("DeviceLost".to_string());
    }
    let firmware = _decode_firmware(reply);
    Ok(OpenOutcome { writes, firmware })
}

/// Lenh 14 dat do sang 0..100 (kep lai), doi sang thang firmware 0..102.
pub fn brightness(level: &Value, timestamp_ms: i64) -> Result<Vec<u8>, String> {
    let raw = py_int(level).map_err(|e| e.to_string())?;
    let level = raw.clamp(0, 100);
    let arg = ((level as f64) / 100.0 * CMD_BRIGHTNESS_MAX as f64) as u8;
    let pkt = packet(CMD_BRIGHTNESS as i64, &[arg], timestamp_ms)?;
    Ok(pkt)
}

/// Mot lan ghi: goi 512 byte (header uint32 BE do dai anh) noi lien blob anh.
pub fn show_landscape(blob: &[u8], cmd: i64, timestamp_ms: i64) -> Result<Vec<u8>, String> {
    let header = (blob.len() as u32).to_be_bytes();
    let mut out = packet(cmd, &header, timestamp_ms)?;
    out.extend_from_slice(blob);
    Ok(out)
}

/// Mot vong `Screen.feed`: goi 121 + chunk, roi goi 122 hoi hang doi.
pub fn feed(chunk: &[u8], last: &Value, timestamp_ms: i64) -> Result<Vec<Vec<u8>>, String> {
    if chunk.len() > MAX_CHUNK_SIZE {
        return Err("ValueError".to_string());
    }
    let mut args = Vec::with_capacity(5);
    args.extend_from_slice(&(chunk.len() as u32).to_be_bytes());
    args.push(if py_truthy(last) { 1u8 } else { 0u8 });
    let mut pkt = packet(CMD_STREAM_CHUNK as i64, &args, timestamp_ms)?;
    pkt.extend_from_slice(chunk);
    let flow = packet(CMD_STREAM_FLOW as i64, &[], timestamp_ms)?;
    Ok(vec![pkt, flow])
}

/// Lenh 122 hoi so chunk video con trong hang doi cua man.
pub fn stream_status(timestamp_ms: i64) -> Vec<u8> {
    packet_raw(CMD_STREAM_FLOW as i64, &[], timestamp_ms)
}

/// Lenh 123 dung stream. Ham thuan chi tra goi; caller quyet dinh co gui khong.
pub fn stop_stream(timestamp_ms: i64) -> Vec<u8> {
    packet_raw(CMD_STREAM_STOP as i64, &[], timestamp_ms)
}

/// Phan ghi USB cua `Screen.close()`: dang stream, con endpoint out va ghi duoc
/// thi gui 123; ghi loi hoac khong con mo thi khong co gi duoc ghi.
pub fn close(
    streaming: bool,
    ep_out_open: bool,
    write_ok: bool,
    timestamp_ms: i64,
) -> Vec<Vec<u8>> {
    if streaming && ep_out_open && write_ok {
        vec![packet_raw(CMD_STREAM_STOP as i64, &[], timestamp_ms)]
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hex_prefix(v: &[u8], n: usize) -> String {
        v[..n].iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn packet_golden_vectors() {
        let p = packet(10, &[], 0).expect("packet");
        assert_eq!(p.len(), 512);
        assert_eq!(hex_prefix(&p, 16), "3e7d4dc507d9a2156af8c661aba0a30e");
        assert_eq!(&p[510..], &[0xA1, 0x1A]);

        let mut payload = vec![0u8; 492];
        payload[..4].copy_from_slice(&26991u32.to_be_bytes());
        let p2 = packet(101, &payload, 0).expect("packet");
        assert_eq!(
            hex_prefix(&p2, 16),
            "96cd0b62e7370d33e99363c99eb3a3f5"
        );
    }


    #[test]
    fn packet_rejects_long_payload() {
        assert_eq!(packet(102, &vec![0u8; 493], 0), Err("ValueError".to_string()));
        assert!(packet(102, &vec![0u8; 492], 0).is_ok());
    }

    #[test]
    fn packet_negative_timestamp_and_cmd() {
        // stamp & 0xFFFFFFFF tuong duong mod 2^32 duong.
        let p = packet(-1, &[], -1).expect("packet");
        assert_eq!(p.len(), 512);
        assert_eq!(packet(255, &[], -1).expect("packet"), packet(-1, &[], -1).expect("packet"));
    }

    #[test]
    fn quality_chain_values() {
        assert_eq!(_quality_chain(&json!(90)).expect("q"), vec![90, 85, 80, 70, 60, 50, 40]);
        assert_eq!(_quality_chain(&json!(50)).expect("q"), vec![50, 40]);
        assert_eq!(_quality_chain(&json!(40)).expect("q"), vec![40]);
        assert_eq!(_quality_chain(&json!(0)).expect("q"), vec![1]);
        assert_eq!(_quality_chain(&json!(250)).expect("q"), vec![100, 90, 85, 80, 70, 60, 50, 40]);
        assert_eq!(_quality_chain(&json!(" 1_00 ")).expect("q"), vec![100, 90, 85, 80, 70, 60, 50, 40]);
        assert_eq!(_quality_chain(&json!(true)).expect("q"), vec![1]);
        assert_eq!(_quality_chain(&json!(90.9)).expect("q"), vec![90, 85, 80, 70, 60, 50, 40]);
        assert!(_quality_chain(&json!("1.0")).is_err());
        assert!(_quality_chain(&json!("0x10")).is_err());
        assert!(_quality_chain(&json!("_10")).is_err());
        assert!(_quality_chain(&json!("10_")).is_err());
        assert_eq!(_quality_chain(&json!("٤٠")).expect("q"), vec![40]);
        assert!(_quality_chain(&json!(null)).is_err());
        assert!(_quality_chain(&json!([])).is_err());
        assert!(_quality_chain(&json!({})).is_err());
    }

    #[test]
    fn quality_chain_special_floats() {
        assert_eq!(
            _quality_chain(&json!({"$f": "nan"})),
            Err("ValueError".to_string())
        );
        assert_eq!(
            _quality_chain(&json!({"$f": "inf"})),
            Err("OverflowError".to_string())
        );
        assert_eq!(
            _quality_chain(&json!({"$f": "-inf"})),
            Err("OverflowError".to_string())
        );
        assert_eq!(_quality_chain(&json!({"$f": "-0.0"})).expect("q"), vec![1]);
    }

    #[test]
    fn decode_firmware_short_and_bad_bytes() {
        assert_eq!(_decode_firmware(&[]), "");
        assert_eq!(_decode_firmware(&[0u8; 7]), "");
        let mut r = vec![0u8; 4];
        r.extend_from_slice(&[0u8; 4]);
        r.extend_from_slice(b" turzx_\xff1\0zz");
        assert_eq!(_decode_firmware(&r), "turzx_\u{FFFD}1");
    }

    #[test]
    fn open_syncs_once_when_reply_starts_with_cmd() {
        let mut reply = vec![0u8; 512];
        reply[0] = CMD_SYNC;
        reply[1] = REPLY_OK;
        reply[8..8 + 15].copy_from_slice(b"turzx_0001_0015");
        let out = open(&[Some(reply)], 0).expect("open");
        assert_eq!(out.writes.len(), 1);
        assert_eq!(out.firmware, "turzx_0001_0015");
        assert_eq!(out.writes[0], packet(CMD_SYNC as i64, &[], 0).expect("packet"));
    }

    #[test]
    fn open_retries_until_cmd_byte_matches() {
        let bad = vec![0u8; 512];
        let mut good = vec![0u8; 512];
        good[0] = CMD_SYNC;
        good[1] = REPLY_OK;
        let out = open(&[Some(bad), Some(good)], 1234).expect("open");
        assert_eq!(out.writes.len(), 2);
    }

    #[test]
    fn open_missing_or_bad_reply_is_device_lost() {
        assert_eq!(open(&[], 0), Err("DeviceLost".to_string()));
        assert_eq!(open(&[None], 0), Err("DeviceLost".to_string()));
        let bad = vec![0u8; 512];
        assert_eq!(
            open(&[Some(bad.clone()), Some(bad.clone()), Some(bad)], 0),
            Err("DeviceLost".to_string())
        );
        // Reply khong bat dau bang 10 nhung byte1 = 0xC8: Python thu du 3 lan roi
        // van chap nhan reply cuoi (vong lap het, kiem tra sau vong lap).
        let mut only_ok_without_cmd = vec![0u8; 512];
        only_ok_without_cmd[1] = REPLY_OK;
        let out = open(
            &[
                Some(only_ok_without_cmd.clone()),
                Some(only_ok_without_cmd.clone()),
                Some(only_ok_without_cmd),
            ],
            0,
        )
        .expect("open");
        assert_eq!(out.writes.len(), 3);
        assert_eq!(out.firmware, "");
    }

    #[test]
    fn brightness_maps_and_clamps() {
        for (level, arg) in [(json!(60), 61u8), (json!(100), 102), (json!(0), 0), (json!(250), 102), (json!(-5), 0)] {
            let p = brightness(&level, 0).expect("brightness");
            let body = packet(CMD_BRIGHTNESS as i64, &[arg], 0).expect("packet");
            assert_eq!(p, body);
        }
        assert_eq!(brightness(&json!(null), 0), Err("TypeError".to_string()));
        assert_eq!(brightness(&json!({"$f": "nan"}), 0), Err("ValueError".to_string()));
    }

    #[test]
    fn show_landscape_layout() {
        let blob = [1u8, 2, 3, 4, 5];
        let out = show_landscape(&blob, CMD_JPEG as i64, 7).expect("show");
        assert_eq!(out.len(), 512 + blob.len());
        let header = packet(CMD_JPEG as i64, &5u32.to_be_bytes(), 7).expect("packet");
        assert_eq!(&out[..512], &header[..]);
        assert_eq!(&out[512..], &blob);
    }

    #[test]
    fn feed_builds_chunk_and_flow() {
        let chunk = b"abcd";
        let ws = feed(chunk, &json!(false), 9).expect("feed");
        assert_eq!(ws.len(), 2);
        let mut args = Vec::new();
        args.extend_from_slice(&4u32.to_be_bytes());
        args.push(0u8);
        let mut expected = packet(CMD_STREAM_CHUNK as i64, &args, 9).expect("p");
        expected.extend_from_slice(chunk);
        assert_eq!(ws[0], expected);
        assert_eq!(ws[1], packet(CMD_STREAM_FLOW as i64, &[], 9).expect("p"));
        assert_eq!(
            feed(&vec![0u8; MAX_CHUNK_SIZE + 1], &json!(false), 9),
            Err("ValueError".to_string())
        );
    }

    #[test]
    fn feed_last_truthiness() {
        for (v, flag) in [
            (json!(true), 1u8),
            (json!(1), 1),
            (json!("x"), 1),
            (json!([0]), 1),
            (json!({"a": 1}), 1),
            (json!({"$f": "nan"}), 1),
            (json!(false), 0),
            (json!(0), 0),
            (json!(-0.0), 0),
            (json!(0.0), 0),
            (json!(""), 0),
            (json!([]), 0),
            (json!({}), 0),
            (json!(null), 0),
            (json!({"$f": "-0.0"}), 0),
        ] {
            let ws = feed(b"a", &v, 0).expect("feed");
            let mut args = Vec::new();
            args.extend_from_slice(&1u32.to_be_bytes());
            args.push(flag);
            let mut expected = packet(CMD_STREAM_CHUNK as i64, &args, 0).expect("p");
            expected.extend_from_slice(b"a");
            assert_eq!(ws[0], expected, "truthiness cua {v}");
        }
    }

    #[test]
    fn close_rules() {
        assert_eq!(close(true, true, true, 5), vec![stop_stream(5)]);
        assert!(close(true, true, false, 5).is_empty());
        assert!(close(true, false, true, 5).is_empty());
        assert!(close(false, true, true, 5).is_empty());
    }

    #[test]
    fn ms_since_midnight_utc() {
        assert_eq!(ms_since_midnight(0.0, 0), 0);
        assert_eq!(ms_since_midnight(-0.5, 0), 86_399_500);
        assert_eq!(ms_since_midnight(1234567890.123, 0), 84_690_122);
        assert_eq!(ms_since_midnight(0.0, 25200), 25_200_000);
        assert_eq!(ms_since_midnight(86399.999, -19800), 66_599_998);
    }
}
