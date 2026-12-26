//! LED Aura cua main (ASUS Aura USB) - port `aura_mb.py` (task 47).
//!
//! Gom: `AuraMainboard` (do thiet bi, mo/dong, `_write`, `_ask`, set_effect,
//! commit, direct, _colors, apply_cfg, _apply_cfg_aula3, sync_cfg, identify,
//! cac ham chon cong), `MbTempRunner` (vong theo nhiet/Lang kinh/hieu ung
//! phan mem, khoa giua runner va lenh nguoi dung), `windows_dynamic_lighting`
//! (phan quyet dinh thuan + doc registry chi doc tren Windows).
//!
//! Goi tin va cac ham thuan dung `astryx_core::aura::eval`; moi byte ra thiet
//! bi qua `WriteGate::check(DeviceKind::MbLed)`.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle, ThreadId};
use std::time::{Duration, Instant};

use astryx_core::aura;
use serde_json::{json, Value};

use crate::io::{Clock, DeviceKind, HidBus, HidDev, HidInfo, IoError, WriteGate};

// ============================================================ hang so =======

pub const ASUS_VID: u16 = 0x0B05;
pub const AURA_USAGE_PAGE: u16 = 0xFF72;
pub const KNOWN_PIDS: [u16; 9] = [
    0x1BED, 0x1AA6, 0x19AF, 0x1939, 0x18F3, 0x1867, 0x1872, 0x18A3, 0x18A5,
];
pub const LCD_PIDS: [u16; 2] = [0x1D93, 0x1C83];

pub const LIGHTING_REG_PATH: &str = r"Software\Microsoft\Lighting";
pub const AURA_REG_ID: &str = "VID_0B05&PID_1BED";

pub const MODE_OFF: u8 = 0x00;
pub const MODE_DIRECT: u8 = 0xFF;
const PRISM_PERIOD: f64 = 4.0;
const PRISM_FPS: f64 = 20.0;
const PRISM_LEDS_MIN: i64 = 60;
const STATIC_RESEND: f64 = 1.0;
const REOPEN_BACKOFF_MIN: f64 = 1.0;
const REOPEN_BACKOFF_MAX: f64 = 30.0;
const TEMP_SOURCES: [&str; 4] = ["cpu", "gpu", "water", "max"];
const PORT_IDS: [&str; 4] = ["g1", "g2", "g3", "g4"];

// ============================================================ loi ===========

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuraError {
    /// `AuraError` cua ban Python.
    Message(String),
    /// Loi tu `astryx_core::aura` (ValueError/TypeError/KeyError...).
    Core { kind: &'static str, msg: String },
    /// Loi thiet bi (tuong ung OSError cua hidapi).
    Io(IoError),
    /// Khoa ghi `DeviceKind::MbLed` dang dong.
    WriteLocked(DeviceKind),
}

impl AuraError {
    /// Ten loai loi trung ten lop ngoai le cua ban Python.
    pub fn kind(&self) -> &'static str {
        match self {
            AuraError::Message(_) => "AuraError",
            AuraError::Core { kind, .. } => kind,
            AuraError::Io(_) => "OSError",
            AuraError::WriteLocked(_) => "WriteLocked",
        }
    }

    pub fn message(&self) -> String {
        match self {
            AuraError::Message(s) => s.clone(),
            AuraError::Core { msg, .. } => msg.clone(),
            AuraError::Io(e) => e.to_string(),
            AuraError::WriteLocked(k) => IoError::WriteLocked(*k).to_string(),
        }
    }

    fn core(kind: &'static str, msg: impl Into<String>) -> AuraError {
        AuraError::Core { kind, msg: msg.into() }
    }
}

impl fmt::Display for AuraError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for AuraError {}

impl From<IoError> for AuraError {
    fn from(e: IoError) -> AuraError {
        match e {
            IoError::WriteLocked(k) => AuraError::WriteLocked(k),
            other => AuraError::Io(other),
        }
    }
}

impl From<aura::Error> for AuraError {
    fn from(e: aura::Error) -> AuraError {
        AuraError::Core { kind: e.kind, msg: e.msg }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ============================================================ JSON / core ===

fn core_eval(name: &str, mut args: Vec<Value>) -> Result<Value, AuraError> {
    aura::eval(name, &mut args).map_err(AuraError::from)
}

fn json_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn py_float(v: &Value) -> Result<f64, AuraError> {
    match v {
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n
            .as_f64()
            .ok_or_else(|| AuraError::core("ValueError", "float khong hop le")),
        Value::String(s) => {
            let t = s.trim();
            t.parse::<f64>()
                .map_err(|_| AuraError::core("ValueError", format!("could not convert string to float: '{s}'")))
        }
        _ => Err(AuraError::core("TypeError", "float() khong hop le")),
    }
}

fn py_int(v: &Value) -> Result<i64, AuraError> {
    match v {
        Value::Bool(b) => Ok(if *b { 1 } else { 0 }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(i)
            } else if let Some(f) = n.as_f64() {
                Ok(f.trunc() as i64)
            } else {
                Err(AuraError::core("ValueError", "int khong hop le"))
            }
        }
        Value::String(s) => {
            let t = s.trim();
            t.parse::<i64>()
                .map_err(|_| AuraError::core("ValueError", format!("invalid literal for int(): '{s}'")))
        }
        _ => Err(AuraError::core("TypeError", "int() khong hop le")),
    }
}

fn value_to_py_str(v: &Value) -> String {
    match v {
        Value::Null => "None".to_string(),
        Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if b.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(b.len() / 2);
    let nib = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let mut i = 0usize;
    while i < b.len() {
        let hi = nib(b[i])?;
        let lo = nib(b[i + 1])?;
        out.push((hi << 4) | lo);
        i += 2;
    }
    Some(out)
}

fn frames_from_value(v: &Value) -> Result<Vec<Vec<u8>>, AuraError> {
    let arr = v
        .as_array()
        .ok_or_else(|| AuraError::Message("dữ liệu gói không hợp lệ".to_string()))?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let hex = item
            .get("$b")
            .and_then(Value::as_str)
            .ok_or_else(|| AuraError::Message("thiếu dữ liệu gói".to_string()))?;
        let bytes =
            hex_decode(hex).ok_or_else(|| AuraError::Message("dữ liệu gói không hợp lệ".to_string()))?;
        out.push(bytes);
    }
    Ok(out)
}

fn rgb_from_value(v: &Value) -> Result<[u8; 3], AuraError> {
    let arr = v
        .as_array()
        .ok_or_else(|| AuraError::core("TypeError", "mau RGB khong hop le"))?;
    if arr.len() < 3 {
        return Err(AuraError::core("ValueError", "unpack can 3"));
    }
    let mut out = [0u8; 3];
    for i in 0..3 {
        let x = py_int(&arr[i])?;
        if !(0..=255).contains(&x) {
            return Err(AuraError::core("ValueError", "bytes must be in range(0, 256)"));
        }
        out[i] = x as u8;
    }
    Ok(out)
}

fn rgb_i64_from_value(v: &Value) -> Result<[i64; 3], AuraError> {
    let arr = v
        .as_array()
        .ok_or_else(|| AuraError::core("TypeError", "mau RGB khong hop le"))?;
    if arr.len() < 3 {
        return Err(AuraError::core("ValueError", "unpack can 3"));
    }
    let mut out = [0i64; 3];
    for i in 0..3 {
        out[i] = py_int(&arr[i])?;
    }
    Ok(out)
}

fn colors_from_value(v: &Value) -> Result<Vec<[u8; 3]>, AuraError> {
    let arr = v
        .as_array()
        .ok_or_else(|| AuraError::core("TypeError", "danh sach mau khong hop le"))?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        out.push(rgb_from_value(item)?);
    }
    Ok(out)
}

fn strings_from_value(v: &Value) -> Result<Vec<String>, AuraError> {
    let arr = v
        .as_array()
        .ok_or_else(|| AuraError::core("TypeError", "danh sach chuoi khong hop le"))?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let s = item
            .as_str()
            .ok_or_else(|| AuraError::core("TypeError", "chuoi khong hop le"))?;
        out.push(s.to_string());
    }
    Ok(out)
}

fn dev_json(inner: &AuraInner) -> Value {
    json!({
        "fw": inner.fw,
        "n_argb": n_argb_of(inner),
        "mb_leds": mb_leds_of(inner),
        "effect_base": inner.effect_base,
    })
}

fn n_argb_of(inner: &AuraInner) -> i64 {
    if inner.table.len() > 0x02 {
        inner.table[0x02] as i64
    } else {
        0
    }
}

fn mb_leds_of(inner: &AuraInner) -> i64 {
    if inner.table.len() > 0x1B {
        inner.table[0x1B] as i64
    } else {
        0
    }
}

fn effect_channel_of(inner: &AuraInner, ch: i64) -> Result<i64, AuraError> {
    if let Some(base) = inner.effect_base {
        return ch
            .checked_add(base)
            .ok_or_else(|| AuraError::core("OverflowError", "effect_base qua lon"));
    }
    let v = core_eval(
        "effect_of",
        vec![json!(ch), json!(inner.fw), json!(mb_leds_of(inner))],
    )?;
    py_int(&v)
}

fn effect_channels_of(inner: &AuraInner, eff: i64) -> Vec<i64> {
    if inner.effect_base.is_none() && inner.fw.starts_with("AULA3-") && eff == 2 {
        vec![0, 1, 2]
    } else {
        vec![eff]
    }
}

fn color_slot_of(inner: &AuraInner, ch: i64) -> i64 {
    if inner.fw.starts_with("AULA3-") {
        ch
    } else {
        mb_leds_of(inner) + ch
    }
}

// ============================================================ candidates ====

fn aura_candidates(bus: &dyn HidBus) -> Result<Vec<HidInfo>, AuraError> {
    let devs = bus.enumerate(ASUS_VID, 0).map_err(AuraError::from)?;
    let mut out: Vec<HidInfo> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let add = |d: &HidInfo, out: &mut Vec<HidInfo>, seen: &mut Vec<String>| {
        if !seen.iter().any(|p| p == &d.path) {
            seen.push(d.path.clone());
            out.push(d.clone());
        }
    };
    // Bo Aura rieng, dung usage page
    for d in &devs {
        if KNOWN_PIDS.contains(&d.pid) && d.usage_page == AURA_USAGE_PAGE {
            add(d, &mut out, &mut seen);
        }
    }
    for d in &devs {
        if KNOWN_PIDS.contains(&d.pid) {
            add(d, &mut out, &mut seen);
        }
    }
    for d in &devs {
        if d.usage_page == AURA_USAGE_PAGE && !LCD_PIDS.contains(&d.pid) {
            add(d, &mut out, &mut seen);
        }
    }
    // Cuoi cung: man LCD (co the chung bo dieu khien)
    for d in &devs {
        if LCD_PIDS.contains(&d.pid) && d.usage_page == AURA_USAGE_PAGE {
            add(d, &mut out, &mut seen);
        }
    }
    Ok(out)
}

/// `AuraMainboard.candidates()` cua ban Python.
pub fn candidates(bus: &dyn HidBus) -> Result<Vec<HidInfo>, AuraError> {
    aura_candidates(bus)
}

// ============================================================ AuraMainboard =

struct AuraInner {
    dev: Option<Box<dyn HidDev>>,
    fw: String,
    table: Vec<u8>,
    pid: Option<u16>,
    effect_base: Option<i64>,
    pause_temp: bool,
}

/// Bo dieu khien LED Aura USB cua main.
///
/// Cac phuong thuc lay `&self`; khoa `op_lock` tuan tu hoa chuoi lenh (nhu
/// `_op_guard`), khoa `inner` bao ve thiet bi/gia tri nhu lai.
pub struct AuraMainboard {
    bus: Box<dyn HidBus>,
    gate: WriteGate,
    clock: Arc<dyn Clock>,
    log: Box<dyn Fn(&str) + Send + Sync>,
    inner: Mutex<AuraInner>,
    op_lock: Mutex<()>,
}

impl AuraMainboard {
    pub fn new(
        bus: Box<dyn HidBus>,
        gate: WriteGate,
        clock: Arc<dyn Clock>,
        log: Box<dyn Fn(&str) + Send + Sync>,
    ) -> AuraMainboard {
        AuraMainboard {
            bus,
            gate,
            clock,
            log,
            inner: Mutex::new(AuraInner {
                dev: None,
                fw: String::new(),
                table: Vec::new(),
                pid: None,
                effect_base: None,
                pause_temp: false,
            }),
            op_lock: Mutex::new(()),
        }
    }

    fn require_gate(&self) -> Result<(), AuraError> {
        self.gate.check(DeviceKind::MbLed).map_err(AuraError::from)
    }

    pub fn candidates(&self) -> Result<Vec<HidInfo>, AuraError> {
        aura_candidates(self.bus.as_ref())
    }

    pub fn is_open(&self) -> bool {
        lock(&self.inner).dev.is_some()
    }

    pub fn fw(&self) -> String {
        lock(&self.inner).fw.clone()
    }

    pub fn pid(&self) -> Option<u16> {
        lock(&self.inner).pid
    }

    pub fn n_argb(&self) -> i64 {
        n_argb_of(&lock(&self.inner))
    }

    pub fn mb_leds(&self) -> i64 {
        mb_leds_of(&lock(&self.inner))
    }

    pub fn table(&self) -> Vec<u8> {
        lock(&self.inner).table.clone()
    }

    pub fn table_hex(&self) -> String {
        let t = lock(&self.inner).table.clone();
        let mut parts: Vec<String> = Vec::new();
        let mut i = 0usize;
        while i < t.len() {
            let end = (i + 6).min(t.len());
            let s: Vec<String> = t[i..end].iter().map(|b| format!("{b:02X}")).collect();
            parts.push(s.join(" "));
            i += 6;
        }
        parts.join(" | ")
    }

    pub fn effect_base(&self) -> Option<i64> {
        lock(&self.inner).effect_base
    }

    pub fn pause_temp(&self) -> bool {
        lock(&self.inner).pause_temp
    }

    pub fn set_pause_temp(&self, v: bool) {
        lock(&self.inner).pause_temp = v;
    }

    // ---------- mo / dong ----------

    pub fn open(&self) -> Result<(), AuraError> {
        let _op = lock(&self.op_lock);
        let mut inner = lock(&self.inner);
        self.open_locked(&mut inner)
    }

    fn open_locked(&self, inner: &mut AuraInner) -> Result<(), AuraError> {
        self.require_gate()?;
        if inner.dev.is_some() {
            return Ok(());
        }
        let cands = aura_candidates(self.bus.as_ref())?;
        if cands.is_empty() {
            return Err(AuraError::Message(
                "Không thấy bộ điều khiển Aura (VID 0B05, usage FF72). Tắt Armoury Crate / LightingService rồi thử lại."
                    .to_string(),
            ));
        }
        let mut errs: Vec<String> = Vec::new();
        for d in cands {
            match self.open_candidate_locked(inner, &d) {
                Ok(()) => return Ok(()),
                Err(e) => {
                    errs.push(format!("{:04X}: {}", d.pid, e.message()));
                    inner.dev = None;
                }
            }
        }
        Err(AuraError::Message(format!(
            "Không mở được bộ Aura: {}",
            errs.join(" | ")
        )))
    }

    fn open_candidate_locked(
        &self,
        inner: &mut AuraInner,
        d: &HidInfo,
    ) -> Result<(), AuraError> {
        let dev = self.bus.open(&d.path, DeviceKind::MbLed).map_err(AuraError::from)?;
        inner.dev = Some(dev);
        let fw_reply = self.ask_locked(inner, 0x82, 0x02, 600)?;
        let Some(fw_r) = fw_reply else {
            return Err(AuraError::Message("không trả lời lệnh firmware".to_string()));
        };
        let start = 2usize.min(fw_r.len());
        let end = 18usize.min(fw_r.len());
        let raw = if end > start { &fw_r[start..end] } else { &[][..] };
        let cut = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
        let mut fw = String::new();
        for b in &raw[..cut] {
            if *b < 0x80 {
                fw.push(*b as char);
            } else {
                fw.push('\u{FFFD}');
            }
        }
        inner.fw = fw;
        if !inner.fw.starts_with("AU") {
            return Err(AuraError::Message(format!("firmware lạ '{}'", inner.fw)));
        }
        let tb_reply = self.ask_locked(inner, 0xB0, 0x30, 600)?;
        let Some(tb_r) = tb_reply else {
            return Err(AuraError::Message("không đọc được bảng cấu hình".to_string()));
        };
        let tstart = 4usize.min(tb_r.len());
        let tend = 64usize.min(tb_r.len());
        inner.table = if tend > tstart {
            tb_r[tstart..tend].to_vec()
        } else {
            Vec::new()
        };
        inner.pid = Some(d.pid);
        let msg = format!(
            "LED main: mở Aura {:04X} · firmware {} · {} cổng ARGB · {} LED on-board",
            d.pid,
            inner.fw,
            n_argb_of(inner),
            mb_leds_of(inner)
        );
        (self.log)(&msg);
        Ok(())
    }

    pub fn close(&self) {
        let _op = lock(&self.op_lock);
        let mut inner = lock(&self.inner);
        close_locked(&mut inner);
    }

    // ---------- goi tin ----------

    fn write_frame_locked(&self, inner: &mut AuraInner, frame: &[u8]) -> Result<(), AuraError> {
        self.require_gate()?;
        let Some(dev) = inner.dev.as_mut() else {
            return Err(AuraError::Message("Chưa mở bộ Aura".to_string()));
        };
        let mut buf = [0u8; 65];
        let n = frame.len().min(65);
        buf[..n].copy_from_slice(&frame[..n]);
        dev.write(&buf).map_err(AuraError::from)?;
        Ok(())
    }

    fn write_body_locked(&self, inner: &mut AuraInner, body: &[u8]) -> Result<(), AuraError> {
        self.require_gate()?;
        let mut frame = [0u8; 65];
        frame[0] = 0xEC;
        let n = body.len().min(64);
        frame[1..1 + n].copy_from_slice(&body[..n]);
        self.write_frame_locked(inner, &frame)
    }

    /// Nhu `_write(body)` nhung body kieu int Python (co the vuot 255 -> ValueError
    /// truoc khi gui, giong ban Python).
    fn write_body_checked_locked(
        &self,
        inner: &mut AuraInner,
        body: &[i64],
    ) -> Result<(), AuraError> {
        self.require_gate()?;
        let mut bytes: Vec<u8> = Vec::with_capacity(body.len());
        for v in body {
            if !(0..=255).contains(v) {
                return Err(AuraError::core("ValueError", "bytes must be in range(0, 256)"));
            }
            bytes.push(*v as u8);
        }
        self.write_body_locked(inner, &bytes)
    }

    fn write_frames_locked(
        &self,
        inner: &mut AuraInner,
        frames: &[Vec<u8>],
    ) -> Result<(), AuraError> {
        for f in frames {
            self.write_frame_locked(inner, f)?;
        }
        Ok(())
    }

    /// `_write(body)` cua ban Python.
    pub fn write_body(&self, body: &[u8]) -> Result<(), AuraError> {
        self.require_gate()?;
        let mut inner = lock(&self.inner);
        self.write_body_locked(&mut inner, body)
    }

    fn ask_locked(
        &self,
        inner: &mut AuraInner,
        cmd: u8,
        reply: u8,
        timeout_ms: u64,
    ) -> Result<Option<Vec<u8>>, AuraError> {
        self.write_body_locked(inner, &[cmd])?;
        let end = self.clock.monotonic() + timeout_ms as f64 / 1000.0;
        while self.clock.monotonic() < end {
            let Some(dev) = inner.dev.as_mut() else {
                return Err(AuraError::Message("Chưa mở bộ Aura".to_string()));
            };
            let r = dev.read(65, 100).map_err(AuraError::from)?;
            if r.is_empty() {
                continue;
            }
            let mut r = r;
            if r[0] != 0xEC {
                // mot so ban hidapi bo report id
                r.insert(0, 0xEC);
            }
            if r.len() > 1 && r[1] == reply {
                return Ok(Some(r));
            }
        }
        Ok(None)
    }

    /// `_ask(cmd, reply, timeout)` cua ban Python.
    pub fn ask(
        &self,
        cmd: u8,
        reply: u8,
        timeout_ms: u64,
    ) -> Result<Option<Vec<u8>>, AuraError> {
        let mut inner = lock(&self.inner);
        self.ask_locked(&mut inner, cmd, reply, timeout_ms)
    }

    // ---------- hieu ung / mau ----------

    /// `effect_channel(ch)` cua ban Python.
    pub fn effect_channel(&self, ch: i64) -> Result<i64, AuraError> {
        let inner = lock(&self.inner);
        effect_channel_of(&inner, ch)
    }

    /// Cac kenh 0x35 can gui cho nhom hieu ung `eff` (AULA3: nhom 2 can 0,1,2).
    pub fn effect_channels(&self, eff: i64) -> Vec<i64> {
        let inner = lock(&self.inner);
        effect_channels_of(&inner, eff)
    }

    pub fn color_slot(&self, ch: i64) -> i64 {
        let inner = lock(&self.inner);
        color_slot_of(&inner, ch)
    }

    fn set_effect_locked(
        &self,
        inner: &mut AuraInner,
        ch: i64,
        mode: u8,
        rgb: [u8; 3],
    ) -> Result<(), AuraError> {
        self.require_gate()?;
        let eff = effect_channel_of(inner, ch)?;
        for e_ in effect_channels_of(inner, eff) {
            self.write_body_checked_locked(inner, &[0x35, e_, 0, 0, mode as i64])?;
        }
        if mode == MODE_OFF || mode == MODE_DIRECT {
            return Ok(());
        }
        let slot = color_slot_of(inner, ch);
        if slot > 19 {
            return Ok(());
        }
        if slot < 0 {
            return Err(AuraError::core("ValueError", "negative shift count"));
        }
        let mask: i128 = 1i128 << (slot as u32);
        let mut body = [0i64; 64];
        body[0] = 0x36;
        body[1] = (mask >> 8) as i64;
        body[2] = (mask & 0xFF) as i64;
        body[3] = 0;
        let start = 4 + 3 * slot as usize;
        body[start] = rgb[0] as i64;
        body[start + 1] = rgb[1] as i64;
        body[start + 2] = rgb[2] as i64;
        self.write_body_checked_locked(inner, &body)
    }

    pub fn set_effect(&self, ch: i64, mode: u8, rgb: [u8; 3]) -> Result<(), AuraError> {
        self.require_gate()?;
        let _op = lock(&self.op_lock);
        let mut inner = lock(&self.inner);
        self.set_effect_locked(&mut inner, ch, mode, rgb)
    }

    fn commit_locked(&self, inner: &mut AuraInner) -> Result<(), AuraError> {
        self.require_gate()?;
        let dev = dev_json(inner);
        let mut args = vec![dev];
        let out = aura::eval("commit", &mut args).map_err(AuraError::from)?;
        let frames = frames_from_value(&out)?;
        self.write_frames_locked(inner, &frames)
    }

    pub fn commit(&self) -> Result<(), AuraError> {
        self.require_gate()?;
        let _op = lock(&self.op_lock);
        let mut inner = lock(&self.inner);
        self.commit_locked(&mut inner)
    }

    fn direct_locked(
        &self,
        inner: &mut AuraInner,
        ch: i64,
        colors: &[[u8; 3]],
    ) -> Result<(), AuraError> {
        self.require_gate()?;
        let dev = dev_json(inner);
        let colors_val: Vec<Value> = colors
            .iter()
            .map(|c| json!([c[0], c[1], c[2]]))
            .collect();
        let mut args = vec![dev, json!(ch), Value::Array(colors_val)];
        let out = aura::eval("direct", &mut args).map_err(AuraError::from)?;
        let frames = frames_from_value(&out)?;
        self.write_frames_locked(inner, &frames)
    }

    /// Gui mau tung LED (che do Direct, khong luu).
    pub fn direct(&self, ch: i64, colors: &[[u8; 3]]) -> Result<(), AuraError> {
        self.require_gate()?;
        let _op = lock(&self.op_lock);
        let mut inner = lock(&self.inner);
        self.direct_locked(&mut inner, ch, colors)
    }

    fn colors_locked(
        &self,
        inner: &mut AuraInner,
        slots: &[(i64, [u8; 3])],
    ) -> Result<(), AuraError> {
        self.require_gate()?;
        // Ban Python: doi tuong phai mo moi _write; khi chua mo thi _write bao
        // AuraError truoc ca khi byte cua mask vuot 255 (slot >= 16).
        if inner.dev.is_none() && slots.iter().any(|(s, _)| (0..=19).contains(s)) {
            return Err(AuraError::Message("Chưa mở bộ Aura".to_string()));
        }
        let dev = dev_json(inner);
        let slots_val: Vec<Value> = slots
            .iter()
            .map(|(slot, c)| json!([*slot, [c[0], c[1], c[2]]]))
            .collect();
        let mut args = vec![dev, Value::Array(slots_val)];
        let out = aura::eval("_colors", &mut args).map_err(AuraError::from)?;
        let frames = frames_from_value(&out)?;
        self.write_frames_locked(inner, &frames)
    }

    /// `_colors(slots)` cua ban Python.
    pub fn colors(&self, slots: &[(i64, [u8; 3])]) -> Result<(), AuraError> {
        self.require_gate()?;
        let mut inner = lock(&self.inner);
        self.colors_locked(&mut inner, slots)
    }

    // ---------- cau hinh ----------

    /// `sync_cfg(m)` cua ban Python: them n_argb/fw vao `m`, dat effect_base.
    pub fn sync_cfg(&self, m: &mut Value) -> Result<(), AuraError> {
        let mut inner = lock(&self.inner);
        let dev = dev_json(&inner);
        let mut args = vec![dev, m.clone()];
        let eb = aura::eval("sync_cfg", &mut args).map_err(AuraError::from)?;
        *m = args[1].clone();
        inner.effect_base = match &eb {
            Value::Null => None,
            _ => Some(py_int(&eb)?),
        };
        Ok(())
    }

    /// `apply_cfg(m, only=None, commit=True)` cua ban Python.
    pub fn apply_cfg(
        &self,
        m: &mut Value,
        only: Option<&[&str]>,
        commit: bool,
    ) -> Result<Vec<String>, AuraError> {
        let only_val = match only {
            None => Value::Null,
            Some(list) => Value::Array(list.iter().map(|s| Value::String((*s).to_string())).collect()),
        };
        self.apply_cfg_value(m, &only_val, commit)
    }

    fn apply_cfg_value(
        &self,
        m: &mut Value,
        only_val: &Value,
        commit: bool,
    ) -> Result<Vec<String>, AuraError> {
        self.require_gate()?;
        let _op = lock(&self.op_lock);
        let mut inner = lock(&self.inner);
        self.open_locked(&mut inner)?;
        // sync_cfg truoc (cap nhat m va effect_base)
        {
            let dev = dev_json(&inner);
            let mut args = vec![dev, m.clone()];
            let eb = aura::eval("sync_cfg", &mut args).map_err(AuraError::from)?;
            *m = args[1].clone();
            inner.effect_base = match &eb {
                Value::Null => None,
                _ => Some(py_int(&eb)?),
            };
        }
        let dev = dev_json(&inner);
        let mut args = vec![dev, m.clone(), only_val.clone(), Value::Bool(commit)];
        let out = aura::eval("apply_cfg", &mut args).map_err(AuraError::from)?;
        *m = args[1].clone();
        let frames = frames_from_value(
            out.get("frames")
                .ok_or_else(|| AuraError::Message("thiếu frames".to_string()))?,
        )?;
        let lines = strings_from_value(
            out.get("lines")
                .ok_or_else(|| AuraError::Message("thiếu lines".to_string()))?,
        )?;
        self.write_frames_locked(&mut inner, &frames)?;
        Ok(lines)
    }

    /// `_apply_cfg_aula3(m)` cua ban Python.
    pub fn apply_cfg_aula3(&self, m: &Value) -> Result<Vec<String>, AuraError> {
        self.require_gate()?;
        let _op = lock(&self.op_lock);
        let mut inner = lock(&self.inner);
        let dev = dev_json(&inner);
        let mut args = vec![dev, m.clone()];
        let out = aura::eval("_apply_cfg_aula3", &mut args).map_err(AuraError::from)?;
        let frames = frames_from_value(
            out.get("frames")
                .ok_or_else(|| AuraError::Message("thiếu frames".to_string()))?,
        )?;
        let lines = strings_from_value(
            out.get("lines")
                .ok_or_else(|| AuraError::Message("thiếu lines".to_string()))?,
        )?;
        self.write_frames_locked(&mut inner, &frames)?;
        Ok(lines)
    }

    /// `identify(ch, n=60)`: nhay trang 3 lan tren kenh `ch`.
    pub fn identify(&self, ch: i64, n: usize) -> Result<(), AuraError> {
        self.require_gate()?;
        let _op = lock(&self.op_lock);
        {
            let mut inner = lock(&self.inner);
            self.open_locked(&mut inner)?;
            inner.pause_temp = true;
        }
        let result = (|| -> Result<(), AuraError> {
            {
                let mut inner = lock(&self.inner);
                self.set_effect_locked(&mut inner, ch, MODE_DIRECT, [0, 0, 0])?;
            }
            let mut white: Vec<[u8; 3]> = Vec::new();
            let mut black: Vec<[u8; 3]> = Vec::new();
            white
                .try_reserve(n)
                .map_err(|_| AuraError::Message("hết bộ nhớ".to_string()))?;
            black
                .try_reserve(n)
                .map_err(|_| AuraError::Message("hết bộ nhớ".to_string()))?;
            white.resize(n, [255, 255, 255]);
            black.resize(n, [0, 0, 0]);
            for _ in 0..3 {
                {
                    let mut inner = lock(&self.inner);
                    self.direct_locked(&mut inner, ch, &white)?;
                }
                self.clock.sleep(0.35);
                {
                    let mut inner = lock(&self.inner);
                    self.direct_locked(&mut inner, ch, &black)?;
                }
                self.clock.sleep(0.25);
            }
            Ok(())
        })();
        {
            let mut inner = lock(&self.inner);
            inner.pause_temp = false;
        }
        result
    }

    /// `_darken_pairs(m, ids)` cua runner: cong cung nhom kenh hieu ung -> den/mau tinh.
    /// Nuot moi loi nhu ban Python (`try/except pass`).
    pub fn darken_pairs(&self, m: &Value, ids: &[String]) {
        // Ban Python goi `aura.direct` tung cong (moi lan deu qua _op_guard);
        // giu op_lock suot ca lo de khong chen goi vao chuoi.
        let _op = lock(&self.op_lock);
        let mut inner = lock(&self.inner);
        let dev = dev_json(&inner);
        let ids_val = Value::Array(ids.iter().map(|s| Value::String(s.clone())).collect());
        let mut args = vec![dev, m.clone(), ids_val];
        let Ok(out) = aura::eval("_darken_pairs", &mut args) else {
            return;
        };
        let Ok(frames) = frames_from_value(&out) else {
            return;
        };
        for f in &frames {
            if self.write_frame_locked(&mut inner, f).is_err() {
                break;
            }
        }
    }
}

fn close_locked(inner: &mut AuraInner) {
    let _ = inner.dev.take();
}

// ============================================================ ham chon cong

/// `temp_ports(m)` cua ban Python.
pub fn temp_ports(m: &Value) -> Result<Vec<String>, AuraError> {
    let out = core_eval("temp_ports", vec![m.clone()])?;
    strings_from_value(&out)
}

pub fn prism_ports(m: &Value) -> Result<Vec<String>, AuraError> {
    let out = core_eval("prism_ports", vec![m.clone()])?;
    strings_from_value(&out)
}

pub fn sw_ports(m: &Value) -> Result<Vec<String>, AuraError> {
    let out = core_eval("sw_ports", vec![m.clone()])?;
    strings_from_value(&out)
}

/// Cong do luong nen ve: AULA3 -> moi cong dang bat; firmware khac -> TEMP/PRISM.
pub fn app_ports(m: &Value, fw: &Value) -> Result<Vec<String>, AuraError> {
    let out = core_eval("app_ports", vec![m.clone(), fw.clone()])?;
    strings_from_value(&out)
}

pub fn needs_runner(m: &Value, fw: &Value) -> Result<bool, AuraError> {
    let out = core_eval("needs_runner", vec![m.clone(), fw.clone()])?;
    Ok(out.as_bool().unwrap_or(false))
}

// ============================================================ runner ========

/// Mot mau callback cua runner (t/ema None voi Lang kinh).
#[derive(Clone, Debug, PartialEq)]
pub struct TempSample {
    pub t: Option<f64>,
    pub ema: Option<f64>,
    pub rgb: (u8, u8, u8),
    pub source: String,
    pub alarm: bool,
}

struct LoopState {
    initialized: bool,
    done: bool,
    ema: Option<f64>,
    last_state: Option<Value>,
    last_write: f64,
    last_t: Option<f64>,
    last_src: String,
    initial_src: String,
    errs: u32,
    entered: HashSet<i64>,
    last_err: Option<String>,
    reopen_at: Option<f64>,
    backoff: f64,
    started_log: bool,
    last_sig: HashMap<String, Value>,
    last_sent_at: HashMap<String, f64>,
    anchor: f64,
}

impl LoopState {
    fn new() -> LoopState {
        LoopState {
            initialized: false,
            done: false,
            ema: None,
            last_state: None,
            last_write: 0.0,
            last_t: None,
            last_src: "cpu".to_string(),
            initial_src: "cpu".to_string(),
            errs: 0,
            entered: HashSet::new(),
            last_err: None,
            reopen_at: None,
            backoff: REOPEN_BACKOFF_MIN,
            started_log: false,
            last_sig: HashMap::new(),
            last_sent_at: HashMap::new(),
            anchor: 0.0,
        }
    }
}

struct Control {
    thread: Option<JoinHandle<()>>,
    stop: Option<Arc<AtomicBool>>,
    generation: u64,
    restart_pending: bool,
    finished: bool,
    worker_id: Option<ThreadId>,
}

struct RunnerInner {
    aura: Arc<AuraMainboard>,
    cfg_get: Box<dyn Fn() -> Value + Send + Sync>,
    read_temp: Box<dyn Fn(&str) -> Option<f64> + Send + Sync>,
    log: Box<dyn Fn(&str) + Send + Sync>,
    clock: Arc<dyn Clock>,
    water_alarm: Option<Box<dyn Fn() -> bool + Send + Sync>>,
    on_sample: Option<Box<dyn Fn(&TempSample) + Send + Sync>>,
    force: AtomicBool,
    loop_state: Mutex<LoopState>,
    ctl: Mutex<Control>,
    cv: Condvar,
    stop_timeout_bits: AtomicU64,
}

/// `MbTempRunner` cua ban Python: ve LED main bang lenh Direct theo nhiet /
/// Lang kinh / hieu ung phan mem.
#[derive(Clone)]
pub struct MbTempRunner {
    inner: Arc<RunnerInner>,
}

impl MbTempRunner {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        aura: Arc<AuraMainboard>,
        cfg_get: Box<dyn Fn() -> Value + Send + Sync>,
        read_temp: Box<dyn Fn(&str) -> Option<f64> + Send + Sync>,
        log: Box<dyn Fn(&str) + Send + Sync>,
        clock: Arc<dyn Clock>,
        water_alarm: Option<Box<dyn Fn() -> bool + Send + Sync>>,
        on_sample: Option<Box<dyn Fn(&TempSample) + Send + Sync>>,
    ) -> MbTempRunner {
        MbTempRunner {
            inner: Arc::new(RunnerInner {
                aura,
                cfg_get,
                read_temp,
                log,
                clock,
                water_alarm,
                on_sample,
                force: AtomicBool::new(false),
                loop_state: Mutex::new(LoopState::new()),
                ctl: Mutex::new(Control {
                    thread: None,
                    stop: None,
                    generation: 0,
                    restart_pending: false,
                    finished: true,
                    worker_id: None,
                }),
                cv: Condvar::new(),
                stop_timeout_bits: AtomicU64::new(3.0f64.to_bits()),
            }),
        }
    }

    pub fn new_simple(
        aura: Arc<AuraMainboard>,
        cfg_get: Box<dyn Fn() -> Value + Send + Sync>,
        read_temp: Box<dyn Fn(&str) -> Option<f64> + Send + Sync>,
        log: Box<dyn Fn(&str) + Send + Sync>,
        clock: Arc<dyn Clock>,
    ) -> MbTempRunner {
        MbTempRunner::new(aura, cfg_get, read_temp, log, clock, None, None)
    }

    pub fn set_stop_timeout(&self, secs: f64) {
        self.inner
            .stop_timeout_bits
            .store(secs.to_bits(), Ordering::SeqCst);
    }

    fn stop_timeout(&self) -> f64 {
        f64::from_bits(self.inner.stop_timeout_bits.load(Ordering::SeqCst))
    }

    pub fn running(&self) -> bool {
        let ctl = lock(&self.inner.ctl);
        match &ctl.thread {
            Some(h) => !h.is_finished(),
            None => false,
        }
    }

    fn spawn_locked(&self, ctl: &mut Control) {
        ctl.generation = ctl.generation.wrapping_add(1);
        let gen = ctl.generation;
        let stop = Arc::new(AtomicBool::new(false));
        ctl.stop = Some(stop.clone());
        ctl.restart_pending = false;
        ctl.finished = false;
        ctl.worker_id = None;
        self.inner.force.store(false, Ordering::SeqCst);
        {
            let mut st = lock(&self.inner.loop_state);
            *st = LoopState::new();
        }
        let me = self.clone();
        let stop2 = stop.clone();
        match thread::Builder::new()
            .name("MbTempLed".to_string())
            .spawn(move || {
                me.run_thread(stop2, gen);
            }) {
            Ok(h) => {
                ctl.worker_id = Some(h.thread().id());
                ctl.thread = Some(h);
            }
            Err(_) => {
                ctl.thread = None;
                ctl.stop = None;
                ctl.worker_id = None;
                ctl.finished = true;
                ctl.restart_pending = false;
            }
        }
    }

    pub fn start(&self) {
        let mut ctl = lock(&self.inner.ctl);
        let alive = ctl.thread.as_ref().map(|h| !h.is_finished()).unwrap_or(false);
        if alive {
            self.inner.force.store(true, Ordering::SeqCst);
            let stop_set = ctl
                .stop
                .as_ref()
                .map(|s| s.load(Ordering::SeqCst))
                .unwrap_or(false);
            if stop_set {
                ctl.restart_pending = true;
            }
            return;
        }
        ctl.thread = None;
        ctl.stop = None;
        self.spawn_locked(&mut ctl);
    }

    fn run_thread(&self, stop: Arc<AtomicBool>, gen: u64) {
        loop {
            match self.step(&stop) {
                Ok(Some(wait)) => {
                    if self.wait_interruptible(wait, &stop) {
                        break;
                    }
                }
                Ok(None) => break,
                Err(_) => break,
            }
        }
        let mut ctl = lock(&self.inner.ctl);
        if ctl.generation == gen {
            let pending = ctl.restart_pending
                || self.inner.force.swap(false, Ordering::SeqCst);
            ctl.restart_pending = false;
            ctl.finished = true;
            ctl.thread = None;
            ctl.stop = None;
            ctl.worker_id = None;
            self.inner.cv.notify_all();
            if pending {
                self.spawn_locked(&mut ctl);
            }
        }
    }

    fn wait_interruptible(&self, seconds: f64, stop: &AtomicBool) -> bool {
        if seconds <= 0.0 {
            return stop.load(Ordering::SeqCst);
        }
        let dur = Duration::from_secs_f64(seconds);
        let deadline = Instant::now() + dur;
        let mut ctl = lock(&self.inner.ctl);
        loop {
            if stop.load(Ordering::SeqCst) {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let rem = deadline.saturating_duration_since(now);
            let (g, _res) = self
                .inner
                .cv
                .wait_timeout(ctl, rem)
                .unwrap_or_else(|e| e.into_inner());
            ctl = g;
        }
    }

    pub fn stop(&self) {
        let (gen, worker_id, had_thread) = {
            let mut ctl = lock(&self.inner.ctl);
            ctl.restart_pending = false;
            self.inner.force.store(false, Ordering::SeqCst);
            let gen = ctl.generation;
            if let Some(s) = &ctl.stop {
                s.store(true, Ordering::SeqCst);
            }
            let worker_id = ctl.worker_id;
            let had_thread = ctl
                .thread
                .as_ref()
                .map(|h| !h.is_finished())
                .unwrap_or(false);
            (gen, worker_id, had_thread)
        };
        self.inner.cv.notify_all();
        if !had_thread {
            return;
        }
        if worker_id == Some(thread::current().id()) {
            return;
        }
        let timeout = self.stop_timeout().max(0.0);
        let deadline = Instant::now() + Duration::from_secs_f64(timeout);
        let mut ctl = lock(&self.inner.ctl);
        loop {
            if ctl.generation != gen || ctl.finished {
                break;
            }
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let rem = deadline.saturating_duration_since(now);
            let (g, _res) = self
                .inner
                .cv
                .wait_timeout(ctl, rem)
                .unwrap_or_else(|e| e.into_inner());
            ctl = g;
        }
    }

    /// Mot vong lap cua `_run` (dong bo, dung cho test/parity).
    /// Tra `Ok(Some(giay_cho))` de ngu tiep, `Ok(None)` khi ket thuc.
    pub fn step(&self, stop: &AtomicBool) -> Result<Option<f64>, AuraError> {
        let mut st = lock(&self.inner.loop_state);
        if st.done {
            return Ok(None);
        }
        if !st.initialized {
            self.init_loop(&mut st);
        }
        if stop.load(Ordering::SeqCst) {
            (self.inner.log)("LED main theo nhiệt độ: đã dừng.");
            st.done = true;
            return Ok(None);
        }
        let t0 = self.inner.clock.monotonic();
        let m_raw = (self.inner.cfg_get)();
        let m = if json_truthy(&m_raw) {
            m_raw
        } else {
            Value::Object(serde_json::Map::new())
        };
        let Some(tc) = m.get("temp").cloned() else {
            st.done = true;
            return Err(AuraError::core("KeyError", "temp"));
        };
        if !tc.is_object() {
            st.done = true;
            return Err(AuraError::core("AttributeError", "temp khong phai dict"));
        }
        let source = source_of(&m);
        if source != st.last_src {
            st.last_src = source.clone();
            (self.inner.log)(&format!(
                "LED main theo nhiệt độ: đổi nguồn nhiệt -> {}.",
                source
            ));
        }
        let aura_fw = self.inner.aura.fw();
        let fw_val = if !aura_fw.is_empty() {
            Value::String(aura_fw)
        } else {
            m.get("fw")
                .cloned()
                .unwrap_or_else(|| Value::String(String::new()))
        };
        let ids = match app_ports(&m, &fw_val) {
            Ok(v) => v,
            Err(e) => {
                st.done = true;
                return Err(e);
            }
        };
        if ids.is_empty() {
            (self.inner.log)("LED main theo nhiệt độ: đã dừng.");
            st.done = true;
            return Ok(None);
        }
        if self.inner.aura.pause_temp() {
            st.entered.clear();
            st.last_state = None;
            st.last_sig.clear();
            st.last_sent_at.clear();
            return Ok(Some(0.05));
        }
        if let Some(reopen_at) = st.reopen_at {
            let now = self.inner.clock.monotonic();
            if now < reopen_at {
                let w = (reopen_at - now).min(0.2).max(0.02);
                return Ok(Some(w));
            }
            match self.inner.aura.open() {
                Ok(()) => {
                    st.reopen_at = None;
                    st.backoff = REOPEN_BACKOFF_MIN;
                    st.errs = 0;
                    st.last_err = None;
                    st.entered.clear();
                    st.last_state = None;
                    st.last_write = 0.0;
                    st.last_sig.clear();
                    st.last_sent_at.clear();
                    if !st.started_log {
                        (self.inner.log)(&format!(
                            "LED main phần mềm (nguồn {}): đang chạy.",
                            st.initial_src
                        ));
                        st.started_log = true;
                    }
                }
                Err(e) => {
                    let msg = e.message();
                    if st.last_err.as_deref() != Some(msg.as_str()) {
                        st.last_err = Some(msg.clone());
                        (self.inner.log)(&format!("LED main theo nhiệt lỗi: {msg}"));
                    }
                    st.reopen_at = Some(self.inner.clock.monotonic() + st.backoff);
                    st.backoff = (st.backoff * 2.0).min(REOPEN_BACKOFF_MAX);
                    return Ok(Some(0.2));
                }
            }
        }
        let a3 = match core_eval("is_aula3", vec![fw_val.clone()]) {
            Ok(v) => v.as_bool().unwrap_or(false),
            Err(e) => {
                st.done = true;
                return Err(e);
            }
        };
        let port_ids: Vec<String> = PORT_IDS.iter().map(|s| (*s).to_string()).collect();
        let mut temp_ids: Vec<String> = Vec::new();
        let mut prism_ids: Vec<String> = Vec::new();
        for pid in &ids {
            let e = match effective(&m, pid) {
                Ok(v) => v,
                Err(err) => {
                    st.done = true;
                    return Err(err);
                }
            };
            let eq_temp = e.get("mode") == Some(&Value::String("Theo nhiệt độ".to_string()));
            if eq_temp {
                temp_ids.push(pid.clone());
            }
        }
        for pid in &ids {
            let e = match effective(&m, pid) {
                Ok(v) => v,
                Err(err) => {
                    st.done = true;
                    return Err(err);
                }
            };
            let eq_prism =
                e.get("mode") == Some(&Value::String("Lăng kính (Astral)".to_string()));
            if eq_prism {
                prism_ids.push(pid.clone());
            }
        }
        let mut anim_ids: Vec<String> = Vec::new();
        if a3 {
            for pid in &ids {
                if temp_ids.contains(pid) || prism_ids.contains(pid) {
                    continue;
                }
                let e = match effective(&m, pid) {
                    Ok(v) => v,
                    Err(err) => {
                        st.done = true;
                        return Err(err);
                    }
                };
                let _ = e;
                anim_ids.push(pid.clone());
            }
        }
        let mut off_ids: Vec<String> = Vec::new();
        if a3 {
            for pid in &port_ids {
                let e = match effective(&m, pid) {
                    Ok(v) => v,
                    Err(err) => {
                        st.done = true;
                        return Err(err);
                    }
                };
                if e.get("off").map(json_truthy).unwrap_or(false) {
                    off_ids.push(pid.clone());
                }
            }
        }
        let force = self.inner.force.swap(false, Ordering::SeqCst);
        if force {
            st.entered.clear();
            st.last_state = None;
            st.last_sig.clear();
            st.last_sent_at.clear();
        }
        let mut alarm_on = false;
        if let Some(f) = &self.inner.water_alarm {
            alarm_on = f();
        }
        let alarm_flash = match tc.get("alarm_flash") {
            Some(v) => json_truthy(v),
            None => true,
        };
        let alarm_active = source == "water" && alarm_flash && alarm_on;
        let flash = alarm_active && !temp_ids.is_empty();
        let mut temp_err: Option<String> = None;
        let section_res = self.run_sections(
            &mut st,
            &m,
            &tc,
            &source,
            a3,
            force,
            alarm_active,
            flash,
            &temp_ids,
            &prism_ids,
            &anim_ids,
            &off_ids,
            &ids,
            stop,
            t0,
            &mut temp_err,
        );
        let mut action_err = false;
        let mut stop_at_end = false;
        match section_res {
            Ok(SectionEnd::Done) => {}
            Ok(SectionEnd::StopEarly) => {
                (self.inner.log)("LED main theo nhiệt độ: đã dừng.");
                st.done = true;
                return Ok(None);
            }
            Ok(SectionEnd::StopAtEnd) => {
                stop_at_end = true;
            }
            Err(e) => {
                action_err = true;
                let msg = e.message();
                st.errs += 1;
                if st.last_err.as_deref() != Some(msg.as_str()) {
                    st.last_err = Some(msg.clone());
                    (self.inner.log)(&format!("LED main theo nhiệt lỗi: {msg}"));
                }
                if st.errs > 3 && st.reopen_at.is_none() {
                    self.inner.aura.close();
                    st.entered.clear();
                    st.last_state = None;
                    st.last_sig.clear();
                    st.last_sent_at.clear();
                    st.errs = 0;
                    st.reopen_at = Some(self.inner.clock.monotonic() + st.backoff);
                    st.backoff = (st.backoff * 2.0).min(REOPEN_BACKOFF_MAX);
                }
            }
        }
        if !action_err && temp_err.is_none() {
            st.errs = 0;
            st.last_err = None;
        }
        if stop_at_end || stop.load(Ordering::SeqCst) {
            (self.inner.log)("LED main theo nhiệt độ: đã dừng.");
            st.done = true;
            return Ok(None);
        }
        let mut dynamic = !prism_ids.is_empty() || flash;
        if !dynamic {
            for pid in &anim_ids {
                let e = match effective(&m, pid) {
                    Ok(v) => v,
                    Err(err) => {
                        st.done = true;
                        return Err(err);
                    }
                };
                let mode = e.get("mode").cloned().unwrap_or(Value::Null);
                let is_dyn = match core_eval("is_dynamic_mode", vec![mode]) {
                    Ok(v) => v.as_bool().unwrap_or(false),
                    Err(err) => {
                        st.done = true;
                        return Err(err);
                    }
                };
                if is_dyn {
                    dynamic = true;
                    break;
                }
            }
        }
        let wait;
        if dynamic {
            wait = 1.0 / PRISM_FPS;
        } else {
            let mut intervals: Vec<f64> = Vec::new();
            if a3 && (!anim_ids.is_empty() || !off_ids.is_empty()) {
                intervals.push(STATIC_RESEND);
            }
            if !temp_ids.is_empty() {
                let iv = match tc.get("interval") {
                    Some(v) => match py_float(v) {
                        Ok(f) => f,
                        Err(e) => {
                            st.done = true;
                            return Err(e);
                        }
                    },
                    None => 1.0,
                };
                intervals.push(0.3f64.max(iv));
            }
            if intervals.is_empty() {
                wait = 0.05;
            } else {
                let min = intervals
                    .iter()
                    .cloned()
                    .fold(f64::INFINITY, f64::min);
                wait = 0.05f64.max(min - (self.inner.clock.monotonic() - t0));
            }
        }
        Ok(Some(wait))
    }

    fn init_loop(&self, st: &mut LoopState) {
        let m0_raw = (self.inner.cfg_get)();
        let m0 = if json_truthy(&m0_raw) {
            m0_raw
        } else {
            Value::Object(serde_json::Map::new())
        };
        let src0 = source_of(&m0);
        st.initialized = true;
        st.ema = None;
        st.last_state = None;
        st.last_write = 0.0;
        st.last_t = None;
        st.errs = 0;
        st.entered.clear();
        st.last_err = None;
        st.reopen_at = None;
        st.backoff = REOPEN_BACKOFF_MIN;
        st.started_log = false;
        st.last_sig.clear();
        st.last_sent_at.clear();
        st.last_src = src0.clone();
        st.initial_src = src0.clone();
        match self.inner.aura.open() {
            Ok(()) => {
                (self.inner.log)(&format!(
                    "LED main phần mềm (nguồn {}): đang chạy.",
                    src0
                ));
                st.started_log = true;
            }
            Err(e) => {
                let msg = e.message();
                st.last_err = Some(msg.clone());
                (self.inner.log)(&format!("LED main theo nhiệt: {msg}"));
                st.reopen_at = Some(self.inner.clock.monotonic() + st.backoff);
                st.backoff = (st.backoff * 2.0).min(REOPEN_BACKOFF_MAX);
            }
        }
        st.anchor = self.inner.clock.monotonic();
    }

    fn read_source(&self, source: &str) -> Option<f64> {
        let v = (self.inner.read_temp)(source);
        match v {
            Some(x) if x.is_finite() => Some(x),
            _ => None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn run_sections(
        &self,
        st: &mut LoopState,
        m: &Value,
        tc: &Value,
        source: &str,
        a3: bool,
        force: bool,
        alarm_active: bool,
        flash: bool,
        temp_ids: &[String],
        prism_ids: &[String],
        anim_ids: &[String],
        off_ids: &[String],
        ids: &[String],
        stop: &AtomicBool,
        t0: f64,
        temp_err: &mut Option<String>,
    ) -> Result<SectionEnd, AuraError> {
        let mut base: Option<[i64; 3]> = None;
        let mut t_val: Option<f64> = None;
        let mut ema_val: Option<f64> = None;
        if !temp_ids.is_empty() {
            match self.temp_block(
                st,
                m,
                tc,
                source,
                force,
                flash,
                temp_ids,
                ids,
                stop,
                t0,
                &mut base,
                &mut t_val,
                &mut ema_val,
                a3,
            )? {
                TempOutcome::Done => {}
                TempOutcome::NoTemp(msg) => {
                    if st.last_err.as_deref() != Some(msg.as_str()) {
                        st.last_err = Some(msg.clone());
                        (self.inner.log)(&format!(
                            "LED main theo nhiệt lỗi: {msg}"
                        ));
                    }
                    *temp_err = Some(msg);
                }
                TempOutcome::StopNow => return Ok(SectionEnd::StopEarly),
            }
        }
        if !prism_ids.is_empty() {
            let raw = (self.inner.clock.monotonic() - st.anchor) / PRISM_PERIOD;
            let phase = raw - raw.floor();
            for pid in prism_ids {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let e = effective(m, pid)?;
                let ch = py_int(e.get("ch").unwrap_or(&Value::Null))?;
                if force || !st.entered.contains(&ch) {
                    self.inner.aura.set_effect(ch, MODE_DIRECT, [0, 0, 0])?;
                    st.entered.insert(ch);
                }
                let leds = py_int(e.get("leds").unwrap_or(&Value::Null))?;
                let n = PRISM_LEDS_MIN.max(leds);
                let brightness = e.get("brightness").cloned().unwrap_or(json!(100));
                let frame = core_eval(
                    "prism_frame",
                    vec![json!(phase), json!(n), Value::Null, brightness],
                )?;
                let colors = colors_from_value(&frame)?;
                self.inner.aura.direct(ch, &colors)?;
            }
            if !a3 && !stop.load(Ordering::SeqCst) {
                self.inner.aura.darken_pairs(m, ids);
            }
            if !stop.load(Ordering::SeqCst) {
                let c = core_eval("prism_color", vec![json!(phase)])?;
                let rgb = rgb_from_value(&c)?;
                self.emit_sample(None, None, rgb, source, alarm_active);
            }
        } else if let Some(b) = base {
            let rgb = i64_rgb_to_u8(b)?;
            self.emit_sample(t_val, ema_val, rgb, source, alarm_active);
        }
        if !anim_ids.is_empty() {
            let t_anim = self.inner.clock.monotonic() - st.anchor;
            for pid in anim_ids {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let e = effective(m, pid)?;
                let ch = py_int(e.get("ch").unwrap_or(&Value::Null))?;
                let mode = e.get("mode").cloned().unwrap_or(Value::Null);
                let color = e.get("color").cloned().unwrap_or(Value::Null);
                let brightness = e.get("brightness").cloned().unwrap_or(json!(100));
                let leds_val = e.get("leds").cloned().unwrap_or(json!(0));
                let leds = py_int(&leds_val)?;
                let n = PRISM_LEDS_MIN.max(leds);
                let sig = json!([mode.clone(), color.clone(), brightness.clone(), ch, leds_val.clone()]);
                let is_dyn = match core_eval("is_dynamic_mode", vec![mode.clone()]) {
                    Ok(v) => v.as_bool().unwrap_or(false),
                    Err(err) => return Err(err),
                };
                if !is_dyn {
                    let last_at = st.last_sent_at.get(pid).copied().unwrap_or(-1e9);
                    let refresh = (t0 - last_at) >= STATIC_RESEND;
                    if st.last_sig.get(pid) == Some(&sig) && !force && !refresh {
                        continue;
                    }
                }
                if force || !st.entered.contains(&ch) {
                    self.inner.aura.set_effect(ch, MODE_DIRECT, [0, 0, 0])?;
                    st.entered.insert(ch);
                }
                let frame = core_eval(
                    "anim_frame",
                    vec![mode, json!(t_anim), json!(n), color, brightness],
                )?;
                let colors = colors_from_value(&frame)?;
                self.inner.aura.direct(ch, &colors)?;
                st.last_sig.insert(pid.clone(), sig);
                st.last_sent_at.insert(pid.clone(), t0);
            }
        }
        if a3 && !off_ids.is_empty() {
            for pid in off_ids {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let e = effective(m, pid)?;
                let ch = py_int(e.get("ch").unwrap_or(&Value::Null))?;
                let leds_val = e.get("leds").cloned().unwrap_or(json!(0));
                let leds = py_int(&leds_val)?;
                let sig = json!(["off", ch, leds_val]);
                let last_at = st.last_sent_at.get(pid).copied().unwrap_or(-1e9);
                let refresh = (t0 - last_at) >= STATIC_RESEND;
                if st.last_sig.get(pid) == Some(&sig) && !force && !refresh {
                    continue;
                }
                if force || !st.entered.contains(&ch) {
                    self.inner.aura.set_effect(ch, MODE_DIRECT, [0, 0, 0])?;
                    st.entered.insert(ch);
                }
                let n = PRISM_LEDS_MIN.max(leds);
                let colors = repeat_color([0, 0, 0], n)?;
                self.inner.aura.direct(ch, &colors)?;
                st.last_sig.insert(pid.clone(), sig);
                st.last_sent_at.insert(pid.clone(), t0);
            }
        }
        if stop.load(Ordering::SeqCst) {
            return Ok(SectionEnd::StopAtEnd);
        }
        Ok(SectionEnd::Done)
    }

    #[allow(clippy::too_many_arguments)]
    fn temp_block(
        &self,
        st: &mut LoopState,
        m: &Value,
        tc: &Value,
        source: &str,
        force: bool,
        flash: bool,
        temp_ids: &[String],
        ids: &[String],
        stop: &AtomicBool,
        t0: f64,
        base_out: &mut Option<[i64; 3]>,
        t_val_out: &mut Option<f64>,
        ema_val_out: &mut Option<f64>,
        a3: bool,
    ) -> Result<TempOutcome, AuraError> {
        let mut t_new: Option<f64> = None;
        if !flash {
            t_new = self.read_source(source);
        }
        if let Some(v) = t_new {
            st.last_t = Some(v);
        }
        if flash {
            let on = (((self.inner.clock.monotonic() - st.anchor) / 0.25) as i64) % 2 == 0;
            *base_out = Some(if on { [255, 0, 0] } else { [0, 0, 0] });
        } else if t_new.is_none() {
            return Ok(TempOutcome::NoTemp(no_temp_msg(source)));
        } else {
            let tv = match t_new {
                Some(v) => v,
                None => return Ok(TempOutcome::NoTemp(no_temp_msg(source))),
            };
            let smooth_raw = match tc.get("smooth") {
                Some(v) => v.clone(),
                None => json!(0.35),
            };
            let k = 0.05f64.max(1.0f64.min(py_float(&smooth_raw)?));
            let new_ema = match st.ema {
                Some(prev) => prev + (tv - prev) * k,
                None => tv,
            };
            st.ema = Some(new_ema);
            let lo = py_float(
                tc.get("t_low")
                    .ok_or_else(|| AuraError::core("KeyError", "t_low"))?,
            )?;
            let hi = py_float(
                tc.get("t_high")
                    .ok_or_else(|| AuraError::core("KeyError", "t_high"))?,
            )?;
            let colors = tc
                .get("colors")
                .cloned()
                .ok_or_else(|| AuraError::core("KeyError", "colors"))?;
            let grad = core_eval("gradient", vec![json!(new_ema), json!(lo), json!(hi), colors])?;
            let row = rgb_i64_from_value(&grad)?;
            let mut b = [0i64; 3];
            for i in 0..3 {
                let v = row[i].div_euclid(6) * 6;
                b[i] = v.min(255);
            }
            *base_out = Some(b);
        }
        if stop.load(Ordering::SeqCst) {
            return Ok(TempOutcome::StopNow);
        }
        *t_val_out = st.last_t.or(t_new);
        *ema_val_out = st.ema.or(*t_val_out);
        let base = match *base_out {
            Some(b) => b,
            None => return Ok(TempOutcome::Done),
        };
        let mut state_parts: Vec<Value> = Vec::new();
        for pid in temp_ids {
            let e = effective(m, pid)?;
            let ch = e.get("ch").cloned().unwrap_or(Value::Null);
            let br = e.get("brightness").cloned().unwrap_or(Value::Null);
            state_parts.push(json!([Value::String(pid.clone()), ch, br]));
        }
        state_parts.push(json!([base[0], base[1], base[2]]));
        let state = Value::Array(state_parts);
        let refresh = (t0 - st.last_write) > 30.0;
        if st.last_state.as_ref() != Some(&state) || force || refresh {
            for pid in temp_ids {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let e = effective(m, pid)?;
                let ch = py_int(e.get("ch").unwrap_or(&Value::Null))?;
                if refresh || force || !st.entered.contains(&ch) {
                    self.inner.aura.set_effect(ch, MODE_DIRECT, [0, 0, 0])?;
                    st.entered.insert(ch);
                }
                let leds = py_int(e.get("leds").unwrap_or(&Value::Null))?;
                let n = PRISM_LEDS_MIN.max(leds);
                let brightness = e.get("brightness").cloned().unwrap_or(json!(100));
                let scaled = core_eval(
                    "scale",
                    vec![json!([base[0], base[1], base[2]]), brightness],
                )?;
                let c = rgb_from_value(&scaled)?;
                let colors = repeat_color(c, n)?;
                self.inner.aura.direct(ch, &colors)?;
            }
            if !a3 && !stop.load(Ordering::SeqCst) {
                self.inner.aura.darken_pairs(m, ids);
            }
            st.last_state = Some(state);
            st.last_write = t0;
        }
        Ok(TempOutcome::Done)
    }

    fn emit_sample(
        &self,
        t: Option<f64>,
        ema: Option<f64>,
        rgb: [u8; 3],
        source: &str,
        alarm: bool,
    ) {
        if let Some(cb) = &self.inner.on_sample {
            cb(&TempSample {
                t,
                ema,
                rgb: (rgb[0], rgb[1], rgb[2]),
                source: source.to_string(),
                alarm,
            });
        }
    }
}

enum TempOutcome {
    Done,
    NoTemp(String),
    StopNow,
}

enum SectionEnd {
    Done,
    StopEarly,
    StopAtEnd,
}

fn repeat_color(c: [u8; 3], n: i64) -> Result<Vec<[u8; 3]>, AuraError> {
    let count = if n < 0 { 0usize } else { n as usize };
    let mut out: Vec<[u8; 3]> = Vec::new();
    out.try_reserve(count)
        .map_err(|_| AuraError::Message("hết bộ nhớ".to_string()))?;
    out.resize(count, c);
    Ok(out)
}

fn i64_rgb_to_u8(b: [i64; 3]) -> Result<[u8; 3], AuraError> {
    let mut out = [0u8; 3];
    for i in 0..3 {
        if !(0..=255).contains(&b[i]) {
            return Err(AuraError::core("ValueError", "bytes must be in range(0, 256)"));
        }
        out[i] = b[i] as u8;
    }
    Ok(out)
}

fn effective(m: &Value, pid: &str) -> Result<Value, AuraError> {
    core_eval("effective", vec![m.clone(), json!(pid)])
}

fn source_of(m: &Value) -> String {
    let res = (|| -> Option<String> {
        let temp = m.get("temp")?;
        let obj = if json_truthy(temp) { temp } else { return Some("cpu".to_string()) };
        let src = obj.get("source");
        let chosen = match src {
            Some(v) if json_truthy(v) => v.clone(),
            _ => Value::String("cpu".to_string()),
        };
        let s = value_to_py_str(&chosen).trim().to_lowercase();
        if TEMP_SOURCES.contains(&s.as_str()) {
            Some(s)
        } else {
            Some("cpu".to_string())
        }
    })();
    res.unwrap_or_else(|| "cpu".to_string())
}

fn no_temp_msg(source: &str) -> String {
    match source {
        "cpu" => "không đọc được nhiệt CPU (cần LHM/HWiNFO)".to_string(),
        "gpu" => "không đọc được nhiệt GPU (cần NVML)".to_string(),
        "water" => "chưa có nhiệt độ nước (quá 10 s hoặc chưa đọc được)".to_string(),
        "max" => "không đọc được nhiệt CPU/GPU".to_string(),
        _ => "không đọc được nhiệt độ".to_string(),
    }
}

// ============================================================ dynamic lighting

/// Gia tri doc registry (chi doc) cho phan quyet dinh Dynamic Lighting.
#[derive(Clone, Debug, PartialEq)]
pub enum RegData {
    None,
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Names(Vec<String>),
    Bytes(Vec<u8>),
    Other,
    Error(String),
}

fn reg_is_one(v: &RegData) -> bool {
    match v {
        RegData::Int(i) => *i == 1,
        RegData::Float(f) => *f == 1.0,
        RegData::Bool(b) => *b,
        _ => false,
    }
}

/// `windows_dynamic_lighting(read)` voi closure doc registry.
///
/// True neu Windows Dynamic Lighting dang bat cho bo Aura 0B05:1BED.
/// Moi loi doc deu tra False (khong ghi registry).
pub fn windows_dynamic_lighting_with<F>(read: F) -> bool
where
    F: Fn(&str, Option<&str>) -> RegData,
{
    let top = read(LIGHTING_REG_PATH, Some("AmbientLightingEnabled"));
    if let RegData::Error(_) = top {
        return false;
    }
    if !reg_is_one(&top) {
        return false;
    }
    let dev_path = format!(r"{LIGHTING_REG_PATH}\Devices");
    let names = read(&dev_path, None);
    let names = match names {
        RegData::Error(_) => return false,
        RegData::Names(n) => n,
        _ => return false,
    };
    let needle = AURA_REG_ID.to_uppercase();
    for nm in names {
        if !nm.to_uppercase().contains(&needle) {
            continue;
        }
        let key = format!(r"{LIGHTING_REG_PATH}\Devices\{nm}");
        let v = read(&key, Some("AmbientLightingEnabled"));
        if let RegData::Error(_) = v {
            return false;
        }
        if reg_is_one(&v) {
            return true;
        }
    }
    false
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn winreg_read(path: &str, name: Option<&str>) -> RegData {
    use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_READ, REG_DWORD, REG_EXPAND_SZ, REG_QWORD, REG_SZ,
    };

    let wpath = wide(path);
    let mut hkey: HKEY = std::ptr::null_mut();
    let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wpath.as_ptr(), 0, KEY_READ, &mut hkey) };
    if rc != ERROR_SUCCESS {
        return RegData::None;
    }
    if name.is_none() {
        let mut out: Vec<String> = Vec::new();
        let mut idx = 0u32;
        let mut cap = 256usize;
        loop {
            let mut buf: Vec<u16> = vec![0u16; cap];
            let mut len = cap as u32;
            let rc = unsafe {
                RegEnumKeyExW(
                    hkey,
                    idx,
                    buf.as_mut_ptr(),
                    &mut len,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if rc == ERROR_SUCCESS {
                out.push(String::from_utf16_lossy(&buf[..len as usize]));
                idx += 1;
            } else if rc == ERROR_MORE_DATA && cap < 32768 {
                cap *= 2;
            } else {
                break;
            }
        }
        unsafe {
            RegCloseKey(hkey);
        }
        let _ = ERROR_NO_MORE_ITEMS;
        return RegData::Names(out);
    }
    let wname = wide(name.unwrap_or(""));
    let mut typ: u32 = 0;
    let mut size: u32 = 0;
    let rc = unsafe {
        RegQueryValueExW(
            hkey,
            wname.as_ptr(),
            std::ptr::null(),
            &mut typ,
            std::ptr::null_mut(),
            &mut size,
        )
    };
    if rc != ERROR_SUCCESS {
        unsafe {
            RegCloseKey(hkey);
        }
        return RegData::None;
    }
    let mut data: Vec<u8> = vec![0u8; size as usize];
    let mut size2 = size;
    let rc = unsafe {
        RegQueryValueExW(
            hkey,
            wname.as_ptr(),
            std::ptr::null(),
            &mut typ,
            data.as_mut_ptr(),
            &mut size2,
        )
    };
    unsafe {
        RegCloseKey(hkey);
    }
    if rc != ERROR_SUCCESS {
        return RegData::None;
    }
    data.truncate(size2 as usize);
    match typ {
        REG_DWORD if data.len() >= 4 => {
            RegData::Int(i32::from_le_bytes([data[0], data[1], data[2], data[3]]) as i64)
        }
        REG_QWORD if data.len() >= 8 => RegData::Int(i64::from_le_bytes([
            data[0], data[1], data[2], data[3], data[4], data[5], data[6], data[7],
        ])),
        REG_SZ | REG_EXPAND_SZ => {
            let mut units: Vec<u16> = Vec::with_capacity(data.len() / 2);
            let mut i = 0usize;
            while i + 1 < data.len() {
                let u = u16::from_le_bytes([data[i], data[i + 1]]);
                if u == 0 {
                    break;
                }
                units.push(u);
                i += 2;
            }
            RegData::Str(String::from_utf16_lossy(&units))
        }
        _ => RegData::Other,
    }
}

/// Doc registry that (chi doc). Tren he khong phai Windows luon False.
pub fn windows_dynamic_lighting() -> bool {
    #[cfg(windows)]
    {
        windows_dynamic_lighting_with(winreg_read)
    }
    #[cfg(not(windows))]
    {
        false
    }
}
