//! Trait `Backend` va `MockBackend` doc fixture `rust/app/fixtures/ui.json`.
//! Toan bo thay doi tu cac ham ghi/luu chi luu trong RAM, khong ghi dia va khong cham thiet bi.

use serde_json::{json, Map, Value};
use crate::window_state::UiCfg;
use std::collections::VecDeque;
use std::fmt;
use std::fs;
use std::path::Path;
use std::sync::Mutex;

/// Loi tra ve tu backend (tuong duong exception Python gui ve JS Promise reject).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub name: String,
    pub message: String,
}

impl ApiError {
    pub fn new(name: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.name, self.message)
    }
}

impl std::error::Error for ApiError {}

/// Giao dien backend chung cho ca MockBackend (dot 1) lan backend that sau nay.
pub trait Backend: Send + Sync {
    fn call(&self, method: &str, args: &[Value]) -> Result<Value, ApiError>;
    /// Cau hinh cua so hien tai (`close_to_tray`, `tray_release_ui`).
    fn ui_cfg(&self) -> UiCfg {
        UiCfg::default()
    }
}

const UI_SKINS: &[&str] = &["rog", "glacial", "astral", "classic"];
const GPU_LEGACY_ERR: &str =
    "Đã bỏ điều khiển màn/LED card AORUS trên máy này; dùng tab màn TURZX 5.2\".";
const MAX_LOGS: usize = 160;
const MODE_SLOT: i64 = 2;

struct MockState {
    bootstrap: Value,
    rig_info: Value,
    poll: Value,
    poll_ssd: Value,
    poll_ram: Value,
    logs: VecDeque<String>,
    update_info: Value,
    mb_lcd_scan_sensors: Value,
    led_presets: Value,
    led_temp_defaults: Value,
    ram_led_info: Value,
    water_info: Value,
    water_default_curve: Value,
    aqua_info: Value,
    aqua_initial: Value,
    turzx_info: Value,
    turzx_sources: Value,
    turzx_widget_types: Value,
    turzx_templates: Value,
    turzx_template_layouts: Map<String, Value>,
    turzx_preview: Value,

    cfg: Value,
    applied: Value,
    mb_draft: Value,
    autostart: bool,
    used_slots: Vec<i64>,
    ssd_watch: bool,
    ui_view: (String, String),
    layout_seq: u64,
}

impl MockState {
    fn push_log(&mut self, line: String) {
        while self.logs.len() >= MAX_LOGS {
            self.logs.pop_front();
        }
        self.logs.push_back(line);
    }
}

/// Backend gia doc du lieu tu `rust/app/fixtures/ui.json`, nho thay doi trong RAM.
pub struct MockBackend {
    state: Mutex<MockState>,
}

impl MockBackend {
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, ApiError> {
        let raw = fs::read_to_string(path.as_ref()).map_err(|e| {
            ApiError::new(
                "OSError",
                format!("Khong doc duoc fixture {}: {e}", path.as_ref().display()),
            )
        })?;
        Self::from_json_str(&raw)
    }

    pub fn from_json_str(raw: &str) -> Result<Self, ApiError> {
        let doc: Value = serde_json::from_str(raw)
            .map_err(|e| ApiError::new("ValueError", format!("Fixture JSON loi: {e}")))?;
        Self::from_value(doc)
    }

    pub fn from_value(doc: Value) -> Result<Self, ApiError> {
        let obj = doc
            .as_object()
            .ok_or_else(|| ApiError::new("ValueError", "Fixture ui.json phai la object"))?;

        let bootstrap = obj
            .get("bootstrap")
            .cloned()
            .ok_or_else(|| ApiError::new("ValueError", "Thieu truong bootstrap trong ui.json"))?;
        let mut cfg = bootstrap
            .get("cfg")
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new()));
        let vga = crate::backend::vga_ctl::merge_config(&cfg["vga"], None);
        if let Some(cfg) = cfg.as_object_mut() {
            cfg.insert("vga".to_string(), vga);
        }
        let applied = cfg.clone();
        let mb_draft = bootstrap
            .get("mb_draft")
            .cloned()
            .unwrap_or_else(|| json!({"mode": 4, "mode_index": 0, "theme": 0}));
        let autostart = bootstrap
            .get("autostart")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let used_slots = bootstrap
            .get("used_slots")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default();

        let mut logs: VecDeque<String> = obj
            .get("get_logs")
            .and_then(|v| v.get("logs"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default();
        while logs.len() > MAX_LOGS {
            logs.pop_front();
        }

        let turzx_templates = obj
            .get("turzx_templates")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new()));
        let mut turzx_template_layouts = Map::new();
        if let Some(init_layouts) = cfg
            .get("turzx")
            .and_then(|t| t.get("layouts"))
            .and_then(Value::as_object)
        {
            if let Some(arr) = turzx_templates.as_array() {
                for tpl in arr {
                    if let Some(tid) = tpl.get("id").and_then(Value::as_str) {
                        if let Some(lay) = init_layouts.get(tid) {
                            turzx_template_layouts.insert(tid.to_string(), lay.clone());
                        }
                    }
                }
            }
        }

        let aqua_info = obj
            .get("aqua_info")
            .cloned()
            .unwrap_or_else(|| json!({"ok": false}));

        let state = MockState {
            bootstrap,
            rig_info: obj
                .get("rig_info")
                .cloned()
                .unwrap_or_else(|| json!({"items": [], "badges": []})),
            poll: obj
                .get("poll")
                .cloned()
                .unwrap_or_else(|| Value::Object(Map::new())),
            poll_ssd: obj.get("poll_ssd").cloned().unwrap_or(Value::Null),
            poll_ram: obj.get("poll_ram").cloned().unwrap_or(Value::Null),
            logs,
            update_info: obj
                .get("update_info")
                .cloned()
                .unwrap_or_else(|| json!({"ok": true, "state": "idle"})),
            mb_lcd_scan_sensors: obj
                .get("mb_lcd_scan_sensors")
                .cloned()
                .unwrap_or_else(|| json!({"ok": true, "sensors": []})),
            led_presets: obj
                .get("led_presets")
                .cloned()
                .unwrap_or_else(|| json!({"ok": true, "presets": []})),
            led_temp_defaults: obj
                .get("led_temp_defaults")
                .cloned()
                .unwrap_or_else(|| Value::Object(Map::new())),
            ram_led_info: obj
                .get("ram_led_info")
                .cloned()
                .unwrap_or_else(|| json!({"ok": false, "sticks": [], "error": ""})),
            water_info: obj
                .get("water_info")
                .cloned()
                .unwrap_or_else(|| json!({"ok": true})),
            water_default_curve: obj
                .get("water_default_curve")
                .cloned()
                .unwrap_or_else(|| json!([[28, 30], [31, 40], [34, 55], [37, 75], [40, 100]])),
            aqua_initial: aqua_info.clone(),
            aqua_info,
            turzx_info: obj
                .get("turzx_info")
                .cloned()
                .unwrap_or_else(|| json!({"ok": true, "connected": false})),
            turzx_sources: obj
                .get("turzx_sources")
                .cloned()
                .unwrap_or_else(|| Value::Array(Vec::new())),
            turzx_widget_types: obj
                .get("turzx_widget_types")
                .cloned()
                .unwrap_or_else(|| Value::Array(Vec::new())),
            turzx_templates,
            turzx_template_layouts,
            turzx_preview: obj
                .get("turzx_preview")
                .cloned()
                .unwrap_or_else(|| Value::Object(Map::new())),
            cfg,
            applied,
            mb_draft,
            autostart,
            used_slots,
            ssd_watch: false,
            ui_view: ("home".to_string(), String::new()),
            layout_seq: 0,
        };

        Ok(Self {
            state: Mutex::new(state),
        })
    }

    /// Lay cap (ui_skin, ui_theme, sys_theme) hien tai de tinh mau nen cua so.
    pub fn initial_theme_hint(&self) -> (String, String, String) {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let skin = st
            .cfg
            .get("ui_skin")
            .and_then(Value::as_str)
            .unwrap_or("rog")
            .to_string();
        let theme = st
            .cfg
            .get("ui_theme")
            .and_then(Value::as_str)
            .unwrap_or("system")
            .to_string();
        let sys_theme = st
            .bootstrap
            .get("sys_theme")
            .and_then(Value::as_str)
            .unwrap_or("dark")
            .to_string();
        (skin, theme, sys_theme)
    }
}

fn arg<'a>(args: &'a [Value], idx: usize) -> Option<&'a Value> {
    args.get(idx).filter(|v| !v.is_null())
}

fn norm_scale(v: i64) -> i64 {
    if v >= 138 {
        150
    } else if v >= 113 {
        125
    } else {
        100
    }
}

fn merge_object(dst: &mut Value, patch: &Value) {
    if let (Some(d), Some(p)) = (dst.as_object_mut(), patch.as_object()) {
        for (k, v) in p {
            d.insert(k.clone(), v.clone());
        }
    }
}

fn ensure_obj<'a>(root: &'a mut Value, key: &str) -> &'a mut Value {
    if !matches!(root, Value::Object(_)) {
        *root = Value::Object(Map::new());
    }
    if let Value::Object(map) = root {
        let entry = map
            .entry(key.to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        if !entry.is_object() {
            *entry = Value::Object(Map::new());
        }
        return entry;
    }
    root
}

fn commit_section(st: &mut MockState, key: &str) {
    if let Some(val) = st.cfg.get(key).cloned() {
        if let Some(app) = st.applied.as_object_mut() {
            app.insert(key.to_string(), val);
        }
    }
}

fn build_poll(st: &MockState) -> Value {
    let mut p = st.poll.clone();
    if let Some(obj) = p.as_object_mut() {
        obj.insert(
            "ssd".to_string(),
            if st.ssd_watch {
                st.poll_ssd.clone()
            } else {
                Value::Null
            },
        );
        obj.insert(
            "ram".to_string(),
            if st.ui_view.0 == "mb" && st.ui_view.1 == "ram" {
                st.poll_ram.clone()
            } else {
                Value::Null
            },
        );
        obj.insert(
            "update".to_string(),
            json!({
                "state": st.update_info.get("state").cloned().unwrap_or_else(|| json!("idle")),
                "latest": st.update_info.get("latest").cloned().unwrap_or_else(|| json!("")),
                "progress": st.update_info.get("progress").cloned().unwrap_or_else(|| json!(0.0)),
            }),
        );
        if let Some(live) = st.aqua_info.get("live").cloned() {
            obj.insert("aqua".to_string(), live);
        }
        obj.insert("turzx".to_string(), st.turzx_info.clone());
    }
    p
}

fn build_bootstrap(st: &MockState) -> Value {
    let mut b = st.bootstrap.clone();
    if let Some(obj) = b.as_object_mut() {
        obj.insert("cfg".to_string(), st.cfg.clone());
        obj.insert("rig".to_string(), st.rig_info.clone());
        obj.insert("autostart".to_string(), Value::Bool(st.autostart));
        obj.insert(
            "used_slots".to_string(),
            Value::Array(st.used_slots.iter().map(|&n| json!(n)).collect()),
        );
        obj.insert("turzx_info".to_string(), st.turzx_info.clone());
        obj.insert("mb_draft".to_string(), st.mb_draft.clone());
        obj.insert("telemetry".to_string(), build_poll(st));
    }
    b
}

impl Backend for MockBackend {
    fn ui_cfg(&self) -> UiCfg {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let close_to_tray = st
            .cfg
            .get("close_to_tray")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let tray_release_ui = st
            .cfg
            .get("tray_release_ui")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        UiCfg {
            close_to_tray,
            tray_release_ui,
        }
    }

    fn call(&self, method: &str, args: &[Value]) -> Result<Value, ApiError> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());

        match method {
            // ------------------------------------------------ Bootstrap & Polling --
            "bootstrap" => Ok(build_bootstrap(&st)),
            "rig_info" => Ok(st.rig_info.clone()),
            "poll" => Ok(build_poll(&st)),

            // ------------------------------------------------ Window Controls --
            "win_begin_drag" | "win_close" | "hide_to_tray" | "quit_app" => Ok(json!({"ok": true})),

            // ------------------------------------------------ Settings --
            "set_ui_theme" => {
                let mode = arg(args, 0).and_then(Value::as_str).unwrap_or("");
                if !matches!(mode, "light" | "system" | "dark") {
                    return Ok(json!({"ok": false, "error": "Chủ đề không hợp lệ."}));
                }
                if let Some(c) = st.cfg.as_object_mut() {
                    c.insert("ui_theme".to_string(), json!(mode));
                }
                let sys_theme = st
                    .bootstrap
                    .get("sys_theme")
                    .and_then(Value::as_str)
                    .unwrap_or("dark");
                Ok(json!({"ok": true, "ui_theme": mode, "sys_theme": sys_theme}))
            }
            "set_ui_skin" => {
                let skin = arg(args, 0).and_then(Value::as_str).unwrap_or("");
                if !UI_SKINS.contains(&skin) {
                    return Ok(json!({"ok": false, "error": "Phong cách không hợp lệ."}));
                }
                if let Some(c) = st.cfg.as_object_mut() {
                    c.insert("ui_skin".to_string(), json!(skin));
                }
                Ok(json!({"ok": true, "ui_skin": skin}))
            }
            "set_autostart" => {
                let on = arg(args, 0).and_then(Value::as_bool).unwrap_or(false);
                st.autostart = on;
                Ok(json!({"ok": true, "autostart": st.autostart}))
            }
            "set_close_to_tray" => {
                let on = arg(args, 0).and_then(Value::as_bool).unwrap_or(true);
                if let Some(c) = st.cfg.as_object_mut() {
                    c.insert("close_to_tray".to_string(), Value::Bool(on));
                }
                Ok(json!({"ok": true, "close_to_tray": on}))
            }
            "set_ui_scale" => {
                let raw = arg(args, 0).and_then(Value::as_i64).unwrap_or(100);
                let pct = norm_scale(raw);
                if let Some(c) = st.cfg.as_object_mut() {
                    c.insert("ui_scale".to_string(), json!(pct));
                }
                Ok(json!({"ok": true, "ui_scale": pct}))
            }
            "notify_theme" => Ok(json!({"ok": true})),
            "rescan_all" => {
                st.push_log(
                    "[12:00:00] Đang quét lại toàn bộ kết nối phần cứng (mẫu)...".to_string(),
                );
                Ok(json!({"ok": true}))
            }

            // ------------------------------------------------ Update (OTA) --
            "update_info" => Ok(st.update_info.clone()),
            "update_check" => {
                if let Some(u) = st.update_info.as_object_mut() {
                    u.insert("state".to_string(), json!("none"));
                    u.insert("error".to_string(), json!(""));
                }
                Ok(st.update_info.clone())
            }
            "update_download" | "update_cancel" => Ok(st.update_info.clone()),
            "update_install" => {
                let is_ready = st
                    .update_info
                    .get("state")
                    .and_then(Value::as_str)
                    == Some("ready");
                if is_ready {
                    if let Some(u) = st.update_info.as_object_mut() {
                        u.insert("state".to_string(), json!("error"));
                        u.insert(
                            "error".to_string(),
                            json!("Bộ cài không còn trên đĩa, hãy tải lại."),
                        );
                        u.insert("progress".to_string(), json!(0.0));
                    }
                }
                Ok(st.update_info.clone())
            }
            "update_set_auto" => {
                let on = arg(args, 0).and_then(Value::as_bool).unwrap_or(true);
                if let Some(u) = st.update_info.as_object_mut() {
                    u.insert("auto_check".to_string(), Value::Bool(on));
                }
                let ucfg = ensure_obj(&mut st.cfg, "update");
                if let Some(m) = ucfg.as_object_mut() {
                    m.insert("auto_check".to_string(), Value::Bool(on));
                }
                Ok(st.update_info.clone())
            }
            "update_skip" => {
                let ver = arg(args, 0).and_then(Value::as_str).unwrap_or("");
                if let Some(u) = st.update_info.as_object_mut() {
                    u.insert("skip_version".to_string(), json!(ver));
                }
                let ucfg = ensure_obj(&mut st.cfg, "update");
                if let Some(m) = ucfg.as_object_mut() {
                    m.insert("skip_version".to_string(), json!(ver));
                }
                Ok(st.update_info.clone())
            }
            "get_logs" => Ok(json!({"ok": true, "logs": st.logs})),

            // ------------------------------------------------ Main LCD --
            "mb_lcd_set_draft" => {
                if let Some(patch) = arg(args, 0) {
                    merge_object(&mut st.mb_draft, patch);
                }
                Ok(json!({"ok": true, "draft": st.mb_draft}))
            }
            "mb_lcd_apply" => {
                if let Some(payload) = arg(args, 0).and_then(Value::as_object) {
                    if let Some(mode) = payload.get("mode").and_then(Value::as_i64) {
                        st.cfg["mode"] = json!(mode);
                        st.mb_draft["mode"] = json!(mode);
                    }
                    if let Some(idx) = payload.get("mode_index").and_then(Value::as_i64) {
                        st.cfg["mode_index"] = json!(idx);
                        st.mb_draft["mode_index"] = json!(idx);
                    }
                    if let Some(br) = payload.get("brightness").and_then(Value::as_i64) {
                        st.cfg["brightness"] = json!(br.clamp(0, 100));
                    }
                    if let Some(sb) = payload.get("standby_wallpaper").and_then(Value::as_bool) {
                        st.cfg["standby_wallpaper"] = Value::Bool(sb);
                    }
                    if let Some(live) = payload.get("live") {
                        let dst = ensure_obj(&mut st.cfg, "live");
                        merge_object(dst, live);
                        if let Some(th) = dst.get("theme").and_then(Value::as_i64) {
                            st.mb_draft["theme"] = json!(th);
                        }
                    }
                }
                let br = st.cfg.get("brightness").and_then(Value::as_i64).unwrap_or(80);
                st.push_log(format!(
                    "[12:00:00] Đã áp dụng màn hình chính (độ sáng {br}%)."
                ));
                Ok(json!({"ok": true}))
            }
            "mb_lcd_scan_sensors" => Ok(st.mb_lcd_scan_sensors.clone()),
            "mb_lcd_pick_image" => Ok(json!({"ok": false, "cancelled": true})),
            "mb_lcd_upload_image" => {
                let opts = arg(args, 0).and_then(Value::as_object);
                let prev_img = st.cfg.get("image").and_then(Value::as_object);
                let path = opts
                    .and_then(|o| o.get("path"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        prev_img
                            .and_then(|p| p.get("path"))
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                    })
                    .unwrap_or("")
                    .to_string();
                if path.is_empty() {
                    return Ok(json!({"ok": false, "error": "Chưa chọn tệp ảnh hợp lệ."}));
                }
                let fit = opts
                    .and_then(|o| o.get("fit"))
                    .and_then(Value::as_str)
                    .or_else(|| prev_img.and_then(|p| p.get("fit")).and_then(Value::as_str))
                    .unwrap_or("cover")
                    .to_string();
                let rotate = opts
                    .and_then(|o| o.get("rotate"))
                    .and_then(Value::as_i64)
                    .or_else(|| prev_img.and_then(|p| p.get("rotate")).and_then(Value::as_i64))
                    .unwrap_or(0);
                let quality = opts
                    .and_then(|o| o.get("quality"))
                    .and_then(Value::as_i64)
                    .or_else(|| prev_img.and_then(|p| p.get("quality")).and_then(Value::as_i64))
                    .unwrap_or(90);
                let slot = opts
                    .and_then(|o| o.get("slot"))
                    .and_then(Value::as_i64)
                    .or_else(|| prev_img.and_then(|p| p.get("slot")).and_then(Value::as_i64))
                    .unwrap_or(0)
                    .clamp(0, 255);

                {
                    let img = ensure_obj(&mut st.cfg, "image");
                    img["path"] = json!(path);
                    img["fit"] = json!(fit);
                    img["rotate"] = json!(rotate);
                    img["quality"] = json!(quality);
                    img["slot"] = json!(slot);
                }
                st.cfg["mode"] = json!(MODE_SLOT);
                st.cfg["mode_index"] = json!(slot);
                st.mb_draft["mode"] = json!(MODE_SLOT);
                st.mb_draft["mode_index"] = json!(slot);
                st.mb_draft["image_path"] = json!(path);
                st.mb_draft["image_fit"] = json!(fit);
                st.mb_draft["image_rotate"] = json!(rotate);
                if !st.used_slots.contains(&slot) {
                    st.used_slots.push(slot);
                    st.used_slots.sort_unstable();
                }
                st.push_log(format!("[12:00:00] Đã nạp ảnh vào ô {slot}."));
                Ok(json!({"ok": true}))
            }
            "mb_lcd_delete_slot" => {
                let slot = arg(args, 0)
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .clamp(0, 255);
                st.used_slots.retain(|&s| s != slot);
                Ok(json!({"ok": true, "used_slots": st.used_slots}))
            }
            "mb_lcd_clear_slots" => {
                st.used_slots.clear();
                Ok(json!({"ok": true, "used_slots": []}))
            }

            // ------------------------------------------------ Main LED & RAM LED --
            "led_temp_defaults" => {
                let src = arg(args, 0).and_then(Value::as_str).unwrap_or("cpu");
                let out = st
                    .led_temp_defaults
                    .get(src)
                    .or_else(|| st.led_temp_defaults.get("cpu"))
                    .cloned()
                    .unwrap_or_else(|| json!({"ok": true, "source": src}));
                Ok(out)
            }
            "led_presets" => Ok(st.led_presets.clone()),
            "led_apply_preset" => {
                let pid = arg(args, 0).and_then(Value::as_str).unwrap_or("");
                let preset = st
                    .led_presets
                    .get("presets")
                    .and_then(Value::as_array)
                    .and_then(|arr| {
                        arr.iter()
                            .find(|p| p.get("id").and_then(Value::as_str) == Some(pid))
                            .cloned()
                    });
                let Some(p) = preset else {
                    return Ok(json!({"ok": false, "error": format!("Mẫu LED không hợp lệ: {pid}")}));
                };
                let water_def = st.led_temp_defaults.get("water").cloned();
                {
                    let mb = ensure_obj(&mut st.cfg, "mb_led");
                    mb["sync"] = Value::Bool(true);
                    let all = ensure_obj(mb, "all");
                    if let Some(mode) = p.get("mode").cloned() {
                        all["mode"] = mode;
                    }
                    if let Some(col) = p.get("color").and_then(Value::as_str) {
                        if !col.is_empty() {
                            all["color"] = json!(col);
                        }
                    }
                    if pid == "water_temp" {
                        if let Some(d) = water_def {
                            let temp = ensure_obj(mb, "temp");
                            temp["source"] = json!("water");
                            for k in ["t_low", "t_high", "colors"] {
                                if let Some(v) = d.get(k).cloned() {
                                    temp[k] = v;
                                }
                            }
                        }
                    }
                }
                {
                    let rl = ensure_obj(&mut st.cfg, "ram_led");
                    rl["sync_mb"] = Value::Bool(true);
                    rl["enabled"] = Value::Bool(true);
                    rl["speed"] = json!(2);
                }
                Ok(json!({
                    "ok": true,
                    "mb_led": st.cfg.get("mb_led").cloned().unwrap_or(Value::Null),
                    "ram_led": st.cfg.get("ram_led").cloned().unwrap_or(Value::Null),
                }))
            }
            "mb_led_save" => {
                if let Some(patch) = arg(args, 0).and_then(Value::as_object) {
                    let mb = ensure_obj(&mut st.cfg, "mb_led");
                    for (k, v) in patch {
                        match k.as_str() {
                            "all" => merge_object(ensure_obj(mb, "all"), v),
                            "temp" => merge_object(ensure_obj(mb, "temp"), v),
                            "ports" => {
                                if let Some(pm) = v.as_object() {
                                    let ports = ensure_obj(mb, "ports");
                                    for (pid, pv) in pm {
                                        if let Some(dst_p) = ports.get_mut(pid) {
                                            merge_object(dst_p, pv);
                                        }
                                    }
                                }
                            }
                            _ => {
                                mb[k] = v.clone();
                            }
                        }
                    }
                    if let Some(sel) = patch.get("sel").cloned() {
                        ensure_obj(&mut st.applied, "mb_led")["sel"] = sel;
                    }
                }
                Ok(json!({"ok": true, "mb_led": st.cfg.get("mb_led").cloned().unwrap_or(Value::Null)}))
            }
            "mb_led_apply" => {
                let only_id = arg(args, 0)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                if let Some(pid) = only_id {
                    let valid = st
                        .cfg
                        .get("mb_led")
                        .and_then(|m| m.get("ports"))
                        .and_then(|p| p.get(pid))
                        .is_some();
                    if !valid {
                        return Ok(json!({"ok": false, "error": "Cổng không hợp lệ."}));
                    }
                }
                commit_section(&mut st, "mb_led");
                commit_section(&mut st, "ram_led");
                st.push_log("[12:00:00] Đã áp dụng đèn ARGB main.".to_string());
                Ok(json!({"ok": true, "dynamic_lighting": false}))
            }
            "mb_led_all_off" => {
                {
                    let mb = ensure_obj(&mut st.cfg, "mb_led");
                    if let Some(ports) = mb.get_mut("ports").and_then(Value::as_object_mut) {
                        for p in ports.values_mut() {
                            if let Some(pm) = p.as_object_mut() {
                                pm.insert("off".to_string(), Value::Bool(true));
                            }
                        }
                    }
                }
                ensure_obj(&mut st.cfg, "ram_led")["effect"] = json!("off");
                Ok(json!({
                    "ok": true,
                    "mb_led": st.cfg.get("mb_led").cloned().unwrap_or(Value::Null),
                    "ram_led": st.cfg.get("ram_led").cloned().unwrap_or(Value::Null),
                }))
            }
            "mb_led_identify" => {
                let pid = arg(args, 0).and_then(Value::as_str).unwrap_or("");
                let exists = st
                    .cfg
                    .get("mb_led")
                    .and_then(|m| m.get("ports"))
                    .and_then(|p| p.get(pid))
                    .is_some();
                if !exists {
                    return Ok(json!({"ok": false, "error": "Cổng không hợp lệ."}));
                }
                Ok(json!({"ok": true}))
            }
            "mb_led_detect" => Ok(json!({"ok": true, "n_argb": 4})),
            "ram_led_info" => Ok(st.ram_led_info.clone()),
            "ram_led_save" => {
                if let Some(patch) = arg(args, 0).and_then(Value::as_object) {
                    let rl = ensure_obj(&mut st.cfg, "ram_led");
                    for k in ["enabled", "sync_mb", "effect", "color", "speed", "brightness"] {
                        if let Some(v) = patch.get(k) {
                            rl[k] = v.clone();
                        }
                    }
                }
                Ok(json!({"ok": true, "ram_led": st.cfg.get("ram_led").cloned().unwrap_or(Value::Null)}))
            }

            // ------------------------------------------------ Water cooling --
            "water_info" => {
                let mut info = st.water_info.clone();
                if let Some(src) = st
                    .applied
                    .get("water")
                    .and_then(|w| w.get("source"))
                    .cloned()
                {
                    info["source"] = src;
                }
                Ok(info)
            }
            "water_save" => {
                let apply_now = arg(args, 1).and_then(Value::as_bool).unwrap_or(false);
                if let Some(patch) = arg(args, 0).and_then(Value::as_object) {
                    let w = ensure_obj(&mut st.cfg, "water");
                    for k in ["source", "alarm_temp", "alarm_pressure_mbar"] {
                        if let Some(v) = patch.get(k) {
                            w[k] = v.clone();
                        }
                    }
                    if apply_now {
                        let aw = ensure_obj(&mut st.applied, "water");
                        for k in ["source", "alarm_temp", "alarm_pressure_mbar"] {
                            if let Some(v) = patch.get(k) {
                                aw[k] = v.clone();
                            }
                        }
                    }
                }
                Ok(json!({"ok": true, "water": st.cfg.get("water").cloned().unwrap_or(Value::Null)}))
            }
            "water_default_curve" => Ok(st.water_default_curve.clone()),

            // ------------------------------------------------ Aqua Computer --
            "aqua_info" => Ok(st.aqua_info.clone()),
            "aqua_set_channel" => {
                let channel = arg(args, 0).and_then(Value::as_str).unwrap_or("");
                if !matches!(channel, "pump" | "fan") {
                    return Ok(json!({"ok": false, "error": "Kênh không hợp lệ (chỉ 'pump' hoặc 'fan')"}));
                }
                let Some(patch) = arg(args, 1).and_then(Value::as_object) else {
                    return Ok(json!({"ok": false, "error": "Dữ liệu không hợp lệ"}));
                };
                let mode = patch.get("mode").and_then(Value::as_str).unwrap_or("");
                if !matches!(mode, "manual" | "curve") {
                    return Ok(json!({"ok": false, "error": "Chỉ ghi được chế độ tay (manual) hoặc đường cong (curve)"}));
                }
                let ch = ensure_obj(ensure_obj(&mut st.aqua_info, "d5"), channel);
                ch["mode"] = json!(mode);
                if mode == "manual" {
                    if let Some(pct) = patch.get("pct") {
                        ch["pct"] = pct.clone();
                    }
                } else if let Some(curve) = patch.get("curve") {
                    ch["curve"] = curve.clone();
                }
                Ok(json!({
                    "ok": true,
                    "saved": true,
                    "d5": st.aqua_info.get("d5").cloned().unwrap_or(Value::Null),
                }))
            }
            "aqua_set_light" => {
                let device = arg(args, 0).and_then(Value::as_str).unwrap_or("");
                if !matches!(device, "d5" | "leak") {
                    return Ok(json!({"ok": false, "error": "Thiết bị không hợp lệ"}));
                }
                let Some(patch) = arg(args, 1).and_then(Value::as_object) else {
                    return Ok(json!({"ok": false, "error": "Dữ liệu không hợp lệ"}));
                };
                if !patch.contains_key("brightness") && !patch.contains_key("on") {
                    return Ok(json!({"ok": false, "error": "Thiếu tham số đèn (brightness/on)"}));
                }
                let light = ensure_obj(ensure_obj(&mut st.aqua_info, device), "light");
                if let Some(br) = patch.get("brightness") {
                    light["brightness"] = br.clone();
                }
                if let Some(on) = patch.get("on") {
                    light["on"] = on.clone();
                }
                let mut out = Map::new();
                out.insert("ok".to_string(), Value::Bool(true));
                out.insert("saved".to_string(), Value::Bool(true));
                out.insert(
                    device.to_string(),
                    st.aqua_info.get(device).cloned().unwrap_or(Value::Null),
                );
                Ok(Value::Object(out))
            }
            "aqua_set_rgb" => {
                let device = arg(args, 0).and_then(Value::as_str).unwrap_or("");
                let zone = arg(args, 1).and_then(Value::as_str).unwrap_or("");
                if !matches!(device, "d5" | "leak") {
                    return Ok(json!({"ok": false, "error": "Thiết bị không hợp lệ"}));
                }
                if !matches!(zone, "ring" | "header") || (device == "leak" && zone == "header") {
                    return Ok(json!({"ok": false, "error": "Vùng đèn không hợp lệ"}));
                }
                let Some(rgb) = arg(args, 2) else {
                    return Ok(json!({"ok": false, "error": "Dữ liệu RGB không hợp lệ"}));
                };
                let rgb_map = ensure_obj(ensure_obj(&mut st.aqua_info, device), "rgb");
                rgb_map[zone] = rgb.clone();
                let mut out = Map::new();
                out.insert("ok".to_string(), Value::Bool(true));
                out.insert("saved".to_string(), Value::Bool(true));
                out.insert(
                    device.to_string(),
                    st.aqua_info.get(device).cloned().unwrap_or(Value::Null),
                );
                Ok(Value::Object(out))
            }
            "aqua_restore" => {
                let device = arg(args, 0).and_then(Value::as_str).unwrap_or("");
                if !matches!(device, "d5" | "leak") {
                    return Ok(json!({"ok": false, "error": "Thiết bị không hợp lệ"}));
                }
                if let Some(orig) = st.aqua_initial.get(device).cloned() {
                    st.aqua_info[device] = orig;
                }
                let mut out = Map::new();
                out.insert("ok".to_string(), Value::Bool(true));
                out.insert("saved".to_string(), Value::Bool(true));
                out.insert(
                    device.to_string(),
                    st.aqua_info.get(device).cloned().unwrap_or(Value::Null),
                );
                Ok(Value::Object(out))
            }
            "aqua_stop_suite" => {
                let live = ensure_obj(&mut st.aqua_info, "live");
                if let Some(o) = live.as_object_mut() {
                    o.insert("aquasuite".to_string(), Value::Bool(false));
                }
                st.push_log("[12:00:00] Đã tắt aquasuite chạy ngầm.".to_string());
                Ok(json!({"ok": true, "running": false}))
            }

            // ------------------------------------------------ Main Fan --
            "mb_fan_save" => {
                let apply_now = arg(args, 1).and_then(Value::as_bool).unwrap_or(false);
                if let Some(patch) = arg(args, 0).and_then(Value::as_object) {
                    let fc = ensure_obj(&mut st.cfg, "mb_fan");
                    for (k, v) in patch {
                        if k == "channels" {
                            if let Some(cm) = v.as_object() {
                                let chs = ensure_obj(fc, "channels");
                                for (cid, cv) in cm {
                                    if let Some(dst_c) = chs.get_mut(cid) {
                                        merge_object(dst_c, cv);
                                    }
                                }
                            }
                        } else {
                            fc[k] = v.clone();
                        }
                    }
                    let af = ensure_obj(&mut st.applied, "mb_fan");
                    for k in ["sel", "hide_zero", "restore_on_exit"] {
                        if let Some(v) = patch.get(k) {
                            af[k] = v.clone();
                        }
                    }
                    if let Some(cm) = patch.get("channels").and_then(Value::as_object) {
                        let achs = ensure_obj(af, "channels");
                        for (cid, cv) in cm {
                            if let (Some(dst_c), Some(src_c)) =
                                (achs.get_mut(cid), cv.as_object())
                            {
                                for k in ["label", "spot"] {
                                    if let Some(v) = src_c.get(k) {
                                        dst_c[k] = v.clone();
                                    }
                                }
                            }
                        }
                    }
                }
                if apply_now {
                    commit_section(&mut st, "mb_fan");
                    commit_section(&mut st, "water");
                }
                Ok(json!({"ok": true, "mb_fan": st.cfg.get("mb_fan").cloned().unwrap_or(Value::Null)}))
            }
            "mb_fan_apply_preset" => {
                let key = arg(args, 0).and_then(Value::as_str).unwrap_or("");
                let cid_opt = arg(args, 1).map(|v| match v {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                });
                let preset = st
                    .bootstrap
                    .get("fan_presets")
                    .and_then(Value::as_array)
                    .and_then(|arr| {
                        arr.iter()
                            .find(|p| p.get("key").and_then(Value::as_str) == Some(key))
                            .cloned()
                    });
                let Some(p) = preset else {
                    return Ok(json!({"ok": false, "error": "Hồ sơ không tồn tại."}));
                };
                let pts = p.get("points").cloned().unwrap_or(Value::Null);
                let fc = ensure_obj(&mut st.cfg, "mb_fan");
                fc["preset"] = json!(key);
                if let Some(chs) = fc.get_mut("channels").and_then(Value::as_object_mut) {
                    for (k, ch) in chs.iter_mut() {
                        if let Some(ref only) = cid_opt {
                            if k != only {
                                continue;
                            }
                        }
                        if pts.is_null() {
                            ch["mode"] = json!("bios");
                        } else {
                            ch["mode"] = json!("curve");
                            let is_pump = ch.get("pump").and_then(Value::as_bool).unwrap_or(false);
                            let floor = if is_pump {
                                ch.get("min_pct").and_then(Value::as_i64).unwrap_or(30)
                            } else {
                                0
                            };
                            if let Some(arr) = pts.as_array() {
                                let clamped: Vec<Value> = arr
                                    .iter()
                                    .filter_map(|pt| {
                                        let a = pt.as_array()?;
                                        let t = a.first()?.as_i64()?;
                                        let pct = a.get(1)?.as_i64()?;
                                        Some(json!([t, pct.max(floor)]))
                                    })
                                    .collect();
                                ch["points"] = Value::Array(clamped);
                            }
                        }
                    }
                }
                Ok(json!({"ok": true, "mb_fan": st.cfg.get("mb_fan").cloned().unwrap_or(Value::Null)}))
            }
            "mb_fan_apply_all" => {
                commit_section(&mut st, "mb_fan");
                commit_section(&mut st, "water");
                Ok(json!({"ok": true}))
            }
            "mb_fan_restore_all" => {
                let fc = ensure_obj(&mut st.cfg, "mb_fan");
                fc["preset"] = json!("bios");
                if let Some(chs) = fc.get_mut("channels").and_then(Value::as_object_mut) {
                    for ch in chs.values_mut() {
                        ch["mode"] = json!("bios");
                    }
                }
                Ok(json!({"ok": true, "mb_fan": st.cfg.get("mb_fan").cloned().unwrap_or(Value::Null)}))
            }
            "mb_fan_identify" | "mb_fan_redetect" => Ok(json!({"ok": true})),

            // ------------------------------------------------ SSD & UI state --
            "ssd_watch" => {
                st.ssd_watch = arg(args, 0).and_then(Value::as_bool).unwrap_or(false);
                Ok(json!({"ok": true, "error": null}))
            }
            "ui_state" => {
                let view = arg(args, 0)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let sub = arg(args, 1)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                st.ui_view = (view, sub);
                Ok(json!({"ok": true}))
            }
            "ssd_save" => {
                if let Some(patch) = arg(args, 0) {
                    let s = ensure_obj(&mut st.cfg, "ssd");
                    merge_object(s, patch);
                    if let Some(sel) = patch.get("sel").cloned() {
                        ensure_obj(&mut st.applied, "ssd")["sel"] = sel;
                    }
                }
                Ok(json!({"ok": true, "ssd": st.cfg.get("ssd").cloned().unwrap_or(Value::Null)}))
            }
            "ssd_apply" => {
                commit_section(&mut st, "ssd");
                st.push_log("[12:00:00] Đã áp dụng cài đặt SSD.".to_string());
                Ok(json!({"ok": true}))
            }

            // ------------------------------------------------ Legacy VGA --
            "vga_lcd_save" => {
                if let Some(patch) = arg(args, 0) {
                    merge_object(ensure_obj(&mut st.cfg, "gpu"), patch);
                }
                Ok(json!({"ok": true, "gpu": st.cfg.get("gpu").cloned().unwrap_or(Value::Null)}))
            }
            "vga_lcd_pick_file" => Ok(json!({"ok": false, "cancelled": true})),
            "vga_led_save" => {
                if let Some(patch) = arg(args, 0).and_then(Value::as_object) {
                    let g = ensure_obj(&mut st.cfg, "gpu");
                    for (k, v) in patch {
                        if k == "temp_led" {
                            merge_object(ensure_obj(g, "temp_led"), v);
                        } else {
                            g[k] = v.clone();
                        }
                    }
                }
                Ok(json!({"ok": true, "gpu": st.cfg.get("gpu").cloned().unwrap_or(Value::Null)}))
            }
            "vga_led_all_off" => {
                let g = ensure_obj(&mut st.cfg, "gpu");
                g["rgb_sync"] = Value::Bool(false);
                if let Some(zs) = g.get_mut("rgb_zones").and_then(Value::as_array_mut) {
                    for z in zs {
                        if let Some(zm) = z.as_object_mut() {
                            zm.insert("off".to_string(), Value::Bool(true));
                        }
                    }
                }
                Ok(json!({"ok": true, "gpu": st.cfg.get("gpu").cloned().unwrap_or(Value::Null)}))
            }
            "vga_lcd_set_mode"
            | "vga_lcd_power"
            | "vga_lcd_apply_dash"
            | "vga_lcd_set_feed"
            | "vga_lcd_apply_carousel"
            | "vga_lcd_upload"
            | "vga_lcd_save_flash"
            | "vga_lcd_recover"
            | "vga_led_apply"
            | "vga_led_identify" => Ok(json!({"ok": false, "error": GPU_LEGACY_ERR})),

            "vga_ctl_info" => {
                let led_on = st.cfg["vga"]["led"]["enabled"] == true;
                let fixed = st.cfg["vga"]["fan"]["fixed_pct"].as_u64().unwrap_or(40);
                let fan_on = st.cfg["vga"]["fan"]["enabled"] == true;
                Ok(json!({
                    "ok": true,
                    "led": {"supported": true, "reason": null, "verified": led_on,
                            "firmware": led_on.then_some("AUMA0-E6K5-1113"),
                            "count": if led_on { 30 } else { 0 }},
                    "fan": {"supported": true, "reason": null, "count": 3,
                            "min_pct": 30, "max_pct": 100,
                            "pct": vec![fan_on.then_some(fixed); 3], "rpm": [null, null, null]}
                }))
            }
            "vga_ctl_save" => {
                let vga = crate::backend::vga_ctl::merge_config(&st.cfg["vga"], args.first());
                st.cfg["vga"] = vga.clone();
                Ok(json!({"ok": true, "vga": vga}))
            }

            // ------------------------------------------------ TURZX 5.2" --
            "turzx_info" => Ok(st.turzx_info.clone()),
            "turzx_save" => {
                if let Some(patch) = arg(args, 0).and_then(Value::as_object) {
                    let t = ensure_obj(&mut st.cfg, "turzx");
                    if let Some(lmap) = patch.get("layouts").and_then(Value::as_object) {
                        let layouts = ensure_obj(t, "layouts");
                        for (lid, layout) in lmap {
                            if let Some(mut lobj) = layout.as_object().cloned() {
                                lobj.insert("edited".to_string(), Value::Bool(true));
                                layouts[lid] = Value::Object(lobj);
                            }
                        }
                    }
                    for k in [
                        "enabled",
                        "brightness",
                        "rotate",
                        "fps",
                        "active",
                        "quota_state",
                    ] {
                        if let Some(v) = patch.get(k) {
                            t[k] = v.clone();
                        }
                    }
                }
                Ok(json!({"ok": true, "turzx": st.cfg.get("turzx").cloned().unwrap_or(Value::Null)}))
            }
            "turzx_apply" => {
                commit_section(&mut st, "turzx");
                if let Some(active) = st
                    .cfg
                    .get("turzx")
                    .and_then(|t| t.get("active"))
                    .cloned()
                {
                    st.turzx_info["active"] = active;
                }
                st.push_log("[12:00:00] Đã áp dụng cấu hình màn TURZX 5.2\".".to_string());
                Ok(json!({"ok": true}))
            }
            "turzx_preview" => {
                let lid = arg(args, 0)
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
                    .or_else(|| {
                        st.cfg
                            .get("turzx")
                            .and_then(|t| t.get("active"))
                            .and_then(Value::as_str)
                            .map(ToString::to_string)
                    })
                    .unwrap_or_default();

                if let Some(prev) = st.turzx_preview.get(&lid) {
                    return Ok(prev.clone());
                }
                let layout_opt = st
                    .cfg
                    .get("turzx")
                    .and_then(|t| t.get("layouts"))
                    .and_then(|ls| ls.get(&lid))
                    .cloned();
                let Some(layout) = layout_opt else {
                    return Ok(json!({
                        "ok": false,
                        "error": "Không tìm thấy bố cục.",
                        "png": "",
                        "w": 0,
                        "h": 0,
                    }));
                };
                let tpl_id = layout
                    .get("template")
                    .and_then(Value::as_str)
                    .unwrap_or(&lid);
                if let Some(arr) = st.turzx_templates.as_array() {
                    if let Some(tpl) = arr
                        .iter()
                        .find(|t| t.get("id").and_then(Value::as_str) == Some(tpl_id))
                    {
                        let orient = tpl
                            .get("orient")
                            .and_then(Value::as_str)
                            .unwrap_or("landscape");
                        let (w, h) = if orient == "portrait" {
                            (720, 1280)
                        } else {
                            (1280, 720)
                        };
                        return Ok(json!({
                            "ok": true,
                            "png": tpl.get("png").cloned().unwrap_or_else(|| json!("")),
                            "w": w,
                            "h": h,
                        }));
                    }
                }
                let orient = layout
                    .get("orient")
                    .and_then(Value::as_str)
                    .unwrap_or("landscape");
                let key = if orient == "portrait" { "doc" } else { "_default" };
                Ok(st
                    .turzx_preview
                    .get(key)
                    .or_else(|| st.turzx_preview.get("_default"))
                    .cloned()
                    .unwrap_or_else(|| json!({"ok": true, "png": "", "w": 1280, "h": 720})))
            }
            "turzx_sources" => Ok(st.turzx_sources.clone()),
            "turzx_widget_types" => Ok(st.turzx_widget_types.clone()),
            "turzx_templates" => Ok(st.turzx_templates.clone()),
            "turzx_add_layout" => {
                let template_id = arg(args, 0)
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string);
                let custom_name = arg(args, 1)
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string);

                let base_layout = if let Some(ref tid) = template_id {
                    // Chi lay tu danh sach mau co san, khong lay bo cuc dang sua trong cfg
                    let tpl_meta = st
                        .turzx_templates
                        .as_array()
                        .and_then(|arr| {
                            arr.iter()
                                .find(|t| t.get("id").and_then(Value::as_str) == Some(tid.as_str()))
                        })
                        .cloned();
                    let Some(tpl_meta) = tpl_meta else {
                        return Ok(json!({
                            "ok": false,
                            "error": "Mẫu không tồn tại.",
                            "turzx": st.cfg.get("turzx").cloned().unwrap_or(Value::Null),
                        }));
                    };
                    if let Some(orig) = st.turzx_template_layouts.get(tid).cloned() {
                        orig
                    } else {
                        json!({
                            "name": tpl_meta.get("name").and_then(Value::as_str).unwrap_or(tid),
                            "orient": tpl_meta.get("orient").and_then(Value::as_str).unwrap_or("landscape"),
                            "background": {"type": "color", "value": "#0a0a0d"},
                            "widgets": [],
                            "template": tid,
                        })
                    }
                } else {
                    json!({
                        "name": custom_name.clone().unwrap_or_else(|| "Bố cục mới".to_string()),
                        "orient": "landscape",
                        "background": {"type": "color", "value": "#0a0a0d"},
                        "widgets": [],
                    })
                };

                st.layout_seq += 1;
                let new_id = format!("layout_mock_{}", st.layout_seq);
                let mut layout = base_layout;
                if let Some(nm) = custom_name {
                    layout["name"] = json!(nm);
                }
                let t = ensure_obj(&mut st.cfg, "turzx");
                ensure_obj(t, "layouts")[&new_id] = layout;
                t["active"] = json!(new_id);
                Ok(json!({
                    "ok": true,
                    "id": new_id,
                    "turzx": st.cfg.get("turzx").cloned().unwrap_or(Value::Null),
                }))
            }
            "turzx_delete_layout" => {
                let lid = arg(args, 0).and_then(Value::as_str).unwrap_or("");
                let t = ensure_obj(&mut st.cfg, "turzx");
                let layouts = ensure_obj(t, "layouts");
                let Some(lmap) = layouts.as_object_mut() else {
                    return Ok(json!({"ok": false, "error": "Bố cục không tồn tại."}));
                };
                if !lmap.contains_key(lid) {
                    return Ok(json!({
                        "ok": false,
                        "error": "Bố cục không tồn tại.",
                        "turzx": st.cfg.get("turzx").cloned().unwrap_or(Value::Null),
                    }));
                }
                if lmap.len() <= 1 {
                    return Ok(json!({
                        "ok": false,
                        "error": "Không thể xoá bố cục cuối cùng.",
                        "turzx": st.cfg.get("turzx").cloned().unwrap_or(Value::Null),
                    }));
                }
                lmap.remove(lid);
                let first_key = lmap.keys().next().cloned().unwrap_or_default();
                if t.get("active").and_then(Value::as_str) == Some(lid) {
                    t["active"] = json!(first_key);
                }
                Ok(json!({"ok": true, "turzx": st.cfg.get("turzx").cloned().unwrap_or(Value::Null)}))
            }
            "turzx_duplicate_layout" => {
                let lid = arg(args, 0).and_then(Value::as_str).unwrap_or("");
                let src = st
                    .cfg
                    .get("turzx")
                    .and_then(|t| t.get("layouts"))
                    .and_then(|ls| ls.get(lid))
                    .cloned();
                let Some(mut dup) = src else {
                    return Ok(json!({
                        "ok": false,
                        "error": "Bố cục không tồn tại.",
                        "turzx": st.cfg.get("turzx").cloned().unwrap_or(Value::Null),
                    }));
                };
                st.layout_seq += 1;
                let new_id = format!("layout_mock_{}", st.layout_seq);
                let orig_name = dup
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(lid);
                dup["name"] = json!(format!("{orig_name} (bản sao)"));
                let t = ensure_obj(&mut st.cfg, "turzx");
                ensure_obj(t, "layouts")[&new_id] = dup;
                t["active"] = json!(new_id);
                Ok(json!({
                    "ok": true,
                    "id": new_id,
                    "turzx": st.cfg.get("turzx").cloned().unwrap_or(Value::Null),
                }))
            }
            "turzx_pick_file" => {
                let kind = arg(args, 0)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase();
                if !matches!(kind.as_str(), "image" | "gif" | "video") {
                    return Ok(json!({"ok": false, "error": "Loại tệp không hợp lệ."}));
                }
                Ok(json!({"ok": false, "cancelled": true}))
            }

            _ => Err(ApiError::new(
                "AttributeError",
                format!("Không có phương thức API: {method}"),
            )),
        }
    }
}
