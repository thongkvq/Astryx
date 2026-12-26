//! FPS game dang chay (PresentMon) cho backend ban Rust.
//!
//! Phien ETW rieng `ASTRYX_RS_FPS` de chay song song voi app Python (app Python dung
//! ten phien khac). Dung lai logic doc CSV / tinh FPS cua `astryx_core::fps`.
//! State JSON giu cac khoa `frames`, `apps`, `last_state`, `error`, `logs`
//! giong `parity/record_hub.py` `_state_from_mon`.

use std::path::{Path, PathBuf};

#[cfg(windows)]
use std::sync::atomic::Ordering;
#[cfg(windows)]
use std::sync::{Arc, Mutex, MutexGuard};
#[cfg(windows)]
use std::time::Duration;

/// Ten phien ETW rieng cua ban Rust (khong trung voi app Python).
pub const SESSION_NAME: &str = "ASTRYX_RS_FPS";

/// Ten file PresentMon.
const PM_EXE: &str = "PresentMon.exe";

/// Cac tien trinh khong can do FPS (giong `fps_pm.py`).
pub const EXCLUDE: [&str; 5] = [
    "dwm.exe",
    "msedgewebview2.exe",
    "Astryx.exe",
    "python.exe",
    "pythonw.exe",
];

/// Tham so PresentMon khi bat dau do.
pub fn start_args() -> Vec<String> {
    let mut out = vec![
        "--output_stdout".to_string(),
        "--no_console_stats".to_string(),
        "--stop_existing_session".to_string(),
        "--session_name".to_string(),
        SESSION_NAME.to_string(),
        "--exclude_dropped".to_string(),
    ];
    for name in EXCLUDE {
        out.push("--exclude".to_string());
        out.push(name.to_string());
    }
    out
}

/// Tham so tat phien ETW khi dung.
pub fn stop_args() -> Vec<String> {
    vec![
        "--terminate_existing_session".to_string(),
        "--session_name".to_string(),
        SESSION_NAME.to_string(),
    ]
}

/// Tim PresentMon.exe trong cac thu muc goc, theo thu tu: `<base>/tools/` roi `<base>/`.
pub fn find_exe_in(bases: &[PathBuf]) -> Option<PathBuf> {
    for base in bases {
        let in_tools = base.join("tools").join(PM_EXE);
        if in_tools.is_file() {
            return Some(in_tools);
        }
        let direct = base.join(PM_EXE);
        if direct.is_file() {
            return Some(direct);
        }
    }
    None
}

/// Tim PresentMon.exe: `<root>/tools/`, `<root>/`, thu muc exe hien tai, thu muc lam viec.
pub fn find_exe(root: &Path) -> Option<PathBuf> {
    let mut bases = vec![root.to_path_buf()];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            bases.push(parent.to_path_buf());
        }
    }
    if let Ok(dir) = std::env::current_dir() {
        bases.push(dir);
    }
    find_exe_in(&bases)
}

/// Phien do FPS game dang chay.
pub struct FpsSession {
    #[cfg_attr(not(windows), allow(dead_code))]
    exe: Option<PathBuf>,
    #[cfg(windows)]
    inner: Mutex<Inner>,
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::io::{BufRead, BufReader};
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use std::process::{Child, ChildStdout, Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, MutexGuard};
    use std::thread;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use serde_json::{Map, Value};
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, PROCESS_SET_QUOTA,
        PROCESS_TERMINATE,
    };

    use super::{start_args, stop_args};

    #[cfg(target_pointer_width = "64")]
    const _: () = assert!(
        core::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() == 144
    );

    pub(super) struct Inner {
        pub(super) child: Option<Child>,
        pub(super) job: Option<OwnedHandle>,
        pub(super) alive: Option<Arc<AtomicBool>>,
        pub(super) active: bool,
        pub(super) state: Arc<Mutex<Value>>,
    }

    pub(super) fn empty_state() -> Value {
        let mut obj = Map::new();
        obj.insert("frames".to_string(), Value::Array(Vec::new()));
        obj.insert("apps".to_string(), Value::Array(Vec::new()));
        obj.insert("last_state".to_string(), Value::Null);
        obj.insert("error".to_string(), Value::Null);
        obj.insert("logs".to_string(), Value::Array(Vec::new()));
        Value::Object(obj)
    }

    pub(super) fn lock_state(state: &Mutex<Value>) -> MutexGuard<'_, Value> {
        match state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// Gio he thong (giay ke tu epoch), dung chung cho luc doc dong va luc tinh FPS.
    pub(super) fn now_secs() -> f64 {
        match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(d) => d.as_secs_f64(),
            Err(_) => 0.0,
        }
    }

    fn total_items(state: &Value) -> u64 {
        let frames = match state.get("frames").and_then(|v| v.as_array()) {
            Some(v) => v,
            None => return 0,
        };
        let mut n: u64 = 0;
        for entry in frames {
            if let Some(items) = entry.get(2).and_then(|v| v.as_array()) {
                n += items.len() as u64;
            }
        }
        n
    }

    /// Khi deque da day 2000 muc, muc moi van duoc them (va muc cu bi bo).
    /// Nhan ra viec them nay bang moc thoi gian `a` cua muc cuoi.
    fn appended_at_cap(state: &Value, now: f64) -> bool {
        let frames = match state.get("frames").and_then(|v| v.as_array()) {
            Some(v) => v,
            None => return false,
        };
        for entry in frames {
            if let Some(items) = entry.get(2).and_then(|v| v.as_array()) {
                if items.len() >= 2000 {
                    let last_a = items
                        .last()
                        .and_then(|it| it.get(0))
                        .and_then(|v| v.as_f64());
                    if last_a == Some(now) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// `astryx_core::fps::reader` luon ghi "PresentMon da dung" o cuoi moi lan goi
    /// (vi ban port mo phong ca ket thuc luong). Khi PresentMon con chay, bo danh dau
    /// tam thoi de state giu trang thai dang chay; luc that su het dong moi ghi lai.
    fn clear_end_marker(state: &mut Value) {
        let obj = match state {
            Value::Object(o) => o,
            _ => return,
        };
        let is_end = match obj.get("error") {
            Some(Value::String(s)) => s == "PresentMon đã dừng",
            _ => false,
        };
        if !is_end {
            return;
        }
        obj.insert("error".to_string(), Value::Null);
        if let Some(Value::Array(logs)) = obj.get_mut("logs") {
            let pop = match logs.last() {
                Some(Value::String(s)) => s.starts_with("FPS: PresentMon dừng bất ngờ"),
                _ => false,
            };
            if pop {
                logs.pop();
            }
        }
    }

    fn read_lines(stdout: ChildStdout, state: Arc<Mutex<Value>>, alive: Arc<AtomicBool>) {
        let mut reader = BufReader::new(stdout);
        let mut buf = Vec::new();
        let mut frames: u64 = 0;
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf) {
                Ok(0) => break,
                Ok(_) => {
                    if buf.last() == Some(&b'\n') {
                        buf.pop();
                        if buf.last() == Some(&b'\r') {
                            buf.pop();
                        }
                    }
                    if !alive.load(Ordering::SeqCst) {
                        break;
                    }
                    let line = String::from_utf8_lossy(&buf).into_owned();
                    let now = now_secs();
                    let mut st = lock_state(&state);
                    let before = total_items(&st);
                    match astryx_core::fps::reader(&mut st, std::slice::from_ref(&line), now) {
                        Ok(()) => {
                            let after = total_items(&st);
                            if after > before || appended_at_cap(&st, now) {
                                frames += 1;
                            }
                            clear_end_marker(&mut st);
                        }
                        Err(_) => {
                            clear_end_marker(&mut st);
                        }
                    }
                }
                Err(_) => break,
            }
        }
        if alive.load(Ordering::SeqCst) {
            let mut st = lock_state(&state);
            if let Value::Object(obj) = &mut *st {
                obj.insert(
                    "error".to_string(),
                    Value::String("PresentMon đã dừng".to_string()),
                );
                if let Some(Value::Array(logs)) = obj.get_mut("logs") {
                    logs.push(Value::String(format!(
                        "FPS: PresentMon dừng bất ngờ (mã 0, đã nhận {} khung).",
                        frames
                    )));
                }
            }
        }
    }

    /// Diet tien trinh va cho toi da `timeout`; khong chan vo han.
    pub(super) fn kill_and_wait(child: &mut Child, timeout: Duration) {
        let _ = child.kill();
        let deadline = Instant::now() + timeout;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        return;
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => return,
            }
        }
    }

    pub(super) fn cleanup_existing_session(exe: &std::path::Path) {
        let mut child = match Command::new(exe)
            .args(stop_args())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
        {
            Ok(child) => child,
            Err(_) => return,
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        kill_and_wait(&mut child, Duration::from_secs(1));
                        return;
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => {
                    kill_and_wait(&mut child, Duration::from_secs(1));
                    return;
                }
            }
        }
    }

    pub(super) fn create_job_for(pid: u32) -> Option<OwnedHandle> {
        let job = create_job_object()?;
        configure_job_kill_on_close(&job);
        if let Some(process) = open_process_for_job(pid) {
            assign_process_to_job(&job, &process);
        }
        Some(job)
    }

    fn create_job_object() -> Option<OwnedHandle> {
        // An toan: khong dung thuoc tinh bao mat va ten job; handle moi duoc chuyen cho OwnedHandle.
        let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if raw.is_null() {
            None
        } else {
            Some(own_handle(raw))
        }
    }

    fn configure_job_kill_on_close(job: &OwnedHandle) {
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // An toan: job hop le, &info tro toi struct dung kich thuoc va song suot cuoc goi.
        unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const c_void,
                core::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
        }
    }

    fn open_process_for_job(pid: u32) -> Option<OwnedHandle> {
        // An toan: pid lay tu tien trinh vua tao; xin dung quyen de gan vao job.
        let raw = unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SET_QUOTA, 0, pid) };
        if raw.is_null() {
            None
        } else {
            Some(own_handle(raw))
        }
    }

    fn assign_process_to_job(job: &OwnedHandle, process: &OwnedHandle) {
        // An toan: hai handle deu hop le; ham chi gan tien trinh vao job.
        unsafe {
            AssignProcessToJobObject(job.as_raw_handle(), process.as_raw_handle());
        }
    }

    fn own_handle(raw: HANDLE) -> OwnedHandle {
        // An toan: raw la handle moi do API tao ra, chua thuoc ve ai khac; OwnedHandle dong bang Drop.
        unsafe { OwnedHandle::from_raw_handle(raw) }
    }

    pub(super) fn spawn(
        exe: &std::path::Path,
        state: &Arc<Mutex<Value>>,
    ) -> Result<(Child, Option<OwnedHandle>, Arc<AtomicBool>), String> {
        let mut cmd = Command::new(exe);
        cmd.args(start_args())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(e) => return Err(format!("Không chạy được PresentMon: {e}")),
        };
        let stdout = match child.stdout.take() {
            Some(stdout) => stdout,
            None => {
                kill_and_wait(&mut child, Duration::from_secs(3));
                return Err("Không lấy được stdout của PresentMon".to_string());
            }
        };
        let job = create_job_for(child.id());
        let alive = Arc::new(AtomicBool::new(true));
        let state_for_thread = Arc::clone(state);
        let alive_for_thread = Arc::clone(&alive);
        let spawned = thread::Builder::new()
            .name("FpsReader".to_string())
            .spawn(move || read_lines(stdout, state_for_thread, alive_for_thread));
        if let Err(e) = spawned {
            alive.store(false, Ordering::SeqCst);
            kill_and_wait(&mut child, Duration::from_secs(3));
            drop(job);
            return Err(format!("Không tạo được luồng đọc PresentMon: {e}"));
        }
        Ok((child, job, alive))
    }
}

#[cfg(windows)]
use imp::{
    cleanup_existing_session, empty_state, kill_and_wait, lock_state, now_secs, spawn, Inner,
};

impl FpsSession {
    pub fn new(exe: Option<PathBuf>) -> Self {
        #[cfg(windows)]
        {
            Self {
                exe,
                inner: Mutex::new(Inner {
                    child: None,
                    job: None,
                    alive: None,
                    active: false,
                    state: std::sync::Arc::new(Mutex::new(empty_state())),
                }),
            }
        }
        #[cfg(not(windows))]
        {
            Self { exe }
        }
    }

    #[cfg(windows)]
    fn lock_inner(&self) -> MutexGuard<'_, Inner> {
        match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// Bat PresentMon; dang chay thi khong lam gi.
    #[cfg(windows)]
    pub fn start(&self) -> Result<(), String> {
        let mut inner = self.lock_inner();
        let running = match inner.child.as_mut() {
            Some(child) => match child.try_wait() {
                Ok(None) => true,
                Ok(Some(_)) => false,
                Err(_) => true,
            },
            None => false,
        };
        if running {
            return Ok(());
        }
        if inner.child.is_some() {
            inner.child = None;
            inner.job = None;
            inner.active = false;
            if let Some(flag) = inner.alive.take() {
                flag.store(false, Ordering::SeqCst);
            }
        }
        let exe = match self.exe.as_ref() {
            Some(exe) => exe.clone(),
            None => return Err("Không thấy tools\\PresentMon.exe".to_string()),
        };
        let state = Arc::new(Mutex::new(empty_state()));
        let (child, job, alive) = spawn(&exe, &state)?;
        inner.alive = Some(alive);
        inner.child = Some(child);
        inner.job = job;
        inner.state = state;
        inner.active = true;
        Ok(())
    }

    #[cfg(not(windows))]
    pub fn start(&self) -> Result<(), String> {
        Err("Chỉ hỗ trợ Windows".to_string())
    }

    /// Dung PresentMon, dong job va don phien ETW. Goi lai nhieu lan duoc.
    #[cfg(windows)]
    pub fn stop(&self) {
        let (child, job, alive) = {
            let mut inner = self.lock_inner();
            inner.active = false;
            let alive = inner.alive.take();
            if let Some(flag) = &alive {
                flag.store(false, Ordering::SeqCst);
            }
            (inner.child.take(), inner.job.take(), alive)
        };
        let _ = alive;
        if let Some(mut child) = child {
            kill_and_wait(&mut child, Duration::from_secs(3));
        }
        drop(job);
        if let Some(exe) = self.exe.as_ref() {
            cleanup_existing_session(exe);
        }
        let state = {
            let inner = self.lock_inner();
            Arc::clone(&inner.state)
        };
        {
            let mut st = lock_state(&state);
            *st = empty_state();
        }
    }

    #[cfg(not(windows))]
    pub fn stop(&self) {}

    #[cfg(windows)]
    pub fn is_running(&self) -> bool {
        let mut inner = self.lock_inner();
        let state = match inner.child.as_mut() {
            Some(child) => child.try_wait(),
            None => return false,
        };
        match state {
            Ok(None) => true,
            Ok(Some(_)) => {
                inner.child = None;
                inner.job = None;
                false
            }
            Err(_) => true,
        }
    }

    #[cfg(not(windows))]
    pub fn is_running(&self) -> bool {
        false
    }

    /// Tinh FPS cua cua so phia truoc. Tra `None` khi phien chua chay / da dung,
    /// khi khong tinh la game, hoac khi co loi.
    #[cfg(windows)]
    pub fn current(&self, pid: Option<u32>, full: bool, need_fullscreen: bool) -> Option<f64> {
        let state = {
            let inner = self.lock_inner();
            if !inner.active {
                return None;
            }
            Arc::clone(&inner.state)
        };
        let now = now_secs();
        let pid_v = match pid {
            Some(p) => serde_json::Value::from(p),
            None => serde_json::Value::Null,
        };
        let mut st = lock_state(&state);
        match astryx_core::fps::fps(&mut st, &pid_v, full, now, need_fullscreen) {
            Ok(serde_json::Value::Number(n)) => n.as_f64(),
            Ok(_) => None,
            Err(_) => None,
        }
    }

    #[cfg(not(windows))]
    pub fn current(&self, _pid: Option<u32>, _full: bool, _need_fullscreen: bool) -> Option<f64> {
        None
    }
}

impl Drop for FpsSession {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Ten phien cua app Python (tinh ra, khong viet thang chuoi do).
    fn old_session_name() -> String {
        SESSION_NAME.replace("_RS", "")
    }

    #[test]
    fn session_name_dung_rieng() {
        assert_eq!(SESSION_NAME, "ASTRYX_RS_FPS");
        assert_ne!(SESSION_NAME, old_session_name());
        assert!(!start_args().iter().any(|a| a == &old_session_name()));
        assert!(!stop_args().iter().any(|a| a == &old_session_name()));
    }

    #[test]
    fn start_args_day_du() {
        let args = start_args();
        for flag in [
            "--output_stdout",
            "--no_console_stats",
            "--stop_existing_session",
            "--exclude_dropped",
        ] {
            assert!(args.iter().any(|a| a == flag), "thiếu {flag}");
        }
        assert!(args
            .windows(2)
            .any(|w| w[0] == "--session_name" && w[1] == SESSION_NAME));
        assert_eq!(EXCLUDE.len(), 5);
        for name in EXCLUDE {
            assert!(
                args.windows(2).any(|w| w[0] == "--exclude" && w[1] == name),
                "thiếu --exclude {name}"
            );
        }
        let mut count = 0usize;
        for (i, a) in args.iter().enumerate() {
            if a == "--exclude" && i + 1 < args.len() {
                count += 1;
            }
        }
        assert_eq!(count, 5);
    }

    #[test]
    fn stop_args_day_du() {
        let args = stop_args();
        assert!(args.iter().any(|a| a == "--terminate_existing_session"));
        assert!(args
            .windows(2)
            .any(|w| w[0] == "--session_name" && w[1] == SESSION_NAME));
        assert_eq!(args.len(), 3);
    }

    fn tam_dir(tag: &str) -> PathBuf {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("astryx-fps-test-{}-{}-{}", std::process::id(), tag, t))
    }

    #[test]
    fn find_exe_in_khong_co() {
        let none = tam_dir("khongco");
        assert!(find_exe_in(&[none]).is_none());
        assert!(find_exe_in(&[]).is_none());
    }

    #[test]
    fn find_exe_in_thu_muc_tools() {
        let dir = tam_dir("tools");
        if fs::create_dir_all(dir.join("tools")).is_err() {
            return;
        }
        let exe = dir.join("tools").join(PM_EXE);
        if fs::write(&exe, b"").is_err() {
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        let found = find_exe_in(&[PathBuf::from("/khong-ton-tai-astryx"), dir.clone()]);
        assert_eq!(found, Some(exe.clone()));
        let root_found = find_exe(&dir);
        assert_eq!(root_found, Some(exe));
        let _ = fs::remove_dir_all(&dir);
    }
}
