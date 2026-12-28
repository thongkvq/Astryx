//! Man TURZX 5.2": luu bo cuc, xem truoc PNG, nguon du lieu, mau, them/xoa/nhan ban bo cuc.
//! Khong ghi ra thiet bi; chi dung `astryx_core::turzx_cfg`, `astryx_core::hub::DataFeed`
//! va bo ve `astryx_render::turzx::Renderer` (mot bo ve dung lai, khong giu khoa cam bien khi ve).

use super::source::LiveSource;
use super::{Controller, Inner};
use crate::api::ApiError;
use astryx_core::history::History;
use astryx_core::{hub, turzx_cfg};
use astryx_render::turzx::Renderer;
use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

fn lock_mutex<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    match m.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|f| f != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn py_repr(v: &Value) -> String {
    match v {
        Value::Null => "None".to_string(),
        Value::Bool(b) => (if *b { "True" } else { "False" }).to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => {
            let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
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
                    c => out.push(c),
                }
            }
            out.push(quote);
            out
        }
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().map(py_repr).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(o) => {
            let parts: Vec<String> = o
                .iter()
                .map(|(k, v)| format!("{}: {}", py_repr(&Value::String(k.clone())), py_repr(v)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

/// `str(x)` kieu Python (du lieu JSON thuong, khong co marker).
fn py_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => py_repr(other),
    }
}

fn snapshot_turzx(cfg: &Value) -> Value {
    match cfg.get("turzx") {
        Some(v) if truthy(v) => v.clone(),
        _ => Value::Object(Map::new()),
    }
}

/// `_to_float` cua turzx_screen.
fn to_float(v: &Value) -> Option<f64> {
    let mut cur = v;
    match v {
        Value::Object(o) => {
            cur = o.get("value")?;
        }
        Value::Array(a) => {
            if a.len() >= 2 && a[1].is_string() {
                cur = &a[0];
            }
        }
        _ => {}
    }
    match cur {
        Value::Bool(_) | Value::Null => None,
        Value::Number(n) => {
            let f = n.as_f64()?;
            if f.is_finite() {
                Some(f)
            } else {
                None
            }
        }
        Value::String(s) => {
            let t = s
                .trim()
                .replace('%', "")
                .replace('\u{a0}', "")
                .replace(',', ".");
            match t.parse::<f64>() {
                Ok(f) if f.is_finite() => Some(f),
                _ => None,
            }
        }
        _ => None,
    }
}

fn num_val(f: f64) -> Value {
    super::num(f)
}

/// Bytes -> base64 chuan (cho data URL PNG).
fn b64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    let mut i = 0usize;
    while i + 2 < data.len() {
        let n = ((data[i] as u32) << 16) | ((data[i + 1] as u32) << 8) | data[i + 2] as u32;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(TABLE[((n >> 6) & 63) as usize] as char);
        out.push(TABLE[(n & 63) as usize] as char);
        i += 3;
    }
    let rem = data.len() - i;
    if rem == 1 {
        let n = (data[i] as u32) << 16;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push('=');
        out.push('=');
    } else if rem == 2 {
        let n = ((data[i] as u32) << 16) | ((data[i + 1] as u32) << 8);
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(TABLE[((n >> 6) & 63) as usize] as char);
        out.push('=');
    }
    out
}

/// Sinh chuoi hex 32 ky tu thay cho uuid.uuid4().hex (khong can crate ngoai).
fn uuid_hex() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let c = COUNTER.fetch_add(1, Ordering::Relaxed);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u128)
        .unwrap_or(0);
    let pid = std::process::id() as u128;
    let mut x = now ^ (pid << 64) ^ ((c as u128) << 32) ^ 0x9e37_79b9_7f4a_7c15u128;
    let mut s = String::with_capacity(32);
    for _ in 0..32 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let d = (x & 0xF) as u8;
        s.push((if d < 10 { b'0' + d } else { b'a' + d - 10 }) as char);
    }
    s
}

fn fresh_uuids() -> Vec<Value> {
    let mut v = Vec::with_capacity(100);
    for _ in 0..100 {
        v.push(Value::String(uuid_hex()));
    }
    v
}

/// Doc ban do cam bien tu nguon va them khoa ao FPS nhu `SensorHub.read`.
fn fresh_hub(source: &dyn LiveSource, cfg: &super::sensor_merge::SensorConfig) -> Value {
    let mut data = source.read_sensors(cfg);
    if !data.is_object() {
        data = Value::Object(Map::new());
    }
    if let Some(m) = data.as_object_mut() {
        if !m.contains_key(super::VIRTUAL_FPS) {
            let fps = match source.fps_current() {
                Some(f) => num_val(f),
                None => Value::Null,
            };
            m.insert(
                super::VIRTUAL_FPS.to_string(),
                Value::Array(vec![fps, Value::String(String::new())]),
            );
        }
    }
    data
}

/// Trich nhiet do CPU moi tu ban do cam bien `hub_data`.
fn hub_cpu_temp(hub_data: &Value) -> Option<f64> {
    let obj = hub_data.as_object()?;
    to_float(obj.get(super::VIRTUAL_CPU)?)
}

/// Trich xung nhip CPU moi tu ban do cam bien `hub_data` (cung thu tu uu tien
/// voi `DataFeed.build` va `_absorb_clock`).
fn hub_cpu_clock(hub_data: &Value) -> Option<f64> {
    let obj = hub_data.as_object()?;
    for key in [
        "[Tự đọc] CPU / Clock",
        "[Cơ bản] CPU / Clock",
        "[HWiNFO] CPU / Clock",
        "CPU / Clock",
    ] {
        if let Some(v) = obj.get(key).and_then(to_float) {
            if v > 100.0 {
                return Some(v);
            }
        }
    }
    for (k, val) in obj {
        if k.starts_with("[HWiNFO]") && k.to_lowercase().contains("core clocks (avg)") {
            if let Some(v) = to_float(val) {
                if v > 100.0 {
                    return Some(v);
                }
            }
        }
    }
    None
}

/// Lay gia tri cache trong `g.hub` neu moc thoi gian con trong `TEMP_CACHE_TTL`.
fn fresh_cached_metric(hub_state: &Value, key: &str, ts_key: &str, now_wall: f64) -> Value {
    if !now_wall.is_finite() {
        return Value::Null;
    }
    let val = match hub_state.get(key) {
        Some(v) if !v.is_null() => v,
        _ => return Value::Null,
    };
    let ts = match hub_state.get(ts_key).and_then(Value::as_f64) {
        Some(t) if t.is_finite() && t > 0.0 => t,
        _ => return Value::Null,
    };
    if (now_wall - ts) < super::TEMP_CACHE_TTL {
        match to_float(val) {
            Some(f) => num_val(f),
            None => Value::Null,
        }
    } else {
        Value::Null
    }
}

/// Tinh `raw` cho DataFeed.build tu trang thai dang chay va nguon cam bien.
fn feed_raw(g: &Inner, source: &dyn LiveSource, now_wall: f64, hub_data: Value) -> Value {
    let cpu_temp = match hub_cpu_temp(&hub_data) {
        Some(v) => num_val(v),
        None => fresh_cached_metric(&g.hub, "cpu_temp", "temp_ts", now_wall),
    };
    let cpu_clock = match hub_cpu_clock(&hub_data) {
        Some(v) => num_val(v),
        None => fresh_cached_metric(&g.hub, "cpu_clock", "cpu_clock_ts", now_wall),
    };
    let gpu_sample = g.hub.get("gpu_sample").cloned().unwrap_or_else(|| json!({}));
    let fan_snap = source.fan_snap();
    let ssd_drives = source
        .storage_snapshot(false)
        .get("drives")
        .cloned()
        .unwrap_or_else(|| json!([]));
    let turzx_val = g.store.cfg.get("turzx");
    // DataFeed.build chi doc `cfg.turzx.quota_state` (gia tri override khong dung);
    // khong chep ca config 195 KB vao `raw`.
    let cfg = match turzx_val {
        Some(Value::Object(t)) => {
            let mut tm = Map::new();
            tm.insert(
                "quota_state".to_string(),
                t.get("quota_state").cloned().unwrap_or(Value::Null),
            );
            Value::Object(Map::from_iter([(
                "turzx".to_string(),
                Value::Object(tm),
            )]))
        }
        _ => g.store.cfg.clone(),
    };
    let mut m = Map::new();
    m.insert("hub".to_string(), hub_data);
    m.insert("cpu_temp".to_string(), cpu_temp);
    m.insert("cpu_clock".to_string(), cpu_clock);
    m.insert("gpu_sample".to_string(), gpu_sample);
    m.insert("fan_snap".to_string(), fan_snap);
    m.insert("ssd_drives".to_string(), ssd_drives);
    m.insert("cfg".to_string(), cfg);
    match source.psutil_snapshot() {
        Some(ps) => {
            m.insert("has_psutil".to_string(), Value::Bool(true));
            m.insert("vm".to_string(), ps.get("vm").cloned().unwrap_or(Value::Null));
            m.insert("net".to_string(), ps.get("net").cloned().unwrap_or(Value::Null));
            m.insert("disk".to_string(), ps.get("disk").cloned().unwrap_or(Value::Null));
        }
        None => {
            m.insert("has_psutil".to_string(), Value::Bool(false));
            m.insert("vm".to_string(), Value::Null);
            m.insert("net".to_string(), Value::Null);
            m.insert("disk".to_string(), Value::Null);
        }
    }
    Value::Object(m)
}

/// `applied` rut gon cho DataFeed.build: no chi doc `mb_fan` (fan_fill_applied).
/// Giu nguyen do "truthy" cua applied (object rong/khac -> giu nguyen) de hanh vi
/// nhu cu; object khong rong -> chi chep `mb_fan`.
fn applied_for_feed(applied: &Value) -> Value {
    match applied {
        Value::Object(m) if !m.is_empty() => {
            let fan = m
                .get("mb_fan")
                .cloned()
                .unwrap_or_else(|| Value::Object(Map::new()));
            Value::Object(Map::from_iter([("mb_fan".to_string(), fan)]))
        }
        other => other.clone(),
    }
}

/// Goi DataFeed.build (logic core) voi trang thai feed da luu trong `Inner`.
/// Tra `(data, reg)`.
pub(crate) fn feed_build(
    inner: &Arc<Mutex<Inner>>,
    source: &Arc<dyn LiveSource>,
) -> Result<(Value, Value), String> {
    feed_build_with(inner, source, None)
}

fn feed_build_with(
    inner: &Arc<Mutex<Inner>>,
    source: &Arc<dyn LiveSource>,
    hub_override: Option<Value>,
) -> Result<(Value, Value), String> {
    let now_wall = source.now();
    let now_mono = source.mono();
    let hub = match hub_override {
        Some(v) => v,
        None => {
            let cfg = {
                let g = lock_mutex(inner);
                super::sensor_config(&g)
            };
            fresh_hub(source.as_ref(), &cfg)
        }
    };
    let (mut raw, applied) = {
        let g = lock_mutex(inner);
        (
            feed_raw(&g, source.as_ref(), now_wall, hub),
            applied_for_feed(&g.store.applied),
        )
    };
    let override_path = raw["cfg"]["turzx"]
        .get("quota_state")
        .filter(|value| !value.is_null())
        .map(py_str);
    let override_path = override_path
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty());
    // Khong giu khoa Controller trong luc doc tep quota.
    let (quota_block, quota_logs) = source.quota_block_with_logs(override_path, now_wall);
    raw["quota_block"] = quota_block.unwrap_or(Value::Null);
    let state = {
        let mut g = lock_mutex(inner);
        for msg in quota_logs {
            super::system::push_log(&mut g, &msg, now_wall);
        }
        let mut s = g.feed_state.clone();
        match s.as_object_mut() {
            Some(m) => {
                m.insert("applied".to_string(), applied);
                s
            }
            None => json!({"prev_net": null, "prev_disk": null, "applied": applied}),
        }
    };
    let mut args = vec![state, raw, num_val(now_mono)];
    let out = hub::eval("DataFeed.build", &mut args).map_err(|e| e.msg)?;
    if let Some(s) = args.first() {
        let mut g = lock_mutex(inner);
        g.feed_state = s.clone();
    }
    let arr = out.as_array().cloned().unwrap_or_default();
    let data = arr.first().cloned().unwrap_or_else(|| json!({}));
    let reg = arr.get(1).cloned().unwrap_or_else(|| json!({}));
    Ok((data, reg))
}

/// Lay turzx cfg cua runner: uu tien `applied["turzx"]` neu la dict, nguoc lai `cfg["turzx"]`.
fn runner_filled(applied: &Value, cfg: &Value) -> Option<Value> {
    let section = match applied.get("turzx") {
        Some(v) if v.is_object() => v.clone(),
        _ => match cfg.get("turzx") {
            Some(v) if v.is_object() => v.clone(),
            _ => json!({}),
        },
    };
    let mut wrapper = json!({"turzx": section});
    match turzx_cfg::fill_cfg(&mut wrapper) {
        Ok(v) => Some(v),
        Err(_) => None,
    }
}

/// Bo cuc dang chay cua runner (giong `TurzxRunner._run`).
fn runner_layout(applied: &Value, cfg: &Value) -> Option<(bool, Value)> {
    let filled = runner_filled(applied, cfg)?;
    let enabled = filled.get("enabled").map(truthy).unwrap_or(true);
    let layouts = filled.get("layouts").cloned().unwrap_or_else(|| json!({}));
    let active = match filled.get("active") {
        Some(v) => py_str(v),
        None => String::new(),
    };
    let layout = match layouts.as_object() {
        Some(m) => match m.get(&active) {
            Some(v) if !v.is_null() => v.clone(),
            _ => m
                .values()
                .next()
                .cloned()
                .unwrap_or_else(|| {
                    turzx_cfg::blank_layout(
                        &Value::String("Bố cục mới".to_string()),
                        &Value::String("landscape".to_string()),
                    )
                }),
        },
        None => turzx_cfg::blank_layout(
            &Value::String("Bố cục mới".to_string()),
            &Value::String("landscape".to_string()),
        ),
    };
    Some((enabled, layout))
}

/// Mot nhip cap nhat lich su do thi TURZX (giong `TurzxRunner._data_now`).
pub(crate) fn feed_tick(
    inner: &Arc<Mutex<Inner>>,
    source: &Arc<dyn LiveSource>,
    hub_data: Option<Value>,
) {
    let pair = {
        let g = lock_mutex(inner);
        runner_layout(&g.store.applied, &g.store.cfg)
    };
    let Some((enabled, layout)) = pair else {
        return;
    };
    if !enabled {
        return;
    }
    let Ok((data, _reg)) = feed_build_with(inner, source, hub_data) else {
        return;
    };
    let keys = astryx_render::turzx::graph_sources(&layout);
    let mut g = lock_mutex(inner);
    let _ = g.history.extend(&data, Some(&keys));
}

fn clone_history(h: &History) -> Option<History> {
    let snap = h.snapshot(None);
    let mut out = History::new(600.0, 1.0).ok()?;
    if let Some(m) = snap.as_object() {
        for (k, vals) in m {
            if let Some(a) = vals.as_array() {
                for v in a {
                    out.append(k, v);
                }
            }
        }
    }
    Some(out)
}

fn labels_from_reg(reg: &Value) -> Value {
    let mut out = Map::new();
    if let Some(m) = reg.as_object() {
        for (k, meta) in m {
            if let Some(mm) = meta.as_object() {
                let label = match mm.get("label") {
                    Some(v) if truthy(v) => py_str(v),
                    _ => String::new(),
                };
                out.insert(k.clone(), Value::String(label));
            }
        }
    }
    Value::Object(out)
}

fn size_for_layout(layout: &Value) -> (i64, i64) {
    match layout.get("orient").and_then(Value::as_str) {
        Some("portrait") => (720, 1280),
        _ => (1280, 720),
    }
}

fn render_to_data_url(
    renderer: &mut Renderer,
    layout: &Value,
    data: &Value,
    labels: &Value,
    history: &History,
    size: (i64, i64),
    t: f64,
) -> Result<(String, i64, i64), String> {
    let img = renderer
        .render(layout, data, Some(history), Some(size), false, t, Some(labels))
        .map_err(|e| e.to_string())?;
    let png = astryx_render::pil::io::encode_png(&img).map_err(|e| e.to_string())?;
    let w = img.width() as i64;
    let h = img.height() as i64;
    Ok((format!("data:image/png;base64,{}", b64_encode(&png)), w, h))
}

impl Controller {
    /// Mot nhip doc nguon TURZX y nhu runner (`feed_build`), danh cho test do
    /// toc do/do dac; khong doi trang thai ngoai `history`/`feed_state` cua Controller.
    #[doc(hidden)]
    pub fn turzx_feed_build(&self) -> Result<(Value, Value), String> {
        feed_build(&self.inner, &self.source)
    }

    /// So hieu phien ban cau hinh (tang moi lan ghi cfg/applied), danh cho test
    /// do toc do kiem tra runner nhan thay cau hinh doi.
    #[doc(hidden)]
    pub fn turzx_config_revision(&self) -> u64 {
        self.lock().store.revision()
    }

    /// Lay bo ve TURZX dung lai (co bo dem).
    fn with_renderer<T>(&self, f: impl FnOnce(&mut Renderer) -> T) -> T {
        let mut guard = lock_mutex(&self.renderer);
        if guard.is_none() {
            let root = self.opts.root.clone();
            let font_dir = root.join("turzx").join("fonts");
            let r = Renderer::new(&root, &font_dir);
            *guard = Some(r);
        }
        let r = match guard.as_mut() {
            Some(r) => r,
            None => {
                let root = self.opts.root.clone();
                let font_dir = root.join("turzx").join("fonts");
                *guard = Some(Renderer::new(&root, &font_dir));
                match guard.as_mut() {
                    Some(r) => r,
                    None => return f(&mut Renderer::new(&root, &font_dir)),
                }
            }
        };
        r.set_tz_offset(self.source.tz_offset_secs());
        f(r)
    }

    /// `AstryxJsApi.turzx_save`.
    pub fn turzx_save(&self, patch: Option<&Value>) -> Value {
        let patch = patch.cloned().unwrap_or(Value::Null);
        let res = {
            let mut g = self.lock();
            let r = turzx_cfg::fill_cfg(&mut g.store.cfg)
                .and_then(|_| turzx_cfg::save_patch(&mut g.store.cfg, &patch));
            match r {
                Ok(v) => Ok(v),
                Err(e) => Err(e.msg),
            }
        };
        match res {
            Ok(v) => {
                let ok = v.get("ok").and_then(Value::as_bool).unwrap_or(false);
                if ok {
                    self.save_cfg();
                }
                v
            }
            Err(msg) => {
                let snap = {
                    let g = self.lock();
                    snapshot_turzx(&g.store.cfg)
                };
                json!({"ok": false, "error": msg, "turzx": snap})
            }
        }
    }

    /// `AstryxJsApi.turzx_preview` (goi `TS.get_preview_png`).
    pub fn turzx_preview(&self, layout_id: Option<&Value>) -> Value {
        match self.turzx_preview_inner(layout_id) {
            Ok(v) => v,
            Err(msg) => json!({"ok": false, "error": msg, "png": "", "w": 0, "h": 0}),
        }
    }

    fn turzx_preview_inner(&self, layout_id: Option<&Value>) -> Result<Value, String> {
        let cfg = {
            let g = self.lock();
            g.store.cfg.get("turzx").cloned().unwrap_or(Value::Null)
        };
        let section = if cfg.is_object() {
            cfg
        } else {
            Value::Object(Map::new())
        };
        let mut wrapper = json!({"turzx": section});
        let filled = turzx_cfg::fill_cfg(&mut wrapper).map_err(|e| e.msg)?;
        let layouts = filled
            .get("layouts")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let lid = match layout_id {
            Some(v) if truthy(v) => py_str(v),
            _ => match filled.get("active") {
                Some(v) if truthy(v) => py_str(v),
                _ => String::new(),
            },
        };
        let layout = match layouts.get(&lid) {
            Some(v) => v.clone(),
            None => return Err("Không tìm thấy bố cục.".to_string()),
        };
        let (data, reg) = feed_build(&self.inner, &self.source)?;
        let labels = labels_from_reg(&reg);
        let hist = {
            let g = self.lock();
            clone_history(&g.history).ok_or_else(|| "Không tạo được lịch sử.".to_string())?
        };
        let size = size_for_layout(&layout);
        let t = self.source.now();
        let rendered = self.with_renderer(|r| {
            render_to_data_url(r, &layout, &data, &labels, &hist, size, t)
        });
        match rendered {
            Ok((png, w, h)) => {
                let mut m = Map::new();
                m.insert("ok".to_string(), Value::Bool(true));
                m.insert("png".to_string(), Value::String(png));
                m.insert("w".to_string(), Value::Number(w.into()));
                m.insert("h".to_string(), Value::Number(h.into()));
                Ok(Value::Object(m))
            }
            Err(e) => Err(e),
        }
    }

    /// `AstryxJsApi.turzx_sources`.
    pub fn turzx_sources(&self) -> Value {
        match feed_build(&self.inner, &self.source) {
            Ok((data, reg)) => {
                let mut out: Vec<Value> = Vec::new();
                if let Some(m) = reg.as_object() {
                    for (key, meta) in m {
                        let mm = meta.as_object();
                        let label = mm
                            .and_then(|x| x.get("label"))
                            .cloned()
                            .unwrap_or_else(|| Value::String(key.clone()));
                        let unit = mm
                            .and_then(|x| x.get("unit"))
                            .cloned()
                            .unwrap_or_else(|| Value::String(String::new()));
                        let group = mm
                            .and_then(|x| x.get("group"))
                            .cloned()
                            .unwrap_or_else(|| Value::String(String::new()));
                        let raw = data.get(key).unwrap_or(&Value::Null);
                        let value = match to_float(raw) {
                            Some(f) => num_val(f),
                            None => Value::Null,
                        };
                        let mut item = Map::new();
                        item.insert("key".to_string(), Value::String(key.clone()));
                        item.insert("label".to_string(), label);
                        item.insert("unit".to_string(), unit);
                        item.insert("group".to_string(), group);
                        item.insert("value".to_string(), value);
                        out.push(Value::Object(item));
                    }
                }
                Value::Array(out)
            }
            Err(_) => Value::Array(Vec::new()),
        }
    }

    /// `AstryxJsApi.turzx_templates`.
    pub fn turzx_templates(&self) -> Value {
        let templates = turzx_cfg::templates();
        let arr = templates.as_array().cloned().unwrap_or_default();
        let mut out: Vec<Value> = Vec::new();
        for tpl in arr.iter() {
            let id = tpl.get("id").cloned().unwrap_or(Value::Null);
            let name = tpl.get("name").cloned().unwrap_or(Value::Null);
            let orient = tpl.get("orient").cloned().unwrap_or(Value::Null);
            let png = match self.render_template_thumb(tpl) {
                Ok(s) => s,
                Err(_) => String::new(),
            };
            let mut m = Map::new();
            m.insert("id".to_string(), id);
            m.insert("name".to_string(), name);
            m.insert("orient".to_string(), orient);
            m.insert("png".to_string(), Value::String(png));
            out.push(Value::Object(m));
        }
        Value::Array(out)
    }

    fn render_template_thumb(&self, tpl: &Value) -> Result<String, String> {
        let (data, reg) = feed_build(&self.inner, &self.source)?;
        let labels = labels_from_reg(&reg);
        let hist = {
            let g = self.lock();
            clone_history(&g.history).ok_or_else(|| "Không tạo được lịch sử.".to_string())?
        };
        let layout = match tpl.get("layout") {
            Some(v) if truthy(v) => v.clone(),
            _ => tpl.clone(),
        };
        let size = size_for_layout(&layout);
        let t = self.source.now();
        let (url, _w, _h) = self.with_renderer(|r| {
            render_to_data_url(r, &layout, &data, &labels, &hist, size, t)
        })?;
        Ok(url)
    }

    /// `AstryxJsApi.turzx_add_layout`.
    pub fn turzx_add_layout(&self, template_id: Option<&Value>, name: Option<&Value>) -> Value {
        let tid = template_id.cloned().unwrap_or(Value::Null);
        let nm = name.cloned().unwrap_or(Value::Null);
        let uuids = fresh_uuids();
        let res = {
            let mut g = self.lock();
            match turzx_cfg::add_layout(&mut g.store.cfg, &tid, &nm, &uuids) {
                Ok(v) => Ok(v),
                Err(e) => Err(e.msg),
            }
        };
        match res {
            Ok(v) => {
                if v.get("ok").and_then(Value::as_bool).unwrap_or(false) {
                    self.save_cfg();
                }
                v
            }
            Err(msg) => {
                let snap = {
                    let g = self.lock();
                    snapshot_turzx(&g.store.cfg)
                };
                json!({"ok": false, "error": msg, "turzx": snap})
            }
        }
    }

    /// `AstryxJsApi.turzx_delete_layout`.
    pub fn turzx_delete_layout(&self, id: Option<&Value>) -> Value {
        let idv = id.cloned().unwrap_or(Value::Null);
        let res = {
            let mut g = self.lock();
            match turzx_cfg::delete_layout(&mut g.store.cfg, &idv) {
                Ok(v) => Ok(v),
                Err(e) => Err(e.msg),
            }
        };
        match res {
            Ok(v) => {
                if v.get("ok").and_then(Value::as_bool).unwrap_or(false) {
                    self.save_cfg();
                }
                v
            }
            Err(msg) => {
                let snap = {
                    let g = self.lock();
                    snapshot_turzx(&g.store.cfg)
                };
                json!({"ok": false, "error": msg, "turzx": snap})
            }
        }
    }

    /// `AstryxJsApi.turzx_duplicate_layout`.
    pub fn turzx_duplicate_layout(&self, id: Option<&Value>) -> Value {
        let idv = id.cloned().unwrap_or(Value::Null);
        let uuids = fresh_uuids();
        let res = {
            let mut g = self.lock();
            match turzx_cfg::duplicate_layout(&mut g.store.cfg, &idv, &uuids) {
                Ok(v) => Ok(v),
                Err(e) => Err(e.msg),
            }
        };
        match res {
            Ok(v) => {
                if v.get("ok").and_then(Value::as_bool).unwrap_or(false) {
                    self.save_cfg();
                }
                v
            }
            Err(msg) => {
                let snap = {
                    let g = self.lock();
                    snapshot_turzx(&g.store.cfg)
                };
                json!({"ok": false, "error": msg, "turzx": snap})
            }
        }
    }

    /// `AstryxJsApi.turzx_pick_file`.
    pub fn turzx_pick_file(&self, kind: Option<&Value>) -> Result<Value, ApiError> {
        let kind_s = match kind {
            Some(v) if truthy(v) => py_str(v),
            _ => String::new(),
        };
        let k = kind_s.trim().to_lowercase();
        let (title, types): (&str, Vec<String>) = match k.as_str() {
            "image" => (
                "Chọn ảnh cho màn TURZX",
                vec![
                    "Ảnh (*.png;*.jpg;*.jpeg;*.bmp;*.webp;*.gif)".to_string(),
                    "Tất cả (*.*)".to_string(),
                ],
            ),
            "gif" => (
                "Chọn ảnh động GIF cho màn TURZX",
                vec!["Ảnh động GIF (*.gif)".to_string(), "Tất cả (*.*)".to_string()],
            ),
            "video" => (
                "Chọn video nền cho màn TURZX",
                vec!["Video (*.mp4;*.h264)".to_string(), "Tất cả (*.*)".to_string()],
            ),
            _ => {
                return Ok(json!({"ok": false, "error": "Loại tệp không hợp lệ."}));
            }
        };
        match self.pick_file(title, &types) {
            Some(p) if !p.is_empty() => Ok(json!({"ok": true, "path": p})),
            _ => Ok(json!({"ok": false, "cancelled": true})),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::sensor_merge::SensorConfig;
    use crate::backend::ControllerOptions;
    use std::path::PathBuf;
    use std::sync::atomic::AtomicUsize;

    struct FakeFeedSource {
        sensors: Mutex<Value>,
        now: Mutex<f64>,
        mono: Mutex<f64>,
        read_count: AtomicUsize,
    }

    impl FakeFeedSource {
        fn new(sensors: Value, now: f64) -> Self {
            Self {
                sensors: Mutex::new(sensors),
                now: Mutex::new(now),
                mono: Mutex::new(1000.0),
                read_count: AtomicUsize::new(0),
            }
        }

        fn set_sensors(&self, sensors: Value) {
            *lock_mutex(&self.sensors) = sensors;
        }

        fn set_now(&self, now: f64) {
            *lock_mutex(&self.now) = now;
        }

        fn reads(&self) -> usize {
            self.read_count.load(Ordering::SeqCst)
        }
    }

    impl LiveSource for FakeFeedSource {
        fn read_sensors(&self, _cfg: &SensorConfig) -> Value {
            self.read_count.fetch_add(1, Ordering::SeqCst);
            lock_mutex(&self.sensors).clone()
        }

        fn now(&self) -> f64 {
            *lock_mutex(&self.now)
        }

        fn mono(&self) -> f64 {
            *lock_mutex(&self.mono)
        }
    }

    fn make_ctrl(source: Arc<FakeFeedSource>, tag: &str) -> (Arc<Controller>, PathBuf) {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let dir = std::env::temp_dir().join(format!(
            "astryx_turzx_unit_{tag}_{}_{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let mut opts = ControllerOptions::new(&dir, &dir);
        opts.legacy_config = None;
        opts.log_file = None;
        opts.version = "2.0.0".to_string();
        let ctrl = Controller::with_source(opts, source).expect("controller");
        (ctrl, dir)
    }

    fn seed_stale_cpu_cache(ctrl: &Controller, temp: f64, clock: f64, ts: f64) {
        let mut g = ctrl.lock();
        g.hub["cpu_temp"] = num_val(temp);
        g.hub["temp_ts"] = num_val(ts);
        g.hub["cpu_clock"] = num_val(clock);
        g.hub["cpu_clock_ts"] = num_val(ts);
    }

    fn source_val(sources: &Value, key: &str) -> Option<Value> {
        sources.as_array()?.iter().find_map(|item| {
            if item.get("key").and_then(Value::as_str) == Some(key) {
                item.get("value").cloned()
            } else {
                None
            }
        })
    }

    #[test]
    fn hidden_feed_prefers_fresh_source_over_stale_cache_and_updates_water_delta() {
        let t0 = 1_766_000_000.0;
        let src = Arc::new(FakeFeedSource::new(
            json!({
                "[Tổng hợp] CPU Package (Tctl/Tdie)": [74.5, "°C"],
                "[Tự đọc] CPU / Clock": [5250.0, "MHz"],
                "[Tổng hợp] Nhiệt nước làm mát": [34.5, "°C"],
            }),
            t0 + 60.0,
        ));
        let (ctrl, dir) = make_ctrl(Arc::clone(&src), "fresh_over_stale");
        seed_stale_cpu_cache(&ctrl, 41.0, 3600.0, t0);
        ctrl.set_hidden(true);

        let reads_before = src.reads();
        let (data, _reg) = feed_build(&ctrl.inner, &ctrl.source).expect("feed_build");
        assert_eq!(src.reads(), reads_before + 1, "chi doc nguon cam bien mot lan");
        assert_eq!(data.get("cpu_temp"), Some(&json!(74.5)));
        assert_eq!(data.get("cpu_clock"), Some(&json!(5250.0)));
        assert_eq!(data.get("water_delta"), Some(&json!(40.0)));
        assert_eq!(ctrl.lock().hub["temp_ts"], json!(t0));

        // Unprefixed "CPU / Clock" khong co trong nhanh hub_obj cua DataFeed.build,
        // nhung feed_raw phai lay gia tri moi thay vi cache cu 3600.
        src.set_sensors(json!({
            "[Tổng hợp] CPU Package (Tctl/Tdie)": [68.0, "°C"],
            "CPU / Clock": [5120.0, "MHz"],
            "[Tổng hợp] Nhiệt nước làm mát": [33.0, "°C"],
        }));
        src.set_now(t0 + 65.0);

        let (data2, _reg2) = feed_build(&ctrl.inner, &ctrl.source).expect("feed_build unprefixed");
        assert_eq!(data2.get("cpu_temp"), Some(&json!(68.0)));
        assert_eq!(data2.get("cpu_clock"), Some(&json!(5120.0)));
        assert_eq!(data2.get("water_delta"), Some(&json!(35.0)));

        // Kiem chung qua API turzx_sources.
        let sources = ctrl.turzx_sources();
        assert_eq!(source_val(&sources, "cpu_temp"), Some(json!(68.0)));
        assert_eq!(source_val(&sources, "cpu_clock"), Some(json!(5120.0)));
        assert_eq!(source_val(&sources, "water_delta"), Some(json!(35.0)));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hidden_feed_fallback_expires_and_recovers_when_sensor_drops_and_returns() {
        let t0 = 1_766_000_100.0;
        let src = Arc::new(FakeFeedSource::new(
            json!({
                "[Tổng hợp] CPU Package (Tctl/Tdie)": [78.0, "°C"],
                "[Tự đọc] CPU / Clock": [5300.0, "MHz"],
                "[Tổng hợp] Nhiệt nước làm mát": [33.0, "°C"],
            }),
            t0,
        ));
        let (ctrl, dir) = make_ctrl(Arc::clone(&src), "drop_and_recover");
        seed_stale_cpu_cache(&ctrl, 78.0, 5300.0, t0);
        ctrl.set_hidden(true);

        // Mau dau khi an xuong khay.
        let (d1, _r1) = feed_build(&ctrl.inner, &ctrl.source).expect("initial");
        assert_eq!(d1.get("cpu_temp"), Some(&json!(78.0)));
        assert_eq!(d1.get("cpu_clock"), Some(&json!(5300.0)));
        assert_eq!(d1.get("water_delta"), Some(&json!(45.0)));

        // Mat cam bien CPU tam thoi trong TTL (< 15s): giu fallback tu mau moi nhat.
        src.set_sensors(json!({
            "[Tổng hợp] Nhiệt nước làm mát": [33.0, "°C"],
        }));
        src.set_now(t0 + 5.0);
        let (d2, _r2) = feed_build(&ctrl.inner, &ctrl.source).expect("within ttl");
        assert_eq!(d2.get("cpu_temp"), Some(&json!(78.0)));
        assert_eq!(d2.get("cpu_clock"), Some(&json!(5300.0)));
        assert_eq!(d2.get("water_delta"), Some(&json!(45.0)));

        // Het TTL (>= 15s) khi cam bien van mat: khong giu gia tri cu, tra null va giu nguyen reg.
        src.set_now(t0 + super::super::TEMP_CACHE_TTL + 5.0);
        let (d3, r3) = feed_build(&ctrl.inner, &ctrl.source).expect("expired");
        assert_eq!(d3.get("cpu_temp"), Some(&Value::Null));
        assert_eq!(d3.get("cpu_clock"), Some(&Value::Null));
        assert_eq!(d3.get("water_delta"), Some(&Value::Null));
        assert!(r3.get("cpu_temp").is_some());
        assert!(r3.get("cpu_clock").is_some());
        assert!(r3.get("water_delta").is_some());

        // Mat sach du lieu cam bien ({}): van tra null, khong panic.
        src.set_sensors(json!({}));
        src.set_now(t0 + super::super::TEMP_CACHE_TTL + 10.0);
        let (d4, _r4) = feed_build(&ctrl.inner, &ctrl.source).expect("empty sensors");
        assert_eq!(d4.get("cpu_temp"), Some(&Value::Null));
        assert_eq!(d4.get("cpu_clock"), Some(&Value::Null));
        assert_eq!(d4.get("water_delta"), Some(&Value::Null));

        // Cam bien tro lai: cap nhat lai ngay voi dung hinh dang so.
        src.set_sensors(json!({
            "[Tổng hợp] CPU Package (Tctl/Tdie)": [63.5, "°C"],
            "[Tự đọc] CPU / Clock": [4850.0, "MHz"],
            "[Tổng hợp] Nhiệt nước làm mát": [33.5, "°C"],
        }));
        src.set_now(t0 + super::super::TEMP_CACHE_TTL + 15.0);
        let (d5, _r5) = feed_build(&ctrl.inner, &ctrl.source).expect("recovered");
        assert_eq!(d5.get("cpu_temp"), Some(&json!(63.5)));
        assert_eq!(d5.get("cpu_clock"), Some(&json!(4850.0)));
        assert_eq!(d5.get("water_delta"), Some(&json!(30.0)));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hidden_feed_stale_prehide_cache_is_not_used_when_sensors_empty() {
        let t0 = 1_766_000_000.0;
        let src = Arc::new(FakeFeedSource::new(json!({}), t0 + 60.0));
        let (ctrl, dir) = make_ctrl(Arc::clone(&src), "stale_prehide_empty");
        seed_stale_cpu_cache(&ctrl, 55.0, 4200.0, t0);
        ctrl.set_hidden(true);

        let (data, _reg) = feed_build(&ctrl.inner, &ctrl.source).expect("feed_build");
        assert_eq!(data.get("cpu_temp"), Some(&Value::Null));
        assert_eq!(data.get("cpu_clock"), Some(&Value::Null));
        assert_eq!(data.get("water_delta"), Some(&Value::Null));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
