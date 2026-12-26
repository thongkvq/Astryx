"""
Astryx - Backend API & Local Asset/Preview Server for WebView2 UI.
Reuses all hardware drivers (rog_lcd, aorus_gpu, aura_mb, fan_mb, sensor_lhm,
temp_led, vga_demo, vga_hero, gpu_view, ui_extras) with shared config.json.
"""

import collections
import copy
import ctypes
import gc
import io
import json
import math
import mimetypes
import os
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, unquote, urlparse

from PIL import Image, ImageChops, ImageDraw, ImageOps

import aorus_gpu as G
import aqua_ctl
import aqua_d5next
import aqua_leakshield
import aura_mb
import ota
import ene_dram
import fan_mb
import gpu_tabs as GT
import gpu_view as GV
import rog_lcd as RL
import temp_led as TL
import turzx_screen as TS
import tray as TRAY
import ui_extras as UX
import vga_demo as VD
import vga_hero as VH
import water_cfg
import win_guard as WG
import gpu_tint as GTI
import sysinfo

APP_NAME = "Astryx"

# Phong cach giao dien (web/styles.css: html[data-skin=...]); "classic" = Sovereign cu
UI_SKINS = ("rog", "glacial", "astral", "classic")



def _vga_cfg(value, patch=None):
    """Chuan hoa cau hinh VGA va gop cac truong hop le tu patch."""
    out = {
        "led": {"enabled": False, "mode": "static", "color": "#FF0000",
                "brightness": 100, "speed": 50},
        "fan": {"enabled": False, "mode": "fixed", "fixed_pct": 40,
                "curve": [[30, 30], [50, 40], [65, 60], [80, 100]]},
    }

    def clamp(number, low):
        if type(number) is int or (type(number) is float and math.isfinite(number)):
            return int(max(low, min(number, 100)))
        return None

    for changes in (value, patch):
        if not isinstance(changes, dict):
            continue
        for group, modes, limits in (
            ("led", ("static", "off", "breathing", "rainbow"), {"brightness": 0, "speed": 0}),
            ("fan", ("fixed", "curve"), {"fixed_pct": 30}),
        ):
            fields = changes.get(group)
            if not isinstance(fields, dict):
                continue
            dst = out[group]
            if isinstance(fields.get("enabled"), bool):
                dst["enabled"] = fields["enabled"]
            if fields.get("mode") in modes:
                dst["mode"] = fields["mode"]
            for key, low in limits.items():
                parsed = clamp(fields.get(key), low)
                if parsed is not None:
                    dst[key] = parsed
            if group == "led":
                color = fields.get("color")
                if (isinstance(color, str) and len(color) == 7 and color.startswith("#")
                        and all(c in "0123456789abcdefABCDEF" for c in color[1:])):
                    dst["color"] = color.upper()
            elif isinstance(fields.get("curve"), list):
                points = {}
                for point in fields["curve"]:
                    if not isinstance(point, list) or len(point) != 2:
                        continue
                    temp, pct = clamp(point[0], 0), clamp(point[1], 30)
                    if temp is not None and pct is not None:
                        points[temp] = pct
                if len(points) >= 2:
                    dst["curve"] = [[temp, points[temp]] for temp in sorted(points)]
    return out


def _read_version():
    """So phien ban lay tu file VERSION (1 cho duy nhat; doi so o do la xong)."""
    for base in (getattr(sys, "_MEIPASS", None), os.path.dirname(os.path.abspath(__file__))):
        if base:
            try:
                with open(os.path.join(base, "VERSION"), encoding="utf-8-sig") as f:
                    return f.read().strip()
            except OSError:
                pass
    return "0.0.0"


VERSION = _read_version()
HERE = getattr(sys, "_MEIPASS", os.path.dirname(os.path.abspath(__file__)))


def _log_file_path():
    """Nhat ky ra file: canh app (logs/astryx.log) neu ghi duoc, khong thi %LOCALAPPDATA%/Astryx."""
    app_dir = os.path.dirname(os.path.abspath(sys.argv[0] if getattr(sys, "frozen", False) else __file__))
    for d in (os.path.join(app_dir, "logs"),
              os.path.join(os.environ.get("LOCALAPPDATA") or os.path.expanduser("~"), "Astryx")):
        try:
            os.makedirs(d, exist_ok=True)
            p = os.path.join(d, "astryx.log")
            with open(p, "a", encoding="utf-8"):
                pass
            return p
        except Exception:
            continue
    return None


LOG_FILE = _log_file_path()
_log_file_lock = threading.Lock()
TEMP_CACHE_TTL = 15.0        # giay: nhiet CPU/RAM cu hon muc nay coi nhu mat (quat ve muc an toan)
WEB_DIR = os.path.join(HERE, "web")
ASSET_DIR = os.path.join(HERE, "assets")


def get_system_theme():
    """Detect Windows light/dark theme via Personalize registry key."""
    if sys.platform == "win32":
        try:
            import winreg
            with winreg.OpenKey(
                winreg.HKEY_CURRENT_USER,
                r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            ) as k:
                val, _ = winreg.QueryValueEx(k, "AppsUseLightTheme")
                return "light" if int(val) == 1 else "dark"
        except Exception:
            pass
    return "dark"


def trim_memory(drop_ui_caches=False, extra_clear=None):
    """Release temporary caches, Python + .NET GC, and trim Windows Working Set."""
    if drop_ui_caches:
        try:
            UX.clear_caches()
        except Exception:
            pass
        try:
            VH.clear_caches()
        except Exception:
            pass
        if extra_clear:
            try:
                extra_clear()
            except Exception:
                pass
    try:
        gc.collect()
    except Exception:
        pass
    try:
        if "clr" in sys.modules:
            import System
            System.GC.Collect()
            System.GC.WaitForPendingFinalizers()
            System.GC.Collect()
    except Exception:
        pass
    if sys.platform == "win32":
        try:
            k = ctypes.windll.kernel32
            k.SetProcessWorkingSetSize.argtypes = [ctypes.c_void_p, ctypes.c_size_t, ctypes.c_size_t]
            k.SetProcessWorkingSetSize(k.GetCurrentProcess(), ctypes.c_size_t(-1), ctypes.c_size_t(-1))
        except Exception:
            pass


def _ensure_gpu_cfg(cfg):
    gc_cfg = cfg.setdefault("gpu", {})
    for k, v in GT.GPU_DEFAULT.items():
        gc_cfg.setdefault(k, copy.deepcopy(v))
    tc = gc_cfg.setdefault("temp_led", {})
    for k, v in TL.TEMP_LED_DEFAULT.items():
        tc.setdefault(k, copy.deepcopy(v))
    nz = len(G.RGB_UI_ZONES)
    if "rgb_zones" not in gc_cfg or len(gc_cfg["rgb_zones"]) != nz:
        gc_cfg["rgb_zones"] = [
            dict(
                mode=gc_cfg["rgb_mode"],
                colors=list(gc_cfg["rgb_colors"]),
                speed=gc_cfg["rgb_speed"],
                brightness=gc_cfg["rgb_brightness"],
                off=False,
            )
            for _ in range(nz)
        ]
    else:
        for z in gc_cfg["rgb_zones"]:
            z.setdefault("mode", gc_cfg["rgb_mode"])
            z.setdefault("colors", list(gc_cfg["rgb_colors"]))
            z.setdefault("speed", gc_cfg["rgb_speed"])
            z.setdefault("brightness", gc_cfg["rgb_brightness"])
            z.setdefault("off", False)
    gc_cfg.setdefault("rgb_sync", True)
    gc_cfg.setdefault("rgb_zone_map", [list(hw) for _, hw in G.RGB_UI_ZONES])
    if len(gc_cfg["rgb_zone_map"]) != nz:
        gc_cfg["rgb_zone_map"] = [list(hw) for _, hw in G.RGB_UI_ZONES]
    return gc_cfg


def _load_rig():
    p = os.path.join(ASSET_DIR, "rig.json")
    try:
        with open(p, "r", encoding="utf-8") as f:
            return json.load(f)
    except Exception:
        return {
            "title": "BATTLESTATION",
            "subtitle": "Custom water loop  |  QHD 280 Hz",
            "items": [
                ["CPU", "AMD Ryzen 9 9950X3D", "16C / 32T"],
                ["MAINBOARD", "ROG Crosshair X870E Glacial", "ASUS | AM5 | 5\" LCD"],
                ["GPU", "ROG Astral RTX 5080", "16 GB GDDR7 | Tản nước"],
                ["MEMORY", "Colorful 32 GB (2 x 16 GB)", "DDR5-6000"],
                ["DISPLAY", "27\" QHD 280 Hz", "2560 x 1440"],
            ],
            "badges": ["9950X3D", "32 GB DDR5-6000", "RTX 5080", "Custom loop"],
        }


def _load_board_meta():
    p = os.path.join(ASSET_DIR, "board_glacial.json")
    try:
        with open(p, "r", encoding="utf-8") as f:
            return json.load(f)
    except Exception:
        return {"quad": [[19.53, 74.0], [167.47, 74.0], [167.47, 337.0], [19.53, 337.0]], "size": [637, 707]}


def _sysinfo_cache_path():
    """Cache cau hinh may (sysinfo.json), cung thu muc config.json."""
    try:
        return os.path.join(os.path.dirname(RL.config_path()), "sysinfo.json")
    except Exception:
        base = os.environ.get("APPDATA") or os.path.expanduser("~")
        return os.path.join(base, "RogLcdStudio", "sysinfo.json")


def _load_sysinfo_cache():
    try:
        with open(_sysinfo_cache_path(), "r", encoding="utf-8") as f:
            data = json.load(f)
        if not isinstance(data, dict):
            return None
        if not any(k in data for k in ("cpu", "board", "ram", "gpu", "displays", "ts")):
            return None
        return data
    except Exception:
        return None


def _save_sysinfo_cache(info):
    if not isinstance(info, dict):
        return False
    tmp = None
    try:
        p = _sysinfo_cache_path()
        tmp = p + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(info, f, ensure_ascii=False, indent=2)
        os.replace(tmp, p)
        return True
    except Exception:
        if tmp:
            try:
                os.remove(tmp)
            except Exception:
                pass
        return False


def _fill_rig_cfg(cfg):
    val = cfg.get("rig_auto", True)
    cfg["rig_auto"] = val if isinstance(val, bool) else bool(val)
    return cfg


def _rig_summary(info):
    """Mot dong tom tat: CPU | RAM | GPU | man chinh."""
    if not isinstance(info, dict):
        return "không đọc được"
    cpu = info.get("cpu") if isinstance(info.get("cpu"), dict) else {}
    ram = info.get("ram") if isinstance(info.get("ram"), dict) else {}
    gpu = info.get("gpu") if isinstance(info.get("gpu"), dict) else {}
    cpu_s = cpu.get("name") or "?"
    ram_parts = []
    if ram.get("total_gb") is not None:
        ram_parts.append(f"{sysinfo._fmt_num(ram.get('total_gb'))} GB")
    typ, speed = ram.get("type"), ram.get("speed_mts")
    if typ and speed is not None:
        ram_parts.append(f"{typ}-{sysinfo._fmt_num(speed)}")
    elif typ:
        ram_parts.append(typ)
    elif speed is not None:
        ram_parts.append(sysinfo._fmt_num(speed))
    ram_s = " ".join(ram_parts) or "?"
    gpu_s = gpu.get("name") or "?"
    if gpu.get("vram_gb") is not None:
        gpu_s += f" {sysinfo._fmt_num(gpu.get('vram_gb'))} GB"
    displays = info.get("displays") if isinstance(info.get("displays"), list) else []
    disp = next((d for d in displays if isinstance(d, dict) and d.get("primary")), None)
    if disp is None:
        disp = next((d for d in displays if isinstance(d, dict)), None)
    if disp:
        dp = []
        if disp.get("name"):
            dp.append(str(disp.get("name")))
        if disp.get("w") and disp.get("h"):
            dp.append(f"{disp.get('w')} x {disp.get('h')}")
        if disp.get("hz"):
            dp.append(f"{sysinfo._fmt_num(disp.get('hz'))} Hz")
        disp_s = " ".join(dp) or "?"
    else:
        disp_s = "?"
    return f"{cpu_s} | {ram_s} | {gpu_s} | {disp_s}"


def _top_mem_procs(n=5):
    """Top app an RAM (gop theo ten, vd nhieu tien trinh chrome.exe). Lay tu Windows qua psutil."""
    try:
        import psutil
        agg = {}
        for p in psutil.process_iter(["name", "memory_info"]):
            try:
                nm = p.info.get("name") or "?"
                mi = p.info.get("memory_info")
                if mi:
                    agg[nm] = agg.get(nm, 0) + int(mi.rss)
            except Exception:
                continue
        top = sorted(agg.items(), key=lambda x: -x[1])[:n]
        return [{"name": k, "bytes": v} for k, v in top if k not in ("System Idle Process",)]
    except Exception:
        return []


SSD_READ_INTERVAL = 4.0     # giay: nhiet SSD len xuong cham, khong can doc moi giay
GPU_PLAIN = True            # Hien anh card nguyen ban (khong to LED, khong highlight, khong ghep man Edge View)


def _ensure_ssd_cfg(cfg):
    s = cfg.setdefault("ssd", {})
    s["alert_on"] = bool(s.get("alert_on", False))
    try:
        s["alert_c"] = max(40, min(95, int(s.get("alert_c", 70))))
    except (TypeError, ValueError):
        s["alert_c"] = 70
    s["sel"] = str(s.get("sel", "") or "")
    return s


class RamLedFollower:
    """Ghi LED RAM theo mau LED main (nhiệt / Lang kinh): hang doi 1 o, chi giu mau moi nhat.

    - Chi ghi khi mau (da luong tu 6) doi.
    - Toi da 2 lan/giay (MIN_INTERVAL 0.5 s).
    - Loi SMBus: log mot lan, khong lam chet runner/goi sample.
    """

    MIN_INTERVAL = 0.5
    QUANT = 6

    def __init__(self, write_fn, log=print, clock=None, min_interval=None):
        self.write_fn = write_fn
        self.log = log
        self._clock = clock or time.monotonic
        if min_interval is not None:
            self.MIN_INTERVAL = float(min_interval)
        self._lock = threading.Lock()
        self._wake = threading.Event()
        self._stop = threading.Event()
        self._pending = None
        self._last = None
        self._last_t = None
        self._error = False
        self._thread = None

    @classmethod
    def quantize(cls, rgb):
        vals = tuple(max(0, min(255, int(v))) for v in tuple(rgb)[:3])
        if len(vals) != 3:
            raise ValueError("RGB phải có 3 thành phần")
        return tuple((v // cls.QUANT) * cls.QUANT for v in vals)

    def submit(self, rgb):
        """Dua mau vao o cho (khong chan luong Direct cua Aura)."""
        try:
            q = self.quantize(rgb)
        except Exception:
            return
        with self._lock:
            if q == self._last:
                self._pending = None
                return
            if q == self._pending:
                return
            self._pending = q
            if self._thread is None or not self._thread.is_alive():
                self._stop.clear()
                self._thread = threading.Thread(target=self._run, daemon=True, name="RamLedFollower")
                self._thread.start()
        self._wake.set()

    def stop(self):
        self._stop.set()
        self._wake.set()
        t = self._thread
        if t is not None and t.is_alive() and t is not threading.current_thread():
            t.join(timeout=2)
        self._thread = None

    def _run(self):
        while not self._stop.is_set():
            with self._lock:
                item = self._pending
            if item is None:
                self._wake.wait(0.2)
                self._wake.clear()
                continue
            with self._lock:
                item = self._pending
                self._pending = None
            if item is None or item == self._last:
                continue
            now = self._clock()
            if self._last_t is not None:
                wait_s = self.MIN_INTERVAL - (now - self._last_t)
                if wait_s > 0:
                    with self._lock:
                        if self._pending is None:
                            self._pending = item
                    self._stop.wait(wait_s)
                    continue
            try:
                self.write_fn(item)
                self._last = item
                self._error = False
            except Exception as e:
                if not self._error:
                    self._error = True
                    try:
                        self.log(f"LED RAM theo main lỗi: {e}")
                    except Exception:
                        pass
            self._last_t = self._clock()


# ------------------------------------------------------------ Aqua stop suite --
_AQUA_PROC_NAMES = ("aquasuite.exe", "aquacomputerservice.exe",
                    "aquacomputerservicehelper.exe")
AQUA_PROC_NAMES = _AQUA_PROC_NAMES
AQUA_SUITE_PROC = "aquasuite.exe"
AQUA_SERVICE_PROC = "aquacomputerservice.exe"
AQUA_SERVICE_HELPER_PROC = "aquacomputerservicehelper.exe"
AQUA_SERVICE_NAME = "Aqua Computer Service"
AQUA_CLOSE_TIMEOUT = 5.0
AQUA_SERVICE_TIMEOUT = 15.0
AQUA_POLL_INTERVAL = 0.1

SC_MANAGER_CONNECT = 0x0001
SERVICE_QUERY_STATUS = 0x0004
SERVICE_STOP = 0x0020
SERVICE_CONTROL_STOP = 0x00000001
SERVICE_STOPPED = 0x00000001
ERROR_SERVICE_DOES_NOT_EXIST = 1060
ERROR_SERVICE_CANNOT_ACCEPT_CTRL = 1061
ERROR_SERVICE_NOT_ACTIVE = 1062
WM_CLOSE = 0x0010


class _SERVICE_STATUS(ctypes.Structure):
    _fields_ = [
        ("dwServiceType", ctypes.c_uint32),
        ("dwCurrentState", ctypes.c_uint32),
        ("dwControlsAccepted", ctypes.c_uint32),
        ("dwWin32ExitCode", ctypes.c_uint32),
        ("dwServiceSpecificExitCode", ctypes.c_uint32),
        ("dwCheckPoint", ctypes.c_uint32),
        ("dwWaitHint", ctypes.c_uint32),
    ]


def _aqua_proc_name_matches(name, names=AQUA_PROC_NAMES):
    """So khop ten tien trinh chinh xac, khong phan biet hoa thuong (khong so chuoi con)."""
    try:
        return str(name or "").lower() in tuple(names)
    except Exception:
        return False


def _aqua_proc_pids(name):
    """Tap PID cua tien trinh co ten trung khop chinh xac."""
    import psutil

    want = str(name or "").lower()
    pids = set()
    for p in psutil.process_iter(["name"]):
        try:
            pname = str((p.info or {}).get("name") or "").lower()
        except Exception:
            continue
        if pname == want:
            pids.add(p.pid)
    return pids


class _WinAquaOps:
    """Primitive dieu khien aquasuite tren Windows (ctypes Win32 + psutil)."""

    def _require_windows(self):
        if sys.platform != "win32":
            raise RuntimeError("Chức năng tắt aquasuite chỉ hỗ trợ trên Windows.")

    def process_running(self, name):
        self._require_windows()
        return bool(_aqua_proc_pids(name))

    def request_close(self, name=AQUA_SUITE_PROC):
        """Gui WM_CLOSE toi cac cua so cap cao nhat cua tien trinh."""
        self._require_windows()
        from ctypes import wintypes

        pids = _aqua_proc_pids(name)
        if not pids:
            return 0
        user32 = ctypes.WinDLL("user32", use_last_error=True)
        enum_proc = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
        user32.EnumWindows.argtypes = [enum_proc, wintypes.LPARAM]
        user32.EnumWindows.restype = wintypes.BOOL
        user32.GetWindowThreadProcessId.argtypes = [
            wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
        user32.GetWindowThreadProcessId.restype = wintypes.DWORD
        user32.PostMessageW.argtypes = [
            wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
        user32.PostMessageW.restype = wintypes.BOOL
        sent = [0]

        def _cb(hwnd, _lparam):
            try:
                pid = wintypes.DWORD(0)
                user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
                if pid.value in pids:
                    user32.PostMessageW(hwnd, WM_CLOSE, 0, 0)
                    sent[0] += 1
            except Exception:
                pass
            return True

        user32.EnumWindows(enum_proc(_cb), 0)
        return sent[0]

    def kill_processes(self, name):
        """Ket thuc (terminate) moi tien trinh trung khop chinh xac; cho toi da 2s/process."""
        self._require_windows()
        import psutil

        want = str(name or "").lower()
        procs = []
        for p in psutil.process_iter(["name"]):
            try:
                pname = str((p.info or {}).get("name") or "").lower()
            except Exception:
                continue
            if pname != want:
                continue
            try:
                p.terminate()
                procs.append(p)
            except psutil.NoSuchProcess:
                continue
            except psutil.AccessDenied as e:
                raise RuntimeError(f"Không có quyền kết thúc {name}: {e}")
        for p in procs:
            try:
                p.wait(timeout=2.0)
            except Exception:
                pass
        return len(procs)

    def query_service(self, name=AQUA_SERVICE_NAME):
        """Tra 'missing' / 'stopped' / 'running'."""
        self._require_windows()
        advapi32 = ctypes.WinDLL("advapi32", use_last_error=True)
        advapi32.OpenSCManagerW.argtypes = [
            ctypes.c_wchar_p, ctypes.c_wchar_p, ctypes.c_uint32]
        advapi32.OpenSCManagerW.restype = ctypes.c_void_p
        advapi32.OpenServiceW.argtypes = [
            ctypes.c_void_p, ctypes.c_wchar_p, ctypes.c_uint32]
        advapi32.OpenServiceW.restype = ctypes.c_void_p
        advapi32.QueryServiceStatus.argtypes = [
            ctypes.c_void_p, ctypes.POINTER(_SERVICE_STATUS)]
        advapi32.QueryServiceStatus.restype = ctypes.c_int
        advapi32.CloseServiceHandle.argtypes = [ctypes.c_void_p]
        advapi32.CloseServiceHandle.restype = ctypes.c_int

        hscm = advapi32.OpenSCManagerW(None, None, SC_MANAGER_CONNECT)
        if not hscm:
            err = ctypes.get_last_error()
            raise RuntimeError(f"Không mở được SCM (mã {err}).")
        try:
            hsvc = advapi32.OpenServiceW(
                hscm, name, SERVICE_STOP | SERVICE_QUERY_STATUS)
            if not hsvc:
                err = ctypes.get_last_error()
                if err == ERROR_SERVICE_DOES_NOT_EXIST:
                    return "missing"
                raise RuntimeError(f"Không mở được dịch vụ (mã {err}).")
            try:
                status = _SERVICE_STATUS()
                if not advapi32.QueryServiceStatus(hsvc, ctypes.byref(status)):
                    err = ctypes.get_last_error()
                    raise RuntimeError(f"Không đọc được trạng thái dịch vụ (mã {err}).")
                if status.dwCurrentState == SERVICE_STOPPED:
                    return "stopped"
                return "running"
            finally:
                advapi32.CloseServiceHandle(hsvc)
        finally:
            advapi32.CloseServiceHandle(hscm)

    def stop_service(self, name=AQUA_SERVICE_NAME):
        """Gui SERVICE_CONTROL_STOP; khong bao gio kill tien trinh dich vu."""
        self._require_windows()
        advapi32 = ctypes.WinDLL("advapi32", use_last_error=True)
        advapi32.OpenSCManagerW.argtypes = [
            ctypes.c_wchar_p, ctypes.c_wchar_p, ctypes.c_uint32]
        advapi32.OpenSCManagerW.restype = ctypes.c_void_p
        advapi32.OpenServiceW.argtypes = [
            ctypes.c_void_p, ctypes.c_wchar_p, ctypes.c_uint32]
        advapi32.OpenServiceW.restype = ctypes.c_void_p
        advapi32.ControlService.argtypes = [
            ctypes.c_void_p, ctypes.c_uint32, ctypes.POINTER(_SERVICE_STATUS)]
        advapi32.ControlService.restype = ctypes.c_int
        advapi32.CloseServiceHandle.argtypes = [ctypes.c_void_p]
        advapi32.CloseServiceHandle.restype = ctypes.c_int

        hscm = advapi32.OpenSCManagerW(None, None, SC_MANAGER_CONNECT)
        if not hscm:
            err = ctypes.get_last_error()
            raise RuntimeError(f"Không mở được SCM (mã {err}).")
        try:
            hsvc = advapi32.OpenServiceW(
                hscm, name, SERVICE_STOP | SERVICE_QUERY_STATUS)
            if not hsvc:
                err = ctypes.get_last_error()
                if err == ERROR_SERVICE_DOES_NOT_EXIST:
                    return "missing"
                raise RuntimeError(f"Không mở được dịch vụ (mã {err}).")
            try:
                status = _SERVICE_STATUS()
                if not advapi32.ControlService(
                        hsvc, SERVICE_CONTROL_STOP, ctypes.byref(status)):
                    err = ctypes.get_last_error()
                    if err in (ERROR_SERVICE_NOT_ACTIVE,
                               ERROR_SERVICE_CANNOT_ACCEPT_CTRL):
                        return "stopped"
                    raise RuntimeError(f"Không gửi được lệnh dừng dịch vụ (mã {err}).")
                return "stop_requested"
            finally:
                advapi32.CloseServiceHandle(hsvc)
        finally:
            advapi32.CloseServiceHandle(hscm)

    def sleep(self, seconds):
        time.sleep(seconds)


def _aqua_stop_fail(error):
    return {"ok": False, "running": True, "error": error}


def aqua_stop_suite_run(ops):
    """Trinh tu (a) dong aquasuite.exe -> (b) dung dich vu -> (c) ket thuc helper.

    Nhan ops voi cac primitive: process_running, request_close, kill_processes,
    query_service, stop_service, sleep. Luon tra dict JSON-safe, khong raise.
    """
    try:
        # (a) aquasuite.exe: WM_CLOSE truoc, cho 5s, sau do moi terminate.
        if ops.process_running(AQUA_SUITE_PROC):
            try:
                ops.request_close(AQUA_SUITE_PROC)
            except Exception as e:
                return _aqua_stop_fail(f"Không gửi được lệnh đóng aquasuite.exe: {e}")
            steps = int(round(AQUA_CLOSE_TIMEOUT / AQUA_POLL_INTERVAL))
            while ops.process_running(AQUA_SUITE_PROC) and steps > 0:
                ops.sleep(AQUA_POLL_INTERVAL)
                steps -= 1
            if ops.process_running(AQUA_SUITE_PROC):
                try:
                    ops.kill_processes(AQUA_SUITE_PROC)
                except Exception as e:
                    return _aqua_stop_fail(f"Không kết thúc được aquasuite.exe: {e}")
                if ops.process_running(AQUA_SUITE_PROC):
                    return _aqua_stop_fail(
                        "aquasuite.exe vẫn còn chạy sau khi kết thúc.")

        # (b) Dung dich vu qua SCM, chi ControlService, khong kill tien trinh.
        try:
            state = ops.query_service(AQUA_SERVICE_NAME)
        except Exception as e:
            return _aqua_stop_fail(
                f"Không kiểm tra được dịch vụ Aqua Computer Service: {e}")
        if state not in ("missing", "stopped"):
            try:
                ops.stop_service(AQUA_SERVICE_NAME)
            except Exception as e:
                return _aqua_stop_fail(
                    f"Không dừng được dịch vụ Aqua Computer Service: {e}")
            try:
                state = ops.query_service(AQUA_SERVICE_NAME)
                steps = int(round(AQUA_SERVICE_TIMEOUT / AQUA_POLL_INTERVAL))
                while state not in ("missing", "stopped") and steps > 0:
                    ops.sleep(AQUA_POLL_INTERVAL)
                    steps -= 1
                    state = ops.query_service(AQUA_SERVICE_NAME)
            except Exception as e:
                return _aqua_stop_fail(
                    f"Không kiểm tra được trạng thái dịch vụ Aqua Computer Service: {e}")
            if state not in ("missing", "stopped"):
                return _aqua_stop_fail(
                    "Không dừng được dịch vụ Aqua Computer Service sau 15 giây.")

        # (c) Helper phien user: ket thuc neu con chay.
        if ops.process_running(AQUA_SERVICE_HELPER_PROC):
            try:
                ops.kill_processes(AQUA_SERVICE_HELPER_PROC)
            except Exception as e:
                return _aqua_stop_fail(
                    f"Không kết thúc được AquaComputerServiceHelper.exe: {e}")
            if ops.process_running(AQUA_SERVICE_HELPER_PROC):
                return _aqua_stop_fail(
                    "AquaComputerServiceHelper.exe vẫn còn chạy sau khi kết thúc.")

        return {"ok": True, "running": False}
    except Exception as e:
        return _aqua_stop_fail(f"Không tắt được aquasuite: {e}")


class AstryxController:
    """Central hardware orchestrator + preview renderer for Astryx."""

    def __init__(self):
        self.cfg = RL.load_config()
        self.cfg["vga"] = _vga_cfg(self.cfg.get("vga"))
        self.cfg.setdefault("ui_theme", "system")
        if self.cfg.get("ui_skin") not in UI_SKINS:
            self.cfg["ui_skin"] = "rog"
        _fill_rig_cfg(self.cfg)
        aura_mb.fill_cfg(self.cfg)
        fan_mb.fill_cfg(self.cfg)
        ene_dram.fill_cfg(self.cfg)
        _ensure_gpu_cfg(self.cfg)
        _ensure_ssd_cfg(self.cfg)
        water_cfg.fill_cfg(self.cfg)
        TS.fill_cfg(self.cfg)
        ota.fill_cfg(self.cfg)
        # Bản "đã áp dụng": phần cứng + file cấu hình chỉ theo bản này.
        # self.cfg là bản nháp UI đang chỉnh — chỉ đẩy sang khi bấm Áp dụng.
        self.applied = copy.deepcopy(self.cfg)
        manual_rig = _load_rig()
        self._rig_manual = copy.deepcopy(manual_rig)
        self.rig = manual_rig
        if self.cfg.get("rig_auto", True):
            cached = _load_sysinfo_cache()
            if cached is not None:
                try:
                    self.rig = sysinfo.build_rig(self._rig_manual, cached)
                except Exception:
                    self.rig = manual_rig
        self._ssd_watch = False          # UI dang mo tab SSD
        self._ssd_alerted = {}           # id -> True khi da bao nong (bao lai sau khi nguoi xuong)
        self._ssd_on = None
        self.on_notify_cb = None
        self._ui_view = ("home", "")     # trang UI dang mo (view, sub) - de biet co can doc SMBus khong
        self._ram_on = None
        self._ram_procs = []
        self._ram_procs_ts = 0.0
        self.board_meta = _load_board_meta()

        self._lock = threading.RLock()
        self._render_lock = threading.RLock()
        self._led_op_lock = threading.RLock()     # khoa thao tac LED main (ap dung / nhay thu / do lai)
        self._identify_lock = threading.Lock()    # dang nhay thu: tu choi luot moi, khong xep hang
        self._dl_warned = False                   # da log canh bao Windows Dynamic Lighting
        self._logs = collections.deque(maxlen=160)
        self._t0 = time.monotonic()
        self._hidden = False
        self._quitting = False

        # Live telemetry state
        self._mb_rows = []
        self._cpu_temp = None
        self._ram_temp = None
        self._temp_ts = 0.0          # luc cap nhat nhiet CPU/RAM gan nhat (cache het han sau TEMP_CACHE_TTL)
        self._cpu_clock = None
        self._cpu_clock_ts = 0.0
        self._cpu_power = None
        self._cpu_power_ts = 0.0
        self._gpu_sample = {}
        self._fan_snap = []
        self._fan_temps = {}
        self._fan_targets = {}
        self._water_lock = threading.RLock()
        self._water_hist = collections.deque(maxlen=600)   # 10 phut, 1 mau/giay
        self._water_alarm = None
        self._mb_temp_sample = None
        self._vga_temp_sample = None
        self._upload_progress = {"target": "", "pct": 0.0, "active": False, "msg": ""}
        self._vga_lcd_on = True

        # UI preview draft state (Main LCD preview-only until confirmed)
        self._mb_draft = {
            "mode": int(self.cfg.get("mode", RL.MODE_HWMON)),
            "mode_index": int(self.cfg.get("mode_index", 0)),
            "theme": int(self.cfg.get("live", {}).get("theme", 0)),
            "image_path": self.cfg.get("image", {}).get("path", ""),
            "image_fit": self.cfg.get("image", {}).get("fit", "cover"),
            "image_rotate": int(self.cfg.get("image", {}).get("rotate", 0)),
        }
        self._vga_draft_override = None

        # Image caches (purged on tray hide)
        self._thumb_cache = {}
        self._gif_cache = {}
        self._faith_cache = {}
        self._viewset = None
        self._side_base_rgba = None

        # Shared sensor hub (lazy)
        self._sensor_hub = None
        self._sensor_hub_lock = threading.Lock()
        self._idle_sensor_stop = threading.Event()
        self._idle_sensor_thread = None

        # Hardware devices & runners
        self.lcd_dev = RL.LcdDevice(log=self._log)
        self.live_runner = RL.LiveRunner(self.lcd_dev, self.cfg, log=self._log)
        self.live_runner.on_update = self._on_mb_live_update
        self.slideshow = RL.SlideshowRunner(self.lcd_dev, log=self._log)

        self.aura = aura_mb.AuraMainboard(log=self._log)
        self.ram_led = ene_dram.EneDram(log=self._log)
        self.ram_follower = RamLedFollower(self._ram_follow_write, log=self._log)
        self.mb_temp = aura_mb.MbTempRunner(
            self.aura,
            lambda: aura_mb.fill_cfg(self.applied),
            self._read_led_temp,
            log=self._log,
            on_sample=self._on_mb_temp_sample,
            water_alarm=self._led_water_alarm,
        )

        self.fan_ctrl = fan_mb.FanController(log=self._log)
        self.fan_runner = fan_mb.FanRunner(
            self.fan_ctrl,
            lambda: fan_mb.fill_cfg(self.applied),
            self._read_fan_temps,
            log=self._log,
            on_sample=self._on_fan_sample,
            water_alarm=self._water_temp_alarm,
        )

        self.gpu = G.AorusGpu(log=self._log)
        self.gpu_feed = G.GpuFeedRunner(self.gpu, log=self._log, on_sample=self._on_gpu_sample, push=True)
        self.gpu_sampler = G.GpuFeedRunner(self.gpu, log=self._log, on_sample=self._on_gpu_sample, push=False)
        self.gpu_temp_led = TL.TempLedRunner(
            self.gpu,
            lambda: _ensure_gpu_cfg(self.applied)["temp_led"],
            lambda: GT.base_per_hw_from(_ensure_gpu_cfg(self.applied)),
            lambda: TL.temp_targets(_ensure_gpu_cfg(self.applied)),
            log=self._log,
            on_sample=self._on_vga_temp_sample,
            read_sensor=self._read_sensor_float,
        )
        self.gpu_temp_led.ensure = self._ensure_gpu

        # Màn TURZX 5.2" (thay cho màn/LED card AORUS). Feed nguồn dữ liệu dùng chung.
        self._turzx_feed = None
        self.turzx_runner = TS.TurzxRunner(self, log=self._log)

        # Aqua Computer (D5 NEXT + LEAKSHIELD): manager chi tao khi tab Aqua goi
        self._aqua_mgr_inst = None
        self._aqua_proc_lock = threading.Lock()
        self._aqua_proc_ts = 0.0
        self._aqua_proc_val = False
        self._aqua_proc_busy = False

        # Window / Tray hooks populated by astryx.py
        self.window = None
        self.on_show_cb = None
        self.on_hide_cb = None
        self.on_quit_cb = None
        self.on_tray_refresh_cb = None

        # Cap nhat OTA qua GitHub Releases
        self._ota_stop = threading.Event()
        self.updater = ota.Updater(
            VERSION,
            self.cfg,
            save_cfg=self._save_cfg,
            log=self._log,
            notify=self._ota_notify,
            quit_cb=lambda: (self.on_quit_cb() if self.on_quit_cb else None),
        )

        self._boot_timers = []
        self._start_rig_detect()

    # ------------------------------------------------------------ rig auto --
    def _start_rig_detect(self):
        if not self.cfg.get("rig_auto", True):
            return
        threading.Thread(target=self._rig_detect_worker, daemon=True, name="RigDetect").start()

    def _rig_detect_worker(self):
        try:
            info = sysinfo.detect()
        except Exception as e:
            self._log(f"Tự nhận cấu hình máy lỗi: {e}")
            return
        if not isinstance(info, dict):
            return
        try:
            _save_sysinfo_cache(info)
        except Exception:
            pass
        try:
            rig = sysinfo.build_rig(self._rig_manual, info)
            with self._lock:
                if not self._quitting and self.cfg.get("rig_auto", True):
                    self.rig = rig
        except Exception as e:
            self._log(f"Gộp cấu hình máy vào rig lỗi: {e}")
        try:
            self._log("Cấu hình máy: " + _rig_summary(info))
        except Exception:
            pass

    # ------------------------------------------------------------ logging --
    def _log(self, msg):
        ts = time.strftime("%H:%M:%S")
        line = f"[{ts}] {msg}"
        with self._lock:
            self._logs.append(line)
        if LOG_FILE:
            try:
                with _log_file_lock:
                    if os.path.getsize(LOG_FILE) > 1_000_000:        # giu file nho: cat con nua sau
                        with open(LOG_FILE, "r", encoding="utf-8", errors="replace") as f:
                            tail = f.read()[-400_000:]
                        with open(LOG_FILE, "w", encoding="utf-8") as f:
                            f.write(tail)
                    with open(LOG_FILE, "a", encoding="utf-8") as f:
                        f.write(time.strftime("%Y-%m-%d ") + line + "\n")
            except Exception:
                pass

    def get_logs(self):
        with self._lock:
            return list(self._logs)

    GPU_LED_KEYS = ("rgb_", "temp_led")

    def _commit(self, what):
        """Chép phần nháp `what` (mb_led | mb_fan | gpu_led | gpu_lcd) sang bản đã áp dụng."""
        with self._lock:
            if what in ("mb_led", "mb_fan", "ssd", "ram_led", "turzx", "water"):
                self.applied[what] = copy.deepcopy(self.cfg.get(what, {}))
                return
            src = _ensure_gpu_cfg(self.cfg)
            dst = self.applied.setdefault("gpu", {})
            is_led = lambda k: k.startswith(self.GPU_LED_KEYS)
            for k, v in src.items():
                if is_led(k) == (what == "gpu_led"):
                    dst[k] = copy.deepcopy(v)

    def _persisted_cfg(self):
        out = copy.deepcopy(self.cfg)
        for k in ("mb_led", "mb_fan", "ram_led", "gpu", "ssd", "turzx", "water"):
            if k in self.applied:
                out[k] = copy.deepcopy(self.applied[k])
        return out

    def _save_cfg(self):
        with self._lock:
            try:
                RL.save_config(self._persisted_cfg())
            except Exception as e:
                self._log(f"Lưu cấu hình lỗi: {e}")

    # ------------------------------------------------------------ sensors --
    def _get_hub(self):
        with self._sensor_hub_lock:
            if self._sensor_hub is None:
                lv = self.cfg.get("live", {})
                self._sensor_hub = RL.SensorHub(
                    lv.get("source", "lhm"),
                    lv.get("cpu_interval", 1.0),
                    lv.get("ram_interval", 10.0),
                    self._log,
                    water_source=lambda: (((self.applied.get("water") or {}).get("source")) or "auto"),
                )
                _hub, _orig_read = self._sensor_hub, self._sensor_hub.read

                def _read_and_absorb():
                    data = _orig_read()
                    for absorb in (self._absorb_clock, self._absorb_power):
                        try:
                            absorb(data)
                        except Exception:
                            pass
                    return data
                _hub.read = _read_and_absorb
            return self._sensor_hub

    def _absorb_clock(self, data):
        """v2.3.2: xung nhịp CPU (MHz, trung bình các nhân) từ dữ liệu cảm biến."""
        try:
            v = None
            for k in ("[Tự đọc] CPU / Clock", "CPU / Clock", "[Cơ bản] CPU / Clock"):
                if k in data:
                    v = data[k][0]
                    break
            if v is None:
                for k, val in data.items():
                    if k.startswith("[HWiNFO]") and "Core Clocks (avg)" in k:
                        v = val[0]
                        break
            if v is not None and float(v) > 100:
                self._cpu_clock = float(v)
                self._cpu_clock_ts = time.monotonic()
        except Exception:
            pass

    def _absorb_power(self, data):
        """Cong suat CPU (W) tu du lieu cam bien; bo khoa de trung."""
        try:
            clean = {}
            for k, raw in data.items():
                prefix, sensor, label = TS._hub_parts(k)
                if ("gpu" in sensor or "gpu" in label
                        or "d5" in prefix.lower() or "d5" in sensor
                        or "bơm" in label or "pump" in label
                        or any(x in label for x in ("core ", "soc", "ppt", "limit", "accumulated"))):
                    continue
                clean[k] = raw
            found = TS._find_hub(
                clean,
                ("package power", "cpu package power",
                 "mức tiêu thụ toàn bộ nguồn của cpu", "cpu power"),
                sensor_pats=("cpu",),
            )
            v = TS._hub_num(found[0]) if found else None
            if v is None or not math.isfinite(v) or v <= 0 or v > 1000:
                return
            self._cpu_power = float(v)
            self._cpu_power_ts = time.monotonic()
        except Exception:
            pass

    def _reset_hub(self):
        with self._sensor_hub_lock:
            self._sensor_hub = None

    def _read_sensor_float(self, key):
        try:
            data = self._get_hub().read()
            val = data.get(key)
            if val is not None:
                return float(val[0])
        except Exception:
            pass
        return None

    def _set_temps(self, cpu=None, ram=None):
        if cpu is not None:
            self._cpu_temp = float(cpu)
        if ram is not None:
            self._ram_temp = float(ram)
        if cpu is not None or ram is not None:
            self._temp_ts = time.monotonic()

    def _temps_fresh(self):
        return (time.monotonic() - self._temp_ts) < TEMP_CACHE_TTL

    def _led_water_temp(self):
        """Nhiet nuoc moi nhat cho LED (<= 10 s, hop le), nguoc lai None."""
        try:
            with self._water_lock:
                last = self._water_hist[-1] if self._water_hist else None
            hist = [last] if last is not None else []
            return aura_mb.fresh_water_temp(hist)
        except Exception:
            return None

    def _led_water_alarm(self):
        """Co canh bao nuoc dang hieu luc khong (dung cho nhay do LED)."""
        return bool(self._water_alarm)

    def _read_led_temp(self, source=None):
        """Chon ham doc nhiet theo nguon LED main: cpu | gpu | water | max."""
        if source is None:
            try:
                with self._lock:
                    source = (aura_mb.fill_cfg(self.applied).get("temp") or {}).get("source") \
                        or "cpu"
            except Exception:
                source = "cpu"
        src = str(source or "cpu").strip().lower()
        if src == "water":
            return self._led_water_temp()
        if src == "gpu":
            with self._lock:
                gs = dict(self._gpu_sample or {})
            t = gs.get("temp")
            return float(t) if t is not None else None
        if src == "max":
            vals = []
            try:
                c = self._read_cpu_temp()
                if c is not None:
                    vals.append(float(c))
            except Exception:
                pass
            with self._lock:
                gs = dict(self._gpu_sample or {})
            g = gs.get("temp")
            if g is not None:
                vals.append(float(g))
            return max(vals) if vals else None
        return self._read_cpu_temp()

    def _read_cpu_temp(self):
        """Nhiet CPU that (doc thang hub; chi dung cache neu hub loi va cache con moi)."""
        v = self._read_sensor_float(RL.VIRTUAL_CPU)
        if v is not None:
            self._set_temps(cpu=v)
            return v
        if self._cpu_temp is not None and self._temps_fresh():
            return float(self._cpu_temp)
        return None

    def _read_fan_temps(self):
        out = {}
        data = {}
        try:
            data = self._get_hub().read()
            if RL.VIRTUAL_CPU in data:
                out["cpu"] = float(data[RL.VIRTUAL_CPU][0])
            if RL.VIRTUAL_RAM in data:
                out["ram"] = float(data[RL.VIRTUAL_RAM][0])
            if RL.VIRTUAL_WATER in data and data[RL.VIRTUAL_WATER][0] is not None:
                out["water"] = float(data[RL.VIRTUAL_WATER][0])
            self._set_temps(out.get("cpu"), out.get("ram"))
        except Exception:
            pass
        if data:
            self._update_water(data)
        fresh = self._temps_fresh()          # cache cu (>TTL) khong dung cho quat
        if "cpu" not in out and self._cpu_temp is not None and fresh:
            out["cpu"] = float(self._cpu_temp)
        if "ram" not in out and self._ram_temp is not None and fresh:
            out["ram"] = float(self._ram_temp)
        if self._gpu_sample and self._gpu_sample.get("temp") is not None:
            out["gpu"] = float(self._gpu_sample["temp"])
        try:
            r = self._ssd_reader()
            if r is not None and r.storage_ts and time.monotonic() - r.storage_ts < 20:
                ts = [d["temp"] for d in r.storage if d.get("temp") is not None]
                if ts:
                    out["ssd"] = max(ts)
        except Exception:
            pass
        return out

    # ------------------------------------------------------------ water cooling --
    def _water_tel(self):
        """Nhe cho trang chu: nhiet nuoc moi nhat (<= 10 s), ap suat LEAKSHIELD, loai canh bao."""
        temp = None
        with self._water_lock:
            last = self._water_hist[-1] if self._water_hist else None
            alarm = self._water_alarm
        if last is not None and time.time() - float(last[0]) <= 10.0:
            temp = last[1]
        try:
            snap = aqua_leakshield.shared(self._log).snapshot()
        except Exception:
            snap = {}
        connected = bool(snap.get("connected"))
        return {
            "temp": temp,
            "pressure_mbar": snap.get("pressure_mbar") if connected else None,
            "leak_connected": connected,
            "alarm": alarm.get("type") if isinstance(alarm, dict) else None,
        }

    def _update_water(self, hub_data=None):
        """Cap nhat lich su + canh bao nuoc lam mat tu du lieu hub (an toan, khong nem loi)."""
        try:
            if hub_data is None:
                hub_data = self._get_hub().read() or {}
            v = None
            raw = hub_data.get(RL.VIRTUAL_WATER) if isinstance(hub_data, dict) else None
            if isinstance(raw, (tuple, list)):
                raw = raw[0] if raw else None
            if raw is None and isinstance(hub_data, dict):
                # Hub khong co khoa ao: tinh truc tiep theo nguon da ap dung.
                with self._lock:
                    src = str((water_cfg.fill_cfg(self.applied)).get("source") or "auto")
                try:
                    wkey = RL.find_water_key(hub_data, src)
                except Exception:
                    wkey = None
                if wkey:
                    raw = hub_data.get(wkey)
                    if isinstance(raw, (tuple, list)):
                        raw = raw[0] if raw else None
            if raw is not None:
                try:
                    v = float(raw)
                except (TypeError, ValueError):
                    v = None
            try:
                snap = aqua_leakshield.shared(self._log).start().snapshot()
            except Exception:
                snap = {}
            try:
                aqua_d5next.shared(self._log).start()
            except Exception:
                pass
            with self._lock:
                w = copy.deepcopy(water_cfg.fill_cfg(self.applied))
            alarm = water_cfg.evaluate_alarm(v, snap.get("pressure_mbar"), w)
            now = time.time()
            with self._water_lock:
                if v is not None and math.isfinite(v):
                    last = self._water_hist[-1] if self._water_hist else None
                    if last is None or (now - float(last[0])) >= 1.0:
                        self._water_hist.append([round(now, 3), round(v, 2)])
                while self._water_hist and now - float(self._water_hist[0][0]) > 600.0:
                    self._water_hist.popleft()
                prev = self._water_alarm
                prev_type = prev.get("type") if isinstance(prev, dict) else None
                new_type = alarm.get("type") if isinstance(alarm, dict) else None
                self._water_alarm = alarm
            if new_type != prev_type:
                if alarm:
                    self._log(alarm.get("message") or f"Cảnh báo nước làm mát ({new_type}).")
                elif prev_type:
                    self._log("Nước làm mát: đã hết cảnh báo.")
        except Exception:
            pass
        return self._water_alarm

    def _water_temp_alarm(self):
        a = self._water_alarm
        return isinstance(a, dict) and a.get("type") == "temp"

    @staticmethod
    def _water_temp_sources(data):
        out = []
        if not isinstance(data, dict):
            return out
        for k, raw in data.items():
            if k == RL.VIRTUAL_WATER or not isinstance(raw, (tuple, list)) or len(raw) < 2:
                continue
            v, u = raw[0], raw[1]
            if v is None:
                continue
            try:
                fv = float(v)
            except (TypeError, ValueError):
                continue
            if not math.isfinite(fv):
                continue
            try:
                if RL.norm_unit(u, k) != "°C":
                    continue
            except Exception:
                continue
            label = str(k)
            if label.startswith("[") and "]" in label:
                label = label.split("]", 1)[1].strip() or label
            out.append({"key": str(k), "label": label, "value": round(fv, 2)})
        out.sort(key=lambda s: (
            0 if "t_sensor" in s["key"].lower() else 1,
            0 if "hwinfo" in s["key"].lower() else 1,
            s["key"].lower(),
        ))
        return out

    def water_info(self):
        """Thong tin nuoc lam mat: nhiet T_Sensor, LEAKSHIELD, canh bao, lich su 10 phut."""
        try:
            data = self._get_hub().read() or {}
            self._update_water(data)
            with self._lock:
                w = copy.deepcopy(water_cfg.fill_cfg(self.applied))
            source = str(w.get("source") or "auto")
            key = RL.find_water_key(data, source)
            temp = None
            raw = data.get(key) if key else None
            if isinstance(raw, (tuple, list)) and raw and raw[0] is not None:
                try:
                    temp = float(raw[0])
                except (TypeError, ValueError):
                    temp = None
            if temp is None:
                raw = data.get(RL.VIRTUAL_WATER)
                if isinstance(raw, (tuple, list)) and raw and raw[0] is not None:
                    try:
                        temp = float(raw[0])
                    except (TypeError, ValueError):
                        temp = None
            try:
                leak = aqua_leakshield.shared(self._log).start().snapshot()
            except Exception:
                leak = aqua_leakshield.empty_snapshot(False)
            try:
                aqua_d5next.shared(self._log).start()
            except Exception:
                pass
            with self._water_lock:
                hist = [[float(a), float(b)] for a, b in self._water_hist]
                alarm = copy.deepcopy(self._water_alarm)
            hwinfo = any(isinstance(k, str) and k.startswith("[HWiNFO") for k in data)
            return {
                "ok": True,
                "temp": round(temp, 2) if temp is not None else None,
                "temp_key": key,
                "source": source,
                "hwinfo": bool(hwinfo),
                "temp_sources": self._water_temp_sources(data),
                "leakshield": leak,
                "alarm": alarm,
                "history": hist,
            }
        except Exception as e:
            return {
                "ok": False,
                "error": str(e),
                "temp": None,
                "temp_key": None,
                "source": "auto",
                "hwinfo": False,
                "temp_sources": [],
                "leakshield": aqua_leakshield.empty_snapshot(False),
                "alarm": None,
                "history": [],
            }

    def water_save(self, patch, apply_now=False):
        """Sua nhap cfg['water']; ap dung bang dock 'Áp dụng' (commit như ram_led).
        apply_now: ap dung ngay, chi cac khoa trong patch (tab Aqua khong co dock)."""
        try:
            with self._lock:
                w = water_cfg.fill_cfg(self.cfg)
                if isinstance(patch, dict):
                    for k in ("source", "alarm_temp", "alarm_pressure_mbar"):
                        if k in patch:
                            w[k] = patch[k]
                w = water_cfg.fill_cfg(self.cfg)
                if apply_now and isinstance(patch, dict):
                    aw = water_cfg.fill_cfg(self.applied)
                    for k in ("source", "alarm_temp", "alarm_pressure_mbar"):
                        if k in patch:
                            aw[k] = copy.deepcopy(w[k])
            self._save_cfg()
            return {"ok": True, "water": copy.deepcopy(w)}
        except Exception as e:
            return {"ok": False, "error": str(e), "water": copy.deepcopy(self.cfg.get("water") or {})}

    def water_default_curve(self):
        return water_cfg.default_curve()

    # ------------------------------------------------------------ Aqua Computer --
    AQUA_PROC_NAMES = _AQUA_PROC_NAMES

    def _get_aqua_mgr(self):
        mgr = self._aqua_mgr_inst
        if mgr is None:
            with self._lock:
                mgr = self._aqua_mgr_inst
                if mgr is None:
                    mgr = aqua_ctl.AquaManager(log=self._log)
                    self._aqua_mgr_inst = mgr
        return mgr

    def _aqua_proc_refresh(self):
        """Do tien trinh aquasuite.exe / AquaComputerService.exe / AquaComputerServiceHelper.exe (toi da 1 lan / 30 s, luong nen)."""
        now = time.monotonic()
        with self._aqua_proc_lock:
            if self._aqua_proc_busy or (now - self._aqua_proc_ts) < 30.0:
                return
            self._aqua_proc_busy = True

        def job():
            running = False
            try:
                import psutil
                for p in psutil.process_iter(["name"]):
                    name = str((p.info or {}).get("name") or "").lower()
                    if name in self.AQUA_PROC_NAMES:
                        running = True
                        break
            except Exception:
                running = False
            with self._aqua_proc_lock:
                self._aqua_proc_val = running
                self._aqua_proc_ts = time.monotonic()
                self._aqua_proc_busy = False

        try:
            threading.Thread(target=job, daemon=True, name="AquaProc").start()
        except Exception:
            with self._aqua_proc_lock:
                self._aqua_proc_busy = False

    def _aqua_tel(self):
        """Telemetry aqua: chi lay snapshot (khong doc feature report)."""
        try:
            d5 = aqua_d5next.shared(self._log).snapshot()
        except Exception:
            d5 = aqua_d5next.empty_snapshot(False)
        try:
            leak = aqua_leakshield.shared(self._log).snapshot()
        except Exception:
            leak = aqua_leakshield.empty_snapshot(False)
        try:
            self._aqua_proc_refresh()
        except Exception:
            pass
        with self._aqua_proc_lock:
            running = bool(self._aqua_proc_val)
        return {"d5": d5, "leak": leak, "aquasuite": running}

    def aqua_info(self, refresh=False):
        """Doc cau hinh thiet bi (co cache; refresh=True doc lai). Luon tra dict."""
        try:
            res = self._get_aqua_mgr().info(bool(refresh), live=self._aqua_tel())
            if not isinstance(res, dict):
                return {"ok": False, "error": "Dữ liệu Aqua không hợp lệ"}
            res.setdefault("live", self._aqua_tel())
            return res
        except Exception as e:
            return {"ok": False, "error": str(e)}

    def aqua_set_channel(self, channel, patch):
        try:
            return self._get_aqua_mgr().set_channel(channel, patch)
        except Exception as e:
            return {"ok": False, "error": str(e)}

    def aqua_set_light(self, device, patch):
        try:
            return self._get_aqua_mgr().set_light(device, patch)
        except Exception as e:
            return {"ok": False, "error": str(e)}

    def aqua_set_rgb(self, device, zone, rgb):
        try:
            return self._get_aqua_mgr().set_rgb(device, zone, rgb)
        except Exception as e:
            return {"ok": False, "error": str(e)}

    def aqua_restore(self, device):
        try:
            return self._get_aqua_mgr().restore(device)
        except Exception as e:
            return {"ok": False, "error": str(e)}

    def aqua_stop_suite(self, ops=None):
        """Tat aquasuite dang chay ngam; luon tra dict JSON-safe, khong raise."""
        try:
            runner = _WinAquaOps() if ops is None else ops
            res = aqua_stop_suite_run(runner)
            if not isinstance(res, dict) or not isinstance(res.get("ok"), bool):
                res = {"ok": False, "running": True,
                       "error": "Kết quả tắt aquasuite không hợp lệ."}
            elif res["ok"]:
                res = {"ok": True, "running": False}
            else:
                err = res.get("error")
                if not isinstance(err, str) or not err:
                    err = "Lỗi không xác định khi tắt aquasuite."
                res = {"ok": False, "running": bool(res.get("running", True)),
                       "error": err}
        except Exception as e:
            res = {"ok": False, "running": True,
                   "error": f"Không tắt được aquasuite: {e}"}
        try:
            with self._aqua_proc_lock:
                self._aqua_proc_val = False if res["ok"] else bool(res["running"])
                self._aqua_proc_ts = time.monotonic()
                self._aqua_proc_busy = False
        except Exception:
            pass
        try:
            if res["ok"]:
                self._log("Đã tắt aquasuite chạy ngầm.")
            else:
                self._log(f"Tắt aquasuite thất bại: {res.get('error')}")
        except Exception:
            pass
        return res

    def _on_mb_live_update(self, shown):
        # Chi luu de hien thi. KHONG suy nhiet do tu nhan dong (vd "CPU PWR 53W" -> nham thanh 53 C).
        with self._lock:
            self._mb_rows = list(shown)

    def _on_gpu_sample(self, smp):
        with self._lock:
            self._gpu_sample = dict(smp)

    def _on_fan_sample(self, snap, temps, targets):
        with self._lock:
            self._fan_snap = list(snap)
            self._fan_temps = dict(temps or {})
            self._fan_targets = {k: [v[0], v[1]] for k, v in (targets or {}).items()}
            if temps:
                self._set_temps(temps.get("cpu"), temps.get("ram"))

    def _on_mb_temp_sample(self, t, ema, rgb, source=None, alarm=False):
        if source is None:
            try:
                with self._lock:
                    source = (aura_mb.fill_cfg(self.applied).get("temp") or {}).get("source") \
                        or "cpu"
            except Exception:
                source = "cpu"
        hexc = "#{:02x}{:02x}{:02x}".format(*rgb) if rgb else None
        with self._lock:
            self._mb_temp_sample = {
                "temp": round(float(t), 1) if t is not None else None,
                "ema": round(float(ema), 1) if ema is not None else None,
                "color": hexc,
                "source": str(source or "cpu"),
                "alarm": bool(alarm),
            }
        self._ram_led_follow(rgb, alarm=bool(alarm), source=source)

    def _ram_led_follow(self, rgb, alarm=False, source=None):
        """RAM dong bo theo mau LED main (chi khi enabled + sync_mb). Khong chan runner."""
        try:
            if rgb is None:
                return
            with self._lock:
                rl = ene_dram.fill_cfg(self.applied)
                tcfg = (aura_mb.fill_cfg(self.applied).get("temp") or {})
                use = bool(rl.get("enabled")) and bool(rl.get("sync_mb"))
                alarm_flash = bool(tcfg.get("alarm_flash", True))
            if not use:
                return
            if alarm and str(source or tcfg.get("source") or "cpu") == "water" and alarm_flash:
                rgb = (255, 0, 0)
            self.ram_follower.submit(rgb)
        except Exception:
            pass

    def _ram_follow_write(self, rgb):
        """Ghi 1 mau LED RAM (chay trong RamLedFollower, khong trong vong Direct Aura)."""
        with self._lock:
            cfg = self.applied
        res = ene_dram.resolve(cfg, temp_color=ene_dram.rgb2hex(rgb))
        if not res.get("enabled"):
            return
        if res.get("effect") == "off":
            self.ram_led.off()
        else:
            self.ram_led.apply(res["effect"], [res["color"]], res["speed"], res["brightness"])

    def _on_vga_temp_sample(self, t, ema, rgbs):
        col = next(iter(rgbs.values()), (0, 160, 255))
        with self._lock:
            self._vga_temp_rgbs = {int(zi): "#{:02x}{:02x}{:02x}".format(*c) for zi, c in rgbs.items()}
            self._vga_temp_sample = {"temp": round(float(t), 1), "ema": round(float(ema), 1),
                                     "color": "#{:02x}{:02x}{:02x}".format(*col)}

    # ------------------------------------------------------------ startup --
    def start(self, start_hidden=False):
        self._hidden = bool(start_hidden)
        self._start_ota_auto()
        threading.Thread(target=self._startup_sequence, args=(bool(start_hidden),),
                         daemon=True, name="AstryxStartup").start()

    # ------------------------------------------------------------ update (OTA) --
    def _ota_notify(self, text):
        cb = self.on_notify_cb
        if cb:
            try:
                cb(text)
            except Exception as e:
                self._log(f"Thông báo khay cập nhật lỗi: {e}")

    def _start_ota_auto(self):
        """Don thu muc updates + hen gio tu kiem tra (90 s sau khoi dong, roi moi 12 gio)."""
        try:
            removed = ota.cleanup(ota.updates_dir(), VERSION)
            if removed:
                self._log("Cập nhật: đã dọn " + ", ".join(os.path.basename(p) for p in removed) + ".")
        except Exception as e:
            self._log(f"Cập nhật: dọn thư mục tải lỗi: {e}")
        self._ota_stop.clear()

        def loop():
            if self._ota_stop.wait(ota.AUTO_CHECK_DELAY):
                return
            while not self._ota_stop.is_set():
                try:
                    if ota.fill_cfg(self.cfg).get("auto_check", True):
                        self.updater.check(force=False)
                except Exception as e:
                    self._log(f"Tự kiểm tra cập nhật lỗi: {e}")
                if self._ota_stop.wait(ota.CHECK_INTERVAL):
                    return

        threading.Thread(target=loop, daemon=True, name="OtaAuto").start()

    def update_info(self):
        return self.updater.info()

    def update_check(self, force=False):
        return self.updater.check(force=bool(force))

    def update_download(self):
        return self.updater.download()

    def update_cancel(self):
        return self.updater.cancel()

    def update_install(self):
        return self.updater.install()

    def update_set_auto(self, on):
        return self.updater.set_auto(on)

    def update_skip(self, version):
        return self.updater.skip(version)

    def _diag_sensors(self):
        """Ghi vao nhat ky tinh trang cac thu cam bien can (de do loi khi may thay doi phan mem)."""
        try:
            import sensor_lhm as SL
            self._log(f"Chẩn đoán: v{VERSION} · quyền Admin: {'có' if SL.is_admin() else 'KHÔNG'} · thư mục LHM: "
                      f"{'có' if os.path.exists(os.path.join(SL.LHM_DIR, 'LibreHardwareMonitorLib.dll')) else 'THIẾU'} ({SL.LHM_DIR})")
        except Exception as e:
            self._log(f"Chẩn đoán LHM lỗi: {e}")
        if sys.platform == "win32":
            try:
                import winreg
                try:
                    k = winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Services\PawnIO")
                    img = winreg.QueryValueEx(k, "ImagePath")[0] if k else ""
                    self._log(f"Chẩn đoán: driver PawnIO đã cài ({img}).")
                except OSError:
                    self._log("Chẩn đoán: KHÔNG thấy driver PawnIO (LHM cần nó để đọc CPU/RAM/quạt). Cài lại bằng setup_sensors.ps1 / run.bat.")
            except Exception as e:
                self._log(f"Chẩn đoán PawnIO lỗi: {e}")
            try:
                ctypes.CDLL("nvapi64.dll")
                self._log("Chẩn đoán: nvapi64.dll OK (driver NVIDIA).")
            except Exception as e:
                self._log(f"Chẩn đoán: KHÔNG load được nvapi64.dll: {e}")
        try:
            import pynvml as nv
            nv.nvmlInit()
            self._log(f"Chẩn đoán: NVML OK ({nv.nvmlDeviceGetCount()} GPU).")
        except Exception as e:
            self._log(f"Chẩn đoán: NVML lỗi: {e}")
        try:
            hub = self._get_hub()
            self._log(f"Chẩn đoán: nguồn cảm biến màn 5\" = {getattr(hub, 'source', '?')} · LHM reader: "
                      f"{'có' if getattr(hub, 'lhm', None) is not None else 'không'}")
        except Exception as e:
            self._log(f"Chẩn đoán SensorHub lỗi: {e}")

    VENDOR_RE = r"asus|armoury|aura|\brog\b|roglive|asio|lighting|gamefirst|gigabyte|\bgcc\b|aorus|gvci|\bgdrv|rgb ?fusion|corsair|icue|openrgb|signalrgb"

    def _diag_vendor_leftovers(self):
        """Liet ke service / driver / tien trinh con sot cua ASUS, Gigabyte, Corsair... (chi doc, khong sua gi)."""
        if sys.platform != "win32":
            return
        import re
        import subprocess
        rx = re.compile(self.VENDOR_RE, re.I)
        flags = 0x08000000  # CREATE_NO_WINDOW
        for kind in ("service", "driver"):
            try:
                out = subprocess.run(["sc", "queryex", "type=", kind, "state=", "all"], capture_output=True,
                                     text=True, errors="replace", timeout=15, creationflags=flags).stdout
                hits, cur = [], {}
                for ln in out.splitlines():
                    ln = ln.strip()
                    if ln.startswith("SERVICE_NAME:"):
                        cur = {"n": ln.split(":", 1)[1].strip()}
                    elif ln.startswith("DISPLAY_NAME:"):
                        cur["d"] = ln.split(":", 1)[1].strip()
                    elif ln.startswith("STATE") and cur:
                        cur["s"] = "chạy" if "RUNNING" in ln else "dừng"
                        if rx.search(cur.get("n", "") + " " + cur.get("d", "")):
                            hits.append(f"{cur['n']} ({cur.get('d', '')}, {cur['s']})")
                        cur = {}
                lbl = "Service" if kind == "service" else "Driver"
                self._log(f"Chẩn đoán sót: {lbl}: " + ("; ".join(hits) if hits else "không còn"))
            except Exception as e:
                self._log(f"Chẩn đoán sót ({kind}) lỗi: {e}")
        try:
            import psutil
            procs = sorted({p.info["name"] for p in psutil.process_iter(["name"])
                            if p.info.get("name") and rx.search(p.info["name"])})
            self._log("Chẩn đoán sót: Tiến trình: " + (", ".join(procs) if procs else "không còn"))
        except Exception as e:
            self._log(f"Chẩn đoán sót (tiến trình) lỗi: {e}")

    def _startup_sequence(self, start_hidden):
        self._diag_sensors()
        threading.Thread(target=self._diag_vendor_leftovers, daemon=True, name="DiagVendor").start()
        # 1. Start GPU sampler immediately so telemetry is live
        if not self.gpu_sampler.running and not self.gpu_feed.running:
            self.gpu_sampler.start()

        # 2. Connect Mainboard 5" LCD
        self._connect_mb_lcd(apply_saved=True)

        # 3. Connect & restore Mainboard ARGB LED
        self._connect_and_restore_aura()

        # 3b. Restore RAM ENE LED (theo ban da ap dung)
        self._connect_and_restore_ram_led()

        # 4. Màn TURZX 5.2" (không tự dò/kết nối card AORUS nữa)
        self._start_turzx_runner()

        # 5. Start Fan controller loop
        time.sleep(0.5)
        if not self._quitting:
            self.fan_runner.start()

        # 6. Idle sensor refresher when UI visible and neither live_runner nor fan_runner reads CPU/RAM
        self._start_idle_sensor_loop()

        # 7. SSD: chi doc o cung khi co ai can (tab SSD / canh bao / man 5" / quat)
        threading.Thread(target=self._sensor_guard_loop, daemon=True, name="SensorGuard").start()

        # 7. Boot LED restore guard (for vendor services that overwrite LEDs 10-35s after Windows login)
        if start_hidden:
            for delay in (18.0, 40.0):
                t = threading.Timer(delay, self._boot_led_reapply)
                t.daemon = True
                t.start()
                self._boot_timers.append(t)
            t_trim = threading.Timer(8.0, lambda: trim_memory(drop_ui_caches=True, extra_clear=self.clear_preview_caches))
            t_trim.daemon = True
            t_trim.start()
            self._boot_timers.append(t_trim)
        else:
            t_trim = threading.Timer(6.0, lambda: trim_memory(drop_ui_caches=False))
            t_trim.daemon = True
            t_trim.start()
            self._boot_timers.append(t_trim)

    def _start_idle_sensor_loop(self):
        if self._idle_sensor_thread and self._idle_sensor_thread.is_alive():
            return
        self._idle_sensor_stop.clear()

        def loop():
            while not self._idle_sensor_stop.is_set() and not self._quitting:
                if not self._hidden and not self.live_runner.running and not self.fan_ctrl.is_open:
                    try:
                        data = self._get_hub().read()
                        self._set_temps(data[RL.VIRTUAL_CPU][0] if RL.VIRTUAL_CPU in data else None,
                                        data[RL.VIRTUAL_RAM][0] if RL.VIRTUAL_RAM in data else None)
                    except Exception:
                        pass
                elif not self._hidden:
                    # đang đẩy số màn main / chỉnh quạt: chỉ lấy xung nhịp từ bộ đọc LHM (đọc cache, an toàn)
                    try:
                        hub = self._get_hub()
                        if getattr(hub, "lhm", None) is not None:
                            lhm_data = hub.lhm.read()
                            for absorb in (self._absorb_clock, self._absorb_power):
                                try:
                                    absorb(lhm_data)
                                except Exception:
                                    pass
                    except Exception:
                        pass
                self._idle_sensor_stop.wait(2.5)

        self._idle_sensor_thread = threading.Thread(target=loop, daemon=True, name="IdleSensor")
        self._idle_sensor_thread.start()

    def _connect_mb_lcd(self, apply_saved=False):
        try:
            self.lcd_dev.open(self.cfg.get("pid") or None, need_bulk=False)
            if apply_saved:
                self.lcd_dev.set_brightness(self.cfg.get("brightness", 80),
                                            bool(self.cfg.get("standby_wallpaper", False)))
                mode = int(self.cfg.get("mode", RL.MODE_HWMON))
                if mode == RL.MODE_HWMON:
                    self.live_runner.start()
                else:
                    self.lcd_dev.set_mode(mode, int(self.cfg.get("mode_index", 0)))
        except Exception as e:
            self._log(f"Màn hình chính chưa sẵn sàng: {e}")
            # Even if LCD HID isn't open, start LiveRunner if configured in HWMON so sensors stay live
            if apply_saved and int(self.cfg.get("mode", RL.MODE_HWMON)) == RL.MODE_HWMON:
                try:
                    self.live_runner.start()
                except Exception:
                    pass

    def _led_guard(self):
        lk = getattr(self, "_led_op_lock", None)
        if lk is None:
            lk = threading.RLock()
            self._led_op_lock = lk
        return lk

    def _identify_guard(self):
        lk = getattr(self, "_identify_lock", None)
        if lk is None:
            lk = threading.Lock()
            self._identify_lock = lk
        return lk

    def _mb_led_need_run(self, m):
        try:
            fw = getattr(self.aura, "fw", "") or (m or {}).get("fw", "")
            return bool(aura_mb.needs_runner(m, fw))
        except Exception:
            try:
                return bool(aura_mb.sw_ports(m))
            except Exception:
                return False

    def _connect_and_restore_aura(self, commit=True):
        with self._led_guard():
            m = aura_mb.fill_cfg(self.applied)
            need_run = False
            try:
                if getattr(self.mb_temp, "running", False):
                    self.mb_temp.stop()
                self.aura.open()
                self.aura.sync_cfg(m)
                has_any = m.get("sync") or any(p.get("plug") != "none" for p in m.get("ports", {}).values())
                if has_any:
                    self.aura.apply_cfg(m, commit=commit)
            except Exception as e:
                self._log(f"Đèn ARGB main chưa sẵn sàng: {e}")
            finally:
                need_run = self._mb_led_need_run(m)
                if need_run and not getattr(self, "_quitting", False):
                    try:
                        self.mb_temp.start()
                    except Exception as e:
                        self._log(f"LED main phần mềm chưa chạy lại: {e}")

    def _ensure_gpu(self):
        """Đã bỏ màn/LED AORUS: không tự mở/dò I2C card nữa."""
        raise G.GpuError("Đã bỏ điều khiển màn/LED card AORUS trên máy này; dùng màn TURZX 5.2\".")

    def _connect_and_restore_gpu(self):
        """Giữ tên hàm cũ cho tương thích; không tự kết nối AORUS khi khởi động."""
        return None

    def _start_turzx_runner(self):
        try:
            self.turzx_runner.start()
            self._log('Màn TURZX 5.2": đã bật luồng nền.')
        except Exception as e:
            self._log(f'Màn TURZX 5.2" chưa sẵn sàng: {e}')

    def _get_turzx_feed(self):
        if self._turzx_feed is None:
            self._turzx_feed = TS.DataFeed(self)
        return self._turzx_feed

    def _boot_led_reapply(self):
        if getattr(self, "_quitting", False):
            return
        with self._led_guard():
            m = aura_mb.fill_cfg(self.applied)
            try:
                if getattr(self.mb_temp, "running", False):
                    self.mb_temp.stop()
                if m.get("sync") or any(p.get("plug") != "none" for p in m.get("ports", {}).values()):
                    self.aura.apply_cfg(m)
            except Exception as e:
                self._log(f"Áp lại đèn ARGB main lỗi: {e}")
            finally:
                if self._mb_led_need_run(m) and not getattr(self, "_quitting", False):
                    try:
                        self.mb_temp.start()
                    except Exception as e:
                        self._log(f"LED main phần mềm chưa chạy lại: {e}")
        try:
            self._apply_ram_led_hw()
        except Exception:
            pass

    def set_hidden(self, is_hidden):
        """Mode 1 Hibernation: pause UI-only loops and trim RAM without destroying WebView."""
        self._hidden = bool(is_hidden)
        if is_hidden:
            self._ssd_watch = False       # an xuong khay: thoi ve bieu do SSD
            # giữ NVML sampler chạy để nguồn TURZX vẫn có nhiệt GPU khi ẩn khay
            if not self.gpu_feed.running and not self.gpu_sampler.running:
                self.gpu_sampler.start()
            threading.Timer(
                0.8,
                lambda: trim_memory(drop_ui_caches=True, extra_clear=self.clear_preview_caches),
            ).start()
        else:
            if not self.gpu_feed.running and not self.gpu_sampler.running:
                self.gpu_sampler.start()

    def clear_preview_caches(self):
        with self._render_lock:
            self._thumb_cache.clear()
            self._gif_cache.clear()
            self._faith_cache.clear()
            self._side_base_rgba = None
            if self._viewset is not None:
                try:
                    self._viewset.clear_cache()
                except Exception:
                    pass
                self._viewset = None

    def shutdown(self):
        self._quitting = True
        try:
            self._ota_stop.set()
            self.updater.stop()
        except Exception:
            pass
        for t in self._boot_timers:
            try:
                t.cancel()
            except Exception:
                pass
        self._idle_sensor_stop.set()
        for runner in (self.live_runner, self.slideshow, self.gpu_feed, self.gpu_sampler,
                       self.gpu_temp_led, self.mb_temp, self.turzx_runner):
            try:
                runner.stop()
            except Exception:
                pass
        try:
            self.ram_follower.stop()
        except Exception:
            pass
        try:
            restore = bool(fan_mb.fill_cfg(self.applied).get("restore_on_exit", True))
            self.fan_runner.stop(restore_bios=restore)
        except Exception:
            pass
        for dev in (self.lcd_dev, self.aura, self.gpu):
            try:
                dev.close()
            except Exception:
                pass
        try:                                   # tat PresentMon (FPS) + dong phien ETW
            import fps_pm
            fps_pm.shutdown()
        except Exception:
            pass
        try:                                   # dong LHM (PawnIO) sau khi quat da tra ve BIOS
            import sensor_lhm
            sensor_lhm.close_reader()
        except Exception:
            pass
        try:                                   # dung luong doc LEAKSHIELD
            aqua_leakshield.stop_shared()
        except Exception:
            pass
        try:                                   # dung luong doc D5 NEXT
            aqua_d5next.stop_shared()
        except Exception:
            pass
        self._save_cfg()

    # ------------------------------------------------------------ status & telemetry --
    def _connection_status(self):
        m = aura_mb.fill_cfg(self.applied)
        gc_cfg = _ensure_gpu_cfg(self.applied)
        mb_mode = int(self.cfg.get("mode", RL.MODE_HWMON))
        mb_mode_short = ["Tắt màn", "Hình nền", "Ảnh của bạn", "Animation", "Thông số trực tiếp"][mb_mode] \
            if 0 <= mb_mode <= 4 else "Thông số"
        mb_br = int(self.cfg.get("brightness", 80))

        # Count active ARGB ports
        if m.get("sync"):
            led_on = sum(1 for p in m["ports"].values() if not p.get("off"))
            led_sub = f"Đồng bộ · {m['all'].get('mode', 'Static')}"
        else:
            led_on = sum(1 for p in m["ports"].values() if p.get("plug") != "none" and not p.get("off"))
            led_sub = f"{led_on} cổng bật" if led_on else "Đang tắt"

        # Fan summary
        fc = fan_mb.fill_cfg(self.applied)
        rpms = [int(round(s["rpm"])) for s in self._fan_snap if s.get("rpm", 0) > 50]
        fan_rpm_str = f"{rpms[0]} RPM" if rpms else "-- RPM"
        preset_map = {k: lbl for k, lbl, _ in fan_mb.PRESETS}
        fan_preset = preset_map.get(fc.get("preset", ""), "Tùy chỉnh" if fan_mb.active_controlled(fc) else "BIOS")

        # VGA LCD summary
        vm = int(gc_cfg.get("lcd_mode", 0))
        vga_mode_names = ["Faith 1", "Faith 2", "Faith 3", "Ảnh tĩnh", "Chữ", "GIF", "Chibi", "Carousel"]
        vga_lcd_sub = f"{vga_mode_names[vm] if 0 <= vm < 8 else 'Faith 1'} · " + (
            "Đẩy thông số" if self.gpu_feed.running else "Sẵn sàng"
        )

        # VGA LED summary
        if gc_cfg.get("rgb_sync", True):
            vga_led_sub = f"Đồng bộ · {gc_cfg.get('rgb_mode', 'Static')}"
        else:
            on_z = sum(1 for z in gc_cfg.get("rgb_zones", []) if not z.get("off"))
            vga_led_sub = f"{on_z}/5 vùng bật · Từng vùng"

        # GPU sensor summary
        gs = self._gpu_sample or {}
        g_t = f"{int(round(gs['temp']))}°C" if gs.get("temp") is not None else "--°C"
        g_c = f"{int(round(gs['clk']))} MHz" if gs.get("clk") is not None else "-- MHz"
        g_w = f"{int(round(gs['pw']))} W" if gs.get("pw") is not None else "-- W"

        try:
            ti = self.turzx_runner.info()
        except Exception as exc:
            ti = {"connected": False, "error": str(exc), "mode": ""}
        t_mode = {"stream": "stream video", "frames": "frames"}.get(ti.get("mode") or "", "")
        if ti.get("connected"):
            t_sub = "Đang chạy" + (f" · {t_mode}" if t_mode else "")
        else:
            t_sub = ti.get("error") or "Chưa kết nối"
        return {
            "mb_lcd": {"ok": bool(self.lcd_dev.is_open), "sub": f"{mb_mode_short} · {mb_br}%"},
            "mb_led": {"ok": bool(self.aura.is_open), "sub": led_sub},
            "mb_fan": {"ok": bool(self.fan_ctrl.is_open), "sub": f"{fan_rpm_str} · {fan_preset}"},
            "vga_lcd": {"ok": False, "sub": 'Đã bỏ (dùng màn TURZX 5.2")'},
            "vga_led": {"ok": False, "sub": "Không có LED card AORUS"},
            "turzx": {"ok": bool(ti.get("connected")), "sub": str(t_sub)[:120]},
            "vga_sensor": {"ok": bool(gs), "sub": f"{g_t} · {g_c} · {g_w}"},
            "online": bool(self.lcd_dev.is_open or self.aura.is_open or self.fan_ctrl.is_open or gs
                           or ti.get("connected")),
        }

    def get_telemetry(self):
        with self._lock:
            gs = dict(self._gpu_sample or {})
            return {
                "cpu_temp": round(float(self._cpu_temp), 1) if self._cpu_temp is not None else None,
                "ram_temp": round(float(self._ram_temp), 1) if self._ram_temp is not None else None,
                "cpu_clock": (int(round(self._cpu_clock))
                              if getattr(self, "_cpu_clock", None) is not None
                              and time.monotonic() - getattr(self, "_cpu_clock_ts", 0) < TEMP_CACHE_TTL else None),
                "cpu_power": (int(round(self._cpu_power))
                              if getattr(self, "_cpu_power", None) is not None
                              and time.monotonic() - getattr(self, "_cpu_power_ts", 0) < TEMP_CACHE_TTL else None),
                "gpu_temp": int(round(gs["temp"])) if gs.get("temp") is not None else None,
                "gpu_power": int(round(gs["pw"])) if gs.get("pw") is not None else None,
                "gpu_clock": int(round(gs["clk"])) if gs.get("clk") is not None else None,
                "gpu_usage": int(round(gs["use"])) if gs.get("use") is not None else None,
                "gpu_vram": int(round(gs["mu"])) if gs.get("mu") is not None else None,
                "gpu_fan": int(round(gs["fan"])) if gs.get("fan") is not None else None,
                "gpu_mclock": int(round(gs["mclk"])) if gs.get("mclk") is not None else None,
                "mb_rows": list(self._mb_rows),
                "fan_snap": list(self._fan_snap),
                "fan_temps": dict(self._fan_temps),
                "fan_targets": dict(self._fan_targets),
                "mb_live_running": bool(self.live_runner.running),
                "vga_feed_running": bool(self.gpu_feed.running),
                "vga_lcd_on": bool(self._vga_lcd_on),
                "mb_temp_led_running": bool(self.mb_temp.running),
                "vga_temp_led_running": bool(self.gpu_temp_led.running),
                "mb_temp_sample": self._mb_temp_sample,
                "vga_temp_sample": self._vga_temp_sample,
                "upload": dict(self._upload_progress),
                "status": self._connection_status(),
                "sys_theme": get_system_theme(),
                "ssd": self._ssd_tel(),
                "ram": self._ram_tel(),
                "turzx": self.turzx_runner.info(),
                "water": self._water_tel(),
                "aqua": self._aqua_tel(),
                "update": self.updater.telemetry(),
            }

    def rig_info(self):
        with self._lock:
            return copy.deepcopy(self.rig)

    def get_bootstrap(self):
        # v2.3.4: hỏi schtasks NGOÀI khoá chung (trước đây giữ self._lock tới 15 s lúc mới bật máy
        # -> quạt / màn LCD / telemetry đứng chờ, giao diện trông như treo)
        try:
            autostart = TRAY.autostart_enabled()
        except Exception:
            autostart = False
        self._log("Giao diện: đã nạp xong, lấy dữ liệu ban đầu.")
        with self._lock:
            return {
                "app": {"name": APP_NAME, "version": VERSION},
                "cfg": copy.deepcopy(self.cfg),
                "rig": self.rig,
                "board_meta": self.board_meta,
                "sys_theme": get_system_theme(),
                "autostart": autostart,
                "used_slots": UX.used_slots(),
                "mb_ports": aura_mb.PORTS,
                "mb_effects": [{"name": n, "has_color": bool(c)} for n, _, c in aura_mb.EFFECTS],
                "ram_led_effects": [{"key": k, "label": lbl} for k, lbl in ene_dram.EFFECTS],
                "fan_spots": fan_mb.HEADER_SPOTS,
                "fan_presets": [{"key": k, "label": lbl, "points": pts} for k, lbl, pts in fan_mb.PRESETS],
                "fan_sources": [{"key": k, "label": lbl} for k, lbl in fan_mb.SOURCES],
                "vga_lcd_modes": [
                    {"id": 0, "short": "Faith 1", "name": "Faith 1"},
                    {"id": 1, "short": "Faith 2", "name": "Faith 2"},
                    {"id": 2, "short": "Faith 3", "name": "Faith 3"},
                    {"id": 3, "short": "Ảnh tĩnh", "name": "Ảnh tĩnh"},
                    {"id": 4, "short": "Chữ", "name": "Chữ"},
                    {"id": 5, "short": "GIF động", "name": "GIF động"},
                    {"id": 6, "short": "Chibi", "name": "Chibi"},
                    {"id": 7, "short": "Carousel", "name": "Carousel"},
                ],
                "vga_dash_elements": [
                    {"bit": 0, "label": "GPU Temp"},
                    {"bit": 1, "label": "Clock"},
                    {"bit": 2, "label": "Usage"},
                    {"bit": 3, "label": "Fan RPM"},
                    {"bit": 4, "label": "VRAM Clock"},
                    {"bit": 5, "label": "VRAM"},
                    {"bit": 6, "label": "FPS"},
                    {"bit": 7, "label": "TGP (W)"},
                ],
                "vga_rgb_modes": list(G.RGB_MODES.keys()) + [TL.TEMP_MODE],
                "vga_rgb_multi": [k for k, v in G.RGB_MODES.items() if v in G.RGB_MULTI] + [TL.TEMP_MODE],
                "vga_rgb_zones": [{"id": i, "name": name} for i, (name, _) in enumerate(G.RGB_UI_ZONES)],
                "turzx_widget_types": TS.widget_types(),
                "turzx_fonts": TS.fonts(),
                "turzx_info": self.turzx_info(),
                "mb_draft": dict(self._mb_draft),
                "telemetry": self.get_telemetry(),
            }

    # ------------------------------------------------------------ actions: system --
    def set_ui_theme(self, mode):
        if mode not in ("light", "system", "dark"):
            return {"ok": False, "error": "Chủ đề không hợp lệ."}
        with self._lock:
            self.cfg["ui_theme"] = mode
        self._save_cfg()
        return {"ok": True, "ui_theme": mode, "sys_theme": get_system_theme()}

    def set_ui_skin(self, skin):
        if skin not in UI_SKINS:
            return {"ok": False, "error": "Phong cách không hợp lệ."}
        with self._lock:
            self.cfg["ui_skin"] = skin
        self._save_cfg()
        return {"ok": True, "ui_skin": skin}

    def notify_theme(self, eff):
        cb = getattr(self, "on_theme_cb", None)
        if cb:
            try:
                cb("light" if eff == "light" else "dark")
            except Exception:
                pass
        return {"ok": True}

    def set_ui_scale(self, pct):
        pct = WG.norm_scale(pct)
        old = WG.norm_scale(self.cfg.get("ui_scale", 100))
        with self._lock:
            self.cfg["ui_scale"] = pct
        self._save_cfg()
        if self.window is not None and pct != old:
            threading.Thread(target=WG.lock, args=(self.window, pct, pct / float(old)), daemon=True).start()
        return {"ok": True, "ui_scale": pct}

    def apply_window_guard(self, restore_geom=False):
        """Chặn phóng to + giới hạn cỡ; restore_geom=True khôi phục vị trí/cỡ lần trước."""
        geom = self.cfg.get("win_geom") if restore_geom else None
        WG.lock(self.window, self.cfg.get("ui_scale", 100), geom=geom)

    def remember_window(self):
        r = WG.get_rect(self.window)
        if r and r[2] > 200 and r[3] > 200:
            with self._lock:
                self.cfg["win_geom"] = r
            self._save_cfg()

    def set_close_to_tray(self, on):
        with self._lock:
            self.cfg["close_to_tray"] = bool(on)
        self._save_cfg()
        return {"ok": True, "close_to_tray": bool(on)}

    def set_autostart(self, on):
        try:
            TRAY.set_autostart(bool(on))
            return {"ok": True, "autostart": TRAY.autostart_enabled()}
        except Exception as e:
            return {"ok": False, "error": str(e), "autostart": TRAY.autostart_enabled()}

    def rescan_all(self):
        def job():
            self._log("Đang quét lại toàn bộ kết nối phần cứng...")
            self._connect_mb_lcd(apply_saved=False)
            try:
                self._connect_and_restore_aura(commit=False)
            except Exception as e:
                self._log(f"Đèn ARGB main: {e}")
            try:
                self.turzx_runner.restart()
            except Exception as e:
                self._log(f'Màn TURZX 5.2": {e}')
            try:
                self.fan_runner.redetect()
            except Exception as e:
                self._log(f"Quạt & bơm: {e}")
        threading.Thread(target=job, daemon=True, name="RescanAll").start()
        return {"ok": True}

    # ------------------------------------------------------------ actions: Main LCD --
    def mb_lcd_set_draft(self, patch):
        with self._lock:
            if isinstance(patch, dict):
                self._mb_draft.update(patch)
        return {"ok": True, "draft": dict(self._mb_draft)}

    def mb_lcd_apply(self, payload):
        """Apply confirmed Mainboard 5\" LCD settings to hardware and save config."""
        try:
            with self._lock:
                mode = int(payload.get("mode", self.cfg["mode"]))
                idx = int(payload.get("mode_index", self.cfg["mode_index"]))
                br = max(0, min(100, int(payload.get("brightness", self.cfg["brightness"]))))
                standby = bool(payload.get("standby_wallpaper", self.cfg["standby_wallpaper"]))
                self.cfg["mode"] = mode
                self.cfg["mode_index"] = idx
                self.cfg["brightness"] = br
                self.cfg["standby_wallpaper"] = standby
                if "live" in payload and isinstance(payload["live"], dict):
                    lv = self.cfg["live"]
                    src_changed = payload["live"].get("source", lv.get("source")) != lv.get("source")
                    lv.update(payload["live"])
                    if src_changed:
                        self._reset_hub()
                self._mb_draft.update(mode=mode, mode_index=idx, theme=int(self.cfg["live"].get("theme", 0)))
            self._save_cfg()

            # Ensure connected
            if not self.lcd_dev.is_open:
                self.lcd_dev.open(self.cfg.get("pid") or None, need_bulk=False)

            self.slideshow.stop()
            self.lcd_dev.set_brightness(br, standby)
            if mode == RL.MODE_HWMON:
                self.live_runner.start()
            else:
                self.live_runner.stop()
                self.lcd_dev.set_mode(mode, idx)
            self._log(f"Đã áp dụng màn hình chính (độ sáng {br}%).")
            return {"ok": True}
        except Exception as e:
            self._log(f"Lỗi áp dụng màn hình chính: {e}")
            return {"ok": False, "error": str(e)}

    def mb_lcd_scan_sensors(self):
        try:
            r = self._ssd_reader()
            if r is not None:
                r.read_storage_once()      # de nhiet SSD co trong danh sach chon
            data = self._get_hub().read()
            items = []
            for k in sorted(data.keys()):
                val, unit = data[k]
                u = RL.norm_unit(unit, k)
                if val is None:
                    txt = "--"
                elif isinstance(val, (int, float)):
                    txt = f"{val:.0f}" if k == RL.VIRTUAL_FPS else RL.join_unit(f"{val:.1f}", u)
                else:
                    txt = str(val)
                items.append({"key": k, "value": txt})
            return {"ok": True, "sensors": items}
        except Exception as e:
            return {"ok": False, "error": str(e), "sensors": []}

    def pick_file(self, title="Chọn tệp", file_types=("Tất cả (*.*)",)):
        if self.window is None:
            return None
        try:
            import webview
            ft = getattr(webview, "FileDialog", None)
            dlg_type = ft.OPEN if ft is not None else 10
            res = self.window.create_file_dialog(dlg_type, allow_multiple=False, file_types=tuple(file_types))
            if res and len(res) > 0:
                return str(res[0])
        except Exception as e:
            self._log(f"Chọn tệp lỗi: {e}")
        return None

    def mb_lcd_pick_image(self):
        p = self.pick_file("Chọn ảnh cho màn 5\"", ("Ảnh (*.png;*.jpg;*.jpeg;*.bmp;*.webp;*.gif)", "Tất cả (*.*)"))
        if not p:
            return {"ok": False, "cancelled": True}
        with self._lock:
            self.cfg["image"]["path"] = p
            self._mb_draft["image_path"] = p
            self._mb_draft["mode"] = RL.MODE_SLOT
        self._save_cfg()
        return {"ok": True, "path": p, "name": os.path.basename(p)}

    def mb_lcd_upload_image(self, opts):
        path = (opts or {}).get("path") or self.cfg["image"].get("path", "")
        fit = (opts or {}).get("fit", self.cfg["image"].get("fit", "cover"))
        rotate = int((opts or {}).get("rotate", self.cfg["image"].get("rotate", 0)))
        quality = int((opts or {}).get("quality", self.cfg["image"].get("quality", 90)))
        slot = max(0, min(255, int((opts or {}).get("slot", self.cfg["image"].get("slot", 0)))))
        if not path or not os.path.exists(path):
            return {"ok": False, "error": "Chưa chọn tệp ảnh hợp lệ."}
        with self._lock:
            self.cfg["image"].update(path=path, fit=fit, rotate=rotate, quality=quality, slot=slot)
            self.cfg["mode"] = RL.MODE_SLOT
            self.cfg["mode_index"] = slot
            self._mb_draft.update(mode=RL.MODE_SLOT, mode_index=slot, image_path=path, image_fit=fit, image_rotate=rotate)
        self._save_cfg()

        def job():
            self._upload_progress = {"target": "mb", "pct": 0.05, "active": True, "msg": f"Đang nạp ảnh vào ô {slot}..."}
            try:
                self.live_runner.stop()
                self.slideshow.stop()
                if not self.lcd_dev.is_open:
                    self.lcd_dev.open(self.cfg.get("pid") or None, need_bulk=True)
                with Image.open(path) as im:
                    prepped = RL.prepare_image(im, fit, rotate)
                    jpg = RL.encode_jpeg(prepped, quality)
                    UX.save_thumb("slot", slot, prepped)
                self.lcd_dev.upload_jpeg(
                    jpg, slot, show=True,
                    progress=lambda p: self._upload_progress.update(pct=float(p)),
                )
                with self._render_lock:
                    self._thumb_cache.pop(("mb", "slot", slot), None)
                self._upload_progress = {"target": "mb", "pct": 1.0, "active": False, "msg": f"Đã nạp vào ô ảnh {slot}."}
                self._log(f"Đã nạp ảnh vào ô {slot}.")
            except Exception as e:
                self._upload_progress = {"target": "mb", "pct": 0.0, "active": False, "msg": f"Lỗi: {e}"}
                self._log(f"Nạp ảnh màn chính lỗi: {e}")

        threading.Thread(target=job, daemon=True, name="MbUpload").start()
        return {"ok": True}

    def mb_lcd_delete_slot(self, slot):
        slot = max(0, min(255, int(slot)))
        try:
            if not self.lcd_dev.is_open:
                self.lcd_dev.open(self.cfg.get("pid") or None, need_bulk=False)
            self.live_runner.stop()
            self.lcd_dev.delete_slot(slot)
            tf = UX.thumb_file("slot", slot)
            if os.path.exists(tf):
                try:
                    os.remove(tf)
                except OSError:
                    pass
            with self._render_lock:
                self._thumb_cache.pop(("mb", "slot", slot), None)
            return {"ok": True, "used_slots": UX.used_slots()}
        except Exception as e:
            return {"ok": False, "error": str(e)}

    def mb_lcd_clear_slots(self):
        slots = UX.used_slots()
        if not slots:
            return {"ok": True, "used_slots": []}
        try:
            if not self.lcd_dev.is_open:
                self.lcd_dev.open(self.cfg.get("pid") or None, need_bulk=False)
            self.live_runner.stop()
            self.lcd_dev.delete_slots(slots)
            for s in slots:
                tf = UX.thumb_file("slot", s)
                if os.path.exists(tf):
                    try:
                        os.remove(tf)
                    except OSError:
                        pass
            with self._render_lock:
                self._thumb_cache.clear()
            return {"ok": True, "used_slots": UX.used_slots()}
        except Exception as e:
            return {"ok": False, "error": str(e)}

    # ------------------------------------------------------------ SSD --
    def _ssd_reader(self):
        try:
            import sensor_lhm
            r = sensor_lhm._reader          # chi dung reader da co (do man 5"/quat tao), khong tu tao lien tuc
            return r if (r is not None and r.ok) else None
        except Exception:
            return None

    def _ssd_need(self):
        if self._ssd_watch:
            return True
        ap = _ensure_ssd_cfg(self.applied)
        if ap.get("alert_on"):
            return True
        rows = (self.cfg.get("live") or {}).get("rows") or []
        if int(self.cfg.get("mode", -1)) == RL.MODE_HWMON and any("SSD / " in str(r.get("sensor", "")) + str(r.get("alt_sensor", "")) for r in rows):
            return True
        fc = fan_mb.fill_cfg(self.applied)
        if any(c.get("mode") == "curve" and c.get("source") == "ssd" for c in fc.get("channels", {}).values()):
            return True
        # Màn TURZX có widget nhiệt SSD -> cần đọc ổ cứng
        return bool((self.applied.get("turzx") or {}).get("enabled", True))

    # ------------------------------------------------------------ RAM / SMBus --
    LCD_MODE_NAMES = ["Tắt màn", "Hình nền", "Ảnh của bạn", "Animation", "Thông số"]

    @staticmethod
    def _is_ram_temp_sensor(key):
        k = str(key or "")
        if "RAM nóng nhất" in k:
            return True
        return "RAM / " in k and not k.rstrip().endswith(("Load", "Used", "Available"))

    def _ram_reasons(self):
        """Cac tac vu co the can doc SMBus (nhiet tung thanh RAM). Chi doc khi it nhat 1 muc 'on'."""
        out = []
        # 1. Man 5" che do Thong so co dong nhiet RAM
        mode = int(self.cfg.get("mode", -1))
        lv = self.cfg.get("live") or {}
        rows = [r for r in (lv.get("rows") or []) if self._is_ram_temp_sensor(r.get("sensor"))]
        if mode != RL.MODE_HWMON:
            nm = self.LCD_MODE_NAMES[mode] if 0 <= mode < len(self.LCD_MODE_NAMES) else "khác"
            out.append({"key": "lcd", "on": False, "why": f"Màn đang ở chế độ {nm}"})
        elif str(lv.get("source", "lhm")) == "hwinfo":
            out.append({"key": "lcd", "on": False, "why": "Màn đang lấy số từ HWiNFO (HWiNFO tự đọc)"})
        elif rows:
            lbl = (rows[0].get("label") or "").strip() or "RAM"
            out.append({"key": "lcd", "on": True, "why": f'Dòng "{lbl}" đang hiện trên màn'})
        else:
            out.append({"key": "lcd", "on": False, "why": "Không có dòng nhiệt RAM nào trên màn"})
        # 2. Live Telemetry (trang chu + duoi anh main) khi cua so dang mo
        view = self._ui_view[0]
        if self._hidden:
            out.append({"key": "live", "on": False, "why": "Cửa sổ đang thu xuống khay"})
        elif view in ("home", "mb"):
            out.append({"key": "live", "on": True, "why": "Ô nhiệt RAM ở trang chủ và dưới ảnh main, cửa sổ đang mở"})
        else:
            out.append({"key": "live", "on": False, "why": "Đang ở trang card đồ hoạ"})
        # 3. Tab RAM
        tab = (not self._hidden) and self._ui_view == ("mb", "ram")
        out.append({"key": "tab", "on": tab, "why": "Đang mở tab này" if tab else "Chỉ đọc khi mở tab"})
        # 4. Quat chay theo nhiet RAM (ban da ap dung)
        fc = fan_mb.fill_cfg(self.applied)
        fans = [fan_mb.channel_name(cid, c) for cid, c in fc.get("channels", {}).items()
                if c.get("mode") == "curve" and c.get("source") == "ram"]
        out.append({"key": "fan", "on": bool(fans),
                    "why": (", ".join(fans) + " đang chạy theo nhiệt RAM") if fans else "Không có quạt nào chọn nguồn RAM"})
        # 5. Màn TURZX 5.2" có widget nhiệt RAM từng thanh
        t_on = bool((self.applied.get("turzx") or {}).get("enabled", True))
        out.append({"key": "turzx", "on": t_on,
                    "why": 'Màn TURZX 5.2" đang bật' if t_on else 'Màn TURZX đang tắt'})
        return out

    def _ram_guard(self, r):
        reasons = self._ram_reasons()
        need = any(x["on"] for x in reasons)
        if hasattr(r, "set_ram_active"):
            r.set_ram_active(need)
        if need != self._ram_on:
            names = {"lcd": 'màn 5"', "live": "Live Telemetry", "tab": "tab RAM", "fan": "quạt",
                     "turzx": 'màn TURZX 5.2"'}
            if need:
                why = ", ".join(names[x["key"]] for x in reasons if x["on"])
                self._log(f"SMBus: bắt đầu đọc nhiệt RAM (vì {why}).")
            elif self._ram_on is not None:
                self._log("SMBus: ngừng đọc nhiệt RAM (không còn tác vụ nào cần).")
            self._ram_on = need

    def _ram_procs_tick(self):
        # danh sach app an RAM: chi khi dang mo tab RAM, 6s/lan (lay tu Windows, khong qua SMBus)
        if self._ui_view == ("mb", "ram") and not self._hidden and time.monotonic() - self._ram_procs_ts > 6:
            self._ram_procs_ts = time.monotonic()
            self._ram_procs = _top_mem_procs(5)

    def ui_state(self, view, sub=""):
        self._ui_view = (str(view or ""), str(sub or ""))
        if self._ui_view == ("mb", "ram"):
            self._ram_procs_ts = 0.0
            threading.Thread(target=self._ram_procs_tick, daemon=True).start()
        r = self._ssd_reader()
        if r is not None:
            try:
                self._ram_guard(r)        # ap ngay, khoi cho vong 2s
            except Exception:
                pass
        return {"ok": True}

    def _ram_tel(self):
        if self._hidden or self._ui_view != ("mb", "ram"):
            return None
        out = {"sticks": [], "mem": None, "procs": list(self._ram_procs), "reasons": self._ram_reasons(),
               "ago": None, "ms": None, "interval": 10, "active": False}
        r = self._ssd_reader()
        if r is not None and hasattr(r, "ram_snapshot"):
            out.update(r.ram_snapshot())
        else:
            out["error"] = "Chưa đọc được cảm biến (cần LHM + quyền Administrator)."
        try:
            import psutil
            vm = psutil.virtual_memory()
            out["mem"] = {"total": vm.total, "used": vm.total - vm.available, "avail": vm.available}
        except Exception:
            pass
        return out

    def _diag_after_start(self):
        try:
            import sensor_lhm as SL
            r = SL._reader
            if r is None:
                self._log("Chẩn đoán (20s): chưa có bộ đọc LHM nào được tạo.")
            else:
                vals = r.read()
                cpu = [k for k in vals if k.startswith("CPU / ")]
                ram = [k for k in vals if k.startswith("RAM / ") and vals[k][1] == "°C"]
                self._log(f"Chẩn đoán (20s): LHM ok={r.ok} lỗi={r.error or '-'} · CPU {len(cpu)} giá trị · "
                          f"nhiệt RAM {len(ram)} thanh (SMBus {'bật' if getattr(r, 'ram_active', False) else 'tắt'}) · "
                          f"SuperIO quạt: {'có' if getattr(r, '_sio', None) is not None else 'không'}")
            self._log(f"Chẩn đoán (20s): quạt đọc được {len(self._fan_snap)} kênh · GPU NVML: "
                      f"{'có số' if (self._gpu_sample or {}).get('temp') is not None else 'chưa có số'}")
        except Exception as e:
            self._log(f"Chẩn đoán (20s) lỗi: {e}")

    def _sensor_guard_loop(self):
        t_start = time.monotonic()
        diag_done = False
        while not self._quitting:
            if not diag_done and time.monotonic() - t_start > 20:
                diag_done = True
                self._diag_after_start()
            try:
                self._ram_procs_tick()
                r = self._ssd_reader()
                if r is not None:
                    self._ram_guard(r)
                if r is not None:
                    need = self._ssd_need()
                    r.set_storage(SSD_READ_INTERVAL if need else 0)
                    if need != self._ssd_on:
                        self._ssd_on = need
                        if need:
                            self._log(f"SSD: bắt đầu đọc ổ cứng (mỗi {SSD_READ_INTERVAL:g}s).")
                        else:
                            self._log("SSD: ngừng đọc ổ cứng (không còn mục nào cần).")
                    if need:
                        self._ssd_check_alert(r)
            except Exception as e:
                self._log(f"Bộ đọc cảm biến (SSD/RAM) lỗi: {e}")
            time.sleep(2.0)

    def _ssd_check_alert(self, r):
        ap = _ensure_ssd_cfg(self.applied)
        if not ap.get("alert_on"):
            return
        thr = float(ap.get("alert_c", 70))
        for d in r.storage_snapshot(with_hist=False)["drives"]:
            t = d.get("temp")
            if t is None:
                continue
            if t >= thr and not self._ssd_alerted.get(d["id"]):
                self._ssd_alerted[d["id"]] = True
                msg = f"SSD nóng: {d['name']} đang {t:.0f}°C (ngưỡng {thr:.0f}°C)."
                self._log(msg)
                if self.on_notify_cb:
                    self.on_notify_cb(msg)
            elif t <= thr - 3:
                self._ssd_alerted.pop(d["id"], None)

    def ssd_watch(self, on):
        self._ssd_watch = bool(on)
        r = self._ssd_reader()
        if r is not None and on:
            r.set_storage(SSD_READ_INTERVAL)
            if not r.storage_ts:
                r._st_once.set()
        return {"ok": r is not None, "error": None if r is not None else "Chưa đọc được cảm biến (cần LHM + quyền Administrator)."}

    def ssd_save(self, patch):
        with self._lock:
            s = _ensure_ssd_cfg(self.cfg)
            if isinstance(patch, dict):
                s.update(patch)
            _ensure_ssd_cfg(self.cfg)
            if isinstance(patch, dict) and "sel" in patch:      # chon o: chi la giao dien
                _ensure_ssd_cfg(self.applied)["sel"] = s["sel"]
        self._save_cfg()
        return {"ok": True, "ssd": copy.deepcopy(_ensure_ssd_cfg(self.cfg))}

    def ssd_apply(self):
        self._commit("ssd")
        self._ssd_alerted.clear()
        self._save_cfg()
        self._log("Đã áp dụng cài đặt SSD.")
        return {"ok": True}

    def _ssd_tel(self):
        if not self._ssd_watch:
            return None
        r = self._ssd_reader()
        if r is None:
            return {"drives": [], "error": "Chưa đọc được cảm biến (cần LHM + quyền Administrator)."}
        return r.storage_snapshot(with_hist=True)

    # ------------------------------------------------------------ actions: Main LED --
    def led_temp_defaults(self, source):
        """Mac dinh nguong/mau goi y khi doi nguon nhiet LED main."""
        try:
            return aura_mb.led_temp_defaults(source)
        except Exception as e:
            return {"ok": False, "error": str(e)}

    def led_presets(self):
        """Danh sach preset LED main (chi doc)."""
        try:
            return aura_mb.led_presets()
        except Exception as e:
            return {"ok": False, "presets": [], "error": str(e)}

    def led_apply_preset(self, preset_id):
        """Ap preset vao ban NHAP (cfg) nhu mb_led_save / ram_led_save; chua ghi phan cung."""
        p = aura_mb.PRESET_BY_ID.get(str(preset_id or ""))
        if not p:
            return {"ok": False, "error": f"Mẫu LED không hợp lệ: {preset_id!r}"}
        try:
            with self._lock:
                m = aura_mb.fill_cfg(self.cfg)
                rl = ene_dram.fill_cfg(self.cfg)
                m["sync"] = True
                m["all"]["mode"] = p["mode"]
                if p.get("color"):
                    m["all"]["color"] = p["color"]
                if p["id"] == "water_temp":
                    d = aura_mb.led_temp_defaults("water")
                    m["temp"]["source"] = "water"
                    m["temp"]["t_low"] = d["t_low"]
                    m["temp"]["t_high"] = d["t_high"]
                    m["temp"]["colors"] = list(d["colors"])
                rl["sync_mb"] = True
                rl["enabled"] = True
                rl["speed"] = ene_dram.SYNC_TEMPO_SPEED   # nhip RAM khop main
                m = aura_mb.fill_cfg(self.cfg)
                rl = ene_dram.fill_cfg(self.cfg)
            self._save_cfg()
            return {"ok": True, "mb_led": copy.deepcopy(m), "ram_led": copy.deepcopy(rl)}
        except Exception as e:
            return {"ok": False, "error": str(e)}

    def mb_led_save(self, patch):
        with self._lock:
            m = aura_mb.fill_cfg(self.cfg)
            if isinstance(patch, dict):
                for k, v in patch.items():
                    if k == "all" and isinstance(v, dict):
                        m["all"].update(v)
                    elif k == "temp" and isinstance(v, dict):
                        m["temp"].update(v)
                    elif k == "ports" and isinstance(v, dict):
                        for pid, pv in v.items():
                            if pid in m["ports"] and isinstance(pv, dict):
                                m["ports"][pid].update(pv)
                    else:
                        m[k] = v
            if isinstance(patch, dict) and "sel" in patch:
                aura_mb.fill_cfg(self.applied)["sel"] = patch["sel"]
        self._save_cfg()
        return {"ok": True, "mb_led": copy.deepcopy(aura_mb.fill_cfg(self.cfg))}

    def mb_led_apply(self, only_id=None):
        """Áp LED main (bản đã áp dụng) + luôn áp LED RAM theo ram_led đã commit."""
        only_id = str(only_id).strip() if only_id not in (None, "") else None
        err = None
        with self._led_guard():
            with self._lock:
                draft = copy.deepcopy(aura_mb.fill_cfg(self.cfg))
                if only_id and only_id not in draft.get("ports", {}):
                    return {"ok": False, "error": "Cổng không hợp lệ."}
                prev_mb = copy.deepcopy(aura_mb.fill_cfg(self.applied))
                cand_ram = copy.deepcopy(self.cfg.get("ram_led", {}))
                if only_id and not draft.get("sync"):
                    cand = copy.deepcopy(prev_mb)
                    cand["sel"] = draft.get("sel", cand.get("sel"))
                    cand["ports"][only_id] = copy.deepcopy(draft["ports"][only_id])
                    if cand["ports"][only_id].get("mode") in (aura_mb.TEMP_MODE, aura_mb.PRISM_MODE):
                        cand["temp"] = copy.deepcopy(draft.get("temp") or cand.get("temp"))
                    cand["sync"] = False
                else:
                    cand = copy.deepcopy(draft)
                cand = aura_mb.fill_cfg({"mb_led": cand})
                sync_changed = bool(prev_mb.get("sync")) != bool(cand.get("sync"))
            if getattr(self.mb_temp, "running", False):
                self.mb_temp.stop()
            only_group = [only_id] if (only_id and not cand.get("sync") and not sync_changed) else None
            main_ok = False
            try:
                self.aura.apply_cfg(cand, only=only_group)
                main_ok = True
            except Exception as e:
                err = str(e)
                self._log(f"Áp dụng đèn ARGB main lỗi: {e}")
            ram_err = None
            if main_ok:
                with self._lock:
                    self.applied["mb_led"] = cand
                    cand_applied = copy.deepcopy(self.applied)
                    cand_applied["ram_led"] = cand_ram
                ram_err = self._apply_ram_led_hw(cand_applied)
                if ram_err is None:
                    with self._lock:
                        self.applied["ram_led"] = copy.deepcopy(cand_ram)
                    self._log("Đã áp dụng đèn ARGB main.")
            m_run = cand if main_ok else prev_mb
            if self._mb_led_need_run(m_run) and not getattr(self, "_quitting", False):
                try:
                    self.mb_temp.start()
                except Exception as e:
                    self._log(f"LED main phần mềm chưa chạy lại: {e}")
        if main_ok:
            self._save_cfg()
        if err:
            res = {"ok": False, "error": err}
            if ram_err:
                res["ram_error"] = ram_err
            return res
        if not main_ok:
            return {"ok": False, "error": err or "Không áp dụng được đèn ARGB main."}
        res = {"ok": True}
        if ram_err:
            res["error"] = ram_err
        try:
            dl = bool(aura_mb.windows_dynamic_lighting())
        except Exception:
            dl = False
        res["dynamic_lighting"] = dl
        if dl:
            with self._lock:
                warn = not getattr(self, "_dl_warned", False)
                self._dl_warned = True
            if warn:
                self._log("Windows Dynamic Lighting đang bật cho bộ Aura, có thể giành quyền điều khiển LED main với Astryx.")
        return res

    def mb_led_all_off(self):
        """Đặt nháp tắt mọi cổng main + tắt LED RAM (nháp effect=off và phần cứng ngay)."""
        try:
            with self._lock:
                m = aura_mb.fill_cfg(self.cfg)
                for p in m["ports"].values():
                    p["off"] = True
                ene_dram.fill_cfg(self.cfg)["effect"] = "off"
            self._save_cfg()
            ram_err = None
            if ene_dram.fill_cfg(self.cfg).get("enabled"):
                try:
                    self.ram_led.off()
                except Exception as e:
                    ram_err = str(e)
                    self._log(f"Tắt LED RAM lỗi: {e}")
            res = {"ok": True, "mb_led": copy.deepcopy(aura_mb.fill_cfg(self.cfg)),
                   "ram_led": copy.deepcopy(ene_dram.fill_cfg(self.cfg))}
            if ram_err:
                res["error"] = ram_err
            return res
        except Exception as e:
            return {"ok": False, "error": str(e)}

    # ------------------------------------------------------------ actions: RAM LED --
    def _ram_temp_color(self):
        s = self._mb_temp_sample
        return s.get("color") if isinstance(s, dict) else None

    def _apply_ram_led_hw(self, applied=None):
        """Áp LED RAM theo self.applied. Lỗi phần cứng: chỉ ghi log, trả chuỗi lỗi."""
        try:
            cfg = self.applied if applied is None else applied
            res = ene_dram.resolve(cfg, temp_color=self._ram_temp_color())
            if not res.get("enabled"):
                return None
            if res["effect"] == "off":
                self.ram_led.off()
            else:
                self.ram_led.apply(res["effect"], [res["color"]], res["speed"], res["brightness"])
            return None
        except Exception as e:
            self._log(f"LED RAM lỗi: {e}")
            return str(e)

    def _connect_and_restore_ram_led(self):
        if not ene_dram.fill_cfg(self.applied).get("enabled"):
            return
        try:
            err = self._apply_ram_led_hw()
            if err is None:
                self._log("Đã khôi phục LED RAM.")
        except Exception as e:
            self._log(f"LED RAM chưa sẵn sàng: {e}")

    def ram_led_info(self):
        """Quét thiết bị LED RAM ENE (chỉ đọc). Trả {ok, sticks:[{addr,name,leds}], error}."""
        try:
            found = self.ram_led.detect()
            if not found:
                return {"ok": False, "sticks": [],
                        "error": "Không tìm thấy LED RAM ENE (AUDA/AUMA) trên SMBus."}
            sticks = [{"addr": int(s["addr"]), "name": str(s["name"]), "leds": int(s["leds"])}
                      for s in found]
            return {"ok": True, "sticks": sticks, "error": ""}
        except Exception as e:
            self._log(f"Quét LED RAM lỗi: {e}")
            return {"ok": False, "sticks": [], "error": str(e)}

    def ram_led_save(self, patch):
        """Chỉ sửa nháp ram_led (chưa ghi phần cứng); áp dụng khi bấm Áp dụng LED main."""
        try:
            with self._lock:
                m = ene_dram.fill_cfg(self.cfg)
                if isinstance(patch, dict):
                    for k in ene_dram.FIELDS:
                        if k in patch:
                            m[k] = patch[k]
                m = ene_dram.fill_cfg(self.cfg)
            self._save_cfg()
            return {"ok": True, "ram_led": copy.deepcopy(m)}
        except Exception as e:
            return {"ok": False, "error": str(e)}

    def mb_led_identify(self, pid):
        m = aura_mb.fill_cfg(self.cfg)
        p = m["ports"].get(pid)
        if not p:
            return {"ok": False, "error": "Cổng không hợp lệ."}
        ch = int(p.get("ch", aura_mb.PORT_BY_ID[pid]["ch"]))
        lk = self._identify_guard()
        if not lk.acquire(blocking=False):
            return {"ok": False, "error": "Đang nháy thử, chờ xong rồi thử lại."}

        def job():
            err = None
            applied_m = None
            try:
                with self._lock:
                    applied_m = copy.deepcopy(aura_mb.fill_cfg(self.applied))
                with self._led_guard():
                    if getattr(self.mb_temp, "running", False):
                        self.mb_temp.stop()
                    try:
                        self.aura.identify(ch)
                    except Exception as e:
                        err = e
                    try:
                        self.aura.apply_cfg(applied_m, commit=False)
                    except Exception as e:
                        err = err or e
            except Exception as e:
                err = err or e
            finally:
                try:
                    if applied_m is None:
                        with self._lock:
                            applied_m = aura_mb.fill_cfg(self.applied)
                    if self._mb_led_need_run(applied_m) and not getattr(self, "_quitting", False):
                        self.mb_temp.start()
                except Exception:
                    pass
                lk.release()
            if err:
                self._log(f"Nháy thử lỗi: {err}")

        try:
            threading.Thread(target=job, daemon=True, name="AuraIdentify").start()
        except Exception as e:
            lk.release()
            self._log(f"Nháy thử lỗi: {e}")
            return {"ok": False, "error": str(e)}
        return {"ok": True}

    def mb_led_detect(self):
        try:
            with self._led_guard():
                with self._lock:
                    m = copy.deepcopy(aura_mb.fill_cfg(self.applied))
                err = None
                ok = False
                if getattr(self.mb_temp, "running", False):
                    self.mb_temp.stop()
                try:
                    self.aura.close()
                    self.aura.open()
                    self.aura.sync_cfg(m)
                    need_run = self._mb_led_need_run(m)
                    has_any = m.get("sync") or any(
                        p.get("plug") != "none" for p in m.get("ports", {}).values())
                    if has_any or need_run:
                        self.aura.apply_cfg(m, commit=False)
                    with self._lock:
                        self.applied["mb_led"] = m
                    ok = True
                except Exception as e:
                    err = e
                finally:
                    if self._mb_led_need_run(m) and not getattr(self, "_quitting", False):
                        try:
                            self.mb_temp.start()
                        except Exception:
                            pass
                if not ok:
                    raise err
                self._save_cfg()
                return {"ok": True, "n_argb": self.aura.n_argb}
        except Exception as e:
            return {"ok": False, "error": str(e)}

    # ------------------------------------------------------------ actions: Main Fan --
    def mb_fan_save(self, patch, apply_now=False):
        with self._lock:
            fc = fan_mb.fill_cfg(self.cfg)
            if isinstance(patch, dict):
                for k, v in patch.items():
                    if k == "channels" and isinstance(v, dict):
                        for cid, cv in v.items():
                            if cid in fc["channels"] and isinstance(cv, dict):
                                fc["channels"][cid].update(cv)
                    else:
                        fc[k] = v
            fan_mb.fill_cfg(self.cfg)
            # Tuỳ chọn giao diện / tên gọi: không đụng phần cứng → lưu thẳng, khỏi chờ Áp dụng
            if isinstance(patch, dict):
                af = fan_mb.fill_cfg(self.applied)
                for k in ("sel", "hide_zero", "restore_on_exit"):
                    if k in patch:
                        af[k] = copy.deepcopy(patch[k])
                for cid, cv in (patch.get("channels") or {}).items():
                    if cid in af["channels"] and isinstance(cv, dict):
                        for k in ("label", "spot"):
                            if k in cv:
                                af["channels"][cid][k] = cv[k]
        if apply_now:
            self._commit("mb_fan")
            self._commit("water")
            self.fan_runner.apply_now()
        self._save_cfg()
        return {"ok": True, "mb_fan": copy.deepcopy(fan_mb.fill_cfg(self.cfg))}

    def mb_fan_apply_preset(self, key, cid=None):
        preset = next((p for p in fan_mb.PRESETS if p[0] == key), None)
        if not preset:
            return {"ok": False, "error": "Hồ sơ không tồn tại."}
        _, _, pts = preset
        with self._lock:
            fc = fan_mb.fill_cfg(self.cfg)
            fc["preset"] = key
            targets = [str(cid)] if cid is not None else list(fc["channels"].keys())
            for k in targets:
                c = fc["channels"].get(k)
                if not c:
                    continue
                if pts is None:
                    c["mode"] = "bios"
                else:
                    c["mode"] = "curve"
                    floor = int(c.get("min_pct", fan_mb.PUMP_MIN_DEFAULT)) if c.get("pump") else 0
                    c["points"] = [[t, max(floor, p)] for t, p in pts]
            fan_mb.fill_cfg(self.cfg)
        return {"ok": True, "mb_fan": copy.deepcopy(fan_mb.fill_cfg(self.cfg))}

    def mb_fan_apply_all(self):
        self._commit("mb_fan")
        self._commit("water")
        if not self.fan_runner.running:
            self.fan_runner.start()
        else:
            self.fan_runner.apply_now()
        self._save_cfg()
        return {"ok": True}

    def mb_fan_restore_all(self):
        with self._lock:
            fc = fan_mb.fill_cfg(self.cfg)
            fc["preset"] = "bios"
            for c in fc["channels"].values():
                c["mode"] = "bios"
        return {"ok": True, "mb_fan": copy.deepcopy(fan_mb.fill_cfg(self.cfg))}

    def mb_fan_identify(self, cid):
        try:
            self.fan_runner.identify(int(cid), pct=75, secs=3.0)
            return {"ok": True}
        except Exception as e:
            return {"ok": False, "error": str(e)}

    def mb_fan_redetect(self):
        self.fan_runner.redetect()
        return {"ok": True}

    # ------------------------------------------------------------ actions: VGA LCD --
    def _gpu_legacy_error(self, what="điều khiển màn/LED card AORUS"):
        return {"ok": False, "error": f'Đã bỏ {what} trên máy này; dùng tab màn TURZX 5.2".'}

    def vga_lcd_save(self, patch):
        with self._lock:
            gc_cfg = _ensure_gpu_cfg(self.cfg)
            if isinstance(patch, dict):
                gc_cfg.update(patch)
            if "override" in (patch or {}):
                self._vga_draft_override = patch["override"]
        self._save_cfg()
        return {"ok": True, "gpu": copy.deepcopy(_ensure_gpu_cfg(self.cfg))}

    def vga_lcd_set_mode(self, mode):
        return self._gpu_legacy_error()
        mode = max(0, min(7, int(mode)))
        with self._lock:
            gc_cfg = _ensure_gpu_cfg(self.cfg)
            gc_cfg["lcd_mode"] = mode
            self._vga_draft_override = None
        self._commit("gpu_lcd")
        self._save_cfg()
        try:
            self._ensure_gpu()
            self.gpu.set_mode(mode)
            self._vga_lcd_on = True
            return {"ok": True, "lcd_mode": mode}
        except Exception as e:
            return {"ok": False, "error": str(e)}

    def vga_lcd_power(self, on):
        return self._gpu_legacy_error()
        try:
            self._ensure_gpu()
            self.gpu.power(bool(on))
            self._vga_lcd_on = bool(on)
            return {"ok": True, "on": bool(on)}
        except Exception as e:
            return {"ok": False, "error": str(e)}

    def vga_lcd_apply_dash(self, mask, interval):
        return self._gpu_legacy_error()
        mask = int(mask) & 0xFF
        interval = max(1, min(60, int(interval)))
        with self._lock:
            gc_cfg = _ensure_gpu_cfg(self.cfg)
            gc_cfg["dash_mask"] = mask
            gc_cfg["dash_interval"] = interval
        self._commit("gpu_lcd")
        self._save_cfg()
        try:
            self._ensure_gpu()
            self.gpu.set_dashboard(mask, interval)
            self.gpu.save()
            return {"ok": True}
        except Exception as e:
            return {"ok": False, "error": str(e)}

    def vga_lcd_set_feed(self, on):
        return self._gpu_legacy_error()
        on = bool(on)
        with self._lock:
            _ensure_gpu_cfg(self.cfg)["feed"] = on
        self._commit("gpu_lcd")
        self._save_cfg()
        try:
            if on:
                self._ensure_gpu()
                self.gpu_sampler.stop()
                self.gpu_feed.start()
            else:
                self.gpu_feed.stop()
                if not self._hidden and not self.gpu_sampler.running:
                    self.gpu_sampler.start()
            return {"ok": True, "feed": on}
        except Exception as e:
            return {"ok": False, "error": str(e)}

    def vga_lcd_apply_carousel(self, modes, interval):
        return self._gpu_legacy_error()
        ms = [int(m) for m in (modes or []) if 0 <= int(m) <= 6] or [0]
        iv = max(1, min(60, int(interval)))
        with self._lock:
            gc_cfg = _ensure_gpu_cfg(self.cfg)
            gc_cfg["carousel"] = ms
            gc_cfg["carousel_interval"] = iv
            gc_cfg["lcd_mode"] = 7
        self._commit("gpu_lcd")
        self._save_cfg()
        try:
            self._ensure_gpu()
            self.gpu.set_carousel(ms, iv)
            self.gpu.set_mode(7)
            return {"ok": True}
        except Exception as e:
            return {"ok": False, "error": str(e)}

    def vga_lcd_pick_file(self, kind):
        if kind == "gif":
            p = self.pick_file("Chọn ảnh động GIF cho màn VGA", ("Ảnh động GIF (*.gif)", "Tất cả (*.*)"))
        else:
            p = self.pick_file("Chọn ảnh tĩnh cho màn VGA", ("Ảnh (*.png;*.jpg;*.jpeg;*.bmp;*.webp)", "Tất cả (*.*)"))
        if not p:
            return {"ok": False, "cancelled": True}
        with self._lock:
            gc_cfg = _ensure_gpu_cfg(self.cfg)
            if kind == "gif":
                gc_cfg["gif"] = p
                self._vga_draft_override = "gif"
            else:
                gc_cfg["image"] = p
                self._vga_draft_override = "image"
        self._save_cfg()
        return {"ok": True, "path": p, "name": os.path.basename(p)}

    def vga_lcd_upload(self, kind, opts=None):
        return self._gpu_legacy_error()
        opts = opts or {}
        gc_cfg = _ensure_gpu_cfg(self.cfg)
        with self._lock:
            if kind == "image":
                if opts.get("path"):
                    gc_cfg["image"] = opts["path"]
                if opts.get("fit"):
                    gc_cfg["fit"] = opts["fit"]
                gc_cfg["lcd_mode"] = 3
            elif kind == "text":
                if "text" in opts:
                    gc_cfg["text"] = str(opts["text"])
                if "text_size" in opts:
                    gc_cfg["text_size"] = int(opts["text_size"])
                if "rainbow" in opts:
                    gc_cfg["rainbow"] = bool(opts["rainbow"])
                gc_cfg["lcd_mode"] = 4
            elif kind == "gif":
                if opts.get("path"):
                    gc_cfg["gif"] = opts["path"]
                if opts.get("fit"):
                    gc_cfg["fit"] = opts["fit"]
                if opts.get("gif_max_frames"):
                    gc_cfg["gif_max_frames"] = int(opts["gif_max_frames"])
                gc_cfg["lcd_mode"] = 5
            self._vga_draft_override = None
        self._commit("gpu_lcd")
        self._save_cfg()

        def job():
            self._upload_progress = {"target": "vga", "pct": 0.03, "active": True, "msg": "Đang nạp lên màn VGA..."}
            try:
                self._ensure_gpu()
                cb = lambda p: self._upload_progress.update(pct=float(p))
                if kind == "image":
                    path = gc_cfg.get("image", "")
                    if not path or not os.path.exists(path):
                        raise RuntimeError("Chưa chọn tệp ảnh tĩnh.")
                    with Image.open(path) as im:
                        self.gpu.upload_image(im, gc_cfg.get("fit", "cover"), progress=cb)
                elif kind == "text":
                    self.gpu.upload_text(
                        gc_cfg.get("text", "AORUS"),
                        int(gc_cfg.get("text_size", 40)),
                        bool(gc_cfg.get("rainbow", True)),
                        progress=cb,
                    )
                elif kind == "gif":
                    path = gc_cfg.get("gif", "")
                    if not path or not os.path.exists(path):
                        raise RuntimeError("Chưa chọn tệp GIF.")
                    self.gpu.upload_gif(
                        path,
                        gc_cfg.get("fit", "cover"),
                        int(gc_cfg.get("gif_max_frames", 120)),
                        progress=cb,
                    )
                self._upload_progress = {"target": "vga", "pct": 1.0, "active": False, "msg": "Đã nạp lên màn VGA."}
            except Exception as e:
                self._upload_progress = {"target": "vga", "pct": 0.0, "active": False, "msg": f"Lỗi: {e}"}
                self._log(f"Nạp lên màn VGA lỗi: {e}")

        threading.Thread(target=job, daemon=True, name="VgaUpload").start()
        return {"ok": True}

    def vga_lcd_save_flash(self):
        return self._gpu_legacy_error()
        try:
            self._ensure_gpu()
            self.gpu.save()
            return {"ok": True}
        except Exception as e:
            return {"ok": False, "error": str(e)}

    def vga_lcd_recover(self):
        return self._gpu_legacy_error()
        def job():
            self._upload_progress = {"target": "vga", "pct": 0.25, "active": True, "msg": "Đang khôi phục màn VGA..."}
            try:
                self._ensure_gpu()
                self.gpu.recover()
                with self._lock:
                    _ensure_gpu_cfg(self.cfg)["lcd_mode"] = 0
                self._commit("gpu_lcd")
                self._save_cfg()
                self._upload_progress = {"target": "vga", "pct": 1.0, "active": False, "msg": "Đã khôi phục màn VGA."}
            except Exception as e:
                self._upload_progress = {"target": "vga", "pct": 0.0, "active": False, "msg": f"Lỗi: {e}"}

        threading.Thread(target=job, daemon=True, name="VgaRecover").start()
        return {"ok": True}

    def vga_ctl_info(self):
        reason = "Chỉ có ở bản Rust"
        return {
            "ok": True,
            "led": {"supported": False, "reason": reason, "firmware": None,
                    "count": 0, "verified": False},
            "fan": {"supported": False, "reason": reason, "count": 0,
                    "min_pct": None, "max_pct": None, "pct": [], "rpm": []},
        }

    def vga_ctl_save(self, patch=None):
        with self._lock:
            old = _vga_cfg(self.cfg.get("vga"))
            vga = _vga_cfg(old, patch)
            try:
                persisted = self._persisted_cfg()
                persisted["vga"] = vga
                RL.save_config(persisted)
            except Exception as e:
                error = f"Lưu cấu hình VGA lỗi: {e}"
                self._log(error)
                return {"ok": False, "vga": old, "error": error}
            self.cfg["vga"] = vga
            return {"ok": True, "vga": copy.deepcopy(vga)}

    # ------------------------------------------------------------ actions: VGA LED --
    def vga_led_save(self, patch):
        with self._lock:
            gc_cfg = _ensure_gpu_cfg(self.cfg)
            if isinstance(patch, dict):
                for k, v in patch.items():
                    if k == "temp_led" and isinstance(v, dict):
                        gc_cfg["temp_led"].update(v)
                    else:
                        gc_cfg[k] = v
            _ensure_gpu_cfg(self.cfg)
        self._save_cfg()
        return {"ok": True, "gpu": copy.deepcopy(_ensure_gpu_cfg(self.cfg))}

    def _apply_vga_led_hw(self, save=True):
        gc_cfg = _ensure_gpu_cfg(self.applied)
        self._ensure_gpu()
        targets = TL.temp_targets(gc_cfg)
        per = GT.base_per_hw_from(gc_cfg)
        # For temp mode zones, persist cool color as Static fallback in flash
        for zi, hws, cols, br in targets:
            cool = GT.hex2rgb(cols[0] if cols else "#00a0ff")
            for hw in hws:
                per[hw] = (0x01, [cool], 3, int(br))
        self.gpu.rgb_apply_zones(per, save=save)
        if targets:
            if self.gpu_temp_led.running:
                self.gpu_temp_led.force = True
            else:
                self.gpu_temp_led.start()
        else:
            self.gpu_temp_led.stop()
        if self.on_tray_refresh_cb:
            self.on_tray_refresh_cb()

    def vga_led_apply(self):
        return self._gpu_legacy_error()
        try:
            self._commit("gpu_led")
            self._apply_vga_led_hw(save=True)
            self._save_cfg()
            self._log("Đã áp dụng đèn LED card đồ họa.")
            return {"ok": True}
        except Exception as e:
            self._log(f"Áp dụng LED VGA lỗi: {e}")
            return {"ok": False, "error": str(e)}

    def vga_led_all_off(self):
        """Chỉ đặt nháp: tắt cả 5 vùng. Phần cứng đổi khi bấm Áp dụng."""
        try:
            with self._lock:
                gc_cfg = _ensure_gpu_cfg(self.cfg)
                gc_cfg["rgb_sync"] = False
                for z in gc_cfg["rgb_zones"]:
                    z["off"] = True
            return {"ok": True, "gpu": copy.deepcopy(_ensure_gpu_cfg(self.cfg))}
        except Exception as e:
            return {"ok": False, "error": str(e)}

    def vga_led_identify(self, zi):
        return self._gpu_legacy_error()
        gc_cfg = _ensure_gpu_cfg(self.cfg)
        zmap = gc_cfg.get("rgb_zone_map") or [list(hw) for _, hw in G.RGB_UI_ZONES]
        zi = int(zi)
        if not (0 <= zi < len(zmap)):
            return {"ok": False, "error": "Vùng không hợp lệ."}
        hw = zmap[zi][0]

        def job():
            try:
                self._ensure_gpu()
                self.gpu.rgb_identify(hw)
                time.sleep(2.4)
                self._apply_vga_led_hw(save=False)
            except Exception as e:
                self._log(f"Nháy thử vùng LED VGA lỗi: {e}")

        threading.Thread(target=job, daemon=True, name="VgaIdentify").start()
        return {"ok": True}

    def vga_toggle_temp_led(self):
        return None
        if self.gpu_temp_led.running:
            self.gpu_temp_led.stop()
        else:
            if TL.temp_targets(_ensure_gpu_cfg(self.applied)):
                self.gpu_temp_led.start()
        if self.on_tray_refresh_cb:
            self.on_tray_refresh_cb()

    # ------------------------------------------------------------ actions: TURZX 5.2" --
    def turzx_info(self):
        try:
            info = self.turzx_runner.info()
            return {
                "ok": True,
                "connected": bool(info.get("connected")),
                "native": [720, 1280],
                "fps_max": TS.FPS_MAX,
                "video": bool(os.path.isfile(TS.DEFAULT_VIDEO_PATH)),
                "video_convert": TS.video_convert_available(),
                "error": str(info.get("error") or ""),
                "firmware": str(info.get("firmware") or ""),
                "mode": str(info.get("mode") or ""),
                "active": str(info.get("active") or ""),
                "state": str(info.get("state") or ""),
            }
        except Exception as e:
            return {"ok": False, "connected": False, "native": [720, 1280], "fps_max": TS.FPS_MAX,
                    "video": bool(os.path.isfile(TS.DEFAULT_VIDEO_PATH)),
                    "video_convert": TS.video_convert_available(), "error": str(e)}

    def turzx_save(self, patch):
        try:
            with self._lock:
                t = TS.fill_cfg(self.cfg)
                if isinstance(patch, dict):
                    if isinstance(patch.get("layouts"), dict):
                        for lid, layout in patch["layouts"].items():
                            if not isinstance(layout, dict):
                                continue
                            lid = str(lid)
                            prev = t["layouts"].get(lid) if isinstance(t.get("layouts"), dict) else None
                            norm = TS.normalize_layout(lid, layout)
                            if isinstance(prev, dict):
                                if "template" not in norm and prev.get("template"):
                                    norm["template"] = prev["template"]
                                if "rev" not in norm and "rev" in prev:
                                    norm["rev"] = prev["rev"]
                            norm["edited"] = True
                            t["layouts"][lid] = norm
                    for k in ("enabled", "brightness", "rotate", "fps", "active", "quota_state"):
                        if k in patch:
                            t[k] = patch[k]
                t = TS.fill_cfg(self.cfg)
            self._save_cfg()
            return {"ok": True, "turzx": copy.deepcopy(t)}
        except Exception as e:
            return {"ok": False, "error": str(e), "turzx": copy.deepcopy(self.cfg.get("turzx") or {})}

    def turzx_apply(self):
        try:
            with self._lock:
                t = TS.fill_cfg(self.cfg)
                layout = t["layouts"].get(t["active"])
                if layout is None:
                    return {"ok": False, "error": "Chưa có bố cục nào được chọn."}
                bg = layout.get("background") or {}
                if str(bg.get("type") or "") == "video":
                    val = str(bg.get("value") or "")
                    if val.lower().endswith(".mp4"):
                        if not TS.video_convert_available():
                            return {"ok": False, "error": "Chưa tìm thấy ffmpeg trong PATH để chuyển video .mp4."}
                        h264 = TS.ensure_h264(val, log=self._log)
                        if not h264:
                            return {"ok": False, "error": "Không chuyển được video .mp4 sang .h264."}
                        bg["value"] = h264
            self._commit("turzx")
            self._save_cfg()
            try:
                if not self.turzx_runner.running:
                    self.turzx_runner.start()
                else:
                    self.turzx_runner.restart()
            except Exception as e:
                self._log(f'Màn TURZX 5.2": {e}')
            self._log('Đã áp dụng cấu hình màn TURZX 5.2".')
            return {"ok": True}
        except Exception as e:
            self._log(f'Áp dụng màn TURZX 5.2" lỗi: {e}')
            return {"ok": False, "error": str(e)}

    def turzx_preview(self, layout_id=None):
        return TS.get_preview_png(self, layout_id)

    def turzx_sources(self):
        try:
            feed = self._get_turzx_feed()
            return feed.sources()
        except Exception as e:
            self._log(f'TURZX nguồn dữ liệu lỗi: {e}')
            return []

    def turzx_widget_types(self):
        return TS.widget_types()

    def turzx_templates(self):
        out = []
        for tpl in TS.templates():
            try:
                png = TS.render_template_thumb(self, tpl)
            except Exception as e:
                self._log(f'TURZX mẫu "{tpl.get("name")}" lỗi: {e}')
                png = ""
            out.append({"id": tpl["id"], "name": tpl["name"], "orient": tpl["orient"], "png": png})
        return out

    def turzx_add_layout(self, template_id=None, name=None):
        try:
            with self._lock:
                t = TS.fill_cfg(self.cfg)
                layout = None
                if template_id:
                    tpl = next((x for x in TS.templates() if x["id"] == str(template_id)), None)
                    if tpl is None:
                        return {"ok": False, "error": "Mẫu không tồn tại.", "turzx": copy.deepcopy(t)}
                    layout = copy.deepcopy(tpl["layout"])
                else:
                    layout = TS._blank_layout(name or "Bố cục mới")
                if name:
                    layout["name"] = str(name)
                elif template_id and layout.get("name"):
                    layout["name"] = str(layout["name"])
                lid = TS._new_layout_id(t["layouts"])
                t["layouts"][lid] = TS.normalize_layout(lid, layout)
                if name:
                    t["layouts"][lid]["name"] = str(name)
                t["active"] = lid
                t = TS.fill_cfg(self.cfg)
            self._save_cfg()
            return {"ok": True, "id": lid, "turzx": copy.deepcopy(t)}
        except Exception as e:
            return {"ok": False, "error": str(e), "turzx": copy.deepcopy(self.cfg.get("turzx") or {})}

    def turzx_delete_layout(self, id):
        try:
            with self._lock:
                t = TS.fill_cfg(self.cfg)
                lid = str(id)
                if lid not in t["layouts"]:
                    return {"ok": False, "error": "Bố cục không tồn tại.", "turzx": copy.deepcopy(t)}
                if len(t["layouts"]) <= 1:
                    return {"ok": False, "error": "Không thể xoá bố cục cuối cùng.", "turzx": copy.deepcopy(t)}
                del t["layouts"][lid]
                if t.get("active") == lid:
                    t["active"] = next(iter(t["layouts"]))
                t = TS.fill_cfg(self.cfg)
            self._save_cfg()
            return {"ok": True, "turzx": copy.deepcopy(t)}
        except Exception as e:
            return {"ok": False, "error": str(e), "turzx": copy.deepcopy(self.cfg.get("turzx") or {})}

    def turzx_duplicate_layout(self, id):
        try:
            with self._lock:
                t = TS.fill_cfg(self.cfg)
                lid = str(id)
                src = t["layouts"].get(lid)
                if src is None:
                    return {"ok": False, "error": "Bố cục không tồn tại.", "turzx": copy.deepcopy(t)}
                new_id = TS._new_layout_id(t["layouts"])
                dup = copy.deepcopy(src)
                dup["name"] = f'{src.get("name") or lid} (bản sao)'
                t["layouts"][new_id] = TS.normalize_layout(new_id, dup)
                t["layouts"][new_id]["name"] = str(dup["name"])
                t["active"] = new_id
                t = TS.fill_cfg(self.cfg)
            self._save_cfg()
            return {"ok": True, "id": new_id, "turzx": copy.deepcopy(t)}
        except Exception as e:
            return {"ok": False, "error": str(e), "turzx": copy.deepcopy(self.cfg.get("turzx") or {})}

    def turzx_pick_file(self, kind):
        kind = str(kind or "").strip().lower()
        if kind == "image":
            types = ("Ảnh (*.png;*.jpg;*.jpeg;*.bmp;*.webp;*.gif)", "Tất cả (*.*)")
            title = "Chọn ảnh cho màn TURZX"
        elif kind == "gif":
            types = ("Ảnh động GIF (*.gif)", "Tất cả (*.*)")
            title = "Chọn ảnh động GIF cho màn TURZX"
        elif kind == "video":
            types = ("Video (*.mp4;*.h264)", "Tất cả (*.*)")
            title = "Chọn video nền cho màn TURZX"
        else:
            return {"ok": False, "error": "Loại tệp không hợp lệ."}
        p = self.pick_file(title, types)
        if not p:
            return {"ok": False, "cancelled": True}
        return {"ok": True, "path": p}

    # ------------------------------------------------------------ PIL preview rendering --
    @staticmethod
    def _encode_img(im, fmt="PNG", quality=88):
        buf = io.BytesIO()
        if fmt == "JPEG":
            im.convert("RGB").save(buf, "JPEG", quality=quality)
            return buf.getvalue(), "image/jpeg"
        im.save(buf, "PNG", compress_level=3)
        return buf.getvalue(), "image/png"

    def render_mb_thumb(self, kind, idx):
        key = ("mb", kind, idx)
        with self._render_lock:
            if key in self._thumb_cache:
                return self._thumb_cache[key]
            if kind == "hw":
                im = UX.hw_theme_thumb(idx, 144, 256)
            else:
                im = UX.get_thumb(kind, idx, 144, 256)
            data = self._encode_img(im, "JPEG", 88)
            if len(self._thumb_cache) > 48:
                self._thumb_cache.clear()
            self._thumb_cache[key] = data
            return data

    def render_mb_lcd(self, mode=None, idx=None, theme=None):
        with self._lock:
            d = dict(self._mb_draft)
            rows = list(self._mb_rows)
            cpu_t = self._cpu_temp
            ram_t = self._ram_temp
        mode = int(d["mode"] if mode is None else mode)
        idx = int(d["mode_index"] if idx is None else idx)
        theme = int(d["theme"] if theme is None else theme)
        size = (288, 512)

        with self._render_lock:
            if mode == RL.MODE_OFF:
                im = Image.new("RGB", size, (6, 8, 12))
                return self._encode_img(im, "JPEG", 86)

            if mode == RL.MODE_HWMON:
                if not rows:
                    rows = [
                        ("CPU", f"{cpu_t:.0f}C" if cpu_t is not None else "54C"),
                        ("RAM", f"{ram_t:.1f}C" if ram_t is not None else "42.0C"),
                    ]
                im = UX.render_demo(theme, rows, size=size)
                return self._encode_img(im, "JPEG", 88)

            if mode == RL.MODE_WALLPAPER:
                bf = UX.builtin_file("wall", idx)
                if bf and os.path.exists(bf):
                    with Image.open(bf) as src:
                        im = ImageOps.fit(src.convert("RGB"), size, Image.LANCZOS)
                else:
                    im = UX.get_thumb("wall", idx, size[0], size[1])
                return self._encode_img(im, "JPEG", 88)

            if mode == RL.MODE_ANIM:
                bf = UX.builtin_file("anim", idx)
                if bf and os.path.exists(bf):
                    frames = self._get_gif_frames(("mb_anim", idx), bf, size=size, max_f=24)
                    if frames:
                        now = time.monotonic() - self._t0
                        fr = frames[int(now * 8) % len(frames)]
                        return self._encode_img(fr, "JPEG", 85)
                im = UX.get_thumb("anim", idx, size[0], size[1])
                return self._encode_img(im, "JPEG", 86)

            if mode == RL.MODE_SLOT:
                ip = d.get("image_path")
                if ip and os.path.exists(ip) and not UX.has_custom("slot", idx):
                    try:
                        with Image.open(ip) as src:
                            im = RL.prepare_image(src, d.get("image_fit", "cover"),
                                                  int(d.get("image_rotate", 0)), size[0], size[1])
                        return self._encode_img(im, "JPEG", 88)
                    except Exception:
                        pass
                im = UX.get_thumb("slot", idx, size[0], size[1])
                return self._encode_img(im, "JPEG", 88)

            return self._encode_img(Image.new("RGB", size, (10, 12, 16)), "JPEG", 85)

    def render_mb_image_preview(self, path, fit="cover", rotate=0):
        with self._render_lock:
            if path and os.path.exists(path):
                try:
                    with Image.open(path) as src:
                        im = RL.prepare_image(src, fit, int(rotate), 288, 512)
                    return self._encode_img(im, "JPEG", 88)
                except Exception:
                    pass
            return self._encode_img(Image.new("RGB", (288, 512), (10, 12, 16)), "JPEG", 85)

    def _get_gif_frames(self, key, path, size=None, fit="cover", max_f=36):
        if key in self._gif_cache:
            return self._gif_cache[key]
        frames = []
        try:
            with Image.open(path) as im:
                n = getattr(im, "n_frames", 1)
                step = max(1, -(-n // max_f))
                for i in range(0, n, step):
                    im.seek(i)
                    fr = im.convert("RGBA")
                    if size == (G.W, G.H):
                        fr = G.fit_image(fr, fit)
                    elif size:
                        fr = ImageOps.fit(fr.convert("RGB"), size, Image.LANCZOS)
                    else:
                        fr = fr.convert("RGB")
                    frames.append(fr)
        except Exception:
            pass
        if len(self._gif_cache) >= 4:
            self._gif_cache.clear()
        self._gif_cache[key] = frames
        return frames

    def render_vga_thumb(self, mode):
        mode = max(0, min(7, int(mode)))
        key = ("vga", mode)
        with self._render_lock:
            if key in self._thumb_cache:
                return self._thumb_cache[key]
            im = VD.mode_thumb(mode, VD.DEFAULT_STYLE)
            data = self._encode_img(im, "PNG")
            self._thumb_cache[key] = data
            return data

    def _faith_masks(self, n):
        if n in self._faith_cache:
            return self._faith_cache[n]
        try:
            inv = lambda im: Image.eval(im.convert("L"), lambda v: 255 - v)
            full = inv(Image.open(os.path.join(VD.ASSETS, f"faith{n}.png")))
            simple = inv(Image.open(os.path.join(VD.ASSETS, f"faith{n}_simple.png")))
            top, bot = VD._blocks(full, VD.STATUS_SEARCH[n])
            self._faith_cache[n] = (full, simple, top, bot)
        except Exception:
            self._faith_cache[n] = None
        return self._faith_cache[n]

    def _hero_faith_layer(self, n, with_stats, bw, bh):
        """v2.3.2: lớp hình nền Faith (chim/vạch đan) vẽ thẳng từ mặt nạ gốc 896 px ở đúng cỡ hiển thị
        trên hình card -> nét, không nhoè. Bỏ chữ "STATUS 000" mẫu giống như màn thật."""
        key = (n, bool(with_stats), bw, bh)
        cache = self.__dict__.setdefault("_hero_faith_cache", {})
        if key in cache:
            return cache[key]
        m = self._faith_masks(n)
        if m is None:
            return None
        full, simple, top, bot = m
        ink = (full if with_stats else simple).copy()        # mực = 255
        if with_stats and top and bot:
            d0 = ImageDraw.Draw(ink)
            d0.rectangle((top[0] - 6, top[1] - 6, top[2] + 6, top[3] + 6), fill=0)
            d0.rectangle((bot[0] - 6, bot[1] - 6, bot[2] + 6, bot[3] + 6), fill=0)
        g = Image.eval(ink.resize((bw, bh), Image.BOX), lambda v: 255 - v)
        g = g.point(lambda v: int(255 * ((v / 255.0) ** 2.2))).convert("RGB")
        if len(cache) > 12:
            cache.clear()
        cache[key] = g
        return g

    def _hero_lcd(self, bw, bh):
        """Ảnh màn VGA thu nhỏ cho hình card (Faith: hình nền nét + chữ thật của màn)."""
        small = self._render_vga_lcd_pil().convert("RGB").resize((bw, bh), Image.LANCZOS)
        with self._lock:
            gc_cfg = _ensure_gpu_cfg(self.cfg)
            mode = {"image": 3, "text": 4, "gif": 5}.get(self._vga_draft_override, int(gc_cfg.get("lcd_mode", 0)))
            on = self._vga_lcd_on
            stats = bool(int(gc_cfg.get("dash_mask", 0x81)) & 0xFF)
        if not on or mode not in (0, 1, 2):
            return small
        try:
            layer = self._hero_faith_layer(mode + 1, stats, bw, bh)
            return ImageChops.darker(small, layer) if layer is not None else small
        except Exception:
            return small

    def _render_vga_lcd_pil(self, mode=None):
        with self._lock:
            gc_cfg = copy.deepcopy(_ensure_gpu_cfg(self.cfg))
            smp = dict(self._gpu_sample or {})
            on = self._vga_lcd_on
            ov = self._vga_draft_override
        if not on:
            return Image.new("RGB", (G.W, G.H), (8, 10, 14))
        if mode is None:
            mode = {"image": 3, "text": 4, "gif": 5}.get(ov, int(gc_cfg.get("lcd_mode", 0)))
        now = time.monotonic() - self._t0

        if mode in (0, 1, 2):
            m = self._faith_masks(mode + 1)
            if m is not None:
                full, simple, top, bot = m
                mask_bits = int(gc_cfg.get("dash_mask", 0x81))
                els = [VD.STAT[i] for i in range(8) if mask_bits & (1 << i)]
                mask = (full if els else simple).copy()
                if els and top and bot:
                    d0 = ImageDraw.Draw(mask)
                    d0.rectangle((top[0] - 6, top[1] - 6, top[2] + 6, top[3] + 6), fill=0)
                    d0.rectangle((bot[0] - 6, bot[1] - 6, bot[2] + 6, bot[3] + 6), fill=0)
                    iv = max(1, int(gc_cfg.get("dash_interval", 3)))
                    lab, key = els[int(now // iv) % len(els)]
                    v = smp.get(key) if key else 0
                    val = "---" if (v is None and key) else f"{float(v or 0):.0f}"
                    d = ImageDraw.Draw(mask)
                    VD._fit_text(d, top, lab, "label")
                    VD._fit_text(d, bot, val, "value")
                return VD.paint(mask, VD.DEFAULT_STYLE).resize((G.W, G.H), Image.LANCZOS)
            return VD.mode_thumb(mode, VD.DEFAULT_STYLE)

        if mode == 3:
            p = gc_cfg.get("image", "")
            if p and os.path.exists(p):
                try:
                    with Image.open(p) as src:
                        return G.fit_image(src, gc_cfg.get("fit", "cover"))
                except Exception:
                    pass
            return VD.mode_thumb(3, VD.DEFAULT_STYLE)

        if mode == 4:
            txt = gc_cfg.get("text", "AORUS") or "AORUS"
            ts = int(gc_cfg.get("text_size", 40))
            m = G.render_text(txt, ts, fg=(255, 255, 255)).convert("L")
            if gc_cfg.get("rainbow", True):
                return VD.rainbow_text(m, (now * 0.25) % 1.0)
            out = Image.new("RGB", (G.W, G.H), (255, 255, 255))
            out.paste((20, 22, 26), (0, 0), m)
            return out

        if mode == 5:
            p = gc_cfg.get("gif", "")
            if p and os.path.exists(p):
                frames = self._get_gif_frames(("vga_gif", p, gc_cfg.get("fit", "cover")), p,
                                              size=(G.W, G.H), fit=gc_cfg.get("fit", "cover"), max_f=32)
                if frames:
                    return frames[int(now * 10) % len(frames)]
            return VD.mode_thumb(5, VD.DEFAULT_STYLE)

        if mode == 6:
            pet = os.path.join(VD.ASSETS, "pet_ice.gif")
            if os.path.exists(pet):
                frames = self._get_gif_frames(("vga_pet",), pet, size=(G.W, G.H), fit="cover", max_f=24)
                if frames:
                    return frames[int(now * 8) % len(frames)]
            return VD.mode_thumb(6, VD.DEFAULT_STYLE)

        if mode == 7:
            ms = [int(x) for x in gc_cfg.get("carousel", [0, 3, 5]) if 0 <= int(x) <= 6] or [0]
            iv = max(1, int(gc_cfg.get("carousel_interval", 5)))
            cur = ms[int(now // iv) % len(ms)]
            return self._render_vga_lcd_pil(cur)

        return VD.mode_thumb(0, VD.DEFAULT_STYLE)

    def render_vga_lcd(self, mode=None):
        with self._render_lock:
            im = self._render_vga_lcd_pil(mode)
            return self._encode_img(im, "PNG")

    def _zone_cols(self):
        with self._lock:
            gc_cfg = copy.deepcopy(_ensure_gpu_cfg(self.cfg))
            trgb = dict(getattr(self, "_vga_temp_rgbs", {}) or {}) if self.gpu_temp_led.running else {}
        return GTI.zone_colors(gc_cfg, getattr(TL, "TEMP_MODE", None), trgb)

    def _tinted_base(self, view, src, only_zone=None):
        """v2.3.2: ảnh card với màu đèn theo cài đặt LED thật (cache theo bộ màu).
        only_zone: đang chọn 1 vùng -> các vùng khác hiện như tắt (chỉ trên hình)."""
        cols = self._zone_cols()
        if only_zone is not None:
            # vùng đang chọn sáng đủ; vùng khác vẫn sáng màu thật nhưng dịu (60%); vùng tắt -> bạc
            sel_col = cols.get(only_zone)
            if sel_col is None:
                sel_col = "#ffffff"
            cols = {z: (sel_col if z == only_zone else (None if c is None else (c, 0.6)))
                    for z, c in cols.items()}
        key = (view, tuple(sorted(cols.items(), key=lambda kv: kv[0])))
        cache = self.__dict__.setdefault("_tint_cache", {})
        if key in cache:
            return cache[key]
        try:
            base = src
            if view == "back":
                prep = self.__dict__.setdefault("_tint_prep", {})
                if "back" not in prep:
                    prep["back"] = GTI.back_badge_letters_only(src)   # giữ nguyên màu thân card
                base = prep["back"]
            masks = GTI.zone_masks(view, base.size, self._viewset, GV.SHAPES, GV._ellipse_pts)
            out = GTI.tint(base, [(m, cols.get(z, "keep")) for z, m in masks.items()])
        except Exception as e:
            self._log(f"Tô màu hình card lỗi: {e}")
            out = src
        if len(cache) > 12:
            cache.clear()
        cache[key] = out
        return out

    def render_vga_hero(self, view="side", sel="none", width=860):
        """Render transparent RGBA GPU hero (side/front/back) with live LCD & exact zone highlight."""
        width = max(320, min(1400, int(width)))
        with self._render_lock:
            if GPU_PLAIN:
                if view == "side":
                    if self._side_base_rgba is None:
                        with Image.open(VH.SIDE) as im_s:
                            self._side_base_rgba = im_s.convert("RGBA")
                    base = self._side_base_rgba
                else:
                    if self._viewset is None:
                        self._viewset = GV.ViewSet()
                    v = "back" if view == "back" else "front"
                    base = self._viewset.base[v]
                k = width / float(base.width)
                th = int(round(base.height * k))
                out = base.resize((width, th), Image.LANCZOS)
                return self._encode_img(out, "PNG")

            if view == "side":
                if self._side_base_rgba is None:
                    with Image.open(VH.SIDE) as im_s:
                        self._side_base_rgba = im_s.convert("RGBA")
                _sz = int(sel[3:]) if (sel.startswith("led") and sel[3:].isdigit()) else None
                native = self._tinted_base("side", self._side_base_rgba, _sz)
                k = width / float(native.width)
                th = int(round(native.height * k))
                src = native.resize((width, th), Image.LANCZOS)

                # Composite live Edge View LCD into exact VGA_SCREEN box
                x0, y0, x1, y1 = UX.VGA_SCREEN
                bx0, by0, bx1, by1 = int(x0 * k), int(y0 * k), int(x1 * k), int(y1 * k)
                bw, bh = max(8, bx1 - bx0), max(8, by1 - by0)
                lcd = self._hero_lcd(bw, bh).convert("RGBA")
                smask = Image.new("L", (bw, bh), 0)
                ImageDraw.Draw(smask).rounded_rectangle(
                    (0, 0, bw - 1, bh - 1), radius=max(3, int(10 * k)), fill=255
                )

                if sel == "led3":
                    ma_n, ml_n = VH._edge_masks_native()
                    ma = ma_n.resize((width, th), Image.LANCZOS)
                    ml = ml_n.resize((width, th), Image.LANCZOS)
                    col = self._zone_cols().get(3)
                    glow = (255, 255, 255)
                    if isinstance(col, str) and col.startswith("#") and len(col) == 7:
                        glow = tuple(int(col[i:i + 2], 16) for i in (1, 3, 5))
                    out = VH.highlight_leds(src, ImageChops.lighter(ma, ml), glow)
                    out.paste(lcd, (bx0, by0), smask)
                elif sel == "lcd":
                    full_smask = Image.new("L", (width, th), 0)
                    ImageDraw.Draw(full_smask).rounded_rectangle(
                        (bx0, by0, bx1, by1), radius=max(3, int(10 * k)), fill=255
                    )
                    out = VH.highlight(src, full_smask, dimk=0.70)
                    out.paste(lcd, (bx0, by0), smask)
                elif sel.startswith("led"):
                    out = src.copy()          # vùng chọn không nằm ở mặt cạnh: đèn cạnh hiện như tắt
                    out.paste(lcd, (bx0, by0), smask)
                else:
                    out = src.copy()
                    out.paste(lcd, (bx0, by0), smask)
                return self._encode_img(out, "PNG")

            # front or back via gpu_view.ViewSet
            if self._viewset is None:
                self._viewset = GV.ViewSet()
            v = "back" if view == "back" else "front"
            _sel_z = int(sel[3:]) if (sel.startswith("led") and sel[3:].isdigit()) else None
            base = self._tinted_base(v, self._viewset.base[v], _sel_z)
            if sel.startswith("led") and sel[3:].isdigit():
                zi = int(sel[3:])
                m = Image.new("L", base.size, 0)          # vòng quạt: tô cả vùng
                mp = Image.new("L", base.size, 0)         # logo/tấm AORUS: chỉ lấy nét chữ sáng màu
                d = ImageDraw.Draw(m)
                dp = ImageDraw.Draw(mp)
                ok = okp = False
                for szi, kind, data, _w in GV.SHAPES.get(v, []):
                    if szi != zi:
                        continue
                    if kind == "ring":
                        cx, cy, ra, rb, ang = data
                        pts = [self._viewset.to_img(v, *p) for p in GV._ellipse_pts(cx, cy, ra * 1.1, rb * 1.1, ang)]
                        d.polygon(pts, fill=255)
                        ok = True
                    elif kind == "poly":
                        dp.polygon([self._viewset.to_img(v, *p) for p in data], fill=255)
                        okp = True
                alpha = base.getchannel("A").point(lambda val: 255 if val > 128 else 0)
                if ok or okp:
                    # v2.3.2: chỉ sáng đúng điểm LED (vòng đèn quạt / nét chữ AORUS), quầng cùng màu đèn
                    r_, g_, b_, _a = base.split()
                    mx = ImageChops.lighter(ImageChops.lighter(r_, g_), b_)
                    mn = ImageChops.darker(ImageChops.darker(r_, g_), b_)
                    sat = ImageChops.subtract(mx, mn).point(
                        lambda val: 0 if val <= 24 else (255 if val >= 56 else int((val - 24) * 255 / 32)))
                    region = ImageChops.lighter(m, mp)
                    m_led = ImageChops.multiply(ImageChops.multiply(region, sat), alpha)
                    col = self._zone_cols().get(zi)
                    glow = (255, 255, 255)
                    if isinstance(col, str) and col.startswith("#") and len(col) == 7:
                        glow = tuple(int(col[i:i + 2], 16) for i in (1, 3, 5))
                    out = VH.highlight_leds(base, m_led, glow)
                else:
                    out = base.copy()
            else:
                out = base.copy()
            k = width / float(out.width)
            out = out.resize((width, int(round(out.height * k))), Image.LANCZOS)
            return self._encode_img(out, "PNG")


# ---------------------------------------------------------------- JS API Bridge --
class AstryxJsApi:
    """Clean JSON-safe methods exposed to WebView2 via window.pywebview.api.*"""

    def __init__(self, ctrl: AstryxController):
        self._c = ctrl

    # Bootstrap & Polling
    def bootstrap(self):
        return self._c.get_bootstrap()

    def rig_info(self):
        return self._c.rig_info()

    def poll(self):
        return self._c.get_telemetry()

    # Window Controls

    def win_begin_drag(self):
        return {"ok": WG.begin_drag(self._c.window)}

    def win_close(self):
        if self._c.cfg.get("close_to_tray", True) and self._c.on_hide_cb:
            self._c.on_hide_cb()
        elif self._c.on_quit_cb:
            self._c.on_quit_cb()
        return {"ok": True}

    def hide_to_tray(self):
        if self._c.on_hide_cb:
            self._c.on_hide_cb()
        return {"ok": True}

    def quit_app(self):
        if self._c.on_quit_cb:
            self._c.on_quit_cb()
        return {"ok": True}

    # Settings
    def set_ui_theme(self, mode):
        return self._c.set_ui_theme(mode)

    def set_ui_skin(self, skin):
        return self._c.set_ui_skin(skin)

    def set_autostart(self, on):
        return self._c.set_autostart(on)

    def set_close_to_tray(self, on):
        return self._c.set_close_to_tray(on)

    def set_ui_scale(self, pct):
        return self._c.set_ui_scale(pct)

    def notify_theme(self, eff):
        return self._c.notify_theme(eff)

    def rescan_all(self):
        return self._c.rescan_all()

    # Update (OTA)
    def update_info(self):
        return self._c.update_info()

    def update_check(self, force=False):
        return self._c.update_check(force)

    def update_download(self):
        return self._c.update_download()

    def update_cancel(self):
        return self._c.update_cancel()

    def update_install(self):
        return self._c.update_install()

    def update_set_auto(self, on):
        return self._c.update_set_auto(on)

    def update_skip(self, version):
        return self._c.update_skip(version)

    def get_logs(self):
        return {"ok": True, "logs": self._c.get_logs()}

    # Main LCD
    def mb_lcd_set_draft(self, patch):
        return self._c.mb_lcd_set_draft(patch)

    def mb_lcd_apply(self, payload):
        return self._c.mb_lcd_apply(payload)

    def mb_lcd_scan_sensors(self):
        return self._c.mb_lcd_scan_sensors()

    def mb_lcd_pick_image(self):
        return self._c.mb_lcd_pick_image()

    def mb_lcd_upload_image(self, opts):
        return self._c.mb_lcd_upload_image(opts)

    def mb_lcd_delete_slot(self, slot):
        return self._c.mb_lcd_delete_slot(slot)

    def mb_lcd_clear_slots(self):
        return self._c.mb_lcd_clear_slots()

    # Main LED
    def led_temp_defaults(self, source):
        return self._c.led_temp_defaults(source)

    def led_presets(self):
        return self._c.led_presets()

    def led_apply_preset(self, preset_id):
        return self._c.led_apply_preset(preset_id)

    def mb_led_save(self, patch):
        return self._c.mb_led_save(patch)

    def mb_led_apply(self, only_id=None):
        return self._c.mb_led_apply(only_id)

    def mb_led_all_off(self):
        return self._c.mb_led_all_off()

    def mb_led_identify(self, pid):
        return self._c.mb_led_identify(pid)

    def mb_led_detect(self):
        return self._c.mb_led_detect()

    def ram_led_info(self):
        return self._c.ram_led_info()

    def ram_led_save(self, patch):
        return self._c.ram_led_save(patch)

    # Water cooling
    def water_info(self):
        return self._c.water_info()

    def water_save(self, patch, apply_now=False):
        return self._c.water_save(patch, apply_now=apply_now)

    def water_default_curve(self):
        return self._c.water_default_curve()

    # Aqua Computer (D5 NEXT + LEAKSHIELD)
    def aqua_info(self, refresh=False):
        return self._c.aqua_info(refresh)

    def aqua_set_channel(self, channel, patch):
        return self._c.aqua_set_channel(channel, patch)

    def aqua_set_light(self, device, patch):
        return self._c.aqua_set_light(device, patch)

    def aqua_set_rgb(self, device, zone, rgb):
        return self._c.aqua_set_rgb(device, zone, rgb)

    def aqua_restore(self, device):
        return self._c.aqua_restore(device)

    def aqua_stop_suite(self):
        return self._c.aqua_stop_suite()

    # Main Fan
    def mb_fan_save(self, patch, apply_now=False):
        return self._c.mb_fan_save(patch, apply_now=apply_now)

    def mb_fan_apply_preset(self, key, cid=None):
        return self._c.mb_fan_apply_preset(key, cid=cid)

    def mb_fan_apply_all(self):
        return self._c.mb_fan_apply_all()

    def mb_fan_restore_all(self):
        return self._c.mb_fan_restore_all()

    def mb_fan_identify(self, cid):
        return self._c.mb_fan_identify(cid)

    # SSD
    def ssd_watch(self, on):
        return self._c.ssd_watch(on)

    def ui_state(self, view, sub=""):
        return self._c.ui_state(view, sub)

    def ssd_save(self, patch):
        return self._c.ssd_save(patch)

    def ssd_apply(self):
        return self._c.ssd_apply()

    def mb_fan_redetect(self):
        return self._c.mb_fan_redetect()

    # VGA LCD
    def vga_lcd_save(self, patch):
        return self._c.vga_lcd_save(patch)

    def vga_lcd_set_mode(self, mode):
        return self._c.vga_lcd_set_mode(mode)

    def vga_lcd_power(self, on):
        return self._c.vga_lcd_power(on)

    def vga_lcd_apply_dash(self, mask, interval):
        return self._c.vga_lcd_apply_dash(mask, interval)

    def vga_lcd_set_feed(self, on):
        return self._c.vga_lcd_set_feed(on)

    def vga_lcd_apply_carousel(self, modes, interval):
        return self._c.vga_lcd_apply_carousel(modes, interval)

    def vga_lcd_pick_file(self, kind):
        return self._c.vga_lcd_pick_file(kind)

    def vga_lcd_upload(self, kind, opts=None):
        return self._c.vga_lcd_upload(kind, opts)

    def vga_lcd_save_flash(self):
        return self._c.vga_lcd_save_flash()

    def vga_lcd_recover(self):
        return self._c.vga_lcd_recover()

    # VGA LED
    def vga_led_save(self, patch):
        return self._c.vga_led_save(patch)

    def vga_led_apply(self):
        return self._c.vga_led_apply()

    def vga_led_all_off(self):
        return self._c.vga_led_all_off()

    def vga_led_identify(self, zi):
        return self._c.vga_led_identify(zi)


    def vga_ctl_info(self):
        return self._c.vga_ctl_info()

    def vga_ctl_save(self, patch=None):
        return self._c.vga_ctl_save(patch)

    # TURZX 5.2"
    def turzx_info(self):
        return self._c.turzx_info()

    def turzx_save(self, patch):
        return self._c.turzx_save(patch)

    def turzx_apply(self):
        return self._c.turzx_apply()

    def turzx_preview(self, layout_id=None):
        return self._c.turzx_preview(layout_id)

    def turzx_sources(self):
        return self._c.turzx_sources()

    def turzx_widget_types(self):
        return self._c.turzx_widget_types()

    def turzx_templates(self):
        return self._c.turzx_templates()

    def turzx_add_layout(self, template_id=None, name=None):
        return self._c.turzx_add_layout(template_id, name)

    def turzx_delete_layout(self, id):
        return self._c.turzx_delete_layout(id)

    def turzx_duplicate_layout(self, id):
        return self._c.turzx_duplicate_layout(id)

    def turzx_pick_file(self, kind):
        return self._c.turzx_pick_file(kind)


# ---------------------------------------------------------------- Local HTTP Server --
class AstryxHttpServer:
    """Lightweight localhost-only HTTP server for static web files, assets, and dynamic PIL previews."""

    def __init__(self, ctrl: AstryxController):
        self.ctrl = ctrl
        self.server = None
        self.port = 0
        self.thread = None

    def start(self):
        ctrl = self.ctrl

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, format, *args):
                pass  # silent

            def _send(self, code, data, ctype, cache="no-store"):
                self.send_response(code)
                self.send_header("Content-Type", ctype)
                self.send_header("Content-Length", str(len(data)))
                self.send_header("Cache-Control", cache)
                self.end_headers()
                try:
                    self.wfile.write(data)
                except (BrokenPipeError, ConnectionAbortedError, ConnectionResetError):
                    pass

            def _serve_file(self, root_dir, rel_path, cache="no-cache"):
                rel = unquote(rel_path).lstrip("/")
                full = os.path.abspath(os.path.join(root_dir, rel))
                if not full.startswith(os.path.abspath(root_dir)) or not os.path.isfile(full):
                    self._send(404, b"Not Found", "text/plain")
                    return
                ctype, _ = mimetypes.guess_type(full)
                if full.endswith(".js"):
                    ctype = "application/javascript; charset=utf-8"
                elif full.endswith(".css"):
                    ctype = "text/css; charset=utf-8"
                elif full.endswith(".html"):
                    ctype = "text/html; charset=utf-8"
                elif not ctype:
                    ctype = "application/octet-stream"
                with open(full, "rb") as f:
                    self._send(200, f.read(), ctype, cache=cache)

            def do_GET(self):
                try:
                    parsed = urlparse(self.path)
                    path = parsed.path
                    qs = parse_qs(parsed.query)

                    if path in ("/", "/index.html"):
                        self._serve_file(WEB_DIR, "index.html", cache="no-cache")
                        return
                    if path in ("/styles.css", "/app.js"):
                        self._serve_file(WEB_DIR, path[1:], cache="no-cache")
                        return
                    if path.startswith("/assets/"):
                        self._serve_file(ASSET_DIR, path[len("/assets/"):], cache="public, max-age=3600")
                        return
                    if path.startswith("/api/thumb/mb/"):
                        parts = path[len("/api/thumb/mb/"):].split("/")
                        if len(parts) == 2 and parts[1].isdigit():
                            data, ctype = ctrl.render_mb_thumb(parts[0], int(parts[1]))
                            self._send(200, data, ctype, cache="no-cache")
                            return
                    if path.startswith("/api/thumb/vga/"):
                        m = path[len("/api/thumb/vga/"):]
                        if m.isdigit():
                            data, ctype = ctrl.render_vga_thumb(int(m))
                            self._send(200, data, ctype, cache="public, max-age=3600")
                            return
                    if path == "/api/preview/mb_lcd":
                        mode = int(qs["mode"][0]) if "mode" in qs and qs["mode"][0].isdigit() else None
                        idx = int(qs["idx"][0]) if "idx" in qs and qs["idx"][0].isdigit() else None
                        theme = int(qs["theme"][0]) if "theme" in qs and qs["theme"][0].isdigit() else None
                        data, ctype = ctrl.render_mb_lcd(mode, idx, theme)
                        self._send(200, data, ctype, cache="no-store")
                        return
                    if path == "/api/preview/mb_image":
                        ip = qs.get("path", [""])[0]
                        fit = qs.get("fit", ["cover"])[0]
                        rot = int(qs.get("rotate", ["0"])[0] or 0)
                        data, ctype = ctrl.render_mb_image_preview(ip, fit, rot)
                        self._send(200, data, ctype, cache="no-store")
                        return
                    if path == "/api/preview/vga_lcd":
                        mode = int(qs["mode"][0]) if "mode" in qs and qs["mode"][0].isdigit() else None
                        data, ctype = ctrl.render_vga_lcd(mode)
                        self._send(200, data, ctype, cache="no-store")
                        return
                    if path == "/api/preview/vga_hero":
                        view = qs.get("view", ["side"])[0]
                        sel = qs.get("sel", ["none"])[0]
                        w = int(qs.get("w", ["860"])[0] or 860)
                        data, ctype = ctrl.render_vga_hero(view, sel, w)
                        self._send(200, data, ctype, cache="no-store")
                        return

                    self._send(404, b"Not Found", "text/plain")
                except Exception as e:
                    self._send(500, str(e).encode("utf-8"), "text/plain")

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.server.daemon_threads = True
        self.port = self.server.server_address[1]
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True, name="AstryxHttp")
        self.thread.start()
        return f"http://127.0.0.1:{self.port}/"

    def stop(self):
        if self.server:
            try:
                self.server.shutdown()
                self.server.server_close()
            except Exception:
                pass
            self.server = None
