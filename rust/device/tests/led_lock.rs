//! Test khoa ghi va phan quyet dinh Dynamic Lighting cho LED main (task 47).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use astryx_device::clock::FakeClock;
use astryx_device::fake::{FakeHidBus, FakeHidDevice, FakeOp, FakeReply, FakeScript};
use astryx_device::io::{Clock, DeviceKind, HidInfo, WriteGate};
use astryx_device::mb_led::{
    candidates, windows_dynamic_lighting_with, AuraError, AuraMainboard, RegData, ASUS_VID,
    AURA_USAGE_PAGE, LIGHTING_REG_PATH,
};

fn info(path: &str, pid: u16, usage_page: u16) -> HidInfo {
    HidInfo {
        path: path.to_string(),
        vid: ASUS_VID,
        pid,
        interface_number: 2,
        usage_page,
        usage: 0x00A1,
        product: "Fake Aura".to_string(),
        serial: String::new(),
    }
}

fn fw_reply(fw: &str) -> Vec<u8> {
    let mut r = vec![0xEC, 0x02];
    let b = fw.as_bytes();
    let n = b.len().min(16);
    r.extend_from_slice(&b[..n]);
    r.resize(65, 0);
    r
}

fn table_reply(n_argb: u8, mb_leds: u8) -> Vec<u8> {
    let mut table = vec![0u8; 60];
    table[0x02] = n_argb;
    table[0x1B] = mb_leds;
    let mut r = vec![0xEC, 0x30, 0, 0];
    r.extend_from_slice(&table);
    r
}

fn open_script(fw: &str, table: Vec<u8>) -> FakeScript {
    let mut s = FakeScript::new();
    s.on_write(&[0xEC, 0x82], FakeReply::ok(fw_reply(fw)))
        .on_write(&[0xEC, 0xB0], FakeReply::ok(table));
    s
}

fn aura_with_dev(
    gate: WriteGate,
    path: &str,
    pid: u16,
    usage_page: u16,
    fw: &str,
) -> (FakeHidBus, AuraMainboard) {
    let dev = FakeHidDevice::new(info(path, pid, usage_page))
        .with_script(open_script(fw, table_reply(4, 6)));
    let bus = FakeHidBus::with_devices(gate.clone(), vec![dev]);
    let aura = AuraMainboard::new(
        Box::new(bus.clone()),
        gate,
        Arc::new(FakeClock::at(0.0)),
        Box::new(|_| {}),
    );
    (bus, aura)
}

#[test]
fn khoa_ghi_dong_khong_mo_va_khong_gui_byte() {
    let gate = WriteGate::closed();
    let (bus, aura) = aura_with_dev(gate.clone(), "p1", 0x1BED, AURA_USAGE_PAGE, "AUMA0-TEST");
    assert_eq!(
        aura.open().err(),
        Some(AuraError::WriteLocked(DeviceKind::MbLed))
    );
    assert!(bus.ops().is_empty(), "khoa dong khong duoc mo/ghi: {:?}", bus.ops());

    // Mo khoa rieng MbLed thi mo duoc.
    gate.allow(DeviceKind::MbLed);
    aura.open().expect("mo");
    assert!(aura.is_open());
    let before = bus.ops().len();
    assert!(before >= 3);
}

#[test]
fn khoa_ghi_dong_chan_tung_lenh_gui_va_khong_co_byte_ra() {
    let gate = WriteGate::closed();
    let (bus, aura) = aura_with_dev(gate.clone(), "p1", 0x1BED, AURA_USAGE_PAGE, "AUMA0-TEST");
    gate.allow(DeviceKind::MbLed);
    aura.open().expect("mo");
    gate.revoke(DeviceKind::MbLed);

    let n0 = bus.ops().len();
    assert_eq!(
        aura.set_effect(0, 0xFF, [1, 2, 3]).err(),
        Some(AuraError::WriteLocked(DeviceKind::MbLed))
    );
    assert_eq!(
        aura.direct(0, &[[1, 2, 3], [4, 5, 6]]).err(),
        Some(AuraError::WriteLocked(DeviceKind::MbLed))
    );
    assert_eq!(
        aura.commit().err(),
        Some(AuraError::WriteLocked(DeviceKind::MbLed))
    );
    assert_eq!(
        aura.write_body(&[0x3F, 0x55]).err(),
        Some(AuraError::WriteLocked(DeviceKind::MbLed))
    );
    assert_eq!(bus.ops().len(), n0, "khoa dong khong duoc ghi byte nao");
}

#[test]
fn candidates_dung_thu_tu_bon_vong_va_bo_trung() {
    let gate = WriteGate::closed();
    let devs = vec![
        FakeHidDevice::new(info("lcd", 0x1D93, AURA_USAGE_PAGE)),
        FakeHidDevice::new(info("unknown-ff72", 0x1234, AURA_USAGE_PAGE)),
        FakeHidDevice::new(info("known-wrongpage", 0x1BED, 0x1234)),
        FakeHidDevice::new(info("known-ff72", 0x1AA6, AURA_USAGE_PAGE)),
        FakeHidDevice::new(info("lcd-wrongpage", 0x1C83, 0x1234)),
        FakeHidDevice::new(info("known-dup", 0x1BED, AURA_USAGE_PAGE)),
    ];
    let bus = FakeHidBus::with_devices(gate, devs);
    let got: Vec<String> = candidates(&bus).expect("liet ke").into_iter().map(|d| d.path).collect();
    assert_eq!(
        got,
        vec![
            "known-ff72",
            "known-dup",
            "known-wrongpage",
            "unknown-ff72",
            "lcd",
        ]
    );
    assert!(bus.ops().is_empty(), "liet ke khong mo/ghi thiet bi");
}

#[test]
fn candidates_khong_co_thi_open_bao_dung_thong_bao() {
    let gate = WriteGate::closed();
    let bus = FakeHidBus::with_devices(gate.clone(), vec![]);
    let aura = AuraMainboard::new(
        Box::new(bus.clone()),
        gate.clone(),
        Arc::new(FakeClock::at(0.0)),
        Box::new(|_| {}),
    );
    gate.allow(DeviceKind::MbLed);
    let err = aura.open().err().expect("phai loi");
    assert_eq!(err.kind(), "AuraError");
    assert_eq!(
        err.message(),
        "Không thấy bộ điều khiển Aura (VID 0B05, usage FF72). Tắt Armoury Crate / LightingService rồi thử lại."
    );
}

fn reg_tree(
    entries: Vec<((&'static str, Option<&'static str>), RegData)>,
    calls: Arc<Mutex<Vec<(String, Option<String>)>>>,
) -> impl Fn(&str, Option<&str>) -> RegData {
    move |path, name| {
        calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((path.to_string(), name.map(|s| s.to_string())));
        entries
            .iter()
            .find(|((p, n), _)| *p == path && *n == name)
            .map(|(_, v)| v.clone())
            .unwrap_or(RegData::None)
    }
}

#[test]
fn dynamic_lighting_phan_quyet_thuan_va_khong_ghi() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let entries = vec![
        ((LIGHTING_REG_PATH, Some("AmbientLightingEnabled")), RegData::Int(1)),
        ((r"Software\Microsoft\Lighting\Devices", None), RegData::Names(vec![
            "Other".to_string(),
            "hid_dev_vid_0b05&pid_1bed_{abc}".to_string(),
        ])),
        (
            (r"Software\Microsoft\Lighting\Devices\hid_dev_vid_0b05&pid_1bed_{abc}", Some("AmbientLightingEnabled")),
            RegData::Int(1),
        ),
    ];
    assert!(windows_dynamic_lighting_with(reg_tree(entries, calls.clone())));
    let calls = calls.lock().unwrap_or_else(|e| e.into_inner()).clone();
    assert_eq!(calls.len(), 3);

    let calls = Arc::new(Mutex::new(Vec::new()));
    let entries = vec![
        ((LIGHTING_REG_PATH, Some("AmbientLightingEnabled")), RegData::Bool(true)),
        (
            (r"Software\Microsoft\Lighting\Devices", None),
            RegData::Names(vec!["VID_0B05&PID_1BED".to_string()]),
        ),
        (
            (
                r"Software\Microsoft\Lighting\Devices\VID_0B05&PID_1BED",
                Some("AmbientLightingEnabled"),
            ),
            RegData::Bool(true),
        ),
    ];
    assert!(windows_dynamic_lighting_with(reg_tree(entries, calls)));
    let calls = Arc::new(Mutex::new(Vec::new()));
    let entries = vec![((LIGHTING_REG_PATH, Some("AmbientLightingEnabled")), RegData::Int(0))];
    assert!(!windows_dynamic_lighting_with(reg_tree(entries, calls)));
    let calls = Arc::new(Mutex::new(Vec::new()));
    let entries = vec![((LIGHTING_REG_PATH, Some("AmbientLightingEnabled")), RegData::Int(1))];
    assert!(!windows_dynamic_lighting_with(reg_tree(entries, calls)));
    let calls = Arc::new(Mutex::new(Vec::new()));
    let entries = vec![
        ((LIGHTING_REG_PATH, Some("AmbientLightingEnabled")), RegData::Int(1)),
        ((r"Software\Microsoft\Lighting\Devices", None), RegData::Error("registry lỗi".to_string())),
    ];
    assert!(!windows_dynamic_lighting_with(reg_tree(entries, calls)));
}

#[test]
fn dynamic_lighting_khong_co_reader_tren_linux_la_false() {
    if cfg!(not(windows)) {
        assert!(!astryx_device::mb_led::windows_dynamic_lighting());
    }
}

/// Dong ho gia dung lai o lan `sleep` dau (giua identify) de luong khac goi
/// `direct` trong luc identify dang giu `op_lock`.
struct PauseClock {
    entered_tx: Mutex<Option<mpsc::Sender<()>>>,
    release: Mutex<Option<mpsc::Receiver<()>>>,
    paused: AtomicBool,
    now: Mutex<f64>,
}

impl PauseClock {
    fn new() -> (
        PauseClock,
        mpsc::Receiver<()>,
        mpsc::Sender<()>,
    ) {
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        (
            PauseClock {
                entered_tx: Mutex::new(Some(entered_tx)),
                release: Mutex::new(Some(release_rx)),
                paused: AtomicBool::new(false),
                now: Mutex::new(0.0),
            },
            entered_rx,
            release_tx,
        )
    }
}

impl Clock for PauseClock {
    fn monotonic(&self) -> f64 {
        *self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wall(&self) -> f64 {
        self.monotonic()
    }

    fn sleep(&self, seconds: f64) {
        {
            let mut g = self.now.lock().unwrap_or_else(|e| e.into_inner());
            *g += seconds;
        }
        if !self.paused.swap(true, Ordering::SeqCst) {
            let tx = self
                .entered_tx
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            if let Some(tx) = tx {
                let _ = tx.send(());
            }
            let rx = self
                .release
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            if let Some(rx) = rx {
                let _ = rx.recv();
            }
        }
    }
}

fn count_writes(bus: &FakeHidBus) -> usize {
    bus.ops()
        .into_iter()
        .filter(|op| matches!(op, FakeOp::Write { .. }))
        .count()
}

#[test]
fn direct_khong_xen_vao_identify_dang_chay() {
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::MbLed);
    let dev = FakeHidDevice::new(info("p1", 0x1BED, AURA_USAGE_PAGE))
        .with_script(open_script("AULA3-AR36-0106", table_reply(4, 6)));
    let bus = FakeHidBus::with_devices(gate.clone(), vec![dev]);
    let (clock, entered_rx, release_tx) = PauseClock::new();
    let aura = Arc::new(AuraMainboard::new(
        Box::new(bus.clone()),
        gate,
        Arc::new(clock),
        Box::new(|_| {}),
    ));

    let a1 = aura.clone();
    let h1 = thread::spawn(move || a1.identify(0, 2));
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("identify chua vao sleep");

    let before = count_writes(&bus);
    let a2 = aura.clone();
    let h2 = thread::spawn(move || a2.direct(0, &[[1, 2, 3]]));
    thread::sleep(Duration::from_millis(120));
    assert_eq!(
        count_writes(&bus),
        before,
        "direct khong duoc chen goi vao giua identify dang giu op_lock"
    );

    let _ = release_tx.send(());
    h1.join().expect("identify thread").expect("identify ok");
    h2.join().expect("direct thread").expect("direct ok");

    let writes: Vec<Vec<u8>> = bus
        .ops()
        .into_iter()
        .filter_map(|op| match op {
            FakeOp::Write { data, .. } => Some(data),
            _ => None,
        })
        .collect();
    // 6 goi 0x40 cua identify (trang/den x3) roi moi toi goi direct cua luong kia.
    assert_eq!(count_writes(&bus), before + 5 + 1);
    let last = writes.last().expect("co goi cuoi");
    assert_eq!(&last[..8], &[0xEC, 0x40, 0x80, 0, 1, 1, 2, 3]);
    let mid: Vec<&Vec<u8>> = writes[..writes.len() - 1]
        .iter()
        .filter(|w| w.len() > 2 && w[1] == 0x40 && w[2] == 0x80 && w[5] == 1 && w[6] == 2 && w[7] == 3)
        .collect();
    assert!(mid.is_empty(), "goi direct cua luong kia nam giua identify");
}
