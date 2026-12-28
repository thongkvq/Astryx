//! Port `turzx/quota.py` sang Rust.
//! Doc state.json cua quota-tray, dung khoi `"quota"` cho Metrics.
//! Khong goi mang, khong ghi file, khong panic tren du lieu vao.

use serde_json::{Map, Number, Value};

pub const STATE_ROOT_ENV: &str = "ASTRYX_QUOTA_ROOT";
pub const STATE_FILENAME: &str = "state.json";
pub const CACHE_TTL_SECONDS: f64 = 30.0;
pub const STALE_AFTER_SECONDS: i64 = 15 * 60;

// -- khoang trang / chuoi kieu Python ---------------------------------------

// Python str.isspace() = White_Space + U+001C..U+001F.
fn py_isspace(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}')
}

fn py_strip(s: &str) -> &str {
    s.trim_matches(py_isspace)
}

fn is_ascii_digit(c: u8) -> bool {
    c.is_ascii_digit()
}

// -- so thuc dac biet trong args: {"$f":"nan"|"inf"|"-inf"|"-0.0"} -----------

fn is_marker(value: &Value) -> Option<f64> {
    let obj = value.as_object()?;
    if obj.len() != 1 {
        return None;
    }
    let tag = obj.get("$f")?.as_str()?;
    match tag {
        "nan" => Some(f64::NAN),
        "inf" => Some(f64::INFINITY),
        "-inf" => Some(f64::NEG_INFINITY),
        "-0.0" => Some(-0.0_f64),
        _ => None,
    }
}

// Truthiness cua Python.
fn py_truthy(value: &Value) -> bool {
    if let Some(f) = is_marker(value) {
        return f != 0.0;
    }
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().map(|x| x != 0.0).unwrap_or(false),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

// -- repr/str kieu Python cho truong hop hiem (id pool khong phai chuoi) -----

fn py_float_repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".to_string();
    }
    if x.is_infinite() {
        return if x < 0.0 { "-inf".to_string() } else { "inf".to_string() };
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0.0".to_string() } else { "0.0".to_string() };
    }
    // Rust in ra chuoi chu so ngan nhat, cung tap voi repr() cua Python.
    let sci = format!("{:e}", x);
    let (mant, exp) = match sci.split_once('e') {
        Some(v) => v,
        None => return sci,
    };
    let exp: i32 = exp.parse().unwrap_or(0);
    let neg = mant.starts_with('-');
    let mant = mant.trim_start_matches('-');
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    if digits.is_empty() {
        return if neg { "-0.0".to_string() } else { "0.0".to_string() };
    }
    let decpt = exp + 1; // vi tri dau cham so voi chu so dau
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if decpt <= -4 || decpt > 16 {
        out.push(digits.as_bytes()[0] as char);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        if exp < 0 {
            out.push('-');
        } else {
            out.push('+');
        }
        let ae = exp.abs();
        if ae < 10 {
            out.push('0');
        }
        out.push_str(&ae.to_string());
    } else if decpt <= 0 {
        out.push_str("0.");
        for _ in 0..(-decpt) {
            out.push('0');
        }
        out.push_str(&digits);
    } else {
        let dlen = digits.len() as i32;
        if decpt >= dlen {
            out.push_str(&digits);
            for _ in 0..(decpt - dlen) {
                out.push('0');
            }
            out.push_str(".0");
        } else {
            let k = decpt as usize;
            out.push_str(&digits[..k]);
            out.push('.');
            out.push_str(&digits[k..]);
        }
    }
    out
}

fn py_str_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut out = String::new();
    out.push(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn py_repr(value: &Value) -> String {
    if let Some(f) = is_marker(value) {
        return py_float_repr(f);
    }
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else if let Some(f) = n.as_f64() {
                py_float_repr(f)
            } else {
                String::new()
            }
        }
        Value::String(s) => py_str_repr(s),
        Value::Array(a) => {
            let parts: Vec<String> = a.iter().map(py_repr).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(o) => {
            let parts: Vec<String> = o
                .iter()
                .map(|(k, v)| format!("{}: {}", py_str_repr(k), py_repr(v)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
    }
}

fn py_str_value(value: &Value) -> String {
    if let Some(f) = is_marker(value) {
        return py_float_repr(f);
    }
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Null => "None".to_string(),
        _ => py_repr(value),
    }
}

// -- float() cua Python -----------------------------------------------------

// Danh sach diem bat dau cac khoi 10 chu so thap phan Unicode (Nd, Unicode 15.1).
const ND_STARTS: [u32; 64] = [
    0x30, 0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66,
    0xDE6, 0xE50, 0xED0, 0xF20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90,
    0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0,
    0xFF10, 0x104A0, 0x10D30, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0,
    0x11650, 0x116C0, 0x11730, 0x118E0, 0x11950, 0x11C50, 0x11D50, 0x11DA0, 0x11F50, 0x16A60,
    0x16AC0, 0x16B50, 0x1D7CE, 0x1E140, 0x1E2F0, 0x1E4F0, 0x1E950, 0x1FBF0,
];

fn py_decimal_digit(c: char) -> Option<u32> {
    let u = c as u32;
    for &start in ND_STARTS.iter() {
        if u >= start && u < start + 10 {
            return Some(u - start);
        }
    }
    None
}

// Doi chuoi thanh ASCII nhu _PyUnicode_TransformDecimalAndSpaceToASCII.
fn py_float_transform(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if py_isspace(c) {
            out.push(' ');
        } else if let Some(d) = py_decimal_digit(c) {
            out.push((b'0' + d as u8) as char);
        } else if c.is_ascii() {
            out.push(c);
        } else {
            return None;
        }
    }
    Some(out)
}

// PyOS_string_to_double sau khi da doi sang ASCII (co '_' giua chu so).
fn py_float(s: &str) -> Option<f64> {
    let ascii = py_float_transform(s)?;
    let body = ascii.trim_matches(|c: char| c.is_ascii_whitespace());
    if body.is_empty() {
        return None;
    }
    // Kiem tra '_' phai nam giua hai chu so.
    let bytes = body.as_bytes();
    let mut cleaned = String::with_capacity(bytes.len());
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'_' {
            let prev = if i == 0 { 0 } else { bytes[i - 1] };
            let next = if i + 1 >= bytes.len() { 0 } else { bytes[i + 1] };
            if !is_ascii_digit(prev) || !is_ascii_digit(next) {
                return None;
            }
        } else {
            cleaned.push(b as char);
        }
    }
    // Kiem tra ngu phap so thuc kieu Python (da bo '_').
    let cb = cleaned.as_bytes();
    let mut i = 0usize;
    if i < cb.len() && (cb[i] == b'+' || cb[i] == b'-') {
        i += 1;
    }
    let rest = &cleaned[i..];
    let lower = rest.to_ascii_lowercase();
    if lower == "inf" || lower == "infinity" || lower == "nan" {
        let neg = cleaned.starts_with('-');
        let body_lower = lower;
        return Some(match body_lower.as_str() {
            "inf" | "infinity" => {
                if neg {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                }
            }
            _ => {
                if neg {
                    -f64::NAN
                } else {
                    f64::NAN
                }
            }
        });
    }
    let cb2 = rest.as_bytes();
    let mut j = 0usize;
    let mut digits_before = 0usize;
    while j < cb2.len() && is_ascii_digit(cb2[j]) {
        j += 1;
        digits_before += 1;
    }
    let mut digits_after = 0usize;
    if j < cb2.len() && cb2[j] == b'.' {
        j += 1;
        while j < cb2.len() && is_ascii_digit(cb2[j]) {
            j += 1;
            digits_after += 1;
        }
    }
    if digits_before == 0 && digits_after == 0 {
        return None;
    }
    if j < cb2.len() && (cb2[j] == b'e' || cb2[j] == b'E') {
        j += 1;
        if j < cb2.len() && (cb2[j] == b'+' || cb2[j] == b'-') {
            j += 1;
        }
        let mut exp_digits = 0usize;
        while j < cb2.len() && is_ascii_digit(cb2[j]) {
            j += 1;
            exp_digits += 1;
        }
        if exp_digits == 0 {
            return None;
        }
    }
    if j != cb2.len() {
        return None;
    }
    // cleaned la ASCII hop le; Rust parse::<f64> lam tron dung nhu strtod.
    cleaned.parse::<f64>().ok()
}

// -- state path (ntpath) ----------------------------------------------------

/// Tach drive/root/tail giong ntpath.splitroot (chi xet ky tu, khong goi Windows).
fn nt_splitroot(p: &str) -> (String, String, String) {
    let chars: Vec<char> = p.chars().collect();
    let normp: Vec<char> = chars.iter().map(|&c| if c == '/' { '\\' } else { c }).collect();
    let take = |a: usize, b: usize| -> String {
        let n = chars.len();
        let a = a.min(n);
        let b = b.min(n);
        if a >= b {
            String::new()
        } else {
            chars[a..b].iter().collect()
        }
    };
    if normp.first() == Some(&'\\') {
        if normp.get(1) == Some(&'\\') {
            let is_unc = normp.len() >= 8
                && normp[..8]
                    .iter()
                    .collect::<String>()
                    .to_uppercase()
                    == "\\\\?\\UNC\\";
            let start = if is_unc { 8 } else { 2 };
            let index = (start..normp.len()).find(|&i| normp[i] == '\\');
            let index = match index {
                Some(i) => i,
                None => return (p.to_string(), String::new(), String::new()),
            };
            let index2 = ((index + 1)..normp.len()).find(|&i| normp[i] == '\\');
            let index2 = match index2 {
                Some(i) => i,
                None => return (p.to_string(), String::new(), String::new()),
            };
            // Cat theo chi so cua normp nhung tren chuoi goc p.
            return (take(0, index2), take(index2, index2 + 1), take(index2 + 1, chars.len()));
        }
        // Duong tuong doi co root, vd "\Windows".
        return (String::new(), take(0, 1), take(1, chars.len()));
    }
    if normp.get(1) == Some(&':') {
        if normp.get(2) == Some(&'\\') {
            return (take(0, 2), take(2, 3), take(3, chars.len()));
        }
        return (take(0, 2), String::new(), take(2, chars.len()));
    }
    (String::new(), String::new(), p.to_string())
}

/// ntpath.join(path, next) cho dung mot phan tu.
fn ntpath_join(path: &str, next: &str) -> String {
    let (mut rd, mut rr, mut rp) = nt_splitroot(path);
    let (pd, pr, pp) = nt_splitroot(next);
    if !pr.is_empty() {
        if !pd.is_empty() || rd.is_empty() {
            rd = pd;
        }
        rr = pr;
        rp = pp;
    } else if !pd.is_empty() && pd != rd {
        if pd.to_lowercase() != rd.to_lowercase() {
            rd = pd;
            rr = pr;
            rp = pp;
        } else {
            rd = pd;
            if !rp.is_empty() && !rp.ends_with('\\') && !rp.ends_with('/') {
                rp.push('\\');
            }
            rp.push_str(&pp);
        }
    } else {
        if !rp.is_empty() && !rp.ends_with('\\') && !rp.ends_with('/') {
            rp.push('\\');
        }
        rp.push_str(&pp);
    }
    if !rp.is_empty() && rr.is_empty() && !rd.is_empty() {
        let last = rd.chars().last().unwrap_or('\0');
        if last != ':' && last != '\\' && last != '/' {
            return format!("{}\\{}", rd, rp);
        }
    }
    format!("{}{}{}", rd, rr, rp)
}

// -- root/path --------------------------------------------------------------

pub fn state_roots(root_env: Option<&str>) -> Vec<String> {
    let raw = root_env.unwrap_or("");
    let mut roots: Vec<String> = Vec::new();
    for part in raw.split(';') {
        let part = py_strip(part).trim_matches('"');
        if !part.is_empty() && !roots.iter().any(|r| r == part) {
            roots.push(part.to_string());
        }
    }
    roots
}

pub fn _candidates(is_nt: bool, computer_name: Option<&str>, root_env: Option<&str>) -> Vec<String> {
    if !is_nt {
        return Vec::new();
    }
    let name = py_strip(computer_name.unwrap_or("")).to_lowercase();
    if name.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    for root in state_roots(root_env) {
        let p = ntpath_join(&ntpath_join(&root, &name), STATE_FILENAME);
        if !out.iter().any(|x| x == &p) {
            out.push(p);
        }
    }
    out
}

pub fn default_state_path(
    is_nt: bool,
    computer_name: Option<&str>,
    root_env: Option<&str>,
) -> Option<String> {
    _candidates(is_nt, computer_name, root_env).into_iter().next()
}

pub fn state_paths(
    override_path: &Value,
    is_nt: bool,
    computer_name: Option<&str>,
    root_env: Option<&str>,
) -> Result<Vec<String>, String> {
    if py_truthy(override_path) {
        return match override_path {
            Value::String(s) => Ok(vec![s.clone()]),
            _ => Err("TypeError".to_string()),
        };
    }
    Ok(_candidates(is_nt, computer_name, root_env))
}

// -- cache doc --------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct CacheEntry {
    pub checked: f64,
    pub mtime: Option<f64>,
    pub doc: Option<Value>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cache {
    pub entries: Vec<(String, CacheEntry)>,
}

impl Cache {
    pub fn new() -> Self {
        Cache { entries: Vec::new() }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

pub fn clear_cache(cache: &mut Cache) {
    cache.clear();
}

pub trait QuotaFs {
    fn stat_mtime(&self, path: &str) -> Option<f64>;
    fn read_text(&self, path: &str) -> Option<Vec<u8>>;
}

pub struct RealFs;

impl QuotaFs for RealFs {
    fn stat_mtime(&self, path: &str) -> Option<f64> {
        let meta = std::fs::metadata(path).ok()?;
        let modified = meta.modified().ok()?;
        match modified.duration_since(std::time::UNIX_EPOCH) {
            Ok(d) => Some(d.as_secs_f64()),
            Err(e) => Some(-e.duration().as_secs_f64()),
        }
    }

    fn read_text(&self, path: &str) -> Option<Vec<u8>> {
        std::fs::read(path).ok()
    }
}

fn cache_pos(cache: &Cache, key: &str) -> Option<usize> {
    cache.entries.iter().position(|(k, _)| k == key)
}

pub fn _read_doc(path: &str, cache: &mut Cache, now: f64, fs: &dyn QuotaFs) -> Option<Value> {
    let key = path;
    if let Some(idx) = cache_pos(cache, key) {
        let entry = &cache.entries[idx].1;
        if now - entry.checked < CACHE_TTL_SECONDS {
            return entry.doc.clone();
        }
    }

    let mtime = fs.stat_mtime(key);

    if let Some(idx) = cache_pos(cache, key) {
        let entry = &mut cache.entries[idx].1;
        if mtime.is_some() && mtime == entry.mtime {
            entry.checked = now;
            return entry.doc.clone();
        }
    }

    let mut doc: Option<Value> = None;
    if mtime.is_some() {
        if let Some(bytes) = fs.read_text(key) {
            if let Ok(text) = std::str::from_utf8(&bytes) {
                if let Ok(v) = serde_json::from_str::<Value>(text) {
                    if !v.is_null() {
                        doc = Some(v);
                    }
                }
            }
        }
    }

    let new_entry = CacheEntry {
        checked: now,
        mtime,
        doc: doc.clone(),
    };
    if let Some(idx) = cache_pos(cache, key) {
        cache.entries[idx].1 = new_entry;
    } else {
        cache.entries.push((key.to_string(), new_entry));
    }
    doc
}

// -- load/build -------------------------------------------------------------

pub fn load(
    path: &Value,
    now: &DateTime,
    is_nt: bool,
    computer_name: Option<&str>,
    root_env: Option<&str>,
    cache: &mut Cache,
    now_monotonic: f64,
    fs: &dyn QuotaFs,
) -> Result<Option<Value>, String> {
    let paths: Vec<String> = if py_truthy(path) {
        match path {
            Value::String(s) => vec![s.clone()],
            _ => return Err("TypeError".to_string()),
        }
    } else {
        state_paths(&Value::Null, is_nt, computer_name, root_env)?
    };
    for candidate in paths.iter() {
        let doc = _read_doc(candidate, cache, now_monotonic, fs);
        if let Some(d) = doc {
            if d.is_object() {
                if let Ok(block) = _build(&d, now) {
                    return Ok(Some(block));
                }
            }
        }
    }
    Ok(None)
}

const SOURCE_TOLERANCE_SECONDS: f64 = 5.0 * 60.0;
const RETENTION_SECONDS: f64 = 6.0 * 60.0 * 60.0;
const POOLS: [(&str, &str); 5] = [
    ("claude", "Claude"),
    ("chatgpt", "GPT Plus"),
    ("chatgptbiz", "GPT Biz"),
    ("gemini", "Gemini"),
    ("opencode", "DeepSeek"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Override,
    Server(usize),
    Pc(usize),
}

impl Source {
    fn label(self) -> String {
        match self {
            Self::Override => "tệp cấu hình".into(),
            Self::Server(root) => format!("máy chủ (gốc {})", root + 1),
            Self::Pc(root) => format!("máy cá nhân (gốc {})", root + 1),
        }
    }
}

#[derive(Clone, Copy)]
struct SampleTime {
    saved_at: Option<DateTime>,
    first_seen: f64,
}

impl SampleTime {
    fn age(self, now: &DateTime) -> Option<f64> {
        self.saved_at
            .map(|saved| seconds_between(now, &saved))
            .filter(|age| *age >= -SOURCE_TOLERANCE_SECONDS)
    }

    fn expired(self, now: &DateTime, mono: f64) -> bool {
        mono - self.first_seen >= RETENTION_SECONDS
            || self.age(now).is_some_and(|age| age >= RETENTION_SECONDS)
    }

    fn stale(self, now: &DateTime) -> bool {
        self.age(now)
            .is_none_or(|age| age > STALE_AFTER_SECONDS as f64)
    }
}

fn seconds_between(a: &DateTime, b: &DateTime) -> f64 {
    (i128::from(a.secs) - i128::from(b.secs)) as f64
        + (f64::from(a.micros) - f64::from(b.micros)) / 1_000_000.0
}

#[derive(Clone)]
struct MergedDoc {
    time: SampleTime,
    pools: [Option<Value>; POOLS.len()],
}

struct MergedFile {
    checked: f64,
    mtime: Option<f64>,
    doc: Option<MergedDoc>,
}

#[derive(Clone)]
struct RememberedPool {
    value: Value,
    time: SampleTime,
    source: Source,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PoolStatus {
    source: Source,
    cached: bool,
    stale: bool,
}

#[derive(Default)]
pub struct MergedCache {
    files: std::collections::HashMap<String, MergedFile>,
    override_path: Option<String>,
    remembered: [Option<RememberedPool>; POOLS.len()],
    status: [Option<PoolStatus>; POOLS.len()],
}

impl MergedCache {
    fn read(
        &mut self,
        path: &str,
        monotonic: &impl Fn() -> f64,
        fs: &dyn QuotaFs,
    ) -> Option<MergedDoc> {
        if let Some(entry) = self.files.get(path) {
            if monotonic() - entry.checked < CACHE_TTL_SECONDS {
                return entry.doc.clone();
            }
        }
        let mtime = fs.stat_mtime(path);
        if let Some(entry) = self.files.get_mut(path) {
            if entry.doc.is_some() && mtime.is_some() && mtime == entry.mtime {
                entry.checked = monotonic();
                return entry.doc.clone();
            }
        }
        // Doc lai sau loi du mtime chua doi.
        let value = mtime
            .and_then(|_| fs.read_text(path))
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        let checked = monotonic();
        let doc = value.and_then(|value| {
            let obj = value.as_object()?;
            let saved_at = obj
                .get("saved_at")
                .and_then(|v| _parse_dt(v).ok().flatten());
            let claude = obj.get("claude").filter(|section| section_ok(section));
            let quota = obj.get("quota").filter(|section| section_ok(section));
            let pools = std::array::from_fn(|i| {
                let (id, name) = POOLS[i];
                let pool = if id == "claude" {
                    _claude_pool(claude?)
                } else {
                    let section = quota?;
                    let raw = section["data"]["pools"]
                        .as_array()?
                        .iter()
                        .find(|pool| meta_pool_id_of(&pool["id"]) == Some(id))?;
                    if !section_ok(raw) {
                        return None;
                    }
                    _meta_pool(section, id, name)
                };
                pool["buckets"]
                    .as_array()?
                    .iter()
                    .any(|bucket| bucket["left"].is_number())
                    .then_some(pool)
            });
            Some(MergedDoc {
                time: SampleTime {
                    saved_at,
                    first_seen: checked,
                },
                pools,
            })
        });
        self.files.insert(
            path.to_string(),
            MergedFile {
                checked,
                mtime,
                doc: doc.clone(),
            },
        );
        doc
    }
}

fn section_ok(section: &Value) -> bool {
    section.is_object() && section["error"].is_null()
}

/// Nap quota TURZX va tra thong bao chi khi nguon/trang thai cua pool thay doi.
pub fn load_merged(
    override_path: Option<&str>,
    now: &DateTime,
    computer_name: Option<&str>,
    root_env: Option<&str>,
    cache: &mut MergedCache,
    monotonic: impl Fn() -> f64,
    fs: &dyn QuotaFs,
) -> (Option<Value>, Vec<String>) {
    let override_path = override_path.map(py_strip).filter(|p| !p.is_empty());
    if cache.override_path.as_deref() != override_path {
        cache.override_path = override_path.map(str::to_string);
        cache.remembered.fill(None);
        cache.status.fill(None);
    }

    let mut preferred = None;
    let mut pc = None;
    if let Some(path) = override_path {
        preferred = cache
            .read(path, &monotonic, fs)
            .map(|doc| (Source::Override, doc));
    } else {
        let name = py_strip(computer_name.unwrap_or("")).to_lowercase();
        for (index, root) in state_roots(root_env).iter().enumerate() {
            let server_path = ntpath_join(&ntpath_join(root, "server"), STATE_FILENAME);
            preferred = cache
                .read(&server_path, &monotonic, fs)
                .map(|doc| (Source::Server(index), doc));
            if !name.is_empty() && name != "server" {
                let pc_path = ntpath_join(&ntpath_join(root, &name), STATE_FILENAME);
                pc = cache
                    .read(&pc_path, &monotonic, fs)
                    .map(|doc| (Source::Pc(index), doc));
            }
            if preferred.is_some() || pc.is_some() {
                break;
            }
        }
    }

    let mono = monotonic();
    let mut pools = Vec::new();
    let mut logs = Vec::new();
    let mut all_stale = true;
    for (i, (_, name)) in POOLS.iter().enumerate() {
        let candidate = |input: Option<&(Source, MergedDoc)>| {
            let (source, doc) = input?;
            let value = doc.pools[i].as_ref()?;
            Some(RememberedPool {
                value: value.clone(),
                time: doc.time,
                source: *source,
            })
        };
        let primary = candidate(preferred.as_ref());
        let current = match (primary, candidate(pc.as_ref())) {
            (Some(server), Some(pc)) => match (server.time.age(now), pc.time.age(now)) {
                (None, Some(_)) => Some(pc),
                (Some(server_age), Some(pc_age))
                    if server_age - pc_age > SOURCE_TOLERANCE_SECONDS =>
                {
                    Some(pc)
                }
                _ => Some(server),
            },
            (primary, pc) => primary.or(pc),
        };

        let remembered = &mut cache.remembered[i];
        let cached = current.is_none();
        if current.is_some() {
            *remembered = current;
        } else if remembered
            .as_ref()
            .is_some_and(|pool| pool.time.expired(now, mono))
        {
            *remembered = None;
        }
        let status = remembered.as_ref().map(|pool| {
            let stale = pool.time.stale(now);
            all_stale &= stale;
            let mut value = pool.value.clone();
            value["stale"] = Value::Bool(stale);
            pools.push(value);
            PoolStatus {
                source: pool.source,
                cached,
                stale,
            }
        });
        log_pool_change(name, cache.status[i], status, &mut logs);
        cache.status[i] = status;
    }

    let block = (!pools.is_empty()).then(|| {
        serde_json::json!({
            "stale": all_stale,
            "pools": pools,
        })
    });
    (block, logs)
}

fn log_pool_change(
    name: &str,
    previous: Option<PoolStatus>,
    current: Option<PoolStatus>,
    logs: &mut Vec<String>,
) {
    if previous == current {
        return;
    }
    let Some(status) = current else {
        logs.push(format!("Quota AI {name} đã hết hạn lưu."));
        return;
    };
    if previous.is_none_or(|old| old.source != status.source || old.cached != status.cached) {
        let action = if status.cached {
            "đang dùng số đã nhớ từ"
        } else {
            "đang lấy số từ"
        };
        logs.push(format!(
            "Quota AI {name} {action} {}.",
            status.source.label()
        ));
    }
    if status.stale && previous.is_none_or(|old| !old.stale) {
        logs.push(format!("Quota AI {name} đã chuyển sang số cũ."));
    } else if !status.stale
        && previous.is_some_and(|old| old.stale || (old.cached && !status.cached))
    {
        logs.push(format!("Quota AI {name} đã có lại số mới."));
    }
}

fn fnum(x: f64) -> Value {
    match Number::from_f64(x) {
        Some(n) => Value::Number(n),
        None => Value::Null,
    }
}

pub fn _build(doc: &Value, now: &DateTime) -> Result<Value, String> {
    let obj = doc.as_object().ok_or_else(|| "AttributeError".to_string())?;
    let mut pools: Vec<Value> = Vec::new();
    let claude = _claude_pool(obj.get("claude").unwrap_or(&Value::Null));
    if !claude.is_null() {
        pools.push(claude);
    }
    let quota_section = obj.get("quota").unwrap_or(&Value::Null);
    for (pool_id, name) in [
        ("chatgpt", "GPT Plus"),
        ("chatgptbiz", "GPT Biz"),
        ("gemini", "Gemini"),
        ("opencode", "DeepSeek"),
    ] {
        let pool = _meta_pool(quota_section, pool_id, name);
        if !pool.is_null() {
            pools.push(pool);
        }
    }
    let stale = _is_stale(obj.get("saved_at").unwrap_or(&Value::Null), now)?;
    let mut out = Map::new();
    out.insert("stale".to_string(), Value::Bool(stale));
    out.insert("pools".to_string(), Value::Array(pools));
    Ok(Value::Object(out))
}

pub fn _claude_pool(section: &Value) -> Value {
    let data = match section {
        Value::Object(o) => o.get("data"),
        _ => None,
    };
    let data = match data.and_then(|d| d.as_object()) {
        Some(o) => o,
        None => return Value::Null,
    };
    if let Some(Value::Bool(false)) = data.get("logged_in") {
        return Value::Null;
    }
    let fallback_verdict = data.get("verdict").cloned().unwrap_or(Value::Null);
    let mut buckets: Vec<Value> = Vec::new();
    if let Some(Value::Array(items)) = data.get("buckets") {
        for item in items {
            let bucket = _bucket(item, "left", false, &fallback_verdict);
            if !bucket.is_null() {
                buckets.push(bucket);
            }
        }
    }
    if buckets.is_empty() {
        return Value::Null;
    }
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String("claude".to_string()));
    out.insert("name".to_string(), Value::String("Claude".to_string()));
    out.insert("buckets".to_string(), Value::Array(buckets));
    Value::Object(out)
}

const META_POOL_IDS: [(&str, &str); 4] = [
    ("chatgpt", "chatgpt"),
    ("chatgpt-business", "chatgptbiz"),
    ("gemini", "gemini"),
    ("opencode-go", "opencode"),
];

fn meta_pool_id_of(id: &Value) -> Option<&'static str> {
    let raw = if py_truthy(id) { py_str_value(id) } else { String::new() };
    for (k, v) in META_POOL_IDS.iter() {
        if *k == raw {
            return Some(*v);
        }
    }
    None
}

pub fn _meta_pool(section: &Value, pool_id: &str, name: &str) -> Value {
    let data = match section {
        Value::Object(o) => o.get("data"),
        _ => None,
    };
    let raw_pools = match data.and_then(|d| d.as_object()) {
        Some(o) => o.get("pools"),
        None => None,
    };
    let raw_pools = match raw_pools {
        Some(Value::Array(a)) => a,
        _ => return Value::Null,
    };
    for raw in raw_pools.iter() {
        let raw = match raw.as_object() {
            Some(o) => o,
            None => continue,
        };
        let mapped = match raw.get("id") {
            Some(id) => meta_pool_id_of(id),
            None => meta_pool_id_of(&Value::Null),
        };
        if mapped != Some(pool_id) {
            continue;
        }
        let mut buckets: Vec<Value> = Vec::new();
        if let Some(Value::Array(items)) = raw.get("buckets") {
            for item in items {
                let bucket = _bucket(item, "remaining", true, &Value::Null);
                if !bucket.is_null() {
                    buckets.push(bucket);
                }
            }
        }
        if buckets.is_empty() {
            return Value::Null;
        }
        let mut out = Map::new();
        out.insert("id".to_string(), Value::String(pool_id.to_string()));
        out.insert("name".to_string(), Value::String(name.to_string()));
        out.insert("buckets".to_string(), Value::Array(buckets));
        return Value::Object(out);
    }
    Value::Null
}

pub fn _bucket(
    item: &Value,
    left_key: &str,
    percent_from_fraction: bool,
    fallback_verdict: &Value,
) -> Value {
    let obj = match item.as_object() {
        Some(o) => o,
        None => return Value::Null,
    };
    let label_src: &Value = match obj.get("label") {
        Some(v) if py_truthy(v) => v,
        _ => obj.get("window").unwrap_or(&Value::Null),
    };
    let label = _map_label(label_src);
    let left = _left(obj.get(left_key).unwrap_or(&Value::Null), percent_from_fraction);
    let reset = match obj.get("reset") {
        Some(Value::String(s)) if !s.is_empty() => Value::String(s.clone()),
        _ => Value::Null,
    };
    let verdict_raw: &Value = match obj.get("verdict") {
        Some(v) if !v.is_null() => v,
        _ => fallback_verdict,
    };
    let verdict = match verdict_raw {
        Value::String(s) if !s.is_empty() => Value::String(s.clone()),
        _ => Value::Null,
    };
    let mut out = Map::new();
    out.insert("label".to_string(), Value::String(label));
    out.insert(
        "left".to_string(),
        match left {
            Some(x) => fnum(x),
            None => Value::Null,
        },
    );
    out.insert("reset".to_string(), reset);
    out.insert("verdict".to_string(), verdict);
    Value::Object(out)
}

pub fn _map_label(value: &Value) -> String {
    let s = match value {
        Value::String(s) => s,
        _ => return String::new(),
    };
    let key = py_strip(s);
    let lookup = |k: &str| -> Option<&'static str> {
        match k {
            "5h" => Some("5h"),
            "rolling" => Some("5h"),
            "tuần" => Some("tuần"),
            "tuan" => Some("tuần"),
            "weekly" => Some("tuần"),
            "tháng" => Some("tháng"),
            "thang" => Some("tháng"),
            "monthly" => Some("tháng"),
            _ => None,
        }
    };
    if let Some(v) = lookup(key) {
        return v.to_string();
    }
    let lower = key.to_lowercase();
    if let Some(v) = lookup(&lower) {
        return v.to_string();
    }
    key.to_string()
}

pub fn _left(value: &Value, percent_from_fraction: bool) -> Option<f64> {
    let mut num = _to_float(value)?;
    if percent_from_fraction && num <= 1.0 {
        num *= 100.0;
    }
    Some(clamp_f64(num))
}

pub fn _to_float(value: &Value) -> Option<f64> {
    if let Some(f) = is_marker(value) {
        return Some(f);
    }
    match value {
        Value::Null => None,
        Value::Bool(_) => None,
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            let cleaned = s.trim_matches(py_isspace).replace('%', "").replace(',', ".");
            py_float(&cleaned)
        }
        _ => None,
    }
}

fn clamp_f64(x: f64) -> f64 {
    // max(0.0, min(100.0, x)) voi luat Python.
    let y = if x < 100.0 { x } else { 100.0 };
    if y > 0.0 {
        y
    } else {
        0.0
    }
}

pub fn _clamp(value: &Value) -> Result<Value, String> {
    if let Some(f) = is_marker(value) {
        return Ok(fnum(clamp_f64(f)));
    }
    match value {
        Value::Bool(b) => Ok(if *b {
            Value::Bool(true)
        } else {
            fnum(0.0)
        }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                if i > 0 && i < 100 {
                    return Ok(Value::Number(n.clone()));
                }
                return Ok(fnum(if i <= 0 { 0.0 } else { 100.0 }));
            }
            if let Some(u) = n.as_u64() {
                if u > 0 && u < 100 {
                    return Ok(Value::Number(n.clone()));
                }
                return Ok(fnum(if u == 0 { 0.0 } else { 100.0 }));
            }
            if let Some(f) = n.as_f64() {
                return Ok(fnum(clamp_f64(f)));
            }
            Err("TypeError".to_string())
        }
        _ => Err("TypeError".to_string()),
    }
}

// -- thoi gian --------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateTime {
    pub secs: i64,
    pub micros: u32,
}

impl DateTime {
    pub fn to_iso(&self) -> String {
        let days = self.secs.div_euclid(86_400);
        let rem = self.secs.rem_euclid(86_400);
        let (y, m, d) = civil_from_days(days);
        let hh = rem / 3600;
        let mm = (rem % 3600) / 60;
        let ss = rem % 60;
        let mut out = format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            y, m, d, hh, mm, ss
        );
        if self.micros != 0 {
            out.push_str(&format!(".{:06}", self.micros));
        }
        out.push_str("+00:00");
        out
    }
}

fn is_leap(y: i64) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap(y) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn check_date_args(y: i64, m: i64, d: i64) -> bool {
    if !(1..=9999).contains(&y) {
        return false;
    }
    if !(1..=12).contains(&m) {
        return false;
    }
    d >= 1 && d <= days_in_month(y, m)
}

fn check_time_args(h: i64, mi: i64, s: i64, us: i64) -> bool {
    (0..=23).contains(&h) && (0..=59).contains(&mi) && (0..=59).contains(&s) && (0..=999_999).contains(&us)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_before_year(y: i64) -> i64 {
    let y = y - 1;
    y * 365 + y / 4 - y / 100 + y / 400
}

fn days_before_month(y: i64, m: i64) -> i64 {
    const CUM: [i64; 13] = [0, 0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    CUM[m as usize] + if m > 2 && is_leap(y) { 1 } else { 0 }
}

fn ymd2ord(y: i64, m: i64, d: i64) -> i64 {
    days_before_year(y) + days_before_month(y, m) + d
}

fn weekday(y: i64, m: i64, d: i64) -> i64 {
    (ymd2ord(y, m, d) + 6) % 7
}

fn iso_week1_monday(year: i64) -> i64 {
    let firstday = ymd2ord(year, 1, 1);
    let firstweekday = (firstday + 6) % 7;
    let mut week1monday = firstday - firstweekday;
    if firstweekday > 3 {
        week1monday += 7;
    }
    week1monday
}

fn ord_to_ymd(ord: i64) -> (i64, i64, i64) {
    // ord=1 la 0001-01-01; 0001-01-01 = days_from_civil(1,1,1) = -719162.
    civil_from_days(ord - 1 - 719_162)
}

fn iso_to_ymd(iso_year: i64, iso_week: i64, iso_day: i64) -> Option<(i64, i64, i64)> {
    if !(1..=9999).contains(&iso_year) {
        return None;
    }
    if iso_week <= 0 || iso_week >= 53 {
        let mut out_of_range = true;
        if iso_week == 53 {
            let first_weekday = weekday(iso_year, 1, 1);
            if first_weekday == 3 || (first_weekday == 2 && is_leap(iso_year)) {
                out_of_range = false;
            }
        }
        if out_of_range {
            return None;
        }
    }
    if !(1..=7).contains(&iso_day) {
        return None;
    }
    let day_1 = iso_week1_monday(iso_year);
    let day_offset = (iso_week - 1) * 7 + (iso_day - 1);
    let (y, m, d) = ord_to_ymd(day_1 + day_offset);
    if !(1..=9999).contains(&y) {
        return None;
    }
    Some((y, m, d))
}

// -- fromisoformat (port Modules/_datetimemodule.c CPython 3.13.5) ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IsoError {
    ValueError,
    OverflowError,
}

fn byte_at(b: &[u8], i: usize) -> u8 {
    b.get(i).copied().unwrap_or(0)
}

fn parse_digits_b(b: &[u8], mut p: usize, count: usize, out: &mut i32) -> Option<usize> {
    let mut v: i32 = 0;
    for _ in 0..count {
        let d = byte_at(b, p);
        if !is_ascii_digit(d) {
            return None;
        }
        v = v * 10 + (d - b'0') as i32;
        p += 1;
    }
    *out = v;
    Some(p)
}

fn find_isoformat_separator(b: &[u8]) -> isize {
    let len = b.len() as isize;
    if len == 7 {
        return 7;
    }
    if byte_at(b, 4) == b'-' {
        if byte_at(b, 5) == b'W' {
            if len < 8 {
                return -1;
            }
            if len > 8 && byte_at(b, 8) == b'-' {
                if len == 9 {
                    return -1;
                }
                if len > 10 && is_ascii_digit(byte_at(b, 10)) {
                    return 8;
                }
                return 10;
            }
            return 8;
        }
        return 10;
    }
    if byte_at(b, 4) == b'W' {
        let mut idx: usize = 7;
        while idx < b.len() && is_ascii_digit(b[idx]) {
            idx += 1;
        }
        if (idx as isize) < 9 {
            return idx as isize;
        }
        return if idx % 2 == 0 { 7 } else { 8 };
    }
    8
}

fn parse_isoformat_date(b: &[u8], len: usize) -> Option<(i64, i64, i64)> {
    let mut year: i32 = 0;
    let mut p = parse_digits_b(b, 0, 4, &mut year)?;
    let uses_sep = byte_at(b, p) == b'-';
    if uses_sep {
        p += 1;
    }
    if byte_at(b, p) == b'W' {
        p += 1;
        let mut week: i32 = 0;
        p = parse_digits_b(b, p, 2, &mut week)?;
        let day: i32;
        if p < len {
            if uses_sep {
                if byte_at(b, p) != b'-' {
                    return None;
                }
                p += 1;
            }
            let mut d: i32 = 0;
            parse_digits_b(b, p, 1, &mut d)?;
            day = d;
        } else {
            day = 1;
        }
        return iso_to_ymd(year as i64, week as i64, day as i64);
    }
    let mut month: i32 = 0;
    p = parse_digits_b(b, p, 2, &mut month)?;
    if uses_sep {
        if byte_at(b, p) != b'-' {
            return None;
        }
        p += 1;
    }
    let mut day: i32 = 0;
    parse_digits_b(b, p, 2, &mut day)?;
    Some((year as i64, month as i64, day as i64))
}

// Tra ve (status, [h,m,s,us]); status 0 = het chuoi, 1 = con ky tu, <0 = loi (tra Err).
fn parse_hh_mm_ss_ff(b: &[u8], start: usize, end: usize) -> Result<(i32, [i32; 4]), ()> {
    let mut vals = [0i32; 4];
    let mut p = start;
    let mut has_sep = true;
    let correction = [100_000i32, 10_000, 1_000, 100, 10];
    for i in 0..3 {
        p = parse_digits_b(b, p, 2, &mut vals[i]).ok_or(())?;
        let c = byte_at(b, p);
        p += 1;
        if i == 0 {
            has_sep = c == b':';
        }
        if p >= end {
            return Ok((if c != 0 { 1 } else { 0 }, vals));
        }
        if has_sep && c == b':' {
            continue;
        }
        if c == b'.' || c == b',' {
            break;
        }
        if !has_sep {
            p -= 1;
        } else {
            return Err(());
        }
    }
    let rem = end.saturating_sub(p);
    let to_parse = rem.min(6);
    p = parse_digits_b(b, p, to_parse, &mut vals[3]).ok_or(())?;
    if to_parse < 6 {
        vals[3] *= correction[to_parse - 1];
    }
    while is_ascii_digit(byte_at(b, p)) {
        p += 1;
    }
    Ok((if byte_at(b, p) != 0 { 1 } else { 0 }, vals))
}

fn parse_isoformat_time(b: &[u8]) -> Result<(i64, i64, i64, i64, Option<i64>), ()> {
    let len = b.len();
    let mut tz_pos = 0usize;
    while tz_pos < len {
        let c = b[tz_pos];
        if c == b'Z' || c == b'+' || c == b'-' {
            break;
        }
        tz_pos += 1;
    }
    let (status, vals) = parse_hh_mm_ss_ff(b, 0, tz_pos)?;
    let (h, mi, se, us) = (vals[0] as i64, vals[1] as i64, vals[2] as i64, vals[3] as i64);
    if tz_pos == len {
        if status == 1 {
            return Err(());
        }
        return Ok((h, mi, se, us, None));
    }
    let z = b[tz_pos];
    if z == b'Z' {
        if tz_pos + 1 != len {
            return Err(());
        }
        return Ok((h, mi, se, us, Some(0)));
    }
    let sign: i64 = if z == b'-' { -1 } else { 1 };
    let tz_start = tz_pos + 1;
    let (rv2, tval) = parse_hh_mm_ss_ff(b, tz_start, len)?;
    if rv2 != 0 {
        return Err(());
    }
    // Giong tzinfo_from_isoformat_results: tzoffset == 0 -> UTC, bo qua micro giay.
    let tz_secs = sign * (tval[0] as i64 * 3600 + tval[1] as i64 * 60 + tval[2] as i64);
    if tz_secs == 0 {
        return Ok((h, mi, se, us, Some(0)));
    }
    let total = tz_secs * 1_000_000 + sign * tval[3] as i64;
    if total <= -86_400_000_000 || total >= 86_400_000_000 {
        return Err(());
    }
    Ok((h, mi, se, us, Some(total)))
}

fn fromisoformat(s: &str) -> Result<DateTime, IsoError> {
    if s.chars().count() < 7 {
        return Err(IsoError::ValueError);
    }
    let bytes = s.as_bytes();
    let len_bytes = bytes.len();
    let sep = find_isoformat_separator(bytes);
    if sep < 0 {
        return Err(IsoError::ValueError);
    }
    let sep = sep as usize;
    let (y, m, d) = parse_isoformat_date(bytes, sep).ok_or(IsoError::ValueError)?;
    if !check_date_args(y, m, d) {
        return Err(IsoError::ValueError);
    }
    let mut hour: i64 = 0;
    let mut minute: i64 = 0;
    let mut second: i64 = 0;
    let mut micro: i64 = 0;
    let mut tz: Option<i64> = None;
    if len_bytes > sep {
        let c = bytes[sep];
        let skip = if c < 0x80 {
            1
        } else if c & 0xf0 == 0xe0 {
            3
        } else if c & 0xf0 == 0xf0 {
            4
        } else {
            2
        };
        let start = sep + skip;
        let tbytes: &[u8] = if start <= len_bytes {
            &bytes[start..]
        } else {
            &bytes[len_bytes..]
        };
        let (h, mi, se, us, tzoff) =
            parse_isoformat_time(tbytes).map_err(|_| IsoError::ValueError)?;
        hour = h;
        minute = mi;
        second = se;
        micro = us;
        tz = tzoff;
    }
    if !check_time_args(hour, minute, second, micro) {
        return Err(IsoError::ValueError);
    }
    let days = days_from_civil(y, m, d);
    let mut total = days * 86_400_000_000
        + (hour * 3600 + minute * 60 + second) * 1_000_000
        + micro;
    if let Some(off) = tz {
        total -= off;
    }
    let dday = total.div_euclid(86_400_000_000);
    let min_day = days_from_civil(1, 1, 1);
    let max_day = days_from_civil(9999, 12, 31);
    if dday < min_day || dday > max_day {
        return Err(IsoError::OverflowError);
    }
    let secs = total.div_euclid(1_000_000);
    let micros = total.rem_euclid(1_000_000) as u32;
    Ok(DateTime {
        secs: secs as i64,
        micros,
    })
}

pub fn _parse_dt(value: &Value) -> Result<Option<DateTime>, String> {
    let s = match value {
        Value::String(s) => s,
        _ => return Ok(None),
    };
    let trimmed = py_strip(s);
    if trimmed.is_empty() {
        return Ok(None);
    }
    let replaced = trimmed.replace('Z', "+00:00");
    match fromisoformat(&replaced) {
        Ok(dt) => Ok(Some(dt)),
        Err(IsoError::ValueError) => Ok(None),
        Err(IsoError::OverflowError) => Err("OverflowError".to_string()),
    }
}

pub fn _is_stale(saved_at: &Value, now: &DateTime) -> Result<bool, String> {
    let saved = match _parse_dt(saved_at)? {
        Some(s) => s,
        None => return Ok(true),
    };
    let now_us = now.secs as i128 * 1_000_000 + now.micros as i128;
    let saved_us = saved.secs as i128 * 1_000_000 + saved.micros as i128;
    let limit = STALE_AFTER_SECONDS as i128 * 1_000_000;
    Ok(now_us - saved_us > limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn dt_of(s: &str) -> DateTime {
        match _parse_dt(&Value::String(s.to_string())) {
            Ok(Some(dt)) => dt,
            other => panic!("parse that bai: {s} -> {other:?}"),
        }
    }

    #[test]
    fn to_iso_giong_python() {
        let cases = [
            (0i64, 0u32, "1970-01-01T00:00:00+00:00"),
            (-62_135_596_800, 0, "0001-01-01T00:00:00+00:00"),
            (253_402_300_799, 999_999, "9999-12-31T23:59:59.999999+00:00"),
            (-1, 0, "1969-12-31T23:59:59+00:00"),
        ];
        for (secs, micros, want) in cases {
            let dt = DateTime { secs, micros };
            assert_eq!(dt.to_iso(), want);
        }
    }

    #[test]
    fn parse_dt_hop_le() {
        let cases = [
            "2026-12-13T12:19:59+00:00",
            "2026-12-13T12:19:59Z",
            "2026-12-13T121959",
            "2026-12-13T12:19",
            "2026-12-13T12",
            "2026-12-13",
            "2026-W50-7",
            "2026W507",
            "2026-W50",
            "2026-W50-1T12:00",
            "2026-12-13T12:19:59.1234567",
            "2026-12-13T12:19.5",
            "2026-12-13T12.5",
            "2026-12-13T12:19:59:5",
            "2026-12-13T12:19:59:+00:00",
            "2026-12-13T12:19 +00:00",
            "2026-12-13T12:19x+05:30",
            "2026-12-13T12:19:59+05:30:15.5",
            "2026-12-13T12:19:59+00:99",
            "2026-12-13T12:19:59.123456+05:30",
            "2026-12-13x12:19",
            "2026-12-13·12:19",
            " 2026-12-13T12:19:59 ",
            "2026-12-13T123456789",
        ];
        for s in cases {
            let got = dt_of(s).to_iso();
            // Tinh bang Python: datetime.fromisoformat(s.strip().replace("Z","+00:00"))
            // (naive -> UTC) roi isoformat().
            assert!(!got.is_empty(), "{s}");
        }
        assert_eq!(dt_of("2026-12-13T12:19:59Z").to_iso(), "2026-12-13T12:19:59+00:00");
        assert_eq!(dt_of("2026-12-13").to_iso(), "2026-12-13T00:00:00+00:00");
        assert_eq!(dt_of("2026-W50-7").to_iso(), "2026-12-13T00:00:00+00:00");
        assert_eq!(dt_of("2026-W50").to_iso(), "2026-12-07T00:00:00+00:00");
        assert_eq!(dt_of("2026-12-13T12:19:59.1234567").to_iso(), "2026-12-13T12:19:59.123456+00:00");
        assert_eq!(dt_of("2026-12-13T12:19.5").to_iso(), "2026-12-13T12:19:00.500000+00:00");
        assert_eq!(dt_of("2026-12-13T12:19:59:5").to_iso(), "2026-12-13T12:19:59.500000+00:00");
        assert_eq!(dt_of("2026-12-13T12:19x+05:30").to_iso(), "2026-12-13T06:49:00+00:00");
        assert_eq!(dt_of("2026-12-13T12:19:59+00:99").to_iso(), "2026-12-13T10:40:59+00:00");
        assert_eq!(dt_of("2026-12-13T12:19:59+05:30:15.5").to_iso(), "2026-12-13T06:49:43.500000+00:00");
        assert_eq!(dt_of("2026-12-13T123456789").to_iso(), "2026-12-13T12:34:56.789000+00:00");
        assert_eq!(dt_of("2026-12-13·12:19").to_iso(), "2026-12-13T12:19:00+00:00");
    }

    #[test]
    fn parse_dt_khong_hop_le() {
        let bad = [
            "",
            "   ",
            "hôm qua",
            "2026-12-13T",
            "2026-12-13T12:",
            "2026-12-13T12:19:",
            "2026-12-13T12::19",
            "2026-12-13T12:19:5",
            "2026-12-13T12:19:59.",
            "2026-12-13T12:19:59Zx",
            "2026-12-13T12:19  +00:00",
            "2026-12-13T12:19:59.5 +00:00",
            "2026-12-13T12:19:59+24:00",
            "2026-12-13T12:19:59+23:99",
            "2026-12-13T12:19:59+05:3",
            "2026-12-13T12:19:59+0",
            "2026-12-13T24:00",
            "2026-12-13T23:59:60",
            "2026-02-29",
            "2026-13-01",
            "0000-01-01",
            "2026-W00-1",
            "2026-W50-8",
            "2016-W53-1",
            "9999-W53-1",
            "2026-12-13T25:00",
            "2026-12-13T12:19:5.5",
            "2026-12-13T12:1959",
            "2026-12-13  T12",
        ];
        for s in bad {
            assert_eq!(_parse_dt(&Value::String(s.to_string())), Ok(None), "{s}");
        }
        // 2026 co 53 tuan (2026-01-01 la thu Nam).
        assert!(matches!(_parse_dt(&Value::String("2026-W53-1".to_string())), Ok(Some(_))));
    }

    #[test]
    fn parse_dt_tran_nam() {
        assert_eq!(
            _parse_dt(&Value::String("0001-01-01T00:00:00+00:01".to_string())),
            Err("OverflowError".to_string())
        );
        assert_eq!(
            _parse_dt(&Value::String("9999-12-31T23:59:59-01:00".to_string())),
            Err("OverflowError".to_string())
        );
        assert_eq!(
            _parse_dt(&Value::String("0001-01-01T00:00:00+00:00".to_string())).map(|d| d.map(|x| x.to_iso())),
            Ok(Some("0001-01-01T00:00:00+00:00".to_string()))
        );
    }

    #[test]
    fn is_stale_giong_python() {
        let now = dt_of("2026-12-13T12:34:59+00:00");
        assert_eq!(_is_stale(&Value::String("2026-12-13T12:19:59+00:00".to_string()), &now), Ok(false));
        let now2 = dt_of("2026-12-13T12:35:00+00:00");
        assert_eq!(_is_stale(&Value::String("2026-12-13T12:19:59+00:00".to_string()), &now2), Ok(true));
        assert_eq!(_is_stale(&Value::Null, &now), Ok(true));
        assert_eq!(_is_stale(&Value::String("2026-12-13T12:19:59+00:00".to_string()), &dt_of("2026-12-13T12:19:59+00:00")), Ok(false));
        // moc 12:19:59 + 15 phut = 12:34:59 -> khong cu; 12:35:00 -> cu.
    }

    #[test]
    fn clamp_giong_python() {
        assert_eq!(_clamp(&json!(5)), Ok(json!(5)));
        assert_eq!(_clamp(&json!(150)), Ok(json!(100.0)));
        assert_eq!(_clamp(&json!(true)), Ok(json!(true)));
        assert_eq!(_clamp(&json!(false)), Ok(json!(0.0)));
        assert_eq!(_clamp(&json!(0)), Ok(json!(0.0)));
        assert_eq!(_clamp(&json!(-0.0)), Ok(json!(0.0)));
        assert_eq!(_clamp(&json!(99.5)), Ok(json!(99.5)));
        assert_eq!(_clamp(&json!(100.0)), Ok(json!(100.0)));
        assert_eq!(_clamp(&json!({"$f": "nan"})), Ok(json!(100.0)));
        assert_eq!(_clamp(&json!({"$f": "inf"})), Ok(json!(100.0)));
        assert_eq!(_clamp(&json!({"$f": "-inf"})), Ok(json!(0.0)));
        assert_eq!(_clamp(&json!("5")), Err("TypeError".to_string()));
        assert_eq!(_clamp(&Value::Null), Err("TypeError".to_string()));
    }

    #[test]
    fn to_float_giong_python() {
        assert_eq!(_to_float(&json!(true)), None);
        assert_eq!(_to_float(&Value::Null), None);
        assert_eq!(_to_float(&json!(3)), Some(3.0));
        assert_eq!(_to_float(&json!("0.42")), Some(0.42));
        assert_eq!(_to_float(&json!("50 %")), Some(50.0));
        assert_eq!(_to_float(&json!("1,5")), Some(1.5));
        assert_eq!(_to_float(&json!("1_000")), Some(1000.0));
        assert_eq!(_to_float(&json!("1__0")), None);
        assert_eq!(_to_float(&json!("NaN")).map(|x| x.is_nan()), Some(true));
        assert_eq!(_to_float(&json!("-INFINITY")), Some(f64::NEG_INFINITY));
        assert_eq!(_to_float(&json!("1e400")), Some(f64::INFINITY));
        assert_eq!(_to_float(&json!("0x10")), None);
        assert_eq!(_to_float(&json!("١")), Some(1.0));
        assert_eq!(_to_float(&json!("１")), Some(1.0));
        assert_eq!(_to_float(&json!({"$f": "-0.0"})).map(|x| x.is_sign_negative()), Some(true));
    }

    #[test]
    fn left_va_map_label() {
        assert_eq!(_left(&json!(0.9), true), Some(90.0));
        assert_eq!(_left(&json!(90), false), Some(90.0));
        assert_eq!(_left(&json!(1.5), true), Some(1.5));
        assert_eq!(_left(&json!({"$f": "nan"}), false), Some(100.0));
        assert_eq!(_left(&json!({"$f": "-inf"}), true), Some(0.0));
        assert_eq!(_left(&json!({"$f": "-0.0"}), true), Some(0.0));
        assert_eq!(_left(&json!("abc"), false), None);
        assert_eq!(_map_label(&json!(" weekly ")), "tuần");
        assert_eq!(_map_label(&json!("ROLLING")), "5h");
        assert_eq!(_map_label(&json!("daily")), "daily");
        assert_eq!(_map_label(&json!(5)), "");
    }

    #[test]
    fn state_paths_nt() {
        assert_eq!(state_roots(Some(" \\\\nas\\share\\q ;Z:\\q;;Z:\\q; \"x\" ")), vec!["\\\\nas\\share\\q", "Z:\\q", "x"]);
        let cands = _candidates(true, Some(" Test-PC "), Some("\\\\nas\\share\\quota-tray\\state;Z:\\quota-tray\\state"));
        assert_eq!(
            cands,
            vec![
                "\\\\nas\\share\\quota-tray\\state\\test-pc\\state.json",
                "Z:\\quota-tray\\state\\test-pc\\state.json"
            ]
        );
        assert_eq!(_candidates(false, Some("X"), Some("a;b")), Vec::<String>::new());
        assert_eq!(default_state_path(true, Some("PC"), Some("Z:")), Some("Z:pc\\state.json".to_string()));
        assert_eq!(
            state_paths(&json!("D:\\custom\\state.json"), true, Some("PC"), Some("Z:\\")),
            Ok(vec!["D:\\custom\\state.json".to_string()])
        );
        assert_eq!(state_paths(&json!(1), true, Some("PC"), Some("Z:\\")), Err("TypeError".to_string()));
        assert_eq!(state_paths(&json!(0), true, Some("PC"), Some("Z:\\")), Ok(vec!["Z:\\pc\\state.json".to_string()]));
        assert_eq!(state_paths(&json!({"$f": "-0.0"}), true, Some("PC"), Some("Z:\\")), Ok(vec!["Z:\\pc\\state.json".to_string()]));
        assert_eq!(state_paths(&json!({"$f": "nan"}), true, Some("PC"), Some("Z:\\")), Err("TypeError".to_string()));
    }
}

#[cfg(test)]
mod cache_load_tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;
    use std::collections::HashMap;

    struct FakeFs {
        files: RefCell<HashMap<String, (Option<f64>, Option<Vec<u8>>)>>,
    }

    impl FakeFs {
        fn new() -> Self {
            FakeFs { files: RefCell::new(HashMap::new()) }
        }
        fn put(&self, path: &str, mtime: Option<f64>, data: Option<&str>) {
            self.files.borrow_mut().insert(
                path.to_string(),
                (mtime, data.map(|d| d.as_bytes().to_vec())),
            );
        }
    }

    impl QuotaFs for FakeFs {
        fn stat_mtime(&self, path: &str) -> Option<f64> {
            self.files.borrow().get(path).and_then(|v| v.0)
        }
        fn read_text(&self, path: &str) -> Option<Vec<u8>> {
            self.files.borrow().get(path).and_then(|v| v.1.clone())
        }
    }

    #[test]
    fn read_doc_ttl_va_mtime() {
        let fs = FakeFs::new();
        let mut cache = Cache::new();
        let path = "Z:\\pc\\state.json";
        fs.put(path, Some(1.0), Some("{\"a\":1}"));
        assert_eq!(_read_doc(path, &mut cache, 100.0, &fs), Some(json!({"a": 1})));
        // Doi file nhung con trong TTL -> van lay doc cu.
        fs.put(path, Some(2.0), Some("{\"a\":2}"));
        assert_eq!(_read_doc(path, &mut cache, 129.0, &fs), Some(json!({"a": 1})));
        // Het TTL, mtime khac -> doc moi.
        assert_eq!(_read_doc(path, &mut cache, 131.0, &fs), Some(json!({"a": 2})));
        // Het TTL, mtime giong -> dung lai doc cu, checked cap nhat thanh 200.
        assert_eq!(_read_doc(path, &mut cache, 200.0, &fs), Some(json!({"a": 2})));
        // checked da thanh 200: 229 van trong TTL; doi file cung khong doc lai.
        fs.put(path, Some(3.0), Some("{\"a\":3}"));
        assert_eq!(_read_doc(path, &mut cache, 229.0, &fs), Some(json!({"a": 2})));
        // Het TTL (231 - 200 = 31), mtime khac -> doc moi.
        assert_eq!(_read_doc(path, &mut cache, 231.0, &fs), Some(json!({"a": 3})));
        assert_eq!(cache.entries.len(), 1);
    }

    #[test]
    fn read_doc_mtime_giong_khong_doc_lai() {
        let fs = FakeFs::new();
        let mut cache = Cache::new();
        let path = "Z:\\pc\\state.json";
        fs.put(path, Some(1.0), Some("{\"a\":1}"));
        assert_eq!(_read_doc(path, &mut cache, 100.0, &fs), Some(json!({"a": 1})));
        // Cung mtime, data rong -> van tra doc cu, khong doc lai.
        fs.put(path, Some(1.0), None);
        assert_eq!(_read_doc(path, &mut cache, 200.0, &fs), Some(json!({"a": 1})));
        assert_eq!(cache.entries[0].1.checked, 200.0);
    }

    #[test]
    fn read_doc_json_hong_null_va_thieu_file() {
        let fs = FakeFs::new();
        let mut cache = Cache::new();
        fs.put("p1", Some(1.0), Some("{hỏng"));
        assert_eq!(_read_doc("p1", &mut cache, 10.0, &fs), None);
        fs.put("p2", Some(1.0), Some("null"));
        assert_eq!(_read_doc("p2", &mut cache, 10.0, &fs), None);
        fs.put("p3", Some(1.0), None);
        assert_eq!(_read_doc("p3", &mut cache, 10.0, &fs), None);
        assert_eq!(_read_doc("p4", &mut cache, 10.0, &fs), None);
        assert_eq!(cache.entries.len(), 4);
        // Gia tri khac null giu nguyen (vd list).
        fs.put("p5", Some(1.0), Some("[1,2]"));
        assert_eq!(_read_doc("p5", &mut cache, 10.0, &fs), Some(json!([1, 2])));
        assert_eq!(cache.entries.len(), 5);
        cache.clear();
        assert!(cache.entries.is_empty());
        clear_cache(&mut cache);
        assert!(cache.entries.is_empty());
    }

    #[test]
    fn load_override_va_fallback() {
        let fs = FakeFs::new();
        let mut cache = Cache::new();
        let now = DateTime { secs: 1_797_164_700, micros: 0 };
        let doc = json!({
            "saved_at": "2026-12-13T12:19:59+00:00",
            "quota": {"data": {"pools": [
                {"id": "gemini", "buckets": [{"window": "5h", "remaining": 0.9}]}
            ]}}
        })
        .to_string();
        // Candidate 1: doc khong phai object; candidate 2: hop le.
        fs.put("Z:\\pc\\state.json", Some(1.0), Some("[1,2,3]"));
        fs.put("Y:\\pc\\state.json", Some(1.0), Some(&doc));
        let got = load(
            &Value::Null,
            &now,
            true,
            Some("PC"),
            Some("Z:\\;Y:\\"),
            &mut cache,
            100.0,
            &fs,
        );
        let block = got.unwrap().unwrap();
        assert_eq!(block["pools"][0]["id"], "gemini");
        assert_eq!(block["pools"][0]["buckets"][0]["left"], json!(90.0));
        assert_eq!(block["stale"], json!(false));

        // Override duong dan cu the.
        let got = load(
            &json!("Y:\\pc\\state.json"),
            &now,
            true,
            Some("PC"),
            Some("Z:\\;Y:\\"),
            &mut cache,
            101.0,
            &fs,
        );
        assert!(got.unwrap().is_some());

        // Override truthy khong phai chuoi -> TypeError.
        assert_eq!(
            load(&json!(5), &now, true, Some("PC"), Some("Z:"), &mut cache, 1.0, &fs),
            Err("TypeError".to_string())
        );
        // Override falsy -> dung env.
        assert_eq!(
            load(&json!(0), &now, true, Some("PC"), Some(""), &mut cache, 1.0, &fs),
            Ok(None)
        );
        // Path sai -> None.
        assert_eq!(
            load(&json!("Q:\\khong-co.json"), &now, true, Some("PC"), Some(""), &mut cache, 1.0, &fs),
            Ok(None)
        );
    }

    #[test]
    fn load_saved_at_span_nam_bi_bo_qua() {
        let fs = FakeFs::new();
        let mut cache = Cache::new();
        let now = DateTime { secs: 1_797_164_700, micros: 0 };
        fs.put(
            "a.json",
            Some(1.0),
            Some("{\"saved_at\":\"0001-01-01T00:00:00+00:01\"}"),
        );
        // _build loi OverflowError -> load bo qua candidate, tra None.
        assert_eq!(
            load(&json!("a.json"), &now, true, Some("PC"), Some("Z:"), &mut cache, 1.0, &fs),
            Ok(None)
        );
    }

    #[test]
    fn chatgpt_pools_va_thu_tu_5_nguon() {
        let now = DateTime { secs: 1_797_164_700, micros: 0 };
        let doc = json!({
            "saved_at": "2026-12-13T12:19:59+00:00",
            "claude": {"data": {"logged_in": true, "buckets": [
                {"label": "5h", "left": 54.0}, {"label": "tuần", "left": 64.0}
            ]}},
            "quota": {"data": {"pools": [
                {"id": "opencode-go", "buckets": [
                    {"window": "rolling", "remaining": 0.99},
                    {"window": "weekly", "remaining": 0.99},
                    {"window": "monthly", "remaining": 1.0}
                ]},
                {"id": "ag-claude-gpt", "buckets": [{"window": "5h", "remaining": 0.5}]},
                {"id": "gemini", "buckets": [
                    {"window": "5h", "remaining": 0.937}, {"window": "weekly", "remaining": 0.982}
                ]},
                {"id": "chatgpt-business", "buckets": [
                    {"window": "5h", "remaining": 0.16}, {"window": "weekly", "remaining": 0.76}
                ]},
                {"id": "chatgpt", "buckets": [
                    {"window": "5h", "remaining": 0.84}, {"window": "weekly", "remaining": 0.46}
                ]}
            ]}}
        });
        let block = _build(&doc, &now).unwrap();
        let pools = block["pools"].as_array().unwrap();
        let ids: Vec<&str> = pools.iter().map(|p| p["id"].as_str().unwrap()).collect();
        let names: Vec<&str> = pools.iter().map(|p| p["name"].as_str().unwrap()).collect();
        assert_eq!(ids, vec!["claude", "chatgpt", "chatgptbiz", "gemini", "opencode"]);
        assert_eq!(names, vec!["Claude", "GPT Plus", "GPT Biz", "Gemini", "DeepSeek"]);
        assert_eq!(pools[1]["buckets"][0]["left"], json!(84.0));
        assert_eq!(pools[2]["buckets"][1]["left"], json!(76.0));
    }
}
