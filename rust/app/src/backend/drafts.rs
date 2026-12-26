//! Nhap cau hinh khong cham thiet bi (draft) va cac ham cu chi tra loi.
//! Port tu astryx_api.py; Python la dac ta.

use super::Controller;
use crate::api::ApiError;
use astryx_core::{aura, config, fan, ram_led};
use serde_json::{json, Value};

const GPU_LEGACY_ERROR: &str =
    "Đã bỏ điều khiển màn/LED card AORUS trên máy này; dùng tab màn TURZX 5.2\".";

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|x| x != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn py_type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) => {
            if n.is_f64() {
                "float"
            } else {
                "int"
            }
        }
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

fn py_float_str(x: f64) -> String {
    if x.is_nan() {
        return "nan".to_string();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    let s = format!("{}", x);
    if !s.contains('.') && !s.contains('e') && !s.contains('E') {
        format!("{}.0", s)
    } else {
        s
    }
}

fn py_repr_str(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::new();
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            _ => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn py_repr(v: &Value) -> String {
    match v {
        Value::Null => "None".to_string(),
        Value::Bool(b) => {
            if *b {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Value::Number(n) => {
            if n.is_f64() {
                match n.as_f64() {
                    Some(x) => py_float_str(x),
                    None => n.to_string(),
                }
            } else {
                n.to_string()
            }
        }
        Value::String(s) => py_repr_str(s),
        Value::Array(a) => {
            let items: Vec<String> = a.iter().map(py_repr).collect();
            format!("[{}]", items.join(", "))
        }
        Value::Object(o) => {
            let items: Vec<String> = o
                .iter()
                .map(|(k, v)| format!("{}: {}", py_repr_str(k), py_repr(v)))
                .collect();
            format!("{{{}}}", items.join(", "))
        }
    }
}

fn py_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "None".to_string(),
        Value::Bool(b) => {
            if *b {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Value::Number(_) | Value::Array(_) | Value::Object(_) => py_repr(v),
    }
}

fn py_str_or_empty(v: &Value) -> String {
    if truthy(v) {
        py_str(v)
    } else {
        String::new()
    }
}

fn py_int_i64(v: &Value) -> Result<i64, String> {
    match v {
        Value::Bool(b) => Ok(if *b { 1 } else { 0 }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(i)
            } else if let Some(u) = n.as_u64() {
                i64::try_from(u)
                    .map_err(|_| "OverflowError: int too large to convert to C long".to_string())
            } else if let Some(f) = n.as_f64() {
                if f.is_nan() {
                    Err("ValueError: cannot convert float NaN to integer".to_string())
                } else if f.is_infinite() {
                    Err("OverflowError: cannot convert float infinity to integer".to_string())
                } else {
                    Ok(f.trunc() as i64)
                }
            } else {
                Err("ValueError: invalid number".to_string())
            }
        }
        Value::String(s) => {
            let t = s.trim();
            let cleaned: String = t.chars().filter(|c| *c != '_').collect();
            cleaned.parse::<i64>().map_err(|_| {
                format!(
                    "ValueError: invalid literal for int() with base 10: {}",
                    py_repr_str(s)
                )
            })
        }
        other => Err(format!(
            "TypeError: int() argument must be a string, a bytes-like object or a real number, not '{}'",
            py_type_name(other)
        )),
    }
}

fn index_assign_err(v: &Value) -> ApiError {
    match v {
        Value::String(_) => ApiError::new("TypeError", "string indices must be integers, not 'str'"),
        Value::Array(_) => {
            ApiError::new("TypeError", "list indices must be integers or slices, not str")
        }
        other => ApiError::new(
            "TypeError",
            format!(
                "'{}' object does not support item assignment",
                py_type_name(other)
            ),
        ),
    }
}

/// Loi `_ensure_gpu_cfg` khi `cfg["gpu"]` khong phai dict: Python nem
/// `'<kieu>' object has no attribute 'setdefault'`.
fn gpu_ensure_err(e: astryx_core::config::Error, gpu_before: Option<&Value>) -> ApiError {
    if e.kind == "AttributeError" {
        if let Some(v) = gpu_before {
            if !v.is_object() {
                return ApiError::new(
                    "AttributeError",
                    format!(
                        "'{}' object has no attribute 'setdefault'",
                        py_type_name(v)
                    ),
                );
            }
        }
    }
    ApiError::new(e.kind, e.msg)
}

fn basename(path: &str) -> String {
    let last = if cfg!(windows) {
        path.rsplit(|c: char| c == '/' || c == '\\').next()
    } else {
        path.rsplit('/').next()
    };
    last.unwrap_or("").to_string()
}

fn aura_fill_cfg(cfg: &mut Value) -> Result<Value, aura::Error> {
    let mut args = [cfg.clone()];
    let out = aura::eval("fill_cfg", &mut args)?;
    if let Some(v) = args.first() {
        *cfg = v.clone();
    }
    Ok(out)
}

impl Controller {
    pub fn mb_lcd_set_draft(&self, patch: Option<&Value>) -> Value {
        let mut g = self.lock();
        if let Some(p) = patch.and_then(Value::as_object) {
            if let Some(d) = g.mb_draft.as_object_mut() {
                for (k, v) in p {
                    d.insert(k.clone(), v.clone());
                }
            }
        }
        let draft = g.mb_draft.clone();
        json!({"ok": true, "draft": draft})
    }

    pub fn mb_lcd_pick_image(&self) -> Result<Value, ApiError> {
        let types = [
            "Ảnh (*.png;*.jpg;*.jpeg;*.bmp;*.webp;*.gif)".to_string(),
            "Tất cả (*.*)".to_string(),
        ];
        let p = match self.pick_file("Chọn ảnh cho màn 5\"", &types) {
            Some(s) if !s.is_empty() => s,
            _ => return Ok(json!({"ok": false, "cancelled": true})),
        };
        let name = basename(&p);
        {
            let mut g = self.lock();
            let mut cfg = g.store.cfg.clone();
            match cfg.get_mut("image") {
                Some(Value::Object(img)) => {
                    img.insert("path".to_string(), Value::String(p.clone()));
                }
                Some(other) => return Err(index_assign_err(other)),
                None => return Err(ApiError::new("KeyError", "image")),
            }
            match g.mb_draft.as_object_mut() {
                Some(d) => {
                    d.insert("image_path".to_string(), Value::String(p.clone()));
                    d.insert("mode".to_string(), json!(2));
                }
                None => {
                    return Err(ApiError::new(
                        "TypeError",
                        "'NoneType' object does not support item assignment",
                    ))
                }
            }
            g.store.cfg = cfg;
        }
        self.save_cfg();
        Ok(json!({"ok": true, "path": p, "name": name}))
    }

    pub fn mb_led_save(&self, patch: Option<&Value>) -> Result<Value, ApiError> {
        {
            let mut g = self.lock();
            let mut cfg = g.store.cfg.clone();
            let mut m = aura_fill_cfg(&mut cfg)
                .map_err(|e| ApiError::new(e.kind, e.msg))?;
            if let Some(p) = patch.and_then(Value::as_object) {
                if let Some(mm) = m.as_object_mut() {
                    for (k, v) in p {
                        if k == "all" && v.is_object() {
                            if let (Some(all), Some(vo)) =
                                (mm.get_mut("all").and_then(Value::as_object_mut), v.as_object())
                            {
                                for (ik, iv) in vo {
                                    all.insert(ik.clone(), iv.clone());
                                }
                            }
                        } else if k == "temp" && v.is_object() {
                            if let (Some(temp), Some(vo)) = (
                                mm.get_mut("temp").and_then(Value::as_object_mut),
                                v.as_object(),
                            ) {
                                for (ik, iv) in vo {
                                    temp.insert(ik.clone(), iv.clone());
                                }
                            }
                        } else if k == "ports" && v.is_object() {
                            if let (Some(ports), Some(vo)) = (
                                mm.get_mut("ports").and_then(Value::as_object_mut),
                                v.as_object(),
                            ) {
                                for (pid, pv) in vo {
                                    if let Some(pvo) = pv.as_object() {
                                        if let Some(ch) =
                                            ports.get_mut(pid).and_then(Value::as_object_mut)
                                        {
                                            for (pk, pvv) in pvo {
                                                ch.insert(pk.clone(), pvv.clone());
                                            }
                                        }
                                    }
                                }
                            }
                        } else {
                            mm.insert(k.clone(), v.clone());
                        }
                    }
                }
            }
            if let Some(root) = cfg.as_object_mut() {
                root.insert("mb_led".to_string(), m);
            }
            if let Some(p) = patch.and_then(Value::as_object) {
                if let Some(sel) = p.get("sel") {
                    let mut applied = g.store.applied.clone();
                    let _ = aura_fill_cfg(&mut applied)
                        .map_err(|e| ApiError::new(e.kind, e.msg))?;
                    if let Some(am) = applied.get_mut("mb_led").and_then(Value::as_object_mut) {
                        am.insert("sel".to_string(), sel.clone());
                    }
                    g.store.applied = applied;
                }
            }
            g.store.cfg = cfg;
        }
        self.save_cfg();
        let mut g = self.lock();
        let mut cfg = g.store.cfg.clone();
        let m = aura_fill_cfg(&mut cfg).map_err(|e| ApiError::new(e.kind, e.msg))?;
        g.store.cfg = cfg;
        Ok(json!({"ok": true, "mb_led": m}))
    }

    pub fn led_apply_preset(&self, preset_id: Option<&Value>) -> Value {
        let id_arg = preset_id.unwrap_or(&Value::Null);
        let lookup = py_str_or_empty(id_arg);
        let preset = match aura::LED_PRESETS.iter().find(|p| p.id == lookup) {
            Some(p) => p,
            None => {
                return json!({
                    "ok": false,
                    "error": format!("Mẫu LED không hợp lệ: {}", py_repr(id_arg)),
                })
            }
        };
        let res: Result<(Value, Value), String> = (|| {
            let mut g = self.lock();
            let mut cfg = g.store.cfg.clone();
            let mut m = aura_fill_cfg(&mut cfg).map_err(|e| e.msg)?;
            let mut rl = ram_led::fill_cfg(&mut cfg).map_err(|e| e.msg)?;
            {
                let mm = m.as_object_mut().ok_or_else(|| {
                    "TypeError: mb_led must be a dict".to_string()
                })?;
                mm.insert("sync".to_string(), Value::Bool(true));
                let all = mm.get_mut("all").and_then(Value::as_object_mut).ok_or_else(|| {
                    "TypeError: mb_led.all must be a dict".to_string()
                })?;
                all.insert("mode".to_string(), Value::String(preset.mode.to_string()));
                if let Some(color) = preset.color {
                    all.insert("color".to_string(), Value::String(color.to_string()));
                }
                if preset.id == "water_temp" {
                    let mut d_args = [Value::String("water".to_string())];
                    let d = aura::eval("led_temp_defaults", &mut d_args)
                        .map_err(|e| e.msg)?;
                    let dm = d.as_object().ok_or_else(|| {
                        "TypeError: led_temp_defaults result must be a dict".to_string()
                    })?;
                    let t_low = dm.get("t_low").cloned().ok_or_else(|| {
                        "KeyError: 't_low'".to_string()
                    })?;
                    let t_high = dm.get("t_high").cloned().ok_or_else(|| {
                        "KeyError: 't_high'".to_string()
                    })?;
                    let colors = dm.get("colors").cloned().ok_or_else(|| {
                        "KeyError: 'colors'".to_string()
                    })?;
                    let temp = mm.get_mut("temp").and_then(Value::as_object_mut).ok_or_else(
                        || "TypeError: mb_led.temp must be a dict".to_string(),
                    )?;
                    temp.insert("source".to_string(), Value::String("water".to_string()));
                    temp.insert("t_low".to_string(), t_low);
                    temp.insert("t_high".to_string(), t_high);
                    temp.insert("colors".to_string(), colors);
                }
            }
            {
                let rm = rl.as_object_mut().ok_or_else(|| {
                    "TypeError: ram_led must be a dict".to_string()
                })?;
                rm.insert("sync_mb".to_string(), Value::Bool(true));
                rm.insert("enabled".to_string(), Value::Bool(true));
                rm.insert("speed".to_string(), json!(1));
            }
            {
                let root = cfg.as_object_mut().ok_or_else(|| {
                    "TypeError: cfg must be a dict".to_string()
                })?;
                root.insert("mb_led".to_string(), m);
                root.insert("ram_led".to_string(), rl);
            }
            let m2 = aura_fill_cfg(&mut cfg).map_err(|e| e.msg)?;
            let rl2 = ram_led::fill_cfg(&mut cfg).map_err(|e| e.msg)?;
            g.store.cfg = cfg;
            Ok((m2, rl2))
        })();
        match res {
            Ok((m, rl)) => {
                self.save_cfg();
                json!({"ok": true, "mb_led": m, "ram_led": rl})
            }
            Err(e) => json!({"ok": false, "error": e}),
        }
    }

    pub fn ram_led_save(&self, patch: Option<&Value>) -> Value {
        const FIELDS: [&str; 6] = ["enabled", "sync_mb", "effect", "color", "brightness", "speed"];
        let res: Result<Value, String> = (|| {
            let mut g = self.lock();
            let mut cfg = g.store.cfg.clone();
            let mut m = ram_led::fill_cfg(&mut cfg).map_err(|e| e.msg)?;
            if let Some(p) = patch.and_then(Value::as_object) {
                let mm = m.as_object_mut().ok_or_else(|| {
                    "TypeError: ram_led must be a dict".to_string()
                })?;
                for k in FIELDS {
                    if let Some(v) = p.get(k) {
                        mm.insert(k.to_string(), v.clone());
                    }
                }
            }
            if let Some(root) = cfg.as_object_mut() {
                root.insert("ram_led".to_string(), m);
            }
            let out = ram_led::fill_cfg(&mut cfg).map_err(|e| e.msg)?;
            g.store.cfg = cfg;
            Ok(out)
        })();
        match res {
            Ok(out) => {
                self.save_cfg();
                json!({"ok": true, "ram_led": out})
            }
            Err(e) => json!({"ok": false, "error": e}),
        }
    }

    pub fn mb_fan_apply_preset(
        &self,
        key: Option<&Value>,
        cid: Option<&Value>,
    ) -> Result<Value, ApiError> {
        let key_str = match key.and_then(Value::as_str) {
            Some(s) => s,
            None => return Ok(json!({"ok": false, "error": "Hồ sơ không tồn tại."})),
        };
        let preset = match fan::PRESETS.iter().find(|p| p.0 == key_str) {
            Some(p) => *p,
            None => return Ok(json!({"ok": false, "error": "Hồ sơ không tồn tại."})),
        };
        let pts = preset.2;
        let mut g = self.lock();
        let mut cfg = g.store.cfg.clone();
        let mut fc = fan::fill_cfg(&mut cfg, &json!(7))
            .map_err(|e| ApiError::new(e.kind, e.msg))?;
        if let Some(fm) = fc.as_object_mut() {
            fm.insert("preset".to_string(), Value::String(key_str.to_string()));
        }
        let targets: Vec<String> = match cid {
            None | Some(Value::Null) => match fc.get("channels").and_then(Value::as_object) {
                Some(chs) => chs.keys().cloned().collect(),
                None => Vec::new(),
            },
            Some(v) => vec![py_str(v)],
        };
        for target in targets {
            let channels = match fc.get_mut("channels").and_then(Value::as_object_mut) {
                Some(c) => c,
                None => continue,
            };
            let ch = match channels.get_mut(&target) {
                Some(c) => c,
                None => continue,
            };
            let cm = match ch.as_object_mut() {
                Some(m) => m,
                None => continue,
            };
            if cm.is_empty() {
                continue;
            }
            match pts {
                None => {
                    cm.insert("mode".to_string(), Value::String("bios".to_string()));
                }
                Some(points) => {
                    cm.insert("mode".to_string(), Value::String("curve".to_string()));
                    let pump = cm.get("pump").map(truthy).unwrap_or(false);
                    let floor = if pump {
                        match cm.get("min_pct") {
                            Some(v) => py_int_i64(v).map_err(|msg| {
                                let mut parts = msg.splitn(2, ": ");
                                let kind = parts.next().unwrap_or("ValueError");
                                let text = parts.next().unwrap_or("").to_string();
                                ApiError::new(kind.to_string(), text)
                            })?,
                            None => fan::PUMP_MIN_DEFAULT,
                        }
                    } else {
                        0
                    };
                    let arr: Vec<Value> = points
                        .iter()
                        .map(|(t, p)| {
                            Value::Array(vec![
                                json!(*t),
                                json!(if *p > floor { *p } else { floor }),
                            ])
                        })
                        .collect();
                    cm.insert("points".to_string(), Value::Array(arr));
                }
            }
        }
        if let Some(root) = cfg.as_object_mut() {
            root.insert("mb_fan".to_string(), fc);
        }
        let out = fan::fill_cfg(&mut cfg, &json!(7))
            .map_err(|e| ApiError::new(e.kind, e.msg))?;
        g.store.cfg = cfg;
        Ok(json!({"ok": true, "mb_fan": out}))
    }

    pub fn mb_fan_restore_all(&self) -> Result<Value, ApiError> {
        let mut g = self.lock();
        let mut cfg = g.store.cfg.clone();
        let mut fc = fan::fill_cfg(&mut cfg, &json!(7))
            .map_err(|e| ApiError::new(e.kind, e.msg))?;
        if let Some(fm) = fc.as_object_mut() {
            fm.insert("preset".to_string(), Value::String("bios".to_string()));
            if let Some(channels) = fm.get_mut("channels").and_then(Value::as_object_mut) {
                for ch in channels.values_mut() {
                    if let Some(cm) = ch.as_object_mut() {
                        cm.insert("mode".to_string(), Value::String("bios".to_string()));
                    }
                }
            }
        }
        if let Some(root) = cfg.as_object_mut() {
            root.insert("mb_fan".to_string(), fc);
        }
        let out = fan::fill_cfg(&mut cfg, &json!(7))
            .map_err(|e| ApiError::new(e.kind, e.msg))?;
        g.store.cfg = cfg;
        Ok(json!({"ok": true, "mb_fan": out}))
    }

    pub fn vga_lcd_save(&self, patch: Option<&Value>) -> Result<Value, ApiError> {
        {
            let mut g = self.lock();
            let mut g_val = config::ensure_gpu_cfg(&mut g.store.cfg)
                .map_err(|e| ApiError::new(e.kind, e.msg))?;
            if let Some(p) = patch.and_then(Value::as_object) {
                if let Some(gm) = g_val.as_object_mut() {
                    for (k, v) in p {
                        gm.insert(k.clone(), v.clone());
                    }
                }
                if let Some(root) = g.store.cfg.as_object_mut() {
                    root.insert("gpu".to_string(), g_val);
                }
            }
            let pv = patch.unwrap_or(&Value::Null);
            if truthy(pv) {
                match pv {
                    Value::Object(m) => {
                        if let Some(v) = m.get("override") {
                            g.vga_override = v.clone();
                        }
                    }
                    Value::String(s) => {
                        if s.contains("override") {
                            return Err(ApiError::new(
                                "TypeError",
                                "string indices must be integers, not 'str'",
                            ));
                        }
                    }
                    Value::Array(a) => {
                        let has = a
                            .iter()
                            .any(|x| matches!(x, Value::String(s) if s == "override"));
                        if has {
                            return Err(ApiError::new(
                                "TypeError",
                                "list indices must be integers or slices, not str",
                            ));
                        }
                    }
                    other => {
                        return Err(ApiError::new(
                            "TypeError",
                            format!(
                                "argument of type '{}' is not iterable",
                                py_type_name(other)
                            ),
                        ))
                    }
                }
            }
        }
        self.save_cfg();
        let mut g = self.lock();
        let gpu = config::ensure_gpu_cfg(&mut g.store.cfg)
            .map_err(|e| ApiError::new(e.kind, e.msg))?;
        Ok(json!({"ok": true, "gpu": gpu}))
    }

    pub fn vga_lcd_set_mode(&self, _mode: Option<&Value>) -> Value {
        json!({"ok": false, "error": GPU_LEGACY_ERROR})
    }

    pub fn vga_lcd_power(&self, _on: Option<&Value>) -> Value {
        json!({"ok": false, "error": GPU_LEGACY_ERROR})
    }

    pub fn vga_lcd_apply_dash(&self, _mask: Option<&Value>, _interval: Option<&Value>) -> Value {
        json!({"ok": false, "error": GPU_LEGACY_ERROR})
    }

    pub fn vga_lcd_set_feed(&self, _on: Option<&Value>) -> Value {
        json!({"ok": false, "error": GPU_LEGACY_ERROR})
    }

    pub fn vga_lcd_apply_carousel(&self, _modes: Option<&Value>, _interval: Option<&Value>) -> Value {
        json!({"ok": false, "error": GPU_LEGACY_ERROR})
    }

    pub fn vga_lcd_pick_file(&self, kind: Option<&Value>) -> Result<Value, ApiError> {
        let is_gif = matches!(kind, Some(Value::String(s)) if s == "gif");
        let (title, types) = if is_gif {
            (
                "Chọn ảnh động GIF cho màn VGA",
                vec![
                    "Ảnh động GIF (*.gif)".to_string(),
                    "Tất cả (*.*)".to_string(),
                ],
            )
        } else {
            (
                "Chọn ảnh tĩnh cho màn VGA",
                vec![
                    "Ảnh (*.png;*.jpg;*.jpeg;*.bmp;*.webp)".to_string(),
                    "Tất cả (*.*)".to_string(),
                ],
            )
        };
        let p = match self.pick_file(title, &types) {
            Some(s) if !s.is_empty() => s,
            _ => return Ok(json!({"ok": false, "cancelled": true})),
        };
        let name = basename(&p);
        {
            let mut g = self.lock();
            let mut gpu = config::ensure_gpu_cfg(&mut g.store.cfg)
                .map_err(|e| ApiError::new(e.kind, e.msg))?;
            {
                let gm = gpu
                    .as_object_mut()
                    .ok_or_else(|| ApiError::new("TypeError", "gpu must be a dict"))?;
                if is_gif {
                    gm.insert("gif".to_string(), Value::String(p.clone()));
                } else {
                    gm.insert("image".to_string(), Value::String(p.clone()));
                }
            }
            if let Some(root) = g.store.cfg.as_object_mut() {
                root.insert("gpu".to_string(), gpu);
            }
            g.vga_override = Value::String(if is_gif { "gif" } else { "image" }.to_string());
        }
        self.save_cfg();
        Ok(json!({"ok": true, "path": p, "name": name}))
    }

    pub fn vga_lcd_upload(&self, _kind: Option<&Value>, _opts: Option<&Value>) -> Value {
        json!({"ok": false, "error": GPU_LEGACY_ERROR})
    }

    pub fn vga_lcd_save_flash(&self) -> Value {
        json!({"ok": false, "error": GPU_LEGACY_ERROR})
    }

    pub fn vga_lcd_recover(&self) -> Value {
        json!({"ok": false, "error": GPU_LEGACY_ERROR})
    }

    pub fn vga_led_save(&self, patch: Option<&Value>) -> Result<Value, ApiError> {
        {
            let mut g = self.lock();
            let mut g_val = config::ensure_gpu_cfg(&mut g.store.cfg)
                .map_err(|e| ApiError::new(e.kind, e.msg))?;
            if let Some(p) = patch.and_then(Value::as_object) {
                if let Some(gm) = g_val.as_object_mut() {
                    for (k, v) in p {
                        if k == "temp_led" && v.is_object() {
                            if let Some(vo) = v.as_object() {
                                if let Some(temp) =
                                    gm.get_mut("temp_led").and_then(Value::as_object_mut)
                                {
                                    for (tk, tv) in vo {
                                        temp.insert(tk.clone(), tv.clone());
                                    }
                                } else {
                                    gm.insert(k.clone(), v.clone());
                                }
                            }
                        } else {
                            gm.insert(k.clone(), v.clone());
                        }
                    }
                }
                if let Some(root) = g.store.cfg.as_object_mut() {
                    root.insert("gpu".to_string(), g_val);
                }
            }
            let _ = config::ensure_gpu_cfg(&mut g.store.cfg)
                .map_err(|e| ApiError::new(e.kind, e.msg))?;
        }
        self.save_cfg();
        let mut g = self.lock();
        let gpu = config::ensure_gpu_cfg(&mut g.store.cfg)
            .map_err(|e| ApiError::new(e.kind, e.msg))?;
        Ok(json!({"ok": true, "gpu": gpu}))
    }

    pub fn vga_led_apply(&self) -> Value {
        json!({"ok": false, "error": GPU_LEGACY_ERROR})
    }

    pub fn vga_led_all_off(&self) -> Value {
        let res: Result<Value, ApiError> = (|| {
            let mut g = self.lock();
            let gpu_before = g.store.cfg.get("gpu").cloned();
            let mut g_val = config::ensure_gpu_cfg(&mut g.store.cfg)
                .map_err(|e| gpu_ensure_err(e, gpu_before.as_ref()))?;
            {
                let gm = g_val
                    .as_object_mut()
                    .ok_or_else(|| ApiError::new("TypeError", "gpu must be a dict"))?;
                gm.insert("rgb_sync".to_string(), Value::Bool(false));
                let zones = gm
                    .get_mut("rgb_zones")
                    .ok_or_else(|| ApiError::new("KeyError", "rgb_zones"))?;
                match zones {
                    Value::Array(arr) => {
                        for z in arr.iter_mut() {
                            if let Some(zm) = z.as_object_mut() {
                                zm.insert("off".to_string(), Value::Bool(true));
                            } else {
                                return Err(index_assign_err(z));
                            }
                        }
                    }
                    other => {
                        return Err(ApiError::new(
                            "TypeError",
                            format!("'{}' object is not iterable", py_type_name(other)),
                        ))
                    }
                }
            }
            if let Some(root) = g.store.cfg.as_object_mut() {
                root.insert("gpu".to_string(), g_val);
            }
            let out = config::ensure_gpu_cfg(&mut g.store.cfg)
                .map_err(|e| gpu_ensure_err(e, gpu_before.as_ref()))?;
            Ok(out)
        })();
        match res {
            Ok(gpu) => json!({"ok": true, "gpu": gpu}),
            Err(e) => json!({"ok": false, "error": e.message}),
        }
    }

    pub fn vga_led_identify(&self, _zi: Option<&Value>) -> Value {
        json!({"ok": false, "error": GPU_LEGACY_ERROR})
    }

    pub fn win_begin_drag(&self) -> Value {
        json!({"ok": false})
    }

    pub fn win_close(&self) -> Value {
        match self.ui_hooks() {
            Some(h) => h.on_close(),
            None => self.shutdown(),
        }
        json!({"ok": true})
    }

    pub fn hide_to_tray(&self) -> Value {
        match self.ui_hooks() {
            Some(h) => h.on_hide(),
            None => {
                let mut g = self.lock();
                g.hidden = true;
            }
        }
        json!({"ok": true})
    }

    pub fn quit_app(&self) -> Value {
        match self.ui_hooks() {
            Some(h) => h.on_quit(),
            None => self.shutdown(),
        }
        json!({"ok": true})
    }
}
