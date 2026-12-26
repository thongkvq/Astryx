//! Khoa ghi dong cho man LCD 5" main (`DeviceKind::MbLcd`): tra `WriteLocked`
//! va khong byte nao duoc nhan vao thiet bi gia.

use std::sync::{Arc, Mutex};

use astryx_device::clock::FakeClock;
use astryx_device::fake::{
    FakeBulkBus, FakeBulkDevice, FakeHidBus, FakeHidDevice, FakeOp, FakeReply, FakeScript,
};
use astryx_device::io::{DeviceKind, HidInfo, IoError, WriteGate};
use astryx_device::mb_lcd::{pkt, LcdDevice, LcdError, ASUS_VID, MODE_SLOT};

fn gcd_hid_info(path: &str) -> HidInfo {
    HidInfo {
        path: path.to_string(),
        vid: ASUS_VID,
        pid: 0x1D93,
        interface_number: 1,
        usage_page: 0,
        usage: 0,
        product: "ASUS LCD".to_string(),
        serial: "S".to_string(),
    }
}

fn script_writes(n: usize) -> FakeScript {
    let mut s = FakeScript::new();
    for _ in 0..n {
        s.push_write(FakeReply::full());
    }
    s
}

fn fixture(
    hid_gate: WriteGate,
    bulk_gate: WriteGate,
    hid_script: FakeScript,
) -> (LcdDevice, FakeHidBus, FakeBulkBus, Arc<FakeClock>, Arc<Mutex<Vec<String>>>) {
    let clock = Arc::new(FakeClock::at(1_766_000_000.0));
    let hid = FakeHidBus::with_devices(
        hid_gate,
        vec![FakeHidDevice::new(gcd_hid_info("h-g")).with_script(hid_script)],
    )
    .with_clock((*clock).clone());
    let bulk = FakeBulkBus::with_devices(
        bulk_gate,
        vec![FakeBulkDevice::new(ASUS_VID, 0x1D93, 0)],
    );
    let hv = hid.clone();
    let bv = bulk.clone();
    let logs = Arc::new(Mutex::new(Vec::new()));
    let l2 = Arc::clone(&logs);
    let log = Box::new(move |s: &str| {
        if let Ok(mut g) = l2.lock() {
            g.push(s.to_string());
        }
    });
    let dev = LcdDevice::new(
        Arc::new(hid),
        Arc::new(bulk),
        clock.clone(),
        Some(log),
    );
    (dev, hv, bv, clock, logs)
}

fn all_writes(bus: &FakeHidBus) -> Vec<(Vec<u8>, Result<usize, IoError>)> {
    bus.ops()
        .into_iter()
        .filter_map(|o| match o {
            FakeOp::Write { data, result, .. } => Some((data, result)),
            _ => None,
        })
        .collect()
}

fn bulk_writes(bus: &FakeBulkBus) -> Vec<(Vec<u8>, Result<usize, IoError>)> {
    bus.ops()
        .into_iter()
        .filter_map(|o| match o {
            FakeOp::Write { data, result, .. } => Some((data, result)),
            _ => None,
        })
        .collect()
}

#[test]
fn khoa_dong_moi_lenh_gui_tra_write_locked_va_khong_byte_nao_ra() {
    let gate = WriteGate::closed();
    let (mut dev, hid, bulk, _clock, _logs) = fixture(
        gate.clone(),
        gate.clone(),
        script_writes(10),
    );
    // Mo thiet bi khong gui byte nen van mo duoc.
    assert_eq!(dev.open(None, true).expect("open"), 0x1D93);
    assert_eq!(
        dev.set_mode(MODE_SLOT, 1).unwrap_err(),
        LcdError::WriteLocked(DeviceKind::MbLcd)
    );
    assert_eq!(
        dev.update_telemetry(0, "CPU", "50°C").unwrap_err(),
        LcdError::WriteLocked(DeviceKind::MbLcd)
    );
    assert_eq!(
        dev.init_hw_monitor(0, 0).unwrap_err(),
        LcdError::WriteLocked(DeviceKind::MbLcd)
    );
    assert_eq!(
        dev.upload_jpeg(&[1, 2, 3], 1, false, None).unwrap_err(),
        LcdError::WriteLocked(DeviceKind::MbLcd)
    );

    // Moi lan thu ghi deu bi khoa: khong lan nao Ok.
    let ws = all_writes(&hid);
    assert!(!ws.is_empty(), "phai co lan thu ghi de bi chan");
    for (data, result) in &ws {
        assert_eq!(result, &Err(IoError::WriteLocked(DeviceKind::MbLcd)));
        assert!(!data.is_empty());
    }
    assert!(bulk_writes(&bulk).is_empty(), "khong co byte nao ra bulk");
}

#[test]
fn mo_khoa_roi_thi_gui_duoc_va_thu_hoi_lai_tra_write_locked() {
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::MbLcd);
    let (mut dev, hid, bulk, clock, _logs) = fixture(
        gate.clone(),
        gate.clone(),
        script_writes(4),
    );
    assert_eq!(dev.open(None, true).expect("open"), 0x1D93);
    dev.set_mode(MODE_SLOT, 2).expect("set_mode khi mo khoa");
    let ok_writes = all_writes(&hid);
    assert_eq!(ok_writes.len(), 2);
    assert!(ok_writes.iter().all(|(_, r)| *r == Ok(65)));

    // Thu hoi khoa giua chung: update_telemetry tra WriteLocked, khong gui byte.
    gate.revoke(DeviceKind::MbLcd);
    let before = all_writes(&hid).len();
    let err = dev.update_telemetry(0, "CPU", "50°C").unwrap_err();
    assert_eq!(err, LcdError::WriteLocked(DeviceKind::MbLcd));
    let after = all_writes(&hid);
    assert_eq!(after.len(), before + 1);
    let (data, result) = &after[before];
    assert_eq!(*result, Err(IoError::WriteLocked(DeviceKind::MbLcd)));
    assert_eq!(data[0], 0xEC);
    assert!(bulk_writes(&bulk).is_empty());

    // Mo lai: lenh truoc do chay tiep (script chua bi tieu thu khi bi khoa).
    gate.allow(DeviceKind::MbLcd);
    dev.update_telemetry(0, "CPU", "50°C").expect("sau mo lai");
    let done = all_writes(&hid);
    assert_eq!(done.last().map(|x| x.1.clone()), Some(Ok(65)));
    assert!(clock.sleeps().len() >= 3);
}

#[test]
fn khoa_bulk_chan_ghi_chunk_va_tra_write_locked() {
    // HID mo khoa, bulk khoa: upload ghi duoc lenh HID nhung khong byte nao ra bulk.
    let hid_gate = WriteGate::closed();
    hid_gate.allow(DeviceKind::MbLcd);
    let bulk_gate = WriteGate::closed();
    let mut s = FakeScript::new();
    s.push_read(FakeReply::timeout()); // drain
    s.push_write(FakeReply::full()); // 71
    s.push_read(FakeReply::timeout()); // wait EE12 (het gio)
    s.push_write(FakeReply::full()); // F1
    s.push_read(FakeReply::timeout()); // drain
    s.push_write(FakeReply::full()); // 72 01 01 slot
    s.push_read(FakeReply::timeout()); // drain
    s.push_write(FakeReply::full()); // 73 01
    s.push_read(FakeReply::Ok({
        let mut b = vec![0u8; 65];
        b[0] = 0xEE;
        b[1] = 0x13;
        b[3] = 0x01;
        b
    }));
    s.push_write(FakeReply::full()); // 7F
    s.push_read(FakeReply::timeout()); // drain
    s.push_write(FakeReply::full()); // exit_flash 72 01 00 (bi bo qua loi)
    let (mut dev, hid, bulk, _clock, _logs) = fixture(hid_gate, bulk_gate, s);
    assert_eq!(dev.open(None, true).expect("open"), 0x1D93);
    let err = dev.upload_jpeg(&[9u8; 10], 1, true, None).unwrap_err();
    assert_eq!(err, LcdError::WriteLocked(DeviceKind::MbLcd));
    let bw = bulk_writes(&bulk);
    assert_eq!(bw.len(), 1);
    assert_eq!(bw[0].1, Err(IoError::WriteLocked(DeviceKind::MbLcd)));
    assert_eq!(bw[0].0.len(), 4096);
    // exit_flash ghi HID (khong phai bulk) van duoc gui sau loi.
    let hw: Vec<Vec<u8>> = all_writes(&hid).into_iter().map(|x| x.0).collect();
    assert_eq!(
        hw.last().expect("exit_flash"),
        &pkt(&[0x72, 0x01, 0x00]).to_vec()
    );
}
