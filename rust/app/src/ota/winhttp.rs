//! HTTP that bang WinHTTP (Windows): chi HTTPS, tat chuyen huong tu dong,
//! moi URL di qua `allowed_url` truoc khi ket noi (lop `RedirectClient` goi
//! tung hop), co han cho, khong bao gio tat kiem tra chung chi, dong moi
//! handle bang `SharedHandle` (ke ca khi loi / bi huy).

use super::http::HttpRequest;
use super::redirect::{OneHop, OneHopResponse, ReadStream};
use super::{allowed_url, app_version, OtaError};
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::Arc;
use std::time::Duration;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::{
    self,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetTimeouts,
};

type HINTERNET = *mut c_void;

// Lay thang tu windows-sys, khong chep tay (tung chep sai 3 hang).
const ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
const ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
const OPT_REDIRECT_POLICY: u32 = WinHttp::WINHTTP_OPTION_REDIRECT_POLICY;
const OPT_REDIRECT_POLICY_NEVER: u32 = WinHttp::WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
const FLAG_SECURE: u32 = WinHttp::WINHTTP_FLAG_SECURE;
const QUERY_STATUS_CODE: u32 = WinHttp::WINHTTP_QUERY_STATUS_CODE;
const QUERY_FLAG_NUMBER: u32 = WinHttp::WINHTTP_QUERY_FLAG_NUMBER;
const QUERY_FLAG_NUMBER64: u32 = WinHttp::WINHTTP_QUERY_FLAG_NUMBER64;
const QUERY_CONTENT_LENGTH: u32 = WinHttp::WINHTTP_QUERY_CONTENT_LENGTH;
const QUERY_LOCATION: u32 = WinHttp::WINHTTP_QUERY_LOCATION;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn timeout_ms(t: Duration) -> i32 {
    let ms = t.as_millis();
    if ms == 0 {
        1
    } else if ms > i32::MAX as u128 {
        i32::MAX
    } else {
        ms as i32
    }
}

fn last_error(op: &str) -> OtaError {
    // SAFETY: GetLastError khong nhan con tro.
    let code = unsafe { GetLastError() };
    OtaError::transport(format!("WinHTTP {} lỗi {}", op, code))
}

fn is_cancelled(req: &HttpRequest) -> bool {
    match &req.cancel {
        Some(t) => t.is_cancelled(),
        None => false,
    }
}

/// Handle WinHTTP dong duoc an toan nhieu lan (dong dung mot lan).
struct SharedHandle {
    raw: AtomicPtr<c_void>,
}

impl SharedHandle {
    fn new(h: HINTERNET) -> Arc<Self> {
        Arc::new(Self {
            raw: AtomicPtr::new(h),
        })
    }

    fn get(&self) -> HINTERNET {
        self.raw.load(Ordering::SeqCst)
    }

    fn close(&self) {
        let p = self.raw.swap(ptr::null_mut(), Ordering::SeqCst);
        if !p.is_null() {
            // SAFETY: p la handle WinHTTP hop le va chi mot lan swap lay ra duy nhat.
            unsafe {
                WinHttpCloseHandle(p);
            }
        }
    }
}

impl Drop for SharedHandle {
    fn drop(&mut self) {
        self.close();
    }
}

/// Dong moi handle khi rong (loi) tru khi da "disarm" luc tra ve thanh cong.
struct HandleCloser {
    handles: Vec<Arc<SharedHandle>>,
    armed: bool,
}

impl HandleCloser {
    fn new() -> Self {
        Self {
            handles: Vec::new(),
            armed: true,
        }
    }

    fn add(&mut self, h: Arc<SharedHandle>) {
        self.handles.push(h);
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for HandleCloser {
    fn drop(&mut self) {
        if self.armed {
            for h in &self.handles {
                h.close();
            }
        }
    }
}

struct HttpsParts {
    host: String,
    port: u16,
    path: String,
}

/// Tach URL https thanh host/port/path (co query, khong fragment).
fn parse_https(url: &str) -> Option<HttpsParts> {
    let p = super::parse_url(url)?;
    if p.scheme != "https" {
        return None;
    }
    let i = url.find("://")?;
    let rest = &url[i + 3..];
    let end = rest
        .find(|c| c == '/' || c == '?' || c == '#')
        .unwrap_or(rest.len());
    let auth = &rest[..end];
    let tail = &rest[end..];
    let hostport = match auth.rfind('@') {
        Some(j) => &auth[j + 1..],
        None => auth,
    };
    let (host, port_s) = if hostport.starts_with('[') {
        let close = hostport.find(']')?;
        let host = &hostport[1..close];
        let tailp = &hostport[close + 1..];
        (host.to_string(), tailp.strip_prefix(':').unwrap_or(""))
    } else {
        match hostport.split_once(':') {
            Some((h, p)) => (h.to_string(), p),
            None => (hostport.to_string(), ""),
        }
    };
    if host.is_empty() {
        return None;
    }
    let port = if port_s.is_empty() {
        443
    } else {
        match port_s.parse::<u16>() {
            Ok(v) if v != 0 => v,
            _ => return None,
        }
    };
    let mut path = if tail.is_empty() || tail.starts_with('#') {
        "/".to_string()
    } else if tail.starts_with('?') {
        format!("/{}", tail)
    } else {
        tail.to_string()
    };
    if let Some(h) = path.find('#') {
        path.truncate(h);
    }
    Some(HttpsParts { host, port, path })
}

struct WinHttpBody {
    request: Arc<SharedHandle>,
    connect: Arc<SharedHandle>,
    session: Arc<SharedHandle>,
    cancel: Option<super::CancelToken>,
}

impl Drop for WinHttpBody {
    fn drop(&mut self) {
        // Dong ca ba handle ngay khi than phan hoi bi bo (ke ca hook huy con giu Arc).
        self.request.close();
        self.connect.close();
        self.session.close();
    }
}

impl ReadStream for WinHttpBody {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, OtaError> {
        if buf.is_empty() {
            return Ok(0);
        }
        if let Some(t) = &self.cancel {
            if t.is_cancelled() {
                return Err(OtaError::cancelled("Đã huỷ."));
            }
        }
        let h = self.request.get();
        if h.is_null() {
            return Err(OtaError::cancelled("Đã huỷ."));
        }
        let mut avail: u32 = 0;
        // SAFETY: h la handle request WinHTTP con mo (duoc SharedHandle bao ve); avail hop le.
        let ok = unsafe { WinHttpQueryDataAvailable(h, &mut avail) };
        if ok == 0 {
            if self.cancel.as_ref().map(|t| t.is_cancelled()).unwrap_or(false) {
                return Err(OtaError::cancelled("Đã huỷ."));
            }
            return Err(last_error("QueryDataAvailable"));
        }
        if avail == 0 {
            return Ok(0);
        }
        let want = (buf.len().min(avail as usize)).min(u32::MAX as usize) as u32;
        if want == 0 {
            return Ok(0);
        }
        let mut got: u32 = 0;
        // SAFETY: buf co it nhat want byte; h hop le; got la bien u32 song.
        let ok = unsafe {
            WinHttpReadData(h, buf.as_mut_ptr() as *mut c_void, want, &mut got)
        };
        if ok == 0 {
            if self.cancel.as_ref().map(|t| t.is_cancelled()).unwrap_or(false) {
                return Err(OtaError::cancelled("Đã huỷ."));
            }
            return Err(last_error("ReadData"));
        }
        Ok((got as usize).min(buf.len()))
    }
}

fn query_wide(h: HINTERNET, level: u32) -> Option<String> {
    let mut bytes: u32 = 0;
    // SAFETY: h hop le; lan goi dau voi buffer NULL de lay kich thuoc (bytes).
    let ok = unsafe {
        WinHttpQueryHeaders(
            h,
            level,
            ptr::null(),
            ptr::null_mut(),
            &mut bytes,
            ptr::null_mut(),
        )
    };
    if ok != 0 && bytes == 0 {
        return Some(String::new());
    }
    if bytes == 0 {
        return None;
    }
    let mut buf: Vec<u16> = vec![0; (bytes as usize + 1) / 2 + 2];
    let mut len: u32 = (buf.len() * 2) as u32;
    // SAFETY: buf du kich thuoc (bytes + du phong); h hop le; len la kich thuoc byte.
    let ok = unsafe {
        WinHttpQueryHeaders(
            h,
            level,
            ptr::null(),
            buf.as_mut_ptr() as *mut c_void,
            &mut len,
            ptr::null_mut(),
        )
    };
    if ok == 0 {
        return None;
    }
    let chars = ((len as usize) / 2).min(buf.len());
    let end = buf[..chars].iter().position(|&c| c == 0).unwrap_or(chars);
    Some(String::from_utf16_lossy(&buf[..end]))
}

fn query_u64(h: HINTERNET, level: u32) -> Option<u64> {
    let mut v: u64 = 0;
    let mut len: u32 = 8;
    // SAFETY: v la u64 song; h hop le; kich thuoc 8 byte dung cho NUMBER64.
    let ok = unsafe {
        WinHttpQueryHeaders(
            h,
            level,
            ptr::null(),
            &mut v as *mut u64 as *mut c_void,
            &mut len,
            ptr::null_mut(),
        )
    };
    if ok == 0 || len < 8 {
        None
    } else {
        Some(v)
    }
}

fn query_status(h: HINTERNET) -> Option<u16> {
    let mut v: u32 = 0;
    let mut len: u32 = 4;
    // SAFETY: v la u32 song; h hop le; kich thuoc 4 byte dung cho QUERY_FLAG_NUMBER.
    let ok = unsafe {
        WinHttpQueryHeaders(
            h,
            QUERY_STATUS_CODE | QUERY_FLAG_NUMBER,
            ptr::null(),
            &mut v as *mut u32 as *mut c_void,
            &mut len,
            ptr::null_mut(),
        )
    };
    if ok == 0 || len < 4 {
        None
    } else {
        Some(v as u16)
    }
}

/// HTTP client WinHTTP mot hop (khong tu theo chuyen huong).
pub struct WinHttpClient;

impl WinHttpClient {
    pub fn new() -> Self {
        Self
    }
}

impl Default for WinHttpClient {
    fn default() -> Self {
        Self
    }
}

impl OneHop for WinHttpClient {
    fn request(&self, req: &HttpRequest) -> Result<OneHopResponse, OtaError> {
        if !allowed_url(&req.url) {
            return Err(OtaError::new(
                "Đường dẫn tải bị chuyển sang host không hợp lệ, đã huỷ.",
            ));
        }
        if is_cancelled(req) {
            return Err(OtaError::cancelled("Đã huỷ."));
        }
        let parts = match parse_https(&req.url) {
            Some(p) => p,
            None => return Err(OtaError::transport("URL HTTPS không hợp lệ.")),
        };
        let mut closer = HandleCloser::new();
        let agent = req
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("user-agent"))
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| format!("Astryx-Updater/{}", app_version()));
        let agent_w = wide(&agent);
        let mut session_raw: HINTERNET = ptr::null_mut();
        for access in [ACCESS_TYPE_AUTOMATIC_PROXY, ACCESS_TYPE_DEFAULT_PROXY] {
            // SAFETY: agent_w la chuoi wide co null; cac tham so khac NULL/0 hop le.
            let h = unsafe {
                WinHttpOpen(agent_w.as_ptr(), access, ptr::null(), ptr::null(), 0)
            };
            if !h.is_null() {
                session_raw = h;
                break;
            }
        }
        if session_raw.is_null() {
            return Err(last_error("WinHttpOpen"));
        }
        let session = SharedHandle::new(session_raw);
        closer.add(Arc::clone(&session));
        let ms = timeout_ms(req.timeout);
        // SAFETY: session hop le; cac tham so la so nguyen ms.
        unsafe {
            WinHttpSetTimeouts(session.get(), ms, ms, ms, ms);
        }
        let policy: u32 = OPT_REDIRECT_POLICY_NEVER;
        // SAFETY: con tro policy song trong lenh goi, kich thuoc 4 byte.
        let ok = unsafe {
            WinHttpSetOption(
                session.get(),
                OPT_REDIRECT_POLICY,
                &policy as *const u32 as *const c_void,
                4,
            )
        };
        if ok == 0 {
            return Err(last_error("WinHttpSetOption(redirect)"));
        }
        let host_w = wide(&parts.host);
        // SAFETY: host_w la chuoi wide co null; session hop le; port u16 hop le.
        let connect_raw =
            unsafe { WinHttpConnect(session.get(), host_w.as_ptr(), parts.port, 0) };
        if connect_raw.is_null() {
            return Err(last_error("WinHttpConnect"));
        }
        let connect = SharedHandle::new(connect_raw);
        closer.add(Arc::clone(&connect));
        let verb_w = wide("GET");
        let path_w = wide(&parts.path);
        // SAFETY: cac chuoi wide co null; connect hop le; flags chi co SECURE.
        let req_raw = unsafe {
            WinHttpOpenRequest(
                connect.get(),
                verb_w.as_ptr(),
                path_w.as_ptr(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                FLAG_SECURE,
            )
        };
        if req_raw.is_null() {
            return Err(last_error("WinHttpOpenRequest"));
        }
        let request = SharedHandle::new(req_raw);
        closer.add(Arc::clone(&request));
        if let Some(tok) = &req.cancel {
            let rq = Arc::clone(&request);
            let cn = Arc::clone(&connect);
            let se = Arc::clone(&session);
            tok.on_cancel(move || {
                rq.close();
                cn.close();
                se.close();
            });
        }
        let mut hdrs = String::new();
        for (k, v) in &req.headers {
            if k.eq_ignore_ascii_case("user-agent") {
                continue;
            }
            hdrs.push_str(k);
            hdrs.push_str(": ");
            hdrs.push_str(v);
            hdrs.push_str("\r\n");
        }
        let hdrs_w = wide(&hdrs);
        // SAFETY: handle request hop le; con tro header (neu co) la wide co null;
        // khong co body nen cac tham so con lai NULL/0.
        let ok = unsafe {
            if hdrs.is_empty() {
                WinHttpSendRequest(
                    request.get(),
                    ptr::null(),
                    0,
                    ptr::null_mut(),
                    0,
                    0,
                    0,
                )
            } else {
                WinHttpSendRequest(
                    request.get(),
                    hdrs_w.as_ptr(),
                    u32::MAX,
                    ptr::null_mut(),
                    0,
                    0,
                    0,
                )
            }
        };
        if ok == 0 {
            if is_cancelled(req) {
                return Err(OtaError::cancelled("Đã huỷ."));
            }
            return Err(last_error("WinHttpSendRequest"));
        }
        // SAFETY: request hop le; tham so reserved NULL hop le.
        let ok = unsafe { WinHttpReceiveResponse(request.get(), ptr::null_mut()) };
        if ok == 0 {
            if is_cancelled(req) {
                return Err(OtaError::cancelled("Đã huỷ."));
            }
            return Err(last_error("WinHttpReceiveResponse"));
        }
        let status = match query_status(request.get()) {
            Some(s) => s,
            None => {
                if is_cancelled(req) {
                    return Err(OtaError::cancelled("Đã huỷ."));
                }
                return Err(last_error("WinHttpQueryHeaders(status)"));
            }
        };
        let location = query_wide(request.get(), QUERY_LOCATION).filter(|s| !s.is_empty());
        let content_length = query_u64(
            request.get(),
            QUERY_CONTENT_LENGTH | QUERY_FLAG_NUMBER64,
        );
        closer.disarm();
        let body = Box::new(WinHttpBody {
            request: Arc::clone(&request),
            connect: Arc::clone(&connect),
            session: Arc::clone(&session),
            cancel: req.cancel.clone(),
        });
        Ok(OneHopResponse {
            status,
            location,
            content_length,
            body,
        })
    }
}
