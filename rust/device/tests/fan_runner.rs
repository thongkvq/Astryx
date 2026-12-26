//! Kiem tra FanRunner: mo/dong, retry, fixed/curve/BIOS, nuoc, period, identify,
//! redetect, stop + tra BIOS.

use std::collections::{BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use astryx_device::clock::FakeClock;
use astryx_device::fan::{FanChannel, FanController, FanError, FanHardware, FanRunner};
use serde_json::{json, Value};

const WRITE_ERR: &str = "Lỗi ghi quạt giả lập.";

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone)]
struct Chan {
    idx: i64,
    name: String,
    rpm: f64,
    pwm: f64,
    has_ctrl: bool,
    mode: String,
}

#[derive(Clone, Debug, PartialEq)]
enum W {
    Pwm(i64, f64),
    Bios(i64),
}

struct HwInner {
    open: bool,
    chans: Vec<Chan>,
    touched: BTreeSet<i64>,
    writes: Vec<W>,
    open_failures: VecDeque<String>,
    attempts: usize,
    fail_writes: BTreeSet<usize>,
    open_reprobes: Vec<bool>,
}

struct FakeHw {
    inner: Mutex<HwInner>,
}

impl FakeHw {
    fn new(chans: Vec<Chan>) -> Arc<FakeHw> {
        Arc::new(FakeHw {
            inner: Mutex::new(HwInner {
                open: false,
                chans,
                touched: BTreeSet::new(),
                writes: Vec::new(),
                open_failures: VecDeque::new(),
                attempts: 0,
                fail_writes: BTreeSet::new(),
                open_reprobes: Vec::new(),
            }),
        })
    }

    fn writes(&self) -> Vec<W> {
        lock(&self.inner).writes.clone()
    }

    fn push_open_fail(&self, msg: &str) {
        lock(&self.inner).open_failures.push_back(msg.to_string());
    }

    fn fail_first_writes(&self, n: usize) {
        let mut g = lock(&self.inner);
        for i in 0..n {
            g.fail_writes.insert(i);
        }
    }

    fn set_open(&self, open: bool) {
        let mut g = lock(&self.inner);
        g.open = open;
        if !open {
            g.touched.clear();
        }
    }
}

impl FanHardware for FakeHw {
    fn open(&self, reprobe: bool) -> Result<(String, usize), FanError> {
        let mut g = lock(&self.inner);
        g.open_reprobes.push(reprobe);
        if let Some(msg) = g.open_failures.pop_front() {
            if msg == "__none__" {
                g.open = false;
                return Err(FanError::Message(
                    "Không tìm thấy bộ điều khiển quạt trên mainboard.".to_string(),
                ));
            }
            return Err(FanError::Message(msg));
        }
        g.open = true;
        Ok(("NCT6701D".to_string(), g.chans.len()))
    }

    fn snapshot(&self) -> Result<Vec<FanChannel>, FanError> {
        let g = lock(&self.inner);
        if !g.open {
            return Ok(Vec::new());
        }
        Ok(g.chans
            .iter()
            .map(|c| FanChannel {
                id: c.idx.to_string(),
                idx: c.idx,
                hw_name: c.name.clone(),
                rpm: c.rpm,
                pwm: c.pwm,
                ctrl_mode: c.mode.clone(),
                has_ctrl: c.has_ctrl,
            })
            .collect())
    }

    fn set_pwm(&self, idx: i64, pct: f64) -> Result<bool, FanError> {
        let mut g = lock(&self.inner);
        let Some(pos) = g.chans.iter().position(|c| c.idx == idx && c.has_ctrl) else {
            return Ok(false);
        };
        let attempt = g.attempts;
        g.attempts += 1;
        if g.fail_writes.contains(&attempt) {
            return Err(FanError::Message(WRITE_ERR.to_string()));
        }
        g.chans[pos].pwm = pct;
        g.touched.insert(idx);
        g.writes.push(W::Pwm(idx, pct));
        Ok(true)
    }

    fn set_bios(&self, idx: i64) -> Result<bool, FanError> {
        let mut g = lock(&self.inner);
        let Some(pos) = g.chans.iter().position(|c| c.idx == idx && c.has_ctrl) else {
            return Ok(false);
        };
        let attempt = g.attempts;
        g.attempts += 1;
        if g.fail_writes.contains(&attempt) {
            return Err(FanError::Message(WRITE_ERR.to_string()));
        }
        g.chans[pos].mode = "Default".to_string();
        g.touched.remove(&idx);
        g.writes.push(W::Bios(idx));
        Ok(true)
    }

    fn restore_all_bios(&self, only_touched: bool) -> Result<(), FanError> {
        let mut g = lock(&self.inner);
        if !g.open {
            return Ok(());
        }
        let targets: Vec<i64> = if only_touched {
            g.touched.iter().copied().collect()
        } else {
            g.chans
                .iter()
                .filter(|c| c.has_ctrl)
                .map(|c| c.idx)
                .collect()
        };
        for idx in targets {
            let attempt = g.attempts;
            g.attempts += 1;
            if g.fail_writes.contains(&attempt) {
                continue;
            }
            if let Some(pos) = g.chans.iter().position(|c| c.idx == idx && c.has_ctrl) {
                g.chans[pos].mode = "Default".to_string();
                g.writes.push(W::Bios(idx));
            }
        }
        g.touched.clear();
        Ok(())
    }

    fn close(&self, restore_bios: bool) -> Result<(), FanError> {
        let mut g = lock(&self.inner);
        if restore_bios && g.open && !g.touched.is_empty() {
            let targets: Vec<i64> = g.touched.iter().copied().collect();
            for idx in targets {
                let attempt = g.attempts;
                g.attempts += 1;
                if g.fail_writes.contains(&attempt) {
                    continue;
                }
                if let Some(pos) = g.chans.iter().position(|c| c.idx == idx && c.has_ctrl) {
                    g.chans[pos].mode = "Default".to_string();
                    g.writes.push(W::Bios(idx));
                }
            }
            g.touched.clear();
        }
        g.open = false;
        Ok(())
    }

    fn is_open(&self) -> bool {
        lock(&self.inner).open
    }
}

fn chans(n: usize) -> Vec<Chan> {
    (0..n)
        .map(|i| Chan {
            idx: i as i64,
            name: format!("FAN{i}"),
            rpm: 800.0 + i as f64 * 100.0,
            pwm: 30.0,
            has_ctrl: true,
            mode: "Software".to_string(),
        })
        .collect()
}

struct CfgState {
    cfg: Value,
    temps: Value,
    alarm: bool,
}

fn fixed(v: i64, pump: bool, min_pct: i64) -> Value {
    json!({"mode":"fixed","fixed":v,"pump":pump,"min_pct":min_pct})
}

fn curve(source: &str, pump: bool, min_pct: i64) -> Value {
    json!({
        "mode":"curve","source":source,
        "points":[[35,30],[50,45],[70,72],[85,100]],
        "hyst":3.0,"pump":pump,"min_pct":min_pct
    })
}

fn config(entries: Vec<Value>) -> Value {
    let mut ch = serde_json::Map::new();
    for (i, v) in entries.into_iter().enumerate() {
        ch.insert(i.to_string(), v);
    }
    json!({"sel":"0","channels": ch})
}

struct Rig {
    hw: Arc<FakeHw>,
    clock: Arc<FakeClock>,
    state: Arc<Mutex<CfgState>>,
    logs: Arc<Mutex<Vec<String>>>,
    runner: FanRunner,
    rx: Option<mpsc::Receiver<()>>,
}

fn rig(hw: Arc<FakeHw>, cfg: Value, temps: Value, alarm: bool) -> Rig {
    let clock = Arc::new(FakeClock::new(0.0, 1000.0));
    let state = Arc::new(Mutex::new(CfgState { cfg, temps, alarm }));
    let logs = Arc::new(Mutex::new(Vec::<String>::new()));
    let ctrl_arc = Arc::new(FanController::new(hw.clone(), Box::new(|_| {})));
    let st_cfg = state.clone();
    let st_temps = state.clone();
    let st_alarm = state.clone();
    let logs_cb = logs.clone();
    let (tx, rx) = mpsc::channel::<()>();
    let tx = Arc::new(Mutex::new(tx));
    let runner = FanRunner::new(
        ctrl_arc,
        Box::new(move || lock(&st_cfg).cfg.clone()),
        Box::new(move || lock(&st_temps).temps.clone()),
        Box::new(move |s| lock(&logs_cb).push(s.to_string())),
        clock.clone(),
        Some(Box::new(move |_s, _t, _tg| {
            if let Ok(g) = tx.lock() {
                let _ = g.send(());
            }
        })),
        Some(Box::new(move || lock(&st_alarm).alarm)),
    );
    Rig {
        hw,
        clock,
        state,
        logs,
        runner,
        rx: Some(rx),
    }
}

impl Rig {
    fn logs(&self) -> Vec<String> {
        lock(&self.logs).clone()
    }

    fn set_temps(&self, temps: Value) {
        lock(&self.state).temps = temps;
    }

    fn set_cfg(&self, cfg: Value) {
        lock(&self.state).cfg = cfg;
    }

    fn set_alarm(&self, alarm: bool) {
        lock(&self.state).alarm = alarm;
    }

    fn run(&self, n: usize) {
        let stop = AtomicBool::new(false);
        for _ in 0..n {
            self.runner.step(&stop);
        }
    }
}

#[test]
fn mo_log_1_5_retry_4s_va_reprobe() {
    let hw = FakeHw::new(chans(2));
    for _ in 0..6 {
        hw.push_open_fail("LHM chưa sẵn sàng");
    }
    let r = rig(hw.clone(), config(vec![fixed(55, false, 30)]), json!({}), false);
    let stop = AtomicBool::new(false);
    for i in 1..=6 {
        assert_eq!(r.runner.step(&stop), Some(4.0), "lan {i}");
    }
    let logs = r.logs();
    assert_eq!(logs.len(), 2, "chi log o lan 1,5: {logs:?}");
    assert!(logs[0].contains("Fan main chưa sẵn sàng"));
    assert_eq!(r.hw.writes(), Vec::<W>::new());
    let w = r.runner.step(&stop).unwrap();
    assert!((w - 1.5).abs() < 1e-9);
    assert!(r.logs()[2].starts_with("Fan main OK: NCT6701D (2 kênh PWM)."));
    assert_eq!(r.hw.writes(), vec![W::Pwm(0, 55.0)]);
    let reprobes = lock(&r.hw.inner).open_reprobes.clone();
    assert_eq!(reprobes, vec![false, true, true, true, true, true, true]);
}

#[test]
fn mo_that_bai_vinh_vien_tra_none() {
    for msg in [
        "Chưa có thư viện LHM",
        "Cần quyền Administrator để mở SuperIO",
    ] {
        let hw = FakeHw::new(chans(2));
        hw.push_open_fail(msg);
        let r = rig(hw, config(vec![fixed(50, false, 30)]), json!({}), false);
        let stop = AtomicBool::new(false);
        assert_eq!(r.runner.step(&stop), None);
        assert!(r.logs()[0].contains(msg));
        assert!(r.logs().len() == 1);
    }
}

#[test]
fn fixed_curve_bios_va_periodic_30s() {
    let hw = FakeHw::new(chans(3));
    let cfg = config(vec![
        fixed(55, false, 30),
        curve("cpu", false, 30),
        json!({"mode": "bios"}),
    ]);
    let r = rig(hw.clone(), cfg, json!({"cpu": 60.0}), false);
    r.run(1);
    assert_eq!(
        r.hw.writes(),
        vec![W::Pwm(0, 55.0), W::Pwm(1, 58.0)]
    );
    r.run(1);
    assert_eq!(r.hw.writes().len(), 2, "khong ghi lai khi khong doi");
    r.clock.advance(10.0);
    r.run(1);
    assert_eq!(r.hw.writes().len(), 2, "10s chua periodic");
    r.clock.advance(21.0);
    r.run(1);
    assert_eq!(
        r.hw.writes(),
        vec![
            W::Pwm(0, 55.0),
            W::Pwm(1, 58.0),
            W::Pwm(0, 55.0),
            W::Pwm(1, 58.0)
        ],
        "qua 30s ghi lai ca kenh"
    );
    // bios channel khong bi ghi; kenh da BIOS trong cfg khong co trong writes
    assert!(r.hw.writes().iter().all(|w| !matches!(w, W::Pwm(2, _) | W::Bios(2))));
}

#[test]
fn chuyen_bios_tra_default_va_xoa_last_sent() {
    let hw = FakeHw::new(chans(2));
    let r = rig(hw.clone(), config(vec![fixed(50, false, 30)]), json!({}), false);
    r.run(1); // mo + ghi kenh 0
    assert_eq!(r.hw.writes(), vec![W::Pwm(0, 50.0)]);
    r.set_cfg(config(vec![json!({"mode": "bios"})]));
    r.run(1); // kenh 0 tu fixed -> bios, co last_sent => set_bios
    assert_eq!(r.hw.writes(), vec![W::Pwm(0, 50.0), W::Bios(0)]);
    r.run(1); // khong con gi
    assert_eq!(r.hw.writes().len(), 2);
}

#[test]
fn thieu_nhiet_va_canh_bao_nuoc() {
    let hw = FakeHw::new(chans(2));
    let cfg = config(vec![
        curve("water", false, 40),
        fixed(45, false, 30),
    ]);
    let r = rig(hw.clone(), cfg, json!({}), false);
    r.run(1);
    assert!(r
        .logs()
        .iter()
        .any(|l| l.contains("chưa có nhiệt độ nước")));
    // curve thieu nguon: target = max(floor,50), kenh fixed 45
    assert_eq!(r.hw.writes(), vec![W::Pwm(0, 50.0), W::Pwm(1, 45.0)]);
    r.set_temps(json!({"water": 50.0}));
    r.run(1);
    assert!(r.logs().iter().any(|l| l.contains("đã có lại nhiệt độ nước")));
    let last = r.hw.writes().len();
    r.set_alarm(true);
    r.run(1);
    assert_eq!(r.hw.writes().last(), Some(&W::Pwm(0, 100.0)));
    assert!(r.hw.writes().len() > last);
    r.set_alarm(false);
    r.run(1);
    assert_ne!(r.hw.writes().last(), Some(&W::Pwm(0, 100.0)));
    r.set_temps(json!({}));
    r.run(1);
    assert!(r.logs().iter().any(|l| l.contains("mất nhiệt độ nước")));
}

#[test]
fn sanit_curve_va_pump_floor() {
    let hw = FakeHw::new(chans(2));
    let cfg = config(vec![
        fixed(10, true, 30),
        curve("cpu", true, 40),
    ]);
    let r = rig(hw.clone(), cfg, json!({"cpu": 20.0}), false);
    r.run(1);
    // fixed 10 bi san 30; curve tai 20 -> diem dau 30 nhung san 40
    assert_eq!(r.hw.writes(), vec![W::Pwm(0, 30.0), W::Pwm(1, 40.0)]);
}

#[test]
fn apply_now_va_force_ghi_lai() {
    let hw = FakeHw::new(chans(2));
    let r = rig(
        hw.clone(),
        config(vec![fixed(50, false, 30), fixed(60, false, 30)]),
        json!({}),
        false,
    );
    r.run(1);
    assert_eq!(r.hw.writes().len(), 2);
    r.runner.apply_now();
    r.run(1);
    assert_eq!(r.hw.writes().len(), 4);
}

#[test]
fn loi_ghi_log_lan_1_10_roi_hoi_phuc() {
    let hw = FakeHw::new(chans(2));
    hw.fail_first_writes(10);
    let r = rig(
        hw.clone(),
        config(vec![fixed(55, false, 30), fixed(65, false, 30)]),
        json!({}),
        false,
    );
    r.run(11);
    let logs = r.logs();
    assert_eq!(logs.len(), 3, "{logs:?}");
    assert!(logs[0].starts_with("Fan main OK:"));
    assert!(logs[1].starts_with("Fan main lỗi vòng lặp:"));
    assert!(logs[2].starts_with("Fan main lỗi vòng lặp:"));
    assert_eq!(r.hw.writes(), vec![W::Pwm(0, 55.0), W::Pwm(1, 65.0)]);
}

#[test]
fn identify_fixed_bios_va_curve() {
    let hw = FakeHw::new(chans(3));
    let cfg = config(vec![
        fixed(50, false, 30),
        json!({"mode": "bios"}),
        curve("cpu", false, 30),
    ]);
    let r = rig(hw.clone(), cfg, json!({"cpu": 60.0}), false);
    r.run(1); // writes 50, 58 (idx0, idx2)
    let base = r.hw.writes();
    r.runner.identify(0, 60, 0.45);
    // cur_pwm 50 -> round(75)=75 -> max(60,75)=75; ngu 0.15 theo dong ho gia
    assert_eq!(r.clock.sleeps(), vec![0.15, 0.15, 0.15, 0.15]);
    assert!(r
        .logs()
        .last()
        .unwrap_or(&String::new())
        .contains("Fan #1 ở 75% trong 0.45s..."));
    assert_eq!(r.hw.writes().last(), Some(&W::Pwm(0, 75.0)));
    let after_id = r.hw.writes().len();
    assert!(after_id > base.len());
    r.run(1); // apply_now => ghi lai 50/58
    assert_eq!(r.hw.writes().last(), Some(&W::Pwm(2, 58.0)));

    // bios: idx1 pwm snapshot ban dau 30 -> test_pct max(70,55)=70, sau do tra BIOS
    r.runner.identify(1, 70, 0.3);
    let ws = r.hw.writes();
    assert!(ws.contains(&W::Pwm(1, 70.0)));
    assert_eq!(ws.last(), Some(&W::Bios(1)));
    assert_eq!(r.clock.sleeps().len(), 6);

    // curve idx2: cur_pwm 58 -> round(83)=83, pct=90 -> max(90,83)=90
    r.runner.identify(2, 90, 0.15);
    let ws = r.hw.writes();
    assert!(ws.contains(&W::Pwm(2, 90.0)));
    assert_eq!(ws.last(), Some(&W::Pwm(2, 90.0)));
    assert_eq!(r.clock.sleeps().len(), 7);
    r.run(1);
    assert_eq!(r.hw.writes().last(), Some(&W::Pwm(2, 58.0)));
}

#[test]
fn restore_all_bios_runner_log_va_ghi_lai() {
    let hw = FakeHw::new(chans(2));
    let r = rig(
        hw.clone(),
        config(vec![fixed(50, false, 30), fixed(60, false, 30)]),
        json!({}),
        false,
    );
    r.run(1);
    assert_eq!(r.hw.writes(), vec![W::Pwm(0, 50.0), W::Pwm(1, 60.0)]);
    r.runner.restore_all_bios();
    assert!(r
        .logs()
        .last()
        .unwrap_or(&String::new())
        .contains("đã trả tất cả kênh về mặc định BIOS"));
    assert_eq!(
        r.hw.writes(),
        vec![
            W::Pwm(0, 50.0),
            W::Pwm(1, 60.0),
            W::Bios(0),
            W::Bios(1)
        ]
    );
    r.run(1);
    assert_eq!(r.hw.writes().len(), 6, "last_sent bi xoa nen ghi lai");
}

#[test]
fn stop_khong_tra_va_co_tra_bios() {
    let hw = FakeHw::new(chans(2));
    let r = rig(
        hw.clone(),
        config(vec![fixed(50, false, 30), fixed(60, false, 30)]),
        json!({}),
        false,
    );
    r.run(1);
    r.runner.stop(false);
    assert_eq!(r.hw.writes(), vec![W::Pwm(0, 50.0), W::Pwm(1, 60.0)]);
    assert!(!r.runner.running());

    let hw2 = FakeHw::new(chans(2));
    let r2 = rig(
        hw2.clone(),
        config(vec![fixed(50, false, 30), fixed(60, false, 30)]),
        json!({}),
        false,
    );
    r2.run(1);
    r2.runner.stop(true);
    assert_eq!(
        hw2.writes(),
        vec![
            W::Pwm(0, 50.0),
            W::Pwm(1, 60.0),
            W::Bios(0),
            W::Bios(1)
        ]
    );
    assert!(!r2.runner.running());
}

#[test]
fn start_chay_vong_that_va_stop_duoc() {
    let hw = FakeHw::new(chans(2));
    let r = rig(
        hw.clone(),
        config(vec![fixed(50, false, 30), fixed(60, false, 30)]),
        json!({}),
        false,
    );
    r.runner.set_stop_timeout(0.5);
    r.runner.start();
    assert!(r.runner.running());
    assert!(r.rx.as_ref().is_some());
    // doi mot nhip cho vong chay
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while r.hw.writes().len() < 2 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(r.hw.writes(), vec![W::Pwm(0, 50.0), W::Pwm(1, 60.0)]);
    r.runner.stop(false);
    assert!(!r.runner.running());
    // khong co them write sau stop(false)
    assert_eq!(r.hw.writes().len(), 2);
}

#[test]
fn redetect_thanh_cong_tu_start_va_that_bai_giu_mo() {
    let hw = FakeHw::new(chans(2));
    let r = rig(
        hw.clone(),
        config(vec![fixed(60, false, 30), fixed(75, false, 30)]),
        json!({}),
        false,
    );
    r.run(1);
    assert_eq!(r.hw.writes().len(), 2);
    r.clock.advance(5.0);
    r.runner.set_stop_timeout(1.0);
    if let Some(rx) = &r.rx {
        while rx.try_recv().is_ok() {}
    }
    let (nm, cnt) = r.runner.redetect().unwrap();
    assert_eq!((nm.as_str(), cnt), ("NCT6701D", 2));
    // redetect start thread that, on_sample bao mot vong
    let rx = r.rx.as_ref().unwrap();
    rx.recv_timeout(Duration::from_secs(5))
        .expect("redetect phai chay mot vong");
    assert_eq!(r.hw.writes().len(), 4);
    r.runner.stop(false);
    assert!(!r.runner.running());

    // that bai do loi mo: giu ket noi cu, khong start
    let hw2 = FakeHw::new(chans(2));
    let r2 = rig(
        hw2.clone(),
        config(vec![fixed(60, false, 30)]),
        json!({}),
        false,
    );
    r2.run(1);
    r2.hw.push_open_fail("LHM chưa sẵn sàng");
    let e = r2.runner.redetect().unwrap_err();
    assert_eq!(e.message(), "LHM chưa sẵn sàng");
    assert!(r2.logs().last().unwrap().contains("lỗi dò phần cứng"));
    assert!(!r2.runner.running());
    r2.runner.stop(false);
}

#[test]
fn helper_restart_mo_lai_va_force_ghi_lai() {
    let hw = FakeHw::new(chans(2));
    let r = rig(
        hw.clone(),
        config(vec![fixed(55, false, 30), fixed(65, false, 30)]),
        json!({}),
        false,
    );
    r.run(1);
    assert_eq!(r.hw.writes().len(), 2);
    hw.set_open(false); // helper restart
    r.run(1);
    let logs = r.logs();
    assert!(logs.last().unwrap().starts_with("Fan main OK:"));
    assert_eq!(r.hw.writes().len(), 4, "mo lai phai force ghi lai");
    let reprobes = lock(&r.hw.inner).open_reprobes.clone();
    assert_eq!(reprobes, vec![false, false], "mo lai sau restart: tries=1");
}

#[test]
fn step_khi_stop_true_tra_none() {
    let hw = FakeHw::new(chans(1));
    let r = rig(hw.clone(), config(vec![fixed(50, false, 30)]), json!({}), false);
    let stop = AtomicBool::new(true);
    assert_eq!(r.runner.step(&stop), None);
    assert!(r.hw.writes().is_empty());
    stop.store(false, Ordering::SeqCst);
    assert!(r.runner.step(&stop).is_some());
}

#[test]
fn doc_trang_thai_va_stop_khong_cho_het_nhip_ngu() {
    let hw = FakeHw::new(chans(2));
    let r = rig(
        hw.clone(),
        config(vec![fixed(50, false, 30), fixed(60, false, 30)]),
        json!({}),
        false,
    );
    // de nguyen timeout 3s: stop phai thoat vi vong lap bao xong, khong cho het timeout.
    r.runner.set_stop_timeout(3.0);
    r.runner.start();
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while r.hw.writes().len() < 2 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(r.hw.writes().len(), 2);
    // vong lap dang o nhip ngu 1.5s (thoi gian that)
    std::thread::sleep(Duration::from_millis(50));
    let t_read = std::time::Instant::now();
    assert!(r.runner.running());
    let snap = r.runner.last_snapshot();
    assert_eq!(snap.len(), 2);
    assert!(
        t_read.elapsed() < Duration::from_millis(500),
        "doc trang thai cho {:.3}s",
        t_read.elapsed().as_secs_f64()
    );
    let t_stop = std::time::Instant::now();
    r.runner.stop(false);
    let dt = t_stop.elapsed();
    assert!(
        dt < Duration::from_secs(1),
        "stop() cho {:.3}s, khong duoc cho het nhip ngu",
        dt.as_secs_f64()
    );
    assert!(!r.runner.running());
    assert_eq!(r.hw.writes().len(), 2, "stop(false) khong goi BIOS");
}
