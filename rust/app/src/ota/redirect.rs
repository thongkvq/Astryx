//! Xu ly chuyen huong TUNG BUOC cho OTA: moi URL (ke ca dich chuyen huong)
//! phai qua `allowed_url` TRUOC khi mo ket noi. Ban WinHTTP tat tu chuyen
//! huong; lop nay dung chung cho ca Windows va test (OneHop gia).

use super::http::{HttpClient, HttpRequest, HttpResponse};
use super::{allowed_url, OtaError};

/// So lan chuyen huong toi da.
pub const MAX_REDIRECTS: usize = 10;

/// Luong doc cua mot hop.
pub trait ReadStream: Send {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, OtaError>;
}

/// Ket qua MOT yeu cau (khong tu theo chuyen huong).
pub struct OneHopResponse {
    pub status: u16,
    pub location: Option<String>,
    pub content_length: Option<u64>,
    pub body: Box<dyn ReadStream>,
}

/// Transport mot hop (WinHTTP that / gia test).
pub trait OneHop: Send + Sync {
    fn request(&self, req: &HttpRequest) -> Result<OneHopResponse, OtaError>;
}

struct EmptyStream;

impl ReadStream for EmptyStream {
    fn read(&mut self, _buf: &mut [u8]) -> Result<usize, OtaError> {
        Ok(0)
    }
}

struct FinalResponse {
    status: u16,
    final_url: String,
    content_length: Option<u64>,
    body: Box<dyn ReadStream>,
}

impl HttpResponse for FinalResponse {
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
        self.body.read(buf)
    }
}

fn scheme_of(url: &str) -> Option<&str> {
    let i = url.find(':')?;
    let s = &url[..i];
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'-' || b == b'.') {
        return None;
    }
    Some(s)
}

fn origin(url: &str) -> Option<String> {
    let i = url.find("://")?;
    let scheme = &url[..i];
    let rest = &url[i + 3..];
    let end = rest
        .find(|c| c == '/' || c == '?' || c == '#')
        .unwrap_or(rest.len());
    Some(format!("{}://{}", scheme, &rest[..end]))
}

fn normalize_path(path: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            s => out.push(s),
        }
    }
    let mut res = String::from("/");
    res.push_str(&out.join("/"));
    if path.ends_with('/') && !res.ends_with('/') {
        res.push('/');
    }
    res
}

fn strip_query_frag(url: &str) -> &str {
    match url.find(|c| c == '?' || c == '#') {
        Some(i) => &url[..i],
        None => url,
    }
}

/// Tuong duong `urllib.parse.urljoin(base, loc)` cho cac dang thuong gap.
pub fn resolve_url(base: &str, location: &str) -> String {
    let loc = location.trim();
    if loc.is_empty() {
        return base.to_string();
    }
    if loc.starts_with("//") {
        let scheme = scheme_of(base).unwrap_or("https");
        return format!("{}:{}", scheme, loc);
    }
    if scheme_of(loc).is_some() && loc.contains(':') {
        return loc.to_string();
    }
    let base_origin = match origin(base) {
        Some(o) => o,
        None => return loc.to_string(),
    };
    if loc.starts_with('#') {
        return format!("{}{}", strip_query_frag(base), loc);
    }
    if loc.starts_with('?') {
        return format!("{}{}", strip_query_frag(base), loc);
    }
    if loc.starts_with('/') {
        return format!("{}{}", base_origin, loc);
    }
    let base_path = {
        let i = base.find("://").map(|i| i + 3).unwrap_or(0);
        let rest = &base[i..];
        let end = rest
            .find(|c| c == '/' || c == '?' || c == '#')
            .unwrap_or(rest.len());
        if end < rest.len() && rest[end..].starts_with('/') {
            let p = &rest[end..];
            let p = strip_query_frag(p);
            match p.rfind('/') {
                Some(j) => p[..j + 1].to_string(),
                None => "/".to_string(),
            }
        } else {
            "/".to_string()
        }
    };
    format!("{}{}", base_origin, normalize_path(&format!("{}{}", base_path, loc)))
}

fn is_redirect(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

fn blocked_response(status: u16, url: String) -> Box<dyn HttpResponse> {
    Box::new(FinalResponse {
        status,
        final_url: url,
        content_length: None,
        body: Box::new(EmptyStream),
    })
}

/// Theo chuyen huong tung buoc; URL ngoai danh sach khong bao gio duoc noi toi.
/// Khi URL ke tiep bi chan, tra phan hoi gia (status chuyen huong, final_url
/// la URL bi chan) de noi goi tu bao loi dung ngu canh cua no.
pub fn follow<C: OneHop + ?Sized>(
    client: &C,
    req: &HttpRequest,
    max_redirects: usize,
) -> Result<Box<dyn HttpResponse>, OtaError> {
    let mut current = req.url.clone();
    let mut hops = 0usize;
    loop {
        if let Some(tok) = &req.cancel {
            if tok.is_cancelled() {
                return Err(OtaError::cancelled("Đã huỷ."));
            }
        }
        if !allowed_url(&current) {
            return Ok(blocked_response(302, current));
        }
        let hop_req = HttpRequest {
            url: current.clone(),
            headers: req.headers.clone(),
            timeout: req.timeout,
            cancel: req.cancel.clone(),
        };
        let resp = client.request(&hop_req)?;
        let status = resp.status;
        if is_redirect(status) {
            if let Some(loc) = resp.location.as_deref() {
                if hops >= max_redirects {
                    return Err(OtaError::new("Chuyển hướng quá nhiều lần."));
                }
                let next = resolve_url(&current, loc);
                if !allowed_url(&next) {
                    return Ok(blocked_response(status, next));
                }
                current = next;
                hops += 1;
                continue;
            }
        }
        let final_url = current.clone();
        return Ok(Box::new(FinalResponse {
            status,
            final_url,
            content_length: resp.content_length,
            body: resp.body,
        }));
    }
}

/// `HttpClient` boc mot `OneHop` de theo chuyen huong an toan.
pub struct RedirectClient<C: OneHop> {
    inner: C,
    max_redirects: usize,
}

impl<C: OneHop> RedirectClient<C> {
    pub fn new(inner: C) -> Self {
        Self {
            inner,
            max_redirects: MAX_REDIRECTS,
        }
    }

    pub fn with_limit(inner: C, max_redirects: usize) -> Self {
        Self {
            inner,
            max_redirects,
        }
    }

    /// Truy cap transport ben trong (test kiem soat so ket noi).
    pub fn inner(&self) -> &C {
        &self.inner
    }
}

impl<C: OneHop + 'static> HttpClient for RedirectClient<C> {
    fn get(&self, req: &HttpRequest) -> Result<Box<dyn HttpResponse>, OtaError> {
        follow(&self.inner, req, self.max_redirects)
    }
}
