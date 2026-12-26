//! Bo doc input report D5 NEXT / LEAKSHIELD: chi doc, giai ma bang core,
//! mot buoc `step()` goi rieng trong test, co `stop`, khong gui byte nao.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use astryx_device::aqua::{D5NextReader, LeakshieldReader};
use astryx_device::clock::FakeClock;
use astryx_device::fake::{FakeHidBus, FakeHidDevice, FakeOp, FakeReply, FakeScript};
use astryx_device::io::{Clock, DeviceKind, HidBus, HidInfo, IoError, IoResult, WriteGate};
use serde_json::{json, Value};

const VID: u16 = 0x0C70;
const D5_PID: u16 = 0xF00E;
const LEAK_PID: u16 = 0xF014;
const TS: f64 = 1_766_000_040.0;

fn put(buf: &mut [u8], off: usize, val: u16) {
    let b = val.to_be_bytes();
    if off + 2 <= buf.len() {
        buf[off] = b[0];
        buf[off + 1] = b[1];
    }
}

fn input_d5() -> Vec<u8> {
    let mut b = vec![0u8; 162];
    b[0] = 1;
    put(&mut b, 0x0D, 1027);
    b[0x18..0x1C].copy_from_slice(&488u32.to_be_bytes());
    put(&mut b, 0x37, 1163);
    put(&mut b, 0x39, 460);
    put(&mut b, 0x57, 2838);
    put(&mut b, 0x59, 0);
    let base = 0x6C;
    put(&mut b, base, 7000);
    put(&mut b, base + 2, 1160);
    put(&mut b, base + 4, 1231);
    put(&mut b, base + 6, 1431);
    put(&mut b, base + 8, 4046);
    let base = 0x5F;
    put(&mut b, base, 7000);
    put(&mut b, base + 2, 1160);
    b
}

fn input_leak() -> Vec<u8> {
    let mut b = vec![0u8; 512];
    b[0] = 1;
    put(&mut b, 285, 1000);
    put(&mut b, 265, 2500);
    put(&mut b, 101, 3000);
    b
}

fn hid_info(path: &str, pid: u16) -> HidInfo {
    HidInfo {
        path: path.to_string(),
        vid: VID,
        pid,
        interface_number: 1,
        usage_page: 0xFF00,
        usage: 0,
        product: String::new(),
        serial: String::new(),
    }
}

fn no_send_ops(bus: &FakeHidBus) -> bool {
    !bus.ops()
        .iter()
        .any(|op| matches!(op, FakeOp::Write { .. } | FakeOp::SendFeature { .. }))
}

fn log_sink() -> (Arc<Mutex<Vec<String>>>, impl Fn(&str) + Send + Sync + 'static) {
    let logs: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let l2 = Arc::clone(&logs);
    let f = move |m: &str| {
        if let Ok(mut g) = l2.lock() {
            g.push(m.to_string());
        }
    };
    (logs, f)
}

fn log_vec(logs: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    match logs.lock() {
        Ok(g) => g.clone(),
        Err(e) => e.into_inner().clone(),
    }
}

#[test]
fn d5_reader_step_doc_loi_mat_ket_noi() {
    let valid = input_d5();
    let mut script = FakeScript::new();
    script.push_read(FakeReply::ok(valid));
    script.push_read(FakeReply::timeout());
    let gate = WriteGate::closed();
    let dev = FakeHidDevice::new(hid_info("fake-d5", D5_PID)).with_script(script);
    let bus = FakeHidBus::with_devices(gate, vec![dev]);
    let bus_ops = bus.clone();
    let clock = Arc::new(FakeClock::at(TS));
    let (logs, logf) = log_sink();
    let reader = D5NextReader::new(Box::new(bus), clock.clone()).with_log(logf);

    let snap0 = reader.snapshot();
    assert_eq!(snap0["connected"], json!(false));
    assert_eq!(snap0["coolant"], Value::Null);
    assert_eq!(snap0["ts"], json!(TS));

    reader.step();
    let snap1 = reader.snapshot();
    assert_eq!(snap1["connected"], json!(true));
    assert_eq!(snap1["coolant"], json!(28.38));
    assert_eq!(snap1["pump"]["rpm"], json!(4046));
    assert_eq!(snap1["pump"]["pct"], json!(70.0));
    assert_eq!(snap1["flow_lh"], Value::Null);
    // snapshot dat truoc khi cho 1 giay, nen ts van la luc doc.
    assert!((snap1["ts"].as_f64().unwrap_or(0.0) - TS).abs() < 1e-6);
    assert!((clock.slept_total() - 1.0).abs() < 1e-9);
    assert_eq!(log_vec(&logs), vec!["D5 NEXT: đã kết nối (0C70:F00E).".to_string()]);

    // Lan doc timeout: report rong -> mat ket noi, dong handle, cho 5 giay.
    reader.step();
    let snap2 = reader.snapshot();
    assert_eq!(snap2["connected"], json!(false));
    assert_eq!(snap2["coolant"], Value::Null);
    assert_eq!(snap2["pump"]["rpm"], Value::Null);
    assert!((snap2["ts"].as_f64().unwrap_or(0.0) - (TS + 1.0)).abs() < 1e-6);
    assert!((clock.slept_total() - 6.0).abs() < 1e-9);
    assert_eq!(
        log_vec(&logs),
        vec![
            "D5 NEXT: đã kết nối (0C70:F00E).".to_string(),
            "D5 NEXT: đã mất kết nối (report rỗng hoặc không hợp lệ) – thử lại sau 5 giây."
                .to_string(),
        ]
    );
    let closes = bus_ops
        .ops()
        .iter()
        .filter(|op| matches!(op, FakeOp::Close { .. }))
        .count();
    assert_eq!(closes, 1, "phai dong handle khi read loi");

    // Mo lai (script mo phong lai tu dau): doc duoc lai.
    reader.step();
    let snap3 = reader.snapshot();
    assert_eq!(snap3["connected"], json!(true));
    assert_eq!(snap3["coolant"], json!(28.38));
    assert_eq!(log_vec(&logs).len(), 3);
    assert!(no_send_ops(&bus_ops), "bo doc khong duoc gui byte nao");

    // stop roi step: dong handle, snapshot giu nguyen.
    reader.stop();
    reader.step();
    assert_eq!(reader.snapshot()["connected"], json!(true));
    let closes = bus_ops
        .ops()
        .iter()
        .filter(|op| matches!(op, FakeOp::Close { .. }))
        .count();
    assert_eq!(closes, 2);
    assert!(no_send_ops(&bus_ops));
}

#[test]
fn d5_reader_khong_co_thiet_bi_va_loi_enumerate() {
    let clock = Arc::new(FakeClock::at(TS));
    let (logs, logf) = log_sink();
    let bus = FakeHidBus::new(WriteGate::closed());
    let reader = D5NextReader::new(Box::new(bus), clock.clone()).with_log(logf);
    reader.step();
    assert_eq!(reader.snapshot()["connected"], json!(false));
    assert!((clock.slept_total() - 5.0).abs() < 1e-9);
    assert_eq!(
        log_vec(&logs),
        vec!["D5 NEXT: chưa kết nối (không thấy thiết bị 0C70:F00E) – thử lại mỗi 5 giây."
            .to_string()]
    );
    reader.step();
    assert_eq!(log_vec(&logs).len(), 1, "chi log chua ket noi mot lan");
    assert!((clock.slept_total() - 10.0).abs() < 1e-9);

    struct EnumErrBus;
    impl HidBus for EnumErrBus {
        fn enumerate(&self, _vid: u16, _pid: u16) -> IoResult<Vec<HidInfo>> {
            Err(IoError::Other("lỗi dò thiết bị".to_string()))
        }
        fn open(&self, _path: &str, _kind: DeviceKind) -> IoResult<Box<dyn astryx_device::io::HidDev>> {
            Err(IoError::NotFound("không mở".to_string()))
        }
    }
    let clock2 = Arc::new(FakeClock::at(TS));
    let (logs2, logf2) = log_sink();
    let reader2 = D5NextReader::new(Box::new(EnumErrBus), clock2.clone()).with_log(logf2);
    reader2.step();
    assert_eq!(
        log_vec(&logs2),
        vec!["D5 NEXT: chưa kết nối (lỗi dò thiết bị) – thử lại mỗi 5 giây.".to_string()]
    );
    assert!((clock2.slept_total() - 5.0).abs() < 1e-9);
}

#[test]
fn leak_reader_step_va_report_ngan() {
    let valid = input_leak();
    let mut script = FakeScript::new();
    script.push_read(FakeReply::ok(valid));
    script.push_read(FakeReply::timeout());
    let bus = FakeHidBus::with_devices(
        WriteGate::closed(),
        vec![FakeHidDevice::new(hid_info("fake-leak", LEAK_PID)).with_script(script)],
    );
    let bus_ops = bus.clone();
    let clock = Arc::new(FakeClock::at(TS));
    let (logs, logf) = log_sink();
    let reader = LeakshieldReader::new(Box::new(bus), clock.clone()).with_log(logf);
    assert_eq!(reader.snapshot()["connected"], json!(false));
    reader.step();
    let s1 = reader.snapshot();
    assert_eq!(s1["connected"], json!(true));
    assert_eq!(s1["pressure_mbar"], json!(100.0));
    assert_eq!(s1["temp1"], json!(25.0));
    assert_eq!(s1["pump_rpm"], json!(3000.0));
    assert_eq!(s1["temp2"], Value::Null);
    assert_eq!(log_vec(&logs), vec!["LEAKSHIELD: đã kết nối (0C70:F014).".to_string()]);
    assert!((clock.slept_total() - 1.0).abs() < 1e-9);

    reader.step();
    assert_eq!(reader.snapshot()["connected"], json!(false));
    assert_eq!(reader.snapshot()["pressure_mbar"], Value::Null);
    assert_eq!(
        log_vec(&logs),
        vec![
            "LEAKSHIELD: đã kết nối (0C70:F014).".to_string(),
            "LEAKSHIELD: đã mất kết nối (read rỗng) – thử lại sau 5 giây.".to_string(),
        ]
    );
    assert!((clock.slept_total() - 6.0).abs() < 1e-9);
    assert!(no_send_ops(&bus_ops));

    // Report ngan nhung khong rong: Python coi la ket noi, moi truong None.
    let mut script2 = FakeScript::new();
    script2.push_read(FakeReply::ok(vec![1u8, 2, 3]));
    let bus2 = FakeHidBus::with_devices(
        WriteGate::closed(),
        vec![FakeHidDevice::new(hid_info("fake-leak", LEAK_PID)).with_script(script2)],
    );
    let bus2_ops = bus2.clone();
    let clock2 = Arc::new(FakeClock::at(TS));
    let (logs2, logf2) = log_sink();
    let reader2 = LeakshieldReader::new(Box::new(bus2), clock2).with_log(logf2);
    reader2.step();
    let s = reader2.snapshot();
    assert_eq!(s["connected"], json!(true));
    assert_eq!(s["pressure_mbar"], Value::Null);
    assert_eq!(s["pump_rpm"], Value::Null);
    assert_eq!(log_vec(&logs2), vec!["LEAKSHIELD: đã kết nối (0C70:F014).".to_string()]);
    assert!(no_send_ops(&bus2_ops));
}

struct SlowClock {
    start: Instant,
}

impl Clock for SlowClock {
    fn monotonic(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }
    fn wall(&self) -> f64 {
        TS + self.start.elapsed().as_secs_f64()
    }
    fn sleep(&self, _seconds: f64) {
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn reader_start_stop_luong_nen() {
    let mut script = FakeScript::new();
    for _ in 0..4 {
        script.push_read(FakeReply::ok(input_d5()));
    }
    let bus = FakeHidBus::with_devices(
        WriteGate::closed(),
        vec![FakeHidDevice::new(hid_info("fake-d5", D5_PID)).with_script(script)],
    );
    let bus_ops = bus.clone();
    let clock = Arc::new(SlowClock {
        start: Instant::now(),
    });
    let reader = Arc::new(D5NextReader::new(Box::new(bus), clock));
    assert!(reader.start(), "lan dau phai tao luong");
    let mut tries = 0;
    while !(reader.snapshot()["connected"] == json!(true)) && tries < 200 {
        thread::sleep(Duration::from_millis(5));
        tries += 1;
    }
    assert_eq!(reader.snapshot()["connected"], json!(true));
    assert!(!reader.start(), "dang chay thi start tra false");
    assert!(reader.is_running());
    reader.stop();
    let mut tries = 0;
    while reader.is_running() && tries < 200 {
        thread::sleep(Duration::from_millis(5));
        tries += 1;
    }
    assert!(!reader.is_running(), "stop phai cho luong ket thuc");
    // stop khong xoa snapshot cuoi.
    assert_eq!(reader.snapshot()["connected"], json!(true));
    assert!(no_send_ops(&bus_ops));
}
