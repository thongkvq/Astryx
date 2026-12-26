use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct LedConfig {
    pub enabled: bool,
    pub mode: LedMode,
    pub color: String,
    pub brightness: u8,
    pub speed: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum LedMode {
    Off = 0,
    Static = 1,
    Breathing = 2,
    Rainbow = 5,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct FanConfig {
    pub enabled: bool,
    pub mode: FanMode,
    pub fixed_pct: u32,
    pub curve: Vec<[u32; 2]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum FanMode {
    Fixed,
    Curve,
}

#[derive(Default)]
pub(super) struct Settings {
    pub led: LedConfig,
    pub fan: FanConfig,
}

impl Default for LedConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: LedMode::Static,
            color: "#FF0000".into(),
            brightness: 100,
            speed: 50,
        }
    }
}

impl Default for FanConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: FanMode::Fixed,
            fixed_pct: 40,
            curve: vec![[30, 30], [50, 40], [65, 60], [80, 100]],
        }
    }
}

fn clamped(v: &Value, min: u32, max: u32) -> Option<u32> {
    Some(v.as_f64()?.clamp(f64::from(min), f64::from(max)) as u32)
}

impl Settings {
    pub fn from_value(value: &Value) -> Self {
        let mut cfg = Self::default();
        cfg.merge(value);
        cfg
    }

    pub fn merge(&mut self, value: &Value) {
        let led = &value["led"];
        let fan = &value["fan"];
        self.led.enabled = led["enabled"].as_bool().unwrap_or(self.led.enabled);
        self.fan.enabled = fan["enabled"].as_bool().unwrap_or(self.fan.enabled);
        self.led.mode = match led["mode"].as_str() {
            Some("static") => LedMode::Static,
            Some("off") => LedMode::Off,
            Some("breathing") => LedMode::Breathing,
            Some("rainbow") => LedMode::Rainbow,
            _ => self.led.mode,
        };
        if let Some(color) = led["color"].as_str() {
            if color.len() == 7
                && color.starts_with('#')
                && color.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
            {
                self.led.color = color.to_ascii_uppercase();
            }
        }
        self.led.brightness =
            clamped(&led["brightness"], 0, 100).map_or(self.led.brightness, |v| v as u8);
        self.led.speed = clamped(&led["speed"], 0, 100).map_or(self.led.speed, |v| v as u8);
        self.fan.mode = match fan["mode"].as_str() {
            Some("fixed") => FanMode::Fixed,
            Some("curve") => FanMode::Curve,
            _ => self.fan.mode,
        };
        self.fan.fixed_pct = clamped(&fan["fixed_pct"], 30, 100).unwrap_or(self.fan.fixed_pct);
        if let Some(points) = fan["curve"].as_array() {
            // Xep theo nhiet do, diem trung lay gia tri cuoi.
            let sorted: BTreeMap<_, _> = points
                .iter()
                .filter_map(|p| {
                    let [temp, pct] = p.as_array()?.as_slice() else {
                        return None;
                    };
                    Some((clamped(temp, 0, 100)?, clamped(pct, 30, 100)?))
                })
                .collect();
            if sorted.len() >= 2 {
                self.fan.curve = sorted.into_iter().map(|(t, p)| [t, p]).collect();
            }
        }
    }

    pub fn value(&self) -> Value {
        let led = &self.led;
        let fan = &self.fan;
        json!({
            "led": {
                "enabled": led.enabled,
                "mode": match led.mode {
                    LedMode::Off => "off",
                    LedMode::Static => "static",
                    LedMode::Breathing => "breathing",
                    LedMode::Rainbow => "rainbow",
                },
                "color": led.color, "brightness": led.brightness, "speed": led.speed,
            },
            "fan": {
                "enabled": fan.enabled,
                "mode": match fan.mode { FanMode::Fixed => "fixed", FanMode::Curve => "curve" },
                "fixed_pct": fan.fixed_pct, "curve": fan.curve,
            }
        })
    }
}

pub(crate) fn merge(current: &Value, patch: Option<&Value>) -> Value {
    let mut settings = Settings::from_value(current);
    if let Some(patch) = patch {
        settings.merge(patch);
    }
    settings.value()
}
