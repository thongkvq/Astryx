//! Test thiet bi gia, dong ho gia va khoa ghi.

use astryx_device::clock::FakeClock;
use astryx_device::fake::{
    FakeBulkBus, FakeBulkDevice, FakeCall, FakeErr, FakeHidBus, FakeHidDevice, FakeOp, FakeReply,
    FakeScript, FakeTarget,
};
use astryx_device::io::{
    BulkBus, Clock, DeviceKind, HidBus, IoError, WriteGate,
};

fn hid_info(path: &str, vid: u16, pid: u16, iface: i32) -> astryx_device::io::HidInfo {
    astryx_device::io::HidInfo {
        path: path.to_string(),
        vid,
        pid,
        interface_number: iface,
        usage_page: 0xFF00,
        usage: 1,
        product: "giả".to_string(),
        serial: "SN".to_string(),
    }
}

#[test]
fn fake_clock_tu_tang_khi_ngu_va_ghi_lai() {
    let clk = FakeClock::new(1000.0, 50.0);
    assert_eq!(clk.wall(), 1000.0);
    assert_eq!(clk.monotonic(), 50.0);
    clk.sleep(0.25);
    clk.sleep(1.5);
    assert_eq!(clk.wall(), 1001.75);
    assert_eq!(clk.monotonic(), 51.75);
    assert_eq!(clk.sleeps(), vec![0.25, 1.5]);
    assert_eq!(clk.slept_total(), 1.75);
    clk.advance(2.0);
    assert_eq!(clk.wall(), 1003.75);
    assert_eq!(clk.monotonic(), 53.75);
    assert_eq!(clk.sleeps(), vec![0.25, 1.5]);
    clk.set_wall(7.0);
    assert_eq!(clk.wall(), 7.0);
    assert_eq!(clk.monotonic(), 53.75);
}

#[test]
fn fake_hid_liet_ke_loc_theo_vid_pid() {
    let gate = WriteGate::closed();
    let bus = FakeHidBus::with_devices(
        gate,
        vec![
            FakeHidDevice::new(hid_info(r"\\?\hid#vid_0b05&pid_1a22&mi_00#a", 0x0B05, 0x1A22, 0)),
            FakeHidDevice::new(hid_info(r"\\?\hid#vid_0b05&pid_1a23&mi_01#b", 0x0B05, 0x1A23, 1)),
        ],
    );
    assert_eq!(bus.enumerate(0x0B05, 0).expect("keo").len(), 2);
    assert_eq!(bus.enumerate(0, 0x1A22).expect("keo").len(), 1);
    assert_eq!(bus.enumerate(0, 0).expect("keo").len(), 2);
    assert_eq!(bus.enumerate(0x1234, 0).expect("keo").len(), 0);
    assert_eq!(
        bus.enumerate(0x0B05, 0x1A23).expect("keo")[0].interface_number,
        1
    );
    assert!(bus.ops().is_empty(), "liet ke khong ghi op");
}

#[test]
fn fake_hid_ghi_doc_feature_va_nhat_ky() {
    let mut script = FakeScript::new();
    script
        .push_write(FakeReply::full())
        .on_write(&[0xEC, 0x01], FakeReply::ok(vec![0x00, 0xAA, 0xBB]))
        .push_get_feature(FakeReply::ok(vec![0xEC, 7, 8]))
        .push_send_feature(FakeReply::full());

    let gate = WriteGate::closed();
    gate.allow(DeviceKind::MbLed);
    let bus = FakeHidBus::with_devices(
        gate,
        vec![FakeHidDevice::new(hid_info(r"\\?\hid#vid_0b05&pid_1a22&mi_02#x", 0x0B05, 0x1A22, 2))
            .with_report_lens(Some(8), Some(5))
            .with_script(script)],
    );
    {
        let mut dev = bus.open(r"\\?\hid#vid_0b05&pid_1a22&mi_02#x", DeviceKind::MbLed).expect("mo");
        // write dem 0 cho du 8 byte
        assert_eq!(dev.write(&[0xEC, 0x01, 0x02]).expect("ghi"), 8);
        // read bo report ID 0 o dau
        assert_eq!(dev.read(8, 100).expect("doc"), vec![0xAA, 0xBB]);
        // het kich ban: doc tra rong
        assert_eq!(dev.read(8, 100).expect("doc"), Vec::<u8>::new());
        assert_eq!(dev.get_feature(0xEC, 5).expect("feature"), vec![0xEC, 7, 8]);
        // send_feature dem 0 cho du 5 byte
        assert_eq!(dev.send_feature(&[0xEC, 0x09]).expect("gui"), 5);
    }
    let ops = bus.ops();
    assert_eq!(ops.len(), 7, "open + 5 thao tac + close: {ops:?}");
    assert!(matches!(&ops[0], FakeOp::Open { kind: DeviceKind::MbLed, result: Ok(()), .. }));
    assert_eq!(
        ops[1],
        FakeOp::Write {
            target: FakeTarget::Hid(r"\\?\hid#vid_0b05&pid_1a22&mi_02#x".to_string()),
            ep: None,
            data: vec![0xEC, 0x01, 0x02, 0, 0, 0, 0, 0],
            timeout_ms: 0,
            result: Ok(8),
        }
    );
    assert_eq!(
        ops[2],
        FakeOp::Read {
            target: FakeTarget::Hid(r"\\?\hid#vid_0b05&pid_1a22&mi_02#x".to_string()),
            ep: None,
            max_len: 8,
            timeout_ms: 100,
            result: Ok(vec![0xAA, 0xBB]),
        }
    );
    assert_eq!(
        ops[3],
        FakeOp::Read {
            target: FakeTarget::Hid(r"\\?\hid#vid_0b05&pid_1a22&mi_02#x".to_string()),
            ep: None,
            max_len: 8,
            timeout_ms: 100,
            result: Ok(Vec::new()),
        }
    );
    assert!(matches!(&ops[4], FakeOp::GetFeature { report_id: 0xEC, len: 5, result: Ok(v), .. } if v == &vec![0xEC, 7, 8]));
    assert!(matches!(&ops[5], FakeOp::SendFeature { data, result: Ok(5), .. } if data == &vec![0xEC, 0x09, 0, 0, 0]));
    assert_eq!(
        ops[6],
        FakeOp::Close {
            target: FakeTarget::Hid(r"\\?\hid#vid_0b05&pid_1a22&mi_02#x".to_string()),
        }
    );
}

#[test]
fn fake_hid_khong_mo_duoc_va_khoa_ghi() {
    let bus = FakeHidBus::with_devices(
        WriteGate::closed(),
        vec![
            FakeHidDevice::new(hid_info("p1", 1, 2, -1))
                .with_open_error(FakeErr::busy("đang bị giữ")),
            FakeHidDevice::new(hid_info("p2", 1, 2, -1)),
        ],
    );
    assert_eq!(
        bus.open("p1", DeviceKind::MbLed).err(),
        Some(IoError::Busy("đang bị giữ".to_string()))
    );
    assert!(matches!(
        bus.open("khong-co", DeviceKind::MbLed).err(),
        Some(IoError::NotFound(_))
    ));

    let mut script = FakeScript::new();
    script.push_write(FakeReply::full()).push_send_feature(FakeReply::full());
    let bus2 = FakeHidBus::with_devices(
        WriteGate::closed(),
        vec![FakeHidDevice::new(hid_info("p2", 1, 2, -1)).with_script(script)],
    );
    let gate = WriteGate::closed();
    let _ = gate;
    let mut dev = bus2.open("p2", DeviceKind::MbLed).expect("mo");
    assert_eq!(
        dev.write(&[0, 1]).err(),
        Some(IoError::WriteLocked(DeviceKind::MbLed))
    );
    assert_eq!(
        dev.send_feature(&[0, 1]).err(),
        Some(IoError::WriteLocked(DeviceKind::MbLed))
    );
    // Kich ban khong bi tieu thu khi khoa dong: mo lai voi cung script?
    let ops = bus2.ops();
    assert!(matches!(&ops[1], FakeOp::Write { result: Err(IoError::WriteLocked(DeviceKind::MbLed)), .. }));
    assert!(matches!(&ops[2], FakeOp::SendFeature { result: Err(IoError::WriteLocked(DeviceKind::MbLed)), .. }));
}

#[test]
fn fake_bulk_kich_ban_va_nhat_ky_theo_thu_tu() {
    let mut script = FakeScript::new();
    script
        .push(FakeCall::Write, FakeReply::full())
        .push_write(FakeReply::partial(2))
        .push_write(FakeErr::gone("Thiết bị bị rút"))
        .push_read(FakeReply::ok(vec![9u8, 8]))
        .push_read(FakeReply::timeout());
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::Turzx);
    let bus = FakeBulkBus::with_devices(
        gate.clone(),
        vec![FakeBulkDevice::new(0x1CBE, 0x0050, 0)
            .with_endpoints(Some(1), Some(0x81))
            .with_script(script)],
    );
    {
        let mut dev = bus.open(0x1CBE, 0x0050, 0, DeviceKind::Turzx).expect("mo");
        assert_eq!(dev.endpoints(), (Some(1), Some(0x81)));
        assert_eq!(dev.write(1, &[1, 2, 3], 2000).expect("ghi"), 3);
        assert_eq!(dev.write(1, &[4, 5, 6], 15000).expect("ghi thieu"), 2);
        assert_eq!(
            dev.write(1, &[7], 2000).err(),
            Some(IoError::Gone("Thiết bị bị rút".to_string()))
        );
        assert_eq!(dev.read(0x81, 512, 2000).expect("doc"), vec![9, 8]);
        assert_eq!(dev.read(0x81, 512, 2000).err(), Some(IoError::Timeout));
        // het kich ban: read mac dinh timeout, write mac dinh ghi du
        assert_eq!(dev.read(0x81, 512, 2000).err(), Some(IoError::Timeout));
        assert_eq!(dev.write(1, &[1, 1, 1, 1], 2000).expect("ghi"), 4);
    }
    let ops = bus.ops();
    assert_eq!(ops.len(), 9, "{ops:?}");
    assert!(matches!(&ops[0], FakeOp::Open { target: FakeTarget::Bulk { vid: 0x1CBE, pid: 0x0050, interface: 0 }, result: Ok(()), .. }));
    assert!(matches!(&ops[1], FakeOp::Write { ep: Some(1), data, timeout_ms: 2000, result: Ok(3), .. } if data == &vec![1, 2, 3]));
    assert!(matches!(&ops[2], FakeOp::Write { timeout_ms: 15000, result: Ok(2), .. }));
    assert!(matches!(&ops[3], FakeOp::Write { result: Err(IoError::Gone(_)), .. }));
    assert!(matches!(&ops[4], FakeOp::Read { ep: Some(0x81), max_len: 512, timeout_ms: 2000, result: Ok(v), .. } if v == &vec![9, 8]));
    assert!(matches!(&ops[5], FakeOp::Read { result: Err(IoError::Timeout), .. }));
    assert!(matches!(&ops[6], FakeOp::Read { result: Err(IoError::Timeout), .. }));
    assert!(matches!(&ops[7], FakeOp::Write { result: Ok(4), .. }));
    assert!(matches!(&ops[8], FakeOp::Close { target: FakeTarget::Bulk { .. } }));
}

#[test]
fn fake_bulk_khoa_ghi_va_loi_mo() {
    let mut script = FakeScript::new();
    script.push_write(FakeReply::full()).push_read(FakeReply::ok(vec![1]));
    let gate = WriteGate::closed();
    let bus = FakeBulkBus::with_devices(
        gate.clone(),
        vec![
            FakeBulkDevice::new(0x1CBE, 0x0050, 0)
                .with_endpoints(Some(1), Some(0x81))
                .with_script(script),
            FakeBulkDevice::new(0x1CBE, 0x0051, 0).with_open_error(FakeErr::timeout()),
        ],
    );
    let mut dev = bus.open(0x1CBE, 0x0050, 0, DeviceKind::Turzx).expect("mo");
    assert_eq!(
        dev.write(1, &[0xAA], 2000).err(),
        Some(IoError::WriteLocked(DeviceKind::Turzx))
    );
    // Khoa mo thi kich ban van con nguyen.
    gate.allow(DeviceKind::Turzx);
    assert_eq!(dev.write(1, &[0xAA], 2000).expect("ghi"), 1);
    assert_eq!(dev.read(0x81, 512, 2000).expect("doc"), vec![1]);
    assert_eq!(
        bus.open(0x1CBE, 0x0051, 0, DeviceKind::Turzx).err(),
        Some(IoError::Timeout)
    );
    assert!(matches!(
        bus.open(0x1CBE, 0x9999, 0, DeviceKind::Turzx).err(),
        Some(IoError::NotFound(_))
    ));
    let ops = bus.ops();
    assert!(matches!(&ops[1], FakeOp::Write { result: Err(IoError::WriteLocked(DeviceKind::Turzx)), .. }));
    assert!(matches!(&ops[2], FakeOp::Write { result: Ok(1), .. }));
    assert!(matches!(&ops[3], FakeOp::Read { result: Ok(v), .. } if v == &vec![1]));
}

#[test]
fn fake_bulk_tra_loi_theo_lenh_da_nhan() {
    let mut script = FakeScript::new();
    script
        .on_write(&[0xAA, 0x01], FakeReply::ok(vec![0x55, 0x66]))
        .on_write(&[0xBB], FakeReply::err(FakeErr::gone("rút")));
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::Turzx);
    let bus = FakeBulkBus::with_devices(
        gate,
        vec![FakeBulkDevice::new(1, 2, 0)
            .with_endpoints(Some(1), Some(0x81))
            .with_script(script)],
    );
    let mut dev = bus.open(1, 2, 0, DeviceKind::Turzx).expect("mo");
    assert_eq!(dev.write(1, &[0xAA, 0x01, 0x02], 2000).expect("ghi"), 3);
    assert_eq!(dev.read(0x81, 512, 2000).expect("doc"), vec![0x55, 0x66]);
    // Het pending: doc tiep mac dinh timeout.
    assert_eq!(dev.read(0x81, 512, 2000).err(), Some(IoError::Timeout));
    // Luat theo lenh ghi cung ap cho ca loi doc ke tiep.
    assert_eq!(dev.write(1, &[0xBB, 0x01], 2000).expect("ghi"), 2);
    assert_eq!(
        dev.read(0x81, 512, 2000).err(),
        Some(IoError::Gone("rút".to_string()))
    );
}

#[test]
fn fake_bulk_mo_lai_chay_lai_kich_ban() {
    let mut script = FakeScript::new();
    script.push_read(FakeReply::ok(vec![5]));
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::Turzx);
    let bus = FakeBulkBus::with_devices(
        gate,
        vec![FakeBulkDevice::new(1, 2, 0)
            .with_endpoints(Some(1), Some(2))
            .with_script(script)],
    );
    {
        let mut d = bus.open(1, 2, 0, DeviceKind::Turzx).expect("mo 1");
        assert_eq!(d.read(2, 10, 5).expect("doc 1"), vec![5]);
    }
    {
        let mut d = bus.open(1, 2, 0, DeviceKind::Turzx).expect("mo 2");
        assert_eq!(d.read(2, 10, 5).expect("doc 2"), vec![5]);
    }
    assert_eq!(bus.ops().iter().filter(|o| matches!(o, FakeOp::Close { .. })).count(), 2);
}
