//! Khoa ghi dong cho D5 NEXT / LEAKSHIELD:
//! - `info` (chi doc) van chay khi khoa dong;
//! - moi lenh ghi tra `IoError::WriteLocked(DeviceKind::D5Next/Leakshield)`,
//!   khong co byte nao duoc gui thanh cong ra thiet bi gia;
//! - mo khoa tung thiet bi thi lenh cua thiet bi do chay, thiet bi kia van khoa.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use astryx_core::aqua::ctl;
use astryx_device::aqua::AquaManager;
use astryx_device::clock::FakeClock;
use astryx_device::fake::{FakeHidBus, FakeHidDevice, FakeOp, FakeReply, FakeScript};
use astryx_device::io::{DeviceKind, HidInfo, IoError, WriteGate};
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

fn d5_report(brightness: u8) -> Vec<u8> {
    let mut r = vec![0u8; 809];
    r[0] = 3;
    r[0x96] = 0; // bom manual
    put(&mut r, 0x97, 7000);
    put(&mut r, 0x39, 2000); // min 20
    put(&mut r, 0x3B, 8500); // max 85
    put(&mut r, 0x3D, 10000);
    r[0x41] = 0; // quat manual
    put(&mut r, 0x42, 6000);
    put(&mut r, 0x30, 0);
    put(&mut r, 0x32, 10000);
    put(&mut r, 0x34, 10000);
    r[237] = brightness;
    r[239] = 0;
    ctl::set_report_crc(&mut r);
    r
}

fn leak_report(brightness: u8) -> Vec<u8> {
    let mut r = vec![0u8; 750];
    r[0] = 3;
    r[571] = brightness;
    r[573] = 0x01;
    ctl::set_report_crc(&mut r);
    r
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

fn test_dir(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let dir = root.join("rust").join("target").join("aqua-lock-tests").join(name);
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::create_dir_all(&dir);
    dir
}

fn snapshot_light(v: &Value) -> Option<i64> {
    v.get("brightness").and_then(Value::as_i64)
}

#[test]
fn khoa_ghi_dong_doc_duoc_ghi_tra_write_locked() {
    let dir = test_dir("lock");
    let old_d5 = d5_report(191);
    let new_d5 = match ctl::set_light(&json!("d5"), &json!({"brightness": 50}), &old_d5).report {
        Some(r) => r,
        None => old_d5.clone(),
    };
    let old_leak = leak_report(128);
    let new_leak = match ctl::set_light(&json!("leak"), &json!({"brightness": 25}), &old_leak).report
    {
        Some(r) => r,
        None => old_leak.clone(),
    };

    // Ban sao luu khac hien trang de `restore` co thay doi can ghi.
    let bdir = dir.join("aqua_backup");
    let _ = fs::create_dir_all(&bdir);
    let _ = fs::write(bdir.join("d5next_original.bin"), d5_report(10));
    let _ = fs::write(bdir.join("leakshield_original.bin"), leak_report(20));

    let mut sd5 = FakeScript::new();
    sd5.push_get_feature(FakeReply::ok(old_d5.clone()));
    sd5.push_send_feature(FakeReply::full());
    sd5.push_send_feature(FakeReply::full());
    sd5.push_get_feature(FakeReply::ok(new_d5.clone()));
    let mut sleak = FakeScript::new();
    sleak.push_get_feature(FakeReply::ok(old_leak.clone()));
    sleak.push_send_feature(FakeReply::full());
    sleak.push_write(FakeReply::full());
    sleak.push_get_feature(FakeReply::ok(new_leak.clone()));

    let gate = WriteGate::closed();
    let d5_dev = FakeHidDevice::new(hid_info("fake-d5", D5_PID)).with_script(sd5);
    let leak_dev = FakeHidDevice::new(hid_info("fake-leak", LEAK_PID)).with_script(sleak);
    let bus = FakeHidBus::with_devices(gate.clone(), vec![d5_dev, leak_dev]);
    let bus_ops = bus.clone();
    let clock = Arc::new(FakeClock::at(TS));
    let mgr = AquaManager::new(Box::new(bus), clock, &dir);

    // Doc info van duoc khi khoa dong.
    let info = mgr.info(true, Some(json!({"d5": {}, "leak": {}, "aquasuite": false})));
    assert_eq!(info["ok"], json!(true));
    assert_eq!(info["d5"]["ok"], json!(true), "info d5 phai doc duoc: {info}");
    assert_eq!(info["leak"]["ok"], json!(true), "info leak phai doc duoc: {info}");

    // Moi lenh ghi tra WriteLocked dung thiet bi.
    assert_eq!(
        mgr.set_light(&json!("d5"), &json!({"brightness": 50})),
        Err(IoError::WriteLocked(DeviceKind::D5Next))
    );
    assert_eq!(
        mgr.set_light(&json!("leak"), &json!({"brightness": 25})),
        Err(IoError::WriteLocked(DeviceKind::Leakshield))
    );
    assert_eq!(
        mgr.set_rgb(&json!("d5"), &json!("ring"), &json!({"effect": "single", "colors": ["#0000ff"]})),
        Err(IoError::WriteLocked(DeviceKind::D5Next))
    );
    assert_eq!(
        mgr.set_channel(&json!("pump"), &json!({"mode": "manual", "pct": 50})),
        Err(IoError::WriteLocked(DeviceKind::D5Next))
    );
    assert_eq!(
        mgr.restore(&json!("d5")),
        Err(IoError::WriteLocked(DeviceKind::D5Next))
    );
    assert_eq!(
        mgr.restore(&json!("leak")),
        Err(IoError::WriteLocked(DeviceKind::Leakshield))
    );

    // Khong byte nao ra: moi thu da gui deu bi tu choi boi khoa.
    let ops = bus_ops.ops();
    let mut send_count = 0usize;
    for op in &ops {
        match op {
            FakeOp::SendFeature { result, .. } => {
                send_count += 1;
                assert!(
                    matches!(result, Err(IoError::WriteLocked(_))),
                    "feature report van ra ngoai: {result:?}"
                );
            }
            FakeOp::Write { result, .. } => {
                assert!(
                    matches!(result, Err(IoError::WriteLocked(_))),
                    "byte van ra ngoai: {result:?}"
                );
            }
            _ => {}
        }
    }
    assert!(send_count >= 5, "phai co cac lan thu gui bi chan: {send_count}");

    // Mo khoa rieng D5 NEXT: lenh d5 chay, LEAKSHIELD van khoa.
    gate.allow(DeviceKind::D5Next);
    let res = mgr.set_light(&json!("d5"), &json!({"brightness": 50}));
    let ok = match &res {
        Ok(v) => v["ok"] == json!(true) && v["saved"] == json!(true),
        Err(_) => false,
    };
    assert!(ok, "mo khoa D5 NEXT phai ghi duoc: {res:?}");
    if let Ok(v) = &res {
        assert_eq!(snapshot_light(&v["d5"]["light"]), Some(50));
    }
    assert_eq!(
        mgr.set_light(&json!("leak"), &json!({"brightness": 25})),
        Err(IoError::WriteLocked(DeviceKind::Leakshield))
    );

    // Co it nhat mot lan gui thanh cong sau khi mo khoa.
    let ok_sends = bus_ops
        .ops()
        .iter()
        .filter(|op| matches!(op, FakeOp::SendFeature { result: Ok(_), .. }))
        .count();
    assert!(ok_sends >= 2, "phai gui config + save thanh cong: {ok_sends}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mo_khoa_leakshield_rieng() {
    let dir = test_dir("lock_leak");
    let old_leak = leak_report(128);
    let new_leak = match ctl::set_light(&json!("leak"), &json!({"brightness": 25}), &old_leak).report
    {
        Some(r) => r,
        None => old_leak.clone(),
    };
    let mut sleak = FakeScript::new();
    sleak.push_get_feature(FakeReply::ok(old_leak));
    sleak.push_send_feature(FakeReply::full());
    sleak.push_write(FakeReply::full());
    sleak.push_get_feature(FakeReply::ok(new_leak));
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::Leakshield);
    let leak_dev = FakeHidDevice::new(hid_info("fake-leak", LEAK_PID)).with_script(sleak);
    let bus = FakeHidBus::with_devices(gate, vec![leak_dev]);
    let clock = Arc::new(FakeClock::at(TS));
    let mgr = AquaManager::new(Box::new(bus), clock, &dir);
    let res = mgr.set_light(&json!("leak"), &json!({"brightness": 25}));
    let ok = match &res {
        Ok(v) => v["ok"] == json!(true) && v["saved"] == json!(true),
        Err(_) => false,
    };
    assert!(ok, "mo khoa LEAKSHIELD phai ghi duoc: {res:?}");
    if let Ok(v) = &res {
        assert_eq!(snapshot_light(&v["leak"]["light"]), Some(25));
    }
    let _ = fs::remove_dir_all(&dir);
}
