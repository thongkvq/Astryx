"""Doc/ghi cau hinh D5 NEXT + LEAKSHIELD (Aqua Computer USB HID feature report 3).

- Codec thuan (bytes <-> dict) khong can thiet bi, test duoc tren Linux.
- Lop ghi: moi thao tac mo handle hid rieng, khoa theo thiet bi, luu ban sao
  goc mot lan duy nhat vao <thu muc config>/aqua_backup/, ghi + luu (2 lenh)
  + doc lai xac nhan. Khong bao gio tu ghi khi khoi dong/thoat.

Cau hinh nam tren thiet bi; app khong luu ban sao trong config.json.
"""

from __future__ import annotations

import colorsys
import math
import os
import re
import struct
import threading
import time

VID = 0x0C70
D5_PID = 0xF00E
LEAK_PID = 0xF014
INTERFACE = 1
USAGE_PAGE = 0xFF00
CFG_REPORT_ID = 3
CFG_LEN = {"d5": 809, "leak": 750}
DEV_PID = {"d5": D5_PID, "leak": LEAK_PID}
DEV_NAME = {"d5": "D5 NEXT", "leak": "LEAKSHIELD"}
BACKUP_NAME = {"d5": "d5next_original.bin", "leak": "leakshield_original.bin"}

# Report luu cau hinh (khong phai feature report co CRC).
SAVE_REPORT = bytes.fromhex("02000000020000000034c6")

# --- D5 NEXT: kenh bom/quat (offset tuyet doi trong feature report) ---
CH_BASE = {"pump": 0x96, "fan": 0x41}
CH_LIMITS = {
    "pump": {"min": 0x39, "max": 0x3B, "fallback": 0x3D},
    "fan": {"min": 0x30, "max": 0x32, "fallback": 0x34},
}
CH_MODE_NAMES = {0: "manual", 1: "pid", 2: "curve"}

# --- Den ---
BRIGHT_OFF = {"d5": 237, "leak": 571}
ON_OFF = {"d5": 239, "leak": 573}
RGB_OFF = {("d5", "ring"): 663, ("d5", "header"): 243, ("leak", "ring"): 577}
RGB_LEN = 67

# Trong khoi RGB 67 byte.
BLOCK_EFFECT = 0
BLOCK_SRC_FLAGS = 1
BLOCK_FLAGS = 2
BLOCK_SOURCE = 3
COLOR_BASE = 43
COLOR_SLOTS = 6
PARAM_COUNT_OFF = 19
COLOR_MAX = 6

NO_SOURCE = 0xFFFF
WATER_SOURCE = 0x0000

LIMITS = {
    "pump_min": 20.0,
    "curve_points": 16,
    "curve_temp_min": 10.0,
    "curve_temp_max": 60.0,
}


class AquaError(Exception):
    """Loi kiem tra du lieu / thiet bi (thong diep tieng Viet co dau)."""


# ---------------------------------------------------------------- CRC-16/USB --
def crc16_usb(data: bytes) -> int:
    """CRC-16/USB: poly 0x8005 reflected (0xA001), init 0xFFFF, xorout 0xFFFF."""
    crc = 0xFFFF
    for b in data:
        crc ^= b
        for _ in range(8):
            if crc & 1:
                crc = (crc >> 1) ^ 0xA001
            else:
                crc >>= 1
    return crc ^ 0xFFFF


def report_crc_ok(report: bytes) -> bool:
    if not report or len(report) < 3:
        return False
    want = struct.unpack(">H", report[-2:])[0]
    return crc16_usb(bytes(report[1:-2])) == want


def set_report_crc(buf: bytearray) -> None:
    if len(buf) < 3:
        return
    buf[-2:] = struct.pack(">H", crc16_usb(bytes(buf[1:-2])))


# ---------------------------------------------------------------- so lieu --
def _to_float(v) -> float | None:
    if isinstance(v, bool):
        return None
    if isinstance(v, (int, float)):
        f = float(v)
    elif isinstance(v, str):
        s = v.strip()
        if not s:
            return None
        try:
            f = float(s)
        except Exception:
            return None
    else:
        return None
    if not math.isfinite(f):
        return None
    return f


def _num(v, label: str) -> float:
    f = _to_float(v)
    if f is None:
        raise AquaError(f"{label} không phải số hợp lệ")
    return f


def _raw_u16(buf, off: int) -> int | None:
    if off < 0 or off + 2 > len(buf):
        return None
    return struct.unpack_from(">H", buf, off)[0]


def _put_u16(buf, off: int, val: int) -> None:
    struct.pack_into(">H", buf, off, int(val) & 0xFFFF)


def _scaled(buf, off: int, div: float = 100.0) -> float | None:
    raw = _raw_u16(buf, off)
    if raw is None or raw == 0x7FFF:
        return None
    return round(raw / div, 2)


# ---------------------------------------------------------------- hieu ung --
def _param(key, label, default, offset, minv=0, maxv=100):
    return {"key": key, "label": label, "default": int(default), "offset": int(offset),
            "min": int(minv), "max": int(maxv)}


def _flag(key, label, bit, default=False):
    return {"key": key, "label": label, "bit": int(bit), "default": bool(default)}


_EFFECTS: dict[str, dict] = {}
_ORDER: list[str] = []


def _add(eid, code, name, *, devices=("d5", "leak"), params=(), flags=(),
         cmin=0, cmax=0, labels=(), defaults=(), count=None, extra=None,
         fixed_source=None, special=None):
    _ORDER.append(eid)
    _EFFECTS[eid] = {
        "code": int(code), "name": name, "devices": tuple(devices),
        "params": tuple(params), "flags": tuple(flags),
        "cmin": int(cmin), "cmax": int(cmax),
        "labels": tuple(labels), "defaults": tuple(defaults),
        "count": count, "extra": dict(extra or {}),
        "fixed_source": fixed_source, "special": special,
    }


_add("single", 0x01, "Một màu",
     cmin=1, cmax=1, labels=("Màu",), defaults=("#ffffff",))

_add("breathing", 0x02, "Thở",
     params=(_param("speed", "Tốc độ", 60, 19),
             _param("intensity", "Cường độ", 80, 21),
             _param("delay_max", "Trễ tối đa", 5, 23),
             _param("delay_min", "Trễ tối thiểu", 20, 25)),
     cmin=1, cmax=1, labels=("Màu",), defaults=("#ffffff",))

_add("rainbow", 0x03, "Cầu vồng xoay",
     params=(_param("speed", "Tốc độ", 50, 19),
             _param("range", "Phạm vi", 100, 21)),
     flags=(_flag("reverse", "Đảo chiều", 0x02),))

_add("blinking", 0x04, "Nháy",
     params=(_param("speed", "Tốc độ", 40, 19),),
     flags=(_flag("fade_in", "Mờ dần vào", 0x02, True),
            _flag("fade_out", "Mờ dần ra", 0x04, True)),
     cmin=2, cmax=6,
     labels=("Nền", "Màu 1", "Màu 2", "Màu 3", "Màu 4", "Màu 5"),
     defaults=("#000000", "#ffffff"),
     count={"offset": 21, "subtract": 1})

_add("colorchange", 0x05, "Đổi màu",
     params=(_param("speed", "Tốc độ", 40, 19),),
     flags=(_flag("fade", "Chuyển mờ", 0x04),
            _flag("random", "Ngẫu nhiên", 0x08),
            _flag("slide", "Trượt", 0x10)),
     cmin=2, cmax=6,
     labels=("Màu 1", "Màu 2", "Màu 3", "Màu 4", "Màu 5", "Màu 6"),
     defaults=("#ff0000", "#00ff00"),
     count={"offset": 21, "subtract": 0})

_add("sequence", 0x07, "Trình tự",
     params=(_param("speed", "Tốc độ", 25, 19),
             _param("smooth", "Mượt", 30, 21),
             _param("delay_after", "Trễ sau", 10, 25),
             _param("delay_before", "Trễ trước", 5, 27)),
     cmin=2, cmax=6,
     labels=("Nền", "Màu 1", "Màu 2", "Màu 3", "Màu 4", "Màu 5"),
     defaults=("#000000", "#ff0000"),
     count={"offset": 23, "subtract": 1})

_add("scanner", 0x08, "Quét",
     params=(_param("speed", "Tốc độ", 25, 19),
             _param("smooth", "Mượt", 40, 21),
             _param("width", "Độ rộng", 20, 23)),
     cmin=3, cmax=3,
     labels=("Nền", "Màu 1", "Màu 2"),
     defaults=("#000000", "#ff0000", "#00ff00"))

_add("laser", 0x09, "Laser",
     params=(_param("speed", "Tốc độ", 25, 19),
             _param("smooth", "Mượt", 40, 21),
             _param("width", "Độ rộng", 20, 23)),
     cmin=3, cmax=3,
     labels=("Nền", "Màu 1", "Màu 2"),
     defaults=("#000000", "#ff0000", "#00ff00"))

_add("wave", 0x0A, "Sóng",
     params=(_param("speed", "Tốc độ", 25, 19),
             _param("smooth", "Mượt", 40, 21),
             _param("width", "Độ rộng", 20, 23)),
     cmin=2, cmax=6,
     labels=("Nền", "Màu 1", "Màu 2", "Màu 3", "Màu 4", "Màu 5"),
     defaults=("#000000", "#ffffff"),
     count={"offset": 25, "subtract": 1})

_add("colorsequence", 0x0B, "Trình tự màu",
     params=(_param("speed", "Tốc độ", 30, 19),
             _param("smooth", "Mượt", 40, 21),
             _param("change_speed", "Tốc độ chuyển", 80, 27)),
     cmin=2, cmax=6,
     labels=("Màu 1", "Màu 2", "Màu 3", "Màu 4", "Màu 5", "Màu 6"),
     defaults=("#ff0000", "#00ff00"),
     count={"offset": 25, "subtract": 0},
     extra={23: 1})

_add("colorshift", 0x0C, "Dịch màu",
     params=(_param("speed", "Tốc độ", 30, 19),
             _param("range", "Phạm vi", 50, 21),
             _param("area", "Diện tích", 25, 23)),
     flags=(_flag("reverse", "Đảo chiều", 0x02),),
     cmin=1, cmax=1, labels=("Màu",), defaults=("#ffffff",))

_add("flame", 0x0E, "Ngọn lửa",
     params=(_param("intensity", "Cường độ", 50, 19),),
     cmin=3, cmax=3,
     labels=("Màu 1", "Màu 2", "Màu 3"),
     defaults=("#ff0000", "#ff8000", "#ffff00"))

_add("swiping", 0x13, "Vuốt",
     params=(_param("speed", "Tốc độ", 35, 19),
             _param("smooth", "Mượt", 10, 21),
             _param("size", "Kích thước", 5, 23),
             _param("change_speed", "Tốc độ chuyển", 90, 25),
             _param("range", "Phạm vi", 25, 27)),
     flags=(_flag("reverse", "Đảo chiều", 0x01),),
     cmin=2, cmax=2, labels=("Điểm", "Dải"),
     defaults=("#ffffff", "#000000"))

_add("colorswitch", 0x12, "Đổi màu theo nhiệt nước",
     devices=("d5",),
     params=tuple(_param(f"limit{i + 1}", f"Ngưỡng {i + 1}", 25 + 5 * i, 23 + 2 * i, 10, 60)
                  for i in range(5)),
     flags=(_flag("fade", "Mờ dần", 0x01),
            _flag("blink", "Nháy", 0x40)),
     cmin=2, cmax=6,
     labels=("Màu 1", "Màu 2", "Màu 3", "Màu 4", "Màu 5", "Màu 6"),
     defaults=("#00ff00", "#ff0000"),
     count={"offset": 19, "subtract": 1},
     extra={21: 0, 33: 100},
     fixed_source=WATER_SOURCE,
     special="colorswitch")

_CODE_TO_ID = {spec["code"]: eid for eid, spec in _EFFECTS.items()}


def effects() -> list[dict]:
    """Mo ta cac hieu ung cho UI (ten/nhan tieng Viet co dau)."""
    out = []
    for eid in _ORDER:
        spec = _EFFECTS[eid]
        colors = {
            "min": spec["cmin"],
            "max": spec["cmax"],
            "labels": list(spec["labels"]),
        }
        if spec["defaults"]:
            colors["default"] = list(spec["defaults"])
        out.append({
            "id": eid,
            "name": spec["name"],
            "devices": list(spec["devices"]),
            "colors": colors,
            "params": [
                {"key": p["key"], "label": p["label"], "min": p["min"],
                 "max": p["max"], "default": p["default"]}
                for p in spec["params"]
            ],
            "flags": [
                {"key": f["key"], "label": f["label"], "default": f["default"]}
                for f in spec["flags"]
            ],
        })
    return out


# ---------------------------------------------------------------- mau sac --
_COLOR_RE = re.compile(r"^#[0-9a-fA-F]{6}$")


def _parse_color(v, idx: int) -> tuple[int, int, int]:
    if not isinstance(v, str) or not _COLOR_RE.match(v.strip()):
        raise AquaError(f"Màu thứ {idx + 1} không hợp lệ (cần #rrggbb)")
    s = v.strip()
    return int(s[1:3], 16), int(s[3:5], 16), int(s[5:7], 16)


def rgb_to_hsv_units(r: int, g: int, b: int) -> tuple[int, int, int]:
    h, s, v = colorsys.rgb_to_hsv(r / 255.0, g / 255.0, b / 255.0)
    return int(round(h * 1536.0)) % 1536, int(round(s * 255.0)), int(round(v * 255.0))


def hsv_units_to_hex(hue: int, sat: int, val: int) -> str:
    h = (int(hue) % 1536) / 1536.0
    r, g, b = colorsys.hsv_to_rgb(h, max(0, min(255, sat)) / 255.0,
                                  max(0, min(255, val)) / 255.0)
    return "#%02x%02x%02x" % (int(round(r * 255.0)), int(round(g * 255.0)),
                              int(round(b * 255.0)))


def _validate_rgb(device: str, rgb) -> dict:
    if device not in ("d5", "leak"):
        raise AquaError("Thiết bị không hợp lệ")
    if not isinstance(rgb, dict):
        raise AquaError("Dữ liệu màu không hợp lệ")
    eid = rgb.get("effect")
    if not isinstance(eid, str) or eid not in _EFFECTS:
        raise AquaError("Hiệu ứng đèn không hợp lệ")
    spec = _EFFECTS[eid]
    if device not in spec["devices"]:
        raise AquaError(f"Hiệu ứng '{spec['name']}' không hỗ trợ trên {DEV_NAME[device]}")

    raw_colors = rgb.get("colors")
    if raw_colors is None:
        raw_colors = []
    if not isinstance(raw_colors, (list, tuple)):
        raise AquaError("Danh sách màu không hợp lệ")
    colors = [_parse_color(c, i) for i, c in enumerate(raw_colors)]
    n = len(colors)
    if n < spec["cmin"] or n > spec["cmax"]:
        if spec["cmin"] == spec["cmax"]:
            raise AquaError(f"Hiệu ứng '{spec['name']}' cần đúng {spec['cmin']} màu")
        raise AquaError(
            f"Hiệu ứng '{spec['name']}' cần {spec['cmin']}–{spec['cmax']} màu (đang có {n})")

    params_in = rgb.get("params")
    if params_in is None:
        params_in = {}
    if not isinstance(params_in, dict):
        raise AquaError("Tham số hiệu ứng không hợp lệ")
    known = {p["key"]: p for p in spec["params"]}

    if spec["special"] == "colorswitch":
        need = n - 1
        params = {}
        for i in range(need):
            key = f"limit{i + 1}"
            p = known[key]
            if key not in params_in:
                raise AquaError(f"Thiếu ngưỡng nhiệt {p['label'].lower()} cho số màu đã chọn")
            val = _num(params_in[key], p["label"])
            if val < p["min"] or val > p["max"]:
                raise AquaError(f"{p['label']} phải trong khoảng {p['min']}–{p['max']} °C")
            params[key] = int(round(val))
        for k in params_in:
            if k not in known:
                raise AquaError(f"Tham số không hợp lệ: {k}")
        for i in range(1, need):
            if params[f"limit{i + 1}"] <= params[f"limit{i}"]:
                raise AquaError("Các ngưỡng nhiệt phải tăng dần")
    else:
        for k in params_in:
            if k not in known:
                raise AquaError(f"Tham số không hợp lệ: {k}")
        params = {}
        for p in spec["params"]:
            key = p["key"]
            if key in params_in:
                val = _num(params_in[key], p["label"])
            else:
                val = float(p["default"])
            if val < p["min"] or val > p["max"]:
                raise AquaError(f"{p['label']} phải trong khoảng {p['min']}–{p['max']}")
            params[key] = int(round(val))

    flags_in = rgb.get("flags")
    if flags_in is None:
        flags_in = {}
    if not isinstance(flags_in, dict):
        raise AquaError("Cờ hiệu ứng không hợp lệ")
    known_flags = {f["key"]: f for f in spec["flags"]}
    for k in flags_in:
        if k not in known_flags:
            raise AquaError(f"Cờ hiệu ứng không hợp lệ: {k}")
    flags = {}
    for f in spec["flags"]:
        key = f["key"]
        if key in flags_in:
            v = flags_in[key]
            if not isinstance(v, bool):
                raise AquaError(f"Cờ {f['label']} không hợp lệ")
            flags[key] = v
        else:
            flags[key] = bool(f["default"])

    return {"effect": eid, "colors": colors, "params": params, "flags": flags}


def _encode_rgb_validated(block: bytearray, spec: dict, v: dict) -> None:
    block[BLOCK_EFFECT] = spec["code"]
    block[BLOCK_SRC_FLAGS] = 0
    block[BLOCK_SOURCE:BLOCK_SOURCE + 2] = struct.pack(
        ">H", NO_SOURCE if spec["fixed_source"] is None else spec["fixed_source"])
    flags_byte = 0
    for f in spec["flags"]:
        if v["flags"].get(f["key"]):
            flags_byte |= f["bit"]
    block[BLOCK_FLAGS] = flags_byte

    colors = v["colors"]
    if spec["special"] == "colorswitch":
        n = len(colors)
        for i in range(n - 1):
            _put_u16(block, 23 + 2 * i, v["params"][f"limit{i + 1}"])
        _put_u16(block, 19, n - 1)
        _put_u16(block, 21, 0)
        _put_u16(block, 33, 100)
    else:
        for p in spec["params"]:
            _put_u16(block, p["offset"], v["params"][p["key"]])
        for off, val in spec["extra"].items():
            _put_u16(block, off, val)
        cnt = spec["count"]
        if cnt:
            _put_u16(block, cnt["offset"], len(colors) - cnt["subtract"])

    for i, (r, g, b) in enumerate(colors[:COLOR_SLOTS]):
        hue, sat, val = rgb_to_hsv_units(r, g, b)
        off = COLOR_BASE + i * 4
        _put_u16(block, off, hue)
        block[off + 2] = sat
        block[off + 3] = val


def encode_rgb_block(block, device: str, rgb) -> bytearray:
    """Vá khoi RGB 67 byte (bytearray) tu dict rgb; giu nguyen byte khac."""
    if len(block) != RGB_LEN:
        raise AquaError("Khối RGB không đúng kích thước")
    buf = block if isinstance(block, bytearray) else bytearray(block)
    v = _validate_rgb(device, rgb)
    spec = _EFFECTS[v["effect"]]
    _encode_rgb_validated(buf, spec, v)
    return buf


def decode_rgb_block(block, device: str | None = None) -> dict:
    """Giai ma khoi RGB 67 byte -> {effect, effect_raw, colors, params, flags}."""
    out = {"effect": None, "effect_raw": None, "colors": [], "params": {}, "flags": {}}
    if not block or len(block) < RGB_LEN:
        return out
    try:
        data = bytes(block[:RGB_LEN])
    except Exception:
        return out
    code = data[BLOCK_EFFECT]
    out["effect_raw"] = code
    eid = _CODE_TO_ID.get(code)
    if eid is None:
        return out
    spec = _EFFECTS[eid]
    if device is not None and device not in spec["devices"]:
        return out
    out["effect"] = eid
    out["flags"] = {f["key"]: bool(data[BLOCK_FLAGS] & f["bit"]) for f in spec["flags"]}

    if spec["special"] == "colorswitch":
        raw_n = _raw_u16(data, 19)
        n = 1 if raw_n is None else raw_n + 1
        n = max(2, min(spec["cmax"], n))
        out["params"] = {}
        for i in range(n - 1):
            raw = _raw_u16(data, 23 + 2 * i)
            out["params"][f"limit{i + 1}"] = None if raw is None else raw
        count = n
    else:
        out["params"] = {}
        for p in spec["params"]:
            raw = _raw_u16(data, p["offset"])
            out["params"][p["key"]] = None if raw is None else raw
        cnt = spec["count"]
        if cnt:
            raw_n = _raw_u16(data, cnt["offset"])
            count = 0 if raw_n is None else raw_n + cnt["subtract"]
        else:
            count = spec["cmin"]
        count = max(0, min(COLOR_MAX, count))

    colors = []
    for i in range(count):
        off = COLOR_BASE + i * 4
        hue = _raw_u16(data, off)
        if hue is None:
            break
        sat = data[off + 2] if off + 2 < len(data) else 0
        val = data[off + 3] if off + 3 < len(data) else 0
        colors.append(hsv_units_to_hex(hue, sat, val))
    out["colors"] = colors
    return out


def _update_rgb_block(buf: bytearray, device: str, zone: str, rgb) -> None:
    if device not in ("d5", "leak"):
        raise AquaError("Thiết bị không hợp lệ")
    if zone not in ("ring", "header"):
        raise AquaError("Vùng đèn không hợp lệ")
    if (device, zone) not in RGB_OFF:
        raise AquaError(f"{DEV_NAME[device]} không có vùng đèn '{zone}'")
    v = _validate_rgb(device, rgb)
    spec = _EFFECTS[v["effect"]]
    off = RGB_OFF[(device, zone)]
    blk = bytearray(buf[off:off + RGB_LEN])
    _encode_rgb_validated(blk, spec, v)
    buf[off:off + RGB_LEN] = blk


def _restore_writable(old, backup, device: str) -> bytearray:
    """Chep tu ban goc CHI nhung vung app duoc ghi.

    Phan con lai (ap suat/che do chong ro cua LEAKSHIELD, canh bao, gioi han bom...)
    giu nguyen hien trang vi nguoi dung co the da chinh trong aquasuite sau khi luu ban goc.
    """
    new = bytearray(old)
    spans = [(BRIGHT_OFF[device], 1)]
    spans += [(off, RGB_LEN) for (dev, _z), off in RGB_OFF.items() if dev == device]
    if device == "d5":
        spans.append((ON_OFF["d5"], 1))
        for base in CH_BASE.values():
            spans += [(base, 3), (base + 0x15, 64)]     # che do + %, 16 nhiet + 16 muc
    else:
        i = ON_OFF["leak"]
        new[i] = (new[i] & ~0x02) | (backup[i] & 0x02)
    for off, n in spans:
        new[off:off + n] = backup[off:off + n]
    return new


# ---------------------------------------------------------------- giai ma cau hinh --
def _decode_limits(report, channel: str) -> dict:
    off = CH_LIMITS[channel]
    return {
        "min": _scaled(report, off["min"]),
        "max": _scaled(report, off["max"]),
        "fallback": _scaled(report, off["fallback"]),
    }


def decode_channel(report, channel: str) -> dict:
    if channel not in CH_BASE:
        raise AquaError("Kênh không hợp lệ")
    base = CH_BASE[channel]
    mode_raw = report[base] if base < len(report) else None
    mode = CH_MODE_NAMES.get(mode_raw, "other") if mode_raw is not None else "other"
    lim = _decode_limits(report, channel)
    temps = [_scaled(report, base + 0x15 + 2 * i) for i in range(16)]
    pcts = [_scaled(report, base + 0x35 + 2 * i) for i in range(16)]
    temp_source = _raw_u16(report, base + 3)
    if temp_source == 0x7FFF:
        temp_source = None
    return {
        "mode": mode,
        "mode_raw": mode_raw,
        "pct": _scaled(report, base + 1),
        "min": lim["min"],
        "max": lim["max"],
        "fallback": lim["fallback"],
        "temp_source": temp_source,
        "curve": [[t, p] for t, p in zip(temps, pcts)],
    }


def decode_light(report, device: str) -> dict:
    if device not in ("d5", "leak"):
        raise AquaError("Thiết bị không hợp lệ")
    bright = report[BRIGHT_OFF[device]] if BRIGHT_OFF[device] < len(report) else 0
    on_byte = report[ON_OFF[device]] if ON_OFF[device] < len(report) else 0
    return {
        "brightness": int(round(bright * 100.0 / 255.0)),
        "on": bool((on_byte & 0x02) == 0),
    }


def decode_d5_config(report) -> dict:
    data = bytes(report)
    return {
        "pump": decode_channel(data, "pump"),
        "fan": decode_channel(data, "fan"),
        "light": decode_light(data, "d5"),
        "rgb": {
            "ring": decode_rgb_block(data[RGB_OFF[("d5", "ring")]:RGB_OFF[("d5", "ring")] + RGB_LEN], "d5"),
            "header": decode_rgb_block(data[RGB_OFF[("d5", "header")]:RGB_OFF[("d5", "header")] + RGB_LEN], "d5"),
        },
    }


def decode_leak_config(report) -> dict:
    data = bytes(report)
    return {
        "light": decode_light(data, "leak"),
        "rgb": {
            "ring": decode_rgb_block(data[RGB_OFF[("leak", "ring")]:RGB_OFF[("leak", "ring")] + RGB_LEN], "leak"),
        },
    }


def decode_config(device: str, report) -> dict:
    if device == "d5":
        return decode_d5_config(report)
    if device == "leak":
        return decode_leak_config(report)
    raise AquaError("Thiết bị không hợp lệ")


# ---------------------------------------------------------------- kiem tra tham so --
def _parse_curve(channel: str, curve) -> list[tuple[float, float]]:
    if not isinstance(curve, (list, tuple)) or len(curve) != 16:
        raise AquaError("Đường cong phải có đúng 16 điểm")
    out = []
    prev_t = None
    prev_p = None
    for i, pt in enumerate(curve):
        if not isinstance(pt, (list, tuple)) or len(pt) != 2:
            raise AquaError(f"Điểm {i + 1} của đường cong không hợp lệ")
        t = _num(pt[0], f"Nhiệt độ điểm {i + 1}")
        p = _num(pt[1], f"Phần trăm điểm {i + 1}")
        if t < 10.0 or t > 60.0:
            raise AquaError(f"Nhiệt độ điểm {i + 1} phải trong khoảng 10–60 °C")
        if prev_t is not None and t - prev_t < 0.1 - 1e-9:
            raise AquaError("Nhiệt độ đường cong phải tăng dần (cách nhau ít nhất 0,1 °C)")
        if p < 0.0 or p > 100.0:
            raise AquaError(f"Phần trăm điểm {i + 1} phải trong khoảng 0–100%")
        if prev_p is not None and p < prev_p:
            raise AquaError("Phần trăm đường cong không được giảm")
        if channel == "pump" and p < 20.0:
            raise AquaError("Bơm phải đạt tối thiểu 20% ở mọi điểm đường cong")
        out.append((t, p))
        prev_t, prev_p = t, p
    if channel == "pump" and out[-1][1] < 60.0:
        raise AquaError("Điểm cuối đường cong bơm phải đạt tối thiểu 60%")
    return out


def validate_channel_patch(channel: str, patch) -> dict:
    if channel not in ("pump", "fan"):
        raise AquaError("Kênh không hợp lệ (chỉ 'pump' hoặc 'fan')")
    if not isinstance(patch, dict):
        raise AquaError("Dữ liệu không hợp lệ")
    mode = patch.get("mode")
    if mode not in ("manual", "curve"):
        raise AquaError("Chỉ ghi được chế độ tay (manual) hoặc đường cong (curve)")
    if mode == "manual":
        pct = _num(patch.get("pct"), "Phần trăm")
        if channel == "pump":
            if pct < 20.0 or pct > 100.0:
                raise AquaError("Tốc độ bơm phải trong khoảng 20–100%")
        else:
            if pct < 0.0 or pct > 100.0:
                raise AquaError("Tốc độ quạt phải trong khoảng 0–100%")
        return {"mode": mode, "pct": pct}
    curve = _parse_curve(channel, patch.get("curve"))
    return {"mode": mode, "curve": curve}


def _validate_light_patch(patch) -> dict:
    if not isinstance(patch, dict):
        raise AquaError("Dữ liệu không hợp lệ")
    out = {}
    if "brightness" in patch:
        val = _num(patch["brightness"], "Độ sáng")
        if val < 0.0 or val > 100.0:
            raise AquaError("Độ sáng phải trong khoảng 0–100%")
        out["brightness"] = int(round(val))
    if "on" in patch:
        if not isinstance(patch["on"], bool):
            raise AquaError("Trạng thái bật/tắt không hợp lệ")
        out["on"] = patch["on"]
    if not out:
        raise AquaError("Thiếu tham số đèn (brightness/on)")
    return out


# ---------------------------------------------------------------- lop ghi thiet bi --
class AquaManager:
    """Doc/ghi cau hinh Aqua Computer. Moi thao tac ghi co khoa rieng theo thiet bi."""

    READ_DELAYS = (0.1, 0.2, 0.3, 0.4)
    SETTLE = 0.2

    def __init__(self, log=print, *, hid=None, sleep=time.sleep,
                 clock=time.monotonic, config_dir=None):
        self.log = log
        self._hid_mod = hid
        self._sleep = sleep
        self._clock = clock
        self._config_dir = config_dir
        self._cache_lock = threading.RLock()
        self._cache: dict[str, bytes] = {}
        self._dev_locks = {"d5": threading.Lock(), "leak": threading.Lock()}
        self._last_ctrl: dict[str, float | None] = {"d5": None, "leak": None}

    # ---------- ha tang ----------
    def _safe_log(self, msg: str):
        try:
            self.log(msg)
        except Exception:
            pass

    def _hid(self):
        if self._hid_mod is not None:
            return self._hid_mod
        import hid  # noqa: PLC0415
        return hid

    def _cfg_dir(self) -> str:
        if self._config_dir:
            return self._config_dir
        import rog_lcd as RL  # noqa: PLC0415
        return os.path.dirname(RL.config_path())

    def _backup_path(self, device: str) -> str:
        return os.path.join(self._cfg_dir(), "aqua_backup", BACKUP_NAME[device])

    def backup_time(self, device: str) -> str | None:
        path = self._backup_path(device)
        try:
            if os.path.isfile(path):
                return time.strftime("%Y-%m-%d %H:%M", time.localtime(os.path.getmtime(path)))
        except Exception:
            pass
        return None

    def _open(self, device: str):
        hid = self._hid()
        pid = DEV_PID[device]
        try:
            devs = hid.enumerate(VID, pid) or []
        except Exception as e:
            raise AquaError(f"Không dò được {DEV_NAME[device]} ({VID:04X}:{pid:04X}): {e}")
        if not devs:
            raise AquaError(f"Không tìm thấy {DEV_NAME[device]} ({VID:04X}:{pid:04X})")

        def rank(d):
            iface = d.get("interface_number")
            page = d.get("usage_page")
            if iface == INTERFACE and page == USAGE_PAGE:
                return 0
            if iface == INTERFACE:
                return 1
            if page == USAGE_PAGE:
                return 2
            return 3

        last = None
        for d in sorted(devs, key=rank):
            h = hid.device()
            try:
                h.open_path(d["path"])
                return h
            except Exception as e:
                last = e
                try:
                    h.close()
                except Exception:
                    pass
        raise AquaError(f"Không mở được {DEV_NAME[device]} ({VID:04X}:{pid:04X}): {last}")

    @staticmethod
    def _close(h):
        try:
            h.close()
        except Exception:
            pass

    def _read_retry(self, device: str, h) -> bytes:
        length = CFG_LEN[device]
        last = None
        for i in range(len(self.READ_DELAYS) + 1):
            try:
                raw = h.get_feature_report(CFG_REPORT_ID, length)
                raw = bytes(raw) if raw else b""
                if len(raw) != length:
                    raise AquaError(f"sai độ dài ({len(raw)}/{length})")
                if raw[0] != CFG_REPORT_ID:
                    raise AquaError("sai report ID")
                if not report_crc_ok(raw):
                    raise AquaError("CRC sai")
                return raw
            except Exception as e:
                last = e
                if i < len(self.READ_DELAYS):
                    self._sleep(self.READ_DELAYS[i])
        raise AquaError(f"Không đọc được cấu hình {DEV_NAME[device]}: {last}")

    def _ensure_backup(self, device: str, report: bytes) -> None:
        path = self._backup_path(device)
        if os.path.exists(path):
            return                     # khong bao gio ghi de ban goc da co
        tmp = path + ".tmp"
        try:
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(tmp, "wb") as f:
                f.write(report)
                f.flush()
                try:
                    os.fsync(f.fileno())
                except Exception:
                    pass
            os.replace(tmp, path)
        except Exception as e:
            try:
                if os.path.exists(tmp):
                    os.remove(tmp)
            except Exception:
                pass
            raise AquaError(f"Không lưu được bản sao lưu cấu hình {DEV_NAME[device]}: {e}")

    def _gap(self, device: str) -> None:
        last = self._last_ctrl.get(device)
        if last is None:
            return
        remaining = self.SETTLE - (self._clock() - last)
        if remaining > 0:
            self._sleep(remaining)

    def _ctrl(self, device: str, h, data: bytes, kind: str) -> None:
        if kind == "write":
            res = h.write(data)
        else:
            res = h.send_feature_report(data)
        if isinstance(res, int) and res < 0:
            raise AquaError(f"Thiết bị {DEV_NAME[device]} từ chối lệnh ghi ({res})")
        self._last_ctrl[device] = self._clock()

    def _locked_apply(self, device: str, build):
        """Doc -> kiem tra/va -> luu ban goc -> ghi -> luu -> doc lai.

        Tra (report, None) khi ok (report la ban doc lai, hoac ban cu neu khong
        co byte nao doi), hoac (None, thong_diep_loi).
        """
        with self._dev_locks[device]:
            try:
                h = self._open(device)
            except Exception as e:
                return None, str(e)
            try:
                try:
                    old = self._read_retry(device, h)
                except Exception as e:
                    return None, str(e)
                try:
                    new = build(old)
                except AquaError as e:
                    return None, str(e)
                except Exception as e:
                    return None, str(e)
                if new is None:
                    new = bytearray(old)
                new = bytearray(new)
                if len(new) != len(old):
                    return None, "Cấu hình không hợp lệ (sai độ dài)"
                set_report_crc(new)
                try:
                    self._ensure_backup(device, old)
                except AquaError as e:
                    return None, str(e)
                changed = [i for i in range(len(old)) if new[i] != old[i]]
                if not changed:
                    return old, None
                with self._cache_lock:     # ghi hong giua chung thi cache cu khong con dung
                    self._cache.pop(device, None)
                try:
                    self._gap(device)
                    self._ctrl(device, h, bytes(new), "feature")
                    self._sleep(self.SETTLE)
                    save_kind = "feature" if device == "d5" else "write"
                    self._ctrl(device, h, SAVE_REPORT, save_kind)
                    self._sleep(self.SETTLE)
                    rb = self._read_retry(device, h)
                except AquaError as e:
                    return None, str(e)
                except Exception as e:
                    return None, f"Không ghi được cấu hình {DEV_NAME[device]}: {e}"
                for i in changed:
                    if rb[i] != new[i]:
                        return None, "Thiết bị không nhận cấu hình (aquasuite có thể đang ghi đè)"
                with self._cache_lock:
                    self._cache[device] = rb
                return rb, None
            finally:
                self._close(h)

    # ---------- doc ----------
    def _read_config(self, device: str):
        # Cung khoa voi luong ghi: hai handle gui feature report xen nhau co the treo thiet bi.
        with self._dev_locks[device]:
            try:
                h = self._open(device)
            except Exception as e:
                return None, str(e)
            try:
                self._gap(device)
                return self._read_retry(device, h), None
            except Exception as e:
                return None, str(e)
            finally:
                self._close(h)

    def _device_block(self, device: str, report, error) -> dict:
        base = {"ok": report is not None, "error": error,
                "backup": self.backup_time(device)}
        if report is None:
            return base
        base.update(decode_config(device, report))
        return base

    def _cached(self, device: str, refresh: bool):
        rep = None
        if not refresh:
            with self._cache_lock:
                rep = self._cache.get(device)
        if rep is not None:
            return rep, None
        new, err = self._read_config(device)
        if new is not None:
            with self._cache_lock:
                self._cache[device] = new
        return new, err

    @staticmethod
    def _default_live() -> dict:
        import aqua_d5next  # noqa: PLC0415
        import aqua_leakshield  # noqa: PLC0415
        try:
            d5 = aqua_d5next.shared(print).snapshot()
        except Exception:
            d5 = aqua_d5next.empty_snapshot(False)
        try:
            leak = aqua_leakshield.shared(print).snapshot()
        except Exception:
            leak = aqua_leakshield.empty_snapshot(False)
        return {"d5": d5, "leak": leak, "aquasuite": False}

    def info(self, refresh: bool = False, live: dict | None = None) -> dict:
        d5_rep, d5_err = self._cached("d5", bool(refresh))
        leak_rep, leak_err = self._cached("leak", bool(refresh))
        return {
            "ok": True,
            "live": live if live is not None else self._default_live(),
            "d5": self._device_block("d5", d5_rep, d5_err),
            "leak": self._device_block("leak", leak_rep, leak_err),
            "limits": dict(LIMITS),
            "effects": effects(),
        }

    # ---------- ghi kenh ----------
    def set_channel(self, channel: str, patch) -> dict:
        try:
            info = validate_channel_patch(channel, patch)
        except AquaError as e:
            return {"ok": False, "error": str(e)}

        def build(old):
            new = bytearray(old)
            base = CH_BASE[channel]
            if info["mode"] == "manual":
                if channel == "pump":
                    lim = _decode_limits(old, channel)
                    low = max(20.0, lim["min"]) if lim["min"] is not None else 20.0
                    high = lim["max"] if lim["max"] is not None else 100.0
                    if info["pct"] < low or info["pct"] > high:
                        raise AquaError(
                            f"Tốc độ bơm thủ công phải trong khoảng {low:g}–{high:g}%")
                new[base] = 0
                _put_u16(new, base + 1, int(round(info["pct"] * 100.0)))
            else:
                new[base] = 2
                for i, (t, p) in enumerate(info["curve"]):
                    _put_u16(new, base + 0x15 + 2 * i, int(round(t * 100.0)))
                    _put_u16(new, base + 0x35 + 2 * i, int(round(p * 100.0)))
            return new

        rep, err = self._locked_apply("d5", build)
        if err is not None:
            return {"ok": False, "error": err}
        return {"ok": True, "saved": True, "d5": self._device_block("d5", rep, None)}

    # ---------- ghi den ----------
    def set_light(self, device: str, patch) -> dict:
        if device not in ("d5", "leak"):
            return {"ok": False, "error": "Thiết bị không hợp lệ"}
        try:
            p = _validate_light_patch(patch)
        except AquaError as e:
            return {"ok": False, "error": str(e)}

        def build(old):
            new = bytearray(old)
            if "brightness" in p:
                new[BRIGHT_OFF[device]] = int(round(p["brightness"] * 255.0 / 100.0))
            if "on" in p:
                if device == "d5":
                    new[ON_OFF["d5"]] = 0x00 if p["on"] else 0x02
                else:
                    b = new[ON_OFF["leak"]]
                    b &= ~0x02
                    if not p["on"]:
                        b |= 0x02
                    new[ON_OFF["leak"]] = b
            return new

        rep, err = self._locked_apply(device, build)
        if err is not None:
            return {"ok": False, "error": err}
        return {"ok": True, "saved": True, device: self._device_block(device, rep, None)}

    def set_rgb(self, device: str, zone: str, rgb) -> dict:
        if device not in ("d5", "leak"):
            return {"ok": False, "error": "Thiết bị không hợp lệ"}
        if zone not in ("ring", "header"):
            return {"ok": False, "error": "Vùng đèn không hợp lệ"}
        if (device, zone) not in RGB_OFF:
            return {"ok": False, "error": f"{DEV_NAME[device]} không có vùng đèn '{zone}'"}
        try:
            _validate_rgb(device, rgb)
        except AquaError as e:
            return {"ok": False, "error": str(e)}

        def build(old):
            new = bytearray(old)
            _update_rgb_block(new, device, zone, rgb)
            return new

        rep, err = self._locked_apply(device, build)
        if err is not None:
            return {"ok": False, "error": err}
        return {"ok": True, "saved": True, device: self._device_block(device, rep, None)}

    # ---------- phuc hoi ban goc ----------
    def restore(self, device: str) -> dict:
        if device not in ("d5", "leak"):
            return {"ok": False, "error": "Thiết bị không hợp lệ"}
        path = self._backup_path(device)
        if not os.path.isfile(path):
            return {"ok": False, "error": f"Chưa có bản sao lưu cấu hình {DEV_NAME[device]}"}
        try:
            with open(path, "rb") as f:
                backup = f.read()
        except Exception as e:
            return {"ok": False, "error": f"Không đọc được bản sao lưu: {e}"}
        if len(backup) != CFG_LEN[device]:
            return {"ok": False, "error": "Bản sao lưu sai độ dài"}
        if backup[0] != CFG_REPORT_ID:
            return {"ok": False, "error": "Bản sao lưu sai report ID"}
        if not report_crc_ok(backup):
            return {"ok": False, "error": "Bản sao lưu sai CRC"}

        def build(old):
            return _restore_writable(old, backup, device)

        rep, err = self._locked_apply(device, build)
        if err is not None:
            return {"ok": False, "error": err}
        return {"ok": True, "saved": True, device: self._device_block(device, rep, None)}


# ---------------------------------------------------------------- API module --
_shared: AquaManager | None = None
_shared_lock = threading.Lock()


def shared(log=print, **kwargs) -> AquaManager:
    global _shared
    with _shared_lock:
        if _shared is None:
            _shared = AquaManager(log=log, **kwargs)
        elif callable(log) and _shared.log is not log:
            _shared.log = log
        return _shared


def aqua_info(refresh: bool = False, *, manager=None) -> dict:
    mgr = manager or shared()
    return mgr.info(bool(refresh))


def aqua_set_channel(channel, patch, *, manager=None) -> dict:
    mgr = manager or shared()
    return mgr.set_channel(channel, patch)


def aqua_set_light(device, patch, *, manager=None) -> dict:
    mgr = manager or shared()
    return mgr.set_light(device, patch)


def aqua_set_rgb(device, zone, rgb, *, manager=None) -> dict:
    mgr = manager or shared()
    return mgr.set_rgb(device, zone, rgb)


def aqua_restore(device, *, manager=None) -> dict:
    mgr = manager or shared()
    return mgr.restore(device)
