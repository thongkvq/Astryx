#!/usr/bin/env python3
"""
Driver man LCD 5" tren ASUS ROG Crosshair X870E Glacial / Extreme (khong can Armoury Crate)
+ cau hinh, cam bien, vong chay thong so cho Astryx.

Giao thuc lay tu OpenRGB-ASUS-LCD-Plugin (ImaEternal) / X870E-LCD-Tool:
  - HID interface 1 (MI_01): report 0xEC, 65 byte  -> lenh dieu khien
  - Bulk EP 0x02 tren interface 0 (MI_00, can WinUSB) -> du lieu anh JPEG, khoi 4096 byte

Lenh chan doan (astryx.py chuyen tiep):  --list-sensors | --aura-info | --aura-test3
"""

import argparse
import ctypes
import io
import json
import os
import re
import struct
import sys
import threading
import time
import traceback

import aqua_d5next
import aqua_leakshield
import hwinfo_vsb

ASUS_VID = 0x0B05
BOARDS = {
    0x1D93: "ROG Crosshair X870E Glacial",
    0x1C83: "ROG Crosshair X870E Extreme",
}
PANEL_W, PANEL_H = 720, 1280
REPORT_ID = 0xEC
PACKET_LEN = 65
BULK_EP_OUT = 0x02
BULK_CHUNK = 4096

MODE_OFF, MODE_WALLPAPER, MODE_SLOT, MODE_ANIM, MODE_HWMON = range(5)


def config_path():
    base = os.environ.get("APPDATA") or os.path.expanduser("~")
    d = os.path.join(base, "RogLcdStudio")
    os.makedirs(d, exist_ok=True)
    return os.path.join(d, "config.json")


DEFAULT_CONFIG = {
    "pid": 0x1D93,
    "mode": MODE_SLOT,
    "mode_index": 0,
    "brightness": 80,
    "standby_wallpaper": False,
    "close_to_tray": True,
    "image": {"path": "", "fit": "cover", "rotate": 0, "quality": 90, "slot": 0},
    "slideshow": {"paths": [], "base_slot": 100, "max_frames": 30, "fps": 5},
    "live": {
        "source": "lhm",
        "cpu_interval": 1.0,
        "ram_interval": 10.0,
        "layout": "2 dòng",
        "theme": 0,
        "interval": 1.0,
        "rows": [
            {"label": "CPU", "sensor": "[Tổng hợp] CPU Package (Tctl/Tdie)", "fmt": "{:.0f}"},
            {"label": "RAM", "sensor": "[Tổng hợp] RAM nóng nhất (SPD Hub)", "fmt": "{:.1f}"},
            {"label": "", "sensor": "", "fmt": "{:.0f}"},
            {"label": "", "sensor": "", "fmt": "{:.0f}"},
            {"label": "", "sensor": "", "fmt": "{:.0f}"},
            {"label": "", "sensor": "", "fmt": "{:.0f}"},
        ],
    },
}


# ten cu (khong dau, ban <= 1.1) -> ten moi; chi dung de doc config cu
_LEGACY = [("[Tong hop] CPU Package (Tctl/Tdie)", "[Tổng hợp] CPU Package (Tctl/Tdie)"),
           ("[Tong hop] RAM nong nhat (SPD Hub)", "[Tổng hợp] RAM nóng nhất (SPD Hub)"),
           ("[Tu doc] ", "[Tự đọc] "), ("[Co ban] ", "[Cơ bản] ")]
_LEGACY_MODE = {"Theo nhiet do": "Theo nhiệt độ"}


def _migrate(cfg):
    def fix(k):
        if isinstance(k, str):
            for old, new in _LEGACY:
                if k.startswith(old):
                    return new + k[len(old):]
        return k
    for r in cfg.get("live", {}).get("rows", []):
        r["sensor"] = fix(r.get("sensor", ""))
    g = cfg.get("gpu") or {}
    if isinstance(g.get("temp_led"), dict):
        g["temp_led"]["source"] = fix(g["temp_led"].get("source"))
    if g.get("rgb_mode") in _LEGACY_MODE:
        g["rgb_mode"] = _LEGACY_MODE[g["rgb_mode"]]
    for z in g.get("rgb_zones", []) or []:
        if z.get("mode") in _LEGACY_MODE:
            z["mode"] = _LEGACY_MODE[z["mode"]]
    lv = cfg.get("live", {})
    if isinstance(lv.get("layout"), str):
        lv["layout"] = lv["layout"].replace(" dong", " dòng").replace("Nhieu", "Nhiều")
    return cfg


def load_config():
    cfg = json.loads(json.dumps(DEFAULT_CONFIG))
    try:
        with open(config_path(), "r", encoding="utf-8") as f:
            user = json.load(f)
        for k, v in user.items():
            if isinstance(v, dict) and isinstance(cfg.get(k), dict):
                cfg[k].update(v)
            else:
                cfg[k] = v
    except FileNotFoundError:
        pass
    except Exception:
        traceback.print_exc()
    return _migrate(cfg)


def save_config(cfg):
    with open(config_path(), "w", encoding="utf-8") as f:
        json.dump(cfg, f, indent=2, ensure_ascii=False)


# --------------------------------------------------------------------------- #
#  Image helpers
# --------------------------------------------------------------------------- #

def patch_jfif_component_ids(jpeg: bytearray) -> bytearray:
    """Bo giai ma JPEG phan cung STM32H7 can component ID 1,2,3 (khong phai 0,1,2)."""
    i, n = 0, len(jpeg)
    while i + 1 < n:
        if jpeg[i] != 0xFF:
            i += 1
            continue
        while i + 1 < n and jpeg[i + 1] == 0xFF:
            i += 1
        if i + 1 >= n:
            break
        m = jpeg[i + 1]
        if m in (0x00, 0x01, 0xD8, 0xD9) or 0xD0 <= m <= 0xD7:
            i += 2
            continue
        if i + 3 >= n:
            break
        seg = (jpeg[i + 2] << 8) | jpeg[i + 3]
        if m == 0xC0 and i + 9 < n:
            for c in range(jpeg[i + 9]):
                off = i + 10 + c * 3
                if off < n and jpeg[off] == c:
                    jpeg[off] = c + 1
        elif m == 0xDA and i + 4 < n:
            for c in range(jpeg[i + 4]):
                off = i + 5 + c * 2
                if off < n and jpeg[off] == c:
                    jpeg[off] = c + 1
            break
        i += 2 + seg
    return jpeg


def prepare_image(img, fit="cover", rotate=0, w=PANEL_W, h=PANEL_H):
    """Tra ve anh PIL RGB dung kich thuoc panel (720x1280 doc)."""
    from PIL import Image, ImageOps
    img = ImageOps.exif_transpose(img)
    if img.mode in ("RGBA", "LA", "P"):
        img = img.convert("RGBA")
        bg = Image.new("RGB", img.size, (0, 0, 0))
        bg.paste(img, mask=img.split()[-1])
        img = bg
    else:
        img = img.convert("RGB")
    # rotate = goc xoay theo chieu kim dong ho khi nhin man that
    if rotate:
        img = img.rotate(-rotate, expand=True)
    if fit == "stretch":
        return img.resize((w, h), Image.LANCZOS)
    if fit == "fit":
        out = Image.new("RGB", (w, h), (0, 0, 0))
        tmp = ImageOps.contain(img, (w, h), Image.LANCZOS)
        out.paste(tmp, ((w - tmp.width) // 2, (h - tmp.height) // 2))
        return out
    return ImageOps.fit(img, (w, h), Image.LANCZOS)  # cover


def encode_jpeg(img, quality=90) -> bytes:
    buf = io.BytesIO()
    img.save(buf, "JPEG", quality=max(10, min(100, int(quality))),
             subsampling=2, optimize=False, progressive=False)
    return bytes(patch_jfif_component_ids(bytearray(buf.getvalue())))


# --------------------------------------------------------------------------- #
#  Device protocol
# --------------------------------------------------------------------------- #

class LcdError(Exception):
    pass


def ascii_fold(text):
    """Bo dau tieng Viet (man main chi ve duoc ASCII): 'Nhiệt độ' -> 'Nhiet do'."""
    import unicodedata
    t = (text or "").replace("đ", "d").replace("Đ", "D").replace("°", "")
    return "".join(c for c in unicodedata.normalize("NFD", t) if not unicodedata.combining(c))


def panel_value(text, limit=43):
    """Byte UTF-8 cua chu so gui len man that. Do tren man 24/12/2026: font firmware co san
    ky tu gop U+2103 (do C), con dau do rieng (U+00B0, U+00BA, U+02DA) thi khong ve duoc.
    '49°C' -> '49\u2103'; ky tu khac van chi ASCII; cat theo limit byte, khong cat giua ky tu."""
    t = re.sub(r"\s*°\s*C\b", "\u2103", text or "")
    t = ascii_fold(re.sub(r"\s*°\s*", " ", t)).strip()
    t = "".join(c for c in t if c.isascii() or c == "\u2103")
    return t.encode("utf-8")[:limit].decode("utf-8", "ignore").encode("utf-8")


def _pkt(*body):
    p = bytearray(PACKET_LEN)
    p[0] = REPORT_ID
    for i, b in enumerate(body):
        p[1 + i] = b & 0xFF
    return p


class LcdDevice:
    def __init__(self, log=print):
        self.log = log
        self.hid = None
        self.usb = None
        self.pid = None
        self.lock = threading.RLock()

    # ---------- open / close ----------
    @staticmethod
    def detect():
        import hid
        found = []
        for d in hid.enumerate(ASUS_VID, 0):
            if d["product_id"] in BOARDS and d["product_id"] not in found:
                found.append(d["product_id"])
        return found

    def open(self, pid=None, need_bulk=True):
        import hid
        with self.lock:
            self.close()
            pids = [pid] if pid else self.detect()
            if not pids:
                raise LcdError("Không thấy màn LCD (VID 0B05, PID 1D93/1C83). "
                               "Kiểm tra Armoury Crate / LightingService đã tắt chưa.")
            pid = pids[0]
            devs = hid.enumerate(ASUS_VID, pid)
            chosen = next((d for d in devs if d.get("interface_number") in (1, -1)), None) \
                or (devs[0] if devs else None)
            if not chosen:
                raise LcdError("Không mở được HID interface.")
            h = hid.device()
            h.open_path(chosen["path"])
            self.hid = h
            self.pid = pid
            self.log(f"Đã mở HID: {BOARDS.get(pid, hex(pid))} (interface {chosen.get('interface_number')})")
            if need_bulk:
                self._open_bulk()
            return pid

    def _open_bulk(self):
        if self.usb is not None:
            return
        import usb.core
        import usb.util
        backend = None
        try:
            import libusb_package
            backend = libusb_package.get_libusb1_backend()
        except Exception:
            pass
        dev = usb.core.find(idVendor=ASUS_VID, idProduct=self.pid, backend=backend)
        if dev is None:
            raise LcdError("Không mở được Bulk USB. Cần cài driver WinUSB cho interface 0 (MI_00) "
                           "bằng Zadig - xem HUONG_DAN.md.")
        try:
            if sys.platform != "win32":
                try:
                    if dev.is_kernel_driver_active(0):
                        dev.detach_kernel_driver(0)
                except Exception:
                    pass
            usb.util.claim_interface(dev, 0)
        except Exception as e:
            raise LcdError(f"Không claim được interface 0: {e}. Kiểm tra driver WinUSB (Zadig).")
        self.usb = dev
        self.log("Đã mở Bulk EP 0x02 (interface 0).")

    def close(self):
        with self.lock:
            if self.hid:
                try:
                    self.hid.close()
                except Exception:
                    pass
                self.hid = None
            if self.usb is not None:
                try:
                    import usb.util
                    usb.util.release_interface(self.usb, 0)
                    usb.util.dispose_resources(self.usb)
                except Exception:
                    pass
                self.usb = None

    @property
    def is_open(self):
        return self.hid is not None

    # ---------- low level ----------
    def _send(self, pkt):
        if not self.hid:
            raise LcdError("Chưa kết nối thiết bị.")
        n = self.hid.write(bytes(pkt))
        if n < 0:
            raise LcdError("hid_write lỗi.")
        time.sleep(0.005)

    def _drain(self):
        while True:
            r = self.hid.read(PACKET_LEN, 20)
            if not r:
                break

    def _wait(self, prefix, timeout_ms, idx3=None):
        end = time.monotonic() + timeout_ms / 1000
        while time.monotonic() < end:
            r = self.hid.read(PACKET_LEN, 50)
            if r and len(r) >= len(prefix) and bytes(r[:len(prefix)]) == bytes(prefix):
                if idx3 is None or (len(r) >= 4 and r[3] == idx3):
                    return True
        return False

    # ---------- commands ----------
    def set_mode(self, mode, index=0):
        with self.lock:
            self._send(_pkt(0xDC))
            if mode == MODE_OFF:
                p = _pkt(0x51, 0x00)
            elif mode == MODE_WALLPAPER:
                p = _pkt(0x51, 0x11, 0x00, index)
            elif mode == MODE_SLOT:
                p = _pkt(0x51, 0x11, 0x01, index)
            elif mode == MODE_ANIM:
                p = _pkt(0x51, 0x14, 0x00, index)
            elif mode == MODE_HWMON:
                p = _pkt(0x51, 0x21)
            else:
                raise LcdError(f"Chế độ không hợp lệ: {mode}")
            self._send(p)

    def set_brightness(self, level, standby_wallpaper=False):
        v = max(0, min(100, int(level)))
        p = _pkt(0x5C, 0x01)
        p[5] = v
        p[9] = v
        p[10] = 0x14
        p[15] = v
        p[16] = 0x14 if standby_wallpaper else 0x00
        with self.lock:
            self._send(p)

    def init_hw_monitor(self, layout=4, theme=0):
        """0x52: [cmd, 0, layout, 0, theme]. Driver ASUS (AacAIOFanHal) cung chi gui
        dung cac truong nay cho main 0x1D93 -> mau chu do firmware quyet dinh theo theme."""
        with self.lock:
            self._send(_pkt(0xDC))
            self._send(_pkt(0x52, 0x00, layout, 0x00, theme))
            self.set_mode(MODE_HWMON)

    def update_telemetry(self, slot, label, value):
        p = _pkt(0x53, slot)
        lb = ascii_fold(label).encode("ascii", "ignore")[:17]     # font firmware khong co dau
        vb = panel_value(value)
        p[3:3 + len(lb)] = lb
        p[21:21 + len(vb)] = vb
        with self.lock:
            self._send(p)

    def delete_slot(self, slot, reset_mode=True):
        with self.lock:
            self._drain()
            self._send(_pkt(0x72, 0x01, 0x01, slot))
            time.sleep(0.05)
            self._send(_pkt(0x73, 0x03, 0x00))
            ok = self._wait([0xEE, 0x13], 4000, 0x03)
            self._send(_pkt(0x72, 0x01, 0x00))
            time.sleep(0.05)
            if reset_mode:
                self.set_mode(MODE_WALLPAPER, 0)
            return ok

    def delete_slots(self, slots, progress=None):
        """Xoa nhieu slot, chi ve hinh nen 0 mot lan o cuoi."""
        failed = []
        for k, s_ in enumerate(slots):
            if not self.delete_slot(s_, reset_mode=False):
                failed.append(s_)
            if progress:
                progress(k + 1, len(slots), s_)
        self.set_mode(MODE_WALLPAPER, 0)
        return failed

    def _exit_flash(self):
        try:
            self._send(_pkt(0x72, 0x01, 0x00))
        except Exception:
            pass
        time.sleep(0.05)

    def upload_jpeg(self, jpeg: bytes, slot: int, show=True, progress=None):
        if not jpeg:
            raise LcdError("Dữ liệu JPEG rỗng.")
        with self.lock:
            self._open_bulk()
            self._drain()
            self._send(_pkt(0x71, 0x01, 0x01))           # prep
            self._wait([0xEE, 0x12], 1000)
            self._send(_pkt(0xF1))                        # sync
            time.sleep(0.05)
            self._drain()
            self._send(_pkt(0x72, 0x01, 0x01, slot))      # enable flash write
            time.sleep(0.05)
            self._drain()
            self._send(_pkt(0x73, 0x01))                  # start transfer
            self._wait([0xEE, 0x13], 1000, 0x01)
            size = len(jpeg)
            self._send(_pkt(0x7F, 0x02, *struct.pack("<I", size)))
            time.sleep(0.05)
            self._drain()

            padded_len = ((size + BULK_CHUNK - 1) // BULK_CHUNK) * BULK_CHUNK
            data = jpeg + b"\x00" * (padded_len - size)
            try:
                for off in range(0, padded_len, BULK_CHUNK):
                    n = self.usb.write(BULK_EP_OUT, data[off:off + BULK_CHUNK], 5000)
                    if n != BULK_CHUNK:
                        raise LcdError(f"Bulk ghi thieu tai offset {off} ({n} byte).")
                    if not self._wait([0xEE, 0x14], 2000):
                        raise LcdError("Hết thời gian chờ ACK chunk (EE 14).")
                    if progress:
                        progress((off + BULK_CHUNK) / padded_len)
                time.sleep(0.05)
                self._send(_pkt(0x73, 0xFF))              # finalize
                if not self._wait([0xEE, 0x13], 5000, 0xFF):
                    raise LcdError("Hết thời gian chờ ACK ghi flash (EE 13 .. FF).")
            except Exception:
                self._exit_flash()
                raise
            self._exit_flash()
            if show:
                self.set_mode(MODE_SLOT, slot)


# --------------------------------------------------------------------------- #
#  Sensors
# --------------------------------------------------------------------------- #

class HwinfoSensors:
    """Doc shared memory cua HWiNFO64 (bat 'Shared Memory Support' trong Settings)."""
    NAMES = ["Global\\HWiNFO_SENS_SM2", "HWiNFO_SENS_SM2"]
    HDR = struct.Struct("<IIIqIIIIII")
    RD = struct.Struct("<III128s128s16sdddd")
    SN = struct.Struct("<II128s128s")

    def __init__(self):
        self.ok = False
        if sys.platform != "win32":
            return
        k = ctypes.windll.kernel32
        k.OpenFileMappingW.restype = ctypes.c_void_p
        k.OpenFileMappingW.argtypes = [ctypes.c_uint32, ctypes.c_int, ctypes.c_wchar_p]
        k.MapViewOfFile.restype = ctypes.c_void_p
        k.MapViewOfFile.argtypes = [ctypes.c_void_p, ctypes.c_uint32, ctypes.c_uint32,
                                    ctypes.c_uint32, ctypes.c_size_t]
        k.UnmapViewOfFile.argtypes = [ctypes.c_void_p]
        k.CloseHandle.argtypes = [ctypes.c_void_p]
        self.k = k

    def read(self):
        if sys.platform != "win32":
            return {}
        k = self.k
        h = None
        for name in self.NAMES:
            h = k.OpenFileMappingW(0x0004, 0, name)
            if h:
                break
        if not h:
            self.ok = False
            return {}
        addr = k.MapViewOfFile(h, 0x0004, 0, 0, 0)
        if not addr:
            k.CloseHandle(h)
            return {}
        try:
            hdr = self.HDR.unpack(ctypes.string_at(addr, self.HDR.size))
            sig, _, _, _, s_off, s_size, s_num, r_off, r_size, r_num = hdr
            if sig not in (0x53695748, 0x44414544):  # 'HWiS' / 'DEAD'
                return {}
            sensors = []
            for i in range(s_num):
                raw = ctypes.string_at(addr + s_off + i * s_size, self.SN.size)
                _, _, _, user = self.SN.unpack(raw)
                sensors.append(user.split(b"\0", 1)[0].decode("latin-1", "replace"))
            out = {}
            for i in range(r_num):
                raw = ctypes.string_at(addr + r_off + i * r_size, self.RD.size)
                _, sidx, _, _, label, unit, val, *_ = self.RD.unpack(raw)
                lab = label.split(b"\0", 1)[0].decode("latin-1", "replace")
                un = unit.split(b"\0", 1)[0].decode("latin-1", "replace")
                sname = sensors[sidx] if sidx < len(sensors) else "?"
                out[f"{sname} / {lab}"] = (val, un)
            self.ok = True
            return out
        finally:
            k.UnmapViewOfFile(addr)
            k.CloseHandle(h)


class BasicSensors:
    """psutil + NVML: CPU load, RAM, GPU temp/load/power/clock."""

    def __init__(self):
        self.nv = None
        try:
            import pynvml
            pynvml.nvmlInit()
            self.nv = pynvml
            self.gpu = pynvml.nvmlDeviceGetHandleByIndex(0)
        except Exception:
            self.nv = None
        try:
            import psutil
            self.ps = psutil
            psutil.cpu_percent(None)
        except Exception:
            self.ps = None

    def read(self):
        out = {}
        if self.ps:
            ps = self.ps
            out["CPU / Load"] = (ps.cpu_percent(None), "%")
            freq = ps.cpu_freq()
            if freq:
                out["CPU / Clock"] = (freq.current, "MHz")
            vm = ps.virtual_memory()
            out["RAM / Used"] = (vm.used / 2**30, "GB")
            out["RAM / Load"] = (vm.percent, "%")
        if self.nv:
            nv, g = self.nv, self.gpu
            try:
                out["GPU / Temp"] = (nv.nvmlDeviceGetTemperature(g, 0), "°C")
                u = nv.nvmlDeviceGetUtilizationRates(g)
                out["GPU / Load"] = (u.gpu, "%")
                out["GPU / Power"] = (nv.nvmlDeviceGetPowerUsage(g) / 1000, "W")
                out["GPU / Clock"] = (nv.nvmlDeviceGetClockInfo(g, 0), "MHz")
                m = nv.nvmlDeviceGetMemoryInfo(g)
                out["GPU / VRAM Used"] = (m.used / 2**30, "GB")
            except Exception:
                pass
        return out


VIRTUAL_CPU = "[Tổng hợp] CPU Package (Tctl/Tdie)"
VIRTUAL_RAM = "[Tổng hợp] RAM nóng nhất (SPD Hub)"
VIRTUAL_FPS = "[Tổng hợp] FPS (game đang chạy)"      # v2.3.2: PresentMon, xem fps_pm.py
VIRTUAL_WATER = "[Tổng hợp] Nhiệt nước làm mát"

# Cac truong LEAKSHIELD co gia tri -> khoa hub "[LEAKSHIELD] <nhan>".
_LEAK_HUB_FIELDS = (
    ("pressure_mbar", "Áp suất", "mbar"),
    ("pressure_min", "Áp suất thấp nhất", "mbar"),
    ("pressure_target", "Áp suất mục tiêu", "mbar"),
    ("pressure_max", "Áp suất cao nhất", "mbar"),
    ("temp1", "Nhiệt độ 1", "°C"),
    ("temp2", "Nhiệt độ 2", "°C"),
    ("pump_rpm", "Tốc độ bơm", "RPM"),
    ("flow_lh", "Lưu lượng", "l/h"),
    ("reservoir_ml", "Dung tích bình", "ml"),
    ("filled_ml", "Mức nước", "ml"),
)


def leakshield_keys(snap):
    """Snapshot LEAKSHIELD -> cac khoa hub co gia tri."""
    out = {}
    if not isinstance(snap, dict):
        return out
    for field, label, unit in _LEAK_HUB_FIELDS:
        v = snap.get(field)
        if v is None:
            continue
        try:
            fv = float(v)
        except (TypeError, ValueError):
            continue
        out[f"[LEAKSHIELD] {label}"] = (fv, unit)
    return out


# Cac duong dan D5 NEXT co gia tri -> khoa hub "[D5 NEXT] <nhan>".
_D5NEXT_HUB_FIELDS = (
    ("coolant", "Nhiệt độ nước", "°C"),
    ("pump.rpm", "Tốc độ bơm", "RPM"),
    ("pump.pct", "Mức bơm", "%"),
    ("pump.watt", "Công suất bơm", "W"),
    ("fan.rpm", "Tốc độ quạt", "RPM"),
    ("flow_lh", "Lưu lượng", "l/h"),
)


def d5next_keys(snap):
    """Snapshot D5 NEXT -> cac khoa hub co gia tri."""
    out = {}
    if not isinstance(snap, dict):
        return out
    for path, label, unit in _D5NEXT_HUB_FIELDS:
        v = snap
        for part in path.split("."):
            if not isinstance(v, dict):
                v = None
                break
            v = v.get(part)
        if v is None:
            continue
        try:
            fv = float(v)
        except (TypeError, ValueError):
            continue
        # Quat 0 = khong quay (hoac khong cam) -> bo, tranh hien gia tri vo nghia.
        if path == "fan.rpm" and fv <= 0:
            continue
        out[f"[D5 NEXT] {label}"] = (fv, unit)
    return out


def _key_parts(key):
    pref, sensor, label = "", "", str(key or "")
    rest = label
    if rest.startswith("[") and "]" in rest:
        i = rest.find("]")
        pref = rest[1:i].strip().lower()
        rest = rest[i + 1:].strip()
    if " / " in rest:
        sensor, label = rest.rsplit(" / ", 1)
    else:
        label = rest
    return pref, sensor.strip().lower(), label.strip().lower()


def _raw_value(raw):
    if isinstance(raw, (tuple, list)):
        return raw[0] if raw else None
    return raw


def find_water_key(data, source="auto"):
    """Khoa nhiet nuoc dang dung: 'auto' -> T_Sensor cua HWiNFO; hoac khoa nguoi dung chon."""
    if not isinstance(data, dict):
        return None
    src = str(source or "auto").strip() or "auto"
    if src != "auto":
        return src if src in data else None

    rows = []
    for k in data:
        if k == VIRTUAL_WATER:
            continue
        pref, sensor, label = _key_parts(k)
        rows.append((k, pref, sensor, label, _raw_value(data.get(k))))

    def pick(pred):
        for k, pref, sensor, label, val in rows:
            if val is not None and pred(pref, sensor, label):
                return k
        for k, pref, sensor, label, val in rows:
            if pred(pref, sensor, label):
                return k
        return None

    def is_hw(pref):
        return pref in ("hwinfo", "hwinfo-reg")

    found = pick(lambda p, s, l: is_hw(p) and l.startswith("t_sensor"))
    if found:
        return found
    found = pick(lambda p, s, l: l.startswith("t_sensor"))
    if found:
        return found
    water_labels = ("water temperature", "nhiệt độ nước", "nhiệt độ nước làm mát")
    found = pick(lambda p, s, l: is_hw(p) and any(w in l for w in water_labels))
    if found:
        return found
    return pick(lambda p, s, l: any(w in l for w in water_labels))


class SensorHub:
    def __init__(self, source="auto", cpu_interval=1.0, ram_interval=10.0, log=print,
                 water_source="auto"):
        self.source = source
        self.log = log
        self.water_source = water_source
        self.hw = HwinfoSensors() if source in ("auto", "hwinfo") else None
        self.basic = BasicSensors() if source in ("auto", "basic") else None
        self.lhm = None
        if source in ("lhm", "auto"):
            try:
                import sensor_lhm
                if source == "lhm" or (os.path.isdir(sensor_lhm.LHM_DIR) and sensor_lhm.is_admin()):
                    self.lhm = sensor_lhm.get_reader(cpu_interval, ram_interval, True, log)
            except Exception as e:
                log(f"Tự đọc cảm biến lỗi: {e}")

    def read(self):
        data = {}
        if self.basic:
            data.update({"[Cơ bản] " + k: v for k, v in self.basic.read().items()})
        hw = {}
        if self.hw:
            hw = self.hw.read()
            data.update({"[HWiNFO] " + k: v for k, v in hw.items()})
            data.update(self._virtual(hw))
        # Shared memory tat / khong co: doc registry VSB cua HWiNFO (T_Sensor...).
        if not hw:
            try:
                reg = hwinfo_vsb.read()
            except Exception:
                reg = {}
            if reg:
                data.update({"[HWiNFO-REG] " + k: v for k, v in reg.items()})
        if self.lhm:
            import sensor_lhm
            vals = self.lhm.read()
            data.update({"[Tự đọc] " + k: v for k, v in vals.items()})
            v = sensor_lhm.virtual(vals)
            if "cpu" in v:
                data[VIRTUAL_CPU] = v["cpu"]
            if "ram" in v:
                data[VIRTUAL_RAM] = v["ram"]
        try:
            snap = aqua_leakshield.shared(self.log).start().snapshot()
            data.update(leakshield_keys(snap))
        except Exception:
            pass
        try:
            snap = aqua_d5next.shared(self.log).start().snapshot()
            data.update(d5next_keys(snap))
        except Exception:
            pass
        # Nhiet nuoc tong hop (theo cfg water source: auto = T_Sensor HWiNFO).
        try:
            src = self.water_source() if callable(self.water_source) else self.water_source
        except Exception:
            src = "auto"
        wkey = find_water_key(data, src)
        wval = None
        if wkey:
            raw = _raw_value(data.get(wkey))
            if raw is not None:
                try:
                    wval = float(raw)
                except (TypeError, ValueError):
                    wval = None
        data[VIRTUAL_WATER] = (wval, "°C")
        # FPS luon co trong danh sach de chon; None = PresentMon chua chay / khong co game (man hien "--")
        try:
            import fps_pm
            data[VIRTUAL_FPS] = (fps_pm.current_fps(), "")
        except Exception:
            data[VIRTUAL_FPS] = (None, "")
        return data

    @staticmethod
    def _virtual(hw):
        """Cam bien tong hop: nhiet do CPU package, RAM nong nhat."""
        out = {}
        cpu = None
        for want in ("CPU (Tctl/Tdie)", "CPU Package", "CPU Tctl", "CPU Die (average)"):
            for k, (v, u) in hw.items():
                if k.endswith("/ " + want) and "C" in u:
                    cpu = (v, u)
                    break
            if cpu:
                break
        if cpu:
            out[VIRTUAL_CPU] = cpu
        rams = [(v, u) for k, (v, u) in hw.items()
                if "C" in u and 0 < v < 150 and (
                    "SPD Hub Temperature" in k or
                    ("DIMM" in k.split(" / ")[0] and "Temperature" in k))]
        if rams:
            out[VIRTUAL_RAM] = max(rams, key=lambda x: x[0])
        return out


def guess_unit(key):
    """Doan don vi tu ten cam bien khi nguon khong tra ve don vi."""
    k = (key or "").lower()
    if key in (VIRTUAL_CPU, VIRTUAL_RAM, VIRTUAL_WATER) or any(t in k for t in ("temp", "tctl", "tdie", "nhiet", "hot spot", "hotspot")):
        return "\u00b0C"
    if any(t in k for t in ("power", "ppt", "watt", "cong suat")):
        return "W"
    if any(t in k for t in ("load", "usage", "utiliz")):
        return "%"
    if "clock" in k or "mhz" in k:
        return "MHz"
    if "rpm" in k or "fan" in k:
        return "RPM"
    if "volt" in k or "vcore" in k:
        return "V"
    return ""


def norm_unit(unit, key=""):
    """Don vi chuan de hien trong app. Doi sang bang ky tu cua man main o update_telemetry."""
    u = (unit or "").replace("\u00c2", "").strip()     # 'Â°C' (HWiNFO doc sai bang ma) -> '°C'
    if u.upper() in ("C", "\u00b0C", "\u2103") or (u.upper().endswith("C") and "deg" in u.lower()):
        u = "\u00b0C"
    return u or guess_unit(key)


def join_unit(num, unit):
    """'49°C', '3%' viet lien; '53 W', '1200 RPM' cach mot khoang."""
    if not unit:
        return num
    return f"{num}{unit}" if unit[0] in "\u00b0%" else f"{num} {unit}"


def format_value(val, unit, fmt, key=""):
    try:
        s = (fmt or "{:.0f}").format(val)
    except Exception:
        s = f"{val:.0f}"
    return join_unit(s, norm_unit(unit, key))


class LiveRunner:
    def __init__(self, dev: LcdDevice, cfg, log=print):
        self.dev, self.cfg, self.log = dev, cfg, log
        self.stop_evt = threading.Event()
        self.thread = None
        self.on_update = None

    def start(self):
        self.stop()
        self.stop_evt.clear()
        self.thread = threading.Thread(target=self._run, daemon=True)
        self.thread.start()

    def stop(self):
        self.stop_evt.set()
        if self.thread and self.thread.is_alive():
            self.thread.join(timeout=3)
        self.thread = None

    @property
    def running(self):
        return self.thread is not None and self.thread.is_alive()

    def _run(self):
        live = self.cfg["live"]
        hub = SensorHub(live.get("source", "auto"), live.get("cpu_interval", 1.0),
                        live.get("ram_interval", 10.0), self.log,
                        water_source=lambda: (((self.cfg.get("water") or {}).get("source")) or "auto"))
        theme = int(live.get("theme", 0))
        try:
            import ui_extras as _UX
            cap = _UX.HW_MAX.get(theme % _UX.HW_THEMES, 3)
        except Exception:
            _UX, cap = None, 5
        n_rows = max(1, min(cap, len([r for r in live["rows"] if r.get("sensor")])))
        push = True
        try:
            # byte bo cuc = so dong - 1 (giong driver ASUS: Single..Multi = 0..4)
            self.dev.init_hw_monitor(n_rows - 1, theme)
            self.log("Bật chế độ Hardware Monitor, đang đẩy thông số...")
        except Exception as e:
            # khong mo duoc man -> van doc cam bien de tab Tong quan hien so that
            push = False
            self.log(f"Chưa đẩy được lên màn main ({e}) – vẫn đọc cảm biến cho phần xem trước.")
        # dong 1,2,3... trong app = vi tri tu tren xuong tren man
        order = _UX.slot_order(theme, n_rows) if _UX else list(range(n_rows))
        warned = set()
        # co dong FPS -> bat PresentMon (tat lai khi dung LiveRunner)
        use_fps = any(r["sensor"] == VIRTUAL_FPS for r in [r for r in live["rows"] if r.get("sensor")][:n_rows])
        if use_fps:
            try:
                import fps_pm
                fps_pm.acquire(self.log)
            except Exception as e:
                use_fps = False
                self.log(f"FPS: không bật được ({e})")
        try:
            self._loop(hub, live, n_rows, order, push, warned)
        finally:
            if use_fps:
                try:
                    import fps_pm
                    fps_pm.release()
                except Exception:
                    pass

    def _loop(self, hub, live, n_rows, order, push, warned):
        while not self.stop_evt.is_set():
            t0 = time.monotonic()
            try:
                data = hub.read()
                shown = []
                for i, row in enumerate([r for r in live["rows"] if r.get("sensor")][:n_rows]):
                    key, label, fmt = row["sensor"], row.get("label", ""), row.get("fmt")
                    # dong FPS: khong choi game -> hien cam bien thay the (ten + so rieng)
                    if key == VIRTUAL_FPS and row.get("alt_sensor") and (data.get(key) or (None,))[0] is None:
                        key = row["alt_sensor"]
                        label = row.get("alt_label") or label
                        fmt = None
                    if key in data:
                        val, unit = data[key]
                        txt = "--" if val is None else format_value(val, unit, fmt, key)
                    else:
                        txt = "--"
                        if key not in warned:
                            warned.add(key)
                            self.log(f"Không tìm thấy cảm biến: {key}")
                    if push:
                        try:
                            self.dev.update_telemetry(order[i], label, txt)
                        except Exception as e:
                            push = False
                            self.log(f"Mất kết nối màn main ({e}) – chỉ còn xem trước.")
                    shown.append((label, txt))
                if self.on_update:
                    self.on_update(shown)
            except Exception as e:
                self.log(f"Lỗi live: {e}")
                time.sleep(2)
            dt = float(live.get("interval", 1.0)) - (time.monotonic() - t0)
            self.stop_evt.wait(max(0.2, dt))


class SlideshowRunner:
    """Phat nhieu slot luan phien (anh dong) - chi ghi flash 1 lan luc nap."""

    def __init__(self, dev, log=print):
        self.dev, self.log = dev, log
        self.stop_evt = threading.Event()
        self.thread = None

    def start(self, base, count, fps):
        self.stop()
        self.stop_evt.clear()
        self.thread = threading.Thread(target=self._run, args=(base, count, fps), daemon=True)
        self.thread.start()

    def stop(self):
        self.stop_evt.set()
        if self.thread and self.thread.is_alive():
            self.thread.join(timeout=3)
        self.thread = None

    @property
    def running(self):
        return self.thread is not None and self.thread.is_alive()

    def _run(self, base, count, fps):
        period = 1.0 / max(0.5, min(30.0, fps))
        i = 0
        while not self.stop_evt.is_set():
            t0 = time.monotonic()
            try:
                self.dev.set_mode(MODE_SLOT, base + i)
            except Exception as e:
                self.log(f"Lỗi slideshow: {e}")
                return
            i = (i + 1) % count
            self.stop_evt.wait(max(0.0, period - (time.monotonic() - t0)))


# --------------------------------------------------------------------------- #
#  CLI
# --------------------------------------------------------------------------- #

def main():
    """Lenh chan doan (khong mo giao dien). Giao dien: astryx.py / Astryx.exe."""
    # Log co dau: tranh UnicodeEncodeError khi console/file khong phai UTF-8
    for st in (sys.stdout, sys.stderr):
        try:
            st.reconfigure(encoding="utf-8", errors="replace")
        except Exception:
            pass
    ap = argparse.ArgumentParser(description="Astryx - lệnh chẩn đoán phần cứng")
    ap.add_argument("--list-sensors", action="store_true", help="in toàn bộ cảm biến đọc được rồi thoát")
    ap.add_argument("--aura-info", action="store_true", help="in thông tin bộ LED Aura trên main rồi thoát")
    ap.add_argument("--aura-test3", action="store_true",
                    help="chẩn đoán: tắt lần lượt kênh hiệu ứng LED main (dùng khi cắm thêm thiết bị ARGB)")
    a, _ = ap.parse_known_args()

    if a.aura_info:
        import aura_mb
        aura_mb.info_cli()
    elif a.aura_test3:
        import aura_mb
        aura_mb.test3_cli("aura_test3.txt")
    elif a.list_sensors:
        hub = SensorHub(load_config()["live"].get("source", "auto"))
        hub.read()
        time.sleep(3)
        for k, (v, u) in sorted(hub.read().items()):
            print(f"{k} = {'--' if v is None else f'{v:.2f}'} {u}")
    else:
        print("Giao diện: chạy astryx.py (hoặc Astryx.exe). Lệnh chẩn đoán: --list-sensors | --aura-info | --aura-test3")


if __name__ == "__main__":
    main()
