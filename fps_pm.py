"""Astryx v2.3.2 - FPS game dang chay (PresentMon cua Intel, doc su kien ETW cua Windows).

Khong chen vao game -> an toan voi anti-cheat. Chi chay PresentMon khi co dong FPS tren man main
(acquire/release dem so nguoi dung), tat han khi khong can.

FPS = 1000 / thoi gian khung trung binh (FrameTime) trong ~1 giay gan nhat, cua swapchain chay nhieu nhat
thuoc tien trinh dang o cua so phia truoc.
"Dang choi game" = cua so phia truoc dang ve khung hinh lien tuc VA phu kin man hinh (fullscreen / borderless).
Khong choi game -> None: dong FPS tren man doi sang cam bien thay the (rog_lcd.LiveRunner).
"""
import collections
import ctypes
import os
import subprocess
import sys
import threading
import time

PM_EXE = "PresentMon.exe"
SESSION = "ASTRYX_FPS"
WINDOW_S = 1.0          # cua so tinh FPS
STALE_S = 3.0           # qua lau khong nhan khung moi -> coi nhu khong co game (ETW gui theo dot ~1 s)
# khong can theo doi: compositor, giao dien Astryx (WebView2), trinh duyet nen
EXCLUDE = ("dwm.exe", "msedgewebview2.exe", "Astryx.exe", "python.exe", "pythonw.exe")

_lock = threading.Lock()
_mon = None
_users = 0


def _log_default(msg):
    print(msg)


def find_exe():
    """PresentMon.exe nam trong tools\\ canh file nay, hoac trong goi PyInstaller."""
    bases = []
    if getattr(sys, "_MEIPASS", None):
        bases.append(sys._MEIPASS)
    bases.append(os.path.dirname(os.path.abspath(sys.argv[0] or ".")))
    bases.append(os.path.dirname(os.path.abspath(__file__)))
    for b in bases:
        for p in (os.path.join(b, "tools", PM_EXE), os.path.join(b, PM_EXE)):
            if os.path.isfile(p):
                return p
    return None


# cua so cua Windows phu kin man nhung khong phai game
_SHELL_CLASSES = {"Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd",
                  "Windows.UI.Core.CoreWindow", "LockScreenBackstopFrame"}


class _RECT(ctypes.Structure):
    _fields_ = [("left", ctypes.c_long), ("top", ctypes.c_long),
                ("right", ctypes.c_long), ("bottom", ctypes.c_long)]


class _MONITORINFO(ctypes.Structure):
    _fields_ = [("cbSize", ctypes.c_ulong), ("rcMonitor", _RECT),
                ("rcWork", _RECT), ("dwFlags", ctypes.c_ulong)]


_U32 = None


def _user32():
    """user32 RIENG cua module nay: windll.user32 dung chung, win_guard da dat argtypes khac
    (wintypes.RECT...) -> goi bang struct cua minh se loi ArgumentError."""
    global _U32
    if _U32 is None:
        u = ctypes.WinDLL("user32")
        P, H = ctypes.c_void_p, ctypes.c_void_p
        u.GetForegroundWindow.argtypes, u.GetForegroundWindow.restype = [], H
        u.GetWindowThreadProcessId.argtypes = [H, ctypes.POINTER(ctypes.c_ulong)]
        u.GetWindowThreadProcessId.restype = ctypes.c_ulong
        u.GetClassNameW.argtypes = [H, ctypes.c_wchar_p, ctypes.c_int]
        u.GetWindowRect.argtypes = [H, ctypes.POINTER(_RECT)]
        u.MonitorFromWindow.argtypes, u.MonitorFromWindow.restype = [H, ctypes.c_ulong], P
        u.GetMonitorInfoW.argtypes = [P, ctypes.POINTER(_MONITORINFO)]
        _U32 = u
    return _U32


def _foreground():
    """(pid, co_phu_kin_man_hinh) cua cua so phia truoc, hoac (None, False)."""
    try:
        u32 = _user32()
        hwnd = u32.GetForegroundWindow()
        if not hwnd:
            return None, False
        pid = ctypes.c_ulong(0)
        u32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
        pid = int(pid.value) or None
    except Exception:
        return None, False
    try:
        cls = ctypes.create_unicode_buffer(128)
        u32.GetClassNameW(hwnd, cls, 128)
        if cls.value in _SHELL_CLASSES:
            return pid, False
        r = _RECT()
        if not u32.GetWindowRect(hwnd, ctypes.byref(r)):
            return pid, False
        mon = u32.MonitorFromWindow(hwnd, 2)                    # MONITOR_DEFAULTTONEAREST
        mi = _MONITORINFO()
        mi.cbSize = ctypes.sizeof(mi)
        if not mon or not u32.GetMonitorInfoW(mon, ctypes.byref(mi)):
            return pid, False
        m = mi.rcMonitor
        full = r.left <= m.left and r.top <= m.top and r.right >= m.right and r.bottom >= m.bottom
        return pid, bool(full)
    except Exception:
        return pid, False


def _job_kill_on_close(proc):
    """Gan PresentMon vao Job object: Astryx chet (ke ca bi kill) thi PresentMon chet theo."""
    try:
        k32 = ctypes.WinDLL("kernel32")                        # rieng, khong dung chung argtypes

        class IO_COUNTERS(ctypes.Structure):
            _fields_ = [(n, ctypes.c_ulonglong) for n in (
                "ReadOperationCount", "WriteOperationCount", "OtherOperationCount",
                "ReadTransferCount", "WriteTransferCount", "OtherTransferCount")]

        class BASIC(ctypes.Structure):
            _fields_ = [("PerProcessUserTimeLimit", ctypes.c_longlong),
                        ("PerJobUserTimeLimit", ctypes.c_longlong),
                        ("LimitFlags", ctypes.c_uint32),
                        ("MinimumWorkingSetSize", ctypes.c_size_t),
                        ("MaximumWorkingSetSize", ctypes.c_size_t),
                        ("ActiveProcessLimit", ctypes.c_uint32),
                        ("Affinity", ctypes.c_size_t),
                        ("PriorityClass", ctypes.c_uint32),
                        ("SchedulingClass", ctypes.c_uint32)]

        class EXT(ctypes.Structure):
            _fields_ = [("BasicLimitInformation", BASIC), ("IoInfo", IO_COUNTERS),
                        ("ProcessMemoryLimit", ctypes.c_size_t), ("JobMemoryLimit", ctypes.c_size_t),
                        ("PeakProcessMemoryUsed", ctypes.c_size_t), ("PeakJobMemoryUsed", ctypes.c_size_t)]

        k32.CreateJobObjectW.restype = ctypes.c_void_p
        k32.OpenProcess.restype = ctypes.c_void_p
        job = k32.CreateJobObjectW(None, None)
        if not job:
            return None
        info = EXT()
        info.BasicLimitInformation.LimitFlags = 0x2000          # JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        k32.SetInformationJobObject(ctypes.c_void_p(job), 9, ctypes.byref(info), ctypes.sizeof(info))
        hproc = k32.OpenProcess(0x0101, False, proc.pid)        # PROCESS_TERMINATE | PROCESS_SET_QUOTA
        if hproc:
            k32.AssignProcessToJobObject(ctypes.c_void_p(job), ctypes.c_void_p(hproc))
            k32.CloseHandle(ctypes.c_void_p(hproc))
        return job                                              # giu handle den khi app thoat
    except Exception:
        return None


class FpsMonitor:
    def __init__(self, log=_log_default):
        self.log = log
        self.proc = None
        self.thread = None
        self.job = None
        self.exe = find_exe()
        # (pid, swapchain) -> deque[(thoi diem nhan, frame_ms)]
        self.frames = collections.defaultdict(lambda: collections.deque(maxlen=2000))
        self.flock = threading.Lock()
        self.apps = {}                  # pid -> ten exe (cot Application)
        self._last_state = None
        self.error = None

    # ------------------------------------------------------------------ chay / dung
    def start(self):
        if self.proc is not None and self.proc.poll() is None:
            return True
        if not self.exe:
            self.error = "Không thấy tools\\PresentMon.exe"
            self.log("FPS: " + self.error)
            return False
        args = [self.exe, "--output_stdout", "--no_console_stats", "--stop_existing_session",
                "--session_name", SESSION, "--exclude_dropped"]
        for name in EXCLUDE:
            args += ["--exclude", name]
        try:
            self.proc = subprocess.Popen(
                args, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, stdin=subprocess.DEVNULL,
                creationflags=0x08000000 | 0x00004000,          # CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY
                bufsize=1, text=True, encoding="utf-8", errors="replace")
        except Exception as e:
            self.error = f"Không chạy được PresentMon: {e}"
            self.log("FPS: " + self.error)
            self.proc = None
            return False
        self.job = _job_kill_on_close(self.proc)
        self.error = None
        self.thread = threading.Thread(target=self._reader, args=(self.proc,), daemon=True, name="FpsReader")
        self.thread.start()
        self.log("FPS: đã bật PresentMon.")
        return True

    def stop(self):
        p, self.proc = self.proc, None
        if p is not None:
            try:
                p.terminate()
                p.wait(timeout=3)
            except Exception:
                pass
        if self.exe:
            # PresentMon bi tat ngang van de lai phien ETW -> dong phien cho sach
            try:
                subprocess.run([self.exe, "--terminate_existing_session", "--session_name", SESSION],
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, stdin=subprocess.DEVNULL,
                               creationflags=0x08000000, timeout=5)
            except Exception:
                pass
        if self.job:
            try:
                ctypes.WinDLL("kernel32").CloseHandle(ctypes.c_void_p(self.job))
            except Exception:
                pass
            self.job = None
        with self.flock:
            self.frames.clear()
            self.apps.clear()
        self._last_state = None

    # ------------------------------------------------------------------ doc CSV
    def _reader(self, proc):
        cols = None
        i_pid = i_sc = i_ft = i_t = i_app = None
        n_lines = 0
        try:
            for line in proc.stdout:
                line = line.strip()
                if not line:
                    continue
                parts = line.split(",")
                if cols is None or parts[0] == "Application":
                    if parts[0] != "Application":
                        continue
                    cols = parts

                    def col(*names):
                        for nm in names:
                            if nm in cols:
                                return cols.index(nm)
                        return None
                    i_app = col("Application")
                    i_pid = col("ProcessID")
                    i_sc = col("SwapChainAddress")
                    i_ft = col("FrameTime", "MsBetweenPresents")          # 2.x / 1.x
                    i_t = col("CPUStartTime", "TimeInSeconds")            # giay, tinh tu luc bat dau do
                    if i_pid is None or i_ft is None:
                        self.log("FPS: định dạng PresentMon lạ, bỏ qua: " + ",".join(cols[:12]))
                        return
                    self.log(f"FPS: PresentMon đang gửi số ({len(cols)} cột).")
                    continue
                if len(parts) <= max(i_pid, i_ft):
                    continue
                try:
                    pid = int(parts[i_pid])
                    ms = float(parts[i_ft])
                except ValueError:
                    continue                                           # "NA"
                if not (0.05 < ms < 1000.0):
                    continue
                try:
                    t = float(parts[i_t]) if i_t is not None else None
                except (ValueError, IndexError):
                    t = None
                sc = parts[i_sc] if i_sc is not None and i_sc < len(parts) else ""
                n_lines += 1
                with self.flock:
                    self.frames[(pid, sc)].append((time.monotonic(), t, ms))
                    if i_app is not None and pid not in self.apps:
                        self.apps[pid] = parts[i_app]
        except Exception as e:
            self.log(f"FPS: lỗi đọc PresentMon: {e}")
        finally:
            if self.proc is proc:
                self.error = "PresentMon đã dừng"
                try:
                    code = proc.poll()
                except Exception:
                    code = None
                self.log(f"FPS: PresentMon dừng bất ngờ (mã {code}, đã nhận {n_lines} khung).")

    def fps(self, need_fullscreen=True):
        pid, full = _foreground()
        now = time.monotonic()
        best = None                                                    # (so khung, tong ms)
        has_frames = False
        with self.flock:
            for (fpid, _sc), dq in list(self.frames.items()):
                while dq and now - dq[0][0] > 6.0:                     # don rac
                    dq.popleft()
                if fpid != pid or not dq or now - dq[-1][0] > STALE_S:
                    continue
                has_frames = True
                last_t = dq[-1][1]
                if last_t is not None:
                    # dung moc thoi gian cua PresentMon: ETW gui theo tung dot, gio nhan khong deu
                    recent = [ms for _a, t, ms in dq if t is not None and last_t - t < WINDOW_S]
                else:
                    recent = [ms for a, _t, ms in dq if now - a <= 2.0]
                if len(recent) >= 2 and (best is None or len(recent) > best[0]):
                    best = (len(recent), sum(recent))
            for k in [k for k, dq in self.frames.items() if not dq]:
                del self.frames[k]
            app = self.apps.get(pid, "")
        gaming = bool(best) and (full or not need_fullscreen)
        state = (pid, gaming, full, has_frames)
        if state != self._last_state:                                  # ghi log khi doi trang thai
            self._last_state = state
            if gaming:
                self.log(f"FPS: đang chơi game {app or '?'} (pid {pid}).")
            else:
                self.log(f"FPS: không tính là game · cửa sổ trước pid {pid} {app} · "
                         f"phủ kín màn: {'có' if full else 'không'} · có khung hình: {'có' if has_frames else 'không'}")
        if not gaming:
            return None
        return 1000.0 * best[0] / best[1]


# ---------------------------------------------------------------------- API dung chung
def acquire(log=_log_default):
    """Goi khi bat dau can FPS (vd LiveRunner co dong FPS)."""
    global _mon, _users
    with _lock:
        _users += 1
        if _mon is None:
            _mon = FpsMonitor(log)
        return _mon.start()


def release():
    """Goi khi khong can nua; nguoi cuoi cung tat PresentMon."""
    global _users
    with _lock:
        _users = max(0, _users - 1)
        if _users == 0 and _mon is not None:
            _mon.stop()


def shutdown():
    global _users
    with _lock:
        _users = 0
        if _mon is not None:
            _mon.stop()


def current_fps():
    """FPS game dang choi (cua so phia truoc, phu kin man), hoac None (khong chay / khong choi game)."""
    m = _mon
    if m is None or m.proc is None:
        return None
    try:
        return m.fps()
    except Exception:
        return None
