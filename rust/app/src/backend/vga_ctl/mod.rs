//! Dieu khien LED ENE va quat NVML cua ROG Astral RTX 5080.
mod config;
mod fan;
mod led;
#[cfg(windows)]
mod windows;

use super::{lock_mutex, system, Controller};
use astryx_core::config::Store;
use astryx_device::io::{DeviceKind, WriteGate};
use config::{LedConfig, Settings};
use fan::Fan;
use led::Led;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

pub(crate) use config::merge as merge_config;

type Result<T> = std::result::Result<T, String>;
type Log<'a> = dyn Fn(&str) + 'a;

fn matches_astral(pci: (u32, u32)) -> bool {
    pci == (0x2C02_10DE, 0x89DF_1043)
}

trait Hardware: Send {
    fn led(&mut self) -> Result<Box<dyn led::Bus>>;
    fn fan(&mut self) -> Result<Box<dyn fan::Driver>>;
}

pub(super) struct Control {
    gate: WriteGate,
    hw: Option<Box<dyn Hardware>>,
    led: Option<Result<Led>>,
    led_cfg: Option<LedConfig>,
    led_result: Result<()>,
    fan: Option<Result<Fan>>,
    fan_enabled: bool,
    stopped: bool,
    last_error: Option<String>,
}

fn unavailable_led(reason: &str) -> Value {
    json!({"supported": false, "reason": reason, "firmware": null, "count": 0, "verified": false})
}

fn unavailable_fan(reason: &str) -> Value {
    json!({"supported": false, "reason": reason, "count": 0,
           "min_pct": null, "max_pct": null, "pct": [], "rpm": []})
}

pub(crate) fn unavailable_info(reason: &str) -> Value {
    json!({"ok": true, "led": unavailable_led(reason), "fan": unavailable_fan(reason)})
}

impl Control {
    pub fn new(gate: WriteGate, attached: bool) -> Self {
        #[cfg(windows)]
        let hw = attached.then(|| Box::new(windows::WindowsHardware) as Box<dyn Hardware>);
        #[cfg(not(windows))]
        let hw = {
            let _ = attached;
            None
        };
        Self::with_hardware(gate, hw)
    }

    fn with_hardware(gate: WriteGate, hw: Option<Box<dyn Hardware>>) -> Self {
        Self {
            gate,
            hw,
            led: None,
            led_cfg: None,
            led_result: Ok(()),
            fan: None,
            fan_enabled: false,
            stopped: false,
            last_error: None,
        }
    }

    fn allowed(&self) -> bool {
        self.gate.is_open(DeviceKind::Vga)
    }

    fn get_fan<'a>(
        slot: &'a mut Option<Result<Fan>>,
        hw: &mut dyn Hardware,
    ) -> &'a mut Result<Fan> {
        slot.get_or_insert_with(|| hw.fan().and_then(Fan::new))
    }

    fn info(&mut self) -> Value {
        let Some(hw) = &mut self.hw else {
            return unavailable_info(
                "Điều khiển VGA cần bản Rust trên Windows có kết nối phần cứng.",
            );
        };
        let led = if self.led_cfg.as_ref().is_some_and(|cfg| cfg.enabled) {
            match &self.led {
                Some(Ok(led)) => {
                    json!({"supported": true, "reason": self.led_result.as_ref().err(),
                    "firmware": led.firmware, "count": 30, "verified": true})
                }
                Some(Err(error)) => unavailable_led(error),
                None => Self::pci_info(hw.as_mut()),
            }
        } else {
            Self::pci_info(hw.as_mut())
        };
        let fan = match Self::get_fan(&mut self.fan, hw.as_mut()) {
            Ok(fan) => fan.info(),
            Err(error) => unavailable_fan(error),
        };
        json!({"ok": true, "led": led, "fan": fan})
    }

    fn pci_info(hw: &mut dyn Hardware) -> Value {
        match hw.led() {
            Ok(bus) if matches_astral(bus.pci()) => json!({
                "supported": true, "reason": "Sẽ xác minh chip ENE khi bật điều khiển LED.",
                "firmware": null, "count": 0, "verified": false
            }),
            Ok(_) => unavailable_led("Không tìm thấy đúng PCI của ROG Astral RTX 5080."),
            Err(error) => unavailable_led(&error),
        }
    }

    fn update_led(&mut self, cfg: &LedConfig, log: &Log<'_>) -> Result<()> {
        if self.led_cfg.as_ref() == Some(cfg) {
            return self.led_result.clone();
        }
        let was_enabled = self.led_cfg.as_ref().is_some_and(|prev| prev.enabled);
        self.led_cfg = Some(cfg.clone());
        self.led_result = if cfg.enabled {
            let led = self.led.get_or_insert_with(|| {
                self.hw
                    .as_mut()
                    .unwrap()
                    .led()
                    .and_then(|bus| Led::verify(bus, log))
            });
            match led {
                Ok(led) => {
                    let applied = led.apply(cfg, log);
                    if applied.is_err() {
                        if let Err(error) = led.restore(log) {
                            log(&error);
                        }
                    }
                    applied
                }
                Err(error) => Err(error.clone()),
            }
        } else if was_enabled {
            self.restore_led(log)
        } else {
            Ok(())
        };
        self.led_result.clone()
    }

    fn restore_led(&mut self, log: &Log<'_>) -> Result<()> {
        if let Some(Ok(led)) = &mut self.led {
            led.restore(log)?;
        }
        self.led = None;
        Ok(())
    }

    fn update_fan(&mut self, cfg: &Settings, now: f64, log: &Log<'_>) -> Result<()> {
        let was_enabled = self.fan_enabled;
        self.fan_enabled = cfg.fan.enabled;
        if cfg.fan.enabled {
            if !was_enabled && matches!(self.fan, Some(Err(_))) {
                self.fan = None;
            }
            match Self::get_fan(&mut self.fan, self.hw.as_mut().unwrap().as_mut()) {
                Ok(fan) => fan.tick(&cfg.fan, now, log),
                Err(error) => Err(error.clone()),
            }
        } else if let (true, Some(Ok(fan))) = (was_enabled, &mut self.fan) {
            let restored = fan.disable(log);
            // Tra ve tu dong loi thi giu co de vong sau thu lai, khong bo quat ket o muc cu.
            self.fan_enabled = restored.is_err();
            restored
        } else {
            Ok(())
        }
    }

    fn update(&mut self, cfg: &Settings, now: f64, log: &Log<'_>) -> Result<()> {
        if self.stopped {
            return Err("Điều khiển VGA đã dừng.".into());
        }
        if !cfg.led.enabled
            && !cfg.fan.enabled
            && !self.fan_enabled
            && !self.led_cfg.as_ref().is_some_and(|prev| prev.enabled)
        {
            return Ok(());
        }
        let result = if self.hw.is_none() {
            Err("Điều khiển VGA cần bản Rust trên Windows có kết nối phần cứng.".into())
        } else if !self.allowed() {
            Err(super::devices::lock_message(DeviceKind::Vga))
        } else {
            let fan = self.update_fan(cfg, now, log);
            let led = self.update_led(&cfg.led, log);
            match (led, fan) {
                (Err(led), Err(fan)) => Err(format!("{led} {fan}")),
                (led, fan) => led.and(fan),
            }
        };
        if let Err(error) = &result {
            if self.last_error.as_ref() != Some(error) {
                log(error);
            }
        }
        self.last_error = result.as_ref().err().cloned();
        result
    }

    pub fn shutdown(&mut self, log: &Log<'_>) {
        self.stopped = true;
        if !self.allowed() {
            return;
        }
        if let Some(Ok(fan)) = &mut self.fan {
            if let Err(error) = fan.disable(log) {
                log(&error);
            }
        }
        if let Err(error) = self.restore_led(log) {
            log(&error);
        }
    }
}

impl Controller {
    pub fn vga_ctl_info(&self) -> Value {
        lock_mutex(&self.vga).info()
    }

    pub fn vga_ctl_save(&self, patch: Option<&Value>) -> Value {
        // Cung khoa voi luong nen de thu tu luu, ap dung va dung khong bi dao.
        let mut ctl = lock_mutex(&self.vga);
        let settings = {
            let _save = lock_mutex(&self.config_save);
            let mut g = self.lock();
            let mut settings = Settings::from_value(&g.store.cfg["vga"]);
            if g.quitting {
                return json!({"ok": false, "vga": settings.value(), "error": "Điều khiển VGA đã dừng."});
            }
            if let Some(patch) = patch {
                settings.merge(patch);
            }
            let mut cfg = g.store.cfg.clone();
            cfg["vga"] = settings.value();
            let store = Store::from_parts(cfg, g.store.applied.clone());
            if let Err(error) = system::save_store(&store, &g.data_dir) {
                let error = format!("Lưu cấu hình VGA lỗi: {error}");
                let old = g.store.cfg["vga"].clone();
                drop(g);
                self.log_message(&error);
                return json!({"ok": false, "vga": old, "error": error});
            }
            g.store.cfg = store.cfg;
            Self::sync_hub_config(&mut g);
            settings
        };
        match ctl.update(&settings, self.source.mono(), &|msg| self.log_message(msg)) {
            Ok(()) => json!({"ok": true, "vga": settings.value()}),
            Err(error) => json!({"ok": false, "vga": settings.value(), "error": error}),
        }
    }

    pub(super) fn start_vga_ctl(&self) {
        let vga = Arc::clone(&self.vga);
        let inner = Arc::clone(&self.inner);
        let source = Arc::clone(&self.source);
        let gate = Arc::clone(&self.gate);
        self.spawn_thread("VgaControl", move || loop {
            {
                let mut ctl = lock_mutex(&vga);
                let settings = {
                    let g = lock_mutex(&inner);
                    if g.quitting || gate.is_stopped() || ctl.hw.is_none() {
                        break;
                    }
                    Settings::from_value(&g.store.cfg["vga"])
                };
                let _ = ctl.update(&settings, source.mono(), &|msg| {
                    let mut g = lock_mutex(&inner);
                    system::push_log(&mut g, msg, source.now());
                });
            }
            if gate.wait(Duration::from_secs(1)) {
                break;
            }
        });
    }
}

#[cfg(test)]
mod tests;
