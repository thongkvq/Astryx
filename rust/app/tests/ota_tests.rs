//! Test OTA ban Rust: parity voi `parity/ota.jsonl` (sinh boi
//! `parity/record_ota.py`, doc `ASTRYX_PARITY_OTA` neu co) + cac test rieng
//! (chuyen huong ngoai danh sach, sai kich thuoc, huy, file bi doi, luong nen).

use astryx::ota::launcher::install_command_line;
use astryx::ota::redirect::{follow, OneHop, OneHopResponse, ReadStream, RedirectClient};
use astryx::ota::{
    self, CancelToken, HttpClient, HttpRequest, HttpResponse, OtaError, Updater, UpdaterOptions,
};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashSet, VecDeque};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

static SEQ: AtomicUsize = AtomicUsize::new(1);
static ENV_LOCK: Mutex<()> = Mutex::new(());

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
        .join("ota-tests-tmp");
    let _ = fs::create_dir_all(&base);
    let p = base.join(format!(
        "{}_{}_{}",
        tag,
        std::process::id(),
        SEQ.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("tao thu muc tam");
    p
}

fn hex_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let val = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(b.len() / 2);
    let mut i = 0;
    while i + 1 < b.len() {
        match (val(b[i]), val(b[i + 1])) {
            (Some(a), Some(c)) => out.push((a << 4) | c),
            _ => break,
        }
        i += 2;
    }
    out
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex_encode(&h.finalize())
}

fn parse_chunks(v: Option<&Value>) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let arr = match v.and_then(Value::as_array) {
        Some(a) => a,
        None => return out,
    };
    for c in arr {
        if let Some(s) = c.as_str() {
            out.push(hex_decode(s));
        } else if let Some(o) = c.as_object() {
            let byte = hex_decode(
                o.get("repeat_hex").and_then(Value::as_str).unwrap_or(""),
            )
            .into_iter()
            .next()
            .unwrap_or(0);
            let count = o.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
            out.push(vec![byte; count]);
        }
    }
    out
}

#[derive(Clone)]
struct RespSpec {
    gate: Option<String>,
    open_error: Option<String>,
    status: u16,
    final_url: Option<String>,
    chunks: Vec<Vec<u8>>,
    content_length: Option<u64>,
}

fn parse_resp(v: &Value) -> RespSpec {
    RespSpec {
        gate: v
            .get("gate")
            .and_then(Value::as_str)
            .map(ToString::to_string),
        open_error: v
            .get("open_error")
            .and_then(Value::as_str)
            .map(ToString::to_string),
        status: v.get("status").and_then(Value::as_u64).unwrap_or(200) as u16,
        final_url: v
            .get("final_url")
            .and_then(Value::as_str)
            .map(ToString::to_string),
        chunks: parse_chunks(v.get("chunks")),
        content_length: v.get("content_length").and_then(Value::as_u64),
    }
}

fn spec(
    status: u16,
    final_url: Option<&str>,
    chunks: Vec<Vec<u8>>,
    gate: Option<&str>,
    open_error: Option<&str>,
) -> RespSpec {
    RespSpec {
        gate: gate.map(ToString::to_string),
        open_error: open_error.map(ToString::to_string),
        status,
        final_url: final_url.map(ToString::to_string),
        chunks,
        content_length: None,
    }
}

#[derive(Default)]
struct Gates {
    released: Mutex<HashSet<String>>,
    cv: Condvar,
}

impl Gates {
    fn release(&self, name: &str) {
        let mut g = match self.released.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        g.insert(name.to_string());
        self.cv.notify_all();
    }

    /// Cho gate duoc tha hoac token bi huy (poll 2ms de thay token).
    fn wait(&self, name: &str, cancel: Option<&CancelToken>) -> bool {
        loop {
            {
                let g = match self.released.lock() {
                    Ok(g) => g,
                    Err(p) => p.into_inner(),
                };
                if g.contains(name) {
                    return true;
                }
            }
            if cancel.map(|c| c.is_cancelled()).unwrap_or(false) {
                return false;
            }
            let g = match self.released.lock() {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
            let g2 = match self
                .cv
                .wait_timeout(g, Duration::from_millis(2))
            {
                Ok((g, _)) => g,
                Err(p) => p.into_inner().0,
            };
            drop(g2);
        }
    }
}

struct FakeResponse {
    status: u16,
    final_url: String,
    chunks: Vec<Vec<u8>>,
    idx: usize,
    off: usize,
    content_length: Option<u64>,
    cancel: Option<CancelToken>,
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
        if let Some(c) = &self.cancel {
            if c.is_cancelled() {
                return Err(OtaError::cancelled("Đã huỷ."));
            }
        }
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if self.idx >= self.chunks.len() {
                return Ok(0);
            }
            let clen = self.chunks[self.idx].len();
            if self.off >= clen {
                self.idx += 1;
                self.off = 0;
                continue;
            }
            // Giong _Resp cua Python: chi doc tu chunk hien tai, khong gop chunk sau.
            let n = (clen - self.off).min(buf.len());
            buf[..n].copy_from_slice(&self.chunks[self.idx][self.off..self.off + n]);
            self.off += n;
            if self.off >= clen {
                self.idx += 1;
                self.off = 0;
            }
            return Ok(n);
        }
    }
}

struct FakeHttp {
    responses: Mutex<VecDeque<RespSpec>>,
    requests: Mutex<Vec<Value>>,
    gates: Arc<Gates>,
}

impl FakeHttp {
    fn new(specs: Vec<RespSpec>, gates: Arc<Gates>) -> Arc<Self> {
        Arc::new(Self {
            responses: Mutex::new(specs.into()),
            requests: Mutex::new(Vec::new()),
            gates,
        })
    }

    fn request_log(&self) -> Vec<Value> {
        match self.requests.lock() {
            Ok(g) => g.clone(),
            Err(p) => p.into_inner().clone(),
        }
    }

    fn request_count(&self) -> usize {
        match self.requests.lock() {
            Ok(g) => g.len(),
            Err(p) => p.into_inner().len(),
        }
    }
}

impl HttpClient for FakeHttp {
    fn get(&self, req: &HttpRequest) -> Result<Box<dyn HttpResponse>, OtaError> {
        let mut hmap = Map::new();
        for (k, v) in &req.headers {
            hmap.insert(k.to_lowercase(), Value::String(v.clone()));
        }
        let rec = json!({
            "url": req.url,
            "method": "GET",
            "headers": Value::Object(hmap),
            "timeout": req.timeout.as_secs(),
        });
        {
            let mut g = match self.requests.lock() {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
            g.push(rec);
        }
        let spec = {
            let mut g = match self.responses.lock() {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
            g.pop_front()
        };
        let spec = match spec {
            Some(s) => s,
            None => return Err(OtaError::transport("fake: hết phản hồi")),
        };
        if let Some(g) = &spec.gate {
            if !self.gates.wait(g, req.cancel.as_ref()) {
                return Err(OtaError::cancelled("Đã huỷ."));
            }
        }
        if let Some(e) = &spec.open_error {
            return Err(OtaError::transport(e.clone()));
        }
        let final_url = spec.final_url.unwrap_or_else(|| req.url.clone());
        Ok(Box::new(FakeResponse {
            status: spec.status,
            final_url,
            chunks: spec.chunks,
            idx: 0,
            off: 0,
            content_length: spec.content_length,
            cancel: req.cancel.clone(),
        }))
    }
}

fn err_type(e: &OtaError) -> &'static str {
    if e.cancelled {
        "OtaCancelled"
    } else {
        "OtaError"
    }
}

fn basename(p: &Path) -> String {
    p.file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn list_names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

// ------------------------------------------------------------- parity replay --

fn replay_pure(f: &str, args: &Value) -> Option<Value> {
    match f {
        "parse_version" => {
            let r = ota::parse_version_value(&args["tag"]);
            Some(match r {
                Ok(v) => json!({"ok": true, "value": [v.0, v.1, v.2]}),
                Err(e) => json!({"ok": false, "type": "ValueError", "message": e.message}),
            })
        }
        "is_newer" => Some(json!({
            "ok": true,
            "value": ota::is_newer_value(&args["latest"], &args["current"]),
        })),
        "pick_asset" => {
            let v = ota::pick_asset_value(&args["release"], &args["version"]);
            Some(match v {
                Some(a) => json!({"ok": true, "value": a}),
                None => json!({"ok": true, "value": Value::Null}),
            })
        }
        "parse_digest" => Some(json!({
            "ok": true,
            "value": ota::parse_digest(&args["asset"]),
        })),
        "allowed_url" => Some(json!({
            "ok": true,
            "value": ota::allowed_url_value(&args["url"]),
        })),
        "summarize_release" => {
            let s = ota::summarize_release_value(&args["release"], &args["current"]);
            Some(json!({"ok": true, "value": s.to_value()}))
        }
        "install_command" => {
            let path = args["path"].as_str().unwrap_or("");
            let log = args["log"].as_str().unwrap_or("");
            Some(json!({"ok": true, "value": ota::install_command(path, log)}))
        }
        "fill_cfg" => {
            let mut cfg = args["cfg"].clone();
            let u = ota::fill_cfg(&mut cfg);
            Some(json!({"ok": true, "value": u, "cfg": cfg}))
        }
        _ => None,
    }
}

fn replay_updates_dir(args: &Value) -> Value {
    let _g = match ENV_LOCK.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    };
    let old_la = env::var_os("LOCALAPPDATA");
    // `Path.home()`: HOME tren Linux, USERPROFILE tren Windows.
    let home_var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let old_home = env::var_os(home_var);
    let td = temp_dir("updir");
    let a = td.join("a");
    let h = td.join("h");
    let _ = fs::create_dir_all(&a);
    let _ = fs::create_dir_all(&h);
    match args["localappdata"].as_str().unwrap_or("unset") {
        "set" => env::set_var("LOCALAPPDATA", &a),
        "empty" => env::set_var("LOCALAPPDATA", ""),
        _ => env::remove_var("LOCALAPPDATA"),
    }
    env::set_var(home_var, &h);
    let out = match ota::updates_dir() {
        Ok(d) => {
            let rel = match d.strip_prefix(&td) {
                Ok(r) => r.to_string_lossy().replace('\\', "/"),
                Err(_) => d.to_string_lossy().to_string(),
            };
            json!({"ok": true, "value": rel, "exists": d.is_dir()})
        }
        Err(e) => json!({"ok": false, "type": "OSError", "message": e.to_string()}),
    };
    match old_la {
        Some(v) => env::set_var("LOCALAPPDATA", v),
        None => env::remove_var("LOCALAPPDATA"),
    }
    match old_home {
        Some(v) => env::set_var(home_var, v),
        None => env::remove_var(home_var),
    }
    let _ = fs::remove_dir_all(&td);
    out
}

fn replay_cleanup(args: &Value) -> Value {
    let td = temp_dir("clean");
    let entries = args["entries"].as_array().cloned().unwrap_or_default();
    for e in entries {
        let name = e["name"].as_str().unwrap_or("");
        let kind = e["kind"].as_str().unwrap_or("file");
        let p = td.join(name);
        if kind == "dir" {
            let _ = fs::create_dir_all(&p);
        } else {
            if let Some(parent) = p.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(&p, b"x");
        }
    }
    let removed = ota::cleanup(&td, args["current"].as_str().unwrap_or(""));
    let mut removed_names: Vec<String> = removed
        .iter()
        .map(|p| basename(p))
        .collect();
    removed_names.sort();
    let left = list_names(&td);
    let _ = fs::remove_dir_all(&td);
    json!({"ok": true, "value": {"removed": removed_names, "left": left}})
}

fn replay_fetch(args: &Value) -> Value {
    let timeout = args["timeout"].as_u64().unwrap_or(15);
    let gates = Arc::new(Gates::default());
    let fake = FakeHttp::new(vec![parse_resp(&args["response"])], gates);
    let res = ota::fetch_latest(&*fake, Duration::from_secs(timeout));
    let requests = fake.request_log();
    match res {
        Ok(v) => json!({"ok": true, "value": v, "requests": requests}),
        Err(e) => json!({
            "ok": false,
            "type": err_type(&e),
            "message": e.message,
            "requests": requests,
        }),
    }
}

fn replay_download(args: &Value) -> Value {
    let td = temp_dir("dl");
    let dest = td.join(args["dest"].as_str().unwrap_or("out.exe"));
    let url = args["url"].as_str().unwrap_or("");
    let sha = args["sha256"].as_str().unwrap_or("");
    let size = args["size"].as_i64().unwrap_or(0);
    let cancel = CancelToken::new();
    if args["initial_cancel"].as_bool().unwrap_or(false) {
        cancel.cancel();
    }
    let cancel_after = args["cancel_after"].as_str().map(ToString::to_string);
    let want_progress = args["progress"].as_bool().unwrap_or(false);
    let gates = Arc::new(Gates::default());
    let fake = FakeHttp::new(vec![parse_resp(&args["response"])], gates);
    let progress_rec: Arc<Mutex<Vec<Vec<u64>>>> = Arc::new(Mutex::new(Vec::new()));
    let record_progress = want_progress || cancel_after.is_some();
    let mut cb = {
        let pr = Arc::clone(&progress_rec);
        let c = cancel.clone();
        let ca = cancel_after.clone();
        let mut fired = false;
        move |done: u64, total: u64| {
            if record_progress {
                if let Ok(mut g) = pr.lock() {
                    g.push(vec![done, total]);
                }
            }
            match ca.as_deref() {
                Some("initial") => {
                    if done == 0 {
                        c.cancel();
                    }
                }
                Some("first_data") => {
                    if done > 0 && !fired {
                        fired = true;
                        c.cancel();
                    }
                }
                Some(rest) => {
                    if let Some(ns) = rest.strip_prefix("bytes:") {
                        if let Ok(n) = ns.parse::<u64>() {
                            if done >= n {
                                c.cancel();
                            }
                        }
                    }
                }
                None => {}
            }
        }
    };
    let res = ota::download(
        &*fake,
        url,
        &dest,
        sha,
        size,
        Some(&mut cb),
        Some(&cancel),
    );
    let files = list_names(&td);
    let progress = match progress_rec.lock() {
        Ok(g) => g.clone(),
        Err(p) => p.into_inner().clone(),
    };
    let requests = fake.request_log();
    let dest_sha = fs::read(&dest).ok().map(|b| sha256_hex(&b));
    let _ = fs::remove_dir_all(&td);
    match res {
        Ok(returned) => {
            let mut out = json!({
                "ok": true,
                "value": basename(&returned),
                "files": files,
                "progress": progress,
                "requests": requests,
            });
            if let Some(h) = dest_sha {
                out["dest_sha256"] = Value::String(h);
            }
            out
        }
        Err(e) => json!({
            "ok": false,
            "type": err_type(&e),
            "message": e.message,
            "files": files,
            "progress": progress,
            "requests": requests,
        }),
    }
}

fn wait_until<F: Fn() -> bool>(cond: F, timeout: Duration, what: &str) {
    let end = Instant::now() + timeout;
    while Instant::now() < end {
        if cond() {
            return;
        }
        thread::sleep(Duration::from_millis(2));
    }
    panic!("het gio cho: {what}");
}

fn replay_updater(args: &Value) -> Value {
    let current = args["current"].as_str().unwrap_or("");
    let cfg = args["cfg"].clone();
    let quit_delay = args["quit_delay"].as_f64().unwrap_or(0.05);
    let clock = Arc::new(Mutex::new(args["clock"].as_f64().unwrap_or(0.0)));
    let gates = Arc::new(Gates::default());
    let specs: Vec<RespSpec> = args["http"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(parse_resp)
        .collect();
    let fake = FakeHttp::new(specs, Arc::clone(&gates));
    let updir = temp_dir("upd");
    let logs: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let notifies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let saves = Arc::new(AtomicUsize::new(0));
    let quits = Arc::new(AtomicUsize::new(0));
    let launches: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let launcher_error = args
        .get("launcher_error")
        .and_then(Value::as_str)
        .map(ToString::to_string);

    let save_cb = {
        let saves = Arc::clone(&saves);
        Arc::new(move |_: &Value| -> Result<(), String> {
            saves.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }) as Arc<ota::updater::SaveCfgFn>
    };
    let log_cb = {
        let logs = Arc::clone(&logs);
        Arc::new(move |m: &str| {
            if let Ok(mut g) = logs.lock() {
                g.push(m.to_string());
            }
        }) as Arc<ota::updater::LogFn>
    };
    let notify_cb = {
        let notifies = Arc::clone(&notifies);
        Arc::new(move |m: &str| -> Result<(), String> {
            if let Ok(mut g) = notifies.lock() {
                g.push(m.to_string());
            }
            Ok(())
        }) as Arc<ota::updater::NotifyFn>
    };
    let quit_cb = {
        let quits = Arc::clone(&quits);
        Arc::new(move || -> Result<(), String> {
            quits.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }) as Arc<ota::updater::QuitFn>
    };
    let launch_cb = {
        let launches = Arc::clone(&launches);
        let launcher_error = launcher_error.clone();
        Arc::new(move |cmd: &[String]| -> Result<(), OtaError> {
            if let Ok(mut g) = launches.lock() {
                g.push(cmd.to_vec());
            }
            if let Some(e) = &launcher_error {
                return Err(OtaError::new(e.clone()));
            }
            Ok(())
        }) as Arc<ota::updater::LauncherFn>
    };
    let dir_cb = {
        let updir = updir.clone();
        Arc::new(move || -> std::io::Result<PathBuf> { Ok(updir.clone()) })
            as Arc<ota::updater::DirFn>
    };
    let clock_cb = {
        let clock = Arc::clone(&clock);
        Arc::new(move || -> f64 {
            match clock.lock() {
                Ok(g) => *g,
                Err(p) => *p.into_inner(),
            }
        }) as Arc<ota::updater::ClockFn>
    };
    let opts = UpdaterOptions {
        save_cfg: Some(save_cb),
        log: Some(log_cb),
        notify: Some(notify_cb),
        quit_cb: Some(quit_cb),
        launcher: Some(launch_cb),
        http: Some(fake.clone() as Arc<dyn HttpClient>),
        dir_fn: Some(dir_cb),
        clock: Some(clock_cb),
        quit_delay,
        ..Default::default()
    };
    let up = Updater::new(current, cfg, opts);
    let mut steps: Vec<Value> = Vec::new();
    let ops = args["ops"].as_array().cloned().unwrap_or_default();
    for opv in ops {
        let name = opv["op"].as_str().unwrap_or("");
        match name {
            "info" => steps.push(json!({"op": "info", "value": up.info()})),
            "telemetry" => steps.push(json!({"op": "telemetry", "value": up.telemetry()})),
            "check" => {
                let force = opv["force"].as_bool().unwrap_or(false);
                steps.push(json!({"op": "check", "value": up.check(force)}));
            }
            "download" => steps.push(json!({"op": "download", "value": up.download()})),
            "cancel" => steps.push(json!({"op": "cancel", "value": up.cancel()})),
            "install" => steps.push(json!({"op": "install", "value": up.install()})),
            "set_auto" => {
                let on = opv["on"].as_bool().unwrap_or(false);
                steps.push(json!({"op": "set_auto", "value": up.set_auto(on)}));
            }
            "skip" => {
                let v = opv["version"].as_str().unwrap_or("");
                steps.push(json!({"op": "skip", "value": up.skip(v)}));
            }
            "release" => gates.release(opv["gate"].as_str().unwrap_or("")),
            "set_clock" => {
                let v = opv["value"].as_f64().unwrap_or(0.0);
                match clock.lock() {
                    Ok(mut g) => *g = v,
                    Err(p) => *p.into_inner() = v,
                }
            }
            "wait_state" => {
                let states: Vec<String> = opv["states"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|v| v.as_str().map(ToString::to_string))
                    .collect();
                let timeout = opv["timeout"].as_f64().unwrap_or(3.0);
                wait_until(
                    || {
                        let st = up.info();
                        st["state"]
                            .as_str()
                            .map(|s| states.iter().any(|x| x == s))
                            .unwrap_or(false)
                    },
                    Duration::from_secs_f64(timeout.max(0.01)),
                    "wait_state",
                );
                steps.push(json!({"op": "wait_state", "ok": true}));
            }
            "wait_quit" => {
                let count = opv["count"].as_u64().unwrap_or(1) as usize;
                let timeout = opv["timeout"].as_f64().unwrap_or(3.0);
                wait_until(
                    || quits.load(Ordering::SeqCst) >= count,
                    Duration::from_secs_f64(timeout.max(0.01)),
                    "wait_quit",
                );
                steps.push(json!({"op": "wait_quit", "ok": true}));
            }
            "wait_idle" => {
                let timeout = opv["timeout"].as_f64().unwrap_or(3.0);
                wait_until(
                    || {
                        let st = up.info();
                        let s = st["state"].as_str().unwrap_or("");
                        !matches!(s, "checking" | "downloading" | "installing")
                            && up.is_idle()
                    },
                    Duration::from_secs_f64(timeout.max(0.01)),
                    "wait_idle",
                );
                steps.push(json!({"op": "wait_idle", "ok": true}));
            }
            "wait_requests" => {
                let count = opv["count"].as_u64().unwrap_or(1) as usize;
                let timeout = opv["timeout"].as_f64().unwrap_or(3.0);
                wait_until(
                    || fake.request_count() >= count,
                    Duration::from_secs_f64(timeout.max(0.01)),
                    "wait_requests",
                );
                steps.push(json!({"op": "wait_requests", "ok": true}));
            }
            "remove_file" => {
                let name = opv["name"].as_str().unwrap_or("");
                let _ = fs::remove_file(updir.join(name));
            }
            "tamper_file" => {
                let name = opv["name"].as_str().unwrap_or("");
                let data = hex_decode(opv["content_hex"].as_str().unwrap_or(""));
                let _ = fs::write(updir.join(name), data);
            }
            other => panic!("op la: {other}"),
        }
    }
    up.stop();
    let updir_s = updir.to_string_lossy().to_string();
    let norm = |s: &str| s.replace(&updir_s, "{DIR}").replace("{DIR}\\", "{DIR}/");
    let logs_v: Vec<String> = match logs.lock() {
        Ok(g) => g.iter().map(|s| norm(s)).collect(),
        Err(p) => p.into_inner().iter().map(|s| norm(s)).collect(),
    };
    let notifies_v: Vec<String> = match notifies.lock() {
        Ok(g) => g.clone(),
        Err(p) => p.into_inner().clone(),
    };
    let launches_v: Vec<Vec<String>> = match launches.lock() {
        Ok(g) => g
            .iter()
            .map(|cmd| cmd.iter().map(|s| norm(s)).collect())
            .collect(),
        Err(p) => p
            .into_inner()
            .iter()
            .map(|cmd| cmd.iter().map(|s| norm(s)).collect())
            .collect(),
    };
    let final_info = up.info();
    let final_telemetry = up.telemetry();
    let final_cfg = up.cfg_snapshot();
    let files = list_names(&updir);
    let requests = fake.request_log();
    let _ = fs::remove_dir_all(&updir);
    json!({
        "steps": steps,
        "final": {
            "info": final_info,
            "telemetry": final_telemetry,
            "cfg": final_cfg,
            "logs": logs_v,
            "notifies": notifies_v,
            "saves": saves.load(Ordering::SeqCst),
            "launches": launches_v,
            "quits": quits.load(Ordering::SeqCst),
            "files": files,
        },
        "requests": requests,
    })
}

fn replay_case(case: &Value) -> Value {
    let f = case["fn"].as_str().unwrap_or("");
    let args = &case["args"];
    if let Some(v) = replay_pure(f, args) {
        return v;
    }
    match f {
        "updates_dir" => replay_updates_dir(args),
        "cleanup" => replay_cleanup(args),
        "fetch_latest" => replay_fetch(args),
        "download" => replay_download(args),
        "updater" => replay_updater(args),
        other => panic!("fn la: {other}"),
    }
}

/// Fixture Python ghi User-Agent theo `VERSION` 1.2.3 cua repo; ban Rust lay
/// `VERSION` canh exe / fallback version Cargo (khac co chu y).
fn normalize_expected_user_agent(v: &mut Value) {
    match v {
        Value::Object(map) => {
            for (k, val) in map.iter_mut() {
                if k.eq_ignore_ascii_case("user-agent") {
                    if val.as_str().map(|s| s.starts_with("Astryx-Updater/")) == Some(true) {
                        *val = Value::String(format!("Astryx-Updater/{}", ota::app_version()));
                    }
                } else {
                    normalize_expected_user_agent(val);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                normalize_expected_user_agent(item);
            }
        }
        _ => {}
    }
}

#[test]
fn parity_ota() {
    let path = env::var("ASTRYX_PARITY_OTA").unwrap_or_else(|_| {
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../parity/ota.jsonl").to_string()
    });
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("doc {path}: {e}"));
    let mut total = 0usize;
    let mut failed = 0usize;
    let mut details: Vec<String> = Vec::new();
    for (lineno, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let case: Value =
            serde_json::from_str(line).unwrap_or_else(|e| panic!("dong {}: {e}", lineno + 1));
        let got = replay_case(&case);
        let want = &case["out"];
        let mut expected = want.clone();
        normalize_expected_user_agent(&mut expected);
        total += 1;
        if got != expected {
            failed += 1;
            if details.len() < 25 {
                details.push(format!(
                    "dong {} ({}):\n  args={}\n  mong doi={}\n  nhan duoc={}\n  khac o={}",
                    lineno + 1,
                    case["fn"],
                    short(&case["args"]),
                    short(&expected),
                    short(&got),
                    first_diff(&expected, &got, "")
                ));
            }
        }
    }
    if failed > 0 {
        panic!(
            "parity_ota: {failed}/{total} ca sai (file {path})\n{}",
            details.join("\n")
        );
    }
    assert!(total >= 150, "can it nhat 150 ca, co {total} trong {path}");
}

/// Khac nhau dau tien giua hai JSON, de doc duoc khi `short` cat bot.
fn first_diff(want: &Value, got: &Value, at: &str) -> String {
    match (want, got) {
        (Value::Object(a), Value::Object(b)) if a.len() == b.len() => a
            .iter()
            .find(|(k, v)| b.get(*k) != Some(*v))
            .map(|(k, v)| first_diff(v, b.get(k).unwrap_or(&Value::Null), &format!("{at}.{k}")))
            .unwrap_or_default(),
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => (0..a.len())
            .find(|&i| a[i] != b[i])
            .map(|i| first_diff(&a[i], &b[i], &format!("{at}[{i}]")))
            .unwrap_or_default(),
        _ => format!("{at}: {} != {}", short(want), short(got)),
    }
}

fn short(v: &Value) -> String {
    let s = v.to_string();
    if s.chars().count() > 500 {
        let t: String = s.chars().take(500).collect();
        format!("{t}...")
    } else {
        s
    }
}

// ---------------------------------------------------- test rieng yeu cau 7 --

struct OneHopFake {
    calls: Mutex<Vec<String>>,
    replies: Mutex<VecDeque<OneHopResponse>>,
}

impl OneHop for OneHopFake {
    fn request(&self, req: &HttpRequest) -> Result<OneHopResponse, OtaError> {
        if let Ok(mut g) = self.calls.lock() {
            g.push(req.url.clone());
        }
        let r = match self.replies.lock() {
            Ok(mut g) => g.pop_front(),
            Err(p) => p.into_inner().pop_front(),
        };
        r.ok_or_else(|| OtaError::transport("fake: hết phản hồi"))
    }
}

struct EmptyRead;

impl ReadStream for EmptyRead {
    fn read(&mut self, _buf: &mut [u8]) -> Result<usize, OtaError> {
        Ok(0)
    }
}

fn one_hop_redirect(status: u16, location: &str) -> OneHopResponse {
    OneHopResponse {
        status,
        location: Some(location.to_string()),
        content_length: None,
        body: Box::new(EmptyRead),
    }
}

#[test]
fn redirect_to_foreign_host_blocked_before_connect() {
    let one = OneHopFake {
        calls: Mutex::new(Vec::new()),
        replies: Mutex::new(VecDeque::from(vec![one_hop_redirect(
            302,
            "https://evil.example/payload.exe",
        )])),
    };
    let start = "https://github.com/thongkvq/Astryx/releases/download/v1.0.2/Astryx_Setup_1.0.2.exe";
    let req = HttpRequest::new(start, Duration::from_secs(15));
    let resp = follow(&one, &req, 10).expect("follow phai tra phan hoi gia");
    assert_eq!(resp.status(), 302);
    assert_eq!(resp.final_url(), "https://evil.example/payload.exe");
    let calls = one.calls.lock().unwrap().clone();
    assert_eq!(calls, vec![start.to_string()], "khong duoc noi toi host la");

    // Qua download(): cung bi chan truoc khi noi, bao dung thong diep Python.
    let one2 = OneHopFake {
        calls: Mutex::new(Vec::new()),
        replies: Mutex::new(VecDeque::from(vec![one_hop_redirect(
            302,
            "https://evil.example/payload.exe",
        )])),
    };
    let client = RedirectClient::new(one2);
    let td = temp_dir("redirect");
    let dest = td.join("Astryx_Setup_1.0.2.exe");
    let data = b"abc";
    let err = ota::download(
        &client,
        start,
        &dest,
        &sha256_hex(data),
        data.len() as i64,
        None,
        None,
    )
    .expect_err("phai tu choi");
    assert_eq!(
        err.message,
        "Đường dẫn tải bị chuyển sang host không hợp lệ, đã huỷ."
    );
    assert_eq!(
        client.inner().calls.lock().unwrap().clone(),
        vec![start.to_string()]
    );
    assert!(list_names(&td).is_empty());
    let _ = fs::remove_dir_all(&td);
}

#[test]
fn download_body_shorter_or_longer_than_declared() {
    let td = temp_dir("size");
    let data = b"hello world";
    let sha = sha256_hex(data);
    let gates = Arc::new(Gates::default());
    let url = "https://github.com/x/Astryx_Setup_1.0.2.exe";

    // Than ngan hon khai bao.
    let fake = FakeHttp::new(
        vec![spec(200, None, vec![data.to_vec()], None, None)],
        Arc::clone(&gates),
    );
    let dest = td.join("short.exe");
    let err = ota::download(
        &*fake,
        url,
        &dest,
        &sha,
        data.len() as i64 + 5,
        None,
        None,
    )
    .expect_err("phai bao thieu");
    assert_eq!(err.message, "Tệp tải về sai kích thước, đã xoá.");
    assert!(!dest.exists());
    assert!(!td.join("short.exe.part").exists());

    // Than dai hon khai bao.
    let fake = FakeHttp::new(
        vec![spec(200, None, vec![data.to_vec()], None, None)],
        Arc::clone(&gates),
    );
    let dest = td.join("long.exe");
    let err = ota::download(
        &*fake,
        url,
        &dest,
        &sha,
        (data.len() as i64) - 5,
        None,
        None,
    )
    .expect_err("phai bao thua");
    assert_eq!(err.message, "Tệp tải về sai kích thước, đã xoá.");
    assert!(!dest.exists());
    assert!(!td.join("long.exe.part").exists());
    let _ = fs::remove_dir_all(&td);
}

#[test]
fn download_cancel_midway_removes_part() {
    let td = temp_dir("cancel");
    let part1 = vec![b'a'; 1024];
    let part2 = vec![b'b'; 1024];
    let mut all = part1.clone();
    all.extend_from_slice(&part2);
    let gates = Arc::new(Gates::default());
    let fake = FakeHttp::new(
        vec![spec(200, None, vec![part1, part2], None, None)],
        gates,
    );
    let dest = td.join("Astryx_Setup_1.0.2.exe");
    let cancel = CancelToken::new();
    let mut progress = Vec::new();
    let mut cb = |done: u64, total: u64| {
        progress.push((done, total));
        if done > 0 {
            cancel.cancel();
        }
    };
    let err = ota::download(
        &*fake,
        "https://github.com/x/Astryx_Setup_1.0.2.exe",
        &dest,
        &sha256_hex(&all),
        all.len() as i64,
        Some(&mut cb),
        Some(&cancel),
    )
    .expect_err("phai huy");
    assert!(err.cancelled);
    assert_eq!(err.message, "Đã huỷ tải bộ cài.");
    assert!(!dest.exists());
    assert!(!td.join("Astryx_Setup_1.0.2.exe.part").exists());
    assert_eq!(progress.first().copied(), Some((0, all.len() as u64)));
    assert!(progress.iter().any(|(d, _)| *d > 0));
    let _ = fs::remove_dir_all(&td);
}

fn wait_idle_state(up: &Updater, timeout: Duration) {
    wait_until(
        || {
            let st = up.state().state;
            !matches!(st.as_str(), "checking" | "downloading" | "installing") && up.is_idle()
        },
        timeout,
        "idle",
    );
}

fn release_json(version: &str, data: &[u8], url: &str) -> Value {
    json!({
        "tag_name": format!("v{version}"),
        "name": format!("Astryx {version}"),
        "body": "Ghi chú",
        "html_url": format!("https://github.com/thongkvq/Astryx/releases/tag/v{version}"),
        "published_at": "2026-12-20T00:00:00Z",
        "assets": [{
            "name": format!("Astryx_Setup_{version}.exe"),
            "size": data.len(),
            "browser_download_url": url,
            "digest": format!("sha256:{}", sha256_hex(data)),
        }],
    })
}

fn body_chunks(v: &Value) -> Vec<Vec<u8>> {
    vec![serde_json::to_vec(v).unwrap_or_default()]
}

fn make_updater(
    current: &str,
    cfg: Value,
    specs: Vec<RespSpec>,
    gates: Arc<Gates>,
    dir: PathBuf,
    launches: Arc<Mutex<Vec<Vec<String>>>>,
) -> (Updater, Arc<FakeHttp>) {
    let fake = FakeHttp::new(specs, gates);
    let log_cb: Arc<ota::updater::LogFn> = Arc::new(|_m: &str| {});
    let launcher_cb = {
        let launches = Arc::clone(&launches);
        Arc::new(move |cmd: &[String]| -> Result<(), OtaError> {
            if let Ok(mut g) = launches.lock() {
                g.push(cmd.to_vec());
            }
            Ok(())
        }) as Arc<ota::updater::LauncherFn>
    };
    let dir_cb = {
        let dir = dir.clone();
        Arc::new(move || -> std::io::Result<PathBuf> { Ok(dir.clone()) })
            as Arc<ota::updater::DirFn>
    };
    let opts = UpdaterOptions {
        log: Some(log_cb),
        launcher: Some(launcher_cb),
        http: Some(fake.clone() as Arc<dyn HttpClient>),
        dir_fn: Some(dir_cb),
        quit_delay: 0.02,
        ..Default::default()
    };
    (Updater::new(current, cfg, opts), fake)
}

/// Dua updater toi state "ready" voi file cai that, dung launcher tuy y.
fn ready_updater_with_launcher<F>(td: &Path, data: &[u8], launcher_fn: F) -> (Updater, PathBuf)
where
    F: Fn(&[String]) -> Result<(), OtaError> + Send + Sync + 'static,
{
    let url = "https://github.com/thongkvq/Astryx/releases/download/v1.0.2/Astryx_Setup_1.0.2.exe";
    let release = release_json("1.0.2", data, url);
    let gates = Arc::new(Gates::default());
    let specs = vec![
        spec(200, None, body_chunks(&release), None, None),
        spec(200, None, vec![data.to_vec()], None, None),
    ];
    let fake = FakeHttp::new(specs, gates);
    let mut cfg = json!({});
    ota::fill_cfg(&mut cfg);
    let log_cb: Arc<ota::updater::LogFn> = Arc::new(|_m: &str| {});
    let dir_cb = {
        let td = td.to_path_buf();
        Arc::new(move || -> std::io::Result<PathBuf> { Ok(td.clone()) })
            as Arc<ota::updater::DirFn>
    };
    let opts = UpdaterOptions {
        log: Some(log_cb),
        launcher: Some(Arc::new(launcher_fn) as Arc<ota::updater::LauncherFn>),
        http: Some(fake as Arc<dyn HttpClient>),
        dir_fn: Some(dir_cb),
        quit_delay: 0.02,
        ..Default::default()
    };
    let up = Updater::new("1.0.1", cfg, opts);
    up.check(true);
    wait_idle_state(&up, Duration::from_secs(3));
    assert_eq!(up.state().state, "available");
    up.download();
    wait_idle_state(&up, Duration::from_secs(3));
    assert_eq!(up.state().state, "ready");
    let path = td.join("Astryx_Setup_1.0.2.exe");
    (up, path)
}

#[test]
fn ota_update_save_keeps_newest_value_and_bootstrap_only_reads() {
    use astryx::backend::{files::NoPicker, previews::SampleSource, Controller, ControllerOptions};

    let deadline = Duration::from_secs(3);
    let (saving_old, old_started) = mpsc::channel();
    let (release_old, old_may_finish) = mpsc::channel();
    let old_may_finish = Mutex::new(old_may_finish);
    let saved = Arc::new(Mutex::new(Vec::new()));
    let saves = Arc::clone(&saved);
    let opts = UpdaterOptions {
        save_cfg: Some(Arc::new(move |cfg| {
            let auto = cfg["update"]["auto_check"].as_bool().unwrap();
            if auto {
                saving_old.send(()).unwrap();
                old_may_finish.lock().unwrap().recv_timeout(deadline).unwrap();
            }
            saves.lock().unwrap().push(auto);
            Ok(())
        })),
        ..Default::default()
    };
    let up = Updater::new("1.0.1", json!({}), opts);
    thread::scope(|scope| {
        let old = scope.spawn(|| up.set_auto(true));
        old_started.recv_timeout(deadline).unwrap();
        let (saved_new, new_finished) = mpsc::channel();
        let up_ref = &up;
        let new = scope.spawn(move || {
            up_ref.set_auto(false);
            saved_new.send(()).unwrap();
        });
        wait_until(
            || up.cfg_snapshot()["update"]["auto_check"] == false,
            deadline,
            "updater nhan auto_check moi",
        );
        let new_overtook_old = new_finished.recv_timeout(Duration::from_millis(300)).is_ok();
        release_old.send(()).unwrap();
        old.join().unwrap();
        new.join().unwrap();
        assert!(!new_overtook_old);
    });
    assert_eq!(*saved.lock().unwrap(), [true, false]);

    let td = temp_dir("bootstrap_update");
    let opts = ControllerOptions::new(repo_root(), &td).with_legacy_config(None);
    let ctrl = Controller::with_source(opts, Arc::new(SampleSource::new())).unwrap();
    ctrl.set_picker(Arc::new(NoPicker));
    ctrl.update_set_auto(false);
    let revision = ctrl.turzx_config_revision();
    let bootstrap = ctrl.get_bootstrap().unwrap();
    assert_eq!(bootstrap["cfg"]["update"], ctrl.updater().cfg_snapshot()["update"]);
    assert_eq!(ctrl.turzx_config_revision(), revision);
    fs::remove_dir_all(td).unwrap();
}

#[test]
fn ota_install_refuses_after_stop_with_ready_installer() {
    let td = temp_dir("stop_install");
    let launches = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&launches);
    let (up, path) = ready_updater_with_launcher(&td, b"installer-bytes", move |_| {
        count.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });
    up.stop();
    let out = up.install();
    assert!(out["error"].as_str().unwrap().contains("đang thoát"));
    assert_ne!(out["state"], "installing");
    assert_ne!(up.state().state, "installing");
    assert_eq!(launches.load(Ordering::SeqCst), 0);
    assert!(path.is_file());
    fs::remove_dir_all(td).unwrap();
}

#[test]
fn ota_hold_launches_on_good_hash_and_releases_handle() {
    let td = temp_dir("hold_ok");
    let data = b"installer-bytes";
    let launches: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let launches_cb = Arc::clone(&launches);
    let (up, path) = ready_updater_with_launcher(&td, data, move |cmd: &[String]| {
        if let Ok(mut g) = launches_cb.lock() {
            g.push(cmd.to_vec());
        }
        Ok(())
    });
    assert!(path.is_file());
    let st = up.install();
    assert_eq!(st["error"], "");
    assert_eq!(st["state"], "installing");
    let got = match launches.lock() {
        Ok(g) => g.clone(),
        Err(p) => p.into_inner().clone(),
    };
    assert_eq!(got.len(), 1, "launcher phai duoc goi dung mot lan");
    assert_eq!(got[0][0], path.to_string_lossy().to_string());
    assert_eq!(got[0].len(), 6);
    // Handle da nha sau khi install xong: xoa duoc file.
    fs::remove_file(&path).expect("phai xoa duoc file sau khi install xong");
    assert!(!path.exists());
    up.stop();
    let _ = fs::remove_dir_all(&td);
}

#[test]
fn ota_hold_wrong_hash_does_not_launch() {
    let td = temp_dir("hold_bad_hash");
    let data = b"installer-bytes";
    let launches = Arc::new(AtomicUsize::new(0));
    let launched = Arc::clone(&launches);
    let (up, path) = ready_updater_with_launcher(&td, data, move |_: &[String]| {
        launched.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });
    fs::write(&path, b"tampered").expect("sua file");
    let st = up.install();
    assert_eq!(st["state"], "error");
    assert_eq!(
        st["error"],
        "Bộ cài không khớp SHA-256, không chạy để an toàn."
    );
    assert_eq!(launches.load(Ordering::SeqCst), 0, "sai hash khong duoc chay");
    assert!(!path.exists(), "file bi doi phai bi xoa");
    up.stop();
    let _ = fs::remove_dir_all(&td);
}

#[test]
fn ota_hold_rejects_symlink_installer() {
    let td = temp_dir("hold_link");
    let data = b"installer-bytes";
    let launches = Arc::new(AtomicUsize::new(0));
    let launched = Arc::clone(&launches);
    let (up, path) = ready_updater_with_launcher(&td, data, move |_: &[String]| {
        launched.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });
    let real = td.join("real_setup.exe");
    fs::rename(&path, &real).expect("doi ten file that");
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(&real, &path);
    #[cfg(windows)]
    let linked = std::os::windows::fs::symlink_file(&real, &path);
    #[cfg(not(any(unix, windows)))]
    let linked: std::io::Result<()> = Ok(());
    if linked.is_err() {
        // Windows thieu quyen tao symlink (khong bat Developer Mode): bo qua.
        up.stop();
        let _ = fs::remove_dir_all(&td);
        return;
    }
    let st = up.install();
    assert_eq!(st["state"], "error");
    let msg = st["error"].as_str().unwrap_or("");
    assert!(
        msg.starts_with("Không đọc được bộ cài: "),
        "error={msg}"
    );
    assert_eq!(launches.load(Ordering::SeqCst), 0, "symlink khong duoc chay");
    assert!(real.is_file());
    up.stop();
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&real);
    let _ = fs::remove_dir_all(&td);
}

#[cfg(windows)]
#[test]
fn ota_hold_windows_launcher_sees_locked_installer() {
    let td = temp_dir("hold_win_lock");
    let data = b"installer-bytes";
    let checks: Arc<Mutex<Vec<(String, bool)>>> = Arc::new(Mutex::new(Vec::new()));
    let checks_cb = Arc::clone(&checks);
    let (up, path) = ready_updater_with_launcher(&td, data, move |cmd: &[String]| {
        let p = PathBuf::from(&cmd[0]);
        let read_ok = fs::File::open(&p).is_ok();
        let write_ok = fs::OpenOptions::new().write(true).open(&p).is_ok();
        let delete_ok = fs::remove_file(&p).is_ok();
        let other = p.with_extension("renamed");
        let rename_ok = fs::rename(&p, &other).is_ok();
        if let Ok(mut g) = checks_cb.lock() {
            g.push(("read".to_string(), read_ok));
            g.push(("write".to_string(), write_ok));
            g.push(("delete".to_string(), delete_ok));
            g.push(("rename".to_string(), rename_ok));
        }
        Ok(())
    });
    let st = up.install();
    assert_eq!(st["error"], "");
    let got = match checks.lock() {
        Ok(g) => g.clone(),
        Err(p) => p.into_inner().clone(),
    };
    let find = |k: &str| got.iter().find(|(n, _)| n == k).map(|(_, v)| *v);
    assert_eq!(find("read"), Some(true), "mo doc phai duoc");
    assert_eq!(find("write"), Some(false), "mo ghi phai bi chan");
    assert_eq!(find("delete"), Some(false), "xoa phai bi chan");
    assert_eq!(find("rename"), Some(false), "doi ten phai bi chan");
    assert!(path.is_file());
    up.stop();
    fs::remove_file(&path).expect("nha handle sau install");
    let _ = fs::remove_dir_all(&td);
}

#[cfg(windows)]
#[test]
fn ota_hold_windows_existing_writer_blocks_install() {
    let td = temp_dir("hold_win_writer");
    let data = b"installer-bytes";
    let launches = Arc::new(AtomicUsize::new(0));
    let launched = Arc::clone(&launches);
    let (up, path) = ready_updater_with_launcher(&td, data, move |_: &[String]| {
        launched.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });
    // Giu file dang mo ghi (tuong trung tien trinh khac dang ghi).
    let writer = fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .expect("mo ghi file cai");
    let st = up.install();
    assert_eq!(st["state"], "error");
    let msg = st["error"].as_str().unwrap_or("");
    assert!(
        msg.starts_with("Không đọc được bộ cài: "),
        "error={msg}"
    );
    assert_eq!(
        launches.load(Ordering::SeqCst),
        0,
        "khong duoc chay launcher khi file dang bi ghi"
    );
    drop(writer);
    up.stop();
    let _ = fs::remove_file(&path);
    let _ = fs::remove_dir_all(&td);
}

#[test]
fn install_refuses_and_removes_tampered_file() {
    let td = temp_dir("tamper");
    let data = b"installer-bytes";
    let url = "https://github.com/thongkvq/Astryx/releases/download/v1.0.2/Astryx_Setup_1.0.2.exe";
    let release = release_json("1.0.2", data, url);
    let gates = Arc::new(Gates::default());
    let specs = vec![
        spec(200, None, body_chunks(&release), None, None),
        spec(200, None, vec![data.to_vec()], None, None),
    ];
    let launches = Arc::new(Mutex::new(Vec::new()));
    let mut cfg = json!({});
    ota::fill_cfg(&mut cfg);
    let (up, _fake) = make_updater(
        "1.0.1",
        cfg,
        specs,
        gates,
        td.clone(),
        Arc::clone(&launches),
    );
    up.check(true);
    wait_idle_state(&up, Duration::from_secs(3));
    assert_eq!(up.state().state, "available");
    up.download();
    wait_idle_state(&up, Duration::from_secs(3));
    assert_eq!(up.state().state, "ready");
    let path = td.join("Astryx_Setup_1.0.2.exe");
    assert!(path.is_file());
    fs::write(&path, b"tampered").expect("sua file");
    let st = up.install();
    assert_eq!(st["state"], "error");
    assert_eq!(
        st["error"],
        "Bộ cài không khớp SHA-256, không chạy để an toàn."
    );
    assert!(launches.lock().unwrap().is_empty());
    assert!(!path.exists(), "file bi doi phai bi xoa");
    up.stop();
    let _ = fs::remove_dir_all(&td);
}

#[test]
fn check_and_download_consecutive_do_not_spawn_second_worker() {
    let td = temp_dir("busy");
    let data = b"installer-bytes";
    let url = "https://github.com/thongkvq/Astryx/releases/download/v1.0.2/Astryx_Setup_1.0.2.exe";
    let release = release_json("1.0.2", data, url);
    let gates = Arc::new(Gates::default());
    let mut rel_spec = spec(200, None, body_chunks(&release), None, None);
    rel_spec.gate = Some("fetch".to_string());
    let mut dl_spec = spec(200, None, vec![data.to_vec()], None, None);
    dl_spec.gate = Some("download".to_string());
    let launches = Arc::new(Mutex::new(Vec::new()));
    let mut cfg = json!({});
    ota::fill_cfg(&mut cfg);
    let (up, fake) = make_updater(
        "1.0.1",
        cfg,
        vec![rel_spec, dl_spec],
        Arc::clone(&gates),
        td.clone(),
        launches,
    );
    let st = up.check(true);
    assert_eq!(st["state"], "checking");
    let st = up.check(true);
    assert_eq!(st["state"], "checking");
    wait_until(|| fake.request_count() == 1, Duration::from_secs(2), "fetch");
    // download khi dang checking -> bo qua, khong them luong/request.
    let st = up.download();
    assert_eq!(st["state"], "checking");
    assert_eq!(fake.request_count(), 1);
    gates.release("fetch");
    wait_idle_state(&up, Duration::from_secs(3));
    assert_eq!(up.state().state, "available");
    assert_eq!(fake.request_count(), 1);

    let st = up.download();
    assert_eq!(st["state"], "downloading");
    let st = up.download();
    assert_eq!(st["state"], "downloading");
    let st = up.check(true);
    assert_eq!(st["state"], "downloading");
    wait_until(|| fake.request_count() == 2, Duration::from_secs(2), "download");
    assert_eq!(fake.request_count(), 2);
    gates.release("download");
    wait_idle_state(&up, Duration::from_secs(3));
    assert_eq!(up.state().state, "ready");
    assert_eq!(fake.request_count(), 2);
    up.stop();
    let _ = fs::remove_dir_all(&td);
}

#[test]
fn stop_stops_background_threads_within_one_second() {
    let td = temp_dir("stop");
    let data = b"installer-bytes";
    let url = "https://github.com/thongkvq/Astryx/releases/download/v1.0.2/Astryx_Setup_1.0.2.exe";
    let release = release_json("1.0.2", data, url);
    let gates = Arc::new(Gates::default());
    let mut rel_spec = spec(200, None, body_chunks(&release), None, None);
    rel_spec.gate = Some("never".to_string());
    let launches = Arc::new(Mutex::new(Vec::new()));
    let mut cfg = json!({});
    ota::fill_cfg(&mut cfg);
    let (up, fake) = make_updater(
        "1.0.1",
        cfg,
        vec![rel_spec],
        Arc::clone(&gates),
        td.clone(),
        launches,
    );
    up.check(true);
    wait_until(|| fake.request_count() == 1, Duration::from_secs(2), "fetch");
    let t0 = Instant::now();
    up.stop();
    assert!(
        t0.elapsed() < Duration::from_secs(1),
        "stop mat {:?}",
        t0.elapsed()
    );
    assert_eq!(fake.request_count(), 1);
    // Luong auto cung dung ngay ca khi auto_delay rat dai.
    let _ = &td;
    let _ = fs::remove_dir_all(&td);
}

#[test]
fn ota_stop_during_check_keeps_last_check_and_skips_save_and_error() {
    let gates = Arc::new(Gates::default());
    let http = FakeHttp::new(
        vec![
            spec(200, None, vec![], None, Some("mất mạng")),
            spec(200, None, vec![], Some("waiting"), None),
        ],
        gates,
    );
    let saves = Arc::new(Mutex::new(Vec::new()));
    let logs = Arc::new(Mutex::new(Vec::new()));
    let opts = UpdaterOptions {
        save_cfg: Some(Arc::new({
            let saves = Arc::clone(&saves);
            move |cfg| {
                saves.lock().unwrap().push(cfg["update"]["last_check"].clone());
                Ok(())
            }
        })),
        log: Some(Arc::new({
            let logs = Arc::clone(&logs);
            move |msg| logs.lock().unwrap().push(msg.to_string())
        })),
        http: Some(http.clone()),
        clock: Some(Arc::new(|| 123.0)),
        ..Default::default()
    };
    let up = Updater::new("1.0.1", json!({}), opts);
    up.check(true);
    wait_idle_state(&up, Duration::from_secs(3));
    assert_eq!(up.state().state, "error");
    assert!(up.state().error.contains("mất mạng"));
    assert_eq!(*saves.lock().unwrap(), [json!(123)]);
    assert_eq!(logs.lock().unwrap().len(), 1);

    up.check(true);
    wait_until(|| http.request_count() == 2, Duration::from_secs(3), "fetch");
    up.stop();
    assert!(up.is_idle());
    assert_eq!(up.cfg_snapshot()["update"]["last_check"], 123);
    assert_eq!(*saves.lock().unwrap(), [json!(123)]);
    assert_eq!(logs.lock().unwrap().len(), 1);
    assert!(up.state().error.is_empty());
}

#[test]
fn auto_check_runs_after_delay_and_stops() {
    let td = temp_dir("auto");
    let data = b"installer-bytes";
    let url = "https://github.com/thongkvq/Astryx/releases/download/v1.0.2/Astryx_Setup_1.0.2.exe";
    let release = release_json("1.0.2", data, url);
    let gates = Arc::new(Gates::default());
    let fake = FakeHttp::new(vec![spec(200, None, body_chunks(&release), None, None)], gates);
    let mut cfg = json!({});
    ota::fill_cfg(&mut cfg);
    let logs: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let log_cb = {
        let logs = Arc::clone(&logs);
        Arc::new(move |m: &str| {
            if let Ok(mut g) = logs.lock() {
                g.push(m.to_string());
            }
        }) as Arc<ota::updater::LogFn>
    };
    let dir_cb = {
        let td = td.clone();
        Arc::new(move || -> std::io::Result<PathBuf> { Ok(td.clone()) })
            as Arc<ota::updater::DirFn>
    };
    let opts = UpdaterOptions {
        log: Some(log_cb),
        http: Some(fake.clone() as Arc<dyn HttpClient>),
        dir_fn: Some(dir_cb),
        auto_delay: Duration::from_millis(20),
        check_interval: Duration::from_secs(3600),
        ..Default::default()
    };
    let up = Updater::new("1.0.1", cfg, opts);
    up.start_auto();
    wait_until(
        || up.state().state == "available",
        Duration::from_secs(3),
        "auto available",
    );
    assert!(fake.request_count() >= 1);
    let t0 = Instant::now();
    up.stop();
    assert!(t0.elapsed() < Duration::from_secs(1));
    let _ = fs::remove_dir_all(&td);
}

#[test]
fn launcher_command_line_matches_python_list2cmdline() {
    let cmd = ota::install_command(
        r"C:\a b\Astryx_Setup_1.0.2.exe",
        r"C:\a b\install.log",
    );
    let line = install_command_line(&cmd);
    assert_eq!(
        line,
        r#""C:\a b\Astryx_Setup_1.0.2.exe" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /RESTARTAPP=1 "/LOG=C:\a b\install.log""#
    );
    assert!(!line.contains("\\\""));
    let cmd2 = vec![
        "C:\\x\\a\"b.exe".to_string(),
        "plain".to_string(),
        "trail\\".to_string(),
        "".to_string(),
    ];
    let l2 = install_command_line(&cmd2);
    assert_eq!(
        l2,
        r#"C:\x\a\"b.exe plain trail\ """#
    );
    let cmd3 = vec!["C:\\dir\\".to_string()];
    assert_eq!(install_command_line(&cmd3), r#"C:\dir\"#);
}
