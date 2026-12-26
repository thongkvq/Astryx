//! Task 58: nối OTA vào Controller qua Backend/RPC (không mạng, không cài thật).
//! Luôn tiêm HttpClient, launcher và quit giả; mọi test chạy trên Linux.

use astryx::api::{ApiError, Backend};
use astryx::backend::source::EmptySource;
use astryx::backend::{Controller, ControllerOptions, OtaOverrides};
use astryx::mode::AppMode;
use astryx::ota::updater::{DirFn, LauncherFn, QuitFn};
use astryx::ota::{install_command, HttpClient, HttpRequest, HttpResponse, OtaError, API_URL};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

static SEQ: AtomicUsize = AtomicUsize::new(1);

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

fn temp_dir(tag: &str) -> PathBuf {
    let base = repo_root()
        .join("rust")
        .join("target")
        .join("task58-tests");
    let _ = fs::create_dir_all(&base);
    let p = base.join(format!(
        "{tag}_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("tạo thư mục tạm");
    p
}

fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn asset_url(version: &str) -> String {
    format!(
        "https://objects.githubusercontent.com/github-production-release-asset/1/Astryx_Setup_{version}.exe"
    )
}

fn release_newer(version: &str, data: &[u8]) -> Value {
    json!({
        "tag_name": format!("v{version}"),
        "name": format!("Astryx {version}"),
        "body": format!("Ghi chú phát hành {version}"),
        "html_url": format!("https://github.com/thongkvq/Astryx/releases/tag/v{version}"),
        "published_at": "2026-12-20T00:00:00Z",
        "assets": [{
            "name": format!("Astryx_Setup_{version}.exe"),
            "size": data.len(),
            "browser_download_url": asset_url(version),
            "digest": format!("sha256:{}", sha256_hex(data)),
        }]
    })
}

fn release_same(version: &str) -> Value {
    json!({
        "tag_name": format!("v{version}"),
        "name": format!("Astryx {version}"),
        "body": "bản này",
        "html_url": "https://github.com/thongkvq/Astryx/releases/tag/v1.0.1",
        "published_at": "2026-12-20T00:00:00Z",
        "assets": []
    })
}

struct FakeResponse {
    status: u16,
    final_url: String,
    content_length: Option<u64>,
    data: Vec<u8>,
    pos: usize,
    chunk: Option<usize>,
    delay: Duration,
}

impl HttpResponse for FakeResponse {
    fn status(&self) -> u16 {
        self.status
    }
    fn final_url(&self) -> &str {
        &self.final_url
    }
    fn content_length(&self) -> Option<u64> {
        self.content_length
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, OtaError> {
        if !self.delay.is_zero() {
            thread::sleep(self.delay);
        }
        if self.pos >= self.data.len() {
            return Ok(0);
        }
        let mut n = (self.data.len() - self.pos).min(buf.len());
        if let Some(c) = self.chunk {
            n = n.min(c);
        }
        buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

struct FakeHttp {
    api: Mutex<Option<Result<Vec<u8>, OtaError>>>,
    asset: Mutex<Vec<u8>>,
    asset_chunk: Mutex<Option<usize>>,
    asset_delay: Mutex<Duration>,
    asset_error: Mutex<Option<OtaError>>,
    requests: Mutex<Vec<String>>,
}

impl FakeHttp {
    fn new(api: Option<Result<Vec<u8>, OtaError>>, asset: Vec<u8>) -> Arc<Self> {
        Arc::new(Self {
            api: Mutex::new(api),
            asset: Mutex::new(asset),
            asset_chunk: Mutex::new(None),
            asset_delay: Mutex::new(Duration::ZERO),
            asset_error: Mutex::new(None),
            requests: Mutex::new(Vec::new()),
        })
    }
    fn api_ok(release: &Value, asset: Vec<u8>) -> Arc<Self> {
        Self::new(Some(Ok(release.to_string().into_bytes())), asset)
    }
    fn api_err(msg: &str) -> Arc<Self> {
        Self::new(Some(Err(OtaError::transport(msg))), Vec::new())
    }
    fn set_slow(&self, chunk: usize, delay_ms: u64) {
        *self.asset_chunk.lock().unwrap_or_else(|e| e.into_inner()) = Some(chunk);
        *self.asset_delay.lock().unwrap_or_else(|e| e.into_inner()) =
            Duration::from_millis(delay_ms);
    }
    fn request_count(&self) -> usize {
        self.requests.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
    fn fail_asset(&self, msg: &str) {
        *self.asset_error.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(OtaError::transport(msg));
    }
    fn clear_asset_error(&self) {
        *self.asset_error.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    fn set_api(&self, release: &Value) {
        *self.api.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(Ok(release.to_string().into_bytes()));
    }
}

impl HttpClient for FakeHttp {
    fn get(&self, req: &HttpRequest) -> Result<Box<dyn HttpResponse>, OtaError> {
        self.requests
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(req.url.clone());
        if req.url == API_URL {
            let api = self.api.lock().unwrap_or_else(|e| e.into_inner()).clone();
            return match api {
                Some(Ok(bytes)) => Ok(Box::new(FakeResponse {
                    status: 200,
                    final_url: API_URL.to_string(),
                    content_length: Some(bytes.len() as u64),
                    data: bytes,
                    pos: 0,
                    chunk: None,
                    delay: Duration::ZERO,
                })),
                Some(Err(e)) => Err(e),
                None => Err(OtaError::transport("không có API giả")),
            };
        }
        if astryx::ota::allowed_url(&req.url) && req.url != API_URL {
            if let Some(e) = self
                .asset_error
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
            {
                return Err(e);
            }
            let bytes = self.asset.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let chunk = *self.asset_chunk.lock().unwrap_or_else(|e| e.into_inner());
            let delay = *self.asset_delay.lock().unwrap_or_else(|e| e.into_inner());
            return Ok(Box::new(FakeResponse {
                status: 200,
                final_url: req.url.clone(),
                content_length: Some(bytes.len() as u64),
                data: bytes,
                pos: 0,
                chunk,
                delay,
            }));
        }
        Err(OtaError::new(format!(
            "URL giả không hỗ trợ: {}",
            req.url
        )))
    }
}

struct Harness {
    ctrl: Arc<Controller>,
    updates: PathBuf,
    http: Arc<FakeHttp>,
    launches: Arc<Mutex<Vec<Vec<String>>>>,
    quits: Arc<AtomicUsize>,
}

fn harness_at(
    root: &PathBuf,
    data_dir: &PathBuf,
    updates: &PathBuf,
    mode: AppMode,
    http: Arc<FakeHttp>,
) -> Harness {
    let launches: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let launches_cb = Arc::clone(&launches);
    let quits = Arc::new(AtomicUsize::new(0));
    let quits_cb = Arc::clone(&quits);
    let updates_cb = updates.clone();
    let http_cb = Arc::clone(&http);
    let ota = OtaOverrides {
        http: Some(http_cb),
        launcher: Some(Arc::new(move |cmd: &[String]| {
            launches_cb
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(cmd.to_vec());
            Ok(())
        }) as Arc<LauncherFn>),
        quit: Some(Arc::new(move || {
            quits_cb.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }) as Arc<QuitFn>),
        clock: None,
        dir_fn: Some(Arc::new(move || -> std::io::Result<PathBuf> {
            Ok(updates_cb.clone())
        }) as Arc<DirFn>),
        auto_delay: Some(Duration::from_millis(30)),
        check_interval: Some(Duration::from_secs(3600)),
        quit_delay: Some(0.05),
    };
    let mut opts = ControllerOptions::new(root.clone(), data_dir.clone());
    opts.legacy_config = None;
    opts.log_file = None;
    opts.mode = mode;
    opts.ota = ota;
    let ctrl = Controller::with_source(opts, Arc::new(EmptySource))
        .unwrap_or_else(|e| panic!("tạo Controller: {e}"));
    Harness {
        ctrl,
        updates: updates.clone(),
        http,
        launches,
        quits,
    }
}

fn harness(
    tag: &str,
    mode: AppMode,
    version: &str,
    http: Arc<FakeHttp>,
    seed: Option<&Value>,
) -> Harness {
    let base = temp_dir(tag);
    let root = base.join("root");
    let data_dir = base.join("data");
    let updates = base.join("updates");
    fs::create_dir_all(&root).expect("root");
    fs::create_dir_all(&data_dir).expect("data");
    fs::create_dir_all(&updates).expect("updates");
    fs::write(root.join("VERSION"), format!("{version}\n")).expect("VERSION");
    if let Some(cfg) = seed {
        fs::write(
            data_dir.join("config.json"),
            serde_json::to_string_pretty(cfg).expect("json"),
        )
        .expect("config.json");
    }
    harness_at(&root, &data_dir, &updates, mode, http)
}

fn call(ctrl: &Controller, method: &str, args: &[Value]) -> Value {
    ctrl.call(method, args)
        .unwrap_or_else(|e| panic!("RPC {method} lỗi: {e:?}"))
}

fn call_err(ctrl: &Controller, method: &str, args: &[Value]) -> ApiError {
    match ctrl.call(method, args) {
        Ok(v) => panic!("RPC {method} phải lỗi, lại trả {v}"),
        Err(e) => e,
    }
}

fn wait_state(ctrl: &Arc<Controller>, want: &[&str], timeout: Duration) -> Value {
    let deadline = Instant::now() + timeout;
    loop {
        let info = call(ctrl, "update_info", &[]);
        if let Some(s) = info.get("state").and_then(Value::as_str) {
            if want.contains(&s) {
                return info;
            }
        }
        if Instant::now() >= deadline {
            panic!("hết hạn chờ state {want:?}; hiện tại: {info}");
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn wait_for<F: Fn() -> bool>(what: &str, timeout: Duration, f: F) {
    let deadline = Instant::now() + timeout;
    loop {
        if f() {
            return;
        }
        if Instant::now() >= deadline {
            panic!("hết hạn chờ: {what}");
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn keys(v: &Value) -> BTreeSet<String> {
    v.as_object()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default()
}

const UPDATE_KEYS: [&str; 15] = [
    "ok",
    "state",
    "current",
    "latest",
    "tag",
    "name",
    "notes",
    "published_at",
    "url",
    "size",
    "progress",
    "error",
    "checked_at",
    "auto_check",
    "skip_version",
];

fn check_newer(h: &Harness) {
    let r = call(&h.ctrl, "update_check", &[json!(true)]);
    assert_eq!(r["state"], json!("checking"));
    wait_state(&h.ctrl, &["available"], Duration::from_secs(5));
}

fn run_download(h: &Harness) -> Value {
    let r = call(&h.ctrl, "update_download", &[]);
    assert_eq!(r["state"], json!("downloading"));
    wait_state(&h.ctrl, &["ready"], Duration::from_secs(5))
}

#[test]
fn update_info_dung_dang_va_check_co_ban_moi_telemetry() {
    let data = b"NEW-INSTALLER-CONTENT".to_vec();
    let http = FakeHttp::api_ok(&release_newer("1.0.2", &data), data.clone());
    let h = harness("info_check", AppMode::Full, "1.0.1", http, None);

    let info = call(&h.ctrl, "update_info", &[]);
    let want_keys: BTreeSet<String> = UPDATE_KEYS.iter().map(|s| s.to_string()).collect();
    assert_eq!(keys(&info), want_keys);
    assert_eq!(info["ok"], json!(true));
    assert_eq!(info["state"], json!("idle"));
    assert_eq!(info["current"], json!("1.0.1"));
    assert_eq!(info["latest"], json!(""));
    assert_eq!(info["size"], json!(0));
    assert_eq!(info["progress"], json!(0.0));
    assert_eq!(info["error"], json!(""));
    assert_eq!(info["auto_check"], json!(true));
    assert_eq!(info["skip_version"], json!(""));

    // Gọi thiếu tham số như UI (update_check không truyền force) vẫn chạy.
    let ret = call(&h.ctrl, "update_check", &[]);
    assert_eq!(ret["state"], json!("checking"));
    let st = wait_state(&h.ctrl, &["available"], Duration::from_secs(5));
    assert_eq!(st["current"], json!("1.0.1"));
    assert_eq!(st["latest"], json!("1.0.2"));
    assert_eq!(st["tag"], json!("v1.0.2"));
    assert_eq!(st["name"], json!("Astryx 1.0.2"));
    assert_eq!(st["notes"], json!("Ghi chú phát hành 1.0.2"));
    assert_eq!(st["published_at"], json!("2026-12-20T00:00:00Z"));
    assert_eq!(
        st["url"],
        json!("https://github.com/thongkvq/Astryx/releases/tag/v1.0.2")
    );
    assert_eq!(st["size"], json!(data.len() as i64));
    assert_eq!(st["error"], json!(""));
    assert!(st["checked_at"].as_i64().unwrap_or(0) > 0);

    let tel_want = json!({"state": "available", "latest": "1.0.2", "progress": 0.0});
    let poll = call(&h.ctrl, "poll", &[]);
    assert_eq!(poll["update"], tel_want);
    let boot = call(&h.ctrl, "bootstrap", &[]);
    assert_eq!(boot["telemetry"]["update"], tel_want);

    // Gọi check lần nữa khi chưa quá 12h và không force -> không thêm request.
    let before = h.http.request_count();
    let r = call(&h.ctrl, "update_check", &[]);
    assert_eq!(r["state"], json!("available"));
    thread::sleep(Duration::from_millis(80));
    assert_eq!(h.http.request_count(), before);
}

#[test]
fn update_check_khong_co_ban_moi_va_loi_mang() {
    let http = FakeHttp::new(
        Some(Ok(release_same("1.0.1").to_string().into_bytes())),
        Vec::new(),
    );
    let h = harness("check_none", AppMode::Full, "1.0.1", http, None);
    let r = call(&h.ctrl, "update_check", &[json!(true)]);
    assert_eq!(r["state"], json!("checking"));
    let st = wait_state(&h.ctrl, &["none"], Duration::from_secs(5));
    assert_eq!(st["latest"], json!("1.0.1"));
    assert_eq!(st["error"], json!(""));
    assert_eq!(st["progress"], json!(0.0));

    let err_http = FakeHttp::api_err("mất mạng");
    let h2 = harness("check_err", AppMode::Full, "1.0.1", err_http, None);
    call(&h2.ctrl, "update_check", &[json!(true)]);
    let st = wait_state(&h2.ctrl, &["error"], Duration::from_secs(5));
    assert_eq!(st["error"], json!("Không kết nối được GitHub: mất mạng"));
    assert_eq!(st["progress"], json!(0.0));
    assert!(st["checked_at"].as_i64().unwrap_or(0) > 0);
    let poll = call(&h2.ctrl, "poll", &[]);
    assert_eq!(
        poll["update"],
        json!({"state": "error", "latest": "", "progress": 0.0})
    );
}

#[test]
fn download_xong_va_cancel_xoa_part() {
    let data = b"INSTALLER-BYTES-123".to_vec();
    let http = FakeHttp::api_ok(&release_newer("1.0.2", &data), data.clone());
    let h = harness("download_ok", AppMode::Full, "1.0.1", http, None);
    check_newer(&h);
    let st = run_download(&h);
    assert_eq!(st["state"], json!("ready"));
    assert_eq!(st["progress"], json!(1.0));
    assert_eq!(st["error"], json!(""));
    let dest = h.updates.join("Astryx_Setup_1.0.2.exe");
    assert!(dest.is_file(), "thiếu {}", dest.display());
    assert_eq!(fs::read(&dest).unwrap_or_default(), data);
    assert!(!h.updates.join("Astryx_Setup_1.0.2.exe.part").exists());
    assert_eq!(call(&h.ctrl, "update_info", &[])["state"], json!("ready"));

    // Cancel giữa chừng: file chậm 1 byte/lần; huỷ -> available, xoá .part.
    let data2 = vec![7u8; 400];
    let http2 = FakeHttp::api_ok(&release_newer("1.0.2", &data2), data2.clone());
    http2.set_slow(1, 10);
    let h2 = harness("download_cancel", AppMode::Full, "1.0.1", http2, None);
    check_newer(&h2);
    let r = call(&h2.ctrl, "update_download", &[]);
    assert_eq!(r["state"], json!("downloading"));
    thread::sleep(Duration::from_millis(30));
    let r = call(&h2.ctrl, "update_cancel", &[]);
    assert_eq!(r["state"], json!("downloading"));
    let st = wait_state(&h2.ctrl, &["available"], Duration::from_secs(5));
    assert_eq!(st["progress"], json!(0.0));
    assert_eq!(st["error"], json!(""));
    let dest2 = h2.updates.join("Astryx_Setup_1.0.2.exe");
    assert!(!dest2.exists());
    assert!(!h2.updates.join("Astryx_Setup_1.0.2.exe.part").exists());

    // Không có trạng thái available -> download là no-op.
    let http3 = FakeHttp::new(None, Vec::new());
    let h3 = harness("download_idle", AppMode::Full, "1.0.1", http3, None);
    let before = h3.http.request_count();
    let r = call(&h3.ctrl, "update_download", &[]);
    assert_eq!(r["state"], json!("idle"));
    thread::sleep(Duration::from_millis(50));
    assert_eq!(h3.http.request_count(), before);
}

#[test]
fn install_ban_day_du_goi_launcher_dung_mot_lan_roi_quit() {
    let data = b"FULL-INSTALLER".to_vec();
    let http = FakeHttp::api_ok(&release_newer("1.0.2", &data), data.clone());
    let h = harness("install_full", AppMode::Full, "1.0.1", http, None);
    check_newer(&h);
    run_download(&h);
    let path = h.updates.join("Astryx_Setup_1.0.2.exe");
    assert!(path.is_file());

    let r = call(&h.ctrl, "update_install", &[]);
    assert_eq!(r["state"], json!("installing"));
    assert_eq!(r["error"], json!(""));
    wait_for("launcher + quit", Duration::from_secs(5), || {
        h.launches.lock().unwrap_or_else(|e| e.into_inner()).len() == 1
            && h.quits.load(Ordering::SeqCst) == 1
    });
    // Gọi lại không chạy launcher lần 2.
    let r = call(&h.ctrl, "update_install", &[]);
    assert_eq!(r["state"], json!("installing"));
    thread::sleep(Duration::from_millis(120));
    let launches = h
        .launches
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    assert_eq!(launches.len(), 1);
    assert_eq!(h.quits.load(Ordering::SeqCst), 1);
    let log_path = h.updates.join("install.log");
    let want = install_command(
        path.to_string_lossy().as_ref(),
        log_path.to_string_lossy().as_ref(),
    );
    assert_eq!(launches[0], want);
    assert!(want.contains(&"/VERYSILENT".to_string()));
    assert!(!want.iter().any(|a| a == "/TASKS"));
    assert_eq!(
        call(&h.ctrl, "update_info", &[])["state"],
        json!("installing")
    );
}

#[test]
fn install_ban_thu_tu_choi_khong_chay_launcher() {
    let data = b"TRIAL-INSTALLER".to_vec();
    let http = FakeHttp::api_ok(&release_newer("1.0.2", &data), data.clone());
    let h = harness("install_trial", AppMode::Trial, "1.0.1", http, None);
    check_newer(&h);
    run_download(&h);
    let path = h.updates.join("Astryx_Setup_1.0.2.exe");
    assert!(path.is_file());

    let r = call(&h.ctrl, "update_install", &[]);
    assert_eq!(r["state"], json!("error"));
    assert_eq!(r["error"], json!("Bản thử không tự cài bản mới"));
    assert_eq!(r["progress"], json!(0.0));
    let info = call(&h.ctrl, "update_info", &[]);
    assert_eq!(info["state"], json!("error"));
    assert_eq!(info["error"], json!("Bản thử không tự cài bản mới"));
    thread::sleep(Duration::from_millis(150));
    assert!(h
        .launches
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_empty());
    assert_eq!(h.quits.load(Ordering::SeqCst), 0);
    // Bộ cài vẫn còn trên đĩa (chỉ từ chối chạy).
    assert!(path.is_file());
    // Kiểm tra tay vẫn chạy ở bản thử (dù đang error).
    let before = h.http.request_count();
    call(&h.ctrl, "update_check", &[json!(true)]);
    wait_state(&h.ctrl, &["available"], Duration::from_secs(5));
    assert!(h.http.request_count() > before);
}

#[test]
fn feed_cu_khong_ha_cap_va_khong_tai_cai() {
    let data = b"FEED-CU".to_vec();
    let http = FakeHttp::api_ok(&release_newer("1.0.1", &data), data.clone());
    let h = harness("feed_old", AppMode::Full, "1.0.2", http, None);
    let r = call(&h.ctrl, "update_check", &[json!(true)]);
    assert_eq!(r["state"], json!("checking"));
    let st = wait_state(&h.ctrl, &["none"], Duration::from_secs(5));
    assert_eq!(st["current"], json!("1.0.2"));
    assert_eq!(st["latest"], json!("1.0.1"));
    assert_eq!(st["error"], json!(""));
    assert_eq!(st["progress"], json!(0.0));

    let before = h.http.request_count();
    let r = call(&h.ctrl, "update_download", &[]);
    assert_eq!(r["state"], json!("none"));
    thread::sleep(Duration::from_millis(60));
    assert_eq!(h.http.request_count(), before, "feed cũ không được tải");
    assert!(!h.updates.join("Astryx_Setup_1.0.1.exe").exists());
    assert!(!h.updates.join("Astryx_Setup_1.0.1.exe.part").exists());

    let r = call(&h.ctrl, "update_install", &[]);
    assert_eq!(r["state"], json!("none"));
    thread::sleep(Duration::from_millis(60));
    assert!(h
        .launches
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_empty());
    assert_eq!(h.quits.load(Ordering::SeqCst), 0);
}

#[test]
fn download_sai_sha_khong_de_bo_cai_va_chay_lai_duoc() {
    let data = b"INSTALLER-DUNG".to_vec();
    let mut bad = release_newer("1.0.2", &data);
    bad["assets"][0]["digest"] = json!(format!("sha256:{}", "0".repeat(64)));
    let http = FakeHttp::api_ok(&bad, data.clone());
    let h = harness("bad_sha", AppMode::Full, "1.0.1", http.clone(), None);
    check_newer(&h);
    let r = call(&h.ctrl, "update_download", &[]);
    assert_eq!(r["state"], json!("downloading"));
    let st = wait_state(&h.ctrl, &["error"], Duration::from_secs(5));
    assert_eq!(
        st["error"],
        json!("Tệp tải về không khớp SHA-256, đã xoá để an toàn.")
    );
    assert_eq!(st["progress"], json!(0.0));
    let dest = h.updates.join("Astryx_Setup_1.0.2.exe");
    assert!(!dest.exists(), "sai SHA không được để lại bộ cài");
    assert!(!h.updates.join("Astryx_Setup_1.0.2.exe.part").exists());

    let r = call(&h.ctrl, "update_install", &[]);
    assert_eq!(r["state"], json!("error"));
    thread::sleep(Duration::from_millis(60));
    assert!(h
        .launches
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_empty());
    assert_eq!(h.quits.load(Ordering::SeqCst), 0);

    // Sửa feed đúng digest rồi chạy lại từ error -> available -> ready.
    http.set_api(&release_newer("1.0.2", &data));
    call(&h.ctrl, "update_check", &[json!(true)]);
    wait_state(&h.ctrl, &["available"], Duration::from_secs(5));
    let st = run_download(&h);
    assert_eq!(st["state"], json!("ready"));
    assert_eq!(fs::read(&dest).unwrap_or_default(), data);
    let r = call(&h.ctrl, "update_install", &[]);
    assert_eq!(r["state"], json!("installing"));
    wait_for("launcher + quit", Duration::from_secs(5), || {
        h.launches.lock().unwrap_or_else(|e| e.into_inner()).len() == 1
            && h.quits.load(Ordering::SeqCst) == 1
    });
}

#[test]
fn download_loi_mang_khong_de_bo_cai_va_chay_lai_duoc() {
    let data = b"INSTALLER-SAU-LOI-MANG".to_vec();
    let http = FakeHttp::api_ok(&release_newer("1.0.2", &data), data.clone());
    http.fail_asset("mất mạng");
    let h = harness("net_err", AppMode::Full, "1.0.1", http.clone(), None);
    check_newer(&h);
    let r = call(&h.ctrl, "update_download", &[]);
    assert_eq!(r["state"], json!("downloading"));
    let st = wait_state(&h.ctrl, &["error"], Duration::from_secs(5));
    assert_eq!(
        st["error"],
        json!("Không kết nối được GitHub: mất mạng")
    );
    assert_eq!(st["progress"], json!(0.0));
    let dest = h.updates.join("Astryx_Setup_1.0.2.exe");
    assert!(!dest.exists(), "lỗi mạng không được để lại bộ cài");
    assert!(!h.updates.join("Astryx_Setup_1.0.2.exe.part").exists());

    let r = call(&h.ctrl, "update_install", &[]);
    assert_eq!(r["state"], json!("error"));
    thread::sleep(Duration::from_millis(60));
    assert!(h
        .launches
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_empty());
    assert_eq!(h.quits.load(Ordering::SeqCst), 0);

    http.clear_asset_error();
    call(&h.ctrl, "update_check", &[json!(true)]);
    wait_state(&h.ctrl, &["available"], Duration::from_secs(5));
    let st = run_download(&h);
    assert_eq!(st["state"], json!("ready"));
    assert_eq!(fs::read(&dest).unwrap_or_default(), data);
}

#[test]
fn install_file_bi_doi_qua_api_tu_choi_xoa_va_chay_lai() {
    let data = b"INSTALLER-GOC".to_vec();
    let http = FakeHttp::api_ok(&release_newer("1.0.2", &data), data.clone());
    let h = harness("tamper_api", AppMode::Full, "1.0.1", http, None);
    check_newer(&h);
    run_download(&h);
    let path = h.updates.join("Astryx_Setup_1.0.2.exe");
    fs::write(&path, b"tampered").expect("sửa file cài");
    let r = call(&h.ctrl, "update_install", &[]);
    assert_eq!(r["state"], json!("error"));
    assert_eq!(
        r["error"],
        json!("Bộ cài không khớp SHA-256, không chạy để an toàn.")
    );
    assert!(!path.exists(), "file bị đổi phải bị xoá");
    thread::sleep(Duration::from_millis(60));
    assert!(h
        .launches
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_empty());
    assert_eq!(h.quits.load(Ordering::SeqCst), 0);

    // error -> check -> download -> ready rồi cài lại với launcher giả.
    call(&h.ctrl, "update_check", &[json!(true)]);
    wait_state(&h.ctrl, &["available"], Duration::from_secs(5));
    let st = run_download(&h);
    assert_eq!(st["state"], json!("ready"));
    assert_eq!(fs::read(&path).unwrap_or_default(), data);
    let r = call(&h.ctrl, "update_install", &[]);
    assert_eq!(r["state"], json!("installing"));
    wait_for("launcher + quit", Duration::from_secs(5), || {
        h.launches.lock().unwrap_or_else(|e| e.into_inner()).len() == 1
            && h.quits.load(Ordering::SeqCst) == 1
    });
    let launches = h
        .launches
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let want = install_command(
        path.to_string_lossy().as_ref(),
        h.updates.join("install.log").to_string_lossy().as_ref(),
    );
    assert_eq!(launches[0], want);
}

#[test]
fn check_loi_mang_roi_chay_lai_duoc() {
    let data = b"CHECK-RETRY".to_vec();
    let http = FakeHttp::api_err("mất mạng");
    let h = harness("check_retry", AppMode::Full, "1.0.1", http.clone(), None);
    call(&h.ctrl, "update_check", &[json!(true)]);
    let st = wait_state(&h.ctrl, &["error"], Duration::from_secs(5));
    assert_eq!(
        st["error"],
        json!("Không kết nối được GitHub: mất mạng")
    );
    http.set_api(&release_newer("1.0.2", &data));
    call(&h.ctrl, "update_check", &[json!(true)]);
    let st = wait_state(&h.ctrl, &["available"], Duration::from_secs(5));
    assert_eq!(st["latest"], json!("1.0.2"));
}

#[test]
fn set_auto_skip_luu_config_giu_khoa_khac_va_mo_lai() {
    let base = temp_dir("cfg_save");
    let root = base.join("root");
    let data_dir = base.join("data");
    let updates = base.join("updates");
    fs::create_dir_all(&root).expect("root");
    fs::create_dir_all(&data_dir).expect("data");
    fs::create_dir_all(&updates).expect("updates");
    fs::write(root.join("VERSION"), "1.0.1\n").expect("VERSION");
    let seed = json!({
        "ui_skin": "astral",
        "ui_theme": "dark",
        "close_to_tray": false,
        "custom_key": {"keep": 123},
        "update": {
            "auto_check": true,
            "skip_version": "",
            "last_check": 0,
            "notified_version": ""
        }
    });
    fs::write(
        data_dir.join("config.json"),
        serde_json::to_string_pretty(&seed).expect("json"),
    )
    .expect("config.json");

    let http = FakeHttp::new(None, Vec::new());
    let h = harness_at(&root, &data_dir, &updates, AppMode::Full, http.clone());
    let r = call(&h.ctrl, "update_set_auto", &[json!(false)]);
    assert_eq!(r["auto_check"], json!(false));
    let r = call(&h.ctrl, "update_skip", &[json!("v1.2.3")]);
    assert_eq!(r["skip_version"], json!("1.2.3"));
    let info = call(&h.ctrl, "update_info", &[]);
    assert_eq!(info["auto_check"], json!(false));
    assert_eq!(info["skip_version"], json!("1.2.3"));

    let cfg_path = data_dir.join("config.json");
    let cfg: Value = serde_json::from_str(
        &fs::read_to_string(&cfg_path).expect("config.json"),
    )
    .expect("JSON config");
    assert_eq!(cfg["ui_skin"], json!("astral"));
    assert_eq!(cfg["ui_theme"], json!("dark"));
    assert_eq!(cfg["close_to_tray"], json!(false));
    assert_eq!(cfg["custom_key"], json!({"keep": 123}));
    assert_eq!(cfg["update"]["auto_check"], json!(false));
    assert_eq!(cfg["update"]["skip_version"], json!("1.2.3"));
    drop(h);

    // Mở lại cùng thư mục: cấu hình cập nhật còn, khóa khác vẫn còn.
    let h2 = harness_at(&root, &data_dir, &updates, AppMode::Full, http);
    let info2 = call(&h2.ctrl, "update_info", &[]);
    assert_eq!(info2["auto_check"], json!(false));
    assert_eq!(info2["skip_version"], json!("1.2.3"));
    let boot = call(&h2.ctrl, "bootstrap", &[]);
    assert_eq!(boot["cfg"]["ui_skin"], json!("astral"));
    assert_eq!(boot["cfg"]["ui_theme"], json!("dark"));
    assert_eq!(boot["cfg"]["close_to_tray"], json!(false));
    assert_eq!(boot["cfg"]["custom_key"], json!({"keep": 123}));
    assert_eq!(boot["cfg"]["update"]["auto_check"], json!(false));
    assert_eq!(boot["cfg"]["update"]["skip_version"], json!("1.2.3"));
}

#[test]
fn tham_so_update_giong_python() {
    let http = FakeHttp::new(None, Vec::new());
    let h = harness("args", AppMode::Trial, "1.0.1", http, None);

    // Số tham số: giống CPython (tính cả self).
    let e = call_err(&h.ctrl, "update_info", &[json!(1)]);
    assert_eq!(e.name, "TypeError");
    assert_eq!(
        e.message,
        "AstryxJsApi.update_info() takes 1 positional argument but 2 were given"
    );
    for m in ["update_download", "update_cancel", "update_install"] {
        let e = call_err(&h.ctrl, m, &[json!(1)]);
        assert_eq!(e.name, "TypeError", "{m}");
        assert_eq!(
            e.message,
            format!("AstryxJsApi.{m}() takes 1 positional argument but 2 were given")
        );
    }
    let e = call_err(&h.ctrl, "update_check", &[json!(1), json!(2)]);
    assert_eq!(e.name, "TypeError");
    assert_eq!(
        e.message,
        "AstryxJsApi.update_check() takes from 1 to 2 positional arguments but 3 were given"
    );
    let e = call_err(&h.ctrl, "update_set_auto", &[]);
    assert_eq!(e.name, "TypeError");
    assert_eq!(
        e.message,
        "AstryxJsApi.update_set_auto() missing 1 required positional argument: 'on'"
    );
    let e = call_err(&h.ctrl, "update_skip", &[]);
    assert_eq!(e.name, "TypeError");
    assert_eq!(
        e.message,
        "AstryxJsApi.update_skip() missing 1 required positional argument: 'version'"
    );
    let e = call_err(&h.ctrl, "update_set_auto", &[json!(true), json!(false)]);
    assert_eq!(e.name, "TypeError");
    assert_eq!(
        e.message,
        "AstryxJsApi.update_set_auto() takes 2 positional arguments but 3 were given"
    );
    let e = call_err(&h.ctrl, "update_skip", &[json!("1"), json!("2")]);
    assert_eq!(e.name, "TypeError");
    assert_eq!(
        e.message,
        "AstryxJsApi.update_skip() takes 2 positional arguments but 3 were given"
    );

    // Coercion như Python: bool(on) / _norm_ver(str(v or "") .strip()).
    assert_eq!(
        call(&h.ctrl, "update_set_auto", &[json!(null)])["auto_check"],
        json!(false)
    );
    assert_eq!(
        call(&h.ctrl, "update_set_auto", &[json!("false")])["auto_check"],
        json!(true)
    );
    assert_eq!(
        call(&h.ctrl, "update_set_auto", &[json!(0)])["auto_check"],
        json!(false)
    );
    assert_eq!(
        call(&h.ctrl, "update_set_auto", &[json!([])])["auto_check"],
        json!(false)
    );
    for (arg, want) in [
        (json!(null), ""),
        (json!(123), "123"),
        (json!("  v1.2.3 "), "1.2.3"),
        (json!("V2.0"), "2.0"),
        (json!(true), "True"),
        (json!(false), ""),
    ] {
        let r = call(&h.ctrl, "update_skip", &[arg.clone()]);
        assert_eq!(r["skip_version"], json!(want), "arg={arg}");
    }

    // update_check: thiếu/None/0/"" = false; chuỗi khác rỗng/1/object khác rỗng = true.
    let http2 = FakeHttp::new(
        Some(Ok(release_same("1.0.1").to_string().into_bytes())),
        Vec::new(),
    );
    let h2 = harness("args_check", AppMode::Full, "1.0.1", http2, None);
    let r = call(&h2.ctrl, "update_check", &[json!(true)]);
    assert_eq!(r["state"], json!("checking"));
    wait_state(&h2.ctrl, &["none"], Duration::from_secs(5));
    let mut n = h2.http.request_count();
    for arg in [json!(null), json!(0), json!(""), json!(false)] {
        let r = call(&h2.ctrl, "update_check", &[arg.clone()]);
        assert_eq!(r["state"], json!("none"), "arg={arg}");
        thread::sleep(Duration::from_millis(30));
        assert_eq!(h2.http.request_count(), n, "arg={arg} không được gọi mạng");
    }
    for arg in [json!(true), json!(1), json!("x"), json!({"a": 1})] {
        let r = call(&h2.ctrl, "update_check", &[arg.clone()]);
        assert_eq!(r["state"], json!("checking"), "arg={arg}");
        wait_state(&h2.ctrl, &["none"], Duration::from_secs(5));
        let after = h2.http.request_count();
        assert!(after > n, "arg={arg} phải gọi mạng");
        n = after;
    }
}

#[test]
fn ban_thu_khong_tu_kiem_tra_mang_con_day_du_co_cleanup_va_auto() {
    // Bản thử: start không gọi mạng dù auto_delay rất ngắn; bấm tay vẫn chạy.
    let http = FakeHttp::new(
        Some(Ok(release_same("1.0.1").to_string().into_bytes())),
        Vec::new(),
    );
    let h = harness("trial_no_auto", AppMode::Trial, "1.0.1", http, None);
    h.ctrl.start();
    thread::sleep(Duration::from_millis(180));
    assert_eq!(h.http.request_count(), 0, "bản thử không được tự ra mạng");
    call(&h.ctrl, "update_check", &[json!(true)]);
    wait_state(&h.ctrl, &["none"], Duration::from_secs(5));
    assert!(h.http.request_count() >= 1, "bấm tay update_check phải chạy");
    h.ctrl.shutdown();

    // Bản đầy đủ: cleanup lúc khởi động + start_auto.
    let data = b"AUTO-DOWNLOAD".to_vec();
    let release = release_newer("1.0.2", &data);
    let http2 = FakeHttp::api_ok(&release, data);
    let h2 = harness("full_auto", AppMode::Full, "1.0.1", http2, None);
    fs::write(h2.updates.join("Astryx_Setup_1.0.1.exe"), b"old").unwrap();
    fs::write(h2.updates.join("Astryx_Setup_0.9.0.exe"), b"older").unwrap();
    fs::write(h2.updates.join("Astryx_Setup_1.0.2.exe"), b"newer").unwrap();
    fs::write(h2.updates.join("Astryx_Setup_1.0.2.exe.part"), b"part").unwrap();
    fs::write(h2.updates.join("install.log"), b"log").unwrap();
    h2.ctrl.start();
    assert!(!h2.updates.join("Astryx_Setup_1.0.1.exe").exists());
    assert!(!h2.updates.join("Astryx_Setup_0.9.0.exe").exists());
    assert!(!h2.updates.join("Astryx_Setup_1.0.2.exe.part").exists());
    assert!(h2.updates.join("Astryx_Setup_1.0.2.exe").is_file());
    assert_eq!(
        fs::read_to_string(h2.updates.join("install.log")).unwrap_or_default(),
        "log"
    );
    let st = wait_state(&h2.ctrl, &["available"], Duration::from_secs(5));
    assert_eq!(st["latest"], json!("1.0.2"));
    assert!(h2.http.request_count() >= 1);
    // shutdown dừng auto: sau đó không còn request mới.
    let n = h2.http.request_count();
    h2.ctrl.shutdown();
    thread::sleep(Duration::from_millis(150));
    assert_eq!(h2.http.request_count(), n);
}

#[test]
fn version_doc_tu_version_canh_app_fallback_0_0_0() {
    let http = FakeHttp::new(None, Vec::new());
    let base = temp_dir("version_file");
    let root = base.join("root");
    let data_dir = base.join("data");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&data_dir).unwrap();
    fs::write(root.join("VERSION"), "2.3.4\n").unwrap();
    let mut opts = ControllerOptions::new(&root, &data_dir);
    opts.legacy_config = None;
    opts.log_file = None;
    opts.ota = OtaOverrides {
        http: Some(http.clone()),
        ..OtaOverrides::default()
    };
    let ctrl = Controller::with_source(opts, Arc::new(EmptySource)).unwrap();
    assert_eq!(call(&ctrl, "update_info", &[])["current"], json!("2.3.4"));
    drop(ctrl);
    fs::remove_file(root.join("VERSION")).unwrap();
    let mut opts = ControllerOptions::new(&root, &data_dir);
    opts.legacy_config = None;
    opts.log_file = None;
    opts.ota = OtaOverrides {
        http: Some(http),
        ..OtaOverrides::default()
    };
    let ctrl2 = Controller::with_source(opts, Arc::new(EmptySource)).unwrap();
    assert_eq!(call(&ctrl2, "update_info", &[])["current"], json!("0.0.0"));
}

#[test]
fn method_list_co_7_update_va_not_yet_rong() {
    for m in [
        "update_info",
        "update_check",
        "update_download",
        "update_cancel",
        "update_install",
        "update_set_auto",
        "update_skip",
    ] {
        assert!(astryx::backend::IMPLEMENTED.contains(&m), "{m}");
        assert!(!astryx::backend::NOT_YET.contains(&m), "{m}");
    }
    assert!(astryx::backend::NOT_YET.is_empty());
}
