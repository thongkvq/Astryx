//! Test may chu HTTP voi bo ve xem truoc that:
//! - parity voi `parity/http_previews.jsonl` (ghi bang `parity/record_http_previews.py`);
//! - nhap doi thi anh doi ngay;
//! - 8 luong xin anh cung luc trong khi vong cam bien ghi so lieu.

use astryx::api::Backend;
use astryx::backend::previews::{apply_preview_state, BackendPreviews, SampleSource};
use astryx::backend::{Controller, ControllerOptions};
use astryx::http::{HttpConfig, HttpServer};
use astryx_render::pil::{self, Color, Image, Mode};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

struct HttpResp {
    status: u16,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn raw_http(port: u16, method: &str, path: &str) -> HttpResp {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("ket noi 127.0.0.1");
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).expect("gui request");
    stream.flush().ok();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).expect("doc response");
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("phan tach header/body HTTP");
    let head = String::from_utf8_lossy(&raw[..split]);
    let body = raw[split + 4..].to_vec();
    let mut lines = head.lines();
    let status_line = lines.next().expect("status line");
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .expect("status code")
        .parse()
        .expect("parse status");
    let mut headers = HashMap::new();
    for ln in lines {
        if let Some((k, v)) = ln.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    HttpResp {
        status,
        headers,
        body,
    }
}

static DIR_SEQ: AtomicUsize = AtomicUsize::new(1);

fn temp_base(tag: &str) -> PathBuf {
    let base = repo_root()
        .join("rust")
        .join("target")
        .join("parity-http-previews-tmp");
    let _ = fs::create_dir_all(&base);
    let p = base.join(format!(
        "{tag}_{}_{}",
        std::process::id(),
        DIR_SEQ.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&p);
    let _ = fs::create_dir_all(&p);
    p
}

fn sample_controller(
    data_dir: &Path,
    legacy_config: Option<PathBuf>,
) -> (Arc<Controller>, Arc<SampleSource>) {
    let source = Arc::new(SampleSource::new());
    let mut opts = ControllerOptions::new(repo_root(), data_dir);
    opts.legacy_config = legacy_config;
    opts.log_file = None;
    opts.version = "1.2.3".to_string();
    let ctrl = Controller::with_parts(opts, source.clone(), json!({}), json!({}))
        .expect("tao controller mau");
    apply_preview_state(&ctrl, &source, &astryx::backend::previews::sample_state());
    (ctrl, source)
}

fn compare_pixels(actual: &Image, expected: &Image, text: bool, lossy: bool) -> Result<(), String> {
    if actual.mode() != expected.mode() {
        return Err(format!(
            "mode: {} != {}",
            actual.mode().name(),
            expected.mode().name()
        ));
    }
    if actual.width() != expected.width() || actual.height() != expected.height() {
        return Err(format!(
            "kich thuoc: {}x{} != {}x{}",
            actual.width(),
            actual.height(),
            expected.width(),
            expected.height()
        ));
    }
    let ch = actual.channels();
    let ad = actual.data();
    let ed = expected.data();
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
                "ca chu: lech max {maxd} > 32 ({over2} diem >2 / {pixels})"
            ));
        }
        if over2 * 100 > pixels {
            return Err(format!(
                "ca chu: {over2}/{pixels} diem lech >2 (> 1%), max {maxd}"
            ));
        }
    } else if lossy {
        if maxd > 4 {
            return Err(format!("ca mat du lieu: lech max {maxd} > 4"));
        }
    } else if maxd > 0 {
        return Err(format!("ca chinh xac: lech max {maxd}"));
    }
    Ok(())
}

fn compare_response(
    case: &Value,
    resp: &HttpResp,
    target: &Path,
) -> Result<(), String> {
    let out = case
        .get("out")
        .and_then(Value::as_object)
        .ok_or_else(|| "thieu out".to_string())?;
    let want_status = out
        .get("status")
        .and_then(Value::as_u64)
        .ok_or_else(|| "thieu status".to_string())?;
    if resp.status as u64 != want_status {
        return Err(format!(
            "status: {} != {} (body {})",
            resp.status,
            want_status,
            String::from_utf8_lossy(&resp.body)
        ));
    }
    for name in ["content-type", "cache-control"] {
        let want = out
            .get("headers")
            .and_then(|h| h.get(name))
            .and_then(Value::as_str);
        let got = resp.headers.get(name).map(String::as_str);
        if got != want {
            return Err(format!("header {name}: {got:?} != {want:?}"));
        }
    }
    // Content-Length phai bang do dai body thuc (ca ban goc lam vay).
    let cl = resp
        .headers
        .get("content-length")
        .and_then(|s| s.parse::<usize>().ok());
    if cl != Some(resp.body.len()) {
        return Err(format!(
            "content-length {:?} != {}",
            cl,
            resp.body.len()
        ));
    }

    if let Some(img_exp) = out.get("image") {
        let fmt = img_exp
            .get("fmt")
            .and_then(Value::as_str)
            .ok_or_else(|| "thieu image.fmt".to_string())?;
        match fmt {
            "jpeg" => {
                if resp.body.len() < 2 || resp.body[0] != 0xFF || resp.body[1] != 0xD8 {
                    return Err("body jpeg khong co magic".into());
                }
            }
            "png" => {
                if resp.body.len() < 8
                    || resp.body[..8] != [137, 80, 78, 71, 13, 10, 26, 10]
                {
                    return Err("body png khong co magic".into());
                }
            }
            other => return Err(format!("fmt la: {other}")),
        }
        let actual = pil::io::decode(&resp.body)
            .map_err(|e| format!("giai anh HTTP loi: {e}"))?;
        let exp_mode = img_exp
            .get("mode")
            .and_then(Value::as_str)
            .ok_or_else(|| "thieu image.mode".to_string())?;
        if actual.mode().name() != exp_mode {
            return Err(format!(
                "mode anh: {} != {exp_mode}",
                actual.mode().name()
            ));
        }
        let ew = img_exp
            .get("w")
            .and_then(Value::as_u64)
            .ok_or_else(|| "thieu image.w".to_string())?;
        let eh = img_exp
            .get("h")
            .and_then(Value::as_u64)
            .ok_or_else(|| "thieu image.h".to_string())?;
        if actual.width() as u64 != ew || actual.height() as u64 != eh {
            return Err(format!(
                "kich thuoc anh: {}x{} != {ew}x{eh}",
                actual.width(),
                actual.height()
            ));
        }
        let ref_name = img_exp
            .get("ref")
            .and_then(Value::as_str)
            .ok_or_else(|| "thieu image.ref".to_string())?;
        let ref_path = target.join(ref_name);
        let ref_bytes = fs::read(&ref_path)
            .map_err(|e| format!("doc anh tham chieu {}: {e}", ref_path.display()))?;
        let expected = pil::io::decode(&ref_bytes)
            .map_err(|e| format!("giai anh tham chieu {}: {e}", ref_path.display()))?;
        let text = img_exp.get("text").and_then(Value::as_bool).unwrap_or(false);
        let lossy = img_exp.get("lossy").and_then(Value::as_bool).unwrap_or(false);
        compare_pixels(&actual, &expected, text, lossy)?;
    } else if out.get("body_exact").and_then(Value::as_bool) == Some(true) {
        let want_body = out
            .get("body")
            .and_then(Value::as_str)
            .ok_or_else(|| "thieu body".to_string())?;
        if resp.body != want_body.as_bytes() {
            return Err(format!(
                "body: {:?} != {:?}",
                String::from_utf8_lossy(&resp.body),
                want_body
            ));
        }
    }
    Ok(())
}

#[test]
fn parity_http_previews_matches_python() {
    let root = repo_root();
    let target = root.join("rust/target/parity-http-previews");
    if !target.join("fonts/segoeuib.ttf").is_file()
        || !target.join("appdata/RogLcdStudio/thumbs").is_dir()
    {
        panic!(
            "Chua co mau HTTP previews. Hay chay truoc: python3 parity/record_http_previews.py --seed 1 --out parity/http_previews.jsonl (tao {})",
            target.display()
        );
    }
    env::set_current_dir(&root).expect("doi thu muc ve goc project");
    let data_dir = target.join("rustdata");
    let _ = fs::remove_dir_all(&data_dir);
    let (ctrl, source) = sample_controller(
        &data_dir,
        Some(target.join("appdata/RogLcdStudio/config.json")),
    );
    let previews = Arc::new(BackendPreviews::with_font_dirs(
        ctrl.clone(),
        vec![target.join("fonts")],
    ));
    let srv = HttpServer::start(HttpConfig {
        web_dir: root.join("web"),
        asset_dir: root.join("assets"),
        previews,
        serve_rpc: None,
        workers: 8,
    })
    .expect("khoi chay HTTP");

    let path = match env::var("ASTRYX_PARITY_HTTP_PREVIEWS") {
        Ok(s) if !s.is_empty() => PathBuf::from(s),
        _ => root.join("parity/http_previews.jsonl"),
    };
    let content = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("khong doc duoc {}: {e}", path.display()));
    let mut total = 0usize;
    let mut failures: Vec<String> = Vec::new();
    for (lineno, line) in content.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let case: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                failures.push(format!("dong {}: JSON loi: {e}", lineno + 1));
                continue;
            }
        };
        let args = case
            .get("args")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let req_path = match args.first().and_then(Value::as_str) {
            Some(s) => s.to_string(),
            None => {
                failures.push(format!("dong {}: thieu duong dan", lineno + 1));
                continue;
            }
        };
        let state = args.get(1).cloned().unwrap_or(Value::Null);
        total += 1;
        apply_preview_state(&ctrl, &source, &state);
        let resp = raw_http(srv.port(), "GET", &req_path);
        if let Err(msg) = compare_response(&case, &resp, &target) {
            failures.push(format!("dong {} {req_path}: {msg}", lineno + 1));
        }
    }
    if !failures.is_empty() {
        let shown: Vec<String> = failures.iter().take(40).cloned().collect();
        panic!(
            "parity_http_previews: {}/{} ca hong. Vi du:\n{}\n{}",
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
    if total < 80 {
        panic!("parity_http_previews: chi co {total} ca (< 80)");
    }
    println!("parity_http_previews: {total} ca khop");
}

#[test]
fn draft_changes_show_immediately_in_next_preview() {
    let base = temp_base("draft");
    let (ctrl, source) = sample_controller(&base.join("Astryx-rs"), None);
    let previews = Arc::new(BackendPreviews::new(ctrl.clone()));
    let srv = HttpServer::start(HttpConfig {
        web_dir: repo_root().join("web"),
        asset_dir: repo_root().join("assets"),
        previews,
        serve_rpc: None,
        workers: 4,
    })
    .expect("khoi chay HTTP");

    // Man main: draft chua luu (mb_lcd_set_draft) hien ngay.
    let r0 = raw_http(srv.port(), "GET", "/api/preview/mb_lcd");
    assert_eq!(r0.status, 200);
    let _ = ctrl.call("mb_lcd_set_draft", &[json!({"mode": 0})]);
    let r_off = raw_http(srv.port(), "GET", "/api/preview/mb_lcd");
    assert_eq!(r_off.status, 200);
    assert_ne!(r0.body, r_off.body, "draft mode=0 phai doi anh ngay");
    let _ = ctrl.call("mb_lcd_set_draft", &[json!({"mode": 4, "theme": 0})]);
    let r_hw0 = raw_http(srv.port(), "GET", "/api/preview/mb_lcd");
    assert_eq!(r_hw0.status, 200);
    assert_eq!(r_hw0.body, r0.body, "quay lai mode=4 theme=0 phai ra anh cu");
    let _ = ctrl.call("mb_lcd_set_draft", &[json!({"theme": 2})]);
    let r_hw2 = raw_http(srv.port(), "GET", "/api/preview/mb_lcd");
    assert_eq!(r_hw2.status, 200);
    assert_ne!(r_hw2.body, r_hw0.body, "draft theme=2 phai doi anh ngay");

    // Man VGA: vga_lcd_save (nhap chua ap dung) hien ngay.
    apply_preview_state(&ctrl, &source, &astryx::backend::previews::sample_state());
    let v0 = raw_http(srv.port(), "GET", "/api/preview/vga_lcd");
    assert_eq!(v0.status, 200);
    let saved = ctrl
        .call(
            "vga_lcd_save",
            &[json!({"lcd_mode": 4, "text": "ROG", "override": "text"})],
        )
        .expect("vga_lcd_save");
    assert_eq!(saved.get("ok").and_then(Value::as_bool), Some(true));
    let v1 = raw_http(srv.port(), "GET", "/api/preview/vga_lcd");
    assert_eq!(v1.status, 200);
    assert_ne!(v0.body, v1.body, "vga_lcd_save phai doi anh ngay");
    let _ = fs::remove_dir_all(&base);
    drop(srv);
}

#[test]
fn eight_parallel_preview_requests_finish_while_sensor_loop_writes() {
    let base = temp_base("threads");
    let (ctrl, _source) = sample_controller(&base.join("Astryx-rs"), None);
    let previews = Arc::new(BackendPreviews::new(ctrl.clone()));
    let srv = HttpServer::start(HttpConfig {
        web_dir: repo_root().join("web"),
        asset_dir: repo_root().join("assets"),
        previews,
        serve_rpc: None,
        workers: 8,
    })
    .expect("khoi chay HTTP");
    let port = srv.port();

    let stop = Arc::new(AtomicBool::new(false));
    let stop_w = Arc::clone(&stop);
    let ctrl_w = Arc::clone(&ctrl);
    let writer = thread::spawn(move || {
        let mut i = 0i64;
        while !stop_w.load(Ordering::Relaxed) {
            ctrl_w.tick_sensors();
            let _ = ctrl_w.call("mb_lcd_set_draft", &[json!({"theme": i % 4})]);
            i += 1;
            thread::sleep(Duration::from_millis(2));
        }
    });

    let paths = [
        "/api/preview/mb_lcd",
        "/api/preview/mb_lcd?mode=4&theme=1",
        "/api/preview/vga_lcd",
        "/api/preview/vga_lcd?mode=0",
        "/api/thumb/mb/hw/0",
        "/api/thumb/mb/wall/0",
        "/api/thumb/vga/0",
        "/api/preview/mb_image?fit=cover&rotate=0",
    ];
    let barrier = Arc::new(Barrier::new(paths.len()));
    let (tx, rx) = mpsc::channel::<(usize, u16)>();
    let start = Instant::now();
    let mut handles = Vec::new();
    for (i, p) in paths.iter().enumerate() {
        let b = Arc::clone(&barrier);
        let tx = tx.clone();
        let p = *p;
        handles.push(thread::spawn(move || {
            b.wait();
            let r = raw_http(port, "GET", p);
            let _ = tx.send((i, r.status));
        }));
    }
    drop(tx);
    let mut ok = 0usize;
    for _ in 0..paths.len() {
        match rx.recv_timeout(Duration::from_secs(60)) {
            Ok((i, status)) => {
                assert_eq!(status, 200, "{} phai 200", paths[i]);
                ok += 1;
            }
            Err(_) => panic!("8 luong xin anh treo qua 60s"),
        }
    }
    assert_eq!(ok, paths.len());
    assert!(
        start.elapsed() < Duration::from_secs(60),
        "8 anh phai xong trong 60s"
    );
    stop.store(true, Ordering::Relaxed);
    for h in handles {
        let _ = h.join();
    }
    let _ = writer.join();
    let _ = fs::remove_dir_all(&base);
    drop(srv);
}

fn write_solid_png(path: &Path, rgb: [u8; 3]) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let im = Image::new(Mode::Rgb, 216, 384, Color::rgb(rgb[0], rgb[1], rgb[2]))
        .expect("tao anh mau");
    let png = pil::io::encode_png(&im).expect("ma hoa PNG");
    fs::write(path, png).expect("ghi PNG");
}

fn snapshot_tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        if let Ok(rd) = fs::read_dir(&d) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.is_file() {
                    let rel = p
                        .strip_prefix(dir)
                        .unwrap_or(&p)
                        .to_string_lossy()
                        .to_string();
                    out.push((rel, fs::read(&p).unwrap_or_default()));
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn center_rgb(body: &[u8]) -> (u8, u8, u8) {
    let im = pil::io::decode(body).expect("giai anh thumb");
    let (w, h) = im.size();
    let ch = im.channels();
    let d = im.data();
    let off = ((h / 2) as usize * w as usize + (w / 2) as usize) * ch;
    (d[off], d[off + 1], d[off + 2])
}

#[test]
fn user_thumbs_rust_dir_then_legacy_roglcdstudio_never_written() {
    let base = temp_base("dirs");
    let data_dir = base.join("Astryx-rs");
    let legacy_root = base.join("RogLcdStudio");
    let legacy_thumbs = legacy_root.join("thumbs");
    let rust_thumbs = data_dir.join("thumbs");
    let _ = fs::create_dir_all(&legacy_thumbs);
    // Tep chi co o RogLcdStudio (thu muc cu): ban Rust phai doc duoc.
    write_solid_png(&legacy_thumbs.join("slot_12.png"), [255, 0, 0]);
    let before = snapshot_tree(&legacy_root);

    let (ctrl, _source) = sample_controller(&data_dir, Some(legacy_root.join("config.json")));
    let previews = Arc::new(BackendPreviews::new(ctrl.clone()));
    let mut srv = HttpServer::start(HttpConfig {
        web_dir: repo_root().join("web"),
        asset_dir: repo_root().join("assets"),
        previews,
        serve_rpc: None,
        workers: 2,
    })
    .expect("khoi chay HTTP");
    let r = raw_http(srv.port(), "GET", "/api/thumb/mb/slot/12");
    assert_eq!(r.status, 200);
    assert_eq!(
        r.headers.get("content-type").map(String::as_str),
        Some("image/jpeg")
    );
    let (rr, gg, bb) = center_rgb(&r.body);
    assert!(rr > 200 && gg < 60 && bb < 60, "phai doc thumb tu RogLcdStudio: {rr},{gg},{bb}");
    let after = snapshot_tree(&legacy_root);
    assert_eq!(before, after, "khong duoc ghi vao RogLcdStudio");
    srv.stop();

    // Tep trong thu muc du lieu ban Rust phai duoc uu tien hon RogLcdStudio.
    write_solid_png(&rust_thumbs.join("slot_12.png"), [0, 0, 255]);
    let previews2 = Arc::new(BackendPreviews::new(ctrl.clone()));
    let srv2 = HttpServer::start(HttpConfig {
        web_dir: repo_root().join("web"),
        asset_dir: repo_root().join("assets"),
        previews: previews2,
        serve_rpc: None,
        workers: 2,
    })
    .expect("khoi chay HTTP 2");
    let r2 = raw_http(srv2.port(), "GET", "/api/thumb/mb/slot/12");
    assert_eq!(r2.status, 200);
    let (rr, gg, bb) = center_rgb(&r2.body);
    assert!(bb > 200 && rr < 60 && gg < 60, "thu muc Rust phai thang: {rr},{gg},{bb}");
    let after2 = snapshot_tree(&legacy_root);
    assert_eq!(before, after2, "khong duoc ghi vao RogLcdStudio");
    let _ = fs::remove_dir_all(&base);
}
