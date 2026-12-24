"""
LED tren main (ASUS Aura USB) - cac cong ARGB Gen2 cua ROG Crosshair X870E Glacial.

Giao thuc (theo OpenRGB AsusAuraMainboardController), goi HID 65 byte, report 0xEC:
  0x82            hoi firmware        -> tra 0x02 + chuoi 16 byte ("AUMA0-...")
  0xB0            hoi bang cau hinh   -> tra 0x30, bang 60 byte tu byte 4
                  bang[0x02] = so cong ARGB, bang[0x1B] = so LED on-board, bang[0x1D] = so cong RGB 12V
  0x35 ch 00 00 m dat hieu ung m cho kenh hieu ung ch
  0x36 mH mL 00 . mau hieu ung (mask 16 bit, mau RGB tai 5 + 3*slot)
  0x3F 55         luu vao bo dieu khien (giu sau khi tat may)
  0x40 c off n .. Direct: c = kenh (|0x80 = ap dung), toi da 20 LED / goi

Kenh hieu ung cong ARGB i = i + 1 neu main co LED on-board (kenh 0 = on-board), nguoc lai = i.
Slot mau cong ARGB i = so LED on-board + i.
Khong gui lenh 0x52 (SetGen1 cua OpenRGB) de khong ep cong ve Gen1.
"""

import math
import sys
import threading
import time

ASUS_VID = 0x0B05
AURA_USAGE_PAGE = 0xFF72
KNOWN_PIDS = (0x1BED, 0x1AA6, 0x19AF, 0x1939, 0x18F3, 0x1867, 0x1872, 0x18A3, 0x18A5)
LCD_PIDS = (0x1D93, 0x1C83)          # man LCD - chi thu neu khong co bo Aura rieng
LEDS_PER_PACKET = 20

TEMP_MODE = "Theo nhiệt độ"
PRISM_MODE = "Lăng kính (Astral)"
# (ten hien thi, ma Aura, co dung mau)
EFFECTS = [
    ("Static", 0x01, True), ("Breathing", 0x02, True), ("Flash", 0x03, True),
    ("Color Cycle", 0x04, False), ("Rainbow", 0x05, False), ("Wave", 0x0B, False),
    ("Chase", 0x09, True), ("Chase Fade", 0x07, True), ("Nhấp nháy", 0x0D, True),
    (TEMP_MODE, None, True),
    (PRISM_MODE, None, False),
]
EFFECT_CODE = {n: c for n, c, _ in EFFECTS}
EFFECT_COLOR = {n: u for n, _, u in EFFECTS}
MODE_OFF, MODE_DIRECT = 0x00, 0xFF

# Cong tren main theo manual (muc 13 - Addressable Gen2 header). pos = toa do tren anh goc 637x707.
# ch = kenh ARGB cua bo Aura (doan theo thu tu; kiem bang nut "Nhay thu", doi duoc trong app).
PORTS = [
    {"id": "g1", "ch": 0, "where": "Cạnh phải · kênh 1", "tech": "Cổng ARGB 6-pin · kênh 1",
     "pos": (616, 121), "side": "right", "group": "ADD_GEN2_12"},
    {"id": "g2", "ch": 1, "where": "Cạnh phải · kênh 2", "tech": "Cổng ARGB 6-pin · kênh 2",
     "pos": (616, 121), "side": "right", "group": "ADD_GEN2_12"},
    {"id": "g3", "ch": 2, "where": "Cạnh dưới · phải", "tech": "Cổng ARGB 3-pin · bên phải",
     "pos": (227, 688), "side": "bottom", "dx": 100, "group": "ADD_GEN2_3"},
    {"id": "g4", "ch": 3, "where": "Cạnh dưới · trái", "tech": "Cổng ARGB 3-pin · bên trái",
     "pos": (191, 688), "side": "bottom", "dx": -100, "group": "ADD_GEN2_4"},
]
PORT_BY_ID = {p["id"]: p for p in PORTS}

TEMP_SOURCES = ("cpu", "gpu", "water", "max")
WATER_TEMP_MAX_AGE = 10.0

TEMP_DEFAULT = {"colors": ["#00a0ff", "#00ff60", "#ff0030"], "t_low": 45.0, "t_high": 80.0,
                "interval": 1.0, "smooth": 0.35, "source": "cpu", "alarm_flash": True}

# Mau mac dinh goi y theo nguon nhiet cho LED main (led_temp_defaults).
LED_TEMP_DEFAULTS = {
    "cpu": {"t_low": 45.0, "t_high": 80.0, "colors": ["#00a0ff", "#00ff60", "#ff0030"]},
    "gpu": {"t_low": 40.0, "t_high": 80.0, "colors": ["#00a0ff", "#00ff60", "#ff0030"]},
    "max": {"t_low": 45.0, "t_high": 85.0, "colors": ["#00a0ff", "#00ff60", "#ff0030"]},
    "water": {"t_low": 28.0, "t_high": 40.0, "colors": ["#3fb6e8", "#ff9a1f", "#ff0a2b"]},
}

# Lang kinh (Astral): do -> tim -> xanh -> do, chay doc dai LED, mot vong ~4 s.
PRISM_COLORS = ("#ff0a2b", "#8a2be2", "#00b4ff")
PRISM_PERIOD = 4.0
PRISM_FPS = 20
PRISM_LEDS_MIN = 60

# Preset LED main hien trong UI (led_presets / led_apply_preset).
LED_PRESETS = [
    {"id": "rog_strix", "name": "ROG Strix", "desc": "Đỏ thở",
     "mode": "Breathing", "color": "#ff0a2b", "swatch": ["#ff0a2b"]},
    {"id": "rog_strix_static", "name": "ROG Strix tĩnh", "desc": "Đỏ tĩnh",
     "mode": "Static", "color": "#ff0a2b", "swatch": ["#ff0a2b"]},
    {"id": "rog_glacial", "name": "ROG Glacial", "desc": "Trắng băng",
     "mode": "Static", "color": "#cfefff", "swatch": ["#cfefff"]},
    {"id": "rog_glacial_breath", "name": "Glacial thở", "desc": "Xanh băng thở",
     "mode": "Breathing", "color": "#3fb6e8", "swatch": ["#3fb6e8"]},
    {"id": "rog_astral", "name": "ROG Astral", "desc": "Lăng kính chạy dọc dải",
     "mode": PRISM_MODE, "color": None, "swatch": list(PRISM_COLORS)},
    {"id": "water_temp", "name": "Theo nhiệt nước", "desc": "Gradient theo nhiệt nước",
     "mode": TEMP_MODE, "color": None,
     "swatch": ["#3fb6e8", "#ff9a1f", "#ff0a2b"]},
]
PRESET_BY_ID = {p["id"]: p for p in LED_PRESETS}


def led_temp_defaults(source):
    """Mac dinh goi y (nguong + 3 mau) khi doi nguon nhiet LED main."""
    src = str(source or "cpu").strip().lower()
    d = LED_TEMP_DEFAULTS.get(src) or LED_TEMP_DEFAULTS["cpu"]
    return {"ok": True, "t_low": d["t_low"], "t_high": d["t_high"],
            "colors": list(d["colors"])}


def led_presets():
    """Danh sach preset cho UI (chi doc)."""
    return {"ok": True, "presets": [
        {"id": p["id"], "name": p["name"], "desc": p["desc"], "swatch": list(p["swatch"])}
        for p in LED_PRESETS]}


def fresh_water_temp(hist, now=None, max_age=WATER_TEMP_MAX_AGE):
    """Mau nhiet nuoc moi nhat [[ts, temp], ...] neu con <= 10 s, nguoc lai None."""
    try:
        last = hist[-1] if hist else None
        if last is None:
            return None
        ts, val = float(last[0]), float(last[1])
    except (TypeError, ValueError, IndexError, KeyError):
        return None
    now = time.time() if now is None else float(now)
    if not math.isfinite(val) or (now - ts) > float(max_age):
        return None
    return val


def _lerp_rgb(a, b, k):
    return tuple(int(round(a[i] + (b[i] - a[i]) * k)) for i in range(3))


def _rgb_list(colors, default):
    out = []
    for c in (colors or default)[:3]:
        if isinstance(c, str):
            out.append(hex2rgb(c))
        else:
            try:
                out.append(tuple(max(0, min(255, int(v))) for v in tuple(c)[:3]))
            except Exception:
                pass
    while len(out) < 3:
        out.append(out[-1] if out else (255, 0, 0))
    return out


def prism_color(u, colors=None):
    """Mau gradient lang kinh tai pha u (0..1): do -> tim -> xanh -> do."""
    cols = _rgb_list(colors, PRISM_COLORS)
    f = float(u) % 1.0
    seg = f * 3.0
    i = min(2, int(seg))
    k = seg - i
    stops = (cols[0], cols[1], cols[2], cols[0])
    return _lerp_rgb(stops[i], stops[i + 1], k)


def prism_frame(phase, n, colors=None, brightness=100):
    """n mau LED o pha phase (0..1), gradient chay doc dai, da nhan do sang."""
    n = max(1, int(n))
    cols = _rgb_list(colors, PRISM_COLORS)
    out = []
    for j in range(n):
        u = (float(phase) - j / float(n)) % 1.0
        out.append(scale(prism_color(u, cols), brightness))
    return out


def hsv_to_rgb(h, s=1.0, v=1.0):
    """HSV (0..1) -> RGB 0..255."""
    h = float(h) % 1.0
    s = max(0.0, min(1.0, float(s)))
    v = max(0.0, min(1.0, float(v)))
    i = int(h * 6.0)
    f = h * 6.0 - i
    p = v * (1.0 - s)
    q = v * (1.0 - f * s)
    t = v * (1.0 - (1.0 - f) * s)
    i %= 6
    r, g, b = ((v, t, p), (q, v, p), (p, v, t),
               (p, q, v), (t, p, v), (v, p, q))[i]
    return (int(round(r * 255)), int(round(g * 255)), int(round(b * 255)))


def _anim_scale(rgb, brightness, k=1.0):
    """Nhan mau voi do sang (0..100) va he so k (0..1)."""
    f = max(0.0, min(100.0, float(brightness))) / 100.0
    f *= max(0.0, min(1.0, float(k)))
    return tuple(int(round(float(v) * f)) for v in rgb[:3])


def is_dynamic_mode(mode):
    """Kieu chay theo thoi gian (khong phai tinh/Theo nhiet do/Lang kinh)."""
    return str(mode or "") in (
        "Breathing", "Flash", "Color Cycle", "Rainbow", "Wave",
        "Chase", "Chase Fade", "Nhấp nháy",
    )


def anim_frame(mode, t, n, color="#ffffff", brightness=100):
    """Khung hinh cho mot kieu trong EFFECTS tai thoi diem t (giay).

    Tra list n mau RGB (0..255); do sang 0..100 ap dung cho moi kieu, ke ca
    kieu nhieu mau. Kieu mot mau dung mau nguoi dung; kieu nhieu mau bo qua
    mau nguoi dung. TEMP_MODE/PRISM_MODE giu cach tinh rieng cua runner.
    """
    n = max(1, int(n))
    t = float(t or 0.0)
    br = max(0, min(100, int(brightness)))
    base = hex2rgb(color or "#ffffff")
    mode = str(mode or "Static")
    if mode in ("off", "Off", "OFF", "Tắt", "TAT"):
        return [(0, 0, 0)] * n
    if mode in ("Static", TEMP_MODE):
        return [scale(base, br)] * n
    if mode == PRISM_MODE:
        return prism_frame((t / PRISM_PERIOD) % 1.0, n, brightness=br)
    if mode == "Breathing":
        k = 0.5 + 0.5 * math.cos(2.0 * math.pi * t / 3.0)
        return [_anim_scale(base, br, k)] * n
    if mode == "Flash":
        on = (t % 1.0) < 0.5
        c = scale(base, br) if on else (0, 0, 0)
        return [c] * n
    if mode == "Nhấp nháy":
        on = (t % 0.4) < 0.2
        c = scale(base, br) if on else (0, 0, 0)
        return [c] * n
    if mode == "Color Cycle":
        c = _anim_scale(hsv_to_rgb((t / 6.0) % 1.0), br)
        return [c] * n
    if mode == "Rainbow":
        out = []
        for j in range(n):
            c = hsv_to_rgb(((t / 6.0) + j / float(n)) % 1.0)
            out.append(_anim_scale(c, br))
        return out
    if mode == "Wave":
        out = []
        for j in range(n):
            hue = ((t / 8.0) + 0.5 * j / float(n)) % 1.0
            c = hsv_to_rgb(hue)
            k = 0.5 + 0.5 * math.sin(2.0 * math.pi * (j / float(n) - t / 2.0))
            out.append(_anim_scale(c, br, 0.15 + 0.85 * k))
        return out
    if mode == "Chase":
        pos = int(t * 8.0) % n
        width = max(1, n // 10)
        lit = scale(base, br)
        return [lit if ((j - pos) % n) < width else (0, 0, 0) for j in range(n)]
    if mode == "Chase Fade":
        pos = int(t * 8.0) % n
        tail = max(1, n // 5)
        out = []
        for j in range(n):
            d = (j - pos) % n
            if d < tail:
                out.append(_anim_scale(base, br, 1.0 - d / float(tail)))
            else:
                out.append((0, 0, 0))
        return out
    return [scale(base, br)] * n


def is_aula3(fw=""):
    return str(fw or "").startswith("AULA3-")


def default_cfg():
    return {
        "panel": "lcd",
        "sync": False,
        "hide_empty": False,
        "sel": "g1",
        "all": {"mode": "Static", "color": "#ff0050", "brightness": 100},
        "ports": {p["id"]: {"label": "", "plug": "none", "leds": 0, "ch": p["ch"], "mode": "Static",
                            "color": "#ff0050", "brightness": 100, "off": False} for p in PORTS},
        "temp": dict(TEMP_DEFAULT, colors=list(TEMP_DEFAULT["colors"])),
    }


def fill_cfg(cfg):
    """Bo sung khoa thieu (config cu / config chinh tay)."""
    m = cfg.setdefault("mb_led", {})
    d = default_cfg()
    for k, v in d.items():
        if k not in m:
            m[k] = v
    for k, v in d["all"].items():
        m["all"].setdefault(k, v)
    for pid, pv in d["ports"].items():
        p = m["ports"].setdefault(pid, dict(pv))
        for k, v in pv.items():
            p.setdefault(k, v)
    for k, v in d["temp"].items():
        m["temp"].setdefault(k, v)
    src = str(m["temp"].get("source") or "cpu").strip().lower()
    m["temp"]["source"] = src if src in TEMP_SOURCES else "cpu"
    m["temp"]["alarm_flash"] = bool(m["temp"].get("alarm_flash", True))
    if m.get("sel") not in PORT_BY_ID:
        m["sel"] = "g1"
    return m


# AULA3-AR36 (Glacial, test that 13/12): 2 kenh cua cong 6-pin ADD_GEN2_12 (Direct 0, 1) dung CHUNG
# kenh hieu ung 2 -> chung kieu hieu ung, mau van rieng (slot = kenh). Kenh 2..4 doan tiep theo (chua test).
AULA3_EFFECT = {0: 2, 1: 2, 2: 3, 3: 4, 4: 5}


def effect_of(ch, fw="", mb_leds=1):
    if (fw or "").startswith("AULA3-"):
        return AULA3_EFFECT.get(ch, ch + 1)
    return ch + 1 if mb_leds > 0 else ch


def hex2rgb(h):
    h = (h or "#ffffff").lstrip("#")
    try:
        return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4))
    except Exception:
        return (255, 255, 255)


def scale(rgb, br):
    k = max(0, min(100, int(br))) / 100.0
    return tuple(int(round(v * k)) for v in rgb)


def gradient(t, lo, hi, colors):
    c = [hex2rgb(x) for x in colors[:3]] + [(255, 0, 0)] * (3 - len(colors[:3]))
    if hi <= lo:
        hi = lo + 1
    f = max(0.0, min(1.0, (t - lo) / (hi - lo)))
    a, b, k = (c[0], c[1], f * 2) if f <= 0.5 else (c[1], c[2], (f - 0.5) * 2)
    return tuple(int(round(a[i] + (b[i] - a[i]) * k)) for i in range(3))


def effective(m, pid):
    """Cau hinh dang ap cho cong pid (tinh ca che do dong bo): dict mode/color/brightness/off/ch."""
    p = m["ports"][pid]
    src = m["all"] if m.get("sync") else p
    return {"mode": src["mode"], "color": src["color"], "brightness": src["brightness"],
            "off": bool(p.get("off")), "ch": int(p.get("ch", PORT_BY_ID[pid]["ch"])),
            "leds": int(p.get("leds") or 0)}


class AuraError(Exception):
    pass


def _op_guard(obj):
    lk = getattr(obj, "op_lock", None)
    if lk is None:
        lk = threading.RLock()
        obj.op_lock = lk
    return lk


class AuraMainboard:
    def __init__(self, log=print):
        self.log = log
        self.h = None
        self.pid = None
        self.fw = ""
        self.table = b""
        self.lock = threading.RLock()
        self.op_lock = threading.RLock()    # khoa ca chuoi lenh (0x35/0x36/0x3F/0x40) khong xen goi
        self.pause_temp = False         # dang "Nhay thu" -> vong theo nhiet tam dung

    # ---------- mo / dong ----------
    @staticmethod
    def candidates():
        import hid
        out, seen = [], set()
        devs = hid.enumerate(ASUS_VID, 0)

        def add(d):
            if d["path"] not in seen:
                seen.add(d["path"])
                out.append(d)
        for d in devs:                                  # bo Aura rieng, dung usage page
            if d["product_id"] in KNOWN_PIDS and d.get("usage_page") == AURA_USAGE_PAGE:
                add(d)
        for d in devs:
            if d["product_id"] in KNOWN_PIDS:
                add(d)
        for d in devs:
            if d.get("usage_page") == AURA_USAGE_PAGE and d["product_id"] not in LCD_PIDS:
                add(d)
        for d in devs:                                  # cuoi cung: man LCD (co the chung bo dieu khien)
            if d["product_id"] in LCD_PIDS and d.get("usage_page") == AURA_USAGE_PAGE:
                add(d)
        return out

    @property
    def is_open(self):
        return self.h is not None

    def open(self):
        import hid
        with _op_guard(self):
            with self.lock:
                if self.h:
                    return
                cands = self.candidates()
                if not cands:
                    raise AuraError("Không thấy bộ điều khiển Aura (VID 0B05, usage FF72). "
                                    "Tắt Armoury Crate / LightingService rồi thử lại.")
                errs = []
                for d in cands:
                    h = hid.device()
                    try:
                        h.open_path(d["path"])
                        self.h = h
                        fw = self._ask(0x82, 0x02)
                        if not fw:
                            raise AuraError("không trả lời lệnh firmware")
                        self.fw = bytes(fw[2:18]).split(b"\x00")[0].decode("ascii", "replace")
                        if not self.fw.startswith("AU"):
                            raise AuraError(f"firmware lạ '{self.fw}'")
                        tb = self._ask(0xB0, 0x30)
                        if not tb:
                            raise AuraError("không đọc được bảng cấu hình")
                        self.table = bytes(tb[4:64])
                        self.pid = d["product_id"]
                        self.log(f"LED main: mở Aura {self.pid:04X} · firmware {self.fw} · "
                                 f"{self.n_argb} cổng ARGB · {self.mb_leds} LED on-board")
                        return
                    except Exception as e:
                        errs.append(f"{d['product_id']:04X}: {e}")
                        try:
                            h.close()
                        except Exception:
                            pass
                        self.h = None
                raise AuraError("Không mở được bộ Aura: " + " | ".join(errs))

    def _close_dev(self):
        # Goi khi da giu self.lock (khong lai op_lock de tranh nguoc thu tu khoa)
        if self.h:
            try:
                self.h.close()
            except Exception:
                pass
        self.h = None

    def close(self):
        with _op_guard(self):
            with self.lock:
                self._close_dev()

    # ---------- goi tin ----------
    def _write(self, body):
        buf = [0xEC] + list(body)
        buf += [0] * (65 - len(buf))
        with self.lock:
            if not self.h:
                raise AuraError("Chưa mở bộ Aura")
            n = self.h.write(buf[:65])
            if n is not None and n < 0:
                self._close_dev()
                raise AuraError("Ghi HID lỗi (bộ Aura bị ngắt?)")

    def _ask(self, cmd, reply, timeout=600):
        with self.lock:
            self._write([cmd])
            end = time.monotonic() + timeout / 1000.0
            while time.monotonic() < end:
                r = self.h.read(65, 100)
                if not r:
                    continue
                r = list(r)
                if r[0] != 0xEC:                     # mot so ban hidapi bo report id
                    r = [0xEC] + r
                if r[1] == reply:
                    return r
            return None

    # ---------- thong tin ----------
    @property
    def n_argb(self):
        return self.table[0x02] if len(self.table) > 0x02 else 0

    @property
    def mb_leds(self):
        return self.table[0x1B] if len(self.table) > 0x1B else 0

    def table_hex(self):
        t = self.table
        return " | ".join(" ".join(f"{b:02X}" for b in t[i:i + 6]) for i in range(0, len(t), 6))

    effect_base = None              # ghi de tu config (mb_led.effect_base) neu doan sai

    def effect_channel(self, ch):
        if self.effect_base is not None:
            return ch + int(self.effect_base)
        return effect_of(ch, self.fw, self.mb_leds)

    def effect_channels(self, eff):
        """Cac kenh 0x35 can gui cho nhom eff (AULA3-AR36: nhom 2 cua cong 6-pin can bat cung 0, 1, 2)."""
        if self.effect_base is None and self.fw.startswith("AULA3-") and eff == 2:
            return (0, 1, 2)
        return (eff,)

    def color_slot(self, ch):
        # AULA3 (AR36 tren Glacial, da test that): mau cong ARGB i nam o slot i (on-board o sau)
        if self.fw.startswith("AULA3-"):
            return ch
        return self.mb_leds + ch

    # ---------- lenh LED ----------
    def set_effect(self, ch, mode, rgb=(0, 0, 0)):
        with _op_guard(self):
            with self.lock:
                for e_ in self.effect_channels(self.effect_channel(ch)):
                    self._write([0x35, e_, 0x00, 0x00, mode])
                if mode in (MODE_OFF, MODE_DIRECT):
                    return
                slot = self.color_slot(ch)
                if slot > 19:
                    return
                mask = 1 << slot
                body = [0x36, mask >> 8, mask & 0xFF, 0x00] + [0] * 60
                body[4 + 3 * slot: 7 + 3 * slot] = list(rgb)
                self._write(body)

    def commit(self):
        with _op_guard(self):
            self._write([0x3F, 0x55])

    def direct(self, ch, colors):
        """Gui mau tung LED (che do Direct, khong luu)."""
        n = len(colors)
        done, off = 0, 0
        with _op_guard(self):
            with self.lock:
                while done < n:
                    k = min(LEDS_PER_PACKET, n - done)
                    cmd = ch | (0x80 if done + k >= n else 0)
                    body = [0x40, cmd, off & 0xFF, k]
                    for r, g, b in colors[done:done + k]:
                        body += [r, g, b]
                    self._write(body)
                    done += k
                    off += k

    # ---------- ap cau hinh ----------
    def apply_cfg(self, m, only=None, commit=True):
        """Ap cau hinh LED. Gom cong theo kenh hieu ung (cong 6-pin: 2 kenh chung 1 hieu ung):
        gui het 0x35 truoc, roi chi 1 goi 0x36 chung cho tat ca slot mau (gui nhieu goi 0x36
        tren AULA3 se de 0 len cac slot truoc do), cuoi cung commit 0x3F 55.
        Kieu theo nhiet/prism: luu mau 'Mat' dang Static (giu khi app tat).
        only: chi ghi nhom kenh hieu ung chua cong nay; commit=False: khong ghi 0x3F 55."""
        with _op_guard(self):
            self.open()
            self.sync_cfg(m)
            if is_aula3(self.fw):
                # AULA3: app tu ve moi kieu bang Direct, khong dung 0x35 hieu ung
                # phan cung, khong gui 0x36 va khong commit flash.
                return self._apply_cfg_aula3(m)
            groups = {}
            for p in PORTS:
                e = effective(m, p["id"])
                groups.setdefault(self.effect_channel(e["ch"]), []).append((p["id"], e))
            out, slots, any_on = [], [], False
            sel = m.get("sel")
            for eff, items in groups.items():
                target = (not only) or any(pid in only for pid, _ in items)
                if target:
                    on = [(pid, e) for pid, e in items if not e["off"]]
                    if not on:
                        for e_ in self.effect_channels(eff):
                            self._write([0x35, e_, 0x00, 0x00, MODE_OFF])
                        out += [f"{pid}=tắt" for pid, _ in items]
                    else:
                        soft = [e["mode"] for _, e in on if e["mode"] in (TEMP_MODE, PRISM_MODE)]
                        if soft:
                            # Cong phan mem trong nhom -> ca nhom vao Direct (luong nen dieu khien)
                            mode = next((e["mode"] for pid, e in on
                                         if pid == sel and e["mode"] in (TEMP_MODE, PRISM_MODE)), soft[0])
                        else:
                            mode = next((e["mode"] for pid, e in on if pid == sel), on[0][1]["mode"])
                        temp = mode == TEMP_MODE
                        prism = mode == PRISM_MODE
                        code = 0x01 if (temp or prism) else EFFECT_CODE.get(mode, 0x01)
                        for e_ in self.effect_channels(eff):
                            self._write([0x35, e_, 0x00, 0x00, code])
                        for pid, e in items:
                            out.append(f"{pid}=" + ("tắt" if e["off"] else e["mode"]))
                # Gom slot mau cho MOI cong (ke ca nhom khong dich) de goi 0x36
                # khong de 0 len mau dang ap cua cac cong con lai.
                for pid, e in items:
                    if e["off"]:
                        rgb = (0, 0, 0)
                    elif e["mode"] == TEMP_MODE:
                        rgb = scale(hex2rgb(m["temp"]["colors"][0]), e["brightness"])
                    elif e["mode"] == PRISM_MODE:
                        rgb = scale(hex2rgb(PRISM_COLORS[0]), e["brightness"])
                    elif EFFECT_COLOR.get(e["mode"], True):
                        rgb = scale(hex2rgb(e["color"]), e["brightness"])
                    else:
                        rgb = (0, 0, 0)
                    slots.append((m["ports"][pid].get("plug") != "none", self.color_slot(e["ch"]), rgb))
                    any_on = any_on or (not e["off"])
            if any_on:
                # Cong da cam ghi sau de khong bi cong trong trung kenh de mau
                slots.sort(key=lambda x: x[0])
                self._colors([(slot, rgb) for _, slot, rgb in slots])
            if commit:
                self.commit()
            return out

    def _apply_cfg_aula3(self, m):
        """AULA3: vao Direct va ve khung dau tien bang 0x40 cho moi cong.

        Khong gui 0x35 ma hieu ung phan cung, khong gui 0x36, khong commit.
        Cong tat nhan mau den. Luong MbTempRunner tiep tuc ve cac khung sau.
        """
        out, entered = [], set()
        for p in PORTS:
            pid = p["id"]
            e = effective(m, pid)
            ch = e["ch"]
            if ch not in entered:
                self.set_effect(ch, MODE_DIRECT)
                entered.add(ch)
            n = max(PRISM_LEDS_MIN, e["leds"])
            if e["off"]:
                frame = [(0, 0, 0)] * n
            elif e["mode"] == TEMP_MODE:
                rgb = scale(hex2rgb(m["temp"]["colors"][0]), e["brightness"])
                frame = [rgb] * n
            elif e["mode"] == PRISM_MODE:
                frame = prism_frame(0.0, n, brightness=e["brightness"])
            else:
                frame = anim_frame(e["mode"], 0.0, n, e["color"], e["brightness"])
            self.direct(ch, frame)
            out.append(f"{pid}=" + ("tắt" if e["off"] else e["mode"]))
        return out

    def _colors(self, slots):
        """1 goi 0x36 cho nhieu slot mau."""
        body = [0x36, 0x00, 0x00, 0x00] + [0] * 60
        mask = 0
        for slot, rgb in slots:
            if 0 <= slot <= 19:
                mask |= 1 << slot
                body[4 + 3 * slot: 7 + 3 * slot] = list(rgb)
        body[1], body[2] = mask >> 8, mask & 0xFF
        if mask:
            self._write(body)

    def sync_cfg(self, m):
        """Nho so kenh ARGB (cho o chon kenh) + nhan ghi de kenh hieu ung tu config."""
        if self.n_argb:
            m["n_argb"] = int(self.n_argb)
        if self.fw:
            m["fw"] = self.fw
        eb = m.get("effect_base")
        self.effect_base = None if eb in (None, "") else int(eb)

    def identify(self, ch, n=60):
        """Nhay trang 3 lan tren kenh ch de tim cong."""
        with _op_guard(self):
            self.open()
            self.pause_temp = True
            try:
                self.set_effect(ch, MODE_DIRECT)
                for _ in range(3):
                    self.direct(ch, [(255, 255, 255)] * n)
                    time.sleep(0.35)
                    self.direct(ch, [(0, 0, 0)] * n)
                    time.sleep(0.25)
            finally:
                self.pause_temp = False


def temp_ports(m):
    return [p["id"] for p in PORTS if (lambda e: e["mode"] == TEMP_MODE and not e["off"])(effective(m, p["id"]))]


def prism_ports(m):
    return [p["id"] for p in PORTS if (lambda e: e["mode"] == PRISM_MODE and not e["off"])(effective(m, p["id"]))]


def sw_ports(m):
    """Cong chay hieu ung phan mem (Theo nhiet do hoac Lang kinh), dang bat."""
    return temp_ports(m) + prism_ports(m)


def app_ports(m, fw=""):
    """Cong do luong nen ve: AULA3 -> moi cong dang bat; firmware khac -> TEMP/PRISM."""
    if is_aula3(fw):
        return [p["id"] for p in PORTS if not effective(m, p["id"])["off"]]
    return sw_ports(m)


def needs_runner(m, fw=""):
    """Co can chay MbTempRunner khong."""
    return bool(app_ports(m, fw))


class _NoTempError(Exception):
    pass


class MbTempRunner:
    """LED main phan mem: Theo nhiet do (gradient) + Lang kinh (gradient chay doc dai).

    Doc cfg da ap dung moi vong (cfg_get). Cong TEMP_MODE: gradient theo nhiet (EMA,
    luong tu 6). Cong PRISM_MODE: ~20 khung/giay, mot vong ~4 s. Cung Direct, cung
    pause_temp (Nhay thu) va cung refresh 30 s.
    """

    REOPEN_BACKOFF_MIN = 1.0
    REOPEN_BACKOFF_MAX = 30.0
    STOP_TIMEOUT = 3.0
    STATIC_RESEND = 1.0

    def __init__(self, aura, cfg_get, read_temp, log=print, on_sample=None,
                 water_alarm=None, clock=None, wait=None):
        self.aura, self.cfg_get, self.read_temp, self.log = aura, cfg_get, read_temp, log
        self.on_sample = on_sample
        self.water_alarm = water_alarm
        self._clock = clock or time.monotonic
        self._wait = wait
        self._state_lock = threading.RLock()
        self._stop_evt = None
        self.thread = None
        self.force = False
        self._restart_pending = False
        self._sample_arity = None

    @property
    def running(self):
        t = self.thread
        return t is not None and t.is_alive()

    @property
    def stop_evt(self):
        return self._stop_evt

    def _spawn_locked(self):
        # Goi khi da giu self._state_lock; moi lan chay co Event dung rieng.
        evt = threading.Event()
        self._stop_evt = evt
        self._restart_pending = False
        self.force = False
        t = threading.Thread(target=self._run, args=(evt,), daemon=True, name="MbTempLed")
        self.thread = t
        t.start()

    def start(self):
        with self._state_lock:
            t = self.thread
            if t is not None and t.is_alive():
                self.force = True
                if self._stop_evt is not None and self._stop_evt.is_set():
                    # Luong cu dang dung nhung chua thoat: hen luong do tu chay lai
                    # sau khi thoat, khong bao gio xoa co dung cua no.
                    self._restart_pending = True
                return
            self._spawn_locked()

    def stop(self):
        with self._state_lock:
            evt = self._stop_evt
            t = self.thread
            self._restart_pending = False
            self.force = False
            if evt is not None:
                evt.set()
        if t is not None and t.is_alive() and t is not threading.current_thread():
            t.join(timeout=self.STOP_TIMEOUT)
        with self._state_lock:
            if self.thread is t and t is not None and not t.is_alive():
                self.thread = None
                self._stop_evt = None

    def _sleep(self, seconds, stop_evt=None):
        if self._wait is not None:
            self._wait(seconds)
            return
        evt = stop_evt if stop_evt is not None else self._stop_evt
        if evt is not None:
            evt.wait(seconds)
        else:
            time.sleep(seconds)

    @staticmethod
    def _source(m):
        try:
            src = str((m.get("temp") or {}).get("source") or "cpu").strip().lower()
        except Exception:
            src = "cpu"
        return src if src in TEMP_SOURCES else "cpu"

    @staticmethod
    def _no_temp_msg(source):
        return {
            "cpu": "không đọc được nhiệt CPU (cần LHM/HWiNFO)",
            "gpu": "không đọc được nhiệt GPU (cần NVML)",
            "water": "chưa có nhiệt độ nước (quá 10 s hoặc chưa đọc được)",
            "max": "không đọc được nhiệt CPU/GPU",
        }.get(source, "không đọc được nhiệt độ")

    def _read_source(self, source):
        fn = self.read_temp
        if fn is None:
            return None
        try:
            try:
                v = fn(source)
            except TypeError:
                v = fn()
        except Exception:
            return None
        if v is None:
            return None
        try:
            v = float(v)
        except (TypeError, ValueError):
            return None
        return v if math.isfinite(v) else None

    def _emit_sample(self, t, ema, rgb, source, alarm):
        cb = self.on_sample
        if not cb:
            return
        try:
            n = self._sample_arity
            if n is None:
                import inspect
                try:
                    params = list(inspect.signature(cb).parameters.values())
                    if any(p.kind == p.VAR_POSITIONAL for p in params):
                        n = 5
                    else:
                        n = len([p for p in params
                                 if p.kind in (p.POSITIONAL_ONLY, p.POSITIONAL_OR_KEYWORD)])
                except (TypeError, ValueError):
                    n = 5
                self._sample_arity = n
            if n >= 5:
                cb(t, ema, rgb, source, alarm)
            else:
                cb(t, ema, rgb)
        except Exception:
            pass

    def _darken_pairs(self, m, ids):
        """Cong cung nhom kenh hieu ung (da vao Direct): cong tat -> den, cong thuong -> mau tinh."""
        try:
            active_eff = {self.aura.effect_channel(effective(m, i)["ch"]) for i in ids}
            for p in PORTS:
                pid = p["id"]
                if pid in ids:
                    continue
                e = effective(m, pid)
                if self.aura.effect_channel(e["ch"]) not in active_eff:
                    continue
                if e["off"]:
                    rgb = (0, 0, 0)
                elif e["mode"] == TEMP_MODE:
                    rgb = scale(hex2rgb(m["temp"]["colors"][0]), e["brightness"])
                elif EFFECT_COLOR.get(e["mode"], True):
                    rgb = scale(hex2rgb(e["color"]), e["brightness"])
                else:
                    rgb = (0, 0, 0)
                n = max(60, e["leds"])
                self.aura.direct(e["ch"], [rgb] * n)
        except Exception:
            pass

    def _run(self, stop_evt):
        m0 = self.cfg_get() or {}
        src0 = self._source(m0)
        ema, last_state, last_write = None, None, 0.0
        last_t, last_src = None, src0
        errs, entered = 0, set()
        last_err = None
        reopen_at, backoff = None, self.REOPEN_BACKOFF_MIN
        started_log = False
        last_sig, last_sent_at = {}, {}
        try:
            try:
                self.aura.open()
                self.log(f"LED main phần mềm (nguồn {src0}): đang chạy.")
                started_log = True
            except Exception as e:
                last_err = str(e)
                self.log(f"LED main theo nhiệt: {e}")
                reopen_at = self._clock() + backoff
                backoff = min(self.REOPEN_BACKOFF_MAX, backoff * 2.0)
            anchor = self._clock()
            while not stop_evt.is_set():
                t0 = self._clock()
                m = self.cfg_get() or {}
                tc = m["temp"]
                source = self._source(m)
                if source != last_src:
                    last_src = source
                    self.log(f"LED main theo nhiệt độ: đổi nguồn nhiệt -> {source}.")
                fw = getattr(self.aura, "fw", "") or m.get("fw", "")
                ids = app_ports(m, fw)
                if not ids:
                    break
                if getattr(self.aura, "pause_temp", False):
                    entered.clear()
                    last_state = None
                    last_sig.clear()
                    last_sent_at.clear()
                    self._sleep(0.05, stop_evt)
                    continue
                if reopen_at is not None:
                    now = self._clock()
                    if now < reopen_at:
                        self._sleep(min(0.2, max(0.02, reopen_at - now)), stop_evt)
                        continue
                    try:
                        self.aura.open()
                    except Exception as ex:
                        msg = str(ex)
                        if msg != last_err:
                            last_err = msg
                            self.log(f"LED main theo nhiệt lỗi: {msg}")
                        reopen_at = self._clock() + backoff
                        backoff = min(self.REOPEN_BACKOFF_MAX, backoff * 2.0)
                        self._sleep(0.2, stop_evt)
                        continue
                    reopen_at, backoff = None, self.REOPEN_BACKOFF_MIN
                    errs, last_err = 0, None
                    entered.clear()
                    last_state = None
                    last_write = 0.0
                    last_sig.clear()
                    last_sent_at.clear()
                    if not started_log:
                        self.log(f"LED main phần mềm (nguồn {src0}): đang chạy.")
                        started_log = True
                a3 = is_aula3(fw)
                temp_ids = [p for p in ids if effective(m, p)["mode"] == TEMP_MODE]
                prism_ids = [p for p in ids if effective(m, p)["mode"] == PRISM_MODE]
                anim_ids = [p for p in ids if p not in temp_ids and p not in prism_ids] if a3 else []
                off_ids = [p["id"] for p in PORTS if effective(m, p["id"])["off"]] if a3 else []
                force = bool(self.force)
                if force:
                    self.force = False
                    entered.clear()
                    last_state = None
                    last_sig.clear()
                    last_sent_at.clear()
                alarm_on = False
                try:
                    alarm_on = bool(self.water_alarm and self.water_alarm())
                except Exception:
                    alarm_on = False
                alarm_active = bool(source == "water" and tc.get("alarm_flash", True) and alarm_on)
                flash = bool(alarm_active and temp_ids)
                temp_err = None
                try:
                    base, t_val, ema_val = None, None, None
                    if temp_ids:
                        try:
                            t_new = None
                            if not flash:
                                t_new = self._read_source(source)
                            if t_new is not None:
                                last_t = t_new
                            if flash:
                                on = int((self._clock() - anchor) / 0.25) % 2 == 0
                                base = (255, 0, 0) if on else (0, 0, 0)
                            elif t_new is None:
                                raise _NoTempError(self._no_temp_msg(source))
                            else:
                                k = max(0.05, min(1.0, float(tc.get("smooth", 0.35))))
                                ema = t_new if ema is None else ema + (t_new - ema) * k
                                base = gradient(ema, float(tc["t_low"]), float(tc["t_high"]), tc["colors"])
                                base = tuple(min(255, (v // 6) * 6) for v in base)
                            if stop_evt.is_set():
                                break
                            t_val = last_t if last_t is not None else t_new
                            ema_val = ema if ema is not None else t_val
                            state = tuple((pid, effective(m, pid)["ch"], effective(m, pid)["brightness"])
                                          for pid in temp_ids) + (base,)
                            refresh = (t0 - last_write) > 30.0
                            if state != last_state or force or refresh:
                                for pid in temp_ids:
                                    if stop_evt.is_set():
                                        break
                                    e = effective(m, pid)
                                    if refresh or force or e["ch"] not in entered:
                                        self.aura.set_effect(e["ch"], MODE_DIRECT)
                                        entered.add(e["ch"])
                                    n = max(60, e["leds"])
                                    self.aura.direct(e["ch"], [scale(base, e["brightness"])] * n)
                                if not a3 and not stop_evt.is_set():
                                    self._darken_pairs(m, ids)
                                last_state, last_write = state, t0
                        except _NoTempError as ex:
                            # Thieu nhiet do: khong phai loi HID, khong dong thiet bi;
                            # cac cong khac (Lang kinh/hieu ung) van chay tiep.
                            temp_err = str(ex)
                            if temp_err != last_err:
                                last_err = temp_err
                                self.log(f"LED main theo nhiệt lỗi: {temp_err}")
                    if prism_ids:
                        phase = ((self._clock() - anchor) / PRISM_PERIOD) % 1.0
                        for pid in prism_ids:
                            if stop_evt.is_set():
                                break
                            e = effective(m, pid)
                            ch = e["ch"]
                            if force or ch not in entered:
                                self.aura.set_effect(ch, MODE_DIRECT)
                                entered.add(ch)
                            n = max(PRISM_LEDS_MIN, e["leds"])
                            self.aura.direct(ch, prism_frame(phase, n, brightness=e["brightness"]))
                        if not a3 and not stop_evt.is_set():
                            self._darken_pairs(m, ids)
                        if not stop_evt.is_set():
                            self._emit_sample(None, None, prism_color(phase), source, alarm_active)
                    elif base is not None:
                        self._emit_sample(t_val, ema_val, base, source, alarm_active)
                    if anim_ids:
                        t_anim = self._clock() - anchor
                        for pid in anim_ids:
                            if stop_evt.is_set():
                                break
                            e = effective(m, pid)
                            ch, mode = e["ch"], e["mode"]
                            n = max(PRISM_LEDS_MIN, e["leds"])
                            sig = (mode, e["color"], e["brightness"], ch, e["leds"])
                            if not is_dynamic_mode(mode):
                                refresh = (t0 - last_sent_at.get(pid, -1e9)) >= self.STATIC_RESEND
                                if sig == last_sig.get(pid) and not force and not refresh:
                                    continue
                            if force or ch not in entered:
                                self.aura.set_effect(ch, MODE_DIRECT)
                                entered.add(ch)
                            self.aura.direct(
                                ch, anim_frame(mode, t_anim, n, e["color"], e["brightness"]))
                            last_sig[pid] = sig
                            last_sent_at[pid] = t0
                    if a3 and off_ids:
                        for pid in off_ids:
                            if stop_evt.is_set():
                                break
                            e = effective(m, pid)
                            ch = e["ch"]
                            sig = ("off", ch, e["leds"])
                            refresh = (t0 - last_sent_at.get(pid, -1e9)) >= self.STATIC_RESEND
                            if sig == last_sig.get(pid) and not force and not refresh:
                                continue
                            if force or ch not in entered:
                                self.aura.set_effect(ch, MODE_DIRECT)
                                entered.add(ch)
                            n = max(PRISM_LEDS_MIN, e["leds"])
                            self.aura.direct(ch, [(0, 0, 0)] * n)
                            last_sig[pid] = sig
                            last_sent_at[pid] = t0
                    if temp_err is None:
                        errs = 0
                        last_err = None
                except Exception as ex:
                    errs += 1
                    msg = str(ex)
                    if msg != last_err:
                        last_err = msg
                        self.log(f"LED main theo nhiệt lỗi: {msg}")
                    if errs > 3 and reopen_at is None:
                        try:
                            self.aura.close()
                        except Exception:
                            pass
                        entered.clear()
                        last_state = None
                        last_sig.clear()
                        last_sent_at.clear()
                        errs = 0
                        reopen_at = self._clock() + backoff
                        backoff = min(self.REOPEN_BACKOFF_MAX, backoff * 2.0)
                if stop_evt.is_set():
                    break
                dynamic = bool(prism_ids or flash or
                               any(is_dynamic_mode(effective(m, p)["mode"]) for p in anim_ids))
                if dynamic:
                    wait = 1.0 / float(PRISM_FPS)
                else:
                    intervals = []
                    if a3 and (anim_ids or off_ids):
                        intervals.append(self.STATIC_RESEND)
                    if temp_ids:
                        intervals.append(max(0.3, float(tc.get("interval", 1.0))))
                    if not intervals:
                        wait = 0.05
                    else:
                        wait = max(0.05, min(intervals) - (self._clock() - t0))
                self._sleep(wait, stop_evt)
            self.log("LED main theo nhiệt độ: đã dừng.")
        finally:
            pending = False
            with self._state_lock:
                if self.thread is threading.current_thread():
                    self.thread = None
                    if self._stop_evt is stop_evt:
                        self._stop_evt = None
                    pending = self._restart_pending or self.force
                    self._restart_pending = False
                    self.force = False
                if pending:
                    self._spawn_locked()


LIGHTING_REG_PATH = r"Software\Microsoft\Lighting"
AURA_REG_ID = "VID_0B05&PID_1BED"


def _winreg_reader():
    """Ham doc HKCU chi doc (winreg import tre, chi goi tren Windows)."""
    import winreg

    def read(path, name):
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, path, 0, winreg.KEY_READ) as k:
                if name is None:
                    out, i = [], 0
                    while True:
                        try:
                            out.append(winreg.EnumKey(k, i))
                        except OSError:
                            break
                        i += 1
                    return out
                v, _ = winreg.QueryValueEx(k, name)
                return v
        except Exception:
            return None
    return read


def windows_dynamic_lighting(read=None):
    """True neu Windows Dynamic Lighting dang bat cho bo Aura 0B05:1BED (chi doc registry).

    read(path, name): name None -> danh sach khoa con; nguoc lai -> gia tri / None.
    Thieu khoa, khong phai Windows hay loi doc: False. Khong bao gio ghi registry.
    """
    try:
        if read is None:
            if sys.platform != "win32":
                return False
            read = _winreg_reader()
        if read(LIGHTING_REG_PATH, "AmbientLightingEnabled") != 1:
            return False
        names = read(LIGHTING_REG_PATH + r"\Devices", None)
        if not isinstance(names, (list, tuple)):
            return False
        needle = AURA_REG_ID.upper()
        for nm in names:
            if needle not in str(nm).upper():
                continue
            v = read(LIGHTING_REG_PATH + "\\Devices\\" + str(nm), "AmbientLightingEnabled")
            if v == 1:
                return True
        return False
    except Exception:
        return False


def info_cli():
    """python rog_lcd.py --aura-info"""
    try:
        for d in AuraMainboard.candidates():
            print(f"HID {d['product_id']:04X} usage {d.get('usage_page', 0):04X}:{d.get('usage', 0):04X} "
                  f"if {d.get('interface_number')} · {d.get('product_string')}")
    except Exception as e:
        print(f"Liệt kê HID lỗi: {e}")
        return
    a = AuraMainboard()
    try:
        a.open()
        print(f"Firmware: {a.fw}")
        print(f"Cổng ARGB: {a.n_argb} · LED on-board: {a.mb_leds}")
        print(f"Bảng cấu hình: {a.table_hex()}")
    except Exception as e:
        print(f"Lỗi: {e}")
    finally:
        a.close()


def test3_cli(out_path=None):
    """python rog_lcd.py --aura-test3 : tat lan luot tung kenh hieu ung 0..5 de biet kenh nao tat thiet bi nao."""
    lines = []

    def say(t):
        print(t)
        lines.append(t)
    a = AuraMainboard(say)

    def all_static():
        for e in range(7):
            a._write([0x35, e, 0x00, 0x00, 0x01])
        body = [0x36, 0x00, 0x3F, 0x00] + [255, 255, 255] * 6
        a._write(body)
        a.commit()
    try:
        a.open()
        say("Mỗi bước: bật trắng hết 2 giây, rồi TẮT 1 kênh hiệu ứng trong 5 giây.")
        for e in range(6):
            all_static()
            time.sleep(2)
            say(f"\n== BƯỚC {e}: tắt kênh hiệu ứng {e} (5 giây) – xem cái nào TẮT ==")
            a._write([0x35, e, 0x00, 0x00, MODE_OFF])
            a.commit()
            time.sleep(5)
        all_static()
        say("\nXong (đã bật lại trắng). Ghi lại: bước nào thì BLOCK tắt, bước nào TANK tắt.")
    except Exception as ex:
        say(f"Lỗi: {ex}")
    finally:
        a.close()
        if out_path:
            try:
                with open(out_path, "w", encoding="utf-8") as f:
                    f.write("\n".join(lines))
            except Exception:
                pass
