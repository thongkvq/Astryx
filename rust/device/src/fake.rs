//! Thiet bi gia cho test (`FakeHidBus`, `FakeBulkBus`) va kich ban tra loi.
//!
//! - Khai bao san danh sach thiet bi, kich ban tra loi theo hang doi thao tac
//!   hoac theo byte lenh da nhan (`FakeScript::on_write`), loi cai san
//!   (timeout, bi giu, bi rut, ghi thieu byte).
//! - Ghi lai theo thu tu moi thao tac `open/write/read/get_feature/send_feature/close`
//!   kem du byte / do dai / han cho va ket qua.
//! - Thiet bi gia hoi `WriteGate` truoc moi lan gui byte (write/send_feature),
//!   giong ban that tren Windows.
//!
//! Kich ban hang doi: moi buoc co the chi dinh loai thao tac (`FakeCall`).
//! Khi hang doi het: ghi thanh cong du byte, doc thanh cong tra rong (HID)
//! hoac `Timeout` (bulk), giong thiet bi that.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::clock::FakeClock;
use crate::io::Clock;
use crate::io::{
    BulkBus, BulkDev, DeviceKind, HidBus, HidDev, HidInfo, IoError, IoResult, WriteGate,
};
use crate::win::{pad_report, strip_zero_report_id};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Loi cai san cho mot thao tac hoac luc mo thiet bi.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FakeErr {
    Timeout,
    NotFound(String),
    Busy(String),
    Gone(String),
    Other(String),
}

impl FakeErr {
    pub fn timeout() -> FakeErr {
        FakeErr::Timeout
    }

    pub fn not_found(msg: impl Into<String>) -> FakeErr {
        FakeErr::NotFound(msg.into())
    }

    pub fn busy(msg: impl Into<String>) -> FakeErr {
        FakeErr::Busy(msg.into())
    }

    pub fn gone(msg: impl Into<String>) -> FakeErr {
        FakeErr::Gone(msg.into())
    }

    pub fn other(msg: impl Into<String>) -> FakeErr {
        FakeErr::Other(msg.into())
    }

    pub fn to_io(&self) -> IoError {
        match self {
            FakeErr::Timeout => IoError::Timeout,
            FakeErr::NotFound(s) => IoError::NotFound(s.clone()),
            FakeErr::Busy(s) => IoError::Busy(s.clone()),
            FakeErr::Gone(s) => IoError::Gone(s.clone()),
            FakeErr::Other(s) => IoError::Other(s.clone()),
        }
    }
}

impl From<FakeErr> for IoError {
    fn from(e: FakeErr) -> IoError {
        e.to_io()
    }
}

/// Ket qua cua mot thao tac I/O trong kich ban.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FakeReply {
    /// Doc/feature: du lieu tra ve. Ghi/feature-send: ghi du (tra do dai that).
    Ok(Vec<u8>),
    /// Ghi thieu byte: tra `min(n, do dai du lieu)`.
    Partial(usize),
    Err(FakeErr),
}

impl FakeReply {
    pub fn ok(bytes: impl Into<Vec<u8>>) -> FakeReply {
        FakeReply::Ok(bytes.into())
    }

    /// Ghi/feature-send thanh cong du byte (voi doc: tra rong).
    pub fn full() -> FakeReply {
        FakeReply::Ok(Vec::new())
    }

    pub fn partial(n: usize) -> FakeReply {
        FakeReply::Partial(n)
    }

    pub fn err(e: FakeErr) -> FakeReply {
        FakeReply::Err(e)
    }

    pub fn timeout() -> FakeReply {
        FakeReply::Err(FakeErr::Timeout)
    }
}

impl From<FakeErr> for FakeReply {
    fn from(e: FakeErr) -> FakeReply {
        FakeReply::Err(e)
    }
}

impl From<Vec<u8>> for FakeReply {
    fn from(v: Vec<u8>) -> FakeReply {
        FakeReply::Ok(v)
    }
}

impl From<&[u8]> for FakeReply {
    fn from(v: &[u8]) -> FakeReply {
        FakeReply::Ok(v.to_vec())
    }
}

/// Loai thao tac de khop buoc kich ban.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FakeCall {
    Write,
    Read,
    GetFeature,
    SendFeature,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeStep {
    /// `None` = khop moi thao tac.
    pub call: Option<FakeCall>,
    pub reply: FakeReply,
}

/// Tra loi cho lan doc ke tiep sau khi nhan mot lenh ghi bat dau bang `prefix`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeCommandRule {
    pub prefix: Vec<u8>,
    pub reply: FakeReply,
}

/// Kich ban tra loi cua mot thiet bi gia.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FakeScript {
    queue: VecDeque<FakeStep>,
    by_command: Vec<FakeCommandRule>,
}

impl FakeScript {
    pub fn new() -> FakeScript {
        FakeScript::default()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty() && self.by_command.is_empty()
    }

    pub fn len(&self) -> usize {
        self.queue.len()
    }

    /// Them mot buoc khop `call` (hang doi, theo thu tu thao tac).
    pub fn push(&mut self, call: FakeCall, reply: impl Into<FakeReply>) -> &mut FakeScript {
        self.queue.push_back(FakeStep {
            call: Some(call),
            reply: reply.into(),
        });
        self
    }

    /// Them mot buoc khop moi thao tac.
    pub fn push_any(&mut self, reply: impl Into<FakeReply>) -> &mut FakeScript {
        self.queue.push_back(FakeStep {
            call: None,
            reply: reply.into(),
        });
        self
    }

    pub fn push_write(&mut self, reply: impl Into<FakeReply>) -> &mut FakeScript {
        self.push(FakeCall::Write, reply)
    }

    pub fn push_read(&mut self, reply: impl Into<FakeReply>) -> &mut FakeScript {
        self.push(FakeCall::Read, reply)
    }

    pub fn push_get_feature(&mut self, reply: impl Into<FakeReply>) -> &mut FakeScript {
        self.push(FakeCall::GetFeature, reply)
    }

    pub fn push_send_feature(&mut self, reply: impl Into<FakeReply>) -> &mut FakeScript {
        self.push(FakeCall::SendFeature, reply)
    }

    /// Them luat theo lenh da nhan: sau lan ghi bat dau bang `prefix`,
    /// lan doc ke tiep tra ve `reply`.
    pub fn on_write(
        &mut self,
        prefix: &[u8],
        reply: impl Into<FakeReply>,
    ) -> &mut FakeScript {
        self.by_command.push(FakeCommandRule {
            prefix: prefix.to_vec(),
            reply: reply.into(),
        });
        self
    }

    fn next(&mut self, call: FakeCall) -> Option<FakeReply> {
        if let Some(front) = self.queue.front() {
            if front.call.is_none() || front.call == Some(call) {
                return self.queue.pop_front().map(|s| s.reply);
            }
        }
        None
    }

    fn match_command(&self, data: &[u8]) -> Option<FakeReply> {
        self.by_command
            .iter()
            .find(|r| data.starts_with(&r.prefix))
            .map(|r| r.reply.clone())
    }
}

/// Thiet bi dich cua mot thao tac (duong dan HID hoac bo vid/pid/interface).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FakeTarget {
    Hid(String),
    Bulk {
        vid: u16,
        pid: u16,
        interface: u8,
    },
}

/// Nhat ky mot thao tac, theo thu tu xay ra.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FakeOp {
    Open {
        target: FakeTarget,
        kind: DeviceKind,
        result: Result<(), IoError>,
    },
    Write {
        target: FakeTarget,
        /// Dia chi endpoint (bulk); `None` voi HID.
        ep: Option<u8>,
        data: Vec<u8>,
        timeout_ms: u32,
        result: Result<usize, IoError>,
    },
    Read {
        target: FakeTarget,
        ep: Option<u8>,
        max_len: usize,
        timeout_ms: u32,
        result: Result<Vec<u8>, IoError>,
    },
    GetFeature {
        target: FakeTarget,
        report_id: u8,
        len: usize,
        result: Result<Vec<u8>, IoError>,
    },
    SendFeature {
        target: FakeTarget,
        data: Vec<u8>,
        result: Result<usize, IoError>,
    },
    Close {
        target: FakeTarget,
    },
}

// --------------------------------------------------------------------- HID

/// Mot thiet bi HID gia.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeHidDevice {
    pub info: HidInfo,
    pub open_error: Option<FakeErr>,
    /// Neu co: `write` dem 0 cho du do dai nay (nhu `OutputReportByteLength`).
    pub output_report_len: Option<usize>,
    /// Neu co: `send_feature` dem 0 cho du do dai nay.
    pub feature_report_len: Option<usize>,
    pub script: FakeScript,
}

impl FakeHidDevice {
    pub fn new(info: HidInfo) -> FakeHidDevice {
        FakeHidDevice {
            info,
            open_error: None,
            output_report_len: None,
            feature_report_len: None,
            script: FakeScript::new(),
        }
    }

    pub fn with_open_error(mut self, err: FakeErr) -> FakeHidDevice {
        self.open_error = Some(err);
        self
    }

    pub fn with_report_lens(
        mut self,
        output_report_len: Option<usize>,
        feature_report_len: Option<usize>,
    ) -> FakeHidDevice {
        self.output_report_len = output_report_len;
        self.feature_report_len = feature_report_len;
        self
    }

    pub fn with_script(mut self, script: FakeScript) -> FakeHidDevice {
        self.script = script;
        self
    }
}

struct HidState {
    devices: Vec<FakeHidDevice>,
    ops: Vec<FakeOp>,
}

/// Bus HID gia. Kich ban cua thiet bi duoc sao lai luc `open` (mo lai → kich ban
/// chay lai tu dau).
#[derive(Clone)]
pub struct FakeHidBus {
    inner: Arc<Mutex<HidState>>,
    gate: WriteGate,
    /// Neu co: `read` tra rong thi dong ho nay tien dung `timeout_ms` (nhu
    /// hidapi cho du han). Mac dinh khong gan de test khac khong doi.
    clock: Option<FakeClock>,
}

impl FakeHidBus {
    pub fn new(gate: WriteGate) -> FakeHidBus {
        FakeHidBus {
            inner: Arc::new(Mutex::new(HidState {
                devices: Vec::new(),
                ops: Vec::new(),
            })),
            gate,
            clock: None,
        }
    }

    /// Gan dong ho gia de lan `read` rong lam dong ho tien dung han cho.
    pub fn with_clock(mut self, clock: FakeClock) -> FakeHidBus {
        self.clock = Some(clock);
        self
    }

    pub fn with_devices(gate: WriteGate, devices: Vec<FakeHidDevice>) -> FakeHidBus {
        let bus = FakeHidBus::new(gate);
        {
            let mut g = lock(&bus.inner);
            g.devices = devices;
        }
        bus
    }

    pub fn add_device(&self, dev: FakeHidDevice) {
        lock(&self.inner).devices.push(dev);
    }

    /// Toan bo nhat ky thao tac theo thu tu.
    pub fn ops(&self) -> Vec<FakeOp> {
        lock(&self.inner).ops.clone()
    }

    pub fn clear_ops(&self) {
        lock(&self.inner).ops.clear();
    }
}

impl Default for FakeHidBus {
    fn default() -> FakeHidBus {
        FakeHidBus::new(WriteGate::closed())
    }
}

impl HidBus for FakeHidBus {
    fn enumerate(&self, vid: u16, pid: u16) -> IoResult<Vec<HidInfo>> {
        let g = lock(&self.inner);
        Ok(g.devices
            .iter()
            .filter(|d| (vid == 0 || d.info.vid == vid) && (pid == 0 || d.info.pid == pid))
            .map(|d| d.info.clone())
            .collect())
    }

    fn open(&self, path: &str, kind: DeviceKind) -> IoResult<Box<dyn HidDev>> {
        let target = FakeTarget::Hid(path.to_string());
        let mut g = lock(&self.inner);
        let Some(idx) = g.devices.iter().position(|d| d.info.path == path) else {
            let err = IoError::NotFound(format!("không thấy thiết bị HID {path}"));
            g.ops.push(FakeOp::Open {
                target,
                kind,
                result: Err(err.clone()),
            });
            return Err(err);
        };
        if let Some(e) = &g.devices[idx].open_error {
            let err = e.to_io();
            g.ops.push(FakeOp::Open {
                target,
                kind,
                result: Err(err.clone()),
            });
            return Err(err);
        }
        let spec = g.devices[idx].clone();
        g.ops.push(FakeOp::Open {
            target: target.clone(),
            kind,
            result: Ok(()),
        });
        drop(g);
        Ok(Box::new(FakeHidDev {
            inner: Arc::clone(&self.inner),
            target,
            kind,
            gate: self.gate.clone(),
            output_report_len: spec.output_report_len,
            feature_report_len: spec.feature_report_len,
            script: spec.script,
            pending: None,
            clock: self.clock.clone(),
        }))
    }
}

struct FakeHidDev {
    inner: Arc<Mutex<HidState>>,
    target: FakeTarget,
    kind: DeviceKind,
    gate: WriteGate,
    output_report_len: Option<usize>,
    feature_report_len: Option<usize>,
    script: FakeScript,
    /// Tra loi cua luat `on_write`, danh cho lan doc ke tiep.
    pending: Option<FakeReply>,
    clock: Option<FakeClock>,
}

impl Drop for FakeHidDev {
    fn drop(&mut self) {
        lock(&self.inner).ops.push(FakeOp::Close {
            target: self.target.clone(),
        });
    }
}

impl HidDev for FakeHidDev {
    fn write(&mut self, data: &[u8]) -> IoResult<usize> {
        if let Err(e) = self.gate.check(self.kind) {
            lock(&self.inner).ops.push(FakeOp::Write {
                target: self.target.clone(),
                ep: None,
                data: data.to_vec(),
                timeout_ms: 0,
                result: Err(e.clone()),
            });
            return Err(e);
        }
        let padded = match self.output_report_len {
            Some(n) => pad_report(data, n),
            None => data.to_vec(),
        };
        let result = match self.script.next(FakeCall::Write) {
            Some(FakeReply::Err(e)) => Err(e.to_io()),
            Some(FakeReply::Partial(n)) => Ok(n.min(padded.len())),
            Some(FakeReply::Ok(_)) | None => Ok(padded.len()),
        };
        if result.is_ok() {
            if let Some(reply) = self.script.match_command(&padded) {
                self.pending = Some(reply);
            }
        }
        lock(&self.inner).ops.push(FakeOp::Write {
            target: self.target.clone(),
            ep: None,
            data: padded,
            timeout_ms: 0,
            result: result.clone(),
        });
        result
    }

    fn read(&mut self, max_len: usize, timeout_ms: u32) -> IoResult<Vec<u8>> {
        let reply = self
            .pending
            .take()
            .or_else(|| self.script.next(FakeCall::Read));
        let result = match reply {
            None => Ok(Vec::new()),
            Some(FakeReply::Err(FakeErr::Timeout)) => Ok(Vec::new()),
            Some(FakeReply::Err(e)) => Err(e.to_io()),
            Some(FakeReply::Ok(mut bytes)) => {
                if bytes.len() > max_len {
                    bytes.truncate(max_len);
                }
                Ok(strip_zero_report_id(&bytes))
            }
            Some(FakeReply::Partial(_)) => Ok(Vec::new()),
        };
        if let Some(clock) = &self.clock {
            if matches!(&result, Ok(v) if v.is_empty()) {
                clock.sleep(timeout_ms as f64 / 1000.0);
            }
        }
        lock(&self.inner).ops.push(FakeOp::Read {
            target: self.target.clone(),
            ep: None,
            max_len,
            timeout_ms,
            result: result.clone(),
        });
        result
    }

    fn get_feature(&mut self, report_id: u8, len: usize) -> IoResult<Vec<u8>> {
        let result = match self.script.next(FakeCall::GetFeature) {
            None => Ok(vec![0u8; len]),
            Some(FakeReply::Err(e)) => Err(e.to_io()),
            Some(FakeReply::Ok(mut bytes)) => {
                if bytes.len() > len {
                    bytes.truncate(len);
                }
                Ok(bytes)
            }
            Some(FakeReply::Partial(_)) => Ok(Vec::new()),
        };
        lock(&self.inner).ops.push(FakeOp::GetFeature {
            target: self.target.clone(),
            report_id,
            len,
            result: result.clone(),
        });
        result
    }

    fn send_feature(&mut self, data: &[u8]) -> IoResult<usize> {
        if let Err(e) = self.gate.check(self.kind) {
            lock(&self.inner).ops.push(FakeOp::SendFeature {
                target: self.target.clone(),
                data: data.to_vec(),
                result: Err(e.clone()),
            });
            return Err(e);
        }
        let padded = match self.feature_report_len {
            Some(n) => pad_report(data, n),
            None => data.to_vec(),
        };
        let result = match self.script.next(FakeCall::SendFeature) {
            Some(FakeReply::Err(e)) => Err(e.to_io()),
            Some(FakeReply::Partial(n)) => Ok(n.min(padded.len())),
            Some(FakeReply::Ok(_)) | None => Ok(padded.len()),
        };
        lock(&self.inner).ops.push(FakeOp::SendFeature {
            target: self.target.clone(),
            data: padded,
            result: result.clone(),
        });
        result
    }
}

// -------------------------------------------------------------------- bulk

/// Mot thiet bi bulk USB gia.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeBulkDevice {
    pub vid: u16,
    pub pid: u16,
    pub interface: u8,
    /// `(endpoint OUT dau tien, endpoint IN dau tien)`; `None` = khong co.
    pub endpoints: (Option<u8>, Option<u8>),
    pub open_error: Option<FakeErr>,
    pub script: FakeScript,
}

impl FakeBulkDevice {
    pub fn new(vid: u16, pid: u16, interface: u8) -> FakeBulkDevice {
        FakeBulkDevice {
            vid,
            pid,
            interface,
            endpoints: (None, None),
            open_error: None,
            script: FakeScript::new(),
        }
    }

    pub fn with_endpoints(
        mut self,
        out: Option<u8>,
        inn: Option<u8>,
    ) -> FakeBulkDevice {
        self.endpoints = (out, inn);
        self
    }

    pub fn with_open_error(mut self, err: FakeErr) -> FakeBulkDevice {
        self.open_error = Some(err);
        self
    }

    pub fn with_script(mut self, script: FakeScript) -> FakeBulkDevice {
        self.script = script;
        self
    }
}

struct BulkState {
    devices: Vec<FakeBulkDevice>,
    ops: Vec<FakeOp>,
}

/// Bus bulk USB gia. Kich ban cua thiet bi duoc sao lai luc `open`.
#[derive(Clone)]
pub struct FakeBulkBus {
    inner: Arc<Mutex<BulkState>>,
    gate: WriteGate,
}

impl FakeBulkBus {
    pub fn new(gate: WriteGate) -> FakeBulkBus {
        FakeBulkBus {
            inner: Arc::new(Mutex::new(BulkState {
                devices: Vec::new(),
                ops: Vec::new(),
            })),
            gate,
        }
    }

    pub fn with_devices(gate: WriteGate, devices: Vec<FakeBulkDevice>) -> FakeBulkBus {
        let bus = FakeBulkBus::new(gate);
        {
            let mut g = lock(&bus.inner);
            g.devices = devices;
        }
        bus
    }

    pub fn add_device(&self, dev: FakeBulkDevice) {
        lock(&self.inner).devices.push(dev);
    }

    /// Toan bo nhat ky thao tac theo thu tu.
    pub fn ops(&self) -> Vec<FakeOp> {
        lock(&self.inner).ops.clone()
    }

    pub fn clear_ops(&self) {
        lock(&self.inner).ops.clear();
    }
}

impl Default for FakeBulkBus {
    fn default() -> FakeBulkBus {
        FakeBulkBus::new(WriteGate::closed())
    }
}

impl BulkBus for FakeBulkBus {
    fn open(
        &self,
        vid: u16,
        pid: u16,
        interface: u8,
        kind: DeviceKind,
    ) -> IoResult<Box<dyn BulkDev>> {
        let target = FakeTarget::Bulk { vid, pid, interface };
        let mut g = lock(&self.inner);
        let found = g
            .devices
            .iter()
            .find(|d| d.vid == vid && d.pid == pid && d.interface == interface)
            .cloned();
        let Some(spec) = found else {
            let err = IoError::NotFound(format!(
                "không thấy thiết bị USB {:04x}:{:04x} (interface {})",
                vid, pid, interface
            ));
            g.ops.push(FakeOp::Open {
                target,
                kind,
                result: Err(err.clone()),
            });
            return Err(err);
        };
        if let Some(e) = &spec.open_error {
            let err = e.to_io();
            g.ops.push(FakeOp::Open {
                target,
                kind,
                result: Err(err.clone()),
            });
            return Err(err);
        }
        g.ops.push(FakeOp::Open {
            target: target.clone(),
            kind,
            result: Ok(()),
        });
        drop(g);
        Ok(Box::new(FakeBulkDev {
            inner: Arc::clone(&self.inner),
            target,
            kind,
            gate: self.gate.clone(),
            endpoints: spec.endpoints,
            script: spec.script,
            pending: None,
        }))
    }
}

struct FakeBulkDev {
    inner: Arc<Mutex<BulkState>>,
    target: FakeTarget,
    kind: DeviceKind,
    gate: WriteGate,
    endpoints: (Option<u8>, Option<u8>),
    script: FakeScript,
    /// Tra loi cua luat `on_write`, danh cho lan doc ke tiep.
    pending: Option<FakeReply>,
}

impl Drop for FakeBulkDev {
    fn drop(&mut self) {
        lock(&self.inner).ops.push(FakeOp::Close {
            target: self.target.clone(),
        });
    }
}

impl BulkDev for FakeBulkDev {
    fn endpoints(&self) -> (Option<u8>, Option<u8>) {
        self.endpoints
    }

    fn write(&mut self, ep: u8, data: &[u8], timeout_ms: u32) -> IoResult<usize> {
        if let Err(e) = self.gate.check(self.kind) {
            lock(&self.inner).ops.push(FakeOp::Write {
                target: self.target.clone(),
                ep: Some(ep),
                data: data.to_vec(),
                timeout_ms,
                result: Err(e.clone()),
            });
            return Err(e);
        }
        let result = match self.script.next(FakeCall::Write) {
            Some(FakeReply::Err(e)) => Err(e.to_io()),
            Some(FakeReply::Partial(n)) => Ok(n.min(data.len())),
            Some(FakeReply::Ok(_)) | None => Ok(data.len()),
        };
        if result.is_ok() {
            if let Some(reply) = self.script.match_command(data) {
                self.pending = Some(reply);
            }
        }
        lock(&self.inner).ops.push(FakeOp::Write {
            target: self.target.clone(),
            ep: Some(ep),
            data: data.to_vec(),
            timeout_ms,
            result: result.clone(),
        });
        result
    }

    fn read(&mut self, ep: u8, max_len: usize, timeout_ms: u32) -> IoResult<Vec<u8>> {
        let result = match self
            .pending
            .take()
            .or_else(|| self.script.next(FakeCall::Read))
        {
            None => Err(IoError::Timeout),
            Some(FakeReply::Err(e)) => Err(e.to_io()),
            Some(FakeReply::Ok(mut bytes)) => {
                if bytes.len() > max_len {
                    bytes.truncate(max_len);
                }
                Ok(bytes)
            }
            Some(FakeReply::Partial(_)) => Ok(Vec::new()),
        };
        lock(&self.inner).ops.push(FakeOp::Read {
            target: self.target.clone(),
            ep: Some(ep),
            max_len,
            timeout_ms,
            result: result.clone(),
        });
        result
    }
}
