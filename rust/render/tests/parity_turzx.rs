//! Test so khop bo ve TURZX (Rust) voi mau Python trong `parity/turzx.jsonl`.
//!
//! - Ca khong co chu (`exact=true`): SHA-256 anh Rust phai trung tuyet doi.
//! - Ca co chu (`exact=false`): so voi anh PNG day du trong
//!   `rust/target/parity-turzx/` (do `parity/record_turzx.py` ghi): khong diem
//!   nao lech qua 32, so diem lech qua 2 khong qua 1 % dien tich.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

use astryx_core::history::History;
use astryx_render::pil::{Image, Mode};
use astryx_render::turzx;
use astryx_render::turzx::Renderer;
use serde_json::Value;
use sha2::{Digest, Sha256};

fn project_root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    p
}

fn sha256_hex(bytes: &[u8]) -> String {
    let d = Sha256::digest(bytes);
    let mut s = String::with_capacity(d.len() * 2);
    for b in d.iter() {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

/// File media mau ghi tren Linux (`/srv/...`) co goc va dau gach khac Windows:
/// chi so phan tu `rust/target/parity-turzx/` tro di.
fn same_media(a: &str, b: &str) -> bool {
    let tail = |s: &str| {
        let s = s.replace('\\', "/");
        s.find("/rust/target/parity-turzx/").map(|i| s[i..].to_string())
    };
    matches!((tail(a), tail(b)), (Some(x), Some(y)) if x == y)
}

fn strict_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            if x.is_f64() != y.is_f64() {
                return false;
            }
            if x.is_f64() {
                x.as_f64().unwrap().to_bits() == y.as_f64().unwrap().to_bits()
            } else {
                x == y
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| strict_eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y.iter())
                    .all(|((ka, va), (kb, vb))| ka == kb && strict_eq(va, vb))
        }
        (Value::String(x), Value::String(y)) => x == y || (cfg!(windows) && same_media(x, y)),
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Null, Value::Null) => true,
        _ => false,
    }
}

fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 300 {
        format!("{}...", &s[..300])
    } else {
        s
    }
}

fn arg_str(v: &Value) -> Result<String, String> {
    v.as_str()
        .map(|s| s.to_string())
        .ok_or_else(|| format!("khong phai chuoi: {}", short(v)))
}

fn arg_f64(v: &Value) -> Result<f64, String> {
    v.as_f64()
        .ok_or_else(|| format!("khong phai so: {}", short(v)))
}

fn arg_i64(v: &Value) -> Result<i64, String> {
    if let Some(i) = v.as_i64() {
        return Ok(i);
    }
    if let Some(f) = v.as_f64() {
        if f.is_finite() && f.fract() == 0.0 {
            return Ok(f as i64);
        }
    }
    Err(format!("khong phai so nguyen: {}", short(v)))
}

fn arg_bool(v: &Value) -> Result<bool, String> {
    v.as_bool()
        .ok_or_else(|| format!("khong phai bool: {}", short(v)))
}

fn make_history(v: &Value) -> Option<History> {
    match v {
        Value::Null => None,
        Value::Object(o) => {
            let mut h = History::new(600.0, 1.0).ok()?;
            for (k, vals) in o {
                if let Some(arr) = vals.as_array() {
                    for item in arr {
                        h.append(k, item);
                    }
                }
            }
            Some(h)
        }
        _ => None,
    }
}

fn size_arg(v: &Value) -> Result<Option<(i64, i64)>, String> {
    match v {
        Value::Null => Ok(None),
        Value::Array(a) if a.len() == 2 => Ok(Some((arg_i64(&a[0])?, arg_i64(&a[1])?))),
        _ => Err(format!("size khong hop le: {}", short(v))),
    }
}

fn img_mode_name(img: &Image) -> &'static str {
    img.mode().name()
}

/// Doc PNG lam anh pil theo mode mong doi (RGB/RGBA/L).
fn load_png(path: &PathBuf, mode: &str) -> Result<Image, String> {
    let raw = fs::read(path).map_err(|e| format!("doc {}: {e}", path.display()))?;
    let dynimg = image::load_from_memory(&raw).map_err(|e| format!("giai PNG {}: {e}", path.display()))?;
    match mode {
        "RGB" => {
            let b = dynimg.to_rgb8();
            let (w, h) = (b.width(), b.height());
            Image::from_raw(Mode::Rgb, w, h, b.into_raw()).map_err(|e| format!("{e}"))
        }
        "RGBA" => {
            let b = dynimg.to_rgba8();
            let (w, h) = (b.width(), b.height());
            Image::from_raw(Mode::Rgba, w, h, b.into_raw()).map_err(|e| format!("{e}"))
        }
        "L" => {
            let b = dynimg.to_luma8();
            let (w, h) = (b.width(), b.height());
            Image::from_raw(Mode::L, w, h, b.into_raw()).map_err(|e| format!("{e}"))
        }
        _ => Err(format!("mode {mode} khong ho tro")),
    }
}

struct Stats {
    maxd: i32,
    over2_pixels: usize,
    area: usize,
}

fn compare_pixels(exp: &Image, act: &Image) -> Result<Stats, String> {
    if exp.mode() != act.mode() {
        return Err(format!(
            "mode khac: python {} != rust {}",
            exp.mode().name(),
            act.mode().name()
        ));
    }
    if exp.size() != act.size() {
        return Err(format!(
            "kich thuoc khac: python {:?} != rust {:?}",
            exp.size(),
            act.size()
        ));
    }
    let ch = exp.channels();
    let (w, h) = exp.size();
    let area = (w as usize) * (h as usize);
    let ed = exp.data();
    let ad = act.data();
    let mut maxd = 0i32;
    let mut over2 = 0usize;
    for p in 0..area {
        let mut worst = 0i32;
        for c in 0..ch {
            let d = (ed[p * ch + c] as i32 - ad[p * ch + c] as i32).abs();
            if d > worst {
                worst = d;
            }
        }
        if worst > 2 {
            over2 += 1;
        }
        if worst > maxd {
            maxd = worst;
        }
    }
    Ok(Stats {
        maxd,
        over2_pixels: over2,
        area,
    })
}

fn check_image_out(out: &Value, img: &Image) -> Result<Option<Stats>, String> {
    let obj = out.as_object().ok_or("out khong phai object")?;
    let ew = obj.get("w").and_then(Value::as_i64).unwrap_or(-1);
    let eh = obj.get("h").and_then(Value::as_i64).unwrap_or(-1);
    if ew != img.width() as i64 || eh != img.height() as i64 {
        return Err(format!(
            "kich thuoc {}x{} != python {ew}x{eh}",
            img.width(),
            img.height()
        ));
    }
    let emode = obj.get("mode").and_then(Value::as_str).unwrap_or("");
    if emode != img_mode_name(img) {
        return Err(format!(
            "mode {} != python {emode}",
            img_mode_name(img)
        ));
    }
    let exact = obj.get("exact").and_then(Value::as_bool).unwrap_or(false);
    let esha = obj.get("sha256").and_then(Value::as_str).unwrap_or("");
    if exact {
        let sha = sha256_hex(img.data());
        if sha != esha {
            return Err(format!("sha256 {sha} != python {esha}"));
        }
        return Ok(None);
    }
    let png_rel = obj
        .get("png")
        .and_then(Value::as_str)
        .ok_or("ca co chu thieu truong png")?;
    let png_path = project_root().join(png_rel);
    if !png_path.is_file() {
        return Err(format!(
            "chua co anh {}: phai chay `python3 parity/record_turzx.py --seed N --out ...` truoc",
            png_path.display()
        ));
    }
    let exp = load_png(&png_path, emode)?;
    let st = compare_pixels(&exp, img)?;
    if st.maxd > 32 {
        return Err(format!(
            "diem anh lech max {} > 32 ({} / {} diem lech >2)",
            st.maxd, st.over2_pixels, st.area
        ));
    }
    if st.area > 0 && st.over2_pixels * 100 > st.area {
        return Err(format!(
            "{} / {} diem ({:.2}%) lech qua 2 muc > 1% (max {})",
            st.over2_pixels,
            st.area,
            (st.over2_pixels as f64) * 100.0 / st.area as f64,
            st.maxd
        ));
    }
    Ok(Some(st))
}

fn eval_case(r: &mut Renderer, case: &Value) -> Result<Option<Stats>, String> {
    let name = case.get("fn").and_then(Value::as_str).unwrap_or("");
    let args = case.get("args").and_then(Value::as_array).ok_or("thieu args")?;
    let out = case.get("out").unwrap_or(&Value::Null);
    let root = project_root();
    match name {
        "turzx.render" => {
            if args.len() < 8 {
                return Err(format!("render thieu tham so: {}", args.len()));
            }
            let layout = &args[0];
            let data = &args[1];
            let hist = make_history(&args[2]);
            let size = size_arg(&args[3])?;
            let overlay = arg_bool(&args[4])?;
            let t = arg_f64(&args[5])?;
            let labels = if args[6].is_null() {
                None
            } else {
                Some(&args[6])
            };
            let tz = arg_i64(&args[7])?;
            r.set_tz_offset(tz);
            let img = r
                .render(layout, data, hist.as_ref(), size, overlay, t, labels)
                .map_err(|e| format!("render loi: {e}"))?;
            check_image_out(out, &img)
        }
        "turzx.render_key" => {
            if args.len() < 5 {
                return Err("render_key thieu tham so".to_string());
            }
            let hist = make_history(&args[2]);
            r.set_tz_offset(arg_i64(&args[4])?);
            let got = r
                .render_key(&args[0], &args[1], hist.as_ref(), arg_f64(&args[3])?)
                .map_err(|e| format!("render_key loi: {e}"))?;
            if !strict_eq(out, &got) {
                return Err(format!("render_key khac: python {} != rust {}", short(out), short(&got)));
            }
            Ok(None)
        }
        "turzx.media_frame_key" => {
            if args.len() < 3 {
                return Err("media_frame_key thieu tham so".to_string());
            }
            r.set_tz_offset(arg_i64(&args[2])?);
            let got = r
                .media_frame_key(&args[0], arg_f64(&args[1])?)
                .map_err(|e| format!("media_frame_key loi: {e}"))?;
            if !strict_eq(out, &got) {
                return Err(format!(
                    "media_frame_key khac: python {} != rust {}",
                    short(out),
                    short(&got)
                ));
            }
            Ok(None)
        }
        "turzx.layout_sources" | "turzx.graph_sources" => {
            if args.len() < 1 {
                return Err(format!("{name} thieu tham so"));
            }
            let got: Vec<String> = if name == "turzx.layout_sources" {
                turzx::layout_sources(&args[0])
            } else {
                turzx::graph_sources(&args[0])
            };
            let gv: Value = Value::Array(got.iter().map(|s| Value::String(s.clone())).collect());
            if !strict_eq(out, &gv) {
                return Err(format!("{name} khac: python {} != rust {}", short(out), short(&gv)));
            }
            Ok(None)
        }
        "turzx.transport_image" => {
            if args.len() < 2 {
                return Err("transport_image thieu tham so".to_string());
            }
            let rel = arg_str(&args[0])?;
            let rot = arg_i64(&args[1])?;
            let path = root.join(&rel);
            let emode = out.get("mode").and_then(Value::as_str).unwrap_or("RGBA");
            if !path.is_file() {
                return Err(format!(
                    "thieu file dau vao {}: phai chay recorder truoc",
                    path.display()
                ));
            }
            let src = load_png(&path, emode)?;
            let img = turzx::transport_image(&src, rot).map_err(|e| format!("transport loi: {e}"))?;
            check_image_out(out, &img)
        }
        "turzx.video_first_frame" => {
            if args.len() < 1 {
                return Err("video_first_frame thieu tham so".to_string());
            }
            let rel = arg_str(&args[0])?;
            let path = if std::path::Path::new(&rel).is_absolute() {
                PathBuf::from(&rel)
            } else {
                root.join(&rel)
            };
            let got = turzx::video_first_frame(&path.to_string_lossy());
            if out.is_null() {
                if let Some(img) = got {
                    return Err(format!(
                        "video_first_frame: python null, rust {}x{}",
                        img.width(),
                        img.height()
                    ));
                }
                return Ok(None);
            }
            match got {
                None => Err("video_first_frame: python co anh, rust None (thieu ffmpeg?)".to_string()),
                Some(img) => check_image_out(out, &img),
            }
        }
        _ => Err(format!("fn khong ho tro: {name}")),
    }
}

#[test]
fn parity_turzx() {
    let path = env::var("ASTRYX_PARITY_TURZX").unwrap_or_else(|_| {
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../parity/turzx.jsonl").to_string()
    });
    let data = fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!("doc {path}: {e} (can file mau; chay parity/record_turzx.py truoc)")
    });
    let base = project_root();
    let font_dir = base.join("turzx").join("fonts");
    let mut r = Renderer::new(&base, &font_dir);
    let mut total = 0usize;
    let mut failed = 0usize;
    let mut by_fn: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
    let mut details: Vec<String> = Vec::new();
    let mut text_stats: Vec<Stats> = Vec::new();
    for (lineno, line) in data.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let case: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => panic!("dong {}: {e}", lineno + 1),
        };
        let fn_name = case
            .get("fn")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        total += 1;
        let res = eval_case(&mut r, &case);
        match res {
            Ok(st) => {
                if let Some(s) = st {
                    text_stats.push(s);
                }
                by_fn.entry(fn_name).or_insert((0, 0)).0 += 1;
            }
            Err(e) => {
                failed += 1;
                by_fn.entry(fn_name).or_insert((0, 0)).1 += 1;
                if details.len() < 25 {
                    details.push(format!("dong {}: {e}", lineno + 1));
                }
            }
        }
    }
    let mut summary = String::new();
    for (k, (ok, bad)) in &by_fn {
        summary.push_str(&format!("  {k}: ok {ok}, hong {bad}\n"));
    }
    if !text_stats.is_empty() {
        let worst_max = text_stats.iter().map(|s| s.maxd).max().unwrap_or(0);
        let worst_pct = text_stats
            .iter()
            .map(|s| {
                if s.area > 0 {
                    (s.over2_pixels as f64) * 100.0 / s.area as f64
                } else {
                    0.0
                }
            })
            .fold(0.0f64, f64::max);
        eprintln!(
            "parity_turzx: {} ca co chu, lech max lon nhat {} muc, ty le diem lech>2 lon nhat {:.3}%",
            text_stats.len(),
            worst_max,
            worst_pct
        );
    }
    if failed > 0 {
        panic!(
            "parity_turzx: {failed}/{total} ca hong\n{summary}chi tiet:\n{}",
            details.join("\n")
        );
    }
    eprintln!("parity_turzx: {total} ca khop\n{summary}");
}

/// Do toc do 3 mau nang nhat (rong that 1280x720), ban release:
/// lan dau (xoa cache) va khi da co cache. In so cung so do Python tren cung may.
#[test]
#[ignore]
fn perf_turzx() {
    let base = project_root();
    let font_dir = base.join("turzx").join("fonts");
    let mut r = Renderer::new(&base, &font_dir);
    // Cung bo so lieu voi phep do Python (xem bao cao task-40).
    let mut data = serde_json::Map::new();
    let vals: [(&str, f64); 24] = [
        ("cpu_temp", 62.5),
        ("cpu_load", 37.0),
        ("cpu_power", 118.4),
        ("cpu_clock", 5200.0),
        ("gpu_temp", 66.0),
        ("gpu_load", 48.0),
        ("gpu_power", 301.5),
        ("gpu_clock", 2850.0),
        ("gpu_mem_clock", 1250.0),
        ("gpu_vram", 42.0),
        ("ram_temp", 44.0),
        ("ram_load", 55.0),
        ("ram_used_gb", 35.2),
        ("pump_rpm", 3100.0),
        ("pump_pwm", 62.0),
        ("water_temp", 34.5),
        ("water_flow", 98.0),
        ("water_delta", 28.0),
        ("fan_0", 880.0),
        ("fan_0_pwm", 48.0),
        ("disk_temp", 41.0),
        ("net_rx", 1.2),
        ("quota_claude_5h", 72.0),
        ("fps", 144.0),
    ];
    for (k, v) in vals.iter() {
        data.insert(k.to_string(), serde_json::json!(v));
    }
    let data_v = Value::Object(data.clone());
    // So do Python tren cung may (PIL 11.1.0, numpy 2.2.4, trung vi 7 lan,
    // 1280x720, cung bo so lieu): (cold_med, cold_min, warm_med, warm_min) ms.
    let py_base: [(&str, f64, f64, f64, f64); 3] = [
        ("rog_glacial", 97.05, 92.75, 41.80, 40.68),
        ("rog_strix", 104.88, 99.50, 40.01, 39.15),
        ("rog_astral", 105.05, 104.62, 40.19, 39.53),
    ];
    let tpls = astryx_core::turzx_cfg::templates();
    let tpl_list = tpls.as_array().cloned().unwrap_or_default();
    let mut hist = History::new(600.0, 1.0).expect("history");
    for i in 0..60 {
        for (k, v) in vals.iter() {
            hist.append(k, &serde_json::json!(v + ((i as f64) * 0.1)));
        }
    }
    for (name, pc, pcm, pw, pwm) in py_base {
        let layout = tpl_list
            .iter()
            .find(|t| t.get("id").and_then(Value::as_str) == Some(name))
            .and_then(|t| t.get("layout"))
            .cloned()
            .unwrap_or_else(|| panic!("thieu mau {name}"));
        // lam am font 1 lan (khong tinh vao so do)
        r.clear_caches();
        let _ = r.render(&layout, &data_v, Some(&hist), Some((1280, 720)), false, 1766500000.0, None);
        // lan dau: cache sach
        r.clear_caches();
        let t0 = Instant::now();
        let _ = r.render(&layout, &data_v, Some(&hist), Some((1280, 720)), false, 1766500000.0, None);
        let cold = t0.elapsed().as_secs_f64() * 1000.0;
        // co cache (cache rect/gauge/anh/nen)
        let t1 = Instant::now();
        let _ = r.render(&layout, &data_v, Some(&hist), Some((1280, 720)), false, 1766500000.0, None);
        let warm = t1.elapsed().as_secs_f64() * 1000.0;
        eprintln!(
            "perf_turzx {name}: lan dau {cold:.2} ms, co cache {warm:.2} ms | Python: lan dau {pc:.2} ms (min {pcm:.2}), co cache {pw:.2} ms (min {pwm:.2})"
        );
    }
}
