//! Cac API thiet lap giao dien, nuoc, RAM/SSD chi doc (khong cham thiet bi ghi).

use super::source::{SSD_READ_INTERVAL};
use super::system;
use super::{
    as_bool, as_int, as_text, ram_guard_tick, Controller, UI_SKINS,
};
use astryx_core::{aura, config, water};
use serde_json::{json, Value};
use std::sync::Arc;
use std::thread;

impl Controller {
    /// `AstryxJsApi.set_ui_theme`.
    pub fn set_ui_theme(&self, mode: Option<&Value>) -> Value {
        let mode = as_text(mode);
        if !matches!(mode.as_str(), "light" | "system" | "dark") {
            return json!({"ok": false, "error": "Chủ đề không hợp lệ."});
        }
        {
            let mut g = self.lock();
            if let Some(m) = g.store.cfg.as_object_mut() {
                m.insert("ui_theme".to_string(), Value::String(mode.clone()));
            }
        }
        self.save_cfg();
        let sys_theme = self.source.system_theme();
        json!({"ok": true, "ui_theme": mode, "sys_theme": sys_theme})
    }

    /// `AstryxJsApi.set_ui_skin`.
    pub fn set_ui_skin(&self, skin: Option<&Value>) -> Value {
        let skin = as_text(skin);
        if !UI_SKINS.contains(&skin.as_str()) {
            return json!({"ok": false, "error": "Phong cách không hợp lệ."});
        }
        {
            let mut g = self.lock();
            if let Some(m) = g.store.cfg.as_object_mut() {
                m.insert("ui_skin".to_string(), Value::String(skin.clone()));
            }
        }
        self.save_cfg();
        json!({"ok": true, "ui_skin": skin})
    }

    /// `AstryxJsApi.set_ui_scale` (100/125/150; khac -> 100 nhu `win_guard.norm_scale`).
    pub fn set_ui_scale(&self, pct: Option<&Value>) -> Value {
        let raw = as_int(pct, 100).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        let pct = crate::window_scale::norm_scale(raw);
        let old = {
            let mut g = self.lock();
            let cur = as_int(g.store.cfg.get("ui_scale"), 100)
                .clamp(i32::MIN as i64, i32::MAX as i64) as i32;
            let old = crate::window_scale::norm_scale(cur);
            if let Some(m) = g.store.cfg.as_object_mut() {
                m.insert("ui_scale".to_string(), json!(pct));
            }
            old
        };
        self.save_cfg();
        // Chi bao cua so khi muc thuc su doi (bam lai muc cu -> khong doi khung).
        if pct != old {
            if let Some(h) = self.ui_hooks() {
                h.on_ui_scale(pct);
            }
        }
        json!({"ok": true, "ui_scale": pct})
    }

    /// `AstryxJsApi.set_close_to_tray`.
    pub fn set_close_to_tray(&self, on: Option<&Value>) -> Value {
        let on = as_bool(on, false);
        {
            let mut g = self.lock();
            if let Some(m) = g.store.cfg.as_object_mut() {
                m.insert("close_to_tray".to_string(), Value::Bool(on));
            }
        }
        self.save_cfg();
        json!({"ok": true, "close_to_tray": on})
    }

    /// `AstryxJsApi.led_temp_defaults`.
    pub fn led_temp_defaults(&self, source: Option<&Value>) -> Value {
        let src = source.cloned().unwrap_or(Value::Null);
        let mut args = vec![src];
        match aura::eval("led_temp_defaults", &mut args) {
            Ok(v) => v,
            Err(e) => json!({"ok": false, "error": e.msg}),
        }
    }

    /// `AstryxJsApi.led_presets`.
    pub fn led_presets(&self) -> Value {
        match aura::eval("led_presets", &mut []) {
            Ok(v) => v,
            Err(e) => json!({"ok": false, "presets": [], "error": e.msg}),
        }
    }

    /// `AstryxJsApi.water_default_curve`.
    pub fn water_default_curve(&self) -> Value {
        water::default_curve()
    }

    /// `AstryxJsApi.water_save`: sua nhap cfg["water"], `apply_now` thi doi ban da ap dung.
    pub fn water_save(&self, patch: Option<&Value>, apply_now: Option<&Value>) -> Value {
        let apply_now = as_bool(apply_now, false);
        let patch = patch.and_then(Value::as_object).cloned();
        let keys = ["source", "alarm_temp", "alarm_pressure_mbar"];
        let mut g = self.lock();
        let mut cfg = g.store.cfg.clone();
        let fill_ok = water::fill_cfg(&mut cfg).is_ok();
        if !fill_ok {
            return json!({
                "ok": false,
                "error": "Dữ liệu nước làm mát không hợp lệ.",
                "water": g.store.cfg.get("water").cloned().unwrap_or_else(|| json!({})),
            });
        }
        if let Some(p) = &patch {
            if let Some(w) = cfg.get_mut("water").and_then(Value::as_object_mut) {
                for k in keys {
                    if let Some(v) = p.get(k) {
                        w.insert(k.to_string(), v.clone());
                    }
                }
            }
        }
        let w = match water::fill_cfg(&mut cfg) {
            Ok(v) => v,
            Err(e) => {
                return json!({
                    "ok": false,
                    "error": e.msg,
                    "water": g.store.cfg.get("water").cloned().unwrap_or_else(|| json!({})),
                })
            }
        };
        g.store.cfg = cfg;
        if apply_now {
            if let Some(p) = &patch {
                let mut applied = g.store.applied.clone();
                if water::fill_cfg(&mut applied).is_ok() {
                    if let Some(aw) = applied.get_mut("water").and_then(Value::as_object_mut) {
                        for k in keys {
                            if p.contains_key(k) {
                                if let Some(v) = g
                                    .store
                                    .cfg
                                    .get("water")
                                    .and_then(|w| w.get(k))
                                    .cloned()
                                {
                                    aw.insert(k.to_string(), v);
                                }
                            }
                        }
                    }
                    g.store.applied = applied;
                }
            }
        }
        drop(g);
        self.save_cfg();
        let out = {
            let g = self.lock();
            g.store
                .cfg
                .get("water")
                .cloned()
                .unwrap_or_else(|| w.clone())
        };
        json!({"ok": true, "water": out})
    }

    /// `AstryxJsApi.ssd_watch`.
    pub fn ssd_watch(&self, on: Option<&Value>) -> Value {
        let on = as_bool(on, false);
        {
            let mut g = self.lock();
            g.ssd_watch = on;
        }
        let ready = self.source.sensors_ready();
        if ready && on {
            self.source.set_storage(SSD_READ_INTERVAL);
            let snap = self.source.storage_snapshot(false);
            let has_ts = snap
                .get("age")
                .map(|v| !v.is_null())
                .unwrap_or(false);
            if !has_ts {
                self.source.read_storage_once();
            }
        }
        json!({
            "ok": ready,
            "error": if ready { Value::Null } else {
                Value::String("Chưa đọc được cảm biến (cần LHM + quyền Administrator).".to_string())
            },
        })
    }

    /// `AstryxJsApi.ui_state`.
    pub fn ui_state(&self, view: Option<&Value>, sub: Option<&Value>) -> Value {
        let view = as_text(view);
        let sub = as_text(sub);
        {
            let mut g = self.lock();
            g.ui_view = (view.clone(), sub.clone());
            if view == "mb" && sub == "ram" {
                g.ram_procs_ts = 0.0;
            }
        }
        if view == "mb" && sub == "ram" {
            let inner = Arc::clone(&self.inner);
            let source = Arc::clone(&self.source);
            let _ = thread::Builder::new()
                .name("RamProcs".to_string())
                .spawn(move || {
                    let procs = source.top_memory_processes(5);
                    let mono = source.mono();
                    let mut g = match inner.lock() {
                        Ok(g) => g,
                        Err(p) => p.into_inner(),
                    };
                    if !g.quitting
                        && !g.hidden
                        && g.ui_view == ("mb".to_string(), "ram".to_string())
                    {
                        g.ram_procs = procs;
                        g.ram_procs_ts = mono;
                    }
                });
        }
        let _ = ram_guard_tick(&self.inner, &self.source);
        json!({"ok": true})
    }

    /// `AstryxJsApi.ssd_save`.
    pub fn ssd_save(&self, patch: Option<&Value>) -> Value {
        let patch = patch.and_then(Value::as_object).cloned();
        let mut g = self.lock();
        let _ = config::ensure_ssd_cfg(&mut g.store.cfg);
        if let Some(p) = &patch {
            if let Some(s) = g.store.cfg.get_mut("ssd").and_then(Value::as_object_mut) {
                for (k, v) in p {
                    s.insert(k.clone(), v.clone());
                }
            }
        }
        let _ = config::ensure_ssd_cfg(&mut g.store.cfg);
        if patch.as_ref().map(|p| p.contains_key("sel")).unwrap_or(false) {
            let _ = config::ensure_ssd_cfg(&mut g.store.applied);
            let sel = g
                .store
                .cfg
                .get("ssd")
                .and_then(|s| s.get("sel"))
                .cloned();
            if let Some(sel) = sel {
                if let Some(a) = g
                    .store
                    .applied
                    .get_mut("ssd")
                    .and_then(Value::as_object_mut)
                {
                    a.insert("sel".to_string(), sel);
                }
            }
        }
        let out = g
            .store
            .cfg
            .get("ssd")
            .cloned()
            .unwrap_or_else(|| json!({}));
        drop(g);
        self.save_cfg();
        json!({"ok": true, "ssd": out})
    }

    /// `AstryxJsApi.ssd_apply`.
    pub fn ssd_apply(&self) -> Value {
        let now = self.source.now();
        let res = {
            let mut g = self.lock();
            let r = g.store.commit("ssd");
            g.ssd_alerted.clear();
            r
        };
        if let Err(e) = res {
            return json!({"ok": false, "error": e.msg});
        }
        self.save_cfg();
        {
            let mut g = self.lock();
            system::push_log(&mut g, "Đã áp dụng cài đặt SSD.", now);
        }
        json!({"ok": true})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Backend;
    use crate::backend::source::EmptySource;
    use crate::backend::{Controller, ControllerOptions, UiHooks};
    use crate::mode::AppMode;
    use crate::window_scale::norm_scale;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::{SystemTime, UNIX_EPOCH};

    struct RecScale {
        seen: Arc<Mutex<Vec<i32>>>,
    }

    impl UiHooks for RecScale {
        fn on_ui_scale(&self, pct: i32) {
            if let Ok(mut g) = self.seen.lock() {
                g.push(pct);
            }
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let p = std::env::temp_dir().join(format!(
            "astryx_ui_scale_{name}_{}_{}",
            std::process::id(),
            uniq
        ));
        let _ = std::fs::create_dir_all(&p);
        let _ = std::fs::write(p.join("config.json"), "{}");
        p
    }

    fn root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    #[test]
    fn doi_co_qua_backend_phat_dung_mot_thong_bao() {
        let dir = temp_dir("notify");
        let mut opts = ControllerOptions::new(root(), &dir);
        opts.legacy_config = None;
        opts.mode = AppMode::Trial;
        let ctrl = Controller::with_source(opts, Arc::new(EmptySource))
            .unwrap_or_else(|e| panic!("{e}"));
        let seen = Arc::new(Mutex::new(Vec::new()));
        ctrl.set_ui_hooks(Arc::new(RecScale {
            seen: Arc::clone(&seen),
        }));
        // 100 -> 125: phat dung mot lan.
        let v = ctrl.set_ui_scale(Some(&json!(125)));
        assert_eq!(v["ok"], json!(true));
        assert_eq!(v["ui_scale"], json!(125));
        assert_eq!(ctrl.ui_scale(), 125);
        assert_eq!(seen.lock().map(|g| g.clone()).unwrap_or_default(), vec![125]);
        // Bam lai dung muc: khong phat, khong doi gi.
        let v = ctrl.set_ui_scale(Some(&json!("125")));
        assert_eq!(v["ui_scale"], json!(125));
        assert_eq!(seen.lock().map(|g| g.clone()).unwrap_or_default(), vec![125]);
        // Gia tri rac -> 100, phat mot lan.
        let v = ctrl.set_ui_scale(Some(&json!(999)));
        assert_eq!(v["ok"], json!(true));
        assert_eq!(v["ui_scale"], json!(100));
        assert_eq!(ctrl.ui_scale(), 100);
        assert_eq!(
            seen.lock().map(|g| g.clone()).unwrap_or_default(),
            vec![125, 100]
        );
        // Rac khac nhung van chuan hoa 100 -> khong phat them.
        let v = ctrl
            .call("set_ui_scale", &[json!({"x": 1})])
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(v["ui_scale"], json!(100));
        assert_eq!(
            seen.lock().map(|g| g.clone()).unwrap_or_default(),
            vec![125, 100]
        );
        // Gia tri rac trong cau hinh doc ra cung ve 100.
        assert_eq!(norm_scale(12345), 100);
        // 100 -> 150 qua Backend::call: phat dung mot lan nua.
        let v = ctrl
            .call("set_ui_scale", &[json!(150)])
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(v["ui_scale"], json!(150));
        assert_eq!(
            seen.lock().map(|g| g.clone()).unwrap_or_default(),
            vec![125, 100, 150]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
