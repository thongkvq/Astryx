//! Duong dan, doc anh/GIF, video khung dau va transport hinh cho TURZX.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::util::*;
use crate::pil::core::Transpose;
use crate::pil::resample::Resample;
use crate::pil::{self, ops, Color, Image, Mode};

pub const DEFAULT_VIDEO_NAME: &str = "bg_rog.h264";
const MAX_MEDIA_BYTES: u64 = 256 * 1024 * 1024;
const MAX_MEDIA_FRAMES: usize = 120;

fn is_truthy_value(v: Option<&Value>) -> bool {
    match v {
        Some(x) => truthy(x),
        None => false,
    }
}

fn expand_user(s: &str) -> String {
    if s == "~" || s.starts_with("~/") {
        if let Ok(home) = std::env::var("HOME") {
            if s == "~" {
                return home;
            }
            return format!("{}/{}", home.trim_end_matches('/'), &s[2..]);
        }
    }
    s.to_string()
}

fn expand_vars(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'$' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                if let Some(end_rel) = s[i + 2..].find('}') {
                    let name = &s[i + 2..i + 2 + end_rel];
                    if !name.is_empty() {
                        if let Ok(v) = std::env::var(name) {
                            out.push_str(&v);
                            i = i + 2 + end_rel + 1;
                            continue;
                        }
                    }
                    out.push('$');
                    i += 1;
                    continue;
                }
            }
            let mut j = i + 1;
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                j += 1;
            }
            if j > i + 1 {
                let name = &s[i + 1..j];
                if let Ok(v) = std::env::var(name) {
                    out.push_str(&v);
                    i = j;
                    continue;
                }
            }
            out.push('$');
            i += 1;
            continue;
        }
        // %VAR% (kieu Windows; vo hai tren Linux vi hiem khi co dau %).
        if c == b'%' {
            if let Some(end_rel) = s[i + 1..].find('%') {
                let name = &s[i + 1..i + 1 + end_rel];
                if !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                {
                    if let Ok(v) = std::env::var(name) {
                        out.push_str(&v);
                        i = i + 1 + end_rel + 1;
                        continue;
                    }
                }
            }
        }
        // copy one UTF-8 char
        let ch = s[i..].chars().next().unwrap_or('\u{fffd}');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub fn normalize_lexical(p: &Path) -> PathBuf {
    use std::path::Component;
    let mut stack: Vec<Component> = Vec::new();
    for comp in p.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if let Some(Component::Normal(_)) = stack.last() {
                    stack.pop();
                } else if !matches!(stack.last(), Some(Component::RootDir)) {
                    stack.push(comp);
                }
            }
            other => stack.push(other),
        }
    }
    let mut out = PathBuf::new();
    for c in stack {
        out.push(c.as_os_str());
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}

/// `resolve_path` cua turzx_screen.
pub fn resolve_path(base_dir: &Path, value: Option<&Value>) -> Option<String> {
    let v = match value {
        Some(v) if is_truthy_value(Some(v)) => v,
        _ => return None,
    };
    let raw = match v {
        Value::String(s) => s.clone(),
        _ => return None,
    };
    let expanded = expand_vars(&expand_user(&raw));
    let p = PathBuf::from(&expanded);
    if p.is_absolute() {
        if p.is_file() {
            return Some(expanded);
        }
        return None;
    }
    let mut cands: Vec<PathBuf> = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        cands.push(normalize_lexical(&cwd.join(&expanded)));
    }
    cands.push(base_dir.join("turzx/assets").join(&expanded));
    cands.push(base_dir.join("assets").join(&expanded));
    cands.push(base_dir.join(&expanded));
    cands.push(base_dir.join("turzx").join(&expanded));
    for c in cands {
        if c.is_file() {
            return Some(c.to_string_lossy().into_owned());
        }
    }
    None
}

/// Media da nap: cac khung RGBA va thoi luong (ms).
pub struct Media {
    pub frames: Vec<Image>,
    pub durations: Vec<i64>,
}

fn is_gif(data: &[u8]) -> bool {
    data.len() >= 6 && (&data[0..6] == b"GIF87a" || &data[0..6] == b"GIF89a")
}

/// `_load_media` (khong cache).
pub fn load_media_data(path: &str) -> Option<Media> {
    let mut file = File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_MEDIA_BYTES {
        return None;
    }
    let mut data = Vec::new();
    file.by_ref().take(16).read_to_end(&mut data).ok()?;
    if !pil::io::is_supported_image(&data) {
        return None;
    }
    // Chan tep tang kich thuoc sau khi doc metadata.
    data.try_reserve_exact((meta.len() as usize).saturating_sub(data.len()))
        .ok()?;
    file.take(MAX_MEDIA_BYTES + 1 - data.len() as u64)
        .read_to_end(&mut data)
        .ok()?;
    if data.len() as u64 > MAX_MEDIA_BYTES {
        return None;
    }
    let frames = if is_gif(&data) {
        pil::io::decode_gif_limited(&data, MAX_MEDIA_FRAMES)
    } else if pil::io::is_apng(&data) {
        pil::io::decode_apng_limited(&data, MAX_MEDIA_FRAMES)
    } else if pil::io::is_animated_webp(&data) {
        pil::io::decode_webp_animated_limited(&data, MAX_MEDIA_FRAMES)
    } else {
        let im = pil::io::decode(&data).ok()?;
        return Some(Media {
            frames: vec![im.convert(Mode::Rgba)],
            durations: vec![100],
        });
    }
    .ok()?;
    let (frames, durations) = frames
        .into_iter()
        .map(|f| {
            let duration = if f.duration_ms == 0 {
                100
            } else {
                i64::from(f.duration_ms).max(20)
            };
            (f.image, duration)
        })
        .unzip();
    Some(Media { frames, durations })
}

/// `gif_frame_index`.
pub fn gif_frame_index(media: &Media, t: f64) -> Res<usize> {
    let n = media.frames.len();
    if n <= 1 {
        return Ok(0);
    }
    let durations: Vec<i64> = if media.durations.is_empty() {
        vec![100; n]
    } else {
        media.durations.clone()
    };
    let sum: i64 = durations.iter().sum();
    let total = if sum == 0 { 100 } else { sum };
    let m = if t > 0.0 { t } else { 0.0 };
    let ms = m * 1000.0;
    if !ms.is_finite() {
        return Err(err("gif t"));
    }
    let pos = (ms % total as f64).trunc() as i64;
    let mut acc = 0i64;
    for (i, d) in durations.iter().enumerate() {
        acc += *d;
        if pos < acc {
            return Ok(i);
        }
    }
    Ok(n - 1)
}

/// `_fit_rgba`.
pub fn fit_rgba(im: &Image, w: i32, h: i32, fit: &str) -> Res<Image> {
    let im = im.convert(Mode::Rgba);
    let w = w.max(1);
    let h = h.max(1);
    let fit = fit.to_lowercase();
    if fit == "stretch" {
        return im.resize(w as u32, h as u32, Resample::Lanczos);
    }
    if fit == "contain" {
        let mut out = Image::new(Mode::Rgba, w, h, Color::rgba(0, 0, 0, 0))?;
        let tmp = ops::contain(&im, w as u32, h as u32, Resample::Lanczos)?;
        let dx = (w as i64 - tmp.width() as i64).div_euclid(2);
        let dy = (h as i64 - tmp.height() as i64).div_euclid(2);
        out.alpha_composite(&tmp, (dx as i32, dy as i32))?;
        return Ok(out);
    }
    ops::fit(&im, w as u32, h as u32, Resample::Lanczos, 0.0, (0.5, 0.5))
}

/// Tim ffmpeg trong PATH (giong `shutil.which`).
pub fn find_ffmpeg() -> Option<String> {
    let path = std::env::var("PATH").unwrap_or_default();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for dir in path.split(':') {
            let d = if dir.is_empty() { "." } else { dir };
            let cand = Path::new(d).join("ffmpeg");
            if let Ok(md) = std::fs::metadata(&cand) {
                if md.is_file() && (md.permissions().mode() & 0o111) != 0 {
                    return Some(cand.to_string_lossy().into_owned());
                }
            }
        }
        None
    }
    #[cfg(not(unix))]
    {
        let exts = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
        let mut names = vec!["ffmpeg".to_string()];
        for e in exts.split(';') {
            if !e.is_empty() {
                names.push(format!("ffmpeg{}", e));
            }
        }
        for dir in path.split(';') {
            let d = if dir.is_empty() { "." } else { dir };
            for nm in &names {
                let cand = Path::new(d).join(nm);
                if let Ok(md) = std::fs::metadata(&cand) {
                    if md.is_file() {
                        return Some(cand.to_string_lossy().into_owned());
                    }
                }
            }
        }
        None
    }
}

/// `video_first_frame`: giai ma khung dau video H.264 bang ffmpeg (timeout 15 s).
pub fn video_first_frame(path: &str) -> Option<Image> {
    if !Path::new(path).is_file() {
        return None;
    }
    let ff = find_ffmpeg()?;
    let mut child = Command::new(&ff)
        .args([
            "-loglevel",
            "error",
            "-f",
            "h264",
            "-i",
            path,
            "-frames:v",
            "1",
            "-f",
            "image2pipe",
            "-vcodec",
            "png",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let start = Instant::now();
    let mut done = false;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => {
                done = true;
                break;
            }
            Ok(None) => {
                if start.elapsed() >= Duration::from_secs(15) {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => {
                let _ = child.kill();
                break;
            }
        }
    }
    let output = reader.join().unwrap_or_default();
    if !done || output.is_empty() {
        return None;
    }
    match pil::io::decode(&output) {
        Ok(im) => Some(im.convert(Mode::Rgba)),
        Err(_) => None,
    }
}

/// `transport_image`: xoay/dua anh ve 1280x720 de gui man.
pub fn transport_image_cow<'a>(
    img: &'a Image,
    rotate: i64,
) -> Res<std::borrow::Cow<'a, Image>> {
    let r = rotate.rem_euclid(360);
    let r = (r / 90) * 90;
    let rotated = match r {
        90 => Some(img.transpose(Transpose::Rotate270)),
        180 => Some(img.transpose(Transpose::Rotate180)),
        270 => Some(img.transpose(Transpose::Rotate90)),
        _ => None,
    };
    let cur = rotated.as_ref().unwrap_or(img);
    if cur.width() == 1280 && cur.height() == 720 {
        return Ok(match rotated {
            Some(out) => std::borrow::Cow::Owned(out),
            None => std::borrow::Cow::Borrowed(img),
        });
    }
    if cur.width() == 720 && cur.height() == 1280 {
        return Ok(std::borrow::Cow::Owned(cur.transpose(Transpose::Rotate90)));
    }
    let mut out = cur.clone();
    if out.width() < out.height() {
        out = out.transpose(Transpose::Rotate90);
    }
    Ok(std::borrow::Cow::Owned(ops::fit(
        &out,
        1280,
        720,
        Resample::Lanczos,
        0.0,
        (0.5, 0.5),
    )?))
}

/// Nhu `transport_image_cow` nhung luon tra anh rieng (tuong thich cu).
pub fn transport_image(img: &Image, rotate: i64) -> Res<Image> {
    Ok(transport_image_cow(img, rotate)?.into_owned())
}
