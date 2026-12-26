use super::super::{source::EmptySource, ControllerOptions};
use super::*;
use crate::api::Backend;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

#[derive(Clone, Debug, PartialEq)]
enum Command {
    Read(u8, u8),
    Write(u8, u8, Vec<u8>),
    Set(u32, u32),
    Auto(u32),
}

struct Device {
    pci: (u32, u32),
    signature: bool,
    registers: BTreeMap<u16, u8>,
    pointer: u16,
    temp: Option<u32>,
    count: u32,
    fan_fail: Option<u32>,
    commands: Vec<Command>,
}

impl Device {
    fn new() -> Arc<Mutex<Self>> {
        let mut registers = BTreeMap::from([(0x1C03, 30), (0x8020, 1), (0x8021, 2), (0x8022, 3)]);
        for (i, &byte) in b"AUMA0-E6K5-1113".iter().enumerate() {
            registers.insert(0x1000 + i as u16, byte);
        }
        Arc::new(Mutex::new(Self {
            pci: (0x2C02_10DE, 0x89DF_1043),
            signature: true,
            registers,
            pointer: 0,
            temp: Some(50),
            count: 2,
            fan_fail: None,
            commands: Vec::new(),
        }))
    }
}

struct Fake(Arc<Mutex<Device>>);

impl Hardware for Fake {
    fn led(&mut self) -> Result<Box<dyn led::Bus>> {
        Ok(Box::new(Self(Arc::clone(&self.0))))
    }

    fn fan(&mut self) -> Result<Box<dyn fan::Driver>> {
        Ok(Box::new(Self(Arc::clone(&self.0))))
    }
}

impl led::Bus for Fake {
    fn pci(&self) -> (u32, u32) {
        lock_mutex(&self.0).pci
    }

    fn read(&mut self, address: u8, command: u8) -> Result<u8> {
        let mut dev = lock_mutex(&self.0);
        dev.commands.push(Command::Read(address, command));
        match command {
            0xA0..=0xAF => Ok(if dev.signature { command - 0xA0 } else { 255 }),
            0x81 => Ok(*dev.registers.get(&dev.pointer).unwrap_or(&0)),
            _ => Err("Lệnh đọc giả không hợp lệ.".into()),
        }
    }

    fn write(&mut self, mut transaction: led::Write) -> Result<()> {
        let (address, command, bytes) = transaction.packet();
        let mut dev = lock_mutex(&self.0);
        dev.commands
            .push(Command::Write(address, command, bytes.to_vec()));
        match (command, &*bytes) {
            (0x00, &[hi, lo]) => dev.pointer = u16::from_be_bytes([hi, lo]),
            (0x01, &[byte]) => {
                let pointer = dev.pointer;
                dev.registers.insert(pointer, byte);
            }
            _ => return Err("Lệnh ghi giả không hợp lệ.".into()),
        }
        Ok(())
    }
}

impl fan::Driver for Fake {
    fn limits(&self) -> (u32, u32, u32) {
        (lock_mutex(&self.0).count, 35, 85)
    }

    fn temp(&self) -> Option<u32> {
        lock_mutex(&self.0).temp
    }

    fn pct(&self, index: u32) -> Option<u32> {
        (index == 0).then_some(40)
    }

    fn rpm(&self, index: u32) -> Option<u32> {
        (index == 0).then_some(1200)
    }

    fn set(&mut self, index: u32, pct: u32) -> Result<()> {
        let mut dev = lock_mutex(&self.0);
        dev.commands.push(Command::Set(index, pct));
        if dev.fan_fail == Some(index) {
            return Err("Ghi tốc độ quạt giả lỗi.".into());
        }
        Ok(())
    }

    fn auto(&mut self, index: u32) -> Result<()> {
        lock_mutex(&self.0).commands.push(Command::Auto(index));
        Ok(())
    }
}

fn commands(dev: &Mutex<Device>) -> Vec<Command> {
    lock_mutex(dev).commands.clone()
}

fn control(dev: &Arc<Mutex<Device>>, allow: bool) -> Control {
    let gate = WriteGate::closed();
    if allow {
        gate.allow(DeviceKind::Vga);
    }
    Control::with_hardware(gate, Some(Box::new(Fake(Arc::clone(dev)))))
}

fn live(
    dev: &Arc<Mutex<Device>>,
    allow: bool,
    saved: Value,
) -> (Arc<Controller>, std::path::PathBuf) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "astryx-test-vga-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.json"), saved.to_string()).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut opts = ControllerOptions::new(root, &dir).with_legacy_config(None);
    opts.log_file = None;
    let ctrl = Controller::with_source(opts, Arc::new(EmptySource)).unwrap();
    *lock_mutex(&ctrl.vga) = control(dev, allow);
    (ctrl, dir)
}

#[test]
fn default_start_info_save_and_exit_send_no_commands() {
    let dev = Device::new();
    let (ctrl, dir) = live(&dev, true, json!({"vga": "rác", "gpu": {"text": "gốc"}}));
    ctrl.start();
    let info = ctrl.call("vga_ctl_info", &[]).unwrap();
    assert_eq!(info["led"]["supported"], true);
    assert_eq!(info["led"]["verified"], false);
    assert_eq!(info["led"]["firmware"], Value::Null);
    assert_eq!(info["fan"]["pct"], json!([40, null]));
    assert_eq!(info["fan"]["rpm"], json!([1200, null]));
    let res = ctrl
        .call("vga_ctl_save", &[json!({"led": {"brightness": 55}})])
        .unwrap();
    assert_eq!(res["ok"], true);
    assert_eq!(res["vga"]["led"]["enabled"], false);
    assert_eq!(res["vga"]["fan"]["fixed_pct"], 40);
    ctrl.shutdown();
    assert!(commands(&dev).is_empty());
    let saved: Value =
        serde_json::from_slice(&std::fs::read(dir.join("config.json")).unwrap()).unwrap();
    assert_eq!(saved["vga"], res["vga"]);
    assert_eq!(saved["gpu"]["text"], "gốc");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn saved_config_reapplies_on_start_and_auto_on_exit() {
    let dev = Device::new();
    let (ctrl, dir) = live(
        &dev,
        true,
        json!({"vga": {"fan": {"enabled": true, "fixed_pct": 12}}}),
    );
    assert!(commands(&dev).is_empty());
    ctrl.start();
    let limit = Instant::now() + Duration::from_secs(3);
    while commands(&dev).len() < 2 && Instant::now() < limit {
        std::thread::sleep(Duration::from_millis(5));
    }
    ctrl.shutdown();
    assert_eq!(
        commands(&dev),
        vec![
            Command::Set(0, 35),
            Command::Set(1, 35),
            Command::Auto(0),
            Command::Auto(1)
        ]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn trial_stays_locked_and_does_not_touch_i2c() {
    let dev = Device::new();
    let (ctrl, dir) = live(&dev, false, json!({"vga": {"led": {"enabled": true}}}));
    ctrl.start();
    let vga = ctrl
        .call("vga_ctl_save", &[json!({"fan": {"enabled": true}})])
        .unwrap();
    assert_eq!(vga["ok"], false);
    assert!(vga["error"].as_str().unwrap().contains("--allow-write vga"));
    ctrl.shutdown();
    assert!(commands(&dev).is_empty());
    assert_eq!(
        super::super::devices::parse_write_kind("vga"),
        Ok(DeviceKind::Vga)
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn whitelist_rejects_flash_unknown_address_and_register_before_bus_access() {
    let dev = Device::new();
    let mut bus = Fake(Arc::clone(&dev));
    for (addr, reg, val) in [
        (0x67, 0x80A0, 0xAA),
        (0x67, 0x80A0, 0),
        (0x66, 0x8021, 1),
        (0x67, 0x8024, 1),
        (0x67, 0x815A, 1),
        (0x67, 0x81BA, 1),
        (0x67, 0x1000, 1),
    ] {
        assert!(led::try_write(&mut bus, addr, reg, val).is_err());
    }
    assert!(commands(&dev).is_empty());
    led::try_write(&mut bus, 0x67, 0x80A0, 1).unwrap();
    assert_eq!(
        commands(&dev),
        vec![
            Command::Write(0x67, 0x00, vec![0x80, 0xA0]),
            Command::Write(0x67, 0x01, vec![1])
        ]
    );
}

#[test]
fn refuses_incorrect_pci_signature_firmware_or_led_count() {
    let cfg = Settings::from_value(&json!({"led": {"enabled": true}}));
    for fault in ["pci", "signature", "firmware", "count"] {
        let dev = Device::new();
        {
            let mut d = lock_mutex(&dev);
            match fault {
                "pci" => d.pci.1 = 0,
                "signature" => d.signature = false,
                "firmware" => {
                    d.registers.insert(0x1000, b'X');
                }
                "count" => {
                    d.registers.insert(0x1C03, 31);
                }
                _ => unreachable!(),
            }
        }
        let mut ctl = control(&dev, true);
        assert!(ctl.update(&cfg, 0.0, &|_| {}).is_err());
        let before = commands(&dev);
        assert!(ctl.update(&cfg, 1.0, &|_| {}).is_err());
        assert_eq!(ctl.info()["led"]["supported"], false);
        ctl.shutdown(&|_| {});
        assert_eq!(commands(&dev), before);
        if fault == "pci" {
            assert!(before.is_empty());
        } else if fault == "signature" {
            assert_eq!(before, vec![Command::Read(0x67, 0xA0)]);
        } else {
            assert!(before
                .iter()
                .any(|c| matches!(c, Command::Write(0x67, 0x00, _))));
            assert!(before.iter().all(|c| matches!(
                c,
                Command::Read(0x67, 0x81 | 0xA0..=0xAF) | Command::Write(0x67, 0x00, _)
            )));
        }
    }
}

#[test]
fn led_uses_rbg_chip_effect_and_restores_on_disable() {
    let dev = Device::new();
    lock_mutex(&dev).registers.insert(0x8100, 123);
    lock_mutex(&dev).registers.insert(0x8160, 10);
    let mut ctl = control(&dev, true);
    let cfg = Settings::from_value(&json!({
        "led": {"enabled": true, "mode": "breathing", "color": "#F02080", "brightness": 50, "speed": 100}
    }));
    ctl.update(&cfg, 0.0, &|_| {}).unwrap();
    {
        let d = lock_mutex(&dev);
        assert_eq!(
            [
                d.registers[&0x8160],
                d.registers[&0x8161],
                d.registers[&0x8162]
            ],
            [120, 64, 16]
        );
        assert_eq!(d.registers[&0x8020], 0);
        assert_eq!(d.registers[&0x8021], 2);
        assert_eq!(d.registers[&0x8022], 0);
        assert_eq!(d.registers[&0x80A0], 1);
    }
    assert_eq!(ctl.info()["led"]["firmware"], "AUMA0-E6K5-1113");
    let before = commands(&dev);
    ctl.update(&cfg, 1.0, &|_| {}).unwrap();
    assert_eq!(commands(&dev), before);
    ctl.update(&Settings::default(), 2.0, &|_| {}).unwrap();
    {
        let d = lock_mutex(&dev);
        assert_eq!(d.registers[&0x8100], 123);
        assert_eq!(d.registers[&0x8160], 10);
        assert_eq!(d.registers[&0x8020], 1);
        assert_eq!(d.registers[&0x8021], 2);
        assert_eq!(d.registers[&0x8022], 3);
    }
    let before = commands(&dev);
    assert_eq!(ctl.info()["led"]["verified"], false);
    ctl.shutdown(&|_| {});
    assert_eq!(commands(&dev), before);
}

#[test]
fn fan_curve_interpolates_with_hysteresis_hardware_limits_rate_and_sensor_timeout() {
    let dev = Device::new();
    let mut ctl = control(&dev, true);
    let cfg = Settings::from_value(&json!({
        "fan": {"enabled": true, "mode": "curve", "curve": [[50, 40], [80, 100]]}
    }));
    let mut tick = |now, temp| {
        lock_mutex(&dev).temp = temp;
        ctl.update(&cfg, now, &|_| {}).unwrap();
    };
    tick(0.0, Some(49));
    tick(1.0, Some(60)); // Chua du 2 giay.
    assert_eq!(commands(&dev).len(), 2);
    tick(2.0, Some(60));
    tick(3.0, Some(70));
    tick(4.0, Some(68)); // Giam 2 do, giu moc 70.
    tick(6.0, Some(67)); // Giam du 3 do.
    tick(8.0, Some(80)); // Gioi han NVML la 85%.
    tick(18.0, None);
    assert_eq!(commands(&dev).len(), 10);
    tick(18.1, None);
    tick(20.0, None);
    tick(21.0, Some(50));
    ctl.update(&Settings::default(), 22.0, &|_| {}).unwrap();
    assert_eq!(
        commands(&dev),
        vec![
            Command::Set(0, 40),
            Command::Set(1, 40),
            Command::Set(0, 60),
            Command::Set(1, 60),
            Command::Set(0, 80),
            Command::Set(1, 80),
            Command::Set(0, 74),
            Command::Set(1, 74),
            Command::Set(0, 85),
            Command::Set(1, 85),
            Command::Auto(0),
            Command::Auto(1),
            Command::Set(0, 40),
            Command::Set(1, 40),
            Command::Auto(0),
            Command::Auto(1),
        ]
    );
}

#[test]
fn fan_ignores_one_percent_and_returns_auto_after_three_failures() {
    let dev = Device::new();
    let mut ctl = control(&dev, true);
    let cfg = Settings::from_value(&json!({
        "fan": {"enabled": true, "mode": "curve", "curve": [[50, 40], [100, 90]]}
    }));
    ctl.update(&cfg, 0.0, &|_| {}).unwrap();
    lock_mutex(&dev).temp = Some(51);
    ctl.update(&cfg, 2.0, &|_| {}).unwrap();
    assert_eq!(commands(&dev).len(), 2);
    lock_mutex(&dev).temp = Some(60);
    lock_mutex(&dev).fan_fail = Some(1);
    for t in [3.0, 5.0, 7.0] {
        assert!(ctl.update(&cfg, t, &|_| {}).is_err());
    }
    ctl.update(&cfg, 9.0, &|_| {}).unwrap();
    ctl.shutdown(&|_| {});
    assert_eq!(
        commands(&dev),
        vec![
            Command::Set(0, 40),
            Command::Set(1, 40),
            Command::Set(0, 50),
            Command::Set(1, 50),
            Command::Set(1, 50),
            Command::Set(1, 50),
            Command::Auto(0),
            Command::Auto(1),
        ]
    );

    // Khi chua ghi thanh cong, khong duoc goi lenh tu dong.
    let dev = Device::new();
    lock_mutex(&dev).count = 1;
    lock_mutex(&dev).fan_fail = Some(0);
    let mut ctl = control(&dev, true);
    for t in [0.0, 2.0, 4.0] {
        assert!(ctl.update(&cfg, t, &|_| {}).is_err());
    }
    ctl.shutdown(&|_| {});
    assert_eq!(commands(&dev), vec![Command::Set(0, 40); 3]);
}

#[test]
fn zero_fans_and_corrupt_configuration_are_safe() {
    let dev = Device::new();
    lock_mutex(&dev).count = 0;
    let mut ctl = control(&dev, true);
    assert_eq!(ctl.info()["fan"]["supported"], false);
    let cfg = Settings::from_value(
        &json!({"fan":{"enabled":"true", "mode": 42, "curve":[1,2]}, "led": []}),
    );
    assert_eq!(cfg.value(), Settings::default().value());
    assert_eq!(
        config::merge(
            &cfg.value(),
            Some(&json!({
                "led": {"color": "#1122aa", "brightness": 130, "speed": -1},
                "fan": {"fixed_pct": 15, "curve": [[110, 55], [50, 73], [50, -4], ["rác", 40]]}
            }))
        ),
        json!({"led": {"enabled": false, "mode": "static", "color": "#1122AA", "brightness": 100, "speed": 0},
            "fan": {"enabled": false, "mode": "fixed", "fixed_pct": 30, "curve": [[50, 30], [100, 55]]}})
    );
    ctl.update(&cfg, 0.0, &|_| {}).unwrap();
    ctl.shutdown(&|_| {});
    assert!(commands(&dev).is_empty());
}
