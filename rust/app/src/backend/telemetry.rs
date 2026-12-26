//! Bootstrap, telemetry, trang thai ket noi, thong tin nuoc, RAM/SSD chi doc.

use super::source::{self, LiveSource};
use super::system;
use super::{
    as_bool, as_int, as_text, num, Controller, Inner, MODE_HWMON, VIRTUAL_CPU, VIRTUAL_RAM,
    VIRTUAL_WATER,
};
use crate::api::ApiError;
use astryx_core::{aura, fan, hub, water};
use serde_json::{json, Map, Value};
use std::fs;
use std::path::Path;

const LCD_MODE_NAMES: [&str; 5] = ["Tắt màn", "Hình nền", "Ảnh của bạn", "Animation", "Thông số"];

const RAM_LED_EFFECTS: [(&str, &str); 6] = [
    ("static", "Tĩnh"),
    ("breathing", "Thở"),
    ("flash", "Nháy"),
    ("spectrum", "Đổi màu toàn dải"),
    ("rainbow", "Cầu vồng"),
    ("off", "Tắt"),
];

const VGA_LCD_MODES: [(&str, &str); 8] = [
    ("Faith 1", "Faith 1"),
    ("Faith 2", "Faith 2"),
    ("Faith 3", "Faith 3"),
    ("Ảnh tĩnh", "Ảnh tĩnh"),
    ("Chữ", "Chữ"),
    ("GIF động", "GIF động"),
    ("Chibi", "Chibi"),
    ("Carousel", "Carousel"),
];

const VGA_DASH_ELEMENTS: [&str; 8] = [
    "GPU Temp",
    "Clock",
    "Usage",
    "Fan RPM",
    "VRAM Clock",
    "VRAM",
    "FPS",
    "TGP (W)",
];

const VGA_RGB_MODES: [&str; 11] = [
    "Static",
    "Breathing",
    "Flashing",
    "Dual Flashing",
    "Color Cycle",
    "Wave",
    "Gradient",
    "Color Shift",
    "Tricolor",
    "Dazzle",
    "Theo nhiệt độ",
];

const VGA_RGB_MULTI: [&str; 4] = ["Color Shift", "Tricolor", "Dazzle", "Theo nhiệt độ"];

const VGA_RGB_ZONES: [&str; 5] = [
    "Quạt trái",
    "Quạt giữa",
    "Quạt phải",
    "LED cạnh",
    "Backplate",
];

const TURZX_FONTS: [&str; 5] = [
    "BeVietnamPro-Regular",
    "BeVietnamPro-SemiBold",
    "BeVietnamPro-Bold",
    "ChakraPetch-SemiBold",
    "ChakraPetch-Bold",
];

impl Controller {
    /// `AstryxController.rig_info`.
    pub fn rig_info(&self) -> Value {
        self.lock().rig.clone()
    }

    /// `AstryxJsApi.get_logs`.
    pub fn get_logs(&self) -> Value {
        let g = self.lock();
        json!({"ok": true, "logs": g.logs.iter().cloned().collect::<Vec<String>>()})
    }

    /// Thong tin TURZX giong `AstryxController.turzx_info`.
    pub fn turzx_api_info(&self) -> Value {
        let info = self.source.turzx_info();
        let get = |k: &str| -> String { as_text(info.get(k)) };
        let connected = as_bool(info.get("connected"), false);
        let root = self.opts.root.clone();
        let video = root.join("turzx").join("assets").join("bg_rog.h264").is_file();
        let mut m = Map::new();
        m.insert("ok".to_string(), Value::Bool(true));
        m.insert("connected".to_string(), Value::Bool(connected));
        m.insert("native".to_string(), json!([720, 1280]));
        m.insert("fps_max".to_string(), json!(10));
        m.insert("video".to_string(), Value::Bool(video));
        m.insert("video_convert".to_string(), Value::Bool(ffmpeg_available()));
        m.insert("error".to_string(), Value::String(get("error")));
        m.insert("firmware".to_string(), Value::String(get("firmware")));
        m.insert("mode".to_string(), Value::String(get("mode")));
        m.insert("active".to_string(), Value::String(get("active")));
        m.insert("state".to_string(), Value::String(get("state")));
        Value::Object(m)
    }

    /// `AstryxJsApi.turzx_info` (ban goc tra cung dict).
    pub fn turzx_info(&self) -> Value {
        self.turzx_api_info()
    }

    /// `AstryxController.get_bootstrap`.
    pub fn get_bootstrap(&self) -> Result<Value, ApiError> {
        let autostart = self.source.autostart_enabled();
        let now = self.source.now();
        let update_tel = self.updater().telemetry();
        let updater_cfg = self.updater().cfg_snapshot();
        {
            let mut g = self.lock();
            system::push_log(
                &mut g,
                "Giao diện: đã nạp xong, lấy dữ liệu ban đầu.",
                now,
            );
        }
        let dev_status = self.device_status_snapshot();
        let mut g = self.lock();
        // Python dung chung mot dict cfg: `update` trong bootstrap phai la ban
        // moi nhat cua Updater ke ca truoc khi callback luu file chay xong.
        if let Some(u) = updater_cfg.get("update") {
            if let Some(m) = g.store.cfg.as_object_mut() {
                m.insert("update".to_string(), u.clone());
            }
        }
        Controller::sync_hub_config(&mut g);
        Self::apply_device_status(&mut g, &dev_status);
        let telemetry = self.build_telemetry(&mut g, now, update_tel)?;
        let turzx_info = self.turzx_api_info();
        let sys_theme = self.source.system_theme();
        let used_slots = used_slots(&g.data_dir);
        let app = json!({"name": g.app_name, "version": g.version});
        let mut m = Map::new();
        m.insert("app".to_string(), app);
        m.insert("cfg".to_string(), g.store.cfg.clone());
        m.insert("rig".to_string(), g.rig.clone());
        m.insert("board_meta".to_string(), g.board_meta.clone());
        m.insert("sys_theme".to_string(), Value::String(sys_theme));
        m.insert("autostart".to_string(), Value::Bool(autostart));
        m.insert("used_slots".to_string(), Value::Array(used_slots));
        m.insert("mb_ports".to_string(), mb_ports());
        m.insert("mb_effects".to_string(), mb_effects());
        m.insert(
            "ram_led_effects".to_string(),
            Value::Array(
                RAM_LED_EFFECTS
                    .iter()
                    .map(|(k, l)| json!({"key": k, "label": l}))
                    .collect(),
            ),
        );
        m.insert("fan_spots".to_string(), fan_spots());
        m.insert("fan_presets".to_string(), fan_presets());
        m.insert("fan_sources".to_string(), fan_sources());
        m.insert(
            "vga_lcd_modes".to_string(),
            Value::Array(
                VGA_LCD_MODES
                    .iter()
                    .enumerate()
                    .map(|(i, (s, n))| json!({"id": i, "short": s, "name": n}))
                    .collect(),
            ),
        );
        m.insert(
            "vga_dash_elements".to_string(),
            Value::Array(
                VGA_DASH_ELEMENTS
                    .iter()
                    .enumerate()
                    .map(|(i, l)| json!({"bit": i, "label": l}))
                    .collect(),
            ),
        );
        m.insert(
            "vga_rgb_modes".to_string(),
            Value::Array(
                VGA_RGB_MODES
                    .iter()
                    .map(|s| Value::String((*s).to_string()))
                    .collect(),
            ),
        );
        m.insert(
            "vga_rgb_multi".to_string(),
            Value::Array(
                VGA_RGB_MULTI
                    .iter()
                    .map(|s| Value::String((*s).to_string()))
                    .collect(),
            ),
        );
        m.insert(
            "vga_rgb_zones".to_string(),
            Value::Array(
                VGA_RGB_ZONES
                    .iter()
                    .enumerate()
                    .map(|(i, n)| json!({"id": i, "name": n}))
                    .collect(),
            ),
        );
        m.insert("turzx_widget_types".to_string(), astryx_core::turzx_cfg::widget_types());
        m.insert(
            "turzx_fonts".to_string(),
            Value::Array(
                TURZX_FONTS
                    .iter()
                    .map(|s| Value::String((*s).to_string()))
                    .collect(),
            ),
        );
        m.insert("turzx_info".to_string(), turzx_info);
        m.insert("mb_draft".to_string(), g.mb_draft.clone());
        m.insert("telemetry".to_string(), telemetry);
        Ok(Value::Object(m))
    }

    /// `AstryxController.get_telemetry` / `AstryxJsApi.poll`.
    pub fn get_telemetry(&self) -> Result<Value, ApiError> {
        let now = self.source.now();
        let dev_status = self.device_status_snapshot();
        let update_tel = self.updater().telemetry();
        let mut g = self.lock();
        Self::apply_device_status(&mut g, &dev_status);
        self.build_telemetry(&mut g, now, update_tel)
    }

    fn device_status_snapshot(&self) -> (bool, bool, bool, Value, Value) {
        match &self.devices {
            Some(d) => (
                d.aura_is_open(),
                d.fan_is_open(),
                d.mb_temp_running(),
                d.fan_snapshot_json(),
                d.mb_temp_sample_value(),
            ),
            None => (false, false, false, json!([]), Value::Null),
        }
    }

    fn apply_device_status(
        g: &mut Inner,
        st: &(bool, bool, bool, Value, Value),
    ) {
        g.aura_open = st.0;
        g.fan_open = st.1;
        g.hub["aura_open"] = Value::Bool(st.0);
        g.hub["fan_open"] = Value::Bool(st.1);
        g.hub["mb_temp_led_running"] = Value::Bool(st.2);
        g.hub["fan_snap"] = st.3.clone();
        if !st.4.is_null() {
            g.hub["mb_temp_sample"] = st.4.clone();
        }
    }

    /// Dung telemetry tu trang thai hien tai (da giu khoa `inner`).
    pub(crate) fn build_telemetry(
        &self,
        g: &mut Inner,
        now: f64,
        update_tel: Value,
    ) -> Result<Value, ApiError> {
        let source = &self.source;
        let sys_theme = source.system_theme();
        let leak = source.leak_snapshot();
        let d5 = source.d5_snapshot();
        let turzx = source.turzx_info();
        let aqua_suite = source.aquasuite_running();
        let dev_lcd_open = self
            .devices
            .as_ref()
            .map(|d| d.lcd_is_open())
            .unwrap_or(g.lcd_open);
        g.lcd_open = dev_lcd_open;
        let dev_live_running = self.live_running_hint();

        let ssd_tel = if g.ssd_watch {
            if source.sensors_ready() {
                source.storage_snapshot(true)
            } else {
                json!({"drives": [], "error": "Chưa đọc được cảm biến (cần LHM + quyền Administrator)."})
            }
        } else {
            Value::Null
        };
        let ram_tel = if !g.hidden && g.ui_view == ("mb".to_string(), "ram".to_string()) {
            Some(self.build_ram_tel(g))
        } else {
            None
        };

        {
            let h = &mut g.hub;
            h["ssd_tel"] = ssd_tel;
            h["ram_tel"] = ram_tel.unwrap_or(Value::Null);
            h["aqua_tel"] = json!({"d5": d5, "leak": leak, "aquasuite": aqua_suite});
            h["sys_theme"] = Value::String(sys_theme);
            h["turzx"] = turzx.clone();
            h["turzx_info"] = turzx;
            h["leak_snap"] = leak;
            h["d5_snap"] = d5;
            h["lcd_open"] = Value::Bool(dev_lcd_open);
            h["aura_open"] = Value::Bool(g.aura_open);
            h["fan_open"] = Value::Bool(g.fan_open);
            h["gpu_feed_running"] = Value::Bool(false);
            h["live_running"] = Value::Bool(dev_live_running);
            h["update"] = update_tel;
        }
        // Chi dua phan cfg/applied ma core telemetry can vao state de khoi
        // sao chep ca cau hinh turzx lon moi lan poll.
        let mut state = Map::new();
        if let Some(hm) = g.hub.as_object() {
            for (k, v) in hm.iter() {
                if k == "cfg" || k == "applied" {
                    continue;
                }
                state.insert(k.clone(), v.clone());
            }
        }
        let mut cfg_small = Map::new();
        for k in ["mode", "brightness", "standby_wallpaper"] {
            if let Some(v) = g.store.cfg.get(k) {
                cfg_small.insert(k.to_string(), v.clone());
            }
        }
        state.insert("cfg".to_string(), Value::Object(cfg_small));
        let mut applied_small = Map::new();
        for k in ["mb_led", "mb_fan", "gpu", "water"] {
            if let Some(v) = g.store.applied.get(k) {
                applied_small.insert(k.to_string(), v.clone());
            }
        }
        state.insert("applied".to_string(), Value::Object(applied_small));
        let mut args = vec![Value::Object(state), num(now)];
        let out = match hub::eval("get_telemetry", &mut args) {
            Ok(v) => v,
            Err(e) => {
                return Err(ApiError::new(
                    "RuntimeError",
                    format!("Lỗi lấy số liệu: {}", e.msg),
                ))
            }
        };
        if let Some(state) = args.first() {
            // chi lay lai cac khoa logic core co the sua (water_hist/water_alarm)
            if let Some(m) = state.as_object() {
                for k in ["water_hist", "water_alarm", "logs", "prev_net", "prev_disk"] {
                    if let Some(v) = m.get(k) {
                        g.hub[k] = v.clone();
                    }
                }
            }
        }
        Ok(out)
    }

    fn build_ram_tel(&self, g: &mut Inner) -> Value {
        let source = &self.source;
        let mut m = Map::new();
        m.insert("sticks".to_string(), json!([]));
        m.insert("mem".to_string(), Value::Null);
        m.insert(
            "procs".to_string(),
            Value::Array(g.ram_procs.clone()),
        );
        m.insert(
            "reasons".to_string(),
            Value::Array(ram_reasons(g)),
        );
        m.insert("ago".to_string(), Value::Null);
        m.insert("ms".to_string(), Value::Null);
        m.insert("interval".to_string(), json!(10));
        m.insert("active".to_string(), Value::Bool(false));
        if source.sensors_ready() {
            let snap = source.ram_snapshot();
            if let Some(sm) = snap.as_object() {
                for (k, v) in sm {
                    m.insert(k.clone(), v.clone());
                }
            }
        } else {
            m.insert(
                "error".to_string(),
                Value::String(
                    "Chưa đọc được cảm biến (cần LHM + quyền Administrator).".to_string(),
                ),
            );
        }
        if let Some(mem) = source.memory_status() {
            m.insert("mem".to_string(), mem);
        }
        Value::Object(m)
    }

    /// `AstryxController.water_info`.
    pub fn water_info(&self) -> Result<Value, ApiError> {
        let source = &self.source;
        let now = source.now();
        // Doc cam bien truoc khi giu khoa (khong giam poll).
        let cfg = {
            let g = self.lock();
            super::sensor_config(&g)
        };
        let data = read_sensors_raw(source.as_ref(), &cfg);
        let leak = source.leak_snapshot();
        let d5 = source.d5_snapshot();
        let mut g = self.lock();
        Controller::sync_hub_config(&mut g);
        g.hub["leak_snap"] = leak.clone();
        g.hub["d5_snap"] = d5;

        absorb_hub(&mut g, &data, now);
        let mut args = vec![g.hub.clone(), data.clone(), num(now)];
        let _ = hub::eval("_update_water", &mut args);
        if let Some(state) = args.first() {
            if let Some(m) = state.as_object() {
                for k in ["water_hist", "water_alarm", "logs"] {
                    if let Some(v) = m.get(k) {
                        g.hub[k] = v.clone();
                    }
                }
            }
        }
        super::drain_core_logs(&mut g, now);

        let mut applied = g.store.applied.clone();
        let w = match water::fill_cfg(&mut applied) {
            Ok(v) => v,
            Err(_) => Value::Null,
        };
        let source_str = w
            .get("source")
            .map(|v| {
                let s = as_text(Some(v));
                if s.is_empty() {
                    "auto".to_string()
                } else {
                    s
                }
            })
            .unwrap_or_else(|| "auto".to_string());

        let key = match hub::eval(
            "find_water_key",
            &mut [data.clone(), Value::String(source_str.clone())],
        ) {
            Ok(v) => v,
            Err(_) => Value::Null,
        };
        let mut temp: Option<f64> = None;
        if let Value::String(k) = &key {
            temp = first_number(data.get(k.as_str()));
        }
        if temp.is_none() {
            temp = first_number(data.get(VIRTUAL_WATER));
        }
        let hit = match &key {
            Value::String(k) => data.get(k.as_str()).is_some(),
            _ => false,
        };
        let temp_key = if hit { key.clone() } else { Value::Null };
        let hist: Vec<Value> = match g.hub.get("water_hist") {
            Some(Value::Array(a)) => a
                .iter()
                .map(|row| match row {
                    Value::Array(r) => {
                        let mut out = Vec::new();
                        for x in r.iter().take(2) {
                            out.push(match x.as_f64() {
                                Some(f) => num(f),
                                None => Value::Null,
                            });
                        }
                        Value::Array(out)
                    }
                    other => other.clone(),
                })
                .collect(),
            _ => Vec::new(),
        };
        let alarm = g.hub.get("water_alarm").cloned().unwrap_or(Value::Null);
        let hwinfo = data
            .as_object()
            .map(|m| m.keys().any(|k| k.starts_with("[HWiNFO")))
            .unwrap_or(false);
        let temp_sources = match hub::eval("_water_temp_sources", &mut [data]) {
            Ok(v) => v,
            Err(_) => json!([]),
        };
        let leak_out = if leak.is_object() {
            leak
        } else {
            source::empty_leak_snapshot(now)
        };
        let mut m = Map::new();
        m.insert("ok".to_string(), Value::Bool(true));
        m.insert(
            "temp".to_string(),
            match temp {
                Some(t) if t.is_finite() => num(astryx_core::py::round_nd(t, 2)),
                _ => Value::Null,
            },
        );
        m.insert("temp_key".to_string(), temp_key);
        m.insert("source".to_string(), Value::String(source_str));
        m.insert("hwinfo".to_string(), Value::Bool(hwinfo));
        m.insert("temp_sources".to_string(), temp_sources);
        m.insert("leakshield".to_string(), leak_out);
        m.insert("alarm".to_string(), alarm);
        m.insert("history".to_string(), Value::Array(hist));
        Ok(Value::Object(m))
    }
}

/// `_ram_reasons` cua ban Python.
pub(crate) fn ram_reasons(g: &Inner) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let cfg = &g.store.cfg;
    let lv = cfg.get("live").cloned().unwrap_or_else(|| json!({}));
    let rows: Vec<Value> = lv
        .get("rows")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter(|r| is_ram_temp_sensor(r.get("sensor")))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let mode = as_int(cfg.get("mode"), -1);
    let lcd_on;
    let lcd_why;
    if mode != MODE_HWMON {
        let nm = if (0..LCD_MODE_NAMES.len() as i64).contains(&mode) {
            LCD_MODE_NAMES[mode as usize]
        } else {
            "khác"
        };
        lcd_on = false;
        lcd_why = format!("Màn đang ở chế độ {nm}");
    } else if as_text(lv.get("source")).trim().eq("hwinfo") {
        lcd_on = false;
        lcd_why = "Màn đang lấy số từ HWiNFO (HWiNFO tự đọc)".to_string();
    } else if !rows.is_empty() {
        let lbl = rows[0]
            .get("label")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("RAM")
            .to_string();
        lcd_on = true;
        lcd_why = format!("Dòng \"{lbl}\" đang hiện trên màn");
    } else {
        lcd_on = false;
        lcd_why = "Không có dòng nhiệt RAM nào trên màn".to_string();
    }
    out.push(json!({"key": "lcd", "on": lcd_on, "why": lcd_why}));

    let view = g.ui_view.0.as_str();
    if g.hidden {
        out.push(json!({"key": "live", "on": false, "why": "Cửa sổ đang thu xuống khay"}));
    } else if view == "home" || view == "mb" {
        out.push(json!({"key": "live", "on": true, "why": "Ô nhiệt RAM ở trang chủ và dưới ảnh main, cửa sổ đang mở"}));
    } else {
        out.push(json!({"key": "live", "on": false, "why": "Đang ở trang card đồ hoạ"}));
    }
    let tab = !g.hidden && g.ui_view.0 == "mb" && g.ui_view.1 == "ram";
    out.push(json!({
        "key": "tab",
        "on": tab,
        "why": if tab { "Đang mở tab này" } else { "Chỉ đọc khi mở tab" },
    }));

    let mut fans: Vec<String> = Vec::new();
    if let Some(chs) = g
        .store
        .applied
        .get("mb_fan")
        .and_then(|f| f.get("channels"))
        .and_then(Value::as_object)
    {
        for (cid, ch) in chs {
            let mode = ch.get("mode").and_then(Value::as_str).unwrap_or("");
            let src = ch.get("source").and_then(Value::as_str).unwrap_or("");
            if mode == "curve" && src == "ram" {
                let name = fan::channel_name(&Value::String(cid.clone()), ch)
                    .map(|v| as_text(Some(&v)))
                    .unwrap_or_else(|_| cid.clone());
                fans.push(name);
            }
        }
    }
    let fan_on = !fans.is_empty();
    out.push(json!({
        "key": "fan",
        "on": fan_on,
        "why": if fan_on {
            format!("{} đang chạy theo nhiệt RAM", fans.join(", "))
        } else {
            "Không có quạt nào chọn nguồn RAM".to_string()
        },
    }));

    let t_on = g
        .store
        .applied
        .get("turzx")
        .and_then(|t| t.get("enabled"))
        .and_then(Value::as_bool)
        .unwrap_or(true);
    out.push(json!({
        "key": "turzx",
        "on": t_on,
        "why": if t_on { "Màn TURZX 5.2\" đang bật" } else { "Màn TURZX đang tắt" },
    }));
    out
}

fn is_ram_temp_sensor(key: Option<&Value>) -> bool {
    let k = match key {
        Some(Value::String(s)) => s.clone(),
        Some(other) => as_text(Some(other)),
        None => String::new(),
    };
    if k.contains("RAM nóng nhất") {
        return true;
    }
    k.contains("RAM / ")
        && !k.trim_end()
            .ends_with("Load")
        && !k.trim_end().ends_with("Used")
        && !k.trim_end().ends_with("Available")
}

/// `_ssd_need` cua ban Python.
pub(crate) fn ssd_need(g: &Inner) -> bool {
    if g.ssd_watch {
        return true;
    }
    let applied = &g.store.applied;
    if applied
        .get("ssd")
        .and_then(|s| s.get("alert_on"))
        .map(|v| super::as_bool(Some(v), false))
        .unwrap_or(false)
    {
        return true;
    }
    let rows = g
        .store
        .cfg
        .get("live")
        .and_then(|l| l.get("rows"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mode = as_int(g.store.cfg.get("mode"), -1);
    if mode == MODE_HWMON
        && rows.iter().any(|r| {
            let a = as_text(r.get("sensor"));
            let b = as_text(r.get("alt_sensor"));
            format!("{a}{b}").contains("SSD / ")
        })
    {
        return true;
    }
    if let Some(chs) = applied
        .get("mb_fan")
        .and_then(|f| f.get("channels"))
        .and_then(Value::as_object)
    {
        if chs.values().any(|c| {
            c.get("mode").and_then(Value::as_str) == Some("curve")
                && c.get("source").and_then(Value::as_str) == Some("ssd")
        }) {
            return true;
        }
    }
    applied
        .get("turzx")
        .and_then(|t| t.get("enabled"))
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

fn mb_ports() -> Value {
    let arr: Vec<Value> = aura::PORTS
        .iter()
        .map(|p| {
            let mut m = Map::new();
            m.insert("id".to_string(), json!(p.id));
            m.insert("ch".to_string(), json!(p.ch));
            m.insert("where".to_string(), json!(p.where_));
            m.insert("tech".to_string(), json!(p.tech));
            m.insert("pos".to_string(), json!([p.pos.0, p.pos.1]));
            m.insert("side".to_string(), json!(p.side));
            if let Some(dx) = p.dx {
                m.insert("dx".to_string(), json!(dx));
            }
            m.insert("group".to_string(), json!(p.group));
            Value::Object(m)
        })
        .collect();
    Value::Array(arr)
}

fn mb_effects() -> Value {
    let arr: Vec<Value> = aura::EFFECTS
        .iter()
        .map(|(name, _code, has_color)| json!({"name": name, "has_color": has_color}))
        .collect();
    Value::Array(arr)
}

fn fan_spots() -> Value {
    let arr: Vec<Value> = fan::HEADER_SPOTS
        .iter()
        .map(|s| {
            json!({
                "id": s.id,
                "header": s.header,
                "title": s.title,
                "where": s.r#where,
                "pos": [s.pos.0, s.pos.1],
                "side": s.side,
                "dx": s.dx,
            })
        })
        .collect();
    Value::Array(arr)
}

fn fan_presets() -> Value {
    let arr: Vec<Value> = fan::PRESETS
        .iter()
        .map(|(key, label, pts)| {
            let points = match pts {
                Some(list) => Value::Array(
                    list.iter().map(|(t, p)| json!([t, p])).collect(),
                ),
                None => Value::Null,
            };
            json!({"key": key, "label": label, "points": points})
        })
        .collect();
    Value::Array(arr)
}

fn fan_sources() -> Value {
    Value::Array(
        fan::SOURCES
            .iter()
            .map(|(k, l)| json!({"key": k, "label": l}))
            .collect(),
    )
}

fn first_number(v: Option<&Value>) -> Option<f64> {
    let raw = v?;
    let x = match raw {
        Value::Array(a) => a.first()?,
        other => other,
    };
    match x {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

/// Cap nhat `fan_temps` giong `FanRunner` (chi doc: khong ghi PWM).
pub(crate) fn fan_temps_tick(g: &mut Inner, source: &dyn LiveSource, now: f64) -> Value {
    if source.sensors_ready() {
        let snap = source.storage_snapshot(false);
        let drives = snap
            .get("drives")
            .cloned()
            .unwrap_or_else(|| json!([]));
        let age = snap.get("age").and_then(Value::as_f64);
        match age {
            Some(a) => {
                g.hub["ssd"] = json!({"storage_ts": now - a, "storage": drives});
            }
            None => {
                g.hub["ssd"] = Value::Null;
            }
        }
    } else {
        g.hub["ssd"] = Value::Null;
    }
    let mut args = vec![g.hub.clone(), num(now)];
    match hub::eval("_read_fan_temps", &mut args) {
        Ok(v) => {
            if let Some(state) = args.first() {
                if let Some(m) = state.as_object() {
                    for k in [
                        "water_hist",
                        "water_alarm",
                        "cpu_temp",
                        "ram_temp",
                        "temp_ts",
                        "logs",
                    ] {
                        if let Some(val) = m.get(k) {
                            g.hub[k] = val.clone();
                        }
                    }
                }
            }
            v
        }
        Err(_) => Value::Object(Map::new()),
    }
}

fn read_sensors_raw(
    source: &dyn LiveSource,
    cfg: &super::sensor_merge::SensorConfig,
) -> Value {
    let data = source.read_sensors(cfg);
    if data.is_object() {
        data
    } else {
        Value::Object(Map::new())
    }
}

/// Hap thu xung nhip/cong suat, cap nhat nhiet CPU/RAM tu du lieu cam bien.
pub(crate) fn absorb_hub(g: &mut Inner, data: &Value, now: f64) {
    Controller::sync_hub_config(g);
    g.hub["hub_data"] = data.clone();
    let mut state = g.hub.clone();
    let mut args = vec![state.clone(), data.clone(), num(now)];
    let _ = hub::eval("_absorb_clock", &mut args);
    state = args[0].clone();
    let mut args = vec![state, data.clone(), num(now)];
    let _ = hub::eval("_absorb_power", &mut args);
    let mut state = args[0].clone();
    let cpu = first_number(data.get(VIRTUAL_CPU));
    let ram = first_number(data.get(VIRTUAL_RAM));
    if let Some(m) = state.as_object_mut() {
        if let Some(v) = cpu {
            m.insert("cpu_temp".to_string(), num(v));
        }
        if let Some(v) = ram {
            m.insert("ram_temp".to_string(), num(v));
        }
        if cpu.is_some() || ram.is_some() {
            m.insert("temp_ts".to_string(), num(now));
        }
    }
    g.hub = state;
}

fn used_slots(data_dir: &Path) -> Vec<Value> {
    let mut out: Vec<i64> = Vec::new();
    let dir = data_dir.join("thumbs");
    if let Ok(rd) = fs::read_dir(&dir) {
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().to_string();
            if let Some(rest) = name.strip_prefix("slot_") {
                if let Some(num) = rest.strip_suffix(".png") {
                    if let Ok(n) = num.parse::<i64>() {
                        out.push(n);
                    }
                }
            }
        }
    }
    out.sort_unstable();
    out.into_iter().map(|n| json!(n)).collect()
}

fn ffmpeg_available() -> bool {
    let names: &[&str] = if cfg!(windows) {
        &["ffmpeg.exe"]
    } else {
        &["ffmpeg"]
    };
    let path = match std::env::var_os("PATH") {
        Some(p) => p,
        None => return false,
    };
    for dir in std::env::split_paths(&path) {
        for n in names {
            if dir.join(n).is_file() {
                return true;
            }
        }
    }
    false
}
