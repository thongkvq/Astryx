//! Anh xem truoc that cho may chu HTTP (thay `PlaceholderPreviews`).
//!
//! Dung chung mot bo dem `astryx_render::preview::Previews` va doc so lieu dang
//! chay cua `Controller`. Moi lan ve: khoa `inner` chi de chep nhanh du lieu can
//! dung, nha khoa roi moi ve/ma hoa duoi khoa cua bo dem. Khong bao gio giu
//! khoa `inner` khi ve anh nen cac vong doc cam bien khong bi chan.
//!
//! Khong ghi ra thiet bi, khong ghi vao `RogLcdStudio`: thu muc anh nguoi dung
//! la kho cua ban Rust (`Astryx-rs/thumbs`); neu thieu tep thi doc tu
//! `RogLcdStudio/thumbs` (chi doc).

use super::source::LiveSource;
use super::{as_bool, as_int, as_text, Controller, ControllerOptions};
use crate::api::ApiError;
use crate::http::Previews;
use astryx_core::config;
use astryx_render::preview::{
    GpuCfg, MbDraft, MbLcdInput, PreviewError, PreviewPaths, Previews as RenderPreviews,
    VgaLcdInput,
};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    match m.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

/// Thong bao loi cho nguoi dung (tieng Viet co dau).
fn preview_err(e: PreviewError) -> String {
    match e {
        PreviewError::Font(_) => "Thiếu phông chữ để vẽ ảnh xem trước.".to_string(),
        other => format!("Không vẽ được ảnh xem trước: {other}"),
    }
}

/// Thu muc font giong ban goc: Windows `C:\Windows\Fonts` roi `<root>/turzx/fonts`;
/// tren Linux la cac thu muc ma Pillow (ban goc) do tim (`~/.local/share/fonts`,
/// `/usr/local/share/fonts`, `/usr/share/fonts` theo XDG), thu muc hien tai, roi
/// `<root>/turzx/fonts`.
pub fn default_font_dirs(root: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    #[cfg(windows)]
    {
        let windir = std::env::var("WINDIR").ok().filter(|s| !s.is_empty());
        let base = windir.unwrap_or_else(|| "C:\\Windows".to_string());
        dirs.push(PathBuf::from(base).join("Fonts"));
        let lit = PathBuf::from("C:\\Windows").join("Fonts");
        if !dirs.contains(&lit) {
            dirs.push(lit);
        }
    }
    #[cfg(not(windows))]
    {
        let mut roots: Vec<PathBuf> = Vec::new();
        match std::env::var("XDG_DATA_HOME") {
            Ok(v) if !v.is_empty() => roots.push(PathBuf::from(v).join("fonts")),
            _ => {
                if let Ok(home) = std::env::var("HOME") {
                    if !home.is_empty() {
                        roots.push(PathBuf::from(home).join(".local/share/fonts"));
                    }
                }
            }
        }
        let data_dirs = std::env::var("XDG_DATA_DIRS")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());
        for d in data_dirs.split(':').filter(|s| !s.is_empty()) {
            roots.push(PathBuf::from(d).join("fonts"));
        }
        if let Ok(cwd) = std::env::current_dir() {
            dirs.push(cwd);
        }
        for r in roots {
            collect_font_dirs(&r, &mut dirs, 0);
        }
    }
    let turzx = root.join("turzx").join("fonts");
    if turzx.is_dir() {
        dirs.push(turzx);
    }
    let assets_fonts = root.join("assets").join("fonts");
    if assets_fonts.is_dir() {
        dirs.push(assets_fonts);
    }
    let mut out: Vec<PathBuf> = Vec::new();
    for d in dirs {
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out
}

/// Gom cac thu muc con chua font (Pillow tren Linux do de quy trong cac thu muc font).
#[cfg(not(windows))]
fn collect_font_dirs(dir: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    if depth > 4 {
        return;
    }
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return,
    };
    let mut has_font = false;
    let mut subdirs: Vec<PathBuf> = Vec::new();
    for ent in rd.flatten() {
        let p = ent.path();
        let ft = match ent.file_type() {
            Ok(t) => t,
            Err(_) => continue,
        };
        if ft.is_dir() {
            subdirs.push(p);
        } else if ft.is_file() {
            if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                let e = ext.to_ascii_lowercase();
                if e == "ttf" || e == "otf" || e == "ttc" {
                    has_font = true;
                }
            }
        }
    }
    if has_font {
        out.push(dir.to_path_buf());
    }
    for s in subdirs {
        collect_font_dirs(&s, out, depth + 1);
    }
}

/// Noi dung hien thi cho `http::Previews` cua app: bo dem dung chung + `Controller`.
pub struct BackendPreviews {
    ctrl: Arc<Controller>,
    render: Mutex<RenderPreviews>,
    /// Duong dan chinh (thumbs trong du lieu ban Rust).
    paths: PreviewPaths,
    /// Duong dan doc fallback: thumbs cu cua `RogLcdStudio` (chi doc, neu co).
    legacy_paths: Option<PreviewPaths>,
}

impl BackendPreviews {
    /// Tao voi duong dan mac dinh (anh trong `<root>/assets`, thumbs trong data_dir).
    pub fn new(ctrl: Arc<Controller>) -> Self {
        let root = ctrl.opts.root.clone();
        let fonts = default_font_dirs(&root);
        Self::with_font_dirs(ctrl, fonts)
    }

    /// Tao voi danh sach thu muc font chi dinh (test parity dung font alias).
    pub fn with_font_dirs(ctrl: Arc<Controller>, font_dirs: Vec<PathBuf>) -> Self {
        let root = ctrl.opts.root.clone();
        let data_dir = ctrl.opts.data_dir.clone();
        let assets = root.join("assets");
        let paths = PreviewPaths::new(assets.clone(), data_dir.join("thumbs"), font_dirs.clone());
        let legacy_paths = ctrl
            .opts
            .legacy_config
            .as_ref()
            .and_then(|p| p.parent())
            .map(|d| d.join("thumbs"))
            .filter(|d| *d != data_dir.join("thumbs"))
            .map(|d| PreviewPaths::new(assets, d, font_dirs));
        BackendPreviews {
            ctrl,
            render: Mutex::new(RenderPreviews::new()),
            paths,
            legacy_paths,
        }
    }

    /// Chon thu muc thumbs cho mot tep: uu tien kho ban Rust, chua co thi doc
    /// `RogLcdStudio` (khong bao gio ghi vao do).
    fn thumb_paths_for(&self, kind: &str, idx: i64) -> &PreviewPaths {
        let name = format!("{kind}_{idx}.png");
        if !self.paths.thumbs_dir.join(&name).is_file() {
            if let Some(lp) = &self.legacy_paths {
                if lp.thumbs_dir.join(&name).is_file() {
                    return lp;
                }
            }
        }
        &self.paths
    }

    fn render(&self) -> MutexGuard<'_, RenderPreviews> {
        lock(&self.render)
    }
}

/// Doc draft man main tu JSON (giong `parse_draft` cua parity preview).
fn parse_mb_draft(v: &Value) -> MbDraft {
    let d = MbDraft::default();
    let obj = v.as_object();
    let get_i = |k: &str, dflt: i32| -> i32 {
        let n = as_int(obj.and_then(|m| m.get(k)), dflt as i64);
        if n > i32::MAX as i64 {
            i32::MAX
        } else if n < i32::MIN as i64 {
            i32::MIN
        } else {
            n as i32
        }
    };
    let get_s = |k: &str, dflt: &str| -> String {
        match obj.and_then(|m| m.get(k)) {
            Some(Value::String(s)) => s.clone(),
            _ => dflt.to_string(),
        }
    };
    MbDraft {
        mode: get_i("mode", d.mode),
        mode_index: get_i("mode_index", d.mode_index),
        theme: get_i("theme", d.theme),
        image_path: get_s("image_path", &d.image_path),
        image_fit: get_s("image_fit", &d.image_fit),
        image_rotate: get_i("image_rotate", d.image_rotate),
    }
}

/// Doc `_mb_rows` (mang cac cap chuoi) tu hub.
fn parse_rows(v: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let arr = match v.as_array() {
        Some(a) => a,
        None => return out,
    };
    for r in arr {
        if let Some(pair) = r.as_array() {
            if pair.len() >= 2 {
                let a = as_text(pair.first());
                let b = as_text(pair.get(1));
                out.push((a, b));
            }
        }
    }
    out
}

/// Doc mau GPU (`gpu_sample`) thanh bang so thuc; null/khong phai so bi bo.
fn parse_sample(v: &Value) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    if let Some(o) = v.as_object() {
        for (k, x) in o {
            if let Some(f) = x.as_f64() {
                out.insert(k.clone(), f);
            }
        }
    }
    out
}

impl Previews for BackendPreviews {
    fn mb_thumb(&self, kind: &str, idx: i64) -> Result<(Vec<u8>, &'static str), String> {
        let paths = self.thumb_paths_for(kind, idx);
        let mut pv = self.render();
        let r = pv
            .render_mb_thumb(paths, kind, idx)
            .map_err(preview_err)?;
        r.encode().map_err(preview_err)
    }

    fn vga_thumb(&self, mode: i64) -> Result<(Vec<u8>, &'static str), String> {
        let m = mode.clamp(0, 7) as i32;
        let mut pv = self.render();
        let r = pv.render_vga_thumb(&self.paths, m).map_err(preview_err)?;
        r.encode().map_err(preview_err)
    }

    fn mb_lcd(
        &self,
        mode: Option<i64>,
        idx: Option<i64>,
        theme: Option<i64>,
    ) -> Result<(Vec<u8>, &'static str), String> {
        // Chep nhanh du lieu dang chay, nha khoa inner truoc khi ve.
        let (draft_v, rows_v, cpu_v, ram_v, t_start) = {
            let g = self.ctrl.lock();
            (
                g.mb_draft.clone(),
                g.hub.get("mb_rows").cloned().unwrap_or(Value::Null),
                g.hub.get("cpu_temp").cloned().unwrap_or(Value::Null),
                g.hub.get("ram_temp").cloned().unwrap_or(Value::Null),
                g.t_start,
            )
        };
        let elapsed = self.ctrl.source.mono() - t_start;
        let draft = parse_mb_draft(&draft_v);
        let rows = parse_rows(&rows_v);
        let cpu = cpu_v.as_f64();
        let ram = ram_v.as_f64();
        let mode_i = mode.map(|m| i32::try_from(m).unwrap_or(i32::MAX));
        let idx_i = idx.map(|v| i32::try_from(v).unwrap_or(i32::MAX));
        let theme_i = theme.map(|t| {
            i32::try_from(t).unwrap_or_else(|_| t.rem_euclid(4) as i32)
        });
        let mode_eff = mode_i.unwrap_or(draft.mode);
        let idx_eff = idx_i.unwrap_or(draft.mode_index) as i64;
        let paths = match mode_eff {
            1 => self.thumb_paths_for("wall", idx_eff),
            2 => self.thumb_paths_for("slot", idx_eff),
            3 => self.thumb_paths_for("anim", idx_eff),
            _ => &self.paths,
        };
        let input = MbLcdInput {
            draft: &draft,
            rows: &rows,
            cpu_temp: cpu,
            ram_temp: ram,
            elapsed,
            mode: mode_i,
            idx: idx_i,
            theme: theme_i,
        };
        let mut pv = self.render();
        let r = pv.render_mb_lcd(paths, &input).map_err(preview_err)?;
        r.encode().map_err(preview_err)
    }

    fn mb_image(
        &self,
        path: &str,
        fit: &str,
        rotate: i64,
    ) -> Result<(Vec<u8>, &'static str), String> {
        let rot = i32::try_from(rotate).unwrap_or(if rotate < 0 {
            i32::MIN
        } else {
            i32::MAX
        });
        let mut pv = self.render();
        let r = pv
            .render_mb_image_preview(&self.paths, path, fit, rot)
            .map_err(preview_err)?;
        r.encode().map_err(preview_err)
    }

    fn vga_lcd(&self, mode: Option<i64>) -> Result<(Vec<u8>, &'static str), String> {
        // Chep cau hinh gpu + mau + trang thai (nhu `_render_vga_lcd_pil`), roi nha khoa.
        let (gpu_v, sample_v, on_v, override_v, t_start) = {
            let mut g = self.ctrl.lock();
            let gpu_v = match config::ensure_gpu_cfg(&mut g.store.cfg) {
                Ok(v) => v,
                Err(e) => {
                    return Err(format!(
                        "Không đọc được cấu hình màn VGA: {}",
                        if e.msg.is_empty() { e.kind } else { &e.msg }
                    ))
                }
            };
            (
                gpu_v,
                g.hub.get("gpu_sample").cloned().unwrap_or(Value::Null),
                g.hub
                    .get("vga_lcd_on")
                    .cloned()
                    .unwrap_or(Value::Bool(true)),
                g.vga_override.clone(),
                g.t_start,
            )
        };
        let elapsed = self.ctrl.source.mono() - t_start;
        let gpu = GpuCfg::from_json(&gpu_v);
        let sample = parse_sample(&sample_v);
        let vga_lcd_on = as_bool(Some(&on_v), true);
        let ov: Option<String> = match &override_v {
            Value::String(s) => Some(s.clone()),
            _ => None,
        };
        let mode_i = mode.map(|m| i32::try_from(m).unwrap_or(i32::MAX));
        let input = VgaLcdInput {
            gpu: &gpu,
            gpu_sample: &sample,
            vga_lcd_on,
            draft_override: ov.as_deref(),
            elapsed,
            mode: mode_i,
        };
        let mut pv = self.render();
        let r = pv.render_vga_lcd(&self.paths, &input).map_err(preview_err)?;
        r.encode().map_err(preview_err)
    }

    fn vga_hero(&self, view: &str, sel: &str, width: i64) -> Result<(Vec<u8>, &'static str), String> {
        let w = width.clamp(320, 1400) as i32;
        let mut pv = self.render();
        let r = pv
            .render_vga_hero(&self.paths, view, sel, w)
            .map_err(preview_err)?;
        r.encode().map_err(preview_err)
    }
}

// ------------------------------------------------------- nguon so lieu mau ----

/// Nguon so lieu chi doc co dinh cho che do du lieu gia / test xem truoc.
pub struct SampleSource {
    mono: Mutex<f64>,
    now: Mutex<f64>,
    gpu_sample: Mutex<Value>,
}

impl Default for SampleSource {
    fn default() -> Self {
        Self::new()
    }
}

impl SampleSource {
    pub fn new() -> Self {
        SampleSource {
            mono: Mutex::new(0.0),
            now: Mutex::new(1_766_000_000.0),
            gpu_sample: Mutex::new(Value::Object(Map::new())),
        }
    }
    pub fn set_mono(&self, v: f64) {
        *lock(&self.mono) = v;
    }
    pub fn set_now(&self, v: f64) {
        *lock(&self.now) = v;
    }
    pub fn set_gpu_sample(&self, v: Value) {
        *lock(&self.gpu_sample) = v;
    }
}

impl LiveSource for SampleSource {
    fn gpu_sample(&self) -> Value {
        lock(&self.gpu_sample).clone()
    }
    fn now(&self) -> f64 {
        *lock(&self.now)
    }
    fn mono(&self) -> f64 {
        *lock(&self.mono)
    }
}

/// Trang thai mau cho che do du lieu gia va test parity.
pub fn sample_state() -> Value {
    json!({
        "cfg": {"gpu": {"lcd_mode": 0, "dash_mask": 129}},
        "mb_draft": {
            "mode": 4,
            "mode_index": 0,
            "theme": 0,
            "image_path": "",
            "image_fit": "cover",
            "image_rotate": 0
        },
        "mb_rows": [["CPU", "61.7C"], ["GPU", "59.4C"], ["RAM", "42.0C"]],
        "cpu_temp": 61.7,
        "ram_temp": 42.0,
        "gpu_sample": {
            "temp": 61.7,
            "clk": 2715.0,
            "use": 98.4,
            "fan": 1450.0,
            "mclk": 11201.0,
            "mu": 12.3,
            "pw": 240.0
        },
        "vga_lcd_on": true,
        "vga_override": Value::Null,
        "elapsed": 0.0
    })
}

/// Ap mot trang thai xem truoc (dinh dang JSON cua parity) vao Controller.
/// Dat `t_start = 0.0` va `source.mono() = elapsed` de `elapsed = mono - t_start`
/// khong bi lech so thuc (giong `_t0 = 0.0`, `time.now = elapsed` ban Python).
pub fn apply_preview_state(ctrl: &Controller, source: &SampleSource, state: &Value) {
    let elapsed = state.get("elapsed").and_then(Value::as_f64).unwrap_or(0.0);
    source.set_mono(elapsed);
    let gpu_sample = state
        .get("gpu_sample")
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()));
    source.set_gpu_sample(gpu_sample.clone());
    let mut g = ctrl.lock();
    g.store.cfg = match state.get("cfg") {
        Some(v) if v.is_object() => v.clone(),
        _ => Value::Object(Map::new()),
    };
    if let Some(d) = state.get("mb_draft") {
        g.mb_draft = d.clone();
    }
    if let Some(m) = g.hub.as_object_mut() {
        m.insert(
            "mb_rows".to_string(),
            state.get("mb_rows").cloned().unwrap_or_else(|| json!([])),
        );
        m.insert(
            "cpu_temp".to_string(),
            state.get("cpu_temp").cloned().unwrap_or(Value::Null),
        );
        m.insert(
            "ram_temp".to_string(),
            state.get("ram_temp").cloned().unwrap_or(Value::Null),
        );
        m.insert("gpu_sample".to_string(), gpu_sample);
        m.insert(
            "vga_lcd_on".to_string(),
            state
                .get("vga_lcd_on")
                .cloned()
                .unwrap_or(Value::Bool(true)),
        );
    }
    g.vga_override = state.get("vga_override").cloned().unwrap_or(Value::Null);
    g.t_start = 0.0;
}

/// Tao Controller mau cho che do du lieu gia (hoac test): `Controller` that voi
/// nguon `SampleSource` va trang thai mau. Khong bat vong lap nen, khong ghi file.
pub fn new_sample_controller(opts: ControllerOptions) -> Result<Arc<Controller>, ApiError> {
    let source = Arc::new(SampleSource::new());
    let ctrl = Controller::with_parts(opts, source.clone(), json!({}), json!({}))?;
    apply_preview_state(&ctrl, &source, &sample_state());
    Ok(ctrl)
}
