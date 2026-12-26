//! Lai man TURZX 5.2" (USB 1CBE:0050) tren `BulkBus` + `Clock`.
//!
//! Chuyen lop `Screen` trong `turzx/device.py` (dong 168-402) sang Rust.
//! Goi tin dung `astryx_core::turzx_proto`; khong goi Windows hay USB truc tiep.
//! Thong bao loi tieng Viet co dau va loai loi giu nhu ban Python
//! (`DeviceError`/`DeviceNotFound`/`DeviceBusy`/`DeviceLost`/`ValueError`),
//! them `WriteLocked` khi khoa ghi cua thiet bi dang dong.

use std::fmt;
use std::io::Cursor;
use std::sync::Arc;

use astryx_core::turzx_proto;
use astryx_render::pil::{Image as PilImage, Mode as PilMode};
use image::{ImageFormat, RgbaImage};

use crate::io::{BulkBus, BulkDev, Clock, DeviceKind, IoError};

/// Loi khi noi chuyen voi man TURZX.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScreenError {
    /// Loi chung (vd loi tim thiet bi khong phai busy).
    DeviceError(String),
    DeviceNotFound(String),
    DeviceBusy(String),
    DeviceLost(String),
    /// Loi tham so, tuong ung `ValueError` cua Python.
    ValueError(String),
    /// Khoa ghi cua thiet bi nay dang dong; khong co byte nao ra thiet bi.
    WriteLocked(DeviceKind),
}

impl ScreenError {
    /// Ten loai loi, trung voi ten lop ngoai le cua ban Python.
    pub fn kind(&self) -> &'static str {
        match self {
            ScreenError::DeviceError(_) => "DeviceError",
            ScreenError::DeviceNotFound(_) => "DeviceNotFound",
            ScreenError::DeviceBusy(_) => "DeviceBusy",
            ScreenError::DeviceLost(_) => "DeviceLost",
            ScreenError::ValueError(_) => "ValueError",
            ScreenError::WriteLocked(_) => "WriteLocked",
        }
    }

    pub fn message(&self) -> String {
        match self {
            ScreenError::DeviceError(s)
            | ScreenError::DeviceNotFound(s)
            | ScreenError::DeviceBusy(s)
            | ScreenError::DeviceLost(s)
            | ScreenError::ValueError(s) => s.clone(),
            ScreenError::WriteLocked(k) => IoError::WriteLocked(*k).to_string(),
        }
    }
}

impl fmt::Display for ScreenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for ScreenError {}

fn py_repr_str(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::new();
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7F => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn hex_spaced(data: &[u8]) -> String {
    data.iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn make_packet(cmd: i64, payload: &[u8], timestamp_ms: i64) -> Result<Vec<u8>, ScreenError> {
    turzx_proto::packet(cmd, payload, timestamp_ms).map_err(|_| {
        ScreenError::ValueError(format!(
            "payload của lệnh tối đa 492 byte, nhận {}",
            payload.len()
        ))
    })
}

/// Chuoi chat luong JPEG thu lan luot: `quality` roi ha dan toi 40.
fn quality_chain(quality: i64) -> Vec<i64> {
    let start = quality.clamp(1, 100);
    let mut chain = vec![start];
    for &q in turzx_proto::JPEG_QUALITIES.iter() {
        if q < start {
            chain.push(q);
        }
    }
    if chain.last().copied().unwrap_or(start) > 40 {
        chain.push(40);
    }
    chain
}

fn encode_jpeg_rgb(
    rgb: &[u8],
    w: u32,
    h: u32,
    quality: i64,
) -> Result<(u8, Vec<u8>), ScreenError> {
    let mut blob: Vec<u8> = Vec::new();
    for level in quality_chain(quality) {
        // Cung bo ma hoa 4:2:0 voi man main (xem `jpeg.rs`).
        blob = crate::jpeg::encode(rgb, w, h, level as u8)
            .map_err(|e| ScreenError::DeviceError(format!("lỗi mã hoá JPEG: {e}")))?;
        if blob.len() <= turzx_proto::MAX_PAYLOAD {
            break;
        }
    }
    Ok((turzx_proto::CMD_JPEG, blob))
}

/// Nhu `encode_jpeg_rgb` nhung nguon la anh ngang `src_w`x`src_h`; xoay 90 do
/// thuan chieu ngay trong luot RGB -> YCbCr, khong tao buffer xoay trung gian.
fn encode_jpeg_rgb_rotated90(
    rgb: &[u8],
    src_w: u32,
    src_h: u32,
    quality: i64,
) -> Result<(u8, Vec<u8>), ScreenError> {
    let mut blob: Vec<u8> = Vec::new();
    for level in quality_chain(quality) {
        blob = crate::jpeg::encode_rotated90_rgb(rgb, src_w, src_h, level as u8)
            .map_err(|e| ScreenError::DeviceError(format!("lỗi mã hoá JPEG: {e}")))?;
        if blob.len() <= turzx_proto::MAX_PAYLOAD {
            break;
        }
    }
    Ok((turzx_proto::CMD_JPEG, blob))
}

/// Xoay 90 do thuan chieu (nhu `image::imageops::rotate90`) va bo alpha/doi
/// sang RGB trong mot luot, khong qua anh RGBA trung gian.
fn rotate90_rgb_rgba(img: &RgbaImage) -> Vec<u8> {
    let (w, h) = img.dimensions();
    let raw = img.as_raw();
    let mut out = vec![0u8; (w as usize) * (h as usize) * 3];
    for y in 0..h {
        for x in 0..w {
            let di = ((x * h + (h - 1 - y)) * 3) as usize;
            let si = ((y * w + x) * 4) as usize;
            out[di] = raw[si];
            out[di + 1] = raw[si + 1];
            out[di + 2] = raw[si + 2];
        }
    }
    out
}

/// Nhu `rotate90_rgb_rgba` cho anh `astryx_render::pil` (RGB/RGBA/L).
fn rotate90_rgb_pil(img: &PilImage) -> Vec<u8> {
    let w = img.width() as usize;
    let h = img.height() as usize;
    let raw = img.data();
    let ch = img.mode().channels();
    let mut out = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let di = (x * h + (h - 1 - y)) * 3;
            let si = (y * w + x) * ch;
            match ch {
                4 => {
                    out[di] = raw[si];
                    out[di + 1] = raw[si + 1];
                    out[di + 2] = raw[si + 2];
                }
                3 => {
                    out[di] = raw[si];
                    out[di + 1] = raw[si + 1];
                    out[di + 2] = raw[si + 2];
                }
                _ => {
                    let g = raw[si];
                    out[di] = g;
                    out[di + 1] = g;
                    out[di + 2] = g;
                }
            }
        }
    }
    out
}

fn rotate90_rgba_pil(img: &PilImage) -> Option<RgbaImage> {
    let w = img.width() as usize;
    let h = img.height() as usize;
    let raw = img.data();
    let ch = img.mode().channels();
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let di = (x * h + (h - 1 - y)) * 4;
            let si = (y * w + x) * ch;
            match img.mode() {
                PilMode::Rgba => out[di..di + 4].copy_from_slice(&raw[si..si + 4]),
                PilMode::Rgb => {
                    out[di] = raw[si];
                    out[di + 1] = raw[si + 1];
                    out[di + 2] = raw[si + 2];
                    out[di + 3] = 255;
                }
                PilMode::L => {
                    let g = raw[si];
                    out[di] = g;
                    out[di + 1] = g;
                    out[di + 2] = g;
                    out[di + 3] = 255;
                }
            }
        }
    }
    RgbaImage::from_raw(h as u32, w as u32, out)
}

fn encode_png(img: &RgbaImage) -> Result<Vec<u8>, ScreenError> {
    let mut out: Vec<u8> = Vec::new();
    {
        let mut cur = Cursor::new(&mut out);
        img.write_to(&mut cur, ImageFormat::Png)
            .map_err(|e| ScreenError::DeviceError(format!("lỗi mã hoá PNG: {e}")))?;
    }
    Ok(out)
}

/// RGBA (da dung huong) -> RGB -> JPEG, khong xoay.
fn encode_jpeg_rgba(img: &RgbaImage, quality: i64) -> Result<(u8, Vec<u8>), ScreenError> {
    let (w, h) = img.dimensions();
    let raw = img.as_raw();
    let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
    for px in raw.chunks_exact(4) {
        rgb.extend_from_slice(&px[..3]);
    }
    encode_jpeg_rgb(&rgb, w, h, quality)
}

fn encode_frame(img: &RgbaImage) -> Result<(u8, Vec<u8>), ScreenError> {
    let png = encode_png(img)?;
    if png.len() <= turzx_proto::MAX_PAYLOAD {
        return Ok((turzx_proto::CMD_PNG, png));
    }
    // Vuot 1 MiB: lui ve JPEG (lenh 101, RGB) chat luong giam dan tu 90.
    encode_jpeg_rgba(img, turzx_proto::JPEG_QUALITIES[0])
}

/// Mot ket noi toi man TURZX. Dung: `let mut s = Screen::new(...); s.open()?; s.show_landscape(...)?`.
pub struct Screen {
    bus: Box<dyn BulkBus>,
    clock: Arc<dyn Clock>,
    tz_offset_secs: i64,
    dev: Option<Box<dyn BulkDev>>,
    ep_out: Option<u8>,
    ep_in: Option<u8>,
    firmware: String,
    streaming: bool,
    chunk_size: usize,
}

impl Screen {
    /// `tz_offset_secs`: gio dia phuong lech UTC (giay, vd +25200 cho UTC+7),
    /// dung de tinh mili-giay ke tu nua dem trong goi tin.
    pub fn new(bus: Box<dyn BulkBus>, clock: Arc<dyn Clock>, tz_offset_secs: i64) -> Screen {
        Screen {
            bus,
            clock,
            tz_offset_secs,
            dev: None,
            ep_out: None,
            ep_in: None,
            firmware: String::new(),
            streaming: false,
            chunk_size: turzx_proto::DEFAULT_CHUNK_SIZE,
        }
    }

    pub fn firmware(&self) -> &str {
        &self.firmware
    }

    pub fn streaming(&self) -> bool {
        self.streaming
    }

    pub fn chunk_size(&self) -> usize {
        self.chunk_size
    }

    pub fn is_open(&self) -> bool {
        self.dev.is_some()
    }

    fn now_ms(&self) -> i64 {
        turzx_proto::ms_since_midnight(self.clock.wall(), self.tz_offset_secs)
    }

    /// Tim man, lay endpoint, dong bo; tra ve chuoi firmware (vd `turzx_0001_0015`).
    pub fn open(&mut self) -> Result<String, ScreenError> {
        let dev = match self
            .bus
            .open(turzx_proto::VID, turzx_proto::PID, 0, DeviceKind::Turzx)
        {
            Ok(d) => d,
            Err(IoError::NotFound(s)) => {
                // Loi lay interface 0 da co thong bao day du; con lai la "khong thay man".
                if s.starts_with("không lấy được interface 0 của màn:") {
                    return Err(ScreenError::DeviceNotFound(s));
                }
                return Err(ScreenError::DeviceNotFound(
                    "không thấy màn 1CBE:0050 (chưa cắm, hoặc TURZX.exe đang giữ)".to_string(),
                ));
            }
            Err(IoError::Busy(s)) => {
                // Tang duoi da co thong bao day du (vd luc dang bi giu) thi giu nguyen.
                if s.starts_with("màn đang bị giữ: ")
                    || s.starts_with("không mở được màn 1CBE:0050: ")
                {
                    return Err(ScreenError::DeviceBusy(s));
                }
                return Err(ScreenError::DeviceBusy(format!(
                    "không mở được màn 1CBE:0050: {s}"
                )));
            }
            Err(IoError::WriteLocked(k)) => return Err(ScreenError::WriteLocked(k)),
            Err(e) => return Err(ScreenError::DeviceError(format!("lỗi tìm thiết bị: {e}"))),
        };
        let (ep_out, ep_in) = dev.endpoints();
        if ep_out.is_none() || ep_in.is_none() {
            drop(dev);
            return Err(ScreenError::DeviceNotFound(
                "interface 0 của màn thiếu endpoint bulk OUT/IN".to_string(),
            ));
        }
        self.dev = Some(dev);
        self.ep_out = ep_out;
        self.ep_in = ep_in;
        let mut reply: Vec<u8> = Vec::new();
        for _ in 0..3 {
            self.drain();
            let ts = self.now_ms();
            let pkt = make_packet(turzx_proto::CMD_SYNC as i64, &[], ts)?;
            reply = self.send(&pkt, true, turzx_proto::TIMEOUT_MS, None)?;
            if reply.first().copied() == Some(turzx_proto::CMD_SYNC) {
                break;
            }
        }
        if reply.len() < 2 || reply[1] != turzx_proto::REPLY_OK {
            let head = &reply[..reply.len().min(4)];
            self.close();
            return Err(ScreenError::DeviceLost(format!(
                "sync không được xác nhận: {}",
                hex_spaced(head)
            )));
        }
        self.firmware = turzx_proto::_decode_firmware(&reply);
        Ok(self.firmware.clone())
    }

    /// Nha thiet bi; goi duoc nhieu lan. Dang stream thi gui 123 truoc (loi bo qua).
    pub fn close(&mut self) {
        if self.streaming && self.ep_out.is_some() {
            self.stop_stream();
        }
        self.streaming = false;
        let dev = self.dev.take();
        self.ep_out = None;
        self.ep_in = None;
        drop(dev);
    }

    /// Dat do sang 0..100 (ngoai dai thi kep lai).
    pub fn brightness(&mut self, level: i64) -> Result<Vec<u8>, ScreenError> {
        let level = level.clamp(0, 100);
        let arg = ((level as f64) / 100.0 * turzx_proto::CMD_BRIGHTNESS_MAX as f64) as u8;
        let ts = self.now_ms();
        let pkt = make_packet(turzx_proto::CMD_BRIGHTNESS as i64, &[arg], ts)?;
        self.send(&pkt, true, turzx_proto::TIMEOUT_MS, None)
    }

    /// Gui dashboard ngang 1280x720: xoay 270 -> JPEG (lenh 101) hoac PNG (lenh 102).
    pub fn show_landscape(
        &mut self,
        img: &RgbaImage,
        fmt: &str,
        quality: i64,
    ) -> Result<Vec<u8>, ScreenError> {
        let (w, h) = img.dimensions();
        if (w, h) != (turzx_proto::PANEL_H, turzx_proto::PANEL_W) {
            return Err(ScreenError::ValueError(format!(
                "ảnh phải là {}x{} (ngang), nhận ({}, {})",
                turzx_proto::PANEL_H,
                turzx_proto::PANEL_W,
                w,
                h
            )));
        }
        let mode = if fmt.is_empty() {
            "jpeg".to_string()
        } else {
            fmt.trim().to_lowercase()
        };
        let (cmd, blob) = match mode.as_str() {
            "jpeg" => {
                // PIL ROTATE_270 = quay 270 do nguoc chieu kim dong ho = 90 do
                // thuan chieu; xoay + bo alpha + sang RGB trong mot luot.
                let rgb = rotate90_rgb_rgba(img);
                encode_jpeg_rgb(&rgb, h, w, quality)?
            }
            "png" => {
                let portrait = image::imageops::rotate90(img);
                encode_frame(&portrait)?
            }
            _ => {
                return Err(ScreenError::ValueError(format!(
                    "fmt phải là \"jpeg\" hoặc \"png\", nhận {}",
                    py_repr_str(fmt)
                )))
            }
        };
        let ts = self.now_ms();
        let data = turzx_proto::show_landscape(&blob, cmd as i64, ts)
            .map_err(|_| ScreenError::ValueError("lệnh ảnh quá dài".to_string()))?;
        self.send(&data, true, turzx_proto::TIMEOUT_MS, None)
    }

    /// Nhu `show_landscape` nhung nhan thang `astryx_render::pil::Image` (duong
    /// runner dung): khong tao RGBA trung gian, xoay RGB roi nen JPEG mot luot.
    pub fn show_pil_landscape(
        &mut self,
        img: &PilImage,
        fmt: &str,
        quality: i64,
    ) -> Result<Vec<u8>, ScreenError> {
        let (w, h) = (img.width(), img.height());
        if (w, h) != (turzx_proto::PANEL_H, turzx_proto::PANEL_W) {
            return Err(ScreenError::ValueError(format!(
                "ảnh phải là {}x{} (ngang), nhận ({}, {})",
                turzx_proto::PANEL_H,
                turzx_proto::PANEL_W,
                w,
                h
            )));
        }
        let mode = if fmt.is_empty() {
            "jpeg".to_string()
        } else {
            fmt.trim().to_lowercase()
        };
        let (cmd, blob) = match mode.as_str() {
            "jpeg" => {
                if img.mode() == PilMode::Rgb {
                    encode_jpeg_rgb_rotated90(img.data(), w, h, quality)?
                } else {
                    let rgb = rotate90_rgb_pil(img);
                    encode_jpeg_rgb(&rgb, h, w, quality)?
                }
            }
            "png" => {
                let portrait = rotate90_rgba_pil(img).ok_or_else(|| {
                    ScreenError::ValueError("ảnh gửi màn không hợp lệ".to_string())
                })?;
                encode_frame(&portrait)?
            }
            _ => {
                return Err(ScreenError::ValueError(format!(
                    "fmt phải là \"jpeg\" hoặc \"png\", nhận {}",
                    py_repr_str(fmt)
                )))
            }
        };
        let ts = self.now_ms();
        let data = turzx_proto::show_landscape(&blob, cmd as i64, ts)
            .map_err(|_| ScreenError::ValueError("lệnh ảnh quá dài".to_string()))?;
        self.send(&data, true, turzx_proto::TIMEOUT_MS, None)
    }

    /// Don stream cu roi vao che do stream; tra ve kich thuoc chunk (byte).
    pub fn start_stream(
        &mut self,
        fps: i64,
        brightness: Option<i64>,
    ) -> Result<usize, ScreenError> {
        self.streaming = false;
        self.stream_cmd(turzx_proto::CMD_STREAM_STOP, &[])?;
        for cmd in turzx_proto::CMD_STREAM_INIT {
            self.stream_cmd(cmd, &[])?;
        }
        if let Some(level) = brightness {
            self.brightness(level)?;
        }
        self.stream_cmd(turzx_proto::CMD_STREAM_AFTER_BRIGHTNESS, &[])?;
        // Xoa lop PNG cu: gui anh trong suot hoan toan qua duong PNG ngang.
        let transparent = RgbaImage::from_pixel(
            turzx_proto::PANEL_H,
            turzx_proto::PANEL_W,
            image::Rgba([0, 0, 0, 0]),
        );
        self.show_landscape(&transparent, "png", 90)?;
        let f = fps.clamp(1, 255) as u8;
        self.stream_cmd(turzx_proto::CMD_STREAM_FPS, &[f])?;
        let reply = self.stream_cmd(turzx_proto::CMD_STREAM_CHUNK_SIZE, &[])?;
        let mut size = 0usize;
        if reply.len() >= 12 {
            let bytes = [reply[8], reply[9], reply[10], reply[11]];
            size = u32::from_be_bytes(bytes) as usize;
        }
        if !(turzx_proto::MIN_CHUNK_SIZE..=turzx_proto::MAX_CHUNK_SIZE).contains(&size) {
            size = turzx_proto::DEFAULT_CHUNK_SIZE;
        }
        self.chunk_size = size;
        self.streaming = true;
        Ok(size)
    }

    /// Gui mot chunk video (lenh 121) roi hoi hang doi (122); tra do sau hang doi.
    pub fn feed(&mut self, chunk: &[u8], last: bool) -> Result<u8, ScreenError> {
        if chunk.len() > turzx_proto::MAX_CHUNK_SIZE {
            return Err(ScreenError::ValueError(format!(
                "chunk tối đa {} byte, nhận {}",
                turzx_proto::MAX_CHUNK_SIZE,
                chunk.len()
            )));
        }
        let mut args = Vec::with_capacity(5);
        args.extend_from_slice(&(chunk.len() as u32).to_be_bytes());
        args.push(if last { 1 } else { 0 });
        let ts = self.now_ms();
        let mut pkt = make_packet(turzx_proto::CMD_STREAM_CHUNK as i64, &args, ts)?;
        pkt.extend_from_slice(chunk);
        self.send(
            &pkt,
            turzx_proto::STREAM_DRAIN,
            turzx_proto::STREAM_TIMEOUT_MS,
            Some(turzx_proto::CMD_STREAM_CHUNK),
        )?;
        self.stream_status()
    }

    /// So chunk video con trong hang doi cua man (lenh 122, reply byte 8).
    pub fn stream_status(&mut self) -> Result<u8, ScreenError> {
        let ts = self.now_ms();
        let pkt = make_packet(turzx_proto::CMD_STREAM_FLOW as i64, &[], ts)?;
        let reply = self.send(
            &pkt,
            turzx_proto::STREAM_DRAIN,
            turzx_proto::TIMEOUT_MS,
            Some(turzx_proto::CMD_STREAM_FLOW),
        )?;
        Ok(if reply.len() > 8 { reply[8] } else { 0 })
    }

    /// Dung stream (123) va xoa lop PNG 102 con lai.
    pub fn clear_overlay(&mut self) -> Result<(), ScreenError> {
        self.streaming = false;
        self.stream_cmd(turzx_proto::CMD_STREAM_STOP, &[])?;
        let transparent = RgbaImage::from_pixel(
            turzx_proto::PANEL_H,
            turzx_proto::PANEL_W,
            image::Rgba([0, 0, 0, 0]),
        );
        self.show_landscape(&transparent, "png", 90)?;
        Ok(())
    }

    /// Gui 123 de man dung phat; loi (mat man) bo qua vi day la luc don dep.
    pub fn stop_stream(&mut self) {
        self.streaming = false;
        if self.ep_out.is_none() {
            return;
        }
        let ts = self.now_ms();
        let Ok(pkt) = turzx_proto::packet(turzx_proto::CMD_STREAM_STOP as i64, &[], ts) else {
            return;
        };
        let _ = self.send(&pkt, true, turzx_proto::TIMEOUT_MS, None);
    }

    fn stream_cmd(&mut self, cmd: u8, args: &[u8]) -> Result<Vec<u8>, ScreenError> {
        let ts = self.now_ms();
        let pkt = make_packet(cmd as i64, args, ts)?;
        let reply = self.send(&pkt, true, turzx_proto::TIMEOUT_MS, None)?;
        if reply.len() < 2 || reply[1] != turzx_proto::REPLY_OK {
            let head = &reply[..reply.len().min(4)];
            return Err(ScreenError::DeviceLost(format!(
                "lệnh {cmd} không được xác nhận: {}",
                hex_spaced(head)
            )));
        }
        Ok(reply)
    }

    /// Doc bo moi phan hoi con sot trong endpoint IN (toi da 8 goi, 100 ms moi lan).
    fn drain(&mut self) {
        let Some(ep_in) = self.ep_in else {
            return;
        };
        for _ in 0..8 {
            let ok = match self.dev.as_mut() {
                Some(dev) => dev.read(ep_in, turzx_proto::REPLY_SIZE, 100).is_ok(),
                None => return,
            };
            if !ok {
                return;
            }
        }
    }

    /// Ghi mot goi (lenh + payload) va doc phan hoi 512 byte.
    fn send(
        &mut self,
        data: &[u8],
        drain: bool,
        timeout: u32,
        expect: Option<u8>,
    ) -> Result<Vec<u8>, ScreenError> {
        let (Some(ep_out), Some(ep_in), Some(dev)) =
            (self.ep_out, self.ep_in, self.dev.as_mut())
        else {
            return Err(ScreenError::DeviceLost("chưa open() màn".to_string()));
        };
        let outcome: Result<Vec<u8>, IoError> = (|| {
            let n = dev.write(ep_out, data, timeout)?;
            if n != data.len() {
                // Giao thuc theo goi: khong ghi not phan thieu, bao loi de dong/mo lai man.
                return Err(IoError::Other(format!(
                    "ghi USB thiếu byte: {} / {} byte",
                    n,
                    data.len()
                )));
            }
            let mut reply = dev.read(ep_in, turzx_proto::REPLY_SIZE, turzx_proto::TIMEOUT_MS)?;
            if let Some(exp) = expect {
                for _ in 0..(turzx_proto::DRAIN_READS * 2) {
                    if reply.first().copied() == Some(exp) {
                        break;
                    }
                    reply = dev.read(ep_in, turzx_proto::REPLY_SIZE, turzx_proto::TIMEOUT_MS)?;
                }
            }
            if drain {
                for _ in 0..turzx_proto::DRAIN_READS {
                    if dev.read(ep_in, turzx_proto::REPLY_SIZE, 100).is_err() {
                        break;
                    }
                }
            }
            Ok(reply)
        })();
        match outcome {
            Ok(reply) => Ok(reply),
            // Khoa ghi dong: tra dung WriteLocked, khong nuot thanh DeviceLost.
            Err(IoError::WriteLocked(kind)) => Err(ScreenError::WriteLocked(kind)),
            Err(e) => Err(ScreenError::DeviceLost(format!("lỗi USB khi gửi lệnh: {e}"))),
        }
    }
}
