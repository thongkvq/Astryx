//! Trait HTTP cho OTA: GET, ma trang thai, URL cuoi, do dai, luong doc.
//! Ban that (Windows) la WinHTTP qua `ota/winhttp.rs`; test dung ban gia.

use super::{default_http_client, OtaError};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    match m.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

#[derive(Default)]
struct CancelInner {
    flag: AtomicBool,
    hooks: Mutex<Vec<Box<dyn Fn() + Send + Sync>>>,
}

/// Token huy dung chung (thay `threading.Event` cua Python).
/// WinHTTP dang ky hook dong handle de lenh mang dang chan dung ngay.
#[derive(Clone, Default)]
pub struct CancelToken {
    inner: Arc<CancelInner>,
}

impl std::fmt::Debug for CancelToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CancelToken")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    /// Danh dau da huy va chay cac hook (moi hook mot lan).
    pub fn cancel(&self) {
        if self.inner.flag.swap(true, Ordering::SeqCst) {
            return;
        }
        let hooks = {
            let mut g = lock(&self.inner.hooks);
            std::mem::take(&mut *g)
        };
        for hook in hooks {
            hook();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner.flag.load(Ordering::SeqCst)
    }

    /// Dang ky hook chay khi huy; neu da huy thi chay ngay.
    pub fn on_cancel(&self, hook: impl Fn() + Send + Sync + 'static) {
        if self.is_cancelled() {
            hook();
            return;
        }
        {
            let mut g = lock(&self.inner.hooks);
            if !self.is_cancelled() {
                g.push(Box::new(hook));
                return;
            }
        }
        hook();
    }
}

/// Yeu cau GET.
#[derive(Clone, Debug)]
pub struct HttpRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub timeout: Duration,
    pub cancel: Option<CancelToken>,
}

impl HttpRequest {
    pub fn new(url: &str, timeout: Duration) -> Self {
        Self {
            url: url.to_string(),
            headers: Vec::new(),
            timeout,
            cancel: None,
        }
    }
}

/// Phan hoi HTTP dang mo: trang thai, URL cuoi (sau chuyen huong), do dai
/// khai bao (neu co) va luong doc.
pub trait HttpResponse: Send {
    fn status(&self) -> u16;
    fn final_url(&self) -> &str;
    fn content_length(&self) -> Option<u64>;
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, OtaError>;
}

/// HTTP client co the thay the (WinHTTP that / gia cho test).
pub trait HttpClient: Send + Sync {
    fn get(&self, req: &HttpRequest) -> Result<Box<dyn HttpResponse>, OtaError>;
}

/// Client mac dinh theo nen tang.
pub fn default_client() -> Arc<dyn HttpClient> {
    default_http_client()
}

#[cfg(not(windows))]
pub(crate) struct UnavailableHttp;

#[cfg(not(windows))]
impl HttpClient for UnavailableHttp {
    fn get(&self, _req: &HttpRequest) -> Result<Box<dyn HttpResponse>, OtaError> {
        Err(OtaError::transport(
            "Chưa có HTTP client (chỉ hỗ trợ Windows).",
        ))
    }
}
