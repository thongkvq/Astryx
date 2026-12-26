//! API chung (shared + cac ham module) va `info` voi live mac dinh.
//! Chi mot test trong file nay dung `shared` (OnceLock toan tien trinh).

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use astryx_core::aqua::ctl;
use astryx_device::aqua::{
    aqua_info, aqua_restore, aqua_set_channel, aqua_set_light, aqua_set_rgb, shared,
    shared_manager, AquaManager,
};
use astryx_device::clock::FakeClock;
use astryx_device::fake::{FakeHidBus, FakeHidDevice, FakeReply, FakeScript};
use astryx_device::io::{DeviceKind, HidInfo, IoError, WriteGate};
use serde_json::json;

const TS: f64 = 1_766_000_040.0;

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

fn d5_report() -> Vec<u8> {
    let mut r = vec![0u8; 809];
    r[0] = 3;
    r[237] = 191;
    r[239] = 0;
    ctl::set_report_crc(&mut r);
    r
}

fn leak_report() -> Vec<u8> {
    let mut r = vec![0u8; 750];
    r[0] = 3;
    r[571] = 128;
    r[573] = 1;
    ctl::set_report_crc(&mut r);
    r
}

fn test_dir() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let dir = root.join("rust").join("target").join("aqua-api-test");
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::create_dir_all(&dir);
    dir
}

#[test]
fn shared_va_ham_module() {
    let dir = test_dir();
    let mut sd5 = FakeScript::new();
    sd5.push_get_feature(FakeReply::ok(d5_report()));
    let mut sleak = FakeScript::new();
    sleak.push_get_feature(FakeReply::ok(leak_report()));
    let gate = WriteGate::closed();
    let bus = FakeHidBus::with_devices(
        gate,
        vec![
            FakeHidDevice::new(hid_info("fake-d5", 0xF00E)).with_script(sd5),
            FakeHidDevice::new(hid_info("fake-leak", 0xF014)).with_script(sleak),
        ],
    );
    let clock = Arc::new(FakeClock::at(TS));
    let init_count = Arc::new(AtomicUsize::new(0));
    let c1 = Arc::clone(&init_count);
    let dir1 = dir.clone();
    let m1 = shared(move || {
        c1.fetch_add(1, Ordering::SeqCst);
        AquaManager::new(Box::new(bus), clock, &dir1)
    });
    let c2 = Arc::clone(&init_count);
    let dir2 = dir.clone();
    let m2 = shared(move || {
        c2.fetch_add(1, Ordering::SeqCst);
        AquaManager::new(
            Box::new(FakeHidBus::new(WriteGate::closed())),
            Arc::new(FakeClock::at(TS)),
            dir2,
        )
    });
    assert!(Arc::ptr_eq(&m1, &m2));
    assert_eq!(init_count.load(Ordering::SeqCst), 1);
    assert!(shared_manager().is_some());

    let info = aqua_info(true);
    assert_eq!(info["ok"], json!(true));
    assert_eq!(info["d5"]["ok"], json!(true), "{info}");
    assert_eq!(info["leak"]["ok"], json!(true), "{info}");
    assert_eq!(info["live"]["aquasuite"], json!(false));
    assert_eq!(info["live"]["d5"]["connected"], json!(false));
    assert_eq!(info["live"]["d5"]["coolant"], serde_json::Value::Null);
    assert_eq!(info["live"]["d5"]["ts"], json!(TS));
    assert_eq!(info["live"]["leak"]["pressure_mbar"], serde_json::Value::Null);
    assert_eq!(info["limits"]["pump_min"], json!(20.0));
    assert_eq!(info["effects"].as_array().map(|a| a.len()), Some(14));

    // Lenh sai tham so: tra dict loi, khong phai WriteLocked.
    let res = aqua_set_light(&json!("bogus"), &json!({"on": true}));
    assert!(matches!(res, Ok(ref v) if v["ok"] == json!(false)));
    let res = aqua_set_channel(&json!("bogus"), &json!({"mode": "manual", "pct": 50}));
    assert!(matches!(res, Ok(ref v) if v["ok"] == json!(false)));
    let res = aqua_set_rgb(&json!("leak"), &json!("header"), &json!({"effect": "rainbow"}));
    assert!(matches!(res, Ok(ref v) if v["ok"] == json!(false)));
    let res = aqua_restore(&json!("d5"));
    assert!(matches!(res, Ok(ref v) if v["ok"] == json!(false)));

    // Ghi that khi khoa dong: WriteLocked.
    let res = aqua_set_light(&json!("d5"), &json!({"brightness": 50}));
    assert_eq!(res, Err(IoError::WriteLocked(DeviceKind::D5Next)));

    // info live=None: snapshot rong theo dong ho, khong doc lai (cache).
    let info2 = m1.info(false, None);
    assert_eq!(info2["ok"], json!(true));
    assert_eq!(info2["live"]["d5"]["connected"], json!(false));
    assert_eq!(info2["live"]["d5"]["ts"], json!(TS));
    assert_eq!(info2["live"]["leak"]["ts"], json!(TS));
    assert_eq!(info2["d5"]["ok"], json!(true));

    let _ = fs::remove_dir_all(&dir);
}
