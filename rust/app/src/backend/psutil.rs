//! Cong don bo dem mang/o dia kieu psutil (dung chung cho nguon Windows va test Linux).
//!
//! Cac ham o day thuan tinh: nhan so lieu da doc tu he dieu hanh, khong goi API OS.
//! Moi phep cong dung saturating_add de khong panic khi bo dem gan tran u64.

use serde_json::{Map, Value};

use astryx_core::py::round_nd;

/// Thong so bo nho cho snapshot kieu `psutil.virtual_memory()`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VmStats {
    pub total: u64,
    pub available: u64,
}

/// Cong bo dem mang: tra `(bytes_recv, bytes_sent)`.
pub fn sum_net<I>(rows: I) -> (u64, u64)
where
    I: IntoIterator<Item = (u64, u64)>,
{
    let mut recv: u64 = 0;
    let mut sent: u64 = 0;
    for (r, s) in rows {
        recv = recv.saturating_add(r);
        sent = sent.saturating_add(s);
    }
    (recv, sent)
}

/// Cong bo dem o dia: tra `(read_bytes, write_bytes)`.
pub fn sum_disk<I>(rows: I) -> (u64, u64)
where
    I: IntoIterator<Item = (u64, u64)>,
{
    let mut read: u64 = 0;
    let mut write: u64 = 0;
    for (r, w) in rows {
        read = read.saturating_add(r);
        write = write.saturating_add(w);
    }
    (read, write)
}

/// JSON mang: `{"bytes_recv": ..., "bytes_sent": ...}` (thu tu khoa giong psutil).
pub fn net_json(recv: u64, sent: u64) -> Value {
    let mut m = Map::new();
    m.insert("bytes_recv".to_string(), Value::from(recv));
    m.insert("bytes_sent".to_string(), Value::from(sent));
    Value::Object(m)
}

/// JSON o dia: `{"read_bytes": ..., "write_bytes": ...}` (thu tu khoa giong psutil).
pub fn disk_json(read: u64, write: u64) -> Value {
    let mut m = Map::new();
    m.insert("read_bytes".to_string(), Value::from(read));
    m.insert("write_bytes".to_string(), Value::from(write));
    Value::Object(m)
}

/// Tinh JSON mang tu cac hang `(bytes_recv, bytes_sent)` (bo qua lieu/loi o caller).
pub fn net_json_from_rows<I>(rows: I) -> Value
where
    I: IntoIterator<Item = (u64, u64)>,
{
    let (recv, sent) = sum_net(rows);
    net_json(recv, sent)
}

/// Tinh JSON o dia tu cac hang `(read_bytes, write_bytes)` (bo qua lieu/loi o caller).
pub fn disk_json_from_rows<I>(rows: I) -> Value
where
    I: IntoIterator<Item = (u64, u64)>,
{
    let (read, write) = sum_disk(rows);
    disk_json(read, write)
}

/// `percent` giong `psutil.virtual_memory()` / `win::system::memory_status`:
/// round((total - available) / total * 100, 1), 0.0 neu total = 0.
pub fn vm_percent(total: u64, available: u64) -> f64 {
    if total == 0 {
        return 0.0;
    }
    let used = total.saturating_sub(available);
    round_nd((used as f64 / total as f64) * 100.0, 1)
}

/// JSON bo nho: `{"total": ..., "available": ..., "percent": ...}`.
pub fn vm_json(total: u64, available: u64) -> Value {
    let mut m = Map::new();
    m.insert("total".to_string(), Value::from(total));
    m.insert("available".to_string(), Value::from(available));
    m.insert("percent".to_string(), Value::from(vm_percent(total, available)));
    Value::Object(m)
}

/// Snapshot day du cho DataFeed: `{"vm": {...}, "net": ..., "disk": ...}`.
///
/// `vm = None` nghia la khong co du lieu bo nho -> khong co psutil (tra `None`).
/// `net`/`disk` = `None` thi ghi `Value::Null` (core `DataFeed.build` tu xu ly null).
pub fn psutil_snapshot_json(
    vm: Option<VmStats>,
    net: Option<Value>,
    disk: Option<Value>,
) -> Option<Value> {
    let vm = vm?;
    let mut m = Map::new();
    m.insert("vm".to_string(), vm_json(vm.total, vm.available));
    m.insert("net".to_string(), net.unwrap_or(Value::Null));
    m.insert("disk".to_string(), disk.unwrap_or(Value::Null));
    Some(Value::Object(m))
}

/// Toc do tu hai moc bo dem (bytes) trong `dt_ms` mili giay, don vi MB/s.
///
/// Bo dem quay ve 0 (cur < prev) hoac dt khong hop le -> 0.0, khong bao gio am.
pub fn delta_rate(prev_bytes: u64, cur_bytes: u64, dt_ms: f64) -> f64 {
    if !dt_ms.is_finite() || dt_ms <= 0.0 {
        return 0.0;
    }
    let delta = cur_bytes.saturating_sub(prev_bytes) as f64;
    let rate = delta / (dt_ms / 1000.0) / 1_000_000.0;
    if !rate.is_finite() || rate <= 0.0 {
        0.0
    } else {
        rate
    }
}
