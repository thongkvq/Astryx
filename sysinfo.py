"""Doc cau hinh may (WMI/registry/display) va ghep vao assets/rig.json cho GLACIS."""

from __future__ import annotations

import ctypes
import json
import math
import re
import subprocess
import sys
import time

RIG_KEYS = ("CPU", "MAINBOARD", "GPU", "MEMORY", "DISPLAY")

_DDR_MAP = {20: "DDR2", 21: "DDR2", 24: "DDR3", 26: "DDR4", 34: "DDR5"}

_WS_RE = re.compile(r"\s+")
_MODEL_TOKEN_RE = re.compile(r"[A-Za-z0-9]+")
_CPU_SUFFIX_RE = re.compile(r"\s+\d+-Core Processor\s*$", re.I)
_GDDR_RE = re.compile(r"\bGDDR\d+[A-Za-z]*\b", re.I)
_VRAM_SEG_RE = re.compile(r"^\s*\d+(?:\.\d+)?\s*GB(?:\s+GDDR\d+[A-Za-z]*)?\s*$", re.I)
_GPU_MODEL_RE = re.compile(r"\b(RTX|GTX|RX|ARC)\s*(\d{3,4})(?:\s*(Ti|SUPER|XT|XTX))?\b", re.I)


# --------------------------------------------------------------------------
#  PowerShell / cmdlet CIM (mot lan goi duy nhat)
# --------------------------------------------------------------------------

_PS_SCRIPT = (
    "$ErrorActionPreference='SilentlyContinue';"
    "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8;"
    "$cpu=Get-CimInstance Win32_Processor -ErrorAction SilentlyContinue | "
    "Select-Object -First 1 Name,NumberOfCores,NumberOfLogicalProcessors;"
    "$board=Get-CimInstance Win32_BaseBoard -ErrorAction SilentlyContinue | "
    "Select-Object -First 1 Manufacturer,Product;"
    "$ram=@(Get-CimInstance Win32_PhysicalMemory -ErrorAction SilentlyContinue | "
    "Select-Object Manufacturer,PartNumber,Capacity,Speed,ConfiguredClockSpeed,SMBIOSMemoryType);"
    "$gpu=@(Get-CimInstance Win32_VideoController -ErrorAction SilentlyContinue | "
    "Select-Object Name,AdapterRAM);"
    "$mon=@(Get-CimInstance -Namespace root/wmi -Class WmiMonitorID "
    "-ErrorAction SilentlyContinue | Select-Object InstanceName,UserFriendlyName);"
    "$par=@(Get-CimInstance -Namespace root/wmi -Class WmiMonitorBasicDisplayParams "
    "-ErrorAction SilentlyContinue | Select-Object InstanceName,MaxHorizontalImageSize,MaxVerticalImageSize);"
    "[pscustomobject]@{cpu=$cpu;board=$board;ram=$ram;gpu=$gpu;monitors=$mon;monitor_params=$par} | "
    "ConvertTo-Json -Depth 4 -Compress"
)


def _query_cim():
    """Goi PowerShell dung mot lan; loi/timeout -> None."""
    if sys.platform != "win32":
        return None
    flags = getattr(subprocess, "CREATE_NO_WINDOW", 0x08000000)
    try:
        proc = subprocess.run(
            ["powershell", "-NoProfile", "-NonInteractive", "-Command", _PS_SCRIPT],
            capture_output=True, text=True, encoding="utf-8", errors="replace",
            timeout=8, creationflags=flags,
        )
        text = (proc.stdout or "").strip().lstrip("\ufeff")
        if not text:
            return None
        return json.loads(text)
    except Exception:
        return None


# --------------------------------------------------------------------------
#  Helpers
# --------------------------------------------------------------------------

def _blank():
    return {
        "cpu": {"name": None, "cores": None, "threads": None},
        "board": {"maker": None, "product": None},
        "ram": {"total_gb": None, "speed_mts": None, "type": None, "modules": []},
        "gpu": {"name": None, "vram_gb": None},
        "displays": [],
        "ts": int(time.time()),
    }


def _clean_text(v):
    if v is None:
        return None
    s = _WS_RE.sub(" ", str(v).replace("\u00a0", " ")).strip()
    return s or None


def clean_cpu_name(name):
    """Bo vendor/doi 'N-Core Processor'/khoang trang thua."""
    if name is None:
        return None
    s = _WS_RE.sub(" ", str(name).replace("\u00a0", " ")).strip()
    low = s.lower()
    if low.startswith("amd "):
        s = s[4:].strip()
    elif low.startswith("intel(r) "):
        s = s[len("intel(r) "):].strip()
    elif low.startswith("intel "):
        s = s[6:].strip()
    s = s.replace("(TM)", "").replace("(tm)", "").replace("(R)", "").replace("(r)", "")
    s = _CPU_SUFFIX_RE.sub("", s)
    s = _WS_RE.sub(" ", s).strip()
    return s or None


def _as_list(v):
    if v is None:
        return []
    if isinstance(v, list):
        return v
    if isinstance(v, tuple):
        return list(v)
    return [v]


def _first_dict(v):
    for x in _as_list(v):
        if isinstance(x, dict):
            return x
    return None


def _ci_get(d, *names):
    if not isinstance(d, dict):
        return None
    for n in names:
        if n in d:
            return d.get(n)
    low = {str(k).lower(): v for k, v in d.items()}
    for n in names:
        if n.lower() in low:
            return low[n.lower()]
    return None


def _to_int(v):
    try:
        if isinstance(v, bool):
            return int(v)
        if v is None or v == "":
            return None
        return int(float(v))
    except (TypeError, ValueError, OverflowError):
        return None


def _to_float(v):
    try:
        if v is None or v == "":
            return None
        return float(v)
    except (TypeError, ValueError, OverflowError):
        return None


def _fmt_num(v):
    try:
        f = float(v)
    except (TypeError, ValueError, OverflowError):
        return str(v)
    if abs(f - round(f)) < 1e-6:
        return str(int(round(f)))
    return ("%.2f" % f).rstrip("0").rstrip(".")


def _gb_from_bytes(n):
    try:
        g = float(n) / (1024.0 ** 3)
    except (TypeError, ValueError, OverflowError):
        return None
    if g <= 0:
        return None
    if g >= 1:
        return int(round(g)) or round(g, 2)
    return round(g, 2)


def _decode_monitor_name(v):
    """UserFriendlyName WMI la mang ma ky tu uint16, bo so 0."""
    if v is None:
        return None
    if isinstance(v, str):
        return _clean_text(v.replace("\x00", ""))
    if isinstance(v, (int, float)):
        v = [int(v)]
    if isinstance(v, (list, tuple)):
        chars = []
        for x in v:
            n = _to_int(x)
            if n is None:
                continue
            if n == 0:
                break
            if 0 <= n <= 0x10FFFF:
                chars.append(chr(n))
        return _clean_text("".join(chars))
    return None


def _norm_inst(s):
    if not s:
        return ""
    t = str(s).strip().strip('"').upper()
    if t.startswith("\\\\?\\"):
        t = t[4:]
    t = t.split("#{")[0]
    t = t.replace("#", "\\").strip("\\")
    return t


def label_resolution(w, h):
    if w == 1920 and h == 1080:
        return "FHD"
    if w == 2560 and h == 1440:
        return "QHD"
    if w == 3440 and h == 1440:
        return "UWQHD"
    if w == 3840 and h == 2160:
        return "4K"
    if w == 5120 and h == 2160:
        return "5K2K"
    return f"{w} x {h}"


# --------------------------------------------------------------------------
#  Parse CIM JSON
# --------------------------------------------------------------------------

def _parse_cim(data):
    out = _blank()
    if not isinstance(data, dict):
        return out
    out["ts"] = _to_int(_ci_get(data, "ts", "TS")) or int(time.time())

    cpu = _first_dict(_ci_get(data, "cpu", "CPU"))
    if cpu:
        out["cpu"]["name"] = clean_cpu_name(_ci_get(cpu, "Name", "name"))
        out["cpu"]["cores"] = _to_int(_ci_get(cpu, "NumberOfCores", "numberOfCores"))
        out["cpu"]["threads"] = _to_int(
            _ci_get(cpu, "NumberOfLogicalProcessors", "numberOfLogicalProcessors"))

    board = _first_dict(_ci_get(data, "board", "Board"))
    if board:
        out["board"]["maker"] = _clean_text(_ci_get(board, "Manufacturer", "manufacturer"))
        out["board"]["product"] = _clean_text(_ci_get(board, "Product", "product"))

    modules = []
    total_bytes = 0
    cfg_speeds = []
    speeds = []
    mem_type = None
    for m in _as_list(_ci_get(data, "ram", "RAM")):
        if not isinstance(m, dict):
            continue
        maker = _clean_text(_ci_get(m, "Manufacturer", "manufacturer"))
        part = _clean_text(_ci_get(m, "PartNumber", "partNumber"))
        cap = _to_int(_ci_get(m, "Capacity", "capacity"))
        gb = None
        if cap and cap > 0:
            total_bytes += cap
            gb = _gb_from_bytes(cap)
        if maker or part or gb is not None:
            modules.append({"maker": maker, "part": part, "gb": gb})
        sc = _to_int(_ci_get(m, "ConfiguredClockSpeed", "configuredClockSpeed"))
        if sc and sc > 0:
            cfg_speeds.append(sc)
        sp = _to_int(_ci_get(m, "Speed", "speed"))
        if sp and sp > 0:
            speeds.append(sp)
        st = _to_int(_ci_get(m, "SMBIOSMemoryType", "smbiosMemoryType"))
        if mem_type is None and st in _DDR_MAP:
            mem_type = _DDR_MAP[st]
    out["ram"]["modules"] = modules
    if total_bytes > 0:
        out["ram"]["total_gb"] = _gb_from_bytes(total_bytes)
    if cfg_speeds:
        out["ram"]["speed_mts"] = max(cfg_speeds)
    elif speeds:
        out["ram"]["speed_mts"] = max(speeds)
    out["ram"]["type"] = mem_type

    gpu_list = []
    for g in _as_list(_ci_get(data, "gpu", "GPU")):
        if not isinstance(g, dict):
            continue
        name = _clean_text(_ci_get(g, "Name", "name"))
        if not name:
            continue
        if "microsoft basic" in name.lower():
            continue
        ram = _to_int(_ci_get(g, "AdapterRAM", "adapterRAM"))
        gpu_list.append({"name": name, "bytes": ram})
    if gpu_list:
        best = max(gpu_list, key=lambda x: x.get("bytes") or 0)
        out["gpu"]["name"] = best["name"]
        if best.get("bytes"):
            out["gpu"]["vram_gb"] = _gb_from_bytes(best["bytes"])

    return out


def parse_cim(data):
    """Nhan dict hoac chuoi JSON PowerShell; luon tra dict theo dang detect()."""
    try:
        if isinstance(data, (bytes, bytearray)):
            data = data.decode("utf-8", "replace")
        if isinstance(data, str):
            data = json.loads(data.lstrip("\ufeff"))
        return _parse_cim(data)
    except Exception:
        return _blank()


# --------------------------------------------------------------------------
#  GPU: registry VRAM + WMI fallback
# --------------------------------------------------------------------------

def _reg_value(k, name):
    import winreg
    try:
        val, typ = winreg.QueryValueEx(k, name)
    except OSError:
        return None
    if isinstance(val, (bytes, bytearray)):
        b = bytes(val)
        if len(b) >= 8:
            return int.from_bytes(b[:8], "little") or None
        if len(b) >= 4:
            return int.from_bytes(b[:4], "little") or None
        return None
    try:
        n = int(val)
    except (TypeError, ValueError):
        return None
    return n if n > 0 else None


def _read_registry_gpus():
    if sys.platform != "win32":
        return []
    try:
        import winreg
    except Exception:
        return []
    base = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}"
    out = []
    try:
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, base) as root:
            nsub = winreg.QueryInfoKey(root)[0]
            for i in range(nsub):
                try:
                    sub = winreg.EnumKey(root, i)
                except OSError:
                    continue
                if not re.fullmatch(r"\d{4}", str(sub)):
                    continue
                try:
                    with winreg.OpenKey(root, sub) as k:
                        desc = _clean_text(winreg.QueryValueEx(k, "DriverDesc")[0])
                        if not desc or "microsoft basic" in desc.lower():
                            continue
                        vram = _reg_value(k, "HardwareInformation.qwMemorySize")
                        if vram is None:
                            vram = _reg_value(k, "HardwareInformation.MemorySize")
                        out.append({"name": desc, "bytes": vram})
                except OSError:
                    continue
    except Exception:
        return []
    return out


def _select_gpu(data):
    gpu = {"name": None, "vram_gb": None}
    wmi_list = []
    for g in _as_list(_ci_get(data, "gpu", "GPU") if isinstance(data, dict) else None):
        if not isinstance(g, dict):
            continue
        name = _clean_text(_ci_get(g, "Name", "name"))
        if not name or "microsoft basic" in name.lower():
            continue
        wmi_list.append({"name": name, "bytes": _to_int(_ci_get(g, "AdapterRAM", "adapterRAM"))})

    reg_list = []
    try:
        reg_list = _read_registry_gpus()
    except Exception:
        reg_list = []

    reg_with = [x for x in reg_list if x.get("bytes")]
    best = None
    if reg_with:
        best = max(reg_with, key=lambda x: x["bytes"])
    elif wmi_list:
        best = max(wmi_list, key=lambda x: x.get("bytes") or 0)
    elif reg_list:
        best = reg_list[0]
    if best:
        gpu["name"] = _clean_text(best.get("name"))
        if best.get("bytes"):
            gpu["vram_gb"] = _gb_from_bytes(best["bytes"])
    return gpu


# --------------------------------------------------------------------------
#  Displays: QueryDisplayConfig (ctypes) + WMI inch
# --------------------------------------------------------------------------

class _LUID(ctypes.Structure):
    _fields_ = [("LowPart", ctypes.c_uint32), ("HighPart", ctypes.c_int32)]


class _RATIONAL(ctypes.Structure):
    _fields_ = [("Numerator", ctypes.c_uint32), ("Denominator", ctypes.c_uint32)]


class _PATH_SOURCE_INFO(ctypes.Structure):
    _fields_ = [
        ("adapterId", _LUID),
        ("id", ctypes.c_uint32),
        ("modeInfoIdx", ctypes.c_uint32),
        ("statusFlags", ctypes.c_uint32),
    ]


class _PATH_TARGET_INFO(ctypes.Structure):
    _fields_ = [
        ("adapterId", _LUID),
        ("id", ctypes.c_uint32),
        ("modeInfoIdx", ctypes.c_uint32),
        ("outputTechnology", ctypes.c_uint32),
        ("rotation", ctypes.c_uint32),
        ("scaling", ctypes.c_uint32),
        ("refreshRate", _RATIONAL),
        ("scanLineOrdering", ctypes.c_uint32),
        ("targetAvailable", ctypes.c_uint32),
        ("statusFlags", ctypes.c_uint32),
    ]


class _PATH_INFO(ctypes.Structure):
    _fields_ = [
        ("sourceInfo", _PATH_SOURCE_INFO),
        ("targetInfo", _PATH_TARGET_INFO),
        ("flags", ctypes.c_uint32),
    ]


class _POINTL(ctypes.Structure):
    _fields_ = [("x", ctypes.c_int32), ("y", ctypes.c_int32)]


class _SOURCE_MODE(ctypes.Structure):
    _fields_ = [
        ("position", _POINTL),
        ("width", ctypes.c_uint32),
        ("height", ctypes.c_uint32),
        ("pixelFormat", ctypes.c_uint32),
    ]


class _MODE_UNION(ctypes.Union):
    _fields_ = [("sourceMode", _SOURCE_MODE), ("raw", ctypes.c_byte * 48)]


class _MODE_INFO(ctypes.Structure):
    _fields_ = [
        ("infoType", ctypes.c_uint32),
        ("id", ctypes.c_uint32),
        ("adapterId", _LUID),
        ("u", _MODE_UNION),
    ]


class _DEVICE_INFO_HEADER(ctypes.Structure):
    _fields_ = [
        ("type", ctypes.c_uint32),
        ("size", ctypes.c_uint32),
        ("adapterId", _LUID),
        ("id", ctypes.c_uint32),
    ]


class _TARGET_DEVICE_NAME(ctypes.Structure):
    _fields_ = [
        ("header", _DEVICE_INFO_HEADER),
        ("flags", ctypes.c_uint32),
        ("outputTechnology", ctypes.c_uint32),
        ("edidManufactureId", ctypes.c_uint16),
        ("edidProductCodeId", ctypes.c_uint16),
        ("connectorInstance", ctypes.c_uint32),
        ("monitorFriendlyDeviceName", ctypes.c_wchar * 64),
        ("monitorDevicePath", ctypes.c_wchar * 128),
    ]


class _DEVMODEW(ctypes.Structure):
    _fields_ = [
        ("dmDeviceName", ctypes.c_wchar * 32),
        ("dmSpecVersion", ctypes.c_uint16),
        ("dmDriverVersion", ctypes.c_uint16),
        ("dmSize", ctypes.c_uint16),
        ("dmDriverExtra", ctypes.c_uint16),
        ("dmFields", ctypes.c_uint32),
        ("dmPositionX", ctypes.c_int32),
        ("dmPositionY", ctypes.c_int32),
        ("dmDisplayOrientation", ctypes.c_uint32),
        ("dmDisplayFixedOutput", ctypes.c_uint32),
        ("dmColor", ctypes.c_int16),
        ("dmDuplex", ctypes.c_int16),
        ("dmYResolution", ctypes.c_int16),
        ("dmTTOption", ctypes.c_int16),
        ("dmCollate", ctypes.c_int16),
        ("dmFormName", ctypes.c_wchar * 32),
        ("dmLogPixels", ctypes.c_uint16),
        ("dmBitsPerPel", ctypes.c_uint32),
        ("dmPelsWidth", ctypes.c_uint32),
        ("dmPelsHeight", ctypes.c_uint32),
        ("dmDisplayFlags", ctypes.c_uint32),
        ("dmDisplayFrequency", ctypes.c_uint32),
        ("dmICMMethod", ctypes.c_uint32),
        ("dmICMIntent", ctypes.c_uint32),
        ("dmMediaType", ctypes.c_uint32),
        ("dmDitherType", ctypes.c_uint32),
        ("dmReserved1", ctypes.c_uint32),
        ("dmReserved2", ctypes.c_uint32),
        ("dmPanningWidth", ctypes.c_uint32),
        ("dmPanningHeight", ctypes.c_uint32),
    ]


def _monitor_records(monitors, params):
    """Ghep WmiMonitorID (ten) voi WmiMonitorBasicDisplayParams (inch) theo InstanceName."""
    recs = {}
    order = []

    def get(key, inst):
        if key not in recs:
            recs[key] = {"instance": inst, "name": None, "inch": None}
            order.append(key)
        return recs[key]

    for m in _as_list(monitors):
        if not isinstance(m, dict):
            continue
        inst = _ci_get(m, "InstanceName", "instanceName")
        key = _norm_inst(inst)
        rec = get(key, inst)
        nm = _decode_monitor_name(_ci_get(m, "UserFriendlyName", "userFriendlyName"))
        if nm and not rec["name"]:
            rec["name"] = nm
    for p in _as_list(params):
        if not isinstance(p, dict):
            continue
        inst = _ci_get(p, "InstanceName", "instanceName")
        h = _to_float(_ci_get(p, "MaxHorizontalImageSize", "maxHorizontalImageSize"))
        v = _to_float(_ci_get(p, "MaxVerticalImageSize", "maxVerticalImageSize"))
        if not h or not v or h <= 0 or v <= 0:
            continue
        inch = int(round(math.hypot(h, v) / 2.54))
        if inch <= 0:
            continue
        key = _norm_inst(inst)
        rec = get(key, inst)
        rec["inch"] = inch
    return [recs[k] for k in order]


def _query_display_config():
    if sys.platform != "win32":
        return None
    try:
        user32 = ctypes.windll.user32
        QDC_ONLY_ACTIVE_PATHS = 0x2
        npath = ctypes.c_uint32(0)
        nmode = ctypes.c_uint32(0)
        user32.QueryDisplayConfig.argtypes = [
            ctypes.c_uint32, ctypes.POINTER(ctypes.c_uint32), ctypes.c_void_p,
            ctypes.POINTER(ctypes.c_uint32), ctypes.c_void_p, ctypes.c_void_p,
        ]
        user32.QueryDisplayConfig.restype = ctypes.c_int32
        user32.QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS, ctypes.byref(npath), None, ctypes.byref(nmode), None, None)
        if not npath.value:
            return []
        paths = (_PATH_INFO * npath.value)()
        modes = (_MODE_INFO * max(1, int(nmode.value)))()
        rc = user32.QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS, ctypes.byref(npath), paths,
            ctypes.byref(nmode), modes, None)
        if rc != 0:
            return None
        user32.DisplayConfigGetDeviceInfo.argtypes = [ctypes.c_void_p]
        user32.DisplayConfigGetDeviceInfo.restype = ctypes.c_int32

        out = []
        for i in range(npath.value):
            p = paths[i]
            src_idx = int(p.sourceInfo.modeInfoIdx)
            x = y = w = h = None
            if src_idx != 0xFFFFFFFF and 0 <= src_idx < nmode.value:
                mi = modes[src_idx]
                if mi.infoType == 1:  # SOURCE_MODE
                    sm = mi.u.sourceMode
                    x, y = int(sm.position.x), int(sm.position.y)
                    w, h = int(sm.width), int(sm.height)
            num = int(p.targetInfo.refreshRate.Numerator)
            den = int(p.targetInfo.refreshRate.Denominator)
            hz = int(round(num / den)) if den > 0 and num > 0 else None

            name = None
            devpath = ""
            try:
                dn = _TARGET_DEVICE_NAME()
                dn.header.type = 2  # DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME
                dn.header.size = ctypes.sizeof(_TARGET_DEVICE_NAME)
                dn.header.adapterId = p.targetInfo.adapterId
                dn.header.id = p.targetInfo.id
                if user32.DisplayConfigGetDeviceInfo(ctypes.byref(dn)) == 0:
                    name = _clean_text(str(dn.monitorFriendlyDeviceName))
                    devpath = str(dn.monitorDevicePath or "")
            except Exception:
                pass
            out.append({
                "name": name,
                "w": w if w else None,
                "h": h if h else None,
                "hz": hz,
                "inch": None,
                "primary": bool(x == 0 and y == 0),
                "device_path": devpath,
            })
        if out and not any(d["primary"] for d in out):
            out[0]["primary"] = True
        return out
    except Exception:
        return None


def _fallback_display(records):
    if sys.platform != "win32":
        return []
    try:
        user32 = ctypes.windll.user32
        user32.EnumDisplaySettingsW.argtypes = [
            ctypes.c_wchar_p, ctypes.c_uint32, ctypes.POINTER(_DEVMODEW)]
        user32.EnumDisplaySettingsW.restype = ctypes.c_int
        dm = _DEVMODEW()
        dm.dmSize = ctypes.sizeof(_DEVMODEW)
        ok = user32.EnumDisplaySettingsW(None, 0xFFFFFFFF, ctypes.byref(dm))
        w = int(dm.dmPelsWidth) if ok and dm.dmPelsWidth else None
        h = int(dm.dmPelsHeight) if ok and dm.dmPelsHeight else None
        hz = int(dm.dmDisplayFrequency) if ok and dm.dmDisplayFrequency else None
    except Exception:
        w = h = hz = None
    name = records[0]["name"] if records else None
    inch = records[0].get("inch") if records else None
    if not (name or w or h or hz):
        return []
    return [{"name": name, "w": w, "h": h, "hz": hz, "inch": inch, "primary": True}]


def _detect_displays(monitors, params):
    recs = _monitor_records(monitors, params)
    try:
        raw = _query_display_config()
    except Exception:
        raw = None
    displays = []
    if raw:
        for d in raw:
            inch = None
            dev = _norm_inst(d.get("device_path"))
            if dev:
                for rec in recs:
                    inst = _norm_inst(rec.get("instance"))
                    if inst and (inst == dev or inst in dev or dev in inst):
                        inch = rec.get("inch")
                        break
            displays.append({
                "name": d.get("name"),
                "w": d.get("w"),
                "h": d.get("h"),
                "hz": d.get("hz"),
                "inch": inch,
                "primary": bool(d.get("primary")),
            })
    if not displays:
        try:
            displays = _fallback_display(recs)
        except Exception:
            displays = []
    return displays


# --------------------------------------------------------------------------
#  detect
# --------------------------------------------------------------------------

def detect():
    """Doc cau hinh may; loi truong nao de None, khong nem ra ngoai."""
    ts = int(time.time())
    out = _blank()
    out["ts"] = ts
    if sys.platform != "win32":
        return out
    data = None
    try:
        data = _query_cim()
    except Exception:
        data = None
    if isinstance(data, dict):
        try:
            parsed = _parse_cim(data)
            parsed["ts"] = ts
            out = parsed
        except Exception:
            pass
    try:
        out["gpu"] = _select_gpu(data)
    except Exception:
        pass
    try:
        monitors = _ci_get(data, "monitors", "Monitors") if isinstance(data, dict) else None
        params = _ci_get(data, "monitor_params", "monitorParams") if isinstance(data, dict) else None
        out["displays"] = _detect_displays(monitors, params)
    except Exception:
        out["displays"] = []
    return out


# --------------------------------------------------------------------------
#  build_rig
# --------------------------------------------------------------------------

def _prefer_manual(key, manual_value, detected_value):
    """Giu ten tay khi moi token co so cua ten do duoc deu nam trong ten tay."""
    man = _clean_text(manual_value)
    det = _clean_text(detected_value)
    if not det:
        return bool(man)
    if not man:
        return False
    ml = man.lower()
    tokens = [t for t in _MODEL_TOKEN_RE.findall(det) if any(ch.isdigit() for ch in t)]
    if not tokens:
        return True
    return all(t.lower() in ml for t in tokens)


def _title_case_hw(text):
    s = _clean_text(text)
    if not s:
        return None
    out = []
    for tok in s.split():
        if tok.upper() == "ROG" or any(ch.isdigit() for ch in tok):
            out.append(tok)
        else:
            out.append(tok[:1].upper() + tok[1:].lower())
    return " ".join(out)


def _cpu_display_name(raw):
    clean = clean_cpu_name(raw)
    if not clean:
        return None
    if clean.startswith("AMD ") or clean.startswith("Intel "):
        return clean
    raw_l = str(raw or "").lower()
    low = clean.lower()
    if raw_l.startswith("amd") or low.startswith(("ryzen", "athlon", "epyc", "threadripper")):
        return "AMD " + clean
    if raw_l.startswith("intel") or low.startswith(("core", "xeon", "pentium", "celeron", "ultra")):
        return "Intel " + clean
    return clean


def _cpu_detail(cpu):
    c = cpu.get("cores")
    t = cpu.get("threads")
    if c is not None and t is not None:
        return f"{c}C / {t}T"
    if c is not None:
        return f"{c}C"
    if t is not None:
        return f"{t}T"
    return None


def _detail_segments(detail):
    if not detail:
        return []
    return [seg.strip() for seg in str(detail).split("|") if seg.strip()]


def _gpu_detail(manual_detail, vram_gb):
    if vram_gb is None:
        return manual_detail if manual_detail is not None else ""
    gb_str = f"{_fmt_num(vram_gb)} GB"
    gddr = None
    extras = []
    for seg in _detail_segments(manual_detail):
        if _VRAM_SEG_RE.match(seg):
            m = _GDDR_RE.search(seg)
            if m and not gddr:
                gddr = m.group(0)
            continue
        m = _GDDR_RE.fullmatch(seg)
        if m:
            if not gddr:
                gddr = m.group(0)
            continue
        extras.append(seg)
    base = gb_str + ((" " + gddr) if gddr else "")
    return "  |  ".join([base] + extras)


def _memory_value(ram):
    modules = [m for m in (ram.get("modules") or []) if isinstance(m, dict)]
    total = ram.get("total_gb")
    if total is None:
        gbs = [m.get("gb") for m in modules if m.get("gb") is not None]
        if gbs:
            total = sum(gbs)
    if total is None and not modules:
        return None
    maker = next((_clean_text(m.get("maker")) for m in modules if m.get("maker")), None)
    parts = []
    if maker:
        parts.append(maker)
    if total is not None:
        parts.append(f"{_fmt_num(total)} GB")
    if len(modules) >= 2:
        gbs = [m.get("gb") for m in modules]
        if all(g is not None for g in gbs) and len(set(gbs)) == 1:
            parts.append(f"({len(modules)} x {_fmt_num(gbs[0])} GB)")
        elif all(g is not None for g in gbs):
            parts.append("(" + " + ".join(f"{_fmt_num(g)} GB" for g in gbs) + ")")
        else:
            parts.append(f"({len(modules)} thanh)")
    return " ".join(parts) if parts else None


def _memory_detail(ram):
    typ = _clean_text(ram.get("type"))
    speed = ram.get("speed_mts")
    spec = ""
    if typ and speed is not None:
        spec = f"{typ}-{_fmt_num(speed)}"
    elif typ:
        spec = typ
    elif speed is not None:
        spec = _fmt_num(speed)
    parts = []
    if spec:
        parts.append(spec)
    uniq = []
    for m in ram.get("modules") or []:
        if isinstance(m, dict):
            p = _clean_text(m.get("part"))
            if p and p not in uniq:
                uniq.append(p)
    if uniq:
        parts.append(" / ".join(uniq))
    return "  |  ".join(parts) if parts else None


def _pick_display(displays):
    if not isinstance(displays, (list, tuple)):
        return None
    ds = [d for d in displays if isinstance(d, dict)]
    if not ds:
        return None
    for d in ds:
        if d.get("primary"):
            return d
    return ds[0]


def _display_value(d):
    parts = []
    inch = d.get("inch")
    if inch not in (None, 0):
        parts.append(f'{_fmt_num(inch)}"')
    w, h = d.get("w"), d.get("h")
    if w and h:
        parts.append(label_resolution(w, h))
    hz = d.get("hz")
    if hz not in (None, 0):
        parts.append(f"{_fmt_num(hz)} Hz")
    return " ".join(parts) if parts else None


def _display_detail(d):
    name = _clean_text(d.get("name"))
    w, h = d.get("w"), d.get("h")
    if name and w and h:
        return f"{name}  |  {w} x {h}"
    if name:
        return name
    if w and h:
        return f"{w} x {h}"
    return None


def _extract_gpu_model(name):
    s = _clean_text(name)
    if not s:
        return None
    m = _GPU_MODEL_RE.search(s)
    if m:
        brand = m.group(1).upper()
        num = m.group(2)
        suf = m.group(3)
        model = f"{brand} {num}"
        if suf:
            sl = suf.lower()
            if sl == "ti":
                model += " Ti"
            elif sl == "super":
                model += " Super"
            else:
                model += " " + suf.upper()
        return model
    toks = [t for t in s.split() if any(ch.isdigit() for ch in t)]
    return toks[-1] if toks else s


def build_rig(manual, info):
    """Ghep cau hinh tu dong vao rig.json (giu title/subtitle/item khac)."""
    manual = manual if isinstance(manual, dict) else {}
    info = info if isinstance(info, dict) else {}
    out = {
        "title": manual.get("title"),
        "subtitle": manual.get("subtitle"),
        "items": [],
        "badges": [],
    }
    fields = []

    cpu = info.get("cpu") if isinstance(info.get("cpu"), dict) else None
    board = info.get("board") if isinstance(info.get("board"), dict) else None
    ram = info.get("ram") if isinstance(info.get("ram"), dict) else None
    gpu = info.get("gpu") if isinstance(info.get("gpu"), dict) else None
    disp = _pick_display(info.get("displays"))

    gpu_value_final = None
    cpu_value_final = None

    for item in manual.get("items") or []:
        if not isinstance(item, (list, tuple)) or len(item) < 2:
            out["items"].append(item)
            continue
        key_raw = item[0]
        key = str(key_raw).upper()
        manual_val = item[1]
        manual_det = item[2] if len(item) > 2 else None

        if key not in RIG_KEYS:
            out["items"].append(list(item) if isinstance(item, tuple) else item)
            continue

        val = det = None
        if key == "CPU" and cpu and _clean_text(cpu.get("name")):
            dval = _cpu_display_name(cpu.get("name"))
            if dval:
                val = manual_val if _prefer_manual(key, manual_val, dval) else dval
                det = _cpu_detail(cpu) or manual_det or ""
                cpu_value_final = val
        elif key == "MAINBOARD" and board and _clean_text(board.get("product")):
            dval = _title_case_hw(board.get("product"))
            if dval:
                val = manual_val if _prefer_manual(key, manual_val, dval) else dval
                det = manual_det if manual_det is not None else ""
        elif key == "GPU" and gpu and _clean_text(gpu.get("name")):
            dval = _clean_text(gpu.get("name"))
            if dval:
                val = manual_val if _prefer_manual(key, manual_val, dval) else dval
                det = _gpu_detail(manual_det, gpu.get("vram_gb"))
                gpu_value_final = val
        elif key == "MEMORY" and ram:
            dval = _memory_value(ram)
            ddet = _memory_detail(ram)
            if dval or ddet:
                if dval:
                    val = manual_val if _prefer_manual(key, manual_val, dval) else dval
                else:
                    val = manual_val
                det = ddet if ddet is not None else (manual_det or "")
        elif key == "DISPLAY" and disp:
            dval = _display_value(disp)
            ddet = _display_detail(disp)
            if dval or ddet:
                if dval:
                    val = manual_val if _prefer_manual(key, manual_val, dval) else dval
                else:
                    val = manual_val
                det = ddet if ddet is not None else (manual_det or "")

        if val is None and det is None:
            out["items"].append(list(item) if isinstance(item, tuple) else item)
        else:
            if val is None:
                val = manual_val
            if det is None:
                det = manual_det if manual_det is not None else ""
            out["items"].append([key_raw, val, det])
            fields.append(key_raw)

    # badges: [cpu token, RAM, GPU model, badge thu 4 cua manual]
    old = list(manual.get("badges") or [])

    def old_badge(i):
        return old[i] if 0 <= i < len(old) else None

    cpu_b = None
    if cpu and _clean_text(cpu.get("name")):
        cname = clean_cpu_name(cpu.get("name"))
        if cname:
            toks = cname.split()
            cpu_b = toks[-1] if toks else None
    ram_b = None
    if ram:
        total = ram.get("total_gb")
        typ = _clean_text(ram.get("type"))
        speed = ram.get("speed_mts")
        bp = []
        if total is not None:
            bp.append(f"{_fmt_num(total)} GB")
        if typ and speed is not None:
            bp.append(f"{typ}-{_fmt_num(speed)}")
        elif typ:
            bp.append(typ)
        elif speed is not None:
            bp.append(_fmt_num(speed))
        if bp:
            ram_b = " ".join(bp)
    gpu_b = None
    if gpu and _clean_text(gpu.get("name")):
        gpu_b = _extract_gpu_model(gpu_value_final or gpu.get("name"))

    badges = []
    for i, b in enumerate((cpu_b or old_badge(0), ram_b or old_badge(1), gpu_b or old_badge(2))):
        if b:
            badges.append(b)
    if len(old) > 3:
        badges.append(old[3])
    out["badges"] = badges

    out["auto"] = {"ts": info.get("ts"), "fields": fields}
    return out
