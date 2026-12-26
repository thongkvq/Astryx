//! Dieu khien PresentMon de do FPS game dang chay, giong `fps_pm.py`.

use std::ffi::c_void;
use std::io::{BufRead, BufReader};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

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

pub const PM_EXE: &str = "PresentMon.exe";
pub const SESSION: &str = "ASTRYX_FPS";
pub const WINDOW_S: f64 = 1.0;
pub const STALE_S: f64 = 3.0;
pub const EXCLUDE: [&str; 5] = [
    "dwm.exe",
    "msedgewebview2.exe",
    "Astryx.exe",
    "python.exe",
    "pythonw.exe",
];

#[cfg(target_pointer_width = "64")]
const _: () = assert!(
    core::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() == 144
);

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

/// Tim PresentMon.exe canh file exe hien tai, roi o thu muc hien tai.
pub fn find_exe() -> Option<PathBuf> {
    let mut bases = Vec::new();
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

struct Inner {
    child: Option<Child>,
    job: Option<OwnedHandle>,
}

pub struct FpsMonitor {
    exe: Option<PathBuf>,
    inner: Mutex<Inner>,
    on_line: Arc<dyn Fn(&str) + Send + Sync>,
}

impl FpsMonitor {
    pub fn new(exe: Option<PathBuf>, on_line: impl Fn(&str) + Send + Sync + 'static) -> Self {
        Self {
            exe,
            inner: Mutex::new(Inner {
                child: None,
                job: None,
            }),
            on_line: Arc::new(on_line),
        }
    }

    fn lock_inner(&self) -> MutexGuard<'_, Inner> {
        match self.inner.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    /// Bat PresentMon; dang chay thi khong lam gi.
    pub fn start(&self) -> Result<(), String> {
        let mut inner = self.lock_inner();
        let child_exited = match inner.child.as_mut() {
            Some(child) => match child.try_wait() {
                Ok(None) => return Ok(()),
                Ok(Some(_)) => true,
                Err(_) => return Ok(()),
            },
            None => false,
        };
        if child_exited {
            inner.child = None;
            inner.job = None;
        }

        let exe = match self.exe.as_ref() {
            Some(exe) => exe,
            None => return Err("Không thấy tools\\PresentMon.exe".to_string()),
        };

        let mut cmd = Command::new(exe);
        cmd.args([
            "--output_stdout",
            "--no_console_stats",
            "--stop_existing_session",
            "--session_name",
            SESSION,
            "--exclude_dropped",
        ]);
        for name in EXCLUDE {
            cmd.arg("--exclude").arg(name);
        }
        cmd.stdin(Stdio::null())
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

        let on_line = Arc::clone(&self.on_line);
        let reader = thread::Builder::new()
            .name("FpsReader".to_string())
            .spawn(move || read_lines(stdout, on_line));
        if let Err(e) = reader {
            kill_and_wait(&mut child, Duration::from_secs(3));
            drop(job);
            return Err(format!("Không tạo được luồng đọc PresentMon: {e}"));
        }

        inner.child = Some(child);
        inner.job = job;
        Ok(())
    }

    /// Dung PresentMon, dong job va don phien ETW cu. Goi lai nhieu lan duoc.
    pub fn stop(&self) {
        let (child, job) = {
            let mut inner = self.lock_inner();
            (inner.child.take(), inner.job.take())
        };
        if let Some(mut child) = child {
            kill_and_wait(&mut child, Duration::from_secs(3));
        }
        drop(job);
        if let Some(exe) = self.exe.as_ref() {
            cleanup_existing_session(exe);
        }
    }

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
}

impl Drop for FpsMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

fn read_lines(stdout: ChildStdout, on_line: Arc<dyn Fn(&str) + Send + Sync>) {
    let mut reader = BufReader::new(stdout);
    let mut buf = Vec::new();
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
                let line = String::from_utf8_lossy(&buf);
                on_line(line.as_ref());
            }
            Err(_) => break,
        }
    }
}

/// Diet tien trinh va cho toi da `timeout`; khong chan vo han.
fn kill_and_wait(child: &mut Child, timeout: Duration) {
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

fn cleanup_existing_session(exe: &Path) {
    let mut child = match Command::new(exe)
        .args([
            "--terminate_existing_session",
            "--session_name",
            SESSION,
        ])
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

fn create_job_for(pid: u32) -> Option<OwnedHandle> {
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
