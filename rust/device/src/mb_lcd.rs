//! Man LCD 5" tren main ASUS ROG Crosshair (port `rog_lcd.py`).
//!
//! - HID interface 1 (MI_01): report `0xEC`, goi 65 byte de dieu khien.
//! - Bulk interface 0 (WinUSB): du lieu anh JPEG, moi khoi 4096 byte.
//! - `prepare_image`/`encode_jpeg` giong ban Python (LANCZOS, JPEG 4:2:0).
//! - `LiveRunner`/`SlideshowRunner`: vong lap day thong so / chuyen slot,
//!   nguon cam bien va dong ho truyen vao de test tung buoc.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use astryx_core::hub;
use astryx_render::pil::{Image, Mode};
use serde_json::{Value};

use crate::io::{
    BulkBus, BulkDev, Clock, DeviceKind, HidBus, HidDev, IoError,
};
use crate::jpeg;

pub const ASUS_VID: u16 = 0x0B05;
/// `(PID, ten)` cua hai main ho tro, giong `rog_lcd.BOARDS`.
pub const BOARDS: [(u16, &str); 2] = [
    (0x1D93, "ROG Crosshair X870E Glacial"),
    (0x1C83, "ROG Crosshair X870E Extreme"),
];
pub const PANEL_W: u32 = 720;
pub const PANEL_H: u32 = 1280;
pub const REPORT_ID: u8 = 0xEC;
pub const PACKET_LEN: usize = 65;
pub const BULK_EP_OUT: u8 = 0x02;
pub const BULK_CHUNK: usize = 4096;

pub const MODE_OFF: i64 = 0;
pub const MODE_WALLPAPER: i64 = 1;
pub const MODE_SLOT: i64 = 2;
pub const MODE_ANIM: i64 = 3;
pub const MODE_HWMON: i64 = 4;

/// Ten cam bien tong hop FPS (dong dac biet trong `LiveRunner`).
pub const VIRTUAL_FPS: &str = "[Tổng hợp] FPS (game đang chạy)";
/// So theme Hardware Monitor tren man main (`ui_extras.HW_THEMES`).
pub const HW_THEMES: i64 = 4;
/// So dong toi da moi theme (`ui_extras.HW_MAX`).
pub const HW_MAX: [usize; 4] = [3, 3, 3, 5];
/// Toa do 5 o cua theme 3: `(x, y_tieu_de, y_so)` (`ui_extras._LAYOUT_T3`).
const LAYOUT_T3: [(i64, i64, i64); 5] = [
    (360, 586, 671),
    (40, 282, 160),
    (680, 282, 152),
    (40, 990, 1066),
    (670, 1043, 1126),
];

/// Loi khi noi chuyen voi man LCD main.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LcdError {
    /// Loi giao thuc (`LcdError` cua Python).
    Lcd(String),
    /// Loi HID (hidapi Python nem OSError).
    Os(String),
    /// Loi USB bulk (pyusb nem USBError).
    Usb(String),
    /// Tham so/hinh anh khong hop le (`ValueError`).
    Value(String),
    /// Thuoc tinh cua doi tuong None (`_drain`/`_wait` khi chua mo).
    Attribute(String),
    /// Khoa ghi cua `DeviceKind::MbLcd` dang dong; khong co byte nao ra thiet bi.
    WriteLocked(DeviceKind),
}

impl LcdError {
    /// Ten loai loi, trung ten lop ngoai le cua ban Python (tru WriteLocked).
    pub fn kind(&self) -> &'static str {
        match self {
            LcdError::Lcd(_) => "LcdError",
            LcdError::Os(_) => "OSError",
            LcdError::Usb(_) => "USBError",
            LcdError::Value(_) => "ValueError",
            LcdError::Attribute(_) => "AttributeError",
            LcdError::WriteLocked(_) => "WriteLocked",
        }
    }

    pub fn message(&self) -> String {
        match self {
            LcdError::Lcd(s)
            | LcdError::Os(s)
            | LcdError::Usb(s)
            | LcdError::Value(s)
            | LcdError::Attribute(s) => s.clone(),
            LcdError::WriteLocked(k) => IoError::WriteLocked(*k).to_string(),
        }
    }

    fn from_hid(e: IoError) -> LcdError {
        match e {
            IoError::WriteLocked(k) => LcdError::WriteLocked(k),
            other => LcdError::Os(other.to_string()),
        }
    }

    fn from_bulk(e: IoError) -> LcdError {
        match e {
            IoError::WriteLocked(k) => LcdError::WriteLocked(k),
            other => LcdError::Usb(other.to_string()),
        }
    }
}

impl fmt::Display for LcdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for LcdError {}

/// Dong goi 65 byte: byte 0 = report ID 0xEC, cac byte sau = `body` & 0xFF.
pub fn pkt(body: &[i64]) -> [u8; PACKET_LEN] {
    let mut p = [0u8; PACKET_LEN];
    p[0] = REPORT_ID;
    for (i, b) in body.iter().enumerate() {
        if 1 + i < PACKET_LEN {
            p[1 + i] = (*b & 0xFF) as u8;
        }
    }
    p
}

/// `rog_lcd.prepare_image`: xoay EXIF, nen den cho alpha, xoay, cover/fit/stretch.
///
/// `orientation`: the EXIF Orientation (1..8) da doc tu file; `None` = khong doi.
pub fn prepare_image(
    img: &Image,
    orientation: Option<u16>,
    fit: &str,
    rotate: i32,
    w: u32,
    h: u32,
) -> Result<Image, LcdError> {
    astryx_render::preview::prepare_image(img, orientation, fit, rotate, w, h)
        .map_err(|e| LcdError::Value(e.to_string()))
}

/// `rog_lcd.encode_jpeg`: JPEG 4:2:0, quality kep [10, 100], component ID 1,2,3.
pub fn encode_jpeg(img: &Image, quality: i64) -> Result<Vec<u8>, LcdError> {
    let q = quality.clamp(10, 100) as u8;
    let (w, h) = img.size();
    match img.mode() {
        Mode::Rgb => jpeg::encode(img.data(), w, h, q),
        Mode::L => jpeg::encode_luma(img.data(), w, h, q),
        Mode::Rgba => {
            return Err(LcdError::Value(
                "cannot write mode RGBA as JPEG".to_string(),
            ))
        }
    }
    .map_err(|e| LcdError::Value(e.to_string()))
}

fn hub_eval(name: &str, args: &mut [Value]) -> Result<Value, LcdError> {
    hub::eval(name, args).map_err(|e| LcdError::Value(if e.msg.is_empty() {
        e.kind.to_string()
    } else {
        e.msg
    }))
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if b.len() % 2 != 0 {
        return None;
    }
    let val = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(b.len() / 2);
    let mut i = 0;
    while i < b.len() {
        out.push((val(b[i])? << 4) | val(b[i + 1])?);
        i += 2;
    }
    Some(out)
}

/// Byte UTF-8 cua `hub::eval("panel_value", text, 43)`.
fn panel_value_bytes(text: &str) -> Result<Vec<u8>, LcdError> {
    let mut args = [Value::String(text.to_string()), Value::from(43i64)];
    let v = hub_eval("panel_value", &mut args)?;
    let hex = v.get("$b").and_then(Value::as_str).unwrap_or("");
    hex_decode(hex).ok_or_else(|| LcdError::Value("panel_value tra bytes hong".to_string()))
}

/// Byte ASCII (bo dau) cua `hub::eval("ascii_fold", text)`, cat 17 byte.
fn label_bytes(text: &str) -> Result<Vec<u8>, LcdError> {
    let mut args = [Value::String(text.to_string())];
    let v = hub_eval("ascii_fold", &mut args)?;
    let s = v.as_str().unwrap_or("");
    Ok(s.bytes().filter(|b| *b < 128).take(17).collect())
}

/// Ham log cua thiet bi (giong tham so `log=print` cua Python).
pub type LogFn = Box<dyn FnMut(&str) + Send>;

/// Man LCD 5" tren main (HID dieu khien + bulk anh).
pub struct LcdDevice {
    hid_bus: Arc<dyn HidBus>,
    bulk_bus: Arc<dyn BulkBus>,
    clock: Arc<dyn Clock>,
    log: Option<LogFn>,
    hid: Option<Box<dyn HidDev>>,
    usb: Option<Box<dyn BulkDev>>,
    pid: Option<u16>,
}

impl LcdDevice {
    pub fn new(
        hid_bus: Arc<dyn HidBus>,
        bulk_bus: Arc<dyn BulkBus>,
        clock: Arc<dyn Clock>,
        log: Option<LogFn>,
    ) -> LcdDevice {
        LcdDevice {
            hid_bus,
            bulk_bus,
            clock,
            log,
            hid: None,
            usb: None,
            pid: None,
        }
    }

    pub fn set_log(&mut self, log: Option<LogFn>) {
        self.log = log;
    }

    fn log(&mut self, msg: String) {
        if let Some(l) = self.log.as_mut() {
            l(&msg);
        }
    }

    pub fn is_open(&self) -> bool {
        self.hid.is_some()
    }

    pub fn pid(&self) -> Option<u16> {
        self.pid
    }

    fn board_name(pid: u16) -> String {
        match BOARDS.iter().find(|(p, _)| *p == pid) {
            Some((_, name)) => (*name).to_string(),
            None => format!("0x{:x}", pid),
        }
    }

    /// Tim cac PID man LCD tren USB (chi doc, khong gui gi).
    pub fn detect(&self) -> Result<Vec<u16>, LcdError> {
        let devs = self
            .hid_bus
            .enumerate(ASUS_VID, 0)
            .map_err(LcdError::from_hid)?;
        let mut found: Vec<u16> = Vec::new();
        for d in devs {
            if BOARDS.iter().any(|(p, _)| *p == d.pid) && !found.contains(&d.pid) {
                found.push(d.pid);
            }
        }
        Ok(found)
    }

    /// Mo HID (interface 1 hoac -1, neu khong co thi thiet bi dau) va bulk neu can.
    pub fn open(&mut self, pid: Option<u16>, need_bulk: bool) -> Result<u16, LcdError> {
        self.close();
        let pids: Vec<u16> = match pid {
            Some(p) if p != 0 => vec![p],
            _ => self.detect()?,
        };
        let pid = match pids.first() {
            Some(p) => *p,
            None => {
                return Err(LcdError::Lcd(
                    "Không thấy màn LCD (VID 0B05, PID 1D93/1C83). \
                     Kiểm tra Armoury Crate / LightingService đã tắt chưa."
                        .to_string(),
                ))
            }
        };
        let devs = self
            .hid_bus
            .enumerate(ASUS_VID, pid)
            .map_err(LcdError::from_hid)?;
        let chosen = devs
            .iter()
            .find(|d| d.interface_number == 1 || d.interface_number == -1)
            .or_else(|| devs.first())
            .ok_or_else(|| LcdError::Lcd("Không mở được HID interface.".to_string()))?;
        let h = self
            .hid_bus
            .open(&chosen.path, DeviceKind::MbLcd)
            .map_err(LcdError::from_hid)?;
        let iface = chosen.interface_number;
        self.hid = Some(h);
        self.pid = Some(pid);
        let msg = format!("Đã mở HID: {} (interface {})", Self::board_name(pid), iface);
        self.log(msg);
        if need_bulk {
            self.open_bulk()?;
        }
        Ok(pid)
    }

    fn open_bulk(&mut self) -> Result<(), LcdError> {
        if self.usb.is_some() {
            return Ok(());
        }
        let pid = self.pid.unwrap_or(0);
        match self
            .bulk_bus
            .open(ASUS_VID, pid, 0, DeviceKind::MbLcd)
        {
            Ok(dev) => {
                self.usb = Some(dev);
                self.log("Đã mở Bulk EP 0x02 (interface 0).".to_string());
                Ok(())
            }
            Err(IoError::WriteLocked(k)) => Err(LcdError::WriteLocked(k)),
            Err(IoError::NotFound(_)) => Err(LcdError::Lcd(
                "Không mở được Bulk USB. Cần cài driver WinUSB cho interface 0 (MI_00) \
                 bằng Zadig - xem HUONG_DAN.md."
                    .to_string(),
            )),
            Err(e) => Err(LcdError::Lcd(format!(
                "Không claim được interface 0: {}. Kiểm tra driver WinUSB (Zadig).",
                e
            ))),
        }
    }

    /// Dong HID va bulk (bo qua loi, giong ban Python).
    pub fn close(&mut self) {
        let hid = self.hid.take();
        drop(hid);
        let usb = self.usb.take();
        drop(usb);
    }

    fn send(&mut self, p: &[u8]) -> Result<(), LcdError> {
        {
            let hid = self.hid.as_mut().ok_or_else(|| {
                LcdError::Lcd("Chưa kết nối thiết bị.".to_string())
            })?;
            hid.write(p).map_err(LcdError::from_hid)?;
        }
        // hidapi Python khong co sleep trong _send; ban goc goi time.sleep(0.005).
        self.clock.sleep(0.005);
        Ok(())
    }

    /// Doc het phan hoi con sot (toi da den khi het gio 20 ms).
    fn drain(&mut self) -> Result<(), LcdError> {
        loop {
            let r = match self.hid.as_mut() {
                Some(h) => h.read(PACKET_LEN, 20).map_err(LcdError::from_hid)?,
                None => {
                    return Err(LcdError::Attribute(
                        "'NoneType' object has no attribute 'read'".to_string(),
                    ))
                }
            };
            if r.is_empty() {
                break;
            }
        }
        Ok(())
    }

    /// Cho goi tra loi bat dau bang `prefix` (va `r[3] == idx3` neu co), toi da `timeout_ms`.
    fn wait(&mut self, prefix: &[u8], timeout_ms: i64, idx3: Option<i64>) -> Result<bool, LcdError> {
        let end = self.clock.monotonic() + timeout_ms as f64 / 1000.0;
        while self.clock.monotonic() < end {
            let r = match self.hid.as_mut() {
                Some(h) => h.read(PACKET_LEN, 50).map_err(LcdError::from_hid)?,
                None => {
                    return Err(LcdError::Attribute(
                        "'NoneType' object has no attribute 'read'".to_string(),
                    ))
                }
            };
            if !r.is_empty()
                && r.len() >= prefix.len()
                && r[..prefix.len()] == *prefix
                && match idx3 {
                    None => true,
                    Some(i3) => r.len() >= 4 && r[3] as i64 == i3,
                }
            {
                return Ok(true);
            }

        }
        Ok(false)
    }

    /// Dat che do hien thi (0..4). Che do la thi van gui 0xDC truoc khi bao loi (nhu ban goc).
    pub fn set_mode(&mut self, mode: i64, index: i64) -> Result<(), LcdError> {
        self.send(&pkt(&[0xDC]))?;
        let p = match mode {
            MODE_OFF => pkt(&[0x51, 0x00]),
            MODE_WALLPAPER => pkt(&[0x51, 0x11, 0x00, index]),
            MODE_SLOT => pkt(&[0x51, 0x11, 0x01, index]),
            MODE_ANIM => pkt(&[0x51, 0x14, 0x00, index]),
            MODE_HWMON => pkt(&[0x51, 0x21]),
            other => {
                return Err(LcdError::Lcd(format!(
                    "Chế độ không hợp lệ: {other}"
                )))
            }
        };
        self.send(&p)
    }

    /// Do sang 0..100 (kep lai), kem co standby wallpaper.
    pub fn set_brightness(
        &mut self,
        level: i64,
        standby_wallpaper: bool,
    ) -> Result<(), LcdError> {
        let v = level.clamp(0, 100);
        let mut p = pkt(&[0x5C, 0x01]);
        p[5] = v as u8;
        p[9] = v as u8;
        p[10] = 0x14;
        p[15] = v as u8;
        p[16] = if standby_wallpaper { 0x14 } else { 0x00 };
        self.send(&p)
    }

    /// Bat che do Hardware Monitor: 0xDC, 0x52 [layout, 0, theme], roi `set_mode(MODE_HWMON)`.
    pub fn init_hw_monitor(&mut self, layout: i64, theme: i64) -> Result<(), LcdError> {
        self.send(&pkt(&[0xDC]))?;
        self.send(&pkt(&[0x52, 0x00, layout, 0x00, theme]))?;
        self.set_mode(MODE_HWMON, 0)
    }

    /// Day mot dong thong so: nhan ASCII khong dau toi da 17 byte, gia tri theo `panel_value`.
    pub fn update_telemetry(
        &mut self,
        slot: i64,
        label: &str,
        value: &str,
    ) -> Result<(), LcdError> {
        let mut p = pkt(&[0x53, slot]);
        let lb = label_bytes(label)?;
        let vb = panel_value_bytes(value)?;
        p[3..3 + lb.len()].copy_from_slice(&lb);
        p[21..21 + vb.len()].copy_from_slice(&vb);
        self.send(&p)
    }

    /// Xoa mot slot; tra `true` neu thiet bi ACK (0xEE 0x13, byte 3 = 0x03).
    pub fn delete_slot(&mut self, slot: i64, reset_mode: bool) -> Result<bool, LcdError> {
        self.drain()?;
        self.send(&pkt(&[0x72, 0x01, 0x01, slot]))?;
        self.clock.sleep(0.05);
        self.send(&pkt(&[0x73, 0x03, 0x00]))?;
        let ok = self.wait(&[0xEE, 0x13], 4000, Some(0x03))?;
        self.send(&pkt(&[0x72, 0x01, 0x00]))?;
        self.clock.sleep(0.05);
        if reset_mode {
            self.set_mode(MODE_WALLPAPER, 0)?;
        }
        Ok(ok)
    }

    /// Xoa nhieu slot, chi ve hinh nen 0 mot lan o cuoi; tra cac slot that bai.
    pub fn delete_slots(
        &mut self,
        slots: &[i64],
        mut progress: Option<&mut dyn FnMut(usize, usize, i64)>,
    ) -> Result<Vec<i64>, LcdError> {
        let mut failed: Vec<i64> = Vec::new();
        for (k, s) in slots.iter().enumerate() {
            if !self.delete_slot(*s, false)? {
                failed.push(*s);
            }
            if let Some(cb) = progress.as_deref_mut() {
                cb(k + 1, slots.len(), *s);
            }
        }
        self.set_mode(MODE_WALLPAPER, 0)?;
        Ok(failed)
    }

    /// Gui 0x72 01 00 (thoat ghi flash), bo qua moi loi, roi ngu 0.05 s.
    pub fn exit_flash(&mut self) {
        let _ = self.send(&pkt(&[0x72, 0x01, 0x00]));
        self.clock.sleep(0.05);
    }

    /// Tai anh JPEG len slot (chia khoi 4096 byte; ACK tung khoi 0xEE 0x14, cuoi 0xEE 0x13 FF).
    pub fn upload_jpeg(
        &mut self,
        jpeg_data: &[u8],
        slot: i64,
        show: bool,
        mut progress: Option<&mut dyn FnMut(f64)>,
    ) -> Result<(), LcdError> {
        if jpeg_data.is_empty() {
            return Err(LcdError::Lcd("Dữ liệu JPEG rỗng.".to_string()));
        }
        self.open_bulk()?;
        self.drain()?;
        self.send(&pkt(&[0x71, 0x01, 0x01]))?;
        let _ = self.wait(&[0xEE, 0x12], 1000, None)?;
        self.send(&pkt(&[0xF1]))?;
        self.clock.sleep(0.05);
        self.drain()?;
        self.send(&pkt(&[0x72, 0x01, 0x01, slot]))?;
        self.clock.sleep(0.05);
        self.drain()?;
        self.send(&pkt(&[0x73, 0x01]))?;
        let _ = self.wait(&[0xEE, 0x13], 1000, Some(0x01))?;
        let size = jpeg_data.len();
        self.send(&pkt(&[
            0x7F,
            0x02,
            (size & 0xFF) as i64,
            ((size >> 8) & 0xFF) as i64,
            ((size >> 16) & 0xFF) as i64,
            ((size >> 24) & 0xFF) as i64,
        ]))?;
        self.clock.sleep(0.05);
        self.drain()?;

        let padded_len = ((size + BULK_CHUNK - 1) / BULK_CHUNK) * BULK_CHUNK;
        let mut data = jpeg_data.to_vec();
        data.resize(padded_len, 0);

        // Phan nay nam trong try/except cua ban Python: loi -> _exit_flash roi nem lai.
        let transfer = (|| -> Result<(), LcdError> {
            let mut off = 0usize;
            while off < padded_len {
                let n = match self.usb.as_mut() {
                    Some(u) => u
                        .write(BULK_EP_OUT, &data[off..off + BULK_CHUNK], 5000)
                        .map_err(LcdError::from_bulk)?,
                    None => {
                        return Err(LcdError::Attribute(
                            "'NoneType' object has no attribute 'write'".to_string(),
                        ))
                    }
                };
                if n != BULK_CHUNK {
                    return Err(LcdError::Lcd(format!(
                        "Bulk ghi thieu tai offset {off} ({n} byte)."
                    )));
                }
                if !self.wait(&[0xEE, 0x14], 2000, None)? {
                    return Err(LcdError::Lcd(
                        "Hết thời gian chờ ACK chunk (EE 14).".to_string(),
                    ));
                }
                if let Some(cb) = progress.as_deref_mut() {
                    cb((off + BULK_CHUNK) as f64 / padded_len as f64);
                }
                off += BULK_CHUNK;
            }
            self.clock.sleep(0.05);
            self.send(&pkt(&[0x73, 0xFF]))?;
            if !self.wait(&[0xEE, 0x13], 5000, Some(0xFF))? {
                return Err(LcdError::Lcd(
                    "Hết thời gian chờ ACK ghi flash (EE 13 .. FF).".to_string(),
                ));
            }
            Ok(())
        })();
        if let Err(e) = transfer {
            self.exit_flash();
            return Err(e);
        }
        self.exit_flash();
        if show {
            self.set_mode(MODE_SLOT, slot)?;
        }
        Ok(())
    }
}

/// Thu tu slot firmware theo thu tu hien thi tren man (tren -> duoi, trai -> phai).
pub fn slot_order(theme: i64, n: usize) -> Vec<usize> {
    if theme.rem_euclid(HW_THEMES) == 3 {
        let n = n.clamp(1, LAYOUT_T3.len());
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by_key(|&s| {
            let (x, yt, yv) = LAYOUT_T3[s];
            (yt.min(yv) / 100, x)
        });
        order
    } else if n == 3 {
        vec![1, 0, 2]
    } else {
        (0..n).collect()
    }
}

/// Mot dong cau hinh `live.rows` da loc (chi dong co `sensor` that).
#[derive(Clone, Debug, PartialEq)]
pub struct LiveRow {
    pub sensor: String,
    pub label: String,
    pub fmt: Option<Value>,
    pub alt_sensor: Option<String>,
    pub alt_label: Option<String>,
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|x| x != 0.0).unwrap_or(true),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn py_int(v: &Value) -> Option<i64> {
    match v {
        Value::Bool(b) => Some(if *b { 1 } else { 0 }),
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f.trunc() as i64)),
        Value::String(s) => s.trim().replace('_', "").parse::<i64>().ok().or_else(|| {
            s.trim()
                .replace('_', "")
                .parse::<f64>()
                .ok()
                .map(|f| f.trunc() as i64)
        }),
        _ => None,
    }
}

fn py_float(v: &Value) -> Option<f64> {
    match v {
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().replace('_', "").parse::<f64>().ok(),
        _ => None,
    }
}

/// Nguon cam bien cho `LiveRunner` (tuong duong `hub.read()` tra dict `{ten: (gia_tri, don_vi)}`).
pub trait LiveSource {
    fn read(&mut self) -> Result<Value, String>;
}

impl<F: FnMut() -> Result<Value, String>> LiveSource for F {
    fn read(&mut self) -> Result<Value, String> {
        self()
    }
}

fn format_value_eval(
    val: &Value,
    unit: &Value,
    fmt: &Option<Value>,
    key: &str,
) -> Result<String, String> {
    let mut args = [
        val.clone(),
        unit.clone(),
        fmt.clone().unwrap_or(Value::Null),
        Value::String(key.to_string()),
    ];
    match hub::eval("format_value", &mut args) {
        Ok(Value::String(s)) => Ok(s),
        Ok(other) => Ok(other.to_string()),
        Err(e) => Err(if e.msg.is_empty() {
            e.kind.to_string()
        } else {
            e.msg
        }),
    }
}

/// Runner day thong so cam bien len man main (0x53), port `rog_lcd.LiveRunner`.
pub struct LiveRunner {
    cfg: Value,
    clock: Arc<dyn Clock>,
    log: Option<LogFn>,
    on_update: Option<Box<dyn FnMut(&[(String, String)]) + Send>>,
    rows: Vec<LiveRow>,
    theme: i64,
    n_rows: usize,
    order: Vec<usize>,
    interval: f64,
    push: bool,
    warned: BTreeSet<String>,
    use_fps: bool,
    began: bool,
}

impl LiveRunner {
    /// `cfg`: toan bo cau hinh app (doc `cfg["live"]["rows"]`, `theme`, `interval`).
    pub fn new(cfg: Value, clock: Arc<dyn Clock>) -> LiveRunner {
        LiveRunner {
            cfg,
            clock,
            log: None,
            on_update: None,
            rows: Vec::new(),
            theme: 0,
            n_rows: 1,
            order: Vec::new(),
            interval: 1.0,
            push: true,
            warned: BTreeSet::new(),
            use_fps: false,
            began: false,
        }
    }

    pub fn set_log(&mut self, log: impl FnMut(&str) + Send + 'static) {
        self.log = Some(Box::new(log));
    }

    pub fn set_on_update(&mut self, cb: impl FnMut(&[(String, String)]) + Send + 'static) {
        self.on_update = Some(Box::new(cb));
    }

    fn log(&mut self, msg: String) {
        if let Some(l) = self.log.as_mut() {
            l(&msg);
        }
    }

    /// Dong FPS co trong `n_rows` dong dau -> can bat PresentMon (viec cua app).
    pub fn uses_fps(&self) -> bool {
        self.use_fps
    }

    /// Dang day byte len man hay khong (false sau khi `init_hw_monitor`/`update_telemetry` loi).
    pub fn push_enabled(&self) -> bool {
        self.push
    }

    pub fn n_rows(&self) -> usize {
        self.n_rows
    }

    pub fn order(&self) -> &[usize] {
        &self.order
    }

    /// Phan dau `_run`: chon so dong, goi `init_hw_monitor(n_rows - 1, theme)`, tinh `slot_order`.
    pub fn begin(&mut self, dev: &mut LcdDevice) -> Result<(), LcdError> {
        let live = self
            .cfg
            .get("live")
            .and_then(Value::as_object)
            .ok_or_else(|| LcdError::Value("thieu cfg.live".to_string()))?;
        let theme = match live.get("theme") {
            None => 0,
            Some(v) => py_int(v).ok_or_else(|| LcdError::Value("theme khong hop le".to_string()))?,
        };
        let rows_val = live
            .get("rows")
            .and_then(Value::as_array)
            .ok_or_else(|| LcdError::Value("thieu cfg.live.rows".to_string()))?;
        let mut rows: Vec<LiveRow> = Vec::new();
        for r in rows_val {
            let sensor_v = r.get("sensor").cloned().unwrap_or(Value::Null);
            if !truthy(&sensor_v) {
                continue;
            }
            let sensor = sensor_v.as_str().unwrap_or("").to_string();
            let label = r
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let fmt = r.get("fmt").cloned();
            let alt_sensor = match r.get("alt_sensor") {
                Some(v) if truthy(v) => v.as_str().map(|s| s.to_string()),
                _ => None,
            };
            let alt_label = match r.get("alt_label") {
                Some(v) if truthy(v) => v.as_str().map(|s| s.to_string()),
                _ => None,
            };
            rows.push(LiveRow {
                sensor,
                label,
                fmt,
                alt_sensor,
                alt_label,
            });
        }
        let cap = HW_MAX[(theme.rem_euclid(HW_THEMES)) as usize];
        let n_rows = cap.min(rows.len()).max(1);
        let interval = match live.get("interval") {
            None => 1.0,
            Some(v) => py_float(v)
                .ok_or_else(|| LcdError::Value("interval khong hop le".to_string()))?,
        };
        self.theme = theme;
        self.rows = rows;
        self.n_rows = n_rows;
        self.interval = interval;
        self.push = true;
        self.warned.clear();
        let init = dev.init_hw_monitor((n_rows - 1) as i64, theme);
        match init {
            Ok(()) => self.log("Bật chế độ Hardware Monitor, đang đẩy thông số...".to_string()),
            Err(e) => {
                // khong mo duoc man -> van doc cam bien de tab Tong quan hien so that
                self.push = false;
                self.log(format!(
                    "Chưa đẩy được lên màn main ({}) – vẫn đọc cảm biến cho phần xem trước.",
                    e.message()
                ));
            }
        }
        self.order = slot_order(theme, n_rows);
        self.use_fps = self
            .rows
            .iter()
            .take(n_rows)
            .any(|r| r.sensor == VIRTUAL_FPS);
        self.began = true;
        Ok(())
    }

    fn process(
        &mut self,
        dev: &mut LcdDevice,
        data: &Value,
        shown: &mut Vec<(String, String)>,
    ) -> Result<(), String> {
        let rows: Vec<LiveRow> = self.rows.iter().take(self.n_rows).cloned().collect();
        for (i, row) in rows.iter().enumerate() {
            let mut key = row.sensor.clone();
            let mut label = row.label.clone();
            let mut fmt = row.fmt.clone();
            if key == VIRTUAL_FPS {
                if let Some(alt) = row.alt_sensor.as_ref() {
                    let first_is_none = match data.get(&key) {
                        None | Some(Value::Null) => true,
                        Some(Value::Array(a)) => a.first().map(|v| v.is_null()).unwrap_or(true),
                        Some(_) => false,
                    };
                    if first_is_none {
                        key = alt.clone();
                        if let Some(al) = row.alt_label.as_ref() {
                            if !al.is_empty() {
                                label = al.clone();
                            }
                        }
                        fmt = None;
                    }
                }
            }
            let txt: String = match data.get(&key) {
                Some(v) => {
                    let arr = v.as_array().ok_or_else(|| {
                        "cannot unpack non-iterable object".to_string()
                    })?;
                    let val = arr.first().cloned().unwrap_or(Value::Null);
                    let unit = arr.get(1).cloned().unwrap_or(Value::Null);
                    if val.is_null() {
                        "--".to_string()
                    } else {
                        format_value_eval(&val, &unit, &fmt, &key)?
                    }
                }
                None => {
                    if self.warned.insert(key.clone()) {
                        self.log(format!("Không tìm thấy cảm biến: {key}"));
                    }
                    "--".to_string()
                }
            };
            if self.push {
                let slot = self.order.get(i).copied().unwrap_or(i) as i64;
                match dev.update_telemetry(slot, &label, &txt) {
                    Ok(()) => {}
                    Err(e) => {
                        self.push = false;
                        self.log(format!(
                            "Mất kết nối màn main ({}) – chỉ còn xem trước.",
                            e.message()
                        ));
                    }
                }
            }
            shown.push((label, txt));
        }
        Ok(())
    }

    /// Mot vong `_loop`: doc cam bien, day cac dong, goi `on_update`, ngu `max(0.2, interval - dt)`.
    /// Tra ve cac dong da dua cho `on_update` (rong neu vong nay loi va khong goi `on_update`).
    pub fn step(&mut self, dev: &mut LcdDevice, sensors: &mut dyn LiveSource) -> Vec<(String, String)> {
        let t0 = self.clock.monotonic();
        let mut shown: Vec<(String, String)> = Vec::new();
        let mut delivered = false;
        match sensors.read() {
            Err(msg) => {
                self.log(format!("Lỗi live: {msg}"));
                self.clock.sleep(2.0);
            }
            Ok(data) => match self.process(dev, &data, &mut shown) {
                Ok(()) => {
                    if let Some(cb) = self.on_update.as_mut() {
                        cb(&shown);
                    }
                    delivered = true;
                }
                Err(msg) => {
                    self.log(format!("Lỗi live: {msg}"));
                    self.clock.sleep(2.0);
                }
            },
        }
        let dt = self.interval - (self.clock.monotonic() - t0);
        self.clock.sleep(dt.max(0.2));
        if delivered {
            shown
        } else {
            Vec::new()
        }
    }

    /// Chay den khi co `stop` (`begin` phai goi truoc).
    pub fn run(&mut self, dev: &mut LcdDevice, sensors: &mut dyn LiveSource, stop: &AtomicBool) {
        while !stop.load(Ordering::SeqCst) {
            self.step(dev, sensors);
        }
    }
}

/// Runner chuyen slot lien tuc cho anh dong (port `rog_lcd.SlideshowRunner`).
pub struct SlideshowRunner {
    clock: Arc<dyn Clock>,
    log: Option<LogFn>,
    base: i64,
    count: i64,
    fps: f64,
    index: i64,
}

impl SlideshowRunner {
    pub fn new(clock: Arc<dyn Clock>) -> SlideshowRunner {
        SlideshowRunner {
            clock,
            log: None,
            base: 0,
            count: 1,
            fps: 5.0,
            index: 0,
        }
    }

    pub fn set_log(&mut self, log: impl FnMut(&str) + Send + 'static) {
        self.log = Some(Box::new(log));
    }

    fn log(&mut self, msg: String) {
        if let Some(l) = self.log.as_mut() {
            l(&msg);
        }
    }

    /// Bat dau tu slot `base`, `count` slot, `fps` khung/giay (kep 0.5..30 nhu ban goc).
    pub fn start(&mut self, base: i64, count: i64, fps: f64) {
        self.base = base;
        self.count = count;
        self.fps = fps;
        self.index = 0;
    }

    pub fn index(&self) -> i64 {
        self.index
    }

    /// Mot vong `_run`: `set_mode(MODE_SLOT, base + i)`; loi -> log + dung (tra `false`);
    /// sau do ngu `max(0.0, period - elapsed)`.
    pub fn step(&mut self, dev: &mut LcdDevice) -> bool {
        let period = 1.0 / self.fps.min(30.0).max(0.5);
        let t0 = self.clock.monotonic();
        if let Err(e) = dev.set_mode(MODE_SLOT, self.base + self.index) {
            self.log(format!("Lỗi slideshow: {}", e.message()));
            return false;
        }
        if self.count > 0 {
            self.index = (self.index + 1) % self.count;
        }
        let elapsed = self.clock.monotonic() - t0;
        let wait = period - elapsed;
        self.clock.sleep(if wait > 0.0 { wait } else { 0.0 });
        true
    }

    /// Chay den khi co `stop` hoac `set_mode` loi.
    pub fn run(&mut self, dev: &mut LcdDevice, stop: &AtomicBool) {
        while !stop.load(Ordering::SeqCst) {
            if !self.step(dev) {
                break;
            }
        }
    }
}

#[cfg(test)]
mod timing_tests {
    use super::*;
    use crate::clock::FakeClock;
    use crate::fake::{FakeBulkBus, FakeHidBus, FakeHidDevice, FakeOp, FakeReply, FakeScript};
    use crate::io::HidInfo;
    use crate::io::WriteGate;
    use std::sync::Mutex;

    /// Dong ho cua "ma san pham": ghi lai moi lan `mb_lcd` goi sleep.
    /// Dong ho cua thiet bi gia la `FakeClock` rieng (cung trang thai) de
    /// khong dem nham lan thiet bi cho du han.
    struct CountingClock {
        inner: FakeClock,
        product: Arc<Mutex<Vec<f64>>>,
    }

    impl Clock for CountingClock {
        fn monotonic(&self) -> f64 {
            self.inner.monotonic()
        }
        fn wall(&self) -> f64 {
            self.inner.wall()
        }
        fn sleep(&self, seconds: f64) {
            if let Ok(mut g) = self.product.lock() {
                g.push(seconds);
            }
            self.inner.sleep(seconds);
        }
    }

    fn setup(
        script: FakeScript,
    ) -> (LcdDevice, FakeHidBus, FakeClock, Arc<Mutex<Vec<f64>>>) {
        let info = HidInfo {
            path: "h-t".to_string(),
            vid: ASUS_VID,
            pid: 0x1D93,
            interface_number: 1,
            usage_page: 0,
            usage: 0,
            product: "ASUS LCD".to_string(),
            serial: String::new(),
        };
        let clock = FakeClock::at(0.0);
        let bus = FakeHidBus::with_devices(
            WriteGate::closed(),
            vec![FakeHidDevice::new(info).with_script(script)],
        )
        .with_clock(clock.clone());
        let bus_view = bus.clone();
        let product = Arc::new(Mutex::new(Vec::new()));
        let product_clock = Arc::new(CountingClock {
            inner: clock.clone(),
            product: Arc::clone(&product),
        });
        let bulk = FakeBulkBus::new(WriteGate::closed());
        let mut dev = LcdDevice::new(Arc::new(bus), Arc::new(bulk), product_clock, None);
        dev.open(None, false).expect("open");
        (dev, bus_view, clock, product)
    }

    fn reads(bus: &FakeHidBus) -> Vec<(usize, u32)> {
        bus.ops()
            .into_iter()
            .filter_map(|o| match o {
                FakeOp::Read {
                    max_len, timeout_ms, ..
                } => Some((max_len, timeout_ms)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn drain_khong_tu_ngu_khi_hid_tra_rong() {
        let mut script = FakeScript::new();
        script.push_read(FakeReply::timeout());
        let (mut dev, bus, clock, product) = setup(script);
        dev.drain().expect("drain");
        // Ma san pham khong goi sleep nao trong drain.
        assert!(product.lock().map(|g| g.is_empty()).unwrap_or(false));
        // Chi 1 lan doc (han 20 ms); dong ho thiet bi gia da tien dung 20 ms.
        assert_eq!(reads(&bus), vec![(PACKET_LEN, 20)]);
        assert_eq!(clock.sleeps(), vec![0.02]);
        assert!((clock.monotonic() - 0.02).abs() < 1e-12);
    }

    #[test]
    fn wait_200ms_doc_dung_4_lan_han_50ms() {
        let (mut dev, bus, clock, product) = setup(FakeScript::new());
        let ok = dev
            .wait(&[0xEE, 0x13], 200, None)
            .expect("wait");
        assert!(!ok);
        let r = reads(&bus);
        assert_eq!(r, vec![(PACKET_LEN, 50); 4]);
        assert_eq!(clock.sleeps(), vec![0.05; 4]);
        // Ma san pham khong tu ngu; thoi gian chi den tu thiet bi gia.
        assert!(product.lock().map(|g| g.is_empty()).unwrap_or(false));
        assert!((clock.monotonic() - 0.2).abs() < 1e-9);
    }
}
