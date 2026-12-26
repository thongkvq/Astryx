//! Khoa ghi dong: `open` cua TURZX tra WriteLocked va khong co byte nao ra thiet bi gia.

use std::sync::Arc;

use astryx_device::clock::FakeClock;
use astryx_device::fake::{FakeBulkBus, FakeBulkDevice, FakeOp, FakeReply, FakeScript};
use astryx_device::io::{DeviceKind, IoError, WriteGate};
use astryx_device::turzx::{Screen, ScreenError};

fn sync_reply() -> Vec<u8> {
    let mut r = vec![0u8; 512];
    r[0] = 10;
    r[1] = 0xC8;
    r[8..8 + 15].copy_from_slice(b"turzx_0001_0015");
    r
}

fn script_open_ok() -> FakeScript {
    let mut s = FakeScript::new();
    // drain: lan doc dau timeout -> dung; sync: lan doc tra goi dong bo.
    s.push_read(FakeReply::timeout());
    s.push_read(FakeReply::ok(sync_reply()));
    s
}

fn bus_with(gate: WriteGate, script: FakeScript) -> FakeBulkBus {
    FakeBulkBus::with_devices(
        gate,
        vec![FakeBulkDevice::new(0x1CBE, 0x0050, 0)
            .with_endpoints(Some(1), Some(0x81))
            .with_script(script)],
    )
}

fn write_ops(bus: &FakeBulkBus) -> Vec<(Vec<u8>, Result<usize, IoError>)> {
    bus.ops()
        .into_iter()
        .filter_map(|op| match op {
            FakeOp::Write { data, result, .. } => Some((data, result)),
            _ => None,
        })
        .collect()
}

#[test]
fn khoa_dong_open_tra_write_locked_va_khong_gui_byte_nao() {
    let gate = WriteGate::closed();
    let bus = bus_with(gate.clone(), script_open_ok());
    let clock = Arc::new(FakeClock::at(1766000000.0));
    let mut screen = Screen::new(Box::new(bus.clone()), clock, 0);
    let err = screen.open().expect_err("phai bi khoa");
    assert_eq!(err, ScreenError::WriteLocked(DeviceKind::Turzx));
    assert_eq!(err.kind(), "WriteLocked");
    let writes = write_ops(&bus);
    assert!(!writes.is_empty(), "phai co lan thu ghi sync");
    for (_, result) in &writes {
        assert_eq!(*result, Err(IoError::WriteLocked(DeviceKind::Turzx)));
    }
    assert!(writes.iter().all(|(_, r)| r.is_err()));
}

#[test]
fn mo_khoa_roi_thi_open_thanh_cong() {
    let gate = WriteGate::closed();
    let bus = bus_with(gate.clone(), script_open_ok());
    let clock = Arc::new(FakeClock::at(1766000000.0));
    let mut screen = Screen::new(Box::new(bus.clone()), clock, 0);
    assert!(matches!(screen.open(), Err(ScreenError::WriteLocked(_))));
    gate.allow(DeviceKind::Turzx);
    assert_eq!(screen.open().expect("mo lai"), "turzx_0001_0015");
    assert_eq!(screen.firmware(), "turzx_0001_0015");
    assert!(screen.is_open());
    let writes = write_ops(&bus);
    assert!(writes.iter().any(|(_, r)| *r == Ok(512)));
}

#[test]
fn thu_hoi_khoa_giua_chung_tra_write_locked_khong_gui() {
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::Turzx);
    let mut script = script_open_ok();
    // _send cua sync co doc don 5 lan: ok roi timeout thi dung; sau do moi toi reply brightness.
    script.push_read(FakeReply::ok(sync_reply()));
    script.push_read(FakeReply::timeout());
    script.push_read(FakeReply::ok(sync_reply())); // brightness reply
    let bus = bus_with(gate.clone(), script);
    let clock = Arc::new(FakeClock::at(1766000000.0));
    let mut screen = Screen::new(Box::new(bus.clone()), clock, 0);
    assert_eq!(screen.open().expect("mo"), "turzx_0001_0015");
    gate.revoke(DeviceKind::Turzx);
    let before = write_ops(&bus).len();
    let err = screen.brightness(60).expect_err("khoa thu hoi");
    assert_eq!(err, ScreenError::WriteLocked(DeviceKind::Turzx));
    let after = write_ops(&bus);
    assert_eq!(after.len(), before + 1);
    let (data, result) = &after[before];
    assert!(!data.is_empty());
    assert_eq!(*result, Err(IoError::WriteLocked(DeviceKind::Turzx)));
    // Khoa lai thi lenh brightness chay tiep voi reply da dat.
    gate.allow(DeviceKind::Turzx);
    let reply = screen.brightness(60).expect("brightness");
    assert_eq!(reply.len(), 512);
}
