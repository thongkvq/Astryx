//! Test runner chay luong that va khoa chuoi lenh giua hai luong (task 47).

use std::sync::{Arc, Barrier, Mutex};
use std::thread;
use std::time::Duration;

use astryx_device::clock::FakeClock;
use astryx_device::fake::{FakeHidBus, FakeHidDevice, FakeReply, FakeScript};
use astryx_device::io::{DeviceKind, HidInfo, WriteGate};
use astryx_device::mb_led::{AuraMainboard, MbTempRunner, AuraError};
use serde_json::{json, Value};

fn info(path: &str) -> HidInfo {
    HidInfo {
        path: path.to_string(),
        vid: 0x0B05,
        pid: 0x1BED,
        interface_number: 2,
        usage_page: 0xFF72,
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

fn script(fw: &str, n_argb: u8, mb_leds: u8) -> FakeScript {
    let mut s = FakeScript::new();
    s.on_write(&[0xEC, 0x82], FakeReply::ok(fw_reply(fw)))
        .on_write(&[0xEC, 0xB0], FakeReply::ok(table_reply(n_argb, mb_leds)));
    s
}

fn build(
    fw: &str,
    n_argb: u8,
    mb_leds: u8,
) -> (FakeHidBus, Arc<AuraMainboard>, Arc<FakeClock>) {
    let gate = WriteGate::closed();
    gate.allow(DeviceKind::MbLed);
    let dev = FakeHidDevice::new(info("p1")).with_script(script(fw, n_argb, mb_leds));
    let bus = FakeHidBus::with_devices(gate.clone(), vec![dev]);
    let clock = Arc::new(FakeClock::at(0.0));
    let aura = Arc::new(AuraMainboard::new(
        Box::new(bus.clone()),
        gate,
        clock.clone(),
        Box::new(|_| {}),
    ));
    (bus, aura, clock)
}

fn static_cfg(color: &str) -> Value {
    let mut m = json!({
        "panel": "lcd",
        "sync": true,
        "hide_empty": false,
        "sel": "g1",
        "all": {"mode": "Static", "color": color, "brightness": 100},
        "ports": {},
        "temp": {
            "colors": ["#00a0ff", "#00ff60", "#ff0030"],
            "t_low": 45.0,
            "t_high": 80.0,
            "interval": 1.0,
            "smooth": 0.35,
            "source": "cpu",
            "alarm_flash": true
        }
    });
    for (i, pid) in ["g1", "g2", "g3", "g4"].iter().enumerate() {
        m["ports"][*pid] = json!({
            "label": "",
            "plug": "argb",
            "leds": 6,
            "ch": i,
            "mode": "Static",
            "color": "#ff0050",
            "brightness": 100,
            "off": false
        });
    }
    m
}

fn write_packets(bus: &FakeHidBus) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for op in bus.ops() {
        if let astryx_device::fake::FakeOp::Write { data, .. } = op {
            out.push(data);
        }
    }
    out
}

#[test]
fn runner_start_ve_stop_khong_treo() {
    let (bus, aura, _clock) = build("AULA3-AR36-0106", 4, 6);
    let cfg = static_cfg("#ff0000");
    let cfg_get = cfg.clone();
    let runner = MbTempRunner::new_simple(
        aura.clone(),
        Box::new(move || cfg_get.clone()),
        Box::new(|_| None),
        Box::new(|_| {}),
        Arc::new(FakeClock::at(0.0)),
    );
    runner.set_stop_timeout(1.0);
    runner.start();
    let mut saw_direct = false;
    for _ in 0..400 {
        if write_packets(&bus).iter().any(|p| p[1] == 0x40) {
            saw_direct = true;
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(saw_direct, "runner phai ve khung Direct");
    runner.stop();
    assert!(!runner.running(), "stop phai dung luong");
    // start lai sau khi dung duoc (co moi).
    runner.start();
    assert!(runner.running());
    runner.stop();
    assert!(!runner.running());
}

#[test]
fn hai_luong_apply_cfg_khong_xen_goi() {
    let (bus, aura, _clock) = build("AUMA0-E6K5", 5, 0);
    let a = static_cfg("#ff0000");
    let b = static_cfg("#00ff00");
    let result: Arc<Mutex<Vec<Result<Vec<String>, AuraError>>>> = Arc::new(Mutex::new(Vec::new()));
    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for mut cfg in [a, b] {
        let aura = aura.clone();
        let barrier = barrier.clone();
        let result = result.clone();
        handles.push(thread::spawn(move || {
            barrier.wait();
            let r = aura.apply_cfg(&mut cfg, None, true);
            result.lock().unwrap_or_else(|e| e.into_inner()).push(r);
        }));
    }
    for h in handles {
        h.join().expect("join");
    }
    for r in result.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        assert!(r.is_ok(), "apply_cfg loi: {r:?}");
    }
    let packets = write_packets(&bus);
    let mut chunks: Vec<Vec<Vec<u8>>> = Vec::new();
    let mut cur: Vec<Vec<u8>> = Vec::new();
    for p in packets {
        if !matches!(p[1], 0x35 | 0x36 | 0x3F) {
            continue;
        }
        cur.push(p);
        if cur.last().map(|x| x[1] == 0x3F && x[2] == 0x55).unwrap_or(false) {
            chunks.push(cur);
            cur = Vec::new();
        }
    }
    assert!(cur.is_empty(), "con sot goi sau commit");
    assert_eq!(chunks.len(), 2, "moi apply_cfg phai la mot khoi");
    for ch in &chunks {
        assert_eq!(ch.len(), 6, "4 x 0x35 + 1 x 0x36 + commit");
        let kinds: Vec<u8> = ch.iter().map(|p| p[1]).collect();
        assert_eq!(kinds, vec![0x35, 0x35, 0x35, 0x35, 0x36, 0x3F]);
        let code = ch[0][5];
        assert!(ch[..4].iter().all(|p| p[5] == code));
        let c36 = &ch[4];
        let rgb = [c36[5], c36[6], c36[7]];
        assert!(rgb == [255, 0, 0] || rgb == [0, 255, 0], "mau la: {rgb:?}");
    }
}
