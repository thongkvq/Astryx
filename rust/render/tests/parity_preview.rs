//! Test so khop Rust voi mau Python trong `parity/preview.jsonl`.
//! Mau phu thuoc tep trong `rust/target/parity-preview/` (anh nguon, font
//! alias, anh PNG tham chieu) do `parity/record_preview.py` tao ra.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use astryx_render::pil::{self, Image, Mode};
use astryx_render::preview::{
    fit_image_file, image_to_le565, paint, prepare_image_file, rainbow_text,
    render_lcd_text, GifKey, GpuCfg, MbDraft, MbLcdInput, PreviewError, PreviewFormat, PreviewPaths,
    Previews, Rendered, VgaLcdInput,
};
use sha2::{Digest, Sha256};
use serde_json::Value;

fn sha_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    let out = h.finalize();
    let mut s = String::new();
    for b in out {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

fn strict_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            if x.is_f64() != y.is_f64() {
                return false;
            }
            if x.is_f64() {
                x.as_f64().map(f64::to_bits) == y.as_f64().map(f64::to_bits)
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

fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.len() > 160 {
        format!("{}...", &s[..160])
    } else {
        s
    }
}

// ------------------------------------------------------------ arg helpers
fn arg(args: &[Value], i: usize) -> Result<&Value, String> {
    args.get(i).ok_or_else(|| format!("thieu arg[{i}]"))
}

fn arg_str<'a>(args: &'a [Value], i: usize) -> Result<&'a str, String> {
    arg(args, i)?
        .as_str()
        .ok_or_else(|| format!("arg[{i}] khong phai chuoi: {}", short(arg(args, i).unwrap_or(&Value::Null))))
}

fn arg_opt_str<'a>(args: &'a [Value], i: usize) -> Result<Option<&'a str>, String> {
    match arg(args, i)? {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s)),
        v => Err(format!("arg[{i}] khong phai chuoi/null: {}", short(v))),
    }
}

fn val_i64(v: &Value) -> Result<i64, String> {
    match v {
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().filter(|x| x.is_finite()).map(|x| x as i64))
            .ok_or_else(|| format!("so khong hop le: {}", short(v))),
        _ => Err(format!("khong phai so: {}", short(v))),
    }
}

fn arg_i64(args: &[Value], i: usize) -> Result<i64, String> {
    val_i64(arg(args, i)?)
}

fn arg_i32(args: &[Value], i: usize) -> Result<i32, String> {
    let n = arg_i64(args, i)?;
    i32::try_from(n).map_err(|_| format!("so qua lon: {n}"))
}

fn arg_opt_i32(args: &[Value], i: usize) -> Result<Option<i32>, String> {
    match arg(args, i)? {
        Value::Null => Ok(None),
        v => Ok(Some(i32::try_from(val_i64(v)?).map_err(|_| "so qua lon".to_string())?)),
    }
}

fn arg_opt_f64(args: &[Value], i: usize) -> Result<Option<f64>, String> {
    match arg(args, i)? {
        Value::Null => Ok(None),
        Value::Number(n) => n
            .as_f64()
            .map(Some)
            .ok_or_else(|| "so khong hop le".to_string()),
        v => Err(format!("khong phai so/null: {}", short(v))),
    }
}

fn arg_f64(args: &[Value], i: usize) -> Result<f64, String> {
    arg_opt_f64(args, i)?.ok_or_else(|| format!("arg[{i}] la null"))
}

fn arg_bool(args: &[Value], i: usize) -> Result<bool, String> {
    arg(args, i)?
        .as_bool()
        .ok_or_else(|| format!("arg[{i}] khong phai bool"))
}

fn arg_u32(args: &[Value], i: usize) -> Result<u32, String> {
    let n = arg_i64(args, i)?;
    u32::try_from(n).map_err(|_| format!("so am/qua lon: {n}"))
}

fn parse_rows(v: &Value) -> Result<Vec<(String, String)>, String> {
    let a = v.as_array().ok_or_else(|| "rows khong phai mang".to_string())?;
    let mut out = Vec::new();
    for r in a {
        let pair = r.as_array().ok_or_else(|| "row khong phai mang".to_string())?;
        if pair.len() < 2 {
            return Err("row thieu cot".into());
        }
        let a0 = pair[0].as_str().unwrap_or("");
        let a1 = pair[1].as_str().unwrap_or("");
        out.push((a0.to_string(), a1.to_string()));
    }
    Ok(out)
}

fn parse_draft(v: &Value) -> Result<MbDraft, String> {
    let o = v.as_object().ok_or_else(|| "draft khong phai object".to_string())?;
    let d = MbDraft::default();
    let get_i = |k: &str, dflt: i32| -> Result<i32, String> {
        match o.get(k) {
            Some(x) => Ok(i32::try_from(val_i64(x)?).map_err(|_| "so qua lon".to_string())?),
            None => Ok(dflt),
        }
    };
    let get_s = |k: &str, dflt: &str| -> String {
        o.get(k).and_then(Value::as_str).unwrap_or(dflt).to_string()
    };
    Ok(MbDraft {
        mode: get_i("mode", d.mode)?,
        mode_index: get_i("mode_index", d.mode_index)?,
        theme: get_i("theme", d.theme)?,
        image_path: get_s("image_path", &d.image_path),
        image_fit: get_s("image_fit", &d.image_fit),
        image_rotate: get_i("image_rotate", d.image_rotate)?,
    })
}

fn parse_bg(v: &Value) -> Result<[u8; 3], String> {
    let a = v.as_array().ok_or_else(|| "bg khong phai mang".to_string())?;
    if a.len() < 3 {
        return Err("bg thieu kenh".into());
    }
    let mut out = [0u8; 3];
    for i in 0..3 {
        out[i] = val_i64(&a[i])?.clamp(0, 255) as u8;
    }
    Ok(out)
}

fn parse_sample(v: &Value) -> Result<BTreeMap<String, f64>, String> {
    let o = v.as_object().ok_or_else(|| "sample khong phai object".to_string())?;
    let mut out = BTreeMap::new();
    for (k, x) in o {
        match x {
            Value::Number(n) => {
                if let Some(f) = n.as_f64() {
                    out.insert(k.clone(), f);
                }
            }
            // null = thieu so lieu (Python smp.get tra None)
            _ => {}
        }
    }
    Ok(out)
}

// ------------------------------------------------------------ load / compare
fn load_plain(path: &Path) -> Result<Image, PreviewError> {
    let data = fs::read(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            PreviewError::NotFound(format!("{}", path.display()))
        } else {
            PreviewError::Io(format!("{}: {e}", path.display()))
        }
    })?;
    pil::io::decode(&data).map_err(|e| match e {
        pil::Error::Decode(s) => PreviewError::Decode(s.to_string()),
        pil::Error::Encode(s) => PreviewError::Encode(s.to_string()),
        other => PreviewError::Invalid(other.to_string()),
    })
}

fn load_ref(target: &Path, name: &str) -> Result<Image, String> {
    let p = target.join(name);
    load_plain(&p).map_err(|e| format!("khong doc duoc anh tham chieu {}: {e}", p.display()))
}

struct Out {
    image: Option<Image>,
    format: Option<PreviewFormat>,
    bytes: Option<Vec<u8>>,
    json: Option<Value>,
}

impl Out {
    fn img(image: Image, format: Option<PreviewFormat>) -> Out {
        Out {
            image: Some(image),
            format,
            bytes: None,
            json: None,
        }
    }
    fn rendered(r: Rendered) -> Out {
        Out {
            image: Some(r.image),
            format: Some(r.format),
            bytes: None,
            json: None,
        }
    }
    fn bytes(b: Vec<u8>) -> Out {
        Out {
            image: None,
            format: None,
            bytes: Some(b),
            json: None,
        }
    }
    fn json(v: Value) -> Out {
        Out {
            image: None,
            format: None,
            bytes: None,
            json: Some(v),
        }
    }
}

fn compare_image(
    actual: &Image,
    format: Option<PreviewFormat>,
    expected: &Value,
    target: &Path,
) -> Result<(), String> {
    let eo = expected
        .as_object()
        .ok_or_else(|| "out anh khong phai object".to_string())?;
    let exp_mode = eo
        .get("mode")
        .and_then(Value::as_str)
        .ok_or_else(|| "out anh thieu mode".to_string())?;
    if actual.mode().name() != exp_mode {
        return Err(format!(
            "mode: {} != {}",
            actual.mode().name(),
            exp_mode
        ));
    }
    let exp_w = eo
        .get("w")
        .and_then(Value::as_u64)
        .ok_or_else(|| "out anh thieu w".to_string())?;
    let exp_h = eo
        .get("h")
        .and_then(Value::as_u64)
        .ok_or_else(|| "out anh thieu h".to_string())?;
    if actual.width() as u64 != exp_w || actual.height() as u64 != exp_h {
        return Err(format!(
            "kich thuoc: {}x{} != {}x{}",
            actual.width(),
            actual.height(),
            exp_w,
            exp_h
        ));
    }

    // Kiem dinh dang ma hoa giong ban goc.
    if let Some(fmt_v) = eo.get("fmt") {
        let want = fmt_v.as_str().unwrap_or("");
        let f = format.ok_or_else(|| "ham phai tra Rendered nhung thieu fmt".to_string())?;
        match (f, want) {
            (PreviewFormat::Jpeg(q), "jpeg") => {
                let eq = eo.get("quality").and_then(Value::as_u64);
                if let Some(eq) = eq {
                    if eq != q as u64 {
                        return Err(format!("quality JPEG: {} != {}", q, eq));
                    }
                }
            }
            (PreviewFormat::Png, "png") => {}
            _ => return Err(format!("dinh dang: {:?} != {want}", f)),
        }
        let r = Rendered::new(actual.clone(), f);
        let (bytes, mime) = r
            .encode()
            .map_err(|e| format!("ma hoa lai loi: {e}"))?;
        if mime != f.mime() {
            return Err(format!("mime: {mime} != {}", f.mime()));
        }
        let magic_ok = match f {
            PreviewFormat::Jpeg(_) => bytes.len() > 2 && bytes[0] == 0xFF && bytes[1] == 0xD8,
            PreviewFormat::Png => bytes.len() > 8 && bytes[..8] == [137, 80, 78, 71, 13, 10, 26, 10],
        };
        if !magic_ok {
            return Err("bytes ma hoa khong co dau dinh dang".into());
        }
    } else if format.is_some() {
        return Err("ham tra Rendered nhung mau khong co fmt".into());
    }

    let text = eo.get("text").and_then(Value::as_bool).unwrap_or(false);
    let lossy = eo.get("lossy").and_then(Value::as_bool).unwrap_or(false);
    if let Some(refname) = eo.get("ref").and_then(Value::as_str) {
        let ref_img = load_ref(target, refname)?;
        if ref_img.mode() != actual.mode()
            || ref_img.width() != actual.width()
            || ref_img.height() != actual.height()
        {
            return Err(format!(
                "anh tham chieu {} khac mode/kich thuoc ({:?} {}x{} vs {:?} {}x{})",
                refname,
                ref_img.mode(),
                ref_img.width(),
                ref_img.height(),
                actual.mode(),
                actual.width(),
                actual.height()
            ));
        }
        let ch = actual.channels();
        let ad = actual.data();
        let ed = ref_img.data();
        let pixels = (actual.width() as u64) * (actual.height() as u64);
        let mut over2 = 0u64;
        let mut maxd = 0i32;
        for i in 0..pixels as usize {
            let mut pmax = 0i32;
            for c in 0..ch {
                let d = (ad[i * ch + c] as i32 - ed[i * ch + c] as i32).abs();
                if d > pmax {
                    pmax = d;
                }
            }
            if pmax > 2 {
                over2 += 1;
            }
            if pmax > maxd {
                maxd = pmax;
            }
        }
        if text {
            if maxd > 32 {
                return Err(format!(
                    "ca chu {refname}: lech max {maxd} > 32 ({over2} diem >2 / {pixels})"
                ));
            }
            if over2 * 100 > pixels {
                return Err(format!(
                    "ca chu {refname}: {over2}/{pixels} diem lech >2 (> 1%), max {maxd}"
                ));
            }
        } else if lossy {
            if maxd > 4 {
                return Err(format!(
                    "ca nguon mat du lieu {refname}: lech max {maxd} > 4"
                ));
            }
        } else {
            // Co ref nhung khong co co -> so tung diem anh
            if maxd > 0 {
                return Err(format!(
                    "ca chinh xac {refname}: lech max {maxd} (over2 {over2})"
                ));
            }
        }
        return Ok(());
    }
    // Khong co ref: phai khop sha256 diem anh truoc khi nen.
    let exp_sha = eo
        .get("sha256")
        .and_then(Value::as_str)
        .ok_or_else(|| "out anh thieu sha256".to_string())?;
    let got = sha_hex(actual.data());
    if got != exp_sha {
        return Err(format!(
            "sha256: {} != {} ({}x{})",
            got,
            exp_sha,
            actual.width(),
            actual.height()
        ));
    }
    Ok(())
}

fn compare_out(out: Out, expected: &Value, target: &Path) -> Result<(), String> {
    if let Some(im) = out.image {
        return compare_image(&im, out.format, expected, target);
    }
    if let Some(b) = out.bytes {
        let eo = expected
            .as_object()
            .ok_or_else(|| "out bytes khong phai object".to_string())?;
        let exp_len = eo
            .get("len")
            .and_then(Value::as_u64)
            .ok_or_else(|| "out bytes thieu len".to_string())?;
        let exp_sha = eo
            .get("sha256")
            .and_then(Value::as_str)
            .ok_or_else(|| "out bytes thieu sha256".to_string())?;
        if b.len() as u64 != exp_len {
            return Err(format!("len: {} != {}", b.len(), exp_len));
        }
        let got = sha_hex(&b);
        if got != exp_sha {
            return Err(format!("sha256 bytes: {got} != {exp_sha}"));
        }
        return Ok(());
    }
    if let Some(j) = out.json {
        if !strict_eq(&j, expected) {
            return Err(format!("json: {} != {}", short(&j), short(expected)));
        }
        return Ok(());
    }
    Err("out rong".into())
}

// ------------------------------------------------------------ dispatch
fn eval_case(
    fn_name: &str,
    args: &[Value],
    pv: &mut Previews,
    paths: &PreviewPaths,
) -> Result<Out, PreviewError> {
    match fn_name {
        "preview.prepare_image" => {
            let p = arg_str(args, 0).map_err(PreviewError::Invalid)?;
            let fit = arg_str(args, 1).map_err(PreviewError::Invalid)?;
            let rot = arg_i32(args, 2).map_err(PreviewError::Invalid)?;
            let w = arg_u32(args, 3).map_err(PreviewError::Invalid)?;
            let h = arg_u32(args, 4).map_err(PreviewError::Invalid)?;
            let im = prepare_image_file(Path::new(p), fit, rot, w, h)?;
            Ok(Out::img(im, None))
        }
        "preview.fit_image" => {
            let p = arg_str(args, 0).map_err(PreviewError::Invalid)?;
            let fit = arg_str(args, 1).map_err(PreviewError::Invalid)?;
            let bg = parse_bg(arg(args, 2).map_err(PreviewError::Invalid)?)
                .map_err(PreviewError::Invalid)?;
            let im = fit_image_file(Path::new(p), fit, bg)?;
            Ok(Out::img(im, None))
        }
        "preview.image_to_le565" => {
            let p = arg_str(args, 0).map_err(PreviewError::Invalid)?;
            let im = load_plain(Path::new(p))?;
            Ok(Out::bytes(image_to_le565(&im)))
        }
        "preview.render_lcd_text" => {
            let text = arg_str(args, 0).map_err(PreviewError::Invalid)?;
            let size = arg_f64(args, 1).map_err(PreviewError::Invalid)?;
            let fg = parse_bg(arg(args, 2).map_err(PreviewError::Invalid)?)
                .map_err(PreviewError::Invalid)?;
            let bg = parse_bg(arg(args, 3).map_err(PreviewError::Invalid)?)
                .map_err(PreviewError::Invalid)?;
            let im = render_lcd_text(pv, paths, text, size, fg, bg)?;
            Ok(Out::img(im, None))
        }
        "preview.vga_paint" => {
            let n = arg_i32(args, 0).map_err(PreviewError::Invalid)?;
            let style = arg_opt_str(args, 1).map_err(PreviewError::Invalid)?;
            let p = paths.assets_dir.join("vga_lcd").join(format!("faith{n}.png"));
            let im = load_plain(&p)?;
            let g = im.convert(Mode::L);
            let mut data = g.clone().into_data();
            for v in data.iter_mut() {
                *v = 255 - *v;
            }
            let mask = Image::from_raw(Mode::L, g.width(), g.height(), data)
                .map_err(|e| PreviewError::Invalid(e.to_string()))?;
            let out = paint(&mask, style)?;
            Ok(Out::img(out, None))
        }
        "preview.vga_mode_thumb" => {
            let mode = arg_i32(args, 0).map_err(PreviewError::Invalid)?;
            let style = arg_opt_str(args, 1).map_err(PreviewError::Invalid)?;
            let im = pv.vga_mode_thumb(paths, mode, style)?;
            Ok(Out::img(im, None))
        }
        "preview.vga_rainbow_text" => {
            let text = arg_str(args, 0).map_err(PreviewError::Invalid)?;
            let size = arg_f64(args, 1).map_err(PreviewError::Invalid)?;
            let phase = arg_f64(args, 2).map_err(PreviewError::Invalid)?;
            let rgb = render_lcd_text(pv, paths, text, size, [255, 255, 255], [0, 0, 0])?;
            let m = rgb.convert(Mode::L);
            let out = rainbow_text(&m, phase)?;
            Ok(Out::img(out, None))
        }
        "preview.ui_placeholder" => {
            let kind = arg_str(args, 0).map_err(PreviewError::Invalid)?;
            let idx = arg_i64(args, 1).map_err(PreviewError::Invalid)?;
            let w = arg_u32(args, 2).map_err(PreviewError::Invalid)?;
            let h = arg_u32(args, 3).map_err(PreviewError::Invalid)?;
            let im = pv.placeholder(paths, kind, idx, w, h)?;
            Ok(Out::img(im, None))
        }
        "preview.ui_hw_background_hd" => {
            let theme = arg_i32(args, 0).map_err(PreviewError::Invalid)?;
            let im = pv.hw_background_hd(paths, theme)?;
            Ok(Out::img(im, None))
        }
        "preview.ui_hw_theme_thumb" => {
            let theme = arg_i32(args, 0).map_err(PreviewError::Invalid)?;
            let w = arg_u32(args, 1).map_err(PreviewError::Invalid)?;
            let h = arg_u32(args, 2).map_err(PreviewError::Invalid)?;
            let im = pv.hw_theme_thumb(paths, theme, w, h)?;
            Ok(Out::img(im, None))
        }
        "preview.ui_draw_stats" => {
            let theme = arg_i32(args, 0).map_err(PreviewError::Invalid)?;
            let rows = parse_rows(arg(args, 1).map_err(PreviewError::Invalid)?)
                .map_err(PreviewError::Invalid)?;
            let base = pv.hw_background_hd(paths, theme)?;
            let im = pv.draw_stats(paths, &base, &rows, theme)?;
            Ok(Out::img(im, None))
        }
        "preview.ui_render_demo" => {
            let theme = arg_i32(args, 0).map_err(PreviewError::Invalid)?;
            let rows = parse_rows(arg(args, 1).map_err(PreviewError::Invalid)?)
                .map_err(PreviewError::Invalid)?;
            let w = arg_u32(args, 2).map_err(PreviewError::Invalid)?;
            let h = arg_u32(args, 3).map_err(PreviewError::Invalid)?;
            let im = pv.render_demo(paths, theme, &rows, w, h)?;
            Ok(Out::img(im, None))
        }
        "preview.ui_get_thumb" => {
            let kind = arg_str(args, 0).map_err(PreviewError::Invalid)?;
            let idx = arg_i64(args, 1).map_err(PreviewError::Invalid)?;
            let w = arg_u32(args, 2).map_err(PreviewError::Invalid)?;
            let h = arg_u32(args, 3).map_err(PreviewError::Invalid)?;
            let im = pv.get_thumb(paths, kind, idx, w, h)?;
            Ok(Out::img(im, None))
        }
        "preview.ui_save_thumb" => {
            let kind = arg_str(args, 0).map_err(PreviewError::Invalid)?;
            let idx = arg_i64(args, 1).map_err(PreviewError::Invalid)?;
            let p = arg_str(args, 2).map_err(PreviewError::Invalid)?;
            let src = load_plain(Path::new(p))?;
            pv.save_thumb(paths, kind, idx, &src)?;
            let f = paths.thumbs_dir.join(format!("{kind}_{idx}.png"));
            let saved = load_plain(&f)?;
            Ok(Out::img(saved, None))
        }
        "preview.ui_used_slots" => {
            let v = pv.used_slots(paths)?;
            Ok(Out::json(Value::Array(
                v.into_iter().map(|x| Value::from(x)).collect(),
            )))
        }
        "preview.ui_has_custom" => {
            let kind = arg_str(args, 0).map_err(PreviewError::Invalid)?;
            let idx = arg_i64(args, 1).map_err(PreviewError::Invalid)?;
            Ok(Out::json(Value::Bool(pv.has_custom(paths, kind, idx))))
        }
        "preview.render_mb_thumb" => {
            let kind = arg_str(args, 0).map_err(PreviewError::Invalid)?;
            let idx = arg_i64(args, 1).map_err(PreviewError::Invalid)?;
            let r = pv.render_mb_thumb(paths, kind, idx)?;
            Ok(Out::rendered(r))
        }
        "preview.render_mb_lcd" => {
            let mode = arg_opt_i32(args, 0).map_err(PreviewError::Invalid)?;
            let idx = arg_opt_i32(args, 1).map_err(PreviewError::Invalid)?;
            let theme = arg_opt_i32(args, 2).map_err(PreviewError::Invalid)?;
            let draft = parse_draft(arg(args, 3).map_err(PreviewError::Invalid)?)
                .map_err(PreviewError::Invalid)?;
            let rows = parse_rows(arg(args, 4).map_err(PreviewError::Invalid)?)
                .map_err(PreviewError::Invalid)?;
            let cpu = arg_opt_f64(args, 5).map_err(PreviewError::Invalid)?;
            let ram = arg_opt_f64(args, 6).map_err(PreviewError::Invalid)?;
            let elapsed = arg_f64(args, 7).map_err(PreviewError::Invalid)?;
            let input = MbLcdInput {
                draft: &draft,
                rows: &rows,
                cpu_temp: cpu,
                ram_temp: ram,
                elapsed,
                mode,
                idx,
                theme,
            };
            let r = pv.render_mb_lcd(paths, &input)?;
            Ok(Out::rendered(r))
        }
        "preview.render_mb_image_preview" => {
            let p = arg_str(args, 0).map_err(PreviewError::Invalid)?;
            let fit = arg_str(args, 1).map_err(PreviewError::Invalid)?;
            let rot = arg_i32(args, 2).map_err(PreviewError::Invalid)?;
            let r = pv.render_mb_image_preview(paths, p, fit, rot)?;
            Ok(Out::rendered(r))
        }
        "preview.render_vga_thumb" => {
            let mode = arg_i32(args, 0).map_err(PreviewError::Invalid)?;
            let r = pv.render_vga_thumb(paths, mode)?;
            Ok(Out::rendered(r))
        }
        "preview.render_vga_lcd" => {
            let mode = arg_opt_i32(args, 0).map_err(PreviewError::Invalid)?;
            let gpu_v = arg(args, 1).map_err(PreviewError::Invalid)?;
            let gpu = GpuCfg::from_json(gpu_v);
            let sample = parse_sample(arg(args, 2).map_err(PreviewError::Invalid)?)
                .map_err(PreviewError::Invalid)?;
            let on = arg_bool(args, 3).map_err(PreviewError::Invalid)?;
            let ov = arg_opt_str(args, 4).map_err(PreviewError::Invalid)?;
            let elapsed = arg_f64(args, 5).map_err(PreviewError::Invalid)?;
            let input = VgaLcdInput {
                gpu: &gpu,
                gpu_sample: &sample,
                vga_lcd_on: on,
                draft_override: ov,
                elapsed,
                mode,
            };
            let r = pv.render_vga_lcd(paths, &input)?;
            Ok(Out::rendered(r))
        }
        "preview.render_vga_hero" => {
            let view = arg_str(args, 0).map_err(PreviewError::Invalid)?;
            let sel = arg_str(args, 1).map_err(PreviewError::Invalid)?;
            let width = arg_i32(args, 2).map_err(PreviewError::Invalid)?;
            let r = pv.render_vga_hero(paths, view, sel, width)?;
            Ok(Out::rendered(r))
        }
        "preview.gif_frames" => {
            let kind = arg_str(args, 0).map_err(PreviewError::Invalid)?;
            let keyarg = arg(args, 1).map_err(PreviewError::Invalid)?;
            let p = arg_str(args, 2).map_err(PreviewError::Invalid)?;
            let w = arg_u32(args, 3).map_err(PreviewError::Invalid)?;
            let h = arg_u32(args, 4).map_err(PreviewError::Invalid)?;
            let fit = arg_str(args, 5).map_err(PreviewError::Invalid)?;
            let maxf = arg_u32(args, 6).map_err(PreviewError::Invalid)? as usize;
            let key = match kind {
                "custom" => GifKey::Custom(
                    keyarg
                        .as_str()
                        .ok_or_else(|| PreviewError::Invalid("key custom khong phai chuoi".into()))?
                        .to_string(),
                ),
                "mb_anim" => GifKey::MbAnim(
                    val_i64(keyarg).map_err(PreviewError::Invalid)?,
                ),
                "vga_pet" => GifKey::VgaPet,
                "vga_gif" => GifKey::VgaGif(
                    p.to_string(),
                    fit.to_string(),
                ),
                _ => GifKey::Custom(format!("{kind}:{keyarg}")),
            };
            let size = if w == 0 || h == 0 {
                None
            } else {
                Some((w, h))
            };
            let frames = pv.gif_frames(paths, key, p, size, fit, maxf)?;
            let arr: Vec<Value> = frames
                .iter()
                .map(|f| {
                    serde_json::json!({
                        "mode": f.mode().name(),
                        "w": f.width(),
                        "h": f.height(),
                        "sha256": sha_hex(f.data()),
                    })
                })
                .collect();
            Ok(Out::json(serde_json::json!({"frames": arr})))
        }
        other => Err(PreviewError::Invalid(format!("fn khong ho tro: {other}"))),
    }
}

fn expected_error_name(e: &PreviewError) -> &'static str {
    e.kind()
}

#[test]
fn parity_preview() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.join("../..");
    let root = root
        .canonicalize()
        .unwrap_or_else(|_| manifest.join("../.."));
    let target = root.join("rust/target/parity-preview");
    if !target.join("src/rgb_land.png").exists() || !target.join("fonts/segoeuib.ttf").exists() {
        panic!(
            "Chua co mau preview. Hay chay truoc: python3 parity/record_preview.py --seed 1 --out parity/preview.jsonl (tao {} va anh tham chieu)",
            target.display()
        );
    }
    env::set_current_dir(&root).expect("doi thu muc ve goc project");
    let paths = PreviewPaths::new(
        root.join("assets"),
        target.join("appdata/RogLcdStudio/thumbs"),
        vec![target.join("fonts")],
    );
    // Ban goc: _appdir() tao thu muc, lam sach truoc khi chay lai chuoi ca.
    let thumbs = paths.thumbs_dir.clone();
    let _ = fs::remove_dir_all(&thumbs);
    let _ = fs::create_dir_all(&thumbs);

    let path = match env::var("ASTRYX_PARITY_PREVIEW") {
        Ok(s) if !s.is_empty() => PathBuf::from(s),
        _ => root.join("parity/preview.jsonl"),
    };
    let content = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("khong doc duoc {}: {e}", path.display()));
    let mut pv = Previews::new();
    let mut total = 0usize;
    let mut failures: Vec<String> = Vec::new();
    let mut counts: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for (lineno, line) in content.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let obj: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                failures.push(format!("dong {}: JSON loi: {e}", lineno + 1));
                continue;
            }
        };
        let fn_name = obj.get("fn").and_then(Value::as_str).unwrap_or("");
        let args = obj
            .get("args")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let entry = counts.entry(fn_name.to_string()).or_insert((0, 0));
        entry.0 += 1;
        total += 1;
        let expected_err = obj.get("err").and_then(Value::as_str);
        let res = eval_case(fn_name, &args, &mut pv, &paths);
        match (res, expected_err, obj.get("out")) {
            (Err(e), Some(want), _) => {
                let got = expected_error_name(&e);
                if got != want {
                    failures.push(format!(
                        "dong {} {}: loi {got} != {want} ({e})",
                        lineno + 1,
                        fn_name
                    ));
                }
            }
            (Err(e), None, _) => {
                failures.push(format!("dong {} {}: Rust bao loi {e}", lineno + 1, fn_name));
            }
            (Ok(out), Some(want), _) => {
                failures.push(format!(
                    "dong {} {}: Rust khong loi, Python bao {want}",
                    lineno + 1,
                    fn_name
                ));
                let _ = out;
            }
            (Ok(out), None, Some(expected)) => {
                if fn_name == "preview.ui_save_thumb" {
                    if let (Some(kind), Some(idx)) = (
                        args.first().and_then(Value::as_str),
                        args.get(1).and_then(Value::as_i64),
                    ) {
                        let want_file = format!("{kind}_{idx}.png");
                        if expected.get("file").and_then(Value::as_str) != Some(want_file.as_str()) {
                            failures.push(format!(
                                "dong {} {}: out.file khong khop",
                                lineno + 1,
                                fn_name
                            ));
                        }
                    }
                }
                match compare_out(out, expected, &target) {
                    Ok(()) => entry.1 += 1,
                    Err(msg) => failures.push(format!(
                        "dong {} {}: {msg} | args={}",
                        lineno + 1,
                        fn_name,
                        short(&Value::Array(args.clone()))
                    )),
                }
            }
            (Ok(_), None, None) => {
                failures.push(format!("dong {} {}: mau thieu out", lineno + 1, fn_name));
            }
        }
    }
    if !failures.is_empty() {
        let shown: Vec<String> = failures.iter().take(40).cloned().collect();
        panic!(
            "parity_preview: {}/{} ca hong. Vi du:\n{}\n{}",
            failures.len(),
            total,
            shown.join("\n"),
            if failures.len() > shown.len() {
                format!("... va {} loi nua", failures.len() - shown.len())
            } else {
                String::new()
            }
        );
    }
    if total < 300 {
        panic!("parity_preview: chi co {total} ca (< 300)");
    }
    // Bao cao so ca moi loai
    let mut report = String::new();
    for (k, (n, ok)) in &counts {
        report.push_str(&format!("{k}: {ok}/{n}\n"));
    }
    println!("parity_preview: {} ca khop\n{}", total, report);
}

