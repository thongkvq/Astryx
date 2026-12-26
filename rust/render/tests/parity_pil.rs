//! Test so khop thu vien anh nho (`astryx_render::pil`) voi mau Pillow.
//! Moi dong `parity/pil.jsonl`: {"fn","args","out"} hoac {"fn","args","err"}.
//! Anh sinh tu seed; out la mo ta anh (mode, size, sha256, pixels neu nho).
//! Truong hop `"lossy": true` (JPEG/WebP mat du lieu) so diem anh voi sai
//! so toi da 4 moi kenh, trung binh duoi 1.

use std::env;
use std::fs;

use astryx_render::pil;
use serde_json::Value;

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
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Null, Value::Null) => true,
        _ => false,
    }
}

fn from_hex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len() / 2);
    let hv = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    for i in (0..b.len()).step_by(2) {
        out.push((hv(b[i])? << 4) | hv(b[i + 1])?);
    }
    Some(out)
}

fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 240 {
        format!("{}...", &s[..240])
    } else {
        s
    }
}

/// So khop co nguong cho anh mat du lieu: mode/size chinh xac, pixels lech toi da 4/kenh va trung binh < 1.
fn compare_lossy(exp: &Value, act: &Value) -> std::result::Result<(), String> {
    let eo = exp.as_object().ok_or("lossy: expected khong phai object")?;
    let ao = act.as_object().ok_or("lossy: actual khong phai object")?;
    for k in ["mode", "size"] {
        if eo.get(k) != ao.get(k) {
            return Err(format!("lossy {k}: {eof} != {aof}", eof = short(eo.get(k).unwrap_or(&Value::Null)), aof = short(ao.get(k).unwrap_or(&Value::Null))));
        }
    }
    let ep = eo
        .get("pixels")
        .and_then(Value::as_str)
        .and_then(from_hex)
        .ok_or("lossy: expected thieu pixels")?;
    let ap = ao
        .get("pixels")
        .and_then(Value::as_str)
        .and_then(from_hex)
        .ok_or("lossy: actual thieu pixels")?;
    if ep.len() != ap.len() {
        return Err(format!("lossy: do dai pixels {} != {}", ep.len(), ap.len()));
    }
    if ep.is_empty() {
        return Ok(());
    }
    let mut maxd = 0i32;
    let mut sum = 0u64;
    for (a, b) in ep.iter().zip(ap.iter()) {
        let d = (*a as i32 - *b as i32).abs();
        if d > maxd {
            maxd = d;
        }
        sum += d as u64;
    }
    let mean = sum as f64 / ep.len() as f64;
    if maxd > 4 || mean >= 1.0 {
        return Err(format!(
            "lossy: lech max {} (cho 4), trung binh {:.4} (cho <1), n={}",
            maxd,
            mean,
            ep.len()
        ));
    }
    // Cac khoa khac (vd orientation) so chinh xac.
    for (k, v) in eo {
        if k == "lossy" || k == "pixels" || k == "sha256" {
            continue;
        }
        let av = ao.get(k).ok_or_else(|| format!("lossy thieu khoa {k}"))?;
        if !strict_eq(v, av) {
            return Err(format!("lossy khoa {k}: {} != {}", short(v), short(av)));
        }
        let _ = &mut maxd;
    }
    Ok(())
}

fn compare(exp: &Value, act: &Value, path: &str) -> std::result::Result<(), String> {
    if let Value::Object(eo) = exp {
        if eo.get("lossy").and_then(Value::as_bool) == Some(true) {
            return compare_lossy(exp, act);
        }
    }
    if strict_eq(exp, act) {
        return Ok(());
    }
    // Thong bao loi chi tiet hon cho object/array
    match (exp, act) {
        (Value::Object(eo), Value::Object(ao)) => {
            for (k, v) in eo {
                let av = ao
                    .get(k)
                    .ok_or_else(|| format!("{path}.{k}: actual thieu khoa"))?;
                compare(v, av, &format!("{path}.{k}"))?;
            }
            for k in ao.keys() {
                if !eo.contains_key(k) {
                    return Err(format!("{path}: actual co khoa thua {k}"));
                }
            }
            let ek: Vec<&String> = eo.keys().collect();
            let ak: Vec<&String> = ao.keys().collect();
            if ek == ak {
                // Moi khoa da so khop (ke ca lossy) -> coi nhu khop.
                Ok(())
            } else {
                Err(format!("{path}: thu tu khoa khac ({})", eo.len()))
            }
        }
        (Value::Array(ea), Value::Array(aa)) => {
            if ea.len() != aa.len() {
                return Err(format!("{path}: do dai {} != {}", ea.len(), aa.len()));
            }
            for (i, (x, y)) in ea.iter().zip(aa.iter()).enumerate() {
                compare(x, y, &format!("{path}[{i}]"))?;
            }
            Ok(())
        }
        _ => Err(format!(
            "{path}: {} != {}",
            short(exp),
            short(act)
        )),
    }
}

#[test]
fn parity_pil() {
    let path = env::var("ASTRYX_PARITY_PIL")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/../../parity/pil.jsonl").to_string());
    let filter = env::var("ASTRYX_PARITY_FN").ok();
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("doc {path}: {e}"));
    let mut total = 0usize;
    let mut failed = 0usize;
    let mut by_fn: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
    let mut details = Vec::new();
    for (lineno, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let case: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => panic!("dong {}: {e}", lineno + 1),
        };
        let name = case.get("fn").and_then(Value::as_str).unwrap_or("");
        if let Some(f) = &filter {
            if !name.contains(f.as_str()) {
                continue;
            }
        }
        total += 1;
        let args = case
            .get("args")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let got = pil::parity::eval(name, args);
        let entry = by_fn.entry(name.to_string()).or_insert((0, 0));
        entry.0 += 1;
        let res: std::result::Result<(), String> = if let Some(err) = case.get("err") {
            let want = err.as_str().unwrap_or("");
            match &got {
                Err(kind) if *kind == want => Ok(()),
                Err(kind) => Err(format!("loi: cho {want}, duoc {kind}")),
                Ok(v) => Err(format!("loi: cho {want}, duoc ok {}", short(v))),
            }
        } else {
            let want = case.get("out").unwrap_or(&Value::Null);
            match &got {
                Err(kind) => Err(format!("cho ok, duoc loi {kind}")),
                Ok(v) => compare(want, v, "out"),
            }
        };
        if let Err(msg) = res {
            failed += 1;
            entry.1 += 1;
            if details.len() < 25 {
                details.push(format!(
                    "dong {} fn={} args={} -> {}",
                    lineno + 1,
                    name,
                    short(case.get("args").unwrap_or(&Value::Null)),
                    msg
                ));
            }
        }
    }
    if failed > 0 {
        for d in &details {
            eprintln!("FAIL {d}");
        }
        eprintln!("--- theo fn (tong, hong) ---");
        for (k, (n, f)) in &by_fn {
            if *f > 0 {
                eprintln!("  {k}: {n} ca, {f} hong");
            }
        }
    }
    eprintln!("parity_pil: {total} ca, {failed} hong, {} fn", by_fn.len());
    assert_eq!(failed, 0, "parity_pil co {failed}/{total} ca lech");
}

/// Do toc do (chay rieng ban release):
/// `sh rust/cargo.sh test --release -p astryx-render --test parity_pil -- --ignored --nocapture`
#[test]
#[ignore]
fn bench_measure() {
    use astryx_render::pil::{Color, Image, Mode};
    use std::time::Instant;

    let w = 1280usize;
    let h = 480usize;
    // Anh RGBA va anh RGB sinh du lieu co dinh (LCG) cho do toc do.
    let mut seed: u32 = 0x2545_f491;
    let mut make = |mode: Mode, n: usize| -> Image {
        let mut d = vec![0u8; n];
        for b in d.iter_mut() {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            *b = (seed & 0xff) as u8;
        }
        Image::from_raw(mode, w as u32, h as u32, d).expect("size")
    };
    let dst = make(Mode::Rgba, w * h * 4);
    let src = make(Mode::Rgba, w * h * 4);
    let rgb = make(Mode::Rgb, w * h * 3);

    // 1) alpha_composite toan anh
    let iters = 5;
    let mut t0 = Instant::now();
    for _ in 0..iters {
        let mut a = dst.clone();
        a.alpha_composite(&src, (0, 0)).expect("composite");
        std::hint::black_box(&a);
    }
    let comp_ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;

    // 2) LANCZOS 1280x480 -> 1280x480? Do resize tu 1280x480 xuong 640x240 (giam) va len 1280x480 tu 640x240.
    let small = rgb.resize(640, 240, pil::resample::Resample::Lanczos).expect("resize");
    t0 = Instant::now();
    for _ in 0..iters {
        let out = rgb.resize(1200, 450, pil::resample::Resample::Lanczos).expect("resize");
        std::hint::black_box(&out);
    }
    let lz_down_ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;

    t0 = Instant::now();
    for _ in 0..iters {
        let out = small.resize(1280, 480, pil::resample::Resample::Lanczos).expect("resize");
        std::hint::black_box(&out);
    }
    let lz_up_ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;

    // 3) RGBA LANCZOS (co nhan truoc alpha)
    let rgba_small = dst.resize(640, 240, pil::resample::Resample::Lanczos).expect("resize");
    t0 = Instant::now();
    for _ in 0..iters {
        let out = rgba_small.resize(1280, 480, pil::resample::Resample::Lanczos).expect("resize");
        std::hint::black_box(&out);
    }
    let lz_rgba_up_ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;

    // 4) paint-like: fill + rounded rect de so voi ve man
    let _ = Color::rgba(1, 2, 3, 4);
    println!(
        "bench 1280x480 release (best-of-{} trung binh): alpha_composite {:.2} ms; LANCZOS RGB 1280x480->1200x450 {:.2} ms; LANCZOS RGB 640x240->1280x480 {:.2} ms; LANCZOS RGBA 640x240->1280x480 {:.2} ms",
        iters, comp_ms, lz_down_ms, lz_up_ms, lz_rgba_up_ms
    );
}
