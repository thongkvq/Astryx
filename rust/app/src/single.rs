//! Mot phien ban duy nhat (cong IPC), tuong thich `SingleInstance` trong `tray.py`.
//!
//! Instance dau tien bind 127.0.0.1:<cong theo che do> va nghe lenh `show`/`quit`.
//! Instance sau gui `show` cho ban dang chay (tra `ok`) roi tu thoat.
//! Chi ban Full moi duoc phep tat ban cu dang treo cong; ban thu khong bao gio
//! dung toi cong cua ban Full.

use crate::mode::AppMode;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const FULL_IPC_PORT: u16 = 47391;
pub const TRIAL_IPC_PORT: u16 = 47392;

/// Cong IPC theo che do: Full -> 47391, Trial -> 47392.
pub fn ipc_port(mode: AppMode) -> u16 {
    if matches!(mode, AppMode::Full) {
        FULL_IPC_PORT
    } else {
        TRIAL_IPC_PORT
    }
}

/// Lenh doc duoc tu ket noi IPC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpcRequest {
    Show,
    Quit,
}

/// Giong Python: `msg.startswith(b"show")` / `msg.startswith(b"quit")` (uu tien show).
pub fn parse_request(bytes: &[u8]) -> Option<IpcRequest> {
    if bytes.starts_with(b"show") {
        Some(IpcRequest::Show)
    } else if bytes.starts_with(b"quit") {
        Some(IpcRequest::Quit)
    } else {
        None
    }
}

/// Giong Python: c.recv(8).startswith(b"ok").
pub fn is_ok_reply(bytes: &[u8]) -> bool {
    bytes.starts_with(b"ok")
}

fn addr_of(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

/// Lock nhung van dung duoc neu mutex bi poison (khong panic).
fn lock_or_recover<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    match m.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// Gui `show` cho ban dang chay; `true` neu no tra loi bat dau bang `ok`.
/// Connect timeout 2s, doc toi da 8 byte voi timeout `timeout`; moi loi -> false.
pub fn ping_show(port: u16, timeout: Duration) -> bool {
    let addr = addr_of(port);
    let mut stream = match TcpStream::connect_timeout(&addr, Duration::from_secs(2)) {
        Ok(s) => s,
        Err(_) => return false,
    };
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    if stream.write_all(b"show").is_err() {
        return false;
    }
    let mut buf = [0u8; 8];
    match stream.read(&mut buf) {
        Ok(n) => is_ok_reply(&buf[..n]),
        Err(_) => false,
    }
}

/// Yeu cau thoat em. Ban Windows moi cho handle tien trinh; ban cu cho cong IPC.
pub fn request_quit(port: u16, timeout: Duration) -> bool {
    let mut env = RealQuitEnv { addr: addr_of(port) };
    let deadline = env.now() + timeout;
    #[cfg(windows)]
    {
        request_quit_until(&mut env, deadline)
    }
    #[cfg(not(windows))]
    {
        request_legacy_quit(&mut env, deadline)
    }
}

/// Han hoi PID phai dai hon thoi gian may chu giu mot ket noi (2 s) vi vong
/// accept la tuan tu; qua han thi lui ve duong quit cu, khong bao that bai.
#[cfg(any(windows, test))]
const PID_PROBE_LIMIT: Duration = Duration::from_secs(6);
const QUIT_STEP_LIMIT: Duration = Duration::from_secs(2);

fn remaining_at(now: Instant, deadline: Instant, limit: Duration) -> std::io::Result<Duration> {
    let left = deadline.saturating_duration_since(now).min(limit);
    if left.is_zero() {
        return Err(ErrorKind::TimedOut.into());
    }
    Ok(left)
}

fn remaining<E: QuitEnv>(
    env: &E,
    deadline: Instant,
    limit: Duration,
) -> std::io::Result<Duration> {
    remaining_at(env.now(), deadline, limit)
}

/// Thao tac mang cho `--quit`; tach ra de thu bang ban gia khong can socket.
trait QuitStream {
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    fn set_read_timeout(&mut self, timeout: Duration) -> std::io::Result<()>;
    fn set_write_timeout(&mut self, timeout: Duration) -> std::io::Result<()>;
    fn send_bytes(&mut self, buf: &[u8]) -> std::io::Result<()>;
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    fn recv_exact(&mut self, buf: &mut [u8]) -> std::io::Result<()>;
}

impl QuitStream for TcpStream {
    fn set_read_timeout(&mut self, timeout: Duration) -> std::io::Result<()> {
        TcpStream::set_read_timeout(self, Some(timeout))
    }
    fn set_write_timeout(&mut self, timeout: Duration) -> std::io::Result<()> {
        TcpStream::set_write_timeout(self, Some(timeout))
    }
    fn send_bytes(&mut self, buf: &[u8]) -> std::io::Result<()> {
        Write::write_all(self, buf)
    }
    fn recv_exact(&mut self, buf: &mut [u8]) -> std::io::Result<()> {
        Read::read_exact(self, buf)
    }
}

/// Ket noi, cho handle tien trinh va dong ho; ban that dung mang + Win32.
trait QuitEnv {
    type Stream: QuitStream;
    type Wait: FnOnce(Duration) -> bool;
    fn now(&self) -> Instant;
    fn sleep(&mut self, duration: Duration);
    fn connect(&mut self, timeout: Duration) -> std::io::Result<Self::Stream>;
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    fn open_process(&mut self, pid: u32) -> Option<Self::Wait>;
}

struct RealQuitEnv {
    addr: SocketAddr,
}

impl QuitEnv for RealQuitEnv {
    type Stream = TcpStream;
    type Wait = Box<dyn FnOnce(Duration) -> bool>;
    fn now(&self) -> Instant {
        Instant::now()
    }
    fn sleep(&mut self, duration: Duration) {
        thread::sleep(duration);
    }
    fn connect(&mut self, timeout: Duration) -> std::io::Result<TcpStream> {
        TcpStream::connect_timeout(&self.addr, timeout)
    }
    #[cfg(windows)]
    fn open_process(&mut self, pid: u32) -> Option<Self::Wait> {
        let wait = open_process_for_wait(pid)?;
        Some(Box::new(wait))
    }
    #[cfg(not(windows))]
    fn open_process(&mut self, _pid: u32) -> Option<Self::Wait> {
        None
    }
}

fn request_legacy_quit<E: QuitEnv>(env: &mut E, deadline: Instant) -> bool {
    // Khong ket noi duoc (moi loi ket noi) => cong da dong / khong co app.
    // Ket noi duoc nhung ghi loi la chuyen khac, khong coi la khong co app.
    let Ok(connect_timeout) = remaining(env, deadline, QUIT_STEP_LIMIT) else {
        return false;
    };
    let mut stream = match env.connect(connect_timeout) {
        Ok(stream) => stream,
        Err(_) => return true,
    };
    let Ok(write_timeout) = remaining(env, deadline, QUIT_STEP_LIMIT) else {
        return false;
    };
    if stream.set_write_timeout(write_timeout).is_err() || stream.send_bytes(b"quit").is_err() {
        return false;
    }
    drop(stream);
    while let Ok(left) = remaining(env, deadline, Duration::from_millis(400)) {
        env.sleep(left);
        let Ok(connect_timeout) = remaining(env, deadline, Duration::from_secs(1)) else {
            break;
        };
        match env.connect(connect_timeout) {
            // Con ket noi duoc => cong chua dong.
            Ok(stream) => drop(stream),
            Err(_) => {
                // Giong Python: cho ban cu nha file sau khi cong da dong.
                let Ok(grace) = remaining(env, deadline, Duration::from_secs(1)) else {
                    break;
                };
                env.sleep(grace);
                return grace == Duration::from_secs(1);
            }
        }
    }
    false
}

#[cfg(any(windows, test))]
fn request_quit_with_timeout<E: QuitEnv>(env: &mut E, timeout: Duration) -> bool {
    let deadline = env.now() + timeout;
    request_quit_until(env, deadline)
}

#[cfg(any(windows, test))]
fn request_quit_until<E: QuitEnv>(env: &mut E, deadline: Instant) -> bool {
    let probe_deadline = deadline.min(env.now() + PID_PROBE_LIMIT);
    let Ok(connect_timeout) = remaining(env, probe_deadline, PID_PROBE_LIMIT) else {
        return false;
    };
    let mut stream = match env.connect(connect_timeout) {
        Ok(stream) => stream,
        // Moi loi ket noi => khong co app dang nghe => coi nhu da thoat (ma 0).
        Err(_) => return true,
    };
    // Ket noi duoc nhung khong nhan duoc PID (ban cu bo qua `p` va dong ket
    // noi, hoac ban ban/qua han): lui ve duong quit cu cho toi het han tong.
    let Some(pid) = probe_pid(env, &mut stream, probe_deadline) else {
        drop(stream);
        return request_legacy_quit(env, deadline);
    };

    // Giu handle truoc khi gui lenh de khong nham PID tai dung.
    let Some(wait) = env.open_process(pid) else {
        return false;
    };
    // Gui q/doc k loi hay ack khac 'k' van phai cho handle toi het han: app
    // co the dang thoat san, hoac co lenh --quit thu hai.
    let _ = send_quit_confirm(env, &mut stream, deadline);
    drop(stream);
    let left = deadline.saturating_duration_since(env.now());
    wait(left)
}

#[cfg(any(windows, test))]
fn probe_pid<E: QuitEnv>(
    env: &mut E,
    stream: &mut E::Stream,
    probe_deadline: Instant,
) -> Option<u32> {
    let write_timeout = remaining(env, probe_deadline, PID_PROBE_LIMIT).ok()?;
    stream.set_write_timeout(write_timeout).ok()?;
    stream.send_bytes(b"p").ok()?;
    let mut pid = [0u8; 4];
    for byte in pid.iter_mut() {
        let read_timeout = remaining(env, probe_deadline, PID_PROBE_LIMIT).ok()?;
        stream.set_read_timeout(read_timeout).ok()?;
        stream.recv_exact(std::slice::from_mut(byte)).ok()?;
    }
    Some(u32::from_le_bytes(pid))
}

#[cfg(any(windows, test))]
fn send_quit_confirm<E: QuitEnv>(
    env: &mut E,
    stream: &mut E::Stream,
    deadline: Instant,
) -> std::io::Result<bool> {
    let write_timeout = remaining(env, deadline, QUIT_STEP_LIMIT)?;
    stream.set_write_timeout(write_timeout)?;
    stream.send_bytes(b"q")?;
    let read_timeout = remaining(env, deadline, QUIT_STEP_LIMIT)?;
    stream.set_read_timeout(read_timeout)?;
    let mut ack = [0u8; 1];
    stream.recv_exact(&mut ack)?;
    Ok(ack[0] == b'k')
}

#[cfg(windows)]
fn open_process_for_wait(pid: u32) -> Option<impl FnOnce(Duration) -> bool> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };

    // SAFETY: chi xin quyen cho tien trinh thoat; handle do ham nay so huu.
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    Some(move |left: Duration| {
        let ms = left.as_millis().min(u128::from(u32::MAX - 1)) as u32;
        // SAFETY: OwnedHandle giu handle hop le cho den khi cho xong.
        (unsafe { WaitForSingleObject(handle.as_raw_handle(), ms) }) == WAIT_OBJECT_0
    })
}

/// Doc, ghi tra loi, roi goi callback tren luong rieng. Tra ve ngay khi ket
/// thuc (stream dong sau khi gui `ok` / nhan `quit`), khong chan luong accept lau.
fn handle_conn(
    mut stream: TcpStream,
    on_show: &Arc<dyn Fn() + Send + Sync>,
    on_quit: &Arc<dyn Fn() + Send + Sync>,
) {
    // Windows: socket tu accept() thua ke che do nonblocking cua listener.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut buf = [0u8; 16];
    let n = match stream.read(&mut buf) {
        Ok(0) => return,
        Ok(n) => n,
        Err(_) => return,
    };
    let request = if &buf[..n] == b"p" {
        let mut quit = [0];
        if stream.set_write_timeout(Some(Duration::from_secs(2))).is_err()
            || stream.write_all(&std::process::id().to_le_bytes()).is_err()
            || stream.read_exact(&mut quit).is_err()
            || quit != [b'q']
        {
            return;
        }
        let _ = stream.write_all(b"k");
        Some(IpcRequest::Quit)
    } else {
        parse_request(&buf[..n])
    };
    match request {
        Some(IpcRequest::Show) => {
            // Loi ghi (client dong som) van phai bao len cua so nhu Python.
            let _ = stream.write_all(b"ok");
            let _ = stream.flush();
            let cb = Arc::clone(on_show);
            let _ = thread::Builder::new()
                .name("AstryxShow".to_string())
                .spawn(move || cb());
        }
        Some(IpcRequest::Quit) => {
            let cb = Arc::clone(on_quit);
            let _ = thread::Builder::new()
                .name("AstryxQuit".to_string())
                .spawn(move || cb());
        }
        None => {}
    }
}

/// Vong accept chay tren luong "AstryxIpc".
fn serve(
    listener: TcpListener,
    stop: Arc<AtomicBool>,
    on_show: Arc<dyn Fn() + Send + Sync>,
    on_quit: Arc<dyn Fn() + Send + Sync>,
) {
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                if stop.load(Ordering::SeqCst) {
                    // Dung giua chung: dong ket noi moi, thoat vong.
                    return;
                }
                // Ket noi rac/loi doc duoc xu ly ben trong, khong lam chet vong.
                handle_conn(stream, &on_show, &on_quit);
            }
            Err(ref e) if e.kind() == ErrorKind::WouldBlock => {
                // Listener nonblocking: de nap voi stop.
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => {
                // Loi tam thoi (vd EMFILE): nghi ngan roi tiep tuc, khong panic.
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

/// Mot instance dang giu cong IPC.
pub struct SingleInstance {
    listener: Mutex<Option<TcpListener>>,
    port: u16,
    started: AtomicBool,
    stop: Arc<AtomicBool>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

impl SingleInstance {
    /// Bind 127.0.0.1:port va bat nonblocking. `port = 0` cho OS chon cong
    /// (dung cho test); cong that xem bang `port()`.
    pub fn bind(port: u16) -> std::io::Result<Self> {
        let listener = TcpListener::bind(addr_of(port))?;
        let actual = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;
        Ok(Self {
            listener: Mutex::new(Some(listener)),
            port: actual,
            started: AtomicBool::new(false),
            stop: Arc::new(AtomicBool::new(false)),
            handle: Mutex::new(None),
        })
    }

    /// Cong dang bind.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Tach luong accept ("AstryxIpc"). Goi lai lan sau thi khong lam gi.
    pub fn start(
        &self,
        on_show: impl Fn() + Send + Sync + 'static,
        on_quit: impl Fn() + Send + Sync + 'static,
    ) {
        // Da chay roi (hoac dang chay) -> khong lam gi them.
        if self.started.swap(true, Ordering::SeqCst) {
            return;
        }
        let listener_clone = {
            let guard = lock_or_recover(&self.listener);
            match guard.as_ref() {
                Some(l) => match l.try_clone() {
                    Ok(clone) => clone,
                    Err(_) => {
                        self.started.store(false, Ordering::SeqCst);
                        return;
                    }
                },
                None => {
                    self.started.store(false, Ordering::SeqCst);
                    return;
                }
            }
        };
        let on_show: Arc<dyn Fn() + Send + Sync> = Arc::new(on_show);
        let on_quit: Arc<dyn Fn() + Send + Sync> = Arc::new(on_quit);
        // Windows: ban sao socket khong chac giu che do nonblocking; thieu no
        // thi accept() chan mai va release() cho join vo han.
        let _ = listener_clone.set_nonblocking(true);
        let stop = Arc::clone(&self.stop);
        let spawned = thread::Builder::new()
            .name("AstryxIpc".to_string())
            .spawn(move || serve(listener_clone, stop, on_show, on_quit));
        match spawned {
            Ok(handle) => {
                let mut guard = lock_or_recover(&self.handle);
                *guard = Some(handle);
            }
            Err(_) => {
                // Khong tao duoc luong: coi nhu chua start; caller co the thu lai.
                self.started.store(false, Ordering::SeqCst);
            }
        }
    }

    /// Dung luong accept, dong listener de cong co the bind lai.
    /// Cho toi da khoang 2s neu luong dang xu ly mot ket noi cham.
    pub fn release(&self) {
        self.stop.store(true, Ordering::SeqCst);
        let handle = lock_or_recover(&self.handle).take();
        if let Some(h) = handle {
            let _ = h.join();
        }
        let listener = lock_or_recover(&self.listener).take();
        drop(listener);
    }
}

/// Thu chiem instance cho che do `mode`.
///
/// - Bind duoc cong -> start va tra ve Some.
/// - Bind loi -> hoi instance dang chay bang `show`; no tra loi -> None
///   (da bao len cua so roi, minh thoat).
/// - Chi Full: tat instance cu dang giu cong ma khong tra loi, roi thu bind
///   lai toi 20 lan (moi lan cach 250ms).
/// - Trial khong bao gio goi kill, khong bao gio dong tien trinh khac, va
///   chi ping/quit dung cong cua Trial (suy tu `mode`).
pub fn acquire(
    mode: AppMode,
    on_show: impl Fn() + Send + Sync + 'static,
    on_quit: impl Fn() + Send + Sync + 'static,
) -> Option<SingleInstance> {
    acquire_on_port(mode, ipc_port(mode), on_show, on_quit)
}

/// Nhu `acquire` nhung cong cho truoc (test dung cong do OS chon).
fn acquire_on_port(
    mode: AppMode,
    port: u16,
    on_show: impl Fn() + Send + Sync + 'static,
    on_quit: impl Fn() + Send + Sync + 'static,
) -> Option<SingleInstance> {
    let full = matches!(mode, AppMode::Full);
    if let Ok(inst) = SingleInstance::bind(port) {
        inst.start(on_show, on_quit);
        return Some(inst);
    }
    if ping_show(port, Duration::from_secs(5)) {
        // Ban dang chay da nhan `show` va tra `ok`.
        return None;
    }
    if full {
        // Ban Full duoc phep tat ban cu treo cong (chi tren Windows).
        let _ = kill_hung_instance(port);
        for _ in 0..20 {
            thread::sleep(Duration::from_millis(250));
            if let Ok(inst) = SingleInstance::bind(port) {
                inst.start(on_show, on_quit);
                return Some(inst);
            }
        }
    }
    None
}

/// Chiem cong IPC truoc, chi goi `build` (dung DeviceSet/WinSource/controller,
/// may chu HTTP...) khi da chac minh la ban duy nhat.
///
/// - Cong dang co ban khac giu -> `Ok(None)`, `build` khong duoc goi.
/// - Chiem duoc -> `build` chay; loi khi build thi nha cong roi tra loi.
pub fn acquire_and_build<T, E>(
    mode: AppMode,
    port: u16,
    on_show: impl Fn() + Send + Sync + 'static,
    on_quit: impl Fn() + Send + Sync + 'static,
    build: impl FnOnce() -> Result<T, E>,
) -> Result<Option<(SingleInstance, T)>, E> {
    let Some(inst) = acquire_on_port(mode, port, on_show, on_quit) else {
        return Ok(None);
    };
    match build() {
        Ok(value) => Ok(Some((inst, value))),
        Err(e) => {
            inst.release();
            Err(e)
        }
    }
}

/// Quyet dinh co tat tien trinh dang giu cong IPC khong (ham thuan, test duoc).
///
/// Chi tat khi: dung cong cua ta, khong phai chinh minh, va ten file chung
/// (da lower) trung ten minh hoac chua "astryx". Ten rong -> khong.
pub fn should_kill_listener(
    target_port: u16,
    ipc_port: u16,
    pid: u32,
    own_pid: u32,
    exe_name: &str,
    own_exe_name: &str,
) -> bool {
    if target_port != ipc_port || pid == own_pid {
        return false;
    }
    let name = exe_name.to_lowercase();
    if name.is_empty() {
        return false;
    }
    let own = own_exe_name.to_lowercase();
    (!own.is_empty() && name == own) || name.contains("astryx")
}

#[cfg(windows)]
fn file_name_lower(path: &str) -> String {
    let mut name = path;
    if let Some(i) = path.rfind(|c| c == '\\' || c == '/') {
        name = &path[i + 1..];
    }
    name.to_lowercase()
}

/// Tat instance cu khong tra loi tren Windows. Tra true neu da tat it nhat mot.
#[cfg(windows)]
fn kill_hung_instance(port: u16) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
        MIB_TCP_STATE_LISTEN, TCP_TABLE_OWNER_PID_LISTENER,
    };
    use windows_sys::Win32::Networking::WinSock::AF_INET;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcessId, OpenProcess, TerminateProcess, WaitForSingleObject,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    };

    let mut size: u32 = 0;
    // SAFETY: hoi kich thuoc truoc voi con tro null; API chi ghi vao `size`.
    let ret = unsafe {
        GetExtendedTcpTable(
            std::ptr::null_mut(),
            &mut size,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if ret != ERROR_INSUFFICIENT_BUFFER || size == 0 {
        return false;
    }

    // Dung Vec<u32> de bo nho can 4 byte (giong MIB_TCPTABLE_OWNER_PID).
    let words = (size as usize + 3) / 4 + 1;
    let mut buf: Vec<u32> = vec![0u32; words];
    let mut size2 = (words * 4) as u32;
    // SAFETY: buf co it nhat `size` byte; GetExtendedTcpTable ghi toi da size2 byte.
    let ret = unsafe {
        GetExtendedTcpTable(
            buf.as_mut_ptr() as *mut core::ffi::c_void,
            &mut size2,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if ret != NO_ERROR || size2 < 4 {
        return false;
    }

    let own_pid = unsafe { GetCurrentProcessId() };
    let own_name = match process_image_name(own_pid) {
        Some(n) => n,
        None => String::new(),
    };
    let row_size = core::mem::size_of::<MIB_TCPROW_OWNER_PID>();
    let max_rows = if row_size == 0 {
        0
    } else {
        (words * 4 - 4) / row_size
    };
    // SAFETY: API vua ghi MIB_TCPTABLE_OWNER_PID (header 4 byte + cac dong)
    // vao buf; doc header va cac dong khong vuot qua `max_rows`.
    let (entries, rows_ptr) = unsafe {
        let table = buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID;
        let n = (*table).dwNumEntries as usize;
        let rows = (table as *const u8).add(core::mem::size_of::<u32>())
            as *const MIB_TCPROW_OWNER_PID;
        (n.min(max_rows), rows)
    };

    let mut killed = false;
    for i in 0..entries {
        // SAFETY: i < entries <= max_rows, con tro nam trong buf.
        let row = unsafe { *rows_ptr.add(i) };
        if row.dwState != MIB_TCP_STATE_LISTEN as u32 {
            continue;
        }
        // dwLocalPort la network byte order trong 16 bit thap.
        let row_port = u16::from_be(row.dwLocalPort as u16);
        let pid = row.dwOwningPid;
        if pid == 0 || pid == own_pid {
            continue;
        }
        let name = match process_image_name(pid) {
            Some(n) => n,
            None => continue,
        };
        if !should_kill_listener(row_port, port, pid, own_pid, &name, &own_name) {
            continue; // khong phai Astryx -> khong dung vao
        }
        // SAFETY: OpenProcess chi mo xu ly voi quyen doc ten + tinh + ket thuc;
        // pid co the khong con song thi tra null, khong ghi gi.
        let handle = unsafe {
            OpenProcess(
                PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            )
        };
        if handle.is_null() {
            continue;
        }
        // SAFETY: handle moi mo hop le; ket thuc tien trinh cu dang treo cong.
        let ok = unsafe { TerminateProcess(handle, 1) };
        if ok != 0 {
            // SAFETY: cho toi 5 giay cho tien trinh ket thuc (giong p.wait(5)).
            unsafe {
                WaitForSingleObject(handle, 5000);
            }
            killed = true;
        }
        // SAFETY: handle do OpenProcess tra ve, chua bi dong o tren.
        unsafe {
            CloseHandle(handle);
        }
    }
    killed
}

/// Ten file (lower) cua tien trinh theo pid, tren Windows.
#[cfg(windows)]
fn process_image_name(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    // SAFETY: chi mo xu ly doc thong tin anh tien trinh, khong ghi gi.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let mut buf: Vec<u16> = vec![0u16; 32768];
    let mut len = buf.len() as u32;
    // SAFETY: buf co 32768 phan tu; len la so phan tu; API ghi toi da len phan tu.
    let ok = unsafe {
        QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len)
    };
    // SAFETY: handle mo boi OpenProcess ngay tren, chua dong lan nao.
    unsafe {
        CloseHandle(handle);
    }
    if ok == 0 || len == 0 {
        return None;
    }
    let n = (len as usize).min(buf.len());
    let path = String::from_utf16_lossy(&buf[..n]);
    Some(file_name_lower(&path))
}

/// Ngoai Windows: khong co cach tat tien trinh khac -> false.
#[cfg(not(windows))]
fn kill_hung_instance(port: u16) -> bool {
    let _ = port;
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    type Events = Arc<Mutex<Vec<&'static str>>>;

    struct FakeStream {
        written: Arc<Mutex<Vec<u8>>>,
        events: Option<Events>,
        write_results: VecDeque<std::io::Result<()>>,
        read_results: VecDeque<std::io::Result<Vec<u8>>>,
        pending: Vec<u8>,
    }

    impl FakeStream {
        fn new() -> Self {
            Self {
                written: Arc::new(Mutex::new(Vec::new())),
                events: None,
                write_results: VecDeque::new(),
                read_results: VecDeque::new(),
                pending: Vec::new(),
            }
        }

        fn reading(read_results: Vec<std::io::Result<Vec<u8>>>) -> Self {
            let mut stream = Self::new();
            stream.read_results = read_results.into();
            stream
        }
    }

    impl QuitStream for FakeStream {
        fn set_read_timeout(&mut self, _timeout: Duration) -> std::io::Result<()> {
            Ok(())
        }
        fn set_write_timeout(&mut self, _timeout: Duration) -> std::io::Result<()> {
            Ok(())
        }
        fn send_bytes(&mut self, buf: &[u8]) -> std::io::Result<()> {
            self.written
                .lock()
                .expect("lock written")
                .extend_from_slice(buf);
            if let Some(events) = &self.events {
                if buf == b"p" || buf == b"q" {
                    events
                        .lock()
                        .expect("lock events")
                        .push(if buf == b"p" { "p" } else { "q" });
                }
            }
            match self.write_results.pop_front() {
                Some(result) => result,
                None => Ok(()),
            }
        }
        fn recv_exact(&mut self, buf: &mut [u8]) -> std::io::Result<()> {
            while self.pending.len() < buf.len() {
                match self.read_results.pop_front() {
                    Some(Ok(chunk)) => self.pending.extend_from_slice(&chunk),
                    Some(Err(e)) => return Err(e),
                    None => return Err(ErrorKind::UnexpectedEof.into()),
                }
            }
            let rest = self.pending.split_off(buf.len());
            buf.copy_from_slice(&self.pending);
            self.pending = rest;
            Ok(())
        }
    }

    struct FakeEnv {
        now: Instant,
        connects: VecDeque<Result<FakeStream, ErrorKind>>,
        waits: VecDeque<Option<Box<dyn FnOnce(Duration) -> bool>>>,
        sleeps: Vec<Duration>,
        opened_pids: Vec<u32>,
        events: Events,
    }

    impl FakeEnv {
        fn new() -> Self {
            Self {
                now: Instant::now(),
                connects: VecDeque::new(),
                waits: VecDeque::new(),
                sleeps: Vec::new(),
                opened_pids: Vec::new(),
                events: Arc::new(Mutex::new(Vec::new())),
            }
        }
    }

    impl QuitEnv for FakeEnv {
        type Stream = FakeStream;
        type Wait = Box<dyn FnOnce(Duration) -> bool>;
        fn now(&self) -> Instant {
            self.now
        }
        fn sleep(&mut self, duration: Duration) {
            self.sleeps.push(duration);
            self.now += duration;
        }
        fn connect(&mut self, _timeout: Duration) -> std::io::Result<FakeStream> {
            match self.connects.pop_front() {
                Some(Ok(stream)) => Ok(stream),
                Some(Err(kind)) => Err(kind.into()),
                None => Err(ErrorKind::ConnectionRefused.into()),
            }
        }
        fn open_process(&mut self, pid: u32) -> Option<Self::Wait> {
            self.opened_pids.push(pid);
            self.events.lock().expect("lock events").push("open");
            self.waits.pop_front().flatten()
        }
    }

    #[test]
    fn quit_khong_co_app_khi_connect_timed_out() {
        // Windows: connect_timeout toi cong loopback da dong thuong tra TimedOut
        // sau ~2s. Moi loi ket noi = khong co app => --quit thanh cong (ma 0).
        let mut env = FakeEnv::new();
        env.connects.push_back(Err(ErrorKind::TimedOut));
        assert!(request_quit_with_timeout(&mut env, Duration::from_secs(20)));
        assert!(env.opened_pids.is_empty());
        assert!(env.sleeps.is_empty(), "khong co app thi khong duoc cho");
    }

    #[test]
    fn quit_van_cho_handle_khi_gui_q_hoac_doc_k_loi() {
        let pid = 4242u32;
        for gui_q_loi in [true, false] {
            let mut env = FakeEnv::new();
            let mut probe =
                FakeStream::reading(vec![Ok(pid.to_le_bytes().to_vec()), Err(ErrorKind::ConnectionReset.into())]);
            if gui_q_loi {
                probe.write_results.push_back(Ok(()));
                probe
                    .write_results
                    .push_back(Err(ErrorKind::BrokenPipe.into()));
            }
            probe.events = Some(Arc::clone(&env.events));
            env.connects.push_back(Ok(probe));

            let wait_log = Arc::new(Mutex::new(Vec::new()));
            let log = Arc::clone(&wait_log);
            env.waits.push_back(Some(Box::new(move |left| {
                log.lock().expect("lock wait").push(left);
                true
            })));

            assert!(
                request_quit_with_timeout(&mut env, Duration::from_secs(20)),
                "loi sau khi co handle (gui_q_loi={gui_q_loi}) van phai cho handle"
            );
            assert_eq!(env.opened_pids, vec![pid]);
            assert_eq!(
                wait_log.lock().expect("lock wait").len(),
                1,
                "phai cho handle den khi thoat (gui_q_loi={gui_q_loi})"
            );
            let events = env.events.lock().expect("lock events").clone();
            let open_pos = events.iter().position(|e| *e == "open").expect("open");
            let q_pos = events.iter().position(|e| *e == "q").expect("q");
            assert!(
                open_pos < q_pos,
                "phai mo handle truoc khi gui q: {events:?}"
            );
        }
    }

    #[test]
    fn quit_hoi_pid_qua_han_thi_lui_duong_quit_cu() {
        let mut env = FakeEnv::new();
        // Ket noi duoc nhung doc PID qua han (may chu dang ban ket noi khac).
        env.connects
            .push_back(Ok(FakeStream::reading(vec![Err(ErrorKind::TimedOut.into())])));
        // Duong cu: gui "quit" tren ket noi moi, roi cong dong trong luc cho.
        let legacy = FakeStream::new();
        let legacy_log = Arc::clone(&legacy.written);
        env.connects.push_back(Ok(legacy));
        env.connects.push_back(Err(ErrorKind::TimedOut));

        assert!(request_quit_with_timeout(&mut env, Duration::from_secs(20)));
        assert!(env.opened_pids.is_empty());
        assert_eq!(
            legacy_log.lock().expect("lock legacy").as_slice(),
            b"quit",
            "phai gui quit tren duong cu"
        );
        assert_eq!(
            env.sleeps,
            vec![Duration::from_millis(400), Duration::from_secs(1)]
        );
    }
}
