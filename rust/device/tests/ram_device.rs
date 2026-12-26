//! Test LED RAM ENE voi fake EneBus + FakeClock.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

use astryx_device::clock::FakeClock;
use astryx_device::io::{Clock, DeviceKind, IoError};
use astryx_device::ram_led::{EneBus, EneDevice, EneDram, RamLedError};
use serde_json::json;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone)]
struct Rule {
    port: i64,
    addr: i64,
    reg: u16,
    skip: u64,
    msg: String,
    seen: u64,
    done: bool,
}

impl Rule {
    fn new(port: i64, addr: i64, reg: u16, skip: u64, msg: &str) -> Rule {
        Rule {
            port,
            addr,
            reg,
            skip,
            msg: msg.to_string(),
            seen: 0,
            done: false,
        }
    }
}

#[derive(Clone)]
struct BusState {
    devices: Vec<EneDevice>,
    detect_error: Option<RamLedError>,
    detect_calls: usize,
    regs: BTreeMap<(i64, i64), BTreeMap<u16, u8>>,
    read_batches: Vec<(i64, i64, Vec<u16>)>,
    write_batches: Vec<(i64, i64, Vec<(u16, u8)>)>,
    read_rules: Vec<Rule>,
    write_rules: Vec<Rule>,
    short_read_by: usize,
}

impl Default for BusState {
    fn default() -> Self {
        BusState {
            devices: Vec::new(),
            detect_error: None,
            detect_calls: 0,
            regs: BTreeMap::new(),
            read_batches: Vec::new(),
            write_batches: Vec::new(),
            read_rules: Vec::new(),
            write_rules: Vec::new(),
            short_read_by: 0,
        }
    }
}

#[derive(Clone)]
struct FakeBus {
    inner: Arc<Mutex<BusState>>,
}

impl FakeBus {
    fn new() -> FakeBus {
        FakeBus {
            inner: Arc::new(Mutex::new(BusState::default())),
        }
    }

    fn state(&self) -> MutexGuard<'_, BusState> {
        lock(&self.inner)
    }

    fn add_device(&self, dev: EneDevice, regs: &[(u16, u8)]) {
        let mut st = self.state();
        let mut map = st.regs.remove(&(dev.bus_port, dev.addr)).unwrap_or_default();
        for &(reg, val) in regs {
            map.insert(reg, val);
        }
        st.regs.insert((dev.bus_port, dev.addr), map);
        st.devices.push(dev);
    }

    fn add_write_rule(&self, rule: Rule) {
        self.state().write_rules.push(rule);
    }

    fn add_read_rule(&self, rule: Rule) {
        self.state().read_rules.push(rule);
    }
}

fn check_rule(rules: &mut [Rule], port: i64, addr: i64, reg: u16) -> Option<String> {
    for r in rules.iter_mut() {
        if r.port == port && r.addr == addr && r.reg == reg {
            if r.seen < r.skip {
                r.seen += 1;
                continue;
            }
            if !r.done {
                r.done = true;
                return Some(r.msg.clone());
            }
        }
    }
    None
}

impl EneBus for FakeBus {
    fn detect(&self) -> Result<Vec<EneDevice>, RamLedError> {
        let mut st = self.state();
        st.detect_calls += 1;
        if let Some(e) = &st.detect_error {
            return Err(e.clone());
        }
        Ok(st.devices.clone())
    }

    fn read_regs(&self, dev: &EneDevice, regs: &[u16]) -> Result<Vec<u8>, RamLedError> {
        let mut st = self.state();
        st.read_batches
            .push((dev.bus_port, dev.addr, regs.to_vec()));
        let mut out = Vec::with_capacity(regs.len());
        for &reg in regs {
            if let Some(msg) = check_rule(&mut st.read_rules, dev.bus_port, dev.addr, reg) {
                return Err(RamLedError::Message(msg));
            }
            let val = st
                .regs
                .get(&(dev.bus_port, dev.addr))
                .and_then(|m| m.get(&reg).copied())
                .unwrap_or(0);
            out.push(val);
        }
        if st.short_read_by > 0 {
            let keep = out.len().saturating_sub(st.short_read_by);
            out.truncate(keep);
        }
        Ok(out)
    }

    fn write_regs(&self, dev: &EneDevice, writes: &[(u16, u8)]) -> Result<(), RamLedError> {
        let mut st = self.state();
        st.write_batches
            .push((dev.bus_port, dev.addr, writes.to_vec()));
        for &(reg, val) in writes {
            if let Some(msg) = check_rule(&mut st.write_rules, dev.bus_port, dev.addr, reg) {
                return Err(RamLedError::Message(msg));
            }
            st.regs
                .entry((dev.bus_port, dev.addr))
                .or_default()
                .insert(reg, val);
        }
        Ok(())
    }
}

fn dev(port: i64, addr: i64, name: &str, leds: i64) -> EneDevice {
    EneDevice {
        bus_port: port,
        addr,
        name: name.to_string(),
        leds,
    }
}

fn new_dram(bus: &FakeBus, clock: Arc<dyn Clock>) -> EneDram {
    EneDram::new(
        Arc::new(bus.clone()),
        clock,
        Box::new(|_: &str| {}),
    )
}

fn fake_clock() -> Arc<dyn Clock> {
    Arc::new(FakeClock::at(0.0))
}

fn reg_of(bus: &FakeBus, port: i64, addr: i64, reg: u16) -> Option<u8> {
    bus.state()
        .regs
        .get(&(port, addr))
        .and_then(|m| m.get(&reg).copied())
}

fn write_batches_of(bus: &FakeBus, addr: i64) -> Vec<Vec<(u16, u8)>> {
    bus.state()
        .write_batches
        .iter()
        .filter(|(_, a, _)| *a == addr)
        .map(|(_, _, w)| w.clone())
        .collect()
}

fn state_string(dram: &EneDram) -> String {
    serde_json::to_string(&dram.read_state().unwrap()).unwrap()
}

// ---------------------------------------------------------------- detect --

#[test]
fn detect_recheck_ten_dia_chi_led_va_leds() {
    let bus = FakeBus::new();
    {
        let mut st = bus.state();
        st.devices = vec![
            dev(0, 0x71, "AUDA0-E6K5-0101", 0),
            dev(0, 0x73, "AUMA0-E6K5-0101", 99),
            dev(0, 0x72, "XXXX-UNKNOWN-00", 8),
            dev(0, 0x51, "AUDA-SPD", 8),
            dev(1, 0x74, "AUDA1-OK-0000", 7),
        ];
    }
    let logs = Arc::new(Mutex::new(Vec::<String>::new()));
    let logs_ref = Arc::clone(&logs);
    let dram = EneDram::new(
        Arc::new(bus.clone()),
        fake_clock(),
        Box::new(move |m: &str| lock(&logs_ref).push(m.to_string())),
    );
    let got = dram.detect().unwrap();
    assert_eq!(
        got,
        vec![
            dev(0, 0x71, "AUDA0-E6K5-0101", 1),
            dev(0, 0x73, "AUMA0-E6K5-0101", 16),
            dev(1, 0x74, "AUDA1-OK-0000", 7),
        ]
    );
    assert_eq!(dram.devices(), got);
    let logs = lock(&logs).join("\n");
    assert!(logs.contains("bỏ qua 0x72"), "logs: {}", logs);
    assert!(logs.contains("bỏ qua 0x51"), "logs: {}", logs);
    assert!(logs.contains("thấy AUDA0-E6K5-0101 tại 0x71 (bus 0, 1 LED)"));
}

#[test]
fn detect_loi_giu_thiet_bi_cu_va_detect_rong() {
    let bus = FakeBus::new();
    let a = dev(0, 0x71, "AUDA0-E6K5-0101", 8);
    let b = dev(0, 0x73, "AUMA0-E6K5-0101", 4);
    bus.add_device(a.clone(), &[]);
    let dram = new_dram(&bus, fake_clock());
    assert_eq!(dram.detect().unwrap(), vec![a.clone()]);
    // Doi danh sach + loi detect: giu nguyen thiet bi cu.
    {
        let mut st = bus.state();
        st.devices = vec![b.clone()];
        st.detect_error = Some(RamLedError::Message("lỗi detect".to_string()));
    }
    let err = dram.detect().unwrap_err();
    assert_eq!(err.message(), "lỗi detect");
    assert_eq!(dram.devices(), vec![a.clone()]);
    // Bo loi, detect rong -> khong con thiet bi.
    {
        let mut st = bus.state();
        st.detect_error = None;
        st.devices.clear();
    }
    assert_eq!(dram.detect().unwrap(), Vec::new());
    assert!(dram.devices().is_empty());
    // _ensure_detected: detect lai (rong) roi bao khong tim thay, khong ghi.
    let err = dram.off().unwrap_err();
    assert_eq!(
        err.message(),
        "Không tìm thấy LED RAM ENE (AUDA/AUMA) trên SMBus."
    );
    assert_eq!(bus.state().detect_calls, 4);
    assert!(bus.state().write_batches.is_empty());
}

// ----------------------------------------------------------------- apply --

#[test]
fn apply_static_hai_thanh_dung_thu_tu_ghi() {
    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 8), &[]);
    bus.add_device(dev(0, 0x73, "AUMA0-E6K5-0101", 4), &[]);
    let dram = new_dram(&bus, fake_clock());
    dram.detect().unwrap();
    dram.apply("static", &json!([200, 100, 50]), 3, 50).unwrap();

    let st = bus.state();
    assert_eq!(st.write_batches.len(), 2);
    let (p0, a0, b0) = &st.write_batches[0];
    assert_eq!((*p0, *a0), (0, 0x71));
    assert_eq!(b0.len(), 3 * 8 + 4);
    for i in 0..8u16 {
        assert_eq!(b0[3 * i as usize], (0x8160 + 3 * i, 100));
        assert_eq!(b0[3 * i as usize + 1], (0x8161 + 3 * i, 25));
        assert_eq!(b0[3 * i as usize + 2], (0x8162 + 3 * i, 50));
    }
    assert_eq!(
        &b0[b0.len() - 4..],
        &[(0x8020, 0), (0x8021, 1), (0x8022, 3), (0x80A0, 1)]
    );
    let (p1, a1, b1) = &st.write_batches[1];
    assert_eq!((*p1, *a1), (0, 0x73));
    assert_eq!(b1.len(), 3 * 4 + 4);
    for i in 0..4u16 {
        assert_eq!(b1[3 * i as usize], (0x8160 + 3 * i, 100));
        assert_eq!(b1[3 * i as usize + 1], (0x8161 + 3 * i, 25));
        assert_eq!(b1[3 * i as usize + 2], (0x8162 + 3 * i, 50));
    }
    assert_eq!(
        &b1[b1.len() - 4..],
        &[(0x8020, 0), (0x8021, 1), (0x8022, 3), (0x80A0, 1)]
    );
}

#[test]
fn apply_du_ma_hieu_ung_va_trim_upper() {
    let cases: [(&str, u8); 6] = [
        ("static", 1),
        ("breathing", 2),
        ("flash", 3),
        ("spectrum", 4),
        ("rainbow", 5),
        ("off", 0),
    ];
    for (eff, code) in cases {
        let bus = FakeBus::new();
        bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 2), &[]);
        let dram = new_dram(&bus, fake_clock());
        dram.detect().unwrap();
        dram.apply(eff, &json!([10, 20, 30]), 2, 100).unwrap();
        assert_eq!(reg_of(&bus, 0, 0x71, 0x8021), Some(code), "eff {}", eff);
        assert_eq!(reg_of(&bus, 0, 0x71, 0x8020), Some(0));
        assert_eq!(reg_of(&bus, 0, 0x71, 0x80A0), Some(1));
    }
    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 2), &[]);
    let dram = new_dram(&bus, fake_clock());
    dram.detect().unwrap();
    dram.apply(" Static ", &json!([10, 20, 30]), 2, 100).unwrap();
    assert_eq!(reg_of(&bus, 0, 0x71, 0x8021), Some(1));
    // Hieu ung khong hop le: bao dung thong diep Python, khong ghi.
    let before = bus.state().write_batches.len();
    let err = dram
        .apply("bogus", &json!([1, 2, 3]), 2, 100)
        .unwrap_err();
    assert_eq!(err.kind(), "EneError");
    assert_eq!(err.message(), "Hiệu ứng LED RAM không hợp lệ: 'bogus'");
    let err = dram.apply("", &json!([1, 2, 3]), 2, 100).unwrap_err();
    assert_eq!(err.message(), "Hiệu ứng LED RAM không hợp lệ: ''");
    assert_eq!(bus.state().write_batches.len(), before);
}

#[test]
fn apply_trung_hoa_mau_va_clamp() {
    let cases: Vec<(serde_json::Value, (u8, u8, u8))> = vec![
        (json!(null), (255, 255, 255)),
        (json!([]), (255, 255, 255)),
        (json!("#ff0000"), (255, 0, 0)),
        (json!([1, 2, 3]), (1, 3, 2)),
        (json!([300, -20, 999]), (255, 255, 0)),
        (json!([[1, 2, 3], [4, 5, 6]]), (1, 3, 2)),
    ];
    for (colors, (r, b, g)) in cases {
        let bus = FakeBus::new();
        bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 2), &[]);
        let dram = new_dram(&bus, fake_clock());
        dram.detect().unwrap();
        dram.apply("static", &colors, 2, 100).unwrap();
        let st = bus.state();
        let w = &st.write_batches[0].2;
        assert_eq!(w[0], (0x8160, r), "colors {}", colors);
        assert_eq!(w[1], (0x8161, b), "colors {}", colors);
        assert_eq!(w[2], (0x8162, g), "colors {}", colors);
    }
    // colors khong phai array/str/number hop le: loi, khong panic, khong ghi.
    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 2), &[]);
    let dram = new_dram(&bus, fake_clock());
    dram.detect().unwrap();
    assert!(dram.apply("static", &json!(5), 2, 100).is_err());
    assert!(bus.state().write_batches.is_empty());

    // Clamp speed/brightness giong _clamp_int.
    let bus = FakeBus::new();
    bus.add_device(
        dev(0, 0x71, "AUDA0-E6K5-0101", 2),
        &[(0x8160, 255), (0x8161, 255), (0x8162, 255)],
    );
    let dram = new_dram(&bus, fake_clock());
    dram.detect().unwrap();
    dram.apply("static", &json!([255, 255, 255]), -5, -3).unwrap();
    let w = bus.state().write_batches[0].2.clone();
    assert_eq!(&w[0..3], &[(0x8160, 0), (0x8161, 0), (0x8162, 0)]);
    assert_eq!(w[w.len() - 4], (0x8020, 0));
    assert_eq!(w[w.len() - 3], (0x8021, 1));
    assert_eq!(w[w.len() - 2], (0x8022, 0));
    assert_eq!(w[w.len() - 1], (0x80A0, 1));
    dram.apply("static", &json!([255, 255, 255]), 99, 250).unwrap();
    let sb = bus.state();
    let last = &sb.write_batches.last().unwrap().2;
    assert_eq!(last[last.len() - 2], (0x8022, 4));
    assert_eq!(last[last.len() - 4], (0x8020, 0));
    // Mau/doc sang 100%: 255*1.0 = 255.
    assert_eq!(&last[0..3], &[(0x8160, 255), (0x8161, 255), (0x8162, 255)]);
}

#[test]
fn apply_khong_thiet_bi_bao_khong_tim_thay() {
    let bus = FakeBus::new();
    let dram = new_dram(&bus, fake_clock());
    let err = dram
        .apply("static", &json!([1, 2, 3]), 2, 100)
        .unwrap_err();
    assert_eq!(
        err.message(),
        "Không tìm thấy LED RAM ENE (AUDA/AUMA) trên SMBus."
    );
    assert_eq!(bus.state().detect_calls, 1);
    assert!(bus.state().write_batches.is_empty());
    assert_eq!(dram.off().unwrap_err().message(),
               "Không tìm thấy LED RAM ENE (AUDA/AUMA) trên SMBus.");
}

#[test]
fn apply_0x75_va_dia_chi_ngoai_khong_bi_ghi() {
    // 0x75 ten la: detect loc ra, apply khong ghi toi.
    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 8), &[]);
    bus.add_device(dev(0, 0x75, "XXXX-UNKNOWN-00", 8), &[]);
    let dram = new_dram(&bus, fake_clock());
    dram.detect().unwrap();
    dram.apply("static", &json!([255, 0, 0]), 2, 100).unwrap();
    assert!(write_batches_of(&bus, 0x75).is_empty());
    assert_eq!(write_batches_of(&bus, 0x71).len(), 1);

    // 0x70/0x72/0x74: Rust tu choi truoc khi gui lenh cho chinh thiet bi do.
    for bad in [0x70i64, 0x72, 0x74] {
        let bus = FakeBus::new();
        bus.add_device(dev(0, bad, "AUDA0-E6K5-0101", 4), &[]);
        bus.add_device(dev(0, 0x71, "AUMA0-E6K5-0101", 4), &[]);
        let dram = new_dram(&bus, fake_clock());
        dram.detect().unwrap();
        // bad dung truoc 0x71 trong danh sach detect.
        let err = dram
            .apply("static", &json!([255, 0, 0]), 2, 100)
            .unwrap_err();
        assert!(err.message().contains(&format!("0x{:02X}", bad)), "{}", err.message());
        assert!(
            bus.state().write_batches.is_empty(),
            "bad=0x{:02X} khong duoc gui lenh ghi nao",
            bad
        );
        // off cung vay.
        assert!(dram.off().is_err());
        assert!(bus.state().write_batches.is_empty());
        // restore cung vay.
        let states = json!([{
            "bus_port": 0, "addr": bad, "mode": 1, "speed": 2,
            "direct": 0, "direction": 0, "colors": [[1, 2, 3]]
        }]);
        assert!(dram.restore(&states).is_err());
        assert!(bus.state().write_batches.is_empty());
    }

    // Tron 0x71 (hop le) truoc 0x72: 0x71 da ghi xong, 0x72 khong bao gio
    // duoc ghi (dung "earlier devices may remain").
    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 4), &[]);
    bus.add_device(dev(0, 0x72, "AUMA0-E6K5-0101", 4), &[]);
    let dram = new_dram(&bus, fake_clock());
    dram.detect().unwrap();
    assert!(dram.apply("static", &json!([255, 0, 0]), 2, 100).is_err());
    let st = bus.state();
    assert_eq!(st.write_batches.len(), 1);
    assert_eq!(st.write_batches[0].1, 0x71);
    drop(st);
    assert!(write_batches_of(&bus, 0x72).is_empty());
}

#[test]
fn apply_loi_giua_chung_truyen_loi_va_dung_ghi() {
    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 8), &[]);
    bus.add_device(dev(0, 0x73, "AUMA0-E6K5-0101", 4), &[]);
    bus.add_write_rule(Rule::new(
        0,
        0x73,
        0x8162,
        0,
        "Ghi thanh ghi 0x8162 tới 0x73 lỗi (-5).",
    ));
    let dram = new_dram(&bus, fake_clock());
    dram.detect().unwrap();
    let err = dram
        .apply("static", &json!([200, 100, 50]), 3, 50)
        .unwrap_err();
    assert_eq!(err.message(), "Ghi thanh ghi 0x8162 tới 0x73 lỗi (-5).");
    assert_eq!(bus.state().write_batches.len(), 2);
    // 0x71 da ghi xong; 0x73 ghi duoc 2 byte dau roi loi.
    assert_eq!(reg_of(&bus, 0, 0x71, 0x8160), Some(100));
    assert_eq!(reg_of(&bus, 0, 0x73, 0x8160), Some(100));
    assert_eq!(reg_of(&bus, 0, 0x73, 0x8161), Some(25));
    assert_eq!(reg_of(&bus, 0, 0x73, 0x8162), None);
    // Cac lenh sau lenh loi khong duoc ap.
    assert_eq!(reg_of(&bus, 0, 0x73, 0x8021), None);
    assert_eq!(reg_of(&bus, 0, 0x73, 0x80A0), None);
}

// ------------------------------------------------------------------- off --

#[test]
fn off_hai_thanh_va_loi_giua() {
    let bus = FakeBus::new();
    bus.add_device(
        dev(0, 0x71, "AUDA0-E6K5-0101", 8),
        &[(0x8021, 5), (0x8020, 1), (0x80A0, 1)],
    );
    bus.add_device(
        dev(0, 0x73, "AUMA0-E6K5-0101", 4),
        &[(0x8021, 2), (0x8020, 1), (0x80A0, 1)],
    );
    let dram = new_dram(&bus, fake_clock());
    dram.detect().unwrap();
    dram.off().unwrap();
    let st = bus.state();
    assert_eq!(st.write_batches.len(), 2);
    assert_eq!(
        st.write_batches[0].2,
        vec![(0x8020, 0), (0x8021, 0), (0x80A0, 1)]
    );
    assert_eq!(
        st.write_batches[1].2,
        vec![(0x8020, 0), (0x8021, 0), (0x80A0, 1)]
    );
    drop(st);
    assert_eq!(reg_of(&bus, 0, 0x71, 0x8021), Some(0));
    assert_eq!(reg_of(&bus, 0, 0x73, 0x8021), Some(0));

    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 8), &[]);
    bus.add_device(dev(0, 0x73, "AUMA0-E6K5-0101", 4), &[]);
    bus.add_write_rule(Rule::new(0, 0x73, 0x8021, 0, "loi off 0x73"));
    let dram = new_dram(&bus, fake_clock());
    dram.detect().unwrap();
    let err = dram.off().unwrap_err();
    assert_eq!(err.message(), "loi off 0x73");
    assert_eq!(reg_of(&bus, 0, 0x73, 0x8020), Some(0));
    assert_eq!(reg_of(&bus, 0, 0x73, 0x8021), None);
}

// -------------------------------------------------------------- read_state --

#[test]
fn read_state_dung_dict_va_thu_tu_doc() {
    let bus = FakeBus::new();
    let regs = [
        (0x8020, 1),
        (0x8021, 5),
        (0x8022, 4),
        (0x8023, 2),
        (0x8160, 10),
        (0x8161, 20),
        (0x8162, 30),
        (0x8163, 40),
        (0x8164, 50),
        (0x8165, 60),
        (0x8100, 70),
        (0x8101, 80),
        (0x8102, 90),
        (0x8103, 100),
        (0x8104, 110),
        (0x8105, 120),
    ];
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 2), &regs);
    let dram = new_dram(&bus, fake_clock());
    dram.detect().unwrap();
    let got = dram.read_state().unwrap();
    let expected = json!([{
        "bus_port": 0,
        "addr": 0x71,
        "name": "AUDA0-E6K5-0101",
        "leds": 2,
        "direct": 1,
        "mode": 5,
        "speed": 4,
        "direction": 2,
        "colors": [[10, 30, 20], [40, 60, 50]],
        "direct_colors": [[70, 90, 80], [100, 120, 110]],
    }]);
    assert_eq!(
        serde_json::to_string(&got).unwrap(),
        serde_json::to_string(&expected).unwrap()
    );
    let st = bus.state();
    assert_eq!(st.read_batches.len(), 2);
    assert_eq!(
        st.read_batches[0].2,
        vec![
            0x8020, 0x8021, 0x8022, 0x8023, 0x8160, 0x8161, 0x8162, 0x8163, 0x8164, 0x8165
        ]
    );
    assert_eq!(
        st.read_batches[1].2,
        vec![0x8100, 0x8101, 0x8102, 0x8103, 0x8104, 0x8105]
    );
}

#[test]
fn read_state_direct0_khong_co_direct_colors() {
    let bus = FakeBus::new();
    bus.add_device(
        dev(0, 0x71, "AUDA0-E6K5-0101", 2),
        &[
            (0x8020, 0),
            (0x8021, 5),
            (0x8022, 4),
            (0x8023, 2),
            (0x8160, 10),
            (0x8161, 20),
            (0x8162, 30),
            (0x8163, 40),
            (0x8164, 50),
            (0x8165, 60),
        ],
    );
    let dram = new_dram(&bus, fake_clock());
    dram.detect().unwrap();
    assert_eq!(
        state_string(&dram),
        r#"[{"bus_port":0,"addr":113,"name":"AUDA0-E6K5-0101","leds":2,"direct":0,"mode":5,"speed":4,"direction":2,"colors":[[10,30,20],[40,60,50]]}]"#
    );
    assert_eq!(bus.state().read_batches.len(), 1);
}

#[test]
fn read_state_loi_doc_va_thieu_du_lieu() {
    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 2), &[]);
    bus.add_read_rule(Rule::new(0, 0x71, 0x8021, 0, "loi doc 0x8021"));
    let dram = new_dram(&bus, fake_clock());
    dram.detect().unwrap();
    let err = dram.read_state().unwrap_err();
    assert_eq!(err.message(), "loi doc 0x8021");
    assert_eq!(bus.state().read_batches.len(), 1);

    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 2), &[]);
    {
        let mut st = bus.state();
        st.short_read_by = 1;
    }
    let dram = new_dram(&bus, fake_clock());
    dram.detect().unwrap();
    assert!(dram.read_state().is_err());
}

// ---------------------------------------------------------------- restore --

fn set_base_state(bus: &FakeBus, port: i64, addr: i64, leds: i64, start: u8) {
    let mut st = bus.state();
    let map = st.regs.entry((port, addr)).or_default();
    map.insert(0x8021, 5);
    map.insert(0x8022, 4);
    map.insert(0x8023, 2);
    map.insert(0x8020, 1);
    map.insert(0x80A0, 1);
    for i in 0..3 * leds as u16 {
        map.insert(0x8160 + i, start.wrapping_add(i as u8));
        map.insert(0x8100 + i, start.wrapping_add(100).wrapping_add(i as u8));
    }
}

#[test]
fn restore_roundtrip_hai_thanh_ke_ca_direct_colors() {
    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 4), &[]);
    bus.add_device(dev(0, 0x73, "AUMA0-E6K5-0101", 2), &[]);
    set_base_state(&bus, 0, 0x71, 4, 10);
    set_base_state(&bus, 0, 0x73, 2, 70);
    let dram = new_dram(&bus, fake_clock());
    dram.detect().unwrap();
    let old = dram.read_state().unwrap();
    dram.off().unwrap();
    assert_eq!(reg_of(&bus, 0, 0x71, 0x8021), Some(0));
    dram.restore(&old).unwrap();
    let now = dram.read_state().unwrap();
    assert_eq!(now, old);
    let st = bus.state();
    assert_eq!(st.write_batches.len(), 4); // off 2 + restore 2
    assert_eq!(st.write_batches[2].1, 0x71);
    assert_eq!(st.write_batches[3].1, 0x73);
    // Restore ghi mau truoc, roi direct/mode/speed/direction/apply.
    let w = &st.write_batches[2].2;
    assert_eq!(&w[w.len() - 5..], &[
        (0x8020, 1), (0x8021, 5), (0x8022, 4), (0x8023, 2), (0x80A0, 1)
    ]);
}

#[test]
fn restore_khop_theo_khoa_roi_moi_addr_duy_nhat() {
    // addr duy nhat nhung bus_port sai -> van khop.
    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 4), &[]);
    bus.add_device(dev(1, 0x73, "AUMA0-E6K5-0101", 4), &[]);
    set_base_state(&bus, 0, 0x71, 4, 10);
    set_base_state(&bus, 1, 0x73, 4, 80);
    let dram = new_dram(&bus, fake_clock());
    dram.detect().unwrap();
    let states = json!([{
        "bus_port": 9, "addr": 0x73, "mode": 1, "speed": 2,
        "direct": 0, "direction": 0, "colors": [[9, 9, 9]]
    }]);
    dram.restore(&states).unwrap();
    let st = bus.state();
    assert_eq!(st.write_batches.len(), 1);
    assert_eq!((st.write_batches[0].0, st.write_batches[0].1), (1, 0x73));
    drop(st);
    assert_eq!(reg_of(&bus, 1, 0x73, 0x8160), Some(9));
    assert_eq!(reg_of(&bus, 1, 0x73, 0x8161), Some(9));
    assert_eq!(reg_of(&bus, 1, 0x73, 0x8162), Some(9));
    assert_eq!(reg_of(&bus, 0, 0x71, 0x8160), Some(10));

    // Khoa (bus_port, addr) trung -> chon dung bus, bus kia khong bi ghi.
    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 4), &[]);
    bus.add_device(dev(1, 0x71, "AUMA0-E6K5-0101", 4), &[]);
    set_base_state(&bus, 0, 0x71, 4, 10);
    set_base_state(&bus, 1, 0x71, 4, 80);
    let dram = new_dram(&bus, fake_clock());
    dram.detect().unwrap();
    let states = json!([{
        "bus_port": 1, "addr": 0x71, "mode": 4, "speed": 1,
        "direct": 0, "direction": 3, "colors": [[8, 8, 8]]
    }]);
    dram.restore(&states).unwrap();
    let st = bus.state();
    assert_eq!(st.write_batches.len(), 1);
    assert_eq!(st.write_batches[0].0, 1);
    drop(st);
    assert_eq!(reg_of(&bus, 1, 0x71, 0x8160), Some(8));
    assert_eq!(reg_of(&bus, 0, 0x71, 0x8160), Some(10));
}

#[test]
fn restore_khong_khop_bao_loi_va_khong_ghi() {
    // Hai thiet bi cung addr khac bus, state bus_port sai -> khong duy nhat.
    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 4), &[]);
    bus.add_device(dev(1, 0x71, "AUMA0-E6K5-0101", 4), &[]);
    set_base_state(&bus, 0, 0x71, 4, 10);
    set_base_state(&bus, 1, 0x71, 4, 80);
    let dram = new_dram(&bus, fake_clock());
    dram.detect().unwrap();
    let states = json!([{
        "bus_port": 9, "addr": 0x71, "mode": 1, "speed": 2,
        "direct": 0, "direction": 0, "colors": [[1, 2, 3]]
    }]);
    let err = dram.restore(&states).unwrap_err();
    assert_eq!(err.message(), "Không tìm thấy LED RAM 0x71 để khôi phục.");
    assert!(bus.state().write_batches.is_empty());

    // Addr khong co.
    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 4), &[]);
    let dram = new_dram(&bus, fake_clock());
    dram.detect().unwrap();
    let states = json!([{
        "bus_port": 0, "addr": 0x75, "mode": 1, "speed": 2,
        "direct": 0, "direction": 0, "colors": [[1, 2, 3]]
    }]);
    let err = dram.restore(&states).unwrap_err();
    assert_eq!(err.message(), "Không tìm thấy LED RAM 0x75 để khôi phục.");
    assert!(bus.state().write_batches.is_empty());
}

#[test]
fn restore_trong_va_khong_phai_array() {
    // Falsy: khong detect, khong ghi.
    for s in [json!([]), json!(null), json!({}), json!("")] {
        let bus = FakeBus::new();
        bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 4), &[]);
        let dram = new_dram(&bus, fake_clock());
        dram.restore(&s).unwrap();
        let st = bus.state();
        assert_eq!(st.detect_calls, 0, "states={}", s);
        assert!(st.write_batches.is_empty());
    }
    // Truthy khong phai array: van _ensure_detected truoc, roi loi Python.
    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 4), &[]);
    let dram = new_dram(&bus, fake_clock());
    let err = dram.restore(&json!("x")).unwrap_err();
    assert_eq!(err.message(), "'str' object has no attribute 'get'");
    assert_eq!(bus.state().detect_calls, 1);
    assert!(bus.state().write_batches.is_empty());

    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 4), &[]);
    let dram = new_dram(&bus, fake_clock());
    let err = dram.restore(&json!(5)).unwrap_err();
    assert_eq!(err.message(), "'int' object is not iterable");

    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 4), &[]);
    let dram = new_dram(&bus, fake_clock());
    let err = dram.restore(&json!({"a": 1})).unwrap_err();
    assert_eq!(err.message(), "'str' object has no attribute 'get'");

    // Khong co thiet bi: loi khong tim thay truoc khi kiem tra kieu.
    let bus = FakeBus::new();
    let dram = new_dram(&bus, fake_clock());
    let err = dram.restore(&json!(5)).unwrap_err();
    assert_eq!(
        err.message(),
        "Không tìm thấy LED RAM ENE (AUDA/AUMA) trên SMBus."
    );
}

#[test]
fn restore_thieu_mode_va_mau_xoay_vong() {
    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 4), &[]);
    set_base_state(&bus, 0, 0x71, 4, 10);
    let dram = new_dram(&bus, fake_clock());
    dram.detect().unwrap();
    let bad = json!([{"bus_port": 0, "addr": 0x71}]);
    assert!(dram.restore(&bad).is_err());
    assert!(bus.state().write_batches.is_empty());

    // colors 1 phan tu cho 4 LED -> lap lai; direct_colors 2 phan tu -> lap.
    let states = json!([{
        "bus_port": 0, "addr": 0x71, "mode": 3, "speed": 4,
        "direct": 1, "direction": 2, "colors": [[10, 20, 30]],
        "direct_colors": [[40, 50, 60], [70, 80, 90]]
    }]);
    dram.restore(&states).unwrap();
    let w = bus.state().write_batches[0].2.clone();
    for i in 0..4usize {
        assert_eq!(w[3 * i], (0x8160 + 3 * i as u16, 10));
        assert_eq!(w[3 * i + 1], (0x8161 + 3 * i as u16, 30));
        assert_eq!(w[3 * i + 2], (0x8162 + 3 * i as u16, 20));
    }
    let dc = &w[12..24];
    assert_eq!(dc[0], (0x8100, 40));
    assert_eq!(dc[1], (0x8101, 60));
    assert_eq!(dc[2], (0x8102, 50));
    assert_eq!(dc[3], (0x8103, 70));
    assert_eq!(dc[4], (0x8104, 90));
    assert_eq!(dc[5], (0x8105, 80));
    assert_eq!(dc[6], (0x8106, 40));
    assert_eq!(dc[9], (0x8109, 70));
}

#[test]
fn restore_loi_giua_chung_dung_lai_thanh_truoc() {
    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 4), &[]);
    bus.add_device(dev(0, 0x73, "AUMA0-E6K5-0101", 4), &[]);
    set_base_state(&bus, 0, 0x71, 4, 10);
    set_base_state(&bus, 0, 0x73, 4, 80);
    bus.add_write_rule(Rule::new(0, 0x73, 0x8021, 0, "loi restore 0x73"));
    let dram = new_dram(&bus, fake_clock());
    dram.detect().unwrap();
    let states = json!([
        {
            "bus_port": 0, "addr": 0x71, "mode": 1, "speed": 2,
            "direct": 0, "direction": 0, "colors": [[1, 2, 3]]
        },
        {
            "bus_port": 0, "addr": 0x73, "mode": 4, "speed": 1,
            "direct": 0, "direction": 0, "colors": [[4, 5, 6]]
        }
    ]);
    let err = dram.restore(&states).unwrap_err();
    assert_eq!(err.message(), "loi restore 0x73");
    let st = bus.state();
    assert_eq!(st.write_batches.len(), 2);
    assert_eq!(st.write_batches[0].1, 0x71);
    assert_eq!(st.write_batches[1].1, 0x73);
    drop(st);
    assert_eq!(reg_of(&bus, 0, 0x71, 0x8021), Some(1));
    assert_eq!(reg_of(&bus, 0, 0x73, 0x8020), Some(0));
    // Loi o 0x8021 (mode) nen mode/speed/direction cu chua bi ghi.
    assert_eq!(reg_of(&bus, 0, 0x73, 0x8021), Some(5));
    assert_eq!(reg_of(&bus, 0, 0x73, 0x8022), Some(4));
    assert_eq!(reg_of(&bus, 0, 0x73, 0x8023), Some(2));
}

// ----------------------------------------------------------- test_pattern --

struct ProbeClock {
    inner: FakeClock,
    bus: FakeBus,
    snapshots: Mutex<Vec<BTreeMap<(i64, i64), BTreeMap<u16, u8>>>>,
}

impl ProbeClock {
    fn new(bus: FakeBus) -> ProbeClock {
        ProbeClock {
            inner: FakeClock::at(0.0),
            bus,
            snapshots: Mutex::new(Vec::new()),
        }
    }

    fn sleeps(&self) -> Vec<f64> {
        self.inner.sleeps()
    }

    fn snapshots(&self) -> Vec<BTreeMap<(i64, i64), BTreeMap<u16, u8>>> {
        lock(&self.snapshots).clone()
    }
}

impl Clock for ProbeClock {
    fn monotonic(&self) -> f64 {
        self.inner.monotonic()
    }

    fn wall(&self) -> f64 {
        self.inner.wall()
    }

    fn sleep(&self, seconds: f64) {
        self.inner.sleep(seconds);
        let snap = self.bus.state().regs.clone();
        lock(&self.snapshots).push(snap);
    }
}

#[test]
fn test_pattern_chay_do_tinh_roi_khoi_phuc_va_sleep() {
    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 8), &[]);
    bus.add_device(dev(0, 0x73, "AUMA0-E6K5-0101", 4), &[]);
    set_base_state(&bus, 0, 0x71, 8, 10);
    set_base_state(&bus, 0, 0x73, 4, 80);
    let clock = Arc::new(ProbeClock::new(bus.clone()));
    let dram = new_dram(&bus, clock.clone() as Arc<dyn Clock>);
    // Trang thai cu truoc khi goi test_pattern.
    dram.detect().unwrap();
    let old = dram.read_state().unwrap();

    let got = dram.test_pattern(3.0).unwrap();
    assert_eq!(got, old);
    assert_eq!(clock.sleeps(), vec![3.0]);
    let snaps = clock.snapshots();
    assert_eq!(snaps.len(), 1);
    let snap = &snaps[0];
    // Trong luc sleep: LED do tinh (mode 1, direct 0, R=255 B=0 G=0).
    for addr in [0x71i64, 0x73] {
        let regs = snap.get(&(0, addr)).unwrap();
        assert_eq!(regs.get(&0x8021).copied(), Some(1));
        assert_eq!(regs.get(&0x8020).copied(), Some(0));
        let leds = if addr == 0x71 { 8 } else { 4 };
        for i in 0..leds as u16 {
            assert_eq!(regs.get(&(0x8160 + 3 * i)).copied(), Some(255));
            assert_eq!(regs.get(&(0x8161 + 3 * i)).copied(), Some(0));
            assert_eq!(regs.get(&(0x8162 + 3 * i)).copied(), Some(0));
        }
    }
    // Cuoi cung: khoi phuc dung trang thai cu.
    assert_eq!(dram.read_state().unwrap(), old);
}

#[test]
fn test_pattern_seconds_am_va_nan_thanh_0() {
    for secs in [-5.0, f64::NAN] {
        let bus = FakeBus::new();
        bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 4), &[]);
        set_base_state(&bus, 0, 0x71, 4, 10);
        let clock = Arc::new(FakeClock::at(0.0));
        let dram = new_dram(&bus, clock.clone() as Arc<dyn Clock>);
        dram.test_pattern(secs).unwrap();
        assert_eq!(clock.sleeps(), vec![0.0], "secs={}", secs);
    }
}

#[test]
fn test_pattern_khong_thiet_bi_loi() {
    let bus = FakeBus::new();
    let clock = Arc::new(FakeClock::at(0.0));
    let dram = new_dram(&bus, clock.clone() as Arc<dyn Clock>);
    let err = dram.test_pattern(3.0).unwrap_err();
    assert_eq!(
        err.message(),
        "Không tìm thấy LED RAM ENE (AUDA/AUMA) trên SMBus."
    );
    assert!(clock.sleeps().is_empty());
    assert!(bus.state().write_batches.is_empty());
}

#[test]
fn test_pattern_apply_loi_van_khoi_phuc_khong_sleep() {
    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 4), &[]);
    set_base_state(&bus, 0, 0x71, 4, 10);
    bus.add_write_rule(Rule::new(0, 0x71, 0x8161, 0, "loi ap dung"));
    let clock = Arc::new(FakeClock::at(0.0));
    let dram = new_dram(&bus, clock.clone() as Arc<dyn Clock>);
    dram.detect().unwrap();
    let old = dram.read_state().unwrap();
    let err = dram.test_pattern(3.0).unwrap_err();
    assert_eq!(err.message(), "loi ap dung");
    assert!(clock.sleeps().is_empty());
    // apply da ghi 0x8160=255 roi loi; restore phai tra lai mau cu.
    assert_eq!(reg_of(&bus, 0, 0x71, 0x8160), Some(10));
    assert_eq!(dram.read_state().unwrap(), old);
}

#[test]
fn test_pattern_loi_khoi_phuc_ghi_de_loi_ap_dung() {
    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 4), &[]);
    set_base_state(&bus, 0, 0x71, 4, 10);
    bus.add_write_rule(Rule::new(0, 0x71, 0x8023, 0, "loi khoi phuc"));
    let clock = Arc::new(FakeClock::at(0.0));
    let dram = new_dram(&bus, clock.clone() as Arc<dyn Clock>);
    let err = dram.test_pattern(3.0).unwrap_err();
    assert_eq!(err.message(), "loi khoi phuc");
    assert_eq!(clock.sleeps(), vec![3.0]);

    // Ca apply va restore deu loi: restore thang.
    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 4), &[]);
    set_base_state(&bus, 0, 0x71, 4, 10);
    bus.add_write_rule(Rule::new(0, 0x71, 0x8160, 0, "loi ap dung"));
    bus.add_write_rule(Rule::new(0, 0x71, 0x8023, 0, "loi khoi phuc"));
    let clock = Arc::new(FakeClock::at(0.0));
    let dram = new_dram(&bus, clock.clone() as Arc<dyn Clock>);
    let err = dram.test_pattern(3.0).unwrap_err();
    assert_eq!(err.message(), "loi khoi phuc");
    assert!(clock.sleeps().is_empty());
}

#[test]
fn test_pattern_loi_doc_trang_thai_va_detect() {
    let bus = FakeBus::new();
    bus.add_device(dev(0, 0x71, "AUDA0-E6K5-0101", 4), &[]);
    bus.add_read_rule(Rule::new(0, 0x71, 0x8021, 0, "loi doc state"));
    let clock = Arc::new(FakeClock::at(0.0));
    let dram = new_dram(&bus, clock.clone() as Arc<dyn Clock>);
    let err = dram.test_pattern(3.0).unwrap_err();
    assert_eq!(err.message(), "loi doc state");
    assert!(clock.sleeps().is_empty());
    assert!(bus.state().write_batches.is_empty());

    let bus = FakeBus::new();
    {
        let mut st = bus.state();
        st.detect_error = Some(RamLedError::Message("loi detect".to_string()));
    }
    let clock = Arc::new(FakeClock::at(0.0));
    let dram = new_dram(&bus, clock.clone() as Arc<dyn Clock>);
    assert_eq!(dram.test_pattern(3.0).unwrap_err().message(), "loi detect");
    assert!(clock.sleeps().is_empty());
}

// ------------------------------------------------------------------- loi --

#[test]
fn loi_kind_message_display_va_from_io() {
    let e = RamLedError::Message("x".to_string());
    assert_eq!(e.kind(), "EneError");
    assert_eq!(e.message(), "x");
    assert_eq!(e.to_string(), "x");

    let w = RamLedError::WriteLocked(DeviceKind::RamLed);
    assert_eq!(w.kind(), "WriteLocked");
    assert!(w.message().contains("ram-led"));
    assert_eq!(w.to_string(), w.message());

    let io = RamLedError::from(IoError::Timeout);
    assert_eq!(io.kind(), "IoError");
    assert_eq!(io.message(), IoError::Timeout.to_string());
    assert_eq!(
        RamLedError::from(IoError::WriteLocked(DeviceKind::RamLed)),
        RamLedError::WriteLocked(DeviceKind::RamLed)
    );
    assert_eq!(
        RamLedError::from(IoError::Gone("mat".to_string())),
        RamLedError::Io(IoError::Gone("mat".to_string()))
    );
}
