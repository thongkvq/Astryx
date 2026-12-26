//! Test don vi man LCD 5" main: goi tin, thiet bi gia, runner, JPEG.

#![allow(unused_mut)]

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use astryx_device::clock::FakeClock;
use astryx_device::fake::{
    FakeBulkBus, FakeBulkDevice, FakeErr, FakeHidBus, FakeHidDevice, FakeReply, FakeScript,
};
use astryx_device::io::{DeviceKind, HidInfo, IoError, WriteGate};
use astryx_device::mb_lcd::{
    encode_jpeg, pkt, prepare_image, slot_order, LcdDevice, LcdError, LiveRunner, LiveSource,
    SlideshowRunner, ASUS_VID, BULK_EP_OUT, MODE_ANIM, MODE_HWMON, MODE_OFF, MODE_SLOT,
    MODE_WALLPAPER, VIRTUAL_FPS,
};
use astryx_render::pil::{Color, Image, Mode};
use serde_json::{json, Value};

fn gate_open() -> WriteGate {
    let g = WriteGate::closed();
    g.allow(DeviceKind::MbLcd);
    g
}

fn dev_info(path: &str, pid: u16, iface: i32) -> HidInfo {
    HidInfo {
        path: path.to_string(),
        vid: ASUS_VID,
        pid,
        interface_number: iface,
        usage_page: 0,
        usage: 0,
        product: "ASUS LCD".to_string(),
        serial: String::new(),
    }
}

fn wr_ok() -> FakeReply {
    FakeReply::full()
}

fn rd(bytes: impl Into<Vec<u8>>) -> FakeReply {
    FakeReply::Ok(bytes.into())
}

fn ack(prefix: [u8; 2], idx: Option<u8>) -> Vec<u8> {
    let mut b = vec![0u8; 65];
    b[0] = prefix[0];
    b[1] = prefix[1];
    if let Some(i) = idx {
        b[3] = i;
    }
    b
}

struct Fx {
    dev: LcdDevice,
    hid: FakeHidBus,
    bulk: FakeBulkBus,
    clock: Arc<FakeClock>,
    logs: Arc<Mutex<Vec<String>>>,
}

fn fixture_with(
    hid_devs: Vec<FakeHidDevice>,
    bulk_devs: Vec<FakeBulkDevice>,
    gate: WriteGate,
) -> Fx {
    let clock = Arc::new(FakeClock::at(1_766_000_000.0));
    let hid = FakeHidBus::with_devices(gate.clone(), hid_devs).with_clock((*clock).clone());
    let bulk = FakeBulkBus::with_devices(gate, bulk_devs);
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
    Fx {
        dev,
        hid: hv,
        bulk: bv,
        clock,
        logs,
    }
}

fn fixture(hid_devs: Vec<FakeHidDevice>, bulk_devs: Vec<FakeBulkDevice>) -> Fx {
    fixture_with(hid_devs, bulk_devs, gate_open())
}

fn simple_hid(path: &str, pid: u16, script: FakeScript) -> FakeHidDevice {
    FakeHidDevice::new(dev_info(path, pid, 1)).with_script(script)
}

fn bulk_dev(pid: u16, script: FakeScript) -> FakeBulkDevice {
    FakeBulkDevice::new(ASUS_VID, pid, 0).with_script(script)
}

fn writes(hid: &FakeHidBus) -> Vec<(Vec<u8>, Result<usize, IoError>)> {
    use astryx_device::fake::FakeOp;
    hid.ops()
        .into_iter()
        .filter_map(|o| match o {
            FakeOp::Write { data, result, .. } => Some((data, result)),
            _ => None,
        })
        .collect()
}

fn logs_of(fx: &Fx) -> Vec<String> {
    fx.logs.lock().map(|g| g.clone()).unwrap_or_default()
}

fn wire_live_logs(runner: &mut LiveRunner, fx: &Fx) {
    let l = Arc::clone(&fx.logs);
    runner.set_log(move |s: &str| {
        if let Ok(mut g) = l.lock() {
            g.push(s.to_string());
        }
    });
}

fn wire_slideshow_logs(runner: &mut SlideshowRunner, fx: &Fx) {
    let l = Arc::clone(&fx.logs);
    runner.set_log(move |s: &str| {
        if let Ok(mut g) = l.lock() {
            g.push(s.to_string());
        }
    });
}

#[test]
fn pkt_65_byte_va_mask() {
    let p = pkt(&[0x51, 0x11, 0x01, 300]);
    assert_eq!(p.len(), 65);
    assert_eq!(p[0], 0xEC);
    assert_eq!(&p[1..5], &[0x51, 0x11, 0x01, 44]);
    assert!(p[5..].iter().all(|b| *b == 0));
    let p = pkt(&[-1, -2]);
    assert_eq!(&p[1..3], &[0xFF, 0xFE]);
}

#[test]
fn slot_order_theo_theme() {
    assert_eq!(slot_order(0, 3), vec![1, 0, 2]);
    assert_eq!(slot_order(1, 2), vec![0, 1]);
    assert_eq!(slot_order(2, 5), vec![0, 1, 2, 3, 4]);
    assert_eq!(slot_order(3, 5), vec![1, 2, 0, 3, 4]);
    assert_eq!(slot_order(3, 3), vec![1, 2, 0]);
    assert_eq!(slot_order(3, 2), vec![1, 0]);
    assert_eq!(slot_order(3, 1), vec![0]);
    assert_eq!(slot_order(-1, 5), slot_order(3, 5));
    assert_eq!(slot_order(5, 5), slot_order(1, 5));
}

#[test]
fn detect_chi_pid_board_va_khong_trung() {
    let mut fx = fixture(
        vec![
            simple_hid("h-a", 0x1D93, FakeScript::new()),
            simple_hid("h-b", 0x1C83, FakeScript::new()),
            simple_hid("h-c", 0x1D93, FakeScript::new()),
            simple_hid("h-x", 0x1234, FakeScript::new()),
        ],
        vec![],
    );
    assert_eq!(fx.dev.detect().expect("detect"), vec![0x1D93, 0x1C83]);
    // detect chi doc, khong gui byte nao.
    assert!(writes(&fx.hid).is_empty());
}

#[test]
fn open_khong_co_man_bao_loi_goc() {
    let mut fx = fixture(vec![], vec![]);
    let err = fx.dev.open(None, false).expect_err("phai loi");
    assert_eq!(err.kind(), "LcdError");
    assert_eq!(
        err.message(),
        "Không thấy màn LCD (VID 0B05, PID 1D93/1C83). \
         Kiểm tra Armoury Crate / LightingService đã tắt chưa."
    );
}

#[test]
fn open_chon_interface_1_hoac_fallback_va_log() {
    let mut fx = fixture(
        vec![
            FakeHidDevice::new(dev_info("h-0", 0x1D93, 0)),
            FakeHidDevice::new(dev_info("h-1", 0x1D93, 1)),
        ],
        vec![],
    );
    assert_eq!(fx.dev.open(None, false).expect("open"), 0x1D93);
    assert!(fx.dev.is_open());
    assert_eq!(fx.dev.pid(), Some(0x1D93));
    assert_eq!(
        logs_of(&fx),
        vec!["Đã mở HID: ROG Crosshair X870E Glacial (interface 1)"]
    );

    let mut fx = fixture(
        vec![
            FakeHidDevice::new(dev_info("h-0", 0x1C83, 0)),
            FakeHidDevice::new(dev_info("h-2", 0x1C83, 2)),
        ],
        vec![],
    );
    assert_eq!(fx.dev.open(None, false).expect("open"), 0x1C83);
    assert_eq!(
        logs_of(&fx),
        vec!["Đã mở HID: ROG Crosshair X870E Extreme (interface 0)"]
    );

    // interface -1 (khong co mi_XX) duoc uu tien nhu interface 1.
    let mut fx = fixture(
        vec![
            FakeHidDevice::new(dev_info("h-m0", 0x1D93, 0)),
            FakeHidDevice::new(dev_info("h-m1", 0x1D93, -1)),
        ],
        vec![],
    );
    assert_eq!(fx.dev.open(None, false).expect("open"), 0x1D93);
    assert!(logs_of(&fx)[0].contains("(interface -1)"));
}

#[test]
fn open_pid_la_khong_co_man_nhung_interface_khong_co() {
    let mut fx = fixture(
        vec![FakeHidDevice::new(dev_info("h-odd", 0x1234, 1))],
        vec![],
    );
    assert_eq!(fx.dev.open(Some(0x1234), false).expect("open"), 0x1234);
    assert_eq!(
        logs_of(&fx),
        vec!["Đã mở HID: 0x1234 (interface 1)"]
    );
}

#[test]
fn open_hid_loi_busy_va_gone_la_oserror() {
    for (e, msg) in [
        (FakeErr::busy("đang bận"), "đang bận"),
        (FakeErr::gone("đã rút"), "đã rút"),
    ] {
        let mut fx = fixture(
            vec![
                FakeHidDevice::new(dev_info("h-g", 0x1D93, 1)).with_open_error(e.clone())
            ],
            vec![],
        );
        let err = fx.dev.open(None, false).expect_err("loi hid");
        assert_eq!(err.kind(), "OSError");
        assert_eq!(err.message(), msg);
        assert!(!fx.dev.is_open());
    }
}

#[test]
fn open_bulk_thieu_hoac_claim_loi() {
    // Khong co thiet bi bulk.
    let mut fx = fixture(
        vec![simple_hid("h-g", 0x1D93, FakeScript::new())],
        vec![],
    );
    let err = fx.dev.open(None, true).expect_err("thieu bulk");
    assert_eq!(err.kind(), "LcdError");
    assert!(err.message().starts_with("Không mở được Bulk USB."));
    // HID van mo (giong ban Python: self.hid duoc gan truoc khi _open_bulk).
    assert!(fx.dev.is_open());

    // Claim interface loi.
    let mut fx = fixture(
        vec![simple_hid("h-g", 0x1D93, FakeScript::new())],
        vec![bulk_dev(0x1D93, FakeScript::new())
            .with_open_error(FakeErr::other("ACCESS_DENIED"))],
    );
    let err = fx.dev.open(None, true).expect_err("claim loi");
    assert_eq!(
        err.message(),
        "Không claim được interface 0: ACCESS_DENIED. Kiểm tra driver WinUSB (Zadig)."
    );
}

#[test]
fn open_bulk_thanh_cong_va_log() {
    let mut fx = fixture(
        vec![simple_hid("h-g", 0x1D93, FakeScript::new())],
        vec![bulk_dev(0x1D93, FakeScript::new())],
    );
    assert_eq!(fx.dev.open(None, true).expect("open"), 0x1D93);
    assert_eq!(
        logs_of(&fx),
        vec![
            "Đã mở HID: ROG Crosshair X870E Glacial (interface 1)",
            "Đã mở Bulk EP 0x02 (interface 0)."
        ]
    );
    fx.dev.close();
    assert!(!fx.dev.is_open());
}

#[test]
fn set_mode_ma_byte_va_loi_che_do() {
    let mut s = FakeScript::new();
    for _ in 0..8 {
        s.push_write(wr_ok());
    }
    let mut fx = fixture(vec![simple_hid("h-g", 0x1D93, s)], vec![]);
    fx.dev.open(None, false).expect("open");
    let cases: [(i64, Vec<i64>); 5] = [
        (MODE_OFF, vec![0x51, 0x00]),
        (MODE_WALLPAPER, vec![0x51, 0x11, 0x00, 42]),
        (MODE_SLOT, vec![0x51, 0x11, 0x01, 42]),
        (MODE_ANIM, vec![0x51, 0x14, 0x00, 42]),
        (MODE_HWMON, vec![0x51, 0x21]),
    ];
    for (mode, _) in cases.iter() {
        fx.dev.set_mode(*mode, 42).expect("set_mode");
    }
    let w = writes(&fx.hid);
    let expected: Vec<Vec<u8>> = cases
        .iter()
        .flat_map(|(_, body)| vec![pkt(&[0xDC]).to_vec(), pkt(body).to_vec()])
        .collect();
    assert_eq!(w.iter().map(|x| x.0.clone()).collect::<Vec<_>>(), expected);
    assert_eq!(w[0].1, Ok(65));
    // 10 lenh gui -> 10 sleep 0.005.
    assert_eq!(fx.clock.sleeps().len(), 10);
    assert!(fx.clock.sleeps().iter().all(|d| *d == 0.005));

    // Che do la: van gui 0xDC truoc roi moi bao loi.
    let mut fx = fixture(vec![simple_hid("h-g", 0x1D93, {
        let mut s = FakeScript::new();
        s.push_write(wr_ok());
        s
    })], vec![]);
    fx.dev.open(None, false).expect("open");
    let err = fx.dev.set_mode(9, 0).expect_err("che do la");
    assert_eq!(err.kind(), "LcdError");
    assert_eq!(err.message(), "Chế độ không hợp lệ: 9");
    let w = writes(&fx.hid);
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].0, pkt(&[0xDC]).to_vec());
}

#[test]
fn set_brightness_byte_dung() {
    let mut s = FakeScript::new();
    for _ in 0..4 {
        s.push_write(wr_ok());
    }
    let mut fx = fixture(vec![simple_hid("h-g", 0x1D93, s)], vec![]);
    fx.dev.open(None, false).expect("open");
    fx.dev.set_brightness(150, true).expect("bright");
    fx.dev.set_brightness(-5, false).expect("bright");
    let w = writes(&fx.hid);
    let mut p = pkt(&[0x5C, 0x01]);
    p[5] = 100;
    p[9] = 100;
    p[10] = 0x14;
    p[15] = 100;
    p[16] = 0x14;
    assert_eq!(w[0].0, p.to_vec());
    let mut p = pkt(&[0x5C, 0x01]);
    p[10] = 0x14;
    p[16] = 0x00;
    assert_eq!(w[1].0, p.to_vec());
}

#[test]
fn init_hw_monitor_4_goi() {
    let mut s = FakeScript::new();
    for _ in 0..4 {
        s.push_write(wr_ok());
    }
    let mut fx = fixture(vec![simple_hid("h-g", 0x1D93, s)], vec![]);
    fx.dev.open(None, false).expect("open");
    fx.dev.init_hw_monitor(2, 1).expect("init");
    let w: Vec<Vec<u8>> = writes(&fx.hid).into_iter().map(|x| x.0).collect();
    assert_eq!(
        w,
        vec![
            pkt(&[0xDC]).to_vec(),
            pkt(&[0x52, 0x00, 0x02, 0x00, 0x01]).to_vec(),
            pkt(&[0xDC]).to_vec(),
            pkt(&[0x51, 0x21]).to_vec(),
        ]
    );
}

#[test]
fn telemetry_doi_dau_va_ky_tu_do_c() {
    let mut s = FakeScript::new();
    for _ in 0..6 {
        s.push_write(wr_ok());
    }
    let mut fx = fixture(vec![simple_hid("h-g", 0x1D93, s)], vec![]);
    fx.dev.open(None, false).expect("open");
    fx.dev
        .update_telemetry(0, "Nhiệt độ CPU", "49°C")
        .expect("telemetry");
    fx.dev
        .update_telemetry(3, "9".repeat(40).as_str(), &"9".repeat(43))
        .expect("telemetry");
    fx.dev
        .update_telemetry(4, "đ", "40.2 °C")
        .expect("telemetry");
    fx.dev.update_telemetry(5, "", "49℃").expect("telemetry");
    fx.dev.update_telemetry(6, "abc°Cdef", "53 W").expect("telemetry");
    fx.dev.update_telemetry(7, "Tổng hợp", "120 °F").expect("telemetry");
    let w = writes(&fx.hid);
    let p = &w[0].0;
    assert_eq!(p[1], 0x53);
    assert_eq!(p[2], 0);
    assert_eq!(&p[3..15], b"Nhiet do CPU");
    assert_eq!(&p[21..26], "49℃".as_bytes());
    let p = &w[1].0;
    assert_eq!(&p[3..20], b"99999999999999999");
    assert_eq!(p[21..64].to_vec(), "9".repeat(43).into_bytes());
    let p = &w[2].0;
    assert_eq!(&p[3..4], b"d");
    assert_eq!(&p[21..28], "40.2℃".as_bytes());
    let p = &w[3].0;
    assert!(p[3..21].iter().all(|b| *b == 0));
    assert_eq!(&p[21..26], "49℃".as_bytes());
    assert_eq!(&w[4].0[3..10], b"abcCdef");
    assert_eq!(&w[5].0[21..26], b"120 F");

    // Chua mo -> LcdError.
    let mut fx = fixture(vec![], vec![]);
    let err = fx.dev.update_telemetry(0, "x", "1").expect_err("chua mo");
    assert_eq!(err.kind(), "LcdError");
    assert_eq!(err.message(), "Chưa kết nối thiết bị.");
}

#[test]
fn delete_slot_ack_va_timeout() {
    let mut s = FakeScript::new();
    s.push_read(FakeReply::timeout()); // drain
    s.push_write(wr_ok()); // 72 01 01 slot
    s.push_write(wr_ok()); // 73 03 00
    s.push_read(rd(ack([0xEE, 0x13], Some(0x03))));
    s.push_write(wr_ok()); // 72 01 00
    s.push_write(wr_ok()); // set_mode DC
    s.push_write(wr_ok()); // 51 11 00 00
    let mut fx = fixture(vec![simple_hid("h-g", 0x1D93, s)], vec![]);
    fx.dev.open(None, false).expect("open");
    assert!(fx.dev.delete_slot(4, true).expect("delete"));
    let w: Vec<Vec<u8>> = writes(&fx.hid).into_iter().map(|x| x.0).collect();
    assert_eq!(
        w,
        vec![
            pkt(&[0x72, 0x01, 0x01, 4]).to_vec(),
            pkt(&[0x73, 0x03, 0x00]).to_vec(),
            pkt(&[0x72, 0x01, 0x00]).to_vec(),
            pkt(&[0xDC]).to_vec(),
            pkt(&[0x51, 0x11, 0x00, 0x00]).to_vec(),
        ]
    );
    assert_eq!(logs_of(&fx).len(), 1);

    // Timeout: 80 read rong (4000/50) -> false; khong reset mode.
    let mut s = FakeScript::new();
    s.push_read(FakeReply::timeout());
    s.push_write(wr_ok());
    s.push_write(wr_ok());
    s.push_write(wr_ok());
    let mut fx = fixture(vec![simple_hid("h-g", 0x1D93, s)], vec![]);
    fx.dev.open(None, false).expect("open");
    assert!(!fx.dev.delete_slot(2, false).expect("delete"));
    let reads: Vec<u32> = {
        use astryx_device::fake::FakeOp;
        fx.hid
            .ops()
            .into_iter()
            .filter_map(|o| match o {
                FakeOp::Read { timeout_ms, .. } => Some(timeout_ms),
                _ => None,
            })
            .collect()
    };
    // 1 drain + ~80 lan cho ACK (4s / 50ms; sai so cong dong ho co the them 1).
    assert!(reads.len() >= 81, "1 drain + 80 lan cho ACK, got {}", reads.len());
    assert_eq!(reads[0], 20);
    assert!(reads[1..].iter().all(|t| *t == 50));
    let sleeps = fx.clock.sleeps();
    assert!(sleeps.iter().filter(|d| **d == 0.05).count() >= 80 + 2);
}

#[test]
fn delete_slots_progress_va_reset_mot_lan() {
    let mut s = FakeScript::new();
    // slot 1: drain, 72, 73, ack, 72-01-00
    s.push_read(FakeReply::timeout());
    s.push_write(wr_ok());
    s.push_write(wr_ok());
    s.push_read(rd(ack([0xEE, 0x13], Some(0x03))));
    s.push_write(wr_ok());
    // slot 2: drain, 72, 73, timeout 80 lan, 72-01-00
    s.push_read(FakeReply::timeout());
    s.push_write(wr_ok());
    s.push_write(wr_ok());
    s.push_write(wr_ok());
    // reset wallpaper: DC + 51 11 00 00
    s.push_write(wr_ok());
    s.push_write(wr_ok());
    let mut fx = fixture(vec![simple_hid("h-g", 0x1D93, s)], vec![]);
    fx.dev.open(None, false).expect("open");
    let mut prog = Vec::new();
    let failed = fx
        .dev
        .delete_slots(&[1, 2], Some(&mut |k, n, s| prog.push((k, n, s))))
        .expect("delete_slots");
    assert_eq!(failed, vec![2]);
    assert_eq!(prog, vec![(1, 2, 1), (2, 2, 2)]);
}

#[test]
fn delete_slot_read_loi_khong_gui_tiep() {
    let mut s = FakeScript::new();
    s.push_read(FakeReply::err(FakeErr::gone("mất HID")));
    let mut fx = fixture(vec![simple_hid("h-g", 0x1D93, s)], vec![]);
    fx.dev.open(None, false).expect("open");
    let err = fx.dev.delete_slot(1, true).expect_err("loi doc");
    assert_eq!(err.kind(), "OSError");
    assert_eq!(err.message(), "mất HID");
    assert!(writes(&fx.hid).is_empty());
}

#[test]
fn delete_slot_chua_mo_loi_attribute() {
    let mut fx = fixture(vec![], vec![]);
    let err = fx.dev.delete_slot(0, true).expect_err("chua mo");
    assert_eq!(err.kind(), "AttributeError");
    assert_eq!(err.message(), "'NoneType' object has no attribute 'read'");
}

fn upload_hid_script(chunk_acks: usize, final_ack: bool) -> FakeScript {
    let mut s = FakeScript::new();
    s.push_read(FakeReply::timeout()); // drain
    s.push_write(wr_ok()); // 71
    s.push_read(FakeReply::timeout()); // wait EE12 het 1s
    s.push_write(wr_ok()); // F1
    s.push_read(FakeReply::timeout()); // drain
    s.push_write(wr_ok()); // 72 01 01 slot
    s.push_read(FakeReply::timeout()); // drain
    s.push_write(wr_ok()); // 73 01
    s.push_read(rd(ack([0xEE, 0x13], Some(0x01))));
    s.push_write(wr_ok()); // 7F size
    s.push_read(FakeReply::timeout()); // drain
    for _ in 0..chunk_acks {
        s.push_read(rd(ack([0xEE, 0x14], None)));
    }
    if final_ack {
        s.push_read(rd(ack([0xEE, 0x13], Some(0xFF))));
    }
    s.push_write(wr_ok()); // exit_flash 72 01 00
    s.push_write(wr_ok()); // set_mode DC
    s.push_write(wr_ok()); // set_mode 51 11 01 slot
    s
}

#[test]
fn upload_jpeg_thanh_cong_byte_va_progress() {
    let payload: Vec<u8> = (0..10u8).collect();
    let mut bs = FakeScript::new();
    bs.push_write(wr_ok());
    let mut fx = fixture(
        vec![simple_hid("h-g", 0x1D93, upload_hid_script(1, true))],
        vec![bulk_dev(0x1D93, bs)],
    );
    fx.dev.open(None, false).expect("open");
    let mut prog = Vec::new();
    fx.dev
        .upload_jpeg(&payload, 3, true, Some(&mut |p| prog.push(p)))
        .expect("upload");
    assert_eq!(prog, vec![1.0]);
    let w: Vec<Vec<u8>> = writes(&fx.hid).into_iter().map(|x| x.0).collect();
    assert_eq!(
        w,
        vec![
            pkt(&[0x71, 0x01, 0x01]).to_vec(),
            pkt(&[0xF1]).to_vec(),
            pkt(&[0x72, 0x01, 0x01, 3]).to_vec(),
            pkt(&[0x73, 0x01]).to_vec(),
            pkt(&[0x7F, 0x02, 10, 0, 0, 0]).to_vec(),
            pkt(&[0x73, 0xFF]).to_vec(),
            pkt(&[0x72, 0x01, 0x00]).to_vec(),
            pkt(&[0xDC]).to_vec(),
            pkt(&[0x51, 0x11, 0x01, 3]).to_vec(),
        ]
    );
    use astryx_device::fake::FakeOp;
    let bulk_writes: Vec<(Option<u8>, Vec<u8>, u32)> = fx
        .bulk
        .ops()
        .into_iter()
        .filter_map(|o| match o {
            FakeOp::Write { ep, data, timeout_ms, .. } => Some((ep, data, timeout_ms)),
            _ => None,
        })
        .collect();
    assert_eq!(bulk_writes.len(), 1);
    assert_eq!(bulk_writes[0].0, Some(BULK_EP_OUT));
    assert_eq!(bulk_writes[0].2, 5000);
    assert_eq!(bulk_writes[0].1.len(), 4096);
    assert_eq!(&bulk_writes[0].1[..10], &payload[..]);
    assert!(bulk_writes[0].1[10..].iter().all(|b| *b == 0));
    assert_eq!(
        logs_of(&fx),
        vec![
            "Đã mở HID: ROG Crosshair X870E Glacial (interface 1)",
            "Đã mở Bulk EP 0x02 (interface 0)."
        ]
    );
}

#[test]
fn upload_jpeg_show_false_khong_set_mode() {
    let mut s = FakeScript::new();
    s.push_read(FakeReply::timeout());
    s.push_write(wr_ok());
    s.push_read(FakeReply::timeout());
    s.push_write(wr_ok());
    s.push_read(FakeReply::timeout());
    s.push_write(wr_ok());
    s.push_read(FakeReply::timeout());
    s.push_write(wr_ok());
    s.push_read(rd(ack([0xEE, 0x13], Some(0x01))));
    s.push_write(wr_ok());
    s.push_read(FakeReply::timeout());
    s.push_read(rd(ack([0xEE, 0x14], None)));
    s.push_read(rd(ack([0xEE, 0x13], Some(0xFF))));
    s.push_write(wr_ok()); // exit_flash
    let mut bs = FakeScript::new();
    bs.push_write(wr_ok());
    let mut fx = fixture(
        vec![simple_hid("h-g", 0x1D93, s)],
        vec![bulk_dev(0x1D93, bs)],
    );
    fx.dev.open(None, false).expect("open");
    fx.dev.upload_jpeg(&[1u8; 4096], 9, false, None).expect("upload");
    let w: Vec<Vec<u8>> = writes(&fx.hid).into_iter().map(|x| x.0).collect();
    assert_eq!(w.last().expect("write"), &pkt(&[0x72, 0x01, 0x00]).to_vec());
}

#[test]
fn upload_jpeg_rong_va_bulk_loi() {
    let mut fx = fixture(vec![], vec![]);
    let err = fx.dev.upload_jpeg(&[], 1, true, None).expect_err("rong");
    assert_eq!(err.kind(), "LcdError");
    assert_eq!(err.message(), "Dữ liệu JPEG rỗng.");

    // Chua open: bulk thieu (pid 0) -> LcdError khong mo duoc bulk.
    let mut fx = fixture(vec![], vec![]);
    let err = fx.dev.upload_jpeg(&[1, 2, 3], 1, true, None).expect_err("bulk");
    assert_eq!(err.kind(), "LcdError");
    assert_eq!(
        err.message(),
        "Không mở được Bulk USB. Cần cài driver WinUSB cho interface 0 (MI_00) \
         bằng Zadig - xem HUONG_DAN.md."
    );
}

#[test]
fn upload_jpeg_bulk_ghi_thieu_va_ack_timeout() {
    // Bulk ghi thieu byte -> loi + exit_flash.
    let mut bs = FakeScript::new();
    bs.push_write(FakeReply::partial(2048));
    let hs = upload_hid_script(0, false);
    let mut fx = fixture(
        vec![simple_hid("h-g", 0x1D93, hs)],
        vec![bulk_dev(0x1D93, bs)],
    );
    fx.dev.open(None, false).expect("open");
    let err = fx.dev.upload_jpeg(&[7u8; 10], 1, true, None).expect_err("partial");
    assert_eq!(err.kind(), "LcdError");
    assert_eq!(err.message(), "Bulk ghi thieu tai offset 0 (2048 byte).");
    let w: Vec<Vec<u8>> = writes(&fx.hid).into_iter().map(|x| x.0).collect();
    assert_eq!(w.last().expect("exit_flash"), &pkt(&[0x72, 0x01, 0x00]).to_vec());

    // ACK chunk timeout (2000ms = 40 read rong) -> exit_flash.
    let mut bs = FakeScript::new();
    bs.push_write(wr_ok());
    let mut hs = FakeScript::new();
    hs.push_read(FakeReply::timeout());
    hs.push_write(wr_ok());
    hs.push_read(FakeReply::timeout());
    hs.push_write(wr_ok());
    hs.push_read(FakeReply::timeout());
    hs.push_write(wr_ok());
    hs.push_read(FakeReply::timeout());
    hs.push_write(wr_ok());
    hs.push_read(rd(ack([0xEE, 0x13], Some(0x01))));
    hs.push_write(wr_ok());
    hs.push_read(FakeReply::timeout());
    hs.push_write(wr_ok()); // exit_flash
    let mut fx = fixture(
        vec![simple_hid("h-g", 0x1D93, hs)],
        vec![bulk_dev(0x1D93, bs)],
    );
    fx.dev.open(None, false).expect("open");
    let err = fx.dev.upload_jpeg(&[7u8; 10], 1, true, None).expect_err("ack timeout");
    assert_eq!(err.kind(), "LcdError");
    assert_eq!(err.message(), "Hết thời gian chờ ACK chunk (EE 14).");
    let w: Vec<Vec<u8>> = writes(&fx.hid).into_iter().map(|x| x.0).collect();
    assert_eq!(w.last().expect("exit_flash"), &pkt(&[0x72, 0x01, 0x00]).to_vec());
}

#[test]
fn upload_jpeg_ack_cuoi_timeout() {
    let mut hs = upload_hid_script(1, false);
    // helper khong co read ack cuoi -> wait 5000ms = 100 read rong, roi exit_flash.
    let mut bs = FakeScript::new();
    bs.push_write(wr_ok());
    let mut fx = fixture(
        vec![simple_hid("h-g", 0x1D93, hs)],
        vec![bulk_dev(0x1D93, bs)],
    );
    fx.dev.open(None, false).expect("open");
    let err = fx.dev.upload_jpeg(&[7u8; 10], 1, true, None).expect_err("final timeout");
    assert_eq!(err.message(), "Hết thời gian chờ ACK ghi flash (EE 13 .. FF).");
    let reads_50 = fx.clock.sleeps().iter().filter(|d| **d == 0.05).count();
    // 1 lan drain sau 7F + 100 lan wait cuoi + 1 exit_flash + 2 sleep(0.05) khac
    assert!(reads_50 >= 100);
}

#[test]
fn prepare_image_co_gian_va_exif() {
    let img = Image::new(Mode::Rgb, 10, 20, Color::rgb(10, 20, 30)).expect("new");
    let out = prepare_image(&img, None, "cover", 0, 8, 8).expect("cover");
    assert_eq!(out.size(), (8, 8));
    let out = prepare_image(&img, None, "fit", 0, 8, 8).expect("fit");
    assert_eq!(out.size(), (8, 8));
    let out = prepare_image(&img, None, "stretch", 0, 4, 4).expect("stretch");
    assert_eq!(out.size(), (4, 4));
    // EXIF 6 (xoay 90 CW) tren anh doc 10x20 -> 20x10.
    let out = prepare_image(&img, Some(6), "stretch", 0, 20, 10).expect("exif");
    assert_eq!(out.size(), (20, 10));
    // Anh RGBA phu den.
    let rgba = Image::new(Mode::Rgba, 2, 2, Color::rgba(255, 0, 0, 0)).expect("rgba");
    let out = prepare_image(&rgba, None, "stretch", 0, 2, 2).expect("rgba");
    assert_eq!(out.mode(), Mode::Rgb);
    assert_eq!(out.data(), &[0u8; 12]);
}

#[test]
fn encode_jpeg_kep_va_mode() {
    let img = Image::new(Mode::Rgb, 8, 8, Color::rgb(1, 2, 3)).expect("img");
    let q0 = encode_jpeg(&img, 0).expect("q0");
    let q5 = encode_jpeg(&img, 5).expect("q5");
    let q10 = encode_jpeg(&img, 10).expect("q10");
    assert_eq!(q0, q5);
    assert_eq!(q0, q10);
    let q150 = encode_jpeg(&img, 150).expect("q150");
    let q100 = encode_jpeg(&img, 100).expect("q100");
    assert_eq!(q150, q100);
    let rgba = Image::new(Mode::Rgba, 2, 2, Color::rgba(1, 2, 3, 255)).expect("rgba");
    let err = encode_jpeg(&rgba, 90).expect_err("rgba");
    assert_eq!(err.kind(), "ValueError");
    assert_eq!(err.message(), "cannot write mode RGBA as JPEG");
    let gray = Image::new(Mode::L, 8, 8, Color::gray(7)).expect("gray");
    assert!(encode_jpeg(&gray, 90).is_ok());
}

// --------------------------------------------------------------------- runner

fn live_cfg(theme: i64, interval: f64, rows: Value) -> Value {
    json!({"live": {"theme": theme, "interval": interval, "rows": rows}})
}

fn telemetry_hid_script(n_ok: usize, fail_at: Option<usize>, fail_msg: &str) -> FakeScript {
    // 4 goi init_hw_monitor + cac goi update.
    let mut s = FakeScript::new();
    for _ in 0..4 {
        s.push_write(wr_ok());
    }
    for i in 0..n_ok {
        if Some(i) == fail_at {
            s.push_write(FakeReply::err(FakeErr::gone(fail_msg)));
        } else {
            s.push_write(wr_ok());
        }
    }
    s
}

struct VecSource(Vec<Result<Value, String>>, usize);

impl LiveSource for VecSource {
    fn read(&mut self) -> Result<Value, String> {
        let i = self.1;
        self.1 += 1;
        if i < self.0.len() {
            self.0[i].clone()
        } else {
            Err("het".to_string())
        }
    }
}

#[test]
fn live_begin_va_step_day_dong_dung_thu_tu() {
    let mut fx = fixture(
        vec![simple_hid("h-l", 0x1D93, telemetry_hid_script(3, None, ""))],
        vec![],
    );
    fx.dev.open(None, false).expect("open");
    let rows = json!([
        {"sensor": "A", "label": "CPU", "fmt": "{:.0f}"},
        {"sensor": "B", "label": "RAM", "fmt": "{:.1f}"},
        {"sensor": "C", "label": "GPU"}
    ]);
    let mut runner = LiveRunner::new(live_cfg(0, 1.0, rows), fx.clock.clone());
    wire_live_logs(&mut runner, &fx);
    let updates = Arc::new(Mutex::new(Vec::<Vec<(String, String)>>::new()));
    let u2 = Arc::clone(&updates);
    runner.set_on_update(move |shown| {
        if let Ok(mut g) = u2.lock() {
            g.push(shown.to_vec());
        }
    });
    runner.begin(&mut fx.dev).expect("begin");
    assert_eq!(runner.n_rows(), 3);
    assert_eq!(runner.order(), &[1, 0, 2]);
    assert!(runner.push_enabled());
    let mut src = VecSource(
        vec![Ok(json!({"A": [49.2, "°C"], "B": [40.25, "°C"], "C": [61.7, "°C"]}))],
        0,
    );
    let shown = runner.step(&mut fx.dev, &mut src);
    assert_eq!(
        shown,
        vec![
            ("CPU".to_string(), "49°C".to_string()),
            ("RAM".to_string(), "40.2°C".to_string()),
            ("GPU".to_string(), "62°C".to_string()),
        ]
    );
    // update_telemetry slot theo order: CPU slot 1, RAM slot 0, GPU slot 2.
    let ws: Vec<Vec<u8>> = writes(&fx.hid).into_iter().map(|x| x.0).collect();
    assert_eq!(ws.len(), 7, "4 init + 3 telemetry");
    assert_eq!(ws[4][2], 1);
    assert_eq!(&ws[4][3..6], b"CPU");
    assert_eq!(ws[5][2], 0);
    assert_eq!(ws[6][2], 2);
    assert_eq!(updates.lock().map(|g| g.len()).unwrap_or(0), 1);
}

#[test]
fn live_thieu_cam_bien_va_gia_tri_none() {
    let mut fx = fixture(
        vec![simple_hid("h-l", 0x1D93, telemetry_hid_script(8, None, ""))],
        vec![],
    );
    fx.dev.open(None, false).expect("open");
    let rows = json!([
        {"sensor": "Co", "label": "Co"},
        {"sensor": "Thieu", "label": "Thieu"},
        {"sensor": "NoneVal", "label": "NV"}
    ]);
    let mut runner = LiveRunner::new(live_cfg(0, 1.0, rows), fx.clock.clone());
    wire_live_logs(&mut runner, &fx);
    runner.begin(&mut fx.dev).expect("begin");
    let mut src = VecSource(
        vec![
            Ok(json!({"Co": [1.0, "°C"], "NoneVal": [null, "°C"]})),
            Ok(json!({"Co": [2.0, "°C"], "NoneVal": [null, "°C"]})),
        ],
        0,
    );
    let s1 = runner.step(&mut fx.dev, &mut src);
    assert_eq!(s1[1].1, "--");
    assert_eq!(s1[2].1, "--");
    let s2 = runner.step(&mut fx.dev, &mut src);
    assert_eq!(s2[1].1, "--");
    assert_eq!(
        logs_of(&fx),
        vec![
            "Đã mở HID: ROG Crosshair X870E Glacial (interface 1)",
            "Bật chế độ Hardware Monitor, đang đẩy thông số...",
            "Không tìm thấy cảm biến: Thieu"
        ]
    );
}

#[test]
fn live_fps_alt_sensor_va_uses_fps() {
    let mut fx = fixture(
        vec![simple_hid("h-l", 0x1D93, telemetry_hid_script(6, None, ""))],
        vec![],
    );
    fx.dev.open(None, false).expect("open");
    let rows = json!([
        {"sensor": VIRTUAL_FPS, "label": "FPS", "fmt": "{:.0f}",
         "alt_sensor": "AltKey", "alt_label": "Alt"}
    ]);
    let mut runner = LiveRunner::new(live_cfg(0, 1.0, rows), fx.clock.clone());
    wire_live_logs(&mut runner, &fx);
    runner.begin(&mut fx.dev).expect("begin");
    assert!(runner.uses_fps());
    let mut src = VecSource(
        vec![
            Ok(json!({VIRTUAL_FPS: [null, ""], "AltKey": [144.0, ""]})),
            Ok(json!({VIRTUAL_FPS: [120.0, ""], "AltKey": [99.0, ""]})),
        ],
        0,
    );
    let s1 = runner.step(&mut fx.dev, &mut src);
    assert_eq!(s1, vec![("Alt".to_string(), "144".to_string())]);
    let s2 = runner.step(&mut fx.dev, &mut src);
    assert_eq!(s2, vec![("FPS".to_string(), "120".to_string())]);
}

#[test]
fn live_update_loi_tat_push_va_van_bao_dong() {
    let mut fx = fixture(
        vec![simple_hid("h-l", 0x1D93, telemetry_hid_script(4, Some(1), "mất kết nối"))],
        vec![],
    );
    fx.dev.open(None, false).expect("open");
    let rows = json!([{"sensor": "A", "label": "a"}, {"sensor": "B", "label": "b"}]);
    let mut runner = LiveRunner::new(live_cfg(0, 1.0, rows), fx.clock.clone());
    wire_live_logs(&mut runner, &fx);
    runner.begin(&mut fx.dev).expect("begin");
    let mut src = VecSource(
        vec![
            Ok(json!({"A": [1.0, "°C"], "B": [2.0, "°C"]})),
            Ok(json!({"A": [3.0, "°C"], "B": [4.0, "°C"]})),
        ],
        0,
    );
    let s1 = runner.step(&mut fx.dev, &mut src);
    assert_eq!(s1.len(), 2);
    assert!(!runner.push_enabled());
    assert!(logs_of(&fx)
        .iter()
        .any(|l| l == "Mất kết nối màn main (mất kết nối) – chỉ còn xem trước."));
    let before = writes(&fx.hid).len();
    let s2 = runner.step(&mut fx.dev, &mut src);
    assert_eq!(s2.len(), 2);
    // push da tat: khong gui them byte nao.
    assert_eq!(writes(&fx.hid).len(), before);
}

#[test]
fn live_init_loi_tat_push_va_log() {
    let mut s = FakeScript::new();
    s.push_write(wr_ok());
    s.push_write(FakeReply::err(FakeErr::gone("mất màn")));
    let mut fx = fixture(vec![simple_hid("h-l", 0x1D93, s)], vec![]);
    fx.dev.open(None, false).expect("open");
    let rows = json!([{"sensor": "A", "label": "a"}]);
    let mut runner = LiveRunner::new(live_cfg(0, 1.0, rows), fx.clock.clone());
    wire_live_logs(&mut runner, &fx);
    runner.begin(&mut fx.dev).expect("begin");
    assert!(!runner.push_enabled());
    assert_eq!(
        logs_of(&fx),
        vec![
            "Đã mở HID: ROG Crosshair X870E Glacial (interface 1)",
            "Chưa đẩy được lên màn main (mất màn) – vẫn đọc cảm biến cho phần xem trước."
        ]
    );
    let before = writes(&fx.hid).len();
    let mut src = VecSource(vec![Ok(json!({"A": [1.0, "°C"]}))], 0);
    let shown = runner.step(&mut fx.dev, &mut src);
    assert_eq!(shown, vec![("a".to_string(), "1°C".to_string())]);
    assert_eq!(writes(&fx.hid).len(), before);
}

#[test]
fn live_hub_loi_ngu_2s_roi_tiep() {
    let mut fx = fixture(
        vec![simple_hid("h-l", 0x1D93, telemetry_hid_script(1, None, ""))],
        vec![],
    );
    fx.dev.open(None, false).expect("open");
    let rows = json!([{"sensor": "A", "label": "a"}]);
    let mut runner = LiveRunner::new(live_cfg(0, 1.0, rows), fx.clock.clone());
    wire_live_logs(&mut runner, &fx);
    runner.begin(&mut fx.dev).expect("begin");
    let mut src = VecSource(
        vec![Err("boom".to_string()), Ok(json!({"A": [5.0, "°C"]}))],
        0,
    );
    let s1 = runner.step(&mut fx.dev, &mut src);
    assert!(s1.is_empty());
    let sleeps = fx.clock.sleeps();
    assert!(sleeps.contains(&2.0));
    // wait sau loi: max(0.2, 1.0 - 2.0) = 0.2.
    assert_eq!(sleeps.last().copied(), Some(0.2));
    let s2 = runner.step(&mut fx.dev, &mut src);
    assert_eq!(s2, vec![("a".to_string(), "5°C".to_string())]);
    assert!(logs_of(&fx).iter().any(|l| l == "Lỗi live: boom"));
}

#[test]
fn live_bat_dau_khong_hop_le_va_stop() {
    let mut fx = fixture(vec![], vec![]);
    let mut runner = LiveRunner::new(json!({}), fx.clock.clone());
    wire_live_logs(&mut runner, &fx);
    assert!(runner.begin(&mut fx.dev).is_err());
    // stop co san -> run khong goi step nao.
    let clock = Arc::new(FakeClock::at(0.0));
    let mut runner = LiveRunner::new(live_cfg(0, 1.0, json!([])), clock);
    wire_live_logs(&mut runner, &fx);
    let stop = Arc::new(AtomicBool::new(true));
    let mut src = VecSource(vec![Ok(json!({}))], 0);
    runner.run(&mut fx.dev, &mut src, &stop);
    assert_eq!(src.1, 0);
}

#[test]
fn live_rows_rong_van_goi_on_update_rong() {
    let mut fx = fixture(
        vec![simple_hid("h-l", 0x1D93, telemetry_hid_script(0, None, ""))],
        vec![],
    );
    fx.dev.open(None, false).expect("open");
    let mut runner = LiveRunner::new(live_cfg(0, 1.0, json!([{"sensor": ""}])), fx.clock.clone());
    wire_live_logs(&mut runner, &fx);
    let updates = Arc::new(Mutex::new(0usize));
    let u2 = Arc::clone(&updates);
    runner.set_on_update(move |shown| {
        if shown.is_empty() {
            if let Ok(mut g) = u2.lock() {
                *g += 1;
            }
        }
    });
    runner.begin(&mut fx.dev).expect("begin");
    assert_eq!(runner.n_rows(), 1);
    let mut src = VecSource(vec![Ok(json!({}))], 0);
    let shown = runner.step(&mut fx.dev, &mut src);
    assert!(shown.is_empty());
    assert_eq!(updates.lock().map(|g| *g).unwrap_or(0), 1);
}

#[test]
fn slideshow_chuyen_slot_va_kep_fps() {
    let mut s = FakeScript::new();
    for _ in 0..12 {
        s.push_write(wr_ok());
    }
    let mut fx = fixture(vec![simple_hid("h-s", 0x1D93, s)], vec![]);
    fx.dev.open(None, false).expect("open");
    let mut runner = SlideshowRunner::new(fx.clock.clone());
    wire_slideshow_logs(&mut runner, &fx);
    runner.start(10, 3, 5.0);
    for _ in 0..4 {
        assert!(runner.step(&mut fx.dev));
    }
    let ws: Vec<Vec<u8>> = writes(&fx.hid).into_iter().map(|x| x.0).collect();
    assert_eq!(
        ws,
        vec![
            pkt(&[0xDC]).to_vec(),
            pkt(&[0x51, 0x11, 0x01, 10]).to_vec(),
            pkt(&[0xDC]).to_vec(),
            pkt(&[0x51, 0x11, 0x01, 11]).to_vec(),
            pkt(&[0xDC]).to_vec(),
            pkt(&[0x51, 0x11, 0x01, 12]).to_vec(),
            pkt(&[0xDC]).to_vec(),
            pkt(&[0x51, 0x11, 0x01, 10]).to_vec(),
        ]
    );
    assert_eq!(runner.index(), 1);
    // period 0.2 - 0.01 = 0.19.
    let waits: Vec<f64> = fx.clock.sleeps().into_iter().filter(|d| *d > 0.1).collect();
    assert_eq!(waits.len(), 4);
    assert!(waits.iter().all(|d| (*d - 0.19).abs() < 1e-9));

    // fps 100 -> period 1/30; fps 0 -> period 2.0.
    let mut fx = fixture(vec![simple_hid("h-s", 0x1D93, {
        let mut s = FakeScript::new();
        for _ in 0..8 {
            s.push_write(wr_ok());
        }
        s
    })], vec![]);
    fx.dev.open(None, false).expect("open");
    let mut r = SlideshowRunner::new(fx.clock.clone());
    wire_slideshow_logs(&mut r, &fx);
    r.start(0, 1, 100.0);
    assert!(r.step(&mut fx.dev));
    let sleeps = fx.clock.sleeps();
    assert!(*sleeps.last().expect("sleep") < 0.03);
    let mut r = SlideshowRunner::new(fx.clock.clone());
    wire_slideshow_logs(&mut r, &fx);
    r.start(0, 1, 0.0);
    assert!(r.step(&mut fx.dev));
    let sleeps = fx.clock.sleeps();
    assert!((*sleeps.last().expect("sleep") - 1.99).abs() < 1e-9);
}

#[test]
fn slideshow_loi_dung_va_log() {
    let mut s = FakeScript::new();
    s.push_write(wr_ok());
    s.push_write(FakeReply::err(FakeErr::gone("mất HID")));
    let mut fx = fixture(vec![simple_hid("h-s", 0x1D93, s)], vec![]);
    fx.dev.open(None, false).expect("open");
    let mut r = SlideshowRunner::new(fx.clock.clone());
    wire_slideshow_logs(&mut r, &fx);
    r.start(0, 2, 5.0);
    assert!(!r.step(&mut fx.dev));
    assert_eq!(
        logs_of(&fx).last().map(|s| s.as_str()),
        Some("Lỗi slideshow: mất HID")
    );
    // Chua mo: cung bao LcdError cua set_mode.
    let mut fx = fixture(vec![], vec![]);
    let mut r = SlideshowRunner::new(fx.clock.clone());
    wire_slideshow_logs(&mut r, &fx);
    r.start(0, 2, 5.0);
    assert!(!r.step(&mut fx.dev));
    assert_eq!(
        logs_of(&fx).last().map(|s| s.as_str()),
        Some("Lỗi slideshow: Chưa kết nối thiết bị.")
    );
    // count 0 khong panic.
    let mut fx = fixture(
        vec![simple_hid("h-s", 0x1D93, {
            let mut s = FakeScript::new();
            s.push_write(wr_ok());
            s.push_write(wr_ok());
            s.push_write(wr_ok());
            s.push_write(wr_ok());
            s
        })],
        vec![],
    );
    fx.dev.open(None, false).expect("open");
    let mut r = SlideshowRunner::new(fx.clock.clone());
    wire_slideshow_logs(&mut r, &fx);
    r.start(0, 0, 5.0);
    assert!(r.step(&mut fx.dev));
}

#[test]
fn lcd_error_kind_va_write_locked() {
    let e = LcdError::WriteLocked(DeviceKind::MbLcd);
    assert_eq!(e.kind(), "WriteLocked");
    assert!(e.message().contains("mb-lcd"));
    let e = LcdError::Attribute("x".to_string());
    assert_eq!(e.kind(), "AttributeError");
    assert_eq!(e.message(), "x");
}

