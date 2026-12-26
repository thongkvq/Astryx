//! HTTP that bang WinHTTP (Windows): chi HTTPS, tat chuyen huong tu dong,
//! moi URL di qua `allowed_url` truoc khi ket noi (lop `RedirectClient` goi
//! tung hop), co han cho, khong bao gio tat kiem tra chung chi, dong moi
//! handle ke ca khi loi / bi huy.

use super::http::HttpRequest;
use super::redirect::{OneHop, OneHopResponse, ReadStream};
use super::request_handle::RequestHandle;
use super::{allowed_url, app_version, CancelToken, OtaError, CHUNK};
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::ptr;
use std::sync::{mpsc, Arc};
use std::time::Duration;
use windows_sys::Win32::Foundation::{GetLastError, ERROR_IO_PENDING};
use windows_sys::Win32::Networking::WinHttp::{
    self, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetStatusCallback, WinHttpSetTimeouts,
    WINHTTP_ASYNC_RESULT, WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING,
    WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE, WINHTTP_CALLBACK_STATUS_READ_COMPLETE,
    WINHTTP_CALLBACK_STATUS_REQUEST_ERROR, WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE,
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
    winhttp_error(op, code)
}

fn winhttp_error(op: &str, code: u32) -> OtaError {
    OtaError::transport(format!("WinHTTP {} lỗi {}", op, code))
}

fn is_cancelled(req: &HttpRequest) -> bool {
    match &req.cancel {
        Some(t) => t.is_cancelled(),
        None => false,
    }
}

struct Handle(HINTERNET);

// WinHTTP cho phep chuyen handle giua cac luong. RequestHandle tuan tu hoa
// moi loi goi FFI tren request voi WinHttpCloseHandle.
unsafe impl Send for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: moi handle hop le chi co mot chu so huu.
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

enum Completion {
    Done { status: u32, bytes: u32 },
    Failed(u32),
    Cancelled,
}

struct CallbackContext {
    complete: mpsc::Sender<Completion>,
    headers: Vec<u16>,
    buffer: Box<[UnsafeCell<u8>]>,
}

// ReadData la ben duy nhat ghi buffer. Moi Request chi co mot lenh dang cho;
// chi doc buffer sau READ_COMPLETE, va WinHTTP giu Arc toi HANDLE_CLOSING
// de buffer van song neu worker da tra ve vi huy.
unsafe impl Sync for CallbackContext {}

unsafe extern "system" fn status_callback(
    _handle: HINTERNET,
    context: usize,
    status: u32,
    info: *mut c_void,
    bytes: u32,
) {
    if context == 0 {
        return;
    }
    let context = context as *const CallbackContext;
    if status == WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING {
        // SAFETY: day la callback cuoi cung cua handle; tra lai Arc cua WinHTTP.
        drop(unsafe { Arc::from_raw(context) });
        return;
    }
    let completion = match status {
        WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE
        | WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE
        | WINHTTP_CALLBACK_STATUS_READ_COMPLETE => Completion::Done { status, bytes },
        WINHTTP_CALLBACK_STATUS_REQUEST_ERROR => {
            // SAFETY: REQUEST_ERROR tra WINHTTP_ASYNC_RESULT song trong callback.
            Completion::Failed(unsafe { (*info.cast::<WINHTTP_ASYNC_RESULT>()).dwError })
        }
        _ => return,
    };
    // SAFETY: WinHTTP giu context song den HANDLE_CLOSING.
    let _ = unsafe { &*context }.complete.send(completion);
}

struct Request {
    handle: Arc<RequestHandle<Handle>>,
    context: Arc<CallbackContext>,
    completions: mpsc::Receiver<Completion>,
    cancel: Option<CancelToken>,
}

impl Request {
    fn new(handle: Handle, headers: Vec<u16>, cancel: Option<CancelToken>) -> Result<Self, OtaError> {
        let (complete, completions) = mpsc::channel();
        let context = Arc::new(CallbackContext {
            complete,
            headers,
            buffer: (0..CHUNK).map(|_| UnsafeCell::new(0)).collect(),
        });
        let raw_context = Arc::as_ptr(&context) as usize;
        // SAFETY: request chua chia se; CONTEXT_VALUE sao chep mot DWORD_PTR.
        let ok = unsafe {
            WinHttpSetOption(
                handle.0,
                WinHttp::WINHTTP_OPTION_CONTEXT_VALUE,
                (&raw_context as *const usize).cast(),
                std::mem::size_of::<usize>() as u32,
            )
        };
        if ok == 0 {
            return Err(last_error("WinHttpSetOption(context)"));
        }
        let winhttp_ref = Arc::into_raw(Arc::clone(&context));
        // SAFETY: context da duoc dat va mot Arc duoc giu den HANDLE_CLOSING.
        let previous = unsafe {
            WinHttpSetStatusCallback(
                handle.0,
                Some(status_callback),
                WinHttp::WINHTTP_CALLBACK_STATUS_HANDLE_CREATED
                    | WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING
                    | WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE
                    | WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE
                    | WINHTTP_CALLBACK_STATUS_READ_COMPLETE
                    | WINHTTP_CALLBACK_STATUS_REQUEST_ERROR,
                0,
            )
        };
        // Session moi khong co callback de ke thua. Gia tri khac NULL la
        // WINHTTP_INVALID_STATUS_CALLBACK; WinHTTP chua nhan quyen giu Arc.
        if previous.is_some() {
            let err = last_error("WinHttpSetStatusCallback");
            // SAFETY: callback chua dang ky, khong the nhan HANDLE_CLOSING.
            drop(unsafe { Arc::from_raw(winhttp_ref) });
            return Err(err);
        }
        let handle = Arc::new(RequestHandle::new(handle));
        if let Some(token) = &cancel {
            let weak = Arc::downgrade(&handle);
            let complete = context.complete.clone();
            token.on_cancel(move || {
                if let Some(handle) = weak.upgrade() {
                    let _ = complete.send(Completion::Cancelled);
                    handle.close();
                }
            });
        }
        Ok(Self { handle, context, completions, cancel })
    }

    fn check_cancel(&self) -> Result<(), OtaError> {
        if self.cancel.as_ref().is_some_and(CancelToken::is_cancelled) {
            return Err(OtaError::cancelled("Đã huỷ."));
        }
        Ok(())
    }

    fn with_open<T>(
        &self,
        call: impl FnOnce(HINTERNET) -> Result<T, OtaError>,
    ) -> Result<T, OtaError> {
        self.handle
            .with_open(|handle| {
                self.check_cancel()?;
                call(handle.0)
            })
            .ok_or_else(|| OtaError::cancelled("Đã huỷ."))?
    }

    fn run(
        &self,
        op: &str,
        expected: u32,
        start: impl FnOnce(HINTERNET) -> i32,
    ) -> Result<u32, OtaError> {
        // Chi giu khoa qua FFI khoi tao I/O async (hoac truy van header cuc bo).
        // Tha khoa truoc khi cho callback de huy co the dong request ngay, ca
        // khi mang dang treo. Moi lenh moi phai lay lai khoa va thay handle mo.
        self.with_open(|handle| {
            if start(handle) == 0 {
                // SAFETY: GetLastError khong nhan con tro.
                let code = unsafe { GetLastError() };
                if code != ERROR_IO_PENDING {
                    self.check_cancel()?;
                    return Err(winhttp_error(op, code));
                }
            }
            Ok(())
        })?;
        let completion = self.completions.recv();
        self.check_cancel()?;
        match completion {
            Ok(Completion::Done { status, bytes }) if status == expected => Ok(bytes),
            Ok(Completion::Failed(code)) => Err(winhttp_error(op, code)),
            Ok(Completion::Cancelled) => Err(OtaError::cancelled("Đã huỷ.")),
            _ => Err(OtaError::transport(format!("WinHTTP {} trả trạng thái không hợp lệ", op))),
        }
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        // Dong request truoc khi chu so huu dong connect/session, ke ca khi
        // hook huy dang giu mot Arc toi handle.
        self.handle.close();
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
    request: Request,
    // Thu tu drop: request truoc, roi den connect va session.
    _connect: Handle,
    _session: Handle,
}

impl ReadStream for WinHttpBody {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, OtaError> {
        if buf.is_empty() {
            return Ok(0);
        }
        let buffer = &self.request.context.buffer;
        let want = buf.len().min(buffer.len());
        let data = buffer.as_ptr().cast_mut().cast::<u8>();
        let got = self.request.run("ReadData", WINHTTP_CALLBACK_STATUS_READ_COMPLETE, |h| {
            // SAFETY: buffer thuoc context cua request, song qua callback cuoi.
            // Async yeu cau tham so so byte doc la NULL.
            unsafe { WinHttpReadData(h, data.cast(), want as u32, ptr::null_mut()) }
        })?;
        let n = (got as usize).min(want);
        // SAFETY: READ_COMPLETE da bao ghi xong n byte, chua bat dau lan doc moi.
        unsafe { ptr::copy_nonoverlapping(data, buf.as_mut_ptr(), n) };
        Ok(n)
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
        let agent = req
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("user-agent"))
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| format!("Astryx-Updater/{}", app_version()));
        let agent_w = wide(&agent);
        let mut session_raw: HINTERNET = ptr::null_mut();
        for access in [ACCESS_TYPE_AUTOMATIC_PROXY, ACCESS_TYPE_DEFAULT_PROXY] {
            // SAFETY: agent_w la chuoi wide co null; proxy mac dinh va ASYNC hop le.
            let h = unsafe {
                WinHttpOpen(
                    agent_w.as_ptr(), access, ptr::null(), ptr::null(), WinHttp::WINHTTP_FLAG_ASYNC,
                )
            };
            if !h.is_null() {
                session_raw = h;
                break;
            }
        }
        if session_raw.is_null() {
            return Err(last_error("WinHttpOpen"));
        }
        let session = Handle(session_raw);
        let ms = timeout_ms(req.timeout);
        // SAFETY: session hop le; cac tham so la so nguyen ms.
        unsafe {
            WinHttpSetTimeouts(session.0, ms, ms, ms, ms);
        }
        let policy: u32 = OPT_REDIRECT_POLICY_NEVER;
        // SAFETY: con tro policy song trong lenh goi, kich thuoc 4 byte.
        let ok = unsafe {
            WinHttpSetOption(
                session.0,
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
            unsafe { WinHttpConnect(session.0, host_w.as_ptr(), parts.port, 0) };
        if connect_raw.is_null() {
            return Err(last_error("WinHttpConnect"));
        }
        let connect = Handle(connect_raw);
        let verb_w = wide("GET");
        let path_w = wide(&parts.path);
        // SAFETY: cac chuoi wide co null; connect hop le; flags chi co SECURE.
        let req_raw = unsafe {
            WinHttpOpenRequest(
                connect.0,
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
        let request_handle = Handle(req_raw);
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
        let headers = if hdrs.is_empty() { Vec::new() } else { wide(&hdrs) };
        let request = Request::new(request_handle, headers, req.cancel.clone())?;
        request.run("WinHttpSendRequest", WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE, |h| {
            let headers = &request.context.headers;
            let (ptr, len) = if headers.is_empty() {
                (ptr::null(), 0)
            } else {
                (headers.as_ptr(), u32::MAX)
            };
            // SAFETY: header va context song toi khi WinHTTP xong, GET khong co body.
            unsafe {
                WinHttpSendRequest(h, ptr, len, ptr::null_mut(), 0, 0, Arc::as_ptr(&request.context) as usize)
            }
        })?;
        request.run("WinHttpReceiveResponse", WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE, |h| {
            // SAFETY: h la request dang mo; reserved phai la NULL.
            unsafe { WinHttpReceiveResponse(h, ptr::null_mut()) }
        })?;
        let (status, location, content_length) = request.with_open(|h| {
            let status = query_status(h).ok_or_else(|| last_error("WinHttpQueryHeaders(status)"))?;
            let location = query_wide(h, QUERY_LOCATION).filter(|s| !s.is_empty());
            let content_length = query_u64(h, QUERY_CONTENT_LENGTH | QUERY_FLAG_NUMBER64);
            Ok((status, location, content_length))
        })?;
        request.check_cancel()?;
        let body = Box::new(WinHttpBody {
            request,
            _connect: connect,
            _session: session,
        });
        Ok(OneHopResponse {
            status,
            location,
            content_length,
            body,
        })
    }
}
