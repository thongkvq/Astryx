//! Kiem thu may chu HTTP: file tinh khop tung byte voi web/, chan path traversal,
//! 404 dung ban goc, PNG giu cho dung kich thuoc va /__rpc chi ton tai khi --serve.

use astryx::api::{Backend, MockBackend};
use astryx::http::{HttpConfig, HttpServer, PlaceholderPreviews, Previews};
use astryx::{initial_bg_rgba, is_allowed_local_url};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

struct HttpResp {
    status: u16,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn raw_http(port: u16, method: &str, path: &str, body: Option<&[u8]>) -> HttpResp {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("ket noi 127.0.0.1");
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n"
    );
    if let Some(b) = body {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", b.len()));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).unwrap();
    if let Some(b) = body {
        stream.write_all(b).unwrap();
    }
    stream.flush().unwrap();

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();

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

fn png_dimensions(data: &[u8]) -> (u32, u32) {
    assert!(data.len() >= 24, "PNG qua ngan");
    assert_eq!(&data[0..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    assert_eq!(&data[12..16], b"IHDR");
    let w = u32::from_be_bytes([data[16], data[17], data[18], data[19]]);
    let h = u32::from_be_bytes([data[20], data[21], data[22], data[23]]);
    (w, h)
}

#[test]
fn static_files_exact_bytes_and_headers() {
    let root = repo_root();
    let srv = HttpServer::start(HttpConfig {
        web_dir: root.join("web"),
        asset_dir: root.join("assets"),
        previews: Arc::new(PlaceholderPreviews::new()),
        serve_rpc: None,
        workers: 2,
    })
    .expect("khoi chay HTTP");

    let cases = [
        ("/", "web/index.html", "text/html; charset=utf-8", "no-cache"),
        (
            "/index.html",
            "web/index.html",
            "text/html; charset=utf-8",
            "no-cache",
        ),
        (
            "/styles.css",
            "web/styles.css",
            "text/css; charset=utf-8",
            "no-cache",
        ),
        (
            "/app.js",
            "web/app.js",
            "application/javascript; charset=utf-8",
            "no-cache",
        ),
        (
            "/assets/rig.json",
            "assets/rig.json",
            "application/json",
            "public, max-age=3600",
        ),
        (
            "/assets/app_icon.png",
            "assets/app_icon.png",
            "image/png",
            "public, max-age=3600",
        ),
    ];

    for (url, rel_file, want_ct, want_cc) in cases {
        let resp = raw_http(srv.port(), "GET", url, None);
        assert_eq!(resp.status, 200, "url {url}");
        assert_eq!(
            resp.headers.get("content-type").map(String::as_str),
            Some(want_ct),
            "content-type cua {url}"
        );
        assert_eq!(
            resp.headers.get("cache-control").map(String::as_str),
            Some(want_cc),
            "cache-control cua {url}"
        );
        let expected = fs::read(root.join(rel_file)).unwrap();
        assert_eq!(resp.body, expected, "noi dung {url} phai khop tung byte");
    }
}

#[test]
fn path_traversal_and_404_blocked() {
    let root = repo_root();
    let srv = HttpServer::start(HttpConfig {
        web_dir: root.join("web"),
        asset_dir: root.join("assets"),
        previews: Arc::new(PlaceholderPreviews::new()),
        serve_rpc: None,
        workers: 2,
    })
    .expect("khoi chay HTTP");

    let blocked = [
        "/assets/../web/app.js",
        "/assets/%2e%2e/web/app.js",
        "/assets/%2E%2E/astryx.py",
        "/assets/..%5cweb%5capp.js",
        "/assets/..\\web\\app.js",
        "/assets/gpu\\view_front.png",
        "/assets/gpu%5cview_front.png",
        "/assets/../../etc/passwd",
        "/khong-ton-tai",
        "/__bridge.js",
        "/__rpc",
    ];

    for url in blocked {
        let resp = raw_http(srv.port(), "GET", url, None);
        assert_eq!(resp.status, 404, "url {url} phai bi chan 404");
        assert_eq!(resp.body, b"Not Found", "body 404 cua {url}");
        assert_eq!(
            resp.headers.get("content-type").map(String::as_str),
            Some("text/plain")
        );
        assert_eq!(
            resp.headers.get("cache-control").map(String::as_str),
            Some("no-store")
        );
    }

    // POST /__rpc phai 501 khi khong co --serve (giong BaseHTTPRequestHandler cua Python)
    let rpc_resp = raw_http(
        srv.port(),
        "POST",
        "/__rpc",
        Some(br#"{"id":1,"method":"bootstrap","args":[]}"#),
    );
    assert_eq!(rpc_resp.status, 501);
}

#[test]
fn preview_endpoints_return_valid_png_with_original_dimensions() {
    let root = repo_root();
    let srv = HttpServer::start(HttpConfig {
        web_dir: root.join("web"),
        asset_dir: root.join("assets"),
        previews: Arc::new(PlaceholderPreviews::new()),
        serve_rpc: None,
        workers: 2,
    })
    .expect("khoi chay HTTP");

    let cases = [
        ("/api/thumb/mb/wall/0", 144, 256, "no-cache"),
        ("/api/thumb/mb/hw/2", 144, 256, "no-cache"),
        ("/api/thumb/vga/0", 320, 170, "public, max-age=3600"),
        ("/api/preview/mb_lcd?mode=4&idx=0&theme=0", 288, 512, "no-store"),
        ("/api/preview/mb_image?fit=cover&rotate=0", 288, 512, "no-store"),
        ("/api/preview/vga_lcd?mode=0", 320, 170, "no-store"),
        ("/api/preview/vga_hero?view=side&sel=none&w=860", 860, 573, "no-store"),
        ("/api/preview/vga_hero?view=front&sel=none&w=860", 860, 389, "no-store"),
        ("/api/preview/vga_hero?view=back&sel=none&w=860", 860, 386, "no-store"),
    ];

    for (url, w, h, want_cc) in cases {
        let resp = raw_http(srv.port(), "GET", url, None);
        assert_eq!(resp.status, 200, "url {url}");
        assert_eq!(
            resp.headers.get("content-type").map(String::as_str),
            Some("image/png"),
            "ctype {url}"
        );
        assert_eq!(
            resp.headers.get("cache-control").map(String::as_str),
            Some(want_cc),
            "cache {url}"
        );
        assert_eq!(png_dimensions(&resp.body), (w, h), "kich thuoc PNG {url}");
    }
}

#[test]
fn serve_mode_enables_rpc_and_bridge() {
    let root = repo_root();
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/ui.json");
    let backend: Arc<dyn Backend> = Arc::new(MockBackend::from_file(&fixture).unwrap());

    let srv = HttpServer::start(HttpConfig {
        web_dir: root.join("web"),
        asset_dir: root.join("assets"),
        previews: Arc::new(PlaceholderPreviews::new()),
        serve_rpc: Some(backend),
        workers: 2,
    })
    .expect("khoi chay HTTP --serve");

    // GET /__bridge.js hoat dong
    let bjs = raw_http(srv.port(), "GET", "/__bridge.js", None);
    assert_eq!(bjs.status, 200);
    assert!(String::from_utf8_lossy(&bjs.body).contains("/__rpc"));

    // GET / co nhung /__bridge.js
    let idx = raw_http(srv.port(), "GET", "/", None);
    assert_eq!(idx.status, 200);
    assert!(String::from_utf8_lossy(&idx.body).contains("/__bridge.js"));

    // POST /__rpc goi bootstrap thanh cong
    let body = json!({"id": 7, "method": "bootstrap", "args": []}).to_string();
    let r = raw_http(srv.port(), "POST", "/__rpc", Some(body.as_bytes()));
    assert_eq!(r.status, 200);
    let parsed: Value = serde_json::from_slice(&r.body).unwrap();
    assert_eq!(parsed["ok"], true);
    assert_eq!(parsed["value"]["app"]["name"], "Astryx");

    // Phuong thuc la -> ok: false + error.name
    let bad = json!({"id": 8, "method": "no_such_fn", "args": []}).to_string();
    let r2 = raw_http(srv.port(), "POST", "/__rpc", Some(bad.as_bytes()));
    assert_eq!(r2.status, 200);
    let parsed2: Value = serde_json::from_slice(&r2.body).unwrap();
    assert_eq!(parsed2["ok"], false);
    assert_eq!(parsed2["error"]["name"], "AttributeError");
}

#[test]
fn theme_background_and_local_url_guard() {
    assert_eq!(initial_bg_rgba("rog", "dark", "dark"), (0x0A, 0x0A, 0x0D, 0xFF));
    assert_eq!(initial_bg_rgba("rog", "light", "dark"), (0xF2, 0xF2, 0xF4, 0xFF));
    assert_eq!(initial_bg_rgba("glacial", "system", "light"), (0xEE, 0xF3, 0xF7, 0xFF));
    assert_eq!(initial_bg_rgba("astral", "dark", "light"), (0x0D, 0x0E, 0x11, 0xFF));
    assert_eq!(initial_bg_rgba("classic", "dark", "dark"), (0x11, 0x14, 0x1C, 0xFF));

    assert!(is_allowed_local_url("http://127.0.0.1:4567/", 4567));
    assert!(is_allowed_local_url("http://127.0.0.1:4567/index.html", 4567));
    assert!(!is_allowed_local_url("http://127.0.0.1:9999/", 4567));
    assert!(!is_allowed_local_url("http://127.0.0.1:45670/", 4567));
    assert!(!is_allowed_local_url("https://example.com/", 4567));
    assert!(!is_allowed_local_url("file:///etc/passwd", 4567));
}

struct RecordingPreviews {
    last: Mutex<String>,
}

impl RecordingPreviews {
    fn new() -> Self {
        Self {
            last: Mutex::new(String::new()),
        }
    }

    fn take(&self) -> String {
        self.last.lock().unwrap().clone()
    }
}

impl Previews for RecordingPreviews {
    fn mb_thumb(&self, kind: &str, idx: i64) -> Result<(Vec<u8>, &'static str), String> {
        let s = format!("mb_thumb:{kind}:{idx}");
        *self.last.lock().unwrap() = s.clone();
        Ok((s.into_bytes(), "image/jpeg"))
    }

    fn vga_thumb(&self, mode: i64) -> Result<(Vec<u8>, &'static str), String> {
        let s = format!("vga_thumb:{mode}");
        *self.last.lock().unwrap() = s.clone();
        Ok((s.into_bytes(), "image/png"))
    }

    fn mb_lcd(
        &self,
        mode: Option<i64>,
        idx: Option<i64>,
        theme: Option<i64>,
    ) -> Result<(Vec<u8>, &'static str), String> {
        let s = format!("mb_lcd:{mode:?}:{idx:?}:{theme:?}");
        *self.last.lock().unwrap() = s.clone();
        Ok((s.into_bytes(), "image/jpeg"))
    }

    fn mb_image(
        &self,
        path: &str,
        fit: &str,
        rotate: i64,
    ) -> Result<(Vec<u8>, &'static str), String> {
        let s = format!("mb_image:{path}:{fit}:{rotate}");
        *self.last.lock().unwrap() = s.clone();
        Ok((s.into_bytes(), "image/jpeg"))
    }

    fn vga_lcd(&self, mode: Option<i64>) -> Result<(Vec<u8>, &'static str), String> {
        let s = format!("vga_lcd:{mode:?}");
        *self.last.lock().unwrap() = s.clone();
        Ok((s.into_bytes(), "image/png"))
    }

    fn vga_hero(&self, view: &str, sel: &str, width: i64) -> Result<(Vec<u8>, &'static str), String> {
        let s = format!("vga_hero:{view}:{sel}:{width}");
        *self.last.lock().unwrap() = s.clone();
        Ok((s.into_bytes(), "image/png"))
    }
}

#[test]
fn query_empty_values_dropped_like_python_parse_qs() {
    let root = repo_root();
    let rec = Arc::new(RecordingPreviews::new());
    let srv = HttpServer::start(HttpConfig {
        web_dir: root.join("web"),
        asset_dir: root.join("assets"),
        previews: rec.clone(),
        serve_rpc: None,
        workers: 2,
    })
    .expect("khoi chay HTTP");

    // Gia tri rong phai bi bo -> roi ve mac dinh (view=side, sel=none, w=860)
    let r = raw_http(srv.port(), "GET", "/api/preview/vga_hero?view=&sel=&w=", None);
    assert_eq!(r.status, 200);
    assert_eq!(rec.take(), "vga_hero:side:none:860");

    // fit=&fit=contain -> bo gia tri rong dau, giu "contain"
    let r2 = raw_http(
        srv.port(),
        "GET",
        "/api/preview/mb_image?path=&fit=&fit=contain&rotate=",
        None,
    );
    assert_eq!(r2.status, 200);
    assert_eq!(rec.take(), "mb_image::contain:0");

    // fit= rong hoan toan -> mac dinh "cover"
    let r3 = raw_http(srv.port(), "GET", "/api/preview/mb_image?fit=", None);
    assert_eq!(r3.status, 200);
    assert_eq!(rec.take(), "mb_image::cover:0");
}

#[test]
fn non_get_methods_return_501_like_base_http_handler() {
    let root = repo_root();
    let srv = HttpServer::start(HttpConfig {
        web_dir: root.join("web"),
        asset_dir: root.join("assets"),
        previews: Arc::new(PlaceholderPreviews::new()),
        serve_rpc: None,
        workers: 2,
    })
    .expect("khoi chay HTTP");

    // Ban goc chi dinh nghia do_GET -> HEAD, POST, PUT, DELETE deu tra 501
    for (method, path) in [
        ("HEAD", "/"),
        ("HEAD", "/index.html"),
        ("POST", "/"),
        ("PUT", "/index.html"),
        ("DELETE", "/assets/rig.json"),
        ("POST", "/api/preview/mb_lcd"),
        ("POST", "/__rpc"),
    ] {
        let r = raw_http(srv.port(), method, path, None);
        assert_eq!(r.status, 501, "{method} {path} phai tra 501");
        if method == "HEAD" {
            assert!(r.body.is_empty(), "HEAD phai co body rong");
        }
    }

    // Che do --serve: POST /__rpc van 200, con HEAD/POST tren duong dan goc van 501
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/ui.json");
    let backend: Arc<dyn Backend> = Arc::new(MockBackend::from_file(&fixture).unwrap());
    let srv_rpc = HttpServer::start(HttpConfig {
        web_dir: root.join("web"),
        asset_dir: root.join("assets"),
        previews: Arc::new(PlaceholderPreviews::new()),
        serve_rpc: Some(backend),
        workers: 2,
    })
    .expect("khoi chay HTTP --serve");

    assert_eq!(raw_http(srv_rpc.port(), "HEAD", "/", None).status, 501);
    assert_eq!(raw_http(srv_rpc.port(), "POST", "/", None).status, 501);
    assert_eq!(raw_http(srv_rpc.port(), "PUT", "/__rpc", None).status, 501);
    assert_eq!(raw_http(srv_rpc.port(), "GET", "/__rpc", None).status, 404);
    let ok_rpc = raw_http(
        srv_rpc.port(),
        "POST",
        "/__rpc",
        Some(br#"{"id":1,"method":"rig_info","args":[]}"#),
    );
    assert_eq!(ok_rpc.status, 200);
}

#[test]
fn numeric_params_out_of_range_and_invalid_match_python() {
    let root = repo_root();
    let rec = Arc::new(RecordingPreviews::new());
    let srv = HttpServer::start(HttpConfig {
        web_dir: root.join("web"),
        asset_dir: root.join("assets"),
        previews: rec.clone(),
        serve_rpc: None,
        workers: 2,
    })
    .expect("khoi chay HTTP");

    // vga_hero: w am / qua nho -> kep 320 (200); w qua lon -> kep 1400 (200); khong phai so -> 500
    let r = raw_http(srv.port(), "GET", "/api/preview/vga_hero?w=-100", None);
    assert_eq!(r.status, 200);
    assert_eq!(rec.take(), "vga_hero:side:none:320");

    let r = raw_http(srv.port(), "GET", "/api/preview/vga_hero?w=0", None);
    assert_eq!(r.status, 200);
    assert_eq!(rec.take(), "vga_hero:side:none:320");

    let r = raw_http(
        srv.port(),
        "GET",
        "/api/preview/vga_hero?w=999999999999999",
        None,
    );
    assert_eq!(r.status, 200);
    assert_eq!(rec.take(), "vga_hero:side:none:1400");

    let r = raw_http(srv.port(), "GET", "/api/preview/vga_hero?w=abc", None);
    assert_eq!(r.status, 500);
    assert_eq!(
        r.headers.get("content-type").map(String::as_str),
        Some("text/plain")
    );

    // mb_image: rotate am / qua lon -> 200; khong phai so -> 500
    let r = raw_http(srv.port(), "GET", "/api/preview/mb_image?rotate=-90", None);
    assert_eq!(r.status, 200);
    assert_eq!(rec.take(), "mb_image::cover:-90");

    let r = raw_http(
        srv.port(),
        "GET",
        "/api/preview/mb_image?rotate=999999999999999",
        None,
    );
    assert_eq!(r.status, 200);

    let r = raw_http(srv.port(), "GET", "/api/preview/mb_image?rotate=abc", None);
    assert_eq!(r.status, 500);

    // mb_lcd & vga_lcd: khong phai chu so -> None (200); so lon -> Some (200)
    let r = raw_http(
        srv.port(),
        "GET",
        "/api/preview/mb_lcd?mode=abc&idx=-1&theme=",
        None,
    );
    assert_eq!(r.status, 200);
    assert_eq!(rec.take(), "mb_lcd:None:None:None");

    let r = raw_http(
        srv.port(),
        "GET",
        "/api/preview/mb_lcd?mode=999999999999&idx=999999999999&theme=999999999999",
        None,
    );
    assert_eq!(r.status, 200);
    assert_eq!(
        rec.take(),
        "mb_lcd:Some(999999999999):Some(999999999999):Some(999999999999)"
    );

    let r = raw_http(srv.port(), "GET", "/api/preview/vga_lcd?mode=abc", None);
    assert_eq!(r.status, 200);
    assert_eq!(rec.take(), "vga_lcd:None");

    let r = raw_http(
        srv.port(),
        "GET",
        "/api/preview/vga_lcd?mode=999999999999",
        None,
    );
    assert_eq!(r.status, 200);
    assert_eq!(rec.take(), "vga_lcd:Some(999999999999)");

    // thumb/mb & thumb/vga: khong phai chu so / am -> 404; so lon -> 200 (vga kep 0..=7)
    assert_eq!(
        raw_http(srv.port(), "GET", "/api/thumb/mb/wall/abc", None).status,
        404
    );
    assert_eq!(
        raw_http(srv.port(), "GET", "/api/thumb/mb/wall/-1", None).status,
        404
    );
    let r = raw_http(srv.port(), "GET", "/api/thumb/mb/wall/999999999999", None);
    assert_eq!(r.status, 200);
    assert_eq!(rec.take(), "mb_thumb:wall:999999999999");

    assert_eq!(
        raw_http(srv.port(), "GET", "/api/thumb/vga/abc", None).status,
        404
    );
    assert_eq!(
        raw_http(srv.port(), "GET", "/api/thumb/vga/-1", None).status,
        404
    );
    let r = raw_http(srv.port(), "GET", "/api/thumb/vga/99", None);
    assert_eq!(r.status, 200);
    assert_eq!(rec.take(), "vga_thumb:7");

    let r = raw_http(srv.port(), "GET", "/api/thumb/vga/999999999999", None);
    assert_eq!(r.status, 200);
    assert_eq!(rec.take(), "vga_thumb:7");
}
