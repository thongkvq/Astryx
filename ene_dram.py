"""
Driver LED RAM ENE (DDR5) qua SMBus - doc lap, khong phu thuoc UI.

- Thiet bi LED nam tren SMBus cua main (LHM/RAMSPDToolkit), dia chi 0x70..0x77.
- Chi ghi vao cac thiet bi da duoc xac minh o buoc detect (ten AUDA*/AUMA*).
- Moi giao dich thanh ghi (ghi so thanh ghi + doc/ghi gia tri) nam trong
  sensor_lhm._hw_lock de khong dam vao viec LHM doc nhiet RAM.
- KHONG BAO GIO ghi 0xAA vao 0x80A0 (lenh ghi flash, lam mon chip).
"""

import copy
import os
import threading
import time

import sensor_lhm as SL

PROBE_MIN, PROBE_MAX = 0x70, 0x77

REG_INDEX = 0x00
REG_DATA_RW = 0x01
REG_DATA_RD = 0x81

NAME_ADDR = 0x1000
NAME_LEN = 16
CFG_ADDR = 0x1C00
CFG_LED_COUNT = CFG_ADDR + 0x02

REG_DIRECT = 0x8020
REG_MODE = 0x8021
REG_SPEED = 0x8022
REG_DIRECTION = 0x8023
REG_APPLY = 0x80A0
REG_EFFECT_COLORS = 0x8160     # mau hieu ung ban V2, 3 byte/LED: R, B, G
REG_DIRECT_COLORS = 0x8100     # mau che do Direct ban V2, 3 byte/LED: R, B, G

APPLY_VALUE = 0x01             # CHI dung 0x01; 0xAA = ghi flash

EFFECTS = [
    ("static", "Tĩnh"),
    ("breathing", "Thở"),
    ("flash", "Nháy"),
    ("spectrum", "Đổi màu toàn dải"),
    ("rainbow", "Cầu vồng"),
    ("off", "Tắt"),
]
EFFECT_CODES = {"off": 0, "static": 1, "breathing": 2, "flash": 3, "spectrum": 4, "rainbow": 5}
EFFECT_KEYS = tuple(k for k, _ in EFFECTS)

FIELDS = ("enabled", "sync_mb", "effect", "color", "brightness", "speed")
# Do tren may that (2026-12-19): hieu ung Tho/Nhay cua Aura main (nhip co dinh theo firmware AULA3)
# khop voi ENE o nac 1 ("Nhanh"); nac mac dinh 2 tho cham hon main.
SYNC_TEMPO_SPEED = 1
DEFAULT_RAM_LED = {
    "enabled": True,
    "sync_mb": True,
    "effect": "static",
    "color": "#ff0050",
    "brightness": 100,
    "speed": 2,
}

# Hieu ung Aura main -> ma ENE gan nhat.
# Wave khong co tuong duong: gan voi rainbow (mau chay doc thanh).
# Chase / Nhấp nháy -> flash; Chase Fade -> breathing; Color Cycle -> spectrum.
# Theo nhiệt độ: static voi mau hien tai (xu ly rieng trong main_led_state).
MAIN_TO_ENE = {
    "Static": "static",
    "Breathing": "breathing",
    "Flash": "flash",
    "Color Cycle": "spectrum",
    "Rainbow": "rainbow",
    "Wave": "rainbow",
    "Chase": "flash",
    "Chase Fade": "breathing",
    "Nhấp nháy": "flash",
}


class EneError(Exception):
    pass


def hex2rgb(h):
    h = str(h or "").strip().lstrip("#")
    if len(h) == 3:
        h = "".join(c * 2 for c in h)
    try:
        if len(h) == 6:
            return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4))
    except ValueError:
        pass
    return (255, 255, 255)


def rgb2hex(rgb):
    return "#{:02x}{:02x}{:02x}".format(*[max(0, min(255, int(v))) for v in rgb[:3]])


def _clamp_int(v, lo, hi, default):
    try:
        return max(lo, min(hi, int(round(float(v)))))
    except (TypeError, ValueError):
        return default


def _norm_ram_led(m):
    out = m if isinstance(m, dict) else {}
    out["enabled"] = bool(out.get("enabled", DEFAULT_RAM_LED["enabled"]))
    out["sync_mb"] = bool(out.get("sync_mb", DEFAULT_RAM_LED["sync_mb"]))
    eff = str(out.get("effect", DEFAULT_RAM_LED["effect"]) or "").strip().lower()
    out["effect"] = eff if eff in EFFECT_CODES else DEFAULT_RAM_LED["effect"]
    c = str(out.get("color", DEFAULT_RAM_LED["color"]) or "").strip()
    # validate #rrggbb (hoac #rgb)
    h = c.lstrip("#")
    ok = len(h) == 6 and all(ch in "0123456789abcdefABCDEF" for ch in h)
    if not ok and len(h) == 3 and all(ch in "0123456789abcdefABCDEF" for ch in h):
        h = "".join(ch * 2 for ch in h)
        ok = True
    out["color"] = "#" + h.lower() if ok else DEFAULT_RAM_LED["color"]
    out["brightness"] = _clamp_int(out.get("brightness", 100), 0, 100, 100)
    out["speed"] = _clamp_int(out.get("speed", 2), 0, 4, 2)
    return out


def fill_cfg(cfg):
    """Bo sung/norm hoa cfg['ram_led'] (config cu hoac chinh tay)."""
    if not isinstance(cfg, dict):
        raise TypeError("cfg phải là dict")
    return _norm_ram_led(cfg.setdefault("ram_led", {}))


def _main_led_config(mb_led):
    """Copy + fill cfg mb_led de dung aura_mb.effective (khong sua cfg goc)."""
    import aura_mb
    m = copy.deepcopy(mb_led) if isinstance(mb_led, dict) else {}
    aura_mb.fill_cfg({"mb_led": m})
    return m, aura_mb


def main_led_state(mb_led, temp_color=None):
    """Chon hieu ung/mau/do sang dang ap cho LED main -> {effect,color,brightness}.

    - Neu mb_led.sync: aura_mb.effective lay tu mb_led.all (mau/hieu ung/do sang chung).
    - Khong sync: lay cong dang chon (sel); neu cong do tat thi tim cong khac dang bat.
    - Tat ca cong off -> off.
    - Hieu ung khong co ma ENE (vd Theo nhiệt độ): static voi mau hien tai.
    """
    m, aura_mb = _main_led_config(mb_led)
    sel = m.get("sel")
    ports = list(m.get("ports", {}).keys())
    order = ([sel] if sel in m.get("ports", {}) else []) + [p for p in ports if p != sel]
    chosen = None
    for pid in order:
        e = aura_mb.effective(m, pid)
        if not e.get("off"):
            chosen = e
            break
    if chosen is None:
        e = aura_mb.effective(m, order[0]) if order else {
            "mode": "Static", "color": "#ffffff", "brightness": 100}
        return {"effect": "off", "color": hex2rgb(e.get("color", "#ffffff")),
                "brightness": _clamp_int(e.get("brightness", 100), 0, 100, 100)}
    mode = str(chosen.get("mode") or "")
    color = chosen.get("color", "#ffffff")
    brightness = _clamp_int(chosen.get("brightness", 100), 0, 100, 100)
    if mode == aura_mb.TEMP_MODE or mode == aura_mb.PRISM_MODE:
        c = temp_color
        if not c:
            cols = m.get("temp", {}).get("colors") or []
            c = cols[0] if cols else "#ffffff"
        return {"effect": "static", "color": hex2rgb(c), "brightness": brightness}
    if mode in ("off", "Off", "OFF", "Tắt", "TAT"):
        return {"effect": "off", "color": hex2rgb(color), "brightness": brightness}
    eff = MAIN_TO_ENE.get(mode, "static")
    return {"effect": eff, "color": hex2rgb(color), "brightness": brightness}


def resolve(cfg, temp_color=None):
    """Cau hinh LED RAM thuc te tu cfg (ram_led + mb_led), khong sua cfg.

    Tra ve {enabled, effect, color(RGB tuple), brightness, speed}.
    Khi enabled=False: backend khong ghi phan cung RAM (tranh dong vao).
    """
    rl = _norm_ram_led(copy.deepcopy((cfg or {}).get("ram_led") or {}))
    out = {
        "enabled": rl["enabled"],
        "effect": rl["effect"],
        "color": hex2rgb(rl["color"]),
        "brightness": rl["brightness"],
        "speed": rl["speed"],
    }
    if rl["enabled"] and rl["sync_mb"]:
        st = main_led_state((cfg or {}).get("mb_led"), temp_color=temp_color)
        out.update(effect=st["effect"], color=st["color"], brightness=st["brightness"])
    return out


def _swap_reg(reg):
    reg = int(reg) & 0xFFFF
    return ((reg << 8) & 0xFF00) | ((reg >> 8) & 0xFF)


def _decode_name(raw):
    b = bytes(raw).split(b"\x00", 1)[0].split(b"\xff", 1)[0]
    return b.decode("ascii", "replace").strip()


def _bus_port(bus, index):
    try:
        if hasattr(bus, "IsPortIDSet") and not bool(bus.IsPortIDSet):
            return index
        v = getattr(bus, "PortID", None)
        if v is not None:
            return int(v)
    except Exception:
        pass
    return index


def _registered_buses():
    """Lay RegisteredSMBuses tu assembly RAMSPDToolkit (LHM da nap)."""
    import clr
    dll = os.path.join(SL.LHM_DIR, "RAMSPDToolkit-NDD.dll")
    if os.path.exists(dll):
        try:
            clr.AddReference(dll)
        except Exception:
            pass
    try:
        from RAMSPDToolkit.I2CSMBus import SMBusManager
        buses = SMBusManager.RegisteredSMBuses
    except Exception as e:
        raise EneError(f"Không lấy được danh sách SMBus của LHM: {e}")
    if buses is None:
        return []
    try:
        return list(buses)
    except Exception:
        return [b for b in buses]


class EneDram:
    """Driver LED RAM ENE DDR5. Dung Computer chung cua sensor_lhm (khong mo Computer moi)."""

    def __init__(self, log=print, buses_getter=None):
        self.log = log
        self._get_buses = buses_getter or self._default_buses
        self._lock = threading.RLock()
        self._devices = []          # dev dict co them bus, bus_port, name, leds
        self._verified = set()      # {(id(bus), addr)} da xac minh ten AUDA/AUMA

    @property
    def devices(self):
        return self._public_list(self._devices)

    # ------------------------------------------------------------ bus --
    def _default_buses(self):
        r = SL.get_reader(log=self.log)
        if not r.wait_ready(timeout=15.0):
            raise EneError(r.error or "LHM chưa sẵn sàng (cần quyền Administrator và driver PawnIO).")
        comp = getattr(r, "computer", None)
        if comp is None:
            raise EneError("LHM chưa mở Computer (không lấy được SMBus cho LED RAM).")
        with SL._hw_lock:
            try:
                enabled = bool(comp.IsMemoryEnabled)
            except Exception:
                enabled = False
            if not enabled:
                try:
                    comp.IsMemoryEnabled = True
                    comp.Update()
                except Exception as e:
                    raise EneError(f"Không bật được nhóm Memory của LHM: {e}")
        buses = _registered_buses()
        if not buses:
            raise EneError("Không có SMBus nào của LHM. Cần bật nhóm Memory "
                           "(Administrator + driver PawnIO) rồi thử lại.")
        return buses

    # -------------------------------------------------------- giao dich --
    def _read_reg(self, dev, reg):
        """Doc 1 thanh ghi 16 bit (ca cap ghi so thanh ghi + doc gia tri trong _hw_lock)."""
        addr = int(dev["addr"])
        if not (PROBE_MIN <= addr <= PROBE_MAX):
            raise EneError(f"Từ chối đọc địa chỉ ngoài 0x70-0x77: 0x{addr:02X}")
        bus = dev["bus"]
        word = _swap_reg(reg)
        with SL._hw_lock:
            rc = bus.i2c_smbus_write_word_data(addr, REG_INDEX, word)
            if rc is not None and int(rc) < 0:
                raise EneError(f"Ghi số thanh ghi 0x{int(reg):04X} tới 0x{addr:02X} lỗi ({int(rc)}).")
            v = bus.i2c_smbus_read_byte_data(addr, REG_DATA_RD)
            if v is None or int(v) < 0:
                raise EneError(f"Đọc thanh ghi 0x{int(reg):04X} của 0x{addr:02X} lỗi ({v}).")
            return int(v) & 0xFF

    def _write_reg(self, dev, reg, value):
        """Ham ghi cap thap DUY NHAT. Chi ghi thiet bi da xac minh o detect()."""
        addr = int(dev["addr"])
        bus = dev["bus"]
        if not (PROBE_MIN <= addr <= PROBE_MAX):
            raise EneError(f"Từ chối ghi địa chỉ ngoài 0x70-0x77: 0x{addr:02X}")
        if (id(bus), addr) not in self._verified:
            raise EneError(f"Từ chối ghi 0x{addr:02X}: thiết bị chưa được xác minh (tên ENE).")
        val = int(value)
        if not (0 <= val <= 0xFF):
            raise EneError(f"Giá trị ghi không hợp lệ: {value!r}")
        if int(reg) == REG_APPLY and val == 0xAA:
            raise EneError("Từ chối ghi 0xAA vào 0x80A0 (lệnh ghi flash).")
        word = _swap_reg(reg)
        with SL._hw_lock:
            rc = bus.i2c_smbus_write_word_data(addr, REG_INDEX, word)
            if rc is not None and int(rc) < 0:
                raise EneError(f"Ghi số thanh ghi 0x{int(reg):04X} tới 0x{addr:02X} lỗi ({int(rc)}).")
            rc = bus.i2c_smbus_write_byte_data(addr, REG_DATA_RW, val)
            if rc is not None and int(rc) < 0:
                raise EneError(f"Ghi thanh ghi 0x{int(reg):04X} tới 0x{addr:02X} lỗi ({int(rc)}).")

    # ------------------------------------------------------------- detect --
    @staticmethod
    def _public(dev):
        return {"bus_port": int(dev["bus_port"]), "addr": int(dev["addr"]),
                "name": str(dev["name"]), "leds": int(dev["leds"])}

    @classmethod
    def _public_list(cls, devs):
        return [cls._public(d) for d in devs]

    def detect(self):
        """Quet 0x70-0x77 tren moi SMBus, doc ten, chi nhan AUDA*/AUMA*. Chi doc."""
        with self._lock:
            buses = self._get_buses()
            found, verified = [], set()
            for idx, bus in enumerate(buses):
                port = _bus_port(bus, idx)
                for addr in range(PROBE_MIN, PROBE_MAX + 1):
                    try:
                        with SL._hw_lock:
                            rc = bus.i2c_smbus_read_byte(addr)
                    except Exception:
                        continue
                    if rc is None or int(rc) < 0:
                        continue
                    dev = {"bus": bus, "bus_port": port, "addr": addr}
                    try:
                        raw = bytes(self._read_reg(dev, NAME_ADDR + i) for i in range(NAME_LEN))
                    except Exception as e:
                        self.log(f"LED RAM: đọc tên 0x{addr:02X} lỗi: {e}")
                        continue
                    name = _decode_name(raw)
                    if not name.startswith(("AUDA", "AUMA")):
                        self.log(f"LED RAM: bỏ qua 0x{addr:02X} (tên lạ '{name}').")
                        continue
                    try:
                        raw_leds = self._read_reg(dev, CFG_LED_COUNT)
                    except Exception as e:
                        self.log(f"LED RAM: đọc số LED 0x{addr:02X} lỗi: {e}")
                        continue
                    leds = max(1, min(16, int(raw_leds)))
                    dev["name"], dev["leds"] = name, leds
                    found.append(dev)
                    verified.add((id(bus), addr))
                    self.log(f"LED RAM: thấy {name} tại 0x{addr:02X} (bus {port}, {leds} LED).")
            self._devices = found
            self._verified = verified
            return self._public_list(found)

    def _ensure_detected(self):
        if not self._devices and not self._verified:
            self.detect()
        if not self._devices:
            raise EneError("Không tìm thấy LED RAM ENE (AUDA/AUMA) trên SMBus.")

    # ------------------------------------------------------------- apply --
    def _write_rgb_leds(self, dev, base, colors, leds):
        for i in range(leds):
            r, g, b = colors[i % len(colors)]
            off = base + 3 * i
            # Thu tu byte tren ENE: R, B, G
            self._write_reg(dev, off, r)
            self._write_reg(dev, off + 1, b)
            self._write_reg(dev, off + 2, g)

    def _norm_colors(self, colors, brightness):
        if colors is None:
            src = [(255, 255, 255)]
        elif isinstance(colors, str):
            src = [hex2rgb(colors)]
        elif isinstance(colors, (tuple, list)) and len(colors) == 3 and \
                all(isinstance(c, (int, float)) for c in colors):
            src = [tuple(colors)]
        else:
            src = []
            for c in colors:
                if isinstance(c, str):
                    src.append(hex2rgb(c))
                else:
                    try:
                        src.append(tuple(int(v) for v in c[:3]))
                    except Exception:
                        pass
            if not src:
                src = [(255, 255, 255)]
        k = max(0, min(100, int(brightness))) / 100.0
        out = []
        for r, g, b in src:
            out.append((max(0, min(255, int(round(r * k)))),
                        max(0, min(255, int(round(g * k)))),
                        max(0, min(255, int(round(b * k))))))
        return out

    def apply(self, effect, colors, speed=2, brightness=100):
        """Dat hieu ung + mau cho moi thanh da xac minh.

        colors: (r,g,b) hoac danh sach (r,g,b); brightness 0-100 nhan vao mau.
        Ghi mau vao 0x8160 tung byte (R, B, G), 0x8020=0, mode/speed, 0x80A0=1.
        """
        self._ensure_detected()
        key = str(effect).strip().lower()
        if key not in EFFECT_CODES:
            raise EneError(f"Hiệu ứng LED RAM không hợp lệ: {effect!r}")
        code = EFFECT_CODES[key]
        speed = _clamp_int(speed, 0, 4, 2)
        brightness = _clamp_int(brightness, 0, 100, 100)
        rgb = self._norm_colors(colors, brightness)
        with self._lock:
            for dev in self._devices:
                self._write_rgb_leds(dev, REG_EFFECT_COLORS, rgb, int(dev["leds"]))
                self._write_reg(dev, REG_DIRECT, 0)
                self._write_reg(dev, REG_MODE, code)
                self._write_reg(dev, REG_SPEED, speed)
                self._write_reg(dev, REG_APPLY, APPLY_VALUE)

    def off(self):
        """Tat LED RAM (mode 0) khong dong vao mau."""
        self._ensure_detected()
        with self._lock:
            for dev in self._devices:
                self._write_reg(dev, REG_DIRECT, 0)
                self._write_reg(dev, REG_MODE, 0)
                self._write_reg(dev, REG_APPLY, APPLY_VALUE)

    # ------------------------------------------------------------- state --
    def _read_colors(self, dev, base):
        leds = int(dev["leds"])
        out = []
        for i in range(leds):
            off = base + 3 * i
            r = self._read_reg(dev, off)
            b = self._read_reg(dev, off + 1)
            g = self._read_reg(dev, off + 2)
            out.append((r, g, b))
        return out

    def read_state(self):
        """Doc trang thai hien tai tung thanh de khoi phuc (mode, speed, mau...)."""
        self._ensure_detected()
        with self._lock:
            sticks = []
            for dev in self._devices:
                direct = self._read_reg(dev, REG_DIRECT)
                st = {
                    "bus_port": int(dev["bus_port"]),
                    "addr": int(dev["addr"]),
                    "name": str(dev["name"]),
                    "leds": int(dev["leds"]),
                    "direct": direct,
                    "mode": self._read_reg(dev, REG_MODE),
                    "speed": self._read_reg(dev, REG_SPEED),
                    "direction": self._read_reg(dev, REG_DIRECTION),
                    "colors": self._read_colors(dev, REG_EFFECT_COLORS),
                }
                if direct:
                    st["direct_colors"] = self._read_colors(dev, REG_DIRECT_COLORS)
                sticks.append(st)
            return sticks

    def restore(self, states):
        """Ghi lai dung trang thai do read_state() tra ve (khong nhan brightness)."""
        if not states:
            return
        self._ensure_detected()
        with self._lock:
            by_key = {(int(d["bus_port"]), int(d["addr"])): d for d in self._devices}
            for st in states:
                key = (int(st.get("bus_port", 0)), int(st.get("addr", -1)))
                dev = by_key.get(key)
                if dev is None:
                    matches = [d for d in self._devices if int(d["addr"]) == key[1]]
                    if len(matches) != 1:
                        raise EneError(f"Không tìm thấy LED RAM 0x{key[1]:02X} để khôi phục.")
                    dev = matches[0]
                leds = int(dev["leds"])
                colors = list(st.get("colors") or [])
                if not colors:
                    colors = [(0, 0, 0)]
                self._write_rgb_leds(dev, REG_EFFECT_COLORS, colors, leds)
                if "direct_colors" in st:
                    dc = list(st.get("direct_colors") or [])
                    if not dc:
                        dc = [(0, 0, 0)]
                    self._write_rgb_leds(dev, REG_DIRECT_COLORS, dc, leds)
                self._write_reg(dev, REG_DIRECT, int(st.get("direct", 0)))
                self._write_reg(dev, REG_MODE, int(st["mode"]))
                self._write_reg(dev, REG_SPEED, int(st["speed"]))
                self._write_reg(dev, REG_DIRECTION, int(st.get("direction", 0)))
                self._write_reg(dev, REG_APPLY, APPLY_VALUE)

    def test_pattern(self, seconds=3.0, sleep=time.sleep):
        """Do tinh 3 giay roi khoi phuc dung mode/mau/speed doc duoc luc dau."""
        sticks = self.detect()
        if not sticks:
            raise EneError("Không tìm thấy LED RAM ENE (AUDA/AUMA) trên SMBus.")
        old = self.read_state()
        try:
            self.apply("static", [(255, 0, 0)], speed=2, brightness=100)
            sleep(max(0.0, float(seconds)))
        finally:
            self.restore(old)
        return old


def main(argv=None):
    import argparse
    import sys
    for s in (sys.stdout, sys.stderr):   # chuyen huong ra file tren Windows mac dinh cp1252
        try:
            s.reconfigure(encoding="utf-8", errors="replace")
        except Exception:
            pass
    ap = argparse.ArgumentParser(description="GLACIS - LED RAM ENE DDR5 (SMBus)")
    g = ap.add_mutually_exclusive_group(required=True)
    g.add_argument("--scan", action="store_true", help="Chỉ đọc và in thiết bị LED RAM")
    g.add_argument("--test", action="store_true", help="Đỏ tĩnh 3 giây rồi khôi phục trạng thái cũ")
    args = ap.parse_args(argv)
    d = EneDram()
    try:
        if args.scan:
            sticks = d.detect()
            if not sticks:
                print("Không tìm thấy LED RAM ENE (AUDA/AUMA) trên SMBus.")
                return 1
            for s in sticks:
                print(f"bus {s['bus_port']} · 0x{s['addr']:02X} · {s['name']} · {s['leds']} LED")
            return 0
        if args.test:
            print("Đỏ tĩnh 3 giây rồi khôi phục trạng thái cũ...")
            old = d.test_pattern(seconds=3.0)
            for s in old:
                print(f"Đã khôi phục 0x{s['addr']:02X}: mode={s['mode']} speed={s['speed']} "
                      f"direct={s['direct']}")
            return 0
    except Exception as e:
        print(f"Lỗi: {e}")
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
