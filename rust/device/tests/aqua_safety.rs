//! An toan ghi Aqua Computer (Rust-only, Python khong co parity):
//! - lop chan cuoi LEAKSHIELD chi cho phep doi vung den/RGB + CRC;
//! - khong doc duoc cau hinh (CRC sai) thi khong gui feature report nao;
//! - thu muc sao luu khong ghi duoc thi dung, khong gui byte nao.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use astryx_core::aqua::ctl;
use astryx_device::aqua::{leak_writable_check, AquaManager};
use astryx_device::clock::FakeClock;
use astryx_device::fake::{FakeHidBus, FakeHidDevice, FakeOp, FakeReply, FakeScript};
use astryx_device::io::{HidInfo, WriteGate};
use serde_json::json;

const TS: f64 = 1_766_000_040.0;

fn valid_report(len: usize) -> Vec<u8> {
    let mut r = vec![0u8; len];
    r[0] = ctl::CFG_REPORT_ID;
    ctl::set_report_crc(&mut r);
    r
}

fn hid_info(path: &str, pid: u16) -> HidInfo {
    HidInfo {
        path: path.to_string(),
        vid: 0x0C70,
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
    let dir = root.join("rust").join("target").join("aqua-safety-tests").join(name);
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::create_dir_all(&dir);
    dir
}

fn sent_bytes(bus: &FakeHidBus) -> usize {
    bus.ops()
        .iter()
        .filter(|op| matches!(op, FakeOp::Write { .. } | FakeOp::SendFeature { .. }))
        .count()
}

#[test]
fn lop_chan_leak_chi_cho_dung_vung_den_rgb_va_crc() {
    let old = valid_report(ctl::LEAK_CFG_LEN);
    assert_eq!(leak_writable_check(&old, &old), Ok(()));

    // Sang: 571
    let mut n = old.clone();
    n[571] = 200;
    ctl::set_report_crc(&mut n);
    assert_eq!(leak_writable_check(&old, &n), Ok(()));

    // Bat/tat: chi bit 0x02 cua 573
    let mut n = old.clone();
    n[573] = 0x02;
    ctl::set_report_crc(&mut n);
    assert_eq!(leak_writable_check(&old, &n), Ok(()));
    let mut n = old.clone();
    n[573] = 0x01;
    ctl::set_report_crc(&mut n);
    assert!(leak_writable_check(&old, &n).is_err());

    // Khoi RGB ring: 577..=643
    let mut n = old.clone();
    n[577] = 0xAA;
    n[643] = 0x55;
    ctl::set_report_crc(&mut n);
    assert_eq!(leak_writable_check(&old, &n), Ok(()));
    for bad in [576usize, 644, 0, 570, 572, 574, 100, 700] {
        let mut n = old.clone();
        n[bad] ^= 0x01;
        ctl::set_report_crc(&mut n);
        assert!(
            leak_writable_check(&old, &n).is_err(),
            "byte {bad} phai bi chan"
        );
    }
    assert!(leak_writable_check(&old, &old[..749]).is_err());
}

#[test]
fn khong_gui_khi_chua_doc_duoc_cau_hinh() {
    let dir = test_dir("bad_read");
    let mut script = FakeScript::new();
    for _ in 0..5 {
        script.push_get_feature(FakeReply::ok(vec![0x03u8; 809]));
    }
    let dev = FakeHidDevice::new(hid_info("fake-d5", 0xF00E)).with_script(script);
    let bus = FakeHidBus::with_devices(WriteGate::closed(), vec![dev]);
    let bus_ops = bus.clone();
    let clock = Arc::new(FakeClock::at(TS));
    let mgr = AquaManager::new(Box::new(bus), clock, &dir);
    let res = mgr.set_light(&json!("d5"), &json!({"brightness": 50}));
    let err = match res {
        Ok(v) => {
            assert_eq!(v["ok"], json!(false), "{v}");
            v["error"].as_str().unwrap_or("").to_string()
        }
        Err(e) => format!("WriteLocked sai: {e}"),
    };
    assert!(err.contains("CRC sai") || err.contains("Không đọc được cấu hình"), "{err}");
    assert_eq!(sent_bytes(&bus_ops), 0, "khong duoc gui feature report nao");
    assert!(!dir.join("aqua_backup").join("d5next_original.bin").exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn thu_muc_sao_luu_khong_ghi_duoc_thi_dung() {
    let dir = test_dir("backup_fail");
    let blocker = dir.join("aqua_backup");
    let _ = fs::write(&blocker, b"\x00\xff");
    let valid = valid_report(ctl::D5_CFG_LEN);
    let mut script = FakeScript::new();
    script.push_get_feature(FakeReply::ok(valid));
    let dev = FakeHidDevice::new(hid_info("fake-d5", 0xF00E)).with_script(script);
    let bus = FakeHidBus::with_devices(WriteGate::closed(), vec![dev]);
    let bus_ops = bus.clone();
    let clock = Arc::new(FakeClock::at(TS));
    let mgr = AquaManager::new(Box::new(bus), clock, &dir);
    let res = mgr.set_light(&json!("d5"), &json!({"brightness": 50}));
    let msg = match res {
        Ok(v) => {
            assert_eq!(v["ok"], json!(false), "{v}");
            v["error"].as_str().unwrap_or("").to_string()
        }
        Err(e) => format!("WriteLocked sai: {e}"),
    };
    assert!(msg.contains("Không lưu được bản sao lưu cấu hình D5 NEXT"), "{msg}");
    assert_eq!(sent_bytes(&bus_ops), 0, "loi sao luu thi khong gui byte nao");
    assert_eq!(fs::read(&blocker).unwrap_or_default(), b"\x00\xff");
    let _ = fs::remove_dir_all(&dir);
}
