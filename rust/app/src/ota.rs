//! Cap nhat OTA qua GitHub Releases (chuyen tu `ota.py`, task 56).
//!
//! Gom ham thuan (giu nguyen hanh vi/chuoi loi cua Python), HTTP client co
//! the thay the de test, `fetch_latest`/`download`, va `Updater` (may trang
//! thai + luong nen). Ban Windows dung WinHTTP trong `ota/winhttp.rs`, chay
//! bo cai bang `CreateProcessW` trong `ota/launcher.rs`.

pub mod http;
pub mod launcher;
pub mod redirect;
pub mod updater;

#[cfg(any(windows, test))]
mod request_handle;
#[cfg(windows)]
pub mod winhttp;

pub use http::{CancelToken, HttpClient, HttpRequest, HttpResponse};
pub use updater::{UpdateState, Updater, UpdaterOptions};

use semver::Version as SemVersion;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::env;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

/// URL API GitHub Releases moi nhat.
pub const API_URL: &str = "https://api.github.com/repos/thongkvq/Astryx/releases/latest";
/// Cac host duy nhat duoc phep tai (ca URL sau chuyen huong).
pub const ALLOWED_HOSTS: [&str; 4] = [
    "api.github.com",
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];
/// Co khoi doc/ghi.
pub const CHUNK: usize = 256 * 1024;
/// Tien to ten bo cai.
pub const ASSET_PREFIX: &str = "Astryx_Setup_";
/// Gioi han doc phan hoi API release.
pub const MAX_RELEASE_BYTES: usize = 4 * 1024 * 1024;
/// Gioi han ky tu ghi chu release.
pub const NOTES_LIMIT: usize = 4000;
/// Giay: tu kiem tra lai moi 12 gio.
pub const CHECK_INTERVAL: f64 = 12.0 * 3600.0;
/// Giay: sau khoi dong moi kiem tra lan dau.
pub const AUTO_CHECK_DELAY: f64 = 90.0;
/// Co CreateProcess: tien trinh tach roi.
pub const DETACHED_PROCESS: u32 = 0x0000_0008;
/// Co CreateProcess: nhom tien trinh moi.
pub const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

/// Chon phien ban app: uu tien `VERSION` canh exe nhu ban cai that; thieu thi
/// dung version Cargo cua ban Rust, khong lay `VERSION` cua ban Python.
fn resolve_app_version(beside_exe: Option<&str>) -> String {
    if let Some(text) = beside_exe {
        let text = text.trim_start_matches('\u{feff}').trim();
        if !text.is_empty() {
            return text.to_string();
        }
    }
    env!("CARGO_PKG_VERSION").to_string()
}

/// So phien ban app (doc `VERSION` canh exe, bo BOM va khoang trang; thieu thi
/// fallback ve version Cargo cua ban Rust).
pub fn app_version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| {
        let beside_exe = env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join("VERSION")))
            .and_then(|path| fs::read_to_string(path).ok());
        resolve_app_version(beside_exe.as_deref())
    })
}

/// Cap (major, minor, patch).
pub type Version = (u64, u64, u64);

/// Loi co thong diep tieng Viet hien thang cho nguoi dung.
///
/// `cancelled` tuong duong `OtaCancelled`; `transport` la loi mang tu
/// `HttpClient` (duoc boc tien to thanh thong diep loi ket noi GitHub).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtaError {
    pub message: String,
    pub cancelled: bool,
    pub transport: bool,
}

impl OtaError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            cancelled: false,
            transport: false,
        }
    }

    pub fn cancelled(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            cancelled: true,
            transport: false,
        }
    }

    pub fn transport(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            cancelled: false,
            transport: true,
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled
    }
}

impl std::fmt::Display for OtaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for OtaError {}

// ----------------------------------------------------------- tien ich Python --

/// `bool(x)` cua Python cho gia tri JSON.
pub(crate) fn py_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i != 0
            } else if let Some(u) = n.as_u64() {
                u != 0
            } else {
                n.as_f64().map(|f| f != 0.0).unwrap_or(false)
            }
        }
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn parse_py_int_str(s: &str) -> Option<i64> {
    let t = s.trim();
    let (neg, body) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    if body.is_empty() {
        return None;
    }
    let bytes = body.as_bytes();
    let mut clean = String::with_capacity(bytes.len() + 1);
    if neg {
        clean.push('-');
    }
    let mut prev_digit = false;
    let mut any_digit = false;
    for (i, &b) in bytes.iter().enumerate() {
        if b.is_ascii_digit() {
            clean.push(b as char);
            prev_digit = true;
            any_digit = true;
        } else if b == b'_' && prev_digit && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
            prev_digit = false;
        } else {
            return None;
        }
    }
    if !any_digit {
        return None;
    }
    clean.parse::<i64>().ok()
}

/// `int(x)` cua Python (dang base 10) cho gia tri JSON; None neu loi.
pub(crate) fn py_int(v: &Value) -> Option<i64> {
    match v {
        Value::Null => None,
        Value::Bool(b) => Some(if *b { 1 } else { 0 }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Some(i)
            } else if let Some(u) = n.as_u64() {
                i64::try_from(u).ok()
            } else {
                match n.as_f64() {
                    Some(f) if f.is_finite() => Some(f.trunc() as i64),
                    _ => None,
                }
            }
        }
        Value::String(s) => parse_py_int_str(s),
        Value::Array(_) | Value::Object(_) => None,
    }
}

/// `int(x or 0)` cua Python, loi -> 0 (dung cho size / last_check).
pub(crate) fn py_int_or_zero(v: Option<&Value>) -> i64 {
    match v {
        Some(x) if py_truthy(x) => py_int(x).unwrap_or(0),
        _ => 0,
    }
}

fn py_repr_str(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(s.len() + 2);
    out.push(quote);
    for c in s.chars() {
        let cp = c as u32;
        if c == quote || c == '\\' {
            out.push('\\');
            out.push(c);
        } else if c == '\n' {
            out.push_str("\\n");
        } else if c == '\r' {
            out.push_str("\\r");
        } else if c == '\t' {
            out.push_str("\\t");
        } else if (cp < 0x20 && c != '\t' && c != '\n' && c != '\r') || cp == 0x7f {
            out.push_str(&format!("\\x{:02x}", cp));
        } else {
            out.push(c);
        }
    }
    out.push(quote);
    out
}

/// `repr(x)` cua Python cho gia tri JSON (du cho tag/current).
pub(crate) fn py_repr_value(v: &Value) -> String {
    match v {
        Value::String(s) => py_repr_str(s),
        other => py_str_value(other),
    }
}

/// `str(x)` cua Python cho gia tri JSON.
pub(crate) fn py_str_value(v: &Value) -> String {
    match v {
        Value::Null => "None".to_string(),
        Value::Bool(b) => {
            if *b {
                "True".to_string()
            } else {
                "False".to_string()
            }
        }
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().map(py_repr_value).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(o) => {
            let parts: Vec<String> = o
                .iter()
                .map(|(k, val)| format!("{}: {}", py_repr_str(k), py_repr_value(val)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

/// `str(x or "")` cua Python.
pub(crate) fn str_or_empty(v: Option<&Value>) -> String {
    match v {
        Some(x) if py_truthy(x) => py_str_value(x),
        _ => String::new(),
    }
}

/// `_norm_ver` cua Python: strip roi bo 'v'/'V' dau.
pub(crate) fn norm_ver(v: &str) -> String {
    let s = v.trim();
    if s.starts_with('v') || s.starts_with('V') {
        s[1..].to_string()
    } else {
        s.to_string()
    }
}

// ------------------------------------------------------------- ham thuan --

fn parse_version_str(s: &str) -> Option<Version> {
    let t = s.trim();
    let t = t.strip_prefix('v').or_else(|| t.strip_prefix('V')).unwrap_or(t);
    let mut parts = t.split('.');
    let a = parts.next()?;
    let b = parts.next()?;
    let c = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let ok = |p: &str| !p.is_empty() && p.bytes().all(|x| x.is_ascii_digit());
    if !ok(a) || !ok(b) || !ok(c) {
        return None;
    }
    let a = a.parse::<u64>().ok()?;
    let b = b.parse::<u64>().ok()?;
    let c = c.parse::<u64>().ok()?;
    Some((a, b, c))
}

/// Version cho `current` va cleanup: giu parser numeric cho version on dinh
/// (ke ca so 0 dau nhu Python) va nhan them SemVer prerelease/build.
fn parse_installed_version(s: &str) -> Option<SemVersion> {
    if let Some((major, minor, patch)) = parse_version_str(s) {
        return Some(SemVersion::new(major, minor, patch));
    }
    let t = s.trim();
    let t = t.strip_prefix('v').or_else(|| t.strip_prefix('V')).unwrap_or(t);
    SemVersion::parse(t).ok()
}

fn parse_version_tag(tag: &str) -> Result<Version, OtaError> {
    match parse_version_str(tag) {
        Some(v) => Ok(v),
        None => Err(OtaError::new(format!(
            "Phiên bản không hợp lệ: {}",
            py_repr_str(tag)
        ))),
    }
}

/// `"v1.2.3"` -> `(1, 2, 3)`; sai dinh dang -> `OtaError` (nguyen van Python).
pub fn parse_version(tag: &str) -> Result<Version, OtaError> {
    parse_version_tag(tag)
}

/// `parse_version` cho gia tri JSON (khop `repr` cua Python trong thong diep loi).
pub fn parse_version_value(tag: &Value) -> Result<Version, OtaError> {
    match tag {
        Value::String(s) => match parse_version_str(s) {
            Some(v) => Ok(v),
            None => Err(OtaError::new(format!(
                "Phiên bản không hợp lệ: {}",
                py_repr_str(s)
            ))),
        },
        other => Err(OtaError::new(format!(
            "Phiên bản không hợp lệ: {}",
            py_repr_value(other)
        ))),
    }
}

fn fmt_version(v: Version) -> String {
    format!("{}.{}.{}", v.0, v.1, v.2)
}

fn version_seq(v: &Value) -> Option<Vec<i64>> {
    match v {
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(py_int(item)?);
            }
            Some(out)
        }
        _ => parse_version_value(v)
            .ok()
            .map(|(a, b, c)| vec![a as i64, b as i64, c as i64]),
    }
}

/// `is_newer` voi tham so JSON (ho tro ca list/tuple nhu Python).
pub fn is_newer_value(latest: &Value, current: &Value) -> bool {
    match (version_seq(latest), version_seq(current)) {
        (Some(a), Some(b)) => a.cmp(&b) == Ordering::Greater,
        _ => false,
    }
}

/// True khi `latest > current`; tag hong -> False (khong bao gio ha cap).
pub fn is_newer(latest: &str, current: &str) -> bool {
    is_newer_value(
        &Value::String(latest.to_string()),
        &Value::String(current.to_string()),
    )
}

fn fmt_version_arg(version: &Value) -> Option<String> {
    match version {
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(py_int(item)?.to_string());
            }
            Some(out.join("."))
        }
        other => parse_version_value(other).ok().map(fmt_version),
    }
}

fn find_asset<'a>(release: &'a Value, name: &str) -> Option<&'a Value> {
    let obj = release.as_object()?;
    let assets = obj.get("assets")?;
    let arr = assets.as_array()?;
    let want = name.to_lowercase();
    for a in arr {
        let aobj = match a.as_object() {
            Some(o) => o,
            None => continue,
        };
        let aname = str_or_empty(aobj.get("name")).to_lowercase();
        if aname == want {
            return Some(a);
        }
    }
    None
}

/// Tim asset `Astryx_Setup_<x.y.z>.exe` khop version (string/list nhu Python).
pub fn pick_asset_value<'a>(release: &'a Value, version: &Value) -> Option<&'a Value> {
    let ver = fmt_version_arg(version)?;
    let name = format!("{}{}.exe", ASSET_PREFIX, ver);
    find_asset(release, &name)
}

/// Tim asset theo chuoi version nhu Python (`pick_asset(release, version)`).
pub fn pick_asset<'a>(release: &'a Value, version: &str) -> Option<&'a Value> {
    pick_asset_value(release, &Value::String(version.to_string()))
}

/// Lay sha256 hex tu `asset["digest"]` dang `sha256:<hex>`; khong hop le -> "".
pub fn parse_digest(asset: &Value) -> String {
    let obj = match asset.as_object() {
        Some(o) => o,
        None => return String::new(),
    };
    let d = str_or_empty(obj.get("digest")).trim().to_string();
    let (algo, h) = match d.split_once(':') {
        Some(x) => x,
        None => return String::new(),
    };
    if algo.trim().to_ascii_lowercase() != "sha256" {
        return String::new();
    }
    let h = h.trim().to_lowercase();
    if h.chars().count() != 64 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return String::new();
    }
    h
}

/// Ket qua phan tich URL (du cho allowed_url va lay host/port/path).
pub(crate) struct ParsedUrl {
    pub scheme: String,
    pub username: Option<String>,
    pub password: Option<String>,
    pub host: String,
    pub path: String,
}

fn scheme_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'+' || b == b'-' || b == b'.'
}

/// Mo phong `urllib.parse.urlparse` du cho cac truong can dung.
/// None khi Python nem ValueError (ngoac IPv6 lech).
pub(crate) fn parse_url(url: &str) -> Option<ParsedUrl> {
    let bytes = url.as_bytes();
    let mut scheme = String::new();
    let mut rest = url;
    if let Some(i) = url.find(':') {
        if i > 0 && bytes[..i].iter().all(|&b| scheme_char(b)) {
            scheme = url[..i].to_ascii_lowercase();
            rest = &url[i + 1..];
        }
    }
    let mut authority: Option<&str> = None;
    let mut after_auth = rest;
    if let Some(r) = rest.strip_prefix("//") {
        let end = r
            .find(|c| c == '/' || c == '?' || c == '#')
            .unwrap_or(r.len());
        authority = Some(&r[..end]);
        after_auth = &r[end..];
    }
    let path_end = after_auth
        .find(|c| c == '?' || c == '#')
        .unwrap_or(after_auth.len());
    let path = after_auth[..path_end].to_string();
    let (username, password, host) = match authority {
        None => (None, None, String::new()),
        Some(netloc) => {
            let open = netloc.contains('[');
            let close = netloc.contains(']');
            if open != close {
                return None;
            }
            let (userinfo, hostinfo) = match netloc.rfind('@') {
                Some(i) => (&netloc[..i], &netloc[i + 1..]),
                None => ("", netloc),
            };
            let (username, password) = if userinfo.is_empty() {
                (None, None)
            } else {
                let (u, p) = match userinfo.split_once(':') {
                    Some((u, p)) => (u, if p.is_empty() { None } else { Some(p.to_string()) }),
                    None => (userinfo, None),
                };
                (Some(u.to_string()), p)
            };
            let host = if hostinfo.starts_with('[') {
                match hostinfo.find(']') {
                    Some(i) => {
                        let inside = &hostinfo[1..i];
                        inside.to_lowercase()
                    }
                    None => return None,
                }
            } else {
                match hostinfo.split_once(':') {
                    Some((h, _p)) => h.to_lowercase(),
                    None => hostinfo.to_lowercase(),
                }
            };
            (username, password, host)
        }
    };
    Some(ParsedUrl {
        scheme,
        username,
        password,
        host,
        path,
    })
}

/// Chi cho https va host trong danh sach GitHub (khong cho userinfo).
pub fn allowed_url(url: &str) -> bool {
    if url.is_empty() {
        return false;
    }
    let p = match parse_url(url) {
        Some(p) => p,
        None => return false,
    };
    if p.scheme != "https" {
        return false;
    }
    if p.username.as_deref().map(|s| !s.is_empty()).unwrap_or(false)
        || p.password.as_deref().map(|s| !s.is_empty()).unwrap_or(false)
    {
        return false;
    }
    ALLOWED_HOSTS.contains(&p.host.as_str())
}

/// `allowed_url` cho gia tri JSON (khong phai chuoi -> false).
pub fn allowed_url_value(url: &Value) -> bool {
    match url {
        Value::String(s) => allowed_url(s),
        _ => false,
    }
}

/// Ban day du cua `summarize_release` (truong thong tin release + kiem tra asset/digest).
#[derive(Clone, Debug, PartialEq)]
pub struct ReleaseSummary {
    pub latest: String,
    pub tag: String,
    pub name: String,
    pub notes: String,
    pub url: String,
    pub size: i64,
    pub published_at: String,
    pub sha256: String,
    pub asset_url: String,
    pub error: String,
    pub newer: bool,
}

impl ReleaseSummary {
    fn blank() -> Self {
        Self {
            latest: String::new(),
            tag: String::new(),
            name: String::new(),
            notes: String::new(),
            url: String::new(),
            size: 0,
            published_at: String::new(),
            sha256: String::new(),
            asset_url: String::new(),
            error: String::new(),
            newer: false,
        }
    }

    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("latest".to_string(), Value::String(self.latest.clone()));
        m.insert("tag".to_string(), Value::String(self.tag.clone()));
        m.insert("name".to_string(), Value::String(self.name.clone()));
        m.insert("notes".to_string(), Value::String(self.notes.clone()));
        m.insert("url".to_string(), Value::String(self.url.clone()));
        m.insert("size".to_string(), json!(self.size));
        m.insert(
            "published_at".to_string(),
            Value::String(self.published_at.clone()),
        );
        m.insert("sha256".to_string(), Value::String(self.sha256.clone()));
        m.insert(
            "asset_url".to_string(),
            Value::String(self.asset_url.clone()),
        );
        m.insert("error".to_string(), Value::String(self.error.clone()));
        m.insert("newer".to_string(), Value::Bool(self.newer));
        Value::Object(m)
    }
}

/// Tom tat release thanh cac truong UpdateState + kiem tra asset/digest.
pub fn summarize_release_value(release: &Value, current: &Value) -> ReleaseSummary {
    let mut out = ReleaseSummary::blank();
    let obj = match release.as_object() {
        Some(o) => o,
        None => {
            out.error = "Dữ liệu phát hành không hợp lệ.".to_string();
            return out;
        }
    };
    let tag = str_or_empty(obj.get("tag_name")).trim().to_string();
    out.tag = tag.clone();
    out.name = match obj.get("name") {
        Some(v) if py_truthy(v) => py_str_value(v),
        _ => tag.clone(),
    };
    out.notes = str_or_empty(obj.get("body"))
        .chars()
        .take(NOTES_LIMIT)
        .collect();
    out.url = str_or_empty(obj.get("html_url"));
    out.published_at = str_or_empty(obj.get("published_at"));
    let ver = match parse_version_value(&Value::String(tag.clone())) {
        Ok(v) => v,
        Err(_) => {
            out.error = format!(
                "Tag phát hành không hợp lệ: {}",
                if tag.is_empty() { "(trống)" } else { tag.as_str() }
            );
            return out;
        }
    };
    out.latest = fmt_version(ver);
    let cur = match current.as_str().and_then(parse_installed_version) {
        Some(v) => v,
        None => {
            out.error = format!(
                "Phiên bản hiện tại không hợp lệ: {}",
                py_repr_value(current)
            );
            return out;
        }
    };
    out.newer = SemVersion::new(ver.0, ver.1, ver.2).cmp_precedence(&cur) == Ordering::Greater;
    if !out.newer {
        return out;
    }
    let asset = match find_asset(release, &format!("{}{}.exe", ASSET_PREFIX, out.latest)) {
        Some(a) => a,
        None => {
            out.error = format!("Bản {} chưa có bộ cài", tag);
            return out;
        }
    };
    let asset_obj = match asset.as_object() {
        Some(o) => o,
        None => {
            out.error = format!("Bản {} chưa có bộ cài", tag);
            return out;
        }
    };
    out.size = py_int_or_zero(asset_obj.get("size"));
    let asset_url = str_or_empty(asset_obj.get("browser_download_url"));
    out.asset_url = asset_url.clone();
    out.sha256 = parse_digest(asset);
    if asset_url.is_empty() || !allowed_url(&asset_url) {
        out.error =
            "Đường dẫn bộ cài không hợp lệ (chỉ tải từ HTTPS của GitHub).".to_string();
        return out;
    }
    if out.sha256.is_empty() {
        out.error = format!(
            "Bản {} không có mã SHA-256, không cài để an toàn",
            tag
        );
        return out;
    }
    if out.size <= 0 {
        out.error = format!("Bản {} thiếu kích thước bộ cài.", tag);
        return out;
    }
    out
}

/// Tom tat release thanh cac truong UpdateState (current la chuoi).
pub fn summarize_release(release: &Value, current: &str) -> ReleaseSummary {
    summarize_release_value(release, &Value::String(current.to_string()))
}

/// `basename` kieu `os.path.basename` (Windows: ca '/' va '\\').
pub(crate) fn path_basename(p: &str) -> String {
    #[cfg(windows)]
    {
        let mut s = p;
        // ntpath.basename bo drive 'C:' truoc khi tach.
        let sb = s.as_bytes();
        if sb.len() >= 2 && sb[1] == b':' && (sb[0] as char).is_ascii_alphabetic() {
            s = &s[2..];
        }
        match s.rfind(|c| c == '/' || c == '\\') {
            Some(i) => s[i + 1..].to_string(),
            None => s.to_string(),
        }
    }
    #[cfg(not(windows))]
    {
        match p.rfind('/') {
            Some(i) => p[i + 1..].to_string(),
            None => p.to_string(),
        }
    }
}

/// `os.path.basename(urlparse(url).path)` cho asset name.
pub(crate) fn basename_url_path(url: &str) -> String {
    match parse_url(url) {
        Some(p) => path_basename(&p.path),
        None => String::new(),
    }
}

/// Danh sach tham so chay bo cai Inno; KHONG co /TASKS (giu lua chon cu).
pub fn install_command(path: &str, log_path: &str) -> Vec<String> {
    vec![
        path.to_string(),
        "/VERYSILENT".to_string(),
        "/SUPPRESSMSGBOXES".to_string(),
        "/NORESTART".to_string(),
        "/RESTARTAPP=1".to_string(),
        format!("/LOG={}", log_path),
    ]
}

fn update_defaults() -> Map<String, Value> {
    let mut u = Map::new();
    u.insert("auto_check".to_string(), Value::Bool(true));
    u.insert("skip_version".to_string(), Value::String(String::new()));
    u.insert("last_check".to_string(), json!(0));
    u.insert(
        "notified_version".to_string(),
        Value::String(String::new()),
    );
    u
}

/// Dam bao `cfg["update"]` du truong hop le; tra chinh dict update (ban sao).
pub fn fill_cfg(cfg: &mut Value) -> Value {
    let obj = match cfg.as_object_mut() {
        Some(o) => o,
        None => return Value::Object(update_defaults()),
    };
    let uval = obj.entry("update").or_insert_with(|| json!({}));
    if !uval.is_object() {
        *uval = json!({});
    }
    let u = match uval.as_object_mut() {
        Some(o) => o,
        None => return Value::Object(update_defaults()),
    };
    let auto_ok = matches!(u.get("auto_check"), Some(Value::Bool(_)));
    if !auto_ok {
        u.insert("auto_check".to_string(), Value::Bool(true));
    }
    let sv = match u.get("skip_version") {
        Some(Value::String(s)) => norm_ver(s),
        _ => String::new(),
    };
    u.insert("skip_version".to_string(), Value::String(sv));
    let lc = py_int_or_zero(u.get("last_check")).max(0);
    u.insert("last_check".to_string(), json!(lc));
    let nv = match u.get("notified_version") {
        Some(Value::String(s)) => norm_ver(s),
        _ => String::new(),
    };
    u.insert("notified_version".to_string(), Value::String(nv));
    Value::Object(u.clone())
}

/// `%LOCALAPPDATA%\Astryx\updates`; tao thu muc neu can.
pub fn updates_dir() -> io::Result<PathBuf> {
    let mut base = env::var("LOCALAPPDATA")
        .ok()
        .filter(|s| !s.is_empty());
    if base.is_none() {
        #[cfg(windows)]
        {
            base = env::var("USERPROFILE").ok().filter(|s| !s.is_empty());
            if base.is_none() {
                let drive = env::var("HOMEDRIVE").ok().unwrap_or_default();
                let path = env::var("HOMEPATH").ok().unwrap_or_default();
                if !drive.is_empty() || !path.is_empty() {
                    base = Some(format!("{}{}", drive, path));
                }
            }
        }
        #[cfg(not(windows))]
        {
            base = env::var("HOME").ok().filter(|s| !s.is_empty());
        }
    }
    let base = match base {
        Some(b) => b,
        None => {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Không xác định được thư mục người dùng",
            ))
        }
    };
    let d = PathBuf::from(base).join("Astryx").join("updates");
    fs::create_dir_all(&d)?;
    Ok(d)
}

/// Xoa `.part` va cac bo cai version <= current; giu install.log. Tra list da xoa.
pub fn cleanup(directory: &Path, current: &str) -> Vec<PathBuf> {
    let mut removed = Vec::new();
    let entries = match fs::read_dir(directory) {
        Ok(e) => e,
        Err(_) => return removed,
    };
    let cur = parse_installed_version(current);
    let prefix = ASSET_PREFIX.to_lowercase();
    for ent in entries.flatten() {
        let name_os = ent.file_name();
        let name = name_os.to_string_lossy().to_string();
        let p = directory.join(&name_os);
        let is_file = fs::metadata(&p).map(|m| m.is_file()).unwrap_or(false);
        if !is_file {
            continue;
        }
        let low = name.to_lowercase();
        let mut kill = false;
        if low.ends_with(".part") {
            kill = true;
        } else if low.starts_with(&prefix) && low.ends_with(".exe") {
            if let Some(cur) = cur.as_ref() {
                let stem_len = low.len().saturating_sub(prefix.len() + 4);
                let stem = low.get(prefix.len()..prefix.len() + stem_len).unwrap_or("");
                if let Some(ver) = parse_installed_version(stem) {
                    if ver.cmp_precedence(cur) != Ordering::Greater {
                        kill = true;
                    }
                }
            }
        }
        if kill && fs::remove_file(&p).is_ok() {
            removed.push(p);
        }
    }
    removed
}

// ------------------------------------------------------------------ mang --

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

fn is_cancelled(cancel: Option<&CancelToken>) -> bool {
    match cancel {
        Some(c) => c.is_cancelled(),
        None => false,
    }
}

fn map_transport(e: OtaError, prefix: &str) -> OtaError {
    if e.transport {
        OtaError::new(format!("{}: {}", prefix, e.message))
    } else {
        e
    }
}

/// Goi GitHub API `/releases/latest` (timeout 15s mac dinh o Updater).
pub fn fetch_latest(http: &dyn HttpClient, timeout: Duration) -> Result<Value, OtaError> {
    fetch_latest_cancel(http, timeout, None)
}

/// `fetch_latest` co token huy (dung khi stop Updater).
pub fn fetch_latest_cancel(
    http: &dyn HttpClient,
    timeout: Duration,
    cancel: Option<CancelToken>,
) -> Result<Value, OtaError> {
    let mut req = HttpRequest::new(API_URL, timeout);
    req.headers
        .push(("Accept".to_string(), "application/vnd.github+json".to_string()));
    req.headers.push((
        "User-Agent".to_string(),
        format!("Astryx-Updater/{}", app_version()),
    ));
    req.cancel = cancel;
    let mut resp = match http.get(&req) {
        Ok(r) => r,
        Err(e) => return Err(map_transport(e, "Không kết nối được GitHub")),
    };
    let final_url = resp.final_url().to_string();
    if !allowed_url(&final_url) {
        return Err(OtaError::new("Địa chỉ GitHub trả về không hợp lệ."));
    }
    let status = resp.status();
    if status >= 400 {
        return Err(OtaError::new(format!("GitHub trả lỗi HTTP {status}.")));
    }
    let mut raw: Vec<u8> = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        if raw.len() > MAX_RELEASE_BYTES {
            break;
        }
        match resp.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let n = n.min(buf.len());
                raw.extend_from_slice(&buf[..n]);
            }
            Err(e) => return Err(map_transport(e, "Không kết nối được GitHub")),
        }
    }
    if raw.len() > MAX_RELEASE_BYTES {
        return Err(OtaError::new("Dữ liệu GitHub quá lớn."));
    }
    let data: Value = match serde_json::from_slice(&raw) {
        Ok(v) => v,
        Err(e) => {
            return Err(OtaError::new(format!(
                "Dữ liệu GitHub không hợp lệ: {}",
                e
            )))
        }
    };
    if !data.is_object() {
        return Err(OtaError::new("Dữ liệu GitHub không hợp lệ."));
    }
    Ok(data)
}

fn remove_file_quiet(path: &Path) {
    let _ = fs::remove_file(path);
}

fn map_download_error(e: OtaError, cancel: Option<&CancelToken>) -> OtaError {
    if e.cancelled || is_cancelled(cancel) {
        OtaError::cancelled("Đã huỷ tải bộ cài.")
    } else if e.transport {
        OtaError::new(format!("Không kết nối được GitHub: {}", e.message))
    } else {
        e
    }
}

/// Tai bo cai vao `dest.part`, kiem size + sha256 roi moi doi ten thanh `dest`.
///
/// progress(done, total); huy (cancel) -> xoa `.part` va tra `OtaError` cancelled.
pub fn download(
    http: &dyn HttpClient,
    url: &str,
    dest: &Path,
    sha256: &str,
    size: i64,
    mut progress: Option<&mut dyn FnMut(u64, u64)>,
    cancel: Option<&CancelToken>,
) -> Result<PathBuf, OtaError> {
    if !allowed_url(url) {
        return Err(OtaError::new("Chỉ tải bộ cài từ HTTPS của GitHub."));
    }
    let expect_hash = sha256.trim().to_lowercase();
    if expect_hash.chars().count() != 64
        || !expect_hash.chars().all(|c| c.is_ascii_hexdigit())
    {
        return Err(OtaError::new(
            "Bản cập nhật thiếu mã SHA-256 hợp lệ, không tải.",
        ));
    }
    if size <= 0 {
        return Err(OtaError::new("Bản cập nhật thiếu kích thước bộ cài."));
    }
    let expect_size = size as u64;
    if is_cancelled(cancel) {
        return Err(OtaError::cancelled("Đã huỷ tải bộ cài."));
    }
    let mut part_os = dest.as_os_str().to_os_string();
    part_os.push(".part");
    let part = PathBuf::from(part_os);
    let parent = match dest.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    if let Err(e) = fs::create_dir_all(&parent) {
        return Err(OtaError::new(format!(
            "Không tạo được thư mục tải cập nhật: {}",
            e
        )));
    }
    let result = (|| -> Result<PathBuf, OtaError> {
        remove_file_quiet(&part);
        let mut req = HttpRequest::new(url, Duration::from_secs(60));
        req.headers.push((
            "Accept".to_string(),
            "application/octet-stream".to_string(),
        ));
        req.headers.push((
            "User-Agent".to_string(),
            format!("Astryx-Updater/{}", app_version()),
        ));
        req.cancel = cancel.cloned();
        let mut resp = match http.get(&req) {
            Ok(r) => r,
            Err(e) => return Err(map_download_error(e, cancel)),
        };
        let final_url = resp.final_url().to_string();
        if !allowed_url(&final_url) {
            return Err(OtaError::new(
                "Đường dẫn tải bị chuyển sang host không hợp lệ, đã huỷ.",
            ));
        }
        let status = resp.status();
        if status >= 400 {
            return Err(OtaError::new(format!("Tải bộ cài lỗi: HTTP {status}")));
        }
        if let Some(cb) = progress.as_mut() {
            let f: &mut dyn FnMut(u64, u64) = &mut **cb;
            f(0, expect_size);
        }
        let mut file = match fs::File::create(&part) {
            Ok(f) => f,
            Err(e) => {
                return Err(OtaError::new(format!(
                    "Không kết nối được GitHub: {}",
                    e
                )))
            }
        };
        let mut hasher = Sha256::new();
        let mut done: u64 = 0;
        let mut buf = vec![0u8; CHUNK];
        loop {
            if is_cancelled(cancel) {
                return Err(OtaError::cancelled("Đã huỷ tải bộ cài."));
            }
            let n = match resp.read(&mut buf) {
                Ok(n) => n.min(buf.len()),
                Err(e) => return Err(map_download_error(e, cancel)),
            };
            if n == 0 {
                break;
            }
            if is_cancelled(cancel) {
                return Err(OtaError::cancelled("Đã huỷ tải bộ cài."));
            }
            if let Err(e) = io::Write::write_all(&mut file, &buf[..n]) {
                return Err(OtaError::new(format!(
                    "Không kết nối được GitHub: {}",
                    e
                )));
            }
            hasher.update(&buf[..n]);
            done += n as u64;
            if done > expect_size {
                return Err(OtaError::new("Tệp tải về sai kích thước, đã xoá."));
            }
            if let Some(cb) = progress.as_mut() {
                let f: &mut dyn FnMut(u64, u64) = &mut **cb;
                f(done, expect_size);
            }
        }
        drop(file);
        if done != expect_size {
            return Err(OtaError::new("Tệp tải về sai kích thước, đã xoá."));
        }
        let got = hex_encode(&hasher.finalize());
        if got != expect_hash {
            return Err(OtaError::new(
                "Tệp tải về không khớp SHA-256, đã xoá để an toàn.",
            ));
        }
        if let Err(e) = fs::rename(&part, dest) {
            return Err(OtaError::new(format!(
                "Không kết nối được GitHub: {}",
                e
            )));
        }
        Ok(dest.to_path_buf())
    })();
    if result.is_err() {
        remove_file_quiet(&part);
    }
    result
}

/// Tep co phai lien ket tuong trung / reparse point khong.
fn is_link_or_reparse(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    false
}

/// Mo bo cai mot lan de bam va giu handle toi khi chay xong; tu choi
/// symlink/reparse point de duong dan khong bi doi huong.
/// Windows: chi cho mo doc khac (FILE_SHARE_READ), cam ghi/xoa/doi ten.
pub(crate) fn open_installer_hold(path: &Path) -> Result<fs::File, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if is_link_or_reparse(&meta) {
        return Err("tệp là liên kết tượng trưng hoặc reparse point".to_string());
    }
    if !meta.is_file() {
        return Err("không phải tệp thường".to_string());
    }
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 0x0000_0001;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        // Mo chinh lien ket (khong di theo) de lan kiem duoi day thay duoc no.
        opts.share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = opts.open(path).map_err(|e| e.to_string())?;
    // Kiem lai tren handle: duong dan co the bi thay sau lan kiem dau.
    let held = file.metadata().map_err(|e| e.to_string())?;
    if is_link_or_reparse(&held) || !held.is_file() {
        return Err("tệp là liên kết tượng trưng hoặc reparse point".to_string());
    }
    Ok(file)
}

/// Bam SHA-256 tu handle da mo san; kiem tra huy giua cac khoi.
pub(crate) fn hash_open_file(
    f: &mut fs::File,
    stopped: impl Fn() -> bool,
) -> Result<(String, u64), OtaError> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    let mut n: u64 = 0;
    loop {
        if stopped() {
            return Err(OtaError::cancelled("Đã huỷ."));
        }
        let k = f.read(&mut buf).map_err(|e| OtaError::new(e.to_string()))?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        n += k as u64;
    }
    Ok((hex_encode(&h.finalize()), n))
}

/// Duong dan install.log canh bo cai (`dirname(abspath(path))`).
pub(crate) fn installer_log_path(path: &Path) -> PathBuf {
    let mut abs = path.to_path_buf();
    if !abs.is_absolute() {
        if let Ok(cwd) = env::current_dir() {
            abs = cwd.join(abs);
        }
    }
    let parent = match abs.parent() {
        Some(p) => p.to_path_buf(),
        None => PathBuf::from("."),
    };
    parent.join("install.log")
}

/// HTTP client mac dinh: Windows dung WinHTTP (qua lop chuyen huong an toan),
/// nen tang khac khong co mang (test luon truyen client gia).
pub(crate) fn default_http_client() -> std::sync::Arc<dyn HttpClient> {
    #[cfg(windows)]
    {
        std::sync::Arc::new(redirect::RedirectClient::new(
            winhttp::WinHttpClient::new(),
        ))
    }
    #[cfg(not(windows))]
    {
        std::sync::Arc::new(http::UnavailableHttp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::Instant;

    fn release_version(tag: &str, asset_version: &str, sha: &str) -> Value {
        let asset_name = format!("{}{}.exe", ASSET_PREFIX, asset_version);
        json!({
            "tag_name": tag,
            "name": "Astryx",
            "body": "ghi chu",
            "html_url": format!("https://github.com/thongkvq/Astryx/releases/tag/{tag}"),
            "published_at": "2026-12-20T00:00:00Z",
            "assets": [{
                "name": asset_name,
                "size": 5,
                "browser_download_url": format!(
                    "https://github.com/thongkvq/Astryx/releases/download/{tag}/{asset_name}"
                ),
                "digest": format!("sha256:{}", sha),
            }],
        })
    }

    struct OtaTestResponse {
        data: Vec<u8>,
        pos: usize,
    }

    impl HttpResponse for OtaTestResponse {
        fn status(&self) -> u16 {
            200
        }
        fn final_url(&self) -> &str {
            API_URL
        }
        fn content_length(&self) -> Option<u64> {
            Some(self.data.len() as u64)
        }
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, OtaError> {
            if self.pos >= self.data.len() {
                return Ok(0);
            }
            let n = (self.data.len() - self.pos).min(buf.len());
            buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }
    }

    struct OtaTestHttp {
        request: Mutex<Option<HttpRequest>>,
        body: Vec<u8>,
    }

    impl HttpClient for OtaTestHttp {
        fn get(&self, req: &HttpRequest) -> Result<Box<dyn HttpResponse>, OtaError> {
            *self.request.lock().unwrap_or_else(|e| e.into_inner()) = Some(req.clone());
            Ok(Box::new(OtaTestResponse {
                data: self.body.clone(),
                pos: 0,
            }))
        }
    }

    fn good_release(tag: &str, digest: &str, url: &str) -> Value {
        json!({
            "tag_name": tag,
            "name": "Astryx",
            "body": "ghi chu",
            "html_url": "https://github.com/thongkvq/Astryx/releases/tag/x",
            "published_at": "2026-12-20T00:00:00Z",
            "assets": [{
                "name": "Astryx_Setup_1.0.2.exe",
                "size": 5,
                "browser_download_url": url,
                "digest": digest,
            }],
        })
    }

    #[test]
    fn ota_parse_version_va_is_newer() {
        assert_eq!(parse_version("v1.2.3"), Ok((1, 2, 3)));
        assert_eq!(parse_version(" 1.2.3 "), Ok((1, 2, 3)));
        assert_eq!(
            parse_version("v1.2").map_err(|e| e.message),
            Err("Phiên bản không hợp lệ: 'v1.2'".to_string())
        );
        assert!(is_newer("v1.0.10", "v1.0.9"));
        assert!(!is_newer("v1.0.1", "v1.0.2"));
        assert!(!is_newer("abc", "v1.0.0"));
        assert!(is_newer_value(&json!([1, 2, 0]), &json!("1.1.9")));
    }

    #[test]
    fn ota_allowed_url_chan_host_la_va_userinfo() {
        let good = "https://github.com/thongkvq/Astryx/releases/download/v1.0.2/Astryx_Setup_1.0.2.exe";
        assert!(allowed_url(good));
        assert!(allowed_url("HTTPS://GitHub.COM:443/x"));
        assert!(allowed_url("https://@github.com/x"));
        assert!(!allowed_url("http://github.com/x"));
        assert!(!allowed_url("https://user@github.com/x"));
        assert!(!allowed_url("https://user:pass@github.com/x"));
        assert!(!allowed_url("https://github.com.evil.example/x"));
        assert!(!allowed_url("https://github.com./x"));
        assert!(!allowed_url("https://evilgithub.com/x"));
        assert!(!allowed_url("https://github.com\\@evil.com/x"));
        assert!(!allowed_url("file:///C:/x.exe"));
        assert!(!allowed_url(""));
        assert!(!allowed_url_value(&json!(12)));
    }

    #[test]
    fn ota_digest_va_release() {
        let sha = "a".repeat(64);
        let asset = json!({"digest": format!("SHA256:{}", sha.to_uppercase())});
        assert_eq!(parse_digest(&asset), sha);
        assert_eq!(parse_digest(&json!({"digest": "md5:abc"})), "");
        assert_eq!(parse_digest(&Value::Null), "");
        let rel = good_release("v1.0.2", &format!("sha256:{}", sha), "https://github.com/x/Astryx_Setup_1.0.2.exe");
        let s = summarize_release(&rel, "1.0.1");
        assert!(s.error.is_empty());
        assert!(s.newer);
        assert_eq!(s.latest, "1.0.2");
        assert_eq!(s.size, 5);
        assert_eq!(s.sha256, sha);
        let old = summarize_release(&good_release("v1.0.2", &format!("sha256:{}", sha), "http://github.com/x"), "1.0.1");
        assert_eq!(
            old.error,
            "Đường dẫn bộ cài không hợp lệ (chỉ tải từ HTTPS của GitHub)."
        );
        let same = summarize_release(&good_release("v1.0.1", &format!("sha256:{}", sha), "https://github.com/x"), "1.0.1");
        assert!(!same.newer);
        assert!(same.error.is_empty());
    }

    #[test]
    fn ota_fill_cfg_va_cleanup() {
        let mut cfg = json!({"update": {"auto_check": "no", "skip_version": "v1.0.2", "last_check": -5, "notified_version": "v1.0.1"}});
        let u = fill_cfg(&mut cfg);
        assert_eq!(u["auto_check"], json!(true));
        assert_eq!(u["skip_version"], json!("1.0.2"));
        assert_eq!(u["last_check"], json!(0));
        assert_eq!(u["notified_version"], json!("1.0.1"));

        let base = std::env::temp_dir().join(format!("ota_lib_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).expect("tao thu muc");
        for n in [
            "Astryx_Setup_1.0.0.exe",
            "Astryx_Setup_1.0.1.exe",
            "Astryx_Setup_1.0.2.exe",
            "Astryx_Setup_1.0.3.exe.part",
            "install.log",
        ] {
            fs::write(base.join(n), b"x").expect("tao file");
        }
        let mut removed: Vec<String> = cleanup(&base, "1.0.1")
            .iter()
            .filter_map(|p| p.file_name().map(|s| s.to_string_lossy().to_string()))
            .collect();
        removed.sort();
        assert_eq!(
            removed,
            vec![
                "Astryx_Setup_1.0.0.exe",
                "Astryx_Setup_1.0.1.exe",
                "Astryx_Setup_1.0.3.exe.part"
            ]
        );
        assert!(base.join("Astryx_Setup_1.0.2.exe").is_file());
        assert!(base.join("install.log").is_file());
        let _ = fs::remove_dir_all(&base);
        assert!(cleanup(&base, "1.0.1").is_empty());
    }

    #[test]
    fn ota_install_command_va_basename() {
        let cmd = install_command("C:\\x\\Astryx_Setup_1.0.2.exe", "C:\\u\\install.log");
        assert_eq!(cmd.len(), 6);
        assert_eq!(cmd[0], "C:\\x\\Astryx_Setup_1.0.2.exe");
        assert!(cmd.iter().any(|x| x == "/LOG=C:\\u\\install.log"));
        assert!(!cmd.iter().any(|x| x.to_uppercase().starts_with("/TASKS")));
        assert_eq!(
            basename_url_path("https://github.com/x/Astryx_Setup_1.0.2.exe?x=1"),
            "Astryx_Setup_1.0.2.exe"
        );
        assert_eq!(path_basename("/x/"), "");
    }

    #[test]
    fn ota_prerelease_chi_cho_current_va_cleanup() {
        // API public giu parity Python: prerelease/build khong hop le.
        assert!(parse_version("v2.0.0-alpha.1").is_err());
        assert!(parse_version("v2.0.0+build.1").is_err());
        assert!(parse_version("v1.2").is_err());
        assert!(!is_newer("v2.0.0", "2.0.0-alpha.1"));
        assert!(!is_newer("v2.0.0-alpha.2", "2.0.0-alpha.1"));

        let sha = "a".repeat(64);
        let stable = release_version("v2.0.0", "2.0.0", &sha);
        // Ban dang cai la prerelease van nhan ban on dinh 2.0.0.
        let s = summarize_release(&stable, "2.0.0-alpha.1");
        assert!(s.error.is_empty(), "error={}", s.error);
        assert!(s.newer);
        assert_eq!(s.latest, "2.0.0");
        assert_eq!(
            s.asset_url,
            "https://github.com/thongkvq/Astryx/releases/download/v2.0.0/Astryx_Setup_2.0.0.exe"
        );
        assert_eq!(s.sha256, sha);

        // Ban on dinh cu (1.2.3) khong duoc coi la moi hon prerelease 2.0.0.
        let old = release_version("v1.2.3", "1.2.3", &sha);
        let s_old = summarize_release(&old, "2.0.0-alpha.1");
        assert!(!s_old.newer);
        assert!(s_old.error.is_empty());
        // Ban on dinh hien tai (2.0.0) khong nhan lai ban cu hay prerelease.
        let s_same = summarize_release(&stable, "2.0.0");
        assert!(!s_same.newer);
        // Khong co feed beta: tag prerelease bi tu choi.
        let beta = release_version("v2.0.0-beta.1", "2.0.0-beta.1", &sha);
        let s_beta = summarize_release(&beta, "2.0.0");
        assert!(!s_beta.newer);
        assert_eq!(s_beta.error, "Tag phát hành không hợp lệ: v2.0.0-beta.1");
    }

    #[test]
    fn ota_cleanup_voi_current_prerelease() {
        let base = std::env::temp_dir().join(format!("ota_lib_pre_clean_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).expect("tao thu muc");
        for n in [
            "Astryx_Setup_1.2.3.exe",
            "Astryx_Setup_2.0.0-alpha.0.exe",
            "Astryx_Setup_2.0.0-alpha.1.exe",
            "Astryx_Setup_2.0.0-alpha.2.exe",
            "Astryx_Setup_2.0.0-beta.1.exe",
            "Astryx_Setup_2.0.0.exe",
            "Astryx_Setup_2.0.0-alpha.1.exe.part",
            "install.log",
        ] {
            fs::write(base.join(n), b"x").expect("tao file");
        }
        let mut removed: Vec<String> = cleanup(&base, "2.0.0-alpha.1")
            .iter()
            .filter_map(|p| p.file_name().map(|s| s.to_string_lossy().to_string()))
            .collect();
        removed.sort();
        assert_eq!(
            removed,
            vec![
                "Astryx_Setup_1.2.3.exe",
                "Astryx_Setup_2.0.0-alpha.0.exe",
                "Astryx_Setup_2.0.0-alpha.1.exe",
                "Astryx_Setup_2.0.0-alpha.1.exe.part",
            ]
        );
        for keep in [
            "Astryx_Setup_2.0.0-alpha.2.exe",
            "Astryx_Setup_2.0.0-beta.1.exe",
            "Astryx_Setup_2.0.0.exe",
            "install.log",
        ] {
            assert!(base.join(keep).is_file(), "phai giu {keep}");
        }
        // Current on dinh 2.0.0 xoa cac prerelease cung core va ban bang no.
        let mut removed2: Vec<String> = cleanup(&base, "2.0.0")
            .iter()
            .filter_map(|p| p.file_name().map(|s| s.to_string_lossy().to_string()))
            .collect();
        removed2.sort();
        assert_eq!(
            removed2,
            vec![
                "Astryx_Setup_2.0.0-alpha.2.exe",
                "Astryx_Setup_2.0.0-beta.1.exe",
                "Astryx_Setup_2.0.0.exe",
            ]
        );
        assert!(base.join("install.log").is_file());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn ota_user_agent_va_fallback_version_rust() {
        let rust_ver = env!("CARGO_PKG_VERSION");
        assert_eq!(resolve_app_version(None), rust_ver);
        assert_eq!(resolve_app_version(Some("\u{feff}\n  ")), rust_ver);
        assert_eq!(resolve_app_version(Some(" 2.1.0 \n")), "2.1.0");
        assert_eq!(app_version(), rust_ver);

        let fake = OtaTestHttp {
            request: Mutex::new(None),
            body: br#"{"tag_name":"v2.0.0"}"#.to_vec(),
        };
        let rel = fetch_latest(&fake, Duration::from_secs(1)).expect("fetch_latest");
        assert_eq!(rel["tag_name"], json!("v2.0.0"));
        let req = fake
            .request
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .expect("da goi HTTP");
        let ua = req
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("User-Agent"))
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        assert_eq!(ua, format!("Astryx-Updater/{}", rust_ver));
        assert_eq!(ua, format!("Astryx-Updater/{}", app_version()));
    }

    #[test]
    fn ota_updater_prerelease_nhan_stable() {
        let sha = "a".repeat(64);
        let release = release_version("v2.0.0", "2.0.0", &sha);
        let fake = Arc::new(OtaTestHttp {
            request: Mutex::new(None),
            body: serde_json::to_vec(&release).expect("json"),
        });
        let log: Arc<updater::LogFn> = Arc::new(|_m: &str| {});
        let opts = UpdaterOptions {
            log: Some(log),
            http: Some(fake as Arc<dyn HttpClient>),
            quit_delay: 0.01,
            ..Default::default()
        };
        let up = Updater::new("2.0.0-alpha.1", json!({}), opts);
        assert_eq!(up.check(true)["state"], "checking");
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let st = up.state();
            if st.state == "available" {
                assert_eq!(st.current, "2.0.0-alpha.1");
                assert_eq!(st.latest, "2.0.0");
                assert_eq!(st.tag, "v2.0.0");
                assert_eq!(st.error, "");
                break;
            }
            if Instant::now() >= deadline {
                panic!("cho updater available het gio: {:?}", st);
            }
            thread::sleep(Duration::from_millis(5));
        }
        up.stop();
    }
}
