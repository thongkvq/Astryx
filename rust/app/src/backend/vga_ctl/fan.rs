use super::config::{FanConfig, FanMode};
use super::{Log, Result};
use serde_json::{json, Value};

pub(super) trait Driver: Send {
    fn limits(&self) -> (u32, u32, u32);
    fn temp(&self) -> Option<u32>;
    fn pct(&self, index: u32) -> Option<u32>;
    fn rpm(&self, index: u32) -> Option<u32>;
    fn set(&mut self, index: u32, pct: u32) -> Result<()>;
    fn auto(&mut self, index: u32) -> Result<()>;
}

#[derive(Default)]
struct Channel {
    pct: Option<u32>,
    failures: u8,
}

pub(super) struct Fan {
    driver: Box<dyn Driver>,
    channels: Vec<Channel>,
    min: u32,
    max: u32,
    temp_anchor: Option<u32>,
    last_temperature: Option<f64>,
    last_attempt: Option<f64>,
    mode: Option<FanMode>,
    tripped: bool,
}

pub(super) fn curve_at(curve: &[[u32; 2]], temp: u32) -> u32 {
    let [first_temp, first_pct] = curve[0];
    if temp <= first_temp {
        return first_pct;
    }
    for pair in curve.windows(2) {
        let [t0, p0] = pair[0];
        let [t1, p1] = pair[1];
        if temp <= t1 {
            let frac = f64::from(temp - t0) / f64::from(t1 - t0);
            return (f64::from(p0) + frac * (f64::from(p1) - f64::from(p0))).round() as u32;
        }
    }
    curve[curve.len() - 1][1]
}

impl Fan {
    pub fn new(driver: Box<dyn Driver>) -> Result<Self> {
        let (count, min, max) = driver.limits();
        if count == 0 {
            return Err("NVML báo card không có quạt điều khiển được.".into());
        }
        if count > 32 || min > max || max > 100 {
            return Err("NVML trả về số quạt hoặc giới hạn tốc độ không hợp lệ.".into());
        }
        Ok(Self {
            driver,
            channels: (0..count).map(|_| Channel::default()).collect(),
            min,
            max,
            temp_anchor: None,
            last_temperature: None,
            last_attempt: None,
            mode: None,
            tripped: false,
        })
    }

    pub fn info(&self) -> Value {
        let indexes = 0..self.channels.len() as u32;
        let pct: Vec<_> = indexes.clone().map(|i| self.driver.pct(i)).collect();
        let rpm: Vec<_> = indexes.map(|i| self.driver.rpm(i)).collect();
        json!({
            "supported": true, "reason": if self.tripped { Some("Đã dừng điều khiển vì ghi tốc độ lỗi 3 lần.") } else { None },
            "count": self.channels.len(), "min_pct": self.min, "max_pct": self.max,
            "pct": pct, "rpm": rpm
        })
    }

    pub fn tick(&mut self, cfg: &FanConfig, now: f64, log: &Log<'_>) -> Result<()> {
        if self.tripped {
            return self.auto_when_due(now, log);
        }
        if self.mode != Some(cfg.mode) {
            self.mode = Some(cfg.mode);
            self.temp_anchor = None;
            self.last_temperature = None;
        }
        let mut step = 1;
        let pct = match cfg.mode {
            FanMode::Fixed => cfg.fixed_pct,
            FanMode::Curve => {
                let Some(temp) = self.driver.temp() else {
                    if now - *self.last_temperature.get_or_insert(now) > 10.0 {
                        self.temp_anchor = None;
                        return self.auto_when_due(now, log);
                    }
                    return Ok(());
                };
                self.last_temperature = Some(now);
                let anchor = self.temp_anchor.unwrap_or(temp);
                if temp >= anchor || anchor - temp >= 3 {
                    self.temp_anchor = Some(temp);
                }
                step = 2;
                curve_at(&cfg.curve, self.temp_anchor.unwrap_or(anchor))
            }
        }
        .clamp(self.min, self.max);

        if !self.due(now) {
            return Ok(());
        }
        let mut result = Ok(());
        for (i, channel) in self.channels.iter_mut().enumerate() {
            if channel.pct.is_some_and(|old| old.abs_diff(pct) < step) {
                continue;
            }
            self.last_attempt = Some(now);
            log(&format!("Quạt VGA {}: ghi {pct}%.", i + 1));
            match self.driver.set(i as u32, pct) {
                Ok(()) => {
                    channel.pct = Some(pct);
                    channel.failures = 0;
                }
                Err(e) => {
                    result = Err(e);
                    channel.failures += 1;
                    if channel.failures >= 3 {
                        self.tripped = true;
                        break;
                    }
                }
            }
        }
        if self.tripped {
            log("Quạt VGA: dừng điều khiển sau 3 lần ghi lỗi.");
            let restored = self.restore(log);
            return restored.and(result);
        }
        result
    }

    fn due(&self, now: f64) -> bool {
        self.last_attempt.is_none_or(|last| now - last >= 2.0)
    }

    fn auto_when_due(&mut self, now: f64, log: &Log<'_>) -> Result<()> {
        if self.due(now) && self.channels.iter().any(|ch| ch.pct.is_some()) {
            self.last_attempt = Some(now);
            self.restore(log)?;
        }
        Ok(())
    }

    fn restore(&mut self, log: &Log<'_>) -> Result<()> {
        let mut result = Ok(());
        for (i, channel) in self.channels.iter_mut().enumerate() {
            if channel.pct.is_none() {
                continue;
            }
            log(&format!("Quạt VGA {}: trả về tự động.", i + 1));
            match self.driver.auto(i as u32) {
                Ok(()) => channel.pct = None,
                Err(e) => result = Err(e),
            }
        }
        result
    }

    pub fn disable(&mut self, log: &Log<'_>) -> Result<()> {
        self.mode = None;
        self.last_temperature = None;
        self.temp_anchor = None;
        self.tripped = false;
        for channel in &mut self.channels {
            channel.failures = 0;
        }
        self.restore(log)
    }
}
