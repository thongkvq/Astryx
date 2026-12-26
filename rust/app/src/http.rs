//! May chu HTTP noi bo chi nghe `127.0.0.1` cong ngau nhien (tuong duong `AstryxHttpServer`).
//! Phuc vu file tinh trong `web/` va `assets/`, anh xem truoc qua trait `Previews`,
//! va cong `POST /__rpc` chi khi chay che do `--serve`.

use crate::api::Backend;
use crate::bridge::{self, Transport};
use serde_json::json;
use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};

/// Trait sinh anh xem truoc / thumbnail (thay the phan PIL trong `astryx_api.py`).
pub trait Previews: Send + Sync {
    fn mb_thumb(&self, kind: &str, idx: i64) -> Result<(Vec<u8>, &'static str), String>;
    fn vga_thumb(&self, mode: i64) -> Result<(Vec<u8>, &'static str), String>;
    fn mb_lcd(
        &self,
        mode: Option<i64>,
        idx: Option<i64>,
        theme: Option<i64>,
    ) -> Result<(Vec<u8>, &'static str), String>;
    fn mb_image(&self, path: &str, fit: &str, rotate: i64) -> Result<(Vec<u8>, &'static str), String>;
    fn vga_lcd(&self, mode: Option<i64>) -> Result<(Vec<u8>, &'static str), String>;
    fn vga_hero(&self, view: &str, sel: &str, width: i64) -> Result<(Vec<u8>, &'static str), String>;
}

/// Bo giu cho cho dot 1: tra anh PNG hop le dung kich thuoc ban goc.
pub struct PlaceholderPreviews {
    cache: Mutex<HashMap<(u32, u32, [u8; 4]), Vec<u8>>>,
}

impl PlaceholderPreviews {
    pub fn new() -> Self {
        Self {
            cache: Mutex::new(HashMap::new()),
        }
    }

    fn png(&self, width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
        let key = (width, height, rgba);
        {
            let guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(bytes) = guard.get(&key) {
                return bytes.clone();
            }
        }
        let encoded = encode_solid_png(width, height, rgba);
        let mut guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() > 64 {
            guard.clear();
        }
        guard.insert(key, encoded.clone());
        encoded
    }
}

impl Default for PlaceholderPreviews {
    fn default() -> Self {
        Self::new()
    }
}

impl Previews for PlaceholderPreviews {
    fn mb_thumb(&self, _kind: &str, _idx: i64) -> Result<(Vec<u8>, &'static str), String> {
        Ok((self.png(144, 256, [18, 22, 30, 255]), "image/png"))
    }

    fn vga_thumb(&self, _mode: i64) -> Result<(Vec<u8>, &'static str), String> {
        Ok((self.png(320, 170, [24, 28, 36, 255]), "image/png"))
    }

    fn mb_lcd(
        &self,
        mode: Option<i64>,
        _idx: Option<i64>,
        _theme: Option<i64>,
    ) -> Result<(Vec<u8>, &'static str), String> {
        let col = if mode == Some(0) {
            [6, 8, 12, 255]
        } else {
            [14, 18, 26, 255]
        };
        Ok((self.png(288, 512, col), "image/png"))
    }

    fn mb_image(
        &self,
        _path: &str,
        _fit: &str,
        _rotate: i64,
    ) -> Result<(Vec<u8>, &'static str), String> {
        Ok((self.png(288, 512, [14, 18, 26, 255]), "image/png"))
    }

    fn vga_lcd(&self, _mode: Option<i64>) -> Result<(Vec<u8>, &'static str), String> {
        Ok((self.png(320, 170, [18, 22, 30, 255]), "image/png"))
    }

    fn vga_hero(
        &self,
        view: &str,
        _sel: &str,
        width: i64,
    ) -> Result<(Vec<u8>, &'static str), String> {
        let w = width.clamp(320, 1400);
        // Ti le goc theo anh trong assets/: side 1905x1269, back 1100x494, front 1100x497
        let (base_w, base_h) = match view {
            "side" => (1905.0_f64, 1269.0_f64),
            "back" => (1100.0_f64, 494.0_f64),
            _ => (1100.0_f64, 497.0_f64),
        };
        let h = ((base_h * (w as f64) / base_w).round() as i64).max(1);
        Ok((self.png(w as u32, h as u32, [12, 16, 24, 0]), "image/png"))
    }
}

/// Cau hinh khoi chay may chu HTTP.
pub struct HttpConfig {
    pub web_dir: PathBuf,
    pub asset_dir: PathBuf,
    pub previews: Arc<dyn Previews>,
    /// Chi dat `Some(...)` khi chay `--serve` (bat `POST /__rpc` va tiem `/__bridge.js`).
    pub serve_rpc: Option<Arc<dyn Backend>>,
    pub workers: usize,
}

/// May chu HTTP da luong nghe tren `127.0.0.1:<cong ngau nhien>`.
pub struct HttpServer {
    port: u16,
    server: Arc<Server>,
    stopped: Arc<AtomicBool>,
    accept_handle: Option<JoinHandle<()>>,
    worker_handles: Vec<JoinHandle<()>>,
}

impl HttpServer {
    pub fn start(cfg: HttpConfig) -> Result<Self, String> {
        let server = Server::http("127.0.0.1:0")
            .map_err(|e| format!("Khong mo duoc may chu HTTP 127.0.0.1: {e}"))?;
        let port = server
            .server_addr()
            .to_ip()
            .map(|a| a.port())
            .ok_or_else(|| "Khong lay duoc cong may chu HTTP".to_string())?;

        let server = Arc::new(server);
        let stopped = Arc::new(AtomicBool::new(false));
        let state = Arc::new(SharedState {
            web_dir: cfg.web_dir,
            asset_dir: cfg.asset_dir,
            previews: cfg.previews,
            serve_rpc: cfg.serve_rpc,
        });

        let (tx, rx) = mpsc::channel::<Request>();
        let rx = Arc::new(Mutex::new(rx));

        let n_workers = cfg.workers.max(2);
        let mut worker_handles = Vec::with_capacity(n_workers);
        for i in 0..n_workers {
            let rx_c = Arc::clone(&rx);
            let st = Arc::clone(&state);
            let h = thread::Builder::new()
                .name(format!("astryx-http-w{i}"))
                .spawn(move || loop {
                    let req = {
                        let guard = rx_c.lock().unwrap_or_else(|e| e.into_inner());
                        match guard.recv() {
                            Ok(r) => r,
                            Err(_) => break,
                        }
                    };
                    handle_request(req, &st);
                })
                .map_err(|e| format!("Khong tao duoc luong worker HTTP: {e}"))?;
            worker_handles.push(h);
        }

        let srv_accept = Arc::clone(&server);
        let stop_flag = Arc::clone(&stopped);
        let accept_handle = thread::Builder::new()
            .name("astryx-http-accept".to_string())
            .spawn(move || {
                loop {
                    if stop_flag.load(Ordering::Relaxed) {
                        break;
                    }
                    match srv_accept.recv() {
                        Ok(req) => {
                            if stop_flag.load(Ordering::Relaxed) {
                                break;
                            }
                            if tx.send(req).is_err() {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                drop(tx);
            })
            .map_err(|e| format!("Khong tao duoc luong accept HTTP: {e}"))?;

        Ok(Self {
            port,
            server,
            stopped,
            accept_handle: Some(accept_handle),
            worker_handles,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/", self.port)
    }

    pub fn stop(&mut self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        self.server.unblock();
        if let Some(h) = self.accept_handle.take() {
            let _ = h.join();
        }
        for h in self.worker_handles.drain(..) {
            let _ = h.join();
        }
    }
}

impl Drop for HttpServer {
    fn drop(&mut self) {
        self.stop();
    }
}

struct SharedState {
    web_dir: PathBuf,
    asset_dir: PathBuf,
    previews: Arc<dyn Previews>,
    serve_rpc: Option<Arc<dyn Backend>>,
}

fn send_bytes(req: Request, status: u16, data: Vec<u8>, ctype: &str, cache: &str) {
    // Tat chunked de luon tra Content-Length giong AstryxHttpServer
    let mut resp = Response::from_data(data)
        .with_status_code(StatusCode(status))
        .with_chunked_threshold(usize::MAX);
    if let Ok(h) = Header::from_bytes(&b"Content-Type"[..], ctype.as_bytes()) {
        resp = resp.with_header(h);
    }
    if let Ok(h) = Header::from_bytes(&b"Cache-Control"[..], cache.as_bytes()) {
        resp = resp.with_header(h);
    }
    let _ = req.respond(resp);
}

fn send_404(req: Request) {
    send_bytes(req, 404, b"Not Found".to_vec(), "text/plain", "no-store");
}

fn send_500(req: Request, msg: &str) {
    send_bytes(
        req,
        500,
        msg.as_bytes().to_vec(),
        "text/plain",
        "no-store",
    );
}

fn send_501(req: Request) {
    let method = req.method().as_str().to_string();
    let data = if *req.method() == Method::Head {
        Vec::new()
    } else {
        format!("Unsupported method ('{method}')").into_bytes()
    };
    send_bytes(req, 501, data, "text/plain", "no-store");
}

fn handle_request(req: Request, st: &SharedState) {
    let raw_url = req.url().to_string();
    let (raw_path, raw_query) = match raw_url.split_once('?') {
        Some((p, q)) => (p, q),
        None => (raw_url.as_str(), ""),
    };

    // Cong RPC chi ton tai khi co --serve
    if raw_path == "/__rpc" {
        if let Some(ref backend) = st.serve_rpc {
            if *req.method() == Method::Post {
                handle_rpc(req, backend.as_ref());
                return;
            }
            if *req.method() == Method::Get {
                send_404(req);
                return;
            }
            send_501(req);
            return;
        }
        if *req.method() != Method::Get {
            send_501(req);
            return;
        }
        send_404(req);
        return;
    }

    if raw_path == "/__bridge.js" {
        if *req.method() != Method::Get {
            send_501(req);
            return;
        }
        if st.serve_rpc.is_some() {
            let js = bridge::init_script(Transport::HttpRpc);
            send_bytes(
                req,
                200,
                js.into_bytes(),
                "application/javascript; charset=utf-8",
                "no-store",
            );
            return;
        }
        send_404(req);
        return;
    }

    // Ban goc chi dinh nghia do_GET tren BaseHTTPRequestHandler -> phuong thuc khac tra 501
    if *req.method() != Method::Get {
        send_501(req);
        return;
    }

    // 1. File tinh web/
    if raw_path == "/" || raw_path == "/index.html" {
        if st.serve_rpc.is_some() {
            serve_index_with_rpc_bridge(req, &st.web_dir);
        } else {
            serve_static_file(req, &st.web_dir, "index.html", "no-cache");
        }
        return;
    }
    if raw_path == "/styles.css" || raw_path == "/app.js" {
        serve_static_file(req, &st.web_dir, &raw_path[1..], "no-cache");
        return;
    }

    // 2. Tai nguyen trong assets/
    if let Some(rel) = raw_path.strip_prefix("/assets/") {
        serve_static_file(req, &st.asset_dir, rel, "public, max-age=3600");
        return;
    }

    // 3. Thumbnail & preview dong qua trait Previews
    if let Some(rest) = raw_path.strip_prefix("/api/thumb/mb/") {
        let parts: Vec<&str> = rest.split('/').collect();
        if parts.len() == 2 {
            if let Some(idx) = parse_digits_i64_clamped(parts[1]) {
                match st.previews.mb_thumb(parts[0], idx) {
                    Ok((data, ctype)) => send_bytes(req, 200, data, ctype, "no-cache"),
                    Err(e) => send_500(req, &e),
                }
                return;
            }
        }
    }

    if let Some(m) = raw_path.strip_prefix("/api/thumb/vga/") {
        if let Some(mode) = parse_digits_i64_clamped(m) {
            // Ban goc render_vga_thumb kep mode vao [0, 7]
            match st.previews.vga_thumb(mode.clamp(0, 7)) {
                Ok((data, ctype)) => {
                    send_bytes(req, 200, data, ctype, "public, max-age=3600")
                }
                Err(e) => send_500(req, &e),
            }
            return;
        }
    }

    if raw_path == "/api/preview/mb_lcd" {
        let qs = parse_query(raw_query);
        let mode = qs_i64(&qs, "mode");
        let idx = qs_i64(&qs, "idx");
        let theme = qs_i64(&qs, "theme");
        match st.previews.mb_lcd(mode, idx, theme) {
            Ok((data, ctype)) => send_bytes(req, 200, data, ctype, "no-store"),
            Err(e) => send_500(req, &e),
        }
        return;
    }

    if raw_path == "/api/preview/mb_image" {
        let qs = parse_query(raw_query);
        let ip = qs_str(&qs, "path").unwrap_or("");
        let fit = qs_str(&qs, "fit").unwrap_or("cover");
        let rot = match qs_str(&qs, "rotate") {
            None => 0,
            Some(s) => match parse_py_int_clamped(s) {
                Ok(n) => n,
                Err(e) => {
                    send_500(req, &e);
                    return;
                }
            },
        };
        match st.previews.mb_image(ip, fit, rot) {
            Ok((data, ctype)) => send_bytes(req, 200, data, ctype, "no-store"),
            Err(e) => send_500(req, &e),
        }
        return;
    }

    if raw_path == "/api/preview/vga_lcd" {
        let qs = parse_query(raw_query);
        let mode = qs_i64(&qs, "mode");
        match st.previews.vga_lcd(mode) {
            Ok((data, ctype)) => send_bytes(req, 200, data, ctype, "no-store"),
            Err(e) => send_500(req, &e),
        }
        return;
    }

    if raw_path == "/api/preview/vga_hero" {
        let qs = parse_query(raw_query);
        let view = qs_str(&qs, "view").unwrap_or("side");
        let sel = qs_str(&qs, "sel").unwrap_or("none");
        let w = match qs_str(&qs, "w") {
            None => 860,
            Some(s) => match parse_py_int_clamped(s) {
                // Ban goc render_vga_hero kep width vao [320, 1400]
                Ok(n) => n.clamp(320, 1400),
                Err(e) => {
                    send_500(req, &e);
                    return;
                }
            },
        };
        match st.previews.vga_hero(view, sel, w) {
            Ok((data, ctype)) => send_bytes(req, 200, data, ctype, "no-store"),
            Err(e) => send_500(req, &e),
        }
        return;
    }

    send_404(req);
}

fn handle_rpc(mut req: Request, backend: &dyn Backend) {
    let mut body = String::new();
    if let Err(e) = req.as_reader().read_to_string(&mut body) {
        let err = json!({"ok": false, "error": {"name": "IOError", "message": e.to_string()}});
        send_bytes(
            req,
            400,
            err.to_string().into_bytes(),
            "application/json; charset=utf-8",
            "no-store",
        );
        return;
    }

    let parsed = match bridge::parse_rpc_request(&body) {
        Ok(r) => r,
        Err(e) => {
            let err = json!({"ok": false, "error": {"name": "ValueError", "message": e.message}});
            send_bytes(
                req,
                400,
                err.to_string().into_bytes(),
                "application/json; charset=utf-8",
                "no-store",
            );
            return;
        }
    };

    let payload = match backend.call(&parsed.method, &parsed.args) {
        Ok(val) => json!({"ok": true, "id": parsed.id.as_key(), "value": val}),
        Err(err) => json!({
            "ok": false,
            "id": parsed.id.as_key(),
            "error": {"name": err.name, "message": err.message},
        }),
    };
    send_bytes(
        req,
        200,
        payload.to_string().into_bytes(),
        "application/json; charset=utf-8",
        "no-store",
    );
}

fn serve_index_with_rpc_bridge(req: Request, web_dir: &Path) {
    let full = web_dir.join("index.html");
    let Ok(bytes) = fs::read(&full) else {
        send_404(req);
        return;
    };
    let html = String::from_utf8_lossy(&bytes);
    let injected = if let Some(pos) = html.find("<script src=\"/app.js\"") {
        let mut out = String::with_capacity(html.len() + 48);
        out.push_str(&html[..pos]);
        out.push_str("<script src=\"/__bridge.js\"></script>\n  ");
        out.push_str(&html[pos..]);
        out
    } else {
        format!("<script src=\"/__bridge.js\"></script>\n{html}")
    };
    send_bytes(
        req,
        200,
        injected.into_bytes(),
        "text/html; charset=utf-8",
        "no-cache",
    );
}

fn serve_static_file(req: Request, root_dir: &Path, rel_raw: &str, cache: &str) {
    let Some(full) = resolve_safe_path(root_dir, rel_raw) else {
        send_404(req);
        return;
    };
    match fs::read(&full) {
        Ok(data) => {
            let ctype = content_type_for_path(&full);
            send_bytes(req, 200, data, ctype, cache);
        }
        Err(_) => send_404(req),
    }
}

/// Giai ma phan tram + chan tuyet doi `..`, `%2e%2e`, `\`, `%5c`, ky tu NUL va symlink thoat thu muc goc.
pub fn resolve_safe_path(root_dir: &Path, rel_raw: &str) -> Option<PathBuf> {
    if rel_raw.contains('\\') || rel_raw.contains('\0') {
        return None;
    }
    let decoded = percent_decode(rel_raw)?;
    if decoded.contains('\\') || decoded.contains('\0') {
        return None;
    }
    let trimmed = decoded.trim_start_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let mut candidate = root_dir.to_path_buf();
    for seg in trimmed.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return None;
        }
        // Chan them truong hop ten o dia Windows (vd "C:")
        if seg.contains(':') {
            return None;
        }
        candidate.push(seg);
    }

    // Kiem tra lai cac thanh phan Path
    for comp in candidate.strip_prefix(root_dir).ok()?.components() {
        match comp {
            Component::Normal(_) => {}
            _ => return None,
        }
    }

    let canon_root = fs::canonicalize(root_dir).ok()?;
    let canon_file = fs::canonicalize(&candidate).ok()?;
    if !canon_file.starts_with(&canon_root) || !canon_file.is_file() {
        return None;
    }
    Some(canon_file)
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = hex_val(bytes[i + 1])?;
            let lo = hex_val(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn percent_decode_query_component(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
            out.push(bytes[i]);
            i += 1;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn parse_query(raw: &str) -> HashMap<String, Vec<String>> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    if raw.is_empty() {
        return map;
    }
    for pair in raw.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        // Giong parse_qs(keep_blank_values=False) cua Python: bo tham so co gia tri rong
        if v.is_empty() {
            continue;
        }
        let key = percent_decode_query_component(k);
        let val = percent_decode_query_component(v);
        if val.is_empty() {
            continue;
        }
        map.entry(key).or_default().push(val);
    }
    map
}

fn qs_str<'a>(qs: &'a HashMap<String, Vec<String>>, key: &str) -> Option<&'a str> {
    qs.get(key).and_then(|v| v.first()).map(String::as_str)
}

fn parse_digits_i64_clamped(s: &str) -> Option<i64> {
    if is_ascii_digits(s) {
        Some(s.parse::<i64>().unwrap_or(i64::MAX))
    } else {
        None
    }
}

fn parse_py_int_clamped(s: &str) -> Result<i64, String> {
    let t = s.trim();
    if t.is_empty() {
        return Err(format!("invalid literal for int() with base 10: '{s}'"));
    }
    let (neg, digits) = if let Some(rest) = t.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = t.strip_prefix('+') {
        (false, rest)
    } else {
        (false, t)
    };
    // Python int(str, 10): cho phep so 0-9 va mot dau `_` giua hai chu so.
    if !py_int_digits_ok(digits) {
        return Err(format!("invalid literal for int() with base 10: '{s}'"));
    }
    let clean: String = digits.chars().filter(|c| *c != '_').collect();
    let signed = if neg {
        format!("-{clean}")
    } else {
        clean
    };
    match signed.parse::<i64>() {
        Ok(v) => Ok(v),
        Err(_) => Ok(if neg { i64::MIN } else { i64::MAX }),
    }
}

fn py_int_digits_ok(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes[0] == b'_' || bytes[bytes.len() - 1] == b'_' {
        return false;
    }
    let mut prev_underscore = false;
    for &b in bytes {
        if b == b'_' {
            if prev_underscore {
                return false;
            }
            prev_underscore = true;
        } else if b.is_ascii_digit() {
            prev_underscore = false;
        } else {
            return false;
        }
    }
    true
}

fn qs_i64(qs: &HashMap<String, Vec<String>>, key: &str) -> Option<i64> {
    let s = qs_str(qs, key)?;
    parse_digits_i64_clamped(s)
}

fn is_ascii_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn content_type_for_path(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "js" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "html" | "htm" => "text/html; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "ico" => "image/vnd.microsoft.icon",
        "json" => "application/json",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "txt" => "text/plain",
        "mp4" => "video/mp4",
        _ => "application/octet-stream",
    }
}

// ------------------------------------------------------------ Ma hoa PNG thuan Rust --
/// Tao anh PNG RGBA hop le 1 mau (dung khoi zlib khong nen RFC 1950/1951, khong can them crate).
pub fn encode_solid_png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let w = width.max(1) as usize;
    let h = height.max(1) as usize;
    let row_len = 1 + w * 4;
    let mut raw = Vec::with_capacity(row_len * h);
    for _ in 0..h {
        raw.push(0u8); // filter type 0 (None)
        for _ in 0..w {
            raw.extend_from_slice(&rgba);
        }
    }

    // Zlib stream: CMF=0x78, FLG=0x01 + cac khoi deflate stored (toi da 65535 byte/khoi) + Adler-32
    let mut zlib = Vec::with_capacity(raw.len() + (raw.len() / 65535 + 1) * 5 + 6);
    zlib.push(0x78);
    zlib.push(0x01);
    let mut off = 0;
    while off < raw.len() {
        let take = (raw.len() - off).min(65535);
        let is_last = off + take == raw.len();
        zlib.push(if is_last { 0x01 } else { 0x00 });
        let len = take as u16;
        let nlen = !len;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&nlen.to_le_bytes());
        zlib.extend_from_slice(&raw[off..off + take]);
        off += take;
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = Vec::with_capacity(64 + zlib.len());
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&(w as u32).to_be_bytes());
    ihdr[4..8].copy_from_slice(&(h as u32).to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // color type RGBA
    ihdr[10] = 0;
    ihdr[11] = 0;
    ihdr[12] = 0;
    write_png_chunk(&mut out, b"IHDR", &ihdr);
    write_png_chunk(&mut out, b"IDAT", &zlib);
    write_png_chunk(&mut out, b"IEND", &[]);
    out
}

fn write_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = 0xFFFF_FFFFu32;
    crc = crc32_update(crc, kind);
    crc = crc32_update(crc, data);
    out.extend_from_slice(&(!crc).to_be_bytes());
}

fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    crc
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in data {
        s1 = (s1 + b as u32) % MOD;
        s2 = (s2 + s1) % MOD;
    }
    (s2 << 16) | s1
}
